//! Source-backed formatting for blocks whose metadata belongs to the current document.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, CompoundDelimitedContext, ContentModel, FindBlocks, IsBlock, SimpleBlockStyle},
};

use crate::{
    container_styles::{group_for_pagination, needs_pagination_wrapper, pagination_wrapper_line},
    render::{SourceLocations, preview_options},
    section_edit::broken_target,
    source::LineRange,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BlockProperties {
    pub(crate) title: String,
    pub(crate) anchor: String,
    pub(crate) roles: String,
    pub(crate) alignment: String,
    pub(crate) keep_together: bool,
    pub(crate) disclosure: Option<DisclosureProperties>,
    pub(crate) verbatim_fit: Option<bool>,
    pub(crate) verbatim_layout: Option<VerbatimLayout>,
    pub(crate) substitutions: Option<Vec<String>>,
    pub(crate) quote: Option<QuoteProperties>,
    pub(crate) code: Option<CodeProperties>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DisclosureProperties {
    pub(crate) enabled: bool,
    pub(crate) expanded: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuoteProperties {
    pub(crate) attribution: String,
    pub(crate) citation: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CodeProperties {
    pub(crate) language: String,
    pub(crate) line_numbers: bool,
    pub(crate) line_start: String,
    pub(crate) highlighted_lines: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VerbatimLayout {
    pub(crate) tab_size: String,
    pub(crate) indent: String,
}

pub(crate) struct PropertiesEdit {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
}

pub(crate) fn read(source: &str, line: usize) -> Result<BlockProperties, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let active = target(&document, source, line)?;
    let mut properties = active.properties(source);
    if needs_pagination_wrapper(active.block) {
        properties.keep_together =
            pagination_wrapper_line(&document, source, active.block).is_some();
    }
    Ok(properties)
}

pub(crate) enum ExampleTextChange<'a> {
    Split { before: &'a str, after: &'a str },
    Prepend(&'a str),
    Append(&'a str),
}

pub(crate) fn edit_example_text(
    original: &str,
    range: LineRange,
    change: ExampleTextChange<'_>,
) -> Option<(String, usize)> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(original, &options);
    let location = target(&document, original, range.start).ok()?;
    let old = location.block;
    let Block::Simple(paragraph) = old else { return None };
    if old.declared_style() != Some("example")
        || SourceLocations::new(&document, original).range(paragraph.content().original())? != range
    {
        return None;
    }
    let start = location.body_start;
    let end = start
        + original[start..]
            .split_inclusive('\n')
            .take(range.line_count())
            .map(str::len)
            .sum::<usize>();
    let physical = &original[start..end];
    let (body, terminator) = if let Some(body) = physical.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = physical.strip_suffix('\n') {
        (body, "\n")
    } else {
        (physical, "")
    };
    let newline = if terminator == "\r\n" || (terminator.is_empty() && original.contains("\r\n")) {
        "\r\n"
    } else {
        "\n"
    };
    let spell = |text: &str| text.replace('\n', newline);
    let (before, after, focused) = match change {
        ExampleTextChange::Split { before, after } => {
            let last = body.rsplit('\n').next()?;
            let unpadded = last.trim_end_matches([' ', '\t']);
            (spell(before), format!("{}{padding}", spell(after), padding = &last[unpadded.len()..]), 1)
        }
        ExampleTextChange::Prepend(text) => (spell(text), body.to_owned(), 0),
        ExampleTextChange::Append(text) => (body.to_owned(), spell(text), 1),
    };
    let combined = format!("{before}{newline}{newline}{after}");
    let mut fence = "====".to_owned();
    while combined.lines().any(|line| line.trim_end() == fence) {
        fence.push('=');
    }
    let replacement = format!("{fence}{newline}{combined}{newline}{fence}");
    let edited = format!("{}{replacement}{terminator}{}", &original[..start], &original[end..]);
    let updated = asciidoc_html5::load_with(&edited, &options);
    let new = target(&updated, &edited, range.start).ok()?.block;
    let Block::CompoundDelimited(container) = new else { return None };
    if container.context_kind() != CompoundDelimitedContext::Example
        || new.id() != old.id()
        || new.roles() != old.roles()
        || new.options() != old.options()
    {
        return None;
    }
    let locations = SourceLocations::new(&updated, &edited);
    let mut children = new.child_blocks();
    let mut lines = [0; 2];
    for (line, wanted) in lines.iter_mut().zip([&before, &after]) {
        let Block::Simple(child) = children.next()? else { return None };
        *line = locations.range(child.content().original())?.start;
        if child.style() != SimpleBlockStyle::Paragraph
            || child.content().original().data().trim_end().lines().ne(wanted.trim_end().lines())
        {
            return None;
        }
    }
    children.next().is_none().then_some((edited, lines[focused]))
}

pub(crate) fn split_paragraph(
    original: &str,
    range: LineRange,
    before: &str,
    after: &str,
) -> Option<(String, usize)> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(original, &options);
    let location = target(&document, original, range.start).ok()?;
    let Block::Simple(paragraph) = location.block else { return None };
    if paragraph.style() != SimpleBlockStyle::Paragraph
        || SourceLocations::new(&document, original).range(paragraph.content().original())? != range
    {
        return None;
    }

    let start = location.body_start;
    let body = original[start..].split_inclusive('\n').take(range.line_count());
    let end = start + body.clone().map(str::len).sum::<usize>();
    let last = body.last()?;
    let line = last.trim_end_matches(['\r', '\n']);
    let ending = &last[line.len()..];
    let padding = &line[line.trim_end_matches([' ', '\t']).len()..];
    let newline = match ending {
        "" if original[..start].ends_with("\r\n") => "\r\n",
        "" => "\n",
        ending => ending,
    };
    let focus_line = range.start + before.lines().count() + 1;
    let before = before.replace('\n', newline);
    let after = format!("{}{padding}", after.replace('\n', newline));
    let edited = format!(
        "{}{before}{newline}{newline}{after}{ending}{}",
        &original[..start], &original[end..],
    );

    let updated = asciidoc_html5::load_with(&edited, &options);
    let left = target(&updated, &edited, range.start).ok()?.block;
    let right = target(&updated, &edited, focus_line).ok()?.block;
    let paragraph_matches = |block: &Block<'_>, expected: &str| {
        matches!(block, Block::Simple(text) if text.style() == SimpleBlockStyle::Paragraph
            && text.content().original().data().trim_end().lines().eq(expected.trim_end().lines()))
    };
    if !paragraph_matches(left, &before) || !paragraph_matches(right, &after)
        || left.id() != location.block.id() || left.roles() != location.block.roles()
        || left.options() != location.block.options() || right.id().is_some()
    {
        return None;
    }

    adjacent_blocks(&updated, left, right)
        .then_some((edited, focus_line))
}

pub(crate) fn join_paragraphs(original: &str, first: LineRange, second: LineRange) -> Option<String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(original, &options);
    let locations = SourceLocations::new(&document, original);
    let left = target(&document, original, first.start).ok()?;
    let right = target(&document, original, second.start).ok()?;
    let plain = |block: &Block<'_>, range| {
        matches!(block, Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph
            && locations.range(paragraph.content().original()) == Some(range))
    };
    if !plain(left.block, first) || !plain(right.block, second)
        || !adjacent_blocks(&document, left.block, right.block)
    {
        return None;
    }
    let end = left.body_start + original[left.body_start..].split_inclusive('\n')
        .take(first.line_count()).map(str::len).sum::<usize>();
    let gap = original.get(end..right.body_start)?;
    if gap.is_empty() || !gap.trim().is_empty() {
        return None;
    }
    // Keep the first authored terminator as a soft wrap. Both inline runs and
    // the rest of the file stay intact, including mixed line endings.
    let mut edited = original.to_owned();
    edited.replace_range(end..right.body_start, "");
    let updated = asciidoc_html5::load_with(&edited, &options);
    let merged = target(&updated, &edited, first.start).ok()?.block;
    let Block::Simple(merged_body) = merged else { return None };
    let range = LineRange { start: first.start, end: first.end + second.line_count() };
    (merged_body.style() == SimpleBlockStyle::Paragraph
        && SourceLocations::new(&updated, &edited).range(merged_body.content().original()) == Some(range)
        && document.descendant_blocks().count() == updated.descendant_blocks().count() + 1
        && merged.id() == left.block.id() && merged.roles() == left.block.roles())
        .then_some(edited)
}

fn adjacent_blocks<'a>(document: &'a Document<'a>, left: &Block<'a>, right: &Block<'a>) -> bool {
    let siblings = |mut blocks: asciidoc_parser::blocks::ChildBlocks<'_>| {
        blocks.find(|block| std::ptr::eq(*block, left))
            .is_some_and(|_| blocks.next().is_some_and(|block| std::ptr::eq(block, right)))
    };
    siblings(document.child_blocks()) || document.descendant_blocks().any(|parent| siblings(parent.child_blocks()))
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    requested: &BlockProperties,
) -> Result<PropertiesEdit, String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(source, &options);
    let chosen = target(&document, source, line)?;
    if !needs_pagination_wrapper(chosen.block) {
        return apply_mapped(source, requested, &options, &document, chosen);
    }
    let enclosed = pagination_wrapper_line(&document, source, chosen.block).is_some();
    let mut inner = requested.clone();
    // The converter requires an enclosing open block. An imported option on
    // a bare paragraph or list is incidental until the writer applies this setting.
    inner.keep_together =
        chosen.block.has_option("unbreakable") && (enclosed || !requested.keep_together);
    let edited = apply_mapped(source, &inner, &options, &document, chosen)?;
    if enclosed == requested.keep_together {
        return Ok(edited);
    }
    let focus = edited
        .focus_line
        .ok_or("This block could not be located for pagination.")?;
    let updated = asciidoc_html5::load_with(&edited.source, &options);
    let chosen = target(&updated, &edited.source, focus)?;
    let (source, focus) = if requested.keep_together {
        let locations = SourceLocations::new(&updated, &edited.source);
        let range = locations
            .range(chosen.block.span())
            .ok_or("This block could not be located for pagination.")?;
        group_for_pagination(&edited.source, range, focus)?
    } else {
        let line = pagination_wrapper_line(&updated, &edited.source, chosen.block)
            .ok_or("This pagination group changed. Reopen Block properties.")?;
        crate::container_styles::unwrap(&edited.source, line)?
    };
    Ok(PropertiesEdit {
        source,
        focus_line: Some(focus),
    })
}

fn apply_mapped(
    source: &str,
    requested: &BlockProperties,
    options: &asciidoc_html5::Options,
    document: &Document<'_>,
    chosen: Target<'_>,
) -> Result<PropertiesEdit, String> {
    let current = chosen.properties(source);
    if current.quote.is_some() != requested.quote.is_some()
        || current.code.is_some() != requested.code.is_some()
        || current.substitutions.is_some() != requested.substitutions.is_some()
        || current.verbatim_fit.is_some() != requested.verbatim_fit.is_some()
        || current.verbatim_layout.is_some() != requested.verbatim_layout.is_some()
        || current.disclosure.is_some() != requested.disclosure.is_some()
    {
        return Err(
            "The block type changed. Select the block again before editing its settings.".into(),
        );
    }
    let mut requested = BlockProperties {
        title: requested.title.trim().into(),
        anchor: requested.anchor.trim().into(),
        roles: requested
            .roles
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        alignment: requested.alignment.trim().into(),
        keep_together: requested.keep_together,
        disclosure: requested.disclosure,
        verbatim_fit: requested.verbatim_fit,
        verbatim_layout: requested
            .verbatim_layout
            .as_ref()
            .map(|layout| VerbatimLayout {
                tab_size: layout.tab_size.trim().into(),
                indent: layout.indent.trim().into(),
            }),
        substitutions: requested.substitutions.clone(),
        quote: requested.quote.as_ref().map(|quote| QuoteProperties {
            attribution: quote.attribution.trim().into(),
            citation: quote.citation.trim().into(),
        }),
        code: requested.code.as_ref().map(|code| CodeProperties {
            language: code.language.trim().into(),
            line_numbers: code.line_numbers,
            line_start: code.line_start.trim().into(),
            highlighted_lines: code.highlighted_lines.clone(),
        }),
    };
    if current == requested {
        return Ok(PropertiesEdit {
            source: source.into(),
            focus_line: Some(chosen.edit_line),
        });
    }

    let disclosure = current.disclosure.zip(requested.disclosure);
    let changes = Changes {
        title: current.title != requested.title,
        anchor: current.anchor != requested.anchor,
        roles: current.roles != requested.roles || current.alignment != requested.alignment,
        keep: (current.keep_together != requested.keep_together).then_some(requested.keep_together),
        collapsible: disclosure.and_then(|(current, requested)| {
            (current.enabled != requested.enabled).then_some(requested.enabled)
        }),
        expanded: disclosure.and_then(|(current, requested)| {
            (current.expanded != requested.expanded).then_some(requested.expanded)
        }),
        verbatim_fit: requested
            .verbatim_fit
            .filter(|value| current.verbatim_fit != Some(*value)),
        tab_size: current
            .verbatim_layout
            .as_ref()
            .zip(requested.verbatim_layout.as_ref())
            .is_some_and(|(current, requested)| current.tab_size != requested.tab_size),
        indent: current
            .verbatim_layout
            .as_ref()
            .zip(requested.verbatim_layout.as_ref())
            .is_some_and(|(current, requested)| current.indent != requested.indent),
        substitutions: current.substitutions != requested.substitutions,
        attribution: current
            .quote
            .as_ref()
            .zip(requested.quote.as_ref())
            .is_some_and(|(current, requested)| current.attribution != requested.attribution),
        citation: current
            .quote
            .as_ref()
            .zip(requested.quote.as_ref())
            .is_some_and(|(current, requested)| current.citation != requested.citation),
        language: current
            .code
            .as_ref()
            .zip(requested.code.as_ref())
            .is_some_and(|(current, requested)| current.language != requested.language),
        line_numbers: current.code.as_ref().zip(requested.code.as_ref()).and_then(
            |(current, requested)| {
                (current.line_numbers != requested.line_numbers).then_some(requested.line_numbers)
            },
        ),
        line_start: current
            .code
            .as_ref()
            .zip(requested.code.as_ref())
            .is_some_and(|(current, requested)| current.line_start != requested.line_start),
        highlighted_lines: current
            .code
            .as_ref()
            .zip(requested.code.as_ref())
            .is_some_and(|(current, requested)| {
                current.highlighted_lines != requested.highlighted_lines
            }),
    };
    if changes.title && requested.title.contains(['\r', '\n']) {
        return Err("Enter the block title on a single line.".into());
    }
    if changes.substitutions
        && requested.substitutions.iter().flatten().any(|step| {
            !valid_substitution(step)
                && !current
                    .substitutions
                    .iter()
                    .flatten()
                    .any(|current| current == step)
        })
    {
        return Err("Choose a supported text processing step.".into());
    }
    if changes.anchor && !requested.anchor.chars().all(valid_name_char) {
        return Err(
            "Use letters, numbers, periods, underscores, hyphens, or colons in the anchor.".into(),
        );
    }
    if changes.anchor
        && !requested.anchor.is_empty()
        && document.catalog().contains_id(&requested.anchor)
    {
        return Err(format!(
            "“{}” is already used elsewhere in this document.",
            requested.anchor
        ));
    }
    if changes.roles
        && (requested
            .roles
            .split_whitespace()
            .any(|role| role.chars().any(|ch| !valid_name_char(ch)) || alignment(role).is_some())
            || (!requested.alignment.is_empty()
                && alignment(&format!("text-{}", requested.alignment)).is_none()))
    {
        return Err(
            "Enter space-separated role names and choose the text alignment separately.".into(),
        );
    }
    if let Some(quote) = &requested.quote
        && (changes.attribution && quote.attribution.contains(['\n', '\r'])
            || changes.citation && quote.citation.contains(['\n', '\r']))
    {
        return Err("Enter the attribution and citation on a single line each.".into());
    }
    if let Some(code) = &requested.code
        && changes.language
        && !code
            .language
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '+' | '#' | '.'))
    {
        return Err("Enter a source language name such as rust, c++, or text.".into());
    }
    if let Some(code) = &requested.code
        && changes.line_start
        && !code.line_start.is_empty()
        && (!code.line_start.bytes().all(|byte| byte.is_ascii_digit())
            || code.line_start.parse::<u32>().is_err())
    {
        return Err(
            "Enter a nonnegative whole number, or clear the field for the template default.".into(),
        );
    }
    if let Some(code) = &mut requested.code
        && changes.highlighted_lines
    {
        code.highlighted_lines = normalize_highlighted_lines(&code.highlighted_lines)?;
    }
    if let Some(layout) = &requested.verbatim_layout {
        for (changed, value, name) in [
            (changes.tab_size, &layout.tab_size, "Tab width"),
            (changes.indent, &layout.indent, "Indent"),
        ] {
            if changed
                && !value.is_empty()
                && (!value.bytes().all(|byte| byte.is_ascii_digit())
                    || value.parse::<u32>().is_err())
            {
                return Err(format!(
                    "{name} must be a nonnegative whole number. Clear the field to restore the default."
                ));
            }
        }
    }

    let eol = if source[chosen.prefix_start..]
        .split_inclusive('\n')
        .next()
        .is_some_and(|text| text.ends_with("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    let credit = chosen
        .quoted_credit
        .as_ref()
        .filter(|_| changes.attribution || changes.citation);
    let metadata = rewrite_metadata(
        &source[chosen.prefix_start..chosen.body_start],
        eol,
        &requested,
        Changes {
            attribution: changes.attribution && credit.is_none(),
            citation: changes.citation && credit.is_none(),
            ..changes
        },
        chosen.block.declared_style().is_none(),
    )?;
    let body_line = chosen.start_line + metadata.lines().count();
    let mut edited = String::with_capacity(
        source.len() - (chosen.body_start - chosen.prefix_start) + metadata.len(),
    );
    edited.push_str(&source[..chosen.prefix_start]);
    edited.push_str(&metadata);
    if let Some(credit) = credit {
        let quote = requested.quote.as_ref().expect("shorthand quote fields");
        edited.push_str(&source[chosen.body_start..credit.start]);
        edited.push_str(&rewrite_quoted_credit(
            &source[credit.clone()],
            quote,
            changes,
        )?);
        edited.push_str(&source[credit.end..]);
    } else {
        edited.push_str(&source[chosen.body_start..]);
    }
    let reparsed = asciidoc_html5::load_with(&edited, options);
    let updated = target(&reparsed, &edited, body_line)?;
    if (changes.tab_size || changes.indent)
        && requested
            .verbatim_layout
            .as_ref()
            .is_some_and(|layout| !layout.tab_size.is_empty() || !layout.indent.is_empty())
        && !crate::verbatim_edit::supports_layout_projection(updated.block)
    {
        return Err(
            "This block's text processing or source ownership prevents an exact spacing preview."
                .into(),
        );
    }
    if updated.properties(&edited) != requested
        || updated.block.raw_context() != chosen.block.raw_context()
        || (updated.block.declared_style() != chosen.block.declared_style()
            && !(changes.language
                && chosen.block.declared_style().is_none()
                && updated.block.declared_style() == Some("source")))
        || retained_options(updated.block, changes) != retained_options(chosen.block, changes)
    {
        return Err("These settings would change other block properties or could not be represented safely.".into());
    }

    let old_blocks = document.descendant_blocks().map(|block| {
        (
            block.resolved_context(),
            if std::ptr::eq(block, chosen.block) {
                None
            } else {
                block.id()
            },
        )
    });
    let new_blocks = reparsed.descendant_blocks().map(|block| {
        (
            block.resolved_context(),
            if std::ptr::eq(block, updated.block) {
                None
            } else {
                block.id()
            },
        )
    });
    if !old_blocks.eq(new_blocks) {
        return Err(
            "This change would alter the structure or anchor of a neighboring block.".into(),
        );
    }
    let focus_line = updated.edit_line;
    if changes.anchor {
        if !current.anchor.is_empty() && !requested.anchor.is_empty() {
            edited = crate::bibliography_edit::rewrite_local_references(
                &edited,
                &reparsed,
                &current.anchor,
                &requested.anchor,
            )?;
        }
        let reparsed = asciidoc_html5::load_with(&edited, options);
        let before = asciidoc_html5::convert_document_with(document, options);
        let after = asciidoc_html5::convert_document_with(&reparsed, options);
        if let Some(id) = broken_target(document, &reparsed, &before, &after) {
            return Err(format!(
                "A link elsewhere in this document points to “{id}”. Update that link before changing its anchor."
            ));
        }
    }
    Ok(PropertiesEdit {
        source: edited,
        focus_line: Some(focus_line),
    })
}

struct Target<'a> {
    block: &'a Block<'a>,
    prefix_start: usize,
    body_start: usize,
    start_line: usize,
    edit_line: usize,
    quoted_credit: Option<Range<usize>>,
}

impl Target<'_> {
    fn properties(&self, source: &str) -> BlockProperties {
        let opening = source[self.body_start..].lines().next().unwrap_or_default();
        let mut properties = properties(self.block, opening);
        if let Some(credit) = &self.quoted_credit
            && let Some((_, author, citation)) = quoted_credit_parts(&source[credit.clone()])
        {
            properties.quote = Some(QuoteProperties {
                attribution: author.trim().into(),
                citation: citation.unwrap_or_default().trim().into(),
            });
        }
        properties
    }
}

fn target<'a>(
    document: &'a Document<'a>,
    source: &str,
    requested_line: usize,
) -> Result<Target<'a>, String> {
    let locations = SourceLocations::new(document, source);
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(index, _)| index + 1));
    let mut matching = document.descendant_blocks().filter_map(|block| {
        let span = block.span();
        if span.col() != 1 {
            return None;
        }
        let edit_span = match block {
            Block::Simple(paragraph) => Some(paragraph.content().original()),
            Block::RawDelimited(raw) => Some(raw.content().original()),
            Block::Quote(_)
            | Block::CompoundDelimited(_)
            | Block::List(_)
            | Block::Table(_)
            | Block::Media(_) => None,
            _ => return None,
        };
        let range = locations.range(span)?;
        let start = range.start;
        let prefix_start = *starts.get(start - 1)?;
        let title_line = block
            .title_source()
            .and_then(|title| locations.range(title))
            .map(|range| range.start);
        let mut body = start;
        while body <= range.end {
            let from = *starts.get(body - 1)?;
            let to = starts.get(body).copied().unwrap_or(source.len());
            let text = source.get(from..to)?.trim_end();
            if !(text.starts_with('[') && text.ends_with(']')
                || title_line == Some(body) && text.starts_with('.'))
            {
                break;
            }
            body += 1;
        }
        if body > range.end {
            return None;
        }
        let edit_line = edit_span
            .and_then(|span| locations.range(span))
            .map_or(body, |range| range.start);
        let body_start = *starts.get(body - 1)?;
        let quoted_credit = match block {
            Block::Quote(quote) if source[body_start..].starts_with('"') => quote
                .content()
                .and_then(|content| locations.range(content.original()))
                .filter(|inner| inner.end.checked_add(1) == Some(range.end))
                .and_then(|_| {
                    let start = *starts.get(range.end - 1)?;
                    let text = source[start..].lines().next()?;
                    quoted_credit_parts(text)?;
                    Some(start..start + text.len())
                }),
            _ => None,
        };
        (requested_line == edit_line || (start..=body).contains(&requested_line)).then_some(
            Target {
                block,
                prefix_start,
                body_start,
                start_line: start,
                edit_line,
                quoted_credit,
            },
        )
    });
    matching
        .next()
        .filter(|_| matching.next().is_none())
        .ok_or("This block does not have a writable property range in the current document.".into())
}

fn quoted_credit_parts(line: &str) -> Option<(&str, &str, Option<&str>)> {
    let rest = line.strip_prefix("--")?;
    let fields = rest.trim_start_matches([' ', '\t']);
    if fields.len() == rest.len() || fields.trim().is_empty() {
        return None;
    }
    let prefix = &line[..line.len() - fields.len()];
    Some(match fields.split_once(',') {
        Some((author, citation)) => (prefix, author, Some(citation)),
        None => (prefix, fields, None),
    })
}

fn rewrite_quoted_credit(
    line: &str,
    quote: &QuoteProperties,
    changes: Changes,
) -> Result<String, String> {
    if quote.attribution.is_empty() && quote.citation.is_empty() {
        return Err("Keep an attribution or citation on this quoted paragraph.".into());
    }
    if changes.attribution && quote.attribution.contains(',') {
        return Err("A comma separates the attribution and citation in this quote.".into());
    }
    let (prefix, author, citation) =
        quoted_credit_parts(line).ok_or("The quote credit line could not be located safely.")?;
    let replace = |original: &str, replacement: &str| {
        let start = original.len() - original.trim_start().len();
        let end = original.trim_end().len().max(start);
        format!("{}{replacement}{}", &original[..start], &original[end..])
    };
    let mut result = String::from(prefix);
    if changes.attribution {
        result.push_str(&replace(author, &quote.attribution));
    } else {
        result.push_str(author);
    }
    match (changes.citation, citation) {
        (false, Some(citation)) => {
            result.push(',');
            result.push_str(citation);
        }
        (true, Some(citation)) if !quote.citation.is_empty() => {
            result.push(',');
            result.push_str(&replace(citation, &quote.citation));
        }
        (true, None) if !quote.citation.is_empty() => {
            result.push_str(", ");
            result.push_str(&quote.citation);
        }
        _ => {}
    }
    Ok(result)
}

fn properties<'a>(block: &'a Block<'a>, opening: &str) -> BlockProperties {
    let roles = block.roles();
    let align = roles
        .iter()
        .find_map(|role| alignment(role))
        .unwrap_or_default();
    let title = block
        .title_source()
        .map(|title| title.data())
        .or_else(|| {
            block
                .attrlist()
                .and_then(|attrs| attrs.named_attribute("title"))
                .map(|attr| attr.value())
        })
        .unwrap_or_default();
    BlockProperties {
        title: title.trim().into(),
        anchor: block.id().unwrap_or_default().into(),
        roles: roles
            .into_iter()
            .filter(|role| alignment(role).is_none())
            .collect::<Vec<_>>()
            .join(" "),
        alignment: align.into(),
        keep_together: block.options().contains(&"unbreakable"),
        disclosure: (block.declared_style() == Some("example")
            || matches!(block, Block::CompoundDelimited(container)
                if container.context_kind() == CompoundDelimitedContext::Example))
        .then(|| DisclosureProperties {
            enabled: block.has_option("collapsible"),
            expanded: block.has_option("open"),
        }),
        verbatim_fit: crate::verbatim_edit::listing_content(block)
            .map(|_| block.has_option("autofit")),
        verbatim_layout: crate::verbatim_edit::supports_layout(block).then(|| {
            let setting = |name| {
                block
                    .attrlist()
                    .and_then(|attributes| attributes.named_attribute(name))
                    .map(|attribute| attribute.value().to_owned())
                    .unwrap_or_default()
            };
            VerbatimLayout {
                tab_size: setting("tabsize"),
                indent: setting("indent"),
            }
        }),
        substitutions: matches!(
            block.content_model(),
            ContentModel::Simple | ContentModel::Verbatim | ContentModel::Raw
        )
        .then(|| {
            block
                .attrlist()
                .and_then(|attrs| attrs.named_attribute("subs"))
                .map(|attribute| {
                    attribute
                        .value()
                        .split(',')
                        .map(str::trim)
                        .filter(|step| !step.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        }),
        quote: match block {
            Block::Quote(quote)
                if matches!(block.declared_style(), Some("quote" | "verse"))
                    || opening.trim_end().len() >= 4
                        && opening.trim_end().chars().all(|ch| ch == '_') =>
            {
                Some(QuoteProperties {
                    attribution: quote.attribution().unwrap_or_default().into(),
                    citation: quote.citetitle().unwrap_or_default().into(),
                })
            }
            _ => None,
        },
        code: if opening.starts_with("```") {
            None
        } else {
            let attrs = block.attrlist();
            let language = attrs.and_then(|attrs| {
                attrs
                    .named_or_positional_attribute("language", 2)
                    .or_else(|| attrs.named_attribute("lang"))
            });
            crate::verbatim_edit::is_source_block(block).then(|| CodeProperties {
                language: language.map(|lang| lang.value()).unwrap_or_default().into(),
                line_numbers: block.has_option("linenums")
                    || attrs
                        .and_then(|attrs| attrs.nth_attribute(3))
                        .is_some_and(|entry| !entry.value().is_empty()),
                line_start: attrs
                    .and_then(|attrs| attrs.named_attribute("start"))
                    .map(|attribute| attribute.value())
                    .unwrap_or_default()
                    .into(),
                highlighted_lines: attrs
                    .and_then(|attrs| attrs.named_attribute("highlight"))
                    .map(|attribute| attribute.value())
                    .unwrap_or_default()
                    .into(),
            })
        },
    }
}

fn alignment(role: &str) -> Option<&str> {
    let value = role.strip_prefix("text-")?;
    matches!(value, "left" | "center" | "right" | "justify").then_some(value)
}

fn valid_name_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':')
}

pub(crate) const SUBSTITUTION_STEPS: &[(&str, &str)] = &[
    ("normal", "Normal text processing"),
    ("verbatim", "Verbatim text processing"),
    ("none", "No processing"),
    ("specialchars", "Escape special characters"),
    ("quotes", "Inline formatting"),
    ("attributes", "Attribute references"),
    ("replacements", "Typographic replacements"),
    ("macros", "Inline macros"),
    ("post_replacements", "Hard line breaks"),
    ("callouts", "Code callouts"),
];

fn valid_substitution(step: &str) -> bool {
    let name = step
        .strip_prefix(['+', '-'])
        .or_else(|| step.strip_suffix('+'))
        .unwrap_or(step);
    SUBSTITUTION_STEPS
        .iter()
        .any(|&(candidate, _)| candidate == name)
        || name == "specialcharacters"
}

fn retained_options<'a>(block: &'a Block<'a>, changes: Changes) -> Vec<&'a str> {
    let mut options = block.options();
    options.retain(|option| !changes.removes_option(option));
    options.sort_unstable();
    options
}

#[derive(Clone, Copy)]
struct Changes {
    title: bool,
    anchor: bool,
    roles: bool,
    keep: Option<bool>,
    collapsible: Option<bool>,
    expanded: Option<bool>,
    verbatim_fit: Option<bool>,
    tab_size: bool,
    indent: bool,
    substitutions: bool,
    attribution: bool,
    citation: bool,
    language: bool,
    line_numbers: Option<bool>,
    line_start: bool,
    highlighted_lines: bool,
}

impl Changes {
    fn removes_option(self, option: &str) -> bool {
        match option {
            "unbreakable" => self.keep.is_some(),
            "breakable" => self.keep == Some(true),
            "collapsible" => self.collapsible.is_some(),
            "open" => self.expanded.is_some(),
            "autofit" => self.verbatim_fit.is_some(),
            "linenums" => self.line_numbers.is_some(),
            _ => false,
        }
    }
}

#[derive(Default)]
struct WrittenFields {
    attribution: bool,
    citation: bool,
    line_start: bool,
    highlighted_lines: bool,
    tab_size: bool,
    indent: bool,
}

fn rewrite_metadata(
    metadata: &str,
    eol: &str,
    props: &BlockProperties,
    changes: Changes,
    implicit_source: bool,
) -> Result<String, String> {
    let mut output = String::new();
    if changes.title && !props.title.is_empty() {
        output.push('.');
        output.push_str(&props.title);
        output.push_str(eol);
    }
    let mut wrote_anchor = false;
    let mut written = WrittenFields::default();
    for line in metadata.split_inclusive('\n') {
        let raw = line.trim_end_matches(['\r', '\n']);
        let newline = &line[raw.len()..];
        let text = raw.trim_end();
        if text.starts_with("[[") && text.ends_with("]]") {
            if !changes.anchor {
                output.push_str(line);
                continue;
            }
            let name_and_label = &text[2..text.len() - 2];
            if wrote_anchor || name_and_label.contains('{') {
                return Err(
                    "The existing anchor is indirect or ambiguous and cannot be changed here."
                        .into(),
                );
            }
            wrote_anchor = true;
            if !props.anchor.is_empty() {
                output.push_str("[[");
                output.push_str(&props.anchor);
                if let Some((_, label)) = name_and_label.split_once(',') {
                    output.push(',');
                    output.push_str(label);
                }
                output.push_str("]]");
                output.push_str(&raw[text.len()..]);
                output.push_str(newline);
            }
        } else if let Some(attrs) = text
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            let updated = rewrite_attributes(attrs, changes, props, &mut written)?;
            if updated.is_empty() && !attrs.is_empty() {
                continue;
            }
            output.push('[');
            output.push_str(&updated);
            output.push(']');
            output.push_str(&raw[text.len()..]);
            output.push_str(newline);
        } else if !changes.title || !text.starts_with('.') {
            output.push_str(line);
        }
    }
    if changes.anchor && !wrote_anchor && !props.anchor.is_empty() {
        output.push_str(&format!("[id=\"{}\"]{eol}", props.anchor));
    }
    if changes.roles {
        let mut roles = props.roles.clone();
        if !props.alignment.is_empty() {
            if !roles.is_empty() {
                roles.push(' ');
            }
            roles.push_str("text-");
            roles.push_str(&props.alignment);
        }
        if !roles.is_empty() {
            output.push_str(&format!("[role=\"{roles}\"]{eol}"));
        }
    }
    if changes.keep == Some(true) {
        output.push_str(&format!("[%unbreakable]{eol}"));
    }
    for (setting, option) in [(changes.collapsible, "collapsible"), (changes.expanded, "open")] {
        if setting == Some(true) {
            output.push_str(&format!("[%{option}]{eol}"));
        }
    }
    if changes.verbatim_fit == Some(true) {
        output.push_str(&format!("[%autofit]{eol}"));
    }
    if let Some(layout) = &props.verbatim_layout {
        let fields = [
            (
                changes.tab_size && !written.tab_size,
                "tabsize",
                &layout.tab_size,
            ),
            (changes.indent && !written.indent, "indent", &layout.indent),
        ]
        .into_iter()
        .filter(|(changed, _, value)| *changed && !value.is_empty())
        .map(|(_, name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>();
        if !fields.is_empty() {
            output.push_str(&format!("[{}]{eol}", fields.join(",")));
        }
    }
    if changes.substitutions
        && let Some(steps) = &props.substitutions
        && !steps.is_empty()
    {
        output.push_str(&format!(
            "[subs={}]{}",
            quoted_attribute(&steps.join(",")),
            eol
        ));
    }
    if let Some(quote) = &props.quote {
        for (changed, name, value) in [
            (
                changes.attribution && !written.attribution,
                "attribution",
                &quote.attribution,
            ),
            (
                changes.citation && !written.citation,
                "citetitle",
                &quote.citation,
            ),
        ] {
            if changed && !value.is_empty() {
                output.push_str(&format!("[{name}={}]{eol}", quoted_attribute(value)));
            }
        }
    }
    if let Some(code) = &props.code
        && changes.language
    {
        if !code.language.is_empty() {
            output.push_str(&format!("[,{}]{eol}", code.language));
        } else if implicit_source {
            output.push_str(&format!("[source]{eol}"));
        }
    }
    if changes.line_numbers == Some(true) {
        output.push_str(&format!("[%linenums]{eol}"));
    }
    if let Some(code) = &props.code
        && changes.line_start
        && !written.line_start
        && !code.line_start.is_empty()
    {
        output.push_str(&format!("[start={}]{eol}", code.line_start));
    }
    if let Some(code) = &props.code
        && changes.highlighted_lines
        && !written.highlighted_lines
        && !code.highlighted_lines.is_empty()
    {
        output.push_str(&format!(
            "[highlight={}]{eol}",
            quoted_attribute(&code.highlighted_lines)
        ));
    }
    Ok(output)
}

/// Keep commas in quoted values and preserve empty positional slots.
pub(crate) fn entries(attrs: &str) -> Result<Vec<&str>, String> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in attrs.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            } else if ch == '\\' {
                escaped = true;
            }
        } else if ch == ',' {
            fields.push(&attrs[start..index]);
            start = index + 1;
        } else if matches!(ch, '\'' | '"') {
            let prefix = attrs[start..index].trim();
            if prefix.is_empty() || prefix.ends_with('=') {
                quote = Some(ch);
            }
        }
    }
    if quote.is_some() {
        return Err("An existing attribute value has an ambiguous quotation mark.".into());
    }
    fields.push(&attrs[start..]);
    Ok(fields)
}

fn rewrite_attributes(
    attrs: &str,
    changes: Changes,
    props: &BlockProperties,
    written: &mut WrittenFields,
) -> Result<String, String> {
    let mut updated = Vec::new();
    let mut changed = false;
    let original = entries(attrs)?;
    let end = original.len();
    for (index, entry) in original.into_iter().enumerate() {
        let quoted = entry.trim_start().starts_with(['\'', '"']);
        let named = (!quoted).then(|| entry.split_once('=')).flatten();
        let quote_field = match (
            named.map(|(name, _)| name.trim()),
            index,
            props.quote.as_ref(),
        ) {
            (Some("attribution"), _, Some(quote)) | (None, 1, Some(quote))
                if changes.attribution =>
            {
                Some((&quote.attribution, &mut written.attribution))
            }
            (Some("citetitle"), _, Some(quote)) | (None, 2, Some(quote)) if changes.citation => {
                Some((&quote.citation, &mut written.citation))
            }
            _ => None,
        };
        let rewritten = if let Some((value, written)) = quote_field {
            let raw = named.map_or(entry, |(_, value)| value);
            let replacement = rewrite_quote_value(raw, value, written)?;
            if let Some((name, _)) = named
                && !replacement.is_empty()
            {
                format!("{name}={replacement}")
            } else {
                replacement
            }
        } else if let Some((name, value)) = named {
            match name.trim() {
                "id" if changes.anchor => clear_literal(entry)?,
                "title" if changes.title => String::new(),
                "subs" if changes.substitutions => clear_literal(entry)?,
                "role" if changes.roles => clear_literal(entry)?,
                "lang" | "language" if changes.language => clear_literal(entry)?,
                "tabsize" | "indent"
                    if (name.trim() == "tabsize" && changes.tab_size)
                        || (name.trim() == "indent" && changes.indent) =>
                {
                    let layout = props
                        .verbatim_layout
                        .as_ref()
                        .expect("verbatim layout settings");
                    let (requested, written) = if name.trim() == "tabsize" {
                        (&layout.tab_size, &mut written.tab_size)
                    } else {
                        (&layout.indent, &mut written.indent)
                    };
                    let replacement = rewrite_code_value(name, value, requested, written, "")?;
                    if replacement.is_empty() && index + 1 == end {
                        changed = true;
                        continue;
                    }
                    replacement
                }
                "start" | "highlight"
                    if (name.trim() == "start" && changes.line_start)
                        || (name.trim() == "highlight" && changes.highlighted_lines) =>
                {
                    let code = props.code.as_ref().expect("source line settings");
                    let (requested, written, default_quote) = if name.trim() == "start" {
                        (&code.line_start, &mut written.line_start, "")
                    } else {
                        (
                            &code.highlighted_lines,
                            &mut written.highlighted_lines,
                            "\"",
                        )
                    };
                    let replacement =
                        rewrite_code_value(name, value, requested, written, default_quote)?;
                    if replacement.is_empty() && index + 1 == end {
                        changed = true;
                        continue;
                    }
                    replacement
                }
                "opts" | "options"
                    if changes.keep.is_some()
                        || changes.collapsible.is_some()
                        || changes.expanded.is_some()
                        || changes.line_numbers.is_some()
                        || changes.verbatim_fit.is_some() =>
                {
                    rewrite_options(name, value, |option| changes.removes_option(option))?
                }
                _ => entry.into(),
            }
        } else if index == 0 && !quoted {
            rewrite_shorthand(entry, |mark, token| match mark {
                '#' => changes.anchor,
                '.' => changes.roles,
                _ => changes.removes_option(token),
            })?
        } else if (index == 1 && changes.language) || (index == 2 && changes.line_numbers.is_some())
        {
            clear_literal(entry)?
        } else {
            entry.into()
        };
        changed |= rewritten != entry;
        updated.push(rewritten);
    }
    if changed && updated.iter().all(|field| field.trim().is_empty()) {
        return Ok(String::new());
    }
    Ok(updated.join(","))
}

fn rewrite_code_value(
    name: &str,
    value: &str,
    requested: &str,
    written: &mut bool,
    default_quote: &str,
) -> Result<String, String> {
    clear_literal(value)?;
    if *written || requested.is_empty() {
        return Ok(String::new());
    }
    *written = true;
    let trimmed = value.trim();
    let first = value.len() - value.trim_start().len();
    let last = value.trim_end().len().max(first);
    let quote = ["\"", "'"]
        .into_iter()
        .find(|quote| trimmed.starts_with(quote) && trimmed.ends_with(quote))
        .unwrap_or(default_quote);
    Ok(format!(
        "{name}={}{quote}{requested}{quote}{}",
        &value[..first],
        &value[last..]
    ))
}

fn normalize_highlighted_lines(value: &str) -> Result<String, String> {
    if value.trim().is_empty() {
        return Ok(String::new());
    }
    let invalid = || "Enter line numbers or ascending ranges, such as 2, 4, 7–9.".to_owned();
    value
        .split([',', ';'])
        .map(|segment| {
            let segment = segment.trim();
            let parse = |text: &str| text.trim().parse::<u32>().map_err(|_| invalid());
            if let Some((first, last)) = segment
                .split_once('–')
                .or_else(|| segment.split_once('-'))
                .or_else(|| segment.split_once(".."))
            {
                let first = parse(first)?;
                let last = parse(last)?;
                if last < first {
                    return Err(invalid());
                }
                Ok(format!("{first}..{last}"))
            } else {
                Ok(parse(segment)?.to_string())
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join(","))
}

fn rewrite_quote_value(
    existing: &str,
    requested: &str,
    written: &mut bool,
) -> Result<String, String> {
    clear_literal(existing)?;
    if *written || requested.is_empty() {
        return Ok(String::new());
    }
    *written = true;
    let start = existing.len() - existing.trim_start().len();
    let end = existing.trim_end().len().max(start);
    Ok(format!(
        "{}{}{}",
        &existing[..start],
        quoted_attribute(requested),
        &existing[end..]
    ))
}

fn quoted_attribute(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\""))
}

fn clear_literal(entry: &str) -> Result<String, String> {
    if entry.contains('{') {
        return Err(
            "This property is supplied by a document attribute. Edit the attribute to change it."
                .into(),
        );
    }
    Ok(String::new())
}

#[derive(Clone, Copy)]
pub(crate) enum BlockMarker<'a> {
    Option(&'a str),
    Role(&'a str),
}

pub(crate) fn remove_marker_from_attributes(
    attrs: &str,
    marker: BlockMarker<'_>,
) -> Result<String, String> {
    let updated = entries(attrs)?
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            if entry.trim_start().starts_with(['\'', '"']) {
                return Ok(entry.into());
            }
            if let Some((name, value)) = entry.split_once('=') {
                match (name.trim(), marker) {
                    ("opts" | "options", BlockMarker::Option(option)) => {
                        return rewrite_options(name, value, |existing| existing == option);
                    }
                    ("role", BlockMarker::Role(role)) => {
                        return remove_named_role(name, value, role);
                    }
                    _ => (),
                }
            } else if index == 0 {
                return rewrite_shorthand(entry, |mark, token| match marker {
                    BlockMarker::Option(option) => mark == '%' && token == option,
                    BlockMarker::Role(role) => mark == '.' && token == role,
                });
            }
            Ok(entry.into())
        })
        .collect::<Result<Vec<String>, _>>()?;
    if updated.iter().all(|field| field.trim().is_empty()) {
        return Ok(String::new());
    }
    Ok(updated.join(","))
}

fn remove_named_role(name: &str, value: &str, role: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let (roles, quote) = if let Some(first @ ('\'' | '"')) = trimmed.chars().next() {
        (
            trimmed[1..]
                .strip_suffix(first)
                .ok_or("The existing roles have an ambiguous quotation mark.")?,
            &trimmed[..1],
        )
    } else {
        (trimmed, "")
    };
    if roles.contains('{') {
        return Err("The block roles are supplied by a document attribute. Edit the attribute to change them.".into());
    }
    let mut remaining = roles
        .split_ascii_whitespace()
        .filter(|item| *item != role)
        .peekable();
    if remaining.peek().is_none() {
        return Ok(String::new());
    }
    if !roles.split_ascii_whitespace().any(|item| item == role) {
        return Ok(format!("{name}={value}"));
    }
    let left = &value[..value.len() - value.trim_start().len()];
    let right = &value[value.trim_end().len()..];
    let remaining = remaining.collect::<Vec<_>>().join(" ");
    Ok(format!("{name}={left}{quote}{remaining}{quote}{right}"))
}

pub(crate) fn rewrite_shorthand(entry: &str, remove: impl Fn(char, &str) -> bool) -> Result<String, String> {
    let value = entry.trim();
    let marks: Vec<_> = value
        .char_indices()
        .filter(|(_, char)| matches!(char, '#' | '.' | '%'))
        .collect();
    let Some(&(first, _)) = marks.first() else {
        return Ok(entry.into());
    };
    let mut updated = String::from(&value[..first]);
    for (index, &(position, mark)) in marks.iter().enumerate() {
        let end = marks
            .get(index + 1)
            .map_or(value.len(), |&(index, _)| index);
        let token = &value[position + 1..end];
        if remove(mark, token) {
            clear_literal(token)?;
        } else {
            updated.push_str(&value[position..end]);
        }
    }
    Ok(format!(
        "{}{updated}{}",
        &entry[..entry.len() - entry.trim_start().len()],
        &entry[entry.trim_end().len()..]
    ))
}

fn rewrite_options(
    name: &str,
    value: &str,
    remove: impl Fn(&str) -> bool,
) -> Result<String, String> {
    let trimmed = value.trim();
    let (body, quote) = if let Some(first @ ('\'' | '"')) = trimmed.chars().next() {
        let body = trimmed
            .get(1..)
            .and_then(|tail| tail.strip_suffix(first))
            .ok_or("The existing block options have an ambiguous quotation mark.")?;
        (body, first.to_string())
    } else {
        (trimmed, String::new())
    };
    if body.contains('{') {
        return Err("The block options are supplied by a document attribute. Edit the attribute to change them.".into());
    }
    let options: Vec<_> = body
        .split(',')
        .filter(|option| !remove(option.trim()))
        .collect();
    if options.is_empty() {
        return Ok(String::new());
    }
    let left = &value[..value.len() - value.trim_start().len()];
    let right = &value[value.trim_end().len()..];
    Ok(format!(
        "{name}={left}{quote}{}{quote}{right}",
        options.join(",")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_one_example_paragraph_inside_the_original_disclosure() {
        let source = "= Guide\r\n\r\n[[more]]\r\n.More details\r\n[example%collapsible,role=pilot]\r\nBring a gauge. Inspect the *housing*.  \r\n\r\nKeep this paragraph.\r\n";
        let (edited, focus) = edit_example_text(source, LineRange::single(6), ExampleTextChange::Split {
            before: "Bring a gauge.", after: "Inspect the *housing*.",
        }).unwrap();
        assert_eq!(edited, source.replace("Bring a gauge. Inspect the *housing*.  \r\n", "====\r\nBring a gauge.\r\n\r\nInspect the *housing*.  \r\n====\r\n"));
        assert_eq!(focus, 9);
    }

    #[test]
    fn appends_a_paragraph_without_rewriting_the_original_example_text() {
        let original = "= Guide\r\n\r\n[example%collapsible]\r\nBring a gauge. +\nMeasure the pump. \t\r\n\r\nKeep this paragraph.\r\n";
        let range = LineRange { start: 4, end: 5 };
        let (edited, focus) = edit_example_text(original, range, ExampleTextChange::Append("Inspect the housing.")).unwrap();
        assert_eq!(edited, original.replace(
            "Bring a gauge. +\nMeasure the pump. \t\r\n",
            "====\r\nBring a gauge. +\nMeasure the pump. \t\r\n\r\nInspect the housing.\r\n====\r\n",
        ));
        assert_eq!(focus, 8);
    }

    #[test]
    fn prepends_a_paragraph_without_rewriting_the_original_example_text() {
        let original = "= Guide\r\n\r\n[example%collapsible]\r\nBring a gauge. +\nMeasure the pump. \t\r\n\r\nKeep this paragraph.\r\n";
        let range = LineRange { start: 4, end: 5 };
        let (edited, focus) = edit_example_text(original, range, ExampleTextChange::Prepend("Inspect the housing.")).unwrap();
        assert_eq!(edited, original.replace(
            "Bring a gauge. +\nMeasure the pump. \t\r\n",
            "====\r\nInspect the housing.\r\n\r\nBring a gauge. +\nMeasure the pump. \t\r\n====\r\n",
        ));
        assert_eq!(focus, 5);
    }

    #[test]
    fn splits_formatted_paragraphs_and_preserves_surrounding_source() {
        let original = "= Guide\r\n\r\n[#inspect]\r\nRead the _pressure settings_ and record it. \t\r\n\nKeep this paragraph.\n";
        let (edited, focus) = split_paragraph(
            original, LineRange::single(4), "Read the _pressure_", "_settings_ and record it.",
        ).unwrap();
        assert_eq!(edited, original.replace(
            "Read the _pressure settings_ and record it. \t\r\n",
            "Read the _pressure_\r\n\r\n_settings_ and record it. \t\r\n",
        ));
        assert_eq!(focus, 6);
        assert!(split_paragraph(original, LineRange::single(4), "Read the _pressure_", "* accidental list").is_none());
    }

    #[test]
    fn joins_paragraphs_without_discarding_markup_or_block_metadata() {
        let original = "= Guide\r\n\r\nRead the *gauge*.\n  \r\nRecord the `reading`.  \r\n\r\n[#protected]\r\nKeep this destination.\r\n";
        let edited = join_paragraphs(original, LineRange::single(3), LineRange::single(5)).unwrap();
        assert_eq!(edited, original.replace(".\n  \r\nRecord", ".\nRecord"));
        assert!(join_paragraphs(original, LineRange::single(5), LineRange::single(8)).is_none());
    }

    #[test]
    fn edits_native_disclosure_options_without_rewriting_compound_content() {
        let source = "= Guide\r\n\r\n[[more]]\r\n.More details\r\n[.small,options=\"collapsible,keep\",custom='a,b']\r\n====\r\nRead the *gauge*.  \r\n\r\n* First item\r\n====\r\n\r\nKeep this paragraph.\r\n";
        let mut settings = read(source, 6).unwrap();
        assert_eq!(settings.disclosure, Some(DisclosureProperties { enabled: true, expanded: false }));
        settings.disclosure.as_mut().unwrap().expanded = true;
        let expanded = apply(source, 6, &settings).unwrap();
        assert_eq!(expanded.source, source.replacen("\r\n====", "\r\n[%open]\r\n====", 1));
        settings.disclosure = Some(DisclosureProperties::default());
        let normal = apply(&expanded.source, expanded.focus_line.unwrap(), &settings).unwrap();
        assert_eq!(normal.source, source.replace("collapsible,keep", "keep"));
    }

    #[test]
    fn sets_and_resets_whitespace_layout_for_delimited_verbatim_kinds() {
        for (marker, fence) in [
            ("source,text", "----"),
            ("listing", "----"),
            ("literal", "...."),
        ] {
            let source = format!(
                "[{marker},role=detail]\r\n{fence}\r\n\tAlpha\tEnd  \r\n  Beta\tTail\r\n{fence}\r\n\r\nNext.\r\n"
            );
            let mut props = read(&source, 1).unwrap();
            let layout = props.verbatim_layout.as_mut().unwrap();
            layout.tab_size = "6".into();
            layout.indent = "3".into();
            let edited = apply(&source, 1, &props).unwrap();
            assert_eq!(
                edited.source,
                source.replacen("\r\n", "\r\n[tabsize=6,indent=3]\r\n", 1)
            );
            let line = edited.focus_line.unwrap();
            let mut reset = read(&edited.source, line).unwrap();
            reset.verbatim_layout = Some(VerbatimLayout::default());
            assert_eq!(apply(&edited.source, line, &reset).unwrap().source, source);
            reset.verbatim_layout.as_mut().unwrap().indent = "-1".into();
            assert!(apply(&source, 1, &reset).is_err());
        }
    }

    #[test]
    fn edits_shorthand_credit_without_changing_the_quote_or_existing_spacing() {
        let source = "= Notes\r\n\r\nKeep this.\r\n\r\n\"The *gauge* stayed steady,\r\nand the cycle ended normally.\"\r\n--  Ada Vale ,   Workshop notes, volume 2\r\n\r\nKeep that.\r\n";
        let mut properties = read(source, 5).unwrap();
        let quote = properties.quote.as_mut().unwrap();
        assert_eq!(quote.attribution, "Ada Vale");
        assert_eq!(quote.citation, "Workshop notes, volume 2");
        quote.attribution = "Maya Vale".into();
        let result = apply(source, 5, &properties).unwrap().source;
        assert_eq!(result, source.replace("Ada Vale", "Maya Vale"));
        properties.quote.as_mut().unwrap().citation = "A different citation, page 6".into();
        assert_eq!(
            apply(&result, 5, &properties).unwrap().source,
            result.replace("Workshop notes, volume 2", "A different citation, page 6")
        );
    }

    #[test]
    fn adds_or_removes_the_optional_citation_without_converting_the_quote() {
        let source = "\"Quoted text.\"\n--\tAda Vale\n";
        let mut properties = read(source, 1).unwrap();
        properties.quote.as_mut().unwrap().citation = "Workshop notes".into();
        let result = apply(source, 1, &properties).unwrap().source;
        assert_eq!(result, "\"Quoted text.\"\n--\tAda Vale, Workshop notes\n");
        properties.quote.as_mut().unwrap().citation.clear();
        assert_eq!(apply(&result, 1, &properties).unwrap().source, source);
        properties.quote.as_mut().unwrap().attribution.clear();
        assert!(apply(source, 1, &properties).is_err());
    }

    #[test]
    fn changes_processing_steps_without_rewriting_text_or_other_attributes() {
        let source = "= Guide\r\n:part: gauge\r\n\r\n[.legacy, custom=kept]\r\nUse *bold* with {part}.\r\n\r\nLater.\r\n";
        let mut properties = read(source, 5).unwrap();
        properties.substitutions = Some(vec!["-quotes".into()]);
        let edited = apply(source, 5, &properties).unwrap();
        assert_eq!(
            edited.source,
            source.replace("Use *bold*", "[subs=\"-quotes\"]\r\nUse *bold*")
        );
        let html = asciidoc_html5::convert_with(&edited.source, &preview_options());
        assert!(html.contains("Use *bold* with gauge."), "{html}");
        let line = edited.focus_line.unwrap();
        assert_eq!(read(&edited.source, line).unwrap(), properties);
        properties.substitutions = Some(Vec::new());
        assert_eq!(
            apply(&edited.source, line, &properties).unwrap().source,
            source
        );
    }

    #[test]
    fn adds_properties_and_preserves_every_byte_of_neighboring_blocks() {
        let source =
            "= Guide\r\n\r\nBefore.  \r\n\r\n[.callout]\r\nThe target.   \r\n\r\nAfter.\r\n";
        let mut properties = read(source, 6).unwrap();
        properties.title = "Summary".into();
        properties.anchor = "target.id".into();
        properties.alignment = "right".into();
        properties.keep_together = true;
        let edited = apply(source, 6, &properties).unwrap();
        assert!(
            edited
                .source
                .starts_with("= Guide\r\n\r\nBefore.  \r\n\r\n")
        );
        assert!(
            edited
                .source
                .ends_with("The target.   \r\n--\r\n\r\nAfter.\r\n")
        );
        assert_eq!(
            read(&edited.source, edited.focus_line.unwrap()).unwrap(),
            properties
        );
        let html = asciidoc_html5::convert_with(&edited.source, &crate::render::preview_options());
        assert!(html.contains(r#"id="target.id""#), "{html}");
        assert!(html.contains("text-right"), "{html}");
    }

    #[test]
    fn groups_a_whole_list_for_print_and_resets_to_the_original_bytes() {
        let source = "= Guide\r\n\r\nFirst.\r\n\r\n* One\r\n* Two\r\n";
        let mut settings = read(source, 5).unwrap();
        assert!(!settings.keep_together);
        settings.keep_together = true;
        let grouped = apply(source, 5, &settings).unwrap();
        assert_eq!(
            grouped.source,
            source.replace(
                "* One\r\n* Two\r\n",
                "[%unbreakable]\r\n--\r\n* One\r\n* Two\r\n--\r\n"
            )
        );
        let line = grouped.focus_line.unwrap();
        assert!(read(&grouped.source, line).unwrap().keep_together);
        settings.keep_together = false;
        assert_eq!(
            apply(&grouped.source, line, &settings).unwrap().source,
            source
        );
    }

    #[test]
    fn changes_quote_alignment_without_losing_shorthand_attributes_or_attribution() {
        let source = "= Guide\n\n[quote#river.legacy%custom, Ada, \"A story\", local=enabled]\n____\nFollow the river.\n____\n";
        let mut properties = read(source, 4).unwrap();
        assert_eq!(properties.anchor, "river");
        assert_eq!(properties.roles, "legacy");
        properties.alignment = "center".into();
        let edited = apply(source, 4, &properties).unwrap();
        assert!(
            edited
                .source
                .contains("[quote#river%custom, Ada, \"A story\", local=enabled]")
        );
        assert_eq!(
            read(&edited.source, edited.focus_line.unwrap()).unwrap(),
            properties
        );
    }

    #[test]
    fn edits_quote_attribution_and_citation_without_rewriting_the_excerpt() {
        let source = "Earlier.\r\n\r\n[quote#river.legacy%custom, Ada, \"A story\", local=enabled]\r\n____\r\nFollow the river.  \r\n\r\nThen turn east.\r\n____\r\n\r\nLater.\r\n";
        let mut properties = read(source, 3).unwrap();
        let quote = properties.quote.as_mut().unwrap();
        assert_eq!(quote.attribution, "Ada");
        assert_eq!(quote.citation, "A story");
        quote.attribution = "Lovis, the navigator".into();
        quote.citation = "Guide to rivers, p. 27".into();
        let edited = apply(source, 3, &properties).unwrap();
        assert!(edited.source.starts_with("Earlier.\r\n\r\n"));
        assert!(edited.source.contains("quote#river.legacy%custom"));
        assert!(edited.source.contains("local=enabled"));
        assert!(edited.source.ends_with(
            "____\r\nFollow the river.  \r\n\r\nThen turn east.\r\n____\r\n\r\nLater.\r\n"
        ));
        assert_eq!(
            read(&edited.source, edited.focus_line.unwrap()).unwrap(),
            properties
        );
        let html = asciidoc_html5::convert_with(&edited.source, &preview_options());
        assert!(html.contains("Lovis, the navigator"));
        assert!(html.contains("Guide to rivers, p. 27"));
    }

    #[test]
    fn separately_clears_a_verse_citation_without_replacing_its_speaker() {
        let source = "[verse, attribution=\"River poet\", citetitle=\"Collected work\", local=enabled]\n____\nTwo lines\nWhatever befalls\n____\n";
        let mut properties = read(source, 1).unwrap();
        let quote = properties.quote.as_mut().unwrap();
        quote.citation.clear();
        let edited = apply(source, 1, &properties).unwrap();
        assert!(edited.source.contains("attribution=\"River poet\""));
        assert!(
            edited
                .source
                .ends_with("____\nTwo lines\nWhatever befalls\n____\n")
        );
        assert_eq!(
            read(&edited.source, edited.focus_line.unwrap()).unwrap(),
            properties
        );
    }

    #[test]
    fn adds_a_citation_with_quotes_to_an_unattributed_delimited_quote() {
        let source = "____\nA quotation.\n____\n";
        let mut properties = read(source, 1).unwrap();
        properties.quote.as_mut().unwrap().citation = "A \"river\" guide".into();
        let edited = apply(source, 1, &properties).unwrap();
        assert!(edited.source.ends_with(source));
        assert_eq!(read(&edited.source, 1).unwrap(), properties);
    }

    #[test]
    fn clears_a_quoted_positional_attribution_containing_equals() {
        let source = "[quote,\"The A = B author\",Manual]\nA quote.\n";
        let mut properties = read(source, 2).unwrap();
        properties.quote.as_mut().unwrap().attribution.clear();
        let edited = apply(source, 2, &properties).unwrap();
        assert_eq!(edited.source, "[quote,,Manual]\nA quote.\n");
        assert_eq!(read(&edited.source, 2).unwrap(), properties);
    }

    #[test]
    fn changes_source_language_and_removes_only_line_numbering() {
        let source = ":source-highlighter: prettify\n\n[source%linenums,rust,linenums,opts=\"unbreakable,linenums,custom\",start=9,local=enabled]\n----\nfn main() {}\n----\n\nKeep this.\n";
        let mut properties = read(source, 5).unwrap();
        let code = properties.code.as_mut().unwrap();
        assert_eq!(code.language, "rust");
        assert!(code.line_numbers);
        code.language = "python".into();
        code.line_numbers = false;
        let edited = apply(source, 5, &properties).unwrap();
        assert!(
            edited
                .source
                .contains("opts=\"unbreakable,custom\",start=9,local=enabled")
        );
        assert!(
            edited
                .source
                .ends_with("----\nfn main() {}\n----\n\nKeep this.\n")
        );
        assert_eq!(
            read(&edited.source, edited.focus_line.unwrap()).unwrap(),
            properties
        );
        let html = asciidoc_html5::convert_with(&edited.source, &preview_options());
        assert!(html.contains("data-lang=\"python\""));
        assert!(!html.contains("linenums"));
    }

    #[test]
    fn enables_line_numbers_without_touching_body_or_existing_named_language() {
        let source = ":source-highlighter: prettify\n\n[source,language=rust,highlight=\" 10-12 \",start=10]\n----\nfn main() {}\n----\n";
        let mut properties = read(source, 5).unwrap();
        properties.code.as_mut().unwrap().line_numbers = true;
        let edited = apply(source, 5, &properties).unwrap();
        assert!(
            edited
                .source
                .contains("[source,language=rust,highlight=\" 10-12 \",start=10]")
        );
        assert!(edited.source.ends_with("----\nfn main() {}\n----\n"));
        let html = asciidoc_html5::convert_with(
            &edited.source,
            &preview_options().attribute("source-highlighter", "prettify"),
        );
        assert!(html.contains("linenums:10"), "{html}");
    }

    #[test]
    fn clears_only_autofit_from_a_verbatim_blocks_options() {
        let source = "[source%autofit,plain,opts=\"autofit,custom\"]\r\n----\r\n  display status  \r\n----\r\n";
        let mut properties = read(source, 3).unwrap();
        assert_eq!(properties.verbatim_fit, Some(true));
        properties.verbatim_fit = Some(false);
        let edited = apply(source, 3, &properties).unwrap();
        assert_eq!(
            edited.source,
            "[source,plain,opts=\"custom\"]\r\n----\r\n  display status  \r\n----\r\n"
        );
        assert_eq!(read(&edited.source, 3).unwrap(), properties);
    }

    #[test]
    fn clearing_shorthand_language_keeps_the_block_as_source() {
        let source = "[,ruby,linenums]\n----\nputs 'ok'\n----\n";
        let mut properties = read(source, 3).unwrap();
        properties.code.as_mut().unwrap().language.clear();
        let edited = apply(source, 3, &properties).unwrap();
        assert!(edited.source.ends_with("----\nputs 'ok'\n----\n"));
        assert_eq!(
            read(&edited.source, edited.focus_line.unwrap()).unwrap(),
            properties
        );
    }

    #[test]
    fn removes_only_the_requested_page_flow_option_from_a_listing() {
        let source = "= Guide\n\n[source,rust,opts=\"linenums,unbreakable\", local=enabled]\n----\nfn main() {}\n----\n";
        let mut properties = read(source, 5).unwrap();
        assert!(properties.keep_together);
        properties.keep_together = false;
        let edited = apply(source, 5, &properties).unwrap();
        assert_eq!(
            edited.source,
            "= Guide\n\n[source,rust,opts=\"linenums\", local=enabled]\n----\nfn main() {}\n----\n"
        );
        assert!(!read(&edited.source, 5).unwrap().keep_together);
    }

    #[test]
    fn protects_references_when_the_writer_changes_an_anchor() {
        let source =
            "= Guide\n\nSee <<target>>.\n\n[[target,Custom reference text]]\nTarget text.\n";
        let mut properties = read(source, 6).unwrap();
        properties.anchor = "replacement".into();
        let renamed = apply(source, 6, &properties).unwrap();
        assert_eq!(renamed.source, source.replace("target", "replacement"));
        properties.anchor.clear();
        let error = apply(source, 6, &properties).err().unwrap();
        assert!(error.contains("target"), "{error}");
    }

    #[test]
    fn edits_table_and_list_wrappers_without_losing_columns_or_item_structure() {
        let source = "= Guide\n\n[cols=\"1,2\",options=\"header\"]\n|===\n|One |Two\n|A |B\n|===\n\n[.small-list]\n* Parent\n** Child\n* Last\n";
        let mut table = read(source, 3).unwrap();
        table.title = "Summary".into();
        table.anchor = "results".into();
        let edited = apply(source, 3, &table).unwrap();
        assert!(edited.source.contains(
            "[cols=\"1,2\",options=\"header\"]\n[id=\"results\"]\n|===\n|One |Two\n|A |B"
        ));
        let list_line = edited
            .source
            .lines()
            .position(|line| line == "* Parent")
            .unwrap()
            + 1;
        let mut list = read(&edited.source, list_line).unwrap();
        list.roles = "small-list additional".into();
        let edited = apply(&edited.source, list_line, &list).unwrap();
        assert!(
            edited
                .source
                .ends_with("[role=\"small-list additional\"]\n* Parent\n** Child\n* Last\n")
        );
    }

    #[test]
    fn replaces_a_named_title_without_altering_other_attribute_slots() {
        let source =
            "= Guide\n\n[role=notice,title=\"Named title, more\",custom=\"a,b\"]\nTarget text.\n";
        let mut properties = read(source, 4).unwrap();
        assert_eq!(properties.title, "Named title, more");
        properties.title = "New title".into();
        let edited = apply(source, 4, &properties).unwrap();
        assert_eq!(
            edited.source,
            "= Guide\n\n.New title\n[role=notice,,custom=\"a,b\"]\nTarget text.\n"
        );
    }
}
