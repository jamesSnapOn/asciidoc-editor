use super::*;
use std::fs;
use zip::ZipArchive;

fn fake_editor() -> Editor {
    Editor {
        index: "data-asciidoc-desktop".into(),
        js: ("editor.js".into(), b"init()".to_vec()),
        wasm: ("editor.wasm".into(), b"composeOnOpen".to_vec()),
    }
}

fn fake_runtime(root: &Path) -> Result<Files> {
    for name in [
        "ruby/bin/ruby.exe",
        "ruby/LICENSE.txt",
        "gems/bin/asciidoctor-pdf",
        "git/cmd/git.exe",
        "git/ucrt64/bin/git.exe",
        "git/ucrt64/libexec/git-core/git-lfs.exe",
        "git/usr/bin/sh.exe",
        "git/licenses/GIT-NOTICE.txt",
        "tools/scratch.txt",
        "web/private.adoc",
        "python/python.exe",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b"runtime")?;
    }
    Ok(Files::from([(
        "AsciiDoc Editor.exe".to_owned(),
        root.join("ruby/bin/ruby.exe"),
    )]))
}

#[test]
fn archive_uses_only_selected_inputs_with_and_without_project() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let runtime = dir.path().join("runtime");
    let native = fake_runtime(&runtime)?;
    let root = dir.path().join("Project files");
    let path = dir.path().join("review.zip");
    let manual = Path::new("book/main.adoc");
    // `_themes` exercises the optional theme-folder convention. Other tests
    // use projects without it.
    let inputs = [
        "book/main.adoc",
        "parts/shared.asc",
        "photos/å.PNG",
        "_themes/book.yml",
    ];
    for name in inputs.into_iter().chain([
        ".git/secret.txt",
        "art.ai",
        "link.lnk",
        ".temp.adoc",
        "guide.bak",
    ]) {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(&file, b"content")?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(runtime.join("web/private.adoc"), root.join("bad.adoc"))?;
        std::os::unix::fs::symlink(runtime.join("web"), root.join("external"))?;
    }
    assert!(snapshot(&root, Path::new("../private.adoc"), vec![]).is_err());
    assert!(snapshot(&root, manual, vec!["../other".into()]).is_err());
    assert!(snapshot(&root, manual, vec!["missing".into()]).is_err());
    assert!(snapshot(&root, &root.join(manual), vec![]).is_err());
    let project = snapshot(&root, manual, vec![])?;
    for item in [Some(project), None] {
        let included = item.is_some();
        package(&path, &fake_editor(), &native, &runtime, item)?;
        let mut zip = ZipArchive::new(File::open(&path)?)?;
        let packed = zip
            .file_names()
            .filter_map(|s| s.strip_prefix("Project files/"))
            .collect::<HashSet<_>>();
        let expected = if included {
            HashSet::from(inputs)
        } else {
            HashSet::new()
        };
        assert_eq!(packed, expected);
        assert!(zip.by_name("AsciiDoc Editor.exe").is_ok());
        assert!(zip.by_name("runtime/web/private.adoc").is_err());
        assert!(
            !zip.file_names()
                .any(|f| f.starts_with("runtime/tools/") || f.starts_with("runtime/python/"))
        );
        if included {
            let config: serde_json::Value =
                serde_json::from_reader(zip.by_name("runtime/project.json")?)?;
            assert_eq!(
                config,
                json!({"root":"Project files","document":"book/main.adoc","themes":["_themes"]})
            );
            assert_eq!(
                io::read_to_string(zip.by_name("Project files/photos/å.PNG")?)?,
                "content"
            );
        } else {
            assert!(zip.by_name("runtime/project.json").is_err());
        }
    }
    Ok(())
}

#[test]
fn missing_input_keeps_the_last_successful_archive() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("review.zip");
    let mut files = fake_runtime(dir.path())?;
    files.insert("WebView2Loader.dll".into(), dir.path().join("missing.dll"));
    fs::write(&path, b"last good build")?;
    assert!(package(&path, &fake_editor(), &files, dir.path(), None).is_err());
    assert_eq!(fs::read(path)?, b"last good build");
    Ok(())
}

#[test]
fn a_package_needs_git_and_its_notice() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let runtime = dir.path().join("runtime");
    let native = fake_runtime(&runtime)?;
    let path = dir.path().join("review.zip");
    package(&path, &fake_editor(), &native, &runtime, None)?;
    let zip = ZipArchive::new(File::open(&path)?)?;
    for name in crate::git::needed(Platform::Windows) {
        assert!(zip.file_names().any(|f| f == format!("runtime/{name}")));
        let aside = dir.path().join("aside");
        fs::rename(runtime.join(name), &aside)?;
        let refused = package(&path, &fake_editor(), &native, &runtime, None);
        let error = refused.expect_err(name).to_string();
        assert!(error.contains(name), "{error}");
        fs::rename(&aside, runtime.join(name))?;
    }
    // A ZIP can't keep a link that Windows follows.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("git.exe", runtime.join("git/cmd/link.exe"))?;
        assert!(package(&path, &fake_editor(), &native, &runtime, None).is_err());
    }
    Ok(())
}

#[test]
fn theme_folders_are_optional_and_can_have_any_name() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("notes");
    for name in ["index.adoc", "styles/print.yml"] {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(&file, b"content")?;
    }
    let manifest = |project: Project| -> Result<serde_json::Value> {
        Ok(serde_json::from_slice(&project.manifest)?)
    };
    let manual = Path::new("index.adoc");
    // Without `_themes` or `themes`, the project still packages, with no themes.
    assert_eq!(
        manifest(snapshot(&root, manual, vec![])?)?,
        json!({"root":"notes","document":"index.adoc","themes":[]})
    );
    assert_eq!(
        manifest(snapshot(&root, manual, vec!["styles".into()])?)?,
        json!({"root":"notes","document":"index.adoc","themes":["styles"]})
    );
    Ok(())
}
