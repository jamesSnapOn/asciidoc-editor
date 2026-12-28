//! The titles in a document, and which of its sections changed.
use super::diff::matches;

/// The first heading, when nothing but comments and settings comes before it.
/// It can be of any level, because a part of a document has no main title.
pub(crate) fn title(source: &str) -> Option<String> {
    let source = source.trim_start_matches('\u{feff}');
    let mut block = None;
    for line in source.lines().map(str::trim_end) {
        if inside(&mut block, line) {
            // Only a comment can stand before the title.
            if block.is_some_and(|end: &str| !end.starts_with('/')) {
                return None;
            }
            continue;
        }
        if let Some(title) = heading(line) {
            return Some(title.to_owned());
        }
        let setting = line.starts_with(':') || line.starts_with('[') && line.ends_with(']');
        let before = [
            "//",
            "include::",
            "ifdef::",
            "ifndef::",
            "ifeval::",
            "endif::",
        ];
        if !(line.is_empty() || setting || before.iter().any(|start| line.starts_with(start))) {
            return None;
        }
    }
    None
}

/// The titles of the sections of `new` that differ from `old`, and of those
/// that are gone, once each and in the order of the document. A heading that
/// got other words counts under its new ones.
pub(crate) fn changed(old: &str, new: &str) -> Vec<String> {
    let old: Vec<&str> = old.lines().map(str::trim_end).collect();
    let new: Vec<&str> = new.lines().map(str::trim_end).collect();
    let (old_headings, new_headings) = (headings(&old), headings(&new));
    let mut titles: Vec<String> = Vec::new();
    let mut add = |title: &str| {
        if !titles.iter().any(|known| known == title) {
            titles.push(title.to_owned());
        }
    };
    let (mut i, mut j) = (0, 0);
    let mut pairs = matches(&old, &new);
    pairs.push((old.len(), new.len()));
    // Between two pairs lie the lines that only one side has.
    for (a, b) in pairs {
        let renamed = (j..b).any(|line| new_headings[line] == Some(line));
        for line in (i..a).filter(|line| !old[*line].is_empty()) {
            if let Some(above) = old_headings[line]
                && !(renamed && above >= i)
            {
                add(heading(old[above]).unwrap_or_default());
            }
        }
        for line in (j..b).filter(|line| !new[*line].is_empty()) {
            if let Some(above) = new_headings[line] {
                add(heading(new[above]).unwrap_or_default());
            }
        }
        (i, j) = (a + 1, b + 1);
    }
    titles
}

/// For each line, which line holds the nearest heading above it or in it.
fn headings(lines: &[&str]) -> Vec<Option<usize>> {
    let (mut block, mut last) = (None, None);
    let mut above = Vec::with_capacity(lines.len());
    for (number, line) in lines.iter().enumerate() {
        if !inside(&mut block, line) && heading(line).is_some() {
            last = Some(number);
        }
        above.push(last);
    }
    above
}

/// The text of a heading such as `== Text` or `## Text`.
fn heading(line: &str) -> Option<&str> {
    let mark = line.chars().next().filter(|c| matches!(c, '=' | '#'))?;
    let text = line.trim_start_matches(mark);
    let marks = &line[..line.len() - text.len()];
    if marks.len() > 6 || !text.starts_with([' ', '\t']) {
        return None;
    }
    let text = text.trim();
    // An older way to write it repeats the marks after the text.
    let text = text
        .strip_suffix(marks)
        .filter(|text| text.ends_with(' '))
        .map_or(text, str::trim);
    Some(text).filter(|text| !text.is_empty())
}

/// True when `line` starts, ends or is in a block whose lines are kept as they
/// are written. `block` is the line that ends the current one.
fn inside<'a>(block: &mut Option<&'a str>, line: &'a str) -> bool {
    if let Some(end) = *block {
        if line == end {
            *block = None;
        }
        return true;
    }
    let kept = line.len() >= 4
        && ["-", ".", "/", "+"]
            .iter()
            .any(|mark| line.trim_start_matches(mark).is_empty());
    *block = if kept || matches!(line, "|===" | ",===" | ":===" | "!===") {
        Some(line)
    } else if line.starts_with("```") {
        Some("```")
    } else {
        None
    };
    block.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = "= G\n\n== Watering\n\nAt nine.\n\n== Vents\n\nOpen.\n";
    const NONE: [&str; 0] = [];

    #[test]
    fn the_title_is_the_first_heading() {
        for source in [
            "// note\n= Field guide\n",
            "////\n= Old\n////\n:toc:\n\n= Field guide\nKim Berg\n",
            "[#start]\n# Field guide\r\nText.\r\n",
            "include::names.txt[]\nifdef::a[]\n:b: 1\nendif::[]\n= Field guide\n",
            // A part of a document often starts one level down.
            "\u{feff}[[start]]\n== Field guide ==\n",
        ] {
            assert_eq!(title(source).as_deref(), Some("Field guide"), "{source:?}");
        }
        for source in [
            "",
            "Text.\n\n== Later\n",
            "=No space\n",
            "= \n",
            "----\n= x\n",
        ] {
            assert_eq!(title(source), None, "{source:?}");
        }
    }

    #[test]
    fn a_change_names_the_section_it_is_in() {
        assert_eq!(
            changed(GUIDE, &GUIDE.replace("nine", "eight")),
            ["Watering"]
        );
        assert_eq!(changed(GUIDE, GUIDE), NONE);
        assert_eq!(changed(GUIDE, &GUIDE.replace('\n', "\r\n")), NONE);
        let both = GUIDE
            .replace("nine", "eight")
            .replace("Open.", "Shut.\n\nNow.");
        assert_eq!(changed(GUIDE, &both), ["Watering", "Vents"]);
        assert_eq!(changed("Text.\n", "Other.\n"), NONE);
        assert_eq!(
            changed(GUIDE, &GUIDE.replace("= G\n", "= G\n:toc:\n")),
            ["G"]
        );
    }

    #[test]
    fn new_renamed_and_removed_sections_are_named_once() {
        let more = GUIDE.replace("== Vents", "== Lamps\n\nBright.\n\n== Vents");
        assert_eq!(changed(GUIDE, &more), ["Lamps"]);
        assert_eq!(changed(&more, GUIDE), ["Lamps"]);
        assert_eq!(
            changed(GUIDE, &GUIDE.replace("Vents", "Hatches")),
            ["Hatches"]
        );
        assert_eq!(changed(GUIDE, &GUIDE.replace("Open.\n", "")), ["Vents"]);
    }

    #[test]
    fn lines_in_blocks_are_never_headings() {
        for (open, close) in [
            ("----", "----"),
            ("......", "......"),
            ("////", "////"),
            ("++++", "++++"),
            ("|===", "|==="),
            ("```sh", "```"),
        ] {
            let block = |x: &str| format!("{open}\n== Not a title\n{x}\n{close}\n");
            assert_eq!(changed(&block("x"), &block("y")), NONE, "{open}");
            let after = |x: &str| format!("== Before\n\n{}\n== After\n\n{x}\n", block("z"));
            assert_eq!(changed(&after("x"), &after("y")), ["After"], "{open}");
            let inside = |x: &str| format!("== Before\n\n{}", block(x));
            assert_eq!(changed(&inside("x"), &inside("y")), ["Before"], "{open}");
        }
        // A longer line of the same kind doesn't end a block.
        let block = |x: &str| format!("----\n-----\n== Not a title\n{x}\n----\n");
        assert_eq!(changed(&block("x"), &block("y")), NONE);
    }
}
