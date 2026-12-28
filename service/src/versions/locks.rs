//! Keeps out of the way of other programs that change the same history.
use super::*;
use std::{
    fs, thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// In the folder of the history while the editor changes it: the process and
/// the time in seconds. It tells which locks the editor left behind.
pub(super) const MARKER: &str = "asciidoc-editor-writing";
pub(super) const PAUSE: Duration = Duration::from_millis(200);
/// The editor only removes a lock that is older than this many seconds.
const STALE: u64 = 120;
/// No call takes longer than this many seconds, so a lock that was made later
/// than this after the mark isn't the editor's.
pub(super) const LONGEST: u64 = 600;
/// Some disks keep times in steps of two seconds, so a lock can seem older or
/// newer than it is.
const COARSE: u64 = 2;

/// Says that the editor is changing the history, until it's dropped.
pub(super) struct Marker {
    path: PathBuf,
    since: u64,
    /// A call was stopped, so its lock can still be there.
    pub keep: bool,
}

impl Marker {
    pub fn new(history: &Path) -> Result<Self, Problem> {
        let marker = Self {
            path: history.join(MARKER),
            since: seconds(SystemTime::now()),
            keep: false,
        };
        marker.write(std::process::id())?;
        Ok(marker)
    }

    /// Before a call that takes a lock, so that the time is right.
    pub fn renew(&mut self) {
        self.since = seconds(SystemTime::now());
        let _ = self.write(std::process::id());
    }

    fn write(&self, process: u32) -> std::io::Result<()> {
        fs::write(&self.path, format!("{process} {}\n", self.since))
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        // The call has ended, although this process still runs.
        let _ = if self.keep {
            self.write(0)
        } else {
            fs::remove_file(&self.path)
        };
    }
}

/// When the editor began the change that it never finished, if there is one.
fn abandoned(history: &Path) -> Option<u64> {
    let text = fs::read_to_string(history.join(MARKER)).ok()?;
    let (process, since) = text.trim().split_once(' ')?;
    let since: u64 = since.parse().ok()?;
    let old = seconds(SystemTime::now()).saturating_sub(since) > STALE;
    (old && !runs(process.parse().ok()?)).then_some(since)
}

/// True when a process with this number runs. Other platforms than Unix can't
/// tell, so there only the times count.
fn runs(process: u32) -> bool {
    #[cfg(unix)]
    {
        use rustix::{
            io::Errno,
            process::{Pid, test_kill_process},
        };
        let process = i32::try_from(process).ok().and_then(Pid::from_raw);
        // Any other answer, such as a refusal, means that there is one.
        process.is_some_and(|process| test_kill_process(process) != Err(Errno::SRCH))
    }
    #[cfg(not(unix))]
    {
        let _ = process;
        false
    }
}

fn seconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

/// The locks that would stop a version from being recorded on `branch`.
/// `shared` is the part of the history that other folders can also have.
pub(super) fn locks(history: &Path, shared: &Path, branch: Option<&str>) -> Vec<PathBuf> {
    let mut locks = vec![
        history.join("index.lock"),
        history.join("HEAD.lock"),
        shared.join("config.lock"),
    ];
    if let Some(branch) = branch {
        locks.push(shared.join(format!("{}.lock", Line::of(branch).name())));
    }
    locks
}

/// Waits a moment for other programs to remove their locks. Removes a lock
/// itself only when all signs say that the editor left it.
pub(super) fn unlock(history: &Path, mut locks: Vec<PathBuf>) -> Result<(), Problem> {
    for attempt in 0..4 {
        if attempt > 0 {
            thread::sleep(PAUSE);
        }
        locks.retain(|lock| lock.exists());
        if locks.is_empty() {
            return Ok(());
        }
    }
    let since = abandoned(history).ok_or_else(|| Problem::new(BUSY))?;
    let now = seconds(SystemTime::now());
    let ours = since.saturating_sub(COARSE)..=since + LONGEST + COARSE;
    for lock in &locks {
        let made = fs::metadata(lock).and_then(|meta| meta.modified());
        let left = made
            .map(seconds)
            .is_ok_and(|made| now.saturating_sub(made) > STALE && ours.contains(&made));
        if !left {
            return Err(Problem::new(BUSY));
        }
    }
    for lock in &locks {
        fs::remove_file(lock)?;
    }
    Ok(())
}

/// True for an old mark when there is no lock that it could belong to.
pub(super) fn untidy(history: &Path, locks: &[PathBuf]) -> bool {
    abandoned(history).is_some() && !locks.iter().any(|lock| lock.exists())
}

/// Removes such a mark. Else it would later speak for the lock of another
/// program.
pub(super) fn tidy(history: &Path, locks: Vec<PathBuf>) {
    if untidy(history, &locks) {
        let _ = fs::remove_file(history.join(MARKER));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_names_no_process_after_a_stopped_call() {
        let dir = tempfile::tempdir().unwrap();
        let text = || fs::read_to_string(dir.path().join(MARKER)).ok();
        let mut marker = Marker::new(dir.path()).unwrap();
        let running = text().unwrap();
        assert!(running.starts_with(&format!("{} ", std::process::id())));
        marker.keep = true;
        let since = marker.since;
        drop(marker);
        assert_eq!(text().unwrap(), format!("0 {since}\n"));
        drop(Marker::new(dir.path()).unwrap());
        assert_eq!(text(), None);
    }
}
