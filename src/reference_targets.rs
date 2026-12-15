//! Addressable AsciiDoc elements shown by the local Link form.

use std::collections::{HashMap, HashSet};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock, MediaType, SimpleBlockStyle},
    document::RefType,
    inlines::InlineNode,
    warnings::WarningType,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlTemplateElement};

use crate::{inline, inline_authoring::InlineKind, render::SourceLocations};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Heading,
    Figure,
    Table,
    Listing,
    Bookmark,
    Block,
}

impl Kind {
    pub(crate) const ALL: [Self; 6] = [
        Self::Heading,
        Self::Figure,
        Self::Table,
        Self::Listing,
        Self::Bookmark,
        Self::Block,
    ];

    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Heading => "Headings",
            Self::Figure => "Figures",
            Self::Table => "Tables",
            Self::Listing => "Listings and literal blocks",
            Self::Bookmark => "Bookmarks",
            Self::Block => "Other named blocks",
        }
    }
}

pub(crate) struct Destination {
    pub(crate) address: String,
    pub(crate) label: String,
    pub(crate) kind: Kind,
}

struct NativeTarget {
    kind: Kind,
    physical_line: Option<usize>,
    reference_text: Option<String>,
    bookmark_source: Option<String>,
}

#[derive(Default)]
pub(crate) struct NativeTargets(HashMap<String, NativeTarget>);

impl NativeTargets {
    pub(crate) fn from_document<'src>(
        document: &'src Document<'src>,
        locations: &SourceLocations<'src>,
    ) -> Self {
        let catalog = document.catalog();
        let mut targets = HashMap::new();
        for (id, reference) in catalog.entries() {
            if reference.ref_type == RefType::Section {
                targets.insert(
                    id.to_owned(),
                    NativeTarget {
                        kind: Kind::Heading,
                        physical_line: None,
                        reference_text: None,
                        bookmark_source: None,
                    },
                );
            }
        }
        for block in document.descendant_blocks() {
            if let Some(kind) = block_kind(block)
                && let Some(id) = block.attrlist().and_then(|attributes| attributes.id())
                && let Some(reference) = catalog.get_ref(id)
            {
                targets
                    .entry(id.to_owned())
                    .or_insert_with(|| NativeTarget {
                        kind,
                        physical_line: locations.line(block.span().line()),
                        reference_text: reference.reftext.clone(),
                        bookmark_source: None,
                    });
            }
            if matches!(block, Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph)
                && let Some(nodes) = block.inlines()
            {
                find_bookmarks(nodes, document, locations, &mut targets);
            }
        }
        for warning in document.warnings() {
            if let WarningType::DuplicateId(id) = &warning.warning {
                targets.remove(id.as_str());
            }
        }
        Self(targets)
    }

    pub(crate) fn shown_in(&self, content: &Element) -> Vec<Destination> {
        let Ok(items) = content.query_selector_all("[id]") else {
            return Vec::new();
        };
        let elements = (0..items.length())
            .filter_map(|index| items.item(index))
            .map(|item| item.unchecked_into::<Element>())
            .collect::<Vec<_>>();
        let mut seen = HashSet::new();
        let mut repeated = HashSet::new();
        for element in &elements {
            let id = element.id();
            if self.0.contains_key(&id) && !seen.insert(id.clone()) {
                repeated.insert(id);
            }
        }
        elements
            .into_iter()
            .filter_map(|element| {
                let id = element.id();
                let target = self.0.get(&id)?;
                if repeated.contains(&id)
                    || InlineKind::CrossReference.build(&id, "", "").is_err()
                    || !target.matches(&element)
                {
                    return None;
                }
                target.label(&element, &id).map(|label| Destination {
                    address: format!("#{id}"),
                    label,
                    kind: target.kind,
                })
            })
            .collect()
    }
}

fn block_kind(block: &Block<'_>) -> Option<Kind> {
    match block {
        Block::Media(media) if media.type_() == MediaType::Image => Some(Kind::Figure),
        Block::Table(_) => Some(Kind::Table),
        Block::RawDelimited(_) if matches!(block.raw_context().as_ref(), "listing" | "literal") => {
            Some(Kind::Listing)
        }
        Block::Simple(simple) => match simple.style() {
            SimpleBlockStyle::Listing | SimpleBlockStyle::Source | SimpleBlockStyle::Literal => {
                Some(Kind::Listing)
            }
            SimpleBlockStyle::Paragraph => Some(Kind::Block),
        },
        Block::Media(_)
        | Block::List(_)
        | Block::CompoundDelimited(_)
        | Block::Admonition(_)
        | Block::Quote(_) => Some(Kind::Block),
        _ => None,
    }
}

fn find_bookmarks(
    nodes: &[InlineNode<'_>],
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    targets: &mut HashMap<String, NativeTarget>,
) {
    for node in nodes {
        match node {
            InlineNode::Anchor(anchor) if !anchor.is_bibliography => {
                let span = anchor.span();
                if locations.parsed_span_start(span).is_none() {
                    continue;
                }
                if let Some(reference) = document.catalog().get_ref(&anchor.id) {
                    targets
                        .entry(anchor.id.to_string())
                        .or_insert_with(|| NativeTarget {
                            kind: Kind::Bookmark,
                            physical_line: None,
                            reference_text: reference.reftext.clone(),
                            bookmark_source: Some(span.data().to_owned()),
                        });
                }
            }
            InlineNode::Styled(styled) if styled.passthrough.is_none() => {
                find_bookmarks(&styled.children, document, locations, targets);
            }
            _ => {}
        }
    }
}

impl NativeTarget {
    fn matches(&self, element: &Element) -> bool {
        let selector = match self.kind {
            Kind::Heading => "h1, h2, h3, h4, h5, h6",
            Kind::Figure => "div.imageblock",
            Kind::Table => "table.tableblock",
            Kind::Listing => "div.listingblock, div.literalblock",
            Kind::Bookmark => "a[id]",
            Kind::Block => "div",
        };
        element.matches(selector).unwrap_or(false)
            && self.physical_line.is_none_or(|line| {
                element
                    .get_attribute("data-source-line")
                    .and_then(|line| line.parse().ok())
                    == Some(line)
            })
            && self.bookmark_source.as_ref().is_none_or(|source| {
                element.parent_element().is_some_and(|wrapper| {
                    wrapper.child_element_count() == 1
                        && wrapper.get_attribute(inline::PROTECTED_SOURCE).as_deref()
                            == Some(source.as_str())
                })
            })
    }

    fn label(&self, element: &Element, id: &str) -> Option<String> {
        if self.kind == Kind::Heading {
            return element.text_content().and_then(|title| label(&title));
        }
        let caption = match self.kind {
            Kind::Table => ":scope > caption",
            _ => ":scope > .title",
        };
        text_of(element.query_selector(caption).ok().flatten())
            .or_else(|| {
                self.reference_text
                    .as_deref()
                    .and_then(|text| reference_label(element, text))
            })
            .or_else(|| match self.kind {
                Kind::Figure => element
                    .query_selector("img[alt]")
                    .ok()
                    .flatten()?
                    .get_attribute("alt")
                    .and_then(|text| label(&text)),
                Kind::Bookmark => text_of(element.closest("p").ok().flatten()).map(short_label),
                Kind::Block => text_of(element.query_selector("p").ok().flatten()).map(short_label),
                _ => None,
            })
            .or_else(|| label(&id.replace(['-', '_'], " ")))
    }
}

fn text_of(element: Option<Element>) -> Option<String> {
    label(&element?.text_content()?)
}

fn reference_label(element: &Element, html: &str) -> Option<String> {
    let template: HtmlTemplateElement = element
        .owner_document()?
        .create_element("template")
        .ok()?
        .unchecked_into();
    template.set_inner_html(html);
    label(&template.content().text_content()?)
}

fn label(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

fn short_label(text: String) -> String {
    let mut characters = text.chars();
    let prefix = characters.by_ref().take(80).collect::<String>();
    if characters.next().is_some() {
        format!("{}…", prefix.trim_end())
    } else {
        prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_native_referenceable_blocks_and_excludes_authored_html() {
        let source = "= Service manual\n\n[#figure]\n.Gauge position\nimage::gauge.png[Dial]\n\n[#table]\n.Measurements\n|===\n|Valve |Range\n|===\n\n[#listing]\n.Program\n----\nrecord open\n----\n\nCheck [[bookmark,The service door]]the door.\n\n++++\n<div class=\"imageblock\" id=\"impostor\">Fake</div>\n++++\n\n== Inspection\n\nContinue.\n";
        let (document, _) =
            crate::section_styles::load_with_options(source, crate::render::preview_options());
        let locations = SourceLocations::new(&document, source);
        let targets = NativeTargets::from_document(&document, &locations).0;
        for (id, kind) in [
            ("figure", Kind::Figure),
            ("table", Kind::Table),
            ("listing", Kind::Listing),
            ("bookmark", Kind::Bookmark),
            ("_inspection", Kind::Heading),
        ] {
            assert!(
                targets.get(id).is_some_and(|target| target.kind == kind),
                "{id}"
            );
        }
        assert_eq!(
            targets["bookmark"].bookmark_source.as_deref(),
            Some("[[bookmark,The service door]]")
        );
        assert!(!targets.contains_key("impostor"));
    }
}
