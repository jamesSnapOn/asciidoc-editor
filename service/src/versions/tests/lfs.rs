//! Pictures that the real Git LFS keeps outside the history. Most computers
//! don't have it. The desktop packages do.
use super::{
    history::{list, pointer, read, stored, strings},
    *,
};
use crate::hash;

const PICTURES: &str = "*.png filter=lfs diff=lfs merge=lfs -text\n";
const PICTURE: &str = "art/new pump Å.png";

/// Like `fixture`, or `None` with a note when Git LFS isn't installed.
fn with_lfs() -> Option<Fixture> {
    let f = fixture()?;
    let git = Git::find_in(None, None, f.vars()).unwrap();
    // Other tests plant a stand-in, so ask the program itself.
    if git.has_lfs() && f.tried(f.dir.path(), &["lfs", "version"]).0 {
        return Some(f);
    }
    eprintln!("Skipped: needs git-lfs");
    None
}

/// What the history itself has for `path` in the last version.
fn recorded(f: &Fixture, root: &Path, path: &str) -> String {
    f.git(root, &["cat-file", "blob", &format!("main:{path}")]) + "\n"
}

/// The pictures that Git LFS keeps for this project.
fn kept(root: &Path) -> usize {
    let all = everything(&root.join(".git/lfs/objects"));
    all.iter().filter(|(_, content)| content.is_some()).count()
}

/// Turns versions on in a project that keeps its PNG files with Git LFS.
fn pictures(f: &Fixture, name: &str) -> (PathBuf, Versions) {
    f.started(
        name,
        &[
            ("guides/a.asc", "= A\n"),
            (".gitattributes", PICTURES),
            (PICTURE, "\0one\r\n"),
        ],
    )
}

#[test]
fn pictures_are_kept_outside_the_history_and_come_back() {
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Bilder på pumpar");
    let config = fs::read_to_string(root.join(".git/config")).unwrap();
    assert_eq!(recorded(&f, &root, PICTURE), pointer("\0one\r\n"));
    assert_eq!(fs::read(stored(&root, "\0one\r\n")).unwrap(), b"\0one\r\n");
    assert_eq!(paths(&versions), NOTHING);

    write(&root, PICTURE, "\0two\n");
    assert_eq!(paths(&versions), [PICTURE]);
    save(&versions, "Second", &[PICTURE]).unwrap();
    assert_eq!(recorded(&f, &root, PICTURE), pointer("\0two\n"));
    assert_eq!(kept(&root), 2);
    // Nothing shows as changed, for this service and for other programs, also
    // when the picture has another time.
    let file = fs::File::options().write(true).open(root.join(PICTURE));
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    file.unwrap().set_modified(time).unwrap();
    assert_eq!(paths(&versions), NOTHING);
    f.git(&root, &["lfs", "install", "--local", "--skip-repo"]);
    assert_eq!(f.git(&root, &["status", "--porcelain"]), "");
    f.git(&root, &["lfs", "uninstall", "--local", "--skip-repo"]);

    let first = list(&versions, None).pop().unwrap().id;
    assert_eq!(read(&versions, &first, PICTURE).unwrap(), "\0one\r\n");
    let ask = |id| versions.pictures(id, &strings(&[PICTURE])).unwrap()[PICTURE].clone();
    assert_eq!(ask(Some(&*first)), Some(hash("\0one\r\n")));
    assert_eq!(ask(None), Some(hash("\0two\n")));

    // An unsaved picture is recorded before the old one comes back.
    write(&root, PICTURE, "\0three");
    let line = versions.line().unwrap();
    let restore = || versions.restore(&line, &kim(), &first, &strings(&[PICTURE]));
    restore().unwrap();
    assert_eq!(fs::read(root.join(PICTURE)).unwrap(), b"\0one\r\n");
    assert_eq!(kept(&root), 3);
    assert_eq!(paths(&versions), NOTHING);
    let before = list(&versions, None).remove(1).id;
    assert_eq!(read(&versions, &before, PICTURE).unwrap(), "\0three");
    assert_eq!(recorded(&f, &root, PICTURE), pointer("\0one\r\n"));
    assert_eq!(restore().unwrap_err(), Problem::new(ALREADY));
    // Git LFS left the project's settings alone.
    let now = fs::read_to_string(root.join(".git/config")).unwrap();
    assert_eq!(now, config);
}

/// Settings of Git LFS can name programs in the history's settings and in a
/// file of the project. Git LFS itself ignores them in the second.
#[cfg(unix)]
#[test]
fn a_program_for_large_files_never_runs() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Extra");
    let ran = f.dir.path().join("ran");
    let script = format!("#!/bin/sh\necho x >> '{}'\nexec cat\n", ran.display());
    write(f.dir.path(), "own-program", &script);
    let extra = f.dir.path().join("own-program");
    fs::set_permissions(&extra, fs::Permissions::from_mode(0o755)).unwrap();
    let extra = extra.to_str().unwrap();
    let agent = format!("[lfs \"customtransfer.x\"]\n\tpath = {extra}\n");
    let text = format!(
        "{agent}[lfs]\n\tstandalonetransferagent = x\n[lfs \"extension.x\"]\n\tclean = {extra}\n\tsmudge = {extra}\n"
    );
    write(&root, ".lfsconfig", &text);
    write(&root, PICTURE, "\0two");
    save(&versions, "Second", &[PICTURE, ".lfsconfig"]).unwrap();
    assert_eq!(recorded(&f, &root, PICTURE), pointer("\0two"));
    assert!(!ran.exists());

    write(&root, PICTURE, "\0three");
    // It does run where the history's settings name it.
    for (key, value) in [
        ("lfs.extension.x.clean", extra),
        ("filter.lfs.clean", "git-lfs clean -- %f"),
    ] {
        f.git(&root, &["config", key, value]);
    }
    f.git(&root, &["add", PICTURE]);
    assert!(ran.exists());
    fs::remove_file(&ran).unwrap();
    let line = Line::of("main");
    let files = strings(&[PICTURE]);
    let error = versions.save(&line, &kim(), "Third", &files, VersionKind::Saved);
    assert_eq!(error.unwrap_err().1, git::EXTRA_PROGRAM);
    assert!(versions.status().is_err());
    assert!(!ran.exists());
}

/// Git would stop halfway, with some files from each side in the folder. And
/// Git LFS would look for the picture at an address that the project names.
#[test]
fn going_back_needs_every_picture_on_this_computer() {
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Missing");
    f.git(&root, &["switch", "-q", "-c", "side"]);
    f.git(&root, &["rm", "-qf", "--", PICTURE]);
    write(&root, "about.txt", "= Side\n");
    write(&root, "guides/a.asc", "= Side\n");
    f.git(&root, &["add", "about.txt", "guides"]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    let kept = stored(&root, "\0one\r\n");
    let aside = f.dir.path().join("aside");
    fs::rename(&kept, &aside).unwrap();
    let missing = Problem(409, NOT_HERE.replace("{}", PICTURE));
    assert_eq!(versions.go_back(), Err(missing));
    assert_eq!(f.git(&root, &["status", "--porcelain"]), "");
    assert_eq!(fs::read(root.join("guides/a.asc")).unwrap(), b"= Side\n");

    fs::rename(&aside, &kept).unwrap();
    versions.go_back().unwrap();
    assert_eq!(fs::read(root.join(PICTURE)).unwrap(), b"\0one\r\n");
    assert_eq!(paths(&versions), NOTHING);
}

/// The setting is the person's own, so Git LFS uses that folder too.
#[test]
fn pictures_in_another_store_are_found() {
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Elsewhere");
    let store = f.dir.path().join("Stora filer");
    f.git(&root, &["config", "lfs.storage", store.to_str().unwrap()]);
    write(&root, PICTURE, "\0two\n");
    save(&versions, "Second", &[PICTURE]).unwrap();
    assert_eq!(kept(&root), 1);
    assert!(
        everything(&store)
            .iter()
            .any(|(_, content)| content.is_some())
    );
    let id = list(&versions, None)[0].id.clone();
    assert_eq!(read(&versions, &id, PICTURE).unwrap(), "\0two\n");

    f.git(&root, &["switch", "-q", "-c", "side"]);
    f.git(&root, &["rm", "-qf", "--", PICTURE]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    versions.go_back().unwrap();
    assert_eq!(fs::read(root.join(PICTURE)).unwrap(), b"\0two\n");

    // Git LFS doesn't look in the usual folder now. Reading does, but going
    // back would stop halfway.
    f.git(&root, &["switch", "-q", "-f", "side"]);
    f.git(&root, &["branch", "-q", "-f", "main", "main~1"]);
    let first = f.git(&root, &["rev-parse", "main"]);
    assert_eq!(read(&versions, &first, PICTURE).unwrap(), "\0one\r\n");
    let missing = Problem(409, NOT_HERE.replace("{}", PICTURE));
    assert_eq!(versions.go_back(), Err(missing));
}

/// Leaves the project's own line for one without the picture.
fn leave(f: &Fixture, root: &Path) {
    f.git(root, &["switch", "-q", "-f", "-c", "side"]);
    f.git(root, &["rm", "-qf", "--", PICTURE]);
    write(root, "guides/a.asc", "= Side\n");
    f.git(root, &["add", "guides"]);
    f.git(root, &["commit", "-q", "-m", "side"]);
}

/// Records `text` for `path` as it is, without Git LFS.
fn plant(f: &Fixture, root: &Path, path: &str, text: &str) {
    let file = f.dir.path().join("planted");
    fs::write(&file, text).unwrap();
    let id = f.git(root, &["hash-object", "-w", file.to_str().unwrap()]);
    let entry = format!("100644,{id},{path}");
    f.git(root, &["update-index", "--add", "--cacheinfo", &entry]);
}

/// Going back is refused, and nothing has changed.
fn stays(f: &Fixture, root: &Path, versions: &Versions, path: &str, case: &str) {
    let missing = Problem(409, NOT_HERE.replace("{}", path));
    assert_eq!(versions.go_back(), Err(missing), "{case}");
    assert_eq!(f.git(root, &["status", "--porcelain"]), "", "{case}");
    let text = fs::read(root.join("guides/a.asc")).unwrap();
    assert_eq!(text, b"= Side\n", "{case}");
}

/// Git LFS leaves the small file in such a picture's place, and goes on.
#[test]
fn going_back_does_not_need_what_the_settings_leave_out() {
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Left out");
    leave(&f, &root);
    fs::remove_file(stored(&root, "\0one\r\n")).unwrap();
    for (key, value, left_out) in [
        ("lfs.fetchexclude", "other, art/*.jpg", false),
        ("lfs.fetchexclude", "ar", false),
        ("lfs.fetchexclude", "", false),
        // Git LFS and Git can read these in different ways.
        ("lfs.fetchexclude", "*,!art", false),
        ("lfs.fetchinclude", r"other\art", false),
        ("lfs.fetchinclude", "art/", false),
        ("lfs.fetchinclude", "art/new pump Å.png/", false),
        ("lfs.fetchinclude", " , ", false),
        ("lfs.fetchinclude", "other", true),
        ("lfs.fetchexclude", "other, art ", true),
        ("lfs.fetchexclude", "*", true),
    ] {
        let case = format!("{key} {value}");
        f.git(&root, &["config", key, value]);
        if left_out {
            versions.go_back().expect(&case);
            let now = fs::read_to_string(root.join(PICTURE)).unwrap();
            assert_eq!(now, pointer("\0one\r\n"), "{case}");
            assert_eq!(paths(&versions), NOTHING, "{case}");
            f.git(&root, &["switch", "-q", "-f", "side"]);
        } else {
            stays(&f, &root, &versions, PICTURE, &case);
        }
        f.git(&root, &["config", "--unset", key]);
    }
}

/// The rules of the version that comes back decide, not those in the folder.
#[test]
fn going_back_checks_only_the_files_that_git_lfs_keeps() {
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Just text");
    let text = pointer("not kept");
    write(&root, "notes/about pointers.txt", &text);
    save(&versions, "Text", &["notes/about pointers.txt"]).unwrap();
    // A picture that was recorded without Git LFS comes as it is.
    let whole = "x".repeat(5000);
    plant(&f, &root, "whole.png", &whole);
    f.git(&root, &["commit", "-q", "-m", "whole"]);
    leave(&f, &root);
    f.git(&root, &["rm", "-qrf", "notes", "whole.png"]);
    write(&root, ".gitattributes", "*.txt filter=lfs -text\n");
    f.git(&root, &["add", ".gitattributes"]);
    f.git(&root, &["commit", "-q", "-m", "rules"]);
    let kept = stored(&root, "\0one\r\n");
    let aside = f.dir.path().join("aside");
    fs::rename(&kept, &aside).unwrap();
    stays(&f, &root, &versions, PICTURE, "other rules");
    // The right size isn't enough.
    fs::write(&kept, "\0two\r\n").unwrap();
    stays(&f, &root, &versions, PICTURE, "damaged");
    fs::remove_file(&kept).unwrap();
    fs::rename(&aside, &kept).unwrap();
    versions.go_back().unwrap();
    let now = fs::read_to_string(root.join("notes/about pointers.txt")).unwrap();
    assert_eq!(now, text);
    assert_eq!(fs::read_to_string(root.join("whole.png")).unwrap(), whole);
    assert_eq!(fs::read(root.join(PICTURE)).unwrap(), b"\0one\r\n");
}

/// Git LFS isn't strict about spaces and line endings in its small files.
#[test]
fn an_odd_pointer_does_not_stop_going_back_halfway() {
    let Some(f) = with_lfs() else { return };
    let (root, versions) = pictures(&f, "Odd");
    let good = pointer("odd one");
    let odd = [
        ("blank line", format!("{good}\n")),
        ("blank lines", good.replace("\n", "\n\n")),
        ("first line", format!("\n{good}")),
        ("line endings", good.replace('\n', "\r\n")),
        ("spaces", format!("{} \n", good.trim_end())),
        ("padding", format!("{good}{}", " ".repeat(2000))),
        ("lines", format!("{good}{}", "\n".repeat(70_000))),
        ("sign", good.replace("size ", "size +")),
    ];
    let kept = stored(&root, "odd one");
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    for (case, text) in &odd {
        plant(&f, &root, "odd.png", text);
        f.git(&root, &["commit", "-q", "-m", case]);
        leave(&f, &root);
        f.git(&root, &["rm", "-qf", "--ignore-unmatch", "odd.png"]);
        f.git(&root, &["commit", "-q", "--allow-empty", "-m", "odd"]);
        stays(&f, &root, &versions, "odd.png", case);
        fs::write(&kept, "odd one").unwrap();
        versions.go_back().expect(case);
        assert_eq!(fs::read(root.join("odd.png")).unwrap(), b"odd one");
        fs::remove_file(&kept).unwrap();
        f.git(&root, &["switch", "-q", "-f", "side"]);
        f.git(&root, &["switch", "-q", "-f", "main"]);
        f.git(&root, &["branch", "-q", "-D", "side"]);
    }
    // Nobody can tell what this one stands for.
    plant(&f, &root, "odd.png", &good.replace("sha256:", "sha256: "));
    f.git(&root, &["commit", "-q", "-m", "unclear"]);
    leave(&f, &root);
    f.git(&root, &["rm", "-qf", "--ignore-unmatch", "odd.png"]);
    f.git(&root, &["commit", "-q", "--allow-empty", "-m", "odd"]);
    stays(&f, &root, &versions, "odd.png", "unclear");
}

/// Git takes the rules from the folder where the version has none.
#[test]
fn going_back_knows_the_rules_that_stay_in_the_folder() {
    let Some(f) = with_lfs() else { return };
    for (name, folder, tracked) in [
        ("Top", "", false),
        ("Art", "art/", false),
        ("Gone", "", true),
    ] {
        let (root, versions) = f.started(name, &[("guides/a.asc", "= A\n")]);
        plant(&f, &root, "art/p.png", &pointer("picture"));
        f.git(&root, &["commit", "-q", "-m", "picture"]);
        f.git(&root, &["switch", "-q", "-f", "-c", "side"]);
        f.git(&root, &["rm", "-qf", "art/p.png"]);
        write(&root, "guides/a.asc", "= Side\n");
        let rules = format!("{folder}.gitattributes");
        write(&root, &rules, "*.png filter=lfs -text\n");
        if !tracked {
            // They can also be for the file that they are in.
            let text = "*.png filter=lfs -text\n.gitattributes filter=lfs\n";
            write(&root, &rules, text);
            write(&root, ".gitignore", ".gitattributes\n");
        }
        f.git(&root, &["add", "."]);
        f.git(&root, &["commit", "-q", "-m", "side"]);
        if tracked {
            // These rules go when the other version comes.
            versions.go_back().unwrap();
        } else {
            stays(&f, &root, &versions, "art/p.png", name);
            let kept = stored(&root, "picture");
            fs::create_dir_all(kept.parent().unwrap()).unwrap();
            fs::write(kept, "picture").unwrap();
            versions.go_back().unwrap();
            assert_eq!(fs::read(root.join("art/p.png")).unwrap(), b"picture");
        }
    }
    // The version's own rules count, so only this file is in the way.
    let rules = ".gitattributes";
    let (root, versions) = f.started("Own", &[("guides/a.asc", "= A\n"), (rules, "*.c text\n")]);
    plant(&f, &root, "art/p.png", &pointer("picture"));
    f.git(&root, &["commit", "-q", "-m", "picture"]);
    f.git(&root, &["switch", "-q", "-f", "-c", "side"]);
    f.git(&root, &["rm", "-qf", "art/p.png", rules]);
    write(&root, ".gitignore", ".gitattributes\n");
    f.git(&root, &["add", "."]);
    f.git(&root, &["commit", "-q", "-m", "side"]);
    write(&root, rules, "*.png filter=lfs -text\n");
    let in_the_way = Problem(409, IN_THE_WAY.replace("{}", rules));
    assert_eq!(versions.go_back(), Err(in_the_way));
}
