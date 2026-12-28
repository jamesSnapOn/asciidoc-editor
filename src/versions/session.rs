//! What one editor knows about the versions of its project: how the project
//! stands, the timeline, and what the writer has chosen in it.

use super::{
    HasUnsaved, Page, SaveOpen, Status, ToSave, Version, Versions,
    assemble::{self, Now, Outcome, Side},
    model::{Availability, Change},
    restore::ToRestore,
    when::{Day, Moment},
};
use crate::{
    compare::Shown,
    include_edit::compose::Composition,
    include_panel::ProjectContext,
    page_view::{preview_document, renew_pictures},
    preview_variant::Overrides,
    project_chooser::ProjectMedia,
    user_settings::Writer,
    workspace::{Listener, News, Tab},
};
use leptos::{ev, html, prelude::*, task::spawn_local};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Duration,
};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::Element;

/// Saving it would be a change that the other tool doesn't know of, and then
/// the project couldn't go back.
const UNSAVED: &str = "Some documents have text that isn't saved. Undo it, or download a copy first and then undo it. Then go back.";
/// Shorter waits than this aren't mentioned.
const NOTICEABLE: Duration = Duration::from_millis(300);

/// The two sides of the panel beside the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PanelTab {
    /// **Outline** and **Properties**.
    Edit,
    Versions,
}

/// The document that the editor shows, and what else the panel needs of it.
#[derive(Clone, Copy)]
pub(crate) struct Open {
    pub resources: ProjectContext,
    pub save_open: SaveOpen,
    pub has_unsaved: HasUnsaved,
    /// `None` for an editor that is alone on its page.
    pub tab: StoredValue<Option<Tab>>,
    pub frame: NodeRef<html::Iframe>,
    pub page_ready: RwSignal<bool>,
    /// `None` for a single file that isn't part of the project.
    pub document: Signal<Option<String>>,
    pub title: Signal<String>,
    pub project: RwSignal<String>,
    pub source: RwSignal<String>,
    pub composition: StoredValue<Option<Composition>>,
    /// The settings from **Preview variant…**.
    pub overrides: RwSignal<Overrides>,
    /// The document or a file it includes has text that isn't saved.
    pub unsaved: Signal<bool>,
    /// Tells the writer something, also when the panel isn't on show.
    pub notice: RwSignal<Option<String>>,
    /// Brings the panel beside the document on the screen.
    pub show_panel: Callback<()>,
}

/// The versions on show.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Timeline {
    /// The document, its included files and its pictures. `None` for the whole
    /// project.
    pub files: Option<Vec<String>>,
    pub page: Page,
}

/// Lives as long as the editor, also while the panel isn't on the page.
#[derive(Clone, Copy)]
pub(crate) struct Session {
    pub open: Open,
    pub tab: RwSignal<PanelTab>,
    /// `None` until somebody has asked.
    pub status: RwSignal<Option<Status>>,
    pub timeline: RwSignal<Option<Timeline>>,
    /// The timeline has the versions of the whole project.
    pub whole: RwSignal<bool>,
    /// The version that is chosen in the timeline. `None` is **Now**.
    pub selected: RwSignal<Option<Version>>,
    /// What the two pages beside each other show, the older one first. `None`
    /// while the editor shows the document.
    pub compared: RwSignal<Option<[Side; 2]>>,
    /// The changes between those pages, once both are ready.
    pub changes: RwSignal<Vec<Shown>>,
    /// The change that the writer has come to.
    pub current: RwSignal<Option<usize>>,
    /// Counts the answers about how the project stands. After each of them the
    /// files can be others.
    pub answers: RwSignal<u32>,
    /// What the project's versions are just being changed for, in words.
    pub working: RwSignal<Option<&'static str>>,
    /// Why the last change that the writer asked for didn't happen.
    pub error: RwSignal<Option<String>>,
    /// Why the status or the timeline can't be read.
    pub unread: RwSignal<Option<String>>,
    /// What came of the last change, in words.
    pub said: RwSignal<Option<&'static str>>,
    /// The files in the folder can be others than the open documents show. Only
    /// loading the page again ends that.
    pub reopen: RwSignal<bool>,
    /// The writer has asked for other versions and has to wait for them.
    pub waiting: RwSignal<bool>,
    pub today: RwSignal<Day>,
    /// What the dialog **Save version** offers. `None` while it is closed.
    pub to_save: RwSignal<Option<ToSave>>,
    /// The same for the dialog **Restore**.
    pub to_restore: RwSignal<Option<ToRestore>>,
    /// The project can have changed since `status` was read.
    pub stale: RwSignal<bool>,
    /// An open document of the project has unsaved text, in this tab or in
    /// another one.
    pub unsaved: RwSignal<bool>,
    /// The writer asked for something that the panel has the answer to.
    pub led_here: RwSignal<bool>,
    /// What the status bar says about versions, so that it can take it back.
    pub(super) told: StoredValue<Option<String>>,
    /// Why a document couldn't be saved. This is still true when the writer
    /// types on.
    pub(super) not_saved: StoredValue<Option<String>>,
    /// A note that the writer typed for a version that couldn't be saved yet,
    /// and the last version at that time.
    pub(super) kept_note: StoredValue<Option<(String, Option<String>)>>,
    pub(super) take_text: StoredValue<Option<Listener>, LocalStorage>,
    /// The restored pictures with their revisions.
    pub(super) pictures: StoredValue<BTreeMap<String, String>>,
    /// Where the addresses of the project's pictures start.
    pub(super) media_root: StoredValue<Option<String>>,
    versions: StoredValue<Rc<dyn Versions>, LocalStorage>,
    statuses: Turns,
    timelines: Turns,
    /// The writer was in another program or document, so files can differ.
    away: StoredValue<bool>,
    /// The versions that the writer has asked for aren't here yet.
    owed: StoredValue<bool>,
    /// How many versions the writer wants to see at least.
    wanted: StoredValue<usize>,
    /// What the timeline's files were last found from, and those files.
    found: StoredValue<Option<(Snapshot, Vec<String>)>>,
}

/// While this stays the same, so do the files that the document is made of.
#[derive(Clone, PartialEq)]
struct Snapshot {
    document: String,
    source: String,
    /// Paths, revisions and texts of included files with unsaved text.
    edits: Vec<(String, String, String)>,
    overrides: Overrides,
    changes: Vec<Change>,
}

/// Numbers questions of one kind, so that an answer can tell whether a newer
/// one was asked meanwhile.
#[derive(Clone, Copy)]
struct Turns(StoredValue<u64>);

#[derive(Clone, Copy)]
struct Turn(Turns, u64);

impl Turns {
    fn new() -> Self {
        Self(StoredValue::new(0))
    }

    /// Makes every earlier answer too late.
    fn take(self) -> Turn {
        let next = self.0.try_get_value().unwrap_or_default() + 1;
        self.0.try_set_value(next);
        Turn(self, next)
    }
}

impl Turn {
    /// Also false once the editor is closed.
    fn is_last(self) -> bool {
        self.0.0.try_get_value() == Some(self.1)
    }
}

impl Session {
    /// `None` when the project can't keep versions, for example in a browser.
    pub fn install(open: Open) -> Option<Self> {
        let versions = open.resources.get_value()?.versions?;
        let session = Self {
            open,
            tab: RwSignal::new(PanelTab::Edit),
            status: RwSignal::new(None),
            timeline: RwSignal::new(None),
            whole: RwSignal::new(false),
            selected: RwSignal::new(None),
            compared: RwSignal::new(None),
            changes: RwSignal::new(Vec::new()),
            current: RwSignal::new(None),
            answers: RwSignal::new(0),
            working: RwSignal::new(None),
            error: RwSignal::new(None),
            unread: RwSignal::new(None),
            said: RwSignal::new(None),
            reopen: RwSignal::new(false),
            waiting: RwSignal::new(false),
            today: RwSignal::new(Moment::now().day),
            to_save: RwSignal::new(None),
            to_restore: RwSignal::new(None),
            stale: RwSignal::new(false),
            unsaved: RwSignal::new(false),
            led_here: RwSignal::new(false),
            told: StoredValue::new(None),
            not_saved: StoredValue::new(None),
            kept_note: StoredValue::new(None),
            take_text: StoredValue::new_local(None),
            pictures: StoredValue::new(BTreeMap::new()),
            media_root: use_context::<ProjectMedia>()
                .map_or_else(|| StoredValue::new(None), |media| media.root),
            versions: StoredValue::new_local(versions),
            statuses: Turns::new(),
            timelines: Turns::new(),
            away: StoredValue::new(false),
            owed: StoredValue::new(false),
            wanted: StoredValue::new(0),
            found: StoredValue::new(None),
        };
        session.follow_the_window();
        if let Some(tab) = open.tab.get_value() {
            tab.on_news(move |news| match news {
                News::WentBack => {
                    session.reopen.set(true);
                    session.saved();
                }
                News::Said(message, stays) => {
                    if !session.is_behind() {
                        if stays {
                            session.not_saved.set_value(Some(message.clone()));
                        }
                        session.say(message);
                    }
                }
                News::Unsaved => session.look_for_unsaved(),
                News::Older(path) => session.has_other_text(&path),
                News::Pictures(pictures) => session.show_pictures(pictures),
                News::Named(project) => session.open.project.set(project),
            });
        }
        let own = Memo::new(move |_| (open.unsaved.get(), open.document.with(Option::is_some)));
        Effect::new(move |_| {
            // Read, not only tracked: otherwise it would never be worked out.
            own.get();
            session.look_for_unsaved();
            session.tell(News::Unsaved);
        });
        Some(session)
    }

    /// `None` once the editor is closed.
    pub fn versions(self) -> Option<Rc<dyn Versions>> {
        self.versions.try_get_value()
    }

    /// False in a session that can only look at the project.
    pub fn can_change(self) -> bool {
        let resources = self.open.resources.try_get_value().flatten();
        resources.is_some_and(|resources| resources.writer.is_some())
    }

    fn look_for_unsaved(self) {
        let unsaved = self.open.has_unsaved.try_get_value();
        self.unsaved
            .try_set(unsaved.is_some_and(|has_unsaved| has_unsaved()));
    }

    /// Tells the other tabs of the project.
    pub(super) fn tell(self, news: News) {
        if let Some(tab) = self.open.tab.get_value() {
            tab.tell(news);
        }
    }

    /// These pictures have other contents now, under the same names.
    pub(super) fn show_pictures(self, revisions: BTreeMap<String, String>) {
        let known = self
            .pictures
            .try_update_value(|pictures| pictures.extend(revisions));
        if known.is_some()
            && let Some(page) = preview_document(self.open.frame)
            && let Some(body) = page.body()
        {
            self.renew_pictures(&body);
        }
    }

    /// The same for a page that is drawn again.
    pub fn renew_pictures(self, page: &Element) {
        if let Some(root) = self.media_root.try_get_value().flatten() {
            self.pictures
                .try_with_value(|pictures| renew_pictures(page, &root, pictures));
        }
    }

    /// Brings the **Versions** side on the screen, and the keyboard to it.
    pub(super) fn lead_to_panel(self) {
        self.open.show_panel.run(());
        if self.tab.get_untracked() == PanelTab::Versions {
            self.refresh();
        } else {
            self.choose_tab(PanelTab::Versions);
        }
        self.led_here.set(true);
    }

    pub fn choose_tab(self, tab: PanelTab) {
        let before = self.tab.get_untracked();
        if tab != before {
            self.go_on();
            self.tab.set(tab);
            if tab == PanelTab::Versions {
                self.found.set_value(None);
                self.refresh();
            } else {
                self.stop_comparing();
            }
        }
    }

    /// `None` chooses **Now**.
    pub fn select(self, version: Option<Version>) {
        self.go_on();
        self.put_in_comparison(version.as_ref());
        self.selected.set(version);
    }

    /// The writer has seen what came of the last change.
    pub(super) fn go_on(self) {
        self.said.set(None);
        self.error.set(None);
    }

    pub fn show_whole(self, whole: bool) {
        self.go_on();
        self.whole.set(whole);
        self.wanted.set_value(0);
        self.load_for_writer();
    }

    pub fn show_earlier(self) {
        let shown = self
            .timeline
            .with_untracked(|timeline| timeline.as_ref().map_or(0, |t| t.page.versions.len()));
        self.wanted.set_value(shown + 1);
        self.load_for_writer();
    }

    /// Says so when it takes a while.
    fn load_for_writer(self) {
        self.owed.set_value(true);
        set_timeout(
            move || {
                if self.owed.try_get_value() == Some(true) {
                    self.waiting.try_set(true);
                }
            },
            NOTICEABLE,
        );
        self.load();
    }

    fn arrived(self) {
        self.owed.set_value(false);
        if self.waiting.get_untracked() {
            self.waiting.set(false);
        }
    }

    /// "Today" is another day after midnight.
    pub fn look_at_the_day(self) {
        let today = Moment::now().day;
        if self.today.get_untracked() != today {
            self.today.set(today);
        }
    }

    /// Asks how the project stands, and for the timeline when it is on show.
    /// What is on the screen stays there until the answer is another one.
    pub fn refresh(self) {
        // Files can be halfway there now. `change` asks when it is done.
        if self.working.get_untracked().is_some() {
            return;
        }
        let Some(versions) = self.versions() else {
            return;
        };
        let turn = self.statuses.take();
        self.away.set_value(false);
        spawn_local(async move {
            let answer = versions.status().await;
            if turn.is_last() {
                match answer {
                    Ok(status) => self.show(status),
                    Err(reason) => {
                        self.arrived();
                        self.unread.set(Some(reason));
                    }
                }
            }
        });
    }

    /// The editor has saved something, or another one has.
    pub fn saved(self) {
        self.found.set_value(None);
        self.stale.set(true);
        if self.is_hidden() {
            self.away.set_value(true);
        } else if self.asked() {
            self.refresh();
        }
    }

    /// Another document in this window has its place, or another program has
    /// the screen.
    fn is_hidden(self) -> bool {
        document().hidden() || self.is_behind()
    }

    /// Another document in this window has its place.
    pub(crate) fn is_behind(self) -> bool {
        let frame = self.open.frame.try_get_untracked().flatten();
        frame.is_some_and(|frame| frame.closest("[hidden]").ok().flatten().is_some())
    }

    /// Nobody waits for versions before the writer has looked at them once.
    /// On a Mac, the first question can bring up a dialog of the system.
    fn asked(self) -> bool {
        self.status.with_untracked(Option::is_some) || self.unread.with_untracked(Option::is_some)
    }

    /// Does something that changes the project's versions. Answers that were
    /// on their way are dropped, and the status is read again afterwards.
    /// `doing` says what happens meanwhile. `None` once the editor is closed.
    pub async fn change<T>(
        self,
        doing: &'static str,
        change: impl Future<Output = Result<T, String>>,
    ) -> Option<Result<T, String>> {
        self.working.set(Some(doing));
        self.statuses.take();
        self.timelines.take();
        let answer = change.await;
        if self.working.try_set(None).is_some() {
            return None;
        }
        self.found.set_value(None);
        self.refresh();
        Some(answer)
    }

    /// The same for what the panel itself offers.
    fn act(
        self,
        doing: &'static str,
        done: impl FnOnce(&Status) + 'static,
        change: impl Future<Output = Result<Status, String>> + 'static,
    ) {
        if self.working.get_untracked().is_some() {
            return;
        }
        self.go_on();
        spawn_local(async move {
            match self.change(doing, change).await {
                Some(Ok(status)) => {
                    done(&status);
                    self.show(status);
                }
                Some(Err(reason)) => self.error.set(Some(reason)),
                None => (),
            }
        });
    }

    /// The first version has what the writer sees, so all of it is saved first.
    pub fn start(self, project_name: String, writer: Writer) {
        let Some(versions) = self.versions() else {
            return;
        };
        let save_open = self.open.save_open.get_value();
        let done = "Versions are turned on, and the first version is saved.";
        let name = project_name.clone();
        let done = move |_: &Status| {
            self.said.set(Some(done));
            self.open.project.set(name.clone());
            self.tell(News::Named(name));
        };
        self.act("Saving the first version…", done, async move {
            save_open().await?;
            versions.start(&project_name, &writer).await
        });
    }

    pub fn adopt(self, writer: Writer) {
        if let Some(versions) = self.versions() {
            let on = self.status.with_untracked(
                |status| matches!(status, Some(status) if status.availability == Availability::On),
            );
            let (doing, done) = if on {
                ("Saving your name…", "Your name is saved.")
            } else {
                ("Turning on versions…", "Versions are turned on.")
            };
            let done = move |_: &Status| self.said.set(Some(done));
            self.act(doing, done, async move { versions.adopt(&writer).await });
        }
    }

    /// Only when no open document has unsaved text: it was written for files
    /// that are about to change.
    pub fn go_back(self) {
        let Some(versions) = self.versions() else {
            return;
        };
        if self.working.get_untracked().is_some() {
            return;
        }
        if (self.open.has_unsaved.get_value())() {
            self.go_on();
            self.error.set(Some(UNSAVED.into()));
            return;
        }
        let done = move |status: &Status| {
            if status.availability == Availability::On {
                let done = "The project is back at its own versions.";
                self.said.set(Some(done));
            }
        };
        self.act("Going back…", done, async move {
            let refused = match versions.go_back().await {
                Err(reason) => reason,
                done => return done,
            };
            // When the reason is how the project stands, the panel says that in
            // the place of the button. An error beside it would stay too long.
            match versions.status().await {
                Ok(status) if is_paused_for(&status, &refused) => Ok(status),
                _ => Err(refused),
            }
        });
    }

    pub(super) fn show(self, status: Status) {
        self.look_at_the_day();
        self.stale.set(false);
        let history = has_history(&status.availability);
        let paused = |of: &Availability| matches!(of, Availability::Paused { .. });
        let (differs, turned, resumed) = self.status.with_untracked(|shown| {
            let before = shown.as_ref().map(|shown| &shown.availability);
            (
                shown.as_ref() != Some(&status),
                before.is_some_and(|before| *before != status.availability),
                before.is_some_and(paused) && !paused(&status.availability),
            )
        });
        if turned {
            // It was about how the project stood before.
            self.error.set(None);
        }
        if differs {
            self.status.set(Some(status));
        }
        self.answers.update(|answers| *answers += 1);
        if resumed {
            // Whoever ended the pause, this page or another program, the files
            // can be others now. The other tabs answer by asking again, so this
            // comes after the new status is known here.
            self.reopen.set(true);
            self.tell(News::WentBack);
        }
        if !history {
            self.arrived();
            self.timelines.take();
            self.timeline.set(None);
            self.stop_comparing();
            self.selected.set(None);
            self.unread.set(None);
        } else if self.tab.get_untracked() == PanelTab::Versions {
            self.load();
        } else {
            self.unread.set(None);
        }
    }

    fn load(self) {
        let Some(versions) = self.versions() else {
            return;
        };
        let turn = self.timelines.take();
        let whole = self.whole.get_untracked();
        spawn_local(async move {
            let files = match self.open.document.get_untracked() {
                _ if whole => None,
                Some(document) => match self.files(document, turn).await {
                    Some(files) => Some(files),
                    None => return,
                },
                // The panel says that this file has no versions.
                None => {
                    self.arrived();
                    self.unread.set(None);
                    return self.show_timeline(None);
                }
            };
            let answer = self.pages(&*versions, files.as_deref(), turn).await;
            if !turn.is_last() {
                return;
            }
            self.arrived();
            match answer {
                Ok(page) => {
                    self.unread.set(None);
                    self.show_timeline(Some(Timeline { files, page }));
                }
                Err(reason) => {
                    let other = |shown: &Timeline| shown.files.is_none() != whole;
                    if self
                        .timeline
                        .with_untracked(|shown| shown.as_ref().is_some_and(other))
                    {
                        self.show_timeline(None);
                    }
                    self.unread.set(Some(reason));
                }
            }
        });
    }

    /// The newest versions, and as many older ones as the writer has asked for.
    async fn pages(
        self,
        versions: &dyn Versions,
        files: Option<&[String]>,
        turn: Turn,
    ) -> Result<Page, String> {
        let mut page = versions.list(files, None).await?;
        if !turn.is_last() {
            return Ok(page);
        }
        self.timeline.with_untracked(|shown| {
            if let Some(shown) = shown
                .as_ref()
                .filter(|shown| shown.files.as_deref() == files)
            {
                join(&mut page, &shown.page);
            }
        });
        while page.more && page.versions.len() < self.wanted.try_get_value().unwrap_or_default() {
            let Some(last) = page.versions.last().map(|version| version.id.clone()) else {
                break;
            };
            let next = versions.list(files, Some(&last)).await?;
            page.versions.extend(next.versions);
            page.more = next.more;
        }
        Ok(page)
    }

    fn show_timeline(self, timeline: Option<Timeline>) {
        self.look_at_the_day();
        // A compared version stays on the screen when the timeline shows others.
        let gone = self.compared.with_untracked(Option::is_none)
            && self.selected.with_untracked(|chosen| {
                chosen.as_ref().is_some_and(|chosen| {
                    let versions = timeline.iter().flat_map(|timeline| &timeline.page.versions);
                    !versions.into_iter().any(|version| version.id == chosen.id)
                })
            });
        if gone {
            self.selected.set(None);
        }
        if self.timeline.with_untracked(|shown| *shown != timeline) {
            self.timeline.set(timeline);
        }
    }

    /// The files that make up the document as it is now. `None` when nobody
    /// waits for them any more.
    async fn files(self, document: String, turn: Turn) -> Option<Vec<String>> {
        let composition = self.open.composition.get_value();
        let snapshot = Snapshot {
            source: self.open.source.get_untracked(),
            edits: composition
                .as_ref()
                .map(Composition::pending_saves)
                .unwrap_or_default(),
            overrides: self.open.overrides.get_untracked(),
            changes: self
                .status
                .with_untracked(|status| status.as_ref().map(|status| status.changes.clone()))
                .unwrap_or_default(),
            document,
        };
        let known = self.found.with_value(|found| {
            let found = found.as_ref().filter(|(known, _)| *known == snapshot);
            found.map(|(_, files)| files.clone())
        });
        if known.is_some() {
            return known;
        }
        let resources = self.open.resources.get_value()?;
        let versions = self.versions()?;
        let (document, source) = (snapshot.document.clone(), snapshot.source.clone());
        let now = Now::new(&resources, document.clone(), source, composition.as_ref());
        let overrides = snapshot.overrides.clone();
        let outcome =
            assemble::assemble_side(&Side::Now, &*versions, &now, &overrides, || turn.is_last())
                .await?;
        let files = match outcome {
            Outcome::Ready(page) => {
                let mut seen = BTreeSet::new();
                let files = page.documents.into_iter().chain(page.pictures);
                files
                    .filter(|file| can_have_versions(file) && seen.insert(file.clone()))
                    .collect()
            }
            _ => vec![document],
        };
        self.found.try_set_value(Some((snapshot, files.clone())));
        Some(files)
    }

    /// Asks again when the writer comes back from another program, or from
    /// another document in this window.
    fn follow_the_window(self) {
        let left = move || {
            // The focus can also go to the page or come back from it.
            set_timeout(
                move || {
                    if !document().has_focus().unwrap_or(true) {
                        self.away.try_set_value(true);
                    }
                },
                Duration::ZERO,
            );
        };
        let back = move || {
            if self.is_hidden() {
                self.away.set_value(true);
                return;
            }
            self.look_at_the_day();
            if self.away.get_value() && self.asked() {
                self.refresh();
            }
        };
        let handles = [
            window_event_listener(ev::blur, move |_| left()),
            window_event_listener(ev::focus, move |_| back()),
        ];
        // A window that was hidden may come back without a focus event.
        let shown = Closure::<dyn FnMut()>::new(back);
        let page = document();
        let event = "visibilitychange";
        let _ = page.add_event_listener_with_callback(event, shown.as_ref().unchecked_ref());
        let shown = send_wrapper::SendWrapper::new(shown);
        on_cleanup(move || {
            handles.into_iter().for_each(WindowListenerHandle::remove);
            let _ = document()
                .remove_event_listener_with_callback(event, shown.as_ref().unchecked_ref());
        });
        // While the writer is on the page, only its own window hears of this.
        Effect::new(move |_| {
            if !self.open.page_ready.get() {
                return;
            }
            let Some(page) = preview_document(self.open.frame).and_then(|page| page.default_view())
            else {
                return;
            };
            let listen = |event: &str, act: Closure<dyn FnMut()>| {
                let _ = page.add_event_listener_with_callback(event, act.as_ref().unchecked_ref());
                // Lives as long as the page, which lives as long as the editor.
                act.forget();
            };
            listen("blur", Closure::new(left));
            listen("focus", Closure::new(back));
        });
    }
}

fn is_paused_for(status: &Status, reason: &str) -> bool {
    matches!(&status.availability, Availability::Paused { message, .. } if message == reason)
}

/// Whether there are versions to look at.
pub(crate) fn has_history(availability: &Availability) -> bool {
    match availability {
        Availability::NoGit { .. } | Availability::Off { .. } => false,
        Availability::Found { .. } | Availability::On | Availability::Paused { .. } => true,
    }
}

/// The service refuses a whole question over one name that it never answers
/// for. A document can still have a picture in a folder such as `.drafts`.
pub(crate) fn can_have_versions(file: &str) -> bool {
    !file.split('/').any(|name| name.starts_with('.'))
}

/// Keeps the older versions that are already on show below the newest ones.
/// Versions are only ever added on top.
fn join(newest: &mut Page, shown: &Page) {
    let Some(last) = newest.versions.last() else {
        return;
    };
    let place = shown
        .versions
        .iter()
        .position(|version| version.id == last.id);
    if let Some(older) = place.and_then(|place| shown.versions.get(place + 1..))
        && !older.is_empty()
    {
        newest.versions.extend_from_slice(older);
        newest.more = shown.more;
    }
}

/// Whether something in `files`, or in the whole project, differs from the last
/// version. A Mac or a PC takes a name in other letters for the same file.
pub(crate) fn has_changed(changes: &[Change], files: Option<&[String]>) -> bool {
    let Some(files) = files else {
        return !changes.is_empty();
    };
    changes.iter().any(|change| {
        let path = change.path.to_lowercase();
        files.iter().any(|file| file.to_lowercase() == path)
    })
}

#[cfg(test)]
mod tests {
    use super::super::model::{FileKind, VersionKind, What};
    use super::*;

    fn page(ids: &[&str], more: bool) -> Page {
        let version = |id: &&str| Version {
            id: id.to_string(),
            note: String::new(),
            kind: VersionKind::Saved,
            author: String::new(),
            time: String::new(),
            files: 1,
            other_documents: 0,
        };
        Page {
            versions: ids.iter().map(version).collect(),
            more,
        }
    }

    #[test]
    fn the_refusal_to_go_back_is_translated() {
        assert_ne!(crate::i18n::text_in(UNSAVED, true), UNSAVED);
    }

    #[test]
    fn older_versions_stay_on_show() {
        for (newest, shown, joined) in [
            // Nothing is new, and the writer had asked for more.
            (
                page(&["d", "c"], true),
                page(&["d", "c", "b", "a"], false),
                page(&["d", "c", "b", "a"], false),
            ),
            // One is new.
            (
                page(&["e", "d"], true),
                page(&["d", "c", "b"], true),
                page(&["e", "d", "c", "b"], true),
            ),
            // Nothing older was on show.
            (
                page(&["d", "c"], true),
                page(&["d", "c"], false),
                page(&["d", "c"], true),
            ),
            // So many are new that some between them aren't known.
            (
                page(&["h", "g"], true),
                page(&["d", "c"], false),
                page(&["h", "g"], true),
            ),
            (page(&[], false), page(&["d"], false), page(&[], false)),
        ] {
            let mut page = newest;
            join(&mut page, &shown);
            assert_eq!(page, joined);
        }
    }

    #[test]
    fn only_the_newest_question_gets_its_answer() {
        let owner = Owner::new();
        owner.with(|| {
            let turns = Turns::new();
            let first = turns.take();
            assert!(first.is_last());
            let second = turns.take();
            assert!(!first.is_last() && second.is_last());
            // The other kind of question has its own numbers.
            Turns::new().take();
            assert!(second.is_last());
            owner.cleanup();
            assert!(!second.is_last(), "the editor is closed");
            assert!(!turns.take().is_last());
        });
    }

    #[test]
    fn changes_count_for_the_files_on_show() {
        let change = |path: &str| Change {
            path: path.into(),
            kind: FileKind::Text,
            what: What::Changed,
            title: None,
            sections: Vec::new(),
        };
        let changes = [change("Shared/Steps.txt")];
        let files = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(has_changed(&changes, None));
        assert!(!has_changed(&[], None));
        assert!(has_changed(
            &changes,
            Some(&files(&["a.ad", "Shared/Steps.txt"]))
        ));
        assert!(has_changed(&changes, Some(&files(&["shared/steps.txt"]))));
        assert!(!has_changed(&changes, Some(&files(&["Steps.txt"]))));
    }

    #[test]
    fn a_picture_in_a_hidden_folder_is_left_out() {
        assert!(can_have_versions("art/pump 1.png"));
        assert!(!can_have_versions(".drafts/pump.png"));
        assert!(!can_have_versions("art/.pump.png"));
    }
}
