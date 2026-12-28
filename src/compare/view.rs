//! The screen that shows two versions of the document beside each other, and
//! the list of their changes for the panel.

use super::{
    listener::Listener,
    marks::{Drawn, Marks, adopt_style},
    note_sources, page,
    together::Together,
    unseen::{self, Unseen},
};
use crate::{
    app::PdfPreview,
    editor_icon::icon,
    equation_edit::CanvasMath,
    i18n::{swedish, text, text_in, tr},
    link_controls,
    page_view::{self, PROJECT_SANDBOX, preview_content, preview_document},
    pdf_preview::Template,
    preferences::Preferences,
    preview_variant::{self, Overrides},
    project::valid_path,
    project_chooser::ProjectMedia,
    project_location::{encoded, folder_of},
    versions::{
        Place, RestoreButton, Session,
        assemble::{Assembled, Now, Outcome, Side, assemble_side},
        can_have_versions, fill,
    },
};
use js_sys::{Date, Promise};
use leptos::{ev, html, prelude::*, task::spawn_local};
use std::{collections::BTreeMap, time::Duration};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent};

/// A row in the list of changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    /// What happened, such as **Added**.
    pub label: String,
    /// The text that it happened to.
    pub detail: String,
}

type ContentIds = BTreeMap<String, Option<String>>;

/// How the editor shows the document. Both pages of a comparison look the same.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub profile: StoredValue<Option<PdfPreview>>,
    pub templates: StoredValue<Vec<Template>>,
    pub math: StoredValue<CanvasMath, LocalStorage>,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Preparing,
    /// Both pages have their marks.
    Marked,
    /// At least one version doesn't have the document.
    Apart([bool; 2]),
    Failed,
}

/// What stays while the pages are drawn again.
#[derive(Clone, Copy)]
struct Screen {
    session: Session,
    look: Look,
    /// What the keyboard shortcut for saving does. It takes any key.
    save: Callback<KeyboardEvent>,
    stage: RwSignal<Stage>,
    failure: RwSignal<String>,
    /// The included files that each page couldn't show.
    missing: RwSignal<[Option<String>; 2]>,
    /// What the marks can't show. `None` until it is known.
    unseen: RwSignal<Option<Unseen>>,
    only_changed: RwSignal<bool>,
    /// Counts the times that the files turned out to be others.
    turn: RwSignal<u32>,
    /// The files that **Now** was drawn from, apart from the document itself.
    files: StoredValue<ContentIds>,
    /// The last pages that were ready, and the change that the reader was at.
    kept: StoredValue<Option<([Option<String>; 2], Option<usize>)>>,
}

/// Everything that the two pages are drawn from. When it changes, so do they.
#[derive(Clone, PartialEq)]
struct Drawing {
    sides: [Side; 2],
    /// The text in the editor, when **Now** is one of the sides.
    source: Option<String>,
    overrides: Overrides,
    swedish: bool,
    turn: u32,
}

/// Takes the place of the page while the writer compares two versions.
/// `covered` tells that something else has the screen.
#[component]
pub(crate) fn Compare(
    session: Session,
    look: Look,
    save: Callback<KeyboardEvent>,
    #[prop(into)] covered: Signal<bool>,
    panel_closed: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <Show when=move || session.compared.with(Option::is_some)>
            <Comparison session look save covered panel_closed/>
        </Show>
    }
}

#[component]
fn Comparison(
    session: Session,
    look: Look,
    save: Callback<KeyboardEvent>,
    covered: Signal<bool>,
    panel_closed: RwSignal<bool>,
) -> impl IntoView {
    let screen = Screen {
        session,
        look,
        save,
        stage: RwSignal::new(Stage::Preparing),
        failure: RwSignal::new(String::new()),
        missing: RwSignal::new([None, None]),
        unseen: RwSignal::new(None),
        only_changed: RwSignal::new(false),
        turn: RwSignal::new(0),
        files: StoredValue::new(BTreeMap::new()),
        kept: StoredValue::new(None),
    };
    come_back_to_the_page(session);
    let heading = NodeRef::<html::H2>::new();
    heading.on_load(|heading| {
        request_animation_frame(move || {
            let _ = heading.focus();
        });
    });
    let escape = window_event_listener(ev::keydown, move |event| {
        let elsewhere = covered.get_untracked()
            || session.is_behind()
            || document()
                .query_selector("dialog[open]")
                .is_ok_and(|dialog| dialog.is_some());
        if !elsewhere {
            close_on_escape(session, &event);
        }
    });
    on_cleanup(move || escape.remove());
    Effect::new(move |_| {
        if !session.can_compare() {
            session.stop_comparing();
        }
    });
    Effect::new(move |before: Option<u32>| {
        let answers = session.answers.get();
        if before.is_some_and(|before| before != answers) {
            screen.look_at_the_files();
        }
        answers
    });

    let sides = Memo::new(move |_| session.compared.get());
    // Numbered, so that every drawing gets new frames.
    let drawing = Memo::new(move |before: Option<&Option<(u32, Drawing)>>| {
        let sides = sides.get()?;
        let shows_now = sides.contains(&Side::Now);
        let drawing = Drawing {
            source: shows_now.then(|| session.open.source.get()),
            overrides: session.open.overrides.get(),
            swedish: swedish(),
            turn: screen.turn.get(),
            sides,
        };
        Some(match before.and_then(Option::as_ref) {
            Some((number, before)) if *before == drawing => (*number, drawing),
            Some((number, _)) => (number + 1, drawing),
            None => (0, drawing),
        })
    });
    let count = move || session.changes.with(Vec::len);
    let step = move |by: isize| {
        let next = session.current.get_untracked().unwrap_or_default();
        let next = next.checked_add_signed(by);
        if let Some(next) = next.filter(|next| *next < untrack(count)) {
            session.current.set(Some(next));
        }
    };
    let steps = [("Previous", -1), ("Next", 1)].map(|(label, by)| {
        let at_the_end = move || {
            let next = session.current.get()?.checked_add_signed(by);
            next.is_none_or(|next| next >= count()).then_some("true")
        };
        view! {
            <button type="button" class="button" aria-disabled=at_the_end
                on:click=move |_| step(by)>{tr(label)}</button>
        }
    });
    let heads = [0, 1].map(|at| view! { <Head screen sides at/> });
    view! {
        <section class="comparison" class:pdf-hidden=covered aria-label=tr("Compare versions")>
            <header class="comparison-bar">
                <h2 node_ref=heading tabindex="-1">{tr("Compare versions")}</h2>
                <button type="button" class="button only-changed"
                    aria-pressed=move || screen.only_changed.get().to_string()
                    on:click=move |_| screen.only_changed.update(|only| *only = !*only)
                >{tr("Only changed sections")}</button>
                <RestoreButton session version=Signal::derive(move || session.compared_version())/>
                <button type="button" class="button" on:click=move |_| session.stop_comparing()>{tr("Close")}</button>
                <button type="button" class="button icon" class:active=move || !panel_closed.get()
                    title=tr("Toggle side panel") aria-label=tr("Toggle side panel")
                    aria-expanded=move || (!panel_closed.get()).to_string()
                    on:click=move |_| panel_closed.update(|closed| *closed = !*closed)
                >{icon("panels")}</button>
            </header>
            <div class="comparison-pages">
                {heads}
                <For each=move || drawing.get() key=|(number, _)| *number let((_, drawing))>
                    <Pages screen drawing/>
                </For>
                <Show when=move || screen.stage.get() == Stage::Preparing>
                    <p class="comparison-wait" role="status">{tr("Preparing the comparison…")}</p>
                </Show>
                <Show when=move || screen.stage.get() == Stage::Failed>
                    <div class="comparison-wait versions-error" role="alert">
                        <p>{move || text(screen.failure.get())}</p>
                        <button type="button" class="button"
                            on:click=move |_| screen.turn.update(|turn| *turn += 1)>{tr("Try again")}</button>
                    </div>
                </Show>
            </div>
            <footer class="comparison-footer">
                <Show when=move || count() != 0>{steps.clone()}</Show>
                // Always there, so that a screen reader hears what comes in.
                <div class="comparison-place" role="status">{move || {
                    if screen.stage.get() != Stage::Marked {
                        return ().into_any();
                    }
                    let Some(at) = session.current.get() else {
                        let line = screen.unseen.get().and_then(Unseen::verdict).map(tr);
                        return view! { <strong>{line}</strong> }.into_any();
                    };
                    let change = session.changes.with(|changes| changes.get(at).cloned());
                    view! {
                        <strong>{text(format!("Change {} of {}", at + 1, count()))}</strong>
                        {change.map(|change| view! { <span>{change.label}" · "{change.detail}</span> })}
                    }.into_any()
                }}</div>
                // Apart, so that a step to another change doesn't say it again.
                <div class="comparison-unseen" role="status">{move || {
                    let line = screen.unseen.get().and_then(|unseen| unseen.line(swedish()));
                    line.map(|line| view! {
                        <span title=tr("For example comments, or settings that only the PDF uses.")>{line}</span>
                    })
                }}</div>
            </footer>
        </section>
    }
}

/// The name of a page. Pressed, it is the one that the timeline replaces.
#[component]
fn Head(screen: Screen, sides: Memo<Option<[Side; 2]>>, at: usize) -> impl IntoView {
    let session = screen.session;
    let side = move || sides.get().map(|sides| sides[at].clone());
    let marked = Memo::new(move |_| side().is_some_and(|side| session.is_marked(&side)));
    let now = move || side() == Some(Side::Now);
    let choose = move |_| match sides.get_untracked().map(|sides| sides[at].clone()) {
        Some(Side::Version(version)) => session.select(Some(version)),
        _ => session.select(None),
    };
    view! {
        <div class="comparison-side" class:older=at == 0 class:newer=at == 1>
            <button type="button" aria-pressed=move || marked.get().to_string() on:click=choose>
                <span class="version-note">{move || side().map(|side| side.name(swedish()))}</span>" "
                <span class="version-time">{move || side().map(|side| side.time(session.today.get(), swedish()))}</span>
                // It takes the same room on both sides.
                <span class="comparison-hint">{tr("Choose another version in the timeline")}</span>
            </button>
            <Show when=move || now() && session.reopen.get()>
                <p>{tr("The project's files may have changed. Open the project again to see what they have now.")}</p>
            </Show>
            <Show when=move || now() && !session.reopen.get() && session.open.unsaved.get()>
                <p>{tr("With text that isn't saved yet")}</p>
            </Show>
            {move || screen.missing.with(|missing| missing[at].clone()).map(|files| {
                view! { <p>{match files.is_empty() {
                    true => text("Some included files can't be shown."),
                    false => fill("Some included files can't be shown: {}", &[&files], swedish()),
                }}</p> }
            })}
        </div>
    }
}

/// The changes of the comparison, in reading order. Choosing one goes to it.
#[component]
pub(crate) fn Changes(session: Session) -> impl IntoView {
    let list = NodeRef::<html::Ol>::new();
    Effect::new(move |_| {
        if session.current.get().is_none() {
            return;
        }
        request_animation_frame(move || {
            let list = list.try_get_untracked().flatten();
            let row = list.and_then(|list| list.query_selector("[aria-current]").ok().flatten());
            if let Some(row) = row {
                let how = web_sys::ScrollIntoViewOptions::new();
                how.set_block(web_sys::ScrollLogicalPosition::Nearest);
                row.scroll_into_view_with_scroll_into_view_options(&how);
            }
        });
    });
    let rows = move || session.changes.get().into_iter().enumerate();
    view! {
        <Show when=move || session.changes.with(|changes| !changes.is_empty())>
            <section class="versions-changes" aria-label=tr("Changes")>
                <h3>{tr("Changes")}</h3>
                <ol node_ref=list>
                    {move || rows().map(|(at, change)| view! {
                        <li>
                            <button type="button"
                                aria-current=move || (session.current.get() == Some(at)).then_some("true")
                                on:click=move |_| session.current.set(Some(at))>
                                <span class="change-label">{change.label}</span>" "
                                <span class="change-detail">{change.detail}</span>
                            </button>
                        </li>
                    }).collect_view()}
                </ol>
            </section>
        </Show>
    }
}

/// Leads the writer back to the same place when the comparison closes. The
/// page has more room meanwhile, and at its end it moves for that. Not every
/// browser moves it back.
fn come_back_to_the_page(session: Session) {
    let place = StoredValue::new_local(Place::of(session));
    let window = preview_document(session.open.frame).and_then(|page| page.default_view());
    let scroll = window.and_then(|window| {
        let place = (window.scroll_x().ok()?, window.scroll_y().ok()?);
        Some((window, place))
    });
    let scroll = StoredValue::new_local(scroll);
    on_cleanup(move || {
        let place = place.try_get_value().flatten();
        let scroll = scroll.try_get_value().flatten();
        request_animation_frame(move || {
            if let Some((window, (x, y))) = scroll {
                window.scroll_to_with_x_and_y(x, y);
            }
            // The keyboard was in the comparison, which is gone. Anywhere else
            // the writer has taken it there.
            let body = document().body();
            let active = document().active_element();
            if active.is_some() && active.as_ref() != body.as_deref() {
                return;
            }
            if let Some(place) = place {
                place.restore();
            } else if let Some(frame) = session.open.frame.try_get_untracked().flatten()
                && let Ok(Some(editor)) = frame.closest(".asciidoc-editor")
                && let Ok(Some(row)) = editor.query_selector(".timeline [aria-current]")
            {
                let _ = row.unchecked_into::<HtmlElement>().focus();
            }
        });
    });
}

fn close_on_escape(session: Session, event: &KeyboardEvent) {
    if event.key() == "Escape" && !event.is_composing() && !event.default_prevented() {
        event.prevent_default();
        session.stop_comparing();
    }
}

impl Screen {
    /// Draws the pages again when files that **Now** shows have changed.
    fn look_at_the_files(self) {
        let shows_now = self.session.compared.with_untracked(|sides| {
            sides
                .as_ref()
                .is_some_and(|sides| sides.contains(&Side::Now))
        });
        let known = self.files.get_value();
        let Some(versions) = self.session.versions().filter(|_| shows_now) else {
            return;
        };
        if known.is_empty() {
            return;
        }
        spawn_local(async move {
            let files: Vec<_> = known.keys().cloned().collect();
            let found = versions.pictures(None, &files).await;
            let same = self
                .files
                .try_get_value()
                .is_none_or(|files| files != known);
            if !same && found.is_ok_and(|found| found != known) {
                self.turn.update(|turn| *turn += 1);
            }
        });
    }
}

/// Two frames with the pages in them. Each drawing has its own, so what an
/// older one is still waiting for can't come into the newer one.
#[derive(Clone, Copy)]
struct Pair {
    screen: Screen,
    drawing: StoredValue<Drawing>,
    /// Where the pictures of each side come from.
    roots: StoredValue<[Option<String>; 2]>,
    frames: [NodeRef<html::Iframe>; 2],
    loaded: StoredValue<[bool; 2]>,
    marks: StoredValue<Option<Marks>, LocalStorage>,
    listeners: StoredValue<Vec<Listener>, LocalStorage>,
    together: Together,
    /// When the writer last did something.
    acted: StoredValue<f64>,
}

#[component]
fn Pages(screen: Screen, drawing: Drawing) -> impl IntoView {
    let session = screen.session;
    let frames = [NodeRef::new(), NodeRef::new()];
    session.changes.set(Vec::new());
    session.current.set(None);
    screen.files.set_value(BTreeMap::new());
    screen.missing.set([None, None]);
    screen.unseen.set(None);
    screen.stage.set(Stage::Preparing);

    let today = session.today.get_untracked();
    let names = drawing.sides.clone().map(|side| {
        let (name, time) = (
            side.name(drawing.swedish),
            side.time(today, drawing.swedish),
        );
        match time.is_empty() {
            true => name,
            false => format!("{name}, {time}"),
        }
    });
    let media = use_context::<ProjectMedia>();
    let roots = drawing.sides.each_ref().map(|side| match side {
        Side::Now => media?.root.get_value(),
        Side::Version(version) => Some(session.versions()?.assets_root(&version.id)),
    });
    let pair = Pair {
        screen,
        roots: StoredValue::new(roots.clone()),
        frames,
        loaded: StoredValue::new([false, false]),
        marks: StoredValue::new_local(None),
        listeners: StoredValue::new_local(Vec::new()),
        together: Together::new(frames),
        acted: StoredValue::new(0.),
        drawing: StoredValue::new(drawing),
    };
    pair.notice(&window());
    on_cleanup(move || {
        session.changes.try_set(Vec::new());
        session.current.try_set(None);
    });
    Effect::new(move |_| {
        if let Some(change) = session.current.get() {
            pair.go_to(change);
        }
    });
    Effect::new(move |before: Option<bool>| {
        let only = screen.only_changed.get();
        if before.is_some() {
            pair.show_only_changed(only);
        }
        only
    });
    let preferences = use_context::<Preferences>();
    for frame in frames {
        page_view::follow_color_scheme(frame);
        Effect::new(move |_| {
            if let Some(preferences) = preferences {
                preferences.theme.track();
                request_animation_frame(move || page_view::carry_theme(frame));
            }
        });
    }
    let pages = [0, 1].into_iter().zip(names).zip(roots).map(|((at, name), root)| {
        let gone = move || matches!(screen.stage.get(), Stage::Apart(gone) if gone[at]);
        view! {
            <div class="comparison-page" class:older=at == 0 class:newer=at == 1
                class:waiting=move || matches!(screen.stage.get(), Stage::Preparing | Stage::Failed)>
                <iframe node_ref=pair.frames[at] title=name sandbox=PROJECT_SANDBOX class:pdf-hidden=gone
                    srcdoc=page_view::preview_shell(root.map(|root| pair.address(&root)).as_deref(), true)
                    on:load=move |_| pair.loaded(at)/>
                <Show when=gone>
                    <div class="comparison-gone" role="status">
                        <p>{tr("This document wasn't there yet.")}</p>
                        <p>{tr("It was made, moved or renamed after this version.")}</p>
                    </div>
                </Show>
            </div>
        }
    });
    pages.collect_view()
}

/// How long the writer has to be still, in milliseconds, before anything is
/// done that nobody waits for.
const STILL: f64 = 500.;

/// Lets the browser show what it has, and the writer choose something else.
async fn pause(time: Duration) {
    let waited = Promise::new(&mut |done, _| {
        set_timeout(
            move || {
                let _ = done.call0(&wasm_bindgen::JsValue::NULL);
            },
            time,
        );
    });
    let _ = JsFuture::from(waited).await;
}

impl Pair {
    /// False once other pages are drawn in their place.
    fn is_wanted(self) -> bool {
        self.loaded.try_get_value().is_some()
    }

    /// Waits until the writer does nothing. False when the pages are gone.
    async fn still(self) -> bool {
        pause(Duration::ZERO).await;
        while self.is_wanted() {
            let since = Date::now() - self.acted.get_value();
            if since >= STILL && !self.screen.session.is_behind() {
                return true;
            }
            pause(Duration::from_millis(100)).await;
        }
        false
    }

    fn notice(self, window: &web_sys::Window) {
        let acts = ["keydown", "pointerdown", "pointermove", "scroll", "wheel"];
        let listeners =
            acts.map(|act| Listener::new(window, act, move |_| self.acted.set_value(Date::now())));
        self.listeners.update_value(|kept| kept.extend(listeners));
    }

    fn side(self, at: usize) -> Side {
        self.drawing.with_value(|drawing| drawing.sides[at].clone())
    }

    /// The document's own address, which its pictures start from.
    fn address(self, root: &str) -> String {
        let document = self.screen.session.open.document.get_untracked();
        let mut address = window().location().origin().unwrap_or_default() + root;
        let folder = document.as_deref().map(folder_of).unwrap_or_default();
        if !folder.is_empty() {
            address.push_str(&encoded(folder));
            address.push('/');
        }
        address
    }

    fn loaded(self, at: usize) {
        let before = self.loaded.get_value();
        self.loaded.update_value(|loaded| loaded[at] = true);
        if !before[at] && before[1 - at] {
            let roots = self.roots.get_value().map(Option::unwrap_or_default);
            spawn_local(async move {
                if let Some(Err(reason)) = self.draw(roots).await {
                    self.screen.failure.set(reason);
                    self.screen.stage.set(Stage::Failed);
                }
            });
        }
    }

    /// `None` when nobody waits for the pages any more.
    async fn draw(self, roots: [String; 2]) -> Option<Result<(), String>> {
        let session = self.screen.session;
        let open = session.open;
        let drawing = self.drawing.try_get_value()?;
        let document = open.document.get_untracked()?;
        let versions = session.versions()?;
        let source = open.source.get_untracked();
        let overrides = preview_variant::for_document(&drawing.overrides, &source);
        let now = Now::new(
            &open.resources.get_value()?,
            document,
            source,
            open.composition.get_value().as_ref(),
        );
        let mut pages = Vec::new();
        for side in &drawing.sides {
            let wanted = || self.is_wanted();
            let page = match assemble_side(side, &*versions, &now, &overrides, wanted).await? {
                Outcome::Ready(page) => page,
                Outcome::NotThere => {
                    pages.push(None);
                    continue;
                }
                Outcome::Failed(reason) => return Some(Err(reason)),
            };
            // The text of the document itself is the editor's.
            // One that is missing can come back.
            let missing = page.composition.left_out();
            let files = page.documents.iter().skip(1).chain(&page.pictures);
            let files: Vec<_> = files
                .chain(missing.iter().filter(|file| valid_path(file)))
                .filter(|file| can_have_versions(file))
                .cloned()
                .collect();
            let ids = match files.is_empty() {
                true => Ok(BTreeMap::new()),
                false => versions.pictures(side.id(), &files).await,
            };
            if !self.is_wanted() {
                return None;
            }
            match ids {
                Ok(ids) => pages.push(Some((page, ids))),
                Err(reason) => return Some(Err(reason)),
            }
        }
        let mut drawn = Vec::new();
        for (at, page) in pages.iter_mut().enumerate() {
            pause(Duration::ZERO).await;
            if !self.is_wanted() {
                return None;
            }
            if let Some((page, ids)) = page {
                if drawing.sides[at] == Side::Now {
                    self.screen.files.set_value(ids.clone());
                }
                drawn.push((self.fill(at, &roots[at], page)?, &*ids, roots[at].as_str()));
            }
        }
        pause(Duration::ZERO).await;
        if !self.is_wanted() {
            return None;
        }
        if let [old, new] = &drawn[..] {
            let pages = [old, new].map(|(content, pictures, assets_root)| Drawn {
                content,
                pictures,
                assets_root,
            });
            self.show(Marks::put(pages, drawing.swedish));
        } else {
            let gone = [0, 1].map(|at: usize| pages[at].is_none());
            self.screen.stage.set(Stage::Apart(gone));
        }
        if let [Some((old, old_ids)), Some((new, new_ids))] = &pages[..] {
            let sides = [(&**old, old_ids), (&**new, new_ids)];
            let still = async || self.still().await;
            let unseen = unseen::count(sides, &overrides, Date::now, still).await?;
            self.screen.unseen.set(Some(unseen));
        }
        Some(Ok(()))
    }

    /// Puts a page in its frame, as the editor shows it to a reader.
    fn fill(self, at: usize, root: &str, page: &mut Assembled) -> Option<Element> {
        let (frame, look) = (self.frames[at], self.screen.look);
        let document = preview_document(frame)?;
        let content = preview_content(frame)?;
        page_view::adopt_style(&document);
        adopt_style(&document);
        page_view::carry_theme(frame);
        let swedish = self.drawing.with_value(|drawing| drawing.swedish);
        let (sequence_diagrams, graphviz_diagrams, equations) =
            look.profile.with_value(|profile| {
                let profile = profile.as_ref();
                let fixed = profile.map_or(&[][..], |profile| &profile.fixed_styles);
                look.templates.with_value(|templates| {
                    page_view::apply_styles(&document, &page.source, fixed, templates);
                });
                profile.map_or((false, false, false), |profile| {
                    (
                        profile.diagram_preview,
                        profile.graphviz_preview,
                        profile.mathematical_preview,
                    )
                })
            });
        self.listen(at, &document);
        page_view::fill(&content, &mut page.preview, Some(root), None);
        note_sources(&content, &page.preview.diagrams);
        let decoration = page_view::Decoration {
            rich: false,
            sequence_diagrams,
            graphviz_diagrams,
        };
        page_view::decorate(&content, &mut page.preview, decoration, |_| None);
        page_view::settle(&content);
        link_controls::localize(&document, swedish);
        if equations && page.preview.equations {
            let work = look
                .math
                .with_value(|math| math.decorate_read_only(&content));
            spawn_local(async move {
                work.await;
                if self.is_wanted() {
                    self.settle();
                }
            });
        }
        if page.incomplete {
            let files = page.composition.left_out().join(", ");
            self.screen
                .missing
                .update(|missing| missing[at] = Some(files));
        }
        Some(content)
    }

    fn show(self, mut marks: Marks) {
        let Screen { session, kept, .. } = self.screen;
        let swedish = self.drawing.with_value(|drawing| drawing.swedish);
        let changes: Vec<_> = (0..marks.count())
            .map(|change| {
                let (label, text, more) = marks.describe(change);
                Shown {
                    label: text_in(label, swedish),
                    detail: match more {
                        0 => text,
                        more => {
                            let text = text.trim_end_matches(['.', ':', ',', ';']);
                            fill("{}, and {} more", &[text, &more.to_string()], swedish)
                        }
                    },
                }
            })
            .collect();
        if self.screen.only_changed.get_untracked() {
            marks.show_only_changed(true);
        }
        // The same pages can have lost a change since.
        let sides = [0, 1].map(|at| self.side(at).id().map(str::to_owned));
        let before = kept.get_value().filter(|(of, _)| *of == sides);
        let current = before.and_then(|(_, change)| change).unwrap_or_default();
        let current = changes.len().checked_sub(1).map(|last| current.min(last));
        kept.set_value(Some((sides, current)));
        self.marks.set_value(Some(marks));
        session.changes.set(changes);
        session.current.set(current);
        self.screen.stage.set(Stage::Marked);
    }

    fn go_to(self, change: usize) {
        self.with_marks(|marks| {
            marks.set_current(Some(change));
            self.together.go_to(marks, Some(change));
        });
        self.screen.kept.update_value(|kept| {
            if let Some((_, current)) = kept {
                *current = Some(change);
            }
        });
    }

    fn show_only_changed(self, only: bool) {
        self.with_marks(|marks| {
            marks.show_only_changed(only);
            let change = self.screen.session.current.get_untracked();
            self.together.go_to(marks, change);
        });
    }

    /// Fits everything to the pages again after something on them got another
    /// size, such as a picture that has come in.
    fn settle(self) {
        self.with_marks(|marks| {
            marks.outline();
            let change = self.screen.session.current.get_untracked();
            self.together.settle(marks, change);
        });
    }

    fn with_marks(self, act: impl FnOnce(&mut Marks)) {
        self.marks.update_value(|marks| {
            if let Some(marks) = marks {
                act(marks);
            }
        });
    }

    fn listen(self, at: usize, page: &web_sys::Document) {
        let Some(window) = page.default_view() else {
            return;
        };
        self.notice(&window);
        let session = self.screen.session;
        let element = |event: &Event| {
            let target: Option<Element> = event.target().map(JsCast::unchecked_into);
            target
        };
        let stay = move |event: Event| {
            if element(&event).is_some_and(|at| at.closest("a, area").is_ok_and(|a| a.is_some())) {
                event.prevent_default();
            }
        };
        let refuse = |event: Event| event.prevent_default();
        let listeners = vec![
            Listener::new(&window, "scroll", move |_| {
                self.with_marks(|marks| self.together.scrolled(marks, at))
            }),
            Listener::new(&window, "resize", move |_| self.settle()),
            Listener::new(page, "keydown", move |event| {
                let event = event.unchecked_ref();
                close_on_escape(session, event);
                self.screen.save.run(event.clone());
            }),
            Listener::new(page, "click", stay),
            Listener::new(page, "auxclick", stay),
            // Raw HTML in a document can have fields of its own.
            Listener::new(page, "beforeinput", refuse),
            Listener::new(page, "dragover", refuse),
            Listener::new(page, "drop", refuse),
            Listener::new(page, "load", move |_| self.settle()),
            Listener::new(page, "toggle", move |_| self.settle()),
            Listener::new(page, "error", move |event| {
                let swedish = self.drawing.with_value(|drawing| drawing.swedish);
                if let Some(image) = element(&event)
                    && image.local_name() == "img"
                {
                    say_it_is_missing(&image, swedish);
                    self.settle();
                }
            }),
        ];
        self.listeners.update_value(|kept| kept.extend(listeners));
    }
}

/// Stands beside the text that the browser shows for the picture.
fn say_it_is_missing(image: &Element, swedish: bool) {
    let told = image.next_element_sibling();
    if told.is_some_and(|next| next.get_attribute(page::ADDED).as_deref() == Some("absent")) {
        return;
    }
    let note = image
        .owner_document()
        .and_then(|page| page.create_element("span").ok());
    if let Some(note) = note {
        let _ = note.set_attribute(page::ADDED, "absent");
        let message = "This picture isn't on this computer";
        note.set_text_content(Some(&text_in(message, swedish)));
        let _ = image.insert_adjacent_element("afterend", &note);
    }
}
