//! Source-backed plain-text passthrough blocks. Raw markup keeps the renderer's
//! ordinary opaque path.

use crate::i18n::{tr, ui};
use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock},
    content::SubstitutionStep,
    inlines::{InlineNode, RawForm, RawOrigin},
};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use crate::{render::SourceLocations, source::LineRange};

pub(crate) const MARKER: &str = "data-edit-plain-passthrough";

#[derive(Clone, Debug)]
pub(crate) struct PlainBlock {
    range: LineRange,
    body: Range<usize>,
    output: String,
    parts: Vec<Part>,
    expands_attributes: bool,
}

#[derive(Clone, Debug)]
enum Part {
    Text(String),
    Attribute { source: String, value: String },
}

pub(crate) fn build(text: &str) -> Result<String, &'static str> {
    // Asciidoctor PDF prints a passthrough's content verbatim, including
    // any generated HTML entities. Use a raw fence for safe punctuation.
    let style = if text.contains(['<', '>', '&']) {
        ""
    } else {
        "[subs=specialchars]"
    };
    let written = crate::authoring::delimited(style, "++++", text);
    if read(&written, 1).is_some_and(|block| block.output == text) {
        Ok(written)
    } else {
        Err("Enter plain text that appears the same in the canvas and PDF.")
    }
}

/// Only accept text that cannot introduce an HTML tag, comment or entity.
/// The rendered text must also match every mapped text or field below.
fn plain_output(output: &str) -> bool {
    !output.trim().is_empty()
        && output.match_indices(['<', '&']).all(|(index, token)| {
            output[index + 1..].chars().next().is_none_or(|next| {
                next.is_whitespace() || token == "<" && (next.is_ascii_digit() || next == '=')
            })
        })
}

pub(crate) fn read(source: &str, line: usize) -> Option<PlainBlock> {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    from_document(&document, &SourceLocations::new(&document, source), source)
        .into_iter()
        .find(|block| block.range.start == line)
}

pub(crate) fn from_document(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    source: &str,
) -> Vec<PlainBlock> {
    let starts = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect::<Vec<_>>();
    document
        .descendant_blocks()
        .filter_map(|block| {
            let content = match block {
                Block::RawDelimited(raw) if block.raw_context().as_ref() == "pass" => raw.content(),
                Block::Simple(paragraph) if block.declared_style() == Some("pass") => {
                    paragraph.content()
                }
                _ => return None,
            };
            // A custom substitution profile can still project plain text.
            // Validate its actual result, including after every edit.
            let expands_attributes = block
                .substitution_group()
                .steps()
                .contains(&SubstitutionStep::AttributeReferences);
            let range = locations.range(block.span())?;
            let original = content.original();
            let body_line = locations.range(original)?.start;
            let body = *starts.get(body_line.checked_sub(1)?)?;
            let authored = original.data();
            let body = body..body + authored.len();
            if source.get(body.clone())? != authored {
                return None;
            }
            let output = block.rendered_html_content()?;
            if !plain_output(output) {
                return None;
            }

            let mut cursor = 0;
            let mut visible = String::new();
            let mut text = String::new();
            let mut parts = Vec::new();
            for inline in content.inlines() {
                let (value, location) = match inline {
                    InlineNode::Text { value, location } => (value, location),
                    // Raw literal punctuation is split into single-character
                    // nodes in profiles without special-character escaping.
                    InlineNode::Raw {
                        value,
                        location,
                        form: RawForm::AsIs,
                        origin: RawOrigin::Substitution,
                    } if matches!(value.as_ref(), "<" | ">" | "&")
                        && value.as_ref() == location.data() =>
                    {
                        (value, location)
                    }
                    _ => return None,
                };
                if location.byte_offset() != original.byte_offset() + cursor
                    || !authored.get(cursor..)?.starts_with(location.data())
                {
                    return None;
                }
                cursor += location.data().len();
                visible.push_str(value);
                if value.as_ref() == location.data() {
                    text.push_str(value);
                } else if expands_attributes && is_attribute(location.data()) {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                    parts.push(Part::Attribute {
                        source: location.data().into(),
                        value: value.to_string(),
                    });
                } else {
                    return None;
                }
            }
            parts.push(Part::Text(text));
            if cursor != authored.len() || visible != output {
                return None;
            }
            Some(PlainBlock {
                range,
                body,
                output: output.to_owned(),
                parts,
                expands_attributes,
            })
        })
        .collect()
}

fn is_attribute(raw: &str) -> bool {
    raw.strip_prefix('{')
        .and_then(|name| name.strip_suffix('}'))
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-'))
        })
}

pub(crate) fn update(source: &str, line: usize, text: &[String]) -> Result<String, String> {
    let block = read(source, line).ok_or("Choose a plain passthrough block first.")?;
    let mut inputs = text.iter();
    let mut body = String::new();
    for part in &block.parts {
        match part {
            Part::Text(_) => body.push_str(inputs.next().ok_or("The block fields changed.")?),
            Part::Attribute { source, .. } => body.push_str(source),
        }
    }
    if inputs.next().is_some() {
        return Err("The block fields changed.".into());
    }
    let mut edited = source.to_owned();
    edited.replace_range(block.body.clone(), &body);
    let Some(updated) = read(&edited, line) else {
        return Err("Use plain text that appears the same in the canvas and PDF.".into());
    };
    if edited[updated.body.clone()] != body
        || source[..block.body.start] != edited[..updated.body.start]
        || source[block.body.end..] != edited[updated.body.end..]
        || block
            .parts
            .iter()
            .filter_map(attribute_source)
            .ne(updated.parts.iter().filter_map(attribute_source))
    {
        return Err("This change would alter the block delimiters or its document fields.".into());
    }
    Ok(edited)
}

fn attribute_source(part: &Part) -> Option<&str> {
    match part {
        Part::Text(_) => None,
        Part::Attribute { source, .. } => Some(source),
    }
}

pub(crate) fn decorate(content: &Element, blocks: &[PlainBlock]) {
    let Some(document) = content.owner_document() else {
        return;
    };
    let mut parents = vec![content.clone()];
    if let Ok(sections) = content.query_selector_all(
        ".sectionbody, :is(.openblock, .exampleblock, .sidebarblock) > .content",
    ) {
        parents.extend(
            (0..sections.length())
                .filter_map(|index| sections.item(index))
                .map(JsCast::unchecked_into),
        );
    }
    let plain_nodes = parents
        .iter()
        .flat_map(|parent| {
            let nodes = parent.child_nodes();
            (0..nodes.length())
                .filter_map(move |index| nodes.item(index))
                .filter(|node| node.node_type() == Node::TEXT_NODE)
        })
        .collect::<Vec<_>>();
    let display = |text: &str| {
        text.lines()
            .skip_while(|line| line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end_matches('\n')
            .to_owned()
    };
    for block in blocks {
        let expected = display(&block.output);
        let mut candidates = plain_nodes.iter().filter(|node| {
            node.node_value()
                .is_some_and(|value| display(&value) == expected)
                && within_source_neighbors(node, block.range)
        });
        let Some(node) = candidates.next().filter(|_| candidates.next().is_none()) else {
            continue;
        };
        let Some(parent) = node.parent_element() else {
            continue;
        };
        if parent.has_attribute(MARKER) {
            continue;
        }
        let Ok(label) = document.create_element("span") else {
            continue;
        };
        let _ = label.set_attribute(MARKER, &block.range.start.to_string());
        let _ = label.set_attribute("tabindex", "0");
        if parent.insert_before(&label, Some(node)).is_ok() {
            let _ = label.append_child(node);
        }
    }
}

fn within_source_neighbors(node: &Node, range: LineRange) -> bool {
    let line = |node: Node| {
        if node.node_type() == Node::ELEMENT_NODE {
            node.unchecked_ref::<Element>()
                .get_attribute("data-source-line")?
                .parse::<usize>()
                .ok()
        } else {
            None
        }
    };
    let before =
        std::iter::successors(node.previous_sibling(), Node::previous_sibling).find_map(line);
    let after = std::iter::successors(node.next_sibling(), Node::next_sibling).find_map(line);
    before.is_none_or(|line| line < range.start) && after.is_none_or(|line| line > range.end)
}

#[component]
pub(crate) fn PlainPassthroughPanel(
    block: PlainBlock,
    apply: Callback<Vec<String>, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let mode = if block.expands_attributes {
        "Document fields expand in the output."
    } else {
        "Text prints as typed."
    };
    let fields = RwSignal::new(
        block
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text.clone()),
                Part::Attribute { .. } => None,
            })
            .collect::<Vec<_>>(),
    );
    let error = RwSignal::new(None::<String>);
    let mut index = 0;
    let field_count = fields.with_untracked(Vec::len);
    let editors = block.parts.into_iter().map(|part| match part {
        Part::Text(_) => {
            let position = index;
            index += 1;
            let label = if field_count == 1 { "Text".to_owned() } else { format!("Text {}", position + 1) };
            view! {
                <label>{label}
                    <textarea rows="3" prop:value=move || fields.with(|fields| fields[position].clone())
                        on:input=move |event| fields.update(|fields| fields[position] = event_target_value(&event))>
                    </textarea>
                </label>
            }.into_any()
        }
        Part::Attribute {source, value} => {
            let name = source.trim_matches(['{', '}']).to_owned();
            view! { <p>{tr("Document field ")}{name}{tr(" shows ")}{value}</p> }.into_any()
        }
    }).collect_view();
    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel authoring-panel" aria-label=tr("Plain passthrough")
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(fields.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <p>{ui(mode)}</p>
            {editors}
            <div class="authoring-actions">
                <button type="submit" class="button">{tr("Apply changes")}</button>
                <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
            {move || error.get().map(|message| view! { <p role="alert" class="authoring-error">{ui(message)}</p> })}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_plain_text_around_a_resolved_attribute_without_rewriting_the_block() {
        let authored = "= Guide\n:model: CM14\n\n[subs=\"specialchars,attributes\"]\n+++++\n\nUse {model} in the test.\n\n+++++\n\nKeep this.\n";
        let plan = read(authored, 4).expect("a plain-text passthrough");
        assert_eq!(plan.output, "\nUse CM14 in the test.\n");
        assert_eq!(
            update(
                authored,
                4,
                &["\nInspect ".into(), " after calibration.\n".into()]
            )
            .unwrap(),
            authored.replace(
                "Use {model} in the test.",
                "Inspect {model} after calibration."
            )
        );
    }

    #[test]
    fn does_not_convert_opaque_markup_or_nonportable_entities_into_plain_text() {
        assert!(read("++++\n<strong>Raw</strong>\n++++", 1).is_none());
        assert!(read("[subs=replacements]\n++++\nA (C) mark.\n++++", 1).is_none());
        assert!(build("Keep *literal* markers ...").is_ok());
        assert_eq!(build("A < B & C > D").unwrap(), "++++\nA < B & C > D\n++++");
        for opaque in [
            "<em>Text</em>",
            "&#169;",
            "&copy;",
            "<!-- hidden -->",
            "</script>",
        ] {
            assert!(build(opaque).is_err());
        }
        assert!(
            update(
                "++++\nKeep a line.\n++++\n\nNext.\n",
                1,
                &["Break\n++++\nOther".into()]
            )
            .is_err()
        );
    }

    #[test]
    fn edits_styled_paragraphs_and_open_passthroughs_without_replacing_their_profiles() {
        let body = "[pass]\nStart < 3 & finish > 1.\nKeep *literal*.\n\nOutside.\n";
        assert_eq!(
            update(
                body,
                1,
                &["Start < 5 & finish > 1.\nKeep *literal*.".into()]
            )
            .unwrap(),
            body.replace("< 3", "< 5")
        );
        assert!(update(body, 1, &["Visible.\n\nNew paragraph.".into()]).is_err());
        assert!(update(body, 1, &["<strong>Markup.</strong>".into()]).is_err());
        let nested = "****\n[pass,subs=\"attributes,specialchars,quotes\"]\n--\nPrint the number.\n--\n****\n";
        assert_eq!(
            update(nested, 2, &["Print the result.".into()]).unwrap(),
            nested.replace("number", "result")
        );
        assert!(update(nested, 2, &["Print *markup*.".into()]).is_err());
    }
}
