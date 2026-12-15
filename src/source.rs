//! Line-addressed edits on the AsciiDoc source.
//!
//! Every block in the rendered document carries the line it came from, so an
//! edit made through the rich-text surface is expressed as "replace these
//! source lines with this text". Keeping that translation here — away from the
//! DOM — makes it testable.

use std::{collections::BTreeMap, ops::Range};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks},
    document::InterpretedValue,
};

use crate::render::SourceLocations;

/// A 1-based, inclusive range of source lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineRange {
    pub start: usize,
    pub end: usize,
}

impl LineRange {
    pub fn single(line: usize) -> Self {
        Self {
            start: line,
            end: line,
        }
    }

    pub fn line_count(&self) -> usize {
        self.end + 1 - self.start
    }
}

/// The lines of the block's own content, beginning at or below `start`.
///
/// A block's recorded line points at the first line attached to it, which may
/// be a title or an attribute list rather than its content; those are skipped.
/// The content then runs to the next blank line or the end of the document,
/// which is the span the rich-text surface replaces when the block is edited.
pub fn paragraph_range(src: &str, start: usize) -> LineRange {
    let mut start = start;

    while is_attached(&text_of(src, LineRange::single(start))) {
        start += 1;
    }

    let mut end = start;
    for (index, line) in src.lines().enumerate().skip(start) {
        if line.trim().is_empty() || is_delimiter(line) {
            break;
        }
        end = index + 1;
    }

    LineRange { start, end }
}

/// Block styles that carry an attribution.
pub const ATTRIBUTED: [&str; 2] = ["quote", "verse"];

/// The style and author of a `[quote,Someone]` line.
///
/// Returns `None` for anything carrying more — a citation, a named attribute
/// — since rewriting from a style and an author alone would drop it.
pub fn attribution(line: &str) -> Option<(&'static str, String)> {
    let inside = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (style, author) = inside.split_once(',')?;

    if author.contains(',') || author.contains('=') {
        return None;
    }

    let style = ATTRIBUTED
        .iter()
        .copied()
        .find(|known| *known == style.trim())?;

    Some((style, author.trim().to_string()))
}

/// Writes an attribution line back.
pub fn with_attribution(style: &str, author: &str) -> String {
    format!("[{style},{}]", author.replace(']', "\\]").trim())
}

/// Rewrites an attribution without changing the existing attribute spacing.
pub fn replace_attribution(line: &str, style: &str, author: &str) -> String {
    let Some((_, original)) = attribution(line) else {
        return with_attribution(style, author);
    };
    if original.is_empty() {
        return with_attribution(style, author);
    }
    let Some((before, fields)) = line.split_once(',') else {
        return with_attribution(style, author);
    };
    let leading = fields.len() - fields.trim_start().len();
    let value_end = leading + original.len();
    format!(
        "{before},{}{}{}",
        &fields[..leading],
        author.replace(']', "\\]").trim(),
        &fields[value_end..],
    )
}

/// Whether the line opens or closes a delimited block.
///
/// A paragraph stops at one of these as surely as at a blank line: what
/// follows belongs to another block.
pub fn is_delimiter(line: &str) -> bool {
    let line = line.trim_end();

    if line == "|===" || line == "!===" || line == "--" {
        return true;
    }

    let Some(first) = line.chars().next() else {
        return false;
    };

    matches!(first, '-' | '=' | '_' | '*' | '.' | '+' | '/')
        && line.len() >= 4
        && line.chars().all(|character| character == first)
}

/// Whether the line belongs to the block below it rather than being content:
/// a block title or an attribute list.
fn is_attached(line: &str) -> bool {
    is_block_title(line) || (line.starts_with('[') && line.trim_end().ends_with(']'))
}

/// Writes an image block for `target`, described by `alt`.
///
/// The target may be a path, a URL, or a `data:` URL holding the image itself.
pub fn image_macro(target: &str, alt: &str) -> String {
    format!("image::{}[{}]", target.trim(), encode_image_alt(alt))
}

/// What a lone image block points at: `assets/a.png` for
/// `image::assets/a.png[A picture]`. Anything else — an inline image, a link,
/// more than one line — has no single target to take.
pub fn image_target(text: &str) -> Option<&str> {
    let (target, _) = image_bounds(text)?;
    Some(&text[target])
}

/// The last line of a block of `text` put in below the block ending at
/// `end`, by [`insert_block`] past the blank line that closes that block.
pub fn end_after_inserting(end: usize, text: &str) -> usize {
    end + 1 + text.split('\n').count()
}

/// Schemes AsciiDoc turns into links on sight; anything else needs the macro
/// spelled out.
const LINKED_SCHEMES: [&str; 6] = [
    "http://", "https://", "ftp://", "mailto:", "irc:", "file://",
];

/// Whether AsciiDoc reads this target as a link without being told.
pub fn is_linkable(url: &str) -> bool {
    LINKED_SCHEMES.iter().any(|scheme| url.starts_with(scheme))
}

/// Writes a link to `url`, shown as `label`.
pub fn link_macro(url: &str, label: &str) -> String {
    let url = url.trim();
    let label = label.replace(']', "\\]");
    let label = label.trim();

    match is_linkable(url) {
        true => format!("{url}[{label}]"),
        false => format!("link:{url}[{label}]"),
    }
}

/// The authored target and description of a single image block macro.
pub fn image_parts(line: &str) -> Option<(String, String)> {
    let (target, attributes) = image_bounds(line)?;
    let alt = image_description(line, attributes)?.map_or_else(String::new, |description| {
        decode_image_alt(&line[description.range])
    });
    Some((line[target].to_string(), alt))
}

/// Updates the target and description while preserving the other attributes.
pub fn update_image_macro(line: &str, target: &str, alt: &str) -> Option<String> {
    let (original_target, attributes) = image_bounds(line)?;
    let target = target.trim();
    if !valid_image_target(target) {
        return None;
    }

    let mut edited = line.to_string();
    let existing = image_description(line, attributes.clone())?;
    let original_alt = existing.as_ref().map_or_else(String::new, |description| {
        decode_image_alt(&line[description.range.clone()])
    });
    if original_alt != alt.trim() {
        let replacement = encode_image_alt(alt);
        let replacement = if replacement.is_empty() {
            "\"\""
        } else {
            &replacement
        };
        if let Some(description) = existing.filter(|description| !description.keep) {
            let range = description.range;
            let raw = &line[range.clone()];
            if raw.contains(['{', '}']) && image_reference(raw.trim_matches(['"', '\''])).is_none()
            {
                return None;
            }
            edited.replace_range(range, &preserve_image_quote(replacement.to_owned(), raw));
        } else {
            // A named description overrides positional text while leaving
            // existing slots and any shorthand on the first one intact.
            let end = attributes.start + line[attributes].trim_end().len();
            edited.insert_str(end, &format!(",alt={replacement}"));
        }
    }
    edited.replace_range(original_target, target);
    Some(edited)
}

fn image_bounds(line: &str) -> Option<(Range<usize>, Range<usize>)> {
    let trimmed = line.trim();
    let body = trimmed.strip_prefix("image::")?.strip_suffix(']')?;
    let (target, attributes) = body.split_once('[')?;
    if body.contains(['\r', '\n']) || !valid_image_target(target) {
        return None;
    }
    let start = line.len() - line.trim_start().len() + "image::".len();
    let open = start + target.len();
    Some((start..open, open + 1..open + 1 + attributes.len()))
}

fn valid_image_target(target: &str) -> bool {
    !target.is_empty()
        && target == target.trim()
        && !target.contains('[')
        && !target.chars().any(char::is_control)
}

struct ImageDescription {
    range: Range<usize>,
    keep: bool,
}

fn image_description(line: &str, attributes: Range<usize>) -> Option<Option<ImageDescription>> {
    let mut named = None;
    let mut first = None;
    for (index, attr) in image_attributes(line, attributes)?.into_iter().enumerate() {
        if attr.name == Some("alt") {
            // Multiple named descriptions or an explicit unset are ambiguous.
            if named.is_some() || line[attr.value.clone()].trim_matches(['"', '\'']) == "None" {
                return None;
            }
            named = Some(ImageDescription {
                range: attr.value,
                keep: false,
            });
        } else if index == 0 && attr.name.is_none() {
            let original = &line[attr.value.clone()];
            let keep =
                !original.starts_with(['"', '\'']) && original.contains(['#', '.', '%', '=']);
            first = Some(ImageDescription {
                range: attr.value,
                keep,
            });
        }
    }
    Some(named.or(first))
}

struct ImageAttribute<'src> {
    name: Option<&'src str>,
    entry: Range<usize>,
    value: Range<usize>,
}

/// Finds the original byte spans, including blank slots and spacing. Named
/// and blank entries both consume positional slots in an image attrlist.
fn image_attributes(line: &str, attributes: Range<usize>) -> Option<Vec<ImageAttribute<'_>>> {
    let mut list = Vec::new();
    let mut start = attributes.start;
    loop {
        let remaining = &line[start..attributes.end];
        let entry = remaining.trim_start();
        let entry_start = start;
        let (name, value) =
            named_image_attribute(entry).map_or((None, entry), |(name, value)| (Some(name), value));
        let end = if let Some(quote @ (b'"' | b'\'')) = value.as_bytes().first() {
            let bytes = value.as_bytes();
            let close = (1..bytes.len()).find(|&index| {
                bytes[index] == *quote
                    && bytes[..index]
                        .iter()
                        .rev()
                        .take_while(|&&b| b == b'\\')
                        .count()
                        % 2
                        == 0
            })?;
            close + 1
        } else {
            value.find(',').unwrap_or(value.len())
        };
        let end = value[..end].trim_end().len();
        let offset = attributes.end - value.len();
        let tail = value[end..].trim_start();
        let entry_end = attributes.end - tail.len();
        list.push(ImageAttribute {
            name,
            entry: entry_start..entry_end,
            value: offset..offset + end,
        });
        if tail.is_empty() {
            return Some(list);
        }
        tail.strip_prefix(',')?;
        start = entry_end + 1;
    }
}

fn named_image_attribute(entry: &str) -> Option<(&str, &str)> {
    let first = entry.chars().next()?;
    if !first.is_ascii_alphanumeric() && first != '_' {
        return None;
    }
    let end = entry
        .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '.'))
        .unwrap_or(entry.len());
    let value = entry[end..].trim_start().strip_prefix('=')?.trim_start();
    Some((&entry[..end], value))
}

fn encode_image_alt(alt: &str) -> String {
    let mut alt = escape_image_text(alt.trim());
    if alt == "None" {
        alt = "&#78;one".into();
    }
    if alt.contains([',', '=', '#', '.', '%']) {
        format!("\"{alt}\"")
    } else {
        alt
    }
}

fn preserve_image_quote(value: String, raw: &str) -> String {
    let Some(quote @ ('"' | '\'')) = raw.chars().next() else {
        return value;
    };
    if raw.len() < 2 || !raw.ends_with(quote) {
        return value;
    }
    let text = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(&value);
    format!("{quote}{text}{quote}")
}

fn escape_image_text(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&#34;")
        .replace('\'', "&#39;")
        .replace('[', "&#91;")
        .replace('\\', "&#92;")
        .replace(']', "&#93;")
        .replace('{', "&#123;")
        .replace('}', "&#125;")
}

fn decode_image_alt(value: &str) -> String {
    let value = match value.chars().next() {
        Some(quote @ ('"' | '\'')) if value.len() > 1 && value.ends_with(quote) => {
            value[1..value.len() - 1].replace(&format!("\\{quote}"), &quote.to_string())
        }
        _ => value.to_string(),
    };
    decode_image_entities(&value)
}

pub(crate) fn decode_image_entities(value: &str) -> String {
    value
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&#46;", ".")
        .replace("&#78;one", "None")
        .replace("&#91;", "[")
        .replace("&#92;", "\\")
        .replace("&#93;", "]")
        .replace("&#123;", "{")
        .replace("&#125;", "}")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The panel filters these authored roles against the active theme's frames.
/// A theme change on its own must never overwrite roles from another theme.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TemplateFrame {
    pub(crate) roles: BTreeMap<String, FrameOrigin>,
    pub(crate) change: Option<FrameChange>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameOrigin {
    pub(crate) inherited: bool,
    pub(crate) shared: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameChange {
    pub(crate) previous: Vec<String>,
    pub(crate) selected: String,
}

impl TemplateFrame {
    pub(crate) fn copies_shared_role(&self) -> bool {
        self.change.as_ref().is_some_and(|change| {
            change.previous.iter().any(|key| self.roles.get(key).is_some_and(|origin| origin.shared))
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CaptionSequence {
    pub(crate) name: String,
    pub(crate) start: String,
    pub(crate) suffix: String,
}

impl CaptionSequence {
    fn token(&self) -> Result<String, String> {
        crate::inline_authoring::InlineKind::SequenceCounter
            .build(&self.name, &self.start, "")
            .map(|markup| markup.source)
            .map_err(str::to_owned)
    }

    /// Only recognize an authored field. An escaped brace entity in a
    /// literal prefix must never become an active counter when edited.
    pub(crate) fn read(raw: &str) -> Option<(String, Self)> {
        let raw = match raw.chars().next() {
            Some(quote @ ('"' | '\'')) => raw.strip_prefix(quote)?.strip_suffix(quote)?,
            _ => raw,
        };
        let (prefix, rest) = raw.split_once("{counter:")?;
        let (spec, suffix) = rest.split_once('}')?;
        if prefix.contains(['{', '}', '\\']) || suffix.contains(['{', '}', '\\']) {
            return None;
        }
        let (name, start) = spec.split_once(':').unwrap_or((spec, ""));
        let value = Self {
            name: name.into(),
            start: start.into(),
            suffix: decode_image_entities(suffix),
        };
        (value.token().ok()? == format!("{{counter:{spec}}}"))
            .then(|| (decode_image_entities(prefix), value))
    }

    pub(crate) fn choices(source: &str) -> Vec<String> {
        let mut names = std::collections::BTreeSet::new();
        for line in source.lines() {
            if !line.contains("caption") { continue; }
            for value in line.split("{counter:").skip(1) {
                if let Some((spec, _)) = value.split_once('}')
                    && let Some((_, field)) = Self::read(&format!("{{counter:{spec}}}"))
                {
                    names.insert(field.name);
                }
            }
        }
        names.into_iter().collect()
    }
}

/// An image's authored layout. Empty fields let the publishing profile
/// choose the value. The caption is the figure title, separate from alt text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageLayout {
    pub width: String,
    pub height: String,
    pub pdf_width: String,
    pub(crate) align_to_page: bool,
    pub scaled_width: String,
    pub print_scale: String,
    pub align: String,
    pub float: String,
    pub thumbnail: bool,
    pub(crate) template_frame: TemplateFrame,
    pub(crate) hide_print_border: bool,
    pub(crate) align_inherited: bool,
    pub(crate) float_inherited: bool,
    pub(crate) thumbnail_inherited: bool,
    pub(crate) hide_print_border_inherited: bool,
    pub(crate) has_shared_placement_roles: bool,
    pub(crate) use_current_placement_roles: bool,
    pub link: String,
    pub window: String,
    pub caption: String,
    pub caption_prefix: Option<String>,
    pub(crate) caption_sequence: Option<CaptionSequence>,
    pub decorative: bool,
}

pub(crate) const PDF_WIDTH_UNITS: &[(&str, &str)] = &[
    ("", "Points (default)"),
    ("pt", "Points (pt)"),
    ("in", "Inches (in)"),
    ("cm", "Centimeters (cm)"),
    ("mm", "Millimeters (mm)"),
    ("px", "Pixels (px)"),
    ("pc", "Picas (pc)"),
    ("%", "Percent of content area"),
    ("iw", "Percent of image width"),
    ("vw", "Percent of page width"),
];

pub(crate) fn split_print_width(value: &str) -> (&str, &str) {
    value.split_at(
        value
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(value.len()),
    )
}

impl ImageLayout {
    fn attributes(&self) -> [(&'static str, Option<usize>, &str); 9] {
        [
            ("width", Some(1), &self.width),
            ("height", Some(2), &self.height),
            ("pdfwidth", None, &self.pdf_width),
            ("scaledwidth", None, &self.scaled_width),
            ("scale", None, &self.print_scale),
            ("align", None, &self.align),
            ("float", None, &self.float),
            ("link", None, &self.link),
            ("window", None, &self.window),
        ]
    }

    fn validate_changes(&self, original: &Self) -> Result<(), String> {
        let valid_pixels = |value: &str| {
            value.is_empty()
                || (value.bytes().all(|byte| byte.is_ascii_digit())
                    && value.bytes().any(|byte| byte != b'0'))
        };
        let width = self.width.trim();
        let height = self.height.trim();
        if (width != original.width && !valid_pixels(width))
            || (height != original.height && !valid_pixels(height))
        {
            return Err("Enter a positive whole number of pixels for the width and height.".into());
        }
        if (width != original.width || height != original.height)
            && width.is_empty()
            && !height.is_empty()
        {
            return Err("Set a width when specifying a height, or clear the height to keep the image proportions.".into());
        }
        if self.pdf_width.trim() != original.pdf_width
            && !valid_print_width(
                self.pdf_width.trim(),
                PDF_WIDTH_UNITS.iter().map(|(unit, _)| *unit),
            )
        {
            return Err("Enter a positive PDF width such as 60%, 120mm, or 4in.".into());
        }
        if self.scaled_width.trim() != original.scaled_width
            && !valid_print_width(
                self.scaled_width.trim(),
                ["px", "pt", "pc", "cm", "mm", "in", "%", "em"].into_iter(),
            )
        {
            return Err("Enter a positive scaled width such as 60% or 120mm.".into());
        }
        if self.print_scale.trim() != original.print_scale
            && !valid_print_width(self.print_scale.trim(), ["%"].into_iter())
        {
            return Err("Enter a positive percentage for the intrinsic print scale.".into());
        }
        let align = self.align.trim();
        if align != original.align && !matches!(align, "" | "left" | "center" | "right") {
            return Err("Choose left, center, or right alignment.".into());
        }
        let float = self.float.trim();
        if float != original.float && !matches!(float, "" | "left" | "right") {
            return Err("Choose left or right for text wrapping.".into());
        }
        let link = self.link.trim();
        if link != original.link {
            let scheme = link.split_once(':').map_or("", |(scheme, _)| scheme);
            if self.link.chars().any(char::is_control)
                || ["javascript", "data", "vbscript"]
                    .iter()
                    .any(|blocked| scheme.eq_ignore_ascii_case(blocked))
            {
                return Err("Enter a page address or a relative path for the image link.".into());
            }
        }
        if self.caption.trim() != original.caption
            && self
                .caption
                .trim()
                .chars()
                .any(|ch| ch == '\r' || ch == '\n')
        {
            return Err("Enter the image caption on a single line.".into());
        }
        if self.caption_prefix != original.caption_prefix
            && self
                .caption_prefix
                .as_ref()
                .is_some_and(|prefix| prefix.chars().any(char::is_control))
        {
            return Err("Enter the caption prefix on a single line.".into());
        }
        if self.window != original.window
            && !self
                .window
                .chars()
                .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-'))
        {
            return Err("Choose a window target for the image link.".into());
        }
        Ok(())
    }
}

fn valid_print_width<'a>(value: &str, mut units: impl Iterator<Item = &'a str>) -> bool {
    if value.is_empty() {
        return true;
    }
    let (number, unit) = split_print_width(value);
    (unit.is_empty() || units.any(|choice| choice == unit))
        && number
            .parse::<f64>()
            .is_ok_and(|number| number.is_finite() && number > 0.0)
}

/// Reads the image at a verified source line. Macro attributes take precedence
/// over settings on the block attribute lines above the macro.
pub fn image_layout(src: &str, image_line: usize) -> Option<ImageLayout> {
    let image = ImageLayoutSource::at(src, image_line)?;
    Some(image.read(src, &image.placement_references(src)))
}

/// An inline image is edited via a temporary block macro with no document
/// header. Carry over just the verified role expressions from its real location.
pub(crate) fn inline_image_layout(
    block: &str,
    references: &BTreeMap<&str, String>,
) -> Option<ImageLayout> {
    Some(ImageLayoutSource::at(block, 1)?.read(block, references))
}

/// Writes a new block image with standard AsciiDoc layout attributes.
pub fn image_with_layout(target: &str, alt: &str, layout: &ImageLayout) -> Result<String, String> {
    if !valid_image_target(target.trim()) {
        return Err("Enter an image path or URL without line breaks or brackets.".into());
    }
    let src = image_macro(target, alt);
    if *layout == ImageLayout::default() {
        return Ok(src);
    }
    update_image_layout(&src, 1, target, alt, layout).map(|(src, _)| src)
}

struct ImageAttributeList<'src> {
    contents: Range<usize>,
    whole_line: Range<usize>,
    entries: Vec<ImageAttribute<'src>>,
}

struct ImageLayoutSource<'src> {
    macro_line: Range<usize>,
    lists: Vec<ImageAttributeList<'src>>,
    title_lines: Vec<Range<usize>>,
    preceding_title: Option<String>,
    first_line: usize,
}

impl<'src> ImageLayoutSource<'src> {
    fn at(src: &'src str, image_line: usize) -> Option<Self> {
        let lines: Vec<Range<usize>> = src
            .split_inclusive('\n')
            .take(image_line)
            .scan(0, |offset, line| {
                let start = *offset;
                *offset += line.len();
                Some(start..*offset)
            })
            .collect();
        let full_macro = lines.get(image_line.checked_sub(1)?)?.clone();
        let body = src[full_macro.clone()].trim_end_matches(['\r', '\n']);
        let (_, contents) = image_bounds(body)?;
        let macro_line = full_macro.start..full_macro.start + body.len();
        let contents = full_macro.start + contents.start..full_macro.start + contents.end;
        let mut lists = vec![ImageAttributeList {
            entries: image_attributes(src, contents.clone())?,
            contents,
            whole_line: full_macro,
        }];
        let mut first_line = macro_line.start;
        let mut title_lines = Vec::new();
        let mut preceding_title = None;
        for line in lines[..image_line - 1].iter().rev() {
            let body = src[line.clone()].trim_end();
            if is_block_title(body) {
                if preceding_title.is_none() {
                    preceding_title = Some(decode_image_entities(&body[1..]));
                }
                title_lines.push(line.clone());
            } else if body.starts_with("[[") && body.ends_with("]]") {
                // A legacy anchor belongs to the figure but carries no layout.
            } else if body.starts_with('[') && body.ends_with(']') {
                let contents = line.start + 1..line.start + body.len() - 1;
                let entries = image_attributes(src, contents.clone())?;
                if preceding_title.is_none() {
                    preceding_title = entries
                        .iter()
                        .find(|attribute| attribute.name == Some("title"))
                        .map(|attribute| decode_image_alt(&src[attribute.value.clone()]));
                }
                lists.push(ImageAttributeList {
                    contents,
                    whole_line: line.clone(),
                    entries,
                });
            } else {
                break;
            }
            first_line = line.start;
        }
        Some(Self {
            macro_line,
            lists,
            title_lines,
            preceding_title,
            first_line,
        })
    }

    fn attribute(&self, src: &str, name: &str, slot: Option<usize>) -> Option<(usize, usize)> {
        self.lists
            .iter()
            .enumerate()
            .find_map(|(list_index, list)| {
                let named = list.entries.iter().position(|attribute| {
                    attribute.name == Some(name)
                        && src[attribute.value.clone()].trim_matches(['"', '\'']) != "None"
                });
                let positional = slot.filter(|&index| {
                    list_index == 0
                        && list.entries.get(index).is_some_and(|attribute| {
                            attribute.name.is_none() && !attribute.value.is_empty()
                        })
                });
                named.or(positional).map(|index| (list_index, index))
            })
    }

    fn placement_references<'a>(&self, src: &'a str) -> BTreeMap<&'a str, String> {
        let mut expressions = Vec::new();
        for (list_index, list) in self.lists.iter().enumerate() {
            for (index, attr) in list.entries.iter().enumerate() {
                let raw = &src[attr.value.clone()];
                if matches!(attr.name, Some("align" | "float")) {
                    let value = raw.trim_matches(['"', '\'']);
                    if value.contains('{') {
                        expressions.push(value);
                    }
                } else if matches!(attr.name, Some("opts" | "options")) && raw.contains('{') {
                    expressions.extend(raw.trim_matches(['"', '\'']).split(',').map(str::trim)
                        .filter(|option| option.contains('{')));
                } else {
                    expressions.extend(
                        image_role_tokens(raw, attr.name, list_index > 0 && index == 0)
                            .into_iter()
                            .map(|(_, role)| role)
                            .filter(|role| role.contains('{')),
                    );
                }
            }
        }
        if expressions.is_empty() {
            return BTreeMap::new();
        }
        // The parser's document attributes are the state at the end of the
        // input. Read only through this image to exclude later declarations.
        let document = asciidoc_html5::load_with(
            &src[..self.macro_line.end],
            &crate::render::preview_options(),
        );
        expressions
            .into_iter()
            .filter_map(|expression| {
                expand_image_placement(expression, &document).map(|value| (expression, value))
            })
            .collect()
    }

    fn read(&self, src: &str, references: &BTreeMap<&str, String>) -> ImageLayout {
        let attribute = |name, slot| {
            self.attribute(src, name, slot)
                .map_or_else(String::new, |(list, index)| {
                    decode_image_alt(&src[self.lists[list].entries[index].value.clone()])
                })
        };
        let caption = self.lists[0]
            .entries
            .iter()
            .find(|attribute| attribute.name == Some("title"))
            .map(|attribute| decode_image_alt(&src[attribute.value.clone()]))
            .or_else(|| self.preceding_title.clone())
            .unwrap_or_else(|| attribute("title", None));
        let mut role_align = None;
        let mut role_float = None;
        let mut thumbnail = false;
        let mut thumbnail_inherited = false;
        let mut template_frame = TemplateFrame::default();
        let mut hide_print_border = false;
        let mut hide_print_border_inherited = false;
        let mut has_shared_placement_roles = false;
        for (list, index) in self.active_role_slots(src) {
            let attr = &self.lists[list].entries[index];
            let raw = &src[attr.value.clone()];
            for (_, token) in image_role_tokens(raw, attr.name, list > 0 && index == 0) {
                let Some((roles, inherited)) = image_roles(token, references, attr.name.is_none())
                else {
                    continue;
                };
                has_shared_placement_roles |= inherited
                    && can_copy_image_roles(&roles)
                    && roles.iter().any(|role| image_position_role(role).is_some());
                for &role in &roles {
                    if valid_frame_role(role) {
                        let origin = template_frame.roles.entry(role.to_owned()).or_default();
                        origin.inherited |= inherited;
                        origin.shared |= inherited && can_copy_image_roles(&roles);
                    }
                }
                for role in roles.into_iter().filter_map(image_position_role) {
                    match role {
                        ImagePositionRole::Align(value) => {
                            role_align.get_or_insert((value, inherited));
                        }
                        ImagePositionRole::Float(value) => {
                            role_float.get_or_insert((value, inherited));
                        }
                        ImagePositionRole::Thumbnail => {
                            thumbnail = true;
                            thumbnail_inherited |= inherited;
                        }
                        ImagePositionRole::NoPrintBorder => {
                            hide_print_border = true;
                            hide_print_border_inherited |= inherited;
                        }
                    }
                }
            }
        }
        let placement = |name, role: Option<(&str, bool)>, allowed: &[&str]| {
            if self.attribute(src, name, None).is_none() {
                let (value, inherited) = role.unwrap_or_default();
                return (value.to_owned(), inherited);
            }
            let raw = attribute(name, None);
            if let Some(value) = references.get(raw.as_str())
                && allowed.contains(&value.trim())
            {
                return (value.trim().to_owned(), true);
            }
            (raw, false)
        };
        let (align, align_inherited) = placement("align", role_align, &["left", "center", "right"]);
        let (float, float_inherited) = placement("float", role_float, &["left", "right"]);
        let align_to_page = self.lists.iter().enumerate().any(|(list_index, list)| {
            list.entries.iter().enumerate().any(|(index, attr)| {
                let raw = &src[attr.value.clone()];
                without_image_page_option(raw, attr.name, list_index > 0 && index == 0, references)
                    .is_some()
            })
        });
        let mut caption_sequence = None;
        let caption_prefix = self.attribute(src, "caption", None).map(|(list, index)| {
            let raw = &src[self.lists[list].entries[index].value.clone()];
            if let Some((prefix, sequence)) = CaptionSequence::read(raw) {
                caption_sequence = Some(sequence);
                prefix
            } else {
                decode_image_alt(raw)
            }
        });
        ImageLayout {
            width: attribute("width", Some(1)),
            height: attribute("height", Some(2)),
            pdf_width: attribute("pdfwidth", None),
            align_to_page,
            scaled_width: attribute("scaledwidth", None),
            print_scale: attribute("scale", None),
            align,
            float,
            thumbnail,
            template_frame,
            hide_print_border,
            align_inherited,
            float_inherited,
            thumbnail_inherited,
            hide_print_border_inherited,
            has_shared_placement_roles,
            use_current_placement_roles: false,
            link: attribute("link", None),
            window: attribute("window", None),
            caption,
            caption_prefix,
            caption_sequence,
            decorative: self
                .attribute(src, "alt", Some(0))
                .is_some_and(|(list, index)| {
                    matches!(
                        &src[self.lists[list].entries[index].value.clone()],
                        "\"\"" | "''"
                    )
                }),
        }
    }

    fn active_role_slots(&self, src: &str) -> Vec<(usize, usize)> {
        let mut slots = Vec::new();
        for (index, list) in self.lists.iter().enumerate() {
            let named = list
                .entries
                .iter()
                .rposition(|attribute| attribute.name == Some("role"));
            if let Some(position) = named {
                slots.push((index, position));
            }
            if index > 0
                && let Some(first) = list.entries.first()
                && first.name.is_none()
                && !image_role_tokens(&src[first.value.clone()], None, true).is_empty()
            {
                slots.push((index, 0));
            }
            // A named role replaces all earlier role lists. Shorthand on the
            // same line and subsequent lines still contributes to the block.
            if named.is_some() {
                break;
            }
        }
        slots
    }

    fn active_role_tokens<'a>(
        &self,
        src: &'a str,
        references: &'a BTreeMap<&str, String>,
    ) -> Vec<&'a str> {
        let mut roles = Vec::new();
        for (list, index) in self.active_role_slots(src) {
            let attr = &self.lists[list].entries[index];
            let raw = &src[attr.value.clone()];
            for (_, token) in image_role_tokens(raw, attr.name, list > 0 && index == 0) {
                if let Some((expanded, _)) = image_roles(token, references, attr.name.is_none()) {
                    roles.extend(expanded);
                }
            }
        }
        roles
    }
}

enum ImageAttributeChange {
    Value(String),
    Remove,
}

enum ImagePositionRole {
    Align(&'static str),
    Float(&'static str),
    Thumbnail,
    NoPrintBorder,
}

fn image_position_role(role: &str) -> Option<ImagePositionRole> {
    match role {
        "text-left" => Some(ImagePositionRole::Align("left")),
        "text-center" => Some(ImagePositionRole::Align("center")),
        "text-right" => Some(ImagePositionRole::Align("right")),
        "left" => Some(ImagePositionRole::Float("left")),
        "right" => Some(ImagePositionRole::Float("right")),
        "noborder" => Some(ImagePositionRole::NoPrintBorder),
        role if is_thumbnail_role(role) => Some(ImagePositionRole::Thumbnail),
        _ => None,
    }
}

pub(crate) fn image_reference(value: &str) -> Option<&str> {
    let name = value.strip_prefix('{')?.strip_suffix('}')?;
    (!name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
    .then_some(name)
}

pub(crate) fn expand_image_placement(expression: &str, document: &Document<'_>) -> Option<String> {
    let mut expanded = String::new();
    let mut remaining = expression;
    while let Some(open) = remaining.find('{') {
        let (literal, reference) = remaining.split_at(open);
        let end = reference.find('}')? + 1;
        let name = image_reference(&reference[..end])?;
        if literal.ends_with('\\') || literal.contains('}') {
            return None;
        }
        expanded.push_str(literal);
        // Attribute references use case-insensitive names even when the
        // document attribute accessor expects the stored lowercase spelling.
        match document.attribute_value(name.to_ascii_lowercase()) {
            InterpretedValue::Value(value) if !value.contains(['{', '}', '\n', '\r']) => {
                expanded.push_str(&value);
            }
            InterpretedValue::Set => {}
            InterpretedValue::Unset
                if matches!(document.attribute_value("attribute-missing"),
                    InterpretedValue::Value(value) if value == "drop") => {}
            _ => return None,
        }
        remaining = &reference[end..];
    }
    if remaining.contains('}') {
        return None;
    }
    expanded.push_str(remaining);
    Some(expanded)
}

fn image_roles<'a>(
    token: &'a str,
    references: &'a BTreeMap<&str, String>,
    shorthand: bool,
) -> Option<(Vec<&'a str>, bool)> {
    let Some(value) = references.get(token) else {
        return Some((vec![token], false));
    };
    if value.is_empty() {
        return Some((Vec::new(), true));
    }
    if !shorthand {
        return Some((value.split_whitespace().collect(), true));
    }
    // An attribute in shorthand is expanded before parsing the dot separators.
    // Whitespace, IDs, options, or empty parts cannot be copied as local roles.
    let roles: Vec<_> = value.split('.').collect();
    roles
        .iter()
        .all(|role| {
            !role.is_empty()
                && !role.contains(['#', '%'])
                && !role.chars().any(char::is_whitespace)
                && image_role_is_transferable(role)
        })
        .then_some((roles, true))
}

fn image_role_is_transferable(role: &str) -> bool {
    !role.contains(['[', ']', '{', '}', ',', '=', '"', '\'', '\\', '&', '<', '>'])
        && !role.chars().any(char::is_control)
}

fn can_copy_image_roles(roles: &[&str]) -> bool {
    roles.len() > 1 && roles.iter().all(|role| image_role_is_transferable(role))
}

fn image_role_tokens<'a>(
    raw: &'a str,
    name: Option<&str>,
    block_shorthand: bool,
) -> Vec<(Range<usize>, &'a str)> {
    if name == Some("role") {
        let value = raw.trim_matches(['"', '\'']);
        let mut offset = usize::from(raw.starts_with(['"', '\'']));
        return value
            .split_whitespace()
            .filter_map(|word| {
                let start = offset + raw[offset..].find(word)?;
                offset = start + word.len();
                Some((start..offset, word))
            })
            .collect();
    }
    if name.is_some() || !block_shorthand || raw.starts_with(['"', '\'']) {
        return Vec::new();
    }
    raw.match_indices('.')
        .filter_map(|(start, _)| {
            let tail = &raw[start + 1..];
            let end = tail
                .find(|c: char| matches!(c, '.' | '#' | '%') || c.is_whitespace())
                .unwrap_or(tail.len());
            (end > 0).then_some((start..start + 1 + end, &tail[..end]))
        })
        .collect()
}

fn is_thumbnail_role(role: &str) -> bool {
    matches!(role, "thumb" | "th")
}

pub(crate) fn valid_frame_role(role: &str) -> bool {
    crate::named_styles::valid_role(role) && image_position_role(role).is_none()
}

const PAGE_ALIGNMENT: &str = "align-to-page";

fn without_image_page_option(
    raw: &str,
    name: Option<&str>,
    shorthand: bool,
    references: &BTreeMap<&str, String>,
) -> Option<(String, bool)> {
    if matches!(name, Some("opts" | "options")) {
        let value = raw.trim_matches(['"', '\'']);
        let quoted = value.len() != raw.len();
        let mut found = false;
        let mut compatible = true;
        let options: Vec<_> = value.split(',').filter_map(|option| {
            let Some(expanded) = references.get(option.trim()) else {
                if option.trim() != PAGE_ALIGNMENT {
                    return Some(std::borrow::Cow::Borrowed(option));
                }
                found = true;
                return None;
            };
            let applied = if quoted { expanded } else { expanded.split(',').next().unwrap_or_default() };
            if !applied.split(',').any(|word| word.trim() == PAGE_ALIGNMENT) {
                return Some(std::borrow::Cow::Borrowed(option));
            }
            found = true;
            let other: Vec<_> = applied.split(',').map(str::trim).filter(|word| {
                !word.is_empty() && *word != PAGE_ALIGNMENT
            }).collect();
            compatible &= other.iter().all(|word| word.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
            }));
            (!other.is_empty()).then(|| std::borrow::Cow::Owned(other.join(",")))
        }).collect();
        if !found {
            return None;
        }
        let written = if options.iter().all(|option| option.trim().is_empty()) {
            String::new()
        } else {
            preserve_image_quote(options.join(","), raw)
        };
        return Some((written, compatible));
    }
    if name.is_none() && shorthand && raw.contains(PAGE_ALIGNMENT) && !raw.starts_with(['"', '\'']) {
        let retained = crate::block_properties::rewrite_shorthand(raw, |mark, option| {
            mark == '%' && option == PAGE_ALIGNMENT
        }).ok()?;
        return (retained != raw).then_some((retained, true));
    }
    None
}

fn add_image_role(raw: &str, named: bool, role: &str) -> String {
    if !named {
        return format!("{raw}.{role}");
    }
    if raw.is_empty() {
        return format!("\"{role}\"");
    }
    let end = raw.len() - usize::from(raw.ends_with(['"', '\'']));
    let blank = raw[..end].trim_matches(['"', '\'']).is_empty();
    let prefix = if blank { "" } else { " " };
    format!("{}{prefix}{role}{}", &raw[..end], &raw[end..])
}

/// Updates the authored image fields and returns the new macro line for focus.
/// Other attribute entries and the source outside the image block are retained.
pub fn update_image_layout(
    src: &str,
    image_line: usize,
    target: &str,
    alt: &str,
    layout: &ImageLayout,
) -> Result<(String, usize), String> {
    update_image_properties(src, image_line, Some((target, alt)), layout, None)
}

pub(crate) fn update_inline_image_layout(
    block: &str,
    layout: &ImageLayout,
    references: &BTreeMap<&str, String>,
) -> Result<String, String> {
    // The target and description have already been updated by the inline form.
    update_image_properties(block, 1, None, layout, Some(references)).map(|(block, _)| block)
}

pub(crate) fn resize_image(
    src: &str,
    line: usize,
    width: u32,
    height: u32,
) -> Result<(String, usize), String> {
    let mut layout = image_layout(src, line)
        .ok_or("The image's source or attributes could not be located safely.")?;
    layout.width = width.to_string();
    if !layout.height.is_empty() {
        layout.height = height.to_string();
    }
    update_image_properties(src, line, None, &layout, None)
}

fn update_image_properties(
    src: &str,
    image_line: usize,
    asset: Option<(&str, &str)>,
    layout: &ImageLayout,
    inline_references: Option<&BTreeMap<&str, String>>,
) -> Result<(String, usize), String> {
    let unmapped = || "The image's source or attributes could not be located safely.".to_string();
    let image = ImageLayoutSource::at(src, image_line).ok_or_else(unmapped)?;
    let local_references;
    let references = if let Some(references) = inline_references {
        references
    } else {
        local_references = image.placement_references(src);
        &local_references
    };
    let original = image.read(src, references);
    layout.validate_changes(&original)?;
    if layout.decorative
        && !layout.link.trim().is_empty()
        && (layout.decorative != original.decorative || layout.link != original.link)
    {
        return Err("A linked image needs a description for its link. Clear the link or turn off Decorative image.".into());
    }

    let mut changes: Vec<Vec<(usize, ImageAttributeChange)>> =
        image.lists.iter().map(|_| Vec::new()).collect();
    let mut additions = Vec::new();
    let align_changed = layout.align.trim() != original.align
        || original.align_inherited && !layout.align_inherited;
    let float_changed = layout.float.trim() != original.float
        || original.float_inherited && !layout.float_inherited;
    let page_alignment_changed = layout.align_to_page != original.align_to_page;
    if page_alignment_changed && layout.align_to_page {
        let editable = image.lists[0].entries.iter().enumerate().rev().find(|(_, attr)| {
            matches!(attr.name, Some("opts" | "options")) && !src[attr.value.clone()].contains('{')
        });
        if let Some((index, attr)) = editable {
            let raw = &src[attr.value.clone()];
            let value = raw.trim_matches(['"', '\'']);
            let updated = if value.is_empty() {
                PAGE_ALIGNMENT.to_owned()
            } else {
                format!("\"{value},{PAGE_ALIGNMENT}\"")
            };
            changes[0].push((index, ImageAttributeChange::Value(preserve_image_quote(updated, raw))));
        } else {
            additions.push(format!("opts={PAGE_ALIGNMENT}"));
        }
    }
    for ((name, slot, value), (_, _, old)) in
        layout.attributes().into_iter().zip(original.attributes())
    {
        let value = value.trim();
        let changed = match name {
            "align" => align_changed,
            "float" => float_changed,
            _ => value != old,
        };
        if !changed {
            continue;
        }
        if value.is_empty() {
            for (list_index, list) in image.lists.iter().enumerate() {
                for (index, attr) in list.entries.iter().enumerate() {
                    if attr.name == Some(name)
                        || (list_index == 0 && slot == Some(index) && attr.name.is_none())
                    {
                        changes[list_index].push((index, ImageAttributeChange::Remove));
                    }
                }
            }
        } else if let Some((list, index)) = image.attribute(src, name, slot) {
            let mut encoded = encode_layout_attribute(name, value);
            let raw = &src[image.lists[list].entries[index].value.clone()];
            if matches!(
                name,
                "align" | "float" | "width" | "height" | "pdfwidth" | "scaledwidth" | "link"
            ) {
                encoded = preserve_image_quote(encoded, raw);
            }
            changes[list].push((index, ImageAttributeChange::Value(encoded)));
        } else {
            additions.push(format!("{name}={}", encode_layout_attribute(name, value)));
        }
    }

    if layout.caption_prefix != original.caption_prefix || layout.caption_sequence != original.caption_sequence {
        if let Some(prefix) = &layout.caption_prefix {
            let mut value = escape_image_text(prefix);
            if let Some(sequence) = &layout.caption_sequence {
                if layout.caption.trim().is_empty() {
                    return Err("Enter a caption before numbering this figure.".into());
                }
                if sequence.suffix.chars().any(char::is_control) {
                    return Err("Keep the caption suffix on a single line.".into());
                }
                value.push_str(&sequence.token()?);
                value.push_str(&escape_image_text(&sequence.suffix));
            }
            let prefix = format!("\"{value}\"");
            if let Some((list, index)) = image.attribute(src, "caption", None) {
                let raw = &src[image.lists[list].entries[index].value.clone()];
                let prefix = preserve_image_quote(prefix, raw);
                changes[list].push((index, ImageAttributeChange::Value(prefix)));
            } else {
                additions.push(format!("caption={prefix}"));
            }
        } else {
            for (list_index, list) in image.lists.iter().enumerate() {
                for (index, attr) in list.entries.iter().enumerate() {
                    if attr.name == Some("caption") {
                        changes[list_index].push((index, ImageAttributeChange::Remove));
                    }
                }
            }
        }
    }

    if original.decorative && !layout.decorative {
        for (list_index, list) in image.lists.iter().enumerate() {
            for (index, attr) in list.entries.iter().enumerate() {
                if (attr.name == Some("alt")
                    || list_index == 0 && index == 0 && attr.name.is_none())
                    && matches!(&src[attr.value.clone()], "\"\"" | "''")
                {
                    changes[list_index].push((index, ImageAttributeChange::Remove));
                }
            }
        }
    }

    let caption = layout.caption.trim();
    let caption_changed = caption != original.caption;
    let thumbnail_changed = layout.thumbnail != original.thumbnail;
    let print_border_changed = layout.hide_print_border != original.hide_print_border;
    let frame_change = layout.template_frame.change.as_ref();
    if let Some(change) = frame_change
        && ((!change.selected.is_empty() && !valid_frame_role(&change.selected))
            || change.previous.iter().any(|key| !original.template_frame.roles.contains_key(key)))
    {
        return Err("The original frame has changed. Reopen this image to select a frame.".into());
    }
    let framing_changed = thumbnail_changed || print_border_changed || frame_change.is_some();
    let active_roles = image.active_role_slots(src);
    let frame_target = active_roles.first().copied();
    let edits_role = |role: &str| match image_position_role(role) {
        Some(ImagePositionRole::Align(_)) => align_changed,
        Some(ImagePositionRole::Float(_)) => float_changed,
        Some(ImagePositionRole::Thumbnail) => thumbnail_changed,
        Some(ImagePositionRole::NoPrintBorder) => print_border_changed,
        None => frame_change.is_some_and(|change| change.previous.iter().any(|key| key == role)),
    };
    let mut copied_shared_roles = false;
    let mut frame_roles: Vec<_> = [
        ("thumb", thumbnail_changed && layout.thumbnail),
        ("noborder", print_border_changed && layout.hide_print_border),
    ]
    .into_iter()
    .filter_map(|(role, enabled)| enabled.then_some(role))
    .collect();
    if let Some(change) = frame_change
        && !change.selected.is_empty()
    {
        frame_roles.push(change.selected.as_str());
    }
    if frame_target.is_none() {
        match frame_roles.as_slice() {
            [] => {}
            [role] => additions.push(format!("role={role}")),
            roles => additions.push(format!("role=\"{}\"", roles.join(" "))),
        }
    }
    if align_changed || float_changed || framing_changed || page_alignment_changed && !layout.align_to_page {
        for (list_index, list) in image.lists.iter().enumerate() {
            for (index, attr) in list.entries.iter().enumerate() {
                let raw = &src[attr.value.clone()];
                let mut retained = raw.to_owned();
                let active = active_roles.contains(&(list_index, index));
                let removes = |role| {
                    edits_role(role)
                        && match image_position_role(role) {
                            Some(ImagePositionRole::Thumbnail) => !layout.thumbnail && active,
                            Some(ImagePositionRole::NoPrintBorder) => {
                                !layout.hide_print_border && active
                            }
                            None => active,
                            _ => true,
                        }
                };
                let named = attr.name == Some("role");
                let mut role_edits = Vec::new();
                for (span, token) in image_role_tokens(raw, attr.name, list_index > 0 && index == 0)
                {
                    let Some((roles, inherited)) = image_roles(token, references, !named) else {
                        if !active {
                            continue;
                        }
                        return Err("The document attribute also supplies other roles that cannot be copied safely.".into());
                    };
                    if (inherited && !active) || !roles.iter().copied().any(removes) {
                        continue;
                    }
                    let replacement = if inherited && !roles.iter().copied().all(removes) {
                        if !can_copy_image_roles(&roles) {
                            return Err("The document attribute also supplies other roles that cannot be copied safely.".into());
                        }
                        if !layout.use_current_placement_roles {
                            return Err("The document attribute also supplies other roles. Select Use current styles on this image to change this setting.".into());
                        }
                        copied_shared_roles = true;
                        let retained: Vec<_> =
                            roles.into_iter().filter(|role| !removes(role)).collect();
                        if named {
                            retained.join(" ")
                        } else {
                            format!(".{}", retained.join("."))
                        }
                    } else {
                        String::new()
                    };
                    role_edits.push((
                        span,
                        replacement,
                        inherited || is_thumbnail_role(token) || token == "noborder"
                            || image_position_role(token).is_none(),
                    ));
                }
                role_edits.sort_by_key(|(span, _, _)| std::cmp::Reverse(span.start));
                for (mut range, replacement, frame) in role_edits {
                    if replacement.is_empty() && frame && named {
                        if retained[..range.start].ends_with(' ') {
                            range.start -= 1;
                        } else if retained.as_bytes().get(range.end) == Some(&b' ') {
                            range.end += 1;
                        }
                    }
                    retained.replace_range(range, &replacement);
                }
                if frame_target == Some((list_index, index)) {
                    for role in &frame_roles {
                        retained = add_image_role(&retained, named, role);
                    }
                }
                if page_alignment_changed && !layout.align_to_page
                    && let Some((value, compatible)) = without_image_page_option(&retained, attr.name, list_index > 0 && index == 0, references)
                {
                    if !compatible {
                        return Err("The other inherited image options cannot be written safely on this image.".into());
                    }
                    retained = value;
                }
                if retained != raw {
                    let change = if retained.trim().is_empty() {
                        let has_lower_roles = list.entries[..index]
                            .iter()
                            .any(|entry| entry.name == Some("role"))
                            || image.lists[list_index + 1..].iter().any(|list| {
                                list.entries.iter().enumerate().any(|(index, entry)| {
                                    !image_role_tokens(
                                        &src[entry.value.clone()],
                                        entry.name,
                                        index == 0,
                                    )
                                    .is_empty()
                                })
                            });
                        if named && (!framing_changed || has_lower_roles) {
                            ImageAttributeChange::Value("\"\"".into())
                        } else {
                            ImageAttributeChange::Remove
                        }
                    } else {
                        ImageAttributeChange::Value(retained)
                    };
                    changes[list_index].push((index, change));
                }
            }
        }
    }
    if caption_changed {
        for (list_index, list) in image.lists.iter().enumerate() {
            for (index, attribute) in list.entries.iter().enumerate() {
                if attribute.name == Some("title") {
                    changes[list_index].push((index, ImageAttributeChange::Remove));
                }
            }
        }
    }

    let mut patches = Vec::new();
    let mut macro_line = src[image.macro_line.clone()].to_owned();
    for (index, list) in image.lists.iter().enumerate() {
        if changes[index].is_empty() && (index != 0 || additions.is_empty()) {
            continue;
        }
        let append = if index == 0 {
            additions.as_slice()
        } else {
            &[]
        };
        let edited = revised_image_attributes(src, list, &changes[index], append, index == 0);
        if index == 0 {
            macro_line.replace_range(
                list.contents.start - image.macro_line.start
                    ..list.contents.end - image.macro_line.start,
                &edited,
            );
        } else if edited.trim().is_empty() {
            patches.push((list.whole_line.clone(), String::new()));
        } else {
            patches.push((list.contents.clone(), edited));
        }
    }
    if let Some((target, alt)) = asset {
        let alt = if layout.decorative { "" } else { alt };
        macro_line = update_image_macro(&macro_line, target, alt).ok_or_else(unmapped)?;
    }
    if layout.decorative
        && !original.decorative
        && !image_layout(&macro_line, 1).is_some_and(|layout| layout.decorative)
    {
        let (_, attributes) = image_bounds(&macro_line).ok_or_else(unmapped)?;
        let prefix = if macro_line[attributes.clone()].trim().is_empty() {
            ""
        } else {
            ","
        };
        macro_line.insert_str(attributes.end, &format!("{prefix}alt=\"\""));
    }
    patches.push((image.macro_line.clone(), macro_line));

    if caption_changed {
        // A dot title renders in both backends. Remove competing named titles
        // only when the writer changes the caption.
        let mut replacement = (!caption.is_empty()).then(|| {
            // A second leading dot would turn the title into block content.
            if let Some(rest) = caption.strip_prefix('.') {
                format!(".&#46;{rest}")
            } else {
                as_title(caption)
            }
        });
        for line in &image.title_lines {
            if let Some(title) = replacement.take() {
                let end = line.start + src[line.clone()].trim_end_matches(['\r', '\n']).len();
                patches.push((line.start..end, title));
            } else {
                patches.push((line.clone(), String::new()));
            }
        }
        if let Some(title) = replacement {
            let eol = src[image.first_line..].find('\n').map_or("\n", |offset| {
                if src[image.first_line..image.first_line + offset].ends_with('\r') {
                    "\r\n"
                } else {
                    "\n"
                }
            });
            patches.push((image.first_line..image.first_line, format!("{title}{eol}")));
        }
    }

    let mut shifted_line = image_line;
    let mut edited = src.to_owned();
    // At the same offset a replacement must happen before an insertion.
    patches.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    for (range, value) in patches {
        shifted_line += value.bytes().filter(|&byte| byte == b'\n').count();
        shifted_line -= src[range.clone()]
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count();
        edited.replace_range(range, &value);
    }
    let recheck = || match inline_references {
        Some(references) => inline_image_layout(&edited, references),
        None => image_layout(&edited, shifted_line),
    };
    if framing_changed
        && recheck().is_none_or(|updated| {
            updated.thumbnail != layout.thumbnail
                || updated.hide_print_border != layout.hide_print_border
                || frame_change.is_some_and(|change| {
                    let mut expected = original.template_frame.roles.clone();
                    for role in &change.previous {
                        expected.remove(role);
                    }
                    if !change.selected.is_empty() {
                        expected.insert(change.selected.clone(), FrameOrigin::default());
                    }
                    !updated.template_frame.roles.keys().eq(expected.keys())
                })
        })
    {
        return Err(
            "The frame role could not be changed without affecting the other image roles.".into(),
        );
    }
    if page_alignment_changed
        && recheck()
            .is_none_or(|updated| updated.align_to_page != layout.align_to_page)
    {
        return Err("The page alignment is supplied by a document attribute with other image options.".into());
    }
    if (align_changed || float_changed)
        && !references.is_empty()
        && recheck().is_none_or(|updated| {
            (align_changed && updated.align != layout.align.trim())
                || (float_changed && updated.float != layout.float.trim())
        })
    {
        return Err(
            "The placement could not be changed without affecting another image role.".into(),
        );
    }
    if copied_shared_roles {
        let error =
            || "The image's other styles could not be preserved during this change.".to_string();
        let updated = ImageLayoutSource::at(&edited, shifted_line).ok_or_else(error)?;
        let updated_references = inline_references
            .is_none()
            .then(|| updated.placement_references(&edited));
        let updated_references = updated_references.as_ref().unwrap_or(references);
        let updated_layout = updated.read(&edited, updated_references);
        let kept_roles = |role: &&str| {
            !edits_role(role) && !frame_change.is_some_and(|change| change.selected == *role)
        };
        if !image
            .active_role_tokens(src, references)
            .into_iter()
            .filter(kept_roles)
            .eq(updated
                .active_role_tokens(&edited, updated_references)
                .into_iter()
                .filter(kept_roles))
            || updated_layout.align != layout.align.trim()
            || updated_layout.float != layout.float.trim()
            || updated_layout.thumbnail != layout.thumbnail
            || updated_layout.hide_print_border != layout.hide_print_border
        {
            return Err(error());
        }
    }
    Ok((edited, shifted_line))
}

fn encode_layout_attribute(name: &str, value: &str) -> String {
    if name != "link" {
        return value.to_owned();
    }

    // Unlike alt text, the converter treats a link as a verbatim URL and
    // escapes it when generating HTML. Write literal query separators here.
    let url = value
        .replace('[', "%5B")
        .replace(']', "%5D")
        .replace('"', "%22")
        .replace('\'', "%27")
        .replace('{', "%7B")
        .replace('}', "%7D");
    if url.contains([',', '=', ' ']) {
        format!("\"{url}\"")
    } else {
        url
    }
}

fn revised_image_attributes(
    src: &str,
    list: &ImageAttributeList<'_>,
    changes: &[(usize, ImageAttributeChange)],
    additions: &[String],
    in_macro: bool,
) -> String {
    let change_at = |index| {
        changes
            .iter()
            .find(|(slot, _)| *slot == index)
            .map(|(_, change)| change)
    };
    let last_positional = in_macro
        .then(|| {
            list.entries.iter().enumerate().rposition(|(index, attr)| {
                attr.name.is_none()
                    && !attr.value.is_empty()
                    && !matches!(change_at(index), Some(ImageAttributeChange::Remove))
            })
        })
        .flatten();
    let mut entries = Vec::new();
    for (index, attr) in list.entries.iter().enumerate() {
        match change_at(index) {
            Some(ImageAttributeChange::Value(value)) => entries.push(format!(
                "{}{value}{}",
                &src[attr.entry.start..attr.value.start],
                &src[attr.value.end..attr.entry.end],
            )),
            Some(ImageAttributeChange::Remove) => {
                // Preserve each later positional width/height slot after a
                // preceding entry has been removed.
                if last_positional.is_some_and(|last| index < last) {
                    entries.push(String::new());
                }
            }
            None if list.entries.len() == 1 && attr.name.is_none() && attr.value.is_empty() => {
                if additions.is_empty() {
                    entries.push(src[attr.entry.clone()].to_owned());
                }
            }
            None => entries.push(src[attr.entry.clone()].to_owned()),
        }
    }
    entries.extend(additions.iter().cloned());
    entries.join(",")
}

/// Inserts `text` as a line of its own before `line`.
pub fn insert_line(src: &str, line: usize, text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut inserted = false;

    for (index, existing) in src.lines().enumerate() {
        if index + 1 == line {
            out.push(text);
            inserted = true;
        }
        out.push(existing);
    }

    if !inserted {
        out.push(text);
    }

    restore_trailing_newline(out.join("\n"), src)
}

/// Removes `line`.
pub fn remove_line(src: &str, line: usize) -> String {
    let kept: Vec<&str> = src
        .lines()
        .enumerate()
        .filter(|(index, _)| index + 1 != line)
        .map(|(_, existing)| existing)
        .collect();

    restore_trailing_newline(kept.join("\n"), src)
}

/// The marker a list item line starts with, if it is one.
///
/// Repetition carries nesting depth in AsciiDoc (`**` is a second-level item),
/// so the whole run is returned. `1.`-style numbering is deliberately not
/// recognised: it cannot be written back without renumbering.
pub fn list_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let marker = &trimmed[..trimmed
        .find(|c| !matches!(c, '*' | '-' | '.'))
        .unwrap_or(trimmed.len())];

    let first = marker.chars().next()?;
    if !marker.chars().all(|c| c == first) {
        return None;
    }

    // A marker is only a marker when something follows it: `.Title` is a block
    // title and `----` is a delimiter.
    let rest = &trimmed[marker.len()..];
    (rest.starts_with(' ') && !rest.trim().is_empty()).then_some(marker)
}

/// Admonition labels, in the inline form `NOTE: text`.
pub const ADMONITIONS: [&str; 5] = ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"];

/// The canonical label `text` begins with, whether that is a bare label or a
/// whole lead such as `NOTE: `.
pub fn admonition_label(text: &str) -> Option<&'static str> {
    ADMONITIONS
        .iter()
        .copied()
        .find(|label| text.starts_with(label))
}

/// The label an inline admonition starts with, including its separator.
///
/// The label lives in the source but not in the rendered content, so editing
/// an admonition has to put it back.
pub fn admonition_lead(line: &str) -> Option<&str> {
    ADMONITIONS.iter().find_map(|label| {
        line.get(..label.len() + 2)
            .filter(|lead| lead.starts_with(label) && lead.ends_with(": "))
    })
}

/// Whether the line is a block title (`.Title`).
pub fn is_block_title(line: &str) -> bool {
    line.starts_with('.')
        && !line.starts_with("..")
        && list_marker(line).is_none()
        && line.len() > 1
}

/// The line holding the title attached to the block starting at `start`.
///
/// A title sits with the block's attribute lines, above its content, and the
/// recorded line points at whichever of those comes first.
pub fn block_title_line(src: &str, start: usize) -> Option<usize> {
    for line_number in start..start + 4 {
        let line = text_of(src, LineRange::single(line_number));

        if is_block_title(&line) {
            return Some(line_number);
        }

        // Anything that is not an attached line is the block's content, and
        // the title cannot be below that.
        let attached = line.starts_with('[') && line.trim_end().ends_with(']');
        if !attached {
            return None;
        }
    }

    None
}

/// The text of a block title line, without its leading dot.
pub fn block_title_text(line: &str) -> &str {
    line.strip_prefix('.').unwrap_or(line)
}

/// Writes `text` back as a block title. Titles occupy a single line.
pub fn as_title(text: &str) -> String {
    format!(".{}", text.replace('\n', " ").trim())
}

/// The lines of the list rendered from the block starting at `start`.
///
/// The block's recorded line may point at a title or attribute line attached
/// to the list, neither of which is part of the list itself, so the range
/// starts at the first actual item.
pub fn list_range(src: &str, start: usize) -> Option<LineRange> {
    let block = paragraph_range(src, start);

    let first = (block.start..=block.end)
        .find(|line| list_marker(&text_of(src, LineRange::single(*line))).is_some())?;

    Some(LineRange {
        start: first,
        end: block.end,
    })
}

/// What a table's `cols` attribute says about its columns.
#[derive(Clone, Debug, PartialEq)]
pub enum Columns {
    /// No `cols` attribute: the columns follow the rows and need no upkeep.
    Implicit,
    /// A plain list of widths, which can be kept in step with the rows.
    Widths { line: usize, values: Vec<String> },
    /// A `cols` this module will not rewrite — a repeat (`3*`), an alignment
    /// or a per-column style. Changing the columns under it would describe a
    /// table that no longer exists.
    Opaque,
}

/// Reads the `cols` attribute attached to the table starting at `start`.
pub fn columns_attribute(src: &str, start: usize) -> Columns {
    let mut line = start;

    loop {
        let text = text_of(src, LineRange::single(line));
        if !is_attached(&text) {
            return Columns::Implicit;
        }

        if let Some(values) = column_widths(&text) {
            return Columns::Widths { line, values };
        }

        if text.contains("cols=") {
            return Columns::Opaque;
        }

        line += 1;
    }
}

/// The plain numeric widths of a `cols="1,2"` attribute.
fn column_widths(line: &str) -> Option<Vec<String>> {
    let (_, rest) = line.split_once("cols=\"")?;
    let (values, _) = rest.split_once('"')?;

    let values: Vec<String> = values.split(',').map(str::trim).map(String::from).collect();
    values
        .iter()
        .all(|value| !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()))
        .then_some(values)
}

/// Rewrites an attribute line's `cols` to the given widths.
pub fn with_columns(line: &str, values: &[String]) -> String {
    let Some((before, rest)) = line.split_once("cols=\"") else {
        return line.to_string();
    };
    let Some((_, after)) = rest.split_once('"') else {
        return line.to_string();
    };

    format!("{before}cols=\"{}\"{after}", values.join(","))
}

/// Remove whole blocks and one following blank separator. Never consume a
/// comment or the start of the next block, even when the file ends there.
pub fn remove_block_lines(src: &str, range: LineRange) -> String {
    let mut lines = src.split_inclusive('\n');
    let mut kept = String::with_capacity(src.len());
    kept.extend(lines.by_ref().take(range.start.saturating_sub(1)));
    let mut tail = lines.skip(range.line_count()).peekable();
    if tail.peek().is_some_and(|line| line.trim().is_empty()) {
        tail.next();
    }
    kept.extend(tail);
    kept
}

/// The rows between the delimiters of the table starting at `start`.
///
/// The delimiters and anything attached above them stay where they are; only
/// the rows between are ever rewritten.
pub fn table_range(src: &str, start: usize) -> Option<LineRange> {
    let (opening, closing) = table_delimiters(src, start)?;

    // A table with no rows has nothing to address.
    (closing > opening + 1).then_some(LineRange {
        start: opening + 1,
        end: closing - 1,
    })
}

fn table_delimiters(src: &str, start: usize) -> Option<(usize, usize)> {
    let (opening, closing, fence) = delimiters(src, start)?;
    (fence == "|===").then_some((opening, closing))
}

/// The delimiters of the block starting at `start`, and the fence itself.
fn delimiters(src: &str, start: usize) -> Option<(usize, usize, String)> {
    let mut opening = start;
    while is_attached(&text_of(src, LineRange::single(opening))) {
        opening += 1;
    }

    let fence = text_of(src, LineRange::single(opening))
        .trim_end()
        .to_string();
    if !is_delimiter(&fence) {
        return None;
    }

    let total = src.lines().count();
    let closing = (opening + 1..=total)
        .find(|line| text_of(src, LineRange::single(*line)).trim_end() == fence)?;

    Some((opening, closing, fence))
}

/// The lines inside a verbatim block — one fenced by `----` or `....` — whose
/// content is written back exactly as it stands.
pub fn verbatim_range(src: &str, start: usize) -> Option<LineRange> {
    let (opening, closing, fence) = delimiters(src, start)?;
    let verbatim = fence.starts_with("----") || fence.starts_with("....");

    (verbatim && closing > opening).then_some(LineRange {
        start: opening + 1,
        // A block with nothing in it still has a line to write into.
        end: closing - 1,
    })
}

/// Wraps `text` in a delimited block of `style`.
pub fn as_wrapped(text: &str, style: &str) -> String {
    let fence = wrapper_fence(style);
    format!("[{style}]\n{fence}\n{}\n{fence}", text.trim())
}

fn wrapper_fence(style: &str) -> &'static str {
    match style {
        "source" | "listing" => "----",
        "literal" => "....",
        _ => "____",
    }
}

/// Changes a delimited wrapper and returns the new source and focus line.
/// The parsed block identifies both fences. Only the wrapper lines are edited,
/// even when the focus sits inside one child of a compound block.
pub fn edit_wrapper(
    src: &str,
    start: usize,
    focus: usize,
    style: Option<&str>,
) -> Option<(String, usize)> {
    let doc = asciidoc_html5::load_with(src, &crate::render::preview_options());
    let locations = SourceLocations::new(&doc, src);
    let range = doc
        .descendant_blocks()
        .filter(|block| matches!(block, Block::Quote(_) | Block::RawDelimited(_)))
        .map(|block| block.span())
        .filter(|span| span.col() == 1)
        .filter_map(|span| locations.range(span))
        .find(|range| range.start == start)?;

    let lines: Vec<_> = src.split_inclusive('\n').collect();
    let first = range.start - 1;
    let block = lines.get(first..range.end)?;

    let mut before_body = 0;
    let mut retained = Vec::new();
    let mut old_style = false;
    for line in block
        .iter()
        .copied()
        .take_while(|line| is_attached(line.trim_end()))
    {
        before_body += 1;
        let text = line.trim_end();
        if is_block_title(text) || (text.starts_with("[[") && text.ends_with("]]")) {
            retained.push(line);
        } else if !old_style
            && matches!(
                text,
                "[quote]" | "[verse]" | "[source]" | "[listing]" | "[literal]"
            )
        {
            old_style = true;
        } else {
            // These attributes may carry a citation, language, or other data
            // that needs its own conversion before the wrapper can change.
            return None;
        }
    }

    let opening = block.get(before_body)?;
    let closing = block.last()?;
    let fence = opening.trim_end();
    if fence != closing.trim_end()
        || !(matches!(fence, "--" | "```")
            || (is_delimiter(fence) && fence.starts_with(['_', '-', '.'])))
    {
        return None;
    }
    let body = block.get(before_body + 1..block.len() - 1)?;
    let body_tail = body.last()?;
    let mut content = String::with_capacity(src.len());
    let before = &lines[..first];
    let after = &lines[range.end..];
    let opening_eol = wrapper_line_ending(opening);
    let closing_eol = wrapper_line_ending(closing);
    let added_blank = style.is_none()
        && before.last().is_some_and(|line| {
            let text = line.trim_end();
            !text.is_empty() && !is_delimiter(text)
        });
    if style.is_none() && before.last().is_some_and(|line| line.trim_end() == "+") {
        // The continuation currently attaches a single block to its item.
        return None;
    }

    content.extend(before.iter().copied());
    if added_blank {
        content.push_str(opening_eol);
    }
    content.extend(retained.iter().copied());
    let mut new_body = start + retained.len() + usize::from(added_blank);
    if let Some(style) = style {
        let canonical = wrapper_fence(style);
        let mut delimiter = String::from(canonical);
        let fence_character = canonical.chars().next()?;
        while body.iter().any(|line| line.trim_end() == delimiter) {
            delimiter.push(fence_character);
        }
        content.push_str(&format!("[{style}]{opening_eol}{delimiter}{opening_eol}"));
        content.extend(body.iter().copied());
        content.push_str(&delimiter);
        content.push_str(closing_eol);
        new_body += 2;
    } else {
        content.extend(body.iter().copied());
        if closing_eol.is_empty() {
            content.truncate(content.len() - wrapper_line_ending(body_tail).len());
        } else if after.first().is_some_and(|line| {
            let text = line.trim_end();
            !text.is_empty() && !is_delimiter(text) && !body_tail.trim().is_empty()
        }) {
            content.push_str(closing_eol);
        }
    }
    content.extend(after.iter().copied());
    let focus_in_body = focus
        .saturating_sub(start + before_body + 1)
        .min(body.len() - 1);
    Some((content, new_body + focus_in_body))
}

fn wrapper_line_ending(line: &str) -> &str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

/// An empty table, for a document that has none yet.
pub const NEW_TABLE: &str = "|===\n| Heading | Heading\n\n| Cell | Cell\n|===";

pub const PAGE_BREAK: &str = "<<<";

/// A thematic break.
pub const RULE: &str = "'''";

/// The source text of `range`.
pub fn text_of(src: &str, range: LineRange) -> String {
    src.lines()
        .skip(range.start - 1)
        .take(range.line_count())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Replaces `range` with `replacement`, which may span several lines.
pub fn replace(src: &str, range: LineRange, replacement: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut replaced = false;

    for (index, line) in src.lines().enumerate() {
        let number = index + 1;
        if number < range.start || number > range.end {
            out.push(line);
        } else if !replaced {
            out.extend(replacement.split('\n'));
            replaced = true;
        }
    }

    if !replaced {
        out.extend(replacement.split('\n'));
    }

    let mut edited = out.join("\n");
    // `lines` omits the final terminator, even when the last line is blank.
    if src.ends_with('\n') {
        edited.push('\n');
    }
    edited
}

/// Inserts `text` as a new block starting at `line`, followed by a blank line.
///
/// Used when the rich-text surface creates a paragraph that has no source of
/// its own yet.
/// The line a block appended to the end of the document would occupy.
///
/// [`insert_block`] separates a new block from the one above it, so the answer
/// is one line further down unless the document already ends blank.
pub fn end_line(src: &str) -> usize {
    let separated = src.lines().last().is_none_or(|last| last.trim().is_empty());

    src.lines().count() + 1 + usize::from(!separated)
}

pub fn insert_block(src: &str, line: usize, text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut inserted = false;

    for (index, existing) in src.lines().enumerate() {
        if index + 1 == line {
            // A block needs a blank line above it as much as below; the line
            // before may be a delimiter that closed the previous one.
            if out.last().is_some_and(|last| !last.trim().is_empty()) {
                out.push("");
            }

            out.extend(text.split('\n'));
            out.push("");
            inserted = true;
        }
        out.push(existing);
    }

    if !inserted {
        // Past the end of the document: separate the new block from the last one.
        if !out.is_empty() && !out.last().is_some_and(|last| last.trim().is_empty()) {
            out.push("");
        }
        out.extend(text.split('\n'));
    }

    restore_trailing_newline(out.join("\n"), src)
}

fn restore_trailing_newline(mut text: String, src: &str) -> String {
    if src.ends_with('\n') && !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// The heading level of a section title line, if it is one.
pub fn heading_level(line: &str) -> Option<usize> {
    let level = line.chars().take_while(|c| *c == '=').count();

    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
}

/// The title text of a section title line, without its `=` prefix.
pub fn heading_text(line: &str) -> &str {
    match heading_level(line) {
        Some(level) => line[level..].trim_start(),
        None => line,
    }
}

/// Each explicit hard break's spelling and the indentation of the next line.
pub fn hard_break_markers(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .zip(text.lines().skip(1).chain(std::iter::once("")))
        .filter_map(|(line, next)| {
            let marker = hard_break_start(line)?;
            // A blank line spelled ` +` owns that space as part of its next
            // marker, so the preceding break must not also restore it.
            let continuation = &next[..hard_break_start(next).unwrap_or(next.len())];
            let indent = continuation.len() - continuation.trim_start_matches([' ', '\t']).len();
            Some((&line[marker..], &continuation[..indent]))
        })
}

pub(crate) fn hard_break_start(line: &str) -> Option<usize> {
    let before = line.trim_end_matches([' ', '\t']).strip_suffix(" +")?;
    // The built-in empty attribute can put a break on a visually empty line.
    // The final round-trip check verifies its expansion.
    Some(before.strip_suffix("{empty}").unwrap_or(before).len())
}

/// Re-casts a block as a list of `marker`, or back into body text.
///
/// The text may already be a list, in which case its markers are swapped while
/// nesting depth is kept; otherwise the block becomes a single item. Turning a
/// list back into body text gives each item its own paragraph.
pub fn as_list(text: &str, marker: Option<char>) -> String {
    let was_list = text.lines().any(|line| list_marker(line).is_some());

    let Some(marker) = marker else {
        if !was_list {
            return text.to_string();
        }

        let mut paragraphs = String::new();
        for (index, line) in text.lines().enumerate() {
            let marker = list_marker(line);
            if index > 0 {
                paragraphs.push_str(if marker.is_some() { "\n\n" } else { "\n" });
            }
            let content = match marker {
                Some(found) => line.trim_start()[found.len()..].trim_start(),
                None => line,
            };
            paragraphs.push_str(content);
        }
        return paragraphs;
    };

    if !was_list {
        // A paragraph is one thought, so it becomes one item; its line breaks
        // are only wrapping and would otherwise split it.
        return format!("{} {}", marker, text.replace('\n', " ").trim());
    }

    text.lines()
        .map(|line| match list_marker(line) {
            Some(found) => format!(
                "{} {}",
                marker.to_string().repeat(found.len()),
                line.trim_start()[found.len()..].trim_start()
            ),
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Renders `text` as a heading of `level`, or as body text when `None`.
///
/// Headings occupy a single line, so any line breaks in the text are folded
/// into spaces.
pub fn as_block(text: &str, level: Option<usize>) -> String {
    match level {
        Some(level) => format!(
            "{} {}",
            "=".repeat(level),
            text.replace('\n', " ").trim_start()
        ),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appending_past_the_end_lands_where_end_line_says() {
        for src in ["", "= Title\n", "= Title\n\nWords.\n", "a\n\n", "____\n"] {
            let line = end_line(src);
            let grown = insert_block(src, line, "added");

            assert_eq!(
                grown.lines().nth(line - 1),
                Some("added"),
                "for {src:?}, end_line said {line}"
            );
        }
    }

    #[test]
    fn an_image_block_names_its_target() {
        assert_eq!(
            image_target("image::assets/01J/a b.png[A picture]"),
            Some("assets/01J/a b.png")
        );
        assert_eq!(image_target("  image::x.png[]\n"), Some("x.png"));
    }

    #[test]
    fn anything_but_a_lone_image_block_has_no_target() {
        assert_eq!(image_target("link:assets/01J/a.pdf[a.pdf]"), None);
        assert_eq!(image_target("image:x.png[inline]"), None);
        assert_eq!(image_target("image::[]"), None);
        assert_eq!(image_target("image::x.png"), None);
        assert_eq!(image_target("image::a.png[]\n\nimage::b.png[]"), None);
    }

    #[test]
    fn blocks_put_in_one_below_another_stay_in_order() {
        // What a page answering several dropped files gets: each block goes
        // below the one before it.
        let mut src = "= Title\n\nFirst.\n\nLast.\n".to_string();
        let mut end = 3;

        for text in [
            "image::a.png[]",
            "link:b.pdf[b.pdf]\nsecond line",
            "image::c.png[]",
        ] {
            src = insert_block(&src, end + 2, text);
            end = end_after_inserting(end, text);
        }

        assert_eq!(
            src,
            "= Title\n\nFirst.\n\nimage::a.png[]\n\nlink:b.pdf[b.pdf]\nsecond line\n\nimage::c.png[]\n\nLast.\n"
        );
    }

    #[test]
    fn appending_keeps_a_blank_line_between_blocks() {
        assert_eq!(
            insert_block("____\n", end_line("____\n"), "added"),
            "____\n\nadded\n"
        );
    }

    const DOC: &str = "= Title\n\nFirst para\nsecond line\n\n== Section\n\nTail\n";

    #[test]
    fn paragraph_extends_to_the_next_blank_line() {
        assert_eq!(paragraph_range(DOC, 3), LineRange { start: 3, end: 4 });
        assert_eq!(paragraph_range(DOC, 8), LineRange { start: 8, end: 8 });
    }

    #[test]
    fn wraps_text_in_a_delimited_block() {
        assert_eq!(as_wrapped("Words", "quote"), "[quote]\n____\nWords\n____");
        assert_eq!(
            as_wrapped("fn main() {}", "source"),
            "[source]\n----\nfn main() {}\n----"
        );
    }

    #[test]
    fn unwraps_the_complete_body_without_normalizing_source() {
        let doc = "= T\r\n\r\n.Title\r\n[[excerpt]]\r\n[quote]\r\n______\r\nFirst +\r\nsecond.  \r\n\r\n* Nested list\r\n______\r\n\nAfter.";
        let (updated, focus) = edit_wrapper(doc, 3, 10, None).expect("a delimited quote");
        assert_eq!(
            updated,
            "= T\r\n\r\n.Title\r\n[[excerpt]]\r\nFirst +\r\nsecond.  \r\n\r\n* Nested list\r\n\nAfter."
        );
        assert_eq!(focus, 8);
    }

    #[test]
    fn changes_the_wrapper_without_capturing_its_body_delimiters() {
        let doc = "____\nFirst paragraph.\n\n----\nNested listing.\n----\n____";
        let (updated, _) = edit_wrapper(doc, 1, 2, Some("source")).expect("a delimited quote");
        assert_eq!(
            updated,
            "[source]\n-----\nFirst paragraph.\n\n----\nNested listing.\n----\n-----"
        );
    }

    #[test]
    fn refuses_ambiguous_or_incomplete_wrappers() {
        assert!(edit_wrapper("[quote]\n____\nNever closed.", 1, 3, None).is_none());
        assert!(edit_wrapper("[quote,Author]\n____\nKeep this.\n____", 1, 3, None).is_none());
        assert!(edit_wrapper("* List item\n+\n____\nKeep this.\n____", 3, 4, None).is_none());
    }

    #[test]
    fn finds_the_lines_inside_a_verbatim_block() {
        let listing = "= T\n\n[source,rust]\n----\nfn main() {}\n----\n\nAfter\n";

        assert_eq!(
            verbatim_range(listing, 3),
            Some(LineRange { start: 5, end: 5 })
        );
        assert_eq!(
            verbatim_range("= T\n\n|===\n| a\n|===\n", 3),
            None,
            "a table"
        );
    }

    #[test]
    fn reads_and_writes_attributions() {
        assert_eq!(
            attribution("[quote,Eric Scouten]"),
            Some(("quote", "Eric Scouten".to_string()))
        );
        assert_eq!(
            attribution("[verse,Anon]"),
            Some(("verse", "Anon".to_string()))
        );
        assert_eq!(
            attribution("[quote,Someone,A source]"),
            None,
            "a citation as well"
        );
        assert_eq!(attribution("[quote]"), None, "nobody to attribute to");
        assert_eq!(attribution("[source,rust]"), None);
        assert_eq!(with_attribution("quote", "Someone"), "[quote,Someone]");
    }

    #[test]
    fn recognises_block_delimiters() {
        assert!(is_delimiter("----"));
        assert!(is_delimiter("____"));
        assert!(is_delimiter("===="));
        assert!(is_delimiter("|==="));
        assert!(is_delimiter("--"));
        assert!(!is_delimiter("== A heading"));
        assert!(!is_delimiter("* an item"));
        assert!(!is_delimiter("..."), "too short to delimit");
        assert!(!is_delimiter("Body text"));
    }

    #[test]
    fn a_paragraph_stops_at_the_delimiter_that_closes_its_block() {
        let quoted = "= T\n\n[quote,Someone]\n____\nThe quoted words.\n____\n";

        assert_eq!(paragraph_range(quoted, 5), LineRange { start: 5, end: 5 });
    }

    #[test]
    fn paragraph_range_skips_lines_attached_above_the_block() {
        let titled = "= T\n\n.A title\n[.lead]\nThe paragraph\nwraps here\n\nAfter\n";

        assert_eq!(paragraph_range(titled, 3), LineRange { start: 5, end: 6 });
    }

    #[test]
    fn inserts_and_removes_single_lines() {
        let doc = "= T\n\nBody\n";

        assert_eq!(insert_line(doc, 3, ".A title"), "= T\n\n.A title\nBody\n");
        assert_eq!(remove_line("= T\n\n.A title\nBody\n", 3), "= T\n\nBody\n");
        assert_eq!(insert_line(doc, 99, "Tail"), "= T\n\nBody\nTail\n");
    }

    #[test]
    fn reads_the_text_of_a_range() {
        assert_eq!(
            text_of(DOC, LineRange { start: 3, end: 4 }),
            "First para\nsecond line"
        );
        assert_eq!(text_of(DOC, LineRange::single(6)), "== Section");
    }

    #[test]
    fn removes_one_separator_with_whole_paragraphs_and_preserves_every_other_byte() {
        let head = "Keep.  \r\n\r\n";
        let tail = "// keep this\n\nLast.";
        for separator in ["", "\r\n", "   \n"] {
            let source = format!("{head}First.\r\n\r\nSecond.\n{separator}{tail}");
            assert_eq!(
                remove_block_lines(&source, LineRange { start: 3, end: 5 }),
                format!("{head}{tail}")
            );
        }
        assert_eq!(remove_block_lines("One\n\nTwo", LineRange { start: 1, end: 3 }), "");
        assert_eq!(remove_block_lines("One\n\n\nTwo", LineRange::single(1)), "\nTwo");
    }

    #[test]
    fn replaces_a_multi_line_range_with_one_line() {
        let edited = replace(DOC, LineRange { start: 3, end: 4 }, "Rewritten");

        assert_eq!(edited, "= Title\n\nRewritten\n\n== Section\n\nTail\n");
    }

    #[test]
    fn replaces_one_line_with_several() {
        let edited = replace(DOC, LineRange::single(8), "a\n\nb");

        assert_eq!(
            edited,
            "= Title\n\nFirst para\nsecond line\n\n== Section\n\na\n\nb\n"
        );
    }

    #[test]
    fn preserves_whether_the_document_ends_in_a_newline() {
        assert!(replace("a\n", LineRange::single(1), "b").ends_with('\n'));
        assert!(!replace("a", LineRange::single(1), "b").ends_with('\n'));
    }

    #[test]
    fn preserves_untouched_blank_lines_at_the_end_of_the_document() {
        for ending in ["", "\n", "\n\n", "\n\n\n"] {
            let original = format!("One\n\nTwo{ending}");
            let edited = replace(&original, LineRange::single(1), "Three");
            assert_eq!(edited, format!("Three\n\nTwo{ending}"));
        }
    }

    #[test]
    fn inserts_a_block_before_a_line() {
        let edited = insert_block(DOC, 6, "New para");

        assert_eq!(
            edited,
            "= Title\n\nFirst para\nsecond line\n\nNew para\n\n== Section\n\nTail\n"
        );
    }

    #[test]
    fn separates_an_inserted_block_from_the_one_above() {
        let closed = "= T\n\n|===\n| a\n|===\nAfter\n";

        assert_eq!(
            insert_block(closed, 6, "image::x.png[]"),
            "= T\n\n|===\n| a\n|===\n\nimage::x.png[]\n\nAfter\n"
        );
    }

    #[test]
    fn writes_link_macros() {
        assert_eq!(
            link_macro("https://example.com", "Example"),
            "https://example.com[Example]"
        );
        assert_eq!(link_macro("mailto:a@b.c", "Mail"), "mailto:a@b.c[Mail]");
        // Without a scheme AsciiDoc would read it as text, not a target.
        assert_eq!(
            link_macro("guide.html", "The guide"),
            "link:guide.html[The guide]"
        );
        assert_eq!(link_macro(" https://x.dev ", ""), "https://x.dev[]");
        assert_eq!(
            link_macro("https://x.dev", "a ] b"),
            "https://x.dev[a \\] b]"
        );
    }

    #[test]
    fn reads_image_macros_back() {
        assert_eq!(
            image_parts("image::x.png[A dot]"),
            Some(("x.png".to_string(), "A dot".to_string()))
        );
        assert_eq!(
            image_parts("image::data:image/png;base64,AAAA[shot]"),
            Some(("data:image/png;base64,AAAA".to_string(), "shot".to_string()))
        );
        assert_eq!(
            image_parts("image::x.png[]"),
            Some(("x.png".to_string(), String::new()))
        );
    }

    #[test]
    fn reads_image_descriptions_alongside_other_attributes() {
        assert_eq!(
            image_parts("image::x.png[Alt,width=300]"),
            Some(("x.png".into(), "Alt".into()))
        );
        assert_eq!(
            image_parts(r#"image::x.png[width=300, alt = "Left, right"]"#),
            Some(("x.png".into(), "Left, right".into()))
        );
        assert_eq!(image_parts("Not an image"), None);
    }

    #[test]
    fn writes_image_macros() {
        assert_eq!(image_macro("x.png", "A dot"), "image::x.png[A dot]");
        assert_eq!(image_macro(" x.png ", ""), "image::x.png[]");
    }

    #[test]
    fn renders_a_description_with_punctuation_as_one_attribute() {
        let alt = r#"Valve, "locked" [2] & ready = yes"#;
        let written = image_macro("x.png", alt);
        assert_eq!(image_parts(&written), Some(("x.png".into(), alt.into())));
        let html = crate::render::render(&written, false).html;
        assert!(
            html.contains(r#"alt="Valve, &#34;locked&#34; &#91;2&#93; &amp; ready = yes""#),
            "{html}"
        );
        assert!(!html.contains("width="), "{html}");
    }

    #[test]
    fn image_updates_keep_original_dimensions_and_link_attributes() {
        let line =
            r#"image::old.png[Original, 320, 240, link="https://example.test/a,b",role=wide]  "#;
        let updated = update_image_macro(line, "new.png", r#"Later, "closed""#).unwrap();
        assert_eq!(
            updated,
            r#"image::new.png["Later, &#34;closed&#34;", 320, 240, link="https://example.test/a,b",role=wide]  "#
        );
        let html = crate::render::render(&updated, false).html;
        assert!(html.contains(r#"width="320" height="240""#), "{html}");
        assert!(
            html.contains(r#"href="https://example.test/a,b""#),
            "{html}"
        );
        assert!(html.contains(r#"alt="Later, &#34;closed&#34;""#), "{html}");
    }

    #[test]
    fn image_updates_edit_named_alt_or_add_it_without_moving_other_slots() {
        let line = r#"image::old.png[width=300, alt = "Left, right",height=40]"#;
        assert_eq!(
            update_image_macro(line, "new.png", "Left, right").as_deref(),
            Some(r#"image::new.png[width=300, alt = "Left, right",height=40]"#)
        );
        assert_eq!(
            update_image_macro(line, "new.png", "None").as_deref(),
            Some(r#"image::new.png[width=300, alt = "&#78;one",height=40]"#)
        );
        assert_eq!(
            update_image_macro("image::old.png[width=300, 200 ]", "new.png", "New").as_deref(),
            Some("image::new.png[width=300, 200,alt=New ]")
        );
        assert_eq!(
            update_image_macro("image::old.png[,200,80]", "new.png", "New").as_deref(),
            Some("image::new.png[New,200,80]")
        );
        assert!(
            update_image_macro("image::old.png[alt=Welcome,alt=Later]", "new.png", "New").is_none()
        );
        assert!(update_image_macro("image::old.png[Welcome]", "new[2].png", "New").is_none());
    }

    #[test]
    fn image_updates_preserve_positional_shorthand() {
        let line = "image::old.png[Original#diagram.pdf,300]";
        let updated = update_image_macro(line, "new.png", "New # display.").unwrap();
        assert_eq!(
            updated,
            r#"image::new.png[Original#diagram.pdf,300,alt="New # display."]"#
        );
        let rendered = crate::render::render(&updated, false).html;
        assert!(
            rendered.contains(r#"id="diagram" class="imageblock"#),
            "{rendered}"
        );
        assert!(rendered.contains(r#"alt="New # display.""#), "{rendered}");
        assert!(rendered.contains(r#"width="300""#), "{rendered}");
    }

    #[test]
    fn aligns_an_image_to_paper_edges_without_changing_other_options_or_roles() {
        let original = "= Manual\r\n\r\n[#gauge.frame%custom]\r\nimage::gauge.png[Gauge,96,72,pdfwidth=80pt, options = 'nofollow,noopener']\r\n";
        let mut layout = image_layout(original, 4).unwrap();
        assert!(!layout.align_to_page);
        layout.align_to_page = true;
        let (updated, line) = update_image_layout(original, 4, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(updated, original.replace("'nofollow,noopener'", "'nofollow,noopener,align-to-page'"));
        let mut layout = image_layout(&updated, line).unwrap();
        assert!(layout.align_to_page);
        layout.align_to_page = false;
        assert_eq!(update_image_layout(&updated, line, "gauge.png", "Gauge", &layout).unwrap().0, original);

        let shorthand = original.replace("%custom]", "%custom%align-to-page]");
        let mut layout = image_layout(&shorthand, 4).unwrap();
        assert!(layout.align_to_page);
        layout.align_to_page = false;
        layout.thumbnail = true;
        let (updated, _) = update_image_layout(&shorthand, 4, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(updated, original.replace(".frame%custom]", ".frame%custom.thumb]"));
    }

    #[test]
    fn overrides_an_inherited_print_alignment_and_retains_independent_options() {
        let source = "= Manual\r\n:flags: align-to-page,noopener\r\n:follow: nofollow\r\n:reordered: nofollow,align-to-page\r\n\r\nimage::gauge.png[Gauge,pdfwidth=80pt,opts=\"{flags},{follow}\"]\r\n\r\nimage::plain.png[Plain,opts={reordered}]\r\n";
        let mut layout = image_layout(source, 6).unwrap();
        assert!(layout.align_to_page);
        assert!(!image_layout(source, 8).unwrap().align_to_page);
        assert_eq!(update_image_layout(source, 6, "gauge.png", "Gauge", &layout).unwrap().0, source);
        layout.align_to_page = false;
        let (updated, _) = update_image_layout(source, 6, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(updated, source.replace("{flags},{follow}", "noopener,{follow}"));
    }

    #[test]
    fn creates_a_layout_that_renders_in_the_html_preview() {
        let wanted = ImageLayout {
            width: "256".into(),
            height: "128".into(),
            pdf_width: "35vw".into(),
            scaled_width: "80%".into(),
            align: "center".into(),
            float: "right".into(),
            link: "https://example.test/guide?model=4&part=2".into(),
            caption: "Installing the valve".into(),
            ..Default::default()
        };
        let src = image_with_layout("assembly.png", "Valve", &wanted).unwrap();
        assert_eq!(
            src,
            ".Installing the valve\nimage::assembly.png[Valve,width=256,height=128,pdfwidth=35vw,scaledwidth=80%,align=center,float=right,link=\"https://example.test/guide?model=4&part=2\"]"
        );
        assert_eq!(image_layout(&src, 2), Some(wanted));
        let html = crate::render::render(&src, true).html;
        assert!(
            html.contains(r#"class="imageblock right text-center""#),
            "{html}"
        );
        assert!(
            html.contains(r#"alt="Valve" width="256" height="128""#),
            "{html}"
        );
        assert!(
            html.contains(r#"href="https://example.test/guide?model=4&amp;part=2""#),
            "{html}"
        );
        assert!(html.contains("Figure 1. Installing the valve"), "{html}");
    }

    #[test]
    fn applies_only_changed_layout_fields_in_their_original_locations() {
        let src = "Before\r\n\r\n.Original caption  \r\n[[valve]]\r\n[align = right,role=detail]\r\nimage::old.png[Valve, 320 , 160, pdfwidth = 45% ,role=\"figure wide\"]  \r\n\r\nAfter\r\n";
        let mut layout = image_layout(src, 6).unwrap();
        assert_eq!(layout.width, "320");
        assert_eq!(layout.height, "160");
        assert_eq!(layout.align, "right");
        assert_eq!(layout.caption, "Original caption");
        assert_eq!(layout.pdf_width, "45%");
        assert_eq!(
            update_image_layout(src, 6, "old.png", "Valve", &layout).unwrap(),
            (src.into(), 6),
        );
        layout.width = "480".into();
        layout.height = "240".into();
        layout.align = "center".into();
        let (edited, line) = update_image_layout(src, 6, "new.png", "New valve", &layout).unwrap();
        assert_eq!(line, 6);
        assert_eq!(
            edited,
            "Before\r\n\r\n.Original caption  \r\n[[valve]]\r\n[align = center,role=detail]\r\nimage::new.png[New valve, 480 , 240, pdfwidth = 45% ,role=\"figure wide\"]  \r\n\r\nAfter\r\n"
        );
        assert_eq!(image_layout(&edited, 6), Some(layout));
        let html = crate::render::render(&edited, true).html;
        assert!(
            html.contains(r#"id="valve" class="imageblock text-center figure wide""#),
            "{html}"
        );
    }

    #[test]
    fn clearing_image_overrides_removes_fallbacks_and_retains_unrelated_source() {
        let src = "[align=left]\n[#figure.float, align=right, link=guide.html]\nimage::example.png[Alt,240,120,align=center,opts=nofollow]\n\nNext.";
        let mut layout = image_layout(src, 3).unwrap();
        assert_eq!(layout.align, "center");
        layout.align.clear();
        layout.width.clear();
        layout.height.clear();
        layout.caption = "New figure".into();
        let (updated, line) = update_image_layout(src, 3, "example.png", "Alt", &layout).unwrap();
        assert_eq!(line, 3);
        assert_eq!(
            updated,
            ".New figure\n[#figure.float, link=guide.html]\nimage::example.png[Alt,opts=nofollow]\n\nNext."
        );
        assert_eq!(image_layout(&updated, line), Some(layout));
    }

    #[test]
    fn replaces_a_named_image_title_with_a_portable_figure_caption() {
        let src = "[caption=\"Plate A. \",title=Overridden]\n.Older title\nimage::x.png[Original,title=\"Current title\",320]\n";
        let mut layout = image_layout(src, 3).unwrap();
        assert_eq!(layout.caption, "Current title");
        layout.caption = "Revised title".into();
        let (updated, line) = update_image_layout(src, 3, "x.png", "Original", &layout).unwrap();
        assert_eq!(
            updated,
            "[caption=\"Plate A. \"]\n.Revised title\nimage::x.png[Original,,320]\n"
        );
        assert_eq!(line, 3);
        assert_eq!(image_layout(&updated, line), Some(layout.clone()));
        layout.caption.clear();
        let (updated, line) =
            update_image_layout(&updated, line, "x.png", "Original", &layout).unwrap();
        assert_eq!(line, 2);
        assert_eq!(
            updated,
            "[caption=\"Plate A. \"]\nimage::x.png[Original,,320]\n"
        );
        assert_eq!(image_layout(&updated, line), Some(layout));
    }

    #[test]
    fn rejects_invalid_layout_changes_while_preserving_legacy_dimensions() {
        let src = "image::x.png[Image,75%,align={figure-align}]";
        let mut layout = image_layout(src, 1).unwrap();
        layout.caption = "Assembly".into();
        let (updated, line) = update_image_layout(src, 1, "x.png", "Image", &layout).unwrap();
        assert_eq!(line, 2);
        assert_eq!(
            updated,
            ".Assembly\nimage::x.png[Image,75%,align={figure-align}]"
        );
        layout.width = "No width".into();
        assert!(update_image_layout(src, 1, "x.png", "Image", &layout).is_err());
        layout.width = "240".into();
        layout.pdf_width = "0mm".into();
        assert!(update_image_layout(src, 1, "x.png", "Image", &layout).is_err());
    }

    #[test]
    fn visual_placement_recognizes_and_replaces_only_positioning_roles() {
        let src = "[#figure.rounded.right.text-left]\nimage::example.png[Alt,240]\n";
        let mut layout = image_layout(src, 2).unwrap();
        assert_eq!(layout.align, "left");
        assert_eq!(layout.float, "right");
        layout.align = "center".into();
        layout.float.clear();
        layout.caption = ".NET diagram".into();
        let (updated, line) = update_image_layout(src, 2, "example.png", "Alt", &layout).unwrap();
        assert_eq!(
            updated,
            ".&#46;NET diagram\n[#figure.rounded]\nimage::example.png[Alt,240,align=center]\n"
        );
        assert_eq!(line, 3);
        assert_eq!(image_layout(&updated, line), Some(layout));
        let html = crate::render::render(&updated, true).html;
        assert!(
            html.contains(r#"id="figure" class="imageblock text-center rounded""#),
            "{html}"
        );
        assert!(html.contains("Figure 1. &#46;NET diagram"), "{html}");
    }

    #[test]
    fn image_placement_reads_references_at_its_line_and_overrides_only_the_chosen_value() {
        let body = "= Guide\r\n:place: right\r\n:wrap: left\r\n\r\nimage::example.png[Alt,240, align = \"{place}\", float={wrap}, opts=nofollow]\r\n\r\n:place: left\r\n\r\nKeep this.\r\n";
        let mut layout = image_layout(body, 5).unwrap();
        assert_eq!((&*layout.align, &*layout.float), ("right", "left"));
        assert!(layout.align_inherited && layout.float_inherited);
        assert_eq!(
            update_image_layout(body, 5, "example.png", "Alt", &layout)
                .unwrap()
                .0,
            body
        );
        layout.align_inherited = false;
        let (updated, line) = update_image_layout(body, 5, "example.png", "Alt", &layout).unwrap();
        assert_eq!(updated, body.replace("\"{place}\"", "\"right\""));
        assert_eq!(image_layout(&updated, line), Some(layout));
        let html = crate::render::render(body, true).html;
        assert!(
            html.contains("class=\"imageblock left text-right\""),
            "{html}"
        );
    }

    #[test]
    fn image_placement_removes_only_a_reference_that_supplies_the_selected_role() {
        let body = "= Guide\n:alignment-role: text-right\n:group-role: inspection\n:wrapping-role: left\n\nimage::example.png[Alt,role=\"audit {alignment-role} {group-role} {wrapping-role}\",opts=nofollow]\n";
        let mut layout = image_layout(body, 6).unwrap();
        assert!(layout.align_inherited && layout.float_inherited);
        layout.align = "center".into();
        layout.align_inherited = false;
        let (updated, line) = update_image_layout(body, 6, "example.png", "Alt", &layout).unwrap();
        assert_eq!(
            updated,
            body.replace("audit {alignment-role} {group-role}", "audit {group-role}")
                .replace("opts=nofollow]", "opts=nofollow,align=center]")
        );
        assert_eq!(image_layout(&updated, line), Some(layout.clone()));

        let mixed = body.replace(
            ":alignment-role: text-right",
            ":alignment-role: text-right extra",
        );
        assert!(
            update_image_layout(&mixed, 6, "example.png", "Alt", &layout)
                .is_err_and(|error| error.contains("other roles"))
        );
    }

    #[test]
    fn copies_only_the_unchanged_roles_from_a_shared_placement_setting() {
        let src = "= Guide\r\n:placement: text-right inspection report\r\n:meta-role: detail\r\n\r\nimage::gauge.png[Gauge,80,60,role=\"quality  {placement}   {meta-role}\",pdfwidth=80pt]\r\n\r\nimage::other.png[Other,80,60,role=\"quality  {placement}   {meta-role}\",pdfwidth=80pt]\r\n";
        let mut layout = image_layout(src, 5).unwrap();
        assert!(layout.has_shared_placement_roles);
        assert!(layout.align_inherited);
        layout.align = "center".into();
        layout.align_inherited = false;
        assert!(update_image_layout(src, 5, "gauge.png", "Gauge", &layout).is_err());
        layout.use_current_placement_roles = true;
        let (updated, line) = update_image_layout(src, 5, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            src.replacen(
                "quality  {placement}   {meta-role}\",pdfwidth=80pt]",
                "quality  inspection report   {meta-role}\",pdfwidth=80pt,align=center]",
                1,
            )
        );
        let changed = image_layout(&updated, line).unwrap();
        assert_eq!(changed.align, "center");
        assert!(!changed.has_shared_placement_roles);
        assert!(image_layout(&updated, 7).unwrap().align_inherited);

        let ambiguous = src.replace("inspection report", "inspection & report");
        assert!(update_image_layout(&ambiguous, 5, "gauge.png", "Gauge", &layout).is_err());
    }

    #[test]
    fn copies_local_roles_when_changing_a_shared_float_and_thumbnail() {
        let src = ":layout: right th noborder publication\n\nimage::gauge.png[Gauge,80,60,role='{layout} detail']\n";
        let mut layout = image_layout(src, 3).unwrap();
        assert!(
            layout.float_inherited
                && layout.thumbnail_inherited
                && layout.hide_print_border_inherited
        );
        layout.use_current_placement_roles = true;
        layout.float = "left".into();
        layout.float_inherited = false;
        layout.thumbnail = false;
        layout.thumbnail_inherited = false;
        let (updated, line) = update_image_layout(src, 3, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            src.replace(
                "'{layout} detail']",
                "'noborder publication detail',float=left]"
            )
        );
        let changed = image_layout(&updated, line).unwrap();
        assert_eq!(changed.float, "left");
        assert!(changed.hide_print_border && !changed.thumbnail);
    }

    #[test]
    fn copies_only_retained_dotted_shorthand_roles_when_overriding_placement() {
        let src = "= Guide\r\n:placement: text-right.inspection.th.noborder\r\n\r\n[#gauge.quality.{placement}.detail%interactive]\r\nimage::gauge.png[Gauge,80,60,opts=nofollow,pdfwidth=80pt]\r\n\r\n[#reference.quality.{placement}.detail]\r\nimage::other.png[Other,80,60,pdfwidth=80pt]\r\n";
        let mut layout = image_layout(src, 5).unwrap();
        assert_eq!(layout.align, "right");
        assert!(layout.align_inherited);
        assert!(layout.thumbnail && layout.thumbnail_inherited);
        assert!(layout.hide_print_border && layout.hide_print_border_inherited);
        assert!(layout.has_shared_placement_roles);
        assert_eq!(
            update_image_layout(src, 5, "gauge.png", "Gauge", &layout)
                .unwrap()
                .0,
            src
        );

        layout.align = "center".into();
        layout.align_inherited = false;
        assert!(
            update_image_layout(src, 5, "gauge.png", "Gauge", &layout)
                .is_err_and(|error| error.contains("Use current styles"))
        );
        layout.use_current_placement_roles = true;
        let (updated, line) = update_image_layout(src, 5, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            src.replacen(".{placement}", ".inspection.th.noborder", 1)
                .replacen("pdfwidth=80pt]", "pdfwidth=80pt,align=center]", 1)
        );
        let current = image_layout(&updated, line).unwrap();
        assert_eq!(current.align, "center");
        assert!(current.thumbnail && !current.thumbnail_inherited);
        assert!(current.hide_print_border && !current.hide_print_border_inherited);
        assert!(image_layout(&updated, 8).unwrap().align_inherited);

        let unsafe_source =
            src.replace("text-right.inspection.th.noborder", "text-right inspection");
        assert!(
            update_image_layout(&unsafe_source, 5, "gauge.png", "Gauge", &layout)
                .is_err_and(|error| error.contains("cannot be copied safely"))
        );
    }

    #[test]
    fn image_caption_numbering_preserves_the_live_sequence_and_literal_braces() {
        let input = ".Gauge reading\r\nimage::gauge.png[Dial,caption='Plate {counter:plate:4}. ']\r\n";
        let mut layout = image_layout(input, 2).unwrap();
        assert_eq!(layout.caption_prefix.as_deref(), Some("Plate "));
        let counter = layout.caption_sequence.as_ref().unwrap();
        assert_eq!(counter.name, "plate");
        assert_eq!(counter.start, "4");
        assert_eq!(counter.suffix, ". ");
        assert_eq!(update_image_layout(input, 2, "gauge.png", "Dial", &layout).unwrap().0, input);
        layout.caption_prefix = Some("Drawing ".into());
        layout.caption_sequence.as_mut().unwrap().suffix = " — ".into();
        let edited = update_image_layout(input, 2, "gauge.png", "Dial", &layout).unwrap().0;
        assert_eq!(edited, input.replace("Plate {counter:plate:4}. ", "Drawing {counter:plate:4} — "));
        let literal = input.replace("{counter:plate:4}", "&#123;counter:plate:4&#125;");
        assert!(image_layout(&literal, 2).unwrap().caption_sequence.is_none());
    }

    #[test]
    fn replaces_a_theme_frame_without_rewriting_other_roles() {
        let src = ":frame: inspection-frame audit\n\nimage::gauge.png[Gauge,role=\"quiet {frame} detail\"]\n";
        let mut layout = image_layout(src, 3).unwrap();
        let origin = layout.template_frame.roles["inspection-frame"];
        assert!(origin.inherited && origin.shared);
        layout.template_frame.change = Some(FrameChange {
            previous: vec!["inspection-frame".into()],
            selected: "service-frame".into(),
        });
        assert!(layout.template_frame.copies_shared_role());
        assert!(
            update_image_layout(src, 3, "gauge.png", "Gauge", &layout)
                .is_err_and(|error| error.contains("Use current styles"))
        );
        layout.use_current_placement_roles = true;
        let (updated, _) = update_image_layout(src, 3, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(updated, src.replace("{frame} detail", "audit detail service-frame"));
    }

    #[test]
    fn overrides_a_named_placement_assembled_from_attribute_fragments() {
        let src = ":start: ri\n:end: ght\n:tail: ft\n\nimage::gauge.png[Gauge,align='{start}{END}',float=le{tail}]\n";
        let mut layout = image_layout(src, 5).unwrap();
        assert_eq!(layout.align, "right");
        assert_eq!(layout.float, "left");
        assert!(layout.align_inherited && layout.float_inherited);
        layout.align = "center".into();
        layout.align_inherited = false;
        assert_eq!(
            update_image_layout(src, 5, "gauge.png", "Gauge", &layout).unwrap().0,
            src.replace("{start}{END}", "center")
        );
    }

    #[test]
    fn overrides_an_interpolated_shorthand_role_without_changing_neighboring_aliases() {
        let src = "= Guide\r\n:side-start: ri\r\n:side-end: ght\r\n:frame: th.noborder\r\n:category: tooling\r\n\r\n[#gauge.audit.text-{side-start}{SIDE-END}.{frame}.{category}%interactive]\r\nimage::gauge.png[Gauge,80,60,opts=nofollow,pdfwidth=80pt]\r\n\r\n[.text-{side-start}{side-end}.inspection]\r\nimage::other.png[Other,80,60]\r\n";
        let mut layout = image_layout(src, 8).unwrap();
        assert_eq!(layout.align, "right");
        assert!(layout.align_inherited);
        assert!(layout.thumbnail_inherited && layout.hide_print_border_inherited);
        assert_eq!(
            update_image_layout(src, 8, "gauge.png", "Gauge", &layout)
                .unwrap()
                .0,
            src
        );
        layout.align = "center".into();
        layout.align_inherited = false;
        let (updated, line) = update_image_layout(src, 8, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            src.replacen(".text-{side-start}{SIDE-END}", "", 1)
                .replace("pdfwidth=80pt]", "pdfwidth=80pt,align=center]")
        );
        let current = image_layout(&updated, line).unwrap();
        assert_eq!(current.align, "center");
        assert!(current.thumbnail_inherited && current.hide_print_border_inherited);
        assert!(image_layout(&updated, 11).unwrap().align_inherited);
    }

    #[test]
    fn keeps_other_styles_from_a_partially_interpolated_named_role() {
        let src = ":side: right inspection\n:part: ft\n:optional:\n\nimage::gauge.png[Gauge,80,60,role='audit  text-{side}   le{part}{optional}',pdfwidth=80pt]\n";
        let mut layout = image_layout(src, 5).unwrap();
        assert_eq!(layout.align, "right");
        assert!(layout.align_inherited && layout.float_inherited);
        assert_eq!(layout.float, "left");
        assert!(layout.has_shared_placement_roles);
        layout.align = "center".into();
        layout.align_inherited = false;
        assert!(
            update_image_layout(src, 5, "gauge.png", "Gauge", &layout)
                .is_err_and(|error| error.contains("Use current styles"))
        );
        layout.use_current_placement_roles = true;
        let (updated, line) = update_image_layout(src, 5, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            src.replace("text-{side}", "inspection")
                .replace("pdfwidth=80pt]", "pdfwidth=80pt,align=center]")
        );
        assert!(image_layout(&updated, line).unwrap().float_inherited);
    }

    #[test]
    fn distinguishes_escaped_missing_and_ambiguous_interpolated_shorthand() {
        let src =
            ":side: right inspection\n\n[.audit.text-{side}.tooling]\nimage::gauge.png[Gauge]\n";
        let mut layout = image_layout(src, 4).unwrap();
        assert!(!layout.align_inherited);
        layout.align = "center".into();
        assert!(
            update_image_layout(src, 4, "gauge.png", "Gauge", &layout)
                .is_err_and(|error| error.contains("cannot be copied safely"))
        );
        let safe = src.replace("right inspection", "right");
        for expression in [r"text-\{side}", "text-{side}{missing}"] {
            let original = safe.replace("text-{side}", expression);
            let mut observed = image_layout(&original, 4).unwrap();
            assert_eq!(observed.align, "");
            observed.align = "center".into();
            let (changed, _) =
                update_image_layout(&original, 4, "gauge.png", "Gauge", &observed).unwrap();
            assert_eq!(changed, original.replace("[Gauge]", "[Gauge,align=center]"));
        }
        let drop = safe
            .replace(":side: right\n", ":side: right\n:attribute-missing: drop\n")
            .replace("text-{side}", "text-{side}{missing}");
        let mut layout = image_layout(&drop, 5).unwrap();
        assert_eq!(layout.align, "right");
        assert!(layout.align_inherited);
        layout.align = "center".into();
        layout.align_inherited = false;
        let (updated, _) = update_image_layout(&drop, 5, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            drop.replace(".text-{side}{missing}", "")
                .replace("[Gauge]", "[Gauge,align=center]")
        );
    }

    #[test]
    fn can_clear_a_named_placement_role_without_unmasking_lower_roles() {
        let src = "[.text-right.rounded]\nimage::example.png[Alt,role=\"text-left\"]";
        let mut layout = image_layout(src, 2).unwrap();
        assert_eq!(layout.align, "left");
        layout.align.clear();
        let (updated, _) = update_image_layout(src, 2, "example.png", "Alt", &layout).unwrap();
        assert_eq!(updated, "[.rounded]\nimage::example.png[Alt,role=\"\"]");
        let html = crate::render::render(&updated, true).html;
        assert!(!html.contains("imageblock rounded"), "{html}");
        assert!(!html.contains("imageblock text-"), "{html}");
    }

    #[test]
    fn toggles_a_block_thumbnail_without_rewriting_existing_roles() {
        let src = "[#figure.rounded.right]\r\nimage::example.png[Alt,240,120, opts=nofollow]\r\n\r\nNext.\r\n";
        let mut layout = image_layout(src, 2).unwrap();
        assert!(!layout.thumbnail);
        layout.thumbnail = true;
        let (framed, line) = update_image_layout(src, 2, "example.png", "Alt", &layout).unwrap();
        assert_eq!(framed, src.replace(".right]", ".right.thumb]"));
        assert!(image_layout(&framed, line).unwrap().thumbnail);
        assert!(
            crate::render::render(&framed, true)
                .html
                .contains("imageblock rounded right thumb")
        );
        layout.thumbnail = false;
        assert_eq!(
            update_image_layout(&framed, line, "example.png", "Alt", &layout)
                .unwrap()
                .0,
            src
        );
    }

    #[test]
    fn sets_independent_html_and_pdf_frame_roles_on_the_same_figure() {
        let src = "image::gauge.png[Gauge,80,60,pdfwidth=80pt]";
        let mut layout = image_layout(src, 1).unwrap();
        layout.thumbnail = true;
        layout.hide_print_border = true;
        let (updated, line) = update_image_layout(src, 1, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(
            updated,
            src.replace("80pt]", "80pt,role=\"thumb noborder\"]")
        );
        assert_eq!(image_layout(&updated, line), Some(layout.clone()));
        layout.hide_print_border = false;
        let (restored, line) =
            update_image_layout(&updated, line, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(restored, updated.replace(" noborder", ""));
        assert_eq!(image_layout(&restored, line), Some(layout));
    }

    #[test]
    fn restores_a_template_frame_without_losing_other_inherited_roles() {
        let src = "= Guide\r\n:no-frame: noborder\r\n:detail-role: inspection\r\n\r\nimage::gauge.png[Gauge,80,60,role=\"quality {no-frame} {detail-role}\",pdfwidth=80pt]\r\n";
        let mut layout = image_layout(src, 5).unwrap();
        assert!(layout.hide_print_border && layout.hide_print_border_inherited);
        layout.hide_print_border = false;
        layout.hide_print_border_inherited = false;
        let (updated, line) = update_image_layout(src, 5, "gauge.png", "Gauge", &layout).unwrap();
        assert_eq!(updated, src.replace(" {no-frame}", ""));
        assert_eq!(image_layout(&updated, line), Some(layout.clone()));
        let mixed = src.replace(":no-frame: noborder", ":no-frame: noborder retained");
        assert!(
            update_image_layout(&mixed, 5, "gauge.png", "Gauge", &layout)
                .is_err_and(|error| error.contains("other roles"))
        );
    }

    #[test]
    fn clears_thumbnail_alias_without_unmasking_other_block_roles() {
        let src = "[.fallback]\nimage::example.png[Alt,role=th, opts=nofollow]\n";
        let mut layout = image_layout(src, 2).unwrap();
        assert!(layout.thumbnail);
        assert_eq!(
            update_image_layout(src, 2, "example.png", "Alt", &layout)
                .unwrap()
                .0,
            src
        );
        layout.thumbnail = false;
        let (edited, line) = update_image_layout(src, 2, "example.png", "Alt", &layout).unwrap();
        assert_eq!(edited, src.replace("role=th", "role=\"\""));
        assert!(!image_layout(&edited, line).unwrap().thumbnail);
        assert!(
            !crate::render::render(&edited, true)
                .html
                .contains("imageblock fallback")
        );
    }

    #[test]
    fn keeps_an_authored_thumbnail_in_a_masked_role_declaration() {
        let src = "[.fallback.thumb]\nimage::example.png[Alt,role=\"quiet\"]\n";
        let mut layout = image_layout(src, 2).unwrap();
        assert!(!layout.thumbnail);
        layout.thumbnail = true;
        let (framed, line) = update_image_layout(src, 2, "example.png", "Alt", &layout).unwrap();
        assert_eq!(framed, src.replace("quiet", "quiet thumb"));
        layout.thumbnail = false;
        assert_eq!(
            update_image_layout(&framed, line, "example.png", "Alt", &layout)
                .unwrap()
                .0,
            src
        );
    }

    #[test]
    fn inserts_a_block_past_the_end() {
        assert_eq!(insert_block("a\n", 99, "b"), "a\n\nb\n");
    }

    #[test]
    fn finds_the_rows_between_table_delimiters() {
        let doc = "= T\n\n.A table\n[cols=\"1,2\"]\n|===\n| a | b\n| c | d\n|===\n\nAfter\n";

        assert_eq!(table_range(doc, 3), Some(LineRange { start: 6, end: 7 }));
    }

    #[test]
    fn reads_and_rewrites_plain_column_widths() {
        let doc = "= T\n\n.A table\n[cols=\"1,2\"]\n|===\n| a | b\n|===\n";

        assert_eq!(
            columns_attribute(doc, 3),
            Columns::Widths {
                line: 4,
                values: vec!["1".to_string(), "2".to_string()]
            }
        );
        assert_eq!(
            with_columns(
                "[cols=\"1,2\",options=\"header\"]",
                &["1".to_string(), "1".to_string()]
            ),
            "[cols=\"1,1\",options=\"header\"]"
        );
    }

    #[test]
    fn leaves_alone_the_column_specs_it_cannot_keep_in_step() {
        let repeated = "= T\n\n[cols=\"3*\"]\n|===\n| a\n|===\n";
        let aligned = "= T\n\n[cols=\"^1,>2\"]\n|===\n| a\n|===\n";
        let none = "= T\n\n|===\n| a\n|===\n";

        assert_eq!(columns_attribute(repeated, 3), Columns::Opaque);
        assert_eq!(columns_attribute(aligned, 3), Columns::Opaque);
        assert_eq!(columns_attribute(none, 3), Columns::Implicit);
    }

    #[test]
    fn refuses_tables_it_cannot_address() {
        assert_eq!(table_range("= T\n\n|===\n|===\n", 3), None, "no rows");
        assert_eq!(table_range("= T\n\n|===\n| a\n", 3), None, "never closed");
        assert_eq!(table_range("= T\n\nA paragraph\n", 3), None);
    }

    #[test]
    fn recognises_admonition_labels() {
        assert_eq!(admonition_lead("NOTE: something"), Some("NOTE: "));
        assert_eq!(admonition_lead("WARNING: careful"), Some("WARNING: "));
        assert_eq!(admonition_lead("NOTE:no space"), None);
        assert_eq!(admonition_lead("Note: lowercase"), None);
        assert_eq!(admonition_lead("NOTE"), None);
        assert_eq!(admonition_lead("Body text"), None);
    }

    #[test]
    fn matches_labels_to_their_canonical_form() {
        assert_eq!(admonition_label("NOTE: text"), Some("NOTE"));
        assert_eq!(admonition_label("WARNING: "), Some("WARNING"));
        assert_eq!(admonition_label("TIP"), Some("TIP"));
        assert_eq!(admonition_label("Nope"), None);
    }

    #[test]
    fn recognises_block_titles() {
        assert!(is_block_title(".Things that work"));
        assert!(!is_block_title(". a list item"));
        assert!(!is_block_title("...."), "a delimiter");
        assert!(!is_block_title("..nested title"));
        assert!(!is_block_title("."));
        assert!(!is_block_title("Body text"));
    }

    #[test]
    fn finds_a_title_above_its_block() {
        let doc = "= T\n\n.A table\n[cols=\"1,2\"]\n|===\n| a\n|===\n";

        // Recorded line is the title itself.
        assert_eq!(block_title_line(doc, 3), Some(3));
        // Or an attribute line above it.
        let attrs_first = "= T\n\n[cols=\"1,2\"]\n.A table\n|===\n";
        assert_eq!(block_title_line(attrs_first, 3), Some(4));
    }

    #[test]
    fn finds_no_title_when_there_is_none() {
        assert_eq!(block_title_line("= T\n\nJust a paragraph\n", 3), None);
        assert_eq!(block_title_line("= T\n\nNOTE: an admonition\n", 3), None);
        assert_eq!(block_title_line("= T\n\n", 3), None);
    }

    #[test]
    fn writes_titles_back() {
        assert_eq!(block_title_text(".A table"), "A table");
        assert_eq!(as_title("A table"), ".A table");
        assert_eq!(as_title(" folded\nover lines "), ".folded over lines");
    }

    #[test]
    fn recognises_list_markers() {
        assert_eq!(list_marker("* item"), Some("*"));
        assert_eq!(list_marker("- item"), Some("-"));
        assert_eq!(list_marker("** nested"), Some("**"));
        assert_eq!(list_marker(". step"), Some("."));
        assert_eq!(list_marker("  * indented"), Some("*"));
        assert_eq!(
            list_marker(".Block title"),
            None,
            "no space after the marker"
        );
        assert_eq!(list_marker("----"), None, "a delimiter, not a marker");
        assert_eq!(list_marker("*-* mixed"), None);
        assert_eq!(list_marker("1. numbered"), None, "cannot be written back");
        assert_eq!(list_marker("text"), None);
        assert_eq!(list_marker("*  "), None, "a marker with no item text");
    }

    #[test]
    fn list_range_skips_an_attached_title() {
        let doc = "= T\n\n.A title\n* one\n* two\n\nAfter\n";

        assert_eq!(list_range(doc, 3), Some(LineRange { start: 4, end: 5 }));
    }

    #[test]
    fn list_range_needs_at_least_one_item() {
        assert_eq!(list_range("= T\n\nJust a paragraph\n", 3), None);
    }

    #[test]
    fn turns_a_paragraph_into_a_single_item() {
        assert_eq!(as_list("Some text", Some('*')), "* Some text");
        assert_eq!(
            as_list("wrapped\nover lines", Some('.')),
            ". wrapped over lines"
        );
    }

    #[test]
    fn swaps_markers_while_keeping_depth() {
        let list = "* one\n** nested\n* two";

        assert_eq!(as_list(list, Some('.')), ". one\n.. nested\n. two");
        assert_eq!(as_list(list, Some('-')), "- one\n-- nested\n- two");
    }

    #[test]
    fn turns_a_list_back_into_paragraphs() {
        assert_eq!(as_list("* one\n* two", None), "one\n\ntwo");
    }

    #[test]
    fn keeps_an_items_hard_breaks_when_removing_list_markers() {
        assert_eq!(
            as_list("* One +\n +\nTwo\n* Three", None),
            "One +\n +\nTwo\n\nThree"
        );
    }

    #[test]
    fn keeps_an_items_hard_breaks_when_changing_list_markers() {
        assert_eq!(
            as_list("* One +\n +\nTwo\n** Three", Some('.')),
            ". One +\n +\nTwo\n.. Three"
        );
    }

    #[test]
    fn keeps_hard_break_padding_and_continuation_indent() {
        let text = "One  + \t\n  Two\n{empty} +\n +\nThree\n+\nFour\t+\nFive+";

        assert_eq!(
            hard_break_markers(text).collect::<Vec<_>>(),
            [(" + \t", "  "), ("{empty} +", ""), (" +", "")]
        );
    }

    #[test]
    fn leaves_body_text_alone() {
        assert_eq!(as_list("Some text", None), "Some text");
    }

    #[test]
    fn recognises_heading_lines() {
        assert_eq!(heading_level("== Section"), Some(2));
        assert_eq!(heading_level("====== Deep"), Some(6));
        assert_eq!(heading_level("======= Too deep"), None);
        assert_eq!(heading_level("==Section"), None, "a space is required");
        assert_eq!(heading_level("Body text"), None);
    }

    #[test]
    fn strips_and_applies_heading_prefixes() {
        assert_eq!(heading_text("=== Deep section"), "Deep section");
        assert_eq!(heading_text("Body text"), "Body text");
        assert_eq!(as_block("Title", Some(2)), "== Title");
        assert_eq!(as_block("Title", None), "Title");
        assert_eq!(as_block("Two\nlines", Some(1)), "= Two lines");
    }
}
