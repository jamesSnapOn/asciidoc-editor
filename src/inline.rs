//! Turning rendered inline HTML back into AsciiDoc.
//!
//! The rich-text surface lets the browser edit rendered HTML directly, so an
//! edited block has to be written back as AsciiDoc. Rather than walk the DOM
//! and emit text in one pass, the DOM is first read into this small tree; the
//! tree is what the tests exercise, and it is also what tells us whether a
//! block can be edited at all (see [`crate::wysiwyg`]).

use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

/// A rendered break that was verified against an explicit ` +` in the source.
pub const HARD_BREAK: &str = "data-edit-hard-break";
pub(crate) const SOFT_WRAP: &str = "data-edit-soft-wrap";
/// Keeps the browser's caret on an empty final line without writing a break.
pub const TERMINAL_BREAK: &str = "data-edit-terminal-break";
pub const PROTECTED_SOURCE: &str = "data-edit-inline-source";
pub(crate) const EDITABLE_INDEX_TERM: &str = "data-edit-inline-index-term";
pub const SOURCE_DELIMITER: &str = "data-edit-inline-delimiter";
pub const STYLE_PREFIX: &str = "data-edit-style-prefix";
pub const GENERATED_HEADING_PREFIX: &str = "data-edit-heading-prefix";
pub const GENERATED_HEADING_LINK: &str = "data-edit-heading-link";
pub const PASSTHROUGH_START: &str = "data-edit-passthrough-start";
pub const PASSTHROUGH_END: &str = "data-edit-passthrough-end";
pub const LINK_LABEL_PREFIX: &str = "data-edit-link-label-prefix";
pub const LINK_LABEL_SOURCE: &str = "data-edit-link-label-source";
pub const LINK_LABEL_SUFFIX: &str = "data-edit-link-label-suffix";

/// An inline construct the rich-text surface understands.
///
/// Anything absent from this list — footnotes, images, attribute references,
/// character substitutions — is why a block may be refused for editing: what
/// cannot be represented here cannot be written back faithfully.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Source(String),
    PassthroughText {
        start: String,
        end: String,
        text: String,
    },
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Code(Vec<Inline>),
    Delimited {
        delimiter: String,
        children: Vec<Inline>,
    },
    Role {
        role: &'static str,
        children: Vec<Inline>,
    },
    Link {
        href: String,
        children: Vec<Inline>,
    },
    SourceLink {
        prefix: String,
        label: String,
        suffix: String,
        children: Vec<Inline>,
    },
    LineBreak,
    HardLineBreak(String),
}

/// Writes a tree back out as AsciiDoc.
pub fn to_asciidoc(nodes: &[Inline]) -> String {
    write(nodes, false, false)
}

/// Trims the renderer's surrounding whitespace, retaining the original
/// padding after a hard-break marker even at the end of an item or block.
pub fn block_text(nodes: &[Inline]) -> String {
    let mut written = to_asciidoc(nodes).trim().to_string();
    let last = nodes
        .iter()
        .rev()
        .find(|node| !matches!(node, Inline::Text(text) if text.trim().is_empty()));
    if let Some(Inline::HardLineBreak(source)) = last {
        let marker = source.split('\n').next().unwrap_or_default();
        written.push_str(&marker[marker.trim_end_matches([' ', '\t']).len()..]);
    }
    written
}

/// Keeps inline formatting when converting a paragraph into a single line.
pub fn to_asciidoc_with_soft_breaks(nodes: &[Inline]) -> String {
    write(nodes, true, false)
}

fn write(nodes: &[Inline], soften_breaks: bool, in_script: bool) -> String {
    let mut out = String::new();

    for (index, node) in nodes.iter().enumerate() {
        let contents = |children: &[Inline]| write(children, soften_breaks, in_script);
        let following = &nodes[index + 1..];
        match node {
            // Superscript and subscript require a non-whitespace run. Use
            // character references so the words still wrap normally. Leave
            // the spaces inside imported macro attributes untouched.
            Inline::Text(text) if in_script => {
                out.push_str(&text.replace([' ', '\u{a0}'], "&#32;").replace('\t', "&#9;"));
            }
            // Browsers pad an edit with non-breaking spaces to hold the
            // spacing around it. They look like spaces, so writing them into
            // the source leaves invisible characters that AsciiDoc does not
            // treat as word boundaries.
            Inline::Text(text) => out.push_str(&text.replace('\u{a0}', " ")),
            Inline::Source(source) => out.push_str(source),
            Inline::PassthroughText { start, end, text } => {
                out.push_str(start);
                let escape_plus = text.contains("+++");
                for ch in text.chars() {
                    match ch {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        '+' if escape_plus => out.push_str("&#43;"),
                        '\n' | '\r' => out.push(' '),
                        _ => out.push(ch),
                    }
                }
                out.push_str(end);
            }
            Inline::Strong(children) => wrap(&mut out, '*', &contents(children), following),
            Inline::Emphasis(children) => wrap(&mut out, '_', &contents(children), following),
            Inline::Code(children) => wrap(&mut out, '`', &contents(children), following),
            Inline::Delimited {
                delimiter,
                children,
            } => {
                let script = in_script || matches!(delimiter.as_str(), "^" | "~");
                let text = write(children, soften_breaks, script);
                if !text.is_empty() {
                    out.push_str(delimiter);
                    out.push_str(&text);
                    out.push_str(delimiter);
                }
            }
            Inline::Role { role, children } => {
                let text = contents(children);
                if !text.is_empty() {
                    out.push_str(&format!("[.{role}]##{text}##"));
                }
            }
            Inline::LineBreak => out.push('\n'),
            Inline::HardLineBreak(_) if soften_breaks => out.push('\n'),
            Inline::HardLineBreak(source) => out.push_str(source),
            Inline::Link { href, children } => {
                let text = contents(children);

                // A recognised target shown as itself renders from the bare
                // URL; anything else needs the macro, and a target AsciiDoc
                // would not recognise needs it spelled out.
                if text == *href && crate::source::is_linkable(href) {
                    out.push_str(href);
                } else {
                    out.push_str(&crate::source::link_macro(href, &text));
                }
            }
            Inline::SourceLink {
                prefix,
                label,
                suffix,
                children,
            } => {
                out.push_str(&crate::link_edit::write_projected_label(
                    prefix,
                    label,
                    suffix,
                    &contents(children),
                ));
            }
        }
    }

    out
}

/// Leading character of the next source token. A browser selection often
/// leaves an empty text node between the new mark and the rest of the word.
fn first_character(node: &Inline) -> Option<char> {
    match node {
        Inline::Text(text) | Inline::Source(text) => text.chars().next(),
        Inline::SourceLink { prefix, .. } => prefix.chars().next(),
        Inline::PassthroughText { start, .. } => start.chars().next(),
        Inline::Delimited { delimiter, .. } => delimiter.chars().next(),
        Inline::Strong(_) => Some('*'),
        Inline::Emphasis(_) => Some('_'),
        Inline::Code(_) => Some('`'),
        Inline::Role { .. } => Some('['),
        Inline::Link { href, .. } if crate::source::is_linkable(href) => href.chars().next(),
        Inline::Link { .. } => Some('l'), // link:target[label]
        Inline::LineBreak | Inline::HardLineBreak(_) => Some('\n'),
    }
}

/// Single delimiters only work on word boundaries. Use the same Unicode
/// word class as the parser and the extra exclusions for monospace spans.
fn wrap(out: &mut String, marker: char, text: &str, following: &[Inline]) {
    if text.is_empty() {
        return;
    }

    static WORD: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\w").unwrap());
    let disallowed = |ch: char| {
        WORD.is_match(ch.encode_utf8(&mut [0; 4]))
            || (marker == '`' && matches!(ch, '"' | '\'' | '`'))
    };
    let double = out
        .chars()
        .next_back()
        .is_some_and(|ch| disallowed(ch) || matches!(ch, '&' | ';' | ':' | '}'))
        || following
            .iter()
            .find_map(first_character)
            .is_some_and(disallowed)
        || text.starts_with(char::is_whitespace)
        || text.ends_with(char::is_whitespace);
    if double {
        out.push(marker);
    }
    out.push(marker);
    out.push_str(text);
    out.push(marker);
    if double {
        out.push(marker);
    }
}

/// Reads the inline content of a rendered element.
pub fn from_node(node: &Node) -> Vec<Inline> {
    let mut out = Vec::new();
    collect(node, &mut out);
    out
}

/// Reads a run of sibling nodes, rather than the children of one parent.
///
/// List items mix inline content with nested lists, so their content has to be
/// read node by node.
pub fn from_nodes(nodes: &[Node]) -> Vec<Inline> {
    let mut out = Vec::new();
    for node in nodes {
        visit(node, &mut out);
    }
    out
}

pub(crate) fn macro_source(element: &Element) -> Option<String> {
    let authored = element.get_attribute(PROTECTED_SOURCE)?;
    if element.has_attribute(EDITABLE_INDEX_TERM) {
        return index_term_source(element, &authored);
    }
    Some(authored)
}

pub(crate) fn index_term_source(element: &Element, authored: &str) -> Option<String> {
    let (open, close) = if authored.starts_with("((") && !authored.starts_with("(((") {
        ("((", "))")
    } else {
        ("indexterm2:[", "]")
    };
    let previous = authored.strip_prefix(open)?.strip_suffix(close)?;
    let children = from_node(element.unchecked_ref());
    let text = to_asciidoc_with_soft_breaks(&children);
    if text.trim().is_empty() {
        return Some(String::new());
    }
    // Keep an authored closing delimiter inside its original inner syntax.
    // Newly typed characters cannot prematurely close the index wrapper.
    if text.matches(close).count() > previous.matches(close).count() {
        if children.iter().all(|node| matches!(node, Inline::Text(_))) {
            return Some(format!("indexterm2:[{}]", text.replace(']', "\\]")));
        }
        return Some(authored.to_owned());
    }
    Some(format!("{open}{text}{close}"))
}

fn collect(parent: &Node, out: &mut Vec<Inline>) {
    let children = parent.child_nodes();

    for index in 0..children.length() {
        if let Some(node) = children.item(index) {
            visit(&node, out);
        }
    }
}

fn visit(node: &Node, out: &mut Vec<Inline>) {
    match node.node_type() {
        Node::TEXT_NODE => {
            if let Some(text) = node.text_content() {
                out.push(Inline::Text(text));
            }
        }
        Node::ELEMENT_NODE => {
            // Cast unchecked: nodes from the preview iframe belong to its own
            // realm, where an `instanceof` check would fail.
            let element: &Element = node.unchecked_ref();
            if element.has_attribute(GENERATED_HEADING_PREFIX)
                || element.has_attribute(TERMINAL_BREAK)
            {
                return;
            }
            if element.has_attribute(GENERATED_HEADING_LINK) {
                collect(node, out);
                return;
            }
            if element.has_attribute(SOFT_WRAP) {
                let mut children = Vec::new();
                collect(node, &mut children);
                // Chromium can put typed text into the preceding wrap span,
                // replacing its newline with an ordinary or nonbreaking space.
                if let Some(Inline::Text(text)) = children.first_mut()
                    && let Some(separator @ ('\n' | ' ' | '\u{a0}')) = text.chars().next()
                {
                    text.replace_range(..separator.len_utf8(), "\n");
                }
                out.extend(children);
                return;
            }
            if let Some(source) = macro_source(element) {
                out.push(Inline::Source(source));
                return;
            }
            if let (Some(start), Some(end)) = (
                element.get_attribute(PASSTHROUGH_START),
                element.get_attribute(PASSTHROUGH_END),
            ) {
                out.push(Inline::PassthroughText {
                    start,
                    end,
                    text: element.text_content().unwrap_or_default(),
                });
                return;
            }

            // A block title is a label the renderer places inside the block —
            // an admonition keeps one in the same cell as its text — and is
            // written back from its own line, not as part of this content.
            if element.tag_name() != "A" && element.class_list().contains("title") {
                return;
            }

            let mut children = Vec::new();
            collect(node, &mut children);

            if let Some(delimiter) = element.get_attribute(SOURCE_DELIMITER) {
                if let Some(prefix) = element.get_attribute(STYLE_PREFIX) {
                    let body = to_asciidoc(&children);
                    if !body.is_empty() {
                        out.push(Inline::Source(format!(
                            "{prefix}{delimiter}{body}{delimiter}"
                        )));
                    }
                    return;
                }
                out.push(Inline::Delimited {
                    delimiter,
                    children,
                });
                return;
            }

            match element.tag_name().to_ascii_uppercase().as_str() {
                // `execCommand` emits `b`/`i`; the renderer emits `strong`/`em`.
                "STRONG" | "B" => out.push(Inline::Strong(children)),
                "EM" | "I" => out.push(Inline::Emphasis(children)),
                "CODE" => out.push(Inline::Code(children)),
                "SUP" => out.push(Inline::Delimited {
                    delimiter: "^".into(),
                    children,
                }),
                "SUB" => out.push(Inline::Delimited {
                    delimiter: "~".into(),
                    children,
                }),
                "MARK" => out.push(Inline::Delimited {
                    delimiter: "##".into(),
                    children,
                }),
                "U" => out.push(Inline::Role {
                    role: "underline",
                    children,
                }),
                "S" | "STRIKE" => out.push(Inline::Role {
                    role: "line-through",
                    children,
                }),
                "SPAN" if element.class_name() == "underline" => out.push(Inline::Role {
                    role: "underline",
                    children,
                }),
                "SPAN" if element.class_name() == "line-through" => out.push(Inline::Role {
                    role: "line-through",
                    children,
                }),
                "BR" => out.push(
                    element
                        .get_attribute(HARD_BREAK)
                        .map_or(Inline::LineBreak, Inline::HardLineBreak),
                ),
                "A" => {
                    let link = match (
                        element.get_attribute(LINK_LABEL_PREFIX),
                        element.get_attribute(LINK_LABEL_SOURCE),
                        element.get_attribute(LINK_LABEL_SUFFIX),
                    ) {
                        (Some(prefix), Some(label), Some(suffix)) => Inline::SourceLink {
                            prefix,
                            label,
                            suffix,
                            children,
                        },
                        _ => Inline::Link {
                            href: element.get_attribute("href").unwrap_or_default(),
                            children,
                        },
                    };
                    out.push(link);
                }
                // Unknown wrappers contribute their content but not themselves,
                // so a stray `span` cannot break a round trip.
                _ => out.extend(children),
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Inline {
        Inline::Text(value.to_string())
    }

    #[test]
    fn writes_formatting_markers() {
        let tree = vec![
            text("plain "),
            Inline::Strong(vec![text("bold")]),
            text(" "),
            Inline::Emphasis(vec![text("italic")]),
            text(" "),
            Inline::Code(vec![text("mono")]),
        ];

        assert_eq!(to_asciidoc(&tree), "plain *bold* _italic_ `mono`");
    }

    #[test]
    fn writes_marks_at_either_edge_and_inside_a_word() {
        let tree = [
            Inline::Strong(vec![text("inter")]),
            text(""),
            text("lock "),
            text("Må"),
            Inline::Emphasis(vec![text("tt")]),
            text("et "),
            text("step"),
            Inline::Code(vec![text("One")]),
            text(" (*kept*) "),
            Inline::Strong(vec![text("whole")]),
            text("."),
        ];
        let source = to_asciidoc(&tree);
        assert_eq!(
            source,
            "**inter**lock Må__tt__et step``One`` (*kept*) *whole*."
        );
        let html = crate::render::render(&source, true).html;
        assert!(
            html.contains("<strong>inter</strong>lock Må<em>tt</em>et step<code>One</code>"),
            "{html}"
        );
    }

    #[test]
    fn preserves_explicit_delimiters_and_handles_quoted_code() {
        let tree = [
            text("Use \""),
            Inline::Code(vec![text("mode")]),
            text("\" beside "),
            Inline::Delimited {
                delimiter: "**".into(),
                children: vec![text("existing")],
            },
            text(" and "),
            Inline::Emphasis(vec![text("padded ")]),
            text("text."),
        ];
        assert_eq!(
            to_asciidoc(&tree),
            "Use \"``mode``\" beside **existing** and __padded __text."
        );
    }

    #[test]
    fn multiword_script_spaces_reparse_without_changing_protected_content() {
        for (marker, tag) in [("^", "sup"), ("~", "sub")] {
            let script = Inline::Delimited {
                delimiter: marker.into(),
                children: vec![text("upper limit")],
            };
            let source = to_asciidoc(&[text("X"), script, text(" stays.")]);
            assert_eq!(source, format!("X{marker}upper&#32;limit{marker} stays."));
            let html = crate::render::render(&source, true).html;
            assert!(
                html.contains(&format!("X<{tag}>upper"))
                    && html.contains(&format!("limit</{tag}> stays.")),
                "{html}"
            );
            let imported = Inline::Delimited {
                delimiter: marker.into(),
                children: vec![text("two"), Inline::Source("{nbsp}".into()), text("words")],
            };
            assert_eq!(
                to_asciidoc(&[imported]),
                format!("{marker}two{{nbsp}}words{marker}")
            );
        }
    }

    #[test]
    fn nests_formatting() {
        let tree = vec![Inline::Strong(vec![
            text("bold "),
            Inline::Emphasis(vec![text("and italic")]),
        ])];

        assert_eq!(to_asciidoc(&tree), "*bold _and italic_*");
    }

    #[test]
    fn drops_empty_formatting() {
        assert_eq!(to_asciidoc(&[Inline::Strong(vec![])]), "");
        assert_eq!(to_asciidoc(&[Inline::Code(vec![text("")])]), "");
    }

    #[test]
    fn writes_bare_and_labelled_links() {
        let bare = Inline::Link {
            href: "https://example.com".to_string(),
            children: vec![text("https://example.com")],
        };
        let labelled = Inline::Link {
            href: "https://example.com".to_string(),
            children: vec![text("Example")],
        };

        assert_eq!(to_asciidoc(&[bare]), "https://example.com");
        assert_eq!(to_asciidoc(&[labelled]), "https://example.com[Example]");
    }

    /// A target AsciiDoc would read as text rather than as a link has to keep
    /// its macro, or the round trip would quietly turn the link into words.
    #[test]
    fn spells_out_links_to_targets_without_a_scheme() {
        let relative = Inline::Link {
            href: "guide.html".to_string(),
            children: vec![text("The guide")],
        };

        assert_eq!(to_asciidoc(&[relative]), "link:guide.html[The guide]");
    }

    #[test]
    fn normalises_non_breaking_spaces() {
        let padded = vec![
            text("before\u{a0}"),
            Inline::Code(vec![text("x")]),
            text("\u{a0}after"),
        ];

        assert_eq!(to_asciidoc(&padded), "before `x` after");
    }

    #[test]
    fn line_breaks_become_newlines() {
        let tree = vec![text("one"), Inline::LineBreak, text("two")];

        assert_eq!(to_asciidoc(&tree), "one\ntwo");
    }

    #[test]
    fn hard_line_breaks_keep_the_asciidoc_marker() {
        let tree = vec![
            text("one"),
            Inline::HardLineBreak(" +\n".into()),
            text("two"),
        ];

        assert_eq!(to_asciidoc(&tree), "one +\ntwo");
    }

    #[test]
    fn block_text_keeps_break_padding_when_the_continuation_is_empty() {
        let tree = vec![
            text("\none"),
            Inline::HardLineBreak(" + \t\n  ".into()),
            text("\n"),
        ];

        assert_eq!(block_text(&tree), "one + \t");
    }

    #[test]
    fn converting_hard_breaks_leaves_literal_plus_signs() {
        let tree = vec![Inline::Strong(vec![
            text("one + two"),
            Inline::HardLineBreak(" +\n".into()),
            text("three"),
        ])];

        assert_eq!(to_asciidoc_with_soft_breaks(&tree), "*one + two\nthree*");
    }
}
