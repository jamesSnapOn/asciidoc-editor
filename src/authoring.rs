//! Standard AsciiDoc blocks created through the visual insert form.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Bullets,
    Steps,
    Checklist,
    Description,
    Table,
    Contents,
    Note,
    Tip,
    Important,
    Caution,
    Warning,
    Quote,
    Verse,
    Code,
    Listing,
    Literal,
    PlainPassthrough,
    Example,
    Collapsible,
    Sidebar,
    Open,
    Audio,
    Video,
}

impl BlockKind {
    pub const ALL: [Self; 24] = [
        Self::Paragraph,
        Self::Bullets,
        Self::Steps,
        Self::Checklist,
        Self::Description,
        Self::Table,
        Self::Contents,
        Self::Note,
        Self::Tip,
        Self::Important,
        Self::Caution,
        Self::Warning,
        Self::Quote,
        Self::Verse,
        Self::Code,
        Self::Listing,
        Self::Literal,
        Self::PlainPassthrough,
        Self::Example,
        Self::Collapsible,
        Self::Sidebar,
        Self::Open,
        Self::Audio,
        Self::Video,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Paragraph => "Paragraph",
            Self::Bullets => "Bulleted list",
            Self::Steps => "Numbered list",
            Self::Checklist => "Checklist",
            Self::Description => "Description list",
            Self::Table => "Table",
            Self::Contents => "Table of contents",
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Caution => "Caution",
            Self::Warning => "Warning",
            Self::Quote => "Quotation",
            Self::Verse => "Verse",
            Self::Code => "Source code",
            Self::Listing => "Listing",
            Self::Literal => "Literal block",
            Self::PlainPassthrough => "Plain passthrough",
            Self::Example => "Example",
            Self::Collapsible => "Collapsible block",
            Self::Sidebar => "Sidebar",
            Self::Open => "Open block",
            Self::Audio => "Audio",
            Self::Video => "Video",
        }
    }

    pub fn primary_label(self) -> Option<&'static str> {
        match self {
            Self::Description => Some("Term"),
            Self::Table => Some("Columns"),
            Self::Quote | Self::Verse => Some("Attribution"),
            Self::Code => Some("Language"),
            Self::Audio | Self::Video => Some("Media URL or path"),
            _ => None,
        }
    }

    pub fn body_label(self) -> Option<&'static str> {
        match self {
            Self::Bullets | Self::Steps | Self::Checklist => Some("Items, one per line"),
            Self::Description => Some("Definition"),
            Self::Audio | Self::Video | Self::Contents => None,
            Self::Code | Self::Listing | Self::Literal => Some("Code or text"),
            Self::PlainPassthrough => Some("Text"),
            Self::Table => Some("Body rows"),
            _ => Some("Text"),
        }
    }

    pub fn block(self, title: &str, primary: &str, body: &str) -> Result<String, &'static str> {
        if self == Self::Contents {
            return Ok("toc::[]".into());
        }
        let title = title.trim();
        let primary = primary.trim();
        if title.contains(['\r', '\n']) || primary.contains(['\r', '\n']) {
            return Err("The title and first field must each fit on one line.");
        }
        let body = body.trim_matches(['\r', '\n']);
        if self.body_label().is_some() && self != Self::Table && body.trim().is_empty() {
            return Err("Enter content for this block.");
        }
        let text = match self {
            Self::Paragraph => crate::clipboard::plain_blocks(body),
            Self::Bullets | Self::Steps | Self::Checklist => {
                let marker = match self {
                    Self::Steps => ". ",
                    Self::Checklist => "* [ ] ",
                    _ => "* ",
                };
                body.lines()
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(|item| format!("{marker}{item}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Self::Description => {
                if primary.is_empty() || primary.contains("::") {
                    return Err("Enter a term without a description separator.");
                }
                format!(
                    "{}:: {}",
                    crate::list_edit::protect_description_term_end(primary, "::"),
                    body.lines().map(str::trim).collect::<Vec<_>>().join(" ")
                )
            }
            Self::Table => table(primary, body)?,
            Self::Contents => unreachable!("contents is handled above"),
            Self::Audio | Self::Video => {
                use crate::media_properties::{MediaKind, MediaProperties, build};
                build(&MediaProperties {
                    kind: if self == Self::Audio {
                        MediaKind::Audio
                    } else {
                        MediaKind::Video
                    },
                    target: primary.into(),
                    ..MediaProperties::default()
                })
                .map_err(|_| "Enter a supported media URL or path.")?
            }
            Self::Code => {
                if !primary
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '+' | '#'))
                {
                    return Err("Enter a language name such as rust, bash, or json.");
                }
                let style = if primary.is_empty() {
                    "[source]".to_string()
                } else {
                    format!("[source,{primary}]")
                };
                delimited(&style, "----", body)
            }
            Self::Quote | Self::Verse => {
                let name = if self == Self::Quote {
                    "quote"
                } else {
                    "verse"
                };
                let style = if primary.is_empty() {
                    format!("[{name}]")
                } else {
                    let attribution = primary
                        .replace('&', "&amp;")
                        .replace('"', "&#34;")
                        .replace(']', "&#93;");
                    format!("[{name},\"{attribution}\"]")
                };
                delimited(&style, "____", body)
            }
            Self::Note => delimited("[NOTE]", "====", body),
            Self::Tip => delimited("[TIP]", "====", body),
            Self::Important => delimited("[IMPORTANT]", "====", body),
            Self::Caution => delimited("[CAUTION]", "====", body),
            Self::Warning => delimited("[WARNING]", "====", body),
            Self::Example => delimited("", "====", body),
            Self::Collapsible => delimited("[%collapsible]", "====", body),
            Self::Sidebar => delimited("", "****", body),
            Self::Open => delimited("", "--", body),
            Self::Listing => delimited("", "----", body),
            Self::Literal => delimited("", "....", body),
            Self::PlainPassthrough => crate::passthrough_block::build(body)?,
        };
        if title.is_empty() {
            Ok(text)
        } else {
            Ok(format!(".{title}\n{text}"))
        }
    }
}

pub(crate) fn delimited(style: &str, fence: &str, body: &str) -> String {
    let mut fence = fence.to_string();
    let marker = fence.chars().next().expect("a delimiter has a marker");
    if fence == "--" && body.lines().any(|line| line.trim_end() == fence) {
        return format!("[open]\n{}", delimited("", "====", body));
    }
    while body.lines().any(|line| line.trim_end() == fence) {
        fence.push(marker);
    }
    let style = if style.is_empty() {
        String::new()
    } else {
        format!("{style}\n")
    };
    format!("{style}{fence}\n{body}\n{fence}")
}

fn table(columns: &str, rows: &str) -> Result<String, &'static str> {
    let columns = columns
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&value| value > 0);
    let rows = rows.trim().parse::<usize>().ok().filter(|&value| value > 0);
    let (Some(columns), Some(rows)) = (columns, rows) else {
        return Err("Enter a positive number of columns and rows.");
    };
    let mut table = String::new();
    let capacity = columns
        .checked_mul(rows.checked_add(1).ok_or("The table is too large.")?)
        .and_then(|cells| cells.checked_mul(16))
        .ok_or("The table is too large.")?;
    table
        .try_reserve(capacity)
        .map_err(|_| "The table is too large.")?;
    table.push_str("[%header]\n|===\n");
    for column in 1..=columns {
        use std::fmt::Write as _;
        if column > 1 {
            table.push(' ');
        }
        write!(&mut table, "| Column {column}").expect("writing to a string cannot fail");
    }
    table.push_str("\n\n");
    for _ in 0..rows {
        for column in 1..=columns {
            if column > 1 {
                table.push(' ');
            }
            table.push('|');
        }
        table.push('\n');
    }
    table.push_str("|===");
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_text_cannot_silently_create_or_hide_another_block() {
        for line in ["// draft", "NOTE: check", "3. checking", "a. step", "toc::[]", "== text"] {
            let source = BlockKind::Paragraph.block("", "", line).unwrap();
            let html = crate::render::render(&source, true).html;
            assert!(html.contains("class=\"paragraph\""), "{line} became {html}");
        }
    }

    #[test]
    fn builds_a_list_a_definition_and_a_script_with_distinct_delimiters() {
        assert_eq!(
            BlockKind::Checklist.block("", "", "One\nTwo").unwrap(),
            "* [ ] One\n* [ ] Two"
        );
        assert_eq!(
            BlockKind::Description
                .block("", "Valve", "Controls flow")
                .unwrap(),
            "Valve:: Controls flow"
        );
        assert_eq!(
            BlockKind::Code
                .block("Sample", "bash", "one\n----\ntwo")
                .unwrap(),
            ".Sample\n[source,bash]\n-----\none\n----\ntwo\n-----"
        );
    }

    #[test]
    fn creates_a_header_and_rectangular_table() {
        assert_eq!(
            BlockKind::Table.block("", "2", "1").unwrap(),
            "[%header]\n|===\n| Column 1 | Column 2\n\n| |\n|==="
        );
        assert!(BlockKind::Table.block("", "2", "0").is_err());
    }

    #[test]
    fn catalog_blocks_render_as_distinct_elements() {
        for (kind, primary, body, marker) in [
            (BlockKind::Description, "Valve", "Controls flow", "<dl>"),
            (BlockKind::Note, "", "Read this", "admonitionblock note"),
            (BlockKind::Sidebar, "", "Read this", "sidebarblock"),
            (BlockKind::Example, "", "Read this", "exampleblock"),
            (BlockKind::Verse, "", "One\nTwo", "verseblock"),
            (BlockKind::Code, "rust", "fn main() {}", "language-rust"),
            (BlockKind::Literal, "", "One\nTwo", "literalblock"),
            (BlockKind::Table, "2", "1", "<thead>"),
        ] {
            let source = kind.block("", primary, body).unwrap();
            let html = crate::render::render(&source, true).html;
            assert!(html.contains(marker), "{}: {html}", kind.label());
        }
    }
}
