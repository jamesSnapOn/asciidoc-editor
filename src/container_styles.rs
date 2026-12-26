//! Change a compound block's presentation by editing its delimiters and style.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{
        AdmonitionVariant, Block, BreakType, CompoundDelimitedContext, ContentModel, FindBlocks,
        IsBlock, MediaType, QuoteType, SimpleBlockStyle,
    },
};

use crate::{
    block_edit::sibling_block_range,
    render::{SourceLocations, preview_options},
    section_styles::{is_part_intro_site, load_with_options},
    source::LineRange,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContainerStyle {
    Example,
    Sidebar,
    Open,
    PartIntroduction,
    Quote,
    Note,
    Tip,
    Important,
    Caution,
    Warning,
}

impl ContainerStyle {
    pub(crate) const ALL: [Self; 10] = [
        Self::Example,
        Self::Sidebar,
        Self::Open,
        Self::PartIntroduction,
        Self::Quote,
        Self::Note,
        Self::Tip,
        Self::Important,
        Self::Caution,
        Self::Warning,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Example => "Example",
            Self::Sidebar => "Sidebar",
            Self::Open => "Open block",
            Self::PartIntroduction => "Part introduction",
            Self::Quote => "Quote",
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Caution => "Caution",
            Self::Warning => "Warning",
        }
    }

    fn marker(self) -> Option<&'static str> {
        match self {
            Self::PartIntroduction => Some("partintro"),
            Self::Note => Some("NOTE"),
            Self::Tip => Some("TIP"),
            Self::Important => Some("IMPORTANT"),
            Self::Caution => Some("CAUTION"),
            Self::Warning => Some("WARNING"),
            _ => None,
        }
    }

    fn from_block(block: &Block<'_>) -> Option<Self> {
        if block.content_model() != ContentModel::Compound {
            return None;
        }
        match block {
            Block::CompoundDelimited(container) => Some(match container.context_kind() {
                CompoundDelimitedContext::Example => Self::Example,
                CompoundDelimitedContext::Sidebar => Self::Sidebar,
                CompoundDelimitedContext::Open if block.declared_style() == Some("partintro") => {
                    Self::PartIntroduction
                }
                CompoundDelimitedContext::Open => Self::Open,
            }),
            Block::Quote(quote) if quote.type_() == QuoteType::Quote => Some(Self::Quote),
            Block::Admonition(admonition) => Some(match admonition.variant() {
                AdmonitionVariant::Note => Self::Note,
                AdmonitionVariant::Tip => Self::Tip,
                AdmonitionVariant::Important => Self::Important,
                AdmonitionVariant::Caution => Self::Caution,
                AdmonitionVariant::Warning => Self::Warning,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContainerSettings {
    pub style: ContainerStyle,
    pub source_line: usize,
}

const UNMAPPED: &str = "This block's delimiters could not be located safely.";
const STRUCTURE_CHANGED: &str = "That style would change the contents or surrounding blocks.";

pub(crate) fn read(source: &str, line: usize) -> Option<ContainerSettings> {
    let (document, _) = load_with_options(source, preview_options());
    let target = locate(&document, source, line)?;
    Some(ContainerSettings {
        style: target.style,
        source_line: target.source_line,
    })
}

pub(crate) fn available_styles(source: &str, line: usize) -> Vec<ContainerStyle> {
    let (document, _) = load_with_options(source, preview_options());
    let Some(target) = locate(&document, source, line) else {
        return Vec::new();
    };
    ContainerStyle::ALL
        .into_iter()
        .filter(|&style| style == target.style || plan(&document, &target, source, style).is_ok())
        .collect()
}

#[cfg(test)]
fn apply(
    source: &str,
    line: usize,
    style: ContainerStyle,
) -> Result<(String, usize), String> {
    apply_with_focus(source, line, style, None)
}

pub(crate) fn apply_with_focus(
    source: &str,
    line: usize,
    style: ContainerStyle,
    child_line: Option<usize>,
) -> Result<(String, usize), String> {
    let (document, options) = load_with_options(source, preview_options());
    let target = locate(&document, source, line).ok_or(UNMAPPED)?;
    if style == target.style {
        return Ok((source.to_owned(), child_line.unwrap_or(target.source_line)));
    }
    let change = plan(&document, &target, source, style)?;
    let opener_line = target.source_line
        + change
            .metadata
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count();
    let mut candidate = source.to_owned();
    candidate.replace_range(target.closer.clone(), &change.delimiter);
    if let Some(credit) = &change.credit {
        let eol = opening_line_ending(source, &target);
        let separator = if needs_blank_line(&source[target.body.clone()], &credit.source) {
            eol
        } else {
            ""
        };
        candidate.insert_str(target.closer.start, &format!("{separator}{}{eol}", credit.source));
    }
    candidate.replace_range(target.opener.clone(), &change.delimiter);
    candidate.replace_range(target.metadata.clone(), &change.metadata);

    let updated = asciidoc_html5::load_with(&candidate, &options);
    let result = locate(&updated, &candidate, opener_line).ok_or(STRUCTURE_CHANGED)?;
    let added = if let Some(credit) = &change.credit {
        let line = candidate[..result.closer.start].lines().count();
        let paragraph = credit_block(&updated, &candidate, credit, line)
            .filter(|&added| result.block.child_blocks().last().is_some_and(|last| std::ptr::eq(last, added)))
            .ok_or("Changing this style would alter the author or citation.")?;
        Some(paragraph)
    } else {
        None
    };
    let body = &candidate[result.body];
    let original = &source[target.body];
    if result.style != style
        || !(body == original || added.is_some() && body.starts_with(original))
        || !same_container_metadata(target.block, result.block, added.is_some())
        || !same_structure(&document, target.block, &updated, result.block, added)
    {
        return Err(STRUCTURE_CHANGED.into());
    }
    // A credit added at the bottom of the container cannot shift its children.
    let original_opener = target.source_line + source[target.metadata].lines().count();
    let focus = child_line
        .and_then(|line| line.checked_sub(original_opener))
        .map_or(result.source_line, |relative| opener_line + relative);
    Ok((candidate, focus))
}

pub(crate) fn can_unwrap(source: &str, line: usize) -> bool {
    unwrap(source, line).is_ok()
}

pub(crate) fn group_floats(
    source: &str,
    first_line: usize,
    last_line: Option<usize>,
) -> Result<(String, usize), String> {
    let (document, _) = load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let (range, blocks) =
        sibling_block_range(&document, &locations, source, first_line, last_line)?;
    if !blocks.into_iter().any(floated_figure) {
        return Err("Select blocks that include a floated figure.".into());
    }
    let grouped = enclose_open(source, range, "[.float-group]")?;
    Ok((grouped, first_line + 2))
}

pub(crate) fn group_for_pagination(
    source: &str,
    range: LineRange,
    edit_line: usize,
) -> Result<(String, usize), String> {
    let grouped = enclose_open(source, range, "[%unbreakable]")?;
    Ok((grouped, edit_line + 2))
}

/// Wrap whole sibling blocks, keeping their own titles, anchors and options
/// inside the group. A forced break would defeat the keep-together request.
pub(crate) fn keep_blocks_together(
    source: &str,
    first_line: usize,
    last_line: Option<usize>,
) -> Result<(String, usize), String> {
    let (document, _) = load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let (range, blocks) =
        sibling_block_range(&document, &locations, source, first_line, last_line)?;
    if blocks.iter().copied().any(|block| {
        std::iter::once(block)
            .chain(block.descendant_blocks())
            .any(|child| matches!(child, Block::Break(rule) if rule.type_() == BreakType::Page))
    }) {
        return Err("Choose blocks on the same side of the manual page break.".into());
    }
    // Open delimiters cannot nest. A plain open block or a previously
    // created pagination group can instead become part of the larger group.
    // Reuse the checked unwrap operation, processing from the end so earlier
    // line numbers remain stable. Metadata on a styled group must not spread
    // to neighboring content.
    let mut staged = std::borrow::Cow::Borrowed(source);
    let mut focus = first_line;
    for block in blocks.into_iter().rev() {
        if ContainerStyle::from_block(block) != Some(ContainerStyle::Open) {
            continue;
        }
        let line = locations.range(block.span()).ok_or(UNMAPPED)?.start;
        let target = locate(&document, source, line).ok_or(UNMAPPED)?;
        if !matches!(source[target.metadata.clone()].trim(), "" | "[open]")
            && !pagination_only(&target, source)
        {
            return Err("This group has its own title, link target or formatting. Keep the groups separate to preserve it.".into());
        }
        let (mut lifted, child) = unwrap(&staged, line)?;
        if first_line == line {
            focus = child;
        }
        if !staged.ends_with('\n') && lifted.ends_with('\n') {
            lifted.pop();
            if lifted.ends_with('\r') {
                lifted.pop();
            }
        }
        staged = std::borrow::Cow::Owned(lifted);
    }
    let mut range = range;
    if matches!(&staged, std::borrow::Cow::Owned(_)) {
        let following = source.lines().count() - range.end;
        range.end = staged.lines().count().checked_sub(following).ok_or(UNMAPPED)?;
    }
    group_for_pagination(&staged, range, focus)
}

fn enclose_open(source: &str, range: LineRange, metadata: &str) -> Result<String, String> {
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let start = *starts
        .get(range.start.checked_sub(1).ok_or(UNMAPPED)?)
        .ok_or(UNMAPPED)?;
    let end = starts.get(range.end).copied().unwrap_or(source.len());
    let body = source.get(start..end).ok_or(UNMAPPED)?;
    let first = body.split_inclusive('\n').next().ok_or(UNMAPPED)?;
    let eol =
        if first.ends_with("\r\n") || !first.ends_with('\n') && source[..start].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
    if body.lines().any(|line| delimiter(line) == Some("--")) {
        return Err("An open block cannot contain another open block.".into());
    }
    let (before_close, after_close) = if body.ends_with('\n') {
        ("", eol)
    } else {
        (eol, "")
    };
    let candidate = format!(
        "{}{metadata}{eol}--{eol}{body}{before_close}--{after_close}{}",
        &source[..start],
        &source[end..],
    );
    // The existing unwrap validates child structure as it lifts the blocks
    // out again. Exact recovery also proves the neighboring bytes stayed put.
    if !unwrap(&candidate, range.start).is_ok_and(|(restored, _)| restored == source) {
        return Err(
            "These blocks cannot be grouped without changing the surrounding content.".into(),
        );
    }
    Ok(candidate)
}

pub(crate) fn needs_pagination_wrapper(block: &Block<'_>) -> bool {
    matches!(block, Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph)
        || matches!(block, Block::List(list) if list.type_() != asciidoc_parser::blocks::ListType::Callout)
}

fn pagination_only(target: &Target<'_>, source: &str) -> bool {
    target.style == ContainerStyle::Open
        && source[target.metadata.clone()].trim() == "[%unbreakable]"
        && (target.block.child_blocks().count() > 1
            || target
                .block
                .child_blocks()
                .next()
                .is_some_and(needs_pagination_wrapper))
}

pub(crate) fn pagination_wrapper_line(
    document: &Document<'_>,
    source: &str,
    child: &Block<'_>,
) -> Option<usize> {
    let locations = SourceLocations::new(document, source);
    document.descendant_blocks().find_map(|block| {
        if ContainerStyle::from_block(block) != Some(ContainerStyle::Open)
            || !block.has_option("unbreakable")
            || block.child_blocks().count() != 1
            || !block
                .child_blocks()
                .next()
                .is_some_and(|first| std::ptr::eq(first, child))
        {
            return None;
        }
        let line = locations.range(block.span())?.start;
        let target = locate(document, source, line)?;
        pagination_only(&target, source).then_some(line)
    })
}

fn floated_figure(block: &Block<'_>) -> bool {
    let Block::Media(media) = block else {
        return false;
    };
    if media.type_() != MediaType::Image {
        return false;
    }
    let attributes = media.macro_attrlist();
    let positioned = |role: &str| matches!(role, "left" | "right");
    let float = attributes
        .named_attribute("float")
        .or_else(|| block.attrlist()?.named_attribute("float"))
        .is_some_and(|attribute| positioned(attribute.value()));
    float
        || match attributes.named_attribute("role") {
            Some(roles) => roles.value().split_whitespace().any(positioned),
            None => block.roles().into_iter().any(positioned),
        }
}

pub(crate) fn unwrap(source: &str, line: usize) -> Result<(String, usize), String> {
    unwrap_container(source, line, false)
}

pub(crate) fn unwrap_keep_quote_credit(
    source: &str,
    line: usize,
) -> Result<(String, usize), String> {
    unwrap_container(source, line, true)
}

/// A paragraph no longer supplies its text as the default cross-reference
/// label. Carry an existing label verbatim, or make the old title explicit.
/// A role travels with the retained title. Leave other metadata on the wrapper.
fn title_anchor(metadata: &str, id: &str, title: &str, reftext: Option<&str>) -> Option<String> {
    let line = metadata.trim_end();
    let ending = &metadata[line.len()..];
    if let Some(anchor) = line
        .strip_prefix("[[")
        .and_then(|line| line.strip_suffix("]]"))
    {
        let pair = anchor
            .split_once(',')
            .map_or((anchor, None), |(id, label)| (id, Some(label.trim())));
        if pair != (id, reftext) {
            return None;
        }
        return if reftext.is_some() {
            Some(metadata.into())
        } else {
            (!title.contains(['[', ']'])).then(|| format!("[[{id},{title}]]{ending}"))
        };
    }
    let attrs = line.strip_prefix('[')?.strip_suffix(']')?;
    let mut has_id = false;
    let mut has_label = false;
    let mut has_roles = false;
    for (index, field) in crate::block_properties::entries(attrs)
        .ok()?
        .into_iter()
        .enumerate()
    {
        if index == 0
            && let Some(shorthand) = field.trim().strip_prefix('#')
        {
            let (anchor, roles) = shorthand.split_once('.').unwrap_or((shorthand, ""));
            if anchor != id || roles.contains(['%', '#']) {
                return None;
            }
            has_id = true;
            has_roles = !roles.is_empty();
            continue;
        }
        match field.split_once('=')?.0.trim() {
            "id" if !has_id => has_id = true,
            "reftext" if !has_label => has_label = true,
            "role" if !has_roles => has_roles = true,
            _ => return None,
        }
    }
    if !has_id {
        return None;
    }
    if has_label {
        return Some(metadata.into());
    }
    (!title.contains(['[', ']', '"', '\\']))
        .then(|| format!("[{attrs},reftext=\"{title}\"]{ending}"))
}

fn title_role(line: &str) -> bool {
    let Some(attrs) = line
        .strip_prefix('[')
        .and_then(|line| line.strip_suffix(']'))
    else {
        return false;
    };
    if let Some(roles) = attrs.trim().strip_prefix('.') {
        return !roles.is_empty() && !roles.contains(['#', '%', ',', '=']);
    }
    crate::block_properties::entries(attrs).is_ok_and(|fields| {
        fields.len() == 1
            && fields[0]
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "role")
    })
}

pub(crate) fn unwrap_keep_title(source: &str, line: usize) -> Result<(String, usize), String> {
    const UNSUPPORTED: &str = "This title or link target cannot become a paragraph.";
    let (document, options) = load_with_options(source, preview_options());
    let target = locate(&document, source, line).ok_or(UNMAPPED)?;
    let title = target.block.title_source().ok_or(UNSUPPORTED)?;
    let title_text = title.data().trim_end_matches([' ', '\t']);
    let id = target.block.id();
    let reftext = target.block.anchor_reftext().map(|anchor| anchor.data());
    let keep_together = target.block.has_option("unbreakable");
    let mut remaining_metadata = String::new();
    let mut written_title = None;
    let mut title_metadata = String::new();
    let mut written_anchor = false;
    for metadata in source[target.metadata.clone()].split_inclusive('\n') {
        let line = metadata.trim_end();
        if line.strip_prefix('.') == Some(title_text) {
            if written_title.replace(&metadata[1..]).is_some() {
                return Err(UNSUPPORTED.into());
            }
            continue;
        }
        // The title becomes an ordinary paragraph. Keep the pagination
        // option on the entire selection instead of moving it to that title.
        let stripped;
        let metadata = if keep_together
            && let Some(attrs) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']'))
            && !attrs.starts_with('[')
        {
            let updated = crate::block_properties::remove_marker_from_attributes(
                attrs,
                crate::block_properties::BlockMarker::Option("unbreakable"),
            )?;
            if updated.is_empty() {
                continue;
            }
            if attrs == updated {
                metadata
            } else {
                let updated = updated.trim_end_matches([',', ' ', '\t']);
                stripped = format!("[{updated}]{}", &metadata[line.len()..]);
                &stripped
            }
        } else {
            metadata
        };
        if let Some(id) = id
            && let Some(anchor) = title_anchor(metadata, id, title_text, reftext)
        {
            if written_anchor {
                return Err(UNSUPPORTED.into());
            }
            title_metadata.push_str(&anchor);
            written_anchor = true;
        } else if title_role(metadata.trim_end()) && !target.block.roles().is_empty() {
            title_metadata.push_str(metadata);
        } else {
            remaining_metadata.push_str(metadata);
        }
    }
    let written_title = written_title.ok_or(UNSUPPORTED)?;
    if id.is_some() != written_anchor {
        return Err(UNSUPPORTED.into());
    }
    let eol = opening_line_ending(source, &target);
    let left = &source[..target.metadata.start];
    let before = if needs_blank_line(left, written_title) {
        eol
    } else {
        ""
    };
    let prefix = format!("{left}{before}{title_metadata}");
    let title_line = prefix.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let staged = format!(
        "{prefix}{written_title}{eol}{remaining_metadata}{}",
        &source[target.opener.start..]
    );
    let wrapper_line = title_line
        + 2
        + remaining_metadata
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count();
    let removing = unwrap(&staged, wrapper_line).or_else(|error| {
        if target.style == ContainerStyle::Quote {
            unwrap_keep_quote_credit(&staged, wrapper_line)
        } else {
            Err(error)
        }
    });
    let (candidate, _) = removing?;
    let (candidate, title_line) = if keep_together {
        let following = source[target.closer.start..].lines().count().saturating_sub(1);
        let range = LineRange {
            start: title_line - title_metadata.lines().count(),
            end: candidate.lines().count().checked_sub(following).ok_or(UNSUPPORTED)?,
        };
        group_for_pagination(&candidate, range, title_line)?
    } else {
        (candidate, title_line)
    };
    let updated = asciidoc_html5::load_with(&candidate, &options);
    let locations = SourceLocations::new(&updated, &candidate);
    let retained = updated.descendant_blocks().filter(|block| {
        matches!(block, Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph
            && locations.range(paragraph.content().original()) == Some(crate::source::LineRange::single(title_line))
            && paragraph.content().original().data().trim_end_matches([' ', '\t']) == title_text
            && Some(paragraph.content().rendered_html()) == target.block.title()
            && block.roles() == target.block.roles()
            && block.id() == id)
    }).count();
    if retained != 1 {
        return Err(UNSUPPORTED.into());
    }
    if let Some(id) = id
        && document.catalog().get_ref(id).map(|entry| &entry.reftext)
            != updated.catalog().get_ref(id).map(|entry| &entry.reftext)
    {
        return Err("Converting this title would change its link label.".into());
    }
    let before_html = asciidoc_html5::convert_document_with(&document, &options);
    let after_html = asciidoc_html5::convert_document_with(&updated, &options);
    if crate::section_edit::broken_target(&document, &updated, &before_html, &after_html).is_some()
        || crate::section_edit::local_reference_labels(&before_html)
            != crate::section_edit::local_reference_labels(&after_html)
    {
        return Err("Converting this title would change a reference label or destination.".into());
    }
    Ok((candidate, title_line))
}

fn unwrap_container(
    source: &str,
    line: usize,
    keep_credit: bool,
) -> Result<(String, usize), String> {
    let (document, options) = load_with_options(source, preview_options());
    let target = locate(&document, source, line).ok_or(UNMAPPED)?;
    let declared = target.block.declared_style();
    let title = target.block.title_source();
    let metadata = &source[target.metadata.clone()];
    let eol = opening_line_ending(source, &target);
    let credit = keep_credit
        .then(|| {
            if !target.block.roles().is_empty() || !target.block.options().is_empty() {
                return Err("The quote still has roles or options on its wrapper.".into());
            }
            quote_credit(target.block, metadata)
        })
        .transpose()?;
    let float_group_only = target.style == ContainerStyle::Open
        && matches!(
            metadata.trim(),
            "[.float-group]"
                | "[role=float-group]"
                | "[role=\"float-group\"]"
                | "[role='float-group']"
        );
    let pagination_group_only = pagination_only(&target, source);
    let style_only = (declared.is_none()
        || declared.is_some_and(|marker| {
            matches!(marker, "open" | "example" | "sidebar" | "quote")
                || target.style.marker() == Some(marker)
        }))
        && edit_marker(metadata, declared, None, eol).is_ok_and(|rest| rest.trim().is_empty());
    if title.is_some()
        || target.block.id().is_some()
        || !(style_only || float_group_only || pagination_group_only || credit.is_some())
    {
        return Err("Clear the container's title, link target, and other metadata before removing its wrapper.".into());
    }

    let first = target
        .block
        .child_blocks()
        .find(|child| {
            !matches!(child, Block::DocumentAttribute(_))
                && child.raw_context().as_ref() != "comment"
        })
        .ok_or("This container has no visible content to keep.")?;

    let left = &source[..target.metadata.start];
    let close_tail = &source[target.closer.end..];
    let center = &source[target.body.clone()];
    let center = if (float_group_only || pagination_group_only) && !close_tail.contains('\n') {
        center.strip_suffix(eol).unwrap_or(center)
    } else {
        center
    };
    let right = close_tail
        .split_once('\n')
        .map_or("", |(_, remainder)| remainder);
    let credit_fragment = credit.as_ref().map(|credit| {
        let separator = if needs_blank_line(center, &credit.source) {
            eol
        } else {
            ""
        };
        let end = if close_tail.contains('\n') { eol } else { "" };
        (
            format!("{center}{separator}{}{end}", credit.source),
            center.len() + separator.len(),
        )
    });
    let center = credit_fragment
        .as_ref()
        .map_or(center, |(body, _)| body.as_str());
    let mut boundaries = vec![("", "")];
    let left_boundary = needs_blank_line(left, center);
    let right_boundary = needs_blank_line(center, right);
    if left_boundary {
        boundaries.push((eol, ""));
    }
    if right_boundary {
        boundaries.push(("", eol));
    }
    if left_boundary && right_boundary {
        boundaries.push((eol, eol));
    }
    for (before, after) in boundaries {
        let candidate = format!("{left}{before}{center}{after}{right}");
        let updated = asciidoc_html5::load_with(&candidate, &options);
        let added = if let (Some(credit), Some((_, offset))) = (&credit, &credit_fragment) {
            let line = candidate[..left.len() + before.len() + offset]
                .bytes()
                .filter(|&byte| byte == b'\n')
                .count()
                + 1;
            let Some(added) = credit_block(&updated, &candidate, credit, line) else {
                continue;
            };
            Some(added)
        } else {
            None
        };
        if let Some(focus) = unwrap_focus(&document, &target, first, &updated, added, &candidate) {
            return Ok((candidate, focus));
        }
    }
    Err("Removing this wrapper would change how the surrounding blocks are grouped.".into())
}

struct QuoteCredit {
    source: String,
    rendered: String,
}

fn quote_credit(block: &Block<'_>, metadata: &str) -> Result<QuoteCredit, String> {
    const UNSUPPORTED: &str = "This quote has metadata that cannot move into the credit paragraph.";
    let Block::Quote(quote) = block else {
        return Err(UNSUPPORTED.into());
    };
    if block.declared_style().is_some_and(|style| style != "quote") {
        return Err(UNSUPPORTED.into());
    }
    let metadata = metadata.trim();
    if metadata.contains(['\n', '\r']) {
        return Err(UNSUPPORTED.into());
    }
    let fields = metadata
        .strip_prefix('[')
        .and_then(|line| line.strip_suffix(']'))
        .ok_or(UNSUPPORTED)?;
    let mut author = None;
    let mut citation = None;
    for (index, field) in crate::block_properties::entries(fields)?
        .into_iter()
        .enumerate()
    {
        let field = field.trim();
        if field.is_empty() || index == 0 && matches!(field, "quote" | "'quote'" | "\"quote\"") {
            continue;
        }
        let named = (!field.starts_with(['\'', '"']))
            .then(|| field.split_once('='))
            .flatten();
        let (slot, value) = match (named, index) {
            (Some((name, value)), _) if name.trim() == "attribution" => (&mut author, value),
            (Some((name, value)), _) if name.trim() == "citetitle" => (&mut citation, value),
            (None, 1) => (&mut author, field),
            (None, 2) => (&mut citation, field),
            _ => return Err(UNSUPPORTED.into()),
        };
        let value = value.trim();
        let value = if let Some(quote @ ('\'' | '"')) = value.chars().next() {
            value
                .strip_prefix(quote)
                .and_then(|value| value.strip_suffix(quote))
                .ok_or(UNSUPPORTED)?
                .replace(&format!("\\{quote}"), &quote.to_string())
        } else {
            value.into()
        };
        if slot.replace(value).is_some() {
            return Err(UNSUPPORTED.into());
        }
    }
    let author = author.as_deref().filter(|value| !value.is_empty());
    let citation = citation.as_deref().filter(|value| !value.is_empty());
    if author.is_some() != quote.attribution().is_some()
        || citation.is_some() != quote.citetitle().is_some()
    {
        return Err(UNSUPPORTED.into());
    }
    if author.is_none() && citation.is_none() {
        return Err("This quote has no author or citation to keep.".into());
    }
    let paragraph = |author, citation| match (author, citation) {
        (Some(author), Some(citation)) => format!("— {author}, {citation}"),
        (Some(author), None) => format!("— {author}"),
        (None, Some(citation)) => String::from(citation),
        (None, None) => String::new(),
    };
    Ok(QuoteCredit {
        source: paragraph(author, citation),
        rendered: paragraph(quote.attribution(), quote.citetitle()),
    })
}

fn credit_block<'a>(
    document: &'a Document<'a>,
    source: &str,
    credit: &QuoteCredit,
    line: usize,
) -> Option<&'a Block<'a>> {
    let locations = SourceLocations::new(document, source);
    document.descendant_blocks().find(|block| {
        locations.range(block.span()) == Some(crate::source::LineRange::single(line))
            && matches!(block, Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph
                && paragraph.content().original().data() == credit.source
                && paragraph.content().rendered_html() == credit.rendered)
    })
}

fn needs_blank_line(left: &str, right: &str) -> bool {
    left.lines()
        .next_back()
        .is_some_and(|line| !line.trim().is_empty())
        && right
            .lines()
            .next()
            .is_some_and(|line| !line.trim().is_empty())
}

fn unwrap_focus<'a>(
    before: &'a Document<'_>,
    target: &Target<'a>,
    first: &'a Block<'a>,
    after: &Document<'_>,
    credit: Option<&Block<'_>>,
    candidate: &str,
) -> Option<usize> {
    let expanded_count = |children: asciidoc_parser::blocks::ChildBlocks<'a>| {
        children
            .map(|child| {
                if std::ptr::eq(child, target.block) {
                    child.child_blocks().count() + usize::from(credit.is_some())
                } else {
                    1
                }
            })
            .sum::<usize>()
    };
    if expanded_count(before.child_blocks()) != after.child_blocks().count() {
        return None;
    }
    let mut updated = after
        .descendant_blocks()
        .filter(|&block| !credit.is_some_and(|credit| std::ptr::eq(block, credit)));
    let mut focus = None;
    for old in before
        .descendant_blocks()
        .filter(|&block| !std::ptr::eq(block, target.block))
    {
        let new = updated.next()?;
        let children = expanded_count(old.child_blocks());
        if children != new.child_blocks().count()
            || !same_kind(old, new)
            || !same_metadata(old, new)
            || (children == 0 && old.span().data() != new.span().data())
        {
            return None;
        }
        if std::ptr::eq(old, first) {
            focus = SourceLocations::new(after, candidate).line(new.span().line());
        }
    }
    if updated.next().is_some() {
        return None;
    }
    focus
}

struct Target<'a> {
    block: &'a Block<'a>,
    style: ContainerStyle,
    source_line: usize,
    metadata: Range<usize>,
    opener: Range<usize>,
    body: Range<usize>,
    closer: Range<usize>,
}

fn locate<'a>(document: &'a Document<'_>, source: &str, line: usize) -> Option<Target<'a>> {
    let locations = SourceLocations::new(document, source);
    let offsets: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .chain(std::iter::once(source.len()))
        .collect();
    let mut matching = document.descendant_blocks().filter_map(|block| {
        let style = ContainerStyle::from_block(block)?;
        let span = block.span();
        if span.col() != 1 {
            return None;
        }
        let lines = locations.range(span)?;
        if !(lines.start..lines.end).contains(&line) {
            return None;
        }
        let start = *offsets.get(lines.start - 1)?;
        let close_start = *offsets.get(lines.end - 1)?;
        let close_end = *offsets.get(lines.end)?;
        let token = delimiter(&source[close_start..close_end])?;
        let (open_line, open_start, open_end) = (lines.start..lines.end).find_map(|index| {
            let start = offsets[index - 1];
            let end = offsets[index];
            (delimiter(&source[start..end]) == Some(token)).then_some((index, start, end))
        })?;
        (line == lines.start || line == open_line).then_some(Target {
            block,
            style,
            source_line: lines.start,
            metadata: start..open_start,
            opener: open_start..open_start + token.len(),
            body: open_end..close_start,
            closer: close_start..close_start + token.len(),
        })
    });
    let target = matching.next()?;
    matching.next().is_none().then_some(target)
}

fn delimiter(line: &str) -> Option<&str> {
    let token = line.trim_end();
    if token == "--" {
        return Some(token);
    }
    let first = *token.as_bytes().first()?;
    (token.len() >= 4
        && matches!(first, b'=' | b'*' | b'_')
        && token.bytes().all(|byte| byte == first))
    .then_some(token)
}

struct Change {
    metadata: String,
    delimiter: String,
    credit: Option<QuoteCredit>,
}

/// Keep IDs, roles, options, titles and comments on the wrapper. Only move
/// the attribution and citation, retaining their original inline markup.
fn separate_credit(block: &Block<'_>, metadata: &str) -> Result<(String, QuoteCredit), String> {
    let mut cleaned = String::new();
    let mut credit = None;
    for raw in metadata.split_inclusive('\n') {
        let line = raw.trim_end();
        if marker_token(line, "quote").is_none() {
            cleaned.push_str(raw);
            continue;
        }
        if credit.is_some() {
            return Err("More than one quote declaration supplies this credit.".into());
        }
        let fields = crate::block_properties::entries(&line[1..line.len() - 1])?;
        let mut kept = vec![fields[0]];
        let mut moved = vec!["quote"];
        for (index, field) in fields.into_iter().enumerate().skip(1) {
            let value = field.trim();
            let name = (!value.starts_with(['\'', '"']))
                .then(|| value.split_once('=').map(|(key, _)| key.trim()))
                .flatten();
            match name {
                Some("attribution" | "citetitle") => moved.push(field),
                None if index <= 2 => moved.push(field),
                Some(_) => {
                    moved.push("");
                    kept.push(field);
                }
                None if value.is_empty() => {}
                None => return Err("This quote contains an additional positional setting.".into()),
            }
        }
        credit = Some(quote_credit(block, &format!("[{}]", moved.join(",")))?);
        cleaned.push_str(&format!("[{}]{}", kept.join(","), &raw[line.len()..]));
    }
    Ok((cleaned, credit.ok_or("This quote's credit could not be located safely.")?))
}

fn plan(
    document: &Document<'_>,
    target: &Target<'_>,
    source: &str,
    style: ContainerStyle,
) -> Result<Change, String> {
    if style == ContainerStyle::PartIntroduction
        && (target.style != ContainerStyle::Open
            || &source[target.opener.clone()] != "--"
            || !is_part_intro_site(document, target.block))
    {
        return Err(
            "Choose the sole opening block before the first chapter of a book part.".into(),
        );
    }
    let authored = &source[target.metadata.clone()];
    let (stripped, credit) = if let Block::Quote(quote) = target.block
        && (quote.attribution().is_some_and(|text| !text.is_empty())
            || quote.citetitle().is_some_and(|text| !text.is_empty()))
    {
        let (stripped, credit) = separate_credit(target.block, authored)?;
        (Some(stripped), Some(credit))
    } else {
        (None, None)
    };
    let old_marker = target.block.declared_style();
    if let Some(marker) = old_marker
        && !matches!(marker, "open" | "example" | "sidebar" | "quote")
        && !ContainerStyle::ALL
            .iter()
            .any(|style| style.marker() == Some(marker))
    {
        return Err("This block already uses another authored style.".into());
    }

    let eol = opening_line_ending(source, target);
    let metadata = edit_marker(
        stripped.as_deref().unwrap_or(authored),
        old_marker,
        style.marker(),
        eol,
    )?;
    let existing = &source[target.opener.clone()];
    let replacement = match style {
        ContainerStyle::Open | ContainerStyle::PartIntroduction => "--",
        ContainerStyle::Example => "====",
        ContainerStyle::Sidebar => "****",
        ContainerStyle::Quote => "____",
        _ if existing == "--" || existing.starts_with('=') => existing,
        _ => "====",
    };

    let mut occupied: Vec<_> = source[target.body.clone()]
        .lines()
        .filter_map(delimiter)
        .collect();
    let selected_offset = target.block.span().byte_offset();
    for ancestor in document.descendant_blocks().filter(|block| {
        let span = block.span();
        span.byte_offset() < selected_offset
            && selected_offset < span.byte_offset() + span.data().len()
            && ContainerStyle::from_block(block).is_some()
    }) {
        if let Some(token) = ancestor.span().data().lines().find_map(delimiter) {
            occupied.push(token);
        }
    }
    let mut chosen = replacement.to_owned();
    if chosen == "--" && occupied.contains(&chosen.as_str()) {
        return Err(
            "An open block here would share a delimiter with a surrounding or nested block.".into(),
        );
    }
    while occupied.contains(&chosen.as_str()) {
        chosen.push(replacement.as_bytes()[0] as char);
    }
    Ok(Change {
        metadata,
        delimiter: chosen,
        credit,
    })
}

fn opening_line_ending(source: &str, target: &Target<'_>) -> &'static str {
    if source[target.opener.end..target.body.start].ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

pub(crate) fn edit_marker(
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
    let mut found = None;
    let mut comment = None;
    let mut offset = 0;
    for raw in metadata.split_inclusive('\n') {
        let line = raw.trim_end();
        if line.len() >= 4 && line.bytes().all(|byte| byte == b'/') {
            if comment == Some(line) {
                comment = None;
            } else if comment.is_none() {
                comment = Some(line);
            }
        } else if comment.is_none()
            && let Some(token) = marker_token(line, existing)
        {
            let rest = &line[token.end..];
            let range = if requested.is_none() && rest.trim() == "]" {
                offset..offset + raw.len()
            } else {
                offset + token.start..offset + token.end
            };
            if found.replace(range).is_some() {
                return Err("This block has more than one declaration for its style.".into());
            }
        }
        offset += raw.len();
    }
    let range = found.ok_or("This block's style declaration could not be edited safely.")?;
    let mut result = metadata.to_owned();
    result.replace_range(range, requested.unwrap_or_default());
    Ok(result)
}

fn marker_token(line: &str, marker: &str) -> Option<Range<usize>> {
    let fields = line.strip_prefix('[')?.strip_suffix(']')?;
    if let Some(quote @ ('\'' | '"')) = fields.chars().next() {
        let closing = fields[1..].find(quote)? + 1;
        return (&fields[1..closing] == marker).then_some(1..closing + 2);
    }
    let rest = fields.strip_prefix(marker)?;
    (rest.is_empty() || rest.trim_start().starts_with(['#', '.', '%', ',']))
        .then_some(1..1 + marker.len())
}

fn same_metadata(before: &Block<'_>, after: &Block<'_>) -> bool {
    same_container_metadata(before, after, false)
}

fn same_container_metadata(before: &Block<'_>, after: &Block<'_>, moved_credit: bool) -> bool {
    fn options<'a>(block: &'a Block<'a>) -> impl Iterator<Item = &'a str> {
        block
            .attrlist()
            .into_iter()
            .flat_map(|attributes| attributes.options())
    }
    fn named<'a>(block: &'a Block<'a>) -> impl Iterator<Item = (&'a str, &'a str)> {
        block
            .attrlist()
            .into_iter()
            .flat_map(|attributes| attributes.attributes())
            .filter_map(|attribute| Some((attribute.name()?, attribute.value())))
    }
    before.id() == after.id()
        && before.roles() == after.roles()
        && before.title_source().map(|span| span.data())
            == after.title_source().map(|span| span.data())
        && before.anchor_reftext().map(|span| span.data())
            == after.anchor_reftext().map(|span| span.data())
        && options(before).eq(options(after))
        && named(before)
            .filter(|(name, _)| !moved_credit || !matches!(*name, "attribution" | "citetitle"))
            .eq(named(after))
}

fn same_structure<'a, 'b>(
    before: &'a Document<'_>,
    target: &'a Block<'a>,
    after: &'b Document<'_>,
    updated: &'b Block<'b>,
    credit: Option<&Block<'_>>,
) -> bool {
    let new_blocks: Vec<_> = after.descendant_blocks()
        .filter(|&block| !credit.is_some_and(|added| std::ptr::eq(block, added)))
        .collect();
    let old_blocks: Vec<_> = before.descendant_blocks().collect();
    old_blocks.len() == new_blocks.len()
        && old_blocks.into_iter().zip(new_blocks).all(|(old, new)| {
            old.child_blocks().count() + usize::from(credit.is_some() && std::ptr::eq(old, target))
                == new.child_blocks().count()
                && if std::ptr::eq(old, target) {
                    std::ptr::eq(new, updated)
                } else {
                    same_kind(old, new) && old.id() == new.id()
                }
        })
}

fn same_kind(before: &Block<'_>, after: &Block<'_>) -> bool {
    before.content_model() == after.content_model()
        && before.resolved_context() == after.resolved_context()
        && before.declared_style() == after.declared_style()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_attributed_quote_with_clickable_credit_and_exact_crlf() {
        let citation = "https://example.invalid/maintenance[Maintenance guide]";
        let body = "Keep the *gauge* still.\r\n\r\n* Record the time.\r\n* Store the reading.\r\n";
        let quote = format!("[quote,Avery Lane,'{citation}']\r\n____\r\n{body}____");
        let source = format!(
            "= Manual\r\n\r\nRetain the introduction.\r\n\r\n{quote}\r\n\r\nKeep this closing note.\r\n"
        );
        assert!(unwrap(&source, 5).is_err());
        let (unwrapped, focus) = unwrap_keep_quote_credit(&source, 5).unwrap();
        assert_eq!(
            unwrapped,
            source.replace(&quote, &format!("{body}\r\n— Avery Lane, {citation}"))
        );
        assert_eq!(focus, 5);
    }

    #[test]
    fn quote_credit_unwrap_keeps_citation_only_without_adding_a_speaker() {
        let quote = "[quote,citetitle='Manual, Volume 2']\n____\nNamed excerpt.\n____";
        assert_eq!(
            unwrap_keep_quote_credit(quote, 1).unwrap().0,
            "Named excerpt.\n\nManual, Volume 2"
        );
        assert!(
            unwrap_keep_quote_credit(&quote.replace("[quote,", "[quote,role=reference,"), 1)
                .is_err()
        );
        assert!(
            unwrap_keep_quote_credit("[quote,\"A *literal* name\"]\n____\nQuote.\n____", 1)
                .is_err()
        );
    }

    #[test]
    fn groups_a_selected_float_and_text_without_rewriting_siblings_or_crlf() {
        let selected = "Intro  \r\n\r\n.Gauge\r\nimage::gauge.png[Gauge,120,160,float=right]\r\n\r\nRead the result.\r\n";
        let source = format!("= Manual\r\n\r\n{selected}\r\nThe next paragraph stays outside.\r\n");
        let (grouped, focus) = group_floats(&source, 3, Some(8)).unwrap();
        assert_eq!(focus, 5);
        assert_eq!(
            grouped,
            format!(
                "= Manual\r\n\r\n[.float-group]\r\n--\r\n{selected}--\r\n\r\nThe next paragraph stays outside.\r\n"
            )
        );
        assert_eq!(unwrap(&grouped, 3).unwrap().0, source);
    }

    #[test]
    fn groups_neighboring_blocks_for_pagination_and_restores_the_original_bytes() {
        let body = "[#readings]\r\nCompare readings.  \r\n\r\n* First\r\n* Second\r\n\r\nKeep both results.";
        let source = format!("= Guide\r\n\r\nSee <<readings,results>>.\r\n\r\n{body}");
        let (grouped, focus) = keep_blocks_together(&source, 6, Some(11)).unwrap();
        assert_eq!(
            grouped,
            source.replace(body, &format!("[%unbreakable]\r\n--\r\n{body}\r\n--"))
        );
        assert_eq!(focus, 8);
        assert_eq!(unwrap(&grouped, 5).unwrap().0, source);
        let first = body.split_once("\r\n\r\nKeep").unwrap().0;
        let (grouped, _) = keep_blocks_together(&source, 6, None).unwrap();
        assert_eq!(
            grouped,
            source.replace(first, &format!("[%unbreakable]\r\n--\r\n{first}\r\n--"))
        );
        assert_eq!(unwrap(&grouped, 5).unwrap().0, source);
        assert!(keep_blocks_together("One.\n\n<<<\n\nTwo.\n", 1, Some(5)).is_err());
        assert!(keep_blocks_together("One.\n\n== Next\n\nTwo.\n", 1, Some(5)).is_err());
    }

    #[test]
    fn keeps_an_existing_open_group_and_its_neighbors_together_without_nesting() {
        let body = "Intro.\r\n\r\n--\r\n[.check]\r\nCheck twice.  \r\n--\r\n\r\nLast.";
        let source = format!("{body}\r\n\r\nOutside.");
        let (updated, focus) = keep_blocks_together(&source, 1, Some(8)).unwrap();
        assert_eq!(updated, "[%unbreakable]\r\n--\r\nIntro.\r\n\r\n[.check]\r\nCheck twice.  \r\n\r\nLast.\r\n--\r\n\r\nOutside.");
        assert_eq!(focus, 3);
        for marker in ["", "[%unbreakable]\n"] {
            let source = format!("Before.\n\n{marker}--\nEnd.\n--");
            let (updated, _) = keep_blocks_together(&source, 1, None).unwrap();
            assert_eq!(updated, "[%unbreakable]\n--\nBefore.\n\nEnd.\n--");
        }
        for metadata in ["[#id]", "[.group]", ".My title", "[.float-group]"] {
            let source = format!("Before.\n\n{metadata}\n--\nEnd.\n--");
            assert!(keep_blocks_together(&source, 1, None).is_err());
        }
    }

    #[test]
    fn groups_a_figure_with_its_next_block_at_end_of_file() {
        let source = "[.inspection]\nimage::gauge.png[Gauge,120,160,role=left]\n\nRead the result.";
        let (grouped, focus) = group_floats(source, 2, None).unwrap();
        assert_eq!(focus, 4);
        assert_eq!(grouped, format!("[.float-group]\n--\n{source}\n--"));
        assert_eq!(unwrap(&grouped, 1).unwrap().0, source);
    }

    #[test]
    fn refuses_grouping_across_a_separate_directive_or_without_a_float() {
        let ordinary = "image::gauge.png[Gauge]\n\nRead the result.\n";
        assert!(group_floats(ordinary, 1, None).is_err());
        let separate =
            "image::gauge.png[Gauge,float=left]\n\n:transport: rail\n\nRead the result.\n";
        assert!(group_floats(separate, 1, Some(5)).is_err());
    }

    #[test]
    fn part_introduction_preserves_an_open_block_and_its_surrounding_source() {
        let source = "= Guide\r\n:doctype: book\r\n\r\n= Practice\r\n\r\n[.crew]\r\n--\r\nReview the *plan*.\r\n\r\n* Discuss safety\r\n--\r\n\r\n== Workshop\r\n\r\nDrill safely.\r\n";
        let (marked, line) = apply(source, 7, ContainerStyle::PartIntroduction).unwrap();
        assert_eq!(
            marked,
            source.replacen("--\r\n", "[partintro]\r\n--\r\n", 1)
        );
        assert_eq!(
            read(&marked, line).unwrap().style,
            ContainerStyle::PartIntroduction
        );
        assert_eq!(
            apply(&marked, line, ContainerStyle::Open).unwrap().0,
            source
        );
        let multiple = source.replace(
            "\r\n== Workshop",
            "\r\nAnother opening paragraph.\r\n\r\n== Workshop",
        );
        assert!(!available_styles(&multiple, 7).contains(&ContainerStyle::PartIntroduction));
        assert!(apply(&multiple, 7, ContainerStyle::PartIntroduction).is_err());
    }

    #[test]
    fn every_advertised_conversion_preserves_a_child_and_the_wrapper_id() {
        let body = "Passage with *emphasis*.\n\n* First\n* Second\n";
        let targets = [
            (ContainerStyle::Example, "exampleblock"),
            (ContainerStyle::Sidebar, "sidebarblock"),
            (ContainerStyle::Open, "openblock"),
            (ContainerStyle::Quote, "quoteblock"),
            (ContainerStyle::Note, "admonitionblock note"),
            (ContainerStyle::Tip, "admonitionblock tip"),
            (ContainerStyle::Important, "admonitionblock important"),
            (ContainerStyle::Caution, "admonitionblock caution"),
            (ContainerStyle::Warning, "admonitionblock warning"),
        ];
        let authored = format!("[#block.wide%unbreakable]\n****\n{body}****\n");
        for (start, _) in targets {
            let (source, line) = apply(&authored, 1, start).unwrap();
            assert_eq!(
                available_styles(&source, line),
                ContainerStyle::ALL
                    .into_iter()
                    .filter(|&style| style != ContainerStyle::PartIntroduction)
                    .collect::<Vec<_>>()
            );
            for (end, class) in targets {
                let (updated, _) = apply(&source, line, end).unwrap();
                assert!(updated.contains(body), "{start:?} to {end:?}");
                let html = asciidoc_html5::convert_with(&updated, &preview_options());
                assert!(
                    html.contains(&format!("id=\"block\" class=\"{class} wide\"")),
                    "{html}"
                );
                assert!(html.contains("<strong>emphasis</strong>"), "{html}");
            }
        }
    }

    #[test]
    fn unwrap_keeps_child_metadata_source_and_focus() {
        let source = "= Guide\r\n\r\nBefore.\r\n\r\n[NOTE]\r\n====\r\n\r\n[[inner]]\r\n.Child title\r\n[.key]\r\nChild body.  \r\n\r\n* First\r\n* Second\r\n====\r\n\r\nAfter <<inner>>.\r\n";
        assert!(can_unwrap(source, 5));
        let (updated, focus) = unwrap(source, 6).unwrap();
        assert_eq!(
            updated,
            "= Guide\r\n\r\nBefore.\r\n\r\n\r\n[[inner]]\r\n.Child title\r\n[.key]\r\nChild body.  \r\n\r\n* First\r\n* Second\r\n\r\nAfter <<inner>>.\r\n"
        );
        assert_eq!(focus, 6);
        let html = asciidoc_html5::convert_with(&updated, &preview_options());
        assert!(html.contains("href=\"#inner\"") && html.contains("Child title"));
        assert!(!html.contains("admonitionblock"));
    }

    #[test]
    fn unwraps_a_titled_container_and_keeps_its_labelled_anchor() {
        let source = "= Guide\r\n\r\nSee <<station-check>>.\r\n\r\n[[station-check,Station check]]\r\n.Check the *gauge*.\r\n====\r\nWake the instrument.\r\n\r\n* Record the time.\r\n====\r\n\r\nKeep this note.\r\n";
        let expected = source
            .replace(
                ".Check the *gauge*.\r\n====\r\n",
                "Check the *gauge*.\r\n\r\n",
            )
            .replace("\r\n====\r\n", "\r\n");
        assert_eq!(unwrap_keep_title(source, 7).unwrap(), (expected.clone(), 6));
        let styled = source.replace(".Check the", "[.inspection]\r\n.Check the");
        assert_eq!(
            unwrap_keep_title(&styled, 8).unwrap().0,
            expected.replace("Check the *gauge*.", "[.inspection]\r\nCheck the *gauge*.")
        );
    }

    #[test]
    fn replacing_an_example_with_its_title_keeps_the_whole_group_together() {
        for marker in [
            "[#meter.inspection%unbreakable]",
            "[#meter.inspection,opts=\"unbreakable\"]",
            "[#meter.inspection]\r\n[%unbreakable]",
        ] {
            let source = format!("= Guide\r\n\r\nSee <<meter>>.\r\n\r\n{marker}\r\n.Read the dial\r\n====\r\nCheck twice.\r\n====\r\n\r\nKeep this outside.\r\n");
            let (changed, title) = unwrap_keep_title(&source, 5).unwrap();
            assert_eq!(title, 8);
            assert_eq!(changed, "= Guide\r\n\r\nSee <<meter>>.\r\n\r\n[%unbreakable]\r\n--\r\n[#meter.inspection,reftext=\"Read the dial\"]\r\nRead the dial\r\n\r\nCheck twice.\r\n--\r\n\r\nKeep this outside.\r\n");
        }
    }

    #[test]
    fn keeps_named_labels_and_materializes_the_default_title_for_id_only_anchors() {
        for (original, anchor) in [
            ("[[meter]]", "[[meter,Read the dial]]"),
            ("[#meter]", "[#meter,reftext=\"Read the dial\"]"),
            (
                "[#meter.inspection.detail]",
                "[#meter.inspection.detail,reftext=\"Read the dial\"]",
            ),
            (
                "[id='meter',role='inspection detail']",
                "[id='meter',role='inspection detail',reftext=\"Read the dial\"]",
            ),
            ("[id='meter']", "[id='meter',reftext=\"Read the dial\"]"),
            (
                "[#meter,reftext='Step, one']",
                "[#meter,reftext='Step, one']",
            ),
        ] {
            let source = format!(
                "= Guide\r\n\r\nSee <<meter>>.\r\n\r\n{original}  \r\n.Read the dial\r\n====\r\nCheck twice.\r\n====\r\n"
            );
            let expected = format!(
                "= Guide\r\n\r\nSee <<meter>>.\r\n\r\n{anchor}  \r\nRead the dial\r\n\r\nCheck twice.\r\n"
            );
            assert_eq!(unwrap_keep_title(&source, 7).unwrap(), (expected, 6));
        }
        let short = "= Guide\n:xrefstyle: short\n\nSee <<meter>>.\n\n[#meter]\n.Read the dial\n====\nCheck twice.\n====\n";
        assert!(unwrap_keep_title(short, 8).is_err());
        let custom = short
            .replace(":xrefstyle: short\n", "")
            .replace("[#meter]", "[#meter,custom=retained]");
        assert!(unwrap_keep_title(&custom, 7).is_err());
    }

    #[test]
    fn unwrap_keeps_nested_structure_and_adds_only_needed_paragraph_boundaries() {
        let source = "****\nBefore.\n\n--\nInside.\n--\nAfter.\n****\n";
        let (updated, focus) = unwrap(source, 4).unwrap();
        assert_eq!(updated, "****\nBefore.\n\nInside.\n\nAfter.\n****\n");
        assert_eq!(focus, 4);
    }

    #[test]
    fn refuses_to_unwrap_when_the_wrapper_owns_visible_metadata() {
        for metadata in [
            "[[anchor]]\n",
            ".A title\n",
            "[.warning]\n",
            "[%unbreakable]\n",
            "[quote,An Author,Source]\n",
        ] {
            let source = format!("{metadata}____\nPassage.\n____\n");
            assert!(!can_unwrap(&source, 1));
            let error = unwrap(&source, 1).unwrap_err();
            assert!(error.contains("metadata"), "{error}");
        }
    }

    #[test]
    fn example_to_warning_keeps_exact_contents_and_metadata() {
        let source = "= Guide\r\n\r\n[[ex,Stable reference]]\r\n.Careful operation\r\n[.key%unbreakable,caption=Operation,attr=retained]\r\n=====  \r\nA paragraph.  \r\n\r\n* One\r\n* Two\r\n\r\n[source,rust]\r\n----\r\nfn main() {}\r\n----\r\n=====\r\n\r\nSee <<ex>>.\r\n";
        let (updated, line) = apply(source, 3, ContainerStyle::Warning).unwrap();
        assert_eq!(line, 3);
        assert_eq!(
            updated,
            source.replace("=====  \r\n", "[WARNING]\r\n=====  \r\n")
        );
        let html = asciidoc_html5::convert_with(&updated, &preview_options());
        assert!(
            html.contains("id=\"ex\" class=\"admonitionblock warning key\""),
            "{html}"
        );
        assert!(
            html.contains("Careful operation")
                && html.contains("<li>")
                && html.contains("href=\"#ex\"")
        );
    }

    #[test]
    fn every_admonition_variant_can_be_changed_in_the_same_open_container() {
        let source =
            "[NOTE#tip.info%unbreakable, attr=\"x,y\"]\r\n--\r\nText.\r\n\r\n* bullet\r\n--\r\n";
        for (style, keyword) in [
            (ContainerStyle::Note, "NOTE"),
            (ContainerStyle::Tip, "TIP"),
            (ContainerStyle::Important, "IMPORTANT"),
            (ContainerStyle::Caution, "CAUTION"),
            (ContainerStyle::Warning, "WARNING"),
        ] {
            let (updated, line) = apply(source, 2, style).unwrap();
            assert_eq!(updated, source.replace("[NOTE#", &format!("[{keyword}#")));
            assert_eq!(read(&updated, line).unwrap().style, style);
            let html = asciidoc_html5::convert_with(&updated, &preview_options());
            assert!(
                html.contains(&format!("admonitionblock {} info", keyword.to_lowercase())),
                "{html}"
            );
        }
    }

    #[test]
    fn chooses_distinct_delimiters_for_nested_containers() {
        let source = "====\n\n.Original sidebar\n****\nNested block.\n\n=====\nExisting example.\n=====\n****\n\n====\n";
        let (updated, line) = apply(source, 3, ContainerStyle::Example).unwrap();
        assert_eq!(line, 3);
        assert_eq!(updated, source.replace("****", "======"));
        assert_eq!(read(&updated, 1).unwrap().style, ContainerStyle::Example);
    }

    #[test]
    fn ordinary_compound_types_convert_with_their_exact_body() {
        let source =
            "[.wide]\n.Sidebar title\n****\nA paragraph.\n\n* Bullet\n****\n\nAnother paragraph.\n";
        for (style, delimiter) in [
            (ContainerStyle::Open, "--"),
            (ContainerStyle::Quote, "____"),
            (ContainerStyle::Example, "===="),
        ] {
            let (updated, line) = apply(source, 1, style).unwrap();
            assert_eq!(updated, source.replace("****", delimiter));
            assert_eq!(read(&updated, line).unwrap().style, style);
        }
    }

    #[test]
    fn a_restyled_quote_keeps_the_credit_and_focus_on_the_selected_body_line() {
        let source = "[quote,Jane,Book]\n____\nPassage.\n____\n";
        assert!(available_styles(source, 2).contains(&ContainerStyle::Sidebar));
        assert_eq!(
            apply_with_focus(source, 2, ContainerStyle::Sidebar, Some(3)).unwrap(),
            ("****\nPassage.\n\n— Jane, Book\n****\n".into(), 2)
        );
        let citation = "https://example.invalid/notes[Field notes]";
        let quote = format!(".Dial\r\n[quote#meter.inspection%unbreakable,Avery,'{citation}']\r\n____\r\nCheck twice.\r\n\r\n* First\r\n* Second\r\n____");
        let expected = format!(".Dial\r\n[TIP#meter.inspection%unbreakable]\r\n====\r\nCheck twice.\r\n\r\n* First\r\n* Second\r\n\r\n— Avery, {citation}\r\n====");
        assert_eq!(
            apply_with_focus(&quote, 3, ContainerStyle::Tip, Some(6)).unwrap(),
            (expected, 6)
        );
        let citation = "[quote,citetitle='Manual, Volume 2']\n____\nPassage.\n____";
        assert_eq!(
            apply(citation, 1, ContainerStyle::Sidebar).unwrap().0,
            "****\nPassage.\n\nManual, Volume 2\n****"
        );
        assert!(
            apply("[quote,\"A *literal* name\"]\n____\nPassage.\n____", 1, ContainerStyle::Sidebar).is_err()
        );
    }

    #[test]
    fn refuses_conversions_that_collide_with_an_open_block() {
        let source = "--\n\n****\nNested text.\n****\n\n--\n";
        assert!(!available_styles(source, 3).contains(&ContainerStyle::Open));
        assert!(
            apply(source, 3, ContainerStyle::Open)
                .unwrap_err()
                .contains("delimiter")
        );
    }
}
