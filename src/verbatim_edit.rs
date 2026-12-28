//! Source-backed editing for verbatim content whose rendering changes its text.

use std::{collections::HashMap, ops::Range};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock, SimpleBlockStyle},
    content::Content,
    document::InterpretedValue,
    inlines::{CalloutGuard, InlineNode},
};
use js_sys::{Array, Function, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document as DomDocument, Element, HtmlElement, Node, Range as DomRange};

use crate::{inline::PROTECTED_SOURCE, render::SourceLocations, source::LineRange};

const PROJECTED: &str = "data-edit-verbatim-projection";
const LITERAL_WHITESPACE: &str = "data-edit-literal-whitespace";
const LITERAL_RENDERED: &str = "data-edit-literal-rendered";
const MARKERS: &str = ".conum, img[alt]";
/// On the numbers beside a listing.
pub(crate) const CODE_GUTTER: &str = "data-edit-code-gutter";
const CODE_NUMBERS: &str = "data-edit-code-numbers";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CodeLine {
    pub(crate) block: LineRange,
    pub(crate) line: usize,
}

/// Captures the physical code line under the caret before a panel takes focus.
pub(crate) fn selected_line(document: &DomDocument) -> Option<CodeLine> {
    let body = document.active_element()?;
    if !body.has_attribute("data-edit-verbatim") {
        return None;
    }
    let block = LineRange {
        start: body.get_attribute("data-edit-line")?.parse().ok()?,
        end: body.get_attribute("data-edit-end")?.parse().ok()?,
    };
    let line = block.start + code_line_offset(&body)?;
    (line <= block.end).then_some(CodeLine { block, line })
}

pub(crate) fn code_line_offset(body: &Element) -> Option<usize> {
    let document = body.owner_document()?;
    let selection = document.get_selection().ok()??;
    let caret = selection.focus_node()?;
    if !selection.is_collapsed() || !body.contains(Some(&caret)) {
        return None;
    }
    let prefix = document.create_range().ok()?;
    prefix.set_start(body, 0).ok()?;
    prefix.set_end(&caret, selection.focus_offset()).ok()?;
    let mut before = String::new();
    append_children(prefix.clone_contents().ok()?.as_ref(), &mut before);
    Some(before.bytes().filter(|&byte| byte == b'\n').count())
}

#[derive(Default)]
pub struct Projections(HashMap<usize, Option<Projection>>);

struct Projection {
    raw: String,
    range: LineRange,
    callouts: Vec<Callout>,
    literal_paragraph: bool,
    substituted: Option<crate::prose::Paragraph>,
    highlighted_lines: Vec<usize>,
    number_start: Option<u64>,
    layout: Option<Layout>,
}

#[derive(Clone, Copy)]
struct Layout {
    tab_size: u64,
    indent: Option<u64>,
}

enum LayoutPiece<'a> {
    Text(&'a str),
    Whitespace { source: &'a str, columns: u64 },
}

impl LayoutPiece<'_> {
    #[cfg(test)]
    fn source(&self) -> &str {
        match self {
            Self::Text(text) | Self::Whitespace { source: text, .. } => text,
        }
    }
}

impl Layout {
    fn project(self, source: &str) -> Vec<LayoutPiece<'_>> {
        let indent = self.indent.map_or(0, |_| {
            source
                .lines()
                .map(trim_line_end)
                .filter(|line| !line.is_empty())
                .map(|line| {
                    line.chars()
                        .take_while(|character| matches!(character, ' ' | '\t'))
                        .fold(0, |column, character| {
                            column + self.width(character, column)
                        })
                })
                .min()
                .unwrap_or_default()
        });
        let mut pieces = Vec::new();
        for line in source.split_inclusive('\n') {
            let raw = line.strip_suffix('\n').unwrap_or(line);
            self.project_line(raw, indent, &mut pieces);
            if line.ends_with('\n') {
                pieces.push(LayoutPiece::Text("\n"));
            }
        }
        pieces
    }

    fn project_line<'a>(self, raw: &'a str, indent: u64, pieces: &mut Vec<LayoutPiece<'a>>) {
        let text = trim_line_end(raw);
        if !text.is_empty() {
            let mut original_column = 0;
            let mut prefix = 0;
            for character in text.chars() {
                if original_column >= indent {
                    break;
                }
                original_column += self.width(character, original_column);
                prefix += character.len_utf8();
            }
            let mut column = self.indent.unwrap_or_default() + original_column - indent;
            if prefix > 0 || column > 0 {
                pieces.push(LayoutPiece::Whitespace {
                    source: &text[..prefix],
                    columns: column,
                });
            }
            let mut start = prefix;
            for (offset, character) in text[prefix..].char_indices() {
                if character != '\t' {
                    column += 1;
                    original_column += 1;
                    continue;
                }
                let offset = prefix + offset;
                if start < offset {
                    pieces.push(LayoutPiece::Text(&text[start..offset]));
                }
                // Asciidoctor expands explicit tab stops before adjusting the
                // block indent. Asciidoctor PDF expands any remaining tabs at 4.
                let spaces = if self.tab_size > 0 {
                    self.width(character, original_column)
                } else {
                    4 - column % 4
                };
                pieces.push(LayoutPiece::Whitespace {
                    source: "\t",
                    columns: spaces,
                });
                original_column += self.width(character, original_column);
                column += spaces;
                start = offset + 1;
            }
            if start < text.len() {
                pieces.push(LayoutPiece::Text(&text[start..]));
            }
        }
        if text.len() < raw.len() {
            pieces.push(LayoutPiece::Whitespace {
                source: &raw[text.len()..],
                columns: 0,
            });
        }
    }

    fn width(self, character: char, column: u64) -> u64 {
        if character == '\t' && self.tab_size > 0 {
            self.tab_size - column % self.tab_size
        } else {
            1
        }
    }
}

fn trim_line_end(line: &str) -> &str {
    line.trim_end_matches([' ', '\t', '\r'])
}

struct Callout {
    raw: Range<usize>,
    number: String,
    before: String,
    after: &'static str,
}

pub(crate) fn listing_content<'a>(block: &'a Block<'a>) -> Option<&'a Content<'a>> {
    match block {
        Block::RawDelimited(raw)
            if matches!(block.raw_context().as_ref(), "listing" | "literal") =>
        {
            Some(raw.content())
        }
        Block::Simple(simple)
            if matches!(
                simple.style(),
                SimpleBlockStyle::Listing | SimpleBlockStyle::Literal | SimpleBlockStyle::Source
            ) =>
        {
            Some(simple.content())
        }
        _ => None,
    }
}

pub(crate) fn is_source_block(block: &Block<'_>) -> bool {
    block.declared_style() == Some("source")
        || (block.declared_style().is_none()
            && block.resolved_context().as_ref() == "listing"
            && block
                .attrlist()
                .and_then(|attrs| attrs.nth_attribute(2))
                .is_some())
}

pub(crate) fn supports_layout(block: &Block<'_>) -> bool {
    matches!(block, Block::RawDelimited(_))
        && matches!(
            block.declared_style(),
            None | Some("listing" | "source" | "literal")
        )
        && listing_content(block).is_some()
}

pub(crate) fn supports_layout_projection(block: &Block<'_>) -> bool {
    supports_layout(block)
        && block
            .attrlist()
            .is_none_or(|attrs| attrs.named_attribute("subs").is_none())
        && listing_content(block).is_some_and(|content| {
            !content
                .inlines()
                .iter()
                .any(|node| matches!(node, InlineNode::Callout(_)))
                && content.original().data().lines().all(|line| {
                    // Included content has a different owner. A local block
                    // property is insufficient to map its expanded body.
                    !line.trim_start().starts_with("include::")
                        && line
                            .chars()
                            .all(|ch| !ch.is_ascii_control() || matches!(ch, '\t' | '\r'))
                })
        })
}

fn tab_size(value: &InterpretedValue) -> Option<u64> {
    match value {
        InterpretedValue::Value(value) => value.parse::<u32>().ok().map(u64::from),
        _ => Some(0),
    }
}

fn block_layout(block: &Block<'_>, inherited_tabs: Option<u64>) -> Option<Layout> {
    if !supports_layout_projection(block) {
        return None;
    }
    let attrs = block.attrlist();
    let indent = attrs.and_then(|attrs| attrs.named_attribute("indent"));
    let local_tabs = attrs.and_then(|attrs| attrs.named_attribute("tabsize"));
    let tabs = match local_tabs {
        Some(entry) => u64::from(entry.value().parse::<u32>().ok()?),
        None => inherited_tabs?,
    };
    if indent.is_none() && local_tabs.is_none() && tabs == 0 {
        return None;
    }
    Some(Layout {
        tab_size: tabs,
        indent: match indent {
            Some(entry) => Some(u64::from(entry.value().parse::<u32>().ok()?)),
            None => None,
        },
    })
}

/// Whether the publisher highlights code with the one highlighter that shows
/// line numbers and highlighted lines.
pub(crate) fn uses_rouge(document: &Document<'_>) -> bool {
    // The safe HTML preview disables syntax-highlighter execution, but its
    // parser still records the authored header value for the publisher.
    let highlighter = document
        .header()
        .attributes()
        .rfind(|entry| {
            entry
                .name()
                .data()
                .eq_ignore_ascii_case("source-highlighter")
        })
        .map(|entry| entry.value());
    matches!(highlighter, Some(InterpretedValue::Value(name)) if name == "rouge")
}

/// The line numbers and the highlighted lines of a listing.
#[derive(Default)]
pub(crate) struct LineFormatting {
    /// The number of the first line, when it shows numbers.
    pub(crate) first: Option<u64>,
    /// Counted from 0, in order.
    pub(crate) highlighted: Vec<usize>,
}

impl LineFormatting {
    /// What rouge shows for a block with the text `source`.
    pub(crate) fn of(block: &Block<'_>, source: &str) -> Self {
        if !is_source_block(block) {
            return Self::default();
        }
        // The page leaves out empty lines at the beginning.
        let blank = |line: &&str| line.trim().is_empty();
        let empty: usize = source
            .split_inclusive('\n')
            .take_while(blank)
            .map(str::len)
            .sum();
        Self {
            first: source_numbering(block),
            highlighted: highlighted_lines(block, &source[empty..]),
        }
    }
}

/// Shows line numbers and highlights on a page that is only read.
/// `formatting` tells them for each listing.
pub(crate) fn show_line_formatting(
    content: &Element,
    formatting: impl Fn(&Element) -> LineFormatting,
) {
    let Some(document) = content.owner_document() else {
        return;
    };
    let Ok(listings) = content.query_selector_all(".listingblock") else {
        return;
    };
    let ranges = Array::new();
    for index in 0..listings.length() {
        let Some(listing) = listings.item(index) else {
            continue;
        };
        let listing: Element = listing.unchecked_into();
        let shown = formatting(&listing);
        if (shown.first.is_some() || !shown.highlighted.is_empty())
            && let Ok(Some(code)) = listing.query_selector(":scope > .content > pre > code")
        {
            if let Some(first) = shown.first {
                let _ = add_code_gutter(&document, &code, first, &read(&code));
            }
            highlight_code_lines(&document, &code, &shown.highlighted, &ranges);
        }
    }
    let _ = register_highlights(&document, &ranges);
}

pub(crate) fn from_document(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
) -> Projections {
    let mut plans = Projections::default();
    let rouge = uses_rouge(document);
    let mut inherited_tabs = document
        .header()
        .attributes()
        .rfind(|entry| entry.name().data().eq_ignore_ascii_case("tabsize"))
        .map_or(Some(0), |entry| tab_size(entry.value()));
    for block in document.descendant_blocks() {
        if let Block::DocumentAttribute(entry) = block
            && entry.name().data().eq_ignore_ascii_case("tabsize")
        {
            inherited_tabs = tab_size(entry.value());
        }
        let Some(content) = listing_content(block) else {
            continue;
        };
        let Some(line) = locations.line(block.span().line()) else {
            continue;
        };
        let original = content.original();
        let mut callouts = Vec::new();
        for node in content.inlines() {
            let InlineNode::Callout(callout) = node else {
                continue;
            };
            let span = callout.span();
            let Some(start) = span.byte_offset().checked_sub(original.byte_offset()) else {
                callouts.clear();
                break;
            };
            let raw = start..start + span.data().len();
            if original.data().get(raw.clone()) != Some(span.data()) {
                callouts.clear();
                break;
            }
            let (before, after) = match &callout.guard {
                CalloutGuard::LineComment(prefix) => (prefix.as_ref().to_string(), ""),
                CalloutGuard::Xml => ("<!--".into(), "-->"),
            };
            callouts.push(Callout {
                raw,
                number: callout.number.to_string(),
                before,
                after,
            });
        }
        let Some(range) = locations.range(original) else {
            continue;
        };
        let rouge_source = rouge && is_source_block(block);
        plans
            .0
            .entry(line)
            .and_modify(|stored| *stored = None)
            .or_insert_with(|| {
                Some(Projection {
                    raw: original.data().to_string(),
                    range,
                    callouts,
                    literal_paragraph: matches!(
                        block,
                        Block::Simple(simple) if simple.style() == SimpleBlockStyle::Literal
                    ),
                    substituted: (block.raw_context().as_ref() == "literal")
                        .then(|| crate::prose::Paragraph::from_content(content, original.data()))
                        .flatten(),
                    highlighted_lines: if rouge_source {
                        highlighted_lines(block, original.data())
                    } else {
                        Vec::new()
                    },
                    number_start: rouge_source.then(|| source_numbering(block)).flatten(),
                    layout: block_layout(block, inherited_tabs),
                })
            });
    }
    plans
}

impl Projections {
    /// Show line numbers and highlights outside the editable code text.
    pub(crate) fn decorate_line_formatting(&self, content: &Element) {
        let Some(document) = content.owner_document() else {
            return;
        };
        let Ok(listings) = content.query_selector_all(".listingblock[data-source-line]") else {
            return;
        };
        let ranges = Array::new();
        for index in 0..listings.length() {
            let Some(listing) = listings.item(index) else {
                continue;
            };
            // querySelectorAll returns elements in the preview iframe's realm.
            let listing: Element = listing.unchecked_into();
            let plan = listing
                .get_attribute("data-source-line")
                .and_then(|line| self.0.get(&line.parse().ok()?))
                .and_then(Option::as_ref)
                .filter(|plan| plan.number_start.is_some() || !plan.highlighted_lines.is_empty());
            if let Some(plan) = plan
                && let Ok(Some(code)) = listing.query_selector("pre code")
                && read(&code).trim_end_matches('\n') == plan.raw.trim_end_matches('\n')
            {
                if let Some(first) = plan.number_start {
                    let _ = add_code_gutter(&document, &code, first, &plan.raw);
                }
                if !plan.highlighted_lines.is_empty() {
                    highlight_code_lines(&document, &code, &plan.highlighted_lines, &ranges);
                }
            }
        }
        let _ = register_highlights(&document, &ranges);
    }

    /// Marks only a uniquely mapped projection whose code and callout nodes
    /// have been verified against the source. Failure leaves the canvas alone.
    pub fn attach(&self, line: usize, body: &Element, source: &str) -> Option<LineRange> {
        let plan = self.0.get(&line)?.as_ref()?;
        if let Some(layout) = plan.layout
            && plan.callouts.is_empty()
            && attach_layout(body, &crate::source::text_of(source, plan.range), layout).is_some()
        {
            return Some(plan.range);
        }
        // A span may include its own final line delimiter. Preserve any
        // preceding blank lines that are part of the writable source range.
        let trailing = (plan.raw.len() - plan.raw.trim_end_matches('\n').len()).saturating_sub(1);
        if plan.callouts.is_empty() && trailing == 0 {
            let html: &web_sys::HtmlElement = body.unchecked_ref();
            let visible = html.inner_text();
            let visible = visible.trim_end_matches('\n');
            if plan.literal_paragraph {
                let expected = crate::source::text_of(source, plan.range);
                if expected == visible {
                    return Some(plan.range);
                }
                if let Some(whitespace) = literal_whitespace(&expected, visible) {
                    store_literal_projection(body, visible, &whitespace)?;
                    return Some(plan.range);
                }
            }
            if visible == plan.raw.trim_end_matches('\n') {
                return Some(plan.range);
            }
        }
        if let Some(candidate) = plan
            .substituted
            .as_ref()
            .and_then(|markup| markup.annotate_verbatim(body))
        {
            // The whole detached canvas must serialize to the exact physical
            // source range, including the original substitution expressions.
            candidate
                .set_attribute(PROJECTED, &trailing.to_string())
                .ok()?;
            if source_text(&candidate)? == crate::source::text_of(source, plan.range) {
                body.set_attribute(PROJECTED, &trailing.to_string()).ok()?;
                body.set_inner_html(&candidate.inner_html());
                return Some(plan.range);
            }
        }
        let candidate: Element = body.clone_node_with_deep(true).ok()?.unchecked_into();
        let markers = candidate.query_selector_all(MARKERS).ok()?;
        if markers.length() as usize != plan.callouts.len() {
            return None;
        }
        for (index, callout) in plan.callouts.iter().enumerate().rev() {
            let marker: Element = markers.item(index as u32)?.unchecked_into();
            protect_marker(&marker, callout, plan.raw.get(callout.raw.clone())?)?;
        }

        // Check the whole listing, not only the numbers. A substitution or
        // indentation change elsewhere makes the candidate unsuitable.
        let source = read(&candidate);
        if source.trim_end_matches('\n') != plan.raw.trim_end_matches('\n') {
            return None;
        }
        body.set_attribute(PROJECTED, &trailing.to_string()).ok()?;
        body.set_inner_html(&candidate.inner_html());
        Some(plan.range)
    }
}

fn highlight_code_lines(
    document: &DomDocument,
    code: &Element,
    highlights: &[usize],
    ranges: &Array,
) {
    let mut line = 0;
    let mut child = code.first_child();
    while let Some(node) = child {
        child = node.next_sibling();
        if node.node_type() != Node::TEXT_NODE {
            continue;
        }
        let Some(text) = node.node_value() else {
            continue;
        };
        let mut offset = 0;
        for row in text.split_inclusive('\n') {
            let content = row.strip_suffix('\n').unwrap_or(row);
            let end = offset + content.encode_utf16().count() as u32;
            if offset < end
                && highlights.binary_search(&line).is_ok()
                && let Some(range) = line_range(document, &node, offset, end)
            {
                ranges.push(range.as_ref());
            }
            offset = end;
            if row.ends_with('\n') {
                line += 1;
                offset += 1;
            }
        }
    }
}

fn attach_layout(body: &Element, source: &str, layout: Layout) -> Option<()> {
    if !same_layout_text(source, &read(body)) {
        return None;
    }
    let document = body.owner_document()?;
    let candidate: Element = body.clone_node_with_deep(true).ok()?.unchecked_into();
    let code = candidate
        .query_selector(":scope > code")
        .ok()?
        .unwrap_or_else(|| candidate.clone());
    if code.child_element_count() != 0 {
        return None;
    }
    code.set_text_content(None);
    for piece in layout.project(source) {
        match piece {
            LayoutPiece::Text(text) => {
                code.append_child(&document.create_text_node(text)).ok()?;
            }
            LayoutPiece::Whitespace { source, columns } => {
                let span = document.create_element("span").ok()?;
                span.set_attribute("style", &format!("display:inline-block;width:{columns}ch"))
                    .ok()?;
                protect(&span, source)?;
                code.append_child(&span).ok()?;
            }
        }
    }
    let trailing = source.len() - source.trim_end_matches('\n').len();
    candidate
        .set_attribute(PROJECTED, &trailing.to_string())
        .ok()?;
    if source_text(&candidate)? != source {
        return None;
    }
    body.set_attribute(PROJECTED, &trailing.to_string()).ok()?;
    body.set_inner_html(&candidate.inner_html());
    Some(())
}

/// The renderer may already have expanded tabs and changed the indent.
/// Each rendered physical line must still carry the same code tokens.
fn same_layout_text(source: &str, rendered: &str) -> bool {
    let mut rendered = rendered.trim_end_matches('\n').split('\n');
    source.trim_end_matches('\n').split('\n').all(|line| {
        rendered.next().is_some_and(|shown| {
            line.split_ascii_whitespace()
                .eq(shown.split_ascii_whitespace())
        })
    }) && rendered.next().is_none()
}

fn add_code_gutter(document: &DomDocument, code: &Element, first: u64, source: &str) -> Option<()> {
    let pre = code
        .parent_element()
        .filter(|parent| parent.tag_name() == "PRE")?;
    let container = pre
        .parent_element()
        .filter(|parent| parent.matches(".listingblock > .content").unwrap_or(false))?;
    let window = document.default_view()?;
    let line_style = window.get_computed_style(code).ok()??;
    let box_style = window.get_computed_style(&pre).ok()??;
    let gutter: HtmlElement = document.create_element("div").ok()?.unchecked_into();
    gutter.set_attribute(CODE_GUTTER, &first.to_string()).ok()?;
    gutter.set_attribute("aria-hidden", "true").ok()?;
    let style = gutter.style();
    for property in ["font-family", "font-size", "line-height"] {
        style
            .set_property(property, &line_style.get_property_value(property).ok()?)
            .ok()?;
    }
    for property in [
        "padding-block-start",
        "padding-block-end",
        "margin-block-start",
        "margin-block-end",
    ] {
        style
            .set_property(property, &box_style.get_property_value(property).ok()?)
            .ok()?;
    }
    container.insert_before(&gutter, Some(&pre)).ok()?;
    container
        .set_attribute("data-edit-code-numbered", "")
        .ok()?;
    refresh_code_numbers(&pre, source);
    Some(())
}

pub(crate) fn refresh_code_numbers(body: &Element, source: &str) {
    let Some(gutter) = body.previous_element_sibling() else {
        return;
    };
    let Some(first) = gutter
        .get_attribute(CODE_GUTTER)
        .and_then(|value| value.parse::<u64>().ok())
    else {
        return;
    };
    let numbers = source
        .trim_end_matches('\n')
        .split('\n')
        .enumerate()
        .map(|(index, _)| first.saturating_add(index as u64).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = gutter.set_attribute(CODE_NUMBERS, &numbers);
}

fn source_numbering(block: &Block<'_>) -> Option<u64> {
    let attributes = block.attrlist()?;
    let numbered = block.has_option("linenums")
        || attributes.named_attribute("linenums").is_some()
        || attributes
            .nth_attribute(3)
            .is_some_and(|entry| !entry.value().is_empty());
    numbered.then(|| {
        attributes
            .named_attribute("start")
            .and_then(|start| start.value().trim().parse::<u64>().ok())
            .unwrap_or(1)
            .max(1)
    })
}

fn highlighted_lines(block: &Block<'_>, source: &str) -> Vec<usize> {
    let Some(attributes) = block.attrlist() else {
        return Vec::new();
    };
    let Some(spec) = attributes.named_attribute("highlight") else {
        return Vec::new();
    };
    let first = source_numbering(block).unwrap_or(1);
    let count = source.trim_end_matches('\n').split('\n').count();
    let selectors: Vec<_> = spec
        .value()
        .split([',', ';'])
        .filter_map(|entry| {
            let entry = entry.trim();
            let number = |value: &str| value.trim().parse::<u64>().ok();
            let (entry, include) = entry
                .strip_prefix('!')
                .map_or((entry, true), |term| (term, false));
            let (start, end) = if let Some((start, end)) =
                entry.split_once("..").or_else(|| entry.split_once('-'))
            {
                let end = match end.trim() {
                    "" | "-1" => count as u64,
                    end => number(end)?,
                };
                (number(start)?, end)
            } else {
                let line = number(entry)?;
                (line, line)
            };
            Some((start..=end, include))
        })
        .collect();
    (0..count)
        .filter(|&offset| {
            let physical = first.saturating_add(offset as u64);
            selectors
                .iter()
                .rev()
                .find(|(lines, _)| lines.contains(&physical))
                .is_some_and(|(_, include)| *include)
        })
        .collect()
}

fn line_range(document: &DomDocument, text: &Node, start: u32, end: u32) -> Option<DomRange> {
    let range = document.create_range().ok()?;
    range.set_start(text, start).ok()?;
    range.set_end(text, end).ok()?;
    Some(range)
}

fn register_highlights(document: &DomDocument, ranges: &Array) -> Result<(), JsValue> {
    let Some(window) = document.default_view() else {
        return Ok(());
    };
    let css = Reflect::get(window.as_ref(), &"CSS".into())?;
    let registry = Reflect::get(&css, &"highlights".into())?;
    let name = JsValue::from_str("asciidoc-code-lines");
    if ranges.length() == 0 {
        let remove: Function = Reflect::get(&registry, &"delete".into())?.dyn_into()?;
        remove.call1(&registry, &name)?;
    } else {
        let constructor: Function =
            Reflect::get(window.as_ref(), &"Highlight".into())?.dyn_into()?;
        let highlight = Reflect::construct(&constructor, &Array::new())?;
        let add: Function = Reflect::get(&highlight, &"add".into())?.dyn_into()?;
        for range in ranges.iter() {
            add.call1(&highlight, &range)?;
        }
        let set: Function = Reflect::get(&registry, &"set".into())?.dyn_into()?;
        set.call2(&registry, &name, &highlight)?;
    }
    Ok(())
}

type LineWhitespace<'a> = (&'a str, &'a str);

/// Verify that the converter hid only indentation and trailing whitespace.
fn literal_whitespace<'a>(source: &'a str, rendered: &str) -> Option<Vec<LineWhitespace<'a>>> {
    let rows = source.split('\n').collect::<Vec<_>>();
    let visible = rendered.split('\n').collect::<Vec<_>>();
    if rows.len() != visible.len() {
        return None;
    }
    rows.into_iter()
        .zip(visible)
        .map(|(row, shown)| {
            let start = row.find(shown)?;
            let before = &row[..start];
            let after = &row[start + shown.len()..];
            before
                .bytes()
                .chain(after.bytes())
                .all(|byte| matches!(byte, b' ' | b'\t'))
                .then_some((before, after))
        })
        .collect()
}

fn store_literal_projection(
    body: &Element,
    rendered: &str,
    whitespace: &[LineWhitespace<'_>],
) -> Option<()> {
    let encoded = whitespace
        .iter()
        .map(|(prefix, suffix)| format!("{prefix}|{suffix}"))
        .collect::<Vec<_>>()
        .join("\n");
    body.set_attribute(LITERAL_WHITESPACE, &encoded).ok()?;
    body.set_attribute(LITERAL_RENDERED, rendered).ok()
}

fn remap_literal_whitespace<'a>(
    original: &[&str],
    revised: &[&str],
    whitespace: &[LineWhitespace<'a>],
) -> Vec<LineWhitespace<'a>> {
    if original.len() == revised.len() {
        return whitespace.to_vec();
    }
    let first = original
        .iter()
        .zip(revised)
        .take_while(|(left, right)| left == right)
        .count();
    let last = original[first..]
        .iter()
        .rev()
        .zip(revised[first..].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    let unchanged_tail = original.len() - last;
    let new_rows = revised.len() - last - first;
    let replaced = &whitespace[first..unchanged_tail];
    let inherited = replaced
        .last()
        .or_else(|| whitespace[..first].last())
        .or_else(|| whitespace.get(unchanged_tail))
        .map_or("", |(prefix, _)| *prefix);
    let mut result = whitespace[..first].to_vec();
    for row in 0..new_rows {
        let prefix = replaced.get(row).map_or(inherited, |(prefix, _)| *prefix);
        let suffix = replaced
            .len()
            .checked_sub(new_rows - row)
            .map_or("", |index| replaced[index].1);
        result.push((prefix, suffix));
    }
    result.extend_from_slice(&whitespace[unchanged_tail..]);
    result
}

fn protect_marker(marker: &Element, callout: &Callout, source: &str) -> Option<()> {
    let numbered = format!("({})", callout.number);
    match marker.tag_name().as_str() {
        "I" => {
            if marker.get_attribute("data-value").as_deref() != Some(&callout.number) {
                return None;
            }
            let fallback = marker.next_element_sibling()?;
            if fallback.tag_name() != "B" || fallback.text_content().as_deref() != Some(&numbered) {
                return None;
            }
            // Font mode removes comment delimiters and puts the visual icon
            // and its fallback text in adjacent nodes. Keep them adjacent.
            protect(&fallback, "")?;
            protect(marker, source)
        }
        "IMG" => {
            let src = marker.get_attribute("src")?;
            let icon = format!("callouts/{}.", callout.number);
            if marker.get_attribute("alt").as_deref() != Some(&callout.number)
                || !(src.starts_with("data:image/")
                    || src.starts_with(&icon)
                    || src
                        .split_once('/')
                        .is_some_and(|(_, path)| path.contains(&icon)))
            {
                return None;
            }
            protect(marker, source)
        }
        "B" => {
            if marker.text_content().as_deref() != Some(&numbered) {
                return None;
            }
            if callout.before.is_empty() && callout.after.is_empty() {
                protect(marker, source)
            } else {
                protect_guard(marker, &callout.before, callout.after, source)
            }
        }
        _ => None,
    }
}

fn protect(element: &Element, source: &str) -> Option<()> {
    element.set_attribute(PROTECTED_SOURCE, source).ok()?;
    element.set_attribute("contenteditable", "false").ok()
}

fn protect_guard(marker: &Element, before: &str, after: &str, source: &str) -> Option<()> {
    let document = marker.owner_document()?;
    let range = document.create_range().ok()?;
    if before.is_empty() {
        range.set_start_before(marker).ok()?;
    } else {
        let node = marker.previous_sibling()?;
        let text = node.node_value()?;
        let code = text.strip_suffix(before)?;
        range
            .set_start(&node, code.encode_utf16().count().try_into().ok()?)
            .ok()?;
    }
    if after.is_empty() {
        range.set_end_after(marker).ok()?;
    } else {
        let node = marker.next_sibling()?;
        node.node_value()?.strip_prefix(after)?;
        range
            .set_end(&node, after.encode_utf16().count().try_into().ok()?)
            .ok()?;
    }
    let span = document.create_element("span").ok()?;
    protect(&span, source)?;
    let fragment = range.extract_contents().ok()?;
    span.append_child(&fragment).ok()?;
    range.insert_node(&span).ok()
}

/// Restores source syntax omitted from the editable verbatim surface.
pub fn source_text(body: &Element) -> Option<String> {
    if let Some(encoded) = body.get_attribute(LITERAL_WHITESPACE) {
        let original = body.get_attribute(LITERAL_RENDERED)?;
        let initial = original.split('\n').collect::<Vec<_>>();
        let whitespace = encoded
            .split('\n')
            .map(|line| line.split_once('|'))
            .collect::<Option<Vec<_>>>()?;
        if initial.len() != whitespace.len() {
            return None;
        }
        let html: &web_sys::HtmlElement = body.unchecked_ref();
        let current = html.inner_text();
        let rendered = current.trim_end_matches('\n');
        let revised = rendered.split('\n').collect::<Vec<_>>();
        let whitespace = remap_literal_whitespace(&initial, &revised, &whitespace);
        store_literal_projection(body, rendered, &whitespace)?;
        return Some(
            revised
                .iter()
                .zip(whitespace)
                .map(|(line, (prefix, suffix))| format!("{prefix}{line}{suffix}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    let trailing: usize = body.get_attribute(PROJECTED)?.parse().ok()?;
    let text = read(body);
    let mut source = text.trim_end_matches('\n').to_string();
    source.extend(std::iter::repeat_n('\n', trailing));
    Some(source)
}

fn read(body: &Element) -> String {
    let mut text = String::new();
    append_children(body.as_ref(), &mut text);
    text
}

fn append_children(parent: &Node, text: &mut String) {
    let mut child = parent.first_child();
    while let Some(node) = child {
        child = node.next_sibling();
        if node.node_type() == Node::TEXT_NODE {
            text.push_str(&node.node_value().unwrap_or_default());
        } else if node.node_type() == Node::ELEMENT_NODE {
            let element: &Element = node.unchecked_ref();
            if let Some(source) = element.get_attribute(PROTECTED_SOURCE) {
                text.push_str(&source);
            } else if element.tag_name() == "BR" {
                text.push('\n');
            } else {
                let browser_line = matches!(element.tag_name().as_str(), "DIV" | "P");
                if browser_line && !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                append_children(&node, text);
                if browser_line && child.is_some() && !text.ends_with('\n') {
                    text.push('\n');
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_exact_authored_callout_numbers_and_comment_guards() {
        let source =
            "[source,text]\n----\nstatus pending <.>\nassert(x) // <1>\n<child/> <!--2-->\n----\n";
        let doc = asciidoc_html5::load_with(source, &crate::render::preview_options());
        let locations = SourceLocations::new(&doc, source);
        let plans = from_document(&doc, &locations);
        let projection = plans.0.values().next().unwrap().as_ref().unwrap();
        let tokens: Vec<_> = projection
            .callouts
            .iter()
            .map(|callout| {
                (
                    &projection.raw[callout.raw.clone()],
                    callout.number.as_str(),
                    callout.before.as_str(),
                    callout.after,
                )
            })
            .collect();
        assert_eq!(
            tokens,
            [
                ("<.>", "1", "", ""),
                ("// <1>", "1", "// ", ""),
                ("<!--2-->", "2", "<!--", "-->")
            ]
        );
    }

    #[test]
    fn honors_a_custom_comment_guard_and_keeps_adjacent_tokens() {
        let source = "[source,erlang,line-comment=%]\n----\nhello() -> % <.><.>\n----\n";
        let doc = asciidoc_html5::load_with(source, &crate::render::preview_options());
        let locations = SourceLocations::new(&doc, source);
        let plans = from_document(&doc, &locations);
        let projection = plans.0.values().next().unwrap().as_ref().unwrap();
        let tokens: Vec<_> = projection
            .callouts
            .iter()
            .map(|callout| &projection.raw[callout.raw.clone()])
            .collect();
        assert_eq!(tokens, ["% <.>", "<.>"]);
    }

    #[test]
    fn identifies_the_source_range_for_an_unfenced_listing_without_callouts() {
        let source = "[listing]\nfirst\nsecond\n\nAfter.\n";
        let doc = asciidoc_html5::load_with(source, &crate::render::preview_options());
        let locations = SourceLocations::new(&doc, source);
        let plans = from_document(&doc, &locations);
        let projection = plans.0.get(&1).unwrap().as_ref().unwrap();
        assert_eq!(projection.range, LineRange { start: 2, end: 3 });
        assert!(projection.callouts.is_empty());
    }

    #[test]
    fn limits_existing_rouge_highlight_ranges_to_the_source_listing() {
        let source = "= Guide\n:source-highlighter: rouge\n\n[,ruby,linenums,start=40,highlight=\"40..4294967295,!41\"]\n----\nfirst\nsecond\nthird\n----\n";
        let preview = crate::render::render(source, true);
        let projection = preview.verbatim.0.get(&4).unwrap().as_ref().unwrap();
        assert_eq!(projection.highlighted_lines, [0, 2]);
    }

    #[test]
    fn maps_substituted_literal_content_to_its_original_source() {
        let imported = "= Literal work instructions\n:equipment-family: High-Rise Gasket\n\n\
            Keep the introduction.\n\n[subs=\"verbatim,quotes,attributes,macros\"]\n....\n\
            Fit {equipment-family} dry < 12 mm.\n\
            Read https://example.invalid/instructions[cycle guide] after shutdown.\n\
            Note *approved* parts.\n....\n\nKeep this last paragraph.\n"
            .replace('\n', "\r\n");
        // The editor normalizes line endings on import and restores them on save.
        let source = crate::line_ends::to_lf(imported.clone());
        let preview = crate::render::render(&source, true);
        let projection = preview.verbatim.0.get(&6).unwrap().as_ref().unwrap();
        assert_eq!(projection.range, LineRange { start: 8, end: 10 });
        assert!(projection.substituted.is_some());
        assert!(projection.callouts.is_empty());
        assert_eq!(
            projection.raw,
            crate::source::text_of(&source, projection.range)
        );
        assert!(imported.contains(&crate::line_ends::restore(projection.raw.clone(), true)));
        assert!(
            preview
                .html
                .contains("Fit High-Rise Gasket dry &lt; 12 mm.")
        );
        assert!(preview.html.contains("<strong>approved</strong>"));
    }

    #[test]
    fn verifies_literal_indent_and_keeps_relative_indentation() {
        let source = "[.technical]\n    First\n      Second\n\nAfter.\n";
        let options = crate::render::preview_options();
        let document = asciidoc_html5::load_with(source, &options);
        let locations = SourceLocations::new(&document, source);
        let plans = from_document(&document, &locations);
        let projection = plans.0.get(&1).unwrap().as_ref().unwrap();
        assert!(projection.literal_paragraph);
        assert_eq!(projection.range, LineRange { start: 2, end: 3 });
        let html = asciidoc_html5::convert_document_with(&document, &options);
        assert!(html.contains("<pre>First\n  Second</pre>"));
        assert_eq!(
            literal_whitespace(&projection.raw, "First\n  Second"),
            Some(vec![("    ", ""), ("    ", "")])
        );
        assert_eq!(
            literal_whitespace("\tFirst\n\t\tSecond", "First\n\tSecond"),
            Some(vec![("\t", ""), ("\t", "")])
        );
    }

    #[test]
    fn refuses_literal_indents_that_would_rewrite_hidden_source() {
        assert_eq!(literal_whitespace("  First\n  Second", "First"), None);
        assert_eq!(
            literal_whitespace("  First\n  Second", "First\nDifferent"),
            None
        );
    }

    #[test]
    fn retains_per_line_prefixes_and_trailing_space_after_a_split() {
        let source = "    Tool alpha  \n\t  Step beta\t\n  Gamma\n      Delta   ";
        let visible = "Tool alpha\nStep beta\nGamma\n  Delta";
        let whitespace = literal_whitespace(source, visible).unwrap();
        assert_eq!(
            whitespace,
            [("    ", "  "), ("\t  ", "\t"), ("  ", ""), ("    ", "   ")]
        );
        let before = visible.split('\n').collect::<Vec<_>>();
        let split = ["Tool alpha", "Step", " beta", "Gamma", "  Delta"];
        assert_eq!(
            remap_literal_whitespace(&before, &split, &whitespace),
            [
                ("    ", "  "),
                ("\t  ", ""),
                ("\t  ", "\t"),
                ("  ", ""),
                ("    ", "   ")
            ]
        );
    }

    #[test]
    fn projects_publisher_tab_stops_and_indentation_without_losing_source() {
        let body = "\tAlpha\tEnd  \n  Beta\tTail\n\t  ";
        for (layout, visible) in [
            (
                Layout {
                    tab_size: 8,
                    indent: Some(2),
                },
                "        Alpha   End\n  Beta  Tail\n",
            ),
            (
                Layout {
                    tab_size: 0,
                    indent: Some(0),
                },
                "Alpha   End\n Beta   Tail\n",
            ),
            (
                Layout {
                    tab_size: 4,
                    indent: Some(3),
                },
                "     Alpha   End\n   Beta  Tail\n",
            ),
        ] {
            let pieces = layout.project(body);
            assert_eq!(
                pieces
                    .iter()
                    .map(|piece| piece.source())
                    .collect::<String>(),
                body
            );
            let rendered = pieces
                .into_iter()
                .map(|piece| match piece {
                    LayoutPiece::Text(text) => text.to_owned(),
                    LayoutPiece::Whitespace { columns, .. } => " ".repeat(columns as usize),
                })
                .collect::<String>();
            assert_eq!(rendered, visible);
        }
    }

    #[test]
    fn positive_indent_also_applies_to_a_flush_left_line_in_the_pinned_publisher() {
        let layout = Layout {
            tab_size: 4,
            indent: Some(2),
        };
        let body = "Alpha\n  Beta\n";
        let pieces = layout.project(body);
        let rendered = pieces
            .into_iter()
            .map(|piece| match piece {
                LayoutPiece::Text(text) => text.to_owned(),
                LayoutPiece::Whitespace { columns, .. } => " ".repeat(columns as usize),
            })
            .collect::<String>();
        assert_eq!(rendered, "  Alpha\n    Beta\n");
    }

    #[test]
    fn verifies_browser_code_tokens_after_tab_expansion() {
        assert!(same_layout_text(
            "\tAlpha\tEnd  \n  Beta\tTail\n",
            "    Alpha  End  \n  Beta    Tail\n"
        ));
        assert!(!same_layout_text(
            "\tAlpha\tEnd\n  Beta\tTail",
            "Alpha End Beta Tail"
        ));
        assert!(!same_layout_text(
            "\tAlpha\tEnd\n  Beta\tTail",
            "Alpha End\nBeta changed"
        ));
    }
}
