//! Visual diagram editing for supported local publishing engines.

use std::{collections::BTreeMap, ops::Range};

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, FindBlocks, IsBlock},
};
use wasm_bindgen_futures::spawn_local;
use web_sys::Element;

use crate::{
    block_properties,
    diagram_arrow::ArrowStyle,
    render::{SourceLocations, preview_options},
    source::{self, LineRange},
};

pub(crate) const UNMAPPED: &str = "This diagram does not map to editable document content.";
const OUTSIDE_FORM: &str = "This diagram uses features outside the visual diagram form.";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Kind {
    #[default]
    PlantUml,
    Graphviz,
}

impl Kind {
    pub(crate) fn style(self) -> &'static str {
        match self {
            Self::PlantUml => "plantuml",
            Self::Graphviz => "graphviz",
        }
    }

    pub(crate) fn form_name(self, editing: bool) -> &'static str {
        match (self, editing) {
            (Self::PlantUml, false) => "Insert sequence diagram",
            (Self::PlantUml, true) => "Edit sequence diagram",
            (Self::Graphviz, false) => "Insert directed diagram",
            (Self::Graphviz, true) => "Edit directed diagram",
        }
    }

    pub(crate) fn minimum_members(self) -> usize {
        match self {
            Self::PlantUml => 2,
            Self::Graphviz => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Direction {
    #[default]
    Default,
    TopToBottom,
    LeftToRight,
    BottomToTop,
    RightToLeft,
}

impl Direction {
    pub(crate) const OPTIONS: [(Self, &'static str, &'static str); 5] = [
        (Self::Default, "", "Default"),
        (Self::TopToBottom, "TB", "Top to bottom"),
        (Self::LeftToRight, "LR", "Left to right"),
        (Self::BottomToTop, "BT", "Bottom to top"),
        (Self::RightToLeft, "RL", "Right to left"),
    ];

    pub(crate) fn from_value(value: &str) -> Option<Self> {
        Self::OPTIONS
            .iter()
            .find_map(|&(direction, code, _)| (code == value).then_some(direction))
    }

    fn value(self) -> &'static str {
        Self::OPTIONS
            .iter()
            .find_map(|&(direction, code, _)| (direction == self).then_some(code))
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Shape(&'static str);

impl Shape {
    pub(crate) fn options() -> impl Iterator<Item = (Self, &'static str)> {
        std::iter::once((Self::default(), "Default")).chain(
            include_str!("../assets/graphviz-shapes.tsv")
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .map(|(value, label)| (Self(value), label)),
        ).chain([(Self("record"), "Record"), (Self("Mrecord"), "Rounded record")])
    }

    pub(crate) fn is_record(self) -> bool {
        matches!(self.0, "record" | "Mrecord")
    }

    pub(crate) fn from_value(value: &str) -> Option<Self> {
        Self::options().find_map(|(shape, _)| (shape.value() == value).then_some(shape))
    }

    pub(crate) fn value(self) -> &'static str {
        self.0
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Member {
    pub(crate) name: String,
    pub(crate) shape: Shape,
    pub(crate) record: crate::diagram_node::Record,
    pub(crate) group: Option<usize>,
    pub(crate) participant: ParticipantKind,
    pub(crate) appearance: crate::diagram_node::Appearance,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ParticipantKind(pub(crate) &'static str);

impl Default for ParticipantKind {
    fn default() -> Self {
        Self("participant")
    }
}

impl ParticipantKind {
    pub(crate) const OPTIONS: &[(&str, &str)] = &[
        ("participant", "Participant"),
        ("actor", "Actor"),
        ("boundary", "Boundary"),
        ("control", "Control"),
        ("entity", "Entity"),
        ("database", "Database"),
        ("collections", "Collections"),
        ("queue", "Queue"),
    ];

    pub(crate) fn from_value(value: &str) -> Option<Self> {
        Self::OPTIONS
            .iter()
            .find_map(|&(code, _)| (code == value).then_some(Self(code)))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Group {
    pub(crate) name: String,
    pub(crate) parent: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Connection {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) from_field: Option<usize>,
    pub(crate) to_field: Option<usize>,
    pub(crate) text: String,
    pub(crate) reply: bool,
    pub(crate) appearance: ArrowStyle,
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            from: 0,
            to: 1,
            from_field: None,
            to_field: None,
            text: String::new(),
            reply: false,
            appearance: ArrowStyle::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Diagram {
    pub(crate) kind: Kind,
    pub(crate) title: String,
    pub(crate) direction: Direction,
    pub(crate) members: Vec<Member>,
    pub(crate) groups: Vec<Group>,
    pub(crate) connections: Vec<Connection>,
}

impl Default for Diagram {
    fn default() -> Self {
        Self {
            kind: Kind::default(),
            title: String::new(),
            direction: Direction::default(),
            members: vec![Member::default(); 2],
            groups: Vec::new(),
            connections: vec![Connection::default()],
        }
    }
}

impl Diagram {
    pub(crate) fn script(&self) -> Result<String, String> {
        if self.title.chars().any(char::is_control) {
            return Err("The diagram title must fit on one line.".into());
        }
        match self.kind {
            Kind::PlantUml => self.sequence_script(),
            Kind::Graphviz => self.graph_script(),
        }
    }

    fn sequence_script(&self) -> Result<String, String> {
        if self.members.len() < self.kind.minimum_members() {
            return Err("Add at least two participants.".into());
        }
        if self.connections.is_empty() {
            return Err("Add at least one message.".into());
        }
        let mut lines = vec!["@startuml".to_owned()];
        for (index, member) in self.members.iter().enumerate() {
            let label = member.name.trim();
            if !valid_label(label) {
                return Err("Enter a participant name using letters, numbers, spaces, or ordinary punctuation.".into());
            }
            lines.push(format!(
                "{} \"{label}\" as p{}",
                member.participant.0,
                index + 1
            ));
        }
        for message in &self.connections {
            let text = message.text.trim();
            if !valid_label(text) {
                return Err(
                    "Enter a message using letters, numbers, spaces, or ordinary punctuation."
                        .into(),
                );
            }
            if message.from >= self.members.len() || message.to >= self.members.len() {
                return Err("Choose an existing participant at both ends of each message.".into());
            }
            let arrow = if message.reply { "-->" } else { "->" };
            lines.push(format!(
                "p{} {arrow} p{} : {text}",
                message.from + 1,
                message.to + 1
            ));
        }
        lines.push("@enduml".into());
        Ok(lines.join("\n"))
    }

    fn graph_script(&self) -> Result<String, String> {
        if self.members.len() < self.kind.minimum_members() {
            return Err("Add at least one node.".into());
        }
        let mut lines = vec!["digraph {".into()];
        if self.direction != Direction::Default {
            lines.push(format!("  rankdir={};", self.direction.value()));
        }
        let mut group_nodes = vec![Vec::new(); self.groups.len()];
        for (index, member) in self.members.iter().enumerate() {
            let label = member.name.trim();
            if label.is_empty() || label.chars().any(char::is_control) {
                return Err("Enter a name on one line for each node.".into());
            }
            if let Some(group) = member.group {
                group_nodes
                    .get_mut(group)
                    .ok_or("Choose an existing group for each grouped node.")?
                    .push(index);
            }
            let label = if member.shape.is_record() {
                member.record.label(label)?
            } else {
                dot_string(label)
            };
            let mut attributes = vec![format!("label={label}")];
            if member.shape != Shape::default() {
                attributes.push(format!("shape={}", member.shape.value()));
            }
            attributes.extend(member.appearance.attributes()?);
            lines.push(format!(
                "  n{} [{}];",
                index + 1,
                attributes.join(", ")
            ));
        }
        let root = self.groups.len();
        let mut children = vec![Vec::new(); root + 1];
        for (index, group) in self.groups.iter().enumerate() {
            if group.name.trim().chars().any(char::is_control) {
                return Err("Group names must fit on one line.".into());
            }
            if !self.valid_group_parent(index, group.parent) {
                return Err("A group must sit outside its own descendants.".into());
            }
            children[group.parent.unwrap_or(root)].push(index);
        }
        let mut pending = children[root]
            .iter()
            .rev()
            .map(|&index| (index, 1, false))
            .collect::<Vec<_>>();
        while let Some((index, depth, closing)) = pending.pop() {
            let indent = "  ".repeat(depth);
            if closing {
                lines.push(format!("{indent}}}"));
                continue;
            }
            if group_nodes[index].is_empty() && children[index].is_empty() {
                return Err("Assign a node or child group to each group.".into());
            }
            let label = self.groups[index].name.trim();
            lines.push(format!("{indent}subgraph cluster_{} {{", index + 1));
            if !label.is_empty() {
                lines.push(format!("{indent}  label={};", dot_string(label)));
            }
            for &member in &group_nodes[index] {
                lines.push(format!("{indent}  n{};", member + 1));
            }
            pending.push((index, depth, true));
            pending.extend(
                children[index]
                    .iter()
                    .rev()
                    .map(|&child| (child, depth + 1, false)),
            );
        }
        for edge in &self.connections {
            let text = edge.text.trim();
            if text.chars().any(char::is_control) {
                return Err("Arrow labels must fit on one line.".into());
            }
            if edge.from >= self.members.len() || edge.to >= self.members.len() {
                return Err("Choose an existing node at both ends of each arrow.".into());
            }
            let mut attributes = edge.appearance.attributes()?;
            if !text.is_empty() {
                attributes.insert(0, format!("label={}", dot_string(text)));
            }
            let attributes = if attributes.is_empty() {
                String::new()
            } else {
                format!(" [{}]", attributes.join(", "))
            };
            let endpoint = |node: usize, field: Option<usize>| {
                let mut target = format!("n{}", node + 1);
                if let Some(position) = field {
                    let member = &self.members[node];
                    let port = member.record.ports.get(&position)
                        .filter(|_| member.shape.is_record() && position <= member.record.fields.len())
                        .ok_or("Choose a connection name for each field linked to an arrow.")?;
                    target.push(':');
                    target.push_str(&port.name);
                }
                Ok::<_, String>(target)
            };
            let from = endpoint(edge.from, edge.from_field)?;
            let to = endpoint(edge.to, edge.to_field)?;
            lines.push(format!("  {from} -> {to}{attributes};"));
        }
        lines.push("}".into());
        Ok(lines.join("\n"))
    }

    fn parse_sequence(script: &str, title: String) -> Option<Self> {
        let body = script
            .strip_prefix("@startuml\n")?
            .strip_suffix("\n@enduml")?;
        let mut members = Vec::new();
        let mut connections = Vec::new();
        for line in body.lines() {
            if let Some((kind, participant)) = line.split_once(" \"")
                && let Some(participant_kind) = ParticipantKind::from_value(kind)
            {
                if !connections.is_empty() {
                    return None;
                }
                let (label, alias) = participant.rsplit_once("\" as ")?;
                if member_index(alias, 'p')? != members.len() {
                    return None;
                }
                members.push(Member {
                    name: label.into(),
                    participant: participant_kind,
                    ..Member::default()
                });
            } else {
                let (endpoints, text) = line.split_once(" : ")?;
                let mut endpoints = endpoints.split(' ');
                let from = member_index(endpoints.next()?, 'p')?;
                let reply = match endpoints.next()? {
                    "->" => false,
                    "-->" => true,
                    _ => return None,
                };
                let to = member_index(endpoints.next()?, 'p')?;
                if endpoints.next().is_some() {
                    return None;
                }
                connections.push(Connection {
                    from,
                    to,
                    text: text.into(),
                    reply,
                    appearance: ArrowStyle::default(),
                    ..Connection::default()
                });
            }
        }
        let parsed = Self {
            kind: Kind::PlantUml,
            title,
            direction: Direction::default(),
            members,
            groups: Vec::new(),
            connections,
        };
        (parsed.script().ok()?.as_str() == script).then_some(parsed)
    }

    fn parse_graph(script: &str, title: String) -> Option<Self> {
        let body = script.strip_prefix("digraph {\n")?.strip_suffix("\n}")?;
        let mut lines = body.lines().peekable();
        let direction = match lines.peek()?.strip_prefix("  rankdir=") {
            Some(line) => {
                let direction = Direction::from_value(line.strip_suffix(';')?)?;
                lines.next();
                direction
            }
            None => Direction::default(),
        };
        let mut members: Vec<Member> = Vec::new();
        let mut groups: BTreeMap<usize, Group> = BTreeMap::new();
        let mut active_groups = Vec::new();
        let mut connections = Vec::new();
        while let Some(line) = lines.next() {
            let statement = line.trim_start_matches(' ');
            if let Some(cluster) = statement
                .strip_prefix("subgraph cluster_")
                .and_then(|line| line.strip_suffix(" {"))
            {
                let index = cluster.parse::<usize>().ok()?.checked_sub(1)?;
                if !connections.is_empty() || groups.contains_key(&index) {
                    return None;
                }
                groups.insert(
                    index,
                    Group {
                        name: String::new(),
                        parent: active_groups.last().copied(),
                    },
                );
                active_groups.push(index);
                continue;
            }
            if let Some(&group) = active_groups.last() {
                if statement == "}" {
                    active_groups.pop();
                } else if let Some(label) = statement.strip_prefix("label=") {
                    let (name, rest) = parse_dot_string(label.strip_suffix(';')?)?;
                    if !rest.is_empty() {
                        return None;
                    }
                    groups.get_mut(&group)?.name = name;
                } else {
                    let node = member_index(statement.strip_suffix(';')?, 'n')?;
                    if members.get_mut(node)?.group.replace(group).is_some() {
                        return None;
                    }
                }
                continue;
            }
            let line = line.strip_prefix("  ")?.strip_suffix(';')?;
            if let Some((from, edge)) = line.split_once(" -> ")
                && let Some((from, from_field)) = parse_endpoint(from, &members)
            {
                let (to, text, appearance) = match edge.split_once(" [") {
                    Some((to, fields)) => {
                        let (text, appearance) = parse_edge_properties(fields.strip_suffix(']')?)?;
                        (to, text, appearance)
                    }
                    None => (edge, String::new(), ArrowStyle::default()),
                };
                let (to, to_field) = parse_endpoint(to, &members)?;
                connections.push(Connection {
                    from,
                    to,
                    from_field,
                    to_field,
                    text,
                    reply: false,
                    appearance,
                });
            } else {
                let (alias, label) = line.split_once(" [label=")?;
                if !connections.is_empty()
                    || !groups.is_empty()
                    || member_index(alias, 'n')? != members.len()
                {
                    return None;
                }
                let (quoted, rest) = split_node_label(label.strip_suffix(']')?)?;
                let mut member = Member::default();
                parse_node_properties(rest, &mut member)?;
                if member.shape.is_record() {
                    (member.name, member.record) = crate::diagram_node::Record::parse(quoted)?;
                } else {
                    member.name = parse_dot_string(quoted)?.0;
                }
                members.push(member);
            }
        }
        if !active_groups.is_empty() || !groups.keys().copied().eq(0..groups.len()) {
            return None;
        }
        let parsed = Self {
            kind: Kind::Graphviz,
            title,
            direction,
            members,
            groups: groups.into_values().collect(),
            connections,
        };
        (parsed.script().ok()?.as_str() == script).then_some(parsed)
    }

    pub(crate) fn field_connected(&self, node: usize, position: Option<usize>) -> bool {
        self.connections.iter().any(|edge| {
            [(edge.from, edge.from_field), (edge.to, edge.to_field)].into_iter().any(|(member, field)| {
                member == node && field.is_some() && (position.is_none() || field == position)
            })
        })
    }

    pub(crate) fn set_endpoint_field(&mut self, index: usize, sending: bool, field: Option<usize>) {
        let Some(edge) = self.connections.get_mut(index) else { return };
        let node = if sending { edge.from } else { edge.to };
        if let Some(position) = field {
            let Some(member) = self.members.get_mut(node) else { return };
            if !member.shape.is_record() || position > member.record.fields.len() {
                return;
            }
            member.record.ensure_port(position);
        }
        if sending { edge.from_field = field; } else { edge.to_field = field; }
    }

    pub(crate) fn move_field(&mut self, node: usize, position: usize, to: Option<usize>) {
        if position == 0 || to.is_none() && self.field_connected(node, Some(position)) {
            return;
        }
        let Some(member) = self.members.get_mut(node) else { return };
        let count = member.record.fields.len();
        if position > count || to.is_some_and(|target| target == 0 || target > count) {
            return;
        }
        if let Some(target) = to {
            member.record.swap(position, target);
        } else {
            member.record.remove(position);
        }
        for edge in &mut self.connections {
            for (endpoint, field) in [(edge.from, &mut edge.from_field), (edge.to, &mut edge.to_field)] {
                if endpoint == node && let Some(index) = field {
                    match to {
                        Some(target) if *index == position => *index = target,
                        Some(target) if *index == target => *index = position,
                        None if *index > position => *index -= 1,
                        _ => {}
                    }
                }
            }
        }
    }

    pub(crate) fn remove_member(&mut self, index: usize) {
        if self.members.len() <= self.kind.minimum_members() || index >= self.members.len() {
            return;
        }
        self.members.remove(index);
        self.connections.retain_mut(|message| {
            if message.from == index || message.to == index {
                return false;
            }
            message.from -= usize::from(message.from > index);
            message.to -= usize::from(message.to > index);
            true
        });
    }

    pub(crate) fn valid_group_parent(&self, index: usize, mut parent: Option<usize>) -> bool {
        for _ in 0..=self.groups.len() {
            let Some(parent_index) = parent else {
                return true;
            };
            if parent_index == index {
                return false;
            }
            let Some(group) = self.groups.get(parent_index) else {
                return false;
            };
            parent = group.parent;
        }
        false
    }

    pub(crate) fn group_label(&self, index: usize) -> String {
        self.groups
            .get(index)
            .map(|group| group.name.as_str())
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Group {}", index + 1))
    }

    pub(crate) fn remove_group(&mut self, index: usize) {
        if index >= self.groups.len() {
            return;
        }
        let parent = self.groups.remove(index).parent;
        let lift = |group: Option<usize>| {
            group
                .and_then(|group| if group == index { parent } else { Some(group) })
                .map(|group| group - usize::from(group > index))
        };
        for member in &mut self.members {
            member.group = lift(member.group);
        }
        for group in &mut self.groups {
            group.parent = lift(group.parent);
        }
    }
}

fn parse_node_properties(mut fields: &str, member: &mut Member) -> Option<()> {
    while !fields.is_empty() {
        let (name, value) = fields.strip_prefix(", ")?.split_once('=')?;
        let parsed;
        let value = if value.starts_with('"') {
            let (decoded, rest) = parse_dot_string(value)?;
            fields = rest;
            parsed = decoded;
            parsed.as_str()
        } else {
            let end = value.find(", ").unwrap_or(value.len());
            fields = &value[end..];
            &value[..end]
        };
        if name == "shape" {
            member.shape = Shape::from_value(value)?;
        } else {
            member.appearance.apply(name, value)?;
        }
    }
    Some(())
}

fn parse_edge_properties(mut fields: &str) -> Option<(String, ArrowStyle)> {
    let mut label = String::new();
    let mut appearance = ArrowStyle::default();
    while !fields.is_empty() {
        let (key, value) = fields.split_once('=')?;
        let rest = if key == "label" {
            let (text, rest) = parse_dot_string(value)?;
            label = text;
            rest
        } else {
            let field = value.split_once(", ").map_or(value, |(field, _)| field);
            appearance.apply(key, field)?;
            &value[field.len()..]
        };
        fields = if rest.is_empty() {
            rest
        } else {
            rest.strip_prefix(", ")?
        };
    }
    Some((label, appearance))
}

fn dot_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

// Choose the label decoder only after reading the shape. A quoted label can
// itself contain text that looks like a shape declaration.
fn split_node_label(text: &str) -> Option<(&str, &str)> {
    let mut chars = text.strip_prefix('"')?.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => { chars.next()?; }
            '"' => return Some(text.split_at(text.len() - chars.as_str().len())),
            _ => {}
        }
    }
    None
}

fn parse_dot_string(text: &str) -> Option<(String, &str)> {
    let mut characters = text.strip_prefix('"')?.chars();
    let mut result = String::new();
    while let Some(character) = characters.next() {
        result.push(match character {
            '\\' => match characters.next()? {
                escaped @ ('"' | '\\') => escaped,
                _ => return None,
            },
            '"' => return Some((result, characters.as_str())),
            character => character,
        });
    }
    None
}

fn valid_label(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|character| {
            character.is_alphanumeric()
                || character == ' '
                || ".,;:?!'’()-–—_+/@#%&=".contains(character)
        })
}

fn parse_endpoint(alias: &str, members: &[Member]) -> Option<(usize, Option<usize>)> {
    let (node, port) = alias.split_once(':').map_or((alias, None), |(node, port)| (node, Some(port)));
    let index = member_index(node, 'n')?;
    let field = if let Some(port) = port {
        Some(members.get(index)?.record.ports.iter()
            .find_map(|(&position, named)| (named.name == port).then_some(position))?)
    } else {
        None
    };
    Some((index, field))
}

fn member_index(alias: &str, prefix: char) -> Option<usize> {
    alias
        .strip_prefix(prefix)?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
}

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
        let script = "digraph {\n  n1 [label=\"Gauge\"];\n  n2 [label=\"Inspect\"];\n  n1 -> n2;\n}";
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
        for label in ["Gauge||Read", "<port>Gauge|<port>Read", "Gauge|{Read", "Gauge|{A|{B|C}}extra"] {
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
            raw.replace("<pressure> Pressure|<units> Units", "<units> Units|<reading> Pressure")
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
