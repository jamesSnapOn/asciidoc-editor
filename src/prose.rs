//! Source-backed inline elements for paragraphs whose rendered text is lossy.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, BlockSelector, FindBlocks, IsBlock, QuoteBlock, SimpleBlock, SimpleBlockStyle},
    content::Content,
    document::InterpretedValue,
    inlines::{CharRef, InlineNode, RawOrigin, Ref, RefVariant, SpanForm, StyleVariant},
    parser::{Fidelity, Transform},
};
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use crate::{
    inline::{self, PASSTHROUGH_END, PASSTHROUGH_START, PROTECTED_SOURCE, SOURCE_DELIMITER},
    render::SourceLocations,
    source::LineRange,
};

type ScopedAttributes<'a> = HashMap<String, &'a InterpretedValue>;

#[derive(Default)]
pub struct Paragraphs {
    prose: HashMap<usize, Option<LocatedParagraph>>,
    quoted: HashMap<usize, Option<QuotedParagraph>>,
    markdown_quotes: HashMap<usize, Option<MarkdownQuote>>,
    markdown_quote_lines: HashSet<usize>,
    simple_example_lines: HashSet<usize>,
}

enum LocatedParagraph {
    Contiguous {
        range: LineRange,
        inline: Option<Paragraph>,
    },
    Conditional(ConditionalParagraph),
}

impl Paragraphs {
    pub fn range(&self, line: usize) -> Option<LineRange> {
        match self.prose.get(&line)?.as_ref()? {
            LocatedParagraph::Contiguous { range, .. } => Some(*range),
            LocatedParagraph::Conditional(_) => None,
        }
    }

    pub fn get(&self, line: &usize) -> Option<&Paragraph> {
        match self.prose.get(line)?.as_ref()? {
            LocatedParagraph::Contiguous { inline, .. } => inline.as_ref(),
            LocatedParagraph::Conditional(_) => None,
        }
    }

    pub(crate) fn conditional(&self, line: usize) -> Option<&ConditionalParagraph> {
        match self.prose.get(&line)?.as_ref()? {
            LocatedParagraph::Conditional(projection) => Some(projection),
            LocatedParagraph::Contiguous { .. } => None,
        }
    }

    pub(crate) fn quoted(&self, line: usize) -> Option<&QuotedParagraph> {
        self.quoted.get(&line)?.as_ref()
    }

    pub(crate) fn markdown_quote(&self, line: usize) -> Option<&MarkdownQuote> {
        self.markdown_quotes.get(&line)?.as_ref()
    }

    pub(crate) fn markdown_quote_lines(&self) -> &HashSet<usize> {
        &self.markdown_quote_lines
    }

    pub(crate) fn is_simple_example(&self, line: usize) -> bool {
        self.simple_example_lines.contains(&line)
    }
}

pub(crate) struct QuotedParagraph {
    pub(crate) range: LineRange,
    pub(crate) text: String,
    pub(crate) suffix: String,
    pub(crate) markup: Option<Paragraph>,
}

pub(crate) struct MarkdownQuote {
    pub(crate) range: LineRange,
    pub(crate) paragraphs: Vec<Option<MarkdownParagraph>>,
}

pub(crate) struct MarkdownParagraph {
    pub(crate) range: LineRange,
    pub(crate) text: String,
    pub(crate) markup: Option<Paragraph>,
}

pub(crate) struct ConditionalParagraph {
    pub(crate) rendered_source: String,
    pub(crate) lines: Vec<ConditionalLine>,
    pub(crate) markup: Option<Paragraph>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ConditionalLine {
    pub(crate) line: usize,
    pub(crate) guarded: bool,
}

pub struct Paragraph {
    source: String,
    parts: Vec<Part>,
    restore_padding: bool,
}

struct Part {
    visible: Visible,
    source: Option<String>,
}

#[derive(Clone, Copy)]
enum Annotation {
    Inline,
    Verbatim,
}

enum Visible {
    Invisible,
    Text(String),
    Group(Vec<Part>),
    LineBreak(String),
    Element {
        selector: &'static str,
        delimiter: Option<&'static str>,
        parts: Option<Vec<Part>>,
        style_prefix: Option<String>,
    },
    SourceLink {
        prefix: String,
        label: String,
        suffix: String,
        parts: Vec<Part>,
    },
    Passthrough {
        tag: String,
        start: String,
        end: String,
        text: String,
    },
}

#[derive(Default)]
struct RenderedChildren {
    next: u32,
    text: String,
    offset: usize,
    after_break: bool,
}

/// A paragraph's editable content excludes block titles and attached attributes.
/// For single-line conditions, each visible source line is verified on its own.
pub(crate) fn from_document(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    source: &str,
) -> Paragraphs {
    let mut paragraphs = Paragraphs::default();
    let physical = source.lines().collect::<Vec<_>>();
    // A later declaration may replace an earlier field value. Capture the
    // active declarations while traversing the original block order, without
    // cloning entire attribute sets for each paragraph.
    let track_fields = source.contains(" \n")
        || source.contains("\t\n")
        || (source.contains('{') && source.contains('['));
    let mut scoped = HashMap::new();
    if track_fields {
        for entry in document.header().attributes() {
            scoped.insert(entry.name().data().to_lowercase(), entry.value());
        }
    }
    let selector = BlockSelector::new().traverse_documents(true);
    for block in document.find_blocks(&selector) {
        if track_fields
            && let Block::DocumentAttribute(entry) = block
            && locations.parsed_span_start(block.span()).is_some()
        {
            scoped.insert(entry.name().data().to_lowercase(), entry.value());
        }
        if let Block::Quote(quote) = block
            && let Some(parsed) = locations.parsed_span_start(block.span())
            && markdown_body_start(quote, &block.span().data().lines().collect::<Vec<_>>())
                .is_some()
        {
            paragraphs.markdown_quote_lines.insert(parsed);
            if let Some(range) = locations.range(block.span()) {
                paragraphs
                    .markdown_quotes
                    .entry(range.start)
                    .and_modify(|stored| *stored = None)
                    .or_insert_with(|| markdown_quote(quote, range, source));
            }
        }
        if let Block::Quote(quote) = block
            && let Some(line) = locations.line(block.span().line())
            && let Some(content) = quote.content()
            && let Some(range) = locations.range(content.original())
            && let Some(full) = locations.range(block.span())
            && range.end.checked_add(1) == Some(full.end)
        {
            let authored = crate::source::text_of(source, range);
            let text = content.original().data().trim_end_matches([' ', '\t']);
            if let Some(suffix) = authored
                .strip_prefix('"')
                .and_then(|line| line.strip_prefix(text))
                && suffix
                    .trim_start_matches([' ', '\t'])
                    .strip_prefix('"')
                    .is_some_and(|padding| padding.trim().is_empty())
            {
                paragraphs
                    .quoted
                    .entry(line)
                    .and_modify(|quote| *quote = None)
                    .or_insert_with(|| {
                        Some(QuotedParagraph {
                            range,
                            text: text.into(),
                            suffix: suffix.into(),
                            markup: Paragraph::from_content(content, text),
                        })
                    });
            }
        }
        let Block::Simple(simple) = block else {
            continue;
        };
        if simple.style() != SimpleBlockStyle::Paragraph {
            continue;
        }
        if locations.parsed_span_start(simple.span()).is_none() {
            continue;
        }
        let Some(line) = locations.line(simple.span().line()) else {
            continue;
        };
        if block.declared_style() == Some("example") {
            paragraphs.simple_example_lines.insert(line);
        }
        paragraphs
            .prose
            .entry(line)
            .and_modify(|paragraph| *paragraph = None)
            .or_insert_with(|| {
                let original = simple.content().original();
                let Some(mut range) = locations.range(original) else {
                    return conditional_paragraph(document, locations, simple, &physical)
                        .map(LocatedParagraph::Conditional);
                };
                let mut source = original.data();
                // The parser keeps leading and trailing line comments in the physical
                // paragraph span but omits them from the rendered paragraph.
                // Leave them outside the editable region so typing at its end
                // cannot append to a comment or an include's closing tag.
                let is_comment = |line: &str| line.starts_with("//") && !line.starts_with("///");
                while let Some((comment, after)) = source.split_once('\n') {
                    if !is_comment(comment) {
                        break;
                    }
                    source = after;
                    range.start += 1;
                }
                while let Some((before, comment)) = source.rsplit_once('\n') {
                    if !is_comment(comment) {
                        break;
                    }
                    source = before;
                    range.end -= 1;
                }
                if is_comment(source) {
                    return None;
                }
                Some(LocatedParagraph::Contiguous {
                    range,
                    inline: Paragraph::from_padded_block(document, simple, source, &scoped)
                        .or_else(|| Paragraph::from_scoped_content(simple.content(), source, &scoped)),
                })
            });
    }
    paragraphs
}

fn markdown_body_start(quote: &QuoteBlock<'_>, lines: &[&str]) -> Option<usize> {
    let offset = lines.iter().position(|line| {
        let line = line.trim_end();
        !(crate::source::is_block_title(line) || line.starts_with('[') && line.ends_with(']'))
    })?;
    (quote.content().is_none() && (lines[offset] == ">" || lines[offset].starts_with("> ")))
        .then_some(offset)
}

fn markdown_quote(quote: &QuoteBlock<'_>, range: LineRange, source: &str) -> Option<MarkdownQuote> {
    let authored = crate::source::text_of(source, range);
    let lines = authored.lines().collect::<Vec<_>>();
    let offset = markdown_body_start(quote, &lines)?;
    let lines = &lines[offset..];
    let paragraphs = quote
        .blocks()
        .iter()
        .filter_map(|block| {
            let Block::Simple(paragraph) = block else {
                return None;
            };
            (paragraph.style() == SimpleBlockStyle::Paragraph).then(|| {
                let content = paragraph.content();
                let span = content.original();
                let first = span.line().checked_sub(1)?;
                let body = span.data();
                let count = body.lines().count();
                if span.col() != 1 || count == 0 {
                    return None;
                }
                let text = markdown_paragraph_text(body);
                let actual = lines
                    .get(first..first + count)?
                    .iter()
                    .map(|line| line.strip_prefix("> ").unwrap_or(line))
                    .collect::<Vec<_>>()
                    .join("\n");
                (markdown_paragraph_text(&actual) == text).then(|| MarkdownParagraph {
                    range: LineRange {
                        start: range.start + offset + first,
                        end: range.start + offset + first + count - 1,
                    },
                    text,
                    markup: Paragraph::from_content(content, body),
                })
            })
        })
        .collect();
    Some(MarkdownQuote { range, paragraphs })
}

pub(crate) fn markdown_paragraph_text(written: &str) -> String {
    written
        .split('\n')
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Writes in-place prose while retaining each physical Markdown marker and padding.
pub(crate) fn markdown_paragraph_source(
    original: &str,
    root: LineRange,
    paragraph: LineRange,
    written: &str,
) -> Option<String> {
    let before = crate::source::text_of(original, paragraph);
    let written = markdown_paragraph_text(written);
    let revised = written.split('\n').collect::<Vec<_>>();
    let edited = retain_markdown_quote_markers(&before, &revised)?;

    // The local parser must still identify the same physical lines as one
    // paragraph in the quote. Markers typed into the body cannot turn the
    // paragraph into a new list, attribution, or nested block.
    let local = LineRange {
        start: paragraph.start.checked_sub(root.start)? + 1,
        end: paragraph.end.checked_sub(root.start)? + 1,
    };
    let quote_source =
        crate::source::replace(&crate::source::text_of(original, root), local, &edited);
    let document = asciidoc_html5::load_with(&quote_source, &crate::render::preview_options());
    let mut blocks = document.child_blocks();
    let Some(Block::Quote(quote)) = blocks.next() else {
        return None;
    };
    if blocks.next().is_some() {
        return None;
    }
    let quote = markdown_quote(
        quote,
        LineRange {
            start: 1,
            end: root.line_count().checked_sub(paragraph.line_count())? + revised.len(),
        },
        &quote_source,
    )?;
    let resized = LineRange {
        start: local.start,
        end: local.start + revised.len() - 1,
    };
    quote
        .paragraphs
        .into_iter()
        .flatten()
        .any(|plan| plan.range == resized && plan.text == written)
        .then_some(edited)
}

fn retain_markdown_quote_markers(before: &str, revised: &[&str]) -> Option<String> {
    let original = before
        .split('\n')
        .map(|line| {
            let (marker, body) = line
                .strip_prefix("> ")
                .map_or(("", line), |body| ("> ", body));
            let text = body.trim_end_matches([' ', '\t']);
            (marker, text, &body[text.len()..])
        })
        .collect::<Vec<_>>();
    let format =
        |(marker, _, padding): (&str, &str, &str), line: &str| format!("{marker}{line}{padding}");
    if original.len() == revised.len() {
        return Some(
            original
                .into_iter()
                .zip(revised)
                .map(|(old, new)| format(old, new))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    let start = original
        .iter()
        .zip(revised)
        .take_while(|(old, new)| old.1 == **new)
        .count();
    let unchanged_end = original[start..]
        .iter()
        .rev()
        .zip(revised[start..].iter().rev())
        .take_while(|(old, new)| old.1 == **new)
        .count();
    let end = original.len() - unchanged_end;
    let replaced = &original[start..end];
    let inserted = &revised[start..revised.len() - unchanged_end];
    if replaced.len() > 1 && inserted.len() > 1 {
        return None;
    }
    // Keep the first authored marker and the last surviving line's padding.
    // Additional lines are explicitly quoted, even beside a lazy continuation.
    let marker = replaced.first().map_or("> ", |line| line.0);
    let padding = replaced.last().map_or("", |line| line.2);
    Some(
        original[..start]
            .iter()
            .map(|&line| format(line, line.1))
            .chain(inserted.iter().enumerate().map(|(index, line)| {
                format(
                    (
                        if index == 0 { marker } else { "> " },
                        "",
                        if index + 1 == inserted.len() {
                            padding
                        } else {
                            ""
                        },
                    ),
                    line,
                )
            }))
            .chain(original[end..].iter().map(|&line| format(line, line.1)))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// A body edit must still parse as a single shorthand quote with the same credit.
pub(crate) fn valid_quoted_body(authored: &str, credit: &str, written: &str) -> bool {
    let source = format!("{authored}\n{credit}\n");
    let document = asciidoc_html5::load_with(&source, &crate::render::preview_options());
    let mut blocks = document.child_blocks();
    let Some(Block::Quote(quote)) = blocks.next() else {
        return false;
    };
    blocks.next().is_none()
        && quote.content().is_some_and(|content| {
            content.original().data().trim_end_matches([' ', '\t']) == written
        })
}

#[cfg(test)]
mod quoted_tests {
    use super::*;

    #[test]
    fn maps_markdown_quote_prose_without_rewriting_prefixes_or_nested_blocks() {
        let source = "= Notes\n\n> Read the *gauge*.  \nContinue normally.\n>\n> > Keep nested instructions.\n>\n> * Record the time.\n>\n> -- Ada, Workshop notes\n\nKeep this.\n";
        let preview = crate::render::render(source, true);
        let quote = preview.paragraphs.markdown_quote(3).unwrap();
        assert_eq!(quote.range, LineRange { start: 3, end: 10 });
        let paragraph = quote.paragraphs[0].as_ref().unwrap();
        assert_eq!(paragraph.range, LineRange { start: 3, end: 4 });
        assert_eq!(paragraph.text, "Read the *gauge*.\nContinue normally.");
        assert_eq!(
            markdown_paragraph_source(
                source,
                quote.range,
                paragraph.range,
                "Read the *gauge*.\nContinue safely."
            )
            .as_deref(),
            Some("> Read the *gauge*.  \nContinue safely.")
        );
        assert!(
            markdown_paragraph_source(
                source,
                quote.range,
                paragraph.range,
                "* Convert this paragraph\nInto a list."
            )
            .is_none()
        );
        assert_eq!(
            markdown_paragraph_source(source, quote.range, paragraph.range, "Only one line.")
                .as_deref(),
            Some("> Only one line.")
        );
    }

    #[test]
    fn splits_quote_rows_without_changing_later_lazy_markers_or_padding() {
        let before = "> Read the gauge. Continue.  \nThen log it.\t";
        assert_eq!(
            retain_markdown_quote_markers(
                before,
                &["Read the gauge. +", "Continue.", "Then log it."]
            )
            .as_deref(),
            Some("> Read the gauge. +\n> Continue.  \nThen log it.\t")
        );
        assert_eq!(
            retain_markdown_quote_markers(
                before,
                &["Read the gauge. Continue.", "Then +", "log it."]
            )
            .as_deref(),
            Some("> Read the gauge. Continue.  \nThen +\n> log it.\t")
        );
        assert_eq!(
            retain_markdown_quote_markers(
                "> Read. +\n> Continue.  \nThen log it.\t",
                &["Read. Continue.", "Then log it."]
            )
            .as_deref(),
            Some("> Read. Continue.  \nThen log it.\t")
        );
    }

    #[test]
    fn maps_the_quoted_body_and_its_original_closing_spacing() {
        let source = "= Notes\n\n\"Check the *gauge*,\nand record it.  \"  \n-- Ada Vale, Workshop notes\n\nKeep this.\n";
        let preview = crate::render::render(source, true);
        let quote = preview.paragraphs.quoted(3).unwrap();
        assert_eq!(quote.range, LineRange { start: 3, end: 4 });
        assert_eq!(quote.text, "Check the *gauge*,\nand record it.");
        assert_eq!(quote.suffix, "  \"  ");
        assert!(valid_quoted_body(
            "\"Check the *gauge*.  \"  ",
            "-- Ada Vale, Workshop notes",
            "Check the *gauge*."
        ));
        assert!(!valid_quoted_body(
            "\"Check the gauge.\n\nRead it.\"",
            "-- Ada Vale",
            "Check the gauge.\n\nRead it."
        ));
    }
}

fn conditional_paragraph(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    paragraph: &SimpleBlock<'_>,
    physical: &[&str],
) -> Option<ConditionalParagraph> {
    let span = paragraph.content().original();
    let first = locations.parsed_span_start(span)?;
    let mut previous = None;
    let mut conditional = false;
    let lines = span
        .data()
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let origin = document.source_map().origin_at(first + index, 1);
            let offset = origin.line.checked_sub(1)?;
            let authored = physical.get(offset)?;
            if origin.file.is_some() {
                return None;
            }
            if let Some(before) = previous {
                if before >= offset
                    || !physical[before + 1..offset]
                        .iter()
                        .all(|gap| crate::conditional_edit::single_line_body(gap).is_some())
                {
                    return None;
                }
                conditional |= before + 1 != offset;
            }
            previous = Some(offset);
            let (expected, guarded) = match origin.fidelity {
                Fidelity::Verbatim => (*authored, false),
                Fidelity::Transformed(Transform::Rewritten) => {
                    (crate::conditional_edit::single_line_body(authored)?, true)
                }
                _ => return None,
            };
            conditional |= guarded;
            (expected.trim_end() == line.trim_end()).then_some(ConditionalLine {
                line: origin.line,
                guarded,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (conditional && lines.len() > 1).then(|| ConditionalParagraph {
        rendered_source: span.data().trim_end_matches('\n').into(),
        lines,
        markup: Paragraph::from_block(paragraph, span.data()),
    })
}

pub(crate) fn conditional_line_source(raw: &str, content: &str, guarded: bool) -> Option<String> {
    if content.contains(['\n', '\r']) {
        return None;
    }
    if !guarded {
        return Some(content.into());
    }
    let old = crate::conditional_edit::single_line_body(raw)?;
    let (prefix, rest) = raw.split_once('[')?;
    let tail = rest.strip_prefix(old)?;
    let updated = format!("{prefix}[{content}{tail}");
    (crate::conditional_edit::single_line_body(&updated) == Some(content)).then_some(updated)
}

/// Projects inline content in hosts that do not have a paragraph source map.
/// A caller must still check the candidate against the exact authored text.
pub(crate) fn annotate_fragment(element: &Element, expected: &str) -> Option<Element> {
    let document = asciidoc_html5::load_with(expected, &crate::render::preview_options());
    let selector = BlockSelector::new();
    let mut blocks = document.find_blocks(&selector);
    let Block::Simple(paragraph) = blocks.next()? else {
        return None;
    };
    if blocks.next().is_some() || paragraph.style() != SimpleBlockStyle::Paragraph {
        return None;
    }
    Paragraph::from_block(paragraph, expected)?.annotate(element, expected)
}

/// Restores spaces and tabs omitted before physical line endings. The
/// serialized paragraph must already match after that one normalization.
pub fn with_line_padding(paragraph: &Element, expected: &str) -> Option<Element> {
    let (lines, mut padding): (Vec<_>, Vec<_>) = expected
        .split('\n')
        .map(|line| {
            let visible = line.trim_end_matches([' ', '\t']);
            (visible, &line[visible.len()..])
        })
        .unzip();
    padding.pop();
    if padding.iter().all(|spaces| spaces.is_empty()) {
        return None;
    }
    let normalized = lines.join("\n");
    if inline::block_text(&inline::from_node(paragraph)).trim_end() != normalized.trim_end() {
        return with_hard_break_padding(paragraph, expected).or_else(|| {
            // The reader can normalize a padded line before parsing inline
            // styles and assign several nodes the whole source span. Recover
            // delimiter provenance from the normalized spelling, then prove
            // the complete authored paragraph against its rendered children.
            let projected = annotate_fragment(paragraph, &normalized)?;
            with_hard_break_padding(&projected, expected)
        });
    }

    let candidate: Element = paragraph.clone_node_with_deep(true).ok()?.unchecked_into();
    let mut padding = padding.into_iter();
    restore_padding(&candidate, &mut padding)?;
    padding.next().is_none().then_some(candidate)
}

/// Isolate verified soft wraps so editing the word beside one does not turn
/// the rendered text node's physical newline into an ordinary space.
pub(crate) fn keep_soft_wraps(paragraph: &Element) {
    let Some(document) = paragraph.owner_document() else {
        return;
    };
    let _ = annotate_soft_wraps(&document, paragraph);
}

fn annotate_soft_wraps(document: &web_sys::Document, parent: &Element) -> Option<()> {
    let mut next = parent.first_child();
    while let Some(node) = next {
        next = node.next_sibling();
        if node.node_type() == Node::TEXT_NODE
            && let Some(value) = node.node_value().filter(|text| text.contains('\n'))
        {
            let contents = document.create_document_fragment();
            for line in value.split_inclusive('\n') {
                let text = line
                    .strip_suffix('\n')
                    .map_or(line, |body| body.trim_end_matches([' ', '\t']));
                if !text.is_empty() {
                    contents
                        .append_child(document.create_text_node(text).as_ref())
                        .ok()?;
                }
                if line.ends_with('\n') {
                    let ending = &line[text.len()..];
                    let wrap = document.create_element("span").ok()?;
                    if ending == "\n" {
                        wrap.set_attribute(inline::SOFT_WRAP, "").ok()?;
                    } else {
                        // Editing either adjacent word can make Chromium
                        // collapse the author's invisible padding. Only
                        // the padded separator needs a source token.
                        wrap.set_attribute(PROTECTED_SOURCE, ending).ok()?;
                        wrap.set_attribute("contenteditable", "false").ok()?;
                    }
                    wrap.set_text_content(Some("\n"));
                    contents.append_child(wrap.as_ref()).ok()?;
                }
            }
            parent.replace_child(contents.as_ref(), &node).ok()?;
        } else if node.node_type() == Node::ELEMENT_NODE {
            let child: &Element = node.unchecked_ref();
            if ![
                inline::SOFT_WRAP,
                PROTECTED_SOURCE,
                PASSTHROUGH_START,
                inline::GENERATED_HEADING_PREFIX,
            ]
            .iter()
            .any(|attribute| child.has_attribute(attribute))
            {
                annotate_soft_wraps(document, child)?;
            }
        }
    }
    Some(())
}

/// A paragraph can mix soft wraps and hard breaks, including hard breaks from
/// a block option. Follow the rendered boundaries in their actual order and
/// keep the projection only when the detached paragraph writes back exactly.
fn with_hard_break_padding(paragraph: &Element, expected: &str) -> Option<Element> {
    let candidate: Element = paragraph.clone_node_with_deep(true).ok()?.unchecked_into();
    let mut lines = expected.split('\n').peekable();
    restore_mixed_line_endings(&candidate, &mut lines)?;
    (lines.count() == 1
        && inline::block_text(&inline::from_node(&candidate)).trim_end() == expected.trim_end())
    .then_some(candidate)
}

fn restore_mixed_line_endings<'a>(
    node: &Node,
    lines: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
) -> Option<()> {
    if node.node_type() == Node::TEXT_NODE {
        let value = node.node_value()?;
        if !value.contains('\n') {
            return Some(());
        }
        let mut output = String::new();
        for part in value.split_inclusive('\n') {
            if let Some(text) = part.strip_suffix('\n') {
                let authored = lines.next()?;
                lines.peek()?;
                let trimmed = authored.trim_end_matches([' ', '\t']);
                output.push_str(text.trim_end_matches([' ', '\t']));
                output.push_str(&authored[trimmed.len()..]);
                output.push('\n');
            } else {
                output.push_str(part);
            }
        }
        node.set_node_value(Some(&output));
        return Some(());
    }

    if node.node_type() == Node::ELEMENT_NODE {
        let element: &Element = node.unchecked_ref();
        if element.has_attribute(PROTECTED_SOURCE) || element.has_attribute(PASSTHROUGH_START) {
            return Some(());
        }
        if element.tag_name() == "BR" {
            let authored = lines.next()?;
            let next_line = *lines.peek()?;
            let body = authored.trim_end_matches([' ', '\t']);
            let body = body.strip_suffix(" +").unwrap_or(body);
            let mut token = format!("{}\n", &authored[body.len()..]);
            let indent = &next_line[..next_line.len() - next_line.trim_start_matches([' ', '\t']).len()];
            if let Some(next) = node.next_sibling()
                && next.node_type() == Node::TEXT_NODE
                && let Some(value) = next.node_value()
            {
                let text = value.strip_prefix('\n').unwrap_or(&value);
                let visible = &text[..text.len() - text.trim_start_matches([' ', '\t']).len()];
                token.push_str(indent.strip_suffix(visible)?);
                next.set_node_value(Some(text));
            } else {
                token.push_str(indent);
            }
            element.set_attribute(inline::HARD_BREAK, &token).ok()?;
            return Some(());
        }
    }

    let children = node.child_nodes();
    for index in 0..children.length() {
        restore_mixed_line_endings(&children.item(index)?, lines)?;
    }
    Some(())
}

fn restore_padding<'a>(node: &Node, padding: &mut impl Iterator<Item = &'a str>) -> Option<()> {
    if node.node_type() == Node::TEXT_NODE {
        let value = node.node_value()?;
        if value.contains('\n') {
            let mut text = String::new();
            for line in value.split_inclusive('\n') {
                if let Some(line) = line.strip_suffix('\n') {
                    text.push_str(line);
                    text.push_str(padding.next()?);
                    text.push('\n');
                } else {
                    text.push_str(line);
                }
            }
            node.set_node_value(Some(&text));
        }
    } else {
        let children = node.child_nodes();
        for index in 0..children.length() {
            restore_padding(&children.item(index)?, padding)?;
        }
    }
    Some(())
}

impl Paragraph {
    /// Trimming before substitution can leave every inline with the span of
    /// the entire paragraph. Recover independent spans by parsing just this
    /// block with its own substitution options and referenced values. Values
    /// can change later in the document, so require identical rendered HTML
    /// here and exact original bytes again when projecting the editing host.
    fn from_padded_block(
        document: &Document<'_>,
        block: &SimpleBlock<'_>,
        source: &str,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Self> {
        if !source.contains(" \n") && !source.contains("\t\n") {
            return None;
        }
        let body = block.content().original();
        let prefix_len = body.byte_offset().checked_sub(block.span().byte_offset())?;
        let prefix = block.span().data().get(..prefix_len)?;
        if !source.contains('{') && !prefix.contains("subs") {
            return None;
        }
        let normalized = source
            .split('\n')
            .map(|line| line.trim_end_matches([' ', '\t']))
            .collect::<Vec<_>>()
            .join("\n");
        let fragment = format!("{prefix}{normalized}");
        let mut options = crate::render::preview_options();
        static REFERENCE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"\{(\w[\w-]*)\}").expect("paragraph attribute reference")
        });
        let fields = REFERENCE
            .captures_iter(&fragment)
            .map(|field| field[1].to_lowercase())
            .chain(["experimental", "hardbreaks-option", "stem"].map(str::to_owned));
        for name in fields {
            let value = scoped
                .get(&name)
                .copied()
                .cloned()
                .unwrap_or_else(|| document.attribute_value(&name));
            options = match value {
                InterpretedValue::Value(value) => options.attribute(name, value),
                InterpretedValue::Set => options.set(name),
                InterpretedValue::Unset => options,
            };
        }
        let normalized_doc = asciidoc_html5::load_with(&fragment, &options);
        let mut blocks = normalized_doc.child_blocks();
        let Block::Simple(parsed) = blocks.next()? else {
            return None;
        };
        if blocks.next().is_some()
            || parsed.style() != SimpleBlockStyle::Paragraph
            || parsed.content().original().data().trim_end() != normalized.trim_end()
            || parsed.content().rendered_html() != block.content().rendered_html()
        {
            return None;
        }
        let mut plan = Self::from_scoped_content(parsed.content(), &normalized, scoped)?;
        plan.source = source.to_owned();
        plan.restore_padding = true;
        Some(plan)
    }

    fn from_block(block: &SimpleBlock<'_>, source: &str) -> Option<Self> {
        Self::from_content(block.content(), source)
    }

    pub(crate) fn from_content(content: &Content<'_>, source: &str) -> Option<Self> {
        Self::from_scoped_content(content, source, &HashMap::new())
    }

    fn from_scoped_content(
        content: &Content<'_>,
        source: &str,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Self> {
        let original = content.original();
        let parts = Part::collect_parts(content.inlines(), source, original.byte_offset(), None, scoped)?;
        if !parts
            .iter()
            .any(|part| part.source.is_some() || matches!(part.visible, Visible::LineBreak(_)))
        {
            return None;
        }
        Some(Self {
            source: source.to_string(),
            parts,
            restore_padding: false,
        })
    }

    /// Builds a detached editing candidate. Every rendered child must be
    /// accounted for in source order before the caller tries the round trip.
    pub fn annotate(&self, paragraph: &Element, expected: &str) -> Option<Element> {
        if self.source.trim_end() != expected.trim_end() {
            return None;
        }
        let candidate = Self::annotate_parts(paragraph, &self.parts, Annotation::Inline)?;
        if self.restore_padding {
            with_hard_break_padding(&candidate, expected)
        } else {
            Some(candidate)
        }
    }

    pub(crate) fn annotate_verbatim(&self, body: &Element) -> Option<Element> {
        Self::annotate_parts(body, &self.parts, Annotation::Verbatim)
    }

    fn annotate_parts(paragraph: &Element, parts: &[Part], mode: Annotation) -> Option<Element> {
        let document = paragraph.owner_document()?;
        let candidate: Element = paragraph.clone_node_with_deep(false).ok()?.unchecked_into();
        let children = paragraph.child_nodes();
        let mut cursor = RenderedChildren::default();
        Self::append_parts(&document, &children, &candidate, &mut cursor, parts, mode)?;
        (!cursor.after_break
            && cursor.next == children.length()
            && cursor.offset == cursor.text.len())
        .then_some(candidate)
    }

    fn append_parts(
        document: &web_sys::Document,
        children: &web_sys::NodeList,
        candidate: &Element,
        cursor: &mut RenderedChildren,
        parts: &[Part],
        mode: Annotation,
    ) -> Option<()> {
        for part in parts {
            if cursor.after_break
                && !matches!(&part.visible, Visible::Text(value) if value.starts_with('\n'))
                && !matches!(&part.visible, Visible::Group(_))
            {
                return None;
            }
            let node: Node = match &part.visible {
                Visible::Invisible => document.create_text_node("").into(),
                Visible::Group(parts) => {
                    let group = document.create_element("span").ok()?;
                    Self::append_parts(document, children, &group, cursor, parts, mode)?;
                    group.into()
                }
                Visible::Text(value) => {
                    if cursor.offset == cursor.text.len() {
                        let child = children.item(cursor.next)?;
                        if child.node_type() != Node::TEXT_NODE {
                            return None;
                        }
                        cursor.text = child.node_value()?;
                        cursor.offset = 0;
                        cursor.next += 1;
                    }
                    cursor.text.get(cursor.offset..)?.strip_prefix(value)?;
                    cursor.offset += value.len();
                    // The converter emits the physical LF as text after the
                    // BR. It now belongs to the source token on the BR.
                    let value = if cursor.after_break {
                        cursor.after_break = false;
                        value.strip_prefix('\n')?
                    } else {
                        value
                    };
                    document.create_text_node(value).into()
                }
                Visible::LineBreak(token) => {
                    let child = children.item(cursor.next)?;
                    if cursor.offset != cursor.text.len() || child.node_name() != "BR" {
                        return None;
                    }
                    cursor.next += 1;
                    cursor.after_break = token.ends_with('\n');
                    let cloned = child.clone_node_with_deep(false).ok()?;
                    cloned
                        .unchecked_ref::<Element>()
                        .set_attribute(inline::HARD_BREAK, token)
                        .ok()?;
                    cloned
                }
                Visible::Element {
                    selector,
                    delimiter,
                    parts,
                    style_prefix,
                } => {
                    let child = children.item(cursor.next)?;
                    if cursor.offset != cursor.text.len()
                        || child.node_type() != Node::ELEMENT_NODE
                        || !child.unchecked_ref::<Element>().matches(selector).ok()?
                    {
                        return None;
                    }
                    cursor.next += 1;
                    let cloned = if let Some(parts) = parts
                        && let Some(nested) =
                            Self::annotate_parts(child.unchecked_ref(), parts, mode)
                    {
                        nested.into()
                    } else {
                        child.clone_node_with_deep(true).ok()?
                    };
                    if let Some(delimiter) = delimiter {
                        cloned
                            .unchecked_ref::<Element>()
                            .set_attribute(SOURCE_DELIMITER, delimiter)
                            .ok()?;
                    }
                    if let Some(prefix) = style_prefix {
                        cloned
                            .unchecked_ref::<Element>()
                            .set_attribute(inline::STYLE_PREFIX, prefix)
                            .ok()?;
                    }
                    cloned
                }
                Visible::SourceLink {
                    prefix,
                    label,
                    suffix,
                    parts,
                } => {
                    let child = children.item(cursor.next)?;
                    if cursor.offset != cursor.text.len() || child.node_name() != "A" {
                        return None;
                    }
                    cursor.next += 1;
                    if let Some(link) = Self::annotate_parts(child.unchecked_ref(), parts, mode) {
                        link.set_attribute(inline::LINK_LABEL_PREFIX, prefix).ok()?;
                        link.set_attribute(inline::LINK_LABEL_SOURCE, label).ok()?;
                        link.set_attribute(inline::LINK_LABEL_SUFFIX, suffix).ok()?;
                        link.into()
                    } else {
                        child.clone_node_with_deep(true).ok()?
                    }
                }
                Visible::Passthrough {
                    tag,
                    start,
                    end,
                    text: value,
                } => {
                    let child = children.item(cursor.next)?;
                    if cursor.offset != cursor.text.len() || child.node_type() != Node::ELEMENT_NODE
                    {
                        return None;
                    }
                    let element: &Element = child.unchecked_ref();
                    if !element.tag_name().eq_ignore_ascii_case(tag)
                        || element.child_element_count() != 0
                        || element.text_content().as_deref() != Some(value.as_str())
                    {
                        return None;
                    }
                    cursor.next += 1;
                    let cloned = child.clone_node_with_deep(true).ok()?;
                    let element: &Element = cloned.unchecked_ref();
                    element.set_attribute(PASSTHROUGH_START, start).ok()?;
                    element.set_attribute(PASSTHROUGH_END, end).ok()?;
                    cloned
                }
            };

            // Keep canonical markup directly editable even when a sibling
            // token needs protection. Verbatim serialization reads text, so
            // it needs the source token for markup as well.
            if let Some(source) = &part.source
                && (matches!(mode, Annotation::Verbatim)
                    || node.node_type() != Node::ELEMENT_NODE
                    || inline::to_asciidoc(&inline::from_nodes(std::slice::from_ref(&node)))
                        != *source)
            {
                let span = document.create_element("span").ok()?;
                span.set_attribute(PROTECTED_SOURCE, source).ok()?;
                span.append_child(&node).ok()?;
                if matches!(mode, Annotation::Inline)
                    && inline::index_term_source(&span, source).as_deref() == Some(source)
                {
                    span.set_attribute(inline::EDITABLE_INDEX_TERM, "").ok()?;
                } else {
                    span.set_attribute("contenteditable", "false").ok()?;
                }
                candidate.append_child(&span).ok()?;
            } else {
                candidate.append_child(&node).ok()?;
            }
        }

        Some(())
    }
}

impl Part {
    fn collect_parts(
        inlines: &[InlineNode<'_>],
        source: &str,
        start: usize,
        link_body: Option<&str>,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Vec<Self>> {
        let mut offset = 0;
        let mut parts = Vec::new();
        let mut inlines = inlines.iter().peekable();
        while let Some(inline) = inlines.next() {
            let span = inline.span();
            let recovered = if link_body.is_some_and(|body| std::ptr::eq(span.data(), body)) {
                // In a named label the parser can give every leaf around
                // an expanded attribute the entire option list's span.
                // The next independently positioned node bounds that run.
                if source.get(offset..)?.contains('{') {
                    let mut rest = inlines.clone();
                    let mut leaves = vec![inline];
                    while let Some(next) = rest.next_if(|next| {
                        std::ptr::eq(next.span().data(), span.data())
                    }) {
                        leaves.push(next);
                    }
                    let end = match rest.peek() {
                        Some(next) => next.span().byte_offset().checked_sub(start)?,
                        None => source.len(),
                    };
                    if let Some(fields) = Self::computed_label(
                        source.get(offset..end)?,
                        leaves.into_iter(),
                        scoped,
                    ) {
                        parts.extend(fields);
                        offset = end;
                        inlines = rest;
                        continue;
                    }
                }
                // Plain text and entities in a named link can carry the
                // full attribute list's span. Accept only a literal slice
                // at the next position in the authored label.
                let expected = match inline {
                    InlineNode::Text { value, .. } => value.as_ref(),
                    InlineNode::CharRef {
                        value: CharRef::Entity(entity),
                        ..
                    } => entity.as_ref(),
                    _ => return None,
                };
                let literal = source.get(offset..offset + expected.len())?;
                if literal != expected || literal.contains('{') && literal.contains('}') {
                    return None;
                }
                Some(literal)
            } else {
                None
            };
            if recovered.is_none() {
                let position = span.byte_offset().checked_sub(start)?;
                if position > offset {
                    Self::keep_silent_counters(&mut parts, source.get(offset..position)?)?;
                    offset = position;
                }
            }
            let raw = recovered.unwrap_or(span.data());
            let next = offset + raw.len();
            if (recovered.is_none() && span.byte_offset() != start + offset)
                || source.get(offset..next)? != raw
            {
                return None;
            }
            let same_location = |next: &&InlineNode<'_>| {
                next.span().byte_offset() == span.byte_offset() && next.span().data() == raw
            };
            if let Some(character) = raw
                .strip_prefix('{')
                .and_then(|raw| raw.strip_suffix('}'))
                .and_then(crate::inline_authoring::symbol)
                && matches!(
                    inline,
                    InlineNode::Text { .. }
                        | InlineNode::CharRef { .. }
                        | InlineNode::Raw {
                            origin: RawOrigin::Substitution,
                            ..
                        }
                )
            {
                // A character attribute such as {deg} can expand to several
                // parser leaves that all carry the same authored source span.
                // The exact rendered text is checked again by annotate_parts.
                while inlines.next_if(same_location).is_some() {}
                parts.push(Self {
                    visible: Visible::Text(character.into()),
                    source: Some(raw.into()),
                });
            } else if recovered.is_none()
                && inlines.peek().is_some_and(same_location)
                && is_attribute_reference(raw)
            {
                // A substituted phrase can contain several text and entity
                // leaves, all owned by one exact attribute reference.
                let expansion = std::iter::once(inline)
                    .chain(std::iter::from_fn(|| inlines.next_if(same_location)));
                parts.push(Self {
                    visible: Visible::Text(substituted_text(expansion)?),
                    source: Some(raw.into()),
                });
            } else if matches!(inline, InlineNode::LineBreak { .. }) {
                let newline = source.get(next..)?.starts_with('\n');
                if raw != " +" && !(raw.is_empty() && newline) {
                    return None;
                }
                let mut token = raw.to_string();
                if newline {
                    token.push('\n');
                }
                parts.push(Self {
                    visible: Visible::LineBreak(token),
                    source: None,
                });
            } else {
                if raw.is_empty() {
                    return None;
                }
                Self::append(&mut parts, inline, raw, scoped)?;
            }
            offset = next;
        }
        Self::keep_silent_counters(&mut parts, source.get(offset..)?)?;
        Some(parts)
    }

    /// Recover fields even when their values are identical. Accept an
    /// unambiguous literal separator, or require every declared value at
    /// this point in the document to match its exact displayed position.
    fn computed_label<'a, 'src: 'a>(
        raw: &str,
        leaves: impl Iterator<Item = &'a InlineNode<'src>>,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Vec<Self>> {
        if !raw.contains('{') {
            return None;
        }
        let displayed = substituted_text(leaves)?;
        Self::label_fields(raw, &displayed, None)
            .or_else(|| Self::label_fields(raw, &displayed, Some(scoped)))
    }

    fn label_fields(
        mut raw: &str,
        mut remaining: &str,
        scoped: Option<&ScopedAttributes<'_>>,
    ) -> Option<Vec<Self>> {
        let mut parts = Vec::new();
        while let Some(open) = raw.find('{') {
            let end = open + raw[open..].find('}')? + 1;
            let (before, token, after) = (&raw[..open], &raw[open..end], &raw[end..]);
            if !is_attribute_reference(token) || before.ends_with('\\') || before.contains('}') {
                return None;
            }
            remaining = remaining.strip_prefix(before)?;
            if !before.is_empty() {
                parts.push(Self {
                    visible: Visible::Text(before.into()),
                    source: None,
                });
            }
            let value = if let Some(fields) = scoped {
                let name = token[1..token.len() - 1].to_lowercase();
                let InterpretedValue::Value(value) = fields.get(&name).copied()? else {
                    return None;
                };
                remaining.strip_prefix(value.as_str())?;
                &remaining[..value.len()]
            } else if let Some(next) = after.find('{') {
                let separator = &after[..next];
                if separator.trim().is_empty() {
                    return None;
                }
                let boundary = remaining.find(separator)?;
                if remaining.rfind(separator)? != boundary {
                    return None;
                }
                &remaining[..boundary]
            } else {
                remaining.strip_suffix(after)?
            };
            if value.is_empty() || value == token {
                return None;
            }
            parts.push(Self {
                visible: Visible::Text(value.into()),
                source: Some(token.into()),
            });
            remaining = &remaining[value.len()..];
            raw = after;
        }
        if remaining != raw || raw.contains('}') {
            return None;
        }
        if !raw.is_empty() {
            parts.push(Self {
                visible: Visible::Text(raw.into()),
                source: None,
            });
        }
        Some(parts)
    }

    fn keep_silent_counters(parts: &mut Vec<Self>, mut source: &str) -> Option<()> {
        // The parser advances silent counters without emitting an inline node.
        // Recover only known source tokens from those gaps in the projection.
        while !source.is_empty() {
            let end = source.find('}')? + 1;
            let (token, rest) = source.split_at(end);
            if !token.starts_with("{counter2:")
                || !crate::inline_authoring::parse(token).is_some_and(|fields| {
                    fields.kind == crate::inline_authoring::InlineKind::AdvanceSequence
                })
            {
                return None;
            }
            parts.push(Self {
                visible: Visible::Invisible,
                source: Some(token.into()),
            });
            source = rest;
        }
        Some(())
    }

    fn append(
        parts: &mut Vec<Self>,
        inline: &InlineNode<'_>,
        raw: &str,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<()> {
        if let InlineNode::Text { value, .. } = inline
            && value.as_ref() == raw
            && raw.contains('\u{a0}')
        {
            for chunk in raw.split_inclusive('\u{a0}') {
                let plain = chunk.trim_end_matches('\u{a0}');
                if !plain.is_empty() {
                    parts.push(Self {
                        visible: Visible::Text(plain.to_string()),
                        source: None,
                    });
                }
                if plain.len() != chunk.len() {
                    // The serializer normalizes browser padding to spaces.
                    // Keep the author's nonbreaking space distinct from it.
                    let space = chunk[plain.len()..].to_string();
                    parts.push(Self {
                        visible: Visible::Text(space.clone()),
                        source: Some(space),
                    });
                }
            }
        } else {
            parts.push(Self::from_inline(inline, raw, scoped)?);
        }
        Some(())
    }

    fn element(selector: &'static str) -> Visible {
        Visible::Element {
            selector,
            delimiter: None,
            parts: None,
            style_prefix: None,
        }
    }

    fn from_inline(
        inline: &InlineNode<'_>,
        raw: &str,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Self> {
        let visible = match inline {
            InlineNode::Text { value, .. } if !value.is_empty() => Visible::Text(value.to_string()),
            InlineNode::Raw {
                value,
                form,
                origin,
                ..
            } => crate::inline_authoring::literal_passthrough_display(raw, value, *form, origin)
                .map(Visible::Text)
                .or_else(|| passthrough_text(raw, value))?,
            InlineNode::CharRef { value, .. } => {
                let mut text = String::new();
                append_character_reference(&mut text, value)?;
                Visible::Text(text)
            }
            InlineNode::Ref(reference) => {
                Self::source_link(reference, raw, scoped).unwrap_or_else(|| Visible::Element {
                    selector: "a",
                    delimiter: None,
                    parts: Self::link_label(reference, raw, scoped),
                    style_prefix: None,
                })
            }
            InlineNode::Image(_) => Self::element("span.image, span.icon"),
            InlineNode::Stem(stem) => {
                Visible::Text(crate::equation_edit::inline_preview_text(stem)?)
            }
            InlineNode::Footnote(_) => Self::element("sup.footnote, sup.footnoteref"),
            InlineNode::Anchor(_) => Self::element("a[id]"),
            InlineNode::Ui(_) => {
                Self::element("kbd, span.keyseq, b.button, span.menuseq, b.menuref")
            }
            InlineNode::IndexTerm(term) if !term.visible => Visible::Invisible,
            InlineNode::IndexTerm(term) => {
                if let Some(text) = term.terms.first() {
                    Visible::Text(text.to_string())
                } else {
                    let (open, close) = if raw.starts_with("((") {
                        ("((", "))")
                    } else {
                        ("indexterm2:[", "]")
                    };
                    let inner = raw.strip_prefix(open)?.strip_suffix(close)?;
                    Visible::Group(Self::collect_parts(
                        &term.children,
                        inner,
                        term.span().byte_offset() + open.len(),
                        None,
                        scoped,
                    )?)
                }
            }
            InlineNode::Styled(style) if style.passthrough.is_none() => {
                let (selector, constrained, unconstrained) = match style.variant {
                    StyleVariant::Strong => ("strong", "*", "**"),
                    StyleVariant::Emphasis => ("em", "_", "__"),
                    StyleVariant::Code => ("code", "`", "``"),
                    StyleVariant::Mark => ("mark", "#", "##"),
                    StyleVariant::Unquoted => ("span", "#", "##"),
                    StyleVariant::Superscript => ("sup", "^", "^"),
                    StyleVariant::Subscript => ("sub", "~", "~"),
                    _ => return None,
                };
                let delimiter = if style.form == SpanForm::Unconstrained {
                    unconstrained
                } else {
                    constrained
                };
                let prefix = if raw.starts_with('[') {
                    raw.find(']').map(|end| &raw[..=end])
                } else {
                    None
                };
                let prefix_len = prefix.map_or(0, str::len);
                let inner = raw[prefix_len..]
                    .strip_prefix(delimiter)
                    .and_then(|value| value.strip_suffix(delimiter));
                let parts = inner.and_then(|inner| {
                    Self::collect_parts(
                        &style.children,
                        inner,
                        style.span().byte_offset() + prefix_len + delimiter.len(),
                        None,
                        scoped,
                    )
                });
                // Strong, emphasis, and code already serialize their ordinary
                // delimiter without a special attribute on the element.
                let explicit = !matches!(delimiter, "*" | "_" | "`");
                Visible::Element {
                    selector,
                    delimiter: (inner.is_some() && (explicit || prefix.is_some()))
                        .then_some(delimiter),
                    parts,
                    style_prefix: inner.and(prefix).map(str::to_owned),
                }
            }
            _ => return None,
        };
        let source = match &visible {
            Visible::Text(text) if text == raw => None,
            _ => Some(raw.to_string()),
        };
        Some(Self { visible, source })
    }

    fn link_label(
        reference: &Ref<'_>,
        raw: &str,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Vec<Self>> {
        if reference.variant != RefVariant::Link
            || reference.window.is_some()
            || !reference.roles.is_empty()
            || reference
                .attrs
                .attributes()
                .any(|attr| attr.name().is_some())
        {
            return None;
        }
        let link = reference.span();
        let first = reference.children.first()?.span();
        let last = reference.children.last()?.span();
        let start = first.byte_offset().checked_sub(link.byte_offset())?;
        let end = last.byte_offset().checked_sub(link.byte_offset())? + last.data().len();
        // The children must cover the whole explicit label. Leave implicit
        // captions, link options, and rewritten spans on the protected path.
        if !raw.get(..start)?.ends_with('[') || raw.get(end..)? != "]" {
            return None;
        }
        Self::collect_parts(
            &reference.children,
            raw.get(start..end)?,
            first.byte_offset(),
            None,
            scoped,
        )
    }

    fn source_link(
        reference: &Ref<'_>,
        raw: &str,
        scoped: &ScopedAttributes<'_>,
    ) -> Option<Visible> {
        let label = crate::link_edit::projected_label(raw, reference)?;
        let parts = Self::collect_parts(
            &reference.children,
            label.label,
            reference.span().byte_offset() + label.prefix.len(),
            Some(label.body),
            scoped,
        )
        .or_else(|| Self::computed_label(label.label, reference.children.iter(), scoped))?;
        Some(Visible::SourceLink {
            prefix: label.prefix.into(),
            label: label.label.into(),
            suffix: label.suffix.into(),
            parts,
        })
    }
}

fn is_attribute_reference(raw: &str) -> bool {
    static REFERENCE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\A\{\w[\w-]*\}\z").expect("attribute reference"));
    REFERENCE.is_match(raw)
}

pub(crate) fn substituted_text<'a, 'src: 'a>(
    mut leaves: impl Iterator<Item = &'a InlineNode<'src>>,
) -> Option<String> {
    let mut text = String::new();
    while let Some(leaf) = leaves.next() {
        match leaf {
            InlineNode::Text { value, .. } => text.push_str(value),
            InlineNode::CharRef { value, .. } => append_character_reference(&mut text, value)?,
            InlineNode::Raw {
                value,
                origin: RawOrigin::Substitution,
                ..
            } if value.as_ref() == "&" => {
                // Attribute expansion can supply an HTML entity as a raw
                // ampersand and a separate text suffix on the same span.
                let InlineNode::Text { value, .. } = leaves.next()? else {
                    return None;
                };
                let (entity, suffix) = value.split_once(';')?;
                append_entity(&mut text, entity)?;
                text.push_str(suffix);
            }
            _ => return None,
        }
    }
    (!text.is_empty()).then_some(text)
}

fn append_character_reference(text: &mut String, value: &CharRef<'_>) -> Option<()> {
    match value {
        CharRef::Special(value) => text.push(*value),
        CharRef::Replacement(value) => text.push_str(value),
        CharRef::Entity(value) => {
            let entity = value.strip_prefix('&')?.strip_suffix(';')?;
            append_entity(text, entity)?;
        }
    }
    Some(())
}

fn named_entity(entity: &str) -> Option<&'static str> {
    // html-escape 0.2.15 keeps only the first scalar of these 93 HTML5 names.
    // Generated from Python 3's html.entities.html5 (WHATWG named character
    // references), grouped by expansion. Regenerate the match arms with:
    //
    // from html.entities import html5
    // pairs = {k[:-1]: v for k,v in html5.items() if k.endswith(';') and len(v) > 1}
    // for value in sorted(set(pairs.values())):
    //     names = ' | '.join(f'"{name}"' for name in sorted(pairs) if pairs[name] == value)
    //     text = ''.join(r'\u{%x}' % ord(c) for c in value)
    //     print(f'        {names} => "{text}",')
    Some(match entity {
        "nvlt" => "\u{3c}\u{20d2}",
        "bne" => "\u{3d}\u{20e5}",
        "nvgt" => "\u{3e}\u{20d2}",
        "fjlig" => "\u{66}\u{6a}",
        "ThickSpace" => "\u{205f}\u{200a}",
        "nrarrw" => "\u{219d}\u{338}",
        "npart" => "\u{2202}\u{338}",
        "nang" => "\u{2220}\u{20d2}",
        "caps" => "\u{2229}\u{fe00}",
        "cups" => "\u{222a}\u{fe00}",
        "nvsim" => "\u{223c}\u{20d2}",
        "race" => "\u{223d}\u{331}",
        "acE" => "\u{223e}\u{333}",
        "NotEqualTilde" | "nesim" => "\u{2242}\u{338}",
        "napid" => "\u{224b}\u{338}",
        "nvap" => "\u{224d}\u{20d2}",
        "NotHumpDownHump" | "nbump" => "\u{224e}\u{338}",
        "NotHumpEqual" | "nbumpe" => "\u{224f}\u{338}",
        "nedot" => "\u{2250}\u{338}",
        "bnequiv" => "\u{2261}\u{20e5}",
        "nvle" => "\u{2264}\u{20d2}",
        "nvge" => "\u{2265}\u{20d2}",
        "nlE" | "nleqq" => "\u{2266}\u{338}",
        "NotGreaterFullEqual" | "ngE" | "ngeqq" => "\u{2267}\u{338}",
        "lvertneqq" | "lvnE" => "\u{2268}\u{fe00}",
        "gvertneqq" | "gvnE" => "\u{2269}\u{fe00}",
        "NotLessLess" | "nLtv" => "\u{226a}\u{338}",
        "nLt" => "\u{226a}\u{20d2}",
        "NotGreaterGreater" | "nGtv" => "\u{226b}\u{338}",
        "nGt" => "\u{226b}\u{20d2}",
        "NotSucceedsTilde" => "\u{227f}\u{338}",
        "NotSubset" | "nsubset" | "vnsub" => "\u{2282}\u{20d2}",
        "NotSuperset" | "nsupset" | "vnsup" => "\u{2283}\u{20d2}",
        "varsubsetneq" | "vsubne" => "\u{228a}\u{fe00}",
        "varsupsetneq" | "vsupne" => "\u{228b}\u{fe00}",
        "NotSquareSubset" => "\u{228f}\u{338}",
        "NotSquareSuperset" => "\u{2290}\u{338}",
        "sqcaps" => "\u{2293}\u{fe00}",
        "sqcups" => "\u{2294}\u{fe00}",
        "nvltrie" => "\u{22b4}\u{20d2}",
        "nvrtrie" => "\u{22b5}\u{20d2}",
        "nLl" => "\u{22d8}\u{338}",
        "nGg" => "\u{22d9}\u{338}",
        "lesg" => "\u{22da}\u{fe00}",
        "gesl" => "\u{22db}\u{fe00}",
        "notindot" => "\u{22f5}\u{338}",
        "notinE" => "\u{22f9}\u{338}",
        "nrarrc" => "\u{2933}\u{338}",
        "NotLeftTriangleBar" => "\u{29cf}\u{338}",
        "NotRightTriangleBar" => "\u{29d0}\u{338}",
        "ncongdot" => "\u{2a6d}\u{338}",
        "napE" => "\u{2a70}\u{338}",
        "NotLessSlantEqual" | "nleqslant" | "nles" => "\u{2a7d}\u{338}",
        "NotGreaterSlantEqual" | "ngeqslant" | "nges" => "\u{2a7e}\u{338}",
        "NotNestedLessLess" => "\u{2aa1}\u{338}",
        "NotNestedGreaterGreater" => "\u{2aa2}\u{338}",
        "smtes" => "\u{2aac}\u{fe00}",
        "lates" => "\u{2aad}\u{fe00}",
        "NotPrecedesEqual" | "npre" | "npreceq" => "\u{2aaf}\u{338}",
        "NotSucceedsEqual" | "nsce" | "nsucceq" => "\u{2ab0}\u{338}",
        "nsubE" | "nsubseteqq" => "\u{2ac5}\u{338}",
        "nsupE" | "nsupseteqq" => "\u{2ac6}\u{338}",
        "varsubsetneqq" | "vsubnE" => "\u{2acb}\u{fe00}",
        "varsupsetneqq" | "vsupnE" => "\u{2acc}\u{fe00}",
        "nparsl" => "\u{2afd}\u{20e5}",
        _ => {
            let index = html_escape::NAMED_ENTITIES
                .binary_search_by(|(name, _)| name.cmp(&entity.as_bytes()))
                .ok()?;
            html_escape::NAMED_ENTITIES[index].1
        }
    })
}

fn append_entity(text: &mut String, entity: &str) -> Option<()> {
    if entity.starts_with('#') {
        text.push(entity_character(entity)?);
    } else {
        // Keep the entire expansion associated with its authored token.
        text.push_str(named_entity(entity)?);
    }
    Some(())
}

/// A complete, visible character reference in a source-backed text span.
pub(crate) fn authored_characters(raw: &str) -> Option<String> {
    let entity = raw.strip_prefix('&')?.strip_suffix(';')?;
    let mut visible = String::new();
    append_entity(&mut visible, entity)?;
    (!visible.chars().any(char::is_control)).then_some(visible)
}

/// Asciidoctor PDF's formatted-text parser understands six named references.
/// Offer a single reversible conversion of other named characters to their
/// decimal equivalents. Raw text, inactive branches, includes and computed
/// values have no editable character token here and are left alone.
pub(crate) fn pdf_character_repair(
    source: &str,
    overrides: &crate::preview_variant::Overrides,
) -> Option<(usize, String)> {
    use std::{fmt::Write, ops::Range};

    fn visit_entities(
        nodes: &[InlineNode<'_>],
        visit: &mut impl FnMut(asciidoc_parser::Span<'_>),
    ) {
        for node in nodes {
            match node {
                InlineNode::CharRef { value: CharRef::Entity(name), .. }
                    if node.span().data() == name.as_ref() =>
                {
                    visit(node.span());
                }
                InlineNode::Styled(style) => visit_entities(&style.children, visit),
                InlineNode::Ref(reference) => visit_entities(&reference.children, visit),
                InlineNode::Footnote(note) => visit_entities(&note.children, visit),
                InlineNode::IndexTerm(term) => visit_entities(&term.children, visit),
                _ => {}
            }
        }
    }

    let collect = |text: &str| {
        let options = crate::preview_variant::configure(crate::render::preview_options(), overrides);
        let (document, _) = crate::section_styles::load_with_options(text, options);
        let lines: Vec<_> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(index, _)| index + 1))
            .collect();
        let mut ranges = HashSet::<Range<usize>>::new();
        crate::link_edit::visit_source_inlines(&document, |inlines| {
            visit_entities(inlines, &mut |span| {
                if let Some(range) = crate::link_edit::local_span(&document, text, &lines, span) {
                    ranges.insert(range);
                }
            });
        });
        ranges
    };

    let mut ranges: Vec<_> = collect(source).into_iter().collect();
    ranges.sort_unstable_by_key(|range| range.start);
    let mut edited = String::new();
    let mut expected = Vec::new();
    let mut count = 0;
    let mut cursor = 0;
    for range in ranges {
        let raw = source.get(range.clone())?;
        if raw.starts_with("&#")
            || matches!(raw, "&amp;" | "&apos;" | "&gt;" | "&lt;" | "&nbsp;" | "&quot;")
        {
            continue;
        }
        let Some(displayed) = authored_characters(raw) else { continue };
        edited.push_str(source.get(cursor..range.start)?);
        for character in displayed.chars() {
            let start = edited.len();
            write!(&mut edited, "&#{};", character as u32).ok()?;
            expected.push(start..edited.len());
        }
        cursor = range.end;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    edited.push_str(source.get(cursor..)?);
    // A changed span must still be a live character at the same place in
    // the paragraph, including both halves of a two-scalar expansion.
    let reparsed = collect(&edited);
    expected.iter().all(|range| reparsed.contains(range)).then_some((count, edited))
}

pub(crate) fn entity_character(entity: &str) -> Option<char> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        return char::from_u32(u32::from_str_radix(hex, 16).ok()?);
    }
    if let Some(decimal) = entity.strip_prefix('#') {
        return char::from_u32(decimal.parse().ok()?);
    }
    let mut characters = named_entity(entity)?.chars();
    let first = characters.next()?;
    characters.next().is_none().then_some(first)
}

/// Maps an explicitly authored inline wrapper when its only child is text.
/// A DOM/source check still has to verify that the converter emitted it.
fn passthrough_text(raw: &str, value: &str) -> Option<Visible> {
    let markup = raw.strip_prefix("+++")?.strip_suffix("+++")?;
    if markup != value {
        return None;
    }
    let (open, tail) = markup.strip_prefix('<')?.split_once('>')?;
    if !matches!(
        open,
        "b" | "strong"
            | "i"
            | "em"
            | "code"
            | "mark"
            | "sup"
            | "sub"
            | "span"
            | "u"
            | "s"
            | "cite"
            | "abbr"
            | "small"
            | "samp"
            | "var"
            | "q"
            | "dfn"
            | "kbd"
    ) {
        return None;
    }
    let close = format!("</{open}>");
    let text = tail.strip_suffix(&close)?;
    if text.is_empty() || text.contains(['<', '>', '\n', '\r']) {
        return None;
    }
    let text = text
        .replace("&#43;", "+")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some(Visible::Passthrough {
        tag: open.into(),
        start: format!("+++<{open}>"),
        end: format!("{close}+++"),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraphs(source: &str) -> Paragraphs {
        let document = asciidoc_html5::load(source);
        from_document(&document, &SourceLocations::new(&document, source), source)
    }

    #[test]
    fn maps_formatted_index_text_as_one_source_token() {
        let authored = "Use the ((calibrated *controller* check)) controls.";
        let document = asciidoc_html5::load(authored);
        let block = document
            .descendant_blocks()
            .find_map(|block| match block {
                Block::Simple(paragraph) => Some(paragraph),
                _ => None,
            })
            .unwrap();
        let projection = Paragraph::from_block(block, authored).unwrap();
        let token = projection
            .parts
            .iter()
            .find(|part| part.source.as_deref() == Some("((calibrated *controller* check))"))
            .unwrap();
        assert!(matches!(&token.visible, Visible::Group(parts) if parts.len() == 3));
    }

    #[test]
    fn maps_visible_lines_on_both_sides_of_an_inactive_single_line_condition() {
        let source = "= Guide\r\n:edition:\r\n\r\nBefore *notes*.\r\nifdef::edition[Inside _check_.]\r\nifdef::missing[Keep this hidden.]\r\nAfter the note.\r\n\r\nOutside.\r\n";
        let paragraphs = paragraphs(source);
        let guarded = paragraphs.conditional(4).unwrap();
        assert_eq!(
            guarded.lines,
            [
                ConditionalLine {
                    line: 4,
                    guarded: false
                },
                ConditionalLine {
                    line: 5,
                    guarded: true
                },
                ConditionalLine {
                    line: 7,
                    guarded: false
                },
            ]
        );
        assert_eq!(
            guarded.rendered_source,
            "Before *notes*.\nInside _check_.\nAfter the note."
        );
        assert_eq!(
            conditional_line_source("ifdef::edition[Inside _check_.]", "Inside _review_.", true)
                .as_deref(),
            Some("ifdef::edition[Inside _review_.]")
        );
        assert!(conditional_line_source("ifdef::edition[Inside _check_.]", "", true).is_none());
    }

    #[test]
    fn keeps_equal_expansions_tied_to_distinct_source_tokens() {
        let source =
            ":team: Shared\n:product: Shared\n\nFor {team} and {product} -- also Shared.\n";
        let paragraphs = paragraphs(source);
        let paragraph = paragraphs.get(&4).unwrap();
        let protected = paragraph
            .parts
            .iter()
            .filter_map(|part| part.source.as_deref())
            .collect::<Vec<_>>();

        assert_eq!(protected, ["{team}", "{product}", " -- "]);
    }

    #[test]
    fn records_each_visible_sequence_counter_at_its_authored_position() {
        let map = paragraphs("Read *lot* {counter:lot:4}, then review lot {counter:lot}.  \n");
        let paragraph = map
            .get(&1)
            .expect("the counter owners should stay editable");
        let displayed: Vec<_> = paragraph
            .parts
            .iter()
            .filter_map(|part| {
                let Visible::Text(value) = &part.visible else {
                    return None;
                };
                Some((part.source.as_deref()?, value.as_str()))
            })
            .collect();
        assert_eq!(
            displayed,
            [("{counter:lot:4}", "4"), ("{counter:lot}", "5")]
        );
    }

    #[test]
    fn retains_silent_counter_tokens_before_inside_and_after_prose() {
        let map = paragraphs(
            "{counter2:lot:3}Begin {counter2:lot}work.{counter2:lot}\n\nRead {counter:lot}.\n",
        );
        let hidden = map
            .get(&1)
            .expect("ordinary text stays editable beside counters");
        let sources: Vec<_> = hidden
            .parts
            .iter()
            .filter_map(|part| {
                if matches!(part.visible, Visible::Invisible) {
                    part.source.as_deref()
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            sources,
            ["{counter2:lot:3}", "{counter2:lot}", "{counter2:lot}"]
        );
        let read = map.get(&3).unwrap();
        assert!(
            read.parts
                .iter()
                .any(|part| part.source.as_deref() == Some("{counter:lot}")
                    && matches!(&part.visible, Visible::Text(value) if value == "6"))
        );
    }

    #[test]
    fn pdf_repair_converts_only_active_authored_character_references() {
        let source = concat!(
            "= Artwork legend\n\n",
            "Mark &copy; 2026 on the **right &mdash; label** at 45&deg; using 12&nbsp;mm type.  \n\n",
            "Read &ldquo;adjust&rdquo; and verify &plusmn;2&thinsp;mm.\n\n",
            "Use &fjlig; or &#176; and leave &amp; and &lt; intact.\n\n",
            "----\nKeep &copy; here.\n----\n\n",
            "ifdef::optional[]\nEnabled &copy; here.\nendif::optional[]\n\n",
            "// &copy;\nKeep pass:specialchars[&copy;] intact.\n",
        );
        let expected = source
            .replace("Mark &copy;", "Mark &#169;")
            .replace("&mdash;", "&#8212;")
            .replace("&deg;", "&#176;")
            .replace("&ldquo;", "&#8220;")
            .replace("&rdquo;", "&#8221;")
            .replace("&plusmn;", "&#177;")
            .replace("&thinsp;", "&#8201;")
            .replace("&fjlig;", "&#102;&#106;");
        let mut overrides = crate::preview_variant::Overrides::new();
        let (count, repaired) = pdf_character_repair(source, &overrides).unwrap();
        assert_eq!(count, 8);
        assert_eq!(repaired, expected);
        assert!(pdf_character_repair(&repaired, &overrides).is_none());
        overrides.insert("optional".into(), Some(String::new()));
        assert_eq!(
            pdf_character_repair(&repaired, &overrides),
            Some((1, expected.replace("Enabled &copy;", "Enabled &#169;"))),
        );
    }

    #[test]
    fn two_scalar_html_names_are_never_shortened_to_the_first_character() {
        let mut count = 0;
        for &(name, value) in &html_escape::NAMED_ENTITIES {
            let key = std::str::from_utf8(name).unwrap();
            let expanded = named_entity(key).unwrap();
            assert!(expanded.starts_with(value), "{key}");
            if expanded.chars().count() > 1 {
                assert_eq!(entity_character(key), None);
                count += 1;
            }
        }
        assert_eq!(count, 93);
        assert_eq!(named_entity("fjlig"), Some("fj"));
        assert_eq!(named_entity("NotEqualTilde"), Some("\u{2242}\u{338}"));
        assert_eq!(named_entity("ThickSpace"), Some("\u{205f}\u{200a}"));
    }

    #[test]
    fn named_characters_retain_the_original_entity_and_the_visible_symbol() {
        let map = paragraphs("© &copy; 45&deg; &mdash; 2&nbsp;mm &plusmn;2&thinsp;mm.\n");
        let entities: Vec<_> = map.get(&1).unwrap()
            .parts
            .iter()
            .filter_map(|part| match (&part.visible, &part.source) {
                (Visible::Text(value), Some(source)) => Some((source.as_str(), value.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            entities,
            [
                ("&copy;", "©"),
                ("&deg;", "°"),
                ("&mdash;", "—"),
                ("&nbsp;", "\u{a0}"),
                ("&plusmn;", "±"),
                ("&thinsp;", "\u{2009}"),
            ]
        );
        assert_eq!(entity_character("NOTanHTMLentity"), None);
    }

    #[test]
    fn projects_literal_text_and_builtin_symbols_in_one_paragraph() {
        let literal = crate::inline_authoring::InlineKind::LiteralText
            .build("*x* < & ] {missing}", "", "")
            .unwrap();
        let source = format!("Read {} and 20{{deg}}C.\n", literal.source);
        let map = paragraphs(&source);
        let paragraph = map.get(&1).unwrap_or_else(|| {
            let document = asciidoc_html5::load(&source);
            let Block::Simple(block) = document.descendant_blocks().next().unwrap() else {
                panic!("expected a paragraph");
            };
            panic!(
                "text and special character need a paragraph projection: {:?}",
                block.content().inlines()
            );
        });
        let sources: Vec<_> = paragraph
            .parts
            .iter()
            .filter_map(|part| part.source.as_deref())
            .collect();
        assert_eq!(sources, [literal.source.as_str(), "{deg}"]);
    }

    #[test]
    fn projects_an_authored_apostrophe_inside_bold_list_text() {
        let map = paragraphs("* *Things we'll do*\n* Other item\n");
        let paragraph = map
            .get(&1)
            .expect("first item has a parser-owned paragraph");
        let Visible::Element {
            parts: Some(parts), ..
        } = &paragraph.parts[0].visible
        else {
            panic!("the bold text needs its own inline projection");
        };
        let protected = parts
            .iter()
            .filter_map(|part| part.source.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(protected, ["'"]);
        assert!(
            parts
                .iter()
                .any(|part| matches!(&part.visible, Visible::Text(text) if text == "ll do"))
        );
    }

    #[test]
    fn records_authored_nonbreaking_spaces_and_doubled_delimiters() {
        let source = "Keep **bold**\u{a0}text with ``code``.\n";
        let paragraphs = paragraphs(source);
        let parts = &paragraphs.get(&1).unwrap().parts;

        assert!(
            parts
                .iter()
                .any(|part| part.source.as_deref() == Some("\u{a0}"))
        );
        let delimiters = parts
            .iter()
            .filter_map(|part| match part.visible {
                Visible::Element { delimiter, .. } => delimiter,
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(delimiters, ["**", "``"]);
    }

    #[test]
    fn padded_paragraph_recovers_the_field_in_effect_before_a_later_redefinition() {
        let source = concat!(
            "= Readings\n:instrument: Bench gauge\n\n",
            "[subs=\"normal,-replacements\"]\n",
            "Read the **primary {instrument} dial** (C)  \t\n",
            "before recording the _pressure_. +\n",
            "Enter the value in the log.\n\n",
            ":instrument: Test valve\n\nCheck the {instrument}.\n"
        );
        let map = paragraphs(source);
        let plan = map.get(&4).expect("padded paragraph");
        let Visible::Element { parts: Some(inner), .. } = &plan.parts[1].visible else {
            panic!("expected bold content with separate field and word spans");
        };
        assert!(inner.iter().any(|part| matches!(
            &part.visible, Visible::Text(value)
                if value == "Bench gauge" && part.source.as_deref() == Some("{instrument}")
        )));
        assert!(plan.parts.iter().any(|part| matches!(
            &part.visible, Visible::Text(text) if text.contains("before recording")
                && part.source.is_none()
        )));
    }

    #[test]
    fn groups_a_substituted_phrase_inside_style_as_one_authored_reference() {
        let source = ":label: Valve {two-colons} 12{nbsp}mm (C) & gate\n\n\
                      [subs=\"normal,-replacements\"]\nRead **before {label} after**.\n\n\
                      Read **before {label} after** again.\n";
        let map = paragraphs(source);
        assert_eq!(map.range(3), Some(LineRange::single(4)));
        for (line, value) in [
            (3, "Valve :: 12\u{a0}mm (C) & gate"),
            (6, "Valve :: 12\u{a0}mm © & gate"),
        ] {
            let paragraph = map.get(&line).expect("source-mapped paragraph");
            let Visible::Element {
                selector: "strong",
                delimiter: Some("**"),
                parts: Some(parts),
                ..
            } = &paragraph.parts[1].visible
            else {
                panic!("expected independently mapped content inside bold");
            };
            assert_eq!(parts.len(), 3);
            assert!(
                matches!(&parts[0], Part { visible: Visible::Text(text), source: None }
                if text == "before ")
            );
            assert!(
                matches!(&parts[1], Part { visible: Visible::Text(text), source: Some(source) }
                if text == value && source == "{label}")
            );
            assert!(
                matches!(&parts[2], Part { visible: Visible::Text(text), source: None }
                if text == " after")
            );
        }
    }

    #[test]
    fn projects_an_attributed_phrase_with_its_original_delimiters() {
        let source = "Check [.part.inspection-note]##the *valve*## now.\n";
        let map = paragraphs(source);
        assert!(map.get(&1).unwrap().parts.iter().any(|part| matches!(
            &part.visible,
            Visible::Element { selector: "span", delimiter: Some("##"), parts: Some(_), style_prefix: Some(prefix) }
                if prefix == "[.part.inspection-note]"
        )));
    }

    #[test]
    fn projects_a_legacy_positional_role_as_editable_attributed_text() {
        let map = paragraphs("Read [component]#GAUGE# before continuing.\n");
        assert!(map.get(&1).unwrap().parts.iter().any(|part| matches!(
            &part.visible,
            Visible::Element { selector: "span", delimiter: Some("#"), parts: Some(_), style_prefix: Some(prefix) }
                if prefix == "[component]"
        )));
    }

    #[test]
    fn projects_unconstrained_marks_inside_an_ordinary_link_label() {
        let source =
            "Read link:guide.html[insi__de__ *deep*] and https://example.invalid[re**view**].\n";
        let map = paragraphs(source);
        let parts = &map.get(&1).unwrap().parts;
        let labels: Vec<_> = parts
            .iter()
            .filter_map(|part| match &part.visible {
                Visible::Element {
                    selector: "a",
                    parts: Some(parts),
                    ..
                } => Some(parts),
                _ => None,
            })
            .collect();
        assert_eq!(labels.len(), 2);
        assert!(labels[0].iter().any(|part| matches!(
            &part.visible,
            Visible::Element {
                selector: "em",
                delimiter: Some("__"),
                ..
            }
        )));
        assert!(labels[1].iter().any(|part| matches!(
            &part.visible,
            Visible::Element {
                selector: "strong",
                delimiter: Some("**"),
                ..
            }
        )));
    }

    #[test]
    fn projects_inline_equations_as_independent_tokens_with_real_html_text() {
        let source =
            ":stem: latexmath\n\nMeasure *length* at asciimath:[a < b] and stem:[\\frac{a}{b}].\n";
        let map = paragraphs(source);
        let parts = &map.get(&3).unwrap().parts;
        let formulas = parts
            .iter()
            .filter_map(|part| match (&part.visible, &part.source) {
                (Visible::Text(text), Some(source)) => Some((text.as_str(), source.as_str())),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            formulas,
            [
                (r"\$a < b\$", "asciimath:[a < b]"),
                (r"\(\frac{a}{b}\)", r"stem:[\frac{a}{b}]")
            ]
        );
    }

    #[test]
    fn projects_named_link_labels_and_preserves_computed_labels() {
        let source = ":label: Computed\n\nSee link:guide.html[_inside_ *deep*,role=reference, window=_blank, title=\"Service handbook\"].\n\nVisit https://example.invalid[\"*first*, _second_\", role=nav].\n\nSee link:guide.html[{label},role=reference] or <<guide,insi__de__>>.\n";
        let map = paragraphs(source);
        let labels: Vec<_> = [3, 5]
            .into_iter()
            .flat_map(|line| &map.get(&line).unwrap().parts)
            .filter_map(|part| match &part.visible {
                Visible::SourceLink {
                    prefix,
                    label,
                    suffix,
                    parts,
                } => Some((
                    prefix.as_str(),
                    label.as_str(),
                    suffix.as_str(),
                    parts.len(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                (
                    "link:guide.html[",
                    "_inside_ *deep*",
                    ",role=reference, window=_blank, title=\"Service handbook\"]",
                    3
                ),
                (
                    "https://example.invalid[\"",
                    "*first*, _second_",
                    "\", role=nav]",
                    3
                ),
            ]
        );
        let computed = &map.get(&7).unwrap().parts[1];
        assert!(matches!(
            &computed.visible,
            Visible::SourceLink { label, parts, .. }
                if label == "{label}"
                    && parts.len() == 1
                    && parts[0].source.as_deref() == Some("{label}")
                    && matches!(&parts[0].visible, Visible::Text(value) if value == "Computed")
        ));
        let protected: Vec<_> = map
            .get(&7)
            .unwrap()
            .parts
            .iter()
            .filter_map(|part| match part.visible {
                Visible::Element {
                    selector: "a",
                    parts: None,
                    ..
                } => part.source.as_deref(),
                _ => None,
            })
            .collect();
        assert_eq!(protected, ["<<guide,insi__de__>>"]);
    }

    #[test]
    fn a_computed_link_label_keeps_the_live_field_and_exposes_only_its_literal_words() {
        let source = ":series: Series 4\n\nSee link:guide.html[Read {series} handbook,role=nav].\n";
        let map = paragraphs(source);
        let Visible::SourceLink { parts, .. } = &map.get(&3).unwrap().parts[1].visible else {
            panic!("expected a projected label");
        };
        assert_eq!(parts.len(), 3);
        assert!(matches!(&parts[0].visible, Visible::Text(text) if text == "Read "));
        assert_eq!(parts[0].source, None);
        assert_eq!(parts[1].source.as_deref(), Some("{series}"));
        assert!(matches!(&parts[1].visible, Visible::Text(text) if text == "Series 4"));
        assert!(matches!(&parts[2].visible, Visible::Text(text) if text == " handbook"));
        assert_eq!(parts[2].source, None);
        assert!(Part::label_fields("{series} {version}", "Series 4 Revision 3", None).is_none());
    }

    #[test]
    fn computed_label_boundaries_are_unique_even_with_equal_values() {
        let source = ":primary: Series 4\n:alternate: Series 4\n\nRead link:guide.html[Compare {primary} with {alternate} today,role=nav] first.\n";
        let map = paragraphs(source);
        let Visible::SourceLink { parts, .. } = &map.get(&4).unwrap().parts[1].visible else {
            panic!("expected an editable computed label");
        };
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[1].source.as_deref(), Some("{primary}"));
        assert_eq!(parts[2].source, None);
        assert!(matches!(&parts[2].visible, Visible::Text(value) if value == " with "));
        assert_eq!(parts[3].source.as_deref(), Some("{alternate}"));

        let document = asciidoc_html5::load("Series 1 with Series 2 with Series 3");
        let Block::Simple(block) = document.descendant_blocks().next().unwrap() else {
            panic!("expected paragraph text");
        };
        for ambiguous in ["{a} with {b}", "{a}{b}", "{a} {b}"] {
            assert!(Part::computed_label(ambiguous, block.content().inlines().iter(), &HashMap::new()).is_none());
        }
    }

    #[test]
    fn adjacent_label_fields_keep_local_values_and_reject_mismatched_declarations() {
        let source = concat!(
            ":model: LX\n:revision: 4\n\n",
            "Read link:guide.html[See {model}{revision} or {model} {revision} today,role=nav].\n\n",
            ":revision: 8\n\n",
            "Read link:guide.html[See {model}{revision} or {model} {revision} today,role=nav].\n",
        );
        let map = paragraphs(source);
        for (line, revision) in [(4, "4"), (8, "8")] {
            let Visible::SourceLink { parts, .. } = &map.get(&line).unwrap().parts[1].visible else {
                panic!("expected an editable computed label at line {line}");
            };
            let fields: Vec<_> = parts.iter().filter_map(|part| {
                let Visible::Text(value) = &part.visible else { return None };
                Some((part.source.as_deref()?, value.as_str()))
            }).collect();
            assert_eq!(fields, [
                ("{model}", "LX"), ("{revision}", revision),
                ("{model}", "LX"), ("{revision}", revision),
            ]);
        }
        let model = InterpretedValue::Value("LX".into());
        let revision = InterpretedValue::Value("4".into());
        let values = HashMap::from([("model".into(), &model), ("revision".into(), &revision)]);
        assert!(Part::label_fields("{model}{revision}", "LX8", Some(&values)).is_none());
    }

    #[test]
    fn leaves_passthrough_without_a_proven_mapping() {
        let source = "Read +++<b><i>this</i></b>+++ and continue.\n";
        assert!(paragraphs(source).get(&1).is_none());
    }

    #[test]
    fn maps_passthrough_wrappers_with_a_single_text_child() {
        let source = "Read +++<b>this</b>+++ and continue.\n";
        let map = paragraphs(source);
        assert!(map.get(&1).unwrap().parts.iter().any(|part| matches!(
            &part.visible, Visible::Passthrough { tag, text, .. } if tag == "b" && text == "this"
        )));
    }

    #[test]
    fn maps_entities_written_by_the_passthrough_serializer_on_reopen() {
        let source = "Read +++<mark>east &amp; west &lt;6 &#43;&#43;&#43;</mark>+++ now.\n";
        let map = paragraphs(source);
        assert!(map.get(&1).unwrap().parts.iter().any(|part| matches!(
            &part.visible, Visible::Passthrough { text, .. } if text == "east & west <6 +++"
        )));
    }

    #[test]
    fn paragraph_ranges_omit_titles_and_preprocessor_directives() {
        let source =
            ":winter:\n\nifdef::winter[]\n.Ramp access\nUse the sheltered ramp.\nendif::[]\n";
        assert_eq!(
            paragraphs(source).range(4),
            Some(LineRange { start: 5, end: 5 })
        );
    }

    #[test]
    fn paragraph_ranges_leave_adjacent_comments_outside_the_edit() {
        let source = "= Manual\n\n// tag::procedure[]\nUse the *spare key*.\n// end::procedure[]\n// Editor note\n\nOther body.\n/// Visible text.\n";
        let map = paragraphs(source);
        assert_eq!(map.range(3), Some(LineRange::single(4)));
        assert_eq!(map.range(8), Some(LineRange { start: 8, end: 9 }));
    }

    #[test]
    fn maps_paragraph_and_document_hardbreaks_without_inventing_plus_markers() {
        let body = "First +\nSecond\n*Third*";
        for header in ["[%hardbreaks]\n", ":hardbreaks-option:\n\n"] {
            let source = format!("{header}{body}");
            let map = paragraphs(&source);
            let line = if header.starts_with('[') { 1 } else { 3 };
            let parts = &map.get(&line).unwrap().parts;
            let breaks = parts
                .iter()
                .filter_map(|part| match &part.visible {
                    Visible::LineBreak(token) => Some(token.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(breaks, [" +\n", "\n"]);
            let html = asciidoc_html5::convert_with(
                &source,
                &asciidoc_html5::Options::new().embedded(true),
            );
            assert!(html.contains("First<br>\nSecond<br>\n<strong>Third</strong>"));
        }
    }

    #[test]
    fn projects_an_explicit_terminal_hard_break_without_a_newline() {
        let map = paragraphs("A terminal break +");
        let parts = &map.get(&1).unwrap().parts;
        assert!(matches!(
            &parts.last().unwrap().visible,
            Visible::LineBreak(token) if token == " +"
        ));
    }

    #[test]
    fn does_not_make_a_contiguous_edit_across_hidden_source() {
        let source = "First line.\nifdef::missing[]\nHidden line.\nendif::[]\nLast line.\n";
        assert!(paragraphs(source).range(1).is_none());
    }

    #[test]
    fn maps_nested_table_paragraphs_to_the_document_source() {
        let source = "[cols=\"1,1\"]\n|===\n|Procedure\na|\nUse the *spare key*.\n\nRecord the time.\n|===\n";
        let paragraphs = paragraphs(source);
        assert_eq!(paragraphs.range(5), Some(LineRange::single(5)));
        assert_eq!(paragraphs.range(7), Some(LineRange::single(7)));
    }
}
