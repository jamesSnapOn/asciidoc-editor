//! Source-backed editing for displayed STEM equations.

use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc, sync::LazyLock};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock},
    content::SubstitutionGroup,
    document::InterpretedValue,
    inlines::{InlineNode, Stem, StemNotation},
};
use regex::Regex;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Element, HtmlImageElement, Node, Text};

use crate::{
    block_properties, document_settings,
    render::{SourceLocations, preview_options},
    source::LineRange,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EquationNotation {
    #[default]
    AsciiMath,
    LaTeX,
}

impl EquationNotation {
    fn style(self) -> &'static str {
        match self {
            Self::AsciiMath => "asciimath",
            Self::LaTeX => "latexmath",
        }
    }

    fn named(value: &str) -> Option<Self> {
        match value {
            "asciimath" => Some(Self::AsciiMath),
            "latexmath" | "latex" | "tex" => Some(Self::LaTeX),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EquationAlignment {
    #[default]
    Default,
    Left,
    Center,
    Right,
}

impl EquationAlignment {
    fn name(self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    fn from_role(role: &str) -> Option<Self> {
        match role {
            "text-left" => Some(Self::Left),
            "text-center" => Some(Self::Center),
            "text-right" => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EquationProperties {
    pub(crate) notation: EquationNotation,
    pub(crate) expression: String,
    pub(crate) alignment: EquationAlignment,
    pub(crate) title: String,
}

const UNMAPPED: &str = "This equation does not map unambiguously to editable source.";

#[derive(Clone, PartialEq, Eq)]
struct CanvasFormula {
    notation: EquationNotation,
    expression: String,
    layout: &'static str,
}

#[derive(Clone, Default)]
pub(crate) struct CanvasMath {
    cache: Rc<RefCell<VecDeque<(CanvasFormula, String)>>>,
}

impl CanvasMath {
    pub(crate) fn decorate(&self, content: &Element, source: &str) {
        let Ok(elements) = content.query_selector_all(
            "[data-edit-inline-macro][aria-label='Equation'], .stemblock[data-edit-equation]",
        ) else {
            return;
        };
        if elements.length() == 0 {
            return;
        }
        let document = asciidoc_html5::load_with(source, &preview_options());
        if !matches!(
            document.attribute_value("stem"),
            InterpretedValue::Set | InterpretedValue::Value(_)
        ) {
            return;
        }
        let pending: Vec<_> = (0..elements.length())
            .filter_map(|index| {
                let element: Element = elements.item(index)?.unchecked_into();
                if let Some(raw) = element.get_attribute(crate::inline::PROTECTED_SOURCE) {
                    let formula = inline_formula(&raw, &element.text_content()?)?;
                    Some((element, formula))
                } else {
                    let line = element.get_attribute("data-edit-line")?.parse().ok()?;
                    let properties = locate(&document, source, line).ok()?.properties;
                    let target = element.query_selector(":scope > .content").ok()??;
                    Some((
                        target,
                        CanvasFormula {
                            notation: properties.notation,
                            expression: properties.expression,
                            layout: "display",
                        },
                    ))
                }
            })
            .collect();
        if pending.is_empty() {
            return;
        }
        let renderer = self.clone();
        spawn_local(async move {
            for (host, formula) in pending {
                if !host.is_connected() {
                    continue;
                }
                if let Some(url) = renderer.image(&formula).await {
                    show_equation(&host, &formula, &url).await;
                }
            }
        });
    }

    /// Finds the equations on a page that can't be edited, notes the source of
    /// each on it, and gives back the work that draws them. Until that is done
    /// a reader sees the source.
    ///
    /// Only for a document that has turned equations on, and after
    /// [`crate::compare::note_sources`].
    pub(crate) fn decorate_read_only(&self, content: &Element) -> impl Future<Output = ()> + use<> {
        let mut pending = Vec::new();
        if let Ok(found) = content.query_selector_all(".stemblock > .content") {
            for index in 0..found.length() {
                let Some(host) = found.item(index) else {
                    continue;
                };
                let text = host.text_content().unwrap_or_default();
                let mut formulas = delimited(text.trim());
                let one = formulas.next();
                if let Some((_, mut formula)) =
                    one.filter(|(all, _)| *all == (0..text.trim().len()))
                {
                    formula.layout = "display";
                    pending.push((host.unchecked_into::<Element>(), formula));
                }
            }
        }
        let mut texts = Vec::new();
        equation_texts(content, &mut texts);
        for text in texts {
            let source = text.data();
            // From the last, so that the places of the others stay.
            for (range, formula) in delimited(&source).collect::<Vec<_>>().into_iter().rev() {
                if let Some(host) = own_element(&text, &source, range) {
                    pending.push((host, formula));
                }
            }
        }
        let renderer = self.clone();
        async move {
            for (host, formula) in pending {
                if host.is_connected()
                    && let Some(url) = renderer.image(&formula).await
                {
                    show_equation(&host, &formula, &url).await;
                }
            }
        }
    }

    async fn image(&self, formula: &CanvasFormula) -> Option<String> {
        let cached = self
            .cache
            .borrow()
            .iter()
            .find_map(|(key, value)| (key == formula).then(|| value.clone()));
        if cached.is_some() {
            return cached;
        }
        let url = crate::pdf_preview::render_equation(
            &formula.expression,
            formula.notation.style(),
            formula.layout,
        )
        .await
        .ok()?;
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= 64 {
            cache.pop_front();
        }
        cache.push_back((formula.clone(), url.clone()));
        Some(url)
    }
}

/// The equations in a text of the page, between the signs that the converter
/// writes around them, and where they stand with those signs.
fn delimited(text: &str) -> impl Iterator<Item = (Range<usize>, CanvasFormula)> {
    static EQUATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)\\\$(.+?)\\\$|\\\((.+?)\\\)|\\\[(.+?)\\\]").expect("equations")
    });
    EQUATION.captures_iter(text).filter_map(|found| {
        let forms = [
            (EquationNotation::AsciiMath, "inline"),
            (EquationNotation::LaTeX, "inline"),
            (EquationNotation::LaTeX, "display"),
        ];
        let (expression, (notation, layout)) = (1..)
            .zip(forms)
            .find_map(|(group, form)| Some((found.get(group)?, form)))?;
        let formula = CanvasFormula {
            notation,
            expression: expression.as_str().trim().to_owned(),
            layout,
        };
        (!formula.expression.is_empty()).then(|| (found.get(0).unwrap().range(), formula))
    })
}

/// The texts on a page that can hold equations. In code the signs around one
/// are a part of the code.
fn equation_texts(element: &Element, texts: &mut Vec<Text>) {
    let mut next = element.first_child();
    while let Some(node) = next {
        next = node.next_sibling();
        if node.node_type() == Node::TEXT_NODE {
            let text: &Text = node.unchecked_ref();
            if text.data().contains('\\') {
                texts.push(text.clone());
            }
        } else if node.node_type() == Node::ELEMENT_NODE {
            let child: &Element = node.unchecked_ref();
            let code = ["pre", "code", "script", "style", "textarea", "noscript"];
            let passed = code.contains(&child.local_name().as_str())
                || child.has_attribute(crate::compare::SOURCE);
            if !passed {
                equation_texts(child, texts);
            }
        }
    }
}

/// Puts a part of a text in an element that has the part as its source.
fn own_element(text: &Text, source: &str, part: Range<usize>) -> Option<Element> {
    let units = |text: &str| text.encode_utf16().count() as u32;
    let host = text.owner_document()?.create_element("span").ok()?;
    host.set_attribute(crate::compare::SOURCE, &source[part.clone()])
        .ok()?;
    let after = text.split_text(units(&source[..part.end])).ok()?;
    if after.length() == 0 {
        after.remove();
    }
    let equation = text.split_text(units(&source[..part.start])).ok()?;
    let parent = equation.parent_node()?;
    parent.replace_child(&host, &equation).ok()?;
    host.append_child(&equation).ok()?;
    if text.length() == 0 {
        text.remove();
    }
    Some(host)
}

fn inline_formula(source: &str, fallback: &str) -> Option<CanvasFormula> {
    let fields = crate::inline_authoring::parse(source)?;
    if fields.kind != crate::inline_authoring::InlineKind::Equation {
        return None;
    }
    let notation = EquationNotation::named(&fields.secondary).or_else(|| {
        if fallback.starts_with(r"\(") {
            Some(EquationNotation::LaTeX)
        } else if fallback.starts_with(r"\$") {
            Some(EquationNotation::AsciiMath)
        } else {
            None
        }
    })?;
    Some(CanvasFormula {
        notation,
        expression: fields.primary,
        layout: "inline",
    })
}

async fn show_equation(host: &Element, formula: &CanvasFormula, url: &str) {
    let Some(document) = host.owner_document() else {
        return;
    };
    let (Ok(image), Ok(fallback)) = (
        document.create_element("img"),
        document.create_element("span"),
    ) else {
        return;
    };
    let image: HtmlImageElement = image.unchecked_into();
    image.set_alt(&formula.expression);
    image.set_draggable(false);
    let _ = image.set_attribute("data-math-preview", formula.layout);
    image.set_src(url);
    if JsFuture::from(image.decode()).await.is_err() || !host.is_connected() {
        return;
    }
    // Keep the readable fallback until a complete graphic is available. The
    // source token and editing host are left in place for editing and undo.
    let _ = fallback.set_attribute("hidden", "");
    while let Some(node) = host.first_child() {
        if fallback.append_child(&node).is_err() {
            return;
        }
    }
    let _ = host.append_child(&fallback);
    let _ = host.append_child(&image);
}

/// The embedded HTML converter writes an inline equation as a delimited text
/// run. Project that exact run back onto the macro, leaving neighboring text
/// and formatting independently editable.
pub(crate) fn inline_preview_text(stem: &Stem<'_>) -> Option<String> {
    if stem.subs != SubstitutionGroup::Stem
        || !matches!(stem.children.as_slice(), [InlineNode::Text { .. }])
    {
        return None;
    }
    let text = stem.source_text.as_deref().unwrap_or(&stem.value);
    let (open, close) = match stem.notation {
        StemNotation::AsciiMath => (r"\$", r"\$"),
        StemNotation::LatexMath => (r"\(", r"\)"),
    };
    Some(format!("{open}{text}{close}"))
}

pub(crate) fn read(source: &str, line: usize) -> Result<EquationProperties, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    Ok(locate(&document, source, line)?.properties)
}

/// Returns the complete authored block, including its metadata and fences.
pub(crate) fn range(source: &str, line: usize) -> Option<LineRange> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    locate(&document, source, line)
        .ok()
        .map(|equation| equation.range)
}

/// Adds the header switch required by MathJax-aware HTML profiles, while
/// retaining any already configured default notation.
pub(crate) fn enable_stem(source: &str) -> Result<String, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    if matches!(
        document.attribute_value("stem"),
        InterpretedValue::Set | InterpretedValue::Value(_)
    ) {
        return Ok(source.into());
    }
    document_settings::change_attribute(source, "stem", document_settings::AttributeChange::Set(""))
}

/// Builds an explicitly typed equation. The caller can enable STEM in the
/// containing document before insertion.
pub(crate) fn build(properties: &EquationProperties) -> Result<String, String> {
    let properties = normalized(properties);
    validate(&properties, true)?;
    let mut source = String::new();
    if !properties.title.is_empty() {
        source.push_str(&format!(".{}\n", encode_title(&properties.title)));
    }
    let style = properties.notation.style();
    if properties.alignment == EquationAlignment::Default {
        source.push_str(&format!("[{style}]\n"));
    } else {
        source.push_str(&format!("[{style}.text-{}]\n", properties.alignment.name()));
    }
    let fence = compatible_fence("++++", &properties.expression);
    source.push_str(&format!("{fence}\n{}\n{fence}", properties.expression));
    verify(&source, 1, &properties)?;
    Ok(source)
}

/// Inserts a new equation after a complete source block, or at the end of
/// the document when no block is selected.
pub(crate) fn insert(
    source: &str,
    after: Option<usize>,
    properties: &EquationProperties,
) -> Result<(String, usize), String> {
    let markup = build(properties)?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let after = after.unwrap_or(lines.len());
    if after > lines.len() || (after == 0 && !lines.is_empty()) {
        return Err("Choose an existing block near the new equation.".into());
    }
    let at = lines[..after].iter().map(|line| line.len()).sum();
    let (before, remaining) = source.split_at(at);
    let current = after
        .checked_sub(1)
        .and_then(|index| lines.get(index))
        .copied();
    let adjacent = current
        .filter(|line| line.ends_with('\n'))
        .or_else(|| lines.iter().copied().find(|line| line.ends_with('\n')));
    let eol = if adjacent.is_some_and(|line| line.ends_with("\r\n")) {
        "\r\n"
    } else {
        "\n"
    };

    let mut inserted = before.to_owned();
    if current.is_some_and(|line| !line.trim().is_empty()) {
        if !before.ends_with('\n') {
            inserted.push_str(eol);
        }
        inserted.push_str(eol);
    }
    let line = inserted.bytes().filter(|&byte| byte == b'\n').count() + 1;
    inserted.push_str(&markup.replace('\n', eol));
    if !remaining.is_empty() || source.ends_with('\n') {
        inserted.push_str(eol);
        if remaining
            .lines()
            .next()
            .is_some_and(|line| !line.trim().is_empty())
        {
            inserted.push_str(eol);
        }
    }
    inserted.push_str(remaining);
    let updated = enable_stem(&inserted)?;
    let lines_added = updated
        .lines()
        .count()
        .saturating_sub(inserted.lines().count());
    let focus = line + lines_added;
    verify(&updated, focus, &normalized(properties))?;
    Ok((updated, focus))
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    properties: &EquationProperties,
) -> Result<(String, usize), String> {
    let options = preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let original = locate(&before, source, line)?;
    let properties = normalized(properties);
    if original.properties == properties {
        return Ok((source.into(), original.range.start));
    }
    validate(
        &properties,
        original.properties.expression != properties.expression,
    )?;
    let mut edited = source.to_owned();
    let mut focus = original.range.start;

    // Apply shared block properties before working with locations that may
    // shift if a caption or alignment attribute was added or removed.
    if original.properties.title != properties.title
        || original.properties.alignment != properties.alignment
    {
        let mut layout = block_properties::read(source, focus)?;
        if original.properties.title != properties.title {
            layout.title = encode_title(&properties.title);
        }
        if original.properties.alignment != properties.alignment {
            layout.alignment = properties.alignment.name().to_owned();
        }
        let layout = block_properties::apply(source, focus, &layout)?;
        focus = layout.focus_line.ok_or(UNMAPPED)?;
        edited = layout.source;
    }

    let intermediate = asciidoc_html5::load_with(&edited, &options);
    let located = locate(&intermediate, &edited, focus)?;
    let mut patches = Vec::new();
    if original.properties.notation != properties.notation {
        patches.push((
            notation_span(&edited, &located)?,
            properties.notation.style().to_owned(),
        ));
    }
    if original.properties.expression != properties.expression {
        let fence = compatible_fence(&edited[located.open_fence.clone()], &properties.expression);
        if fence != edited[located.open_fence.clone()] {
            patches.push((located.open_fence.clone(), fence.clone()));
            patches.push((located.close_fence.clone(), fence));
        }
        let mut expression = properties.expression.replace('\n', &located.eol);
        expression.push_str(&located.eol);
        patches.push((located.expression.clone(), expression));
    }
    focus = located.range.start;
    patches.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, value) in patches {
        edited.replace_range(range, &value);
    }
    verify(&edited, focus, &properties)?;
    Ok((edited, focus))
}

fn normalized(properties: &EquationProperties) -> EquationProperties {
    EquationProperties {
        expression: properties
            .expression
            .replace("\r\n", "\n")
            .replace('\r', "\n"),
        title: properties.title.trim().into(),
        ..properties.clone()
    }
}

fn validate(properties: &EquationProperties, expression_changed: bool) -> Result<(), String> {
    if expression_changed
        && (properties.expression.trim().is_empty() || properties.expression.contains('\0'))
    {
        return Err("Enter a mathematical expression.".into());
    }
    if properties.title.chars().any(char::is_control) {
        return Err("The equation title must fit on one line.".into());
    }
    Ok(())
}

fn verify(source: &str, line: usize, requested: &EquationProperties) -> Result<(), String> {
    if read(source, line)? != *requested {
        return Err("The document did not recognize the requested equation settings.".into());
    }
    Ok(())
}

struct Located {
    range: LineRange,
    properties: EquationProperties,
    authored_style: String,
    metadata: Range<usize>,
    open_fence: Range<usize>,
    close_fence: Range<usize>,
    expression: Range<usize>,
    eol: String,
}

fn locate(document: &Document<'_>, source: &str, line: usize) -> Result<Located, String> {
    let locations = SourceLocations::new(document, source);
    let physical: Vec<_> = source
        .split_inclusive('\n')
        .scan(0, |offset, text| {
            let start = *offset;
            *offset += text.len();
            Some(start..*offset)
        })
        .collect();
    let mut candidates = document.descendant_blocks().filter_map(|block| {
        let Block::RawDelimited(raw) = block else {
            return None;
        };
        if block.raw_context().as_ref() != "stem" {
            return None;
        }
        let range = locations.range(block.span())?;
        if !(range.start..=range.end).contains(&line) {
            return None;
        }
        let authored_style = block.declared_style()?.to_owned();
        let explicit = EquationNotation::named(&authored_style)
            .or_else(|| EquationNotation::named(block.attrlist()?.nth_attribute(2)?.value()));
        let notation = explicit
            .or_else(|| match document.attribute_value("stem") {
                InterpretedValue::Value(value) => EquationNotation::named(&value),
                _ => None,
            })
            .unwrap_or_default();
        let start = physical.get(range.start.checked_sub(1)?)?.start;
        let closing = physical.get(range.end.checked_sub(1)?)?;
        let close_fence = token_range(source, closing);
        let fence = &source[close_fence.clone()];
        if fence.len() < 4 || !fence.bytes().all(|byte| byte == b'+') {
            return None;
        }
        let opening = physical
            .get(range.start - 1..range.end - 1)?
            .iter()
            .find(|candidate| source[(*candidate).clone()].trim() == fence)?;
        let open_fence = token_range(source, opening);
        let expression = opening.end..closing.start;
        let raw_expression = &source[expression.clone()];
        // Matching both the physical range and the parser content prevents
        // edits across include, conditional, and generated-source boundaries.
        let parsed = raw.content().original().data().replace("\r\n", "\n");
        if raw_expression.replace("\r\n", "\n").trim_end_matches('\n')
            != parsed.trim_end_matches('\n')
        {
            return None;
        }
        let view = raw_expression
            .strip_suffix("\r\n")
            .or_else(|| raw_expression.strip_suffix('\n'))
            .unwrap_or(raw_expression);
        let alignment = block
            .roles()
            .iter()
            .find_map(|role| EquationAlignment::from_role(role))
            .unwrap_or_default();
        Some(Located {
            range,
            properties: EquationProperties {
                notation,
                expression: view.replace("\r\n", "\n"),
                alignment,
                title: block.title().map(plain_title).unwrap_or_default(),
            },
            authored_style,
            metadata: start..opening.start,
            open_fence,
            close_fence,
            expression,
            eol: if source[opening.clone()].ends_with("\r\n") {
                "\r\n".into()
            } else {
                "\n".into()
            },
        })
    });
    candidates
        .next()
        .filter(|_| candidates.next().is_none())
        .ok_or_else(|| UNMAPPED.into())
}

fn token_range(source: &str, line: &Range<usize>) -> Range<usize> {
    let text = &source[line.clone()];
    let leading = text.len() - text.trim_start().len();
    let start = line.start + leading;
    start..start + text.trim().len()
}

fn compatible_fence(existing: &str, expression: &str) -> String {
    let used = |fence: &str| expression.lines().any(|line| line.trim() == fence);
    let mut fence = existing.to_owned();
    while used(&fence) {
        fence.push('+');
    }
    fence
}

fn notation_span(source: &str, located: &Located) -> Result<Range<usize>, String> {
    let mut offset = located.metadata.start;
    let mut candidates = Vec::new();
    for line in source[located.metadata.clone()].split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let trimmed = line.trim();
        let Some(attrs) = trimmed
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        else {
            continue;
        };
        let (first, rest) = attrs.split_once(',').unwrap_or((attrs, ""));
        let value = first.trim_start();
        let base = value
            .split(['.', '#', '%'])
            .next()
            .unwrap_or_default()
            .trim_end();
        if base != located.authored_style {
            continue;
        }
        let attr_start = start + (line.len() - line.trim_start().len()) + 1;
        let field_start = attr_start + (first.len() - value.len());
        let second = rest.split(',').next().unwrap_or_default();
        let named = second.trim();
        if base == "stem" && EquationNotation::named(named).is_some() {
            let second_start =
                attr_start + first.len() + 1 + second.len() - second.trim_start().len();
            candidates.push(second_start..second_start + named.len());
        } else {
            candidates.push(field_start..field_start + base.len());
        }
    }
    let [span] = candidates.as_slice() else {
        return Err(UNMAPPED.into());
    };
    Ok(span.clone())
}

fn encode_title(text: &str) -> String {
    let mut result = String::new();
    for ch in text.chars() {
        if "&*_{}`#^~+<>=[]".contains(ch) {
            result.push_str(&format!("&#{};", u32::from(ch)));
        } else {
            result.push(ch);
        }
    }
    result
}

fn plain_title(rendered: &str) -> String {
    static TAGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<[^<>]+>").expect("rendered title tags"));
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(?:#(\d+)|(amp|quot|apos|lt|gt));").expect("HTML entities"));
    let text = TAGS.replace_all(rendered, "");
    ENTITY
        .replace_all(&text, |matched: &regex::Captures<'_>| {
            match matched.get(2).map(|name| name.as_str()) {
                Some("amp") => "&".into(),
                Some("quot") => "\"".into(),
                Some("apos") => "'".into(),
                Some("lt") => "<".into(),
                Some("gt") => ">".into(),
                _ => matched
                    .get(1)
                    .and_then(|digits| digits.as_str().parse().ok())
                    .and_then(char::from_u32)
                    .map_or_else(|| matched[0].to_owned(), |ch| ch.to_string()),
            }
        })
        .trim()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equations_are_found_between_their_signs() {
        let found = |text: &str| -> Vec<_> {
            let found = delimited(text).map(|(range, formula)| {
                (
                    text[range].to_owned(),
                    formula.notation,
                    formula.expression,
                    formula.layout,
                )
            });
            found.collect()
        };
        let (ascii, latex) = (EquationNotation::AsciiMath, EquationNotation::LaTeX);
        assert_eq!(
            found("Så \\$x^2\\$ och \\(\\frac{a}{b}\\), $5 or (this) \\[ y \\]."),
            [
                ("\\$x^2\\$".into(), ascii, "x^2".into(), "inline"),
                (
                    "\\(\\frac{a}{b}\\)".into(),
                    latex,
                    "\\frac{a}{b}".into(),
                    "inline"
                ),
                ("\\[ y \\]".into(), latex, "y".into(), "display"),
            ]
        );
        assert_eq!(found("An open \\$x and \\(y"), []);
        assert_eq!(found("Empty \\( \\)"), []);
    }

    #[test]
    fn sends_default_and_explicit_inline_notations_without_rewriting_the_expression() {
        let implicit = inline_formula(r"stem:[\frac{a}{b}]", r"\(\frac{a}{b}\)").unwrap();
        assert_eq!(implicit.notation, EquationNotation::LaTeX);
        assert_eq!(implicit.expression, r"\frac{a}{b}");
        let explicit = inline_formula("asciimath:[sqrt(4) = 2]", r"\$sqrt(4) = 2\$").unwrap();
        assert_eq!(explicit.notation, EquationNotation::AsciiMath);
        assert_eq!(explicit.expression, "sqrt(4) = 2");
        assert!(inline_formula("image:graphic.svg[Drawing]", "Drawing").is_none());
    }

    #[test]
    fn builds_a_titled_aligned_latex_block_and_renders_the_stem_container() {
        let value = EquationProperties {
            notation: EquationNotation::LaTeX,
            expression: r"\frac{a}{b} < 1".into(),
            alignment: EquationAlignment::Right,
            title: "Ratio & limit".into(),
        };
        let source = build(&value).unwrap();
        assert_eq!(
            source,
            ".Ratio &#38; limit\n[latexmath.text-right]\n++++\n\\frac{a}{b} < 1\n++++"
        );
        let html = asciidoc_html5::convert(&source);
        assert!(html.contains("class=\"stemblock text-right\""), "{html}");
        assert!(html.contains(r"\frac{a}{b} &lt; 1"), "{html}");
        assert_eq!(read(&source, 1).unwrap(), value);
    }

    #[test]
    fn reads_the_document_default_and_a_second_positional_override() {
        let source = "= Math\n:stem: latexmath\n\n[stem]\n++++\nC = \\alpha\n++++\n\n[stem,asciimath]\n++++\nsqrt(4) = 2\n++++\n";
        assert_eq!(read(source, 4).unwrap().notation, EquationNotation::LaTeX);
        assert_eq!(
            read(source, 9).unwrap().notation,
            EquationNotation::AsciiMath
        );
    }

    #[test]
    fn edits_the_expression_and_positional_notation_without_touching_neighboring_bytes() {
        let source = "= Math\r\n:stem: latexmath\r\n\r\n[#ratio.special]\r\n.Equation\r\n[stem,asciimath,custom=\"a,b\"]\r\n++++\r\nsqrt(4) = 2\r\n++++\r\n\r\nAfter.\r\n";
        assert_eq!(range(source, 8), Some(LineRange { start: 4, end: 9 }));
        let mut properties = read(source, 4).unwrap();
        properties.notation = EquationNotation::LaTeX;
        properties.expression = "\\sqrt{4} = 2\n \\quad {a+b}".into();
        let (edited, focus) = apply(source, 4, &properties).unwrap();
        assert_eq!(focus, 4);
        assert_eq!(
            edited,
            source
                .replace("stem,asciimath", "stem,latexmath")
                .replace("sqrt(4) = 2", "\\sqrt{4} = 2\r\n \\quad {a+b}")
        );
        assert_eq!(read(&edited, focus).unwrap(), properties);
    }

    #[test]
    fn changes_layout_without_replacing_the_equation_or_its_id() {
        let source = "= Math\n\n[#ratio]\n.Old\n[asciimath.text-left.custom,subs=\"specialchars\"]\n++++\nsqrt(4) = 2\n++++\n\nAfter.\n";
        let mut properties = read(source, 3).unwrap();
        properties.alignment = EquationAlignment::Center;
        properties.title = "New <ratio>".into();
        let (edited, line) = apply(source, 3, &properties).unwrap();
        assert!(edited.contains("[#ratio]"));
        assert!(edited.contains("subs=\"specialchars\""));
        assert!(edited.contains("[role=\"custom text-center\"]"));
        assert!(edited.ends_with("++++\nsqrt(4) = 2\n++++\n\nAfter.\n"));
        assert_eq!(read(&edited, line).unwrap(), properties);
    }

    #[test]
    fn chooses_a_longer_fence_when_the_expression_contains_four_pluses() {
        let source = "[asciimath]\n++++\na = 1\n++++\n";
        let mut properties = read(source, 1).unwrap();
        properties.expression = "a = 1\n++++\nb = 2".into();
        let (edited, _) = apply(source, 1, &properties).unwrap();
        assert_eq!(edited, "[asciimath]\n+++++\na = 1\n++++\nb = 2\n+++++\n");
    }

    #[test]
    fn enabling_stem_keeps_the_existing_notation_and_preserves_a_header() {
        let source = "= Math\r\nAda Lovelace\r\n\r\nBody.\r\n";
        assert_eq!(
            enable_stem(source).unwrap(),
            "= Math\r\nAda Lovelace\r\n:stem:\r\n\r\nBody.\r\n"
        );
        let latex = "= Math\n:stem: latexmath\n\nBody.\n";
        assert_eq!(enable_stem(latex).unwrap(), latex);
    }

    #[test]
    fn inserts_after_an_equation_without_normalizing_the_existing_document() {
        let source = "= Math\r\n\r\n[asciimath]\r\n++++\r\na = 1\r\n++++\r\n\r\nAfter.\r\n";
        let properties = EquationProperties {
            expression: "b = 2".into(),
            ..EquationProperties::default()
        };
        let (updated, focus) = insert(source, Some(6), &properties).unwrap();
        assert_eq!(focus, 9);
        assert_eq!(
            updated,
            "= Math\r\n:stem:\r\n\r\n[asciimath]\r\n++++\r\na = 1\r\n++++\r\n\r\n[asciimath]\r\n++++\r\nb = 2\r\n++++\r\n\r\nAfter.\r\n"
        );
        assert_eq!(read(&updated, focus).unwrap(), properties);
    }
}
