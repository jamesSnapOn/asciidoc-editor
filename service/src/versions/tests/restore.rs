use super::{
    super::restore::{MEANWHILE, Step, TOGETHER},
    history::{list, notes, pointer, read, stored, strings},
    model::{Restored, RestoredFile},
    *,
};
use crate::hash;

fn restore(versions: &Versions, id: &str, files: &[&str]) -> Result<Restored, Problem> {
    versions.restore(&versions.line().unwrap(), &kim(), id, &strings(files))
}

/// The id of the version with this note.
fn version(versions: &Versions, note: &str) -> String {
    let all = list(versions, None);
    all.into_iter().find(|v| v.note == note).unwrap().id
}

fn named(status: u16, message: &str, files: &str) -> Result<Restored, Problem> {
    Err(Problem(status, message.replace("{}", files)))
}

fn text(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).unwrap()
}

/// The project folder without its history.
fn folder(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut all = everything(root);
    all.retain(|(path, _)| !path.starts_with(root.join(".git")));
    all
}

/// Does `then` once the version before the restoring is there.
fn once_recorded(root: &Path, then: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
    let line = root.join(".git/refs/heads/main");
    let before = fs::read(&line).unwrap();
    std::thread::spawn(move || {
        for _ in 0..200_000 {
            if fs::read(&line).is_ok_and(|now| !now.is_empty() && now != before) {
                return then();
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        panic!("nothing was recorded");
    })
}

#[test]
fn restoring_records_the_current_text_first() {
    let Some(f) = fixture() else { return };
    let (a, b) = ("book/a.adoc", "notes/b.txt");
    let (root, versions) = f.started("R", &[(a, "= A\n"), (b, "= B\n"), ("gone.asc", "= G\n")]);
    write(&root, a, "= A2\n");
    save(&versions, "Second", &[a]).unwrap();
    write(&root, a, "= A3\r\n");
    write(&root, b, "= B2\n");
    write(&root, "new.ad", "= N\n");
    fs::remove_file(root.join("gone.asc")).unwrap();
    let first = version(&versions, FIRST_VERSION);
    let done = restore(&versions, &first, &[a, a]).unwrap();
    assert_eq!(
        done.files,
        [RestoredFile {
            path: a.into(),
            previous: Some(hash("= A3\r\n")),
            revision: hash("= A\n"),
            source: Some("= A\n".into()),
        }]
    );
    assert_eq!(
        (done.version.kind.clone(), done.version.files),
        (VersionKind::Restored, 1)
    );
    assert_eq!(text(&root, a), "= A\n");
    // The files that weren't asked for stay as they are.
    assert_eq!(text(&root, b), "= B2\n");
    assert!(!root.join("gone.asc").exists());

    let all = list(&versions, None);
    let expected = [
        "Restored “First version”",
        "Before restoring",
        "Second",
        FIRST_VERSION,
    ];
    assert_eq!(notes(&all), expected);
    assert_eq!(all[0], done.version);
    assert_eq!(
        (all[1].kind.clone(), all[1].files),
        (VersionKind::BeforeRestoring, 4)
    );
    assert_eq!(read(&versions, &all[1].id, a).unwrap(), "= A3\r\n");
    assert_eq!(read(&versions, &all[1].id, b).unwrap(), "= B2\n");
    assert_eq!(read(&versions, &all[1].id, "gone.asc"), None);
    assert_eq!(paths(&versions), NOTHING);

    // And back again. With nothing unsaved, only one version is added.
    restore(&versions, &all[1].id, &[a]).unwrap();
    assert_eq!(text(&root, a), "= A3\r\n");
    let all = list(&versions, None);
    assert_eq!(all.len(), 5);
    assert_eq!(all[0].note, "Restored “Before restoring”");
    // Then there is nothing left to do, whatever else has changed.
    write(&root, b, "= B3\n");
    assert_eq!(
        restore(&versions, &all[2].id, &[a]),
        Err(Problem::new(ALREADY))
    );
    assert_eq!(
        restore(&versions, &all[2].id, &[]),
        Err(Problem::new(ALREADY))
    );
    assert_eq!(list(&versions, None).len(), 5);
}

#[test]
fn restoring_brings_back_a_deleted_picture() {
    let Some(f) = fixture() else { return };
    let picture = "art/new/pump 1.png";
    let (root, versions) = f.started("P", &[("a.adoc", "= A\n"), (picture, "\0one\r\n\n")]);
    fs::remove_dir_all(root.join("art")).unwrap();
    let first = version(&versions, FIRST_VERSION);
    let done = restore(&versions, &first, &["a.adoc", picture]).unwrap();
    // The document is as it was already.
    let (previous, source) = (None, None);
    let revision = hash("\0one\r\n\n");
    let path = picture.into();
    assert_eq!(
        done.files,
        [RestoredFile {
            path,
            previous,
            revision,
            source
        }]
    );
    assert_eq!(text(&root, picture), "\0one\r\n\n");
    let all = list(&versions, Some(&[picture]));
    let expected = [
        "Restored “First version”",
        "Before restoring",
        FIRST_VERSION,
    ];
    assert_eq!(notes(&all), expected);
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_page_gets_the_text_of_everything_it_can_include() {
    let Some(f) = fixture() else { return };
    let files = [
        ("a.adoc", "= A\n"),
        ("data/log.csv", "1;one\n"),
        ("data/raw.bin", "\0\u{1}"),
        ("art/x.svg", "<svg/>"),
    ];
    let (root, versions) = f.started("T", &files);
    for (path, _) in files {
        write(&root, path, "= Later\n");
    }
    let first = version(&versions, FIRST_VERSION);
    let asked = files.map(|(path, _)| path);
    let done = restore(&versions, &first, &asked).unwrap();
    let sources: Vec<_> = done.files.into_iter().map(|file| file.source).collect();
    let text = |text: &str| Some(text.to_owned());
    assert_eq!(sources, [text("= A\n"), text("1;one\n"), None, None]);
}

#[test]
fn restoring_leaves_newer_files_alone() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("N", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n\ninclude::parts/new.txt[]\n");
    write(&root, "parts/new.txt", "New\n");
    save(&versions, "Two", &["a.adoc", "parts/new.txt"]).unwrap();
    let first = version(&versions, FIRST_VERSION);
    let before = folder(&root);
    let all = ["a.adoc", "parts/new.txt"];
    assert_eq!(
        restore(&versions, &first, &all),
        named(400, NOT_IN_VERSION, "parts/new.txt")
    );
    assert_eq!(
        restore(&versions, &first, &["parts"]),
        named(400, NOT_IN_VERSION, "parts")
    );
    for name in ["../a.adoc", "", "/a.adoc", ".git/config", FILE_NAME] {
        let refused = restore(&versions, &first, &["a.adoc", name]);
        assert_eq!(refused, named(404, NOT_READABLE, name));
    }
    assert_eq!(folder(&root), before);
    restore(&versions, &first, &["a.adoc"]).unwrap();
    assert_eq!(text(&root, "parts/new.txt"), "New\n");
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn restoring_keeps_the_line_endings_in_the_folder() {
    let Some(f) = fixture() else { return };
    // In the project's own history, the bytes come back as they were.
    let files = [
        ("lf.adoc", "= A\n\n1\n"),
        ("crlf.txt", "= B\r\n\r\n1\r\n"),
        ("mix.ad", "1\r\n2\n"),
    ];
    let (root, versions) = f.started("Own", &files);
    write(&root, "lf.adoc", "= A\r\n\r\n1\r\n");
    write(&root, "crlf.txt", "= B\n\n2\n");
    write(&root, "mix.ad", "1\n2\n");
    f.git(
        f.dir.path(),
        &["config", "--global", "core.autocrlf", "true"],
    );
    let first = version(&versions, FIRST_VERSION);
    restore(&versions, &first, &["lf.adoc", "crlf.txt", "mix.ad"]).unwrap();
    for (name, content) in files {
        assert_eq!(text(&root, name), content, "{name}");
    }

    // With a history that follows the computer's settings, the folder decides.
    let (lf, crlf) = ("= A\n\n1\n", "= A\r\n\r\n1\r\n");
    for (setting, new_file) in [("true", crlf), ("input", lf)] {
        f.git(
            f.dir.path(),
            &["config", "--global", "core.autocrlf", "false"],
        );
        let names = ["lf.adoc", "crlf.asc", "gone.txt", "same.ad"];
        let (root, versions) = f.found(setting, &names.map(|name| (name, lf)));
        versions.adopt("lf.adoc").unwrap();
        f.git(
            f.dir.path(),
            &["config", "--global", "core.autocrlf", setting],
        );
        write(&root, "lf.adoc", "= A\n\n2\n");
        write(&root, "crlf.asc", "= A\r\n\r\n2\r\n");
        write(&root, "same.ad", crlf);
        fs::remove_file(root.join("gone.txt")).unwrap();
        let first = version(&versions, "one");
        let done = restore(&versions, &first, &names).unwrap();
        // Other line endings alone are no difference.
        assert_eq!(done.files.len(), 3);
        assert_eq!(text(&root, "lf.adoc"), lf, "{setting}");
        assert_eq!(text(&root, "crlf.asc"), crlf, "{setting}");
        assert_eq!(text(&root, "same.ad"), crlf, "{setting}");
        assert_eq!(text(&root, "gone.txt"), new_file, "{setting}");
        assert_eq!(paths(&versions), NOTHING);
        assert_eq!(
            restore(&versions, &first, &names),
            Err(Problem::new(ALREADY))
        );
    }
}

#[test]
fn one_unreadable_file_stops_the_restore() {
    let Some(f) = fixture() else { return };
    let files = [("a.adoc", "= A\n"), ("img/p.png", &*pointer("picture"))];
    let (root, versions) = f.started("U", &files);
    let first = version(&versions, FIRST_VERSION);
    write(&root, "a.adoc", "= A2\n");
    write(&root, "img/p.png", "other");
    let before = folder(&root);
    let both = ["a.adoc", "img/p.png"];
    assert_eq!(
        restore(&versions, &first, &both),
        named(409, NOT_HERE, "img/p.png")
    );
    assert_eq!(folder(&root), before);
    assert_eq!(list(&versions, None).len(), 1);
    // With its content on this computer, the picture itself comes back.
    let object = stored(&root, "picture");
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(object, "picture").unwrap();
    assert_eq!(restore(&versions, &first, &both).unwrap().files.len(), 2);
    assert_eq!(text(&root, "img/p.png"), "picture");
}

#[test]
fn only_versions_on_the_line_can_be_restored() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    let line = versions.line().unwrap();
    let first = version(&versions, FIRST_VERSION);
    f.git(&root, &["switch", "-q", "-c", "side"]);
    write(&root, "a.adoc", "= Side\n");
    f.git(&root, &["commit", "-q", "-a", "-m", "side"]);
    let side = f.git(&root, &["rev-parse", "side"]);
    let files = strings(&["a.adoc"]);
    let tried = |id: &str, writer: &Writer| versions.restore(&line, writer, id, &files);
    assert_eq!(tried(&first, &kim()), Err(Problem::new(OTHER_TOOL)));
    f.git(&root, &["switch", "-q", "main"]);
    for id in [side.as_str(), "main", "HEAD", "", "--all", &"0".repeat(40)] {
        assert_eq!(tried(id, &kim()), named(404, NO_VERSION, ""), "{id}");
    }
    let nobody = Writer {
        name: " ".into(),
        email: String::new(),
    };
    assert_eq!(tried(&first, &nobody), Err(Problem(400, NO_WRITER.into())));
    let other = Line::of("side");
    assert_eq!(
        versions.restore(&other, &kim(), &first, &files),
        Err(Problem::new(OTHER_TOOL))
    );
    assert_eq!(text(&root, "a.adoc"), "= A\n");
}

#[test]
fn what_cannot_be_recorded_stops_the_restore() {
    let Some(f) = fixture() else { return };
    let files = [
        ("a.adoc", "= A\n"),
        ("k/secret.txt", "= K\n"),
        ("p.png", "1"),
    ];
    let (root, versions) = f.started("F", &files);
    let first = version(&versions, FIRST_VERSION);
    write(&root, "a.adoc", "= A2\n");
    // A changed file elsewhere that would be recorded without its program.
    write(&root, ".git/info/attributes", "k/* filter=vault\n");
    write(&root, "k/secret.txt", "= K2\n");
    let before = folder(&root);
    let refused = |way: &str| named(409, &format!("{NEEDS_PROGRAM}{way}"), "k/secret.txt");
    for files in [&["a.adoc"][..], &["a.adoc", "k/secret.txt"]] {
        // It's saved first in any case, so leaving it out of the restore is no help.
        assert_eq!(restore(&versions, &first, files), refused(UNDO_FIRST));
    }
    // A file that isn't there now only stops its own restore.
    fs::remove_file(root.join("k/secret.txt")).unwrap();
    let both = restore(&versions, &first, &["a.adoc", "k/secret.txt"]);
    assert_eq!(both, refused(RESTORE_REST));
    assert!(!root.join("k/secret.txt").exists());
    write(&root, "k/secret.txt", "= K2\n");
    if !versions.git.as_ref().unwrap().has_lfs() {
        write(&root, ".git/info/attributes", "p.png filter=lfs\n");
        write(&root, "p.png", "2");
        let refused = named(409, NEEDS_LFS, "p.png");
        assert_eq!(restore(&versions, &first, &["a.adoc"]), refused);
        write(&root, "p.png", "1");
    }
    assert_eq!(folder(&root), before);
    assert_eq!(list(&versions, None).len(), 1);
}

#[test]
fn what_is_recorded_nowhere_is_never_replaced() {
    let Some(f) = fixture() else { return };
    let names = [
        "a.adoc",
        "log/x.txt",
        "kept.asc",
        "still.ad",
        "in/y.txt",
        "part",
    ];
    let (root, versions) = f.started("W", &names.map(|name| (name, "one\n")));
    let first = version(&versions, FIRST_VERSION);
    // No longer in the versions, and ignored.
    f.git(&root, &["rm", "-q", "-r", "--cached", "log", "in"]);
    f.git(&root, &["commit", "-q", "-m", "out"]);
    write(&root, ".git/info/exclude", "log/\n");
    // Another program was told to leave these alone.
    f.git(&root, &["update-index", "--skip-worktree", "kept.asc"]);
    f.git(&root, &["update-index", "--assume-unchanged", "still.ad"]);
    // A project of its own, and a folder in the place of a file.
    f.git(&root.join("in"), &["init", "-q"]);
    fs::remove_file(root.join("part")).unwrap();
    write(&root, "part/more.txt", "two\n");
    for name in ["a.adoc", "log/x.txt", "kept.asc", "still.ad", "in/y.txt"] {
        write(&root, name, "two\n");
    }
    let before = folder(&root);
    for name in &names[1..] {
        let refused = restore(&versions, &first, &["a.adoc", name]);
        assert_eq!(refused, named(409, NOT_KEPT, name));
        assert_eq!(folder(&root), before);
    }
    let all = "log/x.txt, kept.asc, still.ad, in/y.txt, part";
    assert_eq!(
        restore(&versions, &first, &names),
        named(409, NOT_KEPT, all)
    );
    assert_eq!(folder(&root), before);
    assert_eq!(list(&versions, None).len(), 2);
    // A file that is in the way of a folder.
    fs::remove_dir_all(root.join("log")).unwrap();
    write(&root, "log", "mine\n");
    assert_eq!(
        restore(&versions, &first, &["log/x.txt"]),
        named(409, NOT_KEPT, "log/x.txt")
    );
    assert_eq!(text(&root, "log"), "mine\n");
    // Where nothing is, nothing can be lost.
    fs::remove_file(root.join("log")).unwrap();
    restore(&versions, &first, &["log/x.txt"]).unwrap();
    assert_eq!(text(&root, "log/x.txt"), "one\n");
    let last = &list(&versions, None)[0].id;
    assert_eq!(read(&versions, last, "log/x.txt").unwrap(), "one\n");
}

#[test]
fn another_spelling_of_a_name_is_not_overwritten() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("S", &[("Guide.adoc", "= One\n"), ("b.txt", "= B\n")]);
    if !root.join("guide.adoc").exists() {
        eprintln!("Skipped: needs a disk that ignores the case of letters");
        return;
    }
    f.git(&root, &["mv", "Guide.adoc", "guide.adoc"]);
    write(&root, "guide.adoc", "= Two\n");
    f.git(&root, &["commit", "-q", "-a", "-m", "renamed"]);
    write(&root, "guide.adoc", "= Three\n");
    let first = version(&versions, FIRST_VERSION);
    let refused = restore(&versions, &first, &["Guide.adoc"]);
    assert_eq!(refused, named(409, NOT_KEPT, "Guide.adoc"));
    assert_eq!(text(&root, "guide.adoc"), "= Three\n");
    assert_eq!(list(&versions, None).len(), 2);
}

#[test]
fn a_picture_is_restored_by_the_name_that_the_version_has() {
    let Some(f) = fixture() else { return };
    let files = [("a.adoc", "= A\n"), ("art/lock.svg", "<svg/>\n")];
    let (root, versions) = f.started("Lock", &files);
    write(&root, "art/lock.svg", "<svg>2</svg>\n");
    let first = version(&versions, FIRST_VERSION);
    let asked = strings(&["art/Lock.svg", "art/lock.svg", "art/key.svg", "../a.adoc"]);
    let names = versions.names(&first, &asked).unwrap();
    let expected = ["art/Lock.svg", "art/lock.svg"].map(|name| (name.into(), files[1].0.into()));
    assert_eq!(names, expected.into());
    restore(&versions, &first, &[&names["art/Lock.svg"]]).unwrap();
    assert_eq!(text(&root, "art/lock.svg"), "<svg/>\n");
    let listed = fs::read_dir(root.join("art")).unwrap().flatten();
    let listed: Vec<_> = listed.map(|entry| entry.file_name()).collect();
    assert_eq!(listed, ["lock.svg"]);
}

#[test]
fn unusual_names_are_restored() {
    let Some(f) = fixture() else { return };
    let mut names = vec![
        "Översikt 2.adoc",
        "-dash.txt",
        "Cafe\u{301}/Re\u{301}sume\u{301}.asc",
        "#1 100%.ad",
        "it's.adoc",
    ];
    if !cfg!(windows) {
        names.push("a [b] * {c}.txt");
    }
    let files: Vec<_> = names.iter().map(|name| (*name, "one\n")).collect();
    let (root, versions) = f.started("U", &files);
    for name in &names {
        write(&root, name, "two\n");
    }
    fs::remove_dir_all(root.join("Cafe\u{301}")).unwrap();
    let first = version(&versions, FIRST_VERSION);
    let done = restore(&versions, &first, &names).unwrap();
    let restored: Vec<_> = done.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(restored, names);
    for name in &names {
        assert_eq!(text(&root, name), "one\n", "{name}");
    }
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_subfolder_restores_only_its_own_files() {
    let Some(f) = fixture() else { return };
    let files = [
        ("Bo\u{308}cker/a.adoc", "= A\n"),
        ("Bo\u{308}cker/p/x.txt", "x\n"),
        ("a.adoc", "= Top\n"),
    ];
    let (top, _) = f.found("Top", &files);
    let root = top.join("Bo\u{308}cker");
    let versions = f.versions(&root);
    versions.adopt("a.adoc").unwrap();
    write(&root, "a.adoc", "= A2\n");
    fs::remove_dir_all(root.join("p")).unwrap();
    write(&top, "a.adoc", "= Top 2\n");
    let first = version(&versions, "one");
    let done = restore(&versions, &first, &["a.adoc", "p/x.txt"]).unwrap();
    assert_eq!(done.files.len(), 2);
    assert_eq!(
        (text(&root, "a.adoc"), text(&root, "p/x.txt")),
        ("= A\n".into(), "x\n".into())
    );
    assert_eq!(text(&top, "a.adoc"), "= Top 2\n");
    assert_eq!(paths(&versions), NOTHING);
    let status = f.git(&top, &["status", "--porcelain"]);
    assert_eq!(status, " M a.adoc");
}

#[test]
fn a_file_that_became_a_folder_comes_back_when_the_folder_is_gone() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("D", &[("a.adoc", "= A\n"), ("part", "x\n")]);
    let first = version(&versions, FIRST_VERSION);
    fs::remove_file(root.join("part")).unwrap();
    write(&root, "part/one.txt", "= One\n");
    let second = save(&versions, "Folder", &["part/one.txt"]).unwrap().id;
    fs::remove_dir_all(root.join("part")).unwrap();
    restore(&versions, &first, &["part"]).unwrap();
    assert_eq!(text(&root, "part"), "x\n");
    fs::remove_file(root.join("part")).unwrap();
    restore(&versions, &second, &["part/one.txt"]).unwrap();
    assert_eq!(text(&root, "part/one.txt"), "= One\n");
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn an_edit_during_the_restore_is_kept() {
    let Some(f) = fixture() else { return };
    let names = ["a.adoc", "b.txt", "new/c.asc"];
    let (root, versions) = f.started("E", &names.map(|name| (name, "one\n")));
    let first = version(&versions, FIRST_VERSION);
    write(&root, "a.adoc", "two\n");
    write(&root, "b.txt", "two\n");
    fs::remove_dir_all(root.join("new")).unwrap();
    let file = root.join("b.txt");
    let other = once_recorded(&root, move || fs::write(file, "three\n").unwrap());
    let stopped = restore(&versions, &first, &["new/c.asc", "a.adoc", "b.txt"]);
    other.join().unwrap();
    assert_eq!(stopped, named(409, CHANGED_MEANWHILE, "b.txt"));
    assert_eq!(
        (text(&root, "a.adoc"), text(&root, "b.txt")),
        ("two\n".into(), "three\n".into())
    );
    // Not even the folder that was made for a file stays.
    assert!(!root.join("new").exists());
    let all = list(&versions, None);
    assert_eq!(notes(&all), [BEFORE_RESTORING, FIRST_VERSION]);
    assert_eq!(read(&versions, &all[0].id, "b.txt").unwrap(), "two\n");
    assert_eq!(paths(&versions), ["b.txt"]);

    // A new file where nothing was.
    let file = root.join("new/c.asc");
    write(&root, "a.adoc", "four\n");
    let other = once_recorded(&root, move || {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "mine\n").unwrap();
    });
    let stopped = restore(&versions, &first, &["a.adoc", "new/c.asc"]);
    other.join().unwrap();
    assert_eq!(stopped, named(409, CHANGED_MEANWHILE, "new/c.asc"));
    assert_eq!(
        (text(&root, "a.adoc"), text(&root, "new/c.asc")),
        ("four\n".into(), "mine\n".into())
    );
}

/// A picture with line endings of both kinds, as a real PNG file has them.
const PICTURE: &str = "\u{1}PNG\r\n\0\n\0data\r\n";

#[test]
fn a_picture_that_a_version_would_damage_is_never_recorded() {
    let Some(f) = fixture() else { return };
    // Such a rule can come with any project. The last one has no NUL byte.
    let files = [
        ("a.adoc", "= A\r\n"),
        ("art/p.png", PICTURE),
        ("raw.dat", "\0\r\n"),
        ("t.gif", "GIF\r\n"),
        ("drawing.svg", "<svg>\r\n</svg>"),
        (".gitattributes", "* text\n"),
    ];
    let root = f.project("Rules", &files);
    let versions = f.versions(&root);
    let before = everything(&root);
    let started = versions.start("Rules", "a.adoc", &kim());
    let all = "art/p.png, raw.dat, t.gif";
    assert_eq!(started, Err(about(CHANGED_BY_RULES, all)));
    assert_eq!(everything(&root), before);

    // A version that holds it from before the rule, and then a new picture.
    fs::remove_file(root.join(".gitattributes")).unwrap();
    versions.start("Rules", "a.adoc", &kim()).unwrap();
    let first = version(&versions, FIRST_VERSION);
    let new = PICTURE.replace("data", "a new picture");
    write(&root, ".gitattributes", "* text\n");
    write(&root, "art/p.png", &new);
    write(&root, "a.adoc", "= A2\r\n");
    let refused = |way: &str| about(&format!("{CHANGED_BY_RULES}{way}"), "art/p.png");
    let saved = save(&versions, "Two", &["a.adoc", "art/p.png"]);
    assert_eq!(saved, Err(refused(SAVE_REST)));
    for file in ["art/p.png", "a.adoc"] {
        let stopped = restore(&versions, &first, &[file]);
        assert_eq!(stopped, Err(refused(UNDO_FIRST)), "{file}");
    }
    assert_eq!(text(&root, "art/p.png"), new);
    assert_eq!(text(&root, "a.adoc"), "= A2\r\n");
    assert_eq!(list(&versions, None).len(), 1);
    // A text only gets other line endings, so it can be saved.
    save(&versions, "Text", &["a.adoc"]).unwrap();
}

fn about(message: &str, files: &str) -> Problem {
    Problem(409, message.replace("{}", files))
}

#[test]
fn a_file_that_is_no_text_is_not_damaged_either() {
    let Some(f) = fixture() else { return };
    // Neither has a NUL byte, but only the document is a text for the editor.
    let latin = b"Caf\xe9\r\n";
    let root = f.project(
        "Papers",
        &[("a.adoc", "= A\n"), ("list.csv", "a;\u{e5}\r\n")],
    );
    fs::write(root.join("old.txt"), latin).unwrap();
    let paper = b"%PDF-1.7\r\n\xe2\xe3\xcf\xd3\r\n".repeat(20_000);
    fs::write(root.join("paper.pdf"), &paper).unwrap();
    write(&root, ".gitattributes", "* text\n");
    let versions = f.versions(&root);
    let started = versions.start("Papers", "a.adoc", &kim());
    assert_eq!(started, Err(about(CHANGED_BY_RULES, "paper.pdf")));

    // A version from before the rule gives back every byte.
    fs::remove_file(root.join(".gitattributes")).unwrap();
    versions.start("Papers", "a.adoc", &kim()).unwrap();
    let first = version(&versions, FIRST_VERSION);
    fs::write(root.join("paper.pdf"), b"%PDF-1.7\n\xe2\n").unwrap();
    save(&versions, "Two", &["paper.pdf"]).unwrap();
    write(&root, ".git/info/attributes", "*.pdf text eol=crlf\n");
    let old = b"%PDF-1.7\n\xe3\n";
    fs::write(root.join("paper.pdf"), old).unwrap();
    let third = save(&versions, "Three", &["paper.pdf"]).unwrap().id;
    restore(&versions, &version(&versions, "Two"), &["paper.pdf"]).unwrap();
    restore(&versions, &third, &["paper.pdf"]).unwrap();
    assert_eq!(fs::read(root.join("paper.pdf")).unwrap(), old);
    // With this rule, the first one can't be recorded again.
    let refused = restore(&versions, &first, &["paper.pdf"]);
    let way_on = format!("{CHANGED_BY_RULES}{RESTORE_REST}");
    assert_eq!(refused, Err(about(&way_on, "paper.pdf")));
    assert_eq!(fs::read(root.join("paper.pdf")).unwrap(), old);
}

#[test]
fn a_picture_that_another_program_damaged_is_not_replaced() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Damaged", &[("a.adoc", "= A\n"), ("p.png", "\0one")]);
    let first = version(&versions, FIRST_VERSION);
    write(&root, ".gitattributes", "*.png text\n");
    write(&root, "p.png", PICTURE);
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "theirs"]);
    // Nothing has changed since then, but only the folder has the picture.
    assert_eq!(paths(&versions), NOTHING);
    write(&root, "a.adoc", "= A2\n");
    let refused = restore(&versions, &first, &["a.adoc", "p.png"]);
    assert_eq!(refused, named(409, NOT_KEPT, "p.png"));
    assert_eq!(text(&root, "p.png"), PICTURE);
    assert_eq!(text(&root, "a.adoc"), "= A2\n");
    assert_eq!(list(&versions, None).len(), 2);
}

#[test]
fn a_picture_that_only_a_rule_gives_back_is_not_replaced() {
    let Some(f) = fixture() else { return };
    // All its line breaks are CRLF, so the rule would make the same bytes from
    // the damaged ones. A restore doesn't use the rule for pictures.
    let (one, two) = ("GIF89a\r\none\r\n", "GIF89a\r\ntwo\r\n");
    let rule = ("sub/.gitattributes", "*.gif text eol=crlf\n");
    let (root, versions) = f.found("Theirs", &[("a.adoc", "= A\n"), rule, ("sub/p.gif", one)]);
    versions.adopt("a.adoc").unwrap();
    let first = version(&versions, "one");
    write(&root, "sub/p.gif", two);
    f.git(&root, &["commit", "-q", "-a", "-m", "two"]);
    let refused = restore(&versions, &first, &["sub/p.gif"]);
    assert_eq!(refused, named(409, NOT_KEPT, "sub/p.gif"));
    assert_eq!(text(&root, "sub/p.gif"), two);
    assert_eq!(notes(&list(&versions, None)), ["two", "one"]);
}

#[test]
fn a_picture_in_a_hidden_folder_is_checked_too() {
    let Some(f) = fixture() else { return };
    let files = [
        ("a.adoc", "= A\n"),
        (".gitattributes", "* text\n"),
        (".art/p.png", PICTURE),
        ("b/.q.png", PICTURE),
    ];
    let root = f.project("Hidden", &files);
    let versions = f.versions(&root);
    let before = everything(&root);
    let started = versions.start("Hidden", "a.adoc", &kim());
    assert_eq!(
        started,
        Err(about(CHANGED_BY_RULES, ".art/p.png, b/.q.png"))
    );
    assert_eq!(everything(&root), before);
}

#[test]
fn a_mark_that_a_version_filled_in_is_no_loss() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Marks", &[("a.adoc", "= A\n\n$Id$\n")]);
    let first = version(&versions, FIRST_VERSION);
    write(&root, ".git/info/attributes", "*.adoc ident\n");
    // The mark is that of an older text, as after an edit of a filled in one.
    for digits in [40, 64] {
        let mark = "0a".repeat(digits / 2);
        write(&root, "a.adoc", &format!("= A{digits}\n\n$Id: {mark} $\n"));
        restore(&versions, &first, &["a.adoc"]).unwrap();
        assert!(text(&root, "a.adoc").starts_with("= A\n\n$Id: "));
    }
    // Everything else is somebody's words.
    let count = list(&versions, None).len();
    for words in [
        "0a".repeat(19),
        "0A".repeat(20),
        "0g".repeat(20),
        format!("{} x", "0a".repeat(20)),
    ] {
        let mine = format!("= Mine\n\n$Id: {words} $\n");
        write(&root, "a.adoc", &mine);
        let refused = restore(&versions, &first, &["a.adoc"]);
        assert_eq!(refused, named(409, NOT_KEPT, "a.adoc"), "{words}");
        assert_eq!(text(&root, "a.adoc"), mine);
    }
    assert_eq!(list(&versions, None).len(), count);
}

#[test]
fn words_that_a_version_would_replace_are_kept() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Words", &[("a.adoc", "= A\n\n$Id$\n"), ("b.txt", "B\n")]);
    let first = version(&versions, FIRST_VERSION);
    write(&root, ".git/info/attributes", "*.adoc ident\n");
    let mine = "= A2\n\n$Id: my own words $\n";
    write(&root, "a.adoc", mine);
    write(&root, "b.txt", "B2\n");
    let refused = restore(&versions, &first, &["a.adoc", "b.txt"]);
    assert_eq!(refused, named(409, NOT_KEPT, "a.adoc"));
    assert_eq!(
        (text(&root, "a.adoc"), text(&root, "b.txt")),
        (mine.into(), "B2\n".into())
    );
    assert_eq!(list(&versions, None).len(), 1);
    // What a version gives back is no loss.
    write(&root, "a.adoc", "= A2\n\n$Id$\n");
    let second = save(&versions, "Two", &["a.adoc"]).unwrap().id;
    let filled = read(&versions, &second, "a.adoc").unwrap();
    assert!(filled.contains("$Id: "));
    write(&root, "a.adoc", &filled);
    restore(&versions, &first, &["a.adoc"]).unwrap();
    assert!(text(&root, "a.adoc").starts_with("= A\n"));
}

#[test]
fn a_picture_that_is_kept_elsewhere_counts_as_kept() {
    let Some(f) = fixture() else { return };
    let files = [
        ("a.adoc", "= A\n"),
        ("p.png", &*pointer(PICTURE)),
        ("q.png", "\0q"),
    ];
    let (root, versions) = f.started("Large", &files);
    let object = stored(&root, PICTURE);
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(&object, PICTURE).unwrap();
    // With Git LFS, the folder has the picture itself.
    write(&root, "p.png", PICTURE);
    let project = versions.here().unwrap();
    let last = project.last.clone().unwrap();
    let kept = |name: &str| project.entries_at(&last, &strings(&[name])).unwrap();
    let picture = kept("p.png");
    versions.check_content(&project, &picture, "").unwrap();
    let holds = |content: &str| {
        let entry = &picture["p.png"];
        project.holds("p.png", entry, content.as_bytes()).unwrap()
    };
    assert!(holds(PICTURE) && holds(&pointer(PICTURE)));
    assert!(!holds(&PICTURE.replace("\r\n", "\n")) && !holds("\0other"));
    let original = project.original("p.png", &picture["p.png"], "p.png");
    assert_eq!(original.unwrap(), PICTURE.as_bytes());
    // Without its content on this computer, nothing holds the picture.
    fs::remove_file(object).unwrap();
    assert!(!holds(PICTURE));
    // Any other content of another length was damaged on its way.
    write(&root, "q.png", "\0q\r\n");
    let refused = versions.check_content(&project, &kept("q.png"), "");
    assert_eq!(refused, Err(about(CHANGED_BY_RULES, "q.png")));
}

#[test]
fn a_text_in_another_encoding_comes_back() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Wide", &[("a.adoc", "= A\n")]);
    write(
        &root,
        ".gitattributes",
        "*.txt text working-tree-encoding=UTF-16LE eol=lf\n",
    );
    let wide = |text: &str| {
        text.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let file = root.join("wide.txt");
    fs::write(&file, wide("One å\n")).unwrap();
    let one = save(&versions, "One", &["wide.txt", ".gitattributes"])
        .unwrap()
        .id;
    fs::write(&file, wide("Two\n")).unwrap();
    restore(&versions, &one, &["wide.txt"]).unwrap();
    assert_eq!(fs::read(&file).unwrap(), wide("One å\n"));
    // With other line endings, the version wouldn't have the same bytes.
    fs::write(&file, wide("Two\r\n")).unwrap();
    let saved = save(&versions, "Two", &["wide.txt"]);
    assert_eq!(
        saved,
        Err(about(&format!("{CHANGED_BY_RULES}{SAVE_REST}"), "wide.txt"))
    );
}

#[test]
fn a_rule_for_line_endings_does_not_change_a_restored_picture() {
    let Some(f) = fixture() else { return };
    let old = "\0one\ntwo\n";
    let (root, versions) = f.started("Exact", &[("a.adoc", "= A\n"), ("p.png", old)]);
    let first = version(&versions, FIRST_VERSION);
    write(&root, ".git/info/attributes", "*.png text eol=crlf\n");
    write(&root, "p.png", "\0new\n");
    restore(&versions, &first, &["p.png"]).unwrap();
    assert_eq!(text(&root, "p.png"), old);
}

#[test]
fn nothing_to_restore_adds_no_version() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Same", &[("a.adoc", "= A\r\n"), ("b.txt", "B\n")]);
    let first = version(&versions, FIRST_VERSION);
    write(&root, ".git/info/attributes", "* text\n");
    write(&root, "a.adoc", "= A\n");
    save(&versions, "Two", &["a.adoc"]).unwrap();
    write(&root, "b.txt", "B2\n");
    // From now on, a version can't tell these line endings apart.
    assert_eq!(
        restore(&versions, &first, &["a.adoc"]),
        Err(Problem::new(ALREADY))
    );
    assert_eq!(notes(&list(&versions, None)), ["Two", FIRST_VERSION]);
    assert_eq!(paths(&versions), ["b.txt"]);
    assert_eq!(text(&root, "a.adoc"), "= A\n");
}

#[test]
fn a_setting_of_the_project_does_not_hide_equal_files() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Refresh", &[("a.adoc", "= A\n"), ("b.txt", "B\n")]);
    let first = version(&versions, FIRST_VERSION);
    f.git(&root, &["config", "diff.autoRefreshIndex", "false"]);
    write(&root, "b.txt", "B2\n");
    assert_eq!(
        restore(&versions, &first, &["a.adoc"]),
        Err(Problem::new(ALREADY))
    );
    assert_eq!(list(&versions, None).len(), 1);
}

#[test]
fn a_folder_in_other_letters_is_not_used() {
    let Some(f) = fixture() else { return };
    let files = [("Guide/One/a.txt", "one\n"), ("Guide/One/b.txt", "one\n")];
    let (root, versions) = f.started("Letters", &files);
    if !root.join("guide").exists() {
        eprintln!("Skipped: needs a disk that ignores the case of letters");
        return;
    }
    let first = version(&versions, FIRST_VERSION);
    f.git(&root, &["rm", "-q", "-r", "--cached", "Guide"]);
    fs::rename(root.join("Guide"), root.join("other")).unwrap();
    fs::rename(root.join("other"), root.join("guide")).unwrap();
    fs::remove_file(root.join("guide/One/a.txt")).unwrap();
    f.git(&root, &["-c", "core.ignoreCase=false", "add", "guide"]);
    f.git(&root, &["commit", "-q", "-m", "renamed"]);
    write(&root, "guide/One/b.txt", "two\n");
    let refused = restore(&versions, &first, &["Guide/One/a.txt"]);
    assert_eq!(refused, named(409, OTHER_LETTERS, "Guide/One/a.txt"));
    assert!(!root.join("guide/One/a.txt").exists());
    assert_eq!(list(&versions, None).len(), 2);
}

#[test]
fn a_restore_has_a_limit_for_all_its_files() {
    let Some(f) = fixture() else { return };
    let long = "x".repeat(TOGETHER as usize / 5);
    let names = ["a.txt", "b.txt", "c.txt"];
    let (root, versions) = f.started("Long", &names.map(|name| (name, long.as_str())));
    let first = version(&versions, FIRST_VERSION);
    for name in names {
        write(&root, name, &format!("{long}y"));
    }
    let refused = restore(&versions, &first, &names);
    assert_eq!(refused, Err(Problem(413, TOO_MANY.into())));
    assert_eq!(list(&versions, None).len(), 1);
    restore(&versions, &first, &names[..2]).unwrap();
}

#[test]
fn files_that_cannot_be_put_back_are_named() {
    let Some(f) = fixture() else { return };
    let names = ["a/one.txt", "b/two.txt", "c/three.txt"];
    let (root, versions) = f.started("N", &names.map(|name| (name, "one\n")));
    let first = version(&versions, FIRST_VERSION);
    for name in names {
        write(&root, name, "two\n");
    }
    // Another program changes the last file, which stops the restore, and then
    // also one that was written already.
    let files = names.map(|name| root.join(name));
    MEANWHILE.set(Some(Box::new(move |step| match step {
        Step::Writing(2) => fs::write(&files[2], "theirs\n").unwrap(),
        Step::PuttingBack => fs::write(&files[0], "mine\n").unwrap(),
        _ => (),
    })));
    let failed = restore(&versions, &first, &names);
    assert_eq!(failed, named(500, NOT_PUT_BACK, names[0]));
    assert_eq!(
        names.map(|name| text(&root, name)),
        ["mine\n", "two\n", "theirs\n"]
    );
    let last = &list(&versions, None)[0].id;
    assert_eq!(read(&versions, last, names[0]).unwrap(), "two\n");
}

#[test]
fn a_file_that_was_left_out_stays_out() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Out", &[("a.adoc", "one\n"), ("big/b.txt", "one\n")]);
    let first = version(&versions, FIRST_VERSION);
    // Somebody keeps this file out of the folder, so nothing shows it as gone.
    f.git(&root, &["update-index", "--skip-worktree", "big/b.txt"]);
    fs::remove_dir_all(root.join("big")).unwrap();
    write(&root, "a.adoc", "two\n");
    let refused = restore(&versions, &first, &["a.adoc", "big/b.txt"]);
    assert_eq!(refused, named(409, NOT_KEPT, "big/b.txt"));
    assert!(!root.join("big").exists());
    assert_eq!(text(&root, "a.adoc"), "two\n");
    assert_eq!(list(&versions, None).len(), 1);
}

#[test]
fn text_that_was_not_recorded_is_never_replaced() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Back", &[("a.adoc", "one\n")]);
    let first = version(&versions, FIRST_VERSION);
    let file = root.join("a.adoc");
    // Another program changes the file just before it's recorded, and changes
    // it back right after.
    write(&root, "a.adoc", "mine\n");
    MEANWHILE.set(Some(Box::new(move |step| match step {
        Step::BeforeRecording => fs::write(&file, "other\n").unwrap(),
        Step::AfterRecording => fs::write(&file, "mine\n").unwrap(),
        _ => (),
    })));
    let done = restore(&versions, &first, &["a.adoc"]);
    assert_eq!(done, named(409, CHANGED_MEANWHILE, "a.adoc"));
    assert_eq!(text(&root, "a.adoc"), "mine\n");
    let last = &list(&versions, None)[0];
    assert_eq!(last.note, BEFORE_RESTORING);
    assert_eq!(read(&versions, &last.id, "a.adoc").unwrap(), "other\n");
}

#[test]
fn a_version_that_cannot_be_recorded_puts_the_files_back() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("V", &[("a.adoc", "one\n"), ("new/b.txt", "one\n")]);
    let first = version(&versions, FIRST_VERSION);
    write(&root, "a.adoc", "two\n");
    fs::remove_dir_all(root.join("new")).unwrap();
    save(&versions, "Two", &["a.adoc", "new/b.txt"]).unwrap();
    let before = folder(&root);
    // Another program takes the lock as soon as the last file is written.
    let (file, lock) = (root.join("new/b.txt"), root.join(".git/index.lock"));
    let other = std::thread::spawn(move || {
        for _ in 0..200_000 {
            if file.exists() {
                return fs::write(lock, "").is_ok();
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        false
    });
    let stopped = restore(&versions, &first, &["a.adoc", "new/b.txt"]);
    assert!(other.join().unwrap());
    assert_eq!(stopped, Err(Problem::new(BUSY)));
    assert_eq!(folder(&root), before);
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    assert_eq!(list(&versions, None).len(), 2);
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_note_of_another_program_fits_on_one_line() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("O", &[("a.adoc", "= A\n")]);
    let long = "å".repeat(300);
    write(&root, "a.adoc", "= A2\n");
    f.git(
        &root,
        &[
            "commit",
            "-q",
            "-a",
            "-m",
            &format!("One\ttwo\u{2028}{long}\n\nMore"),
        ],
    );
    let theirs = f.git(&root, &["rev-parse", "main"]);
    write(&root, "a.adoc", "= A3\n");
    let done = restore(&versions, &theirs, &["a.adoc"]).unwrap();
    assert_eq!(done.version.note, format!("Restored “One two {long}”"));
    assert_eq!(list(&versions, None)[0], done.version);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// Does `then` when the restore comes to `step`.
    fn at(step: Step, mut then: impl FnMut() + 'static) {
        MEANWHILE.set(Some(Box::new(move |now| {
            if now == step {
                then();
            }
        })));
    }

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_failed_write_puts_the_others_back() {
        let Some(f) = fixture() else { return };
        let names = ["a.adoc", "locked/b.txt", "new/c.asc"];
        let (root, versions) = f.started("F", &names.map(|name| (name, "one\n")));
        let first = version(&versions, FIRST_VERSION);
        write(&root, "a.adoc", "two\r\n");
        write(&root, "locked/b.txt", "two\n");
        mode(&root.join("a.adoc"), 0o700);
        fs::remove_dir_all(root.join("new")).unwrap();
        let before = folder(&root);
        mode(&root.join("locked"), 0o500);
        if fs::write(root.join("locked/probe"), "").is_ok() {
            eprintln!("Skipped: needs a user who can't write to a read-only folder");
            return;
        }
        let failed = restore(&versions, &first, &["new/c.asc", "a.adoc", "locked/b.txt"]);
        mode(&root.join("locked"), 0o700);
        assert_eq!(failed, Err(Problem(500, CANT_RESTORE.into())));
        assert_eq!(folder(&root), before);
        let permissions = fs::metadata(root.join("a.adoc")).unwrap().permissions();
        assert_eq!(permissions.mode() & 0o777, 0o700);
        assert_eq!(
            notes(&list(&versions, None)),
            [BEFORE_RESTORING, FIRST_VERSION]
        );
        assert_eq!(paths(&versions), NOTHING);
        // Once the folder can be written to, all of it works.
        restore(&versions, &first, &names).unwrap();
        assert_eq!(text(&root, "locked/b.txt"), "one\n");
        let permissions = fs::metadata(root.join("a.adoc")).unwrap().permissions();
        assert_eq!(permissions.mode() & 0o777, 0o700);
    }

    #[test]
    fn a_link_is_never_written_through() {
        let Some(f) = fixture() else { return };
        let names = ["a.adoc", "b.txt", "art/p.png", "dead.asc"];
        let (root, versions) = f.started("L", &names.map(|name| (name, "one")));
        let first = version(&versions, FIRST_VERSION);
        let outside = f.project("outside", &[("b.txt", "theirs"), ("p.png", "theirs")]);
        for name in ["b.txt", "dead.asc", "art/p.png"] {
            fs::remove_file(root.join(name)).unwrap();
        }
        fs::remove_dir(root.join("art")).unwrap();
        symlink(outside.join("b.txt"), root.join("b.txt")).unwrap();
        symlink(outside.join("nothing"), root.join("dead.asc")).unwrap();
        symlink(&outside, root.join("art")).unwrap();
        write(&root, "a.adoc", "two");
        let before = everything(&outside);
        for name in &names[1..] {
            let refused = restore(&versions, &first, &["a.adoc", name]);
            assert_eq!(refused, named(409, NOT_KEPT, name));
        }
        // Also where the folder behind the link has no such file.
        fs::remove_file(outside.join("p.png")).unwrap();
        let refused = restore(&versions, &first, &["art/p.png"]);
        assert_eq!(refused, named(409, NOT_KEPT, "art/p.png"));
        write(&outside, "p.png", "theirs");
        // And where the link leads nowhere.
        fs::remove_file(root.join("art")).unwrap();
        symlink(outside.join("void"), root.join("art")).unwrap();
        let refused = restore(&versions, &first, &["art/p.png"]);
        assert_eq!(refused, named(409, NOT_KEPT, "art/p.png"));
        assert_eq!(everything(&outside), before);
        assert_eq!(text(&root, "a.adoc"), "two");
        assert!(
            fs::symlink_metadata(root.join("b.txt"))
                .unwrap()
                .is_symlink()
        );
        assert_eq!(list(&versions, None).len(), 1);
    }

    #[test]
    fn a_recorded_link_or_project_keeps_its_place() {
        let Some(f) = fixture() else { return };
        let (root, versions) = f.started(
            "K",
            &[
                ("a.adoc", "one\n"),
                ("dir/x.txt", "one\n"),
                ("y.asc", "one\n"),
            ],
        );
        let first = version(&versions, FIRST_VERSION);
        fs::remove_dir_all(root.join("dir")).unwrap();
        fs::remove_file(root.join("y.asc")).unwrap();
        symlink("a.adoc", root.join("dir")).unwrap();
        symlink("a.adoc", root.join("y.asc")).unwrap();
        f.git(&root, &["add", "."]);
        f.git(&root, &["commit", "-q", "-m", "links"]);
        let links = f.git(&root, &["rev-parse", "main"]);
        let refused = restore(&versions, &links, &["y.asc"]);
        assert_eq!(refused, named(404, NOT_READABLE, "y.asc"));
        // Nothing is in their place now, but the versions still have them.
        fs::remove_file(root.join("dir")).unwrap();
        fs::remove_file(root.join("y.asc")).unwrap();
        for name in ["dir/x.txt", "y.asc"] {
            assert_eq!(
                restore(&versions, &first, &[name]),
                named(409, NOT_KEPT, name)
            );
        }
        assert!(!root.join("dir").exists() && !root.join("y.asc").exists());
        assert_eq!(list(&versions, None).len(), 2);
    }

    #[test]
    fn files_that_stay_changed_are_named() {
        let Some(f) = fixture() else { return };
        let (root, versions) = f.started("N", &[("a/one.txt", "one\n"), ("b/two.txt", "one\n")]);
        let first = version(&versions, FIRST_VERSION);
        write(&root, "a/one.txt", "two\n");
        write(&root, "b/two.txt", "two\n");
        mode(&root.join("b"), 0o500);
        if fs::write(root.join("b/probe"), "").is_ok() {
            eprintln!("Skipped: needs a user who can't write to a read-only folder");
            return;
        }
        // Before the first file is put back, its folder is closed too.
        let folder = root.join("a");
        at(Step::PuttingBack, move || mode(&folder, 0o500));
        let failed = restore(&versions, &first, &["a/one.txt", "b/two.txt"]);
        mode(&root.join("a"), 0o700);
        mode(&root.join("b"), 0o700);
        assert_eq!(failed, named(500, NOT_PUT_BACK, "a/one.txt"));
        assert_eq!(text(&root, "a/one.txt"), "one\n");
        let last = &list(&versions, None)[0].id;
        assert_eq!(read(&versions, last, "a/one.txt").unwrap(), "two\n");
    }
}
