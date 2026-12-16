//! Paired source edits for code callouts and their explanations.

use std::{borrow::Cow, collections::BTreeSet, ops::Range};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, IsBlock, ListItemMarker, ListType},
    inlines::{CalloutGuard, InlineNode},
    warnings::WarningType,
};

use crate::{
    clipboard,
    render::{SourceLocations, preview_options},
    section_edit::broken_target,
    source::LineRange,
    verbatim_edit::{CodeLine, listing_content},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CalloutItem {
    pub(crate) number: u32,
    pub(crate) explanation: String,
    pub(crate) lines: Vec<usize>,
    pub(crate) missing_explanation: bool,
}

pub(crate) enum Action {
    Repair {
        explanations: Vec<(u32, String)>,
        markers: Vec<(u32, usize)>,
    },
    Add { explanation: String },
    Edit { number: u32, explanation: String },
    Remove { number: u32 },
    Move { number: u32, direction: Direction },
    Relocate { number: u32 },
    Repeat { number: u32 },
    UnmarkLine { number: u32 },
    Attach { number: u32, block: String },
}

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Earlier,
    Later,
}

pub(crate) struct Edit {
    pub(crate) source: String,
    pub(crate) focus_line: usize,
}

const UNPAIRED: &str =
    "The existing markers and explanations do not form one complete numbered callout list.";
const UNMAPPED: &str =
    "This code listing or its explanations do not map to editable source in this document.";

pub(crate) fn read(source: &str, target: CodeLine) -> Result<Vec<CalloutItem>, String> {
    read_pair(source, target).map(|(items, _)| items)
}

pub(crate) fn read_included(
    source: &str,
    target: CodeLine,
    explanations: Option<LineRange>,
) -> Result<Vec<CalloutItem>, String> {
    let (items, authored) = read_pair(source, target)?;
    if authored != explanations {
        return Err("The explanations are outside this occurrence of the included listing.".into());
    }
    Ok(items)
}

fn read_pair(
    source: &str,
    target: CodeLine,
) -> Result<(Vec<CalloutItem>, Option<LineRange>), String> {
    let parsed = parser_text(source);
    let doc = asciidoc_html5::load_with(&parsed, &preview_options());
    let locations = SourceLocations::new(&doc, source);
    let listing = listing(&doc, &locations, &PhysicalSource::new(source), target)?;
    Ok((listing.items(), listing.list_range))
}

pub(crate) fn apply(source: &str, target: CodeLine, action: Action) -> Result<Edit, String> {
    let options = preview_options();
    let parsed = parser_text(source);
    let before = asciidoc_html5::load_with(&parsed, &options);
    let locations = SourceLocations::new(&before, source);
    let physical = PhysicalSource::new(source);
    let old = listing(&before, &locations, &physical, target)?;
    if old.paired() == matches!(&action, Action::Repair { .. }) {
        return Err("Review the missing markers or explanations before editing these callouts.".into());
    }
    let mut expected = old.expected(&physical);
    let mut patches = Vec::new();
    let mut attached = None;
    match action {
        Action::Repair { explanations, markers } => {
            let mut used = BTreeSet::new();
            let mut marked_lines = BTreeSet::new();
            for (number, line) in markers {
                let index = old.index(number)?;
                if !expected[index].lines.is_empty() || !(target.block.start..=target.block.end).contains(&line) {
                    return Err("Choose a code line for each missing marker.".into());
                }
                let line_end = physical.line_body(line).ok_or(UNMAPPED)?.end;
                let mut marker = new_marker(&old, line, number);
                if !marked_lines.insert(line) && !marker.contains("<!--") {
                    marker = format!(" <{number}>");
                }
                patches.push(Patch::insert(line_end, marker));
                expected[index].lines.push(line);
            }
            let mut explanations = explanations;
            explanations.sort_by_key(|(number, _)| *number);
            let mut tail = Vec::new();
            for (number, text) in explanations {
                let lines = old.lines(number);
                let index = usize::try_from(number).ok().and_then(|n| n.checked_sub(1)).ok_or(UNPAIRED)?;
                if lines.is_empty() || old.index(number).is_ok() || !used.insert(number) || index > expected.len() {
                    return Err(UNPAIRED.into());
                }
                let explanation = write_explanation(&text)?;
                if let Some(next) = old.entries.iter().find(|entry| entry.number > number) {
                    let eol = physical.eol(next.lines.start);
                    let gap = explanation_gap(source, Some(next));
                    let text = explanation.replace('\n', eol);
                    patches.push(Patch::insert(next.body.start, format!("<{number}>{gap}{text}{eol}")));
                } else {
                    tail.push((number, explanation.clone()));
                }
                expected.insert(index, Expected { explanation, lines });
            }
            if !tail.is_empty() {
                patches.push(append_explanations(&old, &physical, &tail)?);
            }
        }
        Action::Attach { number, block } => {
            let index = old.index(number)?;
            let list = old.list_range.ok_or(UNPAIRED)?;
            attached = Some(crate::list_edit::insert_in_callout(
                source,
                list.start,
                index,
                old.entries.len(),
                &block,
            )?);
        }
        Action::Add { explanation } => {
            let explanation = write_explanation(&explanation)?;
            let number = u32::try_from(expected.len())
                .ok()
                .and_then(|len| len.checked_add(1))
                .ok_or("This listing has too many callouts.")?;
            let line = physical.line_body(target.line).ok_or(UNMAPPED)?;
            let marker = new_marker(&old, target.line, number);
            patches.push(Patch::insert(line.end, marker));
            patches.push(append_explanations(&old, &physical, &[(number, explanation.clone())])?);
            expected.push(Expected {
                explanation,
                lines: vec![target.line],
            });
        }
        Action::Edit {
            number,
            explanation,
        } => {
            let index = old.index(number)?;
            let entry = &old.entries[index];
            if explanation.trim() == entry.explanation {
                return Ok(Edit {
                    source: source.into(),
                    focus_line: target.block.start,
                });
            }
            let eol = physical.eol(physical.line_of(entry.lead.start));
            let body = edit_explanation(
                &source[entry.lead.clone()],
                &entry.explanation,
                &explanation,
                eol,
            )?;
            patches.push(Patch {
                range: entry.lead.clone(),
                text: body.clone(),
            });
            expected[index].explanation = body.replace("\r\n", "\n");
        }
        Action::Remove { number } => {
            let index = old.index(number)?;
            expected.remove(index);
            let range = if old.entries.len() == 1 {
                physical
                    .full_lines(old.list_range.ok_or(UNMAPPED)?)
                    .ok_or(UNMAPPED)?
            } else {
                let entry = &old.entries[index];
                physical.full_lines(entry.lines).ok_or(UNMAPPED)?
            };
            patches.push(Patch {
                range,
                text: String::new(),
            });
            renumber_code(&old, &physical, &mut patches, |marker| {
                let old = marker.number;
                (old != number).then(|| if old > number { old - 1 } else { old })
            })?;
            for entry in &old.entries[index + 1..] {
                if let Some(patch) = entry.marker.renumber(entry.number - 1, source) {
                    patches.push(patch);
                }
            }
        }
        Action::Move { number, direction } => {
            let index = old.index(number)?;
            let next = match direction {
                Direction::Earlier => index.checked_sub(1),
                Direction::Later => (index + 1 < old.entries.len()).then_some(index + 1),
            }
            .ok_or("There is no other callout in that direction.")?;
            let left = index.min(next);
            let right = index.max(next);
            let a = &old.entries[left];
            let b = &old.entries[right];
            let gap = source
                .get(a.body.end..b.body.start)
                .filter(|gap| gap.trim().is_empty())
                .ok_or("There is authored material between these explanations.")?;
            if a.has_document_attributes || b.has_document_attributes {
                return Err("Moving these explanations would change where a document attribute takes effect.".into());
            }
            let swapped = format!(
                "{}{gap}{}",
                b.with_number(a.number, source),
                a.with_number(b.number, source)
            );
            patches.push(Patch {
                range: a.body.start..b.body.end,
                text: swapped,
            });
            renumber_code(&old, &physical, &mut patches, |marker| {
                let old = marker.number;
                Some(if old == a.number {
                    b.number
                } else if old == b.number {
                    a.number
                } else {
                    old
                })
            })?;
            expected.swap(left, right);
        }
        Action::Relocate { number } => {
            let index = old.index(number)?;
            let mut matching = old.markers.iter().filter(|marker| marker.number == number);
            let prior = matching
                .next()
                .filter(|_| matching.next().is_none())
                .ok_or(
                    "This callout has multiple code markers. Its individual location is ambiguous.",
                )?;
            if prior.line == target.line {
                return Ok(Edit {
                    source: source.into(),
                    focus_line: target.block.start,
                });
            }
            renumber_code(&old, &physical, &mut patches, |marker| {
                (marker.number != number).then_some(marker.number)
            })?;
            let destination = physical.line_body(target.line).ok_or(UNMAPPED)?;
            patches.push(Patch::insert(
                destination.end,
                new_marker(&old, target.line, number),
            ));
            expected[index].lines = vec![target.line];
        }
        Action::Repeat { number } => {
            let entry = &mut expected[old.index(number)?];
            let index = entry
                .lines
                .binary_search(&target.line)
                .err()
                .ok_or("This line already has the selected marker.")?;
            let line = physical.line_body(target.line).ok_or(UNMAPPED)?;
            patches.push(Patch::insert(
                line.end,
                new_marker(&old, target.line, number),
            ));
            entry.lines.insert(index, target.line);
        }
        Action::UnmarkLine { number } => {
            let entry = &mut expected[old.index(number)?];
            if entry.lines.len() < 2 {
                return Err(
                    "Use Remove callout to delete the last marker and its explanation.".into(),
                );
            }
            let index = entry
                .lines
                .binary_search(&target.line)
                .map_err(|_| "This line does not have the selected marker.")?;
            entry.lines.remove(index);
            renumber_code(&old, &physical, &mut patches, |marker| {
                (marker.number != number || marker.line != target.line).then_some(marker.number)
            })?;
        }
    }

    let updated = match attached {
        Some(source) => source,
        None => splice(source, patches)?,
    };
    let parsed_updated = parser_text(&updated);
    let after = asciidoc_html5::load_with(&parsed_updated, &options);
    let updated_locations = SourceLocations::new(&after, &updated);
    let updated_physical = PhysicalSource::new(&updated);
    let new = listing(&after, &updated_locations, &updated_physical, target)?;
    if !new.paired()
        || expected != new.expected(&updated_physical)
        || outline(&before, &old) != outline(&after, &new)
        || callout_warnings(&after) > callout_warnings(&before)
    {
        return Err(
            "The marker and its explanation could not be changed without affecting nearby content."
                .into(),
        );
    }
    let before_html = asciidoc_html5::convert_document_with(&before, &options);
    let after_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &before_html, &after_html) {
        return Err(format!("This change would break the link to “{id}”."));
    }
    Ok(Edit {
        source: updated,
        focus_line: target.block.start,
    })
}

fn parser_text(source: &str) -> Cow<'_, str> {
    // The Rust inline parser treats a CR after an earlier callout as code.
    // PhysicalSource maps the LF spans back onto the original bytes for edits.
    if source.contains("\r\n") {
        Cow::Owned(source.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(source)
    }
}

struct Listing<'a> {
    block: &'a Block<'a>,
    whole: LineRange,
    list: Option<&'a Block<'a>>,
    list_range: Option<LineRange>,
    markers: Vec<Marker>,
    entries: Vec<Entry>,
}

impl Listing<'_> {
    fn numbers(&self) -> BTreeSet<u32> {
        self.markers.iter().map(|marker| marker.number)
            .chain(self.entries.iter().map(|entry| entry.number))
            .collect()
    }

    fn paired(&self) -> bool {
        self.markers.iter().map(|marker| marker.number).collect::<BTreeSet<_>>()
            .into_iter().eq(self.entries.iter().map(|entry| entry.number))
    }

    fn index(&self, number: u32) -> Result<usize, String> {
        self.entries
            .iter()
            .position(|entry| entry.number == number)
            .ok_or_else(|| "This callout has changed. Open the list again.".into())
    }

    fn items(&self) -> Vec<CalloutItem> {
        self.numbers()
            .into_iter()
            .map(|number| {
                let entry = self.entries.iter().find(|entry| entry.number == number);
                CalloutItem {
                    number,
                    explanation: entry.map(|entry| entry.explanation.clone()).unwrap_or_default(),
                    lines: self.lines(number),
                    missing_explanation: entry.is_none(),
                }
            })
            .collect()
    }

    fn expected(&self, source: &PhysicalSource<'_>) -> Vec<Expected> {
        self.entries
            .iter()
            .map(|entry| Expected {
                explanation: source.text[entry.lead.clone()].replace("\r\n", "\n"),
                lines: self.lines(entry.number),
            })
            .collect()
    }

    fn lines(&self, number: u32) -> Vec<usize> {
        self.markers
            .iter()
            .filter(|marker| marker.number == number)
            .map(|marker| marker.line)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Expected {
    explanation: String,
    lines: Vec<usize>,
}

struct Marker {
    raw: Range<usize>,
    digits: Range<usize>,
    number: u32,
    line: usize,
    automatic: bool,
    guard: Guard,
}

enum Guard {
    Bare,
    Comment(String),
    Xml,
}

impl Marker {
    fn renumber(&self, number: u32, source: &str) -> Option<Patch> {
        if self.automatic {
            return None;
        }
        self.replace_digits(number, source)
    }

    fn replace_digits(&self, number: u32, source: &str) -> Option<Patch> {
        let digits = &source[self.digits.clone()];
        if !self.automatic && self.number == number {
            return None;
        }
        Some(Patch {
            range: self.digits.clone(),
            text: format!("{number:0width$}", width = digits.len()),
        })
    }
}

struct Entry {
    number: u32,
    explanation: String,
    marker: Marker,
    lead: Range<usize>,
    lines: LineRange,
    body: Range<usize>,
    has_document_attributes: bool,
}

impl Entry {
    fn with_number(&self, number: u32, source: &str) -> String {
        let Some(patch) = self.marker.renumber(number, source) else {
            return source[self.body.clone()].into();
        };
        format!(
            "{}{}{}",
            &source[self.body.start..patch.range.start],
            patch.text,
            &source[patch.range.end..self.body.end]
        )
    }
}

fn listing<'a>(
    doc: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    source: &PhysicalSource<'_>,
    target: CodeLine,
) -> Result<Listing<'a>, String> {
    let mut matches = Vec::new();
    find_listing(doc.child_blocks(), locations, target.block, &mut matches);
    let [(block, next)] = matches.as_slice() else {
        return Err(UNMAPPED.into());
    };
    let block = *block;
    let whole = locations.range(block.span()).ok_or(UNMAPPED)?;
    if !(target.block.start..=target.block.end).contains(&target.line) {
        return Err(UNMAPPED.into());
    }
    let mut markers = Vec::new();
    for node in block.inlines().unwrap_or_default() {
        let InlineNode::Callout(callout) = node else {
            continue;
        };
        let number = callout
            .number
            .parse::<u32>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or(UNPAIRED)?;
        let guard = match &callout.guard {
            CalloutGuard::Xml => Guard::Xml,
            CalloutGuard::LineComment(prefix) if !prefix.is_empty() => {
                Guard::Comment(prefix.to_string())
            }
            _ => Guard::Bare,
        };
        markers.push(marker(callout.span(), number, guard, locations, source)?);
    }

    let list = next
        .filter(|block| matches!(block, Block::List(list) if list.type_() == ListType::Callout));
    let mut entries = Vec::new();
    let mut list_range = None;
    if let Some(list) = list {
        let range = locations.range(list.span()).ok_or(UNMAPPED)?;
        let gap_start = source.line_body(whole.end).ok_or(UNMAPPED)?.end;
        let gap_end = source.line_body(range.start).ok_or(UNMAPPED)?.start;
        if !source
            .text
            .get(gap_start..gap_end)
            .is_some_and(|gap| gap.trim().is_empty())
        {
            return Err(UNMAPPED.into());
        }
        list_range = Some(range);
        for (index, item) in list.child_blocks().enumerate() {
            let number = u32::try_from(index + 1).map_err(|_| UNPAIRED)?;
            let Block::ListItem(model) = item else {
                return Err(UNPAIRED.into());
            };
            let ListItemMarker::Callout(span) = model.list_item_marker() else {
                return Err(UNPAIRED.into());
            };
            let mut marker = marker(span, number, Guard::Bare, locations, source)?;
            let number = if marker.automatic {
                number
            } else {
                source.text[marker.digits.clone()].parse::<u32>().map_err(|_| UNPAIRED)?
            };
            if number == 0 || entries.last().is_some_and(|entry: &Entry| entry.number >= number) {
                return Err(UNPAIRED.into());
            }
            marker.number = number;
            let Some(Block::Simple(paragraph)) = item.child_blocks().next() else {
                return Err(UNMAPPED.into());
            };
            let lead = source
                .span_bytes(paragraph.content().original(), locations)
                .ok_or(UNMAPPED)?;
            let lines = locations.range(item.span()).ok_or(UNMAPPED)?;
            let body = source.line_body(lines.start).ok_or(UNMAPPED)?.start
                ..source.line_body(lines.end).ok_or(UNMAPPED)?.end;
            if !body.contains(&marker.raw.start)
                || marker.raw.end > lead.start
                || lead.end > body.end
            {
                return Err(UNMAPPED.into());
            }
            entries.push(Entry {
                number,
                explanation: plain_explanation(paragraph.content().rendered_html()),
                marker,
                lead,
                lines,
                body,
                has_document_attributes: item
                    .descendant_blocks()
                    .any(|child| matches!(child, Block::DocumentAttribute(_))),
            });
        }
    }
    let listing = Listing {
        block,
        whole,
        list,
        list_range,
        markers,
        entries,
    };
    // A gap can be recovered when either the marker or its explanation
    // exists. Never invent a pair that appears on neither side.
    if listing.numbers().into_iter().enumerate().any(|(index, number)| number as usize != index + 1) {
        return Err(UNPAIRED.into());
    }
    Ok(listing)
}

fn find_listing<'a>(
    children: impl Iterator<Item = &'a Block<'a>>,
    locations: &SourceLocations<'_>,
    target: LineRange,
    matches: &mut Vec<(&'a Block<'a>, Option<&'a Block<'a>>)>,
) {
    let children: Vec<_> = children.collect();
    for (index, &block) in children.iter().enumerate() {
        if listing_content(block).and_then(|content| locations.range(content.original()))
            == Some(target)
        {
            matches.push((block, children.get(index + 1).copied()));
        }
        find_listing(block.child_blocks(), locations, target, matches);
    }
}

fn marker(
    span: Span<'_>,
    number: u32,
    guard: Guard,
    locations: &SourceLocations<'_>,
    source: &PhysicalSource<'_>,
) -> Result<Marker, String> {
    let raw = source.span_bytes(span, locations).ok_or(UNMAPPED)?;
    let line = source.line_of(raw.start);
    let text = &source.text[raw.clone()];
    let digits = if let Some(open) = text.rfind("<!--") {
        open + 4..text.len().checked_sub(3).ok_or(UNMAPPED)?
    } else {
        text.rfind('<').ok_or(UNMAPPED)? + 1..text.len().checked_sub(1).ok_or(UNMAPPED)?
    };
    let value = text.get(digits.clone()).ok_or(UNMAPPED)?;
    if value != "." && !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(UNMAPPED.into());
    }
    Ok(Marker {
        digits: raw.start + digits.start..raw.start + digits.end,
        raw,
        line,
        number,
        automatic: value == ".",
        guard,
    })
}

fn new_marker(listing: &Listing<'_>, line: usize, number: u32) -> String {
    // Existing trailing callouts already supply the line's comment guard.
    if let Some(marker) = listing
        .markers
        .iter()
        .rev()
        .find(|marker| marker.line == line)
    {
        return match marker.guard {
            Guard::Xml => format!(" <!--{number}-->"),
            _ => format!(" <{number}>"),
        };
    }
    if let Some(guard) = listing
        .block
        .attrlist()
        .and_then(|attrs| attrs.named_attribute("line-comment"))
        .map(|attr| attr.value())
        .filter(|guard| !guard.is_empty() && !guard.contains(['\n', '\r']))
    {
        return format!(" {guard} <{number}>");
    }
    let template = listing
        .markers
        .iter()
        .find(|marker| marker.number == number)
        .or_else(|| listing.markers.first());
    match template.map(|marker| &marker.guard) {
        Some(Guard::Comment(guard)) => format!(" {guard}<{number}>"),
        Some(Guard::Xml) => format!(" <!--{number}-->"),
        _ => format!(" <{number}>"),
    }
}

fn renumber_code(
    listing: &Listing<'_>,
    source: &PhysicalSource<'_>,
    patches: &mut Vec<Patch>,
    map: impl Fn(&Marker) -> Option<u32>,
) -> Result<(), String> {
    let mut autos = 0;
    for (index, marker) in listing.markers.iter().enumerate() {
        let Some(number) = map(marker) else {
            // A comment prefix can guard multiple markers. Keep it with the
            // first surviving bare marker on this line.
            if let Guard::Comment(prefix) = &marker.guard
                && let Some(next) = listing.markers[index + 1..]
                    .iter()
                    .take_while(|next| next.line == marker.line)
                    .find(|next| map(next).is_some())
                && matches!(next.guard, Guard::Bare)
            {
                let start = marker.raw.start + prefix.len();
                let separator = usize::from(
                    std::ptr::eq(next, &listing.markers[index + 1])
                        && source.text[marker.raw.end..next.raw.start].starts_with(' '),
                );
                patches.push(Patch {
                    range: start..marker.raw.end + separator,
                    text: String::new(),
                });
                continue;
            }
            let line = source.line_body(marker.line).ok_or(UNMAPPED)?;
            let prefix = &source.text[line.start..marker.raw.start];
            let separator = usize::from(prefix.ends_with(' ') && !prefix.trim().is_empty());
            patches.push(Patch {
                range: marker.raw.start - separator..marker.raw.end,
                text: String::new(),
            });
            continue;
        };
        if marker.automatic && number == autos + 1 {
            autos += 1;
        } else if let Some(patch) = marker.replace_digits(number, source.text) {
            patches.push(patch);
        }
    }
    Ok(())
}

fn explanation_gap<'a>(source: &'a str, entry: Option<&Entry>) -> &'a str {
    entry
        .and_then(|entry| source.get(entry.marker.raw.end..entry.lead.start))
        .filter(|gap| !gap.is_empty() && gap.bytes().all(|byte| matches!(byte, b' ' | b'\t')))
        .unwrap_or(" ")
}

fn append_explanations(
    listing: &Listing<'_>,
    source: &PhysicalSource<'_>,
    explanations: &[(u32, String)],
) -> Result<Patch, String> {
    let tail = listing.list_range.map_or(listing.whole.end, |range| range.end);
    let line_end = source.line_body(tail).ok_or(UNMAPPED)?.end;
    let eol = source.eol(tail);
    let gap = explanation_gap(source.text, listing.entries.last());
    let mut text = String::new();
    if listing.list.is_none() && matches!(listing.block, Block::Simple(_)) {
        text.push_str(eol);
    }
    for (number, explanation) in explanations {
        let body = explanation.replace('\n', eol);
        text.push_str(&format!("{eol}<{number}>{gap}{body}"));
    }
    if source.line_body(tail + 1).is_some_and(|range| !source.text[range].trim().is_empty()) {
        text.push_str(eol);
    }
    Ok(Patch::insert(line_end, text))
}

fn write_explanation(text: &str) -> Result<String, String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = normalized.trim();
    if text.is_empty() {
        return Err("Enter a callout explanation.".into());
    }
    if text.lines().any(|line| line.trim().is_empty()) {
        return Err("Use a single line break between lines of the same explanation.".into());
    }
    Ok(clipboard::plain_blocks(text))
}

/// When the writer changes one line of a hard-broken explanation, keep
/// the other lines and their inline markup as well as the authored breaks.
fn edit_explanation(raw: &str, shown: &str, text: &str, eol: &str) -> Result<String, String> {
    let encoded = write_explanation(text)?;
    let old = raw.split_inclusive('\n').collect::<Vec<_>>();
    if old.len() <= 1
        || shown.lines().count() != old.len()
        || encoded.lines().count() != old.len()
        || text.trim().lines().count() != old.len()
    {
        return Ok(encoded.replace('\n', eol));
    }
    let mut result = String::new();
    for (index, ((previous, next), written)) in shown
        .lines()
        .zip(text.trim().lines())
        .zip(encoded.lines())
        .enumerate()
    {
        let line = old[index];
        if previous == next {
            result.push_str(line);
            continue;
        }
        let (body, ending) = if index + 1 == old.len() {
            (line, "")
        } else {
            let Some((body, _)) = line.trim_end_matches(['\r', '\n']).rsplit_once(" +") else {
                return Ok(encoded.replace('\n', eol));
            };
            (body, &line[body.len()..])
        };
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return Ok(encoded.replace('\n', eol));
        }
        result.push_str(&body[..body.len() - body.trim_start().len()]);
        result.push_str(if ending.is_empty() {
            written
        } else {
            written.strip_suffix(" +").unwrap_or(written)
        });
        result.push_str(&body[body.trim_end().len()..]);
        result.push_str(ending);
    }
    Ok(result)
}

fn plain_explanation(html: &str) -> String {
    html.split("<br>")
        .map(plain_explanation_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn plain_explanation_line(html: &str) -> String {
    let mut text = String::new();
    let mut chars = html.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '<' => {
                for ch in chars.by_ref() {
                    if ch == '>' {
                        break;
                    }
                }
            }
            '&' => {
                let mut entity = String::new();
                while chars
                    .peek()
                    .is_some_and(|ch| ch.is_ascii_alphanumeric() || *ch == '#')
                {
                    entity.push(chars.next().expect("peeked character"));
                }
                if chars.peek() == Some(&';') {
                    chars.next();
                    let decoded = match entity.as_str() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        "nbsp" => Some(' '),
                        value if value.starts_with("#x") => u32::from_str_radix(&value[2..], 16)
                            .ok()
                            .and_then(char::from_u32),
                        value if value.starts_with('#') => {
                            value[1..].parse().ok().and_then(char::from_u32)
                        }
                        _ => None,
                    };
                    if let Some(ch) = decoded {
                        text.push(ch);
                    } else {
                        text.push('&');
                        text.push_str(&entity);
                        text.push(';');
                    }
                } else {
                    text.push('&');
                    text.push_str(&entity);
                }
            }
            ch => text.push(ch),
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn callout_warnings(doc: &Document<'_>) -> usize {
    doc.warnings()
        .filter(|warning| {
            matches!(
                warning.warning,
                WarningType::CalloutListItemOutOfSequence(_, _) | WarningType::NoCalloutFound(_)
            )
        })
        .count()
}

fn outline(doc: &Document<'_>, listing: &Listing<'_>) -> Vec<(usize, String, String, String)> {
    fn collect<'a>(
        children: impl Iterator<Item = &'a Block<'a>>,
        listing: &Listing<'_>,
        depth: usize,
        out: &mut Vec<(usize, String, String, String)>,
    ) {
        for block in children {
            if listing.list.is_some_and(|list| std::ptr::eq(list, block)) {
                continue;
            }
            if matches!(block, Block::Preamble(_)) {
                collect(block.child_blocks(), listing, depth, out);
                continue;
            }
            let text =
                if !std::ptr::eq(listing.block, block) && block.child_blocks().next().is_none() {
                    block.span().data().trim_end()
                } else {
                    ""
                };
            out.push((
                depth,
                block.resolved_context().to_string(),
                block.id().unwrap_or_default().into(),
                text.into(),
            ));
            collect(block.child_blocks(), listing, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    collect(doc.child_blocks(), listing, 0, &mut out);
    out
}

struct PhysicalSource<'a> {
    text: &'a str,
    lines: Vec<usize>,
}

impl<'a> PhysicalSource<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            lines: std::iter::once(0)
                .chain(text.match_indices('\n').map(|(index, _)| index + 1))
                .collect(),
        }
    }

    fn line_body(&self, line: usize) -> Option<Range<usize>> {
        let full = self.full_lines(LineRange::single(line))?;
        let text = &self.text[full.clone()];
        let ending = text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(text);
        Some(full.start..full.start + ending.len())
    }

    fn full_lines(&self, lines: LineRange) -> Option<Range<usize>> {
        let start = *self.lines.get(lines.start.checked_sub(1)?)?;
        let end = self
            .lines
            .get(lines.end)
            .copied()
            .unwrap_or(self.text.len());
        (start <= end).then_some(start..end)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.lines.partition_point(|&start| start <= offset)
    }

    fn eol(&self, line: usize) -> &str {
        let ending = |line| {
            let range = self.full_lines(LineRange::single(line))?;
            let text = &self.text[range];
            if text.ends_with("\r\n") {
                Some("\r\n")
            } else {
                text.ends_with('\n').then_some("\n")
            }
        };
        ending(line)
            .or_else(|| ending(line.saturating_sub(1)))
            .unwrap_or("\n")
    }

    fn span_bytes(&self, span: Span<'_>, locations: &SourceLocations<'_>) -> Option<Range<usize>> {
        let lines = locations.range(span)?;
        let line = self.line_body(lines.start)?;
        let column = span.col().checked_sub(1)?;
        let start = self.text[line.clone()]
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(line.len()))
            .nth(column)?
            + line.start;
        let expected = span.data();
        let end = start + expected.len();
        if self.text.get(start..end) == Some(expected) {
            return Some(start..end);
        }
        let crlf = self.text[start..self.full_lines(lines)?.end]
            .split_inclusive('\n')
            .take(expected.matches('\n').count())
            .filter(|line| line.ends_with("\r\n"))
            .count();
        let end = end + crlf;
        (self.text.get(start..end)?.replace("\r\n", "\n") == expected).then_some(start..end)
    }
}

struct Patch {
    range: Range<usize>,
    text: String,
}

impl Patch {
    fn insert(offset: usize, text: String) -> Self {
        Self {
            range: offset..offset,
            text,
        }
    }
}

fn splice(source: &str, mut patches: Vec<Patch>) -> Result<String, String> {
    patches.sort_by_key(|patch| (patch.range.start, patch.range.end));
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for patch in patches {
        output.push_str(source.get(cursor..patch.range.start).ok_or(UNMAPPED)?);
        output.push_str(&patch.text);
        cursor = patch.range.end;
    }
    output.push_str(source.get(cursor..).ok_or(UNMAPPED)?);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: usize, end: usize, line: usize) -> CodeLine {
        CodeLine {
            block: LineRange { start, end },
            line,
        }
    }

    #[test]
    fn creates_the_first_pair_with_exact_crlf_and_preserves_surrounding_source() {
        let source = "[source,text]\r\n----\r\nfirst\r\nsecond\r\n----\r\n\r\nAfter.\r\n";
        let target = at(3, 4, 4);
        assert!(read(source, target).unwrap().is_empty());
        let changed = apply(
            source,
            target,
            Action::Add {
                explanation: "Check the valve.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            changed.source,
            "[source,text]\r\n----\r\nfirst\r\nsecond <1>\r\n----\r\n<1> Check the valve.\r\n\r\nAfter.\r\n"
        );
        assert_eq!(read(&changed.source, target).unwrap()[0].lines, [4]);
    }

    #[test]
    fn adding_an_earlier_code_marker_does_not_change_automatic_numbering() {
        let source = "----\nstatus pending\nassert(x) // <.>\n----\n<.> Original explanation.\n";
        let target = at(2, 3, 2);
        let changed = apply(
            source,
            target,
            Action::Add {
                explanation: "Check [value].".into(),
            },
        )
        .unwrap();
        assert_eq!(
            changed.source,
            "----\nstatus pending // <2>\nassert(x) // <.>\n----\n<.> Original explanation.\n<2> Check &#91;value&#93;.\n"
        );
        let items = read(&changed.source, target).unwrap();
        assert_eq!(items[0].lines, [3]);
        assert_eq!(items[1].explanation, "Check [value].");
    }

    #[test]
    fn changing_an_explanation_preserves_its_attached_paragraph() {
        let source = "----\ncode <1>\n----\n<1> Check the *valve*.\n+\nKeep this paragraph.\n";
        let target = at(2, 2, 2);
        assert_eq!(
            read(source, target).unwrap()[0].explanation,
            "Check the valve."
        );
        let unchanged = apply(
            source,
            target,
            Action::Edit {
                number: 1,
                explanation: "Check the valve.".into(),
            },
        )
        .unwrap();
        assert_eq!(unchanged.source, source);
        let changed = apply(
            source,
            target,
            Action::Edit {
                number: 1,
                explanation: "Inspect the valve.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            changed.source,
            source.replace("Check the *valve*.", "Inspect the valve.")
        );
    }

    #[test]
    fn edits_hard_broken_explanations_and_keeps_their_indentation_guards_and_line_endings() {
        let source = "[source,text,line-comment=\"%\"]\r\n----\r\nfirst % <1>\r\nsecond\r\n----\r\n<1>   Check the *dial*. +\r\n  Record the value.\r\n+\r\nKeep the attachment.\r\n";
        let target = at(3, 4, 4);
        assert_eq!(
            read(source, target).unwrap()[0].explanation,
            "Check the dial.\nRecord the value."
        );
        let changed = apply(
            source,
            target,
            Action::Edit {
                number: 1,
                explanation: "Check the dial.\nPrint the value.".into(),
            },
        )
        .unwrap();
        assert_eq!(changed.source, source.replace("Record", "Print"));
        let added = apply(
            &changed.source,
            target,
            Action::Add {
                explanation: "Keep both results.\nSave a copy.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            added.source,
            format!(
                "{}<2>   Keep both results. +\r\nSave a copy.\r\n",
                changed.source.replace("second", "second % <2>")
            )
        );
        assert_eq!(
            read(&added.source, target).unwrap()[1].explanation,
            "Keep both results.\nSave a copy."
        );
        assert!(
            apply(
                source,
                target,
                Action::Edit {
                    number: 1,
                    explanation: "First\n\nSeparate block".into(),
                }
            )
            .is_err()
        );
    }

    #[test]
    fn removing_one_pair_removes_all_references_and_keeps_other_marker_syntax() {
        let source = "----\nfirst // <.>\nfirst again <1>\nsecond <!--.-->\nsecond again <2>\n----\n<.> First\n<2> Second\n";
        let target = at(2, 5, 2);
        let changed = apply(source, target, Action::Remove { number: 1 }).unwrap();
        assert_eq!(
            changed.source,
            "----\nfirst\nfirst again\nsecond <!--.-->\nsecond again <1>\n----\n<1> Second\n"
        );
    }

    #[test]
    fn attach_a_structured_note_to_a_callout_and_move_its_explanation() {
        let source = "----\r\nfirst <1>\r\nsecond <2>\r\n----\r\n<1> First\r\n<2> Second\r\n";
        let target = at(2, 3, 2);
        let attached = apply(
            source,
            target,
            Action::Attach {
                number: 1,
                block: "[NOTE]\n====\nCheck the dial.\n====".into(),
            },
        )
        .unwrap();
        let note = "\r\n+\r\n[NOTE]\r\n====\r\nCheck the dial.\r\n====\r\n";
        assert_eq!(
            attached.source,
            source.replace("<2> Second", &format!("{note}<2> Second"))
        );
        let moved = apply(
            &attached.source,
            target,
            Action::Move {
                number: 1,
                direction: Direction::Later,
            },
        )
        .unwrap();
        assert_eq!(
            moved.source,
            format!("----\r\nfirst <2>\r\nsecond <1>\r\n----\r\n<1> Second\r\n<2> First\r\n{note}")
        );
        assert!(
            apply(
                source,
                target,
                Action::Attach {
                    number: 2,
                    block: "One.\n\nTwo.".into()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn moving_a_pair_reorders_explanations_and_keeps_them_with_the_original_code_lines() {
        let source = "----\nfirst // <.>\nsecond <!--.-->\n----\n<.> First\n\n<.> Second\n";
        let target = at(2, 3, 2);
        let changed = apply(
            source,
            target,
            Action::Move {
                number: 1,
                direction: Direction::Later,
            },
        )
        .unwrap();
        assert_eq!(
            changed.source,
            "----\nfirst // <2>\nsecond <!--.-->\n----\n<.> Second\n\n<.> First\n"
        );
        let items = read(&changed.source, target).unwrap();
        assert_eq!(items[0].lines, [3]);
        assert_eq!(items[1].lines, [2]);
    }

    #[test]
    fn relocates_one_marker_without_changing_either_explanation() {
        let source = "----\nfirst <.>\nsecond <.>\nthird\n----\n<.> First\n<.> Second\n";
        let target = at(2, 4, 4);
        let changed = apply(source, target, Action::Relocate { number: 1 }).unwrap();
        assert_eq!(
            changed.source,
            "----\nfirst\nsecond <2>\nthird <1>\n----\n<.> First\n<.> Second\n"
        );
        let items = read(&changed.source, target).unwrap();
        assert_eq!(items[0].lines, [4]);
        assert_eq!(items[1].lines, [3]);
        assert_eq!(changed.focus_line, 2);
    }

    #[test]
    fn repeats_one_explanation_and_removes_only_the_marker_on_the_selected_line() {
        let source = "----\r\n   first // <.>\r\nsecond <!--.-->\r\nthird  \r\n----\r\n<.> *First*\r\n+\r\nExtra.\r\n<.> Second\r\n";
        let target = at(2, 4, 4);
        let repeat = Action::Repeat { number: 1 };
        let unmark = Action::UnmarkLine { number: 1 };
        assert!(apply(source, at(2, 4, 2), repeat).is_err());
        assert!(apply(source, at(2, 4, 2), unmark).is_err());
        let added = apply(source, target, Action::Repeat { number: 1 }).unwrap();
        assert_eq!(added.source, source.replace("third  ", "third   // <1>"));
        assert_eq!(read(&added.source, target).unwrap()[0].lines, [2, 4]);
        let removed = apply(&added.source, target, Action::UnmarkLine { number: 1 }).unwrap();
        assert_eq!(removed.source, source);
        let removed = apply(&added.source, at(2, 4, 2), Action::UnmarkLine { number: 1 }).unwrap();
        assert_eq!(
            removed.source,
            added
                .source
                .replace("first // <.>", "first")
                .replace("<!--.-->", "<!--2-->")
        );
        let xml = apply(source, target, Action::Repeat { number: 2 }).unwrap();
        assert_eq!(xml.source, source.replace("third  ", "third   <!--2-->"));
    }

    #[test]
    fn a_repeated_callout_can_share_an_existing_comment_guard() {
        let source = "----\nfirst // <1>\nsecond // <2>\n----\n<1> First\n<2> Second\n";
        let target = at(2, 3, 3);
        let added = apply(source, target, Action::Repeat { number: 1 }).unwrap();
        assert_eq!(
            added.source,
            source.replace("second // <2>", "second // <2> <1>")
        );
        let removed = apply(&added.source, target, Action::UnmarkLine { number: 1 }).unwrap();
        assert_eq!(removed.source, source);
        let another = apply(&added.source, at(2, 3, 2), Action::Repeat { number: 2 }).unwrap();
        let removed = apply(&another.source, target, Action::UnmarkLine { number: 2 }).unwrap();
        assert_eq!(
            removed.source,
            "----\nfirst // <1> <2>\nsecond // <1>\n----\n<1> First\n<2> Second\n"
        );
    }

    #[test]
    fn removes_the_final_pair_without_leaving_its_list_metadata() {
        let source = "----\nfirst <1>\n----\n.Explanation title\n<1> First\n\nAfter.\n";
        let changed = apply(source, at(2, 2, 2), Action::Remove { number: 1 }).unwrap();
        assert_eq!(changed.source, "----\nfirst\n----\n\nAfter.\n");
    }

    #[test]
    fn a_simple_literal_uses_a_separate_callout_block() {
        let source = "[listing]\nfirst\n\nAfter.\n";
        let target = at(2, 2, 2);
        let changed = apply(
            source,
            target,
            Action::Add {
                explanation: "Check it.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            changed.source,
            "[listing]\nfirst <1>\n\n<1> Check it.\n\nAfter.\n"
        );
    }

    #[test]
    fn unmatched_markers_and_explanations_require_an_explicit_complete_repair() {
        let source = "----\nfirst <2>\n----\n<1> First\n";
        let target = at(2, 2, 2);
        let items = read(source, target).unwrap();
        assert!(items[0].lines.is_empty());
        assert!(items[1].missing_explanation);
        assert!(apply(source, target, Action::Remove { number: 1 }).is_err());
        assert!(apply(source, target, Action::Repair {
            explanations: vec![(2, "Second".into())],
            markers: Vec::new(),
        }).is_err());
        assert!(read("----\nfirst <3>\n----\n<1> First\n", target).is_err());
    }

    #[test]
    fn repair_keeps_existing_explanations_and_adds_only_missing_parts() {
        let original = "----\r\nfirst <1>\r\nsecond\r\nthird <3>\r\n----\r\n<1>   Keep *this*.\r\n+\r\nA note.\r\n<2>   Second.\r\n\r\nAfter.\r\n";
        let target = at(2, 4, 2);
        let repaired = apply(original, target, Action::Repair {
            explanations: vec![(3, "Third.\nCheck twice.".into())],
            markers: vec![(2, 3)],
        }).unwrap();
        assert_eq!(
            repaired.source,
            original.replace("second\r\n", "second <2>\r\n")
                .replace("Second.\r\n", "Second.\r\n<3>   Third. +\r\nCheck twice.\r\n")
        );
        let items = read(&repaired.source, target).unwrap();
        assert_eq!(items[1].lines, [3]);
        assert_eq!(items[2].explanation, "Third.\nCheck twice.");
        assert!(apply(&repaired.source, target, Action::Repair {
            explanations: Vec::new(),
            markers: Vec::new(),
        }).is_err());
    }

    #[test]
    fn repair_can_create_all_explanations_and_fill_an_interior_gap() {
        let original = "----\nfirst // <.>\nsecond // <.>\n----\n\nAfter.";
        let target = at(2, 3, 2);
        let repaired = apply(original, target, Action::Repair {
            explanations: vec![(2, "Second".into()), (1, "First".into())],
            markers: Vec::new(),
        }).unwrap();
        assert_eq!(repaired.source, original.replace("\n\nAfter", "\n<1> First\n<2> Second\n\nAfter"));
        let missing = repaired.source.replace("<1> First\n", "");
        assert_eq!(apply(&missing, target, Action::Repair {
            explanations: vec![(1, "First".into())],
            markers: Vec::new(),
        }).unwrap().source, repaired.source);
    }
}
