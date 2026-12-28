//! Where Git LFS keeps the files of a project. The setting `lfs.storage` can
//! name another folder than the one in the history.
use super::{
    Problem,
    git::Repo,
    state::{Project, asked},
};
use crate::files;
use std::{
    collections::HashSet,
    fs::{self, File},
    iter,
    path::{Component, Path, PathBuf},
};

/// What `lfs.storage` says.
pub(super) enum Store {
    /// Nothing.
    Usual,
    Folder(PathBuf),
    /// It names no folder that the editor opens.
    Unusable,
}

impl Project<'_> {
    /// The files that can have the content with this SHA-256, but the caller
    /// checks that. The setting can come with a project from anyone, so it only
    /// tells where else to look. Pictures from before it was changed are still
    /// in the usual place.
    pub fn lfs_files(&self, oid: &str) -> impl Iterator<Item = File> {
        let usual = iter::once_with(move || self.usual_file(oid));
        let other = iter::once_with(move || match self.store() {
            Store::Folder(folder) => files::open(folder, &place(oid)).ok(),
            _ => None,
        });
        usual.chain(other).flatten()
    }

    /// The file where Git LFS itself looks for it, which is one place only.
    pub fn lfs_file(&self, oid: &str) -> Option<File> {
        match self.store() {
            Store::Usual => self.usual_file(oid),
            Store::Folder(folder) => files::open(folder, &place(oid)).ok(),
            Store::Unusable => None,
        }
    }

    /// Tells which files Git LFS doesn't fetch, because the settings leave them
    /// out. It puts the small file in their place then. `apart` has the list of
    /// files, and `dir` is a temporary folder.
    pub fn left_out(
        &self,
        apart: &Repo,
        dir: &Path,
    ) -> Result<impl Fn(&str) -> bool + use<>, Problem> {
        let find = |patterns: &[String]| -> Result<HashSet<String>, Problem> {
            if patterns.is_empty() {
                return Ok(HashSet::new());
            }
            // Git LFS reads these as Git reads the names of ignored files.
            let file = dir.join("patterns");
            fs::write(&file, patterns.join("\n") + "\n")?;
            let from = format!("--exclude-from={}", file.display());
            let list = ["ls-files", "--cached", "--ignored", "-z", &from];
            let out = asked(apart, &list, b"")?;
            let names = String::from_utf8_lossy(&out);
            Ok(names.split_terminator('\0').map(str::to_owned).collect())
        };
        let only = self.patterns("lfs.fetchinclude")?;
        let never = self.patterns("lfs.fetchexclude")?;
        // An unclear pattern leaves nothing out.
        let clear = only.is_some() && never.is_some();
        let (only, never) = (only.unwrap_or_default(), never.unwrap_or_default());
        let (included, excluded) = (find(&only)?, find(&never)?);
        Ok(move |name: &str| {
            clear && (!only.is_empty() && !included.contains(name) || excluded.contains(name))
        })
    }

    /// The patterns in a setting, or `None` when Git can read one of them in
    /// another way than Git LFS.
    fn patterns(&self, setting: &str) -> Result<Option<Vec<String>>, Problem> {
        let ask = ["config", "--null", "--get", setting];
        let out = self.repo.expecting(&[1]).run(&ask, b"")?;
        // 1 means that there is none.
        if !matches!(out.code, 0 | 1) {
            return Err(Problem::failed());
        }
        let value = String::from_utf8_lossy(&out.stdout);
        let patterns = value.trim_end_matches('\0').split(',').map(str::trim);
        let patterns: Vec<String> = patterns
            .map(|pattern| pattern.trim_end_matches('/').to_owned())
            .filter(|pattern| !pattern.is_empty())
            .collect();
        let unclear = |pattern: &String| {
            pattern.starts_with('!')
                || pattern.contains("//")
                || pattern.contains(['\\', '\n', '\r', '\u{fffd}'])
        };
        Ok((!patterns.iter().any(unclear)).then_some(patterns))
    }

    fn usual_file(&self, oid: &str) -> Option<File> {
        files::open(&self.shared, &format!("lfs/{}", place(oid))).ok()
    }

    fn store(&self) -> &Store {
        self.store.get_or_init(|| {
            let ask = ["config", "--null", "--get", "lfs.storage"];
            let Ok(out) = self.repo.expecting(&[1]).run(&ask, b"") else {
                return Store::Unusable;
            };
            let value = String::from_utf8(out.stdout).unwrap_or_default();
            // 1 means that there is none.
            match (out.code, value.trim_end_matches('\0')) {
                (1, _) | (0, "") => Store::Usual,
                (0, value) => usable(&self.shared, value).map_or(Store::Unusable, Store::Folder),
                _ => Store::Unusable,
            }
        })
    }
}

fn place(oid: &str) -> String {
    format!("objects/{}/{}/{oid}", &oid[..2], &oid[2..4])
}

/// The folder that `value` names, starting from the history. On Windows, just
/// looking at a folder of another computer tells that computer who is asking,
/// so there it must be on a disk of this one, and not lead on through a link.
fn usable(shared: &Path, value: &str) -> Option<PathBuf> {
    let folder = shared.join(value);
    if cfg!(windows) {
        use std::path::Prefix::{Disk, VerbatimDisk};
        let on_disk = matches!(folder.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Disk(_) | VerbatimDisk(_)));
        let parents: Vec<&Path> = folder.ancestors().collect();
        // From the disk down, so that no link is followed on the way.
        if !on_disk || parents.into_iter().rev().any(files::linked) {
            return None;
        }
    }
    folder.is_dir().then_some(folder)
}
