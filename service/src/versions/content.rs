//! What tells the contents of files apart, and the pointers that Git LFS
//! records in the place of large files.
use super::state::Project;
use crate::{files, hash};
use regex::bytes::{Captures, Regex};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Write},
    sync::LazyLock,
};

/// Larger files are compared by their size alone. Git writes a recorded file to
/// the disk first, and a small history can hold one that would fill it.
const LONGEST: u64 = 4 << 30;
/// Longer files are never LFS pointers.
pub(super) const LONGEST_POINTER: u64 = 1024;

/// Something that is the same for two files only when their content is. Git can
/// change the line endings of a text on its way to the folder and back, so in
/// a text, meaning a file without a NUL byte, both kinds count as the same.
#[derive(Default)]
pub(super) struct Content {
    plain: Sha256,
    /// The same with every CRLF as LF, until a NUL byte is found.
    text: Sha256,
    binary: bool,
    /// The last piece ended with a CR, which isn't in `text` yet.
    cr: bool,
}

impl Content {
    fn add(&mut self, piece: &[u8]) {
        self.plain.update(piece);
        self.binary = self.binary || piece.contains(&0);
        if self.binary || piece.is_empty() {
            return;
        }
        if self.cr && piece[0] != b'\n' {
            self.text.update(b"\r");
        }
        self.cr = piece.ends_with(b"\r");
        let mut rest = &piece[..piece.len() - usize::from(self.cr)];
        while let Some(at) = rest.windows(2).position(|two| two == b"\r\n") {
            self.text.update(&rest[..at]);
            rest = &rest[at + 1..];
        }
        self.text.update(rest);
    }

    /// The SHA-256 of the bytes, and what to compare.
    fn finish(mut self) -> (String, String) {
        let plain = format!("{:x}", self.plain.finalize());
        if self.binary {
            return (plain.clone(), plain);
        }
        if self.cr {
            self.text.update(b"\r");
        }
        (plain, format!("{:x}", self.text.finalize()))
    }
}

impl Write for Content {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        self.add(piece);
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What to compare for all that `from` holds, read in pieces.
pub(super) fn of_reader(mut from: impl Read) -> io::Result<String> {
    let mut content = Content::default();
    io::copy(&mut from, &mut content)?;
    Ok(content.finish().1)
}

/// True for a picture that isn't text itself. Every byte of it counts.
pub(super) fn is_picture(path: &str) -> bool {
    let mime = files::mime(path.rsplit('/').next().unwrap_or_default());
    mime.is_some_and(|mime| mime.starts_with("image/") && mime != "image/svg+xml")
}

/// True for a text, which loses nothing when only its line endings change. The
/// editor's own kinds of text can have any encoding. Without a NUL byte,
/// something else, a small PDF for example, can still be no text.
pub(super) fn is_text(path: &str, content: &[u8]) -> bool {
    has_text(path, content).unwrap_or(false)
}

/// The same for all that `from` holds, read in pieces.
pub(super) fn has_text(path: &str, mut from: impl Read) -> io::Result<bool> {
    if is_picture(path) {
        return Ok(false);
    }
    let any_encoding = files::draft(path.rsplit('/').next().unwrap_or_default());
    let mut piece = vec![0; 1 << 16];
    // A letter of several bytes can go on in the next piece.
    let mut begun = 0;
    loop {
        let read = from.read(&mut piece[begun..])?;
        if read == 0 {
            return Ok(any_encoding || begun == 0);
        }
        let known = &piece[..begun + read];
        if known[begun..].contains(&0) {
            return Ok(false);
        }
        if any_encoding {
            continue;
        }
        let end = match std::str::from_utf8(known) {
            Ok(_) => known.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => return Ok(false),
        };
        let rest = end..known.len();
        begun = rest.len();
        piece.copy_within(rest, 0);
    }
}

/// True for two texts that are the same apart from line endings.
pub(super) fn same_text(path: &str, one: &[u8], other: &[u8]) -> bool {
    let compared = |content: &[u8]| {
        let mut all = Content::default();
        all.add(content);
        all.finish().1
    };
    is_text(path, one) && is_text(path, other) && compared(one) == compared(other)
}

/// The same for a text in which Git can fill in `$Id$`. In `given` it has filled
/// in `id`. The other text can still have the mark of an older version.
pub(super) fn same_marked_text(path: &str, given: &[u8], id: &str, other: &[u8]) -> bool {
    static MARK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\$Id: ([0-9a-f]{64}|[0-9a-f]{40}) \$").unwrap());
    let empty = |text: &[u8], only: Option<&str>| {
        let mark = |mark: &Captures| match only {
            Some(id) if mark[1] != *id.as_bytes() => mark[0].to_vec(),
            _ => b"$Id$".to_vec(),
        };
        MARK.replace_all(text, mark).into_owned()
    };
    same_text(path, &empty(given, Some(id)), &empty(other, None)) || same_text(path, given, other)
}

/// The same for a file that is too large to read. Both a version and the folder
/// must use it, or the file would always look replaced.
pub(super) fn of_size(size: u64) -> Option<String> {
    (size > LONGEST).then(|| format!("size {size}"))
}

/// A small file that stands for a large one, which Git LFS keeps elsewhere.
#[derive(Debug, PartialEq)]
pub(super) struct Pointer {
    /// The SHA-256 of what Git LFS keeps, and its size.
    oid: String,
    pub size: u64,
    /// The SHA-256 of the file before a program changed it for Git LFS. The
    /// editor doesn't run such a program, so it can't have the file back.
    original: Option<String>,
}

impl Pointer {
    pub fn read(content: &[u8]) -> Option<Self> {
        if content.len() as u64 > LONGEST_POINTER {
            return None;
        }
        let mut lines = std::str::from_utf8(content).ok()?.lines().peekable();
        // The last two are from before Git LFS had its name.
        let known = [
            "version https://git-lfs.github.com/spec/v1",
            "version https://hawser.github.com/spec/v1",
            "version http://git-media.io/v/2",
        ];
        if !known.contains(&lines.next()?) {
            return None;
        }
        let mut original = None;
        // Each line has what one program was given, so the first has the file.
        while let Some(line) = lines.next_if(|line| line.starts_with("ext-")) {
            let given = line.split_once(" sha256:").and_then(|(_, id)| sha256(id))?;
            original.get_or_insert(given);
        }
        let oid = sha256(lines.next()?.strip_prefix("oid sha256:")?)?;
        let size = lines.next()?.strip_prefix("size ")?.parse().ok()?;
        lines.next().is_none().then_some(Self {
            oid,
            size,
            original,
        })
    }

    /// The file, when it is on this computer with the right content. It's never
    /// read through a link.
    pub fn content(&self, project: &Project) -> Option<Vec<u8>> {
        if self.original.is_some() {
            return None;
        }
        project.lfs_files(&self.oid).find_map(|file| {
            let mut content = Vec::new();
            file.take(self.size + 1).read_to_end(&mut content).ok()?;
            (hash(&content) == self.oid).then_some(content)
        })
    }

    /// The same for a file as Git LFS reads it, which isn't strict about spaces
    /// and line endings. `Err` for one that only looks like it.
    pub fn read_loosely(content: &[u8]) -> Result<Option<Self>, ()> {
        let text = String::from_utf8_lossy(content);
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let text = lines.collect::<Vec<_>>().join("\n");
        if !text.starts_with("version ") || !text.contains("\noid ") {
            return Ok(None);
        }
        Self::read(text.as_bytes()).ok_or(()).map(Some)
    }

    /// True when Git LFS has the file with the right content.
    pub fn is_here(&self, project: &Project) -> bool {
        self.original.is_none()
            && project
                .lfs_file(&self.oid)
                .is_some_and(|file| self.contents(file).is_some())
    }

    /// What to compare for the content of `file`, if it's the right one.
    fn contents(&self, file: File) -> Option<String> {
        let mut content = Content::default();
        io::copy(&mut file.take(self.size + 1), &mut content).ok()?;
        let (plain, compared) = content.finish();
        (plain == self.oid).then_some(compared)
    }

    /// What to compare for the file. Without the file itself, line endings
    /// count, because only its SHA-256 is known.
    pub fn compared(&self, project: Option<&Project>) -> String {
        if let Some(original) = &self.original {
            return original.clone();
        }
        if let Some(size) = of_size(self.size) {
            return size;
        }
        let read = |project: &Project| {
            let mut files = project.lfs_files(&self.oid);
            files.find_map(|file| self.contents(file))
        };
        let found = project.and_then(read);
        found.unwrap_or_else(|| self.oid.clone())
    }
}

fn sha256(id: &str) -> Option<String> {
    let hex = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    (id.len() == 64 && id.bytes().all(hex)).then(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_make_no_difference() {
        for (bytes, compared) in [
            (&b""[..], &b""[..]),
            (b"a\r\nb\r\n", b"a\nb\n"),
            (b"a\nb\n", b"a\nb\n"),
            (b"\r\r\n\r", b"\r\n\r"),
            (b"\r", b"\r"),
            (b"a\rb", b"a\rb"),
            (b"\r\n\r\n", b"\n\n"),
            (b"a\r\nb\r\0\r\n", b"a\r\nb\r\0\r\n"),
            (b"a\r\n\0", b"a\r\n\0"),
        ] {
            for first in 0..=bytes.len() {
                for second in first..=bytes.len() {
                    let mut content = Content::default();
                    content.add(&bytes[..first]);
                    content.add(&bytes[first..second]);
                    content.add(&bytes[second..]);
                    let expected = (hash(bytes), hash(compared));
                    assert_eq!(content.finish(), expected, "{bytes:?} {first} {second}");
                }
            }
            assert_eq!(of_reader(bytes).unwrap(), hash(compared));
        }
        // Longer than one piece, with the NUL byte at the end.
        let mut long = b"0123456\r\n".repeat(30_000);
        assert_ne!(of_reader(&long[..]).unwrap(), hash(&long));
        long.push(0);
        assert_eq!(of_reader(&long[..]).unwrap(), hash(&long));
    }

    #[test]
    fn only_the_editors_texts_can_have_any_encoding() {
        let latin = b"Caf\xe9\r\n";
        assert!(is_text("a/b.adoc", latin) && !is_text("a/b.csv", latin));
        assert!(is_text("b.csv", "Café\r\n".as_bytes()) && is_text("b.pdf", b""));
        assert!(!is_text("b.adoc", b"a\0") && !is_text("b.png", b"a"));
        // A letter that isn't whole at the end, or that is in two pieces.
        assert!(!is_text("b.csv", b"Caf\xc3") && is_text("b.txt", b"Caf\xc3"));
        for before in 65_530..65_540 {
            let mut long = "a".repeat(before) + "€å";
            assert!(is_text("b.csv", long.as_bytes()), "{before}");
            long.push('\0');
            assert!(!is_text("b.csv", long.as_bytes()), "{before}");
        }
    }

    #[test]
    fn only_the_mark_of_a_version_can_differ() {
        let (id, old) = ("0b".repeat(20), "1c".repeat(32));
        let text = |mark: &str, end: &str| format!("= A{end}$Id: {mark} ${end}").into_bytes();
        let same = |given: &[u8], other: &[u8]| same_marked_text("a.adoc", given, &id, other);
        assert!(same(&text(&id, "\n"), &text(&old, "\n")));
        assert!(same(&text(&id, "\n"), &text(&old, "\r\n")));
        assert!(same(&text(&old, "\n"), &text(&old, "\r\n")));
        // Without a rule, the mark in a version is just a part of the text.
        assert!(!same(&text(&old, "\n"), &text(&id, "\n")));
        assert!(!same(&text(&id, "\n"), &text("my words", "\n")));
        assert!(!same(&text(&id, "\n"), &text(&old, "\n\n")));
        assert!(!same_marked_text(
            "p.png",
            &text(&id, "\n"),
            &id,
            &text(&old, "\n")
        ));
    }

    #[test]
    fn only_whole_pointers_are_pointers() {
        let (oid, given) = ("0123456789abcdef".repeat(4), "ab".repeat(32));
        const NOW: &str = "https://git-lfs.github.com/spec/v1";
        let text = |version: &str, oid: &str, rest: &str| {
            format!("version {version}\noid sha256:{oid}\nsize {rest}")
        };
        let programs = |first: &str| {
            let lines = format!("ext-0-a sha256:{first}\next-1-b sha256:{oid}\noid ");
            text(NOW, &oid, "12\n").replace("oid ", &lines)
        };
        let good = |text: String, original: Option<&String>| {
            let expected = Pointer {
                oid: oid.clone(),
                size: 12,
                original: original.cloned(),
            };
            assert_eq!(Pointer::read(text.as_bytes()), Some(expected), "{text}");
        };
        good(text(NOW, &oid, "12\n"), None);
        good(text(NOW, &oid, "12\n").replace('\n', "\r\n"), None);
        good(
            text("https://hawser.github.com/spec/v1", &oid, "12\n"),
            None,
        );
        good(text("http://git-media.io/v/2", &oid, "12\n"), None);
        good(programs(&given), Some(&given));
        for bad in [
            String::new(),
            text("https://example.com/spec/v1", &oid, "12\n"),
            text(NOW, &oid[1..], "12\n"),
            text(NOW, &oid.to_uppercase(), "12\n"),
            text(NOW, &format!("../{}", &oid[3..]), "12\n"),
            text(NOW, &oid, "-1\n"),
            text(NOW, &oid, "12\nMore text\n"),
            text(NOW, &oid, &format!("12\n{}", " ".repeat(1024))),
            programs("x"),
        ] {
            assert_eq!(Pointer::read(bad.as_bytes()), None, "{bad}");
        }
    }
}
