//! Stage the pinned Windows publisher in an isolated folder for this ZIP.
use crate::run;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{Builder, TempDir};

const RUBY: &str = "https://github.com/oneclick/rubyinstaller2/releases/download/RubyInstaller-3.3.14-1/rubyinstaller-3.3.14-1-x64.7z";
const RUBY_SHA: &str = "03b6ed68fba9e632f0f6e93af99c1bc55315e1bfad0296a105268296cbcdb8ba";

fn verify(path: &Path, digest: &str) -> Result<()> {
    ensure!(
        fs::symlink_metadata(path)?.is_file()
            && format!("{:x}", Sha256::digest(fs::read(path)?)) == digest,
        "Unexpected checksum for {}",
        path.display()
    );
    Ok(())
}

fn fetch(cache: &Path, url: &str, digest: &str) -> Result<PathBuf> {
    let path = cache.join(url.rsplit('/').next().unwrap());
    if !path.try_exists()? {
        println!("Downloading {}", path.display());
        let tmp = tempfile::tempdir_in(cache)?;
        let download = tmp.path().join("download");
        let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
        run(Command::new(curl)
            .args([
                "--disable",
                "--proto",
                "=https",
                "-fsSL",
                "--max-time",
                "120",
                "-o",
            ])
            .arg(&download)
            .arg(url))?;
        verify(&download, digest)?;
        fs::rename(download, &path)?;
    } else {
        verify(&path, digest)?;
    }
    Ok(path)
}

fn extract_ruby(archive: &Path, root: &Path) -> Result<()> {
    let base = archive.file_stem().unwrap().to_str().unwrap();
    let mut extractor = None;
    for (name, flags) in [
        ("bsdtar", &["-xf"][..]),
        ("7z", &["x", "-bd", "-bso0", "-mmt=1"][..]),
        ("7zz", &["x", "-bd", "-bso0", "-mmt=1"][..]),
    ] {
        if Command::new(name).arg("--help").output().is_ok() {
            let mut cmd = Command::new(name);
            cmd.args(flags);
            extractor = Some(cmd);
            break;
        }
    }
    let mut cmd = extractor.context("Install bsdtar or add 7-Zip to PATH")?;
    cmd.current_dir(root).arg(archive);
    for entry in [
        "bin",
        "lib",
        "LICENSE.txt",
        "share/doc/ruby/html/COPYING.html",
        "share/doc/ruby/html/LEGAL.html",
    ] {
        cmd.arg(format!("{base}/{entry}"));
    }
    run(&mut cmd)?;
    fs::rename(root.join(base), root.join("ruby"))?;
    Ok(())
}

fn ruby(root: &Path) -> Command {
    let mut cmd = if cfg!(windows) {
        Command::new(root.join("ruby/bin/ruby.exe"))
    } else {
        Command::new("ruby")
    };
    for name in [
        "RUBYOPT",
        "RUBYLIB",
        "RUBYGEMS_GEMDEPS",
        "BUNDLE_GEMFILE",
        "GEM_HOME",
        "GEM_PATH",
    ] {
        cmd.env_remove(name);
    }
    cmd.arg("-EUTF-8");
    cmd
}

fn check(root: &Path, gems: &Path) -> Result<()> {
    let converter = || {
        let mut cmd = ruby(root);
        cmd.env("GEM_HOME", gems)
            .env("GEM_PATH", gems)
            .arg(gems.join("bin/asciidoctor-pdf"));
        cmd
    };
    let output = converter().arg("--version").output()?;
    let version = String::from_utf8_lossy(&output.stdout);
    ensure!(
        output.status.success()
            && version.contains("Asciidoctor PDF 2.3.28 using Asciidoctor 2.0.26"),
        "Unexpected publisher: {version} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", version.trim());

    let work = root.join("Proof check");
    fs::create_dir(&work)?;
    fs::write(
        work.join("project-theme.yml"),
        "extends: default\nbase:\n  font-size: 11\n",
    )?;
    fs::write(
        work.join("topic.adoc"),
        "== Setup\n\ninclude::note.adoc[]\n",
    )?;
    fs::write(
        work.join("note.adoc"),
        "NOTE: Check the label.\n\nimage::part.svg[Label]\n",
    )?;
    fs::write(
        work.join("part.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="32"><rect width="48" height="32" fill="#08786a"/></svg>"##,
    )?;
    fs::write(
        work.join("guide.adoc"),
        "= Field guide\n:pdf-theme: project-theme.yml\n:icons: font\n\ninclude::topic.adoc[]\n",
    )?;
    run(converter().current_dir(&work).args([
        "--failure-level",
        "WARN",
        "--out-file",
        "proof.pdf",
        "guide.adoc",
    ]))?;
    ensure!(
        fs::read(work.join("proof.pdf"))?.starts_with(b"%PDF-"),
        "The converter failed to produce a PDF"
    );
    Ok(())
}

pub fn stage() -> Result<TempDir> {
    let target = dunce::canonicalize("target")?;
    let cache = target.join("runtime-cache");
    fs::create_dir_all(&cache)?;
    let dir = Builder::new().prefix("publisher-").tempdir_in(target)?;
    let root = dir.path();
    extract_ruby(&fetch(&cache, RUBY, RUBY_SHA)?, root)?;
    let gems = root.join("gems");
    fs::create_dir_all(gems.join("specifications"))?;
    fs::create_dir(gems.join("bin"))?;
    let mut cmd = ruby(root);
    cmd.current_dir(&gems)
        .arg("-e")
        .arg(include_str!("../extract.rb"));
    for line in include_str!("../gems.sha256").lines() {
        let (digest, name) = line
            .split_once("  ")
            .context("Invalid gem checksum entry")?;
        cmd.arg(fetch(
            &cache,
            &format!("https://rubygems.org/gems/{name}"),
            digest,
        )?);
    }
    run(&mut cmd)?;
    fs::write(
        gems.join("bin/asciidoctor-pdf"),
        "require 'rubygems'\nload Gem.activate_bin_path('asciidoctor-pdf', 'asciidoctor-pdf')\n",
    )?;
    check(root, &gems)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cached_downloads_are_verified_before_use() -> anyhow::Result<()> {
        let cache = tempfile::tempdir()?;
        std::fs::write(cache.path().join("asset"), b"abc")?;
        let url = "https://invalid.example/asset";
        super::fetch(
            cache.path(),
            url,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        )?;
        assert!(super::fetch(cache.path(), url, "wrong").is_err());
        Ok(())
    }
}
