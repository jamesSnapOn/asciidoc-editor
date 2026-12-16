//! Visual editing for include directives authored in the current document.

pub(crate) mod compose;
mod paths;

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::LazyLock,
};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, SimpleBlockStyle},
    inlines::InlineNode,
    parser::{Fidelity, Transform},
};
use regex::Regex;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IncludeProperties {
    pub(crate) target: String,
    pub(crate) tags: String,
    pub(crate) lines: String,
    pub(crate) level_offset: String,
    pub(crate) indent: String,
    pub(crate) encoding: String,
    pub(crate) missing_file: MissingInclude,
}

pub(crate) enum IncludePlacement {
    Document,
    SourceCode(String),
    Literal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MissingInclude {
    #[default]
    Required,
    Optional,
    Preserve,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TagRule {
    pub(crate) selector: String,
    pub(crate) include: bool,
}

impl TagRule {
    pub(crate) fn label(&self) -> String {
        match (self.selector.as_str(), self.include) {
            ("*", true) => "Include all tagged regions".into(),
            ("*", false) => "Exclude all tagged regions".into(),
            ("**", true) => "Include the whole file without tag markers".into(),
            ("**", false) => "Start with an empty selection".into(),
            (tag, true) => format!("Include {tag}"),
            (tag, false) => format!("Exclude {tag}"),
        }
    }
}

pub(crate) fn visual_tag_rules(value: &str) -> Option<Vec<TagRule>> {
    if value.contains(',') && value.contains(';') {
        return None;
    }
    let mut seen = HashSet::new();
    value
        .split([',', ';'])
        .map(str::trim)
        .filter(|rule| !rule.is_empty())
        .map(|rule| {
            let (selector, include) = rule
                .strip_prefix('!')
                .map_or((rule, true), |name| (name, false));
            (visual_tag_name(selector) && seen.insert(selector)).then(|| TagRule {
                selector: selector.into(),
                include,
            })
        })
        .collect()
}

pub(crate) fn tag_rule_value(rules: &[TagRule], previous: &str) -> String {
    let separator = if previous.contains(',') { "," } else { ";" };
    rules
        .iter()
        .map(|rule| {
            if rule.include {
                rule.selector.clone()
            } else {
                format!("!{}", rule.selector)
            }
        })
        .collect::<Vec<_>>()
        .join(separator)
}

/// Discover complete, selectable tags in the actual target bytes. Extensions
/// and comment prefixes are irrelevant to Asciidoctor's tag scanner.
pub(crate) fn paired_tags(source: &str) -> Vec<String> {
    let mut open = Vec::new();
    let mut pairs = Vec::new();
    let mut malformed = HashSet::new();
    for (index, line) in source.lines().enumerate() {
        let Some((opening, name)) = tag_marker(line) else {
            continue;
        };
        let name = name.as_str();
        if opening {
            open.push((name, index));
        } else if open.last().is_some_and(|(active, _)| *active == name) {
            pairs.extend(open.pop());
        } else if let Some(position) = open.iter().rposition(|(active, _)| *active == name) {
            malformed.extend(open.drain(position..).map(|(name, _)| name));
        } else {
            malformed.insert(name);
        }
    }
    malformed.extend(open.into_iter().map(|(name, _)| name));
    pairs.sort_unstable_by_key(|(_, line)| *line);
    let mut seen = HashSet::new();
    pairs
        .into_iter()
        .filter_map(|(name, _)| {
            (selectable_tag_name(name) && !malformed.contains(name) && seen.insert(name))
                .then(|| name.to_owned())
        })
        .collect()
}

pub(crate) fn tag_marker(line: &str) -> Option<(bool, regex::Match<'_>)> {
    static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(tag|end)::(\S+?)\[\]").expect("valid include tag directive")
    });
    let marker = DIRECTIVE.captures_iter(line).find(|caps| {
        matches!(
            line.as_bytes()
                .get(caps.get(0).expect("tag directive").end()),
            None | Some(b' ' | b'\r' | b'\n')
        )
    })?;
    Some((&marker[1] == "tag", marker.get(2).expect("tag name")))
}

pub(crate) fn selectable_tag_name(name: &str) -> bool {
    name.trim() == name && !matches!(name, "*" | "**") && visual_tag_name(name)
}

fn visual_tag_name(name: &str) -> bool {
    valid_tag(name) && !name.starts_with('!') && !name.contains([',', ';', '{', '}'])
}

const UNMAPPED: &str = "This line does not contain a standalone include directive.";

fn synthetic_include_line(document: &Document<'_>, rendered_line: usize) -> Option<usize> {
    let origin = document.source_map().origin_at(rendered_line, 1);
    if origin.file.is_some() || origin.fidelity != Fidelity::Synthetic(Transform::SecureLinkRewrite)
    {
        return None;
    }
    Some(origin.line)
}

#[derive(Default)]
pub(crate) struct PreviewIncludes {
    pub markers: HashMap<usize, String>,
    pub targets: HashMap<usize, String>,
}

/// Keep the resolved spelling from this parse, including any active attribute
/// overrides. The DOM only needs the source line to identify an include.
pub(crate) fn preview_link_map(document: &Document<'_>, source: &str) -> PreviewIncludes {
    let mut targets = HashMap::new();
    let markers = preview_links(document, source)
        .into_iter()
        .map(|(block, preview)| {
            let lines = preview
                .links
                .into_iter()
                .map(|link| {
                    let Some(link) = link else {
                        return String::new();
                    };
                    targets.insert(link.line, link.target.to_owned());
                    link.line.to_string()
                })
                .collect::<Vec<_>>()
                .join(",");
            let marker = match preview.listing_text {
                Some(text) => format!("{:x};{lines}", listing_text_fingerprint(&text)),
                None => lines,
            };
            (block, marker)
        })
        .collect();
    PreviewIncludes { markers, targets }
}

/// Resolves a managed link from the current source, even while the canvas is
/// showing a paragraph that has just been edited.
pub(crate) fn resolved_project_target(source: &str, line: usize) -> Option<String> {
    let (document, _) =
        crate::section_styles::load_with_options(source, crate::render::preview_options());
    let mut matching = preview_links(&document, source)
        .into_values()
        .flat_map(|preview| preview.links)
        .flatten()
        .filter(|link| link.line == line);
    let target = matching.next()?.target.to_string();
    matching.next().is_none().then_some(target)
}

struct PreviewLink<'doc> {
    line: usize,
    target: &'doc str,
}

struct PreviewBlock<'doc> {
    links: Vec<Option<PreviewLink<'doc>>>,
    listing_text: Option<String>,
}

fn preview_links<'doc>(
    document: &'doc Document<'_>,
    source: &str,
) -> HashMap<usize, PreviewBlock<'doc>> {
    let physical: Vec<_> = source.lines().collect();
    let mut map = HashMap::new();
    let mut seen = HashSet::new();
    for block in document.descendant_blocks() {
        if let Block::Simple(paragraph) = block
            && paragraph.style() == SimpleBlockStyle::Paragraph
        {
            let line = paragraph.span().line();
            if !seen.insert(line) {
                map.remove(&line);
                continue;
            }
            if is_document_span(document, paragraph.content().original()).is_none() {
                continue;
            }
            let mut links = Vec::new();
            if collect_preview_links(
                document,
                &physical,
                paragraph.content().inlines(),
                &mut links,
            )
            .is_some()
                && links.iter().any(Option::is_some)
            {
                map.insert(
                    line,
                    PreviewBlock {
                        links,
                        listing_text: None,
                    },
                );
            }
        } else if let Some(content) = crate::verbatim_edit::listing_content(block) {
            let line = block.span().line();
            if !seen.insert(line) {
                map.remove(&line);
                continue;
            }
            if matches!(block, Block::RawDelimited(_))
                && let Some(preview) =
                    listing_preview_links(document, &physical, content.original())
            {
                map.insert(line, preview);
            }
        }
    }
    map
}

fn listing_preview_links<'doc>(
    document: &'doc Document<'_>,
    physical: &[&str],
    body: asciidoc_parser::Span<'doc>,
) -> Option<PreviewBlock<'doc>> {
    is_document_span(document, body)?;
    let rows = body.data().lines().enumerate().collect::<Vec<_>>();
    // The converter drops blank lines at the two ends of a delimited listing.
    let first = rows.iter().position(|(_, line)| !line.trim().is_empty())?;
    let last = rows.iter().rposition(|(_, line)| !line.trim().is_empty())?;
    let rows = &rows[first..=last];
    let links = rows
        .iter()
        .map(|(offset, line)| {
            let target = secure_include_target(line)?;
            let authored = synthetic_include_line(document, body.line() + offset)?;
            Directive::parse(physical.get(authored.checked_sub(1)?)?).ok()?;
            Some(PreviewLink {
                line: authored,
                target,
            })
        })
        .collect::<Vec<_>>();
    if links.iter().all(Option::is_none) {
        return None;
    }
    Some(PreviewBlock {
        links,
        listing_text: (rows.len() > 1).then(|| {
            rows.iter()
                .map(|(_, text)| *text)
                .collect::<Vec<_>>()
                .join("\n")
        }),
    })
}

/// A compact comparison against the DOM text. Every edit still requires the
/// exact parser-backed directive line proven above.
pub(crate) fn listing_text_fingerprint(text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    hash.finish()
}

pub(crate) fn secure_include_target(text: &str) -> Option<&str> {
    let target = text
        .trim()
        .strip_prefix("link:")?
        .strip_suffix("[role=include]")?;
    let target = target
        .strip_prefix("pass:c[")
        .and_then(|target| target.strip_suffix(']'))
        .unwrap_or(target);
    (!target.is_empty()).then_some(target)
}

fn is_document_span(document: &Document<'_>, span: asciidoc_parser::Span<'_>) -> Option<()> {
    let root = document.span();
    let start = span.byte_offset().checked_sub(root.byte_offset())?;
    std::ptr::eq(
        root.data().get(start..start + span.data().len())?,
        span.data(),
    )
    .then_some(())
}

fn collect_preview_links<'doc>(
    document: &Document<'_>,
    physical: &[&str],
    inlines: &'doc [InlineNode<'_>],
    links: &mut Vec<Option<PreviewLink<'doc>>>,
) -> Option<()> {
    for inline in inlines {
        match inline {
            InlineNode::Ref(reference)
                if reference
                    .roles
                    .iter()
                    .any(|role| role.as_ref() == "include")
                    || reference.attrs.roles().contains(&"include") =>
            {
                let line =
                    synthetic_include_line(document, reference.span().line()).filter(|line| {
                        line.checked_sub(1)
                            .and_then(|index| physical.get(index))
                            .is_some_and(|text| Directive::parse(text).is_ok())
                    });
                if line.is_some_and(|line| links.iter().flatten().any(|entry| entry.line == line)) {
                    return None;
                }
                links.push(line.map(|line| PreviewLink {
                    line,
                    target: reference.target.as_ref(),
                }));
            }
            InlineNode::Styled(styled) if styled.passthrough.is_none() => {
                collect_preview_links(document, physical, &styled.children, links)?;
            }
            InlineNode::Raw { .. } | InlineNode::Styled(_) => return None,
            _ => {}
        }
    }
    Some(())
}

pub(crate) fn read(source: &str, line: usize) -> Result<IncludeProperties, String> {
    let span = physical_line(source, line).ok_or(UNMAPPED)?;
    Ok(Directive::parse(&source[span])?.properties())
}

pub(crate) fn build(properties: &IncludeProperties) -> Result<String, String> {
    let properties = properties.trimmed();
    let target = &properties.target;
    if !valid_target(target) {
        return Err("Enter a file path or URL for the include.".into());
    }
    apply(&format!("include::{target}[]"), 1, &properties).map(|(directive, _)| directive)
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    properties: &IncludeProperties,
) -> Result<(String, usize), String> {
    let span = physical_line(source, line).ok_or(UNMAPPED)?;
    let original = Directive::parse(&source[span.clone()])?;
    let prior = original.properties();
    let mut requested = properties.trimmed();
    requested.preserve_unchanged(properties, &prior);
    if requested == prior {
        return Ok((source.into(), line));
    }
    requested.validate(&prior)?;
    let mut fields = original.fields;
    for (field, value) in requested
        .fields()
        .into_iter()
        .zip(prior.fields())
        .filter_map(|((field, value), (_, prior))| (value != prior).then_some((field, value)))
    {
        if value.is_empty() {
            fields.retain(|candidate| !field.keys().iter().any(|key| candidate.key == Some(*key)));
        } else if let Some(position) = field.keys().iter().find_map(|key| {
            fields
                .iter()
                .position(|candidate| candidate.key == Some(*key))
        }) {
            let old = &mut fields[position];
            // Pinned Asciidoctor reads `tag` as one name even when it contains
            // separators, so an edited multi-rule selection must use `tags`.
            let prefix = if matches!(field, Setting::Tags)
                && old.key == Some("tag")
                && value.contains([',', ';'])
            {
                old.prefix.replacen("tag", "tags", 1)
            } else {
                old.prefix.to_owned()
            };
            old.edited = Some(format!(
                "{}{}{}",
                prefix,
                encode_value(value, old.quote),
                old.suffix
            ));
        } else {
            fields.push(Field {
                edited: Some(format!("{}={}", field.keys()[0], encode_value(value, None))),
                ..Field::default()
            });
        }
    }
    if requested.missing_file != prior.missing_file {
        set_missing_file(&mut fields, prior.missing_file, requested.missing_file)?;
    }
    let attrs = fields.iter().map(Field::text).collect::<Vec<_>>().join(",");
    let replacement = format!(
        "include::{}[{attrs}]{}",
        requested.target, original.trailing
    );
    let mut edited = source.to_owned();
    edited.replace_range(span, &replacement);
    if read(&edited, line)? != requested {
        return Err("Those include settings cannot be represented together.".into());
    }
    Ok((edited, line))
}

/// Inserts after an entire block, or at the end if no block is selected.
pub(crate) fn insert_after(
    source: &str,
    after: Option<usize>,
    properties: &IncludeProperties,
    placement: &IncludePlacement,
) -> Result<(String, usize), String> {
    use crate::authoring::BlockKind;

    let directive = build(properties)?;
    let wrapped = match placement {
        IncludePlacement::Document => None,
        IncludePlacement::SourceCode(language) => {
            Some(BlockKind::Code.block("", language, &directive)?)
        }
        IncludePlacement::Literal => Some(BlockKind::Literal.block("", "", &directive)?),
    };
    let markup = wrapped.as_deref().unwrap_or(&directive);
    let directive_offset = markup
        .lines()
        .position(|line| line == directive)
        .ok_or("Could not place the Include within the selected block.")?;
    let at = match after {
        Some(line) => {
            let span =
                physical_line(source, line).ok_or("Choose an existing block near the include.")?;
            source[span.end..]
                .find('\n')
                .map_or(source.len(), |offset| span.end + offset + 1)
        }
        None => source.len(),
    };
    let (before, remaining) = source.split_at(at);
    let eol = before
        .match_indices('\n')
        .next_back()
        .or_else(|| source.match_indices('\n').next())
        .filter(|(index, _)| source.as_bytes().get(index.wrapping_sub(1)) == Some(&b'\r'))
        .map_or("\n", |_| "\r\n");

    let mut inserted = before.to_owned();
    let has_preceding_content = before
        .lines()
        .last()
        .is_some_and(|line| !line.trim().is_empty());
    if !before.is_empty() && !before.ends_with('\n') {
        inserted.push_str(eol);
    }
    if has_preceding_content {
        inserted.push_str(eol);
    }
    let line = inserted.bytes().filter(|&byte| byte == b'\n').count() + 1 + directive_offset;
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
    Ok((inserted, line))
}

/// Removes the authored directive and one redundant empty separator, if any.
pub(crate) fn remove(source: &str, line: usize) -> Result<(String, Option<usize>), String> {
    let span = physical_line(source, line).ok_or(UNMAPPED)?;
    Directive::parse(&source[span.clone()])?;
    let mut start = span.start;
    let mut end = source[span.end..]
        .find('\n')
        .map_or(source.len(), |offset| span.end + offset + 1);
    let before = &source[..span.start];
    if before.lines().last() == Some("") {
        let after = &source[end..];
        if after.is_empty() {
            start -= if before.ends_with("\r\n") { 2 } else { 1 };
        } else if after.starts_with("\r\n") {
            end += 2;
        } else if after.starts_with('\n') {
            end += 1;
        }
    }
    let mut edited = source.to_owned();
    edited.replace_range(start..end, "");
    let focus = edited
        .lines()
        .enumerate()
        .take(line.saturating_sub(1))
        .filter(|(_, text)| !text.trim().is_empty())
        .last()
        .map(|(index, _)| index + 1)
        .or_else(|| {
            edited
                .lines()
                .enumerate()
                .skip(line.saturating_sub(1))
                .find(|(_, text)| !text.trim().is_empty())
                .map(|(index, _)| index + 1)
        });
    Ok((edited, focus))
}

fn physical_line(source: &str, line: usize) -> Option<Range<usize>> {
    let mut lines = source.split_inclusive('\n');
    let start = lines
        .by_ref()
        .take(line.checked_sub(1)?)
        .map(str::len)
        .sum();
    let raw = lines.next()?;
    let value = raw
        .strip_suffix('\n')
        .map_or(raw, |text| text.strip_suffix('\r').unwrap_or(text));
    Some(start..start + value.len())
}

struct Directive<'a> {
    target: &'a str,
    fields: Vec<Field<'a>>,
    trailing: &'a str,
}

impl<'a> Directive<'a> {
    fn parse(line: &'a str) -> Result<Self, String> {
        let core = line.trim_end_matches([' ', '\t']);
        let trailing = &line[core.len()..];
        let (target, attrs) = core
            .strip_prefix("include::")
            .and_then(|line| line.strip_suffix(']'))
            .and_then(|line| line.split_once('['))
            .filter(|(target, _)| valid_target(target))
            .ok_or(UNMAPPED)?;
        let fields = parse_fields(attrs).ok_or("This include has an ambiguous attribute list.")?;
        Ok(Self {
            target,
            fields,
            trailing,
        })
    }

    fn properties(&self) -> IncludeProperties {
        let value = |setting: Setting| {
            setting
                .keys()
                .iter()
                .find_map(|key| self.fields.iter().find(|field| field.key == Some(*key)))
                .map_or_else(String::new, Field::value)
        };
        IncludeProperties {
            target: self.target.into(),
            tags: value(Setting::Tags),
            lines: value(Setting::Lines),
            level_offset: value(Setting::LevelOffset),
            indent: value(Setting::Indent),
            encoding: value(Setting::Encoding),
            missing_file: missing_file(&self.fields),
        }
    }
}

fn is_options_field(field: &Field<'_>) -> bool {
    matches!(field.key, Some("opts" | "options"))
}

fn missing_file(fields: &[Field<'_>]) -> MissingInclude {
    let mut optional = false;
    for field in fields {
        if field.key == Some("optional-option")
            || (field.key.is_none() && field.raw.trim_start().starts_with('%'))
        {
            return MissingInclude::Preserve;
        }
        if !is_options_field(field) {
            continue;
        }
        let value = field.value();
        // The publisher removes spaces between comma-separated options. It
        // preserves interior whitespace in a one-option list.
        if value.contains(['{', '}'])
            || value
                .chars()
                .any(|character| character.is_whitespace() && character != ' ')
            || (!value.contains(',') && value.trim() != value)
            || value.split(',').any(|option| option.trim().contains(' '))
        {
            return MissingInclude::Preserve;
        }
        optional |= value.split(',').any(|option| option.trim() == "optional");
    }
    if optional {
        MissingInclude::Optional
    } else {
        MissingInclude::Required
    }
}

fn set_missing_file<'a>(
    fields: &mut Vec<Field<'a>>,
    previous: MissingInclude,
    wanted: MissingInclude,
) -> Result<(), String> {
    if previous == MissingInclude::Preserve || wanted == MissingInclude::Preserve {
        return Err(
            "The existing include options can be changed through their document attribute.".into(),
        );
    }
    if wanted == MissingInclude::Optional {
        if let Some(field) = fields.iter_mut().find(|field| is_options_field(field)) {
            let original = field.value();
            let next = if original.is_empty() {
                "optional".into()
            } else {
                format!("{original},optional")
            };
            field.edited = Some(format!(
                "{}{}{}",
                field.prefix,
                encode_value(&next, field.quote),
                field.suffix
            ));
        } else {
            fields.push(Field {
                edited: Some("opts=optional".into()),
                ..Field::default()
            });
        }
    } else {
        fields.retain_mut(|field| {
            if !is_options_field(field) {
                return true;
            }
            let prior = field.value();
            let kept = prior
                .split(',')
                .filter(|option| option.trim() != "optional")
                .collect::<Vec<_>>()
                .join(",");
            if kept == prior {
                return true;
            }
            if kept.split(',').all(|option| option.trim().is_empty()) {
                return false;
            }
            let kept = if kept.contains(',') {
                kept.as_str()
            } else {
                kept.trim()
            };
            field.edited = Some(format!(
                "{}{}{}",
                field.prefix,
                encode_value(kept, field.quote),
                field.suffix
            ));
            true
        });
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Setting {
    Tags,
    Lines,
    LevelOffset,
    Indent,
    Encoding,
}

impl Setting {
    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Tags => &["tags", "tag"],
            Self::Lines => &["lines"],
            Self::LevelOffset => &["leveloffset"],
            Self::Indent => &["indent"],
            Self::Encoding => &["encoding"],
        }
    }

    fn validate(self, value: &str) -> Result<(), &'static str> {
        if value.is_empty() {
            return Ok(());
        }
        let (valid, error) = match self {
            Self::Tags => (
                valid_filter(value, valid_tag),
                "Separate tags using only commas or only semicolons. Use ! to exclude a tag.",
            ),
            Self::Lines => (
                valid_filter(value, valid_line_range),
                "Enter positive line numbers or ranges such as 2, 5..10, or 12..-1.",
            ),
            Self::LevelOffset => (
                value
                    .parse::<i8>()
                    .is_ok_and(|value| (-5..=5).contains(&value)),
                "Enter a heading offset between -5 and +5.",
            ),
            Self::Indent => (
                value.bytes().all(|byte| byte.is_ascii_digit()) && value.parse::<u32>().is_ok(),
                "Enter a nonnegative indentation width.",
            ),
            Self::Encoding => (
                value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')),
                "Enter an encoding name such as UTF-8 or ISO-8859-1.",
            ),
        };
        valid.then_some(()).ok_or(error)
    }
}

impl IncludeProperties {
    fn fields(&self) -> [(Setting, &str); 5] {
        [
            (Setting::Tags, &self.tags),
            (Setting::Lines, &self.lines),
            (Setting::LevelOffset, &self.level_offset),
            (Setting::Indent, &self.indent),
            (Setting::Encoding, &self.encoding),
        ]
    }

    fn trimmed(&self) -> Self {
        Self {
            target: self.target.trim().into(),
            tags: self.tags.trim().into(),
            lines: self.lines.trim().into(),
            level_offset: self.level_offset.trim().into(),
            indent: self.indent.trim().into(),
            encoding: self.encoding.trim().into(),
            missing_file: self.missing_file,
        }
    }

    fn preserve_unchanged(&mut self, requested: &Self, previous: &Self) {
        for (next, supplied, prior) in [
            (&mut self.tags, &requested.tags, &previous.tags),
            (&mut self.lines, &requested.lines, &previous.lines),
            (
                &mut self.level_offset,
                &requested.level_offset,
                &previous.level_offset,
            ),
            (&mut self.indent, &requested.indent, &previous.indent),
            (&mut self.encoding, &requested.encoding, &previous.encoding),
        ] {
            if supplied == prior {
                next.clone_from(prior);
            }
        }
    }

    fn validate(&self, prior: &Self) -> Result<(), String> {
        if self.target != prior.target && !valid_target(&self.target) {
            return Err("Enter a file path or URL for the include.".into());
        }
        for ((field, value), (_, previous)) in self.fields().into_iter().zip(prior.fields()) {
            if value != previous {
                field.validate(value)?;
            }
        }
        Ok(())
    }
}

fn valid_target(target: &str) -> bool {
    !target.is_empty()
        && target.trim() == target
        && !target.contains('[')
        && !target.chars().any(char::is_control)
}

fn valid_tag(value: &str) -> bool {
    let value = value.trim();
    let value = value.strip_prefix('!').unwrap_or(value);
    !value.is_empty()
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '[' | ']' | '"' | '\\'))
}

fn valid_filter(value: &str, valid_item: impl Fn(&str) -> bool) -> bool {
    let delimiter = if value.contains(',') {
        if value.contains(';') {
            return false;
        }
        ','
    } else {
        ';'
    };
    let mut items = value
        .split(delimiter)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .peekable();
    items.peek().is_some() && items.all(valid_item)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineSelection {
    Single(usize),
    Range(usize, usize),
    ThroughEnd(usize),
}

impl LineSelection {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let positive = |number: &str| {
            number
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|value| *value > 0)
        };
        let value = value.trim();
        let Some((first, last)) = value.split_once("..") else {
            return positive(value).map(Self::Single);
        };
        let first = positive(first)?;
        let last = last.trim();
        if last.is_empty() || last == "-1" {
            return Some(Self::ThroughEnd(first));
        }
        positive(last)
            .filter(|last| *last >= first)
            .map(|last| Self::Range(first, last))
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::Single(line) => format!("Line {line}"),
            Self::Range(first, last) => format!("Lines {first} through {last}"),
            Self::ThroughEnd(first) => format!("Lines {first} through end"),
        }
    }

    pub(crate) fn value(self) -> String {
        match self {
            Self::Single(line) => line.to_string(),
            Self::Range(first, last) => format!("{first}..{last}"),
            Self::ThroughEnd(first) => format!("{first}..-1"),
        }
    }
}

pub(crate) fn visual_line_selections(value: &str) -> Option<Vec<(String, LineSelection)>> {
    if value.contains(',') && value.contains(';') {
        return None;
    }
    value
        .split([',', ';'])
        .filter(|field| !field.trim().is_empty())
        .map(|field| Some((field.to_owned(), LineSelection::parse(field)?)))
        .collect()
}

pub(crate) fn line_selections_value(
    selections: &[(String, LineSelection)],
    previous: &str,
) -> String {
    let delimiter = if previous.contains(',') { "," } else { ";" };
    selections
        .iter()
        .map(|(raw, _)| raw.as_str())
        .collect::<Vec<_>>()
        .join(delimiter)
}

fn valid_line_range(value: &str) -> bool {
    LineSelection::parse(value).is_some()
}

#[derive(Default)]
struct Field<'a> {
    raw: &'a str,
    key: Option<&'a str>,
    value: &'a str,
    prefix: &'a str,
    suffix: &'a str,
    quote: Option<char>,
    edited: Option<String>,
}

impl<'a> Field<'a> {
    fn parse(raw: &'a str) -> Self {
        let mut field = Self {
            raw,
            ..Self::default()
        };
        if let Some((key, rest)) = raw.split_once('=') {
            let key = key.trim();
            if !key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            {
                field.key = Some(key);
                let value = rest.trim_start();
                field.value = value.trim_end();
                field.prefix = &raw[..raw.len() - value.len()];
                field.suffix = &value[field.value.len()..];
                field.quote = field.value.chars().next().filter(|&quote| {
                    matches!(quote, '\'' | '"')
                        && field.value.len() >= 2
                        && field.value.ends_with(quote)
                });
            }
        }
        field
    }

    fn text(&self) -> &str {
        self.edited.as_deref().unwrap_or(self.raw)
    }

    fn value(&self) -> String {
        self.quote.map_or_else(
            || self.value.into(),
            |quote| {
                self.value[1..self.value.len() - 1]
                    .replace(&format!("\\{quote}"), &quote.to_string())
            },
        )
    }
}

fn parse_fields(attrs: &str) -> Option<Vec<Field<'_>>> {
    if attrs.is_empty() {
        return Some(Vec::new());
    }
    let mut fields = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (offset, character) in attrs.char_indices() {
        if let Some(boundary) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == boundary {
                quote = None;
            }
        } else if character == ',' {
            fields.push(Field::parse(&attrs[start..offset]));
            start = offset + 1;
        } else if matches!(character, '\'' | '"') {
            let prefix = attrs[start..offset].trim();
            if prefix.is_empty() || prefix.ends_with('=') {
                quote = Some(character);
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    fields.push(Field::parse(&attrs[start..]));
    Some(fields)
}

fn encode_value(value: &str, original_quote: Option<char>) -> String {
    if let Some(quote) = original_quote.or_else(|| value.contains(',').then_some('"')) {
        let escaped = value.replace(quote, &format!("\\{quote}"));
        format!("{quote}{escaped}{quote}")
    } else {
        value.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asciidoc_html5::{Options, SafeMode, convert_document_with};
    use asciidoc_parser::{
        Parser,
        attributes::Attrlist,
        parser::{IncludeFileHandler, IncludeResolution},
    };

    #[test]
    fn edits_exact_directive_line_preserving_opaque_attributes_and_crlf() {
        let source = "= Notes\r\n\r\ninclude::{chapters}/intro page.adoc[leveloffset = +1, tag=basics,opts=optional, notes=\"quoted, bracket]\"]  \r\n\r\nTail.\r\n";
        let mut properties = read(source, 3).unwrap();
        assert_eq!(properties.target, "{chapters}/intro page.adoc");
        assert_eq!(properties.tags, "basics");
        assert_eq!(properties.level_offset, "+1");
        assert_eq!(apply(source, 3, &properties).unwrap().0, source);
        properties.target = "parts/overview.adoc".into();
        properties.tags = "**;!draft".into();
        properties.level_offset = "+2".into();
        let (updated, line) = apply(source, 3, &properties).unwrap();
        assert_eq!(line, 3);
        assert_eq!(
            updated,
            "= Notes\r\n\r\ninclude::parts/overview.adoc[leveloffset = +2, tags=**;!draft,opts=optional, notes=\"quoted, bracket]\"]  \r\n\r\nTail.\r\n"
        );
        assert_eq!(read(&updated, line).unwrap(), properties);
    }

    #[test]
    fn leaves_unsupported_spelling_and_values_untouched_until_changed() {
        let source =
            "include::part.adoc[tag=redundant,tags=preferred,lines='{part-lines}',opts=optional]";
        let mut properties = read(source, 1).unwrap();
        assert_eq!(properties.tags, "preferred");
        assert_eq!(properties.lines, "{part-lines}");
        properties.target = "new.adoc".into();
        let (updated, _) = apply(source, 1, &properties).unwrap();
        assert_eq!(updated, source.replace("part.adoc", "new.adoc"));
        properties.tags.clear();
        let (updated, _) = apply(&updated, 1, &properties).unwrap();
        assert_eq!(
            updated,
            "include::new.adoc[lines='{part-lines}',opts=optional]"
        );
    }

    #[test]
    fn inserts_after_a_block_preserving_both_sides_and_original_end_of_file() {
        let source = "= Work\r\n\r\nFirst.\r\n\r\nSecond.\r\n";
        let properties = IncludeProperties {
            target: "parts/chapter.adoc".into(),
            ..Default::default()
        };
        let placement = IncludePlacement::Document;
        let (edited, line) = insert_after(source, Some(3), &properties, &placement).unwrap();
        assert_eq!(line, 5);
        assert_eq!(
            edited,
            "= Work\r\n\r\nFirst.\r\n\r\ninclude::parts/chapter.adoc[]\r\n\r\nSecond.\r\n"
        );
        assert_eq!(
            insert_after("First", None, &properties, &placement)
                .unwrap()
                .0,
            "First\n\ninclude::parts/chapter.adoc[]"
        );
        assert_eq!(
            insert_after("", None, &properties, &placement).unwrap().1,
            1
        );
        assert_eq!(
            remove(&edited, line).unwrap(),
            (source.to_string(), Some(3))
        );
        let (last, line) = insert_after(source, None, &properties, &placement).unwrap();
        assert_eq!(remove(&last, line).unwrap().0, source);
        assert_eq!(
            remove("include::../topics/chapter.adoc[]", 1).unwrap(),
            (String::new(), None)
        );
    }

    #[test]
    fn inserts_verbatim_regions_and_returns_the_directive_line() {
        let original = "= Work\r\n\r\nBefore.\r\n\r\nAfter.\r\n";
        let settings = IncludeProperties {
            target: "../examples/pump.txt".into(),
            tags: "after".into(),
            ..Default::default()
        };
        let cases = [
            (
                IncludePlacement::SourceCode("rust".into()),
                "[source,rust]\r\n----\r\ninclude::../examples/pump.txt[tags=after]\r\n----\r\n\r\n",
                7,
            ),
            (
                IncludePlacement::Literal,
                "....\r\ninclude::../examples/pump.txt[tags=after]\r\n....\r\n\r\n",
                6,
            ),
        ];
        for (placement, block, expected_line) in cases {
            let (edited, line) = insert_after(original, Some(3), &settings, &placement).unwrap();
            assert_eq!(
                edited,
                original.replace("After.", &format!("{block}After."))
            );
            assert_eq!(line, expected_line);
            assert_eq!(read(&edited, line).unwrap(), settings);
            assert_eq!(
                resolved_project_target(&edited, line).as_deref(),
                Some(settings.target.as_str())
            );
        }
        assert!(
            insert_after(
                original,
                Some(3),
                &settings,
                &IncludePlacement::SourceCode("text,linenums".into())
            )
            .is_err()
        );
    }

    #[test]
    fn refuses_escaped_and_indented_directives_and_invalid_replacements() {
        for source in [
            "\\include::part.adoc[]",
            "  include::part.adoc[]",
            "// include::part.adoc[]",
            "include::part.adoc[] extra",
            "include:: part.adoc[]",
        ] {
            assert!(read(source, 1).is_err(), "{source:?}");
        }
        let mut properties = IncludeProperties {
            target: "chapter.adoc\nNext".into(),
            ..Default::default()
        };
        assert!(build(&properties).is_err());
        properties.target = "part.adoc".into();
        properties.lines = "10..5".into();
        assert!(build(&properties).is_err());
        properties.lines.clear();
        properties.level_offset = "next".into();
        assert!(build(&properties).is_err());
    }

    #[derive(Debug)]
    struct Fixture;

    impl IncludeFileHandler for Fixture {
        fn resolve_target(
            &self,
            _: Option<&str>,
            target: &str,
            _: &Attrlist<'_>,
            _: &Parser,
        ) -> IncludeResolution {
            match target {
                "part.adoc" => IncludeResolution::Found("// tag::chapter[]\n= Selected heading\n\nSelected body.\n// end::chapter[]\n\nOutside that tag.\n".to_string().into()),
                "data.txt" => IncludeResolution::Found("First line.\nSecond line.\nThird line.\nFourth line.\n".to_string().into()),
                _ => IncludeResolution::NotFound,
            }
        }
    }

    #[test]
    fn actual_converter_applies_filters_and_relative_levels_using_only_in_memory_resources() {
        let chapter = build(&IncludeProperties {
            target: "part.adoc".into(),
            tags: "chapter".into(),
            level_offset: "+1".into(),
            ..Default::default()
        })
        .unwrap();
        let rows = build(&IncludeProperties {
            target: "data.txt".into(),
            lines: "1,3..-1".into(),
            ..Default::default()
        })
        .unwrap();
        let source = format!("= Manual\n\n{chapter}\n\n{rows}\n");
        let document = Parser::default()
            .with_safe_mode(SafeMode::Safe)
            .with_include_file_handler(Fixture)
            .parse(&source);
        let html = convert_document_with(&document, &Options::new().embedded(true));
        assert!(
            html.contains("<h2 id=\"_selected_heading\">Selected heading</h2>"),
            "{html}"
        );
        assert!(html.contains("Selected body."));
        assert!(!html.contains("Outside that tag."));
        assert!(html.contains("First line.\nThird line.\nFourth line."));
        assert!(!html.contains("Second line."));
    }

    #[test]
    fn preview_provenance_distinguishes_generated_includes_from_authored_links() {
        let source = "= Manual\n\nlink:part.adoc[Ordinary link,role=include]\n\ninclude::part.adoc[]\n\n\\include::part.adoc[]\n";
        let options = Options::new().embedded(true).safe_mode(SafeMode::Secure);
        let document = asciidoc_html5::load_with(source, &options);
        let html = convert_document_with(&document, &options);
        assert!(
            html.contains("class=\"bare include\">part.adoc</a>"),
            "{html}"
        );
        let preview = preview_link_map(&document, source);
        assert_eq!(preview.targets.len(), 1);
        assert_eq!(preview.targets[&5], "part.adoc");
        let links = preview.markers;
        assert_eq!(links.get(&3), None);
        assert_eq!(links.get(&5).map(String::as_str), Some("5"));
        assert_eq!(links.get(&7), None);
    }

    #[test]
    fn identifies_only_parser_proven_secure_references_in_verbatim_listings() {
        for delimiter in ["----", "...."] {
            let source = format!(
                "= Manual\r\n:topics: ../topics\r\n\r\n.Pump example\r\n{delimiter}\r\ninclude::{{topics}}/Pump excerpt.txt[tag=before] \t\r\n{delimiter}\r\n"
            );
            let options = Options::new().embedded(true).safe_mode(SafeMode::Secure);
            let document = asciidoc_html5::load_with(&source, &options);
            let html = crate::render::render(&source, true).html;
            assert_eq!(
                preview_link_map(&document, &source)
                    .markers
                    .into_values()
                    .collect::<Vec<_>>(),
                ["6"],
                "{html}"
            );
            assert!(html.contains("data-edit-includes=\"6\""), "{html}");
            assert_eq!(
                resolved_project_target(&source, 6).as_deref(),
                Some("../topics/Pump excerpt.txt")
            );
            for body in [
                "\\include::{topics}/Pump excerpt.txt[tag=before]",
                "link:pass:c[../topics/Pump excerpt.txt][role=include]",
            ] {
                let guarded = format!(
                    "= Manual\r\n:topics: ../topics\r\n\r\n{delimiter}\r\n{body}\r\n{delimiter}\r\n"
                );
                assert!(
                    !crate::render::render(&guarded, true)
                        .html
                        .contains("data-edit-includes"),
                    "{body}"
                );
            }

            let ordinary = "link:pass:c[../topics/Pump excerpt.txt][role=include]";
            let mixed = format!(
                "= Manual\r\n:topics: ../topics\r\n\r\n{delimiter}\r\n{ordinary}\r\ninclude::{{topics}}/Pump excerpt.txt[tag=before]\r\n\r\nKeep this code.\r\n{delimiter}\r\n"
            );
            let document = asciidoc_html5::load_with(&mixed, &options);
            let proof =
                listing_text_fingerprint(&format!("{ordinary}\n{ordinary}\n\nKeep this code."));
            assert_eq!(
                preview_link_map(&document, &mixed)
                    .markers
                    .into_values()
                    .collect::<Vec<_>>(),
                [format!("{proof:x};,6,,")],
            );
            assert_eq!(resolved_project_target(&mixed, 5), None);
            assert_eq!(
                resolved_project_target(&mixed, 6).as_deref(),
                Some("../topics/Pump excerpt.txt")
            );
        }
    }

    #[test]
    fn adjacent_include_anchors_map_in_ast_order_even_when_targets_repeat() {
        let source = "= Manual\n\nBefore link:part.adoc[Ordinary link,role=include]\ninclude::part.adoc[]\ninclude::part.adoc[tag=example]\nAfter.\n";
        let options = Options::new().embedded(true).safe_mode(SafeMode::Secure);
        let document = asciidoc_html5::load_with(source, &options);
        let html = convert_document_with(&document, &options);
        assert_eq!(html.matches("class=\"bare include\"").count(), 2, "{html}");
        assert_eq!(
            preview_link_map(&document, source)
                .markers
                .get(&3)
                .map(String::as_str),
            Some(",4,5")
        );
    }
}
#[test]
fn resolves_the_active_include_target_from_the_current_source() {
    let source = "= Manual\n:topics: ../topics\n\nEdited paragraph.\n\ninclude::{topics}/night shift.adoc[tag=procedure]\n";
    assert_eq!(
        resolved_project_target(source, 6).as_deref(),
        Some("../topics/night shift.adoc")
    );
    assert!(resolved_project_target(source, 4).is_none());
}

#[test]
fn paired_tags_and_rules_preserve_the_portable_include_spelling() {
    let target = "<!-- tag::public[] -->\r\n// tag::démo[]\nBody.\n// end::démo[]\n<!-- end::public[] -->\r\n// tag::démo[]\nOther.\n// end::démo[]\n// tag::incomplete[]\n// tag::crossed[]\n// end::incomplete[]\n";
    assert_eq!(paired_tags(target), ["public", "démo"]);
    assert!(visual_tag_rules("{configured}").is_none());
    assert!(visual_tag_rules("part;!part").is_none());
    let rules = visual_tag_rules("public,!*").unwrap();
    assert_eq!(tag_rule_value(&rules, "public,!*"), "public,!*");

    let source = "= Guide\r\n\r\ninclude::part.adoc[tag = 'public', indent=0,custom=x] \t\r\n";
    let mut properties = read(source, 3).unwrap();
    properties.tags = "public;!démo".into();
    assert_eq!(
        apply(source, 3, &properties).unwrap().0,
        "= Guide\r\n\r\ninclude::part.adoc[tags = 'public;!démo', indent=0,custom=x] \t\r\n"
    );
}

#[test]
fn padded_include_directives_keep_a_visual_target_and_exact_trailing_bytes() {
    let source = "= Guide\r\n:topics: ../topics\r\n\r\ninclude::{topics}/part.adoc[tag=published,indent=0] \t\r\n";
    assert_eq!(
        resolved_project_target(source, 4).as_deref(),
        Some("../topics/part.adoc")
    );
    let mut properties = read(source, 4).unwrap();
    properties.tags = "published;!draft".into();
    assert_eq!(
        apply(source, 4, &properties).unwrap().0,
        "= Guide\r\n:topics: ../topics\r\n\r\ninclude::{topics}/part.adoc[tags=published;!draft,indent=0] \t\r\n"
    );
}

#[test]
fn visual_line_selections_preserve_untouched_open_ranges_and_existing_separator() {
    let source =
        "= Guide\r\n\r\ninclude::part.adoc[lines = \"1, 7..\", tag=published,custom=x] \t\r\n";
    let mut properties = read(source, 3).unwrap();
    let mut selections = visual_line_selections(&properties.lines).unwrap();
    assert_eq!(selections[0].1.label(), "Line 1");
    assert_eq!(selections[1].1.label(), "Lines 7 through end");
    assert!(visual_line_selections("{snippet-lines}").is_none());
    assert!(LineSelection::parse("4..3").is_none());
    assert!(LineSelection::parse("0").is_none());
    let replacement = LineSelection::Range(2, 4);
    selections[0] = (replacement.value(), replacement);
    properties.lines = line_selections_value(&selections, &properties.lines);
    assert_eq!(
        apply(source, 3, &properties).unwrap().0,
        "= Guide\r\n\r\ninclude::part.adoc[lines = \"2..4, 7..\", tag=published,custom=x] \t\r\n"
    );
}

#[test]
fn optional_file_edits_preserve_other_options_and_inherited_expressions() {
    let source = "= Guide\r\n\r\ninclude::part.adoc[options = 'optional, keep',custom=x] \t\r\n";
    let mut properties = read(source, 3).unwrap();
    assert_eq!(properties.missing_file, MissingInclude::Optional);
    properties.missing_file = MissingInclude::Required;
    let required = apply(source, 3, &properties).unwrap().0;
    assert_eq!(
        required,
        "= Guide\r\n\r\ninclude::part.adoc[options = 'keep',custom=x] \t\r\n"
    );
    properties.missing_file = MissingInclude::Optional;
    assert_eq!(
        apply(&required, 3, &properties).unwrap().0,
        "= Guide\r\n\r\ninclude::part.adoc[options = 'keep,optional',custom=x] \t\r\n"
    );

    let inherited = "include::part.adoc[opts={configured-options},indent=0]";
    let mut properties = read(inherited, 1).unwrap();
    assert_eq!(properties.missing_file, MissingInclude::Preserve);
    properties.indent = "2".into();
    assert_eq!(
        apply(inherited, 1, &properties).unwrap().0,
        "include::part.adoc[opts={configured-options},indent=2]"
    );
    properties.missing_file = MissingInclude::Optional;
    assert!(apply(inherited, 1, &properties).is_err());
}

#[test]
fn commented_include_uses_the_directive_line_and_leaves_the_following_break_separate() {
    let source = "= Manual\r\n:topics: items\r\n\r\n// Chapter\r\n// Assembly\r\ninclude::{topics}/part.adoc[tag=assembly]\r\n<<<\r\n\r\nNext page.\r\n";
    assert_eq!(
        resolved_project_target(source, 6).as_deref(),
        Some("items/part.adoc")
    );
    for line in [4, 5, 7] {
        assert!(resolved_project_target(source, line).is_none());
    }
    let html = crate::render::render(source, true).html;
    assert!(html.contains("data-edit-includes=\"6\""), "{html}");
    assert!(html.contains("page-break-after: always;"), "{html}");
}

#[test]
fn comment_separated_includes_keep_independent_addresses() {
    let source = "= Guide\n\n// Chapter\ninclude::first.adoc[]\n// Interlude\ninclude::second.adoc[]\n// End\ninclude::first.adoc[tag=last]\n";
    let html = crate::render::render(source, true).html;
    for (line, file) in [(4, "first.adoc"), (6, "second.adoc"), (8, "first.adoc")] {
        assert_eq!(resolved_project_target(source, line).as_deref(), Some(file));
        assert!(html.contains(&format!("data-edit-includes=\"{line}\"")), "{html}");
    }
}
