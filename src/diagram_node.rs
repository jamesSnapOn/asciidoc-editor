//! Graphviz attributes managed by the node appearance form.

/// Record labels are a second language inside a quoted DOT string.
/// Only the layout control can introduce dividers and nested groups.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum RecordLayout {
    #[default]
    Along,
    Across,
    Group,
    Header,
}

impl RecordLayout {
    pub(crate) const OPTIONS: [(Self, &'static str, &'static str, &'static str); 4] = [
        (Self::Along, "along", "Side by side", "Stacked"),
        (Self::Across, "across", "Stacked", "Side by side"),
        (Self::Group, "group", "Name beside rows", "Name above columns"),
        (Self::Header, "header", "Name above columns", "Name beside rows"),
    ];
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Record {
    pub(crate) layout: RecordLayout,
    pub(crate) fields: Vec<String>,
    // Index zero is the node name. Ranges group consecutive leaves and can
    // nest, but cannot overlap. The layout selector owns the outer wrappers.
    groups: Vec<std::ops::Range<usize>>,
    pub(crate) ports: std::collections::BTreeMap<usize, Port>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Port {
    pub(crate) name: String,
    spaces: usize,
}

impl Record {
    fn wrappers(&self, layout: RecordLayout, extra: Option<std::ops::Range<usize>>) -> Option<Vec<std::ops::Range<usize>>> {
        let count = self.fields.len() + 1;
        let mut spans = self.groups.clone();
        spans.extend(extra);
        if matches!(layout, RecordLayout::Group | RecordLayout::Header) {
            spans.push(1..count);
        }
        if matches!(layout, RecordLayout::Across | RecordLayout::Header) {
            spans.push(0..count);
        }
        spans.sort_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
        let mut stack = Vec::new();
        for span in &spans {
            while stack.last().is_some_and(|end| *end <= span.start) {
                stack.pop();
            }
            if span.is_empty() || span.end > count || stack.len() >= 32
                || stack.last().is_some_and(|end| *end < span.end)
            {
                return None;
            }
            stack.push(span.end);
        }
        Some(spans)
    }

    pub(crate) fn supports_layout(&self, layout: RecordLayout) -> bool {
        self.wrappers(layout, None).is_some()
    }

    pub(crate) fn depth(&self, position: usize) -> usize {
        self.groups.iter().filter(|span| span.contains(&position)).count()
    }

    fn next_group(&self, position: usize) -> Option<std::ops::Range<usize>> {
        let next = |start| self.groups.iter()
            .filter(|span| span.start == start)
            .map(|span| span.end)
            .max()
            .unwrap_or(start + 1);
        let right = next(position);
        if right > self.fields.len() {
            return None;
        }
        let group = position..next(right);
        self.wrappers(self.layout, Some(group.clone())).map(|_| group)
    }

    pub(crate) fn can_group(&self, position: usize) -> bool {
        self.next_group(position).is_some()
    }

    pub(crate) fn group_next(&mut self, position: usize) {
        if let Some(span) = self.next_group(position) {
            self.groups.push(span);
        }
    }

    pub(crate) fn ungroup(&mut self, position: usize) {
        if let Some((index, _)) = self.groups.iter().enumerate()
            .filter(|(_, span)| span.contains(&position))
            .min_by_key(|(_, span)| span.len())
        {
            self.groups.remove(index);
        }
    }

    pub(crate) fn ensure_port(&mut self, position: usize) {
        if self.ports.contains_key(&position) {
            return;
        }
        let mut number = position + 1;
        let mut name = format!("field{number}");
        while self.ports.values().any(|port| port.name == name) {
            number += 1;
            name = format!("field{number}");
        }
        self.ports.insert(position, Port { name, spaces: 1 });
    }

    pub(crate) fn swap(&mut self, first: usize, second: usize) {
        self.fields.swap(first - 1, second - 1);
        let a = self.ports.remove(&first);
        if let Some(b) = self.ports.remove(&second) {
            self.ports.insert(first, b);
        }
        if let Some(a) = a {
            self.ports.insert(second, a);
        }
    }

    pub(crate) fn remove(&mut self, position: usize) {
        self.fields.remove(position - 1);
        self.ports = std::mem::take(&mut self.ports)
            .into_iter()
            .filter(|(index, _)| *index != position)
            .map(|(index, port)| (index - usize::from(index > position), port))
            .collect();
        self.groups.retain_mut(|span| {
            let removed = span.contains(&position);
            span.start -= usize::from(span.start > position);
            span.end -= usize::from(span.end > position);
            !removed || span.len() > 1
        });
        if self.fields.is_empty() {
            self.layout = RecordLayout::default();
        }
    }

    pub(crate) fn label(&self, name: &str) -> Result<String, String> {
        let groups = self.wrappers(self.layout, None)
            .ok_or("Ungroup overlapping fields or choose a simpler field layout.")?;
        let mut ports = std::collections::BTreeSet::new();
        let mut opens = vec![0; self.fields.len() + 1];
        let mut closes = opens.clone();
        for group in groups {
            opens[group.start] += 1;
            closes[group.end - 1] += 1;
        }
        let mut label = String::from("\"");
        for (index, text) in std::iter::once(name).chain(self.fields.iter().map(String::as_str)).enumerate() {
            let text = text.trim();
            if text.is_empty() || text.chars().any(char::is_control) {
                return Err("Enter a line of text in each record field or remove the empty field.".into());
            }
            if index > 0 {
                label.push('|');
            }
            label.extend(std::iter::repeat_n('{', opens[index]));
            if let Some(port) = self.ports.get(&index) {
                let name = &port.name;
                if !name.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
                    || !name.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                    || matches!(name.to_ascii_lowercase().as_str(), "strict" | "graph" | "digraph" | "node" | "edge" | "subgraph")
                {
                    return Err("Choose a connection name such as Intake or Review_2. Start with a letter and use only letters, numbers or underscores.".into());
                }
                if !ports.insert(name) {
                    return Err(format!("The connection name “{name}” is already in use on this node."));
                }
                label.push_str(&format!("<{name}>"));
                label.extend(std::iter::repeat_n(' ', port.spaces));
            }
            for ch in text.chars() {
                if matches!(ch, '|' | '<' | '>' | '{' | '}' | '"' | '\\') {
                    label.push('\\');
                }
                label.push(ch);
            }
            label.extend(std::iter::repeat_n('}', closes[index]));
        }
        label.push('"');
        Ok(label)
    }

    pub(crate) fn parse(text: &str) -> Option<(String, Self)> {
        let mut chars = text.strip_prefix('"')?.strip_suffix('"')?.chars().peekable();
        let mut record = Self::default();
        let mut stack = Vec::new();
        let mut leaves = Vec::new();
        loop {
            while chars.next_if_eq(&'{').is_some() {
                if stack.len() >= 32 {
                    return None;
                }
                stack.push(leaves.len());
            }
            if chars.next_if_eq(&'<').is_some() {
                let name = chars.by_ref().take_while(|ch| *ch != '>').collect();
                let mut spaces = 0;
                while chars.next_if_eq(&' ').is_some() {
                    spaces += 1;
                }
                record.ports.insert(leaves.len(), Port { name, spaces });
            }
            let mut field = String::new();
            while let Some(ch) = chars.next_if(|ch| !matches!(*ch, '}' | '|')) {
                match ch {
                    '\\' => field.push(chars.next()?),
                    '{' | '<' | '>' | '"' => return None,
                    _ => field.push(ch),
                }
            }
            leaves.push(field);
            while chars.next_if_eq(&'}').is_some() {
                record.groups.push(stack.pop()?..leaves.len());
            }
            if chars.next_if_eq(&'|').is_none() {
                break;
            }
        }
        if !stack.is_empty() || chars.next().is_some() {
            return None;
        }
        let mut remove_wrapper = |start| {
            let found = record.groups.iter().position(|span| *span == (start..leaves.len()));
            if let Some(index) = found {
                record.groups.remove(index);
            }
            found.is_some()
        };
        record.layout = match (remove_wrapper(0), remove_wrapper(1)) {
            (false, false) => RecordLayout::Along,
            (true, false) => RecordLayout::Across,
            (false, true) => RecordLayout::Group,
            (true, true) => RecordLayout::Header,
        };
        let name = leaves.remove(0);
        record.fields = leaves;
        (record.label(&name).ok()? == text).then_some((name, record))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Appearance {
    pub(crate) styles: Vec<String>,
    pub(crate) outline: String,
    pub(crate) fill: String,
    pub(crate) text: String,
    pub(crate) width: String,
}

impl Appearance {
    pub(crate) fn styles() -> impl Iterator<Item = (&'static str, &'static str)> {
        include_str!("../assets/graphviz-node-styles.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
    }

    pub(crate) fn apply(&mut self, field: &str, value: &str) -> Option<()> {
        match field {
            "style" => {
                let mut styles = Vec::new();
                for style in value.split(',') {
                    if styles.iter().any(|entry| entry == style)
                        || !Self::styles().any(|(code, _)| code == style)
                    {
                        return None;
                    }
                    styles.push(style.to_owned());
                }
                self.styles = styles;
            }
            "color" if valid_color(value) => self.outline = value.to_owned(),
            "fillcolor" if valid_color(value) => self.fill = value.to_owned(),
            "fontcolor" if valid_color(value) => self.text = value.to_owned(),
            "penwidth" if valid_width(value) => self.width = value.to_owned(),
            _ => return None,
        }
        Some(())
    }

    pub(crate) fn attributes(&self) -> Result<Vec<String>, String> {
        let mut attributes = Vec::new();
        if !self.styles.is_empty() {
            if self.styles.iter().enumerate().any(|(index, style)| {
                self.styles[..index].contains(style)
                    || !Self::styles().any(|(code, _)| code == style)
            }) {
                return Err(
                    "Choose one or more distinct node styles from the appearance form.".into(),
                );
            }
            attributes.push(format!("style=\"{}\"", self.styles.join(",")));
        }
        for (field, color) in [
            ("color", self.outline.as_str()),
            ("fillcolor", self.fill.as_str()),
            ("fontcolor", self.text.as_str()),
        ] {
            if color.is_empty() {
                continue;
            }
            if !valid_color(color) {
                return Err("Choose a color for the node in the color picker.".into());
            }
            attributes.push(format!("{field}=\"{color}\""));
        }
        if !self.width.is_empty() {
            if !valid_width(&self.width) {
                return Err("Enter a nonnegative outline width in points.".into());
            }
            attributes.push(format!("penwidth={}", self.width));
        }
        Ok(attributes)
    }
}

fn valid_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn valid_width(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && value
            .parse::<f64>()
            .is_ok_and(|width| width.is_finite() && width >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_the_style_order_and_serializes_color_and_width() {
        let mut node = Appearance::default();
        assert_eq!(node.apply("style", "filled,rounded,dashed"), Some(()));
        assert_eq!(node.apply("fillcolor", "#e6bb46"), Some(()));
        assert_eq!(node.apply("penwidth", "2.5"), Some(()));
        assert_eq!(
            node.attributes().unwrap(),
            [
                "style=\"filled,rounded,dashed\"",
                "fillcolor=\"#e6bb46\"",
                "penwidth=2.5"
            ]
        );
        assert!(node.apply("style", "filled,filled").is_none());
        assert!(node.apply("penwidth", "1.5.2").is_none());
        assert!(node.apply("fontcolor", "#bad").is_none());
    }
}
