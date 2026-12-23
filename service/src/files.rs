//! Project-relative names, file access and revision-checked replacement.
use crate::{hash, relative};
use anyhow::{Context, Result, ensure};
#[cfg(unix)]
use rustix::fs::{Mode, OFlags, openat};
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
        let mut path = root.to_owned();
        #[cfg(unix)]
        let mut fd = File::open(root)?;
        if !folder.is_empty() {
            for name in folder.split('/') {
                ensure!(valid(name), "Invalid folder");
                path.push(name);
                #[cfg(unix)]
                {
                    fd = openat(
                        &fd,
                        name,
                        OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC,
                        Mode::empty(),
                    )?
                    .into();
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
    let recheck = || -> Result<bool> {
        let mut current = dir.open(name)?;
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
        Ok(latest == bytes)
    };
    #[cfg(unix)]
    {
        use rustix::fs::{AtFlags, renameat, unlinkat};
        let tmp = format!(".asciidoc-editor-{}", crate::token());
        let mut out: File = openat(
            &dir.fd,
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
            renameat(&dir.fd, &tmp, &dir.fd, name)?;
            Ok(true)
        })();
        if !matches!(result, Ok(true)) {
            let _ = unlinkat(&dir.fd, &tmp, AtFlags::empty());
        }
        if !result? {
            return Ok(None);
        }
    }
    #[cfg(windows)]
    {
        let mut out = tempfile::NamedTempFile::new_in(&dir.path)?;
        out.write_all(data)?;
        out.as_file().sync_all()?;
        if !recheck()? {
            return Ok(None);
        }
        out.persist(dir.path.join(name))?;
    }
    Ok(Some(hash(data)))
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
