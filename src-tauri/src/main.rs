#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use asciidoc_project::{
    Config, Desktop, FolderPurpose, Launcher, Service, user_settings::UserSettings, workspace,
};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    menu::{MenuBuilder, SubmenuBuilder},
    webview::NewWindowResponse,
};

static WINDOW_ID: AtomicUsize = AtomicUsize::new(1);
static SWEDISH: AtomicBool = AtomicBool::new(false);

/// The label of the start screen's window.
const LAUNCHER: &str = "launcher";
/// The user settings file in the app's config folder.
const SETTINGS: &str = "settings.json";
/// Where earlier versions kept the menu language, beside the settings file.
const OLD_LANGUAGE: &str = "language";

/// What the app keeps while it runs, managed with `app.manage`.
///
/// The start screen's window is made once and only hidden after that, because
/// the launcher's sign-in URL works only once. The windows recorded here are the
/// project and single-file windows.
#[derive(Default)]
struct App {
    /// The launcher server. It runs for as long as the app runs.
    launcher: Mutex<Option<Launcher>>,
    /// Canonical project root → the label of its window.
    projects: Mutex<HashMap<PathBuf, String>>,
    /// Labels of windows that show one file, not a project. A file window is
    /// never matched by folder and never listed.
    files: Mutex<HashSet<String>>,
    /// Set once the app has begun to quit. Windows closing after that are
    /// part of the teardown.
    exiting: AtomicBool,
}

impl App {
    /// The project and single-file windows that are open.
    fn open_windows(&self) -> usize {
        let projects = self.projects.lock().unwrap().len();
        projects + self.files.lock().unwrap().len()
    }

    /// Forgets a window that has closed and counts the windows that are left.
    /// The result never includes the window that closed.
    fn forget(&self, label: &str) -> usize {
        self.projects
            .lock()
            .unwrap()
            .retain(|_, window| window != label);
        self.files.lock().unwrap().remove(label);
        self.open_windows()
    }

    /// Notes that the app is quitting, by any route.
    fn exit_begins(&self) {
        self.exiting.store(true, Ordering::SeqCst);
    }

    fn exiting(&self) -> bool {
        self.exiting.load(Ordering::SeqCst)
    }
}

/// Which kind of window closed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Closing {
    Launcher,
    /// A project or single-file window.
    Project,
}

#[derive(Debug, PartialEq)]
enum AfterClose {
    ShowLauncher,
    /// Keep the start screen's window but hide it: the launcher's sign-in URL
    /// works only once.
    HideLauncher,
    Quit,
    /// Let the window close and do nothing more.
    Nothing,
}

/// What follows a closed window. `open_projects` counts the project and file
/// windows still open and `launcher_visible` says whether the start screen is
/// on show, both without the window that is closing. While the app is
/// `exiting`, every window simply closes.
fn after_close(
    closing: Closing,
    open_projects: usize,
    launcher_visible: bool,
    exiting: bool,
) -> AfterClose {
    match closing {
        _ if exiting => AfterClose::Nothing,
        Closing::Launcher if open_projects == 0 => AfterClose::Quit,
        Closing::Launcher => AfterClose::HideLauncher,
        Closing::Project if open_projects == 0 && !launcher_visible => AfterClose::ShowLauncher,
        Closing::Project => AfterClose::Nothing,
    }
}

/// The window already showing the project at `root`, a canonical path.
fn existing_window<'a>(projects: &'a HashMap<PathBuf, String>, root: &Path) -> Option<&'a str> {
    projects.get(root).map(String::as_str)
}

/// The menu language at startup, from the settings file in `dir`. When there
/// is no settings file yet, the language file of earlier versions seeds one.
fn startup_language(dir: &Path) -> bool {
    let file = dir.join(SETTINGS);
    if std::fs::symlink_metadata(&file).is_ok() {
        return workspace::load_settings(&file).language == "sv";
    }
    let old = std::fs::read_to_string(dir.join(OLD_LANGUAGE)).unwrap_or_default();
    let language = old.trim();
    if !matches!(language, "en" | "sv") {
        return false;
    }
    let settings = UserSettings {
        language: language.into(),
        ..UserSettings::default()
    };
    if let Err(e) = workspace::save_settings(&file, &settings) {
        eprintln!("The settings file could not be created: {e:#}");
    }
    language == "sv"
}

fn label(english: &'static str, swedish: &'static str) -> &'static str {
    if SWEDISH.load(Ordering::Relaxed) {
        swedish
    } else {
        english
    }
}

fn file_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let file = SubmenuBuilder::new(app, label("File", "Arkiv"))
        .text("open-project", label("Open project…", "Öppna projekt…"))
        .separator()
        .close_window_with_text(label("Close window", "Stäng fönster"))
        .quit_with_text(label("Quit", "Avsluta"))
        .build()?;
    MenuBuilder::new(app).item(&file).build()
}

/// Shows the menu in the writer's language. The settings file keeps the
/// choice; the start screen and project windows write it.
fn update_language(app: &AppHandle, swedish: bool) {
    if SWEDISH.swap(swedish, Ordering::Relaxed) == swedish {
        return;
    }
    if let Ok(menu) = file_menu(app) {
        let _ = app.set_menu(menu);
    }
}

fn error(message: &str) {
    MessageDialog::new()
        .set_title("AsciiDoc Editor")
        .set_level(MessageLevel::Error)
        .set_description(message)
        .show();
}

fn notice(message: &str) {
    MessageDialog::new()
        .set_title("AsciiDoc Editor")
        .set_level(MessageLevel::Info)
        .set_description(message)
        .show();
}

/// What to tell the writer when a project opens read-only. Only a dot file
/// from a newer editor makes a project window read-only.
fn newer_project_notice(config: &Config) -> Option<&'static str> {
    config.read_only.then(|| {
        label(
            ".asciidoc-editor.json was written by a newer version of the editor, so the project opens read-only.",
            ".asciidoc-editor.json skrevs av en nyare version av redigeraren, så projektet öppnas skrivskyddat.",
        )
    })
}

/// The `runtime` folder beside the executable, with the web build in it.
fn runtime() -> Result<PathBuf, String> {
    let runtime = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("runtime")))
        .ok_or(label(
            "Could not locate the editor folder.",
            "Det gick inte att hitta programmappen.",
        ))?;
    if !runtime.join("web/index.html").is_file() {
        return Err(label(
            "Extract the entire ZIP and keep the runtime folder next to AsciiDoc Editor.",
            "Packa upp hela zip-filen och behåll mappen runtime bredvid AsciiDoc Editor.",
        )
        .into());
    }
    Ok(runtime)
}

// A project has one native window. Only requests for its editor route
// may be passed to the tab manager, never blob URLs or other projects.
fn document_tab_script(origin: &str, url: &Url) -> Option<String> {
    if url.origin().ascii_serialization() != origin || url.path() != "/" {
        return None;
    }
    let href = serde_json::Value::String(url.to_string());
    Some(format!("window.adeOpenDocument({href})"))
}

/// Opens a window for the service and returns the window's label.
fn open_window(app: &AppHandle, service: Service, url: Url) -> tauri::Result<String> {
    let window_id = format!("editor-{}", WINDOW_ID.fetch_add(1, Ordering::Relaxed));
    let handle = app.clone();
    let origin = url.origin().ascii_serialization();
    let project_origin = origin.clone();
    let name = window_id.clone();
    WebviewWindowBuilder::new(app, window_id.clone(), WebviewUrl::External(url))
        .title(label("Opening AsciiDoc Editor", "Öppnar AsciiDoc Editor"))
        .inner_size(1360.0, 860.0)
        .min_inner_size(800.0, 560.0)
        .center()
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            url.origin().ascii_serialization() == origin || url.scheme() == "about"
        })
        .on_new_window(move |url, _| {
            // Keep the project service alive until the window closes.
            let _service = &service;
            // WebKit can follow target="_blank" from the sandboxed canvas
            // without delivering the click to the editor's listener.
            if let Some(script) = document_tab_script(&project_origin, &url)
                && let Some(editor) = handle.get_webview_window(&window_id)
                && editor.eval(script).is_err()
            {
                error(label(
                    "Could not open that document in the project.",
                    "Det gick inte att öppna dokumentet i projektet.",
                ));
            }
            NewWindowResponse::Deny
        })
        .on_document_title_changed(|window, title| {
            if title.ends_with(" — AsciiDoc Editor") {
                let _ = window.set_title(&title);
            }
        })
        .build()?;
    Ok(name)
}

/// Starts a project service and opens its window. Returns the window's label.
fn start_window(app: &AppHandle, config: Config) -> Result<String, String> {
    let handle = app.clone();
    let service = Service::start(config, move |sv| update_language(&handle, sv))
        .map_err(|e| format!("{e:#}"))?;
    let url = Url::parse(service.url()).map_err(|e| e.to_string())?;
    open_window(app, service, url).map_err(|e| e.to_string())
}

/// The start screen's window. It loads at startup, hidden when the bundled
/// project opens instead, and is hidden rather than closed after that.
fn launcher_window(app: &AppHandle, url: Url, visible: bool) -> tauri::Result<()> {
    let origin = url.origin().ascii_serialization();
    WebviewWindowBuilder::new(app, LAUNCHER, WebviewUrl::External(url))
        .title("AsciiDoc Editor")
        .inner_size(960.0, 720.0)
        .min_inner_size(640.0, 480.0)
        .center()
        .visible(visible)
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            url.origin().ascii_serialization() == origin || url.scheme() == "about"
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()?;
    Ok(())
}

/// Shows and focuses the start screen. False when it has no window.
fn show_launcher(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window(LAUNCHER) else {
        return false;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    true
}

fn hide_launcher(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LAUNCHER) {
        let _ = window.hide();
    }
}

/// The launcher's dialogs and windows. The launcher calls these methods on its
/// own worker threads, never on the main thread: rfd runs each dialog on the
/// main thread and waits for it, and Tauri sends window changes to the main
/// thread's event loop.
struct TauriDesktop {
    app: AppHandle,
    runtime: PathBuf,
    settings: PathBuf,
}

impl Desktop for TauriDesktop {
    fn choose_folder(&self, purpose: FolderPurpose) -> Option<PathBuf> {
        let title = match purpose {
            FolderPurpose::Open => label(
                "Choose the project folder that contains your documents and the files they use",
                "Välj projektmappen med dina dokument och filerna de använder",
            ),
            FolderPurpose::CreateIn => label(
                "Choose the folder to create the project in",
                "Välj mappen där projektet ska skapas",
            ),
            FolderPurpose::Locate => label(
                "Choose where the project folder is now",
                "Välj var projektmappen finns nu",
            ),
        };
        FileDialog::new().set_title(title).pick_folder()
    }

    fn choose_file(&self) -> Option<PathBuf> {
        FileDialog::new()
            .set_title(label(
                "Choose the document to open",
                "Välj dokumentet som ska öppnas",
            ))
            .add_filter(
                label("AsciiDoc documents", "AsciiDoc-dokument"),
                &["asc", "adoc", "asciidoc", "ad", "txt"],
            )
            .pick_file()
    }

    fn confirm_trust(&self, root: &Path) -> bool {
        let approved = MessageDialog::new()
            .set_title(label("Open trusted project?", "Litar du på projektet?"))
            .set_description(label(
                "Open {} with its local files and publishing templates?\n\nSave to project updates files in this folder. Only open projects you trust.",
                "Vill du öppna {} med tillhörande filer och publiceringsmallar?\n\nSpara i projektet ändrar filerna i mappen. Öppna bara projekt som du litar på."
            ).replace("{}", &root.to_string_lossy()))
            .set_buttons(MessageButtons::OkCancel)
            .show();
        approved == MessageDialogResult::Ok
    }

    fn open_project(&self, root: &Path, document: &str) -> Result<Option<String>, String> {
        let state = self.app.state::<App>();
        let open = existing_window(&state.projects.lock().unwrap(), root).map(str::to_owned);
        if let Some(window) = open.and_then(|label| self.app.get_webview_window(&label)) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            hide_launcher(&self.app);
            return Ok(None);
        }
        let config = Config::for_project(
            &self.runtime,
            root,
            Some(document),
            Some(self.settings.clone()),
        )
        .map_err(|e| format!("{e:#}"))?;
        let read_only = newer_project_notice(&config);
        let window = start_window(&self.app, config)?;
        state
            .projects
            .lock()
            .unwrap()
            .insert(root.to_owned(), window);
        hide_launcher(&self.app);
        if let Some(message) = read_only {
            // The launcher waits for this call to return, so the note gets
            // its own thread, which rfd hands to the main thread.
            std::thread::spawn(move || notice(message));
        }
        Ok(None)
    }

    fn open_file(&self, file: &Path) -> Result<Option<String>, String> {
        let config = Config::for_file(&self.runtime, file, Some(self.settings.clone()))
            .map_err(|e| format!("{e:#}"))?;
        let window = start_window(&self.app, config)?;
        self.app.state::<App>().files.lock().unwrap().insert(window);
        hide_launcher(&self.app);
        Ok(None)
    }

    fn language(&self, swedish: bool) {
        update_language(&self.app, swedish);
    }
}

/// The bundled project's config, worked out from `runtime/project.json` as
/// before. Its window keeps the language and appearance in the user settings
/// file, like any project window, but the project is never listed.
fn bundled_config(runtime: &Path, settings: PathBuf) -> Result<Config, String> {
    let mut config = Config::desktop(runtime, None).map_err(|e| format!("{e:#}"))?;
    config.settings = Some(settings);
    Ok(config)
}

/// Starts the launcher and shows the start screen, or opens the bundled
/// project when `runtime/project.json` is present, as before.
fn start(app: &AppHandle) -> Result<(), String> {
    let runtime = runtime()?;
    let bundled = runtime.join("project.json").is_file();
    let settings = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join(SETTINGS);
    let settings_file = settings.clone();
    let desktop = TauriDesktop {
        app: app.clone(),
        runtime: runtime.clone(),
        settings: settings.clone(),
    };
    let launched = Launcher::start(runtime.join("web"), settings, Arc::new(desktop))
        .map_err(|e| format!("{e:#}"))
        .and_then(|launcher| {
            let url = Url::parse(launcher.url()).map_err(|e| e.to_string())?;
            *app.state::<App>().launcher.lock().unwrap() = Some(launcher);
            launcher_window(app, url, !bundled).map_err(|e| e.to_string())
        });
    if !bundled {
        return launched;
    }
    if let Err(message) = launched {
        // The bundled project still opens. Open project shows an error.
        eprintln!("The start screen is unavailable: {message}");
    }
    let config = bundled_config(&runtime, settings_file)?;
    let root = config.project_root.clone();
    let window = start_window(app, config)?;
    app.state::<App>()
        .projects
        .lock()
        .unwrap()
        .insert(root, window);
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .manage(App::default())
        .menu(|app| {
            if let Ok(folder) = app.path().app_config_dir() {
                SWEDISH.store(startup_language(&folder), Ordering::Relaxed);
            }
            file_menu(app)
        })
        .on_menu_event(|app, event| {
            if event.id() == "open-project" && !show_launcher(app) {
                std::thread::spawn(|| {
                    error(label(
                        "The start screen is unavailable. Quit and start AsciiDoc Editor again.",
                        "Startskärmen är inte tillgänglig. Avsluta och starta AsciiDoc Editor igen.",
                    ))
                });
            }
        })
        .on_window_event(|window, event| {
            let app = window.app_handle();
            let state = app.state::<App>();
            match event {
                WindowEvent::CloseRequested { api, .. } if window.label() == LAUNCHER => {
                    let open = state.open_windows();
                    match after_close(Closing::Launcher, open, false, state.exiting()) {
                        AfterClose::Quit => {
                            state.exit_begins();
                            app.exit(0);
                        }
                        AfterClose::HideLauncher => {
                            api.prevent_close();
                            let _ = window.hide();
                        }
                        AfterClose::ShowLauncher | AfterClose::Nothing => {}
                    }
                }
                WindowEvent::Destroyed if window.label() != LAUNCHER => {
                    let open = state.forget(window.label());
                    let visible = app
                        .get_webview_window(LAUNCHER)
                        .and_then(|launcher| launcher.is_visible().ok())
                        .unwrap_or(false);
                    if after_close(Closing::Project, open, visible, state.exiting())
                        == AfterClose::ShowLauncher
                    {
                        show_launcher(app);
                    }
                }
                _ => {}
            }
        })
        .setup(|app| {
            if let Err(message) = start(app.handle()) {
                error(&message);
                app.state::<App>().exit_begins();
                app.handle().exit(1);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Could not start AsciiDoc Editor")
        .run(|app, event| {
            // Quit from the menu, Cmd+Q, app.exit or the system: windows that
            // close from now on are part of the teardown.
            if let RunEvent::ExitRequested { .. } | RunEvent::Exit = event {
                app.state::<App>().exit_begins();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "http://127.0.0.1:12345";

    #[test]
    fn project_link_opens_in_the_existing_workspace() {
        let url = Url::parse(&format!(
            "{ORIGIN}/?from=topics%2Fintro.asc&include=..%2Fnight%20shift.adoc#checks"
        ))
        .unwrap();
        assert_eq!(
            document_tab_script(ORIGIN, &url),
            Some(format!(r#"window.adeOpenDocument("{url}")"#))
        );
    }

    #[test]
    fn closing_the_last_project_window_shows_the_launcher() {
        assert_eq!(
            after_close(Closing::Project, 0, false, false),
            AfterClose::ShowLauncher
        );
    }

    #[test]
    fn closing_the_launcher_without_project_windows_quits() {
        assert_eq!(
            after_close(Closing::Launcher, 0, false, false),
            AfterClose::Quit
        );
    }

    #[test]
    fn closing_the_launcher_with_projects_open_hides_it() {
        for open in [1, 3] {
            assert_eq!(
                after_close(Closing::Launcher, open, false, false),
                AfterClose::HideLauncher
            );
        }
    }

    #[test]
    fn other_closes_change_nothing() {
        for (open, visible) in [
            // Another project window is still open.
            (1, false),
            (2, true),
            // The start screen is already on show.
            (0, true),
        ] {
            assert_eq!(
                after_close(Closing::Project, open, visible, false),
                AfterClose::Nothing,
                "{open} {visible}"
            );
        }
    }

    #[test]
    fn windows_closing_while_the_app_quits_change_nothing() {
        // Quit tears every window down: the start screen must not come
        // back, be kept open hidden, or ask to quit again.
        for closing in [Closing::Project, Closing::Launcher] {
            for open in [0, 1, 2] {
                for visible in [false, true] {
                    assert_eq!(
                        after_close(closing, open, visible, true),
                        AfterClose::Nothing,
                        "{closing:?} {open} {visible}"
                    );
                }
            }
        }
    }

    #[test]
    fn quitting_is_remembered() {
        let app = App::default();
        assert!(!app.exiting());
        app.exit_begins();
        assert!(app.exiting());
    }

    #[test]
    fn same_root_focuses_existing_window() {
        let mut projects = HashMap::new();
        projects.insert(PathBuf::from("/work/field guide"), "editor-3".to_owned());
        projects.insert(PathBuf::from("/work/handbook"), "editor-4".to_owned());
        assert_eq!(
            existing_window(&projects, Path::new("/work/field guide")),
            Some("editor-3")
        );
        assert_eq!(existing_window(&projects, Path::new("/work/notes")), None);
        // A folder inside an open project is a project of its own.
        assert_eq!(
            existing_window(&projects, Path::new("/work/handbook/chapters")),
            None
        );
    }

    #[test]
    fn a_closed_window_is_not_counted() {
        let app = App::default();
        app.projects
            .lock()
            .unwrap()
            .insert(PathBuf::from("/work/handbook"), "editor-1".into());
        app.files.lock().unwrap().insert("editor-2".into());
        app.files.lock().unwrap().insert("editor-3".into());
        assert_eq!(app.open_windows(), 3);
        // The count handed to after_close leaves out the window that closes.
        assert_eq!(app.forget("editor-2"), 2);
        assert_eq!(app.forget("editor-1"), 1);
        assert!(app.projects.lock().unwrap().is_empty());
        // The start screen and unknown windows are not project windows.
        assert_eq!(app.forget(LAUNCHER), 1);
        assert_eq!(app.forget("editor-3"), 0);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ade-tauri-{name}-{}-{}",
            std::process::id(),
            WINDOW_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_old_language_file_seeds_new_settings() {
        let dir = scratch("seed");
        std::fs::write(dir.join("language"), "sv").unwrap();
        assert!(startup_language(&dir));
        let saved = asciidoc_project::workspace::load_settings(&dir.join(SETTINGS));
        assert_eq!(saved.language, "sv");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn existing_settings_win_over_the_old_language_file() {
        let dir = scratch("kept");
        std::fs::write(dir.join("language"), "sv").unwrap();
        let settings = UserSettings {
            appearance: "dark".into(),
            ..UserSettings::default()
        };
        asciidoc_project::workspace::save_settings(&dir.join(SETTINGS), &settings).unwrap();
        assert!(!startup_language(&dir));
        let saved = asciidoc_project::workspace::load_settings(&dir.join(SETTINGS));
        assert_eq!(
            (saved.language.as_str(), saved.appearance.as_str()),
            ("en", "dark")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn without_any_file_the_menu_is_english_and_nothing_is_written() {
        let dir = scratch("empty");
        assert!(!startup_language(&dir));
        assert!(!dir.join(SETTINGS).exists());
        // An unknown value in the old file is ignored.
        std::fs::write(dir.join("language"), "de").unwrap();
        assert!(!startup_language(&dir));
        assert!(!dir.join(SETTINGS).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_bundled_project_keeps_preferences_in_the_settings_file() {
        // An extracted ZIP: the runtime folder beside a bundled project.
        let app = scratch("bundled");
        std::fs::create_dir_all(app.join("runtime")).unwrap();
        std::fs::create_dir_all(app.join("night shift")).unwrap();
        std::fs::write(app.join("night shift/log.adoc"), "= Log\n").unwrap();
        std::fs::write(
            app.join("runtime/project.json"),
            r#"{"root":"night shift","document":"log.adoc","themes":[]}"#,
        )
        .unwrap();
        let settings = app.join("config").join(SETTINGS);
        match bundled_config(&app.join("runtime"), settings.clone()) {
            Ok(config) => {
                assert_eq!(config.settings, Some(settings));
                assert_eq!(config.document, "log.adoc");
                assert!(config.project_root.ends_with("night shift"));
            }
            // The bundled config looks for Ruby on PATH outside Windows.
            Err(message) if message.contains("Ruby is missing") => {
                println!("Skipped bundled config check: ruby is not on PATH")
            }
            Err(message) => panic!("{message}"),
        }
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn a_project_from_a_newer_editor_says_it_is_read_only() {
        let app = scratch("newer");
        std::fs::create_dir_all(app.join("runtime/web")).unwrap();
        for (name, version) in [("current", 1), ("newer", 3)] {
            let root = app.join(name);
            std::fs::create_dir_all(root.join("text")).unwrap();
            std::fs::write(root.join("text/main.adoc"), "= Main\n").unwrap();
            std::fs::write(
                root.join(".asciidoc-editor.json"),
                format!(r#"{{"version":{version},"document":"text/main.adoc"}}"#),
            )
            .unwrap();
        }
        let open =
            |name: &str| Config::for_project(&app.join("runtime"), &app.join(name), None, None);
        match (open("current"), open("newer")) {
            (Ok(current), Ok(newer)) => {
                assert_eq!(newer_project_notice(&current), None);
                let notice = newer_project_notice(&newer).unwrap();
                assert!(notice.starts_with(".asciidoc-editor.json "), "{notice}");
                assert!(notice.contains("read-only"), "{notice}");
            }
            (Err(e), _) | (_, Err(e)) if format!("{e:#}").contains("Ruby is missing") => {
                println!("Skipped newer project notice check: ruby is not on PATH")
            }
            (Err(e), _) | (_, Err(e)) => panic!("{e:#}"),
        }
        std::fs::remove_dir_all(app).unwrap();
    }

    /// One HTTP/1.1 request to the service; the answer as text.
    fn http(url: &Url, request: &str, cookie: &str, body: &str) -> String {
        use std::io::{Read, Write};
        let host = format!("127.0.0.1:{}", url.port().unwrap());
        let mut stream = std::net::TcpStream::connect(&host).unwrap();
        write!(
            stream,
            "{request} HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_bundled_window_reads_and_saves_the_settings_file() {
        let app = scratch("bundled-serve");
        std::fs::create_dir_all(app.join("runtime/web")).unwrap();
        std::fs::write(
            app.join("runtime/web/index.html"),
            "<!doctype html><html><head></head><body></body></html>",
        )
        .unwrap();
        std::fs::create_dir_all(app.join("manual")).unwrap();
        std::fs::write(app.join("manual/guide.asc"), "= Guide\n").unwrap();
        std::fs::write(
            app.join("runtime/project.json"),
            r#"{"root":"manual","document":"guide.asc","themes":[]}"#,
        )
        .unwrap();
        let settings = app.join("config").join(SETTINGS);
        let chosen = UserSettings {
            language: "sv".into(),
            appearance: "dark".into(),
            ..UserSettings::default()
        };
        asciidoc_project::workspace::save_settings(&settings, &chosen).unwrap();
        let mut config = match bundled_config(&app.join("runtime"), settings) {
            Ok(config) => config,
            Err(message) if message.contains("Ruby is missing") => {
                println!("Skipped bundled service check: ruby is not on PATH");
                return;
            }
            Err(message) => panic!("{message}"),
        };
        config.no_pdf = true;
        config.typst_adapter = None;
        let service = Service::start(config, |_| {}).unwrap();
        let url = Url::parse(service.url()).unwrap();
        // The window signs in once and keeps the cookie.
        let start = http(&url, &format!("GET {}", url.path()), "", "");
        assert!(start.starts_with("HTTP/1.1 303"), "{start}");
        let cookie = start
            .lines()
            .find_map(|line| line.strip_prefix("set-cookie: "))
            .and_then(|value| value.split(';').next())
            .unwrap()
            .to_owned();
        let page = http(&url, "GET /", &cookie, "");
        assert!(page.contains(r#"<meta name="asciidoc-settings""#), "{page}");
        assert!(
            page.contains("&quot;language&quot;:&quot;sv&quot;"),
            "{page}"
        );
        let read = http(&url, "GET /api/settings", &cookie, "");
        assert!(read.starts_with("HTTP/1.1 200"), "{read}");
        assert!(read.contains(r#""appearance":"dark""#), "{read}");
        let saved = http(&url, "PUT /api/settings", &cookie, r#"{"language":"en"}"#);
        assert!(saved.starts_with("HTTP/1.1 200"), "{saved}");
        let file = asciidoc_project::workspace::load_settings(&app.join("config").join(SETTINGS));
        assert_eq!(
            (file.language.as_str(), file.appearance.as_str()),
            ("en", "dark")
        );
        // The bundled project is never listed.
        assert!(file.projects.is_empty());
        drop(service);
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn previews_and_unrelated_urls_do_not_open_document_tabs() {
        for href in [
            "blob:http://127.0.0.1:12345/preview",
            "http://127.0.0.1:54321/?from=guide.asc&include=topic.adoc",
            "blob:http://127.0.0.1:54321/preview",
            "http://127.0.0.1:12345/api/project",
            "https://example.org/",
        ] {
            assert!(document_tab_script(ORIGIN, &Url::parse(href).unwrap()).is_none());
        }
    }
}
