//! The **Versions** side of the panel beside the document: turning versions on,
//! the timeline, and what the writer can do when versions don't work.

use super::{
    Version,
    model::{Availability, VersionKind},
    restore::RestoreButton,
    save::SaveVersionButton,
    session::{PanelTab, Session, has_changed, has_history},
    when::{self, Moment},
};
use crate::{
    editor_icon::icon,
    i18n::{swedish, text, text_in, tr, ui},
    user_settings::Writer,
};
use leptos::{html, prelude::*};
use std::cell::Cell;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, KeyboardEvent, MouseEvent};

/// Keeps the caret and the selection in the document when the writer clicks.
fn keep_focus(event: MouseEvent) {
    event.prevent_default();
}

/// Joins the tabs and their panels for screen readers. One page can have
/// several editors.
#[derive(Clone, Copy)]
pub(crate) struct Ids(u32);

impl Ids {
    pub fn new() -> Self {
        thread_local! {
            static LAST: Cell<u32> = const { Cell::new(0) };
        }
        Self(LAST.with(|last| {
            last.set(last.get() + 1);
            last.get()
        }))
    }

    pub fn tab(self, tab: PanelTab) -> String {
        format!("ade-tab-{tab:?}-{}", self.0)
    }

    pub fn panel(self, tab: PanelTab) -> String {
        format!("ade-panel-{tab:?}-{}", self.0)
    }
}

/// Switches the panel between the document's outline and its versions. What
/// concerns both sides is told below the tabs.
#[component]
pub(crate) fn PanelTabs(session: Session, ids: Ids) -> impl IntoView {
    let edit = NodeRef::<html::Button>::new();
    let versions = NodeRef::<html::Button>::new();
    // There are only two, so every key leads to the other one or to an end.
    let on_key = move |event: KeyboardEvent| {
        let shown = session.tab.get_untracked();
        let (first, last) = (PanelTab::Edit, PanelTab::Versions);
        let next = match event.key().as_str() {
            "ArrowLeft" | "ArrowRight" if shown == first => last,
            "ArrowLeft" | "ArrowRight" | "Home" => first,
            "End" => last,
            _ => return,
        };
        event.prevent_default();
        session.choose_tab(next);
        let button = if next == first { edit } else { versions };
        if let Some(button) = button.get_untracked() {
            let _ = button.focus();
        }
    };
    let tabs = [
        (PanelTab::Edit, edit, tr("Edit")),
        (PanelTab::Versions, versions, tr("Versions")),
    ];
    view! {
        <div class="dock-tabs" role="tablist" aria-label=tr("Side panel") on:keydown=on_key>
            {tabs.into_iter().map(|(tab, button, label)| {
                let shown = move || session.tab.get() == tab;
                view! {
                    <button type="button" class="button" role="tab" node_ref=button
                        id=ids.tab(tab) aria-controls=ids.panel(tab)
                        aria-selected=move || shown().to_string()
                        tabindex=move || if shown() { "0" } else { "-1" }
                        on:mousedown=keep_focus
                        on:click=move |_| session.choose_tab(tab)
                    >{label}</button>
                }
            }).collect_view()}
        </div>
        // Always there, so that a screen reader hears what comes in.
        <div class="dock-note" role="status">
            <Show when=move || session.reopen.get()>
                <p>{tr("The project's files may have changed. Open the project again to see what they have now.")}</p>
                <button type="button" class="button" on:click=move |_| {
                    let _ = window().location().reload();
                }>{tr("Open the project again")}</button>
            </Show>
        </div>
    }
}

/// How the project stands, as far as the panel looks different for it.
#[derive(Clone, PartialEq)]
enum State {
    /// Nobody has answered yet.
    Unknown,
    NoGit(String),
    Off,
    Found {
        connection: Option<String>,
        named: bool,
    },
    On {
        named: bool,
    },
    Paused {
        message: String,
        can_return: bool,
    },
}

impl State {
    fn of(session: Session) -> Self {
        session.status.with(|status| {
            let Some(status) = status else {
                return State::Unknown;
            };
            let named = status.writer.is_some();
            match status.availability.clone() {
                Availability::NoGit { message } => State::NoGit(message),
                Availability::Off { .. } => State::Off,
                Availability::Found { connection } => State::Found { connection, named },
                Availability::On => State::On { named },
                Availability::Paused {
                    message,
                    can_return,
                } => State::Paused {
                    message,
                    can_return,
                },
            }
        })
    }
}

/// What the writer has typed in the forms. Until then, a field shows what the
/// service knows, and a new answer never takes back what was typed.
#[derive(Clone, Copy)]
struct Typed {
    project: RwSignal<Option<String>>,
    name: RwSignal<Option<String>>,
    email: RwSignal<Option<String>>,
}

#[component]
pub(crate) fn VersionsPanel(session: Session, ids: Ids) -> impl IntoView {
    let state = Memo::new(move |_| State::of(session));
    let typed = Typed {
        project: RwSignal::new(None),
        name: RwSignal::new(None),
        email: RwSignal::new(None),
    };
    let shown = move || session.tab.get() == PanelTab::Versions;
    let heading = NodeRef::<html::H2>::new();
    let history = Memo::new(move |_| {
        let known = session
            .status
            .with(|status| status.as_ref().map(|s| has_history(&s.availability)));
        known.unwrap_or_default()
    });
    // The button that was pressed goes away with its form. The keyboard goes on
    // from the top of the panel instead of the start of the page. Nothing else
    // may take the focus: the writer can be at work in the document.
    let focused = StoredValue::new_local(None::<web_sys::Element>);
    Effect::new(move |before: Option<State>| {
        let now = state.get();
        if before.is_some_and(|before| before != now) {
            request_animation_frame(move || {
                let nowhere = document()
                    .active_element()
                    .is_none_or(|active| active.tag_name() == "BODY");
                let gone = focused
                    .try_get_value()
                    .flatten()
                    .is_some_and(|element| !element.is_connected());
                if nowhere
                    && gone
                    && session.tab.try_get_untracked() == Some(PanelTab::Versions)
                    && let Some(heading) = heading.get_untracked()
                {
                    let _ = heading.focus();
                }
            });
        }
        now
    });
    // Somebody pressed a button elsewhere, and the answer is here.
    Effect::new(move |_| {
        if session.led_here.get() {
            session.led_here.set(false);
            request_animation_frame(move || {
                if let Some(heading) = heading.try_get_untracked().flatten() {
                    let _ = heading.focus();
                }
            });
        }
    });
    // A pause can already have said the same.
    let unread = move || {
        let reason = session.unread.get()?;
        let said = matches!(state.get(), State::Paused { message, .. } if message == reason);
        (!said).then_some(reason)
    };
    view! {
        <section class="dock-tab versions" role="tabpanel" id=ids.panel(PanelTab::Versions)
            aria-labelledby=ids.tab(PanelTab::Versions) hidden=move || !shown()
            on:focusin=move |event| focused.set_value(event.target().and_then(|target| target.dyn_into().ok()))>
            <header class="dock-heading">
                <h2 node_ref=heading tabindex="-1">{icon("history")}
                    <span>{move || if session.whole.get() { session.open.project.get() } else { session.open.title.get() }}</span>
                </h2>
            </header>
            <div class="versions-body">
                // Always there, so that a screen reader hears what comes in.
                <p class="versions-said" role="status">
                    {move || session.working.get().or_else(|| session.said.get()).map(text)}
                </p>
                {move || match state.get() {
                    State::Unknown => ().into_any(),
                    State::NoGit(message) => view! {
                        <p>{ui(message)}</p>
                        <p class="versions-hint">{tr("You can still edit and save documents.")}</p>
                    }.into_any(),
                    State::Off => view! { <StartForm session typed/> }.into_any(),
                    State::Found { connection, named } => view! {
                        <FoundForm session typed connection named/>
                    }.into_any(),
                    State::On { named: false } if session.can_change() => view! {
                        <NameForm session typed/>
                    }.into_any(),
                    State::On { .. } => ().into_any(),
                    State::Paused { message, can_return } => view! {
                        <Paused session message can_return/>
                    }.into_any(),
                }}
                <Show when=move || session.error.get().is_some()>
                    <p class="versions-error" role="alert">{move || session.error.get().map(text)}</p>
                </Show>
                <Show when=move || history.get()>
                    <TimelineView session/>
                </Show>
                <Show when=move || unread().is_some()>
                    <div class="versions-error" role="alert">
                        <p>{move || unread().map(text)}</p>
                        <button type="button" class="button" on:mousedown=keep_focus
                            on:click=move |_| session.refresh()>{tr("Try again")}</button>
                    </div>
                </Show>
                <Show when=move || state.get() == State::Unknown && unread().is_none()>
                    <p class="versions-hint">{tr("Reading versions…")}</p>
                </Show>
            </div>
            <crate::compare::Changes session/>
            <Show when=move || matches!(state.get(), State::On { .. })>
                <footer class="versions-footer">
                    <span>{tr("On this computer only")}</span>
                    // Without a name, the form above comes first.
                    <Show when=move || matches!(state.get(), State::On { named: true })>
                        <SaveVersionButton session/>
                    </Show>
                </footer>
            </Show>
        </section>
    }
}

/// The field that the writer must fill in before anything is sent.
const NO_PROJECT_NAME: &str = "Enter a project name on one line.";
const NO_NAME: &str = "Enter your name.";

fn field(
    label: Signal<&'static str>,
    kind: &'static str,
    complete: &'static str,
    typed: RwSignal<Option<String>>,
    known: Signal<String>,
    problem: &'static str,
    session: Session,
) -> impl IntoView {
    view! {
        <label>
            <span>{label}</span>
            <input type=kind autocomplete=complete spellcheck="false"
                prop:value=move || typed.get().unwrap_or_else(|| known.get())
                aria-invalid=move || (!problem.is_empty()
                    && session.error.with(|error| error.as_deref() == Some(problem))).then_some("true")
                on:input=move |event| typed.set(Some(event_target_value(&event)))/>
        </label>
    }
}

/// The name and the address, and what `typed` has for them.
fn writer_fields(session: Session, typed: Typed) -> impl IntoView {
    let known = move |field: fn(&Writer) -> &String| {
        Signal::derive(move || {
            session.status.with(|status| {
                let writer = status.as_ref().and_then(|status| status.writer.as_ref());
                writer.map(field).cloned().unwrap_or_default()
            })
        })
    };
    view! {
        {field(tr("Your name"), "text", "name", typed.name, known(|w| &w.name), NO_NAME, session)}
        {field(tr("Your email (optional)"), "email", "email", typed.email, known(|w| &w.email), "", session)}
        <p class="versions-hint">{tr("Your name and email are kept with each version you save.")}</p>
    }
}

/// Who the forms name, or a word about what is missing.
fn writer(session: Session, typed: Typed) -> Result<Writer, &'static str> {
    let known = session
        .status
        .with_untracked(|status| status.as_ref().and_then(|status| status.writer.clone()));
    let (name, email) = known.map_or_else(Default::default, |known| (known.name, known.email));
    let writer = Writer {
        name: typed.name.get_untracked().unwrap_or(name).trim().into(),
        email: typed.email.get_untracked().unwrap_or(email).trim().into(),
    };
    writer.is_valid().then_some(writer).ok_or(NO_NAME)
}

/// Says what is missing and goes to the field.
fn refuse(session: Session, form: NodeRef<html::Form>, problem: &'static str) {
    session.said.set(None);
    session.error.set(Some(problem.into()));
    request_animation_frame(move || {
        let field = form
            .get_untracked()
            .and_then(|form| form.query_selector("[aria-invalid=true]").ok().flatten());
        if let Some(field) = field.and_then(|field| field.dyn_into::<HtmlElement>().ok()) {
            let _ = field.focus();
        }
    });
}

/// The main button of a form. It keeps the focus while it is unavailable.
#[component]
fn Submit(session: Session, label: Signal<&'static str>) -> impl IntoView {
    view! {
        <button type="submit" class="button primary"
            aria-disabled=move || session.working.get().is_some().then_some("true")>{label}</button>
    }
}

#[component]
fn StartForm(session: Session, typed: Typed) -> impl IntoView {
    if !session.can_change() {
        return view! {
            <p>{tr("Versions aren't turned on for this project.")}</p>
            <p class="versions-hint">{tr("The project is open for reading only, so they can't be turned on here.")}</p>
        }
        .into_any();
    }
    let form = NodeRef::<html::Form>::new();
    let known = Signal::derive(move || {
        session.status.with(|status| match status {
            Some(status) => match &status.availability {
                Availability::Off { project_name } => project_name.clone(),
                _ => String::new(),
            },
            None => String::new(),
        })
    });
    let submit = move || {
        let project = typed.project.get_untracked();
        let project = project.unwrap_or_else(|| known.get_untracked());
        if project.trim().is_empty() {
            return refuse(session, form, NO_PROJECT_NAME);
        }
        match writer(session, typed) {
            Ok(writer) => session.start(project.trim().into(), writer),
            Err(problem) => refuse(session, form, problem),
        }
    };
    view! {
        <form class="versions-form" novalidate node_ref=form
            on:submit=move |event| { event.prevent_default(); submit(); }>
            <p>{tr("Keep a history of this project so you can compare and restore earlier versions.")}</p>
            {field(tr("Project name"), "text", "off", typed.project, known, NO_PROJECT_NAME, session)}
            {writer_fields(session, typed)}
            <Submit session label=tr("Start keeping versions")/>
        </form>
    }
    .into_any()
}

#[component]
fn FoundForm(
    session: Session,
    typed: Typed,
    connection: Option<String>,
    named: bool,
) -> impl IntoView {
    let form = NodeRef::<html::Form>::new();
    let found = connection.map_or_else(
        || "This project already has a history.".to_owned(),
        |service| format!("This project already has a history, and it is connected to {service}."),
    );
    let submit = move || match writer(session, typed) {
        Ok(writer) => session.adopt(writer),
        Err(problem) => refuse(session, form, problem),
    };
    view! {
        <form class="versions-form" novalidate node_ref=form
            on:submit=move |event| { event.prevent_default(); submit(); }>
            <p>{ui(found)}</p>
            {if session.can_change() {
                view! {
                    <p class="versions-hint">{tr("You can look at it below. Nothing is added to it until you choose to use it.")}</p>
                    {(!named).then(|| writer_fields(session, typed))}
                    <Submit session label=tr("Use it on this computer only")/>
                }.into_any()
            } else {
                ().into_any()
            }}
        </form>
    }
}

/// Versions are on, but this computer doesn't know who saves them.
#[component]
fn NameForm(session: Session, typed: Typed) -> impl IntoView {
    let form = NodeRef::<html::Form>::new();
    let submit = move || match writer(session, typed) {
        Ok(writer) => session.adopt(writer),
        Err(problem) => refuse(session, form, problem),
    };
    view! {
        <form class="versions-form" novalidate node_ref=form
            on:submit=move |event| { event.prevent_default(); submit(); }>
            <p>{tr("Enter your name before you save a version.")}</p>
            {writer_fields(session, typed)}
            <Submit session label=tr("Save name")/>
        </form>
    }
}

#[component]
fn Paused(session: Session, message: String, can_return: bool) -> impl IntoView {
    let offers = can_return && session.can_change();
    view! {
        <div class="versions-form">
            <p>{ui(message)}</p>
            {if offers {
                view! {
                    <p class="versions-hint">{tr("Going back changes the files in the project folder. Nothing that the other program has saved is lost.")}</p>
                    <button type="button" class="button primary" on:mousedown=keep_focus
                        aria-disabled=move || session.working.get().is_some().then_some("true")
                        on:click=move |_| session.go_back()
                    >{tr("Go back to the project's own versions")}</button>
                }.into_any()
            } else {
                view! {
                    <p class="versions-hint">{tr("You can still edit and save documents. If you didn't expect this, ask the person who set up the project or used the other program.")}</p>
                }.into_any()
            }}
        </div>
    }
}

/// What the timeline says about a version. Only the service's own notes are
/// translated, never what a writer wrote.
pub(super) fn note(version: &Version, swedish: bool) -> String {
    match version.kind {
        VersionKind::Saved if version.note.is_empty() => text_in("No description", swedish),
        VersionKind::Saved => version.note.clone(),
        VersionKind::First | VersionKind::BeforeRestoring => text_in(&version.note, swedish),
        VersionKind::Restored => {
            // The note that was restored can be one of the service's own too.
            let inner = version.note.strip_prefix("Restored “");
            match inner.and_then(|note| note.strip_suffix('”')) {
                Some(own @ ("First version" | "Before restoring")) => {
                    text_in(&format!("Restored “{}”", text_in(own, swedish)), swedish)
                }
                _ => text_in(&version.note, swedish),
            }
        }
    }
}

/// `None` when the version changed no other document.
fn others(version: &Version, swedish: bool) -> Option<String> {
    match version.other_documents {
        0 => None,
        1 => Some(text_in("Also changed 1 other document", swedish)),
        count => Some(text_in(
            &format!("Also changed {count} other documents"),
            swedish,
        )),
    }
}

fn files(version: &Version, swedish: bool) -> String {
    match version.files {
        1 => text_in("1 file changed", swedish),
        count => text_in(&format!("{count} files changed"), swedish),
    }
}

#[component]
fn TimelineView(session: Session) -> impl IntoView {
    let list = NodeRef::<html::Ol>::new();
    let earlier = NodeRef::<html::Button>::new();
    let versions = move || {
        session.timeline.with(|timeline| {
            timeline
                .as_ref()
                .map(|timeline| timeline.page.versions.clone())
                .unwrap_or_default()
        })
    };
    let count = move || {
        session
            .timeline
            .with(|timeline| timeline.as_ref().map(|t| t.page.versions.len()))
    };
    // When the keyboard asked for earlier versions, it goes on at the first of
    // them: the button moves away or is gone.
    let next = StoredValue::new(None::<usize>);
    Effect::new(move |_| {
        let count = count().unwrap_or_default();
        if let Some(from) = next.get_value().filter(|from| count > *from) {
            next.set_value(None);
            request_animation_frame(move || {
                let buttons = list
                    .get_untracked()
                    .and_then(|list| list.query_selector_all("li > button").ok());
                // **Now** is the first one.
                let button = buttons.and_then(|buttons| buttons.item(from as u32 + 1));
                if let Some(button) = button.and_then(|node| node.dyn_into::<HtmlElement>().ok()) {
                    let _ = button.focus();
                }
            });
        }
    });
    // The panel can come back on the page long after it was read.
    session.look_at_the_day();
    let outside = move || !session.whole.get() && session.open.document.with(Option::is_none);
    let now = move || {
        let status = session.status.get()?;
        if session.reopen.get() {
            // The page doesn't show the files that were compared.
            return None;
        }
        if matches!(status.availability, Availability::Paused { .. }) {
            // What differs is measured against the other tool's versions.
            return None;
        }
        let files = session
            .timeline
            .with(|shown| shown.as_ref().and_then(|t| t.files.clone()));
        let changed = has_changed(&status.changes, files.as_deref()) || session.open.unsaved.get();
        Some(text(if changed {
            "Changes since the last version"
        } else {
            "No changes since the last version"
        }))
    };
    view! {
        <div class="versions-choice">
            <label class="versions-whole">
                <input type="checkbox" prop:checked=move || session.whole.get()
                    on:change=move |event| session.show_whole(event_target_checked(&event))/>
                <span>{tr("Show the whole project")}</span>
            </label>
            // Beside the choice, so that nothing moves.
            <span class="versions-hint" role="status">
                {move || session.waiting.get().then(|| text("Reading versions…"))}
            </span>
        </div>
        <Show when=outside>
            <p class="versions-hint">{tr("This file isn't part of the project, so it has no versions of its own.")}</p>
        </Show>
        <Show when=move || count().is_none() && !outside() && session.unread.get().is_none()>
            <p class="versions-hint">{tr("Reading versions…")}</p>
        </Show>
        <Show when=move || count().is_some()>
            <ol class="timeline" node_ref=list aria-label=tr("Timeline")
                aria-busy=move || session.waiting.get().then_some("true")>
                <li>
                    <button type="button" aria-current=move || session.selected.with(Option::is_none).then_some("true")
                        on:mousedown=keep_focus on:click=move |_| session.select(None)>
                        <span class="version-time">{tr("Now")}</span>" "
                        <span class="version-note">{now}</span>
                    </button>
                </li>
                <For each=versions key=|version| (version.id.clone(), version.other_documents) let:version>
                    <VersionRow session version/>
                </For>
            </ol>
            <Show when=move || count() == Some(0)>
                <p class="versions-hint">{move || text(if session.whole.get() {
                    "There are no versions yet."
                } else {
                    "This document isn't in a version yet."
                })}</p>
            </Show>
            <Show when=move || session.timeline.with(|shown| shown.as_ref().is_some_and(|t| t.page.more))>
                <button type="button" class="button versions-earlier" node_ref=earlier on:mousedown=keep_focus
                    aria-disabled=move || session.waiting.get().then_some("true")
                    on:click=move |_| {
                        if session.waiting.get_untracked() {
                            return;
                        }
                        let focused = document().active_element();
                        let pressed = earlier.get_untracked().is_some_and(|button| {
                            focused.as_ref() == Some(button.unchecked_ref())
                        });
                        next.set_value(if pressed { count() } else { None });
                        session.show_earlier();
                    }>{move || text(if session.waiting.get() { "Reading versions…" } else { "Show earlier versions" })}</button>
            </Show>
        </Show>
    }
}

#[component]
fn VersionRow(session: Session, version: Version) -> impl IntoView {
    let version = StoredValue::new(version);
    let then = Moment::read(&version.with_value(|version| version.time.clone()));
    let chosen = Memo::new(move |_| {
        session.selected.with(|chosen| {
            chosen
                .as_ref()
                .is_some_and(|chosen| version.with_value(|own| own.id == chosen.id))
        })
    });
    let can_compare = Memo::new(move |_| {
        session.can_compare() && version.with_value(|version| !session.shows_beside_now(version))
    });
    let said = move |words: fn(&Version, bool) -> String| {
        move || {
            let swedish = swedish();
            version.with_value(|version| words(version, swedish))
        }
    };
    view! {
        <li>
            <button type="button" aria-current=move || chosen.get().then_some("true")
                on:mousedown=keep_focus on:click=move |_| session.select(Some(version.get_value()))>
                {match then {
                    Some(then) => view! {
                        <time class="version-time" datetime=version.with_value(|version| version.time.clone())
                            title=move || when::full(then, swedish())
                        >{move || when::short(then, session.today.get(), swedish())}</time>
                    }.into_any(),
                    None => view! { <span class="version-time">{tr("No date")}</span> }.into_any(),
                }}" "
                <span class="version-note">{said(note)}</span>" "
                {move || version.with_value(|version| others(version, swedish())).map(|others| view! {
                    <span class="version-others">{others}</span>
                })}
            </button>
            <Show when=move || chosen.get()>
                <div class="version-details">
                    {then.map(|then| view! { <p>{move || when::full(then, swedish())}</p> })}
                    <p>{said(|version, swedish| text_in(&format!("Saved by {}", version.author), swedish))}
                        " · "{said(files)}</p>
                    <Show when=move || can_compare.get()>
                        <button type="button" class="button" on:mousedown=keep_focus
                            on:click=move |_| session.compare_with_now(version.get_value())
                        >{tr("Compare with now")}</button>
                    </Show>
                    " "
                    <RestoreButton session version=Signal::derive(move || Some(version.get_value()))/>
                </div>
            </Show>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(kind: VersionKind, note: &str) -> Version {
        Version {
            id: "1".into(),
            note: note.into(),
            kind,
            author: "Kim Berg".into(),
            time: String::new(),
            files: 1,
            other_documents: 0,
        }
    }

    #[test]
    fn only_the_editors_own_notes_are_translated() {
        for (kind, english, swedish) in [
            (VersionKind::First, "First version", "Första versionen"),
            (
                VersionKind::BeforeRestoring,
                "Before restoring",
                "Före återställning",
            ),
            (
                VersionKind::Restored,
                "Restored “New art”",
                "Återställde ”New art”",
            ),
            (
                VersionKind::Restored,
                "Restored “First version”",
                "Återställde ”Första versionen”",
            ),
            // A writer can use the same words.
            (VersionKind::Saved, "First version", "First version"),
            (
                VersionKind::Saved,
                "Restored “New art”",
                "Restored “New art”",
            ),
        ] {
            let version = version(kind, english);
            assert_eq!(note(&version, false), english);
            assert_eq!(note(&version, true), swedish);
        }
        // Another program can leave a version without a note.
        let silent = version(VersionKind::Saved, "");
        assert_eq!(note(&silent, false), "No description");
        assert_eq!(note(&silent, true), "Ingen beskrivning");
    }

    #[test]
    fn counts_read_well() {
        let mut version = version(VersionKind::Saved, "Note");
        assert_eq!(others(&version, false), None);
        assert_eq!(files(&version, true), "1 ändrad fil");
        version.other_documents = 1;
        version.files = 4;
        assert_eq!(
            others(&version, false).unwrap(),
            "Also changed 1 other document"
        );
        assert_eq!(
            others(&version, true).unwrap(),
            "Ändrade även 1 annat dokument"
        );
        assert_eq!(files(&version, false), "4 files changed");
        version.other_documents = 3;
        assert_eq!(
            others(&version, false).unwrap(),
            "Also changed 3 other documents"
        );
        assert_eq!(
            others(&version, true).unwrap(),
            "Ändrade även 3 andra dokument"
        );
    }

    /// `tr` and the texts from the service have checks of their own.
    #[test]
    fn every_other_text_has_a_swedish_one() {
        for key in [
            NO_PROJECT_NAME,
            NO_NAME,
            "Saved by Kim",
            "Changes since the last version",
            "No changes since the last version",
            "There are no versions yet.",
            "This document isn't in a version yet.",
            "This project already has a history.",
            "This project already has a history, and it is connected to GitHub (a / b).",
            "Saving the first version…",
            "Saving your name…",
            "Turning on versions…",
            "Going back…",
            "Versions are turned on, and the first version is saved.",
            "Versions are turned on.",
            "Your name is saved.",
            "The project is back at its own versions.",
            "Show earlier versions",
            "Reading versions…",
        ] {
            assert_ne!(text_in(key, true), key);
        }
    }
}
