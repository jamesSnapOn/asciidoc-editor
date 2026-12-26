//! Source-backed operations on individual table cells and body rows.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ops::Range,
};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{
        Block, BlockSelector, ColumnStyle, DataFormat, FindBlocks, HorizontalAlignment, IsBlock,
        ListBlock, ListItemMarker, ListType, SimpleBlockStyle, TableBlock, TableCell,
        TableCellContent, VerticalAlignment,
    },
    inlines::InlineNode,
    parser::Fidelity,
    warnings::WarningType,
};

use crate::{
    render::{SourceLocations, preview_options},
    source::LineRange,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TableAction {
    MergeRight,
    MergeDown,
    Split,
    InsertRowBefore,
    InsertRowAfter,
    DuplicateRow,
    DuplicateRowGroup,
    DeleteRow,
    DeleteOnlyRow,
    MoveRowUp,
    MoveRowDown,
    MoveOnlyRowUp,
    MoveOnlyRowDown,
    MoveColumnLeft,
    MoveColumnRight,
    DuplicateColumn,
    DuplicateColumnGroup,
    InsertColumnBefore,
    InsertColumnAfter,
    DeleteColumn,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TableRange {
    pub line: usize,
    pub anchor: (usize, usize),
    pub end: (usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableRangeAction {
    Merge,
    Clear,
}

pub(crate) fn table_range_can_merge(src: &str, range: TableRange) -> Option<bool> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let (row, cell) = range.anchor;
    if let Some(table) = LocatedTable::new(&document, src, range.line) {
        return table.cells(row, cell).map(|_| true);
    }
    LocatedDataTable::with_editable_cells(&document, src, range.line)?
        .editable_cell(row, cell)
        .map(|_| false)
}

pub(crate) fn table_range_cells(src: &str, range: TableRange) -> Option<Vec<(usize, usize)>> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    if let Some(table) = LocatedTable::new(&document, src, range.line) {
        return Some(table.rectangle(range)?.cells);
    }
    let data = LocatedDataTable::with_editable_cells(&document, src, range.line)?;
    Some(data.rectangle(range)?.cells)
}

/// The row and cell index at each position of a range, row by row. `None`
/// marks a position that a spanning cell covers.
type RangeSlots = Vec<Vec<Option<(usize, usize)>>>;

pub(crate) fn table_range_slots(
    src: &str,
    range: TableRange,
) -> Option<RangeSlots> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let Some(table) = LocatedTable::new(&document, src, range.line) else {
        let data = LocatedDataTable::with_editable_cells(&document, src, range.line)?;
        let rectangle = data.rectangle(range)?;
        return Some(
            rectangle
                .rows
                .map(|row| {
                    rectangle
                        .columns
                        .clone()
                        .map(|column| Some((row, column)))
                        .collect()
                })
                .collect(),
        );
    };
    let rectangle = table.closed_rectangle(range).ok()?;
    let mut slots = vec![vec![None; rectangle.columns.len()]; rectangle.rows.len()];
    for (row, index) in rectangle.cells {
        let cell = &table.rows[row][index];
        cell.html?;
        slots[row - rectangle.rows.start][cell.column - rectangle.columns.start] =
            Some((row, index));
    }
    Some(slots)
}

pub(crate) fn step_table_range(src: &str, range: TableRange, key: &str) -> Option<TableRange> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let (row, index) = range.end;
    let Some(table) = LocatedTable::new(&document, src, range.line) else {
        let data = LocatedDataTable::with_editable_cells(&document, src, range.line)?;
        let end = match key {
            "ArrowUp" => (row.checked_sub(1)?, index),
            "ArrowDown" => (row + 1, index),
            "ArrowLeft" => (row, index.checked_sub(1)?),
            "ArrowRight" => (row, index + 1),
            _ => return None,
        };
        data.editable_cell(end.0, end.1)?;
        return Some(TableRange { end, ..range });
    };
    let cell = table.cells(row, index)?;
    let (target_row, target_column) = match key {
        "ArrowUp" => (row.checked_sub(1)?, cell.column),
        "ArrowDown" => (row + cell.block.rowspan(), cell.column),
        "ArrowLeft" => (row, cell.column.checked_sub(1)?),
        "ArrowRight" => (row, cell.column + cell.block.colspan()),
        _ => return None,
    };
    let end = table
        .rows
        .get(..=target_row)?
        .iter()
        .enumerate()
        .rev()
        .find_map(|(row, cells)| {
            cells
                .iter()
                .position(|cell| {
                    row + cell.block.rowspan() > target_row
                        && (cell.column..cell.column + cell.block.colspan())
                            .contains(&target_column)
                })
                .map(|cell| (row, cell))
        })?;
    Some(TableRange { end, ..range })
}

pub(crate) fn edit_table_range(
    src: &str,
    range: TableRange,
    action: TableRangeAction,
) -> Result<(String, usize, usize), String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let edited = if let Some(table) = LocatedTable::new(&document, src, range.line) {
        let plan = match action {
            TableRangeAction::Merge => table.merge_range(range)?,
            TableRangeAction::Clear => table.clear_range(range)?,
        };
        verify_plan(&table, range.line, plan)?
    } else {
        let data =
            LocatedDataTable::with_editable_cells(&document, src, range.line).ok_or(UNMAPPED)?;
        match action {
            TableRangeAction::Merge => {
                return Err("Cell merging requires a pipe-separated table.".into());
            }
            TableRangeAction::Clear => data.clear_range(range)?,
        }
    };
    if action == TableRangeAction::Clear && edited.0 != src {
        protect_table_range_references(
            &document,
            &edited.0,
            &options,
            "Clearing the selected cells",
        )?;
    }
    Ok(edited)
}

pub(crate) fn paste_table_range(
    src: &str,
    (line, row, cell): (usize, usize, usize),
    selection: Option<TableRange>,
    clipboard: &str,
) -> Result<(String, usize, usize), String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let parsed = asciidoc_html5::load_with(clipboard, &options);
    let incoming = LocatedTable::new(&parsed, clipboard, 1)
        .ok_or("The clipboard does not contain a complete table.")?;
    let edited = if let Some(table) = LocatedTable::new(&document, src, line) {
        let plan = table.paste_range(row, cell, selection, &incoming)?;
        verify_plan(&table, line, plan)?
    } else {
        let data = LocatedDataTable::with_editable_cells(&document, src, line).ok_or(UNMAPPED)?;
        let selection = selection
            .filter(|range| range.line == line)
            .ok_or("Select a matching range of native table cells before pasting.")?;
        data.paste_range(selection, &incoming)?
    };
    if edited.0 != src {
        protect_table_range_references(
            &document,
            &edited.0,
            &options,
            "Pasting into the selected cells",
        )?;
    }
    Ok(edited)
}

fn protect_table_range_references(
    document: &Document<'_>,
    updated: &str,
    options: &asciidoc_html5::Options,
    action: &str,
) -> Result<(), String> {
    let updated = asciidoc_html5::load_with(updated, options);
    let before_html = asciidoc_html5::convert_document_with(document, options);
    let after_html = asciidoc_html5::convert_document_with(&updated, options);
    if let Some(id) =
        crate::section_edit::broken_target(document, &updated, &before_html, &after_html)
    {
        return Err(format!("{action} would break a link to “{id}”."));
    }
    let mut invalid_footnotes = HashMap::new();
    for warning in document.warnings() {
        if let WarningType::InvalidFootnoteReference(id) = &warning.warning {
            *invalid_footnotes.entry(id.as_str()).or_insert(0usize) += 1;
        }
    }
    for warning in updated.warnings() {
        if let WarningType::InvalidFootnoteReference(id) = &warning.warning {
            let count = invalid_footnotes.entry(id.as_str()).or_default();
            *count = count
                .checked_sub(1)
                .ok_or_else(|| format!("{action} would break a reference to footnote “{id}”."))?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CellFormatting {
    pub horizontal: String,
    pub vertical: String,
    pub style: String,
    pub style_editable: bool,
}

pub(crate) struct CellProjection {
    pub row: usize,
    pub cell: usize,
    pub source_line: usize,
    pub source: String,
    /// Location of a paragraph or list wrapper inside a compound AsciiDoc cell.
    pub paragraph_line: Option<usize>,
    pub relative_paragraph: bool,
    pub list_item: Option<CompoundListPosition>,
    pub empty_compound: bool,
    pub quoted_text: Option<QuotedCellText>,
    /// Renderer wrapper for a styled cell, or `paragraph` for one block
    /// inside an AsciiDoc cell.
    pub wrapper: Option<&'static str>,
    /// Separator that can still carry its source escape in nested HTML text.
    pub escaped_separator: Option<String>,
    /// CSV/TSV line endings that must survive visual editing as soft breaks.
    pub preserve_soft_breaks: bool,
    pub data_hard_break: Option<DataCellHardBreak>,
}

#[derive(PartialEq, Eq)]
pub(crate) enum QuotedCellText {
    Paragraph,
    CompactAdmonition,
    /// Generated numbering belongs to the publisher, outside the title span.
    Title {
        caption: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CompoundListPosition {
    pub index: usize,
    pub siblings: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataCellHardBreak {
    Quoted,
    DsvInline(&'static str),
}

pub(crate) struct CompoundListEdit {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
    pub(crate) select_new_item: bool,
}

const DSV_PASS_MACRO_BREAK: &str = "pass:[<br>]";
const DSV_TRIPLE_PLUS_BREAK: &str = "+++<br>+++";

pub(crate) fn dsv_inline_hard_breaks(source: &str) -> impl Iterator<Item = &'static str> + '_ {
    source
        .match_indices(['p', '+'])
        .filter_map(move |(start, _)| {
            [
                DSV_PASS_MACRO_BREAK,
                "pass:[<br/>]",
                "pass:[<br />]",
                DSV_TRIPLE_PLUS_BREAK,
                "+++<br/>+++",
                "+++<br />+++",
            ]
            .into_iter()
            .find(|token| source[start..].starts_with(*token))
        })
}

const UNMAPPED: &str = "This table’s cells could not be located safely in the original document.";
const CHANGED_STRUCTURE: &str = "This edit would also change other table cells or formatting.";

pub(crate) fn read_cell_format(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
) -> Option<CellFormatting> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let table = LocatedTable::new(&document, src, table_line)?;
    table
        .cells(row, cell)?
        .authored_format(row >= table.first_body)
}

pub(crate) fn apply_cell_format(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    requested: &CellFormatting,
) -> Result<(String, usize, usize), String> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let table = LocatedTable::new(&document, src, table_line).ok_or(UNMAPPED)?;
    let selected = table.cells(row, cell).ok_or(UNMAPPED)?;
    let original = selected
        .authored_format(row >= table.first_body)
        .ok_or(UNMAPPED)?;
    if *requested == original {
        return Ok((src.to_owned(), row, cell));
    }
    if requested.style_editable != original.style_editable
        || !original.style_editable && requested.style != original.style
    {
        return Err("The table header renders its cells using the header style.".into());
    }
    let horizontal =
        option_marker(HORIZONTAL, &requested.horizontal).ok_or("Choose a horizontal alignment.")?;
    let vertical =
        option_marker(VERTICAL, &requested.vertical).ok_or("Choose a vertical alignment.")?;
    let style = option_marker(STYLES, &requested.style).ok_or("Choose a cell style.")?;
    let (factor, _) = selected.spec();
    let gap = if !horizontal.is_empty() || !vertical.is_empty() || !style.is_empty() || factor > 0 {
        table.prefix_gap(selected)
    } else {
        ""
    };
    let mut plan = table.cell_plan(row, cell);
    plan.replacements.push((
        selected.prefix.clone(),
        format!(
            "{gap}{}{horizontal}{vertical}{style}",
            &selected.spec[..factor]
        ),
    ));
    plan.rows[row][cell].format = None;
    plan.rows[row][cell].html = None;
    let updated = verify_plan(&table, table_line, plan)?;
    if read_cell_format(&updated.0, table_line, row, cell).as_ref() != Some(requested) {
        return Err(CHANGED_STRUCTURE.into());
    }
    Ok(updated)
}

pub(crate) fn compound_data_cell_coordinates(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
) -> HashMap<usize, String> {
    document
        .find_blocks(&BlockSelector::new().traverse_documents(true))
        .filter_map(|block| {
            let Block::Table(table) = block else {
                return None;
            };
            if !matches!(table.data_format(), DataFormat::Csv | DataFormat::Tsv) {
                return None;
            }
            let line = locations.parsed_span_start(table.span())?;
            let cells = table
                .header_row()
                .into_iter()
                .chain(table.body_rows())
                .chain(table.footer_row())
                .enumerate()
                .flat_map(|(row, cells)| {
                    cells
                        .cells()
                        .iter()
                        .enumerate()
                        .filter_map(move |(column, cell)| {
                            let TableCellContent::AsciiDoc(content) = cell.content() else {
                                return None;
                            };
                            let scope = if content.has_owned_source() {
                                "local"
                            } else {
                                "authored"
                            };
                            Some(format!("{row}:{column}:{scope}"))
                        })
                })
                .collect::<Vec<_>>();
            (!cells.is_empty()).then(|| (line, cells.join(" ")))
        })
        .collect()
}

pub(crate) fn cell_projections(src: &str, table_line: usize) -> Vec<CellProjection> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        return if let Some(table) =
            LocatedDataTable::with_editable_cells(&document, src, table_line)
        {
            table.projections()
        } else {
            LocatedDataTable::with_compound_cells(&document, src, table_line)
                .map_or_else(Vec::new, |table| table.compound_projections())
        };
    };
    let mut projections = Vec::new();
    for (row, cells) in table.rows.iter().enumerate() {
        for (cell, value) in cells.iter().enumerate() {
            if editable_cell_text(value) {
                let source = value.block.span().data().trim();
                projections.push(CellProjection {
                    row,
                    cell,
                    source_line: value.source_line,
                    source: table.unescape(source),
                    paragraph_line: None,
                    relative_paragraph: false,
                    list_item: None,
                    empty_compound: false,
                    quoted_text: None,
                    wrapper: cell_wrapper(value.block.style()),
                    escaped_separator: None,
                    preserve_soft_breaks: false,
                    data_hard_break: None,
                });
            } else {
                projections.extend(table.nested_paragraphs(value).into_iter().map(|paragraph| {
                    let raw = &src[paragraph.bytes];
                    CellProjection {
                        row,
                        cell,
                        source_line: paragraph.source_line,
                        source: table.unescape(raw),
                        paragraph_line: Some(paragraph.wrapper_line),
                        relative_paragraph: false,
                        list_item: None,
                        empty_compound: false,
                        quoted_text: None,
                        wrapper: Some("paragraph"),
                        escaped_separator: raw
                            .contains(&format!("\\{}", table.separator))
                            .then(|| table.separator.clone()),
                        preserve_soft_breaks: false,
                        data_hard_break: None,
                    }
                }));
            }
        }
    }
    projections
}

fn cell_wrapper(style: ColumnStyle) -> Option<&'static str> {
    match style {
        ColumnStyle::Literal => Some("pre"),
        ColumnStyle::Emphasis => Some("em"),
        ColumnStyle::Monospace => Some("code"),
        ColumnStyle::Strong => Some("strong"),
        ColumnStyle::AsciiDoc => Some("paragraph"),
        ColumnStyle::Header | ColumnStyle::Default => None,
    }
}

/// Writes only the selected paragraph's payload, leaving the cell indicator,
/// nested blocks, and any same-line adjacent cell intact.
pub(crate) fn replace_nested_paragraph(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    source_line: usize,
    value: &str,
) -> Result<String, String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        return LocatedDataTable::with_compound_cells(&document, src, table_line)
            .ok_or(UNMAPPED)?
            .replace_nested_paragraph((row, cell), source_line, value);
    };
    let selected = table.cells(row, cell).ok_or(UNMAPPED)?;
    let paragraph = table
        .nested_paragraph(selected, source_line)
        .ok_or(UNMAPPED)?;
    let value = value.trim();
    if value.contains('\0') || value.lines().any(|line| line.trim().is_empty()) {
        return Err("Edit one paragraph at a time inside this cell.".into());
    }
    if table.unescape(&src[paragraph.bytes.clone()]) == value {
        return Ok(src.to_owned());
    }
    let replacement = value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace(&table.separator, &format!("\\{}", table.separator));
    let replacement = crate::line_ends::restore(replacement, crate::line_ends::is_crlf(src));
    let mut written_cell = src[selected.raw.clone()].to_owned();
    written_cell.replace_range(
        paragraph.bytes.start - selected.raw.start..paragraph.bytes.end - selected.raw.start,
        &replacement,
    );
    let mut plan = table.cell_plan(row, cell);
    plan.replacements.push((paragraph.bytes, replacement));
    plan.rows[row][cell].raw = written_cell.trim().to_owned().into();

    // A changed line can become a list, delimiter, or attribute directive.
    // Require its new text and the other paragraph payloads to map back to
    // the same cell before letting the canvas keep the edit.
    let paragraphs = table.nested_paragraphs(selected);
    let targeted = paragraphs
        .iter()
        .position(|paragraph| paragraph.source_line == source_line)
        .ok_or(UNMAPPED)?;
    let mut expected = paragraphs
        .into_iter()
        .map(|paragraph| table.unescape(&src[paragraph.bytes]))
        .collect::<Vec<_>>();
    expected[targeted] = value.to_owned();
    plan.nested_paragraph_text = Some(expected);
    verify_plan(&table, table_line, plan).map(|updated| updated.0)
}

pub(crate) fn split_compound_data_list_item(
    source: &str,
    table_line: usize,
    position: (usize, usize),
    source_line: usize,
    visible: &str,
    left: &str,
    right: &str,
) -> Result<CompoundListEdit, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let table =
        LocatedDataTable::with_compound_cells(&document, source, table_line).ok_or(UNMAPPED)?;
    table.split_compound_list_item(&document, position, source_line, visible, left, right)
}

pub(crate) fn organize_compound_data_list_item(
    source: &str,
    table_line: usize,
    position: (usize, usize),
    source_line: usize,
    visible: &str,
    action: crate::list_edit::ListAction,
) -> Result<CompoundListEdit, String> {
    use crate::list_edit::{self, ListAction};

    let document = asciidoc_html5::load_with(source, &preview_options());
    let table =
        LocatedDataTable::with_compound_cells(&document, source, table_line).ok_or(UNMAPPED)?;
    let selected = table
        .editable_cell(position.0, position.1)
        .ok_or(UNMAPPED)?;
    let (_, selection) = table.compound_list_selection(selected, source_line, visible)?;
    let edit = list_edit::edit_item(&selected.value, &selection, action)?;
    let new_item = matches!(action, ListAction::InsertBefore | ListAction::InsertAfter);
    let focus_text = match action {
        ListAction::InsertBefore | ListAction::InsertAfter => Some(list_edit::NEW_ITEM_TEXT),
        ListAction::Up | ListAction::Down => Some(visible),
        ListAction::Delete => None,
    };
    table.apply_compound_list_edit(&document, position, selected, edit, focus_text, new_item)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellBlockInsertionMode {
    Pipe,
    QuotedData,
}

pub(crate) enum QuotedParagraphAction<'a> {
    Split { before: &'a str, after: &'a str },
    Join { second_line: usize },
}

pub(crate) fn edit_quoted_cell_paragraph(
    src: &str,
    table_line: usize,
    position: (usize, usize),
    source_line: usize,
    written: &str,
    action: QuotedParagraphAction<'_>,
) -> Result<(String, usize), String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let table =
        LocatedDataTable::with_compound_cells(&document, src, table_line).ok_or(UNMAPPED)?;
    let cell = table
        .editable_cell(position.0, position.1)
        .ok_or(UNMAPPED)?;
    let (blocks, decoded) = table.compound_cell(cell).ok_or(UNMAPPED)?;
    let (blocks, index, first) = table
        .paragraph_siblings(cell, decoded, blocks, source_line)
        .ok_or(UNMAPPED)?;
    if table.decoded_paragraph(&src[first.bytes.clone()]) != written.trim_end() {
        return Err(UNMAPPED.into());
    }
    let local_range = |paragraph: &NestedParagraph| crate::source::LineRange {
        start: paragraph.source_line - cell.source_line + 1,
        end: paragraph.source_line - cell.source_line
            + 1
            + src[paragraph.bytes.clone()].matches('\n').count(),
    };
    let first_range = local_range(&first);
    let raw = &src[cell.bytes.clone()];
    // Undouble the field's quotes while preserving each physical terminator.
    // The existing paragraph planner can then work on its ordinary AsciiDoc.
    let mut payload = raw.replace("\"\"", "\"");
    if payload.replace('"', "\"\"") != raw || crate::line_ends::to_lf(payload.clone()) != cell.value
    {
        return Err(UNMAPPED.into());
    }
    let terminal = if payload.ends_with('\n') {
        ""
    } else if payload
        .rsplit_once('\n')
        .map_or(cell.record_uses_crlf(src), |(before, _)| {
            before.ends_with('\r')
        })
    {
        "\r\n"
    } else {
        "\n"
    };
    payload.push_str(terminal);
    let (changed, focus, old_count, new_count) = match action {
        QuotedParagraphAction::Split { before, after } => {
            if before.is_empty() || after.is_empty() {
                return Err("Use Insert in table cell to add a paragraph beside this one.".into());
            }
            let (changed, line) =
                crate::block_properties::split_paragraph(&payload, first_range, before, after)
                    .ok_or("This position could not be split safely. Try between two sentences.")?;
            (changed, line, 1, 2)
        }
        QuotedParagraphAction::Join { second_line } => {
            let second = blocks
                .get(index + 1)
                .and_then(|next| table.compound_paragraph(cell, decoded, next))
                .filter(|text| text.source_line == second_line)
                .ok_or(UNMAPPED)?;
            let changed = crate::block_properties::join_paragraphs(
                &payload,
                first_range,
                local_range(&second),
            )
            .ok_or(
                "This boundary carries separate source structure. The paragraphs remain separate.",
            )?;
            (changed, first_range.start, 2, 1)
        }
    };
    let changed = changed.strip_suffix(terminal).ok_or(CHANGED_STRUCTURE)?;
    let expected = crate::line_ends::to_lf(changed.to_owned());
    let mut updated = src.to_owned();
    updated.replace_range(cell.bytes.clone(), &changed.replace('"', "\"\""));
    let checked = asciidoc_html5::load_with(&updated, &options);
    let after = LocatedDataTable::with_compound_cells(&checked, &updated, table_line)
        .ok_or(CHANGED_STRUCTURE)?;
    table.verify_field_replacement(
        &after,
        position,
        &expected,
        Some(DataFieldLayout::ShiftLines {
            from: cell.bytes.end,
            delta: expected.matches('\n').count() as isize
                - cell.value.matches('\n').count() as isize,
        }),
        |old, new| same_data_field(old, src, new, &updated),
    )?;
    let new_cell = after
        .editable_cell(position.0, position.1)
        .ok_or(CHANGED_STRUCTURE)?;
    let (new_blocks, new_decoded) = after.compound_cell(new_cell).ok_or(CHANGED_STRUCTURE)?;
    let (new_blocks, new_index, _) = after
        .paragraph_siblings(new_cell, new_decoded, new_blocks, source_line)
        .ok_or(CHANGED_STRUCTURE)?;
    let unchanged = |(old, new): (&Block<'_>, &Block<'_>)| {
        same_block_kind(old, new) && same_line_endings(old.span().data(), new.span().data())
    };
    let focus_line = cell.source_line + focus - 1;
    let focus_block = index + new_count - 1;
    if index != new_index
        || blocks.len() + new_count != new_blocks.len() + old_count
        || !blocks[..index]
            .iter()
            .copied()
            .zip(new_blocks[..index].iter().copied())
            .all(unchanged)
        || !blocks[index + old_count..]
            .iter()
            .copied()
            .zip(new_blocks[index + new_count..].iter().copied())
            .all(unchanged)
        || new_blocks[index..index + new_count].iter().any(|block| {
            after
                .compound_paragraph(new_cell, new_decoded, block)
                .is_none()
        })
        || after
            .compound_paragraph(new_cell, new_decoded, new_blocks[focus_block])
            .is_none_or(|paragraph| paragraph.source_line != focus_line)
        || blocks[index].id() != new_blocks[index].id()
        || blocks[index].roles() != new_blocks[index].roles()
        || blocks[index].options() != new_blocks[index].options()
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    verify_compound_references(&document, &checked, &options)?;
    Ok((updated, focus_line))
}

pub(crate) fn cell_block_insertion_mode(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
) -> Option<CellBlockInsertionMode> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    if let Some(table) = LocatedTable::new(&document, src, table_line) {
        return (table.cells(row, cell)?.block.style() == ColumnStyle::AsciiDoc)
            .then_some(CellBlockInsertionMode::Pipe);
    }
    let table = LocatedDataTable::with_compound_cells(&document, src, table_line)?;
    table.compound_cell(table.editable_cell(row, cell)?)?;
    Some(CellBlockInsertionMode::QuotedData)
}

#[derive(Clone, Copy)]
pub(crate) enum CellBlockAction {
    MoveUp,
    MoveDown,
    Delete,
}

pub(crate) struct CellBlockOption {
    pub label: String,
    pub move_up: bool,
    pub move_down: bool,
    pub delete: bool,
    pub delete_by_line: Option<usize>,
}

pub(crate) fn cell_blocks(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
) -> Vec<CellBlockOption> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        return LocatedDataTable::with_compound_cells(&document, src, table_line)
            .and_then(|table| {
                let selected = table.editable_cell(row, cell)?;
                let blocks = table.quoted_blocks(selected)?;
                Some(cell_block_options(src, &blocks, None))
            })
            .unwrap_or_default();
    };
    let Some(blocks) = table
        .cells(row, cell)
        .and_then(|cell| table.nested_blocks(cell))
    else {
        return Vec::new();
    };
    cell_block_options(src, &blocks, Some(&table.source))
}

fn cell_block_options(
    src: &str,
    blocks: &[NestedCellBlock<'_>],
    source: Option<&TableSource<'_>>,
) -> Vec<CellBlockOption> {
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let delete_by_line = source
                .and_then(|source| block.deletion_lines(source))
                .map(|range| range.start);
            CellBlockOption {
                label: block.label(),
                move_up: cell_block_change(src, blocks, index, CellBlockAction::MoveUp).is_some(),
                move_down: cell_block_change(src, blocks, index, CellBlockAction::MoveDown)
                    .is_some(),
                delete: (!matches!(block.block, Block::Table(_)) || delete_by_line.is_some())
                    && cell_block_change(src, blocks, index, CellBlockAction::Delete).is_some(),
                delete_by_line,
            }
        })
        .collect()
}

pub(crate) struct CellBlockDeletion<'a> {
    pub(crate) block: &'a Block<'a>,
    pub(crate) source: String,
    pub(crate) removed: LineRange,
    pub(crate) focus_line: usize,
}

pub(crate) fn delete_cell_block_by_line<'a>(
    document: &'a Document<'a>,
    src: &'a str,
    line: usize,
) -> Option<CellBlockDeletion<'a>> {
    let locations = SourceLocations::new(document, src);
    let selector = BlockSelector::new().traverse_documents(true);
    let mut matched = None;
    for owner in document.find_blocks(&selector) {
        let Block::Table(_) = owner else {
            continue;
        };
        let Some(range) = locations
            .range(owner.span())
            .filter(|range| range.start < line && line <= range.end)
        else {
            continue;
        };
        let Some(table) = LocatedTable::new(document, src, range.start) else {
            continue;
        };
        for (row, cells) in table.rows.iter().enumerate() {
            for (cell, owner) in cells.iter().enumerate() {
                let Some(blocks) = table.nested_blocks(owner) else {
                    continue;
                };
                for (index, nested) in blocks.iter().enumerate() {
                    let Some(removed) = nested
                        .deletion_lines(&table.source)
                        .filter(|lines| {
                            // The organizer uses the first attached line, while a
                            // focused figure reports the media macro itself.
                            lines.start == line
                                || (matches!(nested.block, Block::Media(_)) && lines.end == line)
                        })
                    else {
                        continue;
                    };
                    if matched.is_some() {
                        return None;
                    }
                    let next = blocks
                        .get(index + 1)
                        .and_then(|block| locations.range(block.block.span()));
                    let previous = index
                        .checked_sub(1)
                        .and_then(|i| locations.range(blocks[i].block.span()));
                    matched = Some((
                        range.start,
                        row,
                        cell,
                        index,
                        nested.block,
                        removed,
                        next,
                        previous,
                    ));
                }
            }
        }
    }
    let (owner, row, cell, index, block, removed, next, previous) = matched?;
    let source = edit_cell_block(src, owner, row, cell, index, CellBlockAction::Delete).ok()?;
    let lost = src.bytes().filter(|&b| b == b'\n').count()
        - source.bytes().filter(|&b| b == b'\n').count();
    let focus_line = next
        .map(|range| range.start - lost)
        .or_else(|| previous.map(|range| range.start))
        .unwrap_or(owner);
    Some(CellBlockDeletion {
        block,
        source,
        removed,
        focus_line,
    })
}

pub(crate) fn edit_cell_block(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    index: usize,
    action: CellBlockAction,
) -> Result<String, String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        return LocatedDataTable::with_compound_cells(&document, src, table_line)
            .ok_or(UNMAPPED)?
            .edit_quoted_block(&document, (row, cell), index, action);
    };
    let selected = table.cells(row, cell).ok_or(UNMAPPED)?;
    let original = table.nested_blocks(selected).ok_or(UNMAPPED)?;
    let (range, replacement, order) = cell_block_change(src, &original, index, action)
        .ok_or("These cell blocks cannot be reorganized without changing other content.")?;
    let mut payload = src[selected.raw.clone()].to_owned();
    payload.replace_range(
        range.start - selected.raw.start..range.end - selected.raw.start,
        &replacement,
    );
    let mut plan = table.cell_plan(row, cell);
    plan.replacements.push((range, replacement));
    plan.rows[row][cell].raw = payload.trim().to_owned().into();
    let (updated, _, _) = verify_plan(&table, table_line, plan)?;

    let checked = asciidoc_html5::load_with(&updated, &options);
    let checked_table =
        LocatedTable::new(&checked, &updated, table_line).ok_or(CHANGED_STRUCTURE)?;
    let checked_cell = checked_table.cells(row, cell).ok_or(CHANGED_STRUCTURE)?;
    let edited = checked_table
        .nested_blocks(checked_cell)
        .ok_or(CHANGED_STRUCTURE)?;
    if order.len() != edited.len()
        || !order.into_iter().zip(edited).all(|(original_index, new)| {
            let before = &original[original_index];
            same_block_kind(before.block, new.block)
                && same_line_endings(&src[before.bytes.clone()], &updated[new.bytes])
        })
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    Ok(updated)
}

fn cell_block_change(
    src: &str,
    blocks: &[NestedCellBlock<'_>],
    index: usize,
    action: CellBlockAction,
) -> Option<(Range<usize>, String, Vec<usize>)> {
    let selected = blocks.get(index)?;
    let mut order: Vec<_> = (0..blocks.len()).collect();
    let previous = index
        .checked_sub(1)
        .and_then(|previous| blocks.get(previous));
    let next = blocks.get(index + 1);
    if selected.callouts() || next.is_some_and(NestedCellBlock::callouts) {
        return None;
    }
    match action {
        CellBlockAction::Delete => {
            order.remove(index);
            let range = if let Some(before) = previous.filter(|before| {
                src[before.bytes.end..selected.bytes.start]
                    .trim()
                    .is_empty()
            }) {
                before.bytes.end..selected.bytes.end
            } else {
                selected.bytes.clone()
            };
            Some((range, String::new(), order))
        }
        CellBlockAction::MoveUp | CellBlockAction::MoveDown => {
            let move_up = matches!(action, CellBlockAction::MoveUp);
            let (left, right, left_index) = if move_up {
                (previous?, selected, index - 1)
            } else {
                (selected, next?, index)
            };
            if left.callouts()
                || right.callouts()
                || blocks
                    .get(left_index + 2)
                    .is_some_and(NestedCellBlock::callouts)
            {
                return None;
            }
            let gap = src.get(left.bytes.end..right.bytes.start)?;
            if !gap.trim().is_empty() {
                return None;
            }
            order.swap(left_index, left_index + 1);
            Some((
                left.bytes.start..right.bytes.end,
                format!(
                    "{}{gap}{}",
                    &src[right.bytes.clone()],
                    &src[left.bytes.clone()]
                ),
                order,
            ))
        }
    }
}

fn same_block_kind(left: &Block<'_>, right: &Block<'_>) -> bool {
    left.resolved_context() == right.resolved_context()
        && left.resolved_style() == right.resolved_style()
}

pub(crate) fn append_cell_block(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    block: &str,
) -> Result<String, String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let table = LocatedTable::new(&document, src, table_line).ok_or(UNMAPPED)?;
    let selected = table.cells(row, cell).ok_or(UNMAPPED)?;
    let TableCellContent::AsciiDoc(old) = selected.block.content() else {
        return Err("Choose an AsciiDoc cell to insert a block.".into());
    };
    let block = block.trim();
    let standalone = asciidoc_html5::load_with(block, &options);
    let mut blocks = standalone.child_blocks();
    let Some(inserted) = blocks.next().filter(|_| blocks.next().is_none()) else {
        return Err("Choose one block to insert in the selected cell.".into());
    };
    let block = if let Block::Table(nested) = inserted {
        nested_table_source(&standalone, block, nested.span().line(), &table.separator)?
    } else {
        block.replace(&table.separator, &format!("\\{}", table.separator))
    };

    let raw = &src[selected.raw.clone()];
    let end = selected.raw.start + raw.trim_end().len();
    let before = if raw.trim().is_empty() { "\n" } else { "\n\n" };
    // A following cell can have shared the last line of the edited cell.
    // Keep its bytes, but give its indicator a line of its own.
    let shared_line = src[end..]
        .split('\n')
        .next()
        .is_some_and(|tail| !tail.trim().is_empty());
    let after = if shared_line { "\n" } else { "" };
    let addition = crate::line_ends::restore(
        format!("{before}{block}{after}"),
        crate::line_ends::is_crlf(src),
    );
    let mut new_cell = raw.to_owned();
    new_cell.insert_str(end - selected.raw.start, &addition);
    let mut plan = table.cell_plan(row, cell);
    plan.replacements.push((end..end, addition));
    plan.rows[row][cell].raw = new_cell.trim().to_owned().into();
    let (updated, _, _) = verify_plan(&table, table_line, plan)?;

    let checked = asciidoc_html5::load_with(&updated, &options);
    let checked_table =
        LocatedTable::new(&checked, &updated, table_line).ok_or(CHANGED_STRUCTURE)?;
    let selected = checked_table.cells(row, cell).ok_or(CHANGED_STRUCTURE)?;
    let TableCellContent::AsciiDoc(new) = selected.block.content() else {
        return Err(CHANGED_STRUCTURE.into());
    };
    let Some((last, retained)) = new.blocks().split_last() else {
        return Err(CHANGED_STRUCTURE.into());
    };
    if !same_block_kind(last, inserted)
        || matches!((inserted, last), (Block::Table(before), Block::Table(after)) if !equivalent_table_cells(before, after))
        || old.blocks().len() != retained.len()
        || !old.blocks().iter().zip(retained).all(|(original, new)| {
            same_block_kind(original, new)
                && same_line_endings(
                    original.span().data().trim_end(),
                    new.span().data().trim_end(),
                )
        })
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    Ok(updated)
}

// These containers render each child paragraph as a separate editable host.
// In particular, a compact NOTE: paragraph does not have that wrapper.
fn quoted_cell_container(block: &Block<'_>) -> bool {
    matches!(
        block,
        Block::Admonition(_) | Block::Quote(_) | Block::CompoundDelimited(_)
    ) && block.child_blocks().next().is_some()
}

fn insertable_quoted_block(block: &Block<'_>) -> bool {
    match block {
        Block::Simple(paragraph) => paragraph.style() == SimpleBlockStyle::Paragraph,
        Block::Admonition(note) if note.content().is_some() => true,
        Block::List(list) => {
            matches!(list.type_(), ListType::Ordered | ListType::Unordered) && !list.is_checklist()
        }
        _ => quoted_cell_container(block) && block.child_blocks().all(insertable_quoted_block),
    }
}

pub(crate) fn append_quoted_cell_block(
    src: &str,
    table_line: usize,
    position: (usize, usize),
    block: &str,
) -> Result<(String, usize), String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let table =
        LocatedDataTable::with_compound_cells(&document, src, table_line).ok_or(UNMAPPED)?;
    let selected = table
        .editable_cell(position.0, position.1)
        .ok_or(UNMAPPED)?;
    let (old_blocks, _) = table.compound_cell(selected).ok_or(UNMAPPED)?;
    let block = crate::line_ends::to_lf(block.trim().to_owned());
    let standalone = asciidoc_html5::load_with(&block, &options);
    let mut blocks = standalone.child_blocks();
    let inserted = blocks
        .next()
        .filter(|_| blocks.next().is_none())
        .filter(|inserted| same_line_endings(inserted.span().data().trim_end(), &block))
        .ok_or("Enter one block for the selected table cell.")?;
    if !insertable_quoted_block(inserted) {
        return Err("Choose text or a list that can be edited in this table cell.".into());
    }
    // Consecutive lists inside a data cell can join into one list. An empty
    // block attribute list separates them without changing either list's style.
    let boundary = if matches!(
        (old_blocks.last(), inserted),
        (Some(Block::List(_)), Block::List(_))
    ) && inserted.attrlist().is_none()
        && inserted.title_source().is_none()
    {
        "[]\n"
    } else {
        ""
    };
    let gap = if selected.value.is_empty() {
        ""
    } else {
        "\n\n"
    };
    let addition = format!("{gap}{boundary}{block}");
    let raw = crate::line_ends::restore(
        addition.replace('"', "\"\""),
        selected.record_uses_crlf(src),
    );
    let expected = format!("{}{addition}", selected.value);
    let mut updated = src.to_owned();
    updated.insert_str(selected.bytes.end, &raw);

    let checked = asciidoc_html5::load_with(&updated, &options);
    let after = LocatedDataTable::with_compound_cells(&checked, &updated, table_line)
        .ok_or(CHANGED_STRUCTURE)?;
    table.verify_field_replacement(
        &after,
        position,
        &expected,
        Some(DataFieldLayout::ShiftLines {
            from: selected.bytes.end,
            delta: addition.matches('\n').count() as isize,
        }),
        |old, new| same_data_field(old, src, new, &updated),
    )?;
    let new_cell = after
        .editable_cell(position.0, position.1)
        .ok_or(CHANGED_STRUCTURE)?;
    let (new_blocks, decoded) = after.compound_cell(new_cell).ok_or(CHANGED_STRUCTURE)?;
    let (last, retained) = new_blocks.split_last().ok_or(CHANGED_STRUCTURE)?;
    if !same_block_kind(last, inserted)
        || !same_compound_outline(inserted, last)
        || !same_line_endings(last.span().data().trim_end(), &format!("{boundary}{block}"))
        || old_blocks.len() != retained.len()
        || !old_blocks.iter().zip(retained).all(|(original, new)| {
            same_block_kind(original, new)
                && same_line_endings(original.span().data(), new.span().data())
        })
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    let (focus, _) = after
        .compound_texts(new_cell, decoded, last)
        .into_iter()
        .next()
        .ok_or("The new block has no editable text in this cell.")?;
    verify_compound_references(&document, &checked, &options)?;
    Ok((updated, focus.source_line))
}

fn equivalent_table_cells(before: &TableBlock<'_>, after: &TableBlock<'_>) -> bool {
    equivalent_table_cells_with(before, after, |html| html.trim().to_owned())
}

fn equivalent_table_cells_with(
    before: &TableBlock<'_>,
    after: &TableBlock<'_>,
    signature: impl Fn(&str) -> String,
) -> bool {
    let rows = |table: &TableBlock<'_>| {
        table
            .header_row()
            .into_iter()
            .chain(table.body_rows())
            .chain(table.footer_row())
            .map(|row| {
                row.cells()
                    .iter()
                    .map(TableCell::content)
                    .map(|content| match content {
                        TableCellContent::Simple(cell) => Some(signature(cell.rendered_html())),
                        TableCellContent::AsciiDoc(_) => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    before.columns() == after.columns()
        && before.header_row().is_some() == after.header_row().is_some()
        && before.footer_row().is_some() == after.footer_row().is_some()
        && rows(before) == rows(after)
}

fn portable_quoted_padding(src: &str, line: usize) -> Option<()> {
    let src = crate::line_ends::to_lf(src.to_owned());
    let options = preview_options();
    let parsed = asciidoc_html5::load_with(&src, &options);
    let (before, table_source) = located_data_table_source(&parsed, &src, line)?;
    let mut body = String::new();
    for line in src[table_source.body.clone()].lines() {
        body.push_str(published_data_row(line));
        body.push('\n');
    }
    let mut normalized = src.clone();
    normalized.replace_range(table_source.body, &body);
    let document = asciidoc_html5::load_with(&normalized, &options);
    let (after, _) = located_data_table_source(&document, &normalized, line)?;
    (equivalent_table_cells_with(before, after, normalized_rendered_padding)
        && table_cells(before)
            .zip(table_cells(after))
            .all(|(old, new)| {
                let (TableCellContent::AsciiDoc(old), TableCellContent::AsciiDoc(new)) =
                    (old.content(), new.content())
                else {
                    return true;
                };
                old.title() == new.title()
                    && old.is_inline() == new.is_inline()
                    && old.blocks().len() == new.blocks().len()
                    && old.blocks().iter().zip(new.blocks()).all(|(old, new)| {
                        same_block_kind(old, new)
                            && (old.span().data() == new.span().data()
                                || same_padded_compound_paragraph(old, new))
                    })
            }))
    .then_some(())
}

fn table_cells<'a>(table: &'a TableBlock<'a>) -> impl Iterator<Item = &'a TableCell<'a>> {
    table
        .header_row()
        .into_iter()
        .chain(table.body_rows())
        .chain(table.footer_row())
        .flat_map(|row| row.cells())
}

fn normalized_rendered_padding(html: &str) -> String {
    html.trim()
        .lines()
        .map(published_data_row)
        .collect::<Vec<_>>()
        .join("\n")
}

fn same_padded_compound_paragraph(old: &Block<'_>, new: &Block<'_>) -> bool {
    // Whitespace in other blocks can be significant, such as a listing or
    // passthrough. Only a flow paragraph can rely on this rendering proof.
    let (Block::Simple(old_body), Block::Simple(new_body)) = (old, new) else {
        return false;
    };
    old_body.style() == SimpleBlockStyle::Paragraph
        && new_body.style() == SimpleBlockStyle::Paragraph
        && old.id() == new.id()
        && old.roles() == new.roles()
        && old.options() == new.options()
        && old.title() == new.title()
        && old_body
            .content()
            .original()
            .data()
            .lines()
            .map(published_data_row)
            .eq(new_body.content().original().data().lines())
        && normalized_rendered_padding(old_body.content().rendered_html())
            == normalized_rendered_padding(new_body.content().rendered_html())
}

pub(crate) fn can_convert_data_table(src: &str, line: usize) -> bool {
    let document = asciidoc_html5::load_with(src, &preview_options());
    located_data_table(&document, src, line).is_some_and(|(table, source)| {
        conversion_separator(table, &source)
            .is_some_and(|separator| conversion_covers_final_fields(table, &source, separator))
    })
}

/// Changes raw data delimiters only when every rendered cell and the table's
/// layout can be recovered as editable, individually delimited cells.
pub(crate) fn convert_data_table(src: &str, line: usize) -> Result<String, String> {
    let options = preview_options();
    let before = asciidoc_html5::load_with(src, &options);
    let (table, physical) = located_data_table(&before, src, line).ok_or(UNMAPPED)?;
    let separator = conversion_separator(table, &physical).ok_or(
        "The editor and the PDF publisher interpret this table’s cell boundaries differently.",
    )?;
    if !conversion_covers_final_fields(table, &physical, separator) {
        return Err(
            "The final fields do not form a complete table row. The original data was kept intact."
                .into(),
        );
    }
    let metadata = crate::table_edit::without_data_layout(&src[physical.metadata.clone()]).ok_or(
        "The data format and separator could not be separated from these table properties.",
    )?;
    let opener = &src[physical.metadata.end..physical.body.start];
    let delimiter = opener.trim_end();
    // The usual pipe fence would close the enclosing table. The exclamation
    // fence already belongs to this nested table and can also delimit its
    // individually marked cells.
    let target_separator = if delimiter.starts_with('!') { '!' } else { '|' };
    let fence = format!("{target_separator}{}", &delimiter[1..]);
    let first_cell = format!("{target_separator} ");
    let next_cell = format!(" {target_separator} ");
    let escaped_separator = format!("\\{target_separator}");
    let ending = if opener.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut body = String::new();
    let rows = table
        .header_row()
        .into_iter()
        .chain(table.body_rows())
        .chain(table.footer_row());
    for (index, row) in rows.enumerate() {
        let fields = row
            .cells()
            .iter()
            .map(|cell| {
                let range = physical.original_range(cell.span())?;
                let authored = src.get(range.clone())?;
                let decoded = match table.data_format() {
                    DataFormat::Csv | DataFormat::Tsv
                        if src[..range.start].ends_with('"')
                            && src[range.end..].starts_with('"') =>
                    {
                        authored.replace("\"\"", "\"")
                    }
                    DataFormat::Dsv => authored.replace(&format!("\\{separator}"), separator),
                    _ => authored.to_owned(),
                };
                Some(decoded.replace(target_separator, &escaped_separator))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(UNMAPPED)?;
        body.push_str(&first_cell);
        body.push_str(&fields.join(&next_cell));
        body.push_str(ending);
        if index == 0 && table.header_row().is_some() {
            body.push_str(ending);
        }
    }
    let mut updated = src.to_owned();
    let closing = physical.body.end + delimiter.len();
    updated.replace_range(
        physical.metadata.start..closing,
        &format!(
            "{metadata}{fence}{}{body}{fence}",
            &opener[delimiter.len()..]
        ),
    );

    let checked = asciidoc_html5::load_with(&updated, &options);
    let after = LocatedTable::new(&checked, &updated, line).ok_or(CHANGED_STRUCTURE)?;
    if table.id() != after.block.id()
        || table.title() != after.block.title()
        || !equivalent_table_cells(table, after.block)
    {
        return Err("The rendered table could change. The original data was kept intact.".into());
    }
    Ok(updated)
}

fn located_data_table<'a>(
    document: &'a Document<'_>,
    src: &'a str,
    line: usize,
) -> Option<(&'a TableBlock<'a>, TableSource<'a>)> {
    let (table, source) = located_data_table_source(document, src, line)?;
    let simple = table
        .header_row()
        .into_iter()
        .chain(table.body_rows())
        .chain(table.footer_row())
        .all(|row| {
            row.cells()
                .iter()
                .all(|cell| matches!(cell.content(), TableCellContent::Simple(_)))
        });
    simple.then_some((table, source))
}

fn located_data_table_source<'a>(
    document: &'a Document<'_>,
    src: &'a str,
    line: usize,
) -> Option<(&'a TableBlock<'a>, TableSource<'a>)> {
    let locations = SourceLocations::new(document, src);
    let mut blocks = document
        .find_blocks(&BlockSelector::new().traverse_documents(true))
        .filter_map(|block| {
            let Block::Table(table) = block else {
                return None;
            };
            let span = table.span();
            let lines = locations.range(span)?;
            (span.col() == 1 && lines.start == line).then_some((table, lines))
        });
    let (table, lines) = blocks.next()?;
    if blocks.next().is_some() || table.data_format() == DataFormat::Psv {
        return None;
    }
    Some((table, TableSource::new(src, lines, table.span().line())?))
}

fn data_separator<'a>(table: &'a TableBlock<'a>) -> Option<&'a str> {
    let default = match table.data_format() {
        DataFormat::Csv => ",",
        DataFormat::Tsv => "\t",
        DataFormat::Dsv => ":",
        DataFormat::Psv => return None,
    };
    let separator = table
        .attrlist()
        .and_then(|attributes| attributes.named_attribute("separator"))
        .map(|attribute| attribute.value())
        .filter(|value| !value.is_empty())
        .unwrap_or(default);
    // Both converters recognize the stand-alone tab escape. A mixed string
    // containing that escape is expanded only in the Rust parser.
    if separator == "\\t" {
        Some("\t")
    } else {
        (!separator.contains("\\t")).then_some(separator)
    }
}

fn published_data_row(line: &str) -> &str {
    line.trim_end_matches(['\0', '\t', '\x0b', '\x0c', '\r', ' '])
}

fn conversion_covers_final_fields(
    table: &TableBlock<'_>,
    source: &TableSource<'_>,
    separator: &str,
) -> bool {
    // Both converters can omit trailing cells that do not fill a whole row.
    // Comparing only the rendered rows would allow conversion to erase them.
    let last = table
        .footer_row()
        .or_else(|| table.body_rows().last())
        .or_else(|| table.header_row())
        .and_then(|row| row.cells().last());
    let Some(range) = last.and_then(|cell| source.original_range(cell.span())) else {
        return false;
    };
    let Some(mut tail) = source.src.get(range.end..source.body.end) else {
        return false;
    };
    if matches!(table.data_format(), DataFormat::Csv | DataFormat::Tsv)
        && source.src[..range.start].ends_with('"')
        && let Some(unquoted) = tail.strip_prefix('"')
    {
        tail = unquoted;
    }
    tail.trim().is_empty()
        && !tail
            .split('\n')
            .next()
            .is_some_and(|line| line.contains(separator))
}

fn conversion_separator<'a>(
    table: &'a TableBlock<'a>,
    source: &TableSource<'_>,
) -> Option<&'a str> {
    let separator = data_separator(table)?;
    let body = &source.src[source.body.clone()];
    if table.data_format() == DataFormat::Dsv {
        let escaped = format!("\\{separator}");
        let mut lines = body.lines().peekable();
        while let Some(line) = lines.next() {
            if published_data_row(line).ends_with(&escaped)
                && lines
                    .peek()
                    .is_some_and(|next| !published_data_row(next).is_empty())
            {
                return None;
            }
        }
    }
    if published_data_row(separator) == separator
        || !body.lines().any(|line| {
            let published_end = published_data_row(line).len();
            line.match_indices(separator)
                .any(|(start, _)| start + separator.len() > published_end)
        })
    {
        return Some(separator);
    }

    // Check the effect of the publisher's line normalization when it could
    // remove a separator. Reparse the whole table so multiline quotes and
    // physical rows that belong together stay within the converter's model.
    let mut normalized = String::new();
    for line in body.lines() {
        normalized.push_str(published_data_row(line));
        normalized.push('\n');
    }
    let mut draft = source.src.to_owned();
    draft.replace_range(source.body.clone(), &normalized);
    let document = asciidoc_html5::load_with(&draft, &preview_options());
    let (checked, _) = located_data_table(&document, &draft, source.source_line)?;
    equivalent_table_cells(table, checked).then_some(separator)
}

const UNPLACED_RECORD: &str =
    "The final record boundaries could not be matched to the published table.";

pub(crate) fn final_data_row_status(src: &str, line: usize) -> Option<Result<(), &'static str>> {
    final_data_row_completion(src, line).map(|result| result.map(|_| ()))
}

pub(crate) fn complete_final_data_row(
    src: &str,
    line: usize,
) -> Result<(String, usize), &'static str> {
    final_data_row_completion(src, line).unwrap_or(Err("This table has no incomplete final row."))
}

fn final_data_row_completion(
    src: &str,
    line: usize,
) -> Option<Result<(String, usize), &'static str>> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let (block, source) = located_data_table(&document, src, line)?;
    let separator = data_separator(block)?;
    if conversion_covers_final_fields(block, &source, separator) {
        return None;
    }
    let Some(table) = LocatedDataTable::mapped_records(block, source) else {
        return Some(Err(UNPLACED_RECORD));
    };
    Some(
        table
            .unplaced_start
            .ok_or(UNPLACED_RECORD)
            .and_then(|start| table.complete_record(start)),
    )
}

struct DataCell<'a> {
    bytes: Range<usize>,
    field: Range<usize>,
    block: &'a TableCell<'a>,
    source_line: usize,
    quoted: bool,
    value: String,
}

struct DataRow<'a> {
    // The full records this visible row touches. Adjacent rows can share
    // this range, so column operations use the individual field spans.
    bytes: Range<usize>,
    cells: Vec<DataCell<'a>>,
}

struct DataRecord {
    bytes: Range<usize>,
    first_cell: usize,
    end_cell: usize,
}

#[derive(Default)]
struct DataRangeValue<'a> {
    source: String,
    html: Option<&'a str>,
}

struct LocatedDataTable<'a> {
    block: &'a TableBlock<'a>,
    source: TableSource<'a>,
    rows: Vec<DataRow<'a>>,
    records: Vec<DataRecord>,
    separator: &'a str,
    unplaced_start: Option<usize>,
}

#[derive(Clone, Copy)]
enum DataBreakEdit {
    InsertBefore(usize),
    RemoveBefore(usize),
    InsertInline,
    RemoveInline,
}

#[derive(Clone, Copy)]
enum DataFieldLayout {
    PreserveLines,
    ShiftLines { from: usize, delta: isize },
}

impl DataBreakEdit {
    fn field_layout(self) -> DataFieldLayout {
        match self {
            Self::InsertBefore(from) => DataFieldLayout::ShiftLines { from, delta: 1 },
            Self::RemoveBefore(from) => DataFieldLayout::ShiftLines { from, delta: -1 },
            Self::InsertInline | Self::RemoveInline => DataFieldLayout::PreserveLines,
        }
    }
}

impl<'a> LocatedDataTable<'a> {
    fn with_ragged(document: &'a Document<'_>, src: &'a str, line: usize) -> Option<Self> {
        let (block, source) = located_data_table_source(document, src, line)?;
        let table = Self::mapped_records(block, source)?;
        if table.unplaced_start.is_some()
            || (!table.rows_are_records() && !table.publisher_row_roles_agree())
        {
            return None;
        }
        // Moving whole CSV/TSV fields is independent of the text editing
        // model. Require a proven mapping for every compound field before
        // allowing structural actions on a mixed table.
        for field in table.rows.iter().flat_map(|row| &row.cells) {
            if !matches!(field.block.content(), TableCellContent::Simple(_)) {
                table.quoted_blocks(field)?;
            }
        }
        Some(table)
    }

    // A plain field next to formatted paragraphs still edits as one field.
    // Keep rectangular paste/clear on the simple-only path.
    fn with_text_cells(document: &'a Document<'_>, src: &'a str, line: usize) -> Option<Self> {
        Self::with_editable_cells(document, src, line)
            .or_else(|| Self::with_compound_cells(document, src, line))
    }

    fn with_editable_cells(document: &'a Document<'_>, src: &'a str, line: usize) -> Option<Self> {
        let (block, source) = located_data_table(document, src, line)?;
        let table = Self::mapped_records(block, source)?;
        let proved = match table.unplaced_start {
            None => table.rows_are_records() || table.publisher_row_roles_agree(),
            Some(start) => {
                // Confirm the publisher reads the same earlier records.
                // Completion validates the rest, including a shared tail.
                let proved_end = start.max(table.records.last()?.bytes.end);
                table.publisher_row_roles_agree_through(proved_end)
                    && table.complete_record(start).is_ok()
            }
        };
        proved.then_some(table)
    }

    fn with_compound_cells(document: &'a Document<'_>, src: &'a str, line: usize) -> Option<Self> {
        let (block, source) = located_data_table_source(document, src, line)?;
        if block.data_format() == DataFormat::Dsv {
            return None;
        }
        let table = Self::mapped_records(block, source)?;
        (table.unplaced_start.is_none() && table.publisher_row_roles_agree()).then_some(table)
    }

    fn rows_are_records(&self) -> bool {
        let columns = self.block.columns().len();
        self.records
            .iter()
            .all(|record| record.end_cell - record.first_cell == columns)
    }

    fn mapped_records(block: &'a TableBlock<'a>, source: TableSource<'a>) -> Option<Self> {
        let src = source.src;
        let separator = data_separator(block)?;
        if separator.contains(['\\', '"', '\r', '\n', '\0']) {
            return None;
        }

        let mut body_lines = source
            .lines
            .iter()
            .filter(|(byte, text)| source.body.contains(byte) && !text.trim().is_empty())
            .peekable();
        let columns = block.columns().len();
        if columns == 0 {
            return None;
        }
        let parsed_rows = block
            .header_row()
            .into_iter()
            .chain(block.body_rows())
            .chain(block.footer_row());
        let mut parsed_cells = Vec::new();
        for row in parsed_rows {
            if row.cells().len() != columns {
                return None;
            }
            for block_cell in row.cells() {
                parsed_cells.push((block_cell, source.original_range(block_cell.span())?));
            }
        }
        let mut records = Vec::new();
        let mut cells = Vec::new();
        let mut unplaced_in_last_record = None;
        let mut quoted_padding = false;
        // Establish physical record boundaries independently of the visible
        // rows. A quoted field can span lines, and one record can contribute
        // fields to more than one visible row.
        let escaped_separator = format!("\\{separator}");
        while cells.len() < parsed_cells.len() {
            let (byte, first_line) = body_lines.next()?;
            let mut end = byte + first_line.find('\n')?;
            let first_cell = cells.len();
            let mut end_cell = first_cell;
            while let Some((_, span)) = parsed_cells.get(end_cell) {
                if span.start > end {
                    break;
                }
                if span.end > end {
                    end = span.end + src.get(span.end..source.body.end)?.find('\n')?;
                }
                end_cell += 1;
            }
            let mut remaining = src.get(*byte..end)?.trim_end_matches('\r');
            while body_lines.next_if(|(next, _)| *next < end).is_some() {}
            let mut field = *byte;
            // Asciidoctor strips trailing ASCII padding before recognizing
            // delimiters. Preserve DSV padding at an escape whose source
            // span proves it continues into the next line.
            let (earlier_lines, last_line) = remaining.rsplit_once('\n').unwrap_or(("", remaining));
            let mut line_start = *byte;
            let mut discarded = Vec::new();
            for line in earlier_lines.split_inclusive('\n') {
                let raw = line.trim_end_matches(['\r', '\n']);
                let published = published_data_row(raw);
                if raw != published
                    && !(block.data_format() == DataFormat::Dsv
                        && published.ends_with(&escaped_separator))
                {
                    if block.data_format() == DataFormat::Dsv
                        || !raw[published.len()..]
                            .bytes()
                            .all(|byte| matches!(byte, b' ' | b'\t'))
                    {
                        return None;
                    }
                    discarded.push(line_start + published.len());
                }
                line_start += line.len();
            }
            let published = published_data_row(last_line);
            if block.data_format() == DataFormat::Dsv
                && body_lines.peek().is_some()
                && published.ends_with(&escaped_separator)
            {
                return None;
            }
            let published_end = field + remaining.len() - last_line.len() + published.len();
            let published_length = published_end - field;
            if block.data_format() != DataFormat::Dsv
                && separator == "\t"
                && remaining[published_length..].contains('\t')
            {
                // The input reader ignores terminal tabs. Keep their original
                // bytes in the record but outside all quoted or unquoted fields.
                remaining = &remaining[..published_length];
            }
            let mut last = false;
            for (block_cell, parsed) in &parsed_cells[first_cell..end_cell] {
                if last {
                    return None;
                }
                let (payload, delimiter, quoted) =
                    data_payload(remaining, separator, block.data_format())?;
                let bytes = field + payload.start..field + payload.end;
                // A terminal empty field can have its zero-width AST span
                // after the carriage return in CRLF source.
                let terminal_cr = bytes.is_empty()
                    && delimiter.is_none()
                    && *parsed == (end..end)
                    && src.get(bytes.end..end) == Some("\r");
                if *parsed != bytes && !terminal_cr {
                    return None;
                }
                cells.push(DataCell {
                    value: decode_data_value(&src[bytes.clone()], separator, block.data_format()),
                    bytes,
                    field: field..field + delimiter.unwrap_or(remaining.len()),
                    block: block_cell,
                    source_line: source.source_line
                        + block_cell.span().line().checked_sub(source.parsed_line)?,
                    quoted,
                });
                if let Some(delimiter) = delimiter {
                    let next = delimiter + separator.len();
                    if field + next > published_end {
                        return None;
                    }
                    field += next;
                    remaining = &remaining[next..];
                } else {
                    last = true;
                }
            }
            if !last {
                // The last rendered cell can precede fields
                // which belong to an incomplete row in the same record.
                if end_cell != parsed_cells.len() {
                    return None;
                }
                unplaced_in_last_record = Some(field);
            }
            if !discarded.is_empty() {
                // Only padding inside an exactly mapped, quoted text field
                // can be presentation-neutral. Record separators stay exact.
                if discarded.into_iter().any(|byte| {
                    !cells[first_cell..end_cell].iter().any(|cell| {
                        cell.quoted
                            && cell.block.style() != ColumnStyle::Literal
                            && cell.bytes.contains(&byte)
                    })
                }) {
                    return None;
                }
                quoted_padding = true;
            }
            records.push(DataRecord {
                bytes: *byte..end + 1,
                first_cell,
                end_cell,
            });
        }
        let unplaced_start =
            unplaced_in_last_record.or_else(|| body_lines.next().map(|(byte, _)| *byte));
        let mut rows = Vec::new();
        let mut cells = cells.into_iter().peekable();
        let mut record = 0;
        while cells.peek().is_some() {
            let first = rows.len() * columns;
            let start = records.get(record)?.bytes.start;
            while records.get(record)?.end_cell < first + columns {
                record += 1;
            }
            rows.push(DataRow {
                bytes: start..records[record].bytes.end,
                cells: cells.by_ref().take(columns).collect(),
            });
            if records[record].end_cell == first + columns {
                record += 1;
            }
        }
        if quoted_padding {
            portable_quoted_padding(src, source.source_line)?;
        }
        Some(Self {
            block,
            source,
            rows,
            records,
            separator,
            unplaced_start,
        })
    }

    fn projections(&self) -> Vec<CellProjection> {
        let protected = self.protected_source_start();
        self.rows
            .iter()
            .take_while(|row| row.bytes.end <= protected)
            .enumerate()
            .flat_map(|(row, record)| {
                record
                    .cells
                    .iter()
                    .enumerate()
                    .filter(|(_, field)| matches!(field.block.content(), TableCellContent::Simple(_)))
                    .map(move |(cell, value)| CellProjection {
                        row,
                        cell,
                        source_line: value.source_line,
                        source: value.value.clone(),
                        paragraph_line: None,
                        relative_paragraph: false,
                        list_item: None,
                        empty_compound: false,
                        quoted_text: None,
                        wrapper: cell_wrapper(value.block.style()),
                        escaped_separator: None,
                        preserve_soft_breaks: value.value.contains('\n'),
                        data_hard_break: self.hard_break_kind(value),
                    })
            })
            .collect()
    }

    fn compound_projections(&self) -> Vec<CellProjection> {
        let mut projections = self.projections();
        for (row, record) in self.rows.iter().enumerate() {
            for (cell, value) in record.cells.iter().enumerate() {
                let Some((blocks, decoded)) = self.compound_cell(value) else {
                    continue;
                };
                if blocks.is_empty() && value.value.is_empty() {
                    projections.push(CellProjection {
                        row,
                        cell,
                        source_line: value.source_line,
                        source: String::new(),
                        paragraph_line: None,
                        relative_paragraph: false,
                        list_item: None,
                        empty_compound: true,
                        quoted_text: None,
                        wrapper: None,
                        escaped_separator: None,
                        preserve_soft_breaks: false,
                        data_hard_break: None,
                    });
                    continue;
                }
                for block in blocks {
                    projections.extend(self.compound_texts(value, decoded, block).into_iter().map(
                        |(paragraph, list_item)| CellProjection {
                            row,
                            cell,
                            source_line: paragraph.source_line,
                            source: self.decoded_paragraph(&self.source.src[paragraph.bytes]),
                            paragraph_line: Some(paragraph.wrapper_line),
                            relative_paragraph: decoded.is_some(),
                            list_item,
                            empty_compound: false,
                            quoted_text: list_item.is_none().then_some(paragraph.kind),
                            wrapper: Some("paragraph"),
                            escaped_separator: None,
                            preserve_soft_breaks: false,
                            data_hard_break: None,
                        },
                    ));
                }
            }
        }
        projections
    }

    fn compound_cell<'b>(
        &self,
        cell: &'b DataCell<'a>,
    ) -> Option<(&'b [Block<'b>], Option<&'b str>)> {
        let TableCellContent::AsciiDoc(content) = cell.block.content() else {
            return None;
        };
        if self.block.data_format() == DataFormat::Dsv
            || !cell.quoted
            || content.title().is_some()
            || content.is_inline()
        {
            return None;
        }
        let decoded = content.decoded_csv_source();
        let payload = decoded.unwrap_or(self.source.src.get(cell.bytes.clone())?);
        (crate::line_ends::to_lf(payload.to_owned()) == cell.value)
            .then(|| (content.blocks(), decoded))
    }

    fn decoded_paragraph(&self, raw: &str) -> String {
        decode_data_value(raw, self.separator, self.block.data_format())
    }

    // Keep block operations in physical bytes. A decoded AsciiDoc cell has
    // different offsets wherever a quotation mark was doubled in CSV/TSV.
    fn quoted_blocks<'b>(&self, cell: &'b DataCell<'a>) -> Option<Vec<NestedCellBlock<'b>>> {
        let (blocks, decoded) = self.compound_cell(cell)?;
        let mut previous_end = cell.bytes.start;
        blocks
            .iter()
            .map(|block| {
                if !insertable_quoted_block(block) {
                    return None;
                }
                let span = block.span();
                let text = self.map_compound_text(cell, decoded, span, span.line())?;
                if text.bytes.is_empty() || text.bytes.start < previous_end {
                    return None;
                }
                previous_end = text.bytes.end;
                Some(NestedCellBlock {
                    block,
                    bytes: text.bytes,
                })
            })
            .collect()
    }

    fn edit_quoted_block(
        &self,
        document: &Document<'_>,
        position: (usize, usize),
        index: usize,
        action: CellBlockAction,
    ) -> Result<String, String> {
        let src = self.source.src;
        let cell = self.editable_cell(position.0, position.1).ok_or(UNMAPPED)?;
        let original = self.quoted_blocks(cell).ok_or(UNMAPPED)?;
        let (mut range, replacement, order) = cell_block_change(src, &original, index, action)
            .ok_or("These cell blocks cannot be reorganized without changing other content.")?;
        // Deleting the first block leaves no previous sibling to own the gap.
        // A leading blank line inside the quotes would change the field.
        if matches!(action, CellBlockAction::Delete)
            && index == 0
            && let Some(next) = original.get(1)
            && src[range.end..next.bytes.start].trim().is_empty()
        {
            range.end = next.bytes.start;
        }
        let mut field = src[cell.bytes.clone()].to_owned();
        field.replace_range(
            range.start - cell.bytes.start..range.end - cell.bytes.start,
            &replacement,
        );
        let expected = self.decoded_paragraph(&field);
        let mut updated = src.to_owned();
        updated.replace_range(range, &replacement);
        let options = preview_options();
        let checked = asciidoc_html5::load_with(&updated, &options);
        let after =
            LocatedDataTable::with_compound_cells(&checked, &updated, self.source.source_line)
                .ok_or(CHANGED_STRUCTURE)?;
        self.verify_field_replacement(
            &after,
            position,
            &expected,
            Some(DataFieldLayout::ShiftLines {
                from: cell.bytes.end,
                delta: expected.matches('\n').count() as isize
                    - cell.value.matches('\n').count() as isize,
            }),
            |old, new| same_data_field(old, src, new, &updated),
        )?;
        let edited = after
            .editable_cell(position.0, position.1)
            .and_then(|cell| after.quoted_blocks(cell))
            .ok_or(CHANGED_STRUCTURE)?;
        if order.len() != edited.len()
            || !order.into_iter().zip(edited).all(|(index, new)| {
                let old = &original[index];
                same_block_kind(old.block, new.block)
                    && same_compound_outline(old.block, new.block)
                    && src[old.bytes.clone()] == updated[new.bytes]
            })
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        verify_compound_references(document, &checked, &options)?;
        Ok(updated)
    }

    fn compound_texts(
        &self,
        cell: &DataCell<'_>,
        decoded: Option<&str>,
        block: &Block<'_>,
    ) -> Vec<(NestedParagraph, Option<CompoundListPosition>)> {
        let mut texts = Vec::new();
        if let Block::List(list) = block {
            self.compound_list_texts(cell, decoded, list, &mut texts);
        } else if quoted_cell_container(block) {
            for child in block.child_blocks() {
                texts.extend(self.compound_texts(cell, decoded, child));
            }
        } else if let Block::Admonition(note) = block
            && let Some(content) = note.content()
            && let Some(mut text) =
                self.map_compound_text(cell, decoded, content.original(), note.span().line())
        {
            text.kind = QuotedCellText::CompactAdmonition;
            texts.push((text, None));
        } else if let Some(mapped) = self.compound_paragraph(cell, decoded, block) {
            texts.push((mapped, None));
        }
        // Keep the first body host as the insertion focus. Each title is a
        // second independent span, excluding the dot, caption and number.
        if !texts.is_empty()
            && let Some(title) = block.title_source()
            && let Some(mut text) =
                self.map_compound_text(cell, decoded, title, block.span().line())
        {
            text.kind = QuotedCellText::Title {
                caption: block.caption().map(str::to_owned),
            };
            texts.push((text, None));
        }
        texts
    }

    // Splitting and joining operate on siblings at the selected depth only.
    // The paragraph planner checks the same boundary in the decoded field.
    fn paragraph_siblings<'b>(
        &self,
        cell: &DataCell<'_>,
        decoded: Option<&str>,
        blocks: &'b [Block<'b>],
        source_line: usize,
    ) -> Option<(Vec<&'b Block<'b>>, usize, NestedParagraph)> {
        let mut groups = vec![blocks.iter().collect::<Vec<_>>()];
        while let Some(group) = groups.pop() {
            for (index, &block) in group.iter().enumerate() {
                if let Some(text) = self.compound_paragraph(cell, decoded, block)
                    && text.source_line == source_line
                {
                    return Some((group, index, text));
                }
                if quoted_cell_container(block) {
                    groups.push(block.child_blocks().collect());
                }
            }
        }
        None
    }

    fn compound_paragraph(
        &self,
        cell: &DataCell<'_>,
        decoded: Option<&str>,
        block: &Block<'_>,
    ) -> Option<NestedParagraph> {
        let Block::Simple(paragraph) = block else {
            return None;
        };
        if paragraph.style() != SimpleBlockStyle::Paragraph {
            return None;
        }
        self.map_compound_text(
            cell,
            decoded,
            paragraph.content().original(),
            paragraph.span().line(),
        )
    }

    fn compound_list_texts<'b>(
        &self,
        cell: &DataCell<'_>,
        decoded: Option<&str>,
        list: &'b ListBlock<'b>,
        texts: &mut Vec<(NestedParagraph, Option<CompoundListPosition>)>,
    ) {
        if !matches!(list.type_(), ListType::Ordered | ListType::Unordered) {
            return;
        }
        let siblings = list.child_blocks().count();
        for (index, item) in list.child_blocks().enumerate() {
            let Block::ListItem(item) = item else {
                continue;
            };
            if let Some(span) = crate::list_projection::principal_span(item, false)
                && let Some(mapped) =
                    self.map_compound_text(cell, decoded, span, list.span().line())
            {
                texts.push((mapped, Some(CompoundListPosition { index, siblings })));
            }
            for block in item.child_blocks() {
                if let Block::List(nested) = block {
                    self.compound_list_texts(cell, decoded, nested, texts);
                }
            }
        }
    }

    fn map_compound_text(
        &self,
        cell: &DataCell<'_>,
        decoded: Option<&str>,
        span: Span<'_>,
        wrapper_line: usize,
    ) -> Option<NestedParagraph> {
        let authored = cell.block.span();
        let (interpreted, offset, wrapper_line) = if let Some(decoded) = decoded {
            (decoded, 0, wrapper_line)
        } else {
            (
                authored.data(),
                authored.byte_offset(),
                self.source.source_line + wrapper_line.checked_sub(self.source.parsed_line)?,
            )
        };
        let start = span.byte_offset().checked_sub(offset)?;
        let addressed = interpreted.get(start..start + span.data().len())?;
        if !std::ptr::eq(span.data(), addressed) {
            return None;
        }
        let content_end = start + addressed.trim_end().len();
        let content_start = content_end - addressed.trim().len();
        let normalized_offset =
            |byte| crate::line_ends::to_lf(interpreted[..byte].to_owned()).len();
        let raw = self.source.src.get(cell.bytes.clone())?;
        let from = csv_value_offset(raw, normalized_offset(content_start))?;
        let to = csv_value_offset(raw, normalized_offset(content_end))?;
        if self.decoded_paragraph(raw.get(from..to)?)
            != crate::line_ends::to_lf(addressed.trim().to_owned())
        {
            return None;
        }
        Some(NestedParagraph {
            bytes: cell.bytes.start + from..cell.bytes.start + to,
            source_line: cell.source_line
                + raw[..from].bytes().filter(|byte| *byte == b'\n').count(),
            wrapper_line,
            kind: QuotedCellText::Paragraph,
        })
    }

    fn replace_nested_paragraph(
        &self,
        position: (usize, usize),
        source_line: usize,
        value: &str,
    ) -> Result<String, String> {
        let selected = self.editable_cell(position.0, position.1).ok_or(UNMAPPED)?;
        let (before, before_decoded) = self.compound_cell(selected).ok_or(UNMAPPED)?;
        let (index, bytes, list_item, kind) = if before.is_empty()
            && selected.value.is_empty()
            && source_line == selected.source_line
        {
            (
                None,
                selected.bytes.clone(),
                None,
                QuotedCellText::Paragraph,
            )
        } else {
            before
                .iter()
                .enumerate()
                .find_map(|(index, block)| {
                    self.compound_texts(selected, before_decoded, block)
                        .into_iter()
                        .find(|(text, _)| text.source_line == source_line)
                        .map(|(text, item)| (Some(index), text.bytes, item, text.kind))
                })
                .ok_or(UNMAPPED)?
        };
        let src = self.source.src;
        let raw = &src[bytes.clone()];
        let value = value.trim();
        let decoded = self.decoded_paragraph(raw);
        if decoded == value {
            return Ok(src.to_owned());
        }
        let clear_cell =
            value.is_empty() && before.len() == 1 && list_item.is_none() && bytes == selected.bytes;
        if value.contains(['\r', '\0'])
            || !clear_cell && value.lines().count() != raw.lines().count().max(1)
            || value.lines().any(|line| line.trim().is_empty())
        {
            return Err("Keep the existing lines of this text inside the data cell.".into());
        }
        let replacement =
            rewrite_quoted_paragraph(raw, &decoded, value).ok_or(CHANGED_STRUCTURE)?;
        let mut field = src[selected.bytes.clone()].to_owned();
        field.replace_range(
            bytes.start - selected.bytes.start..bytes.end - selected.bytes.start,
            &replacement,
        );
        let expected = self.decoded_paragraph(&field);
        let mut updated = src.to_owned();
        updated.replace_range(bytes, &replacement);

        let options = preview_options();
        let document = asciidoc_html5::load_with(&updated, &options);
        let after =
            LocatedDataTable::with_compound_cells(&document, &updated, self.source.source_line)
                .ok_or(CHANGED_STRUCTURE)?;
        self.verify_field_replacement(&after, position, &expected, None, |old, new| {
            same_data_field(old, src, new, &updated)
        })?;
        if !self.publisher_mapped_row_roles_agree() || !after.publisher_mapped_row_roles_agree() {
            return Err(CHANGED_STRUCTURE.into());
        }
        let edited = after
            .editable_cell(position.0, position.1)
            .ok_or(CHANGED_STRUCTURE)?;
        let (blocks, decoded) = after.compound_cell(edited).ok_or(CHANGED_STRUCTURE)?;
        if clear_cell {
            if !blocks.is_empty() {
                return Err(CHANGED_STRUCTURE.into());
            }
            let original = asciidoc_html5::load_with(src, &options);
            verify_compound_references(&original, &document, &options)?;
            return Ok(updated);
        }
        let changed = blocks.get(index.unwrap_or(0)).ok_or(CHANGED_STRUCTURE)?;
        let (mapped, _) = after
            .compound_texts(edited, decoded, changed)
            .into_iter()
            .find(|(text, item)| {
                text.source_line == source_line && *item == list_item && text.kind == kind
            })
            .ok_or(CHANGED_STRUCTURE)?;
        if updated[mapped.bytes.clone()] != replacement
            || after.decoded_paragraph(&updated[mapped.bytes]) != value
            || blocks.len() != before.len().max(1)
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        if let Some(index) = index
            && (!same_compound_outline(&before[index], changed)
                || before
                    .iter()
                    .zip(blocks)
                    .enumerate()
                    .any(|(position, (old, new))| {
                        old.raw_context() != new.raw_context()
                            || position != index && old.span().data() != new.span().data()
                    }))
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        Ok(updated)
    }

    fn split_compound_list_item(
        &self,
        document: &Document<'_>,
        position: (usize, usize),
        source_line: usize,
        visible: &str,
        left: &str,
        right: &str,
    ) -> Result<CompoundListEdit, String> {
        use crate::list_edit::{self, ListAction};

        let selected = self.editable_cell(position.0, position.1).ok_or(UNMAPPED)?;
        let (relative, selection) = self.compound_list_selection(selected, source_line, visible)?;
        let left_empty = left.trim().is_empty();
        let right_empty = right.trim().is_empty();
        let (edit, focus_text, select_new_item) = match (left_empty, right_empty) {
            (false, false) => (
                list_edit::split_item(&selected.value, &selection, relative, left, right)?,
                right.trim(),
                false,
            ),
            (true, true) => return Err(UNMAPPED.into()),
            _ => {
                let action = if left_empty {
                    ListAction::InsertBefore
                } else {
                    ListAction::InsertAfter
                };
                (
                    list_edit::edit_item(&selected.value, &selection, action)?,
                    list_edit::NEW_ITEM_TEXT,
                    true,
                )
            }
        };
        if edit.source.lines().count() != selected.value.lines().count() + 1 {
            return Err(CHANGED_STRUCTURE.into());
        }
        self.apply_compound_list_edit(
            document,
            position,
            selected,
            edit,
            Some(focus_text),
            select_new_item,
        )
    }

    fn compound_list_selection(
        &self,
        selected: &DataCell<'_>,
        source_line: usize,
        visible: &str,
    ) -> Result<(usize, crate::list_edit::ListSelection), String> {
        if !self.matches_compound_list_item(selected, source_line, Some(visible)) {
            return Err(UNMAPPED.into());
        }
        let relative = source_line
            .checked_sub(selected.source_line)
            .ok_or(UNMAPPED)?
            + 1;
        let selection = crate::list_edit::selection_at_principal_line(&selected.value, relative)
            .ok_or(UNMAPPED)?;
        Ok((relative, selection))
    }

    fn apply_compound_list_edit(
        &self,
        document: &Document<'_>,
        position: (usize, usize),
        selected: &DataCell<'_>,
        edit: crate::list_edit::ListEdit,
        focus_text: Option<&str>,
        select_new_item: bool,
    ) -> Result<CompoundListEdit, String> {
        let focus_line = if let Some(next) = edit.selection.as_ref() {
            let (line, _) = crate::list_edit::selected_item_text(&edit.source, next)
                .ok_or(CHANGED_STRUCTURE)?;
            Some(selected.source_line + line.checked_sub(1).ok_or(CHANGED_STRUCTURE)?)
        } else {
            None
        };

        let src = self.source.src;
        let raw = &src[selected.bytes.clone()];
        let layout = crate::line_ends::Layout::read(raw);
        let record_is_crlf = selected.record_uses_crlf(src);
        let encode = |value: &str| {
            let quoted = value.replace('"', "\"\"");
            if raw.contains('\n') {
                layout.restore(quoted)
            } else {
                crate::line_ends::restore(quoted, record_is_crlf)
            }
        };
        if encode(&selected.value) != raw {
            return Err(
                "This list edit would change the existing CSV or TSV quote spelling.".into(),
            );
        }
        let replacement = encode(&edit.source);
        if self.decoded_paragraph(&replacement) != edit.source {
            return Err(CHANGED_STRUCTURE.into());
        }
        let mut updated = src.to_owned();
        updated.replace_range(selected.bytes.clone(), &replacement);
        let options = preview_options();
        let after_document = asciidoc_html5::load_with(&updated, &options);
        let after = LocatedDataTable::with_compound_cells(
            &after_document,
            &updated,
            self.source.source_line,
        )
        .ok_or(CHANGED_STRUCTURE)?;
        self.verify_field_replacement(
            &after,
            position,
            &edit.source,
            Some(DataFieldLayout::ShiftLines {
                from: selected.bytes.end,
                delta: edit.source.matches('\n').count() as isize
                    - selected.value.matches('\n').count() as isize,
            }),
            |old, new| same_data_field(old, src, new, &updated),
        )?;
        let new_cell = after
            .editable_cell(position.0, position.1)
            .ok_or(CHANGED_STRUCTURE)?;
        if focus_line
            .is_some_and(|line| !after.matches_compound_list_item(new_cell, line, focus_text))
            || focus_line.is_none() && focus_text.is_some()
        {
            return Err(CHANGED_STRUCTURE.into());
        }

        verify_compound_references(document, &after_document, &options)?;
        Ok(CompoundListEdit {
            source: updated,
            focus_line,
            select_new_item,
        })
    }

    fn matches_compound_list_item(
        &self,
        cell: &DataCell<'_>,
        line: usize,
        value: Option<&str>,
    ) -> bool {
        let Some((blocks, decoded)) = self.compound_cell(cell) else {
            return false;
        };
        blocks.iter().any(|block| {
            self.compound_texts(cell, decoded, block)
                .into_iter()
                .any(|(text, item)| {
                    item.is_some()
                        && text.source_line == line
                        && value.is_none_or(|value| {
                            self.decoded_paragraph(&self.source.src[text.bytes]) == value.trim()
                        })
                })
        })
    }

    fn cell(&self, row: usize, cell: usize) -> Option<&DataCell<'_>> {
        self.rows.get(row)?.cells.get(cell)
    }

    fn editable_cell(&self, row: usize, cell: usize) -> Option<&DataCell<'_>> {
        let row = self.rows.get(row)?;
        if row.bytes.end > self.protected_source_start() {
            return None;
        }
        row.cells.get(cell)
    }

    fn rectangle(&self, range: TableRange) -> Option<TableRectangle> {
        let ((first_row, first_column), (last_row, last_column)) = (range.anchor, range.end);
        self.editable_cell(first_row, first_column)?;
        self.editable_cell(last_row, last_column)?;
        let rows = first_row.min(last_row)..first_row.max(last_row) + 1;
        let columns = first_column.min(last_column)..first_column.max(last_column) + 1;
        let cells = rows
            .clone()
            .flat_map(|row| columns.clone().map(move |cell| (row, cell)))
            .collect();
        Some(TableRectangle {
            rows,
            columns,
            cells,
        })
    }

    fn clear_range(&self, range: TableRange) -> Result<(String, usize, usize), String> {
        let rectangle = self.rectangle(range).ok_or(UNMAPPED)?;
        let values = rectangle
            .rows
            .clone()
            .map(|_| {
                rectangle
                    .columns
                    .clone()
                    .map(|_| DataRangeValue::default())
                    .collect()
            })
            .collect();
        self.replace_range(rectangle.rows.start, rectangle.columns.start, values)
    }

    fn paste_range(
        &self,
        selection: TableRange,
        incoming: &LocatedTable<'_>,
    ) -> Result<(String, usize, usize), String> {
        let (height, width) = incoming.clipboard_size()?;
        let rectangle = self.rectangle(selection).ok_or(UNMAPPED)?;
        if rectangle.rows.len() != height || rectangle.columns.len() != width {
            return Err(
                "The clipboard table needs to match the size of the selected cells.".into(),
            );
        }
        let values = incoming
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|value| DataRangeValue {
                        source: incoming.unescape(incoming.src[value.raw.clone()].trim()),
                        html: value.html,
                    })
                    .collect()
            })
            .collect();
        self.replace_range(rectangle.rows.start, rectangle.columns.start, values)
    }

    fn replace_range(
        &self,
        top: usize,
        left: usize,
        rows: Vec<Vec<DataRangeValue<'_>>>,
    ) -> Result<(String, usize, usize), String> {
        let src = self.source.src;
        let width = self.block.columns().len();
        let whitespace_delimiter = self.separator.ends_with([' ', '\t']);
        let mut edits = Vec::new();
        let mut expected = HashMap::new();
        for (row_offset, values) in rows.into_iter().enumerate() {
            let row = top + row_offset;
            for (column_offset, value) in values.into_iter().enumerate() {
                let column = left + column_offset;
                let cell = self
                    .editable_cell(row, column)
                    .ok_or("The clipboard table does not fit here.")?;
                let ordinal = row * width + column;
                let record = self
                    .records
                    .partition_point(|record| record.end_cell <= ordinal);
                let needs_empty_quotes = whitespace_delimiter
                    && value.source.is_empty()
                    && self
                        .records
                        .get(record)
                        .is_some_and(|record| record.end_cell == ordinal + 1);
                if cell.value != value.source {
                    let replacement = self.encode_cell(cell, &value.source, needs_empty_quotes)?;
                    edits.push((cell.bytes.clone(), replacement));
                }
                expected.insert((row, column), value);
            }
        }
        let mut updated = src.to_owned();
        for (bytes, replacement) in edits.into_iter().rev() {
            updated.replace_range(bytes, &replacement);
        }
        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after =
            LocatedDataTable::with_editable_cells(&document, &updated, self.source.source_line)
                .ok_or(CHANGED_STRUCTURE)?;
        if !self.same_record_layout(&after)
            || self.protected_source() != after.protected_source()
            || !after.publisher_mapped_row_roles_agree()
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        // The canvas renders LF. Keep the physical record proof against
        // the original line endings, then use the canvas's hard breaks
        // for the display check of multiline clipboard fields.
        let canvas_source = (crate::line_ends::is_crlf(&updated)
            && expected
                .values()
                .any(|value| value.html.is_some() && value.source.contains('\n')))
        .then(|| crate::line_ends::to_lf(updated.clone()));
        let canvas_document = canvas_source
            .as_deref()
            .map(|source| asciidoc_html5::load_with(source, &preview_options()));
        let canvas_table = canvas_source
            .as_deref()
            .zip(canvas_document.as_ref())
            .map(|(source, document)| {
                LocatedDataTable::with_editable_cells(document, source, self.source.source_line)
                    .filter(|table| after.same_record_ownership(table))
                    .ok_or(CHANGED_STRUCTURE)
            })
            .transpose()?;
        let rendering = canvas_table.as_ref().unwrap_or(&after);
        for (row, (before, after)) in self.rows.iter().zip(&after.rows).enumerate() {
            for (column, (before, after)) in before.cells.iter().zip(&after.cells).enumerate() {
                let unchanged = if let Some(value) = expected.get(&(row, column)) {
                    after.value == value.source
                        && (!before.quoted || after.quoted)
                        && value.html.is_none_or(|html| {
                            matches!(rendering.editable_cell(row, column).map(|cell| cell.block.content()), Some(TableCellContent::Simple(content))
                                if content.rendered_html().trim() == html)
                        })
                } else {
                    before.renders_like(after)
                        && src[before.field.clone()] == updated[after.field.clone()]
                };
                if !unchanged || before.source_line != after.source_line {
                    return Err(CHANGED_STRUCTURE.into());
                }
            }
        }
        Ok((updated, top, left))
    }

    fn hard_break_kind(&self, cell: &DataCell<'_>) -> Option<DataCellHardBreak> {
        if cell.block.style() == ColumnStyle::Literal
            || !matches!(cell.block.content(), TableCellContent::Simple(_))
        {
            None
        } else if cell.quoted {
            Some(DataCellHardBreak::Quoted)
        } else if self.block.data_format() == DataFormat::Dsv {
            // Choose a portable token that cannot be mistaken for a delimiter.
            [DSV_PASS_MACRO_BREAK, DSV_TRIPLE_PLUS_BREAK]
                .into_iter()
                .find(|token| !token.contains(self.separator))
                .map(DataCellHardBreak::DsvInline)
        } else {
            None
        }
    }

    fn blank_record(&self) -> Option<String> {
        let columns = self.block.columns().len();
        let record = if self.block.data_format() == DataFormat::Dsv {
            self.separator.repeat(columns.checked_sub(1)?)
        } else {
            // Quote blank CSV/TSV fields so the publisher cannot strip a
            // whitespace delimiter after the last visible value.
            vec!["\"\""; columns].join(self.separator)
        };
        let fence = &self.source.src[self.source.metadata.end..self.source.body.start];
        (!record.trim().is_empty()
            && published_data_row(&record) == record
            && record.trim() != fence.trim())
        .then_some(record)
    }

    fn complete_record(&self, start: usize) -> Result<(String, usize), &'static str> {
        if self.block.footer_row().is_some() {
            return Err("Completing the row would move the existing table footer.");
        }
        let (byte, line) = self
            .source
            .lines
            .iter()
            .rev()
            .find(|(byte, text)| self.source.body.contains(byte) && !text.trim().is_empty())
            .ok_or(UNPLACED_RECORD)?;
        let end = byte + line.trim_end_matches(['\r', '\n']).len();
        let src = self.source.src;
        let record = &src[start..end];
        let format = self.block.data_format();
        let authored = final_data_values(record, self.separator, format).ok_or(UNPLACED_RECORD)?;
        let normalized = record
            .lines()
            .map(published_data_row)
            .collect::<Vec<_>>()
            .join("\n");
        let missing = self
            .block
            .columns()
            .len()
            .checked_sub(authored.len())
            .filter(|count| *count > 0)
            .ok_or(UNPLACED_RECORD)?;
        if final_data_values(&normalized, self.separator, format).as_ref() != Some(&authored) {
            return Err(UNPLACED_RECORD);
        }

        let empty = if format == DataFormat::Dsv {
            ""
        } else {
            "\"\""
        };
        let mut updated = src.to_owned();
        updated.insert_str(end, &format!("{}{empty}", self.separator).repeat(missing));
        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&document, &updated, self.source.source_line)
            .ok_or(UNPLACED_RECORD)?;
        let (last, previous) = after.rows.split_last().ok_or(UNPLACED_RECORD)?;
        let first = last.cells.first().ok_or(UNPLACED_RECORD)?;
        if !self.same_layout(&after)
            || !after.publisher_row_roles_agree()
            || previous.len() != self.rows.len()
            || !self.rows.iter().zip(previous).all(|(original, checked)| {
                if original.bytes.contains(&start) {
                    self.same_fields(original, &after, checked)
                } else {
                    self.same_record(original, &after, checked)
                }
            })
            || first.field.start != start
            || last.cells.len() != authored.len() + missing
            || last.cells[..authored.len()]
                .iter()
                .map(|cell| &cell.value)
                .ne(&authored)
            || last.cells[authored.len()..]
                .iter()
                .any(|cell| !cell.value.is_empty())
        {
            return Err(UNPLACED_RECORD);
        }
        Ok((updated, self.rows.len()))
    }

    fn insertion_row(&self, row: usize, cell: usize, action: TableAction) -> Option<usize> {
        self.cell(row, cell)?;
        let body = self.body_rows();
        let position = match action {
            TableAction::InsertRowBefore => row,
            TableAction::InsertRowAfter => row + 1,
            _ => return None,
        };
        if position == self.rows.len() && self.block.data_format() == DataFormat::Dsv {
            let raw = &self.source.src[self.records.last()?.bytes.clone()];
            if published_data_row(raw.trim_end_matches('\n'))
                .ends_with(&format!("\\{}", self.separator))
            {
                // This was safe as the final record. An append would make
                // the publisher continue the last field into the new row.
                return None;
            }
        }
        (body.start..=body.end)
            .contains(&position)
            .then_some(position)
    }

    fn record_at_row_boundary(&self, row: usize) -> Option<(usize, &DataRecord)> {
        if row == self.rows.len() {
            let record = self.records.last()?;
            return Some((record.bytes.end, record));
        }
        let first = row * self.block.columns().len();
        self.records
            .iter()
            .find(|record| record.first_cell == first)
            .map(|record| (record.bytes.start, record))
    }

    fn insertion_span(&self, row: usize) -> Option<(Range<usize>, &DataRecord)> {
        if let Some((at, record)) = self.record_at_row_boundary(row) {
            return Some((at..at, record));
        }
        let first = row * self.block.columns().len();
        let record = self
            .records
            .iter()
            .find(|record| record.first_cell < first && first < record.end_cell)?;
        let before = self.rows.get(row.checked_sub(1)?)?.cells.last()?;
        let after = self.rows.get(row)?.cells.first()?;
        let separator = before.field.end..after.field.start;
        (self.source.src.get(separator.clone())? == self.separator).then_some((separator, record))
    }

    fn insert_row(
        &self,
        row: usize,
        cell: usize,
        action: TableAction,
    ) -> Result<(String, usize, usize), String> {
        let index = self
            .insertion_row(row, cell, action)
            .ok_or("Choose a row boundary between the table header and footer.")?;
        let record = self
            .blank_record()
            .ok_or("This data format cannot represent an empty row with the current separator.")?;
        self.insert_record(index, 0, &record, None)
    }

    fn duplicate_row(&self, row: usize, cell: usize) -> Result<(String, usize, usize), String> {
        if !self.body_rows().contains(&row) {
            return Err("Choose a body row to duplicate.".into());
        }
        let index = self
            .insertion_row(row, cell, TableAction::InsertRowAfter)
            .ok_or("The selected row has no safe insertion boundary.")?;
        let selected = &self.rows[row];
        let record = if let Some((_, record)) = self
            .record_at_row_boundary(row)
            .filter(|(_, record)| record.end_cell - record.first_cell == self.block.columns().len())
        {
            Cow::Borrowed(self.source.src[record.bytes.clone()].trim_end_matches(['\r', '\n']))
        } else {
            Cow::Owned(
                selected
                    .cells
                    .iter()
                    .map(|cell| &self.source.src[cell.field.clone()])
                    .collect::<Vec<_>>()
                    .join(self.separator),
            )
        };
        self.insert_record(index, cell, &record, Some(selected))
    }

    fn insert_record(
        &self,
        index: usize,
        cell: usize,
        record: &str,
        copy: Option<&DataRow<'_>>,
    ) -> Result<(String, usize, usize), String> {
        let (span, neighbor) = self.insertion_span(index).ok_or(UNMAPPED)?;
        let split = !span.is_empty();
        let src = self.source.src;
        let line_end = if split {
            span.end
                + src
                    .get(span.end..neighbor.bytes.end)
                    .and_then(|tail| tail.find('\n'))
                    .ok_or(UNMAPPED)?
        } else {
            neighbor.bytes.end - 1
        };
        let newline = if src[..line_end].ends_with('\r') {
            "\r\n"
        } else {
            "\n"
        };
        let mut updated = src.to_owned();
        let prefix = if split { newline } else { "" };
        updated.replace_range(span, &format!("{prefix}{record}{newline}"));

        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&document, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        if !self.same_layout(&after)
            || after.rows.len() != self.rows.len() + 1
            || !self.publisher_row_roles_agree()
            || !after.publisher_row_roles_agree()
            || !after
                .record_at_row_boundary(index)
                .is_some_and(|(_, record)| {
                    record.end_cell - record.first_cell == self.block.columns().len()
                })
            || !match copy {
                Some(selected) => self.same_fields(selected, &after, &after.rows[index]),
                None => after.rows[index]
                    .cells
                    .iter()
                    .all(|cell| cell.value.is_empty()),
            }
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        let original_rows = after.rows[..index].iter().chain(&after.rows[index + 1..]);
        for (original, edited) in self.rows.iter().zip(original_rows) {
            // A split changes the records a visible row touches. Prove the
            // individual field spellings and rendered cells in that case.
            let preserved = if split {
                self.same_fields(original, &after, edited)
            } else {
                self.same_record(original, &after, edited)
            };
            if !preserved {
                return Err(CHANGED_STRUCTURE.into());
            }
        }
        Ok((updated, index, cell))
    }

    fn body_rows(&self) -> Range<usize> {
        let first = usize::from(self.block.header_row().is_some());
        first..first + self.block.body_rows().len()
    }

    fn row_group(&self, row: usize) -> Option<Range<usize>> {
        self.rows.get(row)?;
        let columns = self.block.columns().len();
        let mut start = 0;
        for record in &self.records {
            if record.first_cell % columns == 0 {
                let boundary = record.first_cell / columns;
                if boundary > row {
                    return Some(start..boundary);
                }
                start = boundary;
            }
        }
        Some(start..self.rows.len())
    }

    fn body_row_group(&self, row: usize) -> Option<Range<usize>> {
        let group = self.row_group(row)?;
        let body = self.body_rows();
        (body.start <= group.start && group.end <= body.end).then_some(group)
    }

    fn row_group_bytes(&self, group: &Range<usize>) -> Range<usize> {
        self.rows[group.start].bytes.start..self.rows[group.end - 1].bytes.end
    }

    fn duplicate_row_group(
        &self,
        row: usize,
        cell: usize,
    ) -> Result<(String, usize, usize), String> {
        self.cell(row, cell).ok_or(UNMAPPED)?;
        let group = self
            .body_row_group(row)
            .filter(|group| group.len() > 1)
            .ok_or("Choose connected body rows that share a data record.")?;
        if !self.publisher_row_roles_agree() {
            return Err("The editor and PDF publisher interpret these rows differently.".into());
        }
        // Keep the entire sequence of shared records together, including
        // blank lines inside it, without copying a following gap or footer.
        let bytes = self.row_group_bytes(&group);
        let mut updated = self.source.src.to_owned();
        updated.insert_str(bytes.end, &self.source.src[bytes]);
        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&document, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        let copy = group.end..group.end + group.len();
        let focus = row + group.len();
        if !self.same_layout(&after)
            || after.rows.len() != self.rows.len() + group.len()
            || after.body_row_group(focus) != Some(copy)
            || !after.publisher_row_roles_agree()
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        let originals = self.rows[..group.end].iter().chain(&self.rows[group.start..]);
        if originals
            .zip(&after.rows)
            .any(|(old, new)| !self.same_record(old, &after, new))
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        Ok((updated, focus, cell))
    }

    fn delete_row(&self, row: usize, cell: usize) -> Result<(String, usize, usize), String> {
        self.cell(row, cell).ok_or(UNMAPPED)?;
        let group = self
            .body_row_group(row)
            .ok_or("The selected records include a table header or footer.")?;
        if self.rows.len() == group.len() {
            return Err("Remove the table to delete all its records.".into());
        }
        if !self.publisher_row_roles_agree() {
            return Err("The editor and PDF publisher interpret these rows differently.".into());
        }

        let mut updated = self.source.src.to_owned();
        updated.replace_range(self.row_group_bytes(&group), "");
        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&document, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        if !self.same_layout(&after)
            || after.rows.len() + group.len() != self.rows.len()
            || !after.publisher_row_roles_agree()
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        let survivors = self.rows[..group.start]
            .iter()
            .chain(&self.rows[group.end..]);
        for (original, edited) in survivors.zip(&after.rows) {
            if !self.same_record(original, &after, edited) {
                return Err(CHANGED_STRUCTURE.into());
            }
        }

        let body = after.body_rows();
        let focus = if body.is_empty() {
            group.start.min(after.rows.len() - 1)
        } else {
            group.start.min(body.end - 1)
        };
        Ok((updated, focus, cell))
    }

    fn delete_only_row(&self, row: usize, cell: usize) -> Result<(String, usize, usize), String> {
        self.cell(row, cell).ok_or(UNMAPPED)?;
        if !self.body_rows().contains(&row)
            || self.row_group(row).is_none_or(|group| group.len() <= 1)
        {
            return Err("Choose a body row that shares a physical data record.".into());
        }
        if !self.publisher_row_roles_agree() {
            return Err("The editor and PDF publisher interpret these rows differently.".into());
        }

        let columns = self.block.columns().len();
        let requested = row * columns..(row + 1) * columns;
        let mut removals = Vec::new();
        let mut record_widths = Vec::new();
        for record in &self.records {
            let fields = requested.start.max(record.first_cell)..requested.end.min(record.end_cell);
            let remaining = (record.end_cell - record.first_cell) - fields.len();
            if remaining > 0 {
                record_widths.push(remaining);
            }
            if !fields.is_empty() {
                removals.push(self.remove_record_fields(record, fields).ok_or(UNMAPPED)?);
            }
        }
        let mut updated = self.source.src.to_owned();
        for bytes in removals.into_iter().rev() {
            updated.replace_range(bytes, "");
        }
        let parsed = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&parsed, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        if !self.same_layout(&after)
            || after.rows.len() + 1 != self.rows.len()
            || !after.publisher_row_roles_agree()
            || record_widths.into_iter().ne(after
                .records
                .iter()
                .map(|record| record.end_cell - record.first_cell))
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        let survivors = self.rows[..row].iter().chain(&self.rows[row + 1..]);
        if survivors
            .zip(&after.rows)
            .any(|(before, next)| !self.same_fields(before, &after, next))
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        let body = after.body_rows();
        let last = if body.is_empty() {
            after.rows.len() - 1
        } else {
            body.end - 1
        };
        Ok((updated, row.min(last), cell))
    }

    fn field_at(&self, ordinal: usize) -> Option<&Range<usize>> {
        let columns = self.block.columns().len();
        Some(&self.cell(ordinal / columns, ordinal % columns)?.field)
    }

    fn remove_record_fields(
        &self,
        record: &DataRecord,
        fields: Range<usize>,
    ) -> Option<Range<usize>> {
        // Consume an adjacent delimiter from this record only. Keep the
        // padding after its last surviving field and retain its line ending.
        if fields.end < record.end_cell {
            Some(self.field_at(fields.start)?.start..self.field_at(fields.end)?.start)
        } else if fields.start > record.first_cell {
            Some(self.field_at(fields.start - 1)?.end..self.field_at(fields.end - 1)?.end)
        } else {
            Some(record.bytes.clone())
        }
    }

    fn move_row(
        &self,
        row: usize,
        cell: usize,
        up: bool,
    ) -> Result<(String, usize, usize), String> {
        self.cell(row, cell).ok_or(UNMAPPED)?;
        let group = self
            .body_row_group(row)
            .ok_or("The selected records include a table header or footer.")?;
        let neighbor = if up {
            group.start.checked_sub(1)
        } else {
            Some(group.end)
        }
        .and_then(|row| self.body_row_group(row))
        .ok_or("There are no movable body rows in that direction.")?;
        if !self.publisher_row_roles_agree() {
            return Err("The editor and PDF publisher interpret these rows differently.".into());
        }

        let (left_rows, right_rows, focus) = if up {
            let focus = row - neighbor.len();
            (neighbor, group, focus)
        } else {
            let focus = row + neighbor.len();
            (group, neighbor, focus)
        };
        let left = self.row_group_bytes(&left_rows);
        let right = self.row_group_bytes(&right_rows);
        let src = self.source.src;
        if src[left.clone()] == src[right.clone()] {
            return Err("The neighboring records have the same source.".into());
        }
        // Keep the gap at the same table position and move each record with
        // its original delimiters, quotes and physical line endings.
        let replacement = format!(
            "{}{}{}",
            &src[right.clone()],
            &src[left.end..right.start],
            &src[left.clone()]
        );
        let mut updated = src.to_owned();
        updated.replace_range(left.start..right.end, &replacement);

        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&document, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        if !self.same_layout(&after)
            || self.rows.len() != after.rows.len()
            || !after.publisher_row_roles_agree()
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        let originals = self.rows[..left_rows.start]
            .iter()
            .chain(&self.rows[right_rows.clone()])
            .chain(&self.rows[left_rows])
            .chain(&self.rows[right_rows.end..]);
        for (original, edited) in originals.zip(&after.rows) {
            if !self.same_record(original, &after, edited) {
                return Err(CHANGED_STRUCTURE.into());
            }
        }
        Ok((updated, focus, cell))
    }

    fn publisher_row_roles_agree(&self) -> bool {
        self.publisher_row_roles_agree_through(self.source.body.end)
    }

    fn publisher_row_roles_agree_through(&self, end: usize) -> bool {
        let src = self.source.src;
        let mut gap = self.source.body.start;
        for next in self
            .records
            .iter()
            .map(|record| record.bytes.clone())
            .chain(std::iter::once(end..end))
        {
            if src[gap..next.start]
                .lines()
                .any(|line| !published_data_row(line).is_empty())
            {
                return false;
            }
            gap = next.end;
        }

        // The publisher infers a header from a first physical record on
        // a single line followed by a blank line. A new record order or count
        // can change that, even if all the surviving cells match.
        let headers = self.block.attrlist();
        if !headers.is_some_and(|attrs| attrs.named_attribute("cols").is_some())
            && self
                .records
                .first()
                .is_some_and(|first| first.end_cell != self.block.columns().len())
        {
            return false;
        }
        let implied_header = self.records.first().is_some_and(|first| {
            first.bytes.start == self.source.body.start
                && !src[first.bytes.clone()]
                    .trim_end_matches(['\r', '\n'])
                    .contains('\n')
                && src[first.bytes.end..self.source.body.end]
                    .lines()
                    .next()
                    .is_some_and(|line| published_data_row(line).is_empty())
        });
        let publisher_header = headers.is_some_and(|attrs| attrs.has_option("header"))
            || !headers.is_some_and(|attrs| attrs.has_option("noheader")) && implied_header;
        publisher_header == self.block.header_row().is_some()
    }

    fn move_only_row(
        &self,
        row: usize,
        cell: usize,
        up: bool,
    ) -> Result<(String, usize, usize), String> {
        self.cell(row, cell).ok_or(UNMAPPED)?;
        let body = self.body_rows();
        let neighbor = if up {
            row.checked_sub(1)
        } else {
            row.checked_add(1)
        }
        .filter(|neighbor| body.contains(neighbor))
        .filter(|_| body.contains(&row))
        .ok_or("There is no neighboring body row in that direction.")?;
        if [row, neighbor]
            .into_iter()
            .all(|index| self.row_group(index).is_none_or(|group| group.len() == 1))
        {
            return Err(
                "The selected and neighboring rows already have independent source.".into(),
            );
        }
        if !self.publisher_row_roles_agree() {
            return Err("The editor and PDF publisher interpret these rows differently.".into());
        }

        let src = self.source.src;
        let mut updated = src.to_owned();
        let earliest = row.min(neighbor);
        let latest = row.max(neighbor);
        // Change source fields in place, keeping all delimiters and record
        // boundaries in their existing slots, including inter-record padding.
        for (target, replacement) in [(latest, earliest), (earliest, latest)] {
            for (target, replacement) in self.rows[target]
                .cells
                .iter()
                .zip(&self.rows[replacement].cells)
                .rev()
            {
                updated.replace_range(target.field.clone(), &src[replacement.field.clone()]);
            }
        }
        if updated == src {
            return Err("The neighboring rows have the same source.".into());
        }

        let parsed = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&parsed, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        if !self.same_record_layout(&after) || !after.publisher_row_roles_agree() {
            return Err(CHANGED_STRUCTURE.into());
        }
        let originals = self.rows[..earliest]
            .iter()
            .chain([&self.rows[latest], &self.rows[earliest]])
            .chain(&self.rows[latest + 1..]);
        if originals
            .zip(&after.rows)
            .any(|(before, next)| !self.same_fields(before, &after, next))
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        Ok((updated, neighbor, cell))
    }

    fn reshape_columns(
        &self,
        row: usize,
        cell: usize,
        action: TableAction,
    ) -> Result<(String, usize, usize), String> {
        self.cell(row, cell).ok_or(UNMAPPED)?;
        let count = self.block.columns().len();
        if !self.publisher_row_roles_agree() {
            return Err("The editor and PDF publisher interpret these rows differently.".into());
        }
        let mut order: Vec<_> = (0..count).map(Some).collect();
        let moving = matches!(
            action,
            TableAction::MoveColumnLeft | TableAction::MoveColumnRight
        );
        let (position, insert) = match action {
            TableAction::DuplicateColumn => {
                order.insert(cell + 1, Some(cell));
                (cell + 1, true)
            }
            TableAction::InsertColumnBefore | TableAction::InsertColumnAfter => {
                let position = cell + usize::from(action == TableAction::InsertColumnAfter);
                order.insert(position, None);
                (position, true)
            }
            TableAction::DeleteColumn if count > 1 => {
                order.remove(cell);
                (cell, false)
            }
            TableAction::MoveColumnLeft | TableAction::MoveColumnRight => {
                let position = if action == TableAction::MoveColumnLeft {
                    cell.checked_sub(1)
                } else {
                    cell.checked_add(1)
                }
                .filter(|&position| position < count)
                .ok_or("There is no neighboring column in that direction.")?;
                order.swap(cell, position);
                (position, false)
            }
            _ => return Err("The table must keep at least one column.".into()),
        };

        let src = self.source.src;
        let original_metadata = &src[self.source.metadata.clone()];
        let metadata = if moving && self.block.columns()[cell] == self.block.columns()[position] {
            original_metadata.to_owned()
        } else {
            crate::table_edit::reshape_column_metadata(original_metadata, count, &order)
                .ok_or("The authored column settings could not be changed safely.")?
        };
        let blank = if self.block.data_format() == DataFormat::Dsv {
            ""
        } else {
            "\"\""
        };
        let insertion = if position == count {
            format!("{}{blank}", self.separator)
        } else {
            format!("{blank}{}", self.separator)
        };
        let mut updated = src.to_owned();
        let mut field_counts: Vec<_> = self
            .records
            .iter()
            .map(|record| record.end_cell - record.first_cell)
            .collect();
        for (row_index, row) in self.rows.iter().enumerate().rev() {
            if moving {
                let left = &row.cells.get(cell.min(position)).ok_or(UNMAPPED)?.field;
                let right = &row.cells.get(cell.max(position)).ok_or(UNMAPPED)?.field;
                let separator = &src[left.end..right.start];
                let replacement =
                    format!("{}{separator}{}", &src[right.clone()], &src[left.clone()]);
                updated.replace_range(left.start..right.end, &replacement);
                continue;
            }

            // A logical row can straddle records. Keep a copied field
            // beside the original, even if the next column is on another line.
            let duplicate = action == TableAction::DuplicateColumn;
            let field = row_index * count + if duplicate { cell } else { position.min(count - 1) };
            let record_index = self
                .records
                .partition_point(|record| record.end_cell <= field);
            let record = self.records.get(record_index).ok_or(UNMAPPED)?;
            let selected = self.field_at(field).ok_or(UNMAPPED)?;
            if duplicate {
                let copy = format!("{}{}", self.separator, &src[selected.clone()]);
                updated.insert_str(selected.end, &copy);
                field_counts[record_index] += 1;
            } else if insert {
                let at = if position == count {
                    selected.end
                } else {
                    selected.start
                };
                updated.insert_str(at, &insertion);
                field_counts[record_index] += 1;
            } else {
                let removed = self
                    .remove_record_fields(record, field..field + 1)
                    .ok_or(UNMAPPED)?;
                updated.replace_range(removed, "");
                field_counts[record_index] -= 1;
            }
        }
        updated.replace_range(self.source.metadata.clone(), &metadata);

        let document = asciidoc_html5::load_with(&updated, &preview_options());
        let after = LocatedDataTable::with_ragged(&document, &updated, self.source.source_line)
            .ok_or(CHANGED_STRUCTURE)?;
        let same_record_geometry = field_counts.into_iter().filter(|&count| count > 0).eq(after
            .records
            .iter()
            .map(|record| record.end_cell - record.first_cell));
        if !same_record_geometry
            || !self.same_roles(&after)
            || self.separator != after.separator
            || !after.publisher_row_roles_agree()
            || self.rows.len() != after.rows.len()
            || !same_column_formats(self.block, after.block, Some(&order))
            || self.source.metadata.start != after.source.metadata.start
            || updated[after.source.metadata.clone()] != metadata
            || src[self.source.metadata.end..self.source.body.start]
                != updated[after.source.metadata.end..after.source.body.start]
            || src[self.source.body.end..] != updated[after.source.body.end..]
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        for (original, edited) in self.rows.iter().zip(&after.rows) {
            if edited.cells.len() != order.len() {
                return Err(CHANGED_STRUCTURE.into());
            }
            for (position, field) in order.iter().zip(&edited.cells) {
                let preserved = match position {
                    Some(position) => {
                        let before = &original.cells[*position];
                        src[before.field.clone()] == updated[field.field.clone()]
                            && same_data_field(before, src, field, &updated)
                    }
                    None => field.value.is_empty(),
                };
                if !preserved {
                    return Err(CHANGED_STRUCTURE.into());
                }
            }
        }
        Ok((updated, row, position.min(order.len() - 1)))
    }

    fn same_fields(&self, original: &DataRow<'_>, after: &Self, edited: &DataRow<'_>) -> bool {
        original.cells.len() == edited.cells.len()
            && original.cells.iter().zip(&edited.cells).all(|(old, new)| {
                self.source.src[old.field.clone()] == after.source.src[new.field.clone()]
                    && same_data_field(old, self.source.src, new, after.source.src)
            })
    }

    fn same_record(&self, original: &DataRow<'_>, after: &Self, edited: &DataRow<'_>) -> bool {
        self.source.src[original.bytes.clone()] == after.source.src[edited.bytes.clone()]
            && self.same_fields(original, after, edited)
    }

    fn same_layout(&self, after: &Self) -> bool {
        self.source.metadata == after.source.metadata
            && self.source.body.start == after.source.body.start
            && self.source.src.len() - self.source.body.end
                == after.source.src.len() - after.source.body.end
            && self.same_roles(after)
            && self.block.columns() == after.block.columns()
    }

    fn same_record_layout(&self, after: &Self) -> bool {
        self.same_layout(after) && self.same_record_ownership(after)
    }

    fn same_record_ownership(&self, after: &Self) -> bool {
        self.rows.len() == after.rows.len()
            && self
                .records
                .iter()
                .map(|record| record.end_cell)
                .eq(after.records.iter().map(|record| record.end_cell))
    }

    fn protected_source_start(&self) -> usize {
        let Some(last) = self.records.last() else {
            return self.source.body.end;
        };
        if self
            .unplaced_start
            .is_some_and(|start| last.bytes.contains(&start))
        {
            // The final physical record belongs to rendered and hidden cells.
            // Retain every byte of that shared record, including its values.
            last.bytes.start
        } else {
            last.bytes.end
        }
    }

    fn protected_source(&self) -> &str {
        &self.source.src[self.protected_source_start()..self.source.body.end]
    }

    fn publisher_mapped_row_roles_agree(&self) -> bool {
        self.records
            .last()
            .is_some_and(|record| self.publisher_row_roles_agree_through(record.bytes.end))
    }

    fn same_roles(&self, after: &Self) -> bool {
        self.block.data_format() == after.block.data_format()
            && self.block.header_row().is_some() == after.block.header_row().is_some()
            && self.block.footer_row().is_some() == after.block.footer_row().is_some()
    }

    fn replace_cell(
        &self,
        src: &str,
        row: usize,
        cell: usize,
        value: &str,
        break_edit: Option<DataBreakEdit>,
    ) -> Result<String, String> {
        let selected = self.editable_cell(row, cell).ok_or(UNMAPPED)?;
        if !matches!(selected.block.content(), TableCellContent::Simple(_)) {
            return Err("Select the text inside this table cell to edit it.".into());
        }
        let value = value.trim();
        let replacement = self.encode_cell(selected, value, false)?;
        if selected.value == value {
            return Ok(src.to_owned());
        }
        let mut updated = src.to_owned();
        updated.replace_range(selected.bytes.clone(), &replacement);
        self.verify_cell_edit(&updated, (row, cell), value, break_edit)?;
        Ok(updated)
    }

    fn encode_cell(
        &self,
        selected: &DataCell<'_>,
        value: &str,
        quote_empty: bool,
    ) -> Result<String, String> {
        if value.contains(['\r', '\0'])
            || value.matches('\n').count() != selected.value.matches('\n').count()
        {
            return Err("Keep the existing number of lines in this data cell.".into());
        }
        let replacement = if self.block.data_format() == DataFormat::Dsv {
            value.replace(self.separator, &format!("\\{}", self.separator))
        } else if selected.quoted {
            value.replace('"', "\"\"")
        } else if quote_empty || value.contains(self.separator) || value.contains('"') {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_owned()
        };
        Ok(restore_data_cell_lines(
            &self.source.src[selected.bytes.clone()],
            replacement,
            self.block.data_format() == DataFormat::Dsv,
        ))
    }

    fn verify_cell_edit(
        &self,
        updated: &str,
        position: (usize, usize),
        value: &str,
        break_edit: Option<DataBreakEdit>,
    ) -> Result<(), String> {
        let document = asciidoc_html5::load_with(updated, &preview_options());
        let after =
            LocatedDataTable::with_text_cells(&document, updated, self.source.source_line)
                .ok_or(CHANGED_STRUCTURE)?;
        if !after.cell(position.0, position.1).is_some_and(|field| {
            matches!(field.block.content(), TableCellContent::Simple(_))
        }) {
            return Err(CHANGED_STRUCTURE.into());
        }
        self.verify_field_replacement(
            &after,
            position,
            value,
            break_edit.map(DataBreakEdit::field_layout),
            |original, edited| same_data_field(original, self.source.src, edited, updated),
        )?;
        if let Some(break_edit) = break_edit {
            let (before_breaks, after_breaks) = if crate::line_ends::is_crlf(self.source.src) {
                // The canvas parses the LF document. Keep the end-of-line
                // spelling in the returned source while checking that view.
                let count = |src: &str| {
                    let normalized = crate::line_ends::to_lf(src.to_owned());
                    let parsed = asciidoc_html5::load_with(&normalized, &preview_options());
                    LocatedDataTable::with_text_cells(
                        &parsed,
                        &normalized,
                        self.source.source_line,
                    )
                    .ok_or(UNMAPPED)?
                    .hard_break_count(position)
                };
                (count(self.source.src)?, count(updated)?)
            } else {
                (
                    self.hard_break_count(position)?,
                    after.hard_break_count(position)?,
                )
            };
            let matches_edit = match break_edit {
                DataBreakEdit::InsertBefore(_) | DataBreakEdit::InsertInline => {
                    after_breaks == before_breaks + 1
                }
                DataBreakEdit::RemoveBefore(_) | DataBreakEdit::RemoveInline => {
                    before_breaks == after_breaks + 1
                }
            };
            if !matches_edit {
                return Err("The line break cannot be changed here without affecting the table’s rendering.".into());
            }
        }
        Ok(())
    }

    fn verify_field_replacement(
        &self,
        after: &Self,
        position: (usize, usize),
        value: &str,
        layout: Option<DataFieldLayout>,
        unchanged_field: impl Fn(&DataCell<'_>, &DataCell<'_>) -> bool,
    ) -> Result<(), String> {
        if !self.same_record_layout(after)
            || self.protected_source() != after.protected_source()
            || after.editable_cell(position.0, position.1).is_none()
            || layout.is_some()
                && (!self.publisher_mapped_row_roles_agree()
                    || !after.publisher_mapped_row_roles_agree())
        {
            return Err(CHANGED_STRUCTURE.into());
        }
        for (row_index, (before, after)) in self.rows.iter().zip(&after.rows).enumerate() {
            if before.cells.len() != after.cells.len() {
                return Err(CHANGED_STRUCTURE.into());
            }
            for (cell_index, (before, after)) in before.cells.iter().zip(&after.cells).enumerate() {
                let unchanged = if (row_index, cell_index) == position {
                    after.value == value && (!before.quoted || after.quoted)
                } else {
                    unchanged_field(before, after)
                };
                let expected_line = match layout {
                    // An empty quoted field starts and ends at the insertion
                    // point. Only fields after it shift to new physical lines.
                    Some(DataFieldLayout::ShiftLines { from, delta })
                        if (row_index, cell_index) != position && before.bytes.start >= from =>
                    {
                        before
                            .source_line
                            .checked_add_signed(delta)
                            .ok_or(CHANGED_STRUCTURE)?
                    }
                    _ => before.source_line,
                };
                if !unchanged || expected_line != after.source_line {
                    return Err(CHANGED_STRUCTURE.into());
                }
            }
        }
        Ok(())
    }

    fn hard_break_count(&self, (row, cell): (usize, usize)) -> Result<usize, &'static str> {
        let selected = self.cell(row, cell).ok_or(UNMAPPED)?;
        let TableCellContent::Simple(content) = selected.block.content() else {
            return Err(UNMAPPED);
        };
        Ok(content.rendered_html().matches("<br>").count())
    }
}

impl DataCell<'_> {
    fn record_uses_crlf(&self, source: &str) -> bool {
        source[self.bytes.end..]
            .split_inclusive('\n')
            .next()
            .is_some_and(|line| line.ends_with("\r\n"))
    }

    fn renders_like(&self, after: &Self) -> bool {
        let (TableCellContent::Simple(before), TableCellContent::Simple(edited)) =
            (self.block.content(), after.block.content())
        else {
            return false;
        };
        self.value == after.value
            && self.quoted == after.quoted
            && before.rendered_html() == edited.rendered_html()
    }
}

fn same_data_field(old: &DataCell<'_>, source: &str, new: &DataCell<'_>, updated: &str) -> bool {
    old.renders_like(new)
        || match (old.block.content(), new.block.content()) {
            (TableCellContent::AsciiDoc(original), TableCellContent::AsciiDoc(written)) => {
                source[old.field.clone()] == updated[new.field.clone()]
                    && original
                        .blocks()
                        .iter()
                        .map(|block| (block.raw_context(), block.span().data()))
                        .eq(written
                            .blocks()
                            .iter()
                            .map(|block| (block.raw_context(), block.span().data())))
            }
            _ => false,
        }
}

fn verify_compound_references(
    before: &Document<'_>,
    after: &Document<'_>,
    options: &asciidoc_html5::Options,
) -> Result<(), String> {
    let before_html = asciidoc_html5::convert_document_with(before, options);
    let after_html = asciidoc_html5::convert_document_with(after, options);
    if let Some(id) = crate::section_edit::broken_target(before, after, &before_html, &after_html) {
        return Err(format!(
            "A link elsewhere in this document points to “{id}”."
        ));
    }
    Ok(())
}

fn same_compound_outline(before: &Block<'_>, after: &Block<'_>) -> bool {
    let (mut old_children, mut new_children) = match (before, after) {
        (old, new) if quoted_cell_container(old) || quoted_cell_container(new) => {
            if !same_block_kind(old, new)
                || old.id() != new.id()
                || old.roles() != new.roles()
                || old.options() != new.options()
            {
                return false;
            }
            (old.child_blocks(), new.child_blocks())
        }
        (Block::Admonition(old), Block::Admonition(new)) => {
            return old.variant() == new.variant()
                && old.content().is_some()
                && new.content().is_some();
        }
        (Block::List(old), Block::List(new)) => {
            if old.type_() != new.type_() || old.is_checklist() != new.is_checklist() {
                return false;
            }
            (old.child_blocks(), new.child_blocks())
        }
        (Block::ListItem(old), Block::ListItem(new)) => {
            if old.list_item_marker().span().data() != new.list_item_marker().span().data()
                || old.checkbox() != new.checkbox()
            {
                return false;
            }
            (old.child_blocks(), new.child_blocks())
        }
        _ => return before.raw_context() == after.raw_context(),
    };
    old_children.all(|old| {
        new_children
            .next()
            .is_some_and(|new| same_compound_outline(old, new))
    }) && new_children.next().is_none()
}

pub(crate) fn insert_data_cell_break(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    visible_source: &str,
    caret: usize,
) -> Result<String, String> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let table =
        LocatedDataTable::with_text_cells(&document, src, table_line).ok_or(UNMAPPED)?;
    let selected = table.editable_cell(row, cell).ok_or(UNMAPPED)?;
    let kind = table.hard_break_kind(selected).ok_or(UNMAPPED)?;
    if selected.value != visible_source {
        return Err(UNMAPPED.into());
    }
    let (left, right) = selected.value.split_at_checked(caret).ok_or(UNMAPPED)?;
    let left = left.trim_end_matches([' ', '\t']);
    if let DataCellHardBreak::DsvInline(token) = kind {
        let right = right.trim_start_matches([' ', '\t']);
        // A terminal escape owns the soft continuation. Work inside the
        // physical line so we preserve its escape, padding, and indentation.
        if left.is_empty() || right.is_empty() || left.ends_with('\n') || right.starts_with('\n') {
            return Err("Place the caret between text in this cell to insert a line break.".into());
        }
        let value = format!("{left}{token}{right}");
        return table.replace_cell(src, row, cell, &value, Some(DataBreakEdit::InsertInline));
    }
    let after_hard_break = left
        .strip_suffix('\n')
        .and_then(|preceding| preceding.rsplit('\n').next())
        .and_then(crate::source::hard_break_start)
        .is_some();
    let before_hard_break = right.split_once('\n').is_some_and(|(next_line, _)| {
        crate::source::hard_break_start(next_line)
            .is_some_and(|marker| next_line[..marker].trim_matches([' ', '\t']).is_empty())
    });
    // The leading space of an existing empty-line marker belongs to the
    // break. Ordinary spacing at either side of the caret can be stripped.
    let right = if before_hard_break {
        right
    } else {
        right.trim_start_matches([' ', '\t'])
    };
    if left.is_empty()
        || right.is_empty()
        || left.ends_with('\n') && !after_hard_break
        || right.starts_with('\n')
    {
        return Err("Place the caret between text in this cell to insert a line break.".into());
    }
    let raw = &src[selected.bytes.clone()];
    let start = selected.bytes.start + csv_value_offset(raw, left.len()).ok_or(UNMAPPED)?;
    let end = selected.bytes.start
        + csv_value_offset(raw, selected.value.len() - right.len()).ok_or(UNMAPPED)?;
    let (line, _) = src[end..].split_once('\n').ok_or(UNMAPPED)?;
    let spelling = if line.ends_with('\r') {
        " +\r\n"
    } else {
        " +\n"
    };
    let mut updated = src.to_owned();
    updated.replace_range(start..end, spelling);
    let value = format!("{left} +\n{right}");
    table.verify_cell_edit(
        &updated,
        (row, cell),
        &value,
        Some(DataBreakEdit::InsertBefore(start)),
    )?;
    Ok(updated)
}

pub(crate) fn remove_data_cell_break(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    visible_source: &str,
    marker: Range<usize>,
) -> Result<(String, bool), String> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let table =
        LocatedDataTable::with_text_cells(&document, src, table_line).ok_or(UNMAPPED)?;
    let selected = table.editable_cell(row, cell).ok_or(UNMAPPED)?;
    let kind = table.hard_break_kind(selected).ok_or(UNMAPPED)?;
    if selected.value != visible_source {
        return Err(UNMAPPED.into());
    }
    let raw_marker = selected.value.get(marker.clone()).ok_or(UNMAPPED)?;
    match kind {
        DataCellHardBreak::Quoted => {
            let (line, indent) = raw_marker.split_once('\n').ok_or(UNMAPPED)?;
            if crate::source::hard_break_start(line) != Some(0)
                || !indent.trim_matches([' ', '\t']).is_empty()
            {
                return Err(UNMAPPED.into());
            }
        }
        DataCellHardBreak::DsvInline(_) => {
            if !matches!(raw_marker, DSV_PASS_MACRO_BREAK | DSV_TRIPLE_PLUS_BREAK) {
                return Err(UNMAPPED.into());
            }
        }
    }

    let left = &selected.value[..marker.start];
    let right = selected.value[marker.end..].trim_start_matches([' ', '\t']);
    let space = !left.is_empty()
        && !right.is_empty()
        && !left.ends_with([' ', '\t', '\n'])
        && !right.starts_with('\n');
    let joiner = if space { " " } else { "" };
    let value = format!("{left}{joiner}{right}");
    if matches!(kind, DataCellHardBreak::DsvInline(_)) {
        return table
            .replace_cell(src, row, cell, &value, Some(DataBreakEdit::RemoveInline))
            .map(|updated| (updated, space));
    }
    let raw = &src[selected.bytes.clone()];
    let start = selected.bytes.start + csv_value_offset(raw, marker.start).ok_or(UNMAPPED)?;
    let end = selected.bytes.start
        + csv_value_offset(raw, selected.value.len() - right.len()).ok_or(UNMAPPED)?;
    let mut updated = src.to_owned();
    updated.replace_range(start..end, joiner);
    table.verify_cell_edit(
        &updated,
        (row, cell),
        value.trim(),
        Some(DataBreakEdit::RemoveBefore(end)),
    )?;
    Ok((updated, space))
}

fn data_field_start(line: &str, separator: &str) -> usize {
    line.char_indices()
        .find(|&(i, character)| {
            !character.is_whitespace()
                || matches!(character, '\r' | '\n')
                || line[i..].starts_with(separator)
        })
        .map_or(line.len(), |(i, _)| i)
}

fn csv_closing_quote(content: &str) -> Option<usize> {
    let mut quotes = content.match_indices('"').peekable();
    while let Some((quote, _)) = quotes.next() {
        if quotes.peek().is_some_and(|(next, _)| *next == quote + 1) {
            quotes.next();
        } else {
            return Some(quote);
        }
    }
    None
}

fn csv_record_end(source: &str, separator: &str) -> Option<usize> {
    let mut field = 0;
    let mut end = source.find('\n').unwrap_or(source.len());
    loop {
        let remaining = &source[field..];
        let first = data_field_start(remaining, separator);
        // Scan delimiters and line endings only outside an enclosing quote.
        let scan = if let Some(content) = remaining[first..].strip_prefix('"') {
            field + first + 2 + csv_closing_quote(content)?
        } else {
            field
        };
        if scan > end {
            end = source[scan..]
                .find('\n')
                .map_or(source.len(), |at| scan + at);
        }
        let Some(next) = source[scan..end].find(separator) else {
            return Some(end);
        };
        field = scan + next + separator.len();
    }
}

/// A conservatively recognized field in one record. The enclosing padding
/// and quotes stay outside the returned text range.
fn data_payload(
    line: &str,
    separator: &str,
    format: DataFormat,
) -> Option<(Range<usize>, Option<usize>, bool)> {
    let dsv = format == DataFormat::Dsv;
    let first = data_field_start(line, separator);
    let leading = &line[first..];
    let (start, end, delimiter, quoted) =
        if let Some(content) = leading.strip_prefix('"').filter(|_| !dsv) {
            let start = line.len() - content.len();
            let end = start + csv_closing_quote(content)?;
            let tail = &line[end + 1..];
            let next = tail.find(separator);
            let padding = &tail[..next.unwrap_or(tail.len())];
            if padding.contains(['\r', '\n']) || !padding.trim().is_empty() {
                return None;
            }
            (start, end, next.map(|byte| end + 1 + byte), true)
        } else {
            let delimiter = line
                .match_indices(separator)
                .find(|(byte, _)| !dsv || !line[..*byte].ends_with('\\'))
                .map(|(byte, _)| byte);
            (0, delimiter.unwrap_or(line.len()), delimiter, false)
        };
    let raw = &line[start..end];
    if !quoted && raw.contains(['\r', '\n']) {
        if !dsv {
            return None;
        }
        let escaped = format!("\\{separator}");
        let continuation = raw.rsplit_once('\n').is_some_and(|(earlier, last)| {
            !last.contains('\r')
                && earlier.split('\n').all(|line| {
                    let line = line.strip_suffix('\r').unwrap_or(line);
                    !line.contains('\r') && published_data_row(line).ends_with(&escaped)
                })
        });
        if !continuation {
            return None;
        }
    }
    let start = start + raw.len() - raw.trim_start().len();
    Some((start..start + raw.trim().len(), delimiter, quoted))
}

fn data_record_values(
    mut record: &str,
    separator: &str,
    format: DataFormat,
) -> Option<Vec<String>> {
    let mut values = Vec::new();
    loop {
        let (bytes, delimiter, quoted) = data_payload(record, separator, format)?;
        if format != DataFormat::Dsv && !quoted && record[bytes.clone()].contains('"') {
            return None;
        }
        values.push(decode_data_value(&record[bytes], separator, format));
        let Some(delimiter) = delimiter else {
            return Some(values);
        };
        record = &record[delimiter + separator.len()..];
    }
}

fn final_data_values(tail: &str, separator: &str, format: DataFormat) -> Option<Vec<String>> {
    if let Some(fields) = data_record_values(tail, separator, format) {
        return Some(fields);
    }
    if format == DataFormat::Dsv {
        let escaped = format!("\\{separator}");
        if tail
            .lines()
            .any(|line| published_data_row(line).ends_with(&escaped))
        {
            return None;
        }
    }
    let mut fields = Vec::new();
    let mut remaining = tail;
    while !remaining.is_empty() {
        let end = if format == DataFormat::Dsv {
            remaining.find('\n').unwrap_or(remaining.len())
        } else {
            csv_record_end(remaining, separator)?
        };
        let record = remaining[..end].trim_end_matches('\r');
        if !published_data_row(record).is_empty() {
            fields.extend(data_record_values(record, separator, format)?);
        }
        remaining = remaining.get(end + 1..).unwrap_or_default();
    }
    (!fields.is_empty()).then_some(fields)
}

fn decode_data_value(value: &str, separator: &str, format: DataFormat) -> String {
    if format == DataFormat::Dsv {
        let unescaped = value.replace(&format!("\\{separator}"), separator);
        return if unescaped.contains('\n') {
            unescaped
                .lines()
                .map(published_data_row)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            unescaped
        };
    }
    csv_value_characters(value)
        .map(|(_, character)| character)
        .collect()
}

fn csv_value_characters(value: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut characters = value.char_indices().peekable();
    let mut previous_quote = false;
    std::iter::from_fn(move || {
        while let Some((byte, character)) = characters.next() {
            if character == '"' && previous_quote {
                continue;
            }
            previous_quote = character == '"';
            let character =
                if character == '\r' && characters.next_if(|(_, next)| *next == '\n').is_some() {
                    '\n'
                } else {
                    character
                };
            return Some((byte, character));
        }
        None
    })
}

fn csv_value_offset(raw: &str, offset: usize) -> Option<usize> {
    let mut decoded = 0;
    for (byte, character) in csv_value_characters(raw) {
        if decoded == offset {
            return Some(byte);
        }
        decoded += character.len_utf8();
    }
    (decoded == offset).then_some(raw.len())
}

fn rewrite_quoted_paragraph(raw: &str, before: &str, after: &str) -> Option<String> {
    let prefix = before
        .chars()
        .zip(after.chars())
        .take_while(|(old, new)| old == new)
        .map(|(old, _)| old.len_utf8())
        .sum::<usize>();
    let suffix = before[prefix..]
        .chars()
        .rev()
        .zip(after[prefix..].chars().rev())
        .take_while(|(old, new)| old == new)
        .map(|(old, _)| old.len_utf8())
        .sum::<usize>();
    let start = csv_value_offset(raw, prefix)?;
    let end = csv_value_offset(raw, before.len() - suffix)?;
    let encoded = after[prefix..after.len() - suffix].replace('"', "\"\"");
    let replacement = restore_data_cell_lines(raw.get(start..end)?, encoded, false);
    let mut result = raw.to_owned();
    result.replace_range(start..end, &replacement);
    Some(result)
}

fn restore_data_cell_lines(original: &str, updated: String, retain_padding: bool) -> String {
    if !updated.contains('\n') {
        return updated;
    }
    let mut result = String::new();
    for (before, after) in original
        .split_inclusive('\n')
        .zip(updated.split_inclusive('\n'))
    {
        if let Some(line) = after.strip_suffix('\n') {
            result.push_str(line);
            if retain_padding {
                let raw = before.trim_end_matches(['\r', '\n']);
                result.push_str(&raw[published_data_row(raw).len()..]);
            }
            result.push_str(if before.ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            });
        } else {
            result.push_str(after);
        }
    }
    result
}

fn nested_table_source(
    document: &Document<'_>,
    src: &str,
    line: usize,
    outer_separator: &str,
) -> Result<String, String> {
    let table = LocatedTable::new(document, src, line).ok_or(UNMAPPED)?;
    if table.separator != "|" {
        return Err("The table must use its standard cell separator before insertion.".into());
    }
    // Inside an exclamation-separated cell, the comma-delimited spelling
    // with an explicit PSV format keeps both the delimiters and the cell
    // separators distinct from the enclosing table.
    let (marker, separator, metadata) = if outer_separator == "!" {
        (",", "¦", "[format=psv,separator=¦]\n")
    } else {
        ("!", "!", "")
    };
    let mut replacements = vec![
        (
            table.source.metadata.end..table.source.metadata.end + 1,
            marker.to_owned(),
        ),
        (
            table.source.body.end..table.source.body.end + 1,
            marker.to_owned(),
        ),
    ];
    for cell in table.rows.iter().flatten() {
        replacements.push((cell.raw.start - 1..cell.raw.start, separator.to_owned()));
        let content = &src[cell.raw.clone()];
        if content.contains(separator) {
            replacements.push((
                cell.raw.clone(),
                content.replace(separator, &format!("\\{separator}")),
            ));
        }
    }
    let mut nested = src.to_owned();
    replacements.sort_by_key(|(range, _)| range.start);
    for (range, value) in replacements.into_iter().rev() {
        nested.replace_range(range, &value);
    }
    nested.insert_str(table.source.metadata.start, metadata);
    Ok(nested)
}

pub(crate) fn replace_cell_text(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    value: &str,
) -> Result<String, String> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        return LocatedDataTable::with_text_cells(&document, src, table_line)
            .ok_or(UNMAPPED)?
            .replace_cell(src, row, cell, value, None);
    };
    let selected = table.cells(row, cell).ok_or(UNMAPPED)?;
    if !editable_cell_text(selected) || value.contains('\0') {
        return Err("This cell does not contain simple text that can be edited directly.".into());
    }
    let raw = &src[selected.raw.clone()];
    let separator = &table.separator;
    if raw.trim().replace(&format!("\\{separator}"), separator) == value.trim() {
        return Ok(src.to_owned());
    }
    let mut replacement = value
        .trim()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace(separator, &format!("\\{separator}"));
    let end = selected.raw.start + raw.trim_end().len();
    let start = end - raw.trim().len();
    if start == selected.raw.start
        && replacement.len() >= 3
        && replacement.bytes().all(|byte| byte == b'=')
    {
        replacement.insert(0, ' ');
    }
    if selected.raw.is_empty() && !replacement.is_empty() {
        replacement.push(' ');
    }
    let mut plan = table.cell_plan(row, cell);
    plan.require_text = true;
    plan.rows[row][cell].raw = replacement.trim().to_owned().into();
    plan.rows[row][cell].html = None;
    plan.replacements.push((start..end, replacement));
    verify_plan(&table, table_line, plan).map(|updated| updated.0)
}

fn editable_cell_text(cell: &Cell<'_>) -> bool {
    if cell.block.style() != ColumnStyle::Literal
        && cell
            .block
            .span()
            .data()
            .trim()
            .lines()
            .any(|line| line.trim().is_empty())
    {
        return false;
    }
    match cell.block.content() {
        TableCellContent::Simple(_) => true,
        TableCellContent::AsciiDoc(document) if document.title().is_none() => {
            match document.blocks() {
                [] => true,
                [Block::Simple(block)] => {
                    block.style() == SimpleBlockStyle::Paragraph
                        && block.title().is_none()
                        && block.attrlist().is_none()
                }
                _ => false,
            }
        }
        TableCellContent::AsciiDoc(_) => false,
    }
}

const HORIZONTAL: &[(&str, &str)] = &[("left", "<"), ("center", "^"), ("right", ">")];
const VERTICAL: &[(&str, &str)] = &[("top", ".<"), ("middle", ".^"), ("bottom", ".>")];
const STYLES: &[(&str, &str)] = &[
    ("default", "d"),
    ("asciidoc", "a"),
    ("emphasis", "e"),
    ("header", "h"),
    ("literal", "l"),
    ("monospace", "m"),
    ("strong", "s"),
];

fn option_marker(
    options: &'static [(&'static str, &'static str)],
    value: &str,
) -> Option<&'static str> {
    if value.is_empty() {
        Some("")
    } else {
        options
            .iter()
            .find_map(|&(name, marker)| (name == value).then_some(marker))
    }
}

/// A selection uses the direct rendered rows and cells, including the header and footer.
pub(crate) fn edit(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    action: TableAction,
) -> Result<(String, usize, usize), String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let updated = edit_geometry(&document, src, table_line, row, cell, action)?;
    let removal = match action {
        TableAction::DeleteRow => Some("Deleting table rows"),
        TableAction::DeleteOnlyRow => Some("Deleting the selected row"),
        TableAction::DeleteColumn => Some("Deleting the column"),
        _ => None,
    };
    if let Some(removal) = removal {
        protect_table_range_references(&document, &updated.0, &options, removal)?;
    }
    if matches!(
        action,
        TableAction::DuplicateRow
            | TableAction::DuplicateRowGroup
            | TableAction::DuplicateColumn
            | TableAction::DuplicateColumnGroup
    ) {
        let checked = asciidoc_html5::load_with(&updated.0, &options);
        if let Some(source) = retarget_copied_cells(
            &document, &checked, &updated.0, table_line, (updated.1, updated.2), action, &options,
        )?
        {
            return Ok((source, updated.1, updated.2));
        }
        crate::block_edit::validate_copy_links(&document, &checked, &options)?;
    }
    Ok(updated)
}

fn retarget_copied_cells(
    original: &Document<'_>,
    draft: &Document<'_>,
    source: &str,
    line: usize,
    (row, cell): (usize, usize),
    action: TableAction,
    options: &asciidoc_html5::Options,
) -> Result<Option<String>, String> {
    let Some(layout) = ReferenceTable::new(draft, source, line) else {
        return Ok(None);
    };
    let columns = matches!(action, TableAction::DuplicateColumn | TableAction::DuplicateColumnGroup);
    let part = if columns { "column" } else { "row" };
    // Locate the copy from the verified focus cell. A vertical span can
    // move a pipe cell's visual column away from its index in the row.
    // In delimited data, multiple rows can share the same source record.
    let mut copied = Vec::new();
    let mapping = match &layout {
        ReferenceTable::Pipe(table) => {
            let selected = table.rows.get(row).and_then(|cells| cells.get(cell))
                .ok_or(CHANGED_STRUCTURE)?;
            if columns {
                let boundaries = table.column_group_boundaries();
                let group = containing_group(&boundaries, selected.column);
                let span = boundaries[group]..boundaries[group + 1];
                for field in table.rows.iter().flatten().filter(|field| span.contains(&field.column)) {
                    copied.push((field.block, &field.raw));
                }
            } else {
                let boundaries = table.row_group_boundaries();
                let group = containing_group(&boundaries, row);
                for field in table.rows[boundaries[group]..boundaries[group + 1]].iter().flatten() {
                    copied.push((field.block, &field.raw));
                }
            }
            &table.source
        }
        ReferenceTable::Data(table) => {
            let rows = match action {
                TableAction::DuplicateRow => row..row + 1,
                TableAction::DuplicateRowGroup => table.body_row_group(row).ok_or(CHANGED_STRUCTURE)?,
                _ => 0..table.rows.len(),
            };
            for record in table.rows.get(rows).ok_or(CHANGED_STRUCTURE)? {
                let fields = if columns {
                    record.cells.get(cell..=cell).ok_or(CHANGED_STRUCTURE)?
                } else {
                    &record.cells
                };
                for field in fields {
                    copied.push((field.block, &field.bytes));
                }
            }
            &table.source
        }
    };
    let mut anchors = Vec::new();
    let mut rendered = Vec::new();
    for (field, bytes) in &copied {
        if let TableCellContent::Simple(content) = field.content() {
            collect_copied_anchors(
                draft,
                mapping,
                bytes,
                content.inlines(),
                &mut anchors,
            )?;
            rendered.push(content.rendered_html());
        }
    }
    if anchors.is_empty() {
        return Ok(None);
    }
    if rendered.len() != copied.len() {
        return Err(
            "The links in a compound cell could not be separated from the copied anchors.".into(),
        );
    }

    use crate::section_edit::{rendered_ids, rendered_local_targets};
    let original_html = asciidoc_html5::convert_document_with(original, options);
    let mut occupied: HashSet<_> = original
        .catalog()
        .ids()
        .chain(rendered_ids(&original_html))
        .chain(rendered_local_targets(&original_html))
        .map(str::to_owned)
        .collect();
    let mut new_ids = HashMap::new();
    let mut patches = Vec::new();
    for (range, id) in anchors {
        if new_ids.contains_key(&id)
            || rendered_ids(&original_html)
                .filter(|old| *old == id)
                .count()
                != 1
        {
            return Err(format!(
                "The anchor “{id}” must identify one unique destination."
            ));
        }
        let base = format!("{id}-copy");
        let mut candidate = base.clone();
        let mut suffix = 2;
        while !occupied.insert(candidate.clone()) {
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        patches.push((range, candidate.clone()));
        new_ids.insert(id, candidate);
    }

    let mut expected = Vec::new();
    let mut mapped_targets = Vec::new();
    for link in &crate::link_edit::source_references(draft, source) {
        let range = link.authored_range();
        let target = link
            .href()
            .strip_prefix('#')
            .filter(|_| copied.iter().any(|(_, bytes)| contains_range(bytes, &range)));
        if let Some((id, new)) = target.and_then(|id| new_ids.get_key_value(id)) {
            let target = link
                .literal_fragment_range()
                .ok_or_else(|| format!("A link in the copied {part} could not be redirected safely."))?;
            patches.push((target, new.clone()));
            expected.push(format!("#{new}"));
            mapped_targets.push(id.as_str());
        } else {
            expected.push(link.href().to_owned());
        }
    }
    // A rendered link can come from passthrough content without a writable macro.
    let mut rendered_targets: Vec<_> = rendered
        .into_iter()
        .flat_map(rendered_local_targets)
        .filter(|id| new_ids.contains_key(*id))
        .collect();
    rendered_targets.sort_unstable();
    mapped_targets.sort_unstable();
    if rendered_targets != mapped_targets {
        return Err(format!("A link in the copied {part} could not be redirected safely."));
    }

    patches.sort_unstable_by_key(|(range, _)| range.start);
    let mut updated = source.to_owned();
    let mut boundary = source.len();
    for (range, replacement) in patches.iter().rev() {
        if range.end > boundary || updated.get(range.clone()).is_none() {
            return Err(UNMAPPED.into());
        }
        boundary = range.start;
        updated.replace_range(range.clone(), replacement);
    }
    let verified = asciidoc_html5::load_with(&updated, options);
    let after = ReferenceTable::new(&verified, &updated, line).ok_or(CHANGED_STRUCTURE)?;
    if !layout.preserves_boundaries(&after, &patches) {
        return Err(CHANGED_STRUCTURE.into());
    }
    let links = crate::link_edit::source_references(&verified, &updated);
    if expected
        .iter()
        .map(String::as_str)
        .ne(links.iter().map(|link| link.href()))
    {
        return Err(format!("A link in the copied {part} could not be verified."));
    }
    let html = asciidoc_html5::convert_document_with(&verified, options);
    if new_ids.values().any(|id| {
        !verified.catalog().contains_id(id)
            || rendered_ids(&html)
                .filter(|rendered| *rendered == id)
                .count()
                != 1
    }) {
        return Err(format!("A new destination in the copied {part} could not be verified."));
    }
    crate::block_edit::validate_copy_links(original, &verified, options)?;
    Ok(Some(updated))
}

fn collect_copied_anchors(
    document: &Document<'_>,
    source: &TableSource<'_>,
    cell: &Range<usize>,
    nodes: &[InlineNode<'_>],
    found: &mut Vec<(Range<usize>, String)>,
) -> Result<(), String> {
    const ANCHOR_UNMAPPED: &str =
        "An anchor in the selected cells has no independently mapped spelling.";
    for node in nodes {
        match node {
            InlineNode::Anchor(anchor) if !anchor.is_bibliography => {
                let span = anchor.span();
                let origin = document.origin_of(span);
                let range = source
                    .original_range(span)
                    .filter(|range| contains_range(cell, range))
                    .filter(|_| origin.file.is_none() && origin.fidelity == Fidelity::Verbatim)
                    .ok_or(ANCHOR_UNMAPPED)?;
                let raw = &source.src[range.clone()];
                let fields = crate::inline_authoring::parse(raw)
                    .filter(|fields| {
                        fields.kind == crate::inline_authoring::InlineKind::Anchor
                            && fields.primary == anchor.id.as_ref()
                    })
                    .ok_or(ANCHOR_UNMAPPED)?;
                let target = raw
                    .strip_prefix("anchor:")
                    .or_else(|| raw.strip_prefix("[[").map(str::trim_start))
                    .filter(|target| target.starts_with(&fields.primary))
                    .ok_or(ANCHOR_UNMAPPED)?;
                let start = range.start + raw.len() - target.len();
                found.push((start..start + fields.primary.len(), fields.primary));
            }
            InlineNode::Styled(styled) if styled.passthrough.is_none() => {
                collect_copied_anchors(document, source, cell, &styled.children, found)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn contains_range(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn edit_geometry(
    document: &Document<'_>,
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    action: TableAction,
) -> Result<(String, usize, usize), String> {
    let Some(table) = LocatedTable::new(document, src, table_line) else {
        let table = LocatedDataTable::with_ragged(document, src, table_line).ok_or(UNMAPPED)?;
        return match action {
            TableAction::DuplicateRow => table.duplicate_row(row, cell),
            TableAction::DuplicateRowGroup => table.duplicate_row_group(row, cell),
            TableAction::DeleteRow => table.delete_row(row, cell),
            TableAction::DeleteOnlyRow => table.delete_only_row(row, cell),
            TableAction::MoveRowUp | TableAction::MoveRowDown => {
                table.move_row(row, cell, action == TableAction::MoveRowUp)
            }
            TableAction::MoveOnlyRowUp | TableAction::MoveOnlyRowDown => {
                table.move_only_row(row, cell, action == TableAction::MoveOnlyRowUp)
            }
            TableAction::InsertColumnBefore
            | TableAction::InsertColumnAfter
            | TableAction::DuplicateColumn
            | TableAction::DeleteColumn
            | TableAction::MoveColumnLeft
            | TableAction::MoveColumnRight => table.reshape_columns(row, cell, action),
            _ => table.insert_row(row, cell, action),
        };
    };
    let plan = table.plan(row, cell, action)?;
    verify_plan(&table, table_line, plan)
}

struct TableDeletionRepair {
    edited: (String, usize, usize),
    incoming: Vec<String>,
    destinations: Vec<String>,
    linked_tables: Vec<usize>,
}

pub(crate) fn table_removal_destinations(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    action: TableAction,
) -> Option<Vec<String>> {
    Some(
        table_deletion_repair(src, table_line, row, cell, action)
            .ok()?
            .destinations,
    )
}

pub(crate) fn retarget_and_delete_table_structure(
    src: &str,
    (table_line, row, cell): (usize, usize, usize),
    action: TableAction,
    target: &str,
) -> Result<(String, usize, usize), String> {
    let repair = table_deletion_repair(src, table_line, row, cell, action)?;
    if !repair.destinations.iter().any(|id| id == target) {
        return Err("Choose a link destination that will remain in the document.".into());
    }
    let options = preview_options();
    let (edited, row, cell) = repair.edited;
    let draft = asciidoc_html5::load_with(&edited, &options);
    // Work on the validated deletion draft. Its remaining references have
    // exact source locations even when two rows shared a physical record.
    let linked_tables = repair
        .linked_tables
        .iter()
        .map(|&line| {
            ReferenceTable::new(&draft, &edited, line)
                .map(|table| (line, table))
                .ok_or(CHANGED_STRUCTURE)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let references = crate::link_edit::source_references(&draft, &edited);
    let destination = format!("#{target}");
    let mut patches = Vec::new();
    for reference in references
        .iter()
        .filter(|reference| points_to_removed_table_content(reference.href(), &repair.incoming))
    {
        let range = reference.authored_range();
        let separator = linked_tables
            .iter()
            .find_map(|(_, table)| table.dsv_separator_at(&range));
        let patch = if let Some(separator) =
            separator.filter(|separator| destination.contains(*separator))
        {
            reference
                .destination_patch_in_dsv(&edited, &destination, separator)
                .ok_or(UNMAPPED)?
        } else {
            reference
                .destination_patch(&edited, &destination)
                .ok_or(UNMAPPED)?
        };
        patches.push(patch);
    }
    let mut redirected = edited.clone();
    let mut boundary = redirected.len();
    for (range, replacement) in patches.iter().rev() {
        if range.end > boundary || redirected.get(range.clone()).is_none() {
            return Err(UNMAPPED.into());
        }
        boundary = range.start;
        redirected.replace_range(range.clone(), replacement);
    }
    let checked = asciidoc_html5::load_with(&redirected, &options);
    for (line, before) in &linked_tables {
        let after = ReferenceTable::new(&checked, &redirected, *line).ok_or(CHANGED_STRUCTURE)?;
        if !before.preserves_boundaries(&after, &patches) {
            return Err("The new destination would change the layout of another table.".into());
        }
    }
    let expected = references.iter().map(|reference| {
        if points_to_removed_table_content(reference.href(), &repair.incoming) {
            destination.as_str()
        } else {
            reference.href()
        }
    });
    let actual = crate::link_edit::source_references(&checked, &redirected);
    if !expected.eq(actual.iter().map(|reference| reference.href())) {
        return Err("A reference could not be redirected safely.".into());
    }
    let draft_html = asciidoc_html5::convert_document_with(&draft, &options);
    let checked_html = asciidoc_html5::convert_document_with(&checked, &options);
    if !crate::section_edit::rendered_ids(&draft_html)
        .eq(crate::section_edit::rendered_ids(&checked_html))
    {
        return Err("Redirecting a link would change a surviving destination.".into());
    }
    let original = asciidoc_html5::load_with(src, &options);
    protect_table_range_references(
        &original,
        &redirected,
        &options,
        "Deleting the selected table cells",
    )?;
    Ok((redirected, row, cell))
}

fn table_deletion_repair(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    action: TableAction,
) -> Result<TableDeletionRepair, String> {
    if !matches!(
        action,
        TableAction::DeleteRow | TableAction::DeleteOnlyRow | TableAction::DeleteColumn
    ) {
        return Err("Select a row or column to delete.".into());
    }
    let options = preview_options();
    let original = asciidoc_html5::load_with(src, &options);
    let edited = edit_geometry(&original, src, table_line, row, cell, action)?;
    let draft = asciidoc_html5::load_with(&edited.0, &options);
    let original_html = asciidoc_html5::convert_document_with(&original, &options);
    let draft_html = asciidoc_html5::convert_document_with(&draft, &options);
    let incoming: Vec<_> =
        crate::section_edit::broken_targets(&original, &draft, &original_html, &draft_html)
            .into_iter()
            .map(str::to_owned)
            .collect();
    if incoming.is_empty() {
        return Err("No surviving links point to the selected table cells.".into());
    }

    let locations = SourceLocations::new(&draft, &edited.0);
    let mut authored_text = Vec::new();
    let mut table_lines = Vec::new();
    let mut remaining: Vec<_> = draft.child_blocks().collect();
    while let Some(block) = remaining.pop() {
        authored_text.extend(block.title_source().and_then(|span| locations.range(span)));
        if matches!(block, Block::Table(_)) {
            table_lines.extend(locations.range(block.span()));
            continue;
        }
        let content = match block {
            Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph => {
                Some(paragraph.content().original())
            }
            Block::Section(section) => Some(section.section_title_source()),
            Block::Quote(quote) => quote.content().map(|content| content.original()),
            Block::ListItem(item) => match item.list_item_marker() {
                ListItemMarker::DefinedTerm { term, .. } => Some(term.original()),
                _ => None,
            },
            _ => None,
        };
        authored_text.extend(content.and_then(|span| locations.range(span)));
        remaining.extend(block.child_blocks());
    }
    let mut locally_mapped = std::collections::HashSet::new();
    let mut linked_tables = HashMap::new();
    let references = crate::link_edit::source_references(&draft, &edited.0);
    for reference in references
        .iter()
        .filter(|reference| points_to_removed_table_content(reference.href(), &incoming))
    {
        let line = reference.line();
        if !authored_text
            .iter()
            .any(|range| (range.start..=range.end).contains(&line))
        {
            let table_line = table_lines
                .iter()
                .find(|range| (range.start..=range.end).contains(&line))
                .map(|range| range.start)
                .ok_or("A link in this content could not be redirected safely.")?;
            let bytes = reference.authored_range();
            let table = linked_tables
                .entry(table_line)
                .or_insert_with(|| ReferenceTable::new(&draft, &edited.0, table_line))
                .as_ref()
                .ok_or(UNMAPPED)?;
            if !table.contains_editable_cell(&bytes) {
                return Err(
                    "A link in a protected table cell could not be redirected safely.".into(),
                );
            }
        }
        locally_mapped.extend(reference.href().strip_prefix('#'));
    }
    if !incoming
        .iter()
        .all(|id| locally_mapped.contains(id.as_str()))
    {
        return Err("A reference could not be redirected safely.".into());
    }

    let destinations = crate::block_edit::remaining_destinations(&draft, &locations, &draft_html);
    let linked_tables = linked_tables.into_keys().collect();
    Ok(TableDeletionRepair {
        edited,
        incoming,
        destinations,
        linked_tables,
    })
}

enum ReferenceTable<'a> {
    Pipe(LocatedTable<'a>),
    Data(LocatedDataTable<'a>),
}

impl<'a> ReferenceTable<'a> {
    fn new(document: &'a Document<'_>, source: &'a str, line: usize) -> Option<Self> {
        if let Some(table) = LocatedTable::new(document, source, line) {
            return Some(Self::Pipe(table));
        }
        LocatedDataTable::with_editable_cells(document, source, line).map(Self::Data)
    }

    fn contains_editable_cell(&self, bytes: &Range<usize>) -> bool {
        let contains = |field: &Range<usize>| field.start <= bytes.start && bytes.end <= field.end;
        match self {
            Self::Pipe(table) => table.rows.iter().flatten().any(|cell| {
                matches!(cell.block.content(), TableCellContent::Simple(_))
                    && editable_cell_text(cell)
                    && contains(&cell.raw)
            }),
            Self::Data(table) => table
                .rows
                .iter()
                .take_while(|row| row.bytes.end <= table.protected_source_start())
                .flat_map(|row| &row.cells)
                .any(|cell| contains(&cell.bytes)),
        }
    }

    fn dsv_separator_at(&self, bytes: &Range<usize>) -> Option<&str> {
        let Self::Data(table) = self else { return None };
        (table.block.data_format() == DataFormat::Dsv && self.contains_editable_cell(bytes))
            .then_some(table.separator)
    }

    fn preserves_boundaries(&self, after: &Self, edits: &[(Range<usize>, String)]) -> bool {
        // The link writer changes only its verified ranges and keeps physical
        // line breaks intact. Each reopened field must still own its original
        // source, allowing only for the lengths of those verified edits.
        let shift = |offset: usize| {
            let (removed, written) = edits
                .iter()
                .take_while(|(range, _)| range.end <= offset)
                .fold((0, 0), |(removed, written), (range, replacement)| {
                    (removed + range.len(), written + replacement.len())
                });
            offset - removed + written
        };
        let same_bytes = |before: &Range<usize>, after: &Range<usize>| {
            shift(before.start) == after.start && shift(before.end) == after.end
        };
        match (self, after) {
            (Self::Pipe(before), Self::Pipe(after)) => {
                before.separator == after.separator
                    && same_bytes(&before.source.body, &after.source.body)
                    && same_column_formats(before.block, after.block, None)
                    && before.first_body == after.first_body
                    && before.body_end == after.body_end
                    && before.rows.len() == after.rows.len()
                    && before.rows.iter().zip(&after.rows).all(|(before, after)| {
                        before.len() == after.len()
                            && before.iter().zip(after).all(|(old, new)| {
                                old.column == new.column
                                    && old.spec == new.spec
                                    && old.format() == new.format()
                                    && same_bytes(&old.raw, &new.raw)
                            })
                    })
            }
            (Self::Data(before), Self::Data(after)) => {
                before.separator == after.separator
                    && same_bytes(&before.source.body, &after.source.body)
                    && same_column_formats(before.block, after.block, None)
                    && before.same_roles(after)
                    && before.same_record_ownership(after)
                    && before.publisher_mapped_row_roles_agree()
                    && after.publisher_mapped_row_roles_agree()
                    && before.protected_source() == after.protected_source()
                    && before
                        .records
                        .iter()
                        .zip(&after.records)
                        .all(|(old, new)| same_bytes(&old.bytes, &new.bytes))
                    && before.rows.iter().zip(&after.rows).all(|(before, after)| {
                        before.cells.len() == after.cells.len()
                            && before.cells.iter().zip(&after.cells).all(|(old, new)| {
                                old.quoted == new.quoted
                                    && same_bytes(&old.field, &new.field)
                                    && same_bytes(&old.bytes, &new.bytes)
                            })
                    })
            }
            _ => false,
        }
    }
}

fn points_to_removed_table_content(href: &str, incoming: &[String]) -> bool {
    href.strip_prefix('#')
        .is_some_and(|id| incoming.iter().any(|target| target == id))
}

pub(crate) fn append_row_after_final_cell(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
) -> Option<(String, usize, usize)> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        let table = LocatedDataTable::with_ragged(&document, src, table_line)?;
        if table.block.footer_row().is_some()
            || row + 1 != table.rows.len()
            || cell + 1 != table.rows.last()?.cells.len()
        {
            return None;
        }
        return table
            .insert_row(row, cell, TableAction::InsertRowAfter)
            .ok();
    };
    let last = table
        .rows
        .iter()
        .enumerate()
        .rev()
        .find_map(|(row, cells)| Some((row, cells.len().checked_sub(1)?)))?;
    if last != (row, cell) || !(table.first_body..table.body_end).contains(&row) {
        return None;
    }
    let mut plan = table.cell_plan(row, cell);
    table.insert_row(&mut plan, table.body_end).ok()?;
    verify_plan(&table, table_line, plan).ok()
}

fn verify_plan(
    table: &LocatedTable<'_>,
    table_line: usize,
    mut plan: Plan<'_>,
) -> Result<(String, usize, usize), String> {
    let options = preview_options();
    let updated = plan.apply(table.src);

    let edited = asciidoc_html5::load_with(&updated, &options);
    let check = LocatedTable::new(&edited, &updated, table_line).ok_or(CHANGED_STRUCTURE)?;
    if table.block.id() != check.block.id()
        || !same_column_formats(table.block, check.block, plan.column_order.as_deref())
        || table.first_body != check.first_body
        || plan.body_end != check.body_end
        || plan.require_text
            && !check
                .cells(plan.focus_row, plan.focus_cell)
                .is_some_and(editable_cell_text)
        || !plan.matches(&check)
    {
        return Err(CHANGED_STRUCTURE.into());
    }
    Ok((updated, plan.focus_row, plan.focus_cell))
}

fn same_column_formats(
    before: &TableBlock<'_>,
    after: &TableBlock<'_>,
    order: Option<&[Option<usize>]>,
) -> bool {
    let Some(order) = order else {
        return before.columns() == after.columns();
    };
    order.len() == after.columns().len()
        && order.iter().zip(after.columns()).all(|(original, column)| {
            if let Some(index) = original {
                before.columns().get(*index) == Some(column)
            } else {
                column.width() == 1
                    && column.is_autowidth() == before.is_autowidth()
                    && column.h_align() == HorizontalAlignment::Left
                    && column.v_align() == VerticalAlignment::Top
                    && column.style() == ColumnStyle::Default
            }
        })
}

/// Whether selection and layout permit an attempt. Edits also check the reparsed result.
#[cfg(test)]
pub(crate) fn available(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
    action: TableAction,
) -> bool {
    available_actions(src, table_line, row, cell)
        .0
        .contains(&action)
}

pub(crate) fn available_actions(
    src: &str,
    table_line: usize,
    row: usize,
    cell: usize,
) -> (Vec<TableAction>, usize) {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let Some(table) = LocatedTable::new(&document, src, table_line) else {
        let Some(table) = LocatedDataTable::with_ragged(&document, src, table_line) else {
            return (Vec::new(), 0);
        };
        let mut actions = Vec::new();
        if table.blank_record().is_some() {
            actions.extend(
                [TableAction::InsertRowBefore, TableAction::InsertRowAfter]
                    .into_iter()
                    .filter(|&action| table.insert_row(row, cell, action).is_ok()),
            );
        }
        actions.extend(
            [TableAction::MoveRowUp, TableAction::MoveRowDown]
                .into_iter()
                .filter(|&action| {
                    table
                        .move_row(row, cell, action == TableAction::MoveRowUp)
                        .is_ok()
                }),
        );
        actions.extend(
            [TableAction::MoveOnlyRowUp, TableAction::MoveOnlyRowDown]
                .into_iter()
                .filter(|&action| {
                    table
                        .move_only_row(row, cell, action == TableAction::MoveOnlyRowUp)
                        .is_ok()
                }),
        );
        if table.delete_row(row, cell).is_ok() {
            actions.push(TableAction::DeleteRow);
        }
        if table.duplicate_row(row, cell).is_ok() {
            actions.push(TableAction::DuplicateRow);
        }
        if table.duplicate_row_group(row, cell).is_ok() {
            actions.push(TableAction::DuplicateRowGroup);
        }
        if table.delete_only_row(row, cell).is_ok() {
            actions.push(TableAction::DeleteOnlyRow);
        }
        let row_group_size = table.body_row_group(row).map_or(0, |group| group.len());
        actions.extend(
            [
                TableAction::InsertColumnBefore,
                TableAction::InsertColumnAfter,
                TableAction::DuplicateColumn,
                TableAction::DeleteColumn,
                TableAction::MoveColumnLeft,
                TableAction::MoveColumnRight,
            ]
            .into_iter()
            .filter(|&action| table.reshape_columns(row, cell, action).is_ok()),
        );
        return (actions, row_group_size);
    };
    let actions = [
        TableAction::MergeRight,
        TableAction::MergeDown,
        TableAction::Split,
        TableAction::InsertRowBefore,
        TableAction::InsertRowAfter,
        TableAction::DuplicateRow,
        TableAction::DuplicateRowGroup,
        TableAction::DeleteRow,
        TableAction::MoveRowUp,
        TableAction::MoveRowDown,
        TableAction::MoveColumnLeft,
        TableAction::MoveColumnRight,
        TableAction::DuplicateColumn,
        TableAction::DuplicateColumnGroup,
        TableAction::InsertColumnBefore,
        TableAction::InsertColumnAfter,
        TableAction::DeleteColumn,
    ]
    .into_iter()
    .filter(|&action| table.plan(row, cell, action).is_ok())
    .collect();
    (actions, 1)
}

struct LocatedTable<'a> {
    src: &'a str,
    block: &'a TableBlock<'a>,
    rows: Vec<Vec<Cell<'a>>>,
    separator: String,
    source: TableSource<'a>,
    first_body: usize,
    body_end: usize,
}

pub(crate) fn make_repeated_cells_independent(src: &str, line: usize) -> Option<String> {
    let options = preview_options().source_locations(false);
    let original = asciidoc_html5::load_with(src, &options);
    let (table, source, separator) = LocatedTable::source_parts(&original, src, line)?;
    let mut cells = table
        .header_row()
        .into_iter()
        .chain(table.body_rows())
        .chain(table.footer_row())
        .flat_map(|row| row.cells())
        .map(|cell| Some((cell, source.original_range(cell.span())?)))
        .peekable();
    let mut end = None;
    let mut patches = Vec::new();
    while let Some(cell) = cells.next() {
        let (cell, range) = cell?;
        let mapped = source.cell_with_spec(cell, &separator, end, 0)?;
        end = Some(range.end);
        let mut repeats = 1;
        while cells
            .next_if(|cell| cell.as_ref().is_some_and(|(_, next)| *next == range))
            .is_some()
        {
            repeats += 1;
        }
        // A factor of one produces a single cell but still has a repeat prefix.
        if repeats == 1 && !mapped.spec.contains('*') {
            continue;
        }
        let (factor, style) = mapped.spec.split_once('*')?;
        if factor.parse::<usize>().ok()? != repeats {
            return None;
        }
        let raw = src.get(range.clone())?;
        let written = format!("{style}{separator}{raw}");
        let spacing = if raw.ends_with([' ', '\t', '\n']) {
            ""
        } else {
            " "
        };
        let mut expanded = written.clone();
        expanded.push_str(&format!("{spacing}{written}").repeat(repeats - 1));
        patches.push((mapped.prefix.start..range.end, expanded));
    }
    if patches.is_empty() || !src.get(end?..source.body.end)?.trim().is_empty() {
        return None;
    }
    let mut updated = src.to_owned();
    for (range, expanded) in patches.into_iter().rev() {
        updated.replace_range(range, &expanded);
    }
    let verified = asciidoc_html5::load_with(&updated, &options);
    LocatedTable::new(&verified, &updated, line)?;
    (asciidoc_html5::convert_document_with(&original, &options)
        == asciidoc_html5::convert_document_with(&verified, &options))
    .then_some(updated)
}

struct TableRectangle {
    rows: Range<usize>,
    columns: Range<usize>,
    cells: Vec<(usize, usize)>,
}

impl TableRectangle {
    fn contains_cell(&self, row: usize, cell: &Cell<'_>) -> bool {
        row >= self.rows.start
            && row + cell.block.rowspan() <= self.rows.end
            && cell.column >= self.columns.start
            && cell.column + cell.block.colspan() <= self.columns.end
    }
}

impl<'a> LocatedTable<'a> {
    fn source_parts(
        document: &'a Document<'_>,
        src: &'a str,
        line: usize,
    ) -> Option<(&'a TableBlock<'a>, TableSource<'a>, String)> {
        let locations = SourceLocations::new(document, src);
        let selector = BlockSelector::new().traverse_documents(true);
        let mut blocks = document.find_blocks(&selector).filter_map(|block| {
            let Block::Table(table) = block else {
                return None;
            };
            let span = table.span();
            let lines = locations.range(span)?;
            (span.col() == 1 && lines.start == line).then_some((table, lines))
        });
        let (block, lines) = blocks.next()?;
        if blocks.next().is_some() || block.data_format() != DataFormat::Psv {
            return None;
        }

        let source = TableSource::new(src, lines, block.span().line())?;
        let separator = block
            .attrlist()
            .and_then(|attributes| attributes.named_attribute("separator"))
            .map(|attribute| attribute.value())
            .filter(|value| !value.is_empty())
            // The parser resolves this spelling to the tab that prefixes
            // each source cell. Keep the attribute itself as authored.
            .map(|value| if value == "\\t" { "\t" } else { value })
            .unwrap_or(if src.as_bytes().get(source.metadata.end) == Some(&b'!') {
                "!"
            } else {
                "|"
            })
            .to_owned();
        if separator != "\t"
            && (separator.contains(char::is_whitespace) || separator.contains('\\'))
        {
            return None;
        }
        Some((block, source, separator))
    }

    fn new(document: &'a Document<'_>, src: &'a str, line: usize) -> Option<Self> {
        let (block, source, separator) = Self::source_parts(document, src, line)?;
        let mut last_end = None;
        let mut rows = Vec::new();
        let rows_in_order = block
            .header_row()
            .into_iter()
            .chain(block.body_rows())
            .chain(block.footer_row());
        let first_body = usize::from(block.header_row().is_some());
        let body_end = first_body + block.body_rows().len();
        let row_count = body_end + usize::from(block.footer_row().is_some());
        let mut occupied = vec![0; block.columns().len()];
        for (row_index, row) in rows_in_order.enumerate() {
            let mut cells = Vec::new();
            let mut column = 0;
            for cell in row.cells() {
                while occupied
                    .get(column)
                    .is_some_and(|&through| through > row_index)
                {
                    column += 1;
                }
                let end_column = column.checked_add(cell.colspan())?;
                let end_row = row_index.checked_add(cell.rowspan())?;
                let section_end = if row_index < first_body {
                    first_body
                } else if row_index < body_end {
                    body_end
                } else {
                    row_count
                };
                let slots = occupied.get_mut(column..end_column)?;
                if end_row > section_end || slots.iter().any(|&through| through > row_index) {
                    return None;
                }
                let located = source.cell(cell, &separator, last_end, column)?;
                slots.fill(end_row);
                column = end_column;
                last_end = Some(located.raw.end);
                cells.push(located);
            }
            if cells.is_empty() || occupied.iter().any(|&through| through <= row_index) {
                return None;
            }
            rows.push(cells);
        }
        if !src.get(last_end?..source.body.end)?.trim().is_empty() {
            return None;
        }
        Some(Self {
            src,
            block,
            rows,
            separator,
            source,
            first_body,
            body_end,
        })
    }

    fn unescape(&self, source: &str) -> String {
        source.replace(&format!("\\{}", self.separator), &self.separator)
    }

    fn nested_blocks(&self, cell: &Cell<'a>) -> Option<Vec<NestedCellBlock<'a>>> {
        let TableCellContent::AsciiDoc(content) = cell.block.content() else {
            return None;
        };
        if content.title().is_some() {
            return None;
        }
        content
            .blocks()
            .iter()
            .map(|block| {
                let span = block.span();
                let cell_span = cell.block.span();
                let relative = span.byte_offset().checked_sub(cell_span.byte_offset())?;
                let inside = cell_span
                    .data()
                    .get(relative..relative + span.data().len())?;
                if !std::ptr::eq(span.data(), inside) {
                    return None;
                }
                let mut bytes = self.source.original_range(span)?;
                bytes.end = bytes.start + self.src[bytes.clone()].trim_end().len();
                (bytes.start < bytes.end
                    && bytes.start >= cell.raw.start
                    && bytes.end <= cell.raw.end)
                    .then_some(NestedCellBlock { block, bytes })
            })
            .collect()
    }

    fn nested_paragraphs(&self, cell: &Cell<'_>) -> Vec<NestedParagraph> {
        let TableCellContent::AsciiDoc(content) = cell.block.content() else {
            return Vec::new();
        };
        if content.is_inline() {
            return Vec::new();
        }
        let selector = BlockSelector::new();
        let cell_span = cell.block.span();
        content
            .blocks()
            .iter()
            .flat_map(|block| std::iter::once(block).chain(block.find_blocks(&selector)))
            .filter_map(|block| mapped_nested_paragraph(&self.source, cell_span, block))
            .collect()
    }

    fn nested_paragraph(&self, cell: &Cell<'_>, source_line: usize) -> Option<NestedParagraph> {
        let mut matches = self
            .nested_paragraphs(cell)
            .into_iter()
            .filter(|paragraph| paragraph.source_line == source_line);
        matches.next().filter(|_| matches.next().is_none())
    }

    fn plan(&self, row: usize, cell: usize, action: TableAction) -> Result<Plan<'_>, &'static str> {
        let selected = self
            .rows
            .get(row)
            .and_then(|row| row.get(cell))
            .ok_or("Choose a table cell first.")?;
        let mut plan = self.cell_plan(row, cell);
        match action {
            TableAction::MergeRight => {
                let right = self.rows[row]
                    .get(cell + 1)
                    .ok_or("There is no cell to the right in this row.")?;
                if selected.format() != right.format()
                    || selected.block.rowspan() != 1
                    || right.block.rowspan() != 1
                    || selected.column + selected.block.colspan() != right.column
                    || selected.html.is_none()
                    || right.html.is_none()
                    || selected.block.style() == ColumnStyle::Literal
                {
                    return Err("The two cells need compatible text formatting to be merged.");
                }
                let (_, style) = selected.spec();
                let colspan = selected.block.colspan() + right.block.colspan();
                let left_text = self.src[selected.raw.clone()].trim_end();
                let right_text = self.src[right.raw.clone()].trim_end();
                let joined = join(left_text, right_text.trim_start());
                let html = join(
                    selected.html.unwrap_or_default(),
                    right.html.unwrap_or_default(),
                );
                let gap = self.prefix_gap(selected);
                plan.replacements.push((
                    selected.prefix.start..right.raw.start + right_text.len(),
                    format!("{gap}{colspan}+{style}{}{joined}", self.separator),
                ));
                plan.rows[row][cell].colspan = colspan;
                plan.rows[row][cell].raw = joined.trim().to_owned().into();
                plan.rows[row][cell].html = Some(html.into());
                plan.rows[row].remove(cell + 1);
            }
            TableAction::MergeDown => self.merge_down(&mut plan, selected, row, cell)?,
            TableAction::Split => {
                let (factor, _) = selected.spec();
                let colspan = selected.block.colspan();
                let rowspan = selected.block.rowspan();
                if (colspan <= 1 && rowspan <= 1) || factor == 0 {
                    return Err("Choose a cell that spans more than one row or column.");
                }
                let end = selected.raw.start + self.src[selected.raw.clone()].trim_end().len();
                plan.replacements.push((
                    selected.prefix.start..selected.prefix.start + factor,
                    String::new(),
                ));
                plan.replacements
                    .push((end..end, format!(" {}", self.separator).repeat(colspan - 1)));
                plan.rows[row][cell].colspan = 1;
                plan.rows[row][cell].rowspan = 1;
                plan.rows[row].splice(cell + 1..cell + 1, (1..colspan).map(|_| Expected::blank()));
                for lower in row + 1..row + rowspan {
                    self.restore_lower_cells(&mut plan, lower, selected.column, colspan)?;
                }
            }
            TableAction::MoveRowUp | TableAction::MoveRowDown => {
                self.move_row_group(&mut plan, action == TableAction::MoveRowUp)?;
            }
            TableAction::InsertRowBefore | TableAction::InsertRowAfter => {
                self.insert_row(
                    &mut plan,
                    row + usize::from(action == TableAction::InsertRowAfter),
                )?;
            }
            TableAction::DuplicateRow | TableAction::DuplicateRowGroup => {
                self.duplicate_rows(&mut plan, row, action)?;
            }
            TableAction::DeleteRow => self.delete_row(&mut plan, row)?,
            TableAction::DeleteOnlyRow => {
                return Err("The selected row already has independent source.");
            }
            TableAction::MoveOnlyRowUp | TableAction::MoveOnlyRowDown => {
                return Err("The selected rows already have independent source.");
            }
            TableAction::MoveColumnLeft
            | TableAction::MoveColumnRight
            | TableAction::DuplicateColumn
            | TableAction::DuplicateColumnGroup
            | TableAction::InsertColumnBefore
            | TableAction::InsertColumnAfter
            | TableAction::DeleteColumn => {
                self.reshape_column(&mut plan, selected.column, action)?
            }
        }
        Ok(plan)
    }

    fn cell_plan(&self, row: usize, cell: usize) -> Plan<'_> {
        Plan {
            replacements: Vec::new(),
            rows: self
                .rows
                .iter()
                .map(|row| row.iter().map(Expected::original).collect())
                .collect(),
            focus_row: row,
            focus_cell: cell,
            body_end: self.body_end,
            column_order: None,
            require_text: false,
            nested_paragraph_text: None,
        }
    }

    fn reshape_column<'b>(
        &'b self,
        plan: &mut Plan<'b>,
        column: usize,
        action: TableAction,
    ) -> Result<(), &'static str> {
        let count = self.block.columns().len();
        let mut order: Vec<_> = (0..count).map(Some).collect();
        let boundaries = self.column_group_boundaries();
        let group = containing_group(&boundaries, column);
        match action {
            TableAction::MoveColumnLeft | TableAction::MoveColumnRight => {
                let left = action == TableAction::MoveColumnLeft;
                let (first, middle, last) = adjacent_groups(&boundaries, group, left)
                    .ok_or("There is no neighboring column group in that direction.")?;
                self.move_column_group(plan, (first, middle, last), left);
                order[first..last].rotate_left(middle - first);
            }
            TableAction::DuplicateColumn | TableAction::DuplicateColumnGroup => {
                let columns = boundaries[group]..boundaries[group + 1];
                if columns.len() == 1 && action == TableAction::DuplicateColumnGroup {
                    return Err("Choose a column connected to another column by a span.");
                }
                if columns.len() > 1 && action == TableAction::DuplicateColumn {
                    return Err("Duplicate the connected columns together to preserve the span.");
                }
                self.duplicate_column_group(plan, &columns)?;
                order.splice(columns.end..columns.end, columns.map(Some));
            }
            TableAction::InsertColumnBefore | TableAction::InsertColumnAfter => {
                let new_column =
                    boundaries[group + usize::from(action == TableAction::InsertColumnAfter)];
                for (index, row) in self.rows.iter().enumerate() {
                    let position = row.partition_point(|cell| cell.column < new_column);
                    let (at, inserted) = if let Some(after) = row.get(position) {
                        (
                            after.prefix.start,
                            format!("{}{} ", self.prefix_gap(after), self.separator),
                        )
                    } else {
                        (
                            self.cell_bytes(row.last().ok_or(UNMAPPED)?).end,
                            format!(" {}", self.separator),
                        )
                    };
                    plan.replacements.push((at..at, inserted));
                    plan.rows[index].insert(position, Expected::blank());
                    if index == plan.focus_row {
                        plan.focus_cell = position;
                    }
                }
                order.insert(new_column, None);
            }
            TableAction::DeleteColumn => {
                if count <= 1 {
                    return Err("The table must keep at least one column.");
                }
                if self.rows[plan.focus_row][plan.focus_cell].block.colspan() > 1 {
                    return Err("Choose an unmerged cell that identifies the column to delete.");
                }
                for (index, row) in self.rows.iter().enumerate() {
                    let Some((position, cell)) = row.iter().enumerate().find(|(_, cell)| {
                        (cell.column..cell.column + cell.block.colspan()).contains(&column)
                    }) else {
                        continue;
                    };
                    if cell.block.colspan() > 1 {
                        self.resize_span(
                            plan,
                            index,
                            position,
                            cell.block.colspan() - 1,
                            cell.block.rowspan(),
                        );
                        continue;
                    }
                    if row.len() == 1 {
                        return Err("This column contains every authored cell of a row.");
                    }
                    let range = self.cell_bytes(cell);
                    let line_start = self.src[..range.start].rfind('\n').map_or(0, |lf| lf + 1);
                    let line_end = self.src[range.end..]
                        .find('\n')
                        .map_or(range.end, |lf| range.end + lf + 1);
                    let whole_line = self.src[line_start..range.start].trim().is_empty()
                        && self.src[range.end..line_end].trim().is_empty();
                    let range = if whole_line {
                        line_start..line_end
                    } else {
                        range
                    };
                    plan.replacements.push((range, String::new()));
                    plan.rows[index].remove(position);
                    if index == plan.focus_row {
                        plan.focus_cell = position.min(row.len() - 2);
                    }
                }
                order.remove(column);
            }
            _ => return Err("Choose a column operation."),
        }
        let metadata = &self.src[self.source.metadata.clone()];
        let updated = crate::table_edit::reshape_column_metadata(metadata, count, &order)
            .ok_or("The authored column settings could not be moved or resized safely.")?;
        if updated != metadata {
            plan.replacements
                .push((self.source.metadata.clone(), updated));
        }
        plan.column_order = Some(order);
        Ok(())
    }

    fn move_column_group(
        &self,
        plan: &mut Plan<'_>,
        (first, middle, last): (usize, usize, usize),
        left: bool,
    ) {
        for (index, row) in self.rows.iter().enumerate() {
            // A row span from above can fill some or all of a group. Only
            // move the cells actually authored on this row.
            let first = row.partition_point(|cell| cell.column < first);
            let middle = row.partition_point(|cell| cell.column < middle);
            let last = row.partition_point(|cell| cell.column < last);
            if first == middle || middle == last {
                continue;
            }
            let a = self.cell_bytes(&row[first]).start..self.cell_bytes(&row[middle - 1]).end;
            let b = self.cell_bytes(&row[middle]).start..self.cell_bytes(&row[last - 1]).end;
            plan.replacements.extend([
                (
                    a.clone(),
                    format!("{}{}", self.prefix_gap(&row[first]), &self.src[b.clone()]),
                ),
                (
                    b,
                    format!("{}{}", self.prefix_gap(&row[middle]), &self.src[a]),
                ),
            ]);
            plan.rows[index][first..last].rotate_left(middle - first);
            if index == plan.focus_row {
                if left {
                    plan.focus_cell -= middle - first;
                } else {
                    plan.focus_cell += last - middle;
                }
            }
        }
    }

    fn duplicate_column_group<'b>(
        &'b self,
        plan: &mut Plan<'b>,
        columns: &Range<usize>,
    ) -> Result<(), &'static str> {
        for (index, row) in self.rows.iter().enumerate() {
            let first = row.partition_point(|cell| cell.column < columns.start);
            let end = row.partition_point(|cell| cell.column < columns.end);
            let cells = &row[first..end];
            let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
                // This span is already copied by the row where it starts.
                continue;
            };
            let raw = self.src.get(last.raw.clone()).ok_or(UNMAPPED)?;
            // Only ASCII separators are outside the authored cell content.
            let content = raw.trim_end_matches([' ', '\t', '\r', '\n']);
            let at = last.raw.start + content.len();
            let gap = &raw[content.len()..];
            let gap = if gap.is_empty() { " " } else { gap };
            let copied = self.src.get(first.prefix.start..at).ok_or(UNMAPPED)?;
            plan.replacements.push((at..at, format!("{gap}{copied}")));
            plan.rows[index].splice(end..end, cells.iter().map(Expected::original));
            if index == plan.focus_row {
                plan.focus_cell += cells.len();
            }
        }
        Ok(())
    }

    fn column_group_boundaries(&self) -> Vec<usize> {
        connected_boundaries(
            self.block.columns().len(),
            self.rows
                .iter()
                .flatten()
                .map(|cell| cell.column..cell.column + cell.block.colspan()),
        )
    }

    fn row_group_boundaries(&self) -> Vec<usize> {
        connected_boundaries(
            self.rows.len(),
            self.rows.iter().enumerate().flat_map(|(index, row)| {
                row.iter()
                    .map(move |cell| index..index + cell.block.rowspan())
            }),
        )
    }

    fn move_row_group(&self, plan: &mut Plan<'_>, above: bool) -> Result<(), &'static str> {
        let boundaries = self.row_group_boundaries();
        let group = containing_group(&boundaries, plan.focus_row);
        let (first, middle, last) = adjacent_groups(&boundaries, group, above)
            .filter(|&(first, _, last)| first >= self.first_body && last <= self.body_end)
            .ok_or("Only adjacent body rows can be moved.")?;
        // Prefer whole lines so the authored indentation and line endings
        // travel with their groups. Packed groups instead own cell ranges.
        let whole_lines = self
            .row_group_range(first, middle - 1)
            .zip(self.row_group_range(middle, last - 1))
            .filter(|(upper, lower)| {
                self.src
                    .get(upper.end..lower.start)
                    .is_some_and(|gap| gap.trim().is_empty())
            });
        let (upper, lower) = whole_lines
            .or_else(|| self.packed_row_group_ranges(first, middle, last, false))
            .ok_or("The row groups do not have separate source boundaries.")?;
        let a = self.src[upper.clone()].to_owned();
        let b = self.src[lower.clone()].to_owned();
        plan.replacements.extend([(upper, b), (lower, a)]);
        plan.rows[first..last].rotate_left(middle - first);
        if above {
            plan.focus_row -= middle - first;
        } else {
            plan.focus_row += last - middle;
        }
        Ok(())
    }

    fn insert_row(&self, plan: &mut Plan<'_>, row: usize) -> Result<(), &'static str> {
        if !(self.first_body..=self.body_end).contains(&row) {
            return Err("Insert a row in the body between the header and footer.");
        }
        let at = if row < self.rows.len() {
            self.row_range(row).map(|range| range.start)
        } else {
            self.row_range(row - 1).map(|range| range.end)
        }
        .ok_or("The neighboring row shares source lines with another row.")?;
        let mut columns = self.block.columns().len();
        for (start, cells) in self.rows.iter().enumerate().take(row) {
            for (index, cell) in cells.iter().enumerate() {
                let rowspan = cell.block.rowspan();
                if start + rowspan > row {
                    columns -= cell.block.colspan();
                    self.resize_span(plan, start, index, cell.block.colspan(), rowspan + 1);
                }
            }
        }
        if columns == 0 {
            return Err("Every column at this position belongs to a merged cell.");
        }
        let newline = if self.src[self.source.body.clone()].contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let blanks = vec![self.separator.as_str(); columns].join(" ");
        plan.replacements
            .push((at..at, format!("{blanks}{newline}")));
        plan.rows
            .insert(row, (0..columns).map(|_| Expected::blank()).collect());
        plan.body_end += 1;
        plan.focus_row = row;
        plan.focus_cell = 0;
        Ok(())
    }

    fn duplicate_rows<'b>(
        &'b self,
        plan: &mut Plan<'b>,
        row: usize,
        action: TableAction,
    ) -> Result<(), &'static str> {
        let boundaries = self.row_group_boundaries();
        let group = containing_group(&boundaries, row);
        let rows = boundaries[group]..boundaries[group + 1];
        if rows.start < self.first_body || rows.end > self.body_end {
            return Err("Choose a body row to duplicate.");
        }
        if rows.len() > 1 && action == TableAction::DuplicateRow {
            return Err("This row shares a merged cell with another row.");
        }
        if rows.len() == 1 && action == TableAction::DuplicateRowGroup {
            return Err("Choose a row in a vertically joined body group.");
        }
        let (at, copied) = match self.row_group_range(rows.start, rows.end - 1) {
            Some(range) => (range.end, self.src[range].to_owned()),
            None => self
                .copy_packed_rows(&rows)
                .ok_or("The selected rows have no separate source boundary.")?,
        };
        plan.replacements.push((at..at, copied));
        let copies = self.rows[rows.clone()]
            .iter()
            .map(|cells| cells.iter().map(Expected::original).collect());
        plan.rows.splice(rows.end..rows.end, copies);
        plan.body_end += rows.len();
        plan.focus_row += rows.len();
        Ok(())
    }

    fn copy_packed_rows(&self, rows: &Range<usize>) -> Option<(usize, String)> {
        // Only the neighboring edge row is needed to prove the shared seam.
        let (owned, gap) = if let Some((selected, next)) =
            self.packed_row_group_ranges(rows.start, rows.end, rows.end + 1, true)
        {
            let gap = selected.end..next.start;
            (selected, gap)
        } else {
            let (before, selected) = self.packed_row_group_ranges(
                rows.start.checked_sub(1)?,
                rows.start,
                rows.end,
                true,
            )?;
            let gap = before.end..selected.start;
            (selected, gap)
        };
        let at = owned.end;
        Some((at, format!("{}{}", &self.src[gap], &self.src[owned])))
    }

    fn delete_row(&self, plan: &mut Plan<'_>, row: usize) -> Result<(), &'static str> {
        if !(self.first_body..self.body_end).contains(&row) || self.body_end - self.first_body <= 1
        {
            return Err("The table must keep at least one body row.");
        }
        let range = self
            .row_range(row)
            .ok_or("The row shares source lines with another row.")?;
        for (start, cells) in self.rows.iter().enumerate().take(row) {
            for (index, cell) in cells.iter().enumerate() {
                let rowspan = cell.block.rowspan();
                if start + rowspan > row {
                    self.resize_span(plan, start, index, cell.block.colspan(), rowspan - 1);
                }
            }
        }
        let selected = plan.rows.remove(row);
        let mut carried = 0;
        for (cell, mut expected) in self.rows[row].iter().zip(selected) {
            if expected.rowspan <= 1 {
                continue;
            }
            // The merged cell remains part of the next row after its anchor
            // row is deleted. Preserve its bytes and lower only the span count.
            expected.rowspan -= 1;
            let next = &self.rows[row + 1];
            let position = next.partition_point(|other| other.column < cell.column);
            let bytes = (cell.prefix.start + cell.spec().0)..self.cell_bytes(cell).end;
            let moved = format!(
                "{}{}",
                span_prefix(expected.colspan, expected.rowspan),
                &self.src[bytes]
            );
            let (at, moved) = if let Some(after) = next.get(position) {
                (
                    after.prefix.start,
                    format!("{}{moved} ", self.prefix_gap(after)),
                )
            } else {
                (
                    self.cell_bytes(next.last().ok_or(UNMAPPED)?).end,
                    format!(" {moved}"),
                )
            };
            plan.replacements.push((at..at, moved));
            plan.rows[row].insert(position + carried, expected);
            carried += 1;
        }
        plan.replacements.push((range, String::new()));
        plan.body_end -= 1;
        plan.focus_row = row.min(plan.body_end - 1);
        plan.focus_cell = 0;
        Ok(())
    }

    fn resize_span(
        &self,
        plan: &mut Plan<'_>,
        row: usize,
        index: usize,
        colspan: usize,
        rowspan: usize,
    ) {
        let cell = &self.rows[row][index];
        let start = cell.prefix.start;
        plan.replacements
            .push((start..start + cell.spec().0, span_prefix(colspan, rowspan)));
        plan.rows[row][index].colspan = colspan;
        plan.rows[row][index].rowspan = rowspan;
    }

    fn cell_bytes(&self, cell: &Cell<'_>) -> Range<usize> {
        cell.prefix.start..cell.raw.start + self.src[cell.raw.clone()].trim_end().len()
    }

    fn cells(&self, row: usize, cell: usize) -> Option<&Cell<'_>> {
        self.rows.get(row)?.get(cell)
    }

    fn prefix_gap(&self, cell: &Cell<'_>) -> &'static str {
        if self.src[..cell.prefix.start].ends_with(char::is_whitespace) {
            ""
        } else {
            " "
        }
    }

    fn rectangle(&self, range: TableRange) -> Option<TableRectangle> {
        let (ar, ai) = range.anchor;
        let (er, ei) = range.end;
        let anchor = self.cells(ar, ai)?;
        let end = self.cells(er, ei)?;
        let rows = ar.min(er)..(ar + anchor.block.rowspan()).max(er + end.block.rowspan());
        let columns = anchor.column.min(end.column)
            ..(anchor.column + anchor.block.colspan()).max(end.column + end.block.colspan());
        let mut cells = Vec::new();
        for (row, entries) in self.rows.iter().enumerate().take(rows.end) {
            for (index, cell) in entries.iter().enumerate() {
                if row + cell.block.rowspan() > rows.start
                    && cell.column < columns.end
                    && cell.column + cell.block.colspan() > columns.start
                {
                    cells.push((row, index));
                }
            }
        }
        Some(TableRectangle {
            rows,
            columns,
            cells,
        })
    }

    fn closed_rectangle(&self, range: TableRange) -> Result<TableRectangle, &'static str> {
        let rectangle = self.rectangle(range).ok_or(UNMAPPED)?;
        if rectangle
            .cells
            .iter()
            .any(|&(row, index)| !rectangle.contains_cell(row, &self.rows[row][index]))
        {
            return Err("Include the whole of each existing merged cell.");
        }
        Ok(rectangle)
    }

    fn merge_range(&self, range: TableRange) -> Result<Plan<'_>, &'static str> {
        let rectangle = self.closed_rectangle(range)?;
        if rectangle.cells.len() < 2 {
            return Err("Select two or more cells to merge.");
        }
        if rectangle.rows.len() > 1
            && (rectangle.rows.start < self.first_body || rectangle.rows.end > self.body_end)
        {
            return Err("Select body cells to merge across rows.");
        }
        let (top, first) = rectangle.cells[0];
        let anchor = &self.rows[top][first];
        let mut plan = self.cell_plan(top, first);
        let mut raw = String::new();
        let mut html = String::new();
        let colspan = rectangle.columns.len();
        let rowspan = rectangle.rows.len();
        let (_, format) = anchor.spec();
        for selected in rectangle.cells.chunk_by(|left, right| left.0 == right.0) {
            let (row, start) = selected[0];
            let end = selected.last().ok_or(UNMAPPED)?.1;
            let entries = &self.rows[row];
            for &(_, index) in selected {
                let cell = &entries[index];
                let cell_html = cell
                    .html
                    .ok_or("Choose cells with compatible text formatting.")?;
                if cell.format() != anchor.format() || cell.block.style() == ColumnStyle::Literal {
                    return Err("Choose cells with compatible text formatting.");
                }
                let text = &self.src[cell.raw.clone()];
                let part = if row == top && index == first {
                    text.trim_end()
                } else {
                    text.trim()
                };
                append_cell_part(&mut raw, part);
                append_cell_part(&mut html, cell_html);
            }
            if row != top && selected.len() == entries.len() {
                return Err("Keep a separate cell in each lower row to preserve its source.");
            }
            let bytes = entries[start].prefix.start..self.cell_bytes(&entries[end]).end;
            if row == top {
                plan.replacements.push((bytes, String::new()));
                plan.rows[row].drain(start + 1..=end);
            } else {
                plan.replacements.push((bytes, String::new()));
                plan.rows[row].drain(start..=end);
            }
        }
        plan.replacements.first_mut().ok_or(UNMAPPED)?.1 = format!(
            "{}{}{format}{}{raw}",
            self.prefix_gap(anchor),
            span_prefix(colspan, rowspan),
            self.separator
        );
        let merged = &mut plan.rows[top][first];
        merged.colspan = colspan;
        merged.rowspan = rowspan;
        merged.raw = raw.trim().to_owned().into();
        merged.html = Some(html.into());
        Ok(plan)
    }

    fn clear_range(&self, range: TableRange) -> Result<Plan<'_>, &'static str> {
        let rectangle = self.closed_rectangle(range)?;
        let &(row, cell) = rectangle.cells.first().ok_or(UNMAPPED)?;
        let mut plan = self.cell_plan(row, cell);
        plan.require_text = true;
        for &(row, index) in &rectangle.cells {
            let cell = &self.rows[row][index];
            if !editable_cell_text(cell) {
                return Err(
                    "Some selected cells contain blocks that need to be removed individually.",
                );
            }
            let raw = &self.src[cell.raw.clone()];
            let end = cell.raw.start + raw.trim_end().len();
            let start = end - raw.trim().len();
            if start != end {
                plan.replacements.push((start..end, String::new()));
            }
            plan.rows[row][index].raw = "".into();
            plan.rows[row][index].html = None;
        }
        Ok(plan)
    }

    fn clipboard_size(&self) -> Result<(usize, usize), &'static str> {
        if self.rows.iter().flatten().any(|cell| {
            cell.block.colspan() != 1 || cell.block.rowspan() != 1 || cell.html.is_none()
        }) {
            return Err("Paste a rectangle of unmerged text cells.");
        }
        Ok((self.rows.len(), self.block.columns().len()))
    }

    fn paste_range(
        &self,
        row: usize,
        cell: usize,
        selection: Option<TableRange>,
        incoming: &LocatedTable<'_>,
    ) -> Result<Plan<'_>, &'static str> {
        let (height, width) = incoming.clipboard_size()?;
        let unmerged = |cell: &Cell<'_>| cell.block.colspan() == 1 && cell.block.rowspan() == 1;
        let (row, column) = if let Some(selection) = selection {
            let rectangle = self.closed_rectangle(selection)?;
            if rectangle.rows.len() != height || rectangle.columns.len() != width {
                return Err("The clipboard table needs to match the size of the selected cells.");
            }
            (rectangle.rows.start, rectangle.columns.start)
        } else {
            (row, self.cells(row, cell).ok_or(UNMAPPED)?.column)
        };
        let cell = self
            .rows
            .get(row)
            .and_then(|cells| cells.iter().position(|cell| cell.column == column))
            .ok_or(UNMAPPED)?;
        let mut plan = self.cell_plan(row, cell);
        plan.require_text = true;
        let escape = format!("\\{}", self.separator);
        for (row_offset, values) in incoming.rows.iter().enumerate() {
            let row = row + row_offset;
            let cells = self
                .rows
                .get(row)
                .ok_or("The clipboard table does not fit here.")?;
            for (column_offset, value) in values.iter().enumerate() {
                let column = column + column_offset;
                let index = cells
                    .iter()
                    .position(|cell| cell.column == column)
                    .ok_or("The clipboard table needs a matching area of unmerged cells.")?;
                let target = &cells[index];
                if !unmerged(target) || !editable_cell_text(target) {
                    return Err(
                        "The clipboard table needs a matching area of unmerged text cells.",
                    );
                }
                let raw = &self.src[target.raw.clone()];
                let end = target.raw.start + raw.trim_end().len();
                let start = end - raw.trim().len();
                let written = incoming.unescape(incoming.src[value.raw.clone()].trim());
                let mut replacement = written.replace(&self.separator, &escape);
                if crate::line_ends::is_crlf(self.src) {
                    replacement = replacement.replace('\n', "\r\n");
                }
                if target.raw.is_empty() && !replacement.is_empty() {
                    replacement.push(' ');
                }
                plan.rows[row][index].raw = replacement.trim().to_owned().into();
                plan.rows[row][index].html = value.html.map(|html| html.to_owned().into());
                plan.replacements.push((start..end, replacement));
            }
        }
        Ok(plan)
    }

    fn merge_down(
        &self,
        plan: &mut Plan<'_>,
        selected: &Cell<'_>,
        row: usize,
        cell: usize,
    ) -> Result<(), &'static str> {
        if !(self.first_body..self.body_end).contains(&row) {
            return Err("Vertical merges are limited to body rows.");
        }
        let lower_row = row + selected.block.rowspan();
        let lower_cells = self
            .rows
            .get(lower_row)
            .filter(|_| lower_row < self.body_end)
            .ok_or("There is no body row directly below this cell.")?;
        let (target_cell, below) = lower_cells
            .iter()
            .enumerate()
            .find(|(_, candidate)| {
                candidate.column == selected.column
                    && candidate.block.colspan() == selected.block.colspan()
            })
            .ok_or("Choose cells that cover the same columns.")?;
        if lower_cells.len() == 1
            || selected.format() != below.format()
            || selected.block.style() == ColumnStyle::Literal
            || selected.html.is_none()
            || below.html.is_none()
        {
            return Err(
                "The lower row needs another cell and the two cells need compatible text formatting.",
            );
        }
        let rowspan = selected.block.rowspan() + below.block.rowspan();
        let colspan = selected.block.colspan();
        let span = if colspan > 1 {
            format!("{colspan}.{rowspan}")
        } else {
            format!(".{rowspan}")
        };
        let (_, format) = selected.spec();
        let upper_text = self.src[selected.raw.clone()].trim_end();
        let lower_text = self.src[below.raw.clone()].trim_end();
        let joined = join(upper_text, lower_text.trim_start());
        plan.replacements.push((
            selected.prefix.start..selected.raw.start + upper_text.len(),
            format!(
                "{}{span}+{format}{}{joined}",
                self.prefix_gap(selected),
                self.separator
            ),
        ));
        plan.replacements.push((
            below.prefix.start..below.raw.start + lower_text.len(),
            String::new(),
        ));
        plan.rows[row][cell].rowspan = rowspan;
        plan.rows[row][cell].raw = joined.trim().to_owned().into();
        plan.rows[row][cell].html = Some(
            join(
                selected.html.unwrap_or_default(),
                below.html.unwrap_or_default(),
            )
            .into(),
        );
        plan.rows[lower_row].remove(target_cell);
        Ok(())
    }

    fn restore_lower_cells(
        &self,
        plan: &mut Plan<'_>,
        row: usize,
        column: usize,
        width: usize,
    ) -> Result<(), &'static str> {
        let siblings = self
            .rows
            .get(row)
            .ok_or("This span has no writable row below it.")?;
        let before = siblings
            .iter()
            .position(|cell| cell.column > column)
            .unwrap_or(siblings.len());
        let count = width;
        let inserted = format!(" {}", self.separator).repeat(count);
        if let Some(after) = siblings.get(before) {
            let at = after.prefix.start;
            plan.replacements.push((
                at..at,
                format!("{}{} ", self.prefix_gap(after), inserted.trim_start()),
            ));
        } else {
            let last = siblings
                .last()
                .ok_or("The lower row has no writable cells.")?;
            let at = last.raw.start + self.src[last.raw.clone()].trim_end().len();
            plan.replacements.push((at..at, inserted));
        }
        plan.rows[row].splice(before..before, (0..count).map(|_| Expected::blank()));
        Ok(())
    }

    fn row_range(&self, index: usize) -> Option<Range<usize>> {
        self.row_group_range(index, index)
    }

    fn row_group_range(&self, first: usize, last: usize) -> Option<Range<usize>> {
        let first = self.rows.get(first)?.first()?.prefix.start;
        let start = self.src[..first].rfind('\n').map_or(0, |lf| lf + 1);
        if !self.src[start..first].trim().is_empty() {
            return None;
        }
        let last = self.rows.get(last)?.last()?;
        let content_end = last.raw.start + self.src[last.raw.clone()].trim_end().len();
        let end = content_end + self.src[content_end..].find('\n')? + 1;
        (end <= last.raw.end || self.src[last.raw.end..end].trim().is_empty()).then_some(start..end)
    }

    fn packed_row_group_ranges(
        &self,
        first: usize,
        middle: usize,
        last: usize,
        include_touching: bool,
    ) -> Option<(Range<usize>, Range<usize>)> {
        let group = |first: usize, last: usize| {
            let first = self.rows.get(first)?.first()?.prefix.start;
            let last = self.rows.get(last)?.last()?;
            // The publisher retains nonbreaking spaces in cells. Move those
            // bytes with their cell even when the canvas trims them.
            let content = self.src[last.raw.clone()].trim_end_matches([' ', '\t', '\r', '\n']);
            Some(first..last.raw.start + content.len())
        };
        let upper = group(first, middle - 1)?;
        let lower = group(middle, last - 1)?;
        let gap = self.src.get(upper.end..lower.start)?;
        let padding =
            |character| matches!(character, ' ' | '\t') && !self.separator.contains(character);
        let boundary = |character| matches!(character, '\r' | '\n') || padding(character);
        let one_line = !self.src.get(upper.start..lower.end)?.contains(['\r', '\n']);
        if gap.is_empty() {
            // Copies can reuse adjacent unstyled cell markers in place.
            // A style prefix would need a space to stay separate from text.
            return (one_line
                && include_touching
                && self
                    .rows
                    .get(first..last)?
                    .iter()
                    .flatten()
                    .all(|cell| cell.spec.is_empty()))
            .then_some((upper, lower));
        }
        // A span specifier moved into a line needs an ASCII space or tab
        // before it. Leave this gap in place when swapping the two ranges.
        (one_line
            && gap.chars().all(padding)
            && self.src[..upper.start]
                .chars()
                .next_back()
                .is_none_or(boundary)
            && self.src[lower.end..].chars().next().is_none_or(boundary))
        .then_some((upper, lower))
    }
}

struct NestedParagraph {
    bytes: Range<usize>,
    source_line: usize,
    wrapper_line: usize,
    kind: QuotedCellText,
}

fn mapped_nested_paragraph(
    source: &TableSource<'_>,
    cell_span: Span<'_>,
    block: &Block<'_>,
) -> Option<NestedParagraph> {
    let Block::Simple(paragraph) = block else {
        return None;
    };
    if paragraph.style() != SimpleBlockStyle::Paragraph {
        return None;
    }
    let span = paragraph.content().original();
    let relative = span.byte_offset().checked_sub(cell_span.byte_offset())?;
    let inside = cell_span
        .data()
        .get(relative..relative + span.data().len())?;
    if !std::ptr::eq(span.data(), inside) {
        return None;
    }
    let mut bytes = source.original_range(span)?;
    let raw = &source.src[bytes.clone()];
    bytes.end = bytes.start + raw.trim_end().len();
    bytes.start = bytes.end - raw.trim().len();
    let line = |parsed: usize| {
        source
            .source_line
            .checked_add(parsed.checked_sub(source.parsed_line)?)
    };
    Some(NestedParagraph {
        bytes,
        source_line: line(span.line())?,
        wrapper_line: line(paragraph.span().line())?,
        kind: QuotedCellText::Paragraph,
    })
}

struct NestedCellBlock<'a> {
    block: &'a Block<'a>,
    bytes: Range<usize>,
}

impl NestedCellBlock<'_> {
    fn deletion_lines(&self, source: &TableSource<'_>) -> Option<LineRange> {
        let span = self.block.span();
        if !matches!(self.block, Block::Table(_) | Block::Media(_))
            || span.col() != 1
            || !source.src[..self.bytes.start].ends_with('\n')
            || !source.src[self.bytes.end..]
                .split('\n')
                .next()?
                .trim()
                .is_empty()
        {
            return None;
        }
        let start = source.source_line + span.line().checked_sub(source.parsed_line)?;
        Some(LineRange {
            start,
            end: start
                + source.src[self.bytes.clone()]
                    .lines()
                    .count()
                    .checked_sub(1)?,
        })
    }

    fn label(&self) -> String {
        let summary = self
            .block
            .title_source()
            .map(|title| title.data())
            .or_else(|| {
                let Block::Simple(paragraph) = self.block else {
                    return None;
                };
                paragraph.content().original().data().lines().next()
            });
        if let Some(summary) = summary.filter(|summary| !summary.trim().is_empty()) {
            let mut chars = summary.trim().chars();
            let short: String = chars.by_ref().take(60).collect();
            return if chars.next().is_some() {
                format!("{short}…")
            } else {
                short
            };
        }
        let context = self.block.resolved_context();
        let mut chars = context.chars();
        chars
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(chars)
            .collect()
    }

    fn callouts(&self) -> bool {
        matches!(self.block, Block::List(list) if list.type_() == ListType::Callout)
    }
}

struct TableSource<'a> {
    src: &'a str,
    lines: Vec<(usize, &'a str)>,
    parsed_line: usize,
    source_line: usize,
    body: Range<usize>,
    metadata: Range<usize>,
}

impl<'a> TableSource<'a> {
    fn new(src: &'a str, lines: LineRange, parsed_line: usize) -> Option<Self> {
        let source_line = lines.start;
        let source_lines = src.split_inclusive('\n').scan(0, |offset, line| {
            let start = *offset;
            *offset += line.len();
            Some((start, line))
        });
        let line_count = lines.line_count();
        let lines: Vec<_> = source_lines
            .skip(lines.start - 1)
            .take(line_count)
            .collect();
        let (close, closing_line) = *lines.last()?;
        let closing_line = closing_line.trim_end();
        if !matches!(
            closing_line.as_bytes(),
            [b'|' | b'!' | b',' | b':', b'=', b'=', b'=', ..]
        ) || !closing_line[1..].bytes().all(|b| b == b'=')
        {
            return None;
        }
        let (open, opener) = *lines[..lines.len() - 1]
            .iter()
            .find(|(_, line)| line.trim_end() == closing_line)?;
        let metadata = lines.first()?.0..open;
        Some(Self {
            src,
            lines,
            parsed_line,
            source_line,
            body: open + opener.len()..close,
            metadata,
        })
    }

    fn cell(
        &self,
        block: &'a TableCell<'a>,
        separator: &str,
        last_end: Option<usize>,
        column: usize,
    ) -> Option<Cell<'a>> {
        let cell = self.cell_with_spec(block, separator, last_end, column)?;
        (!cell.spec.contains('*')).then_some(cell)
    }

    fn cell_with_spec(
        &self,
        block: &'a TableCell<'a>,
        separator: &str,
        last_end: Option<usize>,
        column: usize,
    ) -> Option<Cell<'a>> {
        let raw = self.original_range(block.span())?;
        let separator_start = raw.start.checked_sub(separator.len())?;
        if separator_start < self.body.start
            || raw.end > self.body.end
            || self.src.get(separator_start..raw.start)? != separator
        {
            return None;
        }
        let prefix_start = match last_end {
            Some(end) => end,
            None => {
                separator_start
                    - self.src[self.body.start..separator_start]
                        .trim_start()
                        .len()
            }
        };
        let spec = self.src.get(prefix_start..separator_start)?;
        if spec.contains(char::is_whitespace)
            || spec.contains(separator)
            || (last_end.is_none() && !self.src[self.body.start..prefix_start].trim().is_empty())
        {
            return None;
        }
        Some(Cell {
            block,
            column,
            source_line: self.source_line + block.span().line().checked_sub(self.parsed_line)?,
            prefix: prefix_start..separator_start,
            spec,
            raw,
            html: match block.content() {
                TableCellContent::Simple(content) => Some(content.rendered_html().trim()),
                TableCellContent::AsciiDoc(_) => None,
            },
        })
    }

    fn original_range(&self, span: Span<'_>) -> Option<Range<usize>> {
        let line_index = span.line().checked_sub(self.parsed_line)?;
        let (start, line) = *self.lines.get(line_index)?;
        let col = span.col().checked_sub(1)?;
        let byte_col = line
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(line.len()))
            .nth(col)?;
        let start = start + byte_col;
        let raw = span.data();
        let end = match raw.rsplit_once('\n') {
            Some((before, last)) => {
                self.lines
                    .get(line_index + 1 + before.bytes().filter(|&b| b == b'\n').count())?
                    .0
                    + last.len()
            }
            None => start + raw.len(),
        };
        let original = self.src.get(start..end)?;
        (original == raw || original.replace("\r\n", "\n") == raw).then_some(start..end)
    }
}

struct Cell<'a> {
    block: &'a TableCell<'a>,
    column: usize,
    source_line: usize,
    prefix: Range<usize>,
    spec: &'a str,
    raw: Range<usize>,
    html: Option<&'a str>,
}

impl Cell<'_> {
    fn spec(&self) -> (usize, &str) {
        self.spec
            .split_once('+')
            .map_or((0, self.spec), |(factor, style)| (factor.len() + 1, style))
    }

    fn format(&self) -> CellFormat {
        CellFormat(
            self.block.style(),
            self.block.h_align(),
            self.block.v_align(),
        )
    }

    fn authored_format(&self, style_editable: bool) -> Option<CellFormatting> {
        let (_, format) = self.spec();
        let read = |input: &mut &str, choices: &[(&str, &str)]| {
            if let Some((name, remaining)) = choices
                .iter()
                .find_map(|&(name, marker)| input.strip_prefix(marker).map(|rest| (name, rest)))
            {
                *input = remaining;
                name.to_owned()
            } else {
                String::new()
            }
        };
        let mut unparsed = format;
        let horizontal = read(&mut unparsed, HORIZONTAL);
        let vertical = read(&mut unparsed, VERTICAL);
        let style = read(&mut unparsed, STYLES);
        unparsed.is_empty().then_some(CellFormatting {
            horizontal,
            vertical,
            style,
            style_editable,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CellFormat(ColumnStyle, HorizontalAlignment, VerticalAlignment);

struct Expected<'a> {
    format: Option<CellFormat>,
    colspan: usize,
    rowspan: usize,
    raw: Cow<'a, str>,
    html: Option<Cow<'a, str>>,
}

impl<'a> Expected<'a> {
    fn original(cell: &'a Cell<'_>) -> Self {
        Self {
            format: Some(cell.format()),
            colspan: cell.block.colspan(),
            rowspan: cell.block.rowspan(),
            raw: cell.block.span().data().trim().into(),
            html: cell.html.map(Into::into),
        }
    }

    fn blank() -> Self {
        Self {
            format: None,
            colspan: 1,
            rowspan: 1,
            raw: "".into(),
            html: Some("".into()),
        }
    }

    fn matches(&self, cell: &Cell<'_>) -> bool {
        self.colspan == cell.block.colspan()
            && self.rowspan == cell.block.rowspan()
            && self.format.is_none_or(|format| format == cell.format())
            && same_line_endings(&self.raw, cell.block.span().data().trim())
            && self
                .html
                .as_deref()
                .is_none_or(|html| Some(html) == cell.html)
    }
}

struct Plan<'a> {
    replacements: Vec<(Range<usize>, String)>,
    rows: Vec<Vec<Expected<'a>>>,
    focus_row: usize,
    focus_cell: usize,
    body_end: usize,
    column_order: Option<Vec<Option<usize>>>,
    require_text: bool,
    nested_paragraph_text: Option<Vec<String>>,
}

fn span_prefix(colspan: usize, rowspan: usize) -> String {
    match (colspan, rowspan) {
        (1, 1) => String::new(),
        (1, rows) => format!(".{rows}+"),
        (columns, 1) => format!("{columns}+"),
        (columns, rows) => format!("{columns}.{rows}+"),
    }
}

impl Plan<'_> {
    fn apply(&mut self, src: &str) -> String {
        let mut updated = src.to_owned();
        self.replacements.sort_by_key(|(range, _)| range.start);
        for (range, value) in self.replacements.drain(..).rev() {
            updated.replace_range(range, &value);
        }
        updated
    }

    fn matches(&self, check: &LocatedTable<'_>) -> bool {
        if let Some(expected) = &self.nested_paragraph_text {
            let Some(selected) = check.cells(self.focus_row, self.focus_cell) else {
                return false;
            };
            let actual = check.nested_paragraphs(selected);
            if expected.len() != actual.len()
                || !expected.iter().zip(actual).all(|(expected, paragraph)| {
                    same_line_endings(expected, &check.unescape(&check.src[paragraph.bytes]))
                })
            {
                return false;
            }
        }
        self.rows.len() == check.rows.len()
            && self.rows.iter().zip(&check.rows).all(|(expected, row)| {
                expected.len() == row.len()
                    && expected
                        .iter()
                        .zip(row)
                        .all(|(cell, check)| cell.matches(check))
            })
    }
}

fn join(left: &str, right: &str) -> String {
    let mut text = left.to_owned();
    append_cell_part(&mut text, right);
    text
}

fn append_cell_part(text: &mut String, part: &str) {
    if !text.trim().is_empty() && !part.trim().is_empty() {
        text.push(' ');
    }
    text.push_str(part);
}

fn same_line_endings(left: &str, right: &str) -> bool {
    left == right || left.lines().eq(right.lines())
}

/// A merged cell connects the rows or columns it spans. The resulting
/// group boundaries permit moving parts of the grid without splitting cells.
fn connected_boundaries(count: usize, spans: impl Iterator<Item = Range<usize>>) -> Vec<usize> {
    let mut boundaries = vec![true; count + 1];
    for span in spans {
        boundaries[span.start + 1..span.end].fill(false);
    }
    boundaries
        .into_iter()
        .enumerate()
        .filter_map(|(index, boundary)| boundary.then_some(index))
        .collect()
}

fn containing_group(boundaries: &[usize], index: usize) -> usize {
    boundaries.partition_point(|&boundary| boundary <= index) - 1
}

fn adjacent_groups(
    boundaries: &[usize],
    group: usize,
    before: bool,
) -> Option<(usize, usize, usize)> {
    let first = group.checked_sub(usize::from(before))?;
    let [start, middle, end] = boundaries.get(first..first + 3)? else {
        return None;
    };
    Some((*start, *middle, *end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_vertically_by_logical_column_and_can_split_back_to_an_empty_cell() {
        let source = "[%header,cols=\"3*\"]\r\n|===\r\n| Name | Qty | Note\r\n| North | one | A\r\n| South | two | B\r\n|===\r\n";
        let (merged, row, cell) = edit(source, 1, 1, 0, TableAction::MergeDown).unwrap();
        assert_eq!((row, cell), (1, 0));
        assert!(
            merged.contains(".2+| North South | one | A\r\n | two | B\r\n"),
            "{merged}"
        );
        let html = asciidoc_html5::convert_with(&merged, &preview_options());
        assert!(
            html.contains("rowspan=\"2\"><p class=\"tableblock\">North South"),
            "{html}"
        );
        let (split, _, _) = edit(&merged, 1, 1, 0, TableAction::Split).unwrap();
        assert!(
            split.contains("| North South | one | A\r\n | | two | B\r\n"),
            "{split}"
        );
        assert!(!available(source, 1, 0, 0, TableAction::MergeDown));
    }

    #[test]
    fn splits_an_authored_rectangle_and_keeps_other_cells() {
        let source = "[cols=\"4*\"]\n|===\n| left 2.2+^m| center | right\n| left2 | right2\n|===\n";
        let (split, _, _) = edit(source, 1, 0, 1, TableAction::Split).unwrap();
        assert_eq!(
            split,
            "[cols=\"4*\"]\n|===\n| left ^m| center | | right\n| left2 | | | right2\n|===\n"
        );
    }

    #[test]
    fn changes_individual_alignments_and_styles_without_rewriting_the_cell_or_span() {
        let source = "[%header,cols=\"3*\"]\n|===\n| A | B | C\n2+^| *styled* | ordinary\n|===\n";
        let mut settings = read_cell_format(source, 1, 1, 0).unwrap();
        assert_eq!(settings.horizontal, "center");
        assert!(settings.style_editable);
        settings.horizontal = "right".into();
        settings.vertical = "middle".into();
        settings.style = "monospace".into();
        let (updated, _, _) = apply_cell_format(source, 1, 1, 0, &settings).unwrap();
        assert_eq!(updated, source.replace("2+^|", "2+>.^m|"));
        assert_eq!(read_cell_format(&updated, 1, 1, 0), Some(settings));
        let html = asciidoc_html5::convert_with(&updated, &preview_options());
        assert!(html.contains("halign-right valign-middle\" colspan=\"2\"><p class=\"tableblock\"><code><strong>styled</strong></code>"), "{html}");
        assert!(!read_cell_format(source, 1, 0, 0).unwrap().style_editable);
    }

    #[test]
    fn source_projection_and_text_update_leave_adjacent_cells_and_style_bytes_intact() {
        let source = "[cols=\"3*\"]\r\n|===\r\n2+>m| *Data* \\| Literals | untouched\r\n|===\r\n";
        let projections = cell_projections(source, 1);
        assert_eq!(
            (
                projections[0].row,
                projections[0].cell,
                projections[0].source_line,
                projections[0].wrapper,
                projections[0].source.as_str()
            ),
            (0, 0, 3, Some("code"), "*Data* | Literals")
        );
        assert_eq!(
            replace_cell_text(source, 1, 0, 0, "*Revised* | Literals").unwrap(),
            source.replace("*Data*", "*Revised*")
        );
        assert_eq!(
            replace_cell_text(source, 1, 0, 1, "different").unwrap(),
            source.replace("untouched", "different")
        );
    }

    #[test]
    fn edits_exact_csv_fields_preserving_padding_quotes_roles_and_crlf() {
        let source = "Before.\r\n\r\n.Components\r\n[cols=2*,separator=;,options=header,role=reference]\r\n,====\r\nPart;Condition\r\n*Bolt*;  \" Replace; often \"  \r\nWasher;\"Keep \"\"spare\"\" available\"\r\n,====\r\n\r\nAfter.\r\n";
        let projections = cell_projections(source, 3);
        assert_eq!(projections.len(), 6);
        assert_eq!(projections[3].source, "Replace; often");
        assert_eq!(projections[5].source, "Keep \"spare\" available");
        assert_eq!(projections[3].source_line, 7);
        assert_eq!(
            replace_cell_text(source, 3, 1, 1, "Use \"protective\" cover; check fit").unwrap(),
            source.replace("Replace; often", "Use \"\"protective\"\" cover; check fit")
        );
        assert_eq!(
            replace_cell_text(source, 3, 1, 0, "*Bolt; large*").unwrap(),
            source.replace("*Bolt*", "\"*Bolt; large*\"")
        );
    }

    #[test]
    fn edits_tsv_and_dsv_cells_in_place_with_their_own_escape_rules() {
        let tsv =
            "[format=tsv,cols=3*]\n|===\nA\t\tA note\nB\t\" originally quoted \"\tB note\n|===\n";
        assert_eq!(
            replace_cell_text(tsv, 1, 0, 1, "new value").unwrap(),
            tsv.replace("A\t\t", "A\tnew value\t")
        );
        let dsv = "[separator=;]\r\n:===\r\nA; escaped\\; field \r\nB; stable text\r\n:===\r\n";
        assert_eq!(
            replace_cell_text(dsv, 1, 0, 1, "new; literal value").unwrap(),
            dsv.replace("escaped\\; field", "new\\; literal value")
        );
        assert!(replace_cell_text(dsv, 1, 0, 0, "would escape the next delimiter\\").is_err());
    }

    #[test]
    fn edits_multicharacter_delimited_fields_without_shifting_adjacent_bytes() {
        let csv = "[separator=::,cols=2*]\r\n,===\r\nC::  \" Before:: with \"\"quote\"\" \"  \r\nD::stable\r\n,===\r\n";
        assert_eq!(
            replace_cell_text(csv, 1, 0, 1, "After:: with \"quote\"").unwrap(),
            csv.replace("Before", "After")
        );
        let dsv = "[separator=::,cols=2*]\n:===\nC:: before\\:: first \nD::stable\n:===\n";
        assert_eq!(
            replace_cell_text(dsv, 1, 0, 1, "after:: first").unwrap(),
            dsv.replace("before", "after")
        );
        let tsv = "[format=tsv,separator=§§,cols=2*]\n|===\nC§§ Départ \nD§§stable\n|===\n";
        assert_eq!(
            replace_cell_text(tsv, 1, 0, 1, "Inspect §§ update").unwrap(),
            tsv.replace("Départ", "\"Inspect §§ update\"")
        );
    }

    #[test]
    fn protects_delimited_rows_with_different_published_cell_boundaries() {
        let dsv = "[separator=::,cols=2*]\n:===\nA::first\nB::second\n:===\n";
        // The published converter carries an escaped terminal separator into
        // the next row. Editing the final record has no such continuation.
        let valid = replace_cell_text(dsv, 1, 1, 1, "tail::").unwrap();
        assert_eq!(valid, dsv.replace("second", "tail\\::"));
        assert!(replace_cell_text(dsv, 1, 0, 1, "tail::").is_err());
        let continuing = dsv.replace("first", "tail\\::");
        assert!(cell_projections(&continuing, 1).is_empty());
        assert!(!can_convert_data_table(&continuing, 1));
        assert!(convert_data_table(&continuing, 1).is_err());
        assert!(convert_data_table(&valid, 1).is_ok());

        let tsv = "[format=tsv,cols=2*]\n|===\nA\t\nB\tvalid\n|===\n";
        assert!(cell_projections(tsv, 1).is_empty());
        assert!(replace_cell_text(tsv, 1, 0, 0, "Change").is_err());
        assert!(!can_convert_data_table(tsv, 1));
        assert!(convert_data_table(tsv, 1).is_err());

        let separator_escape = "[format=csv,separator=\\t::,cols=2*]\n|===\nA\t::B\nC\t::D\n|===\n";
        assert!(cell_projections(separator_escape, 1).is_empty());
        assert!(!can_convert_data_table(separator_escape, 1));
    }

    #[test]
    fn keeps_conversion_for_multiline_csv_with_proven_publishing_boundaries() {
        let source = "[format=csv,cols=2*,separator=::]\r\n|===\r\nPart::Condition\r\nBolt::\"Check the threads\r\nbefore use\"\r\n|===\r\n";
        assert!(can_convert_data_table(source, 1));
        let converted = convert_data_table(source, 1).unwrap();
        assert_eq!(
            converted,
            "[cols=2*]\r\n|===\r\n| Part | Condition\r\n| Bolt | Check the threads\r\nbefore use\r\n|===\r\n"
        );
    }

    #[test]
    fn edits_quoted_csv_and_tsv_cells_with_mixed_physical_line_endings() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t")] {
            let source = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=header]\r\n|===\r\nPart{separator}Condition{separator}Action\r\nBolt{separator}\"Read the \"\"instructions\"\"\r\nthen check fit\nand note the part number\"{separator}Keep packaging\r\nWasher{separator}Store{separator}Inspect\r\n|===\r\n"
            );
            let projections = cell_projections(&source, 1);
            assert_eq!(projections.len(), 9);
            assert_eq!(
                projections[4].source,
                "Read the \"instructions\"\nthen check fit\nand note the part number"
            );
            assert_eq!(projections[4].source_line, 4);
            assert_eq!(projections[5].source_line, 6);
            assert_eq!(
                replace_cell_text(
                    &source,
                    1,
                    1,
                    1,
                    "Read the \"instructions\"\nthen inspect fit\nand note the part number"
                )
                .unwrap(),
                source.replace("then check fit", "then inspect fit")
            );
            assert_eq!(
                replace_cell_text(&source, 1, 1, 2, "Retain packaging").unwrap(),
                source.replace("Keep packaging", "Retain packaging")
            );
            assert!(replace_cell_text(&source, 1, 1, 1, "Discard the physical breaks").is_err());
        }
    }

    #[test]
    fn inserts_rendered_hard_breaks_in_quoted_cells_without_rewriting_neighbors() {
        let source = "[format=csv,cols=3*,separator=::,options=header]\r\n|===\r\nPart::Condition::Action\r\nBolt::\"Check the \"\"threads\"\" carefully\"::Retain packaging\r\nWasher::\"*Store in carton\nand check fit afterwards*\"::Inspect\n|===\r\n";
        let bolt = "Check the \"threads\" carefully";
        let first =
            insert_data_cell_break(source, 1, 1, 1, bolt, "Check the \"threads\"".len()).unwrap();
        assert_eq!(
            first,
            source.replace(
                "\"\"threads\"\" carefully",
                "\"\"threads\"\" +\r\ncarefully"
            )
        );
        let washer = "*Store in carton\nand check fit afterwards*";
        let next = insert_data_cell_break(
            &first,
            1,
            2,
            1,
            washer,
            "*Store in carton\nand check fit ".len(),
        )
        .unwrap();
        assert_eq!(
            next,
            first.replace("check fit afterwards", "check fit +\nafterwards")
        );
        let html = asciidoc_html5::convert_with(
            &crate::line_ends::to_lf(next.clone()),
            &preview_options(),
        );
        assert!(
            html.contains("Check the \"threads\"<br>\ncarefully"),
            "{html}"
        );
        assert!(
            html.contains("<strong>Store in carton\nand check fit<br>\nafterwards</strong>"),
            "{html}"
        );
        assert!(insert_data_cell_break(&next, 1, 1, 2, "Retain packaging", 6).is_err());
        assert!(insert_data_cell_break(source, 1, 1, 1, bolt, 0).is_err());
    }

    #[test]
    fn inserts_an_adjacent_hard_break_in_a_quoted_custom_tsv_field() {
        let visible = "*Inspect threads +\nfrom inside*";
        let src = "[cols=\"1,3,2\",format=tsv,separator=::,options=header]\r\n|===\r\nPart::Condition::Action\r\nBolt::\"*Inspect threads +\r\nfrom inside*\"::Retain fasteners\r\nWasher::Check thread::Inspect surface\r\n|===\r\n";
        let expected = src.replace("Inspect threads +\r\n", "Inspect threads +\r\n +\r\n");
        for caret in ["*Inspect threads".len(), "*Inspect threads +\n".len()] {
            assert_eq!(
                insert_data_cell_break(src, 1, 1, 1, visible, caret).unwrap(),
                expected
            );
        }
        let soft = src.replace("Inspect threads +\r\n", "Inspect threads\r\n");
        assert!(
            insert_data_cell_break(
                &soft,
                1,
                1,
                1,
                "*Inspect threads\nfrom inside*",
                "*Inspect threads\n".len()
            )
            .is_err()
        );
    }

    #[test]
    fn adds_a_native_dsv_inline_break_only_when_the_token_is_portable() {
        let src = "[cols=\"1,3,2\",format=dsv,separator=::,options=header]\r\n|===\r\nPart::Condition::Action\r\nBolt::Inspect threads before use::Retain fasteners\r\nWasher::Check \\:: thread::Inspect surface\r\n|===\r\n";
        let after = insert_data_cell_break(
            src,
            1,
            1,
            1,
            "Inspect threads before use",
            "Inspect threads".len(),
        )
        .unwrap();
        assert_eq!(
            after,
            src.replace(
                "Inspect threads before use",
                "Inspect threadspass:[<br>]before use"
            )
        );
        let colon = src.replace("separator=::,", "").replace("::", ":");
        assert_eq!(
            insert_data_cell_break(
                &colon,
                1,
                1,
                1,
                "Inspect threads before use",
                "Inspect threads".len()
            )
            .unwrap(),
            colon.replace(
                "Inspect threads before use",
                "Inspect threads+++<br>+++before use"
            )
        );
        let continued = src.replace("Check \\:: thread", "Check \\::\r\nthread");
        assert!(
            insert_data_cell_break(&continued, 1, 2, 1, "Check ::\nthread", "Check ::".len())
                .is_err()
        );
        let continued_colon = colon.replace("Check \\: thread", "Check \\:\r\nthread");
        assert!(
            insert_data_cell_break(
                &continued_colon,
                1,
                2,
                1,
                "Check :\nthread",
                "Check :".len()
            )
            .is_err()
        );
        let unavailable = src.replace("::", "br");
        assert!(
            insert_data_cell_break(
                &unavailable,
                1,
                1,
                1,
                "Inspect threads before use",
                "Inspect threads".len()
            )
            .is_err()
        );
    }

    #[test]
    fn removes_one_quoted_data_break_without_touching_other_breaks_or_fields() {
        let csv = "[format=csv,cols=3*,separator=::,options=\"header,footer\"]\r\n|===\r\nPart::Action::Record\r\nBolt::\"Inspect the \"\"threads\"\" +\r\ncarefully before use +\nthen check stock\"::Retain all fasteners\r\nTotals::Parts counted::Complete\r\n|===\r\n";
        let visible = "Inspect the \"threads\" +\ncarefully before use +\nthen check stock";
        let break_at = visible.find(" +\n").unwrap();
        assert_eq!(
            remove_data_cell_break(csv, 1, 1, 1, visible, break_at..break_at + 3).unwrap(),
            (
                csv.replace(
                    "\"\"threads\"\" +\r\ncarefully",
                    "\"\"threads\"\" carefully"
                ),
                true
            )
        );

        let tsv = "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tAction\tRecord\r\nBolt\t\"*Inspect threads +\r\n  carefully before use*\"\tRetain all fasteners\r\n|===\r\n";
        let visible = "*Inspect threads +\n  carefully before use*";
        let break_at = visible.find(" +\n").unwrap();
        assert_eq!(
            remove_data_cell_break(tsv, 1, 1, 1, visible, break_at..break_at + 3).unwrap(),
            (
                tsv.replace("threads +\r\n  carefully", "threads carefully"),
                true
            )
        );
    }

    #[test]
    fn preserves_literal_plus_and_checks_header_roles_when_removing_a_data_break() {
        let body = "A,\"Check voltage + +\nthen inspect\"\n\nB,Second\n";
        let implicit = format!("[format=csv,cols=2*]\n|===\n{body}|===\n");
        let explicit = implicit.replace("cols=2*", "cols=2*,options=noheader");
        let visible = "Check voltage + +\nthen inspect";
        let index = visible.find(" +\n").unwrap();
        assert!(remove_data_cell_break(&implicit, 1, 0, 1, visible, index..index + 3).is_err());
        assert_eq!(
            remove_data_cell_break(&explicit, 1, 0, 1, visible, index..index + 3)
                .unwrap()
                .0,
            explicit.replace("voltage + +\nthen", "voltage + then")
        );
    }

    #[test]
    fn inserts_a_native_data_row_at_a_proven_record_boundary() {
        let csv = "[format=csv,cols=2*,separator=::,options=\"header,footer\"]\r\n|===\r\nPart::Action\r\nBolt::\"Check the threads\r\nbefore use\"\r\nWasher::\"Keep \"\"spare\"\" available\"\r\nTotals::Every part\r\n|===\r\n";
        let (inserted, row, cell) = edit(csv, 1, 1, 1, TableAction::InsertRowAfter).unwrap();
        assert_eq!((row, cell), (2, 0));
        assert_eq!(inserted, csv.replace("Washer::", "\"\"::\"\"\r\nWasher::"));
        assert_eq!(
            replace_cell_text(&inserted, 1, 2, 1, "Measure the slot").unwrap(),
            inserted.replace("\"\"::\"\"\r\n", "\"\"::\"Measure the slot\"\r\n")
        );
        assert!(!available(csv, 1, 0, 0, TableAction::InsertRowBefore));
        assert!(available(csv, 1, 0, 0, TableAction::InsertRowAfter));
        assert!(available(csv, 1, 3, 0, TableAction::InsertRowBefore));
        assert!(!available(csv, 1, 3, 0, TableAction::InsertRowAfter));
        assert!(append_row_after_final_cell(csv, 1, 3, 1).is_none());
    }

    #[test]
    fn appends_blank_native_data_rows_with_portable_empty_fields() {
        for (format, separator, blank) in [("tsv", "\t", "\"\"\t\"\""), ("dsv", "::", "::")] {
            let source = format!(
                "[format={format},cols=2*,separator=\"{separator}\",options=header]\n|===\nA{separator}B\nC{separator}D\n|===\n"
            );
            let (appended, row, cell) = append_row_after_final_cell(&source, 1, 1, 1).unwrap();
            assert_eq!((row, cell), (2, 0));
            assert_eq!(appended, source.replace("D\n", &format!("D\n{blank}\n")));
            let fields = cell_projections(&appended, 1);
            assert_eq!(
                fields
                    .iter()
                    .filter(|field| field.row == 2 && field.source.is_empty())
                    .count(),
                2
            );
            assert!(append_row_after_final_cell(&source, 1, 1, 0).is_none());
        }

        for (attrs, row) in [
            ("cols=1", "Only cell"),
            ("cols=2*,separator=\" : \"", "One : Two"),
        ] {
            let source = format!("[format=dsv,{attrs}]\n|===\n{row}\n|===\n");
            assert!(!cell_projections(&source, 1).is_empty());
            assert!(!available(&source, 1, 0, 0, TableAction::InsertRowAfter));
            assert!(edit(&source, 1, 0, 0, TableAction::InsertRowAfter).is_err());
        }
        let terminal = "[format=dsv,cols=2*,separator=::]\n|===\nA::first\nB::supplies\\::\n|===\n";
        assert!(available(terminal, 1, 1, 1, TableAction::InsertRowBefore));
        assert!(!available(terminal, 1, 1, 1, TableAction::InsertRowAfter));
        assert!(append_row_after_final_cell(terminal, 1, 1, 1).is_none());
    }

    #[test]
    fn deletes_first_middle_and_last_native_data_records_without_rewriting_survivors() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let first = if format == "dsv" {
                "Stock\\; ready"
            } else {
                "\"Keep the \"\"spare\"\"\r\nin its bag\""
            };
            let records = [
                format!("Bolt{separator}{first}\r\n"),
                format!("Washer{separator}Measure\r\n"),
                format!("Pin{separator}Inspect\r\n"),
            ];
            let source = format!(
                "[format={format},cols=2*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Action\r\n{}\r\n{}{}Totals{separator}All parts\r\n|===\r\n",
                records[0], records[1], records[2]
            );
            for (relative, record) in records.iter().enumerate() {
                let row = relative + 1;
                assert!(available(&source, 1, row, 1, TableAction::DeleteRow));
                let (edited, selected, column) =
                    edit(&source, 1, row, 1, TableAction::DeleteRow).unwrap();
                assert_eq!(edited, source.replace(record, ""));
                assert_eq!((selected, column), (row.min(2), 1));
            }
            assert!(!available(&source, 1, 0, 0, TableAction::DeleteRow));
            assert!(!available(&source, 1, 4, 0, TableAction::DeleteRow));
        }
        let single_column = "[format=dsv,cols=1]\n|===\nKeep this\nDelete this\n|===\n";
        assert_eq!(
            edit(single_column, 1, 1, 0, TableAction::DeleteRow)
                .unwrap()
                .0,
            single_column.replace("Delete this\n", "")
        );
    }

    #[test]
    fn removes_a_sole_data_body_record_when_the_table_keeps_its_structural_rows() {
        for (options, prefix, suffix) in [
            ("header,footer", "Part,Action\n", "Totals,Recorded\n"),
            ("header", "Part,Action\n", ""),
            ("footer", "", "Totals,Recorded\n"),
        ] {
            let source = format!(
                "[format=csv,cols=2*,options=\"{options}\"]\n|===\n{prefix}A,Inspect\n{suffix}|===\n"
            );
            let body = usize::from(!prefix.is_empty());
            assert_eq!(
                edit(&source, 1, body, 1, TableAction::DeleteRow).unwrap().0,
                source.replace("A,Inspect\n", "")
            );
        }
        let implicit = "[format=csv,cols=2*]\n|===\nPart,Action\n\nA,Inspect\n|===\n";
        assert_eq!(
            edit(implicit, 1, 1, 1, TableAction::DeleteRow).unwrap().0,
            implicit.replace("A,Inspect\n", "")
        );
        let only = "[format=csv,cols=2*]\n|===\nA,Inspect\n|===\n";
        assert!(!available(only, 1, 0, 0, TableAction::DeleteRow));
    }

    #[test]
    fn does_not_delete_a_data_record_when_the_publisher_would_regroup_header_roles() {
        let source = "[format=csv,cols=2*]\n|===\nA,First\nB,Second\n\nC,Third\n|===\n";
        assert!(!available(source, 1, 0, 0, TableAction::DeleteRow));
        assert!(!available(source, 1, 1, 0, TableAction::DeleteRow));
        assert!(available(source, 1, 2, 0, TableAction::DeleteRow));
        let explicit = source.replace("cols=2*", "cols=2*,options=noheader");
        assert_eq!(
            edit(&explicit, 1, 0, 0, TableAction::DeleteRow).unwrap().0,
            explicit.replace("A,First\n", "")
        );
        let ambiguous = "[format=csv,cols=2*]\n|===\nA,bare\" quote\n\nB,Second\nC,Third\n|===\n";
        assert!(!cell_projections(ambiguous, 1).is_empty());
        assert!(!available(ambiguous, 1, 2, 0, TableAction::DeleteRow));
    }

    #[test]
    fn moves_complete_native_records_in_both_directions_at_a_fixed_gap() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let first_detail = if format == "dsv" {
                "Inspect\\; keep dry"
            } else {
                "\"Inspect the \"\"threads\"\"\nbefore use\""
            };
            let first = format!("Bolt{separator}{first_detail}\r\n");
            let second = format!("Washer{separator}Check fit\n");
            let source = format!(
                "[format={format},cols=2*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Condition\r\n{first}\r\n{second}Pin{separator}Measure\r\nTotals{separator}Parts counted\r\n|===\r\n"
            );
            let expected = source.replace(
                &format!("{first}\r\n{second}"),
                &format!("{second}\r\n{first}"),
            );
            assert_eq!(
                edit(&source, 1, 1, 1, TableAction::MoveRowDown).unwrap(),
                (expected.clone(), 2, 1)
            );
            assert_eq!(
                edit(&source, 1, 2, 1, TableAction::MoveRowUp).unwrap(),
                (expected.clone(), 1, 1)
            );
            assert_eq!(
                edit(&expected, 1, 2, 0, TableAction::MoveRowUp).unwrap(),
                (source.clone(), 1, 0)
            );
            assert_eq!(
                edit(&expected, 1, 1, 0, TableAction::MoveRowDown).unwrap(),
                (source.clone(), 2, 0)
            );
            assert!(!available(&source, 1, 0, 0, TableAction::MoveRowDown));
            assert!(!available(&source, 1, 1, 0, TableAction::MoveRowUp));
            assert!(!available(&source, 1, 3, 0, TableAction::MoveRowDown));
            assert!(!available(&source, 1, 4, 0, TableAction::MoveRowUp));
        }
    }

    #[test]
    fn protects_implicit_headers_and_terminal_dsv_escapes_when_moving_records() {
        let csv = "[format=csv,cols=2*]\n|===\nA,\"Check\nstock\"\n\nB,Second\nC,Third\n|===\n";
        assert!(!available(csv, 1, 1, 0, TableAction::MoveRowUp));
        assert!(!available(csv, 1, 0, 0, TableAction::MoveRowDown));
        assert!(available(csv, 1, 1, 0, TableAction::MoveRowDown));

        let dsv =
            "[format=dsv,cols=2*,separator=::]\n|===\nA::First\nB::Second\nC::Retain\\::\n|===\n";
        assert!(!available(dsv, 1, 2, 0, TableAction::MoveRowUp));
        assert!(!available(dsv, 1, 1, 0, TableAction::MoveRowDown));
        assert!(available(dsv, 1, 1, 0, TableAction::MoveRowUp));
    }

    #[test]
    fn inserts_and_deletes_native_data_columns_using_exact_surviving_fields() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let detail = if format == "dsv" {
                " Inspect\\; later "
            } else {
                "  \"Inspect the \"\"threads\"\"\r\nbefore use\"  "
            };
            let blank = if format == "dsv" { "" } else { "\"\"" };
            let records = [
                ["Part", "Instruction", "Record"],
                ["Bolt", detail, "  Signed "],
                ["Washer", "Measure", "Bound"],
                ["Totals", "Parts counted", "Complete"],
            ];
            let document = |widths: &str, rows: Vec<Vec<&str>>| {
                let grouped = rows
                    .iter()
                    .map(|row| row.join(separator))
                    .collect::<Vec<_>>()
                    .join("\r\n");
                format!(
                    ".Parts\r\n[cols=\"{widths}\",format={format},separator=\"{separator}\",role=reference,options=\"header,footer\"]\r\n|===\r\n{grouped}\r\n|===\r\n\r\nAfter.\r\n"
                )
            };
            let source = document(
                "1m,3,2e",
                records.iter().map(|record| record.to_vec()).collect(),
            );
            let inserted = document(
                "1m,1,3,2e",
                records
                    .iter()
                    .map(|[a, b, c]| vec![*a, blank, *b, *c])
                    .collect(),
            );
            assert_eq!(
                edit(&source, 1, 1, 1, TableAction::InsertColumnBefore).unwrap(),
                (inserted, 1, 1)
            );

            let appended = document(
                "1m,3,2e,1",
                records
                    .iter()
                    .map(|[a, b, c]| vec![*a, *b, *c, blank])
                    .collect(),
            );
            assert_eq!(
                edit(&source, 1, 1, 2, TableAction::InsertColumnAfter).unwrap(),
                (appended.clone(), 1, 3)
            );

            let deleted = document(
                "1m,2e,1",
                records
                    .iter()
                    .map(|[a, _, c]| vec![*a, *c, blank])
                    .collect(),
            );
            assert_eq!(
                edit(&appended, 1, 1, 1, TableAction::DeleteColumn).unwrap(),
                (deleted, 1, 1)
            );

            let first_deleted = document(
                "3,2e",
                records.iter().map(|[_, b, c]| vec![*b, *c]).collect(),
            );
            assert_eq!(
                edit(&source, 1, 1, 0, TableAction::DeleteColumn).unwrap(),
                (first_deleted, 1, 0)
            );
            let last_deleted = document(
                "1m,3",
                records.iter().map(|[a, b, _]| vec![*a, *b]).collect(),
            );
            assert_eq!(
                edit(&source, 1, 1, 2, TableAction::DeleteColumn).unwrap(),
                (last_deleted, 1, 1)
            );
        }
    }

    #[test]
    fn checks_published_record_boundaries_when_reshaping_data_columns() {
        let csv = "[format=csv,cols=2*]\n|===\nA,\nB,Ready\n|===\n";
        assert!(!available(csv, 1, 0, 0, TableAction::DeleteColumn));
        assert!(available(csv, 1, 0, 0, TableAction::InsertColumnAfter));
        assert!(available(csv, 1, 0, 1, TableAction::DeleteColumn));
        let dsv = "[format=dsv,cols=2*,separator=\" : \"]\n|===\nA : First\nB : Second\n|===\n";
        assert!(available(dsv, 1, 0, 1, TableAction::InsertColumnBefore));
        assert!(!available(dsv, 1, 0, 1, TableAction::InsertColumnAfter));
        let escaped = "[format=dsv,cols=3*,separator=::]\n|===\nA::Retain\\::::Remove\nB::Keep::Stable\n|===\n";
        assert!(available(escaped, 1, 0, 1, TableAction::DeleteColumn));
        assert!(!available(escaped, 1, 0, 2, TableAction::DeleteColumn));
        let implicit = "[format=csv]\n|===\nA,First,Keep\nB,Second,Retain\n|===\n";
        assert_eq!(
            edit(implicit, 1, 0, 1, TableAction::DeleteColumn).unwrap(),
            ("[format=csv]\n|===\nA,Keep\nB,Retain\n|===\n".into(), 0, 1)
        );
    }

    #[test]
    fn moves_native_data_columns_with_their_exact_fields_and_formats() {
        for (format, separator) in [("csv", "::"), ("tsv", "§§"), ("dsv", ";")] {
            let detail = if format == "dsv" {
                " Inspect\\; later "
            } else {
                "  \"Inspect the \"\"threads\"\"\r\nbefore use\"  "
            };
            let records = [
                ["Part", "Instruction", "Record"],
                ["Bolt", detail, "  Signed "],
                ["Washer", "Measure", "Bound"],
                ["Totals", "Parts counted", "Complete"],
            ];
            let document = |widths: &str, rows: Vec<Vec<&str>>| {
                let grouped = rows
                    .iter()
                    .map(|row| row.join(separator))
                    .collect::<Vec<_>>()
                    .join("\r\n");
                format!(
                    ".Parts\r\n[cols=\"{widths}\",format={format},separator=\"{separator}\",role=reference,options=\"header,footer\"]\r\n|===\r\n{grouped}\r\n|===\r\n\r\nAfter.\r\n"
                )
            };
            let source = document(
                "1m,^3e,2",
                records.iter().map(|record| record.to_vec()).collect(),
            );
            let moved = document(
                "^3e,1m,2",
                records.iter().map(|[a, b, c]| vec![*b, *a, *c]).collect(),
            );
            assert_eq!(
                edit(&source, 1, 1, 1, TableAction::MoveColumnLeft).unwrap(),
                (moved.clone(), 1, 0)
            );
            assert_eq!(
                edit(&source, 1, 1, 0, TableAction::MoveColumnRight).unwrap(),
                (moved.clone(), 1, 1)
            );
            assert_eq!(
                edit(&moved, 1, 1, 0, TableAction::MoveColumnRight).unwrap(),
                (source.clone(), 1, 1)
            );
            assert!(!available(&source, 1, 1, 0, TableAction::MoveColumnLeft));
            assert!(!available(&source, 1, 1, 2, TableAction::MoveColumnRight));
        }
        let equal = "[format=csv,cols=2*]\n|===\nA,B\nC,D\n|===\n";
        assert_eq!(
            edit(equal, 1, 0, 1, TableAction::MoveColumnLeft).unwrap().0,
            equal.replace("A,B\nC,D", "B,A\nD,C")
        );
    }

    #[test]
    fn moves_native_fields_only_to_publisher_compatible_positions() {
        let escaped = "[format=dsv,cols=3*,separator=::]\n|===\nA::Retain\\::::Keep\nB::Measure::Stable\n|===\n";
        assert!(available(escaped, 1, 0, 1, TableAction::MoveColumnLeft));
        assert!(!available(escaped, 1, 0, 1, TableAction::MoveColumnRight));
        let last = "[format=dsv,cols=2*,separator=::]\n|===\nA::First\nB::Retain\\::\n|===\n";
        assert_eq!(
            edit(last, 1, 1, 1, TableAction::MoveColumnLeft).unwrap().0,
            last.replace("A::First\nB::Retain\\::", "First::A\nRetain\\::::B")
        );

        let bare = "[format=tsv,cols=2*]\n|===\n\tReady\nB\tC\n|===\n";
        assert!(!available(bare, 1, 0, 1, TableAction::MoveColumnLeft));
        let quoted = bare.replace("\tReady", "\"\"\tReady");
        let swapped = quoted.replace("\"\"\tReady\nB\tC", "Ready\t\"\"\nC\tB");
        assert_eq!(
            edit(&quoted, 1, 0, 1, TableAction::MoveColumnLeft)
                .unwrap()
                .0,
            swapped
        );
    }

    #[test]
    fn protects_malformed_or_incomplete_data_tables_from_direct_source_edits() {
        let malformed =
            "[cols=\"1,1l\"]\n,===\nA,B\nC,\"padded literal plus + \non another line\"\n,===\n";
        assert!(cell_projections(malformed, 1).is_empty());
        assert!(replace_cell_text(malformed, 1, 0, 0, "replacement").is_err());
        assert!(!available(malformed, 1, 0, 0, TableAction::InsertRowBefore));

        let incomplete = "[cols=2*]\n,===\nA,B\nC,D,E\n,===\n";
        assert_eq!(cell_projections(incomplete, 1).len(), 2);
        assert!(replace_cell_text(incomplete, 1, 1, 0, "replacement").is_err());
        assert!(!available(
            incomplete,
            1,
            0,
            0,
            TableAction::InsertRowBefore
        ));

        let source = ",===\nA,B\nC,D\n,===\n";
        assert!(replace_cell_text(source, 1, 0, 0, "two\nlines").is_err());
    }

    #[test]
    fn keeps_quoted_multiline_padding_when_it_does_not_change_table_rendering() {
        for (format, separator) in [("csv", ","), ("tsv", "\t")] {
            let source = format!(
                "[format={format},cols=3*,options=header]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBolt{separator}\"Read first  \t\r\nthen return\"{separator}Inspect\r\nWasher{separator}Keep{separator}Pack\r\n|===\r\n"
            );
            let projections = cell_projections(&source, 1);
            let note = projections
                .iter()
                .find(|projection| (projection.row, projection.cell) == (1, 1))
                .unwrap();
            assert_eq!(note.source, "Read first  \t\nthen return");
            assert_eq!(
                replace_cell_text(&source, 1, 1, 1, "Read first  \t\nverify tag"),
                Ok(source.replace("then return", "verify tag"))
            );

            let hard_break = source.replace("Read first", "Read first +");
            assert_eq!(cell_projections(&hard_break, 1).len(), 9);
            assert_eq!(
                replace_cell_text(&hard_break, 1, 1, 1, "Read first +  \t\nverify tag"),
                Ok(hard_break.replace("then return", "verify tag"))
            );
            let shown = "Read first +  \t\nthen return";
            assert_eq!(
                remove_data_cell_break(
                    &hard_break,
                    1,
                    1,
                    1,
                    shown,
                    "Read first".len().."Read first +  \t\n".len()
                ),
                Ok((hard_break.replace(" +  \t\r\n", " "), true))
            );

            let literal = hard_break.replace("cols=3*", "cols=\"1,1l,1\"");
            assert!(cell_projections(&literal, 1).is_empty());
            assert!(replace_cell_text(&literal, 1, 1, 1, "Read first +  \t\nverify tag").is_err());
        }
    }

    #[test]
    fn inserts_and_edits_ragged_data_rows_at_complete_record_boundaries() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let source = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nA{separator}B{separator}C\r\nOne{separator}Two\r\nThree{separator}Four{separator}Five{separator}Six\r\nX{separator}Y{separator}Z\r\n|===\r\n"
            );
            let empty = if format == "dsv" { "" } else { "\"\"" };
            let blank = [empty; 3].join(separator);
            assert_eq!(cell_projections(&source, 1).len(), 12);
            assert!(available(&source, 1, 1, 2, TableAction::InsertRowAfter));
            assert!(available(&source, 1, 2, 0, TableAction::InsertRowBefore));
            assert!(available(&source, 1, 1, 1, TableAction::DeleteRow));
            let (before, row, cell) = edit(&source, 1, 1, 2, TableAction::InsertRowBefore).unwrap();
            assert_eq!((row, cell), (1, 0));
            assert_eq!(before, source.replace("One", &format!("{blank}\r\nOne")));
            let edited = replace_cell_text(&before, 1, row, cell, "Before").unwrap();
            let field = if format == "dsv" {
                "Before"
            } else {
                "\"Before\""
            };
            assert_eq!(
                edited,
                before.replace(&blank, &[field, empty, empty].join(separator))
            );
            let (after, row, cell) = edit(&source, 1, 2, 0, TableAction::InsertRowAfter).unwrap();
            assert_eq!((row, cell), (3, 0));
            assert_eq!(after, source.replace("\r\nX", &format!("\r\n{blank}\r\nX")));
            let no_footer = source.replace(",footer", "");
            let (appended, row, cell) = append_row_after_final_cell(&no_footer, 1, 3, 2).unwrap();
            assert_eq!((row, cell), (4, 0));
            assert_eq!(
                appended,
                no_footer.replace("Z\r\n", &format!("Z\r\n{blank}\r\n"))
            );
        }
    }

    #[test]
    fn inserts_inside_a_shared_data_record_without_changing_any_field_bytes() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let (left, right, newline) = if format == "dsv" {
                ("Value  ", "  Continue", "\r\n")
            } else {
                ("\"\"  ", "  \"Keep +\n\"\"quoted\"\" here\"", "\n")
            };
            let prefix = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBracket{separator}Fit\r\n"
            );
            let suffix = format!(
                "{separator}No change{separator}Pack\r\nEnd{separator}Complete{separator}Review\r\n|===\r\n\r\nNext.\r\n"
            );
            let source = format!("{prefix}{left}{separator}{right}{suffix}");
            let empty = if format == "dsv" { "" } else { "\"\"" };
            let blank = [empty; 3].join(separator);
            let expected = format!("{prefix}{left}{newline}{blank}{newline}{right}{suffix}");
            assert_eq!(
                edit(&source, 1, 1, 2, TableAction::InsertRowAfter).unwrap(),
                (expected.clone(), 2, 0)
            );
            assert_eq!(
                edit(&source, 1, 2, 0, TableAction::InsertRowBefore).unwrap(),
                (expected.clone(), 2, 0)
            );
            let field = if format == "dsv" {
                "Spacer"
            } else {
                "\"Spacer\""
            };
            assert_eq!(
                replace_cell_text(&expected, 1, 2, 0, "Spacer").unwrap(),
                expected.replace(&blank, &[field, empty, empty].join(separator))
            );
        }
    }

    #[test]
    fn protects_empty_or_escaped_fragments_at_shared_data_boundaries() {
        for (format, shared) in [
            ("csv", "::Washer::No change::Pack"),
            ("dsv", "Check twice\\::::Washer::No change::Pack"),
        ] {
            let source = format!(
                "[format={format},cols=3*,separator=::,options=header]\n|===\nPart::Notes::Action\nBracket::Inspect\n{shared}\n|===\n"
            );
            assert_eq!(cell_projections(&source, 1).len(), 9);
            assert!(available(&source, 1, 1, 0, TableAction::InsertRowBefore));
            assert!(!available(&source, 1, 1, 0, TableAction::InsertRowAfter));
            assert!(!available(&source, 1, 2, 0, TableAction::InsertRowBefore));
        }
    }

    #[test]
    fn edits_data_cell_breaks_without_regrouping_reflowed_records() {
        let visible = "Check voltage pin polarity";
        let start = "Check voltage".len();
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", "::")] {
            let quoted = format != "dsv";
            let raw = if quoted {
                format!("\"{visible}\"")
            } else {
                visible.to_owned()
            };
            let table = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBolt{separator}Keep seat\r\n{raw}{separator}Washer{separator}Keep a spare{separator}Inspect surface\r\nEnd{separator}Complete{separator}Review\r\n|===\r\n"
            );
            let updated = insert_data_cell_break(&table, 1, 1, 2, visible, start).unwrap();
            if quoted {
                assert_eq!(updated, table.replace("voltage pin", "voltage +\r\npin"));
                assert_eq!(
                    remove_data_cell_break(
                        &updated,
                        1,
                        1,
                        2,
                        "Check voltage +\npin polarity",
                        start..start + 3,
                    )
                    .unwrap(),
                    (table, true)
                );
            } else {
                assert_eq!(
                    updated,
                    table.replace("voltage pin", "voltagepass:[<br>]pin")
                );
            }
        }
    }

    #[test]
    fn removes_native_dsv_breaks_without_changing_shared_records_or_escapes() {
        let start = "Inspect threads".len();
        for (separator, marker) in [(":", DSV_TRIPLE_PLUS_BREAK), ("::", DSV_PASS_MACRO_BREAK)] {
            let visible = format!("Inspect threads{marker}before use");
            let source = format!(
                "[format=dsv,cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBolt\r\n  {visible}  {separator}Retain{separator}Washer{separator}Check \\{separator} thread{separator}Inspect surface\r\nEnd{separator}Complete{separator}Review\r\n|===\r\n"
            );
            assert_eq!(
                remove_data_cell_break(&source, 1, 1, 1, &visible, start..start + marker.len())
                    .unwrap(),
                (source.replace(&visible, "Inspect threads before use"), true)
            );
            assert!(remove_data_cell_break(&source, 1, 1, 1, &visible, 0..start).is_err());
        }
    }

    #[test]
    fn moves_columns_in_reflowed_data_tables_without_rewriting_record_boundaries() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let note = if format == "dsv" {
                "Keep label"
            } else {
                "\"Keep label +\r\non file\""
            };
            let unchanged = "|===\r\n\r\nNext.\r\n";
            let prefix = format!(
                "[format={format},cols=\"1,2,1\",separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\n"
            );
            let original = prefix.clone()
                + &record(&["Part", "Notes", "Action"])
                + &record(&["Bracket", note])
                + &record(&["Check twice", "Washer", "No change", "Pack"])
                + &record(&["End", "Complete", "Review"])
                + unchanged;
            let expected = prefix.replace("cols=\"1,2,1\"", "cols=\"1,1,2\"")
                + &record(&["Part", "Action", "Notes"])
                + &record(&["Bracket", "Check twice"])
                + &record(&[note, "Washer", "Pack", "No change"])
                + &record(&["End", "Review", "Complete"])
                + unchanged;
            assert_eq!(
                edit(&original, 1, 1, 1, TableAction::MoveColumnRight).unwrap(),
                (expected.clone(), 1, 2)
            );
            assert_eq!(
                edit(&expected, 1, 1, 2, TableAction::MoveColumnLeft).unwrap(),
                (original, 1, 1)
            );
        }
        let unsafe_boundary = "[format=dsv,cols=3*,separator=::,options=header]\n|===\nPart::Notes::Action\nA::B\nC\\::::D::E::F\n|===\n";
        assert_eq!(cell_projections(unsafe_boundary, 1).len(), 9);
        assert!(!available(
            unsafe_boundary,
            1,
            1,
            2,
            TableAction::MoveColumnLeft
        ));
    }

    #[test]
    fn inserts_and_deletes_columns_using_original_reflowed_record_boundaries() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let (blank, note) = if format == "dsv" {
                ("", "Keep label")
            } else {
                ("\"\"", "\"Keep label +\r\non file\"")
            };
            let prefix = format!(
                "[format={format},cols=\"1,2,1\",separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\n"
            );
            let suffix = "|===\r\n\r\nNext.\r\n";
            let original = prefix.clone()
                + &record(&["Part", "Notes", "Action"])
                + &record(&["Bracket", note])
                + &record(&["Check twice", "Washer", "No change", "Pack"])
                + &record(&["End", "Complete", "Review"])
                + suffix;
            let inserted = prefix.replace("cols=\"1,2,1\"", "cols=\"1,2,1,1\"")
                + &record(&["Part", "Notes", blank, "Action"])
                + &record(&["Bracket", note])
                + &record(&[blank, "Check twice", "Washer", "No change", blank, "Pack"])
                + &record(&["End", "Complete", blank, "Review"])
                + suffix;
            assert_eq!(
                edit(&original, 1, 1, 2, TableAction::InsertColumnBefore).unwrap(),
                (inserted.clone(), 1, 2)
            );
            assert_eq!(
                edit(&original, 1, 1, 1, TableAction::InsertColumnAfter).unwrap(),
                (inserted.clone(), 1, 2)
            );
            let appended = prefix.replace("cols=\"1,2,1\"", "cols=\"1,2,1,1\"")
                + &record(&["Part", "Notes", "Action", blank])
                + &record(&["Bracket", note])
                + &record(&["Check twice", blank, "Washer", "No change", "Pack", blank])
                + &record(&["End", "Complete", "Review", blank])
                + suffix;
            assert_eq!(
                edit(&original, 1, 1, 2, TableAction::InsertColumnAfter).unwrap(),
                (appended, 1, 3)
            );
            assert_eq!(
                edit(&inserted, 1, 1, 2, TableAction::DeleteColumn).unwrap(),
                (original, 1, 2)
            );
        }

        let sole = "[cols=\"1,2,1\",options=\"header,footer\"]\n,===\nPart,Notes,Action\nBracket\nKeep label,Check twice,Washer,No change,Pack\nEnd,Complete,Review\n,===\n";
        assert_eq!(
            edit(sole, 1, 1, 0, TableAction::DeleteColumn).unwrap().0,
            "[cols=\"2,1\",options=\"header,footer\"]\n,===\nNotes,Action\nKeep label,Check twice,No change,Pack\nComplete,Review\n,===\n"
        );

        let unsafe_boundary = "[format=dsv,cols=3*,separator=::,options=header]\n|===\nPart::Notes::Action\nA::Retain\\::::Remove\nB::Next\nBefore::C::D::E\n|===\n";
        assert_eq!(cell_projections(unsafe_boundary, 1).len(), 12);
        assert!(!available(
            unsafe_boundary,
            1,
            1,
            2,
            TableAction::DeleteColumn
        ));
    }

    #[test]
    fn moves_and_removes_complete_ragged_data_groups_with_exact_record_bytes() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let quoted = if format == "dsv" {
                "Check here"
            } else {
                "\"Check\r\nhere\""
            };
            let first = record(&["A", quoted]) + &record(&["B", "C", "D", "E"]);
            let second =
                record(&["F", "G", "H", "I"]) + &record(&["J", "K", "L"]) + &record(&["M", "N"]);
            let prefix = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\n{}",
                record(&["North", "East", "South"])
            );
            let suffix = record(&["One", "Two", "Three"]) + "|===\r\n\r\nNext.\r\n";
            let gap = " \r\n";
            let original = format!("{prefix}{first}{gap}{second}{suffix}");
            let moved = format!("{prefix}{second}{gap}{first}{suffix}");
            assert_eq!(available_actions(&original, 1, 2, 1).1, 2);
            assert_eq!(
                edit(&original, 1, 2, 1, TableAction::MoveRowDown).unwrap(),
                (moved.clone(), 5, 1)
            );
            assert_eq!(available_actions(&moved, 1, 3, 0).1, 3);
            assert_eq!(
                edit(&moved, 1, 5, 1, TableAction::DeleteRow).unwrap(),
                (format!("{prefix}{second}{gap}{suffix}"), 3, 1)
            );
            assert_eq!(
                edit(&moved, 1, 5, 1, TableAction::MoveRowUp).unwrap(),
                (original, 2, 1)
            );
        }
    }

    #[test]
    fn protects_reflowed_row_groups_which_share_a_header_or_footer_record() {
        let header = "[format=csv,cols=3*,options=header]\n|===\nH1,H2\nH3,A,B,C\nD,E,F\n|===\n";
        assert_eq!(cell_projections(header, 1).len(), 9);
        assert!(!available(header, 1, 1, 0, TableAction::MoveRowDown));
        assert!(!available(header, 1, 2, 0, TableAction::MoveRowUp));
        assert!(!available(header, 1, 1, 0, TableAction::DeleteRow));

        let footer = "[format=csv,cols=3*,options=footer]\n|===\nA,B,C\nD,E\nF,T1,T2,T3\n|===\n";
        assert_eq!(cell_projections(footer, 1).len(), 9);
        assert!(!available(footer, 1, 0, 0, TableAction::MoveRowDown));
        assert!(!available(footer, 1, 1, 0, TableAction::MoveRowUp));
        assert!(!available(footer, 1, 1, 0, TableAction::DeleteRow));

        let only = "[format=csv,cols=3*,options=noheader]\n|===\nA,B\nC,D,E,F\n|===\n";
        assert_eq!(cell_projections(only, 1).len(), 6);
        assert!(!available(only, 1, 0, 0, TableAction::DeleteRow));
    }

    #[test]
    fn moves_columns_and_their_own_width_alignment_and_style() {
        let source = ".Stock\r\n[%header,cols=\"2,^.>4m,3\",frame=sides]\r\n|===\r\n| A | B | C\r\n| one | *two* | last\r\n|===\r\n\r\nNext.\r\n";
        let (updated, row, column) = edit(source, 1, 1, 1, TableAction::MoveColumnLeft).unwrap();
        assert_eq!((row, column), (1, 0));
        assert_eq!(
            updated,
            source
                .replace("cols=\"2,^.>4m,3\"", "cols=\"^.>4m,2,3\"")
                .replace("| A | B | C", "| B | A | C")
                .replace("| one | *two* | last", "| *two* | one | last")
        );
        assert_eq!(
            edit(&updated, 1, 1, 0, TableAction::MoveColumnRight)
                .unwrap()
                .0,
            source
        );
    }

    #[test]
    fn moving_a_column_carries_its_vertical_merge_and_preserves_blank_lines() {
        let source = "[cols=\"1,2,3\",options=header]\r\n|===\r\n| North | East | West\r\n\r\n.2+| Spanning | A | B\r\n| C | D\r\n|===\r\n\r\nKeep this paragraph.\r\n";
        let expected = "[cols=\"2,1,3\",options=header]\r\n|===\r\n| East | North | West\r\n\r\n| A .2+| Spanning | B\r\n| C | D\r\n|===\r\n\r\nKeep this paragraph.\r\n";
        let (updated, row, cell) = edit(source, 1, 1, 0, TableAction::MoveColumnRight).unwrap();
        assert_eq!((row, cell), (1, 1));
        assert_eq!(updated, expected);
        assert_eq!(
            edit(&updated, 1, row, cell, TableAction::MoveColumnLeft)
                .unwrap()
                .0,
            source
        );
    }

    #[test]
    fn moving_a_column_group_keeps_connected_horizontal_merges() {
        let source = "[cols=\"1,2,3,4\"]\n|===\n2+| AB | C | D\n| A 2+| BC | d\n|===\n";
        let expected = "[cols=\"4,1,2,3\"]\n|===\n| D 2+| AB | C\n| d | A 2+| BC\n|===\n";
        let (updated, row, cell) = edit(source, 1, 1, 1, TableAction::MoveColumnRight).unwrap();
        assert_eq!((row, cell), (1, 2));
        assert_eq!(updated, expected);
        assert_eq!(
            edit(&updated, 1, row, cell, TableAction::MoveColumnLeft)
                .unwrap()
                .0,
            source
        );
    }

    #[test]
    fn inserts_and_deletes_an_independent_column_next_to_merged_columns() {
        let source = "[cols=\"1,2,3\"]\n|===\n.2+| A 2+| BC\n| B | C\n|===\n";
        let (inserted, row, cell) = edit(source, 1, 0, 0, TableAction::InsertColumnAfter).unwrap();
        assert_eq!((row, cell), (0, 1));
        assert!(inserted.contains("[cols=\"1,1,2,3\"]"));
        let html = asciidoc_html5::convert_with(&inserted, &preview_options());
        assert!(html.contains("rowspan=\"2\"") && html.contains("colspan=\"2\""));
        let (deleted, _, _) = edit(&inserted, 1, row, cell, TableAction::DeleteColumn).unwrap();
        assert_eq!(
            asciidoc_html5::convert_with(&deleted, &preview_options()),
            asciidoc_html5::convert_with(source, &preview_options())
        );
        assert!(!available(source, 1, 0, 1, TableAction::DeleteColumn));
    }

    #[test]
    fn deletes_a_physical_column_and_keeps_intersecting_merged_content() {
        let source = "[%header,cols=\"1,2,3,4\"]\r\n|===\r\n| A | B | C | D\r\n2.2+| Joined | Keep | Right\r\n| Below | Continue\r\n| First | Remove | Third | Fourth\r\n|===\r\n";
        let expected = "[%header,cols=\"1,3,4\"]\r\n|===\r\n| A  | C | D\r\n.2+| Joined | Keep | Right\r\n| Below | Continue\r\n| First  | Third | Fourth\r\n|===\r\n";
        assert_eq!(
            edit(source, 1, 0, 1, TableAction::DeleteColumn).unwrap(),
            (expected.into(), 0, 1)
        );
        assert!(!available(source, 1, 1, 0, TableAction::DeleteColumn));
    }

    #[test]
    fn moves_body_row_groups_without_splitting_vertical_merges() {
        let source = "[%header%footer,cols=\"1,2\"]\r\n|===\r\n| H1 | H2\r\n\r\n.2+| Group | Start\r\n| End\r\n\r\n| Independent | Preserve\r\n\r\n| F1 | F2\r\n|===\r\n";
        let expected = "[%header%footer,cols=\"1,2\"]\r\n|===\r\n| H1 | H2\r\n\r\n| Independent | Preserve\r\n\r\n.2+| Group | Start\r\n| End\r\n\r\n| F1 | F2\r\n|===\r\n";
        let (edited, row, cell) = edit(source, 1, 2, 0, TableAction::MoveRowDown).unwrap();
        assert_eq!((row, cell), (3, 0));
        assert_eq!(edited, expected);
        assert_eq!(
            edit(&edited, 1, row, cell, TableAction::MoveRowUp)
                .unwrap()
                .0,
            source
        );
    }

    #[test]
    fn moves_vertically_spanned_groups_with_internally_packed_rows() {
        let upper = "2.2+^m| Alpha   | Open  | Close ";
        let lower = ".2+^| Beta | Load | Check | Store | Note";
        let before = format!(
            "[%header%footer,cols=\"2,1,1\"]\r\n|====\r\n| Group | Step | State\r\n\r\n{upper}\r\n  \r\n{lower}\r\n\r\n| Tail | Shell | Wipe\r\n| End | Store | Review\r\n|====\r\n"
        );
        let after = before.replace(
            &format!("{upper}\r\n  \r\n{lower}"),
            &format!("{lower}\r\n  \r\n{upper}"),
        );
        assert_eq!(
            edit(&before, 1, 2, 0, TableAction::MoveRowDown).unwrap(),
            (after.clone(), 4, 0)
        );
        assert_eq!(
            edit(&after, 1, 4, 0, TableAction::MoveRowUp).unwrap(),
            (before, 2, 0)
        );
    }

    #[test]
    fn moves_groups_with_an_exact_separator_on_the_same_source_line() {
        let upper = "2.2+^m| Alpha   | Open  | Close\u{a0}";
        let lower = ".2+^| Beta | Load | Check | Store | Note";
        let gap = " \t  ";
        let before = format!(
            "[%header%footer,cols=\"2,1,1\"]\r\n|====\r\n| Group | Step | State\r\n\r\n{upper}{gap}{lower}   | Tail | Shell | Wipe\r\n| End | Sign | Review\r\n|====\r\n"
        );
        let after = before.replace(
            &format!("{upper}{gap}{lower}"),
            &format!("{lower}{gap}{upper}"),
        );
        assert_eq!(
            edit(&before, 1, 2, 0, TableAction::MoveRowDown).unwrap(),
            (after.clone(), 4, 0)
        );
        assert_eq!(
            edit(&after, 1, 4, 0, TableAction::MoveRowUp).unwrap(),
            (before, 2, 0)
        );
    }

    #[test]
    fn appends_a_keyboard_row_only_after_the_final_body_cell() {
        let source = "[%header,cols=3*]\r\n|===\r\n| Part | Reading | Notes\r\n\r\n.2+| Held | Read | Note\r\n2+| Last merged cell\r\n|===\r\n\r\nAfter.\r\n";
        let expected = source.replace(
            "2+| Last merged cell\r\n",
            "2+| Last merged cell\r\n| | |\r\n",
        );
        assert_eq!(
            append_row_after_final_cell(source, 1, 2, 0),
            Some((expected, 3, 0))
        );
        assert!(append_row_after_final_cell(source, 1, 1, 2).is_none());

        let footer = "[%footer,cols=2*]\n|===\n| One | Two\n| Footer one | Footer two\n|===\n";
        assert!(append_row_after_final_cell(footer, 1, 1, 1).is_none());
    }

    #[test]
    fn inserts_and_removes_rows_inside_a_span_without_rewriting_neighbors() {
        let source = "[%header%footer,cols=\"1,2\"]\r\n|===\r\n| H1 | H2\r\n\r\n.2+| Group | Start\r\n| End\r\n\r\n| F1 | F2\r\n|===\r\n";
        let (inserted, row, cell) = edit(source, 1, 1, 1, TableAction::InsertRowAfter).unwrap();
        assert_eq!((row, cell), (2, 0));
        assert_eq!(
            inserted,
            source.replace(".2+| Group | Start\r\n", ".3+| Group | Start\r\n|\r\n")
        );
        assert_eq!(
            edit(&inserted, 1, row, cell, TableAction::DeleteRow)
                .unwrap()
                .0,
            source
        );
        let (deleted, row, cell) = edit(source, 1, 1, 1, TableAction::DeleteRow).unwrap();
        assert_eq!((row, cell), (1, 0));
        assert_eq!(
            deleted,
            source.replace(".2+| Group | Start\r\n| End", "| Group | End")
        );
        assert!(!available(&deleted, 1, 1, 0, TableAction::DeleteRow));
    }

    #[test]
    fn inserts_and_removes_a_column_without_rewriting_unrelated_cells() {
        let source = "[%header%footer,cols=\"2*,3s\"]\n|====\n| A | B | C\n| one | two | three\n| total1 | total2 | total3\n|====\n";
        let (inserted, row, column) =
            edit(source, 1, 1, 1, TableAction::InsertColumnBefore).unwrap();
        assert_eq!((row, column), (1, 1));
        assert!(inserted.contains("cols=\"1,1,1,3s\""));
        assert!(inserted.contains("| one | | two | three"));
        assert!(inserted.contains("| total1 | | total2 | total3"));
        let (deleted, _, column) = edit(&inserted, 1, 1, 1, TableAction::DeleteColumn).unwrap();
        assert_eq!(column, 1);
        assert!(deleted.contains("cols=\"1,1,3s\""));
        assert!(deleted.contains("| one  | two | three"));
        let (after, _, column) = edit(&deleted, 1, 1, 2, TableAction::InsertColumnAfter).unwrap();
        assert_eq!(column, 3);
        assert!(after.contains("| one  | two | three |\n"));
    }

    #[test]
    fn refuses_opaque_column_metadata_or_spans_and_keeps_one_column() {
        for source in [
            "[cols=\"{column-spec}\"]\n|===\n| A | B\n|===\n",
            "[cols=\"3*\"]\n|===\n2+| A | B\n|===\n",
            "|===\n| One\n|===\n",
        ] {
            assert!(!available(source, 1, 0, 0, TableAction::DeleteColumn));
        }
    }

    #[test]
    fn projects_literal_cells_and_nested_simple_paragraphs_as_text() {
        let source = "[cols=\"3*\"]\n|===\na| *word* | plain l| literal *star*\n|===\n";
        let projections = cell_projections(source, 1);
        assert_eq!(
            projections
                .iter()
                .map(|value| (value.source.as_str(), value.wrapper))
                .collect::<Vec<_>>(),
            vec![
                ("*word*", Some("paragraph")),
                ("plain", None),
                ("literal *star*", Some("pre"))
            ]
        );
        assert_eq!(
            replace_cell_text(source, 1, 0, 0, "*changed*").unwrap(),
            source.replace("*word*", "*changed*")
        );
        assert_eq!(
            replace_cell_text(source, 1, 0, 2, "*still literal*").unwrap(),
            source.replace("literal *star*", "*still literal*")
        );
        assert!(replace_cell_text(source, 1, 0, 0, "* Nested list").is_err());
    }

    #[test]
    fn edits_the_prefix_line_and_deep_paragraphs_of_an_asciidoc_cell() {
        let source = "[cols=\"1,1\"]\r\n|===\r\na| First *word*.\r\n\r\n====\r\nDeep paragraph.\r\n\r\n* Keep this list.\r\n====\r\n\r\n| Adjacent cell\r\n|===\r\n\r\nOutside paragraph.\r\n";
        let projections = cell_projections(source, 1);
        assert_eq!(
            projections
                .iter()
                .filter_map(|cell| cell.paragraph_line)
                .collect::<Vec<_>>(),
            vec![3, 6, 8]
        );
        let edited = replace_nested_paragraph(source, 1, 0, 0, 3, "First *change*.").unwrap();
        assert_eq!(edited, source.replace("*word*", "*change*"));
        let edited = replace_nested_paragraph(&edited, 1, 0, 0, 6, "Deep | paragraph.").unwrap();
        assert_eq!(
            edited,
            source
                .replace("*word*", "*change*")
                .replace("Deep paragraph.", "Deep \\| paragraph.")
        );
        let reopened = cell_projections(&edited, 1)
            .into_iter()
            .find(|projection| projection.paragraph_line == Some(6))
            .unwrap();
        assert_eq!(reopened.source, "Deep | paragraph.");
        assert_eq!(reopened.escaped_separator.as_deref(), Some("|"));
        assert!(replace_nested_paragraph(&edited, 1, 0, 0, 6, "Two.\n\nBlocks.").is_err());
        assert!(replace_nested_paragraph(&edited, 1, 0, 1, 6, "Wrong cell.").is_err());
    }

    #[test]
    fn appends_a_list_and_nested_table_without_rewriting_the_next_cell() {
        let source = "[cols=\"1,1\"]\r\n|===\r\na| Original | Next cell\r\n|===\r\n";
        let listed = append_cell_block(source, 1, 0, 0, "* First\n* Second").unwrap();
        assert_eq!(
            listed,
            source.replace("Original", "Original\r\n\r\n* First\r\n* Second\r\n")
        );
        let nested = append_cell_block(
            &listed,
            1,
            0,
            0,
            "[%header]\n|===\n| One | Two\n\n| A | B\n|===",
        )
        .unwrap();
        assert!(nested.contains("[%header]\r\n!===\r\n! One ! Two\r\n\r\n! A ! B\r\n!===\r\n"));
        assert!(nested.ends_with(" | Next cell\r\n|===\r\n"));
        let html = asciidoc_html5::convert_with(&nested, &preview_options());
        assert_eq!(html.matches("<table ").count(), 2, "{html}");
        assert!(
            html.contains("<li>\n<p>Second</p>") && html.contains("Next cell"),
            "{html}"
        );
        let nested_line = nested.lines().position(|line| line == "[%header]").unwrap() + 1;
        assert_eq!(
            replace_cell_text(&nested, nested_line, 1, 0, "Changed").unwrap(),
            nested.replace("! A ! B", "! Changed ! B")
        );
        assert!(append_cell_block(source, 1, 0, 1, "A paragraph.").is_err());
    }

    #[test]
    fn appends_a_table_inside_an_existing_exclamation_separated_cell() {
        let source = "[%noheader,cols=\"1,1\"]\r\n|===\r\na| Outer\r\n\r\n[%noheader,cols=\"1,1\"]\r\n!===\r\na! Inner\r\n\r\n! Inner neighbor\r\n!===\r\n\r\n| Outer neighbor\r\n|===\r\n";
        let catalog = "[cols=\"1,1\"]\n|===\n| Left | Right\n|===";
        let edited = append_cell_block(source, 5, 0, 0, catalog).unwrap();
        assert_eq!(edited, source.replace("a! Inner\r\n", "a! Inner\r\n\r\n[format=psv,separator=¦]\r\n[cols=\"1,1\"]\r\n,===\r\n¦ Left ¦ Right\r\n,===\r\n"));
        let nested = (9..12)
            .find_map(|line| {
                let projections = cell_projections(&edited, line);
                (!projections.is_empty()).then_some(projections)
            })
            .expect("nested table has mapped cells");
        assert_eq!(
            nested
                .iter()
                .map(|cell| cell.source.as_str())
                .collect::<Vec<_>>(),
            ["Left", "Right"]
        );
    }

    #[test]
    fn converts_data_tables_without_flattening_marks_or_rewriting_other_blocks() {
        let csv = "Before.\r\n\r\n.Parts\r\n[cols=\"2,1\",format=csv,options=header,role=reference,separator=;]\r\n|====\r\nPart;Notes\r\n*Bolt*;\"comma, and \"\"quote\"\"\"\r\nWasher;\"multi\r\nline\"\r\n|====\r\n\r\nAfter.\r\n";
        let expected = "Before.\r\n\r\n.Parts\r\n[cols=\"2,1\",options=header,role=reference]\r\n|====\r\n| Part | Notes\r\n\r\n| *Bolt* | comma, and \"quote\"\r\n| Washer | multi\r\nline\r\n|====\r\n\r\nAfter.\r\n";
        assert!(can_convert_data_table(csv, 3));
        assert_eq!(convert_data_table(csv, 3).unwrap(), expected);
        assert!(!can_convert_data_table(expected, 3));
        let moved = edit(expected, 3, 1, 0, TableAction::MoveRowDown).unwrap().0;
        assert!(moved.contains("| Washer | multi\r\nline\r\n| *Bolt* | comma, and \"quote\""));
        let dsv = "[separator=;]\n:===\nwasher\\; large;Available\nspacer;Ready\n:===\n";
        assert_eq!(
            convert_data_table(dsv, 1).unwrap(),
            "|===\n| washer; large | Available\n| spacer | Ready\n|===\n"
        );
        let tsv = "[format=tsv]\n|===\nName\tNotes\nA\tB\n|===\n";
        assert_eq!(
            convert_data_table(tsv, 1).unwrap(),
            "|===\n| Name | Notes\n| A | B\n|===\n"
        );
    }

    #[test]
    fn converts_ragged_nested_data_with_the_nested_fence_and_logical_rows() {
        let source = "[cols=\"1a,1\",options=noheader]\r\n|===\r\n| Outer before.\r\n\r\n.Nested records\r\n[format=csv,cols=\"2,1,1\",separator=::,options=\"header,footer\"]\r\n!====\r\nPart::Notes::Action\r\n*Bracket*::\"Keep ! \"\"label\"\"\"\r\nCheck twice::Washer::No change::Pack\r\nEnd::Complete::Review\r\n!====\r\n\r\nOuter after.\r\n\r\n| Outer neighbor.\r\n|===\r\n\r\nFinal paragraph.\r\n";
        let expected = source
            .replace("format=csv,", "")
            .replace(",separator=::", "")
            .replace(
                "Part::Notes::Action\r\n*Bracket*::\"Keep ! \"\"label\"\"\"\r\nCheck twice::Washer::No change::Pack\r\nEnd::Complete::Review\r\n",
                "! Part ! Notes ! Action\r\n\r\n! *Bracket* ! Keep \\! \"label\" ! Check twice\r\n! Washer ! No change ! Pack\r\n! End ! Complete ! Review\r\n",
            );
        assert_eq!(cell_projections(source, 5).len(), 12);
        assert_eq!(convert_data_table(source, 5).unwrap(), expected);
        let changed = replace_cell_text(&expected, 5, 1, 2, "Inspect twice").unwrap();
        assert_eq!(changed, expected.replace("Check twice", "Inspect twice"));
    }

    #[test]
    fn keeps_source_fields_that_do_not_complete_the_last_logical_row() {
        let body = "A1,A2\nB1,B2,B3,\"B4\"";
        for incomplete in [",C1,C2", "\nC1,C2"] {
            let source = format!("[format=csv,cols=3*]\n|===\n{body}{incomplete}\n|===\n");
            assert!(!can_convert_data_table(&source, 1));
            assert!(convert_data_table(&source, 1).is_err());
        }
        let full = format!("[format=csv,cols=3*]\n|===\n{body}\nC1,C2,\"C3\" \n\n|===\n");
        assert!(can_convert_data_table(&full, 1));
        assert!(
            convert_data_table(&full, 1)
                .unwrap()
                .contains("| C1 | C2 | C3\n")
        );
    }

    #[test]
    fn completes_only_the_missing_native_fields() {
        let cases = [
            (
                "[format=csv,cols=4*,separator=::,options=header]\r\n|====\r\nA::B::C::D\r\n1::2::3::4\r\nWasher::\"Keep \"\"spare\"\"\"  \r\n  \r\n|====\r\n",
                "Washer::\"Keep \"\"spare\"\"\"  ",
                "::\"\"::\"\"",
                "Keep \"spare\"",
            ),
            (
                "[format=tsv,cols=3*,options=header]\r\n|===\r\nA\tB\tC\r\n1\t2\t3\r\nWasher\t\"Lift\nKeep in place\"\r\n|===\r\n",
                "Washer\t\"Lift\nKeep in place\"",
                "\t\"\"",
                "Lift\nKeep in place",
            ),
            (
                "[cols=3*,separator=::,options=header]\r\n:===\r\nA::B::C\r\n1::2::3\r\nWasher::Secure\\:: carefully\r\n:===\r\n",
                "Washer::Secure\\:: carefully",
                "::",
                "Secure:: carefully",
            ),
        ];
        for (src, row, padding, value) in cases {
            assert_eq!(final_data_row_status(src, 1), Some(Ok(())), "{src}");
            let (after, restored) = complete_final_data_row(src, 1).unwrap();
            assert_eq!(after, src.replace(row, &format!("{row}{padding}")));
            assert_eq!(restored, 2);
            let cells = cell_projections(&after, 1);
            assert!(
                cells
                    .iter()
                    .any(|cell| cell.row == restored && cell.source == value)
            );
            assert_eq!(final_data_row_status(&after, 1), None);
        }
    }

    #[test]
    fn preserves_ambiguous_record_boundaries_and_existing_footer_ownership() {
        let cases = [
            "[format=csv,cols=3*]\n|===\nA1,A2\nB1,B2,B3,B4,Unplaced\nFields\"\n|===\n",
            "[format=csv,cols=3*]\n|===\nA1,A2\nB1,B2,B3,B4\nUnplaced\nFields\"\n|===\n",
            "[format=tsv,cols=3*]\n|===\nA\tB\tC\nD\t\n|===\n",
            "[format=csv,cols=3*,options=footer]\n|===\nA,B,C\nD,E,F\nUnplaced\n|===\n",
            "[format=dsv,cols=3*,separator=::,options=header]\n|===\nPart::Notes::Action\nA::B::C\nWasher\nSecure\\::\ncarefully\n|===\n",
        ];
        for source in cases {
            assert!(
                matches!(final_data_row_status(source, 1), Some(Err(_))),
                "{source}"
            );
            assert!(complete_final_data_row(source, 1).is_err());
        }
    }

    #[test]
    fn completes_a_separate_final_record_after_earlier_reflowed_rows() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t"), ("dsv", ";")] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let field = if format == "dsv" {
                "Keep label"
            } else {
                "\"Keep label +\r\non file\""
            };
            let prefix = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=header]\r\n|===\r\n"
            ) + &record(&["Part", "Notes", "Action"])
                + &record(&["Bolt", "Check"])
                + &record(&["Inspect", "Pin", "Spare", "Review"]);
            let suffix = "|===\r\n\r\nAfter table.\r\n";
            let original = prefix.clone() + &record(&["Washer", field]) + suffix;
            let blank = if format == "dsv" { "" } else { "\"\"" };
            let expected = prefix + &record(&["Washer", field, blank]) + suffix;
            assert_eq!(final_data_row_status(&original, 1), Some(Ok(())));
            assert_eq!(
                complete_final_data_row(&original, 1),
                Ok((expected.clone(), 3))
            );
            assert_eq!(final_data_row_status(&expected, 1), None);
        }
    }

    #[test]
    fn completes_unplaced_quoted_fields_in_the_last_shared_record() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t")] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let prefix = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=header]\r\n|===\r\n"
            ) + &record(&["Part", "Notes", "Action"])
                + &record(&["Bolt", "Check"]);
            let wrapped = "  \"Keep \"\"label\"\" +\r\non file\"  ";
            let suffix = "|===\r\n\r\nAfter table.\r\n";
            let original = prefix.clone()
                + &record(&["Inspect", "Pin", "Spare", "Review", "Washer", wrapped])
                + suffix;
            let expected = prefix
                + &record(&[
                    "Inspect", "Pin", "Spare", "Review", "Washer", wrapped, "\"\"",
                ])
                + suffix;
            assert_eq!(final_data_row_status(&original, 1), Some(Ok(())));
            assert_eq!(
                complete_final_data_row(&original, 1),
                Ok((expected.clone(), 3))
            );
            assert_eq!(final_data_row_status(&expected, 1), None);
            assert_eq!(cell_projections(&expected, 1).len(), 12);
        }
    }

    #[test]
    fn completes_final_fields_spread_over_separate_csv_and_tsv_records() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t")] {
            for gap in [separator, "\r\n"] {
                let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
                let prefix = format!(
                    "[format={format},cols=3*,separator=\"{separator}\",options=header]\r\n|===\r\n"
                ) + &record(&["Part", "Notes", "Action"])
                    + &record(&["Bolt", "Check"])
                    + &["Inspect", "Pin", "Spare", "Review"].join(separator);
                let suffix = "|===\r\n\r\nAfter table.\r\n";
                let original = format!("{prefix}{gap}Washer\r\n\"Keep \"\"label\"\"\"\r\n{suffix}");
                let expected = format!(
                    "{prefix}{gap}Washer\r\n\"Keep \"\"label\"\"\"{separator}\"\"\r\n{suffix}"
                );
                assert_eq!(final_data_row_status(&original, 1), Some(Ok(())));
                assert_eq!(
                    complete_final_data_row(&original, 1),
                    Ok((expected.clone(), 3))
                );
                assert_eq!(final_data_row_status(&expected, 1), None);
            }
        }
    }

    #[test]
    fn completes_dsv_final_rows_with_proven_shared_and_separate_records() {
        for separator in [":", "::"] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let prefix = format!(
                "[format=dsv,cols=3*,separator=\"{separator}\",options=header]\r\n|===\r\n"
            ) + &record(&["Part", "Notes", "Action"])
                + &record(&["Bolt", "Check"])
                + &["Inspect", "Pin", "Spare", "Review"].join(separator);
            let suffix = "|===\r\n\r\nAfter table.\r\n";
            for gap in [separator, "\r\n"] {
                let tail = format!("{separator}Washer{gap}Secure\\{separator} carefully");
                let original = format!("{prefix}{tail}\r\n{suffix}");
                let expected = format!("{prefix}{tail}{separator}\r\n{suffix}");
                assert_eq!(
                    complete_final_data_row(&original, 1),
                    Ok((expected.clone(), 3))
                );
                assert_eq!(final_data_row_status(&expected, 1), None);
            }
        }
    }

    #[test]
    fn edits_words_on_both_sides_of_a_continued_dsv_separator() {
        for separator in [":", "::"] {
            let source = format!(
                "[format=dsv,cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBolt{separator}Inspect\\{separator}\r\nsurface{separator}Retain\r\nWasher{separator}Hold{separator}Review\r\nEnd{separator}Complete{separator}Sign off\r\n|===\r\n"
            );
            assert!(cell_projections(&source, 1).iter().any(|cell| {
                cell.row == 1
                    && cell.cell == 1
                    && cell.source == format!("Inspect{separator}\nsurface")
            }));
            let written = format!("Check{separator}\nupper face");
            let expected = source
                .replace("Inspect", "Check")
                .replace("surface", "upper face");
            assert_eq!(
                replace_cell_text(&source, 1, 1, 1, &written).unwrap(),
                expected
            );
            let padded = source.replace(
                &format!("\\{separator}\r\n"),
                &format!("\\{separator}  \r\n"),
            );
            assert_eq!(
                replace_cell_text(&padded, 1, 1, 1, &written).unwrap(),
                expected.replace(
                    &format!("\\{separator}\r\n"),
                    &format!("\\{separator}  \r\n")
                ),
            );
        }
    }

    #[test]
    fn edits_continued_dsv_fields_preserving_raw_line_padding() {
        let source = "[format=dsv,cols=3*,separator=::,options=\"header,footer\"]\r\n|===\r\nPart::Notes::Action\r\nBolt::Inspect\\:: \t \r\n  surface::Retain\r\nWasher::Hold::Review\r\nEnd::Complete::Sign off\r\n|===\r\n";
        let selected = "Inspect::\n  surface";
        assert!(
            cell_projections(source, 1)
                .iter()
                .any(|cell| { cell.row == 1 && cell.cell == 1 && cell.source == selected })
        );
        let written = "Check::\n  upper face";
        let expected = source
            .replace("Inspect", "Check")
            .replace("surface", "upper face");
        assert_eq!(
            replace_cell_text(source, 1, 1, 1, written).unwrap(),
            expected
        );
    }

    #[test]
    fn completes_a_split_tail_with_one_multiline_quoted_record() {
        for (format, separator) in [("csv", "::"), ("tsv", "\t")] {
            let record = |values: &[&str]| format!("{}\r\n", values.join(separator));
            let prefix = format!(
                "[format={format},cols=3*,separator=\"{separator}\",options=header]\r\n|===\r\n"
            ) + &record(&["Part", "Notes", "Action"])
                + &record(&["Bolt", "Check"])
                + &record(&["Inspect", "Pin", "Spare", "Review"]);
            let suffix = "|===\r\n\r\nAfter table.\r\n";
            let field = "  \"Keep \"\"label\"\" +\r\non file\"  ";
            let original = format!("{prefix}Washer\r\n{field}\r\n{suffix}");
            let expected = format!("{prefix}Washer\r\n{field}{separator}\"\"\r\n{suffix}");
            assert_eq!(
                complete_final_data_row(&original, 1),
                Ok((expected.clone(), 3))
            );
            assert_eq!(final_data_row_status(&expected, 1), None);
        }
    }

    #[test]
    fn edits_inline_dsv_breaks_in_a_single_line_field_with_an_escaped_separator() {
        for (separator, marker) in [(":", DSV_TRIPLE_PLUS_BREAK), ("::", DSV_PASS_MACRO_BREAK)] {
            let visible = format!("Inspect{separator} threads before use");
            let caret = visible.find(" before use").unwrap();
            let source = format!(
                "[format=dsv,cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBolt{separator}Inspect\\{separator} threads before use{separator}Retain\r\nWasher{separator}Check \\{separator} label{separator}Review\r\nEnd{separator}Complete{separator}Sign off\r\n|===\r\n"
            );
            let updated = insert_data_cell_break(&source, 1, 1, 1, &visible, caret).unwrap();
            let expected = source.replace(
                " threads before use",
                &format!(" threads{marker}before use"),
            );
            let printed = visible.replace(
                " threads before use",
                &format!(" threads{marker}before use"),
            );
            assert_eq!(updated, expected);
            assert_eq!(
                remove_data_cell_break(&updated, 1, 1, 1, &printed, caret..caret + marker.len())
                    .unwrap(),
                (source, true)
            );
        }
    }

    #[test]
    fn edits_inline_dsv_breaks_in_a_continued_field_with_an_escaped_separator() {
        for (separator, marker) in [(":", DSV_TRIPLE_PLUS_BREAK), ("::", DSV_PASS_MACRO_BREAK)] {
            let visible = format!("Inspect{separator}\n  pin threads before use");
            let caret = visible.find(" before use").unwrap();
            let source = format!(
                "[format=dsv,cols=3*,separator=\"{separator}\",options=\"header,footer\"]\r\n|===\r\nPart{separator}Notes{separator}Action\r\nBolt{separator}Inspect\\{separator} \t \r\n  pin threads before use{separator}Retain\r\nWasher{separator}Check \\{separator} label{separator}Review\r\nEnd{separator}Complete{separator}Sign off\r\n|===\r\n"
            );
            let updated = insert_data_cell_break(&source, 1, 1, 1, &visible, caret)
                .unwrap_or_else(|error| panic!("{separator}: {error}"));
            let expected = source.replace(
                " threads before use",
                &format!(" threads{marker}before use"),
            );
            let printed = visible.replace(
                " threads before use",
                &format!(" threads{marker}before use"),
            );
            assert_eq!(updated, expected);
            assert_eq!(
                remove_data_cell_break(&updated, 1, 1, 1, &printed, caret..caret + marker.len())
                    .unwrap(),
                (source.clone(), true)
            );
            let continuation = visible.find('\n').unwrap();
            assert!(insert_data_cell_break(&source, 1, 1, 1, &visible, continuation).is_err());
            assert!(insert_data_cell_break(&source, 1, 1, 1, &visible, continuation + 1).is_err());
        }
    }

    #[test]
    fn edits_native_tsv_cells_with_unused_terminal_tabs() {
        let source = "[format=tsv,cols=3*,options=\"header,footer\"]\r\n|===\r\nPart\tInstruction\tAction\t \r\n*Bolt*\tCheck threads\t\"Retain \"\"label\"\"\"\t\t  \r\nWasher\t\"\"\tReview hardware\t\r\nEnd\tComplete\tSign off\t \r\n|===\r\n";
        let expected = source.replace("Retain", "Keep");
        assert_eq!(
            replace_cell_text(source, 1, 1, 2, "Keep \"label\""),
            Ok(expected.clone())
        );
        assert_eq!(
            replace_cell_text(&expected, 1, 2, 1, "Pack parts"),
            Ok(expected.replace("Washer\t\"\"", "Washer\t\"Pack parts\""))
        );
        let moved = expected
            .replace("Instruction\tAction", "Action\tInstruction")
            .replace(
                "Check threads\t\"Keep \"\"label\"\"\"",
                "\"Keep \"\"label\"\"\"\tCheck threads",
            )
            .replace("\"\"\tReview hardware", "Review hardware\t\"\"")
            .replace("Complete\tSign off", "Sign off\tComplete");
        assert_eq!(
            edit(&expected, 1, 1, 2, TableAction::MoveColumnLeft),
            Ok((moved, 1, 1))
        );
        let incomplete = "[format=tsv,cols=2*]\r\n|===\r\nA\t\r\nB\tUsable\r\n|===\r\n";
        assert!(replace_cell_text(incomplete, 1, 0, 1, "x").is_err());
    }

    #[test]
    fn reorganizes_cell_children_with_titles_roles_and_crlf_intact() {
        let paragraph = "First paragraph.";
        let example = ".Example title\r\n[.sample]\r\n====\r\nKeep this text.\r\n====";
        let list = ".List title\r\n* First list item\r\n* Second list item";
        let source = format!(
            "[cols=\"1,1\",separator=¦]\r\n|===\r\na¦ {paragraph}\r\n\r\n{example}\r\n\r\n{list}\r\n\r\n¦ Adjacent cell\r\n|===\r\n"
        );
        let choices = cell_blocks(&source, 1, 0, 0);
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[1].label, "Example title");
        let moved = edit_cell_block(&source, 1, 0, 0, 1, CellBlockAction::MoveDown).unwrap();
        assert_eq!(
            moved,
            source.replace(
                &format!("{example}\r\n\r\n{list}"),
                &format!("{list}\r\n\r\n{example}")
            )
        );
        let deleted = edit_cell_block(&moved, 1, 0, 0, 2, CellBlockAction::Delete).unwrap();
        assert_eq!(deleted, moved.replace(&format!("\r\n\r\n{example}"), ""));
        assert!(edit_cell_block(&moved, 1, 0, 1, 0, CellBlockAction::Delete).is_err());
    }

    #[test]
    fn merges_a_rectangle_in_reading_order_and_keeps_adjacent_cells() {
        let src = "[cols=\"1,1,1\",options=\"header,footer\"]\r\n|===\r\n| Part | Notes | Action\r\n| *Bolt* | Check | Retain stock\r\n| Washer | Inspect | Retain records\r\n| Pin | Store | Keep nearby\r\n| End | Complete | Sign off\r\n|===\r\n";
        let range = TableRange {
            line: 1,
            anchor: (2, 1),
            end: (1, 0),
        };
        assert_eq!(
            table_range_cells(src, range),
            Some(vec![(1, 0), (1, 1), (2, 0), (2, 1)])
        );
        let (updated, row, cell) = edit_table_range(src, range, TableRangeAction::Merge).unwrap();
        assert_eq!(
            updated,
            src.replace(
                "| *Bolt* | Check | Retain stock\r\n| Washer | Inspect | Retain records",
                "2.2+| *Bolt* Check Washer Inspect | Retain stock\r\n | Retain records"
            )
        );
        assert_eq!((row, cell), (1, 0));
        let merged = TableRange {
            anchor: (row, cell),
            end: (row, cell),
            ..range
        };
        assert_eq!(
            step_table_range(&updated, merged, "ArrowDown").unwrap().end,
            (3, 0)
        );
        assert!(
            edit_table_range(
                src,
                TableRange {
                    line: 1,
                    anchor: (0, 0),
                    end: (1, 1)
                },
                TableRangeAction::Merge,
            )
            .is_err()
        );
    }

    #[test]
    fn protects_merged_cells_that_cross_the_selected_rectangle() {
        let src = "[cols=3*,options=noheader]\n|===\n| Top left | Top middle | Top right\n2+| Already merged | Body right\n| End left | End middle | End right\n|===\n";
        let range = TableRange {
            line: 1,
            anchor: (0, 1),
            end: (2, 2),
        };
        assert_eq!(
            edit_table_range(src, range, TableRangeAction::Merge),
            Err("Include the whole of each existing merged cell.".into())
        );
        assert_eq!(
            edit_table_range(src, range, TableRangeAction::Clear),
            Err("Include the whole of each existing merged cell.".into())
        );
    }

    #[test]
    fn clears_a_rectangle_preserving_spans_and_refuses_to_break_links() {
        let src = "[cols=\"1,2,2,1\",options=\"header,footer\"]\r\n|===\r\n| Part | Notes | Action | Record\r\n2.2+| *Inspect the joint* | Clear label | Keep red\r\n| Discard label | Keep blue\r\n| Pin | Store | Hold | Keep green\r\n| End | Cross | Ready | Archive\r\n|===\r\n";
        let range = TableRange {
            line: 1,
            anchor: (2, 0),
            end: (1, 0),
        };
        let cleared = src
            .replace("*Inspect the joint*", "")
            .replace("Clear label", "")
            .replace("Discard label", "");
        assert_eq!(
            edit_table_range(src, range, TableRangeAction::Clear),
            Ok((cleared, 1, 0))
        );
        let bookmarked = src.replace("*Inspect the joint*", "[[stock]]*Inspect the joint*")
            + "\r\nRead <<stock,stock details>>.\r\n";
        assert_eq!(
            edit_table_range(&bookmarked, range, TableRangeAction::Clear),
            Err("Clearing the selected cells would break a link to “stock”.".into())
        );
        let footnote = src.replace("*Inspect the joint*", "footnote:seal[Inspect the joint.]")
            + "\r\nRecall footnote:seal[].\r\n";
        assert!(edit_table_range(&footnote, range, TableRangeAction::Clear).is_err());
    }

    #[test]
    fn pastes_a_rectangle_without_rewriting_its_target_table_syntax() {
        let target = "[format=psv,cols=\"1,2,1\",separator=\"!\",options=noheader]\r\n|===\r\n! Old first ! Old second ! Keep target right\r\n! Old third ! Old fourth ! Keep target lower\r\n|===\r\n";
        let clipboard = "[cols=\"2*\",options=\"noheader\"]\n|===\n| **Fit seals** | link:guide.html[See instructions]\n| Find \\| mark | __Clean__\n|===";
        let expected = target
            .replace("Old first", "**Fit seals**")
            .replace("Old second", "link:guide.html[See instructions]")
            .replace("Old third", "Find | mark")
            .replace("Old fourth", "__Clean__");
        assert_eq!(
            paste_table_range(target, (1, 0, 0), None, clipboard),
            Ok((expected.clone(), 0, 0))
        );
        let selected = TableRange {
            line: 1,
            anchor: (0, 0),
            end: (1, 1),
        };
        assert_eq!(
            paste_table_range(target, (1, 1, 1), Some(selected), clipboard),
            Ok((expected, 0, 0))
        );
        assert_eq!(
            paste_table_range(target, (1, 1, 0), None, clipboard),
            Err("The clipboard table does not fit here.".into())
        );
        assert_eq!(
            table_range_slots(target, selected),
            Some(vec![
                vec![Some((0, 0)), Some((0, 1))],
                vec![Some((1, 0)), Some((1, 1))],
            ])
        );
    }

    #[test]
    fn pastes_ranges_in_native_tables_without_moving_authored_records() {
        let csv = "[format=csv,cols=3*,separator=\";\",options=\"header,footer\"]\r\n|===\r\nPart;Reading;Action\r\nBolt\r\n\"Old first\";\"Old second\";Washer;\"Old third\";\"Old fourth\"\r\nEnd;Complete;Sign off\r\n|===\r\n";
        let tsv = "[format=tsv,cols=\"1l,2,2\",options=\"header,footer\"]\r\n|===\r\nPart\tReading\tAction\t \r\nBolt\t\"Old first\"\tOld second\t \r\nWasher\tOld third\tOld fourth\t\t \r\nEnd\tComplete\tSign off\t \r\n|===\r\n";
        let dsv = "[format=dsv,cols=3*,separator=\"::\",options=\"header,footer\"]\r\n|===\r\nPart::Reading::Action\r\nBolt::Old first::Old second::Washer::Old third::Old fourth\r\nEnd::Complete::Sign off\r\n|===\r\n";
        let range = TableRange {
            line: 1,
            anchor: (2, 2),
            end: (1, 1),
        };
        let csv_clipboard = crate::table_import::from_clipboard_tsv(
            "\"A; B\"\t\"Keep \"\"spare\"\"\"\r\nNative\t\r\n",
        )
        .unwrap();
        let tsv_clipboard = crate::table_import::from_clipboard_tsv(
            "Bracket\t\"Keep \"\"spare\"\"\"\r\nNative\t\r\n",
        )
        .unwrap();
        let dsv_clipboard = "[%noheader,cols=2*]\n|===\n| **Fit** | link:guide.html[See instructions]\n| A::check | __Clean__\n|===";
        for (src, clipboard, original, replacement) in [
            (
                csv,
                csv_clipboard.as_str(),
                "\"Old first\";\"Old second\";Washer;\"Old third\";\"Old fourth\"",
                "\"A; B\";\"Keep \"\"spare\"\"\";Washer;\"Native\";\"\"",
            ),
            (
                tsv,
                tsv_clipboard.as_str(),
                "\"Old first\"\tOld second\t \r\nWasher\tOld third\tOld fourth\t\t ",
                "\"Bracket\"\t\"Keep \"\"spare\"\"\"\t \r\nWasher\tNative\t\"\"\t\t ",
            ),
            (
                dsv,
                dsv_clipboard,
                "Bolt::Old first::Old second::Washer::Old third::Old fourth",
                "Bolt::**Fit**::link:guide.html[See instructions]::Washer::A\\::check::__Clean__",
            ),
        ] {
            assert_eq!(table_range_can_merge(src, range), Some(false));
            assert_eq!(
                table_range_cells(src, range),
                Some(vec![(1, 1), (1, 2), (2, 1), (2, 2)])
            );
            assert_eq!(
                paste_table_range(src, (1, 1, 1), Some(range), clipboard),
                Ok((src.replace(original, replacement), 1, 1))
            );
        }
        let cleared = tsv.replace(
            "\"Old first\"\tOld second\t \r\nWasher\tOld third\tOld fourth\t\t ",
            "\"\"\t\"\"\t \r\nWasher\t\t\"\"\t\t ",
        );
        assert_eq!(
            edit_table_range(tsv, range, TableRangeAction::Clear),
            Ok((cleared, 1, 1))
        );
    }

    #[test]
    fn native_range_paste_preserves_a_selected_quoted_multiline_record() {
        let src = "[format=csv,cols=3*,options=noheader]\r\n|===\r\nBolt,\"Old first +\r\ncheck\",Keep side\r\nWasher,\"Old second\",Keep lower\r\n|===\r\n";
        let same_lines = "[%noheader,cols=1*]\n|===\n| New first +\nrecord\n| New second\n|===";
        let too_few_lines = "[%noheader,cols=1*]\n|===\n| New first\n| New second\n|===";
        let range = TableRange {
            line: 1,
            anchor: (0, 1),
            end: (1, 1),
        };
        let expected = src
            .replace("Old first +\r\ncheck", "New first +\r\nrecord")
            .replace("Old second", "New second");
        assert_eq!(
            paste_table_range(src, (1, 0, 1), Some(range), same_lines),
            Ok((expected, 0, 1))
        );
        assert_eq!(
            paste_table_range(src, (1, 0, 1), Some(range), too_few_lines),
            Err("Keep the existing number of lines in this data cell.".into())
        );
    }

    #[test]
    fn deletes_only_a_proven_body_row_from_shared_native_records() {
        let csv = "[format=csv,cols=3*,options=\"header,footer\"]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Keep \"\"label\"\"\",Inspect,Washer\r\n\"Discard, check\",Done,Pin,Hold,Pack\r\nEnd,Complete,Sign off\r\n|===\r\n";
        let tsv = "[format=tsv,cols=3*,options=\"header,footer\"]\r\n|===\r\nPart\tNotes\tAction\r\nBolt\tDiscard\tDelete\tWasher\t\"Keep \"\"label\"\"\"\tInspect\t\t \r\nPin\tHold\tPack\r\nEnd\tComplete\tSign off\r\n|===\r\n";
        let dsv = "[format=dsv,cols=3*,separator=\"::\",options=\"header,footer\"]\r\n|===\r\nPart::Notes::Action\r\nBolt::Keep\\:: label::Inspect\r\nWasher::Discard::Drop::End::Complete::Sign off\r\n|===\r\n";
        for (src, row, focus, selected, survivors) in [
            (
                csv,
                2,
                2,
                "Inspect,Washer\r\n\"Discard, check\",Done,Pin",
                "Inspect\r\nPin",
            ),
            (tsv, 1, 1, "Bolt\tDiscard\tDelete\tWasher", "Washer"),
            (dsv, 2, 1, "Washer::Discard::Drop::End", "End"),
        ] {
            assert!(
                available_actions(src, 1, row, 0)
                    .0
                    .contains(&TableAction::DeleteOnlyRow)
            );
            assert_eq!(
                edit(src, 1, row, 0, TableAction::DeleteOnlyRow),
                Ok((src.replace(selected, survivors), focus, 0))
            );
        }

        let ambiguous = "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tNotes\tAction\r\nA\tKeep\t\tB\tDiscard\tNow\r\n|===\r\n";
        assert!(edit(ambiguous, 1, 2, 0, TableAction::DeleteOnlyRow).is_err());
        assert!(
            !available_actions(ambiguous, 1, 2, 0)
                .0
                .contains(&TableAction::DeleteOnlyRow)
        );

        let linked = csv.replace("Washer", "[[washer]]Washer")
            + "\r\nKeep <<washer,the washer reference>>.\r\n";
        assert_eq!(
            edit(&linked, 1, 2, 0, TableAction::DeleteOnlyRow),
            Err("Deleting the selected row would break a link to “washer”.".into())
        );
    }

    #[test]
    fn structural_table_deletions_protect_surviving_incoming_references() {
        let psv = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n";
        let csv = "[format=csv,cols=2*,options=header]\r\n|===\r\nPart,Notes\r\n[[washer]]Washer,Check twice\r\nBolt,Inspect\r\n|===\r\n";
        for table in [psv, csv] {
            let source = table.to_owned() + "\r\nSee <<washer,the washer instructions>>.\r\n";
            for (action, label) in [
                (TableAction::DeleteRow, "Deleting table rows"),
                (TableAction::DeleteColumn, "Deleting the column"),
            ] {
                assert_eq!(
                    edit(&source, 1, 1, 0, action),
                    Err(format!("{label} would break a link to “washer”."))
                );
                assert!(
                    edit(table, 1, 1, 0, action).is_ok(),
                    "deletion without incoming links remains available"
                );
            }
        }
        let inside_the_deleted_row = psv.replace("Check twice", "See <<washer,this washer>>");
        assert!(edit(&inside_the_deleted_row, 1, 1, 0, TableAction::DeleteRow).is_ok());
        assert!(edit(&inside_the_deleted_row, 1, 1, 0, TableAction::DeleteColumn).is_err());
    }

    #[test]
    fn repairs_authored_paragraph_links_during_an_exact_table_deletion() {
        let psv = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n";
        let csv = "[format=csv,cols=3*,options=header]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Keep spare\",Inspect,[[washer]]Washer\r\n\"Discard, check\",Done,Pin,Hold,Pack\r\n|===\r\n";
        let after = "\r\nSee <<washer,*the washer notes*>> and xref:washer[_the inspection procedure_].\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nRead the updated instructions.\r\n";
        for (table, row, action, removed, kept) in [
            (
                psv,
                1,
                TableAction::DeleteRow,
                "| [[washer]]Washer | Check twice\r\n",
                "",
            ),
            (
                csv,
                2,
                TableAction::DeleteOnlyRow,
                ",[[washer]]Washer\r\n\"Discard, check\",Done,",
                "\r\n",
            ),
        ] {
            let source = table.to_owned() + after;
            let expected = source
                .replace(removed, kept)
                .replace("<<washer,", "<<inspection,")
                .replace("xref:washer[", "xref:inspection[");
            assert_eq!(
                table_removal_destinations(&source, 1, row, 0, action),
                Some(vec!["inspection".into()])
            );
            assert_eq!(
                retarget_and_delete_table_structure(&source, (1, row, 0), action, "inspection"),
                Ok((expected, row, 0))
            );
            assert!(
                retarget_and_delete_table_structure(&source, (1, row, 0), action, "washer")
                    .is_err()
            );

            let uneditable =
                source + "\r\n++++\r\n<a href=\"#washer\">A passthrough reference</a>\r\n++++\r\n";
            assert!(
                retarget_and_delete_table_structure(&uneditable, (1, row, 0), action, "inspection")
                    .is_err()
            );
        }

        let reference_in_another_cell =
            psv.replace("Check twice", "See <<washer,the washer notes>>") + after;
        let document = asciidoc_html5::load_with(&reference_in_another_cell, &preview_options());
        let (draft, row, cell) = edit_geometry(
            &document,
            &reference_in_another_cell,
            1,
            1,
            0,
            TableAction::DeleteColumn,
        )
        .unwrap();
        let expected = draft
            .replace("<<washer,", "<<inspection,")
            .replace("xref:washer[", "xref:inspection[");
        assert_eq!(
            retarget_and_delete_table_structure(
                &reference_in_another_cell,
                (1, 1, 0),
                TableAction::DeleteColumn,
                "inspection"
            ),
            Ok((expected, row, cell))
        );
    }

    #[test]
    fn retargets_table_references_in_authored_structured_labels() {
        let table = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n";
        let text = "\r\n[[washer-guide]]\r\n== <<washer,*Washer procedure*>>\r\n\r\n<<washer,_Washer notes_>>:: Record the check.\r\n\r\n[quote]\r\nRead <<washer,the quoted instructions>>.\r\n\r\n.Check <<washer,the caption instructions>>\r\nKeep this annotated paragraph.\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nRead the updated instructions.\r\n";
        let source = table.to_owned() + text;
        let expected = source
            .replace("| [[washer]]Washer | Check twice\r\n", "")
            .replace("<<washer,", "<<inspection,");
        assert_eq!(
            retarget_and_delete_table_structure(
                &source,
                (1, 1, 0),
                TableAction::DeleteRow,
                "inspection"
            ),
            Ok((expected, 1, 0))
        );
        let generated_heading = source.replace(
            "[[washer-guide]]\r\n== <<washer,*Washer procedure*>>",
            "== <<washer>>",
        );
        assert_eq!(
            retarget_and_delete_table_structure(
                &generated_heading,
                (1, 1, 0),
                TableAction::DeleteRow,
                "inspection"
            ),
            Err("Redirecting a link would change a surviving destination.".into())
        );
    }

    #[test]
    fn repairs_table_captions_without_rewriting_native_data_fields() {
        let source = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n\r\n.Follow <<washer,_the washer guide_>>.\r\n[format=dsv,cols=2*,options=header,separator=\"::\"]\r\n|===\r\nPart::Instructions\r\nPin::Retain in bin\r\n|===\r\n\r\n[[inspection]]\r\n== Inspection\r\n\r\nRead the updated instructions.\r\n";
        let expected = source
            .replace("| [[washer]]Washer | Check twice\r\n", "")
            .replace("<<washer,", "<<inspection,");
        assert_eq!(
            retarget_and_delete_table_structure(
                source,
                (1, 1, 0),
                TableAction::DeleteRow,
                "inspection"
            ),
            Ok((expected, 1, 0))
        );
        let inside_the_data =
            source.replace("Retain in bin", "<<washer,retained washers>>::Hidden tail");
        assert!(
            table_removal_destinations(&inside_the_data, 1, 1, 0, TableAction::DeleteRow).is_none()
        );
    }

    #[test]
    fn retargets_surviving_links_in_other_mapped_table_cells() {
        let selection = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n\r\n";
        let end = "\r\n[[inspection]]\r\n== Inspection\r\n\r\nRead the updated instructions.\r\n";
        let dsv = "[format=dsv,cols=3*,separator=\"::\",options=header]\r\n|===\r\nPart::Notes::Stock\r\nPin::xref:washer[_Washer guide_]::Keep\\:: original\r\n|===\r\n";
        for table in [
            "[cols=3*,options=header]\r\n|===\r\n| Part | Notes | Stock\r\n| Pin | xref:washer[_Washer guide_]  | Keep original\r\n|===\r\n",
            "[format=csv,cols=3*,options=header]\r\n|===\r\nPart,Notes,Stock\r\nPin,\"Read <<washer,_Washer guide_>> and xref:washer[the check]\",\"Keep, original\",Rivet\r\nInspect,Keep nearby\r\n|===\r\n",
            "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tNotes\tStock\r\nPin\t\"Read xref:washer[_Washer guide_]\"\t\"Keep \"\"original\"\"\"\t\t \r\n|===\r\n",
            dsv,
        ] {
            let source = format!("{selection}{table}{end}");
            let expected = source
                .replace("| [[washer]]Washer | Check twice\r\n", "")
                .replace("xref:washer[", "xref:inspection[")
                .replace("<<washer,", "<<inspection,");
            assert_eq!(
                table_removal_destinations(&source, 1, 1, 0, TableAction::DeleteRow),
                Some(vec!["inspection".into()])
            );
            assert_eq!(
                retarget_and_delete_table_structure(
                    &source,
                    (1, 1, 0),
                    TableAction::DeleteRow,
                    "inspection"
                ),
                Ok((expected, 1, 0))
            );
        }

        let protected = format!(
            "{selection}{}{end}",
            dsv.replace("original\r\n", "original::Hidden tail\r\n")
        );
        assert!(table_removal_destinations(&protected, 1, 1, 0, TableAction::DeleteRow).is_none());
    }

    #[test]
    fn escapes_only_the_destination_separator_in_native_dsv_cells() {
        let selection = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n\r\n";
        for (separator, reference, escaped) in [
            (
                ":",
                "<<washer,_Washer guide_>>",
                "<<inspection\\:archive,_Washer guide_>>",
            ),
            (
                "::",
                "xref:washer[_Washer guide_]",
                "xref:inspection\\::archive[_Washer guide_]",
            ),
        ] {
            let target = format!("inspection{separator}archive");
            let data = format!(
                "[format=dsv,cols=3*,options=header,separator=\"{separator}\"]\r\n|===\r\nPart{separator}Notes{separator}Stock\r\nPin{separator}{reference}{separator}Keep\\{separator} original\r\n|===\r\n"
            );
            let end = format!(
                "\r\nRead <<washer,Related instructions>>.\r\n\r\n[[{target}]]\r\n== Inspection\r\n"
            );
            let source = format!("{selection}{data}{end}");
            let expected = source
                .replace("| [[washer]]Washer | Check twice\r\n", "")
                .replace(reference, escaped)
                .replace("<<washer,Related", &format!("<<{target},Related"));
            assert_eq!(
                table_removal_destinations(&source, 1, 1, 0, TableAction::DeleteRow),
                Some(vec![target.clone()])
            );
            assert_eq!(
                retarget_and_delete_table_structure(
                    &source,
                    (1, 1, 0),
                    TableAction::DeleteRow,
                    &target
                ),
                Ok((expected, 1, 0))
            );
        }
    }

    #[test]
    fn retargets_table_references_to_a_surviving_named_paragraph() {
        let source = "[cols=2*,options=header]\r\n|===\r\n| Part | Notes\r\n| [[washer]]Washer | Check twice\r\n| Bolt | Inspect\r\n|===\r\n\r\nRead <<washer,the washer notes>>.\r\n\r\n[[followup]]\r\nKeep the completed inspection log.\r\n";
        let expected = source
            .replace("| [[washer]]Washer | Check twice\r\n", "")
            .replace("<<washer,", "<<followup,");
        assert_eq!(
            table_removal_destinations(source, 1, 1, 0, TableAction::DeleteRow),
            Some(vec!["followup".into()])
        );
        assert_eq!(
            retarget_and_delete_table_structure(
                source,
                (1, 1, 0),
                TableAction::DeleteRow,
                "followup"
            ),
            Ok((expected, 1, 0))
        );
    }

    #[test]
    fn moves_only_a_proven_body_row_across_shared_native_records() {
        let csv = "[format=csv,cols=3*,options=\"header,footer\"]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Keep, label\",Inspect,Washer\r\n\"Check +\r\ntwice\",Done,Pin,Hold,Pack\r\nEnd,Complete,Sign off\r\n|===\r\n";
        let tsv = "[format=tsv,cols=3*,options=\"header,footer\"]\r\n|===\r\nPart\tNotes\tAction\r\nBolt\tCheck\tInspect\tWasher\t\"Keep \"\"label\"\"\"\tDone\t\t \r\nPin\tHold\tPack\r\nEnd\tComplete\tSign off\r\n|===\r\n";
        let dsv = "[format=dsv,cols=3*,separator=\"::\",options=\"header,footer\"]\r\n|===\r\nPart::Notes::Action\r\nBolt::Keep\\:: label::Inspect\r\nWasher::Check::Done::End::Complete::Sign off\r\n|===\r\n";
        for (src, row, original, moved) in [
            (
                csv,
                1,
                "Bolt,\"Keep, label\",Inspect,Washer\r\n\"Check +\r\ntwice\",Done",
                "Washer,\"Check +\r\ntwice\",Done,Bolt\r\n\"Keep, label\",Inspect",
            ),
            (
                tsv,
                2,
                "Washer\t\"Keep \"\"label\"\"\"\tDone\t\t \r\nPin\tHold\tPack",
                "Pin\tHold\tPack\t\t \r\nWasher\t\"Keep \"\"label\"\"\"\tDone",
            ),
            (
                dsv,
                1,
                "Bolt::Keep\\:: label::Inspect\r\nWasher::Check::Done",
                "Washer::Check::Done\r\nBolt::Keep\\:: label::Inspect",
            ),
        ] {
            assert!(
                available_actions(src, 1, row, 0)
                    .0
                    .contains(&TableAction::MoveOnlyRowDown)
            );
            let expected = src.replace(original, moved);
            assert_eq!(
                edit(src, 1, row, 0, TableAction::MoveOnlyRowDown),
                Ok((expected.clone(), row + 1, 0))
            );
            assert_eq!(
                edit(&expected, 1, row + 1, 0, TableAction::MoveOnlyRowUp),
                Ok((src.into(), row, 0))
            );
            assert!(edit(src, 1, 1, 0, TableAction::MoveOnlyRowUp).is_err());
        }

        let ambiguous = "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tNotes\tAction\r\nA\tKeep\t\tB\tDiscard\tNow\r\n|===\r\n";
        assert!(edit(ambiguous, 1, 1, 0, TableAction::MoveOnlyRowDown).is_err());
        assert!(
            !available_actions(ambiguous, 1, 1, 0)
                .0
                .contains(&TableAction::MoveOnlyRowDown)
        );
    }

    #[test]
    fn edits_complete_cells_before_a_separate_unplaced_record() {
        for (src, current, replacement) in [
            (
                "[format=csv,cols=3*,options=header]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Keep, label\",Inspect\r\n\r\nWasher,\"Later, keep\"\r\n|===\r\n",
                "\"Keep, label\"",
                "\"Fit, verify\"",
            ),
            (
                "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tNotes\tAction\r\nBolt\t\"Keep \"\"label\"\"\"\tInspect\r\n\r\nWasher\t\"Later\r\nkeep\"\r\n|===\r\n",
                "\"Keep \"\"label\"\"\"",
                "\"Fit, verify\"",
            ),
            (
                "[format=dsv,cols=3*,separator=\"::\",options=header]\r\n|===\r\nPart::Notes::Action\r\nBolt::Keep\\:: label::Inspect\r\n\r\nWasher::Later\\:: keep\r\n|===\r\n",
                "Keep\\:: label",
                "Fit, verify",
            ),
        ] {
            assert_eq!(cell_projections(src, 1).len(), 6, "{src}");
            assert_eq!(
                replace_cell_text(src, 1, 1, 1, "Fit, verify"),
                Ok(src.replace(current, replacement))
            );
            assert!(available_actions(src, 1, 1, 1).0.is_empty());
            assert_eq!(
                table_range_can_merge(
                    src,
                    TableRange {
                        line: 1,
                        anchor: (1, 1),
                        end: (1, 2)
                    }
                ),
                Some(false)
            );
        }

        let csv = "[format=csv,cols=3*,options=header]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Check twice\",Inspect\r\n\r\nWasher,Keep\r\n|===\r\n";
        assert_eq!(
            insert_data_cell_break(csv, 1, 1, 1, "Check twice", 5),
            Ok(csv.replace("Check twice", "Check +\r\ntwice"))
        );
        let shared_tail = csv.replace("Inspect\r\n\r\nWasher,Keep", "Inspect,Washer,Keep");
        assert!(
            cell_projections(&shared_tail, 1)
                .iter()
                .all(|cell| cell.row == 0)
        );
        assert!(replace_cell_text(&shared_tail, 1, 1, 1, "Fit, verify").is_err());
    }

    #[test]
    fn edits_only_independent_rows_before_a_proven_shared_tail() {
        for (src, current, replacement) in [
            (
                "[format=csv,cols=3*,options=header]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Keep, label\",Inspect\r\n\r\nWasher,Hold,Keep,Spare,\"Later, keep\"\r\n|===\r\n",
                "\"Keep, label\"",
                "\"Fit, verify\"",
            ),
            (
                "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tNotes\tAction\r\nBolt\t\"Keep \"\"label\"\"\"\tInspect\r\n\r\nWasher\tHold\tKeep\tSpare\t\"Later\r\nkeep\"\r\n|===\r\n",
                "\"Keep \"\"label\"\"\"",
                "\"Fit, verify\"",
            ),
            (
                "[format=dsv,cols=3*,options=header,separator=\"::\"]\r\n|===\r\nPart::Notes::Action\r\nBolt::Keep\\:: label::Inspect\r\n\r\nWasher::Hold::Keep::Spare::Later\\:: keep\r\n|===\r\n",
                "Keep\\:: label",
                "Fit, verify",
            ),
        ] {
            assert_eq!(
                cell_projections(src, 1)
                    .iter()
                    .map(|cell| cell.row)
                    .collect::<Vec<_>>(),
                vec![0, 0, 0, 1, 1, 1]
            );
            assert_eq!(
                replace_cell_text(src, 1, 1, 1, "Fit, verify"),
                Ok(src.replace(current, replacement))
            );
            assert!(replace_cell_text(src, 1, 2, 1, "Keep locked").is_err());
            assert!(complete_final_data_row(src, 1).is_ok());
        }
    }

    #[test]
    fn writes_only_complete_rectangles_before_a_proven_shared_tail() {
        let selection = TableRange {
            line: 1,
            anchor: (1, 1),
            end: (1, 2),
        };
        let crossing = TableRange {
            end: (2, 2),
            ..selection
        };
        let clipboard = "[%noheader,cols=2*]\n|===\n| Verified | Ready\n|===";
        for (src, current, pasted, cleared) in [
            (
                "[format=csv,cols=3*,options=header]\r\n|===\r\nPart,Notes,Action\r\nBolt,\"Original\",Inspect\r\n\r\nWasher,Hold,Keep,Spare,\"Later, keep\"\r\n|===\r\n",
                ",\"Original\",Inspect",
                ",\"Verified\",Ready",
                ",\"\",",
            ),
            (
                "[format=tsv,cols=3*,options=header]\r\n|===\r\nPart\tNotes\tAction\r\nBolt\t\"Original\"\tInspect\r\n\r\nWasher\tHold\tKeep\tSpare\t\"Later\r\nkeep\"\r\n|===\r\n",
                "\t\"Original\"\tInspect",
                "\t\"Verified\"\tReady",
                "\t\"\"\t\"\"",
            ),
            (
                "[format=dsv,cols=3*,options=header,separator=\"::\"]\r\n|===\r\nPart::Notes::Action\r\nBolt::Original::Inspect\r\n\r\nWasher::Hold::Keep::Spare::Later\\:: keep\r\n|===\r\n",
                "::Original::Inspect",
                "::Verified::Ready",
                "::::",
            ),
        ] {
            assert_eq!(
                table_range_slots(src, selection),
                Some(vec![vec![Some((1, 1)), Some((1, 2))]])
            );
            assert_eq!(
                paste_table_range(src, (1, 1, 1), Some(selection), clipboard),
                Ok((src.replace(current, pasted), 1, 1))
            );
            assert_eq!(
                edit_table_range(src, selection, TableRangeAction::Clear),
                Ok((src.replace(current, cleared), 1, 1))
            );
            assert!(table_range_cells(src, crossing).is_none());
            assert!(step_table_range(src, selection, "ArrowDown").is_none());
            assert!(paste_table_range(src, (1, 1, 1), Some(crossing), clipboard).is_err());
            assert!(edit_table_range(src, crossing, TableRangeAction::Clear).is_err());
        }
    }

    #[test]
    fn merges_right_and_preserves_surrounding_source_and_inline_markup() {
        let source = "Before.\n\n.Caption\n[cols=\"4*\"]\n|====\n| Left   | *A* | B   | Right  \n| a | b | c | d\n|====\n\nAfter.";
        let (updated, row, cell) = edit(source, 3, 0, 1, TableAction::MergeRight).unwrap();
        assert_eq!((row, cell), (0, 1));
        assert_eq!(updated, source.replace("| *A* | B", "2+| *A* B"));
    }

    #[test]
    fn splits_an_authored_span_in_the_footer_into_blank_cells() {
        let source = "[%header%footer,cols=\"4*\"]\n|===\n| A | B | C | D\n| e | f | g | h\n3+^| *Sum*   | 123\n|===";
        let (updated, row, cell) = edit(source, 1, 2, 0, TableAction::Split).unwrap();
        assert_eq!((row, cell), (2, 0));
        assert_eq!(updated, source.replace("3+^| *Sum*", "^| *Sum* | |"));
    }

    #[test]
    fn moves_body_rows_without_moving_gaps_or_header_and_footer() {
        let source = "[%header%footer,cols=\"2*\"]\r\n|===\r\n| H1 | H2\r\n\r\n| First  \r\n| a\r\n\r\n  \r\n| Second | b\r\n| End | f\r\n|===\r\n";
        let (updated, row, cell) = edit(source, 1, 2, 1, TableAction::MoveRowUp).unwrap();
        assert_eq!((row, cell), (1, 1));
        assert_eq!(
            updated,
            source.replace(
                "| First  \r\n| a\r\n\r\n  \r\n| Second | b",
                "| Second | b\r\n\r\n  \r\n| First  \r\n| a"
            )
        );
        assert_eq!(
            edit(&updated, 1, 1, 1, TableAction::MoveRowDown).unwrap().0,
            source
        );
        assert!(!available(source, 1, 1, 1, TableAction::MoveRowUp));
        assert!(!available(source, 1, 2, 1, TableAction::MoveRowDown));
    }

    #[test]
    fn merges_escaped_cell_separators_and_utf8_without_rewriting_them() {
        let source = "|===\r\n| À | b \\| c | Ω\r\n|===\r\n";
        let (updated, _, _) = edit(source, 1, 0, 0, TableAction::MergeRight).unwrap();
        assert_eq!(updated, "|===\r\n2+| À b \\| c | Ω\r\n|===\r\n");
    }

    #[test]
    fn duplicates_exact_table_rows_without_changing_their_neighbors() {
        let fixtures = [
            (
                "[%header%footer,cols=\"2,1,1\"]",
                "| Part | Measure | Notes",
                "2+| *Bolt*   | Inspect \\| cover  ",
                "| Spare | Two | Keep",
                "| End | Sign | Review",
            ),
            (
                "[%header%footer,cols=\"2*\",format=csv]",
                "Part,Notes",
                "\"*Bolt*\", \"Inspect, cover\"  ",
                "Spare,Keep",
                "End,Review",
            ),
            (
                "[%header%footer,cols=\"2*\",format=tsv]",
                "Part\tNotes",
                "\"*Bolt*\"\t\"Inspect\tcover\"  ",
                "Spare\tKeep",
                "End\tReview",
            ),
            (
                "[%header%footer,cols=\"2*\",format=dsv,separator=\"::\"]",
                "Part::Notes",
                "*Bolt*  ::Inspect\\::cover  ",
                "Spare::Keep",
                "End::Review",
            ),
        ];
        for (metadata, header, row, next, footer) in fixtures {
            let source = format!(
                "{metadata}\r\n|===\r\n{header}\r\n\r\n{row}\r\n{next}\r\n{footer}\r\n|===\r\n\r\nKeep this.  \r\n"
            );
            assert!(!available(&source, 1, 0, 0, TableAction::DuplicateRow));
            assert!(!available(&source, 1, 3, 0, TableAction::DuplicateRow));
            assert_eq!(
                edit(&source, 1, 1, 0, TableAction::DuplicateRow).unwrap(),
                (
                    source.replace(&format!("{row}\r\n"), &format!("{row}\r\n{row}\r\n")),
                    2,
                    0
                )
            );
        }
    }

    #[test]
    fn duplicates_rows_from_shared_records_only_at_verified_insertion_boundaries() {
        let source = "[%header%footer,cols=\"2*\",format=csv]\r\n|===\r\nPart,Notes\r\n\r\n\"*Bolt*\",\"Inspect, cover\",Spare,Keep\r\nEnd,Review\r\n|===\r\n";
        let duplicated = edit(source, 1, 1, 1, TableAction::DuplicateRow).unwrap();
        assert_eq!(
            duplicated,
            (
                source.replace(
                    ",Spare,Keep",
                    "\r\n\"*Bolt*\",\"Inspect, cover\"\r\nSpare,Keep"
                ),
                2,
                1
            )
        );
    }

    #[test]
    fn duplicates_either_owned_psv_row_on_a_shared_physical_line() {
        let upper = "2+^| *Bolt*   | Inspect \\| cover";
        let lower = "| Spare | Two | Keep";
        let source = format!(
            "[%header%footer,cols=\"2,1,1\"]\r\n|===\r\n| Part | Measure | Notes\r\n\r\n{upper}   {lower}  \r\n| End | Sign | Review\r\n|===\r\n"
        );
        for (row, selected) in [(1, upper), (2, lower)] {
            let expected = source.replace(selected, &format!("{selected}   {selected}"));
            assert_eq!(
                edit(&source, 1, row, 0, TableAction::DuplicateRow).unwrap(),
                (expected, row + 1, 0)
            );
        }
    }

    #[test]
    fn duplicates_exactly_adjacent_unstyled_psv_rows() {
        let upper = "|A|B\\|text";
        let lower = "|C|D";
        let source = format!("[%noheader,cols=\"2*\"]\r\n|===\r\n{upper}{lower}\r\n|===\r\n");
        for (row, selected) in [(0, upper), (1, lower)] {
            let expected = source.replace(selected, &selected.repeat(2));
            assert_eq!(
                edit(&source, 1, row, 0, TableAction::DuplicateRow).unwrap(),
                (expected, row + 1, 0)
            );
        }
        let styled = source.replace("|A|", "^|A|");
        assert!(!available(&styled, 1, 0, 0, TableAction::DuplicateRow));
        assert!(!available(&styled, 1, 1, 0, TableAction::DuplicateRow));
    }

    #[test]
    fn duplicates_the_closed_transitive_rowspan_group_from_any_of_its_rows() {
        let group = ".2+^| *Frame*   | Technician | Opening \\| cover  \r\n.2+| *Clamp*    | Middle\r\n| Signed      | Finish  \r\n";
        let source = format!(
            "[%header%footer,cols=\"2,1,1\"]\r\n|===\r\n| Stage | Owner | Status\r\n\r\n{group}\r\n| Next | Keeper | Spare\r\n| End | Sign | Review\r\n|===\r\n"
        );
        let expanded = source.replace(group, &group.repeat(2));
        for (row, cell) in [(1, 0), (2, 0), (3, 1)] {
            assert!(!available(&source, 1, row, cell, TableAction::DuplicateRow));
            assert!(available(
                &source,
                1,
                row,
                cell,
                TableAction::DuplicateRowGroup
            ));
            assert_eq!(
                edit(&source, 1, row, cell, TableAction::DuplicateRowGroup).unwrap(),
                (expanded.clone(), row + 3, cell)
            );
        }
        for row in [0, 4, 5] {
            assert!(!available(
                &source,
                1,
                row,
                0,
                TableAction::DuplicateRowGroup
            ));
        }
        let anchored = source.replace(".2+| *Clamp*", r#".2+| pass:[<a id="clamp"></a>]*Clamp*"#);
        let error = edit(&anchored, 1, 3, 1, TableAction::DuplicateRowGroup).unwrap_err();
        assert!(
            error.contains("duplicate the link target “clamp”"),
            "{error}"
        );
    }

    #[test]
    fn duplicates_a_complete_rowspan_group_sharing_a_physical_line() {
        let group = ".2+| *Group* | One | Open | Two | Close";
        let tail = "| Spare | Next | Last";
        let source = format!(
            "[%header%footer,cols=\"2,1,1\"]\r\n|===\r\n| Stage | Owner | Status\r\n\r\n{group}   {tail}  \r\n| End | Sign | Review\r\n|===\r\n"
        );
        let expected = source.replace(group, &format!("{group}   {group}"));
        assert_eq!(
            edit(&source, 1, 2, 1, TableAction::DuplicateRowGroup).unwrap(),
            (expected, 4, 1)
        );

        let neighboring = "[%header%footer,cols=\"2,1,1\"]\r\n|===\r\n| Stage | Owner | Status\r\n\r\n| Spare | Next | Last   .2+| *Group* | One | Open\r\n| Two | Close\r\n| End | Sign | Review\r\n|===\r\n";
        assert_eq!(
            edit(neighboring, 1, 1, 0, TableAction::DuplicateRow).unwrap(),
            (neighboring.replace(tail, &format!("{tail}   {tail}")), 2, 0)
        );
    }

    #[test]
    fn edits_only_the_proven_paragraph_inside_a_quoted_native_compound_cell() {
        let source = "[format=csv,cols=\"1,a\",options=header]\r\n|===\r\nPart,Instructions\r\n\r\nValve,\"*First detail.*\r\n\r\n* Keep this step.\r\n* Keep the next step.\r\n\r\nLast detail, then continue.\"\r\nTail,\"Other field.\"\r\n|===\r\n";
        for (format, separator) in [("csv", ","), ("tsv", "\t")] {
            let source = source
                .replace("format=csv", &format!("format={format}"))
                .replace("Part,", &format!("Part{separator}"))
                .replace("Valve,", &format!("Valve{separator}"))
                .replace("Tail,", &format!("Tail{separator}"));
            let pointers: Vec<_> = cell_projections(&source, 1)
                .into_iter()
                .filter(|projection| {
                    projection.row == 1 && projection.cell == 1 && projection.list_item.is_none()
                })
                .map(|projection| (projection.source_line, projection.paragraph_line))
                .collect();
            assert_eq!(pointers, [(5, Some(5)), (10, Some(10))]);
            assert_eq!(
                replace_nested_paragraph(&source, 1, 1, 1, 5, "*Confirm, then continue.*").unwrap(),
                source.replace("*First detail.*", "*Confirm, then continue.*")
            );
            assert_eq!(
                replace_nested_paragraph(&source, 1, 1, 1, 10, "Last changed detail.").unwrap(),
                source.replace("Last detail, then continue.", "Last changed detail.")
            );
            assert!(replace_nested_paragraph(&source, 1, 1, 1, 5, "* A new list").is_err());
            assert_eq!(
                replace_nested_paragraph(&source, 1, 1, 1, 5, "\"Test\"").unwrap(),
                source.replace("*First detail.*", "\"\"Test\"\"")
            );
            let escaped = source.replace("Last detail", "Last \"\"quoted\"\" detail");
            let pointers: Vec<_> = cell_projections(&escaped, 1)
                .into_iter()
                .filter(|projection| {
                    projection.row == 1 && projection.cell == 1 && projection.list_item.is_none()
                })
                .map(|projection| (projection.source_line, projection.paragraph_line))
                .collect();
            assert_eq!(pointers, [(5, Some(1)), (10, Some(6))]);
            assert_eq!(
                replace_nested_paragraph(
                    &escaped,
                    1,
                    1,
                    1,
                    10,
                    "Last \"edited\" detail, then continue."
                )
                .unwrap(),
                escaped.replace("quoted", "edited")
            );
            assert_eq!(
                replace_nested_paragraph(&escaped, 1, 1, 1, 10, "Ordinary detail.").unwrap(),
                escaped.replace(
                    "Last \"\"quoted\"\" detail, then continue.",
                    "Ordinary detail."
                )
            );
            assert_eq!(
                replace_nested_paragraph(&escaped, 1, 1, 1, 10, "Last \"\" detail, then continue.")
                    .unwrap_err(),
                CHANGED_STRUCTURE
            );
        }
    }

    #[test]
    fn edits_only_the_principal_text_of_a_compound_data_list_item() {
        for (format, separator, marker, closing) in [
            ("csv", ',', '*', "End with \"\"manual\"\" notes."),
            ("tsv", '\t', '.', "End with manual notes."),
        ] {
            let source = format!(
                "[format={format},cols=\"1,a\",options=header]\r\n|===\r\nPart{separator}Instructions\r\n\r\nValve{separator}\"First detail.\r\n\r\n{marker} First *bolt*.\r\n{marker}{marker} Check the *gasket*.\r\n+\r\nNOTE: Keep this attachment.\r\n\r\n{marker}{marker} Keep the nested sibling.\r\n{marker} Keep the final step.\r\n\r\n{closing}\"\r\nTail{separator}\"Other field.\"\r\n|===\r\n"
            );
            let projection = cell_projections(&source, 1)
                .into_iter()
                .find(|entry| entry.source == "Check the *gasket*.")
                .unwrap();
            assert_eq!(projection.source_line, 8);
            assert!(matches!(
                projection.list_item,
                Some(CompoundListPosition {
                    index: 0,
                    siblings: 2
                })
            ));
            assert_eq!(
                replace_nested_paragraph(&source, 1, 1, 1, 8, "Check the *\"spacer\"*.").unwrap(),
                source.replace("*gasket*", "*\"\"spacer\"\"*")
            );
            assert!(replace_nested_paragraph(&source, 1, 1, 1, 8, "").is_err());
            assert!(replace_nested_paragraph(&source, 1, 1, 1, 8, "One line\nTwo lines").is_err());
            if marker == '*' {
                assert!(replace_nested_paragraph(&source, 1, 1, 1, 8, "[x] Checked").is_err());
            }
        }
    }

    #[test]
    fn splits_a_compound_data_list_item_after_its_attachments() {
        for (format, separator, marker, closing) in [
            ("csv", ',', '*', "End with \"\"manual\"\" notes."),
            ("tsv", '\t', '.', "End with manual notes."),
        ] {
            let source = format!(
                "[format={format},cols=\"1,a\",options=header]\r\n|===\r\nPart{separator}Instructions\r\n\r\nValve{separator}\"First detail.\r\n\r\n{marker} First *bolt*.\r\n{marker}{marker} Check the *front* panel.\r\n+\r\n[NOTE]\r\n====\r\nKeep this attachment.\r\n====\r\n{marker}{marker} Keep the nested sibling.\r\n{marker} Keep the final step.\r\n\r\n{closing}\"\r\nTail{separator}\"Other field.\"\r\n|===\r\n"
            );
            let visible = "Check the *front* panel.";
            let sibling = format!("{marker}{marker} Keep the nested sibling.");
            let split = split_compound_data_list_item(
                &source,
                1,
                (1, 1),
                8,
                visible,
                "Check the *front*",
                " panel.",
            )
            .unwrap();
            assert_eq!(
                split.source,
                source
                    .replace(visible, "Check the *front*")
                    .replace(&sibling, &format!("{marker}{marker} panel.\r\n{sibling}"),)
            );
            assert_eq!(split.focus_line, Some(14));
            assert!(!split.select_new_item);

            let inserted =
                split_compound_data_list_item(&source, 1, (1, 1), 8, visible, visible, "").unwrap();
            assert_eq!(
                inserted.source,
                source.replace(&sibling, &format!("{marker}{marker} New item\r\n{sibling}"))
            );
            assert_eq!(inserted.focus_line, Some(14));
            assert!(inserted.select_new_item);
            assert!(
                split_compound_data_list_item(&source, 1, (1, 1), 8, "Wrong item", visible, "")
                    .is_err()
            );
        }
    }

    #[test]
    fn a_single_line_compound_field_inherits_its_own_record_ending_when_split() {
        let source = "[format=csv,cols=\"1,a,1\",options=header]\r\n|===\r\nPart,Instructions,Status\r\n\r\nValve,\"* First panel.\",Retain this field\r\nTail,\"Other field.\",Ready\r\n|===\r\n";
        let split =
            split_compound_data_list_item(source, 1, (1, 1), 5, "First panel.", "First", " panel.")
                .unwrap();
        assert_eq!(
            split.source,
            source.replace("* First panel.", "* First\r\n* panel.")
        );
        assert_eq!(split.focus_line, Some(6));
    }

    #[test]
    fn organizes_list_items_and_their_attachments_inside_a_compound_data_field() {
        use crate::list_edit::ListAction;

        for (format, separator, marker) in [("csv", ',', '*'), ("tsv", '\t', '.')] {
            let first = format!("{marker}{marker} Keep the first sibling.\r\n");
            let selected = format!(
                "{marker}{marker} Inspect the *valve*.\r\n+\r\nNOTE: Retain the \"\"torque\"\" notice.\r\n"
            );
            let source = format!(
                "[format={format},cols=\"1,a\",options=header]\r\n|===\r\nPart{separator}Instructions\r\n\r\nValve{separator}\"First detail.\r\n\r\n{marker} First *bolt*.\r\n{first}{selected}{marker}{marker} Keep the final sibling.\r\n{marker} Finish the procedure.\r\n\r\nEnd of the field.\"\r\nTail{separator}\"Other field.\"\r\n|===\r\n"
            );
            let visible = "Inspect the *valve*.";
            let moved =
                organize_compound_data_list_item(&source, 1, (1, 1), 9, visible, ListAction::Up)
                    .unwrap();
            assert_eq!(
                moved.source,
                source.replace(&format!("{first}{selected}"), &format!("{selected}{first}"))
            );
            assert_eq!(moved.focus_line, Some(8));
            let returned = organize_compound_data_list_item(
                &moved.source,
                1,
                (1, 1),
                8,
                visible,
                ListAction::Down,
            )
            .unwrap();
            assert_eq!(returned.source, source);
            let deleted = organize_compound_data_list_item(
                &moved.source,
                1,
                (1, 1),
                8,
                visible,
                ListAction::Delete,
            )
            .unwrap();
            assert_eq!(deleted.source, moved.source.replace(&selected, ""));
            assert_eq!(deleted.focus_line, Some(8));

            let inserted = organize_compound_data_list_item(
                &source,
                1,
                (1, 1),
                9,
                visible,
                ListAction::InsertBefore,
            )
            .unwrap();
            assert_eq!(
                inserted.source,
                source.replace(
                    &selected,
                    &format!("{marker}{marker} New item\r\n{selected}")
                )
            );
            assert!(inserted.select_new_item);

            let anchored = format!("anchor:linked-check[]{visible}");
            let linked = format!(
                "See <<linked-check,inspection>>.\r\n\r\n{}",
                source.replace(visible, &anchored)
            );
            let error = organize_compound_data_list_item(
                &linked,
                3,
                (1, 1),
                11,
                &anchored,
                ListAction::Delete,
            )
            .err()
            .expect("the surrounding reference protects the selected item");
            assert!(error.contains("points to “linked-check”"), "{error}");
        }
    }

    #[test]
    fn writes_and_clears_an_empty_quoted_compound_cell_in_place() {
        use crate::list_edit::ListAction;

        for (format, separator) in [("csv", ','), ("tsv", '\t')] {
            let record = format!("Valve{separator}\"\"{separator}Retain this status");
            let source = format!(
                "[format={format},cols=\"1,a,1\",options=header]\r\n|===\r\nPart{separator}Instructions{separator}Status\r\n\r\n{record}\r\nTail{separator}\"Other field.\"{separator}Done\r\n|===\r\n"
            );
            let field = |value| {
                source.replace(
                    &record,
                    &format!("Valve{separator}\"{value}\"{separator}Retain this status"),
                )
            };
            assert!(cell_projections(&source, 1).iter().any(|entry| {
                entry.row == 1 && entry.cell == 1 && entry.source_line == 5 && entry.empty_compound
            }));
            let written = replace_nested_paragraph(&source, 1, 1, 1, 5, "Check \"seal\".").unwrap();
            assert_eq!(written, field("Check \"\"seal\"\"."));
            assert_eq!(
                replace_nested_paragraph(&written, 1, 1, 1, 5, "").unwrap(),
                source
            );
            assert!(replace_nested_paragraph(&source, 1, 1, 1, 5, "* Unrequested list").is_err());
            let linked = format!(
                "See <<field-anchor,check>>.\r\n\r\n{}",
                field("anchor:field-anchor[]Check here."),
            );
            let error = replace_nested_paragraph(&linked, 3, 1, 1, 7, "").unwrap_err();
            assert!(error.contains("points to “field-anchor”"), "{error}");

            let had_list = field("* Only item.");
            let deleted = organize_compound_data_list_item(
                &had_list,
                1,
                (1, 1),
                5,
                "Only item.",
                ListAction::Delete,
            )
            .unwrap();
            assert_eq!(deleted.source, source);
            assert_eq!(deleted.focus_line, None);
            assert_eq!(
                replace_nested_paragraph(&deleted.source, 1, 1, 1, 5, "Ready now.").unwrap(),
                field("Ready now.")
            );
        }
    }

    #[test]
    fn appends_a_paragraph_and_two_distinct_lists_to_a_native_compound_field() {
        for (format, separator, marker) in [("csv", ',', '*'), ("tsv", '\t', '.')] {
            let record =
                format!("Valve{separator}\"Check the \"\"mark\"\".\"{separator}Keep this status");
            let source = format!(
                "[format={format},cols=\"1,2a,1\",options=header]\r\n|===\r\nPart{separator}Instructions{separator}Status\r\n\r\n{record}\r\nTail{separator}\"Other field.\"{separator}Done\r\n|===\r\n"
            );
            let field = |value: &str| {
                source.replace(
                    &record,
                    &format!("Valve{separator}\"{value}\"{separator}Keep this status"),
                )
            };
            assert!(matches!(
                cell_block_insertion_mode(&source, 1, 1, 1),
                Some(CellBlockInsertionMode::QuotedData)
            ));
            assert!(cell_block_insertion_mode(&source, 1, 1, 2).is_none());
            let paragraph = "Check the \"\"mark\"\".\r\n\r\nConfirm \"\"manual\"\" settings.";
            let (changed, focus) =
                append_quoted_cell_block(&source, 1, (1, 1), "Confirm \"manual\" settings.")
                    .unwrap();
            assert_eq!(changed, field(paragraph));
            assert_eq!(focus, 7);

            let list = format!(
                "{paragraph}\r\n\r\n{marker} First item.\r\n{marker} Second \"\"entry\"\"."
            );
            let (changed, focus) = append_quoted_cell_block(
                &changed,
                1,
                (1, 1),
                &format!("{marker} First item.\n{marker} Second \"entry\"."),
            )
            .unwrap();
            assert_eq!(changed, field(&list));
            assert_eq!(focus, 9);
            let (changed, focus) =
                append_quoted_cell_block(&changed, 1, (1, 1), &format!("{marker} Separate item."))
                    .unwrap();
            assert_eq!(
                changed,
                field(&format!("{list}\r\n\r\n[]\r\n{marker} Separate item."))
            );
            assert_eq!(focus, 13);
            assert!(append_quoted_cell_block(&changed, 1, (1, 1), "One.\n\nTwo.").is_err());
            let empty = field("");
            assert_eq!(
                append_quoted_cell_block(&empty, 1, (1, 1), "New paragraph.").unwrap(),
                (field("New paragraph."), 5)
            );
        }
    }

    #[test]
    fn appends_and_edits_structured_blocks_in_quoted_fields() {
        use crate::authoring::BlockKind::*;

        for (format, sep, initial) in [("csv", ',', "First \"\"line\"\"."), ("tsv", '\t', "")] {
            let field = |value: &str| {
                format!(
                    "[format={format},cols=\"1,2a,1\",options=header]\r\n|===\r\nPart{sep}Instructions{sep}Status\r\n\r\nValve{sep}\"{value}\"{sep}Keep\r\nTail{sep}\"Other field.\"{sep}Done\r\n|===\r\n\r\nOutside.  \r\n"
                )
            };
            let source = field(initial);
            for kind in [
                Note,
                Tip,
                Important,
                Caution,
                Warning,
                Quote,
                Example,
                Collapsible,
                Sidebar,
                Open,
            ] {
                let text = if format == "csv" {
                    "Keep \"label\"."
                } else {
                    "Keep label."
                };
                let body = format!("{text}\n\nRead this line.");
                let block = kind.block("Handling", "Operator", &body).unwrap();
                let gap = if initial.is_empty() { "" } else { "\r\n\r\n" };
                let encoded = block.replace('"', "\"\"").replace('\n', "\r\n");
                let expected = field(&format!("{initial}{gap}{encoded}"));
                let (written, focus) = append_quoted_cell_block(&source, 1, (1, 1), &block)
                    .unwrap_or_else(|error| panic!("{format} {}: {error}", kind.label()));
                assert_eq!(written, expected);
                let line = expected
                    .lines()
                    .position(|line| line.starts_with("Keep "))
                    .unwrap()
                    + 1;
                assert_eq!(focus, line);
                let texts = cell_projections(&written, 1);
                let title = texts
                    .iter()
                    .find(|entry| matches!(entry.quoted_text, Some(QuotedCellText::Title { .. })))
                    .unwrap();
                assert_eq!(title.source, "Handling");
                let retitled = replace_nested_paragraph(
                    &written,
                    1,
                    1,
                    1,
                    title.source_line,
                    "Handling \"assembly\"",
                )
                .unwrap();
                assert_eq!(
                    retitled,
                    expected.replace(".Handling", ".Handling \"\"assembly\"\"")
                );
                assert!(
                    texts
                        .iter()
                        .any(|entry| entry.source_line == line && entry.source == text)
                );
                assert!(texts.iter().any(
                    |entry| entry.source_line == line + 2 && entry.source == "Read this line."
                ));
                let changed =
                    replace_nested_paragraph(&written, 1, 1, 1, line, "Retain \"seal\".").unwrap();
                assert_eq!(
                    changed,
                    expected.replace(&text.replace('"', "\"\""), "Retain \"\"seal\"\".")
                );
                assert!(replace_nested_paragraph(&written, 1, 1, 1, line, "====").is_err());
            }
        }
    }

    #[test]
    fn edits_only_the_body_of_compact_admonitions_in_native_quoted_fields() {
        for (format, sep, word) in [("csv", ',', "\"\"threads\"\""), ("tsv", '\t', "threads")] {
            let source = format!(
                "[format={format},cols=\"1,3a,1\",options=noheader]\r\n|===\r\nValve{sep}\"Opening.\r\n\r\n.Handling\r\nNOTE:  Inspect the {word}.\r\n\r\n[TIP]\r\nCheck twice.\r\n\r\nWARNING: Keep clear.\r\n\r\nClosing.\"{sep}Keep\r\n|===\r\n"
            );
            let notes = cell_projections(&source, 1)
                .into_iter()
                .filter(|text| matches!(text.quoted_text, Some(QuotedCellText::CompactAdmonition)))
                .collect::<Vec<_>>();
            assert_eq!(
                notes
                    .iter()
                    .map(|text| text.source_line)
                    .collect::<Vec<_>>(),
                [6, 9, 11]
            );
            assert_eq!(
                notes[0].source,
                format!("Inspect the {}.", word.replace("\"\"", "\""))
            );
            assert_eq!(notes[1].source, "Check twice.");
            assert_eq!(notes[2].source, "Keep clear.");
            let edited =
                replace_nested_paragraph(&source, 1, 0, 1, 6, "Inspect the \"seal\".").unwrap();
            assert_eq!(edited, source.replace(word, "\"\"seal\"\""));
            let updated = replace_nested_paragraph(&edited, 1, 0, 1, 9, "Check again.").unwrap();
            assert_eq!(updated, edited.replace("Check twice.", "Check again."));
            let warning = replace_nested_paragraph(&updated, 1, 0, 1, 11, "Stay clear.").unwrap();
            assert_eq!(warning, updated.replace("Keep clear.", "Stay clear."));
            assert!(replace_nested_paragraph(&warning, 1, 0, 1, 11, "").is_err());
        }
    }

    #[test]
    fn splits_and_joins_nested_admonition_text_without_crossing_the_field_boundary() {
        use QuotedParagraphAction::{Join, Split};
        let source = "[format=csv,cols=\"1,2a,1\",options=noheader]\r\n|===\r\nValve,\"[TIP]\r\n====\r\nFirst \"\"mark\"\".\r\n\r\nRead this line.\r\n====\r\n\r\nOutside note.\",Keep\r\n|===\r\n";
        let (split, line) = edit_quoted_cell_paragraph(
            source,
            1,
            (0, 1),
            7,
            "Read this line.",
            Split {
                before: "Read",
                after: "this line.",
            },
        )
        .unwrap();
        assert_eq!(line, 9);
        assert_eq!(split, source.replace("Read this", "Read\r\n\r\nthis"));
        let (joined, line) =
            edit_quoted_cell_paragraph(&split, 1, (0, 1), 7, "Read", Join { second_line: 9 })
                .unwrap();
        assert_eq!(line, 7);
        assert_eq!(joined, source.replace("Read this", "Read\r\nthis"));
        assert!(
            edit_quoted_cell_paragraph(
                source,
                1,
                (0, 1),
                7,
                "Read this line.",
                Join { second_line: 10 }
            )
            .is_err()
        );
    }

    #[test]
    fn reorganizes_physical_blocks_in_native_quoted_fields_and_preserves_links() {
        use CellBlockAction::*;
        for (format, sep) in [("csv", ','), ("tsv", '\t')] {
            let field = |value: &str| {
                format!(
                    "[format={format},cols=\"1,a,1\",options=noheader]\r\n|===\r\nValve{sep}\"{value}\"{sep}Keep\r\nTail{sep}\"Other field.\"{sep}Done\r\n|===\r\n"
                )
            };
            let first = "First \"\"mark\"\".";
            let note = ".Handling\r\n[NOTE]\r\n====\r\nKeep the \"\"label\"\".\r\n====";
            let list = "* First step.\r\n* Second step.";
            let source = field(&format!("{first}\r\n\r\n{note}\r\n\r\n{list}"));
            let choices = cell_blocks(&source, 1, 0, 1);
            assert_eq!(choices.len(), 3);
            assert_eq!(choices[1].label, "Handling");
            let change = |source: &str, index, action| {
                edit_cell_block(source, 1, 0, 1, index, action).unwrap()
            };
            let moved = change(&source, 1, MoveUp);
            assert_eq!(
                moved,
                field(&format!("{note}\r\n\r\n{first}\r\n\r\n{list}"))
            );
            assert_eq!(change(&moved, 0, MoveDown), source);
            let deleted = field(&format!("{first}\r\n\r\n{list}"));
            assert_eq!(change(&moved, 0, Delete), deleted);
            assert_eq!(change(&source, 1, Delete), deleted);
            assert_eq!(change(&field(note), 0, Delete), field(""));
            let linked = format!(
                "See <<check,inspection>>.\r\n\r\n{}",
                source.replace("Keep the", "anchor:check[]Keep the")
            );
            let error = edit_cell_block(&linked, 3, 0, 1, 1, Delete).unwrap_err();
            assert!(error.contains("points to “check”"), "{error}");
        }
    }

    #[test]
    fn splits_and_joins_quoted_compound_paragraphs_without_moving_other_fields() {
        use QuotedParagraphAction::{Join, Split};
        for (format, separator) in [("csv", ','), ("tsv", '\t')] {
            let source = format!(
                "[format={format},cols=\"1,2a,1\",options=header]\r\n|===\r\nPart{separator}Instructions{separator}Status\r\n\r\nValve{separator}\"Inspect the \"\"valve\"\". *First second*\r\n\r\n[.small]\nKeep this paragraph.\r\n\r\n* Keep this list.\"{separator}Report\r\nTail{separator}\"Other field.\"{separator}Done\r\n|===\r\n\r\nKeep this.  \r\n"
            );
            let split = source.replace("*First second*", "*First*\r\n\r\n*second*");
            assert_eq!(
                edit_quoted_cell_paragraph(
                    &source,
                    1,
                    (1, 1),
                    5,
                    "Inspect the \"valve\". *First second*",
                    Split {
                        before: "Inspect the \"valve\". *First*",
                        after: "*second*"
                    },
                )
                .unwrap(),
                (split.clone(), 7),
            );
            assert_eq!(
                edit_quoted_cell_paragraph(
                    &split,
                    1,
                    (1, 1),
                    5,
                    "Inspect the \"valve\". *First*",
                    Join { second_line: 7 },
                )
                .unwrap(),
                (
                    split.replace("*First*\r\n\r\n*second*", "*First*\r\n*second*"),
                    5
                ),
            );
            assert!(
                edit_quoted_cell_paragraph(
                    &split,
                    1,
                    (1, 1),
                    7,
                    "*second*",
                    Join { second_line: 10 },
                )
                .is_err()
            );

            let source = source.replace(
                "\r\n\r\n[.small]\nKeep this paragraph.\r\n\r\n* Keep this list.",
                "",
            );
            let split = source.replace("*First second*", "*First*\r\n\r\n*second*");
            assert_eq!(
                edit_quoted_cell_paragraph(
                    &source,
                    1,
                    (1, 1),
                    5,
                    "Inspect the \"valve\". *First second*",
                    Split {
                        before: "Inspect the \"valve\". *First*",
                        after: "*second*"
                    },
                )
                .unwrap(),
                (split, 7),
            );
        }
    }

    #[test]
    fn preserves_nonvisual_padding_in_quoted_compound_paragraphs() {
        for (format, separator) in [("csv", ','), ("tsv", '\t')] {
            let source = format!(
                "[format={format},cols=\"1,2a,1\",options=header]\r\n|===\r\nPart{separator}Instructions{separator}Status\r\n\r\nValve{separator}\"Inspect the \"\"valve\"\".  \r\nThen proceed.\r\n\r\nKeep this paragraph.\"{separator}Report\r\nTail{separator}\"Other field.\"{separator}Done\r\n|===\r\n\r\nKeep this.  \r\n"
            );
            let projections = cell_projections(&source, 1);
            assert!(projections.iter().any(|cell| {
                cell.source_line == 5 && cell.source == "Inspect the \"valve\".  \nThen proceed."
            }));
            assert_eq!(
                replace_nested_paragraph(
                    &source,
                    1,
                    1,
                    1,
                    5,
                    "Inspect the \"valve\".  \nNow proceed.",
                )
                .unwrap(),
                source.replace("Then proceed.", "Now proceed."),
            );
            let literal = source.replace(
                "Inspect the \"\"valve\"\".  \r\nThen proceed.",
                "....\r\nExact literal padding.  \r\n....",
            );
            assert!(cell_projections(&literal, 1).is_empty());
        }
    }

    #[test]
    fn duplicates_independent_columns_and_connected_records_in_place() {
        let body = "[format=csv,cols=\"1,2,1\",options=\"header,footer\"]\r\n|===\r\nPart,Check,Status\r\nValve,\"*Gauge*\"\r\nPass,Bolt,\"Inspect, label\",Keep\r\nEnd,Done,Sign\r\n|===\r\n";
        let expected = body
            .replace("1,2,1", "1,2,2,1")
            .replace("Check,", "Check,Check,")
            .replace("\"*Gauge*\"", "\"*Gauge*\",\"*Gauge*\"")
            .replace("\"Inspect, label\"", "\"Inspect, label\",\"Inspect, label\"")
            .replace("Done,", "Done,Done,");
        assert_eq!(
            edit(body, 1, 1, 1, TableAction::DuplicateColumn).unwrap(),
            (expected, 1, 2)
        );
        let shared = "Valve,\"*Gauge*\"\r\nPass,Bolt,\"Inspect, label\",Keep\r\n";
        assert_eq!(
            edit(body, 1, 2, 1, TableAction::DuplicateRowGroup).unwrap(),
            (body.replace(shared, &shared.repeat(2)), 4, 1)
        );
        assert!(!available(body, 1, 0, 0, TableAction::DuplicateRowGroup));
        assert!(!available(body, 1, 3, 0, TableAction::DuplicateRowGroup));
        let psv = "[cols=\"1,2,1\",options=noheader]\n|===\n| Part | *Gauge* | Pass\n| Bolt | Keep | Done\n|===\n";
        let duplicated = psv
            .replace("1,2,1", "1,2,2,1")
            .replace("*Gauge*", "*Gauge* | *Gauge*")
            .replace("Keep", "Keep | Keep");
        assert_eq!(
            edit(psv, 1, 0, 1, TableAction::DuplicateColumn).unwrap(),
            (duplicated, 0, 2)
        );
    }

    #[test]
    fn edits_simple_fields_and_moves_rows_beside_quoted_asciidoc_cells() {
        for (format, sep) in [("csv", ','), ("tsv", '\t')] {
            let first = format!("*Valve*{sep}\"Read the \"\"scale\"\".\r\n\r\n* First step.\r\n* Next step.\"{sep}Test\r\n");
            let second = format!("Pin{sep}\"Other field.\"{sep}Keep\r\n");
            let src = format!(
                "[format={format},cols=\"1,2a,1\",options=header]\r\n|===\r\nPart{sep}Details{sep}Action\r\n\r\n{first}{second}|===\r\n"
            );
            let mapped = cell_projections(&src, 1);
            assert!(mapped.iter().any(|field| field.source == "*Valve*"));
            assert!(mapped.iter().any(|field| field.source == "Next step."));
            assert_eq!(
                replace_cell_text(&src, 1, 1, 0, "*Meter*").unwrap(),
                src.replace("*Valve*", "*Meter*")
            );
            assert!(replace_cell_text(&src, 1, 1, 1, "Overwrite").is_err());
            assert_eq!(
                edit(&src, 1, 1, 2, TableAction::MoveRowDown).unwrap(),
                (src.replace(&format!("{first}{second}"), &format!("{second}{first}")), 2, 2)
            );
        }
    }

    #[test]
    fn duplicates_the_complete_horizontal_span_group_with_vertical_coverage() {
        let body = "[%header%footer,cols=\"1,2,1,3,1\"]\r\n|===\r\n| A | B | C | D | E\r\n\r\n| A1 2.2+^| *BC*   | D1   | E1\r\n| A2 | D2   | E2\r\n| A3 | B3 2+^| *CD*   | E3\r\n| End | XB | XC | XD | Keep\r\n|===\r\n\r\nKeep this.  \r\n";
        let expected = body
            .replace("cols=\"1,2,1,3,1\"", "cols=\"1,2,1,3,2,1,3,1\"")
            .replace("| A | B | C | D | E", "| A | B | C | D | B | C | D | E")
            .replace(
                "2.2+^| *BC*   | D1   | E1",
                "2.2+^| *BC*   | D1   2.2+^| *BC*   | D1   | E1",
            )
            .replace("| D2   | E2", "| D2   | D2   | E2")
            .replace(
                "| B3 2+^| *CD*   | E3",
                "| B3 2+^| *CD*   | B3 2+^| *CD*   | E3",
            )
            .replace(
                "| XB | XC | XD | Keep",
                "| XB | XC | XD | XB | XC | XD | Keep",
            );
        assert_eq!(
            edit(body, 1, 2, 1, TableAction::DuplicateColumnGroup).unwrap(),
            (expected.clone(), 2, 2)
        );
        assert!(!available(body, 1, 2, 0, TableAction::DuplicateColumnGroup));
        let anchored = body.replace("| D2", "| anchor:column-reading[]D2")
            .replace("| B3", "| xref:column-reading[B3]");
        let anchored_copy = expected
            .replace("| D2   | D2", "| anchor:column-reading[]D2   | anchor:column-reading-copy[]D2")
            .replacen("| B3", "| xref:column-reading[B3]", 1)
            .replace("| B3", "| xref:column-reading-copy[B3]");
        assert_eq!(
            edit(&anchored, 1, 2, 1, TableAction::DuplicateColumnGroup).unwrap(),
            (anchored_copy, 2, 2)
        );
    }

    #[test]
    fn duplicate_column_keeps_incoming_links_and_chooses_an_unused_anchor() {
        let source = "Read <<reading,original>>.\r\n\r\n[%noheader,cols=\"1,2,1\"]\r\n|===\r\n| A | anchor:reading[]Dial | [[reading-copy]]Existing\r\n| B | xref:reading[Check] | xref:reading[Outside]\r\n|===\r\n";
        let expected = source.replace("1,2,1", "1,2,2,1")
            .replace("[]Dial", "[]Dial | anchor:reading-copy-2[]Dial")
            .replace("[Check]", "[Check] | xref:reading-copy-2[Check]");
        assert_eq!(edit(source, 3, 0, 1, TableAction::DuplicateColumn).unwrap(), (expected, 0, 2));
        let opaque = source.replace("anchor:reading[]", "pass:[<a id=\"reading\"></a>]");
        assert!(
            edit(&opaque, 3, 0, 1, TableAction::DuplicateColumn)
                .unwrap_err()
                .contains("duplicate the link target “reading”")
        );
    }

    #[test]
    fn duplicates_literal_inline_anchors_and_only_retargets_links_in_the_copy() {
        let row = "| anchor:inspection[Inspection detail] *Bolt*. <<washer,_see washer_>> and link:#inspection[self].  \r\n| [[washer,Washer detail]] Washer. xref:inspection[check bolt] and xref:washer[]. https://example.invalid/parts#inspection[External].\r\n";
        let copy = "| anchor:inspection-copy-2[Inspection detail] *Bolt*. <<washer-copy,_see washer_>> and link:#inspection-copy-2[self].  \r\n| [[washer-copy,Washer detail]] Washer. xref:inspection-copy-2[check bolt] and xref:washer-copy[]. https://example.invalid/parts#inspection[External].\r\n";
        let source = format!(
            "[[inspection-copy]]\r\n== Existing bookmark\r\n\r\nRead xref:inspection[_original bolt_] and xref:washer[original washer].  \r\n\r\n[%header,cols=\"2,1\"]\r\n|===\r\n| Procedure | Notes\r\n\r\n{row}| Keep xref:inspection[original row].\r\n| Keep <<washer,original detail>>.\r\n|===\r\n"
        );
        let expected = source.replace(row, &format!("{row}{copy}"));
        assert_eq!(
            edit(&source, 6, 1, 0, TableAction::DuplicateRow).unwrap(),
            (expected, 2, 0)
        );
        let raw = source.replace(
            "link:#inspection[self]",
            r##"pass:[<a href="#inspection">Raw link</a>]"##,
        );
        assert!(
            edit(&raw, 6, 1, 0, TableAction::DuplicateRow)
                .unwrap_err()
                .contains("A link in the copied row could not be redirected safely")
        );
        let computed = format!(
            "= Copy row\r\n:target-anchor: inspection\r\n\r\n{}",
            source.replace("link:#inspection[self]", "xref:{target-anchor}[self]")
        );
        assert!(
            edit(&computed, 9, 1, 0, TableAction::DuplicateRow)
                .unwrap_err()
                .contains("A link in the copied row could not be redirected safely")
        );
    }

    #[test]
    fn duplicates_anchors_and_internal_links_across_a_closed_psv_span_group() {
        let group = ".2+^| anchor:frame[Frame detail] *Frame*. <<clamp,inspect clamp>> | Technician | Opening\r\n.2+| [[clamp,Clamp detail]] *Clamp*. xref:frame[inspect frame] | Middle\r\n| Signed | Finish\r\n";
        let copy = ".2+^| anchor:frame-copy[Frame detail] *Frame*. <<clamp-copy,inspect clamp>> | Technician | Opening\r\n.2+| [[clamp-copy,Clamp detail]] *Clamp*. xref:frame-copy[inspect frame] | Middle\r\n| Signed | Finish\r\n";
        let source = format!(
            "xref:frame[original frame] and xref:clamp[original clamp].\r\n\r\n[%header%footer,cols=\"2,1,1\"]\r\n|===\r\n| Stage | Owner | Status\r\n\r\n{group}\r\n| End | Sign | Review\r\n|===\r\n"
        );
        let expected = source.replace(group, &format!("{group}{copy}"));
        assert_eq!(
            edit(&source, 3, 3, 1, TableAction::DuplicateRowGroup).unwrap(),
            (expected, 6, 1)
        );
    }

    #[test]
    fn duplicates_anchored_data_fields_and_redirects_only_links_inside_each_copy() {
        let rows = |format: &str, body: &str| format!(
            "Read xref:inspection[Original].\r\n\r\n[%noheader,cols=2*,format={format}]\r\n|===\r\n{body}\r\n|===\r\n"
        );
        for (format, body, action, focus) in [
            ("csv", "anchor:inspection[]Bolt,\"<<inspection,Check>>\"", TableAction::DuplicateRow, 1),
            ("dsv", "[[inspection]]Bolt:Notes:Keep:<<inspection,Check>>", TableAction::DuplicateRowGroup, 2),
        ] {
            let source = rows(format, body);
            let copy = body.replace("inspection", "inspection-copy");
            let expected = rows(format, &format!("{body}\r\n{copy}"));
            assert_eq!(edit(&source, 3, 0, 0, action).unwrap(), (expected, focus, 0));
        }

        let body = "\"[[inspection,First dial]]Bolt\"\tNotes\r\n\"<<inspection,Check>>\"\txref:inspection[Outside]";
        let source = rows("tsv", body);
        let expected = rows("tsv", &body
            .replace("Bolt\"\t", "Bolt\"\t\"[[inspection-copy,First dial]]Bolt\"\t")
            .replace("Check>>\"\t", "Check>>\"\t\"<<inspection-copy,Check>>\"\t"))
            .replace("cols=2*", "cols=\"1,1,1\"");
        assert_eq!(
            edit(&source, 3, 0, 0, TableAction::DuplicateColumn).unwrap(),
            (expected, 0, 1)
        );
    }

    #[test]
    fn guards_duplicate_anchor_ids_and_vertical_spans_when_copying_rows() {
        for (metadata, row) in [
            (
                "[%noheader,cols=\"2*\"]",
                r#"| pass:[<a id="inspection"></a>]Bolt | Notes"#,
            ),
            (
                "[%noheader,cols=\"2*\",format=csv]",
                "pass:[<a id='inspection'></a>]Bolt,Notes",
            ),
        ] {
            let source = format!(
                "xref:inspection[Inspect first]\r\n\r\n{metadata}\r\n|===\r\n{row}\r\n|===\r\n"
            );
            let error = edit(&source, 3, 0, 0, TableAction::DuplicateRow).unwrap_err();
            assert!(
                error.contains("duplicate the link target “inspection”"),
                "{error}"
            );
        }
        let spanned =
            "[%noheader,cols=\"2*\"]\r\n|===\r\n.2+| Group | Step\r\n| Finish\r\n|===\r\n";
        for row in [0, 1] {
            assert!(!available(spanned, 1, row, 0, TableAction::DuplicateRow));
            assert!(
                edit(spanned, 1, row, 0, TableAction::DuplicateRow)
                    .unwrap_err()
                    .contains("shares a merged cell")
            );
        }
    }

    #[test]
    fn makes_repeated_psv_cells_independent_across_rows() {
        let source = "Before.  \r\n\r\n[%header%footer,cols=\"2,1,1\"]\r\n|====\r\n| Group | Step | State\r\n\r\n| A | B\r\n3*^| *Inspect* \\| check   \r\n| D\r\n| End | Sign | Review\r\n|====\r\n\r\nAfter.  \r\n";
        let original = "3*^| *Inspect* \\| check   \r\n";
        let explicit = "^| *Inspect* \\| check   \r\n".repeat(3);
        let expanded = make_repeated_cells_independent(source, 3).unwrap();
        assert_eq!(expanded, source.replace(original, &explicit));
        assert_eq!(cell_projections(&expanded, 3).len(), 12);
    }

    #[test]
    fn makes_nested_custom_separator_clones_independent_without_touching_the_outer_cell() {
        let source = "[%noheader,cols=\"2*\"]\r\n|===\r\na| Outer.\r\n\r\n[%noheader,cols=\"3*\",separator=¦]\r\n!===\r\n2*>¦ *Øriginal* \\¦ text   ¦ Neighbor\r\n1*¦ Other ¦ First ¦ Last\r\n!===\r\n\r\nOuter end.\r\n\r\n| Keep outer neighbor\r\n|===\r\n";
        let expanded = make_repeated_cells_independent(source, 5).unwrap();
        assert_eq!(
            expanded,
            source
                .replace(
                    "2*>¦ *Øriginal* \\¦ text   ",
                    &">¦ *Øriginal* \\¦ text   ".repeat(2)
                )
                .replace("1*¦ Other", "¦ Other")
        );
        assert_eq!(cell_projections(&expanded, 5).len(), 6);
    }

    #[test]
    fn protects_repetitions_with_unplaced_cells() {
        let source = "[%noheader,cols=\"2*\"]\r\n|===\r\n3*| Text\r\n|===\r\n";
        assert!(make_repeated_cells_independent(source, 1).is_none());
    }

    #[test]
    fn refuses_duplicated_cells_row_spans_and_opaque_selected_cells() {
        let with_row_span = "[cols=\"2*\"]\n|===\n.2+| A | B\n| C\n|===\n";
        let duplicated = "[cols=\"3*\"]\n|===\n2*| A | B\n|===\n";
        let nested = "[cols=\"2*\"]\n|===\na| *A* | B\n|===\n";
        for source in [with_row_span, duplicated, nested] {
            assert!(!available(source, 1, 0, 0, TableAction::MergeRight));
            assert!(edit(source, 1, 0, 0, TableAction::MergeRight).is_err());
        }
    }

    #[test]
    fn moves_unspanned_rows_with_independent_boundaries_on_one_source_line() {
        let source = "[%noheader,cols=\"2*\"]\n|===\n| A | B | C | D\n|===\n";
        assert_eq!(
            edit(source, 1, 0, 0, TableAction::MoveRowDown).unwrap(),
            (source.replace("| A | B | C | D", "| C | D | A | B"), 1, 0)
        );
    }

    #[test]
    fn protects_a_packed_row_boundary_where_a_moved_span_would_become_text() {
        let source = "[%header%footer,cols=\"2,1,1\"]\r\n|====\r\n| Group | Step | State\r\n\r\n2.2+^m| Alpha   | Open  | Close\u{a0}| Beta .2+^| Held | Check | Store | Note\r\n\r\n| Tail | Shell | Wipe\r\n| End | Sign | Review\r\n|====\r\n";
        assert_eq!(cell_projections(source, 1).len(), 17);
        assert!(!available(source, 1, 2, 0, TableAction::MoveRowDown));
        assert!(edit(source, 1, 2, 0, TableAction::MoveRowDown).is_err());
    }

    #[test]
    fn adds_only_the_gap_needed_to_introduce_a_span() {
        let source = "|===\n|A|B|C|D\n|===\n";
        assert_eq!(
            edit(source, 1, 0, 1, TableAction::MergeRight).unwrap().0,
            "|===\n|A 2+|B C|D\n|===\n"
        );
    }

    #[test]
    fn preserves_multiline_cell_text_and_custom_separators() {
        let source = "[cols=\"3*\",separator=¦]\r\n|===\r\n¦ A\r\ntext ¦ B ¦ C\r\n|===\r\n";
        let (updated, _, _) = edit(source, 1, 0, 0, TableAction::MergeRight).unwrap();
        assert_eq!(
            updated,
            source.replace("¦ A\r\ntext ¦ B", "2+¦ A\r\ntext B")
        );
    }

    #[test]
    fn edits_and_inserts_a_row_in_an_imported_tab_prefixed_nested_table() {
        let source = "[cols=2*,options=noheader]\r\n|===\r\na| Outer introduction.\r\n\r\n.Nested components\r\n[cols=2*,options=header,separator=\\t]\r\n!===\r\n\tComponent\tReading\r\n\r\n\t*Bracket*\tKeep this cell\r\n\tWasher\tInspect the surface\r\n!===\r\n\r\nOuter closing note.\r\n\r\n| Outer neighbor.\r\n|===\r\n";
        let changed = replace_cell_text(source, 5, 1, 0, "*Clamp*").unwrap();
        assert_eq!(changed, source.replace("*Bracket*", "*Clamp*"));
        let (inserted, row, cell) = edit(&changed, 5, 1, 0, TableAction::InsertRowAfter).unwrap();
        assert_eq!((row, cell), (2, 0));
        assert_eq!(inserted, changed.replace("\tWasher", "\t \t\r\n\tWasher"));
        let first = replace_cell_text(&inserted, 5, row, cell, "Spacer").unwrap();
        let written = replace_cell_text(&first, 5, row, cell + 1, "Check access").unwrap();
        assert_eq!(
            written,
            inserted.replace("\t \t\r\n", "\tSpacer \tCheck access\r\n")
        );
    }

    #[test]
    fn existing_span_can_be_extended_and_split_with_all_text_kept() {
        let source =
            "[%header,cols=\"4*\"]\n|===\n2+| First | *Second* | Last\n|a |b |c |d\n|===\n";
        let (merged, _, _) = edit(source, 1, 0, 0, TableAction::MergeRight).unwrap();
        assert!(merged.contains("3+| First *Second* | Last"));
        let doc = asciidoc_html5::load_with(&merged, &preview_options());
        let html = asciidoc_html5::convert_document_with(&doc, &preview_options());
        assert!(
            html.contains("colspan=\"3\">First <strong>Second</strong></th>"),
            "{html}"
        );
        assert!(html.contains("<thead>"));

        let (split, _, _) = edit(&merged, 1, 0, 0, TableAction::Split).unwrap();
        assert!(split.contains("| First *Second* | | | Last"));
    }
}
