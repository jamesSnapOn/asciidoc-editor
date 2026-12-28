//! The versions of a project, as the editor knows them.
//!
//! [`Versions`] is all that the editor asks of the place that keeps them.

pub(crate) mod assemble;
mod comparing;
mod dialog;
pub(crate) mod diff;
mod model;
mod panel;
mod restore;
mod save;
mod session;
mod when;

pub(crate) use model::{Page, Restored, Status, Uses, Version};
pub(crate) use panel::{Ids, PanelTabs, VersionsPanel};
pub(crate) use restore::{RestoreButton, RestoreDialog};
pub(crate) use save::{Place, SaveVersionButton, SaveVersionDialog, ToSave, fill};
pub(crate) use session::{Open, PanelTab, Session, can_have_versions};

use crate::{
    project::{Reader, Reply},
    user_settings::Writer,
};
use leptos::prelude::{LocalStorage, StoredValue};
use std::{collections::BTreeMap, rc::Rc};

/// Saves every open document. An error names the document that couldn't be
/// saved and says why.
pub(crate) type SaveOpen = StoredValue<Rc<dyn Fn() -> Reply<'static, ()>>, LocalStorage>;

/// True when a project text in an open document isn't saved.
pub(crate) type HasUnsaved = StoredValue<Rc<dyn Fn() -> bool>, LocalStorage>;

/// Paths of files are project paths, and an error is a sentence for the writer.
/// Ask `list`, `uses` and `restore` about a file by the name that a [`Reader`] or
/// `names` answered with. A document can write that name in another way.
pub(crate) trait Versions {
    fn status(&self) -> Reply<'_, Status>;
    fn start<'a>(&'a self, project_name: &'a str, writer: &'a Writer) -> Reply<'a, Status>;
    /// Uses the history that the folder already has. When versions are on, it
    /// only changes who saves them.
    fn adopt<'a>(&'a self, writer: &'a Writer) -> Reply<'a, Status>;
    fn go_back(&self) -> Reply<'_, Status>;
    /// `mark` tells this request from every other one. The same mark never
    /// makes a second version.
    fn save<'a>(&'a self, note: &'a str, files: &'a [String], mark: &'a str) -> Reply<'a, Version>;
    /// The version that a request to save or restore made, when its answer was
    /// lost. It waits for one that is still being made. `None` when there is
    /// none, or when the service was started again since.
    fn made<'a>(&'a self, mark: &'a str) -> Reply<'a, Option<Version>>;
    /// The versions that changed one of `files`, or all of them, from the one
    /// after `before` on.
    fn list<'a>(&'a self, files: Option<&'a [String]>, before: Option<&'a str>) -> Reply<'a, Page>;
    /// Names the content of each file in a version, or in the folder now. Two
    /// files with the same name for their content are equal. `None` when the
    /// file isn't there.
    fn pictures<'a>(
        &'a self,
        version: Option<&'a str>,
        files: &'a [String],
    ) -> Reply<'a, BTreeMap<String, Option<String>>>;
    /// The names that a version has for `files`, which a document can write in
    /// other letters. One that isn't in the version is left out.
    fn names<'a>(
        &'a self,
        version: &'a str,
        files: &'a [String],
    ) -> Reply<'a, BTreeMap<String, String>>;
    fn uses<'a>(&'a self, files: &'a [String]) -> Reply<'a, BTreeMap<String, Uses>>;
    /// The title that each document in the folder has now, if any.
    fn titles<'a>(&'a self, files: &'a [String]) -> Reply<'a, BTreeMap<String, Option<String>>>;
    /// Brings `files` back as they were. What they hold now becomes a version
    /// first. The same mark never restores twice: the second answer has the
    /// version, but no files.
    fn restore<'a>(
        &'a self,
        version: &'a str,
        files: &'a [String],
        mark: &'a str,
    ) -> Reply<'a, Restored>;
    /// Reads documents as they were. Never gives a revision, so nothing can be
    /// saved over them. Without an owner, the target is a project path.
    fn reader(&self, version: &str) -> Rc<dyn Reader>;
    /// Stands in for `assets_root` for that version's pictures.
    fn assets_root(&self, version: &str) -> String;
}
