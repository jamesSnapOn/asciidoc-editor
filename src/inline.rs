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
pub const PROTECTED_SOURCE: &str = "data-edit-inline-source";
pub const SOURCE_DELIMITER: &str = "data-edit-inline-delimiter";

/// An inline construct the rich-text surface understands.
///
/// Anything absent from this list — footnotes, images, attribute references,
/// character substitutions — is why a block may be refused for editing: what
/// cannot be represented here cannot be written back faithfully.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Source(String),
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Code(Vec<Inline>),
    Delimited {
        delimiter: String,
        children: Vec<Inline>,
    },
    Link {
        href: String,
        children: Vec<Inline>,
    },
    LineBreak,
    HardLineBreak(String),
}

/// Writes a tree back out as AsciiDoc.
pub fn to_asciidoc(nodes: &[Inline]) -> String {
    write(nodes, false)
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
    write(nodes, true)
}

fn write(nodes: &[Inline], soften_breaks: bool) -> String {
    let mut out = String::new();

    for node in nodes {
        match node {
            // Browsers pad an edit with non-breaking spaces to hold the
            // spacing around it. They look like spaces, so writing them into
            // the source leaves invisible characters that AsciiDoc does not
            // treat as word boundaries.
            Inline::Text(text) => out.push_str(&text.replace('\u{a0}', " ")),
            Inline::Source(source) => out.push_str(source),
            Inline::Strong(children) => wrap(&mut out, "*", children, soften_breaks),
            Inline::Emphasis(children) => wrap(&mut out, "_", children, soften_breaks),
            Inline::Code(children) => wrap(&mut out, "`", children, soften_breaks),
            Inline::Delimited {
                delimiter,
                children,
            } => wrap(&mut out, delimiter, children, soften_breaks),
            Inline::LineBreak => out.push('\n'),
            Inline::HardLineBreak(_) if soften_breaks => out.push('\n'),
            Inline::HardLineBreak(source) => out.push_str(source),
            Inline::Link { href, children } => {
                let text = write(children, soften_breaks);

                // A recognised target shown as itself renders from the bare
                // URL; anything else needs the macro, and a target AsciiDoc
                // would not recognise needs it spelled out.
                if text == *href && crate::source::is_linkable(href) {
                    out.push_str(href);
                } else {
                    out.push_str(&crate::source::link_macro(href, &text));
                }
            }
        }
    }

    out
}

/// Wraps formatted content in its markers, dropping empty formatting outright
/// — an empty `**` would be literal text rather than emphasis.
fn wrap(out: &mut String, marker: &str, children: &[Inline], soften_breaks: bool) {
    let text = write(children, soften_breaks);
    if text.is_empty() {
        return;
    }

    out.push_str(marker);
    out.push_str(&text);
    out.push_str(marker);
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
            if let Some(source) = element.get_attribute(PROTECTED_SOURCE) {
                out.push(Inline::Source(source));
                return;
            }

            // A block title is a label the renderer places inside the block —
            // an admonition keeps one in the same cell as its text — and is
            // written back from its own line, not as part of this content.
            if element.class_list().contains("title") {
                return;
            }

            let mut children = Vec::new();
            collect(node, &mut children);

            if let Some(delimiter) = element.get_attribute(SOURCE_DELIMITER) {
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
                "BR" => out.push(
                    element
                        .get_attribute(HARD_BREAK)
                        .map_or(Inline::LineBreak, Inline::HardLineBreak),
                ),
                "A" => out.push(Inline::Link {
                    href: element.get_attribute("href").unwrap_or_default(),
                    children,
                }),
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
