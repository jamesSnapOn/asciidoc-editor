//! Source-backed edit plans for links rendered inside paragraphs.

use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{Arc, LazyLock},
};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, IsBlock, ListItemMarker, SimpleBlockStyle, TableCellContent},
    inlines::{InlineNode, LinkForm, Ref, RefVariant},
    parser::{Fidelity, XrefStyle},
};

pub type Links = HashMap<usize, Vec<Edit>>;

#[derive(Clone)]
pub struct Edit {
    source: Arc<str>,
    range: Range<usize>,
    target_range: Range<usize>,
    label: Label,
    target: String,
    href: String,
    form: Form,
    options: LinkOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Link,
    Url,
    BareUrl,
    AngledUrl,
    Xref,
    Shorthand,
}

#[derive(Clone)]
enum Label {
    Existing {
        range: Range<usize>,
        quoted: bool,
        has_options: bool,
    },
    BeforeOptions(usize),
    Missing,
}

pub(crate) struct ProjectedLabel<'a> {
    pub prefix: &'a str,
    pub label: &'a str,
    pub suffix: &'a str,
    pub body: &'a str,
}

/// Own only the authored label. The bracket parser already separates it from
/// the destination, quotes, and option spelling used by the link panel.
pub(crate) fn projected_label<'a>(raw: &'a str, reference: &Ref<'_>) -> Option<ProjectedLabel<'a>> {
    if reference.variant != RefVariant::Link {
        return None;
    }
    let (form, start) = if raw.starts_with("link:") {
        (Form::Link, "link:".len())
    } else if reference.link_form == Some(LinkForm::AutoOrFormal) {
        (Form::Url, 0)
    } else {
        return None;
    };
    let (
        _,
        target,
        Label::Existing {
            range,
            has_options: true,
            ..
        },
    ) = bracketed(raw, reference, form, start)?
    else {
        return None;
    };
    let label = raw.get(range.clone())?;
    let body = raw.get(target.end + 1..)?.strip_suffix(']')?;
    if label.is_empty() || reference.children.is_empty() || before_unquoted(body, ']')? != body {
        return None;
    }
    Some(ProjectedLabel {
        prefix: raw.get(..range.start)?,
        label,
        suffix: raw.get(range.end..)?,
        body,
    })
}

/// Writes rich label markup without letting typed punctuation start a new
/// option or end the link. Keep an unchanged authored payload byte for byte.
pub(crate) fn write_projected_label(
    prefix: &str,
    original: &str,
    suffix: &str,
    label: &str,
) -> String {
    if label == original {
        return format!("{prefix}{original}{suffix}");
    }
    let quoted = prefix.ends_with('"') && suffix.starts_with('"');
    let add_quotes = !quoted
        && (label.contains([',', '"', ']', '#'])
            || named_attribute(label)
            || label.ends_with(['^', '\\']));
    let mut written = String::from(prefix);
    if add_quotes {
        written.push('"');
    }
    let mut escaped = false;
    let mut characters = label.chars().peekable();
    while let Some(character) = characters.next() {
        if escaped {
            written.push(character);
            escaped = false;
            continue;
        }
        match character {
            '"' => written.push_str("&quot;"),
            ']' => written.push_str("&#93;"),
            '^' if characters.peek().is_none() => written.push_str("&#94;"),
            '\\' if characters.peek().is_none() => written.push_str("&#92;"),
            '\n' | '\r' => written.push(' '),
            '\\' => {
                written.push(character);
                escaped = true;
            }
            _ => written.push(character),
        }
    }
    if add_quotes {
        written.push('"');
    }
    written.push_str(suffix);
    written
}

#[derive(Clone, PartialEq, Eq)]
struct LinkOptions {
    window: Option<String>,
    id: Option<String>,
    roles: Vec<String>,
    options: Vec<String>,
    named: Vec<(String, String)>,
    xrefstyle: Option<XrefStyle>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LinkBehavior {
    pub(crate) window: String,
    pub(crate) tooltip: String,
    pub(crate) nofollow: bool,
    pub(crate) noopener: bool,
}

impl LinkBehavior {
    const OPTIONS: &[&str] = &["nofollow", "noopener"];

    pub(crate) fn write_fields(&self, before: &Self, fields: &mut crate::media_properties::AttrFields) -> Option<()> {
        if self.window != before.window {
            if self.window.chars().any(|character| character.is_whitespace() || character.is_control()
                || matches!(character, '[' | ']' | '<' | '>' | '\'' | '"' | ',' | '{' | '}'))
            {
                return None;
            }
            fields.set("window", None, &self.window);
        }
        if self.tooltip != before.tooltip {
            if self.tooltip.chars().any(char::is_control) {
                return None;
            }
            let tooltip = self.tooltip.replace('&', "&amp;").replace('"', "&quot;")
                .replace('[', "&#91;").replace(']', "&#93;").replace('<', "&lt;")
                .replace('>', "&gt;");
            fields.set("title", None, &tooltip);
        }
        let changes: Vec<_> = [
            ("nofollow", self.nofollow, before.nofollow),
            ("noopener", self.noopener, before.noopener),
        ].into_iter().filter_map(|(name, after, before)| (after != before).then_some((name, after))).collect();
        fields.options(&changes, Self::OPTIONS).ok()
    }

    pub(crate) fn new_link(
        &self,
        url: &str,
        label: &str,
        formatted: Option<&str>,
    ) -> Option<crate::inline_authoring::InlineMarkup> {
        if !valid_target(url) || label.chars().any(char::is_control) {
            return None;
        }
        let initial = quote_link_label(&formatted.map_or_else(|| encode_label(label), encode_formatted_label));
        let mut fields = crate::media_properties::AttrFields::parse(&initial).ok()?;
        self.write_fields(&Self::default(), &mut fields)?;
        let source = format!("link:{url}[{}]", fields.finish());
        let document = asciidoc_html5::load_with(&source, &crate::render::preview_options());
        if !source_references(&document, &source).iter().any(|link| {
            link.authored() == source && link.target() == url && link.behavior().as_ref() == Some(self)
        }) {
            return None;
        }
        Some(crate::inline_authoring::InlineMarkup {
            source,
            display: if label.is_empty() { url.to_owned() } else { label.to_owned() },
        })
    }
}

impl LinkOptions {
    fn from_ref(reference: &Ref<'_>) -> Self {
        Self {
            window: reference.window.as_deref().map(str::to_string),
            id: reference.attrs.id().map(str::to_string),
            // The unlabelled URL's renderer adds its own `bare` class.
            // Authored classes in the link's attribute list are kept below.
            roles: reference
                .roles
                .iter()
                .map(AsRef::as_ref)
                .filter(|role| reference.variant == RefVariant::Xref || *role != "bare")
                .chain(reference.attrs.roles())
                .map(str::to_string)
                .collect(),
            options: reference
                .attrs
                .options()
                .into_iter()
                .map(str::to_string)
                .collect(),
            named: reference
                .attrs
                .attributes()
                .filter_map(|attr| Some((attr.name()?.to_string(), attr.value().to_string())))
                .collect(),
            xrefstyle: reference.xrefstyle,
        }
    }

    fn unrelated_to_behavior(&self) -> Self {
        let mut options = self.clone();
        options.window = None;
        options.named.retain(|(name, _)| !matches!(name.as_str(), "window" | "title" | "opts" | "options"));
        options.options.retain(|option| !LinkBehavior::OPTIONS.contains(&option.as_str()));
        options
    }
}

/// Bind each complete anchor sequence to its paragraph's renderer line.
/// The UI must confirm that the rendered anchors have the same count and hrefs.
pub fn from_document(document: &Document<'_>, source: &str) -> Links {
    let lines: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let mut links = Links::new();
    let mut seen = HashSet::new();
    let snapshot: Arc<str> = Arc::from(source);

    for block in document.descendant_blocks() {
        let Block::Simple(paragraph) = block else {
            continue;
        };
        if paragraph.style() != SimpleBlockStyle::Paragraph {
            continue;
        }
        let line = paragraph.span().line();
        if !seen.insert(line) {
            links.remove(&line);
            continue;
        }

        let mut edits = Vec::new();
        if collect(
            document,
            &snapshot,
            &lines,
            paragraph.content().inlines(),
            &mut edits,
            true,
        )
        .is_some()
            && !edits.is_empty()
        {
            links.insert(line, edits);
        }
    }
    links
}

/// Find individual proven reference spans throughout this file. Repairing a
/// destination does not require the complete paragraph to map to DOM links.
pub(crate) fn source_references(document: &Document<'_>, source: &str) -> Vec<Edit> {
    let lines: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let snapshot: Arc<str> = Arc::from(source);
    let mut edits = Vec::new();
    visit_source_inlines(document, |inlines| {
        let _ = collect(document, &snapshot, &lines, inlines, &mut edits, false);
    });
    edits.sort_unstable_by_key(|edit| (edit.range.start, edit.range.end));
    edits.dedup_by(|left, right| left.range == right.range);
    edits
}

pub(crate) fn visit_source_inlines(document: &Document<'_>, mut visit: impl FnMut(&[InlineNode<'_>])) {
    for block in document.descendant_blocks() {
        if let Some(title) = block.title_content() {
            visit(title.inlines());
        }
        match block {
            Block::Section(section) => visit(section.section_title_inlines()),
            Block::Simple(paragraph) => visit(paragraph.content().inlines()),
            Block::RawDelimited(block) => visit(block.content().inlines()),
            Block::Quote(quote) => {
                if let Some(content) = quote.content() {
                    visit(content.inlines());
                }
            }
            Block::ListItem(item) => {
                if let ListItemMarker::DefinedTerm { term, .. } = item.list_item_marker() {
                    visit(term.inlines());
                }
            }
            Block::Table(table) => {
                for row in table
                    .header_row()
                    .into_iter()
                    .chain(table.body_rows())
                    .chain(table.footer_row())
                {
                    for cell in row.cells() {
                        if let TableCellContent::Simple(content) = cell.content() {
                            visit(content.inlines());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Return source ranges for both the named footnote definition and the
/// occurrences the parser resolves as references to it.
pub(crate) fn source_footnotes(
    document: &Document<'_>,
    source: &str,
    id: Option<&str>,
) -> Option<Vec<(Range<usize>, bool)>> {
    fn visit_notes(
        nodes: &[InlineNode<'_>],
        id: Option<&str>,
        inspect: &mut impl FnMut(Span<'_>, bool),
    ) {
        for node in nodes {
            match node {
                InlineNode::Footnote(note) => {
                    if note.id.as_deref() == id {
                        inspect(note.span(), note.is_reference);
                    }
                    visit_notes(&note.children, id, inspect);
                }
                InlineNode::Styled(styled) => visit_notes(&styled.children, id, inspect),
                InlineNode::Ref(reference) => visit_notes(&reference.children, id, inspect),
                _ => {}
            }
        }
    }

    let lines: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let mut spans = Vec::new();
    let mut unmapped = false;
    visit_source_inlines(document, |inlines| {
        visit_notes(inlines, id, &mut |span, reference| {
            if let Some(range) = local_span(document, source, &lines, span) {
                spans.push((range, reference));
            } else {
                unmapped = true;
            }
        });
    });
    spans.sort_unstable_by_key(|(range, _)| (range.start, range.end));
    spans.dedup();
    (!unmapped).then_some(spans)
}

pub(crate) fn source_index_terms(
    document: &Document<'_>,
    source: &str,
    spelling: &str,
) -> Option<Vec<Range<usize>>> {
    fn visit_terms(nodes: &[InlineNode<'_>], spelling: &str, inspect: &mut impl FnMut(Span<'_>)) {
        for node in nodes {
            match node {
                InlineNode::IndexTerm(term) => {
                    if term.span().data() == spelling {
                        inspect(term.span());
                    }
                    visit_terms(&term.children, spelling, inspect);
                }
                InlineNode::Footnote(note) => visit_terms(&note.children, spelling, inspect),
                InlineNode::Styled(styled) => visit_terms(&styled.children, spelling, inspect),
                InlineNode::Ref(reference) => visit_terms(&reference.children, spelling, inspect),
                _ => {}
            }
        }
    }
    let lines: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let mut spans = Vec::new();
    let mut unmapped = false;
    visit_source_inlines(document, |inlines| {
        visit_terms(inlines, spelling, &mut |span| {
            if let Some(range) = local_span(document, source, &lines, span) {
                spans.push(range);
            } else {
                unmapped = true;
            }
        });
    });
    spans.sort_unstable_by_key(|range| (range.start, range.end));
    spans.dedup();
    (!unmapped).then_some(spans)
}

fn collect(
    document: &Document<'_>,
    source: &Arc<str>,
    lines: &[usize],
    nodes: &[InlineNode<'_>],
    edits: &mut Vec<Edit>,
    require_complete: bool,
) -> Option<()> {
    for node in nodes {
        match node {
            InlineNode::Ref(reference) => {
                let edit = local_span(document, source, lines, reference.span())
                    .and_then(|range| Edit::new(Arc::clone(source), range, reference));
                if let Some(edit) = edit {
                    edits.push(edit);
                } else if require_complete {
                    return None;
                }
            }
            InlineNode::Styled(styled) => {
                collect(
                    document,
                    source,
                    lines,
                    &styled.children,
                    edits,
                    require_complete,
                )?;
            }
            InlineNode::Footnote(footnote) if !require_complete => {
                collect(
                    document,
                    source,
                    lines,
                    &footnote.children,
                    edits,
                    require_complete,
                )?;
            }
            // These may emit anchors beyond the refs in a rendered paragraph.
            InlineNode::Raw { .. } | InlineNode::Footnote(_) | InlineNode::Image(_)
                if require_complete =>
            {
                return None;
            }
            _ => {}
        }
    }
    Some(())
}

pub(crate) fn local_span(
    document: &Document<'_>,
    source: &str,
    lines: &[usize],
    span: Span<'_>,
) -> Option<Range<usize>> {
    let origin = document.origin_of(span);
    let text = span.data();
    if origin.file.is_some() || origin.fidelity != Fidelity::Verbatim || text.contains(['\n', '\r'])
    {
        return None;
    }
    let index = origin.line.checked_sub(1)?;
    let line = *lines.get(index)?;
    let end = lines.get(index + 1).copied().unwrap_or(source.len());
    let column = origin.col?.checked_sub(1)?;
    let offset = source[line..end].char_indices().nth(column)?.0;
    let start = line + offset;
    let range = start..start + text.len();
    (source.get(range.clone())? == text).then_some(range)
}

impl Edit {
    fn new(source: Arc<str>, range: Range<usize>, reference: &Ref<'_>) -> Option<Self> {
        let raw = source.get(range.clone())?;
        let (form, target_range, label) = match reference.variant {
            RefVariant::Xref if raw.starts_with("<<") => {
                let inside = raw.strip_prefix("<<")?.strip_suffix(">>")?;
                let target_end = 2 + inside.find(',').unwrap_or(inside.len());
                let label = if target_end < raw.len() - 2 {
                    Label::Existing {
                        range: target_end + 1..raw.len() - 2,
                        quoted: false,
                        has_options: false,
                    }
                } else {
                    Label::Missing
                };
                (Form::Shorthand, 2..target_end, label)
            }
            RefVariant::Xref if raw.starts_with("xref:") => {
                bracketed(raw, reference, Form::Xref, "xref:".len())?
            }
            RefVariant::Link if raw.starts_with("link:") => {
                bracketed(raw, reference, Form::Link, "link:".len())?
            }
            RefVariant::Link if reference.link_form == Some(LinkForm::AutoOrFormal) => {
                if raw.starts_with('<') && raw.ends_with('>') {
                    (Form::AngledUrl, 1..raw.len() - 1, Label::Missing)
                } else if raw.ends_with(']') {
                    bracketed(raw, reference, Form::Url, 0)?
                } else {
                    (Form::BareUrl, 0..raw.len(), Label::Missing)
                }
            }
            _ => return None,
        };
        let authored_target = raw.get(target_range.clone())?;
        let (target, href) = match reference.variant {
            RefVariant::Xref => {
                let resolved = reference.resolved.as_ref().map(|value| &value.href);
                let derived = reference.derived.as_ref().map(|value| &value.href);
                let internal = derived.is_none();
                let target = if internal {
                    format!("#{}", reference.target)
                } else {
                    authored_target.to_string()
                };
                let href = resolved
                    .or(derived)
                    .cloned()
                    .unwrap_or_else(|| target.clone());
                (target, href)
            }
            RefVariant::Link => {
                let href = unescape_html(reference.target.as_ref());
                (href.clone(), href)
            }
        };
        Some(Self {
            source,
            range,
            target_range,
            label,
            target,
            href,
            form,
            options: LinkOptions::from_ref(reference),
        })
    }

    pub fn href(&self) -> &str {
        &self.href
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub(crate) fn is_cross_reference(&self) -> bool {
        matches!(self.form, Form::Xref | Form::Shorthand)
    }

    pub(crate) fn has_generated_label(&self) -> bool {
        self.is_cross_reference()
            && self.target.starts_with('#')
            && match &self.label {
                Label::Existing { range, .. } => range.is_empty(),
                Label::BeforeOptions(_) | Label::Missing => true,
            }
    }

    pub(crate) fn reference_style(&self) -> String {
        if self.form != Form::Xref {
            return String::new();
        }
        let body = self.authored()[self.target_range.end..]
            .strip_prefix('[')
            .and_then(|body| body.strip_suffix(']'));
        body.and_then(|body| crate::media_properties::AttrFields::parse(body).ok())
            .and_then(|fields| fields.named("xrefstyle").map(str::to_owned))
            .unwrap_or_default()
    }

    pub(crate) fn write_reference_style(
        &self,
        source: &str,
        target: &str,
        label: Option<&str>,
        style: &str,
    ) -> Option<String> {
        let mut edited = self.write(source, target, label)?;
        if self.reference_style() == style {
            return Some(edited);
        }
        if !["", "basic", "short", "full"].contains(&style) {
            return None;
        }
        let options = crate::render::preview_options();
        let parsed = asciidoc_html5::load_with(&edited, &options);
        let current = source_references(&parsed, &edited).into_iter()
            .find(|candidate| candidate.range.start == self.range.start)?;
        if !current.has_generated_label() {
            return None;
        }
        let (target, fields) = if current.form == Form::Shorthand {
            (current.href().strip_prefix('#')?, "")
        } else {
            let raw = current.authored();
            let body = raw[current.target_range.end..].strip_prefix('[')?.strip_suffix(']')?;
            (&raw[current.target_range.clone()], body)
        };
        let mut fields = crate::media_properties::AttrFields::parse(fields).ok()?;
        fields.set("xrefstyle", None, style);
        let replacement = format!("xref:{target}[{}]", fields.finish());
        edited.replace_range(current.range.clone(), &replacement);
        let parsed = asciidoc_html5::load_with(&edited, &options);
        let expected = current.range.start..current.range.start + replacement.len();
        source_references(&parsed, &edited).iter().any(|candidate| {
            candidate.range == expected
                && candidate.href() == current.href()
                && candidate.has_generated_label()
                && candidate.reference_style() == style
                && candidate.options.window == current.options.window
                && candidate.options.roles == current.options.roles
        }).then_some(edited)
    }

    pub(crate) fn behavior(&self) -> Option<LinkBehavior> {
        if self.is_cross_reference() {
            return None;
        }
        let named = |key| self.options.named.iter().rev().find(|(name, _)| name == key)
            .map(|(_, value)| value);
        Some(LinkBehavior {
            window: self.options.window.clone().or_else(|| named("window").cloned()).unwrap_or_default(),
            tooltip: named("title")
                .map_or_else(String::new, |value| {
                    unescape_html(&value.replace("&#91;", "[").replace("&#93;", "]"))
                }),
            nofollow: self.options.options.iter().any(|option| option == "nofollow"),
            noopener: self.options.options.iter().any(|option| option == "noopener"),
        })
    }

    pub(crate) fn write_with_behavior(&self, source: &str, target: &str, label: Option<&str>, behavior: &LinkBehavior) -> Option<String> {
        let edited = self.write(source, target, label)?;
        let Some(initial) = self.behavior() else { return Some(edited) };
        if &initial == behavior {
            return Some(edited);
        }
        let options = crate::render::preview_options();
        let document = asciidoc_html5::load_with(&edited, &options);
        let current = source_references(&document, &edited).into_iter()
            .find(|candidate| candidate.range.start == self.range.start)?;
        let raw = current.authored();
        let (prefix, body) = if matches!(current.form, Form::BareUrl | Form::AngledUrl) {
            (format!("link:{}", &raw[current.target_range.clone()]), String::new())
        } else {
            let end = current.target_range.end;
            let mut body = raw[end..].strip_prefix('[')?.strip_suffix(']')?.to_owned();
            if let Label::Existing { range, has_options, .. } = &current.label {
                let end_label = range.end.checked_sub(end + 1)?;
                if initial.window != behavior.window && body.as_bytes().get(end_label) == Some(&b'^') {
                    body.remove(end_label);
                }
                if !has_options {
                    body = quote_link_label(&body);
                }
            }
            (raw[..end].to_owned(), body)
        };
        let mut fields = crate::media_properties::AttrFields::parse(&body).ok()?;
        behavior.write_fields(&initial, &mut fields)?;
        let amended = fields.has_named();
        let body = fields.finish();
        let body = if amended { &body } else { unquote_link_label(&body) };
        let replacement = format!("{prefix}[{body}]");
        let mut result = edited;
        result.replace_range(current.range.clone(), &replacement);
        let verified = asciidoc_html5::load_with(&result, &options);
        let expected = current.range.start..current.range.start + replacement.len();
        source_references(&verified, &result).iter().any(|candidate| {
            candidate.range == expected && candidate.href() == current.href()
                && candidate.behavior().as_ref() == Some(behavior)
                && candidate.options.unrelated_to_behavior() == current.options.unrelated_to_behavior()
        }).then_some(result)
    }

    pub fn authored(&self) -> &str {
        &self.source[self.range.clone()]
    }

    pub fn line(&self) -> usize {
        1 + self.source[..self.range.start]
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count()
    }

    pub(crate) fn authored_range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub(crate) fn literal_fragment_range(&self) -> Option<Range<usize>> {
        let target = self.href.strip_prefix('#')?;
        let raw = self.authored().get(self.target_range.clone())?;
        let trimmed = raw.trim();
        let id = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if id != target {
            return None;
        }
        let prefix = raw.len() - raw.trim_start().len() + trimmed.len() - id.len();
        let start = self.range.start + self.target_range.start + prefix;
        Some(start..start + id.len())
    }

    pub(crate) fn destination_patch(
        &self,
        source: &str,
        target: &str,
    ) -> Option<(Range<usize>, String)> {
        let updated = self.write(source, target, None)?;
        let replacement = updated
            .strip_prefix(&source[..self.range.start])?
            .strip_suffix(&source[self.range.end..])?;
        Some((self.range.clone(), replacement.into()))
    }

    pub(crate) fn destination_patch_in_dsv(
        &self,
        source: &str,
        target: &str,
        separator: &str,
    ) -> Option<(Range<usize>, String)> {
        if self.source.as_ref() != source || !valid_target(target) {
            return None;
        }
        let id = target.strip_prefix('#')?;
        let authored = self.authored();
        let written_target = match self.form {
            Form::Shorthand | Form::Xref if !id.contains(',') => {
                if self.form == Form::Shorthand
                    || !authored[self.target_range.clone()].starts_with('#')
                {
                    id
                } else {
                    target
                }
            }
            Form::Link => target,
            _ => return None,
        };
        // The delimiter would split the field if the ordinary link writer
        // reparsed here. The table transaction verifies the escaped result.
        let escaped = written_target.replace(separator, &format!("\\{separator}"));
        let mut replacement = authored.to_owned();
        replacement.replace_range(self.target_range.clone(), &escaped);
        Some((self.range.clone(), replacement))
    }

    /// Remove the selected destination only if rendering proves that the
    /// same label and surrounding document survive.
    pub fn unlink(&self, source: &str, displayed_label: &str) -> Option<String> {
        if self.source.as_ref() != source || displayed_label.trim().is_empty() {
            return None;
        }
        let authored = match &self.label {
            Label::Existing { range, .. } => self.authored().get(range.clone()),
            _ => None,
        };
        let options = crate::render::preview_options();
        let original = asciidoc_html5::convert_with(source, &options);
        let link_escape = format!("\\{displayed_label}");
        let literal = crate::clipboard::plain_blocks(displayed_label);
        let id_prefix = self
            .options
            .id
            .as_ref()
            .map(|id| format!("[[{id}]]"))
            .unwrap_or_default();
        let empty_anchor = self
            .options
            .id
            .as_ref()
            .map(|id| format!(r#"<a id="{id}"></a>"#))
            .unwrap_or_default();

        static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?s)<a\s+(?:[^">]|"[^"]*")*?\bhref="[^"]*"[^>]*>(.*?)</a>"#)
                .expect("anchor with a link target")
        });
        for label in authored
            .into_iter()
            .chain([link_escape.as_str(), literal.as_str()])
        {
            if label.is_empty() || label.contains(['\n', '\r']) {
                continue;
            }
            let mut candidate = source.to_string();
            candidate.replace_range(self.range.clone(), &format!("{id_prefix}{label}"));
            let rendered = asciidoc_html5::convert_with(&candidate, &options);
            if ANCHOR.captures_iter(&original).any(|anchor| {
                let entire = anchor.get(0).expect("matched anchor");
                rendered
                    .strip_prefix(&original[..entire.start()])
                    .and_then(|tail| tail.strip_prefix(&empty_anchor))
                    .and_then(|tail| tail.strip_prefix(&anchor[1]))
                    == Some(&original[entire.end()..])
            }) {
                return Some(candidate);
            }
        }
        None
    }

    /// Apply just the changed fields, leaving the original spelling of a
    /// generated or formatted label intact when the writer only changes the URL.
    pub fn write(&self, source: &str, target: &str, label: Option<&str>) -> Option<String> {
        self.write_variant(source, target, label, false)
    }

    pub(crate) fn write_to_project_document(
        &self,
        source: &str,
        target: &str,
        label: Option<&str>,
    ) -> Option<String> {
        let target = target.trim();
        if target == self.target() || !self.is_cross_reference() {
            return self.write(source, target, label);
        }
        let legacy = crate::inline_authoring::project_reference_shorthand(target);
        let heading = if (legacy || self.form == Form::Shorthand) && !target.contains('#') { "#" } else { "" };
        self.write_variant(source, &format!("{target}{heading}"), label, legacy)
    }

    fn write_variant(
        &self,
        source: &str,
        target: &str,
        label: Option<&str>,
        portable_shorthand: bool,
    ) -> Option<String> {
        if self.source.as_ref() != source {
            return None;
        }
        let raw = source.get(self.range.clone())?;
        let target = target.trim();
        let target_changed = target != self.target();
        let mut replacement = raw.to_string();

        if target_changed && !valid_target(target) {
            return None;
        }
        let written_target = if !target_changed {
            &raw[self.target_range.clone()]
        } else if matches!(self.form, Form::Xref | Form::Shorthand) {
            if target.contains([',', '<', '>'])
                || target.contains("://")
                || target.starts_with("mailto:")
            {
                return None;
            }
            if self.form == Form::Shorthand || !raw[self.target_range.clone()].starts_with('#') {
                target.trim_start_matches('#')
            } else {
                target
            }
        } else {
            target
        };

        let label = label.map(str::trim);
        if label.is_some_and(|text| text.chars().any(char::is_control)) {
            return None;
        }
        let switch_to_macro = matches!(self.form, Form::Url | Form::BareUrl | Form::AngledUrl)
            && target_changed
            && !crate::source::is_linkable(target);

        match (&self.label, label) {
            (
                Label::Existing {
                    range,
                    quoted,
                    has_options,
                },
                Some(text),
            ) => {
                if (self.form == Form::Shorthand && text.contains(['<', '>']))
                    || (*quoted && text.contains('"'))
                {
                    return None;
                }
                let mut text = encode_label(text);
                if *has_options && !quoted && text.contains(',') {
                    if text.contains('"') {
                        return None;
                    }
                    text = format!("\"{text}\"");
                }
                replacement.replace_range(range.clone(), &text);
            }
            (Label::BeforeOptions(index), Some(text)) if !text.is_empty() => {
                let text = quote_if_needed(text)?;
                replacement.insert_str(*index, &format!("{text},"));
            }
            (Label::Missing, Some(text)) if !text.is_empty() => {
                let text = encode_label(text);
                replacement = match self.form {
                    Form::Shorthand if !text.contains(['<', '>']) => {
                        format!("<<{written_target},{text}>>")
                    }
                    Form::Shorthand => return None,
                    Form::BareUrl | Form::AngledUrl if switch_to_macro => {
                        format!("link:{written_target}[{text}]")
                    }
                    Form::BareUrl | Form::AngledUrl => format!("{written_target}[{text}]"),
                    _ => return None,
                };
                return self.replace_verified(source, &replacement, target);
            }
            _ => {}
        }

        if switch_to_macro && self.form != Form::Url {
            replacement = format!("link:{written_target}[]");
        } else {
            replacement.replace_range(self.target_range.clone(), written_target);
            if switch_to_macro {
                replacement.insert_str(0, "link:");
            }
        }
        if portable_shorthand && self.form == Form::Xref {
            let (destination, body) = replacement.strip_prefix("xref:")?
                .strip_suffix(']')?.split_once('[')?;
            if body.contains(">>") {
                return None;
            }
            replacement = format!("<<{destination},{body}>>");
        }
        self.replace_verified(source, &replacement, target)
    }

    fn replace_verified(&self, source: &str, replacement: &str, target: &str) -> Option<String> {
        let mut edited = source.to_string();
        edited.replace_range(self.range.clone(), replacement);
        if edited == source {
            return Some(edited);
        }
        let parsed = asciidoc_html5::load_with(&edited, &crate::render::preview_options());
        let expected = self.range.start..self.range.start + replacement.len();
        source_references(&parsed, &edited)
            .into_iter()
            .any(|candidate| {
                let target_matches = if target == self.target() {
                    candidate.href == self.href
                } else if matches!(self.form, Form::Xref | Form::Shorthand) {
                    candidate
                        .target
                        .strip_prefix('#')
                        .unwrap_or(&candidate.target)
                        == target.strip_prefix('#').unwrap_or(target)
                } else {
                    candidate.href == target
                };
                candidate.range == expected && target_matches && candidate.options == self.options
            })
            .then_some(edited)
    }
}

fn bracketed(
    raw: &str,
    reference: &Ref<'_>,
    form: Form,
    start: usize,
) -> Option<(Form, Range<usize>, Label)> {
    let open = raw.find('[')?;
    let body = raw.strip_suffix(']')?.get(open + 1..)?;
    let has_options = reference
        .attrs
        .attributes()
        .any(|attr| attr.name().is_some())
        || (form == Form::Xref && body.contains('=') && (body.contains(',') || named_attribute(body)));
    let first = if has_options {
        before_unquoted(body, ',')?
    } else {
        body
    };
    if has_options && named_attribute(first) {
        return Some((form, start..open, Label::BeforeOptions(open + 1)));
    }
    let trimmed = first.trim();
    let leading = first.len() - first.trim_start().len();
    let mut start_label = open + 1 + leading;
    let mut end_label = start_label + trimmed.len();
    let quoted =
        has_options && trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2;
    if quoted {
        start_label += 1;
        end_label -= 1;
    }
    if form != Form::Xref
        && raw[start_label..end_label].ends_with('^')
        && reference.window.is_some()
    {
        end_label -= 1;
    }
    let label = Label::Existing {
        range: start_label..end_label,
        quoted,
        has_options,
    };
    Some((form, start..open, label))
}

fn named_attribute(value: &str) -> bool {
    value.split_once('=').is_some_and(|(key, _)| {
        let key = key.trim();
        !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    })
}

fn quote_link_label(label: &str) -> String {
    if label.contains([',', '"']) || named_attribute(label) {
        format!("\"{}\"", label.replace('"', "&quot;"))
    } else {
        label.to_owned()
    }
}

fn unquote_link_label(body: &str) -> &str {
    body.strip_prefix('"').and_then(|label| label.strip_suffix('"')).unwrap_or(body)
}

fn before_unquoted(body: &str, separator: char) -> Option<&str> {
    let mut quoted = false;
    let mut escaped = false;
    for (index, character) in body.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            character if character == separator && !quoted => return Some(&body[..index]),
            _ => {}
        }
    }
    (!quoted).then_some(body)
}

pub(crate) fn valid_target(target: &str) -> bool {
    let scheme = target.split_once(':').map_or("", |(scheme, _)| scheme);
    !target.is_empty()
        && !target.chars().any(|c| c.is_whitespace() || c.is_control())
        && !target.contains(['[', ']', '<', '>', '"', '\'', '\\', '{', '}'])
        && !["javascript", "data", "vbscript"]
            .iter()
            .any(|blocked| scheme.eq_ignore_ascii_case(blocked))
}

fn encode_label(text: &str) -> String {
    // Keep literal form input out of the macro's attribute and window syntax.
    text.replace('&', "&amp;")
        .replace(']', "\\]")
        .replace('=', "&#61;")
        .replace('^', "&#94;")
}

pub(crate) fn encode_formatted_label(text: &str) -> String {
    text.replace(']', "&#93;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(',', "&#44;")
        .replace('=', "&#61;")
        .replace('"', "&quot;")
        .replace('^', "&#94;")
}

fn quote_if_needed(text: &str) -> Option<String> {
    let text = encode_label(text);
    if text.contains(',') {
        if text.contains('"') {
            return None;
        }
        return Some(format!("\"{text}\""));
    }
    Some(text)
}

fn unescape_html(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits(source: &str) -> Vec<Edit> {
        let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
        let mut edits: Vec<_> = from_document(&document, source)
            .into_values()
            .flatten()
            .collect();
        edits.sort_by_key(|edit| edit.range.start);
        edits
    }

    #[test]
    fn updates_the_second_of_two_links_and_retains_options() {
        let input = "= Test\n\nRead https://example.test/a[guide,role=nav] and https://example.test/a[guide, window=_blank].\n";
        let edits = edits(input);
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].href(), "https://example.test/a");
        assert_eq!(edits[1].target(), "https://example.test/a");
        assert_eq!(
            edits[1]
                .write(input, "https://example.test/b", Some("details, part two"))
                .unwrap(),
            "= Test\n\nRead https://example.test/a[guide,role=nav] and https://example.test/b[\"details, part two\", window=_blank].\n"
        );
    }

    #[test]
    fn edits_link_behavior_and_preserves_a_formatted_label_and_unrelated_options() {
        let input = "= Test\n\nRead link:guide.html[*Safety guide*^,role=nav, opts=custom].\n";
        let link = edits(input).remove(0);
        assert_eq!(link.behavior().unwrap().window, "_blank");
        let behavior = LinkBehavior { window: "read-later".into(), tooltip: "Check, then close".into(), nofollow: true, noopener: true };
        let edited = link.write_with_behavior(input, "guide.html", None, &behavior).unwrap();
        assert_eq!(edited, input.replace("*Safety guide*^,role=nav, opts=custom", "*Safety guide*,role=nav, opts=\"custom,nofollow,noopener\",window=read-later,title=\"Check, then close\""));
        let reopened = edits(&edited).remove(0);
        assert_eq!(reopened.behavior(), Some(behavior));
        let reset = reopened.write_with_behavior(&edited, "guide.html", None, &LinkBehavior::default()).unwrap();
        assert!(reset.contains("[*Safety guide*,role=nav, opts=\"custom\"]"));
    }

    #[test]
    fn adds_behavior_to_an_existing_link_with_punctuation_in_the_label() {
        let input = "Read link:guide.html[Check *this*, then close].\n";
        let link = edits(input).remove(0);
        let behavior = LinkBehavior { tooltip: "Checklist".into(), ..LinkBehavior::default() };
        let edited = link.write_with_behavior(input, "guide.html", None, &behavior).unwrap();
        assert_eq!(edited, "Read link:guide.html[\"Check *this*, then close\",title=Checklist].\n");
        assert_eq!(edits(&edited).remove(0).write_with_behavior(&edited, "guide.html", None, &LinkBehavior::default()).unwrap(), input);
    }

    #[test]
    fn writes_punctuation_into_a_projected_label_without_changing_options() {
        let suffix = ",role=reference, window=_blank, title=\"Service handbook\"]";
        let input = format!("Read link:guide.html[*inside*{suffix}].\n");
        let renamed =
            write_projected_label("link:guide.html[", "*inside*", suffix, "inside, ] #part");
        let edited = format!("Read {renamed}.\n");
        assert_eq!(
            renamed,
            format!("link:guide.html[\"inside, &#93; #part\"{suffix}")
        );
        let previous = edits(&input).remove(0);
        let current = edits(&edited).remove(0);
        assert_eq!(current.href(), previous.href());
        assert!(current.options == previous.options);
        let html = asciidoc_html5::convert_with(&edited, &crate::render::preview_options());
        assert!(html.contains("inside, &#93; #part"), "{html}");
    }

    #[test]
    fn unlinks_a_formatted_label_or_bare_url_without_changing_other_content() {
        let source = "Read link:guide.html[*quick guide*] or https://example.test/guide.\n";
        assert_eq!(
            edits(source)[0].unlink(source, "quick guide").unwrap(),
            "Read *quick guide* or https://example.test/guide.\n",
        );
        assert_eq!(
            edits(source)[1]
                .unlink(source, "https://example.test/guide")
                .unwrap(),
            "Read link:guide.html[*quick guide*] or \\https://example.test/guide.\n",
        );
    }

    #[test]
    fn updates_xref_targets_with_their_authored_syntax() {
        let input = "See xref:old[the *instructions*], <<old>>, and xref:old[] for details.\n\n[#old]\n== Old\n\n[#new]\n== New\n";
        let edits = edits(input);
        assert_eq!(edits.len(), 3);
        assert_eq!(edits[0].href(), "#old");
        assert_eq!(edits[0].target(), "#old");
        assert_eq!(
            edits[0].write(input, "#new", None).unwrap(),
            input.replacen(
                "xref:old[the *instructions*]",
                "xref:new[the *instructions*]",
                1
            )
        );
        assert_eq!(
            edits[1]
                .write(input, "#new", Some("New instructions"))
                .unwrap(),
            input.replacen("<<old>>", "<<new,New instructions>>", 1)
        );
        assert_eq!(
            edits[2].write(input, "#new", None).unwrap(),
            input.replacen("xref:old[]", "xref:new[]", 1)
        );
    }

    #[test]
    fn maps_crlf_unicode_and_conditional_origins_to_original_bytes() {
        let input = "= Test\r\n\r\nifdef::absent[]\r\n🌱 link:start.html[Read].\r\nendif::[]\r\n\r\n🌱 link:start.html[Read].\r\n";
        let edits = edits(input);
        assert_eq!(edits.len(), 1);
        assert_eq!(
            edits[0].write(input, "next.html", None).unwrap(),
            input.replace(
                "endif::[]\r\n\r\n🌱 link:start.html",
                "endif::[]\r\n\r\n🌱 link:next.html"
            )
        );
    }

    #[test]
    fn keeps_bare_links_bare_until_a_label_is_supplied() {
        let input = "See <https://example.test/a> for details.\n";
        let edits = edits(input);
        assert_eq!(edits.len(), 1);
        assert_eq!(
            edits[0]
                .write(input, "https://example.test/b", None)
                .unwrap(),
            "See <https://example.test/b> for details.\n"
        );
        assert_eq!(
            edits[0]
                .write(input, "guide.html", Some("the guide"))
                .unwrap(),
            "See link:guide.html[the guide] for details.\n"
        );
    }

    #[test]
    fn link_panel_text_does_not_create_options() {
        let input = "See link:guide.html[guide].\n";
        let edit = edits(input).remove(0);
        for (text, expected) in [
            (
                "Annual plan, window=_blank",
                "Annual plan, window&#61;_blank",
            ),
            ("role=nav", "role&#61;nav"),
            ("Archive^", "Archive&#94;"),
        ] {
            let saved = edit.write(input, "guide.html", Some(text)).unwrap();
            let html = asciidoc_html5::convert_with(&saved, &crate::render::preview_options());
            assert!(
                html.contains(&format!(r#"<a href="guide.html">{expected}</a>"#)),
                "{html}"
            );
        }
    }

    #[test]
    fn keeps_authored_options_when_edited_label_mentions_options() {
        let input = "See https://example.test/guide[guide,role=nav,window=_blank].\n";
        let edit = edits(input).remove(0);
        let saved = edit
            .write(
                input,
                "https://example.test/next",
                Some("Archive, role=reference^"),
            )
            .unwrap();
        let html = asciidoc_html5::convert_with(&saved, &crate::render::preview_options());
        assert!(html.contains(r#"<a href="https://example.test/next" class="nav" target="_blank" rel="noopener">Archive, role&#61;reference&#94;</a>"#), "{html}");
        assert!(saved.contains(r#",role=nav,window=_blank]"#), "{saved}");
    }

    #[test]
    fn rejects_stale_snapshots_invalid_destinations_and_raw_anchor_sequences() {
        let input = "See link:guide.html[guide].\n";
        let candidates = edits(input);
        assert_eq!(candidates.len(), 1);
        assert!(
            candidates[0]
                .write("See link:other.html[guide].\n", "next.html", None)
                .is_none()
        );
        assert!(candidates[0].write(input, "next.html[", None).is_none());
        assert!(
            candidates[0]
                .write(input, "javascript:alert(1)", None)
                .is_none()
        );
        assert!(
            edits("See +++<a href='guide.html'>guide</a>+++ and link:guide.html[guide].\n")
                .is_empty()
        );
    }
}
