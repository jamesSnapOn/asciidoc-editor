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
    let manual = Path::new("Documents/Guide.asc");
    let inputs = [
        "Documents/Guide.asc",
        "topics/shared.adoc",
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
                json!({"root":"Project files","document":"Documents/Guide.asc","themes":["_themes"]})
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
