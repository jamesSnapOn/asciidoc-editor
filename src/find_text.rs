//! Search and replace in the rendered document, without editing protected
//! source tokens or stepping across block boundaries.

use leptos::prelude::{GetUntracked, RwSignal, Set, batch};
use regex::{Regex, RegexBuilder};
use std::{ops::Range as ByteRange, sync::LazyLock};
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlElement, Node, Range, ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::{inline::PROTECTED_SOURCE, wysiwyg};

const EDIT_LINE: &str = "data-edit-line";
const EDIT_END: &str = "data-edit-end";
const GENERATED_PREFIX: &str = "data-edit-prefix";
const VERBATIM: &str = "data-edit-verbatim";
const STALE: &str = "The match changed. Find it again before replacing it.";

/// A selection held through redraws while the Find panel owns the focus.
/// Text outside the selection identifies its boundaries after a replacement.
#[derive(Clone)]
pub(crate) struct SearchScope {
    before: String,
    after: String,
}

/// Keeps both ends of a selection in one editable text block across a redraw.
pub(crate) struct BlockSelection {
    text: String,
    anchor: (usize, bool),
    focus: (usize, bool),
}

impl BlockSelection {
    pub(crate) fn capture(document: &Document, block: &Element) -> Option<Self> {
        let selection = document.get_selection().ok()??;
        let offset = |point: Node, offset: u32| {
            if !block.contains(Some(&point)) {
                return None;
            }
            let range = document.create_range().ok()?;
            range.select_node_contents(block).ok()?;
            range.set_end(&point, offset).ok()?;
            let position = range.clone_contents().ok()?.text_content()?.encode_utf16().count();
            let at_end = point.node_value().is_some_and(|text| text.encode_utf16().count() == offset as usize);
            Some((position, at_end))
        };
        Some(Self {
            text: block.text_content()?,
            anchor: offset(selection.anchor_node()?, selection.anchor_offset())?,
            focus: offset(selection.focus_node()?, selection.focus_offset())?,
        })
    }

    pub(crate) fn restore(self, document: &Document, block: &Element) -> Option<()> {
        if block.text_content().as_deref() != Some(self.text.as_str()) {
            return None;
        }
        let document_end = self.text.encode_utf16().count();
        let point = |(offset, at_end)| {
            let mut remaining = offset;
            point_at(block, &mut remaining, at_end || offset == document_end)
        };
        let anchor = point(self.anchor)?;
        let focus = point(self.focus)?;
        block.dyn_ref::<HtmlElement>()?.focus().ok()?;
        document.get_selection().ok()??
            .set_base_and_extent(&anchor.node, anchor.offset, &focus.node, focus.offset).ok()
    }
}

impl SearchScope {
    pub(crate) fn capture(document: &Document) -> Option<Self> {
        let content = document.get_element_by_id("content")?;
        let selected = document.get_selection().ok()??.get_range_at(0).ok()?;
        let start = selected.start_container().ok()?;
        let end = selected.end_container().ok()?;
        if selected.collapsed() || !content.contains(Some(&start)) || !content.contains(Some(&end))
        {
            return None;
        }
        let before = document.create_range().ok()?;
        before.select_node_contents(&content).ok()?;
        before.set_end(&start, selected.start_offset().ok()?).ok()?;
        let after = document.create_range().ok()?;
        after.select_node_contents(&content).ok()?;
        after.set_start(&end, selected.end_offset().ok()?).ok()?;
        Some(Self {
            before: before
                .clone_contents()
                .ok()?
                .text_content()
                .unwrap_or_default(),
            after: after
                .clone_contents()
                .ok()?
                .text_content()
                .unwrap_or_default(),
        })
    }

    pub(crate) fn range(&self, document: &Document) -> Option<Range> {
        let content = document.get_element_by_id("content")?;
        let visible = content.text_content()?;
        let middle = visible
            .strip_prefix(&self.before)?
            .strip_suffix(&self.after)?;
        if middle.is_empty() {
            let empty = document.create_range().ok()?;
            return Some(empty);
        }
        let mut start = self.before.encode_utf16().count();
        let mut end = start + middle.encode_utf16().count();
        let start = point_at(&content, &mut start, false)?;
        let end = point_at(&content, &mut end, true)?;
        dom_range(document, &start, &end)
    }
}

fn point_at(node: &Node, remaining: &mut usize, end: bool) -> Option<Point> {
    if node.node_type() == Node::TEXT_NODE {
        let len = node.node_value()?.encode_utf16().count();
        if len != 0 && (*remaining < len || end && *remaining == len) {
            return Some(Point {
                node: node.clone(),
                offset: (*remaining).try_into().ok()?,
            });
        }
        *remaining = remaining.saturating_sub(len);
    } else {
        let mut child = node.first_child();
        while let Some(node) = child {
            if let Some(point) = point_at(&node, remaining, end) {
                return Some(point);
            }
            child = node.next_sibling();
        }
    }
    None
}

#[derive(Clone, PartialEq)]
struct Point {
    node: Node,
    offset: u32,
}

#[derive(Clone)]
pub struct TextMatch {
    pub position: usize,
    pub count: usize,
    query: String,
    case_sensitive: bool,
    selection_limited: bool,
    start: Point,
    end: Point,
    host: Option<Element>,
    snapshot: String,
    bytes: ByteRange<usize>,
}

impl TextMatch {
    pub fn is_editable(&self) -> bool {
        self.host.is_some()
    }

    fn range(&self, document: &Document) -> Option<Range> {
        dom_range(document, &self.start, &self.end)
    }

    fn matches_run(&self, run: &TextRun, bytes: &ByteRange<usize>) -> bool {
        run.point(bytes.start, false).as_ref() == Some(&self.start)
            && run.point(bytes.end, true).as_ref() == Some(&self.end)
    }
}

fn dom_range(document: &Document, start: &Point, end: &Point) -> Option<Range> {
    if !start.node.is_connected() || !end.node.is_connected() {
        return None;
    }
    let range = document.create_range().ok()?;
    range.set_start(&start.node, start.offset).ok()?;
    range.set_end(&end.node, end.offset).ok()?;
    Some(range)
}

#[derive(Default)]
struct TextRun {
    group: Option<Element>,
    host: Option<Element>,
    text: String,
    nodes: Vec<TextNode>,
}

struct TextNode {
    range: ByteRange<usize>,
    node: Node,
    offset: u32,
}

impl TextRun {
    fn point(&self, byte: usize, end: bool) -> Option<Point> {
        let part = self.nodes.iter().find(|part| {
            if end {
                part.range.start < byte && byte <= part.range.end
            } else {
                part.range.contains(&byte)
            }
        })?;
        Some(Point {
            node: part.node.clone(),
            offset: part
                .offset
                .checked_add(utf16_offset(&self.text, part.range.start, byte)?)?,
        })
    }
}

fn utf16_offset(text: &str, from: usize, to: usize) -> Option<u32> {
    text.get(from..to)?.encode_utf16().count().try_into().ok()
}

fn matcher(query: &str, case_sensitive: bool) -> Option<Regex> {
    if query.trim().is_empty() {
        return None;
    }
    // A soft line ending and ordinary horizontal space look the same in
    // paragraphs. Match either while retaining the actual DOM offsets.
    let pattern = regex::escape(query).replace(' ', r"[\t\n\r \u{a0}]+");
    RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .build()
        .ok()
}

fn match_boundary(text: &str, byte: usize) -> bool {
    static MARK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\p{M}$").expect("Unicode mark property"));
    let (Some(before), Some(after)) = (text.get(..byte), text.get(byte..)) else {
        return false;
    };
    let (Some(left), Some(right)) = (before.chars().next_back(), after.chars().next()) else {
        return true;
    };
    let mut buffer = [0; 4];
    if left == '\u{200d}'
        || right == '\u{200d}'
        || MARK.is_match(right.encode_utf8(&mut buffer))
        || ('\u{1f3fb}'..='\u{1f3ff}').contains(&right)
    {
        return false;
    }
    let regional = |ch| ('\u{1f1e6}'..='\u{1f1ff}').contains(&ch);
    !regional(right) || before.chars().rev().take_while(|&ch| regional(ch)).count() % 2 == 0
}

fn match_ranges<'a>(
    search: &'a Regex,
    text: &'a str,
) -> impl Iterator<Item = ByteRange<usize>> + 'a {
    search
        .find_iter(text)
        .filter(move |hit| match_boundary(text, hit.start()) && match_boundary(text, hit.end()))
        .map(|hit| hit.range())
}

/// Finds the next or previous displayed occurrence. Read-only text is
/// searchable, while each hit records whether it has a safe editing host.
pub fn find(
    document: &Document,
    query: &str,
    case_sensitive: bool,
    backwards: bool,
    previous: Option<&TextMatch>,
    scope: Option<&Range>,
) -> Option<TextMatch> {
    let search = matcher(query, case_sensitive)?;
    let content = document.get_element_by_id("content")?;
    let runs = text_runs(&content);
    let hits: Vec<_> = runs
        .iter()
        .flat_map(|run| match_ranges(&search, &run.text).map(move |bytes| (run, bytes)))
        .filter(|(run, bytes)| within_scope(scope, run, bytes))
        .collect();
    let count = hits.len();
    if count == 0 {
        return None;
    }
    let selection_limited = scope.is_some();
    let previous = previous.filter(|hit| {
        hit.query == query
            && hit.case_sensitive == case_sensitive
            && hit.selection_limited == selection_limited
    });
    let index = if let Some(previous) = previous {
        let same = hits
            .iter()
            .position(|(run, bytes)| previous.matches_run(run, bytes));
        match (same, backwards) {
            (Some(index), true) => (index + count - 1) % count,
            (Some(index), false) => (index + 1) % count,
            // After a replacement or rerender the next match may now occupy
            // the old ordinal, although its original nodes no longer exist.
            (None, false) => previous.position.saturating_sub(1) % count,
            (None, true) => (previous.position.saturating_sub(1) % count + count - 1) % count,
        }
    } else if backwards {
        count - 1
    } else {
        0
    };
    let (run, bytes) = &hits[index];
    Some(TextMatch {
        position: index + 1,
        count,
        query: query.into(),
        case_sensitive,
        selection_limited,
        start: run.point(bytes.start, false)?,
        end: run.point(bytes.end, true)?,
        host: run.host.clone(),
        snapshot: run.text.clone(),
        bytes: bytes.clone(),
    })
}

fn within_scope(scope: Option<&Range>, run: &TextRun, bytes: &ByteRange<usize>) -> bool {
    scope.is_none_or(|scope| {
        if scope.collapsed() {
            return false;
        }
        [(bytes.start, false), (bytes.end, true)]
            .into_iter()
            .all(|(byte, end)| {
                run.point(byte, end).is_some_and(|point| {
                    scope
                        .is_point_in_range(&point.node, point.offset)
                        .unwrap_or(false)
                })
            })
    })
}

/// Selects and scrolls to the match. The writer may continue using the panel
/// or move the caret into the document.
pub fn show(document: &Document, hit: &TextMatch) -> Option<()> {
    let range = hit.range(document)?;
    let selection = document.get_selection().ok()??;
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()?;
    let options = ScrollIntoViewOptions::new();
    options.set_block(ScrollLogicalPosition::Nearest);
    hit.start
        .node
        .parent_element()?
        .scroll_into_view_with_scroll_into_view_options(&options);
    Some(())
}

/// Replaces exactly the still-current occurrence and writes its editing host
/// back to the corresponding source range.
pub fn replace(
    document: &Document,
    source: RwSignal<String>,
    hit: &TextMatch,
    replacement: &str,
) -> Result<usize, &'static str> {
    let host = hit
        .host
        .as_ref()
        .ok_or("This match is in read-only content.")?;
    validate_replacement(replacement)?;
    let content = document.get_element_by_id("content").ok_or(STALE)?;
    let valid = text_runs(&content).iter().any(|run| {
        run.host.as_ref() == Some(host)
            && run.text == hit.snapshot
            && hit.matches_run(run, &hit.bytes)
    });
    if !valid {
        return Err(STALE);
    }
    let line = host
        .get_attribute(EDIT_LINE)
        .and_then(|line| line.parse().ok())
        .ok_or(STALE)?;
    if replacement == &hit.snapshot[hit.bytes.clone()] {
        return Ok(line);
    }
    let range = hit.range(document).ok_or(STALE)?;
    let before = source.get_untracked();
    let node = replacement_node(document, host, replacement, hit.bytes.start == 0)?;
    let snapshot = host.inner_html();
    if write_range(&range, node.as_ref()).is_err() {
        host.set_inner_html(&snapshot);
        return Err(STALE);
    }
    wysiwyg::sync_block(host, &content, source);
    if before == source.get_untracked() {
        host.set_inner_html(&snapshot);
        return Err("The replacement could not be written to this block.");
    }
    Ok(line)
}

fn validate_replacement(text: &str) -> Result<(), &'static str> {
    if text.chars().any(char::is_control) {
        Err("Enter replacement text on a single line.")
    } else {
        Ok(())
    }
}

fn replacement_node(
    document: &Document,
    host: &Element,
    replacement: &str,
    at_start: bool,
) -> Result<Option<Node>, &'static str> {
    if replacement.is_empty() {
        return Ok(None);
    }
    let literal = if host.has_attribute(VERBATIM) {
        replacement.into()
    } else {
        literal_replacement(replacement, at_start)
    };
    if literal == replacement {
        return Ok(Some(document.create_text_node(replacement).into()));
    }
    let token = document.create_element("span").map_err(|_| STALE)?;
    token
        .set_attribute(PROTECTED_SOURCE, &literal)
        .map_err(|_| STALE)?;
    token.set_text_content(Some(replacement));
    Ok(Some(token.into()))
}

fn write_range(range: &Range, node: Option<&Node>) -> Result<(), &'static str> {
    range.delete_contents().map_err(|_| STALE)?;
    if let Some(node) = node {
        range.insert_node(node).map_err(|_| STALE)?;
    }
    Ok(())
}

struct HostEdit {
    host: Element,
    source_lines: (usize, usize),
    snapshot: String,
}

fn host_edits(ranges: &[&Element]) -> Result<Vec<HostEdit>, &'static str> {
    let mut hosts: Vec<HostEdit> = Vec::new();
    for host in ranges {
        if hosts.iter().any(|known| &known.host == *host) {
            continue;
        }
        let line = host
            .get_attribute(EDIT_LINE)
            .and_then(|line| line.parse().ok())
            .ok_or(STALE)?;
        let end = host
            .get_attribute(EDIT_END)
            .and_then(|line| line.parse().ok())
            .unwrap_or(line);
        hosts.push(HostEdit {
            host: (*host).clone(),
            source_lines: (line, end),
            snapshot: host.inner_html(),
        });
    }
    hosts.sort_by_key(|host| host.source_lines);
    Ok(hosts)
}

/// Replaces current editable matches as one command while skipping read-only
/// and protected runs. Edits are applied from the last DOM range to the first
/// and each source range is then written once.
pub fn replace_all(
    document: &Document,
    source: RwSignal<String>,
    query: &str,
    case_sensitive: bool,
    replacement: &str,
    scope: Option<&Range>,
) -> Result<(usize, Option<usize>), &'static str> {
    validate_replacement(replacement)?;
    let Some(search) = matcher(query, case_sensitive) else {
        return Ok((0, None));
    };
    let content = document.get_element_by_id("content").ok_or(STALE)?;
    let runs = text_runs(&content);
    let mut pending = Vec::new();
    let mut matched_hosts = Vec::new();
    for run in &runs {
        let Some(host) = run.host.as_ref() else {
            continue;
        };
        for bytes in match_ranges(&search, &run.text) {
            if &run.text[bytes.clone()] == replacement || !within_scope(scope, run, &bytes) {
                continue;
            }
            let start = run.point(bytes.start, false).ok_or(STALE)?;
            let end = run.point(bytes.end, true).ok_or(STALE)?;
            let range = dom_range(document, &start, &end).ok_or(STALE)?;
            let node = replacement_node(document, host, replacement, bytes.start == 0)?;
            pending.push((range, node));
            matched_hosts.push(host);
        }
    }
    if pending.is_empty() {
        return Ok((0, None));
    }

    let hosts = host_edits(&matched_hosts)?;
    let mut writers: Vec<&HostEdit> = Vec::new();
    for host in &hosts {
        if let Some(prior) = writers.last() {
            if prior.source_lines == host.source_lines {
                // Multiple editable cells write back the same table body.
                continue;
            }
            if prior.source_lines.1 >= host.source_lines.0 {
                return Err(
                    "Some matches belong to overlapping source blocks. Replace those matches one at a time.",
                );
            }
        }
        writers.push(host);
    }
    let focus_line = writers.first().map(|host| host.source_lines.0);
    let restore_hosts = || {
        for host in hosts.iter().rev() {
            host.host.set_inner_html(&host.snapshot);
        }
    };
    for (range, node) in pending.iter().rev() {
        if let Err(error) = write_range(range, node.as_ref()) {
            restore_hosts();
            return Err(error);
        }
    }

    // sync_block may move line annotations if a match spanned a soft wrap.
    // Retain them so a failed source update can restore the entire command.
    let nodes = content
        .query_selector_all(&format!("[{EDIT_LINE}]"))
        .map_err(|_| {
            restore_hosts();
            STALE
        })?;
    let coordinates: Vec<_> = (0..nodes.length())
        .filter_map(|index| {
            let element: Element = nodes.item(index)?.unchecked_into();
            let line = element.get_attribute(EDIT_LINE)?;
            let end = element.get_attribute(EDIT_END);
            Some((element, line, end))
        })
        .collect();
    let original = source.get_untracked();
    batch(|| {
        for host in writers {
            let before = source.get_untracked();
            wysiwyg::sync_block(&host.host, &content, source);
            if before == source.get_untracked() {
                source.set(original);
                for (element, line, end) in coordinates {
                    let _ = element.set_attribute(EDIT_LINE, &line);
                    if let Some(end) = end {
                        let _ = element.set_attribute(EDIT_END, &end);
                    } else {
                        let _ = element.remove_attribute(EDIT_END);
                    }
                }
                restore_hosts();
                return Err("The replacements could not all be written to their source blocks.");
            }
        }
        Ok((pending.len(), focus_line))
    })
}

fn literal_replacement(text: &str, at_start: bool) -> String {
    let mut output = String::new();
    for (index, ch) in text.chars().enumerate() {
        if matches!(
            ch,
            '&' | '<'
                | '>'
                | '*'
                | '_'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '~'
                | '^'
                | '\x60'
                | '#'
                | '|'
                | '\\'
        ) || (at_start
            && index == 0
            && matches!(ch, '=' | '.' | '/' | ':' | '\'' | '-' | '%' | '+'))
        {
            output.push_str(&format!("&#{};", ch as u32));
        } else {
            output.push(ch);
        }
    }
    output
}

#[derive(Default)]
struct TextRuns {
    current: TextRun,
    complete: Vec<TextRun>,
}

fn text_runs(content: &Element) -> Vec<TextRun> {
    let mut runs = TextRuns::default();
    let mut generated_prefix = 0;
    runs.walk(content.as_ref(), content, None, &mut generated_prefix);
    runs.finish();
    runs.complete
}

impl TextRuns {
    fn finish(&mut self) {
        let run = std::mem::take(&mut self.current);
        if !run.text.is_empty() {
            self.complete.push(run);
        }
    }

    fn append_text(
        &mut self,
        node: &Node,
        text: &str,
        offset: u32,
        group: &Element,
        host: Option<&Element>,
    ) {
        if text.is_empty() {
            return;
        }
        if self.current.group.as_ref() != Some(group) || self.current.host.as_ref() != host {
            self.finish();
            self.current.group = Some(group.clone());
            self.current.host = host.cloned();
        }
        let start = self.current.text.len();
        self.current.text.push_str(text);
        self.current.nodes.push(TextNode {
            node: node.clone(),
            range: start..self.current.text.len(),
            offset,
        });
    }

    fn walk(
        &mut self,
        node: &Node,
        group: &Element,
        host: Option<&Element>,
        generated_prefix: &mut usize,
    ) {
        if node.node_type() == Node::TEXT_NODE {
            if let Some(text) = node.node_value() {
                let mut split = (*generated_prefix).min(text.len());
                if !text.is_char_boundary(split) {
                    // A stale annotation may no longer fit the text exactly.
                    // Treat the affected text node as read-only in that case.
                    split = text.len();
                }
                *generated_prefix = generated_prefix.saturating_sub(split);
                let (prefix, authored) = text.split_at(split);
                self.append_text(node, prefix, 0, group, None);
                if let Ok(offset) = prefix.encode_utf16().count().try_into() {
                    self.append_text(node, authored, offset, group, host);
                }
            }
            return;
        }
        if node.node_type() != Node::ELEMENT_NODE {
            return;
        }
        let element: &Element = node.unchecked_ref();
        let tag = element.tag_name();
        if element.has_attribute("hidden")
            || element.get_attribute("aria-hidden").as_deref() == Some("true")
            || matches!(
                tag.as_str(),
                "SCRIPT" | "STYLE" | "TEMPLATE" | "BUTTON" | "INPUT" | "TEXTAREA" | "SELECT"
            )
        {
            return;
        }
        if tag == "BR" || tag == "HR" {
            self.finish();
            return;
        }
        let isolated = element.has_attribute(PROTECTED_SOURCE)
            || (tag == "A" && element.has_attribute("data-edit-link"))
            || element.get_attribute("contenteditable").as_deref() == Some("false");
        let block = matches!(
            tag.as_str(),
            "DIV"
                | "SECTION"
                | "P"
                | "H1"
                | "H2"
                | "H3"
                | "H4"
                | "H5"
                | "H6"
                | "LI"
                | "DT"
                | "DD"
                | "TD"
                | "TH"
                | "CAPTION"
                | "PRE"
                | "BLOCKQUOTE"
                | "FIGCAPTION"
        );
        let group = if block || isolated { element } else { group };
        let host = if isolated {
            None
        } else if element.has_attribute(EDIT_LINE)
            && element
                .unchecked_ref::<web_sys::HtmlElement>()
                .is_content_editable()
        {
            Some(element)
        } else {
            host
        };
        if block || isolated {
            self.finish();
        }
        // Generated caption numbers share a DOM text node with their source
        // caption. Split the run even when there is no element boundary.
        let mut local_prefix = element.get_attribute(GENERATED_PREFIX).map(|prefix| {
            let displayed = element.text_content().unwrap_or_default();
            if displayed.starts_with(&prefix) {
                prefix.len()
            } else {
                displayed.len()
            }
        });
        let generated_prefix = local_prefix.as_mut().unwrap_or(generated_prefix);
        let mut child = node.first_child();
        while let Some(node) = child {
            child = node.next_sibling();
            self.walk(&node, group, host, generated_prefix);
        }
        if block || isolated {
            self.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_is_literal_and_case_can_be_selected() {
        let query = "Valve [A]*";
        assert!(matcher(query, false).unwrap().is_match("valve [a]*"));
        assert!(!matcher(query, true).unwrap().is_match("valve [a]*"));
        assert!(!matcher(query, false).unwrap().is_match("valve aaa"));
        assert!(matcher("", false).is_none());
    }

    #[test]
    fn unicode_matches_map_to_utf16_offsets_without_splitting_surrogates() {
        let text = "🔧 Øl è é 🔧abc";
        let word = matcher("øl", false).unwrap().find(text).unwrap();
        assert_eq!(&text[word.range()], "Øl");
        assert_eq!(utf16_offset(text, 0, word.start()), Some(3));
        assert_eq!(utf16_offset(text, 0, word.end()), Some(5));
        assert_eq!(utf16_offset(text, 0, 1), None);
    }

    #[test]
    fn soft_line_wraps_search_as_displayed_spaces() {
        let text = "Loosen the\nretaining\u{a0}nut.";
        let found = matcher("the retaining nut", true)
            .unwrap()
            .find(text)
            .unwrap();
        assert_eq!(&text[found.range()], "the\nretaining\u{a0}nut");
    }

    #[test]
    fn replacement_text_cannot_turn_into_markup() {
        assert_eq!(
            literal_replacement("*[A] & B", false),
            "&#42;&#91;A&#93; &#38; B"
        );
        assert_eq!(literal_replacement(". Start", true), "&#46; Start");
        assert_eq!(literal_replacement("Valve.", true), "Valve.");
    }

    #[test]
    fn a_search_match_cannot_split_a_combining_or_joined_character() {
        assert!(!match_boundary("e\u{301}", 1));
        assert!(!match_boundary("👩‍⚕️", "👩".len()));
        assert!(!match_boundary("👍🏿", "👍".len()));
        assert!(!match_boundary("🇸🇪", "🇸".len()));
        assert!(match_boundary("🇸🇪 🇫🇮", "🇸🇪".len()));
        assert!(match_boundary("φX", "φ".len()));
    }
}
