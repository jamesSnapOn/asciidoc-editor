//! The timeline, and files as they were in a version. Nothing here changes a
//! project. Ids and names come from a web request, and a version can hold
//! anything, so both are checked before they are used.
use super::{
    content::{LONGEST_POINTER, Pointer},
    model::{FileKind, Page, VersionKind},
    record::KIND,
    state::{Place, Project, asked, kind},
    *,
};
use crate::{files, http::LARGEST_IMPORT};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Read,
    sync::PoisonError,
};

/// How many versions the timeline shows at a time.
const PAGE: usize = 50;
/// The largest file that is read, as large as one that can be added.
pub(super) const LARGEST: u64 = LARGEST_IMPORT as u64;
/// The largest video or sound that is kept in memory.
const REMEMBERED: usize = 64 << 20;
/// How much is read at once when several files are compared. Larger files are
/// read alone, and in pieces.
const ROUND: u64 = 64 << 20;
/// How many calls look for damaged files, for one answer. Finding one among a
/// thousand takes about twenty.
const TRIES: usize = 200;

impl Versions {
    /// Versions on `line`, newest first: all of them, or those that changed one
    /// of `files`. `before` is the last one that was already listed.
    pub fn list(
        &self,
        line: &Line,
        files: Option<&[String]>,
        before: Option<&str>,
    ) -> Result<Page, Problem> {
        for name in files.unwrap_or_default() {
            check_name(name)?;
        }
        let project = self.find()?.project()?;
        if let Some(id) = before {
            project.check_version(id, line)?;
        }
        let none = Page {
            versions: Vec::new(),
            more: false,
        };
        let names = match files {
            Some([]) => return Ok(none),
            Some(files) => self.names_on(&project, line, files)?,
            None if project.prefix.is_empty() => Vec::new(),
            // Other folders have the same history.
            None => vec![".".into()],
        };
        if files.is_some() && names.is_empty() {
            return Ok(none);
        }
        // With this on standard input, no name is too long for a command, and
        // a line is never taken for a file.
        let mut input = format!("{}\n--\n", before.unwrap_or(line.name()));
        for name in &names {
            input.push_str(name);
            input.push('\n');
        }
        let count = format!("--max-count={}", PAGE + 1);
        let mut log = vec![
            "log",
            "--stdin",
            "--first-parent",
            "-m",
            "--no-renames",
            "--raw",
            "-z",
            "--no-abbrev",
            "--full-diff",
            &count,
            "--format=%H%x00%an%x00%aI%x00%B%x00",
        ];
        if before.is_some() {
            log.push("--skip=1");
        }
        let out = project.repo.expecting(&[128]).run(&log, input.as_bytes())?;
        if out.code != 0 {
            // A line without versions is no failure.
            return match project.version_at(line.name())? {
                None => Ok(none),
                Some(_) => {
                    git::log(log[0], out.code, &out.errors);
                    Err(Problem::failed())
                }
            };
        }
        let wanted: Option<HashSet<&str>> =
            files.map(|_| names.iter().map(String::as_str).collect());
        let mut versions = project.versions(&out.stdout, wanted.as_ref())?;
        let more = versions.len() > PAGE;
        versions.truncate(PAGE);
        Ok(Page { versions, more })
    }

    /// A file as it was in a version, with its name there, or `None` when it
    /// wasn't there.
    pub fn read(&self, id: &str, path: &str) -> Result<Option<(String, Vec<u8>)>, Problem> {
        self.old_file(id, path, |project, name, entry| {
            Ok((name.to_owned(), project.content(name, entry, path)?))
        })
    }

    /// The content of a picture, a video or a sound as it was in a version. The
    /// last one that has parts is remembered, unless it's very large.
    pub fn media(&self, id: &str, path: &str) -> Result<Option<Bytes>, Problem> {
        self.old_file(id, path, |project, name, entry| {
            if kind(name) == FileKind::Picture {
                return Ok(project.content(name, entry, path)?.into());
            }
            let key = format!("{} {name}", entry.id);
            let played = || self.played.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, content)) = played().as_ref().filter(|(known, _)| *known == key) {
                return Ok(content.clone());
            }
            let content = Bytes::from(project.content(name, entry, path)?);
            if content.len() <= REMEMBERED {
                *played() = Some((key, content.clone()));
            }
            Ok(content)
        })
    }

    /// What `read` makes of a file in a version, or `None` when it wasn't there.
    fn old_file<T>(
        &self,
        id: &str,
        path: &str,
        read: impl FnOnce(&Project, &str, &OldEntry) -> Result<T, Problem>,
    ) -> Result<Option<T>, Problem> {
        check_name(path)?;
        let (project, files) = self.version(id)?;
        let found = files.find(&project, &[path.to_owned()])?;
        let found = found.into_iter().flatten().next();
        found
            .map(|(name, entry)| read(&project, name, entry))
            .transpose()
    }

    /// For each file, something that is the same only when its content is: in a
    /// version, or in the folder without one. Line endings alone don't make a
    /// text differ. `None` when there is no such file. One that can't be read
    /// leaves the others as they are.
    pub fn pictures(
        &self,
        id: Option<&str>,
        paths: &[String],
    ) -> Result<BTreeMap<String, Option<String>>, Problem> {
        let Some(id) = id else {
            let mut history = None;
            let mut now = BTreeMap::new();
            for path in paths {
                let content = self
                    .content_now(path, &mut history)
                    .unwrap_or_else(|error| {
                        eprintln!("Versions: {path} can't be read: {error}");
                        None
                    });
                now.insert(path.clone(), content);
            }
            return Ok(now);
        };
        let (project, files) = self.version(id)?;
        let mut answers: BTreeMap<String, Option<String>> =
            paths.iter().map(|path| (path.clone(), None)).collect();
        let valid: Vec<String> = answers.keys().filter(|p| is_name(p)).cloned().collect();
        let found = files.find(&project, &valid)?;
        let contents = project.contents(&found.iter().flatten().copied().collect());
        for (path, file) in valid.into_iter().zip(found) {
            answers.insert(path, file.and_then(|(name, _)| contents.get(name).cloned()));
        }
        Ok(answers)
    }

    /// The names that a version has for those of `paths` that are in it. A
    /// document can write them in other letters.
    pub fn names(&self, id: &str, paths: &[String]) -> Result<BTreeMap<String, String>, Problem> {
        let (project, files) = self.version(id)?;
        let valid: Vec<String> = paths.iter().filter(|p| is_name(p)).cloned().collect();
        let found = files.find(&project, &valid)?;
        let named = valid.into_iter().zip(found);
        let named = named.filter_map(|(path, file)| Some((path, file?.0.to_owned())));
        Ok(named.collect())
    }

    /// What `pictures` says of a file in the folder. It is read in pieces, and
    /// never through a link. `history` keeps the project's history, which is
    /// only looked for when a file needs it. There may be none.
    fn content_now<'a>(
        &'a self,
        path: &str,
        history: &mut Option<Option<Project<'a>>>,
    ) -> std::io::Result<Option<String>> {
        let Ok(mut file) = files::open(&self.root, path) else {
            return Ok(None);
        };
        let size = file.metadata()?.len();
        if size <= LONGEST_POINTER {
            let mut small = Vec::new();
            file.read_to_end(&mut small)?;
            // Without LFS, the folder has the pointer in the place of the picture.
            if let Some(pointer) = Pointer::read(&small) {
                let history =
                    history.get_or_insert_with(|| self.find().and_then(Place::project).ok());
                return Ok(Some(pointer.compared(history.as_ref())));
            }
            return Ok(Some(content::of_reader(&small[..])?));
        }
        let compared = match content::of_size(size) {
            Some(size) => size,
            None => content::of_reader(file)?,
        };
        Ok(Some(compared))
    }
}

/// What a version has under a name.
pub(super) struct OldEntry {
    pub mode: String,
    pub id: String,
    /// `None` when the content was never fetched to this computer.
    pub size: Option<u64>,
}

impl OldEntry {
    pub fn is_file(&self) -> bool {
        matches!(self.mode.as_str(), "100644" | "100755")
    }

    pub fn is_folder(&self) -> bool {
        self.mode == "040000"
    }
}

impl Project<'_> {
    /// Only a version on `line` can be read. Other ids can lead to what the
    /// project never had, or be something else entirely.
    pub fn check_version(&self, id: &str, line: &Line) -> Result<(), Problem> {
        let hex = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        if matches!(id.len(), 40 | 64) && id.bytes().all(hex) {
            let question = ["merge-base", "--is-ancestor", id, line.name()];
            if self.repo.expecting(&[1]).run(&question, b"")?.code == 0 {
                return Ok(());
            }
        }
        Err(Problem(404, NO_VERSION.into()))
    }

    /// The names as the history has them. A Mac folder can have accents as
    /// characters of their own, which Git composes in names that it's given,
    /// but not in those on its standard input.
    pub fn as_recorded(&self, names: &[String]) -> Result<Vec<String>, Problem> {
        if !cfg!(target_os = "macos") || names.iter().all(|name| name.is_ascii()) {
            return Ok(names.to_vec());
        }
        let mut recorded = Vec::new();
        for part in names.chunks(50) {
            // Any question will do that repeats the names.
            let mut question = vec!["check-attr", "-z", "text", "--"];
            question.extend(part.iter().map(String::as_str));
            let out = asked(&self.repo, &question, b"")?;
            let out = String::from_utf8(out).map_err(|_| Problem::failed())?;
            recorded.extend(
                out.split('\0')
                    .step_by(3)
                    .take(part.len())
                    .map(str::to_owned),
            );
        }
        if recorded.len() != names.len() {
            return Err(Problem::failed());
        }
        Ok(recorded)
    }

    /// The versions in what `log` printed. `files` are the ones asked about.
    fn versions(&self, out: &[u8], files: Option<&HashSet<&str>>) -> Result<Vec<Version>, Problem> {
        let out = String::from_utf8_lossy(out);
        let mut fields = out.split('\0').peekable();
        let mut versions = Vec::new();
        while let Some(id) = fields.next() {
            if id.is_empty() {
                continue;
            }
            let (Some(author), Some(time), Some(message)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err(Problem::failed());
            };
            let (note, kind_of_version) = note(message);
            let (mut changed, mut other_documents) = (0, 0);
            // An empty field ends the message. Then each file has two: a line
            // that starts with a colon, and the name.
            while let Some(entry) =
                fields.next_if(|f| f.is_empty() || f.trim_start().starts_with(':'))
            {
                if entry.is_empty() {
                    continue;
                }
                let name = fields.next().ok_or_else(Problem::failed)?;
                let mut modes = entry.trim_start().trim_start_matches(':').split(' ');
                // Links and projects inside this one aren't files.
                let file = modes.by_ref().take(2).any(|mode| mode.starts_with("100"));
                let Some(name) = name.strip_prefix(&self.prefix).filter(|_| file) else {
                    continue;
                };
                changed += 1;
                if files.is_some_and(|f| !f.contains(name)) && kind(name) == FileKind::Text {
                    other_documents += 1;
                }
            }
            versions.push(Version {
                id: id.into(),
                note,
                kind: kind_of_version,
                author: author.into(),
                time: date(time).into(),
                files: changed,
                other_documents,
            });
        }
        Ok(versions)
    }

    /// What the version has under these names, without looking into folders.
    pub fn entries_at(
        &self,
        id: &str,
        names: &[String],
    ) -> Result<HashMap<String, OldEntry>, Problem> {
        let mut entries = HashMap::new();
        // Windows limits how long a command can be.
        for part in names.chunks(50) {
            let mut list = vec!["ls-tree", "-l", "-z", id, "--"];
            list.extend(part.iter().map(String::as_str));
            entries.extend(self::entries(&asked(&self.repo, &list, b"")?)?);
        }
        Ok(entries)
    }

    /// The content that `entry` names, as the folder would get it. `name` is
    /// the one in the history, and `path` the one that the writer knows.
    pub fn content(&self, name: &str, entry: &OldEntry, path: &str) -> Result<Vec<u8>, Problem> {
        check_size(entry, path)?;
        // Line endings become those of this computer, as in the folder.
        let place = format!("--path={}{name}", self.prefix);
        let show = ["cat-file", "--filters", &place, &entry.id];
        let out = self.repo.read(&show, b"")?;
        if out.code != 0 {
            return Err(Problem::failed());
        }
        let Some(pointer) = Pointer::read(&out.stdout) else {
            return Ok(out.stdout);
        };
        if pointer.size > LARGEST {
            return Err(about(413, TOO_LARGE, path));
        }
        let content = pointer.content(self);
        content.ok_or_else(|| about(409, NOT_HERE, path))
    }

    /// The content of `entry` byte for byte.
    pub fn as_it_is(&self, entry: &OldEntry) -> Result<Vec<u8>, Problem> {
        asked(&self.repo, &["cat-file", "blob", &entry.id], b"")
    }

    /// The content to put back in the folder. A rule for line endings can also
    /// name pictures, but it would damage them.
    pub fn original(&self, name: &str, entry: &OldEntry, path: &str) -> Result<Vec<u8>, Problem> {
        check_size(entry, path)?;
        let content = self.as_it_is(entry)?;
        if content::is_text(path, &content) || Pointer::read(&content).is_some() {
            return self.content(name, entry, path);
        }
        Ok(content)
    }

    /// True when restoring `entry` gives back `content`. A text may have other
    /// line endings, and the marks of its version that Git fills in.
    pub fn holds(&self, name: &str, entry: &OldEntry, content: &[u8]) -> Result<bool, Problem> {
        if !entry.is_file() || entry.size.is_none_or(|size| size > LARGEST) {
            return Ok(false);
        }
        let recorded = self.as_it_is(entry)?;
        if recorded == content {
            return Ok(true);
        }
        if let Some(pointer) = Pointer::read(&recorded) {
            return Ok(pointer.content(self).is_some_and(|c| c == content));
        }
        // As a restore gives it, so never through a rule that damages it.
        let given = self.original(name, entry, name)?;
        Ok(given == content || content::same_marked_text(name, &given, &entry.id, content))
    }

    /// The note of a version.
    pub fn note(&self, id: &str) -> Result<String, Problem> {
        let log = ["log", "-1", "--no-patch", "--format=%B", id, "--"];
        let message = asked(&self.repo, &log, b"")?;
        Ok(note(&String::from_utf8_lossy(&message)).0)
    }

    /// What `pictures` says of these files, by name. Of a file that can't be
    /// read, it's the id in the history. That still tells versions apart, but
    /// it never matches a file in the folder.
    fn contents(&self, files: &BTreeMap<&str, &OldEntry>) -> HashMap<String, String> {
        let mut contents = HashMap::new();
        let (mut round, mut total, mut tries) = (Vec::new(), 0, TRIES);
        for (&name, entry) in files.iter().filter(|(_, entry)| entry.is_file()) {
            contents.insert(name.to_owned(), entry.id.clone());
            let Some(size) = entry.size else {
                continue;
            };
            if size > ROUND {
                if let Ok(content) = self.large(&entry.id, size) {
                    contents.insert(name.to_owned(), content);
                }
                continue;
            }
            if total + size > ROUND && !round.is_empty() {
                self.read_rounds(&round, &mut contents, &mut tries);
                round.clear();
                total = 0;
            }
            round.push((name, entry.id.as_str(), size));
            total += size;
        }
        self.read_rounds(&round, &mut contents, &mut tries);
        contents
    }

    /// Reads files with one call, or with a few more when one is damaged.
    fn read_rounds(
        &self,
        files: &[(&str, &str, u64)],
        contents: &mut HashMap<String, String>,
        tries: &mut usize,
    ) {
        if files.is_empty() || *tries == 0 {
            return;
        }
        *tries -= 1;
        if self.read_round(files, contents).is_ok() || files.len() == 1 {
            return;
        }
        let (one, other) = files.split_at(files.len() / 2);
        self.read_rounds(one, contents, tries);
        self.read_rounds(other, contents, tries);
    }

    /// What `pictures` says of a large file. It comes as it was recorded, since
    /// line endings make no difference.
    fn large(&self, id: &str, size: u64) -> Result<String, Problem> {
        if let Some(size) = content::of_size(size) {
            return Ok(size);
        }
        let (code, file) = self.repo.read_to_file(&["cat-file", "blob", id], b"")?;
        if code != 0 {
            return Err(Problem::failed());
        }
        Ok(content::of_reader(file)?)
    }

    /// Reads files, given as name, id and size, with one call.
    fn read_round(
        &self,
        files: &[(&str, &str, u64)],
        contents: &mut HashMap<String, String>,
    ) -> Result<(), Problem> {
        // Git gives the size before it changes line endings, so only a mark
        // that no file can know tells where the next one starts.
        let mark = crate::token();
        let batch = format!("--batch={mark} %(objectname)");
        let input: String = files
            .iter()
            .map(|(name, id, _)| format!("{id} {}{name}\n", self.prefix))
            .collect();
        let show = ["cat-file", "--filters", &batch];
        // Several files are only read again in smaller groups.
        let expected: &[i32] = if files.len() > 1 { &[128] } else { &[] };
        let repo = self.repo.expecting(expected);
        let out = repo.read(&show, input.as_bytes())?;
        if out.code != 0 {
            return Err(Problem::failed());
        }
        let next = format!("\n{mark} ").into_bytes();
        let mut rest = &out.stdout[..];
        for (index, (name, id, size)) in files.iter().enumerate() {
            let header = format!("{mark} {id}\n");
            rest = rest
                .strip_prefix(header.as_bytes())
                .ok_or_else(Problem::failed)?;
            let size = *size as usize;
            let end = if index + 1 == files.len() {
                rest.len().checked_sub(1)
            } else if rest.get(size..).is_some_and(|r| r.starts_with(&next)) {
                Some(size)
            } else {
                rest.windows(next.len()).position(|part| part == next)
            };
            let end = end.ok_or_else(Problem::failed)?;
            let content = &rest[..end];
            let compared = match Pointer::read(content) {
                Some(pointer) => pointer.compared(Some(self)),
                None => content::of_reader(content)?,
            };
            contents.insert(name.to_string(), compared);
            rest = &rest[end + 1..];
        }
        Ok(())
    }
}

/// What `ls-tree -l -z` printed, by name.
pub(super) fn entries(out: &[u8]) -> Result<HashMap<String, OldEntry>, Problem> {
    let mut entries = HashMap::new();
    for record in String::from_utf8_lossy(out).split_terminator('\0') {
        let (entry, name) = record.split_once('\t').ok_or_else(Problem::failed)?;
        let fields: Vec<&str> = entry.split_whitespace().collect();
        let &[mode, _, id, size] = &fields[..] else {
            return Err(Problem::failed());
        };
        let entry = OldEntry {
            mode: mode.into(),
            id: id.into(),
            size: size.parse().ok(),
        };
        entries.insert(name.to_owned(), entry);
    }
    Ok(entries)
}

/// The note in a version's message, and its kind. Another tool can join the
/// messages of several versions, so only a message exactly as this app writes
/// it names another kind than `Saved`.
fn note(message: &str) -> (String, VersionKind) {
    let first = message.trim_start().lines().next().unwrap_or_default();
    let lines: Vec<&str> = message.split('\n').collect();
    let mark = match &lines[..] {
        &[note, "", mark, ""] if !note.is_empty() => mark.strip_prefix(KIND),
        _ => None,
    };
    let kind = match mark {
        Some("first") => VersionKind::First,
        Some("before-restoring") => VersionKind::BeforeRestoring,
        Some("restored") => VersionKind::Restored,
        _ => VersionKind::Saved,
    };
    (first.trim().to_owned(), kind)
}

/// `time` when it is a date as in `2026-03-01T09:30:00+01:00`, or else nothing.
/// Git prints other things for a version whose date is damaged.
fn date(time: &str) -> &str {
    let real = || {
        let (local, zone) = time.split_at_checked(19)?;
        let number = |text: &str, from: usize, to: usize| {
            let digits = text.get(from..to)?;
            let all = digits.bytes().all(|b| b.is_ascii_digit());
            digits.parse::<u32>().ok().filter(|_| all)
        };
        let pattern = |text: &str| text.replace(|c: char| c.is_ascii_digit(), "0");
        let (year, month) = (number(local, 0, 4)?, number(local, 5, 7)?);
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        let zone_is_real = zone == "Z"
            || matches!(pattern(zone).as_str(), "+00:00" | "-00:00")
                && number(zone, 1, 3)? < 24
                && number(zone, 4, 6)? < 60;
        let real = pattern(local) == "0000-00-00T00:00:00"
            && (1..=days).contains(&number(local, 8, 10)?)
            && number(local, 11, 13)? < 24
            && number(local, 14, 16)? < 60
            && number(local, 17, 19)? < 60;
        (real && zone_is_real).then_some(time)
    };
    real().unwrap_or_default()
}

/// True for the name of a file in the project, given from its folder.
fn is_name(path: &str) -> bool {
    path.split('/').all(files::valid)
}

pub(super) fn check_name(path: &str) -> Result<(), Problem> {
    if is_name(path) {
        Ok(())
    } else {
        Err(about(404, NOT_READABLE, path))
    }
}

fn check_size(entry: &OldEntry, path: &str) -> Result<(), Problem> {
    if !entry.is_file() {
        return Err(about(404, NOT_READABLE, path));
    }
    match entry.size {
        None => Err(about(409, NOT_HERE, path)),
        Some(size) if size > LARGEST => Err(about(413, TOO_LARGE, path)),
        Some(_) => Ok(()),
    }
}

/// A problem with one file.
pub(super) fn about(status: u16, message: &str, path: &str) -> Problem {
    Problem(status, message.replace("{}", path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_dates_are_passed_on() {
        for good in [
            "2026-03-01T09:30:00+01:00",
            "2024-02-29T23:59:59-03:30",
            "2000-02-29T00:00:00Z",
        ] {
            assert_eq!(date(good), good);
        }
        for bad in [
            "",
            "%aI",
            "2026-03-01",
            "2026-03-01T09:30:00",
            "2026-03-01T09:30:00+0100",
            "2026-03-01 09:30:00+01:00",
            "2026-13-01T09:30:00Z",
            "2026-00-01T09:30:00Z",
            "2026-02-29T09:30:00Z",
            "2100-02-29T09:30:00Z",
            "2026-04-31T09:30:00Z",
            "2026-04-00T09:30:00Z",
            "2026-03-01T24:30:00Z",
            "2026-03-01T09:60:00Z",
            "2026-03-01T09:30:61Z",
            "2026-03-01T09:30:00+99:99",
            "11476-08-15T06:20:00+01:00",
            "2026-03-01T09:30:0å+01:00",
            "2026-03-01T09:30:00Z<b>",
        ] {
            assert_eq!(date(bad), "", "{bad}");
        }
    }
}
