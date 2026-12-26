//! Source-backed publishing settings for existing page breaks.

use crate::i18n::{tr, ui};
use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, Break, BreakType, FindBlocks, IsBlock},
};
use leptos::prelude::*;
use web_sys::KeyboardEvent;

use crate::{
    block_properties::BlockMarker,
    render::{SourceLocations, preview_options},
};

const LAYOUT: &str = "page-layout";
const UNMAPPED: &str = "Select a page break owned by the current document.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PageOrientation {
    #[default]
    Inherit,
    Portrait,
    Landscape,
}

impl PageOrientation {
    fn from_attribute(value: Option<&str>) -> Self {
        match value {
            Some("portrait") => Self::Portrait,
            Some("landscape") => Self::Landscape,
            _ => Self::Inherit,
        }
    }

    fn attribute(self) -> Option<&'static str> {
        match self {
            Self::Inherit => None,
            Self::Portrait => Some("portrait"),
            Self::Landscape => Some("landscape"),
        }
    }
}

pub(crate) struct PageBreakEdit {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) struct PageBreakProperties {
    orientation: PageOrientation,
    force: bool,
    column: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BreakModifier {
    Forced,
    Column,
}

impl BreakModifier {
    fn marker(self) -> BlockMarker<'static> {
        match self {
            Self::Forced => BlockMarker::Option("always"),
            Self::Column => BlockMarker::Role("column"),
        }
    }

    fn present(self, node: &Break<'_>) -> bool {
        match self {
            Self::Forced => node.options().contains(&"always"),
            Self::Column => node.roles().contains(&"column"),
        }
    }

    fn attribute_line(self) -> &'static str {
        match self {
            Self::Forced => "[%always]",
            Self::Column => "[.column]",
        }
    }
}

pub(crate) fn properties(source: &str, line: usize) -> Result<PageBreakProperties, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let target = locate(source, &lines, &document, line)?;
    Ok(PageBreakProperties {
        orientation: target.orientation(),
        force: BreakModifier::Forced.present(target.node),
        column: BreakModifier::Column.present(target.node),
    })
}

pub(crate) fn apply_properties(
    source: &str,
    line: usize,
    requested: PageBreakProperties,
) -> Result<PageBreakEdit, String> {
    let oriented = apply(source, line, requested.orientation)?;
    let forced = modify_break(oriented, line, BreakModifier::Forced, requested.force)?;
    modify_break(forced, line, BreakModifier::Column, requested.column)
}

fn modify_break(
    edit: PageBreakEdit,
    fallback_line: usize,
    modifier: BreakModifier,
    enabled: bool,
) -> Result<PageBreakEdit, String> {
    let options = preview_options().source_locations(false);
    let document = asciidoc_html5::load_with(&edit.source, &options);
    let lines: Vec<_> = edit.source.split_inclusive('\n').collect();
    let target = locate(
        &edit.source,
        &lines,
        &document,
        edit.focus_line.unwrap_or(fallback_line),
    )?;
    if modifier.present(target.node) == enabled {
        return Ok(edit);
    }
    let metadata = &lines[target.metadata_start..target.macro_line];
    let mut rewritten = String::new();
    if enabled {
        rewritten = metadata.concat();
        let eol = if lines[target.macro_line].ends_with("\r\n")
            || !lines[target.macro_line].ends_with('\n')
                && target.macro_line > 0
                && lines[target.macro_line - 1].ends_with("\r\n")
        {
            "\r\n"
        } else {
            "\n"
        };
        rewritten.push_str(modifier.attribute_line());
        rewritten.push_str(eol);
    } else {
        for line in metadata {
            let trimmed = line.trim_end();
            let Some(attrs) = trimmed.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
                rewritten.push_str(line);
                continue;
            };
            if attrs.starts_with('[') {
                rewritten.push_str(line);
                continue;
            }
            let remaining =
                crate::block_properties::remove_marker_from_attributes(attrs, modifier.marker())?;
            if !remaining.is_empty() {
                rewritten.push('[');
                rewritten.push_str(&remaining);
                rewritten.push(']');
                rewritten.push_str(&line[trimmed.len()..]);
            }
        }
    }

    let new_line = target.metadata_start + 1 + rewritten.bytes().filter(|&b| b == b'\n').count();
    let mut candidate = lines[..target.metadata_start].concat();
    candidate.push_str(&rewritten);
    candidate.extend(lines[target.macro_line..].iter().copied());
    let updated = asciidoc_html5::load_with(&candidate, &options);
    let new_lines: Vec<_> = candidate.split_inclusive('\n').collect();
    let new_target = locate(&candidate, &new_lines, &updated, new_line)?;
    if modifier.present(new_target.node) != enabled
        || target.layout_attribute() != new_target.layout_attribute()
        || !same_settings(target.node, new_target.node, Some(modifier))
        || asciidoc_html5::convert_document_with(&document, &options)
            != asciidoc_html5::convert_document_with(&updated, &options)
    {
        return Err("The break could not be changed without affecting its other settings.".into());
    }
    let focus_line = new_target.metadata_start + 1;
    Ok(PageBreakEdit {
        source: candidate,
        focus_line: Some(focus_line),
    })
}

fn apply(source: &str, line: usize, orientation: PageOrientation) -> Result<PageBreakEdit, String> {
    let options = preview_options().source_locations(false);
    let document = asciidoc_html5::load_with(source, &options);
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let target = locate(source, &lines, &document, line)?;
    if target.orientation() == orientation {
        return Ok(PageBreakEdit {
            source: source.into(),
            focus_line: Some(target.metadata_start + 1),
        });
    }

    let metadata = &lines[target.metadata_start..target.macro_line];
    let entries = metadata
        .iter()
        .map(|line| layout_fields(line))
        .collect::<Result<Vec<_>, _>>()?;
    let mut prefix = String::new();
    if let Some(value) = orientation.attribute() {
        let ownership = entries.iter().enumerate().rev().find_map(|(line, fields)| {
            let fields = fields.as_ref()?;
            let field = fields.entries.iter().rposition(|entry| is_layout(entry))?;
            Some((line, fields, field))
        });
        if let Some((line, fields, field)) = ownership {
            prefix = metadata[..line].concat();
            fields.write_value(field, value, &mut prefix);
            prefix.extend(metadata[line + 1..].iter().copied());
        } else {
            prefix = metadata.concat();
            let previous = target
                .macro_line
                .checked_sub(1)
                .and_then(|index| lines.get(index));
            let eol = if lines[target.macro_line].ends_with("\r\n")
                || !lines[target.macro_line].ends_with('\n')
                    && previous.is_some_and(|previous| previous.ends_with("\r\n"))
            {
                "\r\n"
            } else {
                "\n"
            };
            prefix.push_str(&format!("[{LAYOUT}={value}]{eol}"));
        }
    } else {
        for (line, fields) in metadata.iter().zip(&entries) {
            match fields {
                Some(fields) => fields.remove_layout(&mut prefix),
                None => prefix.push_str(line),
            }
        }
    }

    let macro_line =
        target.metadata_start + 1 + prefix.bytes().filter(|&byte| byte == b'\n').count();
    let mut candidate = lines[..target.metadata_start].concat();
    candidate.push_str(&prefix);
    candidate.extend(lines[target.macro_line..].iter().copied());
    let updated = asciidoc_html5::load_with(&candidate, &options);
    let new_lines: Vec<_> = candidate.split_inclusive('\n').collect();
    let new_target = locate(&candidate, &new_lines, &updated, macro_line)?;
    if new_target.orientation() != orientation
        || orientation == PageOrientation::Inherit && new_target.layout_attribute().is_some()
        || !same_settings(target.node, new_target.node, None)
        || asciidoc_html5::convert_document_with(&document, &options)
            != asciidoc_html5::convert_document_with(&updated, &options)
    {
        return Err("The orientation could not be changed without affecting the page break's other settings.".into());
    }
    let focus_line = new_target.metadata_start + 1;
    Ok(PageBreakEdit {
        source: candidate,
        focus_line: Some(focus_line),
    })
}

struct Target<'a> {
    node: &'a Break<'a>,
    metadata_start: usize,
    macro_line: usize,
}

impl<'a> Target<'a> {
    fn layout_attribute(&self) -> Option<&'a str> {
        self.node
            .attrlist()?
            .attributes()
            .filter(|attribute| attribute.name() == Some(LAYOUT))
            .map(|attribute| attribute.value())
            .next_back()
    }

    fn orientation(&self) -> PageOrientation {
        PageOrientation::from_attribute(self.layout_attribute())
    }
}

fn locate<'a>(
    source: &str,
    lines: &[&str],
    document: &'a Document<'a>,
    line: usize,
) -> Result<Target<'a>, String> {
    let locations = SourceLocations::new(document, source);
    let mut matching = document.descendant_blocks().filter_map(|block| {
        let Block::Break(node) = block else {
            return None;
        };
        if node.type_() != BreakType::Page || node.span().col() != 1 {
            return None;
        }
        let range = locations.range(node.span())?;
        let macro_line = range.end.checked_sub(1)?;
        ((range.start..=range.end).contains(&line) && lines.get(macro_line)?.trim_end() == "<<<")
            .then_some(Target {
                node,
                metadata_start: range.start - 1,
                macro_line,
            })
    });
    matching
        .next()
        .filter(|_| matching.next().is_none())
        .ok_or_else(|| UNMAPPED.into())
}

fn same_settings(before: &Break<'_>, after: &Break<'_>, modifier: Option<BreakModifier>) -> bool {
    fn attributes<'a>(
        node: &'a Break<'a>,
        modifier: Option<BreakModifier>,
    ) -> Vec<(Option<&'a str>, &'a str)> {
        let Some(list) = node.attrlist() else {
            return Vec::new();
        };
        let shorthand = list.nth_attribute(1);
        list.attributes()
            .filter(|attribute| attribute.name() != Some(LAYOUT))
            .filter(|attribute| match modifier {
                None => true,
                Some(_) if shorthand.is_some_and(|first| std::ptr::eq(first, *attribute)) => false,
                Some(BreakModifier::Forced) => {
                    !matches!(attribute.name(), Some("opts" | "options"))
                }
                Some(BreakModifier::Column) => attribute.name() != Some("role"),
            })
            .map(|attribute| (attribute.name(), attribute.value()))
            .collect()
    }
    fn other_values<'a>(values: Vec<&'a str>, excluded: Option<&str>) -> Vec<&'a str> {
        values
            .into_iter()
            .filter(|value| Some(*value) != excluded)
            .collect()
    }
    let force = (modifier == Some(BreakModifier::Forced)).then_some("always");
    let column = (modifier == Some(BreakModifier::Column)).then_some("column");
    before.id() == after.id()
        && before.title() == after.title()
        && before.declared_style() == after.declared_style()
        && other_values(before.roles(), column) == other_values(after.roles(), column)
        && other_values(before.options(), force) == other_values(after.options(), force)
        && attributes(before, modifier) == attributes(after, modifier)
}

struct Fields<'a> {
    entries: Vec<&'a str>,
    close_and_trailing: &'a str,
}

impl Fields<'_> {
    fn write_value(&self, field: usize, value: &str, out: &mut String) {
        let mut entries = self.entries.clone();
        let entry = entries[field];
        let (prefix, authored) = entry.split_once('=').expect("named layout attribute");
        let leading = &authored[..authored.len() - authored.trim_start().len()];
        let authored_value = authored.trim();
        let trailing = &authored[leading.len() + authored_value.len()..];
        let quote = ["\"", "'"]
            .into_iter()
            .find(|quote| {
                authored_value.len() >= 2
                    && authored_value.starts_with(quote)
                    && authored_value.ends_with(quote)
            })
            .unwrap_or_default();
        let updated = format!("{prefix}={leading}{quote}{value}{quote}{trailing}");
        entries[field] = &updated;
        self.write(&entries, out);
    }

    fn remove_layout(&self, out: &mut String) {
        let mut rebuilt = Vec::new();
        // Keep the original position of any unnamed field after a layout
        // setting. An empty field occupies the position without changing it.
        let last_positional = self
            .entries
            .iter()
            .rposition(|field| field.trim_start().starts_with(['"', '\'']) || !field.contains('='));
        for (index, field) in self.entries.iter().copied().enumerate() {
            if !is_layout(field) {
                rebuilt.push(field);
            } else if last_positional.is_some_and(|positional| index < positional) {
                rebuilt.push("");
            }
        }
        if rebuilt.iter().any(|entry| !entry.trim().is_empty()) {
            self.write(&rebuilt, out);
        }
    }

    fn write(&self, entries: &[&str], out: &mut String) {
        out.push('[');
        out.push_str(&entries.join(","));
        out.push_str(self.close_and_trailing);
    }
}

fn is_layout(entry: &str) -> bool {
    entry
        .split_once('=')
        .is_some_and(|(name, _)| name.trim() == LAYOUT)
}

fn layout_fields(line: &str) -> Result<Option<Fields<'_>>, String> {
    let trimmed = line.trim_end();
    let Some(text) = trimmed
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'))
    else {
        return Ok(None);
    };
    if text.starts_with('[') || !text.contains(LAYOUT) {
        return Ok(None);
    }
    let mut entries = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            } else if ch == '\\' {
                escaped = true;
            }
        } else if ch == ',' {
            entries.push(&text[start..index]);
            start = index + 1;
        } else if matches!(ch, '\'' | '"') {
            let prefix = text[start..index].trim();
            if prefix.is_empty() || prefix.ends_with('=') {
                quote = Some(ch);
            }
        }
    }
    if quote.is_some() {
        return Err("A page-break attribute has ambiguous quotation marks.".into());
    }
    entries.push(&text[start..]);
    Ok(entries
        .iter()
        .any(|entry| is_layout(entry))
        .then_some(Fields {
            entries,
            close_and_trailing: &line[trimmed.len() - 1..],
        }))
}

#[component]
pub(crate) fn PageBreakStylePanel(
    initial: PageBreakProperties,
    apply: Callback<PageBreakProperties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let settings = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel image-panel" aria-label=tr("Page break properties")
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(settings.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <label>{tr("Advance to")}
                <select aria-label=tr("Advance to") on:change=move |event| {
                    settings.update(|state| state.column = event_target_value(&event) == "column");
                }>
                    <option value="page" selected=!initial.column>{tr("Next page")}</option>
                    <option value="column" selected=initial.column>{tr("Next column, when the template uses columns")}</option>
                </select>
            </label>
            <label>{tr("Orientation")}
                <select autofocus aria-label=tr("Orientation") on:change=move |event| {
                    let value = event_target_value(&event);
                    settings.update(|state| state.orientation = PageOrientation::from_attribute(Some(&value)));
                }>
                    <option value="inherit" selected=initial.orientation == PageOrientation::Inherit>{tr("Continue current orientation")}</option>
                    <option value="portrait" selected=initial.orientation == PageOrientation::Portrait>{tr("Portrait")}</option>
                    <option value="landscape" selected=initial.orientation == PageOrientation::Landscape>{tr("Landscape")}</option>
                </select>
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || settings.with(|state| state.force)
                    on:change=move |event| settings.update(|state| state.force = event_target_checked(&event)) />
                {move || if settings.with(|state| state.column) {
                    "Always advance to the next column in PDF"
                } else {
                    "Always start a new page in PDF"
                }}
            </label>
            <button type="submit" class="button">{tr("Apply break settings")}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str, line: usize) -> Result<PageOrientation, String> {
        properties(source, line).map(|props| props.orientation)
    }

    #[test]
    fn removes_only_the_forced_option_in_shorthand_and_named_lists() {
        let source = "= Guide\r\n\r\nBefore.\r\n\r\n[.separator%always%other,options=\"custom,always\",page-layout=portrait,keep=\"x,y\"]\r\n<<<\r\n\r\nAfter.\r\n";
        let mut settings = properties(source, 6).unwrap();
        assert!(settings.force);
        settings.force = false;
        let edited = apply_properties(source, 6, settings).unwrap();
        assert_eq!(
            edited.source,
            source
                .replace("%always", "")
                .replace("custom,always", "custom")
        );
        assert!(!properties(&edited.source, 6).unwrap().force);
    }

    #[test]
    fn adds_a_forced_option_to_an_existing_break_with_metadata() {
        let source = "= Guide\r\n\r\nBefore.\r\n\r\n<<<\r\n\r\n[.separator,custom=\"old,value\"]\r\n<<<\r\n\r\nAfter.\r\n";
        let mut settings = properties(source, 8).unwrap();
        settings.force = true;
        let edited = apply_properties(source, 8, settings).unwrap();
        assert_eq!(
            edited.source,
            source.replace("value\"]\r\n<<<", "value\"]\r\n[%always]\r\n<<<")
        );
    }

    #[test]
    fn removes_only_the_column_role_in_shorthand_and_named_roles() {
        let source = "= Guide\r\n\r\nBefore.\r\n\r\n[.separator.column%always,role=\"column wide\",page-layout=portrait,keep=\"x,y\"]\r\n<<<\r\n\r\nAfter.\r\n";
        let mut settings = properties(source, 6).unwrap();
        assert!(settings.column && settings.force);
        settings.column = false;
        let edited = apply_properties(source, 6, settings).unwrap();
        assert_eq!(
            edited.source,
            source.replace(".column", "").replace("column wide", "wide")
        );
        let restored = properties(&edited.source, 6).unwrap();
        assert!(!restored.column && restored.force);
    }

    #[test]
    fn adds_and_resets_orientation_with_exact_crlf_round_trip() {
        let source = "= Guide\r\n\r\nBefore.  \r\n\r\n[%always]\r\n<<<\r\n\r\nAfter.  \r\n";
        assert_eq!(read(source, 6).unwrap(), PageOrientation::Inherit);
        let landscape = apply(source, 5, PageOrientation::Landscape).unwrap();
        assert_eq!(landscape.focus_line, Some(5));
        assert!(
            crate::render::render(&landscape.source, false)
                .html
                .contains("<div style=\"page-break-after: always;\" data-source-line=\"5\"></div>")
        );
        assert_eq!(
            landscape.source,
            source.replace("<<<", "[page-layout=landscape]\r\n<<<")
        );
        assert_eq!(
            read(&landscape.source, 7).unwrap(),
            PageOrientation::Landscape
        );
        let restored = apply(&landscape.source, 7, PageOrientation::Inherit).unwrap();
        assert_eq!(restored.focus_line, Some(5));
        assert_eq!(restored.source, source);
    }

    #[test]
    fn edits_only_the_literal_value_in_an_existing_attribute_list() {
        let source = "= Guide\n\nBefore.\n\n[%always,foo=\"with,comma\",page-layout = 'portrait',role=wide]\n<<<\n\nAfter.\n";
        assert_eq!(read(source, 6).unwrap(), PageOrientation::Portrait);
        let no_op = apply(source, 6, PageOrientation::Portrait).unwrap();
        assert_eq!(no_op.source, source);
        let landscape = apply(source, 6, PageOrientation::Landscape).unwrap();
        assert_eq!(
            landscape.source,
            source.replace("'portrait'", "'landscape'")
        );
        let reset = apply(&landscape.source, 6, PageOrientation::Inherit).unwrap();
        assert_eq!(
            reset.source,
            source.replace("page-layout = 'portrait',", "")
        );
    }

    #[test]
    fn keeps_an_orientation_role_and_never_targets_a_false_break() {
        let source = "= Guide\n\nText.\n\n[.portrait]\n[page-layout=landscape]\n<<<\n\n----\n<<<\n----\n\n'''\n";
        let reset = apply(source, 7, PageOrientation::Inherit).unwrap();
        assert_eq!(
            reset.source,
            source.replace("[page-layout=landscape]\n", "")
        );
        assert_eq!(read(&reset.source, 6).unwrap(), PageOrientation::Inherit);
        assert!(apply(source, 10, PageOrientation::Portrait).is_err());
        assert!(apply(source, 13, PageOrientation::Portrait).is_err());
    }

    #[test]
    fn identifies_the_legacy_role_as_separate_from_the_explicit_override() {
        let source = "= Guide\n\nBefore.\n\n[.portrait]\n<<<\n\nAfter.\n";
        let edited = apply(source, 6, PageOrientation::Landscape).unwrap();
        assert_eq!(
            edited.source,
            source.replace("<<<", "[page-layout=landscape]\n<<<")
        );
        assert_eq!(read(&edited.source, 7).unwrap(), PageOrientation::Landscape);
    }

    #[test]
    fn follows_the_publisher_last_value_and_clears_all_owned_settings() {
        let source = "= Guide\n\nBefore.\n\n[page-layout=portrait,page-layout=landscape,role=wide]\n<<<\n\nAfter.\n";
        assert_eq!(read(source, 6).unwrap(), PageOrientation::Landscape);
        let portrait = apply(source, 6, PageOrientation::Portrait).unwrap();
        assert_eq!(
            portrait.source,
            source.replace("layout=landscape", "layout=portrait")
        );
        let reset = apply(&portrait.source, 6, PageOrientation::Inherit).unwrap();
        assert_eq!(
            reset.source,
            source.replace("page-layout=portrait,page-layout=landscape,", "")
        );
    }
}
