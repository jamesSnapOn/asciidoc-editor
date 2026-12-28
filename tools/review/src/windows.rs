use crate::{
    build_command, git,
    publisher::Platform,
    run,
    web::{Editor, NOTICES},
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::File,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};
use walkdir::{DirEntry, WalkDir};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

type Files = BTreeMap<String, PathBuf>;
pub struct Project {
    manifest: Vec<u8>,
    files: Files,
}

pub fn build(jobs: usize) -> Result<Files> {
    let target = Path::new("src-tauri/target");
    let triple = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else {
        "x86_64-pc-windows-gnullvm"
    };
    let mut cmd = build_command("cargo", jobs);
    cmd.args([
        "build",
        "--locked",
        "--release",
        "--manifest-path",
        "src-tauri/Cargo.toml",
        "--target",
        triple,
        "--target-dir",
    ])
    .arg(target);
    if !cfg!(windows) {
        let local = env::current_dir()?.join("target/local-tools/llvm-mingw/bin");
        let path = env::var_os("PATH").unwrap_or_default();
        let dirs: Vec<_> = std::iter::once(local)
            .chain(env::split_paths(&path))
            .collect();
        let compiler = "x86_64-w64-mingw32-clang";
        ensure!(
            dirs.iter().any(|dir| dir.join(compiler).is_file()),
            "Install LLVM-MinGW and add its bin directory to PATH"
        );
        cmd.env("PATH", env::join_paths(dirs)?)
            .env("CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER", compiler)
            .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "1")
            .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1");
    }
    run(&mut cmd)?;
    let release = target.join(triple).join("release");
    let mut files = Files::from([(
        "AsciiDoc Editor.exe".into(),
        release.join("asciidoc-editor-review.exe"),
    )]);
    if !cfg!(windows) {
        files.insert(
            "WebView2Loader.dll".into(),
            release.join("WebView2Loader.dll"),
        );
    }
    Ok(files)
}

fn linked(entry: &DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Directory junctions are reparse points, even when is_symlink is false.
        if std::fs::symlink_metadata(entry.path())
            .map_or(true, |m| m.file_attributes() & 0x400 != 0)
        {
            return true;
        }
    }
    entry.path_is_symlink()
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn document(path: &Path) -> bool {
    matches!(
        &*extension(path),
        "asc" | "adoc" | "asciidoc" | "ad" | "txt"
    )
}

fn archive_path(path: &Path) -> Result<String> {
    let mut names = Vec::new();
    for component in path.components() {
        let Component::Normal(name) = component else {
            anyhow::bail!("Expected a project-relative path: {}", path.display())
        };
        let name = name.to_str().context("Expected a UTF-8 filename")?;
        ensure!(
            !name.contains(['\\', ':']) && !name.ends_with(['.', ' ']),
            "Invalid Windows name {name}"
        );
        names.push(name);
    }
    Ok(names.join("/"))
}

pub fn snapshot(root: &Path, manual: &Path, mut themes: Vec<PathBuf>) -> Result<Project> {
    let root = dunce::canonicalize(root)?;
    let name = archive_path(Path::new(
        root.file_name().context("Choose a project folder")?,
    ))?;
    ensure!(
        root.is_dir()
            && !name.starts_with('.')
            && !dunce::canonicalize(crate::repo())?.starts_with(&root)
            && !matches!(
                &*name.to_lowercase(),
                "runtime" | "asciidoc editor.exe" | "webview2loader.dll" | "license"
            ),
        "Choose a separate project folder containing manuals"
    );
    ensure!(document(manual), "Choose an AsciiDoc document");
    let opening = archive_path(manual)?;
    let mut files = Files::new();
    let mut seen = HashSet::new();
    for entry in WalkDir::new(&root)
        .min_depth(1)
        .into_iter()
        .filter_entry(|e| !e.file_name().to_string_lossy().starts_with('.') && !linked(e))
    {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_file()
            || !(document(path)
                || matches!(
                    &*extension(path),
                    "png"
                        | "jpeg"
                        | "jpg"
                        | "gif"
                        | "svg"
                        | "webp"
                        | "pdf"
                        | "tif"
                        | "tiff"
                        | "ttf"
                        | "otf"
                        | "woff"
                        | "woff2"
                        | "yml"
                        | "yaml"
                        | "csv"
                        | "tsv"
                ))
        {
            continue;
        }
        let key = archive_path(path.strip_prefix(&root)?)?;
        ensure!(
            seen.insert(key.to_lowercase()),
            "Ambiguous Windows path: {key}"
        );
        files.insert(format!("{name}/{key}"), path.to_owned());
    }
    ensure!(
        files.contains_key(&format!("{name}/{opening}")),
        "Opening manual missing from the project snapshot"
    );
    if themes.is_empty() {
        themes = ["_themes", "themes"]
            .into_iter()
            .filter(|s| root.join(s).is_dir())
            .map(PathBuf::from)
            .collect();
    }
    let mut folders = Vec::new();
    for theme in themes {
        let relative = archive_path(&theme)?;
        ensure!(
            files
                .values()
                .any(|p| p.starts_with(root.join(&theme))
                    && matches!(&*extension(p), "yml" | "yaml")),
            "Missing publishing theme in {}",
            theme.display()
        );
        folders.push(if relative.is_empty() {
            ".".to_owned()
        } else {
            relative
        });
    }
    let manifest = serde_json::to_vec(&json!({"root":name,"document":opening,"themes":folders}))?;
    Ok(Project { manifest, files })
}

pub fn package(
    path: &Path,
    editor: &Editor,
    native: &Files,
    runtime: &Path,
    project: Option<Project>,
) -> Result<()> {
    editor.check_desktop()?;
    let mut files = native.clone();
    files.insert("LICENSE".into(), crate::repo().join("LICENSE"));
    for name in NOTICES {
        files.insert(
            format!("runtime/web/{}", name.rsplit('/').next().unwrap()),
            crate::repo().join("assets").join(name),
        );
    }
    for dir in ["ruby", "gems", "git"] {
        for entry in WalkDir::new(runtime.join(dir)) {
            let entry = entry?;
            ensure!(!linked(&entry), "Unexpected link in the desktop runtime");
            if entry.file_type().is_file() {
                let key = archive_path(entry.path().strip_prefix(runtime)?)?;
                files.insert(format!("runtime/{key}"), entry.into_path());
            }
        }
    }
    for key in [
        "AsciiDoc Editor.exe",
        "runtime/ruby/bin/ruby.exe",
        "runtime/ruby/LICENSE.txt",
        "runtime/gems/bin/asciidoctor-pdf",
    ]
    .map(str::to_owned)
    .into_iter()
    .chain(
        git::needed(Platform::Windows)
            .iter()
            .map(|name| format!("runtime/{name}")),
    ) {
        ensure!(
            files.contains_key(&key),
            "Missing desktop runtime file: {key}"
        );
    }

    // Only replace the previous ZIP after all inputs have been written.
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    let mut zip = ZipWriter::new(staged.as_file_mut());
    let compressed = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1));
    for (name, data) in editor.files() {
        zip.start_file(format!("runtime/web/{name}"), compressed)?;
        zip.write_all(data)?;
    }
    if let Some(project) = project {
        zip.start_file("runtime/project.json", compressed)?;
        zip.write_all(&project.manifest)?;
        files.extend(project.files);
    }
    for (name, source) in files {
        let options = if matches!(&*extension(&source), "png" | "jpeg" | "jpg" | "zip") {
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
        } else {
            compressed
        };
        zip.start_file(name, options)?;
        let mut input =
            File::open(&source).with_context(|| format!("Cannot open {}", source.display()))?;
        io::copy(&mut input, &mut zip)?;
    }
    zip.finish()?.sync_all()?;
    staged.persist(path)?;
    Ok(())
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
