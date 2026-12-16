//! Build the offline HTML editor and optionally the Windows desktop package.
mod publisher;
mod web;
mod windows;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Parser)]
#[command(about = "Build the offline HTML editor in target/review")]
struct Options {
    /// Also package the Windows x64 Tauri application and PDF publisher.
    #[arg(long)]
    windows: bool,
    /// Reuse a Trunk build.
    #[arg(long)]
    from_dist: Option<PathBuf>,
    /// Include a writable copy of the project's publishing files.
    #[arg(long, requires_all = ["windows", "document"])]
    project_root: Option<PathBuf>,
    /// Opening manual relative to the project root.
    #[arg(long, requires = "project_root")]
    document: Option<PathBuf>,
    /// Theme folder relative to the project root. Repeat for multiple folders.
    #[arg(long, requires = "project_root")]
    template_directory: Vec<PathBuf>,
}

fn run(cmd: &mut Command) -> Result<()> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let status = cmd
        .status()
        .with_context(|| format!("Cannot start {name}"))?;
    ensure!(status.success(), "{name} exited with {status}");
    Ok(())
}

fn build_command(program: &str) -> Command {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = Command::new("taskpolicy");
        cmd.args(["-c", "utility", "nice", "-n", "15", program]);
        cmd
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut cmd = Command::new("nice");
        cmd.args(["-n", "15", program]);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = Command::new(program);
    for key in [
        "CARGO_BUILD_JOBS",
        "RUST_TEST_THREADS",
        "RAYON_NUM_THREADS",
        "TOKIO_WORKER_THREADS",
    ] {
        cmd.env(key, "1");
    }
    cmd
}

fn build_lock(dir: &Path) -> Result<File> {
    let lock = File::options()
        .create(true)
        .append(true)
        .open(dir.join("quiet-build.lock"))?;
    lock.try_lock()
        .context("Another quiet build is already running. No job was queued.")?;
    Ok(lock)
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> Result<()> {
    let args = Options::parse();
    env::set_current_dir(repo())?;
    let out = Path::new("target/review");
    fs::create_dir_all(out)?;
    let _lock = build_lock(Path::new("target"))?;
    let project = match (args.project_root, args.document) {
        (Some(root), Some(manual)) => {
            Some(windows::snapshot(&root, &manual, args.template_directory)?)
        }
        _ => None,
    };
    let dist = match args.from_dist {
        Some(path) => path,
        None => {
            let path = PathBuf::from("target/preview");
            let trunk = if cfg!(unix) && Path::new("target/local-tools/trunk").is_file() {
                "target/local-tools/trunk"
            } else {
                "trunk"
            };
            let mut cmd = build_command(trunk);
            cmd.env("CARGO_PROFILE_DEV_DEBUG", "0")
                .env("CARGO_PROFILE_DEV_STRIP", "symbols")
                .env("NO_COLOR", "true")
                .args(["build", "--locked", "--dist"])
                .arg(&path);
            if cfg!(unix) {
                cmd.arg("--offline");
            }
            run(&mut cmd)?;
            path
        }
    };
    let editor = web::Editor::load(&dist)?;
    let html = out.join("AsciiDoc Editor.html");
    fs::write(&html, editor.offline()?)?;
    println!("Offline editor: {}", html.display());
    if args.windows {
        editor.check_desktop()?;
        let publisher = publisher::stage()?;
        let native = windows::build()?;
        let path = out.join("AsciiDoc Editor Windows x64.zip");
        windows::package(&path, &editor, &native, publisher.path(), project)?;
        println!("Windows editor: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_requires_windows_and_manual() {
        for args in [
            vec!["review", "--project-root", "docs"],
            vec!["review", "--windows", "--document", "book.asc"],
            vec!["review", "--windows", "--project-root", "docs"],
            vec!["review", "--template-directory", "themes"],
        ] {
            assert!(Options::try_parse_from(args).is_err());
        }
    }

    #[test]
    fn build_is_exclusive_and_limits_parallelism() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let lock = build_lock(dir.path())?;
        assert!(build_lock(dir.path()).is_err());
        drop(lock);
        build_lock(dir.path())?;
        let cmd = build_command("cargo");
        for key in [
            "CARGO_BUILD_JOBS",
            "RAYON_NUM_THREADS",
            "RUST_TEST_THREADS",
            "TOKIO_WORKER_THREADS",
        ] {
            assert!(
                cmd.get_envs()
                    .any(|(k, v)| k == key && v == Some("1".as_ref()))
            );
        }
        Ok(())
    }
}
