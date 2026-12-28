//! Goes back to a project's own versions.
use super::{
    content::{LONGEST_POINTER, Pointer},
    git::Repo,
    history::about,
    locks::{Marker, unlock},
    model::What,
    record::{refuse, rules},
    state::{Project, above, asked},
    *,
};
use crate::files;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::{BufRead, BufReader, Read},
    iter,
};

/// The file with the rules for the files beside and below it.
const RULES: &str = ".gitattributes";

/// A file that going back would bring or change.
struct Coming {
    path: String,
    /// Its content there.
    id: String,
    /// It isn't in the current version.
    new: bool,
}

impl Versions {
    /// Goes back to the project's own branch after another tool left it.
    pub fn go_back(&self) -> Result<(), Problem> {
        let project = self.here()?;
        let Some(message) = project.pause() else {
            return Ok(());
        };
        if let Some(refused) = project.no_return(message)? {
            return Err(Problem::new(refused));
        }
        let own = project.own.as_deref().unwrap_or_default();
        let line = Line::of(own);
        let coming = coming(&project, &line)?;
        self.check_pictures(&project, &line, &coming)?;
        unlock(&project.history, project.locks())?;
        let mut marker = Marker::new(&project.history)?;
        // A file that is ignored here can be in the way too. By itself, Git
        // would replace it without a word.
        let switch = ["switch", "--no-guess", "--no-overwrite-ignore", own];
        match project.repo.clone().recording().run(&switch, b"") {
            Ok(out) if out.code == 0 => Ok(()),
            Ok(_) => {
                refuse(IN_THE_WAY, &self.in_the_way(&coming))?;
                // The settings file is the only change that `no_return` lets by.
                let changed = project.entries.iter().any(|e| e.what == What::Changed);
                Err(Problem::new(match changed {
                    true => CHANGED_SINCE,
                    false => CANT_RETURN,
                }))
            }
            Err(error) => {
                marker.keep = true;
                Err(error.into())
            }
        }
    }

    /// What is in the folder where a new file would come.
    fn in_the_way<'a>(&self, coming: &'a [Coming]) -> Vec<&'a str> {
        let taken = |path: &&str| fs::symlink_metadata(self.root.join(path)).is_ok();
        let blocks = |path: &&str| {
            let found = fs::symlink_metadata(self.root.join(path));
            found.is_ok_and(|meta| !meta.is_dir())
        };
        let mut found: Vec<&str> = coming
            .iter()
            .filter(|file| file.new)
            .filter_map(|file| {
                let folder = above(&file.path).find(blocks);
                folder.or(Some(file.path.as_str()).filter(taken))
            })
            .collect();
        found.dedup();
        found
    }

    /// Adds the rules that Git takes from the folder to the list in `apart`: the
    /// files that no version has, in folders where the coming one has none.
    fn add_rules(&self, project: &Project, apart: &Repo, coming: &[Coming]) -> Result<(), Problem> {
        let folders: BTreeSet<&str> = coming.iter().flat_map(|file| above(&file.path)).collect();
        let rules = folders.iter().map(|folder| format!("{folder}/{RULES}"));
        let mut here: Vec<String> = iter::once(RULES.to_owned()).chain(rules).collect();
        here.retain(|rules| {
            // A link in the place of a folder stops Git before it reads these.
            let folders: Vec<&str> = above(rules).collect();
            let is_linked = |at: &&str| files::linked(&self.root.join(at));
            let found = || fs::symlink_metadata(self.root.join(rules));
            !folders.iter().rev().any(is_linked) && found().is_ok_and(|meta| meta.is_file())
        });
        for repo in [&project.repo, apart] {
            if here.is_empty() {
                return Ok(());
            }
            let out = asked(repo, &["ls-files", "--cached", "-z"], b"")?;
            let out = String::from_utf8_lossy(&out);
            let known: HashSet<&str> = out.split('\0').collect();
            here.retain(|rules| !known.contains(rules.as_str()));
        }
        if here.is_empty() {
            return Ok(());
        }
        // Without LFS, because the rules can also be for this file.
        let add = ["update-index", "--add", "-z", "--stdin"];
        let names = here.join("\0") + "\0";
        match apart.read(&add, names.as_bytes())?.code {
            0 => Ok(()),
            _ => Err(Problem::failed()),
        }
    }

    /// Without Git LFS, going back would put small text files in the place of
    /// the pictures it keeps. With it, Git stops halfway when one isn't on this
    /// computer, and leaves files of both sides in the folder.
    fn check_pictures(
        &self,
        project: &Project,
        line: &Line,
        coming: &[Coming],
    ) -> Result<(), Problem> {
        if coming.is_empty() {
            return Ok(());
        }
        // The rules of the version that comes, not those in the folder.
        let dir = tempfile::tempdir()?;
        let apart = project.repo.with_index(&dir.path().join("index"));
        asked(&apart, &["read-tree", line.name()], b"")?;
        self.add_rules(project, &apart, coming)?;
        let names = coming.iter().map(|file| &file.path);
        let rules = rules(&apart, &["--cached"], names, &["filter"])?;
        let is_kept = |file: &&Coming| rules.get(&file.path).is_some_and(|rule| rule[0] == "lfs");
        let mut pointers = pointers(project, coming.iter().filter(is_kept).collect())?;
        if !self.git.as_ref().is_ok_and(|git| git.has_lfs()) {
            let kept: Vec<&str> = pointers.iter().map(|(file, _)| &*file.path).collect();
            return refuse(NEEDS_LFS, &kept);
        }
        let is_here = |pointer: &Option<Pointer>| {
            let pointer = pointer.as_ref();
            pointer.is_some_and(|pointer| pointer.is_here(project))
        };
        pointers.retain(|(_, pointer)| !is_here(pointer));
        if pointers.is_empty() {
            return Ok(());
        }
        let left_out = project.left_out(&apart, dir.path())?;
        match pointers.iter().find(|(file, _)| !left_out(&file.path)) {
            Some((file, _)) => Err(about(409, NOT_HERE, &file.path)),
            None => Ok(()),
        }
    }
}

/// The files among `coming` that can stand for large ones, with `None` for one
/// that is unclear.
fn pointers<'a>(
    project: &Project,
    coming: Vec<&'a Coming>,
) -> Result<Vec<(&'a Coming, Option<Pointer>)>, Problem> {
    if coming.is_empty() {
        return Ok(Vec::new());
    }
    let ids: String = coming.iter().map(|file| format!("{}\n", file.id)).collect();
    // Going back reads the same files, so it's given the same time.
    let repo = project.repo.clone().recording();
    let (code, out) = repo.read_to_file(&["cat-file", "--batch"], ids.as_bytes())?;
    if code != 0 {
        return Err(Problem::failed());
    }
    let mut out = BufReader::new(out);
    let mut found = Vec::new();
    for file in coming {
        // A line with the id, kind and size, then the content and a line break.
        // A file that isn't here has only a line, without a size.
        let mut line = String::new();
        out.read_line(&mut line)?;
        let Some(size) = line.trim_end().split(' ').nth(2) else {
            continue;
        };
        let size: u64 = size.parse().map_err(|_| Problem::failed())?;
        // Git LFS also looks only at the start.
        let mut start = Vec::new();
        out.by_ref()
            .take(size.min(LONGEST_POINTER))
            .read_to_end(&mut start)?;
        let rest = size - start.len() as u64 + 1;
        out.seek_relative(i64::try_from(rest).map_err(|_| Problem::failed())?)?;
        match Pointer::read_loosely(&start) {
            Ok(None) => (),
            Ok(pointer) => found.push((file, pointer)),
            Err(()) => found.push((file, None)),
        }
    }
    Ok(found)
}

fn coming(project: &Project, line: &Line) -> Result<Vec<Coming>, Problem> {
    let last = project.last.as_deref().ok_or_else(Problem::failed)?;
    let diff = [
        "diff",
        "--raw",
        "-z",
        "--no-renames",
        "--no-abbrev",
        last,
        line.name(),
        "--",
    ];
    let out = asked(&project.repo, &diff, b"")?;
    let out = String::from_utf8_lossy(&out).into_owned();
    let fields: Vec<&str> = out.split('\0').collect();
    // Each change is `:mode mode id id letter`, with the other side second.
    let files = fields.as_chunks().0.iter().filter_map(|[change, path]| {
        let mut parts = change.split(' ').skip(3);
        let (id, letter) = (parts.next()?, parts.next()?);
        (letter != "D").then(|| Coming {
            path: (*path).to_owned(),
            id: id.to_owned(),
            new: letter == "A",
        })
    });
    Ok(files.collect())
}
