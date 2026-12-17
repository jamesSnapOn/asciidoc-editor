#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tauri::{
    AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder,
    menu::{MenuBuilder, SubmenuBuilder},
    webview::NewWindowResponse,
};

type Selection = (PathBuf, PathBuf);
static WINDOW_ID: AtomicUsize = AtomicUsize::new(1);
static SWEDISH: AtomicBool = AtomicBool::new(false);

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

fn update_language(app: &AppHandle, swedish: bool) {
    if SWEDISH.swap(swedish, Ordering::Relaxed) == swedish {
        return;
    }
    if let Ok(menu) = file_menu(app) {
        let _ = app.set_menu(menu);
    }
    // The initial project picker runs before there is a webview to read cookies.
    if let Ok(folder) = app.path().app_config_dir() {
        let _ = std::fs::create_dir_all(&folder);
        let _ = std::fs::write(folder.join("language"), label("en", "sv"));
    }
}

fn error(message: &str) {
    MessageDialog::new()
        .set_title("AsciiDoc Editor")
        .set_level(MessageLevel::Error)
        .set_description(message)
        .show();
}

fn choose_project() -> Option<Selection> {
    let root = FileDialog::new()
        .set_title(label(
            "Choose the project folder containing your manuals, topics and images",
            "Välj projektmappen med manualer, avsnitt och bilder",
        ))
        .pick_folder()?;
    let documents = root.join("Documents");
    let file = FileDialog::new()
        .set_title(label(
            "Choose a manual in this project",
            "Välj en manual i projektet",
        ))
        .set_directory(if documents.is_dir() {
            &documents
        } else {
            &root
        })
        .add_filter(
            label("AsciiDoc documents", "AsciiDoc-dokument"),
            &["asc", "adoc", "asciidoc", "ad", "txt"],
        )
        .pick_file()?;
    if !file.starts_with(&root) {
        error(label(
            "Choose a manual inside the selected project folder.",
            "Välj en manual i den valda projektmappen.",
        ));
        return None;
    }
    let approved = MessageDialog::new()
        .set_title(label("Open trusted project?", "Litar du på projektet?"))
        .set_description(label(
            "Open {} with its local files and publishing templates?\n\nSave to project updates files in this folder. Only open projects you trust.",
            "Vill du öppna {} med tillhörande filer och publiceringsmallar?\n\nSpara i projektet ändrar filerna i mappen. Öppna bara projekt som du litar på."
        ).replace("{}", &root.to_string_lossy()))
        .set_buttons(MessageButtons::OkCancel)
        .show();
    (approved == MessageDialogResult::Ok).then_some((root, file))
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

fn launch(
    app: AppHandle,
    runtime: PathBuf,
    selected: Option<Selection>,
) -> Result<(asciidoc_project::Service, Url), String> {
    let config =
        asciidoc_project::Config::desktop(&runtime, selected).map_err(|e| format!("{e:#}"))?;
    let service = asciidoc_project::Service::start(config, move |sv| update_language(&app, sv))
        .map_err(|e| format!("{e:#}"))?;
    let start = Url::parse(service.url()).map_err(|e| e.to_string())?;
    Ok((service, start))
}

fn open_window(app: &AppHandle, service: asciidoc_project::Service, url: Url) -> tauri::Result<()> {
    let window_id = format!("editor-{}", WINDOW_ID.fetch_add(1, Ordering::Relaxed));
    let handle = app.clone();
    let origin = url.origin().ascii_serialization();
    let project_origin = origin.clone();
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
    Ok(())
}

fn open_project(app: &AppHandle, startup: bool) -> Result<(), String> {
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
    let selected = if startup && runtime.join("project.json").is_file() {
        None
    } else if let Some(pair) = choose_project() {
        Some(pair)
    } else {
        if startup {
            app.exit(0);
        }
        return Ok(());
    };
    let (service, url) = launch(app.clone(), runtime, selected)?;
    open_window(app, service, url).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .menu(|app| {
            if let Ok(folder) = app.path().app_config_dir() {
                SWEDISH.store(
                    std::fs::read_to_string(folder.join("language"))
                        .as_deref()
                        .ok()
                        == Some("sv"),
                    Ordering::Relaxed,
                );
            }
            file_menu(app)
        })
        .on_menu_event(|app, event| {
            if event.id() == "open-project" {
                let app = app.clone();
                std::thread::spawn(move || {
                    if let Err(message) = open_project(&app, false) {
                        error(&message);
                    }
                });
            }
        })
        .setup(|app| {
            if let Err(message) = open_project(app.handle(), true) {
                error(&message);
                app.handle().exit(1);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Could not start AsciiDoc Editor");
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
