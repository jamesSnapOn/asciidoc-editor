//! In-place editing of source-proven sections of local includes.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    future::Future,
    sync::{Arc, Mutex},
    task::Poll,
};

use super::paths::{expand_include_target, header_values, origin_name};
use asciidoc_html5::Options;
use asciidoc_parser::{
    Document, HasSpan, Parser, SafeMode, Span,
    attributes::Attrlist,
    blocks::{
        Block, DataFormat, FindBlocks, IsBlock, ListType, SectionBlock, SectionType,
        SimpleBlockStyle, TableBlock,
    },
    parser::{Fidelity, IncludeContent, IncludeFileHandler, IncludeResolution},
};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, HtmlDocument, HtmlElement, KeyboardEvent};

use crate::{
    callout_edit, inline, legacy_title, line_ends, list_projection, source::LineRange,
    verbatim_edit::CodeLine,
};

pub(crate) const INCLUDED_TASK: &str = "data-included-task";
const INCLUDED_TASK_LABEL: &str = "data-included-task-label";
pub(crate) const INCLUDED_LIST_ITEM: &str = "data-edit-included-item";
pub(crate) const INCLUDED_CODE: &str = "data-edit-included-code";
pub(crate) const INCLUDED_PARAGRAPH: &str = "data-edit-included-paragraph";
pub(crate) const INCLUDED_SECTION: &str = "data-edit-included-section";
const INCLUDED_CODE_ENDING: &str = "[data-included-code-ending]";
const INCLUDED_PARAGRAPH_HISTORY: &str = "data-edit-included-paragraph-history";
const INCOMPLETE_COMPOSITION: &str = "data-included-links-unresolved";
/// How many included files one pass puts in the document, with each use of the
/// same file counted. A pass parses a document up to four times, and all of
/// them count. Only files that include others many times over come here.
const MOST_USES: usize = 16_000;
/// How deep the parser goes into included files. It leaves an include that is
/// deeper as text.
const MOST_NESTED: usize = 64;
/// How often one pass can get that deep before files that are being read can't be
/// included again. A circle gets there once in each parse, but one that branches
/// goes there again and again.
const MOST_ENDS: usize = 4;
const BLANK_LINE_MARKER: char = '\u{200B}';

/// What became of a text that a file has now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Refreshed {
    Taken,
    /// It is the text that was there already.
    Same,
    /// The page doesn't have the file.
    NotLoaded,
    /// The page has edits in the file, or another text than the replaced one.
    Kept,
}

#[derive(Clone)]
pub(crate) struct Composition {
    root: String,
    state: Arc<Mutex<State>>,
}

impl fmt::Debug for Composition {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Composition")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct State {
    requested: HashSet<String>,
    unresolved_include: bool,
    /// What the last pass couldn't include: the project path of each file, or
    /// what the document says when that leads to none.
    left_out: Vec<String>,
    filtered: HashSet<String>,
    numeric_excerpts: HashMap<String, HashSet<String>>,
    requests: Vec<Request>,
    paths: HashMap<String, String>,
    files: HashMap<String, File>,
    /// The files that the last pass put in the document, in reading order and
    /// once for each use. `files` also keeps what only an earlier pass needed.
    included: Vec<String>,
    /// The files that the parser is in now, each included by the one before.
    reading: Vec<Reading>,
    /// How often it was as deep as it goes.
    ends: usize,
    heading_proofs: HashMap<String, HeadingProofs>,
    pending_modern_headings: HashSet<String>,
    focus: Option<EditFocus>,
    inline_typing: Option<OwnedLine>,
    history: Option<Callback<String>>,
    root_source: String,
    root_attributes: HashMap<String, String>,
    generation: u64,
    /// Whether it was made by [`Composition::with_files`].
    is_copy: bool,
}

/// A use of an included file.
struct Reading {
    file: String,
    /// The includes in it that the parser hasn't come to, from the target to the
    /// end of the line. Only known for a file that is already being read, where
    /// it tells one use of the file from the other.
    left: Option<Vec<String>>,
}

impl Reading {
    /// Whether this include can be in this use of the file.
    fn takes(&mut self, target: &str, attributes: &str) -> bool {
        let Some(left) = &mut self.left else {
            return true;
        };
        let found = left.iter().position(|next| {
            next.split_once('[').is_some_and(|(name, rest)| {
                let end = rest.strip_prefix(attributes);
                (name == target || name.contains('{'))
                    && end.is_some_and(|end| end.starts_with(']'))
            })
        });
        // Those before it weren't in effect.
        if let Some(found) = found {
            left.drain(..=found);
        }
        found.is_some()
    }
}

impl State {
    fn leave_out(&mut self, file: &str) {
        self.unresolved_include = true;
        if !self.left_out.iter().any(|known| known == file) {
            self.left_out.push(file.to_owned());
        }
    }

    /// Notes that `from` includes `owner` with this target and these attributes,
    /// unless that would have no end. `part` has the attributes that choose a
    /// part of the file, with their final values.
    ///
    /// The parser stops a circle by its depth, but one that branches doubles at
    /// each level and would never finish. The number of uses doesn't tell it
    /// from files that rightly take many parts from each other, but those never
    /// get as deep.
    fn include(
        &mut self,
        from: Option<&str>,
        (target, attributes): (&str, &str),
        owner: &str,
        part: &str,
    ) -> bool {
        // The parser goes on in the last file that has such an include.
        while let Some(last) = self.reading.last_mut() {
            if from == Some(last.file.as_str()) && last.takes(target, attributes) {
                break;
            }
            self.reading.pop();
        }
        let circles = self.reading.iter().any(|reading| reading.file == owner);
        if self.included.len() == MOST_USES || circles && self.ends == MOST_ENDS {
            return false;
        }
        let left = circles.then(|| {
            let source = self.files.get(owner).map_or("", |file| &file.source);
            includes_in(source, part)
        });
        self.reading.push(Reading {
            file: owner.to_owned(),
            left,
        });
        self.ends += usize::from(circles && self.reading.len() >= MOST_NESTED);
        self.included.push(owner.to_owned());
        true
    }
}

/// The includes in a file, or in the `part` that these attributes choose, each
/// from its target to the end of the line. One that is missed can make a circle
/// endless, and one too many costs little, so it counts what isn't sure.
fn includes_in(source: &str, part: &str) -> Vec<String> {
    let part = (!part.is_empty()).then(|| excerpt(source, part)).flatten();
    let mut includes = Vec::new();
    let mut comment = None;
    for line in part.as_deref().unwrap_or(source).lines() {
        if line.len() >= 4 && line.bytes().all(|byte| byte == b'/') {
            if comment.is_none() {
                comment = Some(line);
            } else if comment == Some(line) {
                comment = None;
            }
        } else if line.starts_with("endif::") {
            // The comment can have started where the condition isn't met.
            comment = None;
        }
        if comment.is_some() || line.starts_with("//") {
            continue;
        }
        let condition = line.starts_with("ifdef::") || line.starts_with("ifndef::");
        for (at, name) in line.match_indices("include::") {
            let before = &line[..at];
            // Also in a condition on the same line, or at the start of a cell,
            // which can have a separator of its own.
            if condition
                || !before.ends_with([' ', '\t', '\\'])
                || matches!(before.trim_end().chars().last(), None | Some('|' | '!'))
            {
                includes.push(line[at + name.len()..].to_owned());
            }
        }
    }
    includes
}

/// Whether an include has `/..` after an attribute, which takes the attribute
/// out of the name that [`origin_name`] gives it.
fn hides_attribute(source: &str) -> bool {
    source.lines().any(|line| {
        let written = line.split_once("include::").map(|(_, include)| include);
        let target = written.and_then(|include| include.split('[').next());
        let after = target.and_then(|target| target.split_once('{'));
        after.is_some_and(|(_, rest)| rest.contains("/.."))
    })
}

struct Request {
    origin: String,
    owner: String,
    target: String,
}

struct File {
    original: String,
    source: String,
    revision: Option<String>,
    undo: Vec<StructureChange>,
    redo: Vec<StructureChange>,
    attributes: HashMap<String, String>,
}

#[derive(Default)]
struct HeadingProofs {
    attempted: Option<String>,
    certified: Vec<(String, legacy_title::Conversion)>,
    destinations: Vec<(String, Vec<legacy_title::PublishedHeading>)>,
}

struct StructureChange {
    previous: String,
    next: String,
    before: EditFocus,
    after: EditFocus,
}

#[derive(Clone)]
struct EditFocus {
    location: OwnedLine,
    checkbox: bool,
    caret: Option<EditCaret>,
}

#[derive(Clone, Copy)]
enum EditCaret {
    Verbatim(u32),
    Inline(InlineCaret),
    AfterHardBreak(u32),
    SelectText,
    OwnedOccurrence(usize),
    OwnerHistory,
}

#[derive(Clone, Copy)]
struct InlineCaret {
    text: u32,
    breaks: u32,
}

#[derive(Clone)]
pub(crate) struct OwnedLine {
    pub(crate) rendered: usize,
    owner: String,
    line: usize,
    line_count: usize,
    prefix: String,
    suffix: String,
    target: Target,
    task: Option<bool>,
    heading_caption: Option<String>,
    implicit_heading_id: Option<String>,
    table_text: Option<String>,
    callouts: Option<CalloutBinding>,
    section: Option<OwnedSection>,
}

#[derive(Clone)]
struct OwnedSection {
    id: String,
    subtree: Option<LineRange>,
    has_generated_destinations: bool,
    has_document_attributes: bool,
}

#[derive(Clone, Copy)]
struct CalloutBinding {
    explanations: Option<LineRange>,
}

pub(crate) struct IncludedCallout {
    pub(crate) location: OwnedLine,
    pub(crate) source: String,
    pub(crate) target: CodeLine,
    pub(crate) items: Vec<callout_edit::CalloutItem>,
}

pub(crate) struct IncludedSectionDeletion {
    pub(crate) title: String,
    original: String,
    next: String,
    before: EditFocus,
    after: EditFocus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Paragraph,
    Heading,
    LegacyHeading,
    Verbatim,
    ListItem(usize),
    TableCell {
        row: usize,
        cell: usize,
        group: TableRow,
    },
}

#[derive(Clone, Copy)]
enum LineEdit {
    Insert,
    JoinPrevious,
    JoinNext,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableRow {
    Head,
    Body(usize),
    Foot,
}

impl OwnedLine {
    fn selector(&self) -> String {
        let line = format!("[data-owned-line='{}']", self.rendered);
        match self.target {
            Target::Paragraph => format!("div.paragraph{line} > p"),
            Target::Verbatim => {
                format!("div:is(.listingblock,.literalblock){line} > .content > pre")
            }
            Target::Heading | Target::LegacyHeading => {
                let heading = ":is(h1,h2,h3,h4,h5,h6)";
                format!("div{line}[class^='sect'] > {heading}, {heading}{line}")
            }
            Target::ListItem(item) => {
                format!(
                    "div:is(.ulist,.olist){line} > :is(ul,ol) > li:nth-child({item}) > p:first-child"
                )
            }
            Target::TableCell { cell, group, .. } => {
                let row = match group {
                    TableRow::Head => "thead > tr:first-child".to_owned(),
                    TableRow::Body(row) => format!("tbody > tr:nth-child({row})"),
                    TableRow::Foot => "tfoot > tr:first-child".to_owned(),
                };
                let cell = format!(
                    "table.tableblock{line} > {row} > :is(td,th):nth-child({})",
                    cell + 1
                );
                if group == TableRow::Head {
                    cell
                } else {
                    format!("{cell} > p.tableblock:only-child")
                }
            }
        }
    }

    fn same_source(&self, other: &Self) -> bool {
        self.owner == other.owner
            && self.line == other.line
            && self.line_count == other.line_count
            && match (self.target, other.target) {
                (
                    Target::TableCell { row, cell, .. },
                    Target::TableCell {
                        row: other_row,
                        cell: other_cell,
                        ..
                    },
                ) => row == other_row && cell == other_cell,
                (Target::TableCell { .. }, _) | (_, Target::TableCell { .. }) => false,
                (Target::LegacyHeading, _) | (_, Target::LegacyHeading) => {
                    self.target == other.target
                }
                (Target::Verbatim, _) | (_, Target::Verbatim) => self.target == other.target,
                (Target::ListItem(_), Target::ListItem(_)) => true,
                (Target::ListItem(_), _) | (_, Target::ListItem(_)) => false,
                _ => true,
            }
    }

    fn element(&self, content: &Element) -> Option<Element> {
        unique_element(content, &self.selector())
    }

    fn text_range(&self, source: &str) -> Option<std::ops::Range<usize>> {
        let first = super::physical_line(source, self.line)?;
        let last = super::physical_line(source, self.line + self.line_count - 1)?;
        source[first.start..last.end]
            .strip_prefix(&self.prefix)?
            .strip_suffix(&self.suffix)?;
        Some(first.start + self.prefix.len()..last.end - self.suffix.len())
    }

    fn wrapped_list_item(&self) -> bool {
        self.line_count > 1 && self.is_list_item()
    }

    fn wrapped_text(&self) -> bool {
        self.wrapped_list_item() || self.line_count > 1 && self.target == Target::Paragraph
    }

    fn is_list_item(&self) -> bool {
        matches!(self.target, Target::ListItem(_))
    }

    pub(crate) fn matches_list_element(&self, item: &Element) -> bool {
        self.is_list_item()
            && item
                .owner_document()
                .and_then(|document| document.get_element_by_id("content"))
                .and_then(|content| self.element(&content))
                .and_then(|text| text.closest("li").ok().flatten())
                .as_ref()
                == Some(item)
    }

    pub(crate) fn comment_position(&self) -> (&str, usize, usize) {
        (&self.owner, self.line, self.line + self.line_count - 1)
    }

    pub(crate) fn owner_file(&self) -> &str {
        &self.owner
    }

    fn text_projection(&self, expected: String) -> list_projection::Text {
        list_projection::Text {
            range: LineRange {
                start: self.line,
                end: self.line + self.line_count - 1,
            },
            expected,
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            task: self.task,
        }
    }

    fn text_on_canvas(&self, element: &Element) -> String {
        if self.target == Target::Verbatim {
            without_blank_line_marker(
                element.as_ref(),
                element.query_selector(INCLUDED_CODE_ENDING).ok().flatten(),
            )
        } else {
            inline::block_text(&inline::from_node(element))
        }
    }

    fn task_character(&self) -> Option<usize> {
        let checked = self.task?;
        let prefix = self.prefix.trim_end_matches([' ', '\t']);
        let start = prefix.len().checked_sub(3)?;
        match (checked, prefix.get(start..)?) {
            (false, "[ ]") | (true, "[x]" | "[*]") => Some(start + 1),
            _ => None,
        }
    }
}

impl State {
    fn record_member(&mut self, owner: &str) {
        // Every owner participates in the same bounded history as the main document.
        if let Some(file) = self.files.get_mut(owner)
            && file.undo.len() > crate::app::HISTORY_DEPTH
        {
            file.undo.remove(0);
        }
        for file in self.files.values_mut() {
            file.redo.clear();
        }
        if let Some(history) = self.history {
            history.run(owner.to_owned());
        }
    }

    fn record_text(&mut self, location: &OwnedLine, updated: String) -> Option<(String, bool)> {
        let continuing = self.inline_typing.as_ref().is_some_and(|active| {
            active.rendered == location.rendered && active.same_source(location)
        });
        let file = self.files.get_mut(&location.owner)?;
        file.revision.as_ref()?;
        let previous = std::mem::replace(&mut file.source, updated.clone());
        let coalesced = if continuing
            && let Some(last) = file.undo.last_mut()
            && last.next == previous
        {
            last.next = updated;
            true
        } else {
            let focus = EditFocus {
                location: location.clone(),
                checkbox: false,
                caret: None,
            };
            file.undo.push(StructureChange {
                previous: previous.clone(),
                next: updated,
                before: focus.clone(),
                after: focus,
            });
            false
        };
        let intermediate = coalesced
            && file
                .undo
                .last()
                .is_some_and(|last| last.previous != previous);
        if !coalesced {
            self.record_member(&location.owner);
        }
        self.inline_typing = Some(location.clone());
        Some((previous, intermediate))
    }

    fn legacy_proof(&self, owner: &str, source: &str) -> Option<&legacy_title::Conversion> {
        self.heading_proofs
            .get(owner)?
            .certified
            .iter()
            .find_map(|(original, proof)| (original == source).then_some(proof))
    }

    fn modern_destinations(
        &self,
        owner: &str,
        source: &str,
    ) -> Option<&[legacy_title::PublishedHeading]> {
        self.heading_proofs
            .get(owner)?
            .destinations
            .iter()
            .find_map(|(original, ids)| (original == source).then_some(ids.as_slice()))
    }

    fn confirms_modern_id(&self, location: &OwnedLine, id: &str) -> bool {
        let Some(file) = self.files.get(&location.owner) else {
            return false;
        };
        let written = location
            .line
            .checked_sub(1)
            .and_then(|line| file.source.lines().nth(line));
        self.modern_destinations(&location.owner, &file.source)
            .is_some_and(|headings| {
                headings.iter().any(|heading| {
                    heading.line == location.line
                        && heading.id == id
                        && written == Some(heading.source.as_str())
                })
            })
    }

    fn request_heading_proofs(&mut self, generation: u64) -> Vec<(String, String)> {
        if self.generation != generation {
            return Vec::new();
        }
        let requests: Vec<_> = self
            .files
            .iter()
            .filter(|(owner, file)| {
                file.revision.is_some()
                    && self
                        .heading_proofs
                        .get(*owner)
                        .and_then(|state| state.attempted.as_ref())
                        != Some(&file.source)
                    && ((self.legacy_proof(owner, &file.source).is_none()
                        && legacy_title::needs_section_check(&file.source))
                        || (self.modern_destinations(owner, &file.source).is_none()
                            && self.pending_modern_headings.contains(*owner)))
            })
            .map(|(owner, file)| (owner.clone(), file.source.clone()))
            .collect();
        for (owner, source) in &requests {
            self.heading_proofs
                .entry(owner.clone())
                .or_default()
                .attempted = Some(source.clone());
        }
        requests
    }

    fn owned_verbatim(
        &self,
        document: &Document<'_>,
        block: &Block<'_>,
        explanations: Option<Span<'_>>,
    ) -> Option<OwnedLine> {
        let body = crate::verbatim_edit::listing_content(block)?.original();
        let outer = block.span();
        if body.col() != 1 || outer.col() != 1 || !is_root_span(document.span(), body) {
            return None;
        }
        let (owner, file, start) = self.owned_block_origin(document, outer)?;
        let line = start + body.line().checked_sub(outer.line())?;
        let callouts = match explanations {
            None => Some(CalloutBinding { explanations: None }),
            Some(span) => self
                .owned_block_origin(document, span)
                .filter(|(list_owner, _, _)| *list_owner == owner)
                .map(|(_, _, start)| CalloutBinding {
                    explanations: Some(LineRange {
                        start,
                        end: start + span.data().lines().count() - 1,
                    }),
                }),
        };
        let location = OwnedLine {
            rendered: outer.line(),
            owner: owner.to_owned(),
            line,
            line_count: body.data().split('\n').count(),
            prefix: String::new(),
            suffix: String::new(),
            target: Target::Verbatim,
            task: None,
            heading_caption: None,
            implicit_heading_id: None,
            table_text: None,
            callouts,
            section: None,
        };
        let range = location.text_range(&file.source)?;
        (file.source[range].replace("\r\n", "\n") == body.data().replace("\r\n", "\n"))
            .then_some(location)
    }

    fn locate(
        &self,
        document: &Document<'_>,
        parsed: usize,
        rendered: usize,
        raw: &str,
        column: usize,
        target: Target,
    ) -> Option<OwnedLine> {
        let origin = document.source_map().origin_at(parsed, 1);
        let file_name = origin.file?;
        let owner = self.paths.get(file_name)?;
        let file = self.files.get(owner)?;
        if origin.fidelity != Fidelity::Verbatim {
            return None;
        }
        // A selected slice may be numbered from its start. The entire line
        // must identify exactly one location in the original file.
        let (line, original) = if self.filtered.contains(file_name) {
            let mut candidates = file
                .source
                .lines()
                .enumerate()
                .filter(|(_, line)| line.trim_end() == raw.trim_end());
            let (index, original) = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
            (index + 1, original)
        } else {
            (
                origin.line,
                file.source.lines().nth(origin.line.checked_sub(1)?)?,
            )
        };
        let trimmed = original.trim_end();
        if trimmed != raw.trim_end() || column >= trimmed.len() {
            return None;
        }
        Some(OwnedLine {
            rendered,
            owner: owner.clone(),
            line,
            line_count: 1,
            prefix: original[..column].to_owned(),
            suffix: original[trimmed.len()..].to_owned(),
            target,
            task: None,
            heading_caption: None,
            implicit_heading_id: None,
            table_text: None,
            callouts: None,
            section: None,
        })
    }

    fn locate_legacy_heading(
        &self,
        document: &Document<'_>,
        raw: &[&str],
        section: &SectionBlock<'_>,
        rendered: usize,
    ) -> Option<(OwnedLine, bool)> {
        let title = section.section_title_source();
        if !is_root_span(document.span(), title) {
            return None;
        }
        let line = title.line();
        let origin = document.source_map().origin_at(line, 1);
        let underline_origin = document.source_map().origin_at(line + 1, 1);
        let file_name = origin.file?;
        if origin.file != underline_origin.file
            || origin.fidelity != Fidelity::Verbatim
            || underline_origin.fidelity != Fidelity::Verbatim
        {
            return None;
        }
        let owner = self.paths.get(file_name)?;
        let file = self.files.get(owner)?;
        let proof = self.legacy_proof(owner, &file.source)?;
        let marker = raw.get(line)?.trim_end();
        let heading = proof.headings.iter().find(|heading| {
            marker == heading.projection_marker()
                && (self.filtered.contains(file_name) || origin.line == heading.line)
                && heading
                    .text
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric)
        })?;
        let written = format!(
            "{} {}",
            "=".repeat(heading.level + 1),
            heading.text.trim_end()
        );
        if raw.get(line.checked_sub(1)?)?.trim_end() != written {
            return None;
        }
        let suffix = heading.text.strip_prefix(title.data().trim_end())?;
        let id = section.id();
        let embedded = id.is_some_and(|id| suffix.trim() == format!("[[{id}]]"));
        if !suffix.trim().is_empty() && !embedded {
            return None;
        }
        let generated = !embedded
            && section.attrlist().and_then(Attrlist::id).is_none()
            && section.anchor().is_none();
        let implicit_heading_id = id
            .filter(|id| {
                generated && heading.id.as_deref() == Some(*id) && can_embed_heading_id(id)
            })
            .map(str::to_owned);
        Some((
            OwnedLine {
                rendered,
                owner: owner.clone(),
                line: heading.line,
                line_count: 1,
                prefix: String::new(),
                suffix: suffix.to_owned(),
                target: Target::LegacyHeading,
                task: None,
                heading_caption: section.caption().map(str::to_owned),
                implicit_heading_id,
                table_text: None,
                callouts: None,
                section: None,
            },
            generated,
        ))
    }

    fn wrapped_text(
        &self,
        document: &Document<'_>,
        rendered_lines: &[&str],
        span: Span<'_>,
        rendered: usize,
        target: Target,
        task: Option<bool>,
    ) -> Option<OwnedLine> {
        if !is_root_span(document.span(), span) {
            return None;
        }
        let body = if target == Target::Paragraph {
            Span::new(visible_paragraph_text(span.data())?)
        } else {
            span
        };
        let line_count = body.data().lines().count();
        let first = span.line().checked_sub(1)?;
        let lines = rendered_lines.get(first..first + line_count)?;
        let (owner, file, line) = self.contiguous_origin(document, span.line(), lines)?;
        let range = LineRange {
            start: line,
            end: line + line_count - 1,
        };
        let original: Vec<_> = file.source.lines().collect();
        let mut plan = list_projection::text_at_range(body, range, &original)?;
        plan.task = task;
        if !matches_wrapped_text(&file.source, target, &plan) {
            return None;
        }
        Some(OwnedLine {
            rendered,
            owner: owner.to_owned(),
            line,
            line_count,
            prefix: plan.prefix,
            suffix: plan.suffix,
            target,
            task,
            heading_caption: None,
            implicit_heading_id: None,
            table_text: None,
            callouts: None,
            section: None,
        })
    }

    fn table_projections(&self, document: &Document<'_>, table: &TableBlock<'_>) -> Vec<OwnedLine> {
        let Some((owner, file, line)) = self.owned_block_origin(document, table.span()) else {
            return Vec::new();
        };
        let header = usize::from(table.header_row().is_some());
        let body = table.body_rows();
        let total_cells = table
            .header_row()
            .into_iter()
            .chain(body)
            .chain(table.footer_row())
            .map(|row| row.cells().len())
            .sum::<usize>();
        let projections: Vec<_> = crate::table_structure::cell_projections(&file.source, line)
            .into_iter()
            .filter_map(|projection| {
                if projection.wrapper.is_some() || projection.source.contains(['\n', '\r']) {
                    return None;
                }
                let (group, cells) = match projection.row.checked_sub(header) {
                    None => (TableRow::Head, table.header_row()?.cells()),
                    Some(row) if row < body.len() => (TableRow::Body(row + 1), body[row].cells()),
                    Some(row) if row == body.len() => (TableRow::Foot, table.footer_row()?.cells()),
                    _ => return None,
                };
                let cell = cells.get(projection.cell)?;
                let offset = cell.span().line().checked_sub(table.span().line())?;
                if projection.source_line != line + offset {
                    return None;
                }
                Some(OwnedLine {
                    rendered: table.span().line(),
                    owner: owner.to_owned(),
                    line,
                    line_count: 1,
                    prefix: String::new(),
                    suffix: String::new(),
                    target: Target::TableCell {
                        row: projection.row,
                        cell: projection.cell,
                        group,
                    },
                    task: None,
                    heading_caption: None,
                    implicit_heading_id: None,
                    table_text: Some(projection.source),
                    callouts: None,
                    section: None,
                })
            })
            .collect();
        if projections.len() == total_cells {
            projections
        } else {
            Vec::new()
        }
    }

    fn owned_block_origin(
        &self,
        document: &Document<'_>,
        span: Span<'_>,
    ) -> Option<(&str, &File, usize)> {
        if !is_root_span(document.span(), span) || span.col() != 1 {
            return None;
        }
        let lines: Vec<_> = span.data().lines().collect();
        self.contiguous_origin(document, span.line(), &lines)
    }

    fn owned_section(
        &self,
        document: &Document<'_>,
        section: &SectionBlock<'_>,
        heading: &OwnedLine,
    ) -> Option<OwnedSection> {
        if section.section_type() == SectionType::Discrete {
            return None;
        }
        let id = section.id()?.to_owned();
        let span = section.span();
        let count = span.data().lines().count();
        let subtree = self
            .owned_block_origin(document, span)
            .and_then(|(owner, _, start)| {
                let map = document.source_map();
                let first = map.origin_at(span.line(), 1);
                let end = start + count - 1;
                (owner == heading.owner
                    && first.file.is_some_and(|file| !self.filtered.contains(file))
                    && (start..=end).contains(&heading.line)
                    && (0..count).all(|offset| {
                        map.origin_at(span.line() + offset, 1).line == start + offset
                    }))
                .then_some(LineRange { start, end })
            });
        // The owner parsed alone can assign a different generated ID from the
        // assembled document after substitutions, prefixes, and collisions.
        let descendants = || {
            section
                .child_blocks()
                .flat_map(|block| std::iter::once(block).chain(block.descendant_blocks()))
        };
        let has_generated_destinations = descendants().any(|child| {
            matches!(child, Block::Section(heading)
                if heading.id().is_some() && heading.attrlist().and_then(Attrlist::id).is_none()
                    && heading.anchor().is_none())
        });
        Some(OwnedSection {
            id,
            subtree,
            has_generated_destinations,
            has_document_attributes: descendants()
                .any(|child| matches!(child, Block::DocumentAttribute(_))),
        })
    }

    fn contiguous_origin(
        &self,
        document: &Document<'_>,
        start: usize,
        lines: &[&str],
    ) -> Option<(&str, &File, usize)> {
        let origin = document.source_map().origin_at(start, 1);
        let filename = origin.file?;
        if lines.is_empty()
            || !(start..start + lines.len()).all(|line| {
                let origin = document.source_map().origin_at(line, 1);
                origin.file == Some(filename) && origin.fidelity == Fidelity::Verbatim
            })
        {
            return None;
        }
        let owner = self.paths.get(filename)?;
        let file = self.files.get(owner)?;
        file.revision.as_ref()?;
        let source: Vec<_> = file.source.lines().collect();
        let matches = |slice: &[&str]| {
            slice
                .iter()
                .zip(lines)
                .all(|(original, rendered)| original.trim_end() == rendered.trim_end())
        };
        let first = if self.filtered.contains(filename) {
            let mut candidates = source
                .windows(lines.len())
                .enumerate()
                .filter(|(_, slice)| matches(slice));
            let (index, _) = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
            index
        } else {
            let first = origin.line.checked_sub(1)?;
            if !matches(source.get(first..first + lines.len())?) {
                return None;
            }
            first
        };
        Some((owner, file, first + 1))
    }
}

impl Composition {
    pub(crate) fn new(root: String) -> Self {
        Self {
            root,
            state: Arc::default(),
        }
    }

    pub(crate) fn options(&self, options: Options, source: &str) -> Options {
        let mut state = self.state.lock().expect("included file cache");
        state.numeric_excerpts.clear();
        state.filtered.clear();
        state.included.clear();
        state.reading.clear();
        state.ends = 0;
        state.unresolved_include = false;
        state.left_out.clear();
        if state.root_source != source {
            let attributes = include_header_attributes(source);
            state.root_source = source.to_owned();
            if attributes != state.root_attributes {
                state.root_attributes = attributes;
                state.generation += 1;
                state.requests.clear();
                state.requested.clear();
                state.paths.clear();
            }
        }
        options
            .safe_mode(SafeMode::Safe)
            .include_file_handler(self.clone())
    }

    /// Re-entering the assembled view retries unavailable topics, without
    /// dropping any successful loads or the edits attached to their owners.
    pub(crate) fn retry_missing(&self) {
        let mut state = self.state.lock().expect("included file cache");
        let State {
            requested, paths, ..
        } = &mut *state;
        requested.retain(|origin| paths.contains_key(origin));
    }

    /// Reads `at_once` files at the same time and keeps them in the order in
    /// which the document asks for them.
    async fn fetch_includes(
        &self,
        resources: &crate::project::Resources,
        pending: Vec<Request>,
        generation: u64,
        at_once: usize,
        current: impl Fn() -> bool,
    ) -> bool {
        let mut pending = pending.into_iter().peekable();
        while pending.peek().is_some() {
            if !current() {
                return false;
            }
            let requests: Vec<_> = pending.by_ref().take(at_once).collect();
            let answers = all(requests
                .iter()
                .map(|request| resources.read(&request.owner, &request.target)))
            .await;
            for (request, included) in requests.into_iter().zip(answers) {
                let Ok(included) = included else {
                    continue;
                };
                // A second snapshot of the opening document would have separate
                // history and could save over a newer draft in this same editor.
                if included.document == self.root || !current() {
                    continue;
                }
                let mut state = self.state.lock().expect("included file cache");
                if generation != state.generation {
                    continue;
                }
                state
                    .paths
                    .insert(request.origin, included.document.clone());
                state
                    .files
                    .entry(included.document)
                    .or_insert_with(|| File {
                        original: included.source.clone(),
                        attributes: include_header_attributes(&included.source),
                        source: included.source,
                        revision: included.revision,
                        undo: Vec::new(),
                        redo: Vec::new(),
                    });
            }
        }
        current()
    }

    /// Resolve a picked document using the same include filters and relative
    /// paths as the canvas. No edits, projection callbacks or autosaves are
    /// registered for a destination being inspected in the link form.
    pub(crate) async fn linked_preview(
        &self,
        resources: &crate::project::Resources,
        source: &str,
        current: impl Fn() -> bool,
    ) -> Option<(crate::render::Preview, bool)> {
        self.assembled(resources, source, true, &Default::default(), 1, current)
            .await
    }

    /// Draws the document with everything it includes, and reads `at_once`
    /// files at the same time. A page that isn't `rich` is for a comparison.
    /// The answer also says whether an include is missing. `None` once
    /// `current` says that nobody waits for the page any more.
    pub(crate) async fn assembled(
        &self,
        resources: &crate::project::Resources,
        source: &str,
        rich: bool,
        overrides: &crate::preview_variant::Overrides,
        at_once: usize,
        current: impl Fn() -> bool,
    ) -> Option<(crate::render::Preview, bool)> {
        loop {
            let preview = match rich {
                true => crate::render::render_with_variant(source, true, Some(self), overrides),
                false => crate::render::render_compared(source, Some(self), overrides),
            };
            let (pending, generation) = {
                let mut state = self.state.lock().expect("included file cache");
                if state.requests.is_empty() {
                    return Some((preview, state.unresolved_include));
                }
                (std::mem::take(&mut state.requests), state.generation)
            };
            if !self
                .fetch_includes(resources, pending, generation, at_once, &current)
                .await
            {
                return None;
            }
        }
    }

    /// The document and the files that are in it, in reading order. A file that
    /// an earlier pass asked for in vain, because a condition wasn't known yet,
    /// isn't among them.
    pub(crate) fn documents(&self) -> Vec<String> {
        let state = self.state.lock().expect("included file cache");
        let mut seen = HashSet::from([&self.root]);
        std::iter::once(&self.root)
            .chain(state.included.iter().filter(|path| seen.insert(*path)))
            .cloned()
            .collect()
    }

    /// The text of each of these [`documents`](Self::documents), also of the
    /// document itself, with the line ends the editor uses.
    pub(crate) fn files(&self) -> BTreeMap<String, String> {
        let documents = self.documents();
        let state = self.state.lock().expect("included file cache");
        let included = documents.into_iter().filter_map(|path| {
            let text = state.files.get(&path)?.source.clone();
            Some((path, line_ends::for_editor(text)))
        });
        let root = (self.root.clone(), state.root_source.clone());
        included.chain([root]).collect()
    }

    /// Whether the last pass couldn't put everything in the document that it
    /// includes.
    pub(crate) fn is_incomplete(&self) -> bool {
        let state = self.state.lock().expect("included file cache");
        state.unresolved_include
    }

    /// The files that the last pass couldn't include, in reading order. Those
    /// outside the project have the name that the document gives them.
    pub(crate) fn left_out(&self) -> Vec<String> {
        let state = self.state.lock().expect("included file cache");
        state.left_out.clone()
    }

    /// A copy of its own in which these documents have these texts, for drawing
    /// the page without reading a file again. An include is missing in it when
    /// its file wasn't loaded before, or when the file can't be told for sure.
    /// Nothing that is done to it reaches this one, and it has nothing to save
    /// or undo.
    pub(crate) fn with_files(&self, texts: &BTreeMap<String, String>) -> Self {
        let state = self.state.lock().expect("included file cache");
        let files = state.files.iter().map(|(path, file)| {
            let source = match texts.get(path) {
                Some(text) if *text != line_ends::for_editor(file.source.clone()) => {
                    line_ends::Layout::read(&file.source).restore(text.clone())
                }
                _ => file.source.clone(),
            };
            let file = File {
                original: source.clone(),
                source,
                revision: None,
                undo: Vec::new(),
                redo: Vec::new(),
                // Only for finding files that are still to be read.
                attributes: HashMap::new(),
            };
            (path.clone(), file)
        });
        let files: HashMap<_, _> = files.collect();
        let root_source = texts.get(&self.root).unwrap_or(&state.root_source);
        // The name of such an include doesn't tell what the attribute was, so
        // the page can keep a file that an earlier pass found for it.
        let is_unsure = files.values().any(|file| hides_attribute(&file.source));
        let paths = if is_unsure || hides_attribute(root_source) {
            HashMap::new()
        } else {
            state.paths.clone()
        };
        let copy = State {
            is_copy: true,
            paths,
            files,
            root_source: root_source.clone(),
            ..State::default()
        };
        Self {
            root: self.root.clone(),
            state: Arc::new(Mutex::new(copy)),
        }
    }

    /// A nested topic can redefine a path used later in the publication.
    /// Only newly queued reads can change this pass. A missing file that
    /// has already been attempted must not keep the canvas waiting forever.
    pub(crate) fn has_queued_includes(&self) -> bool {
        !self
            .state
            .lock()
            .expect("included file cache")
            .requests
            .is_empty()
    }

    pub(crate) fn load(
        &self,
        resources: crate::project::Resources,
        verifier: Option<legacy_title::CheckTopic>,
        current: impl Fn() -> bool + 'static,
        notify: impl Fn() + 'static,
        certified: impl Fn() + 'static,
    ) {
        let (pending, generation, mut checks) = {
            let mut state = self.state.lock().expect("included file cache");
            let generation = state.generation;
            (
                std::mem::take(&mut state.requests),
                generation,
                if verifier.is_some() {
                    state.request_heading_proofs(generation)
                } else {
                    Vec::new()
                },
            )
        };
        if pending.is_empty() && checks.is_empty() {
            return;
        }
        let project = self.clone();
        spawn_local(async move {
            let refresh = !pending.is_empty();
            if !project
                .fetch_includes(&resources, pending, generation, 1, &current)
                .await
            {
                return;
            }
            if verifier.is_some() {
                checks.extend(
                    project
                        .state
                        .lock()
                        .expect("included file cache")
                        .request_heading_proofs(generation),
                );
            }
            if refresh {
                notify();
            }
            let Some(verify) = verifier else { return };
            for (owner, source) in checks {
                if !current() {
                    return;
                }
                let Ok((check, destinations)) = verify(&source, &owner).await else {
                    continue;
                };
                if !current() {
                    return;
                }
                let projected = match check {
                    legacy_title::Check::Ready(proof)
                        if proof.project_sections(&source).is_some() =>
                    {
                        Some(proof)
                    }
                    _ => None,
                };
                if projected.is_none() && destinations.is_empty() {
                    continue;
                }
                {
                    let mut state = project.state.lock().expect("included file cache");
                    if generation != state.generation
                        || state
                            .files
                            .get(&owner)
                            .is_none_or(|file| file.source != source)
                    {
                        continue;
                    }
                    let headings = state.heading_proofs.entry(owner).or_default();
                    if let Some(proof) = projected
                        && !headings
                            .certified
                            .iter()
                            .any(|(original, _)| original == &source)
                    {
                        headings.certified.push((source.clone(), proof));
                    }
                    if !destinations.is_empty()
                        && !headings
                            .destinations
                            .iter()
                            .any(|(original, _)| original == &source)
                    {
                        headings.destinations.push((source, destinations));
                    }
                }
                certified();
            }
        });
    }

    pub(crate) fn projections(&self, document: &Document<'_>) -> Vec<OwnedLine> {
        let mut state = self.state.lock().expect("included file cache");
        let root = document.span();
        let lines: Vec<_> = root.data().lines().collect();
        let mut projections = Vec::new();
        let mut callout_pairs = HashMap::new();
        listing_callout_pairs(root, document.child_blocks(), &mut callout_pairs);
        let mut heading_occurrences = HashMap::<(String, usize), usize>::new();
        let mut unverified_modern = HashSet::new();
        let mut automatic = HashSet::new();
        let mut verified = HashSet::new();
        let project_line = |content: Span<'_>, offset: usize, rendered: usize, target| {
            if !is_root_span(root, content) {
                return None;
            }
            let parsed = content.line() + offset;
            let raw = lines.get(parsed - 1)?;
            let text = content.data().lines().nth(offset)?;
            let (column, _) = raw.char_indices().nth(content.col() - 1)?;
            if target == Target::Heading {
                let mut location = state.locate(document, parsed, rendered, raw, column, target)?;
                let authored = state
                    .files
                    .get(&location.owner)?
                    .source
                    .lines()
                    .nth(location.line - 1)?;
                location.suffix = authored
                    .strip_prefix(&location.prefix)?
                    .strip_prefix(text.trim_end())?
                    .to_owned();
                return Some(location);
            }
            if raw[column..].trim_end() != text.trim_end() {
                return None;
            }
            state.locate(document, parsed, rendered, raw, column, target)
        };
        for block in document.descendant_blocks() {
            let rendered = block.span().line();
            match block {
                Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph => {
                    let content = paragraph.content().original();
                    if content.col() != 1 {
                        continue;
                    }
                    let mut visible = content
                        .data()
                        .lines()
                        .enumerate()
                        .filter(|(_, line)| !line.starts_with("//") || line.starts_with("///"));
                    if let Some((offset, _)) = visible.next() {
                        if visible.next().is_none() {
                            projections.extend(project_line(
                                content,
                                offset,
                                rendered,
                                Target::Paragraph,
                            ));
                        } else {
                            projections.extend(state.wrapped_text(
                                document,
                                &lines,
                                content,
                                rendered,
                                Target::Paragraph,
                                None,
                            ));
                        }
                    }
                }
                Block::Section(section) => {
                    let title = section.section_title_source();
                    if title.data().lines().count() != 1 {
                        continue;
                    }
                    if let Some((location, generated)) =
                        state.locate_legacy_heading(document, &lines, section, rendered)
                    {
                        *heading_occurrences
                            .entry((location.owner.clone(), location.line))
                            .or_default() += 1;
                        if generated {
                            automatic.insert(rendered);
                            // The verified underline pair establishes the source
                            // even when a repeated title has a numbered ID.
                            verified.insert((location.owner.clone(), location.line));
                        }
                        projections.push(location);
                        continue;
                    }
                    let anchored = section.attrlist().and_then(Attrlist::id).is_some()
                        || section.anchor().is_some();
                    if let Some(mut location) = project_line(title, 0, rendered, Target::Heading) {
                        *heading_occurrences
                            .entry((location.owner.clone(), location.line))
                            .or_default() += 1;
                        let anchored = anchored
                            || section
                                .id()
                                .is_some_and(|id| embedded_heading_id(&location.suffix, id));
                        if let Some(id) = section.id()
                            && !anchored
                        {
                            if !can_embed_heading_id(id) {
                                continue;
                            }
                            automatic.insert(rendered);
                            let key = (location.owner.clone(), location.line);
                            if state.confirms_modern_id(&location, id) {
                                verified.insert(key);
                                location.implicit_heading_id = Some(id.to_owned());
                            } else {
                                unverified_modern.insert(key);
                            }
                        }
                        if anchored || automatic.contains(&rendered) {
                            location.heading_caption = section.caption().map(str::to_owned);
                        }
                        if anchored {
                            location.section = state.owned_section(document, section, &location);
                        }
                        projections.push(location);
                    }
                }
                Block::List(list)
                    if matches!(list.type_(), ListType::Unordered | ListType::Ordered) =>
                {
                    let items = list.child_blocks().filter_map(|child| match child {
                        Block::ListItem(item) => Some(item),
                        _ => None,
                    });
                    for (index, item) in items.enumerate() {
                        let Some(content) = list_projection::principal_span(item, false) else {
                            continue;
                        };
                        let task = item.checkbox();
                        if content.data().lines().count() == 1 {
                            if let Some(mut location) =
                                project_line(content, 0, rendered, Target::ListItem(index + 1))
                            {
                                location.task = task;
                                projections.push(location);
                            }
                        } else {
                            projections.extend(state.wrapped_text(
                                document,
                                &lines,
                                content,
                                rendered,
                                Target::ListItem(index + 1),
                                task,
                            ));
                        }
                    }
                }
                Block::Table(table) if table.data_format() == DataFormat::Psv => {
                    projections.extend(state.table_projections(document, table));
                }
                Block::RawDelimited(_) => {
                    projections.extend(state.owned_verbatim(
                        document,
                        block,
                        callout_pairs.get(&rendered).copied(),
                    ));
                }
                _ => {}
            }
        }
        let mut potential = HashMap::<String, Vec<usize>>::new();
        // Duplicating one explicit anchor would break the second and later
        // occurrences. In an unreferenced assembly leave the IDs automatic
        // and let the publisher regenerate the TOC and distinct suffixes.
        // Check inactive source as well as what was actually expanded.
        let unlinked = |s: &str| !s.contains("<<") && !s.contains("xref:") && !s.contains('#');
        let allow_repeated = heading_occurrences.values().any(|count| *count > 1)
            && unlinked(root.data())
            && unlinked(&state.root_source)
            && state.files.values().all(|file| unlinked(&file.source));
        projections.retain_mut(|location| {
            // The same composition may contain both writable and locked owners.
            let Some(file) = state
                .files
                .get(&location.owner)
                .filter(|file| file.revision.is_some())
            else {
                return false;
            };
            if matches!(location.target, Target::Heading | Target::LegacyHeading) {
                if automatic.contains(&location.rendered) {
                    let key = (location.owner.clone(), location.line);
                    if heading_occurrences.get(&key) == Some(&1) {
                        return location.implicit_heading_id.is_some();
                    }
                    if !allow_repeated || !verified.contains(&key) {
                        return false;
                    }
                    location.implicit_heading_id = None;
                }
                return true;
            }
            !potential
                .entry(location.owner.clone())
                .or_insert_with(|| legacy_title::possible_sections(&file.source).collect())
                .iter()
                .any(|line| {
                    location.line <= line + 1 && *line < location.line + location.line_count
                })
        });
        state.pending_modern_headings = unverified_modern
            .into_iter()
            .filter(|heading| allow_repeated || heading_occurrences.get(heading) == Some(&1))
            .map(|(owner, _)| owner)
            .collect();
        projections
    }

    pub(crate) fn replace(&self, location: &OwnedLine, text: &str) -> Option<()> {
        if location.target == Target::LegacyHeading {
            return self.replace_legacy_heading(location, text);
        }
        if let Some(id) = &location.implicit_heading_id {
            return self.replace_implicit_heading(location, text, id);
        }
        let verbatim = location.target == Target::Verbatim;
        if text.contains('\r') || (!verbatim && !location.wrapped_text() && text.contains('\n')) {
            return None;
        }
        let mut state = self.state.lock().expect("included file cache");
        let source = &state.files.get(&location.owner)?.source;
        let candidate = if let Target::TableCell { row, cell, .. } = location.target {
            crate::table_structure::replace_cell_text(source, location.line, row, cell, text)
                .ok()?
        } else {
            if location.target != Target::Paragraph && !verbatim && text.trim().is_empty() {
                return None;
            }
            let range = location.text_range(source)?;
            let written = retain_line_endings(&source[range.clone()], text)?;
            let mut candidate = source.clone();
            candidate.replace_range(range, &written);
            if verbatim && !matches_verbatim(&candidate, location, text) {
                return None;
            }
            if (location.wrapped_text() || location.is_list_item())
                && !matches_wrapped_text(
                    &candidate,
                    location.target,
                    &location.text_projection(text.to_owned()),
                )
            {
                return None;
            }
            candidate
        };
        if *source != candidate {
            state.record_text(location, candidate)?;
        }
        Some(())
    }

    fn replace_legacy_heading(&self, location: &OwnedLine, text: &str) -> Option<()> {
        let mut state = self.state.lock().expect("included file cache");
        let file = state.files.get(&location.owner)?;
        let proof = state.legacy_proof(&location.owner, &file.source)?;
        let anchor = location.implicit_heading_id.as_ref().map_or_else(
            || location.suffix.trim_end().to_owned(),
            |id| format!(" [[{id}]]"),
        );
        let (updated, proof) = proof.rename_section(&file.source, location.line, text, &anchor)?;
        if updated == file.source {
            return Some(());
        }
        let (previous, intermediate) = state.record_text(location, updated.clone())?;
        let legacy = state.heading_proofs.get_mut(&location.owner)?;
        if intermediate {
            legacy.certified.retain(|(source, _)| source != &previous);
        }
        if !legacy
            .certified
            .iter()
            .any(|(source, _)| source == &updated)
        {
            legacy.certified.push((updated, proof));
        }
        Some(())
    }

    fn replace_implicit_heading(&self, location: &OwnedLine, text: &str, id: &str) -> Option<()> {
        let text = text.trim_end_matches([' ', '\t', '\u{a0}']);
        if text.is_empty()
            || text
                .chars()
                .any(|character| character.is_control() && character != '\t')
        {
            return None;
        }
        let mut state = self.state.lock().expect("included file cache");
        let file = state.files.get(&location.owner)?;
        let range = location.text_range(&file.source)?;
        let written = &file.source[range.clone()];
        let anchor = format!(" [[{id}]]");
        let title = match written.strip_suffix(&anchor) {
            Some(title) => title,
            None if state.confirms_modern_id(location, id) => written,
            None => return None,
        };
        if title == text {
            return Some(());
        }
        let mut updated = file.source.clone();
        updated.replace_range(range, &format!("{text}{anchor}"));
        state.record_text(location, updated)?;
        Some(())
    }

    fn finish_inline_typing(&self) {
        self.state
            .lock()
            .expect("included file cache")
            .inline_typing = None;
    }

    fn set_task(&self, location: &OwnedLine, done: bool) -> Option<()> {
        if location.task? == done {
            return None;
        }
        let character = location.task_character()?;
        let replacement = if done { "x" } else { " " };
        self.change_structure(location, location.line, |source| {
            let first = super::physical_line(source, location.line)?;
            let range = location.text_range(source)?;
            let mut prefix = location.prefix.clone();
            prefix.replace_range(character..character + 1, replacement);
            let mut candidate = source.to_owned();
            let marker = first.start + character;
            candidate.replace_range(marker..marker + 1, replacement);
            let plan = list_projection::Text {
                range: LineRange {
                    start: location.line,
                    end: location.line + location.line_count - 1,
                },
                expected: source[range].replace("\r\n", "\n"),
                prefix,
                suffix: location.suffix.clone(),
                task: Some(done),
            };
            list_projection::matches_principal_item(&candidate, &plan).then_some(candidate)
        })
    }

    fn split(
        &self,
        location: &OwnedLine,
        left: &str,
        right: &str,
        caret: InlineCaret,
    ) -> Option<()> {
        let left = left.trim_end();
        let right = right.trim_start();
        if left.is_empty() || right.is_empty() {
            return None;
        }
        let left_count = left.split('\n').count();
        let right_count = right.split('\n').count();
        if left_count + right_count != location.line_count + 1 {
            return None;
        }
        let first = OwnedLine {
            line_count: left_count,
            suffix: String::new(),
            ..location.clone()
        };
        let second = OwnedLine {
            line: location.line + left_count + 1,
            line_count: right_count,
            prefix: String::new(),
            ..location.clone()
        };
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: Some(EditCaret::Inline(caret)),
        };
        let after = EditFocus {
            location: second.clone(),
            checkbox: false,
            caret: None,
        };
        self.store_structure(before, after, |source| {
            let range = location.text_range(source)?;
            let original = &source[range.clone()];
            let boundary = original
                .match_indices('\n')
                .nth(left_count - 1)
                .map_or(original.len(), |(index, _)| {
                    index - usize::from(original[..index].ends_with('\r'))
                });
            let following = if boundary < original.len() {
                &original[boundary..]
            } else {
                &source[range.end + location.suffix.len()..]
            };
            let newline = if following.starts_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            let written_left = retain_line_endings(&original[..boundary], left)?;
            let written_right = retain_line_endings(&original[boundary..], right)?;
            let mut candidate = source.to_owned();
            candidate.replace_range(
                range,
                &format!("{written_left}{newline}{newline}{written_right}"),
            );
            (matches_wrapped_text(
                &candidate,
                Target::Paragraph,
                &first.text_projection(left.to_owned()),
            ) && matches_wrapped_text(
                &candidate,
                Target::Paragraph,
                &second.text_projection(right.to_owned()),
            ))
            .then_some(candidate)
        })
    }

    fn join(
        &self,
        location: &OwnedLine,
        prior: &OwnedLine,
        caret: Option<InlineCaret>,
    ) -> Option<()> {
        let combined = OwnedLine {
            line_count: prior.line_count + location.line_count - 1,
            suffix: location.suffix.clone(),
            ..prior.clone()
        };
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: None,
        };
        let after = EditFocus {
            location: combined.clone(),
            checkbox: false,
            caret: caret.map(EditCaret::Inline),
        };
        self.store_structure(before, after, |source| {
            let previous = super::physical_line(source, location.line.checked_sub(2)?)?;
            let separator = super::physical_line(source, location.line - 1)?;
            let current = super::physical_line(source, location.line)?;
            if !source[separator].trim().is_empty() {
                return None;
            }
            let mut candidate = source.to_owned();
            let joined = format!(
                "{} {}",
                source[previous.clone()].trim_end(),
                source[current.clone()].trim_start()
            );
            candidate.replace_range(previous.start..current.end, &joined);
            let span = combined.text_range(&candidate)?;
            let plan = combined.text_projection(candidate[span].replace("\r\n", "\n"));
            matches_wrapped_text(&candidate, Target::Paragraph, &plan).then_some(candidate)
        })
    }

    fn insert_item(
        &self,
        location: &OwnedLine,
        left: &str,
        right: &str,
        caret: InlineCaret,
    ) -> Option<()> {
        use crate::list_edit::{self, ListAction};

        let original = self
            .state
            .lock()
            .expect("included file cache")
            .files
            .get(&location.owner)?
            .source
            .clone();
        let selection = list_edit::selection_at_principal_line(&original, location.line)?;
        let (edit, line_count, focus) = if left.trim().is_empty() || right.trim().is_empty() {
            let action = if left.trim().is_empty() {
                ListAction::InsertBefore
            } else {
                ListAction::InsertAfter
            };
            (
                list_edit::edit_item(&original, &selection, action).ok()?,
                1,
                Some(EditCaret::SelectText),
            )
        } else {
            (
                list_edit::split_item(&original, &selection, location.line, left, right).ok()?,
                right.trim().lines().count(),
                None,
            )
        };
        let line = list_edit::selected_item_line(&edit.source, edit.selection.as_ref()?)?;
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: Some(EditCaret::Inline(caret)),
        };
        let after = EditFocus {
            location: OwnedLine {
                line,
                line_count,
                ..location.clone()
            },
            checkbox: false,
            caret: focus,
        };
        self.store_structure(before, after, |source| {
            (source == original).then_some(edit.source)
        })
    }

    pub(crate) fn edit_list_structure(
        &self,
        location: &OwnedLine,
        action: crate::list_edit::ListAction,
    ) -> Result<(), String> {
        use crate::list_edit::{self, ListAction};

        const UNMAPPED: &str = "This item could not be located in its owning document.";
        let original = self
            .state
            .lock()
            .expect("included file cache")
            .files
            .get(&location.owner)
            .map(|file| file.source.clone())
            .ok_or(UNMAPPED)?;
        let selection =
            list_edit::selection_at_principal_line(&original, location.line).ok_or(UNMAPPED)?;
        let edit = list_edit::edit_item(&original, &selection, action)?;
        if matches!(action, ListAction::Delete) {
            let options = crate::render::preview_options();
            let html = |text| {
                asciidoc_html5::convert_document_with(
                    &asciidoc_html5::load_with(text, &options),
                    &options,
                )
            };
            let previous_html = html(&original);
            let edited_html = html(&edit.source);
            let surviving: HashSet<_> = crate::section_edit::rendered_ids(&edited_html).collect();
            if let Some(id) =
                crate::section_edit::rendered_ids(&previous_html).find(|id| !surviving.contains(id))
            {
                return Err(format!("This item contains the link target “{id}”."));
            }
        }
        let next = if let Some(selection) = edit.selection.as_ref() {
            let (line, line_count) =
                list_edit::selected_item_text(&edit.source, selection).ok_or(UNMAPPED)?;
            OwnedLine {
                line,
                line_count,
                ..location.clone()
            }
        } else {
            OwnedLine {
                line: edit.focus_line.unwrap_or(location.line),
                line_count: 1,
                target: Target::Paragraph,
                ..location.clone()
            }
        };
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: None,
        };
        let after = EditFocus {
            location: next,
            checkbox: false,
            caret: matches!(action, ListAction::InsertBefore | ListAction::InsertAfter)
                .then_some(EditCaret::SelectText),
        };
        self.store_structure(before, after, |source| {
            (source == original).then_some(edit.source)
        })
        .ok_or_else(|| UNMAPPED.into())
    }

    pub(crate) fn focused_paragraph_owner(
        &self,
        targets: &[OwnedLine],
        active: &Element,
    ) -> Option<(OwnedLine, String)> {
        let content = active.owner_document()?.get_element_by_id("content")?;
        let owner = active.get_attribute("data-included-text")?;
        let location = targets.iter().find(|location| {
            location.target == Target::Paragraph
                && location.owner == owner
                && location.element(&content).as_ref() == Some(active)
        })?;
        let state = self.state.lock().expect("included file cache");
        let file = state.files.get(&owner)?;
        file.revision.as_ref()?;
        location.text_range(&file.source)?;
        Some((location.clone(), file.source.clone()))
    }

    pub(crate) fn focused_body_paragraph(
        &self,
        targets: &[OwnedLine],
        active: &Element,
    ) -> Result<(OwnedLine, String), String> {
        const POSITION: &str = "Choose an editable body paragraph in the included file.";
        let (location, source) = self
            .focused_paragraph_owner(targets, active)
            .ok_or(POSITION)?;
        let content = active
            .owner_document()
            .and_then(|document| document.get_element_by_id("content"))
            .ok_or(POSITION)?;
        if targets
            .iter()
            .filter(|target| target.same_source(&location))
            .any(|target| {
                target
                    .element(&content)
                    .is_none_or(|paragraph| !direct_body_paragraph(&paragraph))
            })
        {
            return Err("This paragraph is used inside a list, table, or container. Choose a body paragraph outside it.".into());
        }
        Ok((location, source))
    }

    pub(crate) fn delete_body_paragraph(
        &self,
        targets: &[OwnedLine],
        element: &Element,
    ) -> Result<(), String> {
        let (location, original) = self.focused_body_paragraph(targets, element)?;
        if let Some(id) = incoming_to_paragraph(element) {
            return Err(format!(
                "Deleting this paragraph would break a link to “{id}”. Update the link first."
            ));
        }
        let range = LineRange {
            start: location.line,
            end: location.line + location.line_count - 1,
        };
        let edit = crate::block_edit::delete_included_paragraph(&original, range)?;
        if self.alters_excerpt(&location.owner, &original, &edit.source) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        let index = targets
            .iter()
            .position(|target| {
                target.same_source(&location) && target.rendered == location.rendered
            })
            .ok_or("The selected paragraph changed. Choose it again.")?;
        let content = element
            .owner_document()
            .and_then(|document| document.get_element_by_id("content"))
            .ok_or("The selected paragraph changed. Choose it again.")?;
        let eligible = |target: &&OwnedLine| {
            target.target == Target::Paragraph
                && target
                    .element(&content)
                    .is_some_and(|paragraph| paragraph.has_attribute(INCLUDED_PARAGRAPH))
        };
        let next = targets[index + 1..]
            .iter()
            .take_while(|target| target.owner == location.owner && target.line >= edit.removed.end)
            .find(eligible)
            .or_else(|| {
                targets[..index]
                    .iter()
                    .rev()
                    .take_while(|target| {
                        target.owner == location.owner && target.line < edit.removed.start
                    })
                    .find(eligible)
            });
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: Some(EditCaret::OwnedOccurrence(owned_occurrence(
                targets, &location,
            ))),
        };
        let after = next.map_or_else(
            || EditFocus {
                location,
                checkbox: false,
                caret: Some(EditCaret::OwnerHistory),
            },
            |next| {
                let mut adjusted = next.clone();
                if adjusted.line >= edit.removed.end {
                    adjusted.line -= edit.removed.len();
                }
                EditFocus {
                    location: adjusted,
                    checkbox: false,
                    caret: Some(EditCaret::OwnedOccurrence(owned_occurrence(targets, next))),
                }
            },
        );
        self.store_structure(before, after, |source| {
            (source == original).then_some(edit.source)
        })
        .ok_or_else(|| "The included file changed. Choose the paragraph again.".into())
    }

    pub(crate) fn move_body_paragraph(
        &self,
        targets: &[OwnedLine],
        element: &Element,
        direction: crate::block_edit::BlockDirection,
    ) -> Result<bool, String> {
        const ADJACENT: &str = "There is no adjacent paragraph in the same included file.";
        let (location, original) = self.focused_body_paragraph(targets, element)?;
        let content = element
            .owner_document()
            .and_then(|document| document.get_element_by_id("content"))
            .ok_or(ADJACENT)?;
        let neighbor = paragraph_sibling(element, direction).ok_or(ADJACENT)?;
        let neighbor = targets
            .iter()
            .find(|target| {
                target.target == Target::Paragraph
                    && target.owner == location.owner
                    && target.element(&content).as_ref() == Some(&neighbor)
            })
            .ok_or(ADJACENT)?;

        if !matching_sibling_occurrences(targets, &location, neighbor, &content, |paragraph| {
            paragraph_sibling(paragraph, direction)
        }) {
            return Err(
                "Choose a paragraph that shares an adjacent paragraph in every occurrence.".into(),
            );
        }
        let range = |location: &OwnedLine| LineRange {
            start: location.line,
            end: location.line + location.line_count - 1,
        };
        let edit = crate::block_edit::move_included_paragraph(
            &original,
            range(&location),
            range(neighbor),
            direction,
        )?;
        if self.alters_excerpt(&location.owner, &original, &edit.source) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        if edit.source == original {
            return Ok(false);
        }
        let caret = Some(EditCaret::OwnedOccurrence(owned_occurrence(
            targets, &location,
        )));
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret,
        };
        let after = EditFocus {
            location: OwnedLine {
                line: edit.focus_line.ok_or(ADJACENT)?,
                ..location
            },
            checkbox: false,
            caret,
        };
        self.store_structure(before, after, |source| {
            (source == original).then_some(edit.source)
        })
        .ok_or("The included file changed. Choose the paragraph again.")?;
        Ok(true)
    }

    pub(crate) fn move_owned_section(
        &self,
        targets: &[OwnedLine],
        element: &Element,
        direction: crate::section_edit::SectionDirection,
    ) -> Result<(), String> {
        use crate::section_edit::SectionDirection;

        const POSITION: &str = "Choose an explicitly anchored included section.";
        const ADJACENT: &str = "There is no adjacent anchored section in the same included file.";
        const OWNERSHIP: &str =
            "This section crosses content owned by another file or an unresolved include.";
        let content = element
            .owner_document()
            .and_then(|document| document.get_element_by_id("content"))
            .ok_or(POSITION)?;
        let selected = targets
            .iter()
            .find(|target| {
                target.section.is_some() && target.element(&content).as_ref() == Some(element)
            })
            .ok_or(POSITION)?;
        let original = self.unfiltered_section_source(&selected.owner)?;
        let selected_section = selected.section.as_ref().ok_or(POSITION)?;
        let selected_range = selected_section.subtree.ok_or(OWNERSHIP)?;
        let adjacent = section_sibling(element, direction).ok_or(ADJACENT)?;
        let neighbor = targets
            .iter()
            .find(|target| {
                target.owner == selected.owner
                    && target.section.is_some()
                    && target.element(&content).as_ref() == Some(&adjacent)
            })
            .ok_or(ADJACENT)?;
        let neighbor_section = neighbor.section.as_ref().ok_or(ADJACENT)?;
        let neighbor_range = neighbor_section.subtree.ok_or(OWNERSHIP)?;
        if selected_section.has_generated_destinations
            || neighbor_section.has_generated_destinations
        {
            return Err("A heading inside these sections uses an automatically generated link target. Give it a bookmark before moving the section.".into());
        }
        if selected_section.id == neighbor_section.id
            || !matching_sibling_occurrences(targets, selected, neighbor, &content, |heading| {
                section_sibling(heading, direction)
            })
        {
            return Err("Choose sections that are adjacent in every occurrence and have distinct link targets.".into());
        }
        if !matching_sibling_occurrences(targets, selected, neighbor, &content, |heading| {
            section_sibling(heading, direction)
                .filter(|sibling| disjoint_section_destinations(heading, sibling) == Some(true))
        }) {
            return Err("The sections share a link target. Moving them could change where an existing link lands.".into());
        }
        let (left, right) = match direction {
            SectionDirection::Up => (neighbor_range, selected_range),
            SectionDirection::Down => (selected_range, neighbor_range),
        };
        let expected = exact_section_swap(&original, left, right)
            .ok_or("The boundary includes a tag, another include, or source that cannot be moved with these sections.")?;
        let edit = crate::section_edit::move_section(&original, selected.line, direction)?;
        if edit.source != expected {
            return Err(
                "The sections do not occupy the same complete ranges in their owning file.".into(),
            );
        }
        if self.alters_excerpt(&selected.owner, &original, &edit.source) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        let caret = Some(EditCaret::OwnedOccurrence(owned_occurrence(
            targets, selected,
        )));
        let before = EditFocus {
            location: selected.clone(),
            checkbox: false,
            caret,
        };
        let after = EditFocus {
            location: OwnedLine {
                line: edit.focus_line.ok_or(POSITION)?,
                ..selected.clone()
            },
            checkbox: false,
            caret,
        };
        self.store_structure(before, after, |source| {
            (source == original).then_some(edit.source)
        })
        .ok_or_else(|| "The included file changed. Choose the section again.".into())
    }

    fn unfiltered_section_source(&self, owner: &str) -> Result<String, String> {
        const MISSING: &str = "This included file could not be found in the project.";
        let state = self.state.lock().expect("included file cache");
        if state
            .filtered
            .iter()
            .any(|from| state.paths.get(from).is_none_or(|path| path == owner))
        {
            return Err("This file is included as an excerpt. Whole sections can only be changed when the entire file is included.".into());
        }
        let file = state.files.get(owner).ok_or(MISSING)?;
        file.revision.as_ref().ok_or(MISSING)?;
        Ok(file.source.clone())
    }

    pub(crate) fn preview_delete_owned_section(
        &self,
        targets: &[OwnedLine],
        element: &Element,
    ) -> Result<IncludedSectionDeletion, String> {
        use crate::section_edit::SectionDirection;

        const POSITION: &str = "Choose an explicitly anchored included section.";
        const OWNERSHIP: &str =
            "This section crosses content owned by another file or an unresolved include.";
        let document = element.owner_document().ok_or(POSITION)?;
        let content = document.get_element_by_id("content").ok_or(POSITION)?;
        let selected = targets
            .iter()
            .find(|target| {
                target.section.is_some() && target.element(&content).as_ref() == Some(element)
            })
            .ok_or(POSITION)?;
        let original = self.unfiltered_section_source(&selected.owner)?;
        let section = selected.section.as_ref().ok_or(POSITION)?;
        let range = section.subtree.ok_or(OWNERSHIP)?;
        if content.has_attribute(INCOMPLETE_COMPOSITION)
            || self
                .state
                .lock()
                .expect("included file cache")
                .unresolved_include
        {
            return Err("The links in this document cannot be checked until all included files are available.".into());
        }
        if section.has_generated_destinations {
            return Err("The section contains an automatically generated link target whose stability cannot be verified.".into());
        }
        if section.has_document_attributes {
            return Err(
                "The section sets document attributes that may affect the rest of the document."
                    .into(),
            );
        }
        let occurrences: Vec<_> = targets
            .iter()
            .filter(|target| target.target == Target::Heading && target.same_source(selected))
            .map(|target| {
                let occurrence = target.section.as_ref()?;
                if occurrence.id != section.id || occurrence.subtree != Some(range) {
                    return None;
                }
                let heading = target.element(&content)?;
                heading
                    .has_attribute(INCLUDED_SECTION)
                    .then(|| heading.parent_element())
                    .flatten()
            })
            .collect::<Option<_>>()
            .ok_or(OWNERSHIP)?;
        verify_section_destinations(&document, &occurrences, &self.root, &selected.owner)?;
        let (expected, removed_lines) = exact_section_removal(&original, range)
            .ok_or("This section includes a tag, another include, or source that cannot be removed independently.")?;
        let edit = crate::section_edit::delete_section(&original, selected.line)?;
        if edit.source != expected {
            return Err("The complete section could not be identified in its owning file.".into());
        }
        let before = EditFocus {
            location: selected.clone(),
            checkbox: false,
            caret: Some(EditCaret::OwnedOccurrence(owned_occurrence(
                targets, selected,
            ))),
        };
        let next = [SectionDirection::Down, SectionDirection::Up]
            .into_iter()
            .find_map(|direction| {
                let sibling = section_sibling(element, direction)?;
                let neighbor = targets.iter().find(|target| {
                    target.owner == selected.owner
                        && target.section.is_some()
                        && target.element(&content).as_ref() == Some(&sibling)
                })?;
                matching_sibling_occurrences(targets, selected, neighbor, &content, |heading| {
                    section_sibling(heading, direction)
                })
                .then_some(neighbor)
            });
        let after = next.map_or_else(
            || EditFocus {
                location: selected.clone(),
                checkbox: false,
                caret: Some(EditCaret::OwnerHistory),
            },
            |neighbor| {
                let mut location = neighbor.clone();
                if location.line > range.end {
                    location.line -= removed_lines;
                }
                EditFocus {
                    location,
                    checkbox: false,
                    caret: Some(EditCaret::OwnedOccurrence(owned_occurrence(
                        targets, neighbor,
                    ))),
                }
            },
        );
        Ok(IncludedSectionDeletion {
            title: edit.title,
            original,
            next: edit.source,
            before,
            after,
        })
    }

    pub(crate) fn delete_owned_section(&self, edit: IncludedSectionDeletion) -> Result<(), String> {
        self.store_structure(edit.before, edit.after, |source| {
            (source == edit.original).then_some(edit.next)
        })
        .ok_or_else(|| "The included file changed. Choose the section again.".into())
    }

    pub(crate) fn insert_after_paragraph(
        &self,
        location: &OwnedLine,
        original: &str,
        text: &str,
    ) -> Result<(), String> {
        let range = LineRange {
            start: location.line,
            end: location.line + location.line_count - 1,
        };
        let updated = crate::block_edit::insert_after_included_paragraph(original, range, text)?;
        if self.alters_excerpt(&location.owner, original, &updated) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        self.change_structure(location, location.line, |source| {
            (source == original).then_some(updated)
        })
        .ok_or_else(|| "The included file changed. Reopen Insert block.".into())
    }

    pub(crate) fn duplicate_body_paragraph(
        &self,
        targets: &[OwnedLine],
        element: &Element,
    ) -> Result<(), String> {
        let (location, original) = self.focused_body_paragraph(targets, element)?;
        {
            let state = self.state.lock().expect("included file cache");
            if state.filtered.iter().any(|from| {
                state
                    .paths
                    .get(from)
                    .is_none_or(|owner| owner == &location.owner)
            }) {
                return Err("This file is included as an excerpt. Its duplicate paragraphs could not be edited independently.".into());
            }
        }
        let range = LineRange {
            start: location.line,
            end: location.line + location.line_count - 1,
        };
        let edit = crate::block_edit::duplicate_included_paragraph(&original, range)?;
        if self.alters_excerpt(&location.owner, &original, &edit.source) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        let caret = Some(EditCaret::OwnedOccurrence(owned_occurrence(
            targets, &location,
        )));
        let before = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret,
        };
        let after = EditFocus {
            location: OwnedLine {
                line: edit
                    .focus_line
                    .ok_or("This paragraph could not be duplicated.")?,
                ..location
            },
            checkbox: false,
            caret,
        };
        self.store_structure(before, after, |source| {
            (source == original).then_some(edit.source)
        })
        .ok_or_else(|| "The included file changed. Choose the paragraph again.".into())
    }

    pub(crate) fn edit_review_comments(
        &self,
        location: &OwnedLine,
        original: &str,
        updated: String,
    ) -> Result<(), String> {
        if original == updated {
            return Ok(());
        }
        if self.alters_excerpt(&location.owner, original, &updated) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        let line = crate::comment_edit::retained_focus(original, &updated, location.line)
            .ok_or("The selected paragraph changed. Reopen Review comments.")?;
        self.change_structure(location, line, |source| {
            (source == original).then_some(updated)
        })
        .ok_or_else(|| "The included file changed. Reopen Review comments.".into())
    }

    pub(crate) fn focused_callout_owner(
        &self,
        targets: &[OwnedLine],
        active: &Element,
    ) -> Result<IncludedCallout, String> {
        const UNMAPPED: &str =
            "This listing or its explanations do not map to the same editable included file.";
        let content = active
            .owner_document()
            .and_then(|document| document.get_element_by_id("content"))
            .ok_or(UNMAPPED)?;
        let location = targets
            .iter()
            .find(|location| {
                location.target == Target::Verbatim
                    && location.element(&content).as_ref() == Some(active)
            })
            .ok_or(UNMAPPED)?;
        let binding = location.callouts.ok_or(UNMAPPED)?;
        let offset = crate::verbatim_edit::code_line_offset(active).unwrap_or(0);
        if offset >= location.line_count {
            return Err("Place the caret on a code line first.".into());
        }
        let target = CodeLine {
            block: LineRange {
                start: location.line,
                end: location.line + location.line_count - 1,
            },
            line: location.line + offset,
        };
        let source = {
            let state = self.state.lock().expect("included file cache");
            let file = state.files.get(&location.owner).ok_or(UNMAPPED)?;
            file.revision.as_ref().ok_or(UNMAPPED)?;
            file.source.clone()
        };
        let items = callout_edit::read_included(&source, target, binding.explanations)?;
        Ok(IncludedCallout {
            location: location.clone(),
            source,
            target,
            items,
        })
    }

    pub(crate) fn edit_callouts(
        &self,
        location: &OwnedLine,
        original: &str,
        updated: String,
    ) -> Result<(), String> {
        if original == updated {
            return Ok(());
        }
        if self.alters_excerpt(&location.owner, original, &updated) {
            return Err("This change would alter part of the file that the project includes by line numbers. Leave the selected lines in place.".into());
        }
        self.change_structure(location, location.line, |source| {
            (source == original).then_some(updated)
        })
        .ok_or_else(|| "The included file changed. Reopen Code callouts.".into())
    }

    fn alters_excerpt(&self, owner: &str, original: &str, updated: &str) -> bool {
        let state = self.state.lock().expect("included file cache");
        state
            .numeric_excerpts
            .iter()
            .filter(|(from, _)| state.paths.get(*from).is_none_or(|path| path == owner))
            .flat_map(|(_, selections)| selections)
            .any(|selection| {
                let before = review_excerpt(original, selection);
                before.is_none() || before != review_excerpt(updated, selection)
            })
    }

    fn edit_verbatim_break(
        &self,
        location: &OwnedLine,
        left: &str,
        right: &str,
        action: LineEdit,
    ) -> Option<()> {
        let authored = format!("{left}{right}");
        let (offset, line_count, change) = match action {
            LineEdit::Insert => (left.len(), location.line_count + 1, "\n"),
            LineEdit::JoinPrevious if left.ends_with('\n') => {
                (left.len() - 1, location.line_count.checked_sub(1)?, "")
            }
            LineEdit::JoinNext if right.starts_with('\n') => {
                (left.len(), location.line_count.checked_sub(1)?, "")
            }
            _ => return None,
        };
        let mut next_text = authored.clone();
        let removed = usize::from(change.is_empty());
        next_text.replace_range(offset..offset + removed, change);
        let after = OwnedLine {
            line_count,
            ..location.clone()
        };
        let before_focus = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: left
                .encode_utf16()
                .count()
                .try_into()
                .ok()
                .map(EditCaret::Verbatim),
        };
        let after_focus = EditFocus {
            location: after.clone(),
            checkbox: false,
            caret: next_text[..offset + change.len()]
                .encode_utf16()
                .count()
                .try_into()
                .ok()
                .map(EditCaret::Verbatim),
        };
        self.store_structure(before_focus, after_focus, |source| {
            let range = location.text_range(source)?;
            if source[range].replace("\r\n", "\n") != authored {
                return None;
            }
            let leading = &authored[..offset];
            let line = location.line + leading.bytes().filter(|&byte| byte == b'\n').count();
            let column = leading.rsplit('\n').next()?.len();
            let row = super::physical_line(source, line)?;
            let newline = if source[row.end..].starts_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            let start = row.start.checked_add(column)?;
            let (end, replacement) = if change.is_empty() {
                (row.end + newline.len(), "")
            } else {
                (start, newline)
            };
            let mut candidate = source.to_owned();
            source.get(start..end)?;
            candidate.replace_range(start..end, replacement);
            matches_verbatim(&candidate, &after, &next_text).then_some(candidate)
        })
    }

    fn edit_hard_break(
        &self,
        location: &OwnedLine,
        authored: &str,
        offset: usize,
        action: LineEdit,
        caret: InlineCaret,
    ) -> Option<()> {
        let text_caret = EditCaret::Inline(caret);
        let (start, end, lines, before_caret, after_caret) = match action {
            LineEdit::Insert if !authored.get(offset..)?.trim().is_empty() => (
                offset,
                offset,
                location.line_count + 1,
                text_caret,
                EditCaret::AfterHardBreak(caret.breaks),
            ),
            LineEdit::JoinPrevious => {
                let (start, end) = hard_break_range(authored, offset, action)?;
                let breaks = caret.breaks.checked_sub(1)?;
                (
                    start,
                    end,
                    location.line_count.checked_sub(1)?,
                    EditCaret::AfterHardBreak(breaks),
                    EditCaret::Inline(InlineCaret { breaks, ..caret }),
                )
            }
            LineEdit::JoinNext => {
                let (start, end) = hard_break_range(authored, offset, action)?;
                (
                    start,
                    end,
                    location.line_count.checked_sub(1)?,
                    text_caret,
                    text_caret,
                )
            }
            _ => return None,
        };
        let after = OwnedLine {
            line_count: lines,
            ..location.clone()
        };
        let before_focus = EditFocus {
            location: location.clone(),
            checkbox: false,
            caret: Some(before_caret),
        };
        let after_focus = EditFocus {
            location: after.clone(),
            checkbox: false,
            caret: Some(after_caret),
        };
        self.store_structure(before_focus, after_focus, |source| {
            let range = location.text_range(source)?;
            let raw = &source[range.clone()];
            if raw.replace("\r\n", "\n") != authored {
                return None;
            }
            let written_start = physical_offset(raw, start)?;
            let written_end = physical_offset(raw, end)?;
            let replacement = if matches!(action, LineEdit::Insert) {
                let following = source[range.start + written_start..]
                    .split_inclusive('\n')
                    .next()?;
                if following.ends_with("\r\n") {
                    " +\r\n"
                } else {
                    " +\n"
                }
            } else {
                ""
            };
            let mut candidate = source.to_owned();
            candidate.replace_range(
                range.start + written_start..range.start + written_end,
                replacement,
            );
            let updated = after.text_range(&candidate)?;
            let plan = after.text_projection(candidate[updated].replace("\r\n", "\n"));
            matches_wrapped_text(&candidate, location.target, &plan).then_some(candidate)
        })
    }

    fn change_structure(
        &self,
        before: &OwnedLine,
        line: usize,
        edit: impl FnOnce(&str) -> Option<String>,
    ) -> Option<()> {
        let checkbox = before.task.is_some();
        let after = EditFocus {
            location: OwnedLine {
                line,
                ..before.clone()
            },
            checkbox,
            caret: None,
        };
        let before = EditFocus {
            location: before.clone(),
            checkbox,
            caret: None,
        };
        self.store_structure(before, after, edit)
    }

    fn store_structure(
        &self,
        before: EditFocus,
        after: EditFocus,
        edit: impl FnOnce(&str) -> Option<String>,
    ) -> Option<()> {
        let mut state = self.state.lock().expect("included file cache");
        state.inline_typing = None;
        let file = state.files.get_mut(&before.location.owner)?;
        let next = edit(&file.source)?;
        let previous = std::mem::replace(&mut file.source, next.clone());
        file.undo.push(StructureChange {
            previous,
            next,
            before,
            after: after.clone(),
        });
        state.record_member(&after.location.owner);
        state.focus = Some(after);
        Some(())
    }

    pub(crate) fn set_history(&self, record: Callback<String>) {
        self.state.lock().expect("included file cache").history = Some(record);
    }

    pub(crate) fn root_edited(&self) {
        let mut state = self.state.lock().expect("included file cache");
        state.inline_typing = None;
        for file in state.files.values_mut() {
            file.redo.clear();
        }
    }

    fn travel_structure(&self, location: &OwnedLine, undo: bool) -> Option<()> {
        self.travel_owner(&location.owner, undo, Some(location))
    }

    pub(crate) fn travel_owner(
        &self,
        owner: &str,
        undo: bool,
        local: Option<&OwnedLine>,
    ) -> Option<()> {
        let mut state = self.state.lock().expect("included file cache");
        state.inline_typing = None;
        let file = state.files.get_mut(owner)?;
        if let Some(location) = local.filter(|location| location.target == Target::Heading) {
            let history = if undo { &file.undo } else { &file.redo };
            let step = history.last()?;
            let recorded = &step.before.location;
            let expected = if undo { &step.after.location } else { recorded };
            let implicit_rename =
                recorded.implicit_heading_id.is_some() && recorded.same_source(location);
            let section_structure =
                matches!(step.before.caret, Some(EditCaret::OwnedOccurrence(_)))
                    && expected.same_source(location)
                    && expected
                        .section
                        .as_ref()
                        .zip(location.section.as_ref())
                        .is_some_and(|(expected, actual)| expected.id == actual.id);
            if !implicit_rename && !section_structure {
                return None;
            }
        }
        let focus = if undo {
            let last = file.undo.last()?;
            if file.source != last.next {
                return None;
            }
            let change = file.undo.pop()?;
            file.source.clone_from(&change.previous);
            let focus = change.before.clone();
            file.redo.push(change);
            focus
        } else {
            let last = file.redo.last()?;
            if file.source != last.previous {
                return None;
            }
            let change = file.redo.pop()?;
            file.source.clone_from(&change.next);
            let focus = change.after.clone();
            file.undo.push(change);
            focus
        };
        state.focus = Some(focus);
        Some(())
    }

    pub(crate) fn pending_saves(&self) -> Vec<(String, String, String)> {
        self.state
            .lock()
            .expect("included file cache")
            .files
            .iter()
            .filter_map(|(path, file)| {
                let revision = file.revision.as_ref()?;
                (file.source != file.original)
                    .then(|| (path.clone(), revision.clone(), file.source.clone()))
            })
            .collect()
    }

    fn has_edits(&self) -> bool {
        self.state
            .lock()
            .expect("included file cache")
            .files
            .values()
            .any(|file| file.source != file.original)
    }

    /// Accept a sibling tab's successful save, or a restored text, only over the
    /// same clean revision.
    pub(crate) fn refresh_saved(&self, path: &str, previous: &str, revision: &str, text: &str) -> Refreshed {
        let mut state = self.state.lock().expect("included file cache");
        let Some(file) = state.files.get_mut(path) else { return Refreshed::NotLoaded };
        if file.revision.as_deref() == Some(revision) {
            return Refreshed::Same;
        }
        // A file that can't be edited has no revision, and never an edit.
        let other = file.revision.as_deref().is_some_and(|own| own != previous);
        if file.source != file.original || other {
            return Refreshed::Kept;
        }
        let attributes = include_header_attributes(text);
        let changed_paths = file.attributes != attributes;
        file.attributes = attributes;
        file.source = text.to_owned();
        file.original = text.to_owned();
        file.revision = file.revision.take().map(|_| revision.to_owned());
        file.undo.clear();
        file.redo.clear();
        state.heading_proofs.remove(path);
        if changed_paths {
            state.generation += 1;
            state.requests.clear();
            state.requested.clear();
            state.paths.clear();
        }
        Refreshed::Taken
    }

    pub(crate) fn saved(&self, path: &str, revision: String, source: String) {
        if let Some(file) = self
            .state
            .lock()
            .expect("included file cache")
            .files
            .get_mut(path)
        {
            file.original = source;
            file.revision = Some(revision);
        }
    }

    fn text(&self, location: &OwnedLine) -> Option<String> {
        if let Some(text) = location.table_text.as_ref() {
            return Some(text.clone());
        }
        let state = self.state.lock().expect("included file cache");
        let file = state.files.get(&location.owner)?;
        let range = location.text_range(&file.source)?;
        Some(file.source[range].replace("\r\n", "\n"))
    }

    pub(crate) fn decorate(
        &self,
        content: &Element,
        targets: &[OwnedLine],
        dirty: RwSignal<bool>,
        changed: RwSignal<u64>,
    ) {
        if content.has_attribute(INCLUDED_PARAGRAPH_HISTORY) {
            let _ = content.remove_attribute(INCLUDED_PARAGRAPH_HISTORY);
            let _ = content.remove_attribute("tabindex");
            content.unchecked_ref::<HtmlElement>().set_onkeydown(None);
        }
        let wanted = {
            let mut state = self.state.lock().expect("included file cache");
            if state.unresolved_include {
                let _ = content.set_attribute(INCOMPLETE_COMPOSITION, "");
            } else {
                let _ = content.remove_attribute(INCOMPLETE_COMPOSITION);
            }
            state.focus.take()
        };
        let mut focus = None;
        let remember_focus =
            |focus: &mut Option<(usize, Element)>, location: &OwnedLine, element, checkbox| {
                if let Some(wanted) = wanted.as_ref()
                    && wanted.checkbox == checkbox
                    && wanted.location.same_source(location)
                    && match wanted.caret {
                        Some(EditCaret::OwnedOccurrence(index)) => {
                            owned_occurrence(targets, location) == index
                        }
                        Some(EditCaret::OwnerHistory) => false,
                        _ => true,
                    }
                {
                    let distance = wanted.location.rendered.abs_diff(location.rendered);
                    if focus.as_ref().is_none_or(|(best, _)| distance < *best) {
                        *focus = Some((distance, element));
                    }
                }
            };
        for (index, location) in targets.iter().enumerate() {
            let Some(mut paragraph) = location.element(content) else {
                continue;
            };
            if location.target == Target::Verbatim {
                let _ = paragraph.set_attribute(INCLUDED_CODE, &location.owner);
                let _ = paragraph.set_attribute("tabindex", "0");
                remember_focus(&mut focus, location, paragraph.clone(), false);
                let project = self.clone();
                let location = location.clone();
                listen_on(&paragraph, "keydown", move |event: KeyboardEvent| {
                    if !event.is_composing()
                        && !event.alt_key()
                        && (event.ctrl_key() || event.meta_key())
                        && event.key().eq_ignore_ascii_case("z")
                        && project
                            .travel_structure(&location, !event.shift_key())
                            .is_some()
                    {
                        event.prevent_default();
                        event.stop_immediate_propagation();
                        dirty.set(project.has_edits());
                        changed.update(|value| *value += 1);
                    }
                });
            }
            if let Some(id) = location.implicit_heading_id.as_ref()
                && unique_element(content, &format!("[id=\"{id}\"]"))
                    .is_none_or(|anchor| anchor != paragraph && !anchor.contains(Some(&paragraph)))
            {
                continue;
            }
            if let Some(done) = location.task {
                let Some((checkbox, label)) =
                    self.decorate_task(&paragraph, location, done, dirty, changed)
                else {
                    continue;
                };
                remember_focus(&mut focus, location, checkbox, true);
                let Some(label) = label else { continue };
                paragraph = label;
            }
            let Some(text) = self.text(location) else {
                continue;
            };
            if location.text_on_canvas(&paragraph) != text {
                let candidate = match location.target {
                    Target::Verbatim => reveal_verbatim_endings(&paragraph, &text),
                    Target::Heading | Target::LegacyHeading => {
                        crate::wysiwyg::editable_heading_with_caption(
                            &paragraph,
                            &text,
                            location.heading_caption.as_deref(),
                        )
                    }
                    _ if location.wrapped_text() => editable_wrapped_text(&paragraph, &text),
                    _ => None,
                };
                let Some(candidate) = candidate else {
                    continue;
                };
                if candidate != paragraph && paragraph.replace_with_with_node_1(&candidate).is_err()
                {
                    continue;
                }
                paragraph = candidate;
            }
            let _ = paragraph.set_attribute("contenteditable", "true");
            let _ = paragraph.set_attribute("data-included-text", &location.owner);
            let _ = paragraph.set_attribute("title", &location.owner);
            if location.target == Target::Paragraph && direct_body_paragraph(&paragraph) {
                let _ = paragraph.set_attribute(INCLUDED_PARAGRAPH, "");
            }
            if let Some(section) = &location.section
                && (paragraph.id() == section.id
                    || paragraph
                        .parent_element()
                        .is_some_and(|wrapper| wrapper.id() == section.id))
            {
                let _ = paragraph.set_attribute(INCLUDED_SECTION, "");
            }
            if location.is_list_item()
                && let Ok(Some(item)) = paragraph.closest("li")
            {
                let _ = item.set_attribute(INCLUDED_LIST_ITEM, "");
            }
            remember_focus(&mut focus, location, paragraph.clone(), false);
            let paragraph_target = location.target == Target::Paragraph;
            let prior_paragraph = index
                .checked_sub(1)
                .and_then(|previous| targets.get(previous))
                .filter(|previous| {
                    paragraph_target
                        && previous.target == Target::Paragraph
                        && previous.owner == location.owner
                        && previous.line + previous.line_count + 1 == location.line
                })
                .cloned();
            let copies: Vec<_> = targets
                .iter()
                .filter(|other| {
                    (other.rendered != location.rendered || other.target != location.target)
                        && other.same_source(location)
                })
                .map(OwnedLine::selector)
                .collect();
            let project = self.clone();
            let input_location = location.clone();
            listen_on(&paragraph, "input", move |event: Event| {
                // This listener belongs to a verified editing surface in the iframe.
                let Some(paragraph) = event
                    .current_target()
                    .map(JsCast::unchecked_into::<Element>)
                else {
                    return;
                };
                let text = input_location.text_on_canvas(&paragraph);
                if project.replace(&input_location, &text).is_none() {
                    if input_location.wrapped_text()
                        || input_location.is_list_item()
                        || input_location.target == Target::Verbatim
                        || input_location.target == Target::LegacyHeading
                        || input_location.implicit_heading_id.is_some()
                    {
                        // Keep the canvas consistent with the rejected source edit.
                        project.state.lock().expect("included file cache").focus =
                            Some(EditFocus {
                                location: input_location.clone(),
                                checkbox: false,
                                caret: None,
                            });
                        changed.update(|value| *value += 1);
                    }
                    return;
                }
                if let Some(content) = paragraph
                    .owner_document()
                    .and_then(|document| document.get_element_by_id("content"))
                {
                    if input_location.task.is_some() {
                        refresh_task_name(&paragraph);
                    }
                    for selector in &copies {
                        let Some(copy) = unique_element(&content, selector) else {
                            continue;
                        };
                        let copy = if input_location.task.is_some() {
                            copy.query_selector(&format!(":scope > [{INCLUDED_TASK_LABEL}]"))
                                .ok()
                                .flatten()
                        } else {
                            Some(copy)
                        };
                        if let Some(copy) =
                            copy.filter(|copy| copy.has_attribute("data-included-text"))
                        {
                            copy_projection_content(&paragraph, &copy, input_location.target);
                            if input_location.task.is_some() {
                                refresh_task_name(&copy);
                            }
                        }
                    }
                }
                dirty.set(project.has_edits());
            });
            {
                let project = self.clone();
                listen_on(&paragraph, "blur", move |_: Event| {
                    project.finish_inline_typing()
                });
            }
            let project = self.clone();
            let location = location.clone();
            let content = content.clone();
            listen_on(&paragraph, "keydown", move |event: KeyboardEvent| {
                if event.is_composing() || event.alt_key() {
                    return;
                }
                let key = event.key();
                let verbatim = location.target == Target::Verbatim;
                let heading = matches!(location.target, Target::Heading | Target::LegacyHeading);
                if heading && key == "Enter" {
                    event.prevent_default();
                    return;
                }
                let item = location.is_list_item();
                let break_action =
                    if (paragraph_target || item) && !event.ctrl_key() && !event.meta_key() {
                        match key.as_str() {
                            "Enter" if event.shift_key() => Some(LineEdit::Insert),
                            "Backspace" => Some(LineEdit::JoinPrevious),
                            "Delete" => Some(LineEdit::JoinNext),
                            _ => None,
                        }
                    } else {
                        None
                    };
                let edit = if (paragraph_target || item || heading)
                    && (event.ctrl_key() || event.meta_key())
                    && key.eq_ignore_ascii_case("z")
                {
                    if location.task.is_some() {
                        event.prevent_default();
                        event.stop_propagation();
                    }
                    project.travel_structure(&location, !event.shift_key())
                } else if verbatim && !event.ctrl_key() && !event.meta_key() {
                    if key == "Enter" {
                        event.prevent_default();
                    }
                    let action = match key.as_str() {
                        "Enter" => LineEdit::Insert,
                        "Backspace" => LineEdit::JoinPrevious,
                        "Delete" => LineEdit::JoinNext,
                        _ => return,
                    };
                    let Some(listing) = event
                        .current_target()
                        .map(JsCast::unchecked_into::<Element>)
                    else {
                        return;
                    };
                    let Some((before, after)) = caret_parts(&listing, true) else {
                        return;
                    };
                    project.edit_verbatim_break(&location, &before, &after, action)
                } else if let Some(action) = break_action {
                    if matches!(action, LineEdit::Insert) {
                        event.prevent_default();
                    }
                    let Some(element) = event
                        .current_target()
                        .map(JsCast::unchecked_into::<Element>)
                    else {
                        return;
                    };
                    let Some((authored, offset, caret)) =
                        project.text(&location).and_then(|authored| {
                            let document = element.owner_document()?;
                            let offset = crate::wysiwyg::exact_source_caret_offset(
                                &document,
                                &element,
                                &authored,
                                |host| inline::block_text(&inline::from_node(host)),
                            )?;
                            let caret = inline_caret(&element)?;
                            Some((authored, offset, caret))
                        })
                    else {
                        return;
                    };
                    if let Some(prior) = &prior_paragraph
                        && matches!(action, LineEdit::JoinPrevious)
                        && offset == 0
                    {
                        let caret = prior.element(&content).and_then(|paragraph| {
                            Some(InlineCaret {
                                text: paragraph
                                    .text_content()?
                                    .trim_end()
                                    .encode_utf16()
                                    .count()
                                    .try_into()
                                    .ok()?,
                                breaks: paragraph.query_selector_all("br").ok()?.length(),
                            })
                        });
                        project.join(&location, prior, caret)
                    } else {
                        project.edit_hard_break(&location, &authored, offset, action, caret)
                    }
                } else if key == "Enter" {
                    event.prevent_default();
                    if !(paragraph_target || item)
                        || event.shift_key()
                        || event.ctrl_key()
                        || event.meta_key()
                    {
                        return;
                    }
                    let Some(paragraph) = event
                        .current_target()
                        .map(JsCast::unchecked_into::<Element>)
                    else {
                        return;
                    };
                    let Some((before, after)) = caret_parts(&paragraph, false) else {
                        return;
                    };
                    let Some(caret) = inline_caret(&paragraph) else {
                        return;
                    };
                    if item {
                        if project.text(&location).as_deref()
                            != Some(&location.text_on_canvas(&paragraph))
                        {
                            return;
                        }
                        project.insert_item(&location, &before, &after, caret)
                    } else {
                        project.split(&location, &before, &after, caret)
                    }
                } else {
                    None
                };
                if edit.is_some() {
                    event.prevent_default();
                    dirty.set(project.has_edits());
                    changed.update(|value| *value += 1);
                }
            });
            listen_on(
                &paragraph,
                "paste",
                move |event: web_sys::ClipboardEvent| {
                    let Some(data) = event.clipboard_data() else {
                        return;
                    };
                    event.prevent_default();
                    let Ok(text) = data.get_data("text/plain") else {
                        return;
                    };
                    let Some(paragraph) = event
                        .current_target()
                        .map(JsCast::unchecked_into::<Element>)
                    else {
                        return;
                    };
                    if let Some(document) = paragraph.owner_document() {
                        let commands: &HtmlDocument = document.unchecked_ref();
                        let _ = commands.exec_command_with_show_ui_and_value(
                            "insertText",
                            false,
                            &text.replace(['\n', '\r'], " "),
                        );
                    }
                },
            );
        }
        if let Some(wanted) = &wanted
            && matches!(wanted.caret, Some(EditCaret::OwnerHistory))
        {
            self.focus_deleted_paragraph_history(content, &wanted.location, dirty, changed);
        } else if let Some((_, element)) = focus {
            if element.has_attribute(INCLUDED_TASK) {
                let _ = element.unchecked_ref::<HtmlElement>().focus();
            } else {
                let _ = match wanted.as_ref().and_then(|focus| focus.caret) {
                    Some(EditCaret::Verbatim(caret)) => focus_listing(&element, caret),
                    Some(EditCaret::Inline(caret)) => focus_inline(&element, caret),
                    Some(EditCaret::AfterHardBreak(index)) => focus_after_break(&element, index),
                    Some(EditCaret::SelectText) => focus_text(&element, false),
                    Some(EditCaret::OwnedOccurrence(_) | EditCaret::OwnerHistory) | None => {
                        focus_start(&element)
                    }
                };
            }
        }
    }

    fn focus_deleted_paragraph_history(
        &self,
        content: &Element,
        location: &OwnedLine,
        dirty: RwSignal<bool>,
        changed: RwSignal<u64>,
    ) {
        let _ = content.set_attribute(INCLUDED_PARAGRAPH_HISTORY, "");
        let _ = content.set_attribute("tabindex", "-1");
        let project = self.clone();
        let location = location.clone();
        let handler = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            let target = event.target().map(JsCast::unchecked_into::<Element>);
            if !event.is_composing()
                && !event.alt_key()
                && (event.ctrl_key() || event.meta_key())
                && event.key().eq_ignore_ascii_case("z")
                && target.is_some_and(|element| element.has_attribute(INCLUDED_PARAGRAPH_HISTORY))
                && project
                    .travel_structure(&location, !event.shift_key())
                    .is_some()
            {
                event.prevent_default();
                event.stop_immediate_propagation();
                dirty.set(project.has_edits());
                changed.update(|value| *value += 1);
            }
        });
        let host = content.unchecked_ref::<HtmlElement>();
        host.set_onkeydown(Some(handler.into_js_value().unchecked_ref()));
        let _ = host.focus();
    }

    fn decorate_task(
        &self,
        paragraph: &Element,
        location: &OwnedLine,
        done: bool,
        dirty: RwSignal<bool>,
        changed: RwSignal<u64>,
    ) -> Option<(Element, Option<Element>)> {
        location.task_character()?;
        let (mut candidate, marker) = crate::wysiwyg::without_task_marker(paragraph, done)
            .or_else(|| separate_font_checkbox(paragraph, done))?;
        let editable = self.text(location).and_then(|expected| {
            if inline::block_text(&inline::from_node(&candidate)) == expected {
                Some(candidate.clone())
            } else {
                editable_wrapped_text(&candidate, &expected)
            }
        });
        let label = if let Some(editor) = editable {
            candidate = editor;
            let label = candidate.owner_document()?.create_element("span").ok()?;
            label.set_attribute(INCLUDED_TASK_LABEL, "").ok()?;
            while let Some(node) = candidate.first_child() {
                label.append_child(&node).ok()?;
            }
            candidate.append_child(&label).ok()?;
            Some(label)
        } else {
            None
        };
        let name = candidate.text_content()?;
        let control = marker
            .query_selector("input[type=checkbox]")
            .ok()?
            .unwrap_or_else(|| marker.clone());
        let native = control.tag_name() == "INPUT";
        if native {
            // This input is owned by an included file and has its own history.
            control
                .remove_attribute(crate::wysiwyg::TASK_CHECKBOX)
                .ok()?;
        } else {
            control.set_attribute("role", "checkbox").ok()?;
            control.set_attribute("tabindex", "0").ok()?;
            control
                .set_attribute("aria-checked", if done { "true" } else { "false" })
                .ok()?;
        }
        control.set_attribute(INCLUDED_TASK, "").ok()?;
        control.set_attribute("aria-label", name.trim()).ok()?;
        candidate
            .insert_before(&marker, candidate.first_child().as_ref())
            .ok()?;
        paragraph.replace_with_with_node_1(&candidate).ok()?;

        let project = self.clone();
        let task = location.clone();
        let toggle = move |checked| {
            if project.set_task(&task, checked).is_some() {
                dirty.set(project.has_edits());
                changed.update(|value| *value += 1);
                true
            } else {
                false
            }
        };
        let activate = toggle.clone();
        if native {
            listen_on(&control, "change", move |event: Event| {
                if let Some(input) = event
                    .current_target()
                    .map(JsCast::unchecked_into::<web_sys::HtmlInputElement>)
                    && !activate(input.checked())
                {
                    input.set_checked(done);
                }
            });
        } else {
            listen_on(&control, "click", move |event: Event| {
                event.prevent_default();
                activate(!done);
            });
        }
        let project = self.clone();
        let task = location.clone();
        listen_on(&control, "keydown", move |event: KeyboardEvent| {
            if event.is_composing() || event.alt_key() {
                return;
            }
            if event.ctrl_key() || event.meta_key() {
                if event.key().eq_ignore_ascii_case("z") {
                    event.prevent_default();
                    event.stop_propagation();
                    if project
                        .travel_structure(&task, !event.shift_key())
                        .is_some()
                    {
                        dirty.set(project.has_edits());
                        changed.update(|value| *value += 1);
                    }
                }
            } else if !native && event.key() == " " {
                event.prevent_default();
                if !event.repeat() {
                    toggle(!done);
                }
            }
        });
        Some((control, label))
    }
}

fn separate_font_checkbox(paragraph: &Element, done: bool) -> Option<(Element, Element)> {
    let icon = paragraph.first_element_child()?;
    let state_class = if done {
        "fa-check-square-o"
    } else {
        "fa-square-o"
    };
    if paragraph.first_child()? != *icon
        || icon.tag_name() != "I"
        || !icon.class_list().contains("fa")
        || !icon.class_list().contains(state_class)
    {
        return None;
    }
    let document = paragraph.owner_document()?;
    let rendered_icon = document
        .default_view()
        .and_then(|window| {
            window
                .get_computed_style_with_pseudo_elt(&icon, "::before")
                .ok()
                .flatten()
        })
        .and_then(|style| style.get_property_value("content").ok())
        .is_some_and(|content| !matches!(content.trim(), "" | "none" | "normal" | "\"\""));

    let candidate: Element = paragraph.clone_node_with_deep(true).ok()?.unchecked_into();
    let first = candidate.first_child()?;
    let spacing = first.next_sibling()?;
    let remaining = spacing.node_value()?;
    spacing.set_node_value(Some(remaining.strip_prefix(' ')?));
    let marker = document.create_element("span").ok()?;
    marker.set_attribute("contenteditable", "false").ok()?;
    marker.set_attribute(inline::PROTECTED_SOURCE, "").ok()?;
    if rendered_icon {
        marker.append_child(&first).ok()?;
        marker.append_child(&document.create_text_node(" ")).ok()?;
    } else {
        // The embedded canvas may have no Font Awesome stylesheet.
        candidate.remove_child(&first).ok()?;
        marker.set_text_content(Some(if done { "✓ " } else { "❏ " }));
    }
    Some((candidate, marker))
}

fn unique_element(content: &Element, selector: &str) -> Option<Element> {
    let matches = content.query_selector_all(selector).ok()?;
    if matches.length() != 1 {
        return None;
    }
    // Selector results are elements, including nodes from the preview iframe's realm.
    matches.item(0).map(JsCast::unchecked_into)
}

fn can_embed_heading_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
}

fn embedded_heading_id(suffix: &str, id: &str) -> bool {
    suffix
        .trim_start()
        .strip_prefix("[[")
        .and_then(|anchor| anchor.split_once("]]"))
        .is_some_and(|(anchor, _)| anchor.split(',').next() == Some(id))
}

fn direct_body_paragraph(paragraph: &Element) -> bool {
    let container =
        "li, dd, td, th, blockquote, .admonitionblock, .openblock, .sidebarblock, .exampleblock";
    paragraph
        .closest(container)
        .is_ok_and(|element| element.is_none())
}

fn paragraph_sibling(
    paragraph: &Element,
    direction: crate::block_edit::BlockDirection,
) -> Option<Element> {
    let wrapper = paragraph.parent_element()?;
    let neighbor = match direction {
        crate::block_edit::BlockDirection::Up => wrapper.previous_element_sibling(),
        crate::block_edit::BlockDirection::Down => wrapper.next_element_sibling(),
    }?;
    neighbor
        .query_selector(&format!(":scope > p[{INCLUDED_PARAGRAPH}]"))
        .ok()?
}

fn section_sibling(
    heading: &Element,
    direction: crate::section_edit::SectionDirection,
) -> Option<Element> {
    let wrapper = heading.parent_element()?;
    let neighbor = match direction {
        crate::section_edit::SectionDirection::Up => wrapper.previous_element_sibling(),
        crate::section_edit::SectionDirection::Down => wrapper.next_element_sibling(),
    }?;
    neighbor
        .query_selector(&format!(":scope > [{INCLUDED_SECTION}]"))
        .ok()?
}

fn disjoint_section_destinations(left: &Element, right: &Element) -> Option<bool> {
    Some(
        block_destinations(&left.parent_element()?)?
            .is_disjoint(&block_destinations(&right.parent_element()?)?),
    )
}

fn block_destinations(wrapper: &Element) -> Option<HashSet<String>> {
    let nodes = wrapper.query_selector_all("[id]").ok()?;
    Some(
        (0..nodes.length())
            .filter_map(|index| nodes.item(index))
            .map(|node| node.unchecked_ref::<Element>().id())
            .chain(std::iter::once(wrapper.id()))
            .filter(|id| !id.is_empty())
            .collect(),
    )
}

fn verify_section_destinations(
    document: &web_sys::Document,
    removed: &[Element],
    root: &str,
    owner: &str,
) -> Result<(), String> {
    const UNMAPPED: &str = "The links in this assembled document could not be checked.";
    let mut ids = HashSet::new();
    for wrapper in removed {
        ids.extend(block_destinations(wrapper).ok_or(UNMAPPED)?);
    }
    let links = document
        .query_selector_all("a[href]")
        .map_err(|_| UNMAPPED)?;
    let incoming = (0..links.length()).find_map(|index| {
        let link = links.item(index)?;
        if removed.iter().any(|wrapper| wrapper.contains(Some(&link))) {
            return None;
        }
        let link = link.unchecked_ref::<Element>();
        // The generated contents list follows the section structure itself.
        if link.closest("#toc.toc").ok()?.is_some() {
            return None;
        }
        let href = link.get_attribute("href")?;
        let (path, id) = href.rsplit_once('#')?;
        if !path.is_empty() && !refers_to_topic(path, root, owner) {
            return None;
        }
        let id = decode_reference_component(id);
        ids.contains(&id).then_some(id)
    });
    if let Some(id) = incoming {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”. Update the link before deleting this section."
        ));
    }
    let headings = document
        .query_selector_all("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]")
        .map_err(|_| UNMAPPED)?;
    for heading in (0..headings.length()).filter_map(|index| headings.item(index)) {
        let element = heading.unchecked_ref::<Element>();
        if element.has_attribute(INCLUDED_SECTION)
            || removed
                .iter()
                .any(|wrapper| wrapper.contains(Some(&heading)))
        {
            continue;
        }
        let id = element.id();
        if ids.iter().any(|base| could_renumber_heading(&id, base)) {
            return Err(format!(
                "Deleting this section could renumber the automatic link target “{id}” elsewhere in the document."
            ));
        }
    }
    Ok(())
}

fn could_renumber_heading(id: &str, base: &str) -> bool {
    let Some(suffix) = id.strip_prefix(base) else {
        return false;
    };
    // Both converters append a number with zero or one separator character
    // when an explicitly reserved destination already uses the base ID.
    let is_number = |number: &str| number.parse::<usize>().is_ok_and(|number| number >= 2);
    is_number(suffix)
        || suffix
            .chars()
            .next()
            .is_some_and(|first| is_number(&suffix[first.len_utf8()..]))
}

fn refers_to_topic(path: &str, root: &str, owner: &str) -> bool {
    let path = path.split('?').next().unwrap_or(path);
    if path.contains(':') || path.starts_with("//") {
        return false;
    }
    let path = decode_reference_component(path);
    let name = std::path::Path::new(&path).file_stem();
    name.is_some()
        && [root, owner]
            .iter()
            .any(|file| std::path::Path::new(file).file_stem() == name)
}

fn decode_reference_component(value: &str) -> String {
    js_sys::decode_uri_component(value)
        .ok()
        .and_then(|component| component.as_string())
        .unwrap_or_else(|| value.into())
}

fn matching_sibling_occurrences(
    targets: &[OwnedLine],
    selected: &OwnedLine,
    neighbor: &OwnedLine,
    content: &Element,
    sibling: impl Fn(&Element) -> Option<Element>,
) -> bool {
    let same_kind = |candidate: &&OwnedLine, location: &OwnedLine| {
        candidate.target == location.target && candidate.same_source(location)
    };
    let selected = targets.iter().filter(|target| same_kind(target, selected));
    let neighbor = targets.iter().filter(|target| same_kind(target, neighbor));
    selected.clone().count() == neighbor.clone().count()
        && selected.zip(neighbor).all(|(selected, neighbor)| {
            let expected = selected
                .element(content)
                .and_then(|element| sibling(&element));
            expected.is_some() && expected == neighbor.element(content)
        })
}

fn exact_section_swap(source: &str, left: LineRange, right: LineRange) -> Option<String> {
    if left.end >= right.start {
        return None;
    }
    let left_start = super::physical_line(source, left.start)?.start;
    let right_start = super::physical_line(source, right.start)?.start;
    let body_end = |range: LineRange, start: usize| {
        let last = super::physical_line(source, range.end)?.end;
        source[start..last]
            .trim_end_matches(['\n', '\r', ' ', '\t'])
            .lines()
            .count()
            .checked_sub(1)
            .and_then(|offset| super::physical_line(source, range.start + offset))
            .map(|line| line.end)
    };
    let left_end = body_end(left, left_start)?;
    let right_end = body_end(right, right_start)?;
    let separator = &source[left_end..right_start];
    if !separator.trim().is_empty()
        || source[left_start..right_end]
            .lines()
            .any(section_include_boundary)
    {
        return None;
    }
    Some(
        [
            &source[..left_start],
            &source[right_start..right_end],
            separator,
            &source[left_start..left_end],
            &source[right_end..],
        ]
        .concat(),
    )
}

fn exact_section_removal(source: &str, range: LineRange) -> Option<(String, usize)> {
    let start = super::physical_line(source, range.start)?.start;
    let mut lines = source[start..].split_inclusive('\n');
    let mut end = start;
    let mut count = 0;
    for _ in range.start..=range.end {
        let line = lines.next()?;
        if section_include_boundary(line.trim_end_matches(['\r', '\n'])) {
            return None;
        }
        end += line.len();
        count += 1;
    }
    for blank in lines.take_while(|line| line.trim().is_empty()) {
        end += blank.len();
        count += 1;
    }
    Some(([&source[..start], &source[end..]].concat(), count))
}

fn section_include_boundary(text: &str) -> bool {
    crate::comment_edit::include_marker(text) || text.trim_start().starts_with("include::")
}

fn owned_occurrence(targets: &[OwnedLine], selected: &OwnedLine) -> usize {
    targets
        .iter()
        .filter(|target| target.same_source(selected))
        .take_while(|target| target.rendered != selected.rendered)
        .count()
}

fn incoming_to_paragraph(paragraph: &Element) -> Option<String> {
    let block = paragraph.parent_element()?;
    let mut ids = HashSet::new();
    if !block.id().is_empty() {
        ids.insert(block.id());
    }
    let anchors = block.query_selector_all("[id]").ok()?;
    for index in 0..anchors.length() {
        if let Some(node) = anchors.item(index) {
            let id = node.unchecked_ref::<Element>().id();
            if !id.is_empty() {
                ids.insert(id);
            }
        }
    }
    if ids.is_empty() {
        return None;
    }
    let links = block
        .owner_document()?
        .get_element_by_id("content")?
        .query_selector_all("a[href]")
        .ok()?;
    (0..links.length()).find_map(|index| {
        let link = links.item(index)?;
        if block.contains(Some(&link)) {
            return None;
        }
        let href = link.unchecked_ref::<Element>().get_attribute("href")?;
        let id = href.strip_prefix('#')?;
        let id = decode_reference_component(id);
        ids.contains(&id).then_some(id)
    })
}

fn listing_callout_pairs<'a>(
    root: Span<'a>,
    children: impl Iterator<Item = &'a Block<'a>>,
    pairs: &mut HashMap<usize, Span<'a>>,
) {
    let mut children = children.peekable();
    while let Some(block) = children.next() {
        if matches!(block, Block::RawDelimited(_))
            && is_root_span(root, block.span())
            && let Some(next) = children.peek()
            && matches!(next, Block::List(list) if list.type_() == ListType::Callout)
        {
            pairs.insert(block.span().line(), next.span());
        }
        listing_callout_pairs(root, block.child_blocks(), pairs);
    }
}

fn is_root_span(root: Span<'_>, span: Span<'_>) -> bool {
    let Some(offset) = span.byte_offset().checked_sub(root.byte_offset()) else {
        return false;
    };
    root.data()
        .get(offset..offset + span.data().len())
        .is_some_and(|written| std::ptr::eq(written, span.data()))
}

fn retain_line_endings(original: &str, updated: &str) -> Option<String> {
    let mut endings = original.match_indices('\n').map(|(offset, _)| {
        if original[..offset].ends_with('\r') {
            "\r\n"
        } else {
            "\n"
        }
    });
    let mut lines = updated.split('\n');
    let mut result = lines.next()?.to_owned();
    for line in lines {
        result.push_str(endings.next()?);
        result.push_str(line);
    }
    endings.next().is_none().then_some(result)
}

fn visible_paragraph_text(text: &str) -> Option<&str> {
    let mut offset = 0;
    let mut suffix = None;
    for line in text.split_inclusive('\n') {
        if line.starts_with("//") && !line.starts_with("///") {
            suffix.get_or_insert(offset);
        } else if suffix.is_some() {
            return None;
        }
        offset += line.len();
    }
    let body = suffix.map_or(text, |end| {
        text[..end].trim_end_matches(['\r', '\n', ' ', '\t'])
    });
    (!body.is_empty()).then_some(body)
}

fn matches_wrapped_text(source: &str, target: Target, expected: &list_projection::Text) -> bool {
    if matches!(target, Target::ListItem(_)) {
        return list_projection::matches_principal_item(source, expected);
    }
    let options = crate::render::preview_options();
    let document = asciidoc_html5::load_with(source, &options);
    let locations = crate::render::SourceLocations::new(&document, source);
    let authored: Vec<_> = source.lines().collect();
    document
        .descendant_blocks()
        .filter_map(|block| {
            let Block::Simple(paragraph) = block else {
                return None;
            };
            let span = paragraph.content().original();
            if paragraph.style() != SimpleBlockStyle::Paragraph || span.col() != 1 {
                return None;
            }
            let body = visible_paragraph_text(span.data())?;
            let mut range = locations.range(span)?;
            range.end = range.start + body.lines().count() - 1;
            (range == expected.range)
                .then(|| list_projection::text_at_range(Span::new(body), range, &authored))
                .flatten()
        })
        .filter(|plan| plan == expected)
        .count()
        == 1
}

fn hard_break_range(text: &str, offset: usize, action: LineEdit) -> Option<(usize, usize)> {
    let mut start = 0;
    for (line, _) in text.match_indices('\n') {
        if let Some(marker) = crate::source::hard_break_start(&text[start..line]) {
            let marker = start + marker;
            let end = line + 1;
            let following = &text[end..];
            let indent = following.len() - following.trim_start_matches([' ', '\t']).len();
            let edge = match action {
                LineEdit::JoinPrevious => offset == end || offset == end + indent,
                LineEdit::JoinNext => offset == marker,
                LineEdit::Insert => false,
            };
            if edge {
                return Some((marker, end));
            }
        }
        start = line + 1;
    }
    None
}

fn physical_offset(raw: &str, mut normalized: usize) -> Option<usize> {
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        let length = line.len() - usize::from(line.ends_with("\r\n"));
        if normalized < length {
            return Some(offset + normalized);
        }
        normalized -= length;
        offset += line.len();
    }
    (normalized == 0).then_some(offset)
}

fn inline_caret(item: &Element) -> Option<InlineCaret> {
    let document = item.owner_document()?;
    let selection = document.get_selection().ok()??;
    let caret = selection.focus_node()?;
    let range = document.create_range().ok()?;
    range.select_node_contents(item).ok()?;
    range.set_end(&caret, selection.focus_offset()).ok()?;
    let before = range.clone_contents().ok()?;
    Some(InlineCaret {
        text: before
            .text_content()?
            .encode_utf16()
            .count()
            .try_into()
            .ok()?,
        breaks: before.query_selector_all("br").ok()?.length(),
    })
}

fn focus_inline(item: &Element, caret: InlineCaret) -> Option<()> {
    let document = item.owner_document()?;
    let range = document.create_range().ok()?;
    let mut text = 0;
    let mut breaks = 0;
    let mut nodes = vec![item.unchecked_ref::<web_sys::Node>().clone()];
    while let Some(node) = nodes.pop() {
        if node.node_name() == "BR" {
            breaks += 1;
            if breaks == caret.breaks && text == caret.text {
                range.set_start_after(&node).ok()?;
                break;
            }
        } else if let Some(value) = node
            .node_value()
            .filter(|_| node.node_type() == web_sys::Node::TEXT_NODE)
        {
            let end = text + u32::try_from(value.encode_utf16().count()).ok()?;
            if breaks == caret.breaks && (text..=end).contains(&caret.text) {
                range.set_start(&node, caret.text - text).ok()?;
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
            return focus_start(item);
        }
    }
    item.unchecked_ref::<HtmlElement>().focus().ok()?;
    range.collapse_with_to_start(true);
    let selection = document.get_selection().ok()??;
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()
}

fn focus_after_break(item: &Element, index: u32) -> Option<()> {
    let node = item.query_selector_all("br").ok()?.item(index)?;
    let document = item.owner_document()?;
    item.unchecked_ref::<HtmlElement>().focus().ok()?;
    let range = document.create_range().ok()?;
    range.set_start_after(&node).ok()?;
    range.collapse_with_to_start(true);
    let selection = document.get_selection().ok()??;
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()
}

fn matches_verbatim(source: &str, location: &OwnedLine, text: &str) -> bool {
    let options = crate::render::preview_options();
    let document = asciidoc_html5::load_with(source, &options);
    let lines = crate::render::SourceLocations::new(&document, source);
    let mut matching = document.descendant_blocks().filter(|block| {
        let Block::RawDelimited(_) = block else {
            return false;
        };
        let Some(content) = crate::verbatim_edit::listing_content(block) else {
            return false;
        };
        let original = content.original();
        let Some(parsed) = lines.parsed_span_start(original) else {
            return false;
        };
        (0..location.line_count)
            .all(|offset| lines.line(parsed + offset) == Some(location.line + offset))
            && original.data().split('\n').count() == location.line_count
            && original.data().replace("\r\n", "\n") == text
            && !content
                .inlines()
                .iter()
                .any(|inline| matches!(inline, asciidoc_parser::inlines::InlineNode::Callout(_)))
    });
    matching.next().is_some() && matching.next().is_none()
}

fn reveal_verbatim_endings(listing: &Element, expected: &str) -> Option<Element> {
    let text = listing
        .query_selector("code")
        .ok()?
        .unwrap_or_else(|| listing.clone());
    if !expected.ends_with('\n')
        || text.child_element_count() != 0
        || text.text_content()?.trim_end_matches('\n') != expected.trim_end_matches('\n')
    {
        return None;
    }
    text.set_text_content(Some(expected));
    let marker = listing.owner_document()?.create_element("span").ok()?;
    marker.set_attribute("data-included-code-ending", "").ok()?;
    marker.set_text_content(Some("\u{200B}"));
    text.append_child(&marker).ok()?;
    Some(listing.clone())
}

fn without_blank_line_marker(node: &web_sys::Node, marker: Option<Element>) -> String {
    let mut text = node.text_content().unwrap_or_default();
    if let Some(marker_text) = marker.and_then(|marker| marker.text_content())
        && text.ends_with(&marker_text)
        && let Some(sentinel) = marker_text.find(BLANK_LINE_MARKER)
    {
        let start = text.len() - marker_text.len() + sentinel;
        text.replace_range(start..start + BLANK_LINE_MARKER.len_utf8(), "");
    }
    text
}

fn editable_wrapped_text(element: &Element, expected: &str) -> Option<Element> {
    if crate::wysiwyg::restore_hard_breaks(element, expected) {
        return Some(element.clone());
    }
    let candidate = list_projection::annotate_soft_wraps(element, expected)
        .or_else(|| crate::prose::annotate_fragment(element, expected))
        .or_else(|| crate::prose::with_line_padding(element, expected))?;
    (inline::block_text(&inline::from_node(&candidate)) == expected
        || crate::wysiwyg::restore_hard_breaks(&candidate, expected))
    .then_some(candidate)
}

fn copy_projection_content(source: &Element, destination: &Element, target: Target) {
    if !matches!(target, Target::Heading | Target::LegacyHeading) {
        destination.set_inner_html(&source.inner_html());
        return;
    }
    fn body(heading: &Element) -> Element {
        heading
            .query_selector(&format!(":scope > a[{}]", inline::GENERATED_HEADING_LINK))
            .ok()
            .flatten()
            .unwrap_or_else(|| heading.clone())
    }
    let source = body(source);
    let destination = body(destination);
    let prefix_selector = format!(":scope > [{}]", inline::GENERATED_HEADING_PREFIX);
    let prefix = destination.query_selector(&prefix_selector).ok().flatten();
    destination.set_inner_html(&source.inner_html());
    if let Ok(Some(imported_prefix)) = destination.query_selector(&prefix_selector) {
        imported_prefix.remove();
    }
    if let Some(prefix) = prefix {
        let _ = destination.insert_before(&prefix, destination.first_child().as_ref());
    }
}

fn refresh_task_name(label: &Element) {
    if let Some(parent) = label.parent_element()
        && let Ok(Some(checkbox)) = parent.query_selector(&format!("[{INCLUDED_TASK}]"))
        && let Some(text) = label.text_content()
    {
        let _ = checkbox.set_attribute("aria-label", text.trim());
    }
}

fn caret_parts(paragraph: &Element, verbatim: bool) -> Option<(String, String)> {
    let document = paragraph.owner_document()?;
    let selection = document.get_selection().ok()??;
    let node = selection.focus_node()?;
    if !selection.is_collapsed() || !paragraph.contains(Some(&node)) {
        return None;
    }
    let offset = selection.focus_offset();
    let before = document.create_range().ok()?;
    before.select_node_contents(paragraph).ok()?;
    before.set_end(&node, offset).ok()?;
    let after = document.create_range().ok()?;
    after.select_node_contents(paragraph).ok()?;
    after.set_start(&node, offset).ok()?;
    let before = before.clone_contents().ok()?;
    let after = after.clone_contents().ok()?;
    let text = |part: &web_sys::DocumentFragment| {
        if verbatim {
            without_blank_line_marker(
                part.as_ref(),
                part.query_selector(INCLUDED_CODE_ENDING).ok().flatten(),
            )
        } else {
            inline::block_text(&inline::from_node(part))
        }
    };
    Some((text(&before), text(&after)))
}

fn focus_listing(listing: &Element, caret: u32) -> Option<()> {
    let document = listing.owner_document()?;
    let text = listing
        .query_selector("code")
        .ok()?
        .unwrap_or_else(|| listing.clone());
    let node = text.first_child()?;
    if node.node_type() != web_sys::Node::TEXT_NODE {
        return focus_start(listing);
    }
    listing.unchecked_ref::<HtmlElement>().focus().ok()?;
    let selection = document.get_selection().ok()??;
    let marker = text.query_selector(INCLUDED_CODE_ENDING).ok().flatten();
    if let Some(marker) = marker
        && node.node_value()?.encode_utf16().count() == caret as usize
        && let Some(blank) = marker.first_child()
    {
        selection.collapse_with_offset(Some(&blank), 0).ok()?;
    } else {
        selection.collapse_with_offset(Some(&node), caret).ok()?;
    }
    Some(())
}

fn focus_start(paragraph: &Element) -> Option<()> {
    focus_text(paragraph, true)
}

fn focus_text(paragraph: &Element, collapse: bool) -> Option<()> {
    let document = paragraph.owner_document()?;
    paragraph.unchecked_ref::<HtmlElement>().focus().ok()?;
    let range = document.create_range().ok()?;
    range.select_node_contents(paragraph).ok()?;
    if collapse {
        range.collapse_with_to_start(true);
    }
    let selection = document.get_selection().ok()??;
    selection.remove_all_ranges().ok()?;
    selection.add_range(&range).ok()
}

fn listen_on<E: wasm_bindgen::convert::FromWasmAbi + 'static>(
    element: &Element,
    event: &str,
    callback: impl FnMut(E) + 'static,
) {
    let callback = Closure::wrap(Box::new(callback) as Box<dyn FnMut(E)>).into_js_value();
    let _ = element.add_event_listener_with_callback(event, callback.unchecked_ref());
}

#[derive(Debug)]
struct ReviewExcerpt(String);

impl IncludeFileHandler for ReviewExcerpt {
    fn resolve_target(
        &self,
        _: Option<&str>,
        target: &str,
        _: &Attrlist<'_>,
        _: &Parser,
    ) -> IncludeResolution {
        if target == "excerpt.csv" {
            IncludeContent::new(self.0.clone()).into()
        } else {
            IncludeResolution::NotFound
        }
    }
}

/// A numeric include can cut between a heading and its underline. Use
/// the include parser itself to select physical line numbers and project
/// only complete pairs. All line positions, including unselected ones, stay
/// stable for the real include pass.
fn project_excerpt_headings(
    source: &str,
    proof: &legacy_title::Conversion,
    selection: Option<&str>,
) -> Option<String> {
    let Some(selection) = selection else {
        return proof.project_sections(source);
    };
    let numbered = (1..=source.lines().count())
        .map(|index| format!("{index}\n"))
        .collect::<String>();
    let selected = review_excerpt(&numbered, selection)?
        .lines()
        .map(str::parse::<usize>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let mut visible = proof.clone();
    visible.headings.retain(|heading| {
        selected
            .windows(2)
            .any(|pair| pair == [heading.line, heading.line + 1])
    });
    visible.project_sections(source)
}

fn review_excerpt(source: &str, selection: &str) -> Option<String> {
    if !selection.bytes().all(|byte| {
        byte.is_ascii_digit() || matches!(byte, b' ' | b'\t' | b'.' | b'-' | b',' | b';')
    }) {
        return None;
    }
    excerpt(source, &format!("lines=\"{selection}\""))
}

/// The part of `source` that an include with these attributes takes.
fn excerpt(source: &str, attributes: &str) -> Option<String> {
    // Let the same parser select the physical lines. A non-AsciiDoc target
    // keeps nested directives and comment lines literal during the comparison.
    let directive = format!(
        "Review excerpt start.\ninclude::excerpt.csv[{attributes}]\nReview excerpt end.\n"
    );
    let options = crate::render::preview_options()
        .safe_mode(SafeMode::Safe)
        .include_file_handler(ReviewExcerpt(source.to_owned()));
    let document = asciidoc_html5::load_with(&directive, &options);
    Some(
        document
            .span()
            .data()
            .strip_prefix("Review excerpt start.\n")?
            .strip_suffix("Review excerpt end.")?
            .to_owned(),
    )
}

impl IncludeFileHandler for Composition {
    fn resolve_target(
        &self,
        from: Option<&str>,
        target: &str,
        attributes: &Attrlist<'_>,
        parser: &Parser,
    ) -> IncludeResolution {
        let origin = origin_name(from, target);
        let mut state = self.state.lock().expect("included file cache");
        let has_selection = |name| {
            attributes
                .named_attribute(name)
                .is_some_and(|attribute| !attribute.value().is_empty())
        };
        let numeric = attributes
            .named_attribute("lines")
            .map(|attribute| attribute.value())
            .filter(|value| !value.is_empty());
        if let Some(selection) = numeric {
            state
                .numeric_excerpts
                .entry(origin.clone())
                .or_default()
                .insert(selection.to_owned());
        }
        if numeric.is_some() || ["tags", "tag"].into_iter().any(has_selection) {
            state.filtered.insert(origin.clone());
        }
        // With an attribute that the parser doesn't know, the same name can lead
        // to another file once a text is changed, and a copy can't ask again.
        let is_sure = !state.is_copy || !target.contains('{');
        let known = state
            .paths
            .get(&origin)
            .filter(|owner| is_sure && state.files.contains_key(*owner))
            .cloned();
        if let Some(owner) = &known {
            let from = from.and_then(|from| state.paths.get(from).cloned());
            let include = (target, attributes.span().data());
            let part = ["lines", "tags", "tag", "indent"]
                .into_iter()
                .filter_map(|name| {
                    let value = attributes.named_attribute(name)?.value();
                    Some(format!("{name}=\"{value}\""))
                })
                .collect::<Vec<_>>()
                .join(",");
            if !state.include(from.as_deref(), include, owner, &part) {
                state.leave_out(owner);
                return IncludeResolution::NotFound;
            }
            let file = &state.files[owner];
            if let Some(proof) = state.legacy_proof(owner, &file.source)
                && let Some(projected) = project_excerpt_headings(&file.source, proof, numeric)
            {
                return IncludeContent::new(projected).into();
            }
            return IncludeContent::new(file.source.clone()).into();
        }
        state.unresolved_include = true;
        let owner = match from {
            Some(from) => match state.paths.get(from) {
                Some(path) => path.clone(),
                None => return IncludeResolution::NotFound,
            },
            None => self.root.clone(),
        };
        let Some(target) = expand_include_target(
            target,
            parser,
            state.files.get(&owner).map(|file| &file.attributes),
            &state.root_attributes,
        ) else {
            state.leave_out(target);
            return IncludeResolution::NotFound;
        };
        let file = crate::project_images::file_at(&owner, &target);
        state.leave_out(file.as_ref().unwrap_or(&target));
        if target.contains([':', '\\', '{', '}']) || target.starts_with("//") {
            return IncludeResolution::NotFound;
        }
        if state.requested.insert(origin.clone()) {
            state.requests.push(Request {
                origin,
                owner,
                target,
            });
        }
        IncludeResolution::NotFound
    }
}

/// Waits for all of them together, and answers in the same order.
async fn all<F: Future>(waiting: impl Iterator<Item = F>) -> Vec<F::Output> {
    let mut waiting: Vec<_> = waiting.map(|future| (Box::pin(future), None)).collect();
    std::future::poll_fn(|context| {
        for (future, answer) in waiting.iter_mut().filter(|(_, answer)| answer.is_none()) {
            if let Poll::Ready(ready) = future.as_mut().poll(context) {
                *answer = Some(ready);
            }
        }
        if waiting.iter().all(|(_, answer)| answer.is_some()) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    waiting.into_iter().filter_map(|(_, answer)| answer).collect()
}

fn include_header_attributes(source: &str) -> HashMap<String, String> {
    let Some(first_include) = source
        .lines()
        .position(|line| line.starts_with("include::"))
    else {
        return HashMap::new();
    };
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    header_values(&document, first_include)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_included_only_so_often() {
        let mut state = State::default();
        let uses = (0..20_000).filter(|_| state.include(None, ("c.txt", ""), "c.txt", ""));
        assert_eq!(uses.count(), MOST_USES);
        assert_eq!(state.included.len(), MOST_USES);
    }

    #[test]
    fn finds_the_includes_in_a_part_of_a_file() {
        let source = "include::a.adoc[]\r\n// tag::x[]\r\ninclude::{dir}/b c.txt[tag=y]\r\nifdef::z[include::d.txt[]]\r\n// end::x[]\r\n// tag::y[]\r\nText.\r\n// end::y[]\r\n";
        let (part, short) = ("{dir}/b c.txt[tag=y]", "d.txt[]]");
        assert_eq!(includes_in(source, ""), ["a.adoc[]", part, short]);
        assert_eq!(includes_in(source, "tag=x"), [part, short]);
        assert_eq!(includes_in(source, "lines=1..2"), ["a.adoc[]"]);
        assert!(includes_in(source, "tags=y").is_empty());
        let source = "|include::a.ad[] a!include::b.ad[]\n  include::c.ad[]\n";
        assert_eq!(includes_in(source, "").len(), 3);
        let source = "// include::a.ad[]\n\\include::b.ad[]\nWrite include::c.ad[]\n////\ninclude::d.ad[]\n/////\n////\ninclude::e.ad[]\n";
        assert_eq!(includes_in(source, ""), ["e.ad[]"]);
    }

    #[test]
    fn a_new_text_never_replaces_an_edit() {
        let open = Composition::new("guide.adoc".into());
        let file = |source: &str, revision: Option<&str>| File {
            original: "Old.".into(),
            source: source.into(),
            revision: revision.map(str::to_owned),
            undo: Vec::new(),
            redo: Vec::new(),
            attributes: HashMap::new(),
        };
        let refresh = |file: File| {
            open.state.lock().unwrap().files.insert("parts/a.ad".into(), file);
            let done = open.refresh_saved("parts/a.ad", "one", "two", "New.");
            let state = open.state.lock().unwrap();
            let file = &state.files["parts/a.ad"];
            (done, file.source.clone(), file.original.clone(), file.revision.clone())
        };
        let is = |done, source: &str, original: &str, revision: Option<&str>| {
            (done, source.to_owned(), original.to_owned(), revision.map(str::to_owned))
        };
        assert_eq!(refresh(file("Old.", Some("one"))), is(Refreshed::Taken, "New.", "New.", Some("two")));
        assert_eq!(refresh(file("Typed.", Some("one"))), is(Refreshed::Kept, "Typed.", "Old.", Some("one")));
        // Another text than the one that was replaced.
        assert_eq!(refresh(file("Old.", Some("zero"))), is(Refreshed::Kept, "Old.", "Old.", Some("zero")));
        assert_eq!(refresh(file("Old.", Some("two"))), is(Refreshed::Same, "Old.", "Old.", Some("two")));
        // One that can only be read.
        assert_eq!(refresh(file("Old.", None)), is(Refreshed::Taken, "New.", "New.", None));
        assert_eq!(open.refresh_saved("other.ad", "one", "two", "New."), Refreshed::NotLoaded);
    }

    #[test]
    fn a_copy_with_other_files_leaves_the_open_document_alone() {
        let source = "= Guide\n\ninclude::parts/a.txt[]\n";
        let open = Composition::new("guide.ad".into());
        {
            let text = "\u{feff}First.\r\n\r\nLast.\r\n";
            let mut state = open.state.lock().unwrap();
            state.root_source = source.into();
            state
                .paths
                .insert("parts/a.txt".into(), "parts/a.txt".into());
            state.files.insert(
                "parts/a.txt".into(),
                File {
                    original: text.into(),
                    source: text.into(),
                    revision: Some("before".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let page = crate::render::render_project(source, true, Some(&open));
        let last = page.owned.iter().find(|line| line.line == 3).unwrap();
        open.replace(last, "The end.").unwrap();
        let (files, saves) = (open.files(), open.pending_saves());
        assert_eq!(files["parts/a.txt"], "First.\n\nThe end.\n");

        let other = source.replace("Guide", "Other");
        let copy = open.with_files(&BTreeMap::from([
            ("guide.ad".into(), other.clone()),
            ("parts/a.txt".into(), "First.\n\nMore.\n".into()),
            ("parts/unknown.txt".into(), "Never loaded.\n".into()),
        ]));
        let page = crate::render::render_compared(&other, Some(&copy), &Default::default());
        assert!(page.html.contains("Other") && page.html.contains("More."));
        assert!(!copy.is_incomplete());
        assert_eq!(copy.documents(), ["guide.ad", "parts/a.txt"]);
        // The text keeps the line ends of the file.
        assert_eq!(
            copy.state.lock().unwrap().files["parts/a.txt"].source,
            "\u{feff}First.\r\n\r\nMore.\r\n"
        );
        assert!(copy.pending_saves().is_empty());

        assert_eq!(open.files(), files);
        assert_eq!(open.pending_saves(), saves);
        let state = open.state.lock().unwrap();
        assert_eq!(state.root_source, source);
        assert_eq!(state.files["parts/a.txt"].undo.len(), 1);
        assert!(state.files["parts/a.txt"].redo.is_empty());
    }

    #[test]
    fn a_single_modern_heading_rename_keeps_the_certified_generated_destination() {
        let master = "= Manual\n\ninclude::valve.adoc[]\n\nSee <<_calibration_check,the calibration check>>.\n";
        let repeated = format!("{master}\ninclude::valve.adoc[]\n");
        let source =
            "== Calibration check  ==  \r\n\r\nCheck the gauge.\r\n\r\n== Daily checks\r\n";
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("valve.adoc".into(), "valve.adoc".into());
            state.files.insert(
                "valve.adoc".into(),
                File {
                    original: source.into(),
                    source: source.into(),
                    revision: Some("valve-revision".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
            state
                .heading_proofs
                .entry("valve.adoc".into())
                .or_default()
                .destinations
                .push((
                    source.into(),
                    vec![legacy_title::PublishedHeading {
                        line: 1,
                        source: "== Calibration check  ==  ".into(),
                        id: "_calibration_check".into(),
                    }],
                ));
        }
        let unlinked = repeated.replace("See <<_calibration_check,the calibration check>>.", "");
        let preview = crate::render::render_project(&unlinked, true, Some(&workspace));
        let copies: Vec<_> = preview
            .owned
            .iter()
            .filter(|l| l.target == Target::Heading && l.line == 1)
            .collect();
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().all(|l| l.implicit_heading_id.is_none()));
        workspace.replace(copies[1], "Valve check").unwrap();
        assert_eq!(workspace.text(copies[0]).as_deref(), Some("Valve check"));
        assert!(!workspace.pending_saves()[0].2.contains("[["));
        workspace.travel_owner("valve.adoc", true, None).unwrap();
        let preview = crate::render::render_project(&repeated, true, Some(&workspace));
        assert!(
            !preview
                .owned
                .iter()
                .any(|line| line.target == Target::Heading)
        );
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let heading = preview
            .owned
            .iter()
            .find(|line| line.target == Target::Heading)
            .unwrap();
        assert_eq!(
            heading.implicit_heading_id.as_deref(),
            Some("_calibration_check")
        );
        workspace.replace(heading, "Calibration check ").unwrap();
        assert!(workspace.pending_saves().is_empty());
        workspace.replace(heading, "Valve check").unwrap();
        workspace.replace(heading, "Valve check complete").unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            source.replace(
                "Calibration check",
                "Valve check complete [[_calibration_check]]"
            )
        );
        let preview = crate::render::render_project(master, true, Some(&workspace));
        assert!(preview.html.contains("id=\"_calibration_check\""));
        assert!(preview.html.contains("href=\"#_calibration_check\""));
        let renamed = preview
            .owned
            .iter()
            .find(|line| line.target == Target::Heading)
            .unwrap();
        assert_eq!(
            workspace.text(renamed).as_deref(),
            Some("Valve check complete")
        );
        workspace.travel_structure(renamed, true).unwrap();
        assert!(workspace.pending_saves().is_empty());
    }

    #[test]
    fn a_single_legacy_heading_rename_keeps_the_certified_generated_destination() {
        let master = "= Manual\n\ninclude::valve.adoc[]\n\nSee <<_calibration_check,the calibration check>>.\n";
        let repeated = format!("{master}\ninclude::valve.adoc[]\n");
        let source = "Calibration check  \r\n-----------------\t\r\n\r\nCheck the gauge.\r\n";
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("valve.adoc".into(), "valve.adoc".into());
            state.files.insert(
                "valve.adoc".into(),
                File {
                    original: source.into(),
                    source: source.into(),
                    revision: Some("valve-revision".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
            state
                .heading_proofs
                .entry("valve.adoc".into())
                .or_default()
                .certified
                .push((
                    source.into(),
                    legacy_title::Conversion {
                        headings: vec![legacy_title::Heading {
                            line: 1,
                            level: 1,
                            text: "Calibration check  ".into(),
                            underline: "-----------------\t".into(),
                            document_title: false,
                            id: Some("_calibration_check".into()),
                        }],
                    },
                ));
        }
        for (selection, editable) in [
            ("1..3", true),
            ("1;2", true),
            ("1", false),
            ("2..-1", false),
        ] {
            let root = master.replace("valve.adoc[]", &format!("valve.adoc[lines={selection}]"));
            let preview = crate::render::render_project(&root, true, Some(&workspace));
            assert_eq!(
                preview
                    .owned
                    .iter()
                    .any(|line| line.target == Target::LegacyHeading),
                editable,
                "selection {selection}"
            );
        }
        let unlinked = repeated.replace("See <<_calibration_check,the calibration check>>.", "");
        let preview = crate::render::render_project(&unlinked, true, Some(&workspace));
        let copies: Vec<_> = preview
            .owned
            .iter()
            .filter(|l| l.target == Target::LegacyHeading && l.line == 1)
            .collect();
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().all(|l| l.implicit_heading_id.is_none()));
        workspace.replace(copies[1], "Valve check").unwrap();
        assert_eq!(workspace.text(copies[0]).as_deref(), Some("Valve check"));
        assert!(!workspace.pending_saves()[0].2.contains("[["));
        workspace.travel_owner("valve.adoc", true, None).unwrap();
        let preview = crate::render::render_project(&repeated, true, Some(&workspace));
        assert!(
            !preview
                .owned
                .iter()
                .any(|line| line.target == Target::LegacyHeading)
        );
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let heading = preview
            .owned
            .iter()
            .find(|line| line.target == Target::LegacyHeading)
            .unwrap();
        assert_eq!(
            heading.implicit_heading_id.as_deref(),
            Some("_calibration_check")
        );
        workspace.replace(heading, "Calibration check ").unwrap();
        assert!(workspace.pending_saves().is_empty());
        workspace.replace(heading, "Valve check").unwrap();
        let replacement = "Valve check [[_calibration_check]]";
        let expected = format!(
            "{replacement}  \r\n{}\t\r\n\r\nCheck the gauge.\r\n",
            "-".repeat(replacement.len())
        );
        assert_eq!(workspace.pending_saves()[0].2, expected);
        let preview = crate::render::render_project(master, true, Some(&workspace));
        assert!(preview.html.contains("id=\"_calibration_check\""));
        assert!(preview.html.contains("href=\"#_calibration_check\""));
        let renamed = preview
            .owned
            .iter()
            .find(|line| line.target == Target::LegacyHeading)
            .unwrap();
        assert_eq!(workspace.text(renamed).as_deref(), Some("Valve check"));
        assert!(renamed.implicit_heading_id.is_none());
        workspace.travel_structure(renamed, true).unwrap();
        assert!(workspace.pending_saves().is_empty());
    }

    #[test]
    fn edits_a_certified_legacy_heading_in_its_tagged_owner_and_restores_history() {
        let master =
            "= Manual\n\n== Maintenance\n\ninclude::valve.adoc[tag=published,leveloffset=+1]\n";
        let source = "// tag::published[]\r\n[[calibration]]\r\nCalibration check  \r\n-----------------\t\r\n\r\nConfirm the first setting.\r\n// end::published[]\r\n";
        let workspace = Composition::new("manual.adoc".into());
        let proof = legacy_title::Conversion {
            headings: vec![legacy_title::Heading {
                line: 3,
                level: 1,
                text: "Calibration check  ".into(),
                underline: "-----------------\t".into(),
                document_title: false,
                id: Some("calibration".into()),
            }],
        };
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("valve.adoc".into(), "valve.adoc".into());
            state.files.insert(
                "valve.adoc".into(),
                File {
                    original: source.into(),
                    source: source.into(),
                    revision: Some("valve-revision".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
            state
                .heading_proofs
                .entry("valve.adoc".into())
                .or_default()
                .certified
                .push((source.into(), proof));
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let heading = preview
            .owned
            .iter()
            .find(|line| line.target == Target::LegacyHeading)
            .unwrap_or_else(|| panic!("{}", preview.html));
        assert_eq!(heading.line, 3);
        assert!(preview.html.contains("id=\"calibration\""));
        assert_eq!(
            workspace.text(heading).as_deref(),
            Some("Calibration check")
        );
        workspace.replace(heading, "Calibration check and").unwrap();
        workspace
            .replace(heading, "Calibration check and alignment")
            .unwrap();
        assert!(workspace.replace(heading, "include::file.adoc[]").is_none());
        let renamed = source.replace(
            "Calibration check  \r\n-----------------\t",
            &format!(
                "Calibration check and alignment  \r\n{}\t",
                "-".repeat("Calibration check and alignment".len())
            ),
        );
        assert_eq!(workspace.pending_saves()[0].2, renamed);
        workspace.travel_structure(heading, true).unwrap();
        assert!(workspace.pending_saves().is_empty());
        workspace.travel_structure(heading, false).unwrap();
        assert_eq!(workspace.pending_saves()[0].2, renamed);
    }

    #[test]
    fn included_section_subtrees_resolve_to_the_complete_owner_ranges() {
        use crate::section_edit::{self, SectionDirection};

        let master = "= Manual\n\nSee <<gauge-reading>>.\n\n== Root lead-in\n\nRetain this lead paragraph.\n\ninclude::valve.adoc[]\n\n== Root closing\n\nRetain this closing paragraph.\n";
        let first = "[[calibration]]\r\n== Calibration\r\n\r\nCalibrate the gauge.\n\n[[gauge-reading]]\r\n=== Gauge reading\r\n\r\nRecord three readings.  ";
        let second = "[#inspection]\n== Inspection\r\n\r\nExamine the seals.  ";
        let gap = "\r\n  \r\n";
        for (nested, generated) in [(false, false), (true, false), (false, true)] {
            let first = if nested {
                first.replace(
                    "[[gauge-reading]]",
                    "include::reading.adoc[]\r\n\r\n[[gauge-reading]]",
                )
            } else if generated {
                first.replace("[[gauge-reading]]\r\n", "")
            } else {
                first.to_owned()
            };
            let original = format!("{first}{gap}{second}\n");
            let workspace = Composition::new("manual.adoc".into());
            {
                let mut state = workspace.state.lock().unwrap();
                for (path, text) in [
                    ("valve.adoc", original.as_str()),
                    ("reading.adoc", "A paragraph in its own file.\n"),
                ] {
                    state.paths.insert(path.into(), path.into());
                    state.files.insert(
                        path.into(),
                        File {
                            original: text.into(),
                            source: text.into(),
                            revision: Some("fixture-revision".into()),
                            undo: Vec::new(),
                            redo: Vec::new(),
                            attributes: HashMap::new(),
                        },
                    );
                }
            }
            let preview = crate::render::render_project(master, true, Some(&workspace));
            let heading = |id| {
                preview
                    .owned
                    .iter()
                    .find(|line| {
                        line.section
                            .as_ref()
                            .is_some_and(|section| section.id == id)
                    })
                    .unwrap_or_else(|| panic!("Missing {id}: {}", preview.html))
            };
            let left = heading("calibration");
            let right = heading("inspection");
            let left_subtree = left.section.as_ref().unwrap();
            assert_eq!(left_subtree.has_generated_destinations, generated);
            let left_range = left_subtree.subtree;
            let right_range = right
                .section
                .as_ref()
                .unwrap()
                .subtree
                .expect("owned inspection");
            if nested {
                assert!(left_range.is_none());
            } else {
                let expected = format!("{second}{gap}{first}\n");
                let left_range = left_range.expect("owned calibration");
                assert_eq!(
                    exact_section_swap(&original, left_range, right_range),
                    Some(expected.clone()),
                );
                assert_eq!(
                    section_edit::move_section(&original, left.line, SectionDirection::Down)
                        .unwrap()
                        .source,
                    expected,
                );
                let (remaining, removed_lines) =
                    exact_section_removal(&original, left_range).unwrap();
                assert_eq!(remaining, format!("{second}\n"));
                assert_eq!(removed_lines, right_range.start - left_range.start);
                assert_eq!(
                    section_edit::delete_section(&original, left.line)
                        .unwrap()
                        .source,
                    remaining
                );
            }
        }
    }

    #[test]
    fn wrapped_paragraph_before_an_include_tag_keeps_its_physical_origin() {
        let master = "= Manual\n\ninclude::valve.adoc[tag=published]\n\ninclude::valve.adoc[tag=published]\n";
        let original = "// tag::published[]\r\n\r\nRefit the cover.  \r\n  \r\nMeasure the *pressure*. +\nRecord the exact reading.  \n// end::published[]\r\n";
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("valve.adoc".into(), "valve.adoc".into());
            state.files.insert(
                "valve.adoc".into(),
                File {
                    original: original.into(),
                    source: original.into(),
                    revision: Some("valve-revision".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let copies: Vec<_> = preview
            .owned
            .iter()
            .filter(|target| target.line == 5)
            .collect();
        assert_eq!(copies.len(), 2, "{}", preview.html);
        assert_eq!(copies[1].line_count, 2);
        workspace
            .replace(
                copies[1],
                "Measure the *regulated pressure*. +\nRecord the exact reading.",
            )
            .unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            original.replace("*pressure*", "*regulated pressure*")
        );
        assert!(visible_paragraph_text("Before.\n// An embedded note.\nAfter.").is_none());
    }

    #[test]
    fn callout_explanations_must_belong_to_the_rendered_listing_occurrence() {
        let master = "= Manual\n\ninclude::valve.adoc[tag=published]\n\ninclude::valve.adoc[tag=published]\n";
        let original = "// tag::published[]\r\n[source,text,role=field]\r\n----\r\nrelease handle <1>\r\nread gauge  \nlock cabinet\r\n----\r\n<1> Release the lock.\r\n\r\nRetain this included paragraph.  \r\n// end::published[]\r\n";
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("valve.adoc".into(), "valve.adoc".into());
            state.files.insert(
                "valve.adoc".into(),
                File {
                    original: original.into(),
                    source: original.into(),
                    revision: Some("valve-revision".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let copies: Vec<_> = preview
            .owned
            .iter()
            .filter(|target| target.target == Target::Verbatim)
            .collect();
        assert_eq!(copies.len(), 2, "{}", preview.html);
        let target = CodeLine {
            block: LineRange { start: 4, end: 6 },
            line: 5,
        };
        for copy in &copies {
            let explanations = copy.callouts.unwrap().explanations;
            assert_eq!(explanations, Some(LineRange { start: 8, end: 8 }));
            let items = callout_edit::read_included(original, target, explanations).unwrap();
            assert_eq!(items[0].explanation, "Release the lock.");
        }
        assert!(callout_edit::read_included(original, target, None).is_err());

        let edit = callout_edit::apply(
            original,
            target,
            callout_edit::Action::Add {
                explanation: "Record the pressure.".into(),
            },
        )
        .unwrap();
        let updated = original
            .replace("read gauge  \n", "read gauge   <2>\n")
            .replace(
                "<1> Release the lock.\r\n",
                "<1> Release the lock.\r\n<2> Record the pressure.\r\n",
            );
        assert_eq!(edit.source, updated);
        let with_excerpt = format!("{master}\ninclude::valve.adoc[lines=10]\n");
        crate::render::render_project(&with_excerpt, true, Some(&workspace));
        assert!(
            workspace
                .edit_callouts(copies[1], original, updated.clone())
                .unwrap_err()
                .contains("by line numbers")
        );
        crate::render::render_project(master, true, Some(&workspace));
        workspace
            .edit_callouts(copies[1], original, updated.clone())
            .unwrap();
        assert_eq!(workspace.pending_saves()[0].2, updated);
        workspace.travel_structure(copies[1], true).unwrap();
        assert!(workspace.pending_saves().is_empty());
    }

    #[test]
    fn comment_excerpt_proof_compares_the_selected_physical_lines() {
        let source = "// Note.\r\n\r\nOmitted.\r\n\r\nVisible.\r\n";
        let shorter = source.replace("// Note.\r\n", "");
        let longer = format!("{source}// After.\r\n");
        assert_eq!(review_excerpt(source, "5").as_deref(), Some("Visible.\n"));
        assert_ne!(review_excerpt(source, "5"), review_excerpt(&shorter, "5"));
        assert_eq!(review_excerpt(source, "5"), review_excerpt(&longer, "5"));
        assert_ne!(
            review_excerpt(source, "5..-1"),
            review_excerpt(&longer, "5..-1")
        );
        assert_eq!(
            review_excerpt(source, "1,5").as_deref(),
            Some("// Note.\nVisible.\n")
        );
    }

    #[test]
    fn edits_only_the_proven_lines_of_a_repeated_verbatim_block() {
        let master = "= Manual\n\ninclude::script.adoc[tag=published]\n\ninclude::script.adoc[tag=published]\n";
        let source = "// tag::published[]\r\n[source,text]\r\n----\r\n  read <gauge>\n  print status\r\n----\r\n// end::published[]\r\n";
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state
                .paths
                .insert("script.adoc".into(), "script.adoc".into());
            state.files.insert(
                "script.adoc".into(),
                File {
                    original: source.into(),
                    source: source.into(),
                    revision: Some("start".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let listings: Vec<_> = preview
            .owned
            .iter()
            .filter(|location| location.target == Target::Verbatim)
            .collect();
        assert_eq!(listings.len(), 2, "{}", preview.html);
        assert!(listings[0].same_source(listings[1]));
        assert!(
            workspace
                .replace(listings[0], "----\n  print status")
                .is_none()
        );
        assert!(workspace.pending_saves().is_empty());
        workspace
            .replace(listings[1], "  read <gauge> safely\n  print status")
            .unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            source.replace("read <gauge>", "read <gauge> safely")
        );
        workspace
            .edit_verbatim_break(
                listings[1],
                "  read <gauge>",
                " safely\n  print status",
                LineEdit::Insert,
            )
            .unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            source.replace("read <gauge>", "read <gauge>\n safely")
        );
        workspace.travel_structure(listings[1], true).unwrap();
        workspace
            .edit_verbatim_break(
                listings[1],
                "  read <gauge> safely\n  print status",
                "",
                LineEdit::Insert,
            )
            .unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            source
                .replace("read <gauge>", "read <gauge> safely")
                .replace("print status\r\n", "print status\r\n\r\n")
        );
    }

    #[test]
    fn toggles_only_the_owned_checkbox_character_and_undo_restores_its_spelling() {
        let master = "= Manual\n\ninclude::tasks.adoc[tag=published]\n\ninclude::tasks.adoc[tag=published]\n";
        let task = "*  [*]  Confirm the switch\r\n  before startup.  \r\n";
        let source = format!(
            "// tag::published[]\r\n[%interactive]\r\n{task}+\r\nKeep the switch record.\r\n// end::published[]\r\n"
        );
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("tasks.adoc".into(), "tasks.adoc".into());
            state.files.insert(
                "tasks.adoc".into(),
                File {
                    original: source.clone(),
                    source: source.clone(),
                    revision: Some("start".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let copies: Vec<_> = preview
            .owned
            .iter()
            .filter(|location| location.task == Some(true))
            .collect();
        assert_eq!(copies.len(), 2, "{}", preview.html);
        assert!(copies[0].same_source(copies[1]));
        let selected = copies[1];
        workspace.set_task(selected, false).unwrap();
        let expected = source.replace("[*]", "[ ]");
        assert_eq!(workspace.pending_saves()[0].2, expected);
        assert!(workspace.set_task(selected, false).is_none());
        workspace.travel_structure(selected, true).unwrap();
        assert!(workspace.pending_saves().is_empty());
        workspace.travel_structure(selected, false).unwrap();
        assert_eq!(workspace.pending_saves()[0].2, expected);

        workspace.travel_structure(selected, true).unwrap();
        workspace
            .replace(selected, "Confirm the switch\n  before startup today.")
            .unwrap();
        workspace
            .replace(selected, "Confirm the switch\n  before every startup.")
            .unwrap();
        let label_changed = source.replace("before startup.", "before every startup.");
        assert_eq!(workspace.pending_saves()[0].2, label_changed);
        workspace.set_task(selected, false).unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            label_changed.replace("[*]", "[ ]")
        );
        workspace.travel_structure(selected, true).unwrap();
        assert_eq!(workspace.pending_saves()[0].2, label_changed);
        workspace.travel_structure(selected, true).unwrap();
        assert!(workspace.pending_saves().is_empty());
        workspace.travel_structure(selected, false).unwrap();
        assert_eq!(workspace.pending_saves()[0].2, label_changed);

        let mut state = workspace.state.lock().unwrap();
        state.files.get_mut("tasks.adoc").unwrap().source = format!("{source}\r\n{task}");
        drop(state);
        let preview = crate::render::render_project(master, true, Some(&workspace));
        assert!(preview.owned.iter().all(|location| location.task.is_none()));
    }

    #[test]
    fn edits_only_the_proven_lines_of_a_repeated_wrapped_item() {
        let master =
            "= Manual\n\ninclude::list.adoc[tag=published]\n\ninclude::list.adoc[tag=published]\n";
        let item = "* Inspect the seal\r\n  after installation.  \r\n";
        let source = format!(
            "// tag::published[]\r\n{item}+\r\nRetain the inspection report.\r\n// end::published[]\r\n"
        );
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("list.adoc".into(), "list.adoc".into());
            state.files.insert(
                "list.adoc".into(),
                File {
                    original: source.clone(),
                    source: source.clone(),
                    revision: Some("start".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let items: Vec<_> = preview
            .owned
            .iter()
            .filter(|location| location.wrapped_list_item())
            .collect();
        assert_eq!(items.len(), 2, "{}", preview.html);
        let first = items[0];
        assert!(first.same_source(items[1]));
        workspace
            .replace(
                first,
                "Inspect the seal\n  after installation. Verify torque.",
            )
            .unwrap();
        let updated = source.replace("after installation.", "after installation. Verify torque.");
        assert_eq!(workspace.pending_saves()[0].2, updated);
        assert!(
            workspace
                .replace(first, "Inspect the seal\n* New item")
                .is_none()
        );
        assert!(workspace.replace(first, "Join the lines").is_none());
        assert_eq!(workspace.pending_saves()[0].2, updated);

        let mut state = workspace.state.lock().unwrap();
        state.files.get_mut("list.adoc").unwrap().source = format!("{source}\r\n{item}");
        drop(state);
        let preview = crate::render::render_project(master, true, Some(&workspace));
        assert!(
            preview
                .owned
                .iter()
                .all(|location| !location.wrapped_list_item())
        );
    }

    #[test]
    fn preserves_explicit_captions_and_keeps_a_repeated_implicit_heading_guarded() {
        let master = "= Manual\n:appendix-caption: Supplement\n\n[[records-first]]\n[appendix]\ninclude::records.adoc[]\n\n[appendix#records-second]\ninclude::records.adoc[]\n\n[appendix]\ninclude::records.adoc[]\n";
        let source = "== *Inspection* records  \r\n";
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.root_source = master.into();
            state.root_attributes = include_header_attributes(master);
            state
                .paths
                .insert("records.adoc".into(), "records.adoc".into());
            state.files.insert(
                "records.adoc".into(),
                File {
                    original: source.into(),
                    source: source.into(),
                    revision: Some("start".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
            state
                .heading_proofs
                .entry("records.adoc".into())
                .or_default()
                .destinations
                .push((
                    source.into(),
                    vec![legacy_title::PublishedHeading {
                        line: 1,
                        source: "== *Inspection* records  ".into(),
                        id: "_inspection_records".into(),
                    }],
                ));
        }
        let preview = crate::render::render_project(master, true, Some(&workspace));
        let captions: Vec<_> = preview
            .owned
            .iter()
            .map(|location| location.heading_caption.as_deref())
            .collect();
        assert_eq!(captions, [Some("Supplement A: "), Some("Supplement B: ")]);
        assert!(preview.html.contains("Supplement C: "));
        workspace
            .replace(&preview.owned[1], "*Inspection* archive")
            .unwrap();
        assert_eq!(
            workspace.pending_saves()[0].2,
            "== *Inspection* archive  \r\n"
        );
    }

    #[test]
    fn edits_one_packed_table_cell_and_rejects_an_ambiguous_filtered_table() {
        let root = "= Manual\n\ninclude::table.adoc[tag=published]\n\ninclude::table.adoc[tag=published]\n";
        let table = "[cols=\"1,1\",options=\"header\"]\r\n|===\r\n|Event |Result\r\n|Key |Label  \r\n|===\r\n";
        let source = format!("// tag::published[]\r\n{table}// end::published[]\r\n");
        let workspace = Composition::new("manual.adoc".into());
        {
            let mut state = workspace.state.lock().unwrap();
            state.paths.insert("table.adoc".into(), "table.adoc".into());
            state.files.insert(
                "table.adoc".into(),
                File {
                    original: source.clone(),
                    source: source.clone(),
                    revision: Some("table-revision".into()),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    attributes: HashMap::new(),
                },
            );
        }
        let preview = crate::render::render_project(root, true, Some(&workspace));
        assert_eq!(preview.owned.len(), 8, "{}", preview.html);
        let first = &preview.owned[3];
        assert_eq!(workspace.text(first).as_deref(), Some("Label"));
        assert!(first.same_source(&preview.owned[7]));
        assert!(!first.same_source(&preview.owned[2]));
        workspace.replace(first, "Label | note").unwrap();
        let expected = source.replace("|Label", "|Label \\| note");
        assert_eq!(workspace.pending_saves()[0].2, expected);

        let mut state = workspace.state.lock().unwrap();
        let file = state.files.get_mut("table.adoc").unwrap();
        file.source = format!("{source}\r\n{table}");
        drop(state);
        let preview = crate::render::render_project(root, true, Some(&workspace));
        assert!(preview.owned.is_empty(), "{}", preview.html);
    }

    #[test]
    fn tagged_and_nested_paragraphs_map_to_their_owning_files() {
        let source = "= Manual\n:topics: ../topics\n\n== Operations\n\ninclude::{topics}/night shift.adoc[tag=procedure,leveloffset=+1]\n\ninclude::{topics}/night shift.adoc[lines=5]\n";
        let first = "// tag::procedure[]\r\n== Night shift\r\n\r\n// Owner note.\r\nFollow the checklist.\r\n\r\ninclude::../common/checklist.adoc[]\r\n\r\n// end::procedure[]\r\n\r\nDo not publish this note.\r\n";
        let second = "Read the label.\n";
        let workspace = Composition::new("chapters/manual.adoc".into());
        let destination = || legacy_title::PublishedHeading {
            line: 2,
            source: "== Night shift".into(),
            id: "_night_shift".into(),
        };
        {
            let mut state = workspace.state.lock().unwrap();
            state.root_source = source.into();
            state.root_attributes = include_header_attributes(source);
            state
                .heading_proofs
                .entry("topics/night shift.adoc".into())
                .or_default()
                .destinations
                .push((first.into(), vec![destination()]));
            for (origin, path, source) in [
                (
                    "../topics/night shift.adoc",
                    "topics/night shift.adoc",
                    first,
                ),
                ("../common/checklist.adoc", "common/checklist.adoc", second),
            ] {
                state.paths.insert(origin.into(), path.into());
                state.files.insert(
                    path.into(),
                    File {
                        original: source.into(),
                        source: source.into(),
                        revision: Some("before".into()),
                        undo: Vec::new(),
                        redo: Vec::new(),
                        attributes: HashMap::new(),
                    },
                );
            }
        }
        let preview = crate::render::render_project(source, true, Some(&workspace));
        assert_eq!(preview.owned.len(), 4, "{}", preview.html);
        assert!(
            !preview.html.contains("Do not publish this note"),
            "{}",
            preview.html
        );
        assert!(
            preview
                .html
                .contains("<h3 id=\"_night_shift\">Night shift</h3>"),
            "{}",
            preview.html
        );
        assert_eq!(preview.owned[0].owner, "topics/night shift.adoc");
        assert_eq!(preview.owned[0].line, 2);
        assert_eq!(preview.owned[1].line, 5);
        assert_eq!(preview.owned[2].owner, "common/checklist.adoc");
        assert_eq!(preview.owned[2].line, 1);
        assert_eq!(preview.owned[3].line, 5);
        let marker = "data-owned-line=";
        assert_eq!(preview.html.matches(marker).count(), 4, "{}", preview.html);
        workspace
            .replace(&preview.owned[1], "Read the checklist.")
            .unwrap();
        assert_eq!(
            workspace.pending_saves(),
            [(
                "topics/night shift.adoc".into(),
                "before".into(),
                first.replace("Follow the checklist.", "Read the checklist.")
            )]
        );

        // A selected slice reports its own numbering. A second identical
        // physical line outside the selected slice makes the edit ambiguous.
        {
            let mut state = workspace.state.lock().unwrap();
            let file = state.files.get_mut("topics/night shift.adoc").unwrap();
            file.source.push_str("\r\nRead the checklist.\r\n");
            let changed = file.source.clone();
            state
                .heading_proofs
                .entry("topics/night shift.adoc".into())
                .or_default()
                .destinations
                .push((changed, vec![destination()]));
        }
        let preview = crate::render::render_project(source, true, Some(&workspace));
        assert_eq!(preview.owned.len(), 2);
        assert_eq!(preview.owned[1].owner, "common/checklist.adoc");
        assert!(preview.html.contains("Read the checklist.</p>"));
    }
}
