//! Source-backed edit plans for links rendered inside paragraphs.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, SimpleBlockStyle},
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

#[derive(Clone, PartialEq, Eq)]
struct LinkOptions {
    window: Option<String>,
    id: Option<String>,
    roles: Vec<String>,
    options: Vec<String>,
    named: Vec<(String, String)>,
    xrefstyle: Option<XrefStyle>,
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
        )
        .is_some()
            && !edits.is_empty()
        {
            links.insert(line, edits);
        }
    }
    links
}

fn collect(
    document: &Document<'_>,
    source: &Arc<str>,
    lines: &[usize],
    nodes: &[InlineNode<'_>],
    edits: &mut Vec<Edit>,
) -> Option<()> {
    for node in nodes {
        match node {
            InlineNode::Ref(reference) => {
                let span = reference.span();
                let range = local_span(document, source, lines, span)?;
                edits.push(Edit::new(Arc::clone(source), range, reference)?);
            }
            InlineNode::Styled(styled) => {
                collect(document, source, lines, &styled.children, edits)?;
            }
            // These can emit anchors independent of the Ref nodes in the paragraph.
            InlineNode::Raw { .. } | InlineNode::Footnote(_) | InlineNode::Image(_) => return None,
            _ => {}
        }
    }
    Some(())
}

fn local_span(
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

    pub fn authored(&self) -> &str {
        &self.source[self.range.clone()]
    }

    /// Apply just the changed fields, leaving the original spelling of a
    /// generated or formatted label intact when the writer only changes the URL.
    pub fn write(&self, source: &str, target: &str, label: Option<&str>) -> Option<String> {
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
        from_document(&parsed, &edited)
            .values()
            .flatten()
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
        || (form == Form::Xref && body.contains('=') && body.contains(','));
    let first = if has_options {
        first_attribute(body)?
    } else {
        body
    };
    if has_options
        && first.split_once('=').is_some_and(|(key, _)| {
            let key = key.trim();
            !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
    {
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

fn first_attribute(body: &str) -> Option<&str> {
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
            ',' if !quoted => return Some(&body[..index]),
            _ => {}
        }
    }
    (!quoted).then_some(body)
}

fn valid_target(target: &str) -> bool {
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
