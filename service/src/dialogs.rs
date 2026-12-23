//! The start screen's native dialogs, shared by the desktop app and
//! `cargo project`. On macOS, a program without an app event loop must call
//! them on its main thread.
use crate::FolderPurpose;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use std::path::{Path, PathBuf};

fn label(swedish: bool, en: &'static str, sv: &'static str) -> &'static str {
    if swedish { sv } else { en }
}

/// Asks for a folder. `None` when the writer cancels.
pub fn choose_folder(purpose: FolderPurpose, swedish: bool) -> Option<PathBuf> {
    let title = match purpose {
        FolderPurpose::Open => label(
            swedish,
            "Choose the project folder that contains your documents and the files they use",
            "Välj projektmappen med dina dokument och filerna de använder",
        ),
        FolderPurpose::CreateIn => label(
            swedish,
            "Choose the folder to create the project in",
            "Välj mappen där projektet ska skapas",
        ),
        FolderPurpose::Locate => label(
            swedish,
            "Choose where the project folder is now",
            "Välj var projektmappen finns nu",
        ),
    };
    FileDialog::new().set_title(title).pick_folder()
}

/// Asks for one AsciiDoc file. `None` when the writer cancels.
pub fn choose_file(swedish: bool) -> Option<PathBuf> {
    FileDialog::new()
        .set_title(label(
            swedish,
            "Choose the document to open",
            "Välj dokumentet som ska öppnas",
        ))
        .add_filter(
            label(swedish, "AsciiDoc documents", "AsciiDoc-dokument"),
            &["asc", "adoc", "asciidoc", "ad", "txt"],
        )
        .pick_file()
}

/// Asks whether to trust the project in `root`.
pub fn confirm_trust(root: &Path, swedish: bool) -> bool {
    let question = label(
        swedish,
        "Open {} with its local files and publishing templates?\n\nSave to project updates files in this folder. Only open projects you trust.",
        "Vill du öppna {} med tillhörande filer och publiceringsmallar?\n\nSpara i projektet ändrar filerna i mappen. Öppna bara projekt som du litar på.",
    );
    MessageDialog::new()
        .set_title(label(
            swedish,
            "Open trusted project?",
            "Litar du på projektet?",
        ))
        .set_description(question.replace("{}", &root.to_string_lossy()))
        .set_buttons(MessageButtons::OkCancel)
        .show()
        == MessageDialogResult::Ok
}
