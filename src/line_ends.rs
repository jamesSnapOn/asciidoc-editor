//! Line ends, which the editor keeps the way the document came.
//!
//! Every edit splices lines back together with LF, and a browser's textarea
//! hands back LF whatever it was given. A document written with CRLF is
//! therefore edited as LF and given its original line endings back on save.

use std::collections::HashMap;

pub(crate) const UTF8_BOM: &str = "\u{FEFF}";

/// Whether `source` is written with CRLF line ends.
///
/// One is enough for local edits that need an ending for a newly created line.
pub fn is_crlf(source: &str) -> bool {
    source.contains("\r\n")
}

/// `source` with LF line ends.
pub fn to_lf(source: String) -> String {
    if is_crlf(&source) {
        source.replace("\r\n", "\n")
    } else {
        source
    }
}

/// `source`, edited with LF, given back the line ends it came with.
pub fn restore(source: String, crlf: bool) -> String {
    if crlf {
        to_lf(source).replace('\n', "\r\n")
    } else {
        source
    }
}

pub(crate) struct Layout {
    has_bom: bool,
    newlines: Newlines,
}

enum Newlines {
    Uniform { crlf: bool },
    Mixed { original: String },
}

impl Layout {
    pub(crate) fn read(source: &str) -> Self {
        let content = source.strip_prefix(UTF8_BOM);
        let has_bom = content.is_some();
        let source = content.unwrap_or(source);
        let crlf = is_crlf(source);
        let newlines = if crlf
            && source
                .split_inclusive('\n')
                .any(|line| line.ends_with('\n') && !line.ends_with("\r\n"))
        {
            Newlines::Mixed {
                original: source.to_owned(),
            }
        } else {
            Newlines::Uniform { crlf }
        };
        Self { has_bom, newlines }
    }

    pub(crate) fn restore(&self, source: String) -> String {
        let mut written = match &self.newlines {
            Newlines::Uniform { crlf } => restore(source, *crlf),
            Newlines::Mixed { original } => restore_mixed(original, &to_lf(source)),
        };
        if self.has_bom {
            written.insert_str(0, UTF8_BOM);
        }
        written
    }
}

pub(crate) fn for_editor(mut source: String) -> String {
    if source.starts_with(UTF8_BOM) {
        source.drain(..UTF8_BOM.len());
    }
    to_lf(source)
}

struct PhysicalLine<'a> {
    text: &'a str,
    ending: &'a str,
}

fn physical_lines(text: &str) -> Vec<PhysicalLine<'_>> {
    text.split_inclusive('\n')
        .map(|line| {
            let ending = if line.ends_with("\r\n") {
                "\r\n"
            } else if line.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            PhysicalLine {
                text: &line[..line.len() - ending.len()],
                ending,
            }
        })
        .collect()
}

fn unique_lines<'a>(lines: &'a [PhysicalLine<'a>]) -> HashMap<&'a str, Option<usize>> {
    let mut unique = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        unique
            .entry(line.text)
            .and_modify(|previous| *previous = None)
            .or_insert(Some(index));
    }
    unique
}

fn restore_mixed(original: &str, edited: &str) -> String {
    let before = physical_lines(original);
    let after = physical_lines(edited);
    let mut origins = vec![None; after.len()];

    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(old, new)| old.text == new.text)
        .count();
    for (index, origin) in origins[..prefix].iter_mut().enumerate() {
        *origin = Some(index);
    }
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(old, new)| old.text == new.text)
        .count();
    let middle_end = origins.len() - suffix;
    for (offset, origin) in origins[middle_end..].iter_mut().enumerate() {
        *origin = Some(before.len() - suffix + offset);
    }

    // Unique identical lines retain their endings when a whole block moves.
    let old_lines = unique_lines(&before);
    let new_lines = unique_lines(&after);
    for (index, origin) in origins.iter_mut().enumerate().take(middle_end).skip(prefix) {
        let text = after[index].text;
        if before.len() == after.len() && before[index].text == text {
            *origin = Some(index);
        } else if new_lines.get(text) == Some(&Some(index))
            && let Some(Some(old_index)) = old_lines.get(text)
        {
            *origin = Some(*old_index);
        }
    }

    // Align edited lines from the end of each otherwise unmatched region.
    // A split keeps the original terminator after the second half.
    let mut start = prefix;
    while let Some(relative) = origins[start..middle_end].iter().position(Option::is_none) {
        start += relative;
        let end = origins[start..middle_end]
            .iter()
            .position(Option::is_some)
            .map_or(middle_end, |offset| start + offset);
        let previous = start.checked_sub(1).and_then(|index| origins[index]);
        let next = origins.get(end).copied().flatten();
        let from = previous.map_or(0, |index| index + 1);
        let to = next.unwrap_or(before.len());
        for (index, origin) in origins.iter_mut().enumerate().take(end).skip(start) {
            let nearby = if from < to {
                to.saturating_sub(end - index).max(from)
            } else {
                previous.or(next).unwrap_or(0)
            };
            *origin = Some(nearby);
        }
        start = end;
    }

    let mut restored = String::with_capacity(edited.len());
    for (line, origin) in after.iter().zip(origins) {
        restored.push_str(line.text);
        if !line.ending.is_empty() {
            let ending = origin
                .and_then(|index| before.get(index))
                .filter(|old| !old.ending.is_empty())
                .map_or(before[0].ending, |old| old.ending);
            restored.push_str(ending);
        }
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lf_documents_pass_through_untouched() {
        let doc = "= Title\n\nWords.\n";

        assert!(!is_crlf(doc));
        assert_eq!(to_lf(doc.to_string()), doc);
        assert_eq!(restore(doc.to_string(), false), doc);
    }

    #[test]
    fn crlf_documents_come_back_as_they_went_in() {
        let doc = "= Title\r\n:keywords: a\r\n\r\nWords.\r\n";

        assert!(is_crlf(doc));
        let edited = to_lf(doc.to_string());
        assert_eq!(edited, "= Title\n:keywords: a\n\nWords.\n");
        assert_eq!(restore(edited, true), doc);
    }

    #[test]
    fn an_edit_to_a_crlf_document_changes_only_its_own_line() {
        let doc = "= Title\r\n\r\nOne.\r\n\r\nTwo.\r\n";
        let edited = to_lf(doc.to_string()).replace("Two.", "Three.");

        assert_eq!(
            restore(edited, true),
            "= Title\r\n\r\nOne.\r\n\r\nThree.\r\n"
        );
    }

    #[test]
    fn a_lone_carriage_return_is_not_a_line_end() {
        assert!(!is_crlf("a\rb\n"));
        assert_eq!(restore("a\rb\n".to_string(), false), "a\rb\n");
    }

    #[test]
    fn a_mixed_document_keeps_exact_bytes_on_open_and_during_text_edits() {
        let original = "= Notes\r\n\nOne.\r\n\nTwo.\n\r\nThree.";
        let layout = Layout::read(original);
        let normalized = to_lf(original.into());
        assert_eq!(layout.restore(normalized.clone()), original);
        let revised = normalized.replace("Two.", "Second item.");
        assert_eq!(
            layout.restore(revised),
            original.replace("Two.", "Second item.")
        );
    }

    #[test]
    fn a_byte_order_mark_stays_out_of_the_editor_and_returns_on_save() {
        let source = "\u{FEFF}= Guide\r\n\nRead this.\r\n";
        let layout = Layout::read(source);
        let editor = for_editor(source.into());
        assert_eq!(editor, "= Guide\n\nRead this.\n");
        assert_eq!(layout.restore(editor.clone()), source);
        assert_eq!(
            layout.restore(editor.replace("Read", "Review")),
            source.replace("Read", "Review")
        );
    }

    #[test]
    fn a_split_or_join_inherits_an_original_line_end() {
        let original = "One\r\nTwo\nThree\r\n";
        let layout = Layout::read(original);
        assert_eq!(
            layout.restore("One\nTwo\nMore\nThree\n".into()),
            "One\r\nTwo\nMore\nThree\r\n"
        );
        assert_eq!(
            layout.restore("One Two\nThree\n".into()),
            "One Two\nThree\r\n"
        );
    }

    #[test]
    fn lines_with_unique_text_keep_their_endings_when_they_move() {
        let layout = Layout::read("Alpha\r\nBeta\nGamma\r\n");
        assert_eq!(
            layout.restore("Gamma\nBeta\nAlpha\n".into()),
            "Gamma\r\nBeta\nAlpha\r\n"
        );
    }

    #[test]
    fn block_movement_preserves_blank_line_endings() {
        let layout = Layout::read("= Notes\r\n\nOne.\r\n\nTwo.\n\r\nThree.\n");
        assert_eq!(
            layout.restore("= Notes\n\nOne.\n\nThree.\n\nTwo.\n".into()),
            "= Notes\r\n\nOne.\r\n\nThree.\n\r\nTwo.\n"
        );
    }
}
