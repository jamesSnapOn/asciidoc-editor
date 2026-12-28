//! Turns versions on: with a new history, or with the one a folder has.
use super::{
    locks::{LONGEST, MARKER, Marker, locks, unlock},
    model::VersionKind,
    record::{PENDING, check_writer, one_line},
    state::{Entry, Place, asked},
    *,
};
use crate::{
    config,
    files::{self, TEMPORARY},
    project_config::{self, FILE_NAME, ProjectConfig},
    workspace,
};
use std::{
    fs::{self, File, TryLockError},
    io::ErrorKind,
    time::Duration,
};

/// In a new history until it has its first version. While a process works on
/// it, that process holds a lock on this file. Without one, the start was
/// interrupted, and can be done again.
pub(super) const STARTING: &str = "asciidoc-editor-starting";
/// What the system or other programs put in a folder for a while.
const IGNORED: &str = ".DS_Store\nThumbs.db\ndesktop.ini\n~$*\n.asciidoc-editor-*\n";
/// What a start makes in the folder of a history before the first version.
const MADE: [&str; 14] = [
    STARTING,
    MARKER,
    PENDING,
    "HEAD",
    "HEAD.lock",
    "branches",
    "config",
    "config.lock",
    "description",
    "hooks",
    "index",
    "info",
    "objects",
    "refs",
];

/// True for a history that a start of ours left before it had a version, or
/// for an empty folder in its place.
pub(super) fn begun(history: &Path) -> bool {
    fs::symlink_metadata(history).is_ok_and(|meta| meta.is_dir())
        && !files::linked(history)
        && (history.join(STARTING).exists()
            || fs::read_dir(history).is_ok_and(|mut entries| entries.next().is_none()))
}

impl Versions {
    /// Turns versions on in a folder without a history, and records everything
    /// in it. When that fails, the folder is as it was.
    pub fn start(&self, name: &str, document: &str, writer: &Writer) -> Result<Version, Problem> {
        check_writer(writer)?;
        let name = name.trim();
        if name.is_empty() || !one_line(name) {
            return Err(Problem(400, BAD_PROJECT_NAME.into()));
        }
        self.clear_aside();
        self.expect_none()?;
        let (mut settings, mut new) = self.settings(document)?;
        new.name = Some(name.to_owned());
        new.versions_branch = Some("main".into());
        let claim = self.claim()?;
        let started = self.begin(&mut settings, &new, writer);
        if started.is_ok() {
            claim.finish();
        } else {
            settings.put_back();
            self.give_up(claim);
        }
        started
    }

    fn expect_none(&self) -> Result<(), Problem> {
        match self.place(true)? {
            Place::Nowhere => Ok(()),
            Place::Elsewhere => Err(Problem::new(OTHER_FOLDER)),
            Place::Here(_) => Err(Problem::new(HAS_HISTORY)),
        }
    }

    /// Makes the folder for the history, or takes over one that an interrupted
    /// start left. Only one process at a time can have it.
    pub(super) fn claim(&self) -> Result<Claim, Problem> {
        let history = self.root.join(".git");
        let made = match fs::create_dir(&history) {
            Ok(()) => true,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error.into()),
        };
        if !made && !begun(&history) {
            return Err(Problem::new(HAS_HISTORY));
        }
        let path = history.join(STARTING);
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        let free = match file.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            // This disk has no locks, so only the time can tell.
            Err(TryLockError::Error(_)) => {
                let time = file.metadata()?.modified()?;
                made || time.elapsed().unwrap_or_default() > Duration::from_secs(LONGEST)
            }
        };
        if !free {
            return Err(Problem::new(BUSY));
        }
        if !made {
            // The other start can have ended after the first look.
            self.expect_none()?;
        }
        Ok(Claim {
            path,
            _file: file,
            made,
        })
    }

    fn begin(
        &self,
        settings: &mut Settings,
        new: &ProjectConfig,
        writer: &Writer,
    ) -> Result<Version, Problem> {
        let history = self.root.join(".git");
        unlock(&history, locks(&history, &history, Some("main")))?;
        let mut marker = Marker::new(&history)?;
        marker.keep = true;
        let git = self.git.as_ref().map_err(|message| Problem::new(message))?;
        let repo = git.at(&self.root)?.recording();
        let init = ["init", "--quiet", "-b", "main", "--template="];
        asked(&repo, &init, b"")?;
        // On a computer that converts line endings, the files would change.
        let endings = ["config", "--local", "core.autocrlf", "false"];
        asked(&repo, &endings, b"")?;
        fs::create_dir_all(history.join("info"))?;
        fs::write(history.join("info").join("exclude"), IGNORED)?;
        settings.write(&self.root, new)?;
        // The last one, because it turns versions on.
        let branch = ["config", "--local", "asciidoc-editor.branch", "main"];
        asked(&repo, &branch, b"")?;
        marker.keep = false;
        drop(marker);
        let Place::Here(project) = self.look(true)? else {
            return Err(Problem::failed());
        };
        // Also makes sure that the history is the new one, in this folder.
        if project.line()? != Line::of("main") || !project.prefix.is_empty() {
            return Err(Problem::failed());
        }
        let everything: Vec<&Entry> = project.entries.iter().collect();
        self.record(
            &project,
            &everything,
            writer,
            FIRST_VERSION,
            VersionKind::First,
        )
    }

    /// Removes the history of a start that failed, if the start made it and
    /// nobody has recorded anything in it. One that stays counts as none.
    pub(super) fn give_up(&self, claim: Claim) {
        let history = self.root.join(".git");
        if !claim.made || !self.has_no_version(&history) {
            return;
        }
        // Half a removal would leave a history that can't be read, so it gets
        // a name first that doesn't mean anything to Git or to the editor.
        let aside = format!("{TEMPORARY}{}", &crate::token()[..16]);
        let aside = self.root.join(aside);
        let mut moved = fs::rename(&history, &aside);
        // Windows doesn't move a folder with an open file in it.
        drop(claim);
        if moved.is_err() {
            moved = fs::rename(&history, &aside);
        }
        if let Err(error) = moved.and_then(|()| remove_aside(&aside)) {
            eprintln!("Versions: the new history couldn't be removed: {error}");
        }
    }

    /// Removes what is left of histories that `give_up` couldn't remove.
    pub(super) fn clear_aside(&self) {
        for folder in self.asides() {
            // If it still can't, the next look at the project tries again.
            let _ = remove_aside(&folder);
        }
    }

    pub(super) fn asides(&self) -> impl Iterator<Item = PathBuf> {
        let entries = fs::read_dir(&self.root).into_iter().flatten().flatten();
        entries.filter_map(|entry| {
            let name = entry.file_name();
            let code = name.to_str()?.strip_prefix(TEMPORARY)?;
            let hex = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
            let ours = code.len() == 16 && code.bytes().all(hex);
            Some(entry.path()).filter(|folder| ours && is_aside(folder))
        })
    }

    fn has_no_version(&self, history: &Path) -> bool {
        // Without this file, Git doesn't take the folder for a history.
        !history.join("HEAD").exists()
            || self.git.as_ref().is_ok_and(|git| {
                let versions = git
                    .at(&self.root)
                    .and_then(|repo| repo.run(&["for-each-ref", "--count=1"], b""));
                versions.is_ok_and(|out| out.code == 0 && out.stdout.is_empty())
            })
    }

    /// Uses the history that the folder already has, on its current branch.
    /// Records nothing.
    pub fn adopt(&self, document: &str) -> Result<(), Problem> {
        let project = self.here()?;
        if let Some(message) = project.pause() {
            return Err(Problem::new(message));
        }
        if project.chosen {
            return Ok(());
        }
        if project.unfinished {
            return Err(Problem::new(UNFINISHED));
        }
        let branch = project
            .branch
            .clone()
            .ok_or_else(|| Problem::new(OTHER_TOOL))?;
        let (mut settings, mut new) = self.settings(document)?;
        unlock(&project.history, project.locks())?;
        let mut marker = Marker::new(&project.history)?;
        if settings.text.is_none() || new.versions_branch.as_ref() != Some(&branch) {
            new.versions_branch = Some(branch.clone());
            settings.write(&self.root, &new)?;
        }
        let store = [
            "config",
            "--local",
            "--replace-all",
            "asciidoc-editor.branch",
            &branch,
        ];
        let done = asked(&project.repo, &store, b"");
        if done.is_err() {
            marker.keep = true;
            settings.put_back();
        }
        done.map(|_| ())
    }

    /// The settings file as it is, and the settings in it or for a new one.
    fn settings(&self, document: &str) -> Result<(Settings, ProjectConfig), Problem> {
        let mut settings = Settings {
            path: self.root.join(FILE_NAME),
            text: None,
            wrote: None,
        };
        let existing = config::read_dot_file(&self.root)
            .map_err(|error| Problem(409, format!("{error:#}")))?;
        let Some(config) = existing else {
            let safe = project_config::safe_relative(document)
                && files::document(&self.root, document).is_ok();
            return if safe {
                Ok((settings, config::discovered_config(&self.root, document)))
            } else {
                Err(Problem(400, git::FAILED.into()))
            };
        };
        if config.is_newer() {
            return Err(Problem::new(NEWER_SETTINGS));
        }
        let permissions = fs::metadata(&settings.path)?.permissions();
        settings.text = Some((fs::read(&settings.path)?, permissions));
        Ok((settings, config))
    }
}

/// True for a folder that is empty, or has the sign of a start and nothing that
/// a start doesn't make.
fn is_aside(folder: &Path) -> bool {
    let real = fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir());
    if !real || files::linked(folder) {
        return false;
    }
    let Ok(entries) = fs::read_dir(folder).and_then(Iterator::collect::<Result<Vec<_>, _>>) else {
        return false;
    };
    let names: Vec<_> = entries.iter().map(|entry| entry.file_name()).collect();
    let made = |name: &std::ffi::OsString| MADE.iter().any(|made| name == made);
    let versions = has_file(&folder.join("refs"));
    names.is_empty() || names.iter().any(|n| n == STARTING) && names.iter().all(made) && !versions
}

/// True when anything but folders is in `folder`, or when nobody can tell.
fn has_file(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Ok(mut entries) => entries.any(|entry| {
            entry.map_or(true, |entry| {
                !entry.file_type().is_ok_and(|kind| kind.is_dir()) || has_file(&entry.path())
            })
        }),
        Err(error) => error.kind() != ErrorKind::NotFound,
    }
}

/// Removes a history that has its new name. The sign of a start goes last, so
/// that the rest is known when only a part could be removed.
fn remove_aside(folder: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name() == STARTING {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    let sign = folder.join(STARTING);
    if sign.exists() {
        fs::remove_file(sign)?;
    }
    fs::remove_dir(folder)
}

/// The right to make the history of a folder.
pub(super) struct Claim {
    path: PathBuf,
    /// Holds the lock until it's dropped.
    _file: File,
    /// This start made the folder, so it may also remove it.
    made: bool,
}

impl Claim {
    /// If this fails, the next look at the project removes the file.
    fn finish(self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// The settings file while versions are turned on.
struct Settings {
    path: PathBuf,
    /// What it held before, if it was there.
    text: Option<(Vec<u8>, fs::Permissions)>,
    /// What this change wrote.
    wrote: Option<Vec<u8>>,
}

impl Settings {
    fn write(&mut self, root: &Path, new: &ProjectConfig) -> Result<(), Problem> {
        let now = match fs::read(&self.path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        // Somebody changed it since it was read.
        if now.as_ref() != self.text.as_ref().map(|(text, _)| text) {
            return Err(Problem::new(BUSY));
        }
        self.wrote = Some(new.to_json().into_bytes());
        Ok(workspace::write_config(root, new)?)
    }

    /// Undoes `write`, unless somebody has changed the file since.
    fn put_back(&self) {
        let ours = |wrote: &Vec<u8>| fs::read(&self.path).is_ok_and(|now| now == *wrote);
        if !self.wrote.as_ref().is_some_and(ours) {
            return;
        }
        let done = match &self.text {
            Some((text, permissions)) => workspace::replace(&self.path, text)
                .and_then(|()| Ok(fs::set_permissions(&self.path, permissions.clone())?)),
            None => fs::remove_file(&self.path).map_err(Into::into),
        };
        if let Err(error) = done {
            eprintln!("Versions: {FILE_NAME} couldn't be put back: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_changed_since_they_were_read_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let new = ProjectConfig::new("a.adoc".into());
        let settings = |text: Option<&str>| Settings {
            path: path.clone(),
            text: text.map(|text| {
                let permissions = fs::metadata(dir.path()).unwrap().permissions();
                (text.into(), permissions)
            }),
            wrote: None,
        };
        for before in [None, Some("before")] {
            fs::write(&path, "edited").unwrap();
            let mut settings = settings(before);
            let written = settings.write(dir.path(), &new);
            assert_eq!(written, Err(Problem::new(BUSY)));
            settings.put_back();
            assert_eq!(fs::read_to_string(&path).unwrap(), "edited");
        }
        // Without a change in between, it's written and undone.
        fs::remove_file(&path).unwrap();
        let mut settings = settings(None);
        settings.write(dir.path(), &new).unwrap();
        assert!(path.exists());
        settings.put_back();
        assert!(!path.exists());
    }
}
