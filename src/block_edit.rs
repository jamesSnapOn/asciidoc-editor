//! Source-backed structural block edits.

use std::{collections::HashMap, ops::Range};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, BreakType, FindBlocks, IsBlock, ListType, MediaType, SimpleBlockStyle},
    strings::CowStr,
    warnings::WarningType,
};

use crate::{
    render::{SourceLocations, preview_options},
    section_edit::{broken_target, broken_targets, redirect_local_references, rendered_ids},
    source::LineRange,
};

pub(crate) struct BlockDeletion {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
    pub(crate) label: &'static str,
}

pub(crate) struct BlockDeletionPreview {
    pub(crate) edit: BlockDeletion,
    pub(crate) title: String,
    pub(crate) incoming: Vec<String>,
    pub(crate) surviving_targets: Vec<String>,
    removed_lines: Range<usize>,
}

#[derive(Clone, Copy)]
pub(crate) enum BlockDirection {
    Up,
    Down,
}

pub(crate) fn delete_block(source: &str, line: usize) -> Result<BlockDeletion, String> {
    let deletion = preview_delete_block(source, line)?;
    if let Some(id) = deletion.incoming.first() {
        return Err(format!(
            "Deleting this block would break a link to “{id}”. Update the link first."
        ));
    }
    Ok(deletion.edit)
}

pub(crate) fn preview_delete_block(
    source: &str,
    line: usize,
) -> Result<BlockDeletionPreview, String> {
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let (block, label, edited, removed_lines, focus_start, nested_focus) =
        match find_delete_target(&before, &locations, &lines, line) {
            Ok((selected, connector)) => {
                if selected.next.is_some_and(is_callout_list) {
                    return Err("Remove the associated callouts before deleting this block.".into());
                }
                let range = if connector.is_none() {
                    crate::conditional_edit::with_enclosing_condition(source, selected.range)
                } else {
                    selected.range
                };
                let start = connector.unwrap_or(range.start - 1);
                let mut end = range.end;
                if connector.is_none() && lines.get(end).is_some_and(|line| line.trim().is_empty())
                {
                    end += 1;
                }
                let edited = lines[..start]
                    .iter()
                    .chain(&lines[end..])
                    .copied()
                    .collect();
                (
                    selected.block,
                    selected.label,
                    edited,
                    start + 1..end + 1,
                    range.start,
                    None,
                )
            }
            Err(error) => {
                let nested = crate::table_structure::delete_cell_block_by_line(&before, source, line)
                    .ok_or(error)?;
                (
                    nested.block,
                    label(nested.block).ok_or("Unknown cell block.")?,
                    nested.source,
                    nested.removed.start..nested.removed.end + 1,
                    nested.removed.start,
                    Some(nested.focus_line),
                )
            }
        };
    reject_attributes(block)?;
    let after = asciidoc_html5::load_with(&edited, &options);
    if nested_focus.is_some() {
        validate_nested_table_deletion(&before, &after, source, &edited, &removed_lines)?;
    } else {
        validate_structure(&before, &after, Change::Delete(&[block]))?;
    }

    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    let incoming: Vec<_> = broken_targets(&before, &after, &original_html, &edited_html)
        .into_iter()
        .map(str::to_owned)
        .collect();

    let remaining_locations = SourceLocations::new(&after, &edited);
    let focus_line = nested_focus.or_else(|| {
        after
            .descendant_blocks()
            .filter_map(|block| focusable_line(block, &remaining_locations))
            .min_by_key(|&line| (line < focus_start, line.abs_diff(focus_start)))
    });
    let surviving_targets = if incoming.is_empty() {
        Vec::new()
    } else {
        remaining_destinations(&after, &remaining_locations, &edited_html)
    };
    let title = block
        .title_source()
        .map(|title| title.data())
        .filter(|title| !title.trim().is_empty())
        .or_else(|| block.id())
        .unwrap_or(label)
        .to_owned();
    Ok(BlockDeletionPreview {
        edit: BlockDeletion {
            source: edited,
            focus_line,
            label,
        },
        title,
        incoming,
        surviving_targets,
        removed_lines,
    })
}

fn validate_nested_table_deletion(
    before: &Document<'_>,
    after: &Document<'_>,
    original: &str,
    edited: &str,
    removed_lines: &Range<usize>,
) -> Result<(), String> {
    const UNMAPPED: &str = "The enclosing table could not be located safely after deletion.";
    let before_locations = SourceLocations::new(before, original);
    let mut containers = before.descendant_blocks().filter_map(|block| {
        let Block::Table(_) = block else {
            return None;
        };
        let lines = block_range(block, &before_locations)?;
        (lines.start < removed_lines.start && lines.end >= removed_lines.end)
            .then_some((block, lines))
    });
    let (container, lines) = containers.next().ok_or(UNMAPPED)?;
    if containers.next().is_some() {
        return Err(UNMAPPED.into());
    }
    let lost = original.lines().count() - edited.lines().count();
    let after_locations = SourceLocations::new(after, edited);
    let mut replacements = after.descendant_blocks().filter(|block| {
        matches!(block, Block::Table(_))
            && block_range(block, &after_locations)
                .is_some_and(|range| range.start == lines.start && range.end + lost == lines.end)
    });
    let replacement = replacements.next().ok_or(UNMAPPED)?;
    if replacements.next().is_some() {
        return Err(UNMAPPED.into());
    }
    // The cell planner checked the changed table's layout and surviving
    // blocks. Keep the enclosing block and every other document shape.
    validate_replacement_structure(
        before,
        after,
        Change::EditNestedTable(container),
        Some(Change::EditNestedTable(replacement)),
    )
}

pub(crate) fn retarget_and_delete_block(
    source: &str,
    line: usize,
    target: &str,
) -> Result<BlockDeletion, String> {
    let deletion = preview_delete_block(source, line)?;
    if !deletion.surviving_targets.iter().any(|id| id == target) {
        return Err("Choose a link destination that will remain in the document.".into());
    }
    let document = asciidoc_html5::load_with(source, &preview_options());
    let redirected = redirect_local_references(
        &document,
        source,
        &deletion.removed_lines,
        &deletion.incoming,
        target,
    )?;
    delete_block(&redirected, line)
}

pub(crate) struct IncludedParagraphDeletion {
    pub(crate) source: String,
    pub(crate) removed: Range<usize>,
}

pub(crate) fn delete_included_paragraph(
    source: &str,
    paragraph: LineRange,
) -> Result<IncludedParagraphDeletion, String> {
    const BOUNDARY: &str = "This paragraph could not be separated from nearby included content.";
    let options = preview_options();
    let normalized = source.replace("\r\n", "\n");
    let before = asciidoc_html5::load_with(&normalized, &options);
    let locations = SourceLocations::new(&before, source);
    let target = direct_included_paragraph(&before, &locations, paragraph.start).ok_or(BOUNDARY)?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    if paragraph.end < paragraph.start {
        return Err(BOUNDARY.into());
    }
    let trailing = lines.get(paragraph.end..target.range.end).ok_or(BOUNDARY)?;
    if !trailing
        .iter()
        .all(|line| crate::comment_edit::include_marker(line) || line_comment(line))
    {
        return Err(BOUNDARY.into());
    }
    let first = target.range.start - 1;
    let after = paragraph.end
        + usize::from(
            lines
                .get(paragraph.end)
                .is_some_and(|line| line.trim().is_empty()),
        );
    if lines[first..after]
        .iter()
        .any(|line| crate::comment_edit::include_marker(line))
    {
        return Err("The paragraph contains an include tag that would also be removed.".into());
    }
    reject_attributes(target.block)?;
    let edited: String = lines[..first]
        .iter()
        .chain(&lines[after..])
        .copied()
        .collect();
    let normalized = edited.replace("\r\n", "\n");
    let updated = asciidoc_html5::load_with(&normalized, &options);
    let updated_locations = SourceLocations::new(&updated, &edited);
    // The parser can expose a preserved line comment as an empty paragraph
    // after its preceding text is deleted, while the publisher emits no block.
    let inert: Vec<_> = updated
        .descendant_blocks()
        .filter(|block| {
            matches!(block, Block::Simple(simple) if simple.style() == SimpleBlockStyle::Paragraph
                && simple.content().rendered_html().trim().is_empty())
                && block_range(block, &updated_locations)
                    .is_some_and(|range| range.start > first && range.end <= first + trailing.len())
        })
        .collect();
    let removed = [target.block];
    let change = Change::Delete(&removed);
    validate_replacement_structure(&before, &updated, change, Some(Change::Delete(&inert)))?;
    validate_links(&before, &updated, &options, change)?;
    Ok(IncludedParagraphDeletion {
        source: edited,
        removed: first + 1..after + 1,
    })
}

pub(crate) fn insert_after_included_paragraph(
    source: &str,
    paragraph: LineRange,
    text: &str,
) -> Result<String, String> {
    const BOUNDARY: &str = "Choose a complete paragraph in the body of this included file.";
    const BODY: &str = "Choose one standalone body block for this position.";
    let text = text.trim_matches(['\r', '\n']).replace("\r\n", "\n");
    if text.lines().any(|line| {
        [
            "include::",
            "ifdef::",
            "ifndef::",
            "ifeval::",
            "endif::",
            "toc::",
            "// tag::",
            "// end::",
        ]
        .iter()
        .any(|directive| line.trim_start().starts_with(directive))
    }) {
        return Err(BODY.into());
    }
    let options = preview_options();
    let packet = asciidoc_html5::load_with(&text, &options);
    let mut parts = packet.child_blocks();
    let block = parts.next().ok_or(BODY)?;
    if parts.next().is_some()
        || matches!(
            block,
            Block::Preamble(_) | Block::Section(_) | Block::DocumentAttribute(_)
        )
    {
        return Err(BODY.into());
    }
    reject_attributes(block)?;
    let normalized = source.replace("\r\n", "\n");
    let before = asciidoc_html5::load_with(&normalized, &options);
    let locations = SourceLocations::new(&before, source);
    let target = direct_included_paragraph(&before, &locations, paragraph.start).ok_or(BOUNDARY)?;
    if target.range.end != paragraph.end {
        return Err(BOUNDARY.into());
    }

    let eol = physical_line_ending(source, paragraph.end).ok_or(BOUNDARY)?;
    let (edited, written) =
        insert_after_physical_line(source, paragraph.end, &text.replace('\n', eol))
            .ok_or(BOUNDARY)?;
    let normalized = edited.replace("\r\n", "\n");
    let after = asciidoc_html5::load_with(&normalized, &options);
    let locations = SourceLocations::new(&after, &edited);
    let next = find_target(&after, &locations, paragraph.start)
        .ok()
        .and_then(|target| target.next)
        .filter(|next| block_range(next, &locations) == Some(written))
        .ok_or(BODY)?;
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    collect_shape(block, None, 0, &mut expected);
    collect_shape(next, None, 0, &mut actual);
    if expected != actual {
        return Err(BODY.into());
    }
    validate_replacement_structure(
        &before,
        &after,
        Change::Insert,
        Some(Change::Delete(&[next])),
    )?;
    let previous_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &previous_html, &edited_html) {
        return Err(format!("This change would break the link to “{id}”."));
    }
    Ok(edited)
}

fn direct_included_paragraph<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Option<Target<'a>> {
    let target = find_target(document, locations, line).ok()?;
    (target.label == "paragraph"
        && focusable_line(target.block, locations) == Some(line)
        && target
            .parent
            .is_none_or(|parent| matches!(parent, Block::Preamble(_) | Block::Section(_))))
    .then_some(target)
}

pub(crate) fn duplicate_included_paragraph(
    source: &str,
    paragraph: LineRange,
) -> Result<BlockDeletion, String> {
    const BOUNDARY: &str = "This paragraph could not be separated from nearby included content.";
    let options = preview_options();
    let normalized = source.replace("\r\n", "\n");
    let before = asciidoc_html5::load_with(&normalized, &options);
    let positions = SourceLocations::new(&before, source);
    let target = direct_included_paragraph(&before, &positions, paragraph.start).ok_or(BOUNDARY)?;
    if let Some(id) = target.block.id() {
        return Err(format!("This would duplicate the link target “{id}”."));
    }
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let trailing = paragraph.end..target.range.end;
    if paragraph.end < paragraph.start
        || !lines
            .get(trailing.clone())
            .is_some_and(|comments| comments.iter().all(|line| line_comment(line)))
        || lines[target.range.start - 1..paragraph.end]
            .iter()
            .any(|line| crate::comment_edit::include_marker(line))
    {
        return Err(BOUNDARY.into());
    }
    reject_attributes(target.block)?;
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let written = LineRange {
        start: target.range.start,
        end: paragraph.end,
    };
    let (start, end) = body_bounds(source, &starts, written);
    let (edited, written) =
        insert_after_physical_line(source, paragraph.end, &source[start..end]).ok_or(BOUNDARY)?;
    let normalized_edited = edited.replace("\r\n", "\n");
    let after = asciidoc_html5::load_with(&normalized_edited, &options);
    if trailing.is_empty() {
        validate_paragraph_copy(&before, &after, source, &edited, paragraph.start, written)?;
    } else {
        let added = edited.bytes().filter(|&byte| byte == b'\n').count()
            - source.bytes().filter(|&byte| byte == b'\n').count();
        let before_text = blank_comment_lines(&normalized, trailing.clone());
        let after_text = blank_comment_lines(
            &normalized_edited,
            trailing.start + added..trailing.end + added,
        );
        let before_blocks = asciidoc_html5::load_with(&before_text, &options);
        let after_blocks = asciidoc_html5::load_with(&after_text, &options);
        validate_paragraph_copy(
            &before_blocks,
            &after_blocks,
            &before_text,
            &after_text,
            paragraph.start,
            written,
        )?;
    }
    validate_copy_links(&before, &after, &options)?;
    Ok(BlockDeletion {
        source: edited,
        focus_line: Some(written.start + paragraph.start - target.range.start),
        label: "paragraph",
    })
}

pub(crate) fn duplicate_block(source: &str, line: usize) -> Result<BlockDeletion, String> {
    const BOUNDARY: &str = "The copy would change the structure of the original block or its neighbors.";
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let selected = find_target(&before, &locations, line)?;
    reject_attributes(selected.block)?;
    if selected.next.is_some_and(is_callout_list) {
        return Err("The block and its callout explanations need to be copied together.".into());
    }
    if let Some(id) = selected.block.id() {
        return Err(format!("This would duplicate the link target “{id}”."));
    }
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let (start, end) = body_bounds(source, &starts, selected.range);
    let body = &source[start..end];
    if body.lines().any(crate::comment_edit::include_marker) {
        return Err("This block contains a reuse tag. Choose an untagged block or copy its visible text.".into());
    }
    for note in before.catalog().footnotes() {
        if let Some(id) = note.id.as_deref()
            && (body.contains("footnote:") || body.contains("footnoteref:"))
        {
            let occurrences = crate::link_edit::source_footnotes(&before, source, Some(id))
                .ok_or("A named footnote could not be separated from the selected block.")?;
            if occurrences.iter().any(|(range, reference)| {
                !reference && start <= range.start && range.end <= end
            }) {
                return Err(format!("This would duplicate the definition of footnote “{id}”."));
            }
        }
    }
    let (edited, written) =
        insert_after_physical_line(source, selected.range.end, body).ok_or(BOUNDARY)?;
    let after = asciidoc_html5::load_with(&edited, &options);
    let updated = SourceLocations::new(&after, &edited);
    let copied = find_target(&after, &updated, line)?
        .next.filter(|copy| block_range(copy, &updated) == Some(written))
        .ok_or(BOUNDARY)?;
    verify_copied_block(&before, &after, selected.block, copied)?;
    validate_copy_links(&before, &after, &options)?;
    Ok(BlockDeletion {
        source: edited,
        focus_line: Some(written.start + line - selected.range.start),
        label: selected.label,
    })
}

pub(crate) fn validate_copy_links(
    before: &Document<'_>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<(), String> {
    let original_html = asciidoc_html5::convert_document_with(before, options);
    let edited_html = asciidoc_html5::convert_document_with(after, options);
    let mut ids = HashMap::<_, usize>::new();
    for id in rendered_ids(&original_html) {
        *ids.entry(id).or_default() += 1;
    }
    for id in rendered_ids(&edited_html) {
        if let Some(count) = ids.get_mut(id) {
            *count = count
                .checked_sub(1)
                .ok_or_else(|| format!("This would duplicate the link target “{id}”."))?;
        }
    }
    if let Some(id) = broken_target(before, after, &original_html, &edited_html) {
        return Err(format!("This change would break the link to “{id}”."));
    }
    Ok(())
}

fn validate_paragraph_copy<'a>(
    before: &'a Document<'a>,
    after: &Document<'_>,
    original: &str,
    edited: &str,
    line: usize,
    written: LineRange,
) -> Result<(), String> {
    const BOUNDARY: &str =
        "The copy would change the structure of the original paragraph or its neighbors.";
    let original_positions = SourceLocations::new(before, original);
    let edited_positions = SourceLocations::new(after, edited);
    let selected = direct_included_paragraph(before, &original_positions, line).ok_or(BOUNDARY)?;
    let copied = direct_included_paragraph(after, &edited_positions, line)
        .and_then(|target| target.next)
        .filter(|copied| block_range(copied, &edited_positions) == Some(written))
        .ok_or(BOUNDARY)?;
    verify_copied_block(before, after, selected.block, copied)
}

fn verify_copied_block<'a, 'b>(
    before: &'a Document<'a>, after: &'b Document<'b>, selected: &'a Block<'a>, copied: &'b Block<'b>,
) -> Result<(), String> {
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    collect_shape(selected, None, 0, &mut expected);
    collect_shape(copied, None, 0, &mut actual);
    if expected != actual {
        return Err("The copy's structure would differ from the selected block.".into());
    }
    validate_replacement_structure(
        before,
        after,
        Change::Insert,
        Some(Change::Delete(&[copied])),
    )
}

fn physical_line_ending(source: &str, line: usize) -> Option<&'static str> {
    let line = source.split_inclusive('\n').nth(line.checked_sub(1)?)?;
    Some(
        if line.ends_with("\r\n") || (!line.ends_with('\n') && source.contains("\r\n")) {
            "\r\n"
        } else {
            "\n"
        },
    )
}

fn insert_after_physical_line(
    source: &str,
    last: usize,
    text: &str,
) -> Option<(String, LineRange)> {
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let eol = physical_line_ending(source, last)?;
    let gap = lines.get(last).is_some_and(|line| line.trim().is_empty());
    let offset = lines[..last + usize::from(gap)]
        .iter()
        .map(|line| line.len())
        .sum();
    let (before, after) = source.split_at(offset);
    let mut edited = String::new();
    edited.push_str(before);
    if !before.ends_with('\n') {
        edited.push_str(eol);
    }
    if !gap {
        edited.push_str(eol);
    }
    let start = edited.bytes().filter(|&byte| byte == b'\n').count() + 1;
    edited.push_str(text);
    if !after.is_empty() || source.ends_with('\n') {
        edited.push_str(eol);
    }
    if !after.is_empty() {
        edited.push_str(eol);
        edited.push_str(after);
    }
    Some((
        edited,
        LineRange {
            start,
            end: start + text.lines().count() - 1,
        },
    ))
}

pub(crate) fn remaining_destinations(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    html: &str,
) -> Vec<String> {
    let mut ids = HashMap::new();
    for id in rendered_ids(html) {
        *ids.entry(id).or_insert(0) += 1;
    }
    document
        .descendant_blocks()
        .filter_map(|block| {
            let id = block.id()?;
            (ids.get(id) == Some(&1)
                && document.catalog().contains_id(id)
                && focusable_line(block, locations).is_some())
            .then(|| id.to_owned())
        })
        .collect()
}

pub(crate) fn move_block(
    source: &str,
    line: usize,
    direction: BlockDirection,
) -> Result<BlockDeletion, String> {
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let selected = find_target(&before, &locations, line)?;
    let neighbor = match direction {
        BlockDirection::Up => selected.previous,
        BlockDirection::Down => selected.next,
    }
    .ok_or("There is no block in that direction at the current level.")?;
    if selected.next.is_some_and(is_callout_list)
        || matches!(direction, BlockDirection::Down)
            && selected.after_next.is_some_and(is_callout_list)
    {
        return Err("Keep the code block and its associated callouts together.".into());
    }
    reject_attributes(selected.block)?;
    reject_attributes(neighbor)?;
    let neighbor_range = block_range(neighbor, &locations)
        .filter(|_| label(neighbor).is_some())
        .ok_or("The adjacent block cannot be moved safely at this level.")?;
    let selected_range = crate::conditional_edit::with_enclosing_condition(source, selected.range);
    let neighbor_range = crate::conditional_edit::with_enclosing_condition(source, neighbor_range);
    let (left, left_range, right, right_range) = match direction {
        BlockDirection::Up => (neighbor, neighbor_range, selected.block, selected_range),
        BlockDirection::Down => (selected.block, selected_range, neighbor, neighbor_range),
    };
    let (edited, displacement) = swap_block_source(source, left_range, right_range)?;
    let after = asciidoc_html5::load_with(&edited, &options);
    validate(&before, &after, &options, Change::Swap(&[left], &[right]))?;
    let focus_line = match direction {
        BlockDirection::Up => left_range.start + line - right_range.start,
        BlockDirection::Down => line + displacement,
    };
    Ok(BlockDeletion {
        source: edited,
        focus_line: Some(focus_line),
        label: selected.label,
    })
}

pub(crate) fn move_included_paragraph(
    source: &str,
    paragraph: LineRange,
    adjacent: LineRange,
    direction: BlockDirection,
) -> Result<BlockDeletion, String> {
    const BOUNDARY: &str = "Choose two neighboring body paragraphs in the included file.";
    let options = preview_options();
    let normalized = source.replace("\r\n", "\n");
    let before = asciidoc_html5::load_with(&normalized, &options);
    let locations = SourceLocations::new(&before, source);
    let selected =
        direct_included_paragraph(&before, &locations, paragraph.start).ok_or(BOUNDARY)?;
    let neighbor =
        direct_included_paragraph(&before, &locations, adjacent.start).ok_or(BOUNDARY)?;
    let sibling = match direction {
        BlockDirection::Up => selected.previous,
        BlockDirection::Down => selected.next,
    };
    if !sibling.is_some_and(|sibling| std::ptr::eq(sibling, neighbor.block))
        || paragraph.end < paragraph.start
        || adjacent.end < adjacent.start
    {
        return Err(BOUNDARY.into());
    }
    reject_attributes(selected.block)?;
    reject_attributes(neighbor.block)?;

    let (left, left_body, right, right_body) = match direction {
        BlockDirection::Up => (&neighbor, adjacent, &selected, paragraph),
        BlockDirection::Down => (&selected, paragraph, &neighbor, adjacent),
    };
    let lines: Vec<_> = source.lines().collect();
    let left_range = LineRange {
        start: left.range.start,
        end: left_body.end,
    };
    let right_range = LineRange {
        start: right.range.start,
        end: right_body.end,
    };
    let trailing = right_range.end..right.range.end;
    if left_range.end > left.range.end
        || !lines
            .get(trailing.clone())
            .is_some_and(|comments| comments.iter().all(|line| line_comment(line)))
        || lines
            .get(left_range.start - 1..left_range.end)
            .into_iter()
            .chain(lines.get(right_range.start - 1..right_range.end))
            .flatten()
            .any(|line| crate::comment_edit::include_marker(line))
    {
        return Err(
            "The move would change which content belongs to an include tag or comment.".into(),
        );
    }
    let (edited, displacement) = swap_block_source(source, left_range, right_range)?;
    let normalized_edited = edited.replace("\r\n", "\n");
    let after = asciidoc_html5::load_with(&normalized_edited, &options);
    let left_blocks = [left.block];
    let right_blocks = [right.block];
    let change = Change::Swap(&left_blocks, &right_blocks);
    if trailing.is_empty() {
        validate_structure(&before, &after, change)?;
    } else {
        // The same protected comment lines stay at the end of the pair. They
        // may be attributed to a different paragraph by the parser after the
        // swap, so compare the hierarchy with precisely those lines blanked.
        let before_text = blank_comment_lines(&normalized, trailing.clone());
        let after_text = blank_comment_lines(&normalized_edited, trailing);
        let before_blocks = asciidoc_html5::load_with(&before_text, &options);
        let after_blocks = asciidoc_html5::load_with(&after_text, &options);
        let positions = SourceLocations::new(&before_blocks, &before_text);
        let left = direct_included_paragraph(&before_blocks, &positions, left_body.start)
            .ok_or(BOUNDARY)?;
        let right = direct_included_paragraph(&before_blocks, &positions, right_body.start)
            .ok_or(BOUNDARY)?;
        validate_structure(
            &before_blocks,
            &after_blocks,
            Change::Swap(&[left.block], &[right.block]),
        )?;
    }
    validate_links(&before, &after, &options, change)?;
    let focus_line = match direction {
        BlockDirection::Up => left_range.start + paragraph.start - right_range.start,
        BlockDirection::Down => paragraph.start + displacement,
    };
    Ok(BlockDeletion {
        source: edited,
        focus_line: Some(focus_line),
        label: "paragraph",
    })
}

fn line_comment(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("//")
        .is_some_and(|comment| !comment.starts_with('/'))
}

fn blank_comment_lines(source: &str, lines: Range<usize>) -> String {
    let mut blanked = String::new();
    for (index, line) in source.split_inclusive('\n').enumerate() {
        if lines.contains(&index) {
            if line.ends_with('\n') {
                blanked.push('\n');
            }
        } else {
            blanked.push_str(line);
        }
    }
    blanked
}

fn swap_block_source(
    source: &str,
    left: LineRange,
    right: LineRange,
) -> Result<(String, usize), String> {
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(index, _)| index + 1));
    let (left_start, left_end) = body_bounds(source, &starts, left);
    let (right_start, right_end) = body_bounds(source, &starts, right);
    let gap = source.get(left_end..right_start)
        .filter(|gap| gap.trim().is_empty())
        .ok_or("There is authored material between these blocks. Move it before reordering the blocks.")?;
    let right_body = &source[right_start..right_end];
    let mut edited = String::with_capacity(source.len());
    edited.push_str(&source[..left_start]);
    edited.push_str(right_body);
    edited.push_str(gap);
    edited.push_str(&source[left_start..left_end]);
    edited.push_str(&source[right_end..]);

    let displacement = right_body
        .bytes()
        .chain(gap.bytes())
        .filter(|&byte| byte == b'\n')
        .count();
    Ok((edited, displacement))
}

/// The ending after the last line belongs to the gap at the destination.
/// Keeping it there preserves the distinct first and final line endings.
fn body_bounds(source: &str, starts: &[usize], lines: LineRange) -> (usize, usize) {
    let start = starts[lines.start - 1];
    let end = starts.get(lines.end).copied().unwrap_or(source.len());
    let body = &source[start..end];
    let text = body
        .strip_suffix("\r\n")
        .or_else(|| body.strip_suffix('\n'))
        .unwrap_or(body);
    (start, start + text.len())
}

struct Target<'a> {
    block: &'a Block<'a>,
    parent: Option<&'a Block<'a>>,
    range: LineRange,
    label: &'static str,
    previous: Option<&'a Block<'a>>,
    next: Option<&'a Block<'a>>,
    after_next: Option<&'a Block<'a>>,
}

fn find_target<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Result<Target<'a>, String> {
    let mut matches = Vec::new();
    collect_targets(document.child_blocks(), None, locations, line, &mut matches);
    if matches.len() == 1 {
        return Ok(matches.remove(0));
    }
    Err("This block could not be identified unambiguously in the original document.".into())
}

fn find_delete_target<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    lines: &[&str],
    line: usize,
) -> Result<(Target<'a>, Option<usize>), String> {
    let mut regular = Vec::new();
    collect_targets(document.child_blocks(), None, locations, line, &mut regular);
    let mut candidates: Vec<_> = regular.into_iter().map(|target| (target, None)).collect();
    for owner in document
        .descendant_blocks()
        .filter(|node| matches!(node, Block::ListItem(_)))
    {
        let siblings: Vec<_> = owner.child_blocks().collect();
        for index in 0..siblings.len() {
            if let Some(target) = target_at(&siblings, index, Some(owner), locations, line)
                && let Some(connector) =
                    crate::list_edit::attachment_connector(lines, target.range.start)
            {
                candidates.push((target, Some(connector)));
            }
        }
    }
    if candidates.len() == 1 {
        return Ok(candidates.remove(0));
    }
    Err("This block could not be identified unambiguously in the original document.".into())
}

pub(crate) fn sibling_block_range<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    source: &str,
    first_line: usize,
    last_line: Option<usize>,
) -> Result<(LineRange, Vec<&'a Block<'a>>), String> {
    const DISJOINT: &str = "Choose neighboring blocks at the same level.";
    let first = find_target(document, locations, first_line)?;
    let last = if let Some(line) = last_line {
        find_target(document, locations, line)?.block
    } else {
        first
            .next
            .ok_or("There is no following block at this level.")?
    };
    let siblings: Vec<_> = first
        .parent
        .map_or_else(|| document.child_blocks(), |block| block.child_blocks())
        .collect();
    let start = siblings
        .iter()
        .position(|&block| std::ptr::eq(block, first.block))
        .ok_or(DISJOINT)?;
    let end = siblings
        .iter()
        .position(|&block| std::ptr::eq(block, last))
        .ok_or(DISJOINT)?;
    if start >= end {
        return Err(DISJOINT.into());
    }
    let blocks = &siblings[start..=end];
    let mut previous_end = first.range.start - 1;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    for &block in blocks {
        reject_attributes(block)?;
        let range = block_range(block, locations)
            .filter(|_| label(block).is_some())
            .ok_or(DISJOINT)?;
        let gap = lines.get(previous_end..range.start - 1).ok_or(DISJOINT)?;
        if gap.iter().any(|line| !line.trim().is_empty()) {
            return Err("A separate directive or comment lies between these blocks.".into());
        }
        previous_end = range.end;
    }
    Ok((
        LineRange {
            start: first.range.start,
            end: previous_end,
        },
        blocks.to_vec(),
    ))
}

pub(crate) fn complete_block_range(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Result<LineRange, String> {
    Ok(find_target(document, locations, line)?.range)
}

#[derive(Clone, Copy)]
pub(crate) struct GuardedBlocks {
    pub(crate) lines: LineRange,
    pub(crate) first_block: usize,
    pub(crate) count: usize,
}

pub(crate) fn move_conditional_group(
    source: &str,
    enabled: &str,
    hidden: &[String],
    group: GuardedBlocks,
    adjacent: Option<GuardedBlocks>,
    direction: BlockDirection,
) -> Result<String, String> {
    const BOUNDARY: &str = "Choose an adjacent block at the same level as the condition.";
    let options = preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(enabled, &options);
    let locations = SourceLocations::new(&before, enabled);
    let first = find_target(&before, &locations, group.first_block)?;
    let siblings: Vec<_> = first
        .parent
        .map_or_else(|| before.child_blocks(), |parent| parent.child_blocks())
        .collect();
    let start = siblings
        .iter()
        .position(|&block| std::ptr::eq(block, first.block))
        .ok_or(BOUNDARY)?;
    let end = start + group.count;
    let selected = siblings.get(start..end).ok_or(BOUNDARY)?;
    let prove_group = |blocks: &[&Block<'_>], group: GuardedBlocks| -> Result<(), String> {
        if blocks
            .first()
            .and_then(|block| block_range(block, &locations))
            .is_none_or(|range| range.start != group.first_block)
        {
            return Err(BOUNDARY.into());
        }
        for &block in blocks {
            block_range(block, &locations)
                .filter(|range| group.lines.start < range.start && range.end < group.lines.end)
                .ok_or(BOUNDARY)?;
            reject_attributes(block)?;
        }
        Ok(())
    };
    prove_group(selected, group)?;
    let neighbor_count = adjacent.map_or(1, |guard| guard.count);
    let neighbor_index = match direction {
        BlockDirection::Up => start.checked_sub(neighbor_count).ok_or(BOUNDARY)?,
        BlockDirection::Down => end,
    };
    let neighbor_end = neighbor_index + neighbor_count;
    let neighbor = siblings.get(neighbor_index..neighbor_end).ok_or(BOUNDARY)?;
    let neighbor_range = if let Some(guard) = adjacent {
        prove_group(neighbor, guard)?;
        guard.lines
    } else {
        let block = neighbor[0];
        reject_attributes(block)?;
        block_range(block, &locations)
            .filter(|_| label(block).is_some())
            .ok_or(BOUNDARY)?
    };
    if siblings
        .get(end)
        .is_some_and(|block| is_callout_list(block))
        || siblings
            .get(neighbor_end)
            .is_some_and(|block| is_callout_list(block))
    {
        return Err("Keep the code block and its associated callouts together.".into());
    }
    let (left, left_range, right, right_range) = match direction {
        BlockDirection::Up => (neighbor, neighbor_range, selected, group.lines),
        BlockDirection::Down => (selected, group.lines, neighbor, neighbor_range),
    };
    // Test the same byte movement with both condition outcomes while the
    // enclosing contexts stay active. The original directive spelling is
    // only written after both structural and reference checks succeed.
    let (enabled_after, _) = swap_block_source(enabled, left_range, right_range)?;
    let after = asciidoc_html5::load_with(&enabled_after, &options);
    validate(&before, &after, &options, Change::Swap(left, right))?;
    for variant in hidden {
        let (after, _) = swap_block_source(variant, left_range, right_range)?;
        let before = asciidoc_html5::load_with(variant, &options);
        let after = asciidoc_html5::load_with(&after, &options);
        validate(&before, &after, &options, Change::Swap(&[], &[]))?;
    }
    swap_block_source(source, left_range, right_range).map(|(edited, _)| edited)
}

/// Removes a sibling range with a portable clipboard representation. An
/// ordinary paragraph may remain when the selection crosses partial edges.
pub(crate) fn cut_sibling_blocks(
    source: &str,
    selected_lines: &[usize],
    clipboard: &str,
    retained: Option<&str>,
) -> Option<(String, usize)> {
    let first = *selected_lines.first()?;
    let last = *selected_lines.last()?;
    let options = preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&before, source);
    let (range, blocks) =
        sibling_block_range(&before, &locations, source, first, Some(last)).ok()?;
    if blocks.len() != selected_lines.len()
        || !blocks.iter().zip(selected_lines).all(|(&block, &line)| {
            is_cuttable_text_block(block)
                && block_range(block, &locations).is_some_and(|range| range.start == line)
        })
    {
        return None;
    }

    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let authored = crate::line_ends::to_lf(lines.get(range.start - 1..range.end)?.concat());
    // Ordinary HTML paste must retain even source metadata hidden by the renderer.
    if authored.strip_suffix('\n').unwrap_or(&authored) != clipboard {
        return None;
    }

    let mut end = range.end;
    if retained.is_none() && lines.get(end).is_some_and(|line| line.trim().is_empty()) {
        end += 1;
    }
    let mut edited = lines[..range.start - 1].concat();
    if let Some(retained) = retained {
        let last_line = lines.get(range.end - 1)?;
        let crlf = last_line.ends_with("\r\n");
        edited.push_str(&crate::line_ends::restore(retained.to_owned(), crlf));
        if last_line.ends_with('\n') {
            edited.push_str(if crlf { "\r\n" } else { "\n" });
        }
    }
    edited.push_str(&lines[end..].concat());
    let after = asciidoc_html5::load_with(&edited, &options);
    let remaining = SourceLocations::new(&after, &edited);
    if let Some(retained) = retained {
        let paragraph = after.descendant_blocks().find(|block| {
            matches!(block, Block::Simple(paragraph)
                if paragraph.style() == SimpleBlockStyle::Paragraph
                    && paragraph.content().original().data() == retained
                    && remaining.line(block.span().line()) == Some(first)
                    && block.id().is_none() && block.title().is_none() && block.roles().is_empty())
        })?;
        let kept = [paragraph];
        validate_replacement_structure(
            &before,
            &after,
            Change::Delete(&blocks),
            Some(Change::Delete(&kept)),
        )
        .ok()?;
        let original_html = asciidoc_html5::convert_document_with(&before, &options);
        let edited_html = asciidoc_html5::convert_document_with(&after, &options);
        if broken_target(&before, &after, &original_html, &edited_html).is_some() {
            return None;
        }
        return Some((edited, first));
    }
    validate(&before, &after, &options, Change::Delete(&blocks)).ok()?;
    let focus_line = after
        .descendant_blocks()
        .filter_map(|block| focusable_line(block, &remaining))
        .min_by_key(|&line| (line < first, line.abs_diff(first)))
        .unwrap_or(first);
    Some((edited, focus_line))
}

fn is_cuttable_text_block(block: &Block<'_>) -> bool {
    match block {
        Block::Simple(_) => true,
        Block::List(_) => !is_callout_list(block),
        Block::Quote(_) => block.resolved_context().as_ref() == "quote",
        Block::RawDelimited(_) => {
            matches!(block.resolved_context().as_ref(), "listing" | "literal")
        }
        _ => false,
    }
}

fn collect_targets<'a>(
    children: impl Iterator<Item = &'a Block<'a>>,
    parent: Option<&'a Block<'a>>,
    locations: &SourceLocations<'_>,
    line: usize,
    matches: &mut Vec<Target<'a>>,
) {
    let siblings: Vec<_> = children.collect();
    for (index, &block) in siblings.iter().enumerate() {
        if let Some(target) = target_at(&siblings, index, parent, locations, line) {
            matches.push(target);
        }
        // List children are owned by their items. AsciiDoc cells are separate
        // documents. These operations only work on their enclosing blocks.
        if matches!(
            block,
            Block::Preamble(_)
                | Block::Section(_)
                | Block::Quote(_)
                | Block::CompoundDelimited(_)
                | Block::Admonition(_)
        ) {
            collect_targets(block.child_blocks(), Some(block), locations, line, matches);
        }
    }
}

fn target_at<'a>(
    siblings: &[&'a Block<'a>],
    index: usize,
    parent: Option<&'a Block<'a>>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Option<Target<'a>> {
    let block = *siblings.get(index)?;
    let label = label(block)?;
    let range = block_range(block, locations)?;
    (line == range.start || focusable_line(block, locations) == Some(line)).then(|| Target {
        block,
        parent,
        range,
        label,
        previous: index.checked_sub(1).map(|previous| siblings[previous]),
        next: siblings.get(index + 1).copied(),
        after_next: siblings.get(index + 2).copied(),
    })
}

fn block_range(block: &Block<'_>, locations: &SourceLocations<'_>) -> Option<LineRange> {
    let span = block.span();
    if span.col() != 1 {
        return None;
    }
    locations.range(span)
}

fn focusable_line(block: &Block<'_>, locations: &SourceLocations<'_>) -> Option<usize> {
    let span = match block {
        Block::Simple(simple) => simple.content().original(),
        Block::RawDelimited(raw) if block.raw_context().as_ref() != "stem" => {
            raw.content().original()
        }
        Block::Section(section) => section.section_title_source(),
        Block::Media(media) => *media.target()?,
        Block::List(list) => match list.child_blocks().next()? {
            Block::ListItem(item) => item.list_item_marker().span(),
            _ => return None,
        },
        _ if label(block).is_some() => block.span(),
        _ => return None,
    };
    Some(locations.range(span)?.start)
}

fn label(block: &Block<'_>) -> Option<&'static str> {
    Some(match block {
        Block::Simple(simple) => match simple.style() {
            SimpleBlockStyle::Paragraph => "paragraph",
            SimpleBlockStyle::Literal => "literal block",
            SimpleBlockStyle::Listing => "listing",
            SimpleBlockStyle::Source => "code block",
        },
        Block::Break(rule) if rule.type_() == BreakType::Page => "page break",
        Block::Break(_) => "thematic break",
        Block::Media(media) => match media.type_() {
            MediaType::Image => "image",
            MediaType::Video => "video",
            MediaType::Audio => "audio",
        },
        Block::List(_) if !is_callout_list(block) => "list",
        Block::Table(_) => "table",
        Block::Toc(_) => "table of contents",
        Block::Admonition(_) => "admonition",
        Block::Quote(_) if block.resolved_context().as_ref() == "verse" => "verse",
        Block::Quote(_) => "quote",
        Block::CompoundDelimited(_) => match block.resolved_context().as_ref() {
            "sidebar" => "sidebar",
            "example" => "example",
            _ => "block",
        },
        Block::RawDelimited(_) => match block.resolved_context().as_ref() {
            "listing" if block.declared_style() == Some("source") => "code block",
            "listing" => "listing",
            "literal" => "literal block",
            "pass" => "passthrough block",
            "stem" => "equation",
            _ => return None,
        },
        _ => return None,
    })
}

fn is_callout_list(block: &Block<'_>) -> bool {
    matches!(block, Block::List(list) if list.type_() == ListType::Callout)
}

fn reject_attributes(block: &Block<'_>) -> Result<(), String> {
    if matches!(block, Block::DocumentAttribute(_))
        || block
            .descendant_blocks()
            .any(|child| matches!(child, Block::DocumentAttribute(_)))
    {
        return Err(
            "Editing this block would change where a document attribute takes effect.".into(),
        );
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Change<'a> {
    Insert,
    Delete(&'a [&'a Block<'a>]),
    Swap(&'a [&'a Block<'a>], &'a [&'a Block<'a>]),
    EditNestedTable(&'a Block<'a>),
}

impl Change<'_> {
    fn verb(self) -> &'static str {
        match self {
            Self::Insert => "Inserting",
            Self::Delete(_) | Self::EditNestedTable(_) => "Deleting",
            Self::Swap(..) => "Moving",
        }
    }
}

fn validate<'a>(
    before: &'a Document<'a>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
    change: Change<'a>,
) -> Result<(), String> {
    validate_structure(before, after, change)?;
    validate_links(before, after, options, change)
}

fn validate_links<'a>(
    before: &'a Document<'a>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
    change: Change<'a>,
) -> Result<(), String> {
    let original_html = asciidoc_html5::convert_document_with(before, options);
    let edited_html = asciidoc_html5::convert_document_with(after, options);
    if let Some(id) = broken_target(before, after, &original_html, &edited_html) {
        return Err(format!(
            "{} this block would break a link to “{id}”. Update the link first.",
            change.verb()
        ));
    }
    Ok(())
}

fn validate_structure<'a>(
    before: &'a Document<'a>,
    after: &Document<'_>,
    change: Change<'a>,
) -> Result<(), String> {
    validate_replacement_structure(before, after, change, None)
}

fn validate_replacement_structure<'a, 'b>(
    before: &'a Document<'a>,
    after: &'b Document<'b>,
    change: Change<'a>,
    retained: Option<Change<'b>>,
) -> Result<(), String> {
    let mut expected = Vec::new();
    collect_shapes(before.child_blocks(), Some(change), 0, &mut expected);
    let mut actual = Vec::new();
    collect_shapes(after.child_blocks(), retained, 0, &mut actual);
    let verb = change.verb();
    if expected != actual {
        return Err(format!(
            "{verb} this block would change the structure of its neighbors."
        ));
    }

    if let Some(id) = broken_footnote(before, after) {
        return Err(format!(
            "{verb} this block would break a reference to footnote “{id}”."
        ));
    }
    Ok(())
}

pub(crate) fn broken_footnote<'a>(
    before: &Document<'_>,
    after: &'a Document<'_>,
) -> Option<&'a str> {
    let mut invalid_footnotes = HashMap::new();
    for warning in before.warnings() {
        if let WarningType::InvalidFootnoteReference(id) = &warning.warning {
            *invalid_footnotes.entry(id.as_str()).or_insert(0usize) += 1;
        }
    }
    for warning in after.warnings() {
        if let WarningType::InvalidFootnoteReference(id) = &warning.warning {
            let count = invalid_footnotes.entry(id.as_str()).or_default();
            let Some(remaining) = count.checked_sub(1) else {
                return Some(id.as_str());
            };
            *count = remaining;
        }
    }
    None
}

#[derive(PartialEq)]
struct BlockShape<'a> {
    depth: usize,
    context: CowStr<'a>,
    style: Option<&'a str>,
    id: Option<&'a str>,
    title: Option<&'a str>,
    roles: Vec<&'a str>,
    text: Option<&'a str>,
}

/// Check the surviving hierarchy and each unaffected leaf's original source.
/// A preamble is synthesized by the parser and disappears when it is emptied.
fn collect_shapes<'a>(
    mut children: impl Iterator<Item = &'a Block<'a>>,
    change: Option<Change<'a>>,
    depth: usize,
    shapes: &mut Vec<BlockShape<'a>>,
) {
    while let Some(block) = children.next() {
        match change {
            Some(Change::Delete(targets))
                if targets.iter().any(|&target| std::ptr::eq(block, target)) =>
            {
                continue;
            }
            Some(Change::Swap(left, right))
                if left
                    .first()
                    .is_some_and(|first| std::ptr::eq(block, *first)) =>
            {
                for expected in left.iter().skip(1).chain(right) {
                    let next = children.next();
                    debug_assert!(next.is_some_and(|child| std::ptr::eq(child, *expected)));
                }
                for &sibling in right.iter().chain(left) {
                    collect_shape(sibling, change, depth, shapes);
                }
                continue;
            }
            _ => {}
        }
        collect_shape(block, change, depth, shapes);
    }
}

fn collect_shape<'a>(
    block: &'a Block<'a>,
    change: Option<Change<'a>>,
    depth: usize,
    shapes: &mut Vec<BlockShape<'a>>,
) {
    if matches!(block, Block::Preamble(_)) {
        collect_shapes(block.child_blocks(), change, depth, shapes);
        return;
    }
    let text = match block {
        Block::Table(_) if matches!(change, Some(Change::EditNestedTable(table)) if std::ptr::eq(table, block)) => {
            None
        }
        Block::Section(section) => Some(section.section_title_source().data()),
        Block::Quote(_)
        | Block::CompoundDelimited(_)
        | Block::Admonition(_)
        | Block::List(_)
        | Block::ListItem(_) => None,
        _ => Some(block.span().data().trim_end()),
    };
    shapes.push(BlockShape {
        depth,
        context: block.resolved_context(),
        style: block.resolved_style(),
        id: block.id(),
        title: block.title_source().map(|title| title.data()),
        roles: block.roles(),
        text,
    });
    collect_shapes(block.child_blocks(), change, depth + 1, shapes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicates_an_owned_paragraph_without_copying_its_tag_or_anchor() {
        let body = "Measure the *pressure*. +\nRecord the exact reading.  ";
        let original = format!(
            "// tag::published[]\r\n\r\nKeep commissioning context.  \r\n\r\n{body}\r\n// end::published[]\r\n"
        );
        let paragraph = LineRange { start: 5, end: 6 };
        let duplicate = duplicate_included_paragraph(&original, paragraph).unwrap();
        assert_eq!(duplicate.focus_line, Some(8));
        assert_eq!(
            duplicate.source,
            original.replace(
                &format!("{body}\r\n// end"),
                &format!("{body}\r\n\r\n{body}\r\n\r\n// end")
            )
        );
        assert!(duplicate_included_paragraph(&original, LineRange::single(5)).is_err());

        let anchored = format!("[[stable-paragraph]]\r\n{body}\r\n");
        let error = duplicate_included_paragraph(&anchored, LineRange { start: 2, end: 3 })
            .err()
            .unwrap();
        assert!(error.contains("stable-paragraph"), "{error}");
    }

    #[test]
    fn duplicates_document_blocks_with_styles_and_no_final_newline() {
        let paragraph = ".Calibration\r\n[.lead]\r\nRead *each step* before continuing.";
        let source = format!("= Manual\r\n\r\n{paragraph}");
        let copy = duplicate_block(&source, 5).unwrap();
        assert_eq!(copy.source, format!("{source}\r\n\r\n{paragraph}"));
        assert_eq!(copy.focus_line, Some(9));

        let note = ".Calibration note\n[NOTE]\n====\nKeep this setting.\n====";
        let source = format!("= Manual\n\n{note}\n\nAfter.\n");
        let copy = duplicate_block(&source, 3).unwrap();
        assert_eq!(copy.source, format!("= Manual\n\n{note}\n\n{note}\n\nAfter.\n"));
    }

    #[test]
    fn does_not_duplicate_an_authored_destination_or_shared_footnote_definition() {
        let source = "= Manual\n\nText footnote:check[Measure twice.]\n\nRead footnote:check[].\n";
        assert!(duplicate_block(source, 3).err().unwrap().contains("definition of footnote “check”"));
        assert!(duplicate_block(source, 5).is_ok());
        let source = "= Manual\n\n[#inspection]\nCheck the panel.\n\nSee <<inspection>>.\n";
        assert!(duplicate_block(source, 4).err().unwrap().contains("link target “inspection”"));
    }

    #[test]
    fn moves_owned_paragraphs_at_their_exact_boundaries() {
        let first = "Measure the *pressure*. +\nRecord the exact reading.  ";
        let second = "Refit the cover.  ";
        let gap = "\r\n  \r\n";
        let source = format!(
            "// tag::published[]\r\n\r\nKeep commissioning context.  \r\n\r\n{first}{gap}{second}\n// end::published[]\r\n\r\nOwner-only note.  \r\n"
        );
        let moved = move_included_paragraph(
            &source,
            LineRange { start: 5, end: 6 },
            LineRange::single(8),
            BlockDirection::Down,
        )
        .unwrap();
        assert_eq!(moved.focus_line, Some(7));
        assert_eq!(
            moved.source,
            source.replace(
                &format!("{first}{gap}{second}"),
                &format!("{second}{gap}{first}")
            )
        );
        let restored = move_included_paragraph(
            &moved.source,
            LineRange { start: 7, end: 8 },
            LineRange::single(5),
            BlockDirection::Up,
        )
        .unwrap();
        assert_eq!(restored.focus_line, Some(5));
        assert_eq!(restored.source, source);
        assert!(
            move_included_paragraph(
                &source,
                LineRange::single(5),
                LineRange::single(8),
                BlockDirection::Down
            )
            .is_err()
        );

        let separate_tags =
            "// tag::a[]\n\nFirst.\n// end::a[]\n\n// tag::b[]\n\nSecond.\n// end::b[]\n";
        assert!(
            move_included_paragraph(
                separate_tags,
                LineRange::single(3),
                LineRange::single(8),
                BlockDirection::Down
            )
            .is_err()
        );
    }

    #[test]
    fn deletes_only_an_owned_paragraph_and_keeps_adjacent_include_tags() {
        let original = "// tag::published[]\r\n\r\nKeep commissioning context.  \r\n\r\nRemove *this instruction*. +\nThe second line goes with it.  \r\n  \r\nKeep the next visible step.  \r\n\r\nRemove the final draft line.  \r\n// end::published[]\r\n\r\nOwner-only note.  \r\n";
        let first = delete_included_paragraph(original, LineRange { start: 5, end: 6 }).unwrap();
        assert_eq!(first.removed, 5..8);
        assert_eq!(
            first.source,
            original.replace(
                "Remove *this instruction*. +\nThe second line goes with it.  \r\n  \r\n",
                ""
            )
        );
        assert!(delete_included_paragraph(original, LineRange::single(5)).is_err());
        let final_line = delete_included_paragraph(&first.source, LineRange::single(7)).unwrap();
        assert_eq!(final_line.removed, 7..8);
        assert_eq!(
            final_line.source,
            first
                .source
                .replace("Remove the final draft line.  \r\n", "")
        );
        let only = "// tag::published[]\r\n\r\nOnly paragraph.\n// end::published[]\r\n";
        assert_eq!(
            delete_included_paragraph(only, LineRange::single(3))
                .unwrap()
                .source,
            "// tag::published[]\r\n\r\n// end::published[]\r\n"
        );
        let linked = "[[must-stay]]\r\nRequired paragraph.\r\n\r\nRead <<must-stay>>.\r\n";
        assert!(
            delete_included_paragraph(linked, LineRange::single(2))
                .err()
                .unwrap()
                .contains("must-stay")
        );
    }

    #[test]
    fn inserts_owned_body_blocks_without_changing_the_selection_or_neighbors() {
        let original = "// tag::published[]\r\n\r\nCheck the *isolation switch*. +\nKeep this part of the same paragraph.  \r\n  \r\nRead the exact gauge value.  \r\n\r\nKeep this later instruction.\r\n// end::published[]\r\n\r\nOwner-only note.  \r\n";
        let range = LineRange { start: 3, end: 4 };
        let inserted =
            insert_after_included_paragraph(original, range, "Use the insulated tool.").unwrap();
        assert_eq!(
            inserted,
            original.replace(
                "paragraph.  \r\n  \r\n",
                "paragraph.  \r\n  \r\nUse the insulated tool.\r\n\r\n"
            )
        );
        let list = insert_after_included_paragraph(&inserted, LineRange::single(8), "* One\n* Two")
            .unwrap();
        assert_eq!(
            list,
            inserted.replace(
                "gauge value.  \r\n\r\n",
                "gauge value.  \r\n\r\n* One\r\n* Two\r\n\r\n"
            )
        );
        assert!(insert_after_included_paragraph(original, LineRange::single(3), "After.").is_err());
        assert!(insert_after_included_paragraph(original, range, "== A new section").is_err());
        assert!(
            insert_after_included_paragraph(original, range, "include::another.adoc[]").is_err()
        );
        assert_eq!(
            insert_after_included_paragraph("At the end.", LineRange::single(1), "Next paragraph.")
                .unwrap(),
            "At the end.\n\nNext paragraph.",
        );
    }

    #[test]
    fn repairs_incoming_links_when_removing_a_table_from_an_asciidoc_cell() {
        let links =
            "Read <<limits,*the tolerance chart*>> and xref:limits[_the old readings_].\n\n";
        let first = "[cols=\"3a,1\",options=noheader]\n|===\n| Keep the first cell note.\n\n";
        let nested =
            "[[limits]]\n.Tolerance chart\n[cols=\"1,1\"]\n!===\n!Diameter !Tolerance\n!===\n\n";
        let last = "Keep the last cell note.\n\n| Keep the neighboring cell.\n|===\n\n[[inspection]]\n== Inspection\n\nReview the new readings.\n";
        let source = format!("= Manual\n\n{links}{first}{nested}{last}").replace('\n', "\r\n");
        let line = source
            .lines()
            .position(|line| line == "[[limits]]")
            .unwrap()
            + 1;
        let deletion = preview_delete_block(&source, line).unwrap();
        assert_eq!(deletion.title, "Tolerance chart");
        assert_eq!(deletion.incoming, ["limits"]);
        assert_eq!(deletion.surviving_targets, ["inspection"]);
        assert!(delete_block(&source, line).is_err());
        let edited = retarget_and_delete_block(&source, line, "inspection").unwrap();
        let redirected = links.replace("limits", "inspection");
        assert_eq!(
            edited.source,
            format!("= Manual\n\n{redirected}{first}{last}").replace('\n', "\r\n")
        );
        assert_eq!(
            edited.source.lines().nth(edited.focus_line.unwrap() - 1),
            Some("Keep the last cell note.")
        );

        let raw = source.replace(
            "\r\n[cols=\"3a,1\"",
            "\r\n++++\r\n<a href=\"#limits\">A raw link</a>\r\n++++\r\n\r\n[cols=\"3a,1\"",
        );
        let line = raw.lines().position(|line| line == "[[limits]]").unwrap() + 1;
        assert!(retarget_and_delete_block(&raw, line, "inspection").is_err());
    }

    #[test]
    fn removes_a_cell_figure_from_its_macro_or_caption_and_protects_incoming_links() {
        let start = "= Manual\n\nRead <<gauge,diagram>>.\n\n[cols=\"3a,1\",options=noheader]\n|===\n| First note.\n\n";
        let figure = "[[gauge]]\n.Gauge position\nimage::gauge.png[Gauge]\n\n";
        let end = "Last note.  \n\n| Other cell.\n|===\n\n[[inspection]]\n== Inspection\n\nEnd.";
        let original = format!("{start}{figure}{end}").replace('\n', "\r\n");
        for line in [9, 11] {
            let deletion = preview_delete_block(&original, line).unwrap();
            assert_eq!(deletion.edit.label, "image");
            assert_eq!(deletion.title, "Gauge position");
            assert_eq!(deletion.incoming, ["gauge"]);
            assert!(delete_block(&original, line).is_err());
            let redirected = retarget_and_delete_block(&original, line, "inspection").unwrap();
            assert_eq!(
                redirected.source,
                format!("{}{end}", start.replace("gauge", "inspection")).replace('\n', "\r\n")
            );
        }
    }

    #[test]
    fn keeps_a_nested_table_that_shares_a_line_with_its_owning_cell() {
        let source = "= Manual\n\n[cols=\"3a,1\"]\n|===\n|[[limits]]\n.Tolerance chart\n!===\n!Diameter !Tolerance\n!===\n\n| Keep the neighboring cell.\n|===\n";
        let document = asciidoc_html5::load_with(source, &preview_options());
        let html = asciidoc_html5::convert_document_with(&document, &preview_options());
        assert!(rendered_ids(&html).any(|id| id == "limits"));
        let line = source
            .lines()
            .position(|line| line == "|[[limits]]")
            .unwrap()
            + 1;
        assert!(preview_delete_block(source, line).is_err());
    }

    #[test]
    fn cuts_complete_siblings_with_an_exact_clipboard_fragment() {
        let fragment = "Move.\n\n* First\n* Second\n\n[quote]\n____\nQuoted.\n____\n\n[source,text]\n----\nrecord\n----";
        let source = format!("= Manual\n\nKeep.\n\n{fragment}\n\nAfter.\n").replace('\n', "\r\n");
        assert_eq!(
            cut_sibling_blocks(&source, &[5, 7, 10, 15], fragment, None),
            Some(("= Manual\r\n\r\nKeep.\r\n\r\nAfter.\r\n".into(), 5))
        );
        assert!(cut_sibling_blocks(&source, &[5, 7, 15], fragment, None).is_none());
        assert!(
            cut_sibling_blocks(
                &source,
                &[5, 7, 10, 15],
                &fragment.replace("record", ""),
                None
            )
            .is_none()
        );
    }

    #[test]
    fn cuts_structured_siblings_and_keeps_a_combined_paragraph() {
        let selection = "Keep this start. Move *this* text.\n\n* Check the scale\n* Record the result\n\n[quote]\n____\nFinish the work.\n____\n\n[source,text]\n----\nrecord status\n----\n\nMove the finish. Keep this end.";
        let source =
            format!("= Manual\n\nKeep *this* introduction.\n\n{selection}\n\nPaste here.\n");
        let after = "= Manual\n\nKeep *this* introduction.\n\nKeep this start. Keep this end.\n\nPaste here.\n";
        let source = source.replace('\n', "\r\n");
        assert_eq!(
            cut_sibling_blocks(
                &source,
                &[5, 7, 10, 15, 20],
                selection,
                Some("Keep this start. Keep this end.")
            ),
            Some((after.replace('\n', "\r\n"), 5))
        );
        assert!(
            cut_sibling_blocks(
                &source,
                &[5, 7, 10, 15, 20],
                selection,
                Some("NOTE: Change context.")
            )
            .is_none()
        );
    }

    #[test]
    fn keeps_an_incoming_anchor_even_when_the_clipboard_preserves_its_source() {
        let fragment = "[[process]]\nMove.\n\n* First\n* Second";
        let source =
            format!("= Manual\n\nKeep link:#process[the process].\n\n{fragment}\n\nKeep this.\n");
        assert!(cut_sibling_blocks(&source, &[5, 8], fragment, None).is_none());
    }

    #[test]
    fn deletes_an_anchored_and_titled_figure_from_its_macro_line() {
        let source = "= Guide\r\n\r\nSee <<inspection,*these instructions*>>.\r\n\r\n[[meter]]\r\n.Gauge position\r\nimage::gauge.png[Gauge]\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nKeep this note.\r\n";
        assert_eq!(
            delete_block(source, 7).unwrap().source,
            "= Guide\r\n\r\nSee <<inspection,*these instructions*>>.\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nKeep this note.\r\n"
        );
    }

    #[test]
    fn deletes_a_titled_paragraph_without_copying_or_changing_its_neighbors() {
        let source = "= Guide\r\n\r\nEarlier.  \r\n\r\n.Removable title\r\n[.note-role]\r\nTwo lines\r\nof text.\r\n\r\nLater.\r\n";
        let edit = delete_block(source, 7).unwrap();
        assert_eq!(edit.label, "paragraph");
        assert_eq!(edit.focus_line, Some(5));
        assert_eq!(edit.source, "= Guide\r\n\r\nEarlier.  \r\n\r\nLater.\r\n");
    }

    #[test]
    fn deletes_a_paragraph_inside_a_quote_and_keeps_its_wrapper() {
        let source =
            "= Guide\n\n[quote, Author]\n____\nFirst.\n\nSecond.\n\nThird.\n____\n\nAfter.\n";
        let edit = delete_block(source, 7).unwrap();
        assert_eq!(edit.focus_line, Some(7));
        assert_eq!(
            edit.source,
            "= Guide\n\n[quote, Author]\n____\nFirst.\n\nThird.\n____\n\nAfter.\n"
        );
    }

    #[test]
    fn deletes_a_page_break_or_thematic_break_from_its_marked_source_line() {
        for (marker, label) in [
            ("[%landscape]\n<<<", "page break"),
            ("'''", "thematic break"),
        ] {
            let source = format!("= Guide\n\nBefore.\n\n{marker}\n\nAfter.\n");
            let edit = delete_block(&source, 5).unwrap();
            assert_eq!(edit.label, label);
            assert_eq!(edit.focus_line, Some(5));
            assert_eq!(edit.source, "= Guide\n\nBefore.\n\nAfter.\n");
        }
    }

    #[test]
    fn honors_original_coordinates_after_hidden_text() {
        let source = "= Guide\n\nifdef::missing[]\nHidden.\nendif::[]\n\nVisible.\n\nKeep.\n";
        assert!(delete_block(source, 4).is_err());
        let edit = delete_block(source, 7).unwrap();
        assert_eq!(
            edit.source,
            "= Guide\n\nifdef::missing[]\nHidden.\nendif::[]\n\nKeep.\n"
        );
    }

    #[test]
    fn refuses_to_break_links_from_surviving_text() {
        let source = "= Guide\n\nSee <<remove-me>>.\n\n[#remove-me]\nTarget.\n";
        let error = delete_block(source, 6).err().unwrap();
        assert!(error.contains("remove-me"), "{error}");
    }

    #[test]
    fn retargets_to_another_anchored_block_and_preserves_every_other_byte() {
        let links = "See <<meter,*the retired gauge*>>, xref:meter[_gauge instructions_], and link:#meter[the picture,title=Gauge note].\r\n\r\n";
        let removed = "[[meter]]\r\n.Retired gauge\r\nimage::old.png[Gauge]\r\n\r\n";
        let remaining = "[[replacement]]\r\n.New gauge\r\nimage::new.png[Gauge]\r\n";
        let source = format!("= Guide\r\n\r\n{links}{removed}{remaining}");
        let preview = preview_delete_block(&source, 7).unwrap();
        assert_eq!(preview.incoming, ["meter"]);
        assert_eq!(preview.surviving_targets, ["replacement"]);
        assert!(retarget_and_delete_block(&source, 7, "meter").is_err());
        let change = retarget_and_delete_block(&source, 7, "replacement").unwrap();
        assert_eq!(
            change.source,
            format!(
                "= Guide\r\n\r\n{}{remaining}",
                links.replace("meter", "replacement")
            )
        );
    }

    #[test]
    fn refuses_an_atomic_removal_when_one_incoming_reference_cannot_be_patched() {
        let source = "= Guide\n\nSee <<meter,the gauge>>.\n\n++++\n<a href=\"#meter\">Raw link</a>\n++++\n\n[[meter]]\n.Gauge\nimage::old.png[Gauge]\n\n[[replacement]]\n== Inspection\n\nKeep this note.\n";
        let preview = preview_delete_block(source, 11).unwrap();
        assert_eq!(preview.incoming, ["meter"]);
        assert_eq!(preview.surviving_targets, ["replacement"]);
        let error = retarget_and_delete_block(source, 11, "replacement")
            .err()
            .unwrap();
        assert!(error.contains("meter"), "{error}");
    }

    #[test]
    fn refuses_to_remove_a_separator_if_the_neighbors_would_merge() {
        let source = "= Guide\n\n* First\n\n'''\n\n* Second\n";
        assert!(delete_block(source, 5).is_err());
    }

    #[test]
    fn deletes_entire_rendered_containers_with_their_metadata() {
        for (contents, label) in [
            (
                "[quote,Guide]\n____\nTwo paragraphs.\n\nSecond paragraph.\n____",
                "quote",
            ),
            ("****\nNested block.\n****", "sidebar"),
            ("[source,rust]\n----\nfn main() {}\n----", "code block"),
            ("* Parent\n** Child", "list"),
            ("[cols=2*]\n|===\n| One | Two\n|===", "table"),
            ("image::figure.svg[Figure]", "image"),
        ] {
            let source = format!("= Guide\n\nEarlier.\n\n.Removable\n{contents}\n\nNext.\n");
            let edit = delete_block(&source, 5).unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(edit.label, label);
            assert_eq!(edit.source, "= Guide\n\nEarlier.\n\nNext.\n");
        }
    }

    #[test]
    fn moves_the_entire_container_and_preserves_every_original_byte() {
        let source = "= Guide\r\n\r\nFirst.  \r\n \r\n.Panel\r\n****\r\nInside.\r\n\r\n* Nested\r\n****\r\n\r\nLast.";
        let moved = move_block(source, 5, BlockDirection::Up).unwrap();
        assert_eq!(moved.focus_line, Some(3));
        assert_eq!(
            moved.source,
            "= Guide\r\n\r\n.Panel\r\n****\r\nInside.\r\n\r\n* Nested\r\n****\r\n \r\nFirst.  \r\n\r\nLast."
        );
    }

    #[test]
    fn moves_code_to_end_with_original_no_final_newline() {
        let source = "Before.\n\n[source,bash]\n----\necho ok\n----\n\nLast.";
        let moved = move_block(source, 5, BlockDirection::Down).unwrap();
        assert_eq!(moved.focus_line, Some(7));
        assert_eq!(
            moved.source,
            "Before.\n\nLast.\n\n[source,bash]\n----\necho ok\n----"
        );
    }

    #[test]
    fn only_moves_between_direct_siblings() {
        let source = "Outside.\n\n____\nFirst.\n\nSecond.\n____\n\nAfter.";
        let moved = move_block(source, 4, BlockDirection::Down).unwrap();
        assert_eq!(moved.focus_line, Some(6));
        assert_eq!(
            moved.source,
            "Outside.\n\n____\nSecond.\n\nFirst.\n____\n\nAfter."
        );
        assert!(move_block(source, 4, BlockDirection::Up).is_err());
        assert!(move_block(source, 6, BlockDirection::Down).is_err());
    }

    #[test]
    fn refuses_opaque_moves_and_removes_only_the_selected_attachment() {
        let hidden = "First.\n\nifdef::missing[]\nHidden.\nendif::[]\n\nSecond.\n";
        assert!(move_block(hidden, 7, BlockDirection::Up).is_err());

        let continued = "* First\n+\n****\nKeep this sidebar.\n****\n* Second\n";
        assert_eq!(
            delete_block(continued, 3).unwrap().source,
            "* First\n* Second\n"
        );
        assert!(move_block(continued, 3, BlockDirection::Up).is_err());
    }

    #[test]
    fn removing_an_anchored_attachment_can_redirect_the_incoming_reference() {
        let source = "Read <<reading,earlier reading>>.\r\n\r\n* First\r\n+\r\n[#reading]\r\n----\r\nRead the meter.\r\n----\r\n+\r\nKeep this note.\r\n* Second\r\n\r\n[#next]\r\n== Next measurement\r\n";
        let deletion = preview_delete_block(source, 7).unwrap();
        assert_eq!(deletion.incoming, ["reading"]);
        assert!(deletion.surviving_targets.iter().any(|id| id == "next"));
        let result = retarget_and_delete_block(source, 7, "next").unwrap();
        assert_eq!(
            result.source,
            "Read <<next,earlier reading>>.\r\n\r\n* First\r\n+\r\nKeep this note.\r\n* Second\r\n\r\n[#next]\r\n== Next measurement\r\n"
        );
    }

    #[test]
    fn refuses_removing_a_container_with_a_linked_descendant() {
        let source = "See link:#keep-me[details].\n\n****\n[#keep-me]\nInside.\n****\n";
        let error = delete_block(source, 3).err().unwrap();
        assert!(error.contains("keep-me"), "{error}");
    }

    #[test]
    fn keeps_callouts_beside_the_code_they_describe() {
        let source =
            "Before.\n\n[source,bash]\n----\necho ok <1>\n----\n<1> Explanation\n\nAfter.\n";
        assert!(delete_block(source, 3).is_err());
        assert!(move_block(source, 3, BlockDirection::Up).is_err());
        assert!(move_block(source, 1, BlockDirection::Down).is_err());
    }

    #[test]
    fn protects_named_footnotes_referenced_in_other_blocks() {
        let source =
            "Define footnote:safety[Wear gloves.] here.\n\nRecall footnote:safety[] again.\n";
        let error = delete_block(source, 1)
            .err()
            .expect("footnote is still used");
        assert!(error.contains("safety"), "{error}");
        assert!(move_block(source, 1, BlockDirection::Down).is_err());
    }
}
