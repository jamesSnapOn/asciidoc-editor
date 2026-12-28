//! **Save version…**: the buttons, and the dialog where the writer sees what
//! has changed, describes it and saves a version.

use super::{
    Versions,
    dialog::{FileList, Row, VersionDialog, Window},
    model::{Availability, Change, FileKind, Status, What},
    session::{PanelTab, Session},
};
use crate::{
    document_settings::plain_text,
    editor_icon::icon,
    http::NOT_REACHED,
    i18n::{lookup, swedish, text, tr},
    line_ends::for_editor,
    page_view::preview_document,
    workspace::{News, STILL_CHANGING, TRIES},
};
use leptos::{html, prelude::*, task::spawn_local};
use regex::Regex;
use std::{cmp::Ordering, collections::BTreeSet, sync::LazyLock};
use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement, MouseEvent, Node};

const NOTHING: &str = "Nothing has changed since the last version.";
const PREPARING: &str = "Preparing…";
const SAVING: &str = "Saving the version…";
const SAVED: &str = "The version is saved.";
const MORE: &str = "More files have changed. Look through the list, then save the version.";
const OLDER: &str = "Another program changed these files, and the page shows their older text: {}. The version gets the files as they are now.";
const OUTSIDE: &str =
    "The file on the page isn't part of the project, so it isn't in this version.";
const LEFT: &str =
    "No version is saved, because you changed to another document. Choose Save version… again.";
const UNKNOWN: &str = "The local service doesn't answer, so it isn't known whether the version was saved. Choose Save version again when it answers. The same version is never saved twice.";
const SAME: &str = "The files you chose are the same as in the last version now.";
pub(super) const NEWER: &str =
    "The project has a newer version since the list was read, and it may be yours.";
const ALREADY: &str = "The version was already saved, with the note “{}”.";
pub(super) const RENEWED: &str = "The list shows what is left.";
const NO_NOTE: &str = "Describe what changed.";
const BAD_NOTE: &str = "Describe what changed on one line, with at most 200 characters.";
pub(super) const NO_FILE: &str = "Choose at least one file.";
/// The longest note that the service takes, in characters.
const LONGEST_NOTE: usize = 200;
/// A longer title is cut off in a suggestion, so that two of them fit in a note.
const LONGEST_TITLE: usize = 60;

/// What the dialog offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ToSave {
    /// Read after every open document was saved.
    pub changes: Vec<Change>,
    /// Files that the page shows as they were before another program changed
    /// them.
    pub older: Vec<String>,
    /// The last version at that time.
    pub last: Option<String>,
}

/// Whether a version can be saved now. If not, the panel says why.
pub(super) fn can_save(status: &Status) -> bool {
    status.availability == Availability::On && status.writer.is_some()
}

impl Session {
    /// Nothing differs from the last version, as far as anybody knows.
    fn has_nothing_to_save(self) -> bool {
        let same = |status: &Status| can_save(status) && status.changes.is_empty();
        !self.stale.get()
            && !self.unsaved.get()
            && self.status.with(|status| status.as_ref().is_some_and(same))
    }

    pub(super) fn has_unsaved(self) -> bool {
        let has_unsaved = self.open.has_unsaved.try_get_value();
        has_unsaved.is_some_and(|has_unsaved| has_unsaved())
    }

    /// Tells the writer in the status bar, because the panel can be out of
    /// sight. When this document is out of sight too, the one on show says it.
    pub(super) fn say(self, message: impl Into<String>) {
        let message = message.into();
        if self.is_behind() {
            let stays = self.not_saved.get_value().as_ref() == Some(&message);
            return self.tell(News::Said(message, stays));
        }
        self.told.set_value(Some(message.clone()));
        self.open.notice.set(Some(message));
    }

    /// Takes back what `say` said, unless the status bar says something else,
    /// or a document still can't be saved.
    pub(super) fn unsay(self) {
        let told = self.told.get_value();
        if told.is_none() || told == self.not_saved.get_value() {
            return;
        }
        self.told.set_value(None);
        if self.open.notice.with_untracked(|now| *now == told) {
            self.open.notice.set(None);
        }
    }

    /// Something is under way, or a dialog about versions is open.
    pub(super) fn is_busy(self) -> bool {
        self.working.get_untracked().is_some()
            || self.to_save.with_untracked(Option::is_some)
            || self.to_restore.with_untracked(Option::is_some)
    }

    /// Saves every open document, reads what has changed and opens the dialog.
    /// When the project can't save a version yet, the panel says why.
    pub fn prepare_version(self) {
        if self.is_busy() {
            return;
        }
        self.go_on();
        // Every document gets another try.
        self.not_saved.set_value(None);
        self.unsay();
        let refused = |status: &Status| !can_save(status);
        if self
            .status
            .with_untracked(|status| status.as_ref().is_some_and(refused))
        {
            return self.lead_to_panel();
        }
        settle(self);
        // At once, so that a second press finds it.
        self.working.set(Some(PREPARING));
        spawn_local(async move {
            match self.change(PREPARING, self.read_changes()).await {
                Some(Ok((status, to_save))) => self.offer(status, to_save),
                Some(Err(reason)) => self.refuse(reason),
                None => (),
            }
        });
    }

    /// Says why there is no dialog.
    pub(super) fn refuse(self, reason: String) {
        if self.tab.get_untracked() == PanelTab::Versions {
            self.error.set(Some(reason.clone()));
        }
        self.say(reason);
    }

    fn offer(self, status: Status, to_save: ToSave) {
        let ready = can_save(&status);
        self.show(status);
        if !ready {
            self.lead_to_panel();
            if self.is_behind() {
                self.say(LEFT);
            }
        } else if to_save.changes.is_empty() {
            self.say(NOTHING);
        } else if self.is_behind() {
            // A dialog would block the window without being seen.
            self.say(LEFT);
        } else {
            self.to_save.set(Some(to_save));
        }
    }

    /// What has changed, once every open document is saved. The writer can go
    /// on typing meanwhile, and that belongs to the version too.
    async fn read_changes(self) -> Result<(Status, ToSave), String> {
        for _ in 0..TRIES {
            let Some(versions) = self.versions() else {
                break;
            };
            // Asked first: in a project that is paused, a saved text could keep
            // it from going back.
            let status = versions.status().await?;
            if !can_save(&status) {
                return Ok((status, ToSave::default()));
            }
            if !self.has_unsaved() {
                let mut changes = status.changes.clone();
                changes.sort_by(|one, other| in_order(&one.path, &other.path));
                let change = |path: &str| changes.iter().find(|change| change.path == path);
                let is_gone = |path: &str| Some(change(path)?.what == What::Removed);
                let older = self.older_on_page(is_gone).await;
                if !self.has_unsaved() {
                    let last = status.last.clone();
                    let to_save = ToSave {
                        changes,
                        older,
                        last,
                    };
                    return Ok((status, to_save));
                }
            }
            let Some(save_open) = self.open.save_open.try_get_value() else {
                break;
            };
            if let Err(reason) = save_open().await {
                self.not_saved.try_set_value(Some(reason.clone()));
                return Err(reason);
            }
        }
        Err(STILL_CHANGING.into())
    }

    /// The files of the document on the page that have another text now than
    /// the page shows. `is_gone` says whether a file isn't in the folder any
    /// more, or `None` for one that doesn't matter.
    pub(super) async fn older_on_page(self, is_gone: impl Fn(&str) -> Option<bool>) -> Vec<String> {
        let document = self.open.document.try_get_untracked().flatten();
        let resources = self.open.resources.try_get_value().flatten();
        let (Some(document), Some(resources)) = (document, resources) else {
            return Vec::new();
        };
        let composition = self.open.composition.try_get_value().flatten();
        let mut texts = composition.map_or_else(Default::default, |known| known.files());
        if let Some(source) = self.open.source.try_get_untracked() {
            texts.insert(document.clone(), source);
        }
        let up = "../".repeat(document.matches('/').count());
        let mut older = Vec::new();
        for (path, shown) in texts {
            let Some(is_gone) = is_gone(&path) else {
                continue;
            };
            let differs = is_gone
                || match resources.read(&document, &format!("{up}{path}")).await {
                    Ok(file) => for_editor(file.source) != shown,
                    // Nothing is known, so nothing is claimed.
                    Err(_) => false,
                };
            if differs {
                older.push(path);
            }
        }
        older
    }

    /// Adds the version that the writer asked for. `unsure` is an earlier press
    /// that never got an answer. `None` once the editor is closed.
    async fn save_version(self, press: Press, unsure: Option<Press>) -> Option<Outcome> {
        let versions = self.versions()?;
        let saving = async { Ok(self.try_to_save(&*versions, press, unsure).await) };
        let outcome = self.change(SAVING, saving).await?;
        Some(outcome.unwrap_or_else(|reason| Outcome::Again(vec![reason], None)))
    }

    async fn try_to_save(
        self,
        versions: &dyn Versions,
        press: Press,
        unsure: Option<Press>,
    ) -> Outcome {
        if let Some(earlier) = unsure {
            match versions.made(&earlier.mark).await {
                Err(_) => return Outcome::Unknown(earlier),
                Ok(Some(_)) if earlier.asks_the_same_as(&press) => {
                    return Outcome::Closed(SAVED.into());
                }
                Ok(Some(version)) => {
                    return self.look_again(Known::Already(version.note), earlier).await;
                }
                Ok(None) => match versions.status().await {
                    Err(_) => return Outcome::Unknown(earlier),
                    // The service can have been started again since, and then it
                    // has forgotten what it made.
                    Ok(status) if status.last != earlier.last => {
                        return self.look_again(Known::Newer, earlier).await;
                    }
                    Ok(_) => (),
                },
            }
        }
        if let Err(reason) = self.save_late_text().await {
            return Outcome::Again(vec![reason], None);
        }
        let Err(reason) = versions.save(&press.note, &press.files, &press.mark).await else {
            return Outcome::Closed(SAVED.into());
        };
        // Also an answer can be lost on its way.
        match versions.made(&press.mark).await {
            Ok(Some(_)) => Outcome::Closed(SAVED.into()),
            Ok(None) if reason == NOT_REACHED => self.look_again(Known::Lost, press).await,
            Ok(None) => self.look_again(Known::Refused(reason), press).await,
            Err(_) => Outcome::Unknown(press),
        }
    }

    /// Reads the project again after a press that didn't simply work, and tells
    /// the writer what is known about it.
    async fn look_again(self, mut known: Known, press: Press) -> Outcome {
        let (status, now) = match self.read_changes().await {
            Ok(read) => read,
            Err(silent) => {
                let refused = matches!(known, Known::Refused(_));
                if silent == NOT_REACHED && matches!(known, Known::Lost | Known::Newer) {
                    return Outcome::Unknown(press);
                }
                // The old list stays, and nothing more is claimed about it.
                let doubt = (!refused).then_some(press);
                return Outcome::Again(vec![known.words(), silent], doubt);
            }
        };
        // The service was started again since, and doesn't know its versions.
        if matches!(known, Known::Lost) && status.last != press.last {
            known = Known::Newer;
        }
        if !can_save(&status) {
            return Outcome::Panel(status, known.words());
        }
        if now.changes.is_empty() {
            return Outcome::Closed(match known {
                Known::Already(_) => known.words(),
                _ => NOTHING.into(),
            });
        }
        let more = !self.has_listed(&now);
        self.to_save.set(Some(now));
        let mut reasons = vec![known.words()];
        if reasons[0] == NOTHING {
            reasons[0] = SAME.into();
        }
        if status.last != press.last {
            reasons.push(RENEWED.into());
        }
        if more {
            reasons.push(MORE.into());
        }
        Outcome::Again(reasons, None)
    }

    /// Text can still reach a document while the dialog is open, for example a
    /// picture that took long to save. A file that the writer hasn't seen in
    /// the list isn't left out in silence.
    async fn save_late_text(self) -> Result<(), String> {
        if !self.has_unsaved() {
            return Ok(());
        }
        let (status, now) = self.read_changes().await?;
        // The service has the reason when nothing can be saved any more.
        if !can_save(&status) || self.has_listed(&now) {
            return Ok(());
        }
        self.to_save.set(Some(now));
        Err(MORE.into())
    }

    /// The list in the dialog has every one of these files.
    fn has_listed(self, now: &ToSave) -> bool {
        self.to_save.with_untracked(|listed| {
            let listed = listed.iter().flat_map(|listed| &listed.changes);
            let listed: BTreeSet<_> = listed.map(|change| &change.path).collect();
            now.changes
                .iter()
                .all(|change| listed.contains(&change.path))
        })
    }
}

/// One press on **Save version**.
#[derive(Clone)]
struct Press {
    note: String,
    files: Vec<String>,
    /// Tells this press from every other one, so that the service can say what
    /// came of it. Each press has a new one, also when it asks for the same.
    mark: String,
    /// The last version when the list was read.
    last: Option<String>,
}

impl Press {
    fn new(note: String, files: Vec<String>, last: Option<String>) -> Self {
        let mark = new_mark();
        Self {
            note,
            files,
            mark,
            last,
        }
    }

    fn asks_the_same_as(&self, other: &Self) -> bool {
        self.note.trim() == other.note.trim() && self.files == other.files
    }
}

pub(super) fn new_mark() -> String {
    format!("{}-{}", js_sys::Date::now(), js_sys::Math::random())
}

/// What is known about a press that didn't simply work.
enum Known {
    /// The service said why it made no version.
    Refused(String),
    /// The answer never came, and the service knows of no version.
    Lost,
    /// The same, but the project has a version that wasn't there before.
    Newer,
    /// It made a version with this note, and the writer has gone on since.
    Already(String),
}

impl Known {
    fn words(&self) -> String {
        match self {
            Self::Refused(reason) => reason.clone(),
            Self::Lost => NOT_REACHED.into(),
            Self::Newer => NEWER.into(),
            Self::Already(note) => fill(ALREADY, &[note], swedish()),
        }
    }
}

/// What came of a press.
enum Outcome {
    /// Nothing is left to do, and this tells why.
    Closed(String),
    /// The writer can look at the list and press again, for these reasons. The
    /// press comes along when its version can still turn out to be there.
    Again(Vec<String>, Option<Press>),
    /// Nothing can be saved now, and the panel has the way on. The text is what
    /// is known about the press.
    Panel(Status, String),
    /// Nobody answers, so the version can be there or not.
    Unknown(Press),
}

/// A few texts on the page, such as the title of the contents, only count once
/// the focus leaves them. The button doesn't take it, so that the writer can go
/// on in the same place.
pub(super) fn settle(session: Session) {
    if let Some(place) = Place::of(session)
        && place.element.is_content_editable()
    {
        let _ = place.element.blur();
        place.restore();
    }
}

/// Where the writer is at work on the page.
#[derive(Clone)]
pub(crate) struct Place {
    page: Document,
    element: HtmlElement,
    scroll: (f64, f64),
    /// Where the selection starts and where it ends.
    selection: Option<[(Node, u32); 2]>,
}

impl Place {
    /// `None` when the keyboard isn't on the page.
    pub(crate) fn of(session: Session) -> Option<Self> {
        let frame = session.open.frame.get_untracked()?;
        let active = document().active_element()?;
        if &active != frame.unchecked_ref::<web_sys::Element>() {
            return None;
        }
        let page = preview_document(session.open.frame)?;
        let window = page.default_view()?;
        let selection = page.get_selection().ok().flatten().and_then(|selection| {
            Some([
                (selection.anchor_node()?, selection.anchor_offset()),
                (selection.focus_node()?, selection.focus_offset()),
            ])
        });
        Some(Self {
            // The page has classes of its own, so a checked cast would fail.
            element: page.active_element()?.unchecked_into(),
            scroll: (window.scroll_x().ok()?, window.scroll_y().ok()?),
            selection,
            page,
        })
    }

    pub(crate) fn restore(self) {
        if !self.element.is_connected() {
            return;
        }
        let _ = self.element.focus();
        if let Some([(anchor, start), (focus, end)]) = self.selection
            && anchor.is_connected()
            && focus.is_connected()
            && let Ok(Some(selection)) = self.page.get_selection()
        {
            let _ = selection.set_base_and_extent(&anchor, start, &focus, end);
        }
        if let Some(window) = self.page.default_view() {
            window.scroll_to_with_x_and_y(self.scroll.0, self.scroll.1);
        }
    }
}

/// Fills the places in a text. Titles and names can have any words in them, so
/// this doesn't go through the search for a translation.
pub(crate) fn fill(key: &'static str, values: &[&str], swedish: bool) -> String {
    let template = if swedish { lookup(key) } else { key };
    let mut parts = template.split("{}");
    let mut filled = parts.next().unwrap_or_default().to_owned();
    for (part, value) in parts.zip(values) {
        filled.push_str(value);
        filled.push_str(part);
    }
    filled
}

/// A title without its footnotes, which can have brackets of their own.
fn without_footnotes(title: &str) -> String {
    static START: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"footnote(ref)?:[\w-]*\[").expect("footnote"));
    let (mut kept, mut rest) = (String::new(), title);
    while let Some(start) = START.find(rest) {
        let (mut open, mut escaped) = (1, rest[..start.start()].ends_with('\\'));
        let end = if escaped {
            None
        } else {
            rest[start.end()..].char_indices().find_map(|(at, c)| {
                match c {
                    _ if escaped => (),
                    '[' => open += 1,
                    ']' => open -= 1,
                    _ => (),
                }
                escaped = c == '\\' && !escaped;
                (open == 0).then_some(start.end() + at + 1)
            })
        };
        // One that never ends is only text.
        kept.push_str(&rest[..end.map_or(start.end(), |_| start.start())]);
        rest = &rest[end.unwrap_or(start.end())..];
    }
    kept + rest
}

/// A title as a reader sees it, without the signs that format it.
pub(super) fn plain(title: &str) -> String {
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<h2[^>]*>(.*?)</h2>").expect("rendered heading"));
    // A footnote stands somewhere else, and an icon is a picture.
    static ASIDE: LazyLock<Regex> = LazyLock::new(|| {
        let aside = r#"(?s)<sup class="footnote[^>]*>.*?</sup>|<span class="icon[^>]*>.*?</span>"#;
        Regex::new(aside).expect("rendered footnote or icon")
    });
    static TAGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<[^<>]+>").expect("rendered heading tags"));
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Most titles are only words, and there can be hundreds.
    if !title.contains(|c: char| "*_`#^~{}[]<>:&+\\$(".contains(c)) {
        return words(title);
    }
    // Without `experimental`, the names of keys and menus stay in their signs.
    let title = &without_footnotes(title);
    let rendered = asciidoc_html5::convert(&format!("= _\n:experimental:\n\n== {title}\n"));
    HEADING.captures(&rendered).map_or_else(
        || words(title),
        |heading| {
            let shown = ASIDE.replace_all(&heading[1], "");
            words(&plain_text(&TAGS.replace_all(&shown, "")))
        },
    )
}

fn shorten(title: String) -> String {
    if title.chars().count() <= LONGEST_TITLE {
        return title;
    }
    let start: String = title.chars().take(LONGEST_TITLE - 1).collect();
    format!("{}…", start.trim_end())
}

/// Sorts names as a person does, with 9 before 14.
pub(super) fn in_order(one: &str, other: &str) -> Ordering {
    let digits =
        |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (mut left, mut right) = (one, other);
    while !left.is_empty() && !right.is_empty() {
        let lengths = (digits(left), digits(right));
        let order;
        if lengths.0 > 0 && lengths.1 > 0 {
            let (number, rest) = left.split_at(lengths.0);
            let (against, after) = right.split_at(lengths.1);
            let (number, against) = (
                number.trim_start_matches('0'),
                against.trim_start_matches('0'),
            );
            // Any length fits this way.
            order = number.len().cmp(&against.len()).then(number.cmp(against));
            (left, right) = (rest, after);
        } else {
            let (mut rest, mut after) = (left.chars(), right.chars());
            order = rest.next().cmp(&after.next());
            (left, right) = (rest.as_str(), after.as_str());
        }
        if order.is_ne() {
            return order;
        }
    }
    left.len().cmp(&right.len()).then_with(|| one.cmp(other))
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A first note for a version with these changes. Empty when there are none.
pub(crate) fn suggestion(changes: &[Change]) -> String {
    suggestion_in(changes, swedish())
}

fn suggestion_in(changes: &[Change], swedish: bool) -> String {
    let mut sections: Vec<String> = Vec::new();
    for section in changes.iter().flat_map(|change| &change.sections) {
        let section = shorten(plain(section));
        if !section.is_empty() && !sections.contains(&section) {
            sections.push(section);
        }
    }
    let fill = |key, values: &[&str]| fill(key, values, swedish);
    match &sections[..] {
        [] => (),
        [one] => return fill("Updated {}", &[one]),
        [one, two] => return fill("Updated {} and {}", &[one, two]),
        [one, others @ ..] => {
            let others = others.len().to_string();
            return fill("Updated {} and {} other sections", &[one, &others]);
        }
    }
    match changes {
        [] => String::new(),
        [picture] if picture.kind == FileKind::Picture && picture.what != What::Removed => {
            let key = match picture.what {
                What::Added => "New picture {}",
                _ => "Replaced {}",
            };
            fill(key, &[&shorten(file_name(&picture.path).to_owned())])
        }
        [_] => fill("Updated 1 file", &[]),
        files => fill("Updated {} files", &[&files.len().to_string()]),
    }
}

/// What happened to a file, in a word or two.
fn what(change: &Change) -> &'static str {
    match (&change.what, &change.kind) {
        (What::Added, _) => "new",
        (What::Removed, _) => "removed",
        (What::Changed, FileKind::Text) => "text",
        (What::Changed, FileKind::Picture) => "picture replaced",
        (What::Changed, FileKind::Other) => "file",
    }
}

/// What the writer knows a file by: the title of a document, or its file name.
fn name(change: &Change) -> String {
    let title = change.title.as_deref().map(plain);
    title
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| file_name(&change.path).to_owned())
}

/// Why a version can't be saved with this note.
fn problem(note: &str) -> Option<&'static str> {
    let note = note.trim();
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    if note.is_empty() {
        Some(NO_NOTE)
    } else if note.contains(breaks) || note.chars().count() > LONGEST_NOTE {
        Some(BAD_NOTE)
    } else {
        None
    }
}

/// Opens the dialog, or the panel when the project can't save a version yet.
/// Not on the page in a session that can only look at the project.
#[component]
pub(crate) fn SaveVersionButton(session: Session) -> impl IntoView {
    let nothing = Memo::new(move |_| session.has_nothing_to_save());
    let preparing = move || session.working.get() == Some(PREPARING);
    session.can_change().then(|| {
        view! {
            // It stays reachable with the keyboard, which finds the reason there.
            <button type="button" class="button save-version"
                aria-disabled=move || (nothing.get() || session.working.get().is_some()).then_some("true")
                title=move || nothing.get().then(|| text(NOTHING))
                on:mousedown=|event: MouseEvent| event.prevent_default()
                on:click=move |_| session.prepare_version()>
                {icon("history")}
                // Both have their place, so that nothing beside them moves.
                <span class="save-version-label" class:preparing=preparing>
                    <span>{tr("Save version…")}</span>
                    <span>{tr(PREPARING)}</span>
                </span>
            </button>
        }
    })
}

#[component]
pub(crate) fn SaveVersionDialog(session: Session) -> impl IntoView {
    let preparing = move || session.working.get() == Some(PREPARING);
    // What was said about a version is old once the writer goes on.
    Effect::new(move |before: Option<()>| {
        session.open.source.track();
        session.open.unsaved.track();
        if before.is_some() {
            session.unsay();
        }
    });
    view! {
        // The buttons show the same. This says it, and only once.
        <p class="save-version-progress" role="status">{move || preparing().then(|| text(PREPARING))}</p>
        <Show when=move || session.to_save.with(Option::is_some)>
            <SaveForm session/>
        </Show>
    }
}

#[component]
fn SaveForm(session: Session) -> impl IntoView {
    let window = Window::new(session);
    let field = NodeRef::<html::Input>::new();
    // Until the writer types, the note is a suggestion that follows the ticks.
    let last = move || {
        session
            .to_save
            .with_untracked(|shown| shown.as_ref()?.last.clone())
    };
    let kept = session.kept_note.try_update_value(Option::take).flatten();
    // Once there is another version, the note can be about what that one has.
    let kept = kept.filter(|(_, before)| *before == last());
    let typed = RwSignal::new(kept.map(|(note, _)| note));
    let left_out = RwSignal::new(BTreeSet::<String>::new());
    // A press that nobody has answered yet.
    let unsure = StoredValue::new(None::<Press>);

    let changes = Memo::new(move |_| {
        let changes = session
            .to_save
            .with(|shown| shown.as_ref().map(|shown| shown.changes.clone()));
        changes.unwrap_or_default()
    });
    let rows = Memo::new(move |_| {
        changes.with(|changes| {
            let row = |change: &Change| Row {
                path: change.path.clone(),
                name: name(change),
                what: Some(what(change)),
                uses: None,
            };
            changes.iter().map(row).collect::<Vec<_>>()
        })
    });
    let chosen = Memo::new(move |_| {
        let (mut changes, left_out) = (changes.get(), left_out.get());
        changes.retain(|change| !left_out.contains(&change.path));
        changes
    });
    let suggested = Memo::new(move |_| chosen.with(|chosen| suggestion(chosen)));
    let note = move || typed.get().unwrap_or_else(|| suggested.get());
    let problem = Memo::new(move |_| {
        if chosen.with(Vec::is_empty) {
            Some(NO_FILE)
        } else {
            problem(&note())
        }
    });
    let working = move || session.working.get().is_some();
    let state = move || {
        if working() {
            Some(SAVING)
        } else {
            problem.get()
        }
    };
    let opened = move |()| {
        if let Some(field) = field.get_untracked() {
            // The note comes in after this, and would take the selection away.
            field.set_value(&untrack(note));
            let _ = field.focus();
            field.select();
        }
    };
    let submit = move || {
        if let Some(problem) = problem.get_untracked() {
            if problem != NO_FILE
                && let Some(field) = field.get_untracked()
            {
                let _ = field.focus();
            }
            return;
        }
        window.errors.set(Vec::new());
        let note = untrack(note);
        let last = last();
        let files = chosen.with_untracked(|chosen| chosen.iter().map(|c| c.path.clone()).collect());
        // At once, so that a second press finds it.
        session.working.set(Some(SAVING));
        spawn_local(async move {
            let press = Press::new(note, files, last.clone());
            let Some(outcome) = session.save_version(press, unsure.get_value()).await else {
                return;
            };
            unsure.set_value(None);
            let reasons = match outcome {
                Outcome::Closed(message) => {
                    if message == SAVED {
                        session.said.set(Some(SAVED));
                        let shown = session.to_save.get_untracked();
                        if shown.is_some_and(|shown| !shown.older.is_empty()) {
                            // The new version has a text that the page doesn't show.
                            session.files_can_differ();
                        }
                    }
                    session.say(message);
                    return window.close();
                }
                Outcome::Again(reasons, press) => {
                    unsure.set_value(press);
                    reasons
                }
                Outcome::Panel(status, message) => {
                    // While the project is paused, the status is about other
                    // versions than those that the note was for.
                    let paused = status.availability != Availability::On;
                    if paused || !status.changes.is_empty() {
                        let last = if paused { last } else { status.last.clone() };
                        let note = typed.get_untracked().map(|note| (note, last));
                        session.kept_note.set_value(note);
                    }
                    window.close_for_good();
                    session.show(status);
                    session.lead_to_panel();
                    return session.say(message);
                }
                Outcome::Unknown(press) => {
                    unsure.set_value(Some(press));
                    vec![UNKNOWN.into()]
                }
            };
            window.errors.set(reasons);
        });
    };
    let hint = move || {
        session.to_save.with(|shown| {
            let older = shown
                .as_ref()
                .filter(|shown| !shown.older.is_empty())
                .map(|shown| fill(OLDER, &[&shown.older.join(", ")], swedish()));
            older.or_else(|| {
                let outside = session.open.document.with(Option::is_none);
                outside.then(|| text(OUTSIDE))
            })
        })
    };
    view! {
        <VersionDialog window title=Signal::derive(|| text("Save version")) button="Save version"
            state=Signal::derive(state) submit opened closed=move |()| session.to_save.set(None)>
            <label class="save-version-note">
                <span>{tr("What changed?")}</span>
                <input type="text" autocomplete="off" node_ref=field prop:value=note readonly=working
                    aria-invalid=move || (problem.get() == Some(BAD_NOTE)).then_some("true")
                    on:input=move |event| typed.set(Some(event_target_value(&event)))/>
            </label>
            <FileList heading="Included in this version" rows left_out fixed=Signal::derive(working)/>
            {move || hint().map(|hint| view! { <p class="version-dialog-hint">{hint}</p> })}
        </VersionDialog>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, kind: FileKind, what: What, sections: &[&str]) -> Change {
        Change {
            path: path.into(),
            kind,
            what,
            title: None,
            sections: sections.iter().map(|section| section.to_string()).collect(),
        }
    }

    fn text(sections: &[&str]) -> Change {
        change("texts/a.asc", FileKind::Text, What::Changed, sections)
    }

    #[test]
    fn a_suggestion_names_what_changed() {
        let picture = |path: &str, what| change(path, FileKind::Picture, what, &[]);
        let new = || picture("art/hatch 1.png", What::Added);
        let replaced = || picture("art/lock.svg", What::Changed);
        for (changes, english, swedish) in [
            (vec![], "", ""),
            (vec![text(&["Vents"])], "Updated Vents", "Uppdaterade Vents"),
            // A picture beside a section isn't named.
            (
                vec![replaced(), text(&["Nuts and bolts"])],
                "Updated Nuts and bolts",
                "Uppdaterade Nuts and bolts",
            ),
            (
                vec![text(&["Nuts and bolts"]), text(&["Lamps"])],
                "Updated Nuts and bolts and Lamps",
                "Uppdaterade Nuts and bolts och Lamps",
            ),
            (
                vec![text(&["Vents", "Lamps"]), text(&["Frost"])],
                "Updated Vents and 2 other sections",
                "Uppdaterade Vents och 2 andra avsnitt",
            ),
            (vec![replaced()], "Replaced lock.svg", "Ersatte lock.svg"),
            (
                vec![new()],
                "New picture hatch 1.png",
                "Ny bild hatch 1.png",
            ),
            (
                vec![new(), replaced()],
                "Updated 2 files",
                "Uppdaterade 2 filer",
            ),
            (
                vec![picture("a.png", What::Removed)],
                "Updated 1 file",
                "Uppdaterade 1 fil",
            ),
            (
                vec![
                    text(&[]),
                    change("b.csv", FileKind::Other, What::Added, &[]),
                ],
                "Updated 2 files",
                "Uppdaterade 2 filer",
            ),
        ] {
            assert_eq!(suggestion_in(&changes, false), english);
            assert_eq!(suggestion_in(&changes, true), swedish);
        }
    }

    #[test]
    fn a_title_is_shown_as_a_reader_sees_it() {
        for (title, plain_title) in [
            ("Nuts & bolts", "Nuts & bolts"),
            ("*Never* lift the `hatch`", "Never lift the hatch"),
            ("[[shut]]Shut it", "Shut it"),
            (
                "link:https://example.com[Our site] and more",
                "Our site and more",
            ),
            ("Use {product}", "Use {product}"),
            ("(((pumps, big))) Pumps", "Pumps"),
            ("The ((valve)) opens", "The valve opens"),
            (
                "indexterm:[pumps, big]Pumps and indexterm2:[valves]",
                "Pumps and valves",
            ),
            ("icon:heart[] Care", "Care"),
            ("Limitsfootnote:[See *below*.] for all", "Limits for all"),
            ("Limitsfootnote:[See the [first] note] Tail", "Limits Tail"),
            (
                "Limitsfootnote:a1[See link:u[*it* [2]\\] now]] Tail",
                "Limits Tail",
            ),
            ("Limitsfootnote:[See 1\\] or 2] Tail", "Limits Tail"),
            ("Limitsfootnote:[] Tail", "Limits Tail"),
            ("Open footnote:[See", "Open footnote:[See"),
            ("Press kbd:[Ctrl+S] to save", "Press Ctrl+S to save"),
            ("Press kbd:[F1]", "Press F1"),
            (
                "Open menu:File[Save > Copy] or btn:[OK]",
                "Open File › Save › Copy or OK",
            ),
            ("Area in m^2^ (new)", "Area in m2 (new)"),
            ("See [1] and [heart]", "See [1] and [heart]"),
            ("A < B", "A < B"),
            ("  Two   words ", "Two words"),
        ] {
            assert_eq!(plain(title), plain_title);
        }
        let long = "Word ".repeat(100);
        let suggested = suggestion_in(&[text(&[&long, "`x`", "{empty}", "x"])], false);
        assert!(suggested.starts_with("Updated Word Word"), "{suggested}");
        assert!(suggested.ends_with("Word… and x"), "{suggested}");
        assert_eq!(problem(&suggested), None);
        // A title of nothing but signs leaves the file name.
        let mut nameless = text(&[]);
        nameless.title = Some("{empty}".into());
        assert_eq!(name(&nameless), "a.asc");
    }

    #[test]
    fn numbers_in_names_are_sorted_as_numbers() {
        let mut names = [
            "b 1.txt",
            "a/page 105.asc",
            "a/page 14.asc",
            "a/page 014.asc",
            "a/page.asc",
            "a/page 9/z",
            "a/page 9.asc",
            "a/page 99999999999999999999999.asc",
            "a/page 100000000000000000000000.asc",
        ];
        names.sort_by(|one, other| in_order(one, other));
        assert_eq!(
            names,
            [
                "a/page 9.asc",
                "a/page 9/z",
                "a/page 014.asc",
                "a/page 14.asc",
                "a/page 105.asc",
                "a/page 99999999999999999999999.asc",
                "a/page 100000000000000000000000.asc",
                "a/page.asc",
                "b 1.txt",
            ]
        );
    }

    #[test]
    fn a_note_is_one_short_line() {
        assert_eq!(problem(" \t"), Some(NO_NOTE));
        assert_eq!(problem(&format!(" {} ", "å".repeat(200))), None);
        assert_eq!(problem(&"å".repeat(201)), Some(BAD_NOTE));
        assert_eq!(problem("One\u{2028}two"), Some(BAD_NOTE));
    }

    /// `tr` has a check of its own.
    #[test]
    fn every_other_text_has_a_swedish_one() {
        for key in [
            NOTHING,
            PREPARING,
            SAVING,
            SAVED,
            MORE,
            NO_NOTE,
            BAD_NOTE,
            NO_FILE,
            LEFT,
            UNKNOWN,
            SAME,
            NEWER,
            ALREADY,
            RENEWED,
            OLDER,
            OUTSIDE,
            "new",
            "removed",
            "picture replaced",
            "file",
            "{} of {} files chosen",
        ] {
            assert_ne!(lookup(key), key);
        }
    }
}
