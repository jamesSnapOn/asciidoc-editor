//! Reading and writing the rows of a delimited table.
//!
//! Ordinary text edits preserve the authored cells and their layout. Structural
//! changes use a [`Shape`] to retain the layout where possible.

use std::ops::Range;

use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use crate::{inline, table_import};

const LITERAL_CELL: &str = "data-edit-table-literal";

/// One line of a table's source: a row of so many cells, or a blank line
/// separating groups of rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    Blank,
    Row(usize),
}

/// How a table's rows were laid out in the source.
pub type Shape = Vec<Slot>;

/// Reads the cells between a table's delimiters, with the layout they were
/// written in.
///
/// Returns `None` for anything this module cannot write back: a cell
/// specifier (`2+|`, `a|`, `^|`) changes what a cell *means*, and re-emitting
/// the text without it would quietly drop a span, an alignment or an embedded
/// block.
pub fn parse(rows: &str) -> Option<(Vec<String>, Shape)> {
    let mut cells = Vec::new();
    let mut shape = Shape::new();

    for line in rows.lines() {
        if line.trim().is_empty() {
            shape.push(Slot::Blank);
            continue;
        }

        let ranges = cell_ranges(line)?;
        shape.push(Slot::Row(ranges.len()));
        cells.extend(ranges.into_iter().map(|range| cell_text(&line[range])));
    }

    Some((cells, shape))
}

/// Returns the source range of each cell, including its original padding.
fn cell_ranges(line: &str) -> Option<Vec<Range<usize>>> {
    let rows = line.trim_start().strip_prefix('|')?;
    let first = line.len() - rows.len();
    let mut start = first;
    let mut ranges = Vec::new();

    // The leading separator opens the first cell rather than closing one.
    let mut previous = ' ';
    for (offset, character) in rows.char_indices() {
        if character == '|' && previous != '\\' {
            // A separator always follows whitespace. Anything else in front of
            // it is a cell specifier, which this module will not rewrite.
            if !previous.is_whitespace() {
                return None;
            }

            let separator = first + offset;
            ranges.push(start..separator);
            start = separator + 1;
        }
        previous = character;
    }

    ranges.push(start..line.len());
    Some(ranges)
}

fn cell_text(raw: &str) -> String {
    raw.trim().replace("\\|", "|")
}

/// Edits the text of simple PSV cells while keeping their separators, padding,
/// line endings, and layout. The edited cell list must match the source count.
pub fn preserve_cell_source(rows: &str, edited: &[String]) -> Option<String> {
    let mut edited = edited.iter();
    let mut result = String::with_capacity(rows.len());
    let mut copied = 0;
    let mut line_start = 0;
    for raw_line in rows.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        if !line.trim().is_empty() {
            for range in cell_ranges(line)? {
                let raw = &line[range.clone()];
                let replacement = edited.next()?.trim();
                if cell_text(raw) == replacement {
                    continue;
                }

                // In an empty cell all existing padding can stay to the
                // right of the inserted text, ahead of the next separator.
                let end = range.start + raw.trim_end().len();
                let start = end - raw.trim().len();
                result.push_str(&rows[copied..line_start + start]);
                let replacement = escape(replacement);
                if &line[..start] == "|"
                    && line[end..].trim().is_empty()
                    && replacement.len() >= 3
                    && replacement.bytes().all(|byte| byte == b'=')
                {
                    // This cell would otherwise look like a table delimiter.
                    result.push(' ');
                }
                result.push_str(&replacement);
                if raw.is_empty() && range.end < line.len() && !replacement.is_empty() {
                    result.push(' ');
                }
                copied = line_start + end;
            }
        }
        line_start += raw_line.len();
    }
    if edited.next().is_some() {
        return None;
    }
    result.push_str(&rows[copied..]);
    Some(result)
}

/// Writes cells back as the rows of a table.
///
/// The recorded shape is used when it still accounts for every cell; once rows
/// or columns have been added or removed it cannot, and the table is written
/// out one row per line instead.
pub fn to_asciidoc(cells: &[String], shape: &Shape, columns: usize, header: bool) -> String {
    let accounted: usize = shape
        .iter()
        .map(|slot| match slot {
            Slot::Row(cells) => *cells,
            Slot::Blank => 0,
        })
        .sum();

    if accounted == cells.len() {
        let mut remaining = cells.iter();
        let lines: Vec<String> = shape
            .iter()
            .map(|slot| match slot {
                Slot::Blank => String::new(),
                Slot::Row(count) => row_line(remaining.by_ref().take(*count)),
            })
            .collect();

        return lines.join("\n");
    }

    let mut lines = Vec::new();
    for (index, row) in cells.chunks(columns.max(1)).enumerate() {
        lines.push(row_line(row.iter()));

        // A blank line after the first row is what marks it as the header.
        if header && index == 0 {
            lines.push(String::new());
        }
    }

    lines.join("\n")
}

fn row_line<'a>(cells: impl Iterator<Item = &'a String>) -> String {
    let line = cells
        .map(|cell| format!("| {}", escape(cell)))
        .collect::<Vec<_>>()
        .join(" ");

    // An empty cell would otherwise leave its separator trailing whitespace.
    line.trim_end().to_string()
}

/// A cell is one line, and a bare `|` would start a new one.
fn escape(cell: &str) -> String {
    cell.replace('|', "\\|")
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string()
}

/// Records a shape so it can travel on the element it belongs to.
pub fn encode(shape: &Shape) -> String {
    shape
        .iter()
        .map(|slot| match slot {
            Slot::Blank => "b".to_string(),
            Slot::Row(cells) => cells.to_string(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn decode(text: &str) -> Shape {
    text.split(',')
        .filter_map(|entry| match entry {
            "b" => Some(Slot::Blank),
            cells => cells.parse().ok().map(Slot::Row),
        })
        .collect()
}

/// Reads the cells of a rendered table, in order.
pub fn cells_from_dom(table: &Element) -> Vec<String> {
    rows_of(table)
        .flat_map(|row| {
            cells_of(&row)
                .map(|cell| rendered_cell_source(&cell))
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(crate) fn rendered_cell_source(cell: &Element) -> String {
    if let Some(original) = cell.get_attribute(LITERAL_CELL) {
        let source_text = table_import::literal_text(&original);
        let mut text = literal_cell_text(cell);
        if source_text.as_deref() == Some(&text) {
            return original;
        }
        if text == "\n" {
            text.clear();
        }
        return table_import::literal_source(&text);
    }
    inline::to_asciidoc(&inline::from_node(cell))
        .trim()
        .to_string()
}

pub(crate) fn project_literal_cell(cell: &Element, source: &str) -> bool {
    table_import::literal_text(source).is_some_and(|text| {
        text == literal_cell_text(cell) && cell.set_attribute(LITERAL_CELL, source).is_ok()
    })
}

fn literal_cell_text(cell: &Element) -> String {
    fn visit(node: &Node, text: &mut String) {
        let children = node.child_nodes();
        for index in 0..children.length() {
            let Some(child) = children.item(index) else {
                continue;
            };
            if child.node_type() == Node::TEXT_NODE {
                text.push_str(&child.node_value().unwrap_or_default());
            } else if child.node_type() == Node::ELEMENT_NODE {
                let element: &Element = child.unchecked_ref();
                let tag = element.tag_name().to_ascii_uppercase();
                if tag == "BR" {
                    text.push('\n');
                    continue;
                }
                let block = matches!(tag.as_str(), "DIV" | "P");
                if block && !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                visit(&child, text);
                if block && index + 1 < children.length() && !text.ends_with('\n') {
                    text.push('\n');
                }
            }
        }
    }
    let mut value = String::new();
    visit(cell, &mut value);
    value.replace('\u{a0}', " ")
}

/// How many cells the table's widest row has.
pub fn columns(table: &Element) -> usize {
    rows_of(table)
        .map(|row| cells_of(&row).count())
        .max()
        .unwrap_or(0)
}

/// Whether the table's first row is a header.
pub fn has_header(table: &Element) -> bool {
    table.query_selector("thead tr").ok().flatten().is_some()
}

pub fn rows_of(table: &Element) -> impl Iterator<Item = Element> + use<> {
    let rows = table.query_selector_all("tr").ok();
    let length = rows.as_ref().map_or(0, |rows| rows.length());

    (0..length).filter_map(move |index| {
        rows.as_ref()
            .and_then(|rows| rows.item(index))
            .map(JsCast::unchecked_into)
    })
}

pub fn cells_of(row: &Element) -> impl Iterator<Item = Element> + use<> {
    let cells = row.query_selector_all("th, td").ok();
    let length = cells.as_ref().map_or(0, |cells| cells.length());

    (0..length).filter_map(move |index| {
        cells
            .as_ref()
            .and_then(|cells| cells.item(index))
            .map(JsCast::unchecked_into)
    })
}

/// The cell an event happened in, and where it sits in the table.
pub fn position(cell: &Element) -> Option<(usize, usize)> {
    let row = cell.parent_element()?;
    let table = row.closest("table").ok()??;

    let column = cells_of(&row).position(|candidate| candidate == *cell)?;
    let index = rows_of(&table).position(|candidate| candidate == row)?;

    Some((index, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn reads_rows_and_their_layout() {
        let rows = "| Crate | Role\n\n| parser\n| Parses\n\n| renderer\n| Renders";

        let (found, shape) = parse(rows).expect("plain cells");

        assert_eq!(
            found,
            cells(&["Crate", "Role", "parser", "Parses", "renderer", "Renders"])
        );
        assert_eq!(
            shape,
            vec![
                Slot::Row(2),
                Slot::Blank,
                Slot::Row(1),
                Slot::Row(1),
                Slot::Blank,
                Slot::Row(1),
                Slot::Row(1)
            ]
        );
    }

    #[test]
    fn refuses_cell_specifiers() {
        assert_eq!(parse("| a 2+| spans two"), None);
        assert_eq!(parse("| a a| an asciidoc cell"), None);
        assert_eq!(parse("| a ^| centred"), None);
        assert_eq!(parse("not a row"), None);
    }

    #[test]
    fn reads_escaped_separators() {
        let (found, _) = parse("| a \\| b | c").expect("escaped pipe");

        assert_eq!(found, cells(&["a | b", "c"]));
    }

    #[test]
    fn writes_cells_back_into_the_layout_they_came_from() {
        let rows = "| Crate | Role\n\n| parser\n| Parses";
        let (found, shape) = parse(rows).expect("plain cells");

        assert_eq!(to_asciidoc(&found, &shape, 2, true), rows);
    }

    #[test]
    fn falls_back_to_one_row_per_line_when_the_shape_no_longer_fits() {
        let (_, shape) = parse("| a | b").expect("plain cells");
        let grown = cells(&["a", "b", "c", "d"]);

        assert_eq!(to_asciidoc(&grown, &shape, 2, false), "| a | b\n| c | d");
    }

    #[test]
    fn keeps_the_header_separated_when_reflowing() {
        let (_, shape) = parse("| a | b").expect("plain cells");
        let grown = cells(&["a", "b", "c", "d"]);

        assert_eq!(to_asciidoc(&grown, &shape, 2, true), "| a | b\n\n| c | d");
    }

    #[test]
    fn a_shape_survives_being_written_down() {
        let (_, shape) = parse("| a | b\n\n| c\n| d").expect("plain cells");

        assert_eq!(encode(&shape), "2,b,1,1");
        assert_eq!(decode(&encode(&shape)), shape);
    }

    #[test]
    fn leaves_no_trailing_space_after_an_empty_cell() {
        let (_, shape) = parse("| a | b").expect("plain cells");
        let with_empties = cells(&["a", "b", "", ""]);

        assert_eq!(
            to_asciidoc(&with_empties, &shape, 2, false),
            "| a | b\n|  |"
        );
    }

    #[test]
    fn escapes_separators_and_flattens_line_breaks() {
        let awkward = cells(&["a | b", "two\nlines"]);
        let (_, shape) = parse("| x | y").expect("plain cells");

        assert_eq!(
            to_asciidoc(&awkward, &shape, 2, false),
            "| a \\| b | two lines"
        );
    }

    #[test]
    fn editing_a_cell_keeps_escaped_separators_and_neighbor_spelling() {
        let rows = "|Dry \\| wet |Cabinet\n|Shelf |Floor\n";
        let (mut edited, _) = parse(rows).unwrap();
        edited[0].push_str(" revised");
        assert_eq!(
            preserve_cell_source(rows, &edited).as_deref(),
            Some("|Dry \\| wet revised |Cabinet\n|Shelf |Floor\n")
        );
    }

    #[test]
    fn keeps_crlf_indentation_padding_and_blank_lines_between_rows() {
        let rows = "  |\t*Bold*   |  unchanged \\| value  \r\n  \r\n| left\r\n|last   ";
        let (mut edited, _) = parse(rows).unwrap();
        assert_eq!(preserve_cell_source(rows, &edited).as_deref(), Some(rows));
        edited[0] = "*Updated*".to_owned();
        edited[3] = "next | value".to_owned();
        assert_eq!(
            preserve_cell_source(rows, &edited).as_deref(),
            Some("  |\t*Updated*   |  unchanged \\| value  \r\n  \r\n| left\r\n|next \\| value   ")
        );
    }

    #[test]
    fn fills_an_empty_cell_without_creating_a_specifier_or_delimiter() {
        let rows = "||Next\r\n|Old\r\n";
        let edited = cells(&["a", "Next", "==="]);
        assert_eq!(
            preserve_cell_source(rows, &edited).as_deref(),
            Some("|a |Next\r\n| ===\r\n")
        );
    }

    #[test]
    fn leaves_structural_edits_and_cell_specifiers_to_the_caller() {
        assert!(preserve_cell_source("|A |B", &cells(&["A"])).is_none());
        assert!(preserve_cell_source("|A |B", &cells(&["A", "B", "C"])).is_none());
        assert!(preserve_cell_source("|A ^|B", &cells(&["A", "B"])).is_none());
    }
}
