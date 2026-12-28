//! What the dialogs about versions have in common: a window that stays until
//! its work is over, and a list of files with a box for each.

use super::{
    save::{Place, fill},
    session::Session,
};
use crate::i18n::{swedish, text, tr};
use leptos::{html, prelude::*};
use std::collections::BTreeSet;
use web_sys::{Event, KeyboardEvent};

/// The window of one dialog. Whether it is open is up to whoever shows it.
#[derive(Clone, Copy)]
pub(super) struct Window {
    session: Session,
    dialog: NodeRef<html::Dialog>,
    /// Where the writer was at work, to go back to.
    place: StoredValue<Option<Place>, LocalStorage>,
    /// Why the last press didn't do what it says.
    pub errors: RwSignal<Vec<String>>,
}

impl Window {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            dialog: NodeRef::new(),
            place: StoredValue::new_local(None),
            errors: RwSignal::new(Vec::new()),
        }
    }

    pub fn close(self) {
        // What is being done can't be taken back.
        if self.session.working.get_untracked().is_none()
            && let Some(dialog) = self.dialog.get_untracked()
        {
            dialog.close();
        }
    }

    /// The keyboard goes somewhere else then, and not back to the page.
    pub fn close_for_good(self) {
        self.place.set_value(None);
        self.close();
    }
}

/// `state` says what is going on, or why the button can't be pressed. `opened`
/// runs once the window is on the screen, and `closed` once it is gone.
#[component]
pub(super) fn VersionDialog(
    window: Window,
    #[prop(into)] title: Signal<String>,
    /// What the button is called that does the work.
    button: &'static str,
    #[prop(into)] state: Signal<Option<&'static str>>,
    submit: impl Fn() + 'static,
    #[prop(into)] opened: Callback<()>,
    #[prop(into)] closed: Callback<()>,
    children: Children,
) -> impl IntoView {
    let Window {
        session,
        dialog,
        place,
        errors,
    } = window;
    let working = move || session.working.get().is_some();
    dialog.on_load(move |dialog| {
        place.set_value(Place::of(session));
        let _ = dialog.show_modal();
        opened.run(());
    });
    let on_close = move |_: Event| {
        // A browser can close it on a second Escape, whatever the page says.
        if session.working.get_untracked().is_some()
            && let Some(dialog) = dialog.get_untracked()
        {
            let _ = dialog.show_modal();
            return;
        }
        let place = place.try_update_value(Option::take).flatten();
        closed.run(());
        if let Some(place) = place {
            place.restore();
        }
    };
    view! {
        <dialog class="folder-dialog version-dialog" node_ref=dialog aria-labelledby="version-dialog-title"
            on:cancel=move |event: Event| { event.prevent_default(); window.close(); }
            on:close=on_close
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    event.stop_propagation();
                    window.close();
                }
            }>
            <form novalidate aria-busy=move || working().then_some("true")
                on:submit=move |event| {
                    event.prevent_default();
                    if session.working.get_untracked().is_none() {
                        submit();
                    }
                }>
                <h2 id="version-dialog-title">{title}</h2>
                {children()}
                <Show when=move || errors.with(|errors| !errors.is_empty())>
                    <div class="versions-error" role="alert">
                        {move || errors.get().into_iter().map(|error| view! { <p>{text(error)}</p> }).collect_view()}
                    </div>
                </Show>
                <footer>
                    // Always there, so that a screen reader hears what comes in.
                    <p id="version-dialog-state" role="status">{move || state.get().map(text)}</p>
                    <button type="button" aria-disabled=move || working().then_some("true")
                        on:click=move |_| window.close()>{tr("Cancel")}</button>
                    <button type="submit" aria-describedby="version-dialog-state"
                        aria-disabled=move || (working() || state.get().is_some()).then_some("true")
                    >{tr(button)}</button>
                </footer>
            </form>
        </dialog>
    }
}

/// A file in the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub path: String,
    /// What the writer knows it by.
    pub name: String,
    /// What happens to it, in a word or two.
    pub what: Option<&'static str>,
    /// Who else has it.
    pub uses: Option<String>,
}

/// The files below their `heading`, each with a box, and one box for all of
/// them. `left_out` has the paths of those without a tick.
#[component]
pub(super) fn FileList(
    heading: &'static str,
    #[prop(into)] rows: Signal<Vec<Row>>,
    left_out: RwSignal<BTreeSet<String>>,
    #[prop(into)] fixed: Signal<bool>,
) -> impl IntoView {
    let all = Memo::new(move |_| rows.with(Vec::len));
    let ticked = Memo::new(move |_| {
        left_out.with(|left_out| {
            rows.with(|rows| {
                let ticked = rows.iter().filter(|row| !left_out.contains(&row.path));
                ticked.count()
            })
        })
    });
    let choose_all = move |event: Event| {
        left_out.set(if event_target_checked(&event) {
            BTreeSet::new()
        } else {
            rows.with_untracked(|rows| rows.iter().map(|row| row.path.clone()).collect())
        });
    };
    // Each file, and whether another one has the same name.
    let named = move || {
        let rows = rows.get();
        let (mut seen, mut twice) = (BTreeSet::new(), BTreeSet::new());
        for row in &rows {
            if !seen.insert(&row.name) {
                twice.insert(row.name.clone());
            }
        }
        let named = rows.into_iter().map(|row| (twice.contains(&row.name), row));
        named.collect::<Vec<_>>()
    };
    view! {
        <div class="version-dialog-files" role="group" aria-labelledby="version-dialog-files" inert=fixed
            on:keydown=|event: KeyboardEvent| {
                // Return on a box would press the button.
                if event.key() == "Enter" {
                    event.prevent_default();
                }
            }>
            <p id="version-dialog-files" class="version-dialog-heading">{tr(heading)}</p>
            <Show when=move || { all.get() > 1 }>
                <div class="version-dialog-all">
                    <label>
                        <input type="checkbox" prop:checked=move || ticked.get() == all.get()
                            prop:indeterminate=move || ticked.get() != 0 && ticked.get() != all.get()
                            on:change=choose_all/>
                        <span>{tr("All files")}</span>
                    </label>
                    <span>{move || fill("{} of {} files chosen",
                        &[&ticked.get().to_string(), &all.get().to_string()], swedish())}</span>
                </div>
            </Show>
            <ul>
                <For each=named key=|(same, row)| (*same, row.path.clone(), row.name.clone(), row.what, row.uses.clone())
                    let((same, row))>
                    <FileRow row same left_out/>
                </For>
            </ul>
        </div>
    }
}

#[component]
fn FileRow(row: Row, same: bool, left_out: RwSignal<BTreeSet<String>>) -> impl IntoView {
    let Row {
        path,
        name,
        what,
        uses,
    } = row;
    let shown = path.clone();
    let title = path.clone();
    let path = StoredValue::new(path);
    let ticked = move || left_out.with(|left_out| path.with_value(|path| !left_out.contains(path)));
    view! {
        <li>
            <label title=title>
                <input type="checkbox" prop:checked=ticked on:change=move |event| {
                    let ticked = event_target_checked(&event);
                    left_out.update(|left_out| {
                        if ticked {
                            path.with_value(|path| left_out.remove(path));
                        } else {
                            left_out.insert(path.get_value());
                        }
                    });
                }/>
                <span class="version-dialog-name">{name}{same.then(|| view! { <small>{shown}</small> })}</span>
                {what.map(|what| view! { " "<span class="version-dialog-what">{tr(what)}</span> })}
                {uses.map(|uses| view! { " "<span class="version-dialog-uses">{uses}</span> })}
            </label>
        </li>
    }
}
