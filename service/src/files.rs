//! Project-relative names, file access and revision-checked replacement.
use crate::{hash, relative};
use anyhow::{Context, Result, ensure};
#[cfg(unix)]
use rustix::{
    fs::{Mode, OFlags, mkdirat, openat},
    io::Errno,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

pub fn linked(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            m.file_attributes() & 0x400 != 0
        }
        #[cfg(not(windows))]
        {
            m.is_symlink()
        }
    })
}

/// What the names of files and folders start with that are only there for a
/// moment. When the service is stopped, one can stay. No list shows it, and no
/// version gets it.
pub(crate) const TEMPORARY: &str = ".asciidoc-editor-";

/// A new file that is gone again unless it gets another name.
pub(crate) fn temporary(folder: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(TEMPORARY)
        .tempfile_in(folder)
}

pub fn valid(name: &str) -> bool {
    valid_for(name, cfg!(windows))
}
fn valid_for(name: &str, windows: bool) -> bool {
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', ':', '\\'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    if windows {
        let device = name
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_uppercase();
        if name.ends_with([' ', '.'])
            || name.contains(['<', '>', '"', '|', '?', '*'])
            || matches!(
                device.as_str(),
                "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
            )
            || ["LPT", "COM"].iter().any(|prefix| {
                device
                    .strip_prefix(prefix)
                    .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
            })
        {
            return false;
        }
    }
    true
}
fn ext(name: &str) -> String {
    Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn draft(name: &str) -> bool {
    valid(name)
        && name.trim() == name
        && matches!(
            ext(name).as_str(),
            "asc" | "adoc" | "asciidoc" | "ad" | "txt"
        )
}
pub fn mime(name: &str) -> Option<&'static str> {
    Some(match ext(name).as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "oga" | "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "weba" => "audio/webm",
        "m4v" | "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mpg" | "mpeg" => "video/mpeg",
        "ogv" => "video/ogg",
        "webm" => "video/webm",
        _ => return None,
    })
}

struct Directory {
    #[cfg(unix)]
    fd: File,
    path: std::path::PathBuf,
}
impl Directory {
    fn new(root: &Path, folder: &str) -> Result<Self> {
        Self::reach(root, folder, false)
    }
    /// Opens `folder` one name at a time, so a link never leads outside the
    /// project. With `make`, the folders that are missing are made.
    fn reach(root: &Path, folder: &str, make: bool) -> Result<Self> {
        let mut path = root.to_owned();
        #[cfg(unix)]
        let mut fd = File::open(root)?;
        if !folder.is_empty() {
            for name in folder.split('/') {
                ensure!(valid(name), "Invalid folder");
                path.push(name);
                #[cfg(unix)]
                {
                    let next = || {
                        openat(
                            &fd,
                            name,
                            OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC,
                            Mode::empty(),
                        )
                    };
                    let found = match next() {
                        Err(Errno::NOENT) if make => {
                            mkdirat(&fd, name, Mode::from_raw_mode(0o777))?;
                            next()
                        }
                        found => found,
                    };
                    fd = found?.into();
                }
                #[cfg(windows)]
                if make && fs::symlink_metadata(&path).is_err() {
                    fs::create_dir(&path)?;
                }
                #[cfg(windows)]
                ensure!(!linked(&path) && path.is_dir(), "Invalid folder");
            }
        }
        Ok(Self {
            path,
            #[cfg(unix)]
            fd,
        })
    }
    fn open(&self, name: &str) -> Result<File> {
        ensure!(valid(name), "Invalid file");
        #[cfg(unix)]
        let file: File = openat(
            &self.fd,
            name,
            OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?
        .into();
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            let file = File::options()
                .read(true)
                .custom_flags(0x00200000)
                .open(self.path.join(name))?;
            ensure!(
                file.metadata()?.file_attributes() & 0x400 == 0,
                "Invalid project link"
            );
            file
        };
        ensure!(file.metadata()?.is_file(), "Not a regular file");
        Ok(file)
    }
    /// Writes a file that isn't there yet. False when the name is taken, by
    /// a file, a folder or a link, which stays as it is.
    fn write_new(&self, name: &str, data: &[u8]) -> Result<bool> {
        ensure!(valid(name), "Invalid file");
        #[cfg(unix)]
        let made = openat(
            &self.fd,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o666),
        )
        .map(File::from)
        .map_err(std::io::Error::from);
        #[cfg(windows)]
        let made = File::options()
            .write(true)
            .create_new(true)
            .open(self.path.join(name));
        let mut file = match made {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
            // Windows refuses access when a folder has the name.
            Err(_) if cfg!(windows) && self.path.join(name).is_dir() => return Ok(false),
            made => made?,
        };
        let written = file.write_all(data).and_then(|()| file.sync_all());
        drop(file);
        if written.is_err() {
            // Don't leave half a file behind. Nothing else had this name.
            #[cfg(unix)]
            let _ = rustix::fs::unlinkat(&self.fd, name, rustix::fs::AtFlags::empty());
            #[cfg(windows)]
            let _ = fs::remove_file(self.path.join(name));
        }
        written?;
        Ok(true)
    }
    /// Puts `data` in the place of a file in one step, with the same
    /// permissions. False when the file no longer is as it was when `meta` and
    /// `old` were read from it.
    fn replace(&self, name: &str, meta: &fs::Metadata, old: &[u8], data: &[u8]) -> Result<bool> {
        let recheck = || -> Result<bool> {
            let mut current = self.open(name)?;
            let now = current.metadata()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if (meta.ino(), meta.dev(), meta.ctime(), meta.ctime_nsec())
                    != (now.ino(), now.dev(), now.ctime(), now.ctime_nsec())
                {
                    return Ok(false);
                }
            }
            if meta.modified()? != now.modified()? {
                return Ok(false);
            }
            let mut latest = Vec::new();
            current.read_to_end(&mut latest)?;
            Ok(latest == old)
        };
        #[cfg(unix)]
        {
            use rustix::fs::{AtFlags, renameat, unlinkat};
            let tmp = format!("{TEMPORARY}{}", crate::token());
            let mut out: File = openat(
                &self.fd,
                &tmp,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )?
            .into();
            let result = (|| -> Result<bool> {
                out.write_all(data)?;
                out.set_permissions(meta.permissions())?;
                out.sync_all()?;
                if !recheck()? {
                    return Ok(false);
                }
                renameat(&self.fd, &tmp, &self.fd, name)?;
                Ok(true)
            })();
            if !matches!(result, Ok(true)) {
                let _ = unlinkat(&self.fd, &tmp, AtFlags::empty());
            }
            result
        }
        #[cfg(windows)]
        {
            let mut out = temporary(&self.path)?;
            out.write_all(data)?;
            out.as_file().sync_all()?;
            if !recheck()? {
                return Ok(false);
            }
            out.persist(self.path.join(name))?;
            Ok(true)
        }
    }
    /// Removes a file, or a folder that has nothing in it.
    fn remove(&self, name: &str, folder: bool) -> Result<()> {
        ensure!(valid(name), "Invalid file");
        #[cfg(unix)]
        {
            use rustix::fs::{AtFlags, unlinkat};
            let flags = if folder {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            };
            unlinkat(&self.fd, name, flags)?;
        }
        #[cfg(windows)]
        if folder {
            fs::remove_dir(self.path.join(name))?;
        } else {
            fs::remove_file(self.path.join(name))?;
        }
        Ok(())
    }
}
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}
fn parent<'a>(root: &Path, path: &'a str) -> Result<(Directory, &'a str)> {
    ensure!(!path.starts_with('/'), "Invalid file");
    let (folder, name) = split(path);
    Ok((Directory::new(root, folder)?, name))
}
pub fn open(root: &Path, path: &str) -> Result<File> {
    let (dir, name) = parent(root, path)?;
    dir.open(name)
}
pub fn document(root: &Path, path: &str) -> Result<File> {
    ensure!(draft(split(path).1), "Invalid document");
    open(root, path)
}
pub fn resolve(root: &Path, owner: &str, target: &str) -> Result<String> {
    document(root, owner)?;
    resolve_from(root, owner, target)
}
/// The same without a look at the disk, also for an owner that isn't there.
pub(crate) fn resolve_from(root: &Path, owner: &str, target: &str) -> Result<String> {
    ensure!(
        !target.is_empty() && !target.starts_with("//") && !target.contains(['\\', ':']),
        "Invalid reference"
    );
    let mut parts: Vec<&str> = owner.split('/').collect();
    parts.pop();
    let target = if target.starts_with('/') {
        parts.clear();
        Path::new(target)
            .strip_prefix(root)?
            .to_str()
            .context("Invalid path")?
    } else {
        target
    };
    for part in target.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                parts.pop().context("Reference outside project")?;
            }
            _ => {
                ensure!(valid(part), "Invalid path");
                parts.push(part)
            }
        }
    }
    Ok(parts.join("/"))
}
pub fn text(bytes: &[u8]) -> Result<&str> {
    let s = std::str::from_utf8(bytes)?;
    ensure!(
        !s.chars().any(|c| c < ' ' && !"\t\n\r\x0c".contains(c)),
        "Not plain text"
    );
    Ok(s)
}
fn is_text(dir: &Directory, name: &str) -> Result<bool> {
    let mut bytes = Vec::new();
    dir.open(name)?.take(4096).read_to_end(&mut bytes)?;
    if bytes.len() == 4096
        && let Err(e) = std::str::from_utf8(&bytes)
        && e.error_len().is_none()
    {
        bytes.truncate(e.valid_up_to());
    }
    Ok(text(&bytes).is_ok())
}
pub fn list(root: &Path, owner: &str, folder: &str, kind: &str) -> Result<Value> {
    document(root, owner)?;
    let dir = Directory::new(root, folder)?;
    let special = if matches!(kind, "images" | "artwork" | "video" | "audio") {
        "[]{}#?%"
    } else {
        "[{}"
    };
    ensure!(
        !folder.contains(|c| special.contains(c)),
        "Unsupported folder"
    );
    let mut entries = Vec::new();
    for child in fs::read_dir(&dir.path)?.flatten() {
        let Ok(name) = child.file_name().into_string() else {
            continue;
        };
        if !valid(&name) || name.contains(|c| special.contains(c)) || linked(&child.path()) {
            continue;
        }
        let path = if folder.is_empty() {
            name.clone()
        } else {
            format!("{folder}/{name}")
        };
        let ty = child.file_type()?;
        let mut entry = json!({"name":name,"path":path});
        if ty.is_file() {
            let suffix = ext(&name);
            let allowed = match kind {
                "images" | "artwork" => {
                    matches!(suffix.as_str(), "png" | "jpg" | "jpeg" | "svg")
                        || kind == "artwork" && suffix == "pdf"
                }
                "audio" | "video" => {
                    matches!(suffix.as_str(), "ogg" | "webm")
                        || mime(&name).is_some_and(|m| m.starts_with(kind))
                }
                "resources" => mime(&name).is_none() && is_text(&dir, &name).unwrap_or(false),
                _ => draft(&name),
            };
            if !allowed {
                continue;
            }
            let mut target = relative(&child.path(), root.join(owner).parent().unwrap())?;
            if target.starts_with(char::is_whitespace) {
                target.insert_str(0, "./");
            }
            entry["target"] = json!(target);
        } else if !ty.is_dir() {
            continue;
        }
        entries.push(entry);
    }
    entries.sort_by_cached_key(|e| {
        (
            e.get("target").is_some(),
            e["name"].as_str().unwrap().to_lowercase(),
        )
    });
    Ok(json!({"entries":entries}))
}

pub fn save(root: &Path, path: &str, revision: &str, data: &[u8]) -> Result<Option<String>> {
    let (dir, name) = parent(root, path)?;
    ensure!(draft(name), "Invalid manual name");
    let mut old = dir.open(name)?;
    let meta = old.metadata()?;
    let mut bytes = Vec::new();
    old.read_to_end(&mut bytes)?;
    drop(old);
    if bytes == data {
        return Ok(Some(hash(data)));
    }
    if hash(&bytes) != revision {
        return Ok(None);
    }
    Ok(dir.replace(name, &meta, &bytes, data)?.then(|| hash(data)))
}

/// A project file, or `None` when nothing has its name. A link and a folder
/// are errors.
pub(crate) fn find(root: &Path, path: &str) -> Result<Option<File>> {
    ensure!(path.split('/').all(valid), "Invalid file");
    open(root, path).map(Some).or_else(|error| {
        let found = fs::symlink_metadata(root.join(path));
        let missing = found.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if missing { Ok(None) } else { Err(error) }
    })
}

/// Writes any project file in one step, and makes the folders it needs. `old`
/// is what the file must still hold, or `None` when nothing may have its name.
/// False when that isn't so, and then nothing changes. A file keeps its
/// permissions, and nothing is ever written through a link.
///
/// Some disks take `Guide.adoc` and `guide.adoc` for the same file. There,
/// `old` is compared with the file that has the name in either spelling, and
/// that file is replaced. On a Mac it also keeps its own spelling.
pub(crate) fn put(root: &Path, path: &str, old: Option<&[u8]>, data: &[u8]) -> Result<bool> {
    ensure!(path.split('/').all(valid), "Invalid file");
    let (folder, name) = split(path);
    let Some(old) = old else {
        return Directory::reach(root, folder, true)?.write_new(name, data);
    };
    let Some(file) = find(root, path)? else {
        return Ok(false);
    };
    let meta = file.metadata()?;
    if meta.len() != old.len() as u64 {
        return Ok(false);
    }
    Directory::new(root, folder)?.replace(name, &meta, old, data)
}

/// Removes a file that `put` made. False when it no longer holds `data`.
pub(crate) fn take_back(root: &Path, path: &str, data: &[u8]) -> Result<bool> {
    let Some(file) = find(root, path)? else {
        return Ok(false);
    };
    let mut now = Vec::new();
    file.take(data.len() as u64 + 1).read_to_end(&mut now)?;
    if now != data {
        return Ok(false);
    }
    let (dir, name) = parent(root, path)?;
    dir.remove(name, false)?;
    Ok(true)
}

/// Removes a folder that `put` made, unless something is in it.
pub(crate) fn remove_folder(root: &Path, path: &str) -> Result<()> {
    let (dir, name) = parent(root, path)?;
    dir.remove(name, true)
}

/// Characters that the project browser hides, or that AsciiDoc reads as markup.
const HIDDEN_IN_DOCUMENTS: &[char] = &['[', '{', '}'];
const HIDDEN_IN_MEDIA: &[char] = &['[', ']', '{', '}', '#', '?', '%'];

fn new_folder(folder: &str, hidden: &[char]) -> Result<()> {
    ensure!(
        folder.is_empty()
            || folder
                .split('/')
                .all(|name| valid(name) && name.trim() == name && !name.contains(hidden)),
        "Choose a folder inside the project, such as images or chapters/images."
    );
    Ok(())
}

/// Writes a new document, and makes the folders it needs. Returns its
/// revision, or `None` when the name is taken: nothing is ever replaced.
pub fn create(root: &Path, path: &str, data: &[u8]) -> Result<Option<String>> {
    let (folder, name) = split(path);
    ensure!(
        draft(name) && !name.contains(HIDDEN_IN_DOCUMENTS),
        "Choose a file name that ends with .adoc, .asc, .asciidoc, .ad or .txt."
    );
    ensure!(
        !path.starts_with('/'),
        "Choose a folder inside the project, such as images or chapters/images."
    );
    new_folder(folder, HIDDEN_IN_DOCUMENTS)?;
    let dir = Directory::reach(root, folder, true)?;
    Ok(dir.write_new(name, data)?.then(|| hash(data)))
}

/// A file name the project browser shows and AsciiDoc can refer to.
fn shown_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || HIDDEN_IN_MEDIA.contains(&c) || r#"/\:*"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .to_owned()
}

/// Copies a file into a project folder, which is made if it's missing, and
/// returns its path. A file with the same bytes is used again. When another
/// file has the name, the copy gets a number: nothing is ever replaced.
pub fn import(root: &Path, folder: &str, name: &str, data: &[u8]) -> Result<String> {
    new_folder(folder, HIDDEN_IN_MEDIA)?;
    let name = shown_name(name);
    ensure!(
        valid(&name),
        "This file name can't be used in the project. Rename the file and try again."
    );
    let dir = Directory::reach(root, folder, true)?;
    let (stem, suffix) = match name.rsplit_once('.') {
        Some((stem, suffix)) => (stem, format!(".{suffix}")),
        None => (name.as_str(), String::new()),
    };
    for number in 1..1000 {
        let name = if number == 1 {
            name.clone()
        } else {
            format!("{stem}-{number}{suffix}")
        };
        let same = || -> Result<bool> {
            let mut file = dir.open(&name)?;
            if file.metadata()?.len() != data.len() as u64 {
                return Ok(false);
            }
            let mut bytes = Vec::with_capacity(data.len());
            file.read_to_end(&mut bytes)?;
            Ok(bytes == data)
        };
        if dir.write_new(&name, data)? || same().unwrap_or(false) {
            return Ok(if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            });
        }
    }
    anyhow::bail!("The folder has too many files with this name.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_components_reject_devices_streams_and_aliases() {
        for name in [
            "topics.",
            "topics ",
            "CON.adoc",
            "nul .foo.adoc",
            "LPT².adoc",
            "COM9.adoc",
            "prn",
            "foo:bar.adoc",
            "foo*.adoc",
            ".git",
            "..",
            "C:",
            "//server",
            "a\\b",
        ] {
            assert!(!valid_for(name, true), "{name}");
        }
        assert!(valid_for("Å guide.asc", true));
    }

    #[test]
    fn new_documents_never_replace_a_file() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        fs::write(root.join("handbook.adoc"), b"= Handbook\n")?;
        let text = "= Åtgärder\n".as_bytes();
        // A folder that isn't there yet is made for the document.
        let path = "parts/new ones/Åtgärder.adoc";
        assert_eq!(create(root, path, text)?, Some(hash(text)));
        assert_eq!(fs::read(root.join(path))?, text);
        assert!(document(root, path).is_ok());
        assert_eq!(create(root, "handbook.adoc", text)?, None);
        assert_eq!(create(root, path, b"= Other\n")?, None);
        assert_eq!(fs::read(root.join("handbook.adoc"))?, b"= Handbook\n");
        assert_eq!(fs::read(root.join(path))?, text);
        for path in [
            "../outside.adoc",
            "/outside.adoc",
            "parts/../../outside.adoc",
            ".hidden/notes.adoc",
            "parts/.notes.adoc",
            "parts//notes.adoc",
            "notes.png",
            "notes",
            "notes [draft].adoc",
            "",
        ] {
            assert!(create(root, path, text).is_err(), "{path}");
        }
        assert!(!root.join(".hidden").exists());
        assert!(!root.parent().unwrap().join("outside.adoc").exists());
        Ok(())
    }

    #[test]
    fn imported_files_keep_their_bytes_and_get_a_free_name() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        fs::write(root.join("book.adoc"), b"= Book\n")?;
        assert_eq!(
            import(root, "art/new", "Pump.png", b"one")?,
            "art/new/Pump.png"
        );
        // The same picture again is the same file. Another one gets a number.
        assert_eq!(
            import(root, "art/new", "Pump.png", b"one")?,
            "art/new/Pump.png"
        );
        assert_eq!(
            import(root, "art/new", "Pump.png", b"two")?,
            "art/new/Pump-2.png"
        );
        assert_eq!(
            import(root, "art/new", "Pump.png", b"two")?,
            "art/new/Pump-2.png"
        );
        assert_eq!(fs::read(root.join("art/new/Pump.png"))?, b"one");
        assert_eq!(fs::read(root.join("art/new/Pump-2.png"))?, b"two");
        // A name the project browser would hide is changed to one it shows.
        assert_eq!(
            import(root, "", "Screen [1] 50%?.png", b"three")?,
            "Screen -1- 50--.png"
        );
        assert_eq!(import(root, "", ".secret.csv", b"a,b")?, "secret.csv");
        let shown = list(root, "book.adoc", "", "images")?;
        assert_eq!(shown["entries"][1]["name"], "Screen -1- 50--.png");
        for (folder, name) in [
            ("..", "a.png"),
            ("/tmp", "a.png"),
            (".git", "a.png"),
            ("art//new", "a.png"),
            ("art{x}", "a.png"),
            ("", ""),
            ("", "..."),
        ] {
            assert!(import(root, folder, name, b"x").is_err(), "{folder} {name}");
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn new_files_never_follow_a_link_out_of_the_project() -> Result<()> {
        let outside = tempfile::tempdir()?;
        let project = tempfile::tempdir()?;
        let root = project.path();
        std::os::unix::fs::symlink(outside.path(), root.join("shared"))?;
        std::os::unix::fs::symlink(outside.path().join("a.png"), root.join("a.png"))?;
        assert!(create(root, "shared/notes.adoc", b"= Notes\n").is_err());
        assert!(import(root, "shared", "b.png", b"x").is_err());
        assert_eq!(import(root, "", "a.png", b"x")?, "a-2.png");
        assert_eq!(fs::read_dir(outside.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn any_file_is_replaced_only_as_it_was() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        let (plan, picture) = ("parts/plan.csv", "art/new/Å 1.png");
        fs::create_dir(root.join("parts"))?;
        fs::write(root.join(plan), b"a,b\r\n")?;
        // Nothing changes when the file isn't as it should be.
        assert!(!put(root, plan, None, b"new")?);
        for old in [&b"a,c\r\n"[..], b"", b"a,b\r\n\n"] {
            assert!(!put(root, plan, Some(old), b"new")?);
        }
        assert!(!put(root, picture, Some(b"x"), b"new")?);
        assert_eq!(fs::read(root.join(plan))?, b"a,b\r\n");
        assert!(!root.join("art").exists());

        assert!(put(root, plan, Some(b"a,b\r\n"), b"\0new")?);
        assert_eq!(fs::read(root.join(plan))?, b"\0new");
        assert!(put(root, picture, None, b"")?);
        assert_eq!(fs::read(root.join(picture))?, b"");
        assert_eq!(fs::read_dir(root.join("parts"))?.count(), 1);
        for path in [
            "",
            "/x.txt",
            "../x.txt",
            "parts/../x.txt",
            ".git/x",
            "a//b",
            "parts",
        ] {
            assert!(put(root, path, Some(b""), b"new").is_err(), "{path}");
        }
        assert!(put(root, ".git/x", None, b"new").is_err());
        assert!(!put(root, "parts", None, b"new")?);

        // Only what was made is removed again.
        assert!(!take_back(root, plan, b"\0ne")?);
        assert!(!take_back(root, "gone.txt", b"")?);
        assert!(remove_folder(root, "art").is_err());
        assert!(take_back(root, picture, b"")?);
        remove_folder(root, "art/new")?;
        remove_folder(root, "art")?;
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }

    #[test]
    fn another_spelling_of_a_name_can_be_the_same_file() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        fs::write(root.join("guide.txt"), b"one")?;
        if !root.join("Guide.txt").exists() {
            eprintln!("Skipped: needs a disk that ignores the case of letters");
            return Ok(());
        }
        assert!(!put(root, "Guide.txt", None, b"two")?);
        assert!(put(root, "Guide.txt", Some(b"one"), b"two")?);
        assert_eq!(fs::read(root.join("guide.txt"))?, b"two");
        let names: Vec<_> = fs::read_dir(root)?
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1);
        #[cfg(target_os = "macos")]
        assert_eq!(names[0], "guide.txt");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_keeps_its_permissions_and_links_stay() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let outside = tempfile::tempdir()?;
        fs::write(outside.path().join("x.txt"), b"theirs")?;
        let project = tempfile::tempdir()?;
        let root = project.path();
        fs::write(root.join("run.txt"), b"one")?;
        fs::set_permissions(root.join("run.txt"), fs::Permissions::from_mode(0o750))?;
        assert!(put(root, "run.txt", Some(b"one"), b"two")?);
        let mode = fs::metadata(root.join("run.txt"))?.permissions().mode();
        assert_eq!(mode & 0o777, 0o750);

        symlink(outside.path(), root.join("shared"))?;
        symlink(outside.path().join("x.txt"), root.join("x.txt"))?;
        symlink(outside.path().join("new.txt"), root.join("new.txt"))?;
        for path in ["shared/x.txt", "x.txt"] {
            assert!(put(root, path, Some(b"theirs"), b"mine").is_err(), "{path}");
            assert!(take_back(root, path, b"theirs").is_err(), "{path}");
        }
        assert!(put(root, "shared/new.txt", None, b"mine").is_err());
        assert!(!put(root, "new.txt", None, b"mine")?);
        assert_eq!(fs::read(outside.path().join("x.txt"))?, b"theirs");
        assert_eq!(fs::read_dir(outside.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn browse_read_and_replace_existing_files() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        let topic = "topics/Night shift.adoc";
        let manual = "guides/Å guide.asc";
        for dir in ["guides", "topics", "pictures"] {
            fs::create_dir(root.join(dir))?;
        }
        let original = b"= Night shift\r\n\r\nCheck the data.\r\n";
        fs::write(root.join(manual), b"= Guide\n")?;
        fs::write(root.join(topic), original)?;
        fs::write(root.join("topics/sample.rb"), b"puts 'test'\n")?;
        fs::write(root.join("pictures/Wall diagram.PNG"), b"png")?;
        let topics = list(root, manual, "topics", "documents")?;
        assert_eq!(
            topics["entries"],
            json!([{"path":topic,"target":"../topics/Night shift.adoc","name":"Night shift.adoc"}])
        );
        assert_eq!(resolve(root, manual, "../topics/Night shift.adoc")?, topic);
        assert!(resolve(root, manual, "../../escape.adoc").is_err());
        assert_eq!(
            list(root, manual, "topics", "resources")?["entries"][1]["target"],
            "../topics/sample.rb"
        );
        assert_eq!(
            list(root, topic, "pictures", "images")?["entries"][0]["target"],
            "../pictures/Wall diagram.PNG"
        );
        let updated = "= Revisión\r\n\r\nCheck.\r\n".as_bytes();
        let rev = hash(original);
        assert_eq!(save(root, topic, &rev, updated)?, Some(hash(updated)));
        assert_eq!(save(root, topic, &rev, updated)?, Some(hash(updated)));
        assert_eq!(save(root, topic, &rev, b"stale")?, None);
        assert_eq!(fs::read(root.join(topic))?, updated);
        assert!(save(root, "topics/missing.adoc", &rev, b"new").is_err());
        assert_eq!(fs::read_dir(root.join("topics"))?.count(), 2);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn locked_files_and_directory_junctions_are_protected() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("topics"))?;
        let path = root.join("topics/guide.asc");
        fs::write(&path, b"saved")?;
        let _lock = File::options().read(true).share_mode(1).open(&path)?;
        assert!(save(root, "topics/guide.asc", &hash(b"saved"), b"new").is_err());
        assert_eq!(fs::read(&path)?, b"saved");
        assert_eq!(fs::read_dir(root.join("topics"))?.count(), 1);
        assert!(
            std::process::Command::new("cmd.exe")
                .current_dir(root)
                .args(["/C", "mklink", "/J", "alias", "topics"])
                .status()?
                .success()
        );
        assert!(document(root, "alias/guide.asc").is_err());
        Ok(())
    }
}
