#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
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

/// One private loopback origin per open project. Its windows share the service,
/// including its file locks. The child's stdin closes when the host exits.
struct Project {
    child: Child,
    origin: String,
}

impl Drop for Project {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

fn launch(
    app: AppHandle,
    runtime: PathBuf,
    selected: Option<Selection>,
) -> Result<(Arc<Project>, Url), String> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut python = Command::new(runtime.join("python/python.exe"));
        python.creation_flags(0x08000000); // CREATE_NO_WINDOW
        python
    };
    #[cfg(not(windows))]
    let mut command = Command::new("python3");
    command
        .current_dir(&runtime)
        .args(["-B", "-X", "utf8"])
        .arg(runtime.join("tools/pdf-preview.py"))
        .arg("--portable");
    if let Some((root, file)) = selected {
        command.arg(root).arg(file);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            label(
                "Could not start the project service. Extract the complete editor ZIP first.",
                "Det gick inte att starta projekttjänsten. Packa upp hela zip-filen först.",
            )
        })?;
    let output = child.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(output).lines().map_while(Result::ok);
        if let Some(line) = lines.next() {
            let _ = sender.send(line);
        }
        drop(sender);
        for line in lines {
            match line.as_str() {
                "language sv" => update_language(&app, true),
                "language en" => update_language(&app, false),
                _ => {}
            }
        }
    });
    let start = receiver
        .recv_timeout(Duration::from_secs(45))
        .ok()
        .and_then(|line| Url::parse(line.trim()).ok())
        .filter(|url| {
            url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && url.port().is_some()
                && url.path().starts_with("/_start/")
        });
    let Some(start) = start else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(label("The project could not start. Check the manual, the publishing runtime and the extracted project folder.", "Det gick inte att öppna projektet. Kontrollera manualen, publiceringsverktygen och den uppackade projektmappen.").into());
    };
    let origin = start.origin().ascii_serialization();
    Ok((Arc::new(Project { child, origin }), start))
}

fn open_window(app: &AppHandle, project: Arc<Project>, url: Url) -> tauri::Result<()> {
    let window_id = format!("editor-{}", WINDOW_ID.fetch_add(1, Ordering::Relaxed));
    let handle = app.clone();
    let origin = project.origin.clone();
    let title = if url.scheme() == "blob" {
        label(
            "PDF preview — AsciiDoc Editor",
            "Förhandsvisning av PDF — AsciiDoc Editor",
        )
    } else {
        label("Opening AsciiDoc Editor", "Öppnar AsciiDoc Editor")
    };
    WebviewWindowBuilder::new(app, window_id, WebviewUrl::External(url))
        .title(title)
        .inner_size(1360.0, 860.0)
        .min_inner_size(800.0, 560.0)
        .center()
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            url.origin().ascii_serialization() == origin || url.scheme() == "about"
        })
        .on_new_window(move |url, _| {
            // Create a managed editor window rather than allowing WebView2
            // to hand project links (and their session) to the system browser.
            if url.origin().ascii_serialization() == project.origin
                && (url.path() == "/" || url.scheme() == "blob")
            {
                let app = handle.clone();
                let session = project.clone();
                std::thread::spawn(move || {
                    if open_window(&app, session, url).is_err() {
                        error(label(
                            "Could not open that document in the project.",
                            "Det gick inte att öppna dokumentet i projektet.",
                        ));
                    }
                });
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
    if !runtime.join("tools/pdf-preview.py").is_file() {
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
    let (project, url) = launch(app.clone(), runtime, selected)?;
    open_window(app, project, url).map_err(|e| e.to_string())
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
