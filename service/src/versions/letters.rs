//! Finds the files that a document names in other letters. Most Macs and
//! Windows computers open them, so their versions have to show too.
use super::{
    names::folded,
    state::{Project, above, asked},
    *,
};
use crate::files;
use std::{
    collections::{HashMap, HashSet},
    io, iter,
};

impl Versions {
    /// The names to look for in the history of `line`. A name that the last
    /// version has stands for itself alone. Another one can also stand for the
    /// file that this disk opens by it. It is kept all the same, since an older
    /// version can have it.
    pub(super) fn names_on(
        &self,
        project: &Project,
        line: &Line,
        files: &[String],
    ) -> Result<Vec<String>, Problem> {
        let mut names = project.as_recorded(files)?;
        if !self.ignores_letters(project) {
            return Ok(names);
        }
        let list = ["ls-tree", "-r", "-z", "--name-only", line.name(), "--"];
        let out = project.repo.expecting(&[128]).run(&list, b"")?;
        if out.code != 0 {
            // Without a version yet, there is nothing to find.
            if project.version_at(line.name())?.is_none() {
                return Ok(names);
            }
            git::log(list[0], out.code, &out.errors);
            return Err(Problem::failed());
        }
        let recorded = String::from_utf8_lossy(&out.stdout);
        let recorded: HashSet<&str> = recorded.split_terminator('\0').collect();
        let unknown = |name: &&String| !recorded.contains(name.as_str());
        let missing: Vec<String> = names.iter().filter(unknown).cloned().collect();
        if missing.is_empty() {
            return Ok(names);
        }
        // The names in the folder decide first, because two files in a version
        // can differ only in their letters.
        let real: Vec<String> = missing
            .iter()
            .map(|name| {
                let real = self.name_on_disk(name).ok().flatten();
                let same = real.filter(|real| folded(real) == folded(name));
                same.unwrap_or_else(|| name.clone())
            })
            .collect();
        let real = project.as_recorded(&real)?;
        let mut similar: HashMap<String, Vec<&str>> =
            real.iter().map(|name| (folded(name), Vec::new())).collect();
        for name in &recorded {
            if let Some(found) = similar.get_mut(&folded(name)) {
                found.push(name);
            }
        }
        // Each with the name as it was asked for.
        let mut others: Vec<(&str, String)> = Vec::new();
        for (name, real) in missing.iter().zip(real) {
            if !recorded.contains(real.as_str())
                && let [only] = similar[&folded(&real)][..]
            {
                others.push((name, only.to_owned()));
            }
            others.push((name, real));
        }
        others.retain(|(name, other)| name != other);
        if others.is_empty() {
            return Ok(names);
        }
        // Most names never were in a version in the letters they are asked in.
        let all = others.iter().flat_map(|(name, other)| [*name, other]);
        let gone: HashSet<&str> = all.filter(|name| !recorded.contains(name)).collect();
        let once = project.comings(line, &gone)?;
        let once: HashSet<&str> = once.iter().flatten().map(|(_, name)| &**name).collect();
        let is_known = |name: &str| recorded.contains(name) || once.contains(name);
        let both: Vec<&(&str, String)> = others
            .iter()
            .filter(|(name, other)| is_known(name) && is_known(other))
            .collect();
        let apart = project.once_together(line, &recorded, &both)?;
        let found = others.iter().filter(|other| !apart.contains(other));
        names.extend(found.map(|(_, other)| other.clone()));
        names.retain(|name| is_known(name) || !gone.contains(name.as_str()));
        Ok(names)
    }

    /// The name of a file or folder in the letters that the disk has, also in
    /// its folders. `None` behind a link.
    pub(super) fn name_on_disk(&self, path: &str) -> io::Result<Option<String>> {
        // On Windows, just looking behind a link can tell another computer who
        // is asking. From the top down, so that none is followed on the way.
        let mut places: Vec<&str> = iter::once(path).chain(above(path)).collect();
        places.reverse();
        if places.iter().any(|at| files::linked(&self.root.join(at))) {
            return Ok(None);
        }
        let real = dunce::canonicalize(self.root.join(path))?;
        let real = real.strip_prefix(&self.root).ok();
        Ok(real.map(|real| {
            real.to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        }))
    }

    /// True when the disk takes `a.txt` and `A.TXT` for the same file. The
    /// history itself is there to try it with, so nothing has to be written.
    fn ignores_letters(&self, project: &Project) -> bool {
        let top = self
            .root
            .ancestors()
            .nth(project.prefix.matches('/').count());
        let real = |name| dunce::canonicalize(top?.join(name)).ok();
        real(".git").is_some_and(|history| real(".GIT") == Some(history))
    }
}

impl Project<'_> {
    /// The pairs of names that a version on `line` had both of. Then they are
    /// two files, and not one that got its name in other letters. `recorded` has
    /// the names in the last version.
    fn once_together<'n>(
        &self,
        line: &Line,
        recorded: &HashSet<&str>,
        pairs: &[&'n (&'n str, String)],
    ) -> Result<HashSet<&'n (&'n str, String)>, Problem> {
        // Where each name is in a pair.
        let mut places: HashMap<&str, Vec<&(&str, String)>> = HashMap::new();
        for pair in pairs {
            for name in [pair.0, &pair.1] {
                places.entry(name).or_default().push(pair);
            }
        }
        let names: HashSet<&str> = places.keys().copied().collect();
        let mut here: HashSet<&str> = names.intersection(recorded).copied().collect();
        let mut together = HashSet::new();
        // Back in time, so a file that was added isn't there before that.
        for changes in self.comings(line, &names)? {
            let changes: Vec<(bool, &str)> = changes
                .iter()
                .filter_map(|(added, name)| Some((*added, *names.get(name.as_str())?)))
                .collect();
            for (added, name) in &changes {
                if *added {
                    here.remove(name);
                } else {
                    here.insert(name);
                }
            }
            for pair in changes.iter().flat_map(|(_, name)| &places[name]) {
                if here.contains(pair.0) && here.contains(pair.1.as_str()) {
                    together.insert(*pair);
                }
            }
        }
        Ok(together)
    }

    /// Which of `names` were added (true) or removed in each version on `line`
    /// that did so, the newest first.
    fn comings(
        &self,
        line: &Line,
        names: &HashSet<&str>,
    ) -> Result<Vec<Vec<(bool, String)>>, Problem> {
        let mut versions: Vec<Vec<(bool, String)>> = Vec::new();
        if names.is_empty() {
            return Ok(versions);
        }
        let log = [
            "log",
            "--stdin",
            "--first-parent",
            "-m",
            "--no-renames",
            "--name-status",
            "--diff-filter=AD",
            "-z",
            "--format=%H",
        ];
        let mut input = format!("{}\n--\n", line.name());
        for name in names {
            input.push_str(name);
            input.push('\n');
        }
        let out = asked(&self.repo, &log, input.as_bytes())?;
        let out = String::from_utf8_lossy(&out);
        let mut fields = out.split('\0');
        while let Some(field) = fields.next() {
            let added = match field.trim_start() {
                "" => continue,
                "A" => true,
                "D" => false,
                // The id of the next version.
                _ => {
                    versions.push(Vec::new());
                    continue;
                }
            };
            let name = fields.next().ok_or_else(Problem::failed)?;
            let name = name.strip_prefix(&self.prefix).unwrap_or(name);
            let version = versions.last_mut().ok_or_else(Problem::failed)?;
            version.push((added, name.to_owned()));
        }
        Ok(versions)
    }
}
