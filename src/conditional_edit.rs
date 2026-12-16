//! Conditions whose boundaries belong to a whole source-backed block.

use crate::i18n::{tr, ui};
use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, BlockSelector, FindBlocks, IsBlock, ListType, SimpleBlockStyle},
    strings::CowStr,
};
use leptos::prelude::*;
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};
use web_sys::KeyboardEvent;

use crate::{
    block_edit::{self, BlockDirection, GuardedBlocks},
    render::{SourceLocations, preview_options},
    section_edit::broken_target,
    source::{self, LineRange},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum When {
    #[default]
    Set,
    Unset,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Match {
    #[default]
    Any,
    All,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Condition {
    Attributes(AttributeCondition),
    Comparison(Comparison),
    SingleLine(AttributeCondition),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AttributeCondition {
    when: When,
    matches: Match,
    attributes: Vec<String>,
}

impl Default for Condition {
    fn default() -> Self {
        Self::Attributes(AttributeCondition::default())
    }
}

impl Condition {
    fn parse(line: &str) -> Option<(Self, &str)> {
        let (keyword, target, content) = directive_parts(line)?;
        if keyword == "ifeval" && target.is_empty() {
            return Some((Self::Comparison(Comparison::parse(content)?), ""));
        }
        if !content.is_empty() {
            return None;
        }
        Some((
            Self::Attributes(AttributeCondition::parse(keyword, target)?),
            target,
        ))
    }

    fn parse_single_line(line: &str) -> Option<(AttributeCondition, &str)> {
        let (keyword, target, body) = directive_parts(line)?;
        (!body.trim().is_empty()).then_some((AttributeCondition::parse(keyword, target)?, body))
    }

    fn delimiters(&self, named_close: bool) -> Result<(String, String), String> {
        match self {
            Self::Attributes(guard) => {
                let target = attribute_target(guard.matches, &guard.attributes)?;
                let keyword = guard.keyword();
                let close = if named_close { target.as_str() } else { "" };
                Ok((
                    format!("{keyword}::{target}[]"),
                    format!("endif::{close}[]"),
                ))
            }
            Self::Comparison(comparison) => Ok((
                format!("ifeval::[{}]", comparison.expression()?),
                "endif::[]".into(),
            )),
            Self::SingleLine(_) => Err("Choose a single paragraph to condition one line.".into()),
        }
    }
}

pub(crate) fn single_line_body(line: &str) -> Option<&str> {
    Condition::parse_single_line(line).map(|(_, body)| body)
}

impl AttributeCondition {
    fn parse(keyword: &str, target: &str) -> Option<Self> {
        let when = match keyword {
            "ifdef" => When::Set,
            "ifndef" => When::Unset,
            _ => return None,
        };
        let matches = if target.contains('+') {
            Match::All
        } else {
            Match::Any
        };
        let attributes: Vec<_> = target.split([',', '+']).map(str::to_string).collect();
        (attribute_target(matches, &attributes).ok()? == target).then_some(Self {
            when,
            matches,
            attributes,
        })
    }

    fn keyword(&self) -> &'static str {
        match self.when {
            When::Set => "ifdef",
            When::Unset => "ifndef",
        }
    }

    fn inline(&self, content: &str) -> Result<String, String> {
        let keyword = self.keyword();
        let target = attribute_target(self.matches, &self.attributes)?;
        Ok(format!("{keyword}::{target}[{content}]"))
    }
}

fn directive_parts(line: &str) -> Option<(&str, &str, &str)> {
    let (keyword, arguments) = line.trim_end_matches(['\r', '\n']).split_once("::")?;
    let (target, body) = arguments.strip_suffix(']')?.split_once('[')?;
    Some((keyword, target, body))
}

fn attribute_target(matches: Match, attributes: &[String]) -> Result<String, String> {
    if attributes.is_empty() || attributes.iter().any(|name| !valid_attribute_name(name)) {
        return Err(
            "Enter one or more attribute names. Use letters, digits, underscores, and hyphens."
                .into(),
        );
    }
    Ok(attributes.join(match matches {
        Match::Any => ",",
        Match::All => "+",
    }))
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ValueType {
    #[default]
    Text,
    Number,
    Boolean,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Operand {
    Attribute(String),
    Value(String),
}

impl Operand {
    fn parse(value: &str) -> Option<(Self, Option<ValueType>)> {
        let raw = value.trim();
        let quoted = ['"', '\'']
            .into_iter()
            .find_map(|quote| raw.strip_prefix(quote)?.strip_suffix(quote));
        let value = quoted.unwrap_or(raw);
        if let Some(name) = value
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
            .filter(|value| valid_attribute_name(value))
        {
            return Some((
                Self::Attribute(name.into()),
                quoted.map(|_| ValueType::Text),
            ));
        }
        let kind = if quoted.is_some() {
            ValueType::Text
        } else if matches!(value, "true" | "false") {
            ValueType::Boolean
        } else if is_number(value) {
            ValueType::Number
        } else {
            return None;
        };
        Some((Self::Value(value.into()), Some(kind)))
    }

    fn encode(&self, kind: ValueType) -> Result<String, String> {
        let value = match self {
            Self::Attribute(name) if valid_attribute_name(name.trim()) => {
                format!("{{{}}}", name.trim())
            }
            Self::Attribute(_) => return Err("Enter a document attribute name.".into()),
            Self::Value(value) => {
                if value.contains(['\n', '\r']) {
                    return Err("Enter a comparison value on one line.".into());
                }
                match kind {
                    ValueType::Number if !is_number(value.trim()) => {
                        return Err("Enter a number for each literal value.".into());
                    }
                    ValueType::Boolean if !matches!(value.trim(), "true" | "false") => {
                        return Err("Choose True or False for each literal value.".into());
                    }
                    ValueType::Text => value.clone(),
                    _ => value.trim().into(),
                }
            }
        };
        if kind != ValueType::Text {
            return Ok(value);
        }
        if !value.contains('"') {
            return Ok(format!("\"{value}\""));
        }
        if !value.contains('\'') {
            return Ok(format!("'{value}'"));
        }
        Err("Use one kind of quotation mark within a comparison value.".into())
    }
}

fn is_number(value: &str) -> bool {
    if value.contains('.') {
        value.parse::<f64>().is_ok_and(f64::is_finite)
    } else {
        value.parse::<i64>().is_ok()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Relation {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Relation {
    const OPTIONS: [(Self, &'static str, &'static str, &'static str); 6] = [
        (Self::Equal, "eq", "==", "Is equal to"),
        (Self::NotEqual, "ne", "!=", "Is different from"),
        (Self::Less, "lt", "<", "Is less than"),
        (Self::LessOrEqual, "le", "<=", "Is at most"),
        (Self::Greater, "gt", ">", "Is greater than"),
        (Self::GreaterOrEqual, "ge", ">=", "Is at least"),
    ];

    fn parse(operator: &str) -> Option<Self> {
        Self::OPTIONS
            .iter()
            .find_map(|&(relation, _, symbol, _)| (symbol == operator).then_some(relation))
    }

    fn symbol(self) -> &'static str {
        Self::OPTIONS
            .iter()
            .find_map(|&(relation, _, symbol, _)| (self == relation).then_some(symbol))
            .expect("each comparison has an operator")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Comparison {
    kind: ValueType,
    left: Operand,
    relation: Relation,
    right: Operand,
}

impl Default for Comparison {
    fn default() -> Self {
        Self {
            kind: ValueType::Text,
            left: Operand::Attribute(String::new()),
            relation: Relation::Equal,
            right: Operand::Value(String::new()),
        }
    }
}

impl Comparison {
    fn parse(expression: &str) -> Option<Self> {
        // Match the preprocessor's operator split. Re-encoding a comparison
        // must never move an operator from a field into the expression.
        static EXPRESSION: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(.+?)\s*(==|!=|<=|>=|<|>)\s*(.+)$").expect("comparison operator")
        });
        let captures = EXPRESSION.captures(expression.trim())?;
        let (left, left_kind) = Operand::parse(&captures[1])?;
        let (right, right_kind) = Operand::parse(&captures[3])?;
        let kind = left_kind.or(right_kind).unwrap_or(ValueType::Number);
        if left_kind.is_some_and(|side| side != kind)
            || right_kind.is_some_and(|side| side != kind)
            || kind == ValueType::Text && (left_kind.is_none() || right_kind.is_none())
        {
            return None;
        }
        Some(Self {
            kind,
            left,
            relation: Relation::parse(&captures[2])?,
            right,
        })
    }

    fn expression(&self) -> Result<String, String> {
        let left = self.left.encode(self.kind)?;
        let right = self.right.encode(self.kind)?;
        let expression = format!("{left} {} {right}", self.relation.symbol());
        let parsed = Self::parse(&expression)
            .ok_or("The comparison cannot contain an operator in the left value.")?;
        if parsed.left.encode(self.kind)? != left || parsed.right.encode(self.kind)? != right {
            return Err("The comparison cannot preserve the entered values.".into());
        }
        Ok(expression)
    }
}

fn valid_attribute_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

pub(crate) struct ConditionalEdit {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
}

pub(crate) fn read(source: &str, line: usize) -> Result<Option<Condition>, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let locations = SourceLocations::new(&document, source);
    let (_, range) = selected(&document, &locations, line)?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    Ok(enclosure(&lines, range).map(|boundaries| boundaries.current))
}

/// Include the original directives when a single complete block owns its
/// condition. A block within a larger guarded group keeps its own range.
pub(crate) fn with_enclosing_condition(source: &str, range: LineRange) -> LineRange {
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let Some(enclosing) = enclosure(&lines, range) else {
        return range;
    };
    let pairs = guard_pairs(&lines);
    let options = preview_options().source_locations(false);
    if let Some(pair) = pairs
        .iter()
        .find(|pair| pair.start == enclosing.start && pair.end == enclosing.end)
        && verify_guard(&lines, &pairs, pair, &options).is_some_and(|proof| proof.blocks == 1)
    {
        LineRange {
            start: enclosing.start + 1,
            end: enclosing.end + 1,
        }
    } else {
        range
    }
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    condition: Option<&Condition>,
) -> Result<ConditionalEdit, String> {
    if let Some(Condition::SingleLine(guard)) = condition {
        let document = asciidoc_html5::load_with(source, &preview_options());
        let locations = SourceLocations::new(&document, source);
        let (block, range) = selected(&document, &locations, line)?;
        if !matches!(block, Block::Simple(_)) || range.start != range.end {
            return Err("A single-line condition needs one standalone line of text.".into());
        }
        let lines: Vec<_> = source.split_inclusive('\n').collect();
        let (plain, line) = if enclosure(&lines, range).is_some() {
            let edit = apply_to_block(source, line, None)?;
            (
                Cow::Owned(edit.source),
                edit.focus_line
                    .ok_or("The line of text could not be located.")?,
            )
        } else {
            (Cow::Borrowed(source), range.start)
        };
        let lines: Vec<_> = plain.split_inclusive('\n').collect();
        let index = line - 1;
        let body = lines[index].trim_end_matches(['\r', '\n']);
        let written = write_line(&lines, index, Some(&guard.inline(body)?));
        let written_lines: Vec<_> = written.split_inclusive('\n').collect();
        if inspect_single_line(&written_lines, &guard_pairs(&written_lines), index).is_none() {
            return Err("This line cannot be guarded without changing neighboring content.".into());
        }
        return Ok(ConditionalEdit {
            source: written,
            focus_line: None,
        });
    }
    apply_to_block(source, line, condition)
}

fn apply_to_block(
    source: &str,
    line: usize,
    condition: Option<&Condition>,
) -> Result<ConditionalEdit, String> {
    let options = preview_options().source_locations(false);
    let document = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&document, source);
    let (block, range) = selected(&document, &locations, line)?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let boundaries = enclosure(&lines, range);
    let current = boundaries.as_ref().map(|existing| &existing.current);
    if condition == current {
        return Ok(ConditionalEdit {
            source: source.into(),
            focus_line: Some(line),
        });
    }

    let Some(condition) = condition else {
        let enabled_outline = outline(&document, &[]);
        let enabled_html = asciidoc_html5::convert_document_with(&document, &options);
        let edited = remove(&lines, boundaries.as_ref().expect("existing condition"));
        let after = asciidoc_html5::load_with(&edited, &options);
        if outline(&after, &[]) != enabled_outline
            || asciidoc_html5::convert_document_with(&after, &options) != enabled_html
        {
            return Err("Removing the condition would change surrounding content.".into());
        }
        return Ok(ConditionalEdit {
            source: edited,
            focus_line: Some(line - 1),
        });
    };

    let with = |open: &str, close: &str| match &boundaries {
        Some(existing) => replace(&lines, existing, open, close),
        None => wrap_lines(&lines, range, open, close),
    };
    verify_wrapper(
        &document,
        &options,
        &[block],
        with,
        condition,
        boundaries
            .as_ref()
            .is_some_and(|existing| existing.named_close),
        line + usize::from(boundaries.is_none()),
    )
}

pub(crate) fn apply_to_group(
    source: &str,
    first_line: usize,
    last_line: usize,
    condition: &Condition,
) -> Result<ConditionalEdit, String> {
    let (first_line, last_line) = (first_line.min(last_line), first_line.max(last_line));
    let no_group = || "Select neighboring blocks at the same level to add a condition.".to_owned();
    if first_line == last_line {
        return Err(no_group());
    }
    if matches!(condition, Condition::SingleLine(_)) {
        return Err("Choose a block condition for a group of blocks.".into());
    }
    let options = preview_options().source_locations(false);
    let document = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&document, source);
    let (first, start) = selected(&document, &locations, first_line)?;
    let (last, end) = selected(&document, &locations, last_line)?;
    let blocks = neighboring_blocks(document.child_blocks(), first, last).ok_or_else(no_group)?;
    let ranges = blocks
        .iter()
        .map(|block| {
            if !conditionable(block)
                || block
                    .descendant_blocks()
                    .any(|child| matches!(child, Block::DocumentAttribute(_)))
            {
                return None;
            }
            locations.range(block.span())
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("A selected block contains content that affects the rest of the document.")?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    // A selected, visible inner group retains both of its own delimiters.
    // Never capture an invisible branch, a partial group or a directive
    // that changes the document outside this selection.
    let mut range = LineRange {
        start: start.start,
        end: end.end,
    };
    let pairs = guard_pairs(&lines);
    let mut boundaries = std::collections::HashSet::new();
    for pair in &pairs {
        let open = pair.start + 1;
        let close = pair.end + 1;
        if close < range.start || open > range.end || (open < range.start && close > range.end) {
            continue;
        }
        if !ranges
            .iter()
            .any(|block| open < block.start && block.end < close)
            || verify_guard(&lines, &pairs, pair, &options).is_none()
        {
            return Err("Select all visible blocks inside each existing condition.".into());
        }
        if open < range.start {
            if !lines[open..range.start - 1]
                .iter()
                .all(|line| line.trim().is_empty())
            {
                return Err("The selection starts inside another condition.".into());
            }
            range.start = open;
        }
        if close > range.end {
            if !lines[range.end..close - 1]
                .iter()
                .all(|line| line.trim().is_empty())
            {
                return Err("The selection ends inside another condition.".into());
            }
            range.end = close;
        }
        boundaries.extend([open, close]);
    }
    for pair in ranges.windows(2) {
        let gap = lines
            .get(pair[0].end..pair[1].start - 1)
            .ok_or_else(no_group)?;
        if gap.iter().enumerate().any(|(index, line)| {
            !line.trim().is_empty()
                && !line.starts_with("// ")
                && !boundaries.contains(&(pair[0].end + index + 1))
        }) {
            return Err("A separate directive lies between the selected blocks.".into());
        }
    }
    let with = |open: &str, close: &str| wrap_lines(&lines, range, open, close);
    verify_wrapper(
        &document,
        &options,
        &blocks,
        with,
        condition,
        false,
        first_line + 1,
    )
}

fn neighboring_blocks<'a>(
    siblings: impl Iterator<Item = &'a Block<'a>>,
    first: &Block<'_>,
    last: &Block<'_>,
) -> Option<Vec<&'a Block<'a>>> {
    let mut group = Vec::new();
    for block in siblings {
        if std::ptr::eq(block, first) || !group.is_empty() {
            group.push(block);
            if std::ptr::eq(block, last) {
                return (group.len() > 1).then_some(group);
            }
        } else if let Some(group) = neighboring_blocks(block.child_blocks(), first, last) {
            return Some(group);
        }
    }
    None
}

fn verify_wrapper(
    document: &Document<'_>,
    options: &asciidoc_html5::Options,
    blocks: &[&Block<'_>],
    with: impl Fn(&str, &str) -> String,
    condition: &Condition,
    named_close: bool,
    focus: usize,
) -> Result<ConditionalEdit, String> {
    let (opener, closer) = condition.delimiters(named_close)?;
    let enabled_outline = outline(document, &[]);
    let enabled_html = asciidoc_html5::convert_document_with(document, options);
    let target = if blocks.len() == 1 {
        "this block"
    } else {
        "these blocks"
    };

    // Exercise both parser branches even if the currently selected settings
    // show only one. Compare the structure and the enabled rendering.
    let enabled_source = with("ifeval::[1 == 1]", "endif::[]");
    let enabled = asciidoc_html5::load_with(&enabled_source, options);
    if outline(&enabled, &[]) != enabled_outline
        || asciidoc_html5::convert_document_with(&enabled, options) != enabled_html
    {
        return Err(format!(
            "The opening and closing lines cannot safely surround {target}."
        ));
    }
    let hidden_source = with("ifeval::[1 == 0]", "endif::[]");
    let hidden = asciidoc_html5::load_with(&hidden_source, options);
    let hidden_outline = outline(&hidden, &[]);
    if hidden_outline != outline(document, blocks) {
        return Err(format!(
            "Hiding {target} would change the structure of surrounding content."
        ));
    }
    let hidden_html = asciidoc_html5::convert_document_with(&hidden, options);
    if let Some(id) = broken_target(document, &hidden, &enabled_html, &hidden_html) {
        return Err(format!("Hiding {target} would break a link to “{id}”."));
    }
    let edited = with(&opener, &closer);
    let actual = asciidoc_html5::load_with(&edited, options);
    let rendered = asciidoc_html5::convert_document_with(&actual, options);
    let actual_outline = outline(&actual, &[]);
    let focus_line = if actual_outline == enabled_outline && rendered == enabled_html {
        Some(focus)
    } else if actual_outline == hidden_outline && rendered == hidden_html {
        None
    } else {
        return Err("The document did not recognize the requested condition.".into());
    };
    Ok(ConditionalEdit {
        source: edited,
        focus_line,
    })
}

pub(crate) struct InactiveCondition {
    pub(crate) opening_line: usize,
    pub(crate) condition: Condition,
    pub(crate) label: String,
}

pub(crate) enum GuardAction {
    Move(BlockDirection),
    Delete,
}

pub(crate) fn organize_guard(
    source: &str,
    opening_line: usize,
    action: GuardAction,
) -> Result<String, String> {
    const BOUNDARY: &str = "This condition could not be located around complete blocks.";
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let pairs = guard_pairs(&lines);
    let options = preview_options().source_locations(false);
    let opening = opening_line.checked_sub(1).ok_or(BOUNDARY)?;
    if matches!(action, GuardAction::Delete)
        && inspect_single_line(&lines, &pairs, opening).is_some()
    {
        return Ok(write_line(&lines, opening, None));
    }
    let target = pairs
        .iter()
        .find(|pair| pair.start == opening)
        .ok_or(BOUNDARY)?;
    let probe = verify_guard(&lines, &pairs, target, &options).ok_or(BOUNDARY)?;
    let context_lines: Vec<_> = probe.context.split_inclusive('\n').collect();
    let range = LineRange {
        start: opening_line,
        end: target.end + 1,
    };
    let GuardAction::Move(direction) = action else {
        let trailing_separator = lines
            .get(range.end)
            .is_some_and(|line| *line == line_ending(line));
        let end = range.end + usize::from(trailing_separator);
        let erase =
            |lines: &[&str]| [lines[..range.start - 1].concat(), lines[end..].concat()].concat();
        let without = erase(&context_lines);
        if asciidoc_html5::convert_with(&without, &options) != probe.hidden_html {
            return Err("Deleting this condition would change surrounding content.".into());
        }
        return Ok(erase(&lines));
    };
    let adjacent_line = match direction {
        BlockDirection::Up => (0..target.start)
            .rev()
            .find(|&index| !lines[index].trim().is_empty()),
        BlockDirection::Down => {
            (target.end + 1..lines.len()).find(|&index| !lines[index].trim().is_empty())
        }
    };
    if adjacent_line.is_some_and(|index| lines[index].trim_start().starts_with("//")) {
        return Err("A comment lies between these blocks. Its position has been preserved.".into());
    }
    let adjacent = adjacent_line.and_then(|index| {
        pairs.iter().find(|pair| match direction {
            BlockDirection::Up => pair.end == index,
            BlockDirection::Down => pair.start == index,
        })
    });
    let guarded = |pair: &Enclosure, proof: &GuardProbe| GuardedBlocks {
        lines: LineRange {
            start: pair.start + 1,
            end: pair.end + 1,
        },
        first_block: proof.first_line,
        count: proof.blocks,
    };
    let group = guarded(target, &probe);
    let activate = |lines: &[&str], pair: &Enclosure, active| {
        let open = if active {
            "ifeval::[1 == 1]"
        } else {
            "ifeval::[1 == 0]"
        };
        replace(lines, pair, open, "endif::[]")
    };
    let Some(adjacent) = adjacent else {
        let enabled = activate(&context_lines, target, true);
        let disabled = activate(&context_lines, target, false);
        return block_edit::move_conditional_group(
            source,
            &enabled,
            &[disabled],
            group,
            None,
            direction,
        );
    };
    let adjacent_proof = verify_guard(&lines, &pairs, adjacent, &options).ok_or(BOUNDARY)?;
    let context = context_with_guards(&lines, &pairs, |pair| {
        related_guards(pair, target) || related_guards(pair, adjacent)
    });
    let context_lines: Vec<_> = context.split_inclusive('\n').collect();
    let variant = |show_group, show_adjacent| {
        let first = activate(&context_lines, target, show_group);
        let first_lines: Vec<_> = first.split_inclusive('\n').collect();
        activate(&first_lines, adjacent, show_adjacent)
    };
    let enabled = variant(true, true);
    let hidden = [
        variant(false, false),
        variant(false, true),
        variant(true, false),
    ];
    block_edit::move_conditional_group(
        source,
        &enabled,
        &hidden,
        group,
        Some(guarded(adjacent, &adjacent_proof)),
        direction,
    )
}

pub(crate) fn variant_attributes(source: &str) -> Vec<String> {
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let mut names = std::collections::BTreeSet::new();
    let mut collect = |condition: Condition| match condition {
        Condition::Attributes(guard) | Condition::SingleLine(guard) => {
            names.extend(
                guard
                    .attributes
                    .into_iter()
                    .map(|name| name.to_ascii_lowercase()),
            );
        }
        Condition::Comparison(comparison) => {
            for operand in [comparison.left, comparison.right] {
                if let Operand::Attribute(name) = operand {
                    names.insert(name.to_ascii_lowercase());
                }
            }
        }
    };
    for pair in guard_pairs(&lines) {
        collect(pair.current);
    }
    for line in lines {
        if let Some((guard, _)) = Condition::parse_single_line(line) {
            collect(Condition::SingleLine(guard));
        }
    }
    names.into_iter().collect()
}

pub(crate) fn inactive_conditions(source: &str) -> Vec<InactiveCondition> {
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let options = preview_options().source_locations(false);
    let pairs = guard_pairs(&lines);
    let mut entries: Vec<_> = pairs
        .iter()
        .filter_map(|pair| {
            let probe = verify_guard(&lines, &pairs, pair, &options)?;
            Some(InactiveCondition {
                opening_line: pair.start + 1,
                condition: pair.current.clone(),
                label: probe.label,
            })
        })
        .collect();
    entries.extend(lines.iter().enumerate().filter_map(|(index, _)| {
        let line = inspect_single_line(&lines, &pairs, index)?;
        Some(InactiveCondition {
            opening_line: index + 1,
            condition: Condition::SingleLine(line.guard),
            label: line.label,
        })
    }));
    entries.sort_by_key(|entry| entry.opening_line);
    let label_counts =
        entries
            .iter()
            .fold(std::collections::HashMap::new(), |mut counts, entry| {
                *counts.entry(entry.label.clone()).or_insert(0_u32) += 1;
                counts
            });
    for entry in &mut entries {
        if label_counts
            .get(&entry.label)
            .is_some_and(|count| *count > 1)
        {
            let category = match &entry.condition {
                Condition::Attributes(guard) | Condition::SingleLine(guard) => {
                    guard.attributes.join(", ")
                }
                Condition::Comparison(_) => "comparison".into(),
            };
            entry.label = format!("{} · {category}, line {}", entry.label, entry.opening_line);
        }
    }
    entries
}

pub(crate) fn apply_inactive(
    source: &str,
    opening_line: usize,
    condition: Option<&Condition>,
) -> Result<ConditionalEdit, String> {
    let opening = opening_line
        .checked_sub(1)
        .ok_or("Choose a condition first.")?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let pairs = guard_pairs(&lines);
    if let Some(line) = inspect_single_line(&lines, &pairs, opening) {
        return revise_single_line(source, &lines, opening, &line, condition);
    }

    let options = preview_options().source_locations(false);
    let stale = || "This condition could not be located around a complete block.".to_string();
    let target = pairs
        .iter()
        .find(|pair| pair.start == opening)
        .ok_or_else(stale)?;
    let probe = verify_guard(&lines, &pairs, target, &options).ok_or_else(stale)?;
    if condition == Some(&target.current) {
        return Ok(ConditionalEdit {
            source: source.into(),
            focus_line: None,
        });
    }
    if matches!(condition, Some(Condition::SingleLine(_))) {
        if probe.blocks != 1 {
            return Err("A single-line condition needs one standalone line of text.".into());
        }
        let plain = remove(&lines, target);
        return apply(&plain, probe.first_line - 1, condition);
    }
    let changes = condition
        .map(|condition| condition.delimiters(target.named_close))
        .transpose()?;
    let edit = |lines: &[&str]| match &changes {
        Some((open, close)) => replace(lines, target, open, close),
        None => remove(lines, target),
    };
    let context_lines: Vec<_> = probe.context.split_inclusive('\n').collect();
    let validated = asciidoc_html5::convert_with(&edit(&context_lines), &options);
    if validated != probe.enabled_html && (condition.is_none() || validated != probe.hidden_html) {
        return Err("The requested condition would affect content outside its own branch.".into());
    }
    let edited = edit(&lines);

    // Check the effect with the authored values of neighboring guards
    // restored. Inactive ancestors can keep both branches hidden.
    let enabled = replace(&lines, target, "ifeval::[1 == 1]", "endif::[]");
    let hidden = replace(&lines, target, "ifeval::[1 == 0]", "endif::[]");
    let enabled = asciidoc_html5::convert_with(&enabled, &options);
    let hidden = asciidoc_html5::convert_with(&hidden, &options);
    let actual = asciidoc_html5::convert_with(&edited, &options);
    if actual != enabled && (condition.is_none() || actual != hidden) {
        return Err("Changing the condition would affect content outside its own branch.".into());
    }
    let focus_line = (actual == enabled && enabled != hidden)
        .then_some(probe.first_line - usize::from(condition.is_none()));
    Ok(ConditionalEdit {
        source: edited,
        focus_line,
    })
}

struct SingleLine {
    guard: AttributeCondition,
    content: String,
    context: String,
    enabled_html: String,
    hidden_html: String,
    label: String,
    paragraph_start: Option<usize>,
}

fn inspect_single_line(lines: &[&str], pairs: &[Enclosure], index: usize) -> Option<SingleLine> {
    let (guard, content) = Condition::parse_single_line(lines.get(index)?)?;
    let enabled_context =
        context_with_guards(lines, pairs, |pair| pair.start < index && index < pair.end);
    let context_lines: Vec<_> = enabled_context.split_inclusive('\n').collect();
    let plain = write_line(&context_lines, index, Some(content));
    let hidden_source = write_line(&context_lines, index, None);
    let options = preview_options().source_locations(false);
    let enabled = asciidoc_html5::load_with(&plain, &options);
    let hidden = asciidoc_html5::load_with(&hidden_source, &options);
    let locations = SourceLocations::new(&enabled, &plain);
    let line = index + 1;
    let (label, paragraph_start) = if let Ok((block, range)) = selected(&enabled, &locations, line)
        && matches!(block, Block::Simple(_))
        && range.start == line
        && range.end == line
        && outline(&enabled, &[block]) == outline(&hidden, &[])
    {
        (block_label(block), None)
    } else {
        let hidden_locations = SourceLocations::new(&hidden, &hidden_source);
        let paragraph_start =
            shared_paragraph_start(&enabled, &locations, &hidden, &hidden_locations, line)?;
        (clipped_label(content.trim()), Some(paragraph_start))
    };
    let enabled_html = asciidoc_html5::convert_document_with(&enabled, &options);
    let hidden_html = asciidoc_html5::convert_document_with(&hidden, &options);
    if enabled_html == hidden_html
        || broken_target(&enabled, &hidden, &enabled_html, &hidden_html).is_some()
        || block_edit::broken_footnote(&enabled, &hidden).is_some()
    {
        return None;
    }
    let actual = asciidoc_html5::load_with(&enabled_context, &options);
    let actual_html = asciidoc_html5::convert_document_with(&actual, &options);
    if actual_html != enabled_html && actual_html != hidden_html {
        return None;
    }
    Some(SingleLine {
        guard,
        content: content.into(),
        label,
        paragraph_start,
        context: enabled_context,
        enabled_html,
        hidden_html,
    })
}

fn shared_paragraph_start(
    enabled: &Document<'_>,
    enabled_locations: &SourceLocations<'_>,
    hidden: &Document<'_>,
    hidden_locations: &SourceLocations<'_>,
    line: usize,
) -> Option<usize> {
    let (before, before_text, mapped) = paragraph_containing(enabled, enabled_locations, line)?;
    let offset = mapped.iter().position(|&physical| physical == Some(line))?;
    let anchor = mapped
        .iter()
        .flatten()
        .copied()
        .find(|&physical| physical != line)?;
    let hidden_anchor = anchor - usize::from(anchor > line);
    let (after, after_text, hidden_map) =
        paragraph_containing(hidden, hidden_locations, hidden_anchor)?;
    // The remaining lines must belong to the same paragraph in the disabled
    // branch. Compare the owner independently of the rest of the document.
    let other_positions = mapped
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != offset)
        .map(|(_, physical)| physical.map(|physical| physical - usize::from(physical > line)));
    let other_text = before_text
        .lines()
        .enumerate()
        .filter_map(|(index, text)| (index != offset).then_some(text));
    if !other_positions.eq(hidden_map)
        || !other_text.eq(after_text.lines())
        || before.id() != after.id()
        || before.resolved_style() != after.resolved_style()
        || outline(enabled, &[before]) != outline(hidden, &[after])
    {
        return None;
    }
    mapped.first().copied().flatten().or(Some(anchor))
}

fn paragraph_containing<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    physical: usize,
) -> Option<(&'a Block<'a>, &'a str, Vec<Option<usize>>)> {
    let root = document.span();
    let selector = BlockSelector::new().traverse_documents(true);
    let mut matches = document.find_blocks(&selector).filter_map(|block| {
        let Block::Simple(simple) = block else {
            return None;
        };
        if simple.style() != SimpleBlockStyle::Paragraph {
            return None;
        }
        let span = simple.content().original();
        let offset = span.byte_offset().checked_sub(root.byte_offset())?;
        let text = span.data();
        if !std::ptr::eq(root.data().get(offset..offset + text.len())?, text) {
            return None;
        }
        let positions: Vec<_> = text
            .lines()
            .enumerate()
            .map(|(index, _)| locations.line(span.line() + index))
            .collect();
        positions
            .contains(&Some(physical))
            .then_some((block, text, positions))
    });
    let owner = matches.next()?;
    matches.next().is_none().then_some(owner)
}

fn revise_single_line(
    source: &str,
    lines: &[&str],
    index: usize,
    line: &SingleLine,
    condition: Option<&Condition>,
) -> Result<ConditionalEdit, String> {
    let rewrite = match condition {
        None => SingleLineRewrite::Plain,
        Some(Condition::SingleLine(guard)) if *guard == line.guard => {
            return Ok(ConditionalEdit {
                source: source.into(),
                focus_line: None,
            });
        }
        Some(Condition::SingleLine(guard)) => {
            SingleLineRewrite::Inline(guard.inline(&line.content)?)
        }
        Some(condition) => {
            if line.paragraph_start.is_some() {
                return Err("This condition is part of a paragraph. Keep the single-line condition to preserve neighboring text.".into());
            }
            let (open, close) = condition.delimiters(false)?;
            SingleLineRewrite::Block(open, close)
        }
    };
    let line_number = index + 1;
    let edit = |lines: &[&str]| match &rewrite {
        SingleLineRewrite::Plain => write_line(lines, index, Some(&line.content)),
        SingleLineRewrite::Inline(encoded) => write_line(lines, index, Some(encoded)),
        SingleLineRewrite::Block(open, close) => {
            let plain = write_line(lines, index, Some(&line.content));
            let plain_lines: Vec<_> = plain.split_inclusive('\n').collect();
            wrap_lines(
                &plain_lines,
                LineRange {
                    start: line_number,
                    end: line_number,
                },
                open,
                close,
            )
        }
    };
    let options = preview_options().source_locations(false);
    let render = |source: &str| asciidoc_html5::convert_with(source, &options);
    let context: Vec<_> = line.context.split_inclusive('\n').collect();
    let validated = render(&edit(&context));
    if validated != line.enabled_html && (condition.is_none() || validated != line.hidden_html) {
        return Err("The requested condition would affect content outside its own line.".into());
    }
    let edited = edit(lines);
    let enabled = render(&write_line(lines, index, Some(&line.content)));
    let hidden = render(&write_line(lines, index, None));
    let actual = render(&edited);
    if actual != enabled && (condition.is_none() || actual != hidden) {
        return Err("Changing the condition would affect content outside its own line.".into());
    }
    let focus_line = (actual == enabled
        && enabled != hidden
        && !matches!(&rewrite, SingleLineRewrite::Inline(_)))
    .then_some(line.paragraph_start.unwrap_or_else(|| {
        line_number + usize::from(matches!(&rewrite, SingleLineRewrite::Block(..)))
    }));
    Ok(ConditionalEdit {
        source: edited,
        focus_line,
    })
}

enum SingleLineRewrite {
    Plain,
    Inline(String),
    Block(String, String),
}

fn write_line(lines: &[&str], index: usize, replacement: Option<&str>) -> String {
    let mut edited = lines[..index].concat();
    if let Some(replacement) = replacement {
        edited.push_str(replacement);
        edited.push_str(line_ending(lines[index]));
    }
    edited.extend(lines[index + 1..].iter().copied());
    edited
}

fn guard_pairs(lines: &[&str]) -> Vec<Enclosure> {
    let mut pairs = Vec::new();
    let mut stack = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some((keyword, target, content)) = directive_parts(line) else {
            continue;
        };
        match keyword {
            "ifdef" | "ifndef" if !target.is_empty() && content.is_empty() => {
                stack.push((index, target));
            }
            "ifeval" if target.is_empty() && !content.is_empty() => {
                stack.push((index, target));
            }
            "endif" if content.is_empty() => {
                if let Some(&(start, opening)) = stack.last()
                    && (target.is_empty() || opening == target)
                {
                    stack.pop();
                    if let Some((current, _)) = Condition::parse(lines[start]) {
                        pairs.push(Enclosure {
                            start,
                            end: index,
                            current,
                            named_close: !target.is_empty(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    pairs
}

pub(crate) fn guard_closes_between(source: &str, contained: usize, following: usize) -> bool {
    let lines: Vec<_> = source
        .lines()
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect();
    guard_pairs(&lines).iter().any(|pair| {
        pair.start + 1 < contained && contained < pair.end + 1 && pair.end + 1 < following
    })
}

struct GuardProbe {
    first_line: usize,
    blocks: usize,
    context: String,
    enabled_html: String,
    hidden_html: String,
    label: String,
}

fn related_guards(pair: &Enclosure, target: &Enclosure) -> bool {
    let ancestor = pair.start < target.start && target.end < pair.end;
    let child = target.start < pair.start && pair.end < target.end;
    ancestor || child
}

fn verify_guard(
    lines: &[&str],
    pairs: &[Enclosure],
    target: &Enclosure,
    options: &asciidoc_html5::Options,
) -> Option<GuardProbe> {
    let context = context_with_guards(lines, pairs, |pair| related_guards(pair, target));
    let context_lines: Vec<_> = context.split_inclusive('\n').collect();
    let enabled_source = replace(&context_lines, target, "ifeval::[1 == 1]", "endif::[]");
    let hidden_source = replace(&context_lines, target, "ifeval::[1 == 0]", "endif::[]");
    let enabled = asciidoc_html5::load_with(&enabled_source, options);
    let hidden = asciidoc_html5::load_with(&hidden_source, options);
    let locations = SourceLocations::new(&enabled, &enabled_source);
    let mut owned = Vec::new();
    collect_owned_blocks(enabled.child_blocks(), &locations, target, &mut owned);
    let (first, range) = *owned.first()?;
    if owned.iter().any(|(block, _)| {
        block
            .descendant_blocks()
            .any(|child| matches!(child, Block::DocumentAttribute(_)))
    }) {
        return None;
    }
    let visible_lines = enabled
        .span()
        .data()
        .lines()
        .enumerate()
        .filter_map(|(index, parsed)| {
            (!parsed.trim().is_empty())
                .then(|| locations.line(index + 1))
                .flatten()
        })
        .filter(|line| target.start + 1 < *line && *line <= target.end);
    if !visible_lines.into_iter().all(|line| {
        owned
            .iter()
            .any(|(_, range)| range.start <= line && line <= range.end)
    }) {
        return None;
    }
    let omitted: Vec<_> = owned.iter().map(|(block, _)| *block).collect();
    if outline(&enabled, &omitted) != outline(&hidden, &[]) {
        return None;
    }
    let enabled_html = asciidoc_html5::convert_document_with(&enabled, options);
    let hidden_html = asciidoc_html5::convert_document_with(&hidden, options);
    if enabled_html == hidden_html
        || broken_target(&enabled, &hidden, &enabled_html, &hidden_html).is_some()
        || block_edit::broken_footnote(&enabled, &hidden).is_some()
    {
        return None;
    }
    let blocks = owned.len();
    let mut label = block_label(first);
    match blocks {
        1 => {}
        2 => label.push_str(" and 1 other block"),
        _ => label.push_str(&format!(" and {} other blocks", blocks - 1)),
    }
    Some(GuardProbe {
        first_line: range.start,
        blocks,
        context,
        enabled_html,
        hidden_html,
        label,
    })
}

fn context_with_guards(
    lines: &[&str],
    pairs: &[Enclosure],
    enable: impl Fn(&Enclosure) -> bool,
) -> String {
    let mut context: Vec<_> = lines.iter().map(|line| Cow::Borrowed(*line)).collect();
    for pair in pairs.iter().filter(|pair| enable(pair)) {
        context[pair.start] = Cow::Owned(format!(
            "ifeval::[1 == 1]{}",
            line_ending(lines[pair.start])
        ));
        context[pair.end] = Cow::Owned(format!("endif::[]{}", line_ending(lines[pair.end])));
    }
    context.concat()
}

fn collect_owned_blocks<'a>(
    blocks: impl Iterator<Item = &'a Block<'a>>,
    locations: &SourceLocations<'_>,
    target: &Enclosure,
    owned: &mut Vec<(&'a Block<'a>, LineRange)>,
) {
    for block in blocks {
        if conditionable(block)
            && block.span().col() == 1
            && let Some(range) = locations.range(block.span())
            && target.start + 1 < range.start
            && range.end <= target.end
        {
            owned.push((block, range));
        } else {
            collect_owned_blocks(block.child_blocks(), locations, target, owned);
        }
    }
}

fn block_label(block: &Block<'_>) -> String {
    let title = match block {
        Block::Section(section) => Some(section.section_title_source()),
        _ => block.title_source(),
    };
    let excerpt = block.span().data().lines().map(str::trim).find(|line| {
        !(line.is_empty()
            || source::is_delimiter(line)
            || line.starts_with('[') && line.ends_with(']'))
    });
    let context = block.resolved_context();
    let label = title
        .map(|title| title.data().trim())
        .or_else(|| {
            excerpt.map(|line| {
                source::list_marker(line).map_or(line, |marker| line[marker.len()..].trim_start())
            })
        })
        .unwrap_or(context.as_ref());
    clipped_label(label)
}

fn clipped_label(label: &str) -> String {
    let mut characters = label.chars();
    let mut clipped: String = characters.by_ref().take(80).collect();
    if characters.next().is_some() {
        clipped.push('…');
    }
    clipped
}

fn selected<'a>(
    document: &'a Document<'a>,
    locations: &SourceLocations<'_>,
    line: usize,
) -> Result<(&'a Block<'a>, LineRange), String> {
    let mut matching = Vec::new();
    candidates(document.child_blocks(), locations, line, &mut matching);
    let [(block, range)] = matching[..] else {
        return Err("Select an entire block in this document to edit its condition.".into());
    };
    if block
        .descendant_blocks()
        .any(|child| matches!(child, Block::DocumentAttribute(_)))
    {
        return Err("This block contains a document attribute that affects other content.".into());
    }
    Ok((block, range))
}

fn is_callout(block: &Block<'_>) -> bool {
    matches!(block, Block::List(list) if list.type_() == ListType::Callout)
}

fn conditionable(block: &Block<'_>) -> bool {
    matches!(
        block,
        Block::Simple(_)
            | Block::RawDelimited(_)
            | Block::Section(_)
            | Block::Break(_)
            | Block::List(_)
            | Block::Table(_)
            | Block::Media(_)
            | Block::Quote(_)
            | Block::Admonition(_)
            | Block::CompoundDelimited(_)
            | Block::Toc(_)
    ) && !is_callout(block)
}

fn candidates<'a>(
    blocks: impl Iterator<Item = &'a Block<'a>>,
    locations: &SourceLocations<'_>,
    line: usize,
    matching: &mut Vec<(&'a Block<'a>, LineRange)>,
) {
    let mut blocks = blocks.peekable();
    while let Some(block) = blocks.next() {
        let supported =
            conditionable(block) && !blocks.peek().is_some_and(|block| is_callout(block));
        if supported
            && block.span().col() == 1
            && let Some(range) = locations.range(block.span())
        {
            let focus = match block {
                Block::Simple(simple) => simple.content().original(),
                Block::RawDelimited(raw) => raw.content().original(),
                Block::Section(section) => section.section_title_source(),
                Block::List(list) => list
                    .child_blocks()
                    .find_map(|child| match child {
                        Block::ListItem(item) => Some(item.list_item_marker().span()),
                        _ => None,
                    })
                    .unwrap_or_else(|| block.span()),
                _ => block.span(),
            };
            // The parser can attach review comments to the beginning of
            // a paragraph. Its canvas caret is on the first visible line.
            let visible = focus
                .data()
                .lines()
                .take_while(|line| line.starts_with("//") && !line.starts_with("///"))
                .count();
            if line == range.start
                || locations
                    .range(focus)
                    .is_some_and(|focus| focus.start == line || focus.start + visible == line)
            {
                matching.push((block, range));
            }
        }
        if matches!(
            block,
            Block::Preamble(_)
                | Block::Section(_)
                | Block::Quote(_)
                | Block::Admonition(_)
                | Block::CompoundDelimited(_)
        ) {
            candidates(block.child_blocks(), locations, line, matching);
        }
    }
}

struct Enclosure {
    start: usize,
    end: usize,
    current: Condition,
    named_close: bool,
}

fn enclosure(lines: &[&str], block: LineRange) -> Option<Enclosure> {
    let start = (0..block.start.checked_sub(1)?)
        .rev()
        .find(|&index| !lines[index].trim().is_empty())?;
    let end = (block.end..lines.len()).find(|&index| !lines[index].trim().is_empty())?;
    let (current, target) = Condition::parse(lines[start])?;
    let close = lines[end]
        .trim_end()
        .strip_prefix("endif::")?
        .strip_suffix("[]")?;
    if !close.is_empty() && close != target {
        return None;
    }
    Some(Enclosure {
        start,
        end,
        current,
        named_close: !close.is_empty(),
    })
}

fn line_ending(line: &str) -> &str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

pub(crate) fn wrap_lines(lines: &[&str], block: LineRange, open: &str, close: &str) -> String {
    let start = block.start - 1;
    let end = block.end;
    let mut edited = lines[..start].concat();
    let tail = line_ending(lines[end - 1]);
    let nearby = start
        .checked_sub(1)
        .map_or("", |index| line_ending(lines[index]));
    let ending = [line_ending(lines[start]), tail, nearby, "\n"]
        .into_iter()
        .find(|ending| !ending.is_empty())
        .unwrap();
    edited.push_str(open);
    edited.push_str(ending);
    edited.extend(lines[start..end].iter().copied());
    if tail.is_empty() {
        edited.push_str(ending);
    }
    edited.push_str(close);
    edited.push_str(tail);
    edited.extend(lines[end..].iter().copied());
    edited
}

fn replace(lines: &[&str], existing: &Enclosure, open: &str, close: &str) -> String {
    let mut edited = lines[..existing.start].concat();
    edited.push_str(open);
    edited.push_str(&lines[existing.start][lines[existing.start].trim_end().len()..]);
    edited.extend(lines[existing.start + 1..existing.end].iter().copied());
    edited.push_str(close);
    edited.push_str(&lines[existing.end][lines[existing.end].trim_end().len()..]);
    edited.extend(lines[existing.end + 1..].iter().copied());
    edited
}

fn remove(lines: &[&str], existing: &Enclosure) -> String {
    let mut edited = lines[..existing.start].concat();
    edited.extend(lines[existing.start + 1..existing.end].iter().copied());
    let terminal = line_ending(lines[existing.end]);
    if terminal.is_empty() && existing.end == lines.len() - 1 {
        edited.truncate(edited.len() - line_ending(&edited).len());
    }
    edited.extend(lines[existing.end + 1..].iter().copied());
    edited
}

#[derive(PartialEq)]
struct Shape<'a> {
    depth: usize,
    context: CowStr<'a>,
    style: Option<&'a str>,
    id: Option<&'a str>,
    text: Option<Cow<'a, str>>,
}

fn outline<'a>(document: &'a Document<'a>, omitted: &[&Block<'_>]) -> Vec<Shape<'a>> {
    fn collect<'a>(
        blocks: impl Iterator<Item = &'a Block<'a>>,
        omitted: &[&Block<'_>],
        depth: usize,
        result: &mut Vec<Shape<'a>>,
    ) {
        for block in blocks {
            if omitted.iter().any(|omitted| std::ptr::eq(block, *omitted)) {
                continue;
            }
            if matches!(block, Block::Preamble(_)) {
                collect(block.child_blocks(), omitted, depth, result);
                continue;
            }
            let text = match block {
                Block::Section(section) => Some(section.section_title_source().data()),
                Block::Quote(_)
                | Block::CompoundDelimited(_)
                | Block::Admonition(_)
                | Block::List(_) => None,
                _ => Some(block.span().data().trim_end()),
            };
            result.push(Shape {
                depth,
                context: block.resolved_context(),
                style: block.resolved_style(),
                id: block.id(),
                // Preprocessing can normalize input to LF. Compare the
                // parser's structure independently of the original endings.
                text: text.map(|text| {
                    if text.contains("\r\n") {
                        Cow::Owned(text.replace("\r\n", "\n"))
                    } else {
                        Cow::Borrowed(text)
                    }
                }),
            });
            collect(block.child_blocks(), omitted, depth + 1, result);
        }
    }
    let mut result = Vec::new();
    collect(document.child_blocks(), omitted, 0, &mut result);
    result
}

#[component]
pub(crate) fn ConditionalPanel(
    initial: Option<Condition>,
    apply: Callback<Option<Condition>, Result<(), String>>,
    cancel: Callback<()>,
    #[prop(optional)] group: bool,
) -> impl IntoView {
    let existing = initial.is_some();
    let (initial_type, guard, comparison) = match initial.unwrap_or_default() {
        Condition::Attributes(guard) => ("presence", guard, Comparison::default()),
        Condition::SingleLine(guard) => ("single-line", guard, Comparison::default()),
        Condition::Comparison(comparison) => {
            ("comparison", AttributeCondition::default(), comparison)
        }
    };
    let condition_type = RwSignal::new(initial_type.to_owned());
    let when = RwSignal::new(guard.when);
    let matches = RwSignal::new(guard.matches);
    let attributes = RwSignal::new(guard.attributes.join(", "));
    let kind = RwSignal::new(comparison.kind);
    let left = RwSignal::new(comparison.left);
    let relation = RwSignal::new(comparison.relation);
    let right = RwSignal::new(comparison.right);
    let error = RwSignal::new(None::<String>);
    let submit = move |condition| match apply.run(condition) {
        Ok(()) => cancel.run(()),
        Err(message) => error.set(Some(message)),
    };
    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel image-panel" aria-label=tr("Content condition")
            on:submit=move |event| {
                event.prevent_default();
                let selected = condition_type.get_untracked();
                let condition = if selected == "comparison" {
                    Condition::Comparison(Comparison {
                        kind: kind.get_untracked(), left: left.get_untracked(),
                        relation: relation.get_untracked(), right: right.get_untracked(),
                    })
                } else {
                    let attributes = attributes.get_untracked().split(',')
                        .map(|name| name.trim().to_string()).collect::<Vec<_>>();
                    let matches = if attributes.len() > 1 { matches.get_untracked() } else { Match::Any };
                    let guard = AttributeCondition { when: when.get_untracked(), matches, attributes };
                    if selected == "single-line" { Condition::SingleLine(guard) } else { Condition::Attributes(guard) }
                };
                submit(Some(condition));
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <label>{tr("Condition type")}
                <select aria-label=tr("Condition type") prop:value=move || condition_type.get()
                    on:change=move |event| {
                        condition_type.set(event_target_value(&event));
                        error.set(None);
                    }>
                    <option value="presence">{tr("Block attribute condition")}</option>
                    {(!group).then(|| view! { <option value="single-line">{tr("Single-line attribute condition")}</option> })}
                    <option value="comparison">{tr("Compare values")}</option>
                </select>
            </label>
            <Show when=move || condition_type.get() != "comparison">
              <label>{tr("Include block")}
                <select aria-label=tr("Include block")
                    prop:value=move || if when.get() == When::Unset { "unset" } else { "set" }
                    on:change=move |event| {
                        when.set(if event_target_value(&event) == "unset" { When::Unset } else { When::Set });
                    }>
                    <option value="set">{tr("When the condition matches")}</option>
                    <option value="unset">{tr("Unless the condition matches")}</option>
                </select>
              </label>
              <label>{tr("Condition matches")}
                <select aria-label=tr("Condition matches")
                    prop:value=move || if matches.get() == Match::All { "all" } else { "any" }
                    on:change=move |event| {
                        matches.set(if event_target_value(&event) == "all" { Match::All } else { Match::Any });
                    }>
                    <option value="any">{tr("Any attribute is set")}</option>
                    <option value="all">{tr("All attributes are set")}</option>
                </select>
              </label>
              <label>{tr("Attributes")}
                <input type="text" autofocus placeholder="print, technician"
                    prop:value=move || attributes.get()
                    on:input=move |event| attributes.set(event_target_value(&event)) />
              </label>
            </Show>
            <Show when=move || condition_type.get() == "comparison">
              <label>{tr("Value type")}
                <select aria-label=tr("Value type") prop:value=move || match kind.get() {
                    ValueType::Text => "text", ValueType::Number => "number", ValueType::Boolean => "boolean",
                } on:change=move |event| {
                    kind.set(match event_target_value(&event).as_str() {
                        "number" => ValueType::Number,
                        "boolean" => ValueType::Boolean,
                        _ => ValueType::Text,
                    });
                }>
                    <option value="text">{tr("Text")}</option>
                    <option value="number">{tr("Number")}</option>
                    <option value="boolean">{tr("True or false")}</option>
                </select>
              </label>
              <OperandFields name="Left" operand=left kind />
              <label>{tr("Comparison")}
                <select aria-label=tr("Comparison") prop:value=move || Relation::OPTIONS.iter()
                    .find(|&&(op, _, _, _)| op == relation.get()).map_or("eq", |&(_, key, _, _)| key)
                    on:change=move |event| {
                        let value = event_target_value(&event);
                        if let Some(&(operator, _, _, _)) = Relation::OPTIONS.iter().find(|&&(_, key, _, _)| key == value) {
                            relation.set(operator);
                        }
                    }>
                    {Relation::OPTIONS.into_iter().map(|(_, key, _, label)| view! {
                        <option value=key>{ui(label)}</option>
                    }).collect_view()}
                </select>
              </label>
              <OperandFields name="Right" operand=right kind />
            </Show>
            <button type="submit" class="button">{tr("Apply condition")}</button>
            {existing.then(|| view! { <button type="button" class="button" on:click=move |_| submit(None)>{tr("Remove condition")}</button> })}
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[component]
fn OperandFields(
    name: &'static str,
    operand: RwSignal<Operand>,
    kind: RwSignal<ValueType>,
) -> impl IntoView {
    let attribute = move || matches!(operand.get(), Operand::Attribute(_));
    let bool_value = move || !attribute() && kind.get() == ValueType::Boolean;
    let value_label = move || crate::i18n::text(format!("{name} {}", if attribute() { "attribute" } else { "value" }));
    let value = move || match operand.get() {
        Operand::Attribute(value) | Operand::Value(value) => value,
    };
    let set_value = move |value| {
        operand.set(if attribute() {
            Operand::Attribute(value)
        } else {
            Operand::Value(value)
        });
    };
    view! {
        <label>{crate::i18n::ui(format!("{name} operand"))}
            <select aria-label=crate::i18n::ui(format!("{name} operand"))
                prop:value=move || if attribute() { "attribute" } else { "value" }
                on:change=move |event| {
                    operand.set(if event_target_value(&event) == "attribute" {
                        Operand::Attribute(String::new())
                    } else {
                        Operand::Value(String::new())
                    });
                }>
                <option value="attribute">{tr("Document attribute")}</option>
                <option value="value">{tr("Value")}</option>
            </select>
        </label>
        <label>{value_label}
            <Show when=bool_value fallback=move || view! {
                <input type="text" aria-label=value_label prop:value=value
                    on:input=move |event| set_value(event_target_value(&event)) />
            }>
                <select aria-label=value_label prop:value=value
                    on:change=move |event| set_value(event_target_value(&event))>
                    <option value="">{tr("Choose a value")}</option>
                    <option value="true">{tr("True")}</option>
                    <option value="false">{tr("False")}</option>
                </select>
            </Show>
        </label>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_only_a_single_condition_line_between_paragraph_lines() {
        let before = "= Guide\r\n:service:\r\n\r\nStart here. +\r\n";
        let guarded = "ifdef::service[Check the *pressure*.]\r\n";
        let after = "Continue to inspect the unit.  \r\n";
        let original = format!("{before}{guarded}{after}");
        assert_eq!(
            organize_guard(&original, 5, GuardAction::Delete).unwrap(),
            format!("{before}{after}")
        );
        let referenced = format!(
            "{before}ifdef::service[Check the pressure.footnote:meter[Use the calibrated gauge.]]\r\n{after}\r\nRepeat the reading.footnote:meter[]\r\n"
        );
        assert!(organize_guard(&referenced, 5, GuardAction::Delete).is_err());
    }

    #[test]
    fn moves_a_whole_hidden_group_and_preserves_its_crlf() {
        let before = "= Guide\r\n\r\nKeep this step.\r\n\r\n";
        let group = "ifdef::service[]\r\nFirst *optional* step.  \r\n\r\nSecond optional step.\r\nendif::service[]\r\n";
        let after = "Continue to inspect the unit.\r\n";
        let original = format!("{before}{group}\r\n{after}");
        let moved = organize_guard(&original, 5, GuardAction::Move(BlockDirection::Down)).unwrap();
        assert_eq!(moved, format!("{before}{after}\r\n{group}"));
        assert_eq!(
            organize_guard(&moved, 7, GuardAction::Move(BlockDirection::Up)).unwrap(),
            original
        );

        let independent = format!("{before}{group}\r\n// Independent note\r\n\r\n{after}");
        assert!(organize_guard(&independent, 5, GuardAction::Move(BlockDirection::Down)).is_err());
        assert_eq!(
            organize_guard(&original, 5, GuardAction::Delete).unwrap(),
            format!("{before}{after}")
        );
    }

    fn when_set(attribute: &str) -> Condition {
        Condition::Attributes(AttributeCondition {
            when: When::Set,
            matches: Match::Any,
            attributes: vec![attribute.into()],
        })
    }

    #[test]
    fn wraps_titled_prose_without_rewriting_surrounding_source() {
        let source = "= Guide\r\n:print-only:\r\n\r\nEarlier.  \r\n\r\n.Section note\r\n[.tip]\r\nTwo lines  \r\nof text.\r\n\r\nLater.\r\n";
        let condition = when_set("print-only");
        let edited = apply(source, 8, Some(&condition)).unwrap();
        assert_eq!(edited.focus_line, Some(9));
        assert_eq!(
            edited.source,
            source
                .replace(".Section note", "ifdef::print-only[]\r\n.Section note")
                .replace("of text.\r\n", "of text.\r\nendif::[]\r\n")
        );
        assert_eq!(read(&edited.source, 9).unwrap(), Some(condition));
        assert_eq!(apply(&edited.source, 9, None).unwrap().source, source);
    }

    #[test]
    fn wraps_sibling_blocks_in_one_guard_with_original_crlf_and_metadata() {
        let source = "= Guide\r\n:edition:\r\n\r\nBefore.\r\n\r\n.Motor prep\r\nCheck pressure.\r\n\r\nAnother pass.\r\n\r\nAfter.\r\n";
        let condition = Condition::parse("ifdef::edition[]").unwrap().0;
        let result = apply_to_group(source, 9, 7, &condition).unwrap();
        assert_eq!(result.focus_line, Some(8));
        assert_eq!(
            result.source,
            source
                .replace(".Motor prep", "ifdef::edition[]\r\n.Motor prep")
                .replace("Another pass.\r\n", "Another pass.\r\nendif::[]\r\n")
        );
        let disabled = Condition::parse("ifdef::other[]").unwrap().0;
        let hidden = apply_to_group(source, 7, 9, &disabled).unwrap();
        assert_eq!(hidden.focus_line, None);
        let html = crate::render::render(&hidden.source, false).html;
        assert!(html.contains("Before.") && html.contains("After."));
        assert!(!html.contains("Check pressure.") && !html.contains("Another pass."));
    }

    #[test]
    fn groups_visible_guards_but_does_not_absorb_unselected_siblings() {
        let source = "= Guide\n:service:\n\nBefore.\n\nifdef::service[]\nFirst.\n\nSecond.\nendif::service[]\n\n// reviewer\nLast.\n\nAfter.\n";
        let condition = when_set("advanced");
        let grouped = apply_to_group(source, 7, 13, &condition).unwrap();
        assert_eq!(
            grouped.source,
            source
                .replace("ifdef::service[]", "ifdef::advanced[]\nifdef::service[]")
                .replace("Last.\n", "Last.\nendif::[]\n")
        );
        assert!(grouped.focus_line.is_none());
        assert!(apply_to_group(source, 9, 13, &condition).is_err());
        assert!(apply_to_group(source, 4, 7, &condition).is_err());
    }

    #[test]
    fn refuses_grouping_across_a_section_or_a_separate_directive() {
        let condition = Condition::parse("ifdef::edition[]").unwrap().0;
        let sections = "= Guide\n\n== First\n\nOne.\n\n== Second\n\nTwo.\n";
        assert!(apply_to_group(sections, 5, 9, &condition).is_err());
        let directive =
            "= Guide\n\nOne.\n\nifdef::invisible[]\nKeep this independent.\nendif::[]\n\nTwo.\n";
        assert!(apply_to_group(directive, 3, 9, &condition).is_err());
        let attributes = "= Guide\n\nOne.\n\n:variant: core\n\nTwo.\n";
        assert!(apply_to_group(attributes, 3, 7, &condition).is_err());
    }

    #[test]
    fn changes_the_named_pair_and_hides_only_its_owned_block() {
        let source = "= Guide\n:edition:\n\nBefore.\n\nifdef::edition[]\nInside.  \nendif::edition[]\n\nAfter.\n";
        let condition = Condition::Attributes(AttributeCondition {
            when: When::Unset,
            matches: Match::All,
            attributes: vec!["edition".into(), "extra".into()],
        });
        let edited = apply(source, 7, Some(&condition)).unwrap();
        assert_eq!(edited.focus_line, Some(7));
        assert!(
            edited
                .source
                .contains("ifndef::edition+extra[]\nInside.  \nendif::edition+extra[]\n")
        );
        assert_eq!(read(&edited.source, 7).unwrap(), Some(condition.clone()));
        let inactive = apply(&edited.source, 7, Some(&when_set("other-edition"))).unwrap();
        assert_eq!(inactive.focus_line, None);
        let html = crate::render::render(&inactive.source, false).html;
        assert!(html.contains("Before.") && html.contains("After.") && !html.contains("Inside."));
    }

    #[test]
    fn reads_comparisons_and_preserves_a_named_presence_guard_on_conversion() {
        let authored = "= Guide\r\n:revision: 3\r\n\r\nBefore.\r\n\r\nifeval::[{revision} >= 3]\r\nInside.  \r\nendif::[]\r\n\r\nAfter.\r\n";
        let comparison = read(authored, 7).unwrap().expect("recognize ifeval");
        assert_eq!(
            apply(authored, 7, Some(&comparison)).unwrap().source,
            authored
        );

        let presence = authored
            .replace("ifeval::[{revision} >= 3]", "ifdef::revision[]")
            .replace("endif::[]", "endif::revision[]");
        assert_eq!(
            apply(&presence, 7, Some(&comparison)).unwrap().source,
            authored
        );
    }

    #[test]
    fn reopens_a_false_comparison_from_inactive_content() {
        let authored = "= Guide\n:edition: public\n\nBefore.\n\nifeval::[\"{edition}\" == 'private']\nInside.\nendif::[]\n\nAfter.\n";
        let entries = inactive_conditions(authored);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].opening_line, 6);
        assert_eq!(entries[0].label, "Inside.");
        assert_eq!(
            apply_inactive(authored, 6, Some(&entries[0].condition))
                .unwrap()
                .source,
            authored
        );
        assert_eq!(
            apply_inactive(authored, 6, None).unwrap().source,
            "= Guide\n:edition: public\n\nBefore.\n\nInside.\n\nAfter.\n"
        );
    }

    #[test]
    fn edits_a_single_line_guard_without_rewriting_formatted_content() {
        let authored = "= Guide\r\n:edition:\r\n\r\nBefore.\r\n\r\nifdef::edition[Inside *bold*.]\r\n\r\nAfter.  \r\n";
        let entries = inactive_conditions(authored);
        assert_eq!(entries.len(), 1);
        let row = &entries[0];
        assert_eq!(row.opening_line, 6);
        assert_eq!(row.label, "Inside *bold*.");
        assert_eq!(
            apply_inactive(authored, 6, Some(&row.condition))
                .unwrap()
                .source,
            authored
        );
        let plain = authored.replace("ifdef::edition[Inside *bold*.]", "Inside *bold*.");
        assert_eq!(apply_inactive(authored, 6, None).unwrap().source, plain);
        assert_eq!(
            apply(&plain, 6, Some(&row.condition)).unwrap().source,
            authored
        );
        assert_eq!(
            apply_inactive(authored, 6, Some(&when_set("edition")))
                .unwrap()
                .source,
            authored.replace(
                "ifdef::edition[Inside *bold*.]",
                "ifdef::edition[]\r\nInside *bold*.\r\nendif::[]"
            )
        );
    }

    #[test]
    fn converts_a_single_line_condition_inside_an_inactive_parent() {
        let source = "= Guide\r\n:edition:\r\n\r\nBefore.\r\n\r\nifdef::parent[]\r\nifdef::child[Inside *bold*.]\r\nendif::parent[]\r\n\r\nAfter.\r\n";
        let guard = inactive_conditions(source)
            .into_iter()
            .find(|condition| condition.opening_line == 7)
            .expect("the child condition is available in the inspector");
        assert!(matches!(guard.condition, Condition::SingleLine(_)));
        let block = Condition::parse("ifdef::edition[]").unwrap().0;
        let edit = apply_inactive(source, guard.opening_line, Some(&block)).unwrap();
        assert_eq!(
            edit.source,
            source.replace(
                "ifdef::child[Inside *bold*.]\r\n",
                "ifdef::edition[]\r\nInside *bold*.\r\nendif::[]\r\n",
            )
        );
        assert_eq!(edit.focus_line, None);

        let visible = source.replace(":edition:", ":parent:\r\n:edition:\r\n:child:");
        let edit = apply_inactive(&visible, 9, Some(&block)).unwrap();
        assert!(edit.source.contains(
            "ifdef::parent[]\r\nifdef::edition[]\r\nInside *bold*.\r\nendif::[]\r\nendif::parent[]"
        ));
        assert_eq!(edit.focus_line, Some(10));
    }

    #[test]
    fn edits_a_single_line_condition_between_paragraph_lines() {
        let source = "= Guide\r\n:edition:\r\n\r\nBefore *notes*.\r\nifdef::missing[Inside *bold*.]\r\nAfter the note.\r\n\r\nOutside.\r\n";
        let entries = inactive_conditions(source);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].opening_line, 5);
        let (guard, _) = Condition::parse_single_line("ifdef::edition[Inside *bold*.]").unwrap();
        let edited = apply_inactive(source, 5, Some(&Condition::SingleLine(guard))).unwrap();
        assert_eq!(
            edited.source,
            source.replace("ifdef::missing", "ifdef::edition")
        );
        let html = crate::render::render(&edited.source, false).html;
        assert!(html.contains("<p>Before <strong>notes</strong>.\nInside <strong>bold</strong>.\nAfter the note.</p>"), "{html}");
        let plain = apply_inactive(&edited.source, 5, None).unwrap();
        assert_eq!(
            plain.source,
            source.replace("ifdef::missing[Inside *bold*.]", "Inside *bold*.")
        );
        let block = Condition::parse("ifdef::edition[]").unwrap().0;
        assert!(apply_inactive(source, 5, Some(&block)).is_err());
    }

    #[test]
    fn changes_the_inner_guard_of_an_inactive_named_pair() {
        let authored = "= Guide\n:core:\n\nBefore.\n\nifdef::outer[]\nifdef::inner[]\nInside.\nendif::inner[]\nendif::outer[]\n\nAfter.\n";
        let entries = inactive_conditions(authored);
        let inner = entries
            .iter()
            .find(|row| row.opening_line == 7)
            .expect("nested guard");
        assert_eq!(
            apply_inactive(authored, 7, Some(&inner.condition))
                .unwrap()
                .source,
            authored
        );
        let changed = apply_inactive(authored, 7, Some(&when_set("core"))).unwrap();
        assert_eq!(changed.source, authored.replace("::inner[]", "::core[]"));
        assert_eq!(changed.focus_line, None);
        let preview = crate::render::render(&changed.source, false).html;
        assert!(!preview.contains("Inside."));
        let outer = inactive_conditions(&changed.source);
        assert!(outer.iter().any(|row| row.opening_line == 6));
    }

    #[test]
    fn edits_one_imported_guard_around_multiple_complete_blocks() {
        let authored = "= Guide\n:edition:\n\nBefore.\n\nifdef::missing[]\nFirst.\n\nSecond.\nendif::missing[]\n\nAfter.\n";
        let entries = inactive_conditions(authored);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].opening_line, 6);
        assert_eq!(entries[0].label, "First. and 1 other block");
        let edited = apply_inactive(authored, 6, Some(&when_set("edition"))).unwrap();
        assert_eq!(
            edited.source,
            authored.replace("::missing[]", "::edition[]")
        );
        let html = crate::render::render(&edited.source, false).html;
        assert!(html.contains("First.") && html.contains("Second.") && html.contains("After."));
    }

    #[test]
    fn restores_eof_and_preserves_a_condition_through_noop() {
        let source = "= Guide\n\nEnd";
        let condition = when_set("backend-html5");
        let edited = apply(source, 3, Some(&condition)).unwrap();
        assert!(!edited.source.ends_with('\n'));
        assert_eq!(
            apply(&edited.source, 4, Some(&condition)).unwrap().source,
            edited.source
        );
        assert_eq!(apply(&edited.source, 4, None).unwrap().source, source);
    }

    #[test]
    fn refuses_joins_stale_references_or_cross_source_targets() {
        let joined = "= Guide\n\nFirst line\nifdef::unavailable[]\nHidden.\nendif::[]\nlast line\n";
        assert!(apply(joined, 3, Some(&when_set("edition"))).is_err());
        let referenced = "= Guide\n\nSee <<owned>>.\n\n[[owned]]\nParagraph.\n";
        assert!(apply(referenced, 6, Some(&when_set("edition"))).is_err());
        let injected = Condition::Attributes(AttributeCondition {
            when: When::Set,
            matches: Match::Any,
            attributes: vec!["edition\nendif::[]".into()],
        });
        assert!(apply("= Guide\n\nOwned.\n", 3, Some(&injected)).is_err());
    }

    #[test]
    fn scans_and_reopens_only_source_proven_conditions() {
        let source = "= Guide\n\nBefore.\n\nifdef::other-edition[]\n.Owned\nHidden.  \nendif::other-edition[]\n\n////\nifdef::comment[]\nA comment.\nendif::[]\n////\n\nifdef::multiple[]\nFirst.\n\nSecond.\nendif::[]\n\nifdef::outer[]\nifdef::inner[]\nNested.\nendif::inner[]\nendif::outer[]\n\nifdef::inline[Some text.]\n\nAfter.\n";
        let entries = inactive_conditions(source);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.opening_line)
                .collect::<Vec<_>>(),
            [5, 16, 22, 23, 28]
        );
        assert_eq!(entries[0].opening_line, 5);
        assert_eq!(entries[0].condition, when_set("other-edition"));
        assert_eq!(entries[0].label, "Owned");
        let noop = apply_inactive(source, 5, Some(&entries[0].condition)).unwrap();
        assert_eq!(noop.source, source);
        assert_eq!(noop.focus_line, None);
        let edited = apply_inactive(source, 5, Some(&when_set("backend-html5"))).unwrap();
        assert_eq!(edited.focus_line, Some(6));
        assert_eq!(
            edited.source,
            source.replace("::other-edition[]", "::backend-html5[]")
        );
        let removed = apply_inactive(source, 5, None).unwrap();
        assert_eq!(removed.focus_line, Some(5));
        assert!(removed.source.contains(".Owned\nHidden.  \n"));
        assert!(apply_inactive(source, 11, None).is_err());
    }
}
