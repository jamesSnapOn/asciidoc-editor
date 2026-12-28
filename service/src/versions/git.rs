//! Finds Git and runs it for one project. Nothing else in the service starts it.
//!
//! A project folder can come from anyone, and its history has settings that
//! name programs: hooks, filters, text converters and more. None of them may
//! run. So every call passes settings that win over the project's own, and only
//! the commands in `COMMANDS` run. Versions are recorded with `read-tree`,
//! `update-index`, `write-tree`, `commit-tree` and `update-ref`. `add` and
//! `commit` would also look into projects inside this one, whose settings
//! nobody has switched off.
use anyhow::{Result, anyhow, bail, ensure};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::File,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

// Shown to the writer, and translated in assets/sv.tsv.
pub(crate) const NO_GIT: &str = "Versions need Git. Install it, then start the editor again.";
pub(crate) const OLD_GIT: &str =
    "Versions need a newer Git. Install version 2.31 or later, then start the editor again.";
pub(crate) const EXTRA_PROGRAM: &str =
    "This project's history uses an extra program that the editor doesn't run.";
pub(crate) const FAILED: &str = "This project's versions couldn't be read or changed.";
pub(crate) const TOO_LONG: &str = "This took too long, so it was stopped. Try again.";

/// The limit for one call, and for one that records or restores files.
const READ: Duration = Duration::from_secs(60);
const RECORD: Duration = Duration::from_secs(600);

/// How much of an error is kept.
const LONGEST_ERROR: u64 = 16 << 10;

const NOWHERE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
const GIT: &str = if cfg!(windows) { "git.exe" } else { "git" };
const GIT_LFS: &str = if cfg!(windows) {
    "git-lfs.exe"
} else {
    "git-lfs"
};

/// What every call starts with, after the variables that change Git are gone.
const VARIABLES: [(&str, &str); 8] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_EDITOR", ":"),
    ("GIT_ASKPASS", ""),
    ("SSH_ASKPASS", ""),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_NO_LAZY_FETCH", "1"),
    // An empty list allows no address at all. A project's own
    // `protocol.<name>.allow` wins over `protocol.allow`, but not over this,
    // and Git before 2.45 fetches missing files without asking.
    ("GIT_ALLOW_PROTOCOL", ""),
    ("LC_ALL", "C"),
];

const SETTINGS: [(&str, &str); 35] = [
    ("core.hooksPath", NOWHERE),
    ("core.fsmonitor", "false"),
    ("core.sshCommand", "false"),
    ("core.askPass", ""),
    ("core.quotePath", "false"),
    ("core.longPaths", "true"),
    ("core.safecrlf", "false"),
    ("credential.helper", ""),
    ("commit.gpgSign", "false"),
    // A project's own `format.pretty` can ask for a signature check.
    ("gpg.program", "false"),
    ("gpg.x509.program", "false"),
    ("gpg.ssh.program", "false"),
    ("log.showSignature", "false"),
    ("diff.external", ""),
    ("protocol.allow", "never"),
    ("submodule.recurse", "false"),
    // With `true`, another index file leaves a part of itself in the history.
    ("core.splitIndex", "false"),
    // Messages go in and come out in the encoding that the service uses.
    ("i18n.commitEncoding", "UTF-8"),
    ("i18n.logOutputEncoding", "UTF-8"),
    // `remerge` makes old merges again, with the programs in
    // `merge.<name>.driver`.
    ("log.diffMerges", "separate"),
    // The service parses what these change: files left out, joined with
    // another name, named from another folder, or lines it doesn't expect.
    ("log.showRoot", "true"),
    ("log.follow", "false"),
    ("diff.renames", "false"),
    ("diff.relative", "false"),
    // With `false`, files with other times but the same content are listed too.
    ("diff.autoRefreshIndex", "true"),
    // A missing file here would make every call fail.
    ("diff.orderFile", NOWHERE),
    ("status.renames", "false"),
    ("status.relativePaths", "true"),
    ("status.showStash", "false"),
    ("status.showUntrackedFiles", "all"),
    ("status.submoduleSummary", "false"),
    // With `true`, later changes to a recorded file never show.
    ("core.ignoreStat", "false"),
    // By itself, Git doesn't wait until a version is on the disk, and a power
    // failure can leave a history that can't be read. `batch` waits once for
    // all contents instead of once for each. These are for Git 2.36 and later.
    ("core.fsync", "committed,index"),
    ("core.fsyncMethod", "batch"),
    // Lets a project on a shared drive work. The writer already trusts it.
    ("safe.directory", "*"),
];

/// The commands that run. Settings can't replace the options here:
/// `diff.<name>.command` and `submodule.<name>.ignore` have any name. Try a new
/// command on a hostile project before adding it, as the tests do.
struct Allowed {
    name: &'static str,
    /// Options that win over the caller's and the project's.
    added: &'static [&'static str],
    /// Long options and letters that are refused.
    refused: (&'static [&'static str], &'static str),
}

const fn plain(name: &'static str) -> Allowed {
    Allowed {
        name,
        added: &[],
        refused: (&[], ""),
    }
}

const COMMANDS: [Allowed; 20] = [
    // Verbose shows changes through text converters.
    Allowed {
        name: "status",
        added: &["--ignore-submodules=all"],
        refused: (&["verbose"], "v"),
    },
    // `none` shows projects inside this one as Git does without settings. Only
    // recorded versions are compared, so Git doesn't look into them.
    Allowed {
        name: "log",
        added: &[
            "--no-ext-diff",
            "--no-textconv",
            "--submodule=short",
            "--ignore-submodules=none",
        ],
        refused: (&["remerge-diff", "diff-merges", "dd"], ""),
    },
    Allowed {
        name: "diff",
        added: &["--no-ext-diff", "--no-textconv", "--ignore-submodules=all"],
        refused: (&[], ""),
    },
    // Without `--quiet` it lists changed files, and looks into projects inside
    // this one. A merge runs the programs in `merge.<name>.driver`.
    Allowed {
        name: "switch",
        added: &["--quiet"],
        refused: (&["merge", "conflict", "recurse-submodules"], "m"),
    },
    Allowed {
        name: "cat-file",
        added: &[],
        refused: (&["textconv"], ""),
    },
    Allowed {
        name: "read-tree",
        added: &[],
        refused: (&["recurse-submodules"], ""),
    },
    plain("check-attr"),
    plain("check-ignore"),
    plain("commit-tree"),
    plain("config"),
    plain("for-each-ref"),
    plain("init"),
    plain("ls-files"),
    plain("ls-tree"),
    plain("merge-base"),
    plain("rev-parse"),
    plain("symbolic-ref"),
    plain("update-index"),
    plain("update-ref"),
    plain("write-tree"),
];

impl Allowed {
    /// True for a refused option, also shortened or joined with others.
    fn refuses(&self, arg: &str) -> bool {
        let (names, letters) = self.refused;
        if let Some(option) = arg.strip_prefix("--") {
            let name = option.split('=').next().unwrap_or_default();
            names.iter().any(|refused| refused.starts_with(name))
        } else if let Some(joined) = arg.strip_prefix('-') {
            // What follows these letters is a value, such as `all` in `-uall`.
            let options = joined.split(['u', 'c', 'C']).next().unwrap_or_default();
            options.contains(|letter| letters.contains(letter))
        } else {
            false
        }
    }
}

type Variables = Vec<(OsString, OsString)>;

/// The Git that this computer or the desktop package has.
#[derive(Clone, Debug)]
pub(crate) struct Git {
    program: PathBuf,
    env: Variables,
    version: (u32, u32),
    lfs: bool,
}

#[derive(Debug)]
pub(crate) struct Output {
    pub code: i32,
    pub stdout: Vec<u8>,
    /// What Git says about an error. It's in the log already, unless the
    /// caller was `expecting` the code.
    pub errors: String,
}

/// The same, with an output that can be too large for the memory.
struct Ended {
    code: i32,
    out: File,
    errors: String,
}

/// Where the desktop package keeps its own Git.
struct Bundled {
    program: PathBuf,
    exec: PathBuf,
    system: Option<PathBuf>,
    path: Vec<PathBuf>,
}

impl Bundled {
    fn new(runtime: &Path, windows: bool) -> Self {
        let root = runtime.join("git");
        if windows {
            let base = root.join("ucrt64");
            Self {
                program: root.join("cmd").join("git.exe"),
                exec: base.join("libexec").join("git-core"),
                system: None,
                // Git starts Git LFS through the `sh.exe` in the last one.
                path: vec![base.join("bin"), root.join("usr").join("bin")],
            }
        } else {
            Self {
                program: root.join("bin/git"),
                exec: root.join("libexec/git-core"),
                system: Some(root.join("etc/gitconfig")),
                path: Vec::new(),
            }
        }
    }
}

impl Git {
    /// The Git named on the command line, the one in the `runtime` folder, or
    /// the one on `PATH`. The error is a sentence for the writer.
    pub fn find(named: Option<&Path>, runtime: Option<&Path>) -> Result<Self, &'static str> {
        Self::find_in(named, runtime, env::vars_os())
    }

    /// The same with other variables, so that a test can have its own home folder.
    pub(crate) fn find_in(
        named: Option<&Path>,
        runtime: Option<&Path>,
        vars: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Result<Self, &'static str> {
        let bundled = runtime
            .filter(|_| named.is_none())
            .and_then(|runtime| std::path::absolute(runtime).ok())
            .map(|runtime| Bundled::new(&runtime, cfg!(windows)))
            .filter(|bundled| can_run(&bundled.program));
        let env = environment(vars, bundled.as_ref());
        let program = match (named, bundled) {
            (Some(name), _) if name.components().count() > 1 => std::path::absolute(name)
                .ok()
                .filter(|program| can_run(program)),
            (Some(name), _) => on_path(&env, name),
            (None, Some(bundled)) => Some(bundled.program),
            (None, None) => on_path(&env, Path::new(GIT)),
        };
        let program = program.ok_or(NO_GIT)?;
        let mut git = Self {
            program,
            env,
            version: (0, 0),
            lfs: false,
        };
        git.version = git
            .ask("--version")
            .and_then(|text| {
                let version = version(&text);
                if version.is_none() {
                    eprintln!("Versions: the version of Git is unclear: {}", text.trim());
                }
                version
            })
            .ok_or(NO_GIT)?;
        if git.version < (2, 31) {
            return Err(OLD_GIT);
        }
        git.lfs = git
            .ask("--exec-path")
            .is_some_and(|folder| can_run(&Path::new(folder.trim()).join(GIT_LFS)))
            || on_path(&git.env, Path::new(GIT_LFS)).is_some();
        Ok(git)
    }

    pub fn has_lfs(&self) -> bool {
        self.lfs
    }

    /// Git for the project in `folder`, which may have no history yet.
    pub fn at<'a>(&'a self, folder: &Path) -> Result<Repo<'a>> {
        let repo = self.repo(folder);
        repo.names()?;
        Ok(repo)
    }

    /// The same for a folder that `at` has already looked at. Each call looks
    /// at the settings again in any case.
    pub fn repo(&self, folder: &Path) -> Repo<'_> {
        Repo {
            git: self,
            folder: folder.to_owned(),
            limit: READ,
            variables: Vec::new(),
            expected: &[],
        }
    }

    /// The answer to a question about Git itself, away from any project.
    fn ask(&self, question: &str) -> Option<String> {
        let mut cmd = self.command(self.program.parent()?);
        cmd.arg(question);
        let out = finish(cmd, b"", READ).ok()?;
        if out.code != 0 {
            log(question, out.code, &out.errors);
        }
        String::from_utf8(out.stdout).ok().filter(|_| out.code == 0)
    }

    fn command(&self, folder: &Path) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.current_dir(folder)
            .env_clear()
            .envs(self.env.iter().map(|(key, value)| (key, value)));
        cmd
    }
}

/// One project's history.
#[derive(Clone)]
pub(crate) struct Repo<'a> {
    git: &'a Git,
    folder: PathBuf,
    limit: Duration,
    variables: Variables,
    /// The codes that are answers to the next question.
    expected: &'static [i32],
}

impl Repo<'_> {
    /// The same project with more time, for calls that record or restore files.
    pub fn recording(self) -> Self {
        Self {
            limit: RECORD,
            ..self
        }
    }

    /// The same project for a question with these answers. Every other code
    /// except 0 is a failure, which goes to the log with its reason.
    pub fn expecting(&self, codes: &'static [i32]) -> Self {
        Self {
            expected: codes,
            ..self.clone()
        }
    }

    /// The same project with its list of files in `index`, so that the
    /// project's own list stays as it is. Without that file the list is empty.
    /// Git writes beside it, so give it a temporary folder of its own.
    pub fn with_index(&self, index: &Path) -> Self {
        self.with(&[("GIT_INDEX_FILE", index.as_os_str())])
    }

    /// The same project with this person as the one who records versions. The
    /// variables win over all settings, also `author.name`.
    pub fn with_writer(&self, name: &str, email: &str) -> Self {
        self.with(&[
            ("GIT_AUTHOR_NAME", name.as_ref()),
            ("GIT_AUTHOR_EMAIL", email.as_ref()),
            ("GIT_COMMITTER_NAME", name.as_ref()),
            ("GIT_COMMITTER_EMAIL", email.as_ref()),
        ])
    }

    fn with(&self, variables: &[(&str, &OsStr)]) -> Self {
        let mut repo = self.clone();
        for (name, value) in variables {
            set(&mut repo.variables, name, value);
        }
        repo
    }

    /// Runs one of `COMMANDS`, named first in `args`. The caller chooses the
    /// options and writes them out in full. They never come from the project.
    pub fn run(&self, args: &[&str], stdin: &[u8]) -> Result<Output> {
        self.call(args, stdin, self.git.lfs)
    }

    /// The same with LFS off too, for reading old files.
    pub fn read(&self, args: &[&str], stdin: &[u8]) -> Result<Output> {
        self.call(args, stdin, false)
    }

    /// The same as `read`, for output that may be too large for the memory: the
    /// exit code, and a temporary file to read it from.
    pub fn read_to_file(&self, args: &[&str], stdin: &[u8]) -> Result<(i32, File)> {
        let args = guarded(args)?;
        let ended = self.start_to_file(&args, &overrides(&self.names()?, false), stdin)?;
        self.report(args[0], ended.code, &ended.errors);
        Ok((ended.code, ended.out))
    }

    fn call(&self, args: &[&str], stdin: &[u8], lfs: bool) -> Result<Output> {
        let args = guarded(args)?;
        // Every call asks again. The settings can include a file in the project
        // or apply to one branch only, so any call or program can change them.
        let out = self.start(&args, &overrides(&self.names()?, lfs), stdin)?;
        self.report(args[0], out.code, &out.errors);
        Ok(out)
    }

    /// Logs a failure. Git also goes on after some errors, such as a damaged
    /// file among others, and then ends with 0.
    fn report(&self, command: &str, code: i32, errors: &str) {
        let failed = if code == 0 {
            errors.lines().any(|line| line.starts_with("error: "))
        } else {
            !self.expected.contains(&code)
        };
        if failed {
            log(command, code, errors);
        }
    }

    /// The names of all settings that apply here.
    fn names(&self) -> Result<Vec<String>> {
        let out = self.start(&["config", "--null", "--name-only", "--list"], &[], b"")?;
        if out.code != 0 {
            log("config", out.code, &out.errors);
            bail!(FAILED);
        }
        let mut names = Vec::new();
        for name in out.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()) {
            let text = String::from_utf8_lossy(name);
            // A name that isn't UTF-8 can't be passed on every platform, so
            // a program with such a name couldn't be switched off.
            let unclear = text.as_bytes() != name
                && (text.starts_with("filter.") || text.starts_with("hook."));
            ensure!(!unclear && !extra_lfs_program(&text), EXTRA_PROGRAM);
            names.push(text.into_owned());
        }
        Ok(names)
    }

    fn start(&self, args: &[&str], own: &[(String, String)], stdin: &[u8]) -> Result<Output> {
        output(self.start_to_file(args, own, stdin)?)
    }

    fn start_to_file(
        &self,
        args: &[&str],
        own: &[(String, String)],
        stdin: &[u8],
    ) -> Result<Ended> {
        let mut cmd = self.git.command(&self.folder);
        let own = own.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        let mut count = 0;
        let older = to_disk_before(self.git.version);
        for (key, value) in SETTINGS.iter().copied().chain(older).chain(own) {
            cmd.env(format!("GIT_CONFIG_KEY_{count}"), key)
                .env(format!("GIT_CONFIG_VALUE_{count}"), value);
            count += 1;
        }
        cmd.env("GIT_CONFIG_COUNT", count.to_string())
            .envs(self.variables.iter().map(|(key, value)| (key, value)));
        cmd.args(["--no-pager", "--no-optional-locks"]);
        // `check-ignore` refuses to run with it.
        if args[0] != "check-ignore" {
            cmd.arg("--literal-pathspecs");
        }
        cmd.args(args);
        finish_to_file(cmd, stdin, self.limit)
    }
}

/// Tells in the log why a command didn't do what it should.
pub(super) fn log(command: &str, code: i32, errors: &str) {
    eprintln!("Versions: {command} ended with {code}");
    if !errors.is_empty() {
        eprintln!("{}", errors.trim_end());
    }
}

fn failed(error: std::io::Error) -> anyhow::Error {
    eprintln!("Git: {error}");
    anyhow!(FAILED)
}

/// What `core.fsync` does, for a Git that doesn't know it. A newer one would
/// warn about this name each time.
fn to_disk_before(version: (u32, u32)) -> Option<(&'static str, &'static str)> {
    (version < (2, 36)).then_some(("core.fsyncObjectFiles", "true"))
}

/// Git LFS starts these itself, so no setting of ours can stop them.
fn extra_lfs_program(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("lfs.extension.")
        || name.starts_with("lfs.customtransfer.")
        || name.ends_with(".standalonetransferagent")
}

/// Settings that win over the programs named by the settings in `names`.
fn overrides(names: &[String], lfs: bool) -> Vec<(String, String)> {
    let mut settings = Vec::new();
    let mut filter = |name: &str, [clean, smudge, process, required]: [&str; 4]| {
        for (key, value) in [
            ("clean", clean),
            ("smudge", smudge),
            ("process", process),
            ("required", required),
        ] {
            settings.push((format!("filter.{name}.{key}"), value.to_owned()));
        }
    };
    const OFF: [&str; 4] = ["", "", "", "false"];
    let standard = [
        "git-lfs clean -- %f",
        "git-lfs smudge -- %f",
        "git-lfs filter-process",
        "true",
    ];
    filter("lfs", if lfs { standard } else { OFF });
    // The part in the middle can have dots of its own, or be empty.
    let named = |section: &str| {
        let mut found: Vec<&str> = names
            .iter()
            .filter_map(|name| Some(name.strip_prefix(section)?.rsplit_once('.')?.0))
            .collect();
        found.sort();
        found.dedup();
        found
    };
    for name in named("filter.") {
        if name != "lfs" {
            filter(name, OFF);
        }
    }
    // Git 2.54 and later also take hooks from the settings, whatever
    // `core.hooksPath` says. An empty event clears the ones before it.
    for name in named("hook.") {
        settings.push((format!("hook.{name}.event"), String::new()));
        settings.push((format!("hook.{name}.enabled"), "false".into()));
    }
    settings
}

/// `args` with the options from `COMMANDS`. Only a mistake in this service is
/// refused here, so the detail isn't for the writer.
fn guarded<'a>(args: &[&'a str]) -> Result<Vec<&'a str>> {
    let end = args.iter().position(|arg| *arg == "--");
    let (options, files) = args.split_at(end.unwrap_or(args.len()));
    let known = COMMANDS
        .iter()
        .find(|command| args.first() == Some(&command.name))
        .filter(|command| !options.iter().any(|arg| command.refuses(arg)));
    let Some(command) = known else {
        eprintln!("Git: refused, because a project could start a program: {args:?}");
        bail!(FAILED);
    };
    // The last one of two options wins.
    Ok([options, command.added, files].concat())
}

/// The variables for every call: `vars` without the ones that change Git.
fn environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    bundled: Option<&Bundled>,
) -> Variables {
    let mut env: Variables = vars
        .into_iter()
        .filter(|(key, _)| {
            let key = key.to_string_lossy().to_ascii_uppercase();
            !key.starts_with("GIT_")
        })
        .collect();
    for (key, value) in VARIABLES {
        set(&mut env, key, value);
    }
    // An empty or relative folder on `PATH` would mean the project folder, and
    // so would an empty `PATH`.
    let inherited = value(&env, "PATH").unwrap_or_default().to_owned();
    let mut folders: Vec<_> = env::split_paths(&inherited)
        .filter(|folder| folder.is_absolute() && env::join_paths([folder]).is_ok())
        .collect();
    if folders.is_empty() {
        folders = system_folders(&env);
    }
    let first = bundled.map(|b| b.path.clone()).unwrap_or_default();
    let path = env::join_paths(first.iter().chain(&folders))
        .or_else(|_| env::join_paths(&folders))
        .unwrap_or_else(|_| NOWHERE.into());
    set(&mut env, "PATH", path);
    if let Some(bundled) = bundled {
        set(&mut env, "GIT_EXEC_PATH", &bundled.exec);
        if let Some(system) = &bundled.system {
            set(&mut env, "GIT_CONFIG_SYSTEM", system);
        }
    }
    env
}

/// Where the system keeps its own programs.
fn system_folders(env: &Variables) -> Vec<PathBuf> {
    if cfg!(windows) {
        let root = value(env, "SystemRoot").unwrap_or(OsStr::new(r"C:\Windows"));
        vec![Path::new(root).join("System32"), root.into()]
    } else {
        ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
            .map(PathBuf::from)
            .to_vec()
    }
}

/// True for a file that the system would start. Windows goes by the name.
fn can_run(program: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(program)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        program.is_file()
    }
}

// Windows ignores case in the names of variables, and usually has `Path`.
fn same(key: &OsStr, name: &str) -> bool {
    if cfg!(windows) {
        key.eq_ignore_ascii_case(name)
    } else {
        key == name
    }
}

fn value<'a>(env: &'a Variables, name: &str) -> Option<&'a OsStr> {
    env.iter()
        .find(|(key, _)| same(key, name))
        .map(|(_, value)| value.as_os_str())
}

fn set(env: &mut Variables, name: &str, value: impl AsRef<OsStr>) {
    env.retain(|(key, _)| !same(key, name));
    env.push((name.into(), value.as_ref().to_owned()));
}

fn on_path(env: &Variables, name: &Path) -> Option<PathBuf> {
    env::split_paths(value(env, "PATH")?)
        .map(|folder| folder.join(name))
        .find(|program| can_run(program))
}

/// `2` and `50` from `git version 2.50.1 (Apple Git-155)`.
fn version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.strip_prefix("git version ")?.trim().split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn finish(cmd: Command, stdin: &[u8], limit: Duration) -> Result<Output> {
    output(finish_to_file(cmd, stdin, limit)?)
}

fn output(mut ended: Ended) -> Result<Output> {
    let mut stdout = Vec::new();
    ended.out.read_to_end(&mut stdout).map_err(failed)?;
    Ok(Output {
        code: ended.code,
        stdout,
        errors: ended.errors,
    })
}

/// The first part of what is in `file`, which another program can still have.
fn start_of(file: &mut File) -> std::io::Result<String> {
    let mut text = Vec::new();
    file.rewind()?;
    file.take(LONGEST_ERROR).read_to_end(&mut text)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// Runs `cmd` to its end or to the limit. Files instead of pipes mean that
/// neither side waits for the other, also when a program that outlives Git
/// still holds one.
fn finish_to_file(mut cmd: Command, stdin: &[u8], limit: Duration) -> Result<Ended> {
    let mut out = tempfile::tempfile().map_err(failed)?;
    let mut errors = tempfile::tempfile().map_err(failed)?;
    let input = if stdin.is_empty() {
        Stdio::null()
    } else {
        let mut file = tempfile::tempfile().map_err(failed)?;
        file.write_all(stdin).map_err(failed)?;
        file.rewind().map_err(failed)?;
        file.into()
    };
    cmd.stdin(input)
        .stdout(out.try_clone().map_err(failed)?)
        .stderr(errors.try_clone().map_err(failed)?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(failed)?;
    let Some(code) = wait(&mut child, limit).map_err(failed)? else {
        eprintln!("Git: stopped after {} seconds", limit.as_secs());
        stop(&mut child);
        eprint!("{}", start_of(&mut errors).unwrap_or_default());
        bail!(TOO_LONG);
    };
    out.rewind().map_err(failed)?;
    Ok(Ended {
        code,
        out,
        errors: start_of(&mut errors).map_err(failed)?,
    })
}

/// The exit code, or `None` when `child` still runs after `limit`.
fn wait(child: &mut Child, limit: Duration) -> std::io::Result<Option<i32>> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status.code().unwrap_or(-1)));
        }
        if start.elapsed() >= limit {
            return Ok(None);
        }
        // Most calls take a few milliseconds, and a page can need many of them.
        let pause = start.elapsed() / 8;
        std::thread::sleep(pause.clamp(Duration::from_millis(1), Duration::from_millis(20)));
    }
}

/// Stops `child` and what it started, which is in the same process group.
/// Asked first, Git removes its lock files.
#[cfg(unix)]
fn stop(child: &mut Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    let group = Pid::from_child(child);
    let _ = kill_process_group(group, Signal::TERM);
    let _ = wait(child, Duration::from_secs(2));
    let _ = kill_process_group(group, Signal::KILL);
    let _ = child.wait();
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Stops `child` and what it started. `cmd\git.exe` only starts the real Git,
/// so ending `child` alone would leave that one running.
#[cfg(windows)]
fn stop(child: &mut Child) {
    use std::os::windows::process::CommandExt;
    if let Some(root) = env::var_os("SystemRoot") {
        let _ = Command::new(Path::new(&root).join("System32").join("taskkill.exe"))
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, fs};

    fn vars(home: &Path) -> Vec<(OsString, OsString)> {
        // The settings of the person who runs the tests are neither read nor changed.
        let mut vars: Vec<_> = env::vars_os()
            .filter(|(key, _)| key != "HOME" && key != "USERPROFILE" && key != "XDG_CONFIG_HOME")
            .collect();
        vars.push(("HOME".into(), home.into()));
        vars.push(("USERPROFILE".into(), home.into()));
        vars
    }

    struct Fixture {
        dir: tempfile::TempDir,
        git: Git,
    }

    /// Git with an empty home folder, or `None` with a note when it isn't installed.
    fn fixture() -> Option<Fixture> {
        if Git::find(None, None).is_err() {
            eprintln!("Skipped: needs git");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir(&home).unwrap();
        let git = Git::find_in(None, None, vars(&home)).unwrap();
        Some(Fixture { dir, git })
    }

    impl Fixture {
        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        /// Git as anyone else would run it: only the home folder is ours.
        fn plain(&self, folder: &Path, args: &[&str]) -> Output {
            let mut cmd = Command::new(&self.git.program);
            cmd.args(args).current_dir(folder).env_clear().envs(
                vars(&self.path("home"))
                    .into_iter()
                    .filter(|(key, _)| !key.to_string_lossy().starts_with("GIT_")),
            );
            finish(cmd, b"", Duration::from_secs(30)).unwrap()
        }

        /// A folder with a history and one version of `document`.
        fn history(&self, name: &str, document: &str) -> PathBuf {
            let root = self.path(name);
            fs::create_dir_all(root.join(document).parent().unwrap()).unwrap();
            fs::write(root.join(document), "= Pumps\n\nOld text.\n").unwrap();
            for args in [
                &["init", "-q", "-b", "main", "--template="][..],
                &["config", "user.name", "Kim Berg"],
                &["config", "user.email", "kim@example.com"],
                &["add", "."],
                &["commit", "-q", "-m", "one"],
            ] {
                assert_eq!(self.plain(&root, args).code, 0, "{args:?}");
            }
            fs::create_dir_all(root.join(".git/info")).unwrap();
            root
        }

        /// A program outside the project that notes its name in log.txt.
        #[cfg(unix)]
        fn script(&self, name: &str, then: &str) -> String {
            use std::os::unix::fs::PermissionsExt;
            let path = self.path(name);
            let log = self.path("log.txt");
            let text = format!("#!/bin/sh\necho {name} >> '{}'\n{then}\n", log.display());
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path.to_str().unwrap().to_owned()
        }

        /// What ran since the last call, once each.
        fn ran(&self) -> Vec<String> {
            let log = self.path("log.txt");
            let text = fs::read_to_string(&log).unwrap_or_default();
            let _ = fs::remove_file(log);
            let mut names: Vec<_> = text.lines().map(str::to_owned).collect();
            names.sort();
            names.dedup();
            names
        }
    }

    const NOTHING: [&str; 0] = [];

    const UPDATE: [&str; 5] = ["update-index", "--add", "--remove", "-z", "--stdin"];

    /// Records `files` as the next version of `main` in the way the service
    /// does, and gives its id, or `None` when nothing differs.
    fn record(repo: &Repo, files: &[&str], message: &str) -> Option<String> {
        let ask = |repo: &Repo, args: &[&str], stdin: &[u8]| {
            let out = repo.run(args, stdin).unwrap();
            assert_eq!(out.code, 0, "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let last = ["rev-parse", "--verify", "--quiet", "refs/heads/main"];
        let last = repo.run(&last, b"").unwrap();
        let last = String::from_utf8(last.stdout).unwrap().trim().to_owned();
        let dir = tempfile::tempdir().unwrap();
        let apart = repo.with_index(&dir.path().join("index"));
        let files = files.join("\0") + "\0";
        if !last.is_empty() {
            ask(&apart, &["read-tree", &last], b"");
        }
        ask(&apart, &UPDATE, files.as_bytes());
        let tree = ask(&apart, &["write-tree"], b"");
        let signed = repo.with_writer("Åsa Öberg", "");
        let mut args = vec!["commit-tree", &tree];
        if !last.is_empty() {
            let before = format!("{last}^{{tree}}");
            if ask(repo, &["rev-parse", "--verify", &before], b"") == tree {
                return None;
            }
            args.extend(["-p", &last]);
        }
        let new = ask(&signed, &args, message.as_bytes());
        let old = if last.is_empty() {
            "0".repeat(new.len())
        } else {
            last
        };
        let main = "refs/heads/main";
        ask(
            &signed,
            &["update-ref", "-m", "Version", main, &new, &old],
            b"",
        );
        ask(repo, &UPDATE, files.as_bytes());
        Some(new)
    }

    /// The same size and another time make Git compare the text.
    #[cfg(unix)]
    fn touch(files: &[PathBuf]) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SECONDS: AtomicU64 = AtomicU64::new(1_000_000);
        for file in files {
            let seconds = SECONDS.fetch_add(10, Ordering::Relaxed);
            let time = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
            let file = fs::File::options().write(true).open(file).unwrap();
            file.set_modified(time).unwrap();
        }
    }

    /// A project whose settings name a program wherever they can, with two
    /// projects inside it: `shared`, and `moved`, whose settings point to a
    /// folder that holds `deep`. Also gives the files of these projects.
    #[cfg(unix)]
    fn plant(f: &Fixture, recorded: bool) -> (PathBuf, Vec<PathBuf>) {
        let root = f.path("Plant");
        let shared = f.history("Plant/shared", "part.txt");
        let moved = f.history("Plant/moved", "other.txt");
        let deep = f.history("Plant/elsewhere/deep", "deep.ad");
        let id = f.plain(&deep, &["rev-parse", "HEAD"]).stdout;
        let link = format!("160000,{},deep", String::from_utf8(id).unwrap().trim());
        for (folder, args) in [
            (&moved, &["update-index", "--add", "--cacheinfo", &link][..]),
            (&moved, &["commit", "-q", "-m", "deep"]),
            (&moved, &["config", "core.worktree", "../../elsewhere"]),
            (&root, &["init", "-q", "-b", "main", "--template="]),
            (&root, &["config", "user.name", "Kim Berg"]),
            (&root, &["config", "user.email", "kim@example.com"]),
        ] {
            assert_eq!(f.plain(folder, args).code, 0, "{args:?}");
        }
        for (folder, name) in [(&root, "outer"), (&shared, "shared"), (&deep, "deep")] {
            fs::create_dir_all(folder.join(".git/info")).unwrap();
            let attributes = format!("* filter={name} diff={name}\n");
            fs::write(folder.join(".git/info/attributes"), attributes).unwrap();
        }
        let modules = ["shared", "moved"].map(|name| {
            format!("[submodule \"{name}\"]\n\tpath = {name}\n\turl = ./{name}\n\tignore = none\n")
        });
        fs::write(root.join(".gitmodules"), modules.concat()).unwrap();
        fs::create_dir(root.join("guides")).unwrap();
        fs::write(root.join("guides/a.adoc"), "= A\n").unwrap();
        fs::write(root.join("notes.asciidoc"), "= Notes\n").unwrap();
        let known = [
            "add",
            "shared",
            "moved",
            ".gitmodules",
            "guides",
            "notes.asciidoc",
        ];
        f.plain(&root, if recorded { &known } else { &known[..4] });
        if recorded {
            f.plain(&root, &["commit", "-q", "-m", "one"]);
            // In the last version, but no longer known to the project.
            f.plain(&root, &["rm", "-q", "--cached", "-f", "shared"]);
            fs::write(root.join("notes.asciidoc"), "= Changed\n").unwrap();
        }

        let hooks = f.path("hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = f.script("hook", "");
        for name in [
            "pre-commit",
            "commit-msg",
            "post-commit",
            "post-checkout",
            "post-index-change",
            "reference-transaction",
        ] {
            std::os::unix::fs::symlink(&hook, hooks.join(name)).unwrap();
        }
        for (key, value) in [
            ("core.hooksPath", hooks.to_str().unwrap()),
            ("core.fsmonitor", &f.script("monitor", "")),
            ("core.splitIndex", "true"),
            ("commit.gpgSign", "true"),
            ("commit.verbose", "2"),
            ("gpg.program", &f.script("signer", "exit 1")),
            (
                "diff.outer.textconv",
                &f.script("textconv", "exec cat \"$1\""),
            ),
            ("diff.submodule", "diff"),
            ("submodule.recurse", "true"),
            ("status.submoduleSummary", "true"),
            ("trailer.x.command", &f.script("trailer", "")),
            ("i18n.commitEncoding", "ISO-8859-1"),
            ("author.name", "Somebody Else"),
        ] {
            assert_eq!(f.plain(&root, &["config", key, value]).code, 0, "{key}");
        }
        for (folder, name) in [(&root, "outer"), (&shared, "shared"), (&deep, "deep")] {
            for key in ["clean", "smudge"] {
                let key = format!("filter.{name}.{key}");
                f.plain(folder, &["config", &key, &f.script(name, "exec cat")]);
            }
        }
        let files = vec![shared.join("part.txt"), deep.join("deep.ad")];
        touch(&files);
        f.ran();
        (root, files)
    }

    #[cfg(unix)]
    #[test]
    fn recording_versions_starts_no_program_of_the_project() {
        let Some(f) = fixture() else { return };
        let (root, files) = plant(&f, true);
        // Each program runs with plain commands. The signer stops both.
        let unchanged = ["commit", "-m", "x", "--only", "--", "guides/a.adoc"];
        assert_ne!(f.plain(&root, &unchanged).code, 0);
        let empty = ["commit", "--allow-empty", "-m", "x", "--trailer", "a: b"];
        assert_ne!(f.plain(&root, &empty).code, 0);
        assert_eq!(
            f.ran(),
            [
                "deep", "hook", "monitor", "outer", "shared", "signer", "textconv", "trailer"
            ]
        );

        let repo = f.git.at(&root).unwrap().recording();
        let changes = || {
            touch(&files);
            let args = [
                "status",
                "--porcelain=v2",
                "-z",
                "-uall",
                "--no-renames",
                "--",
                ".",
            ];
            let out = repo.run(&args, b"").unwrap();
            assert_eq!(out.code, 0);
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(record(&repo, &["guides/a.adoc"], "Nothing\n"), None);
        assert_eq!(f.ran(), NOTHING);

        touch(&files);
        fs::write(root.join("guides/a.adoc"), "= Pumps\n").unwrap();
        assert!(changes().contains("guides/a.adoc"));
        let shared = || {
            fs::read_dir(root.join(".git"))
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .contains("shared")
                })
                .count()
        };
        let before = shared();
        assert!(record(&repo, &["guides/a.adoc"], "Changed Å\n").is_some());
        assert_eq!(f.ran(), NOTHING);
        // The other file list leaves nothing behind in the project's history.
        assert_eq!(shared(), before);
        let left = changes();
        assert!(!left.contains("guides/a.adoc") && left.contains("notes.asciidoc"));

        fs::remove_file(root.join("guides/a.adoc")).unwrap();
        assert!(record(&repo, &["guides/a.adoc"], "Gone\n").is_some());
        assert!(!changes().contains("guides/a.adoc"));
        assert_eq!(f.ran(), NOTHING);

        let log = ["log", "--raw", "--no-renames", "--format=%an|%ae|%cn|%s"];
        let log = String::from_utf8(repo.run(&log, b"").unwrap().stdout).unwrap();
        let lines: Vec<_> = log.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines[0], "Åsa Öberg||Åsa Öberg|Gone");
        assert!(lines[1].ends_with(" D\tguides/a.adoc"));
        assert_eq!(lines[2], "Åsa Öberg||Åsa Öberg|Changed Å");
        assert!(lines[3].ends_with(" M\tguides/a.adoc"));
        assert_eq!(lines[4], "Kim Berg|kim@example.com|Kim Berg|one");
        // The nested project stays in the version, as it was.
        let tree = repo.run(&["ls-tree", "main", "shared"], b"").unwrap();
        assert!(tree.stdout.starts_with(b"160000 "));
    }

    #[cfg(unix)]
    #[test]
    fn a_first_version_starts_no_program_of_the_project() {
        let Some(f) = fixture() else { return };
        let (root, files) = plant(&f, false);
        assert_ne!(f.plain(&root, &["commit", "-qm", "x"]).code, 0);
        // The filter runs only when the file is as new as the file list.
        let mut ran = f.ran();
        ran.retain(|name| name != "outer");
        assert_eq!(ran, ["hook", "monitor", "signer"]);
        touch(&files);
        let repo = f.git.at(&root).unwrap();
        assert!(record(&repo, &["guides/a.adoc", "notes.asciidoc"], "First\n").is_some());
        let tree = repo
            .run(&["ls-tree", "-r", "--name-only", "main"], b"")
            .unwrap();
        assert_eq!(tree.stdout, b"guides/a.adoc\nnotes.asciidoc\n");
        assert_eq!(f.ran(), NOTHING);
    }

    #[test]
    fn output_in_a_file_has_the_same_protection() {
        let Some(f) = fixture() else { return };
        let root = f.history("Files", "notes/a.txt");
        // This stops the call when it isn't switched off.
        let attributes = root.join(".git/info/attributes");
        fs::write(attributes, "* filter=x\n").unwrap();
        for (key, value) in [("filter.x.smudge", "false"), ("filter.x.required", "true")] {
            assert_eq!(f.plain(&root, &["config", key, value]).code, 0);
        }
        let show = ["cat-file", "--filters", "main:notes/a.txt"];
        assert_ne!(f.plain(&root, &show).code, 0);
        let repo = f.git.at(&root).unwrap();
        let (code, mut file) = repo.read_to_file(&show, b"").unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!((code, &*text), (0, "= Pumps\n\nOld text.\n"));
        let refused = ["cat-file", "--textconv", "main:notes/a.txt"];
        let refused = repo.read_to_file(&refused, b"").unwrap_err();
        assert_eq!(refused.to_string(), FAILED);
    }

    #[cfg(unix)]
    #[test]
    fn no_command_starts_a_program_of_the_project() {
        let Some(f) = fixture() else { return };
        let (root, files) = plant(&f, true);
        let repo = f.git.at(&root).unwrap();
        // A branch without the nested projects, and `main` with both.
        fs::write(root.join("guides/a.adoc"), "= Longer\n").unwrap();
        record(&repo, &["guides/a.adoc"], "two\n").unwrap();
        let empty = String::from_utf8(repo.run(&["write-tree"], b"").unwrap().stdout).unwrap();
        let id = repo
            .with_writer("Kim", "")
            .run(&["commit-tree", empty.trim()], b"x");
        let id = String::from_utf8(id.unwrap().stdout).unwrap();
        repo.run(&["update-ref", "refs/heads/other", id.trim()], b"")
            .unwrap();
        fs::write(root.join("notes.asciidoc"), "= Notes\n").unwrap();
        assert_eq!(f.ran(), NOTHING);
        let calls: [&[&str]; 31] = [
            &["status"],
            &["status", "--porcelain=v2", "-z", "-uall", "--branch"],
            &["log"],
            &["log", "-p", "-m", "--first-parent"],
            &["log", "--raw", "-z", "--full-diff", "--", "shared"],
            &["diff"],
            &["diff", "--cached"],
            &["diff", "HEAD"],
            &["diff", "HEAD~1", "main"],
            &["status", "--ignore-submodules=none"],
            &["log", "-p", "--textconv", "--ext-diff", "--submodule=diff"],
            &[
                "diff",
                "--textconv",
                "--ext-diff",
                "--ignore-submodules=none",
            ],
            &["ls-tree", "-r", "-z", "main"],
            &["ls-files", "-z", "--stage"],
            &["ls-files", "--modified", "--others", "--deleted"],
            &["cat-file", "--filters", "main:guides/a.adoc"],
            &["merge-base", "--is-ancestor", "HEAD~1", "main"],
            &["check-attr", "-z", "filter", "--", "guides/a.adoc"],
            &["rev-parse", "--show-toplevel"],
            &["symbolic-ref", "HEAD"],
            &["config", "--get", "core.fsmonitor"],
            &["for-each-ref"],
            &["update-index", "--refresh"],
            &["update-index", "--add", "shared"],
            &["update-index", "--add", "moved"],
            &["read-tree", "main"],
            &["write-tree"],
            &["init", "-q", "-b", "main", "--template="],
            &["update-index", "--add", "guides/a.adoc", "notes.asciidoc"],
            &["switch", "other"],
            &["switch", "main"],
        ];
        for args in calls {
            touch(&files);
            let code = repo.run(args, b"").unwrap().code;
            assert_eq!(f.ran(), NOTHING, "{args:?}");
            // `--refresh` answers 1 when a file needs an update.
            assert!(code == 0 || args[1] == "--refresh", "{args:?}");
        }
        assert_eq!(repo.run(&["check-ignore", "-q", "a"], b"").unwrap().code, 1);
        assert_eq!(f.ran(), NOTHING);
    }

    /// A history with a merge in which both sides changed `a.adoc`.
    fn merged(f: &Fixture) -> PathBuf {
        let root = f.history("Merged", "notes/a.adoc");
        let change = |text: &str| {
            fs::write(root.join("notes/a.adoc"), text).unwrap();
            assert_eq!(f.plain(&root, &["commit", "-qam", text]).code, 0);
        };
        f.plain(&root, &["switch", "-q", "-c", "side"]);
        change("side");
        f.plain(&root, &["switch", "-q", "main"]);
        change("main");
        assert_ne!(f.plain(&root, &["merge", "-q", "side"]).code, 0);
        change("both");
        root
    }

    #[cfg(unix)]
    #[test]
    fn a_merge_is_never_made_again() {
        let Some(f) = fixture() else { return };
        let root = merged(&f);
        for (key, value) in [
            ("log.diffMerges", "remerge"),
            ("merge.x.driver", &f.script("merge", "exit 1")),
            ("merge.default", "x"),
        ] {
            f.plain(&root, &["config", key, value]);
        }
        f.plain(&root, &["--no-pager", "log", "-m", "--raw"]);
        // Git before 2.35 doesn't make a merge again.
        if f.ran().is_empty() {
            eprintln!("Skipped: needs git 2.35 or later");
            return;
        }
        let repo = f.git.at(&root).unwrap();
        for (args, stdin) in [
            (
                &[
                    "log",
                    "--stdin",
                    "--first-parent",
                    "-m",
                    "--no-renames",
                    "--raw",
                    "-z",
                ][..],
                &b"main\n"[..],
            ),
            (&["log", "-m", "-p"], b""),
            (&["log", "-m", "--name-status"], b""),
            (&["log", "-c", "-p"], b""),
            (&["log", "-p", "--first-parent"], b""),
            (&["diff", "HEAD~1", "HEAD"], b""),
        ] {
            assert_eq!(repo.run(args, stdin).unwrap().code, 0, "{args:?}");
            assert_eq!(f.ran(), NOTHING, "{args:?}");
        }
    }

    #[test]
    fn no_setting_changes_what_is_read() {
        let Some(f) = fixture() else { return };
        let root = merged(&f);
        // A link to another project, a renamed file, a stash, and changes that
        // are staged, not staged and new.
        f.history("Merged/inner", "x.txt");
        f.plain(&root, &["add", "inner"]);
        f.plain(&root, &["mv", "notes/a.adoc", "notes/b.adoc"]);
        fs::write(root.join("c.asc"), "= C\n").unwrap();
        f.plain(&root, &["add", "c.asc"]);
        f.plain(&root, &["commit", "-q", "-m", "renamed"]);
        fs::write(root.join("c.asc"), "= Stashed\n").unwrap();
        assert_eq!(f.plain(&root, &["stash", "-q"]).code, 0);
        f.plain(&root, &["mv", "c.asc", "d.asc"]);
        fs::write(root.join("notes/b.adoc"), "= Changed\n").unwrap();
        fs::create_dir(root.join("new")).unwrap();
        fs::write(root.join("new/Ö.txt"), "= Ö\n").unwrap();

        let format = "--format=%x01%H%x1f%an%x1f%aI%x1f%B";
        let log = ["log", "--stdin", "--first-parent", "-m", "--full-diff"];
        let log = [&log[..], &["--no-abbrev", "--raw", "-z", format]].concat();
        let notes = root.join("notes");
        let read = || {
            let mut all = Vec::new();
            for folder in [&root, &notes] {
                let repo = f.git.at(folder).unwrap();
                for (args, stdin) in [
                    (&log[..], &b"main\n"[..]),
                    (&log[..], b"main\n--\nnotes/b.adoc\n"),
                    (&["status", "--porcelain=v2", "-z"], b""),
                    (&["status", "--porcelain=v2"], b""),
                    (&["diff", "--raw", "--no-abbrev", "HEAD~1", "HEAD"], b""),
                    (&["diff", "--raw", "--no-abbrev", "HEAD"], b""),
                    (&["ls-files", "--stage"], b""),
                    (&["ls-tree", "-r", "HEAD"], b""),
                    (&["for-each-ref"], b""),
                ] {
                    let out = repo.run(args, stdin).unwrap();
                    assert_eq!(out.code, 0, "{args:?}");
                    all.push(String::from_utf8(out.stdout).unwrap());
                }
            }
            all
        };
        let expected = read();
        // The first version lists its files, and nothing is left out or renamed.
        assert!(expected[0].contains(" A\0notes/a.adoc\0"));
        assert!(expected[0].contains(" D\0notes/a.adoc\0"));
        assert!(expected[0].contains(" A\0inner\0"));
        assert!(expected[2].contains("? new/Ö.txt\0"));
        assert!(expected[3].contains("? new/Ö.txt\n"));
        assert!(!expected[2].contains("2 R"));
        let groups: [&[(&str, &str)]; 7] = [
            &[
                ("log.showRoot", "false"),
                ("log.follow", "true"),
                ("log.mailmap", "false"),
                ("log.date", "relative"),
                ("log.decorate", "full"),
                ("log.abbrevCommit", "true"),
                ("format.pretty", "oneline"),
            ],
            &[("log.diffMerges", "off")],
            &[
                ("log.diffMerges", "combined"),
                ("diff.renames", "true"),
                ("diff.ignoreSubmodules", "all"),
                ("diff.submodule", "log"),
                ("diff.noPrefix", "true"),
            ],
            &[("diff.renames", "copies"), ("diff.relative", "true")],
            &[("diff.orderFile", "no such file")],
            &[
                ("status.renames", "copies"),
                ("status.relativePaths", "false"),
                ("status.showStash", "true"),
                ("status.showUntrackedFiles", "no"),
                ("status.short", "true"),
                ("status.branch", "true"),
                ("status.displayCommentPrefix", "true"),
            ],
            &[
                ("core.quotePath", "true"),
                ("core.abbrev", "4"),
                ("core.notesRef", "refs/heads/main"),
                ("color.ui", "always"),
                ("color.diff", "always"),
                ("color.status", "always"),
                ("column.ui", "always"),
            ],
        ];
        for group in groups {
            for (key, value) in group {
                assert_eq!(f.plain(&root, &["config", key, value]).code, 0, "{key}");
            }
            assert_eq!(read(), expected, "{group:?}");
            for (key, _) in group {
                f.plain(&root, &["config", "--unset", key]);
            }
        }
    }

    #[test]
    fn a_recorded_file_is_never_marked_as_unchanged() {
        let Some(f) = fixture() else { return };
        let root = f.history("Marked", "a.adoc");
        f.plain(&root, &["config", "core.ignoreStat", "true"]);
        let repo = f.git.at(&root).unwrap();
        fs::write(root.join("a.adoc"), "= Second text\n").unwrap();
        assert!(record(&repo, &["a.adoc"], "Second\n").is_some());
        fs::write(root.join("a.adoc"), "= A third text\n").unwrap();
        let status = repo.run(&["status", "--porcelain", "-z"], b"").unwrap();
        assert_eq!(status.stdout, b" M a.adoc\0");
    }

    #[test]
    fn other_staged_files_and_unusual_names_are_recorded_as_they_are() {
        let Some(f) = fixture() else { return };
        let root = f.history("Names", "a.adoc");
        // Windows refuses `*` in a name.
        let odd: &[&str] = if cfg!(windows) {
            &["-dash.txt", "Översikt 2.adoc", "[b] {c}.ad"]
        } else {
            &["-dash.txt", "Översikt 2.adoc", "[b] {c}.ad", "all *.adoc"]
        };
        for name in odd {
            fs::write(root.join(name), "= Odd\n").unwrap();
        }
        fs::write(root.join("all b.adoc"), "= Not chosen\n").unwrap();
        fs::write(root.join("staged.asc"), "= Staged\n").unwrap();
        f.plain(&root, &["add", "staged.asc"]);
        let repo = f.git.at(&root).unwrap();
        let first = record(&repo, odd, "Odd\n").unwrap();
        let tree = ["ls-tree", "-z", "--name-only", &first];
        let tree = repo.run(&tree, b"").unwrap().stdout;
        let mut names: Vec<_> = tree.split(|b| *b == 0).filter(|n| !n.is_empty()).collect();
        let mut expected: Vec<_> = odd.iter().map(|n| n.as_bytes()).collect();
        expected.push(b"a.adoc");
        names.sort();
        expected.sort();
        assert_eq!(names, expected);
        let status = repo
            .run(&["status", "--porcelain", "-z", "-uall"], b"")
            .unwrap();
        assert_eq!(status.stdout, b"A  staged.asc\0?? all b.adoc\0");

        // A folder and a file change places.
        fs::remove_file(root.join("a.adoc")).unwrap();
        fs::create_dir(root.join("a.adoc")).unwrap();
        fs::write(root.join("a.adoc/part.txt"), "= Part\n").unwrap();
        let second = record(&repo, &["a.adoc", "a.adoc/part.txt"], "Swap\n").unwrap();

        // Somebody else moved the line, so the old value no longer holds.
        let main = "refs/heads/main";
        let zeros = "0".repeat(first.len());
        for old in [&first, &zeros] {
            let args = ["update-ref", "-m", "Version", main, &first, old];
            assert_ne!(repo.run(&args, b"").unwrap().code, 0);
            let now = repo.run(&["rev-parse", main], b"").unwrap().stdout;
            assert_eq!(String::from_utf8(now).unwrap().trim(), second);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_signature_checker_never_runs() {
        let Some(f) = fixture() else { return };
        let root = f.history("Signed", "index.adoc");
        let made = f.plain(&root, &["cat-file", "commit", "HEAD"]).stdout;
        let signed = String::from_utf8(made).unwrap().replacen(
            "\n\n",
            "\ngpgsig -----BEGIN PGP SIGNATURE-----\n x\n -----END PGP SIGNATURE-----\n\n",
            1,
        );
        let file = f.path("made.txt");
        fs::write(&file, signed).unwrap();
        let id = f.plain(
            &root,
            &["hash-object", "-t", "commit", "-w", file.to_str().unwrap()],
        );
        let id = String::from_utf8(id.stdout).unwrap();
        f.plain(&root, &["update-ref", "refs/heads/main", id.trim()]);
        f.plain(&root, &["config", "gpg.program", &f.script("checker", "")]);
        f.plain(&root, &["config", "format.pretty", "%G?"]);
        f.plain(&root, &["--no-pager", "log"]);
        assert_eq!(f.ran(), ["checker"]);
        let repo = f.git.at(&root).unwrap();
        assert_eq!(repo.run(&["log"], b"").unwrap().code, 0);
        assert_eq!(f.ran(), NOTHING);
        // `false` stands in for the checker. Without a `PATH`, the project's
        // own file with that name must not be taken.
        fs::rename(f.script("false", ""), root.join("false")).unwrap();
        let mut vars = vars(&f.path("home"));
        vars.retain(|(key, _)| key != "PATH");
        let git = Git::find_in(Some(&f.git.program), None, vars).unwrap();
        assert_eq!(git.at(&root).unwrap().run(&["log"], b"").unwrap().code, 0);
        assert_eq!(f.ran(), NOTHING);
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_file_is_never_fetched() {
        let Some(mut f) = fixture() else { return };
        let root = f.history("Partial", "text/a.asciidoc");
        let id = f
            .plain(&root, &["rev-parse", "HEAD:text/a.asciidoc"])
            .stdout;
        let id = String::from_utf8(id).unwrap().trim().to_owned();
        fs::remove_file(root.join(".git/objects").join(&id[..2]).join(&id[2..])).unwrap();
        for (key, value) in [
            (
                "remote.origin.url",
                format!("ext::{}", f.script("fetch", "")).as_str(),
            ),
            ("remote.origin.promisor", "true"),
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("protocol.ext.allow", "always"),
        ] {
            f.plain(&root, &["config", key, value]);
        }
        f.plain(&root, &["cat-file", "blob", &id]);
        assert_eq!(f.ran(), ["fetch"]);
        assert_ne!(
            f.git
                .at(&root)
                .unwrap()
                .read(&["cat-file", "blob", &id], b"")
                .unwrap()
                .code,
            0
        );
        assert_eq!(f.ran(), NOTHING);
        // Git before 2.45 doesn't know GIT_NO_LAZY_FETCH.
        f.git.env.retain(|(key, _)| key != "GIT_NO_LAZY_FETCH");
        assert_ne!(
            f.git
                .at(&root)
                .unwrap()
                .read(&["cat-file", "blob", &id], b"")
                .unwrap()
                .code,
            0
        );
        assert_eq!(f.ran(), NOTHING);
    }

    #[cfg(unix)]
    #[test]
    fn settings_in_a_project_file_are_read_again() {
        let Some(f) = fixture() else { return };
        let root = f.history("Shared settings", "a.adoc");
        let shared = root.join("shared.cfg");
        fs::write(&shared, "").unwrap();
        f.plain(&root, &["config", "include.path", "../shared.cfg"]);
        fs::write(root.join(".git/info/attributes"), "*.adoc filter=late\n").unwrap();
        let repo = f.git.at(&root).unwrap();
        let late = f.script("late", "exec cat");
        let late = format!("[filter \"late\"]\n\tclean = {late}\n\tsmudge = {late}\n");
        fs::write(&shared, late).unwrap();
        let show = ["cat-file", "--filters", "HEAD:a.adoc"];
        assert_eq!(repo.run(&show, b"").unwrap().code, 0);
        assert_eq!(repo.read(&show, b"").unwrap().code, 0);
        fs::write(root.join("a.adoc"), "= Changed\n").unwrap();
        assert_eq!(repo.run(&["update-index", "a.adoc"], b"").unwrap().code, 0);
        assert_eq!(f.ran(), NOTHING);
        f.plain(&root, &show);
        assert_eq!(f.ran(), ["late"]);
        fs::write(&shared, "[lfs \"extension.x\"]\n\tclean = x\n").unwrap();
        for error in [repo.run(&show, b""), repo.read(&show, b"")] {
            assert_eq!(error.unwrap_err().to_string(), EXTRA_PROGRAM);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_computer_without_a_path_uses_its_own_programs() {
        let system = value(&environment([], None), "PATH").unwrap().to_owned();
        assert!(env::split_paths(&system).count() > 0);
        assert!(env::split_paths(&system).all(|folder| folder.is_absolute()));
        for path in ["", ".", "bin:"] {
            let env = environment([("PATH".into(), path.into())], None);
            assert_eq!(value(&env, "PATH"), Some(system.as_os_str()), "{path:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_run_is_passed_over() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        fake(
            &second.join("git"),
            "[ \"$1\" = --exec-path ] || echo git version 2.50.1",
        );
        for name in ["git", "git-lfs"] {
            fake(&first.join(name), "exit 1");
            fs::set_permissions(first.join(name), fs::Permissions::from_mode(0o644)).unwrap();
        }
        let path = env::join_paths([&first, &second]).unwrap();
        let git = Git::find_in(None, None, [("PATH".into(), path)]).unwrap();
        assert_eq!(git.program, second.join("git"));
        assert!(!git.has_lfs());
        let named = Git::find(Some(&first.join("git")), None);
        assert_eq!(named.err(), Some(NO_GIT));
    }

    #[cfg(unix)]
    #[test]
    fn settings_that_only_apply_to_another_branch_never_run() {
        let Some(f) = fixture() else { return };
        let root = f.history("Branches", "a.adoc");
        f.plain(&root, &["branch", "other"]);
        let late = format!(
            "[filter \"late\"]\n\tclean = {}\n",
            f.script("late", "exec cat")
        );
        fs::write(root.join(".git/late"), late).unwrap();
        f.plain(&root, &["config", "includeIf.onbranch:other.path", "late"]);
        fs::write(root.join(".git/info/attributes"), "*.adoc filter=late\n").unwrap();
        let repo = f.git.at(&root).unwrap();
        assert_eq!(repo.run(&["switch", "other"], b"").unwrap().code, 0);
        fs::write(root.join("a.adoc"), "= Changed\n").unwrap();
        assert_eq!(repo.run(&["update-index", "a.adoc"], b"").unwrap().code, 0);
        assert_eq!(f.ran(), NOTHING);
        fs::write(root.join("a.adoc"), "= Again\n").unwrap();
        f.plain(&root, &["add", "a.adoc"]);
        assert_eq!(f.ran(), ["late"]);
    }

    #[test]
    fn an_older_git_waits_for_the_disk_too() {
        let setting = Some(("core.fsyncObjectFiles", "true"));
        assert_eq!(to_disk_before((2, 35)), setting);
        assert_eq!(to_disk_before((2, 36)), None);
        assert_eq!(to_disk_before((3, 0)), None);
    }

    /// Git 2.54 and later also start hooks that settings name.
    #[cfg(unix)]
    #[test]
    fn hooks_named_by_settings_never_run() {
        let Some(f) = fixture() else { return };
        if f.git.version < (2, 54) {
            eprintln!("Skipped: needs Git 2.54 or later, which takes hooks from settings");
            return;
        }
        let root = f.history("Planted", "parts/a.adoc");
        let events = [
            "pre-commit",
            "commit-msg",
            "prepare-commit-msg",
            "post-commit",
            "post-checkout",
            "post-index-change",
            "reference-transaction",
        ];
        for event in events {
            // One has dots in its name, and one has no name.
            for name in [&format!("my.{event}"), ""] {
                let script = f.script(event, "");
                f.plain(&root, &["config", &format!("hook.{name}.command"), &script]);
                let key = format!("hook.{name}.event");
                f.plain(&root, &["config", "--add", &key, event]);
                f.plain(&root, &["config", &format!("hook.{name}.enabled"), "true"]);
            }
            f.plain(&root, &["config", &format!("hook.{event}.jobs"), "2"]);
        }
        // Each of them runs with plain commands, also without a hooks folder.
        f.plain(&root, &["config", "core.hooksPath", NOWHERE]);
        let change = |text: &str| fs::write(root.join("parts/a.adoc"), text).unwrap();
        change("= Two\n");
        for args in [
            &["add", "."][..],
            &["commit", "-q", "-m", "two"],
            &["switch", "-q", "-c", "other"],
            &["switch", "-q", "main"],
        ] {
            assert_eq!(f.plain(&root, args).code, 0, "{args:?}");
        }
        let mut all = events.to_vec();
        all.sort();
        assert_eq!(f.ran(), all);

        let repo = f.git.at(&root).unwrap().recording();
        change("= Three\n");
        assert!(record(&repo, &["parts/a.adoc"], "Three\n").is_some());
        for args in [&["switch", "other"][..], &["status"], &["log"]] {
            assert_eq!(repo.run(args, b"").unwrap().code, 0, "{args:?}");
            assert_eq!(repo.read(args, b"").unwrap().code, 0, "{args:?}");
        }
        assert_eq!(f.ran(), NOTHING);

        // Git stops when a hook has the name of an event, whoever starts it.
        let own = "post-index-change";
        for (key, value) in [("command", f.script(own, "").as_str()), ("event", own)] {
            f.plain(&root, &["config", &format!("hook.{own}.{key}"), value]);
        }
        change("= Four\n");
        assert_ne!(f.plain(&root, &["add", "."]).code, 0);
        f.ran();
        change("= Fifth\n");
        let out = repo.run(&["update-index", "parts/a.adoc"], b"").unwrap();
        assert_ne!(out.code, 0);
        assert_eq!(f.ran(), NOTHING);
    }

    #[test]
    fn only_known_commands_run() {
        let Some(f) = fixture() else { return };
        let root = f.history("Lines", "a.adoc");
        let repo = f.git.at(&root).unwrap();
        for args in [
            &["add", "a.adoc"][..],
            &["commit", "--allow-empty", "-m", "x"],
            &["show"],
            &["lfs", "version"],
            &["-c", "core.fsmonitor=x", "status"],
            &["--version"],
            &[],
            &["status", "-v"],
            &["status", "-uall", "--verbose"],
            &["cat-file", "--textconv", "HEAD:a.adoc"],
            &["cat-file", "--textc", "HEAD:a.adoc"],
            &["status", "--verb"],
            &["status", "-sv"],
            &["status", "-vuall"],
            &["switch", "--merg", "main"],
            &["switch", "-qm", "main"],
            &["switch", "--confl=diff3", "main"],
            &["log", "--remerge-diff"],
            &["log", "--remerge"],
            &["log", "--diff-merges=remerge"],
            &["log", "--dd"],
            &["switch", "-m", "main"],
            &["switch", "--merge", "main"],
            &["switch", "--conflict=diff3", "main"],
            &["switch", "--recurse-submodules", "main"],
        ] {
            let error = repo.run(args, b"").err().map(|e| e.to_string());
            assert_eq!(error.as_deref(), Some(FAILED), "{args:?}");
            assert!(repo.read(args, b"").is_err(), "{args:?}");
        }
        // A letter in the value of a joined option isn't an option.
        for args in [
            &["status", "-suall"][..],
            &["switch", "-qcmain-2"],
            &["switch", "main"],
        ] {
            assert_eq!(repo.run(args, b"").unwrap().code, 0, "{args:?}");
        }
        // The name of a file is never taken for an option.
        assert_eq!(repo.run(&["status", "--", "-v"], b"").unwrap().code, 0);
    }

    #[test]
    fn every_program_setting_is_switched_off() {
        let names = [
            "core.bare",
            "filter.clean",
            "filter..clean",
            "filter.a=b.c.process",
            "filter.a=b.c.clean",
            "filter.lfs.clean",
            "hook.jobs",
            "hook.my.own.event",
        ]
        .map(str::to_owned);
        let text = |lfs| -> Vec<String> {
            overrides(&names, lfs)
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect()
        };
        assert_eq!(
            text(false),
            [
                "filter.lfs.clean=",
                "filter.lfs.smudge=",
                "filter.lfs.process=",
                "filter.lfs.required=false",
                "filter..clean=",
                "filter..smudge=",
                "filter..process=",
                "filter..required=false",
                "filter.a=b.c.clean=",
                "filter.a=b.c.smudge=",
                "filter.a=b.c.process=",
                "filter.a=b.c.required=false",
                "hook.my.own.event=",
                "hook.my.own.enabled=false",
            ]
        );
        assert_eq!(
            text(true)[..4],
            [
                "filter.lfs.clean=git-lfs clean -- %f",
                "filter.lfs.smudge=git-lfs smudge -- %f",
                "filter.lfs.process=git-lfs filter-process",
                "filter.lfs.required=true",
            ]
        );
        assert!(
            overrides(&[], false)
                .iter()
                .all(|(key, _)| key.starts_with("filter.lfs."))
        );
    }

    #[test]
    fn an_extra_lfs_program_is_refused() {
        let Some(f) = fixture() else { return };
        for (n, key) in [
            "lfs.extension.pack.clean",
            "lfs.Extension.pack.clean",
            "lfs.customtransfer.own.path",
            "lfs.standalonetransferagent",
            "lfs.https://example.com/files.standaloneTransferAgent",
        ]
        .iter()
        .enumerate()
        {
            let root = f.history(&format!("p{n}"), "docs/index.adoc");
            assert!(f.git.at(&root).is_ok());
            f.plain(&root, &["config", key, "x"]);
            let error = f.git.at(&root).err().expect(key);
            assert_eq!(error.to_string(), EXTRA_PROGRAM, "{key}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn large_files_use_the_standard_program_and_old_ones_none() {
        let Some(f) = fixture() else { return };
        let root = f.history("Pictures", "img/a.txt");
        let own = f.script("own", "exec cat");
        for key in ["clean", "smudge", "process"] {
            f.plain(&root, &["config", &format!("filter.lfs.{key}"), &own]);
        }
        fs::create_dir(f.path("bin")).unwrap();
        let standard = f.script("git-lfs", "exit 1");
        fs::rename(standard, f.path("bin/git-lfs")).unwrap();
        let mut vars = vars(&f.path("home"));
        let path = env::var_os("PATH").unwrap();
        let folders = std::iter::once(f.path("bin")).chain(env::split_paths(&path));
        vars.retain(|(key, _)| key != "PATH");
        vars.push(("PATH".into(), env::join_paths(folders).unwrap()));
        let mut git = Git::find_in(None, None, vars).unwrap();
        assert!(git.has_lfs());
        // A Git that brings its own Git LFS would start that one first.
        set(&mut git.env, "GIT_EXEC_PATH", f.path("bin"));
        fs::write(root.join(".git/info/attributes"), "*.txt filter=lfs\n").unwrap();
        let repo = git.at(&root).unwrap();
        // The stand-in always fails, and then nothing may be recorded.
        fs::write(root.join("img/a.txt"), "new picture\n").unwrap();
        assert_ne!(
            repo.run(&["update-index", "img/a.txt"], b"").unwrap().code,
            0
        );
        assert_eq!(f.ran(), ["git-lfs"]);
        let old = repo
            .read(&["cat-file", "--filters", "HEAD:img/a.txt"], b"")
            .unwrap();
        assert_eq!(
            (old.code, old.stdout),
            (0, b"= Pumps\n\nOld text.\n".to_vec())
        );
        assert_eq!(f.ran(), NOTHING);
    }

    #[test]
    fn a_folder_without_a_history_works() {
        let Some(f) = fixture() else { return };
        let root = f.path("Fresh");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.txt"), "= A\n").unwrap();
        let repo = f.git.at(&root).unwrap().recording();
        assert_eq!(repo.limit, RECORD);
        assert_ne!(repo.run(&["rev-parse", "--git-dir"], b"").unwrap().code, 0);
        for args in [
            &["init", "-q", "-b", "main", "--template="][..],
            &["config", "core.autocrlf", "false"],
        ] {
            assert_eq!(repo.run(args, b"").unwrap().code, 0, "{args:?}");
        }
        assert!(record(&repo, &["a.txt"], "First\n").is_some());
        let out = repo.run(&["log", "--format=%an|%ae|%s"], b"").unwrap();
        assert_eq!(out.stdout, "Åsa Öberg||First\n".as_bytes());
        assert_eq!(
            repo.run(&["check-ignore", "-q", "a.txt"], b"")
                .unwrap()
                .code,
            1
        );
        assert!(f.git.at(&f.path("gone")).is_err());
    }

    #[test]
    fn variables_from_the_shell_are_dropped() {
        let Some(f) = fixture() else { return };
        let root = f.history("Here", "a.adoc");
        let other = f.history("Elsewhere", "b.asc");
        let mut vars = vars(&f.path("home"));
        for (key, value) in [
            ("GIT_DIR", other.join(".git")),
            ("GIT_WORK_TREE", other.clone()),
            ("GIT_CONFIG_PARAMETERS", "'core.bare=true'".into()),
            ("GIT_EXEC_PATH", other.clone()),
        ] {
            vars.push((key.into(), value.into()));
        }
        let git = Git::find_in(None, None, vars).unwrap();
        let out = git.at(&root).unwrap().run(&["ls-files"], b"").unwrap();
        assert_eq!(out.stdout, b"a.adoc\n");
    }

    #[test]
    fn programs_are_never_looked_up_in_the_project() {
        let keep = if cfg!(windows) {
            r"C:\tools"
        } else {
            "/usr/bin"
        };
        let path = env::join_paths(["", ".", "bin", keep]).unwrap();
        let env = environment([("PATH".into(), path)], None);
        assert_eq!(value(&env, "PATH").unwrap(), keep);
    }

    #[test]
    fn a_git_named_on_the_command_line_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        for name in [dir.path().join("gone"), "no-such-git-program".into()] {
            assert_eq!(Git::find(Some(&name), None).err(), Some(NO_GIT));
        }
    }

    #[cfg(unix)]
    fn fake(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_runtime_git_wins_over_path() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("Editor runtime");
        let program = runtime.join("git/bin/git");
        fake(
            &program,
            r#"[ "$1" = --version ] && echo "git version 2.56.1" && exit
[ "$1" = --exec-path ] && echo "$GIT_EXEC_PATH" && exit
printf '%s\n' "$GIT_EXEC_PATH" "$GIT_CONFIG_SYSTEM" "$GIT_ALLOW_PROTOCOL" "$*""#,
        );
        let git = Git::find(None, Some(&runtime)).unwrap();
        assert_eq!(git.program, program);
        assert!(!git.has_lfs());
        let root = runtime.join("git");
        let out = git.at(&root).unwrap().run(&["status"], b"").unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!(
                "{0}/libexec/git-core\n{0}/etc/gitconfig\n\n--no-pager --no-optional-locks --literal-pathspecs status --ignore-submodules=all\n",
                root.display()
            )
        );
        fake(&root.join("libexec/git-core/git-lfs"), "");
        assert!(Git::find(None, Some(&runtime)).unwrap().has_lfs());
        // One named on the command line wins over both.
        let named = dir.path().join("other/git");
        fake(&named, "echo git version 2.31.0");
        let git = Git::find(Some(&named), Some(&runtime)).unwrap();
        assert_eq!(git.program, named);
        assert_eq!(value(&git.env, "GIT_CONFIG_SYSTEM"), None);
    }

    #[test]
    fn the_runtime_layout_follows_the_platform() {
        let root = Path::new("runtime");
        let mac = Bundled::new(root, false);
        assert_eq!(mac.program, root.join("git/bin/git"));
        assert_eq!(mac.exec, root.join("git/libexec/git-core"));
        assert_eq!(mac.system, Some(root.join("git/etc/gitconfig")));
        assert!(mac.path.is_empty());
        let windows = Bundled::new(root, true);
        assert_eq!(windows.program, root.join("git/cmd/git.exe"));
        assert_eq!(windows.exec, root.join("git/ucrt64/libexec/git-core"));
        assert_eq!(windows.system, None);
        assert_eq!(
            windows.path,
            [root.join("git/ucrt64/bin"), root.join("git/usr/bin")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_old_git_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for (n, (text, expected)) in [
            ("echo git version 2.30.9", Some(OLD_GIT)),
            ("echo git version 1.99", Some(OLD_GIT)),
            ("echo git version 2.31.0.windows.1", None),
            ("echo git version 3.0.0-rc1", None),
            ("echo something else", Some(NO_GIT)),
            ("exit 1", Some(NO_GIT)),
        ]
        .into_iter()
        .enumerate()
        {
            let program = dir.path().join(format!("git{n}"));
            fake(&program, text);
            assert_eq!(Git::find(Some(&program), None).err(), expected, "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_call_that_takes_too_long_stops_with_everything_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("git");
        // The first child ends when asked. Its own child ignores that.
        fake(
            &program,
            r#"[ "$1" = --version ] && echo "git version 2.50.0" && exit
[ "$1" = --exec-path ] && exit
sh -c 'trap "" TERM; echo $$ > inner; while :; do sleep 0.05; done' &
trap 'echo > tidied; exit 1' TERM
while :; do sleep 0.05; done"#,
        );
        let git = Git::find(Some(&program), None).unwrap();
        let start = Instant::now();
        let repo = Repo {
            limit: Duration::from_secs(2),
            ..git.repo(dir.path())
        };
        let error = repo.run(&["status"], b"").unwrap_err();
        assert_eq!(error.to_string(), TOO_LONG);
        assert!(start.elapsed() < Duration::from_secs(20));
        assert!(dir.path().join("tidied").is_file());
        let inner = fs::read_to_string(dir.path().join("inner")).unwrap();
        let alive = || {
            let mut cmd = Command::new("/bin/kill");
            cmd.args(["-0", inner.trim()]).stderr(Stdio::null());
            cmd.status().unwrap().success()
        };
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !alive()
        });
        assert!(gone);
    }

    #[test]
    fn a_filter_whose_name_cannot_be_passed_on_is_refused() {
        let Some(f) = fixture() else { return };
        for (section, refused) in [("filter", true), ("branch", false)] {
            let root = f.history(section, "a.adoc");
            let path = root.join(".git/config");
            let mut text = fs::read(&path).unwrap();
            text.extend(format!("[{section} \"").bytes());
            text.extend(b"\xe5\"]\n\tclean = x\n");
            fs::write(path, text).unwrap();
            let error = f.git.at(&root).err().map(|e| e.to_string());
            assert_eq!(
                error,
                refused.then(|| EXTRA_PROGRAM.to_owned()),
                "{section}"
            );
        }
    }

    #[test]
    fn large_input_and_output_pass_through() {
        let Some(f) = fixture() else { return };
        let root = f.history("Large", "a.adoc");
        let repo = f.git.at(&root).unwrap();
        // More than any pipe holds, in both directions at once.
        let ask = "HEAD:a.adoc\n".repeat(10_000);
        let out = repo.run(&["cat-file", "--batch"], ask.as_bytes()).unwrap();
        assert_eq!(out.code, 0);
        assert!(out.stdout.len() > ask.len());
    }

    #[test]
    fn messages_have_swedish_entries() {
        let swedish = include_str!("../../../assets/sv.tsv");
        for text in [NO_GIT, OLD_GIT, EXTRA_PROGRAM, FAILED, TOO_LONG] {
            let entry = format!("{text}\t");
            assert_eq!(
                swedish.lines().filter(|l| l.starts_with(&entry)).count(),
                1,
                "{text}"
            );
        }
    }
}
