//! An AsciiDoc editor that a web page can put on itself.
//!
//! ```js
//! import init, { mount } from "./asciidoc_editor.js";
//!
//! await init();
//! const editor = mount("#editor", { value: "= Title\n\nWords." });
//!
//! editor.value();            // the document as AsciiDoc
//! editor.setValue("= New");
//! editor.onChange(doc => save(doc));
//! editor.destroy();
//! ```
//!
//! Everything the editor needs travels with it: the stylesheets are built into
//! the wasm, so there is nothing for the page to serve alongside. They go onto
//! the page as constructed stylesheets rather than `<style>` elements, which a
//! strict Content-Security-Policy has nothing to say about.

mod app;
mod workspace;
mod authoring;
mod authoring_panel;
mod bibliography_edit;
mod block_edit;
mod block_properties;
mod browser_folder;
mod callout_edit;
mod clear_formatting;
mod clipboard;
mod command_menu;
mod comment_edit;
mod compare;
mod conditional_edit;
mod container_styles;
mod diagram_arrow;
mod diagram_edit;
mod diagram_node;
mod diagram_panel;
mod document_author_panel;
mod document_settings;
mod editor_icon;
mod equation_builder;
mod equation_edit;
mod equation_panel;
mod find_text;
mod font_icons;
mod highlight;
mod http;
mod i18n;
mod include_edit;
mod include_panel;
mod inline;
mod inline_authoring;
mod inline_icon;
mod inline_icon_panel;
mod inline_image;
mod inline_image_panel;
mod legacy_title;
mod line_ends;
mod link_controls;
mod link_edit;
mod list;
mod list_edit;
mod list_projection;
pub mod local_project;
pub mod project_config;
mod media_panel;
mod media_properties;
mod named_styles;
mod outline;
mod page_break_style;
mod page_view;
mod paragraph_style;
mod paragraph_style_panel;
mod passthrough_block;
mod preferences;
pub mod pdf_preview;
mod preview_variant;
mod project;
mod project_chooser;
mod project_search;
mod project_adapter;
mod project_images;
mod project_link_panel;
mod project_location;
mod prose;
mod publishing_layout;
mod reference_targets;
mod render;
mod section_edit;
mod section_styles;
mod side_panel;
mod source;
mod start;
mod storage;
mod style;
mod sync;
mod table;
mod table_edit;
mod table_import;
mod table_structure;
mod tag_edit;
mod theme;
mod toc;
mod toolbar;
pub mod user_settings;
mod verbatim_edit;
mod versions;
mod writer_template;
mod wysiwyg;

use std::{any::Any, cell::RefCell, rc::Rc};

use leptos::prelude::*;
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::HtmlElement;

/// The document the editor opens with when the page names none.
pub const SAMPLE: &str = include_str!("../assets/sample.adoc");

/// The editor's own styling, put on the page once however many editors it
/// holds.
const STYLE: &str = concat!(
    include_str!("../assets/app.css"),
    include_str!("../assets/workspace.css"),
    include_str!("../assets/start.css"),
    include_str!("../assets/inspector.css"),
    include_str!("../assets/versions.css"),
);
const STYLE_ID: &str = "asciidoc-editor-style";

/// What the styling hangs off, put on the element the editor is given.
const CLASS: &str = "asciidoc-editor";

/// The types a TypeScript caller sees. wasm-bindgen would otherwise describe
/// the options as `object` and the target as `any`, which says nothing about
/// what either may hold.
#[wasm_bindgen(typescript_custom_section)]
const TYPES: &'static str = r#"
/** What the editor may be told when it is mounted. */
export interface MountOptions {
    /** The document to open with. Defaults to a sample document. */
    value?: string;
    /** A `localStorage` key to keep the document under. */
    autosave?: string;
    /** Start in rich text rather than source. Defaults to `true`. */
    richText?: boolean;
    /**
     * Takes a file that was pasted, dropped or picked, and answers with the
     * AsciiDoc to put in the document for it, such as `image::a.png[]`.
     * Without it, images are saved with `project.importFile`, or embedded in
     * the document as `data:` URIs.
     */
    onFile?: FileCallback;
    /**
     * What relative image and link targets in the rendering resolve against,
     * such as `/files/`. Defaults to the page's own address.
     */
    baseUrl?: string;
    /** Project resources for this editor instance, independent of publishing. Supply value too. */
    project?: EditorProject;
    /** Same-origin PDF renderer. The editor sends the current AsciiDoc as JSON. */
    pdfPreview?: { endpoint: string; typstPreview?: boolean; document?: string; theme?: string; templates?: DocumentTemplate[]; styles?: NamedStyle[]; running_fields?: string[] };
    /**
     * Which of the toolbar's buttons to show. Without it, all of them.
     */
    toolbar?: ToolbarOptions;
    /**
     * The defaults the editor's colours start from: `"dark"` (the default),
     * `"light"`, or `"auto"` to follow `prefers-color-scheme`. The page
     * overrides any of them with `--ade-*` custom properties.
     */
    theme?: Theme;
}

export type ProjectFileKind = "document" | "source" | "image" | "artwork" | "audio" | "video";
export interface ProjectEntry {
    name: string;
    /** Canonical path from the project root. */
    path: string;
    /** Authorable path relative to owner. Omit for folders. */
    target?: string;
}

export interface EditorProject {
    name?: string;
    /** Canonical path of the opening document. */
    document: string;
    /** Opaque concurrency token for value. Omit for a read-only opening document. */
    revision?: string;
    initialAnchor?: string;
    /** Start with included files expanded even when project files are writable. */
    composeOnOpen?: boolean;
    /** Same-origin project asset directory for file icons and publishing diagnostics. */
    assetsRoot?: string;
    read(owner: string, target: string): Promise<{document: string; source: string; revision?: string}>;
    list?(owner: string, folder: string, kind: ProjectFileKind): Promise<ProjectEntry[]>;
    /** Same-origin editor URL. Omit if the host handles navigation. */
    url?(owner: string, target: string): string | undefined;
    /** Return the revision of the persisted snapshot. Reject on conflict. */
    save?(document: string, revision: string, source: string): Promise<string>;
    /** Write a new document and return its path. Reject when the name is taken. */
    create?(document: string, source: string): Promise<string>;
    /** Copy a file into a project folder, which may not exist yet, and return its path. Never replace a file. */
    importFile?(folder: string, file: File): Promise<string>;
}

/** Light or dark defaults for the editor's own colours. */
export type Theme = "dark" | "light" | "auto";

/** Local document defaults and the configured preview theme. */
export interface DocumentTemplate {
    id: string;
    label: string;
    doctype?: string;
    theme?: string;
    themesdir?: string;
    styles?: NamedStyle[];
    running_fields?: string[];
    diagnostic?: string;
}

export interface NamedStyle {
    role: string;
    formatting: Record<string, string>;
}

/**
 * A button on the toolbar, by its stable id. Shortcuts (ctrl+B and so on)
 * keep working when their button is hidden.
 */
export type ToolbarItem =
    | "brand"
    | "mode"
    | "bold"
    | "italic"
    | "link"
    | "code"
    | "textStyles"
    | "bulletList"
    | "numberedList"
    | "admonition"
    | "body"
    | "quote"
    | "codeBlock"
    | "headings"
    | "undo"
    | "redo"
    | "table"
    | "rule"
    | "pageBreak"
    | "image"
    | "insertBlock"
    | "inlineElement"
    | "newDocument"
    | "documentSettings"
    | "documentAttributes"
    | "findReplace"
    | "open"
    | "saveAdoc"
    | "exportHtml"
    | "pdfPreview";

/**
 * A run of buttons, named as a whole: `format` (bold, italic, link, code, textStyles),
 * `lists` (bulletList, admonition, numberedList), `blocks` (body, quote,
 * codeBlock, headings), `history` (undo, redo), `insert` (table, rule,
 * pageBreak, image, insertBlock, inlineElement), `file` (newDocument, documentSettings,
 * documentAttributes, findReplace, open, saveAdoc, exportHtml, pdfPreview).
 */
export type ToolbarGroup = "format" | "lists" | "blocks" | "history" | "insert" | "file";

/**
 * Which buttons the toolbar has. `show` keeps only the items and groups it
 * names; `hide` then takes away the ones it names. An unknown id makes
 * `mount` throw. With nothing left, the toolbar is not drawn.
 */
export interface ToolbarOptions {
    show?: (ToolbarItem | ToolbarGroup)[];
    hide?: (ToolbarItem | ToolbarGroup)[];
}

/** The element to mount into, or a selector naming it. */
export type MountTarget = Element | string;

/** Called with the document, as AsciiDoc, whenever it changes. */
export type ChangeCallback = (document: string) => void;

/**
 * Given a file the user pasted, dropped or picked, says what goes in the
 * document for it: AsciiDoc, put in as a block of its own. Nothing, or an
 * empty string, puts nothing in; a rejection is shown to the user.
 */
export type FileCallback = (
    file: File,
) => string | null | undefined | Promise<string | null | undefined>;
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "MountOptions")]
    pub type MountOptions;

    #[wasm_bindgen(typescript_type = "MountTarget")]
    pub type MountTarget;

    #[wasm_bindgen(typescript_type = "ChangeCallback")]
    pub type ChangeCallback;
}

/// A mounted editor.
///
/// Hold on to it: letting it go takes the editor off the page, which is what
/// [`Editor::destroy`] does deliberately.
#[wasm_bindgen]
pub struct Editor {
    source: RwSignal<String>,
    /// The authored line endings, restored on export from the LF buffer.
    line_endings: Rc<RefCell<line_ends::Layout>>,
    /// Kept so that unmounting can happen on demand rather than never.
    mounted: Option<Box<dyn Any>>,
    /// Kept so that destroying gives the element back as it was found.
    host: HtmlElement,
}

/// The attribute the stylesheet picks the light or dark defaults by.
const THEME_ATTRIBUTE: &str = "data-ade-theme";

#[wasm_bindgen]
impl Editor {
    /// The document, as AsciiDoc.
    pub fn value(&self) -> String {
        self.line_endings
            .borrow()
            .restore(self.source.get_untracked())
    }

    /// Replaces the document.
    #[wasm_bindgen(js_name = setValue)]
    pub fn set_value(&self, source: String) {
        self.line_endings.replace(line_ends::Layout::read(&source));
        self.source.set(line_ends::for_editor(source));
    }

    /// Calls `callback` with the document whenever it changes.
    #[wasm_bindgen(js_name = onChange)]
    pub fn on_change(&self, callback: ChangeCallback) {
        let source = self.source;
        let line_endings = Rc::clone(&self.line_endings);
        let callback: js_sys::Function = callback.unchecked_into();

        Effect::new(move |_| {
            let document = line_endings.borrow().restore(source.get());
            let _ = callback.call1(&JsValue::NULL, &JsValue::from_str(&document));
        });
    }

    /// Takes the editor off the page, leaving the element as it was found.
    pub fn destroy(&mut self) {
        self.mounted = None;
        let _ = self.host.class_list().remove_1(CLASS);
        let _ = self.host.remove_attribute(THEME_ATTRIBUTE);
    }
}

/// Puts an editor inside the element named by `target`, a CSS selector or the
/// element itself.
///
/// Options, all of them optional: `value` to open with, `autosave` naming a
/// `localStorage` key to keep the document under, `richText` to start in
/// rich text rather than source (the default), `onFile` to be handed pasted,
/// dropped and picked files rather than embedding them, `baseUrl` for
/// relative targets in the rendering to resolve against, `toolbar` naming
/// the buttons to show or hide, and `theme` for light or dark defaults.
#[wasm_bindgen]
pub fn mount(target: &MountTarget, options: Option<MountOptions>) -> Result<Editor, JsValue> {
    let options = options.map(JsValue::from).unwrap_or(JsValue::UNDEFINED);
    let autosave = string_option(&options, "autosave");
    let value =
        raw_string(&options, "value").or_else(|| autosave.as_deref().and_then(storage::load));
    mount_editor(
        target,
        &options,
        value,
        autosave.map(app::Autosave::LocalStorage),
        None,
    )
}

/// Mounts the standalone editor after its browser draft has been opened.
pub async fn mount_desktop(target: &MountTarget, options: MountOptions) -> Result<Editor, JsValue> {
    mount_desktop_project(target, options.into(), None).await
}

async fn mount_desktop_project(
    target: &MountTarget,
    options: JsValue,
    project: Option<project::Project>,
) -> Result<Editor, JsValue> {
    let (draft, autosave) = match string_option(&options, "autosave") {
        Some(key) => match storage::load_draft(&key).await {
            Ok(draft) => (draft, Some(app::Autosave::Desktop(key))),
            Err(_) => (storage::load(&key), Some(app::Autosave::Unavailable)),
        },
        None => (None, None),
    };
    let draft = match (draft, string_option(&options, "legacyAutosave")) {
        (None, Some(key)) => storage::load_draft(&key)
            .await
            .unwrap_or_else(|_| storage::load(&key)),
        (draft, _) => draft,
    };
    let value = draft.or_else(|| raw_string(&options, "value"));
    mount_editor(target, &options, value, autosave, project)
}

fn mount_editor(
    target: &MountTarget,
    options: &JsValue,
    value: Option<String>,
    autosave: Option<app::Autosave>,
    project: Option<project::Project>,
) -> Result<Editor, JsValue> {
    console_error_panic_hook::set_once();

    let host = resolve(target.as_ref())?;
    let value = value.unwrap_or_else(|| SAMPLE.to_string());
    let rich = bool_option(options, "richText").unwrap_or(true);
    let on_file = function_option(options, "onFile");
    let base = string_option(options, "baseUrl")
        .map(|base| absolute(&host, &base))
        .transpose()?;
    let hosted = project_adapter::project(options)?;
    let local = hosted.is_none();
    let mut project = match hosted.or(project) {
        Some(project) => Some(project),
        None => local_project::legacy_session(options)?,
    };
    if let Some(binding) = project.as_mut()
        && let Some(root) = &binding.assets_root
    {
        let url = web_sys::Url::new(&absolute(&host, root)?)?;
        let location = web_sys::window()
            .ok_or("Missing browser window")?
            .location();
        if url.origin() != location.origin()?
            || !matches!(url.protocol().as_str(), "http:" | "https:")
            || !url.pathname().ends_with('/')
            || !url.search().is_empty()
            || !url.hash().is_empty()
        {
            return Err("project.assetsRoot must be a same-origin directory ending in /".into());
        }
        binding.assets_root = Some(url.pathname());
    }
    let mut pdf_preview = pdf_preview_option(options)?;
    if let Some(profile) = &mut pdf_preview {
        profile.local_proofs = local && project.is_some();
        if profile.local_proofs
            && let Some(binding) = project.as_ref()
            && binding.revision.is_some()
        {
            profile.proof_file = Some(pdf_preview::ProofFile::Editable(binding.document.clone()));
        } else if !profile.local_proofs {
            profile.proof_file = None;
        }
    }
    let mut toolbar = toolbar_option(options)?;
    if pdf_preview.is_none() {
        toolbar = toolbar.without(toolbar::Item::PdfPreview);
    }
    let theme = theme::Theme::parse(string_option(options, "theme").as_deref())
        .map_err(|error| JsValue::from_str(&error))?;

    let line_endings = Rc::new(RefCell::new(line_ends::Layout::read(&value)));
    let value = line_ends::for_editor(value);

    add_style(&host)?;
    // Added rather than assigned: the page may well have dressed the element
    // it is handing over, and those classes are not the editor's to discard.
    host.class_list().add_1(CLASS)?;
    host.set_attribute(THEME_ATTRIBUTE, theme.attribute())?;

    // The signal is made inside the mount so that it belongs to the same
    // reactive owner as everything reading it; the view runs before this
    // returns, so it is there to take afterwards.
    let carried: Rc<RefCell<Option<RwSignal<String>>>> = Rc::new(RefCell::new(None));
    let taken = Rc::clone(&carried);
    let document_line_ends = Rc::clone(&line_endings);

    let desktop = host.has_attribute("data-asciidoc-desktop");
    let initial_filename = string_option(options, "initialFilename");
    let new_document = bool_option(options, "newDocument").unwrap_or(false);
    let bind_media = function_option(options, "bindMedia");
    let preference_host = host.clone();
    let mounted = leptos::mount::mount_to(host.clone(), move || {
        if desktop {
            workspace::Tab::install(&preference_host);
            preferences::install(preference_host);
        }
        let source = RwSignal::new(value.clone());
        *taken.borrow_mut() = Some(source);

        view! {
            <app::App
                initial_filename=initial_filename
                new_document=new_document
                bind_media=bind_media
                source=source
                line_endings=Rc::clone(&document_line_ends)
                autosave=autosave.clone()
                rich=rich
                on_file=on_file.clone()
                base=base.clone()
                toolbar=toolbar
                project=project.clone()
                pdf_preview=pdf_preview.clone()
            />
        }
    });

    let source = carried
        .borrow_mut()
        .take()
        .ok_or_else(|| JsValue::from_str("the editor did not start"))?;

    Ok(Editor {
        source,
        line_endings,
        mounted: Some(Box::new(mounted)),
        host,
    })
}

/// Finds the element to mount into, whether named or handed over.
fn resolve(target: &JsValue) -> Result<HtmlElement, JsValue> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| JsValue::from_str("no document to mount into"))?;

    if let Some(selector) = target.as_string() {
        return document
            .query_selector(&selector)
            .ok()
            .flatten()
            .and_then(|element| element.dyn_into::<HtmlElement>().ok())
            .ok_or_else(|| JsValue::from_str(&format!("nothing matches {selector}")));
    }

    target
        .clone()
        .dyn_into::<HtmlElement>()
        .map_err(|_| JsValue::from_str("mount target must be an element or a selector"))
}

/// Puts the editor's styling on the page, once.
fn add_style(host: &HtmlElement) -> Result<(), JsValue> {
    let document = host
        .owner_document()
        .ok_or_else(|| JsValue::from_str("the mount target is not on a page"))?;

    style::adopt(&document, STYLE, STYLE_ID)
}

/// `base` made absolute against the page. The preview's own address is
/// `about:srcdoc`, which a relative base could not be resolved against.
fn absolute(host: &HtmlElement, base: &str) -> Result<String, JsValue> {
    let page = host
        .owner_document()
        .and_then(|document| document.base_uri().ok().flatten())
        .ok_or_else(|| JsValue::from_str("the mount target is not on a page"))?;

    web_sys::Url::new_with_base(base, &page)
        .map(|url| url.href())
        .map_err(|_| JsValue::from_str(&format!("baseUrl {base} is not a URL")))
}

fn string_option(options: &JsValue, name: &str) -> Option<String> {
    raw_string(options, name).filter(|value| !value.is_empty())
}

fn raw_string(options: &JsValue, name: &str) -> Option<String> {
    js_sys::Reflect::get(options, &JsValue::from_str(name))
        .ok()?
        .as_string()
}

fn bool_option(options: &JsValue, name: &str) -> Option<bool> {
    js_sys::Reflect::get(options, &JsValue::from_str(name))
        .ok()?
        .as_bool()
}

fn pdf_preview_option(options: &JsValue) -> Result<Option<app::PdfPreview>, JsValue> {
    let preview = js_sys::Reflect::get(options, &JsValue::from_str("pdfPreview"))
        .unwrap_or(JsValue::UNDEFINED);
    if preview.is_undefined() || preview.is_null() {
        return Ok(None);
    }
    let endpoint = string_option(&preview, "endpoint")
        .ok_or_else(|| JsValue::from_str("pdfPreview requires a renderer endpoint"))?;
    let templates = js_sys::Reflect::get(&preview, &"templates".into())?;
    let templates =
        pdf_preview::parse_templates(&templates).map_err(|error| JsValue::from_str(&error))?;
    Ok(Some(app::PdfPreview {
        typst_preview: endpoint == pdf_preview::ENDPOINT
            && bool_option(&preview, "typstPreview").unwrap_or(false),
        local_proofs: false,
        proof_file: string_option(&preview, "projectDocument")
            .map(pdf_preview::ProofFile::ReadOnly),
        endpoint,
        document: string_option(&preview, "document"),
        theme: string_option(&preview, "theme"),
        templates,
        fixed_styles: pdf_preview::parse_styles(&preview),
        fixed_running_fields: pdf_preview::parse_running_fields(&preview),
        diagram_preview: bool_option(&preview, "diagramPreview").unwrap_or(false),
        graphviz_preview: bool_option(&preview, "graphvizPreview").unwrap_or(false),
        mathematical_preview: bool_option(&preview, "mathematicalPreview").unwrap_or(false),
    }))
}

/// The `toolbar` option: `{ show?: string[], hide?: string[] }`.
fn toolbar_option(options: &JsValue) -> Result<toolbar::Toolbar, JsValue> {
    let toolbar =
        js_sys::Reflect::get(options, &JsValue::from_str("toolbar")).unwrap_or(JsValue::UNDEFINED);
    if toolbar.is_undefined() || toolbar.is_null() {
        return Ok(toolbar::Toolbar::default());
    }
    if !toolbar.is_object() {
        return Err(JsValue::from_str(
            "toolbar: expected an object with show and/or hide",
        ));
    }

    let show = names(&toolbar, "show")?;
    let hide = names(&toolbar, "hide")?.unwrap_or_default();
    toolbar::Toolbar::new(show.as_deref(), &hide).map_err(|error| JsValue::from_str(&error))
}

/// A list of names under `field` of `object`, if there is one.
fn names(object: &JsValue, field: &str) -> Result<Option<Vec<String>>, JsValue> {
    let value = js_sys::Reflect::get(object, &JsValue::from_str(field))?;
    if value.is_undefined() || value.is_null() {
        return Ok(None);
    }
    if !js_sys::Array::is_array(&value) {
        return Err(JsValue::from_str(&format!(
            "toolbar.{field}: expected an array of ids"
        )));
    }

    js_sys::Array::from(&value)
        .iter()
        .map(|name| {
            name.as_string()
                .ok_or_else(|| JsValue::from_str(&format!("toolbar.{field}: ids are strings")))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn function_option(options: &JsValue, name: &str) -> Option<js_sys::Function> {
    js_sys::Reflect::get(options, &JsValue::from_str(name))
        .ok()
        .filter(JsValue::is_function)
        .map(JsCast::unchecked_into)
}
