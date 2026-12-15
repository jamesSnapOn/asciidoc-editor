//! Project a visual selection through inline markup before editing the canvas.

use wasm_bindgen::JsCast;
use web_sys::{Document, Element, Node, Range};

use crate::inline;

const BLOCK_CHILDREN: &str =
    "p, div, pre, blockquote, li, ol, ul, dl, dt, dd, table, h1, h2, h3, h4, h5, h6";

pub(crate) fn clear(document: &Document, host: &Element, range: &Range) -> Option<()> {
    apply(document, host, range, Change::Clear)
}

/// Remove a style if it covers the entire selection. Otherwise fill just
/// the gaps. Both passes work on detached nodes so toggling never replaces
/// a link or other inline object with its displayed text.
pub(crate) fn toggle(document: &Document, host: &Element, range: &Range, tag: &str) -> Option<()> {
    apply(document, host, range, Change::Remove(tag))
}

#[derive(Clone, Copy)]
enum Change<'a> {
    Clear,
    Remove(&'a str),
    Add(&'a str),
}

fn apply(document: &Document, host: &Element, range: &Range, change: Change<'_>) -> Option<()> {
    let mut result = project(document, host, range, change)?;
    if let Change::Remove(tag) = change
        && result.as_ref().is_none_or(|(_, projection)| projection.unstyled)
    {
        result = project(document, host, range, Change::Add(tag))?;
    }
    let Some((output, projection)) = result else {
        return None;
    };
    let selection = document.get_selection().ok()??;
    let backward = selection
        .anchor_node()
        .is_some_and(|node| range.end_container().ok().as_ref() == Some(&node))
        && range.end_offset().ok() == Some(selection.anchor_offset());
    let restored = document.create_range().ok()?;

    host.set_text_content(None);
    host.append_child(&output.root).ok()?;
    restored.set_start_after(&projection.start).ok()?;
    restored.set_end_before(&projection.end).ok()?;
    for edge in [&projection.end, &projection.start] {
        edge.parent_node()?.remove_child(edge).ok()?;
    }

    if backward {
        selection
            .set_base_and_extent(
                &restored.end_container().ok()?,
                restored.end_offset().ok()?,
                &restored.start_container().ok()?,
                restored.start_offset().ok()?,
            )
            .ok()?;
    } else {
        selection.remove_all_ranges().ok()?;
        selection.add_range(&restored).ok()?;
    }
    Some(())
}

/// Stage the edit in a detached element so a multi-block action can verify
/// every affected range before changing the canvas or source.
pub(crate) fn replacement(
    document: &Document,
    host: &Element,
    range: &Range,
) -> Option<Option<Element>> {
    let Some((output, _)) = project(document, host, range, Change::Clear)? else {
        return Some(None);
    };
    let clone: Element = host.clone_node().ok()?.unchecked_into();
    clone.append_child(&output.root).ok()?;
    Some(Some(clone))
}

fn project(
    document: &Document,
    host: &Element,
    range: &Range,
    change: Change<'_>,
) -> Option<Option<(Output, Projection)>> {
    let start = range.start_container().ok()?;
    let end = range.end_container().ok()?;
    let start_offset = range.start_offset().ok()?;
    let end_offset = range.end_offset().ok()?;
    if range.collapsed()
        || host.query_selector(BLOCK_CHILDREN).ok()?.is_some()
        || protected_boundary(host, &start)
        || protected_boundary(host, &end)
        || !character_boundary(&start, start_offset)
        || !character_boundary(&end, end_offset)
    {
        return None;
    }

    let start_path = path_from(host, &start)?;
    let end_path = path_from(host, &end)?;
    let source_tree = host.clone_node_with_deep(true).ok()?;
    let start_edge = insert_edge(document, &source_tree, &start_path, start_offset)?;
    // Both endpoints can be in one text node. Resolve them before inserting
    // either boundary, and insert the later edge first so the earlier one
    // still points at the same characters.
    let end_edge = insert_edge(document, &source_tree, &end_path, end_offset)?;
    end_edge.range.insert_node(&end_edge.marker).ok()?;
    start_edge.range.insert_node(&start_edge.marker).ok()?;

    let mut projection = Projection {
        start: start_edge.marker,
        end: end_edge.marker,
        position: Position::Before,
        changed: false,
        unstyled: false,
        target: match change {
            Change::Clear => None,
            Change::Remove(tag) | Change::Add(tag) => Some(document.create_element(tag).ok()?),
        },
        adding: matches!(change, Change::Add(_)),
    };
    let mut output = Output::new(document.create_document_fragment().into());
    projection.children(&source_tree, &mut Vec::new(), &mut output)?;
    if projection.position != Position::After
        || output.root.text_content() != host.text_content()
        || !output.root.contains(Some(&projection.start))
        || !output.root.contains(Some(&projection.end))
    {
        return None;
    }

    if !projection.changed {
        return Some(None);
    }
    Some(Some((output, projection)))
}

fn protected_boundary(host: &Element, node: &Node) -> bool {
    let mut element = if node.node_type() == Node::ELEMENT_NODE {
        Some(node.unchecked_ref::<Element>().clone())
    } else {
        node.parent_element()
    };
    while let Some(current) = element {
        if is_protected(&current) {
            return true;
        }
        if current == *host {
            return false;
        }
        element = current.parent_element();
    }
    true
}

fn is_protected(element: &Element) -> bool {
    element.has_attribute(inline::PROTECTED_SOURCE)
        && !element.has_attribute(inline::EDITABLE_INDEX_TERM)
        || element.has_attribute(inline::PASSTHROUGH_START)
        || element.get_attribute("contenteditable").as_deref() == Some("false")
}

/// A selection may style a complete text field as a unit. The source token
/// remains intact and its displayed value stays tied to the document. The
/// boundary checks above still decline a selection partway through a field.
fn is_text_field(element: &Element) -> bool {
    use crate::inline_authoring::{InlineKind, parse};

    element.first_element_child().is_none()
        && element
            .get_attribute(inline::PROTECTED_SOURCE)
            .is_some_and(|source| {
                crate::prose::authored_characters(&source).is_some()
                    || parse(&source).is_some_and(|field| {
                        matches!(
                            field.kind,
                            InlineKind::AttributeReference | InlineKind::Symbol | InlineKind::LiteralText
                        )
                    })
            })
}

pub(crate) fn includes_text_field(host: &Element, range: &Range) -> bool {
    if range.collapsed() {
        return false;
    }
    let Ok(fields) = host.query_selector_all(&format!("[{}]", inline::PROTECTED_SOURCE)) else {
        return false;
    };
    (0..fields.length()).any(|index| {
        fields.item(index).is_some_and(|node| {
            range.intersects_node(&node).unwrap_or(false)
                && is_text_field(node.unchecked_ref())
        })
    })
}

fn character_boundary(node: &Node, offset: u32) -> bool {
    node.node_type() != Node::TEXT_NODE
        || node.node_value().is_some_and(|text| {
            text.encode_utf16()
                .nth(offset as usize)
                .is_none_or(|unit| !(0xdc00..=0xdfff).contains(&unit))
        })
}

fn path_from(host: &Element, target: &Node) -> Option<Vec<u32>> {
    let mut path = Vec::new();
    let mut node = target.clone();
    let host: &Node = host.as_ref();
    while &node != host {
        let parent = node.parent_node()?;
        let children = parent.child_nodes();
        let index =
            (0..children.length()).find(|&index| children.item(index).as_ref() == Some(&node))?;
        path.push(index);
        node = parent;
    }
    path.reverse();
    Some(path)
}

struct Edge {
    marker: Node,
    range: Range,
}

fn insert_edge(document: &Document, root: &Node, path: &[u32], offset: u32) -> Option<Edge> {
    let node = path
        .iter()
        .try_fold(root.clone(), |node, &index| node.child_nodes().item(index))?;
    let range = document.create_range().ok()?;
    range.set_start(&node, offset).ok()?;
    range.collapse();
    let marker = document.create_text_node("").into();
    Some(Edge { marker, range })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Before,
    Inside,
    After,
}

struct Projection {
    start: Node,
    end: Node,
    position: Position,
    changed: bool,
    unstyled: bool,
    target: Option<Element>,
    adding: bool,
}

impl Projection {
    fn children(
        &mut self,
        parent: &Node,
        marks: &mut Vec<Mark>,
        output: &mut Output,
    ) -> Option<()> {
        let mut next = parent.first_child();
        while let Some(node) = next {
            next = node.next_sibling();
            self.node(&node, marks, output)?;
        }
        Some(())
    }

    fn node(&mut self, node: &Node, marks: &mut Vec<Mark>, output: &mut Output) -> Option<()> {
        if node == &self.start || node == &self.end {
            self.position = if node == &self.start {
                Position::Inside
            } else {
                Position::After
            };
            return output.append(node, &[]);
        }
        if node.node_type() == Node::TEXT_NODE
            && node.node_value().is_some_and(|text| text.is_empty())
        {
            // Inserting an edge at the end of a text node leaves a zero-length
            // sibling. It cannot carry a retained formatting span.
            return Some(());
        }
        let crosses_edge = node.contains(Some(&self.start)) || node.contains(Some(&self.end));
        if self.position != Position::Inside && !crosses_edge {
            return output.append(&node.clone_node_with_deep(true).ok()?, marks);
        }
        let element =
            (node.node_type() == Node::ELEMENT_NODE).then(|| node.unchecked_ref::<Element>());
        if element.is_some_and(is_protected) && crosses_edge {
            return None;
        }
        if !node.has_child_nodes() || element.is_some_and(is_protected) {
            if let Some(target) = &self.target {
                let cloned = node.clone_node_with_deep(true).ok()?;
                if node.node_type() != Node::TEXT_NODE && !element.is_some_and(is_text_field) {
                    return output.append(&cloned, marks);
                }
                self.unstyled |= marks.is_empty();
                if self.adding {
                    if !marks.is_empty() {
                        return output.append(&cloned, marks);
                    }
                    self.changed = true;
                    return output.append(&cloned, &[Mark { element: target.clone(), split: false }]);
                }
            }
            self.changed |= self.position == Position::Inside && !marks.is_empty();
            return output.append(&node.clone_node_with_deep(true).ok()?, &[]);
        }
        if let Some(element) = element.filter(|element| {
            is_mark(element)
                && self.target.as_ref().is_none_or(|target| same_mark(target, element))
        }) {
            marks.push(Mark {
                element: element.clone(),
                split: crosses_edge,
            });
            self.children(node, marks, output)?;
            marks.pop();
        } else {
            // Keep each anchor or semantic span whole. When a formatting
            // wrapper straddles it, apply the retained pieces inside the
            // wrapper so neither its destination nor its identity is split.
            let shell = node.clone_node().ok()?;
            let mut inside = Output::new(shell);
            self.children(node, marks, &mut inside)?;
            output.append(&inside.root, &[])?;
        }
        Some(())
    }
}

struct Mark {
    element: Element,
    split: bool,
}

fn same_mark(target: &Element, element: &Element) -> bool {
    // Browser formatting and an imported AsciiDoc span can supply different
    // tags for the same selected mark.
    let tag = element.tag_name();
    match target.tag_name().as_str() {
        "STRONG" => matches!(tag.as_str(), "STRONG" | "B"),
        "EM" => matches!(tag.as_str(), "EM" | "I"),
        "U" => tag == "U" || (tag == "SPAN" && element.class_name() == "underline"),
        "S" => matches!(tag.as_str(), "S" | "STRIKE")
            || (tag == "SPAN" && element.class_name() == "line-through"),
        other => other == tag.as_str(),
    }
}

fn is_mark(element: &Element) -> bool {
    let style = matches!(
        element.tag_name().as_str(),
        "B" | "STRONG" | "I" | "EM" | "CODE" | "SUP" | "SUB" | "MARK" | "U" | "S" | "STRIKE"
    ) || element.has_attribute(inline::SOURCE_DELIMITER)
        || (element.tag_name() == "SPAN"
            && matches!(element.class_name().as_str(), "underline" | "line-through"));
    // A named inline target must retain its identity even when its visual
    // presentation is attached directly to the target.
    style && !element.has_attribute("id")
}

impl Mark {
    fn copy(&self) -> Option<Node> {
        let node = self.element.clone_node().ok()?;
        let delimiter = match self.element.tag_name().as_str() {
            "B" | "STRONG" => "**",
            "I" | "EM" => "__",
            "CODE" => "``",
            "MARK" => "##",
            _ => "",
        };
        // A split fragment can abut a word or retain edge whitespace.
        // Its original constrained pair would then become literal text.
        if self.split && !delimiter.is_empty() {
            node.unchecked_ref::<Element>()
                .set_attribute(inline::SOURCE_DELIMITER, delimiter)
                .ok()?;
        }
        Some(node)
    }
}

struct Output {
    root: Node,
    open: Vec<(Element, Node)>,
}

impl Output {
    fn new(root: Node) -> Self {
        Self {
            root,
            open: Vec::new(),
        }
    }

    fn append(&mut self, node: &Node, marks: &[Mark]) -> Option<()> {
        let shared = self
            .open
            .iter()
            .zip(marks)
            .take_while(|((open, _), mark)| *open == mark.element)
            .count();
        self.open.truncate(shared);
        for mark in &marks[shared..] {
            let wrapper = mark.copy()?;
            self.parent().append_child(&wrapper).ok()?;
            self.open.push((mark.element.clone(), wrapper));
        }
        self.parent().append_child(node).ok()?;
        Some(())
    }

    fn parent(&self) -> &Node {
        self.open.last().map_or(&self.root, |(_, node)| node)
    }
}
