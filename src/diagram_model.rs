//! Diagram grammar shared by the visual editor and local publisher.
use crate::diagram_arrow::ArrowStyle;
use std::collections::BTreeMap;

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
        std::iter::once((Self::default(), "Default"))
            .chain(
                include_str!("../assets/graphviz-shapes.tsv")
                    .lines()
                    .filter_map(|line| line.split_once('\t'))
                    .map(|(value, label)| (Self(value), label)),
            )
            .chain([
                (Self("record"), "Record"),
                (Self("Mrecord"), "Rounded record"),
            ])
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
            lines.push(format!("  n{} [{}];", index + 1, attributes.join(", ")));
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
                    let port = member
                        .record
                        .ports
                        .get(&position)
                        .filter(|_| {
                            member.shape.is_record() && position <= member.record.fields.len()
                        })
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

    pub(crate) fn parse_sequence(script: &str, title: String) -> Option<Self> {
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

    pub(crate) fn parse_graph(script: &str, title: String) -> Option<Self> {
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
            [(edge.from, edge.from_field), (edge.to, edge.to_field)]
                .into_iter()
                .any(|(member, field)| {
                    member == node && field.is_some() && (position.is_none() || field == position)
                })
        })
    }

    pub(crate) fn set_endpoint_field(&mut self, index: usize, sending: bool, field: Option<usize>) {
        let Some(edge) = self.connections.get_mut(index) else {
            return;
        };
        let node = if sending { edge.from } else { edge.to };
        if let Some(position) = field {
            let Some(member) = self.members.get_mut(node) else {
                return;
            };
            if !member.shape.is_record() || position > member.record.fields.len() {
                return;
            }
            member.record.ensure_port(position);
        }
        if sending {
            edge.from_field = field;
        } else {
            edge.to_field = field;
        }
    }

    pub(crate) fn move_field(&mut self, node: usize, position: usize, to: Option<usize>) {
        if position == 0 || to.is_none() && self.field_connected(node, Some(position)) {
            return;
        }
        let Some(member) = self.members.get_mut(node) else {
            return;
        };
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
            for (endpoint, field) in [
                (edge.from, &mut edge.from_field),
                (edge.to, &mut edge.to_field),
            ] {
                if endpoint == node
                    && let Some(index) = field
                {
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
            '\\' => {
                chars.next()?;
            }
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
    let (node, port) = alias
        .split_once(':')
        .map_or((alias, None), |(node, port)| (node, Some(port)));
    let index = member_index(node, 'n')?;
    let field = if let Some(port) = port {
        Some(
            members
                .get(index)?
                .record
                .ports
                .iter()
                .find_map(|(&position, named)| (named.name == port).then_some(position))?,
        )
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
