//! Editing the rendered document in place.
//!
//! # How this works
//!
//! The AsciiDoc source stays the single source of truth. A rendered block is
//! made `contenteditable`, the browser handles typing, selection and IME
//! natively, and on every input the block's DOM is written back to AsciiDoc
//! and spliced into the source over the lines it came from.
//!
//! While a block has focus it is *not* re-rendered — that is what keeps the
//! caret alive without any position-restoration machinery. Instead, when a
//! block's line count changes, the recorded line numbers of the blocks below
//! it are shifted to match. A full re-render happens once focus leaves the
//! document, which is also what normalises newly typed markup.
//!
//! # Preserving authored markup
//!
//! Plain blocks can be serialized directly when the result matches their
//! source. For substitutions, macros and compound content, the editor maps
//! visible ranges to their source and applies targeted edits. Structured
//! actions validate the resulting document before committing the change.

use std::rc::Rc;

use asciidoc_parser::{HasSpan, blocks::FindBlocks};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, convert::FromWasmAbi, prelude::Closure};
use web_sys::{
    Document, Element, Event, HtmlDocument, InputEvent, KeyboardEvent, Node, Range, Selection,
};

use crate::{
    clipboard, inline, link_controls, list, prose,
    source::{self, LineRange},
    table,
};

const CONDITIONAL_SEGMENT: &str = "data-edit-conditional-segment";
const CONDITIONAL_SNAPSHOT: &str = "data-edit-conditional-snapshot";

/// The block the caret is currently in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub line: usize,
    /// The delimited block this one sits inside, if any.
    pub inside: Option<&'static str>,
    /// Last line of the block's source.
    pub end: usize,
    pub kind: Kind,
    /// The line of the title attached to this block, when it has one. Also set
    /// on a title itself, which is its own.
    pub title_line: Option<usize>,
}

/// What a block is, as far as the toolbar is concerned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Body,
    Heading(usize),
    List {
        ordered: bool,
    },
    ListItemText,
    /// The title attached to a block, such as `.Things that work`.
    Title,
    /// An inline admonition, such as `NOTE: mind the gap`, labelled with one
    /// of [`source::ADMONITIONS`].
    Admonition(&'static str),
    /// The attribution under a quote or a verse, which lives in the block's
    /// attribute line rather than in its body.
    Attribution(&'static str),
    /// A verbatim block — a listing or a literal — whose content is written
    /// back exactly as it reads, markup and all.
    Verbatim,
    Break {
        page: bool,
    },
    /// An image block. It has no text to edit, so it is focused rather than
    /// typed into, and changed through the panel that made it.
    Image,
    Media {
        video: bool,
    },
    Equation,
    Diagram,
    /// A cell of a table. Every cell writes the whole table back.
    Table {
        /// Whether the column count is pinned by a `cols` attribute that this
        /// module will not rewrite.
        fixed_columns: bool,
    },
}

/// Start line of the source the block was rendered from.
const LINE: &str = "data-edit-line";
const EXAMPLE_TEXT: &str = "data-edit-example-text";
pub(crate) const TOC_TITLE: &str = "data-edit-toc-title";
/// Last line of that source; absent for a block with no source yet.
const END: &str = "data-edit-end";
/// Heading level, or `0` for body text.
const LEVEL: &str = "data-edit-level";
const BREAK: &str = "data-edit-break";
/// The list marker the source uses, so that editing preserves its style.
const MARKER: &str = "data-edit-marker";
const LIST_PREFIX: &str = "data-edit-list-prefix";
const LIST_SUFFIX: &str = "data-edit-list-suffix";
/// The sign that is shown after a term of a description list.
pub(crate) const DESCRIPTION_SEPARATOR: &str = "data-description-separator";
const DESCRIPTION_DEFINITION: &str = "data-edit-description-definition";
const DESCRIPTION_TERM: &str = "data-edit-description-term";
const DESCRIPTION_TERM_SNAPSHOT: &str = "data-edit-description-term-snapshot";
const DESCRIPTION_TERM_CANVAS: &str = "data-edit-description-term-canvas";
const STRUCTURAL_CELL: &str = "data-edit-structural-cell";
const CELL_TEXT_LINE: &str = "data-edit-cell-text-line";
const CELL_PARAGRAPH: &str = "data-edit-cell-paragraph";
const CELL_LIST_ITEM: &str = "data-edit-cell-list-item";
const CELL_QUOTED_PARAGRAPH: &str = "data-edit-cell-quoted-paragraph";
const CELL_SNAPSHOT: &str = "data-edit-cell-snapshot";
const TABLE_RANGE: &str = "data-edit-table-range";
pub(crate) const TABLE_RANGE_CONTROL: &str = "data-table-range-control";
const QUOTED_DATA_CELL: &str = "data-edit-quoted-data-cell";
const DSV_INLINE_BREAK_CELL: &str = "data-edit-dsv-inline-break-cell";
/// Marks a block title, whose source line carries a leading dot.
const TITLE: &str = "data-edit-title";
/// Marks an attribution, holding the style whose line it belongs to.
const ATTRIBUTION: &str = "data-edit-attribution";
const QUOTED_SUFFIX: &str = "data-edit-quoted-suffix";
const QUOTED_SNAPSHOT: &str = "data-edit-quoted-snapshot";
const MARKDOWN_QUOTE: &str = "data-edit-markdown-quote";
/// Marks a block whose content is its own source, taken as it stands.
const VERBATIM: &str = "data-edit-verbatim";
/// Text the renderer generates in front of a title, such as a table's number.
const PREFIX: &str = "data-edit-prefix";
const HEADING_PREFIX: &str = "data-edit-heading-prefix";
const HEADING_SUFFIX: &str = "data-edit-heading-suffix";
const HEADING_IMPLICIT_ANCHOR: &str = "data-edit-heading-implicit-anchor";
/// Text the source carries in front of the content but the rendering drops,
/// such as an admonition's `NOTE: ` label.
const LEAD: &str = "data-edit-lead";
/// How a table's rows were laid out in the source.
const SHAPE: &str = "data-edit-shape";
/// Marks the block that a new one would be added below.
const INSERT: &str = "data-edit-insert-after";
const PENDING: &str = "data-edit-pending-paragraph";
const DRAFT_EXIT: &str = "data-edit-exit-list";
const DRAFT_ITEM: &str = "data-edit-draft-item";
const PENDING_EXAMPLE_START: &str = "data-edit-pending-example-start";
const PENDING_EXAMPLE_END: &str = "data-edit-pending-example-end";
/// Set while a panel is open, to keep the rendering still under it.
const HELD: &str = "data-edit-held";

/// Holds the document still, or lets it settle again.
pub fn hold(document: &Document, held: bool) {
    let Some(body) = document.body() else { return };

    if held {
        let _ = body.set_attribute(HELD, "true");
    } else {
        let _ = body.remove_attribute(HELD);
    }
}

/// An image block, along with what it points at and how it is described.
const IMAGE: &str = "data-edit-image";
const IMAGE_ALT: &str = "data-edit-image-alt";
const MEDIA: &str = "data-edit-media";
const EQUATION: &str = "data-edit-equation";
pub(crate) const TASK_CHECKBOX: &str = "data-edit-task-checkbox";
/// Marks a table whose `cols` attribute cannot be kept in step, and whose
/// columns therefore cannot be changed here.
const FIXED: &str = "data-edit-fixed-columns";

/// Explains why a block that looks editable is not.
const REFUSED: &str = "This block can only be edited in source mode";

fn first_list_paragraph(item: &Element) -> Option<Element> {
    item.query_selector(":scope > p").ok().flatten()
}

fn mark_list_paragraph(
    group: &Element,
    paragraph: Option<Element>,
    plan: Option<&crate::list_projection::Text>,
    paragraphs: &prose::Paragraphs,
    description: bool,
) -> bool {
    let (Some(original), Some(plan)) = (paragraph, plan) else {
        return false;
    };
    if group
        .closest("[contenteditable=\"true\"]")
        .ok()
        .flatten()
        .is_some()
    {
        return false;
    }
    let (text, task_marker) = if let Some(done) = plan.task {
        let Some((text, marker)) = without_task_marker(&original, done) else {
            let _ = original.set_attribute("title", REFUSED);
            return false;
        };
        (text, Some(marker))
    } else {
        (original.clone(), None)
    };
    let text = if round_trips(&text, &plan.expected) {
        text
    } else if let Some(candidate) = paragraphs
        .get(&plan.range.start)
        .and_then(|paragraph| paragraph.annotate(&text, &plan.expected))
        .or_else(|| prose::with_line_padding(&text, &plan.expected))
        .or_else(|| crate::list_projection::annotate_soft_wraps(&text, &plan.expected))
        && (round_trips(&candidate, &plan.expected)
            || restore_hard_breaks(&candidate, &plan.expected))
    {
        candidate
    } else if restore_hard_breaks(&text, &plan.expected) {
        text
    } else {
        let _ = original.set_attribute("title", REFUSED);
        return false;
    };
    if let Some(marker) = task_marker
        && text
            .insert_before(&marker, text.first_child().as_ref())
            .is_err()
    {
        return false;
    }
    if text != original && original.replace_with_with_node_1(&text).is_err() {
        return false;
    }
    if description {
        let _ = text.set_attribute(DESCRIPTION_DEFINITION, "");
    }
    let _ = text.set_attribute(LIST_PREFIX, &plan.prefix);
    let _ = text.set_attribute(LIST_SUFFIX, &plan.suffix);
    make_editable(&text, plan.range, Kind::ListItemText);
    true
}

pub(crate) fn without_task_marker(paragraph: &Element, done: bool) -> Option<(Element, Element)> {
    let document = paragraph.owner_document()?;
    let content: Element = paragraph.clone_node_with_deep(true).ok()?.unchecked_into();
    let marker = document.create_element("span").ok()?;
    marker.set_attribute("contenteditable", "false").ok()?;
    // The checkbox token is already present in the projected item's prefix.
    marker.set_attribute(inline::PROTECTED_SOURCE, "").ok()?;
    let first = content.first_child()?;
    if first.node_type() == Node::TEXT_NODE {
        let generated = if done { "✓ " } else { "❏ " };
        let before = first.node_value()?;
        first.set_node_value(Some(before.strip_prefix(generated)?));
        marker.set_text_content(Some(generated));
    } else {
        let checkbox = content
            .query_selector(":scope > input[type=checkbox][data-item-complete]")
            .ok()??;
        if first != *checkbox
            || checkbox.get_attribute("data-item-complete").as_deref()
                != Some(if done { "1" } else { "0" })
        {
            return None;
        }
        let following = first.next_sibling()?;
        let label = following.node_value()?;
        following.set_node_value(Some(label.strip_prefix(' ')?));
        marker.append_child(&checkbox).ok()?;
        marker.append_child(&document.create_text_node(" ")).ok()?;
        checkbox.set_attribute(TASK_CHECKBOX, "").ok()?;
        checkbox
            .set_attribute("aria-label", content.text_content()?.trim())
            .ok()?;
    }
    Some((content, marker))
}

fn mark_description_term(
    term: &Element,
    line: Option<usize>,
    lists: &crate::list_projection::Plans,
    layout: crate::list_edit::DescriptionLayout,
) {
    use crate::list_edit::DescriptionLayout;
    let Some(line) = line else { return };
    let contents = if layout == DescriptionLayout::QuestionAndAnswer {
        term.query_selector(":scope > em").ok().flatten()
    } else {
        Some(term.clone())
    };
    let editor = lists
        .description_term(line)
        .zip(contents)
        .and_then(|(plan, contents)| {
            if contents.closest("[contenteditable=true]").ok()?.is_some() {
                return None;
            }
            let candidate = description_term_candidate(&contents, plan, layout)?;
            if candidate != contents {
                contents.replace_with_with_node_1(&candidate).ok()?;
            }
            let _ = candidate.set_attribute(DESCRIPTION_TERM_SNAPSHOT, &candidate.inner_html());
            if plan.prefer_canvas {
                let _ = candidate.set_attribute(DESCRIPTION_TERM_CANVAS, "");
            }
            // A term shares the list's line, so block-level conversions and
            // paragraph paste must stay on the list-item editing path.
            let _ = candidate.set_attribute(LIST_PREFIX, "");
            make_editable(&candidate, LineRange::single(line), Kind::ListItemText);
            Some(candidate)
        })
        .unwrap_or_else(|| term.clone());
    let _ = editor.set_attribute(DESCRIPTION_TERM, &line.to_string());
    let _ = editor.set_attribute("tabindex", "0");
}

fn description_term_candidate(
    rendered: &Element,
    plan: &crate::list_projection::DescriptionTerm,
    layout: crate::list_edit::DescriptionLayout,
) -> Option<Element> {
    let accept = |element: &Element| {
        let matches = |element: &Element| round_trips(element, &plan.expected);
        if matches(element) {
            Some(element.clone())
        } else {
            plan.markup
                .as_ref()?
                .annotate(element, &plan.expected)
                .filter(matches)
        }
    };
    if layout != crate::list_edit::DescriptionLayout::Horizontal {
        return accept(rendered);
    }

    // The converter puts a formatting LF at the edges of a horizontal label.
    // An alias in a shared cell can have only one of these boundary bytes.
    let candidate: Element = rendered.clone_node_with_deep(true).ok()?.unchecked_into();
    for leading in [true, false] {
        let edge = if leading {
            candidate.first_child()
        } else {
            candidate.last_child()
        };
        if let Some(node) = edge
            && let Some(text) = node.node_value()
            && let Some(trimmed) = if leading {
                text.strip_prefix('\n')
            } else {
                text.strip_suffix('\n')
            }
        {
            if trimmed.is_empty() {
                candidate.remove_child(&node).ok()?;
            } else {
                node.set_node_value(Some(trimmed));
            }
        }
    }
    accept(&candidate).or_else(|| accept(rendered))
}

pub(crate) fn focus_description_term(document: &Document, line: usize) -> bool {
    let Ok(Some(term)) = document.query_selector(&format!(
        "[{DESCRIPTION_TERM}=\"{line}\"][{DESCRIPTION_TERM_CANVAS}]"
    )) else {
        return false;
    };
    focus(document, &term);
    true
}

pub(crate) const DESCRIPTION_ENTRY: &str = "data-edit-description-entry";
pub(crate) const DESCRIPTION_ALTERNATE_TERM: &str = "data-edit-description-alternate-term";

pub(crate) fn description_entry_selection(
    element: &Element,
) -> Option<crate::list_edit::DescriptionSelection> {
    let entry = element.closest(&format!("[{DESCRIPTION_ENTRY}]")).ok()??;
    let list = entry.closest("[data-edit-description-layout]").ok()??;
    let selected_term = element.closest(&format!("[{DESCRIPTION_TERM}]")).ok()?;
    Some(crate::list_edit::DescriptionSelection {
        term_line: selected_term
            .as_ref()
            .and_then(|term| attr(term, DESCRIPTION_TERM))
            .or_else(|| attr(&entry, DESCRIPTION_ENTRY))?,
        list_line: attr(&list, "data-edit-description-layout")?,
    })
}

pub(crate) fn focus_description_entry(document: &Document, line: usize) {
    let Ok(Some(term)) = document.query_selector(&format!("[{DESCRIPTION_TERM}=\"{line}\"]"))
    else {
        return;
    };
    focus(document, &term);
}

fn mark_description_entry(element: &Element, entry: &crate::list_projection::DescriptionGroup) {
    if let Some(Some(line)) = entry.terms.first() {
        let _ = element.set_attribute(DESCRIPTION_ENTRY, &line.to_string());
    }
}

fn mark_description_alternate_terms(
    element: &Element,
    entry: &crate::list_projection::DescriptionGroup,
) {
    if !entry.has_description || entry.terms.len() < 2 {
        return;
    }
    let end = entry.terms.len() - 1;
    let mark = |term: &Element| {
        if attr(term, DESCRIPTION_TERM).is_some_and(|line| entry.terms[..end].contains(&Some(line)))
        {
            let _ = term.set_attribute(DESCRIPTION_ALTERNATE_TERM, "");
        }
    };
    mark(element);
    for term in select(element, &format!(":scope > [{DESCRIPTION_TERM}]")) {
        mark(&term);
    }
}

fn mark_description_list(
    container: &Element,
    settings: &crate::list_edit::DescriptionSettings,
    layout_line: Option<usize>,
    entries: &[crate::list_projection::DescriptionGroup],
    paragraphs: &prose::Paragraphs,
    lists: &crate::list_projection::Plans,
) {
    use crate::list_edit::DescriptionLayout;
    let layout = settings.layout;
    let selector = match layout {
        DescriptionLayout::Vertical | DescriptionLayout::Bulleted | DescriptionLayout::Numbered => {
            ":scope > dl"
        }
        DescriptionLayout::Horizontal => ":scope > table",
        DescriptionLayout::QuestionAndAnswer => ":scope > ol",
    };
    let Ok(Some(group)) = container.query_selector(selector) else {
        return;
    };
    if let Some(line) = layout_line {
        let _ = container.set_attribute("data-edit-description-layout", &line.to_string());
        let _ = container.set_attribute("tabindex", "0");
    }
    match layout {
        DescriptionLayout::Vertical | DescriptionLayout::Bulleted | DescriptionLayout::Numbered => {
            let terms = select(&group, ":scope > dt");
            let lines = entries.iter().flat_map(|entry| entry.terms.iter().copied());
            let definitions = select(&group, ":scope > dd");
            let described = entries.iter().filter(|entry| entry.has_description);
            if terms.len() != lines.clone().count()
                || definitions.len() != described.clone().count()
            {
                return;
            }
            for (term, line) in terms.iter().zip(lines) {
                mark_description_term(term, line, lists, layout);
            }
            let groups = entries
                .iter()
                .flat_map(|entry| std::iter::repeat_n(entry, entry.terms.len()));
            for (term, entry) in select(&group, ":scope > dt").iter().zip(groups) {
                mark_description_entry(term, entry);
                mark_description_alternate_terms(term, entry);
            }
            if layout.has_markers() {
                mark_description_presentation(container, &group, settings, entries);
            }
            for (definition, entry) in definitions.iter().zip(described) {
                mark_list_paragraph(
                    &group,
                    first_list_paragraph(definition),
                    entry.body.as_ref(),
                    paragraphs,
                    true,
                );
                if let Some(paragraph) = first_list_paragraph(definition) {
                    mark_description_entry(&paragraph, entry);
                }
            }
        }
        DescriptionLayout::Horizontal => {
            let rows = select(&group, ":scope > tbody > tr, :scope > tr");
            if rows.len() != entries.len() {
                return;
            }
            for (row, entry) in rows.iter().zip(entries) {
                if let Ok(Some(label)) = row.query_selector(":scope > td.hdlist1") {
                    mark_description_entry(&label, entry);
                    mark_horizontal_terms(&label, &entry.terms, lists);
                    mark_description_alternate_terms(&label, entry);
                }
                if let Ok(Some(definition)) = row.query_selector(":scope > td.hdlist2") {
                    mark_list_paragraph(
                        &group,
                        first_list_paragraph(&definition),
                        entry.body.as_ref(),
                        paragraphs,
                        true,
                    );
                    if let Some(paragraph) = first_list_paragraph(&definition) {
                        mark_description_entry(&paragraph, entry);
                    }
                }
            }
        }
        DescriptionLayout::QuestionAndAnswer => {
            let rows = select(&group, ":scope > li");
            if rows.len() != entries.len() {
                return;
            }
            for (row, entry) in rows.iter().zip(entries) {
                let parts = select(row, ":scope > p");
                let Some(questions) = parts.get(..entry.terms.len()) else {
                    continue;
                };
                // A definition can itself be italic. Only the exact number of
                // leading question paragraphs come from the term group.
                if questions.iter().any(|question| {
                    question
                        .query_selector(":scope > em")
                        .ok()
                        .flatten()
                        .is_none()
                }) {
                    continue;
                }
                for (question, line) in questions.iter().zip(&entry.terms) {
                    mark_description_term(question, *line, lists, layout);
                    mark_description_entry(question, entry);
                    mark_description_alternate_terms(question, entry);
                }
                mark_list_paragraph(
                    &group,
                    parts.get(entry.terms.len()).cloned(),
                    entry.body.as_ref(),
                    paragraphs,
                    true,
                );
                if let Some(definition) = select(row, ":scope > p").get(entry.terms.len()) {
                    mark_description_entry(definition, entry);
                }
            }
        }
    }
}

/// Shows the signs of the description lists on a page that is only read.
/// `noted` is the attribute of those with signs, and `settings` reads it.
pub(crate) fn show_description_signs(
    content: &Element,
    noted: &str,
    settings: impl Fn(&str) -> crate::list_edit::DescriptionSettings,
) {
    for container in select(content, &format!("[{noted}]")) {
        let Ok(Some(group)) = container.query_selector(":scope > dl") else {
            continue;
        };
        let mut entries: Vec<crate::list_projection::DescriptionGroup> = Vec::new();
        let mut terms = Vec::new();
        for part in select(&group, ":scope > dt, :scope > dd") {
            if part.local_name() == "dt" {
                terms.push(None);
            } else {
                entries.push(crate::list_projection::DescriptionGroup {
                    terms: std::mem::take(&mut terms),
                    has_description: true,
                    body: None,
                });
            }
        }
        if !terms.is_empty() {
            entries.push(crate::list_projection::DescriptionGroup {
                terms,
                has_description: false,
                body: None,
            });
        }
        let settings = settings(&container.get_attribute(noted).unwrap_or_default());
        mark_description_presentation(&container, &group, &settings, &entries);
    }
}

fn mark_description_presentation(
    container: &Element,
    group: &Element,
    settings: &crate::list_edit::DescriptionSettings,
    entries: &[crate::list_projection::DescriptionGroup],
) {
    let _ = container.set_attribute(
        "data-description-presentation",
        if settings.stacked {
            "stacked"
        } else {
            "run-in"
        },
    );
    let separator = settings
        .subject_stop
        .as_deref()
        .unwrap_or(if settings.stacked { "" } else { ":" });
    // Term annotation can replace a DT with an editable clone. Mark the live
    // nodes without inserting text into their source-backed editing hosts.
    let terms = select(group, ":scope > dt");
    let mut terms = terms.iter();
    for (index, entry) in entries.iter().enumerate() {
        let Some(term) = terms.next() else { break };
        let marker = if settings.layout == crate::list_edit::DescriptionLayout::Numbered {
            format!("{}.", index + 1)
        } else {
            "•".to_owned()
        };
        let _ = term.set_attribute("data-description-marker", &marker);
        if entry.has_description
            && !separator.is_empty()
            && !term
                .text_content()
                .is_some_and(|text| text.trim_end().ends_with(['.', '!', '?', ';', ':']))
        {
            let _ = term.set_attribute(DESCRIPTION_SEPARATOR, separator);
        }
        let last = (1..entry.terms.len())
            .filter_map(|_| terms.next())
            .last()
            .unwrap_or(term);
        if !entry.has_description {
            let _ = last.set_attribute("data-description-empty", "");
        }
    }
}

fn mark_horizontal_terms(
    label: &Element,
    lines: &[Option<usize>],
    lists: &crate::list_projection::Plans,
) {
    let layout = crate::list_edit::DescriptionLayout::Horizontal;
    if let [line] = lines {
        mark_description_term(label, *line, lists, layout);
        return;
    }
    let separators = select(label, ":scope > br");
    let Some(document) = label.owner_document() else {
        return;
    };
    if separators.len() + 1 != lines.len() {
        return;
    }
    for (index, line) in lines.iter().enumerate() {
        let (Some(line), Ok(range), Ok(term)) = (
            line,
            document.create_range(),
            document.create_element("span"),
        ) else {
            continue;
        };
        if range.select_node_contents(label).is_err()
            || index
                .checked_sub(1)
                .and_then(|previous| separators.get(previous))
                .is_some_and(|previous| range.set_start_after(previous).is_err())
            || separators
                .get(index)
                .is_some_and(|next| range.set_end_before(next).is_err())
            || range.surround_contents(&term).is_err()
        {
            continue;
        }
        mark_description_term(&term, Some(*line), lists, layout);
    }
}

/// Makes every safely editable block in the rendered document editable.
pub fn mark_editable(
    content: &Element,
    src: &str,
    paragraphs: &prose::Paragraphs,
    headings: &crate::render::HeadingProjections,
    lists: &crate::list_projection::Plans,
    verbatim: &crate::verbatim_edit::Projections,
) {
    // The converter exposes relative coordinates in the separately parsed
    // Markdown quote body. Only its outer wrapper has a document position.
    for block in select(content, "[data-preview-markdown-quote]") {
        if !block.has_attribute("data-preview-markdown-quote") {
            continue;
        }
        for child in select(
            &block,
            "[data-source-line], [data-owned-line], [data-edit-includes], [data-preview-markdown-quote]",
        ) {
            for attribute in [
                "data-source-line",
                "data-owned-line",
                "data-edit-includes",
                "data-preview-markdown-quote",
            ] {
                let _ = child.remove_attribute(attribute);
            }
        }
        if let Some(plan) = line_of(&block).and_then(|line| paragraphs.markdown_quote(line)) {
            mark_markdown_quote(&block, plan);
        }
    }
    for element in select(
        content,
        r#"hr[data-source-line], div[style="page-break-after: always;"][data-source-line]"#,
    ) {
        if let Some(line) = line_of(&element) {
            let page = element.tag_name() != "HR";
            let _ = element.set_attribute(LINE, &line.to_string());
            let _ = element.set_attribute(END, &line.to_string());
            let _ = element.set_attribute(BREAK, if page { "page" } else { "thematic" });
            let _ = element.set_attribute("tabindex", "0");
            let _ = element.set_attribute(
                "aria-label",
                if page { "Page break" } else { "Thematic break" },
            );
        }
    }
    for summary in select(content, "details[data-source-line] > summary") {
        let Some(line) = summary.parent_element().as_ref().and_then(line_of) else {
            continue;
        };
        let _ = summary.set_attribute(crate::link_controls::EDIT_DISCLOSURE, &line.to_string());
        let _ = summary.set_attribute("aria-keyshortcuts", "Alt+Enter");
    }
    for block in select(content, ":is(div.paragraph, div.exampleblock, details)[data-source-line]") {
        let Some(line) = line_of(&block) else { continue };
        let is_paragraph = block.matches("div.paragraph").unwrap_or(false);
        let selector = if is_paragraph {
            ":scope > p"
        } else if paragraphs.is_simple_example(line) {
            ":scope > .content"
        } else {
            continue;
        };
        let Ok(Some(paragraph)) = block.query_selector(selector) else {
            continue;
        };
        if !is_paragraph {
            // The converter puts the unwrapped example text on its own HTML
            // line. Those outer line breaks belong to the wrapper.
            if let Some(first) = paragraph.first_child()
                && first.node_type() == Node::TEXT_NODE
                && let Some(text) = first.node_value()
                && let Some(body) = text.strip_prefix('\n')
            {
                first.set_node_value(Some(body));
            }
            if let Some(last) = paragraph.last_child()
                && last.node_type() == Node::TEXT_NODE
                && let Some(text) = last.node_value()
                && let Some(body) = text.strip_suffix('\n')
            {
                last.set_node_value(Some(body));
            }
            let _ = paragraph.set_attribute(EXAMPLE_TEXT, "");
        }

        let Some(range) = paragraphs.range(line) else {
            if let Some(plan) = paragraphs.conditional(line)
                && let Some(candidate) = editable_conditional_paragraph(&paragraph, plan, src)
            {
                let _ = paragraph.replace_with_with_node_1(&candidate);
            }
            continue;
        };
        let expected = source::text_of(src, range);
        let verified = |candidate: &Element| {
            round_trips(candidate, &expected) || restore_hard_breaks(candidate, &expected)
        };
        // A parser span may cover the whole paragraph when the renderer
        // only trimmed line padding. Restore that whitespace first so the
        // inline fallback cannot turn otherwise plain words into one atom.
        if !round_trips(&paragraph, &expected)
            && let Some(candidate) = prose::with_line_padding(&paragraph, &expected)
                .filter(verified)
                .or_else(|| {
                    paragraphs
                        .get(&line)
                        .and_then(|plan| plan.annotate(&paragraph, &expected))
                        .filter(verified)
                })
                .or_else(|| prose::annotate_fragment(&paragraph, &expected).filter(verified))
            && paragraph.replace_with_with_node_1(&candidate).is_ok()
        {
            make_editable(&candidate, range, Kind::Body);
            if range.start != range.end {
                prose::keep_soft_wraps(&candidate);
            }
            continue;
        }
        offer(&paragraph, range, Kind::Body, &expected);
        if range.start != range.end && paragraph.has_attribute("contenteditable") {
            prose::keep_soft_wraps(&paragraph);
        }
    }

    for level in 1..=6 {
        let selector = format!(
            "[data-source-line] > h{level}, h{level}:is(.discrete, .sect0)[data-source-line]"
        );
        for heading in select(content, &selector) {
            let Some(projection) = line_of(&heading)
                .or_else(|| heading.parent_element().and_then(|parent| line_of(&parent)))
                .and_then(|line| headings.section(line))
                .filter(|projection| projection.level == level)
            else {
                continue;
            };
            mark_heading(heading, projection);
        }
    }

    for block in select(
        content,
        "div.ulist[data-source-line], div.olist[data-source-line]",
    ) {
        if block
            .closest("[data-table-compound-content]")
            .ok()
            .flatten()
            .is_some()
        {
            continue;
        }
        let (Some(line), Ok(Some(items))) = (line_of(&block), block.query_selector("ul, ol"))
        else {
            continue;
        };

        // A nested list is edited through the list that contains it: on its
        // own it has no idea how deep it sits, so it could not write its
        // items back with the right number of markers.
        if items
            .parent_element()
            .and_then(|parent| parent.closest("ul, ol").ok().flatten())
            .is_some()
        {
            continue;
        }

        let Some(range) = source::list_range(src, line) else {
            continue;
        };

        // Recorded before the round trip is checked, because writing the list
        // back out reads the marker from here.
        if let Some(marker) =
            source::list_marker(&source::text_of(src, LineRange::single(range.start)))
        {
            let _ = items.set_attribute(MARKER, marker);
        }

        offer(&items, range, Kind::Body, &source::text_of(src, range));
    }
    for container in select(
        content,
        "div.ulist[data-source-line], div.olist[data-source-line], div.dlist[data-source-line], div.hdlist[data-source-line], div.qlist[data-source-line]",
    ) {
        if container
            .closest("[data-table-compound-content]")
            .ok()
            .flatten()
            .is_some()
        {
            continue;
        }
        let Some(line) = line_of(&container) else {
            continue;
        };
        let Some(plan) = lists.get(&line) else {
            continue;
        };
        match plan {
            crate::list_projection::ListPlan::Bullets(plans) => {
                let Ok(Some(group)) = container.query_selector(":scope > :is(ul, ol)") else {
                    continue;
                };
                let items = select(&group, ":scope > li");
                if items.len() != plans.len() {
                    continue;
                }
                for (item, plan) in items.iter().zip(plans) {
                    if mark_list_paragraph(
                        &group,
                        first_list_paragraph(item),
                        plan.as_ref(),
                        paragraphs,
                        false,
                    ) && group.get_attribute("title").as_deref() == Some(REFUSED)
                    {
                        let _ = group.remove_attribute("title");
                    }
                }
            }
            crate::list_projection::ListPlan::Description {
                settings,
                layout_line,
                groups,
            } => mark_description_list(
                &container,
                settings,
                *layout_line,
                groups,
                paragraphs,
                lists,
            ),
        }
    }

    for block in select(
        content,
        "div.listingblock[data-source-line], div.literalblock[data-source-line]",
    ) {
        let (Some(line), Ok(Some(body))) = (line_of(&block), block.query_selector("pre")) else {
            continue;
        };

        if let Some(range) = verbatim.attach(line, &body, src) {
            let _ = body.set_attribute(VERBATIM, "true");
            make_editable(&body, range, Kind::Verbatim);
            continue;
        }
        let Some(range) = source::verbatim_range(src, line) else {
            continue;
        };

        // Nothing is interpreted here, so the comparison is with the text as
        // the source wrote it.
        let _ = body.set_attribute(VERBATIM, "true");
        if verbatim_text(&body) == source::text_of(src, range) {
            make_editable(&body, range, Kind::Verbatim);
        } else {
            let _ = body.remove_attribute(VERBATIM);
            let _ = block.set_attribute("title", REFUSED);
        }
    }

    for block in select(
        content,
        "div.quoteblock[data-source-line], div.verseblock[data-source-line]",
    ) {
        if line_of(&block)
            .and_then(|line| paragraphs.markdown_quote(line))
            .is_some()
        {
            continue;
        }
        if let Some(plan) = line_of(&block).and_then(|line| paragraphs.quoted(line))
            && let Ok(Some(body)) = block.query_selector(":scope > blockquote")
        {
            let candidate = if round_trips(&body, &plan.text) {
                Some(body)
            } else {
                plan.markup
                    .as_ref()
                    .and_then(|markup| markup.annotate(&body, &plan.text))
                    .filter(|candidate| round_trips(candidate, &plan.text))
                    .filter(|candidate| body.replace_with_with_node_1(candidate).is_ok())
            };
            if let Some(candidate) = candidate {
                let _ = candidate.set_attribute(QUOTED_SUFFIX, &plan.suffix);
                let _ = candidate.set_attribute(QUOTED_SNAPSHOT, &candidate.inner_html());
                make_editable(&candidate, plan.range, Kind::Body);
            }
            continue;
        }
        let (Some(line), Ok(Some(attribution))) = (
            line_of(&block),
            block.query_selector(":scope > .attribution"),
        ) else {
            continue;
        };

        let range = LineRange::single(line);
        let Some((style, author)) = source::attribution(&source::text_of(src, range)) else {
            let _ = attribution.set_attribute("title", REFUSED);
            continue;
        };

        // The dash in front is the renderer's, not the document's.
        let prefix = serialize(&attribution)
            .strip_suffix(author.trim_end())
            .unwrap_or_default()
            .to_string();
        if !prefix.is_empty() {
            let _ = attribution.set_attribute(PREFIX, &prefix);
        }

        let _ = attribution.set_attribute(ATTRIBUTION, style);
        offer(
            &attribution,
            range,
            Kind::Attribution(style),
            &format!("{prefix}{author}"),
        );
    }

    for image in select(content, "div.imageblock[data-source-line]") {
        let Some(line) = line_of(&image) else {
            continue;
        };

        let range = LineRange::single(
            attr(&image, "data-edit-media-line")
                .unwrap_or_else(|| source::paragraph_range(src, line).start),
        );
        let Some((target, alt)) = source::image_parts(&source::text_of(src, range)) else {
            let _ = image.set_attribute("title", REFUSED);
            continue;
        };

        // Nothing here is typed into, so the block is focusable rather than
        // editable: the panel that made it is where it changes.
        let _ = image.set_attribute("tabindex", "0");
        let _ = image.set_attribute(IMAGE, &target);
        let _ = image.set_attribute(IMAGE_ALT, &alt);
        let _ = image.set_attribute(LINE, &range.start.to_string());
        let _ = image.set_attribute(END, &range.end.to_string());
    }

    for media in select(
        content,
        ":is(div.videoblock, div.audioblock)[data-source-line]",
    ) {
        let Some(line) = line_of(&media) else {
            continue;
        };
        let range = attr(&media, "data-edit-media-line")
            .map(LineRange::single)
            .unwrap_or_else(|| source::paragraph_range(src, line));
        let _ = media.set_attribute("tabindex", "0");
        let _ = media.set_attribute(
            MEDIA,
            if media.class_list().contains("videoblock") {
                "video"
            } else {
                "audio"
            },
        );
        let _ = media.set_attribute(LINE, &line.to_string());
        let _ = media.set_attribute(END, &range.end.to_string());
    }

    for equation in select(content, "div.stemblock[data-source-line]") {
        let Some(range) =
            line_of(&equation).and_then(|line| crate::equation_edit::range(src, line))
        else {
            continue;
        };
        let _ = equation.set_attribute("tabindex", "0");
        let _ = equation.set_attribute(EQUATION, "");
        let _ = equation.set_attribute(LINE, &range.start.to_string());
        let _ = equation.set_attribute(END, &range.end.to_string());
    }

    for table in select(content, "table[data-source-line]") {
        let _ = table.set_attribute("tabindex", "0");
        let Some(line) = line_of(&table) else {
            continue;
        };
        for cell in direct_table_rows(&table)
            .into_iter()
            .flat_map(|row| select(&row, ":scope > td, :scope > th"))
        {
            let _ = cell.set_attribute("tabindex", "0");
            let _ = cell.set_attribute(STRUCTURAL_CELL, "true");
            let _ = cell.set_attribute(LINE, &line.to_string());
        }

        let Some(range) = source::table_range(src, line) else {
            mark_projected_table_cells(&table, src, line, paragraphs);
            continue;
        };

        // The cells must read back exactly as the source wrote them; a
        // specifier the source carries would be dropped by rewriting.
        let Some((written, shape)) = table::parse(&source::text_of(src, range)) else {
            mark_projected_table_cells(&table, src, line, paragraphs);
            continue;
        };
        let Some(table) = table_for_editing(table.clone(), &written) else {
            mark_projected_table_cells(&table, src, line, paragraphs);
            continue;
        };

        // A cell has no line of its own, so each carries the range of the rows
        // as a whole and writes all of them back.
        let shape = table::encode(&shape);
        let fixed = source::columns_attribute(src, line) == source::Columns::Opaque;

        for row in table::rows_of(&table) {
            for cell in table::cells_of(&row) {
                let _ = cell.set_attribute(SHAPE, &shape);
                if fixed {
                    let _ = cell.set_attribute(FIXED, "true");
                }
                make_editable(
                    &cell,
                    range,
                    Kind::Table {
                        fixed_columns: fixed,
                    },
                );
            }
        }
    }

    for block in select(content, "div.admonitionblock[data-source-line]") {
        if block.closest("[data-table-compound-content]").ok().flatten().is_some() {
            continue;
        }
        let (Some(line), Ok(Some(body))) = (line_of(&block), block.query_selector("td.content"))
        else {
            continue;
        };

        let range = source::paragraph_range(src, line);
        let text = source::text_of(src, range);

        // Only the inline form carries its label on the same line; the
        // delimited form is a block of its own and is left to source mode.
        let Some(lead) = source::admonition_lead(&text) else {
            continue;
        };

        let Some(label) = source::admonition_label(lead) else {
            continue;
        };

        let _ = body.set_attribute(LEAD, lead);

        // A title sits in the same cell as the text, and the browser treats
        // that cell as one editing host — a nested `contenteditable` inside it
        // is not a second one. So the cell owns the title's line as well, and
        // writes both back together.
        let range = match block_title_in(&body) {
            Some(title) if source::block_title_line(src, line) == Some(range.start - 1) => {
                let written = source::text_of(src, LineRange::single(range.start - 1));
                if title.text_content().unwrap_or_default() != source::block_title_text(&written) {
                    continue;
                }
                LineRange {
                    start: range.start - 1,
                    end: range.end,
                }
            }
            _ => range,
        };

        offer(&body, range, Kind::Admonition(label), &text[lead.len()..]);
    }

    for block in select(content, "[data-source-line]") {
        let (Some(line), Ok(Some(title))) =
            // An admonition keeps its title inside the content cell rather
            // than beside it.
            (
                line_of(&block),
                block.query_selector(":scope > .title, :scope td.content > .title"),
            )
        else {
            continue;
        };

        // A title inside an editing host is edited through that host, since
        // nesting one inside another is not something the browser honours. A
        // block that is merely focusable — an image — is not one, and its
        // title is marked in its own right.
        if title.tag_name() == "SUMMARY" || title
            .closest("[contenteditable=\"true\"]")
            .ok()
            .flatten()
            .is_some()
        {
            continue;
        }

        // Only a title the source actually writes can be edited: a `Note`
        // label or a figure caption the renderer invents has no line to
        // write back to.
        let Some(title_line) = source::block_title_line(src, line) else {
            continue;
        };

        let range = LineRange::single(title_line);
        let written = source::block_title_text(&source::text_of(src, range)).to_string();

        // A table numbers its caption, so what is rendered may carry a prefix
        // that is not in the source and must not be written back into it.
        let prefix = serialize(&title)
            .strip_suffix(written.trim_end())
            .unwrap_or_default()
            .to_string();
        if !prefix.is_empty() {
            let _ = title.set_attribute(PREFIX, &prefix);
        }

        offer(&title, range, Kind::Title, &format!("{prefix}{written}"));
    }

    // The document title is rendered from the header and carries no line
    // attribute of its own.
    if let (Ok(Some(title)), Some(projection)) = (
        content.query_selector("h1:not([data-source-line])"),
        headings.title.as_ref(),
    ) {
        mark_heading(title, projection);
    }

    // Links inside an editing host otherwise fall out of the browser's tab
    // order. Focusing one gives Enter to navigation instead of text editing.
    for anchor in select(
        content,
        r#"[contenteditable="true"] a[href]:not([tabindex])"#,
    ) {
        let _ = anchor.set_attribute("tabindex", "0");
    }
}

fn mark_heading(mut heading: Element, projection: &crate::render::HeadingProjection) {
    let expected = &projection.text;
    if !round_trips(&heading, expected)
        && let Some(candidate) =
            editable_heading_with_caption(&heading, expected, projection.caption.as_deref())
        && heading.replace_with_with_node_1(&candidate).is_ok()
    {
        heading = candidate;
    }
    offer(
        &heading,
        LineRange::single(projection.line),
        Kind::Heading(projection.level),
        expected,
    );
    if heading.has_attribute("contenteditable") {
        let _ = heading.set_attribute(HEADING_PREFIX, &projection.prefix);
        let _ = heading.set_attribute(HEADING_SUFFIX, &projection.suffix);
        if projection.implicit_anchor {
            let _ = heading.set_attribute(HEADING_IMPLICIT_ANCHOR, "");
        }
    }
}

pub(crate) fn editable_heading_with_caption(
    heading: &Element,
    expected: &str,
    caption: Option<&str>,
) -> Option<Element> {
    let mut candidate = heading
        .clone_node_with_deep(true)
        .ok()?
        .unchecked_into::<Element>();
    let mut inner = if let Some(link) = candidate.query_selector(":scope > a.link").ok()? {
        if candidate.child_nodes().length() != 1
            || candidate.id().is_empty()
            || link.get_attribute("href")? != format!("#{}", candidate.id())
        {
            return None;
        }
        link.set_attribute(inline::GENERATED_HEADING_LINK, "")
            .ok()?;
        link
    } else {
        candidate.clone()
    };
    // The converter emits the parser's caption as part of the title text.
    // Remove it before reconciling authored inline markup, then put it back
    // as a non-editable part of the same heading.
    let mut decoration = if let Some(caption) = caption {
        Some(take_heading_prefix(&inner, caption)?)
    } else {
        None
    };
    if !round_trips(&inner, expected)
        && let Some(projected) = prose::annotate_fragment(&inner, expected)
        && round_trips(&projected, expected)
    {
        if inner == candidate {
            candidate = projected.clone();
        } else {
            inner.replace_with_with_node_1(&projected).ok()?;
        }
        inner = projected;
    }
    if decoration.is_none() && !round_trips(&inner, expected) {
        let displayed = inline::block_text(&inline::from_node(&inner));
        let prefix = displayed.strip_suffix(expected)?;
        if !prefix
            .chars()
            .all(|ch| ch.is_ascii_digit() || ch == '.' || ch.is_whitespace())
            || !prefix.chars().any(|ch| ch.is_ascii_digit())
            || !prefix.ends_with(char::is_whitespace)
        {
            return None;
        }
        decoration = Some(take_heading_prefix(&inner, prefix)?);
    }
    if let Some(decoration) = decoration {
        inner
            .insert_before(&decoration, inner.first_child().as_ref())
            .ok()?;
    }
    round_trips(&candidate, expected).then_some(candidate)
}

fn take_heading_prefix(heading: &Element, prefix: &str) -> Option<Element> {
    let first = heading.first_child()?;
    let text = first.node_value()?;
    let rest = text.strip_prefix(prefix)?;
    let decoration = heading.owner_document()?.create_element("span").ok()?;
    decoration
        .set_attribute(inline::GENERATED_HEADING_PREFIX, "")
        .ok()?;
    decoration.set_attribute("contenteditable", "false").ok()?;
    decoration.set_text_content(Some(prefix));
    if rest.is_empty() {
        heading.remove_child(&first).ok()?;
    } else {
        first.set_node_value(Some(rest));
    }
    Some(decoration)
}

/// Makes `element` editable if it survives the round trip, and says why not
/// when it does not.
fn offer(element: &Element, range: LineRange, kind: Kind, expected: &str) {
    let supports_breaks = matches!(kind, Kind::Heading(_) | Kind::Admonition(_))
        || (kind == Kind::Body && (element.tag_name() == "P" || is_list(element)));
    if round_trips(element, expected) || (supports_breaks && restore_hard_breaks(element, expected))
    {
        make_editable(element, range, kind);
    } else {
        let _ = element.set_attribute("title", REFUSED);
    }
}

/// Recognizes explicit ` +` breaks when they account for every rendered break
/// and the block still writes back exactly. Keep the original marker spelling
/// and any continuation indent lost by the renderer with the rendered break.
pub(crate) fn restore_hard_breaks(element: &Element, expected: &str) -> bool {
    let markers: Vec<_> = source::hard_break_markers(expected).collect();
    if markers.is_empty() {
        return false;
    }

    let breaks = select(element, "br");
    if breaks.len() != markers.len() {
        return false;
    }

    let mut marked = Vec::new();
    let mut formatting_newlines = Vec::new();
    for (line_break, (marker, indent)) in breaks.into_iter().zip(markers) {
        if line_break.has_attribute(inline::HARD_BREAK) {
            continue;
        }
        let mut token = marker.to_string();
        if let Some(next) = line_break.next_sibling()
            && next.node_type() == Node::TEXT_NODE
            && let Some(text) = next.node_value()
            && let Some(rest) = text.strip_prefix('\n')
        {
            token.push('\n');
            let visible = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            if let Some(hidden) = indent.strip_suffix(&rest[..visible]) {
                token.push_str(hidden);
            }
            next.set_node_value(Some(rest));
            formatting_newlines.push((next, text));
        }
        let _ = line_break.set_attribute(inline::HARD_BREAK, &token);
        marked.push(line_break);
    }

    if round_trips(element, expected) {
        return true;
    }

    for line_break in marked {
        let _ = line_break.remove_attribute(inline::HARD_BREAK);
    }
    for (node, text) in formatting_newlines {
        node.set_node_value(Some(&text));
    }
    false
}

/// Verify authored hard breaks and imported literal cells on a detached table.
fn table_for_editing(table: Element, expected: &[String]) -> Option<Element> {
    let rendered = table::cells_from_dom(&table);
    if rendered == expected {
        return Some(table);
    }
    if rendered.len() != expected.len() {
        return None;
    }
    let candidate: Element = table.clone_node_with_deep(true).ok()?.unchecked_into();
    let cells = table::rows_of(&candidate).flat_map(|row| table::cells_of(&row));
    if !cells
        .zip(rendered.iter().zip(expected))
        .all(|(cell, (actual, source))| {
            actual == source
                || table::project_literal_cell(&cell, source)
                || restore_hard_breaks(&cell, source)
                || annotate_table_fragment(&cell, source)
                    .is_some_and(|projected| cell.replace_with_with_node_1(&projected).is_ok())
        })
    {
        return None;
    }
    table.replace_with_with_node_1(&candidate).ok()?;
    Some(candidate)
}

fn mark_projected_table_cells(
    table: &Element,
    source: &str,
    table_line: usize,
    paragraphs: &prose::Paragraphs,
) {
    use crate::table_structure::{DataCellHardBreak, QuotedCellText};

    let rows = direct_table_rows(table);
    for projection in crate::table_structure::cell_projections(source, table_line) {
        let Some(row) = rows.get(projection.row) else {
            continue;
        };
        let cells = select(row, ":scope > td, :scope > th");
        let Some(cell) = cells.get(projection.cell) else {
            continue;
        };
        let mut editor = if projection.empty_compound {
            if cell.query_selector(":scope > div.content:empty").ok().flatten().is_none() {
                continue;
            }
            cell.clone()
        } else if let Some(line) = projection.paragraph_line {
            let coordinate = if projection.relative_paragraph {
                "data-table-local-line"
            } else {
                "data-source-line"
            };
            let paragraph = if let Some(position) = projection.list_item {
                let lists = select(
                    cell,
                    &format!("div:is(.ulist, .olist)[{coordinate}=\"{line}\"]"),
                );
                let [list] = lists.as_slice() else {
                    continue;
                };
                let items = select(list, ":scope > :is(ul, ol) > li");
                if items.len() != position.siblings {
                    continue;
                }
                let Some(paragraph) = items.get(position.index).and_then(first_list_paragraph)
                else {
                    continue;
                };
                paragraph
            } else if let Some(QuotedCellText::Title { caption }) = &projection.quoted_text {
                let owners = select(cell, &format!(":is(div, details)[{coordinate}=\"{line}\"]"));
                let [owner] = owners.as_slice() else { continue };
                let titles = select(
                    owner,
                    ":scope > .title, :scope > summary, :scope > .content > .title, :scope > table > tbody > tr > td.content > .title",
                );
                let [title] = titles.as_slice() else { continue };
                let Some(host) = editable_heading_with_caption(
                    title, &projection.source, caption.as_deref(),
                ) else {
                    continue;
                };
                if title.replace_with_with_node_1(&host).is_err() {
                    continue;
                }
                host
            } else if matches!(projection.quoted_text, Some(QuotedCellText::CompactAdmonition)) {
                // Compact admonitions render inline content directly in a
                // presentation cell alongside an optional title. Keep the
                // title and generated label outside the cell's editing host.
                let bodies = select(
                    cell,
                    &format!("div.admonitionblock[{coordinate}=\"{line}\"] > table > tbody > tr > td.content"),
                );
                let [body] = bodies.as_slice() else { continue };
                let Some(document) = body.owner_document() else { continue };
                let (Ok(range), Ok(text)) =
                    (document.create_range(), document.create_element("span"))
                else {
                    continue;
                };
                if range.select_node_contents(body).is_err()
                    || block_title_in(body).is_some_and(|title| range.set_start_after(&title).is_err())
                    || range.surround_contents(&text).is_err()
                {
                    continue;
                }
                text
            } else {
                let candidates =
                    select(cell, &format!("div.paragraph[{coordinate}=\"{line}\"] > p"));
                let [paragraph] = candidates.as_slice() else {
                    continue;
                };
                paragraph.clone()
            };
            if paragraph
                .closest("table.tableblock")
                .ok()
                .flatten()
                .as_ref()
                != Some(table)
            {
                continue;
            }
            paragraph
        } else if let Some(wrapper) = projection.wrapper {
            let selector = match wrapper {
                "pre" => ":scope > div.literal > pre".to_string(),
                "paragraph" => {
                    ":scope > div.content > div.paragraph > p, :scope > div.content:empty"
                        .to_string()
                }
                element => format!(":scope > p.tableblock > {element}"),
            };
            let Ok(Some(mark)) = cell.query_selector(&selector) else {
                continue;
            };
            if mark.text_content().unwrap_or_default().trim()
                != cell.text_content().unwrap_or_default().trim()
            {
                continue;
            }
            mark
        } else {
            cell.clone()
        };
        let dsv_break = matches!(
            projection.data_hard_break,
            Some(DataCellHardBreak::DsvInline(_))
        );
        let mut matches_projection =
            projected_cell_source(&editor).trim_end() == projection.source.trim_end();
        if dsv_break
            && !matches_projection
            && let Some(candidate) = annotate_dsv_inline_breaks(&editor, &projection.source)
            && editor.replace_with_with_node_1(&candidate).is_ok()
        {
            editor = candidate;
            matches_projection = true;
        }
        // A quoted paragraph can parse as one inline whose only difference
        // from the displayed text is padding before a newline. Annotating
        // that inline first would make the entire paragraph read-only.
        if !matches_projection
            && matches!(projection.quoted_text, Some(QuotedCellText::Paragraph))
            && let Some(candidate) = prose::with_line_padding(&editor, &projection.source)
            && let Some(candidate) = project_table_soft_breaks(&candidate, &projection.source)
            && editor.replace_with_with_node_1(&candidate).is_ok()
        {
            editor = candidate;
            matches_projection = true;
        }
        if !matches_projection
            && let Some(candidate) = projection
                .paragraph_line
                .filter(|_| !projection.relative_paragraph && projection.list_item.is_none())
                .and_then(|line| paragraphs.get(&line))
                .and_then(|plan| plan.annotate(&editor, &projection.source))
                .or_else(|| annotate_table_fragment(&editor, &projection.source))
                .or_else(|| prose::with_line_padding(&editor, &projection.source))
            && projected_cell_source(&candidate).trim_end() == projection.source.trim_end()
            && editor.replace_with_with_node_1(&candidate).is_ok()
        {
            editor = candidate;
        }
        if let Some(separator) = projection.escaped_separator.as_deref()
            && projected_cell_source(&editor).trim_end() != projection.source.trim_end()
            && let Some(candidate) =
                table_separator_projection(&editor, separator, &projection.source)
            && editor.replace_with_with_node_1(&candidate).is_ok()
        {
            editor = candidate;
        }
        if projected_cell_source(&editor).trim_end() != projection.source.trim_end()
            && !table::project_literal_cell(&editor, &projection.source)
            && !restore_hard_breaks(&editor, &projection.source)
        {
            continue;
        }
        if projection.preserve_soft_breaks && editor.tag_name() != "PRE" {
            let Some(candidate) = project_table_soft_breaks(&editor, &projection.source) else {
                continue;
            };
            if editor.replace_with_with_node_1(&candidate).is_err() {
                continue;
            }
            editor = candidate;
        }
        let _ = editor.set_attribute(CELL_TEXT_LINE, &projection.source_line.to_string());
        if projection.paragraph_line.is_some() || projection.empty_compound {
            let _ = editor.set_attribute(CELL_PARAGRAPH, "true");
        }
        if projection.list_item.is_some() {
            let _ = editor.set_attribute(CELL_LIST_ITEM, "");
        }
        if matches!(projection.quoted_text, Some(QuotedCellText::Paragraph)) {
            let _ = editor.set_attribute(CELL_QUOTED_PARAGRAPH, "");
        }
        // DSV breaks must stay editable through their own projection. If a
        // cell needs an unrelated annotation, keep its existing text editor.
        if let Some(kind) = projection
            .data_hard_break
            .filter(|_| !dsv_break || matches_projection)
        {
            let marker = match kind {
                DataCellHardBreak::Quoted => QUOTED_DATA_CELL,
                DataCellHardBreak::DsvInline(_) => DSV_INLINE_BREAK_CELL,
            };
            let _ = editor.set_attribute(marker, "");
        }
        let _ = editor.set_attribute(CELL_SNAPSHOT, &editor.inner_html());
        let _ = editor.set_attribute(STRUCTURAL_CELL, "true");
        make_editable(
            &editor,
            LineRange::single(table_line),
            Kind::Table {
                fixed_columns: true,
            },
        );
        if editor != *cell {
            let _ = cell.remove_attribute("tabindex");
        }
    }
}

fn annotate_dsv_inline_breaks(editor: &Element, expected: &str) -> Option<Element> {
    let tokens: Vec<_> = crate::table_structure::dsv_inline_hard_breaks(expected).collect();
    let candidate: Element = editor.clone_node_with_deep(true).ok()?.unchecked_into();
    let breaks = select(&candidate, "br");
    if tokens.is_empty() || breaks.len() != tokens.len() {
        return None;
    }
    for (line_break, token) in breaks.into_iter().zip(tokens) {
        line_break.set_attribute(inline::HARD_BREAK, token).ok()?;
    }
    (projected_cell_source(&candidate) == expected).then_some(candidate)
}

fn project_table_soft_breaks(editor: &Element, expected: &str) -> Option<Element> {
    fn protect_breaks(parent: &Node, document: &Document) -> Option<()> {
        let mut next = parent.first_child();
        while let Some(node) = next {
            next = node.next_sibling();
            if node.node_type() == Node::ELEMENT_NODE {
                let element: &Element = node.unchecked_ref();
                if !element.has_attribute(inline::PROTECTED_SOURCE) {
                    protect_breaks(&node, document)?;
                }
            } else if node.node_type() == Node::TEXT_NODE
                && let Some(text) = node.node_value().filter(|text| text.contains('\n'))
            {
                let mut rest = text.as_str();
                while let Some((line, following)) = rest.split_once('\n') {
                    // Chrome can discard whitespace beside an edited word.
                    // Keep the padding, soft break and indentation together.
                    let visible = line.trim_end_matches([' ', '\t']);
                    let content = following.trim_start_matches([' ', '\t']);
                    let token = &rest[visible.len()..rest.len() - content.len()];
                    let indent = &following[..following.len() - content.len()];
                    if !visible.is_empty() {
                        parent
                            .insert_before(&document.create_text_node(visible), Some(&node))
                            .ok()?;
                    }
                    let soft_break = document.create_element("span").ok()?;
                    soft_break.set_attribute("contenteditable", "false").ok()?;
                    soft_break
                        .set_attribute(inline::PROTECTED_SOURCE, token)
                        .ok()?;
                    soft_break.set_text_content(Some(&format!(" {indent}")));
                    parent.insert_before(&soft_break, Some(&node)).ok()?;
                    rest = content;
                }
                if !rest.is_empty() {
                    parent
                        .insert_before(&document.create_text_node(rest), Some(&node))
                        .ok()?;
                }
                parent.remove_child(&node).ok()?;
            }
        }
        Some(())
    }

    let document = editor.owner_document()?;
    let candidate: Element = editor.clone_node_with_deep(true).ok()?.unchecked_into();
    let host = if candidate.matches("td, th").ok()? {
        candidate
            .query_selector(":scope > p.tableblock")
            .ok()?
            .unwrap_or_else(|| candidate.clone())
    } else {
        candidate.clone()
    };
    protect_breaks(&host, &document)?;
    (projected_cell_source(&candidate).trim_end() == expected.trim_end()).then_some(candidate)
}

fn annotate_table_fragment(editor: &Element, expected: &str) -> Option<Element> {
    let candidate: Element = editor.clone_node_with_deep(true).ok()?.unchecked_into();
    let host = if candidate.matches("td, th").ok()? {
        let [paragraph] = select(&candidate, ":scope > p.tableblock")
            .try_into()
            .ok()?;
        if candidate.child_element_count() != 1 {
            return None;
        }
        paragraph
    } else {
        candidate.clone()
    };
    let projected = prose::annotate_fragment(&host, expected)?;
    if host == candidate {
        return (projected_cell_source(&projected).trim_end() == expected.trim_end())
            .then_some(projected);
    }
    host.replace_with_with_node_1(&projected).ok()?;
    (projected_cell_source(&candidate).trim_end() == expected.trim_end()).then_some(candidate)
}

fn table_separator_projection(
    paragraph: &Element,
    separator: &str,
    expected: &str,
) -> Option<Element> {
    fn unescape(node: &Node, token: &str, separator: &str) {
        if node.node_type() == Node::TEXT_NODE
            && let Some(text) = node.node_value().filter(|text| text.contains(token))
        {
            node.set_node_value(Some(&text.replace(token, separator)));
        }
        let children = node.child_nodes();
        for index in 0..children.length() {
            if let Some(child) = children.item(index) {
                unescape(&child, token, separator);
            }
        }
    }

    // Asciidoctor drops the table escape before rendering nested content.
    // Recover it here only when the detached paragraph still writes back
    // to the verified payload of this cell.
    let candidate: Element = paragraph.clone_node_with_deep(true).ok()?.unchecked_into();
    unescape(&candidate, &format!("\\{separator}"), separator);
    (projected_cell_source(&candidate).trim_end() == expected.trim_end()
        || restore_hard_breaks(&candidate, expected))
    .then_some(candidate)
}
fn projected_cell_source(editor: &Element) -> String {
    if editor.tag_name() == "PRE" {
        return verbatim_text(editor);
    }
    table::rendered_cell_source(editor)
}
/// Whether writing this element back out reproduces its source exactly.
fn editable_conditional_paragraph(
    paragraph: &Element,
    plan: &prose::ConditionalParagraph,
    source: &str,
) -> Option<Element> {
    let expected = &plan.rendered_source;
    let annotated = if round_trips(paragraph, expected) {
        paragraph.clone()
    } else {
        let annotated = plan.markup.as_ref()?.annotate(paragraph, expected)?;
        round_trips(&annotated, expected).then_some(annotated)?
    };
    let document = paragraph.owner_document()?;
    let candidate: Element = paragraph.clone_node_with_deep(false).ok()?.unchecked_into();
    let mut segments = vec![document.create_element("span").ok()?];
    let nodes = annotated.child_nodes();
    for index in 0..nodes.length() {
        let node = nodes.item(index)?;
        if node.node_type() == Node::TEXT_NODE {
            let value = node.node_value()?;
            for (index, line) in value.split('\n').enumerate() {
                if index > 0 {
                    segments.push(document.create_element("span").ok()?);
                }
                if !line.is_empty() {
                    let text: Node = document.create_text_node(line).into();
                    segments.last()?.append_child(&text).ok()?;
                }
            }
        } else {
            if node.node_name() == "BR" || node.text_content()?.contains('\n') {
                return None;
            }
            segments
                .last()?
                .append_child(&node.clone_node_with_deep(true).ok()?)
                .ok()?;
        }
    }
    if segments.len() != plan.lines.len() {
        return None;
    }
    for (index, (segment, mapped)) in segments.into_iter().zip(&plan.lines).enumerate() {
        let range = LineRange::single(mapped.line);
        let raw = source::text_of(source, range);
        let expected = if mapped.guarded {
            crate::conditional_edit::single_line_body(&raw)?
        } else {
            raw.as_str()
        };
        if !round_trips(&segment, expected) {
            return None;
        }
        if index > 0 {
            let separator: Node = document.create_text_node("\n").into();
            candidate.append_child(&separator).ok()?;
        }
        segment
            .set_attribute(
                CONDITIONAL_SEGMENT,
                if mapped.guarded { "guarded" } else { "plain" },
            )
            .ok()?;
        segment
            .set_attribute(CONDITIONAL_SNAPSHOT, &segment.inner_html())
            .ok()?;
        make_editable(&segment, range, Kind::Body);
        candidate.append_child(segment.as_ref()).ok()?;
    }
    Some(candidate)
}

fn round_trips(element: &Element, expected: &str) -> bool {
    serialize(element).trim_end() == expected.trim_end()
}

fn mark_markdown_quote(block: &Element, plan: &prose::MarkdownQuote) {
    let bodies = select(block, ":scope > blockquote > .paragraph > p");
    if bodies.len() != plan.paragraphs.len() {
        return;
    }
    for (body, paragraph) in bodies.into_iter().zip(&plan.paragraphs) {
        let Some(paragraph) = paragraph else {
            continue;
        };
        let matches =
            |body: &Element| prose::markdown_paragraph_text(&serialize(body)) == paragraph.text;
        let body = if matches(&body) {
            body
        } else if let Some(annotated) = paragraph
            .markup
            .as_ref()
            .and_then(|markup| markup.annotate(&body, &paragraph.text))
            .filter(matches)
            && body.replace_with_with_node_1(&annotated).is_ok()
        {
            annotated
        } else {
            continue;
        };
        let neighbors = format!(
            "{}:{}",
            paragraph.range.start - plan.range.start,
            plan.range.end - paragraph.range.end
        );
        let _ = body.set_attribute(MARKDOWN_QUOTE, &neighbors);
        let _ = body.set_attribute(QUOTED_SNAPSHOT, &body.inner_html());
        make_editable(&body, paragraph.range, Kind::Body);
    }
}

fn make_editable(element: &Element, range: LineRange, kind: Kind) {
    let _ = element.set_attribute("contenteditable", "true");
    let _ = element.set_attribute(LINE, &range.start.to_string());
    let _ = element.set_attribute(END, &range.end.to_string());

    match kind {
        Kind::Heading(level) => {
            let _ = element.set_attribute(LEVEL, &level.to_string());
        }
        Kind::Title => {
            let _ = element.set_attribute(TITLE, "true");
        }
        _ => {}
    }
}

/// The block's content as AsciiDoc.
/// A verbatim block's text as it stands, line breaks included.
///
/// `innerText` rather than `textContent`: the browser may write a line break
/// as an element, which carries no text of its own but is a line all the same.
fn verbatim_text(element: &Element) -> String {
    if let Some(source) = crate::verbatim_edit::source_text(element) {
        return source;
    }
    let html: &web_sys::HtmlElement = element.unchecked_ref();
    html.inner_text().trim_end_matches('\n').to_string()
}

fn serialize(element: &Element) -> String {
    if element.has_attribute(VERBATIM) {
        return verbatim_text(element);
    }

    if let Some(cells) = table_of(element) {
        return cells;
    }

    if let Some(items) = list::from_element(element) {
        let marker = element
            .get_attribute(MARKER)
            .and_then(|marker| marker.chars().next())
            .unwrap_or('*');

        return list::to_asciidoc(&items, marker);
    }

    inline::block_text(&inline::from_node(element))
}

/// Uses soft breaks for conversions that fold paragraph lines together.
fn serialize_for_one_line(element: &Element) -> String {
    if element.tag_name() == "P" {
        return inline::to_asciidoc_with_soft_breaks(&inline::from_node(element))
            .trim()
            .to_string();
    }
    serialize(element)
}

/// The line of the block's title, whether the block *is* the title or merely
/// carries one.
fn title_line_of(block: &Element) -> Option<usize> {
    if block.has_attribute(TITLE) {
        return attr(block, LINE);
    }

    // A title marked in its own right knows which line it came from.
    if let Some(title) = block_title_in(block).filter(|title| title.has_attribute(TITLE)) {
        return attr(&title, LINE);
    }

    // One the block holds instead of marking — an admonition's — has no line
    // of its own: it is the block's first.
    if block_title_in(block).is_some() {
        return attr(block, LINE);
    }

    // A cell's own line is a row; the table's title is its caption.
    if block.has_attribute(SHAPE) || block.has_attribute(STRUCTURAL_CELL) {
        return table_of_cell(block)
            .and_then(|table| {
                table
                    .query_selector(&format!("caption[{LINE}]"))
                    .ok()
                    .flatten()
            })
            .and_then(|caption| attr(&caption, LINE));
    }
    let beside = block.parent_element().and_then(|parent| {
        parent
            .query_selector(&format!(":scope > [{TITLE}]"))
            .ok()
            .flatten()
    });

    // Beside the block for most kinds, inside it for an admonition.
    let title = beside.or_else(|| {
        block
            .query_selector(&format!(":scope > [{TITLE}]"))
            .ok()
            .flatten()
    })?;

    attr(&title, LINE)
}

/// The block title a block carries inside itself, as an admonition does.
fn block_title_in(block: &Element) -> Option<Element> {
    block.query_selector(":scope > .title").ok()?
}

/// Delimited blocks a paragraph can be wrapped in, by the class the renderer
/// gives them and the style the source writes.
const WRAPPERS: [(&str, &str); 4] = [
    ("quoteblock", "quote"),
    ("verseblock", "verse"),
    ("listingblock", "source"),
    ("literalblock", "literal"),
];

/// The style of the delimited block the element sits inside.
fn enclosing_style(block: &Element) -> Option<&'static str> {
    let wrapper = block
        .closest("div.quoteblock, div.verseblock, div.listingblock, div.literalblock")
        .ok()??;

    WRAPPERS
        .iter()
        .find(|(class, _)| wrapper.class_list().contains(class))
        .map(|(_, style)| *style)
}

fn kind_of(block: &Element) -> Kind {
    if block.has_attribute(LIST_PREFIX) {
        return Kind::ListItemText;
    }
    if let Some(kind) = block.get_attribute(BREAK) {
        return Kind::Break {
            page: kind == "page",
        };
    }
    if block.has_attribute(TITLE) {
        return Kind::Title;
    }

    if let Some(style) = block.get_attribute(ATTRIBUTION).and_then(|style| {
        source::ATTRIBUTED
            .iter()
            .copied()
            .find(|known| *known == style)
    }) {
        return Kind::Attribution(style);
    }

    if block.has_attribute(VERBATIM) {
        return Kind::Verbatim;
    }

    if block.has_attribute(IMAGE) {
        return Kind::Image;
    }
    if let Some(media) = block.get_attribute(MEDIA) {
        return Kind::Media {
            video: media == "video",
        };
    }
    if block.has_attribute(EQUATION) {
        return Kind::Equation;
    }
    if block.has_attribute(crate::diagram_edit::DIAGRAM) {
        return Kind::Diagram;
    }

    if block.has_attribute(SHAPE) {
        return Kind::Table {
            fixed_columns: block.has_attribute(FIXED),
        };
    }
    if block.has_attribute(STRUCTURAL_CELL) {
        return Kind::Table {
            fixed_columns: true,
        };
    }

    if let Some(label) = block
        .get_attribute(LEAD)
        .and_then(|lead| source::admonition_label(&lead))
    {
        return Kind::Admonition(label);
    }

    if is_list(block) {
        return Kind::List {
            ordered: block.tag_name().eq_ignore_ascii_case("ol"),
        };
    }

    match attr(block, LEVEL).unwrap_or(0) {
        0 => Kind::Body,
        level => Kind::Heading(level),
    }
}

fn table_of_cell(cell: &Element) -> Option<Element> {
    cell.closest("table").ok()?
}

pub fn table_source_line(document: &Document) -> Option<usize> {
    let active = document.active_element()?;
    let table = active.closest("table.tableblock").ok()??;
    line_of(&table)
}

pub fn containing_block_line(document: &Document) -> Option<usize> {
    let active = document.active_element()?;
    let container = active.closest(
        ".quoteblock[data-source-line], .verseblock[data-source-line], .exampleblock[data-source-line], details[data-source-line], .sidebarblock[data-source-line], .openblock[data-source-line], .admonitionblock[data-source-line]",
    ).ok()??;
    line_of(&container).filter(|line| Some(*line) != attr(&active, LINE))
}

pub fn focus_table(document: &Document, line: usize) -> Option<()> {
    let table = content_of(document)?
        .query_selector(&format!("table[data-source-line=\"{line}\"]"))
        .ok()??;
    focus_first_cell(document, &table)
}

/// Puts the caret in a table's first cell, not in its title.
pub(crate) fn focus_first_cell(document: &Document, table: &Element) -> Option<()> {
    let cell = table.query_selector(&format!(":is(td, th) [{LINE}], :is(td, th)[{LINE}]")).ok()??;
    focus_table_cell(document, &cell);
    Some(())
}

fn direct_table_rows(table: &Element) -> Vec<Element> {
    select(
        table,
        ":scope > thead > tr, :scope > tbody > tr, :scope > tfoot > tr, :scope > tr",
    )
}

/// Assigns the data field as the owner of its compound list items and keeps
/// a private cell's relative source lines local to the table projection.
pub(crate) fn scope_compound_data_table_cells(tables: web_sys::NodeList) {
    for index in 0..tables.length() {
        let Some(table) = tables.item(index).map(|node| node.unchecked_into::<Element>()) else {
            continue;
        };
        let Some(coordinates) = table.get_attribute("data-preview-compound-cells") else {
            // A nested table inside a previously processed cell already had
            // any apparent document coordinates removed.
            continue;
        };
        let _ = table.remove_attribute("data-preview-compound-cells");
        let rows = direct_table_rows(&table);
        for coordinate in coordinates.split_whitespace() {
            let Some((coordinate, scope)) = coordinate.rsplit_once(':') else {
                continue;
            };
            let Some((row, column)) = coordinate.split_once(':').and_then(|(row, column)| {
                Some((row.parse::<usize>().ok()?, column.parse::<usize>().ok()?))
            }) else {
                continue;
            };
            let Some(row) = rows.get(row) else {
                continue;
            };
            let cells = select(row, ":scope > td, :scope > th");
            let Some(cell) = cells.get(column) else {
                continue;
            };
            let _ = cell.set_attribute("data-table-compound-content", "");
            if scope != "local" {
                continue;
            }
            for block in select(cell, "[data-preview-parser-line]") {
                if let Some(line) = block.get_attribute("data-preview-parser-line") {
                    let _ = block.set_attribute("data-table-local-line", &line);
                }
                for attribute in [
                    "data-preview-parser-line",
                    "data-preview-compound-cells",
                    "data-source-line",
                    "data-owned-line",
                    "data-edit-includes",
                    "data-preview-markdown-quote",
                    "data-preview-image-line",
                    "data-edit-media-line",
                    "data-preview-playback-line",
                ] {
                    let _ = block.remove_attribute(attribute);
                }
            }
        }
    }
}

pub fn table_selection(document: &Document) -> Option<(usize, usize, usize)> {
    let active = document.active_element()?;
    table_cell_position(&active)
}

fn range_table(content: &Element, line: usize) -> Option<Element> {
    let tables = select(
        content,
        &format!("table.tableblock[data-source-line=\"{line}\"]"),
    );
    let [table] = tables.as_slice() else {
        return None;
    };
    Some(table.clone())
}

pub(crate) fn set_table_range(
    document: &Document,
    source: &str,
    selected: crate::table_structure::TableRange,
    state: RwSignal<Option<crate::table_structure::TableRange>>,
) -> Option<()> {
    let content = content_of(document)?;
    let rows = direct_table_rows(&range_table(&content, selected.line)?);
    let targets = crate::table_structure::table_range_cells(source, selected)?
        .into_iter()
        .map(|(row, cell)| {
            select(rows.get(row)?, ":scope > td, :scope > th")
                .get(cell)
                .cloned()
        })
        .collect::<Option<Vec<_>>>()?;
    for cell in select(&content, &format!("[{TABLE_RANGE}]")) {
        let _ = cell.remove_attribute(TABLE_RANGE);
    }
    for cell in targets {
        let _ = cell.set_attribute(TABLE_RANGE, "");
    }
    state.set(Some(selected));
    Some(())
}

fn write_table_range_clipboard(
    document: &Document,
    clipboard: &web_sys::ClipboardEvent,
    source: &str,
    range: crate::table_structure::TableRange,
) -> Option<()> {
    let data = clipboard.clipboard_data()?;
    let table = range_table(&content_of(document)?, range.line)?;
    let dom_rows = direct_table_rows(&table);
    let slots = crate::table_structure::table_range_slots(source, range)?;
    let mut html = "<table>".to_owned();
    let mut groups = "";
    let mut text_rows = Vec::new();
    for row in slots {
        let group = row
            .iter()
            .flatten()
            .next()
            .and_then(|&(row, _)| {
                let row = dom_rows.get(row)?;
                match row.parent_element()?.tag_name().as_str() {
                    "THEAD" => Some("thead"),
                    "TFOOT" => Some("tfoot"),
                    _ => Some("tbody"),
                }
            })
            .unwrap_or(groups);
        if groups != group {
            if !groups.is_empty() {
                html.push_str(&format!("</{groups}>"));
            }
            html.push_str(&format!("<{group}>"));
            groups = group;
        }
        html.push_str("<tr>");
        let mut fields = Vec::new();
        for slot in row {
            let Some((row, index)) = slot else {
                fields.push(String::new());
                continue;
            };
            let cells = select(dom_rows.get(row)?, ":scope > td, :scope > th");
            let cell = cells.get(index)?;
            let (plain, markup) = clipboard::table_clipboard_cell(cell)?;
            let header = cell.tag_name() == "TH";
            let tag = if header { "th" } else { "td" };
            html.push_str(&format!("<{tag}"));
            if header && group != "thead" {
                html.push_str(" scope=\"row\"");
            }
            for name in ["colspan", "rowspan"] {
                if let Some(span) = attr(cell, name) {
                    html.push_str(&format!(" {name}=\"{span}\""));
                }
            }
            html.push_str(&format!(">{markup}</{tag}>"));
            fields.push(if plain.contains(['\t', '\n', '\r', '"']) {
                format!("\"{}\"", plain.replace('"', "\"\""))
            } else {
                plain
            });
        }
        html.push_str("</tr>");
        text_rows.push(fields.join("\t"));
    }
    if !groups.is_empty() {
        html.push_str(&format!("</{groups}>"));
    }
    html.push_str("</table>");
    data.set_data("text/plain", &text_rows.join("\n")).ok()?;
    data.set_data("text/html", &html).ok()?;
    Some(())
}

pub(crate) fn clear_table_range(
    content: &Element,
    state: RwSignal<Option<crate::table_structure::TableRange>>,
) {
    if state.get_untracked().is_some() {
        for cell in select(content, &format!("[{TABLE_RANGE}]")) {
            let _ = cell.remove_attribute(TABLE_RANGE);
        }
        state.set(None);
    }
}

fn select_table_range_with_mouse(
    document: &Document,
    source: RwSignal<String>,
    state: RwSignal<Option<crate::table_structure::TableRange>>,
    event: &web_sys::MouseEvent,
) -> Option<()> {
    let node: Node = event.target()?.unchecked_into();
    if node.node_type() != Node::ELEMENT_NODE {
        return None;
    }
    let point: Element = node.unchecked_into();
    if point.closest("a[href], button, input").ok()?.is_some() {
        return None;
    }
    let (line, row, cell) = table_cell_position(&point)?;
    let (active_line, active_row, active_cell) = table_selection(document)?;
    if line != active_line || (row, cell) == (active_row, active_cell) {
        return None;
    }
    let anchor = state
        .get_untracked()
        .filter(|range| range.line == line)
        .map_or((active_row, active_cell), |range| range.anchor);
    let selected = crate::table_structure::TableRange {
        line,
        anchor,
        end: (row, cell),
    };
    source.with_untracked(|src| set_table_range(document, src, selected, state))?;
    event.prevent_default();
    focus_table_selection(document, line, row, cell)
}

pub(crate) fn edit_selected_table_cells(
    document: &Document,
    source: RwSignal<String>,
    selected: crate::table_structure::TableRange,
    action: crate::table_structure::TableRangeAction,
    commit_structure: &impl Fn(String, String, Option<usize>, Option<usize>),
    notice: RwSignal<Option<String>>,
) {
    let before = source.get_untracked();
    match crate::table_structure::edit_table_range(&before, selected, action) {
        Ok((updated, row, cell)) => {
            notice.set(None);
            commit_structure(before, updated, Some(selected.line), None);
            focus_table_selection(document, selected.line, row, cell);
        }
        Err(message) => notice.set(Some(message)),
    }
}

pub(crate) fn owning_table_cells(
    document: &Document,
) -> impl Iterator<Item = (usize, usize, usize)> {
    let active_cell = document
        .active_element()
        .and_then(|element| element.closest("td.tableblock, th.tableblock").ok().flatten());
    std::iter::successors(active_cell, |cell| {
        cell.closest("table.tableblock")
            .ok()??
            .parent_element()?
            .closest("td.tableblock, th.tableblock")
            .ok()?
    })
    .filter_map(|cell| table_cell_position(&cell))
}

fn table_cell_position(element: &Element) -> Option<(usize, usize, usize)> {
    let cell = element.closest("td.tableblock, th.tableblock").ok()??;
    let row = cell.parent_element()?;
    let table = cell.closest("table.tableblock").ok()??;
    let line = line_of(&table)?;
    let row_index = direct_table_rows(&table)
        .iter()
        .position(|candidate| candidate == &row)?;
    let cell_index = select(&row, ":scope > td, :scope > th")
        .iter()
        .position(|candidate| candidate == &cell)?;
    Some((line, row_index, cell_index))
}

pub fn has_table_shape(document: &Document) -> bool {
    document
        .active_element()
        .is_some_and(|cell| cell.has_attribute(SHAPE))
}

pub fn focus_table_selection(
    document: &Document,
    line: usize,
    row: usize,
    cell: usize,
) -> Option<()> {
    let table = content_of(document)?
        .query_selector(&format!("table[data-source-line=\"{line}\"]"))
        .ok()??;
    let rows = direct_table_rows(&table);
    let cells = select(rows.get(row)?, ":scope > td, :scope > th");
    focus_table_cell(document, cells.get(cell)?);
    Some(())
}

pub(crate) fn focus_projected_table_text(
    document: &Document,
    (line, row, cell): (usize, usize, usize),
    source_line: usize,
) -> Option<()> {
    let table = range_table(&content_of(document)?, line)?;
    let rows = direct_table_rows(&table);
    let cells = select(rows.get(row)?, ":scope > td, :scope > th");
    let matches = select(cells.get(cell)?, &format!("[{CELL_TEXT_LINE}=\"{source_line}\"]"));
    let [editor] = matches.as_slice() else {
        return None;
    };
    let mut parent = editor.parent_element();
    while let Some(element) = parent {
        if element == *cells.get(cell)? {
            break;
        }
        if element.tag_name() == "DETAILS" {
            element.set_attribute("open", "").ok()?;
        }
        parent = element.parent_element();
    }
    focus(document, editor);
    Some(())
}

fn focus_table_cell(document: &Document, cell: &Element) {
    let editor = cell
        .query_selector(&format!("[{CELL_TEXT_LINE}]"))
        .ok()
        .flatten();
    focus(document, editor.as_ref().unwrap_or(cell));
}

fn tab_table_cell(document: &Document, block: &Element, backwards: bool) -> Option<()> {
    let row_cell = block.closest("td.tableblock, th.tableblock").ok()??;
    let table = row_cell.closest("table.tableblock").ok()??;
    let cells: Vec<_> = direct_table_rows(&table)
        .into_iter()
        .flat_map(|row| select(&row, ":scope > td, :scope > th"))
        .collect();
    let index = cells.iter().position(|cell| cell == &row_cell)?;
    let next = if backwards {
        index.checked_sub(1)?
    } else {
        index + 1
    };
    focus_table_cell(document, cells.get(next)?);
    Some(())
}

fn append_table_row(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit_structure: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Option<()> {
    let (line, row, cell) = table_cell_position(block)?;
    let previous = source.get_untracked();
    let (next, row, cell) =
        crate::table_structure::append_row_after_final_cell(&previous, line, row, cell)?;
    commit_structure(previous, next, Some(line), None);
    let _ = focus_table_selection(document, line, row, cell);
    Some(())
}

fn split_data_table_list_item(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Result<(), String> {
    let (line, row, cell) =
        table_cell_position(block).ok_or("The selected table cell could not be located.")?;
    let source_line = attr(block, CELL_TEXT_LINE).ok_or("This item has no writable source line.")?;
    let written = projected_cell_source(block);
    exact_source_caret_offset(document, block, &written, projected_cell_source)
        .ok_or("Place the cursor in editable list text to start a new item.")?;
    let (left, right) = inline_parts_at_caret(document, block)
        .ok_or("Place the cursor inside one list item to start a new one.")?;
    let current = source.get_untracked();
    let edit = crate::table_structure::split_compound_data_list_item(
        &current,
        line,
        (row, cell),
        source_line,
        &written,
        &left,
        &right,
    )?;
    commit_compound_list_edit(document, (line, row, cell), current, edit, commit)
}

fn split_quoted_table_paragraph(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Result<(), String> {
    let position = table_cell_position(block).ok_or("The selected table cell could not be located.")?;
    let line = attr(block, CELL_TEXT_LINE).ok_or("This paragraph has no writable source line.")?;
    let written = projected_cell_source(block);
    let (before, after) = exact_source_caret_offset(document, block, &written, projected_cell_source)
        .and_then(|_| inline_parts_at_caret(document, block))
        .ok_or("Place the cursor inside one paragraph to split it.")?;
    let current = source.get_untracked();
    let (edited, focus_line) = crate::table_structure::edit_quoted_cell_paragraph(
        &current,
        position.0,
        (position.1, position.2),
        line,
        &written,
        crate::table_structure::QuotedParagraphAction::Split {
            before: &before,
            after: &after,
        },
    )?;
    commit(current, edited, Some(position.0), None);
    focus_projected_table_text(document, position, focus_line)
        .ok_or_else(|| "The paragraph was split. Click the new paragraph to continue editing.".into())
}

fn join_quoted_table_paragraphs(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
    forward: bool,
) -> Option<Result<(), String>> {
    let (left, right) = inline_parts_at_caret(document, block)?;
    if (forward && !right.is_empty()) || (!forward && !left.is_empty()) {
        return None;
    }
    let parent = block.parent_element()?;
    let sibling = if forward {
        parent.next_element_sibling()?
    } else {
        parent.previous_element_sibling()?
    };
    let other = sibling
        .query_selector(&format!(":scope.paragraph > p[{CELL_QUOTED_PARAGRAPH}]"))
        .ok()??;
    let position = table_cell_position(block)?;
    if table_cell_position(&other) != Some(position) {
        return None;
    }
    let (first, last) = if forward { (block, &other) } else { (&other, block) };
    let first_line = attr(first, CELL_TEXT_LINE)?;
    let second_line = attr(last, CELL_TEXT_LINE)?;
    let caret = first.text_content()?.encode_utf16().count();
    let breaks = first.query_selector_all("br").ok()?.length() as usize;
    let current = source.get_untracked();
    Some(
        crate::table_structure::edit_quoted_cell_paragraph(
            &current,
            position.0,
            (position.1, position.2),
            first_line,
            &projected_cell_source(first),
            crate::table_structure::QuotedParagraphAction::Join { second_line },
        )
        .map(|(edited, focus_line)| {
            commit(current, edited, Some(position.0), None);
            if focus_projected_table_text(document, position, focus_line).is_some()
                && let Some(editor) = document.active_element()
            {
                let _ = restore_visual_caret(document, &editor, caret, breaks);
            }
        }),
    )
}

pub(crate) fn has_compound_data_list_item(document: &Document) -> bool {
    document.active_element().is_some_and(|block| block.has_attribute(CELL_LIST_ITEM))
}

pub(crate) fn organize_data_table_list_item(
    document: &Document,
    source: RwSignal<String>,
    action: crate::list_edit::ListAction,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Result<(), String> {
    let block = document.active_element()
        .filter(|block| block.has_attribute(CELL_LIST_ITEM))
        .ok_or("Place the cursor inside a table list item first.")?;
    let (line, row, cell) =
        table_cell_position(&block).ok_or("The selected table cell could not be located.")?;
    let source_line = attr(&block, CELL_TEXT_LINE).ok_or("This item has no writable source line.")?;
    let current = source.get_untracked();
    let edit = crate::table_structure::organize_compound_data_list_item(
        &current,
        line,
        (row, cell),
        source_line,
        &projected_cell_source(&block),
        action,
    )?;
    commit_compound_list_edit(document, (line, row, cell), current, edit, commit)
}

fn commit_compound_list_edit(
    document: &Document,
    (line, row, cell): (usize, usize, usize),
    current: String,
    edit: crate::table_structure::CompoundListEdit,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Result<(), String> {
    commit(current, edit.source, Some(line), None);

    let focus_new_item = || {
        let Some(focus_line) = edit.focus_line else {
            return focus_table_selection(document, line, row, cell);
        };
        let table = range_table(&content_of(document)?, line)?;
        let rows = direct_table_rows(&table);
        let cells = select(rows.get(row)?, ":scope > td, :scope > th");
        let target = cells
            .get(cell)?
            .query_selector(&format!(
                "[{CELL_LIST_ITEM}][{CELL_TEXT_LINE}=\"{}\"]",
                focus_line,
            ))
            .ok()??;
        focus(document, &target);
        if edit.select_new_item {
            select_contents(document, &target)?;
        }
        Some(())
    };
    focus_new_item().ok_or_else(|| "The list was updated. Click the table cell to continue editing.".into())
}

fn inline_parts_at_caret(document: &Document, block: &Element) -> Option<(String, String)> {
    let selection = document.get_selection().ok()??;
    let caret = selection.get_range_at(0).ok()?;
    let node = caret.start_container().ok()?;
    if !caret.collapsed() || !block.contains(Some(&node)) {
        return None;
    }
    let offset = caret.start_offset().ok()?;
    let left = document.create_range().ok()?;
    let right = document.create_range().ok()?;
    left.select_node_contents(block).ok()?;
    right.select_node_contents(block).ok()?;
    left.set_end(&node, offset).ok()?;
    right.set_start(&node, offset).ok()?;
    let left = left.clone_contents().ok()?;
    let right = right.clone_contents().ok()?;
    trim_inline_fragment_edge(&left, false);
    trim_inline_fragment_edge(&right, true);
    Some((
        inline::block_text(&inline::from_node(&left)),
        inline::block_text(&inline::from_node(&right)),
    ))
}

fn trim_inline_fragment_edge(parent: &Node, leading: bool) {
    while let Some(child) = if leading { parent.first_child() } else { parent.last_child() } {
        if child.node_type() == Node::TEXT_NODE {
            let Some(text) = child.node_value() else { break };
            let trimmed = if leading { text.trim_start() } else { text.trim_end() };
            if !trimmed.is_empty() {
                child.set_node_value(Some(trimmed));
                break;
            }
        } else if child.node_type() == Node::ELEMENT_NODE {
            let element: &Element = child.unchecked_ref();
            if element.tag_name() == "BR"
                || element.has_attribute(inline::PROTECTED_SOURCE)
                || element.has_attribute(inline::PASSTHROUGH_START)
            {
                break;
            }
            trim_inline_fragment_edge(element, leading);
            if child.has_child_nodes() {
                break;
            }
        } else {
            break;
        }
        let _ = parent.remove_child(&child);
    }
}

fn insert_data_table_break(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit_structure: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Result<(), String> {
    let (line, row, cell) =
        table_cell_position(block).ok_or("The selected table cell could not be located.")?;
    let current = source.get_untracked();
    let written = projected_cell_source(block);
    let offset = exact_source_caret_offset(document, block, &written, projected_cell_source)
        .ok_or("Place the caret inside the cell text to insert a line break.")?;
    let break_selector = format!("br[{}]", inline::HARD_BREAK);
    let index = hard_breaks_before_caret(document, block, &break_selector)
        .ok_or("The caret position in this cell could not be located.")?;
    let updated = crate::table_structure::insert_data_cell_break(
        &current, line, row, cell, &written, offset,
    )?;
    commit_structure(current, updated, Some(line), None);

    if focus_table_selection(document, line, row, cell).is_some()
        && let Some(editor) = document.active_element()
        && let Some(line_break) = select(&editor, &break_selector).into_iter().nth(index)
        && let Ok(range) = document.create_range()
        && range.set_start_after(&line_break).is_ok()
        && let Ok(Some(selection)) = document.get_selection()
    {
        range.collapse_with_to_start(true);
        let _ = selection.remove_all_ranges();
        let _ = selection.add_range(&range);
    }
    Ok(())
}

fn hard_breaks_before_caret(document: &Document, block: &Element, selector: &str) -> Option<usize> {
    let selection = document.get_selection().ok()??;
    let prefix = selection.get_range_at(0).ok()?.clone_range();
    prefix.set_start(block, 0).ok()?;
    let before = prefix.clone_contents().ok()?;
    Some(before.query_selector_all(selector).ok()?.length() as usize)
}

fn join_data_table_break(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit_structure: &impl Fn(String, String, Option<usize>, Option<usize>),
    forward: bool,
) -> Result<bool, String> {
    let written = projected_cell_source(block);
    let Some((marker, text, breaks)) =
        data_table_break_at_caret(document, block, &written, forward)
    else {
        return Ok(false);
    };
    let (line, row, cell) =
        table_cell_position(block).ok_or("The selected table cell could not be located.")?;
    let current = source.get_untracked();
    let (updated, space) = crate::table_structure::remove_data_cell_break(
        &current, line, row, cell, &written, marker,
    )?;
    commit_structure(current, updated, Some(line), None);
    if focus_table_selection(document, line, row, cell).is_some()
        && let Some(editor) = document.active_element()
    {
        let _ = restore_visual_caret(
            document,
            &editor,
            text + usize::from(space && !forward),
            breaks,
        );
    }
    Ok(true)
}

fn data_table_break_at_caret(
    document: &Document,
    block: &Element,
    written: &str,
    forward: bool,
) -> Option<(std::ops::Range<usize>, usize, usize)> {
    let offset = exact_source_caret_offset(document, block, written, projected_cell_source)?;
    let selector = format!("br[{}]", inline::HARD_BREAK);
    let preceding = hard_breaks_before_caret(document, block, &selector)?;
    let index = if forward {
        preceding
    } else {
        preceding.checked_sub(1)?
    };
    let line_break = select(block, &selector).into_iter().nth(index)?;
    let selection = document.get_selection().ok()??;
    let gap = selection.get_range_at(0).ok()?.clone_range();
    if forward {
        gap.set_end_before(&line_break).ok()?;
    } else {
        gap.set_start_after(&line_break).ok()?;
    }
    let distance = gap.clone_contents().ok()?;
    if !distance
        .text_content()?
        .trim_matches([' ', '\t'])
        .is_empty()
    {
        return None;
    }

    let token = line_break.get_attribute(inline::HARD_BREAK)?;
    let token = token.trim_end_matches([' ', '\t']);
    let start = if forward {
        let following = written.get(offset..)?;
        let gap = following.find(token)?;
        if !following[..gap].trim_matches([' ', '\t']).is_empty() {
            return None;
        }
        offset + gap
    } else {
        written
            .get(..offset)?
            .trim_end_matches([' ', '\t'])
            .strip_suffix(token)?
            .len()
    };
    let before = document.create_range().ok()?;
    before.select_node_contents(block).ok()?;
    before.set_end_before(&line_break).ok()?;
    let prefix = before.clone_contents().ok()?;
    let text = prefix.text_content()?.encode_utf16().count();
    let breaks = prefix.query_selector_all("br").ok()?.length() as usize;
    Some((start..start + token.len(), text, breaks))
}

fn restore_visual_caret(
    document: &Document,
    editor: &Element,
    wanted: usize,
    prior_breaks: usize,
) -> Option<()> {
    let range = document.create_range().ok()?;
    let mut text = 0;
    let mut breaks = 0;
    let mut nodes = vec![editor.unchecked_ref::<Node>().clone()];
    while let Some(node) = nodes.pop() {
        if node.node_name() == "BR" {
            breaks += 1;
            if breaks == prior_breaks && text == wanted {
                range.set_start_after(&node).ok()?;
                break;
            }
        } else if node.node_type() == Node::TEXT_NODE {
            let end = text + node.node_value()?.encode_utf16().count();
            if breaks == prior_breaks && (text..=end).contains(&wanted) {
                range
                    .set_start(&node, (wanted - text).try_into().ok()?)
                    .ok()?;
                break;
            }
            text = end;
        } else {
            let mut child = node.last_child();
            while let Some(node) = child {
                child = node.previous_sibling();
                nodes.push(node);
            }
        }
        if nodes.is_empty() {
            return None;
        }
    }
    range.collapse_with_to_start(true);
    let selection = document.get_selection().ok()??;
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()
}

fn escape_table(
    document: &Document,
    content: &Element,
    block: &Element,
    source: RwSignal<String>,
) -> Option<()> {
    let table = block.closest("table.tableblock").ok()??;
    let following = select(content, &format!("[{LINE}]"))
        .into_iter()
        .find(|candidate| {
            !table.contains(Some(candidate))
                && table.compare_document_position(candidate) & Node::DOCUMENT_POSITION_FOLLOWING
                    != 0
        });
    if let Some(next) = following {
        focus(document, &next);
        Some(())
    } else {
        source.with_untracked(|src| focus_document_body(document, src))
    }
}
/// Turns the item at the caret into a task, or changes whether it is done.
///
/// The state is read from the document rather than remembered, since the
/// caret moves between items without the block it sits in changing.
pub fn set_task<R>(document: &Document, source: RwSignal<String>, done: Option<bool>, rerender: &R)
where
    R: Fn(Option<usize>),
{
    let (Some(block), Some(content)) = (focused(document), content_of(document)) else {
        return;
    };
    if !is_list(&block) {
        return;
    }

    let Some(index) = caret_item(document)
        .and_then(|item| select(&block, "li").iter().position(|other| *other == item))
    else {
        return;
    };

    let Some(mut items) = list::from_element(&block) else {
        return;
    };
    let Some(current) = list::task_at(&items, index) else {
        return;
    };

    // `done` says what to set; without one the item stops being a task, or
    // becomes an unfinished one.
    let wanted = match (done, current) {
        (Some(state), _) => Some(state),
        (None, Some(_)) => None,
        (None, None) => Some(false),
    };

    list::set_task(&mut items, index, wanted);

    let marker = block
        .get_attribute(SHAPE)
        .is_none()
        .then(|| block.get_attribute(MARKER))
        .flatten()
        .and_then(|marker| marker.chars().next())
        .unwrap_or('*');

    let line = attr(&block, LINE);
    write_block(&block, &content, source, &list::to_asciidoc(&items, marker));
    rerender(line);

    // Back into the item that changed, so a second action lands on the same
    // one: a re-render leaves the caret on the list itself, where no item is.
    if let Some(fresh) = line.and_then(|line| {
        content_of(document)?
            .query_selector(&format!("[{LINE}=\"{line}\"]"))
            .ok()?
    }) && let Some(item) = select(&fresh, "li").get(index)
    {
        place_caret(document, item);
    }
}

/// Puts the caret inside `element`, focusing whatever editing host holds it.
fn place_caret(document: &Document, element: &Element) -> Option<()> {
    let host = element.closest("[contenteditable=\"true\"]").ok()??;
    let html: &web_sys::HtmlElement = host.unchecked_ref();
    let _ = html.focus();

    let selection = document.get_selection().ok()??;
    let range = document.create_range().ok()?;
    range.select_node_contents(element).ok()?;
    range.collapse_with_to_start(true);
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()?;
    Some(())
}

/// Adds a row under the focused cell's row, or takes that row away.
///
/// Either way the row count changes, so the recorded layout no longer fits and
/// the table is written out afresh.
pub fn table_row<R>(document: &Document, source: RwSignal<String>, add: bool, rerender: &R)
where
    R: Fn(Option<usize>),
{
    let Some(cell) = focused(document).filter(|cell| cell.has_attribute(SHAPE)) else {
        return;
    };
    let (Some(table), Some((row, _))) = (table_of_cell(&cell), table::position(&cell)) else {
        return;
    };

    let columns = table::columns(&table).max(1);
    let mut cells = table::cells_from_dom(&table);
    let start = row * columns;

    if add {
        let after = (start + columns).min(cells.len());
        for _ in 0..columns {
            cells.insert(after, String::new());
        }
    } else {
        // A table needs a row; removing the last one would leave delimiters
        // around nothing, which is no longer a table this module can find.
        if cells.len() <= columns {
            return;
        }
        cells.drain(start..(start + columns).min(cells.len()));
    }

    let (Some(first), Some(last)) = (attr(&cell, LINE), attr(&cell, END)) else {
        return;
    };

    let rows = table::to_asciidoc(
        &cells,
        &table::decode(&cell.get_attribute(SHAPE).unwrap_or_default()),
        columns,
        table::has_header(&table),
    );

    source.set(source::replace(
        &source.get_untracked(),
        LineRange {
            start: first,
            end: last,
        },
        &rows,
    ));

    rerender(Some(first));
}

/// Adds a column beside the focused cell's column, or takes that column away.
///
/// A `cols` attribute describes the columns, so it has to change with them.
pub fn table_column<R>(document: &Document, source: RwSignal<String>, add: bool, rerender: &R)
where
    R: Fn(Option<usize>),
{
    let Some(cell) = focused(document).filter(|cell| cell.has_attribute(SHAPE)) else {
        return;
    };
    let (Some(table), Some((_, column)), Some(block)) = (
        table_of_cell(&cell),
        table::position(&cell),
        table_of_cell(&cell).and_then(|table| line_of(&table)),
    ) else {
        return;
    };

    let columns = table::columns(&table).max(1);
    if !add && columns <= 1 {
        // The last column is the table.
        return;
    }

    let mut cells = table::cells_from_dom(&table);
    let rows = cells.len().div_ceil(columns);

    // From the last row up, so that the indices ahead stay put.
    for row in (0..rows).rev() {
        let at = row * columns + column;
        if add {
            let after = (at + 1).min(cells.len());
            cells.insert(after, String::new());
        } else if at < cells.len() {
            cells.remove(at);
        }
    }

    let widened = if add { columns + 1 } else { columns - 1 };
    let (Some(first), Some(last)) = (attr(&cell, LINE), attr(&cell, END)) else {
        return;
    };

    let rows_text = table::to_asciidoc(
        &cells,
        &table::decode(&cell.get_attribute(SHAPE).unwrap_or_default()),
        widened,
        table::has_header(&table),
    );

    let edited = source::replace(
        &source.get_untracked(),
        LineRange {
            start: first,
            end: last,
        },
        &rows_text,
    );

    // The attribute sits above the rows, so its line is unmoved by the rewrite.
    let edited = match source::columns_attribute(&source.get_untracked(), block) {
        source::Columns::Widths { line, mut values } if values.len() == columns => {
            if add {
                values.insert(column + 1, "1".to_string());
            } else {
                values.remove(column);
            }

            let attribute = source::text_of(&edited, LineRange::single(line));
            source::replace(
                &edited,
                LineRange::single(line),
                &source::with_columns(&attribute, &values),
            )
        }
        _ => edited,
    };

    source.set(edited);
    rerender(Some(first));
}

/// What an image block points at, and how it is described.
pub fn image_of(document: &Document, line: usize) -> Option<(String, String)> {
    let block = content_of(document)?
        .query_selector(&format!("[{IMAGE}][{LINE}=\"{line}\"]"))
        .ok()??;
    Some((
        block.get_attribute(IMAGE)?,
        block.get_attribute(IMAGE_ALT).unwrap_or_default(),
    ))
}

pub(crate) type ImagePlacement = (usize, usize, &'static str);

/// Reads the current block range, even if typing changed it since focusin.
pub fn image_insertion_point(
    document: &Document,
    src: &str,
) -> Option<ImagePlacement> {
    let active = document
        .active_element()?
        .closest(&format!("[{LINE}]"))
        .ok()??;
    image_after(active, src)
}

// Drag events do not move keyboard focus. Resolve the actual hit, including
// the space between two blocks, while the file is still on the clipboard.
fn image_drop_point(
    content: &Element,
    ev: &web_sys::DragEvent,
    src: &str,
) -> Result<Option<ImagePlacement>, &'static str> {
    let unavailable = "Drop the image on an editable paragraph, heading or list in this document.";
    if let Some(block) = editable_target(ev.as_ref()) {
        return image_after(block, src).map(Some).ok_or(unavailable);
    }
    let y = f64::from(ev.client_y());
    if content.last_element_child().is_none_or(|last| y > last.get_bounding_client_rect().bottom()) {
        return Ok(None);
    }
    let node: Node = ev.target().ok_or(unavailable)?.unchecked_into();
    let target: Element = if node.node_type() == Node::ELEMENT_NODE {
        node.unchecked_into()
    } else {
        node.parent_element().ok_or(unavailable)?
    };
    if target.closest("[data-owned-line], [data-included-text], #toc, .toc")
        .ok().flatten().is_some() {
        return Err(unavailable);
    }
    let blocks = select(content, &format!("[{LINE}]"));
    let block = blocks.into_iter().rev().find(|block| {
        let rect = block.get_bounding_client_rect();
        rect.height() > 0.0 && rect.top() <= y
    }).ok_or(unavailable)?;
    image_after(block, src).map(Some).ok_or(unavailable)
}

fn image_after(active: Element, src: &str) -> Option<ImagePlacement> {
    let line = attr(&active, LINE)?;
    let end = attr(&active, END).unwrap_or(line);
    if kind_of(&active) == Kind::Heading(1) {
        let parsed = asciidoc_html5::load_with(src, &crate::render::preview_options());
        let locations = crate::render::SourceLocations::new(&parsed, src);
        if let Some(header) = locations.range(parsed.header().span())
            && (header.start..=header.end).contains(&line)
        {
            return Some((line, header.end, "After the document header"));
        }
    }
    let containers = "div.ulist, div.olist, div.dlist, div.hdlist, div.qlist, table.tableblock, div.quoteblock, div.verseblock, div.admonitionblock, div.exampleblock, div.sidebarblock, div.openblock, div.listingblock, div.literalblock";
    let mut outer = active.closest(containers).ok()?;
    while let Some(parent) = outer
        .as_ref()
        .and_then(|element| element.parent_element())
        .and_then(|parent| parent.closest(containers).ok().flatten())
    {
        outer = Some(parent);
    }
    if outer.is_none() && kind_of(&active) == Kind::Title {
        outer = active.parent_element();
    }
    if let Some(outer) = outer {
        let label = match outer.class_name().split_whitespace().next()? {
            "ulist" => "After the bulleted list",
            "olist" => "After the numbered list",
            "dlist" | "hdlist" | "qlist" => "After the description list",
            "tableblock" => "After the table",
            "quoteblock" => "After the quote",
            _ => "After the containing block",
        };
        // A live list's editing host has current coordinates after Enter.
        if is_list(&active) && active.parent_element().as_ref() == Some(&outer) {
            return Some((line, end, label));
        }
        let start = line_of(&outer)?;
        let parsed = asciidoc_html5::load_with(src, &crate::render::preview_options());
        let locations = crate::render::SourceLocations::new(&parsed, src);
        let range = parsed.descendant_blocks().find_map(|block| {
            let range = locations.range(block.span())?;
            (range.start == start && range.end >= end).then_some(range)
        })?;
        return Some((range.start, range.end, label));
    }
    let label = match kind_of(&active) {
        Kind::Heading(_) => "After the heading",
        Kind::Image => "After the image",
        Kind::Media { .. } => "After the media block",
        _ => "After the paragraph",
    };
    Some((line, end, label))
}

/// Points an image block at something else, or describes it differently.
pub fn update_image<R>(
    source: RwSignal<String>,
    line: usize,
    target: &str,
    alt: &str,
    rerender: &R,
) -> Option<()>
where
    R: Fn(Option<usize>),
{
    let range = LineRange::single(line);
    let old = source.get_untracked();
    let replacement = source::update_image_macro(&source::text_of(&old, range), target, alt)?;
    source.set(source::replace(&old, range, &replacement));

    rerender(Some(line));
    Some(())
}

/// Wraps the focused block in a delimited block, or takes the wrapping away.
///
/// Wrapping an already-wrapped block swaps one for the other rather than
/// nesting: a paragraph that reads as a quote is not also a listing.
pub fn set_wrapper<R>(
    document: &Document,
    source: RwSignal<String>,
    style: Option<&str>,
    rerender: &R,
) -> Option<()>
where
    R: Fn(Option<usize>),
{
    let block = focused(document).filter(|block| !block.has_attribute(LIST_PREFIX))?;
    let src = source.get_untracked();
    let start = attr(&block, LINE)?;

    if let Some(wrapper) = block
        .closest("div.quoteblock, div.verseblock, div.listingblock, div.literalblock")
        .ok()?
    {
        let (updated, focus) = source::edit_wrapper(&src, line_of(&wrapper)?, start, style)?;
        source.set(updated);
        rerender(Some(focus));
    } else {
        let range = LineRange {
            start,
            end: attr(&block, END)?,
        };
        let replacement = source::as_wrapped(&serialize(&block), style?);
        source.set(source::replace(&src, range, &replacement));
        rerender(Some(start + 2));
    }
    Some(())
}

/// Adds a block of its own below the block ending at `after`, or at the end of
/// the document when there is none.
///
/// The caller says where rather than the focus, which by the time a panel has
/// been filled in has moved out of the document entirely.
pub fn insert_block_below<R>(
    source: RwSignal<String>,
    after: Option<usize>,
    text: &str,
    rerender: &R,
) where
    R: Fn(Option<usize>),
{
    // Past the block and the blank line that closes it.
    let below = after.map_or(usize::MAX, |end| end + 2);

    source.set(source::insert_block(&source.get_untracked(), below, text));
    rerender(None);
}

/// Marks the block a new one would go below, and clears any earlier mark.
pub fn mark_insertion_point(document: &Document, line: Option<usize>) -> Option<()> {
    let content = content_of(document)?;

    for marked in select(&content, &format!("[{INSERT}]")) {
        let _ = marked.remove_attribute(INSERT);
    }

    let target = line?;
    let block = content
        .query_selector(&format!("[{LINE}=\"{target}\"]"))
        .ok()?
        .and_then(|block| {
            if is_list(&block) || block.has_attribute(TITLE) {
                block.parent_element()
            } else {
                Some(block)
            }
        })
        .or_else(|| {
            content
                .query_selector(&format!("[data-source-line=\"{target}\"]"))
                .ok()
                .flatten()
        })?;

    block.set_attribute(INSERT, "true").ok()
}

/// The whole table a cell belongs to, written out as rows.
fn table_of(cell: &Element) -> Option<String> {
    let shape = cell.get_attribute(SHAPE)?;
    let table = cell.closest("table").ok()??;

    Some(table::to_asciidoc(
        &table::cells_from_dom(&table),
        &table::decode(&shape),
        table::columns(&table),
        table::has_header(&table),
    ))
}

/// Whether the block is a list, whose items the browser manages itself.
fn is_list(element: &Element) -> bool {
    matches!(
        element.tag_name().to_ascii_uppercase().as_str(),
        "UL" | "OL"
    )
}

/// Writes an edited block back into the source.
///
/// Blocks below it move when the edit changes how many lines the block
/// occupies, so their recorded numbers are shifted to keep them addressable
/// without a re-render.
pub fn sync_block(block: &Element, content: &Element, source: RwSignal<String>) {
    if let Some(snapshot) = block.get_attribute(DESCRIPTION_TERM_SNAPSHOT) {
        sync_description_term(block, content, source, &snapshot);
        return;
    }
    if let Some(kind) = block.get_attribute(CONDITIONAL_SEGMENT) {
        let Some(line) = attr(block, LINE) else {
            return;
        };
        let previous = source.get_untracked();
        let range = LineRange::single(line);
        let raw = source::text_of(&previous, range);
        if let Some(edited) =
            prose::conditional_line_source(&raw, &serialize(block), kind == "guarded")
        {
            let _ = block.set_attribute(CONDITIONAL_SNAPSHOT, &block.inner_html());
            source.set(source::replace(&previous, range, &edited));
        } else if let Some(snapshot) = block.get_attribute(CONDITIONAL_SNAPSHOT) {
            block.set_inner_html(&snapshot);
            if block.is_connected() && let Some(document) = block.owner_document() {
                focus_end(&document, block);
            }
        }
        return;
    }
    if let Some(payload_line) = attr(block, CELL_TEXT_LINE) {
        if let Some((table_line, row, cell)) = table_cell_position(block) {
            let previous = source.get_untracked();
            let text = projected_cell_source(block);
            let edit = if block.has_attribute(CELL_PARAGRAPH) {
                crate::table_structure::replace_nested_paragraph(
                    &previous,
                    table_line,
                    row,
                    cell,
                    payload_line,
                    &text,
                )
            } else {
                crate::table_structure::replace_cell_text(&previous, table_line, row, cell, &text)
            };
            match edit {
                Ok(edited) => {
                    shift_lines_below(
                        content,
                        payload_line,
                        edited.lines().count(),
                        previous.lines().count(),
                    );
                    let _ = block.set_attribute(CELL_SNAPSHOT, &block.inner_html());
                    let _ = block.remove_attribute("title");
                    source.set(edited);
                }
                Err(message) => {
                    if let Some(snapshot) = block.get_attribute(CELL_SNAPSHOT) {
                        block.set_inner_html(&snapshot);
                    }
                    let _ = block.set_attribute("title", &message);
                }
            }
        }
        return;
    }
    if block.has_attribute(SHAPE) {
        if let Some(table) = table_of_cell(block)
            && let (Some(start), Some(end)) = (attr(block, LINE), attr(block, END))
            && let Some(edited) = source.with_untracked(|src| {
                let mut lines = src.split_inclusive('\n');
                let from = lines
                    .by_ref()
                    .take(start.checked_sub(1)?)
                    .map(str::len)
                    .sum::<usize>();
                let until = from
                    + lines
                        .take(end.checked_sub(start)? + 1)
                        .map(str::len)
                        .sum::<usize>();
                let rows = src.get(from..until)?;
                let updated = table::preserve_cell_source(rows, &table::cells_from_dom(&table))?;
                let mut edited = src.to_owned();
                edited.replace_range(from..until, &updated);
                Some(edited)
            })
        {
            source.set(edited);
        }
        return;
    }
    write_block(block, content, source, &serialize(block));
}

fn sync_description_term(
    term: &Element,
    content: &Element,
    source: RwSignal<String>,
    snapshot: &str,
) {
    let Some(line) = attr(term, LINE) else { return };
    let current = source.get_untracked();
    let Ok(edit) = crate::list_edit::update_description_term(&current, line, &serialize(term))
    else {
        term.set_inner_html(snapshot);
        if term.is_connected() && let Some(document) = term.owner_document() {
            focus_end(&document, term);
        }
        return;
    };
    let _ = term.set_attribute(DESCRIPTION_TERM_SNAPSHOT, &term.inner_html());
    if current == edit.source {
        return;
    }
    // Both hosts may share one line. The definition must serialize with the
    // edited term even if focus moves straight between them without a render.
    let old_line = source::text_of(&current, LineRange::single(line));
    let new_line = source::text_of(&edit.source, LineRange::single(line));
    for definition in select(
        content,
        &format!("[{DESCRIPTION_DEFINITION}][{LINE}=\"{line}\"]"),
    ) {
        if let Some(prefix) = definition.get_attribute(LIST_PREFIX)
            && let Some(suffix) = old_line.strip_prefix(&prefix)
            && let Some(updated) = new_line.strip_suffix(suffix)
        {
            let _ = definition.set_attribute(LIST_PREFIX, updated);
        }
    }
    source.set(edit.source);
}

/// Writes `written` back as the block's source, in whatever shape its kind
/// takes: a title's leading dot, a heading's `=`, an admonition's label.
fn write_block(block: &Element, content: &Element, source: RwSignal<String>, written: &str) {
    let Some(start) = attr(block, LINE) else {
        return;
    };
    let text = if let Some((root, paragraph)) = markdown_quote_ranges(block) {
        let Some(edited) = source.with_untracked(|current| {
            prose::markdown_paragraph_source(current, root, paragraph, written)
        }) else {
            restore_quote_snapshot(block);
            return;
        };
        let _ = block.set_attribute(QUOTED_SNAPSHOT, &block.inner_html());
        edited
    } else {
        source.with_untracked(|current| serialized_block_source(block, current, start, written))
    };

    if block.has_attribute(QUOTED_SUFFIX)
        && let Some(end) = attr(block, END)
    {
        let credit =
            source.with_untracked(|current| source::text_of(current, LineRange::single(end + 1)));
        if !prose::valid_quoted_body(&text, &credit, written) {
            restore_quote_snapshot(block);
            return;
        }
        let _ = block.set_attribute(QUOTED_SNAPSHOT, &block.inner_html());
    }

    let added = text.split('\n').count();
    let previous = source.get_untracked();
    let (mut edited, removed) = match attr(block, END) {
        Some(end) => {
            let range = LineRange { start, end };
            (source::replace(&previous, range, &text), range.line_count())
        }
        // A block created by pressing Enter has no source of its own until
        // now; it takes one, plus the blank line that separates it.
        None => (source::insert_block(&previous, start, &text), 0),
    };

    if block.has_attribute(HEADING_IMPLICIT_ANCHOR)
        && let Some(id) = block
            .get_attribute("id")
            .filter(|id| crate::toc::can_pin_id(id))
        && content
            .query_selector(&format!(r##"a[href="#{id}"]:not(#toc a)"##))
            .ok()
            .flatten()
            .is_some()
        && let Some((revised, suffix)) =
            crate::section_edit::keep_heading_destination(&previous, &edited, start, &id)
    {
        edited = revised;
        let _ = block.set_attribute(HEADING_SUFFIX, &suffix);
        let _ = block.remove_attribute(HEADING_IMPLICIT_ANCHOR);
    }

    let separator = usize::from(attr(block, END).is_none());
    let _ = block.set_attribute(END, &(start + added - 1).to_string());
    if added != removed && block.has_attribute(MARKDOWN_QUOTE) {
        shift_markdown_quote_neighbors(block, start, added, removed);
    }
    shift_lines_below(content, start, added + separator, removed);

    if kind_of(block) == Kind::Verbatim {
        crate::verbatim_edit::refresh_code_numbers(block, &text);
    }
    source.set(edited);
}

fn restore_quote_snapshot(block: &Element) {
    if let Some(snapshot) = block.get_attribute(QUOTED_SNAPSHOT) {
        block.set_inner_html(&snapshot);
        if block.is_connected() && let Some(document) = block.owner_document() {
            focus_end(&document, block);
        }
    }
}

fn markdown_quote_ranges(block: &Element) -> Option<(LineRange, LineRange)> {
    let (before, after) = markdown_quote_offsets(block)?;
    let paragraph = LineRange {
        start: attr(block, LINE)?,
        end: attr(block, END)?,
    };
    Some((
        LineRange {
            start: paragraph.start.checked_sub(before)?,
            end: paragraph.end.checked_add(after)?,
        },
        paragraph,
    ))
}

fn markdown_quote_offsets(block: &Element) -> Option<(usize, usize)> {
    let neighbors = block.get_attribute(MARKDOWN_QUOTE)?;
    let (before, after) = neighbors.split_once(':')?;
    Some((before.parse().ok()?, after.parse().ok()?))
}

fn shift_markdown_quote_neighbors(block: &Element, start: usize, added: usize, removed: usize) {
    let Ok(Some(quote)) = block.closest("[data-preview-markdown-quote]") else {
        return;
    };
    for neighbor in select(&quote, &format!("[{MARKDOWN_QUOTE}]")) {
        let (Some(line), Some((mut before, mut after))) =
            (attr(&neighbor, LINE), markdown_quote_offsets(&neighbor))
        else {
            continue;
        };
        let offset = match line.cmp(&start) {
            std::cmp::Ordering::Less => &mut after,
            std::cmp::Ordering::Greater => &mut before,
            std::cmp::Ordering::Equal => continue,
        };
        if let Some(new) = (*offset + added).checked_sub(removed) {
            *offset = new;
            let _ = neighbor.set_attribute(MARKDOWN_QUOTE, &format!("{before}:{after}"));
        }
    }
}

fn serialized_block_source(block: &Element, current: &str, start: usize, written: &str) -> String {
    if let Some((root, paragraph)) = markdown_quote_ranges(block) {
        return prose::markdown_paragraph_source(current, root, paragraph, written)
            .unwrap_or_else(|| source::text_of(current, paragraph));
    }
    if let Some(suffix) = block.get_attribute(QUOTED_SUFFIX) {
        return format!("\"{written}{suffix}");
    }
    if let Some(kind) = block.get_attribute(CONDITIONAL_SEGMENT) {
        let authored = source::text_of(current, LineRange::single(start));
        return prose::conditional_line_source(&authored, written, kind == "guarded")
            .unwrap_or(authored);
    }
    match kind_of(block) {
        Kind::Title => {
            let written = written.to_string();
            // Drop the generated prefix again. If the caret wandered into it
            // there is nothing to strip, and what the user typed is used whole.
            let prefix = block.get_attribute(PREFIX).unwrap_or_default();
            source::as_title(written.strip_prefix(&prefix).unwrap_or(&written))
        }
        Kind::Heading(level) => match (
            block.get_attribute(HEADING_PREFIX),
            block.get_attribute(HEADING_SUFFIX),
        ) {
            (Some(prefix), Some(suffix)) => {
                format!(
                    "{prefix}{}{suffix}",
                    written.replace('\n', " ").trim_start()
                )
            }
            _ => source::as_block(written, Some(level)),
        },
        Kind::Attribution(style) => {
            let prefix = block.get_attribute(PREFIX).unwrap_or_default();
            source::replace_attribution(
                &source::text_of(current, LineRange::single(start)),
                style,
                written.strip_prefix(&prefix).unwrap_or(written),
            )
        }
        // The label is part of the source line but not of what is rendered,
        // and a title of its own occupies the line above.
        Kind::Admonition(_) => admonition_source(block, written),
        Kind::ListItemText => format!(
            "{}{}{}",
            block.get_attribute(LIST_PREFIX).unwrap_or_default(),
            written,
            block.get_attribute(LIST_SUFFIX).unwrap_or_default(),
        ),
        Kind::Body
            if (block.tag_name() == "P"
                && block.parent_element().is_some_and(|parent| parent.class_list().contains("paragraph")))
                || block.has_attribute(EXAMPLE_TEXT) =>
        {
            if let Some(end) = attr(block, END) {
                let authored = source::text_of(current, LineRange { start, end });
                preserve_paragraph_padding(&authored, written)
            } else {
                written.to_owned()
            }
        }
        _ => written.to_string(),
    }
}

fn preserve_paragraph_padding(authored: &str, written: &str) -> String {
    if authored.matches('\n').count() != written.matches('\n').count() {
        return written.to_owned();
    }
    authored.split('\n').zip(written.split('\n')).map(|(line, edited)| {
        let visible = line.trim_end_matches([' ', '\t']);
        if edited.is_empty() || edited.ends_with([' ', '\t']) || visible.ends_with(" +") || edited.ends_with(" +") {
            edited.to_owned()
        } else {
            // The browser collapses terminal padding in ordinary prose. When
            // the physical lines still align, carry it from the previous source.
            format!("{edited}{}", &line[visible.len()..])
        }
    }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
#[test]
fn ordinary_paragraph_keeps_hidden_terminal_padding_across_edits() {
    let first = preserve_paragraph_padding("Original.  \t", "First edit.");
    assert_eq!(first, "First edit.  \t");
    let second = preserve_paragraph_padding(&first, "Second edit.");
    assert_eq!(second, "Second edit.  \t");
    assert_eq!(preserve_paragraph_padding(&second, &second), second);
    assert_eq!(preserve_paragraph_padding(&second, ""), "");
    assert_eq!(preserve_paragraph_padding(&second, "a\nb"), "a\nb");
    assert_eq!(preserve_paragraph_padding("Line + \t", "Line"), "Line");
    assert_eq!(
        preserve_paragraph_padding("First.  \nLast.\t ", "Revised.\nLast."),
        "Revised.  \nLast.\t "
    );
}

fn admonition_source(block: &Element, written: &str) -> String {
    let text = format!(
        "{}{}",
        block.get_attribute(LEAD).unwrap_or_default(),
        written
    );
    match block_title_in(block) {
        Some(title) => format!(
            "{}\n{text}",
            source::as_title(&title.text_content().unwrap_or_default())
        ),
        None => text,
    }
}

/// Adjusts the recorded line numbers of the blocks after `start`.
fn shift_lines_below(content: &Element, start: usize, added: usize, removed: usize) {
    if added == removed {
        return;
    }

    for block in select(
        content,
        &format!(
            "[{LINE}], [data-source-line], [data-edit-description-term], [data-edit-description-layout], [data-edit-include]"
        ),
    ) {
        let follows_edit = attr(&block, LINE).is_some_and(|line| line > start);
        for attribute in [
            LINE,
            END,
            "data-source-line",
            CELL_TEXT_LINE,
            "data-edit-description-term",
            "data-edit-description-layout",
            "data-edit-include",
        ] {
            if attribute == END && !follows_edit {
                continue;
            }
            if let Some(line) = attr(&block, attribute)
                && line > start
                && let Some(moved) = (line + added).checked_sub(removed)
            {
                let _ = block.set_attribute(attribute, &moved.to_string());
            }
        }
    }
}

/// What the editing surface calls back into.
pub struct Hooks<R, T, F, E, C> {
    /// Re-renders the document and, given a line, puts the caret at the start
    /// of the block that came from it.
    pub rerender: R,
    /// Source last installed in the iframe, before any direct DOM editing.
    pub rendered_source: StoredValue<String>,
    /// Commits pending typing when the writer moves to a different editing host.
    pub settle_editing_block: Callback<Option<usize>>,
    /// Steps through the document's own history: forwards, or back.
    pub travel: T,
    /// Takes the files that arrived by paste or drop.
    pub on_files: F,
    /// Whether any file is taken. Otherwise only the first picture is, which
    /// is all that embedding in the document can sensibly hold.
    pub any_file: bool,
    /// Whether the document is being edited rather than read, which is the
    /// difference between rich text and source mode.
    pub editable: E,
    /// Commits a source-based clipboard insertion as one history entry.
    pub commit_structure: C,
    /// Shows feedback for a document action that needs the writer's attention.
    pub notice: RwSignal<Option<String>>,
    pub table_range: RwSignal<Option<crate::table_structure::TableRange>>,
}

/// Wires up editing on the preview document.
///
/// `rerender` re-renders the document and, given a line, puts the caret at the
/// start of the block that came from it.
pub fn attach<R, T, F, E, C>(
    document: &Document,
    content: Element,
    source: RwSignal<String>,
    editing: RwSignal<Option<Block>>,
    hooks: Hooks<R, T, F, E, C>,
) where
    R: Fn(Option<usize>) + Clone + 'static,
    T: Fn(bool) + 'static,
    F: Fn(Vec<web_sys::File>, Option<ImagePlacement>) + Clone + 'static,
    E: Fn() -> bool + 'static,
    C: Fn(String, String, Option<usize>, Option<usize>) + 'static,
{
    let Hooks {
        rerender,
        rendered_source,
        settle_editing_block,
        travel,
        on_files,
        any_file,
        editable,
        commit_structure,
        notice,
        table_range,
    } = hooks;
    let commit_structure = Rc::new(commit_structure);
    let commit_cut = Rc::clone(&commit_structure);

    let on_before_input = {
        let document = document.clone();
        let content = content.clone();
        move |event: InputEvent| {
            if !event.cancelable()
                || event.default_prevented()
                || event.is_composing()
                || event.input_type() != "insertText"
            {
                return;
            }
            if let Some(inserted) = event
                .data()
                .filter(|text| !text.is_empty() && !text.contains(['\n', '\r']))
                && let Some(host) = editable_target(event.as_ref())
                    .filter(|host| host.get_attribute("contenteditable").as_deref() == Some("true"))
                && let Some(selection) = document.get_selection().ok().flatten()
                && let Some(text) = selected_inline_text_beside_atom(&selection, &host)
                && let Ok(caret) = u32::try_from(inserted.encode_utf16().count())
            {
                // Chromium can split an inline mark while replacing the
                // entire text node beside a noneditable token. Keep the
                // replacement within the original source-backed mark.
                event.prevent_default();
                text.set_node_value(Some(&inserted));
                let _ = selection.collapse_with_offset(Some(&text), caret);
                sync_block(&host, &content, source);
            }
        }
    };

    let on_input = {
        let document = document.clone();
        let content = content.clone();
        let commit_structure = Rc::clone(&commit_structure);
        let rerender = rerender.clone();
        move |ev: Event| {
            if let Some(checkbox) = task_checkbox_control(&ev) {
                sync_task_checkbox(&document, &checkbox, source, commit_structure.as_ref());
            } else if let Some(block) = editable_target(&ev) {
                if block.has_attribute(DRAFT_EXIT) {
                    if ev.unchecked_ref::<InputEvent>().is_composing() {
                        return;
                    }
                    let text = serialize(&block);
                    if !text.is_empty() && let Some(line) = attr(&block, LINE) {
                        let current = source.get_untracked();
                        let extra = line > 1 && current.lines().nth(line - 2)
                            .is_some_and(|last| !last.trim().is_empty());
                        let target = line + usize::from(extra);
                        source.set(source::insert_block(&current, line, &text));
                        rerender(Some(target));
                        if let Some(editor) = block_at(&document, target) {
                            focus_end(&document, &editor);
                        }
                    }
                } else if block.has_attribute(DRAFT_ITEM) {
                    if ev.unchecked_ref::<InputEvent>().is_composing() {
                        return;
                    }
                    let text = inline::block_text(&inline::from_node(&block));
                    if text.is_empty() {
                        return;
                    }
                    if let Some((selection, after)) = draft_neighbor(&block) {
                        let current = source.get_untracked();
                        match crate::list_edit::draft_item(&current, &selection, after, &text) {
                            Ok(edit) => {
                                notice.set(None);
                                source.set(edit.source);
                                rerender(edit.focus_line);
                                if let Some(target) = edit.selection {
                                    focus_list_item(&document, &target);
                                }
                            }
                            Err(error) => notice.set(Some(error)),
                        }
                    }
                } else if let Some(start) = attr(&block, PENDING_EXAMPLE_START) {
                    // This input belongs to the canvas iframe's JavaScript realm.
                    if ev.unchecked_ref::<InputEvent>().is_composing() {
                        return;
                    }
                    if let Some(end) = attr(&block, PENDING_EXAMPLE_END) {
                        let text = serialize(&block);
                        if text.is_empty() {
                            return;
                        }
                        let current = source.get_untracked();
                        use crate::block_properties::ExampleTextChange;
                        let change = if attr(&block, LINE) == Some(start) {
                            ExampleTextChange::Prepend(&text)
                        } else {
                            ExampleTextChange::Append(&text)
                        };
                        if let Some((edited, next)) = crate::block_properties::edit_example_text(
                            &current, LineRange { start, end }, change,
                        ) {
                            notice.set(None);
                            // Keep the new paragraph and the first burst of typing
                            // in the same normal text history entry.
                            source.set(edited);
                            rerender(Some(next));
                            if let Some(host) = document.active_element()
                                .filter(|host| attr(host, LINE) == Some(next))
                            {
                                focus_end(&document, &host);
                            }
                        } else {
                            notice.set(Some("This text could not be added as a paragraph inside the example.".into()));
                        }
                    }
                } else {
                    sync_block(&block, &content, source);
                }
            }
        }
    };

    let navigating_link = StoredValue::new_local(None::<Element>);
    let focused_host = StoredValue::new_local(None::<Element>);
    let on_focus_in = move |ev: Event| {
        let block = editable_target(&ev);
        let previous = focused_host.get_value();
        if previous != block {
            focused_host.set_value(block.clone());
            if let Some(previous) = previous
                && (previous.is_connected() || (!previous.has_attribute(PENDING_EXAMPLE_START)
                    && !previous.has_attribute(DRAFT_ITEM) && !previous.has_attribute(DRAFT_EXIT)))
            {
                if (previous.has_attribute(DRAFT_ITEM) || previous.has_attribute(DRAFT_EXIT))
                    && !list::has_label(&previous)
                    && let Some(item) = previous.parent_element()
                {
                    item.remove();
                }
                settle_editing_block.run(attr(&previous, LINE));
            }
        }
        if block.is_some()
            && let Some(anchor) = ev
                .target()
                .map(JsCast::unchecked_into::<Node>)
                .filter(|node| node.node_type() == Node::ELEMENT_NODE)
                .map(JsCast::unchecked_into::<Element>)
                .filter(|element| {
                    element.tag_name() == "A"
                        && element.has_attribute("href")
                        && !element.has_attribute("contenteditable")
                })
        {
            // While keyboard focus is on a link, keep Chromium from moving it
            // to the containing text editor before dispatching Enter.
            if anchor.set_attribute("contenteditable", "false").is_ok() {
                navigating_link.set_value(Some(anchor));
            }
        }
        editing.set(block.and_then(|block| {
            Some(Block {
                line: attr(&block, LINE)?,
                inside: enclosing_style(&block),
                end: attr(&block, END).or_else(|| attr(&block, LINE))?,
                kind: kind_of(&block),
                title_line: title_line_of(&block),
            })
        }));
    };

    let on_focus_out = {
        let document = document.clone();
        let rerender = rerender.clone();
        move |_: Event| {
            if let Some(anchor) = navigating_link.try_update_value(Option::take).flatten() {
                let _ = anchor.remove_attribute("contenteditable");
            }
            // Read the new focus *after* the browser has moved it. Moving
            // between two blocks must not re-render, or the click that caused
            // the move would land on a replaced DOM.
            let document = document.clone();
            let rerender = rerender.clone();
            set_timeout(
                move || {
                    let still_editing = document.active_element().is_some_and(|active| {
                        active.has_attribute(LINE)
                            || active.has_attribute("data-included-text")
                            || active.has_attribute(TOC_TITLE)
                            || active.has_attribute(TASK_CHECKBOX)
                            || active.has_attribute(crate::include_edit::compose::INCLUDED_TASK)
                            || link_controls::has_focus(&active)
                    });

                    // A panel takes focus while pointing at something in the
                    // document; re-rendering now would replace what it points
                    // at.
                    let held = document.body().is_some_and(|body| body.has_attribute(HELD));

                    // Keep the selection for formatting and selection commands.
                    // File actions (including PDF preview) must settle the draft
                    // so the displayed document matches the published source.
                    let tool_focused = web_sys::window()
                        .and_then(|window| window.document())
                        .and_then(|host| host.active_element())
                        .filter(|active| {
                            active.has_attribute(TABLE_RANGE_CONTROL)
                                || active.closest(".command-row, .selection-dock").ok().flatten().is_some()
                        })
                        .and_then(|active| active.closest(".asciidoc-editor").ok().flatten())
                        .and_then(|host| host.query_selector(".preview iframe").ok().flatten())
                        .and_then(|frame| frame.unchecked_into::<web_sys::HtmlIFrameElement>().content_document())
                        .is_some_and(|canvas| canvas == document);
                    if !still_editing && !held && !tool_focused {
                        editing.set(None);
                        if !source.with_untracked(|current| {
                            rendered_source.with_value(|rendered| rendered == current)
                        }) {
                            rerender(None);
                        } else if let Some(content) = content_of(&document) {
                            for pending in select(&content, &format!("[{PENDING}]")) {
                                pending.remove();
                            }
                        }
                    }
                },
                std::time::Duration::ZERO,
            );
        }
    };

    let on_key_down = {
        let document = document.clone();
        let content = content.clone();
        let commit_structure = Rc::clone(&commit_structure);
        move |ev: KeyboardEvent| {
            if let Some(anchor) = document
                .active_element()
                .filter(|active| active.tag_name() == "A" && active.has_attribute("href"))
            {
                // Chromium does not activate a focused anchor inside an
                // editing host on Enter. Use the same click path as the mouse.
                if ev.key() == "Enter"
                    && !ev.is_composing()
                    && !ev.default_prevented()
                    && !ev.alt_key()
                    && !ev.ctrl_key()
                    && !ev.meta_key()
                    && !ev.shift_key()
                    && editable_target(ev.as_ref()).is_some()
                {
                    ev.prevent_default();
                    anchor.unchecked_ref::<web_sys::HtmlElement>().click();
                }
                return;
            }
            let Some(block) = editable_target(ev.as_ref()) else {
                return;
            };
            if !ev.is_composing()
                && let Some(selected) = table_range.get_untracked()
            {
                let key = ev.key();
                if (ev.ctrl_key() || ev.meta_key())
                    && !ev.alt_key()
                    && !ev.shift_key()
                    && matches!(key.as_str(), "c" | "x" | "v")
                {
                    return;
                }
                if key == "Escape" {
                    ev.prevent_default();
                    clear_table_range(&content, table_range);
                    return;
                }
                let action = match key.as_str() {
                    "Enter" => Some(crate::table_structure::TableRangeAction::Merge),
                    "Backspace" | "Delete" => Some(crate::table_structure::TableRangeAction::Clear),
                    _ => None,
                };
                if selected.anchor != selected.end
                    && !ev.shift_key()
                    && !ev.alt_key()
                    && !ev.ctrl_key()
                    && !ev.meta_key()
                    && let Some(action) = action
                {
                    ev.prevent_default();
                    edit_selected_table_cells(
                        &document,
                        source,
                        selected,
                        action,
                        &*commit_structure,
                        notice,
                    );
                    return;
                }
                if ev.shift_key()
                    && !ev.alt_key()
                    && !ev.ctrl_key()
                    && !ev.meta_key()
                    && matches!(
                        key.as_str(),
                        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight"
                    )
                    && table_cell_position(&block).is_some_and(|(line, _, _)| line == selected.line)
                {
                    ev.prevent_default();
                    if let Some(next) = source.with_untracked(|src| {
                        let next = crate::table_structure::step_table_range(src, selected, &key)?;
                        set_table_range(&document, src, next, table_range)?;
                        Some(next)
                    }) {
                        focus_table_selection(&document, next.line, next.end.0, next.end.1);
                    }
                    return;
                }
                if !matches!(key.as_str(), "Shift" | "Alt" | "Control" | "Meta") {
                    clear_table_range(&content, table_range);
                }
            }

            if block.has_attribute(DESCRIPTION_TERM_SNAPSHOT)
                && matches!(ev.key().as_str(), "Enter" | "Escape")
            {
                if !ev.is_composing() && !ev.alt_key() && !ev.ctrl_key() && !ev.meta_key() {
                    ev.prevent_default();
                    let _ = block.unchecked_ref::<web_sys::HtmlElement>().blur();
                }
                return;
            }
            if ev.key() == "Enter" && block.has_attribute(CONDITIONAL_SEGMENT) && !ev.is_composing()
            {
                ev.prevent_default();
                return;
            }
            if ev.key() == "Enter" && block.has_attribute(MARKDOWN_QUOTE) {
                if ev.is_composing() {
                    return;
                }
                ev.prevent_default();
                if !ev.alt_key()
                    && !ev.ctrl_key()
                    && !ev.meta_key()
                    && insert_authored_line_break(&document, &block).is_some()
                {
                    sync_block(&block, &content, source);
                }
                return;
            }
            if block.has_attribute(MARKDOWN_QUOTE)
                && matches!(ev.key().as_str(), "Backspace" | "Delete")
                && !ev.alt_key()
                && !ev.ctrl_key()
                && !ev.meta_key()
                && !ev.is_composing()
                && join_markdown_quote_break(&document, &block, ev.key() == "Delete").is_some()
            {
                ev.prevent_default();
                sync_block(&block, &content, source);
                return;
            }
            if task_checkbox_control(ev.as_ref()).is_some()
                && !((ev.ctrl_key() || ev.meta_key()) && ev.key().eq_ignore_ascii_case("z"))
            {
                return;
            }

            if ev.shift_key()
                && !ev.alt_key()
                && !ev.ctrl_key()
                && !ev.meta_key()
                && !ev.is_composing()
                && let Some(forward) = match ev.key().as_str() {
                    "ArrowLeft" => Some((false, false)),
                    "ArrowRight" => Some((true, false)),
                    "ArrowUp" => Some((false, true)),
                    "ArrowDown" => Some((true, true)),
                    _ => None,
                }
                && extend_selection_at_block_edge(&document, &content, forward.0, forward.1)
                    .is_some()
            {
                ev.prevent_default();
                return;
            }

            if block.has_attribute(STRUCTURAL_CELL)
                && !ev.alt_key()
                && !ev.ctrl_key()
                && !ev.meta_key()
                && !ev.is_composing()
            {
                let moved = match ev.key().as_str() {
                    "Enter"
                        if ev.shift_key()
                            && (block.has_attribute(QUOTED_DATA_CELL)
                                || block.has_attribute(DSV_INLINE_BREAK_CELL)) =>
                    {
                        ev.prevent_default();
                        if let Err(message) =
                            insert_data_table_break(&document, &block, source, &*commit_structure)
                        {
                            notice.set(Some(message));
                        }
                        return;
                    }
                    "Backspace" | "Delete"
                        if !ev.shift_key()
                            && (block.has_attribute(QUOTED_DATA_CELL)
                                || block.has_attribute(DSV_INLINE_BREAK_CELL)) =>
                    {
                        match join_data_table_break(
                            &document,
                            &block,
                            source,
                            &*commit_structure,
                            ev.key() == "Delete",
                        ) {
                            Ok(false) => false,
                            Ok(true) => true,
                            Err(message) => {
                                notice.set(Some(message));
                                true
                            }
                        }
                    }
                    "Enter" if !ev.shift_key() && block.has_attribute(CELL_LIST_ITEM) => {
                        if ev.is_composing() {
                            return;
                        }
                        ev.prevent_default();
                        if !ev.alt_key() && !ev.ctrl_key() && !ev.meta_key()
                            && let Err(message) = split_data_table_list_item(
                                &document, &block, source, &*commit_structure,
                            )
                        {
                            notice.set(Some(message));
                        }
                        return;
                    }
                    "Enter" if !ev.shift_key() && block.has_attribute(CELL_QUOTED_PARAGRAPH) => {
                        ev.prevent_default();
                        notice.set(
                            split_quoted_table_paragraph(&document, &block, source, &*commit_structure).err(),
                        );
                        return;
                    }
                    "Backspace" | "Delete" if !ev.shift_key() && block.has_attribute(CELL_QUOTED_PARAGRAPH) => {
                        match join_quoted_table_paragraphs(
                            &document, &block, source, &*commit_structure, ev.key() == "Delete",
                        ) {
                            Some(result) => {
                                notice.set(result.err());
                                true
                            }
                            None => false,
                        }
                    }
                    "Tab" => {
                        tab_table_cell(&document, &block, ev.shift_key()).is_some()
                            || (!ev.shift_key()
                                && append_table_row(&document, &block, source, &*commit_structure)
                                    .is_some())
                    }
                    "Escape" => escape_table(&document, &content, &block, source).is_some(),
                    _ => false,
                };
                if moved {
                    ev.prevent_default();
                    return;
                }
            }

            if ev.key() == "Enter" && !ev.is_composing() && !ev.shift_key()
                && !ev.alt_key() && !ev.ctrl_key() && !ev.meta_key()
                && (is_list(&block) || block.has_attribute(DRAFT_ITEM))
                && let Some(item) = caret_item(&document)
                && let Some(label) = first_list_paragraph(&item)
                && !list::has_label(&label)
                && leave_empty_item(&document, &item, source).is_some()
            {
                ev.prevent_default();
                return;
            }
            if ev.key() == "Enter" && block.has_attribute(LIST_PREFIX) {
                if ev.is_composing() {
                    return;
                }
                ev.prevent_default();
                if !ev.alt_key() && !ev.ctrl_key() && !ev.meta_key() {
                    if ev.shift_key() {
                        if insert_authored_line_break(&document, &block).is_some() {
                            sync_block(&block, &content, source);
                        }
                    } else {
                        insert_projected_list_item(&document, &block, source, &*commit_structure);
                    }
                }
                return;
            }
            if matches!(ev.key().as_str(), "Backspace" | "Delete")
                && !ev.alt_key() && !ev.ctrl_key() && !ev.meta_key() && !ev.shift_key()
                && !ev.is_composing()
                && let Some(result) = join_prose_at_caret(
                    &document, &block, source, &*commit_structure, ev.key() == "Delete",
                )
            {
                ev.prevent_default();
                notice.set(result.err());
                return;
            }
            if ev.key() == "Enter"
                && (block.has_attribute(BREAK)
                    || (block.has_attribute(STRUCTURAL_CELL) && !block.has_attribute(SHAPE)))
            {
                ev.prevent_default();
                return;
            }
            if ev.key() == "Enter" && !ev.shift_key() {
                if is_list(&block) {
                    // The browser may move a child list with the part it
                    // splits off. Split just the item's text, leaving its
                    // subtree attached. Empty items retain the native exit.
                    let consumed_break = consume_list_break_at_caret(&document).is_some();
                    if let Some(changed_text) = split_list_item(&document) {
                        ev.prevent_default();
                        if changed_text || consumed_break {
                            sync_block(&block, &content, source);
                        }
                    }
                    return;
                }
                // A verbatim block wants the line break itself.
                if block.has_attribute(VERBATIM) {
                    return;
                }

                ev.prevent_default();
                split_block(&document, &content, &block, source, &rerender, notice);
                return;
            }

            // A block is its own editing host, so the arrow keys stop at its
            // edges. Carry them across to the next block, which is the only
            // way out of a list without reaching for the mouse.
            if matches!(ev.key().as_str(), "ArrowDown" | "ArrowUp")
                && !ev.shift_key()
                && !ev.ctrl_key()
                && !ev.meta_key()
            {
                let down = ev.key() == "ArrowDown";
                // A block with no text has no caret to sit at the edge of.
                let leaving =
                    !block.has_attribute("contenteditable") || at_edge(&document, &block, down);

                if leaving && let Some(next) = neighbour(&content, &block, down) {
                    ev.prevent_default();
                    if down {
                        focus(&document, &next);
                    } else {
                        focus_end(&document, &next);
                    }
                    return;
                }
            }

            if ev.key() == "Tab"
                && !ev.is_composing() && !ev.ctrl_key() && !ev.alt_key() && !ev.meta_key()
                && (is_list(&block)
                    || (block.has_attribute(LIST_PREFIX) && selected_list_item(&document).is_some()))
            {
                ev.prevent_default();
                notice.set(reindent_focused(&document, source, ev.shift_key(), &*commit_structure).err());
                return;
            }

            if ev.ctrl_key() || ev.meta_key() {
                // The document's own history, not the browser's: an edit here
                // may have rewritten lines the browser never saw.
                if ev.key().eq_ignore_ascii_case("z") {
                    ev.prevent_default();
                    travel(!ev.shift_key());
                    return;
                }

                let command = match ev.key().to_ascii_lowercase().as_str() {
                    "b" => "bold",
                    "i" => "italic",
                    "e" => "code",
                    _ => return,
                };
                ev.prevent_default();
                format(&document, source, command);
            }
        }
    };

    // Reconstruct external content using supported document constructs.
    let on_paste = {
        let document = document.clone();
        let on_files = on_files.clone();
        move |ev: web_sys::ClipboardEvent| {
            let Some(data) = ev.clipboard_data() else {
                return;
            };

            let block = editable_target(ev.as_ref())
                .filter(|block| block.get_attribute("contenteditable").as_deref() == Some("true"));
            let html = data.get_data("text/html").unwrap_or_default();
            let read_html = || clipboard::formatted(&document, &html);
            let files = files_of(&data, any_file);
            if !files.is_empty() {
                ev.prevent_default();
                if !any_file
                    && matches!(files.as_slice(), [file] if file.type_().starts_with("image/"))
                    && let Some(block) = block.as_ref().filter(|block| {
                        !block.has_attribute(CONDITIONAL_SEGMENT) && !block.has_attribute(VERBATIM)
                    })
                    && let Some(paste) = read_html().filter(clipboard::Paste::has_figure)
                    && let Some((previous, next, line, focus)) =
                        paste_paragraph_fragment(&document, block, source, &paste.block_source())
                {
                    commit_structure(previous, next, Some(line), Some(focus));
                } else {
                    let place = source.with_untracked(|src| image_insertion_point(&document, src));
                    on_files(files, place);
                }
                return;
            }

            let Some(block) = block else {
                return;
            };

            let text = data.get_data("text/plain").unwrap_or_default();
            ev.prevent_default();

            let commands: &HtmlDocument = document.unchecked_ref();
            if block.has_attribute(CONDITIONAL_SEGMENT) && text.contains(['\n', '\r']) {
                let single_line = text.lines().collect::<Vec<_>>().join(" ");
                let _ =
                    commands.exec_command_with_show_ui_and_value("insertText", false, &single_line);
                return;
            }
            if block.has_attribute(VERBATIM) {
                let _ = commands.exec_command_with_show_ui_and_value("insertText", false, &text);
                return;
            }
            if let Some(run) = clipboard::pasted_native_inline(&document, &html) {
                let previous = source.get_untracked();
                if let Some((updated, line)) =
                    paste_native_inline(&document, &block, &previous, &run)
                {
                    notice.set(None);
                    commit_structure(previous, updated, Some(line), Some(line));
                } else {
                    notice.set(Some(run.unavailable_message().into()));
                }
                return;
            }
            let formatted = read_html();
            if let Some((line, row, cell)) = table_cell_position(&block) {
                let range = table_range
                    .get_untracked()
                    .filter(|range| range.line == line && range.anchor != range.end);
                let rich = formatted.as_ref().and_then(clipboard::Paste::table_source);
                let plain = if rich.is_none()
                    && range.is_some()
                    && html.trim().is_empty()
                    && text.contains('\t')
                {
                    match crate::table_import::from_clipboard_tsv(&text) {
                        Ok(data) => Some(data),
                        Err(message) => {
                            notice.set(Some(message));
                            return;
                        }
                    }
                } else {
                    None
                };
                if let Some(clipboard) = rich.or(plain.as_deref()) {
                    let before = source.get_untracked();
                    match crate::table_structure::paste_table_range(
                        &before,
                        (line, row, cell),
                        range,
                        clipboard,
                    ) {
                        Ok((updated, row, cell)) => {
                            notice.set(None);
                            commit_structure(before, updated, Some(line), None);
                            focus_table_selection(&document, line, row, cell);
                        }
                        Err(message) => notice.set(Some(message)),
                    }
                    return;
                }
                if range.is_some() && (!text.is_empty() || !html.is_empty()) {
                    notice.set(Some(
                        "Paste a table or tab-separated spreadsheet data into selected cells."
                            .into(),
                    ));
                    return;
                }
            }
            if formatted.is_none() && text.is_empty() {
                return;
            }
            if let Some(paste) = formatted.as_ref().filter(|paste| paste.has_headings()) {
                let plan = attr(&block, LINE).and_then(|start| {
                    let end = attr(&block, END);
                    if end.is_none() && !block.has_attribute(PENDING) {
                        return None;
                    }
                    source.with_untracked(|current| paste.heading_fragment(current, start, end))
                });
                if let Some(plan) = plan
                    && let Some((previous, next, line, focus)) =
                        paste_paragraph_fragment(&document, &block, source, &plan.fragment)
                    && plan.preserves_structure(&previous, &next, focus)
                {
                    notice.set(None);
                    commit_structure(previous, next, Some(line), Some(focus));
                    return;
                }
                notice.set(Some(
                    "Paste at the end of a section to keep the heading structure.".into(),
                ));
            }
            let inline = formatted.as_ref().and_then(clipboard::Paste::inline_html);
            if inline.is_none() && (formatted.is_some() || text.contains("\n\n")) {
                let fragment = formatted
                    .as_ref()
                    .map(clipboard::Paste::block_source)
                    .unwrap_or_else(|| clipboard::plain_blocks(&text));
                if let Some((previous, next, line, focus)) =
                    paste_paragraph_fragment(&document, &block, source, &fragment)
                {
                    commit_structure(previous, next, Some(line), Some(focus));
                    return;
                }
            }
            let safe_html = inline.unwrap_or_else(|| clipboard::plain_inline_html(&text));
            let _ = commands.exec_command_with_show_ui_and_value("insertHTML", false, &safe_html);
        }
    };

    let on_copy = {
        let document = document.clone();
        move |event: web_sys::ClipboardEvent| {
            if let Some(range) = table_range.get_untracked() {
                event.prevent_default();
                if source
                    .with_untracked(|src| {
                        write_table_range_clipboard(&document, &event, src, range)
                    })
                    .is_none()
                {
                    notice.set(Some(
                        "Choose complete text cells to copy this table range.".into(),
                    ));
                }
                return;
            }
            if let Some(range) = document
                .get_selection()
                .ok()
                .flatten()
                .and_then(|selection| selection.get_range_at(0).ok())
                && let Some(tokens) = touched_native_inlines(&document, &range)
                && complete_native_inline(&range, &tokens).is_some()
            {
                let _ = write_native_inline_clipboard(&document, &event, &range);
                return;
            }
            let Some((range, _, _)) = selection_across_hosts(&document) else {
                return;
            };
            let _ = write_selection_clipboard(&document, &event, &range);
        }
    };

    let on_cut = {
        let document = document.clone();
        move |event: web_sys::ClipboardEvent| {
            const CUT_UNAVAILABLE: &str =
                "Cut is unavailable for this selection. You can still copy it.";
            if let Some(range) = table_range.get_untracked() {
                event.prevent_default();
                let before = source.get_untracked();
                let edit = crate::table_structure::edit_table_range(
                    &before,
                    range,
                    crate::table_structure::TableRangeAction::Clear,
                );
                match edit {
                    Ok((updated, row, cell)) => {
                        if write_table_range_clipboard(&document, &event, &before, range).is_some()
                        {
                            notice.set(None);
                            commit_cut(before, updated, Some(range.line), None);
                            focus_table_selection(&document, range.line, row, cell);
                        } else {
                            notice.set(Some(
                                "Choose complete text cells to cut this table range.".into(),
                            ));
                        }
                    }
                    Err(message) => notice.set(Some(message)),
                }
                return;
            }
            if let Some(range) = document
                .get_selection()
                .ok()
                .flatten()
                .and_then(|selection| selection.get_range_at(0).ok())
                && let Some(tokens) = touched_native_inlines(&document, &range)
            {
                event.prevent_default();
                let previous = source.get_untracked();
                if let Some((updated, old_line, focus)) =
                    cut_native_inline(&document, &event, &range, &tokens, &previous)
                {
                    notice.set(None);
                    commit_cut(previous, updated, Some(old_line), focus);
                } else {
                    notice.set(Some(CUT_UNAVAILABLE.into()));
                }
                return;
            }
            let Some((range, first, last)) = selection_across_hosts(&document) else {
                return;
            };
            // The browser would otherwise cut just the active host.
            event.prevent_default();
            let previous = source.get_untracked();
            let edit = cut_paragraphs(&document, &previous, &range, &first, &last)
                .and_then(|edit| write_selection_clipboard(&document, &event, &range).map(|_| edit))
                .or_else(|| {
                    cut_complete_blocks(&document, &previous, &range, &first, &last, &event)
                });
            if let Some((next, line)) = edit {
                notice.update(|message| {
                    if message.as_deref() == Some(CUT_UNAVAILABLE) {
                        *message = None;
                    }
                });
                commit_cut(previous, next, Some(line), Some(line));
            } else {
                notice.set(Some(CUT_UNAVAILABLE.into()));
            }
        }
    };

    // The browser would otherwise open the file in place of the document.
    let on_drag_over = |ev: web_sys::DragEvent| ev.prevent_default();
    let drop_content = content.clone();
    let on_drop = move |ev: web_sys::DragEvent| {
        let files = ev
            .data_transfer()
            .map(|data| files_of(&data, any_file))
            .unwrap_or_default();
        if files.is_empty() {
            return;
        }

        ev.prevent_default();
        match source.with_untracked(|src| image_drop_point(&drop_content, &ev, src)) {
            Ok(place) => on_files(files, place),
            Err(message) => notice.set(Some(message.to_owned())),
        }
    };

    // A click below the last block carries on writing at the end of the
    // document. Taken on mousedown, before the browser has moved focus.
    let drag_selection = StoredValue::new_local(None::<DragSelection>);
    let on_mouse_down = {
        let document = document.clone();
        let content = content.clone();
        move |ev: web_sys::MouseEvent| {
            if ev.button() != 0 || !editable() {
                return;
            }
            if ev.shift_key()
                && select_table_range_with_mouse(&document, source, table_range, &ev).is_some()
            {
                drag_selection.set_value(None);
                return;
            }
            clear_table_range(&content, table_range);
            drag_selection.set_value(if ev.detail() == 1 && !ev.shift_key() {
                drag_caret(&document, ev.client_x(), ev.client_y()).map(|anchor| DragSelection {
                    anchor,
                    spanning: false,
                    edge: None,
                    scroll_pending: false,
                })
            } else {
                None
            });
            append_at_end(&document, &content, source, &ev);
        }
    };

    let on_mouse_move = {
        let document = document.clone();
        move |event: web_sys::MouseEvent| {
            if event.buttons() & 1 == 0 {
                drag_selection.set_value(None);
                return;
            }
            drag_selection.update_value(|drag| {
                if let Some(drag) = drag {
                    update_drag_selection(&document, &event, drag);
                    if drag.spanning {
                        drag.edge = drag_edge(&document, event.client_x(), event.client_y());
                        if drag.edge.is_some() && !drag.scroll_pending {
                            drag.scroll_pending = true;
                            scroll_selection(document.clone(), drag_selection);
                        }
                    }
                }
            });
        }
    };

    let on_mouse_up = {
        let document = document.clone();
        move |event: web_sys::MouseEvent| {
            if event.button() == 0
                && let Some(mut drag) = drag_selection.try_update_value(Option::take).flatten()
                && drag.spanning
            {
                update_drag_selection(&document, &event, &mut drag);
            }
        }
    };

    listen(document, "mousedown", on_mouse_down);
    listen(document, "mousemove", on_mouse_move);
    listen(document, "mouseup", on_mouse_up);
    listen(document, "paste", on_paste);
    listen(document, "copy", on_copy);
    listen(document, "cut", on_cut);
    listen(document, "dragover", on_drag_over);
    listen(document, "drop", on_drop);
    listen(document, "beforeinput", on_before_input);
    listen(document, "input", on_input);
    listen(document, "focusin", on_focus_in);
    listen(document, "focusout", on_focus_out);
    listen(document, "keydown", on_key_down);
}

fn selected_inline_text_beside_atom(selection: &Selection, host: &Element) -> Option<Node> {
    let range = selection.get_range_at(0).ok()?;
    let text = range.start_container().ok()?;
    if text.node_type() != Node::TEXT_NODE
        || !host.contains(Some(&text))
        || range.end_container().ok()? != text
        || range.start_offset().ok()? != 0
        || range.end_offset().ok()? as usize != text.node_value()?.encode_utf16().count()
        || range.collapsed()
    {
        return None;
    }

    let parent = text.parent_element()?;
    if parent == *host
        || !parent
            .matches(&format!(
                "strong, b, em, i, code, sup, sub, mark, [{}]",
                inline::SOURCE_DELIMITER
            ))
            .ok()?
    {
        return None;
    }

    [text.previous_sibling(), text.next_sibling()]
        .into_iter()
        .flatten()
        .any(|node| {
            if node.node_type() != Node::ELEMENT_NODE {
                return false;
            }
            let element: &Element = node.unchecked_ref();
            element.has_attribute(inline::PROTECTED_SOURCE)
                && element.get_attribute("contenteditable").as_deref() == Some("false")
        })
        .then_some(text)
}

fn selection_across_hosts(document: &Document) -> Option<(Range, Element, Element)> {
    let range = document.get_selection().ok()??.get_range_at(0).ok()?;
    let (first, last) = selected_hosts(&range)?;
    (first != last).then_some((range, first, last))
}

pub(crate) fn selected_block_lines(document: &Document) -> Option<(usize, usize)> {
    let (_, first, last) = selection_across_hosts(document)?;
    let root_level = |block: &Element| {
        !matches!(
            kind_of(block),
            Kind::Heading(_) | Kind::Title | Kind::ListItemText
        ) && block.closest("li, dd, td, th").ok().flatten().is_none()
    };
    if !root_level(&first) || !root_level(&last) {
        return None;
    }
    let start = attr(&first, LINE)?;
    let end = attr(&last, LINE)?;
    (start < end).then_some((start, end))
}

fn write_selection_clipboard(
    document: &Document,
    event: &web_sys::ClipboardEvent,
    range: &Range,
) -> Option<()> {
    let data = event.clipboard_data()?;
    let html = document.create_element("div").ok()?;
    let fragment = range.clone_contents().ok()?;
    html.append_child(&fragment).ok()?;
    // Keep authored relative hrefs in the HTML. Native copying resolves
    // them against the preview frame's local project URL.
    let text = range
        .unchecked_ref::<js_sys::Object>()
        .to_string()
        .as_string()?;
    data.set_data("text/plain", &text).ok()?;
    data.set_data("text/html", &html.inner_html()).ok()?;
    event.prevent_default();
    Some(())
}

fn touched_native_inlines(document: &Document, range: &Range) -> Option<Vec<Element>> {
    if range.collapsed() {
        return None;
    }
    let tokens: Vec<_> = select(
        &content_of(document)?,
        &format!("[contenteditable=false][{}]", inline::PROTECTED_SOURCE),
    )
    .into_iter()
    .filter(|token| range.intersects_node(token).unwrap_or(false))
    .filter(|token| {
        token
            .get_attribute(inline::PROTECTED_SOURCE)
            .is_some_and(|text| {
                use crate::inline_authoring::{InlineKind, parse};
                crate::prose::authored_characters(&text).is_some()
                    || ["image:", "icon:", "kbd:", "btn:", "menu:"]
                        .iter()
                        .any(|prefix| text.starts_with(*prefix))
                    || ((text.starts_with("footnote:")
                        || text.starts_with("footnoteref:")
                        || text.starts_with("pass:")
                        || text.starts_with('+')
                        || text.starts_with('{'))
                        && parse(&text).is_some_and(|mark| {
                            mark.kind == InlineKind::FootnoteReference
                                || mark.kind == InlineKind::AttributeReference
                                || mark.kind == InlineKind::Symbol
                                || mark.kind == InlineKind::LiteralText
                                || (mark.kind == InlineKind::Footnote && !mark.secondary.is_empty())
                        }))
            })
    })
    .collect();
    (!tokens.is_empty()).then_some(tokens)
}

fn complete_native_inline(range: &Range, tokens: &[Element]) -> Option<clipboard::NativeInlineRun> {
    let start = range.start_container().ok()?;
    let end = range.end_container().ok()?;
    if tokens
        .iter()
        .any(|token| token.contains(Some(&start)) || token.contains(Some(&end)))
    {
        return None;
    }
    let run = clipboard::selected_native_inline(range.clone_contents().ok()?.as_ref())?;
    run.matches_selection(tokens).then_some(run)
}

fn write_native_inline_clipboard(
    document: &Document,
    event: &web_sys::ClipboardEvent,
    range: &Range,
) -> Option<()> {
    let data = event.clipboard_data()?;
    let html = document.create_element("div").ok()?;
    let fragment = range.clone_contents().ok()?;
    html.append_child(&fragment).ok()?;
    data.set_data("text/html", &html.inner_html()).ok()?;
    for image in select(&html, "img") {
        let alt = image.get_attribute("alt").unwrap_or_default();
        image
            .parent_node()?
            .replace_child(&document.create_text_node(&alt), &image)
            .ok()?;
    }
    data.set_data("text/plain", &html.text_content()?).ok()?;
    event.prevent_default();
    Some(())
}

fn cut_native_inline(
    document: &Document,
    event: &web_sys::ClipboardEvent,
    range: &Range,
    tokens: &[Element],
    current: &str,
) -> Option<(String, usize, Option<usize>)> {
    let run = complete_native_inline(range, tokens)?;
    let edit = if let Some(image) = run.single_image() {
        let target = document.create_range().ok()?;
        target.select_node(tokens.first()?).ok()?;
        let position = inline_image_position(&target, image)?;
        let old_line = position.lines.start;
        let (updated, focus) =
            crate::inline_image::delete_inline_image(current, position, image).ok()?;
        (updated, old_line, focus)
    } else {
        let (paragraph, _) = selected_hosts(range)?;
        let projection = clipboard_paragraph_selection(document, &paragraph, range, current)?;
        if projection.selected != run.source {
            return None;
        }
        let line = projection.lines.start;
        if projection.before.is_empty() && projection.after.is_empty() {
            // A whole paragraph has no surviving text host. Use the normal
            // structural deletion, but never cut invisible metadata, list
            // attachments or conditionals that aren't on the clipboard.
            let edit = crate::block_edit::delete_block(current, line).ok()?;
            let end = projection.lines.end;
            let gap = current.lines().nth(end).is_some_and(|s| s.trim().is_empty());
            let expected: String = current
                .split_inclusive('\n')
                .enumerate()
                .filter(|(index, _)| *index < line - 1 || *index >= end + usize::from(gap))
                .map(|(_, text)| text)
                .collect();
            if edit.source != expected {
                return None;
            }
            (edit.source, line, edit.focus_line)
        } else {
            let remaining = format!("{}{}", projection.before, projection.after);
            let updated = replace_clipboard_paragraph(current, projection.lines, &remaining, None)?;
            (updated, line, Some(line))
        }
    };
    write_native_inline_clipboard(document, event, range)?;
    Some(edit)
}

fn paste_native_inline(
    document: &Document,
    paragraph: &Element,
    source: &str,
    run: &clipboard::NativeInlineRun,
) -> Option<(String, usize)> {
    let selection = document.get_selection().ok()??.get_range_at(0).ok()?;
    let projection = clipboard_paragraph_selection(document, paragraph, &selection, source)?;
    if !selection.collapsed() {
        let selected: Vec<_> = select(paragraph, "[contenteditable=false]")
            .into_iter()
            .filter(|token| selection.intersects_node(token).unwrap_or(true))
            .collect();
        // Replacing a complete control is safe under the same conditions
        // as cutting it. Never overwrite a partial token or a definition.
        if !selected.is_empty()
            && complete_native_inline(&selection, &selected)?.source != projection.selected
        {
            return None;
        }
    }
    let replacement = format!("{}{}{}", projection.before, run.source, projection.after);
    let inserted = (run, projection.before.len());
    let updated =
        replace_clipboard_paragraph(source, projection.lines, &replacement, Some(inserted))?;
    Some((updated, projection.lines.start))
}

struct ClipboardParagraphSelection {
    lines: LineRange,
    before: String,
    selected: String,
    after: String,
}

fn clipboard_paragraph_selection(
    document: &Document,
    paragraph: &Element,
    selection: &Range,
    source: &str,
) -> Option<ClipboardParagraphSelection> {
    if kind_of(paragraph) != Kind::Body
        || !paragraph.matches("div.paragraph > p").ok()?
        || paragraph.closest("li, dd, td, th").ok()?.is_some()
        || [CONDITIONAL_SEGMENT, QUOTED_SUFFIX, MARKDOWN_QUOTE]
            .into_iter()
            .any(|marker| paragraph.has_attribute(marker))
    {
        return None;
    }
    let (first, last) = selected_hosts(selection)?;
    if first != *paragraph || last != *paragraph {
        return None;
    }
    let line = attr(paragraph, LINE)?;
    let lines = LineRange {
        start: line,
        end: attr(paragraph, END)?,
    };
    let before = paragraph_cut_edge(document, selection, paragraph, true)?;
    let after = paragraph_cut_edge(document, selection, paragraph, false)?;
    let fragment = selection.clone_contents().ok()?;
    let selected = inline::to_asciidoc(&inline::from_node(fragment.as_ref()));
    if source::text_of(source, lines) != format!("{before}{selected}{after}") {
        return None;
    }
    Some(ClipboardParagraphSelection {
        lines,
        before,
        selected,
        after,
    })
}

fn replace_clipboard_paragraph(
    source: &str,
    lines: LineRange,
    replacement: &str,
    inserted: Option<(&clipboard::NativeInlineRun, usize)>,
) -> Option<String> {
    use asciidoc_parser::blocks::{Block, SimpleBlockStyle};

    let updated = source::replace(source, lines, replacement);
    let options = crate::render::preview_options();
    let rewritten = asciidoc_html5::load_with(&updated, &options);
    let original = asciidoc_html5::load_with(source, &options);
    let locations = crate::render::SourceLocations::new(&rewritten, &updated);
    if original.descendant_blocks().count() != rewritten.descendant_blocks().count()
        || !rewritten.descendant_blocks().any(|block| {
            let Block::Simple(paragraph) = block else {
                return false;
            };
            let body = paragraph.content().original();
            paragraph.style() == SimpleBlockStyle::Paragraph
                && locations.line(paragraph.span().line()) == Some(lines.start)
                && body.data() == replacement
                && inserted.is_none_or(|(run, offset)| {
                    run.resolves_at(paragraph.content().inlines(), body.byte_offset() + offset)
                })
        })
    {
        return None;
    }
    let original_html = asciidoc_html5::convert_document_with(&original, &options);
    let updated_html = asciidoc_html5::convert_document_with(&rewritten, &options);
    if inserted.is_some() && adds_duplicate_clipboard_id(&original_html, &updated_html) {
        return None;
    }
    let notes = original.catalog().footnotes();
    let retained = rewritten.catalog().footnotes();
    if notes.len() != retained.len()
        || notes.iter().zip(retained).any(|(before, after)| {
            before.id != after.id || before.index != after.index || before.text != after.text
        })
    {
        return None;
    }
    if crate::section_edit::broken_target(&original, &rewritten, &original_html, &updated_html)
        .is_some()
    {
        return None;
    }
    Some(updated)
}

fn adds_duplicate_clipboard_id(original: &str, updated: &str) -> bool {
    use std::collections::HashMap;

    fn frequencies(html: &str) -> HashMap<&str, u32> {
        let mut counts = HashMap::new();
        for id in crate::section_edit::rendered_ids(html) {
            *counts.entry(id).or_insert(0_u32) += 1;
        }
        counts
    }
    let previous = frequencies(original);
    frequencies(updated)
        .into_iter()
        .any(|(id, count)| count > 1 && count > *previous.get(id).unwrap_or(&0))
}

fn selected_hosts(range: &Range) -> Option<(Element, Element)> {
    let host = |node: Node| {
        let element = if node.node_type() == Node::ELEMENT_NODE {
            node.unchecked_into::<Element>()
        } else {
            node.parent_element()?
        };
        element
            .closest(&format!("[{LINE}][{END}][contenteditable=true]"))
            .ok()?
    };
    Some((
        host(range.start_container().ok()?)?,
        host(range.end_container().ok()?)?,
    ))
}

fn cut_paragraphs(
    document: &Document,
    current: &str,
    range: &Range,
    first: &Element,
    last: &Element,
) -> Option<(String, usize)> {
    // A cut may join sibling paragraphs when there is no intervening authored
    // block or metadata. Validate the entire physical range before replacing it.
    let mut block = first.parent_element()?;
    let last_block = last.parent_element()?;
    let start_line = attr(first, LINE)?;
    let end_line = attr(last, END)?;
    let mut previous_end = start_line.checked_sub(1)?;
    let mut paragraphs = 0;
    loop {
        if block.class_name() != "paragraph" || !block.matches("div.paragraph").ok()? {
            return None;
        }
        let paragraph = block
            .query_selector(&format!(":scope > p[{LINE}][{END}]"))
            .ok()??;
        let start = attr(&paragraph, LINE)?;
        let end = attr(&paragraph, END)?;
        if line_of(&block) != Some(start)
            || (previous_end + 1..start).any(|line| {
                !source::text_of(current, LineRange::single(line))
                    .trim()
                    .is_empty()
            })
            || source::text_of(current, LineRange { start, end }) != serialize(&paragraph)
        {
            return None;
        }
        previous_end = end;
        paragraphs += 1;
        if block == last_block {
            break;
        }
        block = block.next_element_sibling()?;
    }
    let replacement = format!(
        "{}{}",
        paragraph_cut_edge(document, range, first, true)?,
        paragraph_cut_edge(document, range, last, false)?
    );
    let lines = LineRange {
        start: start_line,
        end: end_line,
    };
    let replacement = replacement.trim();
    let edited = if replacement.is_empty() {
        source::remove_block_lines(current, lines)
    } else {
        source::replace(current, lines, replacement)
    };
    let options = crate::render::preview_options();
    let before = asciidoc_html5::load_with(current, &options);
    let after = asciidoc_html5::load_with(&edited, &options);
    let removed = paragraphs - usize::from(!replacement.is_empty());
    if after.descendant_blocks().count() + removed != before.descendant_blocks().count() {
        return None;
    }
    if !replacement.is_empty() {
        let locations = crate::render::SourceLocations::new(&after, &edited);
        if !after.descendant_blocks().any(|block| {
            matches!(block, asciidoc_parser::blocks::Block::Simple(paragraph)
                if paragraph.style() == asciidoc_parser::blocks::SimpleBlockStyle::Paragraph
                    && paragraph.content().original().data() == replacement
                    && locations.line(paragraph.span().line()) == Some(start_line))
        }) {
            return None;
        }
    }
    let before_html = asciidoc_html5::convert_document_with(&before, &options);
    let after_html = asciidoc_html5::convert_document_with(&after, &options);
    if crate::section_edit::broken_target(&before, &after, &before_html, &after_html).is_some() {
        return None;
    }
    Some((edited, start_line))
}

fn paragraph_cut_edge(
    document: &Document,
    range: &Range,
    paragraph: &Element,
    before: bool,
) -> Option<String> {
    let slice = document.create_range().ok()?;
    slice.select_node_contents(paragraph).ok()?;
    let (point, offset) = if before {
        (range.start_container().ok()?, range.start_offset().ok()?)
    } else {
        (range.end_container().ok()?, range.end_offset().ok()?)
    };
    let element = if point.node_type() == Node::ELEMENT_NODE {
        point.unchecked_ref::<Element>().clone()
    } else {
        point.parent_element()?
    };
    if element.closest("[contenteditable=false]").ok()?.is_some() {
        return None;
    }
    if before {
        slice.set_end(&point, offset).ok()?;
    } else {
        slice.set_start(&point, offset).ok()?;
    }
    let fragment = slice.clone_contents().ok()?;
    Some(inline::to_asciidoc(&inline::from_node(&fragment)))
}

const COMPLETE_CUT_BLOCK: &str = "div.paragraph[data-source-line], div.ulist[data-source-line], div.olist[data-source-line], div.quoteblock[data-source-line], div.listingblock[data-source-line], div.literalblock[data-source-line]";

fn cut_complete_blocks(
    document: &Document,
    source: &str,
    range: &Range,
    first_host: &Element,
    last_host: &Element,
    event: &web_sys::ClipboardEvent,
) -> Option<(String, usize)> {
    let parents = |element: &Element| {
        std::iter::successors(Some(element.clone()), |element| element.parent_element())
            .filter(|element| element.matches(COMPLETE_CUT_BLOCK).unwrap_or(false))
            .collect::<Vec<_>>()
    };
    let first_candidates = parents(first_host);
    let last_candidates = parents(last_host);
    let (first, last) = first_candidates.iter().find_map(|first| {
        last_candidates
            .iter()
            .find(|last| first != *last && first.parent_element() == last.parent_element())
            .map(|last| (first, last))
    })?;
    let first_complete = complete_cut_edge(document, range, first, true)?;
    let last_complete = complete_cut_edge(document, range, last, false)?;
    let partial = !first_complete || !last_complete;
    let retained = |block: &Element, host: &Element, whole, before| {
        if whole {
            return Some(String::new());
        }
        if block.class_name() != "paragraph"
            || host.tag_name() != "P"
            || host.parent_element().as_ref() != Some(block)
            || line_of(block) != attr(host, LINE)
            || kind_of(host) != Kind::Body
            || host
                .query_selector("[contenteditable=false]")
                .ok()?
                .is_some()
            || source::text_of(
                source,
                LineRange {
                    start: attr(host, LINE)?,
                    end: attr(host, END)?,
                },
            ) != serialize(host)
        {
            return None;
        }
        paragraph_cut_edge(document, range, host, before)
    };
    let remainder = format!(
        "{}{}",
        retained(first, first_host, first_complete, true)?,
        retained(last, last_host, last_complete, false)?
    );

    let mut html = String::new();
    let mut text = Vec::new();
    let mut lines = Vec::new();
    let mut portable = Vec::new();
    let mut block = first.clone();
    loop {
        if !block.matches(COMPLETE_CUT_BLOCK).ok()? {
            return None;
        }
        let markup = block.outer_html();
        html.push_str(&markup);
        text.push(block.unchecked_ref::<web_sys::HtmlElement>().inner_text());
        lines.push(line_of(&block)?);
        if partial {
            // A validated paragraph edge may use different but equivalent
            // delimiters when pasted from HTML. All whole blocks still have
            // to survive the ordinary clipboard conversion byte for byte.
            let edge = if !first_complete && block == *first {
                Some(first_host)
            } else if !last_complete && block == *last {
                Some(last_host)
            } else {
                None
            };
            portable.push(if let Some(host) = edge {
                serialize(host)
            } else {
                clipboard::formatted(document, &markup)?.block_source()
            });
        }
        if block == *last {
            break;
        }
        block = block.next_element_sibling()?;
    }
    let fragment = if partial {
        portable.join("\n\n")
    } else {
        clipboard::formatted(document, &html)?.block_source()
    };
    let edit = crate::block_edit::cut_sibling_blocks(
        source,
        &lines,
        &fragment,
        Some(remainder.trim()).filter(|text| !text.is_empty()),
    )?;
    if partial {
        let selection = document.create_element("div").ok()?;
        let contents = range.clone_contents().ok()?;
        selection.append_child(&contents).ok()?;
        clipboard::formatted(document, &selection.inner_html())?;
        write_selection_clipboard(document, event, range)?;
        return Some(edit);
    }
    let data = event.clipboard_data()?;
    data.set_data("text/plain", &text.join("\n\n")).ok()?;
    data.set_data("text/html", &html).ok()?;
    Some(edit)
}

fn complete_cut_edge(
    document: &Document,
    range: &Range,
    block: &Element,
    before: bool,
) -> Option<bool> {
    let outside = document.create_range().ok()?;
    outside.select_node_contents(block).ok()?;
    if before {
        outside
            .set_end(&range.start_container().ok()?, range.start_offset().ok()?)
            .ok()?;
    } else {
        outside
            .set_start(&range.end_container().ok()?, range.end_offset().ok()?)
            .ok()?;
    }
    let outside = outside.clone_contents().ok()?;
    Some(
        outside
            .text_content()
            .is_none_or(|text| text.trim().is_empty())
            && outside
                .query_selector("br, hr, img, svg, input")
                .ok()?
                .is_none()
            && outside
                .query_selector("pre")
                .ok()?
                .is_none_or(|pre| pre.text_content().is_none_or(|text| text.is_empty())),
    )
}

struct DragCaret {
    node: Node,
    offset: u32,
    host: Element,
}

struct DragSelection {
    anchor: DragCaret,
    spanning: bool,
    edge: Option<DragEdge>,
    scroll_pending: bool,
}

struct DragEdge {
    x: i32,
    y: i32,
    step: i32,
}

fn drag_edge(document: &Document, x: i32, y: i32) -> Option<DragEdge> {
    let viewport = document.scrolling_element()?;
    let height = viewport.client_height();
    let distance = y.min(height - y);
    if height < 48 || distance >= 24 || x < 0 || x >= viewport.client_width() {
        return None;
    }
    let speed = (24 - distance.max(0)).clamp(3, 18);
    Some(DragEdge {
        x,
        y: y.clamp(2, height - 2),
        step: if y < 24 { -speed } else { speed },
    })
}

// Once the selection crosses editable hosts we suppress the browser's native
// drag. Continue hit testing while the pointer rests by either viewport edge,
// including when no further mousemove events arrive. At most one frame is
// queued, and releasing the pointer removes the drag from the stored value.
fn scroll_selection(document: Document, state: StoredValue<Option<DragSelection>, LocalStorage>) {
    request_animation_frame(move || {
        let moving = state.try_update_value(|current| {
            let drag = current.as_mut()?;
            drag.scroll_pending = false;
            let edge = drag.edge.as_ref()?;
            if !drag.anchor.node.is_connected() || !document.has_focus().unwrap_or(false) {
                return None;
            }
            let viewport = document.scrolling_element()?;
            let old = viewport.scroll_top();
            viewport.set_scroll_top(old.saturating_add(edge.step));
            if viewport.scroll_top() == old {
                return None;
            }
            if let Some(caret) = drag_caret(&document, edge.x, edge.y) {
                set_drag_extent(&document, &drag.anchor, &caret);
            }
            drag.scroll_pending = true;
            Some(())
        });
        if moving == Some(Some(())) {
            scroll_selection(document, state);
        }
    });
}

fn drag_caret(document: &Document, x: i32, y: i32) -> Option<DragCaret> {
    let (node, offset) = caret_position_at(document, x.into(), y.into())?;
    let host = selection_host(&node)?;
    Some(DragCaret { node, offset, host })
}

fn selection_host(node: &Node) -> Option<Element> {
    let element = if node.node_type() == Node::ELEMENT_NODE {
        node.unchecked_ref::<Element>().clone()
    } else {
        node.parent_element()?
    };
    let host = element
        .closest(&format!("[{LINE}][{END}][contenteditable=true]"))
        .ok()??;
    if host.has_attribute(SHAPE)
        || host.has_attribute(CELL_TEXT_LINE)
        || !matches!(
            kind_of(&host),
            Kind::Body
                | Kind::Heading(_)
                | Kind::List { .. }
                | Kind::ListItemText
                | Kind::Title
                | Kind::Verbatim
        )
    {
        return None;
    }
    Some(host)
}

fn caret_position_at(document: &Document, x: f64, y: f64) -> Option<(Node, u32)> {
    let hit_test = |method: &str| {
        let callback = js_sys::Reflect::get(document.as_ref(), &method.into()).ok()?;
        if !callback.is_function() {
            return None;
        }
        callback
            .unchecked_ref::<js_sys::Function>()
            .call2(document.as_ref(), &x.into(), &y.into())
            .ok()
            .filter(|value| !value.is_null() && !value.is_undefined())
    };
    if let Some(position) = hit_test("caretPositionFromPoint") {
        let node = js_sys::Reflect::get(&position, &"offsetNode".into()).ok()?;
        if node.is_null() || node.is_undefined() {
            return None;
        }
        let offset = js_sys::Reflect::get(&position, &"offset".into())
            .ok()?
            .as_f64()?;
        // The caret APIs return nodes and ranges in the iframe's realm.
        return Some((node.unchecked_into(), offset as u32));
    }
    let range = hit_test("caretRangeFromPoint")?.unchecked_into::<Range>();
    Some((range.start_container().ok()?, range.start_offset().ok()?))
}

fn update_drag_selection(
    document: &Document,
    event: &web_sys::MouseEvent,
    drag: &mut DragSelection,
) {
    let caret = drag_caret(document, event.client_x(), event.client_y());
    if let Some(caret) = caret
        && (drag.spanning || drag.anchor.host != caret.host)
        && set_drag_extent(document, &drag.anchor, &caret)
    {
        drag.spanning = true;
    }
    if drag.spanning {
        // Chrome limits its own mouse selection to the focused edit host.
        event.prevent_default();
    }
}

fn set_drag_extent(document: &Document, anchor: &DragCaret, caret: &DragCaret) -> bool {
    document
        .get_selection()
        .ok()
        .flatten()
        .is_some_and(|selection| {
            selection
                .set_base_and_extent(&anchor.node, anchor.offset, &caret.node, caret.offset)
                .is_ok()
        })
}

fn extend_selection_at_block_edge(
    document: &Document,
    content: &Element,
    forward: bool,
    vertical: bool,
) -> Option<()> {
    let selection = document.get_selection().ok()??;
    let anchor = selection.anchor_node()?;
    let anchor_offset = selection.anchor_offset();
    let focus = selection.focus_node()?;
    let focus_offset = selection.focus_offset();
    let host = selection_host(&focus)?;
    let crosses_blocks = selection_host(&anchor)? != host;
    if vertical {
        let caret = document.create_range().ok()?;
        caret.set_start(&focus, focus_offset).ok()?;
        caret.collapse_with_to_start(true);
        if at_visual_edge(document, &host, &caret, forward) {
            let Some(next) =
                neighbour(content, &host, forward).and_then(|next| selection_host(&next))
            else {
                return crosses_blocks.then_some(());
            };
            let rect = caret.get_bounding_client_rect();
            let x = if rect.height() > 0.0 {
                rect.left()
            } else {
                host.get_bounding_client_rect().left()
            };
            let options = web_sys::ScrollIntoViewOptions::new();
            options.set_block(web_sys::ScrollLogicalPosition::Nearest);
            next.scroll_into_view_with_scroll_into_view_options(&options);
            let bounds = next.get_bounding_client_rect();
            let line_center = (rect.height() / 2.0).clamp(1.0, (bounds.height() / 2.0).max(1.0));
            let y = if forward {
                bounds.top() + line_center
            } else {
                bounds.bottom() - line_center
            };
            let (node, offset) =
                caret_position_at(document, x.clamp(bounds.left(), bounds.right()), y)?;
            if selection_host(&node)? != next {
                return crosses_blocks.then_some(());
            }
            return selection
                .set_base_and_extent(&anchor, anchor_offset, &node, offset)
                .ok();
        }
        if !crosses_blocks {
            return None;
        }
        selection
            .collapse_with_offset(Some(&focus), focus_offset)
            .ok()?;
        let direction = if forward { "forward" } else { "backward" };
        let _ = selection.modify("move", direction, "line");
        return selection
            .set_base_and_extent(
                &anchor,
                anchor_offset,
                &selection.focus_node()?,
                selection.focus_offset(),
            )
            .ok();
    }
    let remainder = document.create_range().ok()?;
    remainder.select_node_contents(&host).ok()?;
    if forward {
        remainder.set_start(&focus, focus_offset).ok()?;
    } else {
        remainder.set_end(&focus, focus_offset).ok()?;
    }
    let remaining = remainder.clone_contents().ok()?;
    let at_edge = remaining.text_content().is_none_or(|text| text.is_empty())
        && remaining
            .query_selector(&format!("br:not([{}]), img", inline::TERMINAL_BREAK))
            .ok()?
            .is_none();
    if !at_edge && !crosses_blocks {
        return None;
    }

    if at_edge {
        let next = neighbour(content, &host, forward).and_then(|next| selection_host(&next));
        let Some(next) = next else {
            return crosses_blocks.then_some(());
        };
        let boundary = document.create_range().ok()?;
        boundary.select_node_contents(&next).ok()?;
        boundary.collapse_with_to_start(forward);
        selection
            .collapse_with_offset(
                Some(&boundary.start_container().ok()?),
                boundary.start_offset().ok()?,
            )
            .ok()?;
    } else {
        selection
            .collapse_with_offset(Some(&focus), focus_offset)
            .ok()?;
    }
    // Let Chrome move by one character, including a complete grapheme, from
    // the focus endpoint. Restore the original anchor after that movement.
    let direction = if forward { "forward" } else { "backward" };
    let _ = selection.modify("move", direction, "character");
    selection
        .set_base_and_extent(
            &anchor,
            anchor_offset,
            &selection.focus_node()?,
            selection.focus_offset(),
        )
        .ok()
}

/// Replaces a selection in one paragraph with complete source blocks. The
/// two fragments outside the selection keep their inline marks.
fn paste_paragraph_fragment(
    document: &Document,
    paragraph: &Element,
    source: RwSignal<String>,
    pasted: &str,
) -> Option<(String, String, usize, usize)> {
    if kind_of(paragraph) != Kind::Body
        || paragraph.has_attribute(CONDITIONAL_SEGMENT)
        || paragraph.has_attribute(QUOTED_SUFFIX)
        || paragraph.has_attribute(MARKDOWN_QUOTE)
        || pasted.is_empty()
        || paragraph.closest("li, dd, td, th").ok()?.is_some()
    {
        return None;
    }
    let active = document.get_selection().ok()??.get_range_at(0).ok()?;
    let start = active.start_container().ok()?;
    let end = active.end_container().ok()?;
    if !paragraph.contains(Some(&start)) || !paragraph.contains(Some(&end)) {
        return None;
    }
    let before = document.create_range().ok()?;
    before.select_node_contents(paragraph).ok()?;
    before.set_end(&start, active.start_offset().ok()?).ok()?;
    let before_fragment = before.clone_contents().ok()?;
    let before = inline::block_text(&inline::from_node(&before_fragment));
    let after = document.create_range().ok()?;
    after.select_node_contents(paragraph).ok()?;
    after.set_start(&end, active.end_offset().ok()?).ok()?;
    let after_fragment = after.clone_contents().ok()?;
    let after = inline::block_text(&inline::from_node(&after_fragment));

    let line = attr(paragraph, LINE)?;
    let focus_line = line
        + if before.is_empty() {
            0
        } else {
            before.lines().count() + 1
        };
    let text = [before.as_str(), pasted, after.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let previous = source.get_untracked();
    let next = if let Some(end) = attr(paragraph, END) {
        source::replace(&previous, LineRange { start: line, end }, &text)
    } else {
        clipboard::insert_pending_blocks(&previous, line, &text)
    };
    Some((previous, next, line, focus_line))
}

/// Native browser commands skip noneditable fields inside a selection.
/// Use the same detached projection as code and highlight for these runs,
/// leaving ordinary typing and caret-only commands to the browser.
pub fn format(document: &Document, source: RwSignal<String>, command: &str) {
    let field_mark = match command {
        "bold" => Some("strong"),
        "italic" => Some("em"),
        "underline" => Some("u"),
        "strikeThrough" => Some("s"),
        _ => None,
    };
    if let Some(tag) = field_mark
        && let Some(host) = focused(document)
        && let Ok(Some(selection)) = document.get_selection()
        && let Ok(range) = selection.get_range_at(0)
        && crate::clear_formatting::includes_text_field(&host, &range)
    {
        edit_marks(document, source, Some(tag));
        return;
    }
    match command {
        "code" => { edit_marks(document, source, Some("code")); }
        "highlight" => { edit_marks(document, source, Some("mark")); }
        _ => {
            exec(document, "styleWithCSS", Some("false"));
            exec(document, command, None);
        }
    }
}

pub fn clear_formatting(document: &Document, source: RwSignal<String>) -> Option<()> {
    edit_marks(document, source, None)
}

/// Change only the selected run and preserve its inline objects.
fn edit_marks(document: &Document, source: RwSignal<String>, tag: Option<&str>) -> Option<()> {
    let block = focused(document)?;
    let content = content_of(document)?;
    let selection = document.get_selection().ok()??;
    let range = selection.get_range_at(0).ok()?;
    let start = range.start_container().ok()?;
    let element = if start.node_type() == Node::ELEMENT_NODE {
        start.unchecked_ref::<Element>().clone()
    } else {
        start.parent_element()?
    };
    let host = element
        .closest("p, dt, td, th")
        .ok()?
        .filter(|element| block.contains(Some(element)))
        .unwrap_or_else(|| block.clone());
    if host
        .query_selector("p, li, dd, div, pre, table")
        .ok()?
        .is_some()
        || matches!(kind_of(&block), Kind::Verbatim)
    {
        return None;
    }
    if let Some(tag) = tag {
        crate::clear_formatting::toggle(document, &host, &range, tag)?;
    } else {
        crate::clear_formatting::clear(document, &host, &range)?;
    }
    sync_block(&block, &content, source);
    Some(())
}

pub fn clear_formatting_across_blocks(
    document: &Document,
    current: &str,
) -> Option<(String, usize)> {
    let content = content_of(document)?;
    let selection = document.get_selection().ok()??;
    let selected = selection.get_range_at(0).ok()?;
    if selected.collapsed() {
        return None;
    }
    let start = selected.start_container().ok()?;
    let end = selected.end_container().ok()?;
    let blocks = select(&content, &format!("[{LINE}][{END}][contenteditable=true]"));
    let included: Vec<_> = blocks
        .into_iter()
        .filter(|block| selected.intersects_node(block).unwrap_or(false))
        .collect();
    if included.len() < 2 {
        return None;
    }

    let mut changes = Vec::new();
    for block in included {
        if block.has_attribute(CELL_TEXT_LINE)
            || block.has_attribute(SHAPE)
            || !matches!(
                kind_of(&block),
                Kind::Body | Kind::Heading(_) | Kind::ListItemText | Kind::Title
            )
        {
            continue;
        }
        let run = document.create_range().ok()?;
        run.select_node_contents(&block).ok()?;
        if block.contains(Some(&start)) {
            run.set_start(&start, selected.start_offset().ok()?).ok()?;
        }
        if block.contains(Some(&end)) {
            run.set_end(&end, selected.end_offset().ok()?).ok()?;
        }
        if run.collapsed() {
            continue;
        }
        let Some(replacement) = crate::clear_formatting::replacement(document, &block, &run)?
        else {
            continue;
        };
        let start = attr(&block, LINE)?;
        let lines = LineRange {
            start,
            end: attr(&block, END)?,
        };
        let before = serialized_block_source(&block, current, start, &serialize(&block));
        if source::text_of(current, lines) != before {
            return None;
        }
        let after = serialized_block_source(&block, current, start, &serialize(&replacement));
        changes.push((lines, after));
    }

    changes.sort_by_key(|(lines, _)| lines.start);
    let first = changes.first()?.0.start;
    let mut result = current.to_owned();
    let mut next = current.lines().count() + 1;
    for (lines, after) in changes.into_iter().rev() {
        if lines.end >= next {
            return None;
        }
        next = lines.start;
        result = source::replace(&result, lines, &after);
    }
    Some((result, first))
}

/// Runs an `execCommand`, returning the document it ran against so that a
/// caller can chain another one.
///
/// `execCommand` hangs off `HTMLDocument` rather than `Document`.
fn exec<'a>(document: &'a Document, command: &str, value: Option<&str>) -> &'a HtmlDocument {
    let commands: &HtmlDocument = document.unchecked_ref();
    let _ = commands.exec_command_with_show_ui_and_value(command, false, value.unwrap_or(""));
    commands
}

/// Moves the list item holding the caret one level deeper, or shallower.
///
/// The browser cannot help here: `execCommand("indent")` refuses to restructure
/// the element it was given as the editing root, and that root is the list
/// itself. Moving the `li` by hand carries the caret with it, because the text
/// node the selection points at moves along with the item.
fn reindent(document: &Document, outdent: bool) {
    let Some(item) = caret_item(document) else {
        return;
    };

    // Where the caret sits, so it can be put back afterwards. Moving an item
    // re-parents its text nodes without replacing them, so the same node and
    // offset still describe the same spot once the move is done.
    let caret = document
        .get_selection()
        .ok()
        .flatten()
        .and_then(|selection| Some((selection.focus_node()?, selection.focus_offset())));

    if outdent {
        outdent_item(&item);
    } else {
        indent_item(document, &item);
    }

    if let Some((node, offset)) = caret {
        restore_caret(document, &node, offset);
    }
}

fn restore_caret(document: &Document, node: &Node, offset: u32) -> Option<()> {
    let selection = document.get_selection().ok()??;
    let range = document.create_range().ok()?;

    range.set_start(node, offset).ok()?;
    range.collapse_with_to_start(true);
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()?;
    Some(())
}

/// Nests the item under the one before it.
fn indent_item(document: &Document, item: &Element) -> Option<()> {
    // An item can only nest under one that precedes it, in AsciiDoc as in
    // HTML, so the first item of a list has nothing to nest under.
    let previous = previous_item(item)?;
    let list = item.parent_element()?;

    let nested = match child_list(&previous) {
        Some(existing) => existing,
        None => {
            let created = document.create_element(&list.tag_name()).ok()?;
            previous.append_child(&created).ok()?;
            created
        }
    };

    nested.append_child(item).ok()?;
    Some(())
}

/// Lifts the item out to its parent's level.
fn outdent_item(item: &Element) -> Option<()> {
    let list = item.parent_element()?;
    let parent_item = list.parent_element()?.closest("li").ok()??;
    let outer = parent_item.parent_element()?;

    // Items below this one were deeper than it and must stay that way, so they
    // follow it down a level.
    let following: Vec<Element> = siblings_after(item);
    if !following.is_empty() {
        let sub = match child_list(item) {
            Some(existing) => existing,
            None => {
                let created = item
                    .owner_document()?
                    .create_element(&list.tag_name())
                    .ok()?;
                item.append_child(&created).ok()?;
                created
            }
        };

        for sibling in following {
            sub.append_child(&sibling).ok()?;
        }
    }

    outer
        .insert_before(item, parent_item.next_sibling().as_ref())
        .ok()?;

    // The list it came from may now be empty.
    if list.query_selector("li").ok().flatten().is_none() {
        match list.parent_element() {
            // The renderer wraps a nested list in a div; drop that too.
            Some(wrapper) if wrapper.tag_name().eq_ignore_ascii_case("div") => wrapper.remove(),
            _ => list.remove(),
        }
    }

    Some(())
}

/// The list nested inside an item, seeing through the renderer's wrapper.
fn child_list(item: &Element) -> Option<Element> {
    item.query_selector("ul, ol").ok()?
}

/// The item's following siblings, in order.
fn siblings_after(item: &Element) -> Vec<Element> {
    let mut out = Vec::new();
    let mut sibling = item.next_element_sibling();

    while let Some(candidate) = sibling {
        sibling = candidate.next_element_sibling();
        if candidate.tag_name().eq_ignore_ascii_case("li") {
            out.push(candidate);
        }
    }

    out
}

/// The list item the caret sits in.
pub(crate) fn caret_item(document: &Document) -> Option<Element> {
    let selection = document.get_selection().ok()??;
    let node = selection.focus_node()?;

    let element = match node.node_type() {
        Node::ELEMENT_NODE => node.unchecked_into::<Element>(),
        _ => node.parent_element()?,
    };

    element.closest("li").ok()?
}

pub(crate) fn selected_list_item(document: &Document) -> Option<crate::list_edit::ListSelection> {
    let active = focused(document).or_else(|| {
        document
            .active_element()
            .filter(|active| active.has_attribute(TASK_CHECKBOX))?
            .closest(&format!("[{LIST_PREFIX}]"))
            .ok()?
    })?;
    if active.has_attribute(DESCRIPTION_DEFINITION)
        || active.has_attribute(DESCRIPTION_TERM_SNAPSHOT)
    {
        return None;
    }
    let item = if active.has_attribute(LIST_PREFIX) {
        // A projected paragraph is its own host. During focusin the
        // browser may still be updating the document selection.
        active.closest("li").ok()??
    } else if is_list(&active) {
        caret_item(document).filter(|item| active.contains(Some(item)))?
    } else {
        return None;
    };
    list_item_selection(&item)
}

fn task_checkbox_control(event: &Event) -> Option<web_sys::HtmlInputElement> {
    let target: Node = event.target()?.unchecked_into();
    if target.node_type() != Node::ELEMENT_NODE {
        return None;
    }
    let element: Element = target.unchecked_into();
    (element.tag_name() == "INPUT" && element.has_attribute(TASK_CHECKBOX))
        .then(|| element.unchecked_into())
}

fn sync_task_checkbox(
    document: &Document,
    checkbox: &web_sys::HtmlInputElement,
    source: RwSignal<String>,
    commit_structure: &impl Fn(String, String, Option<usize>, Option<usize>),
) {
    let done = checkbox.checked();
    let original = checkbox.get_attribute("data-item-complete").as_deref() == Some("1");
    let previous = source.get_untracked();
    let visible_line = checkbox
        .closest(&format!("[{LIST_PREFIX}]"))
        .ok()
        .flatten()
        .and_then(|label| attr(&label, LINE));
    let unmapped = || "The selected task no longer maps to this list.".to_owned();
    let edit = checkbox
        .closest("li")
        .ok()
        .flatten()
        .and_then(|item| list_item_selection(&item))
        .ok_or_else(unmapped)
        .and_then(|selection| {
            let edit = crate::list_edit::set_item_task(&previous, &selection, Some(done))?;
            if visible_line.is_some() && edit.focus_line == visible_line {
                Ok(edit)
            } else {
                Err(unmapped())
            }
        });
    match edit {
        Ok(edit) if previous != edit.source => {
            let focused = document
                .active_element()
                .is_some_and(|active| active == *checkbox.unchecked_ref::<Element>());
            commit_structure(previous, edit.source, edit.focus_line, edit.focus_line);
            if focused
                && let Some(line) = edit.focus_line
                && let Some(content) = content_of(document)
                && let Ok(Some(control)) = content.query_selector(&format!(
                    "[{LIST_PREFIX}][{LINE}=\"{line}\"] input[{TASK_CHECKBOX}]"
                ))
            {
                let _ = control.unchecked_ref::<web_sys::HtmlElement>().focus();
            }
        }
        Ok(_) => {}
        Err(message) => {
            checkbox.set_checked(original);
            let _ = checkbox.set_attribute("title", &message);
        }
    }
}

pub(crate) fn list_item_selection(item: &Element) -> Option<crate::list_edit::ListSelection> {
    use crate::list_edit::{ListSelection, ListStep};
    let mut host = item.parent_element().filter(is_list)?;
    if host.matches(".qlist > ol").ok()? {
        return None;
    }
    while let Some(parent) = direct_list_parent(&host)
        .and_then(|item| item.parent_element().filter(is_list))
        .filter(|parent| !parent.matches(".qlist > ol").unwrap_or(true))
    {
        host = parent;
    }
    let list_line = attr(&host, LINE)
        .or_else(|| host.parent_element().and_then(|wrapper| line_of(&wrapper)))?;
    let mut item = item.clone();
    let mut path = Vec::new();
    let mut child_list = None;
    loop {
        let list = item.parent_element().filter(is_list)?;
        let siblings = select(&list, &format!(":scope > li:not([{PENDING}])"));
        path.push(ListStep {
            item: siblings.iter().position(|candidate| candidate == &item)?,
            items: siblings.len(),
            child_list,
        });
        if list == host {
            path.reverse();
            return Some(ListSelection { list_line, path });
        }
        let parent_item = direct_list_parent(&list)?;
        child_list = Some(
            direct_nested_lists(&parent_item)
                .iter()
                .position(|candidate| candidate == &list)?,
        );
        item = parent_item;
    }
}

fn direct_nested_lists(item: &Element) -> Vec<Element> {
    select(
        item,
        ":scope > :is(ul, ol), :scope > :is(.ulist, .olist) > :is(ul, ol)",
    )
}

fn direct_list_parent(list: &Element) -> Option<Element> {
    let parent = list.parent_element()?;
    let item = if parent.matches(".ulist, .olist").ok()? {
        parent.parent_element()?
    } else {
        parent
    };
    (item.tag_name() == "LI").then_some(item)
}

pub(crate) fn focus_list_item(
    document: &Document,
    selection: &crate::list_edit::ListSelection,
) -> Option<()> {
    let mut list = block_at(document, selection.list_line)
        .filter(is_list)
        .or_else(|| {
            let line = selection.list_line;
            content_of(document)?
                .query_selector(&format!("[data-source-line=\"{line}\"] > :is(ul, ol)"))
                .ok()?
        })?;
    for step in &selection.path {
        let siblings = select(&list, ":scope > li");
        let item = siblings.get(step.item)?;
        if let Some(child_list) = step.child_list {
            list = direct_nested_lists(item).get(child_list)?.clone();
        } else {
            let paragraph = item
                .query_selector(":scope > p")
                .ok()?
                .unwrap_or_else(|| item.clone());
            return focus_end(document, &paragraph);
        }
    }
    None
}

pub(crate) fn select_list_item_text(
    document: &Document,
    selection: &crate::list_edit::ListSelection,
) -> Option<()> {
    focus_list_item(document, selection)?;
    let active = document.active_element()?;
    // Projected list items have their own host. Avoid selecting an entire
    // list if it can be edited directly.
    if active.has_attribute(LIST_PREFIX) {
        select_contents(document, &active)?;
    }
    Some(())
}

fn insert_projected_list_item(
    document: &Document,
    block: &Element,
    source: RwSignal<String>,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Option<()> {
    use crate::list_edit;

    let selection = selected_list_item(document)?;
    let range = document.get_selection().ok()??.get_range_at(0).ok()?;
    if range.collapsed() && block.contains(Some(&range.start_container().ok()?)) {
        let left = document.create_range().ok()?;
        let right = document.create_range().ok()?;
        left.select_node_contents(block).ok()?;
        right.select_node_contents(block).ok()?;
        let start = range.start_container().ok()?;
        let offset = range.start_offset().ok()?;
        left.set_end(&start, offset).ok()?;
        right.set_start(&start, offset).ok()?;
        let left_content = left.clone_contents().ok()?;
        let right_content = right.clone_contents().ok()?;
        let left = inline::block_text(&inline::from_node(&left_content));
        let right = inline::block_text(&inline::from_node(&right_content));
        if !left.trim().is_empty() && !right.trim().is_empty() {
            let previous = source.get_untracked();
            if let Ok(edit) =
                list_edit::split_item(&previous, &selection, attr(block, LINE)?, &left, &right)
            {
                commit(previous, edit.source, attr(block, LINE), edit.focus_line);
                return Some(());
            }
        }
    }
    let after = caret_offset(document, block)? != 0;
    start_draft_item(document, &block.closest("li").ok()??, after, attr(block, LINE)?)
}

/// Like an empty paragraph, a new bullet must never save placeholder words.
/// Keep its relationship to the real item until the first input event.
fn start_draft_item(document: &Document, item: &Element, after: bool, line: usize) -> Option<()> {
    let text = insert_item_paragraph(document, item, after, None)?;
    text.parent_element()?.set_attribute(PENDING, "").ok()?;
    text.set_attribute(DRAFT_ITEM, if after { "after" } else { "before" }).ok()?;
    text.set_attribute(LIST_PREFIX, "").ok()?;
    text.set_attribute(LINE, &line.to_string()).ok()?;
    text.set_attribute("contenteditable", "true").ok()?;
    focus(document, &text);
    Some(())
}

fn draft_neighbor(label: &Element) -> Option<(crate::list_edit::ListSelection, bool)> {
    let item = label.parent_element()?;
    let after = label.get_attribute(DRAFT_ITEM).as_deref() == Some("after");
    let neighbor = if after { previous_item(&item) } else { item.next_element_sibling() }?;
    Some((list_item_selection(&neighbor)?, after))
}

fn leave_empty_item(document: &Document, item: &Element, source: RwSignal<String>) -> Option<()> {
    let list = item.parent_element().filter(is_list)?;
    if let Some(owner) = direct_list_parent(&list) {
        if item.has_attribute(PENDING) {
            start_draft_item(document, &owner, true, attr(&first_list_paragraph(&owner)?, LINE)?)?;
            item.remove();
        } else {
            outdent_item(item)?;
        }
        return Some(());
    }

    // Both whole-list and individual-item hosts can have a temporary empty
    // sibling. Exclude it from the path used to look up the real list.
    let prior = previous_item(item);
    let neighbor = prior.clone().or_else(|| item.next_element_sibling())?;
    let after = prior.is_some();
    item.set_attribute(PENDING, "").ok()?;
    let selection = list_item_selection(&neighbor)?;
    let line = source.with_untracked(|current| {
        crate::list_edit::draft_paragraph_line(current, &selection, after)
    })?;
    // Keep both halves of a compact list in place while the writer
    // decides whether to type. Only split the real list on first input.
    let paragraph = pending_paragraph(document, line)?;
    paragraph.set_attribute(DRAFT_EXIT, "").ok()?;
    item.set_text_content(None);
    item.set_attribute("contenteditable", "false").ok()?;
    item.set_attribute("style", "list-style:none;margin-left:-1.25em").ok()?;
    item.append_child(&paragraph).ok()?;
    focus(document, &paragraph);
    Some(())
}

fn insert_authored_line_break(document: &Document, block: &Element) -> Option<()> {
    let selection = document.get_selection().ok()??;
    let range = selection.get_range_at(0).ok()?;
    if !block.contains(Some(&range.common_ancestor_container().ok()?)) {
        return None;
    }
    let line_break = document.create_element("br").ok()?;
    line_break.set_attribute(inline::HARD_BREAK, " +\n").ok()?;
    range.delete_contents().ok()?;
    range.insert_node(&line_break).ok()?;

    let tail = document.create_range().ok()?;
    tail.select_node_contents(block).ok()?;
    tail.set_start_after(&line_break).ok()?;
    let remaining = tail.clone_contents().ok()?;
    if inline::to_asciidoc(&inline::from_node(&remaining)).is_empty()
        && block
            .query_selector(&format!("[{}]", inline::TERMINAL_BREAK))
            .ok()?
            .is_none()
    {
        // Chrome needs a second break to place the caret after the last real
        // one. The second is a browser aid and never writes back to source.
        let terminal = document.create_element("br").ok()?;
        terminal.set_attribute(inline::TERMINAL_BREAK, "").ok()?;
        range.set_start_after(&line_break).ok()?;
        range.collapse_with_to_start(true);
        range.insert_node(&terminal).ok()?;
    }
    range.set_start_after(&line_break).ok()?;
    range.collapse_with_to_start(true);
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()
}

/// Starts a sibling beside the item at the caret. An empty new item has no
/// source representation until the writer types into it.
pub fn insert_list_item(document: &Document, after: bool) -> Option<()> {
    let host = focused(document)?;
    if host.has_attribute(LIST_PREFIX) && selected_list_item(document).is_some() {
        return start_draft_item(document, &host.closest("li").ok()??, after, attr(&host, LINE)?);
    }
    if !is_list(&host) {
        return None;
    }
    let item = caret_item(document).filter(|item| host.contains(Some(item)))?;
    let paragraph = insert_item_paragraph(document, &item, after, None)?;
    let _ = place_caret(document, &paragraph);
    Some(())
}

/// Splits only the principal paragraph, keeping the original item's children.
/// Returns whether any existing text moved to the new item.
fn split_list_item(document: &Document) -> Option<bool> {
    let item = caret_item(document)?;
    let paragraph = item.query_selector(":scope > p").ok()??;
    let selection = document.get_selection().ok()??;
    let node = selection.focus_node()?;
    if !selection.is_collapsed() || !paragraph.contains(Some(&node)) || !list::has_label(&paragraph)
    {
        return None;
    }

    let offset = selection.focus_offset();
    let range = document.create_range().ok()?;
    range.select_node_contents(&paragraph).ok()?;
    range.set_end(&node, offset).ok()?;
    let prefix = range.clone_contents().ok()?;
    if !list::has_label(&prefix) {
        insert_list_item(document, false)?;
        return Some(false);
    }

    range.select_node_contents(&paragraph).ok()?;
    range.set_start(&node, offset).ok()?;
    let tail = range.clone_contents().ok()?;
    if inline::block_text(&inline::from_node(&tail)).is_empty() {
        insert_list_item(document, true)?;
        return Some(false);
    }

    list::keep_leading_space(&tail);
    let next = insert_item_paragraph(document, &item, true, Some(&tail))?;
    if range.delete_contents().is_err() {
        next.parent_element()?.remove();
        return None;
    }
    let _ = place_caret(document, &next);
    Some(true)
}

fn insert_item_paragraph(
    document: &Document,
    item: &Element,
    after: bool,
    content: Option<&Node>,
) -> Option<Element> {
    let list = item.parent_element().filter(is_list)?;
    let next = document.create_element("li").ok()?;
    let paragraph = document.create_element("p").ok()?;
    if let Some(content) = content {
        paragraph.append_child(content).ok()?;
    } else {
        let line_break = document.create_element("br").ok()?;
        paragraph.append_child(&line_break).ok()?;
    }
    next.append_child(&paragraph).ok()?;
    let reference = if after {
        // A browser can leave a nested list next to its item. Insert after
        // that subtree as well, so it still belongs to the old item.
        siblings_after(item).into_iter().next().map(Into::into)
    } else {
        Some(item.clone().into())
    };
    list.insert_before(&next, reference.as_ref()).ok()?;
    Some(paragraph)
}

fn previous_item(item: &Element) -> Option<Element> {
    let mut sibling = item.previous_element_sibling();

    while let Some(candidate) = sibling {
        if candidate.tag_name().eq_ignore_ascii_case("li") {
            return Some(candidate);
        }
        sibling = candidate.previous_element_sibling();
    }

    None
}

/// Re-casts the focused block as a heading of `level`, or as body text.
///
/// A paragraph folded into a heading loses its line breaks — a heading is a
/// single line — so this always re-renders rather than trying to patch the
/// existing DOM.
pub fn set_level<R>(
    document: &Document,
    source: RwSignal<String>,
    level: Option<usize>,
    rerender: &R,
) -> Result<(), String>
where
    R: Fn(Option<usize>),
{
    let Some(block) = document
        .active_element()
        .filter(|block| block.has_attribute(LINE) && !block.has_attribute(LIST_PREFIX))
    else {
        return Ok(());
    };
    let Some(start) = attr(&block, LINE) else {
        return Ok(());
    };
    if let Some(level) = level
        && block.has_attribute(HEADING_PREFIX)
    {
        let current = source.get_untracked();
        let updated = crate::section_styles::change_level(&current, start, level)?;
        if current != updated {
            source.set(updated);
            rerender(Some(start));
        }
        return Ok(());
    }
    let end = attr(&block, END).unwrap_or(start);

    let text = if level.is_some() {
        serialize_for_one_line(&block)
    } else {
        serialize(&block)
    };
    let text = source::as_block(&text, level);
    source.set(source::replace(
        &source.get_untracked(),
        LineRange { start, end },
        &text,
    ));

    rerender(Some(start));
    Ok(())
}

/// Re-casts the focused block as a list of `marker`, or back into body text.
pub fn set_list<R>(
    document: &Document,
    source: RwSignal<String>,
    marker: Option<char>,
    rerender: &R,
) where
    R: Fn(Option<usize>),
{
    let Some(block) = document.active_element().filter(|block| {
        block.has_attribute(LINE)
            && !block.has_attribute(TITLE)
            && !block.has_attribute(LEAD)
            && !block.has_attribute(LIST_PREFIX)
    }) else {
        return;
    };
    let Some(start) = attr(&block, LINE) else {
        return;
    };
    let end = attr(&block, END).unwrap_or(start);
    let keep_at_end = marker.is_some()
        && !is_list(&block)
        && document
            .get_selection()
            .ok()
            .flatten()
            .is_some_and(|selection| selection.is_collapsed())
        && caret_offset(document, &block).is_some_and(|offset| {
            offset == inline::to_asciidoc(&inline::from_node(&block)).trim().len()
        });

    let text = if marker.is_some() {
        serialize_for_one_line(&block)
    } else {
        serialize(&block)
    };
    let text = source::as_list(&text, marker);
    source.set(source::replace(
        &source.get_untracked(),
        LineRange { start, end },
        &text,
    ));

    rerender(Some(start));
    if keep_at_end
        && let Some(item) = focused(document)
            .filter(is_list)
            .and_then(|list| list.query_selector(":scope > li > p").ok().flatten())
    {
        let _ = focus_end(document, &item);
    }
}

/// Placeholder for a title that has just been added, selected so that the
/// first keystroke replaces it.
const NEW_TITLE: &str = "Title";

/// Labels the focused block as an admonition, or takes the label away.
///
/// What is rendered never contains the label, so the block's text can simply
/// be written back out under a different one — or under none.
pub fn set_admonition<R>(
    document: &Document,
    source: RwSignal<String>,
    label: Option<&str>,
    rerender: &R,
) where
    R: Fn(Option<usize>),
{
    let Some(block) = focused(document) else {
        return;
    };
    // Only body text can take a label, and only an admonition can lose one.
    if !matches!(kind_of(&block), Kind::Body | Kind::Admonition(_)) {
        return;
    }

    let Some(start) = attr(&block, LINE) else {
        return;
    };
    let end = attr(&block, END).unwrap_or(start);

    let text = serialize(&block);
    let replacement = match label {
        Some(label) => format!("{label}: {text}"),
        None => text,
    };

    source.set(source::replace(
        &source.get_untracked(),
        LineRange { start, end },
        &replacement,
    ));

    rerender(Some(start));
}

/// Gives the focused block a title, and puts the caret in it.
pub fn add_title<R>(document: &Document, source: RwSignal<String>, rerender: &R)
where
    R: Fn(Option<usize>),
{
    let Some(block) = focused(document) else {
        return;
    };
    let Some(line) = attr(&block, LINE) else {
        return;
    };

    source.set(source::insert_line(
        &source.get_untracked(),
        line,
        &source::as_title(NEW_TITLE),
    ));

    rerender(Some(line));

    // Select the placeholder rather than leaving a caret beside it: the point
    // of adding a title is to type one.
    if let Some(title) = block_at(document, line) {
        select_contents(document, &title);
    }
}

/// Takes the title away from the focused block.
pub fn remove_title<R>(document: &Document, source: RwSignal<String>, rerender: &R)
where
    R: Fn(Option<usize>),
{
    let Some(block) = focused(document) else {
        return;
    };
    let Some(line) = title_line_of(&block) else {
        return;
    };

    source.set(source::remove_line(&source.get_untracked(), line));

    // The block itself has moved up into the line the title occupied.
    rerender(Some(line));
}

/// Indents or outdents the focused list item, as tab does.
pub fn reindent_focused(
    document: &Document,
    source: RwSignal<String>,
    outdent: bool,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
) -> Result<(), String> {
    let missing = "Place the cursor inside a list item first.";
    let block = focused(document).ok_or(missing)?;
    if is_list(&block) {
        let content = content_of(document).ok_or(missing)?;
        reindent(document, outdent);
        sync_block(&block, &content, source);
        return Ok(());
    }
    let selection = selected_list_item(document).ok_or(missing)?;
    let previous = source.get_untracked();
    let edit = crate::list_edit::reindent_item(&previous, &selection, outdent)?;
    // The edit replaces the old DOM. Restore the visual offset rather than
    // counting list markers, expanded attributes or inline formatting bytes.
    let caret = (|| {
        let selected = document.get_selection().ok()??;
        let node = selected.focus_node()?;
        if !block.contains(Some(&node)) {
            return None;
        }
        let prefix = document.create_range().ok()?;
        prefix.select_node_contents(&block).ok()?;
        prefix.set_end(&node, selected.focus_offset()).ok()?;
        let fragment = prefix.clone_contents().ok()?;
        Some((
            fragment.text_content()?.encode_utf16().count(),
            fragment.query_selector_all("br").ok()?.length() as usize,
        ))
    })();
    commit(previous, edit.source, attr(&block, LINE), edit.focus_line);
    if let Some(target) = edit.selection
        && focus_list_item(document, &target).is_some()
        && let Some((offset, breaks)) = caret
        && let Some(item) = caret_item(document)
        && let Some(paragraph) = first_list_paragraph(&item)
    {
        let _ = restore_visual_caret(document, &paragraph, offset, breaks);
    }
    Ok(())
}

fn focused(document: &Document) -> Option<Element> {
    document
        .active_element()
        .filter(|block| block.has_attribute(LINE))
}

fn block_at(document: &Document, line: usize) -> Option<Element> {
    content_of(document)?
        .query_selector(&format!("[{LINE}=\"{line}\"]"))
        .ok()?
}

fn content_of(document: &Document) -> Option<Element> {
    document.get_element_by_id("content")
}

/// Focuses `element` with all of its text selected.
fn select_contents(document: &Document, element: &Element) -> Option<()> {
    let html: &web_sys::HtmlElement = element.unchecked_ref();
    let _ = html.focus();

    let selection = document.get_selection().ok()??;
    let range = document.create_range().ok()?;
    range.select_node_contents(element).ok()?;
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()?;
    Some(())
}

/// Splits a paragraph at the caret, or starts a new paragraph after a heading.
fn split_block<R>(
    document: &Document,
    content: &Element,
    block: &Element,
    source: RwSignal<String>,
    rerender: &R,
    notice: RwSignal<Option<String>>,
) where
    R: Fn(Option<usize>),
{
    let Some(start) = attr(block, LINE) else {
        return;
    };
    let end = attr(block, END).unwrap_or(start);
    let text = serialize(block);

    // A title belongs to the block below it; splitting it would put a stray
    // paragraph between the two. A table cell has no line to split at all,
    // and a verbatim block takes the line break as content.
    if block.has_attribute(QUOTED_SUFFIX)
        || block.has_attribute(MARKDOWN_QUOTE)
        || matches!(
            kind_of(block),
            Kind::Title | Kind::Table { .. } | Kind::Verbatim
        )
    {
        return;
    }

    // Splitting a heading would produce a second heading; a new paragraph
    // under it is what pressing Enter there is actually asking for.
    let offset = if attr(block, LEVEL).unwrap_or(0) > 0 {
        text.len()
    } else {
        caret_offset(document, block)
            .unwrap_or(text.len())
            .min(text.len())
    };

    if !text.is_char_boundary(offset) {
        return;
    }
    // A paragraph boundary takes the place of a hard break at the caret.
    // Leaving the marker on its own line would turn it into block syntax.
    let break_at_caret = hard_break_at_offset(document, block, &text, offset);
    let (before, after) = break_at_caret.as_ref().map_or_else(
        || text.split_at(offset),
        |(_, start, end)| (&text[..*start], &text[*end..]),
    );

    if block.has_attribute(EXAMPLE_TEXT) {
        // A byte offset into the complete projection can land inside a closing
        // delimiter. Balance the formatting on each side of the visible caret.
        let fragments = break_at_caret
            .is_none()
            .then(|| inline_parts_at_caret(document, block))
            .flatten();
        let (left, right) = fragments.as_ref().map_or_else(
            || (before.trim_end(), after.trim_start()),
            |(left, right)| (left.as_str(), right.as_str()),
        );
        let range = LineRange { start, end };
        if right.is_empty() || left.is_empty() {
            start_pending_example_paragraph(document, block, range, left.is_empty());
        } else {
            let current = source.get_untracked();
            use crate::block_properties::ExampleTextChange;
            if let Some((edited, focus)) = crate::block_properties::edit_example_text(
                &current, range, ExampleTextChange::Split { before: left, after: right },
            ) {
                source.set(edited);
                rerender(Some(focus));
            } else {
                notice.set(Some("This position could not be split safely. Try between two sentences.".into()));
            }
        }
        return;
    }

    if break_at_caret.is_none()
        && kind_of(block) == Kind::Body
        && block.has_attribute(END)
        && let Some((left, right)) = inline_parts_at_caret(document, block)
        && !left.is_empty() && !right.is_empty()
        && (left != before.trim_end() || right != after.trim_start())
    {
        let current = source.get_untracked();
        if let Some((edited, focus)) = crate::block_properties::split_paragraph(
            &current, LineRange { start, end }, &left, &right,
        ) {
            source.set(edited);
            rerender(Some(focus));
        } else {
            notice.set(Some("This position could not be split safely. Try outside the formatted text.".into()));
        }
        return;
    }

    if after.trim().is_empty() {
        // Nothing to carry down, so there is no block to render yet. Give the
        // caret somewhere to live and let the first keystroke create the source.
        start_pending_block(document, content, block, LineRange { start, end });
        return;
    }

    let before = before.trim_end();
    let before = if block.has_attribute(LEAD) {
        admonition_source(block, before)
    } else {
        before.to_string()
    };
    let replacement = format!("{before}\n\n{}", after.trim_start());
    source.set(source::replace(
        &source.get_untracked(),
        LineRange { start, end },
        &replacement,
    ));

    rerender(Some(start + before.split('\n').count() + 1));
}

/// Adds an empty paragraph that has no source behind it yet.
fn start_pending_block(document: &Document, content: &Element, after: &Element, range: LineRange) {
    let Some(paragraph) = pending_paragraph(document, range.end + 2) else {
        return;
    };

    // A rendered block sits inside a wrapper of its own — `<div
    // class="paragraph">` — and the new paragraph belongs after that wrapper
    // rather than inside it. A paragraph added at the end of the document has
    // no wrapper yet, so climbing would step over the content altogether and
    // leave the new block outside the document.
    let wrapper = if after.has_attribute(LEAD) {
        after
            .closest(".admonitionblock[data-source-line]")
            .ok()
            .flatten()
    } else {
        after
            .parent_element()
            .filter(|parent| !parent.is_same_node(Some(content)))
    }
    .unwrap_or_else(|| after.clone());
    let container = wrapper.parent_element().unwrap_or_else(|| content.clone());
    let _ = container.insert_before(&paragraph, wrapper.next_sibling().as_ref());

    focus(document, &paragraph);
}

fn start_pending_example_paragraph(document: &Document, body: &Element, range: LineRange, before: bool) {
    let line = if before { range.start } else { range.end + 2 };
    let existing = if before { body.previous_element_sibling() } else { body.next_element_sibling() };
    let existing = existing.filter(|item| attr(item, PENDING_EXAMPLE_START) == Some(range.start));
    let paragraph = if let Some(existing) = existing {
        existing
    } else if let Some(pending) = pending_paragraph(document, line) {
        // The compound example is only created when the writer enters text.
        let _ = pending.set_attribute(PENDING_EXAMPLE_START, &range.start.to_string());
        let _ = pending.set_attribute(PENDING_EXAMPLE_END, &range.end.to_string());
        if before {
            let _ = body.before_with_node_1(&pending);
        } else {
            let _ = body.after_with_node_1(&pending);
        }
        pending
    } else {
        return;
    };
    // At the start of a paragraph Enter leaves the original text below the
    // empty paragraph. The writer can move up into the new space.
    if !before {
        focus(document, &paragraph);
    }
}

/// An empty paragraph with no source of its own.
///
/// It has a line but no end, which is what tells [`write_block`] to insert
/// rather than replace when the first keystroke arrives.
fn pending_paragraph(document: &Document, line: usize) -> Option<Element> {
    let paragraph = document.create_element("p").ok()?;

    let _ = paragraph.set_attribute("contenteditable", "true");
    let _ = paragraph.set_attribute(LINE, &line.to_string());
    let _ = paragraph.set_attribute(LEVEL, "0");
    let _ = paragraph.set_attribute(PENDING, "");
    // An empty block has no height to click on or place a caret in.
    let _ = paragraph.append_child(&document.create_element("br").ok()?.into());

    Some(paragraph)
}

/// Gives a blank document its first editable body paragraph without writing
/// any source until the writer types.
pub fn focus_document_body(document: &Document, source: &str) -> Option<()> {
    let content = content_of(document)?;
    let line = source::end_line(source);
    let pending = content.last_element_child().filter(|last| {
        attr(last, LINE) == Some(line)
            && attr(last, END).is_none()
            && last.has_attribute("contenteditable")
            && last.text_content().unwrap_or_default().trim().is_empty()
    });
    let paragraph = if let Some(pending) = pending {
        pending
    } else {
        let paragraph = pending_paragraph(document, line)?;
        content.append_child(&paragraph).ok()?;
        paragraph
    };
    focus(document, &paragraph);
    Some(())
}

/// Starts a paragraph at the end of the document, for a click below the last
/// block.
///
/// The last block would otherwise be the end of what can be written: a
/// document ending in a table, an image or a quote has nowhere to put the
/// caret after it, and Enter inside any of those means something else.
fn append_at_end(
    document: &Document,
    content: &Element,
    source: RwSignal<String>,
    ev: &web_sys::MouseEvent,
) -> Option<()> {
    // A click on anything the document rendered is that block's business.
    let target = ev.target()?.unchecked_into::<Node>();
    if target.node_type() == Node::ELEMENT_NODE
        && target
            .unchecked_ref::<Element>()
            .closest(&format!("[{LINE}]"))
            .ok()
            .flatten()
            .is_some()
    {
        return None;
    }

    if content
        .last_element_child()
        .is_some_and(|last| f64::from(ev.client_y()) <= last.get_bounding_client_rect().bottom())
    {
        return None;
    }

    // Taking the click stops the browser moving focus to the body, which would
    // end the edit that is only just starting.
    ev.prevent_default();

    source.with_untracked(|src| focus_document_body(document, src))
}

/// Whether a link can be written into this kind of block.
///
/// Anything with text can hold one; an image has none.
pub fn takes_links(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Image | Kind::Media { .. } | Kind::Equation | Kind::Diagram | Kind::Break { .. }
    )
}

/// The selection as it stands, and the text it covers.
///
/// The range is kept alive rather than measured: writing a link is a change
/// to the document, which every kind of block already knows how to write back
/// — so there is nothing to measure against, and lists and tables come along
/// without their markers and rows having to be accounted for.
pub fn selection_range(document: &Document) -> Option<(Range, String)> {
    let block = focused(document)?;
    if !takes_links(kind_of(&block)) {
        return None;
    }

    let selection = document.get_selection().ok()??;
    let range = selection.get_range_at(0).ok()?;

    Some((
        range.clone_range(),
        selection.to_string().as_string().unwrap_or_default(),
    ))
}

pub(crate) struct FormattedLinkSelection {
    pub(crate) label: String,
    fragment: web_sys::DocumentFragment,
}

/// A new link can take the formatting already selected by the writer.
/// Links, hard breaks, and inline objects cannot be nested inside that label.
pub(crate) fn formatted_link_selection(
    range: &Range,
) -> Result<Option<FormattedLinkSelection>, &'static str> {
    fn can_nest(node: &inline::Inline) -> bool {
        use inline::Inline::*;
        match node {
            Text(text) => !text.contains(['\n', '\r']),
            Strong(children)
            | Emphasis(children)
            | Code(children)
            | Delimited { children, .. }
            | Role { children, .. } => children.iter().all(can_nest),
            _ => false,
        }
    }

    let fragment = range
        .clone_contents()
        .map_err(|_| "Select the link text again.")?;
    let nodes = inline::from_node(&fragment);
    if !nodes.iter().all(can_nest) {
        return Err("Select text without an existing link, inline object, or line break.");
    }
    if nodes
        .iter()
        .all(|node| matches!(node, inline::Inline::Text(_)))
    {
        return Ok(None);
    }
    Ok(Some(FormattedLinkSelection {
        label: inline::to_asciidoc(&nodes),
        fragment,
    }))
}

/// Writes a link over what the range covers.
pub fn insert_link<R>(
    document: &Document,
    source: RwSignal<String>,
    range: &Range,
    url: &str,
    label: &str,
    formatted: Option<FormattedLinkSelection>,
    rerender: &R,
) -> Option<()>
where
    R: Fn(Option<usize>),
{
    let content = content_of(document)?;
    let anchored = range.common_ancestor_container().ok()?;
    let block = match anchored.node_type() {
        Node::ELEMENT_NODE => anchored.unchecked_into::<Element>(),
        _ => anchored.parent_element()?,
    }
    .closest(&format!("[{LINE}]"))
    .ok()??;

    let anchor = document.create_element("a").ok()?;
    anchor.set_attribute("href", url).ok()?;
    if let Some(selected) = formatted {
        anchor.append_child(&selected.fragment).ok()?;
    } else {
        anchor.set_text_content(Some(label));
    }

    range.delete_contents().ok()?;
    range.insert_node(&anchor).ok()?;

    // The block writes itself back as it always does, so a list keeps its
    // markers and a table its rows.
    sync_block(&block, &content, source);
    rerender(attr(&block, LINE));
    Some(())
}

pub fn insert_inline_markup(
    document: &Document,
    source: RwSignal<String>,
    range: &Range,
    markup: &crate::inline_authoring::InlineMarkup,
) -> Option<usize> {
    let content = content_of(document)?;
    write_inline_markup(document, &content, source, range, markup)
}

fn write_inline_markup(
    document: &Document,
    content: &Element,
    source: RwSignal<String>,
    range: &Range,
    markup: &crate::inline_authoring::InlineMarkup,
) -> Option<usize> {
    let (block, end_host) = selected_hosts(range)?;
    let kind = kind_of(&block);
    if block != end_host || !takes_inline_markup(kind) {
        return None;
    }
    if matches!(kind, Kind::List { .. }) {
        let item = |node: Node| {
            let element = if node.node_type() == Node::ELEMENT_NODE {
                node.unchecked_into::<Element>()
            } else {
                node.parent_element()?
            };
            element.closest("li > p").ok()?
        };
        if item(range.start_container().ok()?)? != item(range.end_container().ok()?)? {
            return None;
        }
    }
    let line = attr(&block, LINE)?;
    let token = document.create_element("span").ok()?;
    token
        .set_attribute(inline::PROTECTED_SOURCE, &markup.source)
        .ok()?;
    token.set_text_content(Some(&markup.display));
    range.delete_contents().ok()?;
    range.insert_node(&token).ok()?;
    sync_block(&block, content, source);
    Some(line)
}

/// Run the same serializer on a detached canvas to identify the native
/// location and attributes of an inline edit without moving the real caret.
pub(crate) fn probe_inline_markup(
    document: &Document,
    current: &str,
    range: &Range,
    markup: &crate::inline_authoring::InlineMarkup,
) -> Option<String> {
    let content = content_of(document)?;
    let draft: Element = content.clone_node_with_deep(true).ok()?.unchecked_into();
    let detached = copy_range(document, &content, &draft, range)?;
    let source = RwSignal::new(current.to_owned());
    let written = write_inline_markup(document, &draft, source, &detached, markup)
        .map(|_| source.get_untracked());
    source.dispose();
    written
}

/// Validate plus delimiters in their actual inline context. Standalone
/// words require boundaries, and adjacent pluses can change the delimiter.
pub(crate) fn inline_passthrough_fits(
    document: &Document,
    range: &Range,
    source: &str,
) -> Option<bool> {
    if !source.starts_with('+') {
        return Some(true);
    }
    let (host, end_host) = selected_hosts(range)?;
    if host != end_host {
        return Some(false);
    }
    let draft: Element = host.clone_node_with_deep(true).ok()?.unchecked_into();
    let selection = copy_range(document, &host, &draft, range)?;
    const MARKER: &str = "\u{e000}literal-passthrough-position\u{e001}";
    let marker = document.create_element("span").ok()?;
    marker
        .set_attribute(inline::PROTECTED_SOURCE, MARKER)
        .ok()?;
    selection.delete_contents().ok()?;
    selection.insert_node(&marker).ok()?;
    let written = serialize(&draft);
    let (before, after) = written.split_once(MARKER)?;
    if after.contains(MARKER) {
        return Some(false);
    }
    let candidate = format!("{before}{source}{after}");
    Some(crate::inline_authoring::literal_display_at(&candidate, before.len(), source).is_some())
}

fn copy_range(document: &Document, root: &Element, draft: &Element, range: &Range) -> Option<Range> {
    let matching_point = |mut node: Node| {
        let mut path = Vec::new();
        while node != *root.unchecked_ref::<Node>() {
            let mut index = 0;
            let mut sibling = node.previous_sibling();
            while let Some(previous) = sibling {
                index += 1;
                sibling = previous.previous_sibling();
            }
            path.push(index);
            node = node.parent_node()?;
        }
        node = draft.unchecked_ref::<Node>().clone();
        for index in path.into_iter().rev() {
            node = node.child_nodes().item(index)?;
        }
        Some(node)
    };
    let selection = document.create_range().ok()?;
    selection
        .set_start(
            &matching_point(range.start_container().ok()?)?,
            range.start_offset().ok()?,
        )
        .ok()?;
    selection
        .set_end(
            &matching_point(range.end_container().ok()?)?,
            range.end_offset().ok()?,
        )
        .ok()?;
    Some(selection)
}

pub(crate) fn figure_text_caret(
    document: &Document,
    source: &str,
) -> Option<crate::inline_image::FigureTextCaret> {
    let selection = document.get_selection().ok()??;
    if !selection.is_collapsed() {
        return None;
    }
    let caret = selection.focus_node()?;
    let paragraph = selection_host(&caret)?;
    if kind_of(&paragraph) != Kind::Body
        || paragraph.tag_name() != "P"
        || paragraph.closest("li, dt, dd, td, th").ok()?.is_some()
        || !content_of(document)?.contains(Some(paragraph.as_ref()))
    {
        return None;
    }
    let lines = LineRange {
        start: attr(&paragraph, LINE)?,
        end: attr(&paragraph, END)?,
    };
    let authored = source::text_of(source, lines);
    let authored = authored.trim_end();
    if serialize(&paragraph) != authored {
        return None;
    }

    let byte = exact_source_caret_offset(document, &paragraph, authored, serialize)?;
    Some(crate::inline_image::FigureTextCaret { lines, byte })
}

/// A detached marker preserves enclosing inline formatting while mapping
/// the visual caret into the exact serialized source.
pub(crate) fn exact_source_caret_offset(
    document: &Document,
    host: &Element,
    authored: &str,
    write: impl Fn(&Element) -> String,
) -> Option<usize> {
    let selection = document.get_selection().ok()??;
    if !selection.is_collapsed() {
        return None;
    }
    let mut path = Vec::new();
    let mut node = selection.focus_node()?;
    while node != *host.unchecked_ref::<Node>() {
        let mut index = 0;
        let mut sibling = node.previous_sibling();
        while let Some(previous) = sibling {
            index += 1;
            sibling = previous.previous_sibling();
        }
        path.push(index);
        node = node.parent_node()?;
    }
    let draft: Element = host.clone_node_with_deep(true).ok()?.unchecked_into();
    let mut node = draft.unchecked_ref::<Node>().clone();
    for index in path.into_iter().rev() {
        node = node.child_nodes().item(index)?;
    }
    const MARKER: &str = "\u{e000}source-caret\u{e001}";
    if authored.contains(MARKER) {
        return None;
    }
    let point = document.create_range().ok()?;
    point.set_start(&node, selection.focus_offset()).ok()?;
    point.collapse_with_to_start(true);
    let marker = document.create_element("span").ok()?;
    marker
        .set_attribute(inline::PROTECTED_SOURCE, MARKER)
        .ok()?;
    point.insert_node(&marker).ok()?;
    let serialized = write(&draft);
    let (left, right) = serialized.split_once(MARKER)?;
    (authored.get(..left.len()) == Some(left) && authored.get(left.len()..) == Some(right))
        .then_some(left.len())
}

pub(crate) fn inline_macro_lines(range: &Range) -> Option<LineRange> {
    let (host, end_host) = selected_hosts(range)?;
    if host != end_host {
        return None;
    }
    let start = attr(&host, LINE)?;
    let end = attr(&host, END)?;
    Some(LineRange { start, end })
}

pub(crate) fn inline_macro_occurrence(
    range: &Range,
    raw: &str,
) -> Option<crate::inline_authoring::InlineOccurrence> {
    let lines = inline_macro_lines(range)?;
    let (host, _) = selected_hosts(range)?;
    let container = range.start_container().ok()?;
    let start = range.start_offset().ok()?;
    if range.end_container().ok()? != container
        || range.end_offset().ok()? != start.checked_add(1)?
    {
        return None;
    }
    let selected = container.child_nodes().item(start)?;
    let matches: Vec<_> = select(&host, "[data-edit-inline-macro]")
        .into_iter()
        .filter(|element| inline::macro_source(element).as_deref() == Some(raw))
        .collect();
    let occurrence = matches
        .iter()
        .position(|element| selected == *element.unchecked_ref::<Node>())?;
    Some(crate::inline_authoring::InlineOccurrence {
        lines,
        position: occurrence,
        displayed_matches: matches.len(),
    })
}

pub(crate) fn inline_image_position(
    range: &Range,
    original: &str,
) -> Option<crate::inline_image::InlineImagePosition> {
    use crate::inline_image::InlineImageHost;

    let (editor, end) = selected_hosts(range)?;
    let container = range.start_container().ok()?;
    if editor != end
        || container.node_type() != Node::ELEMENT_NODE
        || range.end_container().ok()? != container
        || range.end_offset().ok()? != range.start_offset().ok()?.checked_add(1)?
    {
        return None;
    }
    let parent: Element = container.unchecked_into();
    let direct = parent == editor;
    let direct_child = parent.parent_element().as_ref() == Some(&editor);
    let mut lines = LineRange {
        start: attr(&editor, LINE)?,
        end: attr(&editor, END)?,
    };
    let host = match kind_of(&editor) {
        Kind::Body
            if direct
                && editor.tag_name() == "P"
                && editor.closest("li, dt, dd, td, th").ok()?.is_none() =>
        {
            InlineImageHost::Paragraph
        }
        Kind::Heading(_)
            if direct || direct_child && parent.has_attribute(inline::GENERATED_HEADING_LINK) =>
        {
            InlineImageHost::Heading
        }
        Kind::Table { .. }
            if editor.has_attribute(STRUCTURAL_CELL)
                && (direct || direct_child && parent.matches("p.tableblock").ok()?) =>
        {
            let mut outer_table = editor.closest("table.tableblock").ok()??;
            while let Some(parent_table) = outer_table
                .parent_element()?
                .closest("table.tableblock")
                .ok()?
            {
                outer_table = parent_table;
            }
            let (table_line, row, cell) = table_cell_position(&editor)?;
            // Some cells edit a source row directly. Structural operations
            // still use the table's opening line as the owner identity.
            lines = LineRange::single(table_line);
            InlineImageHost::TableCell {
                outer_table_line: line_of(&outer_table)?,
                row,
                cell,
                paragraph_source_line: if editor.has_attribute(CELL_PARAGRAPH) {
                    Some(attr(&editor, CELL_TEXT_LINE)?)
                } else {
                    None
                },
            }
        }
        _ => return None,
    };
    let node = parent.child_nodes().item(range.start_offset().ok()?)?;
    let matching = select(&parent, ":scope > [data-edit-inline-macro]")
        .into_iter()
        .filter(|element| {
            element.get_attribute(inline::PROTECTED_SOURCE).as_deref() == Some(original)
        })
        .collect::<Vec<_>>();
    let occurrence = matching
        .iter()
        .position(|element| node == *element.unchecked_ref::<Node>())?;
    Some(crate::inline_image::InlineImagePosition {
        lines,
        occurrence,
        matching_images: matching.len(),
        host,
    })
}

pub fn takes_inline_markup(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Body
            | Kind::Heading(_)
            | Kind::Title
            | Kind::Admonition(_)
            | Kind::List { .. }
            | Kind::ListItemText
            | Kind::Table { .. }
    )
}

/// How far into the block's AsciiDoc text the caret sits.
///
/// Serialising the content *before* the caret gives the answer directly: the
/// same function that writes the block back out defines the mapping, so the
/// two can never disagree.
fn caret_offset(document: &Document, block: &Element) -> Option<usize> {
    let selection = document.get_selection().ok()??;
    let focus_node = selection.focus_node()?;

    offset_within(document, block, &focus_node, selection.focus_offset())
}

/// Serialising the content *before* a point gives its offset directly: the
/// same function that writes the block out defines the mapping, so the two
/// can never disagree.
fn offset_within(document: &Document, block: &Element, node: &Node, offset: u32) -> Option<usize> {
    let range = document.create_range().ok()?;
    range.set_start(block, 0).ok()?;
    range.set_end(node, offset).ok()?;

    serialized_prefix_len(&range)
}

fn serialized_prefix_len(range: &Range) -> Option<usize> {
    let fragment = range.clone_contents().ok()?;
    Some(
        inline::to_asciidoc(&inline::from_node(&fragment))
            .trim_start()
            .len(),
    )
}

fn hard_break_at_offset(
    document: &Document,
    block: &Element,
    text: &str,
    offset: usize,
) -> Option<(Element, usize, usize)> {
    let breaks = select(block, &format!("br[{}]", inline::HARD_BREAK));
    let range = document.create_range().ok()?;
    range.set_start(block, 0).ok()?;

    for line_break in breaks {
        range.set_end_before(&line_break).ok()?;
        let start = serialized_prefix_len(&range)?;
        let token = line_break.get_attribute(inline::HARD_BREAK)?;
        let full_end = start + token.len();
        // Deleting all text after a break makes its continuation whitespace
        // terminal, which the block serializer trims.
        let written = if full_end > text.len() {
            token.split('\n').next().unwrap_or_default()
        } else {
            &token
        };
        let end = start + written.len();
        if (offset == start || offset == end || offset == full_end)
            && text.get(start..end) == Some(written)
        {
            return Some((line_break, start, end));
        }
    }
    None
}

fn join_markdown_quote_break(document: &Document, block: &Element, forward: bool) -> Option<()> {
    let selection = document.get_selection().ok()??;
    if !selection.is_collapsed() || !block.contains(selection.focus_node().as_ref()) {
        return None;
    }
    let offset = caret_offset(document, block)?;
    let (line_break, start, _) = hard_break_at_offset(document, block, &serialize(block), offset)?;
    if (offset == start) != forward {
        return None;
    }
    // Removing only the authored break keeps the adjacent space that Chrome
    // normally discards while joining its rendered lines.
    let caret = document.create_range().ok()?;
    caret.set_start_before(&line_break).ok()?;
    caret.collapse_with_to_start(true);
    if let Some(terminal) = line_break
        .next_sibling()
        .filter(|next| next.node_type() == Node::ELEMENT_NODE)
        .map(JsCast::unchecked_into::<Element>)
        && terminal.has_attribute(inline::TERMINAL_BREAK)
    {
        terminal.remove();
    }
    line_break.remove();
    selection.remove_all_ranges().ok()?;
    selection.add_range(&caret).ok()
}

/// A native list split creates its own item boundary. Drop a hard break at
/// that boundary before the browser moves it into one of the resulting items.
fn consume_list_break_at_caret(document: &Document) -> Option<()> {
    let selection = document.get_selection().ok()??;
    if !selection.is_collapsed() {
        return None;
    }
    let focus = selection.focus_node()?;
    let item = caret_item(document)?;
    let paragraph = item.query_selector(":scope > p").ok()??;
    if !paragraph.contains(Some(&focus)) {
        return None;
    }

    let offset = offset_within(document, &paragraph, &focus, selection.focus_offset())?;
    let (line_break, _, _) =
        hard_break_at_offset(document, &paragraph, &serialize(&paragraph), offset)?;
    line_break.remove();
    Some(())
}

/// Whether the caret sits on the block's first or last line.
fn at_edge(document: &Document, block: &Element, down: bool) -> bool {
    let Some(caret) = document
        .get_selection()
        .ok()
        .flatten()
        .and_then(|selection| selection.get_range_at(0).ok())
    else {
        return false;
    };

    at_visual_edge(document, block, &caret, down)
}

fn at_visual_edge(document: &Document, block: &Element, caret: &Range, down: bool) -> bool {
    let rect = caret.get_bounding_client_rect();
    if rect.height() == 0.0 {
        // A caret placed from script has no rectangle until the browser has
        // normalised it, which is precisely the case after arriving here from
        // the block above or below.
        return at_content_edge(document, block, caret, down);
    }

    // Half a line of slack: a block's own padding leaves the caret a little
    // short of its edge, while the line above is a whole line away.
    let slack = rect.height() / 2.0;
    let bounds = block.get_bounding_client_rect();

    if down {
        rect.bottom() >= bounds.bottom() - slack
    } else {
        rect.top() <= bounds.top() + slack
    }
}

/// Whether the caret is at the very start or end of the block's content,
/// judged by position rather than by where it was painted.
fn at_content_edge(document: &Document, block: &Element, caret: &Range, down: bool) -> bool {
    let Ok(content) = document.create_range() else {
        return false;
    };
    if content.select_node_contents(block).is_err() {
        return false;
    }

    match down {
        true => content
            .compare_boundary_points(Range::END_TO_END, caret)
            .is_ok_and(|order| order <= 0),
        false => content
            .compare_boundary_points(Range::START_TO_START, caret)
            .is_ok_and(|order| order >= 0),
    }
}

fn join_prose_at_caret(
    document: &Document,
    active: &Element,
    source: RwSignal<String>,
    commit: &impl Fn(String, String, Option<usize>, Option<usize>),
    forward: bool,
) -> Option<Result<(), String>> {
    if kind_of(active) != Kind::Body || !active.matches("div.paragraph > p").ok()? {
        return None;
    }
    let parent = active.parent_element()?;
    let sibling = if forward { parent.next_element_sibling()? } else { parent.previous_element_sibling()? };
    let other = sibling.query_selector(&format!(":scope.paragraph > p[{LINE}][{END}][contenteditable=true]")).ok()??;
    let (left, right) = inline_parts_at_caret(document, active)?;
    if (forward && !right.is_empty()) || (!forward && !left.is_empty()) {
        return None;
    }
    let (first, last) = if forward { (active, &other) } else { (&other, active) };
    let first_range = LineRange { start: attr(first, LINE)?, end: attr(first, END)? };
    let last_range = LineRange { start: attr(last, LINE)?, end: attr(last, END)? };
    let caret = first.text_content()?.encode_utf16().count();
    let current = source.get_untracked();
    let Some(edited) = crate::block_properties::join_paragraphs(&current, first_range, last_range) else {
        return Some(Err("This boundary carries separate source structure. The paragraphs remain separate.".into()));
    };
    commit(current, edited, attr(active, LINE), Some(first_range.start));
    if let Some(host) = document.active_element()
        .filter(|host| attr(host, LINE) == Some(first_range.start))
    {
        restore_text_caret(document, &host, caret);
    }
    Some(Ok(()))
}

fn restore_text_caret(document: &Document, host: &Element, mut remaining: usize) -> Option<()> {
    let mut pending: Vec<Node> = vec![host.clone().into()];
    while let Some(node) = pending.pop() {
        if node.node_type() == Node::TEXT_NODE {
            let width = node.node_value()?.encode_utf16().count();
            if remaining <= width {
                if let Some(atom) = node.parent_element()?.closest("[contenteditable=false]").ok()? {
                    let caret = document.create_range().ok()?;
                    caret.set_start_after(&atom).ok()?;
                    caret.collapse_with_to_start(true);
                    let selection = document.get_selection().ok()??;
                    selection.remove_all_ranges().ok()?;
                    selection.add_range(&caret).ok()?;
                    return Some(());
                }
                return restore_caret(document, &node, u32::try_from(remaining).ok()?);
            }
            remaining -= width;
        } else {
            let children = node.child_nodes();
            pending.extend((0..children.length()).rev().filter_map(|index| children.item(index)));
        }
    }
    None
}

/// The editable block before or after this one, in reading order.
fn neighbour(content: &Element, block: &Element, down: bool) -> Option<Element> {
    let blocks = select(content, &format!("[{LINE}]"));
    let index = blocks.iter().position(|candidate| candidate == block)?;

    match down {
        true => blocks.get(index + 1).cloned(),
        false => index
            .checked_sub(1)
            .and_then(|index| blocks.get(index).cloned()),
    }
}

/// Puts the caret at the end of `element`.
pub fn focus_end(document: &Document, element: &Element) -> Option<()> {
    let host = element.closest("[contenteditable]").ok()?;
    let target = host.as_ref().unwrap_or(element);
    let html: &web_sys::HtmlElement = target.unchecked_ref();
    let _ = html.focus();

    if host.is_none_or(|host| host.get_attribute("contenteditable").as_deref() == Some("false")) {
        return Some(());
    }

    let selection = document.get_selection().ok()??;
    let range = document.create_range().ok()?;
    let tail = is_list(element)
        .then(|| select(element, "li > p").pop())
        .flatten();
    range
        .select_node_contents(tail.as_ref().unwrap_or(element))
        .ok()?;
    range.collapse_with_to_start(false);
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()?;
    Some(())
}

/// Puts the caret at the start of `element`.
pub fn focus(document: &Document, element: &Element) {
    let html: &web_sys::HtmlElement = element.unchecked_ref();
    let _ = html.focus();

    // An image is focused but never typed into; a caret inside it would be a
    // caret in nothing.
    if !element.has_attribute("contenteditable") {
        return;
    }

    let (Some(selection), Ok(range)) = (
        document.get_selection().ok().flatten(),
        document.create_range(),
    ) else {
        return;
    };

    // The list itself owns focus, but typing and Enter belong to an item.
    // A caret at the outer list's offset zero is outside every item.
    let first = is_list(element)
        .then(|| element.query_selector(":scope > li > p").ok().flatten())
        .flatten();
    let _ = range.select_node_contents(first.as_ref().unwrap_or(element));
    range.collapse_with_to_start(true);
    let _ = selection.remove_all_ranges();
    let _ = selection.add_range(&range);
}

/// The editable block an event happened inside, if any.
fn editable_target(ev: &Event) -> Option<Element> {
    let target = ev.target()?.unchecked_into::<Node>();
    if target.node_type() != Node::ELEMENT_NODE {
        return target
            .parent_element()?
            .closest(&format!("[{LINE}]"))
            .ok()?;
    }

    target
        .unchecked_into::<Element>()
        .closest(&format!("[{LINE}]"))
        .ok()?
}

/// The files among what was pasted or dropped: all of them, in order, or
/// only the first image.
fn files_of(data: &web_sys::DataTransfer, any_file: bool) -> Vec<web_sys::File> {
    let Some(files) = data.files() else {
        return Vec::new();
    };
    let files = (0..files.length()).filter_map(|index| files.get(index));

    if any_file {
        files.collect()
    } else {
        files
            .filter(|file| file.type_().starts_with("image/"))
            .take(1)
            .collect()
    }
}

pub(crate) fn listen<E, F>(document: &Document, event: &str, handler: F)
where
    E: FromWasmAbi + 'static,
    F: FnMut(E) + 'static,
{
    let closure = Closure::<dyn FnMut(E)>::new(handler);
    let _ = document.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref());
    // Lives as long as the preview document, which lives as long as the app.
    closure.forget();
}

fn select(content: &Element, selector: &str) -> Vec<Element> {
    let Ok(nodes) = content.query_selector_all(selector) else {
        return Vec::new();
    };

    (0..nodes.length())
        .filter_map(|index| nodes.item(index).map(JsCast::unchecked_into))
        .collect()
}

fn line_of(element: &Element) -> Option<usize> {
    element.get_attribute("data-source-line")?.parse().ok()
}

fn attr(element: &Element, name: &str) -> Option<usize> {
    element.get_attribute(name)?.parse().ok()
}
