//! Which documents use a file, found by following their includes. A use that
//! isn't shown could make the writer change another document without knowing
//! it, so where a document leaves a choice, every possibility counts.
use super::model::Uses;
use crate::{files, workspace};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::Read,
    path::Path,
    rc::Rc,
    sync::LazyLock,
};

/// Longer files aren't read, and neither is more than `ALL` in total.
const LONGEST: u64 = 16 << 20;
const ALL: u64 = 128 << 20;
/// How many settings, includes and pictures are kept for all files together.
const EVENTS: usize = 1_000_000;
/// How many bytes the settings of one document can take.
const SETTINGS: usize = 8 << 20;
/// How many names that aren't in the project are remembered.
const OTHER_NAMES: usize = 4096;
/// How deep AsciiDoc follows includes.
const DEPTH: usize = 64;
/// How much one document can take, and all of them. Each include, setting and
/// picture is a step, and so is each value that is tried.
const STEPS: usize = 200_000;
const ALL_STEPS: usize = 2_000_000;
/// How many values a setting or a target can have at the same time, how long
/// one can be, and how many settings can lead to one another.
const VALUES: usize = 16;
const LONGEST_VALUE: usize = 4096;
const NESTED: usize = 32;
/// Stands for `{docdir}`. No name in a project can have it.
const DOCUMENT_FOLDER: &str = "\u{1}";

static INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^include::([^\s\[](?:[^\[]*[^\s\[])?)\[(.*)\]$").unwrap());
static PICTURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\\)?(?:image::?|video::|audio::)([^:\s\[](?:[^\[]*?[^\s\[])?)\[([^\]]*)").unwrap()
});
static PICTURE_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bimagesdir\s*=\s*(?:"([^"]*)"|([^,"]*))"#).unwrap());
static SETTING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^:(!)?(\w[\w-]*)(!)?:(?:[ \t]+(.*))?$").unwrap());
/// A setting after the start of a line, but not a time or an address.
static INNER_SETTING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^.+?:!?\w[\w-]*!?:(?:[^\w/:]|$)").unwrap());
static CONDITION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(ifdef|ifndef|ifeval|endif)::([^\[]*)\[(.*)\]$").unwrap());
static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\\)?\{(\w[\w-]*)(\\)?\}").unwrap());

/// For each of `files`, the other documents that use it: `main`, and every
/// AsciiDoc file that no other file includes.
pub(crate) fn uses(root: &Path, main: &str, files: &[String]) -> BTreeMap<String, Uses> {
    let (names, complete) = workspace::walk(root);
    let mut project = Project::new(root, names, complete, files);
    let main = project.known(main);
    if files::document(root, &main).is_ok() {
        project.add(&main);
    }
    let mut drafts: BTreeSet<String> = project.names.keys().filter(|n| draft(n)).cloned().collect();
    if project.names.contains_key(&main) {
        drafts.insert(main.clone());
    }
    let mut walks: BTreeMap<&str, Reached> = BTreeMap::new();
    let mut left = ALL_STEPS;
    for name in std::iter::once(&main).chain(&drafts) {
        if drafts.contains(name) && !walks.contains_key(name.as_str()) {
            let (reached, taken) = Walk::of(&mut project, name, left.min(STEPS));
            left -= taken;
            walks.insert(name, reached);
        }
    }
    let number = |name: &str| project.names[name];
    let mut included: HashSet<u32> = HashSet::new();
    for (name, walk) in &walks {
        let own = number(name);
        included.extend(walk.included.iter().filter(|file| **file != own));
    }
    let mut documents: BTreeSet<&str> = walks
        .keys()
        .filter(|name| **name == main || !included.contains(&number(name)))
        .copied()
        .collect();
    let mut reached: HashSet<u32> = HashSet::new();
    for name in &documents {
        reached.extend(&walks[name].included);
    }
    // Files that only include each other. Without a document that stands for
    // them, nobody would know what they use.
    for (name, walk) in &walks {
        if !documents.contains(name) && !reached.contains(&number(name)) {
            documents.insert(name);
            reached.extend(&walk.included);
        }
    }
    let sure = complete && documents.iter().all(|name| walks[name].sure);
    let mut answers = BTreeMap::new();
    for file in files {
        let known = project.known(file);
        let users = documents
            .iter()
            .filter(|name| **name != known && walks[*name].used.contains(known.as_str()));
        let uses = Uses {
            documents: users.map(|name| name.to_string()).collect(),
            possibly_more: !sure,
        };
        answers.insert(file.clone(), uses);
    }
    answers
}

fn draft(path: &str) -> bool {
    files::draft(path.rsplit('/').next().unwrap_or_default())
}

/// The files of a project, each read at most once.
struct Project<'a> {
    root: &'a Path,
    /// Each with a number of its own, which takes less room than the name.
    names: HashMap<String, u32>,
    /// False when there can be files that aren't in `names`.
    complete: bool,
    /// The files that somebody asked about.
    asked: HashSet<Rc<str>>,
    /// The names in small letters. `None` where that fits several.
    folded: HashMap<String, Option<String>>,
    /// What a name that isn't in `names` turned out to be.
    other: HashMap<String, String>,
    #[cfg(unix)]
    nodes: Option<HashMap<(u64, u64), String>>,
    parsed: HashMap<String, Option<Rc<Parsed>>>,
    /// How many bytes and events there is still room for.
    left: u64,
    events: usize,
}

impl<'a> Project<'a> {
    /// `asked` can have files that are gone from the folder.
    fn new(root: &'a Path, names: Vec<String>, complete: bool, asked: &[String]) -> Self {
        let mut project = Self {
            root,
            names: names.into_iter().zip(0..).collect(),
            complete,
            asked: HashSet::new(),
            folded: HashMap::new(),
            other: HashMap::new(),
            #[cfg(unix)]
            nodes: None,
            parsed: HashMap::new(),
            left: ALL,
            events: EVENTS,
        };
        for name in project.names.keys() {
            let folded = project.folded.entry(name.to_lowercase());
            folded
                .and_modify(|known| *known = None)
                .or_insert_with(|| Some(name.clone()));
        }
        for name in asked {
            if project.known(name) == *name && !project.names.contains_key(name) {
                let folded = project.folded.entry(name.to_lowercase());
                folded.or_insert_with(|| Some(name.clone()));
            }
        }
        project.other.clear();
        for name in asked {
            let known = project.known(name);
            project.asked.insert(known.into());
        }
        project
    }

    /// Adds a file that the look at the folder didn't show.
    fn add(&mut self, name: &str) {
        let next = self.names.len() as u32;
        self.names.entry(name.to_owned()).or_insert(next);
    }

    /// The name as the folder has it. Many disks take a name in other letters,
    /// and a Mac also one whose accents are written in another way.
    fn known(&mut self, name: &str) -> String {
        if self.names.contains_key(name) {
            return name.to_owned();
        }
        if let Some(known) = self.other.get(name) {
            return known.clone();
        }
        let folded = self.folded.get(&name.to_lowercase()).cloned().flatten();
        let known = folded.or_else(|| self.same_file(name));
        let known = known.unwrap_or_else(|| name.to_owned());
        if self.other.len() == OTHER_NAMES {
            self.other.clear();
        }
        self.other.insert(name.to_owned(), known.clone());
        known
    }

    #[cfg(unix)]
    fn same_file(&mut self, name: &str) -> Option<String> {
        use std::{fs, os::unix::fs::MetadataExt};
        if name.is_ascii() {
            return None;
        }
        let node = |meta: fs::Metadata| (meta.dev(), meta.ino());
        let wanted = node(files::open(self.root, name).ok()?.metadata().ok()?);
        let (root, names) = (self.root, &self.names);
        let nodes = self.nodes.get_or_insert_with(|| {
            let found = names.keys().filter(|name| !name.is_ascii());
            let found = found.filter_map(|name| {
                let meta = fs::symlink_metadata(root.join(name)).ok()?;
                Some((node(meta), name.clone()))
            });
            found.collect()
        });
        nodes.get(&wanted).cloned()
    }

    #[cfg(not(unix))]
    fn same_file(&mut self, _: &str) -> Option<String> {
        None
    }

    /// What is in a file, or `None` when there is no such file.
    fn parsed(&mut self, name: &str) -> Option<Rc<Parsed>> {
        if let Some(parsed) = self.parsed.get(name) {
            return parsed.clone();
        }
        let known = self.names.contains_key(name);
        if self.complete && !known {
            return None;
        }
        let parsed = self.read(name).map(Rc::new);
        if known {
            self.parsed.insert(name.to_owned(), parsed.clone());
        }
        parsed
    }

    fn read(&mut self, name: &str) -> Option<Parsed> {
        let file = files::open(self.root, name).ok()?;
        let unread = Some(Parsed {
            events: Vec::new(),
            sure: false,
        });
        let size = file.metadata().ok()?.len();
        if size > LONGEST.min(self.left) {
            return unread;
        }
        self.left -= size;
        let mut bytes = Vec::new();
        if file.take(LONGEST).read_to_end(&mut bytes).is_err() {
            return unread;
        }
        let (events, sure) = Lines::read(&String::from_utf8_lossy(&bytes), self.events);
        self.events = self.events.saturating_sub(events.len());
        Some(Parsed {
            events,
            // The editor doesn't open other files.
            sure: sure && files::text(&bytes).is_ok(),
        })
    }
}

struct Parsed {
    events: Vec<Event>,
    /// False when it can use more than `events` tells.
    sure: bool,
}

/// What matters in a file, in the order of its lines.
enum Event {
    Set {
        name: String,
        value: Option<String>,
        /// Only some variants have it, or it may not be a setting at all. Then
        /// what the name meant before is possible too.
        maybe: bool,
    },
    Include {
        target: String,
        /// It stands inside a line. In a table it can be real, but in a text it
        /// only shows how to write one.
        inside: bool,
        /// The settings in the file may not all count.
        maybe: bool,
    },
    Picture {
        target: String,
        /// Its own folder for pictures, if it names one.
        folder: Option<String>,
    },
}

/// Reads the lines of one file.
#[derive(Default)]
struct Lines {
    events: Vec<Event>,
    /// How many conditions the line is in.
    conditions: usize,
    /// The line that ends the block with code.
    code: Option<String>,
    /// The line before was text, so a setting can't start here, except before
    /// the first empty line.
    text: bool,
    body: bool,
    /// The line is in a table.
    table: bool,
    /// How many events there is still room for.
    room: usize,
    /// Something was left out.
    unsure: bool,
}

impl Lines {
    /// The events, at most `room` of them, and whether these are all.
    fn read(source: &str, room: usize) -> (Vec<Event>, bool) {
        let mut found = Self {
            room,
            ..Self::default()
        };
        let source = source.trim_start_matches('\u{feff}');
        let mut lines = source.lines().map(str::trim_end).peekable();
        // The line that ends a comment, which is empty for a paragraph.
        let mut comment: Option<&str> = None;
        let mut marked = false;
        let mut previous = "";
        while let Some(line) = lines.next() {
            if found.events.len() >= room {
                found.unsure = true;
                break;
            }
            if let Some(end) = comment {
                if line == end {
                    comment = None;
                }
                continue;
            }
            if marked && !line.starts_with(['[', '.']) {
                marked = false;
                if line == "--" || !(line.is_empty() || fence(line)) {
                    comment = Some(if line == "--" { line } else { "" });
                    continue;
                }
            }
            // Each cell can be a document of its own, whose settings and comments
            // end with it. Too many uses are better than too few.
            found.table ^= edge(line);
            if found.code.is_none() && !found.table {
                if line.len() >= 4 && line.bytes().all(|b| b == b'/') {
                    comment = Some(line);
                    continue;
                }
                marked = line == "[comment]";
            }
            let underlines = || {
                let lengths = (previous.chars().count(), line.chars().count());
                found.text && lengths.0.abs_diff(lengths.1) < 2
            };
            if let Some(end) = &found.code {
                if line == end {
                    found.code = None;
                }
            } else if (fence(line) || line.starts_with("```")) && !underlines() {
                let end = if line.starts_with('`') { "```" } else { line };
                found.code = Some(end.to_owned());
                found.text = false;
                continue;
            }
            previous = line;
            if !SETTING.is_match(line) || !goes_on(line) {
                found.line(line, false);
                continue;
            }
            // A long value goes on in the next line.
            let mut whole = line.to_owned();
            while goes_on(&whole) {
                let Some(next) = lines.next_if(|next| !next.is_empty()) else {
                    break;
                };
                // Of a value that is too long, only the end matters now.
                if whole.len() > LONGEST_VALUE {
                    found.unsure = true;
                    whole.clear();
                } else {
                    whole.truncate(whole[..whole.len() - 2].trim_end().len());
                }
                whole.push(' ');
                whole.push_str(next.trim_start());
            }
            found.line(&whole, false);
        }
        // A table that doesn't end began too early or too late, so that settings
        // may have been taken for something else.
        found.unsure |= found.table;
        (found.events, !found.unsure)
    }

    /// Adds the includes inside a line, but not the one that is all of it. In a
    /// table, one can stand at the start of any cell.
    fn inside(&mut self, line: &str) {
        let whole = INCLUDE.is_match(line);
        let mut parts = line.split("include::");
        let mut before = parts.next().unwrap_or_default();
        for (number, part) in parts.enumerate() {
            let escaped = before.ends_with('\\');
            before = part;
            let Some((target, _)) = part.split_once('[') else {
                continue;
            };
            if escaped || (whole && number == 0) || target.is_empty() || target.trim() != target {
                continue;
            }
            if self.events.len() >= self.room || target.len() > LONGEST_VALUE {
                self.unsure = true;
                break;
            }
            self.events.push(Event::Include {
                target: target.to_owned(),
                inside: true,
                maybe: true,
            });
        }
        // It can be the first line of a cell, and hold for the rest of it.
        self.unsure |= self.table && INNER_SETTING.is_match(line);
        self.unsure |= !line.starts_with(':') && line.contains(":imagesdir:");
    }

    /// `maybe` for the text of a condition that has it on the same line.
    fn line(&mut self, line: &str, maybe: bool) {
        if let Some(condition) = CONDITION.captures(line) {
            match (&condition[1], &condition[2], &condition[3]) {
                ("endif", _, "") => self.conditions = self.conditions.saturating_sub(1),
                ("ifeval", "", _) => self.conditions += 1,
                ("ifdef" | "ifndef", what, "") if !what.is_empty() => self.conditions += 1,
                ("ifdef" | "ifndef", what, text) if !what.is_empty() && !maybe => {
                    self.line(text, true);
                }
                _ => (),
            }
            return;
        }
        if line.starts_with("//") && !line.starts_with("///") {
            return;
        }
        let maybe = maybe || self.conditions > 0 || self.code.is_some() || self.table;
        self.inside(line);
        // The page can show pictures in code, so they count there too.
        for picture in PICTURE.captures_iter(line).filter(|p| p.get(1).is_none()) {
            let folder = PICTURE_FOLDER.captures(&picture[3]);
            let folder = folder.and_then(|f| Some(f.get(1).or(f.get(2))?.as_str().trim().into()));
            if self.events.len() >= self.room || picture[0].len() > LONGEST_VALUE {
                self.unsure = true;
                break;
            }
            self.events.push(Event::Picture {
                target: picture[2].to_owned(),
                folder,
            });
        }
        if let Some(setting) = SETTING.captures(line) {
            let unset = setting.get(1).or(setting.get(3)).is_some();
            let value = setting.get(4).map_or("", |value| value.as_str());
            if value.len() > LONGEST_VALUE {
                self.unsure = true;
                return;
            }
            self.events.push(Event::Set {
                name: setting[2].to_lowercase(),
                value: (!unset).then(|| plain(value).to_owned()),
                maybe: maybe || self.text && self.body,
            });
            return;
        }
        if let Some(include) = INCLUDE.captures(line) {
            let part = ["tag", "lines"]
                .iter()
                .any(|part| include[2].contains(part));
            if include[1].len() > LONGEST_VALUE {
                self.unsure = true;
            } else {
                self.events.push(Event::Include {
                    target: include[1].to_owned(),
                    inside: false,
                    maybe: maybe || part,
                });
            }
        }
        self.body |= line.is_empty();
        self.text = !(line.is_empty()
            || line.starts_with('[')
            || line.starts_with("include::")
            || edge(line));
    }
}

/// True for a line of a setting whose value goes on in the next line.
fn goes_on(line: &str) -> bool {
    line.ends_with(" \\") || line.ends_with(" +")
}

/// True for a line that starts or ends a table.
fn edge(line: &str) -> bool {
    let rest = line.strip_prefix(['|', ',', ':']).unwrap_or_default();
    rest.len() >= 3 && rest.bytes().all(|b| b == b'=')
}

/// True for a line that starts and ends a block with code.
fn fence(line: &str) -> bool {
    line.len() >= 4
        && ["-", ".", "+"]
            .iter()
            .any(|m| line.trim_matches(|c| m.contains(c)).is_empty())
}

/// The value without the `pass:[…]` that can be around it.
fn plain(value: &str) -> &str {
    let inner = || {
        let (kinds, inner) = value.strip_prefix("pass:")?.split_once('[')?;
        let named = kinds.chars().all(|c| c.is_ascii_lowercase() || c == ',');
        inner.strip_suffix(']').filter(|_| named)
    };
    inner().unwrap_or(value)
}

/// What one document reaches.
struct Reached {
    /// Only files that somebody asked about.
    used: HashSet<Rc<str>>,
    /// The numbers of the files in the project that it includes.
    included: HashSet<u32>,
    /// False when it may use more.
    sure: bool,
}

/// Follows one document.
struct Walk {
    reached: Reached,
    /// The steps that it may still take.
    left: usize,
    document: String,
    /// All values that a setting may have now. `None` stands for no value.
    settings: HashMap<String, Vec<Option<String>>>,
    /// About how many bytes `settings` takes.
    size: usize,
    /// The files that lead to the current one, which is the last.
    open: Vec<String>,
}

impl Walk {
    /// What `document` reaches, and the steps that it took.
    fn of(project: &mut Project, document: &str, steps: usize) -> (Reached, usize) {
        let name = document.rsplit('/').next().unwrap_or_default();
        let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let known = [
            ("docdir", DOCUMENT_FOLDER),
            ("docname", name),
            ("empty", ""),
        ];
        let known = known.map(|(name, value)| (name.to_owned(), vec![Some(value.to_owned())]));
        let mut walk = Self {
            reached: Reached {
                used: HashSet::new(),
                included: HashSet::new(),
                sure: true,
            },
            left: steps,
            document: document.to_owned(),
            settings: known.into(),
            size: 0,
            open: Vec::new(),
        };
        walk.file(project, document, false);
        (walk.reached, steps - walk.left)
    }

    fn uses(&mut self, project: &Project, name: &str) {
        if let Some(name) = project.asked.get(name) {
            self.reached.used.insert(name.clone());
        }
    }

    /// False when the document takes too long. Then it may use more.
    fn step(&mut self) -> bool {
        self.steps(1)
    }

    fn steps(&mut self, count: usize) -> bool {
        let more = self.left > 0;
        self.left = self.left.saturating_sub(count);
        self.reached.sure &= more;
        more
    }

    fn file(&mut self, project: &mut Project, name: &str, maybe: bool) {
        let Some(file) = project.parsed(name) else {
            return;
        };
        self.reached.sure &= file.sure;
        self.open.push(name.to_owned());
        for event in &file.events {
            if !self.step() {
                break;
            }
            match event {
                Event::Set {
                    name,
                    value,
                    maybe: here,
                } => self.set(name, value.as_deref(), maybe || *here),
                // Includes in other files than AsciiDoc are plain text.
                Event::Include { .. } if !draft(name) => (),
                Event::Include {
                    target,
                    inside,
                    maybe: here,
                } => {
                    for target in self.values(target) {
                        self.include(project, name, &target, *inside, maybe || *here);
                    }
                }
                Event::Picture { target, folder } => {
                    self.picture(project, target, folder.as_deref());
                }
            }
        }
        self.open.pop();
    }

    fn set(&mut self, name: &str, value: Option<&str>, maybe: bool) {
        let mut values = match value {
            None => vec![None],
            Some(value) => {
                let (mut found, unknown) = self.expand(value);
                // What isn't known yet can be known where it's used.
                if unknown {
                    found.push(value.to_owned());
                }
                found.into_iter().map(Some).collect()
            }
        };
        if maybe {
            let before = self.settings.get(name);
            values.extend(before.cloned().unwrap_or_else(|| vec![None]));
        }
        let mut seen = HashSet::new();
        values.retain(|value| seen.insert(value.clone()));
        if values.len() > VALUES {
            self.reached.sure = false;
            values.truncate(VALUES);
        }
        let size = |values: &[Option<String>]| -> usize {
            let long = values.iter().flatten().map(String::len).sum::<usize>();
            long + 100 + 50 * values.len()
        };
        let before = self.settings.get(name).map_or(0, |values| size(values));
        let after = self.size.saturating_sub(before) + size(&values);
        if after > SETTINGS {
            // Then the name can still mean what it meant before.
            self.reached.sure = false;
            return;
        }
        self.size = after;
        self.settings.insert(name.to_owned(), values);
    }

    /// The values of `text`. Without a value for one of its settings, the
    /// document may use a file that nobody can name.
    fn values(&mut self, text: &str) -> Vec<String> {
        let (found, unknown) = self.expand(text);
        self.reached.sure &= !unknown;
        found
    }

    /// `text` with every value that its settings may have. True when there may
    /// be others.
    fn expand(&mut self, text: &str) -> (Vec<String>, bool) {
        let mut found = Vec::new();
        let mut unknown = false;
        let mut open = vec![(text.to_owned(), 0)];
        while let Some((text, times)) = open.pop() {
            // Looking through a long text takes longer.
            if found.len() == VALUES || !self.steps(1 + text.len() / 256) {
                return (found, true);
            }
            let mut references = REFERENCE.captures_iter(&text);
            let plain = references.find(|r| r.get(1).or(r.get(3)).is_none());
            let Some(reference) = plain else {
                found.push(text);
                continue;
            };
            let values = self.settings.get(&reference[2].to_lowercase());
            let values: Vec<&String> = values.into_iter().flatten().flatten().collect();
            unknown |= values.is_empty() || times == NESTED;
            if times == NESTED {
                continue;
            }
            let place = reference.get(0).unwrap().range();
            for value in values {
                let next = [&text[..place.start], value, &text[place.end..]].concat();
                if next.len() > LONGEST_VALUE {
                    unknown = true;
                } else {
                    open.push((next, times + 1));
                }
            }
        }
        (found, unknown)
    }

    fn include(
        &mut self,
        project: &mut Project,
        owner: &str,
        target: &str,
        inside: bool,
        maybe: bool,
    ) {
        let Some(name) = self.resolve(project, owner, target) else {
            return;
        };
        self.uses(project, &name);
        // A document that a text only mentions is still a document.
        if !inside {
            self.reached.included.extend(project.names.get(&name));
        }
        if self.open.contains(&name) {
            return;
        }
        if self.open.len() < DEPTH {
            self.file(project, &name, maybe);
        } else {
            self.reached.sure = false;
        }
    }

    /// A picture is in the folder for pictures, seen from the document, also
    /// when an included file shows it.
    fn picture(&mut self, project: &mut Project, target: &str, folder: Option<&str>) {
        let mut folders = Vec::new();
        for value in self.settings.get("imagesdir").cloned().unwrap_or_default() {
            folders.extend(value.map_or_else(|| vec![String::new()], |value| self.values(&value)));
        }
        if let Some(folder) = folder {
            folders.extend(self.values(folder));
        }
        if folders.is_empty() {
            folders.push(String::new());
        }
        let document = self.document.clone();
        for target in self.values(target) {
            for folder in &folders {
                if !self.step() {
                    return;
                }
                let whole = target.starts_with(['/', '\u{1}']) || folder.is_empty();
                let path = if whole {
                    target.clone()
                } else {
                    format!("{folder}/{target}")
                };
                // The page takes the address of a picture, where `%20` is a space.
                let address = percent_encoding::percent_decode_str(&path);
                let address = address.decode_utf8().unwrap_or_default().into_owned();
                for path in [path, address] {
                    if let Some(name) = self.resolve(project, &document, &path) {
                        self.uses(project, &name);
                    }
                }
            }
        }
    }

    /// The project file that `target` in `owner` names, by the same rules as
    /// when the editor opens it. `None` for an address or a file elsewhere.
    fn resolve(&self, project: &mut Project, owner: &str, target: &str) -> Option<String> {
        let (owner, target) = match target.strip_prefix(DOCUMENT_FOLDER) {
            Some(target) => (self.document.as_str(), target.trim_start_matches('/')),
            None => (owner, target),
        };
        let name = files::resolve_from(project.root, owner, target).ok()?;
        (!name.is_empty()).then(|| project.known(&name))
    }
}
