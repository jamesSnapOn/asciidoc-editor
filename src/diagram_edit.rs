//! Visual diagram editing for supported local publishing engines.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock},
};
use wasm_bindgen_futures::spawn_local;
use web_sys::Element;

use crate::{
    block_properties,
    render::{SourceLocations, preview_options},
    source::{self, LineRange},
};

pub(crate) const UNMAPPED: &str = "This diagram does not map to editable document content.";
const OUTSIDE_FORM: &str = "This diagram uses features outside the visual diagram form.";

#[path = "diagram_model.rs"]
mod model;
pub(crate) use model::*;

struct AuthoredBlock {
    range: LineRange,
    style: String,
    body: LineRange,
    title: String,
    graphviz_defaults: bool,
}

const DIAGRAM_STYLES: &[&str] = &[
    "actdiag",
    "blockdiag",
    "bpmn",
    "bytefield",
    "ditaa",
    "erd",
    "graphviz",
    "mermaid",
    "meme",
    "msc",
    "nomnoml",
    "nwdiag",
    "packetdiag",
    "pikchr",
    "pintora",
    "plantuml",
    "rackdiag",
    "shaape",
    "seqdiag",
    "structurizr",
    "svgbob",
    "syntrax",
    "umlet",
    "vega",
    "vegalite",
    "wavedrom",
];

fn authored(source: &str) -> Vec<AuthoredBlock> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let locations = SourceLocations::new(&document, source);
    authored_blocks(&document, &locations)
}

/// The kind of diagram that is drawn from a block.
pub(crate) fn diagram_style(block: &Block<'_>) -> Option<&'static str> {
    let style = block.declared_style()?;
    DIAGRAM_STYLES.iter().copied().find(|known| *known == style)
}

fn authored_blocks(document: &Document<'_>, locations: &SourceLocations<'_>) -> Vec<AuthoredBlock> {
    document
        .descendant_blocks()
        .filter_map(|block| {
            let Block::RawDelimited(raw) = block else {
                return None;
            };
            let style = block.declared_style()?;
            if !DIAGRAM_STYLES.contains(&style) {
                return None;
            }
            let range = locations.range(block.span())?;
            let body = locations.range(raw.content().original())?;
            let title = block
                .title_source()
                .map(|title| title.data().to_owned())
                .unwrap_or_default();
            let graphviz_defaults = block.attrlist().is_none_or(|attributes| {
                ["layout", "subs", "dot", "graphvizdot"]
                    .iter()
                    .all(|name| attributes.named_attribute(name).is_none())
            });
            Some(AuthoredBlock {
                range,
                style: style.to_owned(),
                body,
                title,
                graphviz_defaults,
            })
        })
        .collect()
}

pub(crate) struct Projection {
    pub(crate) range: LineRange,
    pub(crate) style: String,
    pub(crate) diagram: Option<Diagram>,
}

pub(crate) fn projections(source: &str) -> Vec<Projection> {
    project(authored(source), source)
}

pub(crate) fn from_document(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    source: &str,
) -> Vec<Projection> {
    project(authored_blocks(document, locations), source)
}

fn project(blocks: Vec<AuthoredBlock>, source: &str) -> Vec<Projection> {
    let graphviz_defaults = !source.lines().any(|line| {
        [
            ":graphviz-layout:",
            ":graphviz-dot:",
            ":graphviz-graphvizdot:",
        ]
        .iter()
        .any(|attribute| line.starts_with(attribute))
    });
    blocks
        .into_iter()
        .map(|block| {
            let script = source::text_of(source, block.body);
            let diagram = match block.style.as_str() {
                "plantuml" => Diagram::parse_sequence(&script, block.title),
                "graphviz" if graphviz_defaults && block.graphviz_defaults => {
                    Diagram::parse_graph(&script, block.title)
                }
                _ => None,
            };
            Projection {
                range: block.range,
                style: block.style,
                diagram,
            }
        })
        .collect()
}

pub(crate) const DIAGRAM: &str = "data-edit-diagram";
pub(crate) const EDITABLE: &str = "data-edit-diagram-settings";

pub(crate) fn decorate(
    content: &Element,
    blocks: Vec<Projection>,
    sequence: bool,
    graphviz: bool,
    rich: bool,
) {
    let Some(document) = content.owner_document() else {
        return;
    };
    let mut pending = Vec::new();
    for projection in blocks {
        let line = projection.range.start;
        let Ok(Some(block)) =
            content.query_selector(&format!(".listingblock[data-source-line=\"{line}\"]"))
        else {
            continue;
        };
        let Ok(Some(body)) = block.query_selector(":scope > .content") else {
            continue;
        };
        let _ = block.class_list().remove_1("listingblock");
        let _ = block.class_list().add_1("imageblock");
        if rich {
            let _ = block.set_attribute(DIAGRAM, "");
            let _ = block.set_attribute("data-edit-line", &line.to_string());
            let _ = block.set_attribute("data-edit-end", &projection.range.end.to_string());
            let _ = block.set_attribute("tabindex", "0");
            let _ = block.set_attribute("aria-label", "Diagram");
        }
        let Some(diagram) = projection.diagram else {
            body.set_text_content(Some(&format!(
                "{} diagram. See publishing preview for the rendered diagram.",
                projection.style
            )));
            continue;
        };
        let (configured, name, missing) = match diagram.kind {
            Kind::PlantUml => (
                sequence,
                "Sequence diagram",
                "Sequence diagram preview requires a PlantUML publishing profile.",
            ),
            Kind::Graphviz => (
                graphviz,
                "Directed diagram",
                "Directed diagram preview requires Graphviz in the publishing profile.",
            ),
        };
        if !configured {
            body.set_text_content(Some(missing));
            continue;
        }
        if rich {
            let _ = block.set_attribute(EDITABLE, diagram.kind.style());
        }
        let Ok(script) = diagram.script() else {
            continue;
        };
        let Ok(image) = document.create_element("img") else {
            continue;
        };
        let alt = if diagram.title.is_empty() {
            name
        } else {
            &diagram.title
        };
        let _ = image.set_attribute("alt", alt);
        body.set_text_content(Some("Rendering diagram…"));
        pending.push((body, image, diagram.kind, script));
    }
    if pending.is_empty() {
        return;
    }
    spawn_local(async move {
        for (body, image, kind, script) in pending {
            if !body.is_connected() {
                continue;
            }
            match crate::pdf_preview::render_diagram(kind, &script).await {
                Ok(url) => {
                    let _ = image.set_attribute("src", &url);
                    body.set_text_content(None);
                    let _ = body.append_child(&image);
                }
                Err(error) => body.set_text_content(Some(&error)),
            }
        }
    });
}

pub(crate) fn read(source: &str, line: usize) -> Result<Diagram, String> {
    let mut matched = projections(source)
        .into_iter()
        .filter(|block| block.range.start == line);
    let block = matched.next().ok_or(UNMAPPED)?;
    if matched.next().is_some() {
        return Err(UNMAPPED.to_string());
    }
    block.diagram.ok_or_else(|| OUTSIDE_FORM.into())
}

pub(crate) fn insert(
    source: &str,
    after: Option<usize>,
    diagram: &Diagram,
) -> Result<(String, usize), String> {
    let script = diagram.script()?;
    let mut markup = String::new();
    let title = diagram.title.trim();
    if !title.is_empty() {
        markup.push('.');
        markup.push_str(title);
        markup.push('\n');
    }
    let style = diagram.kind.style();
    markup.push_str(&format!("[{style},format=svg]\n----\n{script}\n----"));
    let at = after.unwrap_or_else(|| source.lines().count());
    let (updated, line) = insert_markup(source, at, &markup)?;
    read(&updated, line)?;
    Ok((updated, line))
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    diagram: &Diagram,
) -> Result<(String, usize), String> {
    let previous = read(source, line)?;
    if previous.kind != diagram.kind {
        return Err(OUTSIDE_FORM.into());
    }
    let mut updated = source.to_owned();
    let mut focus = line;
    let title = diagram.title.trim();
    if title != previous.title {
        let mut layout = block_properties::read(source, line)?;
        layout.title = title.into();
        let edit = block_properties::apply(source, line, &layout)?;
        updated = edit.source;
        focus = edit.focus_line.ok_or(UNMAPPED)?;
    }
    let script = diagram.script()?;
    if script != previous.script()? {
        let body = authored(&updated)
            .into_iter()
            .find(|candidate| {
                candidate.range.start == focus && candidate.style == diagram.kind.style()
            })
            .ok_or(UNMAPPED)?
            .body;
        let before = physical_line(&updated, body.start).ok_or(UNMAPPED)?;
        let after = physical_line(&updated, body.end).ok_or(UNMAPPED)?;
        let last = &updated[after.clone()];
        let eol = if last.ends_with("\r\n") { "\r\n" } else { "\n" };
        updated.replace_range(
            before.start..after.end,
            &format!("{}{eol}", script.replace('\n', eol)),
        );
    }
    read(&updated, focus)?;
    Ok((updated, focus))
}

fn physical_line(source: &str, line: usize) -> Option<Range<usize>> {
    source
        .split_inclusive('\n')
        .scan(0, |offset, text| {
            let start = *offset;
            *offset += text.len();
            Some(start..*offset)
        })
        .nth(line.checked_sub(1)?)
}

fn insert_markup(source: &str, after: usize, markup: &str) -> Result<(String, usize), String> {
    let at = if after == 0 {
        0
    } else {
        physical_line(source, after).ok_or(UNMAPPED)?.end
    };
    let (before, remaining) = source.split_at(at);
    let eol = before
        .match_indices('\n')
        .next_back()
        .or_else(|| source.match_indices('\n').next())
        .filter(|(index, _)| source.as_bytes().get(index.wrapping_sub(1)) == Some(&b'\r'))
        .map_or("\n", |_| "\r\n");
    let mut updated = before.to_owned();
    if before
        .lines()
        .last()
        .is_some_and(|line| !line.trim().is_empty())
    {
        if !before.ends_with('\n') {
            updated.push_str(eol);
        }
        updated.push_str(eol);
    }
    let line = updated.bytes().filter(|byte| *byte == b'\n').count() + 1;
    updated.push_str(&markup.replace('\n', eol));
    if !remaining.is_empty() || source.ends_with('\n') {
        updated.push_str(eol);
        if remaining
            .lines()
            .next()
            .is_some_and(|line| !line.trim().is_empty())
        {
            updated.push_str(eol);
        }
    }
    updated.push_str(remaining);
    Ok((updated, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_participant_kinds_round_trip_without_changing_messages() {
        for &(name, _) in ParticipantKind::OPTIONS {
            let mut diagram = example();
            diagram.members[0].participant = ParticipantKind::from_value(name).unwrap();
            let script = diagram.script().unwrap();
            assert!(script.lines().nth(1).unwrap().starts_with(name));
            assert_eq!(
                Diagram::parse_sequence(&script, diagram.title.clone()),
                Some(diagram)
            );
        }
    }

    #[test]
    fn round_trips_nested_graph_groups_and_rejects_cycles() {
        let mut graph = Diagram {
            kind: Kind::Graphviz,
            members: vec![Member {
                name: "Intake".into(),
                group: Some(0),
                ..Member::default()
            }],
            groups: vec![
                Group {
                    name: "Inspection".into(),
                    parent: Some(1),
                },
                Group {
                    name: "Operations".into(),
                    parent: None,
                },
            ],
            connections: Vec::new(),
            ..Diagram::default()
        };
        let source = graph.script().unwrap();
        assert!(source.contains("  subgraph cluster_2 {\n    label=\"Operations\";\n    subgraph cluster_1 {\n      label=\"Inspection\";\n      n1;\n    }\n  }"));
        assert_eq!(
            Diagram::parse_graph(&source, String::new()),
            Some(graph.clone())
        );
        assert!(!graph.valid_group_parent(1, Some(0)));
        graph.groups[1].parent = Some(0);
        assert!(graph.script().is_err());
        graph.groups[1].parent = None;
        graph.remove_group(0);
        assert_eq!(graph.members[0].group, Some(0));
        assert_eq!(graph.groups[0].name, "Operations");
        assert!(graph.script().is_ok());
    }

    fn member(name: &str) -> Member {
        Member {
            name: name.into(),
            ..Member::default()
        }
    }

    fn example() -> Diagram {
        Diagram {
            kind: Kind::PlantUml,
            title: "Shift review".into(),
            direction: Direction::default(),
            members: vec![member("Writer"), member("Reviewer")],
            groups: Vec::new(),
            connections: vec![Connection {
                text: "Review instructions".into(),
                ..Connection::default()
            }],
        }
    }

    #[test]
    fn inserts_and_edits_without_overwriting_other_source() {
        let source = "= Manual\r\n\r\nFirst paragraph.\r\n\r\nLast paragraph.\r\n";
        let diagram = example();
        let (inserted, line) = insert(source, Some(3), &diagram).unwrap();
        assert_eq!(read(&inserted, line), Ok(diagram.clone()));
        assert!(inserted.starts_with("= Manual\r\n\r\nFirst paragraph.\r\n\r\n.Shift review\r\n"));
        assert!(inserted.ends_with("----\r\n\r\nLast paragraph.\r\n"));
        let mut changed = diagram;
        changed.connections[0].text = "Send updated instructions".into();
        changed.connections[0].reply = true;
        let (edited, at) = apply(&inserted, line, &changed).unwrap();
        assert_eq!(read(&edited, at), Ok(changed));
        assert_eq!(
            edited,
            inserted.replace(
                "p1 -> p2 : Review instructions",
                "p1 --> p2 : Send updated instructions"
            )
        );
    }

    #[test]
    fn preserves_opaque_uml_in_the_document() {
        let input = ".Architecture\n[plantuml,architecture,svg]\n----\n@startuml\nclass Writer\n@enduml\n----\n";
        let diagrams = projections(input);
        assert_eq!(diagrams.len(), 1);
        assert!(diagrams[0].diagram.is_none());
        assert!(apply(input, 1, &example()).is_err());
    }

    #[test]
    fn rejects_markup_and_preprocessor_input_in_labels() {
        for text in [
            "review\n!include somewhere",
            "<img:other-file>",
            "[[link]]",
            "Writer\" as elsewhere",
        ] {
            let mut diagram = example();
            diagram.members[0].name = text.into();
            assert!(diagram.script().is_err(), "{text}");
        }
    }

    #[test]
    fn directed_graph_round_trips_quoted_labels_empty_arrows_and_exact_neighbors() {
        let source = "= Manual\r\n\r\nFirst paragraph.  \r\n\r\nLast paragraph.\r\n";
        let graph = Diagram {
            kind: Kind::Graphviz,
            title: "Work flow".into(),
            direction: Direction::default(),
            members: vec![member("Writer"), member("Review \"drafts\" at A\\B")],
            groups: Vec::new(),
            connections: vec![Connection::default()],
        };
        let (inserted, line) = insert(source, Some(3), &graph).unwrap();
        assert_eq!(read(&inserted, line), Ok(graph.clone()));
        assert!(inserted.contains("  n2 [label=\"Review \\\"drafts\\\" at A\\\\B\"];\r\n"));
        assert!(inserted.contains("  n1 -> n2;\r\n"));
        let mut changed = graph;
        changed.connections[0].text = "Review design".into();
        let (edited, at) = apply(&inserted, line, &changed).unwrap();
        assert_eq!(read(&edited, at), Ok(changed.clone()));
        assert_eq!(
            edited,
            inserted.replace("n1 -> n2;", "n1 -> n2 [label=\"Review design\"];")
        );
        let external = edited.replace("label=\"Writer\"", "image=\"logo.svg\"");
        assert!(read(&external, line).is_err());
        assert!(apply(&external, line, &changed).is_err());
        let external_layout = edited.replace("format=svg", "format=svg,layout=neato");
        assert!(read(&external_layout, line).is_err());
    }

    #[test]
    fn groups_nodes_without_changing_other_diagram_settings() {
        let mut graph = Diagram {
            kind: Kind::Graphviz,
            members: vec![member("Draft"), member("Review"), member("Archive")],
            groups: vec![
                Group {
                    name: "Review \"process\"".into(),
                    parent: None,
                },
                Group::default(),
            ],
            ..Diagram::default()
        };
        graph.members[0].group = Some(0);
        graph.members[1].group = Some(0);
        graph.members[2].group = Some(1);
        let script = graph.script().unwrap();
        assert!(script.contains(
            "  subgraph cluster_1 {\n    label=\"Review \\\"process\\\"\";\n    n1;\n    n2;\n  }"
        ));
        assert!(script.contains("  subgraph cluster_2 {\n    n3;\n  }"));
        assert_eq!(
            Diagram::parse_graph(&script, String::new()),
            Some(graph.clone())
        );
        assert!(
            Diagram::parse_graph(&script.replace("    n2;\n", "    n3;\n"), String::new())
                .is_none()
        );
        graph.remove_group(0);
        assert_eq!(graph.members[0].group, None);
        assert_eq!(graph.members[1].group, None);
        assert_eq!(graph.members[2].group, Some(0));
        assert_eq!(graph.connections, [Connection::default()]);
    }

    #[test]
    fn record_fields_are_visual_text_and_only_the_layout_adds_structure() {
        let script =
            "digraph {\n  n1 [label=\"Gauge\"];\n  n2 [label=\"Inspect\"];\n  n1 -> n2;\n}";
        let mut graph = Diagram::parse_graph(script, String::new()).unwrap();
        graph.members[0].record.fields = vec!["Use | or >".into(), "Read {\"scale\"}".into()];
        for shape in ["record", "Mrecord"] {
            graph.members[0].shape = Shape::from_value(shape).unwrap();
            for (layout, ..) in crate::diagram_node::RecordLayout::OPTIONS {
                graph.members[0].record.layout = layout;
                let source = graph.script().unwrap();
                assert!(source.contains(r#"Use \| or \>|Read \{\"scale\"\}"#));
                assert_eq!(
                    Diagram::parse_graph(&source, String::new()).as_ref(),
                    Some(&graph)
                );
            }
        }
        graph.members[0].record.fields.push(String::new());
        assert!(graph.script().is_err());
        for label in [
            "Gauge||Read",
            "<port>Gauge|<port>Read",
            "Gauge|{Read",
            "Gauge|{A|{B|C}}extra",
        ] {
            let unsupported = script.replace("\"Gauge\"", &format!("\"{label}\", shape=record"));
            assert!(Diagram::parse_graph(&unsupported, String::new()).is_none());
        }
    }

    #[test]
    fn nested_record_fields_keep_named_arrows_when_edited_or_reordered() {
        let raw = "digraph {\n  n1 [label=\"Gauge|{Dial|{<pressure> Pressure|<units> Units}}\", shape=record];\n  n2 [label=\"{<start>Review|Check}\", shape=Mrecord];\n  n1:pressure -> n2:start [label=\"Inspect\"];\n}";
        let mut graph = Diagram::parse_graph(raw, String::new()).unwrap();
        assert_eq!(graph.script().unwrap(), raw);
        assert_eq!(graph.connections[0].from_field, Some(2));
        assert_eq!(graph.connections[0].to_field, Some(0));
        graph.move_field(0, 2, None);
        assert_eq!(graph.script().unwrap(), raw);
        graph.move_field(0, 2, Some(3));
        assert_eq!(graph.connections[0].from_field, Some(3));
        graph.members[0].record.ports.get_mut(&3).unwrap().name = "reading".into();
        assert_eq!(
            graph.script().unwrap(),
            raw.replace(
                "<pressure> Pressure|<units> Units",
                "<units> Units|<reading> Pressure"
            )
            .replace("n1:pressure", "n1:reading")
        );
        graph.set_endpoint_field(0, true, Some(1));
        graph.set_endpoint_field(0, false, None);
        graph.move_field(0, 3, None);
        let modified = graph.script().unwrap();
        assert!(modified.contains("n1:field2 -> n2 [label="));
        assert!(modified.contains("Gauge|{<field2> Dial|<units> Units}"));
        assert!(Diagram::parse_graph(&modified, String::new()).is_some());
        for wrong in [
            raw.replace("n2:start", "n2:pressure"),
            raw.replace("<units>", "<pressure>"),
            raw.replace("<units>", "<edge>"),
            raw.replace("<units>", "<units:west>"),
        ] {
            assert!(Diagram::parse_graph(&wrong, String::new()).is_none());
        }
    }

    #[test]
    fn graph_layout_and_shapes_round_trip_without_claiming_unrelated_attributes() {
        let body = "digraph {\n  n1 [label=\"Check \\\", shape=unknown\\\"\"];\n  n2 [label=\"Record\"];\n  n1 -> n2;\n}";
        let parsed = Diagram::parse_graph(body, String::new()).unwrap();
        assert_eq!(parsed.members[0].name, "Check \", shape=unknown\"");
        for (direction, orientation, _) in Direction::OPTIONS {
            for (shape, _) in Shape::options() {
                let dot_shape = shape.value();
                let mut graph = parsed.clone();
                graph.direction = direction;
                graph.members[0].shape = shape;
                let updated = graph.script().unwrap();
                assert_eq!(Diagram::parse_graph(&updated, String::new()), Some(graph));
                if !orientation.is_empty() {
                    assert!(
                        updated.starts_with(&format!("digraph {{\n  rankdir={orientation};\n"))
                    );
                }
                if !dot_shape.is_empty() {
                    assert!(updated.contains(&format!(", shape={dot_shape}];")));
                }
                let with_unknown_attribute = updated.replace(
                    "[label=\"Record\"]",
                    "[label=\"Record\", shape=box, tooltip=\"Retain this\"]",
                );
                assert!(Diagram::parse_graph(&with_unknown_attribute, String::new()).is_none());
            }
        }
    }
}
