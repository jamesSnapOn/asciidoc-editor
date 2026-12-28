//! Notes on a page what only the parsed document knows about it, for a
//! comparison: its own numbers, and what the converter leaves out of the HTML
//! although a reader of the finished document sees it.

use std::sync::LazyLock;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, BlockSelector, FindBlocks, ListItemMarker, ListType},
};
use regex::Regex;
use web_sys::Element;

use super::numbers::{self, plain};
use crate::{
    diagram_edit,
    list_edit::DescriptionSettings,
    verbatim_edit::{self, LineFormatting},
    versions::diff::matches,
    wysiwyg,
};

/// On a listing: the number of its first line, when it shows numbers.
const FIRST_LINE: &str = "data-page-first-line";
/// On a listing: its highlighted lines, counted from 0.
const LINES: &str = "data-page-lines";
/// On a listing: the kind of diagram that is drawn from it.
pub(super) const DIAGRAM: &str = "data-page-diagram";
/// On a description list with signs: how it stands, and what follows a term.
const TERMS: &str = "data-page-terms";

/// The notes that say how a block looks.
pub(super) const LOOKS: [&str; 4] = [FIRST_LINE, LINES, DIAGRAM, wysiwyg::DESCRIPTION_SEPARATOR];

/// Notes on the `html` of a page what the comparison needs from `document`.
pub(crate) fn note(html: String, document: &Document<'_>) -> String {
    let html = numbers::mark(without_own_names(html), document);
    let found = listings(&html);
    let html = noted(html, &found, Notes::of_listings(document));
    let found = description_lists(&html);
    let notes = Notes::of_description_lists(document);
    noted(html, &found, notes)
}

/// Shows the line numbers, the highlighted lines and the signs of description
/// lists that [`note`] noted, once the page is filled and has its styles.
pub(crate) fn show(content: &Element) {
    verbatim_edit::show_line_formatting(content, |listing| {
        let lines = listing.get_attribute(LINES).unwrap_or_default();
        let first = listing.get_attribute(FIRST_LINE);
        LineFormatting {
            first: first.and_then(|first| first.parse().ok()),
            highlighted: lines.split(' ').filter_map(|at| at.parse().ok()).collect(),
        }
    });
    wysiwyg::show_description_signs(content, TERMS, |note| {
        let (kind, stop) = match note.split_once('=') {
            Some((kind, stop)) => (kind, Some(stop.to_owned())),
            None => (note, None),
        };
        let mut words = kind.split(' ');
        DescriptionSettings {
            layout: crate::list_edit::DescriptionLayout::from_style(words.next()),
            stacked: words.next() == Some("stacked"),
            subject_stop: stop,
            ..Default::default()
        }
    });
}

/// Takes the names that the comparison gives its own attributes away from
/// those that a document has in its raw markup. With one of them a text could
/// stay out of the comparison.
///
/// A letter becomes a character reference. That makes another name of it, and
/// a text or a value that only mentions one stays the same.
fn without_own_names(html: String) -> String {
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(dat)a(-(?:compare|page)[a-z-]*(?:[\s=/>]|$))").expect("names")
    });
    match NAME.replace_all(&html, "$1&#97;$2") {
        std::borrow::Cow::Borrowed(_) => html,
        std::borrow::Cow::Owned(html) => html,
    }
}

/// What a sort of block says, in the order of the document, each with its note.
struct Notes(Vec<(String, String)>);

impl Notes {
    fn of_listings(document: &Document<'_>) -> Self {
        let rouge = verbatim_edit::uses_rouge(document);
        let mut notes = Vec::new();
        let everywhere = BlockSelector::new().traverse_documents(true);
        for block in document.find_blocks(&everywhere) {
            let Some(content) = verbatim_edit::listing_content(block) else {
                continue;
            };
            let mut note = String::new();
            if rouge {
                let lines = LineFormatting::of(block, content.original().data());
                if let Some(first) = lines.first {
                    note += &format!(" {FIRST_LINE}=\"{first}\"");
                }
                if !lines.highlighted.is_empty() {
                    let all: Vec<_> = lines.highlighted.iter().map(usize::to_string).collect();
                    note += &format!(" {LINES}=\"{}\"", all.join(" "));
                }
            }
            if let Some(kind) = diagram_edit::diagram_style(block) {
                note += &format!(" {DIAGRAM}=\"{kind}\"");
            }
            notes.push((words(content.rendered_html()), note));
        }
        Self(notes)
    }

    fn of_description_lists(document: &Document<'_>) -> Self {
        let mut notes = Vec::new();
        let everywhere = BlockSelector::new().traverse_documents(true);
        for block in document.find_blocks(&everywhere) {
            let Block::List(list) = block else { continue };
            if list.type_() != ListType::Description {
                continue;
            }
            let own = block.span().data().lines();
            let own = own.take_while(|line| line.is_empty() || line.starts_with(['[', '.']));
            let settings = DescriptionSettings::from_block(block, own);
            if !settings.layout.has_markers() {
                continue;
            }
            let mut note = format!(
                "{} {}",
                settings.layout.style(),
                if settings.stacked {
                    "stacked"
                } else {
                    "run-in"
                }
            );
            if let Some(stop) = settings.subject_stop {
                note.push('=');
                note += &stop;
            }
            let note = html_escape::encode_double_quoted_attribute(&note);
            let first = list.child_blocks().next().and_then(|item| match item {
                Block::ListItem(item) => match item.list_item_marker() {
                    ListItemMarker::DefinedTerm { term, .. } => Some(words(term.rendered_html())),
                    _ => None,
                },
                _ => None,
            });
            notes.push((first.unwrap_or_default(), format!(" {TERMS}=\"{note}\"")));
        }
        Self(notes)
    }
}

/// Puts notes on the elements that show the same, which `found` has with the
/// place for a note in their tags. A page can have more of them, from raw
/// markup, and fewer, when a block isn't shown.
fn noted(html: String, found: &[(String, usize)], notes: Notes) -> String {
    let notes = notes.0;
    if notes.iter().all(|(_, note)| note.is_empty()) {
        return html;
    }
    let expected: Vec<&str> = notes.iter().map(|(says, _)| says.as_str()).collect();
    let shown: Vec<&str> = found.iter().map(|(says, _)| says.as_str()).collect();
    let mut marked = String::with_capacity(html.len() + notes.len() * 40);
    let mut from = 0;
    for (note, element) in matches(&expected, &shown) {
        let at = found[element].1;
        marked.push_str(&html[from..at]);
        marked.push_str(&notes[note].1);
        from = at;
    }
    marked.push_str(&html[from..]);
    marked
}

/// The words that a reader sees of a piece of markup.
fn words(html: &str) -> String {
    let text = plain(html);
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

fn listings(html: &str) -> Vec<(String, usize)> {
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<div(?: id="[^"]*")?( )class="(?:listing|literal)block[ "]"#)
            .expect("listings")
    });
    elements(html, &START, "<pre", "</pre>")
}

fn description_lists(html: &str) -> Vec<(String, usize)> {
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<div(?: id="[^"]*")?( )class="dlist (?:un)?ordered[ "]"#).expect("lists")
    });
    elements(html, &START, "<dt", "</dt>")
}

/// Each element that begins like `start`: the words of the first part in it,
/// and the place for a note.
fn elements(html: &str, start: &Regex, opens: &str, closes: &str) -> Vec<(String, usize)> {
    let found = start.captures_iter(html).filter_map(|found| {
        let from = found.get(0)?.end();
        let from = from + html[from..].find(opens)?;
        let from = from + html[from..].find('>')? + 1;
        let length = html[from..].find(closes)?;
        Some((words(&html[from..from + length]), found.get(1)?.start()))
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use crate::render;

    /// The notes on a page, without the numbers of its own.
    fn notes(source: &str) -> Vec<String> {
        let html = render::render_compared(source, None, &Default::default()).html;
        let note = r#"data-page-(?:first-line|lines|diagram|terms)="[^"]*""#;
        let found = regex::Regex::new(note).unwrap();
        found
            .find_iter(&html)
            .map(|note| note.as_str().replace("data-page-", ""))
            .collect()
    }

    #[test]
    fn listings_have_the_lines_that_the_publisher_shows() {
        for icons in ["", ":icons: font\n", ":icons: image\n"] {
            let source = format!(
                "= Notes\n{icons}:source-highlighter: rouge\n\n[source,ruby]\n----\nplain\n----\n\n[#x.big]\n[source,ruby,linenums,start=7,highlight=8..9]\n----\n\na <1>\n  b & <c>\nd <.>\n----\n<1> A\n<.> D\n\n* Item\n+\n[source,ruby,highlight=1;3]\n----\na\nb\nc\n----\n\n[cols=\"a\"]\n|===\n|\n[source,ruby,linenums]\n----\nin a cell\n----\n|===\n"
            );
            assert_eq!(
                notes(&source),
                [
                    "first-line=\"7\"",
                    "lines=\"1 2\"",
                    "lines=\"0 2\"",
                    "first-line=\"1\""
                ],
                "{icons}"
            );
        }
        assert!(notes("[source,ruby,linenums,highlight=1]\n----\na\n----\n").is_empty());
    }

    #[test]
    fn raw_markup_does_not_take_the_note_of_a_listing() {
        let html = render::render_compared(
            ":source-highlighter: rouge\n\n++++\n<div class=\"listingblock\"><div class=\"content\"><pre>raw</pre></div></div>\n++++\n\n[source,ruby,linenums]\n----\na\n----\n",
            None,
            &Default::default(),
        )
        .html;
        assert_eq!(html.matches("first-line").count(), 1);
        assert!(html.find("raw").unwrap() < html.find("first-line").unwrap());
    }

    #[test]
    fn diagrams_have_their_kind() {
        assert_eq!(
            notes(
                "[mermaid]\n----\na\n----\n\n[ditaa]\n....\nb\n....\n\n[listing]\n----\nc\n----\n"
            ),
            ["diagram=\"mermaid\"", "diagram=\"ditaa\""]
        );
    }

    #[test]
    fn description_lists_have_what_follows_a_term() {
        assert_eq!(
            notes(
                "[unordered]\nA:: b\n\n//-\n\n.Title\n[ordered.stack,subject-stop=)]\n*C* & d:: e\n\n//-\n\n[unordered,subject-stop=\" -\"]\nF::\n+\n[ordered,subject-stop=\"\\\"\"]\nG;; h\n\n//-\n\n[subject-stop=)]\nI:: j\n"
            )
            .len(),
            4
        );
        assert_eq!(
            notes("[ordered.stack,subject-stop=)]\n*C* & d:: e\n"),
            ["terms=\"ordered stacked=)\""]
        );
        assert_eq!(
            notes("[unordered]\nA:: b\n"),
            ["terms=\"unordered run-in\""]
        );
        // Without signs the publisher shows nothing after a term.
        assert!(notes("[subject-stop=)]\nI:: j\n").is_empty());
    }

    #[test]
    fn only_a_compared_page_has_the_notes() {
        let source = ":source-highlighter: rouge\n\n[source,ruby,linenums]\n----\na\n----\n\n[mermaid]\n----\na\n----\n\n[unordered]\nA:: b\n";
        assert_eq!(notes(source).len(), 3);
        for rich in [true, false] {
            let page = render::render(source, rich);
            assert!(!page.compared && !page.html.contains("data-page"));
        }
    }
}
