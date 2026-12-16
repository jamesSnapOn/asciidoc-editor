//! Places contextual actions beside links, images, and section headings in the preview.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use leptos::prelude::{TimeoutHandle, set_timeout_with_handle};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{
    Document, Element, Event, HtmlElement, KeyboardEvent, MouseEvent, Node, PointerEvent,
};

use crate::{link_edit, passthrough_block, toc, wysiwyg};

const EDIT_LINK: &str = "data-edit-link";
pub(crate) const PROJECT_REFERENCE: &str = "data-edit-project-reference";
const EDIT_INCLUDE: &str = "data-edit-include";
pub(crate) const EDIT_DISCLOSURE: &str = "data-edit-disclosure";
const LINK_SELECTOR: &str = "a[data-edit-link]";
const INCLUDE_SELECTOR: &str = "[data-edit-include]";
const IMAGE_SELECTOR: &str = "[data-edit-image][data-edit-line]";
const MEDIA_SELECTOR: &str = "[data-edit-media][data-edit-line]";
const DIAGRAM_SELECTOR: &str = "[data-edit-diagram-settings][data-edit-line]";
const EQUATION_SELECTOR: &str = "[data-edit-equation][data-edit-line]";
const TABLE_SELECTOR: &str = "table.tableblock[data-source-line]";
const DOCUMENT_DETAILS_SELECTOR: &str = ".document-details[tabindex]";
const CONTENTS_SELECTOR: &str = "[data-edit-generated-contents]";
const INLINE_SELECTOR: &str = "[data-edit-inline-macro]";
const SECTION_SELECTOR: &str = ":is(h2, h3, h4, h5, h6)[data-edit-line][data-edit-level]";
const BLOCK_SELECTOR: &str = ":is(.paragraph > p, .listingblock pre, .literalblock pre, [data-edit-break])[data-edit-line]:not(li *, dd *, td *, th *)";
const INCLUDED_PARAGRAPH_SELECTOR: &str = "p[data-edit-included-paragraph]";
const INCLUDED_SECTION_SELECTOR: &str = "[data-edit-included-section]";
const LIST_ATTACHMENT_SELECTOR: &str = ":is(li,dd) > :is(.listingblock,.literalblock) > .content > pre[data-edit-line], :is(li,dd) > .paragraph > p[data-edit-line]";
const LIST_ITEM_SELECTOR: &str = ":is(ol, ul)[data-edit-line] li, li[data-edit-included-item], li:has(> p[data-edit-list-prefix]:not([data-edit-description-definition]))";
const BIBLIOGRAPHY_SELECTOR: &str = "ul.bibliography > li";
const DESCRIPTION_TERM: &str = "data-edit-description-term";
const DESCRIPTION_LAYOUT: &str = "data-edit-description-layout";
const DESCRIPTION_ENTRY_BODY: &str =
    "[data-edit-description-entry][data-edit-description-definition]";
const TOOLS_ID: &str = "ade-preview-tools";
const OPEN_ID: &str = "ade-open-include";
const REMOVE_ID: &str = "ade-remove-include";
const OVERLAY_ID: &str = "ade-preview-action";
const RESIZE_ID: &str = "ade-preview-resize";
const RESIZE_OUTLINE_ID: &str = "ade-preview-resize-outline";
const BUTTON_SIZE: f64 = 26.0;
const BUTTON_GAP: f64 = 4.0;
const RESIZE_SIZE: f64 = 18.0;

pub const STYLE: &str = r#"
#ade-preview-tools {
    position: fixed;
    z-index: 20;
    display: flex;
    gap: 2px;
}
#ade-preview-tools button {
    display: grid;
    place-items: center;
    box-sizing: border-box;
    inline-size: 26px;
    block-size: 26px;
    padding: 0;
    border: 1px solid var(--ade-preview-border, #ccc);
    border-radius: 4px;
    background: var(--ade-preview-bg, #fff);
    color: var(--ade-preview-link, #2156a5);
    cursor: pointer;
}
#ade-preview-tools .editor-icon, #ade-preview-resize .editor-icon {
    width: 17px;
    height: 17px;
    pointer-events: none;
}
#ade-preview-tools[hidden], #ade-preview-tools button[hidden] { display: none; }
#ade-preview-tools button:hover { background: #e8f1fa; }
#ade-preview-tools #ade-remove-include { color: #b3261e; }
#ade-preview-tools button:focus-visible { outline: 2px solid currentColor; }
#ade-preview-resize {
    position: fixed;
    z-index: 22;
    inline-size: 18px;
    block-size: 18px;
    box-sizing: border-box;
    padding: 0;
    border: 1px solid var(--ade-preview-link, #2156a5);
    border-radius: 3px;
    background: var(--ade-preview-bg, #fff);
    color: var(--ade-preview-link, #2156a5);
    display: grid;
    place-items: center;
    cursor: nwse-resize;
}
#ade-preview-resize[hidden] { display: none; }
#ade-preview-resize .editor-icon { width: 14px; height: 14px; }
#ade-preview-resize:focus-visible { outline: 2px solid currentColor; }
#ade-preview-resize-outline {
    position: fixed;
    z-index: 21;
    pointer-events: none;
    box-sizing: border-box;
    border: 1px dashed var(--ade-preview-link, #2156a5);
}
"#;

#[derive(Clone)]
pub enum Action {
    EditInline(link_edit::Edit),
    EditSection(toc::Entry),
    AddSection,
}

#[derive(Clone)]
pub struct Control {
    pub action: Action,
    pub label: String,
}

impl Action {
    pub fn target(&self) -> String {
        match self {
            Self::EditInline(edit) => edit.target().to_string(),
            Self::EditSection(entry) => format!("#{}", entry.target()),
            Self::AddSection => String::new(),
        }
    }

    pub fn unique_match(&self, controls: &[Control]) -> Option<usize> {
        let mut matches =
            controls
                .iter()
                .enumerate()
                .filter(|(_, control)| match (self, &control.action) {
                    (Self::EditInline(a), Self::EditInline(b)) => {
                        a.href() == b.href() && a.authored() == b.authored()
                    }
                    (Self::EditSection(a), Self::EditSection(b)) => {
                        a.target() == b.target() && a.title() == b.title()
                    }
                    _ => false,
                });
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

pub fn has_focus(element: &Element) -> bool {
    element.has_attribute(EDIT_LINK)
        || element.has_attribute(EDIT_INCLUDE)
        || element.has_attribute("data-edit-inline-macro")
        || element.has_attribute(DESCRIPTION_TERM)
        || element.has_attribute(passthrough_block::MARKER)
        || element.has_attribute(DESCRIPTION_LAYOUT)
        || element.matches(TABLE_SELECTOR).unwrap_or(false)
        || element.matches(DOCUMENT_DETAILS_SELECTOR).unwrap_or(false)
        || element.matches(CONTENTS_SELECTOR).unwrap_or(false)
        || matches!(element.id().as_str(), TOOLS_ID | OPEN_ID | REMOVE_ID | OVERLAY_ID | RESIZE_ID)
}

pub fn selected(document: &Document) -> Option<usize> {
    if let Some(index) = document
        .active_element()
        .and_then(|element| link_index(&element))
    {
        return Some(index);
    }
    let selection = document.get_selection().ok()??;
    let start = selection_element(selection.anchor_node()?)?;
    let end = selection_element(selection.focus_node()?)?;
    let index = link_index(&start)?;
    (link_index(&end) == Some(index)).then_some(index)
}

fn selection_element(node: Node) -> Option<Element> {
    if node.node_type() == Node::ELEMENT_NODE {
        Some(node.unchecked_into())
    } else {
        node.parent_element()
    }
}

fn link_index(element: &Element) -> Option<usize> {
    marked_link(element)?.get_attribute(EDIT_LINK)?.parse().ok()
}

fn marked_link(element: &Element) -> Option<Element> {
    element.closest(LINK_SELECTOR).ok()?
}

pub(crate) enum LocalAction {
    EditLink(usize),
    EditInclude(usize),
    OpenInclude(usize),
    RemoveInclude(usize),
    EditDisclosure(usize),
    EditBibliographyEntry(Element),
    EditImage(usize),
    ResizeImage {
        line: usize,
        width: u32,
        height: u32,
    },
    EditMedia(usize),
    EditEquation(usize),
    EditDiagram(usize, crate::diagram_edit::Kind),
    EditTable(usize),
    EditDocumentDetails,
    RemoveContents,
    EditInline(usize),
    DeleteSection(usize),
    DeleteIncludedSection(Element),
    DeleteBlock(usize),
    DeleteIncludedParagraph(Element),
    DeleteListItem(Element),
    DeleteDescriptionEntry(crate::list_edit::DescriptionSelection),
    EditDescriptionTerm(usize),
    EditPlainPassthrough(usize),
    EditDescriptionLayout(usize),
}

impl LocalAction {
    fn for_target(element: &Element) -> Option<Self> {
        if element.matches(DOCUMENT_DETAILS_SELECTOR).ok()? {
            return Some(Self::EditDocumentDetails);
        }
        if element.matches(CONTENTS_SELECTOR).ok()? {
            return Some(Self::RemoveContents);
        }
        if let Some(line) = element
            .get_attribute(EDIT_INCLUDE)
            .and_then(|line| line.parse().ok())
        {
            return Some(Self::EditInclude(line));
        }
        if let Some(line) = element.get_attribute(EDIT_DISCLOSURE).and_then(|line| line.parse().ok()) {
            return Some(Self::EditDisclosure(line));
        }
        if let Some(line) = element
            .get_attribute(DESCRIPTION_TERM)
            .and_then(|line| line.parse().ok())
        {
            return Some(Self::EditDescriptionTerm(line));
        }
        if element.matches(DESCRIPTION_ENTRY_BODY).ok()? {
            return wysiwyg::description_entry_selection(element).map(Self::DeleteDescriptionEntry);
        }
        if let Some(line) = element
            .get_attribute(passthrough_block::MARKER)
            .and_then(|line| line.parse().ok())
        {
            return Some(Self::EditPlainPassthrough(line));
        }
        if let Some(line) = element
            .get_attribute(DESCRIPTION_LAYOUT)
            .and_then(|line| line.parse().ok())
        {
            return Some(Self::EditDescriptionLayout(line));
        }
        if let Some(index) = element
            .get_attribute(EDIT_LINK)
            .and_then(|value| value.parse().ok())
        {
            return Some(Self::EditLink(index));
        }
        if let Some(index) = element
            .get_attribute("data-edit-inline-macro")
            .and_then(|value| value.parse().ok())
        {
            return Some(Self::EditInline(index));
        }
        if element.matches(TABLE_SELECTOR).ok()? {
            return Some(Self::EditTable(
                element.get_attribute("data-source-line")?.parse().ok()?,
            ));
        }
        if element.matches(BIBLIOGRAPHY_SELECTOR).ok()? {
            return Some(Self::EditBibliographyEntry(element.clone()));
        }
        if element.matches(LIST_ITEM_SELECTOR).ok()? {
            return Some(Self::DeleteListItem(element.clone()));
        }
        if element.matches(INCLUDED_PARAGRAPH_SELECTOR).ok()? {
            return Some(Self::DeleteIncludedParagraph(element.clone()));
        }
        if element.matches(INCLUDED_SECTION_SELECTOR).ok()? {
            return Some(Self::DeleteIncludedSection(element.clone()));
        }
        let line = element.get_attribute("data-edit-line")?.parse().ok()?;
        if element.matches(IMAGE_SELECTOR).ok()? {
            return Some(Self::EditImage(line));
        }
        if element.matches(MEDIA_SELECTOR).ok()? {
            return Some(Self::EditMedia(line));
        }
        if element.matches(DIAGRAM_SELECTOR).ok()? {
            let kind = if element
                .get_attribute(crate::diagram_edit::EDITABLE)
                .as_deref()
                == Some("graphviz")
            {
                crate::diagram_edit::Kind::Graphviz
            } else {
                crate::diagram_edit::Kind::PlantUml
            };
            return Some(Self::EditDiagram(line, kind));
        }
        if element.matches(EQUATION_SELECTOR).ok()? {
            return Some(Self::EditEquation(line));
        }
        if element.matches(SECTION_SELECTOR).ok()? {
            return Some(Self::DeleteSection(line));
        }
        (element.matches(BLOCK_SELECTOR).ok()? || element.matches(LIST_ATTACHMENT_SELECTOR).ok()?)
            .then_some(Self::DeleteBlock(line))
    }

    fn set_button(&self, button: &HtmlElement) {
        let (label, shortcut, icon) = match self {
            Self::EditLink(_) => ("Edit link", "Alt+Enter", "pencil"),
            Self::OpenInclude(_) => ("Open included file", "Enter", "open"),
            Self::RemoveInclude(_) => ("Remove reference", "Alt+Shift+Enter", "trash"),
            Self::EditInclude(_) => ("Edit include", "Alt+Enter", "pencil"),
            Self::EditDisclosure(_) => ("Edit collapsible block", "Alt+Enter", "pencil"),
            Self::EditBibliographyEntry(_) => ("Edit bibliography entry", "Alt+Enter", "pencil"),
            Self::EditImage(_) => ("Edit image", "Alt+Enter", "pencil"),
            Self::ResizeImage { .. } => ("Resize image", "Enter", "resize"),
            Self::EditMedia(_) => ("Edit media", "Alt+Enter", "pencil"),
            Self::EditDiagram(_, kind) => (kind.form_name(true), "Alt+Enter", "pencil"),
            Self::EditEquation(_) => ("Edit equation", "Alt+Enter", "pencil"),
            Self::EditTable(_) => ("Edit table", "Alt+Enter", "pencil"),
            Self::EditDocumentDetails => ("Edit document details", "Alt+Enter", "pencil"),
            Self::RemoveContents => ("Remove table of contents", "Alt+Shift+Enter", "trash"),
            Self::EditInline(_) => ("Edit inline element", "Alt+Enter", "pencil"),
            Self::DeleteSection(_) | Self::DeleteIncludedSection(_) => {
                ("Delete section", "Alt+Shift+Enter", "trash")
            }
            Self::DeleteBlock(_) => ("Delete block", "Alt+Shift+Enter", "trash"),
            Self::DeleteIncludedParagraph(_) => ("Delete paragraph", "Alt+Shift+Enter", "trash"),
            Self::DeleteListItem(_) => ("Delete list item", "Alt+Shift+Enter", "trash"),
            Self::DeleteDescriptionEntry(_) => ("Delete description entry", "Alt+Shift+Enter", "trash"),
            Self::EditDescriptionTerm(_) => ("Edit description term", "Alt+Enter", "pencil"),
            Self::EditPlainPassthrough(_) => ("Edit plain passthrough", "Alt+Enter", "pencil"),
            Self::EditDescriptionLayout(_) => ("Edit description list layout", "Alt+Enter", "pencil"),
        };
        let label = crate::i18n::action(label);
        let _ = button.set_attribute("aria-label", label);
        let _ = button.set_attribute("title", &format!("{label} ({shortcut})"));
        crate::editor_icon::set_icon(button, icon);
    }
}

fn action_target(element: &Element) -> Option<Element> {
    element
        .closest(INLINE_SELECTOR)
        .ok()
        .flatten()
        .or_else(|| element.closest(INCLUDE_SELECTOR).ok().flatten())
        .or_else(|| marked_link(element))
        .or_else(|| element.closest(&format!("[{EDIT_DISCLOSURE}]")).ok().flatten())
        .or_else(|| element.closest(CONTENTS_SELECTOR).ok().flatten())
        .or_else(|| {
            element
                .closest(&format!("[{}]", passthrough_block::MARKER))
                .ok()
                .flatten()
        })
        .or_else(|| {
            element
                .closest(&format!("[{DESCRIPTION_TERM}]"))
                .ok()
                .flatten()
        })
        .or_else(|| element.closest(IMAGE_SELECTOR).ok().flatten())
        .or_else(|| element.closest(MEDIA_SELECTOR).ok().flatten())
        .or_else(|| element.closest(EQUATION_SELECTOR).ok().flatten())
        .or_else(|| element.closest(DIAGRAM_SELECTOR).ok().flatten())
        .or_else(|| element.closest(TABLE_SELECTOR).ok().flatten())
        .or_else(|| element.closest(DOCUMENT_DETAILS_SELECTOR).ok().flatten())
        .or_else(|| element.closest(SECTION_SELECTOR).ok().flatten())
        .or_else(|| element.closest(INCLUDED_SECTION_SELECTOR).ok().flatten())
        .or_else(|| element.closest(BIBLIOGRAPHY_SELECTOR).ok().flatten())
        .or_else(|| element.closest(LIST_ATTACHMENT_SELECTOR).ok().flatten())
        .or_else(|| element.closest(LIST_ITEM_SELECTOR).ok().flatten())
        .or_else(|| element.closest(INCLUDED_PARAGRAPH_SELECTOR).ok().flatten())
        .or_else(|| element.closest(DESCRIPTION_ENTRY_BODY).ok().flatten())
        .or_else(|| {
            element
                .closest(&format!("[{DESCRIPTION_LAYOUT}]"))
                .ok()
                .flatten()
        })
        .or_else(|| element.closest(BLOCK_SELECTOR).ok().flatten())
}

/// Bind parsed include references, leaving authored links with the same role alone.
pub(crate) fn mark_include_links(
    content: &Element,
    rich: bool,
    targets: &std::collections::HashMap<usize, String>,
    resolve: impl Fn(&str) -> Option<String>,
) {
    let Ok(containers) = content.query_selector_all("div[data-edit-includes]") else {
        return;
    };
    for index in 0..containers.length() {
        let Some(container) = containers.item(index) else {
            continue;
        };
        let container = container.unchecked_ref::<Element>();
        let Some(lines) = container.get_attribute("data-edit-includes") else {
            continue;
        };
        let _ = container.remove_attribute("data-edit-includes");
        if container.class_list().contains("listingblock")
            || container.class_list().contains("literalblock")
        {
            if rich {
                mark_listing_include(container, &lines);
            }
            continue;
        }
        let Ok(links) = container.query_selector_all("p a.include[href]") else {
            continue;
        };
        let lines: Vec<_> = lines.split(',').collect();
        if links.length() as usize != lines.len() {
            continue;
        }
        for (index, line) in lines.into_iter().enumerate() {
            let (Ok(number), Some(node)) = (line.parse(), links.item(index as u32)) else {
                continue;
            };
            let link = node.unchecked_ref::<Element>();
            if rich {
                let _ = link.set_attribute(EDIT_INCLUDE, line);
            }
            // Only synthetic includes get a route. Ordinary authored links
            // with role=include have no line marker, even in the same block.
            let target = targets.get(&number).map(String::as_str).unwrap_or_default();
            if let Some(url) = (!target.is_empty()).then(|| resolve(target)).flatten() {
                // Copy Link and the browser's Open Link command use href
                // directly. This anchor is a generated placeholder, so the
                // directive and its attribute spelling stay in the source.
                let _ = link.set_attribute("href", &url);
                let _ = link.set_attribute("target", "_blank");
                let _ = link.set_attribute("rel", "noopener");
                let _ = link.set_attribute(PROJECT_REFERENCE, &url);
            } else {
                let _ = link.set_attribute("data-include-unavailable", target);
            }
        }
    }
}

fn mark_listing_include(container: &Element, marker: &str) {
    let Ok(Some(pre)) = container.query_selector(":scope > .content > pre") else {
        return;
    };
    let Some(text) = pre.text_content() else {
        return;
    };
    let host = pre
        .query_selector(":scope > code")
        .ok()
        .flatten()
        .unwrap_or_else(|| pre.clone());
    if let Some((proof, lines)) = marker.split_once(';') {
        let _ = mark_mixed_listing(&host, &text, proof, lines);
        return;
    }
    let Some(target) = crate::include_edit::secure_include_target(&text) else {
        return;
    };
    if marker.parse::<usize>().is_err() {
        return;
    }
    let start = text.len() - text.trim_start().len();
    let mut visible = text.clone();
    visible.replace_range(start..start + text.trim().len(), target);
    host.set_text_content(Some(&visible));
    bind_listing_reference(&pre, marker, target);
}

fn mark_mixed_listing(host: &Element, text: &str, proof: &str, lines: &str) -> Option<()> {
    let expected = u64::from_str_radix(proof, 16).ok()?;
    if crate::include_edit::listing_text_fingerprint(text) != expected {
        return None;
    }
    let body = host
        .first_child()
        .filter(|node| node.node_type() == Node::TEXT_NODE && node.next_sibling().is_none())?;
    let document = host.owner_document()?;
    let rows = text.split('\n').collect::<Vec<_>>();
    let lines = lines.split(',').collect::<Vec<_>>();
    if rows.len() != lines.len() {
        return None;
    }

    let mut markers = Vec::new();
    let mut start = 0;
    for (row, line) in rows.into_iter().zip(lines) {
        let end = start + u32::try_from(row.encode_utf16().count()).ok()?;
        if !line.is_empty() {
            line.parse::<usize>().ok()?;
            let target = crate::include_edit::secure_include_target(row)?;
            markers.push((start, end, line, target));
        }
        start = end + 1;
    }

    // Work from the last row back, keeping the previous coordinates on the
    // same text node. The wrapper changes neither line breaks nor visible code.
    for (start, end, line, target) in markers.into_iter().rev() {
        let reference = document.create_element("span").ok()?;
        let range = document.create_range().ok()?;
        range.set_start(&body, start).ok()?;
        range.set_end(&body, end).ok()?;
        range.surround_contents(reference.unchecked_ref()).ok()?;
        bind_listing_reference(&reference, line, target);
    }
    Some(())
}

// Update the editor's controls without regenerating the document or losing the caret.
pub(crate) fn localize(document: &Document, swedish: bool) {
    if let Some(root) = document.document_element() {
        let _ = root.set_attribute("data-ade-language", if swedish { "sv" } else { "en" });
    }
    for (selector, attribute, english) in [
        ("#ade-preview-resize", "aria-label", "Resize image"),
        ("#ade-preview-resize", "title", "Drag to resize. Press Enter for image dimensions."),
        ("[data-edit-generated-contents]", "aria-label", "Table of contents"),
        ("#content > .document-details", "aria-label", "Document details"),
    ] {
        if let Ok(Some(control)) = document.query_selector(selector) {
            let _ = control.set_attribute(attribute, if swedish { crate::i18n::lookup(english) } else { english });
        }
    }
}

fn bind_listing_reference(reference: &Element, line: &str, target: &str) {
    let _ = reference.set_attribute(EDIT_INCLUDE, line);
    let _ = reference.set_attribute("tabindex", "0");
    let _ = reference.set_attribute("aria-label", &crate::i18n::action("Included file {}").replace("{}", target));
    let _ = reference.set_attribute("aria-keyshortcuts", "Alt+Enter");
}

pub(crate) fn focus_include(document: &Document, line: usize) {
    if let Ok(Some(reference)) = document.query_selector(&format!("[{EDIT_INCLUDE}=\"{line}\"]")) {
        let _ = reference.unchecked_ref::<HtmlElement>().focus();
    }
}

fn event_element(event: &Event) -> Option<Element> {
    // The preview has its own JavaScript realm. In this delegation, the event
    // target is a DOM node, which can be inspected without instanceof.
    selection_element(event.target()?.unchecked_into())
}

/// Clears the local action before the preview replaces its rendered content.
pub fn hide(document: &Document) {
    for id in [TOOLS_ID, RESIZE_ID, RESIZE_OUTLINE_ID] {
        if let Some(element) = document.get_element_by_id(id) {
            let _ = element.set_attribute("hidden", "");
        }
    }
}

/// Adds contextual tools outside the rendered content, owned by this iframe.
pub fn attach(document: &Document, run: impl Fn(LocalAction) + 'static) {
    if document.get_element_by_id(OVERLAY_ID).is_some() {
        return;
    }
    let (Some(body), Ok(tools)) = (document.body(), document.create_element("div")) else {
        return;
    };
    tools.set_id(TOOLS_ID);
    let _ = tools.set_attribute("hidden", "");
    let make = |id| {
        let button = document.create_element("button").ok()?;
        button.set_id(id);
        button.set_attribute("type", "button").ok()?;
        tools.append_child(&button).ok()?;
        Some(button.unchecked_into::<HtmlElement>())
    };
    let (Some(open), Some(edit), Some(remove)) = (make(OPEN_ID), make(OVERLAY_ID), make(REMOVE_ID)) else {
        return;
    };
    if body.append_child(&tools).is_err() {
        return;
    }
    let (Ok(grip), Ok(outline)) = (
        document.create_element("button"),
        document.create_element("div"),
    ) else {
        return;
    };
    grip.set_id(RESIZE_ID);
    crate::editor_icon::set_icon(&grip, "resize");
    let _ = grip.set_attribute("type", "button");
    let _ = grip.set_attribute("aria-label", crate::i18n::action("Resize image"));
    let _ = grip.set_attribute("title", crate::i18n::action("Drag to resize. Press Enter for image dimensions."));
    outline.set_id(RESIZE_OUTLINE_ID);
    let _ = outline.set_attribute("aria-hidden", "true");
    for element in [&grip, &outline] {
        let _ = element.set_attribute("hidden", "");
        if body.append_child(element).is_err() {
            return;
        }
    }

    let overlay = Rc::new(Overlay {
        button: tools.unchecked_into(),
        open, edit, remove,
        grip: grip.unchecked_into(),
        outline: outline.unchecked_into(),
        drag: RefCell::new(None),
        target: RefCell::new(None),
        hide_timer: Cell::new(None),
    });
    let run = Rc::new(run);
    attach_resize(document, &overlay, Rc::clone(&run));

    // The editing canvas listens for mousedown to start a new paragraph.
    // Stop this one at the button without taking focus away from the editor.
    let mouse_down = Closure::<dyn FnMut(MouseEvent)>::new(|event: MouseEvent| {
        event.prevent_default();
        event.stop_propagation();
    });
    if overlay
        .button
        .add_event_listener_with_callback("mousedown", mouse_down.as_ref().unchecked_ref())
        .is_ok()
    {
        mouse_down.forget();
    }

    // The space between an inline object and its pencil belongs to the
    // underlying paragraph (or list, table, etc.). Keep the current action
    // while crossing it, without putting a click target over adjacent text.
    let crossing = Rc::new(Cell::new(false));
    for event_name in ["mouseover", "mousemove", "focusin"] {
        let overlay = Rc::clone(&overlay);
        let crossing = Rc::clone(&crossing);
        wysiwyg::listen(document, event_name, move |event: Event| {
            // Leaving the gap within the same paragraph won't fire mouseover.
            // Only track pointer motion during that short transition.
            let was_crossing = crossing.replace(false);
            if event_name == "mousemove" && (!was_crossing || overlay.button.hidden()) {
                return;
            }
            let Some(target) = event_element(&event) else {
                return;
            };
            if matches!(target.id().as_str(), TOOLS_ID | OPEN_ID | REMOVE_ID | OVERLAY_ID | RESIZE_ID)
                || overlay.drag.borrow().is_some()
            {
                overlay.cancel_hide();
            } else if event_name != "focusin" && overlay.in_button_gap(event.unchecked_ref()) {
                crossing.set(true);
                overlay.cancel_hide();
            } else if let Some(target) = action_target(&target)
                && let Some(action) = LocalAction::for_target(&target)
            {
                overlay.show(target, action);
            } else {
                overlay.defer_hide();
            }
        });
    }
    let on_exit = Rc::clone(&overlay);
    wysiwyg::listen(document, "mouseout", move |event: MouseEvent| {
        if event.related_target().is_none() {
            on_exit.defer_hide();
        }
    });
    let on_blur = Rc::clone(&overlay);
    wysiwyg::listen(document, "focusout", move |_: Event| on_blur.defer_hide());

    // Scroll events on containers do not bubble. Capture keeps the overlay
    // aligned for a target in a scrolling block as well as when the page moves.
    let on_scroll = Rc::clone(&overlay);
    let scroll = Closure::<dyn FnMut(Event)>::new(move |_: Event| on_scroll.reposition());
    if document
        .add_event_listener_with_callback_and_bool("scroll", scroll.as_ref().unchecked_ref(), true)
        .is_ok()
    {
        scroll.forget();
    }
    if let Some(window) = document.default_view() {
        let on_resize = Rc::clone(&overlay);
        let resize = Closure::<dyn FnMut(Event)>::new(move |_: Event| on_resize.reposition());
        if window
            .add_event_listener_with_callback("resize", resize.as_ref().unchecked_ref())
            .is_ok()
        {
            resize.forget();
        }
    }

    let on_click = Rc::clone(&overlay);
    let run_on_click = Rc::clone(&run);
    wysiwyg::listen(document, "click", move |event: MouseEvent| {
        if !on_click.grip.hidden()
            && event.detail() == 0
            && event_element(event.as_ref()).is_some_and(|target| target.id() == RESIZE_ID)
        {
            let action = on_click
                .current_target()
                .as_ref()
                .and_then(LocalAction::for_target);
            on_click.dismiss();
            if let Some(action) = action {
                run_on_click(action);
            }
            return;
        }
        let Some(clicked) = event_element(event.as_ref()) else { return };
        if on_click.button.hidden() || !matches!(clicked.id().as_str(), OPEN_ID | OVERLAY_ID | REMOVE_ID) {
            return;
        }
        let action = on_click.current_target().as_ref().and_then(LocalAction::for_target)
            .map(|action| match (clicked.id().as_str(), action) {
                (OPEN_ID, LocalAction::EditInclude(line)) => LocalAction::OpenInclude(line),
                (REMOVE_ID, LocalAction::EditInclude(line)) => LocalAction::RemoveInclude(line),
                (_, other) => other,
            });
        on_click.dismiss();
        if let Some(action) = action {
            run_on_click(action);
        }
    });

    let keyboard_document = document.clone();
    wysiwyg::listen(document, "keydown", move |event: KeyboardEvent| {
        if event.key() == "Escape" && !event.is_composing() && !overlay.button.hidden() {
            event.prevent_default();
            if keyboard_document
                .active_element()
                .is_some_and(|active| matches!(active.id().as_str(), TOOLS_ID | OPEN_ID | REMOVE_ID | OVERLAY_ID | RESIZE_ID))
                && let Some(target) = overlay.current_target()
            {
                let _ = target.unchecked_ref::<HtmlElement>().focus();
            }
            overlay.dismiss();
        } else if event.key() == "Enter"
            && event.alt_key()
            && !event.ctrl_key()
            && !event.meta_key()
            && !event.is_composing()
            && let Some(action) = keyboard_document
                .active_element()
                .as_ref()
                .and_then(|element| {
                    event
                        .shift_key()
                        .then(|| wysiwyg::description_entry_selection(element))
                        .flatten()
                        .map(LocalAction::DeleteDescriptionEntry)
                })
                .or_else(|| {
                    if event.shift_key() {
                        return None;
                    }
                    // Inside an editable inline phrase, Chromium may send
                    // Enter to the enclosing editing host. The caret still
                    // identifies the inline object's properties.
                    let node = keyboard_document.get_selection().ok()??.focus_node()?;
                    let element: Element = if node.node_type() == Node::ELEMENT_NODE {
                        node.unchecked_into()
                    } else {
                        node.parent_element()?
                    };
                    element
                        .closest(INLINE_SELECTOR)
                        .ok()??
                        .get_attribute("data-edit-inline-macro")?
                        .parse()
                        .ok()
                        .map(LocalAction::EditInline)
                })
                .or_else(|| {
                    keyboard_document
                        .active_element()
                        .as_ref()
                        .and_then(action_target)
                        .or_else(|| {
                            let item = wysiwyg::caret_item(&keyboard_document)?;
                            item.matches(LIST_ITEM_SELECTOR).ok()?.then_some(item)
                        })
                        .as_ref()
                        .and_then(LocalAction::for_target)
                })
            && (matches!(action, LocalAction::EditInclude(_)) || event.shift_key()
                == matches!(
                    action,
                    LocalAction::DeleteSection(_)
                        | LocalAction::RemoveContents
                        | LocalAction::DeleteIncludedSection(_)
                        | LocalAction::DeleteBlock(_)
                        | LocalAction::DeleteIncludedParagraph(_)
                        | LocalAction::DeleteListItem(_)
                        | LocalAction::DeleteDescriptionEntry(_)
                ))
        {
            event.prevent_default();
            // The canvas also handles Enter. This shortcut opens a panel
            // from the image block without inserting a paragraph below it.
            event.stop_immediate_propagation();
            overlay.dismiss();
            run(match action {
                LocalAction::EditInclude(line) if event.shift_key() => LocalAction::RemoveInclude(line),
                action => action,
            });
        }
    });
}

/// Marks only the converter's generated contents. The rollover control lives
/// outside the rendered document, like the other canvas actions.
pub(crate) fn mark_contents(content: &Element, id: &str) {
    let Ok(items) = content.query_selector_all("[id]") else { return };
    let mut matched = (0..items.length()).filter_map(|index| {
        let element: Element = items.item(index)?.unchecked_into();
        (element.id() == id).then_some(element)
    });
    let Some(toc) = matched.next() else { return };
    if matched.next().is_some() || toc.tag_name() != "DIV" {
        return;
    }
    if toc.query_selector(":scope > ul[class^='sectlevel']").ok().flatten().is_none() {
        return;
    }
    let _ = toc.set_attribute("data-edit-generated-contents", "");
    let _ = toc.set_attribute("tabindex", "0");
    let _ = toc.set_attribute("role", "navigation");
    let _ = toc.set_attribute("aria-label", crate::i18n::action("Table of contents"));
    let _ = toc.set_attribute("aria-keyshortcuts", "Alt+Shift+Enter");
}

struct Overlay {
    button: HtmlElement,
    open: HtmlElement,
    edit: HtmlElement,
    remove: HtmlElement,
    grip: HtmlElement,
    outline: HtmlElement,
    drag: RefCell<Option<ImageDrag>>,
    target: RefCell<Option<Element>>,
    hide_timer: Cell<Option<TimeoutHandle>>,
}

impl Overlay {
    fn in_button_gap(&self, event: &MouseEvent) -> bool {
        if self.button.hidden() {
            return false;
        }
        let button = self.button.get_bounding_client_rect();
        let x = f64::from(event.client_x());
        let y = f64::from(event.client_y());
        // Mouse coordinates are integral, but layout edges can be fractional.
        let gap = BUTTON_GAP + 1.0;
        if x < button.left() - gap
            || x > button.right() + gap
            || y < button.top() - 1.0
            || y > button.bottom() + 1.0
        {
            return false;
        }
        let Some(target) = self.current_target() else {
            return false;
        };
        let rect = target.get_bounding_client_rect();
        if rect.right() <= button.left() {
            x >= rect.right() - 1.0 && x <= button.left() + 1.0
        } else {
            x <= rect.left() + 1.0 && x >= button.right() - 1.0
        }
    }

    fn current_target(&self) -> Option<Element> {
        self.target
            .borrow()
            .as_ref()
            .filter(|target| target.is_connected())
            .cloned()
    }

    fn show(&self, target: Element, action: LocalAction) {
        self.cancel_hide();
        self.target.replace(Some(target));
        let include = matches!(action, LocalAction::EditInclude(_));
        self.open.set_hidden(!include);
        self.remove.set_hidden(!include);
        if let LocalAction::EditInclude(line) = action {
            LocalAction::OpenInclude(line).set_button(&self.open);
            LocalAction::RemoveInclude(line).set_button(&self.remove);
        }
        action.set_button(&self.edit);
        self.button.set_hidden(false);
        self.reposition();
    }

    fn reposition(&self) {
        if self.button.hidden() || self.drag.borrow().is_some() {
            return;
        }
        let Some((x, y)) = self.current_target().as_ref().and_then(overlay_position) else {
            self.dismiss();
            return;
        };
        position(&self.button, x, y);
        if let Some(rect) = self
            .figure_image()
            .map(|image| image.get_bounding_client_rect())
            && rect.width() >= 1.0
            && rect.height() >= 1.0
        {
            self.position_grip(rect.left(), rect.top(), rect.right(), rect.bottom());
            self.grip.set_hidden(false);
        } else {
            self.grip.set_hidden(true);
        }
    }

    fn figure_image(&self) -> Option<Element> {
        let target = self.current_target()?;
        if !target.matches(IMAGE_SELECTOR).ok()? {
            return None;
        }
        target.query_selector(":scope > .content img").ok()?
    }

    fn position_grip(&self, left: f64, top: f64, right: f64, bottom: f64) {
        let Some(viewport) = self
            .grip
            .owner_document()
            .and_then(|document| document.document_element())
        else {
            return;
        };
        let max_x = (f64::from(viewport.client_width()) - RESIZE_SIZE).max(0.0);
        let max_y = (f64::from(viewport.client_height()) - RESIZE_SIZE).max(0.0);
        // Keep the grab target beside the image, so it remains possible to
        // hover or click an image smaller than the resize control itself.
        let (x, y) = if right + BUTTON_GAP <= max_x {
            (right + BUTTON_GAP, bottom - RESIZE_SIZE / 2.0)
        } else if bottom + BUTTON_GAP <= max_y {
            (right - RESIZE_SIZE, bottom + BUTTON_GAP)
        } else if left >= RESIZE_SIZE + BUTTON_GAP {
            (left - RESIZE_SIZE - BUTTON_GAP, bottom - RESIZE_SIZE / 2.0)
        } else {
            (right - RESIZE_SIZE, top - RESIZE_SIZE - BUTTON_GAP)
        };
        position(&self.grip, x.clamp(0.0, max_x), y.clamp(0.0, max_y));
    }

    fn cancel_hide(&self) {
        if let Some(timer) = self.hide_timer.take() {
            timer.clear();
        }
    }

    fn dismiss(&self) {
        self.cancel_hide();
        if let Some(drag) = self.drag.take() {
            let _ = self.grip.release_pointer_capture(drag.pointer);
        }
        self.button.set_hidden(true);
        self.grip.set_hidden(true);
        self.outline.set_hidden(true);
        self.target.take();
    }

    fn defer_hide(self: &Rc<Self>) {
        if self.button.hidden() || self.drag.borrow().is_some() {
            return;
        }
        self.cancel_hide();
        let overlay = Rc::clone(self);
        let timer = set_timeout_with_handle(
            move || {
                overlay.hide_timer.take();
                let active = |element: &Element| element.matches(":hover, :focus-within").unwrap_or(false);
                if !active(&overlay.button)
                    && !active(&overlay.grip)
                    && !overlay.current_target().as_ref().is_some_and(active)
                {
                    overlay.dismiss();
                }
            },
            Duration::from_millis(220),
        )
        .ok();
        self.hide_timer.set(timer);
    }
}

struct ImageDrag {
    pointer: i32,
    start_x: f64,
    start_y: f64,
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    max_width: f64,
}

impl ImageDrag {
    fn dimensions(&self, event: &PointerEvent) -> (u32, u32) {
        let dx = f64::from(event.client_x()) - self.start_x;
        let dy = f64::from(event.client_y()) - self.start_y;
        let ratio = self.height / self.width;
        let delta = (dx + ratio * dy) / (1.0 + ratio * ratio);
        let width = (self.width + delta).clamp(1.0, self.max_width).round();
        (width as u32, (width * ratio).round().max(1.0) as u32)
    }
}

fn attach_resize(
    document: &Document,
    overlay: &Rc<Overlay>,
    run: Rc<impl Fn(LocalAction) + 'static>,
) {
    let press = Rc::clone(overlay);
    wysiwyg::listen(document, "pointerdown", move |event: PointerEvent| {
        if event.pointer_type() != "mouse"
            || event.button() != 0
            || press.grip.hidden()
            || !event_element(event.as_ref()).is_some_and(|target| target.id() == RESIZE_ID)
        {
            return;
        }
        let Some(image) = press.figure_image() else {
            return;
        };
        let rect = image.get_bounding_client_rect();
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let pointer = event.pointer_id();
        if press.grip.set_pointer_capture(pointer).is_err() {
            return;
        }
        event.prevent_default();
        press.cancel_hide();
        let max_width = press
            .current_target()
            .and_then(|block| block.parent_element())
            .map_or(rect.width(), |parent| {
                f64::from(parent.client_width()).max(rect.width())
            });
        press.drag.replace(Some(ImageDrag {
            pointer,
            start_x: f64::from(event.client_x()),
            start_y: f64::from(event.client_y()),
            left: rect.left(),
            top: rect.top(),
            width: rect.width(),
            height: rect.height(),
            max_width,
        }));
        // The iframe must own keyboard focus even though pointerdown is consumed.
        let _ = press.grip.focus();
    });

    let motion = Rc::clone(overlay);
    wysiwyg::listen(document, "pointermove", move |event: PointerEvent| {
        let current = motion.drag.borrow();
        let Some(drag) = current
            .as_ref()
            .filter(|drag| drag.pointer == event.pointer_id())
        else {
            return;
        };
        if motion.figure_image().is_none() {
            return;
        }
        let (width, height) = drag.dimensions(&event);
        position(&motion.outline, drag.left, drag.top);
        let style = motion.outline.style();
        let _ = style.set_property("width", &format!("{width}px"));
        let _ = style.set_property("height", &format!("{height}px"));
        motion.outline.set_hidden(false);
        motion.position_grip(
            drag.left,
            drag.top,
            drag.left + f64::from(width),
            drag.top + f64::from(height),
        );
    });

    let release = Rc::clone(overlay);
    wysiwyg::listen(document, "pointerup", move |event: PointerEvent| {
        if !release
            .drag
            .borrow()
            .as_ref()
            .is_some_and(|drag| drag.pointer == event.pointer_id())
        {
            return;
        }
        let action = release.drag.take().and_then(|drag| {
            let (width, height) = drag.dimensions(&event);
            if width == drag.width.round() as u32 && height == drag.height.round() as u32 {
                return None;
            }
            let LocalAction::EditImage(line) = LocalAction::for_target(&release.current_target()?)?
            else {
                return None;
            };
            Some(LocalAction::ResizeImage {
                line,
                width,
                height,
            })
        });
        release.dismiss();
        if let Some(action) = action {
            run(action);
        }
    });

    for event_name in ["pointercancel", "lostpointercapture"] {
        let cancel = Rc::clone(overlay);
        wysiwyg::listen(document, event_name, move |event: PointerEvent| {
            if cancel
                .drag
                .borrow()
                .as_ref()
                .is_some_and(|drag| drag.pointer == event.pointer_id())
            {
                cancel.dismiss();
            }
        });
    }
}

fn position(element: &HtmlElement, x: f64, y: f64) {
    let style = element.style();
    let _ = style.set_property("left", &format!("{x}px"));
    let _ = style.set_property("top", &format!("{y}px"));
}

fn overlay_position(target: &Element) -> Option<(f64, f64)> {
    let document = target.owner_document()?;
    let viewport = document.document_element()?;
    let width = f64::from(viewport.client_width());
    let height = f64::from(viewport.client_height());
    let rect = target.get_bounding_client_rect();
    if rect.bottom() <= 0.0 || rect.top() >= height || rect.right() <= 0.0 || rect.left() >= width {
        return None;
    }

    let size = if target.has_attribute(EDIT_INCLUDE) { BUTTON_SIZE * 3.0 + 4.0 } else { BUTTON_SIZE };
    let x = if rect.right() + BUTTON_GAP + size <= width {
        rect.right() + BUTTON_GAP
    } else {
        rect.left() - BUTTON_GAP - size
    };
    let y = rect.top() + (rect.height() - BUTTON_SIZE) / 2.0;
    Some((
        x.clamp(0.0, (width - size).max(0.0)),
        y.clamp(0.0, (height - BUTTON_SIZE).max(0.0)),
    ))
}

pub fn mark(content: &Element, entries: &toc::Entries, links: &link_edit::Links) -> Vec<Control> {
    let mut actions = Vec::new();
    let _ = mark_toc(content, entries, &mut actions);
    if let Ok(Some(details)) = content.query_selector(":scope > .document-details") {
        let _ = details.set_attribute("tabindex", "0");
        let _ = details.set_attribute("role", "group");
        let _ = details.set_attribute("aria-label", crate::i18n::action("Document details"));
        let _ = details.set_attribute("aria-keyshortcuts", "Alt+Enter");
    }

    for (selector, shortcut) in [
        (IMAGE_SELECTOR, "Alt+Enter"),
        (SECTION_SELECTOR, "Alt+Shift+Enter"),
    ] {
        if let Ok(blocks) = content.query_selector_all(selector) {
            for node in (0..blocks.length()).filter_map(|index| blocks.item(index)) {
                mark_shortcut(node.unchecked_ref(), shortcut);
            }
        }
    }

    if let Ok(paragraphs) = content.query_selector_all("div.paragraph[data-source-line]") {
        for node in (0..paragraphs.length()).filter_map(|index| paragraphs.item(index)) {
            let _ = mark_paragraph(node.unchecked_ref(), links, &mut actions);
        }
    }
    actions
}

/// Routes native cross-document references through the project preview while
/// keeping the converter's authored href available to serialization and export.
pub(crate) fn mark_project_references(
    resources: &crate::project::Resources,
    content: &Element,
    owner: &str,
    actions: &[Control],
) {
    let Ok(items) = content.query_selector_all(LINK_SELECTOR) else {
        return;
    };
    for index in 0..items.length() {
        let Some(node) = items.item(index) else {
            continue;
        };
        let anchor: Element = node.unchecked_into();
        let Some(Control {
            action: Action::EditInline(edit),
            ..
        }) = link_index(&anchor).and_then(|index| actions.get(index))
        else {
            continue;
        };
        if edit.is_cross_reference()
            && !edit.href().starts_with('#')
            && let Some(url) =
                crate::project_link_panel::reference_url(resources, owner, edit.target())
        {
            let _ = anchor.set_attribute(PROJECT_REFERENCE, &url);
        }
    }
}

pub fn mark_inline_elements(content: &Element) {
    if let Ok(elements) = content.query_selector_all("[data-edit-inline-source]") {
        for index in 0..elements.length() {
            let Some(node) = elements.item(index) else {
                continue;
            };
            let element: &Element = node.unchecked_ref();
            let source = element.get_attribute("data-edit-inline-source");
            let Some(fields) = source.as_deref().and_then(crate::inline_authoring::parse) else {
                continue;
            };
            let icon = fields.kind == crate::inline_authoring::InlineKind::Icon;
            // A cross-reference can also carry a protected inline source
            // token. A verified link uses the shared link form and one focus stop.
            if !icon
                && (element.matches(LINK_SELECTOR).unwrap_or(false)
                    || element
                        .query_selector(LINK_SELECTOR)
                        .ok()
                        .flatten()
                        .is_some())
            {
                continue;
            }
            let label = if icon {
                let alt = element
                    .query_selector("span.icon")
                    .ok()
                    .flatten()
                    .and_then(|icon| rendered_icon_alt(&icon));
                let readable_alt = alt.as_deref().filter(|alt| !alt.trim().is_empty());
                let glyph = element.query_selector("i.fa").ok().flatten();
                let title = glyph
                    .as_ref()
                    .and_then(|glyph| glyph.get_attribute("title"))
                    .or_else(|| {
                        element
                            .query_selector("img[title], .ade-file-icon-fallback[title]")
                            .ok()
                            .flatten()?
                            .get_attribute("title")
                    });
                let rendered = glyph.as_ref().and_then(crate::font_icons::rendered_target);
                let rendered = rendered
                    .as_deref()
                    .map(|name| name.split('@').next().unwrap_or(name));
                let title = title.as_deref().filter(|title| !title.is_empty());
                let default_name = title.or(rendered).unwrap_or(&fields.primary);
                let name = if let Some(glyph) = glyph {
                    if glyph
                        .text_content()
                        .is_none_or(|text| text.trim().is_empty())
                    {
                        glyph.set_text_content(Some(&format!(
                            "[{}]",
                            alt.as_deref().unwrap_or(default_name)
                        )));
                    }
                    if crate::font_icons::decorate(&glyph).is_some() {
                        // The bracketed text remains the visual fallback if
                        // the font cannot load. Give the painted icon (and
                        // any surrounding link) a separate accessible name.
                        // A generated alt such as "heart@far" must not mask
                        // the writer's title or replace a declared alt.
                        let authored_alt = source
                            .as_deref()
                            .and_then(crate::inline_icon::read)
                            .is_some_and(|settings| !settings.alt.trim().is_empty());
                        let name = if authored_alt {
                            readable_alt.unwrap_or(default_name)
                        } else {
                            default_name
                        };
                        let _ = glyph.set_attribute("role", "img");
                        let _ = glyph.set_attribute("aria-label", name);
                        name
                    } else {
                        readable_alt.unwrap_or(default_name)
                    }
                } else {
                    title.or(readable_alt).unwrap_or(default_name)
                };
                format!("Icon {name}")
            } else {
                fields.kind.label().into()
            };
            let _ = element.set_attribute("data-edit-inline-macro", &index.to_string());
            let _ = element.set_attribute("tabindex", "0");
            let _ = element.set_attribute("aria-label", &label);
            let _ = element.set_attribute("aria-keyshortcuts", "Alt+Enter");
        }
    }
}

pub(crate) fn rendered_icon_alt(icon: &Element) -> Option<String> {
    if let Some(glyph) = icon
        .query_selector("i[data-preview-icon-alt]")
        .ok()
        .flatten()
    {
        return glyph.get_attribute("data-preview-icon-alt");
    }
    if let Some(file) = icon.query_selector("img[alt]").ok().flatten() {
        return file.get_attribute("alt");
    }
    let text = icon.text_content()?;
    text.trim()
        .strip_prefix('[')?
        .strip_suffix(']')
        .map(str::to_owned)
}

fn mark_toc(content: &Element, entries: &toc::Entries, actions: &mut Vec<Control>) -> Option<()> {
    let toc = content.query_selector(CONTENTS_SELECTOR).ok()??;
    let anchors = toc.query_selector_all("li > a[href^='#']").ok()?;
    for node in (0..anchors.length()).filter_map(|index| anchors.item(index)) {
        let anchor: &Element = node.unchecked_ref();
        if let Some(entry) = anchor
            .get_attribute("href")
            .and_then(|href| entries.get(href.strip_prefix('#')?).cloned())
        {
            let _ = mark_link(anchor, Action::EditSection(entry), actions);
        }
    }

    Some(())
}

fn mark_paragraph(
    paragraph: &Element,
    links: &link_edit::Links,
    actions: &mut Vec<Control>,
) -> Option<()> {
    let line = paragraph.get_attribute("data-source-line")?.parse().ok()?;
    let plans = links.get(&line)?;
    let anchors = paragraph.query_selector_all(":scope > p a[href]").ok()?;
    if anchors.length() as usize != plans.len() {
        return None;
    }
    let anchors: Vec<Element> = (0..anchors.length())
        .map(|index| anchors.item(index).map(JsCast::unchecked_into))
        .collect::<Option<_>>()?;
    if anchors
        .iter()
        .zip(plans)
        .any(|(anchor, plan)| anchor.get_attribute("href").as_deref() != Some(plan.href()))
    {
        return None;
    }
    for (anchor, plan) in anchors.iter().zip(plans) {
        let _ = mark_link(anchor, Action::EditInline(plan.clone()), actions);
    }
    Some(())
}

fn mark_link(anchor: &Element, action: Action, actions: &mut Vec<Control>) -> Option<()> {
    let label = anchor.text_content()?.trim().to_string();
    anchor
        .set_attribute(EDIT_LINK, &actions.len().to_string())
        .ok()?;
    mark_shortcut(anchor, "Alt+Enter");
    actions.push(Control { action, label });
    Some(())
}

fn mark_shortcut(element: &Element, shortcut: &str) {
    if !element.has_attribute("aria-keyshortcuts") {
        let _ = element.set_attribute("aria-keyshortcuts", shortcut);
    }
}
