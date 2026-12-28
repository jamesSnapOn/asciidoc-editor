use super::{
    locks::MARKER,
    model::{Availability, Change, FileKind, Status, VersionKind, What},
    record::PENDING,
    *,
};
use crate::project_config::{self, FILE_NAME};
use std::{
    env,
    ffi::OsString,
    fs,
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

mod history;
mod lfs;
mod restore;
mod uses;

struct Fixture {
    dir: tempfile::TempDir,
}

/// An empty home folder, or `None` with a note when Git isn't installed.
fn fixture() -> Option<Fixture> {
    if Git::find(None, None).is_err() {
        eprintln!("Skipped: needs git");
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("home")).unwrap();
    Some(Fixture { dir })
}

fn kim() -> Writer {
    Writer {
        name: "Kim Berg".into(),
        email: "kim@example.com".into(),
    }
}

impl Fixture {
    /// The settings of the person who runs the tests are neither read nor changed.
    fn vars(&self) -> Vec<(OsString, OsString)> {
        let home = self.dir.path().join("home");
        env::vars_os()
            .filter(|(key, _)| {
                let key = key.to_string_lossy();
                !key.starts_with("GIT_")
                    && !["HOME", "USERPROFILE", "XDG_CONFIG_HOME"].contains(&&*key)
            })
            .chain([
                ("HOME".into(), home.clone().into()),
                ("USERPROFILE".into(), home.into()),
            ])
            .collect()
    }

    fn versions(&self, root: &Path) -> Versions {
        Versions::from_parts(Git::find_in(None, None, self.vars()), root)
    }

    /// Git as another program would run it: its exit code and what it printed.
    fn tried(&self, folder: &Path, args: &[&str]) -> (bool, String) {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Robin",
                "-c",
                "user.email=robin@example.com",
            ])
            .args(args)
            .current_dir(folder)
            .env_clear()
            .envs(self.vars())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).trim_end().to_owned(),
        )
    }

    fn git(&self, folder: &Path, args: &[&str]) -> String {
        let (done, text) = self.tried(folder, args);
        assert!(done, "{args:?}");
        text
    }

    fn project(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = self.dir.path().join(name);
        fs::create_dir_all(&root).unwrap();
        for (path, text) in files {
            write(&root, path, text);
        }
        root
    }

    /// A project that has a first version.
    fn started(&self, name: &str, files: &[(&str, &str)]) -> (PathBuf, Versions) {
        let root = self.project(name, files);
        let versions = self.versions(&root);
        versions.start(name, files[0].0, &kim()).unwrap();
        (root, versions)
    }

    /// A history that another program made, with one version of `files`.
    fn found(&self, name: &str, files: &[(&str, &str)]) -> (PathBuf, Versions) {
        let root = self.project(name, files);
        self.git(&root, &["init", "-q", "-b", "trunk"]);
        self.git(&root, &["add", "."]);
        self.git(&root, &["commit", "-q", "-m", "one"]);
        let versions = self.versions(&root);
        (root, versions)
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn save(versions: &Versions, note: &str, files: &[&str]) -> Result<Version, Problem> {
    let files: Vec<_> = files.iter().map(|f| f.to_string()).collect();
    versions.save(&versions.line()?, &kim(), note, &files, VersionKind::Saved)
}

/// A look when nothing else is going on.
fn look(versions: &Versions) -> Status {
    let (status, left) = versions.status().unwrap();
    if left {
        versions.repair();
    }
    status
}

fn changes(versions: &Versions) -> Vec<Change> {
    look(versions).changes
}

fn paths(versions: &Versions) -> Vec<String> {
    changes(versions).into_iter().map(|c| c.path).collect()
}

fn is(versions: &Versions) -> Availability {
    look(versions).availability
}

fn paused(message: &str, can_return: bool) -> Availability {
    Availability::Paused {
        message: message.into(),
        can_return,
    }
}

const NOTHING: [&str; 0] = [];

/// Every file and folder under `root` with its content.
fn everything(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut all = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(everything(&path));
            all.push((path, None));
        } else {
            let data = fs::read(&path).unwrap();
            all.push((path, Some(data)));
        }
    }
    all.sort();
    all
}

#[test]
fn starting_records_everything_as_the_first_version() {
    let Some(f) = fixture() else { return };
    let root = f.project(
        "Field notes",
        &[
            ("handbook/start.asc", "= Handbook\n"),
            ("extra/terms.txt", "= Terms\n"),
            ("extra/_drafts/plan.md", "Plan\n"),
            (".DS_Store", "x"),
            ("extra/~$terms.docx", "x"),
            (".asciidoc-editor-0123", "x"),
        ],
    );
    fs::write(root.join("extra/tap.png"), b"\x89PNG\r\n\x1a\n\0").unwrap();
    let versions = f.versions(&root);
    let off = look(&versions);
    assert_eq!(
        off.availability,
        Availability::Off {
            project_name: "Field notes".into()
        }
    );
    assert_eq!((off.changes.len(), off.writer), (0, None));
    assert_eq!(versions.line().unwrap_err(), Problem(409, NOT_ON.into()));
    // Asking changes nothing.
    assert!(!root.join(".git").exists() && !root.join(FILE_NAME).exists());

    let first = versions
        .start(" Field guide ", "handbook/start.asc", &kim())
        .unwrap();
    assert_eq!((first.note.as_str(), first.files), ("First version", 5));
    assert_eq!(first.kind, VersionKind::First);
    assert_eq!(first.author, "Kim Berg");
    assert_eq!(is(&versions), Availability::On);
    assert_eq!(paths(&versions), NOTHING);
    assert_eq!(f.git(&root, &["rev-list", "--all"]), first.id);
    assert_eq!(f.git(&root, &["log", "-1", "--format=%aI"]), first.time);
    assert_eq!(
        f.git(&root, &["log", "-1", "--format=%B|%an|%ae|%cn|%ce"]),
        "First version\n\nAsciiDoc-Editor-Kind: first\n\
         |Kim Berg|kim@example.com|Kim Berg|kim@example.com"
    );
    let text = fs::read_to_string(root.join(FILE_NAME)).unwrap();
    let config = project_config::parse(&text).unwrap();
    assert_eq!(config.name.as_deref(), Some("Field guide"));
    assert_eq!(config.versions_branch.as_deref(), Some("main"));
    assert_eq!(config.document, "handbook/start.asc");
    assert_eq!(
        versions.start("Again", "handbook/start.asc", &kim()),
        Err(Problem(409, HAS_HISTORY.into()))
    );
}

#[test]
fn starting_keeps_the_project_settings() {
    let Some(f) = fixture() else { return };
    let settings = r#"{"version":1,"document":"b.ad","name":"Old","mine":[1]}"#;
    let root = f.project("s", &[("b.ad", "= B\n"), (FILE_NAME, settings)]);
    let versions = f.versions(&root);
    assert_eq!(
        is(&versions),
        Availability::Off {
            project_name: "Old".into()
        }
    );
    versions.start("New", "b.ad", &kim()).unwrap();
    let text = fs::read_to_string(root.join(FILE_NAME)).unwrap();
    assert!(text.contains("\"mine\"") && text.contains("\"New\""));

    // A file from a newer editor is never written.
    let newer = r#"{"version":99,"document":"b.ad"}"#;
    let root = f.project("n", &[("b.ad", "= B\n"), (FILE_NAME, newer)]);
    assert_eq!(
        f.versions(&root).start("New", "b.ad", &kim()),
        Err(Problem(409, NEWER_SETTINGS.into()))
    );
    assert_eq!(everything(&root).len(), 2);
}

#[test]
fn changes_say_what_happened() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started(
        "Manual",
        &[
            ("a.adoc", "= Pumps\n\n== Start\n\nOn.\n\n== Stop\n\nOff.\n"),
            ("old/b.txt", "= Gone\n"),
            ("p.png", "one"),
        ],
    );
    write(
        &root,
        "a.adoc",
        "= Pumps\n\n== Start\n\nOn.\n\n== Stop\n\nNow.\n",
    );
    fs::remove_file(root.join("old/b.txt")).unwrap();
    write(&root, "p.png", "two");
    write(&root, "new/c.asciidoc", "== Part\n\nText.\n");
    write(&root, "notes.md", "x");
    let change = |path: &str, kind, what, title: Option<&str>, sections: &[&str]| Change {
        path: path.into(),
        kind,
        what,
        title: title.map(str::to_owned),
        sections: sections.iter().map(|s| s.to_string()).collect(),
    };
    assert_eq!(
        changes(&versions),
        [
            change(
                "a.adoc",
                FileKind::Text,
                What::Changed,
                Some("Pumps"),
                &["Stop"]
            ),
            change(
                "new/c.asciidoc",
                FileKind::Text,
                What::Added,
                Some("Part"),
                &[]
            ),
            change("notes.md", FileKind::Other, What::Added, None, &[]),
            change(
                "old/b.txt",
                FileKind::Text,
                What::Removed,
                Some("Gone"),
                &[]
            ),
            change("p.png", FileKind::Picture, What::Changed, None, &[]),
        ]
    );
}

#[test]
fn only_ticked_files_are_saved() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started(
        "Two",
        &[
            ("a.adoc", "= A\n"),
            ("b/b.asc", "= B\n"),
            ("c.txt", "= C\n"),
        ],
    );
    write(&root, "a.adoc", "= A2\n");
    write(&root, "b/b.asc", "= B2\n");
    fs::remove_file(root.join("c.txt")).unwrap();
    write(&root, "d.ad", "= D\n");
    let version = save(&versions, "  Two files ", &["a.adoc", "c.txt", "../x"]).unwrap();
    assert_eq!((version.note.as_str(), version.files), ("Two files", 2));
    assert_eq!(version.kind, VersionKind::Saved);
    assert_eq!(paths(&versions), ["b/b.asc", "d.ad"]);
    assert_eq!(f.git(&root, &["show", "main:b/b.asc"]), "= B");
    assert_eq!(f.git(&root, &["show", "main:a.adoc"]), "= A2");
    assert!(!f.tried(&root, &["cat-file", "-e", "main:c.txt"]).0);
    assert_eq!(f.git(&root, &["log", "-1", "--format=%B"]), "Two files");
    assert_eq!(f.git(&root, &["rev-list", "--count", "main"]), "2");
    assert!(!root.join(".git").join(MARKER).exists());
    assert!(!root.join(".git").join(PENDING).exists());
}

#[test]
fn a_file_another_program_staged_stays_unticked() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("S", &[("a.adoc", "= A\n"), ("b.adoc", "= B\n")]);
    write(&root, "a.adoc", "= A2\n");
    write(&root, "b.adoc", "= B2\n");
    write(&root, "n.txt", "= N\n");
    f.git(&root, &["add", "b.adoc", "n.txt"]);
    save(&versions, "A only", &["a.adoc"]).unwrap();
    assert_eq!(paths(&versions), ["b.adoc", "n.txt"]);
    let staged = ["diff", "--cached", "--name-only"];
    assert_eq!(f.git(&root, &staged), "b.adoc\nn.txt");
    assert_eq!(f.git(&root, &["show", "main:b.adoc"]), "= B");
}

#[test]
fn staged_text_that_the_folder_no_longer_has_is_not_a_change() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started(
        "S",
        &[("a.adoc", "= A\n"), ("b.txt", "= B\n"), ("c.ad", "= C\n")],
    );
    write(&root, "a.adoc", "= Staged\n");
    write(&root, "new.asc", "= New\n");
    f.git(&root, &["add", "."]);
    f.git(&root, &["rm", "-q", "--cached", "b.txt", "c.ad"]);
    write(&root, "a.adoc", "= A\n");
    fs::remove_file(root.join("new.asc")).unwrap();
    write(&root, "c.ad", "= C2\n");
    let before = everything(&root);
    assert_eq!(paths(&versions), ["c.ad"]);
    assert_eq!(changes(&versions)[0].what, What::Changed);
    // Looking at a project writes nothing, not even to its history.
    assert_eq!(everything(&root), before);
    // The other program's work stays as it was.
    assert_eq!(f.git(&root, &["show", ":a.adoc"]), "= Staged");
}

#[test]
fn files_that_settle_before_saving_are_skipped() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("S", &[("a.adoc", "= A\n"), ("b.txt", "= B\n")]);
    for file in ["a.adoc", "b.txt", "new.ad"] {
        write(&root, file, "= Changed\n");
    }
    let ticked = paths(&versions);
    assert_eq!(ticked.len(), 3);
    write(&root, "a.adoc", "= A\n");
    fs::remove_file(root.join("new.ad")).unwrap();
    let ticked: Vec<_> = ticked.iter().map(String::as_str).collect();
    assert_eq!(save(&versions, "One", &ticked).unwrap().files, 1);
    assert_eq!(paths(&versions), NOTHING);
    assert_eq!(
        save(&versions, "None", &ticked),
        Err(Problem(409, NOTHING_CHANGED.into()))
    );
    assert_eq!(f.git(&root, &["rev-list", "--count", "main"]), "2");
}

#[test]
fn unusual_names_are_saved() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Ö [1]", &[("main.adoc", "= M\n")]);
    let mut names = vec![
        "Översikt 2.adoc",
        "-dash.txt",
        ":(top)x.ad",
        "Cafe\u{301}/Re\u{301}sume\u{301}.asc",
        "#1 100%.txt",
        "it's.adoc",
    ];
    if !cfg!(windows) {
        names.extend([
            "a [b] * {c}.txt",
            "two\nlines.txt",
            "\"quoted\".adoc",
            "a\\b.txt",
        ]);
    } else {
        names.retain(|name| !name.contains(':'));
    }
    for name in &names {
        write(&root, name, "= T\n");
    }
    let listed = paths(&versions);
    assert_eq!(listed.len(), names.len(), "{listed:?}");
    let ticked: Vec<_> = listed.iter().map(String::as_str).collect();
    assert_eq!(
        save(&versions, "Names", &ticked).unwrap().files,
        names.len()
    );
    assert_eq!(paths(&versions), NOTHING);
    for name in &names {
        write(&root, name, "= T2\n");
    }
    assert_eq!(paths(&versions), listed);
    if !cfg!(windows) {
        // A name with `*` stands for itself.
        save(&versions, "One", &["a [b] * {c}.txt"]).unwrap();
        assert_eq!(paths(&versions).len(), names.len() - 1);
    }
    for name in &names {
        fs::remove_file(root.join(name)).unwrap();
    }
    assert_eq!(save(&versions, "Gone", &ticked).unwrap().files, names.len());
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn line_endings_survive_a_computer_that_converts_them() {
    let Some(f) = fixture() else { return };
    f.git(
        f.dir.path(),
        &["config", "--global", "core.autocrlf", "true"],
    );
    let files = [
        ("lf.adoc", "= A\n\nOne.\n"),
        ("crlf.txt", "= B\r\n\r\nTwo.\r\n"),
    ];
    let (root, versions) = f.started("L", &files);
    for (name, text) in files {
        let file = versions.git.as_ref().unwrap().at(&root).unwrap();
        let id = format!("main:{name}");
        for args in [
            &["cat-file", "blob", &id][..],
            &["cat-file", "--filters", &id],
        ] {
            assert_eq!(
                file.read(args, b"").unwrap().stdout,
                text.as_bytes(),
                "{name}"
            );
        }
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), text);
    }
    assert_eq!(paths(&versions), NOTHING);
}

/// The id of a process that no longer runs.
fn ended() -> u32 {
    let mut child = Command::new("git")
        .arg("--version")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child.wait().unwrap();
    child.id()
}

/// A lock and, with an age in seconds, the mark of a call by the editor.
fn lock(root: &Path, lock_age: u64, mark: Option<u64>) {
    let now = SystemTime::now();
    let put = |name: &str, text: &str, age: u64| {
        let path = root.join(".git").join(name);
        fs::write(&path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(now - Duration::from_secs(age)).unwrap();
    };
    put("index.lock", "", lock_age);
    if let Some(age) = mark {
        let time = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            - age;
        put(MARKER, &format!("{} {time}\n", ended()), age);
    }
}

#[test]
fn a_lock_left_by_the_app_is_cleared() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n");
    lock(&root, 200, Some(201));
    assert_eq!(paths(&versions), ["a.adoc"]);
    assert!(root.join(".git/index.lock").exists());
    save(&versions, "Saved", &["a.adoc"]).unwrap();
    assert!(!root.join(".git/index.lock").exists());
    assert!(!root.join(".git").join(MARKER).exists());
    assert_eq!(paths(&versions), NOTHING);
    // A name's own lock would also stop every later version.
    write(&root, "a.adoc", "= A3\n");
    lock(&root, 200, Some(201));
    fs::rename(
        root.join(".git/index.lock"),
        root.join(".git/refs/heads/main.lock"),
    )
    .unwrap();
    save(&versions, "Saved", &["a.adoc"]).unwrap();
}

#[test]
fn a_lock_from_another_program_is_respected() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n");
    // No mark, a mark newer than the lock, one that is too new, a lock that is
    // too new, and one made longer after the mark than a call can take.
    for (age, mark) in [
        (500, None),
        (500, Some(300)),
        (204, Some(200)),
        (60, Some(61)),
        (60, Some(300)),
        (200, Some(5000)),
    ] {
        lock(&root, age, mark);
        assert_eq!(
            save(&versions, "Saved", &["a.adoc"]),
            Err(Problem(409, BUSY.into()))
        );
        assert!(root.join(".git/index.lock").exists());
        let _ = fs::remove_file(root.join(".git").join(MARKER));
    }
    assert_eq!(f.git(&root, &["rev-list", "--count", "main"]), "1");
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    assert_eq!(paths(&versions), ["a.adoc"]);
    save(&versions, "Saved", &["a.adoc"]).unwrap();
}

#[test]
fn a_version_whose_list_of_files_failed_is_put_right() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n"), ("b.adoc", "= B\n")]);
    write(&root, "a.adoc", "= A2\n");
    write(&root, "new.txt", "= N\n");
    let new = save(&versions, "Saved", &["a.adoc", "new.txt"]).unwrap();
    // As it is when the last step didn't happen.
    f.git(&root, &["read-tree", "main~1"]);
    write(&root, "b.adoc", "= B2\n");
    let pending = root.join(".git").join(PENDING);
    fs::write(&pending, format!("{}\0\0+a.adoc\0+new.txt\0", new.id)).unwrap();
    let staged = ["diff", "--cached", "--name-only"];
    fs::write(root.join(".git/index.lock"), "").unwrap();
    // Until it can be put right, the files still don't show as changed.
    assert_eq!(paths(&versions), ["b.adoc"]);
    assert_eq!(f.git(&root, &staged), "a.adoc\nnew.txt");
    assert!(pending.exists());
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    assert_eq!(paths(&versions), ["b.adoc"]);
    assert_eq!(f.git(&root, &staged), "");
    assert!(!pending.exists());
    // It says nothing about another version than its own.
    fs::write(&pending, format!("{}\0\0+b.adoc\0", "0".repeat(40))).unwrap();
    assert_eq!(paths(&versions), ["b.adoc"]);
    assert_eq!(f.git(&root, &staged), "");
    assert!(!pending.exists());
}

#[test]
fn a_lock_during_the_last_step_does_not_fail_the_version() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n");
    write(&root, "b.txt", "= B\n");
    let history = root.join(".git");
    let other = std::thread::spawn({
        let history = history.clone();
        move || {
            // The line of versions moves next, and then the list of files.
            for _ in 0..100_000 {
                if history.join(PENDING).exists() {
                    return fs::write(history.join("index.lock"), "").is_ok();
                }
                std::thread::sleep(Duration::from_micros(100));
            }
            false
        }
    });
    let saved = save(&versions, "Saved", &["a.adoc", "b.txt"]);
    assert!(other.join().unwrap());
    assert_eq!(saved.unwrap().files, 2);
    assert_eq!(f.git(&root, &["rev-list", "--count", "main"]), "2");
    assert_eq!(paths(&versions), NOTHING);
    assert!(history.join(PENDING).exists());
    fs::remove_file(history.join("index.lock")).unwrap();
    assert_eq!(paths(&versions), NOTHING);
    assert!(!history.join(PENDING).exists());
    assert_eq!(f.git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn a_folder_that_shares_its_history_has_its_own_state() {
    let Some(f) = fixture() else { return };
    let (first, versions) = f.found("First", &[("a.adoc", "= A\n")]);
    let second = f.dir.path().join("Second");
    let path = second.to_str().unwrap();
    f.git(&first, &["worktree", "add", "-q", "-b", "two", path]);
    let other = f.versions(&second);
    other.adopt("a.adoc").unwrap();
    write(&second, "a.adoc", "= A2\n");
    save(&other, "Two", &["a.adoc", FILE_NAME]).unwrap();
    assert_eq!(paths(&other), NOTHING);
    assert_eq!(f.git(&first, &["rev-list", "--count", "trunk"]), "1");
    // The branch is in use in the other folder, so this one can't go to it.
    assert!(matches!(is(&versions), Availability::Paused { .. }));
    assert_eq!(versions.go_back(), Err(Problem(409, CANT_RETURN.into())));
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_late_repair_keeps_what_newer_versions_recorded() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n"), ("b.txt", "= B\n")]);
    fs::remove_file(root.join("a.adoc")).unwrap();
    write(&root, "b.txt", "= B2\n");
    let gone = save(&versions, "Gone", &["a.adoc", "b.txt"]).unwrap();
    write(&root, "a.adoc", "= Back\n");
    f.git(&root, &["add", "a.adoc"]);
    f.git(&root, &["commit", "-q", "-m", "theirs"]);
    // The list of files as if only the other program's version was in it.
    f.git(&root, &["update-index", "--force-remove", "b.txt"]);
    let pending = root.join(".git").join(PENDING);
    fs::write(&pending, format!("{}\0\0-a.adoc\0+b.txt\0", gone.id)).unwrap();
    assert_eq!(paths(&versions), NOTHING);
    assert!(!pending.exists());
    assert_eq!(f.git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn a_version_that_another_program_added_is_never_replaced() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n"), ("b.adoc", "= B\n")]);
    write(&root, "a.adoc", "= A2\n");
    let before = versions.here().unwrap();
    write(&root, "b.adoc", "= B2\n");
    f.git(&root, &["commit", "-q", "-m", "theirs", "b.adoc"]);
    let theirs = f.git(&root, &["rev-parse", "main"]);
    let files = before.entries.iter().collect::<Vec<_>>();
    assert_eq!(
        versions.record(&before, &files, &kim(), "Mine", VersionKind::Saved),
        Err(Problem(409, BUSY.into()))
    );
    assert_eq!(f.git(&root, &["rev-parse", "main"]), theirs);
    save(&versions, "Mine", &["a.adoc"]).unwrap();
    assert_eq!(f.git(&root, &["show", "main:b.adoc"]), "= B2");

    // Nor is one recorded when the project moved to another line meanwhile.
    write(&root, "a.adoc", "= A3\n");
    let before = versions.here().unwrap();
    f.git(&root, &["switch", "-q", "-c", "side"]);
    let files = before.entries.iter().collect::<Vec<_>>();
    assert_eq!(
        versions.record(&before, &files, &kim(), "Mine", VersionKind::Saved),
        Err(Problem(409, OTHER_TOOL.into()))
    );
    assert_eq!(f.git(&root, &["rev-list", "--count", "--all"]), "3");
}

#[test]
fn a_failed_start_leaves_the_folder_as_it_was() {
    let Some(f) = fixture() else { return };
    let settings = "{\"version\":1, \"document\":\"docs/a.asc\"}";
    for with_settings in [false, true] {
        let root = f.project(
            &format!("F{with_settings}"),
            &[
                ("docs/a.asc", "= A\n"),
                ("docs/secret.txt", "= S\n"),
                (".gitattributes", "secret.* filter=vault\n"),
            ],
        );
        if with_settings {
            write(&root, FILE_NAME, settings);
        }
        let before = everything(&root);
        let versions = f.versions(&root);
        assert_eq!(
            versions.start("F", "docs/a.asc", &kim()),
            Err(Problem(409, NEEDS_PROGRAM.replace("{}", "docs/secret.txt")))
        );
        assert_eq!(everything(&root), before);
        for (name, document) in [
            ("", "docs/a.asc"),
            ("a\nb", "docs/a.asc"),
            ("F", "../a.asc"),
        ] {
            assert!(versions.start(name, document, &kim()).is_err());
        }
        assert_eq!(everything(&root), before);
        assert!(matches!(is(&versions), Availability::Off { .. }));
    }
    // What is there already is never touched, also when Git can't read it.
    let root = f.project("Broken", &[("a.ad", "= A\n"), (".git/config", "[broken\n")]);
    let before = everything(&root);
    assert!(f.versions(&root).status().is_err());
    assert!(f.versions(&root).start("B", "a.ad", &kim()).is_err());
    assert_eq!(everything(&root), before);
}

#[test]
fn a_subfolder_project_leaves_the_rest_alone() {
    let Some(f) = fixture() else { return };
    let (top, _) = f.found(
        "Öppen",
        &[
            ("tools/x.txt", "x\n"),
            ("Bo\u{308}cker/guide/a.adoc", "= A\n"),
            ("Bo\u{308}cker/b.asc", "= B\n"),
        ],
    );
    let root = top.join("Bo\u{308}cker/guide");
    let versions = f.versions(&root);
    assert_eq!(is(&versions), Availability::Found { connection: None });
    versions.adopt("a.adoc").unwrap();
    assert_eq!(is(&versions), Availability::On);
    write(&top, "tools/x.txt", "x2\n");
    write(&top, "Böcker/b.asc", "= B2\n");
    f.git(&top, &["add", "tools/x.txt"]);
    write(&root, "a.adoc", "= A2\n");
    write(&root, "parts/c.txt", "= C\n");
    assert_eq!(paths(&versions), [FILE_NAME, "a.adoc", "parts/c.txt"]);
    assert_eq!(changes(&versions)[1].title.as_deref(), Some("A2"));
    save(&versions, "Mine", &["a.adoc", "parts/c.txt"]).unwrap();
    assert_eq!(paths(&versions), [FILE_NAME]);
    assert_eq!(f.git(&top, &["show", "trunk:tools/x.txt"]), "x");
    assert_eq!(f.git(&top, &["show", "trunk:Böcker/b.asc"]), "= B");
    assert_eq!(
        f.git(&top, &["diff", "--cached", "--name-only"]),
        "tools/x.txt"
    );
    // Going back would change the files outside the project too.
    fs::remove_file(root.join(FILE_NAME)).unwrap();
    f.git(&top, &["stash", "-q"]);
    f.git(&top, &["switch", "-q", "-c", "other"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, false));
    assert!(versions.go_back().is_err());
}

#[test]
fn a_folder_can_be_reached_by_another_name() {
    let Some(f) = fixture() else { return };
    let (root, _) = f.started("Guide", &[("a.adoc", "= A\n")]);
    #[cfg(unix)]
    {
        let link = f.dir.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert_eq!(is(&f.versions(&link)), Availability::On);
    }
    // Only where the disk takes both for the same name.
    let other = f.dir.path().join("GUIDE");
    if other.exists() {
        write(&root, "b/c.txt", "= C\n");
        assert_eq!(is(&f.versions(&other)), Availability::On);
        assert_eq!(paths(&f.versions(&other)), ["b/c.txt"]);
        let inside = f.versions(&other.join("B"));
        assert_eq!(paths(&inside), ["c.txt"]);
    }
}

#[test]
fn an_ignored_folder_can_start_its_own_history() {
    let Some(f) = fixture() else { return };
    let (top, _) = f.found("Work", &[("x.txt", "x\n"), (".gitignore", "/writing/\n")]);
    write(&top, "writing/a.ad", "= A\n");
    let root = top.join("writing");
    let versions = f.versions(&root);
    assert!(matches!(is(&versions), Availability::Off { .. }));
    versions.start("W", "a.ad", &kim()).unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert_eq!(paths(&versions), NOTHING);
    assert_eq!(f.git(&top, &["status", "--porcelain"]), "");
    assert_eq!(f.git(&top, &["rev-list", "--count", "--all"]), "1");
}

#[test]
fn a_found_history_is_used_only_when_asked() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("Found", &[("a/a.asc", "= A\n")]);
    let address = "https://kim:secret@dev.azure.com/contoso/_git/field-guides";
    f.git(&root, &["remote", "add", "origin", address]);
    let found = Availability::Found {
        connection: Some("Azure DevOps (contoso / field-guides)".into()),
    };
    write(&root, "a/a.asc", "= A2\n");
    assert_eq!(is(&versions), found);
    assert_eq!(paths(&versions), ["a/a.asc"]);
    assert_eq!(versions.line().unwrap_err(), Problem(409, NOT_ON.into()));
    assert_eq!(
        versions.reading_line().unwrap(),
        Line("refs/heads/trunk".into())
    );
    assert!(!root.join(FILE_NAME).exists());

    versions.adopt("a/a.asc").unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert_eq!(versions.line().unwrap(), Line("refs/heads/trunk".into()));
    assert_eq!(paths(&versions), [FILE_NAME, "a/a.asc"]);
    assert_eq!(f.git(&root, &["rev-list", "--count", "--all"]), "1");
    let text = fs::read_to_string(root.join(FILE_NAME)).unwrap();
    let config = project_config::parse(&text).unwrap();
    assert_eq!(config.versions_branch.as_deref(), Some("trunk"));
    assert!(!text.contains("backup"));

    // Without a branch there is no line to use.
    let (root, versions) = f.found("Loose", &[("a.txt", "= A\n")]);
    f.git(&root, &["switch", "-q", "--detach"]);
    assert_eq!(
        versions.adopt("a.txt"),
        Err(Problem(409, OTHER_TOOL.into()))
    );
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_history_without_versions_gets_its_first() {
    let Some(f) = fixture() else { return };
    for format in ["sha1", "sha256"] {
        let root = f.project(format, &[("a.adoc", "= A\n")]);
        let format = format!("--object-format={format}");
        f.git(&root, &["init", "-q", "-b", "notes/2026", &format]);
        let versions = f.versions(&root);
        assert_eq!(is(&versions), Availability::Found { connection: None });
        versions.adopt("a.adoc").unwrap();
        assert_eq!(save(&versions, "One", &["a.adoc"]).unwrap().files, 1);
        assert_eq!(paths(&versions), [FILE_NAME]);
        assert_eq!(save(&versions, "Two", &[FILE_NAME]).unwrap().files, 1);
    }
}

#[test]
fn another_branch_pauses_and_can_return() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("B", &[("a.adoc", "= A\n")]);
    let line = versions.line().unwrap();
    f.git(&root, &["switch", "-q", "-c", "side"]);
    write(&root, "a.adoc", "= Side\n");
    f.git(&root, &["commit", "-q", "-a", "-m", "side"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));
    assert_eq!(versions.reading_line().unwrap(), line);
    assert!(versions.line().is_err());
    write(&root, "a.adoc", "= Unsaved\n");
    let changed = Err(Problem(409, CHANGED_SINCE.into()));
    assert_eq!(is(&versions), paused(CHANGED_SINCE, false));
    assert_eq!(paths(&versions), ["a.adoc"]);
    assert_eq!(versions.go_back(), changed);
    let files = ["a.adoc".to_owned()];
    assert_eq!(
        versions.save(&line, &kim(), "x", &files, VersionKind::Saved),
        Err(Problem(409, OTHER_TOOL.into()))
    );
    assert_eq!(
        fs::read_to_string(root.join("a.adoc")).unwrap(),
        "= Unsaved\n"
    );
    write(&root, "a.adoc", "= Side\n");
    // A new file is a change too, and so is one that is only staged.
    write(&root, "new.txt", "= New\n");
    assert_eq!(is(&versions), paused(CHANGED_SINCE, false));
    f.git(&root, &["add", "new.txt"]);
    assert_eq!(is(&versions), paused(CHANGED_SINCE, false));
    f.git(&root, &["rm", "-q", "-f", "new.txt"]);
    // Undoing the change helps only when nothing else is in the way.
    write(&root, "a.adoc", "= Unsaved\n");
    f.git(&root, &["config", "filter.vault.smudge", "cat"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, false));
    f.git(&root, &["config", "--unset", "filter.vault.smudge"]);
    write(&root, "a.adoc", "= Side\n");
    versions.go_back().unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert_eq!(fs::read_to_string(root.join("a.adoc")).unwrap(), "= A\n");

    // A project whose own branch is gone can't return.
    f.git(&root, &["switch", "-q", "side"]);
    f.git(&root, &["branch", "-q", "-D", "main"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, false));
}

#[test]
fn the_editors_own_file_is_not_in_the_way_back() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("Taken over", &[("a.adoc", "= A\n")]);
    f.git(&root, &["switch", "-q", "-c", "side"]);
    write(&root, "a.adoc", "= Side\n");
    f.git(&root, &["commit", "-q", "-a", "-m", "side"]);
    f.git(&root, &["switch", "-q", "trunk"]);
    versions.adopt("a.adoc").unwrap();
    let settings = fs::read(root.join(FILE_NAME)).unwrap();
    f.git(&root, &["switch", "-q", "side"]);
    // Also what a stopped service left of a file that it was writing.
    let left = format!(".asciidoc-editor-{}", "0a".repeat(32));
    write(&root, &left, "half");
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));
    // A file of the writer's still is.
    write(&root, "new.txt", "= New\n");
    assert_eq!(is(&versions), paused(CHANGED_SINCE, false));
    assert_eq!(versions.go_back(), Err(Problem(409, CHANGED_SINCE.into())));
    fs::remove_file(root.join("new.txt")).unwrap();
    versions.go_back().unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert_eq!(fs::read_to_string(root.join("a.adoc")).unwrap(), "= A\n");
    assert_eq!(fs::read(root.join(FILE_NAME)).unwrap(), settings);
    assert_eq!(fs::read_to_string(root.join(&left)).unwrap(), "half");
    assert_eq!(paths(&versions), [FILE_NAME]);

    // Once a version has it, one that isn't the same is never replaced.
    save(&versions, "settings", &[FILE_NAME]).unwrap();
    f.git(&root, &["switch", "-q", "side"]);
    write(&root, FILE_NAME, "mine");
    let message = IN_THE_WAY.replace("{}", FILE_NAME);
    assert_eq!(versions.go_back(), Err(Problem(409, message)));
    assert_eq!(fs::read_to_string(root.join(FILE_NAME)).unwrap(), "mine");
    // The other tool has begun to save this one.
    f.git(&root, &["add", FILE_NAME]);
    assert_eq!(is(&versions), paused(CHANGED_SINCE, false));
}

#[test]
fn a_changed_settings_file_goes_along_or_stays() {
    let Some(f) = fixture() else { return };
    let settings = r#"{"version":1,"document":"a.adoc"}"#;
    let (root, versions) = f.found("Shared", &[("a.adoc", "= A\n"), (FILE_NAME, settings)]);
    f.git(&root, &["branch", "side"]);
    versions.adopt("a.adoc").unwrap();
    let ours = fs::read(root.join(FILE_NAME)).unwrap();
    assert_ne!(ours, settings.as_bytes());
    f.git(&root, &["switch", "-q", "side"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));
    versions.go_back().unwrap();
    assert_eq!(fs::read(root.join(FILE_NAME)).unwrap(), ours);

    save(&versions, "settings", &[FILE_NAME]).unwrap();
    f.git(&root, &["switch", "-q", "side"]);
    write(&root, FILE_NAME, "mine");
    assert_eq!(versions.go_back(), Err(Problem(409, CHANGED_SINCE.into())));
    assert_eq!(fs::read_to_string(root.join(FILE_NAME)).unwrap(), "mine");
}

#[test]
fn going_back_loses_nothing() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("B", &[("a.adoc", "= A\n"), ("log.txt", "= Log\n")]);
    // The other branch ignores a file that the project's own one has.
    f.git(&root, &["switch", "-q", "-c", "side"]);
    f.git(&root, &["rm", "-q", "log.txt"]);
    write(&root, ".gitignore", "log.txt\n");
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    write(&root, "log.txt", "= Mine\n");
    let message = IN_THE_WAY.replace("{}", "log.txt");
    assert_eq!(versions.go_back(), Err(Problem(409, message)));
    assert_eq!(
        fs::read_to_string(root.join("log.txt")).unwrap(),
        "= Mine\n"
    );
    fs::remove_file(root.join("log.txt")).unwrap();
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));

    // Without a branch, a version that nothing else leads to would be lost.
    f.git(&root, &["switch", "-q", "--detach"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));
    f.git(&root, &["commit", "-q", "--allow-empty", "-m", "loose"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, false));
    f.git(&root, &["tag", "kept"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));

    // A program that changes files on their way out isn't run.
    f.git(&root, &["config", "filter.vault.smudge", "cat"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, false));
    assert!(versions.go_back().is_err());
    f.git(&root, &["config", "--unset", "filter.vault.smudge"]);
    versions.go_back().unwrap();
    assert_eq!(is(&versions), Availability::On);
}

#[test]
fn going_back_needs_lfs_for_its_files() {
    let Some(f) = fixture() else { return };
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 1\n";
    let text = ("img/about.txt", pointer);
    let (root, versions) = f.started("B", &[("a.adoc", "= A\n"), text]);
    if versions.git.as_ref().unwrap().has_lfs() {
        eprintln!("Skipped: needs a computer without git-lfs");
        return;
    }
    // A text about such files isn't one of them.
    f.git(&root, &["switch", "-q", "-c", "side"]);
    f.git(&root, &["rm", "-q", "img/about.txt"]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    versions.go_back().unwrap();
    assert_eq!(fs::read_to_string(root.join(text.0)).unwrap(), pointer);

    write(&root, ".gitattributes", "*.png filter=lfs\n");
    write(&root, "img/p.png", pointer);
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "picture"]);
    f.git(&root, &["switch", "-q", "side"]);
    assert_eq!(
        versions.go_back(),
        Err(Problem(409, NEEDS_LFS.replace("{}", "img/p.png")))
    );
    assert!(!root.join("img").exists());

    f.git(&root, &["switch", "-q", "main"]);
    write(&root, ".gitattributes", "*.jpg filter=lfs\n");
    write(&root, "img/q.jpg", "picture");
    assert_eq!(
        save(&versions, "Pictures", &[".gitattributes", "img/q.jpg"]),
        Err(Problem(409, NEEDS_LFS.replace("{}", "img/q.jpg")))
    );
    assert_eq!(f.git(&root, &["rev-list", "--count", "main"]), "2");
}

#[test]
fn files_for_another_program_are_refused() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("V", &[("a.adoc", "= A\n"), ("k/old.txt", "= K\n")]);
    write(
        &root,
        ".gitattributes",
        "k/* filter=vault\nplain.txt -filter\n",
    );
    write(&root, "k/new, one.txt", "secret");
    write(&root, "k/old.txt", "secret");
    write(&root, "plain.txt", "= P\n");
    assert_eq!(
        save(
            &versions,
            "All",
            &["k/new, one.txt", "k/old.txt", "plain.txt"]
        ),
        Err(Problem(
            409,
            format!("{NEEDS_PROGRAM}{SAVE_REST}").replace("{}", "k/new, one.txt, k/old.txt")
        ))
    );
    save(&versions, "Plain", &["plain.txt", ".gitattributes"]).unwrap();
    // A file that is gone needs no program.
    fs::remove_file(root.join("k/old.txt")).unwrap();
    save(&versions, "Gone", &["k/old.txt"]).unwrap();
    assert_eq!(paths(&versions), ["k/new, one.txt"]);
}

#[test]
fn a_file_can_become_a_folder_and_back() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("D", &[("a.adoc", "= A\n"), ("part", "x\n")]);
    fs::remove_file(root.join("part")).unwrap();
    write(&root, "part/one.txt", "= One\n");
    write(&root, "part/two.txt", "= Two\n");
    assert_eq!(paths(&versions), ["part", "part/one.txt", "part/two.txt"]);
    assert_eq!(
        save(&versions, "Folder", &["part/one.txt"]).unwrap().files,
        2
    );
    assert_eq!(paths(&versions), ["part/two.txt"]);
    save(&versions, "Two", &["part/two.txt"]).unwrap();
    fs::remove_dir_all(root.join("part")).unwrap();
    write(&root, "part", "y\n");
    assert_eq!(save(&versions, "File", &["part"]).unwrap().files, 3);
    assert_eq!(paths(&versions), NOTHING);
    assert_eq!(f.git(&root, &["show", "main:part"]), "y");
}

#[cfg(unix)]
#[test]
fn links_and_projects_inside_stay_as_they_are() {
    use std::os::unix::fs::symlink;
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("N", &[("a.adoc", "= A\n"), ("b.adoc", "= B\n")]);
    symlink("a.adoc", root.join("was.adoc")).unwrap();
    symlink("a.adoc", root.join("moved.adoc")).unwrap();
    symlink("a.adoc", root.join("dir")).unwrap();
    f.found("N/inner", &[("x.txt", "x\n")]);
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "links"]);
    versions.adopt("a.adoc").unwrap();
    f.found("N/other", &[("y.txt", "y\n")]);
    write(&root, "inner/x.txt", "x2\n");
    for link in ["was.adoc", "moved.adoc", "dir"] {
        fs::remove_file(root.join(link)).unwrap();
    }
    write(&root, "was.adoc", "= Now a file\n");
    symlink("b.adoc", root.join("moved.adoc")).unwrap();
    write(&root, "dir/c.txt", "= In place of a link\n");
    fs::remove_file(root.join("b.adoc")).unwrap();
    symlink("a.adoc", root.join("b.adoc")).unwrap();
    symlink("a.adoc", root.join("new.adoc")).unwrap();
    f.git(&root, &["add", "new.adoc"]);
    write(&root, "a.adoc", "= A2\n");
    assert_eq!(paths(&versions), [FILE_NAME, "a.adoc"]);
    let all = [
        "a.adoc",
        "was.adoc",
        "b.adoc",
        "dir/c.txt",
        "new.adoc",
        "inner",
    ];
    assert_eq!(save(&versions, "One", &all).unwrap().files, 1);
    let kinds = f.git(&root, &["ls-tree", "trunk"]);
    assert_eq!(kinds.matches("120000").count(), 3, "{kinds}");
    assert_eq!(kinds.matches("160000").count(), 1, "{kinds}");
}

#[cfg(unix)]
#[test]
fn nothing_here_starts_a_program_of_the_project() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("H", &[("a.adoc", "= A\n"), ("b.txt", "= B\n")]);
    let ran = f.dir.path().join("ran");
    let program = f.dir.path().join("hooks/program");
    write(
        f.dir.path(),
        "hooks/program",
        &format!("#!/bin/sh\necho x >> '{}'\n", ran.display()),
    );
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    for name in [
        "post-checkout",
        "post-index-change",
        "reference-transaction",
    ] {
        std::os::unix::fs::symlink(&program, f.dir.path().join("hooks").join(name)).unwrap();
    }
    f.git(&root, &["branch", "side"]);
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/attributes"), "* diff=x\n").unwrap();
    let program = program.to_str().unwrap();
    for (key, value) in [
        (
            "core.hooksPath",
            f.dir.path().join("hooks").to_str().unwrap(),
        ),
        ("core.fsmonitor", program),
        ("diff.x.textconv", program),
        ("diff.x.command", program),
    ] {
        f.git(&root, &["config", key, value]);
    }
    write(&root, "b.txt", "= B2\n");
    f.tried(&root, &["diff"]);
    assert!(ran.exists());
    f.tried(&root, &["add", "b.txt"]);
    fs::remove_file(&ran).unwrap();
    write(&root, "a.adoc", "= A2\n");
    write(&root, "b.txt", "= B3\n");
    assert_eq!(paths(&versions), ["a.adoc", "b.txt"]);
    save(&versions, "Both", &["a.adoc", "b.txt"]).unwrap();
    assert!(!ran.exists());
    f.tried(&root, &["switch", "-q", "side"]);
    fs::remove_file(&ran).unwrap();
    versions.go_back().unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert!(!ran.exists());
}

#[test]
fn an_unfinished_merge_pauses() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("M", &[("a.adoc", "= A\n")]);
    f.git(&root, &["switch", "-q", "-c", "side"]);
    write(&root, "a.adoc", "= Side\n");
    f.git(&root, &["commit", "-q", "-a", "-m", "side"]);
    f.git(&root, &["switch", "-q", "main"]);
    write(&root, "a.adoc", "= Main\n");
    save(&versions, "Main", &["a.adoc"]).unwrap();
    for start in [
        ["merge", "side"],
        ["cherry-pick", "side"],
        ["rebase", "side"],
    ] {
        assert!(!f.tried(&root, &start).0);
        assert_eq!(is(&versions), paused(UNFINISHED, false), "{start:?}");
        // Settled, but not finished.
        write(&root, "a.adoc", "= Both\n");
        f.git(&root, &["add", "a.adoc"]);
        assert_eq!(is(&versions), paused(UNFINISHED, false), "{start:?}");
        assert!(versions.line().is_err());
        f.git(&root, &[start[0], "--abort"]);
        assert_eq!(is(&versions), Availability::On);
    }
    // Both sides in one file, and nothing else that tells.
    write(&root, "a.adoc", "= Kept\n");
    f.git(&root, &["stash", "-q"]);
    write(&root, "a.adoc", "= Other\n");
    save(&versions, "Other", &["a.adoc"]).unwrap();
    assert!(!f.tried(&root, &["stash", "pop"]).0);
    assert_eq!(is(&versions), paused(UNFINISHED, false));
}

#[test]
fn a_settings_file_that_names_another_branch_pauses() {
    let Some(f) = fixture() else { return };
    let settings = |branch: &str| {
        format!(r#"{{"version":1,"document":"a.txt","versions":{{"branch":"{branch}"}}}}"#)
    };
    let (root, versions) = f.found("P", &[("a.txt", "= A\n"), (FILE_NAME, &settings("own"))]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, false));
    assert_eq!(
        versions.reading_line().unwrap(),
        Line("refs/heads/own".into())
    );
    assert_eq!(
        versions.adopt("a.txt"),
        Err(Problem(409, OTHER_TOOL.into()))
    );
    f.git(&root, &["branch", "own"]);
    assert_eq!(is(&versions), paused(OTHER_TOOL, true));
    versions.go_back().unwrap();
    assert_eq!(is(&versions), Availability::Found { connection: None });
    // A name that can't be one says nothing.
    for name in [
        "-f", "--detach", "a..b", "HEAD", "x.lock", "@{-1}", "a b", "",
    ] {
        write(&root, FILE_NAME, &settings(name));
        assert_eq!(
            is(&versions),
            Availability::Found { connection: None },
            "{name}"
        );
        assert_eq!(
            versions.reading_line().unwrap(),
            Line("refs/heads/own".into())
        );
    }
    f.git(&root, &["config", "asciidoc-editor.branch", "--orphan"]);
    assert_eq!(is(&versions), Availability::Found { connection: None });
    versions.adopt("a.txt").unwrap();
    assert_eq!(versions.line().unwrap(), Line("refs/heads/own".into()));
}

#[test]
fn a_history_of_another_folder_is_left_alone() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("W", &[("a.adoc", "= A\n")]);
    let other = f.project("Other", &[("a.adoc", "= Theirs\n")]);
    f.git(&root, &["config", "core.worktree", other.to_str().unwrap()]);
    assert_eq!(is(&versions), paused(OTHER_FOLDER, false));
    assert_eq!(paths(&versions), NOTHING);
    for result in [
        save(&versions, "x", &["a.adoc"]).map(|_| ()),
        versions.adopt("a.adoc"),
        versions.go_back(),
        versions.reading_line().map(|_| ()),
        versions.start("W", "a.adoc", &kim()).map(|_| ()),
    ] {
        assert_eq!(result, Err(Problem(409, OTHER_FOLDER.into())));
    }
    assert_eq!(everything(&other).len(), 1);
}

#[test]
fn notes_and_writers_are_checked() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("C", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n");
    let long = "å".repeat(200);
    for note in [
        "",
        "  \t",
        "a\nb",
        "a\u{2028}b",
        "a\0b",
        &format!("{long}a"),
    ] {
        assert_eq!(
            save(&versions, note, &["a.adoc"]),
            Err(Problem(400, BAD_NOTE.into())),
            "{note:?}"
        );
    }
    let line = versions.line().unwrap();
    let files = ["a.adoc".to_owned()];
    for (name, email, message) in [
        (" ", "", NO_WRITER),
        ("<>", "", BAD_WRITER),
        ("Kim\u{7}", "", BAD_WRITER),
        ("Kim\0", "", BAD_WRITER),
        ("Kim\nBerg", "", BAD_WRITER),
        ("Kim", "a@b\nc", BAD_WRITER),
        ("Kim", "a@b\0", BAD_WRITER),
    ] {
        let writer = Writer {
            name: name.into(),
            email: email.into(),
        };
        let saved = versions.save(&line, &writer, "x", &files, VersionKind::Saved);
        assert_eq!(
            saved,
            Err(Problem(400, message.into())),
            "{name:?} {email:?}"
        );
    }
    assert_eq!(save(&versions, &long, &["a.adoc"]).unwrap().note, long);
    // The note of a version that the editor adds can hold another note.
    write(&root, "a.adoc", "= A3\n");
    let note = format!("Restored “{long}”");
    let restored = versions.save(&line, &kim(), &note, &files, VersionKind::Restored);
    assert_eq!(restored.unwrap().kind, VersionKind::Restored);
    assert_eq!(
        f.git(&root, &["log", "-1", "--format=%B"]),
        format!("{note}\n\nAsciiDoc-Editor-Kind: restored")
    );
}

#[test]
fn a_computer_without_git_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let versions = Versions::from_parts(Err(git::NO_GIT), dir.path());
    assert_eq!(
        is(&versions),
        Availability::NoGit {
            message: git::NO_GIT.into()
        }
    );
    assert_eq!(
        versions.line().unwrap_err(),
        Problem(409, git::NO_GIT.into())
    );
}

#[test]
fn messages_have_no_git_words_and_have_swedish_entries() {
    let labels = include_str!("../../../assets/sv.tsv");
    let swedish = |text: &str| {
        let line = labels
            .lines()
            .find_map(|line| line.strip_prefix(text)?.strip_prefix('\t'));
        line.unwrap_or_else(|| panic!("no Swedish for {text}"))
            .to_owned()
    };
    let named = [git::NO_GIT, git::OLD_GIT, NEEDS_LFS];
    for text in named {
        swedish(text);
    }
    let english = [
        "git",
        "commit",
        "commits",
        "branch",
        "push",
        "pull",
        "merge",
        "rebase",
        "checkout",
        "repository",
        "head",
        "index",
        "hash",
    ];
    let forbidden = |text: &str, words: &[&str]| {
        let text = text.to_lowercase();
        let found = text.split(|c: char| !c.is_alphanumeric());
        found.filter(|word| words.contains(word)).count()
    };
    // What the writer can do about these files depends on what they stopped.
    let ways = [SAVE_REST, RESTORE_REST, UNDO_FIRST];
    let stopped =
        ways.map(|way| [NEEDS_PROGRAM, CHANGED_BY_RULES].map(|text| format!("{text}{way}")));
    for text in stopped.iter().flatten().map(String::as_str).chain([
        git::EXTRA_PROGRAM,
        git::FAILED,
        git::TOO_LONG,
        NEEDS_PROGRAM,
        OTHER_FOLDER,
        OTHER_TOOL,
        CHANGED_SINCE,
        UNFINISHED,
        BUSY,
        NOTHING_CHANGED,
        NOT_ON,
        HAS_HISTORY,
        CANT_RETURN,
        IN_THE_WAY,
        NEWER_SETTINGS,
        NO_VERSION,
        NOT_READABLE,
        NOT_HERE,
        TOO_LARGE,
        NOT_IN_VERSION,
        ALREADY,
        CANT_RESTORE,
        NOT_KEPT,
        CHANGED_MEANWHILE,
        NOT_PUT_BACK,
        CHANGED_BY_RULES,
        OTHER_LETTERS,
        TOO_MANY,
        BAD_NOTE,
        BAD_PROJECT_NAME,
        NO_WRITER,
        UNKNOWN_WRITER,
        TOO_MANY_NAMES,
        BAD_WRITER,
        FIRST_VERSION,
        BEFORE_RESTORING,
        RESTORED,
    ]) {
        assert_eq!(forbidden(text, &english), 0, "{text}");
        let sv = swedish(text);
        assert_eq!(forbidden(&sv, &english), 0, "{sv}");
        assert_eq!(text.matches("{}").count(), sv.matches("{}").count());
    }
}

#[cfg(unix)]
#[test]
fn a_lock_of_a_process_that_still_runs_is_respected() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n");
    lock(&root, 200, Some(201));
    let marker = root.join(".git").join(MARKER);
    let text = fs::read_to_string(&marker).unwrap();
    let time = text.split_once(' ').unwrap().1;
    fs::write(&marker, format!("{} {time}", std::process::id())).unwrap();
    let saved = save(&versions, "Saved", &["a.adoc"]);
    assert_eq!(saved, Err(Problem(409, BUSY.into())));
    assert!(root.join(".git/index.lock").exists() && marker.exists());
    // The editor names no process once it has stopped a call itself.
    fs::write(&marker, format!("0 {time}")).unwrap();
    save(&versions, "Saved", &["a.adoc"]).unwrap();
}

#[test]
fn an_old_mark_without_a_lock_is_removed() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    let marker = root.join(".git").join(MARKER);
    lock(&root, 0, Some(300));
    assert_eq!(is(&versions), Availability::On);
    assert!(marker.exists());
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert!(!marker.exists());
    lock(&root, 0, Some(30));
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    assert_eq!(is(&versions), Availability::On);
    assert!(marker.exists());
}

#[test]
fn two_starts_at_once_lose_nothing() {
    let Some(f) = fixture() else { return };
    for (round, wait) in [0, 0, 2, 5, 10, 20, 30, 50, 80].into_iter().enumerate() {
        let root = f.project(
            &format!("P{round}"),
            &[("a.adoc", "= A\n"), ("b/c.txt", "= C\n")],
        );
        let results = std::thread::scope(|scope| {
            let start = |name: &'static str, wait| {
                let versions = f.versions(&root);
                scope.spawn(move || {
                    std::thread::sleep(Duration::from_millis(wait));
                    versions.start(name, "a.adoc", &kim())
                })
            };
            let both = [start("One", 0), start("Two", wait)];
            both.map(|thread| thread.join().unwrap())
        });
        let started: Vec<_> = results.iter().flatten().collect();
        assert_eq!(started.len(), 1, "{wait}: {results:?}");
        assert_eq!(f.git(&root, &["rev-list", "--all"]), started[0].id);
        let versions = f.versions(&root);
        assert_eq!(is(&versions), Availability::On);
        assert_eq!(paths(&versions), NOTHING);
        // The loser didn't put its own settings in the place of the others.
        let name = if results[0].is_ok() { "One" } else { "Two" };
        let text = fs::read_to_string(root.join(FILE_NAME)).unwrap();
        assert!(text.contains(name), "{text}");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 4);
    }
}

#[test]
fn a_history_made_during_a_start_is_never_removed() {
    let Some(f) = fixture() else { return };
    // Made between the look at the folder and the claim.
    let (root, versions) = f.found("Before", &[("a.adoc", "= A\n")]);
    let before = everything(&root);
    assert_eq!(
        versions.claim().err(),
        Some(Problem(409, HAS_HISTORY.into()))
    );
    assert_eq!(everything(&root), before);
    // Recorded after the claim, and then the start fails.
    let root = f.project("After", &[("a.adoc", "= A\n")]);
    let versions = f.versions(&root);
    let claim = versions.claim().unwrap();
    f.git(&root, &["init", "-q", "-b", "main"]);
    f.git(&root, &["add", "a.adoc"]);
    f.git(&root, &["commit", "-q", "-m", "theirs"]);
    versions.give_up(claim);
    assert_eq!(f.git(&root, &["rev-list", "--count", "main"]), "1");
    assert_eq!(is(&versions), Availability::Found { connection: None });
    // One that an earlier start left stays too, and still counts as none.
    let root = f.project("Left", &[("a.adoc", "= A\n")]);
    fs::create_dir(root.join(".git")).unwrap();
    let versions = f.versions(&root);
    versions.give_up(versions.claim().unwrap());
    assert!(root.join(".git").exists());
    assert!(matches!(is(&versions), Availability::Off { .. }));
}

#[test]
fn an_interrupted_start_can_be_done_again() {
    let Some(f) = fixture() else { return };
    let starting = "asciidoc-editor-starting";
    for step in 0..5 {
        let root = f.project(
            &format!("P{step}"),
            &[("a.adoc", "= A\n"), ("Thumbs.db", "x")],
        );
        let history = root.join(".git");
        fs::create_dir(&history).unwrap();
        if step > 0 {
            fs::write(history.join(starting), "").unwrap();
        }
        if step > 1 {
            f.git(&root, &["init", "-q", "-b", "main", "--template="]);
        }
        if step > 2 {
            lock(&root, 300, Some(301));
            fs::rename(history.join("index.lock"), history.join("config.lock")).unwrap();
        }
        if step > 3 {
            fs::remove_file(history.join("config.lock")).unwrap();
            f.git(&root, &["config", "asciidoc-editor.branch", "main"]);
            let text =
                r#"{"version":1,"document":"a.adoc","name":"P","versions":{"branch":"main"}}"#;
            write(&root, FILE_NAME, text);
        }
        let versions = f.versions(&root);
        assert!(matches!(is(&versions), Availability::Off { .. }), "{step}");
        assert_eq!(versions.line().unwrap_err(), Problem(409, NOT_ON.into()));
        let first = versions.start("Again", "a.adoc", &kim()).unwrap();
        assert_eq!((first.kind, first.files), (VersionKind::First, 2), "{step}");
        assert_eq!(is(&versions), Availability::On);
        assert_eq!(paths(&versions), NOTHING);
        assert_eq!(f.git(&root, &["config", "core.autocrlf"]), "false");
        assert!(!history.join(starting).exists());
        // Stopped between the version and the end.
        fs::write(history.join(starting), "").unwrap();
        assert_eq!(is(&versions), Availability::On);
        assert!(!history.join(starting).exists());
    }
}

#[test]
fn a_start_in_progress_is_left_alone() {
    let Some(f) = fixture() else { return };
    let root = f.project("P", &[("a.adoc", "= A\n")]);
    fs::create_dir(root.join(".git")).unwrap();
    let marker = root.join(".git/asciidoc-editor-starting");
    let held = fs::File::create(&marker).unwrap();
    held.lock().unwrap();
    let versions = f.versions(&root);
    let started = versions.start("P", "a.adoc", &kim());
    assert_eq!(started, Err(Problem(409, BUSY.into())));
    assert!(marker.exists() && !root.join(FILE_NAME).exists());
    drop(held);
    versions.start("P", "a.adoc", &kim()).unwrap();
}

#[test]
fn the_first_version_has_its_own_kind() {
    let Some(f) = fixture() else { return };
    let root = f.project("P", &[("a.adoc", "= A\n")]);
    f.git(&root, &["init", "-q", "-b", "main"]);
    let versions = f.versions(&root);
    versions.adopt("a.adoc").unwrap();
    assert_eq!(
        save(&versions, "Mine", &["a.adoc"]).unwrap().kind,
        VersionKind::First
    );
    assert_eq!(
        save(&versions, "Next", &[FILE_NAME]).unwrap().kind,
        VersionKind::Saved
    );
}

#[cfg(unix)]
#[test]
fn a_folder_can_become_a_link() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started(
        "L",
        &[
            ("a.adoc", "= A\n"),
            ("pics/one.txt", "= 1\n"),
            ("pics/two.txt", "= 2\n"),
        ],
    );
    let shared = f.project("shared", &[("one.txt", "= 1\n"), ("two.txt", "= 2\n")]);
    fs::remove_dir_all(root.join("pics")).unwrap();
    std::os::unix::fs::symlink(&shared, root.join("pics")).unwrap();
    write(&root, "a.adoc", "= A2\n");
    let all = ["a.adoc", "pics/one.txt", "pics/two.txt"];
    assert_eq!(paths(&versions), all);
    // As it is when another program has noticed.
    f.git(&root, &["rm", "-q", "--cached", "pics/two.txt"]);
    assert_eq!(paths(&versions), all);
    let new = save(&versions, "Link", &all).unwrap();
    assert_eq!(new.files, 3);
    assert_eq!(paths(&versions), NOTHING);
    assert_eq!(f.git(&root, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(everything(&shared).len(), 2);
}

#[test]
fn a_file_in_the_place_of_a_folder_takes_all_of_it() {
    let Some(f) = fixture() else { return };
    let files = [
        ("a.adoc", "= A\n"),
        ("part/one.txt", "= 1\n"),
        ("part/two.txt", "= 2\n"),
    ];
    let (root, versions) = f.started("D", &files);
    fs::remove_dir_all(root.join("part")).unwrap();
    write(&root, "part", "= Part\n");
    assert_eq!(save(&versions, "One", &["part/one.txt"]).unwrap().files, 3);
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_disk_with_coarse_times_does_not_hide_a_left_lock() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("L", &[("a.adoc", "= A\n")]);
    write(&root, "a.adoc", "= A2\n");
    // Such a disk can give the lock a time from just before the mark.
    lock(&root, 202, Some(200));
    save(&versions, "Saved", &["a.adoc"]).unwrap();
    assert!(!root.join(".git/index.lock").exists());
}

#[test]
fn a_failed_starts_folder_is_removed_later() {
    let Some(f) = fixture() else { return };
    let root = f.project("P", &[("a.adoc", "= A\n")]);
    let versions = f.versions(&root);
    let leave = |name: &str, files: &[&str]| {
        fs::create_dir(root.join(name)).unwrap();
        for file in files {
            write(&root, &format!("{name}/{file}"), "x");
        }
    };
    let starting = "asciidoc-editor-starting";
    let ours = [
        (
            ".asciidoc-editor-0123456789abcdef",
            vec![starting, "HEAD", "objects/ab/cd", "info/exclude"],
        ),
        (".asciidoc-editor-fedcba9876543210", vec![]),
    ];
    let others = [
        // Without the sign of a start, with another name, or with versions.
        (
            ".asciidoc-editor-1111111111111111",
            vec!["HEAD", "notes.txt"],
        ),
        (".asciidoc-editor-2222", vec![starting]),
        (".asciidoc-editor-333333333333333X", vec![starting]),
        (
            ".asciidoc-editor-4444444444444444",
            vec![starting, "refs/heads/main"],
        ),
        (
            ".asciidoc-editor-5555555555555555",
            vec![starting, "packed-refs"],
        ),
        (
            ".asciidoc-editor-6666666666666666",
            vec![starting, "chapter.adoc"],
        ),
        ("asciidoc-editor-0123456789abcdef", vec![starting]),
    ];
    for (name, files) in ours.iter().chain(&others) {
        leave(name, files);
    }
    fs::write(root.join(".asciidoc-editor-7777777777777777"), "x").unwrap();
    is(&versions);
    for (name, _) in &ours {
        assert!(!root.join(name).exists(), "{name}");
    }
    for (name, files) in &others {
        for file in files {
            assert!(root.join(name).join(file).exists(), "{name}/{file}");
        }
        fs::remove_dir_all(root.join(name)).unwrap();
    }
    assert!(root.join(".asciidoc-editor-7777777777777777").exists());
    for (name, files) in &ours {
        leave(name, files);
    }
    versions.start("P", "a.adoc", &kim()).unwrap();
    for (name, _) in &ours {
        assert!(!root.join(name).exists(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn what_a_failed_start_cannot_remove_is_removed_later() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let Some(f) = fixture() else { return };
    let root = f.project("P", &[("a.adoc", "= A\n")]);
    let versions = f.versions(&root);
    let claim = versions.claim().unwrap();
    f.git(&root, &["init", "-q", "-b", "main", "--template="]);
    write(&root, ".git/objects/ab/cd", "x");
    let stuck = |folder: &Path, mode| {
        fs::set_permissions(folder.join("objects/ab"), fs::Permissions::from_mode(mode)).unwrap();
    };
    stuck(&root.join(".git"), 0o500);
    versions.give_up(claim);
    let left = || {
        let entries = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().path());
        entries.filter(|path| path.is_dir()).collect::<Vec<_>>()
    };
    let aside = left();
    if aside.is_empty() {
        eprintln!("Skipped: needs a user who can't write to a read-only folder");
        return;
    }
    assert_eq!(aside.len(), 1);
    assert!(!root.join(".git").exists());
    assert!(matches!(is(&versions), Availability::Off { .. }));
    assert_eq!(left(), aside);
    stuck(&aside[0], 0o700);
    assert!(matches!(is(&versions), Availability::Off { .. }));
    assert_eq!(left(), [] as [PathBuf; 0]);

    // A link with such a name isn't the editor's.
    let other = f.project("Other", &[("asciidoc-editor-starting", "")]);
    let link = root.join(".asciidoc-editor-0123456789abcdef");
    symlink(&other, &link).unwrap();
    is(&versions);
    assert!(fs::symlink_metadata(link).is_ok() && everything(&other).len() == 1);
}

/// Does `then` as soon as the settings file of `root` names the versions.
fn once_written(root: &Path, then: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
    let file = root.join(FILE_NAME);
    std::thread::spawn(move || {
        for _ in 0..100_000 {
            if fs::read_to_string(&file).is_ok_and(|text| text.contains("\"branch\"")) {
                return then();
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        panic!("the settings were never written");
    })
}

#[test]
fn an_edit_of_the_settings_survives_a_failure() {
    let Some(f) = fixture() else { return };
    let settings = r#"{"version":1,"document":"a.adoc"}"#;
    let edited = r#"{"version":1,"document":"a.adoc","name":"Edited meanwhile"}"#;
    for before in [None, Some(settings)] {
        let name = format!("S{}", before.is_some());
        let files = [
            ("a.adoc", "= A\n"),
            (".gitattributes", "*.adoc filter=vault\n"),
        ];
        let root = f.project(&name, &files);
        if let Some(text) = before {
            write(&root, FILE_NAME, text);
        }
        let file = root.join(FILE_NAME);
        let other = once_written(&root, move || fs::write(file, edited).unwrap());
        assert!(f.versions(&root).start("S", "a.adoc", &kim()).is_err());
        other.join().unwrap();
        assert_eq!(fs::read_to_string(root.join(FILE_NAME)).unwrap(), edited);
        assert!(!root.join(".git").exists());
    }
    let (root, versions) = f.found("Found", &[("a.adoc", "= A\n")]);
    let (file, lock) = (root.join(FILE_NAME), root.join(".git/config.lock"));
    let other = once_written(&root, move || {
        fs::write(lock, "").unwrap();
        fs::write(file, edited).unwrap();
    });
    assert!(versions.adopt("a.adoc").is_err());
    other.join().unwrap();
    assert_eq!(fs::read_to_string(root.join(FILE_NAME)).unwrap(), edited);
}

#[test]
fn two_projects_can_each_have_a_step_to_finish() {
    let Some(f) = fixture() else { return };
    let (top, _) = f.found("Top", &[("one/a.txt", "= A\n"), ("two/a.txt", "= A\n")]);
    let (one, two) = (f.versions(&top.join("one")), f.versions(&top.join("two")));
    one.adopt("a.txt").unwrap();
    // Saves while another program locks the list of files.
    let locked = |versions: &Versions, name: &str| {
        write(&top, name, "= A2\n");
        write(&top, &name.replace("a.txt", "new.txt"), "= N\n");
        let history = top.join(".git");
        let count = |history: &Path| {
            let entries = fs::read_dir(history).unwrap().flatten();
            let names = entries.map(|e| e.file_name().to_string_lossy().into_owned());
            names.filter(|name| name.starts_with(PENDING)).count()
        };
        let before = count(&history);
        let other = std::thread::spawn(move || {
            while count(&history) == before {
                std::thread::sleep(Duration::from_micros(100));
            }
            fs::write(history.join("index.lock"), "").unwrap();
        });
        save(versions, "Saved", &["a.txt", "new.txt"]).unwrap();
        other.join().unwrap();
        fs::remove_file(top.join(".git/index.lock")).unwrap();
    };
    locked(&one, "one/a.txt");
    locked(&two, "two/a.txt");
    let staged = ["diff", "--cached", "--name-only"];
    let all = "one/a.txt\none/new.txt\ntwo/a.txt\ntwo/new.txt";
    assert_eq!(f.git(&top, &staged), all);
    assert_eq!(paths(&two), NOTHING);
    assert_eq!(f.git(&top, &staged), "one/a.txt\none/new.txt");
    assert_eq!(paths(&one), [FILE_NAME]);
    assert_eq!(f.git(&top, &staged), "");
}

#[test]
fn a_filter_with_an_odd_name_is_refused() {
    let Some(f) = fixture() else { return };
    let attributes = "a.adoc filter=set\nb.txt filter=unset\nc.ad filter=unspecified\n";
    let (root, versions) = f.started("O", &[("x.adoc", "= X\n")]);
    write(&root, ".gitattributes", attributes);
    for name in ["a.adoc", "b.txt", "c.ad", "d.txt"] {
        write(&root, name, "= T\n");
    }
    for (file, filter) in [
        ("a.adoc", "set"),
        ("b.txt", "unset"),
        ("c.ad", "unspecified"),
    ] {
        f.git(&root, &["config", &format!("filter.{filter}.clean"), "cat"]);
        assert_eq!(
            save(&versions, "x", &[file]),
            Err(Problem(
                409,
                format!("{NEEDS_PROGRAM}{SAVE_REST}").replace("{}", file)
            ))
        );
        f.git(
            &root,
            &["config", "--unset", &format!("filter.{filter}.clean")],
        );
    }
    save(&versions, "x", &["d.txt", "b.txt"]).unwrap();
}

#[test]
fn files_in_the_way_of_going_back_are_named() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("B", &[("a.adoc", "= A\n"), ("log/x.txt", "= Log\n")]);
    f.git(&root, &["switch", "-q", "-c", "side"]);
    f.git(&root, &["rm", "-q", "-r", "log"]);
    write(&root, ".gitignore", "log\n");
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    for name in ["log/x.txt", "log"] {
        write(&root, name, "= Mine\n");
        let message = IN_THE_WAY.replace("{}", name);
        assert_eq!(versions.go_back(), Err(Problem(409, message)));
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "= Mine\n");
        let _ = fs::remove_dir_all(root.join("log"));
    }
}

#[test]
fn a_long_old_text_is_not_read() {
    let Some(f) = fixture() else { return };
    let long = format!("= Long\n\n== Part\n\n{}", "Text.\n".repeat(900_000));
    let (root, versions) = f.started("T", &[("a.adoc", &long), ("b.adoc", &long)]);
    write(&root, "a.adoc", "= Short\n\n== Part\n\nOther.\n");
    fs::remove_file(root.join("b.adoc")).unwrap();
    let changes = changes(&versions);
    assert_eq!(changes[0].title.as_deref(), Some("Short"));
    assert_eq!(changes[0].sections, NOTHING);
    assert_eq!(
        (changes[1].what.clone(), changes[1].title.clone()),
        (What::Removed, None)
    );
}

#[test]
fn what_is_recorded_reaches_the_disk() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("D", &[("a.adoc", "= A\n")]);
    f.git(&root, &["config", "core.fsync", "none"]);
    f.git(&root, &["config", "core.fsyncMethod", "writeout-only"]);
    let repo = versions.git.as_ref().unwrap().at(&root).unwrap();
    for (key, value) in [
        ("core.fsync", "committed,index"),
        ("core.fsyncMethod", "batch"),
    ] {
        let out = repo.run(&["config", "--get", key], b"").unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), value);
    }
}

#[test]
fn what_a_failed_start_left_is_not_a_change() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.found("P", &[("a.adoc", "= A\n")]);
    write(&root, ".asciidoc-editor-0123/objects/x", "x");
    assert_eq!(paths(&versions), NOTHING);
}

#[test]
fn a_look_alone_changes_nothing() {
    let Some(f) = fixture() else { return };
    let (root, _) = f.started("Reader", &[("a.adoc", "= A\n"), ("b.txt", "= B\n")]);
    // What an interrupted save, start and removal leave behind.
    write(&root, "a.adoc", "= A2\n");
    fs::remove_file(root.join("b.txt")).unwrap();
    write(&root, "c.ad", "= C\n");
    let list = root.join(".git/index");
    let before = fs::read(&list).unwrap();
    save(&f.versions(&root), "Two", &["a.adoc", "b.txt", "c.ad"]).unwrap();
    fs::write(&list, before).unwrap();
    let id = f.git(&root, &["rev-parse", "main"]);
    let step = format!("{id}\0\0-b.txt\0+a.adoc\0+c.ad\0");
    fs::write(root.join(".git").join(PENDING), step).unwrap();
    fs::write(root.join(".git").join(MARKER), "0 1000\n").unwrap();
    fs::write(root.join(".git").join(start::STARTING), "").unwrap();
    let aside = root.join(".asciidoc-editor-0123456789abcdef");
    fs::create_dir(&aside).unwrap();

    let all = everything(&root);
    let reader = f.versions(&root);
    let (status, left) = reader.status().unwrap();
    assert_eq!(status.availability, Availability::On);
    assert!(status.changes.is_empty() && left);
    let line = reader.reading_line().unwrap();
    assert_eq!(reader.list(&line, None, None).unwrap().versions.len(), 2);
    assert!(reader.read(&id, "c.ad").unwrap().is_some());
    assert!(everything(&root) == all, "a look changed the folder");

    reader.repair();
    let (repaired, left) = reader.status().unwrap();
    assert!(repaired == status && !left);
    assert!(!aside.exists());
    for name in [PENDING, MARKER, start::STARTING] {
        assert!(!root.join(".git").join(name).exists(), "{name}");
    }
    assert_eq!(f.git(&root, &["status", "--porcelain"]), "");
}

#[cfg(unix)]
#[test]
fn a_link_in_the_way_of_going_back_is_named() {
    let Some(f) = fixture() else { return };
    let (root, versions) = f.started("Link", &[("a.adoc", "= A\n"), ("art/b.txt", "b\n")]);
    f.git(&root, &["switch", "-q", "-c", "side"]);
    f.git(&root, &["rm", "-qr", "art"]);
    write(&root, ".gitignore", "art\n");
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    let outside = f.dir.path().join("outside");
    write(&outside, ".gitattributes", "* text\n");
    std::os::unix::fs::symlink(&outside, root.join("art")).unwrap();
    let in_the_way = Problem(409, IN_THE_WAY.replace("{}", "art"));
    assert_eq!(versions.go_back(), Err(in_the_way));
}

/// What a question finds out isn't an error, although Git calls it one.
#[test]
fn an_expected_answer_prints_nothing() {
    if fixture().is_none() {
        return;
    }
    assert_eq!(
        log_of("starting_records_everything_as_the_first_version"),
        ""
    );
    // The search for the damaged file among others isn't logged, only the find.
    let log = log_of("history::a_damaged_picture_leaves_the_others_as_they_are");
    assert_eq!(log.matches("cat-file ended with 128").count(), 1, "{log}");
}

/// What one of these tests writes to the log.
fn log_of(test: &str) -> String {
    let out = Command::new(env::current_exe().unwrap())
        .args(["--exact", &format!("versions::tests::{test}")])
        .args(["--nocapture", "--include-ignored"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    String::from_utf8(out.stderr).unwrap()
}

#[cfg(unix)]
#[test]
fn a_failure_leaves_its_reason_in_the_log() {
    if fixture().is_none() {
        return;
    }
    let log = log_of("some_failures");
    let mut parts = log.split("== ");
    assert_eq!(parts.next(), Some(""));
    for (part, reasons) in parts.zip([
        &["a library is missing", "ended with 3"][..],
        &["ended with 4"],
        &["git version unknown"],
        &["merge-base ended with 128", "unable to unpack"],
        &["unable to unpack"],
        &["unable to unpack"],
        &["rev-parse ended with 128"],
        // Not every answer like these is a failure.
        &[],
    ]) {
        let (_, logged) = part.split_once('\n').unwrap();
        assert_eq!(logged.is_empty(), reasons.is_empty(), "{part}");
        for reason in reasons {
            assert!(logged.contains(reason), "{part}");
        }
    }
    assert_eq!(log.matches("== ").count(), 8);
}

#[cfg(unix)]
#[test]
#[ignore = "a part of a_failure_leaves_its_reason_in_the_log"]
fn some_failures() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = fixture() else { return };
    let program = f.dir.path().join("own-git");
    for script in [
        "echo 'a library is missing' >&2; exit 3",
        "exit 4",
        "echo 'git version unknown'",
    ] {
        write(f.dir.path(), "own-git", &format!("#!/bin/sh\n{script}\n"));
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("== {script}");
        let found = Git::find_in(Some(&program), None, f.vars());
        assert_eq!(found.unwrap_err(), git::NO_GIT);
    }
    let (root, versions) = f.started("Damaged", &[("a.adoc", "= A\n"), ("b.txt", "b\n")]);
    let blob = f.git(&root, &["rev-parse", "main:b.txt"]);
    let file = root.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
    fs::remove_file(&file).unwrap();
    fs::write(&file, "junk").unwrap();
    let line = versions.line().unwrap();
    let project = versions.here().unwrap();
    eprintln!("== check_version");
    let missing = Err(Problem(404, NO_VERSION.into()));
    assert_eq!(project.check_version(&blob, &line), missing);
    eprintln!("== sizes");
    assert!(project.sizes(&[&blob]).unwrap().is_empty());
    eprintln!("== texts");
    assert!(project.texts(&[&blob]).unwrap().is_empty());
    eprintln!("== version_at");
    assert_eq!(project.version_at(&blob).unwrap(), None);

    f.git(&root, &["switch", "-q", "--orphan", "other"]);
    f.git(&root, &["commit", "-q", "--allow-empty", "-m", "other"]);
    let other = f.git(&root, &["rev-parse", "other"]);
    eprintln!("== expected answers");
    assert_eq!(project.check_version(&other, &line), missing);
    assert_eq!(project.version_at("refs/heads/none").unwrap(), None);
    let page = versions.list(&Line::of("none"), None, None).unwrap();
    assert_eq!(page.versions.len(), 0);
}
