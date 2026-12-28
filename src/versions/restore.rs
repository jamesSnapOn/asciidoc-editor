//! **Restore…**: brings the document, its included text and its pictures back
//! as a version had them. The service keeps today's text as a version first.
//! An editor only takes a restored text over one that is saved, so nothing that
//! the writer typed meanwhile is lost.

use super::{
    Restored, Status, Version, Versions,
    assemble::{self, Now, Outcome as Assembled, Side},
    dialog::{FileList, Row, VersionDialog, Window},
    save::{NEWER, NO_FILE, RENEWED, can_save, file_name, fill, in_order, new_mark, plain, settle},
    session::{Session, can_have_versions},
};
use crate::{
    http::NOT_REACHED,
    i18n::{swedish, text, tr},
    include_edit::compose::Composition,
    line_ends::for_editor,
    workspace::{Listener, News, Tab, about},
};
use leptos::{prelude::*, task::spawn_local};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, MouseEvent};

const READING: &str = "Reading the version…";
const RESTORING: &str = "Restoring…";
const RESTORED: &str = "The files are restored.";
const SAME: &str = "These files already look like that version.";
const NOT_THERE: &str = "This document isn't in that version, so there is nothing to restore.";
const LEFT: &str =
    "Nothing is restored, because you changed to another document. Choose Restore… again.";
const MORE: &str = "More files have changed. Look through the list, then choose Restore.";
const UNKNOWN: &str = "The local service doesn't answer, so it isn't known whether the files were restored. Choose Restore again when it answers. The same files are never restored twice.";
/// The editor says the same when it can't save over a file.
const OTHER_TEXT: &str =
    "The project file changed on disk. Keep a copy of this draft and reopen the saved file.";
/// The same for a text that has nothing in it to lose.
const OLDER_TEXT: &str = "The page shows another text than the project folder has now. Open the project again to see that text.";
const UNSURE_USES: &str =
    "Some documents couldn't be checked, so other documents can use these files too.";
/// How many of the other documents that use a file are named.
const NAMED: usize = 5;

/// What the dialog offers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToRestore {
    version: Version,
    files: Vec<Old>,
    /// The project has changes that aren't in a version yet.
    changed: bool,
    /// The last version when the list was read.
    last: Option<String>,
}

/// A file that differs from the version.
#[derive(Clone, Debug, PartialEq)]
struct Old {
    path: String,
    name: String,
    /// It isn't in the folder any more.
    gone: bool,
    /// How many other documents use it, and the titles of the first ones.
    others: usize,
    named: Vec<String>,
    /// There can be more of them, but nobody can tell.
    unsure: bool,
}

/// One press on **Restore**. It keeps its mark when it is sent again.
#[derive(Clone)]
struct Press {
    files: Vec<String>,
    mark: String,
    /// The last version when the list was read.
    last: Option<String>,
}

/// What came of a press.
enum Outcome {
    /// The files are restored. This says which of them the page still shows with
    /// another text, if any.
    Restored(Option<String>),
    /// Nothing is left to restore. This says the same.
    Same(Option<String>),
    /// The writer can look at the list and press again, for these reasons.
    Again(Vec<String>),
    /// Nothing can be restored now, for this reason. The panel has the way on.
    Panel(Status, String),
    /// Nobody answers, so the files can be restored or not.
    Unknown(Press),
}

/// How the project stands, and what there is to restore or why there is nothing.
type Found = (Status, Result<ToRestore, &'static str>);

impl Session {
    /// Only where the project can save a version now, because today's text is
    /// kept in one first.
    fn can_restore(self) -> bool {
        let ready = |status: &Status| can_save(status);
        self.can_change()
            && self.can_compare()
            && self
                .status
                .with(|status| status.as_ref().is_some_and(ready))
    }

    /// The version that is restored from the comparison: the one on the pressed
    /// side. **Now** is there already, so then it is the other one.
    pub fn compared_version(self) -> Option<Version> {
        let sides = self.compared.get()?.into_iter();
        let versions = sides.filter_map(|side| match side {
            Side::Version(version) => Some(version),
            Side::Now => None,
        });
        versions.max_by_key(|version| self.is_marked(&Side::Version(version.clone())))
    }

    /// Finds what differs from the version, and opens the dialog. This changes
    /// and saves nothing.
    fn prepare_restore(self, version: Version) {
        if self.is_busy() {
            return;
        }
        self.go_on();
        self.unsay();
        settle(self);
        // At once, so that a second press finds it.
        self.working.set(Some(READING));
        let read = async move {
            let (status, found) = self.read_old(version).await?;
            let older = match found {
                Err(SAME) => self.name_older().await,
                _ => None,
            };
            Ok((status, found, older))
        };
        spawn_local(async move {
            match self.change(READING, read).await {
                Some(Ok((status, found, older))) => {
                    let ready = can_save(&status);
                    self.show(status);
                    match found {
                        _ if !ready => self.lead_to_panel(),
                        Err(nothing) => {
                            self.said.set(Some(nothing));
                            self.say(older.unwrap_or_else(|| nothing.into()));
                        }
                        // A dialog would block the window without being seen.
                        Ok(_) if self.is_behind() => self.say(LEFT),
                        Ok(found) => self.to_restore.set(Some(found)),
                    }
                }
                Some(Err(reason)) => self.refuse(reason),
                None => (),
            }
        });
    }

    /// The files of the open document as the version has them, when they differ
    /// from now. Text that isn't saved yet differs too.
    async fn read_old(self, version: Version) -> Result<Found, String> {
        let versions = self.versions().ok_or(NOT_REACHED)?;
        let status = versions.status().await?;
        let (Some(document), Some(resources), Some(source), Some(overrides)) = (
            self.open.document.try_get_untracked().flatten(),
            self.open.resources.try_get_value().flatten(),
            self.open.source.try_get_untracked(),
            self.open.overrides.try_get_untracked(),
        ) else {
            return Ok((status, Err(NOT_THERE)));
        };
        // The panel says why.
        if !can_save(&status) {
            return Ok((status, Err(NOT_THERE)));
        }
        let composition = self.open.composition.try_get_value().flatten();
        let now = Now::new(&resources, document.clone(), source, composition.as_ref());
        let side = Side::Version(version.clone());
        let page = assemble::assemble_side(&side, &*versions, &now, &overrides, || true).await;
        let page = match page {
            Some(Assembled::Ready(page)) => page,
            Some(Assembled::Failed(reason)) => return Err(reason),
            Some(Assembled::NotThere) | None => return Ok((status, Err(NOT_THERE))),
        };
        let mut seen = BTreeSet::new();
        // The document can write the name of a picture in other letters.
        let pictures = versions.names(&version.id, &page.pictures).await?;
        let pictures = pictures.into_values();
        let mut files: Vec<_> = page.documents.into_iter().chain(pictures).collect();
        files.retain(|file| can_have_versions(file) && seen.insert(file.clone()));
        let old = versions.pictures(Some(&version.id), &files).await?;
        let now = versions.pictures(None, &files).await?;
        let typed = self.typed(&document);
        let then = page.composition.files();
        let content =
            |of: &BTreeMap<String, Option<String>>, file: &String| of.get(file).cloned().flatten();
        files.retain(|file| {
            let old = content(&old, file);
            let typed = typed.get(file);
            old.is_some()
                && (old != content(&now, file)
                    || typed.is_some_and(|text| then.get(file) != Some(text)))
        });
        if files.is_empty() {
            // The page can have them from before another window restored them.
            let now = now.into_iter().filter_map(|(path, now)| Some((path, now?)));
            self.show_pictures(now.collect());
            return Ok((status, Err(SAME)));
        }
        let is_gone = |file: &String| content(&now, file).is_none();
        let found = ToRestore {
            version,
            files: describe(&*versions, &document, files, is_gone).await?,
            changed: !status.changes.is_empty(),
            last: status.last.clone(),
        };
        Ok((status, Ok(found)))
    }

    /// The text on the page of each file that has unsaved text there.
    fn typed(self, document: &str) -> BTreeMap<String, String> {
        let composition = self.open.composition.try_get_value().flatten();
        let edits = composition.as_ref().map(Composition::pending_saves);
        let edits = edits.into_iter().flatten();
        let mut typed: BTreeMap<_, _> = edits
            .map(|(path, _, text)| (path, for_editor(text)))
            .collect();
        if self.open.unsaved.try_get_untracked() == Some(true)
            && let Some(source) = self.open.source.try_get_untracked()
        {
            typed.insert(document.to_owned(), source);
        }
        typed
    }

    /// `unsure` is this press when it was sent before and never got an answer.
    /// `None` once the editor is closed.
    async fn restore(self, version: Version, press: Press, unsure: bool) -> Option<Outcome> {
        let versions = self.versions()?;
        let restoring = async {
            let outcome = self.try_to_restore(&*versions, version, press, unsure);
            Ok(outcome.await)
        };
        let outcome = self.change(RESTORING, restoring).await?;
        Some(outcome.unwrap_or_else(|reason| Outcome::Again(vec![reason])))
    }

    async fn try_to_restore(
        self,
        versions: &dyn Versions,
        version: Version,
        press: Press,
        unsure: bool,
    ) -> Outcome {
        // The other tabs hear of it even if this editor is closed meanwhile.
        let tab = self.open.tab.try_get_value().flatten();
        if unsure {
            match versions.made(&press.mark).await {
                Err(_) => return Outcome::Unknown(press),
                Ok(Some(_)) => return self.restored_unseen(),
                Ok(None) => match versions.status().await {
                    Err(_) => return Outcome::Unknown(press),
                    // The service can have been started again since, and then it
                    // has forgotten what it made.
                    Ok(status) if status.last != press.last => {
                        return self.read_again(version, NOT_REACHED.into(), press).await;
                    }
                    Ok(_) => (),
                },
            }
        }
        if let Err(reason) = self.save_first(&version).await {
            return Outcome::Again(vec![reason]);
        }
        let reason = match versions
            .restore(&version.id, &press.files, &press.mark)
            .await
        {
            Ok(Restored { files, .. }) if files.is_empty() => return self.restored_unseen(),
            Ok(restored) => {
                let older = match self.show_restored(tab, &press, restored) {
                    Some(path) => Some(about(&path, OTHER_TEXT)),
                    None => self.name_older().await,
                };
                return Outcome::Restored(older);
            }
            Err(reason) => reason,
        };
        // Also an answer can be lost on its way.
        match versions.made(&press.mark).await {
            Ok(Some(_)) => self.restored_unseen(),
            Ok(None) => self.read_again(version, reason, press).await,
            Err(_) => Outcome::Unknown(press),
        }
    }

    /// Saves every open document, so that **Before restoring** has its text. A
    /// file that the writer hasn't seen in the list isn't restored or left out
    /// in silence.
    async fn save_first(self, version: &Version) -> Result<(), String> {
        let Some(save_open) = self.open.save_open.try_get_value() else {
            return Ok(());
        };
        if !self.has_unsaved() {
            return Ok(());
        }
        save_open().await?;
        // The service has the reason when nothing can be restored any more.
        if let (_, Ok(now)) = self.read_old(version.clone()).await? {
            let listed = self.to_restore.with_untracked(|listed| {
                let listed = listed.iter().flat_map(|listed| &listed.files);
                listed.map(|row| row.path.clone()).collect::<BTreeSet<_>>()
            });
            if now.files.iter().any(|row| !listed.contains(&row.path)) {
                self.to_restore.set(Some(now));
                return Err(MORE.into());
            }
        }
        Ok(())
    }

    /// Reads the project again after a press that didn't simply work, and tells
    /// the writer what is known about it.
    async fn read_again(self, version: Version, reason: String, press: Press) -> Outcome {
        let lost = reason == NOT_REACHED;
        let (status, found) = match self.read_old(version).await {
            Ok(read) => read,
            Err(_) if lost => return Outcome::Unknown(press),
            // The old list stays.
            Err(silent) => return Outcome::Again(vec![reason, silent]),
        };
        let mut reasons = vec![reason];
        if lost && status.last != press.last {
            self.files_can_differ();
            reasons = vec![NEWER.into(), RENEWED.into()];
        }
        if !can_save(&status) {
            return Outcome::Panel(status, reasons.swap_remove(0));
        }
        match found {
            Ok(now) => {
                self.to_restore.set(Some(now));
                Outcome::Again(reasons)
            }
            Err(_) => Outcome::Same(self.name_older().await),
        }
    }

    /// The files are restored, but nobody knows any more what they got.
    fn restored_unseen(self) -> Outcome {
        self.files_can_differ();
        Outcome::Restored(None)
    }

    /// Names the files of which the page shows another text than the folder has,
    /// and offers to open the project again. Another window can have restored
    /// them, or a service that stopped before it could answer. Unsaved text
    /// differs for a reason that the writer knows.
    async fn name_older(self) -> Option<String> {
        let document = self.open.document.try_get_untracked().flatten()?;
        let typed = self.typed(&document);
        let is_gone = |path: &str| (!typed.contains_key(path)).then_some(false);
        let older = self.older_on_page(is_gone).await;
        if older.is_empty() {
            return None;
        }
        self.files_can_differ();
        Some(about(&older.join(", "), OLDER_TEXT))
    }

    /// Offers to open the project again, in every tab of it.
    pub(super) fn files_can_differ(self) {
        self.reopen.try_set(true);
        if let Some(tab) = self.open.tab.try_get_value().flatten() {
            tab.tell(News::WentBack);
        }
    }

    /// Puts what the files have now in every open tab. Answers with a file of
    /// which this editor still shows another text.
    fn show_restored(self, tab: Option<Tab>, press: &Press, restored: Restored) -> Option<String> {
        // What isn't in the answer was the same already. Of a picture, the page
        // can still show the old content.
        let asked = press.files.iter().cloned();
        let mut pictures: BTreeMap<_, _> = asked.map(|path| (path, press.mark.clone())).collect();
        let mut other = None;
        for file in restored.files {
            let Some(text) = file.source else {
                pictures.insert(file.path, file.revision);
                continue;
            };
            // Without one, no editor can have a text that this one replaced.
            let previous = file.previous.unwrap_or_default();
            let (path, revision) = (&file.path, &file.revision);
            let shown = match &tab {
                Some(tab) => tab.restored(path, &previous, revision, &text),
                None => {
                    let take = self.take_text.try_get_value().flatten();
                    take.is_none_or(|take| take(path, &previous, revision, &text))
                }
            };
            if !shown {
                other.get_or_insert(file.path);
            }
        }
        if other.is_some() {
            self.reopen.try_set(true);
        }
        if let Some(tab) = tab {
            tab.tell(News::Pictures(pictures.clone()));
        }
        self.show_pictures(pictures);
        other
    }

    /// How the editor takes a restored text when it is alone on its page.
    pub fn restores_with(self, take: Listener) {
        self.take_text.set_value(Some(take));
    }

    /// Another tab restored this file, and this one has another text of it.
    pub(super) fn has_other_text(self, path: &str) {
        self.reopen.set(true);
        self.open.notice.set(Some(about(path, OTHER_TEXT)));
    }

    /// The dialog is done, and the panel shows what the project has now.
    fn end_restoring(self, older: Option<String>) {
        self.stop_comparing();
        self.select(None);
        self.said.set(Some(RESTORED));
        // The new text on the page would take back what is said before it.
        set_timeout(
            move || {
                if self.told.is_disposed() {
                    return;
                }
                self.say(older.unwrap_or_else(|| RESTORED.into()));
                // The button that opened the dialog is gone.
                let frame = self.open.frame.get_untracked();
                let editor = frame.and_then(|frame| frame.closest(".asciidoc-editor").ok()?);
                let now = editor
                    .and_then(|editor| editor.query_selector(".timeline [aria-current]").ok()?);
                if let Some(now) = now {
                    let _ = now.unchecked_into::<HtmlElement>().focus();
                }
            },
            Duration::ZERO,
        );
    }
}

/// What the dialog says of each file: its title, and who else uses it.
async fn describe(
    versions: &dyn Versions,
    document: &str,
    files: Vec<String>,
    is_gone: impl Fn(&String) -> bool,
) -> Result<Vec<Old>, String> {
    let mut uses = versions.uses(&files).await?;
    for uses in uses.values_mut() {
        uses.documents.retain(|user| user != document);
        uses.documents.sort_by(|one, other| in_order(one, other));
    }
    let users = uses
        .values()
        .flat_map(|uses| uses.documents.iter().take(NAMED));
    let named: BTreeSet<_> = files.iter().chain(users).cloned().collect();
    let titles = versions.titles(&Vec::from_iter(named)).await?;
    let files = files.into_iter().map(|path| {
        let uses = uses.remove(&path);
        let (users, unsure) = uses.map_or_else(Default::default, |uses| {
            (uses.documents, uses.possibly_more)
        });
        let named = users.iter().take(NAMED);
        Old {
            name: title(&titles, &path),
            gone: is_gone(&path),
            others: users.len(),
            named: named.map(|user| title(&titles, user)).collect(),
            unsure,
            path,
        }
    });
    Ok(files.collect())
}

/// What the writer knows a file by.
fn title(titles: &BTreeMap<String, Option<String>>, path: &str) -> String {
    let title = titles.get(path).and_then(Option::as_deref).map(plain);
    title
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| file_name(path).to_owned())
}

impl Old {
    /// Names the other documents that use the file. `None` when none is known.
    fn used_by(&self, swedish: bool) -> Option<String> {
        let fill = |key, values: &[&str]| fill(key, values, swedish);
        let start = match self.others {
            0 => return None,
            1 => fill("also used in 1 other document:", &[]),
            count => fill("also used in {} other documents:", &[&count.to_string()]),
        };
        let mut names = self.named.join(" · ");
        if self.others > self.named.len() {
            let more = (self.others - self.named.len()).to_string();
            names = fill("{}, and {} more", &[&names, &more]);
        }
        let used = format!("{start} {names}");
        Some(match self.unsure {
            true => format!("{used} {}", fill("and possibly others", &[])),
            false => used,
        })
    }
}

/// Opens the dialog for `version`. Not on the page while nothing can be
/// restored.
#[component]
pub(crate) fn RestoreButton(
    session: Session,
    #[prop(into)] version: Signal<Option<Version>>,
) -> impl IntoView {
    let can_restore = Memo::new(move |_| session.can_restore());
    view! {
        <Show when=move || can_restore.get()>
            <button type="button" class="button restore-version"
                aria-disabled=move || session.working.get().is_some().then_some("true")
                on:mousedown=|event: MouseEvent| event.prevent_default()
                on:click=move |_| if let Some(version) = version.get_untracked() {
                    session.prepare_restore(version);
                }
            >{tr("Restore…")}</button>
        </Show>
    }
}

#[component]
pub(crate) fn RestoreDialog(session: Session) -> impl IntoView {
    view! {
        <Show when=move || session.to_restore.with(Option::is_some)>
            <RestoreForm session/>
        </Show>
    }
}

#[component]
fn RestoreForm(session: Session) -> impl IntoView {
    let window = Window::new(session);
    let left_out = RwSignal::new(BTreeSet::<String>::new());
    // A press that nobody has answered yet. Until then it can't become another.
    let unsure = RwSignal::new(None::<Press>);
    let shown = move |part: fn(&ToRestore) -> bool| {
        session
            .to_restore
            .with(|shown| shown.as_ref().is_some_and(part))
    };
    let rows = Memo::new(move |_| {
        session
            .to_restore
            .with(|shown| shown.as_ref().map(|shown| shown.files.clone()))
            .unwrap_or_default()
            .into_iter()
            .map(|old| Row {
                uses: old.used_by(swedish()),
                what: old.gone.then_some("comes back"),
                name: old.name,
                path: old.path,
            })
            .collect::<Vec<_>>()
    });
    let chosen = Memo::new(move |_| {
        let rows = rows.get().into_iter().map(|row| row.path);
        left_out.with(|left_out| {
            rows.filter(|path| !left_out.contains(path))
                .collect::<Vec<_>>()
        })
    });
    // The name stays while the window closes.
    let version = session
        .to_restore
        .with_untracked(|shown| shown.as_ref().map(|shown| shown.version.clone()));
    let title = {
        let side = version.clone().map(Side::Version);
        Signal::derive(move || {
            let name = side.as_ref().map(|side| {
                let (time, name) = (
                    side.time(session.today.get(), swedish()),
                    side.name(swedish()),
                );
                [time, name]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            });
            fill("Restore “{}”?", &[&name.unwrap_or_default()], swedish())
        })
    };
    let working = move || session.working.get().is_some();
    let state = move || {
        if working() {
            Some(RESTORING)
        } else {
            chosen.with(Vec::is_empty).then_some(NO_FILE)
        }
    };
    let submit = move || {
        let files = chosen.get_untracked();
        let Some(version) = version.clone().filter(|_| !files.is_empty()) else {
            return;
        };
        window.errors.set(Vec::new());
        let last = session
            .to_restore
            .with_untracked(|shown| shown.as_ref().and_then(|shown| shown.last.clone()));
        let again = unsure.get_untracked();
        let asked = again.is_some();
        let press = again.unwrap_or_else(|| Press {
            files,
            mark: new_mark(),
            last,
        });
        // At once, so that a second press finds it.
        session.working.set(Some(RESTORING));
        spawn_local(async move {
            let Some(outcome) = session.restore(version, press, asked).await else {
                return;
            };
            unsure.set(None);
            match outcome {
                Outcome::Restored(older) => {
                    window.close_for_good();
                    session.end_restoring(older);
                }
                Outcome::Same(older) => {
                    window.close();
                    session.said.set(Some(SAME));
                    session.say(older.unwrap_or_else(|| SAME.into()));
                }
                Outcome::Again(reasons) => window.errors.set(reasons),
                Outcome::Panel(status, reason) => {
                    window.close_for_good();
                    session.show(status);
                    session.lead_to_panel();
                    session.say(reason);
                }
                Outcome::Unknown(press) => {
                    unsure.set(Some(press));
                    window.errors.set(vec![UNKNOWN.into()]);
                }
            }
        });
    };
    let closed = move |()| {
        if unsure.get_untracked().is_some() {
            session.files_can_differ();
        }
        session.to_restore.set(None);
    };
    let kept = move || {
        if shown(|shown| shown.changed) || session.unsaved.get() {
            view! {
                {tr("Your current text is saved as a version first.")}" "
                {tr("It is called “Before restoring”.")}
            }
            .into_any()
        } else {
            tr("Your current text is already in the last version.").into_any()
        }
    };
    view! {
        <VersionDialog window title button="Restore" state=Signal::derive(state) submit
            opened=|()| () closed>
            <FileList heading="These files go back to how they were" rows left_out
                fixed=Signal::derive(move || working() || unsure.with(Option::is_some))/>
            <Show when=move || shown(|shown| shown.files.iter().any(|old| old.unsure))>
                <p class="version-dialog-hint">{move || text(UNSURE_USES)}</p>
            </Show>
            <p>{kept}" "{tr("All versions stay, so you can go back.")}</p>
        </VersionDialog>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_documents_are_named() {
        let old = |named: &[&str], others, unsure| Old {
            path: "parts/a.ad".into(),
            name: "A".into(),
            gone: false,
            others,
            named: named.iter().map(|name| name.to_string()).collect(),
            unsure,
        };
        assert_eq!(old(&[], 0, false).used_by(false), None);
        // The hint below the list says so.
        assert_eq!(old(&[], 0, true).used_by(false), None);
        assert_eq!(
            old(&["Pump guide"], 1, false).used_by(false).unwrap(),
            "also used in 1 other document: Pump guide"
        );
        assert_eq!(
            old(&["Pump guide", "two.txt"], 2, true)
                .used_by(true)
                .unwrap(),
            "används också i 2 andra dokument: Pump guide · two.txt och eventuellt fler"
        );
        assert_eq!(
            old(&["One", "Two"], 9, false).used_by(false).unwrap(),
            "also used in 9 other documents: One · Two, and 7 more"
        );
    }
}
