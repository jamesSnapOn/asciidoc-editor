//! Properties of a source-mapped inline image macro. HTML consumes the pixel
//! dimensions and tooltip. The PDF converter consumes print width, scale, and
//! fit, and both backends consume the link.

use std::{collections::BTreeMap, ops::Range};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock, SimpleBlockStyle},
    inlines::InlineNode,
};

use crate::{
    render::{SourceLocations, preview_options},
    source::{self, LineRange},
};

#[derive(Clone, Copy)]
pub(crate) struct InlineImagePosition {
    pub(crate) lines: LineRange,
    pub(crate) occurrence: usize,
    pub(crate) matching_images: usize,
    pub(crate) host: InlineImageHost,
}

impl InlineImagePosition {
    pub(crate) fn figure_placement(self, source: &str, image: &str) -> FigurePlacement {
        let label = match self.host {
            InlineImageHost::Paragraph => "Place the image after this paragraph",
            InlineImageHost::Heading => "Place the image below this heading",
            InlineImageHost::TableCell {
                outer_table_line, ..
            } if outer_table_line != self.lines.start => "Place the image after the outer table",
            InlineImageHost::TableCell { .. } => "Place the image after this table",
        };
        let replacement_heading = matches!(self.host, InlineImageHost::Heading)
            && source::heading_text(&source::text_of(source, self.lines)).trim() == image;
        FigurePlacement {
            label,
            replacement_heading,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FigurePlacement {
    pub(crate) label: &'static str,
    pub(crate) replacement_heading: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum InlineImageHost {
    Paragraph,
    Heading,
    TableCell {
        outer_table_line: usize,
        row: usize,
        cell: usize,
        paragraph_source_line: Option<usize>,
    },
}

pub(crate) struct MovedFigure {
    pub(crate) source: String,
    pub(crate) line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FigureTextPlacement {
    PreviousParagraphEnd,
    NextParagraphStart,
    ParagraphCaret(FigureTextCaret),
}

impl FigureTextPlacement {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::PreviousParagraphEnd => "Move to end of previous paragraph",
            Self::NextParagraphStart => "Move to start of next paragraph",
            Self::ParagraphCaret(_) => "Move image here",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FigureTextCaret {
    pub(crate) lines: LineRange,
    pub(crate) byte: usize,
}

impl FigureTextCaret {
    pub(crate) fn after_figure_update(
        self,
        before: &str,
        after: &str,
        figure: usize,
    ) -> Option<Self> {
        let mut next = self;
        if self.lines.start > figure {
            let shift = after.lines().count() as isize - before.lines().count() as isize;
            next.lines = LineRange {
                start: self.lines.start.checked_add_signed(shift)?,
                end: self.lines.end.checked_add_signed(shift)?,
            };
        }
        (source::text_of(before, self.lines) == source::text_of(after, next.lines)).then_some(next)
    }
}

pub(crate) fn figure_text_destinations(
    source: &str,
    figure_line: usize,
) -> Vec<(FigureTextPlacement, usize)> {
    let (document, _) = crate::section_styles::load_with_options(source, preview_options());
    let locations = SourceLocations::new(&document, source);
    let Some(figure) = figure_at(&document, &locations, figure_line) else {
        return Vec::new();
    };
    let Some(neighbors) = figure_neighbors(document.child_blocks(), figure) else {
        return Vec::new();
    };
    neighbors
        .into_iter()
        .filter_map(|(placement, block)| {
            let range = ordinary_paragraph(&locations, block?)?;
            Some((placement, range.start))
        })
        .collect()
}

pub(crate) fn move_figure_to_text(
    original: &str,
    figure_line: usize,
    placement: FigureTextPlacement,
    keep_caption: bool,
) -> Result<MovedFigure, String> {
    let (before, options) = crate::section_styles::load_with_options(
        original,
        preview_options().source_locations(false),
    );
    let loc = SourceLocations::new(&before, original);
    let figure =
        figure_at(&before, &loc, figure_line).ok_or("This figure could not be located safely.")?;
    let span = loc.range(figure.span()).ok_or(UNMAPPED)?;
    let full_figure = whole_lines(original, span).ok_or(UNMAPPED)?;
    let inline = inline_figure_markup(
        figure,
        &original[full_figure.clone()],
        keep_caption,
        &original[..full_figure.start],
        &options,
    )?;
    let inline_markup = format!(
        "{}{}",
        inline
            .anchor
            .as_ref()
            .map_or("", |anchor| anchor.source.as_str()),
        inline.image
    );
    let destination = match placement {
        FigureTextPlacement::ParagraphCaret(caret) => before
            .descendant_blocks()
            .find(|block| ordinary_paragraph(&loc, block) == Some(caret.lines)),
        _ => figure_neighbors(before.child_blocks(), figure).and_then(|neighbors| {
            neighbors
                .into_iter()
                .find_map(|(kind, block)| if kind == placement { block } else { None })
        }),
    }
    .ok_or("Choose a position within an editable paragraph.")?;
    let range = ordinary_paragraph(&loc, destination)
        .ok_or("Choose a figure beside an editable paragraph.")?;
    let paragraph_bytes = whole_lines(original, range).ok_or(UNMAPPED)?;
    let (offset, left, right) = match placement {
        FigureTextPlacement::PreviousParagraphEnd => {
            let visible =
                original[paragraph_bytes.clone()].trim_end_matches(['\r', '\n', ' ', '\t']);
            let content = visible.strip_suffix(" +").unwrap_or(visible);
            (content.len(), " ", "")
        }
        FigureTextPlacement::NextParagraphStart => (0, "", " "),
        FigureTextPlacement::ParagraphCaret(caret) => {
            let raw = original[paragraph_bytes.clone()].trim_end_matches(['\r', '\n', ' ', '\t']);
            let prefix = raw.get(..caret.byte).ok_or(UNMAPPED)?;
            let suffix = raw.get(caret.byte..).ok_or(UNMAPPED)?;
            let left = if prefix
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            {
                " "
            } else {
                ""
            };
            let right = if suffix.chars().next().is_some_and(char::is_alphanumeric) {
                " "
            } else {
                ""
            };
            (caret.byte, left, right)
        }
    };
    let insertion = (
        paragraph_bytes.start + offset,
        format!("{left}{inline_markup}{right}"),
    );
    let (removed, replacement) = if let Some(caption) = &inline.caption {
        let authored = &original[full_figure.clone()];
        let ending = if authored.ends_with("\r\n") {
            "\r\n"
        } else if authored.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        // A counter in block metadata advances during the publisher's parse
        // pass. Keep it in that pass at the same location. Moving the token
        // into body text would start a separate numbering sequence.
        let metadata = inline.counter_metadata.as_ref().map_or_else(String::new, |line| {
            let eol = if authored.contains("\r\n") { "\r\n" } else { "\n" };
            format!("{line}{eol}")
        });
        (full_figure, format!("{metadata}{}{ending}", caption.source))
    } else {
        (figure_removal(original, full_figure), String::new())
    };
    let mut edited = original.to_owned();
    let line = if removed.end <= insertion.0 {
        edited.insert_str(insertion.0, &insertion.1);
        edited.replace_range(removed.clone(), &replacement);
        range.start + replacement.bytes().filter(|&byte| byte == b'\n').count()
            - original[removed]
                .bytes()
                .filter(|&byte| byte == b'\n')
                .count()
    } else if insertion.0 <= removed.start {
        edited.replace_range(removed, &replacement);
        edited.insert_str(insertion.0, &insertion.1);
        range.start
    } else {
        return Err(UNMAPPED.into());
    };

    let after = asciidoc_html5::load_with(&edited, &options);
    let loc = SourceLocations::new(&after, &edited);
    let after_paragraph = after
        .descendant_blocks()
        .find(|block| ordinary_paragraph(&loc, block).is_some_and(|range| range.start == line))
        .ok_or(UNMAPPED)?;
    let Block::Simple(paragraph) = after_paragraph else {
        return Err(UNMAPPED.into());
    };
    let kept_caption = if let Some(caption) = &inline.caption {
        let lines = LineRange::single(span.start + usize::from(inline.counter_metadata.is_some()));
        let block = after
            .descendant_blocks()
            .find(|block| ordinary_paragraph(&loc, block) == Some(lines))
            .ok_or("The caption would become a different kind of block at this location.")?;
        let Block::Simple(text) = block else {
            return Err(UNMAPPED.into());
        };
        if source::text_of(&edited, lines) != caption.source
            || !same_caption_content(figure, caption, text.content().inlines(), &options)
        {
            return Err("The caption's text or formatting would change at this location.".into());
        }
        Some(block)
    } else {
        None
    };
    let inline_images = paragraph.content().inlines().iter().filter(|node| {
        matches!(node, InlineNode::Image(image) if !image.is_icon && image.span().data() == inline.image)
    });
    let Block::Simple(original_paragraph) = destination else {
        return Err(UNMAPPED.into());
    };
    let existing_images = original_paragraph.content().inlines().iter().filter(|node| {
        matches!(node, InlineNode::Image(image) if !image.is_icon && image.span().data() == inline.image)
    });
    let preserves_inline = if matches!(placement, FigureTextPlacement::ParagraphCaret(_))
        || inline.anchor.is_some()
    {
        let line_endings = original.as_bytes()[paragraph_bytes.start..insertion.0]
            .windows(2)
            .filter(|pair| *pair == b"\r\n")
            .count();
        let start = paragraph.content().original().byte_offset() + offset - line_endings;
        let insertion = FigureTextInsertion {
            range: start..start + insertion.1.len(),
            macro_start: start + left.len(),
            figure: &inline,
        };
        let mut found = FoundInlineFigure::default();
        let revised = inline_meaning(paragraph.content().inlines(), Some(&insertion), &mut found);
        found.image
            && found.anchor == inline.anchor.is_some()
            && revised.is_some()
            && revised
                == inline_meaning(
                    original_paragraph.content().inlines(),
                    None,
                    &mut FoundInlineFigure::default(),
                )
    } else {
        inline_images.count() == existing_images.count() + 1
    };
    if !preserves_inline
        || figure_text_outline(&before, Some(figure), destination)
            != figure_text_outline(&after, kept_caption, after_paragraph)
    {
        return Err("The move would change how the surrounding text is interpreted.".into());
    }
    check_reference_effects(
        &before,
        &after,
        &options,
        inline.anchor.as_ref().map(|anchor| anchor.id.as_str()),
        kept_caption.is_some(),
    )?;
    Ok(MovedFigure {
        source: edited,
        line,
    })
}

#[derive(PartialEq, Eq)]
enum InlineMeaning<'src> {
    Text(String),
    Styled(
        asciidoc_parser::inlines::StyleVariant,
        asciidoc_parser::inlines::SpanForm,
        String,
        Vec<Self>,
    ),
    Source(std::mem::Discriminant<InlineNode<'src>>, String),
}

struct FigureTextInsertion<'a> {
    range: Range<usize>,
    macro_start: usize,
    figure: &'a InlineFigure,
}

#[derive(Default)]
struct FoundInlineFigure {
    image: bool,
    anchor: bool,
}

/// Compare text and formatting after removing only the inserted inline macros.
fn inline_meaning<'src>(
    nodes: &[InlineNode<'src>],
    insertion: Option<&FigureTextInsertion<'_>>,
    found: &mut FoundInlineFigure,
) -> Option<Vec<InlineMeaning<'src>>> {
    let mut meaning = Vec::new();
    for node in nodes {
        let span = node.span();
        let raw = span.data();
        let start = span.byte_offset();
        let mut overlap = None;
        if let Some(insertion) = insertion {
            let mut image_start = insertion.macro_start;
            if let Some(anchor) = &insertion.figure.anchor {
                if start == insertion.macro_start
                    && raw == anchor.source
                    && matches!(node, InlineNode::Anchor(node) if !node.is_bibliography && node.id.as_ref() == anchor.id)
                {
                    found.anchor = true;
                    continue;
                }
                image_start += anchor.source.len();
            }
            if start == image_start
                && raw == insertion.figure.image
                && matches!(node, InlineNode::Image(image) if !image.is_icon)
            {
                found.image = true;
                continue;
            }
            let left = start.max(insertion.range.start);
            let right = (start + raw.len()).min(insertion.range.end);
            if left < right {
                overlap = Some(left - start..right - start);
            }
        }
        match node {
            InlineNode::Text { value, .. } => {
                let mut value = value.to_string();
                if let Some(overlap) = overlap {
                    if value != raw {
                        return None;
                    }
                    value.replace_range(overlap, "");
                }
                if let Some(InlineMeaning::Text(previous)) = meaning.last_mut() {
                    previous.push_str(&value);
                } else if !value.is_empty() {
                    meaning.push(InlineMeaning::Text(value));
                }
            }
            InlineNode::Styled(style) => {
                let mut authored = raw.to_owned();
                if let Some(overlap) = overlap {
                    authored.replace_range(overlap, "");
                }
                let children = inline_meaning(&style.children, insertion, found)?;
                meaning.push(InlineMeaning::Styled(
                    style.variant,
                    style.form,
                    authored,
                    children,
                ));
            }
            _ => {
                if overlap.is_some() {
                    return None;
                }
                meaning.push(InlineMeaning::Source(
                    std::mem::discriminant(node),
                    raw.to_owned(),
                ));
            }
        }
    }
    Some(meaning)
}

type FigureNeighbors<'a> = [(FigureTextPlacement, Option<&'a Block<'a>>); 2];

fn figure_neighbors<'a>(
    mut children: impl Iterator<Item = &'a Block<'a>>,
    figure: &'a Block<'a>,
) -> Option<FigureNeighbors<'a>> {
    let mut previous = None;
    while let Some(block) = children.next() {
        if std::ptr::eq(block, figure) {
            return Some([
                (FigureTextPlacement::PreviousParagraphEnd, previous),
                (FigureTextPlacement::NextParagraphStart, children.next()),
            ]);
        }
        if let Some(neighbors) = figure_neighbors(block.child_blocks(), figure) {
            return Some(neighbors);
        }
        previous = Some(block);
    }
    None
}

fn ordinary_paragraph(loc: &SourceLocations<'_>, block: &Block<'_>) -> Option<LineRange> {
    let Block::Simple(paragraph) = block else {
        return None;
    };
    let body = paragraph.content().original();
    if paragraph.style() != SimpleBlockStyle::Paragraph || body.col() != 1 {
        return None;
    }
    loc.range(body)
}

fn whole_lines(source: &str, range: LineRange) -> Option<Range<usize>> {
    let mut lines = source.split_inclusive('\n');
    let start = lines
        .by_ref()
        .take(range.start.checked_sub(1)?)
        .map(str::len)
        .sum();
    let mut end = start;
    for _ in range.start..=range.end {
        end += lines.next()?.len();
    }
    Some(start..end)
}

struct InlineFigure {
    image: String,
    anchor: Option<InlineFigureAnchor>,
    caption: Option<FigureCaption>,
    counter_metadata: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptionOrigin {
    TitleLine,
    BlockAttribute,
    MacroAttribute,
}

struct FigureCaption {
    source: String,
    origin: CaptionOrigin,
}

struct InlineFigureAnchor {
    id: String,
    source: String,
}

fn simple_figure_anchor(
    figure: &Block<'_>,
    spelling: &str,
    id: &str,
    resolve: &impl Fn(&str) -> Option<String>,
) -> Option<InlineFigureAnchor> {
    crate::inline_authoring::InlineKind::Anchor
        .build(id, "", "")
        .ok()?;
    let label = if let Some(body) = spelling
        .strip_prefix("[[")
        .and_then(|line| line.strip_suffix("]]"))
    {
        let (raw_id, label) = body
            .split_once(',')
            .map_or((body, None), |(id, label)| (id, Some(label)));
        if raw_id != id
            || figure.anchor().is_none_or(|anchor| anchor.data() != id)
            || figure.anchor_reftext().map(|anchor| anchor.data()) != label
            || label.is_some_and(|label| {
                label.is_empty()
                    || label.trim() != label
                    || resolve(label).is_none_or(|value| {
                        value.is_empty()
                            || value.trim() != value
                            || value.contains(['[', ']', '<', '>', '\\', '+'])
                            || value.chars().any(char::is_control)
                    })
            })
        {
            return None;
        }
        label
    } else if figure.anchor().is_none()
        && figure.anchor_reftext().is_none()
        && figure.attrlist().and_then(|list| list.id()) == Some(id)
        && (spelling == format!("[id=\"{id}\"]")
            || spelling == format!("[id={id}]")
            || spelling == format!("[#{id}]"))
    {
        None
    } else {
        return None;
    };
    Some(InlineFigureAnchor {
        id: id.into(),
        source: format!("anchor:{id}[{}]", label.unwrap_or_default()),
    })
}

fn ordinary_caption(nodes: &[InlineNode<'_>]) -> bool {
    nodes.iter().all(|node| match node {
        InlineNode::Text { .. } | InlineNode::CharRef { .. } => true,
        InlineNode::Styled(style) => ordinary_caption(&style.children),
        _ => false,
    })
}

fn named_caption(value: &str, origin: CaptionOrigin) -> Result<FigureCaption, String> {
    let source = if let Some(quote @ ('"' | '\'')) = value.chars().next() {
        value
            .strip_prefix(quote)
            .and_then(|value| value.strip_suffix(quote))
            .ok_or(UNMAPPED)?
    } else {
        value
    };
    if source.is_empty()
        || source != source.trim_start()
        || source.contains(['\n', '\r', '\\', '{', '}'])
    {
        return Err("This named caption could not be kept as ordinary text safely.".into());
    }
    Ok(FigureCaption {
        source: source.into(),
        origin,
    })
}

fn same_caption_content(
    figure: &Block<'_>,
    caption: &FigureCaption,
    paragraph: &[InlineNode<'_>],
    options: &asciidoc_html5::Options,
) -> bool {
    let probe = (caption.origin == CaptionOrigin::BlockAttribute).then(|| {
        asciidoc_html5::load_with(
            &format!(".{}\nimage::caption.png[]", caption.source),
            options,
        )
    });
    let expected = probe
        .as_ref()
        .and_then(|document| {
            document
                .descendant_blocks()
                .find(|block| matches!(block, Block::Media(_)))
        })
        .unwrap_or(figure);
    if expected.title() != figure.title() {
        return false;
    }
    expected.title_content().is_some_and(|title| {
        let meaning = |nodes| inline_meaning(nodes, None, &mut FoundInlineFigure::default());
        ordinary_caption(title.inlines()) && meaning(title.inlines()) == meaning(paragraph)
    })
}

fn inline_figure_markup(
    figure: &Block<'_>,
    raw: &str,
    keep_caption: bool,
    preceding: &str,
    options: &asciidoc_html5::Options,
) -> Result<InlineFigure, String> {
    let Block::Media(media) = figure else {
        return Err(UNMAPPED.into());
    };
    let mut metadata = raw.lines().rev();
    let macro_text = metadata
        .next()
        .ok_or(UNMAPPED)?
        .trim_end_matches([' ', '\t']);
    let body = macro_text.strip_prefix("image::").ok_or(UNMAPPED)?;
    let mut inline = format!("image:{body}");
    let (_, _, start, end) = image_parts(&inline).ok_or(UNMAPPED)?;
    let attrs = attributes(&inline[start..end]).ok_or(UNMAPPED)?;
    let mut titles = attrs
        .iter()
        .enumerate()
        .filter(|(_, attr)| attr.name == Some("title"));
    let macro_title = titles.next();
    if titles.next().is_some() {
        return Err("Choose a single figure title before moving the image into text.".into());
    }
    let has_title = macro_title.is_some()
        || figure.title_source().is_some()
        || figure.title().is_some_and(|title| !title.is_empty());
    if has_title && !keep_caption {
        return Err("Choose to keep the caption as a paragraph before moving this image.".into());
    }
    let mut caption = macro_title
        .map(|(_, title)| named_caption(title.value, CaptionOrigin::MacroAttribute))
        .transpose()?;
    let mut caption_prefix = false;
    let mut counter_metadata = None;
    let mut anchor = None;
    let id = figure.id();
    // Resolve only ordinary document attributes, at the figure's location.
    // Counters, assignments, missing fields and other effects cannot be
    // discarded with a caption prefix or relocated inside a reference.
    let context = std::cell::OnceCell::new();
    let resolve = |value: &str| {
        if !value.contains(['{', '}']) {
            return Some(value.to_owned());
        }
        let document = context.get_or_init(|| asciidoc_html5::load_with(preceding, options));
        source::expand_image_placement(value, document)
    };
    let invalid_anchor =
        "Only a single figure anchor with text or ordinary formatting can move into text.";
    for metadata in metadata {
        if macro_title.is_some() && metadata.starts_with('.') {
            return Err("Choose a single figure title before moving the image into text.".into());
        }
        if let Some(text) = metadata.strip_prefix('.')
            && figure
                .title_source()
                .is_some_and(|title| title.data().trim_end() == text.trim_end())
            && caption.is_none()
            && keep_caption
        {
            if !figure
                .title_content()
                .is_some_and(|title| ordinary_caption(title.inlines()))
            {
                return Err(
                    "This caption contains elements that cannot move safely into a paragraph."
                        .into(),
                );
            }
            caption = Some(FigureCaption {
                source: text.to_owned(),
                origin: CaptionOrigin::TitleLine,
            });
        } else if let Some(title) = single_figure_attribute(metadata, "title") {
            if caption.is_some() {
                return Err(
                    "Choose a single figure title before moving the image into text.".into(),
                );
            }
            if !keep_caption {
                return Err(
                    "Choose to keep the caption as a paragraph before moving this image.".into(),
                );
            }
            caption = Some(named_caption(title, CaptionOrigin::BlockAttribute)?);
        } else if keep_caption
            && !caption_prefix
            && let Some(value) = single_figure_attribute(metadata, "caption")
            && (resolve(value).is_some() || source::CaptionSequence::read(value).is_some())
        {
            caption_prefix = true;
            if source::CaptionSequence::read(value).is_some() {
                counter_metadata = Some(metadata.to_owned());
            }
        } else if let Some(id) = id {
            if anchor.is_some() {
                return Err(invalid_anchor.into());
            }
            anchor = Some(
                simple_figure_anchor(figure, metadata.trim_end(), id, &resolve)
                    .ok_or(invalid_anchor)?,
            );
        } else {
            return Err("This figure has block metadata that cannot move into text.".into());
        }
    }
    if id.is_some() != anchor.is_some() || (anchor.is_none() && figure.anchor_reftext().is_some()) {
        return Err(invalid_anchor.into());
    }
    if (has_title || caption_prefix) && caption.is_none() {
        return Err("Only a caption on its own title line can be kept as a paragraph.".into());
    }
    if caption.is_some() && anchor.is_some() && figure.anchor_reftext().is_none() {
        return Err("This caption supplies the figure’s reference text. Its anchor needs an explicit reference label for this move.".into());
    }
    let layout = source::image_layout(macro_text, 1).ok_or(UNMAPPED)?;
    if !layout.align.is_empty() || !layout.float.is_empty() || layout.thumbnail {
        return Err(
            "Clear the figure's alignment, float, or thumbnail layout before moving it into text."
                .into(),
        );
    }
    if layout.pdf_width.ends_with("vw") || layout.scaled_width.ends_with("vw") {
        return Err(
            "Choose a PDF width that works in text. Page-width units apply only to figures.".into(),
        );
    }
    let last_position = attrs
        .iter()
        .rposition(|attr| attr.name.is_none() && !attr.value.is_empty());
    let mut discarded = None;
    for (index, attr) in attrs.iter().enumerate() {
        match attr.name {
            Some(
                "alt" | "width" | "height" | "pdfwidth" | "scaledwidth" | "scale" | "fit" | "link"
                | "window" | "role" | "format" | "fallback" | "opts" | "options",
            ) => {}
            Some("title") if macro_title.is_some_and(|(position, _)| position == index) => {}
            Some("caption")
                if caption.is_some()
                    && !caption_prefix
                    && discarded.is_none()
                    && (resolve(attr.value).is_some() || source::CaptionSequence::read(attr.value).is_some())
                    && last_position.is_none_or(|position| index > position) =>
            {
                if source::CaptionSequence::read(attr.value).is_some() {
                    counter_metadata = Some(format!("[{}]", attr.field.trim()));
                }
                discarded = Some(index);
            }
            Some("caption" | "title") => {
                return Err(
                    "Remove the figure caption settings before moving the image into text.".into(),
                );
            }
            Some("id" | "reftext") => {
                return Err(
                    "This figure has an anchor. Moving it inline could break its cross-references."
                        .into(),
                );
            }
            None if index < 3 || attr.value.is_empty() => {}
            Some(name) => {
                return Err(format!(
                    "The figure setting “{name}” cannot be preserved in an inline image."
                ));
            }
            None => {
                return Err(
                    "The figure has extra positional settings that cannot be preserved in text."
                        .into(),
                );
            }
        }
    }
    let title_slot = macro_title.map(|(position, _)| position);
    if title_slot.is_some() || discarded.is_some() {
        let fields = attrs
            .iter()
            .enumerate()
            .filter_map(|(index, attr)| {
                if Some(index) == title_slot {
                    // A named entry still occupied a positional slot.
                    last_position
                        .is_some_and(|position| index < position)
                        .then_some("")
                } else {
                    (Some(index) != discarded).then_some(attr.field)
                }
            })
            .collect::<Vec<_>>();
        inline.replace_range(start..end, &fields.join(","));
    }
    if media
        .macro_attrlist()
        .options()
        .into_iter()
        .any(|option| !matches!(option, "nofollow" | "noopener" | "inline" | "interactive"))
        || !maps_entire_image(&inline)
    {
        return Err(
            "The figure's source or options cannot be preserved as an inline image.".into(),
        );
    }
    Ok(InlineFigure {
        image: inline,
        anchor,
        caption,
        counter_metadata,
    })
}

fn single_figure_attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let fields = attributes(line.trim_end().strip_prefix('[')?.strip_suffix(']')?)?;
    match fields.as_slice() {
        [field] if field.name == Some(name) => Some(field.value),
        _ => None,
    }
}

fn figure_removal(source: &str, mut removed: Range<usize>) -> Range<usize> {
    let next = source[removed.end..].split_inclusive('\n').next();
    if let Some(blank) = next.filter(|line| line.trim().is_empty()) {
        removed.end += blank.len();
    } else if let Some(blank) = source[..removed.start]
        .split_inclusive('\n')
        .next_back()
        .filter(|line| line.trim().is_empty())
    {
        removed.start -= blank.len();
        if removed.end == source.len() && !source.ends_with('\n') {
            let prefix = &source[..removed.start];
            removed.start -= if prefix.ends_with("\r\n") {
                2
            } else {
                usize::from(prefix.ends_with('\n'))
            };
        }
    }
    removed
}

fn figure_text_outline<'a>(
    document: &'a Document<'_>,
    figure: Option<&Block<'_>>,
    destination: &Block<'_>,
) -> Vec<(usize, String, String, String)> {
    fn walk<'a>(
        children: impl Iterator<Item = &'a Block<'a>>,
        hierarchy: usize,
        skipped: Option<&Block<'_>>,
        changed: &Block<'_>,
        outline: &mut Vec<(usize, String, String, String)>,
    ) {
        for block in children {
            if skipped.is_some_and(|skipped| std::ptr::eq(block, skipped)) {
                continue;
            }
            // The parser adds this wrapper for content before the first
            // section. It disappears when the relocated figure was its only child.
            if matches!(block, Block::Preamble(_))
                && let Some(skipped) = skipped
            {
                let mut children = block.child_blocks();
                if children
                    .next()
                    .is_some_and(|child| std::ptr::eq(child, skipped))
                    && children.next().is_none()
                {
                    continue;
                }
            }
            let raw = if !std::ptr::eq(block, changed) && block.child_blocks().next().is_none() {
                block.span().data().trim_end()
            } else {
                ""
            };
            outline.push((
                hierarchy,
                block.resolved_context().to_string(),
                block.id().unwrap_or_default().into(),
                raw.into(),
            ));
            walk(
                block.child_blocks(),
                hierarchy + 1,
                skipped,
                changed,
                outline,
            );
        }
    }
    let mut outline = Vec::new();
    walk(
        document.child_blocks(),
        0,
        figure,
        destination,
        &mut outline,
    );
    outline
}

pub(crate) fn move_to_figure(
    original: &str,
    position: InlineImagePosition,
    old: &str,
    new: &str,
    replacement_heading: &str,
) -> Result<MovedFigure, String> {
    let options = preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(original, &options);
    match position.host {
        InlineImageHost::Paragraph => {
            move_from_paragraph(original, position, old, new, &before, &options)
        }
        InlineImageHost::Heading => move_from_heading(
            original,
            position,
            old,
            new,
            replacement_heading,
            &before,
            &options,
        ),
        InlineImageHost::TableCell { .. } => {
            move_from_cell(original, position, old, new, &before, &options)
        }
    }
}

pub(crate) fn delete_inline_image(
    original: &str,
    position: InlineImagePosition,
    image: &str,
) -> Result<(String, Option<usize>), String> {
    let options = preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(original, &options);
    let line = position.lines.start;
    let (edited, focus) = match position.host {
        InlineImageHost::Paragraph => {
            let body = source::text_of(original, position.lines);
            let revised = remove_from_text(&body, position, image, &options)?;
            if revised.trim().is_empty() {
                let deletion = crate::block_edit::delete_block(original, line)?;
                return Ok((deletion.source, deletion.focus_line));
            }
            (source::replace(original, position.lines, &revised), line)
        }
        InlineImageHost::Heading => {
            let written = source::text_of(original, position.lines);
            source::heading_level(&written).ok_or(UNMAPPED)?;
            let title = source::heading_text(&written);
            let revised = remove_from_text(title, position, image, &options)?;
            if revised.trim().is_empty() {
                return Err("Add text to the heading before removing its only image.".into());
            }
            let prefix = &written[..written.len() - title.len()];
            (
                source::replace(original, position.lines, &format!("{prefix}{revised}")),
                line,
            )
        }
        InlineImageHost::TableCell { .. } => remove_from_cell(original, position, image, &options)?,
    };
    let after = asciidoc_html5::load_with(&edited, &options);
    if flow_block_count(&after) != flow_block_count(&before) {
        return Err(
            "Deleting this image would change the structure of its surrounding content.".into(),
        );
    }
    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) =
        crate::section_edit::broken_target(&before, &after, &original_html, &edited_html)
    {
        return Err(format!(
            "Deleting this image would break the link to “{id}”."
        ));
    }
    Ok((edited, Some(focus)))
}

fn move_from_paragraph(
    original: &str,
    position: InlineImagePosition,
    old: &str,
    new: &str,
    before: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<MovedFigure, String> {
    let locations = SourceLocations::new(before, original);
    let paragraph = before
        .descendant_blocks()
        .find_map(|block| {
            let Block::Simple(paragraph) = block else {
                return None;
            };
            let body = paragraph.content().original();
            (paragraph.style() == SimpleBlockStyle::Paragraph
                && locations.range(body) == Some(position.lines))
            .then_some(paragraph)
        })
        .ok_or(UNMAPPED)?;
    let has_paragraph_title = paragraph.title_source().is_some();
    let matches: Vec<_> = paragraph
        .content()
        .inlines()
        .iter()
        .filter_map(|node| match node {
            InlineNode::Image(image) if !image.is_icon && image.span().data() == old => {
                Some(image.span())
            }
            _ => None,
        })
        .collect();
    let paragraph = paragraph.content().original();
    if matches.len() != position.matching_images {
        return Err(UNMAPPED.into());
    }
    let image = *matches.get(position.occurrence).ok_or(UNMAPPED)?;
    let local_offset = image
        .byte_offset()
        .checked_sub(paragraph.byte_offset())
        .ok_or(UNMAPPED)?;
    let prefix = paragraph.data().get(..local_offset).ok_or(UNMAPPED)?;
    let line_delta = prefix.bytes().filter(|byte| *byte == b'\n').count();
    let column = prefix.rsplit('\n').next().unwrap_or_default().len();

    let mut previous_bytes = 0;
    let lines = original
        .split_inclusive('\n')
        .map(|line| {
            let start = previous_bytes;
            previous_bytes += line.len();
            (start, line)
        })
        .skip(position.lines.start - 1)
        .take(position.lines.line_count())
        .collect::<Vec<_>>();
    let (start, first) = lines.first().copied().ok_or(UNMAPPED)?;
    let (last_start, last) = lines.last().copied().ok_or(UNMAPPED)?;
    let end = last_start + last.len();
    let (line_start, image_line) = lines.get(line_delta).copied().ok_or(UNMAPPED)?;
    let image_start = line_start + column;
    let image_end = image_start + old.len();
    if original.get(image_start..image_end) != Some(old) {
        return Err(UNMAPPED.into());
    }
    let image_line = image_line.trim_end_matches(['\r', '\n']);
    let before_image = image_line.get(..column).ok_or(UNMAPPED)?;
    let after_image = image_line.get(column + old.len()..).ok_or(UNMAPPED)?;
    let removed = removal_range(image_start, image_end, before_image, after_image, original);
    let ending = if last.ends_with("\r\n") || !last.ends_with('\n') && first.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut remaining = original[start..end].to_owned();
    remaining.replace_range(removed.start - start..removed.end - start, "");
    let keeps_paragraph = !remaining.trim().is_empty();
    let (figure, caption) = figure_markup(new, keeps_paragraph || !has_paragraph_title, options)?;
    let mut replacement = String::new();
    if keeps_paragraph {
        replacement.push_str(remaining.trim_end_matches(['\r', '\n']));
        replacement.push_str(ending);
        replacement.push_str(ending);
    }
    if let Some(caption) = caption {
        replacement.push_str(&caption);
        replacement.push_str(ending);
    }
    let line = position.lines.start + replacement.bytes().filter(|byte| *byte == b'\n').count();
    replacement.push_str(&figure);
    if end < original.len() || original.ends_with('\n') {
        replacement.push_str(ending);
    }
    if end < original.len()
        && original[end..]
            .lines()
            .next()
            .is_some_and(|line| !line.trim().is_empty())
    {
        replacement.push_str(ending);
    }

    let mut edited = original.to_owned();
    edited.replace_range(start..end, &replacement);
    let after = asciidoc_html5::load_with(&edited, options);
    let new_locations = SourceLocations::new(&after, &edited);
    let mapped_figure = after.descendant_blocks().find(|block| {
        matches!(block, Block::Media(_))
            && block.resolved_context().as_ref() == "image"
            && new_locations
                .range(block.span())
                .is_some_and(|range| range.end == line)
    });
    let remaining_paragraph = after.descendant_blocks().find(|block| {
        matches!(block, Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph
            && new_locations.range(paragraph.content().original()).is_some_and(|range| range.start == position.lines.start)
            && paragraph.content().original().data().trim_end() == remaining.replace("\r\n", "\n").trim_end())
    });
    if mapped_figure.is_none()
        || after.descendant_blocks().count()
            != before.descendant_blocks().count() + usize::from(keeps_paragraph)
        || (keeps_paragraph
            && !remaining_paragraph.is_some_and(|paragraph| {
                adjacent(
                    after.child_blocks(),
                    paragraph,
                    mapped_figure.expect("checked figure"),
                )
            }))
    {
        return Err(
            "The figure cannot be moved without changing the structure around the paragraph."
                .into(),
        );
    }
    check_references(before, &after, options)?;
    Ok(MovedFigure {
        source: edited,
        line,
    })
}

fn move_from_heading(
    original: &str,
    position: InlineImagePosition,
    old: &str,
    new: &str,
    replacement_heading: &str,
    before: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<MovedFigure, String> {
    let heading_line = position.lines.start;
    let locations = SourceLocations::new(before, original);
    let header = before.header();
    let document_title =
        header.title_source().and_then(|span| locations.range(span)) == Some(position.lines);
    let after_line = if document_title {
        locations.range(header.span()).ok_or(UNMAPPED)?.end
    } else {
        heading_at(before, &locations, heading_line).ok_or(UNMAPPED)?;
        heading_line
    };

    let written = source::text_of(original, position.lines);
    source::heading_level(&written).ok_or(UNMAPPED)?;
    let title = source::heading_text(&written);
    let mut revised = remove_from_text(title, position, old, options)?;
    if revised.trim().is_empty() {
        let replacement = replacement_heading.trim();
        if replacement.is_empty() || replacement.chars().any(char::is_control) {
            return Err("Enter a replacement heading on one line.".into());
        }
        revised = if document_title {
            crate::document_settings::literal_document_title(before, replacement)
        } else {
            crate::document_settings::literal_title(replacement)
        };
    }
    let heading_start = original
        .split_inclusive('\n')
        .take(heading_line - 1)
        .map(str::len)
        .sum::<usize>();
    let mut edited = original.to_owned();
    edited.replace_range(
        heading_start + written.len() - title.len()..heading_start + written.len(),
        &revised,
    );
    let result = insert_figure_after(edited, after_line, new, options)?;
    let after = asciidoc_html5::load_with(&result.source, options);
    let new_locations = SourceLocations::new(&after, &result.source);
    let figure = figure_at(&after, &new_locations, result.line).ok_or(UNMAPPED)?;
    let placed = if document_title {
        after
            .header()
            .title_source()
            .and_then(|span| new_locations.range(span))
            == Some(position.lines)
            && after
                .descendant_blocks()
                .find(|block| !matches!(block, Block::Preamble(_)))
                .is_some_and(|first| std::ptr::eq(first, figure))
    } else {
        heading_at(&after, &new_locations, heading_line).is_some_and(|heading| {
            heading
                .child_blocks()
                .next()
                .is_some_and(|first| std::ptr::eq(first, figure))
                || adjacent(after.child_blocks(), heading, figure)
        })
    };
    if !placed || flow_block_count(&after) != flow_block_count(before) + 1 {
        return Err(
            "Moving this image would change the heading or the surrounding sections.".into(),
        );
    }
    check_references(before, &after, options)?;
    Ok(result)
}

fn move_from_cell(
    original: &str,
    position: InlineImagePosition,
    old: &str,
    new: &str,
    before: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<MovedFigure, String> {
    let InlineImageHost::TableCell {
        outer_table_line, ..
    } = position.host
    else {
        return Err(UNMAPPED.into());
    };
    let (edited, _) = remove_from_cell(original, position, old, options)?;
    let table_line = position.lines.start;
    let with_cell_edit = asciidoc_html5::load_with(&edited, options);
    let locations = SourceLocations::new(&with_cell_edit, &edited);
    let (_, range) = table_at(&with_cell_edit, &locations, outer_table_line).ok_or(UNMAPPED)?;
    if !(range.start..=range.end).contains(&table_line) {
        return Err(UNMAPPED.into());
    }
    let result = insert_figure_after(edited, range.end, new, options)?;
    let after = asciidoc_html5::load_with(&result.source, options);
    let new_locations = SourceLocations::new(&after, &result.source);
    let (table, _) = table_at(&after, &new_locations, outer_table_line).ok_or(UNMAPPED)?;
    let figure = figure_at(&after, &new_locations, result.line).ok_or(UNMAPPED)?;
    if !adjacent(after.child_blocks(), table, figure)
        || flow_block_count(&after) != flow_block_count(before) + 1
    {
        return Err(
            "The figure cannot be placed after this table without changing surrounding content."
                .into(),
        );
    }
    check_references(before, &after, options)?;
    Ok(result)
}

fn remove_from_cell(
    original: &str,
    position: InlineImagePosition,
    image: &str,
    options: &asciidoc_html5::Options,
) -> Result<(String, usize), String> {
    let InlineImageHost::TableCell {
        row,
        cell,
        paragraph_source_line: paragraph_line,
        ..
    } = position.host
    else {
        return Err(UNMAPPED.into());
    };
    let table_line = position.lines.start;
    let mut candidates = crate::table_structure::cell_projections(original, table_line)
        .into_iter()
        .filter(|projection| {
            projection.row == row
                && projection.cell == cell
                && projection.paragraph_line.map(|_| projection.source_line) == paragraph_line
        });
    let selected = candidates.next().ok_or(UNMAPPED)?;
    if candidates.next().is_some() {
        return Err(UNMAPPED.into());
    }
    let focus = selected.source_line;
    let text = crate::line_ends::to_lf(selected.source);
    let revised = remove_from_text(&text, position, image, options)?;
    let edited = if let Some(paragraph_line) = paragraph_line {
        crate::table_structure::replace_nested_paragraph(
            original,
            table_line,
            row,
            cell,
            paragraph_line,
            &revised,
        )?
    } else {
        crate::table_structure::replace_cell_text(original, table_line, row, cell, &revised)?
    };
    let crlf = original.contains("\r\n")
        && !original
            .split('\n')
            .rev()
            .skip(1)
            .any(|line| !line.ends_with('\r'));
    Ok((crate::line_ends::restore(edited, crlf), focus))
}

fn remove_from_text(
    text: &str,
    position: InlineImagePosition,
    old: &str,
    options: &asciidoc_html5::Options,
) -> Result<String, String> {
    // Parse in a paragraph context so source-looking text inside an escaped
    // macro, a literal phrase, or an image's description cannot be chosen.
    let wrapped = format!("Before {text} after.");
    let parsed = asciidoc_html5::load_with(&wrapped, options);
    let candidates: Vec<_> = parsed
        .descendant_blocks()
        .filter_map(|block| {
            let Block::Simple(paragraph) = block else {
                return None;
            };
            (paragraph.style() == SimpleBlockStyle::Paragraph).then_some(paragraph.content())
        })
        .flat_map(|content| content.inlines())
        .filter_map(|inline| match inline {
            InlineNode::Image(image) if !image.is_icon && image.span().data() == old => {
                Some(image.span())
            }
            _ => None,
        })
        .collect();
    if candidates.len() != position.matching_images {
        return Err(UNMAPPED.into());
    }
    let image = candidates.get(position.occurrence).ok_or(UNMAPPED)?;
    let start = image
        .byte_offset()
        .checked_sub("Before ".len())
        .ok_or(UNMAPPED)?;
    let end = start + old.len();
    if text.get(start..end) != Some(old) {
        return Err(UNMAPPED.into());
    }
    let before = text[..start].rsplit('\n').next().unwrap_or_default();
    let after = text[end..].split('\n').next().unwrap_or_default();
    let removed = removal_range(start, end, before, after, text);
    let mut revised = text.to_owned();
    revised.replace_range(removed, "");
    Ok(revised)
}

fn insert_figure_after(
    mut source: String,
    after: usize,
    new: &str,
    options: &asciidoc_html5::Options,
) -> Result<MovedFigure, String> {
    let mut lines = source.split_inclusive('\n');
    let start = lines.by_ref().take(after - 1).map(str::len).sum::<usize>();
    let previous = lines.next().ok_or(UNMAPPED)?;
    let end = start + previous.len();
    let ending = if previous.ends_with("\r\n")
        || !previous.ends_with('\n') && source[..start].ends_with("\r\n")
    {
        "\r\n"
    } else {
        "\n"
    };
    let (figure, caption) = figure_markup(new, true, options)?;
    let mut insertion = String::new();
    if !previous.ends_with('\n') {
        insertion.push_str(ending);
    }
    insertion.push_str(ending);
    if let Some(caption) = caption {
        insertion.push_str(&caption);
        insertion.push_str(ending);
    }
    let line = after
        + usize::from(previous.ends_with('\n'))
        + insertion.bytes().filter(|byte| *byte == b'\n').count();
    insertion.push_str(&figure);
    if end < source.len() || source.ends_with('\n') {
        insertion.push_str(ending);
    }
    if lines.next().is_some_and(|line| !line.trim().is_empty()) {
        insertion.push_str(ending);
    }
    source.insert_str(end, &insertion);
    Ok(MovedFigure { source, line })
}

fn heading_at<'a>(
    document: &'a Document<'_>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Option<&'a Block<'a>> {
    document.descendant_blocks().find(|block| {
        matches!(block, Block::Section(section)
            if locations.range(section.section_title_source()) == Some(LineRange::single(line)))
    })
}

fn table_at<'a>(
    document: &'a Document<'_>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Option<(&'a Block<'a>, LineRange)> {
    document.descendant_blocks().find_map(|block| {
        if !matches!(block, Block::Table(_)) {
            return None;
        }
        let range = locations.range(block.span())?;
        (range.start == line).then_some((block, range))
    })
}

fn figure_at<'a>(
    document: &'a Document<'_>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Option<&'a Block<'a>> {
    document.descendant_blocks().find(|block| {
        matches!(block, Block::Media(_))
            && block.resolved_context().as_ref() == "image"
            && locations
                .range(block.span())
                .is_some_and(|range| range.end == line)
    })
}

fn flow_block_count(document: &Document<'_>) -> usize {
    document
        .descendant_blocks()
        .filter(|block| !matches!(block, Block::Preamble(_)))
        .count()
}

fn check_references(
    before: &Document<'_>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<(), String> {
    check_reference_effects(before, after, options, None, false)
}

fn check_reference_effects(
    before: &Document<'_>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
    moved_anchor: Option<&str>,
    keep_caption: bool,
) -> Result<(), String> {
    let original_html = asciidoc_html5::convert_document_with(before, options);
    let edited_html = asciidoc_html5::convert_document_with(after, options);
    if let Some(id) = moved_anchor {
        for (document, html) in [
            (before, original_html.as_str()),
            (after, edited_html.as_str()),
        ] {
            let duplicate = document.warnings().any(|entry| {
                matches!(&entry.warning, asciidoc_parser::warnings::WarningType::DuplicateId(duplicate) if duplicate == id)
            });
            if duplicate
                || crate::section_edit::rendered_ids(html)
                    .filter(|target| *target == id)
                    .count()
                    != 1
            {
                return Err(format!(
                    "The figure anchor “{id}” must identify one unique destination."
                ));
            }
        }
        let original = before.catalog().get_ref(id);
        if original.is_none() || original != after.catalog().get_ref(id) {
            return Err(format!(
                "Moving this image would change the reference text for “{id}”."
            ));
        }
        if let Some(label) = original.and_then(|entry| entry.reftext.as_deref()) {
            let unique = |document: &Document<'_>| {
                let catalog = document.catalog();
                (label == id || !catalog.contains_id(label))
                    && catalog.resolve_id(label).as_deref() == Some(id)
                    && catalog
                        .entries()
                        .filter(|(_, entry)| entry.reftext.as_deref() == Some(label))
                        .count()
                        == 1
            };
            if !unique(before) || !unique(after) {
                return Err(format!(
                    "The figure reference text “{label}” is already used by another destination."
                ));
            }
        }
    }
    if let Some(id) =
        crate::section_edit::broken_target(before, after, &original_html, &edited_html)
    {
        return Err(format!("Moving this image would break the link to “{id}”."));
    }
    if keep_caption
        && crate::section_edit::local_reference_labels(&original_html)
            != crate::section_edit::local_reference_labels(&edited_html)
    {
        return Err("Moving this image would change automatic figure reference text. Set explicit labels for those references first.".into());
    }
    Ok(())
}

fn figure_markup(
    inline: &str,
    allow_caption: bool,
    options: &asciidoc_html5::Options,
) -> Result<(String, Option<String>), String> {
    let (body, _, start, end) = image_parts(inline).ok_or(UNMAPPED)?;
    let figure = format!("image::{body}");
    let input = &inline[start..end];
    let attrs = attributes(input).ok_or(UNMAPPED)?;
    let mut titles = attrs
        .iter()
        .filter(|attribute| attribute.name == Some("title"));
    let Some(title) = titles.next() else {
        return Ok((figure, None));
    };
    if !allow_caption || titles.next().is_some() || title.value.contains(['{', '}']) {
        return Ok((figure, None));
    }
    let title = source::image_layout(&figure, 1).ok_or(UNMAPPED)?.caption;
    if title.is_empty() || title.trim() != title || title.chars().any(char::is_control) {
        return Ok((figure, None));
    }
    let title_line = source::as_title(&title);
    let mut titled = figure.clone();
    // Keep every other macro field in its original form and retain positional
    // slots even when the title field appeared before the description or size.
    let revised = update_named_attributes(
        input,
        &InlineImageProperties {
            title: title.clone(),
            ..Default::default()
        },
        &InlineImageProperties::default(),
    )?;
    let open = titled.find('[').ok_or(UNMAPPED)?;
    let close = titled.len() - 1;
    titled.replace_range(open + 1..close, &revised);
    let probe = asciidoc_html5::load_with(&format!("{title_line}\n{titled}"), options);
    // Convert a tooltip only when a figure title displays the same text.
    // Inline substitutions in a caption can otherwise rewrite its meaning.
    if probe
        .descendant_blocks()
        .any(|block| matches!(block, Block::Media(_)) && block.title() == Some(title.as_str()))
    {
        Ok((titled, Some(title_line)))
    } else {
        Ok((figure, None))
    }
}

fn adjacent<'a>(
    blocks: impl Iterator<Item = &'a Block<'a>>,
    left: &'a Block<'a>,
    right: &'a Block<'a>,
) -> bool {
    let mut blocks = blocks.peekable();
    while let Some(block) = blocks.next() {
        if std::ptr::eq(block, left) {
            return blocks.peek().is_some_and(|next| std::ptr::eq(*next, right));
        }
        if adjacent(block.child_blocks(), left, right) {
            return true;
        }
    }
    false
}

fn removal_range(
    start: usize,
    end: usize,
    before: &str,
    after: &str,
    source: &str,
) -> Range<usize> {
    let before_trimmed = before.trim_end_matches([' ', '\t']);
    let after_trimmed = after.trim_start_matches([' ', '\t']);
    if before_trimmed.is_empty() && after_trimmed.is_empty() {
        let mut line_end = end + after.len();
        if source[line_end..].starts_with('\r') {
            line_end += 1;
        }
        if source[line_end..].starts_with('\n') {
            line_end += 1;
        }
        return start - before.len()..line_end;
    }
    if before_trimmed.is_empty() {
        return start..end + after.len() - after_trimmed.len();
    }
    let needs_no_left_space = after_trimmed.is_empty()
        || after_trimmed.len() < after.len()
        || after.starts_with([',', '.', ':', ';', '!', '?', ')', ']']);
    if needs_no_left_space {
        start - (before.len() - before_trimmed.len())..end
    } else {
        start..end
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct InlineImageProperties {
    pub(crate) width: String,
    pub(crate) height: String,
    pub(crate) pdf_width: String,
    pub(crate) scaled_width: String,
    pub(crate) scale: String,
    pub(crate) fit: String,
    pub(crate) thumbnail: bool,
    pub(crate) template_frame: source::TemplateFrame,
    pub(crate) thumbnail_inherited: bool,
    pub(crate) shared_frame: bool,
    pub(crate) use_current_placement_roles: bool,
    pub(crate) title: String,
    pub(crate) link: String,
    inherited_fields: BTreeMap<InlineImageField, String>,
    inherited_description: Option<String>,
    role_references: BTreeMap<String, String>,
}

impl InlineImageProperties {
    pub(crate) fn take_inherited_description(&mut self) -> Option<String> {
        self.inherited_description.take()
    }

    fn roles(&self) -> BTreeMap<&str, String> {
        self.role_references
            .iter()
            .map(|(expression, value)| (expression.as_str(), value.clone()))
            .collect()
    }

    pub(crate) fn reset(&mut self) {
        // Keep the original frame's provenance so Reset can remove the frame
        // without silently discarding other roles supplied by the same field.
        *self = Self {
            role_references: std::mem::take(&mut self.role_references),
            template_frame: source::TemplateFrame {
                roles: std::mem::take(&mut self.template_frame.roles),
                ..Default::default()
            },
            thumbnail_inherited: self.thumbnail_inherited,
            shared_frame: self.shared_frame,
            ..Self::default()
        };
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum InlineImageField {
    Width,
    Height,
    PdfWidth,
    ScaledWidth,
    Link,
}

impl InlineImageField {
    const ALL: [Self; 5] = [
        Self::Width,
        Self::Height,
        Self::PdfWidth,
        Self::ScaledWidth,
        Self::Link,
    ];

    fn authored(self, properties: &InlineImageProperties) -> &str {
        match self {
            Self::Width => &properties.width,
            Self::Height => &properties.height,
            Self::PdfWidth => &properties.pdf_width,
            Self::ScaledWidth => &properties.scaled_width,
            Self::Link => &properties.link,
        }
    }

    pub(crate) fn inherited(self, properties: &InlineImageProperties) -> Option<&str> {
        properties.inherited_fields.get(&self).map(String::as_str)
    }

    pub(crate) fn displayed(self, properties: &InlineImageProperties) -> &str {
        self.inherited(properties)
            .unwrap_or_else(|| self.authored(properties))
    }

    pub(crate) fn set(self, properties: &mut InlineImageProperties, value: String) {
        properties.inherited_fields.remove(&self);
        match self {
            Self::Width => properties.width = value,
            Self::Height => properties.height = value,
            Self::PdfWidth => properties.pdf_width = value,
            Self::ScaledWidth => properties.scaled_width = value,
            Self::Link => properties.link = value,
        }
    }

    fn supports(self, value: &str) -> bool {
        match self {
            Self::Width | Self::Height => value.parse::<u32>().is_ok_and(|amount| amount > 0),
            Self::PdfWidth => {
                valid_measurement(value, &["pt", "in", "cm", "mm", "px", "pc", "iw", "%"])
            }
            Self::ScaledWidth => {
                valid_measurement(value, &["pt", "in", "cm", "mm", "px", "pc", "%"])
            }
            Self::Link => !ambiguous_scheme(value),
        }
    }

    fn reference<'a>(self, attributes: &[Attribute<'a>]) -> Option<&'a str> {
        let (name, position) = match self {
            Self::Width => ("width", Some(1)),
            Self::Height => ("height", Some(2)),
            Self::PdfWidth => ("pdfwidth", None),
            Self::ScaledWidth => ("scaledwidth", None),
            Self::Link => ("link", None),
        };
        attribute_reference(attributes, name, position)
    }
}

fn attribute_reference<'a>(
    attributes: &[Attribute<'a>],
    name: &str,
    position: Option<usize>,
) -> Option<&'a str> {
    let named = attributes.iter().find(|attribute| {
        attribute.name == Some(name) && attribute.value.trim_matches(['"', '\'']) != "None"
    });
    let positional = position
        .and_then(|index| attributes.get(index))
        .filter(|attribute| attribute.name.is_none());
    source::image_reference(named.or(positional)?.value.trim_matches(['"', '\'']))
}

const UNMAPPED: &str = "This inline image and its attributes could not be located safely.";

pub(crate) fn read(original: &str) -> Option<InlineImageProperties> {
    let (body, _, start, end) = image_parts(original)?;
    if !maps_entire_image(original.trim()) {
        return None;
    }
    let block = format!("image::{body}");
    let layout = source::image_layout(&block, 1)?;
    let attrs = attributes(&original[start..end])?;
    let value = |name| {
        attrs
            .iter()
            .find(|attribute| attribute.name == Some(name))
            .map(|attribute| attribute.value.trim_matches(['\'', '"']))
            .filter(|value| *value != "None")
            .unwrap_or_default()
            .to_owned()
    };
    Some(InlineImageProperties {
        width: layout.width,
        height: layout.height,
        pdf_width: layout.pdf_width,
        scaled_width: layout.scaled_width,
        scale: value("scale"),
        fit: value("fit"),
        thumbnail: layout.thumbnail,
        template_frame: layout.template_frame,
        title: layout.caption,
        link: layout.link,
        ..Default::default()
    })
}

pub(crate) fn read_selected(
    original: &str,
    source: &str,
    lines: Option<LineRange>,
    occurrence: impl FnOnce() -> Option<crate::inline_authoring::InlineOccurrence>,
) -> Option<InlineImageProperties> {
    let mut properties = read(original)?;
    let (body, _, start, end) = image_parts(original)?;
    let attributes = attributes(&original[start..end])?;
    let references: Vec<_> = InlineImageField::ALL
        .into_iter()
        .filter_map(|field| Some((field, field.reference(&attributes)?)))
        .collect();
    let description = attribute_reference(&attributes, "alt", Some(0));
    let roles: Vec<_> = attributes
        .iter()
        .filter(|attribute| attribute.name == Some("role"))
        .flat_map(|attribute| attribute.value.trim_matches(['"', '\'']).split_whitespace())
        .filter(|word| word.contains('{'))
        .collect();
    if references.is_empty() && description.is_none() && roles.is_empty() {
        return Some(properties);
    }
    let Some(span) = lines.and_then(|lines| whole_lines(source, lines)) else {
        return Some(properties);
    };
    let offsets: Vec<_> = source[span.clone()].match_indices(original)
        .map(|(offset, _)| offset)
        .collect();
    let offset = match offsets.as_slice() {
        [only] => *only,
        [] => return Some(properties),
        _ => {
            // A repeated graphic may share its spelling with hidden source.
            // Resolve locally only when the canvas and host agree on the
            // complete ordered set of occurrences.
            let Some(chosen) = occurrence()
                .filter(|item| Some(item.lines) == lines && item.displayed_matches == offsets.len())
                .and_then(|item| offsets.get(item.position))
            else {
                return Some(properties);
            };
            *chosen
        }
    };
    // Attribute state at the end of the document can include later
    // redefinitions. Evaluate only through this verified macro.
    let end = span.start + offset + original.len();
    let document = asciidoc_html5::load_with(&source[..end], &preview_options());
    if !roles.is_empty() {
        properties.role_references = roles
            .into_iter()
            .filter_map(|word| {
                let resolved = source::expand_image_placement(word, &document)?;
                Some((word.to_owned(), resolved))
            })
            .collect();
        let layout = source::inline_image_layout(&format!("image::{body}"), &properties.roles())?;
        properties.thumbnail = layout.thumbnail;
        properties.template_frame = layout.template_frame;
        properties.thumbnail_inherited = layout.thumbnail_inherited;
        properties.shared_frame = layout.thumbnail_inherited && layout.has_shared_placement_roles;
    }
    let resolve = |name| {
        let asciidoc_parser::document::InterpretedValue::Value(value) =
            document.attribute_value(name)
        else {
            return None;
        };
        let value = source::decode_image_entities(value.trim());
        (!value.is_empty() && !value.chars().any(char::is_control)).then_some(value)
    };
    properties.inherited_description = description.and_then(resolve);
    properties.inherited_fields = references
        .into_iter()
        .filter_map(|(field, name)| {
            let value = resolve(name)?;
            field.supports(&value).then_some((field, value))
        })
        .collect();
    Some(properties)
}

pub(crate) fn apply(original: &str, requested: &InlineImageProperties) -> Result<String, String> {
    let mut initial = read(original).ok_or(UNMAPPED)?;
    let (body, start, _, end) = image_parts(original).ok_or(UNMAPPED)?;
    let block = format!("image::{body}");
    let references = requested.roles();
    let mut layout = source::inline_image_layout(&block, &references).ok_or(UNMAPPED)?;
    // Only the authored values participate in this transaction.
    initial.inherited_fields = requested.inherited_fields.clone();
    initial.inherited_description = requested.inherited_description.clone();
    initial.role_references = requested.role_references.clone();
    initial.thumbnail = layout.thumbnail;
    initial.template_frame = layout.template_frame.clone();
    initial.thumbnail_inherited = requested.thumbnail_inherited;
    initial.shared_frame = requested.shared_frame;
    initial.use_current_placement_roles = requested.use_current_placement_roles;
    if initial == *requested {
        return Ok(original.to_owned());
    }
    validate_changes(&initial, requested)?;
    layout.width = requested.width.clone();
    layout.height = requested.height.clone();
    layout.pdf_width = requested.pdf_width.clone();
    layout.scaled_width = requested.scaled_width.clone();
    layout.thumbnail = requested.thumbnail;
    layout.template_frame.change = requested.template_frame.change.clone();
    layout.use_current_placement_roles = requested.use_current_placement_roles;
    layout.link = requested.link.clone();
    let block = source::update_inline_image_layout(&block, &layout, &references)?;

    let mut updated = format!("image:{}", block.strip_prefix("image::").ok_or(UNMAPPED)?);
    let (_, _, attrs_start, attrs_end) = image_parts(&updated).ok_or(UNMAPPED)?;
    let revised = update_named_attributes(&updated[attrs_start..attrs_end], &initial, requested)?;
    updated.replace_range(attrs_start..attrs_end, &revised);
    if !maps_entire_image(&updated) {
        return Err("These settings would change how the inline image is parsed.".into());
    }
    Ok(format!(
        "{}{updated}{}",
        &original[..start],
        &original[end + 1..]
    ))
}

fn image_parts(original: &str) -> Option<(&str, usize, usize, usize)> {
    let trimmed = original.trim();
    let start = original.len() - original.trim_start().len();
    let body = trimmed.strip_prefix("image:")?;
    let (target, _) = body.strip_suffix(']')?.split_once('[')?;
    if target.starts_with(':') || target.is_empty() || trimmed.contains(['\n', '\r']) {
        return None;
    }
    Some((
        body,
        start,
        start + "image:".len() + target.len() + 1,
        start + trimmed.len() - 1,
    ))
}

fn validate_changes(
    old: &InlineImageProperties,
    new: &InlineImageProperties,
) -> Result<(), String> {
    let width = new.pdf_width.trim();
    if width != old.pdf_width
        && !valid_measurement(width, &["pt", "in", "cm", "mm", "px", "pc", "iw", "%"])
    {
        return Err("Enter a positive PDF width such as 48pt, 12mm, or 50iw.".into());
    }
    let scaled = new.scaled_width.trim();
    if scaled != old.scaled_width
        && !valid_measurement(scaled, &["pt", "in", "cm", "mm", "px", "pc", "%"])
    {
        return Err("Enter a positive scaled width such as 25% or 30pt.".into());
    }
    let scale = new.scale.trim();
    if scale != old.scale && !valid_measurement(scale, &["%"]) {
        return Err("Enter a positive percentage for the intrinsic image scale.".into());
    }
    let fit = new.fit.trim();
    if fit != old.fit && !matches!(fit, "" | "line" | "none") {
        return Err("Choose automatic fit, fit to the text line, or no height scaling.".into());
    }
    let link = new.link.trim();
    if link != old.link && (new.link.chars().any(char::is_control) || ambiguous_scheme(link)) {
        return Err(
            "Enter a safe page address, section target, or relative path for the image link."
                .into(),
        );
    }
    if new.title.trim() != old.title && new.title.chars().any(char::is_control) {
        return Err("Enter the image tooltip on a single line.".into());
    }
    Ok(())
}

fn valid_measurement(value: &str, units: &[&str]) -> bool {
    if value.is_empty() {
        return true;
    }
    let end = value
        .bytes()
        .take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
        .count();
    (end == value.len() || units.contains(&&value[end..]))
        && value[..end]
            .parse::<f64>()
            .is_ok_and(|amount| amount.is_finite() && amount > 0.0)
}

fn ambiguous_scheme(link: &str) -> bool {
    // An HTML character reference can supply a concealed scheme delimiter
    // or characters. Ampersands in paths and queries remain usable.
    let prefix = link.split(['/', '?', '#']).next().unwrap_or_default();
    prefix.contains('&') && (prefix.contains(';') || link.contains("&#"))
}

struct Attribute<'a> {
    name: Option<&'a str>,
    field: &'a str,
    value: &'a str,
    value_offset: usize,
}

fn attributes(mut remaining: &str) -> Option<Vec<Attribute<'_>>> {
    let mut result = Vec::new();
    loop {
        let content = remaining.trim_start();
        let name_end = content
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
            .count();
        let named = (name_end > 0)
            .then(|| content[name_end..].trim_start().strip_prefix('='))
            .flatten();
        let (name, value) = named.map_or((None, content), |value| {
            (Some(&content[..name_end]), value.trim_start())
        });
        let end = if let Some(quote @ (b'"' | b'\'')) = value.as_bytes().first() {
            let mut escaped = false;
            value.bytes().enumerate().skip(1).find_map(|(index, ch)| {
                if ch == *quote && !escaped {
                    return Some(index + 1);
                }
                escaped = ch == b'\\' && !escaped;
                None
            })?
        } else {
            value.find(',').unwrap_or(value.len())
        };
        let token = value[..end].trim_end();
        let tail = value[end..].trim_start();
        let field = &remaining[..remaining.len() - tail.len()];
        result.push(Attribute {
            name,
            field,
            value: token,
            value_offset: remaining.len() - value.len(),
        });
        if tail.is_empty() {
            return Some(result);
        }
        remaining = tail.strip_prefix(',')?;
    }
}

fn update_named_attributes(
    source: &str,
    initial: &InlineImageProperties,
    requested: &InlineImageProperties,
) -> Result<String, String> {
    let attrs = attributes(source).ok_or(UNMAPPED)?;
    let changes = [
        ("title", initial.title.as_str(), requested.title.trim()),
        ("scale", initial.scale.as_str(), requested.scale.trim()),
        ("fit", initial.fit.as_str(), requested.fit.trim()),
    ];
    let changes: Vec<_> = changes
        .into_iter()
        .filter(|(_, old, new)| old != new)
        .collect();
    if changes.is_empty() {
        return Ok(source.to_owned());
    }
    let last_position = attrs
        .iter()
        .rposition(|attr| attr.name.is_none() && !attr.value.is_empty());
    let mut write = Vec::new();
    for (index, attr) in attrs.iter().enumerate() {
        if let Some((name, _, new)) = changes
            .iter()
            .copied()
            .find(|(name, _, _)| attr.name == Some(name))
        {
            if new.is_empty() {
                if last_position.is_some_and(|position| index < position) {
                    write.push(String::new());
                }
            } else {
                if attrs
                    .iter()
                    .skip(index + 1)
                    .any(|other| other.name == Some(name))
                {
                    return Err(format!(
                        "This inline image has more than one {name} setting."
                    ));
                }
                let offset = attr.value_offset;
                write.push(format!(
                    "{}{}{}",
                    &attr.field[..offset],
                    encode_named(name, new),
                    &attr.field[offset + attr.value.len()..]
                ));
            }
        } else if attrs.len() != 1 || !attr.field.trim().is_empty() {
            write.push(attr.field.to_owned());
        }
    }
    for (name, _, new) in changes {
        if !new.is_empty() && !attrs.iter().any(|attr| attr.name == Some(name)) {
            write.push(format!("{name}={}", encode_named(name, new)));
        }
    }
    Ok(write.join(","))
}

fn encode_named(name: &str, value: &str) -> String {
    if name != "title" {
        return value.to_owned();
    }
    let value = value
        .replace('&', "&amp;")
        .replace('"', "&#34;")
        .replace('\'', "&#39;")
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace('{', "&#123;")
        .replace('}', "&#125;")
        .replace('\\', "&#92;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("\"{value}\"")
}

fn maps_entire_image(source: &str) -> bool {
    let document =
        asciidoc_html5::load_with(&format!("Before {source} after."), &preview_options());
    document.descendant_blocks().any(|block| {
        let Block::Simple(paragraph) = block else {
            return false;
        };
        paragraph.content().inlines().iter().any(|node| {
            matches!(node, InlineNode::Image(image) if !image.is_icon && image.span().data() == source)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_at(
        original: &str,
        source: &str,
        lines: Option<LineRange>,
    ) -> Option<InlineImageProperties> {
        read_selected(original, source, lines, || None)
    }

    #[test]
    fn resolves_identical_inline_graphics_only_when_the_canvas_occurrences_match() {
        let image = "image:dial.png[Dial,{width},role={frame}]";
        let source = format!(":width: 24\n:frame: thumb\n\nCheck {image} then {image}.\n");
        let lines = LineRange::single(4);
        let read = |displayed_matches| read_selected(image, &source, Some(lines), || {
            Some(crate::inline_authoring::InlineOccurrence {
                lines,
                position: 1,
                displayed_matches,
            })
        }).unwrap();
        let selected = read(2);
        assert!(selected.thumbnail && selected.thumbnail_inherited);
        assert_eq!(InlineImageField::Width.displayed(&selected), "24");
        let ambiguous = read(1);
        assert!(!ambiguous.thumbnail_inherited);
        assert_eq!(InlineImageField::Width.displayed(&ambiguous), "{width}");
    }

    #[test]
    fn keeps_an_authored_caption_as_text_and_carries_an_explicit_reference() {
        let body = "= Guide\r\n:xrefstyle: full\r\n\r\nRead <<gauge>>.\r\n\r\n[[gauge,Calibration point]]\r\n.Live *calibration* detail.  \r\nimage::gauge.png[Dial,32,24,pdfwidth=9mm]\r\n\r\nReview the reading.\r\n";
        let move_ =
            move_figure_to_text(body, 8, FigureTextPlacement::NextParagraphStart, true).unwrap();
        assert_eq!(move_.line, 8);
        assert_eq!(move_.source, body
            .replace("[[gauge,Calibration point]]\r\n.Live *calibration* detail.  \r\nimage::gauge.png[Dial,32,24,pdfwidth=9mm]", "Live *calibration* detail.  ")
            .replace("Review the reading.", "anchor:gauge[Calibration point]image:gauge.png[Dial,32,24,pdfwidth=9mm] Review the reading."));
    }

    #[test]
    fn keeps_formatted_reference_labels_and_drops_only_resolved_caption_prefixes() {
        let label = "*{device}* _reference_";
        for (prefix, attribute, line) in [
            ("[caption=\"{prefix}: \"]\r\n", "", 10),
            ("", ",caption=\"{prefix}: \"", 9),
        ] {
            let metadata = format!("[[dial,{label}]]\r\n.Live reading\r\n{prefix}");
            let image = format!("image::gauge.png[Dial,32,24{attribute}]");
            let source = format!(
                "= Guide\r\n:device: Gauge\r\n:prefix: Plate\r\n\r\nRead <<dial>>.\r\n\r\n{metadata}{image}\r\n\r\nReview it.\r\n"
            );
            let moved =
                move_figure_to_text(&source, line, FigureTextPlacement::NextParagraphStart, true)
                    .unwrap();
            assert_eq!(
                moved.source,
                source
                    .replace(&format!("{metadata}{image}"), "Live reading")
                    .replace("Review it.", &format!("anchor:dial[{label}]image:gauge.png[Dial,32,24] Review it."))
            );
            for text in [&source, &moved.source] {
                let document = asciidoc_html5::load_with(text, &preview_options());
                assert_eq!(
                    document.catalog().get_ref("dial").unwrap().reftext.as_deref(),
                    Some("<strong>Gauge</strong> <em>reference</em>")
                );
            }
            let undefined = source.replace("{prefix}", "{unknown}");
            assert!(
                move_figure_to_text(&undefined, line, FigureTextPlacement::NextParagraphStart, true)
                    .is_err()
            );
        }
    }

    #[test]
    fn keeps_an_authored_caption_and_drops_only_its_literal_figure_label() {
        for (prefix, image, line) in [
            (
                "[caption='Plate: ']\r\n",
                "image::gauge.png[Dial,32,24, pdfwidth=9mm]",
                5,
            ),
            (
                "",
                "image::gauge.png[Dial,32,24, caption='Plate: ', pdfwidth=9mm]",
                4,
            ),
        ] {
            let source = format!(
                "= Guide\r\n\r\n.Live *calibration* detail.  \r\n{prefix}{image}\r\n\r\nReview the reading.\r\n"
            );
            let moved =
                move_figure_to_text(&source, line, FigureTextPlacement::NextParagraphStart, true)
                    .unwrap();
            assert_eq!(
                moved.source,
                "= Guide\r\n\r\nLive *calibration* detail.  \r\n\r\nimage:gauge.png[Dial,32,24, pdfwidth=9mm] Review the reading.\r\n"
            );
            assert!(
                move_figure_to_text(
                    &source,
                    line,
                    FigureTextPlacement::NextParagraphStart,
                    false
                )
                .is_err()
            );
        }
        let counter = "= Guide\n\n.Live detail.\nimage::gauge.png[Dial,32,24,caption='Plate {set:plate:2}. ']\n\nReview it.\n";
        assert!(
            move_figure_to_text(counter, 4, FigureTextPlacement::NextParagraphStart, true).is_err()
        );
    }

    #[test]
    fn keeps_shared_figure_counters_in_metadata_on_the_caption_paragraph() {
        let counter = "caption='Plate {counter:plate}. '";
        for (markup, line) in [
            (format!(".Gauge detail.\r\nimage::gauge.png[Dial,{counter}]"), 4),
            (format!(".Gauge detail.\r\n[{counter}]\r\nimage::gauge.png[Dial]"), 5),
        ] {
            let source = format!("= Guide\r\n\r\n{markup}\r\n\r\nReview it.\r\n\r\n.New panel\r\nimage::next.png[Other,{counter}]\r\n");
            let moved = move_figure_to_text(&source, line, FigureTextPlacement::NextParagraphStart, true).unwrap();
            assert_eq!(moved.source, source.replace(&markup, &format!("[{counter}]\r\nGauge detail."))
                .replace("Review it.", "image:gauge.png[Dial] Review it."));
        }
    }

    #[test]
    fn keeps_named_figure_titles_and_retains_later_positional_slots() {
        let caption = "Live *calibration*, approved.";
        for (metadata, image, inline, line) in [
            (
                format!("[title = '{caption}']\r\n"),
                "image::gauge.png[Dial,32,24,pdfwidth=9mm]".to_owned(),
                "image:gauge.png[Dial,32,24,pdfwidth=9mm]",
                4,
            ),
            (
                String::new(),
                format!("image::gauge.png[Dial,title=\"{caption}\",24,pdfwidth=9mm]"),
                "image:gauge.png[Dial,,24,pdfwidth=9mm]",
                3,
            ),
        ] {
            let source = format!("= Guide\r\n\r\n{metadata}{image}\r\n\r\nReview the reading.\r\n");
            let moved =
                move_figure_to_text(&source, line, FigureTextPlacement::NextParagraphStart, true)
                    .unwrap();
            assert_eq!(
                moved.source,
                format!("= Guide\r\n\r\n{caption}\r\n\r\n{inline} Review the reading.\r\n")
            );
            assert!(
                move_figure_to_text(
                    &source,
                    line,
                    FigureTextPlacement::NextParagraphStart,
                    false
                )
                .is_err_and(|error| error.contains("Choose to keep"))
            );
        }
    }

    #[test]
    fn keeps_numbered_reference_guards_for_macro_titles() {
        let source = "= Guide\n:xrefstyle: short\n\nSee <<next>>.\n\nimage::first.png[Dial,title=\"First gauge\"]\n\nRead the result.\n\n[[next]]\nimage::second.png[Other,title=\"Second gauge\"]\n";
        assert!(
            move_figure_to_text(source, 6, FigureTextPlacement::NextParagraphStart, true)
                .is_err_and(|error| error.contains("automatic figure reference"))
        );
        let competing = "= Guide\n\n.Some caption\nimage::first.png[Dial,title=\"Other caption\"]\n\nRead the result.\n";
        assert!(
            move_figure_to_text(competing, 4, FigureTextPlacement::NextParagraphStart, true)
                .is_err_and(|error| error.contains("single figure title"))
        );
    }

    #[test]
    fn protects_numbered_reference_text_and_caption_markup() {
        let source = "= Guide\n:xrefstyle: short\n\nSee <<next>>.\n\n.First gauge\nimage::first.png[]\n\nRead the result.\n\n[[next]]\n.Second gauge\nimage::next.png[]\n";
        assert!(
            move_figure_to_text(source, 7, FigureTextPlacement::NextParagraphStart, true)
                .is_err_and(|error| error.contains("reference"))
        );
        let footnote = "= Guide\n\n.First gauge footnote:[Other detail]\nimage::first.png[]\n\nRead the result.\n";
        assert!(
            move_figure_to_text(footnote, 4, FigureTextPlacement::NextParagraphStart, true)
                .is_err_and(|error| error.contains("caption contains elements"))
        );
    }

    fn move_without_caption(
        source: &str,
        line: usize,
        placement: FigureTextPlacement,
    ) -> Result<MovedFigure, String> {
        move_figure_to_text(source, line, placement, false)
    }

    fn move_image(
        source: &str,
        position: InlineImagePosition,
        old: &str,
        new: &str,
    ) -> Result<MovedFigure, String> {
        move_to_figure(source, position, old, new, "")
    }

    #[test]
    fn moves_a_figure_into_either_adjacent_paragraph_with_exact_crlf_source() {
        let fields = r#"["Dial, detail",32,24,pdfwidth=9mm,link=guide.html,window=_blank]"#;
        let figure = format!("image::dial.png{fields}");
        let inline = format!("image:dial.png{fields}");
        let original = format!(
            "= Guide\r\n\r\nBefore *work*.\r\n\r\n{figure}\r\n\r\n[.field]\r\nAfter *work*.\r\n"
        );
        let destinations = figure_text_destinations(&original, 5);
        assert!(destinations.contains(&(FigureTextPlacement::PreviousParagraphEnd, 3)));
        assert!(destinations.contains(&(FigureTextPlacement::NextParagraphStart, 8)));
        let next =
            move_without_caption(&original, 5, FigureTextPlacement::NextParagraphStart).unwrap();
        assert_eq!(next.line, 6);
        assert_eq!(
            next.source,
            format!("= Guide\r\n\r\nBefore *work*.\r\n\r\n[.field]\r\n{inline} After *work*.\r\n")
        );
        let previous =
            move_without_caption(&original, 5, FigureTextPlacement::PreviousParagraphEnd).unwrap();
        assert_eq!(previous.line, 3);
        assert_eq!(
            previous.source,
            format!("= Guide\r\n\r\nBefore *work*. {inline}\r\n\r\n[.field]\r\nAfter *work*.\r\n")
        );
    }

    #[test]
    fn moves_a_figure_to_an_exact_caret_beneath_another_heading() {
        let figure = "image::dial.png[Dial,32,24,pdfwidth=9mm]";
        let paragraph = "Check the *blue indicator* against the _reference_.";
        let original =
            format!("= Manual\r\n\r\n{figure}\r\n\r\n== Inspection\r\n\r\n{paragraph}\r\n");
        let placement = FigureTextPlacement::ParagraphCaret(FigureTextCaret {
            lines: LineRange::single(7),
            byte: "Check the *blue ".len(),
        });
        let moved = move_without_caption(&original, 3, placement).unwrap();
        assert_eq!(moved.line, 5);
        assert_eq!(
            moved.source,
            "= Manual\r\n\r\n== Inspection\r\n\r\nCheck the *blue image:dial.png[Dial,32,24,pdfwidth=9mm] indicator* against the _reference_.\r\n"
        );
    }

    #[test]
    fn denies_a_caret_inside_the_source_of_an_existing_link() {
        let original = "= Manual\n\nimage::dial.png[Dial]\n\nRead https://example.com[the guide] before work.\n";
        let placement = FigureTextPlacement::ParagraphCaret(FigureTextCaret {
            lines: LineRange::single(5),
            byte: "Read https://example.com[the ".len(),
        });
        assert!(move_without_caption(original, 3, placement).is_err());
    }

    #[test]
    fn keeps_an_unambiguous_figure_anchor_and_its_reference_text() {
        for (metadata, label) in [
            ("[[gauge]]", ""),
            ("[[gauge,Gauge reference]]", "Gauge reference"),
            ("[id=\"gauge\"]", ""),
            ("[id=gauge]", ""),
            ("[#gauge]", ""),
        ] {
            let original = format!(
                "= Manual\r\n\r\nRead <<gauge>>.\r\n\r\n{metadata}\r\nimage::dial.png[Dial]\r\n\r\nCheck the *blue indicator*.\r\n"
            );
            let placement = FigureTextPlacement::ParagraphCaret(FigureTextCaret {
                lines: LineRange::single(8),
                byte: "Check the *blue ".len(),
            });
            let moved = move_without_caption(&original, 6, placement).unwrap();
            assert_eq!(
                moved.source,
                format!(
                    "= Manual\r\n\r\nRead <<gauge>>.\r\n\r\nCheck the *blue anchor:gauge[{label}]image:dial.png[Dial] indicator*.\r\n"
                )
            );
            let next = move_without_caption(&original, 6, FigureTextPlacement::NextParagraphStart)
                .unwrap();
            assert_eq!(
                next.source,
                format!(
                    "= Manual\r\n\r\nRead <<gauge>>.\r\n\r\nanchor:gauge[{label}]image:dial.png[Dial] Check the *blue indicator*.\r\n"
                )
            );
        }
    }

    #[test]
    fn refuses_figure_anchor_collisions() {
        let original = "= Manual\n\nRead <<gauge>>.\n\n[[gauge]]\nimage::dial.png[Dial]\n\n[[gauge]]\n== Existing\n\nCheck the *blue indicator*.\n";
        let placement = FigureTextPlacement::ParagraphCaret(FigureTextCaret {
            lines: LineRange::single(11),
            byte: "Check the *blue ".len(),
        });
        let result = move_without_caption(original, 6, placement);
        assert!(
            result
                .err()
                .is_some_and(|error| error.contains("unique destination"))
        );

        let label_collision = "= Manual\n\nRead <<Calibration>>.\n\n[[gauge,Calibration]]\nimage::dial.png[Dial]\n\nCheck the dial.\n\n[[another-gauge,Calibration]]\n== Existing\n\nKeep this note.\n";
        let result =
            move_without_caption(label_collision, 6, FigureTextPlacement::NextParagraphStart);
        assert!(
            result
                .err()
                .is_some_and(|error| error.contains("reference text"))
        );
    }

    #[test]
    fn preserves_figure_caption_anchor_and_block_layout() {
        for (markup, error) in [
            (".The gauge\nimage::gauge.png[Dial]", "caption"),
            ("image::gauge.png[Dial,title=The gauge]", "caption"),
            ("[[gauge,{counter:plate}]]\nimage::gauge.png[Dial]", "anchor"),
            ("[#gauge.highlight]\nimage::gauge.png[Dial]", "anchor"),
            ("image::gauge.png[Dial,id=gauge]", "anchor"),
            ("image::gauge.png[Dial,pdfwidth=80vw]", "Page-width"),
            ("image::gauge.png[Dial,align=center]", "alignment"),
        ] {
            let original = format!("= Guide\n\nBefore.\n\n{markup}\n\nAfter.\n");
            let line = 4 + markup.lines().count();
            let result =
                move_without_caption(&original, line, FigureTextPlacement::PreviousParagraphEnd);
            assert!(
                result.err().is_some_and(|message| message.contains(error)),
                "{markup}"
            );
        }
    }

    #[test]
    fn leaves_the_document_unterminated_when_moving_its_last_figure() {
        let original =
            "= Guide\r\n\r\n== Inspection\r\n\r\nCheck the dial.  \r\n\r\nimage::dial.png[]";
        let moved =
            move_without_caption(original, 7, FigureTextPlacement::PreviousParagraphEnd).unwrap();
        assert_eq!(
            moved.source,
            "= Guide\r\n\r\n== Inspection\r\n\r\nCheck the dial. image:dial.png[]  "
        );
    }

    #[test]
    fn moves_the_selected_duplicate_to_a_figure_and_keeps_crlf_and_attributes() {
        let inline = r#"image:gauge.png["Dial, detail",32,24,pdfwidth=40mm,scaledwidth=50%,fit=line,role=detail,title="Inspect dial",link=guide.html]"#;
        let original = format!(
            "= Notebook\r\n\r\n*Inspect* {inline} first, then {inline} _continue_.\r\n\r\nRetain this note.\r\n"
        );
        let moved = move_image(
            &original,
            InlineImagePosition {
                lines: LineRange::single(3),
                occurrence: 1,
                matching_images: 2,
                host: InlineImageHost::Paragraph,
            },
            inline,
            inline,
        )
        .unwrap();
        assert_eq!(moved.line, 6);
        assert_eq!(
            moved.source,
            format!(
                "= Notebook\r\n\r\n*Inspect* {inline} first, then _continue_.\r\n\r\n.Inspect dial\r\n{}\r\n\r\nRetain this note.\r\n",
                inline
                    .replacen("image:", "image::", 1)
                    .replace(",title=\"Inspect dial\"", "")
            )
        );
    }

    #[test]
    fn moves_an_image_from_a_soft_wrapped_paragraph_without_splitting_the_text() {
        let inline = "image:gauge.png[Dial]";
        let source = format!(
            "= Notebook\n\n== Inspection\n\nFirst line\n{inline}\nlast line.\n\nNext paragraph."
        );
        let position = InlineImagePosition {
            lines: LineRange { start: 5, end: 7 },
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::Paragraph,
        };
        let converted = move_image(
            &source,
            position,
            inline,
            "image:gauge.png[Dial,pdfwidth=25%]",
        )
        .unwrap();
        assert_eq!(converted.line, 8);
        assert_eq!(
            converted.source,
            "= Notebook\n\n== Inspection\n\nFirst line\nlast line.\n\nimage::gauge.png[Dial,pdfwidth=25%]\n\nNext paragraph."
        );
    }

    #[test]
    fn promotes_an_image_only_paragraph_without_inserting_an_empty_paragraph() {
        let inline = "image:gauge.png[Dial]";
        let source = "= Notebook\n\nimage:gauge.png[Dial]";
        let position = InlineImagePosition {
            lines: LineRange::single(3),
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::Paragraph,
        };
        let converted = move_image(source, position, inline, inline).unwrap();
        assert_eq!(converted.line, 3);
        assert_eq!(converted.source, "= Notebook\n\nimage::gauge.png[Dial]");
    }

    #[test]
    fn refuses_an_ambiguous_match_count_or_a_macro_under_a_phrase_wrapper() {
        let inline = "image:gauge.png[Dial]";
        let source = format!("= Notebook\n\nA {inline} and *{inline}*.");
        let position = InlineImagePosition {
            lines: LineRange::single(3),
            occurrence: 0,
            matching_images: 2,
            host: InlineImageHost::Paragraph,
        };
        assert!(move_image(&source, position, inline, inline).is_err());
    }

    #[test]
    fn keeps_an_attribute_based_or_formatted_tooltip_in_its_original_field() {
        for title in ["{part}", "Read *before* starting."] {
            let inline = format!("image:gauge.png[Dial,title=\"{title}\"]");
            let (block, caption) = figure_markup(&inline, true, &preview_options()).unwrap();
            assert_eq!(block, inline.replacen("image:", "image::", 1));
            assert_eq!(caption, None);
        }
    }

    #[test]
    fn moves_a_heading_image_before_the_sections_first_block() {
        let inline = "image:gauge.png[Dial,title=Inspection]";
        let original = format!(
            "= Notebook\r\n\r\nSee <<inspection>>.\r\n\r\n[[inspection]]\r\n== Inspect {inline} *the dial*\r\n\r\nDo the inspection.\r\n\r\n== Finish\r\n\r\nContinue.\r\n"
        );
        let position = InlineImagePosition {
            lines: LineRange::single(6),
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::Heading,
        };
        let moved = move_image(&original, position, inline, inline).unwrap();
        assert_eq!(moved.line, 9);
        assert_eq!(
            moved.source,
            original.replace(
                &format!("Inspect {inline} *the dial*\r\n\r\n"),
                "Inspect *the dial*\r\n\r\n.Inspection\r\nimage::gauge.png[Dial]\r\n\r\n",
            )
        );
    }

    #[test]
    fn moves_a_document_title_image_below_author_and_document_attributes() {
        let inline = "image:gauge.png[Dial]";
        let original = format!(
            "= Inspect {inline} the dial\nJames Writer\n:toc:\n\n== Steps\n\nTighten the clamp.\n"
        );
        let position = InlineImagePosition {
            lines: LineRange::single(1),
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::Heading,
        };
        let moved = move_image(&original, position, inline, inline).unwrap();
        assert_eq!(moved.line, 5);
        assert_eq!(
            moved.source,
            "= Inspect the dial\nJames Writer\n:toc:\n\nimage::gauge.png[Dial]\n\n== Steps\n\nTighten the clamp.\n"
        );
        let image_only = format!("= {inline}\n\nKeep this paragraph.\n");
        assert!(move_image(&image_only, position, inline, inline).is_err());
    }

    #[test]
    fn moves_one_cells_image_after_the_table_and_preserves_the_adjacent_duplicate() {
        let inline = "image:gauge.png[Dial,32,24,pdfwidth=40mm]";
        let original = format!(
            "= Notebook\r\n\r\n[cols=\"1,1\",options=\"header\"]\r\n|===\r\n|Item |Value\r\n\r\n|Keep {inline} here. |Move {inline} next to *this task*.\r\n|===\r\n\r\nRetain this note.\r\n"
        );
        let position = InlineImagePosition {
            lines: LineRange::single(3),
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::TableCell {
                outer_table_line: 3,
                row: 1,
                cell: 1,
                paragraph_source_line: None,
            },
        };
        let moved = move_image(&original, position, inline, inline).unwrap();
        assert_eq!(moved.line, 10);
        assert_eq!(moved.source, original.replace(
            &format!("Move {inline} next to *this task*.\r\n|===\r\n"),
            "Move next to *this task*.\r\n|===\r\n\r\nimage::gauge.png[Dial,32,24,pdfwidth=40mm]\r\n",
        ));
    }

    #[test]
    fn moves_an_image_from_one_paragraph_in_a_compound_cell() {
        let inline = "image:gauge.png[Dial]";
        let original = format!(
            "= Notebook\n\n[cols=\"a,1\"]\n|===\n|Keep the first paragraph.\n\nRead {inline} beside the handle.\n|Stay in the second cell.\n|===\n\nRetain this note.\n"
        );
        let position = InlineImagePosition {
            lines: LineRange::single(3),
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::TableCell {
                outer_table_line: 3,
                row: 0,
                cell: 0,
                paragraph_source_line: Some(7),
            },
        };
        let moved = move_image(&original, position, inline, inline).unwrap();
        assert_eq!(moved.line, 11);
        assert_eq!(moved.source, original.replace(
            &format!("Read {inline} beside the handle.\n|Stay in the second cell.\n|===\n"),
            "Read beside the handle.\n|Stay in the second cell.\n|===\n\nimage::gauge.png[Dial]\n",
        ));
    }

    #[test]
    fn moves_a_nested_cell_image_without_moving_either_table() {
        let inline = "image:gauge.png[Dial]";
        let original = format!(
            "= Notebook\r\n\r\n[cols=\"a,1\"]\r\n|===\r\n|Outer description.\r\n\r\n[cols=\"1,1\"]\r\n!===\r\n!Keep {inline} here. !Move {inline} beside *this task*.\r\n!===\r\n\r\n|Outer neighbor.\r\n|===\r\n\r\nRetain this note.\r\n"
        );
        let position = InlineImagePosition {
            lines: LineRange::single(7),
            occurrence: 0,
            matching_images: 1,
            host: InlineImageHost::TableCell {
                outer_table_line: 3,
                row: 0,
                cell: 1,
                paragraph_source_line: None,
            },
        };
        let moved = move_image(&original, position, inline, inline).unwrap();
        assert_eq!(moved.line, 15);
        assert_eq!(
            moved.source,
            original
                .replace(&format!("Move {inline} beside"), "Move beside")
                .replace(
                    "\r\n|===\r\n\r\nRetain",
                    "\r\n|===\r\n\r\nimage::gauge.png[Dial]\r\n\r\nRetain"
                ),
        );
    }

    #[test]
    fn edits_authored_layout_and_preserves_every_other_field() {
        let authored = r#"image:assets/valve.png["Valve, detail", 32 , 16, title = "Old tooltip", pdfwidth=40pt, role="icon call", window=_blank, base=preserved]"#;
        let mut settings = read(authored).unwrap();
        assert_eq!(settings.width, "32");
        assert_eq!(settings.height, "16");
        assert_eq!(settings.title, "Old tooltip");
        assert_eq!(apply(authored, &settings).unwrap(), authored);
        settings.width = "48".into();
        settings.height = "24".into();
        settings.title = "Check, then close".into();
        settings.pdf_width = "64pt".into();
        settings.fit = "line".into();
        settings.link = "https://example.invalid/guide?model=4&part=2".into();
        let updated = apply(authored, &settings).unwrap();
        assert_eq!(
            updated,
            r#"image:assets/valve.png["Valve, detail", 48 , 24, title = "Check, then close", pdfwidth=64pt, role="icon call", window=_blank, base=preserved,link="https://example.invalid/guide?model=4&part=2",fit=line]"#
        );
        assert_eq!(read(&updated).unwrap(), settings);
        let html = html(&updated);
        assert!(
            html.contains("width=\"48\" height=\"24\" title=\"Check, then close\""),
            "{html}"
        );
        assert!(
            html.contains("href=\"https://example.invalid/guide?model=4&amp;part=2\"")
                || html.contains("href=\"https://example.invalid/guide?model=4&part=2\""),
            "{html}"
        );
        assert!(html.contains("before") && html.contains("after"));
    }

    #[test]
    fn resolves_inline_size_references_at_their_image_and_edits_one_authored_field() {
        let authored = r#"image:valve.png[Valve,"{canvas}", {height}, pdfwidth = "{print}",scaledwidth={fallback},title="Valve, detail",role=quality]"#;
        let source = format!(
            "= Guide\r\n:canvas: 24\r\n:height: 18\r\n:print: 18pt\r\n:fallback: 20%\r\n\r\n*Check* {authored} _first_.  \r\n\r\n:canvas: 50\r\n:print: 32pt\r\n\r\nLater {authored}.\r\n"
        );
        let mut properties = read_at(authored, &source, Some(LineRange::single(7))).unwrap();
        assert_eq!(InlineImageField::Width.displayed(&properties), "24");
        assert_eq!(InlineImageField::Height.displayed(&properties), "18");
        assert_eq!(InlineImageField::PdfWidth.displayed(&properties), "18pt");
        assert_eq!(InlineImageField::ScaledWidth.displayed(&properties), "20%");
        assert_eq!(apply(authored, &properties).unwrap(), authored);
        InlineImageField::PdfWidth.set(&mut properties, "30pt".into());
        assert_eq!(InlineImageField::PdfWidth.inherited(&properties), None);
        assert_eq!(
            apply(authored, &properties).unwrap(),
            authored.replace("\"{print}\"", "\"30pt\"")
        );
        let later = read_at(authored, &source, Some(LineRange::single(12))).unwrap();
        assert_eq!(InlineImageField::Width.displayed(&later), "50");
        assert_eq!(InlineImageField::PdfWidth.displayed(&later), "32pt");
        let ambiguous = read_at(authored, &source, Some(LineRange { start: 7, end: 12 })).unwrap();
        assert_eq!(InlineImageField::Width.displayed(&ambiguous), "{canvas}");
        let literal = authored.replace("{canvas}", "&#123;canvas&#125;");
        let literal_source = source.replace(authored, &literal);
        let literal_settings =
            read_at(&literal, &literal_source, Some(LineRange::single(7))).unwrap();
        assert_eq!(InlineImageField::Width.inherited(&literal_settings), None);
        assert_eq!(apply(&literal, &literal_settings).unwrap(), literal);
    }

    #[test]
    fn edits_only_the_selected_inline_images_inherited_frame() {
        let authored = r#"image:dial.png[Dial,24,role="quiet {frame} detail"]"#;
        let source = format!(
            "= Guide\r\n:frame: th inspection\r\n\r\nSee {authored}.\r\n\r\n:frame: published\r\n\r\nThen {authored}.\r\n"
        );
        let mut settings = read_at(authored, &source, Some(LineRange::single(4))).unwrap();
        assert!(settings.thumbnail && settings.thumbnail_inherited && settings.shared_frame);
        assert_eq!(apply(authored, &settings).unwrap(), authored);
        settings.width = "48".into();
        assert_eq!(apply(authored, &settings).unwrap(), authored.replace("24", "48"));
        settings.thumbnail = false;
        assert!(apply(authored, &settings).is_err_and(|error| error.contains("Use current styles")));
        settings.use_current_placement_roles = true;
        assert_eq!(
            apply(authored, &settings).unwrap(),
            authored.replace("24", "48").replace("{frame}", "inspection")
        );
        settings.reset();
        assert!(apply(authored, &settings).is_err_and(|error| error.contains("Use current styles")));
        let later = read_at(authored, &source, Some(LineRange::single(8))).unwrap();
        assert!(!later.thumbnail && !later.shared_frame);
        let single = source.replace("th inspection", "thumb");
        let mut settings = read_at(authored, &single, Some(LineRange::single(4))).unwrap();
        assert!(settings.thumbnail && settings.thumbnail_inherited && !settings.shared_frame);
        settings.thumbnail = false;
        assert_eq!(apply(authored, &settings).unwrap(), authored.replace(" {frame}", ""));
    }

    #[test]
    fn resolves_inline_description_and_link_references_without_changing_other_fields() {
        let link = "https://example.test/gauge?mode=large&version=1";
        let changed_link = "https://example.test/manual?mode=print&version=2";
        for authored_description in ["alt = \"{dial-label}\"", "'{dial-label}'"] {
            let authored = format!(
                "image:gauge.png[{authored_description},24, link = '{{dial-link}}', window=_blank,opts=nofollow, role=\"quality {{frame-role}}\"]"
            );
            let source = format!(
                "= Guide\r\n:dial-label: Pressure dial\r\n:dial-link: {link}\r\n\r\n*Check* {authored} __before__ using it.\r\n\r\n:dial-label: Later name\r\n:dial-link: https://example.test/later\r\n"
            );
            let mut props = read_at(&authored, &source, Some(LineRange::single(5))).unwrap();
            assert_eq!(
                props.inherited_description.as_deref(),
                Some("Pressure dial")
            );
            assert_eq!(InlineImageField::Link.displayed(&props), link);
            assert_eq!(apply(&authored, &props).unwrap(), authored);

            let mut fields = crate::inline_authoring::parse(&authored).unwrap();
            fields.secondary = "Pressure dial, revised".into();
            let described = crate::inline_authoring::update(&authored, &fields)
                .unwrap()
                .source;
            assert_eq!(
                described,
                authored.replace("{dial-label}", "Pressure dial, revised")
            );
            assert!(html(&described).contains("alt=\"Pressure dial, revised\""));

            InlineImageField::Link.set(&mut props, changed_link.into());
            assert_eq!(InlineImageField::Link.inherited(&props), None);
            let linked = apply(&described, &props).unwrap();
            assert_eq!(linked, described.replace("{dial-link}", changed_link));
            let html = html(&linked);
            assert!(
                html.contains("href=\"https://example.test/manual?mode=print&amp;version=2\""),
                "{html}"
            );
            assert!(html.contains("target=\"_blank\""), "{html}");
        }
    }

    #[test]
    fn removes_fields_without_reassigning_positional_dimensions() {
        let authored = r#"image:valve.png[title="Old", 40 ,20,scale=50,fit=none,role="info"]"#;
        let mut settings = read(authored).unwrap();
        assert_eq!(settings.width, "40");
        assert_eq!(settings.height, "20");
        settings.title.clear();
        settings.scale.clear();
        settings.fit.clear();
        let updated = apply(authored, &settings).unwrap();
        assert_eq!(updated, r#"image:valve.png[, 40 ,20,role="info"]"#);
        assert_eq!(read(&updated).unwrap(), settings);
        assert!(html(&updated).contains("width=\"40\" height=\"20\""));
    }

    #[test]
    fn adds_a_literal_title_and_print_properties_to_an_empty_macro() {
        let settings = InlineImageProperties {
            title: "Check \"valve\" [detail] & pressure".into(),
            scaled_width: "25%".into(),
            scale: "50".into(),
            link: "#detail".into(),
            ..Default::default()
        };
        let source = apply("image:valve.png[]", &settings).unwrap();
        assert_eq!(read(&source).unwrap(), settings);
        let html = html(&source);
        assert!(
            html.contains("href=\"#detail\"") && html.contains("title="),
            "{html}"
        );
        assert!(html.contains("alt=\"valve\""), "{html}");
    }

    #[test]
    fn toggles_a_thumbnail_frame_without_rewriting_an_inline_image_role_list() {
        for roles in ["quiet", "\"quiet  right\"", "'quiet  right'"] {
            let original = format!("image:valve.png[Valve,40,20,role={roles},title=Check]");
            let mut props = read(&original).unwrap();
            assert!(!props.thumbnail);
            props.thumbnail = true;
            let framed = apply(&original, &props).unwrap();
            assert!(read(&framed).unwrap().thumbnail);
            assert!(html(&framed).contains("thumb"), "{framed}");
            props.thumbnail = false;
            assert_eq!(apply(&framed, &props).unwrap(), original);
        }
        let alias = "image:valve.png[Valve, role=\"quiet th right\", width=40]";
        let mut props = read(alias).unwrap();
        assert!(props.thumbnail);
        assert_eq!(apply(alias, &props).unwrap(), alias);
        props.thumbnail = false;
        assert_eq!(apply(alias, &props).unwrap(), alias.replace(" th", ""));
    }

    #[test]
    fn rejects_bad_values_for_new_edits_and_preserves_unedited_legacy_spelling() {
        let authored = "image:valve.png[Valve,pdfwidth=30vw,role=detail]";
        let mut settings = read(authored).unwrap();
        settings.title = "Keep the original width".into();
        assert!(
            apply(authored, &settings)
                .unwrap()
                .contains("pdfwidth=30vw")
        );
        for (invalid, error) in [
            (
                InlineImageProperties {
                    pdf_width: "40vw".into(),
                    ..Default::default()
                },
                "PDF width",
            ),
            (
                InlineImageProperties {
                    scale: "-5".into(),
                    ..Default::default()
                },
                "scale",
            ),
            (
                InlineImageProperties {
                    fit: "contain".into(),
                    ..Default::default()
                },
                "fit",
            ),
            (
                InlineImageProperties {
                    height: "20".into(),
                    ..Default::default()
                },
                "width",
            ),
            (
                InlineImageProperties {
                    link: "javascript:alert(1)".into(),
                    ..Default::default()
                },
                "link",
            ),
        ] {
            assert!(
                apply("image:valve.png[]", &invalid)
                    .unwrap_err()
                    .contains(error)
            );
        }
        assert!(read("image::valve.png[]").is_none());
    }

    fn html(image: &str) -> String {
        asciidoc_html5::convert_with(&format!("before {image} after"), &preview_options())
    }

    #[test]
    fn keeps_an_attribute_based_target_and_unedited_authoring_hints() {
        let authored = r#"image:{media}/valve.png["Valve",25,role="critical wide", title="A &#91; reference",custom="{detail}"]"#;
        let mut settings = read(authored).unwrap();
        assert_eq!(settings.title, "A [ reference");
        settings.pdf_width = "16mm".into();
        let changed = apply(authored, &settings).unwrap();
        assert_eq!(changed, authored.replace("]", ",pdfwidth=16mm]"));
    }

    #[test]
    fn refuses_lookalikes_with_text_outside_the_macro() {
        assert!(read("image:valve.png[] tail]").is_none());
        assert!(read("image:valve.png[title=unfinished] trailing [text]").is_none());
        let authored = "  image:valve.png[Valve]  ";
        let mut settings = read(authored).unwrap();
        settings.fit = "line".into();
        assert_eq!(
            apply(authored, &settings).unwrap(),
            "  image:valve.png[Valve,fit=line]  "
        );
    }
}
