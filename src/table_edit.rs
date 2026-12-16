//! Verified metadata edits for a table. Cell and delimiter bytes stay in place.

use std::sync::LazyLock;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{
        Block, BlockSelector, ColumnStyle, FindBlocks, HorizontalAlignment, IsBlock, TableBlock,
        TableRow, VerticalAlignment,
    },
};
use regex::Regex;

use crate::{
    render::{SourceLocations, preview_options},
    source::{self, LineRange},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TableProperties {
    pub(crate) caption: String,
    pub(crate) header: bool,
    pub(crate) footer: bool,
    pub(crate) stripes: String,
    pub(crate) column_widths: Option<String>,
    pub(crate) frame: String,
    pub(crate) grid: String,
    pub(crate) position: String,
    pub(crate) width: Option<usize>,
    pub(crate) autowidth: bool,
    pub(crate) caption_prefix: Option<String>,
    pub(crate) pagination: String,
    pub(crate) columns: Option<Vec<ColumnFormatting>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ColumnFormatting {
    pub(crate) horizontal: String,
    pub(crate) vertical: String,
    pub(crate) style: String,
    pub(crate) width: usize,
    /// The column's explicit `~` width. Table-wide autowidth is separate.
    pub(crate) autowidth: bool,
}

pub(crate) fn read(src: &str, line: usize) -> Option<TableProperties> {
    let document = asciidoc_html5::load_with(src, &preview_options());
    let (table, lines) = located_table(&document, src, line)?;
    let (_, metadata, _) = table_source(src, lines)?;
    Some(properties(table, metadata))
}

pub(crate) fn apply(
    src: &str,
    line: usize,
    requested: &TableProperties,
) -> Result<(String, usize), String> {
    let options = preview_options();
    let document = asciidoc_html5::load_with(src, &options);
    let unmapped = "This table could not be located safely in the original document.";
    let (table, range) = located_table(&document, src, line).ok_or(unmapped)?;
    let (before, metadata, rest) = table_source(src, range).ok_or(unmapped)?;
    let original = properties(table, metadata);
    let mut desired = requested.clone();
    desired.caption = desired.caption.trim().to_owned();
    desired.stripes = desired.stripes.trim().to_owned();
    desired.frame = desired.frame.trim().to_owned();
    desired.grid = desired.grid.trim().to_owned();
    desired.position = desired.position.trim().to_owned();
    desired.column_widths = desired.column_widths.as_deref().map(normalize_widths);
    validate(&original, &desired, table.columns().len())?;
    let columns_form_changed = original.columns != desired.columns;
    let columns = column_edit(&original, &mut desired, table.columns().len())?;
    if original == desired {
        return Ok((src.to_owned(), range.start));
    }

    let edited_metadata = edit_metadata(metadata, rest, &original, &desired, columns.as_ref())?;
    let updated = format!("{before}{edited_metadata}{rest}");
    let reparsed = asciidoc_html5::load_with(&updated, &options);
    let (check, updated_range) = located_table(&reparsed, &updated, range.start).ok_or(unmapped)?;
    let found = properties(check, &edited_metadata);
    // The per-column editor owns the authored spec. The earlier width field is a
    // convenience projection for callers that work with ratios alone.
    if columns_form_changed || original.autowidth != desired.autowidth {
        desired.column_widths = found.column_widths.clone();
    }
    if check.id() != table.id()
        || check.data_format() != table.data_format()
        || check.columns().len() != table.columns().len()
        || !same_cells(table, check)
        || !same_unedited_properties(table, check, &original, &desired, columns.is_some())
        || found != desired
    {
        return Err(
            "These settings would change the table's structure or did not render as selected."
                .into(),
        );
    }
    Ok((updated, updated_range.start))
}

fn located_table<'a>(
    document: &'a Document<'_>,
    src: &str,
    line: usize,
) -> Option<(&'a TableBlock<'a>, LineRange)> {
    let locations = SourceLocations::new(document, src);
    let selector = BlockSelector::new().traverse_documents(true);
    let mut matches = document.find_blocks(&selector).filter_map(|block| {
        let Block::Table(table) = block else {
            return None;
        };
        let span = table.span();
        let range = locations.range(span)?;
        (span.col() == 1 && range.start == line).then_some((table, range))
    });
    let selected = matches.next()?;
    matches.next().is_none().then_some(selected)
}

fn table_source(src: &str, lines: LineRange) -> Option<(&str, &str, &str)> {
    let mut source_lines = src.split_inclusive('\n');
    let start = source_lines
        .by_ref()
        .take(lines.start - 1)
        .map(str::len)
        .sum::<usize>();
    let span: Vec<_> = source_lines.take(lines.line_count()).collect();
    let opener = span
        .iter()
        .position(|line| is_table_delimiter(line.trim_end()))?;
    if opener + 1 >= span.len() || span[opener].trim_end() != span.last()?.trim_end() {
        return None;
    }
    let body_start = start + span[..opener].iter().map(|line| line.len()).sum::<usize>();
    Some((&src[..start], &src[start..body_start], &src[body_start..]))
}

fn is_table_delimiter(line: &str) -> bool {
    line.len() >= 4
        && matches!(line.as_bytes()[0], b'|' | b'!' | b',' | b':')
        && line.as_bytes()[1..].iter().all(|&byte| byte == b'=')
}

fn properties(table: &TableBlock<'_>, metadata: &str) -> TableProperties {
    let attributes = table.attrlist();
    let named = |name| Some(attributes?.named_attribute(name)?.value());
    let stripes = attributes
        .and_then(|a| {
            a.named_attribute("stripes")
                .map(|stripes| stripes.value())
                .or_else(|| {
                    a.roles()
                        .into_iter()
                        .find_map(|role| role.strip_prefix("stripes-"))
                })
        })
        .unwrap_or_default()
        .to_owned();
    let autowidth = table.is_autowidth();
    let column_widths = if autowidth {
        None
    } else {
        match attributes.and_then(|a| a.named_attribute("cols")) {
            Some(cols)
                if metadata_column_expression(metadata)
                    || !positive_widths(cols.value(), table.columns().len()) =>
            {
                None
            }
            Some(cols) => Some(normalize_widths(cols.value())),
            None => Some(String::new()),
        }
    };
    let caption = metadata
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix('.'))
        .or_else(|| {
            attributes?
                .named_attribute("title")
                .map(|title| title.value())
        })
        .unwrap_or_default()
        .trim()
        .to_owned();
    let options = attributes.map(|attrs| attrs.options()).unwrap_or_default();
    let pagination = match (
        options.contains(&"breakable"),
        options.contains(&"unbreakable"),
    ) {
        (false, false) => "",
        (true, false) => "breakable",
        (false, true) => "unbreakable",
        (true, true) => "conflicting",
    };
    TableProperties {
        caption,
        header: table.header_row().is_some(),
        footer: table.footer_row().is_some(),
        stripes,
        column_widths,
        frame: match named("frame").unwrap_or_default() {
            "topbot" => "ends",
            value => value,
        }
        .to_owned(),
        grid: named("grid").unwrap_or_default().to_owned(),
        position: match named("float") {
            Some("left") => "float-left",
            Some("right") => "float-right",
            _ => attributes
                .and_then(|attrs| attrs.roles().into_iter().find(|role| position_role(role)))
                .unwrap_or_default(),
        }
        .to_owned(),
        width: table.width(),
        autowidth,
        caption_prefix: named("caption").map(str::to_owned),
        pagination: pagination.into(),
        columns: read_columns(table, metadata, named("cols")),
    }
}

const H_ALIGN: &[(&str, &str)] = &[("left", ""), ("center", "^"), ("right", ">")];
const V_ALIGN: &[(&str, &str)] = &[("top", ""), ("middle", ".^"), ("bottom", ".>")];
const STYLES: &[(&str, &str)] = &[
    ("default", ""),
    ("asciidoc", "a"),
    ("emphasis", "e"),
    ("header", "h"),
    ("literal", "l"),
    ("monospace", "m"),
    ("strong", "s"),
];

fn read_columns(
    table: &TableBlock<'_>,
    metadata: &str,
    authored: Option<&str>,
) -> Option<Vec<ColumnFormatting>> {
    if metadata_column_expression(metadata) {
        return None;
    }
    let widths = authored_autowidths(authored.unwrap_or_default(), table.columns().len())?;
    table
        .columns()
        .iter()
        .zip(widths)
        .map(|(column, autowidth)| {
            if column.is_autowidth() != (autowidth || table.is_autowidth()) {
                return None;
            }
            Some(ColumnFormatting {
                horizontal: match column.h_align() {
                    HorizontalAlignment::Left => "left",
                    HorizontalAlignment::Center => "center",
                    HorizontalAlignment::Right => "right",
                }
                .into(),
                vertical: match column.v_align() {
                    VerticalAlignment::Top => "top",
                    VerticalAlignment::Middle => "middle",
                    VerticalAlignment::Bottom => "bottom",
                }
                .into(),
                style: match column.style() {
                    ColumnStyle::Default => "default",
                    ColumnStyle::AsciiDoc => "asciidoc",
                    ColumnStyle::Emphasis => "emphasis",
                    ColumnStyle::Header => "header",
                    ColumnStyle::Literal => "literal",
                    ColumnStyle::Monospace => "monospace",
                    ColumnStyle::Strong => "strong",
                }
                .into(),
                width: column.width(),
                autowidth,
            })
        })
        .collect()
}

fn authored_autowidths(specification: &str, count: usize) -> Option<Vec<bool>> {
    static SPEC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?<repeat>[0-9]+)\*)?[<>^]?(?:\.[<>^])?(?<width>[0-9]+|~)?[adehlms]?$")
            .expect("valid column specifier grammar")
    });
    let specification: String = specification
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if specification.is_empty() || specification.parse::<usize>() == Ok(count) {
        return Some(vec![false; count]);
    }
    let separator = if specification.contains(',') {
        ','
    } else {
        ';'
    };
    let mut widths = Vec::new();
    for spec in specification.split(separator) {
        let pieces = SPEC.captures(spec)?;
        let repeat = match pieces.name("repeat") {
            Some(value) => value.as_str().parse::<usize>().ok()?,
            None => 1,
        };
        if repeat == 0 || repeat > count - widths.len() {
            return None;
        }
        let width = pieces.name("width").map(|value| value.as_str());
        if let Some(width) = width.filter(|width| *width != "~")
            && width
                .parse::<usize>()
                .ok()
                .filter(|value| *value > 0)
                .is_none()
        {
            return None;
        }
        widths.extend(std::iter::repeat_n(width == Some("~"), repeat));
    }
    (widths.len() == count).then_some(widths)
}

/// Keeps each authored column specifier with its original column during a
/// structural edit. A column with no previous index has the default format.
pub(crate) fn reshape_column_metadata(
    metadata: &str,
    count: usize,
    order: &[Option<usize>],
) -> Option<String> {
    let mut previous = None;
    for line in metadata.lines().filter_map(attribute_contents) {
        for field in split_attributes(line)? {
            if let Some(("cols", raw)) = named_field(field)
                && previous.replace(raw).is_some()
            {
                return None;
            }
        }
    }
    let Some(raw) = previous else {
        return Some(metadata.to_owned());
    };
    let specification: String = unquote(raw)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    authored_autowidths(&specification, count)?;
    let mut columns = Vec::new();
    if specification.is_empty() || specification.parse::<usize>() == Ok(count) {
        columns.resize(count, "1");
    } else {
        let separator = if specification.contains(',') {
            ','
        } else {
            ';'
        };
        for spec in specification.split(separator) {
            let (repeat, spec) = if let Some((repeat, spec)) = spec.split_once('*') {
                (repeat.parse::<usize>().ok()?, spec)
            } else {
                (1, spec)
            };
            columns.extend(std::iter::repeat_n(
                if spec.is_empty() { "1" } else { spec },
                repeat,
            ));
        }
    }
    let mut updated = Vec::with_capacity(order.len());
    for column in order {
        updated.push(match column {
            Some(index) => *columns.get(*index)?,
            None => "1",
        });
    }
    let mut value = updated.join(",");
    if updated.len() == 1 && value.bytes().all(|byte| byte.is_ascii_digit()) {
        value = format!("1*{value}");
    }
    let offset = raw.as_ptr() as usize - metadata.as_ptr() as usize;
    let mut result = metadata.to_owned();
    result.replace_range(offset..offset + raw.len(), &format!("\"{value}\""));
    Some(result)
}

/// A pipe-separated table keeps its existing properties apart from the two
/// fields that identify its original data layout.
pub(crate) fn without_data_layout(metadata: &str) -> Option<String> {
    let mut result = String::new();
    for raw in metadata.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let Some(contents) = attribute_contents(line) else {
            result.push_str(raw);
            continue;
        };
        let fields = split_attributes(contents)?;
        let kept: Vec<_> = fields
            .iter()
            .copied()
            .filter(|field| !matches!(named_field(field), Some(("format" | "separator", _))))
            .collect();
        if kept.len() == fields.len() {
            result.push_str(raw);
        } else if !kept.is_empty() {
            let leading = line.len() - line.trim_start().len();
            let trailing = &line[line.trim_end().len()..];
            result.push_str(&format!(
                "{}[{}]{trailing}{}",
                &line[..leading],
                kept.join(",").trim_start(),
                &raw[line.len()..]
            ));
        }
    }
    Some(result)
}

/// A pending replacement of the named `cols` value. No value removes the attribute.
struct ColumnEdit(Option<String>);

fn column_edit(
    original: &TableProperties,
    desired: &mut TableProperties,
    count: usize,
) -> Result<Option<ColumnEdit>, String> {
    if original.columns != desired.columns {
        let columns = desired
            .columns
            .as_mut()
            .filter(|columns| original.columns.is_some() && columns.len() == count)
            .ok_or("These column specifiers could not be edited safely.")?;
        let mut authored = Vec::new();
        for column in columns {
            let operator = |options: &'static [(&'static str, &'static str)], value: &str| {
                options
                    .iter()
                    .find_map(|&(name, operator)| (name == value).then_some(operator))
                    .ok_or("Choose a known column format.")
            };
            let horizontal = operator(H_ALIGN, &column.horizontal)?;
            let vertical = operator(V_ALIGN, &column.vertical)?;
            let style = operator(STYLES, &column.style)?;
            let width = if column.autowidth {
                column.width = 1;
                "~".into()
            } else if column.width > 0 {
                column.width.to_string()
            } else {
                return Err("Column width must be a positive number.".into());
            };
            authored.push(format!("{horizontal}{vertical}{width}{style}"));
        }
        let mut value = authored.join(",");
        if count == 1 && value.bytes().all(|byte| byte.is_ascii_digit()) {
            // A bare integer declares a column count in existing documents.
            value = format!("1*{value}");
        }
        return Ok(Some(ColumnEdit(Some(value))));
    }
    if original.column_widths != desired.column_widths {
        let widths = desired.column_widths.as_deref().unwrap_or_default();
        let Some(columns) = desired.columns.as_mut() else {
            return Err("These column widths could not be edited safely.".into());
        };
        let requested_widths = widths
            .split(',')
            .map(|width| width.parse::<usize>().unwrap_or(1));
        for (column, width) in columns
            .iter_mut()
            .zip(requested_widths.chain(std::iter::repeat(1)))
        {
            column.width = width;
        }
        return Ok(Some(ColumnEdit(
            (!widths.is_empty()).then(|| widths.to_owned()),
        )));
    }
    Ok(None)
}

fn metadata_column_expression(metadata: &str) -> bool {
    metadata
        .lines()
        .filter_map(attribute_contents)
        .any(|attrs| {
            split_attributes(attrs).is_some_and(|parts| {
                parts.into_iter().any(|part| {
                    named_field(part)
                        .is_some_and(|(key, value)| key == "cols" && value.contains('{'))
                })
            })
        })
}

fn normalize_widths(widths: &str) -> String {
    widths
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(",")
}

fn positive_widths(widths: &str, columns: usize) -> bool {
    let mut widths = widths.split(',').map(str::trim);
    widths.clone().count() == columns
        && widths.all(|width| {
            width.bytes().all(|byte| byte.is_ascii_digit())
                && width.parse::<u32>().is_ok_and(|width| width > 0)
        })
}

fn validate(
    original: &TableProperties,
    desired: &TableProperties,
    columns: usize,
) -> Result<(), String> {
    if desired.caption.contains(['\n', '\r']) {
        return Err("A table caption needs to fit on one line.".into());
    }
    if desired.stripes != original.stripes
        && !matches!(
            desired.stripes.as_str(),
            "" | "none" | "even" | "odd" | "all" | "hover"
        )
    {
        return Err("Choose a row shading style from the list.".into());
    }
    if original.columns == desired.columns
        && desired.column_widths != original.column_widths
        && (original.column_widths.is_none()
            || !desired
                .column_widths
                .as_deref()
                .is_some_and(|widths| widths.is_empty() || positive_widths(widths, columns)))
    {
        return Err(format!(
            "Enter {columns} positive column proportions separated by commas."
        ));
    }
    if desired.frame != original.frame
        && !matches!(
            desired.frame.as_str(),
            "" | "all" | "ends" | "sides" | "none"
        )
    {
        return Err("Choose an outside border style from the list.".into());
    }
    if desired.grid != original.grid
        && !matches!(desired.grid.as_str(), "" | "all" | "rows" | "cols" | "none")
    {
        return Err("Choose an inside border style from the list.".into());
    }
    if desired.pagination != original.pagination
        && !matches!(
            desired.pagination.as_str(),
            "" | "breakable" | "unbreakable"
        )
    {
        return Err("Choose a PDF pagination option from the list.".into());
    }
    if desired.position != original.position
        && !matches!(
            desired.position.as_str(),
            "" | "left" | "center" | "right" | "float-left" | "float-right"
        )
    {
        return Err("Choose a table position from the list.".into());
    }
    if desired
        .width
        .is_some_and(|width| !(1..=100).contains(&width))
    {
        return Err("Table width must be between 1% and 100%.".into());
    }
    if (desired.position != original.position || desired.width != original.width)
        && desired.position.starts_with("float-")
        && !desired.width.is_some_and(|width| width < 100)
    {
        return Err("Set a table width below 100% to let text wrap beside it in HTML.".into());
    }
    if desired
        .caption_prefix
        .as_deref()
        .is_some_and(|prefix| prefix.contains(['\n', '\r']))
    {
        return Err("A table caption prefix needs to fit on one line.".into());
    }
    Ok(())
}

fn same_cells(original: &TableBlock<'_>, edited: &TableBlock<'_>) -> bool {
    fn rows<'a>(table: &'a TableBlock<'a>) -> impl Iterator<Item = &'a TableRow<'a>> {
        table
            .header_row()
            .into_iter()
            .chain(table.body_rows())
            .chain(table.footer_row())
    }
    let original_rows = rows(original);
    let edited_rows = rows(edited);
    let row_count = |table: &TableBlock<'_>| {
        table.body_rows().len()
            + usize::from(table.header_row().is_some())
            + usize::from(table.footer_row().is_some())
    };
    row_count(original) == row_count(edited)
        && original_rows.zip(edited_rows).all(|(original, edited)| {
            original.cells().len() == edited.cells().len()
                && original.cells().iter().zip(edited.cells()).all(|(a, b)| {
                    a.span().data() == b.span().data()
                        && a.colspan() == b.colspan()
                        && a.rowspan() == b.rowspan()
                })
        })
}

fn same_unedited_properties(
    original: &TableBlock<'_>,
    edited: &TableBlock<'_>,
    before: &TableProperties,
    after: &TableProperties,
    columns_edited: bool,
) -> bool {
    fn named<'a>(table: &'a TableBlock<'a>) -> impl Iterator<Item = (&'a str, &'a str)> {
        table
            .attrlist()
            .into_iter()
            .flat_map(|attributes| attributes.attributes())
            .filter_map(|attr| Some((attr.name()?, attr.value())))
    }

    fn options<'a>(table: &'a TableBlock<'a>) -> impl Iterator<Item = &'a str> {
        table
            .attrlist()
            .into_iter()
            .flat_map(|attributes| attributes.options())
    }

    let unrelated = |&(name, _): &(&str, &str)| !match name {
        "opts" | "options" | "role" => true,
        "cols" => columns_edited,
        "stripes" => before.stripes != after.stripes,
        "title" => before.caption != after.caption,
        "caption" => before.caption_prefix != after.caption_prefix,
        "frame" => before.frame != after.frame,
        "grid" => before.grid != after.grid,
        "width" => before.width != after.width,
        "float" => before.position != after.position,
        _ => false,
    };
    let unedited_option = |&option: &&str| !match option {
        "header" | "noheader" => before.header != after.header,
        "footer" => before.footer != after.footer,
        "autowidth" => before.autowidth != after.autowidth,
        "breakable" | "unbreakable" => before.pagination != after.pagination,
        _ => false,
    };
    let unedited_role = |&role: &&str| {
        !(before.stripes != after.stripes && stripe_role(role)
            || before.position != after.position && position_role(role))
    };
    let original_roles = original
        .attrlist()
        .into_iter()
        .flat_map(|attributes| attributes.roles());
    let edited_roles = edited
        .attrlist()
        .into_iter()
        .flat_map(|attributes| attributes.roles());
    original.declared_style() == edited.declared_style()
        && named(original)
            .filter(unrelated)
            .eq(named(edited).filter(unrelated))
        && options(original)
            .filter(unedited_option)
            .eq(options(edited).filter(unedited_option))
        && original_roles
            .filter(unedited_role)
            .eq(edited_roles.filter(unedited_role))
}

fn edit_metadata(
    metadata: &str,
    rest: &str,
    original: &TableProperties,
    desired: &TableProperties,
    columns: Option<&ColumnEdit>,
) -> Result<String, String> {
    let crlf = rest
        .split_inclusive('\n')
        .next()
        .is_some_and(|line| line.ends_with("\r\n"));
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut lines = Vec::new();
    let mut pending = Vec::new();
    if original.header != desired.header {
        pending.push(if desired.header { "header" } else { "noheader" });
    }
    if !original.footer && desired.footer {
        pending.push("footer");
    }
    if !original.autowidth && desired.autowidth {
        pending.push("autowidth");
    }
    let change_pagination = original.pagination != desired.pagination;
    let remove_flag = |flag: &str| {
        (original.header != desired.header && matches!(flag, "header" | "noheader"))
            || (original.footer != desired.footer && flag == "footer")
            || (original.autowidth != desired.autowidth && flag == "autowidth")
            || (change_pagination && matches!(flag, "breakable" | "unbreakable"))
    };
    let change_title = original.caption != desired.caption;
    let change_stripes = original.stripes != desired.stripes;
    let change_position = original.position != desired.position;
    let mut desired_role =
        (change_position && position_role(&desired.position)).then_some(desired.position.as_str());
    let remove_role =
        |role: &str| change_stripes && stripe_role(role) || change_position && position_role(role);
    let change_options = original.header != desired.header
        || original.footer != desired.footer
        || original.autowidth != desired.autowidth
        || change_pagination;
    let mut named = Vec::<(&str, Option<String>)>::new();
    if change_stripes {
        named.push(("stripes", optional_literal(&desired.stripes)));
    }
    if let Some(ColumnEdit(value)) = columns {
        named.push(("cols", value.as_ref().map(|value| format!("\"{value}\""))));
    }
    if original.frame != desired.frame {
        named.push(("frame", optional_literal(&desired.frame)));
    }
    if original.grid != desired.grid {
        named.push(("grid", optional_literal(&desired.grid)));
    }
    if original.width != desired.width {
        named.push(("width", desired.width.map(|width| format!("{width}%"))));
    }
    if change_position {
        named.push((
            "float",
            desired.position.strip_prefix("float-").map(str::to_owned),
        ));
    }
    if original.caption_prefix != desired.caption_prefix {
        let value = desired.caption_prefix.as_deref().map(quote_attribute);
        named.push(("caption", value));
    }
    let mut title_written = false;

    for raw in metadata.split_inclusive('\n').rev() {
        let line = raw.trim_end_matches(['\r', '\n']);
        let ending = &raw[line.len()..];
        if change_title && line.starts_with('.') {
            if !title_written && !desired.caption.is_empty() {
                lines.push(format!("{}{ending}", source::as_title(&desired.caption)));
                title_written = true;
            }
            continue;
        }
        let Some(contents) = attribute_contents(line) else {
            lines.push(raw.to_owned());
            continue;
        };
        let fields =
            split_attributes(contents).ok_or("Could not read the table's attribute list.")?;
        let mut edited = Vec::new();
        for (index, field) in fields.into_iter().enumerate() {
            if let Some((key, raw_value)) = named_field(field) {
                if let Some((_, value)) = named.iter_mut().find(|(name, _)| key == *name) {
                    if let Some(value) = value.take() {
                        edited.push(replace_value(field, raw_value, &value));
                    }
                    continue;
                }
                let value = unquote(raw_value);
                match key {
                    "title" if change_title => continue,
                    "options" | "opts" if change_options => {
                        let mut flags: Vec<_> = value
                            .split(',')
                            .filter(|flag| !remove_flag(flag.trim()))
                            .collect();
                        let original_len = value.split(',').count();
                        if flags.len() != original_len || !pending.is_empty() {
                            flags.retain(|flag| !flag.trim().is_empty());
                            flags.append(&mut pending);
                            if !flags.is_empty() {
                                let remaining = flags.join(",");
                                let replacement = if change_pagination && value != raw_value {
                                    let quote = &raw_value[..1];
                                    format!("{quote}{remaining}{quote}")
                                } else {
                                    format!("\"{remaining}\"")
                                };
                                edited.push(replace_value(field, raw_value, &replacement));
                            }
                            continue;
                        }
                    }
                    "role" if change_stripes || change_position => {
                        let mut roles: Vec<_> = value
                            .split_whitespace()
                            .filter(|role| !remove_role(role))
                            .collect();
                        if roles.len() != value.split_whitespace().count() || desired_role.is_some()
                        {
                            roles.extend(desired_role.take());
                            if !roles.is_empty() {
                                edited.push(replace_value(
                                    field,
                                    raw_value,
                                    &format!("\"{}\"", roles.join(" ")),
                                ));
                            }
                            continue;
                        }
                    }
                    _ => {}
                }
            } else if index == 0 && (change_options || change_stripes || change_position) {
                let trimmed = strip_shorthand(field, |kind, value| {
                    (kind == '%' && remove_flag(value)) || (kind == '.' && remove_role(value))
                });
                if !trimmed.trim().is_empty() {
                    edited.push(trimmed);
                } else if !field.trim().is_empty() {
                    continue;
                } else {
                    edited.push(field.to_owned());
                }
                continue;
            }
            edited.push(field.to_owned());
        }
        let attributes = edited.join(",");
        if !attributes.trim().is_empty() {
            let leading = line.len() - line.trim_start().len();
            let trailing = &line[line.trim_end().len()..];
            // Removing the first attribute may move a separator's padding
            // behind the opening bracket, where AsciiDoc disallows it.
            let attributes = attributes.trim_start();
            lines.push(format!(
                "{}[{attributes}]{trailing}{ending}",
                &line[..leading]
            ));
        } else if contents.trim().is_empty() {
            lines.push(raw.to_owned());
        }
    }

    let mut additions = Vec::new();
    let mut shorthand = desired_role
        .map(|role| format!(".{role}"))
        .unwrap_or_default();
    if change_pagination && !desired.pagination.is_empty() {
        // A separate option keeps the existing named option list in its
        // original form when setting pagination for the first time.
        shorthand.push('%');
        shorthand.push_str(&desired.pagination);
    }
    if !shorthand.is_empty() {
        additions.push(shorthand);
    }
    if !pending.is_empty() {
        additions.push(format!("options=\"{}\"", pending.join(",")));
    }
    additions.extend(
        named
            .into_iter()
            .filter_map(|(name, value)| Some(format!("{name}={}", value?))),
    );

    let mut result = String::new();
    if change_title && !title_written && !desired.caption.is_empty() {
        result.push_str(&source::as_title(&desired.caption));
        result.push_str(eol);
    }
    result.extend(lines.iter().rev().map(String::as_str));
    if !additions.is_empty() {
        result.push_str(&format!("[{}]{eol}", additions.join(",")));
    }
    Ok(result)
}

fn optional_literal(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

fn quote_attribute(value: &str) -> String {
    if value.contains('"') && !value.contains('\'') {
        return format!("'{value}'");
    }
    format!("\"{}\"", value.replace('"', "\\\""))
}

fn attribute_contents(line: &str) -> Option<&str> {
    let contents = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    (!contents.starts_with('[')).then_some(contents)
}

fn named_field(field: &str) -> Option<(&str, &str)> {
    let (key, value) = field.split_once('=')?;
    let key = key.trim();
    (!key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then_some((key, value.trim()))
}

fn replace_value(field: &str, raw: &str, value: &str) -> String {
    let offset = raw.as_ptr() as usize - field.as_ptr() as usize;
    let mut result = field.to_owned();
    result.replace_range(offset..offset + raw.len(), value);
    result
}

fn unquote(value: &str) -> &str {
    for delimiter in ['\'', '"'] {
        if let Some(value) = value
            .strip_prefix(delimiter)
            .and_then(|value| value.strip_suffix(delimiter))
        {
            return value;
        }
    }
    value
}

fn split_attributes(attrs: &str) -> Option<Vec<&str>> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, value) in attrs.char_indices() {
        if let Some(close) = quote {
            if !escaped && value == close {
                quote = None;
            }
            escaped = !escaped && value == '\\';
        } else if value == ',' {
            fields.push(&attrs[start..index]);
            start = index + 1;
        } else if matches!(value, '\'' | '"') {
            let prefix = attrs[start..index].trim();
            if prefix.is_empty() || prefix.ends_with('=') {
                quote = Some(value);
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    fields.push(&attrs[start..]);
    Some(fields)
}

fn stripe_role(role: &str) -> bool {
    matches!(
        role,
        "stripes-none" | "stripes-even" | "stripes-odd" | "stripes-all" | "stripes-hover"
    )
}

fn position_role(role: &str) -> bool {
    matches!(role, "left" | "center" | "right")
}

fn strip_shorthand(field: &str, remove: impl Fn(char, &str) -> bool) -> String {
    let mut markers = field.match_indices(['#', '.', '%']).peekable();
    let mut output = String::new();
    if let Some(&(start, _)) = markers.peek() {
        output.push_str(&field[..start]);
    } else {
        return field.to_owned();
    }
    while let Some((start, marker)) = markers.next() {
        let end = markers.peek().map_or(field.len(), |&(next, _)| next);
        let value = &field[start + marker.len()..end];
        if !remove(marker.as_bytes()[0] as char, value.trim()) {
            output.push_str(&field[start..end]);
        } else {
            output.push_str(&value[value.trim_end().len()..]);
        }
    }
    output
}
#[cfg(test)]
mod tests {
    use super::{apply, preview_options, read};

    #[test]
    fn keeps_unrelated_option_spelling_when_replacing_table_pagination() {
        let src = "[[inspection]]\r\n.Check the readings\r\n[cols=\"1,1\", opts = 'header, unbreakable ,footer', role=review]\r\n|===\r\n|Part |Reading\r\n|Valve |12\r\n|Total |12\r\n|===\r\n\r\nKeep this note.\r\n";
        let mut settings = read(src, 1).unwrap();
        assert_eq!(settings.pagination, "unbreakable");
        assert!(settings.header && settings.footer);
        settings.pagination = "breakable".into();
        let (updated, line) = apply(src, 1, &settings).unwrap();
        assert_eq!(
            updated,
            src.replace("'header, unbreakable ,footer'", "'header,footer'")
                .replacen("|===\r\n", "[%breakable]\r\n|===\r\n", 1)
        );
        assert_eq!(read(&updated, line), Some(settings.clone()));
        settings.pagination.clear();
        let (restored, line) = apply(&updated, line, &settings).unwrap();
        assert_eq!(restored, updated.replace("[%breakable]\r\n", ""));
        assert_eq!(read(&restored, line), Some(settings));
    }

    #[test]
    fn keeps_conflicting_table_options_until_the_writer_chooses_pagination() {
        let src = "[#inspection.review%header%breakable%unbreakable]\n|===\n|Part |Reading\n|Valve |12\n|===\n";
        let mut settings = read(src, 1).unwrap();
        assert_eq!(settings.pagination, "conflicting");
        assert_eq!(apply(src, 1, &settings).unwrap().0, src);
        settings.stripes = "even".into();
        let (shaded, line) = apply(src, 1, &settings).unwrap();
        assert!(shaded.contains("[#inspection.review%header%breakable%unbreakable]"));
        settings.pagination.clear();
        let (restored, line) = apply(&shaded, line, &settings).unwrap();
        assert_eq!(restored, shaded.replace("%breakable%unbreakable", ""));
        assert_eq!(read(&restored, line), Some(settings));
    }

    #[test]
    fn updates_table_formatting_without_rewriting_cells_or_unrelated_attributes() {
        let src = "= Guide\r\n\r\n.Before\r\n[cols = \"1,2\", options = \"header,breakable\", role=example,caption=\"Inventory. \"]\r\n|===\r\n|Name |Count\r\n|A \\| B  | 2\r\n|Total|2\r\n|===\r\n\r\nNext paragraph.\r\n";
        let mut properties = read(src, 3).unwrap();
        assert_eq!(properties.caption, "Before");
        assert!(properties.header);
        assert!(!properties.footer);
        assert_eq!(properties.column_widths.as_deref(), Some("1,2"));

        properties.caption = "After".into();
        properties.header = false;
        properties.footer = true;
        properties.stripes = "even".into();
        properties.column_widths = Some("2,1".into());
        let (updated, line) = apply(src, 3, &properties).unwrap();
        assert_eq!(line, 3);
        assert!(updated.contains(".After\r\n"));
        assert!(updated.contains("cols = \"2,1\""));
        assert!(updated.contains("breakable"));
        assert!(updated.contains("role=example,caption=\"Inventory. \""));
        assert_eq!(
            updated.split_once("|===").unwrap().1,
            src.split_once("|===").unwrap().1,
        );
        let columns = properties.columns.as_mut().unwrap();
        columns[0].width = 2;
        columns[1].width = 1;
        assert_eq!(read(&updated, line), Some(properties));
        let options = preview_options();
        let parsed = asciidoc_html5::load_with(&updated, &options);
        let html = asciidoc_html5::convert_document_with(&parsed, &options);
        assert!(html.contains("stripes-even") && html.contains("<tfoot>"));
        assert!(!html.contains("<thead>"));
    }

    #[test]
    fn disables_an_implicit_header_and_keeps_shorthand_options_and_roles() {
        let src = "= Guide\n\n[.key%autowidth]\n|===\n|One |Two\n\n|a |b\n|===\n";
        let mut properties = read(src, 3).unwrap();
        assert!(properties.header);
        assert!(properties.column_widths.is_none());
        properties.header = false;
        let (updated, line) = apply(src, 3, &properties).unwrap();
        assert!(updated.contains(".key%autowidth"));
        assert!(updated.contains("noheader"));
        assert_eq!(read(&updated, line), Some(properties));
    }

    #[test]
    fn rejects_widths_that_would_repartition_cells() {
        let src = "= Guide\n\n|===\n|a |b\n|c |d\n|===\n";
        let mut properties = read(src, 3).unwrap();
        properties.column_widths = Some("1,2,3".into());
        assert!(apply(src, 3, &properties).is_err());
    }

    #[test]
    fn complex_columns_remain_identical_when_changing_other_fields() {
        let src = "= Guide\n\n[cols=\"1a,>2\",frame=ends]\n|===\n|a |b\n|c |d\n|===\n";
        let mut properties = read(src, 3).unwrap();
        assert!(properties.column_widths.is_none());
        properties.stripes = "odd".into();
        let (updated, _) = apply(src, 3, &properties).unwrap();
        assert!(updated.contains("cols=\"1a,>2\",frame=ends"));
    }

    #[test]
    fn replaces_a_shorthand_stripe_role_and_keeps_other_roles() {
        let src = "= Guide\n\n[.sample.stripes-even%header]\n|===\n|a |b\n|c |d\n|===\n";
        let mut properties = read(src, 3).unwrap();
        assert_eq!(properties.stripes, "even");
        properties.stripes = "odd".into();
        properties.header = false;
        let (updated, line) = apply(src, 3, &properties).unwrap();
        assert!(updated.contains("[.sample]"));
        assert!(!updated.contains("stripes-even"));
        assert_eq!(read(&updated, line), Some(properties));
    }

    #[test]
    fn removing_an_explicit_footer_preserves_other_options_in_the_same_attribute() {
        let src =
            "= Guide\n\n[options='header, footer, autowidth']\n|===\n|a |b\n|c |d\n|e |f\n|===\n";
        let mut properties = read(src, 3).unwrap();
        assert!(properties.header && properties.footer);
        properties.footer = false;
        let (updated, line) = apply(src, 3, &properties).unwrap();
        assert!(updated.contains("options=\"header, autowidth\""));
        assert_eq!(read(&updated, line), Some(properties));
    }

    #[test]
    fn edits_a_named_title_without_dropping_the_authored_caption_prefix() {
        let src = "= Guide\n\n[title=\"Inventory\", caption=\"Data: \",width=50]\n|===\n|a |b\n|c |d\n|===\n";
        let mut properties = read(src, 3).unwrap();
        assert_eq!(properties.caption, "Inventory");
        properties.caption = "New stock".into();
        let (updated, line) = apply(src, 3, &properties).unwrap();
        assert!(updated.contains("caption=\"Data: \",width=50"));
        assert!(!updated.contains("Inventory"));
        assert_eq!(read(&updated, line), Some(properties));
    }

    #[test]
    fn refuses_an_unclosed_table_even_when_the_parser_recovers_it() {
        let src = "= Guide\n\n|===\n|a |b\n";
        assert!(read(src, 3).is_none());
    }

    #[test]
    fn a_line_inside_the_table_does_not_target_the_enclosing_table() {
        let src = "= Guide\n\n|===\n|a |b\n|c |d\n|===\n";
        assert!(read(src, 4).is_none());
    }

    #[test]
    fn updates_borders_width_and_alignment_with_unrelated_metadata_preserved() {
        let src = "= Guide\n:table-frame: sides\n\n[#stock.info.strong.stripes-even,width=80%,float=left,grid=rows]\n.Stock\n|===\n|A |B\n|x |y\n|===\n";
        let mut settings = read(src, 4).unwrap();
        assert_eq!(
            (
                settings.frame.as_str(),
                settings.grid.as_str(),
                settings.position.as_str(),
                settings.width
            ),
            ("", "rows", "float-left", Some(80))
        );
        settings.frame = "ends".into();
        settings.grid = "none".into();
        settings.width = Some(60);
        settings.position = "center".into();
        settings.caption_prefix = Some("Stock, \"shown\": ".into());
        let (updated, line) = apply(src, 4, &settings).unwrap();
        assert_eq!(read(&updated, line), Some(settings));
        assert_eq!(
            updated.split_once("|===").unwrap().1,
            src.split_once("|===").unwrap().1
        );
        assert!(updated.contains("#stock.info.strong.stripes-even"));
        assert!(!updated.contains("float=left"));
        let html = asciidoc_html5::convert_with(&updated, &preview_options());
        assert!(
            html.contains("frame-ends grid-none info strong stripes-even center")
                && html.contains("width: 60%")
                && html.contains("Stock, \"shown\": Stock</caption>"),
            "{html}"
        );
    }

    #[test]
    fn edits_columns_without_reinterpreting_authored_cell_overrides() {
        let src = "[cols=\"2*>.^3s;~\",options=header]\n|===\n|One |Two |Three\n\n<e| *bold* | plain | last\n|===\n";
        let mut settings = read(src, 1).unwrap();
        let columns = settings.columns.as_mut().unwrap();
        assert_eq!(
            (
                columns[0].horizontal.as_str(),
                columns[0].vertical.as_str(),
                columns[0].style.as_str(),
                columns[0].width
            ),
            ("right", "middle", "strong", 3)
        );
        assert!(columns[2].autowidth);
        columns[1].horizontal = "center".into();
        columns[1].vertical = "bottom".into();
        columns[1].style = "monospace".into();
        columns[1].width = 45;
        let (updated, line) = apply(src, 1, &settings).unwrap();
        assert!(updated.contains("cols=\">.^3s,^.>45m,~\""));
        assert_eq!(
            updated.split_once("|===").unwrap().1,
            src.split_once("|===").unwrap().1
        );
        let html = asciidoc_html5::convert_with(&updated, &preview_options());
        assert!(
            html.contains("halign-center valign-bottom") && html.contains("<code>plain</code>"),
            "{html}"
        );
        assert_eq!(read(&updated, line).unwrap().columns, settings.columns);
    }

    #[test]
    fn toggles_table_autowidth_without_resizing_individual_authored_columns() {
        let src = "[.center%autowidth,cols=\"25,~\",caption=\"\",role=example]\n.Stock\n|===\n|a |b\n|c |d\n|===\n";
        let mut settings = read(src, 1).unwrap();
        assert_eq!(settings.caption_prefix.as_deref(), Some(""));
        assert!(settings.autowidth);
        assert!(!settings.columns.as_ref().unwrap()[0].autowidth);
        settings.autowidth = false;
        settings.caption_prefix = None;
        let (updated, line) = apply(src, 1, &settings).unwrap();
        assert!(updated.contains("cols=\"25,~\""));
        assert!(!updated.contains("caption="));
        assert_eq!(read(&updated, line).unwrap().columns, settings.columns);
        assert!(!read(&updated, line).unwrap().autowidth);
    }

    #[test]
    fn table_layout_changes_keep_opaque_column_expressions_intact() {
        let src = "= Guide\n:widths: 1,2\n\n[cols=\"{widths}\"]\n|===\n|a |b\n|c |d\n|===\n";
        let mut settings = read(src, 4).unwrap();
        assert!(settings.columns.is_none());
        settings.frame = "ends".into();
        assert!(
            apply(src, 4, &settings)
                .unwrap()
                .0
                .contains("cols=\"{widths}\"")
        );
    }

    #[test]
    fn sets_a_float_with_explicit_width_and_preserves_nonposition_roles() {
        let src = "[role=\"example right\",width=80]\n|===\n|a |b\n|c |d\n|===\n";
        let mut settings = read(src, 1).unwrap();
        assert_eq!(settings.position, "right");
        settings.position = "float-left".into();
        let (updated, line) = apply(src, 1, &settings).unwrap();
        assert!(updated.contains("role=\"example\",width=80"));
        assert!(updated.contains("float=left"));
        assert_eq!(read(&updated, line), Some(settings.clone()));
        settings.width = None;
        assert!(apply(&updated, line, &settings).is_err());
    }

    #[test]
    fn uses_valid_ascii_doc_for_a_single_column_with_a_custom_width() {
        let src = "[%header]\n|===\n|Title\n|Value\n|===\n";
        let mut settings = read(src, 1).unwrap();
        settings.columns.as_mut().unwrap()[0].width = 45;
        let (updated, line) = apply(src, 1, &settings).unwrap();
        assert!(updated.contains("cols=\"1*45\""));
        assert_eq!(read(&updated, line).unwrap().columns, settings.columns);
    }

    #[test]
    fn caption_prefix_accepts_commas_and_both_quote_characters() {
        let src = ".Stock\n|===\n|a |b\n|===\n";
        let mut settings = read(src, 1).unwrap();
        settings.caption_prefix = Some("Writer's \"first, draft\": ".into());
        let (updated, line) = apply(src, 1, &settings).unwrap();
        assert_eq!(read(&updated, line), Some(settings));
    }
}
