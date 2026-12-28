//! Reads a finished page from the browser.

use std::{borrow::Borrow, collections::BTreeMap};

use wasm_bindgen::JsCast;
use web_sys::{Element, Node, Url};

use super::{
    blocks::{File, Run, Shown, blocks},
    matching::Block,
    references::Links,
    tree::{Child, Tag},
};
use crate::{diagram_edit::Projection, project_images};

/// Holds what an equation or a diagram is drawn from, because the drawing
/// itself says nothing.
pub(crate) const SOURCE: &str = "data-compare-source";

/// Marks what the comparison adds to a page. It is no part of the page.
pub(crate) const ADDED: &str = "data-compare";

/// A page's blocks in reading order, and its sections.
pub(crate) struct Page {
    pub blocks: Vec<Found>,
    pub sections: Vec<Section>,
    pub(super) links: Links,
}

pub(crate) struct Found {
    pub element: Element,
    /// The first and the last of the nodes in the element that are the block,
    /// for a text that stands beside other blocks. Else it is all of it.
    pub stretch: Option<(Node, Node)>,
    pub block: Block,
    /// Where each part of the block's text stands on the page. Without the
    /// signs that only keep the cells of a row apart.
    pub text: Vec<Run<Node>>,
    /// The nodes of its pictures, in the order of `block.pictures`.
    pub pictures: Vec<Node>,
    /// The innermost section around it.
    pub section: Option<usize>,
}

impl Borrow<Block> for Found {
    fn borrow(&self) -> &Block {
        &self.block
    }
}

pub(crate) struct Section {
    /// The one around it. It stands earlier in the list.
    pub parent: Option<usize>,
    /// The elements that it consists of, next to each other. A part of a book
    /// has no element around it, so it is all those up to the next part.
    pub elements: Vec<Element>,
    /// Its heading without the number. `None` for the text before the first
    /// heading.
    pub name: Option<String>,
}

/// Notes the source of each equation and each of the page's `diagrams` on it.
/// Call it after the page is filled and before anything on it is drawn.
pub(crate) fn note_sources(content: &Element, diagrams: &[Projection]) {
    let note = |selector: &str| {
        let Ok(found) = content.query_selector_all(selector) else {
            return;
        };
        for index in 0..found.length() {
            if let Some(node) = found.item(index) {
                let source = node.text_content().unwrap_or_default();
                let element: Element = node.unchecked_into();
                let _ = element.set_attribute(SOURCE, source.trim());
            }
        }
    };
    note(".stemblock > .content");
    for diagram in diagrams {
        let line = diagram.range.start;
        note(&format!(
            ".listingblock[data-source-line=\"{line}\"] > .content"
        ));
    }
}

/// Reads a page that is ready to be shown. `pictures` names the content of
/// each project file, and `assets_root` is where the page takes them from.
pub(crate) fn read(
    content: &Element,
    pictures: &BTreeMap<String, Option<String>>,
    assets_root: &str,
) -> Page {
    let mut nodes = Vec::new();
    let page = take_over(content, &mut nodes);
    let base = content.base_uri().ok().flatten().unwrap_or_default();
    let root = Url::new_with_base(assets_root, &base).ok();
    let file = |address: &str| -> File {
        let path = root.as_ref().and_then(|root| {
            let url = Url::new_with_base(address, &base).ok()?;
            let path = url.pathname();
            let path = path.strip_prefix(&root.pathname())?;
            (url.origin() == root.origin()).then_some(())?;
            project_images::file_at("", path)
        });
        let content = path
            .as_ref()
            .and_then(|path| pictures.get(path).cloned().flatten());
        File {
            // The same on both sides of a comparison, which take their files
            // from different places.
            address: path.unwrap_or_else(|| address.to_owned()),
            content,
        }
    };
    let (drafts, parts, links) = blocks(&page, &file);
    let element = |place: usize| nodes[place].clone().unchecked_into::<Element>();
    let sections = parts.into_iter().map(|part| Section {
        parent: part.parent,
        elements: part.elements.into_iter().map(element).collect(),
        name: part.heading.map(|at| drafts[at].name()),
    });
    let sections = sections.collect();
    let node = |place: usize| nodes[place].clone();
    let blocks = drafts.into_iter().map(|draft| Found {
        element: element(draft.element),
        stretch: draft.stretch.map(|(first, last)| (node(first), node(last))),
        text: draft
            .runs
            .into_iter()
            .map(|run| Run {
                range: run.range,
                shown: match run.shown {
                    Shown::Text(at, from) => Shown::Text(node(at), from),
                    Shown::Part(at, part) => Shown::Part(node(at), part),
                    Shown::Whole(first, last) => Shown::Whole(node(first), node(last)),
                },
            })
            .collect(),
        pictures: draft.shown_pictures.into_iter().map(node).collect(),
        section: draft.section,
        block: draft.block,
    });
    Page {
        blocks: blocks.collect(),
        sections,
        links,
    }
}

/// Takes over an element with all that is in it. `nodes` gets the browser's
/// nodes, at the places that the tree knows them by.
fn take_over(element: &Element, nodes: &mut Vec<Node>) -> Tag {
    let place = nodes.len();
    nodes.push(element.clone().into());
    let names = element.get_attribute_names();
    let attributes = names.iter().filter_map(|name| {
        let name = name.as_string()?;
        let value = element.get_attribute(&name)?;
        Some((name, value))
    });
    let attributes = attributes.collect();
    let mut children = Vec::new();
    let mut next = element.first_child();
    while let Some(node) = next {
        next = node.next_sibling();
        match node.node_type() {
            Node::TEXT_NODE | Node::CDATA_SECTION_NODE => {
                let text = node.node_value().unwrap_or_default();
                children.push(Child::Text(nodes.len(), text));
                nodes.push(node);
            }
            Node::ELEMENT_NODE => {
                let child: Element = node.unchecked_into();
                if !child.has_attribute(ADDED) {
                    children.push(Child::Tag(take_over(&child, nodes)));
                }
            }
            _ => {}
        }
    }
    Tag {
        place,
        name: element.local_name(),
        attributes,
        children,
    }
}
