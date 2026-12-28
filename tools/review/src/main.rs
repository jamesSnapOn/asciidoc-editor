//! Build a desktop package in target/review.
mod git;
mod mac;
mod publisher;
mod web;
mod windows;

use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use publisher::Platform;
use std::{
    env,
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Parser)]
#[command(about = "Build the desktop app with its PDF publisher in target/review")]
struct Options {
    /// Build the Windows x64 ZIP. This is the default on every system.
    #[arg(long)]
    windows: bool,
    /// Build the Mac app for Apple silicon. It needs a Mac with Apple silicon.
    #[arg(long, conflicts_with_all = ["windows", "project_root"])]
    mac: bool,
    /// Number of parallel build jobs.
    #[arg(long, default_value_t = 1)]
    jobs: usize,
    /// Reuse a Trunk build. Build it with --release for a package you share.
    #[arg(long)]
    from_dist: Option<PathBuf>,
    /// Include a writable copy of the project's publishing files.
    #[arg(long, requires = "document")]
    project_root: Option<PathBuf>,
    /// Document to open at startup, relative to the project root.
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

fn build_command(program: &str, jobs: usize) -> Command {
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
        cmd.env(key, jobs.to_string());
    }
    cmd
}

fn build_lock(dir: &Path) -> Result<File> {
    // Windows can't lock a file that is open only for appending.
    let lock = File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(dir.join("quiet-build.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => {
            bail!("Another quiet build is already running. No job was queued.")
        }
        Err(TryLockError::Error(e)) => Err(e).context("Cannot lock the build folder"),
    }
}

/// The package that a build writes into `out`.
fn output(out: &Path, platform: Platform) -> PathBuf {
    out.join(match platform {
        Platform::Windows => "AsciiDoc Editor Windows x64.zip",
        Platform::Mac => "AsciiDoc Editor Mac arm64.zip",
    })
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> Result<()> {
    let args = Options::parse();
    ensure!(
        !args.mac || cfg!(all(target_os = "macos", target_arch = "aarch64")),
        "Build the Mac app on a Mac with Apple silicon"
    );
    let platform = if args.mac {
        Platform::Mac
    } else {
        Platform::Windows
    };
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
            let path = PathBuf::from("target/preview-release");
            let trunk = if cfg!(unix) && Path::new("target/local-tools/trunk").is_file() {
                "target/local-tools/trunk"
            } else {
                "trunk"
            };
            let mut cmd = build_command(trunk, args.jobs);
            cmd.env("NO_COLOR", "true")
                .args(["build", "--release", "--locked", "--dist"])
                .arg(&path);
            if cfg!(unix) {
                cmd.arg("--offline");
            }
            run(&mut cmd)?;
            path
        }
    };
    let editor = web::Editor::load(&dist)?;
    editor.check_desktop()?;
    let publisher = publisher::stage(platform)?;
    let path = output(out, platform);
    match platform {
        Platform::Windows => {
            let native = windows::build(args.jobs)?;
            windows::package(&path, &editor, &native, publisher.path(), project)?;
        }
        Platform::Mac => {
            let native = mac::build(args.jobs)?;
            mac::package(&path, &editor, &native, publisher.path())?;
        }
    }
    println!("Desktop editor: {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_requires_root_and_manual() {
        for args in [
            vec!["review", "--project-root", "docs"],
            vec!["review", "--windows", "--document", "book.asc"],
            vec!["review", "--windows", "--project-root", "docs"],
            vec!["review", "--template-directory", "themes"],
            vec!["review", "--mac", "--windows"],
            // The Mac app carries no project.
            vec![
                "review",
                "--mac",
                "--project-root",
                "a",
                "--document",
                "b.adoc",
            ],
        ] {
            assert!(Options::try_parse_from(args).is_err());
        }
        for args in [
            vec!["review", "--project-root", "notes", "--document", "a.adoc"],
            vec![
                "review",
                "--windows",
                "--project-root",
                "notes",
                "--document",
                "a.adoc",
            ],
        ] {
            assert!(Options::try_parse_from(args).is_ok());
        }
    }

    #[test]
    fn review_without_windows_builds_the_zip_only() {
        // `--windows` stays accepted for existing scripts. Both forms build
        // the same single output: the Windows package.
        for args in [vec!["review"], vec!["review", "--windows"]] {
            assert!(Options::try_parse_from(args).is_ok());
        }
        let out = Path::new("out");
        assert_eq!(
            output(out, Platform::Windows),
            out.join("AsciiDoc Editor Windows x64.zip")
        );
    }

    #[test]
    fn build_is_exclusive_and_limits_parallelism() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let lock = build_lock(dir.path())?;
        let refused = build_lock(dir.path()).unwrap_err().to_string();
        assert!(refused.contains("already running"), "{refused}");
        // Closing the file isn't enough here: a program that another test starts
        // at this moment has it open too, for an instant.
        lock.unlock()?;
        build_lock(dir.path())?;
        let cmd = build_command("cargo", 1);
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
