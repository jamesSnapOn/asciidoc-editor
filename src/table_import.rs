//! Turns delimited data into a verified, self-contained AsciiDoc table.

use std::mem;

use asciidoc_parser::blocks::{Block, FindBlocks, TableCellContent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ImportFormat {
    #[default]
    Csv,
    Tsv,
    Dsv,
    Psv,
}

impl ImportFormat {
    fn separator(self) -> char {
        match self {
            Self::Csv => ',',
            Self::Tsv => '\t',
            Self::Dsv => ':',
            Self::Psv => '|',
        }
    }
}

pub(crate) fn from_delimited(
    input: &str,
    format: ImportFormat,
    header: bool,
    separator: Option<char>,
) -> Result<String, String> {
    let separator = separator.unwrap_or_else(|| format.separator());
    if matches!(separator, '\r' | '\n' | '\0' | '"' | '\\') {
        return Err(
            "Choose a single field separator other than a line break, quote, or backslash.".into(),
        );
    }
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.contains('\0') {
        return Err("The table must be a text file without null characters.".into());
    }
    let records = read_records(input, format, separator, false)?;
    let Some(width) = records.iter().map(Vec::len).max() else {
        return Err("The file contains no table cells.".into());
    };
    import_records(records, width, header)
}

pub(crate) fn from_clipboard_tsv(input: &str) -> Result<String, String> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.contains('\0') {
        return Err("The clipboard contains a null character.".into());
    }
    let records = read_records(input, ImportFormat::Tsv, '\t', true)?;
    let width = records
        .first()
        .map(Vec::len)
        .ok_or("The clipboard contains no table cells.")?;
    if records.iter().any(|row| row.len() != width) {
        return Err("The clipboard needs complete rows with the same number of columns.".into());
    }
    import_records(records, width, false)
}

fn import_records(
    mut records: Vec<Vec<String>>,
    width: usize,
    header: bool,
) -> Result<String, String> {
    let mut rendered = Vec::new();
    let mut values = Vec::new();
    for row in &mut records {
        row.resize_with(width, String::new);
        for value in row {
            rendered.push(literal_html(value, false));
            values.push(value.replace('|', "\\|"));
        }
    }
    let ordinary = |cell: &str| !cell.contains(['\r', '\n']) && cell.trim() == cell;
    // Keep freely editable plain source where it renders the original data.
    // Protect only entries whose original characters have AsciiDoc semantics.
    for (index, cell) in records.iter().flatten().enumerate() {
        if !ordinary(cell) {
            rendered[index] = literal_html(cell, true);
            values[index] = format!("pass:[{}]", rendered[index]);
        }
    }
    let mut table = write_table(&values, width, header);
    let actual = rendered_cells(&table, header, width)
        .ok_or("The imported data could not be arranged in a table.")?;
    if actual == rendered {
        return Ok(table);
    }
    for (index, cell) in records.iter().flatten().enumerate() {
        if actual.get(index) != rendered.get(index) {
            rendered[index] = literal_html(cell, true);
            values[index] = format!("pass:[{}]", rendered[index]);
        }
    }
    table = write_table(&values, width, header);
    if rendered_cells(&table, header, width).as_ref() != Some(&rendered) {
        return Err("The imported data did not round-trip as table cells.".into());
    }
    Ok(table)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Plain,
    Quoted,
    Closed,
}

fn read_records(
    input: &str,
    format: ImportFormat,
    separator: char,
    preserve_padding: bool,
) -> Result<Vec<Vec<String>>, String> {
    let quoting = matches!(
        format,
        ImportFormat::Csv | ImportFormat::Tsv | ImportFormat::Psv
    );
    let escaped_separator = matches!(format, ImportFormat::Dsv | ImportFormat::Psv);
    let prefixed = format == ImportFormat::Psv
        && input
            .lines()
            .filter(|line| !line.trim().is_empty())
            .all(|line| line.trim_start().starts_with(separator));
    let mut chars = input.chars().peekable();
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut state = Field::Plain;
    let mut leading = true;
    let mut meaningful = false;
    let mut line = 1;

    while let Some(mut ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            ch = '\n';
        }
        if state == Field::Quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    state = Field::Closed;
                }
            } else {
                field.push(ch);
                line += usize::from(ch == '\n');
            }
            continue;
        }
        if ch == '\n' {
            if preserve_padding || meaningful || !field.trim().is_empty() {
                record.push(finish_field(&mut field, state, preserve_padding));
                records.push(mem::take(&mut record));
            } else {
                field.clear();
            }
            state = Field::Plain;
            meaningful = false;
            leading = true;
            line += 1;
            continue;
        }
        if prefixed && leading {
            if ch == separator {
                leading = false;
                meaningful = true;
            }
            continue;
        }
        if ch == separator {
            record.push(finish_field(&mut field, state, preserve_padding));
            state = Field::Plain;
            meaningful = true;
        } else if state == Field::Closed {
            if preserve_padding || !ch.is_whitespace() {
                return Err(format!(
                    "Unexpected text after a closing quote on line {line}."
                ));
            }
        } else if ch == '"'
            && quoting
            && (field.is_empty() || !preserve_padding && field.trim().is_empty())
        {
            field.clear();
            state = Field::Quoted;
            meaningful = true;
        } else if ch == '\\' && escaped_separator && chars.peek() == Some(&separator) {
            chars.next();
            field.push(separator);
        } else {
            field.push(ch);
        }
    }
    if state == Field::Quoted {
        return Err(format!(
            "A quoted field has no closing quote by line {line}."
        ));
    }
    if meaningful || !field.trim().is_empty() || preserve_padding && !field.is_empty() {
        record.push(finish_field(&mut field, state, preserve_padding));
        records.push(record);
    }
    Ok(records)
}

fn finish_field(field: &mut String, state: Field, preserve_padding: bool) -> String {
    let field = mem::take(field);
    if preserve_padding || state == Field::Closed {
        field
    } else {
        field.trim().to_owned()
    }
}

fn literal_html(value: &str, passthrough: bool) -> String {
    let mut output = String::new();
    let keep_spacing = passthrough && value.trim() != value;
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\n' => output.push_str("<br>"),
            '\t' if passthrough => output.push_str("&nbsp;&nbsp;&nbsp;&nbsp;"),
            ' ' if keep_spacing => output.push_str("&nbsp;"),
            '[' | ']' | '|' if passthrough => output.push_str(&format!("&#{};", u32::from(ch))),
            _ => output.push(ch),
        }
    }
    output
}

pub(crate) fn literal_source(value: &str) -> String {
    format!("pass:[{}]", literal_html(value, true))
}

/// Decodes the literal table markup this importer emits. Other HTML and
/// unfamiliar passthroughs stay outside the plain-text editing projection.
pub(crate) fn literal_text(source: &str) -> Option<String> {
    let text = source.strip_prefix("pass:[")?.strip_suffix(']')?;
    let mut value = String::new();
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        match ch {
            '<' => {
                rest = rest.strip_prefix("<br>")?;
                value.push('\n');
            }
            '&' => {
                let (entity, suffix) = rest.split_once(';')?;
                value.push(match entity {
                    "&amp" => '&',
                    "&lt" => '<',
                    "&gt" => '>',
                    "&nbsp" => '\u{a0}',
                    "&#91" => '[',
                    "&#93" => ']',
                    "&#124" => '|',
                    _ => return None,
                });
                rest = suffix;
            }
            '>' | '[' | ']' | '|' | '\r' | '\n' => return None,
            _ => {
                value.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
    }
    Some(value.replace('\u{a0}', " "))
}

fn write_table(cells: &[String], width: usize, header: bool) -> String {
    let option = if header { "header" } else { "noheader" };
    let mut output = format!("[%{option},cols=\"{width}*\"]\n|===\n");
    for row in cells.chunks(width) {
        output.push_str("| ");
        output.push_str(&row.join(" | "));
        output.push('\n');
    }
    output.push_str("|===");
    output
}

fn rendered_cells(source: &str, header: bool, width: usize) -> Option<Vec<String>> {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    let mut blocks = document.descendant_blocks();
    let Block::Table(table) = blocks.next()? else {
        return None;
    };
    if blocks.next().is_some()
        || table.header_row().is_some() != header
        || table.columns().len() != width
    {
        return None;
    }
    table
        .header_row()
        .into_iter()
        .chain(table.body_rows())
        .flat_map(|row| row.cells())
        .map(|cell| {
            if let TableCellContent::Simple(content) = cell.content() {
                Some(content.rendered_html().to_owned())
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreadsheet_clipboard_requires_rectangular_records_and_preserves_literal_fields() {
        let output =
            from_clipboard_tsv("  Bracket  \t\"Keep \"\"spare\"\"\r\nand check\"\r\nA! B\t\r\n")
                .unwrap();
        assert_eq!(
            output,
            "[%noheader,cols=\"2*\"]\n|===\n| pass:[&nbsp;&nbsp;Bracket&nbsp;&nbsp;] | pass:[Keep \"spare\"<br>and check]\n| A! B | \n|==="
        );
        for malformed in [
            "First\tSecond\r\nThird",
            "First\tSecond\r\n\r\nThird\tFourth",
        ] {
            assert_eq!(
                from_clipboard_tsv(malformed),
                Err("The clipboard needs complete rows with the same number of columns.".into())
            );
        }
        assert!(from_clipboard_tsv("First\t\"Open\nquote").is_err());
    }

    #[test]
    fn csv_import_preserves_commas_and_quotes_and_can_use_a_header() {
        let output = from_delimited(
            "\u{feff}Name,Batch\r\n\"Baker, Jr.\",\"He said \"\"yes\"\"\"\r\n",
            ImportFormat::Csv,
            true,
            None,
        )
        .unwrap();
        assert!(output.starts_with("[%header,cols=\"2*\"]"));
        assert!(output.contains("| Baker, Jr. | He said \"yes\"\n"));
    }

    #[test]
    fn handles_tsv_escaped_dsv_and_both_psv_layouts() {
        for (format, input, separator) in [
            (ImportFormat::Tsv, "Name\tBatch\nDry | Wet\tNorth", None),
            (ImportFormat::Dsv, "Name:Batch\nDry | Wet:North", None),
            (ImportFormat::Dsv, "Name;Batch\nDry | Wet;North", Some(';')),
            (ImportFormat::Psv, "Name|Batch\nDry \\| Wet|North", None),
            (ImportFormat::Psv, "|Name |Batch\n|Dry \\| Wet |North", None),
        ] {
            let output = from_delimited(input, format, false, separator).unwrap();
            assert!(output.contains("| Dry \\| Wet | North\n"), "{output}");
        }
        let output = from_delimited(
            "Title:Value\nOne\\: Two:North",
            ImportFormat::Dsv,
            false,
            None,
        )
        .unwrap();
        assert!(output.contains("| One: Two | North"));
    }

    #[test]
    fn quoted_newlines_and_literal_asciidoc_are_not_discarded_or_applied() {
        let output = from_delimited(
            "Name,Status\n\"First\r\nSecond\",\"<draft> *literal* {company}\"\n",
            ImportFormat::Csv,
            true,
            None,
        )
        .unwrap();
        let html = asciidoc_html5::convert_with(&output, &crate::render::preview_options());
        assert!(html.contains("First<br>Second"), "{html}");
        assert!(html.contains("&lt;draft&gt; *literal* {company}"), "{html}");
        assert!(!html.contains("<strong>literal</strong>"));
    }

    #[test]
    fn pads_short_rows_without_dropping_data_and_rejects_bad_quotes() {
        let output = from_delimited("A,B\nlast\nextra,,C", ImportFormat::Csv, false, None).unwrap();
        assert!(output.contains("cols=\"3*\""));
        assert!(output.contains("| last |  | \n| extra |  | C\n"));
        assert!(from_delimited("A,B\n\"open,B", ImportFormat::Csv, false, None).is_err());
    }

    #[test]
    fn projects_only_text_entities_and_physical_line_breaks_as_literal_data() {
        let value = " <review> [draft] | & data\nsecond ";
        let marked = literal_source(value);
        assert_eq!(literal_text(&marked).as_deref(), Some(value));
        assert!(literal_text("pass:[<span>styled</span>]").is_none());
        assert!(literal_text("pass:[&unknown;]").is_none());
    }
}
