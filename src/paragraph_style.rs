//! Source-preserving visual styles for AsciiDoc paragraphs.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock, SimpleBlockStyle},
};

use crate::{
    container_styles::edit_marker,
    render::{SourceLocations, preview_options},
    section_styles::{is_part_intro_site, load_with_options},
    source::LineRange,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Style {
    #[default]
    Ordinary,
    Lead,
    Literal,
    PartIntroduction,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Alignment {
    #[default]
    Default,
    Left,
    Center,
    Right,
    Justify,
}

impl Alignment {
    fn role(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Left => Some("text-left"),
            Self::Center => Some("text-center"),
            Self::Right => Some("text-right"),
            Self::Justify => Some("text-justify"),
        }
    }

    fn from_role(role: &str) -> Option<Self> {
        match role {
            "text-left" => Some(Self::Left),
            "text-center" => Some(Self::Center),
            "text-right" => Some(Self::Right),
            "text-justify" => Some(Self::Justify),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Properties {
    pub(crate) style: Style,
    pub(crate) alignment: Alignment,
    pub(crate) hard_breaks: bool,
    pub(crate) can_use_part_introduction: bool,
}

impl Properties {
    fn formatting(self) -> (Style, Alignment, bool) {
        (self.style, self.alignment, self.hard_breaks)
    }
}

const UNMAPPED: &str = "This paragraph does not map unambiguously to editable source.";

pub(crate) fn read(source: &str, line: usize) -> Result<Properties, String> {
    let (document, _) = load_with_options(source, preview_options());
    Ok(find(&document, source, line)?.properties)
}

/// Returns the physical content lines, excluding the title and attributes.
#[cfg(test)]
pub(crate) fn content_range(source: &str, line: usize) -> Option<LineRange> {
    let (document, _) = load_with_options(source, preview_options());
    find(&document, source, line)
        .ok()
        .map(|target| target.content)
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    requested: &Properties,
) -> Result<(String, usize), String> {
    let (document, options) = load_with_options(source, preview_options());
    let current = find(&document, source, line)?;
    if current.properties.formatting() == requested.formatting() {
        return Ok((source.into(), current.content.start));
    }
    let adding_intro = requested.style == Style::PartIntroduction
        && current.properties.style != Style::PartIntroduction;
    if adding_intro && !current.properties.can_use_part_introduction {
        return Err(
            "Choose the sole opening paragraph before the first chapter of a book part.".into(),
        );
    }
    let changes = Changes::new(&current, requested);
    let raw = &source[current.body.clone()];
    let body = if changes.convert_literal {
        reindent(raw, requested.style == Style::Literal)
    } else {
        raw.to_owned()
    };
    let mut metadata = rewrite_metadata(&source[current.metadata.clone()], &current.eol, &changes)?;
    if adding_intro {
        metadata = edit_marker(
            &metadata,
            current.block.declared_style(),
            Some("partintro"),
            &current.eol,
        )?;
    } else if current.properties.style == Style::PartIntroduction
        && requested.style != Style::PartIntroduction
    {
        metadata = edit_marker(&metadata, Some("partintro"), None, &current.eol)?;
    }
    let focus = current.whole.start + metadata.lines().count();
    let mut edited = String::new();
    edited.push_str(&source[..current.metadata.start]);
    edited.push_str(&metadata);
    edited.push_str(&body);
    edited.push_str(&source[current.body.end..]);

    let reparsed = asciidoc_html5::load_with(&edited, &options);
    let updated = find(&reparsed, &edited, focus)?;
    if updated.properties.formatting() != requested.formatting()
        || target_metadata(&current) != target_metadata(&updated)
        || outline(document.child_blocks(), current.block)
            != outline(reparsed.child_blocks(), updated.block)
    {
        return Err("The requested paragraph formatting would change nearby source or could not be represented safely.".into());
    }
    Ok((edited, updated.content.start))
}

struct Target<'a> {
    block: &'a Block<'a>,
    whole: LineRange,
    content: LineRange,
    metadata: Range<usize>,
    body: Range<usize>,
    eol: String,
    properties: Properties,
    implicit_lead_site: bool,
    explicit_lead: bool,
}

fn find<'a>(document: &'a Document<'a>, source: &str, line: usize) -> Result<Target<'a>, String> {
    let locations = SourceLocations::new(document, source);
    let physical: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let lead_site = document.child_blocks().find_map(|block| {
        matches!(block, Block::Preamble(_))
            .then(|| block.child_blocks().next())
            .flatten()
    });
    let mut matches = document.descendant_blocks().filter_map(|block| {
        let Block::Simple(paragraph) = block else {
            return None;
        };
        if !matches!(
            paragraph.style(),
            SimpleBlockStyle::Paragraph | SimpleBlockStyle::Literal
        ) {
            return None;
        }
        let whole = locations.range(block.span())?;
        let content = locations.range(paragraph.content().original())?;
        if !(whole.start..=content.end).contains(&line) {
            return None;
        }
        let eol_at = |line: usize| {
            let start = *physical.get(line.checked_sub(1)?)?;
            let end = physical.get(line).copied().unwrap_or(source.len());
            source.get(start..end)
        };
        let column = paragraph.content().original().col().checked_sub(1)?;
        if !eol_at(content.start)?
            .chars()
            .take(column)
            .all(char::is_whitespace)
        {
            return None;
        }
        let eol = if eol_at(content.start)?.ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let body_start = *physical.get(content.start.checked_sub(1)?)?;
        let body_end = physical.get(content.end).copied().unwrap_or(source.len());
        let prefix_start = *physical.get(whole.start.checked_sub(1)?)?;
        let roles = block.roles();
        let implicit_lead_site = lead_site.is_some_and(|candidate| std::ptr::eq(candidate, block));
        let explicit_lead = roles.contains(&"lead");
        let declared = block.declared_style();
        let style = if declared == Some("partintro") {
            Style::PartIntroduction
        } else if paragraph.style() == SimpleBlockStyle::Literal {
            Style::Literal
        } else if explicit_lead || (implicit_lead_site && roles.is_empty()) {
            Style::Lead
        } else {
            Style::Ordinary
        };
        let alignment = roles
            .iter()
            .find_map(|role| Alignment::from_role(role))
            .unwrap_or_default();
        Some(Target {
            block,
            whole,
            content,
            metadata: prefix_start..body_start,
            body: body_start..body_end,
            eol: eol.into(),
            properties: Properties {
                style,
                alignment,
                hard_breaks: block.has_option("hardbreaks"),
                can_use_part_introduction: paragraph.style() == SimpleBlockStyle::Paragraph
                    && matches!(declared, None | Some("normal" | "partintro"))
                    && is_part_intro_site(document, block),
            },
            implicit_lead_site,
            explicit_lead,
        })
    });
    matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or_else(|| UNMAPPED.into())
}

struct Changes {
    convert_literal: bool,
    remove_style: Option<&'static str>,
    lead: Option<bool>,
    alignment: Option<Alignment>,
    hard_breaks: Option<bool>,
    ensure_normal_role: bool,
}

impl Changes {
    fn new(target: &Target<'_>, requested: &Properties) -> Self {
        let current = target.properties;
        let convert_literal =
            (current.style == Style::Literal) != (requested.style == Style::Literal);
        let remove_style = match (current.style, requested.style) {
            (Style::Literal, Style::Lead | Style::Ordinary) => Some("literal"),
            (Style::Ordinary | Style::Lead, Style::Literal) => Some("normal"),
            _ => None,
        };
        let alignment = (current.alignment != requested.alignment).then_some(requested.alignment);
        let lead = if requested.style == Style::PartIntroduction {
            None
        } else if requested.style == Style::Lead {
            (!target.explicit_lead && (current.style != Style::Lead || alignment.is_some()))
                .then_some(true)
        } else {
            target.explicit_lead.then_some(false)
        };
        let hard_breaks =
            (current.hard_breaks != requested.hard_breaks).then_some(requested.hard_breaks);
        let ensure_normal_role = target.implicit_lead_site
            && requested.style == Style::Ordinary
            && requested.alignment == Alignment::Default
            && !target
                .block
                .roles()
                .iter()
                .any(|role| *role != "lead" && Alignment::from_role(role).is_none());
        Self {
            convert_literal,
            remove_style,
            lead,
            alignment,
            hard_breaks,
            ensure_normal_role,
        }
    }

    fn remove_role(&self, role: &str) -> bool {
        (self.lead.is_some() && role == "lead")
            || (self.alignment.is_some() && Alignment::from_role(role).is_some())
    }
}

fn reindent(source: &str, literal: bool) -> String {
    let mut result = String::with_capacity(source.len());
    let first = source.lines().next().unwrap_or_default();
    let indent = first
        .bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count();
    for line in source.split_inclusive('\n') {
        if !line.trim().is_empty() && literal {
            result.push_str("    ");
            result.push_str(line);
        } else if !literal {
            let remove = line
                .bytes()
                .take(indent)
                .take_while(|byte| matches!(byte, b' ' | b'\t'))
                .count();
            result.push_str(&line[remove..]);
        } else {
            result.push_str(line);
        }
    }
    result
}

fn rewrite_metadata(source: &str, eol: &str, changes: &Changes) -> Result<String, String> {
    let mut result = String::new();
    for line in source.split_inclusive('\n') {
        let text = line.trim_end();
        let Some(attrs) = text
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        else {
            result.push_str(line);
            continue;
        };
        if attrs.starts_with('[') {
            result.push_str(line);
            continue;
        }
        let mut fields = Vec::new();
        for (index, field) in attributes(attrs)?.into_iter().enumerate() {
            let rewritten = if let Some((key, value)) = field.split_once('=') {
                match key.trim() {
                    "role" if changes.lead.is_some() || changes.alignment.is_some() => {
                        remove_values(field, value, char::is_whitespace, |role| {
                            changes.remove_role(role)
                        })
                    }
                    "options" | "opts" if changes.hard_breaks.is_some() => remove_values(
                        field,
                        value,
                        |ch| ch == ',',
                        |option| option == "hardbreaks",
                    ),
                    _ => Some(field.to_owned()),
                }
            } else if index == 0 {
                Some(rewrite_shorthand(field, changes))
            } else {
                Some(field.to_owned())
            };
            if let Some(rewritten) = rewritten {
                fields.push(rewritten);
            }
        }
        let rewritten = fields.join(",");
        if rewritten == attrs {
            result.push_str(line);
        } else if !rewritten.trim().is_empty() {
            result.push('[');
            result.push_str(&rewritten);
            result.push(']');
            result.push_str(&line[text.len()..]);
        }
    }

    let mut added = String::new();
    if changes.lead == Some(true) {
        added.push_str(".lead");
    }
    if changes.ensure_normal_role {
        added.push_str(".normal");
    }
    if let Some(role) = changes.alignment.and_then(Alignment::role) {
        added.push('.');
        added.push_str(role);
    }
    if changes.hard_breaks == Some(true) {
        added.push_str("%hardbreaks");
    }
    if !added.is_empty() {
        result.push_str(&format!("[{added}]{eol}"));
    }
    Ok(result)
}

fn attributes(text: &str) -> Result<Vec<&str>, String> {
    let mut fields = Vec::new();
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
            fields.push(&text[start..index]);
            start = index + 1;
        } else if matches!(ch, '\'' | '"') {
            let prefix = text[start..index].trim();
            if prefix.is_empty() || prefix.ends_with('=') {
                quote = Some(ch);
            }
        }
    }
    if quote.is_some() {
        return Err("The existing paragraph attributes contain an ambiguous quote.".into());
    }
    fields.push(&text[start..]);
    Ok(fields)
}

fn rewrite_shorthand(field: &str, changes: &Changes) -> String {
    let value = field.trim();
    if value.starts_with(['\'', '"']) {
        return field.into();
    }
    let leading = field.len() - field.trim_start().len();
    let base_end = value.find(['.', '#', '%']).unwrap_or(value.len());
    let base = &value[..base_end];
    let mut next = field[..leading].to_owned();
    if changes.remove_style != Some(base) {
        next.push_str(base);
    }
    let mut tokens = &value[base_end..];
    while !tokens.is_empty() {
        let end = tokens[1..]
            .find(['.', '#', '%'])
            .map_or(tokens.len(), |index| index + 1);
        let (token, rest) = tokens.split_at(end);
        let remove = token
            .strip_prefix('.')
            .is_some_and(|role| changes.remove_role(role))
            || (changes.hard_breaks.is_some() && token == "%hardbreaks");
        if !remove {
            next.push_str(token);
        }
        tokens = rest;
    }
    next.push_str(&field[leading + value.len()..]);
    next
}

fn remove_values(
    field: &str,
    value: &str,
    delimiter: impl Fn(char) -> bool + Copy,
    remove: impl Fn(&str) -> bool,
) -> Option<String> {
    let trimmed = value.trim();
    let (body, quote) = if trimmed.len() >= 2
        && trimmed.starts_with(['\'', '"'])
        && trimmed.ends_with(&trimmed[..1])
    {
        (&trimmed[1..trimmed.len() - 1], &trimmed[..1])
    } else {
        (trimmed, "")
    };
    if !body.split(delimiter).any(|word| remove(word.trim())) {
        return Some(field.into());
    }
    // Keep the text and padding of every surviving attribute value. When a
    // name disappears, it takes precisely one adjacent separator with it.
    let mut rewritten = String::new();
    let mut found = false;
    let mut start = 0;
    for (end, ch) in body
        .char_indices()
        .chain(std::iter::once((body.len(), '\0')))
    {
        if ch != '\0' && !delimiter(ch) {
            continue;
        }
        let word = &body[start..end];
        if !word.trim().is_empty() {
            let removed = remove(word.trim());
            if !removed {
                rewritten.push_str(word);
                if ch != '\0' {
                    rewritten.push(ch);
                }
                found = true;
            }
        } else if ch != '\0' {
            rewritten.push(ch);
        }
        start = end + ch.len_utf8();
    }
    if !found {
        return None;
    }
    let rewritten = rewritten.trim_end_matches(delimiter);
    let begin = field.len() - value.trim_start().len();
    Some(format!(
        "{}{quote}{rewritten}{quote}{}",
        &field[..begin],
        &field[begin + trimmed.len()..]
    ))
}

fn target_metadata(
    target: &Target<'_>,
) -> (Option<String>, Option<String>, Vec<String>, Vec<String>) {
    let block = target.block;
    let id = block.id().map(str::to_owned);
    let title = block.title_source().map(|value| value.data().to_owned());
    let roles = block
        .roles()
        .into_iter()
        .filter(|role| !matches!(*role, "lead" | "normal") && Alignment::from_role(role).is_none())
        .map(str::to_owned)
        .collect();
    let options = block
        .options()
        .into_iter()
        .filter(|option| *option != "hardbreaks")
        .map(str::to_owned)
        .collect();
    (id, title, roles, options)
}

fn outline<'a>(
    children: impl Iterator<Item = &'a Block<'a>>,
    selected: &Block<'_>,
) -> Vec<(usize, String, String, String)> {
    fn collect<'a>(
        children: impl Iterator<Item = &'a Block<'a>>,
        selected: &Block<'_>,
        depth: usize,
        output: &mut Vec<(usize, String, String, String)>,
    ) {
        for block in children {
            if matches!(block, Block::Preamble(_)) {
                collect(block.child_blocks(), selected, depth, output);
                continue;
            }
            let selected_block = std::ptr::eq(block, selected);
            let style = if selected_block {
                "".into()
            } else {
                block.resolved_context().to_string()
            };
            let text = if !selected_block && block.child_blocks().next().is_none() {
                block.span().data().trim_end()
            } else {
                ""
            };
            output.push((
                depth,
                style,
                block.id().unwrap_or_default().into(),
                text.into(),
            ));
            collect(block.child_blocks(), selected, depth + 1, output);
        }
    }
    let mut result = Vec::new();
    collect(children, selected, 0, &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_lead_alignment_and_automatic_breaks_without_reflowing_crlf_prose() {
        let source = "= Guide\r\n\r\n== Setup\r\n\r\n[#instructions.custom%unbreakable, vendor=\"a,b\"]\r\nTighten the *bolt*.\r\nRestore the cover.\r\n\r\nAfter.\r\n";
        let requested = Properties {
            style: Style::Lead,
            alignment: Alignment::Justify,
            hard_breaks: true,
            ..Properties::default()
        };
        let (updated, focus) = apply(source, 6, &requested).unwrap();
        assert_eq!(focus, 7);
        assert_eq!(
            updated,
            source.replace("Tighten", "[.lead.text-justify%hardbreaks]\r\nTighten")
        );
        let html = asciidoc_html5::convert(&updated);
        assert!(
            html.contains("class=\"paragraph custom lead text-justify\""),
            "{html}"
        );
        assert!(html.contains("<strong>bolt</strong>.<br>"), "{html}");
        assert_eq!(read(&updated, focus).unwrap(), requested);
    }

    #[test]
    fn disabling_paragraph_wide_breaks_preserves_authored_plus_and_unknown_options() {
        let source = "[role=\"field text-right lead\",opts=\"unbreakable,hardbreaks\"]\nFirst line +\nSecond line\nThird line.\n";
        let requested = Properties {
            style: Style::Ordinary,
            alignment: Alignment::Left,
            hard_breaks: false,
            ..Properties::default()
        };
        let (updated, _) = apply(source, 2, &requested).unwrap();
        assert_eq!(
            updated,
            "[role=\"field\",opts=\"unbreakable\"]\n[.text-left]\nFirst line +\nSecond line\nThird line.\n"
        );
        let html = asciidoc_html5::convert(&updated);
        assert_eq!(html.matches("<br>").count(), 1, "{html}");
    }

    #[test]
    fn explicit_ordinary_style_disables_implicit_preamble_lead() {
        let source = "= Guide\n\nOpening paragraph.\n\n== Setup\n\nOther paragraph.\n";
        assert_eq!(read(source, 3).unwrap().style, Style::Lead);
        let (updated, focus) = apply(source, 3, &Properties::default()).unwrap();
        assert_eq!(updated, source.replace("Opening", "[.normal]\nOpening"));
        assert_eq!(read(&updated, focus).unwrap().style, Style::Ordinary);
    }

    #[test]
    fn indented_literal_conversion_preserves_roles_and_is_reversible() {
        let source = "= Guide\n\n== Setup\n\n[#instructions.technical]\nSet *level*.\n  This line was indented.\n\nAfter.\n";
        let literal = Properties {
            style: Style::Literal,
            ..Properties::default()
        };
        let (updated, focus) = apply(source, 6, &literal).unwrap();
        assert_eq!(
            updated,
            source.replace(
                "Set *level*.\n  This line",
                "    Set *level*.\n      This line"
            )
        );
        assert_eq!(
            content_range(&updated, focus),
            Some(LineRange { start: 6, end: 7 })
        );
        let html = asciidoc_html5::convert(&updated);
        assert!(html.contains("class=\"literalblock technical\""), "{html}");
        assert!(
            html.contains("<pre>Set *level*.\n  This line was indented.</pre>"),
            "{html}"
        );
        assert_eq!(
            apply(&updated, focus, &Properties::default()).unwrap().0,
            source
        );
    }

    #[test]
    fn switching_away_from_an_explicit_literal_style_retains_its_other_attributes() {
        let source =
            "[literal.audit,subs=\"specialchars\"]\n  First line.\n    Second line.\n\nAfter.\n";
        let (updated, focus) = apply(source, 2, &Properties::default()).unwrap();
        assert_eq!(
            updated,
            "[.audit,subs=\"specialchars\"]\nFirst line.\n  Second line.\n\nAfter.\n"
        );
        assert_eq!(read(&updated, focus).unwrap().style, Style::Ordinary);
    }

    #[test]
    fn refuses_literal_conversion_if_text_would_become_a_structural_marker() {
        let source = "  * This is literal source.\n  More text.\n";
        assert!(apply(source, 1, &Properties::default()).is_err());
    }

    #[test]
    fn explicitly_marks_and_restores_the_sole_opening_paragraph_of_a_book_part() {
        let source = "= Guide\r\n:doctype: book\r\n\r\n= Field work\r\n\r\n[#instructions.field]\r\nRead the *notes*.\r\n\r\n== Equipment\r\n\r\nWear gloves.\r\n";
        assert!(read(source, 7).unwrap().can_use_part_introduction);
        assert!(!read(source, 11).unwrap().can_use_part_introduction);
        let properties = Properties {
            style: Style::PartIntroduction,
            ..Properties::default()
        };
        assert!(apply(source, 11, &properties).is_err());
        let (marked, line) = apply(source, 7, &properties).unwrap();
        assert_eq!(marked, source.replace("Read", "[partintro]\r\nRead"));
        assert_eq!(read(&marked, line).unwrap().style, Style::PartIntroduction);
        assert_eq!(
            apply(&marked, line, &Properties::default()).unwrap().0,
            source
        );
        let multiple = source.replace(
            "Read the *notes*.\r\n",
            "Read the *notes*.\r\n\r\nAdditional introduction.\r\n",
        );
        assert!(!read(&multiple, 7).unwrap().can_use_part_introduction);
        assert!(apply(&multiple, 7, &properties).is_err());
    }
}
