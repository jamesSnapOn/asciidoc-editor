//! The parts of the document as the **Outline** panel lists them: headings,
//! and under each one its paragraphs, tables, images and other blocks.
//!
//! The list is read from the canvas, not from the source, so it also covers
//! what included files contribute.

use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

use crate::wysiwyg;

const HEADINGS: &str = "h1,h2,h3,h4,h5,h6";

/// Class or element → what the writer calls it, and its icon. The first match
/// wins, so a diagram isn't listed as the image block that holds it.
const BLOCKS: &[(&str, &str, &str)] = &[
    ("[data-edit-diagram-settings]", "Diagram", "layout"),
    (".paragraph", "Paragraph", "paragraph"),
    ("table.tableblock", "Table", "table"),
    (".imageblock", "Image", "image"),
    (".ulist.checklist", "Checklist", "list"),
    (".ulist", "Bulleted list", "list"),
    (".olist", "Numbered list", "steps"),
    (".dlist,.hdlist,.qlist", "Description list", "list"),
    (".colist", "Code callouts", "steps"),
    (".listingblock", "Code block", "code"),
    (".literalblock", "Literal block", "code"),
    (".admonitionblock.note", "Note", "note"),
    (".admonitionblock.tip", "Tip", "note"),
    (".admonitionblock.important", "Important", "note"),
    (".admonitionblock.caution", "Caution", "warning"),
    (".admonitionblock.warning", "Warning", "warning"),
    (".quoteblock", "Quote", "quote"),
    (".verseblock", "Verse", "quote"),
    (".sidebarblock", "Sidebar", "panels"),
    (".exampleblock", "Example", "layout"),
    (".openblock", "Open block", "layout"),
    ("details", "Collapsible block", "chevron"),
    (".videoblock", "Video", "video"),
    (".audioblock", "Audio", "audio"),
    (".stemblock", "Equation", "equation"),
    ("[data-edit-break=page]", "Page break", "page-break"),
    ("[data-edit-break]", "Thematic break", "rule"),
];

/// Longer text is cut here. The panel shows one line of it.
const TEXT_LENGTH: usize = 80;

/// One line of the outline.
#[derive(Clone, PartialEq)]
pub(crate) struct Entry {
    /// Position among everything [`selector`] finds. It belongs to this render
    /// only: a line number can refer to several different files.
    pub index: u32,
    pub depth: usize,
    /// The kind of block and its icon, or `None` for a heading.
    pub block: Option<(&'static str, &'static str)>,
    /// The heading, the block's title, or how its text begins.
    pub text: String,
}

fn selector() -> String {
    BLOCKS.iter().fold(HEADINGS.to_owned(), |all, (selector, ..)| format!("{all},{selector}"))
}

fn matches(element: &Element, selector: &str) -> bool {
    element.matches(selector).unwrap_or(false)
}

fn first(element: &Element, selector: &str) -> Option<Element> {
    element.query_selector(selector).ok().flatten()
}

fn block(element: &Element) -> Option<(&'static str, &'static str)> {
    BLOCKS.iter()
        .find(|(selector, ..)| matches(element, selector))
        .map(|(_, name, icon)| (*name, *icon))
}

pub(crate) fn read(content: &Element) -> Vec<Entry> {
    let Ok(items) = content.query_selector_all(&selector()) else {
        return Vec::new();
    };
    let mut entries = Vec::<Entry>::new();
    let mut section = 1;
    for index in 0..items.length() {
        let Some(element) = items.item(index).map(|item| item.unchecked_into::<Element>()) else {
            continue;
        };
        let (depth, block, text) = if matches(&element, HEADINGS) {
            let Some(level) = element.tag_name().get(1..).and_then(|level| level.parse().ok()) else {
                continue;
            };
            let text = element.text_content().unwrap_or_default().trim().to_owned();
            if text.is_empty() {
                continue;
            }
            section = level;
            (level, None, text)
        } else {
            let Some(containers) = containers(content, &element) else { continue };
            let Some(block) = block(&element) else { continue };
            (section + 1 + containers, Some(block), summary(&element))
        };
        entries.push(Entry { index, depth, block, text });
    }
    entries
}

/// The [`Entry::index`] of the innermost part that holds the caret or is
/// selected.
pub(crate) fn current(content: &Element) -> Option<u32> {
    let selector = selector();
    let mut part = content.owner_document()?.active_element()
        .filter(|active| active != content && content.contains(Some(active)));
    while let Some(element) = part.filter(|element| element != content) {
        if matches(&element, HEADINGS)
            || matches(&element, &selector) && containers(content, &element).is_some()
        {
            let items = content.query_selector_all(&selector).ok()?;
            return (0..items.length())
                .find(|index| items.item(*index).is_some_and(|item| item.is_same_node(Some(&element))));
        }
        part = element.parent_element();
    }
    None
}

/// How many other blocks this one is inside. `None` for the contents of a
/// table cell or the generated table of contents, which aren't listed.
fn containers(content: &Element, element: &Element) -> Option<usize> {
    let mut count = 0;
    let mut parent = element.parent_element();
    while let Some(element) = parent.filter(|parent| parent != content) {
        if matches(&element, "table.tableblock, .toc, [data-edit-generated-contents]") {
            return None;
        }
        count += usize::from(block(&element).is_some());
        parent = element.parent_element();
    }
    Some(count)
}

/// The block's title, or else the start of what it says.
fn summary(element: &Element) -> String {
    let titled = first(element, ":scope > .title, :scope > caption, :scope > summary");
    let from = titled.or_else(|| {
        let inside = if matches(element, ".admonitionblock") {
            "td.content"
        } else if matches(element, ".ulist,.olist,.dlist,.hdlist,.qlist,.colist") {
            "li > p, dt, td"
        } else if matches(element, "table.tableblock") {
            "td, th"
        } else if matches(element, ".imageblock,.videoblock,.audioblock,.stemblock,[data-edit-break]") {
            return None;
        } else {
            return Some(element.clone());
        };
        first(element, inside)
    });
    let text = from.and_then(|element| {
        let text = element.text_content()?;
        // "Table 1. " is generated, and the entry already says it's a table.
        let number = element.get_attribute("data-edit-prefix").unwrap_or_default();
        Some(text.strip_prefix(&number).unwrap_or(&text).to_owned())
    }).or_else(|| first(element, "img")?.get_attribute("alt"));
    shorten(&text.unwrap_or_default())
}

fn shorten(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(TEXT_LENGTH) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
}

/// Shows an entry on the page and makes it the active part, so that
/// **Properties** describes it. Text that can't be edited is only shown.
pub(crate) fn activate(content: &Element, entry: &Entry) {
    let Some(element) = content.query_selector_all(&selector()).ok()
        .and_then(|items| items.item(entry.index))
        .map(|item| item.unchecked_into::<Element>())
    else { return };
    let mut folded = Some(element.clone());
    while let Some(element) = folded {
        if element.tag_name() == "DETAILS" {
            let _ = element.set_attribute("open", "");
        }
        folded = element.parent_element();
    }
    element.scroll_into_view();
    if let Some(document) = element.owner_document() {
        focus(&document, &element);
    }
}

fn focus(document: &Document, element: &Element) {
    if matches(element, "table.tableblock") {
        wysiwyg::focus_first_cell(document, element);
        return;
    }
    // A container's own title and credit come second to what it contains.
    let target = matches(element, "[contenteditable],[tabindex]").then(|| element.clone())
        .filter(|element| !matches(element, HEADINGS) || element.has_attribute("contenteditable"))
        .or_else(|| first(element, "[contenteditable]:not([data-edit-title],[data-edit-attribution])"))
        .or_else(|| first(element, "[contenteditable],[tabindex]"));
    let Some(target) = target else { return };
    match target.closest("table.tableblock").ok().flatten() {
        Some(table) if element.contains(Some(&table)) => {
            wysiwyg::focus_first_cell(document, &table);
        }
        _ => wysiwyg::focus(document, &target),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_paragraph_is_cut_between_characters() {
        assert_eq!(shorten("  Read\n  this. "), "Read this.");
        let cut = shorten(&"å".repeat(TEXT_LENGTH + 1));
        assert_eq!(cut, format!("{}…", "å".repeat(TEXT_LENGTH)));
    }

    #[test]
    fn every_kind_of_block_has_a_swedish_name() {
        let labels = include_str!("../assets/sv.tsv");
        for (_, name, _) in BLOCKS {
            assert!(labels.lines().any(|line| line.starts_with(&format!("{name}\t"))), "{name}");
        }
    }
}
