//! Maps the table of contents title and entries to their AsciiDoc source.

use crate::i18n::{tr, ui};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, LazyLock},
};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, IsBlock, SectionBlock, SectionType},
    document::{InterpretedValue, TocMode},
    parser::Fidelity,
    warnings::WarningType,
};
use leptos::prelude::*;
use regex::Regex;

use crate::{media_properties::AttrFields, render::preview_options};

#[derive(Clone)]
pub struct Title {
    header: String,
    range: Range<usize>,
    edit: Edit,
}

pub type Entries = HashMap<String, Entry>;

#[derive(Clone)]
pub struct Entry {
    source: Arc<str>,
    title: Range<usize>,
    marker_len: usize,
    id: String,
    target: Target,
}

#[derive(Clone)]
enum Target {
    Automatic { heading: usize },
    Authored(Range<usize>),
    Unverified,
}

pub fn entries_from_document(document: &Document<'_>, source: &str) -> Entries {
    if document.toc_mode() == TocMode::Disabled {
        return Entries::new();
    }

    let mut sections = HashMap::new();
    for block in document.descendant_blocks() {
        let Some(id) = block.id().filter(|id| !id.is_empty()) else {
            continue;
        };
        let section = match block {
            Block::Section(section) if section.section_type() != SectionType::Discrete => {
                Some(section)
            }
            _ => None,
        };
        sections
            .entry(id)
            .and_modify(|saved| *saved = None)
            .or_insert(section);
    }

    let snapshot: Arc<str> = Arc::from(source);
    sections
        .into_iter()
        .filter_map(|(id, section)| {
            let section = section?;
            let title = local_span(document, source, section.section_title_source())?;
            let prefix = source[..title.start].rsplit('\n').next()?;
            let marker = prefix.trim_end_matches([' ', '\t']);
            if !(2..=6).contains(&marker.len())
                || !is_heading_marker(marker, marker.len())
                || !valid_entry_text(&source[title.clone()], marker.len())
            {
                return None;
            }

            // The parser omits an embedded section anchor and a symmetric
            // closing marker from the title span. Both stay in the source.
            let suffix = source[title.end..].split('\n').next()?.trim();
            let embedded = suffix.starts_with("[[");
            if !embedded && !suffix.is_empty() && !is_heading_marker(suffix, marker.len()) {
                return None;
            }

            let authored_id = embedded
                || section.anchor().is_some()
                || section
                    .attrlist()
                    .and_then(|attributes| attributes.id())
                    .is_some();
            if !authored_id && !can_pin_id(id) {
                return None;
            }
            let heading = title.start - prefix.len();
            let target = if authored_id {
                id_range(document, source, section, id, title.end)
                    .map_or(Target::Unverified, Target::Authored)
            } else {
                Target::Automatic { heading }
            };

            Some((
                id.to_string(),
                Entry {
                    source: Arc::clone(&snapshot),
                    title,
                    marker_len: marker.len(),
                    id: id.to_string(),
                    target,
                },
            ))
        })
        .collect()
}

impl Entry {
    pub fn title(&self) -> &str {
        &self.source[self.title.clone()]
    }

    #[cfg(test)]
    fn write(&self, source: &str, text: &str) -> Option<String> {
        self.write_link(source, text, self.target())
    }

    pub fn target(&self) -> &str {
        &self.id
    }

    pub fn write_link(&self, source: &str, text: &str, new_id: &str) -> Option<String> {
        if source != self.source.as_ref() || !valid_entry_text(text, self.marker_len) {
            return None;
        }

        let text = text.trim();
        let changed_id = new_id != self.id;
        let before = if changed_id {
            let document = asciidoc_html5::load_with(source, &preview_options());
            if !can_pin_id(new_id) || document.catalog().contains_id(new_id) {
                return None;
            }
            Some(document)
        } else {
            None
        };
        if !changed_id && text == self.title() {
            return Some(source.to_string());
        }
        let mut edited = source.to_string();
        edited.replace_range(self.title.clone(), text);
        match &self.target {
            Target::Automatic { heading } => {
                let eol = line_ending(&source[..line_end(source, *heading)]);
                edited.insert_str(*heading, &format!("[[{new_id}]]{eol}"));
            }
            Target::Authored(range) if changed_id => {
                let range = if range.start >= self.title.end {
                    let start = range.start - self.title.len() + text.len();
                    start..start + range.len()
                } else {
                    range.clone()
                };
                edited.replace_range(range, new_id);
            }
            Target::Unverified if changed_id => return None,
            _ => {}
        }
        if let Some(before) = before {
            let options = preview_options();
            if changed_id {
                let with_new_address = asciidoc_html5::load_with(&edited, &options);
                edited = crate::bibliography_edit::rewrite_local_references(
                    &edited,
                    &with_new_address,
                    &self.id,
                    new_id,
                )
                .ok()?;
            }
            let after = asciidoc_html5::load_with(&edited, &options);
            let expected_ids = before
                .descendant_blocks()
                .filter_map(|block| block.id().map(|id| if id == self.id { new_id } else { id }));
            if entries_from_document(&after, &edited).get(new_id)?.title() != text
                || !expected_ids.eq(after.descendant_blocks().filter_map(|block| block.id()))
                || added_invalid_reference(&before, &after)
                || has_rendered_fragment(
                    &asciidoc_html5::convert_document_with(&after, &options),
                    &self.id,
                )
            {
                return None;
            }
        }
        Some(edited)
    }
}

fn id_range(
    document: &Document<'_>,
    source: &str,
    section: &SectionBlock<'_>,
    id: &str,
    title_end: usize,
) -> Option<Range<usize>> {
    if let Some(attributes) = section.attrlist().filter(|attrs| attrs.id().is_some()) {
        let range = local_span(document, source, attributes.span())?;
        let raw = &source[range.clone()];
        if raw.contains(['\n', '\r']) {
            return None;
        }
        let relative = if attributes.nth_attribute(1).and_then(|attr| attr.id()) == Some(id) {
            static SHORTHAND: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"^[^,\]#]*#([^,\].%\s]+)").expect("valid shorthand ID pattern")
            });
            SHORTHAND.captures(raw)?.get(1)?
        } else {
            static NAMED: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r#"(?i)(?:^|,)\s*id\s*=\s*(?:"([^"]+)"|'([^']+)'|([^,\]\s]+))"#)
                    .expect("valid named ID pattern")
            });
            let mut candidates = NAMED
                .captures_iter(raw)
                .filter_map(|capture| [1, 2, 3].into_iter().find_map(|index| capture.get(index)));
            let only = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
            only
        };
        return (relative.as_str() == id)
            .then(|| range.start + relative.start()..range.start + relative.end());
    }
    if let Some(anchor) = section.anchor().filter(|anchor| anchor.data() == id) {
        return local_span(document, source, anchor);
    }
    let tail = &source[title_end..line_end(source, title_end)];
    let anchor = tail.trim_start().strip_prefix("[[")?;
    let remainder = anchor.strip_prefix(id)?;
    if remainder.starts_with(',') || remainder.starts_with("]]") {
        let start = title_end + (tail.len() - anchor.len());
        Some(start..start + id.len())
    } else {
        None
    }
}

fn has_rendered_fragment(html: &str, id: &str) -> bool {
    let id = escape_html(id).replace('"', "&quot;");
    let href = format!(" href=\"#{id}\"");
    // The prospective TOC and self links already use the replacement ID.
    // An anchor to the old fragment here survived conversion of authored text.
    html.match_indices("<a ").any(|(start, _)| {
        html[start..]
            .split_once('>')
            .is_some_and(|(tag, _)| tag.contains(&href))
    })
}

fn added_invalid_reference(before: &Document<'_>, after: &Document<'_>) -> bool {
    let mut existing = HashMap::new();
    for warning in before.warnings() {
        if let WarningType::PossibleInvalidReference(id) = &warning.warning {
            *existing.entry(id.as_str()).or_insert(0) += 1;
        }
    }
    after.warnings().any(|warning| {
        let WarningType::PossibleInvalidReference(id) = &warning.warning else {
            return false;
        };
        let count = existing.entry(id.as_str()).or_insert(0);
        *count -= 1;
        *count < 0
    })
}

pub(crate) enum Removal {
    Removed(String),
    Linked(Vec<String>),
}

pub(crate) fn contents_id(document: &Document<'_>) -> Option<String> {
    match document.toc_mode() {
        TocMode::Disabled => None,
        TocMode::Macro => Some(manual_contents(document)?.id().unwrap_or("toc").to_owned()),
        _ => Some("toc".to_owned()),
    }
}

/// A real, currently inactive contents macro will also be enabled by the
/// insertion command. Literal examples and comments must not count.
pub(crate) fn has_contents_block(source: &str) -> bool {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    document.descendant_blocks().any(|block| matches!(block, Block::Toc(_)))
}

fn manual_contents<'a>(document: &'a Document<'a>) -> Option<&'a asciidoc_parser::blocks::TocBlock<'a>> {
    if document.toc_mode() != TocMode::Macro {
        return None;
    }
    let mut placed = document.descendant_blocks().filter_map(|block| match block {
        Block::Toc(toc) => Some(toc),
        _ => None,
    });
    let toc = placed.next()?;
    placed.next().is_none().then_some(toc)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MacroProperties {
    pub(crate) depth: String,
    pub(crate) hide_header: bool,
    pub(crate) hide_footer: bool,
}

impl MacroProperties {
    fn read<'a>(toc: &'a asciidoc_parser::blocks::TocBlock<'a>) -> Self {
        let fields = toc.macro_attrlist();
        let option = |name| toc.has_option(name) || fields.options().contains(&name);
        Self {
            depth: fields.named_attribute("levels").map_or_else(String::new, |field| field.value().trim().to_owned()),
            hide_header: option("noheader"),
            hide_footer: option("nofooter"),
        }
    }
}

pub(crate) fn macro_properties(source: &str) -> Option<MacroProperties> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let toc = manual_contents(&document)?;
    local_span(&document, source, toc.span())?;
    Some(MacroProperties::read(toc))
}

pub(crate) fn apply_macro_properties(source: &str, updated: &MacroProperties) -> Result<String, String> {
    const UNMAPPED: &str = "The placed contents settings could not be located in the original document.";
    let (document, options) = crate::section_styles::load_with_options(source, preview_options());
    let toc = manual_contents(&document).ok_or(UNMAPPED)?;
    let original = MacroProperties::read(toc);
    if &original == updated {
        return Ok(source.to_owned());
    }
    if original.depth != updated.depth && !updated.depth.is_empty()
        && !updated.depth.parse::<u8>().is_ok_and(|depth| depth <= 5)
    {
        return Err("Choose a contents depth between zero and five.".into());
    }
    let range = local_span(&document, source, toc.span()).ok_or(UNMAPPED)?;
    let owned = &source[range.clone()];
    let directive = owned.lines().next_back().ok_or(UNMAPPED)?;
    let fields = directive.trim_end().strip_prefix("toc::[").and_then(|line| line.strip_suffix(']'))
        .ok_or(UNMAPPED)?;
    let start = range.start + owned.rfind(directive).ok_or(UNMAPPED)? + "toc::[".len();
    let mut parsed = AttrFields::parse(fields)?;
    if original.depth != updated.depth {
        parsed.set("levels", None, &updated.depth);
    }
    let toggles = [
        ("noheader", original.hide_header, updated.hide_header),
        ("nofooter", original.hide_footer, updated.hide_footer),
    ].into_iter().filter_map(|(name, before, after)| (before != after).then_some((name, after)))
        .collect::<Vec<_>>();
    parsed.options(&toggles, &["noheader", "nofooter"])?;
    let mut edited = source.to_owned();
    edited.replace_range(start..start + fields.len(), &parsed.finish());
    let rendered = asciidoc_html5::load_with(&edited, &options);
    let settled = manual_contents(&rendered).ok_or(UNMAPPED)?;
    if MacroProperties::read(settled) != *updated || settled.id() != toc.id() {
        return Err("Existing contents metadata prevents that setting from changing safely.".into());
    }
    Ok(edited)
}

#[component]
pub(crate) fn PlacedContentsPanel(
    initial: MacroProperties,
    apply: Callback<MacroProperties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let properties = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    view! {
        <form class="panel authoring-panel" aria-label=tr("Placed contents properties")
            node_ref=crate::authoring_panel::focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                if let Err(message) = apply.run(properties.get_untracked()) {
                    error.set(Some(message));
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <label>
                {tr("Canvas depth")}
                <input type="number" min="0" max="5" placeholder=tr("Use document depth")
                    prop:value=move || properties.with(|current| current.depth.clone())
                    on:input=move |event| properties.update(|current| current.depth = event_target_value(&event)) />
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || properties.with(|current| current.hide_header)
                    on:change=move |event| properties.update(|current| current.hide_header = event_target_checked(&event)) />
                {tr("Hide printed header")}
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || properties.with(|current| current.hide_footer)
                    on:change=move |event| properties.update(|current| current.hide_footer = event_target_checked(&event)) />
                {tr("Hide printed footer")}
            </label>
            <button type="submit" class="button">{tr("Apply contents settings")}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

/// Removes the generated contents and preserves its sections and independent
/// outline settings.
pub(crate) fn remove(source: &str) -> Result<Removal, &'static str> {
    let (before, options) = crate::section_styles::load_with_options(source, preview_options());
    let id = contents_id(&before).ok_or("Choose a table of contents with a unique position in this document.")?;
    let locate = |span| local_span(&before, source, span).ok_or("The table of contents source could not be located.");
    let full_lines = |range: Range<usize>| {
        let start = source[..range.start].rfind('\n').map_or(
            usize::from(source.starts_with('\u{feff}')) * '\u{feff}'.len_utf8(),
            |index| index + 1,
        );
        start..line_end(source, range.end)
    };
    let mut ranges = match before.toc_mode() {
        TocMode::Disabled => return Err("The document has no generated table of contents."),
        TocMode::Macro => {
            let mut blocks = before.descendant_blocks().filter(|block| matches!(block, Block::Toc(_)));
            let block = blocks.next().ok_or("The table of contents block could not be located.")?;
            if blocks.next().is_some() {
                return Err("Choose a table of contents that has a unique position in this document.");
            }
            let mut range = full_lines(locate(block.span())?);
            let preceding = source[..range.start].lines().next_back();
            if preceding.is_some_and(|line| line.trim() == "+") {
                return Err("The table of contents belongs to a list item.");
            }
            let following_end = line_end(source, range.end);
            if preceding.is_some_and(|line| line.trim().is_empty())
                && matches!(&source[range.end..following_end], "\n" | "\r\n")
            {
                range.end = following_end;
            }
            vec![range]
        }
        _ => before.header().attributes()
            .filter(|entry| ["toc", "toc2"].iter().any(|name| entry.name().data().eq_ignore_ascii_case(name)))
            .map(|entry| locate(entry.span()).map(full_lines))
            .collect::<Result<Vec<_>, _>>()?,
    };
    if ranges.is_empty() {
        return Err("The table of contents is controlled outside this document.");
    }

    let mut edited = source.to_owned();
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    for range in ranges {
        edited.replace_range(range, "");
    }
    let after = asciidoc_html5::load_with(&edited, &options);
    let rendered = crate::render::canvas_document_html(&after, &options);
    if rendered.contains(&format!("id=\"{}\"", escape_html(&id).replace('"', "&quot;"))) {
        return Err("Another setting or block still generates the table of contents.");
    }
    if has_rendered_fragment(&rendered, &id) {
        let targets = after.descendant_blocks()
            .filter_map(|block| block.id())
            .map(str::to_owned)
            .collect();
        return Ok(Removal::Linked(targets));
    }
    if added_invalid_reference(&before, &after) {
        return Err("A link still points to the table of contents.");
    }
    Ok(Removal::Removed(edited))
}

pub(crate) fn retarget_and_remove(source: &str, target: &str) -> Result<String, String> {
    let Removal::Linked(targets) = remove(source)? else {
        return Err("The contents no longer have an incoming link.".into());
    };
    if !targets.iter().any(|id| id == target) {
        return Err("Choose a destination that will remain in the document.".into());
    }
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let removed = contents_id(&document).ok_or("The table of contents could not be located.")?;
    let redirected = crate::section_edit::redirect_local_references(
        &document, source, &(0..0), &[removed], target,
    )?;
    match remove(&redirected)? {
        Removal::Removed(source) => Ok(source),
        Removal::Linked(_) => Err("A reference could not be redirected safely.".into()),
    }
}

/// Appends a top-level section, leaving contents generation to the document's settings.
pub fn append_section(source: &str, text: &str, id: &str) -> Option<String> {
    if !valid_entry_text(text, 2) || (!id.is_empty() && !can_pin_id(id)) {
        return None;
    }
    let options = preview_options();
    let document = asciidoc_html5::load_with(source, &options);
    if !id.is_empty() && document.catalog().contains_id(id) {
        return None;
    }

    let mut edited = source.to_string();
    let eol = line_ending(source);
    if !edited.is_empty() && !edited.ends_with('\n') {
        edited.push_str(eol);
    }
    if edited
        .lines()
        .last()
        .is_some_and(|line| !line.trim().is_empty())
    {
        edited.push_str(eol);
    }
    if !id.is_empty() {
        edited.push_str(&format!("[[{id}]]{eol}"));
    }
    edited.push_str("== ");
    let title_start = edited.len();
    edited.push_str(text.trim());
    if source.ends_with('\n') || source.is_empty() {
        edited.push_str(eol);
    }

    let after = asciidoc_html5::load_with(&edited, &options);
    let title_line = edited[..title_start].lines().count();
    let appended = after.descendant_blocks().any(|block| {
        let Block::Section(section) = block else {
            return false;
        };
        let title = section.section_title_source();
        let origin = after.origin_of(title);
        section.level() == 1
            && section.section_type() == SectionType::Normal
            && (id.is_empty() || section.id() == Some(id))
            && title.data() == text.trim()
            && origin.file.is_none()
            && origin.fidelity == Fidelity::Verbatim
            && origin.line == title_line
            && origin.col == Some(4)
    });
    appended.then_some(edited)
}

fn is_heading_marker(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|byte| byte == b'=')
}

fn valid_entry_text(text: &str, marker_len: usize) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && !text.contains(['\n', '\r', '\0'])
        && ["[[", "anchor:", "+++", "pass:"]
            .iter()
            .all(|syntax| !text.contains(syntax))
        && !trimmed
            .rsplit_once([' ', '\t'])
            .is_some_and(|(_, suffix)| is_heading_marker(suffix, marker_len))
}

pub(crate) fn can_pin_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars
        .next()
        .is_some_and(|first| first.is_alphabetic() || matches!(first, '_' | ':'))
        && chars.all(|ch| {
            ch.is_alphabetic() || ch.is_ascii_digit() || matches!(ch, '_' | '-' | ':' | '.')
        })
}

#[derive(Clone, Copy)]
enum Edit {
    Insert { line_ending: &'static str },
    Replace { has_value: bool },
    BlockTitle { line_start: usize, line_end: usize },
}

pub fn from_document(document: &Document<'_>, source: &str) -> Option<Title> {
    contents_id(document)?;
    if document.toc_mode() == TocMode::Macro
        && let Some(block) = document.descendant_blocks().find(|block| matches!(block, Block::Toc(_)))
        && let Some(title) = block.title_source()
    {
        let range = local_span(document, source, title)?;
        let rendered = block.title()?;
        if title.data().contains(['\n', '\r'])
            || (rendered != escape_html(title.data())
                && (rendered != title.data() || rendered.contains('<')))
        {
            return None;
        }
        let line_start = source[..range.start].rfind('\n').map_or(0, |index| index + 1);
        if &source[line_start..range.start] != "." {
            return None;
        }
        let line_end = line_end(source, range.end);
        return Some(Title {
            header: source[..line_end].to_owned(),
            range,
            edit: Edit::BlockTitle { line_start, line_end },
        });
    }

    if document.descendant_blocks().any(|block| {
            matches!(block, Block::DocumentAttribute(attr)
                if attr.name().data().eq_ignore_ascii_case("toc-title"))
        })
    {
        return None;
    }

    let header = document.header();
    let header_span = local_span(document, source, header.span())?;
    // Include the line following the header so the edit cannot overwrite a
    // newly added declaration when the rest of the header is identical.
    let mut through_boundary = header_span.end;
    for _ in 0..2 {
        through_boundary = line_end(source, through_boundary);
    }
    if source[header_span.end..through_boundary]
        .lines()
        .map(str::trim_start)
        .any(|line| {
            ["include::", "ifdef::", "ifndef::", "ifeval::", "endif::"]
                .iter()
                .any(|directive| line.starts_with(directive))
        })
    {
        return None;
    }

    let attribute = |name| {
        header
            .attributes()
            .filter(|attr| attr.name().data().eq_ignore_ascii_case(name))
            .last()
    };

    let (range, edit) = if let Some(title) = attribute("toc-title") {
        let span = title.span();
        let range = local_span(document, source, span)?;
        if span.data().contains(['\n', '\r']) || matches!(title.value(), InterpretedValue::Unset) {
            return None;
        }

        let raw = title.raw_value();
        if let Some(value) = raw {
            let raw = value.data();
            let rendered = document.toc_title();
            let literal = !raw.contains('{') && escape_html(raw) == rendered;
            let escaped = raw
                .strip_prefix("pass:[")
                .and_then(|raw| raw.strip_suffix(']'));
            if !literal && (escaped != Some(rendered) || rendered.contains('<')) {
                return None;
            }
        }

        (
            raw.map_or(range.end, |raw| raw.byte_offset())..range.end,
            Edit::Replace {
                has_value: raw.is_some(),
            },
        )
    } else {
        let span = attribute("toc")?.span();
        if span.data().contains(['\n', '\r']) {
            return None;
        }
        let range = local_span(document, source, span)?;
        let next_line = line_end(source, range.end);
        let line_tail = &source[range.end..next_line];
        if !line_tail.ends_with('\n') {
            return None;
        }
        let line_ending = if line_tail.ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        (next_line..next_line, Edit::Insert { line_ending })
    };

    Some(Title {
        header: source[..through_boundary].to_string(),
        range,
        edit,
    })
}

impl Title {
    pub fn write(&self, source: &str, text: &str) -> Option<String> {
        if !source.starts_with(&self.header) || text.contains(['\n', '\r', '\0']) {
            return None;
        }

        let text = text.trim();
        if let Edit::BlockTitle { line_start, line_end } = self.edit {
            let mut edited = source.to_owned();
            if text.is_empty() {
                edited.replace_range(line_start..line_end, "");
            } else {
                edited.replace_range(self.range.clone(), &crate::clipboard::plain_blocks(text));
            }
            return Some(edited);
        }
        let value = if text.contains('{')
            || text.starts_with("pass:")
            || text.ends_with(" \\")
            || text.ends_with(" +")
        {
            // The attribute parser normally escapes HTML, but a passthrough
            // disables attribute interpolation and ends with a bracket so
            // the following source line cannot become a continuation.
            format!("pass:[{}]", escape_html(text))
        } else {
            text.to_string()
        };
        let replacement = match self.edit {
            Edit::Insert { line_ending } => {
                let space = if value.is_empty() { "" } else { " " };
                format!(":toc-title:{space}{value}{line_ending}")
            }
            Edit::Replace { has_value: false } if !value.is_empty() => format!(" {value}"),
            Edit::Replace { .. } => value,
            Edit::BlockTitle { .. } => unreachable!(),
        };
        let mut edited = source.to_string();
        edited.replace_range(self.range.clone(), &replacement);
        Some(edited)
    }
}

fn local_span(document: &Document<'_>, source: &str, span: Span<'_>) -> Option<Range<usize>> {
    let origin = document.origin_of(span);
    let start = span.byte_offset();
    let range = start..start + span.data().len();
    (origin.file.is_none()
        && origin.fidelity == Fidelity::Verbatim
        && origin.line == span.line()
        && source.get(range.clone())? == span.data())
    .then_some(range)
}

fn line_end(source: &str, start: usize) -> usize {
    source[start..]
        .find('\n')
        .map_or(source.len(), |offset| start + offset + 1)
}

fn line_ending(source: &str) -> &'static str {
    if source
        .rfind('\n')
        .is_some_and(|end| source[..end].ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_real_contents_blocks_even_before_macro_mode_is_enabled() {
        let sample = "= Example\n\n----\ntoc::[]\n----\n\n////\ntoc::[]\n////\n";
        assert!(!has_contents_block(sample));
        assert!(has_contents_block(&format!("{sample}\ntoc::[levels=2]\n")));
    }

    fn title(source: &str) -> Option<Title> {
        from_document(&asciidoc_html5::load(source), source)
    }

    fn entries(source: &str) -> Entries {
        entries_from_document(&asciidoc_html5::load(source), source)
    }

    #[test]
    fn renames_the_matching_section_and_preserves_its_generated_id() {
        let source =
            "= Guide\n:toc: left\n\nSee <<_start_2>>.\n\n== Start\n\nOne.\n\n== Start\n\nTwo.\n";
        let edited = entries(source)["_start_2"]
            .write(source, "Next steps")
            .unwrap();
        assert_eq!(
            edited,
            "= Guide\n:toc: left\n\nSee <<_start_2>>.\n\n== Start\n\nOne.\n\n[[_start_2]]\n== Next steps\n\nTwo.\n"
        );
        let html = asciidoc_html5::convert(&edited);
        assert!(html.contains(r##"<li><a href="#_start_2">Next steps</a></li>"##));
        assert!(html.contains(r#"<h2 id="_start_2">Next steps</h2>"#));
        assert_eq!(entries(&edited)["_start_2"].title(), "Next steps");
    }

    #[test]
    fn keeps_authored_anchors_roles_and_heading_closers() {
        let source = "= Guide\n:toc:\n\n[[intro,Original reference]]\n[.wide]\n== *Starting* out ==\n\n== Other [[other,Reference]]\n";
        let entry = &entries(source)["intro"];
        assert_eq!(entry.title(), "*Starting* out");
        let edited = entry.write(source, "Getting *started*").unwrap();
        assert_eq!(
            edited,
            "= Guide\n:toc:\n\n[[intro,Original reference]]\n[.wide]\n== Getting *started* ==\n\n== Other [[other,Reference]]\n"
        );
        let edited = entries(&edited)["other"].write(&edited, "More").unwrap();
        assert!(edited.ends_with("== More [[other,Reference]]\n"));
        assert_eq!(entries(&edited)["other"].title(), "More");
    }

    #[test]
    fn edits_the_primary_address_and_title_together() {
        for (before, after) in [
            (
                "[[old,Reference]]\n[.wide]\n== Old",
                "[[route,Reference]]\n[.wide]\n== New",
            ),
            ("[#old.wide]\n== Old", "[#route.wide]\n== New"),
            (
                "[id=\"old\",role=wide]\n== Old",
                "[id=\"route\",role=wide]\n== New",
            ),
            ("== Old [[old,Reference]]", "== New [[route,Reference]]"),
            ("== Old", "[[route]]\n== New"),
        ] {
            let source = format!("= Guide\n:toc:\n\n{before}\n\nA paragraph.\n");
            let id = if before == "== Old" { "_old" } else { "old" };
            let entry = &entries(&source)[id];
            assert_eq!(entry.target(), id);
            let edited = entry
                .write_link(&source, "New", "route")
                .unwrap_or_else(|| panic!("could not change the address of {before:?}"));
            assert_eq!(
                edited,
                format!("= Guide\n:toc:\n\n{after}\n\nA paragraph.\n")
            );
            assert!(
                asciidoc_html5::convert(&edited).contains(r##"<li><a href="#route">New</a></li>"##)
            );
        }
    }

    #[test]
    fn protects_existing_ids_and_references() {
        let source = "= Guide\n:toc:\n\n[[old]]\n== Old\n\n[#taken]\nA paragraph.\n";
        let entry = &entries(source)["old"];
        assert!(entry.write_link(source, "New", "taken").is_none());
        assert!(
            entry
                .write_link(source, "New", "https://example.test/")
                .is_none()
        );

        for (xref, new_ref) in [
            ("<<old>>", "<<new>>"),
            ("xref:old[]", "xref:new[]"),
            ("link:#old[old]", "link:#new[old]"),
        ] {
            let source = format!("{source}\nSee {xref}.\n");
            let revised = entries(&source)["old"]
                .write_link(&source, "New", "new")
                .unwrap();
            assert!(revised.contains(&format!("See {new_ref}.")), "{revised}");
        }
    }

    #[test]
    fn protects_fragment_links_resolved_through_attributes() {
        let source = "= Guide\n:toc:\n:sectlinks:\n:empty:\n\nSee link:{empty}#old[link].\n\n[[old]]\n== Old\n";
        assert!(asciidoc_html5::convert(source).contains(r##"<a href="#old">link</a>"##));
        assert!(
            entries(source)["old"]
                .write_link(source, "New", "fresh")
                .is_none()
        );

        let source = source.replace("See link:{empty}#old[link].\n\n", "");
        assert!(
            entries(&source)["old"]
                .write_link(&source, "New", "fresh")
                .is_some()
        );
    }

    #[test]
    fn refuses_an_address_change_that_would_renumber_another_sections_id() {
        let source = "= Guide\n:toc:\n\n== Route\n\nOne.\n\n== Route\n\nTwo.\n";
        assert!(
            entries(source)["_route"]
                .write_link(source, "First route", "first")
                .is_none()
        );
    }

    #[test]
    fn appends_a_new_section_without_enabling_contents() {
        let source = "= Guide\r\nAn Author\r\n:icons: font\r\n\r\nExisting prose.\r\n";
        let edited = append_section(source, "Next", "next").unwrap();
        assert_eq!(edited, format!("{source}\r\n[[next]]\r\n== Next\r\n"));
        let rendered = asciidoc_html5::convert(&edited);
        assert!(rendered.contains(r#"<h2 id="next">Next</h2>"#));
        assert!(!rendered.contains(r#"<div id="toc""#));
    }

    #[test]
    fn appends_with_a_generated_id_and_preserves_no_final_newline() {
        let source = "= Guide\n:toc:\n\n== Existing\n\nExisting prose.";
        let edited = append_section(source, "Next", "").unwrap();
        assert_eq!(edited, format!("{source}\n\n== Next"));
        assert!(
            asciidoc_html5::convert(&edited).contains(r##"<li><a href="#_next">Next</a></li>"##)
        );
    }

    #[test]
    fn appends_with_explicitly_disabled_and_unplaced_macro_contents() {
        for header in [":toc!:", ":toc: macro"] {
            let source = format!("= Guide\n{header}\n\nOriginal text.\n");
            let edited = append_section(&source, "Next", "next").unwrap();
            assert_eq!(edited, format!("{source}\n[[next]]\n== Next\n"));
            let rendered = asciidoc_html5::convert(&edited);
            assert!(rendered.contains(r#"<h2 id="next">Next</h2>"#));
            assert!(!rendered.contains(r##"<li><a href="#next">Next</a></li>"##));
        }
    }

    #[test]
    fn retains_the_document_contents_depth_and_position() {
        let source =
            "= Guide\n:toc: right\n:toclevels: 1\n\n== Existing\n\n=== Nested\n\nOriginal text.\n";
        let edited = append_section(source, "Next", "next").unwrap();
        assert_eq!(edited, format!("{source}\n[[next]]\n== Next\n"));
        let rendered = asciidoc_html5::convert(&edited);
        assert!(rendered.contains(r##"<li><a href="#next">Next</a></li>"##));
        assert!(!rendered.contains(r##"<li><a href="#_nested">Nested</a></li>"##));
    }

    #[test]
    fn locates_the_appended_section_after_preprocessor_directives() {
        let source = "= Guide\n:toc:\n\nifdef::missing[]\n== Next\nendif::[]\n\nOriginal text.\n";
        let edited = append_section(source, "Next", "next").unwrap();
        assert_eq!(edited, format!("{source}\n[[next]]\n== Next\n"));
        assert!(asciidoc_html5::convert(&edited).contains(r#"<h2 id="next">Next</h2>"#));
    }

    #[test]
    fn retains_the_document_macro_placement_for_contents() {
        let source = "= Guide\n:toc: macro\n\ntoc::[]\n\nOriginal text.\n";
        let edited = append_section(source, "Next", "next").unwrap();
        assert_eq!(edited, format!("{source}\n[[next]]\n== Next\n"));
        assert!(
            asciidoc_html5::convert(&edited).contains(r##"<li><a href="#next">Next</a></li>"##)
        );
    }

    #[test]
    fn appends_with_section_ids_disabled() {
        let source = "= Guide\n:sectids!:\n\nOriginal text.\n";
        let edited = append_section(source, "Next", "").unwrap();
        assert_eq!(edited, format!("{source}\n== Next\n"));
        assert!(asciidoc_html5::convert(&edited).contains("<h2>Next</h2>"));
    }

    #[test]
    fn rejects_sections_consumed_by_delimiters_and_invalid_targets() {
        assert!(append_section("= Guide\n:toc:\n\n----\n", "Next", "next").is_none());
        assert!(append_section("= Guide\n\n", "Next\n== Another", "").is_none());
        assert!(append_section("= Guide\n\n", "Next", "two words").is_none());
        assert!(
            append_section("= Guide\n:toc:\n\n[[next]]\n== Existing\n", "Next", "next").is_none()
        );
    }

    #[test]
    fn rejects_stale_entries_and_input_that_changes_heading_syntax() {
        let source = "= Guide\n:toc:\n\n== Start\n\nText.\n";
        let entry = &entries(source)["_start"];
        assert!(
            entry
                .write(&source.replace("Text.", "Edited elsewhere."), "More")
                .is_none()
        );
        for invalid in [
            " ",
            "New\n== Section",
            "New\0name",
            "New [[bad]]",
            "New ==",
            "+++<b>New</b>+++",
        ] {
            assert!(entry.write(source, invalid).is_none(), "{invalid:?}");
        }
    }

    #[test]
    fn skips_fragments_without_a_unique_section() {
        let source = "= Guide\n:toc:\n:sectids!:\n\n== No ID\n\n[[twice]]\n== One\n\n[[twice]]\n== Two\n\n[discrete]\n[[aside]]\n== Aside\n";
        assert!(entries(source).is_empty());
    }

    #[test]
    fn inserts_the_default_title_after_the_toc_attribute() {
        let source = "= Guide\nA Writer\n:toc: left\n:icons: font\n\n== Start\n\nText.\n";
        let edited = title(source)
            .unwrap()
            .write(source, "On this page")
            .unwrap();
        assert_eq!(
            edited,
            "= Guide\nA Writer\n:toc: left\n:toc-title: On this page\n:icons: font\n\n== Start\n\nText.\n"
        );
        assert_eq!(asciidoc_html5::load(&edited).toc_title(), "On this page");
    }

    #[test]
    fn replaces_only_the_active_title_value() {
        let source = ":toc:\n:toc-title: Old\n:TOC-title:\t Current  \n\n== Start";
        let edited = title(source).unwrap().write(source, "New name").unwrap();
        assert_eq!(
            edited,
            ":toc:\n:toc-title: Old\n:TOC-title:\t New name  \n\n== Start"
        );
        assert_eq!(asciidoc_html5::load(&edited).toc_title(), "New name");
    }

    #[test]
    fn treats_edited_titles_as_single_lines_of_literal_text() {
        let source = "= Guide\n:toc:\n:product: Expanded\n\n== Start\n";
        let plan = title(source).unwrap();
        assert!(plan.write(source, "New\n:toc!: ").is_none());

        let edited = plan.write(source, "A < B & {product} +").unwrap();
        assert_eq!(
            asciidoc_html5::load(&edited).toc_title(),
            "A &lt; B &amp; {product} +"
        );
        let edited_again = title(&edited).unwrap().write(&edited, "A & B").unwrap();
        assert_eq!(asciidoc_html5::load(&edited_again).toc_title(), "A &amp; B");
    }

    #[test]
    fn refuses_a_title_plan_after_the_header_changes() {
        let source = "= Guide\n:toc:\n\n== Start\n";
        let newer = "= Guide\n:toc:\n:toc-title: From source\n\n== Start\n";
        assert!(
            title(source)
                .unwrap()
                .write(newer, "From preview")
                .is_none()
        );
    }

    #[test]
    fn edits_the_title_of_a_manually_placed_contents_block() {
        let source = "= Guide\n:toc: macro\n\ntoc::[]\n\n== Start\n";
        let edited = title(source).unwrap().write(source, "On this page").unwrap();
        assert_eq!(edited, "= Guide\n:toc: macro\n:toc-title: On this page\n\ntoc::[]\n\n== Start\n");
        assert_eq!(asciidoc_html5::load(&edited).toc_title(), "On this page");
    }

    #[test]
    fn leaves_unsupported_title_sources_for_source_mode() {
        for source in [
            ":toc:",
            "= Guide\n:toc:\n:toc-title!:\n\n== Start\n",
            "= Guide\n:toc:\n:toc-title: More \\\n  sections\n\n== Start\n",
            "= Guide\n:toc:\n:toc-title: pass:[<em>Contents</em>]\n\n== Start\n",
            "= Guide\n:toc:\n:label: Sections\n:toc-title: {label}\n\n== Start\n",
            "= Guide\n:toc:\n\n== Start\n\n:toc-title: In the body\n",
            "= Guide\n:toc:\nifdef::toc[]\n:toc-title: Conditional\nendif::[]\n\n== Start\n",
        ] {
            assert!(title(source).is_none(), "{source}");
        }
    }
}
