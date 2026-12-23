# Start Screen and Projects Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Both builds open to a start screen that reopens remembered projects, opens folders, creates projects and opens single files, backed by a project dot file and a per-user settings file.

**Architecture:** Pure models for the dot file and the user settings live in the editor crate and are shared with the service through `#[path]`, as the diagram modules already are. The start screen is one Leptos view that talks to a `Workspace` port. A desktop adapter calls a new no-project **launcher** in the service crate over loopback HTTP. A browser adapter calls `window.adeWorkspace` in `assets/browser-folder.js`. Tauri runs the launcher and still starts one project service per project window.

**Tech Stack:** Rust, Leptos 0.8 (CSR, WASM), hyper (service), Tauri 2 with rfd dialogs, Playwright browser checks, Python `unittest` HTTP checks.

**Spec:** `docs/superpowers/specs/2026-12-17-project-start-design.md`

## Global Constraints

- The user makes all commits. Implementers never run `git commit`, `git add` or `git push`. Each task ends with its checks passing and the changes left in the working tree.
- Follow AGENTS.md: no sample-specific folder or file names in code, tests or docs. Fixtures use varied synthetic layouts.
- New browser checks run in the core tier (`node tests/compatibility/core.mjs`) with only Node.js, Chrome, Playwright and repository builds. Gate anything else as AGENTS.md describes.
- Every new user-facing string has a Swedish entry in `assets/sv.tsv` (English key, tab, Swedish). `{}` placeholders match in count.
- Dot file name: `.asciidoc-editor.json`. Format version: `1`.
- Supported document extensions: `adoc`, `asc`, `asciidoc`, `ad`, `txt` (case-insensitive).
- The service's existing CLI (`--project-root`, `--document`) keeps working unchanged.
- One project service process reaches one project folder. The launcher exposes no project files.
- Docs follow the AGENTS.md writing style. Bold the exact UI labels.

UI labels fixed by this plan (English): **Open project**, **Open folder…**, **Create project…**, **Open file…**, **Locate…**, **Remove from list**, **Unavailable**, **Recent projects**, **Project title**, **Main document**, **Save these settings in the project folder**, **Open**, **Cancel**, **Create**.

## Review Focus

1. **A project folder moved or deleted between runs.** It stays in the list marked **Unavailable**, with **Locate…** and **Remove from list**. Opening it never crashes or creates files. Test: Task 4 `test_missing_project_is_unavailable`, Task 7 `missing project stays listed`.
2. **A dot file whose paths leave the project** (`../x`, `/abs`, `C:\x`, `a\b`) or whose JSON is broken. Opening is refused with a message naming the file. Nothing outside the root is read. Test: Task 1 `rejects_paths_outside_the_root`, Task 3 `dot_file_with_escaping_template_is_refused`.
3. **Unusual project titles** (`Å guide`, `  Field  guide! `, `../evil`, empty, only punctuation). The folder and document names are safe and non-empty, and an empty title is refused. Test: Task 1 `file_stem_is_safe_for_any_title`, Task 4 `test_create_refuses_empty_title`.
4. **Opening a project that's already open.** The desktop focuses the existing window and starts no second service. The web build opens no duplicate tab. Test: Task 8 `same_root_focuses_existing_window`, Task 7 `reopening an open project does not add a tab`.
5. **A corrupt or newer settings file.** The app starts with defaults and moves the unreadable file aside to `settings.invalid.json` rather than overwriting it. Test: Task 2 `corrupt_settings_fall_back_to_defaults`, Task 4 `test_corrupt_settings_are_moved_aside`.

---

## File Structure

| File | Responsibility |
| --- | --- |
| `src/project_config.rs` (new) | Parse, check and write `.asciidoc-editor.json`. Name helpers. Pure, no web types. |
| `src/user_settings.rs` (new) | The user settings model and list operations. Pure, no web types. |
| `src/start/mod.rs` (new) | The start screen Leptos view and the `mountStartScreen` export. |
| `src/start/port.rs` (new) | The `Workspace` trait and its data types. |
| `src/start/desktop.rs` (new) | The desktop adapter: HTTP calls to `/api/workspace/*`. |
| `src/start/browser.rs` (new) | The browser adapter: calls `window.adeWorkspace`. |
| `src/preferences.rs` | Read and save language and appearance through the settings store, not cookies. |
| `src/local_project.rs` | Remove the startup draft and the review branch. |
| `service/src/launcher.rs` (new) | The no-project launcher server and the `Desktop` trait. |
| `service/src/workspace.rs` (new) | Filesystem operations: inspect, create, settings file I/O. |
| `service/src/http.rs` | Share static serving with the launcher; add `/api/settings`. |
| `service/src/config.rs` | `Config::for_project`, driven by the dot file. |
| `service/examples/launcher_check.rs` (new) | Headless launcher with scripted dialogs, for tests. |
| `src-tauri/src/main.rs` | Launcher window, project windows, lifetime, trust, settings. |
| `assets/workspace-tabs.js` | Show the start screen at startup instead of a draft. |
| `assets/browser-folder.js` | `window.adeWorkspace` with IndexedDB folder handles. |
| `assets/start.css` (new) | Start screen styles, with existing tokens. |
| `tools/review/src/{main,web}.rs` | Stop building `AsciiDoc Editor.html`. |
| `tests/test_launcher.py` (new) | HTTP checks of the launcher through `launcher_check`. |
| `tests/compatibility/start-screen-workflows.mjs` (new) | Browser checks of the start screen. |
| `tests/compatibility/editor-workflow.mjs` | `openFromStart` helper used by every standalone suite. |

---

### Task 1: Project config model

**Files:**
- Create: `src/project_config.rs`
- Modify: `src/lib.rs` (add `pub mod project_config;`)

**Interfaces:**
- Produces:
  - `pub const FILE_NAME: &str = ".asciidoc-editor.json";`
  - `pub const VERSION: u32 = 1;`
  - `pub struct ProjectConfig { pub version: u32, pub document: String, pub templates: Vec<String>, pub writer_templates: Option<String>, extra: serde_json::Map<String, serde_json::Value> }`
  - `pub enum ConfigError { Syntax(String), Missing(&'static str), Outside(String) }`, with `Display`. Messages name the file and the field.
  - `pub fn parse(text: &str) -> Result<ProjectConfig, ConfigError>`
  - `impl ProjectConfig { pub fn new(document: String) -> Self; pub fn is_newer(&self) -> bool; pub fn to_json(&self) -> String }`. `to_json` is pretty-printed, keeps the `extra` fields and ends with `\n`. JSON keys are `version`, `document`, `templates`, `writerTemplates`.
  - `pub fn safe_relative(path: &str) -> bool`
  - `pub fn is_document(path: &str) -> bool`
  - `pub fn main_document(candidates: &[String]) -> Option<String>`: `Some` only when there is exactly one.
  - `pub fn file_stem_for(title: &str) -> Option<String>`

- [ ] **Step 1: Write the failing tests** in a `#[cfg(test)] mod tests` in `src/project_config.rs`:

```rust
#[test] fn reads_a_full_config() {
    let c = parse(r#"{"version":1,"document":"docs/guide.adoc","templates":["pdf-themes"],"writerTemplates":".editor-templates","owner":"x"}"#).unwrap();
    assert_eq!((c.document.as_str(), c.templates.clone(), c.writer_templates.as_deref()), ("docs/guide.adoc", vec!["pdf-themes".to_string()], Some(".editor-templates")));
    assert!(c.to_json().contains(r#""owner": "x""#)); // unknown fields survive
}
#[test] fn templates_default_to_empty() { assert!(parse(r#"{"version":1,"document":"a.adoc"}"#).unwrap().templates.is_empty()); }
#[test] fn version_and_document_are_required() {
    assert!(matches!(parse(r#"{"document":"a.adoc"}"#), Err(ConfigError::Missing("version"))));
    assert!(matches!(parse(r#"{"version":1}"#), Err(ConfigError::Missing("document"))));
}
#[test] fn newer_versions_are_flagged() { assert!(parse(r#"{"version":2,"document":"a.adoc"}"#).unwrap().is_newer()); }
#[test] fn rejects_paths_outside_the_root() {
    for bad in ["../a.adoc", "/a.adoc", "C:/a.adoc", "a\\b.adoc", "", "a/../../b.adoc"] {
        assert!(!safe_relative(bad), "{bad}");
        assert!(matches!(parse(&format!(r#"{{"version":1,"document":{bad:?}}}"#)), Err(ConfigError::Outside(_))), "{bad}");
    }
    assert!(matches!(parse(r#"{"version":1,"document":"a.adoc","templates":["../t"]}"#), Err(ConfigError::Outside(_))));
}
#[test] fn document_must_be_asciidoc() { assert!(parse(r#"{"version":1,"document":"a.pdf"}"#).is_err()); }
#[test] fn round_trips() { let c = ProjectConfig::new("guides/x.asc".into()); assert_eq!(parse(&c.to_json()).unwrap(), c); }
#[test] fn main_document_needs_exactly_one() {
    assert_eq!(main_document(&["a.adoc".into()]), Some("a.adoc".into()));
    assert_eq!(main_document(&[]), None);
    assert_eq!(main_document(&["a.adoc".into(), "b.asc".into()]), None);
}
#[test] fn recognizes_document_extensions() {
    for ok in ["a.adoc", "b.ASC", "c.asciidoc", "d.ad", "e.txt"] { assert!(is_document(ok)); }
    for no in ["a.md", "adoc", "a.adoc.bak"] { assert!(!is_document(no)); }
}
#[test] fn file_stem_is_safe_for_any_title() {
    assert_eq!(file_stem_for("Field guide").as_deref(), Some("field-guide"));
    assert_eq!(file_stem_for("  Field  guide! ").as_deref(), Some("field-guide"));
    assert_eq!(file_stem_for("Å guide").as_deref(), Some("å-guide"));
    assert_eq!(file_stem_for("../evil").as_deref(), Some("evil"));
    assert_eq!(file_stem_for("   "), None);
    assert_eq!(file_stem_for("!!!"), None);
}
```

- [ ] **Step 2: Run them to see them fail.** Run `cargo test --locked -j 1 project_config`. Expected: compile errors for the missing items.
- [ ] **Step 3: Implement the items listed under Interfaces.** Use `serde_json::Value` to read fields, so unknown keys go to `extra`. `safe_relative` rejects empty strings, a leading `/`, any `\`, any `:`, and `..` or `.` segments. `file_stem_for` lowercases, keeps alphanumeric characters (Unicode), turns each run of other characters into one `-`, and trims `-`.
- [ ] **Step 4: Run the tests to see them pass.** Run `cargo test --locked -j 1 project_config`. Expected: 10 passed.

### Task 2: User settings model

**Files:**
- Create: `src/user_settings.rs`
- Modify: `src/lib.rs` (add `pub mod user_settings;`)

**Interfaces:**
- Produces:
  - `pub const VERSION: u32 = 1;`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] #[serde(rename_all = "camelCase")] pub struct UserSettings { pub version: u32, pub language: String, pub appearance: String, pub projects: Vec<ProjectEntry> }`. `language` is `"en"` or `"sv"`. `appearance` is `"auto"`, `"light"` or `"dark"`.
  - `pub struct ProjectEntry { pub id: String, pub name: String, pub source: Source, pub last_opened: String, pub document: Option<String>, pub trusted: bool }` (camelCase JSON). `last_opened` is UTC RFC 3339.
  - `#[serde(tag = "kind", rename_all = "lowercase")] pub enum Source { Folder { path: String }, Browser { handle: String } }`
  - `impl Default for UserSettings` gives version 1, `"en"`, `"auto"` and no projects.
  - `pub fn parse(text: &str) -> Result<UserSettings, String>`. An error means the caller moves the file aside. A newer `version` is an error.
  - `impl UserSettings { pub fn to_json(&self) -> String; pub fn touch(&mut self, entry: ProjectEntry, now: &str); pub fn remove(&mut self, id: &str) -> bool; pub fn find(&self, id: &str) -> Option<&ProjectEntry>; pub fn find_source(&self, source: &Source) -> Option<&ProjectEntry> }`

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn defaults() { let s = UserSettings::default(); assert_eq!((s.language.as_str(), s.appearance.as_str(), s.projects.len()), ("en", "auto", 0)); }
#[test] fn corrupt_settings_fall_back_to_defaults() { assert!(parse("{not json").is_err()); assert!(parse(r#"{"version":9}"#).is_err()); }
#[test] fn touch_adds_then_moves_to_front() {
    let mut s = UserSettings::default();
    s.touch(entry("a", "/p/a"), "2026-12-01T00:00:00Z");
    s.touch(entry("b", "/p/b"), "2026-12-02T00:00:00Z");
    s.touch(entry("a2", "/p/a"), "2026-12-03T00:00:00Z"); // same source: updates "a", keeps its id
    assert_eq!(s.projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(s.projects[0].last_opened, "2026-12-03T00:00:00Z");
}
#[test] fn remove_only_drops_the_entry() { let mut s = UserSettings::default(); s.touch(entry("a", "/p/a"), "t"); assert!(s.remove("a")); assert!(!s.remove("a")); }
#[test] fn json_uses_the_spec_shape() {
    let mut s = UserSettings::default(); s.touch(entry("a", "/p/a"), "t");
    let v: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(v["projects"][0]["source"], serde_json::json!({"kind": "folder", "path": "/p/a"}));
    assert_eq!(v["projects"][0]["lastOpened"], "t");
}
// helper: fn entry(id, path) -> ProjectEntry with name "N", document None, trusted false
```

- [ ] **Step 2: Run them to see them fail.** Run `cargo test --locked -j 1 user_settings`.
- [ ] **Step 3: Implement the items listed under Interfaces.** `touch` matches on `source`. It keeps the existing `id` and `trusted`, replaces `name` and `document`, sets `last_opened` to `now`, and moves the entry to index 0.
- [ ] **Step 4: Run the tests to see them pass.** Run `cargo test --locked -j 1 user_settings`. Expected: 5 passed.

### Task 3: Project services read the dot file and serve settings

**Files:**
- Modify: `service/src/lib.rs` (add `#[path = "../../src/project_config.rs"] pub mod project_config;` and the same for `user_settings`)
- Modify: `service/src/config.rs`
- Modify: `service/src/http.rs`
- Test: `service/src/config.rs` `#[cfg(test)]`, `tests/test_desktop_project.py`

**Interfaces:**
- Consumes: Task 1 `parse`, `ProjectConfig`. Task 2 `UserSettings`, `parse`.
- Produces:
  - `impl Config { pub fn for_project(runtime: &Path, root: &Path, document: Option<&str>, settings: Option<PathBuf>) -> anyhow::Result<Self> }`
    - With a dot file: it uses the dot file's `document`, its `templates` as `template_directory`, and its `writerTemplates`.
    - Without one: it uses `document` (required) and sets `discover`.
    - A newer dot file version sets `read_only`.
    - Runtime handling (dist, gems, ruby, adapter) is as in `Config::desktop`. `Config::desktop(runtime, Some(..))` delegates to it. The bundled branch stays.
  - `Config.settings: Option<PathBuf>` (`#[arg(skip)]`, `pub`).
  - HTTP, only when `settings` is set:
    - `GET /api/settings` returns the `UserSettings` JSON.
    - `PUT /api/settings {"language","appearance"}` updates those two fields and writes the file.
    - `index.html` gets `<meta name="asciidoc-settings" content="{language,appearance as HTML-escaped JSON}">` next to the existing project meta.
    - When a language changes, the existing `language` callback still fires.

- [ ] **Step 1: Write the failing tests** in `config.rs`. Use `tempfile` to build a runtime like `test_desktop_project.py` does, and a project root with `notes/index.adoc`:
  - `dot_file_chooses_document_and_templates`: the dot file has `{"version":1,"document":"notes/index.adoc","templates":["styles"]}` and a `styles/` folder exists. Then `cfg.document == "notes/index.adoc"`, `template_directory == [root/styles]` and `!cfg.discover`.
  - `no_dot_file_discovers`: `for_project(.., Some("notes/index.adoc"), None)` gives `cfg.discover`.
  - `dot_file_with_escaping_template_is_refused`: `templates:["../x"]` gives an `Err` whose message contains `.asciidoc-editor.json`.
  - `newer_dot_file_opens_read_only`: `version: 2` gives `cfg.read_only`.
- [ ] **Step 2: Add failing HTTP tests** to `tests/test_desktop_project.py`. Extend `desktop_check` with an optional third argument `--settings PATH`.
  - `test_settings_round_trip`: GET returns the defaults. PUT `{"language":"sv","appearance":"dark"}` writes the file, and the index page meta contains `"language":"sv"`.
  - `test_settings_absent_without_path`: GET `/api/settings` returns 404.
- [ ] **Step 3: Run them to see them fail.** Run `cargo test --locked --manifest-path service/Cargo.toml -j 1 -- --test-threads=1 config` and `python3 -B -m unittest tests.test_desktop_project -v`.
- [ ] **Step 4: Implement `for_project`, the `settings` field and the two routes.** Writes go to a temporary file in the same folder, then a rename. Read errors make GET return defaults, and the file is not touched.
- [ ] **Step 5: Run both commands again.** Expected: all tests pass, including the existing ones.

### Task 4: The launcher in the service crate

**Files:**
- Create: `service/src/workspace.rs`, `service/src/launcher.rs`, `service/examples/launcher_check.rs`
- Modify: `service/src/lib.rs` (`pub use launcher::{Launcher, Desktop, FolderPurpose};`), `service/src/http.rs` (move the dist-serving block from `if !path.starts_with("/api/")` into `pub(crate) fn serve_dist(dist: &Path, name: &str, metas: &str) -> Result`, used by both servers)
- Test: `service/src/workspace.rs` `#[cfg(test)]`, `tests/test_launcher.py`

**Interfaces:**
- Consumes: Tasks 1 and 2.
- Produces (`workspace.rs`):
  - `pub struct FolderInfo { pub config: Option<Result<ProjectConfig, String>>, pub candidates: Vec<String> }`
  - `pub fn inspect(root: &Path) -> FolderInfo`. It walks with the same skip rules as `files.rs` (no dot folders, no links) and returns sorted relative document paths, using `/`.
  - `pub fn create(parent: &Path, title: &str) -> anyhow::Result<(PathBuf, ProjectConfig)>`. It makes `parent/<stem>/<stem>.adoc` containing `= {title}\n` and writes the dot file. It refuses an empty stem, and it refuses a folder that exists and isn't empty.
  - `pub fn write_config(root: &Path, config: &ProjectConfig) -> anyhow::Result<()>`
  - `pub fn load_settings(path: &Path) -> UserSettings`. An unreadable file is renamed to `settings.invalid.json` beside it, and defaults are returned.
  - `pub fn save_settings(path: &Path, settings: &UserSettings) -> anyhow::Result<()>`
  - `pub fn now() -> String` (UTC RFC 3339, using `std::time`, no new dependency)
- Produces (`launcher.rs`):
  - `pub enum FolderPurpose { Open, CreateIn, Locate }`
  - `pub trait Desktop: Send + Sync + 'static { fn choose_folder(&self, purpose: FolderPurpose) -> Option<PathBuf>; fn choose_file(&self) -> Option<PathBuf>; fn confirm_trust(&self, root: &Path) -> bool; fn open_project(&self, root: &Path, document: &str) -> Result<Option<String>, String>; fn language(&self, swedish: bool); }`
    - The `Option<String>` from `open_project` is a URL the launcher page should navigate to. Tauri returns `None` because it opened its own window.
  - `pub struct Launcher { /* url, shutdown */ } impl Launcher { pub fn start(dist: PathBuf, settings: PathBuf, desktop: Arc<dyn Desktop>) -> anyhow::Result<Self>; pub fn url(&self) -> &str }`
    - It uses the same `/_start/<token>` and cookie authorization as the desktop `Service`.
    - `index.html` gets `<meta name="asciidoc-launcher" content="/api/workspace">` and the settings meta.
  - HTTP API. Every opening route returns an `Outcome` JSON, one of:
    - `{"status":"cancelled"}`
    - `{"status":"opened","navigate":url|null}`
    - `{"status":"configure","token":t,"candidates":[..],"suggested":doc|null}`
    - `{"status":"refused","message":m}`

    The routes:
    - `GET /api/workspace` returns `{"settings":UserSettings,"available":{id:bool}}`.
    - `PUT /api/workspace/settings {"language","appearance"}` saves and calls `Desktop::language`.
    - `POST /api/workspace/open-folder` opens the `Open` dialog. It returns `configure` (no dot file), `refused` (bad dot file, or no documents) or `opened`.
    - `POST /api/workspace/configure {"token","document","save"}`. The token maps to a root the dialog chose, and expires on use. `save` writes the dot file. When it's false, `document` is stored in the entry.
    - `POST /api/workspace/create {"title"}` opens the `CreateIn` dialog.
    - `POST /api/workspace/projects/{id}/open`
    - `POST /api/workspace/projects/{id}/locate`
    - `DELETE /api/workspace/projects/{id}`
    - `POST /api/workspace/open-file` opens a project service rooted at the file's parent folder. It's not added to the list.
    - Before any `open_project`, the launcher asks `confirm_trust` once, when the entry isn't `trusted`. It then sets `trusted` and `touch`es the entry.
  - `launcher_check` example: `launcher_check <dist> <settings.json>`. It reads dialog answers line by line from the file named by `LAUNCHER_ANSWERS`, one per dialog call: a path or `cancel`. It confirms trust with `yes` or `no` lines. `open_project` starts a project `Service` with `Config::for_project` plus `--no-pdf` semantics and returns its URL. It prints the launcher URL, then waits on stdin.

- [ ] **Step 1: Write the failing unit tests** in `workspace.rs`:
  - `inspect_lists_documents_sorted`
  - `inspect_reads_dot_file`
  - `create_makes_folder_document_and_dot_file`: for the title "Field guide", it asserts that `field-guide/field-guide.adoc` starts with `= Field guide`.
  - `create_refuses_non_empty_folder`
  - `test_create_refuses_empty_title` (as a Rust test named `create_refuses_empty_title`)
  - `corrupt_settings_are_moved_aside`
- [ ] **Step 2: Write the failing HTTP tests** in `tests/test_launcher.py`, modeled on `test_desktop_project.py`, with a fake web folder and a temporary settings path:
  - `test_lists_defaults`
  - `test_open_folder_without_dot_file_configures_then_opens`: the answers are the folder, then `yes`. Then `configure` with `save: true` writes `.asciidoc-editor.json`, and the list has 1 entry.
  - `test_configure_token_is_single_use`
  - `test_bad_dot_file_is_refused`
  - `test_create_project_opens_and_lists_it`
  - `test_create_refuses_empty_title`
  - `test_missing_project_is_unavailable`: the folder is deleted after it's listed, so `available[id]` is false and opening it is `refused`.
  - `test_trust_asked_once`
  - `test_remove_keeps_files`
  - `test_open_file_is_not_listed`
  - `test_corrupt_settings_are_moved_aside`
  - `test_launcher_serves_no_project_files`: GET `/api/project`, `/api/project-files` and `/_ade-project/x` each return 404.
- [ ] **Step 3: Run them to see them fail.** Run `cargo test --locked --manifest-path service/Cargo.toml -j 1 -- --test-threads=1 workspace` and `cargo build --locked --manifest-path service/Cargo.toml --examples -j 1 && python3 -B -m unittest tests.test_launcher -v`.
- [ ] **Step 4: Implement `workspace.rs`, then `launcher.rs`, then the example.** The launcher holds `Mutex<UserSettings>` and `Mutex<HashMap<String, PathBuf>>` for configure tokens, and saves after every change.
- [ ] **Step 5: Run both commands again.** Expected: all pass, and the existing service tests still pass.

### Task 5: The Workspace port and the start screen view

**Files:**
- Create: `src/start/mod.rs`, `src/start/port.rs`, `src/start/desktop.rs`, `assets/start.css`
- Modify: `src/lib.rs` (`mod start;`), `index.html` (link `assets/start.css` like `workspace.css`), `assets/sv.tsv`

**Interfaces:**
- Consumes: Task 2 `UserSettings`. Task 4 HTTP API and `Outcome` JSON. `crate::project::Reply`.
- Produces:
  - `pub(crate) enum Outcome { Cancelled, Opened { navigate: Option<String> }, Configure { token: String, candidates: Vec<String>, suggested: Option<String> }, Refused(String) }`, plus `fn from_json(&JsValue) -> Result<Outcome, String>`
  - `pub(crate) struct WorkspaceState { pub settings: UserSettings, pub available: BTreeMap<String, bool> }`
  - `pub(crate) trait Workspace { fn load(&self) -> Reply<'_, WorkspaceState>; fn save_preferences<'a>(&'a self, language: &'a str, appearance: &'a str) -> Reply<'a, ()>; fn open_project<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome>; fn open_folder(&self) -> Reply<'_, Outcome>; fn configure<'a>(&'a self, token: &'a str, document: &'a str, save: bool) -> Reply<'a, Outcome>; fn create_project<'a>(&'a self, title: &'a str) -> Reply<'a, Outcome>; fn open_file(&self) -> Reply<'_, Outcome>; fn locate<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome>; fn remove<'a>(&'a self, id: &'a str) -> Reply<'a, ()>; }`
  - `start::desktop::DesktopWorkspace`: implements `Workspace` against `/api/workspace/*`, using `crate::http::{fetch, json, json_request, request}`.
  - `#[wasm_bindgen(js_name = mountStartScreen)] pub fn mount_start_screen(host: web_sys::HtmlElement) -> Result<(), JsValue>`. It picks the desktop adapter when `meta[name="asciidoc-launcher"]` is present, otherwise the browser adapter (Task 6). It installs `preferences` on `host`.
- View, using the labels in Global Constraints:
  - A **Recent projects** list. Each row shows the name and folder, is ordered as stored, and opens on click or Enter.
  - Unavailable rows show **Unavailable**, **Locate…** and **Remove from list**.
  - Buttons: **Open folder…**, **Create project…** (an inline form with **Project title**, **Create** and **Cancel**), **Open file…**.
  - A `Configure` outcome shows an inline form: **Main document** (a select over the candidates, preset to `suggested`), the checkbox **Save these settings in the project folder** (checked), **Open** and **Cancel**.
  - A `Refused` outcome shows its message in a `role="alert"` region.
  - The language and appearance controls reuse the existing preference controls from `preferences.rs`.
  - `Opened { navigate: Some(u) }` sets `location.href = u`.

- [ ] **Step 1: Write failing native unit tests** for `Outcome::from_json` and `WorkspaceState`: each `status` variant, an unknown status giving an `Err`, and `available` defaulting to false. Gate the JS-dependent parts with `cfg(target_arch = "wasm32")` so the pure parsing runs under `cargo test`.
- [ ] **Step 2: Run them to see them fail.** Run `cargo test --locked -j 1 start::`.
- [ ] **Step 3: Implement the port, the desktop adapter and the view. Add every new string to `assets/sv.tsv`.**
- [ ] **Step 4: Run the tests to see them pass.** Run `cargo test --locked -j 1`. Expected: all pass, including the existing 912 and the i18n placeholder check.

### Task 6: Browser adapter

**Files:**
- Modify: `assets/browser-folder.js`
- Create: `src/start/browser.rs`

**Interfaces:**
- Consumes: Task 5 `Workspace` and the `Outcome` JSON shapes, Task 2 settings JSON.
- Produces:
  - `window.adeWorkspace = { load(), savePreferences(language, appearance), openProject(id), openFolder(), configure(token, document, save), createProject(title), openFile(), locate(id), remove(id) }`. Each returns a Promise of the same JSON as the launcher route of the same meaning.
  - `src/start/browser.rs` `BrowserWorkspace`: implements `Workspace` by calling those functions.
- Storage:
  - The settings JSON lives in `localStorage["ade_settings"]`. Language and appearance must be read synchronously at startup (`preferences.rs`).
  - Folder handles live in the IndexedDB database `asciidoc-editor-workspace`, store `folders`, keyed by project id.
  - `Source` is `{"kind":"browser","handle":id}`.
  - The first load migrates the `ade_language` and `ade_theme` cookies into the settings.
- Behavior:
  - `openProject` calls `handle.requestPermission({mode:"readwrite"})`. If it's denied, it returns `refused`, and the entry stays in the list.
  - When permission is granted, it registers the folder with the existing `share()` and opens the main document with `window.adeOpenDocument(urlFor(document))`.
  - `available[id]` is true when a handle is stored.
  - `createProject` uses `showDirectoryPicker` for the parent, then `getDirectoryHandle(stem, {create:true})`. It refuses a non-empty folder and writes the document and the dot file.
  - `openFile` uses a hidden `<input type="file" accept=".adoc,.asciidoc,.asc,.ad,.txt">` and calls `window.adeOpenFile(name, text)`.
  - The folder walker lets `.asciidoc-editor.json` through at the root only, as a data file. It's never listed as a project file.
  - A dot file with a newer `version` opens the project read-only (the folder's `writable: false`), and shows the message from `ConfigError` or the version check.

- [ ] **Step 1: Write the failing browser check** `tests/compatibility/start-screen-workflows.mjs`. Use a Playwright context with a stubbed `window.showDirectoryPicker` that returns OPFS directories (`navigator.storage.getDirectory()`), as `browser-folder-workflows.mjs` already does. Cases:
  - `create project then reopen after reload`: create "Field guide", reload, and the row is listed. Opening it shows the heading "Field guide" and exactly one `.asciidoc-editor:not([hidden])`.
  - `folder without dot file asks for main document`: the folder has `a/one.adoc` and `b/two.asc`, so the **Main document** select has both. With **Save these settings in the project folder** checked, the dot file is written.
  - `bad dot file is refused`: an alert names `.asciidoc-editor.json`.
  - `missing project stays listed`: delete the stored handle, and the row shows **Unavailable**. **Remove from list** removes it.
  - `reopening an open project does not add a tab`
  - `open file is not listed`
  - `preferences persist across reload`: Swedish plus dark survive a reload.
- [ ] **Step 2: Run it to see it fail.** Run `node tests/compatibility/core.mjs start` after adding `["Start screen", "start-screen-workflows.mjs", [`--url=${url}`]]` to `checks` in `core.mjs`.
- [ ] **Step 3: Implement the adapter in `browser-folder.js` and `src/start/browser.rs`.**
- [ ] **Step 4: Run it to see it pass.** Expected: **PASS** for the start screen group. This needs Task 7's startup change, so run this step after Task 7 Step 3 if it fails only on the start screen not appearing.

### Task 7: Startup shows the start screen; tests open documents through it

**Files:**
- Modify:
  - `assets/workspace-tabs.js`: replace the startup listener.
  - `src/local_project.rs`: remove the `autosave "asciidoc-editor.source"` draft branch and the `data-asciidoc-review` branch.
  - `src/preferences.rs`
- Modify (tests):
  - `tests/compatibility/editor-workflow.mjs`
  - `tests/compatibility/run.mjs`: `inFreshEditor` and `open`
  - `browser-folder-workflows.mjs`, `preferences-workflows.mjs`, `workspace-workflows.mjs`
  - any other suite that waits for the startup **Rich text** button without opening a document (find them with `grep -l '"Rich text"' tests/compatibility/*.mjs`)

**Interfaces:**
- Consumes: Task 5 `mountStartScreen`.
- Produces:
  - `workspace-tabs.js` on `TrunkApplicationStarted`:
    - If `meta[name="asciidoc-project"]` is present or the URL has `folder=`, it calls `open(location.href)` as today.
    - Otherwise it creates `<div id="start-screen">`, calls `window.wasmBindings.mountStartScreen(div)`, and removes that div when the first tab is added.
  - `preferences.rs` reads in this order:
    - the `asciidoc-settings` meta (desktop windows)
    - then `localStorage["ade_settings"]`
    - then the old `ade_language` and `ade_theme` cookies, once, for migration

    It saves with `PUT /api/settings` when the meta is present, otherwise to `localStorage["ade_settings"]`.
  - `editor-workflow.mjs`: `export async function openFromStart(page, {name = "untitled.adoc", text = ""} = {})` waits for **Open file…**, sets the file chooser and waits for `.asciidoc-editor:not([hidden])`.

- [ ] **Step 1: Write the failing check.** In `start-screen-workflows.mjs`, add `startup shows no editor`: after `goto`, **Open file…** is visible and `.asciidoc-editor` count is 0.
- [ ] **Step 2: Run it to see it fail.** Run `node tests/compatibility/core.mjs start`.
- [ ] **Step 3: Implement the startup change, the `preferences.rs` change and the draft removal.**
- [ ] **Step 4: Update the suites.**
  - `inFreshEditor` calls `openFromStart(page)` before it waits for **Rich text**.
  - `open()` in `run.mjs` uses `openFromStart(page, {name, text})` instead of the draft's file input.
  - In each suite found by the grep, replace the startup wait with `openFromStart`.
- [ ] **Step 5: Run the core.** Run `node tests/compatibility/core.mjs`. Expected: no **FAIL** caused by more than one editor. Strict-mode violations ("resolved to 2 elements") are gone. Any remaining failure is reported to the user with its case id, not hidden.

### Task 8: Desktop app uses the launcher

**Files:**
- Modify: `src-tauri/src/main.rs`, `src-tauri/Cargo.toml` (only if a needed feature is missing)

**Interfaces:**
- Consumes:
  - Task 4 `Launcher::start(dist, settings, Arc<dyn Desktop>)` and `Desktop`.
  - Task 3 `Config::for_project` and `Config.settings`.
- Produces:
  - `struct App { launcher: Mutex<Option<Launcher>>, projects: Mutex<HashMap<PathBuf, String>> /* canonical root → window label */ }`, managed with `app.manage`.
  - `fn after_close(open_projects: usize, launcher_visible: bool) -> AfterClose` with `enum AfterClose { ShowLauncher, Quit, Nothing }`. It's a pure function, so it can be unit-tested. The rules:
    - Closing the last project window gives `ShowLauncher`.
    - Closing the launcher while no project window is open gives `Quit`.
    - Anything else gives `Nothing`.
  - `TauriDesktop`: implements `Desktop`.
    - The dialogs use the existing rfd calls and localized titles.
    - `confirm_trust` uses the existing "Open trusted project?" dialog.
    - `open_project`:
      - If the root is already open, it focuses that window and returns `Ok(None)`.
      - Otherwise it starts a `Service` with `Config::for_project(runtime, root, Some(document), Some(settings))`, opens a window with the existing `open_window`, records it, closes the launcher window and returns `Ok(None)`.
    - `language` keeps the existing `update_language`.
- Behavior:
  - Settings live in `app_config_dir()/settings.json`. On first run, if `language` exists there, its value seeds `UserSettings.language`.
  - Startup with `runtime/project.json` opens the bundled project as today. Otherwise it shows the launcher window (URL `launcher.url()`, title "AsciiDoc Editor").
  - **File › Open project…** shows or focuses the launcher window. It no longer runs `choose_project`.
  - Remove `choose_project`.

- [ ] **Step 1: Write the failing unit tests** in `main.rs`:
  - `after_close` covers each rule.
  - `same_root_focuses_existing_window`: extract `fn existing_window(projects: &HashMap<PathBuf, String>, root: &Path) -> Option<&str>` and test it.
- [ ] **Step 2: Run them to see them fail.** Run `cargo test --locked --manifest-path src-tauri/Cargo.toml -j 1`.
- [ ] **Step 3: Implement the items above.**
- [ ] **Step 4: Run the tests to see them pass**, plus the existing 2. Then run the app with `cargo tauri dev` (or the project's documented macOS run in `docs/development.md` **Run Tauri on macOS**) and check by hand:
  - The start screen appears.
  - **Create project…** opens a project window and closes the start screen.
  - Closing that window brings the start screen back.
  - Reopening the app lists the project.
  - Report what was and wasn't checked.

### Task 9: Remove the single-file build, update docs

**Files:**
- Modify: `tools/review/src/main.rs` (stop writing `AsciiDoc Editor.html`; `cargo review` builds the Windows ZIP, and `--windows` stays accepted), `tools/review/src/web.rs` (remove `offline()` and the `data-asciidoc-review` check and fixtures)
- Delete: `assets/review.adoc`, `tests/compatibility/offline-review-workflows.mjs`
- Modify: `tests/compatibility/core.mjs` (remove the "Single-file editor" check and the `review` variable), `README.md`, `docs/development.md`, `docs/asciidoc-compatibility.md`, `AGENTS.md` (repository map: `src/start/`, the launcher)

- [ ] **Step 1: Update the review tool's tests first.** Replace tests that expect the HTML with `review_without_windows_builds_the_zip_only`, or remove them where they only covered `offline()`. Run `cargo test --locked --manifest-path tools/review/Cargo.toml -j 1 -- --test-threads=1` and see it fail.
- [ ] **Step 2: Implement the removal.** Run the same command. Expected: all pass.
- [ ] **Step 3: Docs.**
  - README **Open a project** describes the start screen: **Open folder…**, **Create project…**, **Open file…**, the list and **Locate…**. It says what the reader sees after each step and explains `.asciidoc-editor.json` with a neutral example.
  - Remove the single-file build passages from README and `docs/development.md`.
  - Run `grep -rn "AsciiDoc Editor.html\|offline-review\|review.adoc" README.md docs tests tools src assets`. Expected: no matches outside `docs/superpowers/`.
- [ ] **Step 4: Final verification.** Run all of these:
  - `cargo test --locked -j 1`
  - `cargo test --locked --manifest-path service/Cargo.toml -j 1 -- --test-threads=1`
  - `cargo test --locked --manifest-path src-tauri/Cargo.toml -j 1`
  - `cargo test --locked --manifest-path tools/review/Cargo.toml -j 1 -- --test-threads=1`
  - `python3 tools/quiet-build.py build`
  - `python3 -B -m unittest tests.test_launcher tests.test_desktop_project -v`
  - `node tests/compatibility/core.mjs`

  Report each result. List any failure with its id and cause, and leave it in the report.
