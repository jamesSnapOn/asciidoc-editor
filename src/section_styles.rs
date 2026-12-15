//! Source-backed styles for section headings and book parts.
//!
//! PDF supports part numbering, book-level special sections, and generated
//! indexes. The inline HTML editing canvas retains their source and heading
//! structure, but it does not duplicate those publishing behaviors.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock, SectionBlock, SectionType},
    document::InterpretedValue,
    warnings::WarningType,
};

use crate::render::{HeadingProjection, SourceLocations, preview_options};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SectionStyle {
    #[default]
    Normal,
    Discrete,
    Appendix,
    Glossary,
    Bibliography,
    Preface,
    Abstract,
    Acknowledgments,
    Dedication,
    Colophon,
    Index,
    BookPart,
}

impl SectionStyle {
    pub(crate) const ALL: [Self; 12] = [
        Self::Normal,
        Self::Discrete,
        Self::Appendix,
        Self::Glossary,
        Self::Bibliography,
        Self::Preface,
        Self::Abstract,
        Self::Acknowledgments,
        Self::Dedication,
        Self::Colophon,
        Self::Index,
        Self::BookPart,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Normal => "Section",
            Self::Discrete => "Discrete heading",
            Self::Appendix => "Appendix",
            Self::Glossary => "Glossary",
            Self::Bibliography => "Bibliography",
            Self::Preface => "Preface",
            Self::Abstract => "Abstract",
            Self::Acknowledgments => "Acknowledgments",
            Self::Dedication => "Dedication",
            Self::Colophon => "Colophon",
            Self::Index => "Index",
            Self::BookPart => "Book part",
        }
    }

    fn marker(self) -> Option<&'static str> {
        match self {
            Self::Normal | Self::BookPart => None,
            Self::Discrete => Some("discrete"),
            Self::Appendix => Some("appendix"),
            Self::Glossary => Some("glossary"),
            Self::Bibliography => Some("bibliography"),
            Self::Preface => Some("preface"),
            Self::Abstract => Some("abstract"),
            Self::Acknowledgments => Some("acknowledgments"),
            Self::Dedication => Some("dedication"),
            Self::Colophon => Some("colophon"),
            Self::Index => Some("index"),
        }
    }

    fn book_matter(self) -> bool {
        matches!(
            self,
            Self::Acknowledgments | Self::Dedication | Self::Colophon
        )
    }

    fn from_section(section: &SectionBlock<'_>, book: bool) -> Option<Self> {
        match section.declared_style() {
            Some("float") => Some(Self::Discrete),
            Some(name) => Self::ALL
                .into_iter()
                .find(|style| style.marker() == Some(name)),
            None if book && section.level() == 0 => Some(Self::BookPart),
            None => Some(Self::Normal),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SectionSettings {
    pub style: SectionStyle,
    pub title: String,
    /// AsciiDoc section level. `=` is level 0 and `==` is level 1.
    pub level: usize,
    pub heading_line: usize,
    pub keep_with_next: bool,
    pub outline_depth: Option<String>,
    pub hide_in_pdf: Option<bool>,
}

const UNMAPPED: &str = "This heading's source could not be located safely.";
const CHANGED_STRUCTURE: &str = "This style would change another block or its link target.";
const CHANGED_LEVEL_STRUCTURE: &str =
    "This level would change the heading hierarchy or a link target.";

pub(crate) fn read(source: &str, heading_line: usize) -> Option<SectionSettings> {
    let (document, book) = load(source);
    let heading = locate(&document, source, heading_line)?;
    Some(SectionSettings {
        style: SectionStyle::from_section(heading.section, book)?,
        title: heading.section.section_title_source().data().to_owned(),
        level: heading.section.level(),
        heading_line: heading.heading_line,
        keep_with_next: heading.section.has_option("breakable"),
        outline_depth: outline_depth(heading.section).map(str::to_owned),
        hide_in_pdf: (heading.section.section_type() != SectionType::Discrete)
            .then(|| heading.section.has_option("notitle")),
    })
}

pub(crate) fn set_keep_with_next(
    source: &str,
    line: usize,
    enabled: bool,
) -> Result<(String, usize), String> {
    set_heading_option(source, line, "breakable", enabled)
}

pub(crate) fn set_hide_in_pdf(
    source: &str,
    line: usize,
    hidden: bool,
) -> Result<(String, usize), String> {
    set_heading_option(source, line, "notitle", hidden)
}

fn set_heading_option(
    source: &str,
    line: usize,
    option: &str,
    enabled: bool,
) -> Result<(String, usize), String> {
    let (before, options) = load_with_options(source, preview_options());
    let heading = locate(&before, source, line).ok_or(UNMAPPED)?;
    if option == "notitle" && heading.section.section_type() == SectionType::Discrete {
        return Err("The PDF heading visibility setting applies to sections.".into());
    }
    if heading.section.has_option(option) == enabled {
        return Ok((source.to_owned(), heading.heading_line));
    }
    let eol = line_ending(source, heading.heading.start);
    let prefix = &source[heading.metadata.clone()];
    let metadata = if enabled {
        format!("{prefix}[%{option}]{eol}")
    } else {
        remove_heading_option(prefix, option)?
    };
    apply_heading_metadata(
        source,
        &before,
        &options,
        heading,
        &metadata,
        |before, after| {
            after.has_option(option) == enabled
                && same_heading_attributes_except(before, after, Some(option), None)
        },
    )
}

const OUTLINE_LEVELS: &str = "outlinelevels";

fn outline_depth<'a>(section: &'a SectionBlock<'a>) -> Option<&'a str> {
    (section.section_type() != SectionType::Discrete).then(|| {
        section
            .attrlist()
            .and_then(|attributes| attributes.named_attribute(OUTLINE_LEVELS))
            .map_or("", |entry| {
                let value = entry.value();
                if value.is_empty() { "0" } else { value }
            })
    })
}

pub(crate) fn set_outline_depth(
    source: &str,
    line: usize,
    depth: &str,
) -> Result<(String, usize), String> {
    let (before, options) = load_with_options(source, preview_options());
    let heading = locate(&before, source, line).ok_or(UNMAPPED)?;
    let current = outline_depth(heading.section)
        .ok_or("Discrete headings do not appear in PDF bookmarks.")?;
    let depth = depth.trim();
    if depth == current {
        return Ok((source.to_owned(), heading.heading_line));
    }
    if !depth.is_empty()
        && (!depth.bytes().all(|byte| byte.is_ascii_digit())
            || !matches!(depth.parse::<u8>(), Ok(0..=5)))
    {
        return Err("Choose a PDF bookmark depth from 0 to 5 or clear the setting.".into());
    }
    let prefix = &source[heading.metadata.clone()];
    let eol = line_ending(source, heading.heading.start);
    let metadata = change_outline_metadata(prefix, current, depth, eol)?;
    apply_heading_metadata(
        source,
        &before,
        &options,
        heading,
        &metadata,
        |before, after| {
            outline_depth(after) == Some(depth)
                && same_heading_attributes_except(before, after, None, Some(OUTLINE_LEVELS))
        },
    )
}

fn change_outline_metadata(
    prefix: &str,
    current: &str,
    depth: &str,
    eol: &str,
) -> Result<String, String> {
    let mut output = String::new();
    let mut found = false;
    for raw in prefix.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let text = line.trim_end();
        let Some(list) = text
            .strip_prefix('[')
            .and_then(|fields| fields.strip_suffix(']'))
            .filter(|fields| !fields.starts_with('['))
        else {
            output.push_str(raw);
            continue;
        };
        let fields = crate::block_properties::entries(list)?;
        let is_positional = |field: &&str| {
            let field = field.trim_start();
            field.starts_with(['\'', '"']) || !field.contains('=')
        };
        let mut changed = false;
        let mut updated = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            if let Some((name, value)) = field.split_once('=')
                && name.trim() == OUTLINE_LEVELS
            {
                if found || current.is_empty() {
                    return Err(
                        "The heading has multiple or ambiguous PDF bookmark settings.".into(),
                    );
                }
                found = true;
                changed = true;
                if !depth.is_empty() {
                    let start = value.len() - value.trim_start().len();
                    let end = value.trim_end().len().max(start);
                    let trimmed = &value[start..end];
                    let quote = ["\"", "'"]
                        .into_iter()
                        .find(|quote| trimmed.starts_with(quote) && trimmed.ends_with(quote))
                        .unwrap_or("");
                    updated.push(format!(
                        "{name}={}{quote}{depth}{quote}{}",
                        &value[..start],
                        &value[end..]
                    ));
                } else if fields[index + 1..].iter().any(is_positional) {
                    // A named entry still consumes a position. Retain the gap
                    // if deleting the slot could change a following positional.
                    updated.push(String::new());
                }
            } else {
                updated.push((*field).to_owned());
            }
        }
        if !changed {
            output.push_str(raw);
        } else if updated.iter().any(|field| !field.trim().is_empty()) {
            output.push_str(&format!("[{}]{}", updated.join(","), &raw[text.len()..]));
        }
    }
    if !found {
        if !current.is_empty() {
            return Err("The heading's PDF bookmark setting could not be located safely.".into());
        }
        output.push_str(&format!("[{OUTLINE_LEVELS}={depth}]{eol}"));
    }
    Ok(output)
}

fn apply_heading_metadata(
    source: &str,
    before: &Document<'_>,
    options: &asciidoc_html5::Options,
    heading: Heading<'_>,
    metadata: &str,
    matches_change: impl FnOnce(&SectionBlock<'_>, &SectionBlock<'_>) -> bool,
) -> Result<(String, usize), String> {
    let focus = heading.block_line + metadata.lines().count();
    let mut candidate = source.to_owned();
    candidate.replace_range(heading.metadata, metadata);
    let after = asciidoc_html5::load_with(&candidate, options);
    let next = locate(&after, &candidate, focus).ok_or(CHANGED_STRUCTURE)?;
    let original = heading.section;
    let updated = next.section;
    let prior_title = original.section_title_source();
    let next_title = updated.section_title_source();
    let original_line = |line| {
        if line >= next_title.line() {
            line - next_title.line() + prior_title.line()
        } else {
            line
        }
    };
    let updated_membership = section_membership(&after, next_title.line())
        .into_iter()
        .map(|(line, owner)| (original_line(line), owner.map(original_line)));
    if updated.level() != original.level()
        || updated.section_type() != original.section_type()
        || updated.declared_style() != original.declared_style()
        || updated.id() != original.id()
        || updated.roles() != original.roles()
        || updated.anchor_reftext().map(|value| value.data())
            != original.anchor_reftext().map(|value| value.data())
        || next_title.data() != prior_title.data()
        || !matches_change(original, updated)
        || !same_neighbors(before, &after, &[prior_title.line()], &[next_title.line()])
        || !section_membership(before, prior_title.line())
            .into_iter()
            .eq(updated_membership)
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    Ok((candidate, focus))
}

/// Changes only the selected heading's markers. The selected section can
/// change parent, and every other block must keep its enclosing section.
pub(crate) fn change_level(source: &str, line: usize, level: usize) -> Result<String, String> {
    if !(2..=6).contains(&level) {
        return Err("Choose a section level between 1 and 5.".into());
    }
    let (before, options) = load_with_options(source, preview_options());
    let locations = SourceLocations::new(&before, source);
    if before
        .header()
        .title_source()
        .and_then(|span| locations.range(span))
        .is_some_and(|range| range.start == line)
    {
        return Err("The document title keeps its level.".into());
    }
    let heading = locate(&before, source, line).ok_or(UNMAPPED)?;
    let current = heading.section.level() + 1;
    if level == current {
        return Ok(source.to_owned());
    }
    let book = matches!(before.attribute_value("doctype"), InterpretedValue::Value(value) if value == "book");
    let style = SectionStyle::from_section(heading.section, book).ok_or(UNMAPPED)?;
    validate_level(&before, book, level - 1, style)?;
    let span = heading.section.section_title_source();
    let updated = rewrite_markers(source, &heading, level)?;
    let mut candidate = source.to_owned();
    candidate.replace_range(heading.heading, &updated);

    let after = asciidoc_html5::load_with(&candidate, &options);
    let revised =
        locate(&after, &candidate, heading.heading_line).ok_or(CHANGED_LEVEL_STRUCTURE)?;
    let revised_span = revised.section.section_title_source();
    if revised.section.level() != level - 1
        || revised.section.section_type() != heading.section.section_type()
        || revised.section.declared_style() != heading.section.declared_style()
        || revised.section.id() != heading.section.id()
        || revised.section.roles() != heading.section.roles()
        || revised.section.anchor_reftext().map(|value| value.data())
            != heading.section.anchor_reftext().map(|value| value.data())
        || revised_span.data() != span.data()
        || !same_heading_attributes(heading.section, revised.section)
        || !same_neighbors(&before, &after, &[span.line()], &[revised_span.line()])
        || section_membership(&before, span.line())
            != section_membership(&after, revised_span.line())
        || section_level_warnings(&after)
            .any(|warning| !section_level_warnings(&before).any(|previous| previous == warning))
    {
        return Err(CHANGED_LEVEL_STRUCTURE.into());
    }
    Ok(candidate)
}

pub(crate) fn heading_level_patch(
    document: &Document<'_>,
    source: &str,
    line: usize,
    level: usize,
) -> Result<(Range<usize>, String), String> {
    let heading = locate(document, source, line).ok_or(UNMAPPED)?;
    let book = matches!(document.attribute_value("doctype"), InterpretedValue::Value(value) if value == "book");
    let style = SectionStyle::from_section(heading.section, book).ok_or(UNMAPPED)?;
    validate_level(document, book, level, style)?;
    let text = rewrite_markers(source, &heading, level + 1)?;
    Ok((heading.heading, text))
}

fn rewrite_markers(source: &str, heading: &Heading<'_>, level: usize) -> Result<String, String> {
    let current = heading.section.level() + 1;
    let authored = &source[heading.heading.clone()];
    let span = heading.section.section_title_source();
    let title = HeadingProjection::from_span(authored, span, heading.heading_line, current, None)
        .ok_or(UNMAPPED)?;
    let marker = title.prefix.chars().next().ok_or(UNMAPPED)?;
    // The parser reports the effective level, after any scoped leveloffset.
    // Apply the same depth change to the actual markers so the surrounding
    // setting, neighboring headings and any symmetric closing markers survive.
    let spacing = title.prefix.trim_start_matches(marker);
    if spacing.is_empty() || !spacing.chars().all(|c| matches!(c, ' ' | '\t')) {
        return Err(UNMAPPED.into());
    }
    let written = title.prefix.len() - spacing.len();
    let old_marker = &title.prefix[..written];
    let count = marker_count(level, current as i32 - written as i32)?;
    let new_marker = marker.to_string().repeat(count);
    let trimmed_suffix = title.suffix.trim_end_matches([' ', '\t']);
    let ending = &title.suffix[trimmed_suffix.len()..];
    let suffix = trimmed_suffix
        .strip_suffix(old_marker)
        .filter(|prefix| prefix.ends_with([' ', '\t']))
        .map_or_else(
            || title.suffix.clone(),
            |prefix| format!("{prefix}{new_marker}{ending}"),
        );
    Ok(format!("{new_marker}{spacing}{}{suffix}", title.text))
}

fn marker_count(rendered: usize, offset: i32) -> Result<usize, String> {
    let count = rendered as i64 - i64::from(offset);
    if !(1..=6).contains(&count) {
        return Err("The heading depth setting here does not allow that level. Choose a different level or location.".into());
    }
    Ok(count as usize)
}

fn insertion_level_offset(document: &Document<'_>, prefix: &str, at_end: bool) -> i32 {
    fn resolved(document: &Document<'_>) -> i32 {
        match document.attribute_value("leveloffset") {
            InterpretedValue::Value(value) => value.trim().parse().unwrap_or_default(),
            _ => 0,
        }
    }
    if at_end {
        return resolved(document);
    }
    // The final document value may already have been reset. Resolve relative
    // assignments with the same parser at the insertion boundary.
    if prefix.lines().any(|line| {
        line.get(..12).is_some_and(|start| start.eq_ignore_ascii_case(":leveloffset"))
    }) {
        resolved(&load(prefix).0)
    } else {
        0
    }
}

fn section_membership(document: &Document<'_>, changed: usize) -> Vec<(usize, Option<usize>)> {
    fn collect<'a>(
        children: impl Iterator<Item = &'a Block<'a>>,
        owner: Option<usize>,
        changed: usize,
        membership: &mut Vec<(usize, Option<usize>)>,
    ) {
        for block in children {
            let child_owner = match block {
                Block::Section(section) => {
                    let line = section.section_title_source().line();
                    if line != changed {
                        membership.push((line, owner));
                    }
                    Some(line)
                }
                Block::Preamble(_) => owner,
                _ => {
                    membership.push((block.span().line(), owner));
                    owner
                }
            };
            collect(block.child_blocks(), child_owner, changed, membership);
        }
    }
    let mut membership = Vec::new();
    collect(document.child_blocks(), None, changed, &mut membership);
    membership
}

fn section_level_warnings<'a>(
    document: &'a Document<'_>,
) -> impl Iterator<Item = (usize, &'a WarningType)> {
    document.warnings().filter_map(|warning| {
        matches!(
            warning.warning,
            WarningType::Level0SectionHeadingNotSupported
                | WarningType::SectionHeadingLevelSkipped(..)
                | WarningType::SectionHeadingLevelExceedsMaximum(..)
                | WarningType::SectionHeadingLevelOutOfRange(..)
        )
        .then_some((warning.source.line(), &warning.warning))
    })
}

pub(crate) fn available_styles(source: &str, heading_line: usize) -> Vec<SectionStyle> {
    let (document, book) = load(source);
    let Some(heading) = locate(&document, source, heading_line) else {
        return Vec::new();
    };
    let Some(current) = SectionStyle::from_section(heading.section, book) else {
        return Vec::new();
    };
    SectionStyle::ALL
        .into_iter()
        .filter(|&style| {
            if style == current {
                return true;
            }
            if validate_change(&document, &heading, style, book).is_err() {
                return false;
            }
            if style == SectionStyle::Index && !index_at_end(&document, heading.section, book) {
                return false;
            }
            if style == SectionStyle::BookPart && !has_chapter(heading.section) {
                return document
                    .descendant_blocks()
                    .filter_map(|block| match block {
                        Block::Section(next)
                            if next.section_title_source().line()
                                > heading.section.section_title_source().line()
                                && next.level() <= 1 =>
                        {
                            Some(next)
                        }
                        _ => None,
                    })
                    .next()
                    .is_some_and(|next| is_chapter(next));
            }
            true
        })
        .collect()
}

pub(crate) fn apply(
    source: &str,
    heading_line: usize,
    style: SectionStyle,
) -> Result<(String, usize), String> {
    let (document, book) = load(source);
    let heading = locate(&document, source, heading_line).ok_or(UNMAPPED)?;
    let current = SectionStyle::from_section(heading.section, book)
        .ok_or("The heading already uses another authored style.")?;
    if style == current {
        return Ok((source.to_owned(), heading.heading_line));
    }
    validate_change(&document, &heading, style, book)?;
    if style == SectionStyle::Index && !index_at_end(&document, heading.section, book) {
        return Err("Put the generated index after the content it indexes.".into());
    }
    let level = changed_level(heading.section.level(), current, style);
    let eol = line_ending(source, heading.heading.start);
    let metadata = edit_style(
        &source[heading.metadata.clone()],
        heading.section.declared_style(),
        style.marker(),
        eol,
    )?;
    let updated_line = heading.block_line + metadata.bytes().filter(|&byte| byte == b'\n').count();
    let mut candidate = source.to_owned();
    if level != heading.section.level() {
        let updated = rewrite_markers(source, &heading, level + 1)?;
        candidate.replace_range(heading.heading.clone(), &updated);
    }
    candidate.replace_range(heading.metadata.clone(), &metadata);
    let (after, after_book) = load(&candidate);
    let check = locate(&after, &candidate, updated_line).ok_or(CHANGED_STRUCTURE)?;
    if !matches_style(check.section, after_book, level, style)
        || heading.section.section_title_source().data()
            != check.section.section_title_source().data()
        || heading.section.id() != check.section.id()
        || heading.section.roles() != check.section.roles()
        || !same_heading_attributes(heading.section, check.section)
        || !same_neighbors(
            &document,
            &after,
            &[heading.section.section_title_source().line()],
            &[check.section.section_title_source().line()],
        )
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    if style == SectionStyle::BookPart && !has_chapter(check.section) {
        return Err("A book part needs a chapter directly under it.".into());
    }
    validate_level(&after, after_book, level, style)?;
    validate_placement(&after, check.section, after_book, style)?;
    Ok((candidate, updated_line))
}

pub(crate) fn available_new_styles(source: &str) -> Vec<SectionStyle> {
    let (document, book) = load(source);
    SectionStyle::ALL
        .into_iter()
        .filter(|&style| {
            if style == SectionStyle::BookPart {
                return book;
            }
            new_section_placement(source, &document, book, style)
                .is_some_and(|(_, level)| validate_level(&document, book, level, style).is_ok())
        })
        .collect()
}

pub(crate) fn append_special(
    source: &str,
    title: &str,
    style: SectionStyle,
) -> Result<(String, usize), String> {
    let (document, book) = load(source);
    let (after_line, level) = new_section_placement(source, &document, book, style)
        .ok_or("The document has no suitable location for this section style.")?;
    create(source, after_line, level, title, style)
}

fn new_section_placement(
    source: &str,
    document: &Document<'_>,
    book: bool,
    style: SectionStyle,
) -> Option<(usize, usize)> {
    let end = source.lines().count();
    let level = usize::from(!style.book_matter() || !has_parts(document));
    let next_section = match style {
        SectionStyle::Abstract if book => document
            .descendant_blocks()
            .find_map(|block| match block {
                Block::Section(section)
                    if is_chapter(section) && chapter_position(document, section) =>
                {
                    Some(section)
                }
                _ => None,
            })
            .or_else(|| top_level_sections(document).next()),
        SectionStyle::Abstract => {
            let first = top_level_sections(document).next();
            if first.is_some_and(|section| {
                section.level() != 1 || section.declared_style() == Some("abstract")
            }) {
                return None;
            }
            first
        }
        SectionStyle::Dedication | SectionStyle::Acknowledgments => {
            top_level_sections(document).find(|section| section.level() <= level)
        }
        _ => None,
    };
    match next_section {
        None => Some((end, level)),
        Some(section) if section.level() > level => None,
        Some(section) => {
            let line = SourceLocations::new(document, source).line(section.span().line())?;
            let heading = locate(document, source, line)?;
            std::ptr::eq(heading.section, section).then_some((heading.block_line - 1, level))
        }
    }
}

pub(crate) fn create(
    source: &str,
    after_line: usize,
    level: usize,
    title: &str,
    style: SectionStyle,
) -> Result<(String, usize), String> {
    create_section(source, after_line, level, title, style, None, "")
}

pub(crate) fn create_book_part(
    source: &str,
    after_line: usize,
    title: &str,
    first_chapter: &str,
) -> Result<(String, usize), String> {
    create_section(
        source,
        after_line,
        0,
        title,
        SectionStyle::BookPart,
        Some(first_chapter),
        "",
    )
}

pub(crate) fn create_section(
    source: &str,
    after_line: usize,
    level: usize,
    title: &str,
    style: SectionStyle,
    chapter: Option<&str>,
    anchor: &str,
) -> Result<(String, usize), String> {
    let (before, book) = load(source);
    validate_level(&before, book, level, style)?;
    let title = title.trim();
    if title.is_empty() || title.contains(['\n', '\r', '\0']) {
        return Err("Enter a heading on a single line.".into());
    }
    let anchor = anchor.trim();
    if !anchor.is_empty()
        && (!crate::toc::can_pin_id(anchor) || before.catalog().contains_id(anchor))
    {
        return Err("Choose a unique section address.".into());
    }
    if let Some(chapter) = chapter
        && (chapter.trim().is_empty() || chapter.trim().contains(['\n', '\r', '\0']))
    {
        return Err("Enter the first chapter's title on a single line.".into());
    }
    let offset = source
        .split_inclusive('\n')
        .take(after_line)
        .map(str::len)
        .sum::<usize>();
    let eol = line_ending(source, offset);
    let before_text = &source[..offset];
    let rest = &source[offset..];
    let mut addition = String::new();
    if !before_text.is_empty() {
        if !before_text.ends_with('\n') {
            addition.push_str(eol);
        }
        if before_text
            .lines()
            .last()
            .is_some_and(|line| !line.trim().is_empty())
        {
            addition.push_str(eol);
        }
    }
    if let Some(marker) = style.marker() {
        addition.push_str(&format!("[{marker}]{eol}"));
    }
    if !anchor.is_empty() {
        addition.push_str(&format!("[[{anchor}]]{eol}"));
    }
    let heading_line = before_text
        .bytes()
        .chain(addition.bytes())
        .filter(|&byte| byte == b'\n')
        .count()
        + 1;
    let depth_offset = insertion_level_offset(&before, before_text, rest.is_empty());
    let count = marker_count(level + 1, depth_offset)?;
    addition.push_str(&format!("{} {title}", "=".repeat(count)));
    if let Some(chapter) = chapter {
        let count = marker_count(2, depth_offset)?;
        addition.push_str(&format!("{eol}{eol}{} {}", "=".repeat(count), chapter.trim()));
    }
    if !rest.is_empty() || source.ends_with('\n') {
        addition.push_str(eol);
    }
    if rest
        .lines()
        .next()
        .is_some_and(|line| !line.trim().is_empty())
    {
        addition.push_str(eol);
    }
    let mut candidate = source.to_owned();
    candidate.insert_str(offset, &addition);
    let (after, after_book) = load(&candidate);
    let heading = locate(&after, &candidate, heading_line)
        .ok_or("The heading cannot be inserted at this location.")?;
    if !matches_style(heading.section, after_book, level, style)
        || heading.section.section_title_source().data() != title
        || !anchor.is_empty() && heading.section.id() != Some(anchor)
    {
        return Err("The heading cannot be inserted at this location or level.".into());
    }
    validate_placement(&after, heading.section, after_book, style)?;
    if style == SectionStyle::BookPart && !has_chapter(heading.section) {
        return Err("Add a first chapter with the new book part.".into());
    }
    if style == SectionStyle::Index && !index_at_end(&after, heading.section, after_book) {
        return Err("Put the generated index after the content it indexes.".into());
    }
    let mut inserted = vec![heading.section.section_title_source().line()];
    if chapter.is_some() {
        let nested = locate(&after, &candidate, heading_line + 2)
            .ok_or("The new book part did not contain its first chapter.")?;
        if !is_chapter(nested.section) {
            return Err("The new book part did not contain its first chapter.".into());
        }
        inserted.push(nested.section.section_title_source().line());
    }
    if !same_neighbors(&before, &after, &[], &inserted) {
        return Err(CHANGED_STRUCTURE.into());
    }
    Ok((candidate, heading_line))
}

fn load(source: &str) -> (Document<'static>, bool) {
    let (document, _) = load_with_options(source, preview_options());
    let book = matches!(document.attribute_value("doctype"), InterpretedValue::Value(value) if value == "book");
    (document, book)
}

/// Honor the authored publishing doctype for the structurally supported book
/// headings. The caller also receives the corresponding renderer options.
pub(crate) fn load_with_options(
    source: &str,
    options: asciidoc_html5::Options,
) -> (Document<'static>, asciidoc_html5::Options) {
    let document = asciidoc_html5::load_with(source, &options);
    let book = document
        .header()
        .attributes()
        .filter(|entry| entry.name().data().eq_ignore_ascii_case("doctype"))
        .last()
        .is_some_and(
            |entry| matches!(entry.value(), InterpretedValue::Value(value) if value == "book"),
        );
    if book
        && !matches!(document.attribute_value("doctype"), InterpretedValue::Value(value) if value == "book")
    {
        let options = options.doctype("book");
        (asciidoc_html5::load_with(source, &options), options)
    } else {
        (document, options)
    }
}

struct Heading<'a> {
    section: &'a SectionBlock<'a>,
    block_line: usize,
    heading_line: usize,
    metadata: Range<usize>,
    heading: Range<usize>,
}

fn locate<'a>(document: &'a Document<'_>, source: &str, line: usize) -> Option<Heading<'a>> {
    let locations = SourceLocations::new(document, source);
    let mut candidates = document.descendant_blocks().filter_map(|block| {
        let Block::Section(section) = block else {
            return None;
        };
        let heading = section.section_title_source();
        let heading_line = locations.range(heading)?.start;
        let block_start = section.span().line();
        let block_line = locations.line(block_start)?;
        if line != block_line && line != heading_line {
            return None;
        }
        let span_lines = heading.line().checked_sub(block_start)?;
        if !(0..=span_lines)
            .all(|offset| locations.line(block_start + offset) == Some(block_line + offset))
        {
            return None;
        }
        let mut lines = source.split_inclusive('\n');
        let start = lines
            .by_ref()
            .take(block_line - 1)
            .map(str::len)
            .sum::<usize>();
        let title_start = start
            + lines
                .by_ref()
                .take(heading_line.checked_sub(block_line)?)
                .map(str::len)
                .sum::<usize>();
        let title = lines.next()?.trim_end_matches(['\r', '\n']);
        Some(Heading {
            section,
            block_line,
            heading_line,
            metadata: start..title_start,
            heading: title_start..title_start + title.len(),
        })
    });
    let selected = candidates.next()?;
    candidates.next().is_none().then_some(selected)
}

fn changed_level(level: usize, original: SectionStyle, requested: SectionStyle) -> usize {
    if requested == SectionStyle::BookPart {
        0
    } else if original == SectionStyle::BookPart && requested == SectionStyle::Normal {
        1
    } else {
        level
    }
}

fn validate_change(
    document: &Document<'_>,
    heading: &Heading<'_>,
    style: SectionStyle,
    book: bool,
) -> Result<(), String> {
    let current = SectionStyle::from_section(heading.section, book).ok_or(UNMAPPED)?;
    if current == SectionStyle::BookPart && (style == SectionStyle::Abstract || style.book_matter())
    {
        return Err("Add this heading separately to preserve the part and its chapters.".into());
    }
    let level = changed_level(heading.section.level(), current, style);
    validate_level(document, book, level, style)?;
    validate_placement(document, heading.section, book, style)?;
    if style == SectionStyle::Index && heading.section.child_blocks().next().is_some() {
        return Err("The publishing converter generates the index. Use an empty section so authored content is kept visible.".into());
    }
    if style == SectionStyle::Discrete && heading.section.child_blocks().any(|block| matches!(block, Block::Section(section) if section.section_type() != SectionType::Discrete)) {
        return Err("This section contains subheadings. Move them before converting it to a discrete heading.".into());
    }
    Ok(())
}

fn validate_level(
    document: &Document<'_>,
    book: bool,
    level: usize,
    style: SectionStyle,
) -> Result<(), String> {
    let valid = match style {
        SectionStyle::BookPart => book && level == 0,
        SectionStyle::Preface => book && level <= 1,
        SectionStyle::Abstract => {
            let article = !document
                .header()
                .attributes()
                .filter(|entry| entry.name().data().eq_ignore_ascii_case("doctype"))
                .last()
                .is_some_and(|entry| matches!(entry.value(), InterpretedValue::Value(value) if value == "manpage"));
            (book || article) && (level == 1 || book && level == 0 && has_parts(document))
        }
        SectionStyle::Acknowledgments | SectionStyle::Dedication | SectionStyle::Colophon => {
            book && level == usize::from(!has_parts(document))
        }
        SectionStyle::Appendix
        | SectionStyle::Glossary
        | SectionStyle::Bibliography
        | SectionStyle::Index => level == 1 || book && level == 0,
        SectionStyle::Discrete => level <= 5,
        SectionStyle::Normal => (1..=5).contains(&level),
    };
    if valid {
        Ok(())
    } else if !book
        && (matches!(style, SectionStyle::BookPart | SectionStyle::Preface) || style.book_matter())
    {
        Err("Choose the Book document type to use this heading style.".into())
    } else {
        Err("This heading style needs a different section level.".into())
    }
}

fn top_level_sections<'a>(
    document: &'a Document<'_>,
) -> impl Iterator<Item = &'a SectionBlock<'a>> {
    document.child_blocks().filter_map(|block| match block {
        Block::Section(section) if section.section_type() != SectionType::Discrete => Some(section),
        _ => None,
    })
}

fn is_part(section: &SectionBlock<'_>) -> bool {
    section.level() == 0 && section.declared_style().is_none()
}

pub(crate) fn is_part_intro_site(document: &Document<'_>, target: &Block<'_>) -> bool {
    if !matches!(document.attribute_value("doctype"), InterpretedValue::Value(value) if value == "book")
    {
        return false;
    }
    top_level_sections(document).filter(|section| is_part(section)).any(|part| {
        let mut children = part.child_blocks().filter(|block| {
            !matches!(block, Block::DocumentAttribute(_)) && block.raw_context().as_ref() != "comment"
        });
        children.next().is_some_and(|block| std::ptr::eq(block, target))
            && children.next().is_some_and(|block| {
                matches!(block, Block::Section(next) if next.level() == 1 && next.section_type() != SectionType::Discrete)
            })
    })
}

fn has_parts(document: &Document<'_>) -> bool {
    top_level_sections(document).any(is_part)
}

fn is_section(block: &Block<'_>) -> bool {
    matches!(block, Block::Section(section) if section.section_type() != SectionType::Discrete)
}

fn chapter_position(document: &Document<'_>, chapter: &SectionBlock<'_>) -> bool {
    top_level_sections(document).any(|section| {
        std::ptr::eq(section, chapter)
            || is_part(section)
                && section.child_blocks().any(
                    |block| matches!(block, Block::Section(child) if std::ptr::eq(child, chapter)),
                )
    })
}

fn validate_placement(
    document: &Document<'_>,
    section: &SectionBlock<'_>,
    book: bool,
    style: SectionStyle,
) -> Result<(), String> {
    if style == SectionStyle::Abstract {
        if book && !chapter_position(document, section) {
            return Err("A book abstract needs to be placed as a chapter.".into());
        }
        if !book
            && !top_level_sections(document)
                .next()
                .is_some_and(|first| std::ptr::eq(first, section))
        {
            return Err("The abstract must be the first section of the article.".into());
        }
    } else if style.book_matter() {
        if !top_level_sections(document).any(|peer| std::ptr::eq(peer, section)) {
            return Err("Place this section at the top level, outside the book's chapters.".into());
        }
        if section.child_blocks().any(is_section) {
            return Err("Move the headings inside this section before changing its style.".into());
        }
    }
    Ok(())
}

fn is_chapter(section: &SectionBlock<'_>) -> bool {
    section.level() == 1 && matches!(section.declared_style(), None | Some("abstract"))
}

fn has_chapter(section: &SectionBlock<'_>) -> bool {
    section
        .child_blocks()
        .any(|block| matches!(block, Block::Section(child) if is_chapter(child)))
}

fn index_at_end(document: &Document<'_>, index: &SectionBlock<'_>, book: bool) -> bool {
    let next = document.descendant_blocks().find_map(|block| match block {
        Block::Section(next)
            if next.section_type() != SectionType::Discrete
                && next.section_title_source().line() > index.section_title_source().line() =>
        {
            Some(next)
        }
        _ => None,
    });
    let Some(next) = next else { return true };
    book && index.level() == 1 && next.level() == 0 && document.child_blocks().any(|block| {
        let Block::Section(part) = block else { return false };
        part.level() == 0 && part.declared_style().is_none() && part.child_blocks().any(|block| {
            matches!(block, Block::Section(child) if child.section_title_source().line() == index.section_title_source().line())
        })
    })
}

fn matches_style(
    section: &SectionBlock<'_>,
    book: bool,
    level: usize,
    style: SectionStyle,
) -> bool {
    section.level() == level
        && SectionStyle::from_section(section, book) == Some(style)
        && (style != SectionStyle::Discrete || section.section_type() == SectionType::Discrete)
        && (style != SectionStyle::Appendix
            || level != 1
            || section.section_type() == SectionType::Appendix)
}

fn line_ending(source: &str, offset: usize) -> &'static str {
    if source[offset..]
        .find('\n')
        .map(|at| offset + at)
        .or_else(|| source[..offset].rfind('\n'))
        .is_some_and(|at| source[..at].ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    }
}

fn edit_style(
    metadata: &str,
    existing: Option<&str>,
    requested: Option<&str>,
    eol: &str,
) -> Result<String, String> {
    let Some(existing) = existing else {
        return Ok(requested.map_or_else(
            || metadata.to_owned(),
            |style| format!("{metadata}[{style}]{eol}"),
        ));
    };
    let mut located = None;
    let mut comment = None;
    let mut offset = 0;
    for raw in metadata.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_end();
        if trimmed.len() >= 4 && trimmed.bytes().all(|byte| byte == b'/') {
            if comment == Some(trimmed) {
                comment = None;
            } else if comment.is_none() {
                comment = Some(trimmed);
            }
        } else if comment.is_none()
            && let Some(token) = style_token(line, existing)
            && located.replace((offset, raw, line, token)).is_some()
        {
            return Err("This heading has more than one declaration for its style.".into());
        }
        offset += raw.len();
    }
    let (offset, raw, line, token) = located.ok_or(UNMAPPED)?;
    let mut result = metadata.to_owned();
    let rest = &line[token.end..];
    let range = if requested.is_none() && rest.trim() == "]" {
        offset..offset + raw.len()
    } else if requested.is_none() && rest.trim_start().starts_with(',') {
        // Keep the remaining items in their authored positions.
        offset + token.start..offset + token.end + (rest.len() - rest.trim_start().len())
    } else {
        offset + token.start..offset + token.end
    };
    result.replace_range(range, requested.unwrap_or_default());
    Ok(result)
}

fn remove_heading_option(metadata: &str, option: &str) -> Result<String, String> {
    use crate::block_properties::{BlockMarker, remove_marker_from_attributes};
    let mut updated = String::new();
    let mut comment = None;
    for raw in metadata.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_end();
        if trimmed.len() >= 4 && trimmed.bytes().all(|byte| byte == b'/') {
            if comment == Some(trimmed) {
                comment = None;
            } else if comment.is_none() {
                comment = Some(trimmed);
            }
        } else if comment.is_none()
            && let Some(fields) = trimmed
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            && fields.contains(option)
        {
            let fields = remove_marker_from_attributes(fields, BlockMarker::Option(option))?;
            if !fields.is_empty() {
                updated.push_str(&format!("[{fields}]{}", &raw[trimmed.len()..]));
            }
            continue;
        }
        updated.push_str(raw);
    }
    Ok(updated)
}

fn style_token(line: &str, style: &str) -> Option<Range<usize>> {
    let text = line.trim_start();
    let fields = text.strip_prefix('[')?.trim_end().strip_suffix(']')?;
    let start = line.len() - text.len() + 1;
    if let Some(quote @ ('\'' | '"')) = fields.chars().next() {
        let closing = fields[1..].find(quote)? + 1;
        return (&fields[1..closing] == style).then_some(start..start + closing + 1);
    }
    let rest = fields.strip_prefix(style)?;
    (rest.is_empty()
        || rest.starts_with(['#', '.', '%', ','])
        || rest.trim_start().starts_with(','))
    .then_some(start..start + style.len())
}

fn same_heading_attributes(before: &SectionBlock<'_>, after: &SectionBlock<'_>) -> bool {
    same_heading_attributes_except(before, after, None, None)
}

fn same_heading_attributes_except(
    before: &SectionBlock<'_>,
    after: &SectionBlock<'_>,
    changed_option: Option<&str>,
    changed_attribute: Option<&str>,
) -> bool {
    fn options<'a>(heading: &'a SectionBlock<'a>) -> impl Iterator<Item = &'a str> {
        heading
            .attrlist()
            .into_iter()
            .flat_map(|attributes| attributes.options())
    }
    fn named<'a>(heading: &'a SectionBlock<'a>) -> impl Iterator<Item = (&'a str, &'a str)> {
        heading
            .attrlist()
            .into_iter()
            .flat_map(|attributes| attributes.attributes())
            .filter_map(|attribute| Some((attribute.name()?, attribute.value())))
    }
    let unchanged_option = |&option: &&str| changed_option != Some(option);
    let unchanged_attribute = |&(name, _): &(&str, &str)| {
        changed_attribute != Some(name)
            && (changed_option.is_none() || !matches!(name, "opts" | "options"))
    };
    options(before)
        .filter(unchanged_option)
        .eq(options(after).filter(unchanged_option))
        && named(before)
            .filter(unchanged_attribute)
            .eq(named(after).filter(unchanged_attribute))
}

fn same_neighbors(
    before: &Document<'_>,
    after: &Document<'_>,
    old: &[usize],
    new: &[usize],
) -> bool {
    fn stable<'a>(
        document: &'a Document<'_>,
        changed: &'a [usize],
    ) -> impl Iterator<Item = &'a Block<'a>> {
        document
            .descendant_blocks()
            .filter(move |block| match block {
                Block::Preamble(_) => false,
                Block::Section(section) => {
                    !changed.contains(&section.section_title_source().line())
                }
                _ => true,
            })
    }
    let mut original = stable(before, old);
    let mut updated = stable(after, new);
    loop {
        match (original.next(), updated.next()) {
            (None, None) => return true,
            (Some(Block::Section(a)), Some(Block::Section(b)))
                if a.level() == b.level()
                    && a.id() == b.id()
                    && a.declared_style() == b.declared_style()
                    && a.section_title_source().data() == b.section_title_source().data() =>
            {
                continue;
            }
            (Some(a), Some(b))
                if a.resolved_context() == b.resolved_context()
                    && a.id() == b.id()
                    && a.span().data().trim_end() == b.span().data().trim_end() =>
            {
                continue;
            }
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_and_resets_pagination_without_changing_the_heading_or_its_anchor() {
        for style in ["[.check]\r\n", "[discrete.check]\r\n"] {
            let source = format!(
                "= Guide\r\n\r\nRead <<result,the finding>>.\r\n\r\n[[result,The result]]\r\n{style}== Test results  \r\n\r\nKeep this note.\r\n"
            );
            let (changed, line) = set_keep_with_next(&source, 7, true).unwrap();
            assert_eq!(
                changed,
                source.replace("== Test results", "[%breakable]\r\n== Test results")
            );
            assert_eq!(line, 8);
            assert!(read(&changed, line).unwrap().keep_with_next);
            assert_eq!(
                set_keep_with_next(&changed, line, false).unwrap(),
                (source, 7)
            );
        }
    }

    #[test]
    fn clears_only_the_imported_pagination_option() {
        let source = "= Guide\r\n\r\n[discrete%custom, opts='other,breakable', role='check']  \r\n== Test results\r\n\r\nKeep this note.\r\n";
        let (updated, line) = set_keep_with_next(source, 4, false).unwrap();
        assert_eq!(updated, source.replace("other,breakable", "other"));
        assert_eq!(line, 4);
        assert!(!read(&updated, line).unwrap().keep_with_next);
    }

    #[test]
    fn hides_only_the_pdf_section_heading_and_preserves_its_metadata() {
        let source = "= Guide\r\n\r\n[[inspection,Panel inspection]]\r\n[.instructions, opts='breakable,notitle', outlinelevels=2]  \r\n== Inspection  \r\n\r\nCheck it.\r\n\r\n== Retest\r\n\r\nRead <<inspection>>.\r\n";
        let settings = read(source, 5).unwrap();
        assert_eq!(settings.hide_in_pdf, Some(true));
        assert_eq!(
            set_hide_in_pdf(source, 5, true).unwrap(),
            (source.into(), 5)
        );
        let expected = source.replace("breakable,notitle", "breakable");
        let (shown, line) = set_hide_in_pdf(source, 5, false).unwrap();
        assert_eq!(shown, expected);
        let settings = read(&shown, line).unwrap();
        assert_eq!(settings.hide_in_pdf, Some(false));
        assert!(settings.keep_with_next);
        assert_eq!(settings.outline_depth.as_deref(), Some("2"));
        let (hidden, line) = set_hide_in_pdf(&shown, line, true).unwrap();
        assert_eq!(
            hidden,
            expected.replace("== Inspection", "[%notitle]\r\n== Inspection")
        );
        assert_eq!(
            set_hide_in_pdf(&hidden, line, false).unwrap(),
            (expected, 5)
        );
        let discrete = "= Guide\n\n[discrete]\n== Procedure\n";
        assert_eq!(read(discrete, 4).unwrap().hide_in_pdf, None);
        assert!(set_hide_in_pdf(discrete, 4, true).is_err());
    }

    #[test]
    fn resolves_and_replaces_the_selected_section_bookmark_depth() {
        let source = "= Guide\r\n:branch-depth: 2\r\n:outlinelevels: 1\r\n\r\n[#inspect]\r\n[.inspection, outlinelevels=\"{branch-depth}\", reftext='Inspection, manual']  \r\n== Inspect  \r\n\r\nCheck it.\r\n\r\n=== Connections\r\n\r\nRead <<inspect>>.\r\n";
        assert_eq!(read(source, 7).unwrap().outline_depth.as_deref(), Some("2"));
        assert_eq!(
            set_outline_depth(source, 7, "2").unwrap(),
            (source.into(), 7)
        );
        let (updated, line) = set_outline_depth(source, 7, "3").unwrap();
        assert_eq!(
            updated,
            source.replace("outlinelevels=\"{branch-depth}\"", "outlinelevels=\"3\"")
        );
        assert_eq!(line, 7);
        assert_eq!(
            read(&updated, line).unwrap().outline_depth.as_deref(),
            Some("3")
        );
        let without_override = source.replace(" outlinelevels=\"{branch-depth}\",", "");
        assert_eq!(
            set_outline_depth(&updated, line, "").unwrap(),
            (without_override.clone(), line)
        );
        assert_eq!(
            read(&without_override, line)
                .unwrap()
                .outline_depth
                .as_deref(),
            Some("")
        );
        let (hidden, hidden_line) = set_outline_depth(&without_override, line, "0").unwrap();
        assert_eq!(
            hidden,
            without_override.replace("== Inspect", "[outlinelevels=0]\r\n== Inspect")
        );
        assert_eq!(hidden_line, 8);
        assert_eq!(
            set_outline_depth(&hidden, hidden_line, "").unwrap(),
            (without_override, line)
        );
        assert!(set_outline_depth(source, line, "6").is_err());
    }

    #[test]
    fn heading_level_changes_respect_scoped_offsets_and_authored_markers() {
        for (offset, parent, child, promoted) in [
            ("+1", "= Parent", "==  Inspection  ==  ", "=  Inspection  =  "),
            ("-1", "### Parent", "####  Inspection  ####  ", "###  Inspection  ###  "),
        ] {
            let source = format!("= Guide\r\n:leveloffset: {offset}\r\n\r\n{parent}\r\n\r\n[[check]]\r\n{child}\r\n\r\nKeep this.\r\n");
            let updated = change_level(&source, 7, 2).unwrap();
            assert_eq!(updated, source.replace(child, promoted));
            assert_eq!(change_level(&updated, 7, 3).unwrap(), source);
        }
        assert!(marker_count(2, 2).is_err());
        assert!(marker_count(6, -1).is_err());
    }

    #[test]
    fn a_new_heading_uses_the_offset_at_its_insertion_point_before_a_reset() {
        let source = "= Guide\r\n\r\n== Parent\r\n\r\n:leveloffset: +1\r\n\r\n== Inspection\r\n\r\n:leveloffset!:\r\n\r\n== Finish\r\n";
        let (updated, line) = create(source, 8, 2, "Service", SectionStyle::Normal).unwrap();
        assert_eq!(updated, source.replace(":leveloffset!:", "== Service\r\n\r\n:leveloffset!:"));
        assert_eq!(line, 9);
        assert_eq!(read(&updated, line).unwrap().level, 2);
        assert_eq!(read(&updated, 13).unwrap().level, 1);
    }

    #[test]
    fn promoting_a_hash_heading_preserves_both_markers_and_its_inline_anchor() {
        let source = "# Guide #\r\n\r\nSee <<wiring>>.\r\n\r\n## Installation ##\r\n\r\n###\t*Check* the wiring [[wiring]]\t###\r\n\r\nKeep this note.\r\n";
        let promoted = change_level(source, 7, 2).unwrap();
        assert_eq!(
            promoted,
            source.replace(
                "###\t*Check* the wiring [[wiring]]\t###",
                "##\t*Check* the wiring [[wiring]]\t##"
            )
        );
        assert!(change_level(source, 5, 4).is_err());
        assert!(change_level(source, 1, 2).is_err());
    }

    #[test]
    fn a_deep_hash_heading_can_be_promoted_without_exceeding_the_depth_limit() {
        let source = "# Guide\n\n## First\n\n### Second\n\n#### Third\n\n##### Fourth\n\n###### Fifth ######\n\nDetails.\n";
        assert_eq!(
            change_level(source, 11, 5).unwrap(),
            source.replace("###### Fifth ######", "##### Fifth #####")
        );
        assert!(change_level(source, 11, 7).is_err());
        assert!(change_level(source, 3, 3).is_err());
    }

    #[test]
    fn appends_and_replaces_styles_without_rewriting_heading_source_or_metadata() {
        let source = "= Guide\r\n\r\n[[detail]]\r\n[.key%unnumbered,reftext=Details]\r\n== *Details*  \r\n\r\nWords.\r\n\r\n== Neighbor\r\n\r\nKeep this.\r\n";
        let (appendix, line) = apply(source, 3, SectionStyle::Appendix).unwrap();
        assert_eq!(
            appendix,
            source.replace("== *Details*", "[appendix]\r\n== *Details*")
        );
        assert_eq!(line, 6);
        assert_eq!(read(&appendix, line).unwrap().style, SectionStyle::Appendix);
        let (glossary, line) = apply(&appendix, line, SectionStyle::Glossary).unwrap();
        assert_eq!(glossary, appendix.replace("[appendix]", "[glossary]"));
        let (ordinary, line) = apply(&glossary, line, SectionStyle::Normal).unwrap();
        assert_eq!(ordinary, source);
        assert_eq!(line, 5);
    }

    #[test]
    fn edits_a_compact_legacy_float_and_keeps_anchor_roles_and_options() {
        let source =
            "= Guide\n\n[float#floating.important%unnumbered,reftext=Detail]\n== Note\n\nBody.\n";
        assert_eq!(read(source, 3).unwrap().style, SectionStyle::Discrete);
        let (updated, _) = apply(source, 4, SectionStyle::Bibliography).unwrap();
        assert_eq!(updated, source.replace("float#", "bibliography#"));
        assert_eq!(
            apply(&updated, 4, SectionStyle::Normal).unwrap().0,
            source.replace("float#", "#")
        );
    }

    #[test]
    fn offers_preface_only_for_books_and_reserves_generated_index_for_empty_sections() {
        let source = "= Guide\n\n== Existing\n\nDo not discard.\n\n== Index\n";
        assert!(!available_styles(source, 3).contains(&SectionStyle::Preface));
        assert!(!available_styles(source, 3).contains(&SectionStyle::Index));
        assert!(available_styles(source, 7).contains(&SectionStyle::Index));
        let source = source.replace("= Guide\n", "= Guide\n:doctype: book\n");
        assert!(available_styles(&source, 4).contains(&SectionStyle::Preface));
    }

    #[test]
    fn creates_a_book_part_and_first_chapter_without_moving_another_heading() {
        let source = "= Book\r\n:doctype: book\r\n\r\n== Existing\r\n\r\nBody.\r\n";
        let (updated, line) = create_book_part(source, 6, "Part Two", "New chapter").unwrap();
        assert!(updated.starts_with(source));
        assert!(updated.ends_with("\r\n= Part Two\r\n\r\n== New chapter\r\n"));
        assert_eq!(read(&updated, line).unwrap().style, SectionStyle::BookPart);
        assert_eq!(
            read(&updated, line + 2).unwrap().style,
            SectionStyle::Normal
        );
    }

    #[test]
    fn creates_special_and_discrete_headings_without_normalizing_line_endings() {
        let source = "= Guide\r\n\r\n== First\r\n\r\nWords.";
        let (updated, line) =
            create(source, 5, 1, "References", SectionStyle::Bibliography).unwrap();
        assert_eq!(
            updated,
            format!("{source}\r\n\r\n[bibliography]\r\n== References")
        );
        assert_eq!(
            read(&updated, line).unwrap().style,
            SectionStyle::Bibliography
        );
        assert!(create(source, 5, 2, "No", SectionStyle::Appendix).is_err());
    }

    #[test]
    fn leaves_matching_syntax_inside_a_comment_untouched() {
        let source = "= Guide\n\n[appendix]\n////\n[appendix]\n////\n== Extra\n\nDetails.\n";
        let (updated, _) = apply(source, 7, SectionStyle::Bibliography).unwrap();
        assert_eq!(updated, source.replacen("[appendix]", "[bibliography]", 1));
    }

    #[test]
    fn preserves_appendix_children_and_preserves_a_discrete_sections_scope() {
        let source = "= Guide\n\n== Reference\n\n=== Child\n\nOriginal text.\n\n== Other\n";
        assert!(apply(source, 3, SectionStyle::Discrete).is_err());
        let (updated, line) = apply(source, 3, SectionStyle::Appendix).unwrap();
        assert_eq!(
            updated,
            source.replace("== Reference", "[appendix]\n== Reference")
        );
        assert_eq!(line, 4);
        assert_eq!(read(&updated, 6).unwrap().style, SectionStyle::Normal);
    }

    #[test]
    fn index_seed_stays_at_the_end_of_its_part_or_document() {
        let source = "= Guide\n\n== Empty\n\n== Later\n\nText.\n";
        assert!(apply(source, 3, SectionStyle::Index).is_err());
        let book = "= Book\n:doctype: book\n\n= First Part\n\n== First Chapter\n\nTerm ((early)).\n\n== Index\n\n= Second Part\n\n== Second Chapter\n\nTerm ((later)).\n";
        let (updated, _) = apply(book, 10, SectionStyle::Index).unwrap();
        assert_eq!(updated, book.replace("== Index", "[index]\n== Index"));
    }

    #[test]
    fn article_abstract_stays_first_below_the_preamble_and_keeps_heading_metadata() {
        let body = "Original preamble.\r\n\r\n[[scope]]\r\n== Scope\r\n\r\nScope statement.\r\n\r\n== Work\r\n";
        let source = format!("= Guide\r\n\r\n{body}");
        assert!(available_styles(&source, 6).contains(&SectionStyle::Abstract));
        assert!(!available_styles(&source, 10).contains(&SectionStyle::Abstract));
        let (updated, line) = append_special(&source, "Summary", SectionStyle::Abstract).unwrap();
        assert_eq!(
            updated,
            source.replace("[[scope]]", "[abstract]\r\n== Summary\r\n\r\n[[scope]]")
        );
        assert_eq!(read(&updated, line).unwrap().style, SectionStyle::Abstract);
        assert!(!available_new_styles(&updated).contains(&SectionStyle::Abstract));
        assert!(!available_new_styles(&source).contains(&SectionStyle::Dedication));
    }

    #[test]
    fn multipart_matter_stays_outside_chapters_and_preserves_existing_front_matter() {
        let source = "= Guide\n:doctype: book\n\n[preface]\n== Original preface\n\nKeep this.\n\n= Workshop\n\n== Chapter\n\nWork.\n\n= Practice\n\n== Practice chapter\n";
        let (dedication, line) =
            append_special(source, "For the crew", SectionStyle::Dedication).unwrap();
        assert_eq!(
            dedication,
            source.replace("= Workshop", "[dedication]\n= For the crew\n\n= Workshop")
        );
        let (acknowledgments, _) = apply(&dedication, line, SectionStyle::Acknowledgments).unwrap();
        assert_eq!(
            acknowledgments,
            dedication.replace("[dedication]", "[acknowledgments]")
        );
        let (colophon, _) =
            append_special(&acknowledgments, "Publication", SectionStyle::Colophon).unwrap();
        assert_eq!(
            colophon,
            format!("{acknowledgments}\n[colophon]\n= Publication\n")
        );
        let (document, _) = load(&colophon);
        for part in top_level_sections(&document).filter(|section| is_part(section)) {
            assert!(has_chapter(part));
        }
    }

    #[test]
    fn refuses_special_matter_with_nested_sections_and_applies_book_abstract_to_a_chapter() {
        let single = "= Guide\n:doctype: book\n\n== Work\n\n=== Child\n";
        for style in [
            SectionStyle::Dedication,
            SectionStyle::Acknowledgments,
            SectionStyle::Colophon,
        ] {
            assert!(apply(single, 4, style).is_err());
        }
        let multi = "= Guide\n:doctype: book\n\n= Practice\n\n[[keep]]\n== Work\n\n=== Child\n";
        assert!(apply(multi, 4, SectionStyle::Abstract).is_err());
        assert!(!available_styles(multi, 4).contains(&SectionStyle::Abstract));
        assert!(apply(multi, 7, SectionStyle::Dedication).is_err());
        let (updated, line) = apply(multi, 7, SectionStyle::Abstract).unwrap();
        assert_eq!(updated, multi.replace("== Work", "[abstract]\n== Work"));
        assert_eq!(read(&updated, line).unwrap().style, SectionStyle::Abstract);
        let (document, _) = load(&updated);
        assert!(top_level_sections(&document).any(has_chapter));
    }

    #[test]
    fn book_doctype_options_map_numbered_parts() {
        let source = "= Guide\n:doctype: book\n:partnums:\n\n= Setup\n\n== Chapter\n\nText.\n";
        let (document, options) = load_with_options(source, preview_options());
        assert_eq!(
            document.attribute_value("doctype"),
            InterpretedValue::Value("book".into())
        );
        let html = asciidoc_html5::convert_document_with(&document, &options);
        assert!(html.contains("class=\"sect0\""));
        assert!(html.contains(">I: Setup</h1>"));
        assert!(!document.warnings().any(|warning| matches!(
            warning.warning,
            asciidoc_parser::warnings::WarningType::Level0SectionHeadingNotSupported
        )));
    }
}
