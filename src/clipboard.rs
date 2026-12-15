//! Turns clipboard HTML into the editor's supported document constructs.
//! The browser parses into a template's inert document and no clipboard node
//! is inserted into the editor. Outputs are rebuilt from text and allowlists.

use std::{collections::BTreeMap, rc::Rc};

use asciidoc_parser::{
    HasSpan,
    blocks::{
        Block as AsciiDocBlock, ColumnStyle, FindBlocks, IsBlock, SectionType, SimpleBlockStyle,
        TableRow,
    },
    inlines::{InlineNode, UiKind},
    warnings::WarningType,
};
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlTemplateElement, Node};

use crate::inline::{self, Inline};
use crate::inline_authoring::{self, InlineKind};
use crate::link_edit::{LinkBehavior, write_projected_label};
use crate::media_properties::{self, MediaKind, MediaProperties};
use crate::source::{self, ImageLayout, LineRange, image_with_layout};

#[derive(Default)]
pub struct Paste {
    blocks: Vec<Block>,
}

enum Block {
    Paragraph(Line),
    Heading {
        rank: u8,
        line: Line,
    },
    Table(String),
    Quote(Vec<Block>),
    Open(Box<Block>),
    Listing(String),
    Figure(String),
    Media(String),
    ThematicBreak,
    DescriptionList(Vec<DescriptionEntry>),
    List {
        ordered: bool,
        metadata: String,
        items: Vec<Vec<Block>>,
    },
}

struct DescriptionEntry {
    terms: Vec<String>,
    definition: Vec<Block>,
}

const DESCRIPTION_MARKERS: [&str; 4] = ["::", ":::", "::::", ";;"];

type Line = Vec<Piece>;

enum Piece {
    Text { text: String, style: Style },
    Break,
}

#[derive(Clone, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    code: bool,
    underline: bool,
    strike: bool,
    sub: bool,
    sup: bool,
    highlight: bool,
    link: Option<String>,
    link_options: Option<Rc<LinkOptions>>,
    // Distinguish adjacent anchors even when both point to the same URL.
    anchor: usize,
}

#[derive(PartialEq)]
struct LinkOptions {
    suffix: String,
    html: String,
}

impl LinkOptions {
    /// Validate options once for the whole anchor. Rebuild both representations
    /// from explicit fields. Never import attributes from a clipboard node.
    fn new(href: &str, window: String, tooltip: String, rel: &str) -> Option<Self> {
        let has = |name| rel.split_ascii_whitespace().any(|word| word.eq_ignore_ascii_case(name));
        let behavior = LinkBehavior {
            window,
            tooltip,
            noopener: has("noopener"),
            nofollow: has("nofollow"),
        };
        if behavior == LinkBehavior::default() {
            return None;
        }
        // Use the writer's Link form validation and retain its exact option
        // suffix. The actual label may span several differently styled runs.
        let link = behavior.new_link(href, "Label", None)?;
        let prefix = format!("link:{href}[");
        let suffix = link.source.strip_prefix(&prefix)?.strip_prefix("Label")?;
        let mut html = String::new();
        let rel = match (behavior.noopener, behavior.nofollow) {
            (true, true) => "noopener nofollow",
            (true, false) => "noopener",
            (false, true) => "nofollow",
            (false, false) => "",
        };
        for (name, value) in [
            ("target", behavior.window.as_str()),
            ("title", behavior.tooltip.as_str()),
            ("rel", rel),
            (inline::LINK_LABEL_PREFIX, prefix.as_str()),
            (inline::LINK_LABEL_SUFFIX, suffix),
        ] {
            if !value.is_empty() {
                html.push_str(&format!(" {name}=\"{}\"", escape_html(value)));
            }
        }
        html.push_str(&format!(" {}=\"\"", inline::LINK_LABEL_SOURCE));
        Some(Self { suffix: suffix.into(), html })
    }
}

impl Paste {
    /// Inline content is safe to insert into the currently selected text.
    pub fn inline_html(&self) -> Option<String> {
        let [Block::Paragraph(line)] = self.blocks.as_slice() else {
            return None;
        };
        Some(html_line(line))
    }

    /// A structural fragment for insertion between writable source blocks.
    pub fn block_source(&self) -> String {
        block_source(&self.blocks)
    }

    pub(crate) fn table_source(&self) -> Option<&str> {
        let [Block::Table(source)] = self.blocks.as_slice() else {
            return None;
        };
        Some(source)
    }

    /// An HTML figure can carry information missing from a companion file.
    pub fn has_figure(&self) -> bool {
        self.blocks
            .iter()
            .any(|block| matches!(block, Block::Figure(_)))
    }

    pub(crate) fn has_headings(&self) -> bool {
        self.blocks
            .iter()
            .any(|block| matches!(block, Block::Heading { .. }))
    }

    pub(crate) fn heading_fragment(
        &self,
        source: &str,
        start: usize,
        end: Option<usize>,
    ) -> Option<HeadingPaste> {
        let before = section_layout(source)?;
        let target = end.map_or(HeadingPasteTarget::Insert(start), |end| {
            HeadingPasteTarget::Replace(LineRange { start, end })
        });
        let owner = if let HeadingPasteTarget::Replace(paragraph) = target {
            let target = before.get(&paragraph.start)?;
            if target.paragraph != Some(paragraph) {
                return None;
            }
            target.owner
        } else if let Some((_, previous)) = before.range(..start).next_back() {
            let previous_paragraph = previous.paragraph?;
            if start != previous_paragraph.end + 2
                || source
                    .lines()
                    .nth(previous_paragraph.end)
                    .is_some_and(|line| !line.trim().is_empty())
            {
                return None;
            }
            previous.owner
        } else {
            // The first typing position is a temporary paragraph with no
            // authored body. A real section starts after the existing header.
            if !before.is_empty() || start != source::end_line(source) {
                return None;
            }
            None
        };
        let base = owner
            .and_then(|owner| before.get(&owner)?.heading)
            .map_or(1, |(level, _)| level + 1);
        if !has_fixed_section_boundaries(
            source,
            &before,
            owner,
            end.unwrap_or_else(|| start.saturating_sub(1)),
            base,
        ) {
            return None;
        }
        let mut hierarchy = Vec::new();
        let mut levels = Vec::new();
        for block in &self.blocks {
            let Block::Heading { rank, .. } = block else {
                continue;
            };
            while hierarchy.last().is_some_and(|parent| parent >= rank) {
                hierarchy.pop();
            }
            let level = base + hierarchy.len();
            if level > 5 {
                return None;
            }
            levels.push(level);
            hierarchy.push(*rank);
        }
        if levels.is_empty() {
            return None;
        }
        let fragment = block_source_at_levels(&self.blocks, levels.iter().copied());
        Some(HeadingPaste {
            fragment,
            before,
            owner,
            target,
            levels,
        })
    }
}

pub(crate) struct HeadingPaste {
    pub(crate) fragment: String,
    before: BTreeMap<usize, SectionLayout>,
    owner: Option<usize>,
    target: HeadingPasteTarget,
    levels: Vec<usize>,
}

#[derive(Clone, Copy)]
enum HeadingPasteTarget {
    Replace(LineRange),
    Insert(usize),
}

struct SectionLayout {
    owner: Option<usize>,
    heading: Option<(usize, SectionType)>,
    id: Option<String>,
    paragraph: Option<LineRange>,
}

fn pending_boundary(source: &str, line: usize) -> usize {
    source
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum()
}

pub(crate) fn insert_pending_blocks(source: &str, line: usize, fragment: &str) -> String {
    let mut next = source::insert_block(source, line, fragment);
    // At an interior boundary, retain the final terminator of the untouched
    // suffix. The general insertion helper already handles the empty draft
    // and append locations.
    if pending_boundary(source, line) < source.len() && source.ends_with("\n\n") {
        next.push('\n');
    }
    next
}

fn has_fixed_section_boundaries(
    source: &str,
    outline: &BTreeMap<usize, SectionLayout>,
    owner: Option<usize>,
    after: usize,
    level: usize,
) -> bool {
    let first = std::iter::successors(owner, |line| outline.get(line)?.owner)
        .last()
        .unwrap_or(0);
    let closing = outline
        .range((after + 1)..)
        .find(|(_, block)| {
            matches!(block.heading, Some((depth, style)) if depth <= level && style != SectionType::Discrete)
        })
        .map_or(usize::MAX, |(&line, _)| line);

    // The parsed outline represents only one variant. An intervening directive
    // can change the target's ancestors or supply following content that an
    // inserted heading would claim. Keep the paste as formatted paragraphs
    // unless the local outline is known independently of such directives.
    !source.lines().take(closing - 1).skip(first).any(|line| {
        line.trim_end_matches([' ', '\t'])
            .split_once("::")
            .is_some_and(|(keyword, arguments)| {
                matches!(keyword, "ifdef" | "ifndef" | "ifeval" | "endif" | "include")
                    && arguments
                        .strip_suffix(']')
                        .is_some_and(|body| body.contains('['))
            })
    })
}

impl HeadingPaste {
    pub(crate) fn preserves_structure(&self, original: &str, next: &str, first: usize) -> bool {
        let last = first + self.fragment.lines().count() - 1;
        let (replaced, old_boundary, new_boundary) = match self.target {
            HeadingPasteTarget::Replace(target) => {
                if !next
                    .split_inclusive('\n')
                    .skip(last)
                    .eq(original.split_inclusive('\n').skip(target.end))
                {
                    return false;
                }
                // A heading can follow an intact paragraph or replace it.
                // Splitting the remainder into a section changes its owner.
                let keeps_paragraph = first != target.start;
                if keeps_paragraph
                    && (first < target.start + 2
                        || source::text_of(
                            next,
                            LineRange {
                                start: target.start,
                                end: first - 2,
                            },
                        ) != source::text_of(original, target))
                {
                    return false;
                }
                ((!keeps_paragraph).then_some(target.start), target.end, last)
            }
            HeadingPasteTarget::Insert(line) => {
                let (prefix, suffix) = original.split_at(pending_boundary(original, line));
                if first != line
                    || next != insert_pending_blocks(original, line, &self.fragment)
                    || !next.starts_with(prefix)
                    || !next.ends_with(suffix)
                {
                    return false;
                }
                let old_boundary = line - 1;
                let added = next.lines().count() - original.lines().count();
                (None, old_boundary, old_boundary + added)
            }
        };
        let Some(after) = section_layout(next) else {
            return false;
        };
        let translate = |line: usize| {
            if line > old_boundary {
                new_boundary + (line - old_boundary)
            } else {
                line
            }
        };
        for (&line, earlier) in &self.before {
            if Some(line) != replaced
                && after.get(&translate(line)).is_none_or(|current| {
                    current.owner != earlier.owner.map(translate)
                        || current.heading != earlier.heading
                        || current.id != earlier.id
                })
            {
                return false;
            }
        }
        let mut inserted = after
            .range(first..=last)
            .filter_map(|(&line, block)| block.heading.map(|heading| (line, block.owner, heading)));
        let mut hierarchy = Vec::<(usize, usize)>::new();
        for &level in &self.levels {
            let Some((line, parent, (actual, style))) = inserted.next() else {
                return false;
            };
            while hierarchy
                .last()
                .is_some_and(|(previous, _)| *previous >= level)
            {
                hierarchy.pop();
            }
            if actual != level
                || style == SectionType::Discrete
                || parent != hierarchy.last().map(|(_, line)| *line).or(self.owner)
            {
                return false;
            }
            hierarchy.push((level, line));
        }
        inserted.next().is_none()
    }
}

fn section_layout(source: &str) -> Option<BTreeMap<usize, SectionLayout>> {
    fn collect<'a>(
        children: impl Iterator<Item = &'a AsciiDocBlock<'a>>,
        locations: &crate::render::SourceLocations<'_>,
        owner: Option<usize>,
        outline: &mut BTreeMap<usize, SectionLayout>,
    ) -> Option<()> {
        for block in children {
            let (line, heading, paragraph) = match block {
                AsciiDocBlock::Preamble(_) => {
                    collect(block.child_blocks(), locations, owner, outline)?;
                    continue;
                }
                AsciiDocBlock::Section(section) => (
                    locations.line(section.section_title_source().line())?,
                    Some((section.level(), section.section_type())),
                    None,
                ),
                AsciiDocBlock::Simple(simple)
                    if simple.style() == SimpleBlockStyle::Paragraph
                        && simple.attrlist().is_none()
                        && simple.title().is_none()
                        && simple.id().is_none() =>
                {
                    let range = locations.range(simple.content().original())?;
                    (range.start, None, Some(range))
                }
                _ => (locations.line(block.span().line())?, None, None),
            };
            if outline
                .insert(
                    line,
                    SectionLayout {
                        owner,
                        heading,
                        id: block.id().map(str::to_owned),
                        paragraph,
                    },
                )
                .is_some()
            {
                return None;
            }
            if matches!(heading, Some((_, style)) if style != SectionType::Discrete) {
                collect(block.child_blocks(), locations, Some(line), outline)?;
            }
        }
        Some(())
    }

    let (document, _) =
        crate::section_styles::load_with_options(source, crate::render::preview_options());
    if document.warnings().any(|warning| {
        matches!(
            warning.warning,
            WarningType::Level0SectionHeadingNotSupported
                | WarningType::SectionHeadingLevelSkipped(..)
                | WarningType::SectionHeadingLevelExceedsMaximum(..)
                | WarningType::SectionHeadingLevelOutOfRange(..)
        )
    }) {
        return None;
    }
    let locations = crate::render::SourceLocations::new(&document, source);
    let mut outline = BTreeMap::new();
    collect(document.child_blocks(), &locations, None, &mut outline)?;
    Some(outline)
}

/// Parses without activating pasted images, frames, styles, or custom markup.
pub fn formatted(document: &Document, html: &str) -> Option<Paste> {
    if html.trim().is_empty() {
        return None;
    }
    let template: HtmlTemplateElement = document.create_element("template").ok()?.unchecked_into();
    template.set_inner_html(html);
    let mut builder = Builder {
        retain_headings: true,
        ..Builder::default()
    };
    builder.children(template.content().as_ref(), &Style::default());
    builder.finish_line();
    (!builder.requires_plain_text
        && !builder.blocks.is_empty()
        && supports_description_depth(&builder.blocks, 0))
    .then_some(Paste {
        blocks: builder.blocks,
    })
}

pub(crate) struct NativeInlineRun {
    pub(crate) source: String,
    atoms: Vec<NativeInlineAtom>,
}

struct NativeInlineAtom {
    bytes: std::ops::Range<usize>,
    kind: NativeInlineKind,
}

enum NativeInlineKind {
    Image,
    Icon,
    FootnoteReference(String),
    Ui(InlineKind),
    AttributeReference(String),
    Symbol(&'static str),
    Character(String),
    Literal(String),
}

impl NativeInlineRun {
    pub(crate) fn matches_selection(&self, tokens: &[Element]) -> bool {
        self.atoms.len() == tokens.len()
            && self.atoms.iter().zip(tokens).all(|(atom, element)| {
                element.get_attribute(inline::PROTECTED_SOURCE).as_deref()
                    == Some(&self.source[atom.bytes.clone()])
            })
    }

    pub(crate) fn single_image(&self) -> Option<&str> {
        let [atom] = self.atoms.as_slice() else {
            return None;
        };
        let source = &self.source[atom.bytes.clone()];
        (matches!(atom.kind, NativeInlineKind::Image) && self.source.trim() == source)
            .then_some(source)
    }

    pub(crate) fn unavailable_message(&self) -> &'static str {
        let [atom] = self.atoms.as_slice() else {
            return "Some copied items are unavailable here. Choose a paragraph where the fields, controls and notes are available.";
        };
        match atom.kind {
            NativeInlineKind::Image => "Choose a writable paragraph position to paste this image.",
            NativeInlineKind::Icon => "Choose a writable paragraph position to paste this icon.",
            NativeInlineKind::FootnoteReference(_) => {
                "Paste this footnote reference after its shared note."
            }
            NativeInlineKind::Ui(_) => {
                "Paste this control into a paragraph with keyboard and menu formatting enabled."
            }
            NativeInlineKind::AttributeReference(_) => {
                "Paste this attribute reference where the value is defined and text processing applies it."
            }
            NativeInlineKind::Symbol(_) | NativeInlineKind::Character(_) => {
                "Choose a paragraph that displays this special character."
            }
            NativeInlineKind::Literal(_) => {
                "Choose a paragraph that preserves the literal text."
            }
        }
    }

    pub(crate) fn resolves_at(&self, nodes: &[InlineNode<'_>], position: usize) -> bool {
        let mut next = 0;
        self.check_nodes(nodes, position, true, &mut next) && next == self.atoms.len()
    }

    // Validate the detached fragment and the edited paragraph in source order.
    // During the first pass only plain text, ordinary marks and the exact
    // requested objects are allowed. The destination can contain other
    // content but every object must resolve at its own byte offset there.
    fn check_nodes(
        &self,
        nodes: &[InlineNode<'_>],
        start: usize,
        destination: bool,
        next: &mut usize,
    ) -> bool {
        // A character such as a degree sign can consist of multiple leaves
        // sharing the same span. Require the exact character in both the
        // detached fragment and the destination, including invisible spaces.
        let mut nodes = nodes.iter().peekable();
        while let Some(node) = nodes.next() {
            if let Some(atom) = self.atoms.get(*next)
                && matches!(
                    atom.kind,
                    NativeInlineKind::Symbol(_)
                        | NativeInlineKind::Character(_)
                        | NativeInlineKind::AttributeReference(_)
                )
                && node.span().byte_offset() == start + atom.bytes.start
                && node.span().data() == &self.source[atom.bytes.clone()]
            {
                let same_span = |other: &&InlineNode<'_>| {
                    other.span().byte_offset() == node.span().byte_offset()
                        && other.span().data() == node.span().data()
                };
                let leaves = std::iter::once(node)
                    .chain(std::iter::from_fn(|| nodes.next_if(same_span)));
                let Some(displayed) = crate::prose::substituted_text(leaves) else {
                    return false;
                };
                let resolved = match &atom.kind {
                    NativeInlineKind::Symbol(expected) => displayed == *expected,
                    NativeInlineKind::Character(expected) => displayed == *expected,
                    NativeInlineKind::AttributeReference(_) => displayed != node.span().data(),
                    _ => false,
                };
                if !resolved {
                    return false;
                }
                *next += 1;
                continue;
            }
            if let Some(atom) = self.atoms.get(*next)
                && atom.kind.matches(
                    node,
                    &self.source[atom.bytes.clone()],
                    start + atom.bytes.start,
                    destination,
                )
            {
                *next += 1;
                continue;
            }
            match node {
                InlineNode::Text { .. } | InlineNode::CharRef { .. } => {}
                InlineNode::Styled(styled)
                    if destination
                        || (styled.passthrough.is_none()
                            && styled.id.is_none()
                            && styled.roles.is_empty()) =>
                {
                    if !self.check_nodes(&styled.children, start, destination, next) {
                        return false;
                    }
                }
                _ if !destination => return false,
                _ => {}
            }
        }
        true
    }
}

impl NativeInlineKind {
    fn matches(&self, node: &InlineNode<'_>, source: &str, position: usize, resolve: bool) -> bool {
        match (self, node) {
            (Self::Image | Self::Icon, InlineNode::Image(image)) => {
                image.is_icon == matches!(self, Self::Icon)
                    && image.span().data() == source
                    && image.span().byte_offset() == position
            }
            (Self::FootnoteReference(id), InlineNode::Footnote(note)) => {
                note.is_reference
                    && note.id.as_deref() == Some(id.as_str())
                    && (!resolve || note.number.is_some())
                    && note.span().data() == source
                    && note.span().byte_offset() == position
            }
            (Self::Ui(kind), InlineNode::Ui(ui)) => {
                matches!(
                    (kind, &ui.kind),
                    (InlineKind::Keyboard, UiKind::Keyboard(_))
                        | (InlineKind::Button, UiKind::Button(_))
                        | (InlineKind::Menu, UiKind::Menu { .. })
                ) && ui.span().data() == source
                    && ui.span().byte_offset() == position
            }
            (Self::Literal(expected), InlineNode::Raw { value, form, origin, location }) => {
                location.data() == source
                    && location.byte_offset() == position
                    && inline_authoring::literal_passthrough_display(source, value, *form, origin)
                        .as_deref() == Some(expected.as_str())
            }
            _ => false,
        }
    }
}

/// A selection of complete source-backed inlines and optional plain or
/// marked text. Reconstruct from inert HTML and validate again on paste.
pub(crate) fn pasted_native_inline(document: &Document, html: &str) -> Option<NativeInlineRun> {
    if html.trim().is_empty() {
        return None;
    }
    let template: HtmlTemplateElement = document.create_element("template").ok()?.unchecked_into();
    template.set_inner_html(html);
    selected_native_inline(template.content().as_ref())
}

pub(crate) fn selected_native_inline(fragment: &Node) -> Option<NativeInlineRun> {
    let mut tokens = Vec::new();
    native_inline_run_nodes(fragment, &mut tokens)?;
    if tokens.is_empty() {
        return None;
    }
    let source = inline::to_asciidoc(&inline::from_node(fragment));
    validate_native_run(source, tokens)
}

fn validate_native_run(
    source: String,
    tokens: Vec<(String, NativeInlineKind)>,
) -> Option<NativeInlineRun> {
    if source.contains(['\n', '\r']) {
        return None;
    }
    let mut options = crate::render::preview_options();
    let mut atoms = Vec::with_capacity(tokens.len());
    let mut cursor = 0;
    for (spelling, kind) in tokens {
        let start = cursor + source[cursor..].find(&spelling)?;
        cursor = start + spelling.len();
        options = match &kind {
            NativeInlineKind::Ui(_) => options.set_default("experimental"),
            NativeInlineKind::AttributeReference(name) => {
                options.attribute(name, "Reference value")
            }
            _ => options,
        };
        atoms.push(NativeInlineAtom {
            bytes: start..cursor,
            kind,
        });
    }
    let wrapped = format!("Before {source} after.");
    let parsed = asciidoc_html5::load_with(&wrapped, &options);
    let mut blocks = parsed.descendant_blocks();
    let AsciiDocBlock::Simple(paragraph) = blocks.next()? else {
        return None;
    };
    if blocks.next().is_some() || paragraph.style() != SimpleBlockStyle::Paragraph {
        return None;
    }
    let run = NativeInlineRun { source, atoms };
    let mut next = 0;
    let valid = run.check_nodes(
        paragraph.content().inlines(),
        "Before ".len(),
        false,
        &mut next,
    );
    (valid && next == run.atoms.len()).then_some(run)
}

fn native_inline_run_nodes(
    parent: &Node,
    tokens: &mut Vec<(String, NativeInlineKind)>,
) -> Option<()> {
    let nodes = parent.child_nodes();
    for index in 0..nodes.length() {
        let node = nodes.item(index)?;
        match node.node_type() {
            Node::COMMENT_NODE => continue,
            // External clipboard HTML can carry our data attributes. Keep
            // visible text from introducing attribute or counter expressions.
            Node::TEXT_NODE if !node.node_value()?.contains(['{', '}']) => continue,
            Node::ELEMENT_NODE => {}
            _ => return None,
        }
        let element: &Element = node.unchecked_ref();
        if element.namespace_uri().as_deref() != Some("http://www.w3.org/1999/xhtml") {
            return None;
        }
        if element.has_attribute(inline::PROTECTED_SOURCE) {
            tokens.push(native_inline_token(element)?);
        } else {
            if !matches!(
                element.tag_name().as_str(),
                "B" | "STRONG" | "I" | "EM" | "CODE" | "MARK" | "SUB" | "SUP"
            ) || element
                .get_attribute_names()
                .iter()
                .any(|name| name.as_string().as_deref() != Some(inline::SOURCE_DELIMITER))
                || element
                    .get_attribute(inline::SOURCE_DELIMITER)
                    .is_some_and(|delimiter| {
                        !matches!(
                            delimiter.as_str(),
                            "*" | "**" | "_" | "__" | "`" | "``" | "#" | "##" | "^" | "~"
                        )
                    })
            {
                return None;
            }
            native_inline_run_nodes(&node, tokens)?;
        }
    }
    Some(())
}

fn native_inline_token(token: &Element) -> Option<(String, NativeInlineKind)> {
    if token.get_attribute("contenteditable").as_deref() != Some("false") {
        return None;
    }
    let source = token.get_attribute(inline::PROTECTED_SOURCE)?;
    if let Some(expected) = crate::prose::authored_characters(&source) {
        // Character references have no form of their own. Verify their
        // complete displayed value before copying the original spelling.
        if token.tag_name() != "SPAN"
            || token.first_element_child().is_some()
            || token.text_content()? != expected
        {
            return None;
        }
        return Some((source, NativeInlineKind::Character(expected)));
    }
    if !token.has_attribute("data-edit-inline-macro") {
        return None;
    }
    let kind = if source.starts_with("image:") {
        if token.query_selector_all("img").ok()?.length() != 1 {
            return None;
        }
        validate_native_image(&source)?;
        NativeInlineKind::Image
    } else if source.starts_with("icon:") {
        if source.contains(['{', '}']) || token.query_selector_all("span.icon").ok()?.length() != 1
        {
            return None;
        }
        let icon = crate::inline_icon::read(&source)?;
        if !icon.link.is_empty() {
            safe_href(&icon.link)?;
        }
        NativeInlineKind::Icon
    } else {
        let fields = inline_authoring::parse(&source)?;
        match fields.kind {
            InlineKind::FootnoteReference
                if token.query_selector_all("sup.footnoteref").ok()?.length() == 1 =>
            {
                NativeInlineKind::FootnoteReference(fields.primary)
            }
            InlineKind::AttributeReference
                if token.first_element_child().is_none()
                    && token
                        .text_content()
                        .is_some_and(|text| !text.trim().is_empty()) =>
            {
                NativeInlineKind::AttributeReference(fields.primary)
            }
            InlineKind::LiteralText if token.first_element_child().is_none() => {
                NativeInlineKind::Literal(token.text_content()?)
            }
            InlineKind::Symbol if token.first_element_child().is_none() => {
                let expected = inline_authoring::symbol(&fields.primary)?;
                if token.text_content().as_deref() != Some(expected) {
                    return None;
                }
                NativeInlineKind::Symbol(expected)
            }
            kind => {
                let expected = match kind {
                    InlineKind::Keyboard => "kbd, span.keyseq",
                    InlineKind::Button => "b.button",
                    InlineKind::Menu => "span.menuseq, b.menuref",
                    _ => return None,
                };
                let rendered = token.first_element_child()?;
                if rendered.next_element_sibling().is_some() || !rendered.matches(expected).ok()? {
                    return None;
                }
                NativeInlineKind::Ui(kind)
            }
        }
    };
    Some((source, kind))
}

fn validate_native_image(source: &str) -> Option<()> {
    let (target, _) = source.strip_prefix("image:")?.split_once('[')?;
    let target = crate::source::decode_image_entities(target);
    safe_figure_image(&target)?;
    let properties = crate::inline_image::read(source)?;
    if !properties.link.is_empty() {
        let link = crate::source::decode_image_entities(&properties.link);
        safe_href(&link)?;
    }
    Some(())
}

/// Literal text for an inline destination, including explicit line breaks.
pub fn plain_inline_html(text: &str) -> String {
    html_line(&plain_line(&text.replace("\r\n", "\n").replace('\r', "\n")))
}

/// Literal text for a destination that can accept new paragraphs.
pub fn plain_blocks(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks = Vec::new();
    let mut lines = Vec::new();
    for line in normalized.split('\n').chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if !lines.is_empty() {
                blocks.push(Block::Paragraph(plain_line(&lines.join("\n"))));
                lines.clear();
            }
        } else {
            lines.push(line);
        }
    }
    Paste { blocks }.block_source()
}

fn plain_line(text: &str) -> Line {
    let mut line = Vec::new();
    for (index, text) in text.split('\n').enumerate() {
        if index > 0 {
            line.push(Piece::Break);
        }
        let text: String = text
            .chars()
            .filter(|ch| !ch.is_control() || *ch == '\t')
            .collect();
        if !text.is_empty() {
            line.push(Piece::Text {
                text,
                style: Style::default(),
            });
        }
    }
    line
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    line: Line,
    requires_plain_text: bool,
    retain_headings: bool,
    anchors: usize,
}

impl Builder {
    fn finish_line(&mut self) {
        if let Some(Piece::Text { text, .. }) = self.line.last_mut() {
            text.truncate(text.trim_end_matches(' ').len());
        }
        let has_text = self
            .line
            .iter()
            .any(|piece| matches!(piece, Piece::Text {text, ..} if !text.trim().is_empty()));
        if has_text {
            self.blocks
                .push(Block::Paragraph(std::mem::take(&mut self.line)));
        } else {
            self.line.clear();
        }
    }

    fn text(&mut self, value: &str, style: &Style) {
        let mut text = String::new();
        let mut space = match self.line.last() {
            Some(Piece::Text { text, .. }) => text.ends_with(' '),
            _ => true,
        };
        for ch in value.chars() {
            if ch.is_ascii_whitespace() {
                if !space {
                    text.push(' ');
                }
                space = true;
            } else if !ch.is_control() {
                text.push(ch);
                space = false;
            }
        }
        if text.is_empty() {
            return;
        }
        if let Some(Piece::Text {
            text: preceding,
            style: prior,
        }) = self.line.last_mut()
            && prior == style
        {
            preceding.push_str(&text);
        } else {
            self.line.push(Piece::Text {
                text,
                style: style.clone(),
            });
        }
    }

    fn children(&mut self, parent: &Node, style: &Style) {
        let mut child = parent.first_child();
        while let Some(node) = child {
            child = node.next_sibling();
            self.walk(&node, style);
        }
    }

    fn walk(&mut self, node: &Node, inherited: &Style) {
        if node.node_type() == Node::TEXT_NODE {
            self.text(&node.node_value().unwrap_or_default(), inherited);
            return;
        }
        if node.node_type() != Node::ELEMENT_NODE {
            return;
        }
        let element: &Element = node.unchecked_ref();
        if element.namespace_uri().as_deref() != Some("http://www.w3.org/1999/xhtml")
            || element.has_attribute("hidden")
        {
            return;
        }
        let tag = element.tag_name();
        let tag = tag.as_str();
        match tag {
            "SCRIPT" | "STYLE" | "TEMPLATE" | "TITLE" | "NOSCRIPT" | "FRAME" | "IFRAME"
            | "OBJECT" | "EMBED" | "CANVAS" | "FORM" | "BUTTON" | "SELECT" | "TEXTAREA" => return,
            "AUDIO" | "VIDEO" => {
                self.finish_line();
                if let Some(media) = media_source(element, "") {
                    self.blocks.push(Block::Media(media));
                } else {
                    self.requires_plain_text = true;
                }
                return;
            }
            "BR" => {
                self.line.push(Piece::Break);
                return;
            }
            "HR" => {
                self.finish_line();
                self.blocks.push(Block::ThematicBreak);
                return;
            }
            "IMG" => {
                self.text(&element.get_attribute("alt").unwrap_or_default(), inherited);
                return;
            }
            _ => {}
        }

        let mut style = inherited.with_element(element, tag);
        if tag == "A" && style.link.is_some() {
            self.anchors += 1;
            style.anchor = self.anchors;
        }
        if self.retain_headings && matches!(tag, "H1" | "H2" | "H3" | "H4" | "H5" | "H6") {
            self.finish_line();
            let mut heading = Builder::default();
            heading.children(node, &style);
            heading.finish_line();
            self.requires_plain_text |= heading.requires_plain_text;
            match heading.blocks.as_mut_slice() {
                [Block::Paragraph(line)]
                    if line.iter().all(|piece| matches!(piece, Piece::Text { .. })) =>
                {
                    self.blocks.push(Block::Heading {
                        rank: tag.as_bytes()[1] - b'0',
                        line: std::mem::take(line),
                    });
                }
                _ => self.blocks.extend(heading.blocks),
            }
            return;
        }
        if tag == "TABLE" {
            self.finish_line();
            if let Some(table) = table_source(element, &style) {
                self.blocks.push(Block::Table(table));
            } else {
                self.requires_plain_text = true;
            }
            return;
        }
        if tag == "BLOCKQUOTE" {
            self.finish_line();
            let mut quoted = Builder::default();
            quoted.children(node, &style);
            quoted.finish_line();
            self.requires_plain_text |= quoted.requires_plain_text;
            if !quoted.blocks.is_empty() {
                self.blocks.push(Block::Quote(quoted.blocks));
            }
            return;
        }
        if tag == "PRE" {
            self.finish_line();
            if let Some(listing) = listing_source(element) {
                self.blocks.push(Block::Listing(listing));
            } else {
                self.requires_plain_text = true;
            }
            return;
        }
        if tag == "FIGURE" {
            self.finish_line();
            if let Some(figure) = figure_source(element, &style) {
                self.blocks.push(figure);
            } else {
                self.requires_plain_text = true;
            }
            return;
        }
        if tag == "DL" {
            self.finish_line();
            if let Some(entries) = description_list(element, &style) {
                self.blocks.push(Block::DescriptionList(entries));
            } else {
                self.requires_plain_text = true;
            }
            return;
        }
        if matches!(tag, "OL" | "UL") {
            self.finish_line();
            let ordered = tag == "OL";
            let mut items = Vec::new();
            let mut item_values = Vec::new();
            let mut child = node.first_child();
            while let Some(node) = child {
                child = node.next_sibling();
                if node.node_type() == Node::ELEMENT_NODE {
                    let item: &Element = node.unchecked_ref();
                    if item.tag_name() != "LI" {
                        continue;
                    }
                    let mut builder = Builder::default();
                    builder.children(item.as_ref(), &style.with_element(item, "LI"));
                    builder.finish_line();
                    self.requires_plain_text |= builder.requires_plain_text;
                    if ordered || !builder.blocks.is_empty() {
                        if ordered {
                            item_values.push(item.get_attribute("value"));
                        }
                        items.push(builder.blocks);
                    }
                }
            }
            if !items.is_empty() {
                let metadata = if ordered {
                    let Some(metadata) = ordered_list_metadata(element, &item_values) else {
                        self.requires_plain_text = true;
                        return;
                    };
                    metadata
                } else {
                    String::new()
                };
                self.blocks.push(Block::List {
                    ordered,
                    metadata,
                    items,
                });
            }
            return;
        }

        let boundary = matches!(
            tag,
            "P" | "DIV"
                | "ARTICLE"
                | "SECTION"
                | "HEADER"
                | "FOOTER"
                | "MAIN"
                | "FIGCAPTION"
                | "H1"
                | "H2"
                | "H3"
                | "H4"
                | "H5"
                | "H6"
                | "LI"
                | "DT"
                | "DD"
                | "TR"
        );
        if boundary {
            self.finish_line();
        }
        self.children(node, &style);
        if boundary {
            self.finish_line();
        } else if matches!(tag, "TD" | "TH") {
            self.text(" ", &Style::default());
        }
    }
}

fn ordered_list_metadata(element: &Element, item_values: &[Option<String>]) -> Option<String> {
    let inline_style = element.get_attribute("style").unwrap_or_default();
    let style = inline_style.split(';').rev().find_map(|declaration| {
        let (key, value) = declaration.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case("list-style-type")
            .then(|| value.split('!').next().unwrap_or_default().trim())
    });
    let kind = element.get_attribute("type");
    let style = match (style, kind.as_deref()) {
        (None, None | Some("")) => "",
        (Some("decimal"), _) | (None, Some("1")) => "arabic",
        (Some("decimal-leading-zero"), _) => "decimal",
        (Some("lower-greek"), _) => "lowergreek",
        (Some("lower-alpha" | "lower-latin"), _) | (None, Some("a")) => "loweralpha",
        (Some("upper-alpha" | "upper-latin"), _) | (None, Some("A")) => "upperalpha",
        (Some("lower-roman"), _) | (None, Some("i")) => "lowerroman",
        (Some("upper-roman"), _) | (None, Some("I")) => "upperroman",
        _ => return None,
    };
    let start = match element.get_attribute("start") {
        Some(raw) => Some(raw.trim().parse::<i64>().ok().filter(|&value| value > 0)?),
        None => None,
    };
    let reversed = element.has_attribute("reversed");
    let first = start.unwrap_or(if reversed {
        i64::try_from(item_values.len()).ok()?
    } else {
        1
    });
    for (index, authored) in item_values.iter().enumerate() {
        if let Some(authored) = authored {
            let index = i64::try_from(index).ok()?;
            let expected = first.checked_add(if reversed { -index } else { index })?;
            if authored.trim().parse::<i64>().ok() != Some(expected) {
                return None;
            }
        }
    }
    crate::list_edit::new_numbered_list_metadata(style, start, reversed).ok()
}

fn description_list(element: &Element, style: &Style) -> Option<Vec<DescriptionEntry>> {
    let children = structural_children(element)?;
    if children.is_empty() {
        return None;
    }
    if children.iter().all(|child| child.tag_name() == "DIV") {
        // HTML allows each term-and-definition group to be wrapped in a div.
        let mut entries = Vec::new();
        for group in children {
            entries.extend(description_entries(
                structural_children(&group)?,
                &style.with_element(&group, "DIV"),
            )?);
        }
        Some(entries)
    } else {
        description_entries(children, style)
    }
}

fn description_entries(children: Vec<Element>, style: &Style) -> Option<Vec<DescriptionEntry>> {
    let mut entries = Vec::new();
    let mut terms = Vec::new();
    let mut definition = Vec::new();
    let mut described = false;
    for element in children {
        let tag = element.tag_name();
        let mut content = Builder::default();
        content.children(element.as_ref(), &style.with_element(&element, &tag));
        content.finish_line();
        if content.requires_plain_text {
            return None;
        }
        match tag.as_str() {
            "DT" => {
                if described {
                    entries.push(description_entry(
                        std::mem::take(&mut terms),
                        std::mem::take(&mut definition),
                    )?);
                    described = false;
                }
                let [Block::Paragraph(line)] = content.blocks.as_slice() else {
                    return None;
                };
                if line.iter().any(|piece| matches!(piece, Piece::Break)) {
                    return None;
                }
                terms.push(source_line(line));
            }
            "DD" if !terms.is_empty() => {
                described = true;
                definition.extend(content.blocks);
            }
            _ => return None,
        }
    }
    entries.push(description_entry(terms, definition)?);
    Some(entries)
}

fn description_entry(terms: Vec<String>, definition: Vec<Block>) -> Option<DescriptionEntry> {
    let mut remaining = definition.into_iter().peekable();
    let mut definition = Vec::new();
    while let Some(block) = remaining.next() {
        let nested_list = matches!(block, Block::List { .. } | Block::DescriptionList(_));
        if nested_list && remaining.peek().is_some() {
            // End the child list before a continuation for the description.
            // Otherwise Asciidoctor can attach the next block to the child.
            if contains_open_fence(&block) {
                return None;
            }
            definition.push(Block::Open(Box::new(block)));
        } else {
            definition.push(block);
        }
    }
    (!definition.is_empty()).then_some(DescriptionEntry { terms, definition })
}

fn contains_open_fence(block: &Block) -> bool {
    match block {
        Block::Open(_) => true,
        Block::DescriptionList(entries) => entries
            .iter()
            .flat_map(|entry| &entry.definition)
            .any(contains_open_fence),
        Block::List { items, .. } => items.iter().flatten().any(contains_open_fence),
        Block::Quote(blocks) => blocks.iter().any(contains_open_fence),
        Block::Table(source)
        | Block::Listing(source)
        | Block::Figure(source)
        | Block::Media(source) => source.lines().any(|line| line.trim_end() == "--"),
        Block::Paragraph(_) | Block::Heading { .. } | Block::ThematicBreak => false,
    }
}

fn supports_description_depth(blocks: &[Block], depth: usize) -> bool {
    blocks.iter().all(|block| match block {
        Block::DescriptionList(entries) => {
            depth < DESCRIPTION_MARKERS.len()
                && entries
                    .iter()
                    .all(|entry| supports_description_depth(&entry.definition, depth + 1))
        }
        Block::List { items, .. } => items
            .iter()
            .all(|item| supports_description_depth(item, depth)),
        Block::Quote(blocks) => supports_description_depth(blocks, 0),
        Block::Open(block) => {
            supports_description_depth(std::slice::from_ref(block.as_ref()), depth)
        }
        _ => true,
    })
}

fn figure_source(element: &Element, style: &Style) -> Option<Block> {
    let children = structural_children(element)?;
    let (media, caption) = match children.as_slice() {
        [media] => (media, None),
        [caption, media] if caption.tag_name() == "FIGCAPTION" => (media, Some(caption)),
        [media, caption] if caption.tag_name() == "FIGCAPTION" => (media, Some(caption)),
        _ => return None,
    };
    let caption = match caption {
        Some(element) => figure_caption(element, style)?,
        None => String::new(),
    };
    if matches!(media.tag_name().as_str(), "AUDIO" | "VIDEO") {
        return media_source(media, &caption).map(Block::Media);
    }
    let mut layout = ImageLayout {
        caption,
        ..ImageLayout::default()
    };
    let image = match media.tag_name().as_str() {
        "IMG" => media.clone(),
        "A" => {
            layout.link = safe_href(&media.get_attribute("href")?)?;
            layout.window = media.get_attribute("target").unwrap_or_default();
            let [image] = <[Element; 1]>::try_from(structural_children(media)?).ok()?;
            image
        }
        _ => return None,
    };
    if image.tag_name() != "IMG" || image.has_attribute("srcset") {
        return None;
    }
    let target = safe_figure_image(&image.get_attribute("src")?)?;
    layout.width = image.get_attribute("width").unwrap_or_default();
    layout.height = image.get_attribute("height").unwrap_or_default();
    let alt = image.get_attribute("alt");
    layout.decorative = alt.as_deref() == Some("");
    image_with_layout(&target, &alt.unwrap_or_default(), &layout)
        .ok()
        .map(Block::Figure)
}

fn figure_caption(element: &Element, style: &Style) -> Option<String> {
    let mut builder = Builder::default();
    builder.children(element.as_ref(), &style.with_element(element, "FIGCAPTION"));
    builder.finish_line();
    if builder.requires_plain_text {
        return None;
    }
    match builder.blocks.as_slice() {
        [] => Some(String::new()),
        [Block::Paragraph(line)]
            if line.iter().all(|piece| matches!(piece, Piece::Text { .. })) =>
        {
            Some(source_line(line))
        }
        _ => None,
    }
}

fn media_source(element: &Element, caption: &str) -> Option<String> {
    if !structural_children(element)?.is_empty() || element.has_attribute("crossorigin") {
        return None;
    }
    let target = safe_href(&element.get_attribute("src")?)?;
    if let Some((scheme, _)) = target.split(['/', '?', '#']).next()?.split_once(':')
        && !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
    {
        return None;
    }
    let fullscreen = match element.get_attribute("controlslist").as_deref() {
        None | Some("") => true,
        Some("nofullscreen") => false,
        _ => return None,
    };
    let kind = if element.tag_name() == "VIDEO" {
        MediaKind::Video
    } else {
        MediaKind::Audio
    };
    let mut properties = MediaProperties {
        kind,
        target,
        controls: element.has_attribute("controls"),
        fullscreen,
        autoplay: element.has_attribute("autoplay"),
        loop_playback: element.has_attribute("loop"),
        muted: element.has_attribute("muted"),
        preload: element.get_attribute("preload").unwrap_or_default(),
        ..MediaProperties::default()
    };
    if kind == MediaKind::Video {
        properties.width = element.get_attribute("width").unwrap_or_default();
        properties.height = element.get_attribute("height").unwrap_or_default();
        if let Some(poster) = element
            .get_attribute("poster")
            .filter(|url| !url.is_empty())
        {
            properties.poster = safe_figure_image(&poster)?;
        }
    }
    let source = media_properties::build(&properties).ok()?;
    Some(if caption.is_empty() {
        source
    } else {
        format!("{}\n{source}", crate::source::as_title(caption))
    })
}

fn structural_children(element: &Node) -> Option<Vec<Element>> {
    let nodes = element.child_nodes();
    let mut children = Vec::new();
    for index in 0..nodes.length() {
        let node = nodes.item(index)?;
        match node.node_type() {
            Node::COMMENT_NODE => {}
            Node::TEXT_NODE if node.node_value()?.trim().is_empty() => {}
            Node::ELEMENT_NODE => {
                let element: Element = node.unchecked_into();
                if element.namespace_uri().as_deref() != Some("http://www.w3.org/1999/xhtml")
                    || element.has_attribute("hidden")
                {
                    return None;
                }
                children.push(element);
            }
            _ => return None,
        }
    }
    Some(children)
}

fn safe_figure_image(target: &str) -> Option<String> {
    let target = target.trim();
    if let Some((kind, data)) = target.split_once(";base64,") {
        let signature = match kind {
            "data:image/png" => "iVBORw0KGgo",
            "data:image/jpeg" => "/9j/",
            _ => return None,
        };
        let unpadded = data.trim_end_matches('=');
        return (data.len().is_multiple_of(4)
            && data.len() - unpadded.len() <= 2
            && unpadded.starts_with(signature)
            && unpadded
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/')))
        .then(|| target.into());
    }
    let target = safe_href(target)?;
    let scheme = target.split(['/', '?', '#']).next()?.split_once(':');
    if scheme.is_some_and(|(scheme, _)| {
        !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http")
    }) {
        return None;
    }
    Some(target)
}

fn listing_source(element: &Element) -> Option<String> {
    fn read(node: &Node, output: &mut String) -> Option<()> {
        match node.node_type() {
            Node::TEXT_NODE => output.push_str(&node.node_value()?),
            Node::ELEMENT_NODE => match node.unchecked_ref::<Element>().tag_name().as_str() {
                "BR" => output.push('\n'),
                "PRE" | "CODE" | "SPAN" | "B" | "EM" | "I" | "STRONG" | "MARK" => {
                    let mut child = node.first_child();
                    while let Some(node) = child {
                        child = node.next_sibling();
                        read(&node, output)?;
                    }
                }
                _ => return None,
            },
            Node::COMMENT_NODE => (),
            _ => return None,
        }
        Some(())
    }

    let mut body = String::new();
    read(element.as_ref(), &mut body)?;
    if body.trim().is_empty()
        || body
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\n'))
        || body.lines().any(|line| {
            // Directives are processed even in listings. Preserve the pasted
            // text through the plain-text path instead of activating them.
            let line = line.trim_start().trim_start_matches('\\');
            ["include::", "ifdef::", "ifndef::", "ifeval::", "endif::"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
    {
        return None;
    }
    let body = body.strip_suffix('\n').unwrap_or(&body);
    let code = element.query_selector(":scope > code").ok()?;
    let classes = code.as_ref().and_then(|code| code.get_attribute("class"));
    let language = classes.as_deref().and_then(|classes| {
        classes.split_ascii_whitespace().find_map(|class| {
            class.strip_prefix("language-").filter(|language| {
                !language.is_empty()
                    && language
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#'))
            })
        })
    });
    let style = match (code, language) {
        (Some(_), Some(language)) => format!("[source,{language}]"),
        (Some(_), None) => "[source]".into(),
        (None, _) => String::new(),
    };
    Some(crate::authoring::delimited(&style, "----", body))
}

struct HtmlCell {
    source: String,
    colspan: usize,
    rowspan: usize,
    header: bool,
    row_header: bool,
}

type HtmlRow = Vec<HtmlCell>;

fn table_source(element: &Element, style: &Style) -> Option<String> {
    let mut caption = None;
    let mut header = None;
    let mut body = Vec::new();
    let mut footer = None;
    for group in element_children(element) {
        match group.tag_name().as_str() {
            "CAPTION" if caption.is_none() => {
                let source = cell_source(&group, style)?;
                if source.contains('\n') {
                    return None;
                }
                caption = Some(source);
            }
            "THEAD" if header.is_none() => header = Some(single_row(&group, style)?),
            "TFOOT" if footer.is_none() => footer = Some(single_row(&group, style)?),
            "TBODY" => body.push(html_rows(&group, style)?),
            // Column groups carry layout hints, not cells or logical rows.
            "COLGROUP" => {}
            _ => return None,
        }
    }
    if header.is_none()
        && let Some(group) = body.first_mut()
        && group
            .first()
            .is_some_and(|row| row.iter().all(|cell| cell.header && !cell.row_header))
    {
        header = Some(group.remove(0));
    }
    let groups = header
        .as_ref()
        .map(std::slice::from_ref)
        .into_iter()
        .chain(body.iter().map(Vec::as_slice))
        .chain(footer.as_ref().map(std::slice::from_ref));
    let width = table_grid_width(groups)?;
    let mut output = String::new();
    if let Some(caption) = caption.filter(|label| !label.is_empty()) {
        output.push_str(&format!(".{caption}\n"));
    }
    let options = match (header.is_some(), footer.is_some()) {
        (true, true) => "header,footer",
        (true, false) => "header",
        (false, true) => "noheader,footer",
        (false, false) => "noheader",
    };
    output.push_str(&format!(
        "[cols=\"{width}*\",options=\"{options}\"]\n|===\n"
    ));
    let rows = header
        .iter()
        .chain(body.iter().flatten())
        .chain(footer.iter());
    for (row_index, row) in rows.enumerate() {
        let is_header = row_index == 0 && header.is_some();
        for (index, cell) in row.iter().enumerate() {
            if index > 0 {
                output.push(' ');
            }
            if cell.colspan > 1 {
                output.push_str(&cell.colspan.to_string());
            }
            if cell.rowspan > 1 {
                output.push_str(&format!(".{}", cell.rowspan));
            }
            if cell.colspan > 1 || cell.rowspan > 1 {
                output.push('+');
            }
            if cell.header && !is_header {
                output.push('h');
            }
            output.push_str("| ");
            output.push_str(&cell.source);
        }
        output.push('\n');
    }
    output.push_str("|===");

    // AsciiDoc supports a narrower table model than HTML. Check the actual
    // parser result before using it as a source edit.
    let parsed = asciidoc_html5::load_with(&output, &crate::render::preview_options());
    let mut blocks = parsed.child_blocks();
    let AsciiDocBlock::Table(table) = blocks.next()? else {
        return None;
    };
    if blocks.next().is_some()
        || table.columns().len() != width
        || !same_rows(header.iter(), table.header_row(), true)
        || !same_rows(body.iter().flatten(), table.body_rows(), false)
        || !same_rows(footer.iter(), table.footer_row(), false)
    {
        return None;
    }
    Some(output)
}

fn element_children(element: &Element) -> impl Iterator<Item = Element> {
    let nodes = element.child_nodes();
    (0..nodes.length())
        .filter_map(move |index| nodes.item(index))
        .filter(|node| node.node_type() == Node::ELEMENT_NODE)
        .map(JsCast::unchecked_into)
}

fn single_row(element: &Element, style: &Style) -> Option<HtmlRow> {
    let rows = html_rows(element, style)?;
    let [row] = <[HtmlRow; 1]>::try_from(rows).ok()?;
    Some(row)
}

fn html_rows(group: &Element, style: &Style) -> Option<Vec<HtmlRow>> {
    if group.has_attribute("hidden") {
        return None;
    }
    let style = style.with_element(group, &group.tag_name());
    element_children(group)
        .map(|row| {
            if row.tag_name() != "TR" || row.has_attribute("hidden") {
                return None;
            }
            let style = style.with_element(&row, "TR");
            element_children(&row)
                .map(|cell| {
                    let tag = cell.tag_name();
                    if !matches!(tag.as_str(), "TD" | "TH") || cell.has_attribute("hidden") {
                        return None;
                    }
                    let span = |name| {
                        cell.get_attribute(name).map_or(Some(1), |value| {
                            value.trim().parse::<usize>().ok().filter(|&span| span > 0)
                        })
                    };
                    let colspan = span("colspan")?;
                    // Browsers limit one HTML cell's colspan to 1000 columns.
                    if colspan > 1000 {
                        return None;
                    }
                    let header = tag == "TH";
                    let row_header = header
                        && matches!(
                            cell.get_attribute("scope").as_deref(),
                            Some("row" | "rowgroup")
                        );
                    Some(HtmlCell {
                        source: cell_source(&cell, &style.with_element(&cell, &tag))?,
                        colspan,
                        rowspan: span("rowspan")?,
                        header,
                        row_header,
                    })
                })
                .collect()
        })
        .collect()
}

fn cell_source(cell: &Element, style: &Style) -> Option<String> {
    let lines = table_cell_lines(cell, style)?;
    let source = lines
        .iter()
        .map(|line| source_line(line))
        .collect::<Vec<_>>();
    Some(source.join(" +\n").replace('|', "\\|"))
}

pub(crate) fn table_clipboard_cell(cell: &Element) -> Option<(String, String)> {
    if cell
        .query_selector(
            "img, [id], input, video, audio, object, iframe, script, svg, math, span[class], a[target], a[title], a[rel]",
        )
        .ok()?
        .is_some()
    {
        return None;
    }
    let style = Style::default().with_element(cell, &cell.tag_name());
    let lines = table_cell_lines(cell, &style)?;
    let mut plain = Vec::new();
    let mut html = String::new();
    for line in lines {
        let text = line
            .iter()
            .map(|piece| match piece {
                Piece::Text { text, .. } => text.as_str(),
                Piece::Break => "\n",
            })
            .collect::<String>();
        plain.push(text);
        html.push_str("<p>");
        html.push_str(&html_line(&line));
        html.push_str("</p>");
    }
    Some((plain.join("\n"), html))
}

fn table_cell_lines(cell: &Element, style: &Style) -> Option<Vec<Line>> {
    if cell.query_selector("table").ok()?.is_some() {
        return None;
    }
    let mut builder = Builder::default();
    builder.children(cell.as_ref(), style);
    builder.finish_line();
    if builder.requires_plain_text {
        return None;
    }
    let mut lines = Vec::new();
    for block in builder.blocks {
        let Block::Paragraph(line) = block else {
            return None;
        };
        lines.push(line);
    }
    Some(lines)
}

fn table_grid_width<'a>(groups: impl Iterator<Item = &'a [HtmlRow]>) -> Option<usize> {
    let mut width = None;
    for group in groups {
        let mut occupied = Vec::new();
        for (row_index, row) in group.iter().enumerate() {
            if row.is_empty() {
                return None;
            }
            let mut column = 0;
            for cell in row {
                while occupied
                    .get(column)
                    .is_some_and(|&through| through > row_index)
                {
                    column += 1;
                }
                let end = column + cell.colspan;
                let through = row_index.checked_add(cell.rowspan)?;
                if through > group.len() || width.is_some_and(|width| end > width) {
                    return None;
                }
                if end > occupied.len() {
                    occupied.resize(end, 0);
                }
                if occupied[column..end]
                    .iter()
                    .any(|&through| through > row_index)
                {
                    return None;
                }
                occupied[column..end].fill(through);
                column = end;
            }
            if occupied.iter().any(|&through| through <= row_index)
                || width.is_some_and(|width| occupied.len() != width)
            {
                return None;
            }
            width = Some(occupied.len());
        }
    }
    width
}

fn same_rows<'a, 'doc>(
    expected: impl IntoIterator<Item = &'a HtmlRow>,
    actual: impl IntoIterator<Item = &'doc TableRow<'doc>>,
    is_header: bool,
) -> bool {
    let mut actual = actual.into_iter();
    expected.into_iter().all(|row| {
        actual.next().is_some_and(|parsed| {
            row.len() == parsed.cells().len()
                && row.iter().zip(parsed.cells()).all(|(expected, parsed)| {
                    parsed.colspan() == expected.colspan
                        && parsed.rowspan() == expected.rowspan
                        && (is_header || !expected.header || parsed.style() == ColumnStyle::Header)
                        && parsed.span().data().trim() == expected.source.trim()
                })
        })
    }) && actual.next().is_none()
}

impl Style {
    fn with_element(&self, element: &Element, tag: &str) -> Self {
        let mut style = self.clone();
        match tag {
            "B" | "STRONG" => style.bold = true,
            "I" | "EM" => style.italic = true,
            "CODE" | "TT" | "KBD" | "SAMP" | "PRE" => style.code = true,
            "U" | "INS" => style.underline = true,
            "S" | "STRIKE" | "DEL" => style.strike = true,
            "SUB" => {
                style.sub = true;
                style.sup = false;
            }
            "SUP" => {
                style.sup = true;
                style.sub = false;
            }
            "MARK" => style.highlight = true,
            "A" => {
                style.link = element.get_attribute("href").as_deref().and_then(safe_href);
                style.link_options = style.link.as_deref().and_then(|href| {
                    LinkOptions::new(
                        href,
                        element.get_attribute("target").unwrap_or_default(),
                        element.get_attribute("title").unwrap_or_default(),
                        &element.get_attribute("rel").unwrap_or_default(),
                    )
                    .map(Rc::new)
                });
            }
            _ => {}
        }
        if let Some(css) = element.get_attribute("style") {
            style.apply_css(&css);
        }
        style
    }

    fn apply_css(&mut self, css: &str) {
        let css = css.to_ascii_lowercase();
        for property in css.split(';').filter_map(|pair| pair.split_once(':')) {
            let (name, value) = (property.0.trim(), property.1.trim());
            let value = value.strip_suffix("!important").unwrap_or(value).trim();
            match name {
                "font-weight" if value != "inherit" => {
                    self.bold = matches!(value, "bold" | "bolder")
                        || value.parse::<u16>().is_ok_and(|weight| weight >= 600);
                }
                "font-style" if value != "inherit" => {
                    self.italic = value == "italic" || value.starts_with("oblique")
                }
                "font-family" => {
                    self.code |= value.split(',').any(|name| {
                        matches!(
                            name.trim().trim_matches(['\'', '"']),
                            "monospace" | "courier new" | "consolas" | "menlo"
                        )
                    });
                }
                "text-decoration" | "text-decoration-line" => {
                    self.underline |= value
                        .split_ascii_whitespace()
                        .any(|word| word == "underline");
                    self.strike |= value
                        .split_ascii_whitespace()
                        .any(|word| word == "line-through");
                }
                "vertical-align" => {
                    self.sub |= value == "sub";
                    self.sup |= value == "super";
                }
                "background-color"
                    if !matches!(
                        value,
                        "" | "transparent"
                            | "inherit"
                            | "initial"
                            | "white"
                            | "#fff"
                            | "#ffffff"
                            | "rgb(255, 255, 255)"
                    ) =>
                {
                    self.highlight = true
                }
                _ => {}
            }
        }
    }
}

fn safe_href(href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || matches!(ch, '<' | '>' | '\\' | '[' | ']' | '{' | '}' | '"')
        })
    {
        return None;
    }
    if let Some((scheme, _)) = href.split(['/', '#', '?']).next()?.split_once(':')
        && !matches!(
            scheme.to_ascii_lowercase().as_str(),
            "http" | "https" | "ftp" | "mailto" | "tel"
        )
    {
        return None;
    }
    Some(href.into())
}

fn block_source(blocks: &[Block]) -> String {
    block_source_at_levels(blocks, std::iter::empty())
}

fn block_source_at_levels(blocks: &[Block], mut levels: impl Iterator<Item = usize>) -> String {
    let mut output = String::new();
    let mut previous_list = false;
    for block in blocks {
        let is_list = matches!(block, Block::List { .. } | Block::DescriptionList(_));
        if !output.is_empty() {
            output.push_str(if previous_list && is_list {
                "\n\n//-\n\n"
            } else {
                "\n\n"
            });
        }
        if let Block::Heading { .. } = block
            && let Some(level) = levels.next()
        {
            output.push_str(&"=".repeat(level + 1));
            output.push(' ');
        }
        write_block(&mut output, block, 1, 0);
        previous_list = is_list;
    }
    output
}

fn write_block(output: &mut String, block: &Block, depth: usize, description_depth: usize) {
    match block {
        Block::Paragraph(line) | Block::Heading { line, .. } => output.push_str(&source_line(line)),
        Block::ThematicBreak => output.push_str("'''"),
        Block::Table(source)
        | Block::Listing(source)
        | Block::Figure(source)
        | Block::Media(source) => output.push_str(source),
        Block::Quote(blocks) => output.push_str(&crate::authoring::delimited(
            "[quote]",
            "____",
            &block_source(blocks),
        )),
        Block::Open(block) => {
            output.push_str("--\n");
            write_block(output, block, depth, description_depth);
            output.push_str("\n--");
        }
        Block::DescriptionList(entries) => {
            let marker = DESCRIPTION_MARKERS[description_depth];
            for (index, entry) in entries.iter().enumerate() {
                if index > 0 {
                    output.push('\n');
                }
                for (index, term) in entry.terms.iter().enumerate() {
                    if index > 0 {
                        output.push('\n');
                    }
                    output.push_str(&crate::list_edit::protect_description_term_end(
                        term, marker,
                    ));
                    output.push_str(marker);
                }
                let mut blocks = entry.definition.as_slice();
                if let [Block::Paragraph(line), rest @ ..] = blocks {
                    // A leading inline role can look like block metadata if
                    // a definition on the same line ends in a closing bracket.
                    output.push(
                        if entry.terms.last().is_some_and(|term| term.starts_with('[')) {
                            '\n'
                        } else {
                            ' '
                        },
                    );
                    output.push_str(&source_line(line));
                    blocks = rest;
                }
                for definition in blocks {
                    output.push_str("\n+\n");
                    write_block(output, definition, depth, description_depth + 1);
                }
            }
        }
        Block::List {
            ordered,
            metadata,
            items,
        } => {
            output.push_str(metadata);
            let marker = if *ordered { "." } else { "*" }.repeat(depth);
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push('\n');
                }
                output.push_str(&marker);
                output.push(' ');
                let rest = if let [Block::Paragraph(line), rest @ ..] = item.as_slice() {
                    output.push_str(&source_line(line));
                    rest
                } else {
                    output.push_str("{empty}");
                    item.as_slice()
                };
                for block in rest {
                    match block {
                        Block::List { .. } => output.push('\n'),
                        _ => output.push_str("\n+\n"),
                    }
                    write_block(output, block, depth + 1, description_depth);
                }
            }
        }
    }
}

impl Piece {
    fn link(&self) -> Option<(&str, usize, Option<&LinkOptions>)> {
        let Piece::Text { style, .. } = self else {
            return None;
        };
        Some((style.link.as_deref()?, style.anchor, style.link_options.as_deref()))
    }
}

/// A clipboard anchor can contain several differently styled runs. Wrap
/// their combined label once, keeping outer spaces outside the link. Use
/// the same boundaries for inline insertion and whole-block paste.
fn linked_line(
    line: &[Piece],
    mut render: impl FnMut(&[Piece]) -> String,
    wrap: impl Fn(&str, &str, Option<&LinkOptions>) -> String,
) -> String {
    let mut output = String::new();
    for group in line.chunk_by(|left, right| left.link() == right.link()) {
        let rendered = render(group);
        if let Some((href, _, options)) = group[0].link() {
            let trimmed = rendered.trim_start_matches(' ');
            let label = trimmed.trim_end_matches(' ');
            if !label.is_empty() {
                output.push_str(&rendered[..rendered.len() - trimmed.len()]);
                output.push_str(&wrap(href, label, options));
                output.push_str(&trimmed[label.len()..]);
                continue;
            }
        }
        output.push_str(&rendered);
    }
    output
}

fn source_line(line: &[Piece]) -> String {
    let mut prefix = true;
    linked_line(
        line,
        |pieces| source_runs(pieces, &mut prefix),
        |href, label, options| {
            if let Some(options) = options {
                return write_projected_label(&format!("link:{href}["), "", &options.suffix, label);
            }
            inline::to_asciidoc(&[Inline::Link {
                href: href.into(),
                children: vec![Inline::Source(label.into())],
            }])
        },
    )
    .trim()
    .to_owned()
}

fn source_runs(line: &[Piece], prefix: &mut bool) -> String {
    let mut nodes = Vec::new();
    for piece in line {
        match piece {
            Piece::Break => {
                nodes.push(Inline::HardLineBreak(" +\n".into()));
                *prefix = true;
            }
            Piece::Text { text, style } => {
                let trim_start = text.trim_start_matches(' ');
                let editable = trim_start.trim_end_matches(' ');
                if editable.is_empty() {
                    nodes.push(Inline::Source(literal(text, *prefix)));
                } else {
                    nodes.push(Inline::Source(literal(
                        &text[..text.len() - trim_start.len()],
                        *prefix,
                    )));
                    // This is still text. The common serializer must encode
                    // ordinary spaces inside superscript and subscript.
                    let written = Inline::Text(literal(editable, *prefix));
                    nodes.push(style.as_source(written));
                    nodes.push(Inline::Text(trim_start[editable.len()..].into()));
                    *prefix = false;
                }
            }
        }
    }
    inline::to_asciidoc(&nodes)
}

fn literal(text: &str, starts_line: bool) -> String {
    // A word before punctuation can itself be a block marker, even though
    // the first character is ordinary prose ("NOTE: ", "3. ", "iv) ").
    let marker = starts_line.then(|| text.split_whitespace().next()).flatten()
        .and_then(|word| {
            let stem = word.strip_suffix(['.', ')', ':'])?;
            let ordered = !stem.is_empty() && (stem.chars().all(|c| c.is_ascii_digit())
                || (stem.len() == 1 && stem.as_bytes()[0].is_ascii_alphabetic())
                || stem.chars().all(|c| "ivxlcdmIVXLCDM".contains(c)));
            let label = matches!(word, "NOTE:" | "TIP:" | "CAUTION:" | "IMPORTANT:" | "WARNING:");
            (label || (ordered && !word.ends_with(':'))).then_some(stem.len())
        });
    let mut result = String::new();
    let mut chars = text.char_indices().peekable();
    let mut syntax_start = starts_line;
    while let Some((index, ch)) = chars.next() {
        let repeated = chars.peek().is_some_and(|(_, next)| *next == ch);
        let escape = marker == Some(index) || matches!(
            ch,
            '&' | '<'
                | '\u{a0}'
                | '>'
                | '['
                | ']'
                | '{'
                | '}'
                | '*'
                | '_'
                | '\x60'
                | '^'
                | '~'
                | '#'
                | '\\'
                | '+'
                | '|'
                | '@'
                | '('
        ) || (syntax_start
            && matches!(ch, '=' | '.' | '/' | '%' | '-' | ':' | '\'' | ' ' | '\t'))
            || (repeated && matches!(ch, ':' | ';' | '-' | '\''))
            || (ch == ':' && chars.peek().is_some_and(|(_, next)| *next == '/'));
        if escape {
            result.push_str(&format!("&#{};", ch as u32));
        } else {
            result.push(ch);
        }
        if !ch.is_ascii_whitespace() {
            syntax_start = false;
        }
    }
    result
}

impl Style {
    fn as_source(&self, text: Inline) -> Inline {
        let mut node = text;
        for (enabled, delimiter) in self
            .delimiters()
            .map(|(enabled, _, delimiter)| (enabled, delimiter))
        {
            if enabled {
                node = Inline::Delimited {
                    delimiter: delimiter.into(),
                    children: vec![node],
                };
            }
        }
        if self.underline {
            node = Inline::Role {
                role: "underline",
                children: vec![node],
            };
        }
        if self.strike {
            node = Inline::Role {
                role: "line-through",
                children: vec![node],
            };
        }
        node
    }

    fn delimiters(&self) -> [(bool, &'static str, &'static str); 6] {
        [
            (self.sub, "sub", "~"),
            (self.sup, "sup", "^"),
            (self.code, "code", "``"),
            (self.bold, "strong", "**"),
            (self.italic, "em", "__"),
            (self.highlight, "mark", "##"),
        ]
    }
}

fn html_line(line: &[Piece]) -> String {
    let mut prefix = true;
    linked_line(
        line,
        |pieces| html_runs(pieces, &mut prefix),
        |href, label, options| {
            let attrs = options.map_or("", |fields| fields.html.as_str());
            format!("<a href=\"{}\"{attrs}>{label}</a>", escape_html(href))
        },
    )
}

fn html_runs(line: &[Piece], prefix: &mut bool) -> String {
    let mut output = String::new();
    for piece in line {
        match piece {
            Piece::Break => {
                output.push_str("<br data-edit-hard-break=\" +&#10;\">");
                *prefix = true;
            }
            Piece::Text { text, style } => {
                let trimmed = text.trim_start_matches(' ');
                let authored = trimmed.trim_end_matches(' ');
                if authored.is_empty() {
                    output.push_str(&html_text(text, *prefix));
                    continue;
                }
                output.push_str(&html_text(&text[..text.len() - trimmed.len()], *prefix));
                let mut html = html_text(authored, *prefix);
                *prefix = false;
                for (enabled, tag, delimiter) in style.delimiters() {
                    if enabled {
                        html = format!(
                            "<{tag} {}=\"{}\">{html}</{tag}>",
                            inline::SOURCE_DELIMITER,
                            delimiter
                        );
                    }
                }
                for (enabled, role) in [
                    (style.underline, "underline"),
                    (style.strike, "line-through"),
                ] {
                    if enabled {
                        html = format!("<span class=\"{role}\">{html}</span>");
                    }
                }
                output.push_str(&html);
                output.push_str(&escape_html(&trimmed[authored.len()..]));
            }
        }
    }
    output
}

fn html_text(text: &str, starts_line: bool) -> String {
    let mut output = String::new();
    // Keep individual syntax characters literal without making the surrounding
    // pasted text read-only once imported into the normal document model.
    let authored = literal(text, starts_line);
    let mut remaining = authored.as_str();
    for ch in text.chars() {
        let entity = format!("&#{};", ch as u32);
        if remaining.starts_with(&entity) {
            output.push_str(&format!(
                "<span {}=\"&amp;{}\">{}</span>",
                inline::PROTECTED_SOURCE,
                &entity[1..],
                escape_html(&ch.to_string())
            ));
            remaining = &remaining[entity.len()..];
        } else {
            output.push(ch);
            remaining = &remaining[ch.len_utf8()..];
        }
    }
    output
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_heading_levels_are_relative_to_an_existing_section() {
        let current = "= Guide\n\n== Inspection\n\nPaste here.\n\n[[later]]\n== Closeout\n\nRetain this note.\n\n";
        let paste = Paste {
            blocks: vec![
                Block::Heading {
                    rank: 2,
                    line: plain_line("Measure the result"),
                },
                Block::Heading {
                    rank: 4,
                    line: plain_line("Verify the measurement"),
                },
                Block::Paragraph(plain_line("Use the gauge.")),
                Block::Heading {
                    rank: 2,
                    line: plain_line("Record the result"),
                },
            ],
        };
        let target = LineRange::single(5);
        let plan = paste
            .heading_fragment(current, target.start, Some(target.end))
            .unwrap();
        assert_eq!(
            plan.fragment,
            "=== Measure the result\n\n==== Verify the measurement\n\nUse the gauge.\n\n=== Record the result"
        );
        let next = source::replace(current, target, &plan.fragment);
        assert!(plan.preserves_structure(current, &next, target.start));

        let untouched = current.replace(
            "Paste here.\n\n",
            "Paste here.\n\nKeep this before Closeout.\n\n",
        );
        let plan = paste
            .heading_fragment(&untouched, target.start, Some(target.end))
            .unwrap();
        let next = source::replace(&untouched, target, &plan.fragment);
        assert!(!plan.preserves_structure(&untouched, &next, target.start));
    }

    #[test]
    fn pasted_sections_cannot_claim_an_existing_implicit_destination() {
        let current =
            "= Guide\n\n== Inspection\n\nPaste here.\n\n== Calibration\n\nKeep this section.\n";
        let paste = Paste {
            blocks: vec![Block::Heading {
                rank: 1,
                line: plain_line("Calibration"),
            }],
        };
        let target = LineRange::single(5);
        let plan = paste
            .heading_fragment(current, target.start, Some(target.end))
            .unwrap();
        assert_eq!(plan.fragment, "=== Calibration");
        let next = source::replace(current, target, &plan.fragment);
        assert!(!plan.preserves_structure(current, &next, target.start));
    }

    #[test]
    fn structural_paste_requires_unambiguous_local_conditional_boundaries() {
        let paste = Paste {
            blocks: vec![Block::Heading {
                rank: 2,
                line: plain_line("Calibration"),
            }],
        };
        let paragraph = "Paste here.";
        let target = |source: &str| source.lines().position(|line| line == paragraph).unwrap() + 1;
        for source in [
            "= Guide\n\n== Inspection\n\nPaste here.\n\nifdef::training[]\nTraining procedure.\nendif::training[]\n\n== Closeout\n",
            "= Guide\n\n== Inspection\n\nPaste here.\n\nifdef::training[Training procedure.]\n\n== Closeout\n",
            "= Guide\n\nifndef::training[]\n== Inspection\nendif::[]\n\nPaste here.\n\n== Closeout\n",
            "= Guide\n\nifeval::[1 == 1]\n== Inspection\nendif::[]\n\n=== Calibration\n\nPaste here.\n\n== Closeout\n",
        ] {
            let line = target(source);
            assert!(paste.heading_fragment(source, line, Some(line)).is_none());
        }
        let independent = "= Guide\n\n== Inspection\n\nPaste here.\n\n== Closeout\n\nifdef::training[]\nTraining procedure.\nendif::training[]\n";
        let line = target(independent);
        assert!(
            paste
                .heading_fragment(independent, line, Some(line))
                .is_some()
        );
    }

    #[test]
    fn the_first_pending_book_paragraph_can_paste_native_sections() {
        let paste = Paste {
            blocks: vec![
                Block::Heading {
                    rank: 1,
                    line: plain_line("Workshop"),
                },
                Block::Heading {
                    rank: 3,
                    line: plain_line("Inspection"),
                },
            ],
        };
        let source = "= Calibration guide\n:author: Alex Writer\n:doctype: book\n\n";
        let line = source::end_line(source);
        let plan = paste.heading_fragment(source, line, None).unwrap();
        assert_eq!(plan.fragment, "== Workshop\n\n=== Inspection");
        let next = source::insert_block(source, line, &plan.fragment);
        assert!(plan.preserves_structure(source, &next, line));
        assert!(!plan.preserves_structure(
            source,
            &next.replace("Alex Writer", "New Writer"),
            line
        ));
        assert!(
            paste
                .heading_fragment(&next, source::end_line(&next), None)
                .is_none()
        );
        let masked = format!("{source}ifdef::training[]\n== Training chapter\nendif::[]\n");
        assert!(
            paste
                .heading_fragment(&masked, source::end_line(&masked), None)
                .is_none()
        );
    }

    #[test]
    fn pending_heading_paste_keeps_later_blocks_at_their_original_level() {
        let paste = Paste {
            blocks: vec![Block::Heading {
                rank: 2,
                line: plain_line("Check the gauge"),
            }],
        };
        let introduction = "= Guide\n\n== Inspection\n\nRead the existing instructions.  \n\n";
        let suffix = "[#closeout]\n== Closeout\n\nKeep this closing note.  \n\n";
        let original = format!("{introduction}{suffix}");
        let line = introduction.lines().count() + 1;
        let plan = paste.heading_fragment(&original, line, None).unwrap();
        assert_eq!(plan.fragment, "=== Check the gauge");
        let next = insert_pending_blocks(&original, line, &plan.fragment);
        assert_eq!(next, format!("{introduction}{}\n\n{suffix}", plan.fragment));
        assert!(plan.preserves_structure(&original, &next, line));
        assert!(!plan.preserves_structure(&original, next.trim_end(), line));

        let retained = format!("{introduction}Keep this in Inspection.\n\n{suffix}");
        let plan = paste.heading_fragment(&retained, line, None).unwrap();
        let unsafe_paste = insert_pending_blocks(&retained, line, &plan.fragment);
        assert!(!plan.preserves_structure(&retained, &unsafe_paste, line));
    }

    #[test]
    fn a_pasted_footnote_reference_requires_a_resolved_id_at_its_destination() {
        for atom in ["footnote:reading[]", "footnoteref:[reading]"] {
            let run = validate_native_run(
                atom.to_owned(),
                vec![(
                    atom.to_owned(),
                    NativeInlineKind::FootnoteReference("reading".into()),
                )],
            )
            .unwrap();
            let definition = "Read.footnote:reading[Check the *calibrated* dial.]";
            let placement = format!("Inspect.{atom}");
            for (source, resolves) in [
                (format!("{definition}\n\n{placement}"), true),
                (format!("{placement}\n\n{definition}"), false),
            ] {
                let document =
                    asciidoc_html5::load_with(&source, &crate::render::preview_options());
                let (paragraph, offset) = document
                    .descendant_blocks()
                    .find_map(|block| {
                        let AsciiDocBlock::Simple(paragraph) = block else {
                            return None;
                        };
                        let body = paragraph.content().original();
                        (body.data() == placement)
                            .then(|| (paragraph, body.byte_offset() + "Inspect.".len()))
                    })
                    .unwrap();
                assert_eq!(
                    run.resolves_at(paragraph.content().inlines(), offset),
                    resolves,
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn a_pasted_ui_macro_requires_ui_formatting_at_its_destination() {
        for (kind, atom) in [
            (InlineKind::Keyboard, "kbd:[Ctrl,Shift,P]"),
            (InlineKind::Button, "btn:[Apply &amp; close]"),
            (InlineKind::Menu, "menu:Tools[Display > Reset]"),
        ] {
            let run = validate_native_run(
                atom.to_owned(),
                vec![(atom.to_owned(), NativeInlineKind::Ui(kind))],
            )
            .unwrap();
            for enabled in [true, false] {
                let source = format!("Before {atom} after.");
                let options = crate::render::preview_options();
                let options = if enabled {
                    options.set_default("experimental")
                } else {
                    options
                };
                let document = asciidoc_html5::load_with(&source, &options);
                let AsciiDocBlock::Simple(paragraph) = document.child_blocks().next().unwrap()
                else {
                    panic!("{source}");
                };
                assert_eq!(
                    run.resolves_at(paragraph.content().inlines(), "Before ".len()),
                    enabled,
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn pasted_literals_and_entities_require_exact_source_spans_and_output() {
        let literal = "pass:specialchars[*A* <B>]";
        let phrase = format!("{literal} at 20&deg;C with 12&#160;mm");
        let run = validate_native_run(
            phrase.clone(),
            vec![
                (literal.into(), NativeInlineKind::Literal("*A* <B>".into())),
                ("&deg;".into(), NativeInlineKind::Character("°".into())),
                ("&#160;".into(), NativeInlineKind::Character("\u{a0}".into())),
            ],
        )
        .unwrap();
        for (prefix, allowed) in [("", true), ("[subs=\"none\"]\n", false)] {
            let source = format!("{prefix}Use {phrase} here.");
            let document = asciidoc_html5::load_with(&source, &crate::render::preview_options());
            let AsciiDocBlock::Simple(paragraph) = document.child_blocks().next().unwrap() else {
                panic!("{source}");
            };
            let start = paragraph.content().original().byte_offset() + "Use ".len();
            assert_eq!(run.resolves_at(paragraph.content().inlines(), start), allowed);
        }
        for unsafe_source in [literal, "pass:[<strong>different</strong>]"] {
            assert!(validate_native_run(
                unsafe_source.into(),
                vec![(unsafe_source.into(), NativeInlineKind::Literal("different".into()))],
            ).is_none());
        }
    }

    #[test]
    fn special_character_paste_requires_the_complete_resolved_value_at_each_position() {
        let phrase = "12{nbsp}mm at 20{deg}C";
        let run = validate_native_run(
            phrase.to_owned(),
            vec![
                ("{nbsp}".into(), NativeInlineKind::Symbol("\u{a0}")),
                ("{deg}".into(), NativeInlineKind::Symbol("°")),
            ],
        )
        .unwrap();
        for (prefix, allowed) in [("", true), ("[subs=\"normal,-attributes\"]\n", false)] {
            let source = format!("{prefix}Use {phrase} here.");
            let document = asciidoc_html5::load_with(&source, &crate::render::preview_options());
            let AsciiDocBlock::Simple(paragraph) = document.child_blocks().next().unwrap() else {
                panic!("{source}");
            };
            let start = paragraph.content().original().byte_offset() + "Use ".len();
            assert_eq!(run.resolves_at(paragraph.content().inlines(), start), allowed);
            assert!(!run.resolves_at(paragraph.content().inlines(), start + 1));
        }
        assert!(validate_native_run(
            "{deg}".into(),
            vec![("{deg}".into(), NativeInlineKind::Symbol("+"))],
        ).is_none());
    }

    #[test]
    fn a_pasted_attribute_reference_keeps_its_contextual_substitution() {
        let atom = "{part-name}";
        let run = validate_native_run(
            atom.to_owned(),
            vec![(
                atom.to_owned(),
                NativeInlineKind::AttributeReference("part-name".into()),
            )],
        )
        .unwrap();
        let source = concat!(
            "= Guide\n:part-name: Bench gauge\n\n",
            "Use {part-name} here.\n\n:part-name: Test valve\n\n",
            "Use {part-name} here.\n\n[subs=\"normal,-attributes\"]\nUse {part-name} here.\n",
        );
        let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
        let paragraphs: Vec<_> = document
            .descendant_blocks()
            .filter_map(|block| match block {
                AsciiDocBlock::Simple(paragraph) => Some(paragraph),
                _ => None,
            })
            .collect();
        let resolves: Vec<_> = paragraphs
            .iter()
            .map(|paragraph| {
                let offset = paragraph.content().original().byte_offset() + "Use ".len();
                run.resolves_at(paragraph.content().inlines(), offset)
            })
            .collect();
        assert_eq!(resolves, [true, true, false]);
    }

    #[test]
    fn repeated_controls_require_the_exact_kind_order_and_context_of_every_token() {
        let button = || {
            (
                "btn:[Apply]".into(),
                NativeInlineKind::Ui(InlineKind::Button),
            )
        };
        let field = || {
            (
                "{part-name}".into(),
                NativeInlineKind::AttributeReference("part-name".into()),
            )
        };
        let phrase = "btn:[Apply] *twice* for {part-name} then btn:[Apply]";
        let run = validate_native_run(phrase.into(), vec![button(), field(), button()]).unwrap();
        assert!(validate_native_run(phrase.into(), vec![button(), field()]).is_none());
        assert!(validate_native_run(phrase.into(), vec![button(), button(), field()]).is_none());
        assert!(
            validate_native_run(
                format!("{phrase} link:guide.html[Extra]"),
                vec![button(), field(), button()]
            )
            .is_none()
        );
        let before = "Mätning ";
        let source = format!("{before}{phrase}.");
        for (ui, attributes, accepted) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
        ] {
            let mut options = crate::render::preview_options();
            if ui {
                options = options.set_default("experimental");
            }
            if attributes {
                options = options.attribute("part-name", "Gauge");
            }
            let doc = asciidoc_html5::load_with(&source, &options);
            let Some(AsciiDocBlock::Simple(paragraph)) = doc.child_blocks().next() else {
                panic!("{source}");
            };
            let nodes = paragraph.content().inlines();
            assert_eq!(run.resolves_at(nodes, before.len()), accepted);
            assert!(!run.resolves_at(nodes, before.len() + 1));
        }
    }

    #[test]
    fn an_inline_image_and_an_icon_cannot_substitute_for_one_another() {
        let image = "image:dial.png[Dial,20,20]";
        let icon = "icon:check[alt=Checked]";
        let source = format!("{image} and {icon}");
        let run = validate_native_run(
            source.clone(),
            vec![
                (image.into(), NativeInlineKind::Image),
                (icon.into(), NativeInlineKind::Icon),
            ],
        )
        .unwrap();
        assert!(run.single_image().is_none());
        assert!(
            validate_native_run(
                source,
                vec![
                    (image.into(), NativeInlineKind::Image),
                    (icon.into(), NativeInlineKind::Image),
                ]
            )
            .is_none()
        );
    }

    #[test]
    fn plain_text_never_introduces_document_markup() {
        assert_eq!(
            plain_blocks("= Label\r\n* literal\r\n\r\nKeep {x}."),
            "&#61; Label +\n&#42; literal\n\nKeep &#123;x&#125;."
        );
        let html = plain_inline_html("<name>\nAgain");
        assert!(html.contains("&lt;"));
        assert!(html.contains("<br "));
        assert!(!html.contains("<name>"));
    }

    #[test]
    fn link_targets_are_restricted_to_supported_destinations() {
        assert!(safe_href("https://example.com/a?q=b&c").is_some());
        assert!(safe_href("../guide.html#topic").is_some());
        assert!(safe_href("#topic").is_some());
        for href in [
            "javascript:alert(1)",
            "data:text/html,test",
            "java\nscript:test",
            "file:///example",
        ] {
            assert!(safe_href(href).is_none(), "{href}");
        }
    }

    #[test]
    fn figure_assets_accept_image_paths_and_sniff_passive_embedded_formats() {
        const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAGCAIAAABxZ0isAAAAEUlEQVR4nGMQ852EFTEMpAQAX2kt8fDq9f8AAAAASUVORK5CYII=";
        for allowed in [PNG, "images/guide.png", "https://example.test/gauge.jpg"] {
            assert_eq!(safe_figure_image(allowed).as_deref(), Some(allowed));
        }
        for rejected in [
            "javascript:alert(1)",
            "file:///private/guide.png",
            "data:image/svg+xml;base64,PHN2Zy8+",
            "data:image/png;base64,PHN2Zy8+",
            "data:image/png;base64,iVBORw0KGgo===",
            "images/{file}.png",
        ] {
            assert!(safe_figure_image(rejected).is_none(), "{rejected}");
        }
    }

    #[test]
    fn adjacent_and_mixed_lists_keep_their_structure() {
        let paragraph = |text| Block::Paragraph(plain_line(text));
        let paste = Paste {
            blocks: vec![
                Block::List {
                    ordered: true,
                    metadata: String::new(),
                    items: vec![
                        vec![
                            paragraph("first"),
                            Block::List {
                                ordered: false,
                                metadata: String::new(),
                                items: vec![vec![paragraph("nested")]],
                            },
                        ],
                        vec![paragraph("second")],
                    ],
                },
                Block::List {
                    ordered: false,
                    metadata: String::new(),
                    items: vec![vec![paragraph("separate")]],
                },
            ],
        };
        assert!(paste.inline_html().is_none());
        let source = paste.block_source();
        let html = asciidoc_html5::convert(&source);
        assert_eq!(html.matches("<ol").count(), 1, "{source}");
        assert_eq!(html.matches("<ul").count(), 2, "{source}");
        assert!(html.contains("<p>nested</p>"), "{html}");
    }

    #[test]
    fn pasted_script_spaces_and_nonbreaking_units_have_distinct_source() {
        let line = [
            Piece::Text {
                text: "12\u{a0}mm".into(),
                style: Style::default(),
            },
            Piece::Text {
                text: "upper limit".into(),
                style: Style { sup: true, ..Style::default() },
            },
            Piece::Text {
                text: "lower limit".into(),
                style: Style { sub: true, ..Style::default() },
            },
        ];
        assert_eq!(
            source_line(&line),
            "12&#160;mm^upper&#32;limit^~lower&#32;limit~"
        );
        assert!(html_line(&line).contains("data-edit-inline-source=\"&amp;#160;\""));
    }

    #[test]
    fn paste_translates_only_supported_link_options_once_per_anchor() {
        let href = "guide.html";
        let options = LinkOptions::new(
            href,
            "reference".into(),
            "Service manual".into(),
            "NOOPENER custom nofollow",
        )
        .unwrap();
        let style = Style {
            link: Some(href.into()),
            link_options: Some(Rc::new(options)),
            ..Style::default()
        };
        let line = [
            Piece::Text {
                text: "Open".into(),
                style: Style { bold: true, ..style.clone() },
            },
            Piece::Text { text: " guide".into(), style },
        ];
        assert_eq!(
            source_line(&line),
            r#"link:guide.html[**Open** guide,window=reference,title=Service manual,opts="nofollow,noopener"]"#
        );
        let html = html_line(&line);
        assert_eq!(html.matches("<a ").count(), 1);
        assert!(html.contains(r#"title="Service manual""#));
        assert!(html.contains(r#"rel="noopener nofollow""#));
        assert!(html.contains(inline::LINK_LABEL_SUFFIX));
        assert!(!html.contains("custom"));
        assert!(LinkOptions::new(href, "outside]".into(), String::new(), "").is_none());
    }

    #[test]
    fn clipboard_link_spans_styles_but_ends_at_the_next_anchor_or_break() {
        let linked = |anchor, value: &str, bold, italic| Piece::Text {
            text: value.into(),
            style: Style {
                link: Some("guide.html".into()),
                anchor,
                bold,
                italic,
                ..Style::default()
            },
        };
        let line = [
            linked(1, "Quick ", true, false),
            linked(1, "start", false, false),
            linked(1, " guide ", false, true),
            linked(2, "Option", false, true),
            Piece::Break,
            linked(2, "Next", false, false),
        ];
        assert_eq!(
            source_line(&line),
            "link:guide.html[**Quick** start __guide__] link:guide.html[__Option__] +\nlink:guide.html[Next]"
        );
        let html = html_line(&line);
        assert_eq!(html.matches("<a href=\"guide.html\">").count(), 3);
        assert!(html.contains("Quick</strong> start <em"));
        assert!(html.contains("guide</em></a> <a href="));
    }

    #[test]
    fn formatted_prose_renders_supported_marks_and_links() {
        let pieces = [
            Piece::Text {
                text: "Strong and italic ".into(),
                style: Style {
                    bold: true,
                    italic: true,
                    ..Style::default()
                },
            },
            Piece::Text {
                text: "[Link]".into(),
                style: Style {
                    link: Some("https://example.com".into()),
                    ..Style::default()
                },
            },
        ];
        let source = source_line(&pieces);
        let rendered = asciidoc_html5::convert(&source);
        assert!(
            rendered.contains("<strong>") && rendered.contains("<em>"),
            "{source}: {rendered}"
        );
        assert!(
            rendered.contains("<a href=\"https://example.com\">&#91;Link&#93;</a>"),
            "{source}: {rendered}"
        );
    }
}
