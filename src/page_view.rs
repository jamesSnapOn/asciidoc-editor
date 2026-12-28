//! A rendered document on screen, in a frame of its own.
//!
//! The frame starts as [`preview_shell`], sandboxed by [`PROJECT_SANDBOX`] in
//! a project. Once it has loaded, [`adopt_style`] and [`carry_theme`] style it.
//! Each render then goes through [`apply_styles`], [`fill`], [`decorate`] and
//! [`settle`], in that order: [`decorate`] and [`settle`] look for attributes
//! that [`fill`] puts on the page. They are separate because the editor adds its
//! own marks in between. A page nobody edits has nothing to add.

use js_sys::JsString;
use leptos::{html, prelude::*};
use std::collections::BTreeMap;
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{Document, Element, Url};

use crate::{
    diagram_edit, document_settings, link_controls, media_properties,
    named_styles::{self, NamedStyle},
    passthrough_block, pdf_preview,
    render::{self, Preview},
    style, theme,
};

pub(crate) const PREVIEW_URL: &str = "about:srcdoc";

/// What a project's canvas may do. `allow-scripts` is there for the editor, not
/// for the document: WebKit, which the Mac app runs on, calls no event listener
/// in a frame without it, not even the ones the editor adds from outside.
/// Never leave it without [`PROJECT_POLICY`].
pub(crate) const PROJECT_SANDBOX: &str =
    "allow-same-origin allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads";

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
pub(crate) fn preview_shell(base: Option<&str>, project: bool) -> String {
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

/// Styles a frame's document, once: later calls do nothing.
pub(crate) fn adopt_style(document: &Document) {
    if let Err(error) = style::adopt(document, &preview_style(), PREVIEW_STYLE_ID) {
        web_sys::console::error_1(&error);
    }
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

/// The editor's shell inside the iframe. A followed link can load a separate
/// document in the same frame, including a page with its own `#content`.
pub(crate) fn preview_document(frame: NodeRef<html::Iframe>) -> Option<Document> {
    let document = frame.get_untracked()?.content_document()?;
    let url = document.url().ok()?;
    (url.split('#').next() == Some(PREVIEW_URL)).then_some(document)
}

/// The `#content` div inside the preview iframe.
pub(crate) fn preview_content(frame: NodeRef<html::Iframe>) -> Option<Element> {
    preview_document(frame)?.get_element_by_id("content")
}

/// Carries the page's theme into the preview: custom properties stop at the
/// iframe, so the preview's are read off the editor's element, resolved, and
/// written into a stylesheet of the preview's own (see [`theme`]).
pub(crate) fn carry_theme(frame: NodeRef<html::Iframe>) {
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
pub(crate) fn follow_color_scheme(frame: NodeRef<html::Iframe>) {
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

pub(crate) fn matching_template(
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

/// The named styles and layout rules `src` is shown with. A publishing profile
/// with `fixed` styles uses those whatever template the document matches.
fn document_styles(
    src: &str,
    fixed: &[NamedStyle],
    templates: &[pdf_preview::Template],
) -> (Vec<NamedStyle>, String) {
    let (themed, layout_css) = if fixed.is_empty() {
        matching_template(&document_settings::read(src), templates)
            .map(|index| {
                let template = &templates[index];
                let css = template
                    .writer
                    .as_ref()
                    .map(|layout| layout.canvas_styles())
                    .unwrap_or_default();
                (template.styles.clone(), css)
            })
            .unwrap_or_default()
    } else {
        (fixed.to_vec(), String::new())
    };
    (named_styles::with_standard_roles(themed), layout_css)
}

/// Puts the styles for `src` on the page, and returns the named ones.
pub(crate) fn apply_styles(
    document: &Document,
    src: &str,
    fixed: &[NamedStyle],
    templates: &[pdf_preview::Template],
) -> Vec<NamedStyle> {
    let (styles, layout_css) = document_styles(src, fixed, templates);
    if let Err(error) = style::replace(
        document,
        &format!("{}\n{layout_css}", named_styles::stylesheet(&styles)),
        named_styles::STYLESHEET,
    ) {
        web_sys::console::warn_1(&error);
    }
    styles
}

/// Replaces what the page shows with `preview`, and takes its media.
pub(crate) fn fill(
    content: &Element,
    preview: &mut Preview,
    assets_root: Option<&str>,
    bind_media: Option<js_sys::Function>,
) {
    media_properties::set_canvas_media(
        content,
        &preview.html,
        std::mem::take(&mut preview.images),
        std::mem::take(&mut preview.playback),
        assets_root,
        bind_media,
    );
}

/// Gives the pictures in `revisions` addresses of their own on a page. A browser
/// keeps showing the old content for an address that it has on the page. `root`
/// is where the addresses of the project's files start.
pub(crate) fn renew_pictures(page: &Element, root: &str, revisions: &BTreeMap<String, String>) {
    if revisions.is_empty() {
        return;
    }
    // Many disks open a picture by a name in other letters too.
    let folded = |name: &str| String::from(JsString::from(name).normalize("NFC")).to_lowercase();
    let revisions: BTreeMap<_, _> = revisions
        .iter()
        .map(|(name, revision)| (folded(name), revision))
        .collect();
    let base = page.base_uri().ok().flatten().unwrap_or_default();
    let revision = |address: &str| {
        let place = Url::new_with_base(address, &base).ok()?.pathname();
        let path = js_sys::decode_uri_component(place.strip_prefix(root)?).ok()?;
        revisions.get(&folded(&path.as_string()?))
    };
    for name in ["src", "poster"] {
        let Ok(found) = page.query_selector_all(&format!("[{name}]")) else {
            continue;
        };
        for element in (0..found.length()).filter_map(|at| found.item(at)) {
            let element: Element = element.unchecked_into();
            let address = element.get_attribute(name).unwrap_or_default();
            if let Some(revision) = revision(&address) {
                let plain = address.split('?').next().unwrap_or_default();
                let _ = element.set_attribute(name, &format!("{plain}?{revision}"));
            }
        }
    }
}

/// How [`decorate`] finishes a page.
pub(crate) struct Decoration {
    /// Also mark what the editor can open. Off for a page that is only read.
    pub rich: bool,
    /// Whether the publishing profile can draw each kind of diagram.
    pub sequence_diagrams: bool,
    pub graphviz_diagrams: bool,
}

/// Adds what the converter leaves out: links to included files, code line
/// numbers and highlights, and diagrams, which it takes from `preview`.
/// `include_url` finds the address of an include target, if it has one.
pub(crate) fn decorate(
    content: &Element,
    preview: &mut Preview,
    decoration: Decoration,
    include_url: impl Fn(&str) -> Option<String>,
) {
    let rich = decoration.rich;
    if !preview.include_targets.is_empty() {
        link_controls::mark_include_links(content, rich, &preview.include_targets, include_url);
    }
    if preview.compared {
        crate::compare::notes::show(content);
    } else {
        preview.verbatim.decorate_line_formatting(content);
    }
    if rich {
        passthrough_block::decorate(content, &preview.passthroughs);
    }
    diagram_edit::decorate(
        content,
        std::mem::take(&mut preview.diagrams),
        decoration.sequence_diagrams,
        decoration.graphviz_diagrams,
        rich,
    );
}

/// Swaps icons that cannot be shown for their text. Comes last, because the
/// editor can replace the image nodes while it marks the page.
pub(crate) fn settle(content: &Element) {
    media_properties::settle_project_icon_files(content);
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
    fn fixed_styles_win_over_the_matching_template() {
        let style = |role: &str| NamedStyle {
            role: role.into(),
            formatting: Default::default(),
        };
        let templates = [pdf_preview::Template {
            id: "report".into(),
            label: "Report".into(),
            doctype: None,
            theme: None,
            themesdir: None,
            styles: vec![style("from-template")],
            running_fields: Vec::new(),
            diagnostic: None,
            writer: None,
        }];
        let has = |fixed: &[NamedStyle], role: &str| {
            let (styles, _) = document_styles("= Report", fixed, &templates);
            styles.iter().any(|style| style.role == role)
        };

        assert!(has(&[], "from-template"));
        assert!(has(&[style("fixed")], "fixed"));
        assert!(!has(&[style("fixed")], "from-template"));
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
        let shell = preview_shell(
            Some("https://x.example/\"><script>alert(1)</script>?a&b"),
            false,
        );

        assert!(!shell.contains("<script"), "{shell}");
        assert!(
            shell.contains(
                "href=\"https://x.example/&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;?a&amp;b\""
            ),
            "{shell}"
        );
    }
}
