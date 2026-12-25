//! Desktop authoring workspace with optional split source and preview.

use crate::i18n::{tr, ui};
use std::{cell::RefCell, rc::Rc, time::Duration};

use leptos::{html, prelude::*};
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Document, Element, Event, HtmlElement, HtmlInputElement, HtmlTextAreaElement, KeyboardEvent,
    MouseEvent, Node,
};

use crate::{
    outline,
    side_panel,
    command_menu, editor_icon::icon,
    authoring_panel::{
        AttributeAction, BlockPropertiesPanel, CalloutsPanel, CellPropertiesPanel,
        DescriptionLayoutPanel, DescriptionTermPanel, DocumentAttributesPanel,
        DocumentFormattingFields, FindPanel, ImageLayoutFields, InlinePropertiesPanel,
        InsertBlockPanel, InsertDescriptionEntryPanel, LinkBehaviorFields, ListPropertiesPanel, SharedFootnoteTextPanel,
        StylePanel, TablePropertiesPanel,
    },
    bibliography_edit::{self, BibliographyPanel},
    block_edit, block_properties, callout_edit,
    comment_edit::{self, ReviewCommentsPanel},
    conditional_edit::{self, ConditionalPanel},
    container_styles, diagram_edit,
    diagram_panel::DiagramPanel,
    document_author_panel::DocumentAuthorFields,
    document_settings, equation_edit,
    equation_panel::EquationPanel,
    find_text, highlight, include_edit,
    include_panel::{IncludePanel, ProjectImageFolder},
    project_chooser::ProjectFileChooser,
    inline_authoring, inline_image, line_ends, link_controls, link_edit, list_edit,
    media_panel::{MediaPropertiesPanel, SvgPropertiesFields},
    media_properties,
    named_styles::{self, NamedStylePanel},
    page_break_style::{self, PageBreakStylePanel},
    paragraph_style,
    paragraph_style_panel::ParagraphStylePanel,
    pdf_preview,
    preview_variant::{self, PreviewVariantPanel},
    project, project_images,
    project_location::{self, ProjectFolderField, ProjectLocationFields},
    project_link_panel::ProjectLinkFields,
    publishing_layout::{self, PublishingLayoutPanel},
    render, section_edit, section_styles, source,
    storage::{self, PendingImage},
    style, sync, table_edit, table_structure,
    tag_edit::{self, TagPanel},
    theme, toc,
    toolbar::{Group, Item, Toolbar},
    verbatim_edit, wysiwyg,
};

/// A document as it stood, and where the caret was at the time.
#[derive(Clone, Debug)]
enum Step {
    Document { source: String, line: Option<usize> },
    // The owning file retains the source snapshots and caret positions.
    Included(String),
}

#[derive(Clone)]
pub(crate) struct PdfPreview {
    pub endpoint: String,
    pub typst_preview: bool,
    pub document: Option<String>,
    pub local_proofs: bool,
    pub proof_file: Option<pdf_preview::ProofFile>,
    pub theme: Option<String>,
    pub templates: Vec<pdf_preview::Template>,
    pub fixed_styles: Vec<named_styles::NamedStyle>,
    pub fixed_running_fields: Vec<String>,
    pub diagram_preview: bool,
    pub graphviz_preview: bool,
    pub mathematical_preview: bool,
}

#[derive(Clone)]
enum PdfPane {
    Closed,
    Rendering,
    Ready(pdf_preview::RenderedPdf),
    Failed(String),
}

#[derive(Clone, Copy)]
enum MissingImageTarget {
    Figure(usize),
    Inline(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DocumentPanel {
    New,
    Settings,
}

#[derive(Clone, Copy)]
enum ConditionTarget {
    VisibleBlock(usize),
    SelectedBlocks(usize, usize),
    InactiveDirective(usize),
}

#[derive(Clone, Copy)]
enum IncludeTarget {
    InsertAfter(Option<usize>),
    Reference(usize),
}

#[derive(Clone)]
struct CommentOrigin {
    source: String,
    placement: Option<comment_edit::Placement>,
    focus: Option<usize>,
    included: Option<include_edit::compose::OwnedLine>,
}

enum NamedStyleTarget {
    Phrase(named_styles::InlineTarget),
    Paragraph(usize),
}

#[derive(Clone)]
struct DeleteRetarget {
    original: String,
    line: usize,
    title: String,
    targets: Vec<(String, String)>,
    kind: DeleteRetargetKind,
}

#[derive(Clone)]
struct SectionParentChoice {
    original: String,
    line: usize,
    targets: Vec<(usize, String)>,
}

#[derive(Clone)]
enum DeleteRetargetKind {
    Section,
    Contents,
    Block(&'static str),
    Anchor(String),
    Table {
        row: usize,
        cell: usize,
        action: table_structure::TableAction,
        label: &'static str,
    },
}

impl DeleteRetargetKind {
    fn label(&self) -> &'static str {
        match self {
            Self::Section => "section",
            Self::Contents => "table of contents",
            Self::Block(label) => label,
            Self::Anchor(_) => "anchor",
            Self::Table { label, .. } => label,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InsertBlockTarget {
    Document,
    ListItem,
    TableCell,
}

fn document_templates(profile: Option<&PdfPreview>) -> Vec<pdf_preview::Template> {
    let mut templates = [
        ("article", "Article"),
        ("book", "Book"),
        ("manpage", "Manual page"),
    ]
    .into_iter()
    .map(|(id, label)| pdf_preview::Template {
        id: id.into(),
        label: label.into(),
        doctype: Some(id.into()),
        theme: None,
        themesdir: None,
        styles: Vec::new(),
        running_fields: Vec::new(),
        diagnostic: None,
        writer: None,
    })
    .collect::<Vec<_>>();
    if let Some(profile) = profile {
        templates.extend(profile.templates.iter().cloned());
    }
    templates
}

fn matching_template(
    settings: &document_settings::DocumentSettings,
    templates: &[pdf_preview::Template],
) -> Option<usize> {
    let value = |name| settings.attributes.get(name).map(String::as_str);
    let theme = value("pdf-theme");
    let directory = value("pdf-themesdir");
    let doctype = value("doctype").unwrap_or("article");
    let accepts_doctype = |template: &pdf_preview::Template| {
        template
            .doctype
            .as_deref()
            .is_none_or(|configured| configured == doctype)
    };
    templates
        .iter()
        .position(|template| {
            accepts_doctype(template)
                && template.theme.as_deref() == theme
                && template.themesdir.as_deref() == directory
        })
        .or_else(|| {
            let resolved = named_styles::theme_path(theme, directory)?;
            templates.iter().position(|template| {
                accepts_doctype(template)
                    && named_styles::theme_path(
                        template.theme.as_deref(),
                        template.themesdir.as_deref(),
                    )
                    .as_ref()
                        == Some(&resolved)
            })
        })
}

thread_local! {
    /// The document this page just created, until its editor opens.
    static CREATED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Writes a new document in the project. Returns the address to open it at.
async fn create_document(
    resources: crate::include_panel::ProjectContext,
    owner: &str,
    folder: &str,
    name: &str,
    text: &str,
) -> Result<(String, String), String> {
    let unavailable = "This project can't save new documents.";
    let path = project_location::document_path(folder, name)?;
    let project = resources.try_get_value().flatten().ok_or(unavailable)?;
    let creator = project.creator.clone().ok_or(unavailable)?;
    let path = creator.create(&path, text).await?;
    let url = project_images::folder_target(owner, &path)
        .and_then(|target| project.url(owner, &target))
        .ok_or("The document was saved, but it could not be opened. Open it from the project.")?;
    Ok((path, url))
}

fn draft_filename(title: &str) -> String {
    let stem: String = title
        .chars()
        .filter(|ch| !ch.is_control() && !r#"/\:*?"<>|[]{}"#.contains(*ch))
        .take(100)
        .collect();
    let stem = stem.trim_matches(|ch: char| ch.is_whitespace() || ch == '.');
    format!("{}.adoc", if stem.is_empty() { "Untitled" } else { stem })
}

fn is_svg_target(target: &str) -> bool {
    let target = target.trim().to_ascii_lowercase();
    target.starts_with("data:image/svg+xml")
        || target
            .split(['?', '#'])
            .next()
            .is_some_and(|path| path.ends_with(".svg"))
}

/// How many steps back the editor remembers.
pub(crate) const HISTORY_DEPTH: usize = 200;

/// Toolbar heading buttons. `=` is the document title in AsciiDoc, so the
/// largest heading a body author writes is `==`.
const HEADINGS: [(&str, usize); 5] = [("H1", 2), ("H2", 3), ("H3", 4), ("H4", 5), ("H5", 6)];

/// The symbol each admonition draws in the preview, reused on the buttons that
/// apply it.
const ADMONITION_ICONS: [(&str, &str); 5] = [
    ("NOTE", "\u{2139}\u{fe0f}"),
    ("TIP", "\u{1f4a1}"),
    ("IMPORTANT", "\u{2757}"),
    ("WARNING", "\u{26a0}\u{fe0f}"),
    ("CAUTION", "\u{1f525}"),
];

/// Re-rendering on every keystroke is wasteful; this is short enough to feel live.
const RENDER_DEBOUNCE: Duration = Duration::from_millis(150);
const OUTLINE_DEBOUNCE: Duration = Duration::from_millis(200);
const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(500);
const PREVIEW_URL: &str = "about:srcdoc";

/// What a project's canvas may do. `allow-scripts` is there for the editor, not
/// for the document: WebKit, which the Mac app runs on, calls no event listener
/// in a frame without it, not even the ones the editor adds from outside.
/// Never leave it without [`PROJECT_POLICY`].
const PROJECT_SANDBOX: &str = "allow-same-origin allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads";

/// Keeps raw HTML in a project document inert. A script there would run with
/// the editor's own access to the project files. A nested frame would inherit
/// `allow-scripts`, so frames and embedded objects are refused as well.
const PROJECT_POLICY: &str = "script-src 'none'; frame-src 'none'; object-src 'none'";

/// The preview iframe is built once and then mutated in place. Re-assigning
/// `srcdoc` would reload it and throw away the scroll position on every render.
///
/// It carries no styling of its own: that is adopted once it has loaded (see
/// [`style`]), because a `<style>` in it would be refused by any page whose
/// Content-Security-Policy does not allow inline styles — and the iframe
/// inherits the page's policy. Given a base, relative targets in the document
/// resolve against it rather than against the page.
///
/// A `project` canvas also carries [`PROJECT_POLICY`].
fn preview_shell(base: Option<&str>, project: bool) -> String {
    let policy = if project {
        format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{PROJECT_POLICY}\">")
    } else {
        String::new()
    };
    let base = base.map_or_else(String::new, |base| {
        format!("<base href=\"{}\">", escape_attribute(base))
    });

    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">{policy}{base}</head><body class=\"article\"><div id=\"content\"></div></body></html>"
    )
}

/// `text` made safe to put between the double quotes of an attribute.
fn escape_attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What the preview is styled with: Asciidoctor's stylesheet, then the
/// editor's own additions over it.
pub(crate) fn preview_style() -> String {
    format!(
        "{}\n{PREVIEW_STYLE}\n{PREVIEW_THEME_STYLE}\n{}\n{}",
        render::stylesheet(),
        link_controls::STYLE,
        crate::font_icons::STYLE,
    )
}

/// Marks a preview document as given the page's theme; the sheet under it is
/// replaced whenever the theme is carried in again.
const PREVIEW_THEME_ID: &str = "asciidoc-editor-preview-theme";

/// Marks a preview document as styled already.
const PREVIEW_STYLE_ID: &str = "asciidoc-editor-preview-style";

const PREVIEW_STYLE: &str = r#"
/*
 * The body fills the frame however short the document is, so there is always
 * somewhere below the last block to click and carry on writing. The I-beam
 * says so; inside the document the usual cursors apply again.
 */
html{height:100%}
body{margin:0;padding:1.25rem 1.5rem;min-height:100%;box-sizing:border-box;cursor:text}
#content{cursor:auto}
.document-details{margin:.65em 0 1.15em;color:var(--ade-preview-muted,#555);font-size:.9em;line-height:1.55}
.document-details .author{font-weight:600}
::highlight(asciidoc-code-lines){background-color:color-mix(in srgb,#f3bd20 32%,transparent)}
#content div[style="page-break-after: always;"]{margin-block:1.2em;border-top:1px dashed var(--ade-preview-border,#bbb);text-align:center}
#content div[style="page-break-after: always;"]::before{content:"Page break";font:small system-ui;color:var(--ade-preview-muted,#555)}
:root[data-ade-language="sv"] #content div[style="page-break-after: always;"]::before{content:"Sidbrytning"}
/*
 * What can be edited, and what is being edited. An image is focusable without
 * being an editing host, so it gets none of the ring a browser draws around
 * one of those by itself.
 */
:is([data-edit-line],[data-edit-toc-title]){border-radius:3px}
:is([data-edit-line],[data-edit-toc-title]):hover{background:color-mix(in srgb,var(--ade-preview-accent,#7fb4ff) 8%,transparent)}
:is([data-edit-line],[data-edit-toc-title]):focus{outline:2px solid color-mix(in srgb,var(--ade-preview-accent,#7fb4ff) 55%,transparent);outline-offset:4px}
:is([data-edit-line],[data-edit-toc-title]):focus-visible{outline:2px solid color-mix(in srgb,var(--ade-preview-accent,#7fb4ff) 55%,transparent);outline-offset:4px}
table.tableblock :is(td,th)[data-edit-table-range]{background-color:color-mix(in srgb,var(--ade-preview-accent,#7fb4ff) 24%,transparent);box-shadow:inset 0 0 0 2px var(--ade-preview-accent,#7fb4ff)}
/* Embedded previews provide glyphs for font icons using local fonts. */
.admonitionblock>table td.icon i.fa::before{display:block;font-size:1.6rem;line-height:1.2;font-style:normal}
.admonitionblock>table td.icon i.icon-note::before{content:"\2139\FE0F" / attr(title)}
.admonitionblock>table td.icon i.icon-tip::before{content:"\1F4A1" / attr(title)}
.admonitionblock>table td.icon i.icon-important::before{content:"\2757" / attr(title)}
.admonitionblock>table td.icon i.icon-warning::before{content:"\26A0\FE0F" / attr(title)}
.admonitionblock>table td.icon i.icon-caution::before{content:"\1F525" / attr(title)}
/* Where a new block would be added, while the panel asking for one is open. */
[data-edit-insert-after]{position:relative}
[data-edit-insert-after]::after{content:"";position:absolute;left:0;right:0;bottom:-.55rem;height:2px;border-radius:2px;background:var(--ade-preview-accent,#7fb4ff)}
[data-edit-break="page"]{min-block-size:.65rem;display:block;cursor:pointer}
[data-edit-break]{cursor:pointer}
[data-description-presentation]>dl{padding-inline-start:1.55em}
[data-description-presentation]>dl>dt[data-description-marker]{position:relative;font-weight:700}
[data-description-presentation]>dl>dt[data-description-marker]::before{content:attr(data-description-marker);position:absolute;inset-inline-end:100%;margin-inline-end:.45em;font-weight:400}
[data-description-presentation]>dl>dt[data-description-separator]::after{content:attr(data-description-separator)}
[data-description-presentation="run-in"]>dl>dt,
[data-description-presentation="run-in"]>dl>dd,
[data-description-presentation="run-in"]>dl>dd>p:first-child{display:inline}
[data-description-presentation="run-in"]>dl>dt,
[data-description-presentation="run-in"]>dl>dd{margin:0}
[data-description-presentation="run-in"]>dl>dt{margin-inline-end:.25em}
[data-description-presentation="run-in"]>dl>dt[data-description-empty]{display:block;margin-block-end:.65em}
[data-description-presentation="run-in"]>dl>dd::after{content:"";display:block;margin-block-end:.65em}
[data-description-presentation="stacked"]>dl>dd{margin-inline-start:0}
"#;

/// The preview's colours and fonts, over Asciidoctor's. Every value is a
/// custom property the editor carries in from the page (see [`theme`]), and
/// falls back to what Asciidoctor's stylesheet has, so an unthemed preview
/// looks as it always did. Selectors repeat Asciidoctor's own, coming later
/// at the same specificity.
const PREVIEW_THEME_STYLE: &str = r#"
:root{color-scheme:var(--ade-preview-scheme,light);background:var(--ade-preview-bg,#fff)}
body{background:var(--ade-preview-bg,#fff);color:var(--ade-preview-fg,rgba(0,0,0,.8));font-family:var(--ade-preview-font,"Noto Serif","DejaVu Serif",serif)}
a,a:hover,a:focus{color:var(--ade-preview-link,#2156a5)}
h1,h2,h3,#toctitle,.sidebarblock>.content>.title,h4,h5,h6{color:var(--ade-preview-heading,#ba3925);font-family:var(--ade-preview-heading-font,"Open Sans","DejaVu Sans",sans-serif);font-weight:var(--ade-preview-heading-weight,300)}
#content h1>a.link,h2>a.link,h3>a.link,#toctitle>a.link,.sidebarblock>.content>.title>a.link,h4>a.link,h5>a.link,h6>a.link,#content h1>a.link:hover,h2>a.link:hover,h3>a.link:hover,h4>a.link:hover,h5>a.link:hover,h6>a.link:hover{color:var(--ade-preview-heading,#ba3925)}
#header>h1:first-child,#content>h1:first-child:not([class]){color:var(--ade-preview-strong,rgba(0,0,0,.85))}
#content>h1:first-child:not([class]),#header .details{border-color:var(--ade-preview-border,#dddddf)}
.subheader,.admonitionblock td.content>.title,.audioblock>.title,.exampleblock>.title,.imageblock>.title,.listingblock>.title,.literalblock>.title,.stemblock>.title,.openblock>.title,.paragraph>.title,.quoteblock>.title,table.tableblock>.title,.verseblock>.title,.videoblock>.title,.dlist>.title,.olist>.title,.ulist>.title,.qlist>.title,.hdlist>.title,#toctitle,.sidebarblock>.content>.title{color:var(--ade-preview-title,#7a2518)}
.admonitionblock td.content>.title,.audioblock>.title,.exampleblock>.title,.imageblock>.title,.listingblock>.title,.literalblock>.title,.stemblock>.title,.openblock>.title,.paragraph>.title,.quoteblock>.title,table.tableblock>.title,.verseblock>.title,.videoblock>.title,.dlist>.title,.olist>.title,.ulist>.title,.qlist>.title,.hdlist>.title{font-family:var(--ade-preview-font,"Noto Serif","DejaVu Serif",serif)}
img[data-math-preview]{max-width:100%;height:auto;vertical-align:middle}
.quoteblock blockquote::before{color:var(--ade-preview-title,#7a2518)}
hr,abbr[title],#header>h1:first-child+#toc,#header>h1:only-child,.quoteblock.excerpt>blockquote,.quoteblock .quoteblock{border-color:var(--ade-preview-border,#dddddf)}
blockquote{border-color:var(--ade-preview-border,#ddd)}
#toc,.sect1+.sect1{border-color:var(--ade-preview-border,#e7e7e9)}
code,pre,kbd{font-family:var(--ade-preview-mono-font,"Droid Sans Mono","DejaVu Sans Mono",monospace)}
code,pre,p a>code:hover{color:var(--ade-preview-code,rgba(0,0,0,.9))}
:not(pre):not([class^=L])>code,.literalblock pre,.listingblock>.content>pre:not(.highlight),.listingblock>.content>pre[class=highlight],.listingblock>.content>pre[class^="highlight "],.prettyprint{background:var(--ade-preview-code-bg,#f7f7f8)}
kbd{color:var(--ade-preview-fg,rgba(0,0,0,.8));background:var(--ade-preview-code-bg,#f7f7f7);border-color:var(--ade-preview-border,#ccc);box-shadow:none}
blockquote,blockquote p,.quoteblock blockquote,.quoteblock p,.verseblock pre,.paragraph.lead>p,#preamble>.sectionbody>[class=paragraph]:first-of-type p{color:var(--ade-preview-strong,rgba(0,0,0,.85))}
.verseblock pre,#toc ul{font-family:var(--ade-preview-heading-font,"Open Sans","DejaVu Sans",sans-serif)}
.quoteblock .attribution cite,.verseblock .attribution cite,#header .details{color:var(--ade-preview-muted,rgba(0,0,0,.6))}
.admonitionblock>table td.content{color:var(--ade-preview-muted,rgba(0,0,0,.6));border-left-color:var(--ade-preview-border,#dddddf)}
table{background:var(--ade-preview-bg,#fff);border-color:var(--ade-preview-border,#dedede)}
table.tableblock,th.tableblock,td.tableblock{border-color:var(--ade-preview-border,#dedede)}
table thead,table tfoot,table tr.even,table tr.alt,table.stripes-all>*>tr,table.stripes-odd>*>tr:nth-of-type(odd),table.stripes-even>*>tr:nth-of-type(even),table.stripes-hover>*>tr:hover,tbody tr th{background:var(--ade-preview-surface,#f8f8f7)}
table thead tr th,table thead tr td,table tfoot tr th,table tfoot tr td,table tr th,table tr td,tbody tr th,tbody tr th p,tfoot tr th,tfoot tr th p{color:var(--ade-preview-fg,rgba(0,0,0,.8))}
#content #toc,.sidebarblock{background:var(--ade-preview-surface,#f8f8f7);border-color:var(--ade-preview-border,#e0e0dc)}
.exampleblock>.content{background:var(--ade-preview-bg,#fff);border-color:var(--ade-preview-border,#e6e6e6)}
.conum[data-value]{background:var(--ade-preview-fg,rgba(0,0,0,.8));color:var(--ade-preview-bg,#fff)!important}
.conum[data-value] *{color:var(--ade-preview-bg,#fff)!important}
[data-edit-code-numbered]{display:grid;grid-template-columns:max-content minmax(0,1fr)}
[data-edit-code-gutter]{box-sizing:border-box;padding-inline:.6em;text-align:right;white-space:pre;user-select:none;color:var(--ade-preview-muted,#555);background:var(--ade-preview-code-bg,#f7f7f8)}
[data-edit-code-gutter]::before{content:attr(data-edit-code-numbers)}
"#;

/// Which surface the document is edited through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Edit the rendered document directly.
    Rich,
    /// Edit the AsciiDoc source, with the rendering alongside it.
    Source,
}

#[derive(Clone)]
pub(crate) enum Autosave {
    LocalStorage(String),
    Desktop(String),
    Unavailable,
}

/// The editor, over a document the caller owns.
///
/// `autosave` names a `localStorage` key to keep the document under; without
/// one nothing is written, which is what an embedding page usually wants.
/// `on_file`, when the page gave one, is handed every file that arrives and
/// answers with what to put in the document for it; `base` is what relative
/// targets in the preview resolve against. `toolbar` says which of the
/// toolbar's buttons the page wants.
#[component]
pub fn App(
    initial_filename: Option<String>,
    new_document: bool,
    bind_media: Option<js_sys::Function>,
    source: RwSignal<String>,
    line_endings: Rc<RefCell<line_ends::Layout>>,
    autosave: Option<Autosave>,
    rich: bool,
    on_file: Option<js_sys::Function>,
    base: Option<String>,
    toolbar: Toolbar,
    pdf_preview: Option<PdfPreview>,
    project: Option<project::Project>,
) -> impl IntoView {
    let bind_media = StoredValue::new_local(bind_media);
    let line_endings = StoredValue::new_local(line_endings);
    let desktop = use_context::<crate::preferences::Preferences>().is_some();
    let tab = StoredValue::new(use_context::<crate::workspace::Tab>());
    let file_text =
        move |text: String| line_endings.with_value(|layout| layout.borrow().restore(text));
    let mode = RwSignal::new(if rich { Mode::Rich } else { Mode::Source });
    let variant_overrides = RwSignal::new(preview_variant::Overrides::new());
    let is_rich = move || mode.get() == Mode::Rich;
    // Whether files go to the page rather than into the document.
    let hands_off_files = on_file.is_some();
    let on_file = StoredValue::new_local(on_file);
    // Trails `source` by the debounce interval; drives the expensive render.
    let settled = RwSignal::new(source.get_untracked());
    let warnings = RwSignal::new(Vec::<render::Warning>::new());
    let preview_ready = RwSignal::new(false);
    let toc_title = StoredValue::new(None::<toc::Title>);
    let has_placed_contents = RwSignal::new(false);
    let link_actions = RwSignal::new(Vec::<link_controls::Control>::new());
    let preview_source = StoredValue::new(String::new());
    let preview_mode = StoredValue::new(None::<Mode>);
    let outline = RwSignal::new(Vec::<outline::Entry>::new());
    let outline_part = RwSignal::new(None::<u32>);
    let outline_headings_only = RwSignal::new(false);
    let templates = StoredValue::new(document_templates(pdf_preview.as_ref()));
    let active_styles = RwSignal::new(Vec::<named_styles::NamedStyle>::new());
    // A document made with New document opens ready for its first paragraph.
    let opens_new = new_document || CREATED.with_borrow_mut(|created| {
        let created = created.take();
        created.is_some() && created == project.as_ref().map(|p| p.document.clone())
    });
    let bound_document = project
        .as_ref()
        .map(|p| p.document.clone())
        .or_else(|| pdf_preview.as_ref()?.document.clone());
    let owner_path = StoredValue::new(project.as_ref().map(|p| p.document.clone()));
    let resources: crate::include_panel::ProjectContext =
        StoredValue::new_local(project.as_ref().map(|p| p.resources.clone()));
    provide_context(resources);
    let assets_root = StoredValue::new(project.as_ref().and_then(|p| p.assets_root.clone()));
    provide_context(crate::project_chooser::ProjectMedia { root: assets_root, bind: bind_media });
    let has_catalog = project
        .as_ref()
        .is_some_and(|p| p.resources.catalog.is_some());
    let can_navigate = project
        .as_ref()
        .is_some_and(|p| p.resources.navigation.is_some());
    let can_create = has_catalog && can_navigate && project
        .as_ref()
        .is_some_and(|p| p.resources.creator.is_some());
    let can_import = has_catalog && project
        .as_ref()
        .is_some_and(|p| p.resources.importer.is_some());
    let browse_includes = has_catalog && project.as_ref().is_some_and(|p| p.browse_includes);
    let browse_documents = has_catalog
        && can_navigate
        && toolbar.shows(Item::Open)
        && project.as_ref().is_some_and(|p| p.browse_documents);
    let folder_picker = desktop && project.is_none() && toolbar.shows(Item::Open)
        && crate::browser_folder::available();
    let project_name = StoredValue::new(project.as_ref().map(|p| p.name.clone()));
    let project_button = NodeRef::<html::Button>::new();
    let browsing_documents = RwSignal::new(false);
    let project_anchor = NodeRef::<html::Div>::new();
    if browse_documents {
        crate::project_chooser::dismiss_outside(project_anchor, browsing_documents);
    }
    let close_browser = move |()| {
        browsing_documents.set(false);
        if let Some(button) = project_button.get_untracked() {
            let _ = button.focus();
        }
    };
    let original_filename = StoredValue::new(
        bound_document
            .as_deref()
            .and_then(|path| path.rsplit('/').next())
            .unwrap_or("document.adoc")
            .to_string(),
    );
    let project_editing = project
        .as_ref()
        .is_some_and(|p| p.resources.writer.is_some());
    let project_composition = project.is_some();
    let project_revision = RwSignal::new(project.as_ref().and_then(|p| p.revision.clone()));
    let writable_root = project_revision.with_untracked(Option::is_some);
    let verify_topic = pdf_preview
        .as_ref()
        .filter(|profile| profile.local_proofs)
        .map(|_| pdf_preview::check_topic as crate::legacy_title::CheckTopic);
    let diagram_preview = pdf_preview
        .as_ref()
        .is_some_and(|profile| profile.diagram_preview);
    let graphviz_preview = pdf_preview
        .as_ref()
        .is_some_and(|profile| profile.graphviz_preview);
    let mathematical_preview = pdf_preview
        .as_ref()
        .is_some_and(|profile| profile.mathematical_preview);
    let initial_project_anchor =
        StoredValue::new(project.as_ref().and_then(|p| p.initial_anchor.clone()));
    let canvas_math = StoredValue::new_local(equation_edit::CanvasMath::default());
    let composition = StoredValue::new(
        bound_document
            .clone()
            .filter(|_| project_composition)
            .map(include_edit::compose::Composition::new),
    );
    let compose_on_open = project.as_ref().is_some_and(|p| p.compose_on_open);
    let composed = RwSignal::new(initial_filename.is_none() && project_composition
        && (compose_on_open || !writable_root || initial_project_anchor.get_value().is_some()));
    let included_edits = RwSignal::new(false);
    let included_targets = StoredValue::new(Vec::<include_edit::compose::OwnedLine>::new());
    let active_included_item = RwSignal::new(None::<include_edit::compose::OwnedLine>);
    let active_description_entry = RwSignal::new(None::<(list_edit::DescriptionSelection, bool)>);
    let active_included_code = RwSignal::new(false);
    let active_included_paragraph = RwSignal::new(false);
    let active_included_section = RwSignal::new(false);
    let included_saving = RwSignal::new(false);
    let included_changed = RwSignal::new(0_u64);
    let heading_refresh_pending = StoredValue::new(false);
    let preview_held = StoredValue::new(false);
    let typst_available = pdf_preview.as_ref().is_some_and(|p| p.typst_preview);
    let typst_draft = RwSignal::new(false);
    let pdf_profile = StoredValue::new(pdf_preview);
    let local_filename = RwSignal::new(initial_filename);
    let can_toggle_references = move || project_composition && local_filename.with(Option::is_none);
    let showing_references = move || can_toggle_references() && !composed.get();
    let has_includes = move || source.with(|text| text.contains("include::"));
    let standalone = move || (folder_picker || browse_documents) && !can_toggle_references();
    let needs_project = move || standalone() && has_includes();
    let project_required = tr("Open this file from its project so the editor can find the included files.");
    let reference_hint = move || (!can_toggle_references()).then(|| project_required.get());
    // Whether the project's own save buttons are on show.
    let saves_in_project = move || project_revision.with(Option::is_some) && local_filename.with(Option::is_none)
        || can_create && local_filename.with(Option::is_some);
    let save_copy_label = move || if saves_in_project() { "Download a copy" } else { "Save .adoc" };
    let project_file_open =
        move || project_revision.with(Option::is_some) && local_filename.with(Option::is_none);
    let saved_source = RwSignal::new((!new_document).then(|| source.get_untracked()));
    let modified =
        move || saved_source.with(|saved| source.with(|current| saved.as_ref() != Some(current)));
    let pdf_pane = RwSignal::new(PdfPane::Closed);
    let pdf_generation = StoredValue::new(0_u64);
    let pdf_source = RwSignal::new(None::<String>);
    let tabbed_pdf = tab.with_value(Option::is_some)
        && document().body().is_some_and(|body| body.has_attribute("data-ade-native-menu"));
    // Keep the PDF iframe mounted while the writer works on the source tab.
    let pdf_background = RwSignal::new(false);
    let pdf_present = move || pdf_pane.with(|pane| !matches!(pane, PdfPane::Closed));
    let pdf_open = move || pdf_present() && !pdf_background.get();

    let close_pdf = move || {
        // A late response cannot reopen the panel or replace a newer PDF.
        let generation = pdf_generation.try_update_value(|current| {
            *current += 1;
            *current
        });
        let _ = pdf_pane.try_update(|pane| {
            if let PdfPane::Ready(pdf) = pane {
                let _ = web_sys::Url::revoke_object_url(&pdf.url);
            }
            *pane = PdfPane::Closed;
        });
        generation
    };
    on_cleanup(move || {
        let _ = close_pdf();
    });

    let render_pdf = move || {
        let Some(endpoint) =
            pdf_profile.with_value(|profile| profile.as_ref().map(|p| p.endpoint.clone()))
        else {
            return;
        };
        let endpoint = if typst_available && typst_draft.get_untracked() {
            "/api/typst-preview".to_string()
        } else {
            endpoint
        };
        let Some(generation) = close_pdf() else {
            return;
        };
        let draft = source.get_untracked();
        let filename = local_filename.get_untracked();
        let file = pdf_profile.with_value(|profile| profile.as_ref()?.proof_file.clone());
        pdf_source.set(Some(draft.clone()));
        let overrides = variant_overrides
            .with_untracked(|overrides| preview_variant::for_document(overrides, &draft));
        let draft = file_text(draft);
        pdf_background.set(false);
        pdf_pane.set(PdfPane::Rendering);
        spawn_local(async move {
            let result = pdf_preview::render(
                &endpoint,
                &draft,
                filename.as_deref(),
                file.as_ref(),
                &overrides,
            )
            .await;
            if pdf_generation.try_with_value(|current| *current) != Some(generation) {
                if let Ok(pdf) = result {
                    let _ = web_sys::Url::revoke_object_url(&pdf.url);
                }
                return;
            }
            pdf_pane.set(match result {
                Ok(pdf) => PdfPane::Ready(pdf),
                Err(error) => PdfPane::Failed(error),
            });
        });
    };

    let textarea = NodeRef::<html::Textarea>::new();
    let overlay = NodeRef::<html::Pre>::new();
    let frame = NodeRef::<html::Iframe>::new();
    if let Some(prefs) = use_context::<crate::preferences::Preferences>() {
        Effect::new(move |_| {
            if preview_ready.get() && let Some(document) = preview_document(frame) {
                link_controls::localize(&document, prefs.swedish.get());
            }
        });
    }
    let bar = NodeRef::<html::Div>::new();
    command_menu::attach(bar);
    let dock_closed = RwSignal::new(!toolbar.shows(Item::Headings));
    let panel_sizes = side_panel::sizes();
    let shows_outline = toolbar.shows(Item::Headings);
    // Marks the part that holds the caret. With only headings listed, that's
    // the heading it is under.
    let shown_part = StoredValue::new_local(Selector::new(move || {
        let part = outline_part.get()?;
        if !outline_headings_only.get() {
            return Some(part);
        }
        outline.with(|entries| {
            entries.iter().rfind(|entry| entry.index <= part && entry.block.is_none()).map(|entry| entry.index)
        })
    }));
    let find_outline_part = move || {
        let part = preview_content(frame).and_then(|content| outline::current(&content));
        if part != outline_part.get_untracked() {
            outline_part.set(part);
            if part.is_some() {
                request_animation_frame(move || reveal_current_entry(frame));
            }
        }
    };
    let read_outline = move |content: &Element| {
        let entries = outline::read(content);
        if outline.with_untracked(|shown| *shown != entries) {
            outline.set(entries);
        }
        find_outline_part();
    };
    // Follow typing and the caret between renders of the page.
    let outline_timer = StoredValue::new(None::<TimeoutHandle>);
    let follow_outline = move || {
        if let Some(handle) = outline_timer.try_update_value(Option::take).flatten() {
            handle.clear();
        }
        outline_timer.set_value(set_timeout_with_handle(move || {
            if let Some(content) = preview_content(frame) {
                read_outline(&content);
            }
        }, OUTLINE_DEBOUNCE).ok());
    };
    on_cleanup(move || {
        if let Some(handle) = outline_timer.try_update_value(Option::take).flatten() {
            handle.clear();
        }
    });
    let filename = move || local_filename.get().unwrap_or_else(|| original_filename.get_value());
    let choose_folder = move |target: &str| {
        let name = local_filename.get_untracked().unwrap_or_else(|| original_filename.get_value());
        crate::browser_folder::choose(&name, target);
    };
    let link_destination = NodeRef::<html::Input>::new();
    let link_picker = NodeRef::<html::Select>::new();
    let local_link_targets = RwSignal::new(Vec::<crate::reference_targets::Destination>::new());
    let rendered_link_targets = StoredValue::new(crate::reference_targets::NativeTargets::default());
    let chosen_local_link = RwSignal::new(None::<String>);
    let document_link = RwSignal::new(false);
    let generated_link_text = RwSignal::new(false);
    let initial_generated_link_text = StoredValue::new(false);
    let reference_text_style = RwSignal::new(String::new());
    let project_link_owner = Signal::derive(move || {
        if !browse_includes || local_filename.with(Option::is_some) {
            return None;
        }
        owner_path.get_value()
    });
    let link_behavior = RwSignal::new(link_edit::LinkBehavior::default());
    let document_title = NodeRef::<html::Input>::new();
    let image_picker = NodeRef::<html::Input>::new();
    let choose_image = NodeRef::<html::Button>::new();
    let browse_project_image = NodeRef::<html::Button>::new();
    let project_image_owner = Signal::derive(move || {
        if !has_catalog {
            return None;
        }
        owner_path.get_value()
    });
    follow_color_scheme(frame);

    let document_panel = RwSignal::new(None::<DocumentPanel>);
    let settings_source = StoredValue::new(String::new());
    let settings_legacy = RwSignal::new(crate::legacy_title::Check::Regular);
    let settings_possible_legacy_title = RwSignal::new(false);
    let can_edit_settings = move || {
        settings_legacy.with(|check| !check.requires_title_conversion(settings_possible_legacy_title.get()))
    };
    let settings_check = StoredValue::new(0_u64);
    let settings_title = RwSignal::new(String::new());
    let settings_subtitle = RwSignal::new(String::new());
    let settings_initial_title = StoredValue::new(document_settings::TitleParts::default());
    // Where a new document goes in the project. New document and Save to
    // project… share these fields. Only one of the two forms is open.
    let location_name = RwSignal::new(String::new());
    let location_folder = RwSignal::new(String::new());
    let location_named = RwSignal::new(false);
    let location_panel = RwSignal::new(false);
    let location_error = RwSignal::new(None::<String>);
    let location_input = NodeRef::<html::Form>::new();
    let creating = RwSignal::new(false);
    let owner_folder = move || owner_path.with_value(|owner| {
        project_location::folder_of(owner.as_deref().unwrap_or_default()).to_owned()
    });
    let settings_authors = RwSignal::new(Vec::<document_settings::AuthorDetails>::new());
    let settings_template = RwSignal::new(None::<usize>);
    let template_revision = RwSignal::new(0usize);
    let customizing = RwSignal::new(false);
    let settings_manual_at_open = RwSignal::new(false);
    let settings_manual_page = RwSignal::new(document_settings::ManualPage::default());
    let settings_manual = Signal::derive(move || {
        settings_template
            .get()
            .and_then(|index| templates.with_value(|items| items.get(index)?.doctype.clone()))
            .map_or_else(|| settings_manual_at_open.get(), |kind| kind == "manpage")
    });
    let settings_contents = RwSignal::new(false);
    let settings_formatting = RwSignal::new(document_settings::DocumentFormatting::default());
    let settings_image_folder = RwSignal::new(String::new());
    let settings_revision = RwSignal::new(document_settings::RevisionSettings::default());
    let settings_revision_label = RwSignal::new(document_settings::RevisionLabel::default());
    let settings_error = RwSignal::new(None::<String>);
    let publishing_panel = RwSignal::new(None::<publishing_layout::PublishingLayout>);
    let publishing_origin = StoredValue::new(None::<String>);
    let publishing_artwork_focus = StoredValue::new(None::<usize>);
    let close_publishing = move || {
        publishing_origin.set_value(None);
        publishing_artwork_focus.set_value(None);
        publishing_panel.set(None);
    };
    let attributes_open = RwSignal::new(false);
    let authored_attributes = RwSignal::new(Vec::<document_settings::HeaderAttribute>::new());
    let attributes_source = StoredValue::new(String::new());
    let attributes_variant = StoredValue::new(preview_variant::Overrides::new());
    let attributes_line = RwSignal::new(None::<usize>);
    let close_attributes = move || {
        attributes_open.set(false);
        attributes_source.set_value(String::new());
        attributes_variant.set_value(preview_variant::Overrides::new());
        attributes_line.set(None);
        authored_attributes.set(Vec::new());
    };
    let find_open = RwSignal::new(false);
    let find_result = RwSignal::new(None::<(usize, usize, bool)>);
    let find_message = RwSignal::new(None::<String>);
    let find_hit = StoredValue::new_local(None::<find_text::TextMatch>);
    let find_source = StoredValue::new(String::new());
    let find_selection = StoredValue::new(None::<find_text::SearchScope>);
    let block_panel = RwSignal::new(None::<RwSignal<block_properties::BlockProperties>>);
    let block_origin = StoredValue::new(None::<(String, usize)>);
    let delete_retarget = RwSignal::new(None::<DeleteRetarget>);
    let section_parent_choice = RwSignal::new(None::<SectionParentChoice>);
    let placed_contents_panel = RwSignal::new(None::<(String, toc::MacroProperties)>);
    let named_style_panel = RwSignal::new(None::<(named_styles::Scope, Vec<String>)>);
    let named_style_origin = StoredValue::new_local(None::<(String, Vec<String>, NamedStyleTarget)>);
    let list_panel = RwSignal::new(None::<list_edit::ListProperties>);
    let checklist_panel = RwSignal::new(None::<(bool, usize, usize)>);
    let list_origin = StoredValue::new(None::<(String, list_edit::ListSelection)>);
    let callout_panel =
        RwSignal::new(None::<(verbatim_edit::CodeLine, Vec<callout_edit::CalloutItem>)>);
    let callout_origin =
        StoredValue::new(None::<(String, Option<include_edit::compose::OwnedLine>)>);
    let term_panel = RwSignal::new(None::<String>);
    let term_origin = StoredValue::new(None::<(String, usize)>);
    let description_layout = RwSignal::new(None::<list_edit::DescriptionSettings>);
    let description_origin = StoredValue::new(None::<(String, usize)>);
    let description_entry_panel = RwSignal::new(
        None::<(
            String,
            list_edit::DescriptionSelection,
            list_edit::DescriptionInsertion,
        )>,
    );
    let style_panel = RwSignal::new(
        None::<(
            section_styles::SectionStyle,
            Vec<section_styles::SectionStyle>,
            bool,
            Option<String>,
            Option<bool>,
        )>,
    );
    let style_origin = StoredValue::new(None::<(String, usize)>);
    let container_panel = RwSignal::new(
        None::<(
            container_styles::ContainerStyle,
            Vec<container_styles::ContainerStyle>,
        )>,
    );
    let container_origin = StoredValue::new(None::<(String, usize, usize)>);
    let keep_quote_credit = RwSignal::new(false);
    let paragraph_panel = RwSignal::new(None::<paragraph_style::Properties>);
    let paragraph_origin = StoredValue::new(None::<(String, usize)>);
    let break_panel = RwSignal::new(None::<page_break_style::PageBreakProperties>);
    let break_origin = StoredValue::new(None::<(String, usize)>);
    let condition_panel = RwSignal::new(None::<Option<conditional_edit::Condition>>);
    let tag_panel = RwSignal::new(None::<Option<String>>);
    let tag_origin = StoredValue::new(None::<(String, usize, tag_edit::Region)>);
    let comment_panel = RwSignal::new(None::<(
        Vec<comment_edit::Comment>,
        &'static str,
        Option<String>,
        Option<usize>,
    )>);
    let comment_origin = StoredValue::new(None::<CommentOrigin>);
    let passthrough_panel = RwSignal::new(None::<crate::passthrough_block::PlainBlock>);
    let passthrough_origin = StoredValue::new(None::<(String, usize)>);
    let variant_panel = RwSignal::new(None::<Vec<String>>);
    let condition_origin = StoredValue::new(None::<(String, ConditionTarget)>);
    let inactive_conditions = RwSignal::new(None::<Vec<conditional_edit::InactiveCondition>>);
    let inactive_source = StoredValue::new(None::<String>);
    let include_panel = RwSignal::new(None::<(
        bool,
        include_edit::IncludeProperties,
        Option<String>,
        Option<String>,
    )>);
    let include_origin = StoredValue::new(None::<(String, IncludeTarget)>);
    let bibliography_panel = RwSignal::new(None::<bibliography_edit::BibliographyEntry>);
    let bibliography_origin = StoredValue::new(None::<(String, usize)>);
    let media_panel = RwSignal::new(None::<media_properties::MediaProperties>);
    let media_origin = StoredValue::new(None::<(String, usize)>);
    let equation_panel = RwSignal::new(None::<(bool, equation_edit::EquationProperties)>);
    let equation_origin = StoredValue::new(None::<(String, Option<usize>, Option<usize>)>);
    let diagram_panel = RwSignal::new(None::<(bool, diagram_edit::Diagram)>);
    let diagram_origin = StoredValue::new(None::<(String, Option<usize>, Option<usize>)>);
    let close_block_properties = move || {
        browsing_documents.set(false);
        block_panel.set(None);
        block_origin.set_value(None);
        delete_retarget.set(None);
        section_parent_choice.set(None);
        placed_contents_panel.set(None);
        named_style_panel.set(None);
        named_style_origin.set_value(None);
        list_panel.set(None);
        checklist_panel.set(None);
        list_origin.set_value(None);
        callout_panel.set(None);
        callout_origin.set_value(None);
        term_panel.set(None);
        term_origin.set_value(None);
        description_layout.set(None);
        description_origin.set_value(None);
        description_entry_panel.set(None);
        style_panel.set(None);
        style_origin.set_value(None);
        container_panel.set(None);
        container_origin.set_value(None);
        keep_quote_credit.set(false);
        paragraph_panel.set(None);
        paragraph_origin.set_value(None);
        break_panel.set(None);
        break_origin.set_value(None);
        condition_panel.set(None);
        tag_panel.set(None);
        tag_origin.set_value(None);
        comment_panel.set(None);
        comment_origin.set_value(None);
        passthrough_panel.set(None);
        passthrough_origin.set_value(None);
        variant_panel.set(None);
        condition_origin.set_value(None);
        inactive_conditions.set(None);
        inactive_source.set_value(None);
        include_panel.set(None);
        include_origin.set_value(None);
        bibliography_panel.set(None);
        bibliography_origin.set_value(None);
        media_panel.set(None);
        media_origin.set_value(None);
        equation_panel.set(None);
        equation_origin.set_value(None);
        diagram_panel.set(None);
        diagram_origin.set_value(None);
    };
    let close_find = move || {
        find_open.set(false);
        find_result.set(None);
        find_message.set(None);
        find_hit.set_value(None);
        find_source.set_value(String::new());
        find_selection.set_value(None);
    };

    // The image panel, and anything it has to say back.
    let image_panel = RwSignal::new(false);
    let image_browsing = RwSignal::new(false);
    let image_url = RwSignal::new(String::new());
    let image_alt = RwSignal::new(String::new());
    let image_layout = RwSignal::new(source::ImageLayout::default());
    let image_svg = RwSignal::new(media_properties::SvgProperties::default());
    let image_svg_initial = StoredValue::new(media_properties::SvgProperties::default());
    let image_file = RwSignal::new(None::<PendingImage>);
    let image_loading = RwSignal::new(false);
    let image_saving = RwSignal::new(false);
    // Where a picked image is saved in the project. `None` when it can only
    // be embedded in the document.
    let image_folder = RwSignal::new(None::<String>);
    let image_folder_field = RwSignal::new(String::new());
    let image_embed = RwSignal::new(false);
    let image_error = RwSignal::new(None::<String>);
    let image_move_error = RwSignal::new(None::<String>);
    let image_keep_caption = RwSignal::new(false);
    let image_text_destinations = RwSignal::new(Vec::<inline_image::FigureTextPlacement>::new());
    let image_picking_caret = RwSignal::new(false);
    let image_request = StoredValue::new(0_u64);
    let image_origin = StoredValue::new(String::new());
    let image_anchor = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<String>);
    let project_saving = RwSignal::new(false);
    let save_project = move || {
        if !project_file_open() || project_saving.get_untracked() {
            return;
        }
        let Some(revision) = project_revision.get_untracked() else {
            return;
        };
        let Some(file) = owner_path.get_value() else {
            return;
        };
        let text = source.get_untracked();
        let published = file_text(text.clone());
        let Some(writer) = resources.get_value().and_then(|r| r.writer) else {
            return;
        };
        project_saving.set(true);
        spawn_local(async move {
            let result = writer.save(&file, &revision, &published).await;
            if project_saving
                .try_update(|saving| *saving = false)
                .is_some()
                && local_filename.with_untracked(Option::is_none)
            {
                match result {
                    Ok(next) => {
                        if let Some(tab) = tab.get_value() {
                            tab.saved(&file, &revision, &next, &published);
                        }
                        project_revision.set(Some(next));
                        saved_source.set(Some(text));
                        notice.set(None);
                    }
                    Err(message) => notice.set(Some(message)),
                }
            }
        });
    };
    let save_included = move || {
        let Some(workspace) = composition.get_value() else { return };
        if included_saving.get_untracked() { return }
        let Some(writer) = resources.get_value().and_then(|r| r.writer) else { return };
        included_saving.set(true);
        spawn_local(async move {
            for (path, revision, text) in workspace.pending_saves() {
                if included_saving.try_get_untracked() != Some(true) { return }
                let result = writer.save(&path, &revision, &text).await;
                if included_saving.try_get_untracked() != Some(true) { return }
                match result {
                    Ok(next) => {
                        if let Some(tab) = tab.get_value() {
                            tab.saved(&path, &revision, &next, &text);
                        }
                        workspace.saved(&path, next, text);
                    }
                    Err(error) => {
                        notice.set(Some(format!("{path}. {error}")));
                        included_saving.set(false);
                        return;
                    }
                }
            }
            included_edits.set(!workspace.pending_saves().is_empty());
            included_saving.set(false);
            notice.set(Some(if included_edits.get_untracked() {
                "Saved the submitted edits. Newer included edits are still pending."
            } else { "Included edits saved." }.into()));
        });
    };
    // A single file in a project tab isn't part of the project until the
    // writer saves it there.
    let loose_in_project = move || can_create && local_filename.with(Option::is_some);
    let download_copy = move || {
        let filename = local_filename.get_untracked().unwrap_or_else(|| original_filename.get_value());
        let text = source.get_untracked();
        if storage::download(&filename, "text/plain;charset=utf-8", &file_text(text.clone())).is_some() {
            if !untrack(project_file_open) && !untrack(loose_in_project) {
                saved_source.set(Some(text));
            }
            notice.set(None);
        } else {
            notice.set(Some("Could not start the download. Try Save .adoc again.".into()));
        }
    };
    // Where a new block would go, taken when the panel opens: filling it in
    // moves focus out of the document, which would otherwise lose the answer.
    let image_position = RwSignal::new(None::<(usize, usize, &'static str)>);
    let image_list = RwSignal::new(None::<list_edit::ListSelection>);
    let image_callout = RwSignal::new(None::<u32>);
    let insert_block_panel = RwSignal::new(false);
    let insert_block_position = RwSignal::new(None::<(usize, usize, &'static str)>);
    let insert_block_origin = StoredValue::new(String::new());
    let insert_block_owner = RwSignal::new(None::<(include_edit::compose::OwnedLine, String)>);
    let insert_block_list = RwSignal::new(None::<list_edit::ListSelection>);
    let insert_block_cell =
        RwSignal::new(None::<(usize, usize, usize, table_structure::CellBlockInsertionMode)>);
    let table_properties = RwSignal::new(None::<RwSignal<table_edit::TableProperties>>);
    let table_origin = StoredValue::new(None::<(String, usize)>);
    let cell_properties = RwSignal::new(None::<table_structure::CellFormatting>);
    let cell_origin = StoredValue::new(None::<(String, usize, usize, usize)>);
    let close_table_properties = move || {
        table_properties.set(None);
        table_origin.set_value(None);
        cell_properties.set(None);
        cell_origin.set_value(None);
    };
    let inline_panel = RwSignal::new(
        None::<(
            Option<inline_authoring::InlineFields>,
            inline_image::InlineImageProperties,
            String,
            Option<inline_image::FigurePlacement>,
        )>,
    );
    let inline_target = StoredValue::new_local(None::<(String, Option<String>, web_sys::Range)>);
    let shared_footnote = RwSignal::new(None::<inline_authoring::SharedFootnoteText>);
    let close_inline = move || {
        inline_panel.set(None);
        shared_footnote.set(None);
        inline_target.set_value(None);
    };
    // Set when the panel is changing an image rather than adding one.
    let editing_image = RwSignal::new(None::<usize>);
    // The link panel, and the span in the document it would write over.
    let link_panel = RwSignal::new(false);
    let link_url = RwSignal::new(String::new());
    let link_text = RwSignal::new(String::new());
    let link_initial_text = StoredValue::new(String::new());
    let link_action = RwSignal::new(None::<link_controls::Action>);
    let new_section_style = RwSignal::new(section_styles::SectionStyle::Normal);
    let section_insertion = RwSignal::new(None::<(section_edit::SectionPlacement, section_edit::SectionInsertion)>);
    let first_chapter = RwSignal::new(String::new());
    let editable_links = RwSignal::new(Vec::<link_controls::Control>::new());
    let direct_link = RwSignal::new(false);
    let link_picker_open = move || !direct_link.get() && !editable_links.with(Vec::is_empty);
    let is_local_reference = move || {
        !document_link.get() && link_url.with(|url| url.trim().starts_with('#'))
            && match link_action.get() {
                Some(link_controls::Action::EditInline(edit)) => edit.is_cross_reference(),
                None => chosen_local_link.with(|target| target.as_ref() == Some(&link_url.get())),
                _ => false,
            }
    };
    let chosen_link = RwSignal::new(None::<usize>);
    let link_source_at_open = StoredValue::new(String::new());
    // The selection the link will be written over, kept alive while the panel
    // is filled in.
    let link_range = StoredValue::new(None::<web_sys::Range>);
    let link_selected = RwSignal::new(false);

    // The block being edited in place, if any. While it is set the preview is
    // left alone: re-rendering under a live caret would destroy it.
    let editing = RwSignal::new(None::<wysiwyg::Block>);
    let table_range = RwSignal::new(None::<table_structure::TableRange>);

    // What the document looked like before each settled change, so that a
    // structural edit — or a burst of typing — can be taken back.
    let past = StoredValue::new(Vec::<Step>::new());
    let future = StoredValue::new(Vec::<Step>::new());
    let depth = RwSignal::new((0usize, 0usize));

    let render_timer = StoredValue::new(None::<TimeoutHandle>);
    // Removing an embedded editor invalidates its history signals. Cancel
    // pending UI work but leave the independent draft write intact.
    on_cleanup(move || {
        if let Some(handle) = render_timer.try_update_value(Option::take).flatten() {
            handle.clear();
        }
    });
    let save_timer = StoredValue::new(None::<TimeoutHandle>);
    let draft_revision = StoredValue::new(0_u64);
    let draft_status = RwSignal::new(
        matches!(autosave, Some(Autosave::Unavailable))
            .then_some("Could not open the autosaved draft. Use Save .adoc to keep this copy."),
    );
    let last_line = StoredValue::new(0usize);

    let push_step = move |step: Step| {
        past.update_value(|steps| {
            steps.push(step);
            if steps.len() > HISTORY_DEPTH {
                steps.remove(0);
            }
        });
        future.update_value(Vec::clear);
        depth.set((past.with_value(Vec::len), 0));
    };

    if let Some(workspace) = composition.get_value() {
        workspace.set_history(Callback::new(move |owner| push_step(Step::Included(owner))));
    }
    let record_edit = move |previous: String, line: Option<usize>| {
        if let Some(workspace) = composition.get_value() {
            workspace.root_edited();
        }
        push_step(Step::Document { source: previous, line });
    };

    let settle_editing_block = move |line| {
        let previous = settled.get_untracked();
        let current = source.get_untracked();
        if previous != current {
            if let Some(timer) = render_timer.try_update_value(Option::take).flatten() {
                timer.clear();
            }
            record_edit(previous, line);
            settled.set(current);
        }
    };

    // Let bursts of typing settle before rendering and saving the draft.
    Effect::new(move |_| {
        let current = source.get();

        if let Some(handle) = render_timer.get_value() {
            handle.clear();
        }
        let for_render = current.clone();
        render_timer.set_value(
            set_timeout_with_handle(
                move || {
                    // One step per pause in the typing, rather than per
                    // keystroke: the debounce already marks where a change
                    // settled, which is the same place undo should stop.
                    let previous = settled.get_untracked();
                    if previous != for_render {
                        record_edit(previous, editing.get_untracked().map(|block| block.line));
                        settled.set(for_render);
                    }
                },
                RENDER_DEBOUNCE,
            )
            .ok(),
        );

        if project_composition && local_filename.with_untracked(Option::is_some) {
            // An imported file must never replace a managed document's autosave.
            return;
        }
        if let Some(handle) = save_timer.get_value() {
            handle.clear();
        }
        let save = match autosave.clone() {
            Some(Autosave::LocalStorage(key)) => {
                let current = file_text(current);
                set_timeout_with_handle(move || storage::save(&key, &current), AUTOSAVE_DEBOUNCE)
            }
            Some(Autosave::Desktop(key)) => {
                let current = file_text(current);
                draft_revision.update_value(|revision| *revision += 1);
                let revision = draft_revision.get_value();
                draft_status.set(Some("Saving draft…"));
                set_timeout_with_handle(
                    move || {
                        spawn_local(async move {
                            let result = storage::save_draft(&key, &current).await;
                            if draft_revision.try_get_value() == Some(revision) {
                                draft_status.set(result.is_err().then_some(
                                    "Could not autosave this draft. Use Save .adoc to keep a copy.",
                                ));
                            }
                        });
                    },
                    AUTOSAVE_DEBOUNCE,
                )
            }
            _ => return,
        };
        save_timer.set_value(save.ok());
    });

    let refresh_proved_headings = move || {
        if !heading_refresh_pending.get_value() || preview_held.get_value() {
            return;
        }
        let Some(document) = preview_document(frame) else {
            return;
        };
        if document.has_focus().unwrap_or(false)
            && document.active_element().is_some_and(|active| {
                active.unchecked_ref::<HtmlElement>().is_content_editable()
                    || link_controls::has_focus(&active)
                    || active.has_attribute(wysiwyg::TASK_CHECKBOX)
                    // Included tasks own their undo history and have a distinct
                    // marker. A delayed heading check must not replace their focus.
                    || active.has_attribute(include_edit::compose::INCLUDED_TASK)
                    || active.has_attribute(include_edit::compose::INCLUDED_CODE)
            })
        {
            return;
        }
        heading_refresh_pending.set_value(false);
        included_changed.update(|value| *value += 1);
    };

    // Renders the current source into the preview. Given a line, the caret is
    // placed in the block that came from it — how the rich-text surface moves
    // the caret across a re-render.
    let rerender = move |focus_line: Option<usize>| {
        let src = source.get_untracked();
        let rich = mode.get_untracked() == Mode::Rich;
        let owner =
            if rich && composed.get_untracked() && local_filename.with_untracked(Option::is_none) {
                composition.get_value()
            } else {
                None
            };
        let preview = variant_overrides.with_untracked(|overrides| {
            let overrides = preview_variant::for_document(overrides, &src);
            if overrides.is_empty() {
                render::render_project(&src, rich, owner.as_ref())
            } else {
                render::render_with_variant(&src, rich, owner.as_ref(), &overrides)
            }
        });
        active_included_item.set(None);
        active_description_entry.set(None);
        active_included_code.set(false);
        active_included_paragraph.set(false);
        active_included_section.set(false);
        if table_range.get_untracked().is_some() {
            table_range.set(None);
        }
        included_targets.set_value(preview.owned.clone());

        // Cheap, and it picks up a theme the page changed since.
        carry_theme(frame);

        if let Some(content) = preview_content(frame) {
            // Opening an assembled project can take several include passes.
            // Wait for nested attributes before the browser starts fetching
            // media or exposes a partially assembled document for editing.
            if compose_on_open && !content.has_attribute("data-editor-rendered")
                && let Some(owner) = owner.as_ref()
                && owner.has_queued_includes()
                && let Some(ports) = resources.get_value()
            {
                content.set_inner_html(r#"<p role="status"></p>"#);
                if let Some(status) = content.first_element_child() {
                    status.set_text_content(Some(crate::i18n::action("Loading included content…")));
                }
                owner.load(
                    ports,
                    None,
                    move || local_filename.try_with_untracked(Option::is_none) == Some(true),
                    move || included_changed.update(|value| *value += 1),
                    || {},
                );
                return;
            }
            if let Some(document) = content.owner_document() {
                link_controls::hide(&document);
                let (themed, layout_css) = pdf_profile.with_value(|profile| {
                    if let Some(profile) = profile
                        .as_ref()
                        .filter(|profile| !profile.fixed_styles.is_empty())
                    {
                        return (profile.fixed_styles.clone(), String::new());
                    }
                    let settings = document_settings::read(&src);
                    templates.with_value(|templates| {
                        matching_template(&settings, templates)
                            .map(|index| {
                                let template = &templates[index];
                                let css = template.writer.as_ref().map(|layout| layout.canvas_styles()).unwrap_or_default();
                                (template.styles.clone(), css)
                            }).unwrap_or_default()
                    })
                });
                let styles = named_styles::with_standard_roles(themed);
                if let Err(error) = style::replace(
                    &document,
                    &format!("{}\n{layout_css}", named_styles::stylesheet(&styles)),
                    named_styles::STYLESHEET,
                ) {
                    web_sys::console::warn_1(&error);
                }
                active_styles.set(styles);
            }
            media_properties::set_canvas_media(
                &content, &preview.html, preview.images, preview.playback, assets_root.get_value().as_deref(), bind_media.get_value(),
            );

            if rich {
                wysiwyg::mark_editable(
                    &content,
                    &src,
                    &preview.paragraphs,
                    &preview.headings,
                    &preview.lists,
                    &preview.verbatim,
                );
                if let Some(owner) = owner.as_ref()
                    && let Some(ports) = resources.get_value()
                {
                    heading_refresh_pending.set_value(false);
                    if project_editing {
                        owner.decorate(&content, &preview.owned, included_edits, included_changed);
                    }
                    owner.load(
                        ports,
                        verify_topic,
                        move || local_filename.try_with_untracked(Option::is_none) == Some(true),
                        move || included_changed.update(|value| *value += 1),
                        move || {
                            heading_refresh_pending.set_value(true);
                            refresh_proved_headings();
                        },
                    );
                }
            }
            if !preview.include_targets.is_empty() {
                let project = local_filename
                    .with_untracked(Option::is_none)
                    .then(|| resources.get_value().zip(owner_path.get_value()))
                    .flatten();
                link_controls::mark_include_links(&content, rich, &preview.include_targets, |target| {
                    let (ports, owner) = project.as_ref()?;
                    ports.url(owner, target)
                });
            }
            preview.verbatim.decorate_line_formatting(&content);
            if rich {
                crate::passthrough_block::decorate(&content, &preview.passthroughs);
            }
            diagram_edit::decorate(
                &content,
                preview.diagrams,
                diagram_preview,
                graphviz_preview,
                rich,
            );
            let actions = if rich {
                if let Some(id) = &preview.contents_id {
                    link_controls::mark_contents(&content, id);
                    if preview.toc_title.is_some() {
                        mark_toc_title(&content, id);
                    }
                }
                let actions = link_controls::mark(&content, &preview.toc_entries, &preview.links);
                if project_composition
                    && local_filename.with_untracked(Option::is_none)
                    && let Some(owner) = owner_path.get_value()
                    && let Some(ports) = resources.get_value()
                {
                    link_controls::mark_project_references(&ports, &content, &owner, &actions);
                }
                link_controls::mark_inline_elements(&content);
                if mathematical_preview {
                    canvas_math.with_value(|renderer| renderer.decorate(&content, &src));
                }
                actions
            } else {
                Vec::new()
            };
            toc_title.set_value(preview.toc_title);
            has_placed_contents.set(preview.has_placed_contents);
            if rich && shows_outline {
                read_outline(&content);
            }
            link_actions.set(actions);
            rendered_link_targets.set_value(preview.reference_targets);
            preview_source.set_value(src);
            preview_mode.set_value(Some(mode.get_untracked()));
            media_properties::settle_project_icon_files(&content);
            let first_render = !content.has_attribute("data-editor-rendered");
            let _ = content.set_attribute("data-editor-rendered", "");
            // Give each project window its own document name once it has rendered.
            if project_composition && !workspace_available() && let Some(document) = window().document() {
                let name = local_filename.get_untracked().unwrap_or_else(|| original_filename.get_value());
                document.set_title(&format!("{name} — AsciiDoc Editor"));
            }

            if let Some(line) = focus_line {
                focus_block(frame, &content, line);
            } else if let Some(anchor) = initial_project_anchor.get_value()
                && let Some(target) = content.owner_document().and_then(|document| document.get_element_by_id(&anchor))
            {
                target.scroll_into_view();
                initial_project_anchor.set_value(None);
            } else if first_render
                && opens_new
                && rich
                && let Some(document) = content.owner_document()
            {
                // A new document opens in a tab of its own, ready for its
                // first paragraph, as New document does in place.
                source.with_untracked(|src| wysiwyg::focus_document_body(&document, src));
            }

            // An operation may have removed the block the caret was in. With
            // nothing focused, the context bar has no business still
            // describing it.
            let focused = preview_document(frame)
                .and_then(|document| document.active_element())
                .is_some_and(|element| element.has_attribute("data-edit-line"));

            if !focused {
                editing.set(None);
            }
        }

        warnings.set(preview.warnings);
    };

    Effect::new(move |_| {
        if included_changed.get() != 0
            && composed.get_untracked()
            && local_filename.with_untracked(Option::is_none)
        {
            rerender(None);
        }
    });

    if let Some(tab) = tab.get_value().filter(|_| writable_root) {
        tab.listen(move |path, previous, revision, text| {
            if local_filename.with_untracked(Option::is_some) { return; }
            let root = owner_path.with_value(|owner| owner.as_deref() == Some(path));
            if root {
                if project_revision.get_untracked().as_deref() != Some(previous)
                    || project_saving.get_untracked()
                    || saved_source.with_untracked(|saved| source.with_untracked(|src| saved.as_ref() != Some(src)))
                {
                    return;
                }
                line_endings.with_value(|layout| layout.replace(line_ends::Layout::read(text)));
                let next = line_ends::for_editor(text.to_owned());
                project_revision.set(Some(revision.to_owned()));
                saved_source.set(Some(next.clone()));
                settled.set(next.clone());
                source.set(next);
                editing.set(None);
            } else if !composition.with_value(|owner| owner.as_ref().is_some_and(|owner|
                owner.refresh_saved(path, previous, revision, text))) {
                return;
            }
            // Only snapshots belonging to the refreshed file are out of date.
            for history in [past, future] {
                history.update_value(|steps| steps.retain(|step| match step {
                    Step::Document { .. } => !root,
                    Step::Included(file) => file != path,
                }));
            }
            depth.set((past.with_value(Vec::len), future.with_value(Vec::len)));
            if root || composed.get_untracked() { rerender(None); }
        });
    }

    let commit_structure =
        move |previous: String, next: String, origin: Option<usize>, focus: Option<usize>| {
            if previous == next {
                return;
            }
            if let Some(handle) = render_timer.get_value() {
                handle.clear();
            }
            let before_typing = settled.get_untracked();
            if before_typing != previous {
                record_edit(before_typing, origin);
            }
            record_edit(previous, origin);
            settled.set(next.clone());
            source.set(next);
            rerender(focus);
        };

    // Toolbar mousedown leaves the canvas selection available to formatting commands.
    let apply_format = move |command: &'static str| {
        if let Some(document) = preview_document(frame) {
            if command == "removeFormat" {
                let current = source.get_untracked();
                if let Some((edited, first)) =
                    wysiwyg::clear_formatting_across_blocks(&document, &current)
                {
                    commit_structure(current, edited, Some(first), Some(first));
                } else {
                    wysiwyg::clear_formatting(&document, source);
                }
            } else {
                wysiwyg::format(&document, source, command);
            }
        }
    };

    // Undo and redo move a step between the two stacks, leaving `settled` in
    // step with the source so the move is not recorded as a change of its own.
    let travel = move |back: bool| {
        let current = source.get_untracked();
        let line = editing.get_untracked().map(|block| block.line);
        if settled.with_untracked(|previous| previous != &current) {
            if !back {
                return;
            }
            if let Some(handle) = render_timer.get_value() {
                handle.clear();
            }
            record_edit(settled.get_untracked(), line);
        }
        let (from, to) = if back { (past, future) } else { (future, past) };
        let Some(step) = from.try_update_value(Vec::pop).flatten() else {
            return;
        };

        let focus = match step {
            Step::Document { source: snapshot, line: focus } => {
                to.update_value(|steps| steps.push(Step::Document { source: current, line }));
                source.set(snapshot.clone());
                settled.set(snapshot);
                focus
            }
            Step::Included(owner) => {
                let Some(workspace) = composition.get_value().filter(|workspace| {
                    workspace.travel_owner(&owner, back, None).is_some()
                }) else {
                    from.update_value(|steps| steps.push(Step::Included(owner)));
                    notice.set(Some("The included document has changed. Its edit could not be restored.".into()));
                    return;
                };
                to.update_value(|steps| steps.push(Step::Included(owner)));
                included_edits.set(!workspace.pending_saves().is_empty());
                composed.set(true);
                None
            }
        };
        editing.set(None);
        depth.set((past.with_value(Vec::len), future.with_value(Vec::len)));
        rerender(focus);
    };
    let typing_pending =
        move || source.with(|current| settled.with(|previous| current != previous));

    let apply_level = move |level: Option<usize>| {
        if let Some(document) = preview_document(frame) {
            notice.set(wysiwyg::set_level(&document, source, level, &rerender).err());
        }
    };

    // Clicking the label a block already carries takes it off again.
    let apply_admonition = move |label: Option<&'static str>| {
        let label = match (label, editing.get_untracked().map(|block| block.kind)) {
            (Some(label), Some(wysiwyg::Kind::Admonition(current))) if current == label => None,
            (label, _) => label,
        };

        if let Some(document) = preview_document(frame) {
            wysiwyg::set_admonition(&document, source, label, &rerender);
        }
    };

    // The selection is taken now: filling in the panel moves focus out of the
    // document, and with it any idea of what was selected.
    let show_link_panel = move || {
        close_attributes();
        close_find();
        close_block_properties();
        link_source_at_open.set_value(source.get_untracked());
        local_link_targets.set(preview_content(frame).map_or_else(Vec::new, |content| {
            rendered_link_targets.with_value(|targets| targets.shown_in(&content))
        }));
        chosen_local_link.set(None);
        document_link.set(false);
        image_panel.set(false);
        insert_block_panel.set(false);
        close_table_properties();
        close_inline();
        notice.set(None);
        link_panel.set(true);
    };

    let open_link_panel = move || {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some((range, selected)) = wysiwyg::selection_range(&document) else {
            return;
        };

        link_action.set(None);
        editable_links.set(Vec::new());
        direct_link.set(false);
        chosen_link.set(None);
        link_selected.set(!selected.is_empty());
        link_range.set_value(Some(range));
        link_initial_text.set_value(selected.clone());
        link_text.set(selected);
        initial_generated_link_text.set_value(false);
        generated_link_text.set(false);
        reference_text_style.set(String::new());
        link_url.set(String::new());
        link_behavior.set(link_edit::LinkBehavior::default());
        show_link_panel();
    };

    let open_section_panel = move || {
        editable_links.set(Vec::new());
        direct_link.set(false);
        chosen_link.set(None);
        link_url.set(String::new());
        link_text.set(String::new());
        initial_generated_link_text.set_value(false);
        generated_link_text.set(false);
        reference_text_style.set(String::new());
        section_insertion.set(None);
        new_section_style.set(section_styles::SectionStyle::Normal);
        first_chapter.set(String::new());
        link_action.set(Some(link_controls::Action::AddSection));
        link_range.set_value(None);
        show_link_panel();
    };

    let open_section_at = move |line, placement| {
        let insertion = source.with_untracked(|src| section_edit::insertion_point(src, line, placement));
        match insertion {
            Ok(insertion) => {
                open_section_panel();
                if insertion.level == 0 {
                    new_section_style.set(section_styles::SectionStyle::BookPart);
                }
                section_insertion.set(Some((placement, insertion)));
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let choose_link = move |index: Option<usize>| {
        chosen_link.set(index);
        let control = index
            .and_then(|index| editable_links.with_untracked(|links| links.get(index).cloned()));
        if let Some(control) = control {
            link_url.set(control.action.target());
            link_initial_text.set_value(control.label.clone());
            link_text.set(control.label);
            let generated = matches!(&control.action,
                link_controls::Action::EditInline(edit) if edit.has_generated_label());
            initial_generated_link_text.set_value(generated);
            generated_link_text.set(generated);
            reference_text_style.set(match &control.action {
                link_controls::Action::EditInline(edit) => edit.reference_style(),
                _ => String::new(),
            });
            link_behavior.set(match &control.action {
                link_controls::Action::EditInline(edit) => edit.behavior().unwrap_or_default(),
                _ => link_edit::LinkBehavior::default(),
            });
            link_action.set(Some(control.action));
        } else {
            link_url.set(String::new());
            link_text.set(String::new());
            initial_generated_link_text.set_value(false);
            generated_link_text.set(false);
            reference_text_style.set(String::new());
            link_action.set(None);
        }
    };

    let open_existing_links = move |clicked: Option<usize>| {
        let mut selected = clicked.or_else(|| {
            preview_document(frame).and_then(|document| link_controls::selected(&document))
        });
        if !source.with_untracked(|src| preview_source.with_value(|shown| shown == src)) {
            // The held preview may be behind the source while the writer types.
            // Carry forward the selection only when the link is unambiguous.
            let previous = selected.and_then(|index| {
                link_actions.with_untracked(|links| {
                    let action = &links.get(index)?.action;
                    action.unique_match(links).map(|_| action.clone())
                })
            });
            rerender(None);
            selected = previous
                .and_then(|action| link_actions.with_untracked(|links| action.unique_match(links)));
        }
        let links = link_actions.get_untracked();
        if links.is_empty() {
            notice.set(Some(
                "There are no editable links in this document.".to_string(),
            ));
            return;
        }
        editable_links.set(links);
        direct_link.set(clicked.is_some() && selected.is_some());
        choose_link(selected);
        link_range.set_value(None);
        show_link_panel();
    };

    let close_link_panel = move || {
        link_panel.set(false);
        link_action.set(None);
        editable_links.set(Vec::new());
        direct_link.set(false);
        chosen_link.set(None);
        chosen_local_link.set(None);
        section_insertion.set(None);
        document_link.set(false);
        link_range.set_value(None);
        link_source_at_open.set_value(String::new());
        notice.set(None);
    };

    let open_document_panel = move |panel: DocumentPanel| {
        close_publishing();
        close_attributes();
        close_find();
        close_block_properties();
        let current = source.get_untracked();
        let check = settings_check.try_update_value(|current| {
            *current += 1;
            *current
        });
        settings_legacy.set(crate::legacy_title::Check::Regular);
        let possible_legacy_title =
            panel == DocumentPanel::Settings && crate::legacy_title::needs_check(&current);
        settings_possible_legacy_title.set(possible_legacy_title);
        if panel == DocumentPanel::Settings
            && (possible_legacy_title || crate::legacy_title::needs_section_check(&current))
        {
            let profile = pdf_profile
                .with_value(Clone::clone)
                .filter(|p| p.local_proofs);
            match (check, profile) {
                (Some(check), Some(profile)) => {
                    settings_legacy.set(crate::legacy_title::Check::Pending);
                    let filename = local_filename.get_untracked();
                    let file = profile.proof_file;
                    let draft = current.clone();
                    let publishing_text = file_text(draft.clone());
                    spawn_local(async move {
                        let result = pdf_preview::legacy_headings(
                            &publishing_text,
                            filename.as_deref(),
                            file.as_ref(),
                        )
                        .await;
                        if settings_check.try_get_value() == Some(check)
                            && source.try_with_untracked(|current| current == &draft) == Some(true)
                        {
                            settings_legacy
                                .set(result.unwrap_or_else(crate::legacy_title::Check::Blocked));
                        }
                    });
                }
                _ if possible_legacy_title => settings_legacy
                    .set(crate::legacy_title::Check::Blocked(
                    "Open this document with a local publishing profile to check its legacy title."
                        .to_string(),
                )),
                _ => {}
            }
        }
        let revision = match panel {
            DocumentPanel::New => document_settings::RevisionSettings::default(),
            DocumentPanel::Settings => document_settings::read_revision(&current),
        };
        let revision_label = match panel {
            DocumentPanel::New => document_settings::RevisionLabel::Default,
            DocumentPanel::Settings => document_settings::read_revision_label(&current),
        };
        let authors = if panel == DocumentPanel::Settings {
            document_settings::read_authors(&current)
        } else {
            Vec::new()
        };
        let (title, template, manual, contents, formatting, image_folder) = match panel {
            DocumentPanel::New => (
                String::new(),
                Some(0),
                false,
                false,
                document_settings::DocumentFormatting::default(),
                String::new(),
            ),
            DocumentPanel::Settings => {
                let settings = document_settings::read(&current);
                let template =
                    templates.with_value(|templates| matching_template(&settings, templates));
                let contents = settings.attributes.contains_key("toc");
                let manual = settings
                    .attributes
                    .get("doctype")
                    .is_some_and(|kind| kind == "manpage");
                let formatting = document_settings::DocumentFormatting::from_settings(&settings);
                let image_folder = settings.attributes.get("imagesdir").cloned().unwrap_or_default();
                (settings.title, template, manual, contents, formatting, image_folder)
            }
        };
        let mut parts = if panel == DocumentPanel::New {
            document_settings::TitleParts::default()
        } else {
            document_settings::read_title_parts(&current)
        };
        if parts.main.is_empty() && parts.subtitle.is_empty() {
            parts.main = title;
        }
        close_link_panel();
        image_panel.set(false);
        insert_block_panel.set(false);
        close_table_properties();
        close_inline();
        settings_manual_at_open.set(manual);
        settings_manual_page.set(if manual {
            document_settings::read_manual_page(&current)
        } else {
            document_settings::ManualPage::default()
        });
        settings_source.set_value(current);
        settings_initial_title.set_value(parts.clone());
        settings_title.set(parts.main);
        settings_subtitle.set(parts.subtitle);
        settings_authors.set(authors);
        settings_template.set(template);
        settings_contents.set(contents);
        settings_formatting.set(formatting);
        settings_image_folder.set(image_folder);
        settings_revision.set(revision);
        settings_revision_label.set(revision_label);
        settings_error.set(None);
        location_panel.set(false);
        location_named.set(false);
        location_folder.set(owner_folder());
        document_panel.set(Some(panel));
    };

    let close_document_panel = move || {
        customizing.set(false);
        close_publishing();
        document_panel.set(None);
        settings_error.set(None);
        settings_source.set_value(String::new());
        settings_check.update_value(|current| *current += 1);
    };

    let convert_legacy_headings = move || {
        let crate::legacy_title::Check::Ready(conversion) = settings_legacy.get_untracked() else {
            return;
        };
        let current = source.get_untracked();
        let converted = settings_source.with_value(|shown| {
            (shown == &current)
                .then(|| conversion.convert(&current))
                .flatten()
        });
        let Some(converted) = converted else {
            settings_error.set(Some(
                "The document changed. Close and reopen its settings.".into(),
            ));
            return;
        };
        close_document_panel();
        commit_structure(
            current,
            converted,
            conversion.headings.first().map(|heading| heading.line),
            None,
        );
        open_document_panel(DocumentPanel::Settings);
    };

    let apply_attribute = move |(action, name, value): (AttributeAction, String, String)| {
        let current = source.get_untracked();
        if !attributes_source.with_value(|original| original == &current) {
            return Err("The document changed. Close and reopen Document attributes.".into());
        }
        let change = match action {
            AttributeAction::Set => document_settings::AttributeChange::Set(&value),
            AttributeAction::Unset => document_settings::AttributeChange::Unset,
            AttributeAction::Remove => document_settings::AttributeChange::Clear,
        };
        let line = attributes_line.get_untracked();
        let (edited, focus, entries) = if let Some(line) = line {
            let overrides = variant_overrides
                .with_untracked(|overrides| preview_variant::for_document(overrides, &current));
            if !attributes_variant.with_value(|opened| opened == &overrides) {
                return Err("The preview variant changed. Reopen the paragraph's attributes.".into());
            }
            let options = preview_variant::configure(render::preview_options(), &overrides);
            let (edited, focus) = document_settings::change_paragraph_attribute(
                &current, line, &name, change, &options,
            )?;
            let entries = document_settings::list_paragraph_attributes(&edited, focus, &options)
                .ok_or("The selected paragraph changed. Reopen its attributes.")?;
            (edited, Some(focus), entries)
        } else {
            let edited = document_settings::change_attribute(&current, &name, change)?;
            let entries = document_settings::list_attributes(&edited);
            (edited, None, entries)
        };
        authored_attributes.set(entries);
        attributes_line.set(focus);
        attributes_source.set_value(edited.clone());
        commit_structure(current, edited, line, focus);
        Ok(())
    };

    let separate_tab = move || desktop && workspace_available() && (project_composition
        || local_filename.with_untracked(Option::is_some)
        || saved_source.with_untracked(|saved| source.with_untracked(|current| saved.as_ref() != Some(current))));
    let can_replace_document = move || {
        if included_saving.get_untracked() || project_saving.get_untracked() {
            notice.set(Some(
                "Wait for the project save to finish before changing documents.".into(),
            ));
            return false;
        }
        if included_edits.get_untracked() {
            notice.set(Some(
                "Save or undo the included edits before changing documents.".into(),
            ));
            return false;
        }
        true
    };
    let replace_document = move |text: String, filename: String, is_saved: bool| {
        variant_overrides.set(preview_variant::Overrides::new());
        // History belongs to the current document. An undo in the new draft
        // must never load the previous document under the new filename.
        past.update_value(Vec::clear);
        future.update_value(Vec::clear);
        depth.set((0, 0));
        editing.set(None);
        line_endings.with_value(|layout| {
            layout.replace(line_ends::Layout::read(&text));
        });
        let text = line_ends::for_editor(text);
        settled.set(text.clone());
        saved_source.set(is_saved.then(|| text.clone()));
        local_filename.set(Some(filename));
        source.set(text);
        rerender(None);
    };

    // The suggested file name follows the title until the writer changes it.
    Effect::new(move |_| {
        if can_create && document_panel.get() == Some(DocumentPanel::New) && !location_named.get() {
            let title = if settings_manual.get() {
                settings_manual_page.with(|manual| manual.command.clone())
            } else {
                settings_title.get()
            };
            location_name.set(draft_filename(&title));
        }
    });

    let open_location_panel = move || {
        close_publishing();
        close_attributes();
        close_find();
        close_block_properties();
        close_link_panel();
        image_panel.set(false);
        insert_block_panel.set(false);
        close_table_properties();
        close_inline();
        close_document_panel();
        location_name.set(local_filename.get_untracked().unwrap_or_default());
        location_folder.set(owner_folder());
        location_error.set(None);
        location_panel.set(true);
    };
    let close_location_panel = move || {
        location_panel.set(false);
        location_error.set(None);
    };
    location_input.on_load(|form| {
        if let Ok(Some(input)) = form.query_selector("input") {
            let _ = input.unchecked_into::<HtmlElement>().focus();
        }
    });
    // Saves a single file in the project, then goes on with the project's
    // own copy of it. That one has its includes, images and Save to project.
    let submit_location_panel = move || {
        if creating.get_untracked() { return; }
        let Some(owner) = owner_path.get_value() else { return };
        let text = source.get_untracked();
        let published = file_text(text.clone());
        let (folder, name) = (location_folder.get_untracked(), location_name.get_untracked());
        creating.set(true);
        location_error.set(None);
        spawn_local(async move {
            let result = create_document(resources, &owner, &folder, &name, &published).await;
            if creating.try_update(|creating| *creating = false).is_none() { return; }
            match result {
                Ok((_, url)) => {
                    saved_source.set(Some(text));
                    close_location_panel();
                    if !saved_as(bar, &url) && !open_document(&url) {
                        notice.set(Some("The document was saved, but it could not be opened. Open it from the project.".into()));
                    }
                }
                Err(message) => location_error.set(Some(message)),
            }
        });
    };

    // Ctrl+S or ⌘S does what the visible save button does. Without a project
    // it saves a copy.
    let save_shortcut = move |event: &KeyboardEvent| {
        if event.is_composing() || event.alt_key() || event.shift_key()
            || !(event.ctrl_key() || event.meta_key())
            || !event.key().eq_ignore_ascii_case("s")
        {
            return;
        }
        if untrack(project_file_open) {
            if included_edits.get_untracked() { save_included(); }
            if untrack(modified) { save_project(); }
        } else if untrack(loose_in_project) {
            if !location_panel.get_untracked() { open_location_panel(); }
        } else if toolbar.shows(Item::SaveAdoc) {
            download_copy();
        } else {
            return;
        }
        event.prevent_default();
    };
    let handles_save = desktop || project_editing;
    let save_listener = window_event_listener(leptos::ev::keydown, move |event| {
        // Every tab has an editor. Only the one on show saves.
        let Some(host) = bar.get_untracked().and_then(|bar| bar.closest(".asciidoc-editor").ok()?) else { return };
        let within = event.target().and_then(|target| target.dyn_into::<Node>().ok())
            .is_some_and(|target| host.contains(Some(&target)));
        if handles_save && !event.default_prevented()
            && (within || desktop && host.closest("[hidden]").is_ok_and(|hidden| hidden.is_none()))
        {
            save_shortcut(&event);
        }
    });
    on_cleanup(move || save_listener.remove());

    let submit_document_panel = move || {
        if customizing.get_untracked() || creating.get_untracked() { return; }
        let Some(panel) = document_panel.get_untracked() else {
            return;
        };
        if !settings_legacy.with_untracked(|check| {
            !check.requires_title_conversion(settings_possible_legacy_title.get_untracked())
        }) {
            return;
        }
        let current = source.get_untracked();
        if !settings_source.with_value(|shown| shown == &current) {
            settings_error.set(Some(
                "The document changed. Close and reopen its settings.".into(),
            ));
            return;
        }
        let manual = settings_manual
            .get_untracked()
            .then(|| settings_manual_page.get_untracked());
        let title = manual.as_ref().map_or_else(
            || settings_title.get_untracked(),
            |fields| fields.command.clone(),
        );
        let parts = document_settings::TitleParts {
            main: title.clone(),
            subtitle: settings_subtitle.get_untracked(),
        };
        let authors = settings_authors.get_untracked();
        let selected = settings_template.get_untracked();
        let (old_template, old_contents, old_formatting, old_image_folder) = if panel == DocumentPanel::Settings {
            let settings = document_settings::read(&current);
            (
                templates.with_value(|templates| matching_template(&settings, templates)),
                settings.attributes.contains_key("toc"),
                document_settings::DocumentFormatting::from_settings(&settings),
                settings.attributes.get("imagesdir").cloned().unwrap_or_default(),
            )
        } else {
            (
                None,
                false,
                document_settings::DocumentFormatting::default(),
                String::new(),
            )
        };
        let changed_template = selected
            .filter(|selected| Some(*selected) != old_template)
            .and_then(|selected| {
                templates.with_value(|templates| templates.get(selected).cloned())
            });
        if let Some(message) = changed_template
            .as_ref()
            .and_then(|template| template.diagnostic.as_deref())
        {
            settings_error.set(Some(format!(
                "Could not load this publishing template. {message}"
            )));
            return;
        }
        let mut attributes = Vec::new();
        if let Some(template) = changed_template.as_ref() {
            if let Some(doctype) = template.doctype.as_deref() {
                attributes.push(("doctype", Some(doctype)));
            }
            attributes.push(("pdf-theme", template.theme.as_deref()));
            attributes.push(("pdf-themesdir", template.themesdir.as_deref()));
        }
        let formatting = settings_formatting.get_untracked();
        if let Err(message) = formatting.validate(&old_formatting) {
            settings_error.set(Some(message));
            return;
        }
        attributes.extend(formatting.changes(
            &old_formatting,
            settings_contents.get_untracked(),
            old_contents,
        ));
        let image_folder = settings_image_folder.get_untracked();
        let image_folder = image_folder.trim();
        if image_folder != old_image_folder {
            attributes.push(("imagesdir", (!image_folder.is_empty()).then_some(image_folder)));
        }

        let revision = settings_revision.get_untracked();
        let revision_label = settings_revision_label.get_untracked();
        let label_changed = match panel {
            DocumentPanel::New => revision_label != document_settings::RevisionLabel::Default,
            DocumentPanel::Settings => {
                revision_label != document_settings::read_revision_label(&current)
            }
        };
        let apply_title_and_settings = |base: &str| {
            let clear_byline_first = parts.main.trim().is_empty()
                && parts.subtitle.trim().is_empty()
                && authors
                    .iter()
                    .all(|author| author.name.trim().is_empty() && author.email.trim().is_empty());
            let base = if clear_byline_first {
                document_settings::apply_authors(base, &authors)?
            } else {
                base.to_owned()
            };
            let titled = if let Some(fields) = manual.as_ref() {
                document_settings::apply_manual_page(&base, fields)?
            } else if settings_initial_title.with_value(|initial| initial == &parts) {
                base
            } else {
                document_settings::apply_title_parts(&base, &parts)?
            };
            let byline = document_settings::apply_authors(&titled, &authors)?;
            let existing = document_settings::read(&byline);
            let configured =
                document_settings::apply(&byline, &existing.title, &existing.author, &attributes)?;
            let configured =
                formatting.apply_heading_label_visibility(configured, &old_formatting)?;
            let revised = document_settings::apply_revision(&configured, &revision)?;
            if label_changed {
                document_settings::apply_revision_label(&revised, &revision_label)
            } else {
                Ok(revised)
            }
        };
        let edited = apply_title_and_settings(if panel == DocumentPanel::New {
            ""
        } else {
            &current
        });
        let edited = match edited {
            Ok(edited) => edited,
            Err(error) => {
                settings_error.set(Some(error));
                return;
            }
        };

        if panel == DocumentPanel::New && can_create {
            let Some(owner) = owner_path.get_value() else { return };
            let (folder, name) = (location_folder.get_untracked(), location_name.get_untracked());
            creating.set(true);
            settings_error.set(None);
            spawn_local(async move {
                let result = create_document(resources, &owner, &folder, &name, &edited).await;
                if creating.try_update(|creating| *creating = false).is_none() { return; }
                match result {
                    Ok((path, url)) => {
                        close_document_panel();
                        CREATED.set(Some(path));
                        if !open_document(&url) {
                            notice.set(Some("The document was saved, but it could not be opened. Open it from the project.".into()));
                        }
                    }
                    Err(message) => settings_error.set(Some(message)),
                }
            });
            return;
        }
        if panel == DocumentPanel::New && !separate_tab() && !can_replace_document() { return; }
        close_document_panel();
        match panel {
            DocumentPanel::New => {
                if separate_tab() {
                    open_file_tab(&draft_filename(&title), &edited, true);
                    return;
                }
                mode.set(Mode::Rich);
                replace_document(edited, draft_filename(&title), false);
                if let Some(document) = preview_document(frame) {
                    source.with_untracked(|src| wysiwyg::focus_document_body(&document, src));
                }
            }
            DocumentPanel::Settings if current != edited => {
                let focus = editing.get_untracked().map(|block| block.line);
                commit_structure(current, edited, focus, None);
            }
            DocumentPanel::Settings => {}
        }
    };

    let save_link = move || {
        if !source.with_untracked(|src| link_source_at_open.with_value(|original| original == src))
        {
            notice.set(Some(
                "The document changed. Close and reopen the link form.".to_string(),
            ));
            return;
        }
        let url = link_url.get_untracked();
        let text = link_text.get_untracked();
        let behavior = link_behavior.get_untracked();
        let style = new_section_style.get_untracked();
        if matches!(link_action.get_untracked(), Some(link_controls::Action::AddSection))
            && let Some((_, insertion)) = section_insertion.get_untracked()
        {
            let original = source.get_untracked();
            let first = first_chapter.get_untracked();
            let chapter = (style == section_styles::SectionStyle::BookPart).then_some(first.as_str());
            let anchor = url.trim().strip_prefix('#').unwrap_or(url.trim());
            match section_styles::create_section(&original, insertion.after_line, insertion.level,
                &text, style, chapter, anchor) {
                Ok((updated, line)) => {
                    let from = editing.get_untracked().map(|block| block.line);
                    close_link_panel();
                    commit_structure(original, updated, from, Some(line));
                }
                Err(message) => notice.set(Some(message)),
            }
            return;
        }
        if matches!(
            link_action.get_untracked(),
            Some(link_controls::Action::AddSection)
        ) && style != section_styles::SectionStyle::Normal
        {
            let original = source.get_untracked();
            let edit = if style == section_styles::SectionStyle::BookPart {
                section_styles::create_book_part(
                    &original,
                    original.lines().count(),
                    &text,
                    &first_chapter.get_untracked(),
                )
            } else {
                section_styles::append_special(&original, &text, style)
            };
            match edit {
                Ok((updated, line)) => {
                    close_link_panel();
                    commit_structure(original, updated, None, Some(line));
                }
                Err(message) => notice.set(Some(message)),
            }
            return;
        }
        if let Some(action) = link_action.get_untracked() {
            let changed_label = link_initial_text.with_value(|label| *label != text);
            let id = url.trim().strip_prefix('#').unwrap_or(url.trim());
            let edited = source.with_untracked(|src| match &action {
                link_controls::Action::EditInline(edit) => {
                    let initially_generated = initial_generated_link_text.get_value();
                    let generated = generated_link_text.get_untracked()
                        && edit.is_cross_reference() && url.trim().starts_with('#');
                    let label = if generated {
                        (!initially_generated).then_some("")
                    } else {
                        (changed_label || initially_generated).then_some(text.as_str())
                    };
                    if document_link.get_untracked() {
                        edit.write_to_project_document(src, url.trim(), label)
                    } else if generated {
                        edit.write_reference_style(src, url.trim(), label, &reference_text_style.get_untracked())
                    } else {
                        edit.write_with_behavior(src, url.trim(), label, &behavior)
                    }
                }
                link_controls::Action::EditSection(entry) => {
                    let title = if changed_label {
                        text.trim()
                    } else {
                        entry.title()
                    };
                    entry.write_link(src, title, id)
                }
                link_controls::Action::AddSection => toc::append_section(src, text.trim(), id),
            });
            let Some(edited) = edited else {
                let message = match action {
                    link_controls::Action::EditInline(_) => {
                        "This link could not be updated. Check its address and text, or close and reopen the form."
                    }
                    link_controls::Action::EditSection(_) => {
                        "Use a unique section address. An address that other links use cannot be changed here."
                    }
                    link_controls::Action::AddSection => {
                        "This section could not be added. Check its title and address."
                    }
                };
                notice.set(Some(message.to_string()));
                return;
            };
            if source.with_untracked(|src| *src != edited) {
                source.set(edited);
                rerender(None);
            }
            close_link_panel();
            return;
        }

        let (Some(document), Some(range)) = (preview_document(frame), link_range.get_value())
        else {
            return;
        };
        let formatted = if link_initial_text.with_value(|initial| initial == &text) {
            match wysiwyg::formatted_link_selection(&range) {
                Ok(selection) => selection,
                Err(message) => {
                    notice.set(Some(message.into()));
                    return;
                }
            }
        } else {
            None
        };
        let authored_label = formatted.as_ref().map(|selection| selection.label.as_str());

        let local_reference = chosen_local_link.with_untracked(|target| target.as_deref() == Some(url.as_str()));
        if document_link.get_untracked() || local_reference {
            let original = source.get_untracked();
            let generated = local_reference && generated_link_text.get_untracked();
            let reference = if document_link.get_untracked() {
                inline_authoring::document_cross_reference(&url, &text)
            } else {
                inline_authoring::InlineKind::CrossReference.build(
                    url.trim_start_matches('#'),
                    if generated { "" } else { &text },
                    "",
                )
            };
            let mut markup = match reference {
                Ok(markup) => markup,
                Err(message) => {
                    notice.set(Some(message.into()));
                    return;
                }
            };
            if generated {
                let style = reference_text_style.get_untracked();
                if matches!(style.as_str(), "basic" | "short" | "full") {
                    markup.source = format!("xref:{}[xrefstyle={style}]", url.trim_start_matches('#'));
                }
            } else if let Some(label) = authored_label {
                let label = link_edit::encode_formatted_label(label);
                if markup.source.starts_with("<<") {
                    if let Some((destination, _)) = markup.source.split_once(',') {
                        markup.source = format!("{destination},{label}>>");
                    }
                } else if let Some((destination, _)) = markup.source.split_once('[') {
                    markup.source = format!("{destination}[{label}]");
                }
            }
            let Some(line) = wysiwyg::insert_inline_markup(&document, source, &range, &markup)
            else {
                notice.set(Some(
                    "Choose a position within one editable heading, paragraph, list item, or cell."
                        .into(),
                ));
                return;
            };
            commit_structure(original, source.get_untracked(), Some(line), Some(line));
        } else if behavior != link_edit::LinkBehavior::default() {
            let original = source.get_untracked();
            let Some(markup) = behavior.new_link(url.trim(), text.trim(), authored_label) else {
                notice.set(Some("Check the link address, tooltip, and window name.".into()));
                return;
            };
            let Some(line) = wysiwyg::insert_inline_markup(&document, source, &range, &markup) else {
                notice.set(Some("Choose a position within one editable heading, paragraph, list item, or cell.".into()));
                return;
            };
            commit_structure(original, source.get_untracked(), Some(line), Some(line));
        } else {
            wysiwyg::insert_link(&document, source, &range, &url, &text, formatted, &rerender);
        }

        close_link_panel();
    };

    let remove_link = move || {
        let Some(link_controls::Action::EditInline(edit)) = link_action.get_untracked() else {
            return;
        };
        let original = source.get_untracked();
        let label = link_initial_text.get_value();
        let Some(updated) = edit.unlink(&original, &label) else {
            notice.set(Some(
                "This link could not be removed without changing its label or surrounding content."
                    .into(),
            ));
            return;
        };
        let line = edit.line();
        close_link_panel();
        commit_structure(original, updated, Some(line), Some(line));
    };

    let apply_title = move |add: bool| {
        if let Some(document) = preview_document(frame) {
            if add {
                wysiwyg::add_title(&document, source, &rerender);
            } else {
                wysiwyg::remove_title(&document, source, &rerender);
            }
        }
    };

    let apply_row = move |add: bool| {
        if let Some(document) = preview_document(frame) {
            wysiwyg::table_row(&document, source, add, &rerender);
        }
    };

    let close_image_panel = move || {
        image_panel.set(false);
        image_browsing.set(false);
        image_request.update_value(|request| *request += 1);
        image_loading.set(false);
        image_saving.set(false);
        image_folder.set(None);
        image_embed.set(false);
        image_error.set(None);
        image_move_error.set(None);
        image_keep_caption.set(false);
        image_text_destinations.set(Vec::new());
        image_picking_caret.set(false);
        image_file.set(None);
        image_position.set(None);
        image_list.set(None);
        if image_callout.get_untracked().is_some() {
            image_callout.set(None);
            callout_panel.set(None);
            callout_origin.set_value(None);
        }
        editing_image.set(None);
        image_url.set(String::new());
        image_alt.set(String::new());
        image_anchor.set(None);
        image_layout.set(source::ImageLayout::default());
        image_svg.set(media_properties::SvgProperties::default());
        image_svg_initial.set_value(media_properties::SvgProperties::default());
    };

    let cancel_image_panel = move || {
        let line = image_origin
            .with_value(|opened| source.with_untracked(|current| current == opened))
            .then(|| {
                editing_image
                    .get_untracked()
                    .or_else(|| image_position.get_untracked().map(|(line, _, _)| line))
            })
            .flatten();
        close_image_panel();
        if let Some(line) = line
            && let Some(content) = preview_content(frame)
        {
            focus_block(frame, &content, line);
        }
    };

    let close_project_image_chooser = move |()| {
        image_browsing.set(false);
        if let Some(button) = browse_project_image.get_untracked() {
            let _ = button.focus();
        }
    };

    let dismiss_image_on_escape = move |event: &KeyboardEvent| -> bool {
        if event.key() != "Escape" || event.is_composing() || !image_panel.get_untracked() {
            return false;
        }
        event.prevent_default();
        if image_browsing.get_untracked() {
            close_project_image_chooser(());
        } else {
            cancel_image_panel();
        }
        true
    };

    // The form is in the host document and the image is in a separate
    // browsing context. Escape should dismiss the form from either one.
    let image_escape_listener = window_event_listener(leptos::ev::keydown, move |event| {
        let host = frame
            .get_untracked()
            .and_then(|frame| frame.closest(".asciidoc-editor").ok()?);
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<Node>().ok());
        if let (Some(host), Some(target)) = (host, target)
            && host.contains(Some(&target))
        {
            dismiss_image_on_escape(&event);
        }
    });
    on_cleanup(move || image_escape_listener.remove());

    let attachment_owner = |document: &Document, source: &str| {
        wysiwyg::selected_list_item(document).or_else(|| {
            let active = document.active_element()?;
            let entry = wysiwyg::description_entry_selection(&active)?;
            list_edit::definition_owner(source, entry)
        })
    };

    let show_image_panel = move |attach_to_list: bool, position: Option<wysiwyg::ImagePlacement>| {
        close_attributes();
        close_find();
        close_block_properties();
        let current = source.get_untracked();
        let document = preview_document(frame);
        let list = if attach_to_list {
            let Some(list) = document.as_ref().and_then(|doc| attachment_owner(doc, &current)) else {
                notice.set(Some("Choose a list item or definition for the image.".into()));
                return;
            };
            Some(list)
        } else {
            None
        };
        close_image_panel();
        close_link_panel();
        close_document_panel();
        location_panel.set(false);
        insert_block_panel.set(false);
        close_table_properties();
        close_inline();
        image_position.set(position);
        image_list.set(list);
        image_origin.set_value(current);
        image_panel.set(true);
    };
    let open_image_panel = move |attach_to_list: bool| {
        let position = preview_document(frame).and_then(|document| {
            source.with_untracked(|src| wysiwyg::image_insertion_point(&document, src))
        });
        show_image_panel(attach_to_list, position);
    };

    let resolve_project_asset = move |current: &str, probe: &str, probe_name: &str, file: &str| {
        let owner = project_image_owner
            .get_untracked()
            .ok_or("The project asset folder is unavailable.")?;
        let workspace = composed.get_untracked().then(|| composition.get_value()).flatten();
        let overrides = variant_overrides
            .with_untracked(|overrides| preview_variant::for_document(overrides, current));
        project_images::target(probe, probe_name, &owner, file, workspace.as_ref(), &overrides)
    };

    // The document with a placeholder image where the panel's image goes. It
    // shows which images directory applies there.
    let image_probe = move || {
        let current = source.get_untracked();
            if !image_origin.with_value(|opened| opened == &current) {
                return Err("The document changed. Reopen the image controls to choose its position again.".into());
            }
            let probe_name = project_images::probe_name(&current);
            let markup = source::image_macro(&probe_name, "");
            let probe = if let Some(line) = editing_image.get_untracked() {
                let layout = source::image_layout(&current, line)
                    .ok_or("The current image could not be located.")?;
                let (_, alt) = current.lines().nth(line - 1).and_then(source::image_parts)
                    .ok_or("The current image could not be located.")?;
                source::update_image_layout(&current, line, &probe_name, &alt, &layout)?.0
            } else if let Some(number) = image_callout.get_untracked() {
                let target = callout_panel
                    .with_untracked(|panel| panel.as_ref().map(|(target, _)| *target))
                    .ok_or("Select a callout first.")?;
                callout_edit::apply(
                    &current,
                    target,
                    callout_edit::Action::Attach { number, block: markup },
                )?.source
            } else if let Some(selection) = image_list.get_untracked() {
                list_edit::insert_block(&current, &selection, &markup)?.source
            } else {
                let end = image_position.get_untracked().map(|(_, end, _)| end);
                let (insert_at, _) = project_images::insertion_point(&current, end);
                source::insert_block(&current, insert_at, &markup)
            };
            Ok::<_, String>((current, probe, probe_name))
    };

    let select_project_image = move |file: String| {
        close_project_image_chooser(());
        let result = image_probe().and_then(|(current, probe, probe_name)| {
            resolve_project_asset(&current, &probe, &probe_name, &file)
        });
        match result {
            Ok(target) => {
                image_request.update_value(|request| *request += 1);
                image_loading.set(false);
                image_file.set(None);
                image_url.set(target);
                image_error.set(None);
            }
            Err(message) => image_error.set(Some(message)),
        }
    };

    let close_insert_block = move || {
        insert_block_panel.set(false);
        insert_block_position.set(None);
        insert_block_origin.set_value(String::new());
        insert_block_owner.set(None);
        insert_block_list.set(None);
        insert_block_cell.set(None);
    };

    let open_insert_block = move |target: InsertBlockTarget| {
        close_attributes();
        close_find();
        close_block_properties();
        let previous = source.get_untracked();
        let document = preview_document(frame);
        let included = if target == InsertBlockTarget::Document
            && let Some(active) = document.as_ref().and_then(Document::active_element)
            && (active.has_attribute("data-included-text")
                || active.has_attribute(include_edit::compose::INCLUDED_CODE))
        {
            let Some(workspace) = composition.get_value() else {
                return;
            };
            match included_targets
                .with_value(|targets| workspace.focused_body_paragraph(targets, &active))
            {
                Ok(included) => Some(included),
                Err(error) => {
                    notice.set(Some(error));
                    return;
                }
            }
        } else {
            None
        };
        let list = if target == InsertBlockTarget::ListItem {
            let Some(list) = document.as_ref().and_then(|doc| attachment_owner(doc, &previous)) else {
                notice.set(Some("Choose a list item or definition for the new block.".into()));
                return;
            };
            Some(list)
        } else {
            None
        };
        let cell = if target == InsertBlockTarget::TableCell {
            let Some((line, row, cell)) = document.as_ref().and_then(wysiwyg::table_selection)
            else {
                return;
            };
            let Some(mode) = table_structure::cell_block_insertion_mode(&previous, line, row, cell)
            else {
                return;
            };
            Some((line, row, cell, mode))
        } else {
            None
        };
        let position = if included.is_none() {
            document.and_then(|document| wysiwyg::image_insertion_point(&document, &previous))
        } else {
            None
        };
        close_document_panel();
        close_link_panel();
        close_image_panel();
        close_table_properties();
        close_inline();
        insert_block_position.set(position);
        insert_block_owner.set(included);
        insert_block_list.set(list);
        insert_block_cell.set(cell);
        insert_block_origin.set_value(previous);
        insert_block_panel.set(true);
    };

    let open_table_properties = move |line: usize| {
        close_attributes();
        close_find();
        close_block_properties();
        let current = source.get_untracked();
        let Some(properties) = table_edit::read(&current, line) else {
            notice.set(Some(
                "This table uses properties the editor could not read safely.".into(),
            ));
            return;
        };
        close_document_panel();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_inline();
        close_table_properties();
        table_origin.set_value(Some((current, line)));
        table_properties.set(Some(RwSignal::new(properties)));
    };

    let apply_table_properties = move |properties: table_edit::TableProperties| {
        let Some((original, line)) = table_origin.get_value() else {
            return Err("Select a table first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the table properties.".into());
        }
        let (edited, updated_line) = table_edit::apply(&original, line, &properties)?;
        commit_structure(
            original,
            edited,
            editing.get_untracked().map(|block| block.line),
            None,
        );
        if let Some(document) = preview_document(frame) {
            wysiwyg::focus_table(&document, updated_line);
        }
        Ok(())
    };

    let open_cell_properties = move || {
        let Some((line, row, cell)) =
            preview_document(frame).and_then(|document| wysiwyg::table_selection(&document))
        else {
            return;
        };
        let current = source.get_untracked();
        let Some(properties) = table_structure::read_cell_format(&current, line, row, cell) else {
            notice.set(Some(
                "This cell's formatting could not be read safely.".into(),
            ));
            return;
        };
        close_attributes();
        close_find();
        close_block_properties();
        close_document_panel();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_inline();
        close_table_properties();
        cell_origin.set_value(Some((current, line, row, cell)));
        cell_properties.set(Some(properties));
    };

    let apply_cell_properties = move |properties: table_structure::CellFormatting| {
        let Some((original, line, row, cell)) = cell_origin.get_value() else {
            return Err("Select a table cell first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The table changed. Close and reopen Cell properties.".into());
        }
        let (updated, row, cell) =
            table_structure::apply_cell_format(&original, line, row, cell, &properties)?;
        commit_structure(original, updated, Some(line), None);
        if let Some(document) = preview_document(frame) {
            wysiwyg::focus_table_selection(&document, line, row, cell);
        }
        Ok(())
    };

    let select_table_cells = move |selected: table_structure::TableRange| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        if table_range.get_untracked().is_some() {
            if let Some(content) = preview_content(frame) {
                wysiwyg::clear_table_range(&content, table_range);
            }
            return;
        }
        let started = source
            .with_untracked(|src| wysiwyg::set_table_range(&document, src, selected, table_range));
        if started.is_some() {
            wysiwyg::focus_table_selection(
                &document,
                selected.line,
                selected.anchor.0,
                selected.anchor.1,
            );
        }
    };

    let edit_selected_table_cells = move |action| {
        let Some((document, selected)) = preview_document(frame).zip(table_range.get_untracked())
        else {
            return;
        };
        wysiwyg::edit_selected_table_cells(
            &document,
            source,
            selected,
            action,
            &commit_structure,
            notice,
        );
    };

    let change_cell_block = move |(line, row, cell), index, action| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let previous = source.get_untracked();
        match table_structure::edit_cell_block(&previous, line, row, cell, index, action) {
            Ok(updated) => {
                notice.set(None);
                commit_structure(previous, updated, Some(line), None);
                wysiwyg::focus_table_selection(&document, line, row, cell);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let convert_data_table = move || {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some((line, row, cell)) = wysiwyg::table_selection(&document) else {
            return;
        };
        let previous = source.get_untracked();
        match table_structure::convert_data_table(&previous, line) {
            Ok(updated) => {
                notice.set(None);
                commit_structure(previous, updated, Some(line), None);
                wysiwyg::focus_table_selection(&document, line, row, cell);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let make_repeated_cells_independent = move || {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some((line, row, cell)) = wysiwyg::table_selection(&document) else {
            return;
        };
        let previous = source.get_untracked();
        if let Some(updated) = table_structure::make_repeated_cells_independent(&previous, line) {
            notice.set(None);
            commit_structure(previous, updated, Some(line), None);
            wysiwyg::focus_table_selection(&document, line, row, cell);
        }
    };

    let complete_final_data_row = move || {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some(line) = wysiwyg::table_source_line(&document) else {
            return;
        };
        let previous = source.get_untracked();
        match table_structure::complete_final_data_row(&previous, line) {
            Ok((updated, row)) => {
                notice.set(None);
                commit_structure(previous, updated, Some(line), None);
                wysiwyg::focus_table_selection(&document, line, row, 0);
            }
            Err(error) => notice.set(Some(error.into())),
        }
    };

    let show_inline = move |range: web_sys::Range,
                            initial: Option<inline_authoring::InlineFields>,
                            old: Option<String>,
                            selected: String| {
        close_attributes();
        close_find();
        close_block_properties();
        close_document_panel();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        let current = source.get_untracked();
        let image = old
            .as_deref()
            .and_then(|raw| {
                inline_image::read_selected(raw, &current, wysiwyg::inline_macro_lines(&range), || {
                    wysiwyg::inline_macro_occurrence(&range, raw)
                })
            })
            .unwrap_or_default();
        let figure_placement = initial
            .as_ref()
            .filter(|fields| fields.kind == inline_authoring::InlineKind::Image)
            .and_then(|_| {
                let old = old.as_deref()?;
                Some(wysiwyg::inline_image_position(&range, old)?.figure_placement(&current, old))
            });
        inline_target.set_value(Some((current, old, range)));
        inline_panel.set(Some((initial, image, selected, figure_placement)));
    };

    let open_attributes = move |line: Option<usize>| {
        close_find();
        close_block_properties();
        close_document_panel();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        let current = source.get_untracked();
        let overrides = variant_overrides
            .with_untracked(|overrides| preview_variant::for_document(overrides, &current));
        let entries = if let Some(line) = line {
            let options = preview_variant::configure(render::preview_options(), &overrides);
            let Some(entries) = document_settings::list_paragraph_attributes(&current, line, &options) else {
                notice.set(Some(
                    "Choose an ordinary paragraph in the current document.".into(),
                ));
                return;
            };
            entries
        } else {
            document_settings::list_attributes(&current)
        };
        authored_attributes.set(entries);
        attributes_line.set(line);
        attributes_source.set_value(current);
        attributes_variant.set_value(overrides);
        attributes_open.set(true);
    };

    let open_find = move || {
        let selected =
            preview_document(frame).and_then(|document| find_text::SearchScope::capture(&document));
        close_document_panel();
        close_block_properties();
        close_attributes();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_find();
        rerender(None);
        find_selection.set_value(selected);
        find_source.set_value(source.get_untracked());
        find_open.set(true);
    };

    let find_range = move |document: &Document, selected: bool| {
        if !selected {
            return Ok(None);
        }
        find_selection
            .with_value(|selection| {
                selection
                    .as_ref()
                    .and_then(|selection| selection.range(document))
            })
            .map(Some)
            .ok_or("The selected text changed. Close Find and select the text again.")
    };

    let search_document = move |(query, case, backwards, selected): (String, bool, bool, bool)| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let current = source.get_untracked();
        if find_source.with_value(|shown| shown != &current) {
            rerender(None);
            find_hit.set_value(None);
            find_source.set_value(current);
        }
        let scope = match find_range(&document, selected) {
            Ok(scope) => scope,
            Err(message) => {
                find_hit.set_value(None);
                find_result.set(None);
                find_message.set(Some(message.into()));
                return;
            }
        };
        let hit = find_hit.with_value(|previous| {
            find_text::find(
                &document,
                &query,
                case,
                backwards,
                previous.as_ref(),
                scope.as_ref(),
            )
        });
        find_message.set(None);
        if let Some(hit) = &hit {
            find_text::show(&document, hit);
        }
        find_result.set(
            hit.as_ref()
                .map(|hit| (hit.position, hit.count, hit.is_editable())),
        );
        find_hit.set_value(hit);
    };

    let replace_document_match = move |replacement: String| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some(hit) = find_hit.get_value() else {
            return;
        };
        let previous = source.get_untracked();
        if find_source.with_value(|shown| shown != &previous) {
            find_message.set(Some(
                "The document changed. Find the match again before replacing it.".into(),
            ));
            return;
        }
        match find_text::replace(&document, source, &hit, &replacement) {
            Ok(line) => {
                let next = source.get_untracked();
                find_source.set_value(next.clone());
                commit_structure(previous, next, Some(line), Some(line));
                find_result.set(None);
                find_message.set(Some("Replaced one match.".into()));
            }
            Err(message) => find_message.set(Some(message.into())),
        };
    };

    let replace_document_matches =
        move |(query, case, replacement, selected): (String, bool, String, bool)| {
            let Some(document) = preview_document(frame) else {
                return;
            };
            let previous = source.get_untracked();
            if find_source.with_value(|shown| shown != &previous) {
                rerender(None);
                find_hit.set_value(None);
                find_source.set_value(previous.clone());
            }
            let scope = match find_range(&document, selected) {
                Ok(scope) => scope,
                Err(message) => {
                    find_message.set(Some(message.into()));
                    return;
                }
            };
            match find_text::replace_all(
                &document,
                source,
                &query,
                case,
                &replacement,
                scope.as_ref(),
            ) {
                Ok((count, line)) => {
                    let next = source.get_untracked();
                    find_source.set_value(next.clone());
                    commit_structure(previous, next, line, line);
                    find_result.set(None);
                    find_hit.set_value(None);
                    let message = match count {
                        0 => "No editable matches changed.".into(),
                        1 => "Replaced one match.".into(),
                        _ => format!("Replaced {count} matches."),
                    };
                    find_message.set(Some(message));
                }
                Err(message) => find_message.set(Some(message.into())),
            };
        };

    let open_block_properties = move |line: usize| {
        let current = source.get_untracked();
        let properties = match block_properties::read(&current, line) {
            Ok(properties) => properties,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        block_origin.set_value(Some((current, line)));
        block_panel.set(Some(RwSignal::new(properties)));
    };

    let apply_block_properties = move |properties: block_properties::BlockProperties| {
        let Some((original, line)) = block_origin.get_value() else {
            return Err("Select a block first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the block properties.".into());
        }
        let edit = block_properties::apply(&original, line, &properties)?;
        commit_structure(original, edit.source, Some(line), edit.focus_line);
        Ok(())
    };

    let open_callouts = move || {
        let Some(document) = preview_document(frame) else {
            notice.set(Some("Place the caret on a code line first.".into()));
            return;
        };
        let (target, items, current, included) = if let Some(active) = document
            .active_element()
            .filter(|active| active.has_attribute(include_edit::compose::INCLUDED_CODE))
        {
            let Some(workspace) = composition.get_value() else {
                return;
            };
            match included_targets
                .with_value(|targets| workspace.focused_callout_owner(targets, &active))
            {
                Ok(selection) => (
                    selection.target,
                    selection.items,
                    selection.source,
                    Some(selection.location),
                ),
                Err(error) => {
                    notice.set(Some(error));
                    return;
                }
            }
        } else {
            let Some(target) = verbatim_edit::selected_line(&document) else {
                notice.set(Some("Place the caret on a code line first.".into()));
                return;
            };
            let current = source.get_untracked();
            match callout_edit::read(&current, target) {
                Ok(items) => (target, items, current, None),
                Err(error) => {
                    notice.set(Some(error));
                    return;
                }
            }
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        callout_origin.set_value(Some((current, included)));
        callout_panel.set(Some((target, items)));
    };

    let open_callout_image = move |number: u32| {
        close_image_panel();
        image_origin.set_value(source.get_untracked());
        image_callout.set(Some(number));
        image_panel.set(true);
    };

    let apply_callout = move |action: callout_edit::Action| {
        let Some(target) =
            callout_panel.with_untracked(|panel| panel.as_ref().map(|(target, _)| *target))
        else {
            return Err("Select a line in a code listing first.".into());
        };
        let Some((original, included)) = callout_origin.get_value() else {
            return Err("Select a line in a code listing first.".into());
        };
        if included.is_none() && source.with_untracked(|current| current != &original) {
            return Err("The listing changed. Close and reopen Code callouts.".into());
        }
        let edit = callout_edit::apply(&original, target, action)?;
        if let Some(location) = included {
            let workspace = composition
                .get_value()
                .ok_or("The included file is unavailable.")?;
            let changed = edit.source != original;
            workspace.edit_callouts(&location, &original, edit.source)?;
            close_block_properties();
            if changed {
                included_edits.set(!workspace.pending_saves().is_empty());
                included_changed.update(|value| *value += 1);
            }
            return Ok(());
        }
        commit_structure(
            original,
            edit.source,
            Some(target.block.start),
            Some(edit.focus_line),
        );
        Ok(())
    };

    let open_description_term = move |line: usize| {
        let current = source.get_untracked();
        let term = match list_edit::read_description_term(&current, line) {
            Ok(term) => term,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        if let Some(document) = preview_document(frame)
            && wysiwyg::focus_description_term(&document, line)
        {
            term_origin.set_value(None);
            term_panel.set(None);
            return;
        }
        term_origin.set_value(Some((current, line)));
        term_panel.set(Some(term));
    };

    let apply_description_term = move |term: String| {
        let Some((original, line)) = term_origin.get_value() else {
            return Err("Choose a description term first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The list changed. Close and reopen the term editor.".into());
        }
        let edit = list_edit::update_description_term(&original, line, &term)?;
        commit_structure(original, edit.source, Some(line), None);
        if let Some(content) = preview_content(frame)
            && let Ok(Some(term)) =
                content.query_selector(&format!("[data-edit-description-term=\"{line}\"]"))
        {
            let _ = term.unchecked_ref::<HtmlElement>().focus();
        }
        Ok(())
    };

    let open_description_layout = move |line: usize| {
        let current = source.get_untracked();
        let layout = match list_edit::read_description_layout(&current, line) {
            Ok(layout) => layout,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        description_origin.set_value(Some((current, line)));
        description_layout.set(Some(layout));
    };

    let apply_description_layout = move |layout: list_edit::DescriptionSettings| {
        let Some((original, line)) = description_origin.get_value() else {
            return Err("Choose a description list first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The list changed. Close and reopen its layout settings.".into());
        }
        let edit = list_edit::apply_description_layout(&original, line, layout)?;
        commit_structure(original, edit.source, Some(line), None);
        if let Some(line) = edit.focus_line
            && let Some(content) = preview_content(frame)
            && let Ok(Some(list)) =
                content.query_selector(&format!("[data-edit-description-layout=\"{line}\"]"))
        {
            let _ = list.unchecked_ref::<HtmlElement>().focus();
        }
        Ok(())
    };

    let edit_description_entry =
        move |selection: list_edit::DescriptionSelection, action: list_edit::DescriptionAction| {
            let original = source.get_untracked();
            let edit = list_edit::edit_description_entry(&original, selection, action)?;
            notice.set(None);
            close_block_properties();
            commit_structure(
                original,
                edit.source,
                Some(selection.term_line),
                edit.focus_line,
            );
            if let Some(line) = edit.focus_line
                && let Some(document) = preview_document(frame)
            {
                wysiwyg::focus_description_entry(&document, line);
            }
            Ok::<(), String>(())
        };

    let open_description_entry = move |selection, placement| {
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        description_entry_panel.set(Some((source.get_untracked(), selection, placement)));
    };

    let insert_description_entry = move |(term, definition)| {
        let Some((original, selection, placement)) = description_entry_panel.get_untracked() else {
            return Err("Select a description entry first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The list changed. Select the entry again.".into());
        }
        edit_description_entry(
            selection,
            list_edit::DescriptionAction::Insert {
                placement,
                term,
                definition,
            },
        )
    };

    let open_section_style = move |line: usize| {
        let current = source.get_untracked();
        let Some(settings) = section_styles::read(&current, line) else {
            return;
        };
        let choices = section_styles::available_styles(&current, line);
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        style_origin.set_value(Some((current, line)));
        style_panel.set(Some((
            settings.style,
            choices,
            settings.keep_with_next,
            settings.outline_depth,
            settings.hide_in_pdf,
        )));
    };

    let apply_section_style = move |(label, keep_with_next, outline_depth, hide_in_pdf): (
        String,
        Option<bool>,
        Option<String>,
        Option<bool>,
    )| {
        let style = section_styles::SectionStyle::ALL
            .into_iter()
            .find(|style| style.label() == label)
            .ok_or("Choose a section style.")?;
        let Some((original, line)) = style_origin.get_value() else {
            return Err("Choose a heading first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The section changed. Close and reopen Section properties.".into());
        }
        let (mut updated, mut focus) = section_styles::apply(&original, line, style)?;
        if let Some(keep) = keep_with_next {
            (updated, focus) = section_styles::set_keep_with_next(&updated, focus, keep)?;
        }
        if let Some(depth) = outline_depth {
            (updated, focus) = section_styles::set_outline_depth(&updated, focus, &depth)?;
        }
        if let Some(hidden) = hide_in_pdf {
            (updated, focus) = section_styles::set_hide_in_pdf(&updated, focus, hidden)?;
        }
        commit_structure(original, updated, Some(line), Some(focus));
        Ok(())
    };

    let open_container_style = move |line: usize, child_line: usize| {
        let current = source.get_untracked();
        let Some(settings) = container_styles::read(&current, line) else {
            return;
        };
        let choices = container_styles::available_styles(&current, line);
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        container_origin.set_value(Some((current, line, child_line)));
        container_panel.set(Some((settings.style, choices)));
    };

    let open_publishing = move |artwork_focus: Option<usize>| {
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        let current = source.get_untracked();
        let running_fields = pdf_profile.with_value(|profile| {
            if let Some(fields) = profile
                .as_ref()
                .map(|profile| &profile.fixed_running_fields)
                && !fields.is_empty()
            {
                return fields.clone();
            }
            let settings = document_settings::read(&current);
            templates.with_value(|templates| {
                matching_template(&settings, templates)
                    .map_or_else(Vec::new, |index| templates[index].running_fields.clone())
            })
        });
        publishing_artwork_focus.set_value(artwork_focus);
        publishing_panel.set(Some(publishing_layout::read_with_running_fields(
            &current,
            &running_fields,
        )));
        publishing_origin.set_value(Some(current));
    };

    let apply_publishing = move |layout: publishing_layout::PublishingLayout| {
        let Some(original) = publishing_origin.get_value() else {
            return Err("Open PDF publishing layout first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen PDF publishing layout.".into());
        }
        let updated = publishing_layout::apply(&original, &layout)?;
        commit_structure(original, updated, None, None);
        Ok(())
    };

    let apply_container_style = move |label: String| {
        let Some((original, line, child_line)) = container_origin.get_value() else {
            return Err("Choose a container first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The container changed. Close and reopen Container style.".into());
        }
        let style = container_panel
            .with_untracked(|panel| {
                panel.as_ref().and_then(|(_, styles)| {
                    styles.iter().copied().find(|style| style.label() == label)
                })
            })
            .ok_or("Choose a container style.")?;
        let (updated, focus) =
            container_styles::apply_with_focus(&original, line, style, Some(child_line))?;
        commit_structure(original, updated, Some(child_line), Some(focus));
        Ok(())
    };

    let open_paragraph_style = move |line: usize| {
        let current = source.get_untracked();
        let Ok(properties) = paragraph_style::read(&current, line) else {
            return;
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        paragraph_origin.set_value(Some((current, line)));
        paragraph_panel.set(Some(properties));
    };

    let apply_paragraph_style = move |properties: paragraph_style::Properties| {
        let Some((original, line)) = paragraph_origin.get_value() else {
            return Err("Choose a paragraph first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The paragraph changed. Close and reopen Paragraph properties.".into());
        }
        let (updated, focus) = paragraph_style::apply(&original, line, &properties)?;
        commit_structure(original, updated, Some(line), Some(focus));
        Ok(())
    };

    let prepare_block_panel = move || {
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
    };

    let open_review_comments = move || {
        let document = preview_document(frame);
        let included_focus = document
            .as_ref()
            .and_then(|document| document.active_element())
            .filter(|active| active.has_attribute("data-included-text"));
        let (current, focus, placement, file, included) = if let Some(active) = included_focus {
            let owner = composition.get_value().and_then(|workspace| {
                included_targets
                    .with_value(|targets| workspace.focused_paragraph_owner(targets, &active))
            });
            let Some((location, current)) = owner else {
                notice.set(Some("Place the caret in an editable paragraph of the included file to review its notes.".into()));
                return;
            };
            let (file, line, end) = location.comment_position();
            let placement = comment_edit::nested_placement(&current, line).or(Some((
                comment_edit::Placement::After(end),
                "After the paragraph in this file",
            )));
            (
                current,
                Some(line),
                placement,
                Some(file.to_owned()),
                Some(location),
            )
        } else {
            let current = source.get_untracked();
            let focus = editing.get_untracked().map(|block| block.line);
            let placement = document
                .as_ref()
                .and_then(wysiwyg::selected_list_item)
                .and_then(|selection| list_edit::selected_item_text(&current, &selection))
                .map(|(line, count)| (
                    comment_edit::Placement::AfterListText(line + count - 1),
                    "After this list item’s text",
                ))
                .or_else(|| focus.and_then(|line| comment_edit::nested_placement(&current, line)))
                .or_else(|| {
                    document
                        .and_then(|document| wysiwyg::image_insertion_point(&document, &current))
                        .map(|(_, end, label)| (comment_edit::Placement::After(end), label))
                });
            (current, focus, placement, None, None)
        };
        let comments = comment_edit::read(&current);
        let before = focus
            .filter(|_| matches!(placement, Some((comment_edit::Placement::After(_), _))))
            .and_then(|line| comment_edit::before_block(&current, line));
        prepare_block_panel();
        comment_origin.set_value(Some(CommentOrigin {
            source: current,
            placement: placement.map(|(site, _)| site),
            focus,
            included,
        }));
        comment_panel.set(Some((
            comments,
            placement.map_or("At the end of the document", |(_, label)| label),
            file,
            before,
        )));
    };

    let open_plain_passthrough = move |line: usize| {
        let current = source.get_untracked();
        let Some(block) = crate::passthrough_block::read(&current, line) else {
            return;
        };
        prepare_block_panel();
        passthrough_origin.set_value(Some((current, line)));
        passthrough_panel.set(Some(block));
    };

    let apply_plain_passthrough = move |text: Vec<String>| {
        let Some((original, line)) = passthrough_origin.get_value() else {
            return Err("Choose a plain passthrough first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The block changed. Reopen its editor.".into());
        }
        let edited = crate::passthrough_block::update(&original, line, &text)?;
        commit_structure(original, edited, Some(line), None);
        Ok(())
    };

    let apply_review_comment = move |action| {
        let Some(CommentOrigin {
            source: original,
            placement,
            focus,
            included,
        }) = comment_origin.get_value()
        else {
            return Err("Open Review comments first.".into());
        };
        if included.is_none() && source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen Review comments.".into());
        }
        let updated = comment_panel.with_untracked(|panel| {
            let (comments, _, _, _) = panel.as_ref().ok_or("Open Review comments first.")?;
            comment_edit::apply(&original, comments, placement, action)
        })?;
        if let Some(location) = included {
            let workspace = composition
                .get_value()
                .ok_or("The included file is unavailable.")?;
            let changed = updated != original;
            workspace.edit_review_comments(&location, &original, updated)?;
            close_block_properties();
            if changed {
                included_edits.set(!workspace.pending_saves().is_empty());
                included_changed.update(|value| *value += 1);
            }
            return Ok(());
        }
        let restored =
            focus.and_then(|line| comment_edit::retained_focus(&original, &updated, line));
        close_block_properties();
        commit_structure(original, updated, focus, restored);
        Ok(())
    };

    let open_named_style = move |target: NamedStyleTarget| {
        let current = source.get_untracked();
        let catalog = active_styles.get_untracked();
        let (scope, initial) = match &target {
            NamedStyleTarget::Phrase(target) => {
                (named_styles::Scope::Phrase, target.current(&catalog))
            }
            NamedStyleTarget::Paragraph(line) => {
                let properties = match block_properties::read(&current, *line) {
                    Ok(properties) => properties,
                    Err(error) => {
                        notice.set(Some(error));
                        return;
                    }
                };
                let scope = named_styles::Scope::Paragraph;
                let initial = named_styles::current_roles(
                    properties.roles.split_whitespace(),
                    &catalog,
                    scope,
                );
                (scope, initial)
            }
        };
        prepare_block_panel();
        named_style_origin.set_value(Some((current, initial.clone(), target)));
        named_style_panel.set(Some((scope, initial)));
    };

    let apply_named_style = move |(selected, requested): (String, String)| {
        named_style_origin.with_value(|origin| {
            let Some((original, initial, target)) = origin else {
                return Err("Choose text or a paragraph first.".into());
            };
            if source.with_untracked(|current| current != original) {
                return Err("The document changed. Close and reopen the style form.".into());
            }
            if !selected.is_empty() && !initial.contains(&selected) {
                return Err("Choose one of the applied styles.".into());
            }
            if requested == selected {
                return Ok(());
            }
            match target {
                NamedStyleTarget::Phrase(target) => {
                    let document = preview_document(frame).ok_or("The document is unavailable.")?;
                    let markup = target.markup(&selected, &requested)?;
                    let line = wysiwyg::insert_inline_markup(
                        &document,
                        source,
                        &target.range,
                        &markup,
                    )
                    .ok_or(
                        "Choose text within one editable heading, paragraph, list item, or cell.",
                    )?;
                    commit_structure(
                        original.clone(),
                        source.get_untracked(),
                        Some(line),
                        Some(line),
                    );
                }
                NamedStyleTarget::Paragraph(line) => {
                    let mut properties = block_properties::read(original, *line)?;
                    properties.roles =
                        named_styles::update_block_roles(&properties.roles, &selected, &requested);
                    let edit = block_properties::apply(original, *line, &properties)?;
                    commit_structure(original.clone(), edit.source, Some(*line), edit.focus_line);
                }
            }
            Ok(())
        })
    };

    let open_condition = move |line: usize| {
        let current = source.get_untracked();
        let initial = match conditional_edit::read(&current, line) {
            Ok(initial) => initial,
            Err(message) => {
                notice.set(Some(message));
                return;
            }
        };
        prepare_block_panel();
        condition_origin.set_value(Some((current, ConditionTarget::VisibleBlock(line))));
        condition_panel.set(Some(initial));
    };

    let open_group_condition = move || {
        let Some((first, last)) =
            preview_document(frame).and_then(|document| wysiwyg::selected_block_lines(&document))
        else {
            notice.set(Some(
                "Select text across two or more sibling blocks first.".into(),
            ));
            return;
        };
        let current = source.get_untracked();
        prepare_block_panel();
        condition_origin.set_value(Some((
            current,
            ConditionTarget::SelectedBlocks(first, last),
        )));
        condition_panel.set(Some(None));
    };

    let open_tag = move |first, last, section| {
        let current = source.get_untracked();
        let region = if section {
            tag_edit::Region::read_section(&current, first)
        } else {
            tag_edit::Region::read(&current, first, last)
        };
        match region {
            Ok(region) => {
                prepare_block_panel();
                let initial = region.name().map(str::to_owned);
                tag_origin.set_value(Some((current, first, region)));
                tag_panel.set(Some(initial));
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let apply_tag = move |name: Option<String>| {
        let (original, first, updated, focus) = tag_origin.with_value(|origin| {
            let Some((original, first, region)) = origin else {
                return Err("Choose content to tag first.".to_owned());
            };
            if source.with_untracked(|current| current != original) {
                return Err("The document changed. Close and reopen the tagging form.".into());
            }
            let (updated, focus) = region.apply(original, name.as_deref())?;
            Ok((original.clone(), *first, updated, focus))
        })?;
        commit_structure(original, updated, Some(first), Some(focus));
        Ok(())
    };

    let open_preview_variant = move || {
        let names = source.with_untracked(|source| conditional_edit::variant_attributes(source));
        if names.is_empty() {
            return;
        }
        prepare_block_panel();
        variant_panel.set(Some(names));
    };

    let apply_preview_variant = move |overrides| {
        close_block_properties();
        variant_overrides.set(overrides);
        editing.set(None);
        rerender(None);
    };

    let open_inactive_conditions = move || {
        prepare_block_panel();
        let current = source.get_untracked();
        let conditions = conditional_edit::inactive_conditions(&current);
        inactive_source.set_value(Some(current));
        inactive_conditions.set(Some(conditions));
    };

    let open_inactive_condition = move |line: usize, initial: conditional_edit::Condition| {
        let Some(original) = inactive_source.get_value() else {
            return;
        };
        if source.with_untracked(|current| current != &original) {
            open_inactive_conditions();
            return;
        }
        close_block_properties();
        condition_origin.set_value(Some((original, ConditionTarget::InactiveDirective(line))));
        condition_panel.set(Some(Some(initial)));
    };

    let organize_condition = move |line: usize, action| {
        let Some(original) = inactive_source.get_value() else {
            return;
        };
        if source.with_untracked(|current| current != &original) {
            open_inactive_conditions();
            return;
        }
        match conditional_edit::organize_guard(&original, line, action) {
            Ok(next) => {
                close_block_properties();
                notice.set(None);
                commit_structure(original, next, None, None);
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let apply_condition = move |condition: Option<conditional_edit::Condition>| {
        let Some((original, target)) = condition_origin.get_value() else {
            return Err("Choose a block first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The block changed. Close and reopen Content condition.".into());
        }
        let (edit, origin) = match target {
            ConditionTarget::VisibleBlock(line) => (
                conditional_edit::apply(&original, line, condition.as_ref())?,
                Some(line),
            ),
            ConditionTarget::SelectedBlocks(first, last) => (
                conditional_edit::apply_to_group(
                    &original,
                    first,
                    last,
                    condition.as_ref().ok_or("Choose a condition first.")?,
                )?,
                Some(first),
            ),
            ConditionTarget::InactiveDirective(line) => (
                conditional_edit::apply_inactive(&original, line, condition.as_ref())?,
                None,
            ),
        };
        commit_structure(original, edit.source, origin, edit.focus_line);
        Ok(())
    };

    let open_page_break_style = move |line: usize| {
        let current = source.get_untracked();
        let properties = match page_break_style::properties(&current, line) {
            Ok(properties) => properties,
            Err(message) => {
                notice.set(Some(message));
                return;
            }
        };
        prepare_block_panel();
        break_origin.set_value(Some((current, line)));
        break_panel.set(Some(properties));
    };

    let apply_page_break_style = move |properties: page_break_style::PageBreakProperties| {
        let Some((original, line)) = break_origin.get_value() else {
            return Err("Choose a page break first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The page break changed. Close and reopen Page break properties.".into());
        }
        let edit = page_break_style::apply_properties(&original, line, properties)?;
        commit_structure(original, edit.source, Some(line), edit.focus_line);
        Ok(())
    };

    let open_include = move |line: Option<usize>| {
        let current = source.get_untracked();
        let (target, properties) = if let Some(line) = line {
            match include_edit::read(&current, line) {
                Ok(properties) => (IncludeTarget::Reference(line), properties),
                Err(message) => {
                    notice.set(Some(message));
                    return;
                }
            }
        } else {
            let after = preview_document(frame).and_then(|document| {
                wysiwyg::image_insertion_point(&document, &current).map(|(_, end, _)| end)
            });
            (
                IncludeTarget::InsertAfter(after),
                include_edit::IncludeProperties::default(),
            )
        };
        let lookup_owner = (|| {
            if !(browse_includes || can_navigate) || local_filename.with_untracked(Option::is_some) {
                return None;
            }
            owner_path.get_value()
        })();
        let resolved_target = lookup_owner
            .as_ref()
            .and(line)
            .and_then(|line| include_edit::resolved_project_target(&current, line));
        prepare_block_panel();
        include_origin.set_value(Some((current, target)));
        include_panel.set(Some((
            line.is_some(),
            properties,
            resolved_target,
            lookup_owner,
        )));
    };

    let include_snapshot = move || {
        let (original, target) = include_origin
            .get_value()
            .ok_or("Choose an include first.")?;
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the include form.");
        }
        Ok((original, target))
    };

    let apply_include = move |(properties, placement): (
        include_edit::IncludeProperties,
        include_edit::IncludePlacement,
    )| {
        let (original, target) = include_snapshot()?;
        let (updated, focus, origin) = match target {
            IncludeTarget::Reference(line) => {
                let (updated, focus) = include_edit::apply(&original, line, &properties)?;
                (updated, focus, Some(line))
            }
            IncludeTarget::InsertAfter(after) => {
                let (updated, focus) =
                    include_edit::insert_after(&original, after, &properties, &placement)?;
                (updated, focus, after)
            }
        };
        commit_structure(original, updated, origin, None);
        if let Some(document) = preview_document(frame) {
            link_controls::focus_include(&document, focus);
        }
        Ok(())
    };

    let close_include = move |_| {
        let restore = include_origin.get_value().and_then(|(original, target)| {
            let IncludeTarget::Reference(line) = target else {
                return None;
            };
            source.with_untracked(|current| (current == &original).then_some(line))
        });
        close_block_properties();
        if let Some(line) = restore
            && let Some(document) = preview_document(frame)
        {
            link_controls::focus_include(&document, line);
        }
    };

    let remove_include = move |_| {
        let (original, target) = include_snapshot()?;
        let IncludeTarget::Reference(line) = target else {
            return Err("Choose an existing include first.".into());
        };
        let (updated, focus) = include_edit::remove(&original, line)?;
        commit_structure(original, updated, None, focus);
        Ok(())
    };

    let open_bibliography = move |selection: Option<list_edit::ListSelection>| {
        let selection = selection.or_else(|| {
            preview_document(frame).and_then(|document| wysiwyg::selected_list_item(&document))
        });
        let current = source.get_untracked();
        let Some(line) =
            selection.and_then(|selection| list_edit::selected_item_line(&current, &selection))
        else {
            notice.set(Some("Choose a bibliography item first.".into()));
            return;
        };
        match bibliography_edit::read(&current, line) {
            Ok(entry) => {
                prepare_block_panel();
                bibliography_origin.set_value(Some((current, line)));
                bibliography_panel.set(Some(entry));
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let apply_bibliography = move |entry: bibliography_edit::BibliographyEntry| {
        let Some((original, line)) = bibliography_origin.get_value() else {
            return Err("Choose a bibliography item first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The item changed. Close and reopen Bibliography entry.".into());
        }
        let edit = bibliography_edit::apply(&original, line, &entry)?;
        commit_structure(original, edit.source, Some(line), edit.focus_line);
        Ok(())
    };

    let unwrap_container = move |line: usize, child_line: usize, keep_title: bool| {
        let current = source.get_untracked();
        let edit = if keep_title {
            container_styles::unwrap_keep_title(&current, line)
        } else {
            container_styles::unwrap(&current, line)
        };
        match edit {
            Ok((updated, focus)) => {
                commit_structure(current, updated, Some(child_line), Some(focus));
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let open_keep_quote_credit = move |line: usize, child_line: usize| {
        open_container_style(line, child_line);
        if container_origin.with_value(Option::is_some) {
            container_panel.set(None);
            keep_quote_credit.set(true);
        }
    };

    let apply_keep_quote_credit = move || {
        let Some((original, line, child_line)) = container_origin.get_value() else {
            return Err("Choose an attributed quote first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The quote changed. Close this form and open it again.".into());
        }
        let (updated, focus) = container_styles::unwrap_keep_quote_credit(&original, line)?;
        close_block_properties();
        commit_structure(original, updated, Some(child_line), Some(focus));
        Ok::<(), String>(())
    };

    let group_floats = move |first: usize, last: Option<usize>| {
        let current = source.get_untracked();
        match container_styles::group_floats(&current, first, last) {
            Ok((updated, focus)) => {
                notice.set(None);
                commit_structure(current, updated, Some(first), Some(focus));
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let group_selected_floats = move || {
        let Some((first, last)) =
            preview_document(frame).and_then(|document| wysiwyg::selected_block_lines(&document))
        else {
            notice.set(Some(
                "Select text across neighboring blocks that include a floated figure.".into(),
            ));
            return;
        };
        group_floats(first, Some(last));
    };

    let keep_blocks_together = move |line: Option<usize>| {
        let selection = line.map(|line| (line, None)).or_else(|| {
            preview_document(frame)
                .and_then(|document| wysiwyg::selected_block_lines(&document))
                .map(|(first, last)| (first, Some(last)))
        });
        let Some((first, last)) = selection else {
            notice.set(Some("Select text across two or more neighboring blocks to keep them together in the PDF.".into()));
            return;
        };
        let current = source.get_untracked();
        match container_styles::keep_blocks_together(&current, first, last) {
            Ok((updated, focus)) => {
                notice.set(None);
                commit_structure(current, updated, Some(first), Some(focus));
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let open_list_properties = move || {
        let Some(selection) =
            preview_document(frame).and_then(|document| wysiwyg::selected_list_item(&document))
        else {
            return;
        };
        let current = source.get_untracked();
        let properties = match list_edit::read_properties(&current, &selection) {
            Ok(properties) => properties,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        list_origin.set_value(Some((current, selection)));
        list_panel.set(Some(properties));
    };

    let edit_media = move |line: usize| {
        let current = source.get_untracked();
        let props = match media_properties::read(&current, line) {
            Ok(props) => props,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        media_origin.set_value(Some((current, line)));
        media_panel.set(Some(props));
    };

    let apply_media = move |props: media_properties::MediaProperties| {
        let Some((original, line)) = media_origin.get_value() else {
            return Err("Choose an audio or video block first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The media block changed. Close and reopen its properties.".into());
        }
        let (updated, focus) = media_properties::apply(&original, line, &props)?;
        commit_structure(original, updated, Some(line), Some(focus));
        Ok(())
    };

    let select_project_media = move |file: String| {
        let (source_at_open, line) = media_origin
            .get_value()
            .ok_or("Choose an audio or video block first.")?;
        if source.with_untracked(|current| current != &source_at_open) {
            return Err("The media block changed. Close and reopen its properties.".into());
        }
        let probe_name = project_images::probe_name(&source_at_open);
        let probe = media_properties::image_probe(&source_at_open, line, &probe_name)?;
        resolve_project_asset(&source_at_open, &probe, &probe_name, &file)
    };

    let open_equation = move |line: Option<usize>| {
        let current = source.get_untracked();
        let props = if let Some(line) = line {
            match equation_edit::read(&current, line) {
                Ok(props) => props,
                Err(error) => {
                    notice.set(Some(error));
                    return;
                }
            }
        } else {
            equation_edit::EquationProperties::default()
        };
        let after = preview_document(frame)
            .and_then(|document| wysiwyg::image_insertion_point(&document, &current))
            .map(|(_, end, _)| end);
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        equation_origin.set_value(Some((current, line, after)));
        equation_panel.set(Some((line.is_some(), props)));
    };

    let apply_equation = move |props: equation_edit::EquationProperties| {
        let Some((original, line, after)) = equation_origin.get_value() else {
            return Err("Choose a place for the equation first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the equation form.".into());
        }
        let (updated, focus) = if let Some(line) = line {
            equation_edit::apply(&original, line, &props)?
        } else {
            equation_edit::insert(&original, after, &props)?
        };
        commit_structure(original, updated, line, Some(focus));
        Ok(())
    };

    let open_diagram = move |line: Option<usize>, kind: diagram_edit::Kind| {
        let current = source.get_untracked();
        let initial = if let Some(line) = line {
            match diagram_edit::read(&current, line) {
                Ok(props) => props,
                Err(error) => {
                    notice.set(Some(error));
                    return;
                }
            }
        } else {
            diagram_edit::Diagram {
                kind,
                ..Default::default()
            }
        };
        let after = preview_document(frame)
            .and_then(|document| wysiwyg::image_insertion_point(&document, &current))
            .map(|(_, end, _)| end);
        close_document_panel();
        close_attributes();
        close_find();
        close_inline();
        close_link_panel();
        close_image_panel();
        close_insert_block();
        close_table_properties();
        close_block_properties();
        diagram_origin.set_value(Some((current, line, after)));
        diagram_panel.set(Some((line.is_some(), initial)));
    };

    let apply_diagram = move |props: diagram_edit::Diagram| {
        let Some((original, line, after)) = diagram_origin.get_value() else {
            return Err("Choose a place for the diagram first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the diagram form.".into());
        }
        let (updated, focus) = if let Some(line) = line {
            diagram_edit::apply(&original, line, &props)?
        } else {
            diagram_edit::insert(&original, after, &props)?
        };
        commit_structure(original, updated, line, Some(focus));
        Ok(())
    };

    let apply_list_properties = move |properties: list_edit::ListProperties| {
        let Some((original, selection)) = list_origin.get_value() else {
            return Err("Select a list item first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the list properties.".into());
        }
        let edit = list_edit::update_properties(&original, &selection, &properties)?;
        commit_structure(
            original,
            edit.source,
            Some(selection.list_line),
            edit.focus_line,
        );
        if let Some(selection) = edit.selection
            && let Some(document) = preview_document(frame)
        {
            wysiwyg::focus_list_item(&document, &selection);
        }
        Ok(())
    };

    let open_inline = move || {
        let Some((range, selected)) =
            preview_document(frame).and_then(|document| wysiwyg::selection_range(&document))
        else {
            notice.set(Some(
                "Place the caret in the text where the element belongs.".into(),
            ));
            return;
        };
        show_inline(range, None, None, selected);
    };

    let edit_inline = move |index: usize| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Ok(Some(token)) =
            document.query_selector(&format!("[data-edit-inline-macro=\"{index}\"]"))
        else {
            return;
        };
        let Some(raw) = crate::inline::macro_source(&token) else {
            return;
        };
        let Some(initial) = inline_authoring::parse(&raw) else {
            return;
        };
        let Ok(range) = document.create_range() else {
            return;
        };
        if range.select_node(&token).is_ok() {
            let selected = if token.has_attribute(crate::inline::EDITABLE_INDEX_TERM) {
                token.text_content().unwrap_or_default()
            } else {
                String::new()
            };
            show_inline(range, Some(initial), Some(raw), selected);
        }
    };

    let apply_inline = move |(fields, image): (
        inline_authoring::InlineFields,
        inline_image::InlineImageProperties,
    )| {
        let Some((previous, original, range)) = inline_target.get_value() else {
            return Err("Choose text or a position in the document first.".into());
        };
        if source.with_untracked(|current| current != &previous) {
            return Err("The document changed. Close and reopen the inline element form.".into());
        }
        inline_authoring::validate_identifiers(&previous, original.as_deref(), &fields)
            .map_err(str::to_string)?;
        let mut markup = match original.as_deref() {
            Some(raw) => inline_authoring::update(raw, &fields),
            None => fields
                .kind
                .build(&fields.primary, &fields.secondary, &fields.tertiary),
        }
        .map_err(str::to_string)?;
        if fields.kind == inline_authoring::InlineKind::Image {
            markup.source = inline_image::apply(&markup.source, &image)?;
        }
        if let Some(original) = original.as_deref()
            && let Some(edit) = inline_authoring::rename_inline_anchor(&previous, original, &markup)
                .or_else(|| inline_authoring::rename_named_footnote(&previous, original, &markup))
        {
            let (edited, line) = edit?;
            commit_structure(previous, edited, Some(line), Some(line));
            return Ok(());
        }
        if original.is_none() {
            match fields.kind.placement() {
                inline_authoring::InlinePlacement::BeforeSelection => {
                    range.collapse_with_to_start(true)
                }
                inline_authoring::InlinePlacement::AfterSelection => {
                    range.collapse_with_to_start(false)
                }
                inline_authoring::InlinePlacement::ReplaceSelection => {}
            }
            if fields.kind == inline_authoring::InlineKind::IndexTerm
                && let (Ok(node), Ok(caret)) = (range.start_container(), range.start_offset())
                && node.node_type() == Node::TEXT_NODE
                && let Some(text) = node.node_value()
                && let Some(offset) = inline_authoring::concealed_index_offset(&text, caret)
            {
                range
                    .set_start(&node, offset)
                    .map_err(|_| "The index entry position is no longer available.")?;
                range.collapse_with_to_start(true);
            }
        }
        let document = preview_document(frame).ok_or("The document is unavailable.")?;
        if fields.kind == inline_authoring::InlineKind::LiteralText
            && wysiwyg::inline_passthrough_fits(&document, &range, &markup.source) != Some(true)
        {
            return Err("Choose another text handling option for this position.".into());
        }
        let line = wysiwyg::insert_inline_markup(&document, source, &range, &markup).ok_or(
            "Choose a position within one editable heading, paragraph, list item, or cell.",
        )?;
        let candidate = source.get_untracked();
        let mut focus = line;
        let edited = if let Some((name, value)) = fields.kind.document_attribute() {
            let settings = document_settings::read(&candidate);
            if settings.attributes.contains_key(name) {
                candidate
            } else {
                match document_settings::apply(
                    &candidate,
                    &settings.title,
                    &settings.author,
                    &[(name, Some(value))],
                ) {
                    Ok(edited) => {
                        focus += edited
                            .lines()
                            .count()
                            .saturating_sub(candidate.lines().count());
                        edited
                    }
                    Err(error) => {
                        source.set(previous);
                        rerender(Some(line));
                        return Err(error);
                    }
                }
            }
        } else {
            candidate
        };
        if edited == previous {
            rerender(Some(focus));
        } else {
            commit_structure(previous, edited, Some(line), Some(focus));
        }
        Ok(())
    };

    let apply_inline_icon = move |requested: crate::inline_icon::Properties| -> Result<(), String> {
        let Some((previous, Some(original), range)) = inline_target.get_value() else {
            return Err("Choose an icon in the document first.".into());
        };
        if source.with_untracked(|current| current != &previous) {
            return Err("The document changed. Close and reopen the icon form.".into());
        }
        let markup = crate::inline_icon::apply(&original, &requested)?;
        if markup.source == original {
            return Ok(());
        }
        let document = preview_document(frame).ok_or("The document is unavailable.")?;
        let line = wysiwyg::insert_inline_markup(&document, source, &range, &markup)
            .ok_or("This icon could not be updated at its current position.")?;
        let edited = source.get_untracked();
        commit_structure(previous, edited, Some(line), Some(line));
        Ok(())
    };

    let select_project_inline_image = move |file: String| {
        let (previous, _, range) = inline_target
            .get_value()
            .ok_or("Choose a position for the inline image first.")?;
        if source.with_untracked(|current| current != &previous) {
            return Err("The document changed. Close and reopen the inline element form.".into());
        }
        let document = preview_document(frame).ok_or("The document is unavailable.")?;
        let probe_name = project_images::probe_name(&previous);
        let markup = inline_authoring::InlineKind::Image.build(&probe_name, "", "")?;
        let probe = wysiwyg::probe_inline_markup(&document, &previous, &range, &markup)
            .ok_or("Choose a position within one editable heading, paragraph, list item, or cell.")?;
        resolve_project_asset(&previous, &probe, &probe_name, &file)
    };

    let move_inline_image = move |(fields, image, replacement_heading): (
        inline_authoring::InlineFields,
        inline_image::InlineImageProperties,
        String,
    )| {
        let Some((previous, Some(original), range)) = inline_target.get_value() else {
            return Err("Choose an inline image first.".into());
        };
        if source.with_untracked(|current| current != &previous) {
            return Err("The document changed. Close and reopen the inline element form.".into());
        }
        let position = wysiwyg::inline_image_position(&range, &original)
            .ok_or("Choose an image in an editable paragraph, heading, or table cell.")?;
        let markup = inline_authoring::update(&original, &fields).map_err(str::to_string)?;
        let updated = inline_image::apply(&markup.source, &image)?;
        let figure = inline_image::move_to_figure(
            &previous,
            position,
            &original,
            &updated,
            &replacement_heading,
        )?;
        commit_structure(
            previous,
            figure.source,
            Some(position.lines.start),
            Some(figure.line),
        );
        Ok(())
    };

    let select_project_media_for_insert = move |file: String| {
        let current = source.get_untracked();
        if !insert_block_origin.with_value(|origin| origin == &current) {
            return Err("The document changed. Close the form and choose the insertion point again.".into());
        }
        let probe_name = project_images::probe_name(&current);
        let image = source::image_macro(&probe_name, "");
        let probe = if let Some(selection) = insert_block_list.get_untracked() {
            list_edit::insert_block(&current, &selection, &image)?.source
        } else if let Some((line, row, cell, _)) = insert_block_cell.get_untracked() {
            table_structure::append_cell_block(&current, line, row, cell, &image)?
        } else {
            let end = insert_block_position.get_untracked().map(|(_, end, _)| end);
            let (at, _) = project_images::insertion_point(&current, end);
            source::insert_block(&current, at, &image)
        };
        resolve_project_asset(&current, &probe, &probe_name, &file)
    };

    let insert_catalog_block = move |text: String| {
        if let Some((location, original)) = insert_block_owner.get_untracked() {
            let workspace = composition
                .get_value()
                .ok_or("The included file is unavailable.")?;
            workspace.insert_after_paragraph(&location, &original, &text)?;
            close_insert_block();
            included_edits.set(!workspace.pending_saves().is_empty());
            included_changed.update(|value| *value += 1);
            return Ok(());
        }
        let previous = source.get_untracked();
        if !insert_block_origin.with_value(|origin| origin == &previous) {
            return Err(
                "The document changed. Close the form and choose the insertion point again.".into(),
            );
        }
        if let Some(selection) = insert_block_list.get_untracked() {
            let edit = list_edit::insert_block(&previous, &selection, &text)?;
            commit_structure(
                previous,
                edit.source,
                Some(selection.list_line),
                edit.focus_line,
            );
            return Ok(());
        }
        if let Some((line, row, cell, mode)) = insert_block_cell.get_untracked() {
            let (edited, focus) = match mode {
                table_structure::CellBlockInsertionMode::Pipe => (
                    table_structure::append_cell_block(&previous, line, row, cell, &text)?,
                    None,
                ),
                table_structure::CellBlockInsertionMode::QuotedData => {
                    let (edited, focus) = table_structure::append_quoted_cell_block(
                        &previous, line, (row, cell), &text,
                    )?;
                    (edited, Some(focus))
                }
            };
            commit_structure(previous, edited, Some(line), None);
            if let Some(document) = preview_document(frame) {
                if let Some(focus) = focus {
                    wysiwyg::focus_projected_table_text(&document, (line, row, cell), focus);
                } else {
                    wysiwyg::focus_table_selection(&document, line, row, cell);
                }
            }
            return Ok(());
        }
        let position = insert_block_position.get_untracked();
        let (insert_at, focus_at) =
            project_images::insertion_point(&previous, position.map(|(_, end, _)| end));
        if text == "toc::[]" && toc::has_contents_block(&previous) {
            return Err("The document already has a contents block. Choose its placement in Document settings.".into());
        }
        let edited = source::insert_block(&previous, insert_at, &text);
        let (edited, focus) = if text == "toc::[]" {
            let settings = document_settings::read(&previous);
            (
                document_settings::apply(
                    &edited,
                    &settings.title,
                    &settings.author,
                    &[("toc", Some("macro"))],
                )?,
                None,
            )
        } else {
            (edited, Some(focus_at))
        };
        commit_structure(previous, edited, position.map(|(line, _, _)| line), focus);
        Ok(())
    };

    let insert_image = move |move_into_text: Option<inline_image::FigureTextPlacement>| {
        image_move_error.set(None);
        if !image_origin.with_value(|original| source.with_untracked(|current| current == original))
        {
            image_error.set(Some(
                "The document changed. Reopen the image controls to choose its position again."
                    .into(),
            ));
            return;
        }
        let target = image_file
            .get_untracked()
            .map_or_else(|| image_url.get_untracked(), |file| file.data);
        let target = target.trim();
        if target.is_empty() || target.contains(['[', '\r', '\n']) {
            image_error.set(Some(
                "Enter a valid image URL or path, or choose an image file.".into(),
            ));
            return;
        }
        let alt = image_alt.get_untracked();
        let current = source.get_untracked();
        let position = image_position.get_untracked();
        let replacing = editing_image.get_untracked();
        let layout = image_layout.get_untracked();
        let svg = image_svg.get_untracked();
        let change_svg =
            is_svg_target(target) && image_svg_initial.with_value(|initial| initial != &svg);
        let image_markup = || {
            let markup = source::image_with_layout(target, &alt, &layout)?;
            if !change_svg {
                return Ok(markup);
            }
            let line = markup
                .lines()
                .position(|line| line.starts_with("image::"))
                .ok_or("Could not locate the SVG.")?
                + 1;
            media_properties::apply_svg(&markup, line, &svg).map(|(edited, _)| edited)
        };
        if let Some(number) = image_callout.get_untracked() {
            let result = image_markup()
                .and_then(|block| apply_callout(callout_edit::Action::Attach { number, block }));
            match result {
                Ok(()) => {
                    close_image_panel();
                    notice.set(None);
                }
                Err(error) => image_error.set(Some(error)),
            }
            return;
        }
        if let Some(selection) = image_list.get_untracked() {
            let edit = image_markup()
                .and_then(|markup| list_edit::insert_block(&current, &selection, &markup));
            match edit {
                Ok(edit) => {
                    commit_structure(
                        current,
                        edit.source,
                        Some(selection.list_line),
                        edit.focus_line,
                    );
                    close_image_panel();
                    notice.set(None);
                }
                Err(error) => image_error.set(Some(error)),
            }
            return;
        }
        let change = if let Some(line) = replacing {
            source::update_image_layout(&current, line, target, &alt, &layout).and_then(
                |(updated, focus)| {
                    let (updated, focus) = if change_svg {
                        media_properties::apply_svg(&updated, focus, &svg)?
                    } else {
                        (updated, focus)
                    };
                    let Some(anchor) = image_anchor.get_untracked() else {
                        return Ok((updated, focus));
                    };
                    let mut properties = block_properties::read(&updated, focus)?;
                    if properties.anchor == anchor.trim() {
                        return Ok((updated, focus));
                    }
                    properties.anchor = anchor;
                    let edit = block_properties::apply(&updated, focus, &properties)?;
                    Ok((edit.source, edit.focus_line.unwrap_or(focus)))
                },
            )
        } else {
            let (insert_at, focus_at) = project_images::insertion_point(
                &current, position.map(|(_, end, _)| end),
            );
            image_markup().map(|markup| {
                let focus = focus_at + markup.lines().count().saturating_sub(1);
                (source::insert_block(&current, insert_at, &markup), focus)
            })
        };
        let (edited, focus) = match change {
            Ok(change) => change,
            Err(error) => {
                image_error.set(Some(error));
                return;
            }
        };
        if let Some(placement) = move_into_text {
            let placement = if let inline_image::FigureTextPlacement::ParagraphCaret(caret) =
                placement
            {
                let Some(caret) =
                    replacing.and_then(|line| caret.after_figure_update(&current, &edited, line))
                else {
                    image_move_error.set(Some("Choose the destination paragraph again.".into()));
                    return;
                };
                inline_image::FigureTextPlacement::ParagraphCaret(caret)
            } else {
                placement
            };
            match inline_image::move_figure_to_text(
                &edited,
                focus,
                placement,
                image_keep_caption.get_untracked(),
            ) {
                Ok(moved) => {
                    commit_structure(current, moved.source, replacing, Some(moved.line));
                    close_image_panel();
                    notice.set(None);
                }
                Err(error) => image_move_error.set(Some(error)),
            }
            return;
        }
        let line = replacing.or_else(|| position.map(|(line, _, _)| line));
        commit_structure(current, edited, line, Some(focus));

        close_image_panel();
        notice.set(None);
    };

    // Offers a project folder for the picked image. Without one, the image is
    // embedded: in a single file, or where an images directory is outside
    // the project.
    let offer_image_folder = move || {
        let in_project = can_import && local_filename.with_untracked(Option::is_none)
            && (image_callout.get_untracked().is_none()
                || callout_origin.with_value(|origin| matches!(origin, Some((_, None)))));
        let folder = project_image_owner.get_untracked().filter(|_| in_project).and_then(|owner| {
            let (current, probe, probe_name) = image_probe().ok()?;
            let workspace = composed.get_untracked().then(|| composition.get_value()).flatten();
            let overrides = variant_overrides
                .with_untracked(|overrides| preview_variant::for_document(overrides, &current));
            let directory = project_images::images_directory(&probe, &probe_name, workspace.as_ref(), &overrides).ok()?;
            project_images::new_image_folder(&owner, &directory)
        });
        if image_folder.with_untracked(|offered| offered != &folder) {
            image_folder_field.set(folder.clone().unwrap_or_default());
            image_folder.set(folder);
        }
    };
    let image_saves = move || image_folder.with(Option::is_some)
        && image_file.with(|file| file.as_ref().is_some_and(|file| file.file.is_some()));

    // Saves a picked image in the project first, unless the writer chose to
    // embed it. The document then refers to the project's copy.
    let submit_image = move |placement: Option<inline_image::FigureTextPlacement>| {
        if image_loading.get_untracked() { return; }
        let file = image_file.get_untracked().and_then(|image| image.file)
            .filter(|_| image_folder.with_untracked(Option::is_some) && !image_embed.get_untracked());
        let ports = resources.get_value().and_then(|ports| ports.importer);
        let (Some(file), Some(importer), Some(owner)) = (file, ports, project_image_owner.get_untracked()) else {
            insert_image(placement);
            return;
        };
        let folder = project_location::folder(&image_folder_field.get_untracked());
        image_request.update_value(|request| *request += 1);
        let request = image_request.get_value();
        image_saving.set(true);
        image_loading.set(true);
        image_error.set(None);
        spawn_local(async move {
            let result = importer.import(&folder, &file).await;
            if image_request.try_get_value() != Some(request)
                || image_panel.try_get_untracked() != Some(true)
            {
                if let Ok(path) = result {
                    let _ = notice.try_set(Some(format!("{path} was saved in the project, but not added to the document.")));
                }
                return;
            }
            image_saving.set(false);
            image_loading.set(false);
            let path = match result {
                Ok(path) => path,
                Err(error) => {
                    image_error.set(Some(error));
                    return;
                }
            };
            let Some(target) = project_images::folder_target(&owner, &path) else { return };
            select_project_image(target);
            if image_error.with_untracked(Option::is_some) { return; }
            insert_image(placement);
            if !image_panel.get_untracked() {
                notice.set(Some(format!("Saved the image as {path}")));
            }
        });
    };

    let move_figure_at_caret = move || {
        let current = source.get_untracked();
        let Some(caret) = preview_document(frame)
            .and_then(|document| wysiwyg::figure_text_caret(&document, &current))
        else {
            image_move_error.set(Some("Place the cursor in an editable paragraph.".into()));
            return;
        };
        submit_image(Some(inline_image::FigureTextPlacement::ParagraphCaret(
            caret,
        )));
    };

    // Hands files to the page, one at a time and in order, and puts in what
    // it answers: below the block ending at `after` (the end of the document
    // without one), or over the image being changed. Each block goes below
    // the one before it, so several files land in the order they came.
    let hand_over = move |files: Vec<web_sys::File>,
                          after: Option<usize>,
                          replacing: Option<(usize, String)>,
                          list: Option<list_edit::ListSelection>| {
        let Some(callback) = on_file.get_value() else {
            return;
        };

        leptos::task::spawn_local(async move {
            let mut after = after;
            let mut replacing = replacing;

            for file in files {
                let name = file.name();
                notice.set(Some(format!("Adding {name}…")));
                let before = source.get_untracked();

                let text = match ask_page(&callback, &file).await {
                    Ok(Some(text)) => text,
                    Ok(None) => continue,
                    Err(why) => {
                        notice.set(Some(format!("{name} was not added: {why}")));
                        return;
                    }
                };
                if let Some(selection) = &list {
                    if source.with_untracked(|current| current != &before) {
                        notice.set(Some("The list changed during the upload. Choose the list item and try again.".into()));
                        return;
                    }
                    match list_edit::insert_block(&before, selection, &text) {
                        Ok(edit) => commit_structure(
                            before,
                            edit.source,
                            Some(selection.list_line),
                            edit.focus_line,
                        ),
                        Err(error) => {
                            notice.set(Some(error));
                            return;
                        }
                    }
                    continue;
                }

                // Typed over while the page was busy: the line numbers taken
                // when the file arrived may now point into the middle of a
                // block, and the end of the document is the one place still
                // known to lie between two.
                if source.get_untracked() != before {
                    after = None;
                    replacing = None;
                }

                match (replacing.take(), source::image_target(&text)) {
                    (Some((line, alt)), Some(target)) => {
                        if wysiwyg::update_image(source, line, target, &alt, &rerender).is_none() {
                            notice.set(Some(
                                "This image uses properties that could not be updated safely."
                                    .into(),
                            ));
                            return;
                        }
                    }
                    _ => {
                        wysiwyg::insert_block_below(source, after, &text, &rerender);
                        after = after.map(|end| source::end_after_inserting(end, &text));
                    }
                }
            }

            notice.set(None);
        });
    };

    // A file from the image panel: the page's to place if it asked for
    // files, embedded otherwise.
    let pick_file = move |file: web_sys::File| {
        if !hands_off_files {
            image_request.update_value(|request| {
                *request += 1;
            });
            let request = image_request.get_value();
            image_saving.set(false);
            image_loading.set(true);
            image_error.set(None);
            offer_image_folder();
            spawn_local(async move {
                let result = storage::load_image_file(file).await;
                if image_request.try_get_value() != Some(request)
                    || image_panel.try_get_untracked() != Some(true)
                {
                    return;
                }
                image_loading.set(false);
                match result {
                    Ok(file) => {
                        if image_alt.with_untracked(|alt| alt.trim().is_empty()) {
                            let name = file
                                .name
                                .rsplit_once('.')
                                .map_or(file.name.as_str(), |(stem, _)| stem);
                            image_alt.set(name.to_string());
                        }
                        image_file.set(Some(file));
                        image_url.set(String::new());
                    }
                    Err(error) => image_error.set(Some(error)),
                }
            });
            return;
        }

        if let Some(number) = image_callout.get_untracked()
            && let Some(callback) = on_file.get_value()
        {
            // External uploads must go through the paired callout editor too.
            // Keep the destination live until the host answers or Escape cancels.
            image_request.update_value(|request| *request += 1);
            let request = image_request.get_value();
            image_loading.set(true);
            image_error.set(None);
            spawn_local(async move {
                let result = ask_page(&callback, &file).await;
                if image_request.try_get_value() != Some(request)
                    || image_panel.try_get_untracked() != Some(true)
                {
                    return;
                }
                image_loading.set(false);
                match result.and_then(|block| block.map(|block| {
                    apply_callout(callout_edit::Action::Attach { number, block })
                }).transpose()) {
                    Ok(Some(())) => close_image_panel(),
                    Ok(None) => {}
                    Err(error) => image_error.set(Some(error)),
                }
            });
            return;
        }
        let replacing = editing_image
            .get_untracked()
            .map(|block| (block, image_alt.get_untracked()));
        let after = image_position.get_untracked().map(|(_, end, _)| end);
        let list = image_list.get_untracked();
        close_image_panel();
        hand_over(vec![file], after, replacing, list);
    };

    // Both the host upload hook and the built-in panel use the placement
    // captured before opening a file picker can change the active element.
    let take_files = move |files: Vec<web_sys::File>, place: Option<wysiwyg::ImagePlacement>| {
        if hands_off_files {
            let after = place.map(|(_, end, _)| end);
            hand_over(files, after, None, None);
        } else {
            let several = files.len() > 1;
            if let Some(file) = files.into_iter().next() {
                show_image_panel(false, place);
                pick_file(file);
                if several {
                    notice.set(Some("Only the first file was added. Add the other files one at a time.".into()));
                }
            }
        }
    };

    // Clicking the wrapper a block already has takes it off again.
    let apply_wrapper = move |style: &'static str| {
        let wanted = match editing.get_untracked().and_then(|block| block.inside) {
            Some(current) if current == style => None,
            _ => Some(style),
        };

        if let Some(document) = preview_document(frame) {
            wysiwyg::set_wrapper(&document, source, wanted, &rerender);
        }
    };

    let insert_below = move |text: &'static str| {
        wysiwyg::insert_block_below(
            source,
            editing.get_untracked().map(|block| block.end),
            text,
            &rerender,
        );
    };

    let insert_page_break = move || {
        let at_end = editing.get_untracked().is_none_or(|block| {
            source.with_untracked(|src| {
                src.lines()
                    .skip(block.end)
                    .all(|line| line.trim().is_empty())
            })
        });
        insert_below(source::PAGE_BREAK);
        if at_end
            && mode.get_untracked() == Mode::Rich
            && let Some(document) = preview_document(frame)
        {
            source.with_untracked(|src| wysiwyg::focus_document_body(&document, src));
        }
    };

    let apply_column = move |add: bool| {
        if let Some(document) = preview_document(frame) {
            wysiwyg::table_column(&document, source, add, &rerender);
        }
    };

    // Reopens the panel over the image it came from, filled in with what is
    // already there.
    let edit_image = move |line: usize| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some((target, alt)) = wysiwyg::image_of(&document, line) else {
            return;
        };
        let current = source.get_untracked();
        let Some(layout) = source::image_layout(&current, line) else {
            notice.set(Some(
                "This image uses properties the editor could not read safely.".into(),
            ));
            return;
        };

        close_image_panel();
        close_link_panel();
        close_document_panel();
        close_insert_block();
        image_text_destinations.set(
            inline_image::figure_text_destinations(&current, line)
                .into_iter()
                .filter_map(|(placement, line)| {
                    document
                        .query_selector(&format!(
                            "p[contenteditable='true'][data-edit-line='{line}']"
                        ))
                        .ok()
                        .flatten()
                        .map(|_| placement)
                })
                .collect(),
        );
        image_anchor.set(
            block_properties::read(&current, line)
                .ok()
                .map(|properties| properties.anchor),
        );
        image_origin.set_value(current);
        let svg = image_origin
            .with_value(|original| media_properties::read_svg(original, line).unwrap_or_default());
        image_svg_initial.set_value(svg.clone());
        image_svg.set(svg);
        if target.starts_with("data:image/") {
            image_file.set(Some(PendingImage {
                name: "Embedded image".into(),
                data: target,
                file: None,
            }));
        } else {
            image_url.set(target);
        }
        image_alt.set(alt);
        image_layout.set(layout);
        editing_image.set(Some(line));
        notice.set(None);
        image_panel.set(true);
    };

    let can_repair_published_draft = move || {
        source.with_untracked(|current| {
            pdf_source.with_untracked(|draft| draft.as_ref() == Some(current))
                && preview_source.with_value(|shown| shown == current)
        })
    };
    let image_repairs = move |diagnostic: &str| {
        let mut repairs = Vec::new();
        if !can_repair_published_draft() {
            return repairs;
        }
        let warnings: Vec<_> = pdf_preview::missing_image_warnings(diagnostic).collect();
        if warnings.is_empty() {
            return repairs;
        }
        let Some(document) = preview_document(frame) else {
            return repairs;
        };
        let Ok(Some(base)) = document.base_uri() else {
            return repairs;
        };
        let Ok(project_url) = web_sys::Url::new(&base) else {
            return repairs;
        };
        let origin = project_url.origin();
        let Some(root) = assets_root.get_value() else {
            return repairs;
        };
        let figure = "div.imageblock[data-edit-image][data-edit-line]";
        let inline = "[data-edit-inline-macro]";
        let Ok(images) =
            document.query_selector_all(&format!("{figure} > .content img, {inline} img"))
        else {
            return repairs;
        };
        for index in 0..images.length() {
            let Some(node) = images.item(index) else {
                continue;
            };
            let image: Element = node.unchecked_into();
            let Some(src) = image.get_attribute("src") else {
                continue;
            };
            let Some(resolved) = web_sys::Url::new_with_base(&src, &base).ok() else {
                continue;
            };
            if resolved.origin() != origin {
                continue;
            }
            let path = resolved.pathname();
            let Some(relative) = path
                .strip_prefix(&root)
                .and_then(|path| js_sys::decode_uri_component(path).ok()?.as_string())
            else {
                continue;
            };
            if !warnings
                .iter()
                .any(|path| std::path::Path::new(path).ends_with(&relative))
            {
                continue;
            }
            let target = if let Some(block) = image.closest(figure).ok().flatten() {
                block
                    .get_attribute("data-edit-line")
                    .and_then(|line| line.parse().ok())
                    .filter(|&line| {
                        source
                            .with_untracked(|current| source::image_layout(current, line).is_some())
                    })
                    .map(MissingImageTarget::Figure)
            } else {
                image.closest(inline).ok().flatten().and_then(|token| {
                    let raw = crate::inline::macro_source(&token)?;
                    let fields = inline_authoring::parse(&raw)?;
                    if fields.kind != inline_authoring::InlineKind::Image {
                        return None;
                    }
                    let index = token.get_attribute("data-edit-inline-macro")?.parse().ok()?;
                    Some(MissingImageTarget::Inline(index))
                })
            };
            let Some(target) = target else { continue };
            let description = image.get_attribute("alt").filter(|text| !text.trim().is_empty())
                .or_else(|| relative.rsplit('/').next().map(str::to_owned))
                .unwrap_or_else(|| "image".into());
            repairs.push((target, format!("Edit {description}")));
        }
        repairs
    };

    let unresolved_link_repairs = move |diagnostic: &str| {
        let unresolved: Vec<_> = pdf_preview::unresolved_references(diagnostic).collect();
        if unresolved.is_empty() || !can_repair_published_draft() {
            return Vec::new();
        }
        link_actions.with_untracked(|links| {
            links.iter().filter_map(|control| {
                let link_controls::Action::EditInline(edit) = &control.action else { return None };
                let id = edit.href().strip_prefix('#')?;
                if !edit.is_cross_reference() || !unresolved.contains(&id) {
                    return None;
                }
                Some((edit.authored_range(), control.label.clone(), id.to_owned()))
            }).collect::<Vec<_>>()
        })
    };

    let open_delete_retarget =
        move |original, line, title, kind: DeleteRetargetKind, ids: Vec<String>| {
            let Some(document) = preview_document(frame) else {
                return;
            };
            let targets = ids
                .into_iter()
                .filter_map(|id| {
                    let element = document.get_element_by_id(&id)?;
                    let label = element
                        .text_content()
                        .map(|text| text.trim().to_owned())
                        .filter(|text| !text.is_empty())
                        .or_else(|| {
                            element
                                .query_selector("img[alt]")
                                .ok()??
                                .get_attribute("alt")
                        })
                        .unwrap_or_else(|| id.clone());
                    Some((id, label))
                })
                .collect::<Vec<_>>();
            if targets.is_empty() {
                notice.set(Some(format!(
                    "Links point to this {}. Add a link destination before deleting it.",
                    kind.label()
                )));
                return;
            }
            prepare_block_panel();
            delete_retarget.set(Some(DeleteRetarget {
                original,
                line,
                title,
                targets,
                kind,
            }));
        };

    let change_table_structure = move |action, toolbar_selection| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some((line, row, cell)) = wysiwyg::table_selection(&document).or(toolbar_selection) else {
            notice.set(Some("Select a table cell first.".into()));
            return;
        };
        let original = source.get_untracked();
        match table_structure::edit(&original, line, row, cell, action) {
            Ok((updated, row, cell)) => {
                notice.set(None);
                commit_structure(original, updated, Some(line), None);
                wysiwyg::focus_table_selection(&document, line, row, cell);
            }
            Err(error) => {
                let Some(ids) =
                    table_structure::table_removal_destinations(&original, line, row, cell, action)
                else {
                    notice.set(Some(error));
                    return;
                };
                let label = match action {
                    table_structure::TableAction::DeleteColumn => "column",
                    table_structure::TableAction::DeleteRow
                        if table_structure::available_actions(&original, line, row, cell).1 > 1 =>
                    {
                        "row group"
                    }
                    _ => "row",
                };
                open_delete_retarget(
                    original,
                    line,
                    format!("selected table {label}"),
                    DeleteRetargetKind::Table {
                        row,
                        cell,
                        action,
                        label,
                    },
                    ids,
                );
            }
        }
    };

    let delete_inline_anchor = move || {
        let Some((original, Some(raw), _)) = inline_target.get_value() else {
            return Err("Choose an anchor first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the anchor form.".into());
        }
        let deletion = inline_authoring::delete_inline_anchor(&original, &raw, None)?;
        if deletion.incoming && deletion.targets.is_empty() {
            return Err(
                "Links point to this anchor. Add another destination before deleting it.".into(),
            );
        }
        close_inline();
        if deletion.incoming {
            open_delete_retarget(
                original,
                deletion.line,
                deletion.label,
                DeleteRetargetKind::Anchor(raw),
                deletion.targets,
            );
        } else {
            commit_structure(
                original,
                deletion.source,
                Some(deletion.line),
                Some(deletion.line),
            );
        }
        Ok(())
    };

    let delete_footnote = move || {
        let Some((original, Some(raw), range)) = inline_target.get_value() else {
            return Err("Choose a footnote first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the footnote form.".into());
        }
        let fields = inline_authoring::parse(&raw).ok_or("Choose a footnote first.")?;
        let (next, line) = if fields.kind == inline_authoring::InlineKind::Footnote
            && !fields.secondary.is_empty()
        {
            inline_authoring::delete_named_footnote(&original, &raw)?
        } else {
            let selected = wysiwyg::inline_macro_occurrence(&range, &raw)
                .ok_or("The selected footnote mark could not be located.")?;
            inline_authoring::delete_footnote_mark(&original, &raw, selected)?
        };
        close_inline();
        commit_structure(original, next, Some(line), Some(line));
        Ok(())
    };

    let edit_shared_footnote = move || {
        let Some((original, Some(raw), range)) = inline_target.get_value() else {
            return Err("Choose a footnote reference first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the footnote form.".into());
        }
        let selected = wysiwyg::inline_macro_occurrence(&range, &raw)
            .ok_or("The selected footnote reference could not be located.")?;
        shared_footnote.set(Some(inline_authoring::SharedFootnoteText::at_reference(
            &original, &raw, selected,
        )?));
        Ok(())
    };

    let cancel_shared_footnote = move || {
        let reference = inline_target.with_value(|target| {
            let (_, _, range) = target.as_ref()?;
            range.start_container().ok()?.child_nodes().item(range.start_offset().ok()?)
        });
        close_inline();
        if let Some(reference) = reference.filter(Node::is_connected)
            && let Some(element) = reference.dyn_ref::<HtmlElement>()
        {
            let _ = element.focus();
        }
    };

    let apply_shared_footnote = move |text: Vec<String>| {
        let Some((original, _, _)) = inline_target.get_value() else {
            return Err("Choose a footnote reference first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the footnote form.".into());
        }
        let note = shared_footnote
            .get_untracked()
            .ok_or("Choose a shared footnote first.")?;
        let edited = note.update(&original, &text)?;
        if edited == original {
            cancel_shared_footnote();
        } else {
            close_inline();
            commit_structure(
                original,
                edited,
                Some(note.reference_line),
                Some(note.reference_line),
            );
        }
        Ok(())
    };

    let delete_inline_image = move || {
        let Some((original, Some(raw), range)) = inline_target.get_value() else {
            return Err("Choose an inline image first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the inline image form.".into());
        }
        let position = wysiwyg::inline_image_position(&range, &raw)
            .ok_or("Choose an image in an editable paragraph, heading, or table cell.")?;
        let (next, focus) = inline_image::delete_inline_image(&original, position, &raw)?;
        close_inline();
        commit_structure(original, next, Some(position.lines.start), focus);
        Ok(())
    };

    let remove_inline_index = move || {
        let Some((original, Some(raw), range)) = inline_target.get_value() else {
            return Err("Choose an index entry first.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close and reopen the index entry form.".into());
        }
        let selected = wysiwyg::inline_macro_occurrence(&range, &raw)
            .ok_or("The selected index entry could not be located.")?;
        let (next, line) = inline_authoring::remove_indexing(&original, &raw, selected)?;
        close_inline();
        commit_structure(original, next, Some(line), Some(line));
        Ok(())
    };

    let delete_block = move |line: usize| {
        if mode.get_untracked() != Mode::Rich {
            return;
        }
        let previous = source.get_untracked();
        match block_edit::preview_delete_block(&previous, line) {
            Ok(deletion) if !deletion.incoming.is_empty() => {
                open_delete_retarget(
                    previous,
                    line,
                    deletion.title,
                    DeleteRetargetKind::Block(deletion.edit.label),
                    deletion.surviving_targets,
                );
            }
            Ok(deletion) => {
                let edit = deletion.edit;
                notice.set(Some(format!("Removed {}", edit.label)));
                commit_structure(previous, edit.source, Some(line), edit.focus_line);
                if edit.focus_line.is_none()
                    && let Some(document) = preview_document(frame)
                {
                    wysiwyg::focus_document_body(&document, &source.get_untracked());
                }
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let delete_included_paragraph = move |element: Element| {
        if mode.get_untracked() != Mode::Rich {
            return;
        }
        let Some(workspace) = composition.get_value() else {
            return;
        };
        match included_targets
            .with_value(|targets| workspace.delete_body_paragraph(targets, &element))
        {
            Ok(()) => {
                notice.set(Some("Removed included paragraph.".into()));
                included_edits.set(!workspace.pending_saves().is_empty());
                included_changed.update(|value| *value += 1);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let drop_list_attachment = move |line, kind| {
        let previous = source.get_untracked();
        match list_edit::remove_attachment(&previous, line, kind) {
            Ok(Some(edit)) => {
                notice.set(None);
                commit_structure(previous, edit.source, Some(line), edit.focus_line);
                true
            }
            Ok(None) => false,
            Err(error) => {
                if block_edit::preview_delete_block(&previous, line)
                    .is_ok_and(|deletion| !deletion.incoming.is_empty())
                {
                    delete_block(line);
                } else {
                    notice.set(Some(error));
                }
                true
            }
        }
    };

    let drop_image = move || {
        let Some(block) = editing
            .get_untracked()
            .filter(|block| block.kind == wysiwyg::Kind::Image)
        else {
            return;
        };
        if drop_list_attachment(block.line, list_edit::Attachment::Image) {
            return;
        }
        delete_block(block.line);
    };

    let resize_image = move |line, width, height| {
        if mode.get_untracked() != Mode::Rich {
            return;
        }
        let current = source.get_untracked();
        match source::resize_image(&current, line, width, height) {
            Ok((next, focus)) => {
                commit_structure(current, next, Some(line), Some(focus));
                notice.set(None);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let drop_table = move || {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let Some(line) = wysiwyg::table_source_line(&document) else {
            return;
        };
        if drop_list_attachment(line, list_edit::Attachment::Table) {
            return;
        }
        delete_block(line);
    };

    let delete_section = move |line: usize| {
        if mode.get_untracked() != Mode::Rich {
            return;
        }
        let previous = source.get_untracked();
        let deletion = match section_edit::preview_delete_section(&previous, line) {
            Ok(deletion) => deletion,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        if !deletion.incoming.is_empty() {
            open_delete_retarget(
                previous,
                line,
                deletion.title,
                DeleteRetargetKind::Section,
                deletion.surviving_targets,
            );
            return;
        }
        let prompt = crate::i18n::action("Delete ‘{}’ and all its contents?").replace("{}", &deletion.title);
        if window().confirm_with_message(&prompt).unwrap_or(false)
            && source.with_untracked(|current| current == &previous)
        {
            if let Some(handle) = render_timer.get_value() {
                handle.clear();
            }
            let before_typing = settled.get_untracked();
            if before_typing != previous {
                record_edit(
                    before_typing,
                    editing.get_untracked().map(|block| block.line),
                );
            }
            record_edit(previous, Some(line));
            notice.set(None);
            settled.set(deletion.source.clone());
            source.set(deletion.source);
            rerender(deletion.focus_line);
            if deletion.focus_line.is_none()
                && let Some(document) = preview_document(frame)
            {
                wysiwyg::focus_document_body(&document, &source.get_untracked());
            }
        }
    };

    let delete_and_retarget = move |target: String| {
        let Some(request) = delete_retarget.get_untracked() else {
            return Err("Select the content to delete first.".into());
        };
        if source.with_untracked(|current| current != &request.original) {
            return Err(
                "The document changed. Close this form and select the content again.".into(),
            );
        }
        let removing_contents = matches!(&request.kind, DeleteRetargetKind::Contents);
        let (next, focus_line, table_focus) = match request.kind {
            DeleteRetargetKind::Contents => (
                toc::retarget_and_remove(&request.original, &target)?, None, None,
            ),
            DeleteRetargetKind::Section => {
                let edit = section_edit::retarget_and_delete_section(
                    &request.original,
                    request.line,
                    &target,
                )?;
                (edit.source, edit.focus_line, None)
            }
            DeleteRetargetKind::Block(_) => {
                let edit = block_edit::retarget_and_delete_block(
                    &request.original,
                    request.line,
                    &target,
                )?;
                (edit.source, edit.focus_line, None)
            }
            DeleteRetargetKind::Anchor(raw) => {
                let edit =
                    inline_authoring::delete_inline_anchor(&request.original, &raw, Some(&target))?;
                (edit.source, Some(edit.line), None)
            }
            DeleteRetargetKind::Table {
                row, cell, action, ..
            } => {
                let (updated, row, cell) = table_structure::retarget_and_delete_table_structure(
                    &request.original,
                    (request.line, row, cell),
                    action,
                    &target,
                )?;
                (updated, None, Some((row, cell)))
            }
        };
        close_block_properties();
        notice.set(None);
        commit_structure(request.original, next, Some(request.line), focus_line);
        if let Some((row, cell)) = table_focus
            && let Some(document) = preview_document(frame)
        {
            wysiwyg::focus_table_selection(&document, request.line, row, cell);
        } else if removing_contents
            && let Some(document) = preview_document(frame)
        {
            source.with_untracked(|src| wysiwyg::focus_document_body(&document, src));
        }
        Ok::<(), String>(())
    };

    let move_section = move |line: usize, direction| {
        let previous = source.get_untracked();
        match section_edit::move_section(&previous, line, direction) {
            Ok(edit) => {
                notice.set(None);
                commit_structure(previous, edit.source, Some(line), edit.focus_line);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let choose_section_parent = move |line| {
        let Some(content) = preview_content(frame) else { return };
        let original = source.get_untracked();
        let candidate_lines = section_edit::move_parent_lines(&original, line);
        let targets = document_outline(&content).into_iter()
            .filter_map(|(line, _, title)| candidate_lines.contains(&line).then_some((line, title)))
            .collect::<Vec<_>>();
        if targets.is_empty() {
            notice.set(Some("There is no other section with room for this section and its subsections.".into()));
            return;
        }
        prepare_block_panel();
        section_parent_choice.set(Some(SectionParentChoice { original, line, targets }));
    };

    let open_placed_contents = move || {
        let original = source.get_untracked();
        let Some(properties) = toc::macro_properties(&original) else {
            notice.set(Some("The placed table of contents could not be located in the original document.".into()));
            return;
        };
        prepare_block_panel();
        placed_contents_panel.set(Some((original, properties)));
    };

    let apply_placed_contents = move |properties| {
        let Some((original, _)) = placed_contents_panel.get_untracked() else {
            return Err("Open the placed contents properties again.".into());
        };
        if source.with_untracked(|current| current != &original) {
            return Err("The document changed. Close the form and reopen the contents properties.".into());
        }
        let edited = toc::apply_macro_properties(&original, &properties)?;
        close_block_properties();
        if edited != original {
            commit_structure(original, edited, None, None);
        }
        Ok(())
    };

    let move_into_section = move |line, parent| {
        let Some(request) = section_parent_choice.get_untracked() else {
            return Err("Choose the section to move again.".to_string());
        };
        if line != request.line || source.with_untracked(|src| src != &request.original) {
            return Err("The document changed. Close this form and choose the section to move again.".into());
        }
        let edit = section_edit::move_into(&request.original, line, parent)?;
        close_block_properties();
        commit_structure(request.original, edit.source, Some(line), edit.focus_line);
        Ok(())
    };

    let promote_section = move |line| {
        let original = source.get_untracked();
        match section_edit::promote(&original, line) {
            Ok(edit) => {
                notice.set(None);
                commit_structure(original, edit.source, Some(line), edit.focus_line);
            }
            Err(message) => notice.set(Some(message)),
        }
    };

    let move_block = move |line: usize, direction| {
        let previous = source.get_untracked();
        match block_edit::move_block(&previous, line, direction) {
            Ok(edit) => {
                notice.set(None);
                commit_structure(previous, edit.source, Some(line), edit.focus_line);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let duplicate_block = move |line: usize| {
        let previous = source.get_untracked();
        match block_edit::duplicate_block(&previous, line) {
            Ok(edit) => {
                notice.set(None);
                commit_structure(previous, edit.source, Some(line), edit.focus_line);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let move_included_paragraph = move |direction| {
        let Some(workspace) = composition.get_value() else {
            return;
        };
        let Some(active) = preview_document(frame).and_then(|document| document.active_element())
        else {
            return;
        };
        match included_targets
            .with_value(|targets| workspace.move_body_paragraph(targets, &active, direction))
        {
            Ok(changed) => {
                notice.set(None);
                if changed {
                    included_edits.set(!workspace.pending_saves().is_empty());
                    included_changed.update(|value| *value += 1);
                }
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let move_included_section = move |direction| {
        let Some(workspace) = composition.get_value() else {
            return;
        };
        let Some(active) = preview_document(frame).and_then(|document| document.active_element())
        else {
            return;
        };
        match included_targets
            .with_value(|targets| workspace.move_owned_section(targets, &active, direction))
        {
            Ok(()) => {
                notice.set(None);
                included_edits.set(!workspace.pending_saves().is_empty());
                included_changed.update(|value| *value += 1);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let delete_included_section = move |element: Element| {
        let Some(workspace) = composition.get_value() else {
            return;
        };
        let edit = match included_targets
            .with_value(|targets| workspace.preview_delete_owned_section(targets, &element))
        {
            Ok(edit) => edit,
            Err(error) => {
                notice.set(Some(error));
                return;
            }
        };
        let prompt = crate::i18n::action("Delete ‘{}’ and all its contents?").replace("{}", &edit.title);
        if window().confirm_with_message(&prompt).unwrap_or(false) {
            match workspace.delete_owned_section(edit) {
                Ok(()) => {
                    notice.set(Some("Removed included section.".into()));
                    included_edits.set(!workspace.pending_saves().is_empty());
                    included_changed.update(|value| *value += 1);
                }
                Err(error) => notice.set(Some(error)),
            }
        }
    };

    let duplicate_included_paragraph = move || {
        let Some(workspace) = composition.get_value() else {
            return;
        };
        let Some(active) = preview_document(frame).and_then(|document| document.active_element())
        else {
            return;
        };
        match included_targets
            .with_value(|targets| workspace.duplicate_body_paragraph(targets, &active))
        {
            Ok(()) => {
                notice.set(None);
                included_edits.set(!workspace.pending_saves().is_empty());
                included_changed.update(|value| *value += 1);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let edit_selected_list_item = move |selection: list_edit::ListSelection, action| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        let previous = source.get_untracked();
        match list_edit::edit_item(&previous, &selection, action) {
            Ok(edit) => {
                notice.set(None);
                commit_structure(
                    previous,
                    edit.source,
                    Some(selection.list_line),
                    edit.focus_line,
                );
                if let Some(selection) = edit.selection {
                    if matches!(
                        action,
                        list_edit::ListAction::InsertBefore | list_edit::ListAction::InsertAfter
                    ) {
                        wysiwyg::select_list_item_text(&document, &selection);
                    } else {
                        wysiwyg::focus_list_item(&document, &selection);
                    }
                }
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let edit_included_list_item = move |location: include_edit::compose::OwnedLine, action| {
        let Some(workspace) = composition.get_value() else {
            return;
        };
        match workspace.edit_list_structure(&location, action) {
            Ok(()) => {
                notice.set(None);
                included_edits.set(!workspace.pending_saves().is_empty());
                included_changed.update(|value| *value += 1);
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let edit_list_item = move |action| {
        if let Some(document) = preview_document(frame)
            && wysiwyg::has_compound_data_list_item(&document)
        {
            notice.set(wysiwyg::organize_data_table_list_item(&document, source, action, &commit_structure).err());
            return;
        }
        let Some(selection) =
            preview_document(frame).and_then(|document| wysiwyg::selected_list_item(&document))
        else {
            notice.set(Some("Place the caret inside a list item first.".into()));
            return;
        };
        edit_selected_list_item(selection, action);
    };

    let apply_task = move |done: Option<bool>| {
        let Some(document) = preview_document(frame) else {
            return;
        };
        if !editing
            .get_untracked()
            .is_some_and(|block| block.kind == wysiwyg::Kind::ListItemText)
        {
            wysiwyg::set_task(&document, source, done, &rerender);
            return;
        }
        let Some(selection) = wysiwyg::selected_list_item(&document) else {
            return;
        };
        let previous = source.get_untracked();
        match list_edit::set_item_task(&previous, &selection, done) {
            Ok(edit) => {
                notice.set(None);
                if previous != edit.source {
                    commit_structure(
                        previous,
                        edit.source,
                        Some(selection.list_line),
                        edit.focus_line,
                    );
                    wysiwyg::focus_list_item(&document, &selection);
                }
            }
            Err(error) => notice.set(Some(error)),
        }
    };

    let apply_indent = move |outdent: bool| {
        if let Some(document) = preview_document(frame) {
            notice.set(wysiwyg::reindent_focused(&document, source, outdent, &commit_structure).err());
        }
    };

    let insert_list_item = move |after: bool| {
        let inserted = preview_document(frame)
            .and_then(|document| wysiwyg::insert_list_item(&document, after));
        if inserted.is_none() {
            notice.set(Some("Place the caret inside a list item first.".into()));
        }
    };

    let cancel_checklist = move || {
        let target = list_origin.get_value();
        close_block_properties();
        if let Some((previous, selection)) = target
            && source.with_untracked(|current| current == &previous)
            && let Some(document) = preview_document(frame)
        {
            wysiwyg::focus_list_item(&document, &selection);
        }
    };

    let apply_checklist = move |keep_status: bool| -> Result<(), String> {
        let (ordered, _, _) = checklist_panel.get_untracked().ok_or("Select a checklist first.")?;
        let (previous, selection) = list_origin.get_value().ok_or("Select a checklist first.")?;
        if source.with_untracked(|current| current != &previous) {
            return Err("The checklist changed. Close this form and select the list again.".into());
        }
        let edit = list_edit::convert_checklist(&previous, &selection, ordered, keep_status)?;
        close_block_properties();
        notice.set(None);
        commit_structure(previous, edit.source, Some(selection.list_line), edit.focus_line);
        if let Some(target) = edit.selection
            && let Some(document) = preview_document(frame)
        {
            wysiwyg::focus_list_item(&document, &target);
        }
        Ok(())
    };

    // Both editable lists and individual projected item hosts can contain
    // tasks. Ask how to retain their state before changing any marker.
    let apply_list = move |ordered: bool| {
        if let Some(block) = editing.get_untracked()
            && let Some(document) = preview_document(frame)
            && (block.kind == wysiwyg::Kind::ListItemText
                || matches!(block.kind, wysiwyg::Kind::List { .. })
                    && document.active_element().is_some_and(|host| {
                        host.matches("ul.checklist").unwrap_or(false)
                            || host.query_selector("ul.checklist").ok().flatten().is_some()
                    }))
        {
            let Some(selection) = wysiwyg::selected_list_item(&document) else {
                notice.set(Some("Place the caret inside the list item first.".into()));
                return;
            };
            let previous = source.get_untracked();
            match list_edit::task_counts(&previous, &selection) {
                Ok(Some((done, total))) => {
                    close_document_panel();
                    close_attributes();
                    close_find();
                    close_inline();
                    close_link_panel();
                    close_image_panel();
                    close_insert_block();
                    close_table_properties();
                    close_block_properties();
                    list_origin.set_value(Some((previous, selection)));
                    checklist_panel.set(Some((ordered, done, total)));
                    return;
                }
                Ok(None) => {}
                Err(message) => {
                    notice.set(Some(message));
                    return;
                }
            }
            match list_edit::convert_list(&previous, &selection, ordered) {
                Ok(edit) => {
                    notice.set(None);
                    commit_structure(previous, edit.source, Some(selection.list_line), edit.focus_line);
                    if let Some(target) = edit.selection {
                        wysiwyg::focus_list_item(&document, &target);
                    }
                }
                Err(error) => notice.set(Some(error)),
            }
            return;
        }
        let marker = match editing.get_untracked().map(|block| block.kind) {
            Some(wysiwyg::Kind::List { ordered: current }) if current == ordered => None,
            _ => Some(if ordered { '.' } else { '*' }),
        };

        if let Some(document) = preview_document(frame) {
            wysiwyg::set_list(&document, source, marker, &rerender);
        }
    };

    // A panel points at something in the document — a block, or a selection —
    // so the rendering is held still for as long as one is open.
    Effect::new(move |_| {
        let open = image_panel.get()
            || link_panel.get()
            || document_panel.get().is_some()
            || publishing_panel.with(Option::is_some)
            || insert_block_panel.get()
            || table_properties.with(Option::is_some)
            || cell_properties.with(Option::is_some)
            || inline_panel.with(Option::is_some)
            || attributes_open.get()
            || find_open.get()
            || block_panel.with(Option::is_some)
            || delete_retarget.with(Option::is_some)
            || section_parent_choice.with(Option::is_some)
            || placed_contents_panel.with(Option::is_some)
            || named_style_panel.with(Option::is_some)
            || list_panel.with(Option::is_some)
            || checklist_panel.with(Option::is_some)
            || callout_panel.with(Option::is_some)
            || term_panel.with(Option::is_some)
            || description_layout.with(Option::is_some)
            || description_entry_panel.with(Option::is_some)
            || media_panel.with(Option::is_some)
            || equation_panel.with(Option::is_some)
            || diagram_panel.with(Option::is_some)
            || container_panel.with(Option::is_some)
            || keep_quote_credit.get()
            || paragraph_panel.with(Option::is_some)
            || break_panel.with(Option::is_some)
            || condition_panel.with(Option::is_some)
            || tag_panel.with(Option::is_some)
            || comment_panel.with(Option::is_some)
            || passthrough_panel.with(Option::is_some)
            || variant_panel.with(Option::is_some)
            || inactive_conditions.with(Option::is_some)
            || include_panel.with(Option::is_some)
            || bibliography_panel.with(Option::is_some)
            || style_panel.with(Option::is_some);
        if let Some(document) = preview_document(frame) {
            wysiwyg::hold(&document, open);
        }
        preview_held.set_value(open);
        if !open && heading_refresh_pending.get_value() {
            set_timeout(refresh_proved_headings, Duration::ZERO);
        }
    });

    Effect::new(move |_| {
        if document_panel.get().is_some()
            && let Some(input) = document_title.get()
        {
            let _ = input.focus();
        }
    });

    Effect::new(move |_| {
        if link_panel.get() {
            if !link_picker_open() {
                if let Some(input) = link_destination.get() {
                    let _ = input.focus();
                }
            } else if let Some(picker) = link_picker.get() {
                let _ = picker.focus();
            }
        }
    });

    // Show in the document itself where a new block would land.
    Effect::new(move |_| {
        let target = if image_panel.get() {
            image_position.get()
        } else if insert_block_panel.get() {
            insert_block_position.get()
        } else {
            None
        };
        if let Some(document) = preview_document(frame) {
            wysiwyg::mark_insertion_point(&document, target.map(|(line, _, _)| line));
        }
    });

    Effect::new(move |_| {
        if image_panel.get()
            && let Some(button) = choose_image.get()
        {
            let _ = button.focus();
        }
    });

    // Render whenever the source settles, the mode changes, or the iframe
    // becomes ready.
    Effect::new(move |_| {
        settled.track();
        let current_mode = mode.get();
        if !preview_ready.get()
            || preview_document(frame)
                .and_then(|document| document.active_element())
                .is_some_and(|element| {
                    // Settling a main-document edit can coincide with focus
                    // moving into a child file. Keep its live caret intact.
                    (current_mode == Mode::Rich && (element.has_attribute("data-included-text")
                        || element.has_attribute(include_edit::compose::INCLUDED_TASK)))
                        || element.has_attribute(wysiwyg::TOC_TITLE) || link_controls::has_focus(&element)
                })
        {
            return;
        }
        if preview_mode.with_value(|shown| *shown == Some(current_mode))
            && preview_source.with_value(|shown| source.with_untracked(|current| shown == current))
            && preview_content(frame)
                .is_some_and(|content| content.has_attribute("data-editor-rendered"))
        {
            return;
        }
        if let Some(block) = editing.get_untracked() {
            // Section titles also appear in generated navigation. Refresh that
            // output after a pause while keeping the writer's selection.
            if preview_held.get_value() || !matches!(block.kind, wysiwyg::Kind::Heading(_)) {
                return;
            }
            let Some(document) = preview_document(frame) else { return };
            let Some(heading) = document.active_element() else { return };
            if heading.text_content().is_none_or(|title| title.trim().is_empty()) {
                return;
            }
            let Some(selection) = find_text::BlockSelection::capture(&document, &heading) else { return };
            rerender(None);
            if let Some(content) = preview_content(frame)
                && let Ok(Some(heading)) = content.query_selector(&format!("[data-edit-line=\"{}\"][data-edit-level]", block.line))
                && selection.restore(&document, &heading).is_none()
            {
                wysiwyg::focus_end(&document, &heading);
            }
            return;
        }

        rerender(None);

        // The new DOM has new scroll targets, so a sync from before the render
        // is stale. Re-follow the caret, but only while the user is actually
        // typing — otherwise this would yank the preview away from someone who
        // is just reading it.
        if editor_has_focus(textarea) {
            sync_cursor(textarea, frame, source, last_line, Force::Yes);
        }
    });

    let on_preview_load: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(document) = preview_document(frame)
            && let Some(content) = document.get_element_by_id("content")
        {
            attach_preview_clicks(&document, textarea, source, mode, notice, move |target| {
                if folder_picker {
                    choose_folder(target);
                } else if browse_documents && local_filename.with_untracked(Option::is_some) {
                    browsing_documents.set(true);
                } else {
                    return false;
                }
                true
            });
            let described = document.clone();
            wysiwyg::listen(&document, "focusin", move |_: Event| {
                active_description_entry.set(described.active_element().as_ref().and_then(
                    |element| {
                        let selection = wysiwyg::description_entry_selection(element)?;
                        let alternate = element.has_attribute(wysiwyg::DESCRIPTION_ALTERNATE_TERM);
                        Some((selection, alternate))
                    },
                ));
            });
            if project_composition {
                wysiwyg::listen(&document, "focusout", move |_: Event| {
                    if heading_refresh_pending.get_value() {
                        set_timeout(refresh_proved_headings, Duration::ZERO);
                    }
                });
            }
            if project_editing {
                let focus_document = document.clone();
                wysiwyg::listen(&document, "focusin", move |_: web_sys::Event| {
                    let active = focus_document.active_element();
                    active_included_code.set(active.as_ref().is_some_and(|active| {
                        active.has_attribute(include_edit::compose::INCLUDED_CODE)
                    }));
                    active_included_paragraph.set(active.as_ref().is_some_and(|active| {
                        active.has_attribute(include_edit::compose::INCLUDED_PARAGRAPH)
                    }));
                    active_included_section.set(active.as_ref().is_some_and(|active| {
                        active.has_attribute(include_edit::compose::INCLUDED_SECTION)
                    }));
                    let item = active.and_then(|element| {
                        element
                            .closest("li[data-edit-included-item]")
                            .ok()
                            .flatten()
                    });
                    active_included_item.set(item.and_then(|item| {
                        included_targets.with_value(|targets| {
                            targets
                                .iter()
                                .find(|target| target.matches_list_element(&item))
                                .cloned()
                        })
                    }));
                });
            }
            // In an assembled document the most recent change can belong
            // to a different file than the focused element. Capture shortcuts
            // before a native contenteditable region consumes them locally.
            if project_editing {
                let keys = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
                    if composed.get_untracked() && local_filename.with_untracked(Option::is_none)
                        && mode.get_untracked() == Mode::Rich && !event.is_composing()
                        && (event.ctrl_key() || event.meta_key()) && !event.alt_key()
                        && event.key().eq_ignore_ascii_case("z")
                    {
                        event.prevent_default();
                        event.stop_immediate_propagation();
                        travel(!event.shift_key());
                    }
                }).into_js_value();
                let _ = document.add_event_listener_with_callback_and_bool("keydown", keys.unchecked_ref(), true);
            }
            wysiwyg::listen(&document, "mousedown", move |_: MouseEvent| {
                command_menu::leave(bar);
            });
            wysiwyg::listen(&document, "focusin", move |_: Event| {
                command_menu::leave(bar);
                if shows_outline {
                    find_outline_part();
                    follow_outline();
                }
            });
            if shows_outline {
                for change in ["input", "focusout"] {
                    wysiwyg::listen(&document, change, move |_: Event| follow_outline());
                }
            }
            wysiwyg::listen(&document, "keydown", move |event: KeyboardEvent| {
                if command_menu::from_canvas(bar, &event) || dismiss_image_on_escape(&event) {
                    event.stop_immediate_propagation();
                }
            });
            if handles_save {
                wysiwyg::listen(&document, "keydown", move |event: KeyboardEvent| save_shortcut(&event));
            }
            if toolbar.shows(Item::FindReplace) {
                wysiwyg::listen(&document, "keydown", move |event: KeyboardEvent| {
                    if mode.get_untracked() == Mode::Rich
                        && (event.ctrl_key() || event.meta_key())
                        && !event.alt_key()
                        && !event.shift_key()
                        && event.key().eq_ignore_ascii_case("f")
                    {
                        event.prevent_default();
                        open_find();
                    }
                });
            }
            link_controls::attach(&document, move |action| match action {
                link_controls::LocalAction::EditLink(index) => open_existing_links(Some(index)),
                link_controls::LocalAction::EditInclude(line) => open_include(Some(line)),
                link_controls::LocalAction::OpenInclude(line) => {
                    let target = source.with_untracked(|src| include_edit::resolved_project_target(src, line));
                    let url = resources.get_value().and_then(|r| r.url(&owner_path.get_value()?, target.as_deref()?));
                    if local_filename.with_untracked(Option::is_none) && url.as_deref().is_some_and(open_document) {
                        return;
                    }
                    if folder_picker {
                        choose_folder(target.as_deref().unwrap_or_default());
                    } else if browse_documents && local_filename.with_untracked(Option::is_some) {
                        browsing_documents.set(true);
                    } else {
                        open_include(Some(line));
                    }
                }
                link_controls::LocalAction::RemoveInclude(line) => {
                    let original = source.get_untracked();
                    match include_edit::remove(&original, line) {
                        Ok((updated, focus)) => {
                            let prompt = crate::i18n::action("Remove this reference from the document? The included file will stay in the project.");
                            if window().confirm_with_message(prompt).unwrap_or(false) {
                                commit_structure(original, updated, None, focus);
                            }
                        }
                        Err(message) => notice.set(Some(message)),
                    }
                }
                link_controls::LocalAction::EditDisclosure(line) => open_block_properties(line),
                link_controls::LocalAction::EditBibliographyEntry(item) => {
                    if let Some(selection) = wysiwyg::list_item_selection(&item) {
                        open_bibliography(Some(selection));
                    }
                }
                link_controls::LocalAction::EditImage(line) => edit_image(line),
                link_controls::LocalAction::ResizeImage {
                    line,
                    width,
                    height,
                } => resize_image(line, width, height),
                link_controls::LocalAction::EditMedia(line) => edit_media(line),
                link_controls::LocalAction::EditEquation(line) => open_equation(Some(line)),
                link_controls::LocalAction::EditDiagram(line, kind) => {
                    open_diagram(Some(line), kind)
                }
                link_controls::LocalAction::EditTable(line) => open_table_properties(line),
                link_controls::LocalAction::EditDocumentDetails => {
                    open_document_panel(DocumentPanel::Settings)
                }
                link_controls::LocalAction::RemoveContents => {
                    let original = source.get_untracked();
                    match toc::remove(&original) {
                        Ok(toc::Removal::Removed(edited)) => {
                            commit_structure(original, edited, None, None);
                            if let Some(document) = preview_document(frame) {
                                source.with_untracked(|src| wysiwyg::focus_document_body(&document, src));
                            }
                        }
                        Ok(toc::Removal::Linked(destinations)) => open_delete_retarget(
                            original, 1, "Table of contents".into(), DeleteRetargetKind::Contents, destinations,
                        ),
                        Err(message) => notice.set(Some(message.into())),
                    }
                }
                link_controls::LocalAction::EditInline(index) => edit_inline(index),
                link_controls::LocalAction::EditDescriptionTerm(line) => {
                    open_description_term(line)
                }
                link_controls::LocalAction::DeleteDescriptionEntry(selection) => {
                    if let Err(message) =
                        edit_description_entry(selection, list_edit::DescriptionAction::Delete)
                    {
                        notice.set(Some(message));
                    }
                }
                link_controls::LocalAction::EditPlainPassthrough(line) => {
                    open_plain_passthrough(line)
                }
                link_controls::LocalAction::EditDescriptionLayout(line) => {
                    open_description_layout(line)
                }
                link_controls::LocalAction::DeleteSection(line) => delete_section(line),
                link_controls::LocalAction::DeleteIncludedSection(element) => {
                    delete_included_section(element)
                }
                link_controls::LocalAction::DeleteBlock(line) => delete_block(line),
                link_controls::LocalAction::DeleteIncludedParagraph(element) => {
                    delete_included_paragraph(element)
                }
                link_controls::LocalAction::DeleteListItem(item) => {
                    if item.has_attribute(include_edit::compose::INCLUDED_LIST_ITEM) {
                        if let Some(location) = included_targets.with_value(|targets| {
                            targets
                                .iter()
                                .find(|target| target.matches_list_element(&item))
                                .cloned()
                        }) {
                            edit_included_list_item(location, list_edit::ListAction::Delete);
                        }
                    } else if let Some(selection) = wysiwyg::list_item_selection(&item) {
                        edit_selected_list_item(selection, list_edit::ListAction::Delete);
                    }
                }
            });
            attach_toc_title(&document, source, toc_title);
            if let Err(error) = style::adopt(&document, &preview_style(), PREVIEW_STYLE_ID) {
                web_sys::console::error_1(&error);
            }
            carry_theme(frame);

            wysiwyg::attach(
                &document,
                content,
                source,
                editing,
                wysiwyg::Hooks {
                    settle_editing_block: Callback::new(settle_editing_block),
                    rerender,
                    rendered_source: preview_source,
                    travel,
                    on_files: take_files,
                    any_file: hands_off_files,
                    editable: move || mode.get_untracked() == Mode::Rich,
                    commit_structure,
                    notice,
                    table_range,
                },
            );
        }

        preview_ready.set(true);
    });

    view! {
        <Show when=move || !toolbar.is_empty(is_rich())>
        <div class="toolbar workspace-bar" class:pdf-hidden=pdf_open role="toolbar" aria-label=tr("Formatting") aria-keyshortcuts="Alt+F10"
            data-tab-name=filename
            data-tab-path=move || local_filename.with(Option::is_none).then(|| owner_path.get_value()).flatten()
            data-tab-modified=move || (modified() || included_edits.get()).to_string()
            data-tab-saving=move || (project_saving.get() || included_saving.get()).to_string()
            data-tab-pdf=move || (tabbed_pdf && pdf_present()).then(|| if pdf_background.get() { "background" } else { "active" })
            on:showpdf=move |_: Event| pdf_background.set(false)
            on:hidepdf=move |_: Event| pdf_background.set(true)
            on:closepdf=move |_: Event| { let _ = close_pdf(); }
            on:downloaded=move |event: web_sys::CustomEvent| {
                // Only the desktop app reports this. A browser shows its own list.
                let detail = event.detail();
                let path = js_sys::Reflect::get(&detail, &"path".into()).ok().and_then(|path| path.as_string());
                let saved = js_sys::Reflect::get(&detail, &"saved".into()).is_ok_and(|saved| saved.is_truthy());
                if !saved && local_filename.with_untracked(Option::is_some) {
                    saved_source.set(None);
                }
                notice.set(Some(match path.filter(|_| saved) {
                    Some(path) => format!("Saved a copy to {path}"),
                    None if saved => "Saved a copy to the download folder.".into(),
                    None => "Could not save the copy. Try again.".into(),
                }));
            }
            node_ref=bar on:click=move |event| command_menu::click(bar, event)
            on:keydown=move |event| command_menu::key(bar, event)
        >
            <div class="file-row">
                {toolbar.shows(Item::Brand).then(|| view! {
                    {(!browse_documents && !folder_picker).then(|| view! {
                        <span class="brand"><span class="brand-mark">{icon("brand")}</span>"AsciiDoc"</span>
                    })}
                })}
                {folder_picker.then(|| view! {
                    <button class="button project-browser" type="button" aria-haspopup="dialog"
                        title=tr("Open a folder of documents and the files they use")
                        on:click=move |_| choose_folder("")>
                        {icon("folder")}<span>{tr("Open project")}</span>{icon("chevron")}
                    </button>
                })}
                {browse_documents.then(|| view! {
                    <div class="project-anchor" node_ref=project_anchor>
                    <button class="button project-browser" type="button" node_ref=project_button
                        title=tr("Open project document") aria-label=tr("Open project document")
                        aria-expanded=move || browsing_documents.get().to_string()
                        on:click=move |_| {
                            if browsing_documents.get_untracked() { close_browser(()); }
                            else { prepare_block_panel(); browsing_documents.set(true); }
                        }>
                        {icon("folder")}<span>{project_name.get_value()}</span>{icon("chevron")}
                    </button>
                    <Show when=move || browsing_documents.get()>
                        <section class="project-popup" aria-label=tr("Open project document")>
                            <ProjectFileChooser owner=owner_path.get_value().unwrap_or_default() kind=project::ProjectFileKind::Open
                                insert_image=Callback::new(move |target| {
                                    close_browser(());
                                    open_image_panel(false);
                                    select_project_image(target);
                                })
                                choose=Callback::new(move |target: String| {
                                    let url = resources.get_value().and_then(|r| r.url(&owner_path.get_value()?, &target));
                                    if let Some(url) = url && open_document(&url) {
                                        close_browser(());
                                    } else {
                                        notice.set(Some("Unable to open the selected project document.".into()));
                                    }
                                }) cancel=Callback::new(close_browser) />
                            <Show when=move || local_filename.with(Option::is_some)>
                                <p>{tr("Choose a document in this project to load the files it includes and its images. Your separate draft stays here.")}</p>
                            </Show>
                            {(desktop && crate::browser_folder::available()).then(|| view! {
                                <button class="button switch-project" type="button" on:click=move |_| {
                                    close_browser(());
                                    choose_folder("");
                                }>{icon("folder")}{tr("Open another project…")}</button>
                            })}
                        </section>
                    </Show>
                    </div>
                })}
                {toolbar.shows(Item::Brand).then(|| view! {
                    <span class="file-name" title=filename>{filename}</span>
                })}
                <div class="spacer"></div>
                {toolbar.shows(Item::Mode).then(|| view! {
                    <div class="modes" role="group" aria-label=tr("Editing mode")>
                        <button
                            class="button"
                            aria-pressed=move || is_rich().to_string()
                            class:active=is_rich
                            on:click=move |_| mode.set(Mode::Rich)
                        >
                            {tr("Rich text")}
                        </button>
                        <button
                            class="button"
                            aria-pressed=move || (!is_rich()).to_string()
                            class:active=move || mode.get() == Mode::Source
                            on:click=move |_| {
                                if link_panel.get_untracked() {
                                    close_link_panel();
                                }
                                close_insert_block();
                                close_document_panel();
                                mode.set(Mode::Source);
                            }
                        >
                            {tr("Source")}
                        </button>
                    </div>
                })}
                <div class="file-actions tools">
                    {toolbar.shows(Item::NewDocument).then(|| view! {
                        <button class="button" title=tr("New document") aria-label=tr("New document") on:click=move |_| open_document_panel(DocumentPanel::New)>
                            {icon("file-plus")}<span>{tr("New document")}</span>
                        </button>
                    })}
                    <Show when=move || toolbar.shows(Item::Open)>
                        <label class="button" title=tr("Open a single file") tabindex="0" role="button"
                            aria-label=tr(if folder_picker || browse_documents { "Open file" } else { "Open" })
                            on:keydown=move |event: KeyboardEvent| {
                                if matches!(event.key().as_str(), "Enter" | " ") {
                                    event.prevent_default();
                                    let label: HtmlElement = event_target(&event);
                                    label.click();
                                }
                            }>
                            {icon("document")}<span>{tr(if folder_picker || browse_documents { "Open file" } else { "Open" })}</span>
                            <input
                                type="file"
                                accept=".adoc,.asciidoc,.asc,.txt"
                                on:change=move |ev| {
                                    let input: HtmlInputElement = event_target(&ev);
                                    if let Some(file) = input.files().and_then(|f| f.get(0)) {
                                        if link_panel.get_untracked() {
                                            close_link_panel();
                                        }
                                        close_document_panel();
                                        let name = file.name();
                                        input.set_value("");
                                        storage::read_file(&file, move |text| {
                                            if separate_tab() {
                                                open_file_tab(&name, &text, false);
                                                return;
                                            }
                                            if !can_replace_document() { return; }
                                            let blank = text.trim().is_empty();
                                            replace_document(text, name.clone(), true);
                                            if blank && mode.get_untracked() == Mode::Rich
                                                && let Some(document) = preview_document(frame)
                                            {
                                                source.with_untracked(|src| wysiwyg::focus_document_body(&document, src));
                                            }
                                        });
                                    }
                                }
                            />
                        </label>
                    </Show>
                    {toolbar.shows(Item::ExportHtml).then(|| view! {
                        <button
                            class="button icon" aria-label=tr("Export .html") title=tr("Export .html")
                            on:click=move |_| {
                                let html = render::render_standalone(&source.get_untracked());
                                storage::download("document.html", "text/html", &html);
                            }
                        >
                            {icon("export")}
                        </button>
                    })}
                    <Show when=move || is_rich() && (standalone() || can_toggle_references()) && has_includes()>
                        <button class="button include-view" class:active=showing_references
                            disabled=move || !can_toggle_references()
                            title=reference_hint aria-description=reference_hint
                            aria-pressed=move || showing_references().to_string()
                            on:click=move |_| {
                                if !composed.get_untracked() && let Some(workspace) = composition.get_value() {
                                    workspace.retry_missing();
                                }
                                composed.update(|enabled| *enabled = !*enabled);
                                rerender(None);
                            }>
                            {tr("Show included references")}
                        </button>
                    </Show>
                    <Show when=move || included_edits.get() || included_saving.get()>
                        <button class="button" disabled=move || included_saving.get() on:click=move |_| {
                            save_included();
                        }>{move || crate::i18n::text(if included_saving.get() { "Saving included edits…" } else { "Save included edits" })}</button>
                    </Show>
                    <Show when=project_file_open>
                        <button class="button" disabled=move || project_saving.get() || !modified()
                            on:click=move |_| save_project()>
                            {move || crate::i18n::text(if project_saving.get() { "Saving to project…" } else { "Save to project" })}
                        </button>
                    </Show>
                    <Show when=loose_in_project>
                        <button class="button" title=tr("Save this file in the project")
                            on:click=move |_| open_location_panel()>
                            {icon("save")}{tr("Save to project…")}
                        </button>
                    </Show>
                    {toolbar.shows(Item::SaveAdoc).then(|| view! {
                        // The project's own save buttons come first. A copy
                        // goes to the browser's download folder.
                        <button
                            class="button" class:save-copy=move || !saves_in_project() class:icon=saves_in_project
                            title=move || crate::i18n::text(save_copy_label()) aria-label=move || crate::i18n::text(save_copy_label())
                            on:mousedown=|event: MouseEvent| {
                                if event.button() == 0 {
                                    event.prevent_default();
                                }
                            }
                            on:click=move |_| download_copy()
                        >
                            {move || if saves_in_project() { icon("download").into_any() }
                                else { view! { {icon("save")}{tr("Save .adoc")} }.into_any() }}
                        </button>
                    })}
                    {(typst_available && toolbar.shows(Item::PdfPreview)).then(|| view! {
                        <button class="button" title=tr("Preview with Typst. Layout and page breaks may differ from publication.")
                            on:click=move |_| {
                                close_link_panel();
                                close_document_panel();
                                image_panel.set(false);
                                typst_draft.set(true);
                                render_pdf();
                            }>{tr("Typst draft")}</button>
                    })}
                    {toolbar.shows(Item::PdfPreview).then(|| view! {
                        <button class="button preview-action" on:click=move |_| {
                            close_link_panel();
                            close_document_panel();
                            image_panel.set(false);
                            typst_draft.set(false);
                            render_pdf();
                        }>
                            {icon("preview")}{tr("PDF preview")}
                        </button>
                    })}
                </div>
                {desktop.then(|| view! { <crate::preferences::PreferencesMenu /> })}
            </div>
            <div class="command-row">
                <div class="tools history-tools">
                    {toolbar.shows(Item::Undo).then(|| view! {
                        <button
                            class="button icon"
                            title=tr("Undo (ctrl+Z)")
                            disabled=move || depth.get().0 == 0 && !typing_pending()
                            on:mousedown=|ev| ev.prevent_default()
                            on:click=move |_| travel(true)
                        >
                            {icon("undo")}
                        </button>
                    })}
                    {toolbar.shows(Item::Redo).then(|| view! {
                        <button
                            class="button icon"
                            title=tr("Redo (ctrl+shift+Z)")
                            disabled=move || depth.get().1 == 0 || typing_pending()
                            on:mousedown=|ev| ev.prevent_default()
                            on:click=move |_| travel(false)
                        >
                            {icon("redo")}
                        </button>
                    })}
                </div>
                <Show when=is_rich>
                    <Show when=move || toolbar.shows_group(Group::Blocks, true)
                        || (toolbar.shows(Item::InlineElement) && active_styles.with(|styles| styles.iter().any(|style| style.supports(named_styles::Scope::Phrase))))>
                        <details class="command-menu" data-command-menu="style">
                            <summary class="button" title=tr("Paragraph and heading styles") on:mousedown=|event| event.prevent_default()>
                                <span>{move || crate::i18n::text(match editing.get().map(|b| b.kind) {
                                    Some(wysiwyg::Kind::Title | wysiwyg::Kind::Heading(1)) => "Title".to_string(),
                                    Some(wysiwyg::Kind::Heading(level)) => format!("Heading {}", level - 1),
                                    Some(block) => describe(block),
                                    _ => "Paragraph".to_string(),
                                })}</span>{icon("chevron")}
                            </summary>
                            <div class="command-list">
                                {toolbar.shows(Item::Body).then(|| view! {
                                    <button
                                        class="button"
                                        title=tr("Body text")
                                        disabled=move || {
                                            editing.get().is_some_and(|block| {
                                                matches!(
                                                    block.kind,
                                                    wysiwyg::Kind::List { .. }
                                                        | wysiwyg::Kind::Title
                                                        | wysiwyg::Kind::Admonition(_)
                                                        | wysiwyg::Kind::Table { .. }
                                                        | wysiwyg::Kind::Image
                                                            | wysiwyg::Kind::Attribution(_)
                                                            | wysiwyg::Kind::Verbatim
                                                )
                                            })
                                        }
                                        class:active=move || {
                                            editing.get().map(|block| block.kind) == Some(wysiwyg::Kind::Body)
                                        }
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_level(None)
                                    >
                                        {icon("paragraph")}{tr("Body")}
                                    </button>
                                })}
                                {toolbar.shows(Item::Headings).then(|| HEADINGS
                                    .iter()
                                    .map(|(label, level)| {
                                        view! {
                                            <button
                                                class="button"
                                                title=ui(format!("Heading ({} in AsciiDoc)", "=".repeat(*level)))
                                                disabled=move || {
                                                    editing.get().is_some_and(|block| {
                                                        matches!(
                                                            block.kind,
                                                            wysiwyg::Kind::List { .. }
                                                                | wysiwyg::Kind::Title
                                                                | wysiwyg::Kind::Admonition(_)
                                                                | wysiwyg::Kind::Table { .. }
                                                                | wysiwyg::Kind::Image
                                                        | wysiwyg::Kind::Attribution(_)
                                                        | wysiwyg::Kind::Verbatim
                                                        )
                                                    })
                                                }
                                                class:active=move || {
                                                    editing.get().map(|block| block.kind)
                                                        == Some(wysiwyg::Kind::Heading(*level))
                                                }
                                                on:mousedown=|ev| ev.prevent_default()
                                                on:click=move |_| apply_level(Some(*level))
                                            >
                                                <span class="style-key">{*label}</span>{ui(format!("Heading {}", *level - 1))}
                                            </button>
                                        }
                                    })
                                    .collect_view())}
                                {toolbar.shows(Item::Quote).then(|| view! {
                                    <button
                                        class="button"
                                        title=tr("Quote block")
                                        disabled=move || editing.get().is_none()
                                        class:active=move || {
                                            editing.get().and_then(|block| block.inside) == Some("quote")
                                        }
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_wrapper("quote")
                                    >
                                        {icon("quote")}{tr("Quote")}
                                    </button>
                                })}
                                {toolbar.shows(Item::CodeBlock).then(|| view! {
                                    <button
                                        class="button"
                                        title=tr("Code block")
                                        disabled=move || editing.get().is_none()
                                        class:active=move || {
                                            editing.get().and_then(|block| block.inside) == Some("source")
                                        }
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_wrapper("source")
                                    >
                                        {icon("code")}{tr("Code")}
                                    </button>
                                })}
                                {toolbar.shows(Item::InlineElement).then(|| view! {
                                    <Show when=move || active_styles.with(|styles| styles.iter().any(|style| style.supports(named_styles::Scope::Phrase)))>
                                        <button class="button"
                                            disabled=move || !editing.get().is_some_and(|block| wysiwyg::takes_inline_markup(block.kind))
                                            on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| {
                                                if let Some(target) = preview_document(frame).and_then(|document| named_styles::capture_inline(&document)) {
                                                    open_named_style(NamedStyleTarget::Phrase(target));
                                                } else {
                                                    notice.set(Some("Select text or place the caret in a styled phrase.".into()));
                                                }
                                            }
                                        >{icon("italic")}{tr("Phrase style…")}</button>
                                    </Show>
                                })}
                            </div>
                        </details>
                    </Show>
                    <div class="tools inline-tools">
                        {toolbar.shows(Item::Bold).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Bold (ctrl+B)")
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| apply_format("bold")
                            >
                                {icon("bold")}
                            </button>
                        })}
                        {toolbar.shows(Item::Italic).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Italic (ctrl+I)")
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| apply_format("italic")
                            >
                                {icon("italic")}
                            </button>
                        })}
                        {toolbar.shows(Item::Code).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Monospace (ctrl+E)")
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| apply_format("code")
                            >
                                {icon("code")}
                            </button>
                        })}
                        {toolbar.shows(Item::TextStyles).then(|| view! {
                            <details class="command-menu text-style-menu" data-command-menu="text">
                                <summary class="button icon" title=tr("More text styles") aria-label=tr("More text styles") on:mousedown=|event| event.prevent_default()>{icon("ellipsis")}</summary>
                                <div class="command-list">
                                    {[
                                        ("Superscript", "superscript"),
                                        ("Subscript", "subscript"),
                                        ("Highlight", "highlight"),
                                        ("Underline", "underline"),
                                        ("Strikethrough", "strikeThrough"),
                                        ("Clear formatting", "removeFormat"),
                                    ].into_iter().map(|(label, command)| view! {
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |event: MouseEvent| {
                                                if let Some(menu) = event.current_target()
                                                    .and_then(|target| target.dyn_into::<Element>().ok())
                                                    .and_then(|button| button.closest(".text-style-menu").ok().flatten())
                                                {
                                                    let _ = menu.remove_attribute("open");
                                                }
                                                apply_format(command);
                                            }
                                        >{ui(label)}</button>
                                    }).collect_view()}
                                </div>
                            </details>
                        })}
                    </div>
                    <div class="tools list-tools">
                        {toolbar.shows(Item::BulletList).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Bulleted list")
                                disabled=move || {
                                    editing
                                        .get()
                                        .is_some_and(|block| {
                                            matches!(
                                                block.kind,
                                                wysiwyg::Kind::Title
                                                    | wysiwyg::Kind::Admonition(_)
                                                    | wysiwyg::Kind::Table { .. }
                                                    | wysiwyg::Kind::Image
                                                    | wysiwyg::Kind::Attribution(_)
                                                    | wysiwyg::Kind::Verbatim
                                            )
                                        })
                                }
                                class:active=move || {
                                    editing.get().map(|block| block.kind)
                                        == Some(wysiwyg::Kind::List { ordered: false })
                                }
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| apply_list(false)
                            >
                                {icon("list")}
                            </button>
                        })}
                        {toolbar.shows(Item::NumberedList).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Numbered list")
                                disabled=move || {
                                    editing
                                        .get()
                                        .is_some_and(|block| {
                                            matches!(
                                                block.kind,
                                                wysiwyg::Kind::Title
                                                    | wysiwyg::Kind::Admonition(_)
                                                    | wysiwyg::Kind::Table { .. }
                                                    | wysiwyg::Kind::Image
                                                    | wysiwyg::Kind::Attribution(_)
                                                    | wysiwyg::Kind::Verbatim
                                            )
                                        })
                                }
                                class:active=move || {
                                    editing.get().map(|block| block.kind)
                                        == Some(wysiwyg::Kind::List { ordered: true })
                                }
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| apply_list(true)
                            >
                                {icon("steps")}
                            </button>
                        })}
                        {toolbar.shows(Item::Admonition).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Admonition")
                                disabled=move || {
                                    !matches!(
                                        editing.get().map(|block| block.kind),
                                        Some(wysiwyg::Kind::Body) | Some(wysiwyg::Kind::Admonition(_))
                                    )
                                }
                                class:active=move || {
                                    matches!(
                                        editing.get().map(|block| block.kind),
                                        Some(wysiwyg::Kind::Admonition(_))
                                    )
                                }
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| apply_admonition(Some("NOTE"))
                            >
                                {icon("note")}
                            </button>
                        })}
                    </div>
                </Show>
                <div class="tools insert-tools">
                    <Show when=is_rich>
                        {toolbar.shows(Item::Link).then(|| view! {
                            <button
                                class="button icon"
                                title=tr("Insert a link")
                                disabled=move || {
                                    !editing.get().is_some_and(|block| wysiwyg::takes_links(block.kind))
                                }
                                class:active=move || link_panel.get()
                                    && editable_links.with(Vec::is_empty) && link_action.get().is_none()
                                on:mousedown=|ev| ev.prevent_default()
                                on:click=move |_| open_link_panel()
                            >
                                {icon("link")}
                            </button>
                            <button
                                class="button icon" title=tr("Edit link") aria-label=tr("Edit link")
                                disabled=move || link_actions.with(Vec::is_empty)
                                class:active=move || link_panel.get() && !editable_links.with(Vec::is_empty)
                                on:mousedown=|event| event.prevent_default()
                                on:click=move |_| open_existing_links(None)
                            >
                                {icon("pencil")}
                            </button>
                        })}
                    </Show>
                    {toolbar.shows(Item::Table).then(|| view! {
                        <button
                            class="button icon"
                            title=tr("Insert a table")
                            on:mousedown=|ev| ev.prevent_default()
                            on:click=move |_| insert_below(source::NEW_TABLE)
                        >
                            {icon("table")}
                        </button>
                    })}
                    {toolbar.shows(Item::Image).then(|| view! {
                        <button
                            class="button icon"
                            title=tr("Insert an image")
                            on:mousedown=|ev| ev.prevent_default()
                            class:active=move || image_panel.get()
                            on:click=move |_| {
                                if image_panel.get_untracked() {
                                    close_image_panel();
                                } else {
                                    open_image_panel(false);
                                }
                            }
                        >
                            {icon("image")}
                        </button>
                    })}
                </div>
                <div class="tools menu-tools">
                    <Show when=move || toolbar.shows(Item::Rule) || toolbar.shows(Item::PageBreak)
                        || (is_rich() && (toolbar.shows(Item::InsertBlock) || toolbar.shows(Item::InlineElement) || toolbar.shows(Item::Headings)))>
                        <details class="command-menu" data-command-menu="insert">
                            <summary class="button" on:mousedown=|event| event.prevent_default()>
                                {icon("plus")}{tr("Insert")}{icon("chevron")}
                            </summary>
                            <div class="command-list">
                                <Show when=is_rich>
                                    {toolbar.shows(Item::Headings).then(|| view! {
                                        <button
                                            class="button"
                                            class:active=move || link_panel.get()
                                                && matches!(link_action.get(), Some(link_controls::Action::AddSection))
                                            on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_section_panel()
                                        >
                                            {icon("section")}{tr("Add section")}
                                        </button>
                                    })}
                                    {toolbar.shows(Item::InsertBlock).then(|| view! {
                                        <Show when=is_rich>
                                            <button class="button" class:active=move || insert_block_panel.get()
                                                on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| {
                                                    if insert_block_panel.get_untracked() { close_insert_block(); } else { open_insert_block(InsertBlockTarget::Document); }
                                                }
                                            >{icon("layout")}{tr("Insert block…")}</button>
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| open_include(None)
                                            >{icon("folder")}{tr("Include file…")}</button>
                                        </Show>
                                    })}
                                    {toolbar.shows(Item::InlineElement).then(|| view! {
                                        <button class="button" class:active=move || inline_panel.with(Option::is_some)
                                            disabled=move || !editing.get().is_some_and(|block| wysiwyg::takes_inline_markup(block.kind))
                                            on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_inline()
                                        >{icon("keyboard")}{tr("Insert inline element…")}</button>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_equation(None)
                                        >{icon("plus")}{tr("Insert equation…")}</button>
                                        {diagram_preview.then(|| view! {
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| open_diagram(None, diagram_edit::Kind::PlantUml)
                                            >{icon("layout")}{tr("Insert sequence diagram…")}</button>
                                        })}
                                        {graphviz_preview.then(|| view! {
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| open_diagram(None, diagram_edit::Kind::Graphviz)
                                            >{icon("layout")}{tr("Insert directed diagram…")}</button>
                                        })}
                                    })}
                                </Show>
                                {toolbar.shows(Item::Rule).then(|| view! {
                                    <button
                                        class="button"
                                        title=tr("Insert a thematic break")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| insert_below(source::RULE)
                                    >
                                        {icon("rule")}{tr("Thematic break")}
                                    </button>
                                })}
                                {toolbar.shows(Item::PageBreak).then(|| view! {
                                    <button class="button" title=tr("Insert a page break after the current block")
                                        on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| insert_page_break()
                                    >{icon("page-break")}{tr("Page break")}</button>
                                })}
                            </div>
                        </details>
                    </Show>
                    <Show when=move || toolbar.shows(Item::DocumentSettings) || toolbar.shows(Item::DocumentAttributes)
                        || (is_rich() && (toolbar.shows(Item::PageBreak) || toolbar.shows(Item::Image)))>
                        <details class="command-menu" data-command-menu="document">
                            <summary class="button" on:mousedown=|event| event.prevent_default()>
                                {icon("document")}{tr("Document")}{icon("chevron")}
                            </summary>
                            <div class="command-list">
                                {toolbar.shows(Item::DocumentSettings).then(|| view! {
                                    <button class="button" on:click=move |_| open_document_panel(DocumentPanel::Settings)>
                                        {icon("settings")}{tr("Document settings")}
                                    </button>
                                    <Show when=is_rich>
                                        <button class="button" class:active=move || publishing_panel.with(Option::is_some)
                                            on:click=move |_| {
                                                if publishing_panel.with_untracked(Option::is_some) {
                                                    close_publishing();
                                                } else {
                                                    open_publishing(None);
                                                }
                                            }
                                        >{icon("layout")}{tr("PDF publishing layout…")}</button>
                                    </Show>
                                })}
                                {toolbar.shows(Item::DocumentAttributes).then(|| view! {
                                    <button class="button" class:active=move || attributes_open.get()
                                        on:click=move |_| if attributes_open.get_untracked() && attributes_line.get_untracked().is_none() {
                                            close_attributes();
                                        } else { open_attributes(None); }
                                    >{icon("sliders")}{tr("Document attributes")}</button>
                                })}
                                {toolbar.shows(Item::PageBreak).then(|| view! {
                                    <Show when=is_rich>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            title=tr("Keep the selected blocks on the same page when they fit")
                                            on:click=move |_| keep_blocks_together(None)
                                        >{icon("page-break")}{tr("Keep selection together in PDF")}</button>
                                    </Show>
                                })}
                                {toolbar.shows(Item::Image).then(|| view! {
                                    <Show when=is_rich>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| group_selected_floats()
                                        >{icon("image")}{tr("Group selected floats")}</button>
                                    </Show>
                                })}
                            </div>
                        </details>
                    </Show>
                    <Show when=move || is_rich() && toolbar.shows(Item::DocumentAttributes)>
                        <details class="command-menu" data-command-menu="review">
                            <summary class="button" on:mousedown=|event| event.prevent_default()>
                                {icon("review")}{tr("Review")}{icon("chevron")}
                            </summary>
                            <div class="command-list">
                                <button class="button" on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| open_group_condition()>{icon("section")}{tr("Condition on selected blocks…")}</button>
                                <button class="button" on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| {
                                        if let Some((first, last)) = preview_document(frame)
                                            .and_then(|document| wysiwyg::selected_block_lines(&document))
                                        {
                                            open_tag(first, Some(last), false);
                                        } else {
                                            notice.set(Some("Select text across neighboring blocks first.".into()));
                                        }
                                    }>{icon("pencil")}{tr("Tag selected blocks…")}</button>
                                <button class="button" class:active=move || comment_panel.with(Option::is_some)
                                    on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| open_review_comments()>{icon("review")}{tr("Review comments…")}</button>
                                <Show when=move || is_rich() && source.with(|text| ["ifdef::", "ifndef::", "ifeval::"].into_iter().any(|directive| text.contains(directive)))>
                                    <button class="button" on:click=move |_| open_inactive_conditions()>{icon("sliders")}{tr("Content conditions…")}</button>
                                    <button class="button" class:active=move || variant_overrides.with(|overrides| !overrides.is_empty())
                                        on:click=move |_| open_preview_variant()>{icon("preview")}{tr("Preview variant…")}</button>
                                </Show>
                            </div>
                        </details>
                    </Show>
                </div>
                <div class="spacer"></div>
                <div class="tools workspace-switches">
                    {toolbar.shows(Item::FindReplace).then(|| view! {
                        <Show when=is_rich>
                            <button class="button icon" title=tr("Find and replace…") aria-label=tr("Find and replace…") class:active=move || find_open.get()
                                on:mousedown=|event| event.prevent_default()
                                on:click=move |_| if find_open.get_untracked() { close_find(); } else { open_find(); }
                            >{icon("search")}</button>
                        </Show>
                    })}
                    <Show when=is_rich>
                        <button class="button icon" title=tr("Toggle side panel") aria-label=tr("Toggle side panel")
                            class:active=move || !dock_closed.get()
                            aria-expanded=move || (!dock_closed.get()).to_string()
                            on:mousedown=|event| event.prevent_default()
                            on:click=move |_| dock_closed.update(|closed| *closed = !*closed)
                        >{icon("panels")}</button>
                    </Show>
                </div>
            </div>
        </div>
        </Show>

        <div class="workspace-body" style=("--dock-chosen", move || panel_sizes.width())
            style=("--outline-chosen", move || panel_sizes.outline())>
        <Show when=is_rich>
            {toolbar.is_empty(true).then(|| view! {
                <button class="button dock-switch" class:pdf-hidden=pdf_open
                    aria-expanded=move || (!dock_closed.get()).to_string()
                    title=tr("Toggle side panel") aria-label=tr("Toggle side panel")
                    on:mousedown=|event| event.prevent_default()
                    on:click=move |_| dock_closed.update(|closed| *closed = !*closed)
                >{icon("panels")}</button>
            })}
            <aside class="selection-dock" class:pdf-hidden=pdf_open class:dock-closed=move || dock_closed.get()
                aria-label=tr("Side panel")>
                <side_panel::Resizer sizes=panel_sizes border=side_panel::Border::Width/>
                {toolbar.shows(Item::Headings).then(|| view! {
                    <section class="dock-section dock-outline">
                        <header class="dock-heading">
                            <h2>{icon("outline")}{tr("Outline")}</h2>
                            <Show when=move || outline.with(|entries| entries.iter().any(|entry| entry.block.is_some()))>
                                <button type="button" class="button outline-filter"
                                    aria-pressed=move || outline_headings_only.get().to_string()
                                    on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| outline_headings_only.update(|only| *only = !*only)
                                >{tr("Headings only")}</button>
                            </Show>
                            <button type="button" class="button icon" title=tr("New section") aria-label=tr("New section")
                                on:mousedown=|event| event.prevent_default()
                                on:click=move |_| open_section_panel()
                            >{icon("plus")}</button>
                        </header>
                        <nav class="section-tree" aria-label=tr("Document outline")>
                            <Show when=move || has_placed_contents.get()>
                                <button type="button" class="button" on:click=move |_| open_placed_contents()
                                >{tr("Placed contents properties…")}</button>
                            </Show>
                            {move || outline.with(|entries| if entries.is_empty() {
                                view! { <p class="hint">{tr("The parts of your document appear here as you write.")}</p> }.into_any()
                            } else {
                                let headings_only = outline_headings_only.get();
                                entries.iter().filter(|entry| !headings_only || entry.block.is_none()).cloned().map(|entry| {
                                    let index = Some(entry.index);
                                    let shown_part = shown_part.get_value();
                                    let current = move || shown_part.selected(&index).then_some("true");
                                    let inset = format!("{}px", 12 + entry.depth.saturating_sub(2) * 14);
                                    let depth = entry.depth;
                                    let text = entry.text.clone();
                                    let block = entry.block;
                                    let open = move |_| if let Some(content) = preview_content(frame) {
                                        outline::activate(&content, &entry);
                                    };
                                    // Keep the page's selection until the part is active, and
                                    // never let WebKit settle the page between press and click.
                                    let press = |event: MouseEvent| event.prevent_default();
                                    match block {
                                        None => view! {
                                            <button type="button" class="button" data-heading data-depth=depth aria-current=current
                                                style:padding-inline-start=inset on:mousedown=press on:click=open>{text}</button>
                                        }.into_any(),
                                        Some((kind, glyph)) => {
                                            let shown = text.clone();
                                            let name = move || {
                                                let kind = crate::i18n::text(kind);
                                                if text.is_empty() { kind } else { format!("{kind}: {text}") }
                                            };
                                            // A paragraph is recognizable by its text alone.
                                            let labelled = kind != "Paragraph" || shown.is_empty();
                                            view! {
                                                <button type="button" class="button outline-block" data-depth=depth aria-current=current
                                                    style:padding-inline-start=inset title=name.clone() aria-label=name
                                                    on:mousedown=press on:click=open>
                                                    {icon(glyph)}
                                                    <span>{labelled.then(|| view! { <b>{tr(kind)}</b>" " })}{shown}</span>
                                                </button>
                                            }.into_any()
                                        }
                                    }
                                }).collect_view().into_any()
                            })}
                        </nav>
                    </section>
                    <side_panel::Resizer sizes=panel_sizes border=side_panel::Border::Split/>
                })}
                <section class="dock-section dock-properties">
                <header class="dock-heading"><h2>{icon("sliders")}{tr("Properties")}</h2></header>
                <div class="toolbar context"
                    role="toolbar" aria-label=tr("This block")>
                    <Show when=move || active_included_code.get()>
                        <button class="button" on:mousedown=|event| event.prevent_default()
                            on:click=move |_| open_callouts()
                        >{tr("Callouts")}</button>
                    </Show>
                    <Show when=move || active_included_paragraph.get()>
                        <details class="block-actions">
                            <summary on:mousedown=|event| event.prevent_default()>{tr("Organize block")}</summary>
                            <button class="button" on:mousedown=|event| event.prevent_default()
                                on:click=move |_| move_included_paragraph(block_edit::BlockDirection::Up)
                            >{icon("up")}{tr("Move block up")}</button>
                            <button class="button" on:mousedown=|event| event.prevent_default()
                                on:click=move |_| move_included_paragraph(block_edit::BlockDirection::Down)
                            >{icon("down")}{tr("Move block down")}</button>
                            <button class="button" on:mousedown=|event| event.prevent_default()
                                on:click=move |_| duplicate_included_paragraph()
                            >{tr("Duplicate paragraph")}</button>
                        </details>
                    </Show>
                    <Show when=move || active_included_section.get()>
                        <button class="button" on:mousedown=|event| event.prevent_default()
                            on:click=move |_| move_included_section(section_edit::SectionDirection::Up)
                        >{tr("Move section up")}</button>
                        <button class="button" on:mousedown=|event| event.prevent_default()
                            on:click=move |_| move_included_section(section_edit::SectionDirection::Down)
                        >{tr("Move section down")}</button>
                        <button class="button danger" on:mousedown=|event| event.prevent_default()
                            on:click=move |_| {
                                if let Some(active) = preview_document(frame).and_then(|document| document.active_element()) {
                                    delete_included_section(active);
                                }
                            }
                        >{icon("trash")}{tr("Delete section")}</button>
                    </Show>
                    <Show when=move || !active_included_code.get() && !active_included_paragraph.get() && !active_included_section.get()>
                    {move || match (active_description_entry.get(), active_included_item.get(), editing.get()) {
                        (Some((selection, alternate)), _, _) => view! {
                            <button class="button" on:mousedown=|event| event.prevent_default()
                                on:click=move |_| open_insert_block(InsertBlockTarget::ListItem)
                            >{tr("Insert in definition…")}</button>
                            <button class="button" on:mousedown=|event| event.prevent_default()
                                on:click=move |_| open_image_panel(true)
                            >{tr("Insert image in definition…")}</button>
                            {[
                                ("Insert entry before", list_edit::DescriptionInsertion::Before),
                                ("Insert entry after", list_edit::DescriptionInsertion::After),
                                ("Add alternate term", list_edit::DescriptionInsertion::AlternateTerm),
                            ].into_iter().map(|(label, placement)| view! {
                                <button class="button" on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| open_description_entry(selection, placement)
                                >{ui(label)}</button>
                            }).collect_view()}
                            {[
                                ("Move entry up", false),
                                ("Move entry down", true),
                            ].into_iter().map(|(label, down)| view! {
                                <button class="button" on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| {
                                        if let Err(message) = edit_description_entry(selection, list_edit::DescriptionAction::Move { down }) {
                                            notice.set(Some(message));
                                        }
                                    }
                                >{ui(label)}</button>
                            }).collect_view()}
                            <button class="button" on:mousedown=|event| event.prevent_default()
                                on:click=move |_| {
                                    if let Err(message) = edit_description_entry(selection, list_edit::DescriptionAction::Delete) {
                                        notice.set(Some(message));
                                    }
                                }
                            >{tr("Delete entry")}</button>
                            {alternate.then(|| view! {
                                <button class="button" on:mousedown=|event| event.prevent_default()
                                    on:click=move |_| {
                                        if let Err(message) = edit_description_entry(selection, list_edit::DescriptionAction::DeleteAlternateTerm) {
                                            notice.set(Some(message));
                                        }
                                    }
                                >{tr("Delete alternate term")}</button>
                            })}
                        }.into_any(),
                        (None, Some(location), _) => view! {
                            {[
                                ("Insert item before", list_edit::ListAction::InsertBefore),
                                ("Insert item after", list_edit::ListAction::InsertAfter),
                                ("Move item up", list_edit::ListAction::Up),
                                ("Move item down", list_edit::ListAction::Down),
                            ].into_iter().map(|(label, action)| {
                                let location = location.clone();
                                view! {
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| edit_included_list_item(location.clone(), action)
                                    >{ui(label)}</button>
                                }
                            }).collect_view()}
                        }.into_any(),
                        (None, None, None) => {
                            view! {
                                <p class="hint">{tr("Select text or an object on the page to see its editing tools.")}</p>
                            }
                                .into_any()
                        }
                        (None, None, Some(block)) => {
                            let titled = block.title_line.is_some();
                            let is_title = block.kind == wysiwyg::Kind::Title;
                            let is_list = matches!(block.kind, wysiwyg::Kind::List { .. });
                            let structural_list = is_list || (block.kind == wysiwyg::Kind::ListItemText && preview_document(frame)
                                .is_some_and(|document| wysiwyg::selected_list_item(&document).is_some()));
                            let bibliography_item = structural_list && preview_document(frame)
                                .and_then(|document| document.active_element())
                                .and_then(|element| element.closest("ul.bibliography").ok().flatten())
                                .is_some();
                            let is_admonition = matches!(block.kind, wysiwyg::Kind::Admonition(_));
                            let is_table = matches!(block.kind, wysiwyg::Kind::Table { .. });
                            let compound_list = is_table && preview_document(frame)
                                .is_some_and(|document| wysiwyg::has_compound_data_list_item(&document));
                            let editable_table = is_table && preview_document(frame)
                                .is_some_and(|document| wysiwyg::has_table_shape(&document));
                            let table_cell = is_table.then(|| preview_document(frame))
                                .flatten()
                                .and_then(|document| wysiwyg::table_selection(&document));
                            let table_range_start = table_cell
                                .map(|(line, row, cell)| table_structure::TableRange {
                                    line, anchor: (row, cell), end: (row, cell),
                                })
                                .and_then(|range| source.with_untracked(|src| {
                                    table_structure::table_range_can_merge(src, range)
                                        .map(|can_merge| (range, can_merge))
                                }));
                            let (table_actions, data_rows_selected) = table_cell
                                .map(|(line, row, cell)| source.with_untracked(|src| table_structure::available_actions(src, line, row, cell)))
                                .unwrap_or_default();
                            let source_rows = [table_structure::TableAction::InsertRowBefore, table_structure::TableAction::InsertRowAfter]
                                .iter().any(|action| table_actions.contains(action));
                            let insert_in_cell = is_table && preview_document(frame)
                                .and_then(|document| wysiwyg::table_selection(&document))
                                .is_some_and(|(line, row, cell)| source.with_untracked(|src| {
                                    table_structure::cell_block_insertion_mode(src, line, row, cell).is_some()
                                }));
                            let data_table_line = is_table.then(|| preview_document(frame))
                                .flatten().and_then(|document| wysiwyg::table_source_line(&document));
                            let convertible_data = data_table_line
                                .is_some_and(|line| source.with_untracked(|src| table_structure::can_convert_data_table(src, line)));
                            let repeated_cells_can_be_independent = !editable_table && data_table_line.is_some_and(|line| {
                                source.with_untracked(|src| table_structure::make_repeated_cells_independent(src, line).is_some())
                            });
                            let final_row_completion = data_table_line
                                .and_then(|line| source.with_untracked(|src| table_structure::final_data_row_status(src, line)));
                            let cell_block_menu = preview_document(frame).and_then(|document| {
                                wysiwyg::owning_table_cells(&document).find_map(|selection @ (line, row, cell)| {
                                    let choices = source.with_untracked(|src| table_structure::cell_blocks(src, line, row, cell));
                                    choices.iter().any(|choice| choice.delete || choice.move_up || choice.move_down)
                                        .then_some((selection, choices))
                                })
                            });
                            let source_columns = table_actions.contains(&table_structure::TableAction::InsertColumnAfter);
                            let is_image = block.kind == wysiwyg::Kind::Image;
                            let can_group_figure = is_image && source.with_untracked(|src| source::image_layout(src, block.line)
                                .is_some_and(|layout| matches!(layout.float.as_str(), "left" | "right")))
                                && preview_document(frame).and_then(|document| document.active_element())
                                    .is_some_and(|image| image.closest(".openblock.float-group").ok().flatten().is_none());
                            let is_media = matches!(block.kind, wysiwyg::Kind::Media { .. });
                            let is_equation = block.kind == wysiwyg::Kind::Equation;
                            let paragraph_style_available = matches!(block.kind, wysiwyg::Kind::Body | wysiwyg::Kind::Verbatim)
                                && source.with_untracked(|src| paragraph_style::read(src, block.line).is_ok());
                            let section_style = if matches!(block.kind, wysiwyg::Kind::Heading(_)) {
                                source.with_untracked(|src| section_styles::read(src, block.line).map(|section| section.style))
                            } else { None };
                            let is_section = section_style != Some(section_styles::SectionStyle::Discrete)
                                && (section_style.is_some() || matches!(block.kind, wysiwyg::Kind::Heading(level) if level > 1));
                            let wrapper_line = preview_document(frame).and_then(|document| wysiwyg::containing_block_line(&document));
                            let wrapper_properties = wrapper_line.filter(|line| {
                                source.with_untracked(|src| block_properties::read(src, *line).is_ok())
                            });
                            let style_container = wrapper_line.filter(|line| {
                                source.with_untracked(|src| container_styles::read(src, *line).is_some())
                            });
                            let unwrap_available = style_container.is_some_and(|line| {
                                source.with_untracked(|src| container_styles::can_unwrap(src, line))
                            });
                            let keep_credit_available = !unwrap_available && style_container.is_some_and(|line| {
                                source.with_untracked(|src| container_styles::unwrap_keep_quote_credit(src, line).is_ok())
                            });
                            let keep_title_available = !unwrap_available && style_container.is_some_and(|line| {
                                source.with_untracked(|src| container_styles::unwrap_keep_title(src, line).is_ok())
                            });
                            let block_line = match block.kind {
                                wysiwyg::Kind::Body | wysiwyg::Kind::Break { .. } | wysiwyg::Kind::Verbatim
                                | wysiwyg::Kind::Admonition(_) | wysiwyg::Kind::Image | wysiwyg::Kind::Media { .. } | wysiwyg::Kind::Equation | wysiwyg::Kind::Diagram | wysiwyg::Kind::List { .. } => Some(block.line),
                                wysiwyg::Kind::Table { .. } => preview_document(frame).and_then(|document| wysiwyg::table_source_line(&document)),
                                _ => None,
                            };
                            let fixed_columns = block.kind
                                == wysiwyg::Kind::Table {
                                    fixed_columns: true,
                                };
                            let condition_line = block_line.filter(|line| {
                                source.with_untracked(|src| conditional_edit::read(src, *line).is_ok())
                            });
                            // A heading is a title already; AsciiDoc gives it none.
                            let takes_title = !matches!(block.kind, wysiwyg::Kind::Heading(_) | wysiwyg::Kind::Break { .. } | wysiwyg::Kind::ListItemText);
                            view! {
                                <span class="chip">{ui(describe(block.kind))}</span>

                                <Show when=move || block.kind == (wysiwyg::Kind::Break { page: true })>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_page_break_style(block.line)
                                    >{tr("Page break properties")}</button>
                                </Show>

                                <Show when=move || paragraph_style_available>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_paragraph_style(block.line)
                                    >{icon("sliders")}{tr("Paragraph properties")}</button>
                                </Show>

                                <Show when=move || section_style.is_some()>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_section_style(block.line)
                                    >{icon("sliders")}{tr("Section properties")}</button>
                                </Show>
                                <Show when=move || is_section>
                                    {[
                                        section_edit::SectionPlacement::Before,
                                        section_edit::SectionPlacement::After,
                                        section_edit::SectionPlacement::Child,
                                    ].into_iter().map(|placement| view! {
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_section_at(block.line, placement)
                                        >{ui(placement.label())}</button>
                                    }).collect_view()}
                                    <Show when=move || section_style != Some(section_styles::SectionStyle::BookPart)>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| choose_section_parent(block.line)
                                        >{tr("Move into section…")}</button>
                                    </Show>
                                    <Show when=move || matches!(block.kind, wysiwyg::Kind::Heading(level) if level > 2)>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| promote_section(block.line)
                                        >{tr("Promote section")}</button>
                                    </Show>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| move_section(block.line, section_edit::SectionDirection::Up)
                                    >{tr("Move section up")}</button>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| move_section(block.line, section_edit::SectionDirection::Down)
                                    >{tr("Move section down")}</button>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_tag(block.line, None, true)
                                    >{tr("Section reuse tag…")}</button>
                                    <button class="button danger" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| delete_section(block.line)
                                    >{icon("trash")}{tr("Delete section")}</button>
                                </Show>
                                {block_line.map(|line| view! {
                                    <details class="block-actions">
                                        <summary on:mousedown=|event| event.prevent_default()>{tr("Organize block")}</summary>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| move_block(line, block_edit::BlockDirection::Up)
                                        >{icon("up")}{tr("Move block up")}</button>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| move_block(line, block_edit::BlockDirection::Down)
                                        >{icon("down")}{tr("Move block down")}</button>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| duplicate_block(line)
                                        >{tr("Duplicate block")}</button>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            title=tr("Keep this block and the following block on the same page when they fit")
                                            on:click=move |_| keep_blocks_together(Some(line))
                                        >{tr("Keep with next block in PDF")}</button>
                                        <button class="button danger" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| delete_block(line)
                                        >{ui(format!("Delete {}", describe(block.kind).to_lowercase()))}</button>
                                        <Show when=move || condition_line == Some(line)>
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| open_condition(line)
                                            >{tr("Content condition")}</button>
                                        </Show>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_tag(line, None, false)
                                        >{tr("Reuse tag…")}</button>
                                    </details>
                                })}
                                {wrapper_line.map(|line| view! {
                                    <details class="block-actions">
                                        <summary on:mousedown=|event| event.prevent_default()>{tr("Organize container")}</summary>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| move_block(line, block_edit::BlockDirection::Up)
                                        >{tr("Move container up")}</button>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| move_block(line, block_edit::BlockDirection::Down)
                                        >{tr("Move container down")}</button>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| duplicate_block(line)
                                        >{tr("Duplicate container")}</button>
                                        <Show when=move || unwrap_available>
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| unwrap_container(line, block.line, false)
                                            >{tr("Remove wrapper")}</button>
                                        </Show>
                                        <Show when=move || keep_title_available>
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| unwrap_container(line, block.line, true)
                                            >{tr("Remove wrapper and keep title")}</button>
                                        </Show>
                                        <Show when=move || keep_credit_available>
                                            <button class="button" on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| open_keep_quote_credit(line, block.line)
                                            >{tr("Remove quote wrapper and keep credit…")}</button>
                                        </Show>
                                        <button class="button danger" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| delete_block(line)
                                        >{tr("Delete container")}</button>
                                    </details>
                                })}
                                {style_container.map(|line| view! {
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_container_style(line, block.line)
                                    >{tr("Container style")}</button>
                                })}

                                <Show when=move || takes_title>
                                    <button
                                        class="button"
                                        title=tr(if titled { "Remove the block title" } else { "Add a block title" })
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_title(!titled)
                                    >
                                        {tr(if titled { "Remove title" } else { "Add title" })}
                                    </button>
                                </Show>
                                <Show when=move || takes_title && !is_image && !is_table && !is_media && !is_equation>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_block_properties(block.line)
                                    >{tr("Block properties")}</button>
                                </Show>
                                <Show when=move || block.kind == wysiwyg::Kind::Body>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_attributes(Some(block.line))
                                    >{tr("Attributes before paragraph…")}</button>
                                </Show>
                                <Show when=move || block.kind == wysiwyg::Kind::Body && active_styles.with(|styles| styles.iter().any(|style| style.supports(named_styles::Scope::Paragraph)))>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_named_style(NamedStyleTarget::Paragraph(block.line))
                                    >{tr("Named paragraph style…")}</button>
                                </Show>
                                <Show when=move || structural_list>
                                    <Show when=move || bibliography_item>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_bibliography(None)
                                        >{tr("Bibliography entry")}</button>
                                    </Show>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_list_properties()
                                    >{icon("sliders")}{tr("List properties")}</button>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_insert_block(InsertBlockTarget::ListItem)
                                    >{tr("Insert in list item…")}</button>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_image_panel(true)
                                    >{tr("Insert image in list item…")}</button>
                                </Show>
                                <Show when=move || block.kind == wysiwyg::Kind::Verbatim>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_callouts()
                                    >{tr("Callouts")}</button>
                                </Show>
                                {wrapper_properties.map(|line| view! {
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_block_properties(line)
                                    >{tr("Container properties")}</button>
                                })}

                                <Show when=move || is_admonition>
                                    <span class="tool-group-label">{tr("Admonition type")}</span>
                                    {ADMONITION_ICONS
                                        .iter()
                                        .map(|(label, icon)| {
                                            view! {
                                                <button
                                                    class="button icon"
                                                    title=tr(*label)
                                                    class:active=move || {
                                                        editing.get().map(|block| block.kind)
                                                            == Some(wysiwyg::Kind::Admonition(label))
                                                    }
                                                    on:mousedown=|ev| ev.prevent_default()
                                                    on:click=move |_| apply_admonition(Some(label))
                                                >
                                                    {*icon}
                                                </button>
                                            }
                                        })
                                        .collect_view()}
                                    <button
                                        class="button"
                                        title=tr("Turn this back into an ordinary paragraph")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_admonition(None)
                                    >
                                        {tr("Remove")}
                                    </button>
                                </Show>

                                <Show when=move || is_image>
                                    <span class="tool-group-label">{tr("Picture")}</span>
                                    <Show when=move || can_group_figure>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| group_floats(block.line, None)
                                        >{tr("Group with next block")}</button>
                                    </Show>
                                    <button
                                        class="button"
                                        title=tr("Point this image somewhere else, or describe it differently")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| edit_image(block.line)
                                    >
                                        {icon("pencil")}{tr("Edit image")}
                                    </button>
                                    <button
                                        class="button danger"
                                        title=tr("Delete this image")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| drop_image()
                                    >
                                        {tr("Remove")}
                                    </button>
                                </Show>
                                <Show when=move || is_media>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| edit_media(block.line)
                                    >{tr("Edit media")}</button>
                                </Show>
                                <Show when=move || is_equation>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_equation(Some(block.line))
                                    >{tr("Edit equation")}</button>
                                </Show>

                                <Show when=move || is_table>
                                    {final_row_completion.map(|status| {
                                        let reason = status.err();
                                        view! {
                                            <button class="button" disabled=reason.is_some()
                                                title=ui(reason.unwrap_or("Show the existing values and fill the remaining cells"))
                                                on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| complete_final_data_row()
                                            >{tr("Complete final row")}</button>
                                            {reason.map(|reason| view! { <span class="hint">{ui(reason)}</span> })}
                                        }
                                    })}
                                    <Show when=move || convertible_data>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| convert_data_table()
                                        >{tr("Convert to editable table")}</button>
                                    </Show>
                                    <Show when=move || repeated_cells_can_be_independent>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            title=tr("Keep the table layout and make each repeated cell editable on its own")
                                            on:click=move |_| make_repeated_cells_independent()
                                        >{tr("Make repeated cells independent")}</button>
                                    </Show>
                                    <Show when=move || insert_in_cell>
                                        <button class="button" on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| open_insert_block(InsertBlockTarget::TableCell)
                                        >{tr("Insert in table cell…")}</button>
                                    </Show>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| {
                                            if let Some(line) = preview_document(frame).and_then(|document| wysiwyg::table_source_line(&document)) {
                                                open_table_properties(line);
                                            }
                                        }
                                    >{icon("sliders")}{tr("Table properties")}</button>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| open_cell_properties()
                                    >{icon("sliders")}{tr("Cell properties")}</button>
                                    {table_range_start.map(|(start, can_merge)| view! {
                                        <button class="button"
                                            data-table-range-control=""
                                            class:active=move || table_range.get().is_some()
                                            aria-pressed=move || table_range.get().is_some().to_string()
                                            title=tr(if can_merge {
                                                "Select cells with Shift and arrow keys or Shift-click. Press Enter to merge, Delete to clear, or Escape to cancel."
                                            } else {
                                                "Select cells with Shift and arrow keys or Shift-click. Paste data, press Delete to clear, or press Escape to cancel."
                                            })
                                            on:mousedown=|event| event.prevent_default()
                                            on:click=move |_| select_table_cells(start)
                                        >{tr("Select cells")}</button>
                                        <Show when=move || table_range.get().is_some_and(|range| range.anchor != range.end)>
                                            <Show when=move || can_merge>
                                                <button class="button" data-table-range-control=""
                                                    on:mousedown=|event| event.prevent_default()
                                                    on:click=move |_| edit_selected_table_cells(table_structure::TableRangeAction::Merge)
                                                >{tr("Merge selected cells")}</button>
                                            </Show>
                                            <button class="button" data-table-range-control=""
                                                on:mousedown=|event| event.prevent_default()
                                                on:click=move |_| edit_selected_table_cells(table_structure::TableRangeAction::Clear)
                                            >{tr("Clear selected cells")}</button>
                                        </Show>
                                    })}
                                    <button class="button danger" title=tr("Delete the whole table")
                                        on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| drop_table()
                                    >{icon("trash")}{tr("Delete table")}</button>
                                    {command_menu::table_groups(&table_actions, data_rows_selected)
                                        .into_iter().map(|(group, commands)| view! {
                                            <span class="tool-group-label">{ui(group)}</span>
                                            {commands.into_iter().map(|(action, label)| view! {
                                                <button class="button" data-table-range-control=""
                                                    on:mousedown=|event| event.prevent_default()
                                                    on:click=move |_| change_table_structure(action, table_cell)
                                                >{ui(label)}</button>
                                            }).collect_view()}
                                        }).collect_view()}
                                </Show>
                                {cell_block_menu.map(|(selection, choices)| view! {
                                    <details class="block-actions text-style-menu">
                                        <summary on:mousedown=|event| event.prevent_default()>{tr("Organize cell blocks")}</summary>
                                        <div class="text-style-actions outline-actions">
                                            {choices.into_iter().enumerate().map(|(index, choice)| {
                                                let label = choice.label;
                                                let accessible_label = label.clone();
                                                view! {
                                                <div role="group" aria-label=accessible_label>
                                                    <div>{label}</div>
                                                    <button class="button" disabled=!choice.move_up
                                                        on:mousedown=|event| event.prevent_default()
                                                        on:click=move |_| change_cell_block(selection, index, table_structure::CellBlockAction::MoveUp)
                                                    >{tr("Move up")}</button>
                                                    <button class="button" disabled=!choice.move_down
                                                        on:mousedown=|event| event.prevent_default()
                                                        on:click=move |_| change_cell_block(selection, index, table_structure::CellBlockAction::MoveDown)
                                                    >{tr("Move down")}</button>
                                                    <button class="button danger" disabled=!choice.delete
                                                        on:mousedown=|event| event.prevent_default()
                                                        on:click=move |_| {
                                                            if let Some(line) = choice.delete_by_line {
                                                                delete_block(line);
                                                            } else {
                                                                change_cell_block(selection, index, table_structure::CellBlockAction::Delete);
                                                            }
                                                        }
                                                    >{tr("Delete")}</button>
                                                </div>
                                                }
                                            }).collect_view()}
                                        </div>
                                    </details>
                                })}
                                <Show when=move || editable_table>
                                    <span class="tool-group-label">{tr("Table structure")}</span>
                                    <Show when=move || !source_rows>
                                    <button
                                        class="button"
                                        title=tr("Add a row below this one")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_row(true)
                                    >
                                        {tr("Add row")}
                                    </button>
                                    <button
                                        class="button"
                                        title=tr("Delete this row")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_row(false)
                                    >
                                        {tr("Remove row")}
                                    </button>
                                    </Show>
                                    <Show when=move || !source_columns>
                                    <button
                                        class="button"
                                        title=tr(if fixed_columns {
                                            "This table's cols attribute pins its columns"
                                        } else {
                                            "Add a column beside this one"
                                        })
                                        disabled=move || fixed_columns
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_column(true)
                                    >
                                        {tr("Add column")}
                                    </button>
                                    <button
                                        class="button"
                                        title=tr(if fixed_columns {
                                            "This table's cols attribute pins its columns"
                                        } else {
                                            "Delete this column"
                                        })
                                        disabled=move || fixed_columns
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_column(false)
                                    >
                                        {tr("Remove column")}
                                    </button>
                                    </Show>

                                </Show>

                                <Show when=move || structural_list || compound_list>
                                    <span class="tool-group-label">{tr("List item")}</span>
                                    <button class="button"
                                        on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| {
                                            if structural_list { insert_list_item(false); }
                                            else { edit_list_item(list_edit::ListAction::InsertBefore); }
                                        }
                                    >{icon("plus")}{tr("Insert item before")}</button>
                                    <button class="button"
                                        on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| {
                                            if structural_list { insert_list_item(true); }
                                            else { edit_list_item(list_edit::ListAction::InsertAfter); }
                                        }
                                    >{icon("plus")}{tr("Insert item after")}</button>
                                </Show>
                                <Show when=move || structural_list || compound_list>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| edit_list_item(list_edit::ListAction::Up)
                                    >{icon("up")}{tr("Move item up")}</button>
                                    <button class="button" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| edit_list_item(list_edit::ListAction::Down)
                                    >{icon("down")}{tr("Move item down")}</button>
                                    <button class="button danger" on:mousedown=|event| event.prevent_default()
                                        on:click=move |_| edit_list_item(list_edit::ListAction::Delete)
                                    >{icon("trash")}{tr("Delete item")}</button>
                                </Show>
                                <Show when=move || structural_list>
                                    <button
                                        class="button"
                                        title=tr("Make this item a task, or an ordinary one again")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_task(None)
                                    >
                                        {tr("Task")}
                                    </button>
                                    <button
                                        class="button"
                                        title=tr("Mark this task done")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_task(Some(true))
                                    >
                                        {icon("check")}{tr("Mark done")}
                                    </button>
                                    <button
                                        class="button"
                                        title=tr("Mark this task not done")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_task(Some(false))
                                    >
                                        {tr("Mark incomplete")}
                                    </button>
                                </Show>
                                <Show when=move || structural_list && !bibliography_item>
                                    <span class="tool-group-label">{tr("Nesting")}</span>
                                    <button
                                        class="button"
                                        title=tr("Outdent: lift this item out a level (shift+tab)")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_indent(true)
                                    >
                                        {icon("outdent")}{tr("Outdent")}
                                    </button>
                                    <button
                                        class="button"
                                        title=tr("Indent: nest this item under the one above (tab)")
                                        on:mousedown=|ev| ev.prevent_default()
                                        on:click=move |_| apply_indent(false)
                                    >
                                        {icon("indent")}{tr("Indent")}
                                    </button>
                                </Show>

                                <Show when=move || is_title>
                                    <span class="hint">{tr("Titles are a single line")}</span>
                                </Show>
                            }
                                .into_any()
                        }
                    }}
                    </Show>
                </div>
                </section>
            </aside>
        </Show>

        <div class="panes" class:rich=move || mode.get() == Mode::Rich class:pdf-hidden=pdf_open>
            {move || passthrough_panel.get().map(|block| view! {
                <crate::passthrough_block::PlainPassthroughPanel block
                    apply=Callback::new(apply_plain_passthrough)
                    cancel=Callback::new(move |_| close_block_properties()) />
            })}
            {move || comment_panel.get().map(|(comments, placement, file, before)| view! {
                <ReviewCommentsPanel comments=comments placement=placement file=file before=before
                    apply=Callback::new(apply_review_comment) cancel=Callback::new(move |_| close_block_properties()) />
            })}
        <Show when=move || document_panel.get().is_some()>
            <form class="panel document-panel" aria-label=tr("Document settings")
                data-panel-title=move || crate::i18n::text(if document_panel.get() == Some(DocumentPanel::New) { "New document" } else { "Document settings" })
                on:submit=move |event| { event.prevent_default(); submit_document_panel(); }
                on:keydown=move |event: KeyboardEvent| {
                    if event.key() == "Escape" && !event.is_composing() {
                        event.prevent_default();
                        if customizing.get_untracked() {
                            customizing.set(false);
                        } else {
                            close_document_panel();
                        }
                    }
                }
            >
                {move || match settings_legacy.get() {
                    crate::legacy_title::Check::Regular => ().into_any(),
                    crate::legacy_title::Check::Pending => view! {
                        <p role="status" class="document-panel-note">{tr("Checking underlined headings with the publishing profile…")}</p>
                    }.into_any(),
                    crate::legacy_title::Check::Blocked(message) => view! {
                        <p role=if settings_possible_legacy_title.get() { "alert" } else { "status" }
                            class="document-panel-note">{ui(message)}</p>
                    }.into_any(),
                    crate::legacy_title::Check::Ready(conversion) => {
                        let label = match (conversion.includes_title(), conversion.headings.len()) {
                            (true, 1) => "Convert title",
                            (true, _) => "Convert title and headings",
                            (false, _) => "Convert headings",
                        };
                        view! {
                            <p class="document-panel-note">{tr("Convert the underlined title or headings to edit them. The publishing check confirmed the same PDF.")}</p>
                            <button class="button" type="button" on:click=move |_| convert_legacy_headings()>{ui(label)}</button>
                        }.into_any()
                    }
                }}
                <Show when=can_edit_settings>
                <Show when=move || !settings_manual.get()>
                    <label>{tr("Title")}
                        <input node_ref=document_title type="text" prop:value=settings_title
                            on:input=move |event| settings_title.set(event_target_value(&event))/>
                    </label>
                </Show>
                <Show when=move || settings_manual.get()>
                    <label>{tr("Command name")}
                        <input node_ref=document_title type="text"
                            prop:value=move || settings_manual_page.with(|manual| manual.command.clone())
                            on:input=move |event| settings_manual_page.update(|manual| manual.command = event_target_value(&event))/>
                    </label>
                    <label>{tr("Volume")}
                        <input type="text"
                            prop:value=move || settings_manual_page.with(|manual| manual.volume.clone())
                            on:input=move |event| settings_manual_page.update(|manual| manual.volume = event_target_value(&event))/>
                    </label>
                    <label>{tr("Purpose")}
                        <input type="text"
                            prop:value=move || settings_manual_page.with(|manual| manual.purpose.clone())
                            on:input=move |event| settings_manual_page.update(|manual| manual.purpose = event_target_value(&event))/>
                    </label>
                </Show>
                {move || (can_create && document_panel.get() == Some(DocumentPanel::New)).then(|| view! {
                    <ProjectLocationFields owner=owner_path.get_value().unwrap_or_default()
                        name=location_name folder=location_folder named=location_named />
                })}
                <DocumentAuthorFields authors=settings_authors />
                <Show when=move || !settings_manual.get()>
                    <label>{tr("Subtitle")}
                        <input type="text" prop:value=settings_subtitle
                            on:input=move |event| settings_subtitle.set(event_target_value(&event))/>
                    </label>
                </Show>
                <label class="document-template">{tr("Template")}
                    <select disabled=customizing on:change=move |event| settings_template.set(event_target_value(&event).parse().ok())>
                        <option value="" selected=move || settings_template.get().is_none()>{tr("Current settings")}</option>
                        {move || {
                            template_revision.track();
                            templates.with_value(|templates| templates.iter().enumerate().map(|(index, template)| {
                            let unavailable = template.diagnostic.is_some();
                            let name = if index < 3 {
                                crate::i18n::text(&template.label)
                            } else if unavailable {
                                crate::i18n::text(format!("{} (unavailable)", template.label))
                            } else { template.label.clone() };
                            view! {
                                <option value=index.to_string() disabled=unavailable selected=move || settings_template.get() == Some(index)>{name}</option>
                            }
                        }).collect_view())}}
                    </select>
                </label>
                {move || settings_template.get().and_then(|index| templates.with_value(|items| {
                    let template = items.get(index)?;
                    template.diagnostic.is_none().then(|| template.writer.clone()).flatten()
                })).map(|initial| view! {
                    <crate::writer_template::TemplateCopy initial editing=customizing
                        book=Signal::derive(move || {
                            let kind = settings_template.get().and_then(|i| templates.with_value(|items| items.get(i)?.doctype.clone()));
                            kind.map_or_else(|| settings_formatting.with(|formatting| formatting.book), |kind| kind == "book")
                        })
                        saved=Callback::new(move |item| {
                            let index = templates.try_update_value(|items| {
                                items.push(item);
                                items.len() - 1
                            });
                            if let Some(index) = index {
                                template_revision.update(|revision| *revision += 1);
                                settings_template.set(Some(index));
                            }
                        }) />
                })}
                {move || settings_template.get().and_then(|index| templates.with_value(|items| items.get(index)?.diagnostic.clone())).map(|message| view! {
                    <p role="status" class="authoring-error">{ui(format!("Could not load this publishing template. {message}"))}</p>
                })}
                <label class="document-checkbox">
                    <input type="checkbox" prop:checked=settings_contents
                        on:change=move |event| settings_contents.set(event_target_checked(&event))/>
                    {tr("Show table of contents")}
                </label>
                <DocumentFormattingFields formatting=settings_formatting show_contents=settings_contents book=Signal::derive(move || {
                    let doctype = settings_template.get().and_then(|index| templates.with_value(|items| items.get(index)?.doctype.clone()));
                    doctype.map_or_else(|| settings_formatting.with(|formatting| formatting.book), |kind| kind == "book")
                }) />
                <details class="document-layout">
                    <summary class="button">{tr("Images")}</summary>
                    <div class="document-layout-fields">
                        <label>{tr("Default image folder")}
                            <input type="text" prop:value=settings_image_folder placeholder=tr("Document folder")
                                on:input=move |event| settings_image_folder.set(event_target_value(&event)) />
                        </label>
                        {move || project_image_owner.get().map(|owner| view! {
                            <ProjectImageFolder owner=owner directory=settings_image_folder />
                        })}
                        <button class="button" type="button" disabled=move || settings_image_folder.with(String::is_empty)
                            on:click=move |_| settings_image_folder.set(String::new())
                        >{tr("Use document folder")}</button>
                    </div>
                </details>
                <details class="document-layout">
                    <summary class="button">{tr("Revision information")}</summary>
                    <div class="document-layout-fields">
                        <label>{tr("Revision number")} <input type="text"
                            prop:value=move || settings_revision.with(|revision| revision.number.clone())
                            on:input=move |event| settings_revision.update(|revision| revision.number = event_target_value(&event)) />
                        </label>
                        <label>{tr("Revision label")}
                            <select aria-label=tr("Revision label") on:change=move |event| {
                                let label = match event_target_value(&event).as_str() {
                                    "custom" => document_settings::RevisionLabel::Custom(String::new()),
                                    "hidden" => document_settings::RevisionLabel::Hidden,
                                    _ => document_settings::RevisionLabel::Default,
                                };
                                settings_revision_label.set(label);
                            }>
                                {[("", "Document default"), ("custom", "Custom label"), ("hidden", "No label")].into_iter().map(|(value, text)| view! {
                                    <option value=value selected=move || settings_revision_label.with(|label| label.choice() == value)>{ui(text)}</option>
                                }).collect_view()}
                            </select>
                        </label>
                        <Show when=move || settings_revision_label.with(|label| matches!(label, document_settings::RevisionLabel::Custom(_)))>
                            <label>{tr("Custom revision label")} <input type="text"
                                prop:value=move || settings_revision_label.with(|label| match label {
                                    document_settings::RevisionLabel::Custom(text) => text.clone(),
                                    _ => String::new(),
                                })
                                on:input=move |event| settings_revision_label.set(document_settings::RevisionLabel::Custom(event_target_value(&event))) />
                            </label>
                        </Show>
                        <label>{tr("Revision date")} <input type="text"
                            prop:value=move || settings_revision.with(|revision| revision.date.clone())
                            on:input=move |event| settings_revision.update(|revision| revision.date = event_target_value(&event)) />
                        </label>
                        <label>{tr("Revision note")} <input type="text"
                            prop:value=move || settings_revision.with(|revision| revision.remark.clone())
                            on:input=move |event| settings_revision.update(|revision| revision.remark = event_target_value(&event)) />
                        </label>
                    </div>
                </details>
                </Show>
                <Show when=move || document_panel.get() == Some(DocumentPanel::New) && !can_create && modified()>
                    <span class="document-panel-note">{tr("The current draft has unsaved changes. Save a copy before creating a document if you need to keep it.")}</span>
                </Show>
                {move || settings_error.get().map(|error| view! { <span class="document-panel-note" role="alert">{ui(error)}</span> })}
                <div class="sheet-footer">
                    <Show when=can_edit_settings>
                        <button class="button" type="submit" disabled=move || customizing.get() || creating.get()>
                            {move || crate::i18n::text(if document_panel.get() == Some(DocumentPanel::New) { "Create document" } else { "Apply settings" })}
                        </button>
                    </Show>
                    <button class="button" type="button" on:click=move |_| close_document_panel()>{tr("Cancel")}</button>
                </div>
            </form>
        </Show>
        <Show when=move || location_panel.get()>
            <form class="panel location-panel" aria-label=tr("Save to project") node_ref=location_input
                on:submit=move |event| { event.prevent_default(); submit_location_panel(); }
                on:keydown=move |event: KeyboardEvent| {
                    if event.key() == "Escape" && !event.is_composing() {
                        event.prevent_default();
                        close_location_panel();
                    }
                }
            >
                <ProjectLocationFields owner=owner_path.get_value().unwrap_or_default()
                    name=location_name folder=location_folder named=location_named />
                {move || location_error.get().map(|error| view! { <span class="document-panel-note" role="alert">{ui(error)}</span> })}
                <div class="sheet-footer">
                    <button class="button" type="submit" disabled=creating>
                        {move || crate::i18n::text(if creating.get() { "Saving to project…" } else { "Save to project" })}
                    </button>
                    <button class="button" type="button" on:click=move |_| close_location_panel()>{tr("Cancel")}</button>
                </div>
            </form>
        </Show>
        <Show when=move || mode.get() == Mode::Rich && link_panel.get()>
            <form class="panel link-panel" on:submit=move |event| {
                event.prevent_default();
                save_link();
            } on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    close_link_panel();
                }
            }>
                <Show when=move || !link_picker_open() fallback=move || view! {
                    <label class="link-picker">
                        {tr("Link in document")}
                        <select node_ref=link_picker on:change=move |event| choose_link(event_target_value(&event).parse().ok())>
                            <option value="" disabled=true selected=move || chosen_link.get().is_none()>{tr("Choose a link")}</option>
                            {move || editable_links.with(|links| {
                                let mut seen = std::collections::HashMap::new();
                                links.iter().enumerate().map(|(index, link)| {
                                    let name = format!("{} ({})", link.label, link.action.target());
                                    let occurrence = seen.entry(name.clone()).or_insert(0);
                                    *occurrence += 1;
                                    let name = if *occurrence == 1 { name } else { format!("{name} ({occurrence})") };
                                    view! {
                                        <option value=index.to_string() selected=move || chosen_link.get() == Some(index)>{name}</option>
                                    }
                                }).collect_view()
                            })}
                        </select>
                    </label>
                }>
                    <span class="chip">
                        {move || crate::i18n::text(match link_action.get() {
                            Some(link_controls::Action::AddSection) => section_insertion.with(|scope|
                                scope.map_or("New section at end of document", |(placement, _)| placement.label())),
                            Some(link_controls::Action::EditSection(_)) => "Section link",
                            Some(link_controls::Action::EditInline(_)) => "Edit link",
                            _ if link_selected.get() => "Link selected text",
                            _ => "Insert link",
                        })}
                    </span>
                </Show>

                <Show when=move || matches!(link_action.get(), None | Some(link_controls::Action::EditInline(_)))
                    && !document_link.get() && !link_picker_open() && local_link_targets.with(|targets| !targets.is_empty())>
                    <label>{tr("Destination in this document")}
                        <select aria-label=tr("Destination in this document") on:change=move |event| {
                            let target = event_target_value(&event);
                            if !target.is_empty() {
                                chosen_local_link.set(Some(target.clone()));
                                link_url.set(target);
                            }
                        }>
                            <option value="" disabled=true selected=move || local_link_targets.with(|targets| link_url.with(|url| !targets.iter().any(|target| &target.address == url)))>{tr("Choose a destination")}</option>
                            {move || local_link_targets.with(|targets| crate::reference_targets::Kind::ALL.into_iter().filter_map(|kind| {
                                let mut choices = targets.iter().filter(|target| target.kind == kind).peekable();
                                choices.peek()?;
                                let options = choices.map(|target| {
                                    let address = target.address.clone();
                                    let selected = address.clone();
                                    let label = target.label.clone();
                                    view! { <option value=address selected=move || link_url.with(|url| *url == selected)>{label}</option> }
                                }).collect_view();
                                Some(view! { <optgroup label=tr(kind.group())>{options}</optgroup> })
                            }).collect_view())}
                        </select>
                    </label>
                </Show>
                <Show when=move || link_action.with(Option::is_none) && !link_picker_open()>
                    <label class="table-option">
                        <input type="checkbox" prop:checked=document_link on:change=move |event| {
                            document_link.set(event_target_checked(&event));
                            chosen_local_link.set(None);
                            notice.set(None);
                        } />
                        {tr("Cross-reference to another AsciiDoc document")}
                    </label>
                </Show>
                {move || {
                    let owner = project_link_owner.get()?;
                    if link_picker_open() {
                        return None;
                    }
                    let initial = match link_action.get() {
                        None => None,
                        Some(link_controls::Action::EditInline(edit)) if edit.is_cross_reference() => {
                            Some(edit.target().to_owned())
                        }
                        _ => return None,
                    };
                    Some(view! {
                        <ProjectLinkFields owner initial target=link_url label=link_text document_link />
                    })
                }}
                <Show when=move || !matches!(link_action.get(), Some(link_controls::Action::AddSection))
                    || new_section_style.get() == section_styles::SectionStyle::Normal
                    || section_insertion.with(Option::is_some)>
                <label>
                    {tr("Link to")}
                    <input
                        node_ref=link_destination
                        type="text"
                        placeholder=move || match link_action.get() {
                            Some(link_controls::Action::EditSection(_)) => "#section-id",
                            Some(link_controls::Action::AddSection) => "Automatic section address",
                            _ if document_link.get() => "guides/inspection.adoc#section-id",
                            _ => "https://example.com or guide.html",
                        }
                        disabled=move || !editable_links.with(Vec::is_empty) && chosen_link.get().is_none()
                        prop:value=link_url
                        on:input=move |ev| link_url.set(event_target_value(&ev))
                    />
                </label>
                </Show>
                <Show when=is_local_reference>
                    <label class="table-option">
                        <input type="checkbox" prop:checked=generated_link_text
                            on:change=move |event| generated_link_text.set(event_target_checked(&event)) />
                        {tr("Use destination text")}
                    </label>
                </Show>
                <Show when=move || is_local_reference() && generated_link_text.get()>
                    <label class="link-picker">
                        {tr("Reference text style")}
                        <select on:change=move |event| reference_text_style.set(event_target_value(&event))>
                            <option value="" selected=move || reference_text_style.with(String::is_empty)>{tr("Document setting")}</option>
                            <option value="basic" selected=move || reference_text_style.with(|style| style == "basic")>{tr("Title only")}</option>
                            <option value="short" selected=move || reference_text_style.with(|style| style == "short")>{tr("Short")}</option>
                            <option value="full" selected=move || reference_text_style.with(|style| style == "full")>{tr("Full")}</option>
                            {move || {
                                let style = reference_text_style.get();
                                (!matches!(style.as_str(), "" | "basic" | "short" | "full")).then(|| view! {
                                    <option value=style selected=true>{tr("Current style")}</option>
                                })
                            }}
                        </select>
                    </label>
                </Show>
                <label>
                    {tr("Text")}
                    <input
                        type="text"
                        placeholder=tr("What the link says")
                        disabled=move || !editable_links.with(Vec::is_empty) && chosen_link.get().is_none()
                            || generated_link_text.get() && is_local_reference()
                        prop:value=link_text
                        on:input=move |ev| link_text.set(event_target_value(&ev))
                    />
                </label>
                <Show when=move || match link_action.get() {
                    Some(link_controls::Action::EditInline(edit)) => edit.behavior().is_some(),
                    None => editable_links.with(Vec::is_empty) && !document_link.get()
                        && !chosen_local_link.with(|target| target.as_deref() == Some(link_url.get().as_str())),
                    _ => false,
                }>
                    <LinkBehaviorFields behavior=link_behavior />
                </Show>
                <Show when=move || matches!(link_action.get(), Some(link_controls::Action::AddSection))
                    && section_insertion.with(Option::is_none)>
                    <label>{tr("Section style")}
                        <select aria-label=tr("Section style") on:change=move |event| {
                            let value = event_target_value(&event);
                            if let Some(style) = section_styles::SectionStyle::ALL.into_iter().find(|style| style.label() == value) {
                                new_section_style.set(style);
                            }
                        }>
                            {move || source.with(|text| section_styles::available_new_styles(text)).into_iter().map(|style| view! {
                                <option value=style.label() selected=move || new_section_style.get() == style>{ui(style.label())}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </Show>
                <Show when=move || matches!(link_action.get(), Some(link_controls::Action::AddSection))
                    && new_section_style.get() == section_styles::SectionStyle::BookPart>
                    <label>{tr("First chapter")}
                        <input type="text" prop:value=first_chapter on:input=move |event| first_chapter.set(event_target_value(&event)) />
                    </label>
                </Show>

                <button
                    class="button"
                    type="submit"
                    disabled=move || match link_action.get() {
                        Some(link_controls::Action::AddSection) => link_text.get().trim().is_empty(),
                        Some(link_controls::Action::EditSection(_)) => {
                            link_text.get().trim().is_empty() || link_url.get().trim().is_empty()
                        }
                        _ => link_url.get().trim().is_empty(),
                    }
                >
                    {move || crate::i18n::text(match link_action.get() {
                        Some(link_controls::Action::AddSection) => "Add section",
                        Some(_) => "Save link",
                        None if !editable_links.with(Vec::is_empty) => "Save link",
                        None => "Insert link",
                    })}
                </button>

                <Show when=move || matches!(link_action.get(), Some(link_controls::Action::EditInline(_)))>
                    <button class="button" type="button" on:click=move |_| remove_link()>{tr("Remove link")}</button>
                </Show>
                <div class="spacer"></div>
                <button class="button" type="button" on:click=move |_| close_link_panel()>
                    {tr("Close")}
                </button>
            </form>
        </Show>

            <div class="editor">
                <pre class="overlay" node_ref=overlay inner_html=move || highlight::highlight(&source.get())></pre>
                <textarea
                    class="source"
                    node_ref=textarea
                    spellcheck="false"
                    prop:value=source
                    on:input=move |ev| source.set(event_target_value(&ev))
                    on:scroll=move |_| {
                        // Keep the highlight layer glued to the text above it.
                        if let (Some(ta), Some(pre)) = (textarea.get(), overlay.get()) {
                            pre.set_scroll_top(ta.scroll_top());
                            pre.set_scroll_left(ta.scroll_left());
                        }
                    }
                    on:keyup=move |_| sync_cursor(textarea, frame, source, last_line, Force::No)
                    on:click=move |_| sync_cursor(textarea, frame, source, last_line, Force::No)
                />
            </div>

            <div class="divider"></div>

            <div class="preview" data-document-filename=move || local_filename.get()>
                <iframe
                    node_ref=frame title=tr("Document canvas")
                    sandbox=project_composition.then_some(PROJECT_SANDBOX)
                    srcdoc=preview_shell(base.as_deref(), project_composition)
                    on:load=move |_| on_preview_load()
                />
            </div>
        </div>

        <Show when=pdf_present>
            <section class="pdf-pane" class:pdf-hidden=pdf_background aria-label=tr("PDF preview")>
                <div class="toolbar" role="toolbar" aria-label=tr("PDF preview controls")>
                    <button class="button" on:click=move |_| {
                        if tabbed_pdf { pdf_background.set(true); } else { let _ = close_pdf(); }
                    }>{tr("Back to editor")}</button>
                    {typst_available.then(|| view! {
                        <select class="button" aria-label=tr("PDF renderer")
                            disabled=move || pdf_pane.with(|pane| matches!(pane, PdfPane::Rendering))
                            on:change=move |ev| {
                                typst_draft.set(event_target_value(&ev) == "typst");
                                render_pdf();
                            }>
                            <option value="asciidoctor" selected=move || !typst_draft.get()>"Asciidoctor PDF"</option>
                            <option value="typst" selected=move || typst_draft.get()>{tr("Typst draft")}</option>
                        </select>
                    })}
                    <Show when=move || typst_draft.get()>
                        <strong>{tr("Draft only. Check pagination in Asciidoctor PDF.")}</strong>
                    </Show>
                    {move || pdf_profile.with_value(|profile| profile.as_ref().map(|profile| {
                        let name = local_filename.get().or_else(|| profile.document.clone());
                        let theme = profile.theme.clone().or_else(|| pdf_source.with(|draft| {
                            document_settings::read(draft.as_deref().unwrap_or_default()).attributes.remove("pdf-theme")
                        }));
                        let label = match (name, theme) {
                            (Some(document), Some(theme)) => format!("{document} · {theme}"),
                            (Some(document), None) => document,
                            (None, Some(theme)) => theme,
                            (None, None) => "PDF preview".to_string(),
                        };
                        view! { <span class="pdf-profile">{label}</span> }
                    }))}
                    <Show when=move || pdf_source.with(|draft| source.with(|current| draft.as_ref() != Some(current)))>
                        <span class="pdf-profile" role="status">{tr("Draft changed. Refresh to see the current pages.")}</span>
                    </Show>
                    <div class="spacer"></div>
                    <button class="button" on:click=move |_| render_pdf()
                        disabled=move || pdf_pane.with(|pane| matches!(pane, PdfPane::Rendering))
                    >{tr("Refresh PDF")}</button>
                    {move || match pdf_pane.get() {
                        PdfPane::Ready(pdf) => {
                            let name = filename();
                            let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
                            Some(view! {
                                <a class="button" href=pdf.url
                                    download=tabbed_pdf.then(|| format!("{stem}.pdf"))
                                    target=(!tabbed_pdf).then_some("_blank") rel="noopener">
                                    {if tabbed_pdf { tr("Download PDF") } else { tr("Open PDF") }}
                                </a>
                            })
                        },
                        _ => None,
                    }}
                </div>
                {move || match pdf_pane.get() {
                    PdfPane::Closed => ().into_any(),
                    PdfPane::Rendering => view! {
                        <p class="pdf-message" role="status">{tr("Rendering PDF…")}</p>
                    }.into_any(),
                    PdfPane::Ready(pdf) => view! {
                        {pdf.diagnostic.map(|diagnostic| {
                            let repairs = image_repairs(&diagnostic);
                            let unresolved = unresolved_link_repairs(&diagnostic);
                            let artwork: Vec<_> = if can_repair_published_draft() {
                                publishing_layout::missing_artwork(&diagnostic).collect()
                            } else {
                                Vec::new()
                            };
                            view! {
                            {(!unresolved.is_empty()).then(|| view! {
                                <details class="pdf-diagnostics">
                                    <summary>{tr("Unresolved cross-references")}</summary>
                                    <div class="authoring-actions">
                                        {unresolved.into_iter().map(|(range, label, destination)| {
                                            let intended = destination.clone();
                                            view! {
                                            <div>
                                                <button class="button" type="button" on:click=move |_| {
                                                    if can_repair_published_draft()
                                                        && let Some(index) = link_actions.with_untracked(|links| links.iter().position(|control| {
                                                            matches!(&control.action, link_controls::Action::EditInline(edit)
                                                                if edit.authored_range() == range && edit.href().strip_prefix('#') == Some(intended.as_str()))
                                                        }))
                                                    {
                                                        let _ = close_pdf();
                                                        open_existing_links(Some(index));
                                                    }
                                                }>{tr("Edit")}" "{label}</button>
                                                <small>" "{tr("Destination")}" "{destination}</small>
                                            </div>
                                            }
                                        }).collect_view()}
                                    </div>
                                </details>
                            })}
                            <details class="pdf-diagnostics">
                                <summary>{tr("Publishing warnings")}</summary>
                                {(!repairs.is_empty() || !artwork.is_empty()).then(|| view! {
                                    <div class="authoring-actions">
                                        {repairs.into_iter().map(|(target, label)| view! {
                                            <button class="button" type="button" on:click=move |_| {
                                                if can_repair_published_draft() {
                                                    let _ = close_pdf();
                                                    match target {
                                                        MissingImageTarget::Figure(line) => edit_image(line),
                                                        MissingImageTarget::Inline(index) => edit_inline(index),
                                                    }
                                                }
                                            }>{ui(label)}</button>
                                        }).collect_view()}
                                        {artwork.into_iter().map(|(index, label)| view! {
                                            <button class="button" type="button" on:click=move |_| {
                                                if can_repair_published_draft() {
                                                    let _ = close_pdf();
                                                    open_publishing(Some(index));
                                                }
                                            }>{tr("Edit")}" "{ui(label.to_ascii_lowercase())}</button>
                                        }).collect_view()}
                                    </div>
                                })}
                                <pre aria-label=tr("Publishing messages")>{diagnostic}</pre>
                            </details>
                        }})}
                        <iframe class="pdf-document" title=tr("Rendered PDF") src=pdf.url></iframe>
                    }.into_any(),
                    PdfPane::Failed(error) => {
                        let repair = if error.contains("failed to parse formatted text")
                            && can_repair_published_draft()
                        {
                            source.with_untracked(|current| {
                                let overrides = variant_overrides
                                    .with_untracked(|entries| preview_variant::for_document(entries, current));
                                crate::prose::pdf_character_repair(current, &overrides)
                            })
                        } else {
                            None
                        };
                        if let Some((count, revised)) = repair {
                            let message = if count == 1 {
                                "The PDF renderer cannot read the way 1 character is stored in this draft.".to_string()
                            } else {
                                format!("The PDF renderer cannot read the way {count} characters are stored in this draft.")
                            };
                            view! {
                                <div class="pdf-message">
                                    <p class="pdf-error" role="alert">{ui(message)}</p>
                                    <p>{tr("Keep the same text and change how these characters are saved. The PDF will refresh. You can undo this change in the editor.")}</p>
                                    <div class="authoring-actions">
                                        <button class="button" type="button" on:click=move |_| {
                                            if can_repair_published_draft() {
                                                commit_structure(source.get_untracked(), revised.clone(), None, None);
                                                render_pdf();
                                            }
                                        }>{tr("Use print-compatible characters")}</button>
                                        <button class="button" type="button" on:click=move |_| { let _ = close_pdf(); }>{tr("Cancel")}</button>
                                    </div>
                                    <details class="pdf-diagnostics">
                                        <summary>{tr("Publishing details")}</summary>
                                        <pre aria-label=tr("Publishing messages")>{error}</pre>
                                    </details>
                                </div>
                            }.into_any()
                        } else {
                            view! { <p class="pdf-message pdf-error" role="alert">{ui(error)}</p> }.into_any()
                        }
                    }
                }}
            </section>
        </Show>


        {move || block_panel.get().map(|properties| view! {
            <BlockPropertiesPanel properties=properties
                apply=Callback::new(apply_block_properties)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || delete_retarget.get().map(|request| {
            let target = RwSignal::new(String::new());
            let error = RwSignal::new(None::<String>);
            let action = format!("Delete {}", request.kind.label());
            view! {
                <form class="panel image-panel" node_ref=crate::authoring_panel::focus_panel() aria-label=ui(action.clone())
                    on:submit=move |event| {
                        event.prevent_default();
                        if let Err(message) = delete_and_retarget(target.get_untracked()) {
                            error.set(Some(message));
                        }
                    }
                    on:keydown=move |event: KeyboardEvent| {
                        if event.key() == "Escape" && !event.is_composing() {
                            event.prevent_default();
                            close_block_properties();
                        }
                    }>
                    <p>{ui(format!("Links point to ‘{}’ or its contents. Choose their destination after deletion.", request.title))}</p>
                    <label>{tr("New link destination")}
                        <select aria-label=tr("New link destination") autofocus on:change=move |event| target.set(event_target_value(&event))>
                            <option value="" disabled=true selected=true>{tr("Choose a destination")}</option>
                            {request.targets.into_iter().map(|(id, title)| view! {
                                <option value=id>{title}</option>
                            }).collect_view()}
                        </select>
                    </label>
                    <button class="button danger" type="submit" disabled=move || target.with(String::is_empty)>{ui(format!("{action} and move links"))}</button>
                    <button class="button" type="button" on:click=move |_| close_block_properties()>{tr("Cancel")}</button>
                    {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
                </form>
            }
        })}
        {move || named_style_panel.get().map(|(scope, initial)| view! {
            <NamedStylePanel styles=active_styles.get_untracked() scope=scope initial=initial
                apply=Callback::new(apply_named_style)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || placed_contents_panel.get().map(|(_, initial)| view! {
            <toc::PlacedContentsPanel initial
                apply=Callback::new(apply_placed_contents)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || section_parent_choice.get().map(|request| {
            let parent = RwSignal::new(None::<usize>);
            let error = RwSignal::new(None::<String>);
            let line = request.line;
            let cancel = move || {
                close_block_properties();
                if let Some(content) = preview_content(frame) {
                    focus_block(frame, &content, line);
                }
            };
            view! {
                <form class="panel authoring-panel" aria-label=tr("Move into section")
                    node_ref=crate::authoring_panel::focus_panel()
                    on:submit=move |event| {
                        event.prevent_default();
                        if let Some(parent) = parent.get_untracked()
                            && let Err(message) = move_into_section(line, parent)
                        {
                            error.set(Some(message));
                        }
                    }
                    on:keydown=move |event: KeyboardEvent| {
                        if event.key() == "Escape" && !event.is_composing() {
                            event.prevent_default();
                            cancel();
                        }
                    }>
                    <label>
                        {tr("Parent section")}
                        <select on:change=move |event| parent.set(event_target_value(&event).parse().ok())>
                            <option value="" selected=true disabled=true>{tr("Choose a section")}</option>
                            {request.targets.into_iter().map(|(line, title)| view! {
                                <option value=line.to_string()>{title}</option>
                            }).collect_view()}
                        </select>
                    </label>
                    <button class="button" type="submit" disabled=move || parent.with(Option::is_none)>{tr("Move section")}</button>
                    <button class="button" type="button" on:click=move |_| cancel()>{tr("Cancel")}</button>
                    {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
                </form>
            }
        })}
        {move || publishing_panel.get().map(|initial| view! {
            <PublishingLayoutPanel initial apply=Callback::new(apply_publishing)
                artwork_focus=publishing_artwork_focus.get_value()
                cancel=Callback::new(move |_| close_publishing()) project_artwork_owner=project_image_owner />
        })}
        {move || list_panel.get().map(|initial| view! {
            <ListPropertiesPanel initial apply=Callback::new(apply_list_properties)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || checklist_panel.get().map(|(ordered, done, total)| view! {
            <crate::authoring_panel::ChecklistConversionPanel ordered done total
                apply=Callback::new(apply_checklist) cancel=Callback::new(move |_| cancel_checklist()) />
        })}
        {move || callout_panel.get().filter(|_| image_callout.get().is_none()).map(|(target, items)| {
            let repair_lines = if items.iter().any(|item| item.lines.is_empty()) {
                callout_origin.with_value(|origin| origin.as_ref().map(|(text, _)| {
                    text.lines()
                        .skip(target.block.start - 1)
                        .take(target.block.end - target.block.start + 1)
                        .map(|line| line.trim().chars().take(80).collect::<String>())
                        .collect::<Vec<_>>()
                }).unwrap_or_default())
            } else {
                Vec::new()
            };
            view! {
            <CalloutsPanel items code_line=target.line - target.block.start + 1
                source_line=target.line
                repair_lines
                insert_image=Callback::new(open_callout_image)
                apply=Callback::new(apply_callout)
                cancel=Callback::new(move |_| close_block_properties()) />
            }
        })}
        {move || term_panel.get().map(|initial| view! {
            <DescriptionTermPanel initial
                apply=Callback::new(apply_description_term)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || description_layout.get().map(|initial| view! {
            <DescriptionLayoutPanel initial apply=Callback::new(apply_description_layout)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        <Show when=move || description_entry_panel.with(Option::is_some)>
            <InsertDescriptionEntryPanel
                alternate_term=description_entry_panel.with_untracked(|panel| panel.as_ref().is_some_and(|(_, _, placement)| *placement == list_edit::DescriptionInsertion::AlternateTerm))
                apply=Callback::new(insert_description_entry)
                cancel=Callback::new(move |_| {
                    if let Some((_, selection, _)) = description_entry_panel.get_untracked() {
                        description_entry_panel.set(None);
                        if let Some(document) = preview_document(frame) {
                            wysiwyg::focus_description_entry(&document, selection.term_line);
                        }
                    }
                }) />
        </Show>
        {move || style_panel.get().map(|(initial, choices, keep_with_next, outline_depth, hide_in_pdf)| view! {
            <StylePanel form_label="Section properties" style_label="Section style"
                apply_label="Apply section style" initial=initial.label()
                choices=choices.into_iter().map(|style| style.label()).collect()
                keep_with_next=Some(keep_with_next)
                outline_depth
                hide_in_pdf
                apply=Callback::new(apply_section_style)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || container_panel.get().map(|(initial, choices)| view! {
            <StylePanel form_label="Container style" style_label="Container type"
                apply_label="Apply container style" initial=initial.label()
                choices=choices.into_iter().map(|style| style.label()).collect()
                apply=Callback::new(move |(label, _, _, _)| apply_container_style(label))
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        <Show when=move || keep_quote_credit.get()>
            {move || {
                let error = RwSignal::new(None::<String>);
                let dismiss = NodeRef::<html::Button>::new();
                Effect::new(move |_| {
                    if let Some(button) = dismiss.get() {
                        let _ = button.focus();
                    }
                });
                view! {
                    <form class="panel image-panel" aria-label=tr("Remove quote wrapper and keep credit")
                        on:submit=move |event| {
                            event.prevent_default();
                            if let Err(message) = apply_keep_quote_credit() {
                                error.set(Some(message));
                            }
                        }
                        on:keydown=move |event: KeyboardEvent| {
                            if event.key() == "Escape" && !event.is_composing() {
                                event.prevent_default();
                                close_block_properties();
                            }
                        }
                    >
                        <p>{tr("The author and citation will appear in a paragraph after the quote’s contents.")}</p>
                        <button class="button" type="submit">{tr("Remove wrapper and keep credit")}</button>
                        <button class="button" type="button" node_ref=dismiss on:click=move |_| close_block_properties()>{tr("Cancel")}</button>
                        {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
                    </form>
                }
            }}
        </Show>
        {move || paragraph_panel.get().map(|initial| view! {
            <ParagraphStylePanel initial apply=Callback::new(apply_paragraph_style)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || break_panel.get().map(|initial| view! {
            <PageBreakStylePanel initial apply=Callback::new(apply_page_break_style)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || include_panel.get().map(|(editing, initial, resolved_target, lookup_owner)| view! {
            <IncludePanel editing initial resolved_target=resolved_target lookup_owner=lookup_owner
                browse=browse_includes apply=Callback::new(apply_include)
                cancel=Callback::new(close_include)
                remove=Callback::new(remove_include) />
        })}
        {move || bibliography_panel.get().map(|initial| view! {
            <BibliographyPanel initial apply=Callback::new(apply_bibliography)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || condition_panel.get().map(|initial| view! {
            <ConditionalPanel initial group=condition_origin.with_value(|origin| {
                matches!(origin, Some((_, ConditionTarget::SelectedBlocks(..))))
            }) apply=Callback::new(apply_condition)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || tag_panel.get().map(|initial| view! {
            <TagPanel initial apply=Callback::new(apply_tag)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || variant_panel.get().map(|names| view! {
            <PreviewVariantPanel names=names initial=variant_overrides.get_untracked()
                apply=Callback::new(apply_preview_variant) cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || inactive_conditions.with(|conditions| conditions.as_ref().map(|conditions| view! {
            <section class="panel image-panel" aria-label=tr("Content conditions")
                on:keydown=move |event: KeyboardEvent| {
                    if event.key() == "Escape" && !event.is_composing() {
                        event.prevent_default();
                        close_block_properties();
                    }
                }>
                {if conditions.is_empty() {
                    view! { <p>{tr("There are no conditions in this list. Select visible content to edit its condition.")}</p> }.into_any()
                } else {
                    view! {
                        <ul aria-label=tr("Conditions")>
                            {conditions.iter().map(|entry| {
                                let line = entry.opening_line;
                                let initial = entry.condition.clone();
                                let whole_blocks = !matches!(initial, conditional_edit::Condition::SingleLine(_));
                                view! {
                                    <li>
                                        <button class="button" on:click=move |_| open_inactive_condition(line, initial.clone())>
                                            {entry.label.clone()}
                                        </button>
                                        {whole_blocks.then(|| view! {
                                            <button class="button" on:click=move |_| organize_condition(line,
                                                conditional_edit::GuardAction::Move(block_edit::BlockDirection::Up))>
                                                {tr("Move condition up")}
                                            </button>
                                            <button class="button" on:click=move |_| organize_condition(line,
                                                conditional_edit::GuardAction::Move(block_edit::BlockDirection::Down))>
                                                {tr("Move condition down")}
                                            </button>
                                        })}
                                        <button class="button" on:click=move |_| organize_condition(line, conditional_edit::GuardAction::Delete)>
                                            {tr("Delete conditional content")}
                                        </button>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
                <button class="button" on:click=move |_| close_block_properties()>{tr("Close")}</button>
            </section>
        }))}
        {move || media_panel.get().map(|initial| view! {
            <MediaPropertiesPanel initial apply=Callback::new(apply_media)
                project_media_owner=project_image_owner select_project_media=Callback::new(select_project_media)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || equation_panel.get().map(|(editing, initial)| view! {
            <EquationPanel editing initial apply=Callback::new(apply_equation)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        {move || diagram_panel.get().map(|(editing, initial)| view! {
            <DiagramPanel editing initial apply=Callback::new(apply_diagram)
                cancel=Callback::new(move |_| close_block_properties()) />
        })}
        <Show when=move || find_open.get()>
            <FindPanel result=find_result message=find_message selection_available=find_selection.with_value(Option::is_some)
                search=Callback::new(search_document)
                replace=Callback::new(replace_document_match)
                replace_all=Callback::new(replace_document_matches)
                cancel=Callback::new(move |_| close_find()) />
        </Show>
        <Show when=move || attributes_open.get()>
            <DocumentAttributesPanel attributes=authored_attributes
                paragraph=Signal::derive(move || attributes_line.get().is_some())
                apply=Callback::new(apply_attribute) cancel=Callback::new(move |_| close_attributes()) />
        </Show>
        {move || shared_footnote.get().map(|note| view! {
            <SharedFootnoteTextPanel initial=note apply=Callback::new(apply_shared_footnote)
                cancel=Callback::new(move |_| cancel_shared_footnote()) />
        })}
        {move || shared_footnote.with(Option::is_none).then(|| inline_panel.get()).flatten().map(|(initial, image, selected, figure_placement)| {
            if let Some((icon, font_mode, image_mode, project_files, effective_name, effective_alt, effective_font_set)) = inline_target.with_value(|target| {
                let (_, raw, range) = target.as_ref()?;
                let icon = crate::inline_icon::read(raw.as_deref()?)?;
                let fragment = range.clone_contents().ok();
                let glyph = fragment.as_ref().and_then(|fragment| fragment.query_selector("i.fa").ok().flatten());
                let font_mode = glyph.is_some();
                let effective_alt = fragment.as_ref().and_then(|fragment| fragment.query_selector("span.icon").ok().flatten())
                    .and_then(|icon| link_controls::rendered_icon_alt(&icon));
                let image_mode = fragment.as_ref().is_some_and(|fragment| fragment.query_selector("span.icon img, span.icon .ade-file-icon-fallback")
                    .ok().flatten().is_some());
                let project_files = image_mode.then(|| {
                    crate::media_properties::ProjectIconFiles::from_preview(
                        fragment.as_ref()?, &preview_document(frame)?, project_image_owner.get()?, &icon.name, assets_root.get_value().as_deref()?,
                    )
                }).flatten();
                let resolved_target = glyph.as_ref().and_then(crate::font_icons::rendered_target);
                let (effective_name, effective_font_set) = resolved_target.as_deref()
                    .and_then(|target| target.split_once('@'))
                    .map_or_else(|| (resolved_target.clone(), None), |(name, set)| (Some(name.to_owned()), Some(set.to_owned())));
                let effective_font_set = effective_font_set.or_else(|| glyph.and_then(|glyph| glyph.get_attribute("data-preview-icon-macro-set")));
                Some((icon, font_mode, image_mode, project_files, effective_name.filter(|name| !name.contains('{')), effective_alt, effective_font_set))
            }) {
                view! {
                    <crate::inline_icon_panel::InlineIconPanel initial=icon font_mode image_mode project_files effective_name effective_alt effective_font_set
                        apply=Callback::new(apply_inline_icon) cancel=Callback::new(move |_| close_inline()) />
                }.into_any()
            } else {
                view! {
                    <InlinePropertiesPanel initial=initial initial_image=image selected_text=selected source=source styles=active_styles
                        apply=Callback::new(apply_inline) figure_placement=figure_placement
                        project_image_owner=project_image_owner select_project_image=Callback::new(select_project_inline_image)
                        move_to_figure=Callback::new(move_inline_image)
                        delete_anchor=Callback::new(move |_| delete_inline_anchor())
                        delete_footnote=Callback::new(move |_| delete_footnote())
                        edit_shared_footnote=Callback::new(move |_| edit_shared_footnote())
                        delete_image=Callback::new(move |_| delete_inline_image())
                        remove_index=Callback::new(move |_| remove_inline_index())
                        cancel=Callback::new(move |_| close_inline()) />
                }.into_any()
            }
        })}
        {move || table_properties.get().map(|properties| view! {
            <TablePropertiesPanel properties=properties
                apply=Callback::new(apply_table_properties)
                cancel=Callback::new(move |_| close_table_properties())
            />
        })}
        {move || cell_properties.get().map(|initial| view! {
            <CellPropertiesPanel initial apply=Callback::new(apply_cell_properties)
                cancel=Callback::new(move |_| close_table_properties()) />
        })}
        <Show when=move || insert_block_panel.get()>
            <InsertBlockPanel
                position=insert_block_owner.with(|included| included.as_ref().map(|(location, _)| {
                    format!("After this paragraph in {}", location.owner_file())
                })).unwrap_or_else(|| if insert_block_cell.with(Option::is_some) { "At the end of the selected table cell".into() }
                    else if insert_block_list.with(Option::is_some) { "In the selected list item".into() }
                    else { insert_block_position.get().map_or("At the end of the document", |(_, _, label)| label).into() })
                managed=insert_block_owner.with(Option::is_some)
                native_compound=insert_block_cell.with(|cell| matches!(cell, Some((_, _, _, table_structure::CellBlockInsertionMode::QuotedData))))
                project_media_owner=project_image_owner select_project_media=Callback::new(select_project_media_for_insert)
                insert=Callback::new(insert_catalog_block)
                cancel=Callback::new(move |_| close_insert_block())
            />
        </Show>
        <Show when=move || image_panel.get()>
            <form class="panel image-panel"
                aria-label=move || crate::i18n::text(if editing_image.get().is_some() { "Edit image" } else { "Insert image" })
                on:submit=move |event| { event.prevent_default(); submit_image(None); }
            >
                <span class="image-position">
                    {move || crate::i18n::text(if editing_image.get().is_some() {
                        "Change this image"
                    } else if image_callout.get().is_some() {
                        "In the selected callout explanation"
                    } else if image_list.with(Option::is_some) {
                        "In the selected list item"
                    } else {
                        image_position.get().map_or("At the end of the document", |(_, _, label)| label)
                    })}
                </span>
                <div class="image-file">
                    <button class="button" type="button" node_ref=choose_image
                        title=tr(if hands_off_files { "Choose an image to upload" } else { "Choose a PNG, JPEG, or SVG" })
                        on:click=move |_| { if let Some(input) = image_picker.get() { input.click(); } }
                    >{tr("Choose image…")}</button>
                    <input type="file" node_ref=image_picker
                        accept=if hands_off_files { "image/*" } else { ".png,.jpg,.jpeg,.svg,image/png,image/jpeg,image/svg+xml" }
                        on:change=move |event| {
                            let input: HtmlInputElement = event_target(&event);
                            if let Some(file) = input.files().and_then(|files| files.get(0)) {
                                pick_file(file);
                            }
                            input.set_value("");
                        }
                    />
                    {move || image_file.get().map(|file| view! {
                        <img src=file.data alt="" class="image-thumbnail" />
                        <span class="image-filename" title=file.name.clone()>{file.name.clone()}</span>
                    })}
                    <Show when=move || image_loading.get()>
                        <span role="status">{move || crate::i18n::text(if image_saving.get() { "Saving image…" } else { "Reading image…" })}</span>
                    </Show>
                </div>
                <Show when=image_saves>
                    <Show when=move || !image_embed.get()>
                        <ProjectFolderField owner=owner_path.get_value().unwrap_or_default()
                            label="Save in project folder" folder=image_folder_field kind=project::ProjectFileKind::Image
                            changed=Callback::new(move |()| image_error.set(None)) />
                    </Show>
                    <label class="document-checkbox">
                        <input type="checkbox" prop:checked=image_embed
                            on:change=move |event| {
                                image_embed.set(event_target_checked(&event));
                                image_error.set(None);
                            } />
                        {tr("Embed in the document instead")}
                    </label>
                </Show>
                <label class="image-field">
                    {tr("Image URL or path")}
                    <input type="text" prop:value=image_url
                        placeholder="images/diagram.png"
                        on:input=move |event| {
                            image_url.set(event_target_value(&event));
                            image_file.set(None);
                            image_error.set(None);
                            if image_loading.get_untracked() {
                                image_request.update_value(|request| *request += 1);
                                image_loading.set(false);
                            }
                        }
                    />
                </label>
                {move || project_image_owner.get().filter(|_| {
                    image_callout.get().is_none() || callout_origin.with_value(|origin| {
                        matches!(origin, Some((_, None)))
                    })
                }).map(|owner| view! {
                    <div class="project-image-chooser">
                        <button class="button" type="button" node_ref=browse_project_image
                            aria-expanded=move || if image_browsing.get() { "true" } else { "false" }
                            on:click=move |_| image_browsing.set(true)
                        >{tr("Choose project image…")}</button>
                        <Show when=move || image_browsing.get()>
                            <ProjectFileChooser owner=owner.clone() kind=project::ProjectFileKind::Image
                                choose=Callback::new(select_project_image) cancel=Callback::new(close_project_image_chooser) />
                        </Show>
                    </div>
                })}
                <label class="image-field">
                    {tr("Description")}
                    <input type="text" prop:value=image_alt placeholder=tr("What the image shows")
                        disabled=move || image_layout.with(|layout| layout.decorative)
                        on:input=move |event| image_alt.set(event_target_value(&event))
                    />
                </label>
                <ImageLayoutFields layout=image_layout anchor=image_anchor styles=active_styles source=source changed=Callback::new(move |_| {
                    image_error.set(None);
                    image_move_error.set(None);
                }) />
                <Show when=move || image_url.with(|url| is_svg_target(url))
                    || image_file.with(|file| file.as_ref().is_some_and(|file| is_svg_target(&file.data)))>
                    <SvgPropertiesFields settings=image_svg />
                </Show>
                <button class="button" type="submit"
                    disabled=move || image_loading.get() || image_error.with(Option::is_some) || (
                        image_file.with(Option::is_none) && image_url.with(|url| url.trim().is_empty())
                    )
                >
                    {move || crate::i18n::text(if editing_image.get().is_some() { "Apply image changes" } else { "Insert image" })}
                </button>
                <Show when=move || editing_image.get().is_some()
                    && image_layout.with(|layout| !layout.caption.trim().is_empty())>
                    <label class="image-field">
                        <input type="checkbox" prop:checked=image_keep_caption
                            on:change=move |event| {
                                image_keep_caption.set(event_target_checked(&event));
                                image_move_error.set(None);
                            } />
                        {tr("Keep caption as paragraph")}
                    </label>
                    <Show when=move || image_keep_caption.get()>
                        <span>{move || crate::i18n::text(image_layout.with(|layout| if layout.caption_sequence.is_some() {
                            "The caption stays here as editable text. Its printed figure prefix disappears. The shared numbering continues at this position so later captions keep their numbers."
                        } else {
                            "The caption stays here as editable text. Its printed figure prefix disappears and other figures may be renumbered."
                        }))}</span>
                    </Show>
                </Show>
                {move || image_text_destinations.get().into_iter().map(|placement| view! {
                    <button class="button" type="button" disabled=move || image_loading.get()
                        on:click=move |_| submit_image(Some(placement))
                    >{ui(placement.label())}</button>
                }).collect_view()}
                <Show when=move || editing_image.get().is_some() && !image_picking_caret.get()>
                    <button class="button" type="button" disabled=move || image_loading.get()
                        on:click=move |_| {
                            image_move_error.set(None);
                            if let Some(selection) = preview_document(frame).and_then(|document| document.get_selection().ok().flatten()) {
                                let _ = selection.remove_all_ranges();
                            }
                            image_picking_caret.set(true);
                        }
                    >{tr("Choose position in text")}</button>
                </Show>
                <Show when=move || image_picking_caret.get()>
                    <span role="status">{tr("Place the cursor in an editable paragraph.")}</span>
                    <button class="button" type="button" disabled=move || image_loading.get()
                        on:mousedown=|event| event.prevent_default()
                        on:click=move |_| move_figure_at_caret()
                    >{tr("Move image here")}</button>
                </Show>
                <button class="button" type="button" on:click=move |_| cancel_image_panel()>{tr("Cancel")}</button>
                {move || image_error.get().map(|message| view! {
                    <p class="image-error" role="alert">{ui(message)}</p>
                })}
                {move || image_move_error.get().map(|message| view! {
                    <p class="image-error" role="alert">{ui(message)}</p>
                })}
            </form>
        </Show>

        </div>
        <div class="status" class:pdf-hidden=pdf_open role="status">
            <Show when=move || project_composition && local_filename.with(Option::is_none)>
                <span class="draft-status">
                    {move || owner_path.get_value()}
                    {(!writable_root).then(|| tr(" · Local draft"))}
                </span>
            </Show>
            <Show when=standalone>
                <span class="draft-status">{tr("Single file")}</span>
            </Show>
            <span class="draft-status">{move || crate::i18n::text(if modified() { "Unsaved changes" } else { "No unsaved changes" })}</span>
            {move || draft_status.get().map(|message| view! { <span class="draft-status">{ui(message)}</span> })}
            {move || {
                if let Some(said) = notice.get() {
                    return view! { <span class="warn">{ui(said)}</span> }.into_any();
                }

                let warnings = warnings.get();
                if warnings.is_empty() && needs_project() {
                    ().into_any()
                } else if warnings.is_empty() {
                    view! { <span class="ok">{tr("No warnings")}</span> }.into_any()
                } else {
                    let summary = warnings
                        .iter()
                        .take(3)
                        .map(|w| format!("{} {}: {}", crate::i18n::text("line"), w.line, crate::i18n::text(&w.message)))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    view! { <span class="warn">{ui(format!("{} warning(s)", warnings.len()))}" — "{summary}</span> }
                        .into_any()
                }
            }}
            <Show when=needs_project>
                <span class="project-required">{project_required}</span>
            </Show>
        </div>
    }
}

/// Names the focused block for the context bar.
fn describe(kind: wysiwyg::Kind) -> String {
    match kind {
        wysiwyg::Kind::Body => "Paragraph".to_string(),
        wysiwyg::Kind::Heading(level) => format!("Heading {}", level.saturating_sub(1).max(1)),
        wysiwyg::Kind::List { ordered: false } => "Bulleted list".to_string(),
        wysiwyg::Kind::List { ordered: true } => "Numbered list".to_string(),
        wysiwyg::Kind::ListItemText => "List item text".to_string(),
        wysiwyg::Kind::Title => "Block title".to_string(),
        wysiwyg::Kind::Admonition(label) => label.to_string(),
        wysiwyg::Kind::Table { .. } => "Table cell".to_string(),
        wysiwyg::Kind::Image => "Image".to_string(),
        wysiwyg::Kind::Media { video } => {
            if video {
                "Video".into()
            } else {
                "Audio".into()
            }
        }
        wysiwyg::Kind::Equation => "Equation".to_string(),
        wysiwyg::Kind::Diagram => "Diagram".to_string(),
        wysiwyg::Kind::Verbatim => "Code block".to_string(),
        wysiwyg::Kind::Break { page: true } => "Page break".to_string(),
        wysiwyg::Kind::Break { page: false } => "Thematic break".to_string(),
        wysiwyg::Kind::Attribution(style) => format!("{style} attribution"),
    }
}

/// Asks the page what to put in the document for `file`.
///
/// The page may answer at once or with a promise; nothing, or nothing but
/// whitespace, means nothing goes in. A throw or a rejection comes back as
/// what it said, to be shown.
async fn ask_page(
    callback: &js_sys::Function,
    file: &web_sys::File,
) -> Result<Option<String>, String> {
    let answer = callback
        .call1(&JsValue::NULL, file)
        .map_err(|error| reason(&error))?;
    let settled = JsFuture::from(js_sys::Promise::resolve(&answer))
        .await
        .map_err(|error| reason(&error))?;

    Ok(settled
        .as_string()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty()))
}

/// Extracts the message from a thrown value.
fn reason(error: &JsValue) -> String {
    error
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(error, &JsValue::from_str("message"))
                .ok()
                .and_then(|message| message.as_string())
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| "the page refused it".to_string())
}

/// Puts the caret in the block rendered from `line`.
fn focus_block(frame: NodeRef<html::Iframe>, content: &Element, line: usize) {
    let (Some(document), Ok(Some(block))) = (
        preview_document(frame),
        content.query_selector(&format!("[data-edit-line=\"{line}\"]")),
    ) else {
        return;
    };

    let mut ancestor = block.parent_element();
    while let Some(element) = ancestor {
        if element.tag_name() == "DETAILS" && element.has_attribute("data-source-line") {
            let _ = element.set_attribute("open", "");
        }
        ancestor = element.parent_element();
    }
    wysiwyg::focus(&document, &block);
}

/// Scrolls the outline to the part that holds the caret. Only the outline
/// moves: `scrollIntoView` would also scroll a page that embeds the editor.
fn reveal_current_entry(frame: NodeRef<html::Iframe>) {
    if let Some(tree) = frame.get_untracked()
        .and_then(|frame| frame.closest(".asciidoc-editor").ok().flatten())
        .and_then(|editor| editor.query_selector(".section-tree").ok().flatten())
        && let Ok(Some(entry)) = tree.query_selector("[aria-current=true]")
    {
        let (tree_box, entry_box) = (tree.get_bounding_client_rect(), entry.get_bounding_client_rect());
        let above = entry_box.top() - tree_box.top();
        let below = entry_box.bottom() - tree_box.bottom();
        if above < 0.0 || below > 0.0 {
            let distance = if above < 0.0 { above } else { below };
            tree.set_scroll_top(tree.scroll_top() + distance.round() as i32);
        }
    }
}

// Moving a section needs a heading owned by the active document.
fn document_outline(content: &Element) -> Vec<(usize, usize, String)> {
    let Ok(items) = content.query_selector_all("[data-edit-level][data-edit-line]") else {
        return Vec::new();
    };
    (0..items.length())
        .filter_map(|index| {
            let heading: Element = items.item(index)?.unchecked_into();
            let line = heading.get_attribute("data-edit-line")?.parse().ok()?;
            let depth = heading.get_attribute("data-edit-level")?.parse().ok()?;
            let title = heading.text_content()?.trim().to_owned();
            (!title.is_empty()).then_some((line, depth, title))
        })
        .collect()
}
/// Carries the page's theme into the preview: custom properties stop at the
/// iframe, so the preview's are read off the editor's element, resolved, and
/// written into a stylesheet of the preview's own (see [`theme`]).
fn carry_theme(frame: NodeRef<html::Iframe>) {
    let Some(iframe) = frame.try_get_untracked().flatten() else {
        return;
    };
    let Some(document) = preview_document(frame) else {
        return;
    };
    let Some(host) = iframe.closest(".asciidoc-editor").ok().flatten() else {
        return;
    };
    let Some(computed) =
        web_sys::window().and_then(|window| window.get_computed_style(&host).ok().flatten())
    else {
        return;
    };

    let values = theme::PREVIEW_PROPERTIES.iter().map(|name| {
        let value = computed
            .get_property_value(&theme::resolved_name(name))
            .unwrap_or_default();
        (*name, value)
    });

    if let Err(error) = style::replace(&document, &theme::preview_sheet(values), PREVIEW_THEME_ID) {
        web_sys::console::error_1(&error);
    }
}

/// Carries the theme in again whenever the system switches between light and
/// dark, which the page's variables may well follow, until the editor goes.
fn follow_color_scheme(frame: NodeRef<html::Iframe>) {
    let Some(query) = web_sys::window().and_then(|window| {
        window
            .match_media("(prefers-color-scheme: dark)")
            .ok()
            .flatten()
    }) else {
        return;
    };

    let listener = Closure::<dyn FnMut()>::new(move || carry_theme(frame));
    if query
        .add_event_listener_with_callback("change", listener.as_ref().unchecked_ref())
        .is_err()
    {
        return;
    }

    // Closures and query lists are not `Send`; the browser has one thread.
    let held = send_wrapper::SendWrapper::new((query, listener));
    on_cleanup(move || {
        let (query, listener) = held.take();
        let _ =
            query.remove_event_listener_with_callback("change", listener.as_ref().unchecked_ref());
    });
}

/// The editor's shell inside the iframe. A followed link can load a separate
/// document in the same frame, including a page with its own `#content`.
fn preview_document(frame: NodeRef<html::Iframe>) -> Option<Document> {
    let document = frame.get_untracked()?.content_document()?;
    let url = document.url().ok()?;
    (url.split('#').next() == Some(PREVIEW_URL)).then_some(document)
}

/// The `#content` div inside the preview iframe.
fn preview_content(frame: NodeRef<html::Iframe>) -> Option<Element> {
    preview_document(frame)?.get_element_by_id("content")
}

/// Whether to sync even though the caret has not moved to a different line.
#[derive(PartialEq)]
enum Force {
    Yes,
    No,
}

/// Scrolls the preview to the block under the caret.
///
/// Unforced, this is a no-op while the caret stays on one line — otherwise
/// every keystroke would re-scroll the preview.
fn sync_cursor(
    textarea: NodeRef<html::Textarea>,
    frame: NodeRef<html::Iframe>,
    source: RwSignal<String>,
    last_line: StoredValue<usize>,
    force: Force,
) {
    let Some(ta) = textarea.get_untracked() else {
        return;
    };
    let Some(offset) = ta.selection_start().ok().flatten() else {
        return;
    };

    let line = source.with_untracked(|src| sync::line_of_offset(src, offset as usize));
    if line == last_line.get_value() && force == Force::No {
        return;
    }
    last_line.set_value(line);

    if let Some(document) = preview_document(frame) {
        sync::scroll_preview_to_line(&document, line);
    }
}

fn editor_has_focus(textarea: NodeRef<html::Textarea>) -> bool {
    let Some(ta) = textarea.get_untracked() else {
        return false;
    };

    document()
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(&ta)))
}

/// Follows local links in the preview and locates blocks in source mode.
fn attach_preview_clicks(
    document: &Document,
    textarea: NodeRef<html::Textarea>,
    source: RwSignal<String>,
    mode: RwSignal<Mode>,
    notice: RwSignal<Option<String>>,
    connect: impl Fn(&str) -> bool + 'static,
) {
    let on_click = Closure::<dyn FnMut(MouseEvent)>::new(move |ev: MouseEvent| {
        if ev.default_prevented() || ev.button() > 1 {
            return;
        }
        let Some(target) = preview_event_element(ev.as_ref()) else {
            return;
        };
        if let Ok(Some(link)) = target.closest("a[data-include-unavailable]") {
            ev.prevent_default();
            if !connect(&link.get_attribute("data-include-unavailable").unwrap_or_default()) {
                notice.set(Some("This file can’t be opened here. Check the include path or open the document in its project.".into()));
            }
            return;
        }
        if follow_project_reference(&target, &ev).is_some()
            || ev.button() != 0
            || follow_preview_fragment(&target, &ev).is_some()
            || mode.get_untracked() == Mode::Rich
        {
            return;
        }

        let Some(line) = sync::source_line_of_click(&target) else {
            return;
        };
        let Some(ta) = textarea.get_untracked() else {
            return;
        };

        let offset = source.with_untracked(|src| sync::offset_of_line(src, line)) as u32;
        let _ = ta.focus();
        let _ = ta.set_selection_start(Some(offset));
        let _ = ta.set_selection_end(Some(offset));
        scroll_caret_into_view(&ta, source, line);
    });

    let _ = document.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
    let _ = document.add_event_listener_with_callback("auxclick", on_click.as_ref().unchecked_ref());
    // Lives as long as the iframe, which lives as long as the app.
    on_click.forget();
}

fn preview_event_element(event: &Event) -> Option<Element> {
    // The node belongs to the iframe's JavaScript realm.
    let target: Node = event.target()?.unchecked_into();
    (target.node_type() == Node::ELEMENT_NODE).then(|| target.unchecked_into())
}

fn mark_toc_title(content: &Element, id: &str) -> Option<()> {
    let title = content.owner_document()?.get_element_by_id(&format!("{id}title"))?;
    if !title.parent_element()?.has_attribute("data-edit-generated-contents")
        || title.child_element_count() != 0
    {
        return None;
    }
    // A placed contents title can also match the generic block-title
    // projection. Its own focus-out handler must be the only source writer.
    for attribute in ["data-edit-line", "data-edit-end", "data-edit-title"] {
        title.remove_attribute(attribute).ok()?;
    }
    title
        .set_attribute(
            wysiwyg::TOC_TITLE,
            &title.text_content().unwrap_or_default(),
        )
        .ok()?;
    title
        .set_attribute("contenteditable", "plaintext-only")
        .ok()?;
    title.set_attribute("role", "textbox").ok()?;
    title
        .set_attribute("aria-label", "Table of contents title")
        .ok()
}

fn attach_toc_title(
    document: &Document,
    source: RwSignal<String>,
    plan: StoredValue<Option<toc::Title>>,
) {
    wysiwyg::listen(document, "focusout", move |event: Event| {
        let Some(title) = preview_event_element(&event) else {
            return;
        };
        let Some(original) = title.get_attribute(wysiwyg::TOC_TITLE) else {
            return;
        };
        let text = title.text_content().unwrap_or_default();
        if text == original {
            return;
        }
        let edited =
            plan.with_value(|plan| source.with_untracked(|src| plan.as_ref()?.write(src, &text)));
        if let Some(edited) = edited {
            let _ = title.set_attribute(wysiwyg::TOC_TITLE, &text);
            plan.set_value(render::toc_title(&edited));
            source.set(edited);
        }
    });
    wysiwyg::listen(document, "keydown", move |event: KeyboardEvent| {
        let key = event.key();
        if matches!(key.as_str(), "Enter" | "Escape") && !event.is_composing()
            && let Some(title) = preview_event_element(event.as_ref())
            && let Some(original) = title.get_attribute(wysiwyg::TOC_TITLE)
        {
            event.prevent_default();
            if key == "Escape" {
                title.set_text_content(Some(&original));
            }
            let _ = title.unchecked_ref::<HtmlElement>().blur();
        }
    });
}

fn workspace_available() -> bool {
    crate::function_option(&window().into(), "adeOpenDocument").is_some()
}

fn open_document(url: &str) -> bool {
    if let Some(open) = crate::function_option(&window().into(), "adeOpenDocument") {
        return open.call1(&wasm_bindgen::JsValue::NULL, &url.into()).is_ok();
    }
    window().open_with_url_and_target_and_features(url, "_blank", "noopener").is_ok()
}

/// Opens the project's copy of a single file and closes the file's own tab.
/// False without a tab strip.
fn saved_as(bar: NodeRef<html::Div>, url: &str) -> bool {
    crate::function_option(&window().into(), "adeSavedAs")
        .zip(bar.get_untracked())
        .is_some_and(|(open, bar)| open.call2(&wasm_bindgen::JsValue::NULL, &bar, &url.into()).is_ok())
}

fn open_file_tab(name: &str, text: &str, new_document: bool) {
    if let Some(open) = crate::function_option(&window().into(), "adeOpenFile") {
        let _ = open.call3(&wasm_bindgen::JsValue::NULL, &name.into(), &text.into(), &new_document.into());
    }
}

fn follow_project_reference(target: &Element, event: &MouseEvent) -> Option<()> {
    let link = target.closest(&format!("a[{}]", link_controls::PROJECT_REFERENCE)).ok()??;
    let url = link.get_attribute(link_controls::PROJECT_REFERENCE)?;
    event.prevent_default();
    open_document(&url);
    Some(())
}

/// A bare fragment resolves against the host page or the configured base URL.
/// Navigate to the preview's actual URL so even clicking the current fragment
/// scrolls to it. Keep the authored href available to the source serializer.
fn follow_preview_fragment(target: &Element, ev: &MouseEvent) -> Option<()> {
    if ev.default_prevented()
        || ev.button() != 0
        || ev.alt_key()
        || ev.ctrl_key()
        || ev.meta_key()
        || ev.shift_key()
    {
        return None;
    }
    let link = target.closest("a[href]").ok()??;
    let frame_target = link.get_attribute("target").unwrap_or_default();
    if link.has_attribute("download")
        || (!frame_target.is_empty() && !frame_target.eq_ignore_ascii_case("_self"))
    {
        return None;
    }
    let href = link.get_attribute("href")?;
    let href = href.trim();
    if !href.starts_with('#') {
        return None;
    }

    let location = link.owner_document()?.default_view()?.location();
    ev.prevent_default();
    let _ = location.set_href(&format!("{PREVIEW_URL}{href}"));
    Some(())
}

/// Approximates the scroll offset of a line.
///
/// Exact placement would require measuring wrapped line boxes; proportional
/// placement is close enough to put the caret on screen, and the caret itself
/// is authoritative once the user types.
fn scroll_caret_into_view(ta: &HtmlTextAreaElement, source: RwSignal<String>, line: usize) {
    let total = source.with_untracked(|src| src.lines().count()).max(1);
    let height = ta.scroll_height() as f64;
    let target = height * (line.saturating_sub(1) as f64 / total as f64)
        - f64::from(ta.client_height()) / 2.0;

    ta.set_scroll_top(target.max(0.0) as i32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_imported_theme_names_and_directories_without_rewriting_them() {
        let template = pdf_preview::Template {
            id: "workshop".into(),
            label: "Workshop".into(),
            doctype: Some("book".into()),
            theme: Some("workshop-theme.yml".into()),
            themesdir: Some("../templates".into()),
            styles: Vec::new(),
            running_fields: Vec::new(),
            diagnostic: None,
            writer: None,
        };
        let source = ":themes-folder: ../templates\n\n// An existing publishing profile\n\n= Workshop manual\n:doctype: book\n:pdf-theme: workshop\n:pdf-themesdir: {themes-folder}/.\n\nFirst step.\n";
        let settings = document_settings::read(source);
        assert_eq!(
            matching_template(&settings, std::slice::from_ref(&template)),
            Some(0)
        );
        let different = document_settings::read(&source.replace("../templates", "../other"));
        assert_eq!(matching_template(&different, &[template]), None);
    }

    #[test]
    fn the_preview_carries_no_inline_style() {
        // A policy without 'unsafe-inline' would refuse it, and the preview
        // inherits the page's policy.
        assert!(!preview_shell(None, false).contains("<style"));
        assert!(!preview_shell(Some("https://example.com/"), false).contains("<style"));
    }

    #[test]
    fn the_preview_style_is_plain_css() {
        let css = preview_style();

        assert!(css.starts_with("/*! Asciidoctor default stylesheet"));
        assert!(css.contains("[data-edit-line]"), "the editor's own rules");
        assert!(!css.contains("<style"), "markup in a stylesheet");
    }

    #[test]
    fn without_a_base_the_preview_has_none() {
        assert!(!preview_shell(None, false).contains("<base"));
    }

    #[test]
    fn a_base_is_put_in_the_preview_head() {
        let shell = preview_shell(Some("https://notes.example/web/f/"), false);

        assert!(
            shell.contains(
                "<head><meta charset=\"utf-8\"><base href=\"https://notes.example/web/f/\"></head>"
            ),
            "{shell}"
        );
    }

    #[test]
    fn a_project_canvas_blocks_scripts_before_anything_else_loads() {
        let shell = preview_shell(Some("https://notes.example/web/f/"), true);
        let policy = shell.find("script-src 'none'").expect("a policy");

        assert!(policy < shell.find("<base").unwrap(), "{shell}");
        assert!(!preview_shell(None, false).contains("Content-Security-Policy"));
    }

    #[test]
    fn a_base_cannot_break_out_of_its_attribute() {
        let shell = preview_shell(Some("https://x.example/\"><script>alert(1)</script>?a&b"), false);

        assert!(!shell.contains("<script"), "{shell}");
        assert!(
            shell.contains(
                "href=\"https://x.example/&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;?a&amp;b\""
            ),
            "{shell}"
        );
    }
}
