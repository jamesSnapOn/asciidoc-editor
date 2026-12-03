//! Source-backed inline elements for paragraphs whose rendered text is lossy.

use std::collections::HashMap;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, SimpleBlock, SimpleBlockStyle},
    inlines::{CharRef, InlineNode, SpanForm, StyleVariant},
    parser::Fidelity,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use crate::inline::{self, PROTECTED_SOURCE, SOURCE_DELIMITER};

pub type Paragraphs = HashMap<usize, Paragraph>;

pub struct Paragraph {
    source: String,
    parts: Vec<Part>,
}

struct Part {
    visible: Visible,
    source: Option<String>,
}

enum Visible {
    Text(String),
    Element {
        selector: &'static str,
        delimiter: Option<&'static str>,
    },
}

/// A paragraph is a candidate only if every inline has a contiguous span in
/// the same input buffer, and the renderer's block line maps to the root file.
pub fn from_document(document: &Document<'_>, source: &str) -> Paragraphs {
    document
        .descendant_blocks()
        .filter_map(|block| {
            let Block::Simple(simple) = block else {
                return None;
            };
            if simple.style() != SimpleBlockStyle::Paragraph {
                return None;
            }
            let location = simple.span();
            let origin = document.origin_of(location);
            if origin.file.is_some()
                || origin.fidelity != Fidelity::Verbatim
                || origin.line != location.line()
            {
                return None;
            }
            Some((location.line(), Paragraph::from_block(simple, source)?))
        })
        .collect()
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
    if padding.iter().all(|spaces| spaces.is_empty())
        || inline::block_text(&inline::from_node(paragraph)).trim_end()
            != lines.join("\n").trim_end()
    {
        return None;
    }

    let candidate: Element = paragraph.clone_node_with_deep(true).ok()?.unchecked_into();
    let mut padding = padding.into_iter();
    restore_padding(&candidate, &mut padding)?;
    padding.next().is_none().then_some(candidate)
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
    fn from_block(block: &SimpleBlock<'_>, source: &str) -> Option<Self> {
        let content = block.content();
        let original = content.original();
        let mut offset = original.byte_offset();
        let end = offset + original.data().len();
        if source.get(offset..end)? != original.data() {
            return None;
        }

        let mut parts = Vec::new();
        for inline in content.inlines() {
            let span = inline.span();
            let raw = span.data();
            if raw.is_empty() || span.byte_offset() != offset {
                return None;
            }
            let next = offset + raw.len();
            if next > end || source.get(offset..next)? != raw {
                return None;
            }
            Part::append(&mut parts, inline, raw)?;
            offset = next;
        }

        if offset != end
            || !parts.iter().any(|part| part.source.is_some())
            || !parts.iter().any(|part| {
                part.source.is_none()
                    && matches!(&part.visible, Visible::Text(text) if !text.trim().is_empty())
            })
        {
            return None;
        }
        Some(Self {
            source: original.data().to_string(),
            parts,
        })
    }

    /// Builds a detached editing candidate. Every rendered child must be
    /// accounted for in source order before the caller tries the round trip.
    pub fn annotate(&self, paragraph: &Element, expected: &str) -> Option<Element> {
        if self.source.trim_end() != expected.trim_end() {
            return None;
        }
        let document = paragraph.owner_document()?;
        let candidate: Element = paragraph.clone_node_with_deep(false).ok()?.unchecked_into();
        let children = paragraph.child_nodes();
        let mut next = 0;
        let mut text = String::new();
        let mut offset = 0;

        for part in &self.parts {
            let node: Node = match &part.visible {
                Visible::Text(value) => {
                    if offset == text.len() {
                        let child = children.item(next)?;
                        if child.node_type() != Node::TEXT_NODE {
                            return None;
                        }
                        text = child.node_value()?;
                        offset = 0;
                        next += 1;
                    }
                    text.get(offset..)?.strip_prefix(value)?;
                    offset += value.len();
                    document.create_text_node(value).into()
                }
                Visible::Element {
                    selector,
                    delimiter,
                } => {
                    let child = children.item(next)?;
                    if offset != text.len()
                        || child.node_type() != Node::ELEMENT_NODE
                        || !child.unchecked_ref::<Element>().matches(selector).ok()?
                    {
                        return None;
                    }
                    next += 1;
                    let cloned = child.clone_node_with_deep(true).ok()?;
                    if let Some(delimiter) = delimiter {
                        cloned
                            .unchecked_ref::<Element>()
                            .set_attribute(SOURCE_DELIMITER, delimiter)
                            .ok()?;
                    }
                    cloned
                }
            };

            // Keep canonical markup directly editable even when a sibling
            // token needs protection.
            if let Some(source) = &part.source
                && (node.node_type() != Node::ELEMENT_NODE
                    || inline::to_asciidoc(&inline::from_nodes(std::slice::from_ref(&node)))
                        != *source)
            {
                let span = document.create_element("span").ok()?;
                span.set_attribute("contenteditable", "false").ok()?;
                span.set_attribute(PROTECTED_SOURCE, source).ok()?;
                span.append_child(&node).ok()?;
                candidate.append_child(&span).ok()?;
            } else {
                candidate.append_child(&node).ok()?;
            }
        }

        (next == children.length() && offset == text.len()).then_some(candidate)
    }
}

impl Part {
    fn append(parts: &mut Vec<Self>, inline: &InlineNode<'_>, raw: &str) -> Option<()> {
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
            parts.push(Self::from_inline(inline, raw)?);
        }
        Some(())
    }

    fn element(selector: &'static str) -> Visible {
        Visible::Element {
            selector,
            delimiter: None,
        }
    }

    fn from_inline(inline: &InlineNode<'_>, raw: &str) -> Option<Self> {
        let visible = match inline {
            InlineNode::Text { value, .. } if !value.is_empty() => Visible::Text(value.to_string()),
            InlineNode::CharRef { value, .. } => match value {
                CharRef::Special(value) => Visible::Text(value.to_string()),
                CharRef::Replacement(value) => Visible::Text((*value).to_string()),
                _ => return None,
            },
            InlineNode::Ref(_) => Self::element("a"),
            InlineNode::Image(_) => Self::element("span.image"),
            InlineNode::Footnote(_) => Self::element("sup.footnote, sup.footnoteref"),
            InlineNode::Styled(style) if style.passthrough.is_none() => {
                let (selector, constrained, unconstrained) = match style.variant {
                    StyleVariant::Strong => ("strong", "", "**"),
                    StyleVariant::Emphasis => ("em", "", "__"),
                    StyleVariant::Code => ("code", "", "``"),
                    StyleVariant::Mark => ("mark", "#", "##"),
                    StyleVariant::Unquoted => ("span", "", ""),
                    StyleVariant::Superscript => ("sup", "^", "^"),
                    StyleVariant::Subscript => ("sub", "~", "~"),
                    _ => return None,
                };
                let delimiter = if style.form == SpanForm::Unconstrained {
                    unconstrained
                } else {
                    constrained
                };
                let delimiter = (!delimiter.is_empty()
                    && raw.starts_with(delimiter)
                    && raw.ends_with(delimiter))
                .then_some(delimiter);
                Visible::Element {
                    selector,
                    delimiter,
                }
            }
            InlineNode::LineBreak { .. } if raw == " +" => {
                return Some(Self {
                    visible: Self::element("br"),
                    source: None,
                });
            }
            _ => return None,
        };
        let source = match &visible {
            Visible::Text(text) if text == raw => None,
            _ => Some(raw.to_string()),
        };
        Some(Self { visible, source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_equal_expansions_tied_to_distinct_source_tokens() {
        let source =
            ":team: Shared\n:product: Shared\n\nFor {team} and {product} -- also Shared.\n";
        let document = asciidoc_html5::load(source);
        let paragraphs = from_document(&document, source);
        let paragraph = &paragraphs[&4];
        let protected = paragraph
            .parts
            .iter()
            .filter_map(|part| part.source.as_deref())
            .collect::<Vec<_>>();

        assert_eq!(protected, ["{team}", "{product}", " -- "]);
    }

    #[test]
    fn records_authored_nonbreaking_spaces_and_doubled_delimiters() {
        let source = "Keep **bold**\u{a0}text with ``code``.\n";
        let document = asciidoc_html5::load(source);
        let paragraphs = from_document(&document, source);
        let parts = &paragraphs[&1].parts;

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
    fn leaves_passthrough_without_a_proven_mapping() {
        let source = "Read +++<b>this</b>+++ and continue.\n";
        let document = asciidoc_html5::load(source);

        assert!(from_document(&document, source).is_empty());
    }
}
