//! Connects links in the preview to the shared link form.

use wasm_bindgen::JsCast;
use web_sys::{Document, Element, Node};

use crate::{link_edit, toc};

const EDIT_LINK: &str = "data-edit-link";

#[derive(Clone)]
pub enum Action {
    EditInline(link_edit::Edit),
    EditSection(toc::Entry),
    AddSection,
}

#[derive(Clone)]
pub struct Control {
    pub action: Action,
    pub label: String,
}

impl Action {
    pub fn target(&self) -> String {
        match self {
            Self::EditInline(edit) => edit.target().to_string(),
            Self::EditSection(entry) => format!("#{}", entry.target()),
            Self::AddSection => String::new(),
        }
    }

    pub fn unique_match(&self, controls: &[Control]) -> Option<usize> {
        let mut matches =
            controls
                .iter()
                .enumerate()
                .filter(|(_, control)| match (self, &control.action) {
                    (Self::EditInline(a), Self::EditInline(b)) => {
                        a.href() == b.href() && a.authored() == b.authored()
                    }
                    (Self::EditSection(a), Self::EditSection(b)) => {
                        a.target() == b.target() && a.title() == b.title()
                    }
                    _ => false,
                });
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

pub fn has_focus(element: &Element) -> bool {
    element.has_attribute(EDIT_LINK)
}

pub fn selected(document: &Document) -> Option<usize> {
    if let Some(index) = document
        .active_element()
        .and_then(|element| link_index(&element))
    {
        return Some(index);
    }
    let selection = document.get_selection().ok()??;
    let start = selection_element(selection.anchor_node()?)?;
    let end = selection_element(selection.focus_node()?)?;
    let index = link_index(&start)?;
    (link_index(&end) == Some(index)).then_some(index)
}

fn selection_element(node: Node) -> Option<Element> {
    if node.node_type() == Node::ELEMENT_NODE {
        Some(node.unchecked_into())
    } else {
        node.parent_element()
    }
}

fn link_index(element: &Element) -> Option<usize> {
    element
        .closest(&format!("a[{EDIT_LINK}]"))
        .ok()??
        .get_attribute(EDIT_LINK)?
        .parse()
        .ok()
}

pub fn mark(content: &Element, entries: &toc::Entries, links: &link_edit::Links) -> Vec<Control> {
    let mut actions = Vec::new();
    let _ = mark_toc(content, entries, &mut actions);

    if let Ok(paragraphs) = content.query_selector_all("div.paragraph[data-source-line]") {
        for node in (0..paragraphs.length()).filter_map(|index| paragraphs.item(index)) {
            let _ = mark_paragraph(node.unchecked_ref(), links, &mut actions);
        }
    }
    actions
}

fn mark_toc(content: &Element, entries: &toc::Entries, actions: &mut Vec<Control>) -> Option<()> {
    let toc = content.query_selector("#toc").ok()??;
    let anchors = toc.query_selector_all("li > a[href^='#']").ok()?;
    for node in (0..anchors.length()).filter_map(|index| anchors.item(index)) {
        let anchor: &Element = node.unchecked_ref();
        if let Some(entry) = anchor
            .get_attribute("href")
            .and_then(|href| entries.get(href.strip_prefix('#')?).cloned())
        {
            let _ = mark_link(anchor, Action::EditSection(entry), actions);
        }
    }

    Some(())
}

fn mark_paragraph(
    paragraph: &Element,
    links: &link_edit::Links,
    actions: &mut Vec<Control>,
) -> Option<()> {
    let line = paragraph.get_attribute("data-source-line")?.parse().ok()?;
    let plans = links.get(&line)?;
    let anchors = paragraph.query_selector_all(":scope > p a[href]").ok()?;
    if anchors.length() as usize != plans.len() {
        return None;
    }
    let anchors: Vec<Element> = (0..anchors.length())
        .map(|index| anchors.item(index).map(JsCast::unchecked_into))
        .collect::<Option<_>>()?;
    if anchors
        .iter()
        .zip(plans)
        .any(|(anchor, plan)| anchor.get_attribute("href").as_deref() != Some(plan.href()))
    {
        return None;
    }
    for (anchor, plan) in anchors.iter().zip(plans) {
        let _ = mark_link(anchor, Action::EditInline(plan.clone()), actions);
    }
    Some(())
}

fn mark_link(anchor: &Element, action: Action, actions: &mut Vec<Control>) -> Option<()> {
    let label = anchor.text_content()?.trim().to_string();
    anchor
        .set_attribute(EDIT_LINK, &actions.len().to_string())
        .ok()?;
    actions.push(Control { action, label });
    Some(())
}
