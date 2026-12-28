//! Package the Mac app: an unsigned bundle for Apple silicon, in a ZIP.
use crate::{
    build_command, git,
    publisher::Platform,
    run,
    web::{Editor, NOTICES},
};
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const APP: &str = "AsciiDoc Editor";
/// Also the oldest system that the packaged Ruby runs on.
const SYSTEM: &str = "11.0";

/// Builds the Tauri host and returns the executable.
pub fn build(jobs: usize) -> Result<PathBuf> {
    let target = Path::new("src-tauri/target");
    let triple = "aarch64-apple-darwin";
    let mut cmd = build_command("cargo", jobs);
    cmd.env("MACOSX_DEPLOYMENT_TARGET", SYSTEM)
        .args(["build", "--locked", "--release", "--manifest-path"])
        .args(["src-tauri/Cargo.toml", "--target", triple, "--target-dir"])
        .arg(target);
    run(&mut cmd)?;
    Ok(target.join(triple).join("release/asciidoc-editor-review"))
}

/// The bundle's property list. The version and identifier are the Tauri app's.
fn info(config: &serde_json::Value) -> Result<String> {
    let (Some(version), Some(identifier)) =
        (config["version"].as_str(), config["identifier"].as_str())
    else {
        anyhow::bail!("tauri.conf.json needs a version and an identifier")
    };
    // The window loads the editor over HTTP from this computer. Without the
    // transport settings, macOS blocks that in a bundled app only.
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>{APP}</string>
  <key>CFBundleExecutable</key><string>{APP}</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundleIdentifier</key><string>{identifier}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>{APP}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>LSMinimumSystemVersion</key><string>{SYSTEM}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsArbitraryLoadsInWebContent</key><true/>
    <key>NSAllowsLocalNetworking</key><true/>
  </dict>
</dict>
</plist>
"#
    ))
}

/// Writes the bundle's files, unsigned, and returns its folder.
fn assemble(
    folder: &Path,
    editor: &Editor,
    native: &Path,
    icon: &Path,
    publisher: &Path,
) -> Result<PathBuf> {
    editor.check_desktop()?;
    let app = folder.join(format!("{APP}.app"));
    let contents = app.join("Contents");
    let resources = contents.join("Resources");
    let web = resources.join("runtime/web");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(&web)?;
    let repo = crate::repo();
    let config = serde_json::from_slice(&fs::read(repo.join("src-tauri/tauri.conf.json"))?)?;
    fs::write(contents.join("Info.plist"), info(&config)?)?;
    fs::copy(native, contents.join("MacOS").join(APP))?;
    fs::copy(icon, resources.join("icon.icns"))?;
    fs::copy(repo.join("LICENSE"), resources.join("LICENSE"))?;
    for (name, data) in editor.files() {
        fs::write(web.join(name), data)?;
    }
    for name in NOTICES {
        fs::copy(
            repo.join("assets").join(name),
            web.join(name.rsplit('/').next().unwrap()),
        )?;
    }
    for name in ["ruby", "gems", "git"] {
        // `cp` keeps the permissions, which the programs need, and the links.
        run(Command::new("cp")
            .arg("-R")
            .arg(publisher.join(name))
            .arg(resources.join("runtime")))?;
    }
    let publishing = ["ruby/bin/ruby", "ruby/COPYING", "gems/bin/asciidoctor-pdf"];
    for name in publishing.iter().chain(git::needed(Platform::Mac)) {
        ensure!(
            resources.join("runtime").join(name).is_file(),
            "Missing desktop runtime file: {name}"
        );
    }
    Ok(app)
}

pub fn package(path: &Path, editor: &Editor, native: &Path, publisher: &Path) -> Result<()> {
    let work = tempfile::tempdir_in(path.parent().unwrap())?;
    let icon = work.path().join("icon.icns");
    run(Command::new("sips")
        .args(["-s", "format", "icns"])
        .arg(crate::repo().join("src-tauri/icons/icon.png"))
        .arg("--out")
        .arg(&icon))?;
    let app = assemble(work.path(), editor, native, &icon, publisher)?;
    // Apple silicon runs only signed code. This signature names nobody, so
    // macOS still warns about a downloaded copy.
    run(Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app))?;
    run(Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&app))?;
    let zip = work.path().join("package.zip");
    run(Command::new("ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(&app)
        .arg(&zip))?;
    // Only replace the previous ZIP when the new one is complete.
    fs::rename(zip, path)?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_holds_the_app_and_its_runtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let publisher = dir.path().join("publisher");
        let programs = crate::git::needed(Platform::Mac).iter().copied();
        for name in ["ruby/bin/ruby", "ruby/COPYING", "gems/bin/asciidoctor-pdf"]
            .into_iter()
            .chain(programs.clone())
        {
            let file = publisher.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, name)?;
        }
        std::os::unix::fs::symlink(
            "git-lfs",
            publisher.join("git/libexec/git-core/git-lfs-link"),
        )?;
        let (native, icon) = (dir.path().join("host"), dir.path().join("icon.icns"));
        fs::write(&native, "host")?;
        fs::write(&icon, "icon")?;
        let editor = Editor {
            index: "data-asciidoc-desktop".into(),
            js: ("editor.js".into(), b"init()".to_vec()),
            wasm: ("editor.wasm".into(), b"composeOnOpen".to_vec()),
        };
        let app = assemble(dir.path(), &editor, &native, &icon, &publisher)?;
        for name in [
            "MacOS/AsciiDoc Editor",
            "Resources/icon.icns",
            "Resources/runtime/web/index.html",
            "Resources/runtime/web/OFL-1.1.txt",
            "Resources/runtime/ruby/bin/ruby",
            "Resources/runtime/git/bin/git",
        ] {
            assert!(app.join("Contents").join(name).is_file(), "{name}");
        }
        // Copies of what the links name would make the app several times larger.
        let link = "Contents/Resources/runtime/git/libexec/git-core/git-lfs-link";
        assert_eq!(fs::read_link(app.join(link))?, Path::new("git-lfs"));
        // Nothing would run without the publisher's Ruby, and a project
        // couldn't have versions without Git.
        for name in ["ruby/bin/ruby"].into_iter().chain(programs) {
            let aside = dir.path().join("aside");
            fs::rename(publisher.join(name), &aside)?;
            let other = tempfile::tempdir()?;
            let refused = assemble(other.path(), &editor, &native, &icon, &publisher);
            let error = refused.expect_err(name).to_string();
            assert!(error.contains(name), "{error}");
            fs::rename(&aside, publisher.join(name))?;
        }
        Ok(())
    }

    #[test]
    fn the_bundle_takes_its_version_from_tauri() -> Result<()> {
        let list = info(&serde_json::json!({"version": "4.5.6", "identifier": "org.example.a"}))?;
        assert!(list.contains("<key>CFBundleShortVersionString</key><string>4.5.6</string>"));
        assert!(list.contains("<string>org.example.a</string>"));
        assert!(info(&serde_json::json!({"version": "1"})).is_err());
        Ok(())
    }
}
