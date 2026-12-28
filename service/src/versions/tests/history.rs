use super::*;
use crate::hash;
use std::{
    collections::{BTreeMap, HashMap},
    io::{Seek, SeekFrom, Write},
};

pub(super) fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// The whole timeline of `files`, or of the project.
pub(super) fn list(versions: &Versions, files: Option<&[&str]>) -> Vec<Version> {
    let files = files.map(strings);
    let line = versions.reading_line().unwrap();
    let page = versions.list(&line, files.as_deref(), None).unwrap();
    assert!(!page.more);
    page.versions
}

pub(super) fn notes(versions: &[Version]) -> Vec<&str> {
    versions.iter().map(|v| v.note.as_str()).collect()
}

pub(super) fn read(versions: &Versions, id: &str, path: &str) -> Option<String> {
    let (_, bytes) = versions.read(id, path).unwrap()?;
    Some(String::from_utf8(bytes).unwrap())
}

fn pictures(
    versions: &Versions,
    id: Option<&str>,
    paths: &[&str],
) -> BTreeMap<String, Option<String>> {
    versions.pictures(id, &strings(paths)).unwrap()
}

fn unreadable<T>(path: &str) -> Result<T, Problem> {
    Err(Problem(404, NOT_READABLE.replace("{}", path)))
}

pub(super) fn pointer(content: &str) -> String {
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        hash(content),
        content.len()
    )
}

/// Where a history keeps the content of an LFS file.
pub(super) fn stored(root: &Path, content: &str) -> PathBuf {
    let id = hash(content);
    root.join(".git/lfs/objects")
        .join(&id[..2])
        .join(&id[2..4])
        .join(id)
}

#[test]
fn a_timeline_has_only_the_documents_versions() {
    let Some(f) = fixture() else { return };
    let (a, b, c, pic) = ("book/a.adoc", "notes/b.asc", "c.txt", "art/pump.png");
    let (root, versions) = f.started("T", &[(a, "= A\n"), (b, "= B\n"), (pic, "1")]);
    write(&root, b, "= B2\n");
    save(&versions, "b only", &[b]).unwrap();
    write(&root, a, "= A2\n");
    write(&root, b, "= B3\n");
    write(&root, c, "= C\n");
    let all = save(&versions, "a + b + c", &[a, b, c]).unwrap();
    write(&root, pic, "2");
    let last = save(&versions, "pic only", &[pic]).unwrap();

    let listed = list(&versions, Some(&[a, pic]));
    assert_eq!(notes(&listed), ["pic only", "a + b + c", FIRST_VERSION]);
    assert_eq!(listed[0], last);
    let counts: Vec<_> = listed
        .iter()
        .map(|v| (v.files, v.other_documents))
        .collect();
    // The first one has the settings file too, which isn't a document.
    assert_eq!(counts, [(1, 0), (3, 2), (4, 1)]);

    let whole = list(&versions, None);
    assert_eq!(whole.len(), 4);
    assert_eq!(whole[1], all);
    assert_eq!(list(&versions, Some(&[])), []);
    assert_eq!(list(&versions, Some(&["never.adoc"])), []);
    // A folder outside the project, and names that no file here can have.
    let line = versions.line().unwrap();
    for name in [
        "../a.adoc",
        "",
        "/a.adoc",
        "a\nb.adoc",
        ".git/config",
        "a//b",
    ] {
        assert_eq!(
            versions.list(&line, Some(&strings(&[a, name])), None),
            unreadable(name)
        );
    }
}

#[test]
fn a_long_timeline_continues_where_it_stopped() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("L", &[("a.ad", "= A\n"), ("b.txt", "= B\n")]);
    for number in 2..=120 {
        write(&root, "a.ad", &format!("= A {number}\n"));
        if number % 40 == 0 {
            write(&root, "b.txt", &format!("= B {number}\n"));
        }
        f.git(&root, &["commit", "-qam", &number.to_string()]);
    }
    let line = versions.reading_line().unwrap();
    let a = strings(&["a.ad"]);
    for files in [None, Some(&a[..])] {
        let mut before: Option<String> = None;
        let mut all = Vec::new();
        for (length, more) in [(50, true), (50, true), (20, false)] {
            let page = versions.list(&line, files, before.as_deref()).unwrap();
            assert_eq!((page.versions.len(), page.more), (length, more));
            before = page.versions.last().map(|v| v.id.clone());
            all.extend(page.versions);
        }
        let numbers: Vec<_> = (2..=120).rev().map(|n| n.to_string()).collect();
        assert_eq!(notes(&all)[..119], numbers);
        assert_eq!(notes(&all)[119], "one");
        let end = versions.list(&line, files, before.as_deref()).unwrap();
        assert_eq!((end.versions, end.more), (vec![], false));
    }
    // Exactly one page has nothing after it.
    let fiftieth = f.git(&root, &["rev-parse", "HEAD~69"]);
    let page = versions.list(&line, None, Some(&fiftieth)).unwrap();
    assert_eq!((page.versions.len(), page.more), (50, false));
    let few = list(&versions, Some(&["b.txt"]));
    assert_eq!(notes(&few), ["120", "80", "40", "one"]);
    assert_eq!(few[0].other_documents, 1);
}

#[test]
fn a_merged_history_is_one_line() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("M", &[("a.adoc", "= A\n"), ("b.asc", "= B\n")]);
    f.git(&root, &["switch", "-q", "-c", "side"]);
    for text in ["= A2\n", "= A3\n"] {
        write(&root, "a.adoc", text);
        write(&root, "c.txt", text);
        f.git(&root, &["add", "."]);
        f.git(&root, &["commit", "-q", "-m", "side"]);
    }
    f.git(&root, &["switch", "-q", "trunk"]);
    write(&root, "b.asc", "= B2\n");
    f.git(&root, &["commit", "-qam", "two"]);
    f.git(&root, &["merge", "-q", "-m", "together", "side"]);
    let all = list(&versions, None);
    assert_eq!(notes(&all), ["together", "two", "one"]);
    assert_eq!(all[0].files, 2);
    let a = list(&versions, Some(&["a.adoc"]));
    assert_eq!(notes(&a), ["together", "one"]);
    assert_eq!((a[0].files, a[0].other_documents), (2, 1));
    assert_eq!(notes(&list(&versions, Some(&["b.asc"]))), ["two", "one"]);
    assert_eq!(read(&versions, &all[1].id, "a.adoc").unwrap(), "= A\n");
    // A version from the other side is in the project's history too.
    let side = f.git(&root, &["rev-parse", "side~1"]);
    assert_eq!(read(&versions, &side, "a.adoc").unwrap(), "= A2\n");
}

#[test]
fn a_note_is_the_first_line_and_only_the_app_marks_versions() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("K", &[("a.adoc", "= A\n")]);
    let mut number = 0;
    let mut edit = || {
        number += 1;
        write(&root, "a.adoc", &format!("= A{number}\n"));
    };
    let files = strings(&["a.adoc"]);
    let line = versions.line().unwrap();
    for (note, kind) in [
        ("Before restoring", VersionKind::BeforeRestoring),
        ("Restored “First version”", VersionKind::Restored),
        // A writer can choose the same words as the mark.
        ("AsciiDoc-Editor-Kind: first", VersionKind::Saved),
    ] {
        edit();
        let saved = versions.save(&line, &kim(), note, &files, kind.clone());
        assert_eq!(saved.unwrap().kind, kind);
        let top = list(&versions, None).remove(0);
        assert_eq!((top.note.as_str(), top.kind), (note, kind));
        assert_eq!(top.author, "Kim Berg");
    }
    // Messages of other tools, also ones that look like the list itself.
    for (message, note) in [
        ("Långt namn\nand more\n\nText.\n", "Långt namn"),
        ("One\n\nAsciiDoc-Editor-Kind: first\n\nMore\n", "One"),
        ("One\nAsciiDoc-Editor-Kind: first\n", "One"),
        // Several versions joined into one.
        ("One\n\nTwo\n\nAsciiDoc-Editor-Kind: first\n", "One"),
        ("One\nmore\n\nAsciiDoc-Editor-Kind: first\n", "One"),
        ("One\n\n\nAsciiDoc-Editor-Kind: restored\n", "One"),
        ("One\n\nAsciiDoc-Editor-Kind: restored\n\n", "One"),
        ("One\n\nAsciiDoc-Editor-Kind: other\n", "One"),
        (
            ":100644 100644 1 2 M\n\n:000000 100644 1 2 A\n",
            ":100644 100644 1 2 M",
        ),
        ("\n\n  Late  \n", "Late"),
        ("", ""),
    ] {
        edit();
        let file = f.dir.path().join("message");
        fs::write(&file, message).unwrap();
        let args = [
            "commit",
            "-qa",
            "--cleanup=verbatim",
            "--allow-empty-message",
            "-F",
            file.to_str().unwrap(),
        ];
        f.git(&root, &args);
        let top = list(&versions, None).remove(0);
        assert_eq!((top.note.as_str(), top.kind), (note, VersionKind::Saved));
        assert_eq!((top.files, top.author.as_str()), (1, "Robin"));
    }
    let all = list(&versions, None);
    assert_eq!(all.len(), 15);
    assert_eq!(all[14].kind, VersionKind::First);
}

#[test]
fn a_timeline_is_there_before_and_without_turning_on() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("F", &[("a.adoc", "= A\n")]);
    assert!(matches!(is(&versions), Availability::Found { .. }));
    let found = list(&versions, None);
    assert_eq!(notes(&found), ["one"]);
    assert_eq!(read(&versions, &found[0].id, "a.adoc").unwrap(), "= A\n");

    versions.adopt("a.adoc").unwrap();
    f.git(&root, &["switch", "-q", "-c", "other"]);
    write(&root, "a.adoc", "= Other\n");
    f.git(&root, &["commit", "-qam", "other"]);
    let other = f.git(&root, &["rev-parse", "HEAD"]);
    assert!(matches!(is(&versions), Availability::Paused { .. }));
    assert_eq!(list(&versions, None), found);
    assert_eq!(
        versions.read(&other, "a.adoc"),
        Err(Problem(404, NO_VERSION.into()))
    );

    // A history without versions, and one whose own line is gone.
    let empty = f.project("E", &[("b.txt", "= B\n")]);
    f.git(&empty, &["init", "-q", "-b", "trunk"]);
    assert_eq!(list(&f.versions(&empty), None), []);
    f.git(&root, &["branch", "-q", "-D", "trunk"]);
    assert_eq!(list(&versions, None), []);
    let plain = f.versions(&f.project("P", &[]));
    let not_on = Problem::new(NOT_ON);
    assert_eq!(plain.read(&other, "a.adoc"), Err(not_on));
}

#[test]
fn a_subfolder_has_its_own_timeline() {
    let Some(f) = fixture() else { return };
    let (top, _) = f.found("S", &[("x.txt", "x\n"), ("docs/ett/a.adoc", "= A\n")]);
    let change = |path: &str, note: &str| {
        write(&top, path, note);
        f.git(&top, &["add", "."]);
        f.git(&top, &["commit", "-q", "-m", note]);
    };
    change("x.txt", "outside");
    write(&top, "x.txt", "more\n");
    write(&top, "docs/ett/a.adoc", "= A2\n");
    change("docs/ett/art/p.png", "both");
    let versions = f.versions(&top.join("docs/ett"));
    let all = list(&versions, None);
    assert_eq!(notes(&all), ["both", "one"]);
    assert_eq!((all[0].files, all[1].files), (2, 1));
    let picture = list(&versions, Some(&["art/p.png"]));
    assert_eq!(notes(&picture), ["both"]);
    assert_eq!((picture[0].files, picture[0].other_documents), (2, 1));
    // The same name outside the project isn't the project's file.
    assert_eq!(list(&versions, Some(&["x.txt"])), []);
    assert_eq!(read(&versions, &all[0].id, "x.txt"), None);
    assert_eq!(read(&versions, &all[1].id, "a.adoc").unwrap(), "= A\n");
    let ids = pictures(&versions, Some(&all[0].id), &["art/p.png", "x.txt"]);
    assert_eq!(ids["art/p.png"], Some(hash("both")));
    assert_eq!(ids["x.txt"], None);
    // From before the folder was there.
    f.git(&top, &["rm", "-q", "-r", "docs"]);
    f.git(&top, &["commit", "-q", "-m", "gone"]);
    fs::create_dir_all(top.join("docs/ett")).unwrap();
    let gone = list(&versions, None);
    assert_eq!((gone[0].note.as_str(), gone[0].files), ("gone", 2));
    assert_eq!(read(&versions, &gone[0].id, "a.adoc"), None);
}

#[test]
fn old_files_are_read_as_they_were() {
    let Some(f) = fixture() else { return };
    let names = ["Översikt 2.adoc", "-dash.txt", "it's/#1 100%.asc"];
    let (root, versions) = f.started("R", &[("a.adoc", "= A\r\nx\n"), ("p.png", "\0\r\n\n")]);
    for name in names {
        write(&root, name, name);
    }
    write(&root, "empty.ad", "");
    let mut files = names.to_vec();
    files.push("empty.ad");
    let second = save(&versions, "More", &files).unwrap().id;
    let first = list(&versions, None).pop().unwrap().id;
    fs::remove_file(root.join("a.adoc")).unwrap();
    write(&root, "p.png", "new");
    let third = save(&versions, "Gone", &["a.adoc", "p.png"]).unwrap().id;

    for id in [&first, &second] {
        assert_eq!(read(&versions, id, "a.adoc").unwrap(), "= A\r\nx\n");
        assert_eq!(read(&versions, id, "p.png").unwrap(), "\0\r\n\n");
    }
    assert_eq!(read(&versions, &third, "a.adoc"), None);
    assert_eq!(read(&versions, &third, "p.png").unwrap(), "new");
    for name in names {
        assert_eq!(read(&versions, &first, name), None);
        assert_eq!(read(&versions, &third, name).unwrap(), name);
        assert_eq!(notes(&list(&versions, Some(&[name]))), ["More"]);
    }
    assert_eq!(read(&versions, &second, "empty.ad").unwrap(), "");
    // A folder isn't a file, and nothing is below a file.
    assert_eq!(read(&versions, &second, "it's"), None);
    assert_eq!(read(&versions, &second, "a.adoc/b.txt"), None);
}

#[test]
fn names_with_combining_accents_are_found() {
    let Some(f) = fixture() else { return };
    // As a Mac folder can list them. Its Git records them composed.
    let (name, picture) = ("Cafe\u{301}/Re\u{301}sume\u{301}.asc", "a\u{30a}.png");
    let (_, versions) = f.started("N", &[("m.adoc", "= M\n"), (name, "= R\n"), (picture, "p")]);
    let versions_of = list(&versions, Some(&[name]));
    assert_eq!(notes(&versions_of), [FIRST_VERSION]);
    // The document itself, but not the other one.
    assert_eq!(versions_of[0].other_documents, 1);
    let id = &versions_of[0].id;
    assert_eq!(read(&versions, id, name).unwrap(), "= R\n");
    for id in [None, Some(id.as_str())] {
        assert_eq!(
            pictures(&versions, id, &[picture, "m.adoc"])[picture],
            Some(hash("p"))
        );
    }
}

#[test]
fn a_missing_lfs_picture_is_named() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started(
        "G",
        &[("a.adoc", "= A\n"), ("img/p.png", &pointer("picture"))],
    );
    let id = list(&versions, None)[0].id.clone();
    let missing = || Err(Problem(409, NOT_HERE.replace("{}", "img/p.png")));
    let old = || versions.read(&id, "img/p.png");
    assert_eq!(old(), missing());
    // Its content is known all the same.
    let ids = pictures(&versions, Some(&id), &["img/p.png"]);
    assert_eq!(ids["img/p.png"], Some(hash("picture")));
    assert_eq!(pictures(&versions, None, &["img/p.png"]), ids);
    write(&root, "img/p.png", "picture");
    assert_eq!(pictures(&versions, None, &["img/p.png"]), ids);

    let object = stored(&root, "picture");
    fs::create_dir_all(&object).unwrap();
    assert_eq!(old(), missing());
    fs::remove_dir(&object).unwrap();
    for wrong in ["Picture", "pict"] {
        fs::write(&object, wrong).unwrap();
        assert_eq!(old(), missing());
    }
    #[cfg(unix)]
    {
        fs::remove_file(&object).unwrap();
        let outside = f.dir.path().join("outside");
        fs::write(&outside, "picture").unwrap();
        std::os::unix::fs::symlink(outside, &object).unwrap();
        assert_eq!(old(), missing());
        fs::remove_file(&object).unwrap();
    }
    fs::write(&object, "picture").unwrap();
    let found = Ok(Some(("img/p.png".to_owned(), b"picture".to_vec())));
    assert_eq!(old(), found);

    // A folder that shares its history finds the same content.
    f.git(&root, &["worktree", "add", "-q", "-b", "other", "../G2"]);
    let second = f.versions(&f.dir.path().join("G2"));
    let id = f.git(&root, &["rev-parse", "other"]);
    f.git(&root, &["config", "--unset", "asciidoc-editor.branch"]);
    f.git(&root, &["switch", "-q", "--detach"]);
    assert_eq!(second.read(&id, "img/p.png"), found);
}

#[test]
fn very_large_files_are_not_read() {
    let Some(f) = fixture() else { return };
    let large = crate::http::LARGEST_IMPORT + 1;
    let long = pointer("x").replace("size 1\n", &format!("size {large}\n"));
    let root = f.project("Z", &[("a.adoc", "= A\n"), ("film.mp4", &long)]);
    let file = fs::File::create(root.join("raw.mp4")).unwrap();
    file.set_len(large as u64).unwrap();
    f.git(&root, &["init", "-q", "-b", "trunk"]);
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "one"]);
    let versions = f.versions(&root);
    let id = list(&versions, None)[0].id.clone();
    for name in ["film.mp4", "raw.mp4"] {
        let message = TOO_LARGE.replace("{}", name);
        assert_eq!(versions.read(&id, name), Err(Problem(413, message)));
    }
}

#[test]
fn large_files_are_compared_by_content() {
    let Some(f) = fixture() else { return };
    // More than is read at once.
    let (root, versions) = f.found("G3", &[("a.adoc", "= A\n"), ("clip.webm", "")]);
    let clip = root.join("clip.webm");
    let mut file = fs::File::options().write(true).open(clip).unwrap();
    file.set_len((64 << 20) + 1).unwrap();
    f.git(&root, &["commit", "-qam", "clip"]);
    let id = list(&versions, None)[0].id.clone();
    let names = ["a.adoc", "clip.webm"];
    let old = pictures(&versions, Some(&id), &names);
    assert_eq!(old["a.adoc"], Some(hash("= A\n")));
    assert!(old["clip.webm"].is_some());
    assert_eq!(old, pictures(&versions, None, &names));
    // The same size, with a change at the end.
    file.seek(SeekFrom::End(-1)).unwrap();
    file.write_all(b"x").unwrap();
    let now = pictures(&versions, None, &names);
    assert_ne!(old["clip.webm"], now["clip.webm"]);
}

#[test]
fn files_too_large_to_compare_go_by_their_size() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("U", &[("a.adoc", "= A\n")]);
    // Only the start of a recorded file that says how long it is: 5 GB, in one
    // stored block of zlib data. Reading any of it would fail.
    let header = b"blob 5000000000\0";
    let mut object = vec![
        0x78,
        0x01,
        0x01,
        header.len() as u8,
        0,
        !(header.len() as u8),
        0xff,
    ];
    object.extend(header);
    let id = "5".repeat(40);
    let folder = root.join(".git/objects/55");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(&id[2..]), object).unwrap();
    let entry = format!("100644,{id},huge.mov");
    f.git(&root, &["update-index", "--add", "--cacheinfo", &entry]);
    f.git(&root, &["commit", "-q", "-m", "huge"]);
    let version = f.git(&root, &["rev-parse", "HEAD"]);
    let old = pictures(&versions, Some(&version), &["huge.mov"]);
    let file = fs::File::create(root.join("huge.mov")).unwrap();
    file.set_len(5_000_000_000).unwrap();
    assert!(old["huge.mov"].is_some());
    assert_eq!(old, pictures(&versions, None, &["huge.mov"]));
    file.set_len(5_000_000_001).unwrap();
    assert_ne!(old, pictures(&versions, None, &["huge.mov"]));
}

#[test]
fn line_endings_alone_do_not_replace_a_picture() {
    let Some(f) = fixture() else { return };
    let (lf, crlf) = ("<svg>\n<g/>\n</svg>\n", "<svg>\r\n<g/>\r\n</svg>\r\n");
    // A project that records LF, with CRLF in the folder.
    let (root, versions) = f.found("W", &[(".gitattributes", "* text=auto\n"), ("p.svg", crlf)]);
    let recorded = f.git(&root, &["cat-file", "-s", "HEAD:p.svg"]);
    assert_eq!(recorded, lf.len().to_string());
    // A computer that converts, with LF in the folder.
    let (other, converting) = f.found("V", &[("art/p.svg", lf)]);
    f.git(&other, &["config", "core.autocrlf", "true"]);
    for (versions, name) in [(&versions, "p.svg"), (&converting, "art/p.svg")] {
        let id = list(versions, None)[0].id.clone();
        let old = pictures(versions, Some(&id), &[name]);
        assert_eq!(old, pictures(versions, None, &[name]));
    }
    write(&root, "p.svg", &crlf.replace("<g/>", "<a/>"));
    let id = list(&versions, None)[0].id.clone();
    assert_ne!(
        pictures(&versions, Some(&id), &["p.svg"]),
        pictures(&versions, None, &["p.svg"])
    );
    // In a picture that isn't text, these bytes can mean anything.
    write(&root, "b.png", "\0\r\n");
    write(&root, "c.png", "\0\n");
    let ids = pictures(&versions, None, &["b.png", "c.png"]);
    assert_eq!(ids["b.png"], Some(hash("\0\r\n")));
    assert_eq!(ids["c.png"], Some(hash("\0\n")));
}

#[test]
fn an_lfs_picture_that_is_text_is_compared_as_text() {
    let Some(f) = fixture() else { return };
    let text = "<svg>\r\n</svg>\r\n";
    let (root, versions) = f.found("J", &[("p.svg", &pointer(text))]);
    let id = list(&versions, None)[0].id.clone();
    let object = stored(&root, text);
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(&object, text).unwrap();
    let old = pictures(&versions, Some(&id), &["p.svg"]);
    // The folder has the pointer, and then the picture.
    assert_eq!(pictures(&versions, None, &["p.svg"]), old);
    write(&root, "p.svg", text);
    assert_eq!(pictures(&versions, None, &["p.svg"]), old);
    // What isn't the content it should be tells nothing.
    fs::write(&object, "<svg>").unwrap();
    assert_eq!(
        pictures(&versions, Some(&id), &["p.svg"])["p.svg"],
        Some(hash(text))
    );
}

#[test]
fn an_lfs_picture_changed_by_a_program_is_named() {
    let Some(f) = fixture() else { return };
    let changed = pointer("changed");
    let original = format!("ext-0-pack sha256:{}\noid ", hash("picture"));
    let packed = changed.replace("oid ", &original);
    let old_address = changed.replace(
        "https://git-lfs.github.com/spec/v1",
        "http://git-media.io/v/2",
    );
    let (root, versions) = f.found("B2", &[("a.png", &packed), ("b.png", &old_address)]);
    let id = list(&versions, None)[0].id.clone();
    let missing = |name: &str| Err(Problem(409, NOT_HERE.replace("{}", name)));
    for name in ["a.png", "b.png"] {
        assert_eq!(versions.read(&id, name), missing(name));
    }
    let object = stored(&root, "changed");
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(&object, "changed").unwrap();
    // Only that program can change it back.
    assert_eq!(versions.read(&id, "a.png"), missing("a.png"));
    assert_eq!(read(&versions, &id, "b.png").unwrap(), "changed");
    write(&root, "a.png", "picture");
    write(&root, "b.png", "changed");
    let names = ["a.png", "b.png"];
    assert_eq!(
        pictures(&versions, Some(&id), &names),
        pictures(&versions, None, &names)
    );
}

#[test]
fn an_unreadable_date_is_left_out() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("D", &[("a.adoc", "= A\n")]);
    let tree = f.git(&root, &["rev-parse", "HEAD^{tree}"]);
    let good = list(&versions, None)[0].time.clone();
    assert_eq!(good.get(10..11), Some("T"));
    for (date, time) in [
        ("garbage", ""),
        ("1700000000 +9999", ""),
        ("300000000000 +0100", ""),
        ("1700000000 +0130", "2023-11-14T23:43:20+01:30"),
    ] {
        let text = format!(
            "tree {tree}\nauthor Kim <k@example.com> {date}\ncommitter Kim <k@example.com> 1700000000 +0000\n\nm\n"
        );
        let file = f.dir.path().join("version");
        fs::write(&file, text).unwrap();
        let file = file.to_str().unwrap();
        let id = f.git(
            &root,
            &["hash-object", "-t", "commit", "-w", "--literally", file],
        );
        f.git(&root, &["update-ref", "refs/heads/trunk", &id]);
        assert_eq!(list(&versions, None)[0].time, time, "{date}");
    }
}

#[test]
fn a_file_that_was_never_fetched_is_named() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("Q", &[("a.adoc", "= A\n"), ("p.png", "p")]);
    let content = f.git(&root, &["rev-parse", "HEAD:p.png"]);
    let object = root.join(".git/objects").join(&content[..2]);
    fs::remove_file(object.join(&content[2..])).unwrap();
    let id = list(&versions, None)[0].id.clone();
    assert_eq!(
        versions.read(&id, "p.png"),
        Err(Problem(409, NOT_HERE.replace("{}", "p.png")))
    );
    let ids = pictures(&versions, Some(&id), &["a.adoc", "p.png"]);
    assert_eq!(ids["a.adoc"], Some(hash("= A\n")));
    assert_eq!(ids["p.png"], Some(content));
}

#[test]
fn links_and_ids_outside_the_line_are_refused() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("X", &[("a.adoc", "= A\n"), ("sub/b.txt", "= B\n")]);
    // A link and a project inside this one, on any system.
    let target = f.git(&root, &["rev-parse", "HEAD:a.adoc"]);
    let inner = f.git(&root, &["rev-parse", "HEAD"]);
    for entry in [
        format!("120000,{target},link.adoc"),
        format!("160000,{inner},inner"),
    ] {
        f.git(&root, &["update-index", "--add", "--cacheinfo", &entry]);
    }
    f.git(&root, &["commit", "-q", "-m", "links"]);
    let id = f.git(&root, &["rev-parse", "HEAD"]);
    let all = list(&versions, None);
    // Neither is a file that the version changed.
    assert_eq!((notes(&all), all[0].files), (vec!["links", "one"], 0));
    assert_eq!(all[0].id, id);
    for name in ["link.adoc", "inner"] {
        assert_eq!(versions.read(&id, name), unreadable(name));
        assert_eq!(pictures(&versions, Some(&id), &[name])[name], None);
    }
    assert_eq!(read(&versions, &id, "link.adoc/x"), None);
    for name in [
        "",
        "..",
        "../X/a.adoc",
        "/a.adoc",
        "sub//b.txt",
        "sub/./b.txt",
        "a.adoc\0",
        ".git",
    ] {
        assert_eq!(versions.read(&id, name), unreadable(name));
        assert_eq!(pictures(&versions, Some(&id), &[name])[name], None);
        assert_eq!(pictures(&versions, None, &[name])[name], None);
    }

    f.git(&root, &["switch", "-q", "-c", "other"]);
    write(&root, "a.adoc", "= Secret\n");
    f.git(&root, &["commit", "-qam", "other"]);
    let other = f.git(&root, &["rev-parse", "HEAD"]);
    f.git(&root, &["switch", "-q", "trunk"]);
    let tree = f.git(&root, &["rev-parse", "HEAD^{tree}"]);
    let upper = id.to_uppercase();
    let line = versions.reading_line().unwrap();
    for wrong in [
        "HEAD",
        "--help",
        "",
        "trunk",
        &other,
        &tree,
        &target,
        &upper,
        &id[..12],
        &format!("{id}\n"),
        &format!("{id}^"),
        &"0".repeat(40),
        &"a".repeat(64),
    ] {
        let refused = Problem(404, NO_VERSION.into());
        assert_eq!(
            versions.read(wrong, "a.adoc").unwrap_err(),
            refused,
            "{wrong}"
        );
        let paths = strings(&["a.adoc"]);
        assert_eq!(versions.pictures(Some(wrong), &paths).unwrap_err(), refused);
        assert_eq!(
            versions.list(&line, None, Some(wrong)).unwrap_err(),
            refused
        );
    }
}

#[test]
fn a_replaced_picture_has_another_content_id() {
    let Some(f) = fixture() else { return };
    let (one, two, same) = ("a/pump 1.png", "b/wall.svg", "same.jpg");
    let (root, versions) = f.started(
        "I",
        &[
            ("m.adoc", "= M\n"),
            (one, "1\n\n"),
            (two, "<svg>\n</svg>\n"),
            (same, ""),
        ],
    );
    let old = list(&versions, None)[0].id.clone();
    write(&root, one, "2");
    save(&versions, "New picture", &[one]).unwrap();
    fs::remove_file(root.join(two)).unwrap();
    write(&root, "folder.png/x.txt", "x");
    let new = list(&versions, None)[0].id.clone();
    let paths = [one, two, same, "folder.png", "none.gif", one];
    let was = pictures(&versions, Some(&old), &paths);
    assert_eq!(was.len(), 5);
    assert_eq!(was[one], Some(hash("1\n\n")));
    assert_eq!(was[two], Some(hash("<svg>\n</svg>\n")));
    assert_eq!(was[same], Some(hash("")));
    let later = pictures(&versions, Some(&new), &paths);
    assert_eq!(later[one], Some(hash("2")));
    assert_eq!((&later[two], &later[same]), (&was[two], &was[same]));
    let now = pictures(&versions, None, &paths);
    assert_eq!((&now[one], &now[two]), (&later[one], &None));
    assert_eq!(now[same], was[same]);
    for name in ["folder.png", "none.gif"] {
        assert_eq!((&later[name], &now[name]), (&None, &None));
    }
    assert_eq!(pictures(&versions, Some(&old), &[]), BTreeMap::new());
    // More than one round of questions, with contents of every kind.
    let many: Vec<_> = (0..120).map(|n| format!("many/{n}.png")).collect();
    for name in &many {
        write(&root, name, &format!("{name}\n{old} blob 3\n\n"));
    }
    let many: Vec<_> = many.iter().map(String::as_str).collect();
    let id = save(&versions, "Many", &many).unwrap().id;
    let ids = pictures(&versions, Some(&id), &many);
    assert_eq!(ids.len(), 120);
    assert_eq!(ids, pictures(&versions, None, &many));
}

#[test]
fn converted_line_endings_are_the_same_picture() {
    let Some(f) = fixture() else { return };
    let root = f.project(
        "C",
        &[
            ("a.adoc", "= A\n"),
            ("p.svg", "<svg>\n</svg>\n"),
            ("q.svg", "\n"),
        ],
    );
    f.git(&root, &["init", "-q", "-b", "trunk"]);
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "one"]);
    // Now as another computer checks them out.
    f.git(&root, &["config", "core.autocrlf", "true"]);
    write(&root, "p.svg", "<svg>\r\n</svg>\r\n");
    write(&root, "q.svg", "\r\n");
    let versions = f.versions(&root);
    let id = list(&versions, None)[0].id.clone();
    let paths = ["p.svg", "a.adoc", "q.svg"];
    let old = pictures(&versions, Some(&id), &paths);
    assert_eq!(old["a.adoc"], Some(hash("= A\n")));
    assert_eq!(
        pictures(&versions, None, &["a.adoc"])["a.adoc"],
        old["a.adoc"]
    );
    let now = pictures(&versions, None, &paths);
    assert_eq!(
        (&old["p.svg"], &old["q.svg"]),
        (&now["p.svg"], &now["q.svg"])
    );
    assert_eq!(
        read(&versions, &id, "p.svg").unwrap(),
        "<svg>\r\n</svg>\r\n"
    );
}

#[cfg(unix)]
#[test]
fn pictures_never_follow_a_link_in_the_folder() {
    use std::os::unix::fs::symlink;
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Y", &[("a.adoc", "= A\n"), ("p.png", "p")]);
    let outside = f.project("Outside", &[("secret.png", "secret")]);
    symlink(outside.join("secret.png"), root.join("l.png")).unwrap();
    symlink(&outside, root.join("art")).unwrap();
    symlink("p.png", root.join("inside.png")).unwrap();
    let names = ["l.png", "art/secret.png", "inside.png"];
    for (_, id) in pictures(&versions, None, &names) {
        assert_eq!(id, None);
    }
}

#[cfg(unix)]
#[test]
fn reading_old_versions_starts_no_program_and_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("H", &[("a.adoc", "= $Id$\n"), ("p.png", "p")]);
    let ran = f.dir.path().join("ran");
    write(
        f.dir.path(),
        "program",
        &format!("#!/bin/sh\necho x >> '{}'\ncat\n", ran.display()),
    );
    let program = f.dir.path().join("program");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let program = program.to_str().unwrap();
    write(&root, "a.adoc", "= Two\n");
    save(&versions, "Two", &["a.adoc"]).unwrap();
    write(&root, ".gitattributes", "* filter=vault diff=x\n");
    let expected = list(&versions, None);
    for (key, value) in [
        ("filter.vault.smudge", program),
        ("filter.vault.required", "true"),
        ("diff.x.textconv", program),
        ("diff.x.command", program),
        ("diff.external", program),
        ("core.fsmonitor", program),
        ("gpg.program", program),
        // These change what a list of versions looks like.
        ("log.showSignature", "true"),
        ("log.showRoot", "false"),
        ("log.diffMerges", "off"),
        ("log.follow", "true"),
        ("log.date", "relative"),
        ("log.decorate", "full"),
        ("log.abbrevCommit", "true"),
        ("format.pretty", "%h %G?"),
        ("format.notes", "true"),
        ("color.ui", "always"),
        ("color.diff", "always"),
        ("core.quotePath", "true"),
        ("core.abbrev", "5"),
        ("diff.renames", "copies"),
        ("diff.relative", "true"),
        ("diff.noPrefix", "true"),
        ("i18n.logOutputEncoding", "UTF-16"),
    ] {
        f.git(&root, &["config", key, value]);
    }
    f.tried(&root, &["cat-file", "--filters", "HEAD:p.png"]);
    assert!(ran.exists());
    fs::remove_file(&ran).unwrap();
    let before = everything(&root);
    assert_eq!(list(&versions, None), expected);
    assert_eq!(list(&versions, Some(&["a.adoc"])).len(), 2);
    let id = &expected[1].id;
    assert_eq!(read(&versions, id, "a.adoc").unwrap(), "= $Id$\n");
    assert_eq!(read(&versions, id, "p.png").unwrap(), "p");
    let ids = pictures(&versions, Some(id), &["p.png"]);
    assert_eq!(ids["p.png"], Some(hash("p")));
    assert!(!ran.exists());
    assert!(everything(&root) == before);
}

#[cfg(unix)]
#[test]
fn an_installed_lfs_is_not_started_for_old_files() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = fixture() else { return };
    let files = [
        ("a.adoc", "= A\n"),
        (".gitattributes", "*.png filter=lfs\n"),
        ("p.png", &pointer("picture")),
    ];
    let (root, _) = f.found("O", &files);
    // It would fetch what is missing from another computer.
    let ran = f.dir.path().join("ran");
    let script = format!("#!/bin/sh\necho x >> '{}'\nexit 1\n", ran.display());
    write(f.dir.path(), "bin/git-lfs", &script);
    let bin = f.dir.path().join("bin");
    fs::set_permissions(bin.join("git-lfs"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut vars = f.vars();
    let (_, path) = vars.iter_mut().find(|(key, _)| key == "PATH").unwrap();
    let folders = env::split_paths(path).collect::<Vec<_>>();
    *path = env::join_paths([bin].iter().chain(&folders)).unwrap();
    let git = Git::find_in(None, None, vars).unwrap();
    assert!(git.has_lfs());
    let versions = Versions::from_parts(Ok(git), &root);
    let id = f.git(&root, &["rev-parse", "HEAD"]);
    let ids = pictures(&versions, Some(&id), &["p.png"]);
    assert_eq!(ids["p.png"], Some(hash("picture")));
    let missing = Problem(409, NOT_HERE.replace("{}", "p.png"));
    assert_eq!(versions.read(&id, "p.png"), Err(missing));
    assert!(!ran.exists());
}

#[test]
fn a_name_in_other_letters_finds_the_only_file_that_fits() {
    let Some(f) = fixture() else { return };
    let root = f.project("Letters", &[("m.adoc", "= M\n")]);
    f.git(&root, &["init", "-q", "-b", "trunk"]);
    // Straight into the list, so that a disk that ignores letter case can't
    // join two of them, and a Mac can't compose the accents.
    let mut ids = HashMap::new();
    for name in [
        "Parts/Pump.txt",
        "Parts/\u{d6}versikt.asc",
        "decomposed/Re\u{301}sume\u{301}.ad",
        "two/A.txt",
        "two/a.txt",
        "art/Pump.PNG",
    ] {
        write(&root, "content.tmp", name);
        let id = f.git(&root, &["hash-object", "-w", "content.tmp"]);
        let entry = format!("100644,{id},{name}");
        let add = [
            "-c",
            "core.precomposeUnicode=false",
            "update-index",
            "--add",
        ];
        f.git(&root, &[&add[..], &["--cacheinfo", &entry]].concat());
        ids.insert(name, id);
    }
    f.git(&root, &["commit", "-q", "-m", "one"]);
    let versions = f.versions(&root);
    let id = f.git(&root, &["rev-parse", "HEAD"]);
    let found = |path: &str| versions.read(&id, path).unwrap().map(|(name, _)| name);
    for (asked, name) in [
        ("Parts/Pump.txt", Some("Parts/Pump.txt")),
        ("parts/PUMP.txt", Some("Parts/Pump.txt")),
        ("parts/o\u{308}versikt.asc", Some("Parts/\u{d6}versikt.asc")),
        (
            "Decomposed/R\u{e9}sum\u{e9}.ad",
            Some("decomposed/Re\u{301}sume\u{301}.ad"),
        ),
        // The exact name wins, and between two others nobody can choose.
        ("two/a.txt", Some("two/a.txt")),
        ("two/A.txt", Some("two/A.txt")),
        ("Two/a.txt", None),
        ("parts", None),
        ("Parts/Pump.asc", None),
    ] {
        assert_eq!(found(asked).as_deref(), name, "{asked}");
    }
    let asked = ["art/pump.png", "art/Pump.PNG", "Two/A.txt"];
    let ids = pictures(&versions, Some(&id), &asked);
    assert_eq!(ids["art/pump.png"], Some(hash("art/Pump.PNG")));
    assert_eq!(ids["art/pump.png"], ids["art/Pump.PNG"]);
    assert_eq!(ids["Two/A.txt"], None);
}

#[test]
fn what_is_remembered_is_forgotten_when_the_line_changes() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("Moved", &[("a.adoc", "= A\n")]);
    let refused = || Err(Problem(404, NO_VERSION.into()));
    let first = f.git(&root, &["rev-parse", "HEAD"]);
    write(&root, "a.adoc", "= A2\n");
    f.git(&root, &["commit", "-qam", "two"]);
    let second = f.git(&root, &["rev-parse", "HEAD"]);
    for _ in 0..2 {
        assert_eq!(read(&versions, &second, "a.adoc").unwrap(), "= A2\n");
        assert_eq!(read(&versions, &first, "a.adoc").unwrap(), "= A\n");
    }
    // Another program takes the last version off the line.
    f.git(&root, &["reset", "-q", "--hard", "HEAD~1"]);
    assert_eq!(versions.read(&second, "a.adoc"), refused());
    assert_eq!(read(&versions, &first, "a.adoc").unwrap(), "= A\n");
    f.git(&root, &["reset", "-q", "--hard", &second]);
    f.git(&root, &["pack-refs", "--all"]);
    assert_eq!(read(&versions, &second, "a.adoc").unwrap(), "= A2\n");
    f.git(&root, &["update-ref", "refs/heads/trunk", &first]);
    f.git(&root, &["pack-refs", "--all"]);
    assert_eq!(versions.read(&second, "a.adoc"), refused());

    // Another line, chosen in the history or in the settings file.
    f.git(&root, &["branch", "other", &second]);
    f.git(&root, &["config", "asciidoc-editor.branch", "other"]);
    assert_eq!(read(&versions, &second, "a.adoc").unwrap(), "= A2\n");
    f.git(&root, &["config", "--unset", "asciidoc-editor.branch"]);
    assert_eq!(versions.read(&second, "a.adoc"), refused());
    let settings = r#"{"version":1,"document":"a.adoc","versions":{"branch":"other"}}"#;
    write(&root, crate::project_config::FILE_NAME, settings);
    assert_eq!(read(&versions, &second, "a.adoc").unwrap(), "= A2\n");
    fs::remove_file(root.join(crate::project_config::FILE_NAME)).unwrap();
    f.git(&root, &["switch", "-q", "other"]);
    assert_eq!(read(&versions, &second, "a.adoc").unwrap(), "= A2\n");
    f.git(&root, &["switch", "-q", "trunk"]);
    assert_eq!(versions.read(&second, "a.adoc"), refused());

    // More versions than are remembered.
    let mut all = vec![first];
    for number in 0..6 {
        write(&root, "a.adoc", &format!("= {number}\n"));
        f.git(&root, &["commit", "-qam", "more"]);
        all.push(f.git(&root, &["rev-parse", "HEAD"]));
    }
    for _ in 0..2 {
        for (number, id) in all[1..].iter().enumerate() {
            let text = format!("= {number}\n");
            assert_eq!(read(&versions, id, "a.adoc").unwrap(), text);
        }
    }
    fs::rename(root.join(".git"), root.join("gone")).unwrap();
    assert_eq!(versions.read(&all[6], "a.adoc"), Err(Problem::new(NOT_ON)));
}

#[test]
fn a_damaged_picture_leaves_the_others_as_they_are() {
    let Some(f) = fixture() else { return };
    let names: Vec<String> = (0..9).map(|n| format!("art/{n}.png")).collect();
    // Long enough that its size can be read without all of its content.
    let content =
        |name: &str| -> String { (0..999).map(|n| hash(format!("{name} {n}"))).collect() };
    let contents: Vec<String> = names.iter().map(|name| content(name)).collect();
    let files = names.iter().zip(&contents);
    let files: Vec<_> = files.map(|(n, c)| (n.as_str(), c.as_str())).collect();
    let (root, versions) = f.found("Damaged", &files);
    let id = f.git(&root, &["rev-parse", "HEAD"]);
    let damaged = f.git(&root, &["rev-parse", "HEAD:art/4.png"]);
    let object = root.join(".git/objects").join(&damaged[..2]);
    let object = object.join(&damaged[2..]);
    let mut data = fs::read(&object).unwrap();
    let end = data.len() - 6;
    data[end..].fill(0);
    fs::remove_file(&object).unwrap();
    fs::write(&object, data).unwrap();
    let asked: Vec<&str> = names.iter().map(String::as_str).collect();
    let ids = pictures(&versions, Some(&id), &asked);
    for name in &names {
        let expected = if name == "art/4.png" {
            damaged.clone()
        } else {
            hash(content(name))
        };
        assert_eq!(ids[name], Some(expected), "{name}");
    }
}

#[test]
fn a_pointer_in_a_folder_without_versions_is_compared() {
    let Some(f) = fixture() else { return };
    let files = [("a.txt", "= A\n"), ("p.png", &*pointer("picture"))];
    let root = f.project("Plain", &files);
    let without = Versions::from_parts(Err(git::NO_GIT), &root);
    for versions in [f.versions(&root), without] {
        let ids = pictures(&versions, None, &["p.png", "a.txt", "gone.png"]);
        assert_eq!(ids["p.png"], Some(hash("picture")));
        assert_eq!(ids["a.txt"], Some(hash("= A\n")));
        assert_eq!(ids["gone.png"], None);
    }
}

#[test]
fn a_history_nearer_to_the_project_takes_the_place_of_the_one_above() {
    let Some(f) = fixture() else { return };
    let (top, _) = f.found(
        "Large",
        &[("books/pump/a.ad", "= Outer\n"), ("b.txt", "B\n")],
    );
    let root = top.join("books/pump");
    let versions = f.versions(&root);
    let outer = f.git(&top, &["rev-parse", "HEAD"]);
    let refused = || Err(Problem(404, NO_VERSION.into()));
    // One folder above the project, and then the project itself.
    for folder in [top.join("books"), root.clone()] {
        assert_eq!(read(&versions, &outer, "a.ad").unwrap(), "= Outer\n");
        fs::create_dir(folder.join(".git")).unwrap();
        // An empty folder isn't a history yet.
        assert_eq!(read(&versions, &outer, "a.ad").unwrap(), "= Outer\n");
        f.git(&folder, &["init", "-q", "-b", "own"]);
        f.git(&folder, &["add", "."]);
        f.git(&folder, &["commit", "-q", "-m", "nearer"]);
        assert_eq!(versions.read(&outer, "a.ad"), refused());
        let nearer = f.git(&folder, &["rev-parse", "HEAD"]);
        assert_eq!(read(&versions, &nearer, "a.ad").unwrap(), "= Outer\n");
        fs::rename(folder.join(".git"), folder.join("gone")).unwrap();
        assert_eq!(versions.read(&nearer, "a.ad"), refused());
    }
    // A file that names a history somewhere else does the same.
    f.git(
        &root,
        &["init", "-q", "-b", "own", "--separate-git-dir=../apart"],
    );
    f.git(&root, &["add", "a.ad"]);
    f.git(&root, &["commit", "-q", "-m", "apart"]);
    let apart = f.git(&root, &["rev-parse", "HEAD"]);
    assert_eq!(read(&versions, &apart, "a.ad").unwrap(), "= Outer\n");
    assert_eq!(versions.read(&outer, "a.ad"), refused());
    fs::remove_file(root.join(".git")).unwrap();
    assert_eq!(read(&versions, &outer, "a.ad").unwrap(), "= Outer\n");
}

/// Another program goes to another line just after the service has asked which
/// one it is.
#[cfg(unix)]
#[test]
fn a_line_that_changes_during_the_question_is_not_remembered() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = fixture() else { return };
    let (root, _) = f.found("Turns", &[("a.adoc", "= Trunk\n")]);
    let trunk = f.git(&root, &["rev-parse", "HEAD"]);
    f.git(&root, &["switch", "-q", "-c", "other"]);
    write(&root, "a.adoc", "= Other\n");
    f.git(&root, &["commit", "-qam", "two"]);
    let other = f.git(&root, &["rev-parse", "HEAD"]);
    f.git(&root, &["switch", "-q", "trunk"]);
    // `turns` has the lines to go to, one for each question.
    let program = f.dir.path().join("turning-git");
    let turns = f.dir.path().join("next lines");
    let script = format!(
        "#!/bin/sh\ngit \"$@\"\ncode=$?\ncase \" $* \" in *\" --quiet HEAD \"*)\n\
         next=$(head -n 1 '{0}')\n\
         if [ -n \"$next\" ]; then\n\
         tail -n +2 '{0}' > '{0}.new' && mv '{0}.new' '{0}'\n\
         git symbolic-ref HEAD \"refs/heads/$next\"\nfi;;\nesac\nexit $code\n",
        turns.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let always = "other\ntrunk\n".repeat(50);
    for (text, last) in [("other\n", "other"), (always.as_str(), "trunk")] {
        f.git(&root, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
        fs::write(&turns, text).unwrap();
        let git = Git::find_in(Some(&program), None, f.vars());
        let versions = Versions::from_parts(git, &root);
        // While it changes, only the version on both lines is sure.
        assert_eq!(read(&versions, &trunk, "a.adoc").unwrap(), "= Trunk\n");
        assert_ne!(fs::read_to_string(&turns).unwrap(), text);
        fs::write(&turns, "").unwrap();
        for now in [last, "other", "trunk"] {
            let line = format!("refs/heads/{now}");
            if f.git(&root, &["symbolic-ref", "HEAD"]) != line {
                f.git(&root, &["symbolic-ref", "HEAD", &line]);
            }
            let found = versions.read(&other, "a.adoc");
            assert_eq!(found.is_ok(), now == "other", "{now}");
        }
    }
}

/// False with a note on a disk where `a.txt` and `A.txt` are two files.
fn letters_are_ignored(folder: &Path) -> bool {
    write(folder, "letters", "");
    let same = folder.join("LETTERS").exists();
    fs::remove_file(folder.join("letters")).unwrap();
    if !same {
        eprintln!("Skipped: needs a disk that ignores the case of letters");
    }
    same
}

/// Records files under exactly these names, whatever the disk makes of them.
fn plant(f: &Fixture, root: &Path, names: &[&str], text: &str, note: &str) {
    let file = f.dir.path().join("planted");
    fs::write(&file, text).unwrap();
    let id = f.git(root, &["hash-object", "-w", file.to_str().unwrap()]);
    for name in names {
        let entry = format!("100644,{id},{name}");
        let add = [
            "-c",
            "core.ignoreCase=false",
            "-c",
            "core.precomposeUnicode=false",
        ];
        let entry = ["update-index", "--add", "--cacheinfo", &entry];
        f.git(root, &[&add[..], &entry].concat());
    }
    f.git(root, &["commit", "-q", "-m", note]);
}

#[test]
fn a_timeline_finds_files_that_are_written_in_other_letters() {
    let Some(f) = fixture() else { return };
    let (book, part, art) = ("Book.adoc", "Parts/\u{d6}versikt.asc", "art/Pump 1.PNG");
    let (root, versions) = f.found("O1", &[(book, "= B\n"), (part, "= O\n"), (art, "1")]);
    let there = letters_are_ignored(&root);
    write(&root, part, "= O2\n");
    f.git(&root, &["commit", "-qam", "part"]);
    write(&root, art, "2");
    f.git(&root, &["commit", "-qam", "art"]);
    let expected = |note| if there { vec![note, "one"] } else { vec![] };
    let written = ["parts/\u{f6}versikt.ASC", "ART/pump 1.png"];
    let ask = |name| list(&versions, Some(&[name]));
    for _ in 0..2 {
        let found = ask(written[0]);
        assert_eq!(notes(&found), expected("part"));
        // It isn't another document than the one asked about.
        assert!(
            found
                .iter()
                .all(|v| v.other_documents == usize::from(v.note == "one"))
        );
        assert_eq!(notes(&ask(written[1])), expected("art"));
        assert_eq!(ask("parts/versikt.asc"), []);
        // The same for files that are gone from the folder, but not from the
        // last version.
        let _ = fs::remove_file(root.join(part));
        let _ = fs::remove_file(root.join(art));
    }
}

#[test]
fn a_file_renamed_only_in_its_letters_keeps_its_timeline() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O2", &[("m.adoc", "= M\n"), ("Topic/A.adoc", "= A\n")]);
    if !letters_are_ignored(&root) {
        return;
    }
    // A file that no version has yet.
    write(&root, "Topic/New.adoc", "= N\n");
    assert_eq!(list(&versions, Some(&["topic/new.adoc"])), []);
    // Only in the folder so far. Git doesn't show this as a change.
    fs::rename(root.join("Topic/A.adoc"), root.join("Topic/a.adoc")).unwrap();
    for name in ["Topic/a.adoc", "topic/a.adoc", "Topic/A.adoc"] {
        assert_eq!(notes(&list(&versions, Some(&[name]))), ["one"], "{name}");
    }
    f.git(&root, &["mv", "-f", "Topic/A.adoc", "Topic/a.adoc"]);
    f.git(&root, &["commit", "-q", "-m", "renamed"]);
    // As it's written in an include, it finds the versions under both names.
    let found = list(&versions, Some(&["Topic/A.adoc"]));
    assert_eq!(notes(&found), ["renamed", "one"]);
    assert_eq!(
        notes(&list(&versions, Some(&["topic/a.adoc"]))),
        ["renamed"]
    );
}

#[test]
fn two_files_that_differ_only_in_letters_stay_apart() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O3", &[("m.adoc", "= M\n")]);
    plant(
        &f,
        &root,
        &["two/A.txt", "two/a.txt", "old/B.txt"],
        "1\n",
        "all",
    );
    plant(&f, &root, &["two/A.txt"], "2\n", "large");
    plant(&f, &root, &["two/a.txt"], "3\n", "small");
    let ask = |name: &str| {
        let found = list(&versions, Some(&[name]));
        found.into_iter().map(|v| v.note).collect::<Vec<_>>()
    };
    assert_eq!(ask("two/A.txt"), ["large", "all"]);
    assert_eq!(ask("two/a.txt"), ["small", "all"]);
    // Nobody can tell which one is meant, until the folder has one of them.
    assert_eq!(ask("Two/a.txt"), NOTHING);
    write(&root, "two/a.txt", "3\n");
    if letters_are_ignored(&root) {
        assert_eq!(ask("Two/A.txt"), ["small", "all"]);
    } else {
        assert_eq!(ask("Two/A.txt"), NOTHING);
        assert_eq!(ask("old/b.txt"), NOTHING);
    }
}

#[cfg(unix)]
#[test]
fn a_timeline_never_follows_a_link_to_another_name() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O4", &[("m.adoc", "= M\n"), ("real/x.txt", "x\n")]);
    std::os::unix::fs::symlink("real", root.join("link")).unwrap();
    std::os::unix::fs::symlink("real/x.txt", root.join("y.txt")).unwrap();
    for name in ["link/x.txt", "Link/X.txt", "y.txt", "Y.TXT"] {
        assert_eq!(list(&versions, Some(&[name])), [], "{name}");
    }
}

#[test]
fn a_subfolder_finds_other_letters_only_in_itself() {
    let Some(f) = fixture() else { return };
    let (top, _) = f.found("O5", &[("x.txt", "x\n"), ("Docs/Ett/a.adoc", "= A\n")]);
    let there = letters_are_ignored(&top);
    let versions = f.versions(&top.join("Docs/Ett"));
    let found = list(&versions, Some(&["A.adoc"]));
    assert_eq!(found.len(), usize::from(there));
    assert_eq!(list(&versions, Some(&["X.txt"])), []);
}

/// Without an own name in the last version, one of them could be taken for the
/// other.
#[test]
fn two_files_that_were_once_side_by_side_stay_apart() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O9", &[("m.adoc", "= M\n")]);
    let names = ["two/A.txt", "two/a.txt", "one/B.txt"];
    plant(&f, &root, &names, "1\n", "all");
    plant(&f, &root, &["two/A.txt"], "2\n", "large");
    plant(&f, &root, &["two/a.txt"], "3\n", "small");
    // One is removed. The other only gets another name.
    let gone = ["update-index", "--force-remove", "two/A.txt", "one/B.txt"];
    f.git(&root, &gone);
    plant(&f, &root, &["one/b.txt"], "1\n", "last");
    plant(&f, &root, &["two/a.txt"], "4\n", "after");
    plant(&f, &root, &["one/b.txt"], "2\n", "one");
    write(&root, "two/a.txt", "4\n");
    write(&root, "one/b.txt", "1\n");
    let there = letters_are_ignored(&root);
    let ask = |names: &[&str]| {
        let found = list(&versions, Some(names));
        found.into_iter().map(|v| v.note).collect::<Vec<_>>()
    };
    assert_eq!(ask(&["two/A.txt"]), ["last", "large", "all"]);
    assert_eq!(ask(&["two/a.txt"]), ["after", "small", "all"]);
    if there {
        assert_eq!(ask(&["Two/A.txt"]), ["after", "small", "all"]);
        assert_eq!(ask(&["one/B.txt"]), ["one", "last", "all"]);
        let both = ["two/A.txt", "one/B.txt"];
        assert_eq!(ask(&both), ["one", "last", "large", "all"]);
    }
}

/// On Windows, a link can lead to another computer, which then learns who asks.
#[cfg(unix)]
#[test]
fn a_name_on_the_disk_is_not_looked_for_behind_a_link() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O10", &[("real/x.txt", "x\n")]);
    std::os::unix::fs::symlink("real", root.join("link")).unwrap();
    std::os::unix::fs::symlink("x.txt", root.join("real/y.txt")).unwrap();
    let ask = |name| versions.name_on_disk(name).unwrap();
    assert_eq!(ask("real/x.txt").as_deref(), Some("real/x.txt"));
    for name in ["link", "link/x.txt", "real/y.txt"] {
        assert_eq!(ask(name), None, "{name}");
    }
}

/// One question for the names, however many there are.
#[cfg(unix)]
#[test]
fn many_names_take_no_more_questions_than_one() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = fixture() else { return };
    let files: Vec<_> = (0..300).map(|n| format!("Parts/Del {n}.adoc")).collect();
    let all: Vec<_> = files.iter().map(|name| (name.as_str(), "= D\n")).collect();
    let (root, _) = f.found("O6", &all);
    let log = f.dir.path().join("log");
    let script = format!(
        "#!/bin/sh\necho x >> '{}'\nexec git \"$@\"\n",
        log.display()
    );
    write(f.dir.path(), "bin/counted", &script);
    let program = f.dir.path().join("bin/counted");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let git = Git::find_in(Some(&program), None, f.vars()).unwrap();
    let versions = Versions::from_parts(Ok(git), &root);
    let line = versions.reading_line().unwrap();
    let count = |names: &[String]| {
        let _ = fs::remove_file(&log);
        let page = versions.list(&line, Some(names), None).unwrap();
        (
            page.versions.len(),
            fs::read_to_string(&log).unwrap().lines().count(),
        )
    };
    let written: Vec<_> = files.iter().map(|name| name.to_lowercase()).collect();
    let there = usize::from(letters_are_ignored(&root));
    let one = count(&written[..1]);
    assert_eq!(one.0, there);
    assert_eq!(count(&written), one);
}

/// Where Git LFS keeps its files when `lfs.storage` names another folder.
fn stored_in(folder: &Path, content: &str) -> PathBuf {
    let id = hash(content);
    folder
        .join("objects")
        .join(&id[..2])
        .join(&id[2..4])
        .join(id)
}

#[test]
fn a_store_that_the_settings_name_is_read() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O7", &[("m.adoc", "= M\n"), ("p.png", &pointer("picture"))]);
    let id = list(&versions, None)[0].id.clone();
    let missing = || Err(Problem(409, NOT_HERE.replace("{}", "p.png")));
    let ask = || versions.read(&id, "p.png").map(|found| found.unwrap().1);
    let outside = f.dir.path().join("Stora filer");
    // An address in the project itself names no folder. Git LFS ignores it too.
    write(
        &root,
        ".lfsconfig",
        &format!("[lfs]\n\tstorage = {}\n", outside.display()),
    );
    for (value, folder) in [
        (outside.to_str().unwrap(), outside.clone()),
        ("own store", root.join(".git/own store")),
        ("../kept", root.join("kept")),
    ] {
        let file = stored_in(&folder, "picture");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "picture").unwrap();
        assert_eq!(ask(), missing(), "{value}");
        f.git(&root, &["config", "lfs.storage", value]);
        assert_eq!(ask(), Ok(b"picture".to_vec()), "{value}");
        // Only the whole and right content counts.
        for wrong in ["Picture", "pict", "pictures"] {
            fs::write(&file, wrong).unwrap();
            assert_eq!(ask(), missing(), "{value} {wrong}");
        }
        fs::remove_file(&file).unwrap();
        #[cfg(unix)]
        {
            let real = f.dir.path().join("real");
            fs::write(&real, "picture").unwrap();
            std::os::unix::fs::symlink(real, &file).unwrap();
            assert_eq!(ask(), missing(), "{value}");
        }
        f.git(&root, &["config", "--unset", "lfs.storage"]);
    }
    for value in ["no such folder", "config", ""] {
        f.git(&root, &["config", "lfs.storage", value]);
        assert_eq!(ask(), missing(), "{value}");
    }
    // What was stored before the setting changed is still there.
    let old = stored(&root, "picture");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(old, "picture").unwrap();
    f.git(&root, &["config", "lfs.storage", "elsewhere"]);
    assert_eq!(ask(), Ok(b"picture".to_vec()));
}

#[cfg(unix)]
#[test]
fn a_store_that_is_no_folder_does_not_hold_anything_up() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("O8", &[("m.adoc", "= M\n"), ("p.png", &pointer("picture"))]);
    let id = list(&versions, None)[0].id.clone();
    let pipe = f.dir.path().join("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    f.git(&root, &["config", "lfs.storage", pipe.to_str().unwrap()]);
    let missing = Problem(409, NOT_HERE.replace("{}", "p.png"));
    assert_eq!(versions.read(&id, "p.png").unwrap_err(), missing);
}
