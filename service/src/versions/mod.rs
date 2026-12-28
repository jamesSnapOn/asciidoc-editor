//! Versions of a project, for a writer who doesn't know that Git keeps them.
//!
//! `git` is the only code that starts Git. `state` reads how a project stands,
//! `record` adds versions, and `restore` brings old files back. What they say to
//! the writer never has a Git word.
use crate::{Config, user_settings::Writer, versions::model::Version};
use hyper::body::Bytes;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

mod address;
mod api;
mod back;
mod content;
#[path = "../../../src/versions/diff.rs"]
mod diff;
/// The only code that starts Git.
mod git;
mod history;
mod known;
mod letters;
mod locks;
#[path = "../../../src/versions/model.rs"]
mod model;
mod names;
mod record;
mod restore;
mod sections;
mod start;
mod state;
mod store;
#[cfg(test)]
mod tests;
mod uses;

pub(crate) use api::{Api, LARGEST_REQUEST};
pub(crate) use git::Git;
pub(crate) use record::check_writer;

// Shown to the writer, and translated in assets/sv.tsv. A list of files takes
// the place of `{}`.
const NEEDS_LFS: &str = "These files need Git LFS, which isn't installed: {}";
const NEEDS_PROGRAM: &str = "These files need a program that the editor doesn't run: {}";
// What the writer can do then. It follows NEEDS_PROGRAM and CHANGED_BY_RULES,
// and depends on what the files stopped.
const SAVE_REST: &str = ". Clear their boxes to save the rest.";
const RESTORE_REST: &str = ". Clear their boxes to restore the rest.";
const UNDO_FIRST: &str = ". Every change is saved before anything is restored. Undo the changes in these files, or move new files out of the project folder. Then try again.";
const OTHER_FOLDER: &str = "This project's history belongs to another folder.";
const OTHER_TOOL: &str =
    "This project was changed by another program, so its versions can't be changed here.";
const CHANGED_SINCE: &str = "This project was changed by another program, and it has later changes that the other program hasn't saved. Undo them, or save them with that program. Then you can go back to the project's own versions.";
const UNFINISHED: &str = "Another program has started a change in this project and not finished it. Finish it there first.";
const BUSY: &str = "Another program is working with this project's history. Try again in a moment.";
const NOTHING_CHANGED: &str = "Nothing has changed since the last version.";
const NOT_ON: &str = "Versions aren't turned on for this project.";
const HAS_HISTORY: &str = "This project already has a history.";
const CANT_RETURN: &str = "The project couldn't go back to its own versions.";
const IN_THE_WAY: &str =
    "These files are in the way of the project's own versions. Move them, then try again: {}";
const NEWER_SETTINGS: &str =
    ".asciidoc-editor.json was written by a newer editor, so it is left unchanged";
const NO_VERSION: &str = "This version isn't in the project's history.";
const NOT_READABLE: &str = "This file can't be read from a version: {}";
const NOT_HERE: &str = "This file isn't on this computer: {}";
const TOO_LARGE: &str = "This file is too large to show: {}";
const NOT_IN_VERSION: &str = "This file isn't in that version: {}";
const ALREADY: &str = "These files already look like that version.";
const CANT_RESTORE: &str = "The files couldn't be restored, so nothing was changed.";
const NOT_KEPT: &str = "These files can't be restored, because what is in their place can't be saved as a version first: {}. Clear their boxes to restore the rest.";
const CHANGED_MEANWHILE: &str =
    "Another program changed this file, so nothing was restored. Try again: {}";
const NOT_PUT_BACK: &str =
    "These files couldn't be put back. The last version has them as they were: {}";
const CHANGED_BY_RULES: &str = "This project's rules for text would damage these files, so they can't be saved as a version: {}";
const OTHER_LETTERS: &str = "These files can't be restored, because the name of their folder now has other capital letters: {}";
const TOO_MANY: &str = "These files are too large to restore together. Choose fewer files.";
const BAD_NOTE: &str = "Describe what changed on one line, with at most 200 characters.";
const BAD_PROJECT_NAME: &str = "Enter a project name on one line.";
const NO_WRITER: &str = "Enter your name.";
const UNKNOWN_WRITER: &str = "Enter your name first.";
const TOO_MANY_NAMES: &str = "These are too many files at once. Choose fewer files.";
const BAD_WRITER: &str = "Your name or email has a character that can't be used.";

/// The note of the version that `start` records.
const FIRST_VERSION: &str = "First version";
/// The notes of the versions that `restore` records. The note of the restored
/// version takes the place of `{}`.
const BEFORE_RESTORING: &str = "Before restoring";
const RESTORED: &str = "Restored “{}”";

/// The line of versions to work on, as its full name in the history.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line(String);

/// An HTTP status and a sentence for the writer, which never has a Git word.
#[derive(Debug, PartialEq)]
pub(crate) struct Problem(pub u16, pub String);

impl Problem {
    /// The project is in a state that doesn't allow it.
    fn new(message: &str) -> Self {
        Self(409, message.into())
    }

    fn failed() -> Self {
        Self(500, git::FAILED.into())
    }
}

/// Only what `git` words for the writer is shown. The rest is for the log.
impl From<anyhow::Error> for Problem {
    fn from(error: anyhow::Error) -> Self {
        let text = error.to_string();
        match text.as_str() {
            git::EXTRA_PROGRAM => Self::new(&text),
            git::TOO_LONG => Self(500, text),
            git::FAILED => Self::failed(),
            _ => {
                eprintln!("Versions: {error:#}");
                Self::failed()
            }
        }
    }
}

impl From<std::io::Error> for Problem {
    fn from(error: std::io::Error) -> Self {
        anyhow::Error::from(error).into()
    }
}

/// The versions of the project in one folder.
pub(crate) struct Versions {
    /// Without Git, why there are no versions.
    git: Result<Git, &'static str>,
    root: PathBuf,
    known: Mutex<Option<known::Known>>,
    /// The last video or sound that was read, by the id of its content and its
    /// name. A player asks for many small parts of it.
    played: Mutex<Option<(String, Bytes)>>,
}
