//! The start screen: reopen a recent project, open a folder, create a
//! project or open a single file. It works through a [`Workspace`]: the
//! launcher's HTTP API on the desktop, `window.adeWorkspace` in the browser.

mod browser;
mod desktop;
mod port;

use std::rc::Rc;

use leptos::{ev, html, prelude::*};
use wasm_bindgen::prelude::*;
use web_sys::HtmlElement;

use crate::{
    editor_icon::icon,
    i18n::{text, tr},
    preferences::{self, Preferences, PreferencesMenu},
    user_settings::{ProjectEntry, Source, Writer},
};
use browser::BrowserWorkspace;
use desktop::DesktopWorkspace;
use port::{Outcome, Workspace, WorkspaceState};

/// Shows the start screen in `host`. The launcher's page names its API in
/// `meta[name="asciidoc-launcher"]`; without it, the page's
/// `window.adeWorkspace` keeps the projects.
#[wasm_bindgen(js_name = mountStartScreen)]
pub fn mount_start_screen(host: HtmlElement) -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    let document = host
        .owner_document()
        .ok_or_else(|| JsValue::from_str("the mount target is not on a page"))?;
    crate::add_style(&host)?;
    host.class_list().add_1(crate::CLASS)?;

    let workspace: Rc<dyn Workspace> = match launcher(&document) {
        Some(base) => Rc::new(DesktopWorkspace::new(&base)),
        None => Rc::new(BrowserWorkspace),
    };
    let preference_host = host.clone();
    leptos::mount::mount_to(host, move || {
        preferences::install(preference_host);
        start_screen(workspace)
    })
    .forget();
    Ok(())
}

fn launcher(document: &web_sys::Document) -> Option<String> {
    document
        .query_selector(r#"meta[name="asciidoc-launcher"]"#)
        .ok()??
        .get_attribute("content")
        .filter(|base| !base.trim().is_empty())
}

/// One thing the writer asked for that may open something.
enum Action {
    Project(String),
    Folder,
    Configure {
        token: String,
        document: String,
        save: bool,
    },
    Create(String, Option<Writer>),
    File,
    Locate(String),
}

impl Action {
    async fn run(self, workspace: &dyn Workspace) -> Result<Outcome, String> {
        match self {
            Action::Project(id) => workspace.open_project(&id).await,
            Action::Folder => workspace.open_folder().await,
            Action::Configure {
                token,
                document,
                save,
            } => workspace.configure(&token, &document, save).await,
            Action::Create(title, writer) => {
                workspace.create_project(&title, writer.as_ref()).await
            }
            Action::File => workspace.open_file().await,
            Action::Locate(id) => workspace.locate(&id).await,
        }
    }
}

/// The inline form on show. At most one is open.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    None,
    Create,
    Configure,
}

/// Which form stays open once an action has its answer. `configuring` says
/// the action was the configure form's own **Open**: the launcher spends the
/// token on any answer it gives, so only a failed request (`Err`, where the
/// token was not consumed) keeps that form. Other answers that open nothing
/// leave the form as it was, such as a refused title in the create form.
fn form_after(configuring: bool, open: Form, result: &Result<Outcome, String>) -> Form {
    match result {
        Ok(Outcome::Configure { .. }) => Form::Configure,
        Ok(Outcome::Opened { .. }) => Form::None,
        Ok(Outcome::Cancelled | Outcome::Refused(_)) if configuring => Form::None,
        Ok(Outcome::Cancelled | Outcome::Refused(_)) | Err(_) => open,
    }
}

/// The main document question for a folder without project settings.
#[derive(Clone, PartialEq)]
struct Choice {
    token: String,
    candidates: Vec<String>,
}

/// The document a configure form starts on: the suggestion if it is one of
/// the candidates, otherwise the first.
fn preset(candidates: &[String], suggested: Option<&str>) -> String {
    suggested
        .filter(|name| candidates.iter().any(|c| c == name))
        .or(candidates.first().map(String::as_str))
        .unwrap_or_default()
        .to_string()
}

/// `url` resolved against the page, if it is a web address. A project's
/// window may be on another port, so the origin is not checked.
fn web_address(url: &str, page: &str) -> Option<String> {
    let url = web_sys::Url::new_with_base(url, page).ok()?;
    matches!(url.protocol().as_str(), "http:" | "https:").then(|| url.href())
}

/// Whether a list read may take on the saved preferences. `began` and `ended`
/// are the screen's (choices made, saves in flight) when the read was sent and
/// when it answered. A save in flight at the start may not be in the file the
/// read sees, and a choice made meanwhile is newer than the read.
fn read_is_current(began: (u32, u32), ended: (u32, u32)) -> bool {
    began.1 == 0 && ended == began
}

/// Where a listed project lives, as the writer knows it.
fn folder(entry: &ProjectEntry) -> &str {
    match &entry.source {
        Source::Folder { path } => path,
        // A browser folder is known by its name alone.
        Source::Browser { .. } => "",
    }
}

#[derive(Clone, Copy)]
struct Screen {
    workspace: StoredValue<Rc<dyn Workspace>, LocalStorage>,
    /// Taken at mount: event handlers and tasks run without the context.
    prefs: Option<Preferences>,
    /// Preference choices made here so far, and how many are still being
    /// saved: a list read must not undo a newer choice.
    choices: StoredValue<(u32, u32)>,
    state: RwSignal<Option<WorkspaceState>>,
    /// An action is waiting for its answer. One at a time.
    busy: RwSignal<bool>,
    message: RwSignal<Option<String>>,
    creating: RwSignal<bool>,
    title: RwSignal<String>,
    /// What the writer typed as their name and email. `None` until then: the
    /// form shows the saved ones.
    name: RwSignal<Option<String>>,
    email: RwSignal<Option<String>>,
    choice: RwSignal<Option<Choice>>,
    document: RwSignal<String>,
    save: RwSignal<bool>,
}

impl Screen {
    fn workspace(&self) -> Rc<dyn Workspace> {
        self.workspace.get_value()
    }

    /// Who saves the first version of a new project, as the create form shows
    /// it. `None` where a new project has no versions.
    fn writer(self) -> Option<Writer> {
        let saved = self.state.with(|state| {
            let state = state.as_ref().filter(|state| state.versions)?;
            Some(state.settings.writer.clone())
        })?;
        let (name, email) = saved.map(|w| (w.name, w.email)).unwrap_or_default();
        Some(Writer {
            name: self.name.get().unwrap_or(name),
            email: self.email.get().unwrap_or(email),
        })
    }

    /// Empties the create form for the next project.
    fn clear_create(self) {
        self.title.set(String::new());
        self.name.set(None);
        self.email.set(None);
    }

    /// Reads the list again. With `preferences` it also takes on the saved
    /// language and appearance, which another window may have changed, unless
    /// a choice made here meanwhile is newer. Taking them on saves nothing.
    fn load(self, preferences: bool) {
        let workspace = self.workspace();
        let began = self.choices.get_value();
        leptos::task::spawn_local(async move {
            match workspace.load().await {
                Ok(state) => {
                    if preferences
                        && read_is_current(began, self.choices.get_value())
                        && let Some(prefs) = self.prefs
                    {
                        prefs.apply(&state.settings.language, &state.settings.appearance);
                    }
                    self.state.set(Some(state));
                }
                Err(error) => self.message.set(Some(error)),
            }
        });
    }

    fn start(self, action: Action) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(None);
        let workspace = self.workspace();
        let configuring = matches!(action, Action::Configure { .. });
        leptos::task::spawn_local(async move {
            let result = action.run(&*workspace).await;
            self.answer(configuring, result);
        });
    }

    fn form(self) -> Form {
        if self.choice.with_untracked(Option::is_some) {
            Form::Configure
        } else if self.creating.get_untracked() {
            Form::Create
        } else {
            Form::None
        }
    }

    fn answer(self, configuring: bool, result: Result<Outcome, String>) {
        let form = form_after(configuring, self.form(), &result);
        self.creating.set(form == Form::Create);
        if form != Form::Configure {
            self.choice.set(None);
        }
        match result {
            Ok(Outcome::Opened {
                navigate: Some(url),
            }) => {
                let location = window().location();
                match web_address(&url, &location.href().unwrap_or_default()) {
                    // Stay busy: the page is about to go.
                    Some(url) if location.set_href(&url).is_ok() => return,
                    _ => self.message.set(Some(port::UNREADABLE.into())),
                }
            }
            Ok(Outcome::Opened { navigate: None }) => self.clear_create(),
            Ok(Outcome::Configure {
                token,
                candidates,
                suggested,
            }) => {
                self.document.set(preset(&candidates, suggested.as_deref()));
                self.save.set(true);
                self.choice.set(Some(Choice { token, candidates }));
                self.busy.set(false);
                return;
            }
            Ok(Outcome::Cancelled) => {}
            Ok(Outcome::Refused(message)) | Err(message) => self.message.set(Some(message)),
        }
        self.busy.set(false);
        self.load(false);
    }

    fn remove(self, id: String) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(None);
        let workspace = self.workspace();
        leptos::task::spawn_local(async move {
            if let Err(error) = workspace.remove(&id).await {
                self.message.set(Some(error));
            }
            self.busy.set(false);
            self.load(false);
        });
    }

    /// Saves a preference first; the screen changes once it is kept.
    fn prefer(self, language: &'static str, appearance: &'static str) {
        self.keep(language, appearance, false);
    }

    /// Saves a choice and then takes it on. With `from_cookies` the choice
    /// came from the old cookies, which expire once it is kept.
    fn keep(self, language: &'static str, appearance: &'static str, from_cookies: bool) {
        let workspace = self.workspace();
        self.choices.update_value(|(made, saving)| {
            *made += 1;
            *saving += 1;
        });
        leptos::task::spawn_local(async move {
            let saved = workspace.save_preferences(language, appearance).await;
            self.choices.update_value(|(_, saving)| *saving -= 1);
            match saved {
                Ok(()) => {
                    if let Some(prefs) = self.prefs {
                        prefs.apply(language, appearance);
                    }
                    if from_cookies {
                        preferences::forget_old_cookies();
                    }
                }
                Err(error) => self.message.set(Some(error)),
            }
        });
    }
}

fn start_screen(workspace: Rc<dyn Workspace>) -> impl IntoView {
    let screen = Screen {
        workspace: StoredValue::new_local(workspace),
        prefs: use_context::<Preferences>(),
        choices: StoredValue::new((0, 0)),
        state: RwSignal::new(None),
        busy: RwSignal::new(false),
        message: RwSignal::new(None),
        creating: RwSignal::new(false),
        title: RwSignal::new(String::new()),
        name: RwSignal::new(None),
        email: RwSignal::new(None),
        choice: RwSignal::new(None),
        document: RwSignal::new(String::new()),
        save: RwSignal::new(true),
    };
    screen.load(true);
    // Earlier desktop versions kept the choices in cookies. The launcher's
    // start screen saves them in the settings file once.
    if let Some((language, appearance)) = preferences::launcher_cookie_choice() {
        screen.keep(language, appearance, true);
    }
    // A project window may have changed the list or the preferences. The
    // desktop start screen is hidden, not closed, while projects are open,
    // and a webview shown again may report that without a focus event.
    let focus = window_event_listener(ev::focus, move |_| screen.load(true));
    let shown = Closure::<dyn FnMut()>::new(move || {
        if !document().hidden() {
            screen.load(true);
        }
    });
    let _ = document()
        .add_event_listener_with_callback("visibilitychange", shown.as_ref().unchecked_ref());
    let shown = send_wrapper::SendWrapper::new(shown);
    on_cleanup(move || {
        focus.remove();
        let _ = document().remove_event_listener_with_callback(
            "visibilitychange",
            shown.as_ref().unchecked_ref(),
        );
    });
    let busy = move || screen.busy.get();
    let choose =
        UnsyncCallback::new(move |(language, appearance)| screen.prefer(language, appearance));

    view! {
        <div class="start-screen">
            <header class="workspace-bar">
                <div class="file-row">
                    <span class="brand"><span class="brand-mark">{icon("brand")}</span>"AsciiDoc"</span>
                    <PreferencesMenu choose=choose />
                </div>
            </header>
            <main class="start-body" aria-busy=move || busy().to_string()>
                <h1 class="start-title">{tr("Open project")}</h1>
                <div class="start-actions">
                    <button class="button" type="button" disabled=busy
                        on:click=move |_| screen.start(Action::Folder)>
                        {icon("folder")} {tr("Open folder…")}
                    </button>
                    {create_button(screen)}
                    <button class="button" type="button" disabled=busy
                        on:click=move |_| screen.start(Action::File)>
                        {icon("open")} {tr("Open file…")}
                    </button>
                </div>
                // Present from the start, so a message set later is announced.
                <div class="start-alert" role="alert">
                    {move || screen.message.get().map(|message| view! { <p>{text(message)}</p> })}
                </div>
                {create_form(screen)}
                {configure_form(screen)}
                {recent(screen)}
            </main>
        </div>
    }
}

fn create_button(screen: Screen) -> impl IntoView {
    view! {
        <button class="button" type="button" disabled=move || screen.busy.get()
            aria-expanded=move || screen.creating.get().to_string()
            on:click=move |_| {
                screen.choice.set(None);
                screen.creating.set(true);
            }>
            {icon("file-plus")} {tr("Create project…")}
        </button>
    }
}

fn create_form(screen: Screen) -> impl IntoView {
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = input.get() {
            let _ = input.focus();
        }
    });
    let cancel = move || {
        screen.creating.set(false);
        screen.clear_create();
    };
    let ready = move || {
        let named = screen.writer().is_none_or(|w| !w.name.trim().is_empty());
        named && !screen.title.get().trim().is_empty()
    };
    view! {
        <Show when=move || screen.creating.get()>
            <form class="start-form" on:submit=move |event: ev::SubmitEvent| {
                    event.prevent_default();
                    if untrack(ready) {
                        let writer = untrack(|| screen.writer());
                        screen.start(Action::Create(screen.title.get_untracked(), writer));
                    }
                }
                on:keydown=move |event: ev::KeyboardEvent| {
                    if event.key() == "Escape" {
                        cancel();
                    }
                }>
                <label for="start-project-title">{tr("Project title")}</label>
                <input id="start-project-title" type="text" autocomplete="off" node_ref=input
                    prop:value=move || screen.title.get()
                    on:input=move |event| screen.title.set(event_target_value(&event)) />
                <Show when=move || screen.writer().is_some()>
                    {writer_fields(screen)}
                </Show>
                <div class="start-form-actions">
                    <button class="button primary" type="submit"
                        disabled=move || screen.busy.get() || !ready()>
                        {tr("Create")}
                    </button>
                    <button class="button" type="button" on:click=move |_| cancel()>{tr("Cancel")}</button>
                </div>
            </form>
        </Show>
    }
}

fn writer_fields(screen: Screen) -> impl IntoView {
    let name = move || screen.writer().map(|w| w.name).unwrap_or_default();
    let email = move || screen.writer().map(|w| w.email).unwrap_or_default();
    view! {
        <label for="start-writer-name">{tr("Your name")}</label>
        <input id="start-writer-name" type="text" autocomplete="name" required
            aria-describedby="start-writer-hint" prop:value=name
            on:input=move |event| screen.name.set(Some(event_target_value(&event))) />
        <p id="start-writer-hint" class="start-hint">
            {tr("Your name and email are kept with each version you save.")}
        </p>
        <label for="start-writer-email">{tr("Your email (optional)")}</label>
        <input id="start-writer-email" type="text" inputmode="email" autocomplete="email"
            autocapitalize="off" spellcheck="false" prop:value=email
            on:input=move |event| screen.email.set(Some(event_target_value(&event))) />
    }
}

fn configure_form(screen: Screen) -> impl IntoView {
    let select = NodeRef::<html::Select>::new();
    Effect::new(move |_| {
        if let Some(select) = select.get() {
            let _ = select.focus();
        }
    });
    move || {
        screen.choice.get().map(|choice| {
            let chosen = screen.document.get_untracked();
            let token = choice.token.clone();
            view! {
                <form class="start-form" on:submit=move |event: ev::SubmitEvent| {
                        event.prevent_default();
                        screen.start(Action::Configure {
                            token: token.clone(),
                            document: screen.document.get_untracked(),
                            save: screen.save.get_untracked(),
                        });
                    }
                    on:keydown=move |event: ev::KeyboardEvent| {
                        if event.key() == "Escape" {
                            screen.choice.set(None);
                        }
                    }>
                    <label for="start-main-document">{tr("Main document")}</label>
                    <select id="start-main-document" node_ref=select
                        on:change=move |event| screen.document.set(event_target_value(&event))>
                        {choice.candidates.into_iter().map(|name| {
                            let selected = name == chosen;
                            let value = name.clone();
                            view! { <option value=value selected=selected>{name}</option> }
                        }).collect_view()}
                    </select>
                    <label class="start-check">
                        <input type="checkbox" prop:checked=move || screen.save.get()
                            on:change=move |event| screen.save.set(event_target_checked(&event)) />
                        {tr("Save these settings in the project folder")}
                    </label>
                    <div class="start-form-actions">
                        <button class="button primary" type="submit" disabled=move || screen.busy.get()>
                            {tr("Open")}
                        </button>
                        <button class="button" type="button" on:click=move |_| screen.choice.set(None)>
                            {tr("Cancel")}
                        </button>
                    </div>
                </form>
            }
        })
    }
}

fn recent(screen: Screen) -> impl IntoView {
    let rows = move || {
        let state = screen.state.get()?;
        if state.settings.projects.is_empty() {
            return Some(
                view! { <p class="start-empty">{tr("No recent projects.")}</p> }.into_any(),
            );
        }
        let rows = state
            .settings
            .projects
            .iter()
            .enumerate()
            .map(|(index, entry)| row(screen, index, entry, state.is_available(&entry.id)))
            .collect_view();
        Some(view! { <ul class="start-projects">{rows}</ul> }.into_any())
    };
    view! {
        <section class="start-recent" aria-labelledby="start-recent-heading">
            <h2 id="start-recent-heading">{tr("Recent projects")}</h2>
            {rows}
        </section>
    }
}

fn row(screen: Screen, index: usize, entry: &ProjectEntry, available: bool) -> impl IntoView {
    let name_id = format!("start-project-{index}");
    let open_id = entry.id.clone();
    let locate_id = entry.id.clone();
    let remove_id = entry.id.clone();
    let busy = move || screen.busy.get();
    let missing = (!available).then(|| {
        view! {
            <span class="start-status">{tr("Unavailable")}</span>
            <span class="start-row-actions">
                <button class="button" type="button" disabled=busy aria-describedby=name_id.clone()
                    on:click=move |_| screen.start(Action::Locate(locate_id.clone()))>
                    {tr("Locate…")}
                </button>
                <button class="button" type="button" disabled=busy aria-describedby=name_id.clone()
                    on:click=move |_| screen.remove(remove_id.clone())>
                    {tr("Remove from list")}
                </button>
            </span>
        }
    });
    view! {
        <li class="start-project" class:unavailable=!available>
            <button class="start-open" type="button" disabled=busy
                on:click=move |_| screen.start(Action::Project(open_id.clone()))>
                <span class="start-name" id=name_id.clone()>{entry.name.clone()}</span>
                <span class="start-folder">{folder(entry).to_string()}</span>
            </button>
            {missing}
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn configure() -> Outcome {
        Outcome::Configure {
            token: "t".into(),
            candidates: names(&["a.adoc"]),
            suggested: None,
        }
    }

    #[test]
    fn a_read_takes_on_preferences_only_when_no_choice_overlaps_it() {
        // No choice before, during or after the read.
        assert!(read_is_current((2, 0), (2, 0)));
        // A save was still on its way when the read began: the read may
        // answer with the older file.
        assert!(!read_is_current((3, 1), (3, 0)));
        assert!(!read_is_current((3, 1), (3, 1)));
        // A choice was made while the read was on its way.
        assert!(!read_is_current((2, 0), (3, 1)));
        assert!(!read_is_current((2, 0), (3, 0)));
    }

    #[test]
    fn a_spent_configure_token_closes_its_form() {
        let refused = Ok(Outcome::Refused("A settings file appeared.".into()));
        assert_eq!(form_after(true, Form::Configure, &refused), Form::None);
        assert_eq!(
            form_after(true, Form::Configure, &Ok(Outcome::Cancelled)),
            Form::None
        );
        let opened = Ok(Outcome::Opened { navigate: None });
        assert_eq!(form_after(true, Form::Configure, &opened), Form::None);
        // A rejected request leaves the token unused, so the form stays.
        let failed = Err("Request failed (HTTP 400).".to_string());
        assert_eq!(form_after(true, Form::Configure, &failed), Form::Configure);
        // The launcher may ask again with a fresh token.
        assert_eq!(
            form_after(true, Form::Configure, &Ok(configure())),
            Form::Configure
        );
    }

    #[test]
    fn other_actions_open_or_keep_forms() {
        assert_eq!(
            form_after(false, Form::None, &Ok(configure())),
            Form::Configure
        );
        assert_eq!(
            form_after(false, Form::Create, &Ok(configure())),
            Form::Configure
        );
        let refused = Ok(Outcome::Refused("No.".into()));
        assert_eq!(form_after(false, Form::Create, &refused), Form::Create);
        assert_eq!(
            form_after(false, Form::Create, &Err("x".into())),
            Form::Create
        );
        let opened = Ok(Outcome::Opened {
            navigate: Some("/p".into()),
        });
        assert_eq!(form_after(false, Form::Create, &opened), Form::None);
        // Opening a folder and cancelling leaves an earlier choice usable.
        assert_eq!(
            form_after(false, Form::Configure, &Ok(Outcome::Cancelled)),
            Form::Configure
        );
        assert_eq!(
            form_after(false, Form::None, &Ok(Outcome::Cancelled)),
            Form::None
        );
    }

    #[test]
    fn configure_starts_on_the_suggestion_or_the_first_candidate() {
        let candidates = names(&["a.adoc", "dir/b.asc"]);
        assert_eq!(preset(&candidates, Some("dir/b.asc")), "dir/b.asc");
        assert_eq!(preset(&candidates, None), "a.adoc");
        assert_eq!(preset(&candidates, Some("gone.adoc")), "a.adoc");
        assert_eq!(preset(&[], None), "");
    }

    #[test]
    fn a_folder_project_shows_its_path() {
        let entry = |source| ProjectEntry {
            id: "p".into(),
            name: "N".into(),
            source,
            last_opened: String::new(),
            document: None,
            trusted: false,
        };
        assert_eq!(
            folder(&entry(Source::Folder {
                path: "/w/guide".into()
            })),
            "/w/guide"
        );
        assert_eq!(folder(&entry(Source::Browser { handle: "h".into() })), "");
    }
}
