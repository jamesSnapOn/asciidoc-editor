# Versions on This Computer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A writer who has never used Git can keep versions of any local project, see a document's timeline, compare two versions as rendered pages, and restore an earlier one.

**Architecture:** The project service gets a `versions` module, the only code that runs Git. It answers in the app's own terms over the existing loopback HTTP server and shares one queue with saving. The editor gets an optional `Versions` port beside `Reader` and `Writer`, a **Versions** tab in the side panel, and a separate comparison component that draws two read-only pages with `src/page_view.rs`. Matching runs in the editor, in pure Rust. The desktop packages carry `dugite-native`.

**Tech Stack:** Rust, Leptos 0.8 (CSR, WASM), hyper (service), Tauri 2, Git 2.56.1 from dugite-native, Python `unittest`, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-25-versioning-design.md`. This plan is stage 1, **Versions on this computer**. Sign-in, backup and the shared-text question are stages 2 and 3.

## Global Constraints

- The user makes all commits. Never run `git commit`, `git add`, `git push`, `git stash`, `git reset` or `git switch` in this repository. Each task ends with its checks passing and the changes left in the working tree. Tests run Git only in temporary folders they create.
- Follow AGENTS.md. Fixtures are synthetic and vary folders, extensions and structure. Never use the private sample project.
- The writer never meets a Git word, also in errors: commit, branch, push, pull, merge, rebase, checkout, repository, HEAD, index, hash, or a commit number.
- Nothing the writer has saved is lost, overwritten or rewritten without being asked. History is never rewritten.
- History never starts in an existing folder without the writer's click.
- Opening a project never changes `.asciidoc-editor.json`.
- The writer's name and email go in the per-user `settings.json`, never in the project file. The computer's Git settings are never changed.
- Only `service/src/versions/git.rs` starts Git.
- Core browser checks need only Node.js, Chrome, Playwright and this repository's builds. Anything with Git uses `available("git", ["--version"])` and prints a line that starts with `Skipped`.
- Every new text is in English and Swedish (`assets/sv.tsv`: English, tab, Swedish, same number of `{}`).
- `cargo fmt --check` already fails on existing code. Format only new files and the lines you change.
- Add no Rust dependency to the editor or the service.
- `App` in `src/app.rs` only creates and places the new components. Their state and logic live in their own modules.
- Trunk is at `target/local-tools/trunk` when it isn't on `PATH`.

## Agreed look

The project owner chose layout A for the timeline and the comparison on 2026-12-26.

- **Side panel:** a tab switch at the top, **Edit** (today's Outline and Properties) and **Versions**. **Edit** is selected at start.
- **Versions tab:** the document's title, **Show the whole project**, and a dotted timeline with **Now** first. The selected version shows **Compare with now** and **Restore…**, the second only when versions are on. The footer says **On this computer only**.
- **Toolbar:** **Save to project**, the download icon, then the primary button **Save version…**. It's hidden unless versions are on.
- **Comparison:** replaces the page area. The side panel stays, with a list of the changes under the timeline. Above: **Compare versions**, **Only changed sections**, **Restore…**, **Close**. Below: **Change 1 of 6**, what changed, **Previous**, **Next**, and **2 changes don't affect the page**.
- **Sides:** the older version is always on the left. Each page's header is a toggle button with the version's note and time. The pressed side is the one that the next click in the timeline replaces. The left side is pressed at start.
- **Marks:** see Task 11 for exact values. Never red and green.
- **Save version** and **Restore** are centred `<dialog>`s in the style of `.folder-dialog`. Turning on versions is a form in the panel.

### Fixed texts

| English | Swedish |
| --- | --- |
| Versions | Versioner |
| Edit | Redigera |
| Now | Nu |
| Show the whole project | Visa hela projektet |
| Keep a history of this project so you can compare and restore earlier versions. | Spara projektets historik så att du kan jämföra och återställa tidigare versioner. |
| Start keeping versions | Börja spara versioner |
| Use it on this computer only | Använd den bara på den här datorn |
| Go back to the project's own versions | Gå tillbaka till projektets egna versioner |
| On this computer only | Bara på den här datorn |
| Save version… / Save version | Spara version… / Spara version |
| What changed? | Vad har ändrats? |
| Included in this version | Ingår i den här versionen |
| Nothing has changed since the last version. | Ingenting har ändrats sedan den senaste versionen. |
| Also changed {} other documents | Ändrade även {} andra dokument |
| First version | Första versionen |
| Before restoring | Före återställning |
| Restored “{}” | Återställde ”{}” |
| Compare versions | Jämför versioner |
| Compare with now | Jämför med nu |
| Only changed sections | Bara ändrade avsnitt |
| Not in this version | Finns inte i den här versionen |
| Removed / Added | Borttaget / Tillagt |
| Picture replaced | Utbytt bild |
| Formatting changed | Ändrad formatering |
| Change {} of {} | Ändring {} av {} |
| {} changes don't affect the page | {} ändringar påverkar inte sidan |
| Restore… / Restore | Återställ… / Återställ |
| These files go back to how they were | De här filerna återställs |
| Your current text is saved as a version first. | Din nuvarande text sparas först som en version. |

## Decisions that later stages depend on

- `versions.backup` is **not** written in stage 1, also after **Use it on this computer only**. Stage 2 asks when the field is missing.
- `versions.sharedText` is neither read nor written. `ProjectConfig` keeps unknown fields, so stage 3 adds it.
- Every function that reads or adds versions takes a `&Line`, the line of versions to work on.
- The app marks its own versions with a last line in the message, `AsciiDoc-Editor-Kind: first`, `before-restoring` or `restored`. The timeline translates the note only when this line is there.

## Verified on 2026-12-26

Tried with Git 2.50.1 in throwaway folders. Build on these results.

- `commit --only --pathspec-from-file=- --pathspec-file-nul` after `add --intent-to-add` works for the first version, for deleted files and for names with `*`. A file that another tool staged but the writer unticked stays staged and changed.
- With the settings in Task 2, no hook, file monitor, filter, text converter, diff program or signing program from the project ran. Without them, the hook, file monitor, filter and text converter ran. The diff and signing programs weren't seen running in that comparison, so the test in Task 2 must first show that its own setup starts them.
- Settings passed through `GIT_CONFIG_COUNT` reach filters with `=` and `.` in their names. `-c` doesn't.
- With `core.autocrlf=true` on the computer, an LF file comes back as CRLF. With `core.autocrlf=false` in the project's own history it comes back unchanged.
- `core.worktree` in a project can point Git at another folder. `rev-parse --show-toplevel` shows it.
- `check-ignore` fails under `--literal-pathspecs`. Run it without.
- An existing `.git/index.lock` makes saving fail with exit code 128.

**Not verified:** nobody has unpacked dugite-native for this plan. Its layout comes from its build scripts and from GitHub Desktop's code. Task 14 starts by checking it. LFS wasn't tried, because Git LFS isn't installed on the computer where the plan was written.

## Review Focus

1. **A locked or interrupted history.** The app or another program stopped in the middle, and a lock file is left. The writer sees a plain sentence, no file is lost, and a lock the app itself left is cleared. Test: Task 3 `a_lock_left_by_the_app_is_cleared`, `a_lock_from_another_program_is_respected`.
2. **A Windows computer that converts line endings.** Saving and restoring never change a file's line endings. Test: Task 3 `line_endings_survive_a_computer_that_converts_them`, Task 5 `restoring_keeps_the_line_endings_in_the_folder`.
3. **Files that change or vanish while a dialog is open.** A ticked file that is gone or back to its old text doesn't stop the rest from being saved. Test: Task 3 `files_that_settle_before_saving_are_skipped`.
4. **Unusual names:** `Översikt 2.adoc`, `a [b] * {c}.txt`, a leading `-`, and macOS names with combining accents. They are listed, saved, compared and restored. Test: Task 3 `unusual_names_are_saved`, Task 4 `test_old_pictures_with_unusual_names`.
5. **A long document rewritten from start to end.** Comparing stays responsive and never pairs unrelated paragraphs. Test: Task 10 `a_rewritten_long_document_is_matched_quickly`.

---

## File Structure

| File | Responsibility |
| --- | --- |
| `src/versions/model.rs` (new) | Types that the editor and the service exchange. Pure. Shared through `#[path]`. |
| `src/versions/diff.rs` (new) | Match two sequences. Pure. Shared through `#[path]`. |
| `src/versions/mod.rs` (new) | The `Versions` port and the `Session` that the panel, dialogs and comparison share. |
| `src/versions/panel.rs` (new) | The **Versions** tab: turning on, timeline, changes. |
| `src/versions/save.rs`, `src/versions/restore.rs` (new) | The two dialogs. |
| `src/versions/assemble.rs` (new) | Assemble a document at a version or now, and list its files. |
| `src/compare/mod.rs` (new) | The comparison component. |
| `src/compare/matching.rs` (new) | Match blocks, then words. Pure. |
| `src/compare/blocks.rs`, `marks.rs`, `scroll.rs` (new) | Read blocks from a page, mark them, scroll the pages together. |
| `src/compare/effects.rs` (new) | Count changes that don't show on the page. |
| `assets/versions.css`, `assets/compare-page.css` (new) | Panel, dialogs and comparison frame. Marks inside the two pages. |
| `service/src/versions/git.rs` (new) | Find Git and run it safely. |
| `service/src/versions/mod.rs` (new) | Status, start, save, list, read, restore. |
| `service/src/versions/sections.rs` (new) | Titles and changed section titles of a document. |
| `service/src/versions/uses.rs` (new) | Which documents use a file. |
| `service/src/versions/api.rs` (new) | The `/api/versions` routes. |
| `tools/review/src/git.rs` (new) | Stage the pinned Git for a package. |
| `assets/git/` (new) | Licence texts and the offer of source. |
| `tests/test_versions.py`, `tests/compatibility/versions-workflows.mjs` (new) | HTTP checks and browser checks. |

---

### Task 1: Shared types, matching and settings

**Files:**
- Create: `src/versions/model.rs`, `src/versions/diff.rs`, `src/versions/mod.rs` (only the two `mod` lines for now), `service/src/versions/mod.rs` (the same two files through `#[path = "../../../src/versions/…"]`)
- Modify: `src/lib.rs` and `service/src/lib.rs` (`mod versions;`), `src/project_config.rs`, `src/user_settings.rs`

**Interfaces:**
- Produces in `model.rs`, all `Serialize + Deserialize + Clone + Debug + PartialEq`, camelCase:

```rust
#[serde(tag = "state")]
pub enum Availability {
    NoGit { message: String },
    Off { project_name: String },
    Found { connection: Option<String> },
    On,
    Paused { message: String, can_return: bool },
}
pub struct Status { pub availability: Availability, pub writer: Option<Writer>, pub changes: Vec<Change> }
pub enum FileKind { Text, Picture, Other }
pub enum What { Added, Changed, Removed }
pub struct Change { pub path: String, pub kind: FileKind, pub what: What, pub title: Option<String>, pub sections: Vec<String> }
pub enum VersionKind { Saved, First, BeforeRestoring, Restored }
pub struct Version { pub id: String, pub note: String, pub kind: VersionKind, pub author: String, pub time: String, pub files: usize, pub other_documents: usize }
pub struct Page { pub versions: Vec<Version>, pub more: bool }
pub struct Uses { pub documents: Vec<String>, pub possibly_more: bool }
pub struct RestoredFile { pub path: String, pub previous: Option<String>, pub revision: String, pub source: Option<String> }
pub struct Restored { pub version: Version, pub files: Vec<RestoredFile> }
```

- Produces in `diff.rs`: `pub fn matches<T: Eq + Hash>(old: &[T], new: &[T]) -> Vec<(usize, usize)>`, increasing in both.
- Produces in `user_settings.rs`: `pub struct Writer { pub name: String, pub email: String }`, `UserSettings.writer: Option<Writer>` (left out when `None`), `Writer::is_valid(&self) -> bool`.
- Produces in `project_config.rs`: `ProjectConfig.name: Option<String>`, `ProjectConfig.versions_branch: Option<String>`.

- [ ] **Step 1: Write the failing tests** in the four files

```rust
// diff.rs
assert_eq!(matches(&["a", "b", "c"], &["a", "x", "c"]), [(0, 0), (2, 2)]);
assert_eq!(matches(&["a", "b"], &["b", "a", "b"]), [(0, 1), (1, 2)]);
assert_eq!(matches::<&str>(&[], &["a"]), []);
// 20,000 different items on each side finish in under a second and match nothing.

// project_config.rs: names_and_versions_are_kept
let text = r#"{"version":1,"document":"b/main.asc","name":"Field guide","versions":{"branch":"main","sharedText":"ask"}}"#;
let config = parse(text).unwrap();
assert_eq!(config.name.as_deref(), Some("Field guide"));
assert_eq!(config.versions_branch.as_deref(), Some("main"));
assert!(config.to_json().contains(r#""sharedText": "ask""#));
assert!(!ProjectConfig::new("a.adoc".into()).to_json().contains("versions"));
assert!(parse(r#"{"version":1,"document":"a.adoc","versions":"main"}"#).is_err());

// user_settings.rs: the_writer_is_optional_and_checked
assert_eq!(parse(r#"{"version":1}"#).unwrap().writer, None);
let writer = |name: &str, email: &str| Writer { name: name.into(), email: email.into() };
assert!(writer("Kim Berg", "").is_valid());
assert!(!writer("  ", "kim@example.com").is_valid());
assert!(!writer("<>", "").is_valid());
assert!(!writer("Kim\nBerg", "").is_valid());
```

- [ ] **Step 2: Run them.** `cargo test --locked versions:: project_config user_settings`. Expected: FAIL, names not found.
- [ ] **Step 3: Implement.** `matches`: drop the common start and end. Then anchor on items that occur once on both sides, keeping the longest increasing run (patience), and recurse between anchors. Between anchors use a longest-common-subsequence table when `old * new <= 1_000_000`; otherwise match nothing there. A name is valid when it has one line and at least one character that isn't a space, a control character, or one of `.,:;<>"\'`, which Git strips.
- [ ] **Step 4: Run the same command, and** `cargo test --locked --manifest-path service/Cargo.toml`. Expected: PASS.

### Task 2: Find and run Git safely

**Files:**
- Create: `service/src/versions/git.rs`
- Modify: `service/src/config.rs` (`--git`, `desktop_base`), `service/src/versions/mod.rs`

**Interfaces:**
- Produces:

```rust
pub(crate) struct Git { /* program, env, lfs: bool */ }
pub(crate) struct Output { pub code: i32, pub stdout: Vec<u8> }
impl Git {
    pub fn find(named: Option<&Path>, runtime: Option<&Path>) -> Result<Git, &'static str>;
    pub fn has_lfs(&self) -> bool;
    pub fn at<'a>(&'a self, folder: &Path) -> anyhow::Result<Repo<'a>>;
}
impl Repo<'_> {
    pub fn run(&self, args: &[&str], stdin: &[u8]) -> anyhow::Result<Output>;
    /// The same with LFS off too, for reading old files.
    pub fn read(&self, args: &[&str], stdin: &[u8]) -> anyhow::Result<Output>;
}
```

- `Config.git: Option<PathBuf>` (`--git`, "Git program for versions. Defaults to the one on PATH."), and `Config.versions: bool` (`#[arg(skip)]`): true for a project folder, false in `file()`.

**What `find` tries, in order:** `--git`, which must exist; then `<runtime>/git`; then `git` on `PATH`. For `<runtime>/git`:

| | macOS | Windows |
| --- | --- | --- |
| Program | `bin/git` | `cmd\git.exe` |
| `GIT_EXEC_PATH` | `libexec/git-core` | `ucrt64\libexec\git-core` |
| `GIT_CONFIG_SYSTEM` | `etc/gitconfig` | not set |
| Added first on `PATH` | nothing | `ucrt64\bin`, `usr\bin` |

Versions need Git 2.31 or later, for `GIT_CONFIG_COUNT`. The two reasons are **Versions need Git. Install it, then start the editor again.** and **Versions need a newer Git. Install version 2.31 or later, then start the editor again.** These two and the Git LFS message in Task 3 are the only texts that name Git. They tell someone who runs the editor from a checkout what to install. A complete package never shows them.

**On every call:**

- Start from the environment without any variable whose name starts with `GIT_`. Then set `GIT_TERMINAL_PROMPT=0`, `GIT_EDITOR=:`, `GIT_ASKPASS=`, `SSH_ASKPASS=`, `GIT_NO_REPLACE_OBJECTS=1`, `GIT_NO_LAZY_FETCH=1`, `LC_ALL=C`.
- Global arguments: `--no-pager --literal-pathspecs --no-optional-locks`. Leave `--literal-pathspecs` out for `check-ignore`.
- Pass these through `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_n` and `GIT_CONFIG_VALUE_n`: `core.hooksPath` = the system's null device, `core.fsmonitor=false`, `core.sshCommand=false`, `core.askPass=`, `core.quotePath=false`, `core.longPaths=true`, `core.safecrlf=false`, `credential.helper=`, `commit.gpgSign=false`, `log.showSignature=false`, `diff.external=`, `protocol.allow=never`, `submodule.recurse=false`, `gc.autoDetach=false`, `safe.directory=*`. The last one lets a project on a shared drive work. The writer has already trusted the folder.
- `at` lists every `filter.*` key once with `config --null --name-only --get-regexp ^filter\.`. For each name other than `lfs`, it adds `clean`, `smudge` and `process` as empty and `required=false`. For `lfs` it sets the standard commands (`git-lfs clean -- %f`, `git-lfs smudge -- %f`, `git-lfs filter-process`, `required=true`) when Git LFS is there, and empties them when it isn't or in `read`.
- `at` refuses a project whose settings contain `lfs.extension.*`, `lfs.customtransfer.*` or any `*.standalonetransferagent`: **This project's history uses an extra program that the editor doesn't run.**
- Use `--no-ext-diff --no-textconv` with every `log` and `diff`.
- On Windows start Git without a console window (`CREATE_NO_WINDOW`, `0x08000000`).
- Stop a call after 60 seconds, or 10 minutes for the ones that record or restore. Read output while writing input, so a full pipe can't block.
- Write what Git printed on standard error to the service's own standard error only.

- [ ] **Step 1: Write the failing tests** in `git.rs`. Each one that needs Git returns early with `eprintln!("Skipped: needs git")` when `find(None, None)` fails.

```rust
fn programs_named_by_a_project_never_run()
// A temporary project whose own settings name a script as hook, file monitor,
// filter `a=b.c` with `required`, text converter, diff program and signer.
// Each script adds a line to log.txt. Status, a recorded version, `log` and
// `read` succeed, and log.txt doesn't exist. A plain Git call first proves that each script can run.
fn a_runtime_git_wins_over_path()       // fake runtime/git/bin/git; `find(None, Some(rt))` picks it
fn a_git_named_on_the_command_line_must_exist()
fn variables_from_the_shell_are_dropped() // GIT_DIR pointing elsewhere has no effect
fn an_extra_lfs_program_is_refused()
```

- [ ] **Step 2: Run** `cargo test --locked --manifest-path service/Cargo.toml versions::git`. Expected: FAIL, names not found.
- [ ] **Step 3: Implement** `git.rs` and the two `Config` fields. `prepare` never fails because Git is missing.
- [ ] **Step 4: Run the same command.** Expected: PASS.

### Task 3: Start, status and save

**Files:**
- Modify: `service/src/versions/mod.rs`
- Create: `service/src/versions/sections.rs`

**Interfaces:**
- Consumes: `Git`, `Repo`, Task 1 types, `workspace::write_config`, `config::discovered_config`.
- Produces:

```rust
pub(crate) struct Line(String);
/// A sentence for the writer. Never contains a Git word.
pub(crate) struct Problem(pub u16, pub String);
pub(crate) struct Versions { /* git: Result<Git, &'static str>, root: PathBuf */ }
impl Versions {
    pub fn new(cfg: &Config) -> Self;
    pub fn status(&self) -> Result<Status, Problem>;               // `writer` is None here
    pub fn line(&self) -> Result<Line, Problem>;                   // Err unless On
    pub fn start(&self, name: &str, document: &str, writer: &Writer) -> Result<Version, Problem>;
    pub fn adopt(&self, document: &str) -> Result<(), Problem>;    // Use it on this computer only
    pub fn go_back(&self) -> Result<(), Problem>;
    pub fn save(&self, line: &Line, writer: &Writer, note: &str, files: &[String], kind: VersionKind) -> Result<Version, Problem>;
}
// sections.rs
pub(crate) fn title(source: &str) -> Option<String>;
pub(crate) fn changed(old: &str, new: &str) -> Vec<String>;
```

**Rules:**

| State | When |
| --- | --- |
| `NoGit` | `find` failed |
| `Off` | No history here, or the folder is inside a larger history that ignores it |
| `Found` | A history, but its own settings have no `asciidoc-editor.branch` |
| `On` | The current branch is `asciidoc-editor.branch` |
| `Paused` | Another branch, no branch, or an unfinished merge, rebase, cherry-pick or revert. Also when nothing is stored here but the settings file's `versions.branch` names another branch |

- The top folder must be the project folder or one that contains it. Anything else is `Paused` with **This project's history belongs to another folder.**
- `Found` and `Paused` still list, read and compare versions. Saving and restoring need `On`.
- `Off` suggests the settings file's `name`, or the folder's name.
- `connection` is made from the address of `origin` without name or password: **Azure DevOps (contoso / field-guides)**, **GitHub (kim / handbook)**, or the host. No address gives `None`.
- `Paused` on another branch says **This project was changed by another tool, so its versions can't be changed here.** `can_return` is true only when the project's own branch exists, no file has changed and nothing is unfinished.
- `start`: `init -b main --template=`, then in the new history's own settings `core.autocrlf=false` and `asciidoc-editor.branch=main`. Write `.DS_Store`, `Thumbs.db`, `desktop.ini`, `~$*` and `.asciidoc-editor-*` to `.git/info/exclude`. Write the settings file with `name` and `versions.branch`; without one, use `discovered_config`. Then save everything as **First version**. If a step fails, remove the `.git` folder that this call made, and put the settings file back.
- `adopt`: store the current branch in the history's own settings and in the settings file. Save no version. The settings file shows up as a change.
- `go_back`: refuse unless `can_return`. Then `switch` to the stored branch.
- Changes come from `status --porcelain=v2 -z -uall --no-renames --ignore-submodules=all -- .`, with paths made relative to the project. Leave out names that end in `/`. `Text` is `files::draft`, `Picture` is `files::mime` starting with `image/`.
- `save`: the note is one line, not empty, at most 200 characters. Keep only the requested files that are still in `status`. None left is a 409 **Nothing has changed since the last version.** Then `add --intent-to-add` for new files and `commit --only --no-verify --cleanup=verbatim`, both with paths on standard input. On failure, `rm --cached` the files that were added here. Pass the author and committer as `user.name` and `user.email` settings.
- A ticked file that needs LFS when `has_lfs()` is false: 409 **These files need Git LFS, which isn't installed: {}**.
- Before a call that records, write the process id and time to `asciidoc-editor-writing` in the history's folder, and remove it after. When `index.lock` exists, wait three times 200 ms. If it is still there, and that marker exists, is older than two minutes and isn't newer than the lock, remove both and go on. Otherwise a 409 **Another program is working with this project's history. Try again in a moment.**
- `sections::changed` matches lines with `diff::matches` and gives the title of the nearest `=` or `#` heading above each changed line, once each, in document order. Lines inside `----`, `....`, `////`, `++++` and `|===` blocks are never headings.

- [ ] **Step 1: Write the failing tests** in `mod.rs` and `sections.rs`

```rust
fn starting_records_everything_as_the_first_version()
// Two folders, .asc and .txt documents, a PNG, no settings file. After start:
// On, no changes, one version, kind First, settings file has name and branch.
fn only_ticked_files_are_saved()              // the other stays in `changes`
fn a_file_another_program_staged_stays_unticked()
fn files_that_settle_before_saving_are_skipped()
fn unusual_names_are_saved()                  // the names in Review Focus 4
fn line_endings_survive_a_computer_that_converts_them()
// HOME has core.autocrlf=true. An LF and a CRLF file read back byte for byte.
fn a_lock_left_by_the_app_is_cleared()
fn a_lock_from_another_program_is_respected()
fn a_failed_start_leaves_the_folder_as_it_was()
fn a_subfolder_project_leaves_the_rest_alone()
fn an_ignored_folder_can_start_its_own_history()
fn another_branch_pauses_and_can_return()     // and can't return with a changed file
fn an_unfinished_merge_pauses()
fn a_settings_file_that_names_another_branch_pauses()
fn an_address_never_shows_a_name_or_password()
// "https://kim:secret@dev.azure.com/contoso/_git/field-guides" → "Azure DevOps (contoso / field-guides)"
fn messages_have_no_git_words_and_have_swedish_entries()
// Every message constant except the two from `find` and the LFS one.

// sections.rs
assert_eq!(title("// note\n= Field guide\n"), Some("Field guide".into()));
let old = "= G\n\n== Watering\n\nAt nine.\n\n== Vents\n\nOpen.\n";
assert_eq!(changed(old, &old.replace("nine", "eight")), ["Watering"]);
assert_eq!(changed("----\n== Not a title\nx\n----\n", "----\n== Not a title\ny\n----\n"), Vec::<String>::new());
```

- [ ] **Step 2: Run** `cargo test --locked --manifest-path service/Cargo.toml versions`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the same command.** Expected: PASS.

### Task 4: The timeline and old files

**Files:**
- Modify: `service/src/versions/mod.rs`

**Interfaces:**
- Produces on `Versions`:

```rust
pub fn list(&self, line: &Line, files: Option<&[String]>, before: Option<&str>) -> Result<Page, Problem>;
pub fn read(&self, id: &str, path: &str) -> Result<Option<Vec<u8>>, Problem>;   // None: not in that version
pub fn pictures(&self, id: Option<&str>, paths: &[String]) -> Result<BTreeMap<String, Option<String>>, Problem>;
```

**Rules:**

- `list` runs `log --stdin --first-parent -m --no-renames --raw -z` on the line, 51 at a time, and returns 50 with `more`. `files` limits it to versions that changed one of them, with `--full-diff` so the other files are still counted. Paths go on standard input after `--`. `before` continues with `--skip=1` from that version.
- `other_documents` counts changed `Text` files that aren't in `files`. `files` counts all.
- `Found` and `Paused` can list too. `Found` lists the current branch; `Paused` lists the stored one.
- An id is 40 or 64 lowercase hex digits and belongs to the line (`merge-base --is-ancestor`). Otherwise a 404.
- `read` accepts only names that pass `files::valid`, and only regular files (`100644`, `100755` from `ls-tree -z`). It uses `cat-file --filters` through `Repo::read`. When the result is an LFS pointer, it takes the file from `lfs/objects/aa/bb/<oid>` in the shared history folder and checks its SHA-256. A missing one is a 409 **This file isn't on this computer: {}**.
- `pictures` gives the SHA-256 of each file's content at the version, or in the folder for `None`. A missing file gives `None`.

- [ ] **Step 1: Write the failing tests**

```rust
fn a_timeline_has_only_the_documents_versions()
// Versions: first (a, b, pic), b only, a + b + c, pic only.
// files [a, pic] → 3 versions, and other_documents is 2 for "a + b + c".
fn a_long_timeline_continues_where_it_stopped()   // 120 versions: 50, 50, 20, none twice
fn a_merged_history_is_one_line()
fn old_files_are_read_as_they_were()
fn a_missing_lfs_picture_is_named()               // write a pointer without its object
fn links_and_ids_outside_the_line_are_refused()   // a symlink entry, "HEAD", "--help", an id on another branch
fn a_replaced_picture_has_another_content_id()
```

- [ ] **Step 2: Run** `cargo test --locked --manifest-path service/Cargo.toml versions`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the same command.** Expected: PASS.

### Task 5: Restore, and which documents use a file

**Files:**
- Create: `service/src/versions/uses.rs`
- Modify: `service/src/versions/mod.rs`, `service/src/files.rs`

**Interfaces:**
- Produces:

```rust
// files.rs: replaces or creates any project file in one step, never through a link
pub fn put(root: &Path, path: &str, data: &[u8]) -> Result<()>;
// uses.rs: for each file, the other documents that use it
pub(crate) fn uses(root: &Path, main: &str, files: &[String]) -> BTreeMap<String, Uses>;
// Versions
pub fn restore(&self, line: &Line, writer: &Writer, id: &str, files: &[String]) -> Result<Restored, Problem>;
```

**Rules for `uses`:** Documents are the main document and every AsciiDoc file that no other file includes. Read the project once per call, so the answer is always current. For each document, walk its lines in order, follow `include::target[…]` relative to the file it is in, keep `:name: value` and `:!name:`, and take `image::` and `image:` targets with the `imagesdir` in effect, relative to the document. Stop at a file already open in the walk. A target with an attribute that has no known value sets `possibly_more` on every answer.

**Rules for `restore`:**

1. Read every requested file from the version first. If one can't be read, change nothing.
2. If any file in the project has changed, save all changes as **Before restoring**.
3. Write each file whose content differs with `files::put`. When only the line endings were converted on the way out, use the ones that the file in the folder has now.
4. If a write fails, put back the files already written, and say **The files couldn't be restored, so nothing was changed.**
5. Save them as **Restored “{note}”** with kind `restored`. When nothing differs, 409 **These files already look like that version.**

A file that the old version doesn't have is refused with a 400, because the editor never offers it. `RestoredFile.source` is set for `Text`, `previous` and `revision` are SHA-256 as in `files::save`.

- [ ] **Step 1: Write the failing tests**

```rust
fn a_shared_file_names_every_document_that_reaches_it()
// book/a.adoc → parts/x.adoc → parts/y.asc; notes/b.txt → ../parts/y.asc
// uses(y) = [book/a.adoc, notes/b.txt]; x and y aren't documents
fn pictures_follow_the_images_folder()        // :imagesdir: set, changed halfway, unset
fn an_unknown_attribute_may_hide_more_uses()
fn an_include_circle_ends()

fn restoring_records_the_current_text_first()
// Edited but not in a version → versions: Restored, BeforeRestoring, …
fn restoring_brings_back_a_deleted_picture()
fn restoring_leaves_newer_files_alone()
fn restoring_keeps_the_line_endings_in_the_folder()
fn one_unreadable_file_stops_the_restore()    // nothing written, no version added
fn a_failed_write_puts_the_others_back()      // unix: read-only folder for the second file
fn a_link_is_never_written_through()
```

- [ ] **Step 2: Run** `cargo test --locked --manifest-path service/Cargo.toml versions files`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement.** Share the temporary-file code in `files::save` with `put`.
- [ ] **Step 4: Run the same command.** Expected: PASS.

### Task 6: The service's addresses

**Files:**
- Create: `service/src/versions/api.rs`, `tests/test_versions.py`
- Modify: `service/src/http.rs`, `service/src/launcher.rs` (move `fields` to `http.rs`), `.github/workflows/desktop.yml` (add `tests.test_versions` to both `unittest` lines)

**Interfaces:**
- Consumes: `Versions`, `uses`, `Host.writes`.
- Produces, all JSON:

| Request | Body or query | Answer |
| --- | --- | --- |
| `GET /api/versions` | | `Status` |
| `POST /api/versions/start` | `projectName`, `name`, `email` | 201 `Status` |
| `POST /api/versions/use` | `name`, `email` | `Status` |
| `POST /api/versions/return` | `{}` | `Status` |
| `POST /api/versions/save` | `note`, `files` | 201 `Version` |
| `POST /api/versions/list` | `files` or `null`, `before` or `null` | `Page` |
| `GET /api/versions/file` | `version`, `from`, `include` | `{document, source}`, as `/api/project-file` |
| `POST /api/versions/pictures` | `version` or `null`, `files` | path → content id or `null` |
| `POST /api/versions/uses` | `files` | path → `Uses` |
| `POST /api/versions/restore` | `version`, `files` | `Restored` |
| `GET /_ade-version/<id>/<path>` | | The media file, with the same headers as `/_ade-project/` |

- `/api/project` gains `"projectVersions": true` when `cfg.versions` is true.

**Rules:** `start`, `use`, `return`, `save` and `restore` hold `Host.writes` for the whole call, and answer 403 in a read-only session. `start` and `use` keep the writer in the settings file; without a settings file, in memory until the service stops. `Status.writer` comes from there. `save` and `restore` without a known writer are 409 **Enter your name first.** A reference is resolved with the rules of `files::resolve`, but without needing the file in the folder today. Version ids change nothing in the page's address bar and are never shown.

- [ ] **Step 1: Write the failing tests** in `tests/test_versions.py`, using `project_service.py`. The class is skipped with a clear reason when `git` isn't on `PATH`; `test_without_git` always runs, with `PATH` set to an empty folder.

```python
def test_start_save_list_read_restore(self): ...     # the whole path over HTTP
def test_without_git(self): ...                      # state "noGit", the document still saves
def test_a_reader_session_changes_nothing(self): ... # 403, and the folder is byte-identical
def test_saving_waits_for_a_version(self):           # 20 PUTs during a save: all 200 or 409, none lost
def test_old_pictures_with_unusual_names(self): ...
def test_old_pictures_are_sandboxed(self):
    self.assertEqual(response.headers["Content-Security-Policy"], "sandbox")
def test_opening_changes_nothing(self): ...          # GET everything; .asciidoc-editor.json and .git unchanged
def test_errors_use_the_apps_words(self): ...        # every 4xx body here against the forbidden words
```

- [ ] **Step 2: Run** `cargo build --locked --manifest-path service/Cargo.toml --bins --examples && python3 -B -m unittest -v tests.test_versions`. Expected: FAIL with 404 answers.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it again, together with** `python3 -B -m unittest tests.test_desktop_project tests.test_launcher tests.test_start_screen`. Expected: PASS.

### Task 7: New projects have versions from the start

**Files:**
- Modify: `service/src/launcher.rs`, `src/start/port.rs`, `src/start/desktop.rs`, `src/start/browser.rs`, `src/start/mod.rs`, `assets/sv.tsv`
- Test: `tests/test_launcher.py`, `tests/compatibility/start-screen-workflows.mjs`

**Interfaces:**
- Consumes: `Versions::start`, `Writer`.
- Produces: `WorkspaceState.versions: bool` (`#[serde(default)]`), `Workspace::create_project<'a>(&'a self, title: &'a str, writer: Option<&'a Writer>) -> Reply<'a, Outcome>`, `Action::Create(String, Option<Writer>)`. `/api/workspace/create` takes `{title}` or `{title, name, email}`.

**Rules:** The workspace answer has `versions: true` when Git was found. Then the form shows **Your name** (required) and **Your email** (optional), filled from `settings.writer`. The browser adapter ignores the writer and never shows the fields. The launcher saves the writer, creates the project, starts versions with the title as `name`, and opens it. If versions can't start, the project still opens, and its panel offers **Start keeping versions**.

- [ ] **Step 1: Write the failing tests:** `test_a_new_project_has_a_first_version`, `test_a_new_project_opens_without_git`, `test_the_writer_is_remembered` in Python. In the browser suite, with the page's stand-in for the workspace: `name and email are asked for when versions are available`, and `the browser build asks only for a title`.
- [ ] **Step 2: Run** `python3 -B -m unittest -v tests.test_launcher`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement**, with the Swedish texts.
- [ ] **Step 4: Run** the Python tests, `cargo test --locked`, `python3 -B -m unittest tests.test_ui_language`, then build the web editor and run `node tests/compatibility/core.mjs "start screen"`. Expected: PASS.

### Task 8: The Versions tab

**Files:**
- Create: `src/versions/panel.rs`, `src/versions/assemble.rs`, `assets/versions.css`, `tests/compatibility/versions-workflows.mjs`
- Modify: `src/versions/mod.rs`, `src/project.rs`, `src/local_project.rs`, `src/project_adapter.rs`, `src/include_edit/compose.rs`, `src/workspace.rs`, `src/app.rs`, `src/lib.rs` (stylesheet), `assets/sv.tsv`, `tests/compatibility/core.mjs`

**Interfaces:**
- Produces in `src/versions/mod.rs`:

```rust
pub(crate) trait Versions {
    fn status(&self) -> Reply<'_, Status>;
    fn start<'a>(&'a self, project_name: &'a str, writer: &'a Writer) -> Reply<'a, Status>;
    fn adopt<'a>(&'a self, writer: &'a Writer) -> Reply<'a, Status>;
    fn go_back(&self) -> Reply<'_, Status>;
    fn save<'a>(&'a self, note: &'a str, files: &'a [String]) -> Reply<'a, Version>;
    fn list<'a>(&'a self, files: Option<&'a [String]>, before: Option<&'a str>) -> Reply<'a, Page>;
    fn pictures<'a>(&'a self, version: Option<&'a str>, files: &'a [String]) -> Reply<'a, BTreeMap<String, Option<String>>>;
    fn uses<'a>(&'a self, files: &'a [String]) -> Reply<'a, BTreeMap<String, Uses>>;
    fn restore<'a>(&'a self, version: &'a str, files: &'a [String]) -> Reply<'a, Restored>;
    /// Reads documents as they were. Never gives a revision, so nothing can be saved over them.
    fn reader(&self, version: &str) -> Rc<dyn Reader>;
    /// Stands in for `assets_root` for that version's pictures.
    fn assets_root(&self, version: &str) -> String;
}
#[derive(Clone, Copy)] pub(crate) struct Session { /* signals: tab, status, page, whole, selected, compare, dialog, error */ }
```

- `Resources.versions: Option<Rc<dyn Versions>>`. Every other place that builds `Resources` passes `None`.
- `assemble.rs`: `pub(crate) enum Side { Now, Version(Version) }`, `pub(crate) struct Assembled { pub preview: Preview, pub composition: Composition, pub source: String, pub documents: Vec<String>, pub pictures: Vec<String> }`, `pub(crate) async fn assemble(resources: &Resources, root: &str, source: String, overrides: &Overrides, current: impl Fn() -> bool) -> Option<Assembled>`. `documents` starts with `root`. `pictures` are project paths.
- `Composition`: `assembled(&self, &Resources, &str, rich: bool, &Overrides, current) -> Option<(Preview, bool)>`, which `linked_preview` now calls with `true` and no overrides; and `files(&self) -> BTreeMap<String, String>`.
- `Tab::save_all(&self) -> Reply<'static, ()>`, with a save function that each tab gives when it registers. `App` hands `Session` one `save_open: Rc<dyn Fn() -> Reply<'static, ()>>`: all tabs, or this editor when there is no tab. Turn the bodies of `save_project` and `save_included` into futures that the buttons and `save_open` share.

**Rules:**

- For a version, pass `Resources` whose only port is `Versions::reader`, and read the document itself through it.
- For **Now**, read through a `Reader` that puts `pending_saves()` and the open document's text over the files on disk.
- `Session` reads the status when the tab opens, after each save, and when the window gets focus. Drop answers to older requests.
- The timeline asks for versions of `documents` and `pictures` of the document as it is now. **Show the whole project** asks without files.
- Times: **Today 14:10**, **Yesterday 09:05**, **12 Dec**, and **12 Dec 2025** for another year, in the interface language and the computer's time zone. The full time is in `title` and `<time datetime>`.
- The timeline is an `<ol>` of buttons with `aria-current` on the selected one. The two panel tabs are a `tablist` with arrow keys.
- **Now** says **No changes since the last version** or **Changes since the last version**.
- `Off`, `Found` and `Paused` show the forms and texts in the design. In stage 1, `Found` offers only **Use it on this computer only**, and its timeline is shown under the question. Declining needs no button: nothing happens until the writer clicks.

- [ ] **Step 1: Write the failing tests.** Rust, for `assemble` with a fake `Reader`: nested includes two levels deep with `imagesdir` give the right `documents` and `pictures`, and overrides reach a condition in an included file. Rust, for time texts: `when_is_short_and_translated`. In `versions-workflows.mjs`, start the project service on a synthetic project in a temporary folder. First, without Git (`PATH` is an empty folder): `the panel says what is missing and the document still saves`. Then, behind `available("git", ["--version"])`, otherwise `Skipped versions-workflows.mjs: needs Git on PATH.`: `starting versions records the first version`, `a document's timeline leaves out other documents`, `an existing history is shown before anything is added`, `the panel works with the keyboard`, `the panel is in Swedish`. Add `["Versions", "versions-workflows.mjs", []]` to `core.mjs`.
- [ ] **Step 2: Run** `cargo test --locked versions` and the suite. Expected: FAIL.
- [ ] **Step 3: Implement.** In `App`, wrap the dock's two sections in the **Edit** tab and add `<VersionsPanel session/>`. Show the tab switch only when `resources.versions` is there.
- [ ] **Step 4: Run** both again, then `node tests/compatibility/core.mjs workspace "local project"`. Expected: PASS.

### Task 9: Save version

**Files:**
- Create: `src/versions/save.rs`
- Modify: `src/versions/mod.rs`, `src/app.rs`, `assets/versions.css`, `assets/sv.tsv`, `tests/compatibility/versions-workflows.mjs`

**Interfaces:**
- Consumes: `Session`, `save_open`, `Change`.
- Produces: `pub(crate) fn suggestion(changes: &[Change]) -> String`, `<SaveVersionDialog session/>`.

**Rules:**

- **Save version…** first runs `save_open`. If one document can't be saved, show its message and stop. Then read the status and open the dialog.
- The suggestion uses the first case that fits: one section, **Updated {}**; two, **Updated {} and {}**; more, **Updated {} and {} other sections**; only pictures, **Replaced {}** or **New picture {}**; otherwise **Updated {} files**. It follows the ticks until the writer types.
- Each row shows the document's title, or the file name, then **text**, **picture replaced**, **new**, **removed** or **file**. The path is in `title`. All rows start ticked.
- **Save version** is unavailable without a note or a ticked file. The toolbar button is unavailable, with **Nothing has changed since the last version.**, when the status has no changes and no open document is modified.
- Escape and **Cancel** close the dialog and return the focus. An error stays in the dialog, and the note is kept.

- [ ] **Step 1: Write the failing tests.** Rust: one assertion for each case of `suggestion`, in English and Swedish. Browser: `all open documents are saved first` (two tabs, both edited), `an unticked file is offered again`, `a file another program changed is listed`, `the suggestion names the changed section`, `nothing changed makes the button unavailable`.
- [ ] **Step 2: Run** `cargo test --locked versions::save` and `node tests/compatibility/core.mjs versions`. Expected: the new checks FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them again.** Expected: PASS.

### Task 10: Match blocks and words

**Files:**
- Create: `src/compare/mod.rs` (`mod matching;`), `src/compare/matching.rs`
- Modify: `src/lib.rs` (`mod compare;`)

**Interfaces:**
- Consumes: `versions::diff::matches`.
- Produces:

```rust
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind { Heading, Caption, Paragraph, ListItem, Term, Row, Admonition, Code, Picture, Drawing, Other }
pub(crate) struct Block {
    pub kind: Kind,
    pub text: String,      // what the reader sees
    pub pictures: String,  // content ids of the pictures in it
    pub address: String,   // the first picture's project path
    pub look: String,      // the markup without ids, `data-` attributes and picture addresses
}
#[derive(Debug, PartialEq)]
pub(crate) enum Pair { Same(usize, usize), Changed(usize, usize), Removed(usize), Added(usize) }
pub(crate) fn match_blocks(old: &[Block], new: &[Block]) -> Vec<Pair>;          // in reading order; Removed before Added
pub(crate) type Ranges = Vec<std::ops::Range<usize>>;                         // bytes in `text`
pub(crate) fn changed_words(old: &str, new: &str) -> (Ranges, Ranges);
```

**Method:**

1. Match blocks that are equal in `kind`, `text`, `pictures` and `look` with `diff::matches`.
2. Headings and captions whose text differs only in an automatic number at the start are equal: `1.2. `, `A.1. `, `Table 3. `.
3. In each gap between matches, pair blocks of the same kind in order. Similarity is twice the shared words divided by all words. Pair at 0.4 or more, with the highest total, by dynamic programming. Two pictures with the same `address` have similarity 1. When the gap has more than 40,000 combinations, pair only equal `text`.
4. A pair with the same `text` and `pictures` but another `look` is `Changed` with no word ranges.
5. Words are runs of letters and digits, single other characters, and runs of spaces. Join ranges with only spaces between them. When less than 0.4 is shared, mark the whole text on both sides.

- [ ] **Step 1: Write the failing tests**

```rust
fn unchanged_blocks_stay_matched_around_an_insertion()
fn a_reworded_paragraph_is_one_change()
// "Make sure the hatch is shut." / "Make sure the hatch locks." → Changed(0, 0)
// ranges cover "is shut" and "locks"
fn unrelated_paragraphs_are_removed_and_added()
fn a_moved_section_is_removed_and_added()
fn a_list_item_never_matches_a_paragraph()
fn renumbered_headings_are_unchanged()        // "2. Vents" / "3. Vents", "Table 1. Water" / "Table 2. Water"
fn a_replaced_picture_is_a_change()           // same address, other content
fn a_formatting_change_is_a_change_without_words()
fn words_with_accents_keep_character_boundaries()
fn a_rewritten_long_document_is_matched_quickly()  // 5,000 different blocks a side, under 2 s in a debug build
```

- [ ] **Step 2: Run** `cargo test --locked compare::matching`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it again.** Expected: PASS.

### Task 11: The comparison

**Files:**
- Create: `src/compare/blocks.rs`, `src/compare/marks.rs`, `src/compare/scroll.rs`, `assets/compare-page.css`
- Modify: `src/compare/mod.rs`, `src/equation_edit.rs`, `src/versions/panel.rs`, `src/app.rs`, `assets/versions.css`, `assets/sv.tsv`, `tests/compatibility/versions-workflows.mjs`

**Interfaces:**
- Consumes: `assemble`, `Side`, `match_blocks`, `changed_words`, `Versions::pictures`, `page_view::{preview_shell, PROJECT_SANDBOX, adopt_style, carry_theme, follow_color_scheme, apply_styles, fill, decorate, settle}`.
- Produces:

```rust
// blocks.rs
pub(crate) struct Found { pub element: Element, pub block: Block, pub text: Vec<(web_sys::Text, usize)> }
pub(crate) fn read(content: &Element, pictures: &BTreeMap<String, Option<String>>, assets_root: &str) -> Vec<Found>;
// scroll.rs: where the other page belongs when this one is at `y`
pub(crate) fn counterpart(anchors: &[(f64, f64)], y: f64) -> f64;
// equation_edit.rs: draws `\$…\$`, `\(…\)` and `\[…\]` on a page that isn't editable
impl CanvasMath { pub(crate) fn decorate_read_only(&self, content: &Element, source: &str); }
// mod.rs
pub(crate) struct Shown { pub label: String, pub detail: String }   // a row in the list of changes
#[component] pub(crate) fn Compare(session: Session, /* resources, root, templates, overrides */) -> impl IntoView;
```

**How one page is drawn:** assemble with `rich = false` and the settings from **Preview variant…**. Then `apply_styles`, `fill` with that side's `assets_root`, note the source of each equation and diagram in `data-compare-source`, `decorate` with `rich: false`, `settle`, equations, `blocks::read`. A picture that can't be read shows its alternative text and **This picture isn't on this computer**.

**What a block is:** headings, `caption` and `.title`, `.paragraph > p`, `li > p`, `dt`, `dd > p`, `tr`, an admonition without inner blocks, `pre`, `.imageblock`, equations, diagrams, audio, video and breaks. Never look inside a block, except for the lists in a list item and the blocks in an admonition or table cell that has them. Leave out the generated table of contents.

**Marks**, in `assets/compare-page.css`, inside the pages. Write them so that they also work in dark mode:

| What | Light |
| --- | --- |
| Removed words, `<del>` | background `#fbe0c4`, line-through 2px `#a4540a` |
| Added words, `<ins>` | background `#cfe5fb`, underline 2px `#1c6db4` |
| Bar left of a changed block | 4px `#6b7a86`. Added `#1c6db4`. Removed `#a4540a`, dashed |
| Tag at the top right | **Removed** on `#96490a`, **Added** on `#1c6db4`, **Picture replaced** and **Formatting changed** on `#4c5a66`, white text |
| **Not in this version** | a dashed 1px `#a9b4bd` box where the other page has the block |
| The current change | 2px outline in `--ade-preview-accent` on both pages |

Marks add only elements with `data-compare`, so removing them gives the original page. `<del>` and `<ins>` have a screen-reader label at their start: **Removed:** and **Added:**.

**Behaviour:**

- The two frames are inside `.asciidoc-editor`, use `PROJECT_SANDBOX`, have no `contenteditable` and don't follow links. Their titles are the version's note and time.
- Scrolling either page moves the other with `counterpart`. Anchors are the tops of matched blocks, with straight lines between them. Ignore the scroll event that this causes.
- **Next** and **Previous** go through the pairs that aren't `Same` in reading order, scroll both pages to it and announce **Change 2 of 6** politely. Neighbouring removed and added blocks are separate changes.
- **Only changed sections** hides each deepest section without changes and puts **1 section without changes: Roof vents** or **{} sections without changes: {}** in its place. The preamble counts as a section, and its name is **Introduction**. The headings above a changed section stay.
- No changes: **These versions look the same.**
- Opening the comparison hides the page area and the formatting row, and keeps the editor's state. **Close** and Escape return to the same place. **Now** is drawn again when the document changes, for example after a restore.
- Drop the work when the writer picks another version before it is ready. Show **Preparing the comparison…** until both pages are ready.
- Below 900px the pages stay side by side in the frame and the panel can be hidden with **Toggle side panel**.

- [ ] **Step 1: Write the failing tests.** Rust: `counterpart(&[(0., 0.), (100., 300.)], 50.) == 150.`, before the first and after the last anchor it keeps the distance, and an empty list gives `y`; the equation delimiters are found in text and not in code. Browser:

```text
compares the assembled document: a change in a file included two levels deep is marked
words are marked inside the paragraph, and the text without marks equals the old page
an added step and "Not in this version" stand at the same place
a picture replaced under the same name is marked, and both pictures load
an equation is drawn on both sides, or its text stays when no publisher is there
next and previous visit every change; Only changed sections hides the others
another version can be put on either side, with the older one on the left
the preview variant applies to both sides
neither page can be edited, and a script in an old version doesn't run
closing returns to the same scroll position and unsaved text
every mark has a text or a shape besides its colour, in light and dark
```

- [ ] **Step 2: Run** `cargo test --locked compare` and `node tests/compatibility/core.mjs versions`. Expected: the new checks FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them again.** Expected: PASS. Take screenshots of the comparison in light and dark at 1440 × 900 and 1000 × 700, and look at them.

### Task 12: Changes that don't show on the page

**Files:**
- Create: `src/compare/effects.rs`
- Modify: `src/compare/mod.rs`, `src/include_edit/compose.rs`, `tests/compatibility/versions-workflows.mjs`

**Interfaces:**
- Consumes: `Composition::files`, `diff::matches`, `Assembled`.
- Produces: `Composition::with_files(&self, files: &BTreeMap<String, String>) -> Composition`, an independent copy that already has its files; and

```rust
pub(crate) struct Hunk { pub file: String, pub old: Range<usize>, pub new: Range<usize> }  // lines
pub(crate) fn hunks(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> Vec<Hunk>;
pub(crate) fn without(new: &BTreeMap<String, String>, old: &BTreeMap<String, String>, hunk: &Hunk) -> BTreeMap<String, String>;
pub(crate) fn look(html: &str) -> String;   // without `data-` attributes
```

**Method:** a changed group of lines doesn't affect the page when the newer document looks the same without it. For each hunk in files that both sides have, render the newer side with that hunk undone and compare `look`. An include that isn't loaded counts as visible. Do this after the comparison is shown, one render at a time, giving the browser time to draw between them. Stop after 50 hunks or 3 seconds of work and say **At least {} changes don't affect the page**. Show nothing for zero. One change is **1 change doesn't affect the page**.

- [ ] **Step 1: Write the failing tests.** A changed comment counts. A changed word doesn't. A changed attribute counts only when nothing uses it. A comment in an included file counts. Two hunks in one file are judged separately. Browser: `a changed comment is counted, not marked`.
- [ ] **Step 2: Run** `cargo test --locked compare::effects`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it and** `node tests/compatibility/core.mjs versions`. Expected: PASS.

### Task 13: The Restore dialog

**Files:**
- Create: `src/versions/restore.rs`
- Modify: `src/workspace.rs`, `src/app.rs`, `assets/versions.css`, `assets/sv.tsv`, `tests/compatibility/versions-workflows.mjs`

**Interfaces:**
- Consumes: `assemble` with `Side::Version`, `Versions::{pictures, uses, restore}`, `save_open`.
- Produces: `<RestoreDialog session/>`, `Tab::restored(&self, path: &str, previous: &str, revision: &str, text: &str)`, which tells every tab in the scope, also its own.

**Rules:**

- The list has the document, its included text and its pictures **as that version used them**, when they differ from now. All start ticked. A shared file shows **also used in {} other documents:** and their titles, and **and possibly others** when `possibly_more` is set.
- **Restore** runs `save_open` first and stops if a document can't be saved. Then it restores, tells the tabs, closes the dialog and the comparison, and selects **Now**.
- Move the listener body in `App` to a function. An editor without a `Tab` calls it directly.
- Restored text can't be undone with **Undo**. The way back is the version **Before restoring**.

- [ ] **Step 1: Write the failing browser checks:** `restoring brings back text and a picture, and both open tabs show it`, `unsaved text is in Before restoring`, `an unticked shared file stays`, `a shared file names the other documents`, `a file the old version lacked stays in the folder`, `the timeline keeps every version`.
- [ ] **Step 2: Run** `node tests/compatibility/core.mjs versions`. Expected: the new checks FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it again, with** `workspace`. Expected: PASS.

### Task 14: Git in the desktop packages

**Files:**
- Create: `tools/review/src/git.rs`, `assets/git/GIT-NOTICE.txt`, `assets/git/GPL-2.0.txt`, `assets/git/GIT-LFS-LICENSE.txt`, `assets/git/GCM-LICENSE.txt`
- Modify: `tools/review/src/{main,publisher,mac,windows,package_tests}.rs`, `tests/check_package.py`, `docs/development.md`

**Interfaces:**
- Consumes: `publisher::fetch` (make it `pub(crate)`, and raise its time limit from 120 to 600 seconds), `Platform`.
- Produces: `pub fn stage(platform: Platform, cache: &Path, root: &Path) -> Result<()>`, which fills `root/git`. `publisher::stage` calls it, so the folder is beside `ruby` and `gems`.

**Pinned**, from `https://github.com/desktop/dugite-native/releases/download/v2.56.1-1/`:

| File | SHA-256 |
| --- | --- |
| `dugite-native-v2.56.1-43cd244-macOS-arm64.tar.gz` | `50d3cc0c2370304a137f52083912607b458fd05b2e1fed323379a8d264b5582a` |
| `dugite-native-v2.56.1-43cd244-windows-x64.tar.gz` | `1f5d4b9bea63233fdf76edd66b5b9555da12e5ca6769fc5bed2937a7d9bd4725` |

They contain Git 2.56.1, Git LFS 3.8.1 and Git Credential Manager 2.9.1. Stage 1 doesn't use the last one. Keep it, so stage 2 has the same package.

- [ ] **Step 1: Check the assumptions before writing code.** Download both files with `fetch`, and list them with `tar -tzvf`. Confirm the paths in Task 2, `git-lfs` in the `git-core` folder, whether the Windows archive has links, and which licence files are inside. On the Mac, run `codesign -v` on `git` and `git-lfs`. If a path differs, change the table in Task 2 and its test.
- [ ] **Step 2: Write the failing tests.** In `mac.rs` and `package_tests.rs`: a package without the Git program, without `git-lfs`, or without `GIT-NOTICE.txt` is refused. The Mac bundle keeps links as links (`cp -R` does).
- [ ] **Step 3: Implement.** Unpack with `tar -xzf`. On Windows, copy the target of a link inside the archive, because the ZIP refuses links. Copy `assets/git/*` to `runtime/git/licenses/`. On a Mac, sign an unsigned program with `codesign --force --sign -`. Where the staged Git can run, `stage` runs `git --version` and expects `2.56.1`, and `git lfs version` and expects `3.8.1`.
- [ ] **Step 4: Write the notice.** It names the three programs, their versions, licences and authors, says that they are separate programs that the editor starts, links the source for exactly these versions, and offers the source on request through the repository's issues for three years.
- [ ] **Step 5: Extend `tests/check_package.py`.** Its project gets a `.gitattributes` with `*.png filter=lfs diff=lfs merge=lfs -text` and a PNG. After the PDF check it starts versions, replaces the PNG, saves a version, and reads the first PNG from `/_ade-version/`. The bytes are the original ones, and `.git/lfs/objects` has two files. This is the only place where LFS is certain to be tested. On Windows, also check that an LF document keeps LF after a restore.
- [ ] **Step 6: Run** `cargo test --locked --manifest-path tools/review/Cargo.toml`, `cargo review --mac`, and the package check in `docs/development.md`. Expected: PASS. Note the size of both packages before and after. The Windows package can be built on a Mac but is only checked by the **Desktop apps** workflow. Say so, and don't report Windows as tested.

`tools/run-mac-app.sh` and `tools/run-windows-app.ps1` stay as they are. An app run from a checkout has no `runtime/git` and uses the one on `PATH`.

### Task 15: Documentation and the whole check

**Files:**
- Modify: `README.md`, `docs/authoring.md` (in Swedish), `docs/development.md`, `docs/technical-writer-review.md`, `AGENTS.md` (repository map)

- [ ] **Step 1: README.** Add **Keep versions of your project** after **Save your work**: turn on, save a version, read the timeline, compare, restore, one numbered list each. Say that versions stay on this computer, that they aren't a backup, and that the browser build has none. In **Create a project**, add the name and email. In **Project settings**, add `name` and `versions.branch`, and correct "The editor never changes an existing `.asciidoc-editor.json`": it does when versions start. In the roadmap, version history is no longer missing.
- [ ] **Step 2: `docs/authoring.md`.** Add **Spara och jämför versioner** after **Spara ändringar**, with the Swedish labels from this plan.
- [ ] **Step 3: `docs/development.md`.** Add Git and Git LFS to the optional tools: what they add, and `git` on `PATH`. Add `--git`, the bundled Git to the package table, how to update its pin, and the writer's name to **The settings file**. `docs/technical-writer-review.md` gets one task: save, compare and restore.
- [ ] **Step 4: Run everything.** Give each line its own result.

```sh
cargo test --locked
cargo test --locked --manifest-path service/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target
cargo test --locked --manifest-path tools/review/Cargo.toml
cargo build --locked --manifest-path service/Cargo.toml --bins --examples
python3 -B -m unittest tests.test_desktop_project tests.test_launcher tests.test_start_screen tests.test_versions tests.test_ui_language
target/local-tools/trunk build --locked --dist target/preview
node tests/compatibility/core.mjs
```

Expected: all PASS. Skipped checks name their tool. Without Git on `PATH`, `core.mjs` still passes.

- [ ] **Step 5: Try it as a writer.** Start `tools/run-mac-app.sh`. With a new project and with a copied folder: turn on versions, save three, compare, restore, quit, open again. Search every text you met for the forbidden words. Check `git status` in this repository: only the files in this plan have changed.
