//! Verified structural edits to AsciiDoc sections.

use std::{collections::HashSet, ops::Range, sync::LazyLock};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, IsBlock, SectionBlock, SectionType},
    warnings::WarningType,
};
use regex::Regex;

use crate::{render::{HeadingProjection, SourceLocations, preview_options}, source::LineRange};

pub(crate) struct SectionDeletion {
    pub(crate) source: String,
    pub(crate) title: String,
    pub(crate) focus_line: Option<usize>,
    pub(crate) incoming: Vec<String>,
    pub(crate) surviving_targets: Vec<String>,
    removed_lines: Range<usize>,
}

#[derive(Clone, Copy)]
pub(crate) enum SectionDirection {
    Up,
    Down,
}

#[derive(Clone, Copy)]
pub(crate) enum SectionPlacement {
    Before,
    After,
    Child,
}

impl SectionPlacement {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Before => "Insert section before",
            Self::After => "Insert section after",
            Self::Child => "Insert subsection",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SectionInsertion {
    pub(crate) after_line: usize,
    pub(crate) level: usize,
}

pub(crate) fn insertion_point(
    source: &str,
    heading_line: usize,
    placement: SectionPlacement,
) -> Result<SectionInsertion, String> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let mut matched = sections(&document).filter(|section| {
        section.section_type() != SectionType::Discrete
            && section_line(section, &locations) == Some(heading_line)
    });
    let section = matched.next().ok_or("Choose a section heading in this document.")?;
    if matched.next().is_some() {
        return Err("The section does not have a unique location in this document.".into());
    }
    let (_, lines) = section_range(&locations, source, section.span(), heading_line)
        .ok_or("The section crosses content whose source could not be located.")?;
    let after_line = match placement {
        SectionPlacement::Before => lines.start - 1,
        SectionPlacement::After | SectionPlacement::Child => lines.end - 1,
    };
    let level = section.level() + usize::from(matches!(placement, SectionPlacement::Child));
    if level > 5 {
        return Err("The selected section is already at the deepest heading level.".into());
    }
    Ok(SectionInsertion { after_line, level })
}

pub(crate) struct SectionMove {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
}

pub(crate) fn move_parent_lines(source: &str, heading_line: usize) -> Vec<usize> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let Some(heading) = sections(&document).find(|section| section_line(section, &locations) == Some(heading_line))
    else { return Vec::new() };
    let Some((_, subtree)) = section_range(&locations, source, heading.span(), heading_line)
    else { return Vec::new() };
    let greatest_level = sections(&document)
        .filter(|section| section.section_type() != SectionType::Discrete
            && section_line(section, &locations).is_some_and(|line| subtree.contains(&line)))
        .map(SectionBlock::level)
        .max()
        .unwrap_or(heading.level());
    let depth = greatest_level.saturating_sub(heading.level());
    sections(&document).filter_map(|section| {
        let line = section_line(section, &locations)?;
        (section.section_type() != SectionType::Discrete
            && !subtree.contains(&line)
            && section.level() + 1 + depth <= 5).then_some(line)
    }).collect()
}

pub(crate) fn move_into(
    source: &str,
    heading_line: usize,
    parent_line: usize,
) -> Result<SectionMove, String> {
    move_relative(source, heading_line, parent_line, SectionPlacement::Child)
}

pub(crate) fn promote(source: &str, heading_line: usize) -> Result<SectionMove, String> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let parent = sections(&document).find(|section| {
        section.child_blocks().any(|block| {
            matches!(block, Block::Section(child) if section_line(child, &locations) == Some(heading_line))
        })
    }).and_then(|section| section_line(section, &locations))
        .ok_or("The selected section is already at the top level.")?;
    move_relative(source, heading_line, parent, SectionPlacement::After)
}

fn move_relative(
    source: &str,
    heading_line: usize,
    reference_line: usize,
    placement: SectionPlacement,
) -> Result<SectionMove, String> {
    let (before, options) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&before, source);
    let heading_at = |line| {
        let mut matching = sections(&before).filter(|section| {
            section.section_type() != SectionType::Discrete
                && section_line(section, &locations) == Some(line)
        });
        let section = matching.next()?;
        matching.next().is_none().then_some(section)
    };
    let heading = heading_at(heading_line).ok_or("Choose a section to move.")?;
    let reference = heading_at(reference_line).ok_or("Choose a section to move it to.")?;
    let (moving, moving_lines) = section_range(&locations, source, heading.span(), heading_line)
        .ok_or("The section's complete source could not be located.")?;
    let (destination, _) = section_range(&locations, source, reference.span(), reference_line)
        .ok_or("The destination section's complete source could not be located.")?;
    if moving.contains(&destination.start) {
        return Err("A section cannot be moved into itself or one of its subsections.".into());
    }

    let child = matches!(placement, SectionPlacement::Child);
    let level = reference.level() + usize::from(child);
    let shifted = |level_before: usize| level_before.checked_add_signed(level as isize - heading.level() as isize)
        .filter(|level| *level <= 5);
    let delta = level != heading.level();
    let mut patches = Vec::new();
    if delta {
        for section in sections(&before) {
            let Some(line) = section_line(section, &locations) else { continue };
            if moving_lines.contains(&line) && section.section_type() != SectionType::Discrete {
                let level = shifted(section.level()).ok_or("The move would make a subsection too deep.")?;
                let (range, written) = crate::section_styles::heading_level_patch(&before, source, line, level)?;
                if range.start < moving.start || range.end > moving.end {
                    return Err("A heading’s source crosses the section boundary.".into());
                }
                patches.push((range.start - moving.start..range.end - moving.start, written));
            }
        }
    }
    let mut body = source[moving.clone()].to_owned();
    patches.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, written) in patches {
        body.replace_range(range, &written);
    }

    let mut expected = before.descendant_blocks()
        .filter(|block| !matches!(block, Block::Preamble(_)))
        .collect::<Vec<_>>();
    let position = |section| section_index(&expected, section)
        .ok_or("The section does not have a stable position in the document.");
    let start = position(heading)?;
    let count = section_size(heading);
    let end = match placement {
        SectionPlacement::Before => position(reference)?,
        SectionPlacement::After | SectionPlacement::Child => position(reference)? + section_size(reference),
    };
    let target_at = match placement {
        SectionPlacement::Before => destination.start,
        SectionPlacement::After | SectionPlacement::Child => destination.end,
    };
    verify_setting_boundaries(
        source,
        &options,
        &expected[start.min(end)..(start + count).max(end)],
        [moving.start, moving.end, target_at],
    )?;
    let carried = expected.drain(start..start + count).collect::<Vec<_>>();
    let insertion = if end > start { end - count } else { end };
    expected.splice(insertion..insertion, carried);

    let offset = if target_at >= moving.end {
        target_at - moving.len()
    } else {
        target_at
    };
    let mut edited = source.to_owned();
    edited.replace_range(moving, "");
    let eol = if source[..target_at].rfind('\n')
        .is_some_and(|at| source[..at].ends_with('\r')) { "\r\n" } else { "\n" };
    let mut inserted = String::new();
    let prefix = &edited[..offset];
    if !prefix.ends_with('\n') {
        inserted.push_str(eol);
    }
    if prefix.lines().last().is_some_and(|line| !line.trim().is_empty()) {
        inserted.push_str(eol);
    }
    let focus_line = prefix.bytes().chain(inserted.bytes())
        .filter(|byte| *byte == b'\n').count() + heading_line - moving_lines.start + 1;
    inserted.push_str(&body);
    if offset < edited.len() {
        if !body.ends_with('\n') {
            inserted.push_str(eol);
        }
        if body.lines().last().is_some_and(|line| !line.trim().is_empty()) {
            inserted.push_str(eol);
        }
    }
    edited.insert_str(offset, &inserted);
    if !source.ends_with('\n') {
        edited.truncate(edited.trim_end_matches(['\r', '\n']).len());
    }

    let after = asciidoc_html5::load_with(&edited, &options);
    let updated = after.descendant_blocks()
        .filter(|block| !matches!(block, Block::Preamble(_)))
        .collect::<Vec<_>>();
    if expected.len() != updated.len()
        || !expected.iter().zip(&updated).enumerate().all(|(index, (old, new))| {
            match (old, new) {
                (Block::Section(old), Block::Section(new)) => {
                    let moved = (insertion..insertion + count).contains(&index)
                        && old.section_type() != SectionType::Discrete;
                    let (level, kind, title, id) = section_identity(old);
                    let level = if moved { shifted(level) } else { Some(level) };
                    level.is_some_and(|level| (level, kind, title, id) == section_identity(new))
                }
                (old, new) => old.resolved_context() == new.resolved_context()
                    && old.id() == new.id()
                    && old.span().data().trim_end() == new.span().data().trim_end(),
            }
        })
    {
        return Err("The move would change another block’s structure or link target.".into());
    }
    let updated_locations = SourceLocations::new(&after, &edited);
    let Some(Block::Section(moved)) = updated.get(insertion) else {
        return Err("The moved section could not be located.".into());
    };
    let reference_position = section_index(&expected, reference).ok_or("The destination section could not be located.")?;
    let Some(Block::Section(updated_reference)) = updated.get(reference_position) else {
        return Err("The destination section could not be located.".into());
    };
    let owner = |child| sections(&after).find(|section| {
        section.child_blocks().any(|block| {
            matches!(block, Block::Section(section) if std::ptr::eq(section, child))
        })
    }).map(std::ptr::from_ref);
    let expected_owner = if child { Some(std::ptr::from_ref(updated_reference)) } else { owner(updated_reference) };
    if section_line(moved, &updated_locations) != Some(focus_line) || owner(moved) != expected_owner {
        return Err("The section did not move to the selected position.".into());
    }
    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &original_html, &edited_html) {
        return Err(format!("Moving this section would break a link to “{id}”."));
    }
    Ok(SectionMove { source: edited, focus_line: Some(focus_line) })
}

fn section_size(section: &SectionBlock<'_>) -> usize {
    1 + section.child_blocks().map(|block| 1 + block.descendant_blocks().count()).sum::<usize>()
}

/// A section can temporarily override a setting and restore it before the
/// next section. Moving either side of that boundary is safe if all changed
/// settings have the same resolved values on entry and exit on both sides.
/// Resolve at the actual cuts, including inherited and relative assignments.
fn verify_setting_boundaries(
    source: &str,
    options: &asciidoc_html5::Options,
    affected: &[&Block<'_>],
    mut cuts: [usize; 3],
) -> Result<(), String> {
    let names = affected.iter().filter_map(|block| match block {
        Block::DocumentAttribute(entry) => Some(entry.name().data().to_lowercase()),
        _ => None,
    }).collect::<std::collections::BTreeSet<_>>();
    cuts.sort_unstable();
    if names.is_empty() || cuts[0] == cuts[1] || cuts[1] == cuts[2] {
        return Ok(());
    }
    let settings = |end: usize| {
        let before = asciidoc_html5::load_with(&source[..end], options);
        names.iter().map(|name| before.attribute_value(name)).collect::<Vec<_>>()
    };
    let initial = settings(cuts[0]);
    for boundary in &cuts[1..] {
        let current = settings(*boundary);
        if let Some((name, _)) = names.iter().zip(initial.iter().zip(current.iter()))
            .find(|(_, (left, right))| left != right)
        {
            return Err(format!("Moving this section would change where the “{name}” setting applies."));
        }
    }
    Ok(())
}

pub(crate) fn move_section(
    source: &str,
    heading_line: usize,
    direction: SectionDirection,
) -> Result<SectionMove, String> {
    let (before, options) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&before, source);
    let (first, second) =
        adjacent_sections(before.child_blocks(), &locations, heading_line, direction)
            .ok_or("There is no section at the same level in that direction.")?;
    let checked_range = |section: &SectionBlock<'_>| {
        let heading = section_line(section, &locations)?;
        section_range(&locations, source, section.span(), heading)
    };
    let (first_range, first_lines) = checked_range(first)
        .ok_or("The first section crosses source that does not map directly to this document.")?;
    let (second_range, second_lines) = checked_range(second)
        .ok_or("The second section crosses source that does not map directly to this document.")?;
    if first_range.end != second_range.start {
        return Err("The section boundary includes source that could not be moved safely.".into());
    }

    let first_end = content_end(source, &first_range);
    let second_end = content_end(source, &second_range);
    let separator = &source[first_end..second_range.start];
    let second_body = &source[second_range.start..second_end];
    let mut edited = String::with_capacity(source.len());
    edited.push_str(&source[..first_range.start]);
    edited.push_str(second_body);
    edited.push_str(separator);
    edited.push_str(&source[first_range.start..first_end]);
    edited.push_str(&source[second_end..]);

    let mut expected: Vec<_> = before.descendant_blocks().collect();
    let start =
        section_index(&expected, first).ok_or("The first section has no stable position.")?;
    let middle =
        section_index(&expected, second).ok_or("The second section has no stable position.")?;
    let end = middle
        + 1
        + second
            .child_blocks()
            .map(|child| 1 + child.descendant_blocks().count())
            .sum::<usize>();
    let affected = &mut expected[start..end];
    verify_setting_boundaries(
        source,
        &options,
        affected,
        [first_range.start, second_range.start, second_range.end],
    )?;
    affected.rotate_left(middle - start);

    let after = asciidoc_html5::load_with(&edited, &options);
    let actual: Vec<_> = after.descendant_blocks().collect();
    if expected.len() != actual.len()
        || !expected
            .iter()
            .zip(actual)
            .all(|(original, rendered)| match (original, rendered) {
                (Block::Section(original), Block::Section(rendered)) => {
                    section_identity(original) == section_identity(rendered)
                }
                (original, rendered) => {
                    original.resolved_context() == rendered.resolved_context()
                        && original.id() == rendered.id()
                        && original.span().data().trim_end() == rendered.span().data().trim_end()
                }
            })
    {
        return Err(
            "Moving these sections would change another block’s structure or link target.".into(),
        );
    }

    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &original_html, &edited_html) {
        return Err(format!("Moving this section would break a link to “{id}”."));
    }

    let focus_line = match direction {
        SectionDirection::Up => first_lines.start + heading_line - second_lines.start,
        SectionDirection::Down => {
            let lines = second_body
                .bytes()
                .chain(separator.bytes())
                .filter(|&byte| byte == b'\n')
                .count();
            heading_line + lines
        }
    };
    Ok(SectionMove {
        source: edited,
        focus_line: Some(focus_line),
    })
}

fn adjacent_sections<'a>(
    children: impl Iterator<Item = &'a Block<'a>>,
    locations: &SourceLocations<'_>,
    heading_line: usize,
    direction: SectionDirection,
) -> Option<(&'a SectionBlock<'a>, &'a SectionBlock<'a>)> {
    let siblings: Vec<_> = children
        .filter_map(|block| match block {
            Block::Section(section) if section.section_type() != SectionType::Discrete => {
                Some(section)
            }
            _ => None,
        })
        .collect();
    if let Some(index) = siblings
        .iter()
        .position(|section| section_line(section, locations) == Some(heading_line))
    {
        let pair = match direction {
            SectionDirection::Up => (*siblings.get(index.checked_sub(1)?)?, siblings[index]),
            SectionDirection::Down => (siblings[index], *siblings.get(index + 1)?),
        };
        return (pair.0.level() == pair.1.level()).then_some(pair);
    }
    siblings.into_iter().find_map(|section| {
        adjacent_sections(section.child_blocks(), locations, heading_line, direction)
    })
}

fn section_line(section: &SectionBlock<'_>, locations: &SourceLocations<'_>) -> Option<usize> {
    Some(locations.range(section.section_title_source())?.start)
}

pub(crate) fn complete_section_range(source: &str, heading_line: usize) -> Option<LineRange> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let mut matched = sections(&document).filter(|section| {
        section_line(section, &locations) == Some(heading_line)
    });
    let section = matched.next()?;
    if matched.next().is_some() {
        return None;
    }
    section_range(&locations, source, section.span(), heading_line)?;
    locations.range(section.span())
}

pub(crate) fn keep_heading_destination(
    original: &str,
    edited: &str,
    line: usize,
    id: &str,
) -> Option<(String, String)> {
    if !crate::toc::can_pin_id(id) {
        return None;
    }
    fn heading_at<'a>(document: &'a Document<'a>, source: &str, line: usize) -> Option<&'a SectionBlock<'a>> {
        let locations = SourceLocations::new(document, source);
        let mut matches = document.descendant_blocks().filter_map(|block| {
            let Block::Section(section) = block else { return None };
            (section_line(section, &locations) == Some(line)).then_some(section)
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    let options = preview_options();
    let (before, before_options) = crate::section_styles::load_with_options(original, options.clone());
    if heading_at(&before, original, line)?.id() != Some(id) {
        return None;
    }
    let (after, after_options) = crate::section_styles::load_with_options(edited, options.clone());
    if after.catalog().contains_id(id) {
        return None;
    }
    let old_html = asciidoc_html5::convert_document_with(&before, &before_options);
    let new_html = asciidoc_html5::convert_document_with(&after, &after_options);
    if !broken_targets(&before, &after, &old_html, &new_html).contains(&id) {
        return None;
    }

    let section = heading_at(&after, edited, line)?;
    let authored = edited.lines().nth(line.checked_sub(1)?)?;
    let projection = HeadingProjection::from_span(
        authored, section.section_title_source(), line, section.level() + 1, None,
    )?;
    let anchor = format!(" [[{id}]]");
    let start = std::iter::once(0).chain(edited.match_indices('\n').map(|(index, _)| index + 1))
        .nth(line - 1)?;
    let mut pinned = edited.to_owned();
    pinned.insert_str(start + projection.prefix.len() + projection.text.len(), &anchor);
    let (revised, revised_options) = crate::section_styles::load_with_options(&pinned, options);
    let html = asciidoc_html5::convert_document_with(&revised, &revised_options);
    if heading_at(&revised, &pinned, line)?.id() != Some(id)
        || rendered_ids(&html).filter(|target| *target == id).count() != 1
    {
        return None;
    }
    let suffix = format!("{anchor}{}", projection.suffix);
    Some((pinned, suffix))
}

fn section_index(blocks: &[&Block<'_>], section: &SectionBlock<'_>) -> Option<usize> {
    blocks.iter().position(
        |block| matches!(block, Block::Section(candidate) if std::ptr::eq(candidate, section)),
    )
}

/// Keep the separator in place, including the last content line's terminator.
fn content_end(source: &str, range: &Range<usize>) -> usize {
    let mut end = range.end;
    for line in source[range.clone()].split_inclusive('\n').rev() {
        let content = line.trim_end_matches(['\r', '\n']);
        if !content.trim().is_empty() {
            return end - (line.len() - content.len());
        }
        end -= line.len();
    }
    end
}

pub(crate) fn delete_section(source: &str, heading_line: usize) -> Result<SectionDeletion, String> {
    let deletion = preview_delete_section(source, heading_line)?;
    if let Some(id) = deletion.incoming.first() {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”. Update that link before deleting this section."
        ));
    }
    Ok(deletion)
}

pub(crate) fn preview_delete_section(
    source: &str,
    heading_line: usize,
) -> Result<SectionDeletion, String> {
    let (before, options) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&before, source);
    let mut matching =
        sections(&before).filter(|section| section_line(section, &locations) == Some(heading_line));
    let section = matching
        .next()
        .filter(|_| matching.next().is_none())
        .ok_or("This heading could not be identified as a section in the original document.")?;
    let title = section.section_title_source().data().to_owned();
    let (range, deleted_lines) = section_range(&locations, source, section.span(), heading_line)
        .ok_or("This section crosses source that does not map directly to the current document.")?;
    let deleted_before = deleted_lines.end - deleted_lines.start;
    let mut edited = String::with_capacity(source.len() - range.len());
    edited.push_str(&source[..range.start]);
    edited.push_str(&source[range.end..]);
    let after = asciidoc_html5::load_with(&edited, &options);

    let surviving: Vec<_> = sections(&before)
        .filter(|section| {
            section_line(section, &locations).is_none_or(|line| !deleted_lines.contains(&line))
        })
        .collect();
    let same_sections = surviving
        .iter()
        .copied()
        .map(section_identity)
        .eq(sections(&after).map(section_identity));
    if !same_sections {
        return Err(
            "Deleting this section would change another section’s structure or link target.".into(),
        );
    }

    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    let incoming = broken_targets(&before, &after, &original_html, &edited_html)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let surviving_targets = surviving
        .iter()
        .filter_map(|section| section.id().map(str::to_owned))
        .collect();

    let focus_line = surviving
        .iter()
        .filter_map(|section| section_line(section, &locations))
        .find(|&line| line >= deleted_lines.end)
        .map(|line| line - deleted_before)
        .or_else(|| {
            surviving
                .iter()
                .rev()
                .find_map(|section| section_line(section, &locations))
        });

    Ok(SectionDeletion {
        source: edited,
        title,
        focus_line,
        incoming,
        surviving_targets,
        removed_lines: deleted_lines,
    })
}

pub(crate) fn retarget_and_delete_section(
    source: &str,
    line: usize,
    target: &str,
) -> Result<SectionDeletion, String> {
    let deletion = preview_delete_section(source, line)?;
    if !deletion.surviving_targets.iter().any(|id| id == target) {
        return Err("Choose a heading that will remain in the document.".into());
    }
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let redirected = redirect_local_references(
        &document,
        source,
        &deletion.removed_lines,
        &deletion.incoming,
        target,
    )?;
    delete_section(&redirected, line)
}

pub(crate) fn redirect_local_references(
    document: &Document<'_>,
    source: &str,
    removed_lines: &Range<usize>,
    incoming: &[String],
    target: &str,
) -> Result<String, String> {
    const UNMAPPED: &str = "A reference could not be redirected safely.";
    let destination = format!("#{target}");
    let mut patches = Vec::new();
    for edit in crate::link_edit::source_references(document, source) {
        if removed_lines.contains(&edit.line()) {
            continue;
        }
        let points_to_removed_content = edit
            .href()
            .strip_prefix('#')
            .is_some_and(|id| incoming.iter().any(|incoming| incoming == id));
        if points_to_removed_content {
            let patch = edit
                .destination_patch(source, &destination)
                .ok_or(UNMAPPED)?;
            patches.push(patch);
        }
    }
    patches.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut redirected = source.to_owned();
    let mut previous_start = source.len();
    for (range, value) in patches {
        if range.end > previous_start || redirected.get(range.clone()).is_none() {
            return Err(UNMAPPED.into());
        }
        previous_start = range.start;
        redirected.replace_range(range, &value);
    }
    Ok(redirected)
}

fn sections<'a>(document: &'a Document<'_>) -> impl Iterator<Item = &'a SectionBlock<'a>> + 'a {
    document
        .descendant_blocks()
        .filter_map(|block| match block {
            Block::Section(section) if section.section_type() != SectionType::Discrete => {
                Some(section)
            }
            _ => None,
        })
}

fn section_identity<'a>(
    section: &'a SectionBlock<'a>,
) -> (usize, SectionType, &'a str, Option<&'a str>) {
    (
        section.level(),
        section.section_type(),
        section.section_title_source().data(),
        section.id(),
    )
}

/// Verify every line the parser assigns to the section against the original.
/// A verbatim span can have different byte offsets after line-ending normalization.
fn section_range(
    locations: &SourceLocations<'_>,
    source: &str,
    span: Span<'_>,
    heading_line: usize,
) -> Option<(Range<usize>, Range<usize>)> {
    let range = locations.range(span)?;
    if span.col() != 1 || !(range.start..=range.end).contains(&heading_line) {
        return None;
    }

    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(index, _)| index + 1));
    let start = *starts.get(range.start - 1)?;
    let mut last = range.end + 1;

    // Keep the separator preceding the section. Remove its following blank
    // lines as well so that closing up the gap does not double the spacing.
    while let (Some(&line_start), Some(&line_end)) = (starts.get(last - 1), starts.get(last)) {
        if !source[line_start..line_end].trim().is_empty() {
            break;
        }
        last += 1;
    }
    let end = starts.get(last - 1).copied().unwrap_or(source.len());
    // The span can end immediately before a hidden conditional branch or an
    // expanded include. A matching next source line proves the cut did not
    // stop inside a discontinuity just past the parsed section's last block.
    let remaining = &source[end..];
    if !remaining.trim().is_empty() {
        let next = span.line() + last - range.start;
        if locations.line(next) != Some(last) {
            return None;
        }
    }
    Some((start..end, range.start..last))
}

pub(crate) fn broken_target<'a>(
    before: &'a Document<'_>,
    after: &'a Document<'_>,
    original_html: &'a str,
    edited_html: &'a str,
) -> Option<&'a str> {
    broken_targets(before, after, original_html, edited_html)
        .into_iter()
        .next()
}

pub(crate) fn broken_targets<'a>(
    before: &'a Document<'_>,
    after: &'a Document<'_>,
    original_html: &'a str,
    edited_html: &'a str,
) -> Vec<&'a str> {
    let mut targets = Vec::new();
    for warning in after.warnings() {
        if let WarningType::PossibleInvalidReference(id) = &warning.warning
            && before.catalog().contains_id(id)
            && !after.catalog().contains_id(id)
        {
            targets.push(id.as_ref());
        }
    }

    // Explicit fragment links and passthrough anchors can bypass the parser's
    // cross-reference validation. Check those against the rendered ID sets.
    let original_ids = rendered_ids(original_html).collect::<HashSet<_>>();
    let edited_ids = rendered_ids(edited_html).collect::<HashSet<_>>();
    targets.extend(
        rendered_local_targets(edited_html)
            .filter(|id| original_ids.contains(id) && !edited_ids.contains(id)),
    );
    let mut seen = HashSet::new();
    targets.retain(|id| seen.insert(*id));
    targets
}

pub(crate) fn rendered_local_targets(html: &str) -> impl Iterator<Item = &str> {
    static HREFS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r##"(?i)<a\b[^<>]*?\s+href\s*=\s*(?:"#([^"]+)"|'#([^']+)')"##)
            .expect("valid HTML fragment pattern")
    });
    html_attributes(&HREFS, html)
}

pub(crate) fn rendered_ids(html: &str) -> impl Iterator<Item = &str> {
    static IDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)<[a-z][^<>]*?\s+id\s*=\s*(?:"([^"]+)"|'([^']+)')"#)
            .expect("valid HTML id pattern")
    });
    html_attributes(&IDS, html)
}

pub(crate) fn local_reference_labels(html: &str) -> Vec<(&str, &str)> {
    static LOCAL_LINKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r##"(?is)<a\b[^<>]*?\s+href\s*=\s*(?:"#([^"]+)"|'#([^']+)')[^<>]*>(.*?)</a>"##)
            .expect("valid HTML local link pattern")
    });
    let mut links = LOCAL_LINKS
        .captures_iter(html)
        .filter_map(|capture| {
            let href = capture.get(1).or_else(|| capture.get(2))?.as_str();
            let label = capture.get(3)?.as_str();
            // Link labels on image URLs are governed by the image properties.
            (!label.contains("<img")).then_some((href, label))
        })
        .collect::<Vec<_>>();
    links.sort_unstable();
    links
}

fn html_attributes<'a>(pattern: &Regex, html: &'a str) -> impl Iterator<Item = &'a str> {
    pattern.captures_iter(html).filter_map(|capture| {
        capture
            .get(1)
            .or_else(|| capture.get(2))
            .map(|value| value.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_referenced_heading_keeps_its_address_when_its_visible_text_changes() {
        for (heading, renamed, expected) in [
            ("== Before", "== After", "== After [[_before]]"),
            ("##\tBefore\t##", "##\tAfter\t##", "##\tAfter [[_before]]\t##"),
        ] {
            let original = format!("= Manual\r\n\r\nSee <<_before>>.\r\n\r\n{heading}\r\n\r\nBody.\r\n");
            let edited = original.replace(heading, renamed);
            let pinned = keep_heading_destination(&original, &edited, 5, "_before").unwrap();
            assert_eq!(pinned.0, original.replace(heading, expected));
            let without_link = original.replace("See <<_before>>.", "See the chapter.");
            assert!(keep_heading_destination(&without_link, &without_link.replace(heading, renamed), 5, "_before").is_none());
        }
    }

    #[test]
    fn redirects_section_and_subsection_links_in_one_deletion() {
        let source = "= Guide\r\n\r\nSee <<setup,*the setup*>> and xref:steps[Detailed instructions]. Link: link:#setup[Quick guide].\r\n\r\n[[setup]]\r\n== Setup\r\n\r\nRemove this.\r\n\r\n[[steps]]\r\n=== Detailed instructions\r\n\r\nRemove this too.\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nKeep this.\r\n";
        let preview = preview_delete_section(source, 6).unwrap();
        assert_eq!(preview.surviving_targets, ["inspection"]);
        assert!(preview.incoming.iter().any(|id| id == "setup"));
        assert!(preview.incoming.iter().any(|id| id == "steps"));
        assert!(retarget_and_delete_section(source, 6, "steps").is_err());
        let result = retarget_and_delete_section(source, 6, "inspection").unwrap();
        assert_eq!(
            result.source,
            "= Guide\r\n\r\nSee <<inspection,*the setup*>> and xref:inspection[Detailed instructions]. Link: link:#inspection[Quick guide].\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nKeep this.\r\n"
        );
    }

    #[test]
    fn moves_internally_scoped_settings_but_rejects_leaks_across_either_boundary() {
        let header = "= Guide\r\n:finish: satin\r\n\r\n";
        let first = "== Paint\r\n\r\n:finish: gloss\r\n\r\nUse {finish}.\r\n\r\n:finish: satin\r\n\r\n";
        let next = "== Trim\r\n\r\nRetain {finish}.\r\n\r\n";
        let last = "== Summary\r\n\r\nCheck the {finish} finish.\r\n";
        let original = format!("{header}{first}{next}{last}");
        let moved = move_section(&original, 4, SectionDirection::Down).unwrap();
        assert_eq!(moved.source, format!("{header}{next}{first}{last}"));
        let nested = move_into(&original, 4, 12).unwrap();
        assert_eq!(nested.source, format!("{header}{next}{}{last}", first.replace("== Paint", "=== Paint")));
        let leak = original.replace(":finish: satin\r\n\r\n== Trim", "== Trim");
        assert!(move_section(&leak, 4, SectionDirection::Down).is_err());
        assert!(move_into(&leak, 4, 10).is_err());
        let next_leaks = original.replace("Retain {finish}.", ":finish: matte");
        assert!(move_section(&next_leaks, 4, SectionDirection::Down).is_err());
    }

    #[test]
    fn moves_the_entire_section_before_its_sibling_and_keeps_links() {
        let source = "= Guide\n\nSee <<later-child>>.\n\n[[early]]\n== Early\n\nFirst.\n\n[[late]]\n== Late\n\nSecond.\n\n[[later-child]]\n=== Child\n\nThird.\n";
        let moved = move_section(source, 11, SectionDirection::Up).unwrap();
        assert_eq!(moved.focus_line, Some(6));
        assert_eq!(
            moved.source,
            "= Guide\n\nSee <<later-child>>.\n\n[[late]]\n== Late\n\nSecond.\n\n[[later-child]]\n=== Child\n\nThird.\n\n[[early]]\n== Early\n\nFirst.\n"
        );
    }

    #[test]
    fn moves_into_a_section_at_the_end_without_adding_a_final_newline() {
        let source = "= Guide\r\n\r\n== First\r\n\r\nKeep first.\r\n\r\n== Other\r\n\r\nKeep other.";
        let moved = move_into(source, 3, 7).unwrap();
        assert_eq!(
            moved.source,
            "= Guide\r\n\r\n== Other\r\n\r\nKeep other.\r\n\r\n=== First\r\n\r\nKeep first."
        );
        assert_eq!(moved.focus_line, Some(7));
    }

    #[test]
    fn refuses_to_move_a_section_into_its_descendant() {
        let source = "= Guide\n\n== First\n\n=== Its child\n\nKeep this.\n\n== Other\n";
        assert_eq!(move_parent_lines(source, 3), [9]);
        assert!(move_into(source, 3, 5).is_err());
    }

    #[test]
    fn moves_book_parts_as_units_with_their_chapters() {
        let source = "= Book\r\n:doctype: book\r\n\r\n= First\r\n\r\n== A\r\n\r\nFirst text.\r\n\r\n= Second\r\n\r\n== B\r\n\r\nSecond text.\r\n";
        let moved = move_section(source, 10, SectionDirection::Up).unwrap();
        assert_eq!(moved.focus_line, Some(4));
        assert_eq!(
            moved.source,
            "= Book\r\n:doctype: book\r\n\r\n= Second\r\n\r\n== B\r\n\r\nSecond text.\r\n\r\n= First\r\n\r\n== A\r\n\r\nFirst text.\r\n"
        );
    }

    #[test]
    fn moves_nested_siblings_down_without_touching_their_parent_or_newlines() {
        let source = "= Guide\r\n\r\n== Parent\r\n\r\nIntroduction.\r\n\r\n=== First\r\n\r\nOriginal whitespace.  \r\n\r\n=== Second\r\n\r\nLast body.";
        let moved = move_section(source, 7, SectionDirection::Down).unwrap();
        assert_eq!(moved.focus_line, Some(11));
        assert_eq!(
            moved.source,
            "= Guide\r\n\r\n== Parent\r\n\r\nIntroduction.\r\n\r\n=== Second\r\n\r\nLast body.\r\n\r\n=== First\r\n\r\nOriginal whitespace.  "
        );
    }

    #[test]
    fn refuses_crossing_parent_boundaries_or_exchanging_generated_ids() {
        let source = "= Guide\n\n== One\n\n=== Child\n\nContent.\n\n== Two\n";
        assert!(move_section(source, 5, SectionDirection::Down).is_err());
        let source = "= Guide\n\n== Same\n\nFirst body.\n\n== Same\n\nDistinct second body.\n";
        let error = move_section(source, 3, SectionDirection::Down)
            .err()
            .unwrap();
        assert!(error.contains("link target"), "{error}");
    }

    #[test]
    fn moves_using_original_coordinates_after_hidden_content() {
        let source = "= Guide\n\nifdef::missing[]\n== Hidden\nendif::[]\n\n== First\n\nAlpha.\n\n== Second\n\nBeta.\n";
        assert!(move_section(source, 4, SectionDirection::Down).is_err());
        let moved = move_section(source, 11, SectionDirection::Up).unwrap();
        assert_eq!(moved.focus_line, Some(7));
        assert_eq!(
            moved.source,
            "= Guide\n\nifdef::missing[]\n== Hidden\nendif::[]\n\n== Second\n\nBeta.\n\n== First\n\nAlpha.\n"
        );
    }

    #[test]
    fn deletes_using_original_coordinates_after_hidden_content() {
        let source = "= Guide\n\nifdef::missing[]\n== Hidden\nendif::[]\n\n== First\n\nAlpha.\n\n== Second\n\nBeta.\n";
        let edit = delete_section(source, 7).unwrap();
        assert_eq!(edit.focus_line, Some(7));
        assert_eq!(
            edit.source,
            "= Guide\n\nifdef::missing[]\n== Hidden\nendif::[]\n\n== Second\n\nBeta.\n"
        );
    }

    #[test]
    fn deletes_section_metadata_and_descendants_and_keeps_following_sibling() {
        let source = "= Guide\n\nPreamble.\n\n[[remove-me]]\n[role=example]\n== Remove me\n\nBody.\n\n=== Child\n\nChild body.\n\n[[retain-me]]\n== Keep me\n\nKeep this.\n";
        let edit = delete_section(source, 7).unwrap();
        assert_eq!(edit.title, "Remove me");
        assert_eq!(edit.focus_line, Some(6));
        assert_eq!(
            edit.source,
            "= Guide\n\nPreamble.\n\n[[retain-me]]\n== Keep me\n\nKeep this.\n"
        );
    }

    #[test]
    fn removes_only_the_requested_subsection_and_preserves_line_endings() {
        let source = "= Guide\r\n\r\n== Parent\r\n\r\nNotes.  \r\n\r\n=== Remove me\r\n\r\n// body comment\r\n\r\nRemove this.\r\n\r\n=== Keep me\r\n\r\nKeep this.\r\n\r\n== Another\r\n";
        let edit = delete_section(source, 7).unwrap();
        assert_eq!(edit.focus_line, Some(7));
        assert_eq!(
            edit.source,
            "= Guide\r\n\r\n== Parent\r\n\r\nNotes.  \r\n\r\n=== Keep me\r\n\r\nKeep this.\r\n\r\n== Another\r\n"
        );
    }

    #[test]
    fn explains_when_deleting_would_break_a_surviving_link() {
        for link in [
            "<<target>>",
            "xref:target[]",
            "link:#target[Go]",
            "xref:guide.adoc#target[Go]",
        ] {
            let source = format!(
                "= Guide\n:docname: guide\n\n{link}\n\n== Remove me\n\nA paragraph with [[target]]an anchor.\n"
            );
            let err = delete_section(&source, 6).err().unwrap();
            assert!(err.contains("target"), "{link}: {err}");
        }
    }

    #[test]
    fn refuses_ambiguous_rendered_coordinates() {
        let source = "= Guide\n\nifdef::missing[]\n== Hidden\nendif::[]\n\n== Visible\n\nText.\n";
        assert!(delete_section(source, 4).is_err());
    }

    #[test]
    fn refuses_to_leave_a_hidden_subsection_behind() {
        let source =
            "= Guide\n\n== Remove me\n\nBody.\n\nifdef::missing[]\n=== Hidden child\nendif::[]\n";
        assert!(delete_section(source, 3).is_err());
    }

    #[test]
    fn does_not_silently_reuse_a_deleted_generated_id() {
        let source = "= Guide\n\n== Same title\n\nFirst.\n\n== Same title\n\nSecond.\n";
        let err = delete_section(source, 3).err().unwrap();
        assert!(err.contains("link target"), "{err}");
    }

    #[test]
    fn allows_links_that_will_disappear_with_the_deleted_section() {
        let source = "= Guide\n:toc:\n\n== Previous\n\nPrevious body.\n\n[#remove-me]\n== Remove me\n\n<<remove-me>> links are removed with the section.";
        let edit = delete_section(source, 9).unwrap();
        assert_eq!(edit.focus_line, Some(4));
        assert_eq!(
            edit.source,
            "= Guide\n:toc:\n\n== Previous\n\nPrevious body.\n\n"
        );
    }
}
