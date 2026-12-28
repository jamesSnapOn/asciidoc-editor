//! Stage the pinned Git for one platform: dugite-native, which GitHub Desktop
//! uses too. It brings Git LFS and Git Credential Manager.
use crate::publisher::{Platform, fetch};
use anyhow::{Context, Result, bail, ensure};
use std::{env, fs, path::Path, process::Command};
#[cfg(target_os = "macos")]
use walkdir::WalkDir;

/// `assets/git/GIT-NOTICE.txt` names these too.
const GIT: &str = "2.56.1";
const GIT_LFS: &str = "3.8.1";

const WINDOWS: (&str, &str) = (
    "https://github.com/desktop/dugite-native/releases/download/v2.56.1-1/dugite-native-v2.56.1-43cd244-windows-x64.tar.gz",
    "1f5d4b9bea63233fdf76edd66b5b9555da12e5ca6769fc5bed2937a7d9bd4725",
);
const MAC: (&str, &str) = (
    "https://github.com/desktop/dugite-native/releases/download/v2.56.1-1/dugite-native-v2.56.1-43cd244-macOS-arm64.tar.gz",
    "50d3cc0c2370304a137f52083912607b458fd05b2e1fed323379a8d264b5582a",
);

/// The licences and the notice, in `assets/git`.
const LICENSES: [&str; 4] = [
    "GIT-NOTICE.txt",
    "GPL-2.0.txt",
    "GIT-LFS-LICENSE.txt",
    "GCM-LICENSE.txt",
];

/// Files that a package can't do without, in its `runtime` folder. The project
/// service looks for the programs in these places.
pub fn needed(platform: Platform) -> &'static [&'static str] {
    match platform {
        Platform::Windows => &[
            "git/cmd/git.exe",
            "git/ucrt64/bin/git.exe",
            "git/ucrt64/libexec/git-core/git-lfs.exe",
            // Git starts Git LFS through it.
            "git/usr/bin/sh.exe",
            "git/licenses/GIT-NOTICE.txt",
        ],
        Platform::Mac => &[
            "git/bin/git",
            "git/libexec/git-core/git-lfs",
            "git/etc/gitconfig",
            "git/licenses/GIT-NOTICE.txt",
        ],
    }
}

/// Fills `root/git`.
pub fn stage(platform: Platform, cache: &Path, root: &Path) -> Result<()> {
    let (url, digest) = match platform {
        Platform::Windows => WINDOWS,
        Platform::Mac => MAC,
    };
    let folder = root.join("git");
    unpack(&fetch(cache, url, digest)?, &folder)?;
    let licenses = folder.join("licenses");
    fs::create_dir(&licenses)?;
    for name in LICENSES {
        fs::copy(
            crate::repo().join("assets/git").join(name),
            licenses.join(name),
        )?;
    }
    #[cfg(target_os = "macos")]
    if platform == Platform::Mac {
        sign(&folder)?;
    }
    let runs_here = match platform {
        Platform::Windows => cfg!(windows),
        Platform::Mac => cfg!(target_os = "macos"),
    };
    if runs_here {
        check(platform, root)?;
    }
    Ok(())
}

/// `tar` on a Mac. On Windows, one from another package can be first on `PATH`,
/// and GNU tar takes `C:` for the name of a computer.
fn tar() -> Command {
    match env::var_os("SystemRoot") {
        Some(system) if cfg!(windows) => Command::new(Path::new(&system).join(r"System32\tar.exe")),
        _ => Command::new("tar"),
    }
}

fn unpack(archive: &Path, folder: &Path) -> Result<()> {
    let list = |flags: &str| -> Result<String> {
        let out = tar().arg(flags).arg(archive).output()?;
        ensure!(out.status.success(), "Cannot list {}", archive.display());
        String::from_utf8(out.stdout).context("Expected UTF-8 names in the archive")
    };
    check_list(&list("-tzf")?, &list("-tzvf")?)?;
    fs::create_dir_all(folder)?;
    crate::run(tar().arg("-xzf").arg(archive).arg("-C").arg(folder))
}

/// Refuses an archive that would write outside its folder. `names` has one file
/// per line, and `details` has the same files with their kind and link target.
fn check_list(names: &str, details: &str) -> Result<()> {
    let count = names.lines().count();
    ensure!(
        count > 0 && count == details.lines().count(),
        "Unclear list of files in the archive"
    );
    for (name, line) in names.lines().zip(details.lines()) {
        ensure!(inside(name), "Unexpected path in the archive: {name}");
        match line.as_bytes().first() {
            Some(b'-' | b'd') => (),
            Some(b'l') => {
                let link = format!(" {name} -> ");
                let target = line.split_once(&link).map(|(_, target)| target);
                // Git's links name a program next to them. A path could lead out
                // through another link.
                ensure!(
                    target.is_some_and(|target| {
                        !matches!(target, "" | "." | "..") && !target.contains(['/', '\\', ':'])
                    }),
                    "Unexpected link in the archive: {line}"
                );
            }
            _ => bail!("Unexpected entry in the archive: {line}"),
        }
    }
    Ok(())
}

/// True when `path` never leaves the archive.
fn inside(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':'])
        && !path.split('/').any(|part| part == "..")
}

/// Apple silicon runs only signed code. A program that has a signature keeps it.
#[cfg(target_os = "macos")]
fn sign(folder: &Path) -> Result<()> {
    use std::io::Read;
    for entry in WalkDir::new(folder) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let mut start = Vec::new();
        fs::File::open(entry.path())?
            .take(4)
            .read_to_end(&mut start)?;
        // A program or library for one processor, or for several.
        if !matches!(
            start[..],
            [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe]
        ) {
            continue;
        }
        let check = Command::new("codesign")
            .arg("--verify")
            .arg(entry.path())
            .output()?;
        if !check.status.success() {
            crate::run(
                Command::new("codesign")
                    .args(["--force", "--sign", "-"])
                    .arg(entry.path()),
            )?;
        }
    }
    Ok(())
}

/// Starts the staged programs, and expects the versions that the notice names.
fn check(platform: Platform, root: &Path) -> Result<()> {
    let (program, helpers) = match platform {
        Platform::Windows => ("git/cmd/git.exe", "git/ucrt64/libexec/git-core"),
        Platform::Mac => ("git/bin/git", "git/libexec/git-core"),
    };
    for (args, expected) in [
        (&["--version"][..], format!("git version {GIT}")),
        (&["lfs", "version"], format!("git-lfs/{GIT_LFS} ")),
    ] {
        let mut cmd = Command::new(root.join(program));
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(name);
            }
        }
        let out = cmd
            .env("GIT_EXEC_PATH", root.join(helpers))
            .current_dir(root)
            .args(args)
            .output()
            .with_context(|| format!("Cannot start {program}"))?;
        let version = String::from_utf8_lossy(&out.stdout);
        ensure!(
            out.status.success() && version.starts_with(&expected),
            "Unexpected Git: {version} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        println!("{}", version.trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::path::PathBuf;

    #[test]
    fn an_archive_stays_in_its_folder() {
        let file = "-rwxr-xr-x  0 me wheel 1 Dec 14 17:19 ";
        let link = "lrwxr-xr-x  0 me wheel 0 Dec 14 17:19 ";
        for (name, line) in [
            ("./bin/git", format!("{file}./bin/git")),
            ("./", "drwxr-xr-x  0 me wheel 0 Dec 14 17:19 ./".into()),
            ("a/b/log", format!("{link}a/b/log -> git")),
            ("a -> b", format!("{link}a -> b -> c")),
            ("Å b", format!("{file}Å b")),
        ] {
            check_list(name, &line).expect(name);
        }
        for (name, line) in [
            ("/bin/git", format!("{file}/bin/git")),
            ("../git", format!("{file}../git")),
            ("bin/../../git", format!("{file}bin/../../git")),
            (r"bin\..\git", format!(r"{file}bin\..\git")),
            ("C:git", format!("{file}C:git")),
            ("bin/log", format!("{link}bin/log -> /usr/bin/git")),
            ("bin/log", format!("{link}bin/log -> ../../git")),
            // After a link to a folder, `..` leads somewhere else.
            ("x", format!("{link}x -> .")),
            ("x", format!("{link}x -> ..")),
            ("x", format!("{link}x -> ")),
            ("bin/log", format!("{link}bin/log -> ./git")),
            ("bin/log", format!("{link}bin/log -> ../bin/git")),
            ("bin/log", format!("{link}bin/log -> x/x/x/../../..")),
            ("bin/log", format!(r"{link}bin/log -> ..\git")),
            ("bin/log", format!("{link}bin/log -> C:git")),
            // These can't be told apart from a file with a target.
            ("bin/log", format!("{link}bin/log")),
            ("bin/log", format!("{link}other -> git")),
            // A second name for a file, a device, and a pipe.
            (
                "b",
                "hrw-r--r--  0 me wheel 0 Dec 14 17:19 b link to a".into(),
            ),
            ("b", "crw-r--r--  0 me wheel 0 Dec 14 17:19 b".into()),
            ("b", "prw-r--r--  0 me wheel 0 Dec 14 17:19 b".into()),
            // Two files, but only one with details.
            ("a\nb", format!("{file}a")),
            ("", String::new()),
        ] {
            assert!(check_list(name, &line).is_err(), "{name}: {line}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn unpacking_keeps_links_and_permissions() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("libexec"))?;
        fs::write(source.join("libexec/git"), "program")?;
        fs::set_permissions(
            source.join("libexec/git"),
            fs::Permissions::from_mode(0o755),
        )?;
        symlink("git", source.join("libexec/git-log"))?;
        let pack = |name: &str| -> Result<PathBuf> {
            let archive = dir.path().join(name);
            crate::run(
                Command::new("tar")
                    .arg("-czf")
                    .arg(&archive)
                    .arg("-C")
                    .arg(&source)
                    .arg("."),
            )?;
            Ok(archive)
        };
        let folder = dir.path().join("Extracted å/git");
        unpack(&pack("good.tar.gz")?, &folder)?;
        assert_eq!(
            fs::read_link(folder.join("libexec/git-log"))?,
            Path::new("git")
        );
        let mode = fs::metadata(folder.join("libexec/git"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);

        // Nothing is unpacked from an archive that leads elsewhere.
        symlink("/usr", source.join("usr"))?;
        let folder = dir.path().join("bad");
        assert!(unpack(&pack("bad.tar.gz")?, &folder).is_err());
        assert!(!folder.exists());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unsigned_programs_get_a_signature() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("libexec/program");
        fs::create_dir(dir.path().join("libexec"))?;
        fs::copy(env::current_exe()?, &program)?;
        fs::write(dir.path().join("script"), "#!/bin/sh\n")?;
        let signed = || {
            let mut cmd = Command::new("codesign");
            cmd.arg("--verify").arg(&program);
            cmd.output().unwrap().status.success()
        };
        assert!(signed());
        let before = fs::read(&program)?;
        sign(dir.path())?;
        assert!(fs::read(&program)? == before, "a good signature stays");
        crate::run(
            Command::new("codesign")
                .arg("--remove-signature")
                .arg(&program),
        )?;
        assert!(!signed());
        sign(dir.path())?;
        assert!(signed());
        assert_eq!(fs::read(dir.path().join("script"))?, b"#!/bin/sh\n");
        Ok(())
    }

    #[test]
    fn the_notice_names_what_the_package_has() -> Result<()> {
        let folder = crate::repo().join("assets/git");
        let notice = fs::read_to_string(folder.join("GIT-NOTICE.txt"))?;
        for text in [GIT, GIT_LFS, "2.9.1", "three years"] {
            assert!(notice.contains(text), "{text}");
        }
        for name in LICENSES {
            assert!(!fs::read(folder.join(name))?.is_empty());
            assert!(name == LICENSES[0] || notice.contains(name), "{name}");
        }
        // Programs whose licence texts the archives leave out. The versions
        // come from etc/package-versions.txt, from
        // git-credential-manager.deps.json and from the programs themselves.
        let (_, missing) = notice
            .rsplit_once("Licence texts that are not in this package")
            .context("No list of missing licence texts")?;
        for program in [
            "bash 5.3.015-2",
            "ca-certificates 20260816-3",
            "coreutils 8.32-5",
            "dash 0.5.13.5-1",
            "diffutils 3.12-1",
            "filesystem 2026.10.17-1",
            "findutils 4.11.0-2",
            "gawk 5.4.1-1",
            "git-extra 1.1.715.85f886165-1",
            "gmp 6.3.0-2",
            "grep 1~3.0-7",
            "heimdal-libs 7.8.0-5",
            "libcbor 0.11.0-1",
            "libfido2 1.15.0-1",
            "libidn2 2.3.8-4",
            "libintl 0.22.5-1",
            "libpcre 8.45-5",
            "libreadline 8.3.006-1",
            "libxcrypt 4.5.2-1",
            "mpfr 4.2.2-1",
            "msys2-runtime 3.6.10-4",
            "rebase 4.5.0-5",
            "sed 4.9-1",
            "util-linux 2.40.2",
            "zip 2.4.2",
            "Avalonia 11.1.3",
            "SkiaSharp 2.88.8",
            "HarfBuzzSharp 7.3.0.2",
            "MicroCom.Runtime 0.11.0",
            "Microsoft.Identity.Client 4.84.2",
            "Microsoft.IdentityModel.Abstractions 8.14.0",
            "System.CommandLine 2.0.0-beta4.22272.1",
            "Tmds.DBus.Protocol 0.16.0",
            "msalruntime 0.20.6",
            "ANGLE 2.1.22045",
            "github.com/spf13/cobra v1.10.2",
            "github.com/jcmturner/gokrb5/v8 v8.4.2",
            "golang.org/x/crypto v0.54.0",
        ] {
            assert!(missing.contains(program), "{program}");
        }
        Ok(())
    }
}
