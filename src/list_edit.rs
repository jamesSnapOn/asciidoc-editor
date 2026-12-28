//! Source-backed list edits addressed by the selected item in the canvas.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, IsBlock, ListItemMarker, ListType, MediaType},
    inlines::{CharRef, InlineNode},
    strings::CowStr,
};

use crate::{
    render::{SourceLocations, preview_options},
    section_edit::broken_target,
    source::LineRange,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ListSelection {
    pub(crate) list_line: usize,
    pub(crate) path: Vec<ListStep>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ListStep {
    pub(crate) item: usize,
    pub(crate) items: usize,
    pub(crate) child_list: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) enum ListAction {
    Up,
    Down,
    Delete,
    InsertBefore,
    InsertAfter,
}

pub(crate) const NEW_ITEM_TEXT: &str = "New item";

pub(crate) struct ListEdit {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
    pub(crate) selection: Option<ListSelection>,
}

/// Maps the selected list item's marker to its owned source line.
pub(crate) fn selected_item_line(source: &str, selection: &ListSelection) -> Option<usize> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let list = root_list(&document, &locations, selection.list_line).ok()?;
    let (_, items, index) = selected_item(list, &selection.path)?;
    locations.line(item_marker(items[index]).span().line())
}

pub(crate) fn selected_item_text(
    source: &str,
    selection: &ListSelection,
) -> Option<(usize, usize)> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let (_, range, line) = principal_text(&document, source, selection)?;
    Some((line, source[range].lines().count()))
}

/// A composed view already knows the physical line of the principal text.
/// Resolve the corresponding item in the owning file before changing its list.
pub(crate) fn selection_at_principal_line(source: &str, line: usize) -> Option<ListSelection> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let mut matching = document.descendant_blocks().filter_map(|block| {
        if !matches!(block, Block::List(list) if matches!(list.type_(), ListType::Unordered | ListType::Ordered)) {
            return None;
        }
        let items: Vec<_> = block.child_blocks().collect();
        let item = items.iter().position(|candidate| {
            let Block::ListItem(item) = candidate else { return false };
            crate::list_projection::principal_span(item, false)
                .and_then(|span| locations.range(span))
                .is_some_and(|span| span.start == line)
        })?;
        let list_line = locations.line(block.span().line())?;
        std::ptr::eq(root_list(&document, &locations, list_line).ok()?, block).then(|| ListSelection {
            list_line,
            path: vec![ListStep { item, items: items.len(), child_list: None }],
        })
    });
    matching.next().filter(|_| matching.next().is_none())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DescriptionLayout {
    #[default]
    Vertical,
    Horizontal,
    QuestionAndAnswer,
    Bulleted,
    Numbered,
}

impl DescriptionLayout {
    pub(crate) fn from_style(style: Option<&str>) -> Self {
        match style {
            Some("horizontal") => Self::Horizontal,
            Some("qanda") => Self::QuestionAndAnswer,
            Some("unordered") => Self::Bulleted,
            Some("ordered") => Self::Numbered,
            _ => Self::Vertical,
        }
    }

    pub(crate) fn style(self) -> &'static str {
        match self {
            Self::Vertical => "",
            Self::Horizontal => "horizontal",
            Self::QuestionAndAnswer => "qanda",
            Self::Bulleted => "unordered",
            Self::Numbered => "ordered",
        }
    }

    pub(crate) fn has_markers(self) -> bool {
        matches!(self, Self::Bulleted | Self::Numbered)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DescriptionSettings {
    pub(crate) layout: DescriptionLayout,
    pub(crate) stacked: bool,
    pub(crate) subject_stop: Option<String>,
    pub(crate) term_width: String,
    pub(crate) definition_width: String,
    pub(crate) bold_terms: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DescriptionSelection {
    pub(crate) list_line: usize,
    pub(crate) term_line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DescriptionInsertion {
    Before,
    After,
    AlternateTerm,
}

pub(crate) enum DescriptionAction {
    Insert {
        placement: DescriptionInsertion,
        term: String,
        definition: String,
    },
    Move {
        down: bool,
    },
    DeleteAlternateTerm,
    Delete,
}

impl DescriptionSettings {
    pub(crate) fn from_block<'source>(
        block: &Block<'_>,
        metadata: impl Iterator<Item = &'source str>,
    ) -> Self {
        let value = |name| {
            block
                .attrlist()
                .and_then(|list| list.named_attribute(name))
                .map(|attribute| attribute.value().to_owned())
        };
        Self {
            layout: DescriptionLayout::from_style(block.declared_style()),
            stacked: block.roles().contains(&"stack"),
            subject_stop: description_separator(value("subject-stop"), metadata),
            term_width: value("labelwidth").unwrap_or_default(),
            definition_width: value("itemwidth").unwrap_or_default(),
            bold_terms: block.has_option("strong"),
        }
    }
}

fn description_separator<'source>(
    effective: Option<String>,
    metadata: impl Iterator<Item = &'source str>,
) -> Option<String> {
    let value = effective?;
    let authored = metadata
        .filter_map(list_attribute_line)
        .filter_map(|(_, fields, _)| list_attribute_fields(fields).ok())
        .flatten()
        .filter_map(|field| field.split_once('='))
        .filter(|(name, _)| name.trim() == "subject-stop")
        .map(|(_, raw)| unquote(raw.trim()))
        .last();
    let Some((raw, quote)) = authored else {
        return Some(value);
    };
    if quote.is_empty() || raw.trim() == raw {
        return Some(value);
    }
    // The Rust parser trims even the interior of a quoted attribute. The
    // publisher preserves these separator spaces, including a space-only value.
    let content = raw.trim_start();
    let leading = &raw[..raw.len() - content.len()];
    let trailing = &content[content.trim_end().len()..];
    Some(format!("{leading}{}{trailing}", value.trim()))
}

pub(crate) const ORDERED_STYLES: &[(&str, &str)] = &[
    ("", "Default"),
    ("arabic", "1, 2, 3"),
    ("decimal", "01, 02, 03"),
    ("loweralpha", "a, b, c"),
    ("upperalpha", "A, B, C"),
    ("lowerroman", "i, ii, iii"),
    ("upperroman", "I, II, III"),
    ("lowergreek", "α, β, γ"),
];

pub(crate) const UNORDERED_STYLES: &[(&str, &str)] = &[
    ("", "Default"),
    ("disc", "Filled circle"),
    ("circle", "Open circle"),
    ("square", "Square"),
    ("none", "No marker"),
    ("unstyled", "Unstyled"),
    ("no-bullet", "No bullet"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListProperties {
    pub(crate) ordered: bool,
    pub(crate) style: String,
    pub(crate) start: String,
    pub(crate) reversed: bool,
    pub(crate) interactive: bool,
}

pub(crate) fn new_numbered_list_metadata(
    style: &str,
    start: Option<i64>,
    reversed: bool,
) -> Result<String, String> {
    let defaults = ListProperties {
        ordered: true,
        ..ListProperties::default()
    };
    let requested = ListProperties {
        style: style.into(),
        start: start.map(|value| value.to_string()).unwrap_or_default(),
        reversed,
        ..defaults.clone()
    };
    rewrite_list_metadata("", "\n", &defaults, &requested)
}

pub(crate) fn read_properties(
    source: &str,
    selection: &ListSelection,
) -> Result<ListProperties, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let target = list_property_target(&document, source, selection)?;
    list_properties(&target, source)
}

pub(crate) fn update_properties(
    source: &str,
    selection: &ListSelection,
    requested: &ListProperties,
) -> Result<ListEdit, String> {
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let target = list_property_target(&before, source, selection)?;
    let current = list_properties(&target, source)?;
    let requested = ListProperties {
        style: requested.style.trim().into(),
        start: requested.start.trim().into(),
        ..requested.clone()
    };
    if current == requested {
        return Ok(ListEdit {
            source: source.into(),
            focus_line: Some(selection.list_line),
            selection: Some(selection.clone()),
        });
    }
    let styles = if current.ordered {
        ORDERED_STYLES
    } else {
        UNORDERED_STYLES
    };
    if requested.ordered != current.ordered
        || (requested.style != current.style
            && !styles.iter().any(|(style, _)| *style == requested.style))
    {
        return Err("Choose an available marker style for this list.".into());
    }
    if requested.start != current.start
        && (!current.ordered
            || !requested.start.is_empty()
                && !requested
                    .start
                    .parse::<i64>()
                    .is_ok_and(|number| number > 0))
    {
        return Err("Enter a positive starting number or leave it blank.".into());
    }
    if requested.reversed != current.reversed && !current.ordered {
        return Err("Only numbered lists can reverse their numbering.".into());
    }
    if requested.interactive != current.interactive && current.ordered {
        return Err("Use a bulleted list for clickable checkboxes.".into());
    }

    let old = &source[target.metadata.clone()];
    let eol = if source[target.metadata.end..]
        .split_inclusive('\n')
        .next()
        .is_some_and(|line| line.ends_with("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    let new = rewrite_list_metadata(old, eol, &current, &requested)?;
    let mut edited = String::with_capacity(source.len() - old.len() + new.len());
    edited.push_str(&source[..target.metadata.start]);
    edited.push_str(&new);
    edited.push_str(&source[target.metadata.end..]);

    let mut focus = selection.clone();
    focus.list_line = if target.root_marker == target.first_marker {
        target.root_marker - old.lines().count() + new.lines().count()
    } else {
        target.root_marker
    };
    let after = asciidoc_html5::load_with(&edited, &options);
    let updated = list_property_target(&after, &edited, &focus)?;
    if list_properties(&updated, &edited)? != requested
        || structure(before.child_blocks(), Expected::Reformat(target.list))
            != structure(after.child_blocks(), Expected::Reformat(updated.list))
        || target.list.roles() != updated.list.roles()
        || other_options(target.list) != other_options(updated.list)
    {
        return Err(
            "These settings could not be applied without changing other list content.".into(),
        );
    }
    focus.list_line = updated.root_line;
    Ok(ListEdit {
        source: edited,
        focus_line: Some(focus.list_line),
        selection: Some(focus),
    })
}

struct ListPropertyTarget<'a> {
    list: &'a Block<'a>,
    ordered: bool,
    metadata: Range<usize>,
    first_marker: usize,
    root_marker: usize,
    root_line: usize,
}

fn list_property_target<'a>(
    document: &'a Document<'a>,
    source: &str,
    selection: &ListSelection,
) -> Result<ListPropertyTarget<'a>, String> {
    let locations = SourceLocations::new(document, source);
    let root = root_list(document, &locations, selection.list_line)?;
    let (list, _, _) = selected_item(root, &selection.path)
        .ok_or("The selected list changed. Place the caret in the item again.")?;
    let Block::List(model) = list else {
        unreachable!("verified list")
    };
    let ordered = match model.type_() {
        ListType::Ordered => true,
        ListType::Unordered => false,
        _ => return Err("Marker settings are available for bulleted and numbered lists.".into()),
    };
    let coordinates = || {
        let line = locations.range(list.span())?.start;
        let marker_line = |block: &Block<'_>| {
            locations
                .range(item_marker(block.child_blocks().next()?).span())
                .map(|range| range.start)
        };
        let first_marker = marker_line(list)?;
        let root_marker = marker_line(root)?;
        let root_line = locations.line(root.span().line())?;
        let starts: Vec<_> = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(index, _)| index + 1))
            .collect();
        let metadata =
            *starts.get(line.checked_sub(1)?)?..*starts.get(first_marker.checked_sub(1)?)?;
        source.get(metadata.clone())?;
        Some(ListPropertyTarget {
            list,
            ordered,
            metadata,
            first_marker,
            root_marker,
            root_line,
        })
    };
    coordinates().ok_or_else(|| {
        "This list's settings do not map to writable source in this document.".into()
    })
}

fn list_properties(
    target: &ListPropertyTarget<'_>,
    source: &str,
) -> Result<ListProperties, String> {
    let mut start = "";
    for line in source[target.metadata.clone()].lines() {
        if let Some((_, attrs, _)) = list_attribute_line(line) {
            for entry in list_attribute_fields(attrs)? {
                if let Some((key, value)) = entry.split_once('=')
                    && key.trim() == "start"
                {
                    start = unquote(value.trim()).0;
                }
            }
        }
    }
    let list = target.list;
    Ok(ListProperties {
        ordered: target.ordered,
        style: list.declared_style().unwrap_or_default().into(),
        start: start.into(),
        reversed: list.has_option("reversed"),
        interactive: list.has_option("interactive"),
    })
}

fn other_options<'a>(block: &'a Block<'a>) -> Vec<&'a str> {
    let mut options = block.options();
    options.retain(|option| !matches!(*option, "reversed" | "interactive"));
    options.sort_unstable();
    options
}

fn list_attribute_line(line: &str) -> Option<(&str, &str, &str)> {
    let trimmed = line.trim();
    let contents = trimmed.strip_prefix('[')?.strip_suffix(']')?;
    if contents.starts_with('[') {
        return None;
    }
    let start = line.len() - line.trim_start().len();
    Some((&line[..start], contents, &line[start + trimmed.len()..]))
}

fn list_attribute_fields(attributes: &str) -> Result<Vec<&str>, String> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in attributes.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            } else if ch == '\\' {
                escaped = true;
            }
        } else if ch == ',' {
            fields.push(&attributes[start..index]);
            start = index + 1;
        } else if matches!(ch, '\'' | '"') {
            let prefix = attributes[start..index].trim();
            if prefix.is_empty() || prefix.ends_with('=') {
                quote = Some(ch);
            }
        }
    }
    if quote.is_some() {
        return Err("There is an ambiguous quoted value in the list attributes.".into());
    }
    fields.push(&attributes[start..]);
    Ok(fields)
}

fn unquote(value: &str) -> (&str, &str) {
    if value.len() >= 2 && value.starts_with(['\'', '"']) && value.ends_with(&value[..1]) {
        (&value[1..value.len() - 1], &value[..1])
    } else {
        (value, "")
    }
}

fn update_value(field: &str, value: &str, next: &str) -> String {
    let start = field.len() - value.len() + value.len() - value.trim_start().len();
    let end = start + value.trim().len();
    let (_, quote) = unquote(value.trim());
    format!("{}{quote}{next}{quote}{}", &field[..start], &field[end..])
}

fn rewrite_list_metadata(
    original: &str,
    eol: &str,
    current: &ListProperties,
    requested: &ListProperties,
) -> Result<String, String> {
    let style_changed = current.style != requested.style;
    let start_changed = current.start != requested.start;
    let erase_reversed = current.reversed && !requested.reversed;
    let erase_interactive = current.interactive && !requested.interactive;
    let erase_options = erase_reversed || erase_interactive;
    let erase_option = |name| match name {
        "reversed" => erase_reversed,
        "interactive" => erase_interactive,
        _ => false,
    };
    let mut out = String::new();
    let mut has_style = false;
    let mut has_start = false;
    for line in original.split_inclusive('\n') {
        let Some((leading, attrs, trailing)) = list_attribute_line(line) else {
            out.push_str(line);
            continue;
        };
        let mut fields = Vec::new();
        for (index, field) in list_attribute_fields(attrs)?.into_iter().enumerate() {
            if let Some((name, value)) = field.split_once('=') {
                match name.trim() {
                    "start" if start_changed => {
                        has_start = true;
                        if !requested.start.is_empty() {
                            fields.push(update_value(field, value, &requested.start));
                        }
                    }
                    "opts" | "options" if erase_options => {
                        let (body, _) = unquote(value.trim());
                        if !body.split(',').any(|option| erase_option(option.trim())) {
                            fields.push(field.into());
                            continue;
                        }
                        let remaining: Vec<_> = body
                            .split(',')
                            .filter(|option| !erase_option(option.trim()))
                            .collect();
                        if remaining.iter().any(|option| !option.trim().is_empty()) {
                            fields.push(update_value(field, value, &remaining.join(",")));
                        }
                    }
                    _ => fields.push(field.into()),
                }
            } else if index == 0 && (style_changed || erase_options) {
                let value = field.trim();
                let style_end = value.find(['.', '#', '%']).unwrap_or(value.len());
                let (style, marks) = value.split_at(style_end);
                let mut next = String::from(style);
                if style_changed && !current.style.is_empty() && unquote(style).0 == current.style {
                    next = requested.style.clone();
                    has_style = true;
                }
                if erase_options {
                    let mut remaining = marks;
                    while !remaining.is_empty() {
                        let end = remaining[1..]
                            .find(['.', '#', '%'])
                            .map_or(remaining.len(), |index| index + 1);
                        let (mark, rest) = remaining.split_at(end);
                        if !mark.strip_prefix('%').is_some_and(erase_option) {
                            next.push_str(mark);
                        }
                        remaining = rest;
                    }
                } else {
                    next.push_str(marks);
                }
                if value.is_empty() {
                    fields.push(field.into());
                } else {
                    fields.push(update_value(field, field, &next));
                }
            } else {
                fields.push(field.into());
            }
        }
        let updated = fields.join(",");
        if !attrs.trim().is_empty() && updated.trim().is_empty() {
            continue;
        }
        out.push_str(leading);
        out.push('[');
        out.push_str(&updated);
        out.push(']');
        out.push_str(trailing);
    }
    let mut added = String::new();
    if style_changed && !has_style && !requested.style.is_empty() {
        added.push_str(&requested.style);
    }
    if requested.reversed && !current.reversed {
        added.push_str("%reversed");
    }
    if requested.interactive && !current.interactive {
        added.push_str("%interactive");
    }
    if start_changed && !has_start && !requested.start.is_empty() {
        if !added.is_empty() {
            added.push(',');
        }
        added.push_str("start=");
        added.push_str(&requested.start);
    }
    if !added.is_empty() {
        out.push_str(&format!("[{added}]{eol}"));
    }
    Ok(out)
}

pub(crate) fn edit_item(
    source: &str,
    selection: &ListSelection,
    action: ListAction,
) -> Result<ListEdit, String> {
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let root = root_list(&before, &locations, selection.list_line)?;
    let (parent, siblings, index) = selected_item(root, &selection.path)
        .ok_or("The selected list changed. Place the caret in the item again.")?;
    if matches!(parent, Block::List(list) if list.type_() == ListType::Callout) {
        return Err("Update these callouts with the code listing they describe.".into());
    }
    let selected = siblings[index];

    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(index, _)| index + 1));
    let mut focus = selection.clone();
    let mut focus_boundary = selection.list_line;
    let (edited, expected) = match action {
        ListAction::Up | ListAction::Down => {
            let neighbor = match action {
                ListAction::Up => index.checked_sub(1),
                ListAction::Down => index.checked_add(1).filter(|&next| next < siblings.len()),
                _ => unreachable!("verified movement"),
            }
            .ok_or("There is no other item in the list in that direction.")?;
            let (left, right) = if index < neighbor {
                (index, neighbor)
            } else {
                (neighbor, index)
            };
            if changes_document_attributes(siblings[left])
                || changes_document_attributes(siblings[right])
            {
                return Err(
                    "Moving these items would change where a document attribute takes effect."
                        .into(),
                );
            }
            let first = item_bytes(source, &starts, &locations, siblings[left].span())
                .ok_or("The first list item contains source that could not be moved safely.")?;
            let second = item_bytes(source, &starts, &locations, siblings[right].span())
                .ok_or("The second list item contains source that could not be moved safely.")?;
            let gap = source.get(first.end..second.start)
                .filter(|space| space.trim().is_empty())
                .ok_or("There is authored material between these items. Move it before reordering the list.")?;

            let (first_marker, second_marker) =
                movable_markers(source, &starts, &locations, siblings[left], siblings[right])?;
            let mut edited = String::with_capacity(source.len());
            edited.push_str(&source[..first.start]);
            append_item(
                &mut edited,
                source,
                second.clone(),
                second_marker.as_ref(),
                first_marker.as_ref().map(|range| &source[range.clone()]),
            )?;
            edited.push_str(gap);
            append_item(
                &mut edited,
                source,
                first,
                first_marker.as_ref(),
                second_marker.as_ref().map(|range| &source[range.clone()]),
            )?;
            edited.push_str(&source[second.end..]);
            focus.path.last_mut().expect("verified selection").item = neighbor;
            (
                edited,
                Expected::Swap {
                    list: parent,
                    left,
                    right,
                },
            )
        }
        ListAction::Delete => {
            // Removing the final item also removes the list's own title and attributes.
            let removed = if siblings.len() == 1 {
                parent
            } else {
                selected
            };
            if changes_document_attributes(removed) {
                return Err(
                    "Deleting this item would change where a document attribute takes effect."
                        .into(),
                );
            }
            let span = removed.span();
            let extent = locations
                .range(span)
                .ok_or("This list item includes source that could not be removed safely.")?;
            focus_boundary = extent.start;
            let core = item_bytes(source, &starts, &locations, span)
                .ok_or("This list item does not occupy complete source lines.")?;
            let mut after = extent.end + 1;
            let start_of = |line: usize| starts.get(line - 1).copied().unwrap_or(source.len());
            while starts
                .get(after - 1)
                .is_some_and(|&offset| offset < source.len())
                && source[start_of(after)..start_of(after + 1)]
                    .trim()
                    .is_empty()
            {
                after += 1;
            }
            if !source[start_of(after)..].trim().is_empty()
                && locations.line(span.line() + after - extent.start) != Some(after)
            {
                return Err("The following source contains directives or hidden content that could belong to this list item.".into());
            }
            let start = if siblings.len() == 1 {
                attached_list_start(&before, source, parent, core.start)
            } else {
                core.start
            };
            let mut edited = String::with_capacity(source.len());
            edited.push_str(&source[..start]);
            let mut next = start_of(after);
            // For an explicitly numbered list, move each later marker into
            // the number vacated by its predecessor, as the displayed list does.
            for pair in siblings[index..].windows(2) {
                let (old, new) = movable_markers(source, &starts, &locations, pair[0], pair[1])?;
                if let (Some(old), Some(new)) = (old, new) {
                    if new.start < next {
                        return Err(
                            "The numbering of this list could not be updated safely.".into()
                        );
                    }
                    edited.push_str(&source[next..new.start]);
                    edited.push_str(&source[old]);
                    next = new.end;
                }
            }
            edited.push_str(&source[next..]);

            if siblings.len() > 1 {
                let step = focus.path.last_mut().expect("verified selection");
                step.items -= 1;
                step.item = index.min(step.items - 1);
            } else {
                focus.path.pop();
                if let Some(step) = focus.path.last_mut() {
                    step.child_list = None;
                }
            }
            (edited, Expected::Remove(removed))
        }
        ListAction::InsertBefore | ListAction::InsertAfter => {
            let after = matches!(action, ListAction::InsertAfter);
            let edited = insert_sibling(source, &starts, &locations, &siblings, index, after)?;
            let step = focus.path.last_mut().expect("verified selection");
            step.item = index + usize::from(after);
            step.items += 1;
            (edited, Expected::Unchanged)
        }
    };

    let after = asciidoc_html5::load_with(&edited, &options);
    let actual = if matches!(action, ListAction::InsertBefore | ListAction::InsertAfter) {
        let locations = SourceLocations::new(&after, &edited);
        let root = root_list(&after, &locations, focus.list_line)?;
        let (_, siblings, index) = selected_item(root, &focus.path)
            .ok_or("This item could not be inserted at the selected list level.")?;
        let new_item = siblings[index];
        let mut children = new_item.child_blocks();
        if !matches!(children.next(), Some(Block::Simple(text)) if text.content().original().data() == NEW_ITEM_TEXT)
            || children.next().is_some()
            || new_item.id().is_some()
            || !new_item.roles().is_empty()
            || locations.range(new_item.span()).is_none()
        {
            return Err("The new item would take over existing content or formatting.".into());
        }
        Expected::Remove(new_item)
    } else {
        Expected::Unchanged
    };
    if structure(before.child_blocks(), expected) != structure(after.child_blocks(), actual) {
        return Err(
            "This change would alter the structure or numbering of the surrounding list.".into(),
        );
    }

    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &original_html, &edited_html) {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”. Update that link before editing this item."
        ));
    }

    let selection = (!focus.path.is_empty()).then_some(focus);
    let focus_line = selection.as_ref().map(|focus| focus.list_line).or_else(|| {
        neighboring_focus(
            &after,
            &SourceLocations::new(&after, &edited),
            focus_boundary,
        )
    });
    Ok(ListEdit {
        source: edited,
        focus_line,
        selection,
    })
}

/// Count the task markers that would be affected, excluding descendants.
pub(crate) fn task_counts(
    source: &str,
    selection: &ListSelection,
) -> Result<Option<(usize, usize)>, String> {
    let document = load_description_source(source, &preview_options());
    let target = list_property_target(&document, source, selection)?;
    let mut total = 0;
    let mut done = 0;
    for item in target.list.child_blocks() {
        if let Block::ListItem(item) = item
            && let Some(checked) = item.checkbox()
        {
            total += 1;
            done += usize::from(checked);
        }
    }
    Ok((total > 0).then_some((done, total)))
}

fn status_text(done: bool) -> &'static str {
    if done { "Done — " } else { "To do — " }
}

/// Change the marker family at the selected level. Pressing the current
/// list button again turns flat items into separate body paragraphs.
pub(crate) fn convert_list(
    source: &str,
    selection: &ListSelection,
    ordered: bool,
) -> Result<ListEdit, String> {
    change_markers(source, selection, ordered, None)
}

/// Only the checklist confirmation form can replace completion markers.
/// A bulleted checklist becomes ordinary bullets, never loose paragraphs.
pub(crate) fn convert_checklist(
    source: &str,
    selection: &ListSelection,
    ordered: bool,
    keep_status: bool,
) -> Result<ListEdit, String> {
    change_markers(source, selection, ordered, Some(keep_status))
}

fn change_markers(
    source: &str,
    selection: &ListSelection,
    ordered: bool,
    keep_status: Option<bool>,
) -> Result<ListEdit, String> {
    const UNSAFE: &str = "Changing this list would also change other text or formatting.";
    const UNMAPPED: &str = "This list crosses a hidden or included part of the document.";
    let options = preview_options();
    let before = load_description_source(source, &options);
    let locations = SourceLocations::new(&before, source);
    let target = list_property_target(&before, source, selection)?;
    let current = list_properties(&target, source)?;
    let unwrap = current.ordered == ordered && keep_status.is_none();
    let list = target.list;
    locations.range(list.span()).ok_or(UNMAPPED)?;
    if matches!(list, Block::List(model) if model.is_checklist()) != keep_status.is_some() {
        return Err("Select the list again to review how its task status will change.".into());
    }
    if !ORDERED_STYLES
        .iter()
        .chain(UNORDERED_STYLES)
        .any(|(name, _)| *name == current.style)
    {
        return Err("This list has a special style. Choose a standard marker style first.".into());
    }
    if unwrap && selection.path.len() != 1 {
        return Err("Outdent the items before turning them into paragraphs.".into());
    }
    let retain_bullets = keep_status.is_some() && !ordered;
    let requested = if retain_bullets {
        ListProperties { interactive: false, ..current.clone() }
    } else {
        ListProperties { ordered, ..Default::default() }
    };
    let old = &source[target.metadata.clone()];
    let metadata = rewrite_list_metadata(old, "\n", &current, &requested)?;
    let removed = old
        .lines()
        .count()
        .checked_sub(metadata.lines().count())
        .ok_or(UNSAFE)?;
    let starts = physical_line_starts(source);
    let mut changes = vec![(target.metadata.clone(), metadata)];
    let mut focus_line = None;
    let mut added = 0;
    let index = selection.path.last().ok_or(UNSAFE)?.item;
    let symbol = if ordered { "." } else { "*" };
    let replacement = symbol.repeat(selection.path.len());
    let mut statuses = Vec::new();
    for (position, item) in list.child_blocks().enumerate() {
        let marker = item_marker(item).span();
        let line = locations.range(marker).ok_or(UNMAPPED)?.start;
        let bytes = marker_bytes(source, &starts, &locations, marker).ok_or(UNMAPPED)?;
        if let Some(keep) = keep_status {
            let Block::ListItem(model) = item else { return Err(UNMAPPED.into()) };
            let status = model.checkbox();
            statuses.push(status);
            if let Some(done) = status {
                let tail = &source[bytes.end..];
                let label = tail.trim_start_matches([' ', '\t']);
                let at = source.len() - label.len();
                if !matches!(label.get(..4), Some("[x] " | "[*] " | "[ ] ")) {
                    return Err(UNMAPPED.into());
                }
                // Preserve both runs of authored whitespace. Insert a visible
                // status only after any padding following the checkbox.
                let rest = &label[4..];
                let gap = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                let prefix = if keep { status_text(done) } else { "" };
                changes.push((at..at + 4 + gap, format!("{}{prefix}", &rest[..gap])));
            }
        }
        if unwrap {
            if item.child_blocks().count() != 1
                || !matches!(item.child_blocks().next(), Some(Block::Simple(_)))
                || item.anchor().is_some()
                || item.attrlist().is_some()
            {
                return Err("Move nested items and attached blocks out of this list before turning it into paragraphs.".into());
            }
            let start = starts[line - 1];
            let end = bytes.end
                + source[bytes.end..]
                    .bytes()
                    .take_while(|c| matches!(c, b' ' | b'\t'))
                    .count();
            if !source[start..bytes.start].trim().is_empty() {
                return Err(UNMAPPED.into());
            }
            let separator = if position == 0
                || source[..start]
                    .lines()
                    .next_back()
                    .is_some_and(|s| s.trim().is_empty())
            {
                ""
            } else {
                added += 1;
                if source[..start].ends_with("\r\n") {
                    "\r\n"
                } else {
                    "\n"
                }
            };
            changes.push((start..end, separator.to_owned()));
        } else if !retain_bullets {
            changes.push((bytes, replacement.clone()));
            // A mixed list can use the marker we're about to introduce.
            // Disambiguate only colliding descendants. An independent list
            // inside an attached example remains untouched.
            avoid_marker_collision(item, &replacement, &mut |child, value| {
                let bytes = marker_bytes(source, &starts, &locations, item_marker(child).span())
                    .ok_or(UNMAPPED)?;
                changes.push((bytes, value));
                Ok(())
            })?;
        }
        if position == index {
            focus_line = Some(line - removed + added);
        }
    }
    let edited = replace_list_ranges(source, changes)?;
    let after = load_description_source(&edited, &options);
    let focus = if unwrap {
        if structure(before.child_blocks(), Expected::Paragraphs(Some(list)))
            != structure(after.child_blocks(), Expected::Paragraphs(None))
        {
            return Err(UNSAFE.into());
        }
        None
    } else {
        let mut focus = selection.clone();
        if target.root_marker == target.first_marker {
            focus.list_line = target.root_marker - removed;
        }
        let updated = list_property_target(&after, &edited, &focus)?;
        let (old_shape, new_shape) = if let Some(keep) = keep_status {
            if matches!(updated.list, Block::List(model) if model.is_checklist()) {
                return Err("Some of the remaining text would be read as a new checkbox. Keep the completion status as text.".into());
            }
            (
                Expected::ConvertTasks(list, None),
                Expected::ConvertTasks(updated.list, keep.then_some(statuses.as_slice())),
            )
        } else {
            (Expected::Convert(list), Expected::Convert(updated.list))
        };
        if list_properties(&updated, &edited)? != requested
            || structure(before.child_blocks(), old_shape)
                != structure(after.child_blocks(), new_shape)
            || other_options(list) != other_options(updated.list)
        {
            return Err(UNSAFE.into());
        }
        focus.list_line = updated.root_line;
        Some(focus)
    };
    check_list_targets(&before, &after, &options)?;
    Ok(ListEdit {
        source: edited,
        focus_line,
        selection: focus,
    })
}

fn avoid_marker_collision(
    item: &Block<'_>,
    marker: &str,
    replace: &mut impl FnMut(&Block<'_>, String) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    for list in item
        .child_blocks()
        .filter(|block| matches!(block, Block::List(_)))
    {
        for child in list.child_blocks() {
            if item_marker(child).span().data() == marker {
                let deeper = format!("{marker}{}", &marker[..1]);
                replace(child, deeper.clone())?;
                avoid_marker_collision(child, &deeper, replace)?;
            } else {
                avoid_marker_collision(child, marker, replace)?;
            }
        }
    }
    Ok(())
}

/// Indent the selected branch under its previous sibling, or promote it to
/// immediately after its parent. In both directions the source stays in the
/// same reading order. Only parsed marker tokens can change.
pub(crate) fn reindent_item(
    source: &str,
    selection: &ListSelection,
    outdent: bool,
) -> Result<ListEdit, String> {
    const UNSAFE: &str = "Changing the list level would also change other content or formatting.";
    const UNMAPPED: &str = "This list crosses a hidden or included part of the document.";
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let root = root_list(&before, &locations, selection.list_line)?;
    let (list, items, index) = selected_item(root, &selection.path)
        .ok_or("The selected list changed. Place the caret in the item again.")?;
    let Block::List(model) = list else {
        return Err(UNSAFE.into());
    };
    if !matches!(model.type_(), ListType::Ordered | ListType::Unordered) {
        return Err("Choose an item in a bulleted or numbered list.".into());
    }
    locations.range(root.span()).ok_or(UNMAPPED)?;
    let item = items[index];
    let line = locations
        .range(item_marker(item).span())
        .ok_or(UNMAPPED)?
        .start;
    let starts = physical_line_starts(source);
    let mut changes = Vec::new();
    let mut replace = |block: &Block<'_>, value: String| -> Result<(), &'static str> {
        let marker = item_marker(block).span();
        if marker.data() != value {
            let range = marker_bytes(source, &starts, &locations, marker).ok_or(UNMAPPED)?;
            changes.push((range, value));
        }
        Ok(())
    };

    let mut focus = selection.clone();
    let mut new_child_list = false;
    let following = &items[index + 1..];
    if outdent {
        focus.path.pop();
        let parent = focus
            .path
            .last_mut()
            .ok_or("This item is already at the top level.")?;
        parent.child_list = None;
        let (_, outer, position) = selected_item(root, &focus.path).ok_or(UNSAFE)?;
        let mut marker = MarkerSequence::after(outer[position]);
        replace(item, marker.take()?)?;
        for sibling in &outer[position + 1..] {
            replace(sibling, marker.take()?)?;
        }
        let step = focus.path.last_mut().ok_or(UNSAFE)?;
        step.item += 1;
        step.items += 1;

        // Following peers stay at their previous depth, becoming children
        // of the promoted item. Continue an existing sublist when present.
        if !following.is_empty() {
            let mut marker = if let Some(children) = trailing_list(item) {
                let last = children.child_blocks().last().ok_or(UNSAFE)?;
                let mut marker = MarkerSequence::after(last);
                if let Some(value) = shifted_child_marker(last, model.type_(), true) {
                    marker.value = value;
                }
                marker
            } else {
                new_child_list = true;
                MarkerSequence::starting_at(items[0])
            };
            for sibling in following {
                replace(sibling, marker.take()?)?;
            }
        }
    } else {
        let previous = index
            .checked_sub(1)
            .ok_or("The first item has no previous item to nest under.")?;
        let owner = items[previous];
        let nested = trailing_list(owner);
        let existing = owner
            .child_blocks()
            .filter(|b| matches!(b, Block::List(_)))
            .count();
        let count = if let Some(nested) = nested {
            let last = nested.child_blocks().last().ok_or(UNSAFE)?;
            replace(item, MarkerSequence::after(last).take()?)?;
            nested.child_blocks().count()
        } else {
            new_child_list = true;
            let marker = match item_marker(item) {
                ListItemMarker::Asterisks(span) => format!("{}*", span.data()),
                ListItemMarker::Dots(span) => format!("{}.", span.data()),
                ListItemMarker::Hyphen(_) | ListItemMarker::Bullet(_) => "**".to_owned(),
                _ => "..".to_owned(),
            };
            replace(item, marker)?;
            0
        };
        let step = focus.path.last_mut().ok_or(UNSAFE)?;
        step.items -= 1;
        step.item = previous;
        step.child_list = Some(existing - usize::from(nested.is_some()));
        focus.path.push(ListStep {
            item: count,
            items: count + 1,
            child_list: None,
        });
        if explicit_ordinal(&item_marker(item)) {
            for pair in items[index..].windows(2) {
                replace(pair[1], item_marker(pair[0]).span().data().to_owned())?;
            }
        }
    }

    shift_child_markers(item, model.type_(), outdent, &mut replace)?;
    let edited = replace_list_ranges(source, changes)?;
    let after = asciidoc_html5::load_with(&edited, &options);
    let updated = SourceLocations::new(&after, &edited);
    let root = root_list(&after, &updated, focus.list_line)?;
    let (destination, siblings, position) = selected_item(root, &focus.path).ok_or(UNSAFE)?;
    let moved = siblings[position];
    if updated
        .range(item_marker(moved).span())
        .map(|range| range.start)
        != Some(line)
    {
        return Err(UNSAFE.into());
    }
    let old = Expected::Reindent {
        shift: Some((item, outdent)),
        wrapper: (outdent && index == 0).then_some(list),
    };
    let new = Expected::Reindent {
        shift: None,
        wrapper: if !new_child_list {
            None
        } else if outdent {
            Some(trailing_list(moved).ok_or(UNSAFE)?)
        } else {
            Some(destination)
        },
    };
    if structure(before.child_blocks(), old) != structure(after.child_blocks(), new) {
        return Err(UNSAFE.into());
    }
    check_list_targets(&before, &after, &options)?;
    Ok(ListEdit {
        source: edited,
        focus_line: Some(line),
        selection: Some(focus),
    })
}

fn replace_list_ranges(
    source: &str,
    mut changes: Vec<(Range<usize>, String)>,
) -> Result<String, String> {
    // Empty metadata can start at the first marker's offset.
    changes.sort_unstable_by_key(|(range, _)| (range.start, range.end));
    let mut edited = String::with_capacity(source.len());
    let mut cursor = 0;
    for (range, value) in changes {
        edited.push_str(
            source
                .get(cursor..range.start)
                .ok_or("The list edits overlap.")?,
        );
        edited.push_str(&value);
        cursor = range.end;
    }
    edited.push_str(&source[cursor..]);
    Ok(edited)
}

fn check_list_targets(
    before: &Document<'_>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<(), String> {
    let original_html = asciidoc_html5::convert_document_with(before, options);
    let edited_html = asciidoc_html5::convert_document_with(after, options);
    if let Some(id) = broken_target(before, after, &original_html, &edited_html) {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”."
        ));
    }
    Ok(())
}

fn trailing_list<'a>(item: &'a Block<'a>) -> Option<&'a Block<'a>> {
    item.child_blocks().last().filter(|block| {
        matches!(block, Block::List(list) if matches!(list.type_(), ListType::Unordered | ListType::Ordered))
    })
}

fn shifted_child_marker(item: &Block<'_>, kind: ListType, outdent: bool) -> Option<String> {
    let (symbol, width) = match item_marker(item) {
        ListItemMarker::Asterisks(span) if kind == ListType::Unordered => ("*", span.data().len()),
        ListItemMarker::Dots(span) if kind == ListType::Ordered => (".", span.data().len()),
        _ => return None,
    };
    (width > 1).then(|| symbol.repeat(if outdent { width - 1 } else { width + 1 }))
}

// Descend through list items only. An attached example can contain its own
// independent lists, and literal lines can look exactly like item markers.
fn shift_child_markers(
    item: &Block<'_>,
    kind: ListType,
    outdent: bool,
    replace: &mut impl FnMut(&Block<'_>, String) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    for list in item
        .child_blocks()
        .filter(|block| matches!(block, Block::List(_)))
    {
        for child in list.child_blocks() {
            if let Some(value) = shifted_child_marker(child, kind, outdent) {
                replace(child, value)?;
            }
            shift_child_markers(child, kind, outdent, replace)?;
        }
    }
    Ok(())
}

struct MarkerSequence<'a> {
    style: ListItemMarker<'a>,
    value: String,
    advance: bool,
}

impl<'a> MarkerSequence<'a> {
    fn starting_at(item: &'a Block<'a>) -> Self {
        let style = item_marker(item);
        Self {
            value: style.span().data().to_owned(),
            style,
            advance: false,
        }
    }

    fn after(item: &'a Block<'a>) -> Self {
        Self {
            advance: true,
            ..Self::starting_at(item)
        }
    }

    fn take(&mut self) -> Result<String, &'static str> {
        if matches!(
            self.style,
            ListItemMarker::DefinedTerm { .. } | ListItemMarker::Callout(_)
        ) {
            return Err("Choose a bulleted or numbered list as the destination.");
        }
        if self.advance && explicit_ordinal(&self.style) {
            self.value = advance_explicit_marker(&self.style, &self.value)
                .ok_or("This list has reached the last number its marker style can represent.")?;
        }
        self.advance = true;
        Ok(self.value.clone())
    }
}

/// An empty draft lives only in the canvas. On its first input use the same
/// numbered sibling insertion as the item controls and replace only that
/// sibling's principal text, before returning anything to document history.
pub(crate) fn draft_item(
    source: &str,
    selection: &ListSelection,
    after: bool,
    text: &str,
) -> Result<ListEdit, String> {
    const ERROR: &str = "This text would change the structure of the new list item.";
    if text.trim().is_empty() {
        return Err("Type some text to start the new list item.".into());
    }
    let action = if after {
        ListAction::InsertAfter
    } else {
        ListAction::InsertBefore
    };
    let mut edit = edit_item(source, selection, action)?;
    let next = edit.selection.as_ref().ok_or(ERROR)?;
    let options = preview_options();
    let inserted = edit.source.clone();
    let before = asciidoc_html5::load_with(&inserted, &options);
    let (placeholder, range, line) = principal_text(&before, &inserted, next).ok_or(ERROR)?;
    if inserted[range.clone()] != *NEW_ITEM_TEXT {
        return Err(ERROR.into());
    }
    let text = crate::line_ends::restore(text.to_owned(), crate::line_ends::is_crlf(source));
    edit.source.replace_range(range, &text);
    let updated = asciidoc_html5::load_with(&edit.source, &options);
    let (principal, range, actual) = principal_text(&updated, &edit.source, next).ok_or(ERROR)?;
    if line != actual
        || edit.source[range] != *text.trim_end_matches([' ', '\t'])
        || structure(
            before.child_blocks(),
            Expected::ChangeText(placeholder, placeholder),
        ) != structure(
            updated.child_blocks(),
            Expected::ChangeText(principal, principal),
        )
    {
        return Err(ERROR.into());
    }
    check_list_targets(&before, &updated, &options)?;
    edit.focus_line = Some(actual);
    Ok(edit)
}

/// Return the one-based insertion index for source::insert_block when the
/// writer presses Enter again in an empty top-level draft. The next item's
/// marker alone is insufficient: it can own an anchor or an attribute line.
pub(crate) fn draft_paragraph_line(
    source: &str,
    selection: &ListSelection,
    after: bool,
) -> Option<usize> {
    if selection.path.len() != 1 {
        return None;
    }
    let document = asciidoc_html5::load_with(source, &preview_options());
    let locations = SourceLocations::new(&document, source);
    let root = root_list(&document, &locations, selection.list_line).ok()?;
    let (list, items, index) = selected_item(root, &selection.path)?;
    if !matches!(list, Block::List(model) if matches!(model.type_(), ListType::Ordered | ListType::Unordered))
    {
        return None;
    }
    let span = locations.range(list.span())?;
    let boundary = index + usize::from(after);
    if boundary == 0 {
        return Some(span.start);
    }
    if let Some(next) = items.get(boundary) {
        let starts = physical_line_starts(source);
        let marker = item_bytes(source, &starts, &locations, next.span())?;
        let at = insertion_start(&starts, &locations, next, marker.start).ok()?;
        return Some(starts.binary_search(&at).ok()? + 1);
    }
    // At the end of the list keep the existing blank separator above the
    // new paragraph. insert_block supplies one below it when text follows.
    let next = source
        .lines()
        .skip(span.end)
        .position(|line| !line.trim().is_empty());
    Some(next.map_or_else(
        || crate::source::end_line(source),
        |offset| span.end + offset + 1,
    ))
}

/// Split a projected item's principal text. Attachments stay owned by the
/// original item, and the new sibling uses the enclosing list's numbering.
pub(crate) fn split_item(
    source: &str,
    selection: &ListSelection,
    line: usize,
    left: &str,
    right: &str,
) -> Result<ListEdit, String> {
    const ERROR: &str = "The selected list text could not be split safely.";
    let left = left.trim_end();
    let right = right.trim_start();
    if left.trim().is_empty() || right.trim().is_empty() {
        return Err(ERROR.into());
    }
    let crlf = crate::line_ends::is_crlf(source);
    let left = crate::line_ends::restore(left.to_owned(), crlf);
    let right = crate::line_ends::restore(right.to_owned(), crlf);
    let mut edit = edit_item(source, selection, ListAction::InsertAfter)?;
    let next = edit.selection.as_ref().ok_or(ERROR)?;
    let mut prior = next.clone();
    prior.path.last_mut().ok_or(ERROR)?.item -= 1;

    let options = preview_options();
    let inserted = edit.source.clone();
    let before = asciidoc_html5::load_with(&inserted, &options);
    let (first, first_range, first_line) =
        principal_text(&before, &inserted, &prior).ok_or(ERROR)?;
    let (second, second_range, _) = principal_text(&before, &inserted, next).ok_or(ERROR)?;
    if first_line != line
        || first_range.end > second_range.start
        || inserted[second_range.clone()] != *NEW_ITEM_TEXT
    {
        return Err(ERROR.into());
    }
    edit.source.replace_range(second_range, &right);
    edit.source.replace_range(first_range, &left);

    let after = asciidoc_html5::load_with(&edit.source, &options);
    let (updated_first, first_range, _) =
        principal_text(&after, &edit.source, &prior).ok_or(ERROR)?;
    let (updated_second, second_range, second_line) =
        principal_text(&after, &edit.source, next).ok_or(ERROR)?;
    if edit.source[first_range] != *left
        || edit.source[second_range] != *right
        || structure(before.child_blocks(), Expected::ChangeText(first, second))
            != structure(
                after.child_blocks(),
                Expected::ChangeText(updated_first, updated_second),
            )
    {
        return Err(ERROR.into());
    }
    let before_html = asciidoc_html5::convert_document_with(&before, &options);
    let after_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &before_html, &after_html) {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”."
        ));
    }
    edit.focus_line = Some(second_line);
    Ok(edit)
}

fn principal_text<'a>(
    document: &'a Document<'a>,
    source: &str,
    selection: &ListSelection,
) -> Option<(&'a Block<'a>, Range<usize>, usize)> {
    let locations = SourceLocations::new(document, source);
    let root = root_list(document, &locations, selection.list_line).ok()?;
    let (_, siblings, index) = selected_item(root, &selection.path)?;
    let item = siblings[index];
    if matches!(item_marker(item), ListItemMarker::DefinedTerm { .. }) {
        return None;
    }
    let block = item.child_blocks().next()?;
    let Block::Simple(paragraph) = block else {
        return None;
    };
    let span = paragraph.content().original();
    let lines = locations.range(span)?;
    let mut physical = source.split_inclusive('\n').scan(0, |offset, line| {
        let start = *offset;
        *offset += line.len();
        Some((start, line))
    });
    let (first_offset, first) = physical.nth(lines.start - 1)?;
    let column = first.char_indices().nth(span.col().checked_sub(1)?)?.0;
    let start = first_offset + column;
    let end = if lines.start == lines.end {
        start + span.data().len()
    } else {
        let (last_offset, _) = physical.nth(lines.end - lines.start - 1)?;
        last_offset + span.data().lines().last()?.len()
    };
    let authored = source.get(start..end)?;
    (authored == span.data() || authored.replace("\r\n", "\n") == span.data()).then_some((
        block,
        start..end,
        lines.start,
    ))
}

pub(crate) fn set_item_task(
    source: &str,
    selection: &ListSelection,
    done: Option<bool>,
) -> Result<ListEdit, String> {
    const UNMAPPED: &str = "This task does not have a writable checkbox position.";
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let root = root_list(&before, &locations, selection.list_line)?;
    let (_, items, index) = selected_item(root, &selection.path).ok_or(UNMAPPED)?;
    let selected = items[index];
    let Block::ListItem(item) = selected else {
        return Err(UNMAPPED.into());
    };
    let (_, principal, line) = principal_text(&before, source, selection).ok_or(UNMAPPED)?;
    let marker = item.list_item_marker().span();
    if locations.line(marker.line()) != Some(line) {
        return Err(UNMAPPED.into());
    }
    let current = item.checkbox();
    let wanted = done.or_else(|| current.is_none().then_some(false));
    let mut edit = ListEdit {
        source: source.into(),
        focus_line: Some(line),
        selection: Some(selection.clone()),
    };
    if current == wanted {
        return Ok(edit);
    }

    let token = if wanted == Some(true) { "[x]" } else { "[ ]" };
    if current.is_some() {
        let starts = physical_line_starts(source);
        let marker = marker_bytes(source, &starts, &locations, marker).ok_or(UNMAPPED)?;
        let prefix = source.get(marker.end..principal.start).ok_or(UNMAPPED)?;
        let trimmed = prefix.trim_start_matches([' ', '\t']);
        let start = marker.end + prefix.len() - trimmed.len();
        let existing = trimmed
            .get(..3)
            .filter(|value| matches!(*value, "[ ]" | "[x]" | "[*]"))
            .ok_or(UNMAPPED)?;
        let end = start + existing.len();
        match wanted {
            Some(_) => edit.source.replace_range(start..end, token),
            None => {
                let gap = usize::from(source[end..principal.start].starts_with(' '));
                edit.source.replace_range(start..end + gap, "");
            }
        }
    } else {
        edit.source
            .insert_str(principal.start, &format!("{token} "));
    }

    let after = asciidoc_html5::load_with(&edit.source, &options);
    let locations = SourceLocations::new(&after, &edit.source);
    let root = root_list(&after, &locations, selection.list_line)?;
    let (_, items, index) = selected_item(root, &selection.path).ok_or(UNMAPPED)?;
    let updated = items[index];
    if !matches!(updated, Block::ListItem(item) if item.checkbox() == wanted)
        || structure(before.child_blocks(), Expected::ChangeTask(selected))
            != structure(after.child_blocks(), Expected::ChangeTask(updated))
    {
        return Err("Changing this task would affect surrounding list content.".into());
    }
    Ok(edit)
}

#[derive(Clone, Copy)]
pub(crate) enum Attachment {
    Image,
    Table,
}

/// Locate the physical continuation immediately above a mapped child block.
pub(crate) fn attachment_connector(lines: &[&str], start: usize) -> Option<usize> {
    let before = lines.get(..start.checked_sub(1)?)?;
    let index = before.iter().rposition(|line| !line.trim().is_empty())?;
    (before[index].trim() == "+").then_some(index)
}

/// A continued block owns the connector directly above it. Removing only its
/// rendered source lines can attach the next block to the wrong list item.
pub(crate) fn remove_attachment(
    source: &str,
    line: usize,
    kind: Attachment,
) -> Result<Option<ListEdit>, String> {
    const UNMAPPED: &str = "This attachment's list connector could not be located safely.";
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let mut matches = before.descendant_blocks().filter_map(|owner| {
        let Block::ListItem(item) = owner else {
            return None;
        };
        let attachment = item.child_blocks().find(|block| {
            let Some(range) = locations.range(block.span()) else {
                return false;
            };
            match (kind, block) {
                (Attachment::Image, Block::Media(media)) if media.type_() == MediaType::Image => {
                    range.start <= line && line <= range.end
                }
                (Attachment::Table, Block::Table(_)) => range.start == line,
                _ => false,
            }
        })?;
        Some((item, attachment))
    });
    let Some((owner, attachment)) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(UNMAPPED.into());
    }
    let starts = physical_line_starts(source);
    let range = locations.range(attachment.span()).ok_or(UNMAPPED)?;
    let bytes = item_bytes(source, &starts, &locations, attachment.span()).ok_or(UNMAPPED)?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let connector = attachment_connector(&lines, range.start)
        .and_then(|line| starts.get(line).copied())
        .ok_or(UNMAPPED)?;
    let end = bytes.end
        + if source[bytes.end..].starts_with("\r\n") {
            2
        } else {
            usize::from(source[bytes.end..].starts_with('\n'))
        };
    let mut edited = source.to_owned();
    edited.replace_range(connector..end, "");
    let after = asciidoc_html5::load_with(&edited, &options);
    if changes_document_attributes(attachment)
        || structure(before.child_blocks(), Expected::Remove(attachment))
            != structure(after.child_blocks(), Expected::Unchanged)
    {
        return Err("Removing this attachment would affect surrounding list content.".into());
    }
    let before_html = asciidoc_html5::convert_document_with(&before, &options);
    let after_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &before_html, &after_html) {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”."
        ));
    }
    Ok(Some(ListEdit {
        source: edited,
        focus_line: locations.line(owner.list_item_marker().span().line()),
        selection: None,
    }))
}

fn physical_line_starts(source: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect()
}

/// A continued list owns the connector only while deleting the whole list.
/// A '+' in unrelated text or before a surviving first item stays in place.
fn attached_list_start<'a>(
    document: &'a Document<'a>,
    source: &str,
    list: &'a Block<'a>,
    start: usize,
) -> usize {
    let mut at = start;
    for line in source[..start].split_inclusive('\n').rev() {
        at -= line.len();
        if line.trim().is_empty() {
            continue;
        }
        if line.trim() == "+"
            && document.descendant_blocks().any(|owner| {
                matches!(owner, Block::ListItem(_))
                    && owner.child_blocks().any(|child| std::ptr::eq(child, list))
            })
        {
            return at;
        }
        break;
    }
    start
}

/// The insert form creates a standalone list. In a continuation, a marker
/// already used by an ancestor would instead start a sibling of that ancestor.
/// Rewrite only the parsed outer markers of the new list, never its body.
fn nest_list_attachment(
    snippet: &str,
    root: &Block<'_>,
    selection: &ListSelection,
    isolate: bool,
) -> Result<Option<String>, String> {
    const UNMAPPED: &str = "The new list's markers could not be nested safely.";
    if !snippet
        .lines()
        .any(|line| line.starts_with("* ") || line.starts_with(". ") || line.contains(":: "))
    {
        return Ok(None);
    }
    let fragment = asciidoc_html5::load_with(snippet, &preview_options());
    let mut blocks = fragment.child_blocks();
    let Some(block @ Block::List(model)) = blocks.next() else {
        return Ok(None);
    };
    if blocks.next().is_some() || model.type_() == ListType::Callout {
        return Ok(None);
    }
    // Two adjacent sublists at a nested level would merge or adopt each
    // other. A transparent open block keeps their ownership independent.
    if isolate {
        return Ok(Some(crate::authoring::delimited("", "--", snippet)));
    }
    let token = match model.type_() {
        ListType::Unordered => "*",
        ListType::Ordered => ".",
        ListType::Description => ":",
        _ => return Ok(Some(snippet.to_owned())),
    };
    let mut depth = 0;
    let mut ancestor = root;
    for step in &selection.path {
        let item = ancestor.child_blocks().nth(step.item).ok_or(UNMAPPED)?;
        if matches!(ancestor, Block::List(list) if list.type_() == model.type_()) {
            let width = match item_marker(item) {
                ListItemMarker::Asterisks(span) | ListItemMarker::Dots(span) => span.data().len(),
                ListItemMarker::DefinedTerm { marker, .. } => marker.data().len(),
                _ => 1,
            };
            depth = (depth + 1).max(width);
        }
        if let Some(child) = step.child_list {
            ancestor = item
                .child_blocks()
                .filter(|block| matches!(block, Block::List(_)))
                .nth(child)
                .ok_or(UNMAPPED)?;
        }
    }
    if depth == 0 {
        return Ok(Some(snippet.to_owned()));
    }
    // Asciidoctor supports two, three or four colons. A further level
    // needs its own block so an extra colon cannot become part of the term.
    if token == ":" && depth >= 4 {
        return Ok(Some(crate::authoring::delimited("", "--", snippet)));
    }
    let starts = physical_line_starts(snippet);
    let locations = SourceLocations::new(&fragment, snippet);
    let mut edits = Vec::new();
    for item in block.child_blocks() {
        let (marker, expected) = match item_marker(item) {
            ListItemMarker::DefinedTerm { marker, .. } => (marker, "::"),
            other => (other.span(), token),
        };
        if marker.data() != expected {
            return Ok(Some(snippet.to_owned()));
        }
        let range = marker_bytes(snippet, &starts, &locations, marker).ok_or(UNMAPPED)?;
        edits.push((range, token.repeat(depth + 1)));
    }
    replace_list_ranges(snippet, edits).map(Some)
}

pub(crate) fn insert_block(
    source: &str,
    selection: &ListSelection,
    block_source: &str,
) -> Result<ListEdit, String> {
    insert_in_list(source, selection, block_source, false)
}

/// Callout lists have a separate numbering model. Only the paired editor
/// calls this path, after locating the corresponding code and explanation.
pub(crate) fn insert_in_callout(
    source: &str,
    list_line: usize,
    item: usize,
    items: usize,
    block_source: &str,
) -> Result<String, String> {
    let selection = ListSelection {
        list_line,
        path: vec![ListStep {
            item,
            items,
            child_list: None,
        }],
    };
    insert_in_list(source, &selection, block_source, true).map(|edit| edit.source)
}

fn insert_in_list(
    source: &str,
    selection: &ListSelection,
    block_source: &str,
    callout: bool,
) -> Result<ListEdit, String> {
    let snippet = block_source
        .trim_matches(['\r', '\n'])
        .replace("\r\n", "\n");
    if snippet.trim().is_empty() {
        return Err("The new block is empty.".into());
    }
    let options = preview_options();
    let before = load_description_source(source, &options);
    let locations = SourceLocations::new(&before, source);
    let root = attachment_list(&before, &locations, selection.list_line, callout)?;
    let (parent, siblings, index) = selected_item(root, &selection.path)
        .ok_or("The selected list changed. Place the caret in the item again.")?;
    if matches!(parent, Block::List(list) if list.type_() == ListType::Callout) != callout {
        return Err("Choose an explanation in Code callouts to add a block there.".into());
    }
    let item = siblings[index];
    let starts = physical_line_starts(source);
    let bytes = item_bytes(source, &starts, &locations, item.span())
        .ok_or("The selected item crosses an unwritable source boundary.")?;
    // At a nested level a blank before '+' hands the attachment to an
    // ancestor. Append to the selected item's own blocks, ahead of any
    // deeper list, so the continuation has exactly one possible owner.
    let nested = selection.path.len() > 1;
    let existing = item
        .child_blocks()
        .enumerate()
        .find(|(_, child)| matches!(child, Block::List(_)));
    let new_list = nest_list_attachment(&snippet, root, selection, nested && existing.is_some())?;
    let separate = !nested && (new_list.is_none() || existing.is_some());
    let snippet = new_list.unwrap_or(snippet);
    let mut child_index = item.child_blocks().count();
    let boundary = if nested && let Some((index, sublist)) = existing {
        let line = locations
            .range(sublist.span())
            .ok_or("The nested list crosses a hidden source boundary.")?
            .start;
        let at = starts[line - 1];
        let at = source[..at]
            .split_inclusive('\n')
            .next_back()
            .filter(|previous| previous.trim() == "+")
            .map_or(at, |connector| at - connector.len());
        let preceding = source
            .get(bytes.start..at)
            .ok_or("The nested list has no writable insertion point.")?;
        child_index = index;
        bytes.start + preceding.trim_end_matches(['\r', '\n']).len()
    } else {
        bytes.end
    };
    let eol = if source[boundary..].starts_with("\r\n")
        || boundary == source.len()
            && source[..boundary]
                .rfind('\n')
                .is_some_and(|line| source[..line].ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let block_line =
        starts.partition_point(|&start| start <= boundary) + if separate { 3 } else { 2 };
    let block_end = block_line + snippet.lines().count() - 1;
    let snippet = if eol == "\r\n" {
        snippet.replace('\n', eol)
    } else {
        snippet
    };
    // At the outermost level a blank closes any trailing sublist.
    let mut edited = String::new();
    edited.push_str(&source[..boundary]);
    if separate {
        edited.push_str(eol);
    }
    edited.push_str(eol);
    edited.push('+');
    edited.push_str(eol);
    edited.push_str(&snippet);
    edited.push_str(&source[boundary..]);

    let after = load_description_source(&edited, &options);
    let locations = SourceLocations::new(&after, &edited);
    let root = attachment_list(&after, &locations, selection.list_line, callout)?;
    let (_, siblings, index) = selected_item(root, &selection.path)
        .ok_or("The new block would change the selected list's structure.")?;
    let attached = siblings[index]
        .child_blocks()
        .nth(child_index)
        .filter(|block| {
            locations.range(block.span())
                == Some(LineRange {
                    start: block_line,
                    end: block_end,
                })
        })
        .ok_or("The new block could not be attached to this item.")?;
    if matches!(attached, Block::DocumentAttribute(_))
        || changes_document_attributes(attached)
        || structure(before.child_blocks(), Expected::Unchanged)
            != structure(after.child_blocks(), Expected::Remove(attached))
    {
        return Err(
            "The new block would change the content or structure surrounding this item.".into(),
        );
    }

    let previous_html = asciidoc_html5::convert_document_with(&before, &options);
    let new_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &previous_html, &new_html) {
        return Err(format!("Adding this block would break a link to “{id}”."));
    }
    let focus_line = match attached {
        Block::Simple(paragraph) => locations.range(paragraph.content().original()),
        Block::RawDelimited(raw) => locations.range(raw.content().original()),
        _ => None,
    }
    .map_or(block_line, |range| range.start);
    Ok(ListEdit {
        source: edited,
        focus_line: Some(focus_line),
        selection: None,
    })
}

pub(crate) fn read_description_term(source: &str, term_line: usize) -> Result<String, String> {
    let document = load_description_source(source, &preview_options());
    let term = description_term(&document, source, term_line)?;
    Ok(term.display(source))
}

/// Keep punctuation in a term separate from the adjacent list delimiter.
pub(crate) fn protect_description_term_end(text: &str, delimiter: &str) -> String {
    if delimiter.starts_with(':')
        && let Some(prefix) = text.strip_suffix(':')
    {
        format!("{prefix}&#58;")
    } else {
        text.to_owned()
    }
}

pub(crate) fn read_description_layout(
    source: &str,
    list_line: usize,
) -> Result<DescriptionSettings, String> {
    let document = load_description_source(source, &preview_options());
    let target = description_list(&document, source, list_line)?;
    Ok(target.settings(source))
}

pub(crate) fn apply_description_layout(
    source: &str,
    list_line: usize,
    requested: DescriptionSettings,
) -> Result<ListEdit, String> {
    let options = preview_options();
    let before = load_description_source(source, &options);
    let original = description_list(&before, source, list_line)?;
    let current = original.settings(source);
    let edit = |source| ListEdit {
        source,
        focus_line: Some(list_line),
        selection: None,
    };
    if current == requested {
        return Ok(edit(source.into()));
    }
    let eol = if source[original.metadata.end..]
        .split_inclusive('\n')
        .next()
        .is_some_and(|line| line.ends_with("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    let prefix = &source[original.metadata.clone()];
    let metadata = if current.layout == requested.layout {
        prefix.to_owned()
    } else {
        rewrite_description_layout(prefix, eol, current.layout, requested.layout)?
    };
    let metadata = rewrite_description_options(&metadata, eol, &current, &requested)?;
    let mut edited = String::new();
    edited.push_str(&source[..original.metadata.start]);
    edited.push_str(&metadata);
    edited.push_str(&source[original.metadata.end..]);

    let after = load_description_source(&edited, &options);
    let updated = description_list(&after, &edited, list_line)?;
    let other_options = |block: &Block| {
        block
            .options()
            .into_iter()
            .filter(|option| *option != "strong")
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    if updated.settings(&edited) != requested
        || other_options(original.block) != other_options(updated.block)
        || structure(
            before.child_blocks(),
            Expected::ReformatDescription(original.block),
        ) != structure(
            after.child_blocks(),
            Expected::ReformatDescription(updated.block),
        )
        || !before.catalog().ids().eq(after.catalog().ids())
    {
        return Err(
            "The layout could not be changed without affecting other list properties or content."
                .into(),
        );
    }
    Ok(edit(edited))
}

fn load_description_source(source: &str, options: &asciidoc_html5::Options) -> Document<'static> {
    // The parser expects the end of the line immediately after a bare term
    // delimiter. Mirror the canvas's LF input while keeping the original
    // source available for exact byte replacement.
    if source.contains("\r\n") {
        asciidoc_html5::load_with(&source.replace("\r\n", "\n"), options)
    } else {
        asciidoc_html5::load_with(source, options)
    }
}

struct DescriptionList<'a> {
    block: &'a Block<'a>,
    metadata: Range<usize>,
}

impl DescriptionList<'_> {
    fn settings(&self, source: &str) -> DescriptionSettings {
        DescriptionSettings::from_block(self.block, source[self.metadata.clone()].lines())
    }
}

fn description_list<'a>(
    document: &'a Document<'a>,
    source: &str,
    list_line: usize,
) -> Result<DescriptionList<'a>, String> {
    let locations = SourceLocations::new(document, source);
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let mut targets = document.descendant_blocks().filter_map(|block| {
        let Block::List(list) = block else {
            return None;
        };
        if list.type_() != ListType::Description
            || locations.range(block.span())?.start != list_line
        {
            return None;
        }
        let first = list.child_blocks().next()?;
        let marker = item_marker(first);
        let first_line = locations.range(marker.span())?.start;
        let metadata =
            *starts.get(list_line.checked_sub(1)?)?..*starts.get(first_line.checked_sub(1)?)?;
        source.get(metadata.clone())?;
        Some(DescriptionList { block, metadata })
    });
    targets
        .next()
        .filter(|_| targets.next().is_none())
        .ok_or_else(|| {
            "This description list does not map unambiguously to the original document.".into()
        })
}

/// The definition belongs to the final term of its group, even when the
/// writer opened the insert form from one of its earlier names.
pub(crate) fn definition_owner(
    source: &str,
    selection: DescriptionSelection,
) -> Option<ListSelection> {
    let document = load_description_source(source, &preview_options());
    let list = description_list(&document, source, selection.list_line).ok()?;
    let locations = SourceLocations::new(&document, source);
    let items = list.block.child_blocks().collect::<Vec<_>>();
    let selected = items.iter().position(|term| {
        locations.range(item_marker(term).span()) == Some(LineRange::single(selection.term_line))
    })?;
    let owner = description_entry_ranges(&items)
        .into_iter()
        .find(|group| group.contains(&selected))?
        .end
        .checked_sub(1)?;
    let mut path = vec![ListStep {
        item: owner,
        items: items.len(),
        child_list: None,
    }];
    // Unlike a bullet's DOM path, the term control identifies only its own
    // list. Restore consecutive parent lists so a continuation remains at
    // this depth and each new marker is distinct from its ancestors.
    let mut current = list.block;
    while let Some((parent, step)) = document.descendant_blocks().find_map(|parent| {
        let Block::List(_) = parent else { return None };
        parent.child_blocks().enumerate().find_map(|(index, item)| {
            let child = item
                .child_blocks()
                .filter(|child| matches!(child, Block::List(_)))
                .position(|child| std::ptr::eq(child, current))?;
            Some((
                parent,
                ListStep {
                    item: index,
                    items: parent.child_blocks().count(),
                    child_list: Some(child),
                },
            ))
        })
    }) {
        current = parent;
        path.push(step);
    }
    path.reverse();
    Some(ListSelection {
        list_line: locations.range(current.span())?.start,
        path,
    })
}

/// An entry consists of its aliases, its final term, and that term's blocks.
/// Address the group as one unit so a movement cannot reassign a definition.
pub(crate) fn edit_description_entry(
    source: &str,
    selection: DescriptionSelection,
    action: DescriptionAction,
) -> Result<ListEdit, String> {
    let options = preview_options();
    let before = load_description_source(source, &options);
    let original = description_list(&before, source, selection.list_line)?;
    let locations = SourceLocations::new(&before, source);
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let items = original.block.child_blocks().collect::<Vec<_>>();
    let groups = description_entry_ranges(&items);
    let term = items
        .iter()
        .position(|item| {
            locations.range(item_marker(item).span())
                == Some(LineRange::single(selection.term_line))
        })
        .ok_or("This description term has changed. Select it again.")?;
    let index = groups
        .iter()
        .position(|group| group.contains(&term))
        .ok_or("This description entry has changed. Select it again.")?;
    let group = &groups[index];
    let owned = |group: &Range<usize>| {
        description_entry_bytes(source, &starts, &locations, &items[group.clone()])
    };
    let selected = owned(group)?;
    let byte_line = |offset| starts.partition_point(|line| *line <= offset);
    let mut focus = byte_line(selected.start);
    let mut expected = Expected::Unchanged;
    let mut insertion = None;
    let mut edited = String::new();
    match action {
        DescriptionAction::Insert {
            placement,
            term,
            definition,
        } => {
            let term = single_description_field(&term, "term")?;
            let definition = (placement != DescriptionInsertion::AlternateTerm)
                .then(|| single_description_field(&definition, "definition"))
                .transpose()?;
            let marker = item_marker(items[group.start]);
            let ListItemMarker::DefinedTerm { marker, .. } = marker else {
                return Err("The selected entry has no writable term delimiter.".into());
            };
            let delimiter = marker.data();
            let term = protect_description_term_end(&term, delimiter);
            let ending = if source[selected.end..].starts_with("\r\n")
                || !source[selected.end..].starts_with('\n')
                    && source[..selected.end]
                        .rsplit_once('\n')
                        .is_some_and(|(previous, _)| previous.ends_with('\r'))
            {
                "\r\n"
            } else {
                "\n"
            };
            let after = placement == DescriptionInsertion::After;
            let at = match placement {
                DescriptionInsertion::Before => selected.start,
                DescriptionInsertion::After => selected.end,
                DescriptionInsertion::AlternateTerm => {
                    if items[group.end - 1].child_blocks().next().is_none() {
                        return Err("Add a definition before adding an alternate term.".into());
                    }
                    owned(&(group.end - 1..group.end))?.start
                }
            };
            focus = byte_line(at) + usize::from(after);
            edited.push_str(&source[..at]);
            if after {
                edited.push_str(ending);
            }
            edited.push_str(&format!("{term}{delimiter}"));
            if let Some(definition) = &definition {
                edited.push(' ');
                edited.push_str(definition);
            }
            if !after {
                edited.push_str(ending);
            }
            edited.push_str(&source[at..]);
            insertion = Some((term, definition, delimiter));
        }
        DescriptionAction::Move { down } => {
            let adjacent = if down {
                index.checked_add(1).filter(|next| *next < groups.len())
            } else {
                index.checked_sub(1)
            }
            .ok_or("There is no other description entry in that direction.")?;
            let first = index.min(adjacent);
            let left = &groups[first];
            let right = &groups[first + 1];
            let left_bytes = owned(left)?;
            let right_bytes = owned(right)?;
            let gap = source
                .get(left_bytes.end..right_bytes.start)
                .filter(|text| !text.is_empty() && text.trim().is_empty())
                .ok_or("There is authored material between these entries.")?;
            focus = byte_line(left_bytes.start);
            if down {
                focus += source[right_bytes.clone()]
                    .bytes()
                    .filter(|byte| *byte == b'\n')
                    .count()
                    + gap.bytes().filter(|byte| *byte == b'\n').count();
            }
            edited.push_str(&source[..left_bytes.start]);
            edited.push_str(&source[right_bytes.clone()]);
            edited.push_str(gap);
            edited.push_str(&source[left_bytes]);
            edited.push_str(&source[right_bytes.end..]);
            expected = Expected::ReorderEntries {
                list: original.block,
                start: left.start,
                split: right.start,
                end: right.end,
            };
        }
        DescriptionAction::DeleteAlternateTerm => {
            if term + 1 >= group.end || items[group.end - 1].child_blocks().next().is_none() {
                return Err("Select an alternate term that shares an existing definition.".into());
            }
            let removed = owned(&(term..term + 1))?;
            let end = removed.end + description_line_ending(source, removed.end);
            let next_line = locations
                .range(item_marker(items[term + 1]).span())
                .ok_or("The following term does not map to the original document.")?
                .start;
            focus = next_line
                - source.as_bytes()[removed.start..end]
                    .iter()
                    .filter(|byte| **byte == b'\n')
                    .count();
            edited.push_str(&source[..removed.start]);
            edited.push_str(&source[end..]);
            expected = Expected::Remove(items[term]);
        }
        DescriptionAction::Delete => {
            let start = if groups.len() == 1 {
                attached_list_start(&before, source, original.block, original.metadata.start)
            } else {
                selected.start
            };
            let ending = description_line_ending(source, selected.end);
            edited.push_str(&source[..start]);
            edited.push_str(&source[selected.end + ending..]);
            expected = if groups.len() == 1 {
                Expected::Remove(original.block)
            } else {
                Expected::RemoveEntries {
                    list: original.block,
                    start: group.start,
                    end: group.end,
                }
            };
        }
    }

    let after = load_description_source(&edited, &options);
    let actual = if let Some((term, definition, delimiter)) = insertion {
        let inserted = description_term(&after, &edited, focus)?;
        let mut children = inserted.item.child_blocks();
        let definition_matches = match (definition, children.next()) {
            (None, None) => true,
            (Some(expected), Some(Block::Simple(text))) => {
                text.content().original().data() == expected
            }
            _ => false,
        };
        if inserted.delimiter != delimiter
            || edited[inserted.bytes] != term
            || !definition_matches
            || children.next().is_some()
            || inserted.item.id().is_some()
        {
            return Err("The new entry would change existing content.".into());
        }
        Expected::Remove(inserted.item)
    } else {
        Expected::Unchanged
    };
    if structure(before.child_blocks(), expected) != structure(after.child_blocks(), actual) {
        return Err("This change would alter neighboring description entries or blocks.".into());
    }
    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &original_html, &edited_html) {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”. Update the link before removing this entry."
        ));
    }
    let after_locations = SourceLocations::new(&after, &edited);
    let focus_line = if matches!(expected, Expected::Remove(target) if std::ptr::eq(target, original.block))
    {
        neighboring_focus(&after, &after_locations, focus)
    } else if matches!(expected, Expected::RemoveEntries { .. }) && index + 1 == groups.len() {
        Some(byte_line(owned(&groups[index - 1])?.start))
    } else {
        Some(focus)
    };
    Ok(ListEdit {
        source: edited,
        focus_line,
        selection: None,
    })
}

fn description_line_ending(source: &str, end: usize) -> usize {
    if source[end..].starts_with("\r\n") {
        2
    } else {
        usize::from(source[end..].starts_with('\n'))
    }
}

fn single_description_field(field: &str, name: &str) -> Result<String, String> {
    let field = field.trim();
    if field.is_empty() || field.chars().any(|ch| ch.is_control()) {
        return Err(format!("Enter a {name} on one line."));
    }
    Ok(crate::clipboard::plain_blocks(field))
}

fn description_entry_ranges(items: &[&Block<'_>]) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let mut start = 0;
    for (index, item) in items.iter().enumerate() {
        if item.child_blocks().next().is_some() || index + 1 == items.len() {
            groups.push(start..index + 1);
            start = index + 1;
        }
    }
    groups
}

fn description_entry_bytes(
    source: &str,
    starts: &[usize],
    locations: &SourceLocations<'_>,
    items: &[&Block<'_>],
) -> Result<Range<usize>, String> {
    let invalid = "This entry crosses an unmapped source boundary.";
    let mut spans = items.iter().map(|item| {
        if changes_document_attributes(item) {
            return Err(
                "Changing this entry would affect where a document attribute takes effect.",
            );
        }
        let bytes = item_bytes(source, starts, locations, item.span()).ok_or(invalid)?;
        let start = insertion_start(starts, locations, item, bytes.start).map_err(|_| invalid)?;
        Ok(start..bytes.end)
    });
    let first = spans.next().ok_or(invalid)??;
    let mut end = first.end;
    for span in spans {
        let range = span?;
        if source
            .get(end..range.start)
            .is_none_or(|gap| !gap.trim().is_empty())
        {
            return Err("There is authored material between the terms in this entry.".into());
        }
        end = range.end;
    }
    Ok(first.start..end)
}

fn rewrite_description_layout(
    original: &str,
    eol: &str,
    current: DescriptionLayout,
    requested: DescriptionLayout,
) -> Result<String, String> {
    let style = requested.style();
    if current == DescriptionLayout::Vertical {
        return Ok(format!("{original}[{style}]{eol}"));
    }
    let mut edited = String::new();
    let mut wrote_style = false;
    for line in original.split_inclusive('\n') {
        let Some((leading, attrs, trailing)) = list_attribute_line(line) else {
            edited.push_str(line);
            continue;
        };
        let fields = list_attribute_fields(attrs)?;
        let first = fields[0];
        let (body, _) = unquote(first.trim());
        let edge = body.find(['.', '#', '%']).unwrap_or(body.len());
        let (existing, shorthand) = body.split_at(edge);
        if !matches!(existing, "horizontal" | "qanda" | "unordered" | "ordered") {
            edited.push_str(line);
            continue;
        }
        wrote_style = true;
        if style.is_empty()
            && shorthand.is_empty()
            && fields[1..].iter().all(|field| field.trim().is_empty())
        {
            continue;
        }

        edited.push_str(leading);
        edited.push('[');
        edited.push_str(&update_value(first, first, &format!("{style}{shorthand}")));
        for field in &fields[1..] {
            edited.push(',');
            edited.push_str(field);
        }
        edited.push(']');
        edited.push_str(trailing);
    }
    if !wrote_style && !style.is_empty() {
        edited.push_str(&format!("[{style}]{eol}"));
    }
    Ok(edited)
}

fn rewrite_description_options(
    metadata: &str,
    eol: &str,
    current: &DescriptionSettings,
    requested: &DescriptionSettings,
) -> Result<String, String> {
    let remove_stack = current.stacked && !requested.stacked;
    let remove_strong = current.bold_terms && !requested.bold_terms;
    let stop_changed = current.subject_stop != requested.subject_stop;
    if stop_changed
        && requested.subject_stop.as_ref().is_some_and(|text| {
            text.chars()
                .any(|ch| ch.is_control() || matches!(ch, '[' | ']' | '{' | '}' | '"' | '\''))
        })
    {
        return Err("Enter a separator on one line without brackets or quotation marks.".into());
    }
    let mut changes = Vec::new();
    if stop_changed {
        changes.push(("subject-stop", requested.subject_stop.as_deref()));
    }
    for (name, old, new) in [
        ("labelwidth", &current.term_width, &requested.term_width),
        (
            "itemwidth",
            &current.definition_width,
            &requested.definition_width,
        ),
    ] {
        if old == new {
            continue;
        }
        if !new.is_empty()
            && !new
                .strip_suffix('%')
                .unwrap_or(new)
                .parse::<f64>()
                .is_ok_and(|width| (0.0..=100.0).contains(&width))
        {
            return Err(
                "Enter a column width from 0 to 100, or leave it empty for automatic sizing."
                    .into(),
            );
        }
        changes.push((name, (!new.is_empty()).then_some(new.as_str())));
    }
    let mut edited = String::new();
    let mut replaced = Vec::new();
    if remove_stack || remove_strong || !changes.is_empty() {
        for line in metadata.split_inclusive('\n') {
            let Some((leading, original_fields, trailing)) = list_attribute_line(line) else {
                edited.push_str(line);
                continue;
            };
            let mut fields = original_fields.to_owned();
            if remove_stack {
                fields = crate::block_properties::remove_marker_from_attributes(
                    &fields,
                    crate::block_properties::BlockMarker::Role("stack"),
                )?;
            }
            if remove_strong {
                fields = crate::block_properties::remove_marker_from_attributes(
                    &fields,
                    crate::block_properties::BlockMarker::Option("strong"),
                )?;
            }
            if !changes.is_empty() {
                let mut retained = Vec::new();
                for field in list_attribute_fields(&fields)? {
                    if let Some((key, value)) = field.split_once('=')
                        && let Some(&(name, replacement)) =
                            changes.iter().find(|(name, _)| *name == key.trim())
                    {
                        replaced.push(name);
                        if let Some(replacement) = replacement {
                            let next =
                                if name == "subject-stop" && unquote(value.trim()).1.is_empty() {
                                    format!("\"{replacement}\"")
                                } else {
                                    replacement.to_owned()
                                };
                            retained.push(update_value(field, value, &next));
                        }
                    } else {
                        retained.push(field.to_owned());
                    }
                }
                fields = retained.join(",");
            }
            if fields == original_fields {
                edited.push_str(line);
            } else if !fields.trim().is_empty() {
                edited.push_str(&format!("{leading}[{fields}]{trailing}"));
            }
        }
    } else {
        edited.push_str(metadata);
    }
    if !current.stacked && requested.stacked {
        edited.push_str(&format!("[.stack]{eol}"));
    }
    if !current.bold_terms && requested.bold_terms {
        edited.push_str(&format!("[%strong]{eol}"));
    }
    for (name, value) in changes {
        if let Some(value) = value
            && !replaced.contains(&name)
        {
            let quote = if name == "subject-stop" { "\"" } else { "" };
            edited.push_str(&format!("[{name}={quote}{value}{quote}]{eol}"));
        }
    }
    Ok(edited)
}

pub(crate) fn update_description_term(
    source: &str,
    term_line: usize,
    text: &str,
) -> Result<ListEdit, String> {
    let text = text.trim();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err("Enter a term on one line.".into());
    }
    let options = preview_options();
    let before = load_description_source(source, &options);
    let original = description_term(&before, source, term_line)?;
    let update = |source| ListEdit {
        source,
        focus_line: Some(term_line),
        selection: None,
    };
    if original.display(source) == text {
        return Ok(update(source.into()));
    }
    let authored = &source[original.bytes.clone()];
    let padding = &authored[authored.trim_end_matches([' ', '\t']).len()..];
    let mut written = match (text.strip_suffix(':'), original.colon_entity) {
        (Some(prefix), Some(entity)) => format!("{prefix}{entity}"),
        _ if padding.is_empty() => protect_description_term_end(text, original.delimiter),
        _ => text.to_owned(),
    };
    written.push_str(padding);
    let mut edited = String::new();
    edited.push_str(&source[..original.bytes.start]);
    edited.push_str(&written);
    edited.push_str(&source[original.bytes.end..]);

    let after = load_description_source(&edited, &options);
    let updated = description_term(&after, &edited, term_line)?;
    if edited[updated.bytes] != written
        || updated.delimiter != original.delimiter
        || structure(before.child_blocks(), Expected::ChangeTerm(original.item))
            != structure(after.child_blocks(), Expected::ChangeTerm(updated.item))
        || !before.catalog().ids().eq(after.catalog().ids())
    {
        return Err(
            "Changing this term would alter its definition, surrounding content, or anchor.".into(),
        );
    }
    Ok(update(edited))
}

struct DescriptionTerm<'a> {
    item: &'a Block<'a>,
    bytes: Range<usize>,
    delimiter: &'a str,
    colon_entity: Option<&'a str>,
}

impl DescriptionTerm<'_> {
    fn display(&self, source: &str) -> String {
        let authored = source[self.bytes.clone()].trim_end_matches([' ', '\t']);
        if let Some(prefix) = self
            .colon_entity
            .and_then(|entity| authored.strip_suffix(entity))
        {
            format!("{prefix}:")
        } else {
            authored.to_owned()
        }
    }
}

fn terminal_colon_entity<'a>(span: Span<'a>, inlines: &[InlineNode<'a>]) -> Option<&'a str> {
    let text = span.data().trim_end_matches([' ', '\t']);
    let end = span.byte_offset() + text.len();
    inlines.iter().rev().find_map(|inline| {
        let InlineNode::CharRef {
            value: CharRef::Entity(_),
            location,
        } = inline
        else {
            return None;
        };
        let raw = location.data();
        if location.byte_offset() + raw.len() != end || !text.ends_with(raw) {
            return None;
        }
        let value = raw.strip_prefix("&#")?.strip_suffix(';')?;
        let numeric = if let Some(hex) = value.strip_prefix('x').or_else(|| value.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            value.parse().ok()?
        };
        (numeric == ':' as u32).then_some(raw)
    })
}

fn description_term<'a>(
    document: &'a Document<'a>,
    source: &str,
    term_line: usize,
) -> Result<DescriptionTerm<'a>, String> {
    let locations = SourceLocations::new(document, source);
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let mut terms = document.descendant_blocks().filter_map(|block| {
        let Block::ListItem(item) = block else {
            return None;
        };
        let ListItemMarker::DefinedTerm { term, marker, .. } = item.list_item_marker() else {
            return None;
        };
        let span = term.original();
        if locations.range(span)? != LineRange::single(term_line) {
            return None;
        }
        Some(DescriptionTerm {
            item: block,
            bytes: marker_bytes(source, &starts, &locations, span)?,
            delimiter: marker.data(),
            colon_entity: terminal_colon_entity(span, term.inlines()),
        })
    });
    terms
        .next()
        .filter(|_| terms.next().is_none())
        .ok_or_else(|| {
            "This term could not be identified unambiguously in the original document.".into()
        })
}

fn insert_sibling(
    source: &str,
    starts: &[usize],
    locations: &SourceLocations<'_>,
    siblings: &[&Block<'_>],
    index: usize,
    after: bool,
) -> Result<String, String> {
    let selected = siblings[index];
    let marker = item_marker(selected);
    if matches!(
        marker,
        ListItemMarker::DefinedTerm { .. } | ListItemMarker::Callout(_)
    ) {
        return Err("Insert a sibling in a bulleted or numbered list.".into());
    }
    let item = item_bytes(source, starts, locations, selected.span())
        .ok_or("The selected item includes source that could not be addressed safely.")?;
    let selected_marker = marker_bytes(source, starts, locations, marker.span())
        .ok_or("The selected item does not have a writable list marker.")?;
    let start = starts[starts.partition_point(|&start| start <= selected_marker.start) - 1];
    let indent = source
        .get(start..selected_marker.start)
        .filter(|indent| indent.chars().all(char::is_whitespace))
        .ok_or("The selected marker is preceded by other source on the same line.")?;
    let eol = source[start..]
        .split_inclusive('\n')
        .next()
        .filter(|line| line.ends_with('\n'))
        .map_or_else(
            || {
                if source[..start].ends_with("\r\n") {
                    "\r\n"
                } else {
                    "\n"
                }
            },
            |line| if line.ends_with("\r\n") { "\r\n" } else { "\n" },
        );

    let insertion = index + usize::from(after);
    let at = if after {
        item.end
    } else {
        insertion_start(starts, locations, selected, item.start)?
    };
    let (incoming, following) = if explicit_ordinal(&marker) {
        let last = item_marker(siblings.last().expect("verified list"));
        let following = next_explicit_marker(&last)
            .ok_or("This list has reached the last number its marker style can represent.")?;
        let remaining = siblings[insertion..]
            .iter()
            .map(|item| {
                let item_marker = item_marker(item);
                if std::mem::discriminant(&item_marker) != std::mem::discriminant(&marker) {
                    return None;
                }
                marker_bytes(source, starts, locations, item_marker.span())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("The following list items do not have compatible writable numbers.")?;
        (remaining, following)
    } else {
        (Vec::new(), marker.span().data().to_owned())
    };

    let first = incoming
        .first()
        .map_or(following.as_str(), |number| &source[number.clone()]);
    let mut edited = String::new();
    edited.push_str(&source[..at]);
    if after {
        edited.push_str(eol);
    }
    edited.push_str(indent);
    edited.push_str(first);
    edited.push(' ');
    edited.push_str(NEW_ITEM_TEXT);
    if !after {
        edited.push_str(eol);
    }

    // Keep each authored number attached to its position. Only the last
    // number is generated, and all bytes outside the markers are copied.
    let mut cursor = at;
    for (offset, number) in incoming.iter().enumerate() {
        let prefix = source
            .get(cursor..number.start)
            .ok_or("This insertion would overlap an existing item marker.")?;
        let replacement = incoming
            .get(offset + 1)
            .map_or(following.as_str(), |next| &source[next.clone()]);
        edited.push_str(prefix);
        edited.push_str(replacement);
        cursor = number.end;
    }
    edited.push_str(&source[cursor..]);
    Ok(edited)
}

fn insertion_start(
    starts: &[usize],
    locations: &SourceLocations<'_>,
    item: &Block<'_>,
    mut start: usize,
) -> Result<usize, String> {
    // The item span starts at its marker, even when the parser attaches a
    // separate attribute line or anchor to that item. Start before those
    // lines so the new sibling does not inherit them.
    let marker_line = item.span().line();
    for metadata in [item.anchor(), item.attrlist().map(HasSpan::span)]
        .into_iter()
        .flatten()
    {
        let Some(distance) = marker_line
            .checked_sub(metadata.line())
            .filter(|&distance| distance > 0)
        else {
            continue;
        };
        let range = locations
            .range(metadata)
            .filter(|range| {
                (0..=distance).all(|offset| {
                    locations.line(metadata.line() + offset) == Some(range.start + offset)
                })
            })
            .ok_or("The selected item's metadata crosses an unwritable source boundary.")?;
        start = start.min(starts[range.start - 1]);
    }
    Ok(start)
}

fn next_explicit_marker(marker: &ListItemMarker<'_>) -> Option<String> {
    advance_explicit_marker(marker, marker.span().data())
}

fn advance_explicit_marker(marker: &ListItemMarker<'_>, text: &str) -> Option<String> {
    match marker {
        ListItemMarker::ArabicNumeral(_) => {
            let digits = text.strip_suffix('.')?;
            let next = digits.parse::<u32>().ok()?.checked_add(1)?;
            if next == u32::MAX {
                // The parser advances the next expected ordinal by one.
                return None;
            }
            Some(format!("{next:0width$}.", width = digits.len()))
        }
        ListItemMarker::AlphaListLower(_) | ListItemMarker::AlphaListCapital(_) => {
            let next = text.as_bytes().first()?.checked_add(1)?;
            let limit = if matches!(marker, ListItemMarker::AlphaListLower(_)) {
                b'z'
            } else {
                b'Z'
            };
            (next <= limit).then(|| format!("{}.", char::from(next)))
        }
        ListItemMarker::RomanNumeralLower(_) | ListItemMarker::RomanNumeralUpper(_) => {
            let next = next_roman_numeral(text.strip_suffix(')')?)?;
            let number = if matches!(marker, ListItemMarker::RomanNumeralUpper(_)) {
                next.to_ascii_uppercase()
            } else {
                next
            };
            Some(format!("{number})"))
        }
        _ => None,
    }
}

fn next_roman_numeral(marker: &str) -> Option<String> {
    let mut number = 0u32;
    let mut previous = 0;
    for symbol in marker.bytes().rev() {
        let value = match symbol.to_ascii_lowercase() {
            b'i' => 1,
            b'v' => 5,
            b'x' => 10,
            b'l' => 50,
            b'c' => 100,
            b'd' => 500,
            b'm' => 1000,
            _ => return None,
        };
        number = if value < previous {
            number.checked_sub(value)?
        } else {
            number.checked_add(value)?
        };
        previous = value;
    }
    let mut remaining = number.checked_add(1)?;
    let mut next = String::new();
    for (digit, value) in [
        ("m", 1000),
        ("cm", 900),
        ("d", 500),
        ("cd", 400),
        ("c", 100),
        ("xc", 90),
        ("l", 50),
        ("xl", 40),
        ("x", 10),
        ("ix", 9),
        ("v", 5),
        ("iv", 4),
        ("i", 1),
    ] {
        while remaining >= value {
            next.push_str(digit);
            remaining -= value;
        }
    }
    Some(next)
}

fn changes_document_attributes(item: &Block<'_>) -> bool {
    item.descendant_blocks()
        .any(|block| matches!(block, Block::DocumentAttribute(_)))
}

fn root_list<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    root_line: usize,
) -> Result<&'a Block<'a>, String> {
    attachment_list(document, locations, root_line, false)
}

fn attachment_list<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    root_line: usize,
    callout: bool,
) -> Result<&'a Block<'a>, String> {
    let mut matching_lists = document.descendant_blocks().filter(|block| {
        if !matches!(block, Block::List(list) if (list.type_() == ListType::Callout) == callout) {
            return false;
        }
        let line = locations.line(block.span().line());
        let first = block.child_blocks().next();
        let first_line = first.and_then(|item| locations.line(item.span().line()));
        let first_marker = first
            .filter(|item| matches!(item, Block::ListItem(_)))
            .and_then(|item| locations.line(item_marker(item).span().line()));
        [line, first_line, first_marker].contains(&Some(root_line))
    });
    matching_lists
        .next()
        .filter(|_| matching_lists.next().is_none())
        .ok_or_else(|| "The selected list does not map unambiguously to this document.".into())
}

fn neighboring_focus(
    document: &asciidoc_parser::Document<'_>,
    locations: &SourceLocations<'_>,
    boundary: usize,
) -> Option<usize> {
    document
        .descendant_blocks()
        .filter_map(|block| {
            let span = match block {
                Block::Simple(paragraph) => paragraph.content().original(),
                Block::Section(section) => section.section_title_source(),
                Block::Break(_) => block.span(),
                _ => return None,
            };
            Some(locations.range(span)?.start)
        })
        .min_by_key(|&line| (line < boundary, boundary.abs_diff(line)))
}

fn selected_item<'a>(
    mut list: &'a Block<'a>,
    path: &[ListStep],
) -> Option<(&'a Block<'a>, Vec<&'a Block<'a>>, usize)> {
    let mut steps = path.iter().peekable();
    while let Some(step) = steps.next() {
        let items: Vec<_> = list.child_blocks().collect();
        if items.len() != step.items || items.iter().any(|item| !matches!(item, Block::ListItem(_)))
        {
            return None;
        }
        let item = *items.get(step.item)?;
        match step.child_list {
            Some(child) if steps.peek().is_some() => {
                list = item
                    .child_blocks()
                    .filter(|block| matches!(block, Block::List(_)))
                    .nth(child)?;
            }
            None if steps.peek().is_none() => return Some((list, items, step.item)),
            _ => return None,
        }
    }
    None
}

/// Keep blank separators in place, including the final marker line's terminator.
fn item_bytes(
    source: &str,
    starts: &[usize],
    locations: &SourceLocations<'_>,
    span: Span<'_>,
) -> Option<Range<usize>> {
    let LineRange { start, end } = locations.range(span)?;
    let first = *starts.get(start - 1)?;
    let line_end = starts.get(start).copied().unwrap_or(source.len());
    if !source[first..line_end]
        .chars()
        .take(span.col().saturating_sub(1))
        .all(char::is_whitespace)
    {
        return None;
    }
    let mut end = starts.get(end).copied().unwrap_or(source.len());
    for line in source.get(first..end)?.split_inclusive('\n').rev() {
        let content = line.trim_end_matches(['\r', '\n']);
        if !content.trim().is_empty() {
            return Some(first..end - (line.len() - content.len()));
        }
        end -= line.len();
    }
    None
}

type MarkerPair = (Option<Range<usize>>, Option<Range<usize>>);

fn movable_markers(
    source: &str,
    starts: &[usize],
    locations: &SourceLocations<'_>,
    first: &Block<'_>,
    second: &Block<'_>,
) -> Result<MarkerPair, String> {
    let left = item_marker(first);
    let right = item_marker(second);
    if !explicit_ordinal(&left) && !explicit_ordinal(&right) {
        return Ok((None, None));
    }
    if std::mem::discriminant(&left) == std::mem::discriminant(&right)
        && let (Some(left), Some(right)) = (
            marker_bytes(source, starts, locations, left.span()),
            marker_bytes(source, starts, locations, right.span()),
        )
    {
        return Ok((Some(left), Some(right)));
    }
    Err("This ordered list mixes numbering styles that could not be updated safely.".into())
}

fn marker_bytes(
    source: &str,
    starts: &[usize],
    locations: &SourceLocations<'_>,
    span: Span<'_>,
) -> Option<Range<usize>> {
    let range = locations.range(span)?;
    let start = *starts.get(range.start - 1)?;
    let end = starts.get(range.start).copied().unwrap_or(source.len());
    let column = source
        .get(start..end)?
        .char_indices()
        .nth(span.col().checked_sub(1)?)?
        .0;
    let marker = start + column..start + column + span.data().len();
    (source.get(marker.clone())? == span.data()).then_some(marker)
}

fn item_marker<'a>(item: &Block<'a>) -> ListItemMarker<'a> {
    let Block::ListItem(item) = item else {
        unreachable!("verified list item")
    };
    item.list_item_marker()
}

fn explicit_ordinal(marker: &ListItemMarker<'_>) -> bool {
    matches!(
        marker,
        ListItemMarker::AlphaListCapital(_)
            | ListItemMarker::AlphaListLower(_)
            | ListItemMarker::RomanNumeralLower(_)
            | ListItemMarker::RomanNumeralUpper(_)
            | ListItemMarker::ArabicNumeral(_)
    )
}

fn append_item(
    output: &mut String,
    source: &str,
    item: Range<usize>,
    old: Option<&Range<usize>>,
    marker: Option<&str>,
) -> Result<(), String> {
    if let (Some(old), Some(marker)) = (old, marker) {
        if old.start < item.start || old.end > item.end {
            return Err("The number does not have a writable position in this list item.".into());
        }
        output.push_str(&source[item.start..old.start]);
        output.push_str(marker);
        output.push_str(&source[old.end..item.end]);
    } else {
        output.push_str(&source[item]);
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Expected<'a> {
    Unchanged,
    Convert(&'a Block<'a>),
    ConvertTasks(&'a Block<'a>, Option<&'a [Option<bool>]>),
    Paragraphs(Option<&'a Block<'a>>),
    Reindent {
        shift: Option<(&'a Block<'a>, bool)>,
        wrapper: Option<&'a Block<'a>>,
    },
    ChangeText(&'a Block<'a>, &'a Block<'a>),
    ChangeTask(&'a Block<'a>),
    Reformat(&'a Block<'a>),
    ReformatDescription(&'a Block<'a>),
    RemoveEntries {
        list: &'a Block<'a>,
        start: usize,
        end: usize,
    },
    ReorderEntries {
        list: &'a Block<'a>,
        start: usize,
        split: usize,
        end: usize,
    },
    ChangeTerm(&'a Block<'a>),
    Remove(&'a Block<'a>),
    Swap {
        list: &'a Block<'a>,
        left: usize,
        right: usize,
    },
}

#[derive(PartialEq)]
struct Shape<'a> {
    depth: usize,
    context: CowStr<'a>,
    id: Option<&'a str>,
    title: Option<&'a str>,
    roles: Vec<&'a str>,
    style: Option<&'a str>,
    text: Option<&'a str>,
    start: Option<i64>,
    list_type: Option<ListType>,
    checked: Option<bool>,
}

fn structure<'a>(
    children: impl Iterator<Item = &'a Block<'a>>,
    expected: Expected<'a>,
) -> Vec<Shape<'a>> {
    fn collect<'a>(
        children: impl Iterator<Item = &'a Block<'a>>,
        expected: Expected<'a>,
        depth: usize,
        out: &mut Vec<Shape<'a>>,
    ) {
        for block in children {
            if matches!(expected, Expected::Remove(item) if std::ptr::eq(block, item)) {
                continue;
            }
            if matches!(block, Block::Preamble(_)) {
                collect(block.child_blocks(), expected, depth, out);
                continue;
            }
            if matches!(expected, Expected::Paragraphs(Some(list)) if std::ptr::eq(block, list)) {
                for (index, item) in block.child_blocks().enumerate() {
                    // The caller has verified one plain paragraph per item.
                    collect(item.child_blocks(), expected, depth, out);
                    if index == 0
                        && let Some(first) = out.last_mut()
                    {
                        first.id = block.id();
                        first.title = block.title_source().map(|title| title.data());
                        first.roles = block.roles();
                    }
                }
                continue;
            }
            // A reindent changes the selected branch by one list and one
            // owning item. Compare everything else at its original depth,
            // discounting only a bare list created or emptied by that move.
            if matches!(expected, Expected::Reindent { wrapper: Some(list), .. } if std::ptr::eq(block, list))
                && block.attrlist().is_none()
                && block.anchor().is_none()
                && block.title_source().is_none()
                && block.resolved_style().is_none()
            {
                collect(block.child_blocks(), expected, depth + 1, out);
                continue;
            }
            let depth = match expected {
                Expected::Reindent {
                    shift: Some((item, outdent)),
                    ..
                } if std::ptr::eq(block, item) => {
                    if outdent {
                        depth - 2
                    } else {
                        depth + 2
                    }
                }
                _ => depth,
            };
            let text = match block {
                Block::Simple(paragraph) if matches!(expected, Expected::Paragraphs(_)) => {
                    Some(paragraph.content().original().data().trim_end())
                }
                _ if matches!(expected, Expected::ChangeText(left, right) if std::ptr::eq(left, block) || std::ptr::eq(right, block)) => {
                    None
                }
                Block::Section(section) => Some(section.section_title_source().data()),
                Block::ListItem(_) if matches!(expected, Expected::ChangeTerm(item) if std::ptr::eq(item, block)) => {
                    None
                }
                Block::ListItem(item) => match item.list_item_marker() {
                    ListItemMarker::DefinedTerm { source, .. } => Some(source.data()),
                    _ => None,
                },
                Block::List(_)
                | Block::Quote(_)
                | Block::Admonition(_)
                | Block::CompoundDelimited(_) => None,
                _ => Some(block.span().data().trim_end()),
            };
            let description_layout = matches!(expected, Expected::ReformatDescription(list) if std::ptr::eq(list, block));
            let convert = matches!(expected, Expected::Convert(list) | Expected::ConvertTasks(list, _) if std::ptr::eq(list, block));
            let reformat = description_layout
                || convert
                || matches!(expected, Expected::Reformat(list) if std::ptr::eq(list, block));
            let mut roles = block.roles();
            if description_layout {
                roles.retain(|role| *role != "stack");
            }
            out.push(Shape {
                depth,
                context: block.resolved_context(),
                id: block.id(),
                title: block.title_source().map(|title| title.data()),
                roles,
                style: (!reformat).then(|| block.resolved_style()).flatten(),
                text,
                start: match block {
                    Block::List(list) if !reformat => list.start(),
                    _ => None,
                },
                list_type: match block {
                    Block::List(list) if !convert => Some(list.type_()),
                    _ => None,
                },
                checked: match block {
                    _ if matches!(expected, Expected::ChangeTask(item) if std::ptr::eq(item, block)) => None,
                    Block::ListItem(item) => item.checkbox(),
                    _ => None,
                },
            });
            match expected {
                Expected::ConvertTasks(list, statuses) if std::ptr::eq(list, block) => {
                    for (index, item) in block.child_blocks().enumerate() {
                        let principal = out.len() + 1;
                        collect(std::iter::once(item), Expected::ChangeTask(item), depth + 1, out);
                        if let Some(done) = statuses.and_then(|tasks| tasks.get(index).copied().flatten())
                            && let Some(first) = out.get_mut(principal)
                        {
                            first.text = first.text.and_then(|text| text.strip_prefix(status_text(done)));
                        }
                    }
                }
                Expected::Swap { list, left, right } if std::ptr::eq(list, block) => {
                    let mut children: Vec<_> = block.child_blocks().collect();
                    children.swap(left, right);
                    collect(children.into_iter(), expected, depth + 1, out);
                }
                Expected::RemoveEntries { list, start, end } if std::ptr::eq(list, block) => {
                    let mut children: Vec<_> = block.child_blocks().collect();
                    children.drain(start..end);
                    collect(children.into_iter(), expected, depth + 1, out);
                }
                Expected::ReorderEntries {
                    list,
                    start,
                    split,
                    end,
                } if std::ptr::eq(list, block) => {
                    let mut children: Vec<_> = block.child_blocks().collect();
                    children[start..end].rotate_left(split - start);
                    collect(children.into_iter(), expected, depth + 1, out);
                }
                _ => collect(block.child_blocks(), expected, depth + 1, out),
            }
        }
    }
    let mut result = Vec::new();
    collect(children, expected, 0, &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_a_continued_items_task_token() {
        let source =
            "* [*] Review the meter\r\n+\r\nimage::meter.svg[Meter]\r\n* Ordinary item\r\n";
        let selection = select(1, 0, 2);
        let edited = set_item_task(source, &selection, Some(false)).unwrap();
        let unchecked = source.replacen("[*]", "[ ]", 1);
        assert_eq!(edited.source, unchecked);
        assert_eq!(edited.focus_line, Some(1));
        let edited = set_item_task(&unchecked, &selection, None).unwrap();
        let ordinary = source.replacen("[*] ", "", 1);
        assert_eq!(edited.source, ordinary);
        let edited = set_item_task(&ordinary, &selection, Some(true)).unwrap();
        assert_eq!(edited.source, source.replacen("[*]", "[x]", 1));
    }

    #[test]
    fn removes_only_the_requested_block_and_its_continuation() {
        let image = "+\r\n.Meter map\r\nimage::meter.svg[Meter]\r\n";
        let table = "+\r\n.Expected readings\r\n[cols=2*]\r\n|===\r\n| Result | Detail\r\n|===\r\n";
        let source = format!("* [x] Review the meter\r\n{image}{table}* Other item\r\n");
        assert_eq!(
            remove_attachment(&source, 4, Attachment::Image)
                .unwrap()
                .unwrap()
                .source,
            source.replace(image, "")
        );
        assert_eq!(
            remove_attachment(&source, 6, Attachment::Table)
                .unwrap()
                .unwrap()
                .source,
            source.replace(table, "")
        );
        assert!(
            remove_attachment("image::meter.svg[Meter]\n", 1, Attachment::Image)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn splits_only_the_principal_of_a_projected_item() {
        let source =
            "* Things we'll do next\r\n** Existing child\r\n* Things we won't do\r\n\r\nLater.\r\n";
        let edit = split_item(source, &select(1, 0, 2), 1, "Things we'll do ", "next").unwrap();
        assert_eq!(
            edit.source,
            "* Things we'll do\r\n** Existing child\r\n* next\r\n* Things we won't do\r\n\r\nLater.\r\n"
        );
        assert_eq!(edit.focus_line, Some(3));
    }

    #[test]
    fn splits_wrapped_principal_text_without_moving_attached_content() {
        let source = "* We'll inspect *the gauge*\r\n  then check split point\r\n  and record the result.\r\n** Existing child\r\n* Existing sibling\r\n\r\nLater.\r\n";
        let edit = split_item(
            source,
            &select(1, 0, 2),
            1,
            "We'll inspect *the gauge*\n  then check split",
            " point\n  and record the result.",
        )
        .unwrap();
        assert_eq!(
            edit.source,
            "* We'll inspect *the gauge*\r\n  then check split\r\n** Existing child\r\n* point\r\n  and record the result.\r\n* Existing sibling\r\n\r\nLater.\r\n"
        );
        assert_eq!(edit.focus_line, Some(4));
        assert_eq!(edit.selection, Some(select(1, 1, 3)));
    }

    #[test]
    fn splits_explicitly_numbered_text_across_hard_breaks() {
        let source = "3. Inspect *the gauge* +\r\n  then check split point +\r\n  and record the result.\r\n.. Existing child\r\n4. Existing sibling\r\n\r\nLater.\r\n";
        let edit = split_item(
            source,
            &select(1, 0, 2),
            1,
            "Inspect *the gauge* +\n  then check split",
            " point +\n  and record the result.",
        )
        .unwrap();
        assert_eq!(
            edit.source,
            "3. Inspect *the gauge* +\r\n  then check split\r\n.. Existing child\r\n4. point +\r\n  and record the result.\r\n5. Existing sibling\r\n\r\nLater.\r\n"
        );
        assert_eq!(edit.focus_line, Some(4));
    }

    #[test]
    fn numbered_properties_preserve_title_anchor_unknown_fields_and_crlf() {
        let source = "= Guide\r\n\r\n.Sequence\r\n[[sequence]]\r\n[loweralpha%compact, start='3', custom=\"a,b\"]  \r\n. First\r\n. Second\r\n\r\nAfter.\r\n";
        let selection = select(6, 1, 2);
        let initial = read_properties(source, &selection).unwrap();
        assert_eq!(initial.start, "3");
        assert_eq!(initial.style, "loweralpha");
        let requested = ListProperties {
            style: "upperroman".into(),
            start: "12".into(),
            reversed: true,
            ..initial
        };
        let edited = update_properties(source, &selection, &requested).unwrap();
        assert_eq!(
            edited.source,
            source
                .replace(
                    "loweralpha%compact, start='3'",
                    "upperroman%compact, start='12'"
                )
                .replace("\r\n. First", "\r\n[%reversed]\r\n. First")
        );
        let selection = edited.selection.unwrap();
        assert_eq!(
            read_properties(&edited.source, &selection).unwrap(),
            requested
        );
        let html = asciidoc_html5::convert(&edited.source);
        assert!(
            html.contains(r#"<ol class="upperroman" type="I" start="12" reversed>"#),
            "{html}"
        );
    }

    #[test]
    fn clearing_reverse_and_start_leaves_the_other_options() {
        let source = "[loweralpha%reversed%compact,opts=\"interactive,reversed\",start=5]\n. First\n. Second\n";
        let selection = select(2, 0, 2);
        let props = read_properties(source, &selection).unwrap();
        assert!(props.reversed);
        let requested = ListProperties {
            reversed: false,
            start: String::new(),
            ..props
        };
        let edited = update_properties(source, &selection, &requested).unwrap();
        assert_eq!(
            edited.source,
            "[loweralpha%compact,opts=\"interactive\"]\n. First\n. Second\n"
        );
    }

    #[test]
    fn nested_list_style_is_independent_of_the_parent_and_siblings() {
        let source = "* Parent\n[loweralpha]\n. Child\n. Sibling\n* Last\n\nAfter.\n";
        let mut selection = select(1, 0, 2);
        selection.path[0].child_list = Some(0);
        selection.path.push(ListStep {
            item: 1,
            items: 2,
            child_list: None,
        });
        let current = read_properties(source, &selection).unwrap();
        assert_eq!(current.style, "loweralpha");
        let requested = ListProperties {
            style: "upperalpha".into(),
            ..current
        };
        let edited = update_properties(source, &selection, &requested).unwrap();
        assert_eq!(
            edited.source,
            source.replace("[loweralpha]", "[upperalpha]")
        );
        assert_eq!(edited.selection, Some(selection));
    }

    #[test]
    fn unformatted_bullet_list_can_gain_a_marker_style() {
        let source = "* One\n* Two\n\nAfter.\n";
        let selection = select(1, 0, 2);
        let initial = read_properties(source, &selection).unwrap();
        assert!(!initial.ordered);
        let requested = ListProperties {
            style: "square".into(),
            ..initial
        };
        let edited = update_properties(source, &selection, &requested).unwrap();
        assert_eq!(edited.source, format!("[square]\n{source}"));
        assert!(asciidoc_html5::convert(&edited.source).contains("<ul class=\"square\">"));
    }

    #[test]
    fn enables_and_clears_the_checklist_option_without_leaving_empty_metadata() {
        let source = "* [*] One\r\n* [ ] Two\r\n* Ordinary item\r\n";
        let selection = select(1, 0, 3);
        let initial = read_properties(source, &selection).unwrap();
        assert!(!initial.interactive);
        let requested = ListProperties {
            interactive: true,
            ..initial.clone()
        };
        let edited = update_properties(source, &selection, &requested).unwrap();
        assert_eq!(edited.source, format!("[%interactive]\r\n{source}"));
        assert!(asciidoc_html5::convert(&edited.source).contains("data-item-complete=\"1\""));
        let restored =
            update_properties(&edited.source, &edited.selection.unwrap(), &initial).unwrap();
        assert_eq!(restored.source, source);
    }

    #[test]
    fn clearing_interactive_preserves_other_short_and_named_checklist_options() {
        let source = "[square%interactive%compact, opts='interactive,example', role=operating]\r\n* [x] One\r\n* Two\r\n";
        let selection = select(2, 0, 2);
        let initial = read_properties(source, &selection).unwrap();
        assert!(initial.interactive);
        let requested = ListProperties {
            interactive: false,
            ..initial
        };
        let edited = update_properties(source, &selection, &requested).unwrap();
        assert_eq!(
            edited.source,
            "[square%compact, opts='example', role=operating]\r\n* [x] One\r\n* Two\r\n"
        );
    }

    fn select(list_line: usize, item: usize, items: usize) -> ListSelection {
        ListSelection {
            list_line,
            path: vec![ListStep {
                item,
                items,
                child_list: None,
            }],
        }
    }

    #[test]
    fn tab_preserves_projection_text_and_attachments_and_returns_the_new_path() {
        let source = "= Guide\r\n\r\n* We'll test\r\n* [ ] We'll *review* +  \r\n  the results.\r\n+\r\n----\r\n** Literal marker\r\n----\r\n** Next\r\n*** Detail\r\n* Last\r\n";
        let selected = select(3, 1, 3);
        let nested = reindent_item(source, &selected, false).unwrap();
        assert_eq!(
            nested.source,
            source
                .replace("* [ ]", "** [ ]")
                .replace("** Next", "*** Next")
                .replace("*** Detail", "**** Detail")
        );
        assert_eq!(nested.focus_line, Some(4));
        let mut child = select(3, 0, 2);
        child.path[0].child_list = Some(0);
        child.path.push(ListStep {
            item: 0,
            items: 1,
            child_list: None,
        });
        assert_eq!(nested.selection, Some(child.clone()));
        let restored = reindent_item(&nested.source, &child, true).unwrap();
        assert_eq!(restored.source, source);
        assert_eq!(restored.selection, Some(selected));
    }

    #[test]
    fn tab_continues_the_existing_child_list_and_renumbers_explicit_peers() {
        let source = "[start=3]\r\n03. First\r\na. Child\r\n04.  Second  \r\n05. Last";
        let nested = reindent_item(source, &select(1, 1, 3), false).unwrap();
        assert_eq!(
            nested.source,
            "[start=3]\r\n03. First\r\na. Child\r\nb.  Second  \r\n04. Last"
        );
        let selected = nested.selection.unwrap();
        assert_eq!(selected.path[1].item, 1);
        assert_eq!(
            reindent_item(&nested.source, &selected, true)
                .unwrap()
                .source,
            source
        );
    }

    #[test]
    fn tab_starts_a_nested_list_with_a_distinct_marker() {
        for (outer, nested, remaining) in [
            ("- First\n- Second\n- Last", "** Second", "- Last"),
            ("3. First\n4. Second\n5. Last", ".. Second", "4. Last"),
            (". First\n. Second\n. Last", ".. Second", ". Last"),
        ] {
            let edit = reindent_item(outer, &select(1, 1, 3), false).unwrap();
            assert!(edit.source.ends_with(&format!("\n{nested}\n{remaining}")));
            let back = reindent_item(&edit.source, edit.selection.as_ref().unwrap(), true).unwrap();
            assert_eq!(back.source, outer);
        }
    }

    #[test]
    fn promoting_an_item_retains_the_following_items_at_their_previous_depth() {
        let source = "* First\n** Earlier\n** Promote\n*** Child\n** Later\n* Last\n";
        let mut selected = select(1, 0, 2);
        selected.path[0].child_list = Some(0);
        selected.path.push(ListStep {
            item: 1,
            items: 3,
            child_list: None,
        });
        let edit = reindent_item(source, &selected, true).unwrap();
        assert_eq!(
            edit.source,
            "* First\n** Earlier\n* Promote\n** Child\n** Later\n* Last\n"
        );
        assert_eq!(edit.selection, Some(select(1, 1, 3)));
        let source = "* First\n** Earlier\n** Promote\n** Later\n* Last\n";
        assert_eq!(
            reindent_item(source, &selected, true).unwrap().source,
            source.replace("** Promote", "* Promote")
        );
    }

    #[test]
    fn tab_rejects_missing_parents_stale_selections_and_hidden_siblings() {
        let source = "* First\n* Second";
        assert!(reindent_item(source, &select(1, 0, 2), false).is_err());
        assert!(reindent_item(source, &select(1, 1, 2), true).is_err());
        assert!(reindent_item(source, &select(1, 1, 3), false).is_err());
        let source = "* First\nifdef::other[]\n* Hidden\nendif::[]\n* Second";
        assert!(reindent_item(source, &select(1, 1, 2), false).is_err());
    }

    #[test]
    fn converts_the_selected_level_and_keeps_mixed_children_and_continuations() {
        let source = "= Guide\r\n\r\n.Items\r\n[upperroman%reversed,start=3,role=review]\r\n3. We'll *review* +  \r\n  the results.\r\n+\r\n----\r\n4. Literal marker\r\n----\r\n.. Child\r\n4.  Last\r\n";
        let converted = convert_list(source, &select(5, 1, 2), false).unwrap();
        assert_eq!(
            converted.source,
            source
                .replace("upperroman%reversed,start=3,", ",")
                .replace("3. We'll", "* We'll")
                .replace("4.  Last", "*  Last")
        );
        assert_eq!(converted.focus_line, Some(12));
        let restored = convert_list(
            &converted.source,
            converted.selection.as_ref().unwrap(),
            true,
        )
        .unwrap();
        assert_eq!(
            restored.source,
            converted
                .source
                .replace("* We'll", ". We'll")
                .replace("*  Last", ".  Last")
        );
    }

    #[test]
    fn converting_a_list_keeps_a_sublist_from_collapsing_into_its_parent() {
        let source = "* First\n. Child\n.. Grandchild\n* Last\n";
        let edit = convert_list(source, &select(1, 1, 2), true).unwrap();
        assert_eq!(edit.source, ". First\n.. Child\n... Grandchild\n. Last\n");
        let mut nested = select(1, 0, 2);
        nested.path[0].child_list = Some(0);
        nested.path.push(ListStep {
            item: 0,
            items: 1,
            child_list: None,
        });
        let edited = convert_list(source, &nested, false).unwrap();
        assert_eq!(edited.source, "* First\n** Child\n.. Grandchild\n* Last\n");
        assert_eq!(edited.selection, Some(nested));
    }

    #[test]
    fn unlisting_preserves_wrapped_items_explicit_breaks_and_blank_separators() {
        let source = "= Guide\r\n\r\n[start=3]\r\n3. We'll *review* +  \r\n  the results.\r\n4.  Inspect this.\r\n\r\n5. Last";
        let edited = convert_list(source, &select(4, 1, 3), true).unwrap();
        assert_eq!(
            edited.source,
            "= Guide\r\n\r\nWe'll *review* +  \r\n  the results.\r\n\r\nInspect this.\r\n\r\nLast"
        );
        assert_eq!(edited.selection, None);
        assert_eq!(edited.focus_line, Some(6));
    }

    #[test]
    fn checklist_conversion_accounts_for_every_status_and_keeps_nested_tasks() {
        let original = ".Checks\r\n[.review%interactive]\r\n* [x] Inspect the *dial*.  \r\n+\r\n----\r\n[x] literal\r\n----\r\n** [*] Nested\r\n* Plain\r\n* [ ]  Close the valve.\r\n";
        let selected = select(1, 0, 3);
        assert_eq!(task_counts(original, &selected).unwrap(), Some((1, 2)));
        let steps = convert_checklist(original, &selected, true, true).unwrap();
        let expected = original.replace("%interactive", "")
            .replace("* [x] Inspect", ". Done — Inspect")
            .replace("* Plain", ". Plain")
            .replace("* [ ]  Close", ".  To do — Close");
        assert_eq!(steps.source, expected);
        assert_eq!(task_counts(&steps.source, steps.selection.as_ref().unwrap()).unwrap(), None);
        let bullets = convert_checklist(original, &selected, false, false).unwrap();
        assert_eq!(bullets.source, original.replace("%interactive", "").replace("[x] Inspect", "Inspect").replace("[ ]  Close", " Close"));
        let plain = "[%interactive]\n- [*] Done\n- [ ] Next\n";
        assert_eq!(convert_checklist(plain, &select(1, 0, 2), false, false).unwrap().source, "- Done\n- Next\n");
        assert!(convert_checklist("* [x] [ ] Literal text\n", &select(1, 0, 1), false, false).is_err());
    }

    #[test]
    fn changing_markers_cannot_discard_tasks_or_reinterpret_item_text_as_a_block() {
        let task = "* [x] Done\n* Next\n";
        for ordered in [false, true] {
            assert!(convert_list(task, &select(1, 0, 2), ordered).is_err());
        }
        for source in [
            "* First\n* NOTE: This is an ordinary item.",
            "* First\n** Nested\n* Next",
            "* First\n+\n----\nText\n----\n* Next",
        ] {
            assert!(convert_list(source, &select(1, 0, 2), false).is_err());
        }
    }

    #[test]
    fn writing_into_a_draft_uses_one_real_sibling_and_keeps_placeholder_like_text_elsewhere() {
        let source = "[start=3]\r\n3. New item\r\n.. Child\r\n4. Older item\r\n";
        let edit = draft_item(source, &select(2, 0, 2), true, "We'll *inspect*").unwrap();
        assert_eq!(
            edit.source,
            "[start=3]\r\n3. New item\r\n.. Child\r\n4. We'll *inspect*\r\n5. Older item\r\n"
        );
        assert_eq!(edit.selection, Some(select(2, 1, 3)));
        assert_eq!(edit.focus_line, Some(4));
        let before = draft_item(source, &select(2, 0, 2), false, "Begin").unwrap();
        assert_eq!(
            before.source,
            "[start=3]\r\n3. Begin\r\n4. New item\r\n.. Child\r\n5. Older item\r\n"
        );
        assert_eq!(before.focus_line, Some(2));
        for invalid in [
            "  ",
            "Next\n.. Unexpected child",
            "Next\n\nAnother paragraph",
        ] {
            assert!(draft_item(source, &select(2, 0, 2), true, invalid).is_err());
        }
    }

    #[test]
    fn leaving_a_draft_keeps_headings_continuations_and_next_item_metadata_intact() {
        let source = "= Guide\n\n.Steps\n[role=review]\n* Start\n** Child\n+\n----\nText\n----\n[#next]\n* End\n\nNext.\n";
        let first = select(5, 0, 2);
        let second = select(5, 1, 2);
        assert_eq!(draft_paragraph_line(source, &first, false), Some(3));
        assert_eq!(draft_paragraph_line(source, &first, true), Some(11));
        assert_eq!(draft_paragraph_line(source, &second, false), Some(11));
        assert_eq!(draft_paragraph_line(source, &second, true), Some(14));
        assert_eq!(
            draft_paragraph_line("* One\n* Two", &select(1, 1, 2), true),
            Some(4)
        );
        assert_eq!(
            draft_paragraph_line("* One\n\n* Two", &select(1, 0, 2), true),
            Some(3)
        );
        let mut nested = first.clone();
        nested.path[0].child_list = Some(0);
        nested.path.push(ListStep {
            item: 0,
            items: 1,
            child_list: None,
        });
        assert_eq!(draft_paragraph_line(source, &nested, true), None);
    }

    #[test]
    fn moves_the_entire_subtree_and_keeps_a_continued_listing() {
        let source =
            "= Guide\n\n* First\n* Parent\n** Child\n+\n----\nAttached code.\n----\n* Last\n";
        let edited = edit_item(source, &select(3, 1, 3), ListAction::Up).unwrap();
        assert_eq!(
            edited.source,
            "= Guide\n\n* Parent\n** Child\n+\n----\nAttached code.\n----\n* First\n* Last\n"
        );
        assert_eq!(edited.focus_line, Some(3));
        assert_eq!(edited.selection, Some(select(3, 0, 3)));
    }

    #[test]
    fn removes_the_nested_list_when_its_final_item_is_deleted() {
        let source = "= Guide\n\n* Parent\n** Only child\n* Neighbor\n";
        let mut selection = select(3, 0, 2);
        selection.path[0].child_list = Some(0);
        selection.path.push(ListStep {
            item: 0,
            items: 1,
            child_list: None,
        });
        let edited = edit_item(source, &selection, ListAction::Delete).unwrap();
        assert_eq!(edited.source, "= Guide\n\n* Parent\n* Neighbor\n");
        assert_eq!(edited.selection, Some(select(3, 0, 2)));
    }

    #[test]
    fn deletes_only_the_requested_branch_and_keeps_other_continuations() {
        let source = "= Guide\n\n* Keep\n+\n----\nKeep this listing.\n----\n* Remove\n** Its child\n+\n....\nRemove this literal.\n....\n* Last\n";
        let edited = edit_item(source, &select(3, 1, 3), ListAction::Delete).unwrap();
        assert_eq!(
            edited.source,
            "= Guide\n\n* Keep\n+\n----\nKeep this listing.\n----\n* Last\n"
        );
        assert_eq!(edited.selection, Some(select(3, 1, 2)));
    }

    #[test]
    fn focuses_the_next_paragraph_after_deleting_the_final_item() {
        let source = "= Guide\n\nBefore.\n\n.List title\n* Only item\n\nAfter.\n";
        let edited = edit_item(source, &select(6, 0, 1), ListAction::Delete).unwrap();
        assert_eq!(edited.source, "= Guide\n\nBefore.\n\nAfter.\n");
        assert_eq!(edited.focus_line, Some(5));
        assert_eq!(edited.selection, None);
    }

    #[test]
    fn keeps_explicit_markers_at_their_positions_when_moving_items() {
        let source = "= Guide\r\n\r\n5. First  \r\n6. Second";
        let edited = edit_item(source, &select(3, 0, 2), ListAction::Down).unwrap();
        assert_eq!(edited.source, "= Guide\r\n\r\n5. Second\r\n6. First  ");
        assert_eq!(edited.selection, Some(select(3, 1, 2)));
    }

    #[test]
    fn keeps_the_initial_number_when_deleting_an_explicitly_numbered_item() {
        let source = "= Guide\n\n5. First\n6. Second\n7. Third\n";
        let edited = edit_item(source, &select(3, 0, 3), ListAction::Delete).unwrap();
        assert_eq!(edited.source, "= Guide\n\n5. Second\n6. Third\n");
        assert_eq!(edited.selection, Some(select(3, 0, 2)));
    }

    #[test]
    fn inserts_before_an_explicit_item_and_shifts_numbering_without_changing_other_bytes() {
        let source = "= Guide\r\n\r\n[start=3]\r\n03. First  \r\n04.  Second\r\n05. Third";
        let edited = edit_item(source, &select(3, 1, 3), ListAction::InsertBefore).unwrap();
        assert_eq!(
            edited.source,
            "= Guide\r\n\r\n[start=3]\r\n03. First  \r\n04. New item\r\n05.  Second\r\n06. Third"
        );
        assert_eq!(edited.selection, Some(select(3, 1, 4)));
    }

    #[test]
    fn inserts_after_the_whole_item_including_nested_lists_and_continuations() {
        let source =
            "3. Parent\n* Child\n\n+\n----\nKeep this listing.\n----\n4. After\n\nSeparate.\n";
        let edited = edit_item(source, &select(1, 0, 2), ListAction::InsertAfter).unwrap();
        assert_eq!(
            edited.source,
            "3. Parent\n* Child\n\n+\n----\nKeep this listing.\n----\n4. New item\n5. After\n\nSeparate.\n"
        );
        assert_eq!(edited.selection, Some(select(1, 1, 3)));
    }

    #[test]
    fn adds_a_numbered_sibling_inside_the_selected_nested_branch() {
        let source = "* Parent\n3. First child\n4. Last child\n* Other root item\n";
        let mut selection = select(1, 0, 2);
        selection.path[0].child_list = Some(0);
        selection.path.push(ListStep {
            item: 1,
            items: 2,
            child_list: None,
        });
        let edited = edit_item(source, &selection, ListAction::InsertAfter).unwrap();
        assert_eq!(
            edited.source,
            "* Parent\n3. First child\n4. Last child\n5. New item\n* Other root item\n"
        );
        selection.path[1].item = 2;
        selection.path[1].items = 3;
        assert_eq!(edited.selection, Some(selection));
    }

    #[test]
    fn extends_roman_and_alphabetic_marker_styles() {
        for (marker, successor) in [("iv)", "v)"), ("IX)", "X)"), ("y.", "z."), ("A.", "B.")] {
            let source = format!("{marker} Existing item");
            let edited = edit_item(&source, &select(1, 0, 1), ListAction::InsertAfter).unwrap();
            assert_eq!(edited.source, format!("{source}\n{successor} New item"));
        }
        assert!(edit_item("z. Last", &select(1, 0, 1), ListAction::InsertAfter).is_err());
    }

    #[test]
    fn inserts_projected_bullets_with_the_same_level_and_original_bytes() {
        let source = "* Parent\n** Existing child\n** Last child\n* Next parent\n";
        let mut selection = select(1, 0, 2);
        selection.path[0].child_list = Some(0);
        selection.path.push(ListStep {
            item: 0,
            items: 2,
            child_list: None,
        });
        let edited = edit_item(source, &selection, ListAction::InsertBefore).unwrap();
        assert_eq!(
            edited.source,
            "* Parent\n** New item\n** Existing child\n** Last child\n* Next parent\n"
        );
        selection.path[1].items = 3;
        assert_eq!(edited.selection, Some(selection));
    }

    #[test]
    fn keeps_an_items_anchor_and_role_with_its_existing_text() {
        let source = "3. First\n[#second.special]\n4. Second\n";
        let edited = edit_item(source, &select(1, 1, 2), ListAction::InsertBefore).unwrap();
        assert_eq!(
            edited.source,
            "3. First\n4. New item\n[#second.special]\n5. Second\n"
        );
        let html = asciidoc_html5::convert(&edited.source);
        assert!(html.contains("<li id=\"second\" class=\"special\">\n<p>Second</p>"));
    }

    #[test]
    fn attaches_a_table_to_the_selected_item_after_its_nested_list() {
        let source = "* Parent\n** Existing child\n* Neighbor\n\nOutside.\n";
        let table = "[cols=2*]\n|===\n| Result | Detail\n|===\n";
        let edit = insert_block(source, &select(1, 0, 2), table).unwrap();
        assert_eq!(
            edit.source,
            "* Parent\n** Existing child\n\n+\n[cols=2*]\n|===\n| Result | Detail\n|===\n* Neighbor\n\nOutside.\n"
        );
        assert_eq!(edit.focus_line, Some(5));
        let html = asciidoc_html5::convert(&edit.source);
        assert!(html.find("<table").unwrap() < html.find("<p>Neighbor</p>").unwrap());
    }

    #[test]
    fn attaches_only_inside_the_selected_numbered_sibling_and_keeps_crlf() {
        let source = "[start=3]\r\n3. Keep\r\n4. Selected  \r\n5. Neighbor";
        let edit =
            insert_block(source, &select(1, 1, 3), "image::diagram.png[Process map]").unwrap();
        assert_eq!(
            edit.source,
            "[start=3]\r\n3. Keep\r\n4. Selected  \r\n\r\n+\r\nimage::diagram.png[Process map]\r\n5. Neighbor"
        );
        assert_eq!(edit.focus_line, Some(6));
    }

    #[test]
    fn attaches_to_the_nested_task_instead_of_its_parent_or_sublist() {
        let mut selected = select(1, 0, 2);
        selected.path[0].child_list = Some(0);
        selected.path.push(ListStep {
            item: 0,
            items: 2,
            child_list: None,
        });
        for children in ["", "** Check the scale\r\n"] {
            let source = format!(
                ". Parent\r\n* [ ] Review the display  \r\n{children}* [ ] Peer\r\n. Second"
            );
            let tip = ".Tip title\n[TIP]\n====\nCheck again.\n====";
            let edit = insert_block(&source, &selected, tip).unwrap();
            let expected = source.replace(
                "display  ",
                "display  \r\n+\r\n.Tip title\r\n[TIP]\r\n====\r\nCheck again.\r\n====",
            );
            assert_eq!(edit.source, expected);
            assert_eq!(edit.focus_line, Some(4));
            let next =
                insert_block(&edit.source, &selected, "----\nRead the result.\n----").unwrap();
            assert_eq!(
                next.source,
                expected.replace(
                    "again.\r\n====",
                    "again.\r\n====\r\n+\r\n----\r\nRead the result.\r\n----"
                )
            );
        }
    }

    #[test]
    fn inserts_and_removes_a_titled_sublist_without_stealing_siblings() {
        for (marker, child, nested) in [
            ("*", "* [ ] ", "** [ ] "),
            (".", ". ", ".. "),
            ("1.", ". ", ".. "),
            ("-", "* ", "** "),
            ("*", ". ", ". "),
        ] {
            let neighbor = if marker == "1." { "2." } else { marker };
            let source = format!("{marker} Start  \r\n{neighbor} Finish\r\n\r\nOutside.\r\n");
            let block = format!(".Checks\n{child}Inspect\n{child}Test");
            let result = insert_block(&source, &select(1, 0, 2), &block).unwrap();
            let attached = format!("+\r\n.Checks\r\n{nested}Inspect\r\n{nested}Test\r\n");
            assert_eq!(
                result.source,
                source.replace("Start  \r\n", &format!("Start  \r\n{attached}"))
            );
            let mut selected = select(1, 0, 2);
            selected.path[0].child_list = Some(0);
            selected.path.push(ListStep {
                item: 0,
                items: 2,
                child_list: None,
            });
            let first = edit_item(&result.source, &selected, ListAction::Delete).unwrap();
            assert_eq!(
                first.source,
                result.source.replace(&format!("{nested}Inspect\r\n"), "")
            );
            selected.path[1].items = 1;
            let last = edit_item(&first.source, &selected, ListAction::Delete).unwrap();
            assert_eq!(last.source, source);
            assert_eq!(last.selection, Some(select(1, 0, 2)));
        }
    }

    #[test]
    fn attaching_to_a_nested_list_skips_ancestor_markers_and_preserves_existing_connectors() {
        let source = "* First\n. Selected\n. Next\n* Last\n";
        let mut selected = select(1, 0, 2);
        selected.path[0].child_list = Some(0);
        selected.path.push(ListStep {
            item: 0,
            items: 2,
            child_list: None,
        });
        let edited = insert_block(source, &selected, "* One\n* Two").unwrap();
        assert_eq!(
            edited.source,
            "* First\n. Selected\n+\n** One\n** Two\n. Next\n* Last\n"
        );
        let listing = "----\n* not a marker\n. not a step\n----";
        let more = insert_block(&edited.source, &selected, listing).unwrap();
        assert_eq!(
            more.source,
            edited
                .source
                .replace("Selected", &format!("Selected\n+\n{listing}"))
        );
        let separate =
            insert_block(&edited.source, &selected, ".Steps\n. Test\n. Complete").unwrap();
        assert_eq!(
            separate.source,
            edited.source.replace(
                "Selected",
                "Selected\n+\n--\n.Steps\n. Test\n. Complete\n--"
            )
        );
    }

    #[test]
    fn a_continued_description_list_loses_its_connector_only_with_the_final_definition() {
        let source = "* First\n* Second\n";
        let attached = insert_block(source, &select(1, 0, 2), "Valve:: Controls flow").unwrap();
        assert_eq!(
            attached.source,
            "* First\n+\nValve:: Controls flow\n* Second\n"
        );
        let removed = edit_description_entry(
            &attached.source,
            DescriptionSelection {
                list_line: 3,
                term_line: 3,
            },
            DescriptionAction::Delete,
        )
        .unwrap();
        assert_eq!(removed.source, source);
    }

    #[test]
    fn attach_nested_definitions_and_continue_the_innermost_entry() {
        let source = "Valve:: Maintains pressure.\nGauge:: Displays pressure.\n";
        let selected = |text, line| {
            definition_owner(
                text,
                DescriptionSelection {
                    list_line: line,
                    term_line: line,
                },
            )
            .unwrap()
        };
        let child =
            insert_block(source, &selected(source, 1), "Seal:: Keeps fluid inside.").unwrap();
        assert_eq!(
            child.source,
            "Valve:: Maintains pressure.\n+\nSeal::: Keeps fluid inside.\nGauge:: Displays pressure.\n"
        );
        let nested = insert_block(
            &child.source,
            &selected(&child.source, 3),
            "----\nSeal size 15\n----",
        )
        .unwrap();
        assert_eq!(
            nested.source,
            child
                .source
                .replace("Gauge::", "+\n----\nSeal size 15\n----\nGauge::")
        );
    }

    #[test]
    fn attach_to_a_definition_via_either_name_and_move_the_whole_entry() {
        let heading = ".Equipment terms\r\n[horizontal,labelwidth=35]\r\n";
        let names = "Isolation valve::\r\nValve:: Maintains pressure.  \r\n";
        let next = "Gauge:: Displays pressure.\r\n";
        let source = format!("{heading}{names}{next}");
        let quote = ".Field notes\n[quote,\"Avery Lane\"]\n____\nCheck the dial.\n____";
        let attached = format!("{names}\r\n+\r\n{}\r\n", quote.replace('\n', "\r\n"));
        for term_line in [3, 4] {
            let selected = DescriptionSelection {
                list_line: 1,
                term_line,
            };
            let owner = definition_owner(&source, selected).unwrap();
            let inserted = insert_block(&source, &owner, quote).unwrap();
            assert_eq!(inserted.source, format!("{heading}{attached}{next}"));
            let moved = edit_description_entry(
                &inserted.source,
                selected,
                DescriptionAction::Move { down: true },
            )
            .unwrap();
            assert_eq!(moved.source, format!("{heading}{next}{attached}"));
        }
    }

    #[test]
    fn refuses_source_that_would_make_multiple_or_unowned_blocks() {
        let source = "* First\n* Second\n";
        let selection = select(1, 0, 2);
        assert!(insert_block(source, &selection, "One paragraph.\n\nAnother paragraph.").is_err());
        assert!(insert_block(source, &selection, ":hidden: content").is_err());
    }

    #[test]
    fn edits_only_the_term_on_a_shared_definition_line() {
        let source = "= Guide\r\n\r\nGlossary entry::  Keep *all* original definition bytes. \r\nNeighbor:: Unchanged\r\n";
        assert_eq!(read_description_term(source, 3).unwrap(), "Glossary entry");
        let edited = update_description_term(source, 3, "New entry").unwrap();
        assert_eq!(edited.source, source.replace("Glossary entry", "New entry"));
        assert_eq!(
            read_description_term(&edited.source, 3).unwrap(),
            "New entry"
        );
        assert_eq!(edited.focus_line, Some(3));
    }

    #[test]
    fn renames_grouped_terms_and_leaves_existing_anchors_and_delimiters() {
        let source =
            "Alias::\nOfficial:: Definition.\n\nSee <<preserve>>.\n\n[[preserve]]\nOutside.\n";
        let edited = update_description_term(source, 1, "Another name").unwrap();
        assert_eq!(edited.source, source.replace("Alias", "Another name"));
        assert!(update_description_term(source, 1, "Invalid:: nested").is_err());
        assert!(update_description_term(source, 1, "").is_err());
    }

    #[test]
    fn projects_terminal_colons_and_preserves_their_imported_spelling() {
        let source = "Pressure&#x3A;::\r\n**Gauge pressure**:: Shows *static* pressure.\r\n\r\n\
                      Valve: ::  Maintains pressure.  \r\n";
        assert_eq!(read_description_term(source, 1).unwrap(), "Pressure:");
        assert_eq!(read_description_term(source, 4).unwrap(), "Valve:");
        assert_eq!(
            update_description_term(source, 1, "Pressure:")
                .unwrap()
                .source,
            source
        );
        assert_eq!(
            update_description_term(source, 1, "Measured pressure:")
                .unwrap()
                .source,
            source.replace("Pressure&#x3A;", "Measured pressure&#x3A;")
        );
        assert_eq!(
            update_description_term(source, 4, "Regulating valve:")
                .unwrap()
                .source,
            source.replace("Valve: ::", "Regulating valve: ::")
        );
    }

    #[test]
    fn a_new_terminal_colon_cannot_change_the_selected_list_delimiter() {
        let source = "**Air** pressure::  Existing definition.\n";
        let edit = update_description_term(source, 1, "**Air** pressure:").unwrap();
        assert_eq!(
            edit.source,
            "**Air** pressure&#58;::  Existing definition.\n"
        );
        assert_eq!(
            read_description_term(&edit.source, 1).unwrap(),
            "**Air** pressure:"
        );
    }

    #[test]
    fn changes_description_layout_and_preserves_owned_content_and_metadata() {
        let source = "= Guide\r\n\r\nEarlier.  \r\n\r\n.Terms\r\n[horizontal#terms.local%strong,labelwidth=25,itemwidth=75,custom=\"a,b\"] \r\nAlias::\r\nMain:: First paragraph.\r\n+\r\n----\r\nNearby example.\r\n----\r\nOther:: Second paragraph.\r\n\r\nLater.\r\n";
        let edited =
            change_description_layout(source, 5, DescriptionLayout::QuestionAndAnswer).unwrap();
        assert_eq!(
            edited.source,
            source.replace("horizontal#terms", "qanda#terms")
        );
        assert_eq!(
            read_description_layout(&edited.source, 5).unwrap().layout,
            DescriptionLayout::QuestionAndAnswer
        );
        assert_eq!(edited.focus_line, Some(5));
    }

    #[test]
    fn returning_to_stacked_layout_removes_only_the_explicit_layout() {
        let source =
            "[horizontal]\n[qanda,role=detail]\nAlias::\nOfficial:: Definition.\nTrailing term::\n";
        let edited = change_description_layout(source, 1, DescriptionLayout::Vertical).unwrap();
        assert_eq!(
            edited.source,
            "[,role=detail]\nAlias::\nOfficial:: Definition.\nTrailing term::\n"
        );
        assert_eq!(
            read_description_layout(&edited.source, 1).unwrap().layout,
            DescriptionLayout::Vertical
        );
        let noop =
            change_description_layout(&edited.source, 1, DescriptionLayout::Vertical).unwrap();
        assert_eq!(noop.source, edited.source);
    }

    #[test]
    fn adds_a_description_layout_to_an_unstyled_list_only() {
        let source = "Before.\n\nTerm:: Meaning.\n\nAfter.\n";
        let edited = change_description_layout(source, 3, DescriptionLayout::Horizontal).unwrap();
        assert_eq!(
            edited.source,
            source.replace("Term::", "[horizontal]\nTerm::")
        );
        assert!(
            change_description_layout("* Ordinary item\n", 1, DescriptionLayout::Horizontal)
                .is_err()
        );
    }

    fn change_description_layout(
        source: &str,
        line: usize,
        layout: DescriptionLayout,
    ) -> Result<ListEdit, String> {
        let mut settings = read_description_layout(source, line)?;
        settings.layout = layout;
        apply_description_layout(source, line, settings)
    }

    #[test]
    fn edits_marked_term_options_without_changing_other_description_list_fields() {
        let source = "= Guide\r\n\r\n.Terms\r\n[.equipment]\r\n[ordered.stack,custom=\"a,b\"]  \r\n[subject-stop=\" —\"]\r\nValve!:: Definition.  \r\n\r\nElsewhere.\r\n";
        assert_eq!(
            read_description_layout(source, 3).unwrap(),
            DescriptionSettings {
                layout: DescriptionLayout::Numbered,
                stacked: true,
                subject_stop: Some(" —".into()),
                ..DescriptionSettings::default()
            }
        );
        let requested = DescriptionSettings {
            layout: DescriptionLayout::Bulleted,
            stacked: false,
            subject_stop: Some(String::new()),
            ..DescriptionSettings::default()
        };
        let updated = apply_description_layout(source, 3, requested.clone()).unwrap();
        assert_eq!(
            updated.source,
            source
                .replace("ordered.stack", "unordered")
                .replace("subject-stop=\" —\"", "subject-stop=\"\"")
        );
        assert_eq!(
            read_description_layout(&updated.source, 3).unwrap(),
            requested
        );
    }

    #[test]
    fn changes_horizontal_widths_and_bold_terms_without_rewriting_other_fields() {
        let source = "[horizontal#terms.equipment%strong,labelwidth=\"25%\", itemwidth=75,custom=\"a,b\"]  \r\nValve:: Definition.  \r\n";
        let mut settings = read_description_layout(source, 1).unwrap();
        assert_eq!(settings.term_width, "25%");
        assert_eq!(settings.definition_width, "75");
        assert!(settings.bold_terms);
        settings.term_width = "40.5%".into();
        settings.definition_width = "59.5".into();
        settings.bold_terms = false;
        let edit = apply_description_layout(source, 1, settings.clone()).unwrap();
        assert_eq!(
            edit.source,
            source.replace(
                "%strong,labelwidth=\"25%\", itemwidth=75",
                ",labelwidth=\"40.5%\", itemwidth=59.5"
            )
        );
        assert_eq!(read_description_layout(&edit.source, 1).unwrap(), settings);
        settings.term_width = "120".into();
        assert!(apply_description_layout(source, 1, settings).is_err());
    }

    #[test]
    fn groups_description_aliases_and_their_attached_content_when_moving() {
        let heading = ".Equipment\r\n[horizontal]\r\n";
        let valve = "Valve alias::\r\nValve:: Maintains pressure.  \r\n+\r\n----\r\nrecord torque\r\n----\r\n";
        let gauge = "Gauge:: Displays pressure.\r\n";
        let following = "\r\nRetain this note.  \r\n";
        let source = format!("{heading}{valve}{gauge}{following}");
        let edit = edit_description_entry(
            &source,
            DescriptionSelection {
                list_line: 1,
                term_line: 4,
            },
            DescriptionAction::Move { down: true },
        )
        .unwrap();
        assert_eq!(edit.source, format!("{heading}{gauge}{valve}{following}"));
        assert_eq!(edit.focus_line, Some(4));
        let deletion = edit_description_entry(
            &edit.source,
            DescriptionSelection {
                list_line: 1,
                term_line: 5,
            },
            DescriptionAction::Delete,
        )
        .unwrap();
        assert_eq!(deletion.source, format!("{heading}{gauge}{following}"));
    }

    #[test]
    fn inserts_a_description_entry_at_eof_without_adding_a_final_newline() {
        let source = "First:: Existing definition.\r\nLast:: Keep this text.  ";
        let edit = edit_description_entry(
            source,
            DescriptionSelection {
                list_line: 1,
                term_line: 2,
            },
            DescriptionAction::Insert {
                placement: DescriptionInsertion::After,
                term: "Status:".into(),
                definition: "Inspect the seal.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            edit.source,
            format!("{source}\r\nStatus&#58;:: Inspect the seal.")
        );
        assert_eq!(edit.focus_line, Some(3));
    }

    #[test]
    fn refuses_a_stale_canvas_selection_or_a_link_to_the_removed_item() {
        let source = "= Guide\n\nSee <<target>>.\n\n* First\n* [[target]]Second\n";
        assert!(edit_item(source, &select(5, 0, 3), ListAction::Delete).is_err());
        let error = edit_item(source, &select(5, 1, 2), ListAction::Delete)
            .err()
            .unwrap();
        assert!(error.contains("target"), "{error}");
    }
}
