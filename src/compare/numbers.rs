//! Tells the numbers that a page made by itself from those that a writer typed.
//!
//! On the page the two look the same: `Table 3. ` can be the page's caption, or
//! the start of a title that the writer typed. Only the parsed document knows,
//! so its numbers are noted on the page's elements before the page is shown.

use std::sync::LazyLock;

use asciidoc_parser::{
    Document,
    blocks::{Block, BlockSelector, FindBlocks, IsBlock, ListItemMarker, TableCellContent},
    document::InterpretedValue,
    inlines::{InlineNode, RefVariant},
    parser::XrefStyle,
};
use regex::Regex;

use crate::versions::diff::matches;

/// The text that the page wrote at the start of an element, up to and with the
/// number. On a heading and a caption that is all of it, with the space after:
/// `Table 3. `. In a reference it is what the page calls the place that it
/// leads to: `Table 3`. On a callout it is the number.
pub(super) const NUMBER: &str = "data-page-number";

/// One element that can have a number of the page's own.
struct Place {
    /// What tells it from the others of its sort.
    key: String,
    number: Option<String>,
}

#[derive(Default)]
struct Places {
    titles: Vec<Place>,
    references: Vec<Place>,
    callouts: Vec<Place>,
}

/// Notes the numbers that `document` made by itself in its `html`.
pub(super) fn mark(html: String, document: &Document<'_>) -> String {
    let places = Places::of(document);
    let mut notes: Vec<(usize, String)> = Vec::new();
    for (places, found) in [
        (places.titles, titles(&html)),
        (places.references, references(&html)),
        (places.callouts, callouts(&html)),
    ] {
        if places.iter().all(|place| place.number.is_none()) {
            continue;
        }
        // A page can have more of them than the document, from raw markup, and
        // fewer, when a block isn't shown.
        let expected: Vec<&str> = places.iter().map(|place| place.key.as_str()).collect();
        let shown: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
        for (place, element) in matches(&expected, &shown) {
            if let Some(number) = &places[place].number {
                notes.push((found[element].1, number.clone()));
            }
        }
    }
    if notes.is_empty() {
        return html;
    }
    notes.sort_unstable();
    let mut marked = String::with_capacity(html.len() + notes.len() * 40);
    let mut from = 0;
    for (at, number) in notes {
        marked.push_str(&html[from..at]);
        let number = html_escape::encode_double_quoted_attribute(&number);
        marked.push_str(&format!(" {NUMBER}=\"{number}\""));
        from = at;
    }
    marked.push_str(&html[from..]);
    marked
}

impl Places {
    fn of(document: &Document<'_>) -> Self {
        let mut places = Self::default();
        // A document can replace all captions with a text of its own.
        let own_caption = !matches!(document.attribute_value("caption"), InterpretedValue::Unset);
        // Notes are shown at the end of the page.
        let mut notes = Vec::new();
        // Also in table cells that hold a document of their own.
        let everywhere = BlockSelector::new().traverse_documents(true);
        for block in document.find_blocks(&everywhere) {
            places.title(block, own_caption);
            if let Block::Section(section) = block {
                places.inlines(section.section_title_inlines(), &mut notes);
                continue;
            }
            if let Some(title) = block.title_content() {
                places.inlines(title.inlines(), &mut notes);
            }
            match block {
                Block::ListItem(item) => {
                    if let ListItemMarker::DefinedTerm { term, .. } = item.list_item_marker() {
                        places.inlines(term.inlines(), &mut notes);
                    }
                }
                Block::Table(table) => {
                    let head = table.header_row().into_iter();
                    let rows = head.chain(table.body_rows()).chain(table.footer_row());
                    for cell in rows.flat_map(|row| row.cells()) {
                        if let TableCellContent::Simple(content) = cell.content() {
                            places.inlines(content.inlines(), &mut notes);
                        }
                    }
                }
                _ => places.inlines(block.inlines().unwrap_or_default(), &mut notes),
            }
        }
        places.references.append(&mut notes);
        places
    }

    fn title(&mut self, block: &Block<'_>, own_caption: bool) {
        let (number, title) = if let Block::Section(section) = block {
            let number = section.section_number().map(|number| format!("{number}. "));
            (
                block.caption().map(str::to_owned).or(number),
                section.section_title(),
            )
        } else {
            let Some(title) = block.title() else {
                return;
            };
            (block.caption().map(str::to_owned), title)
        };
        let number = number.map(|number| plain(&number)).unwrap_or_default();
        // A caption that the writer typed isn't counted. A counter that was set
        // to a letter has no number either, but the page still counts it.
        let typed = !matches!(block, Block::Section(_))
            && block.number().is_none()
            && (own_caption || attribute(block, "caption").is_some());
        self.titles.push(Place {
            key: format!("{number}{}", plain(title)),
            number: (!typed && !number.trim().is_empty()).then_some(number),
        });
    }

    fn inlines(&mut self, nodes: &[InlineNode<'_>], notes: &mut Vec<Place>) {
        for node in nodes {
            match node {
                InlineNode::Styled(styled) => self.inlines(&styled.children, notes),
                InlineNode::Footnote(note) => {
                    let before = std::mem::take(&mut self.references);
                    self.inlines(&note.children, notes);
                    notes.append(&mut self.references);
                    self.references = before;
                }
                InlineNode::Callout(callout) => {
                    let number = callout.number.to_string();
                    // `<.>` counts itself, `<1>` is typed.
                    let counted = callout.location.data().contains('.');
                    self.callouts.push(Place {
                        number: counted.then(|| number.clone()),
                        key: number,
                    });
                }
                InlineNode::Ref(reference) => {
                    let resolved = reference.resolved.as_ref();
                    let address = match (&reference.variant, resolved) {
                        (RefVariant::Xref, Some(resolved)) => resolved.href.clone(),
                        (RefVariant::Xref, None) => format!("#{}", reference.target),
                        (RefVariant::Link, _) => reference.target.to_string(),
                    };
                    if address.starts_with('#') {
                        let style = reference.xrefstyle;
                        let named = matches!(style, Some(XrefStyle::Full | XrefStyle::Short));
                        let typed = reference.children.iter().any(|child| {
                            !matches!(child, InlineNode::Text { value, .. } if value.is_empty())
                        });
                        self.references.push(Place {
                            key: html_escape::decode_html_entities(&address).into_owned(),
                            number: resolved
                                .and_then(|resolved| resolved.signifier.as_ref())
                                .filter(|_| named && !typed)
                                .map(|signifier| plain(&signifier.label)),
                        });
                    }
                    self.inlines(&reference.children, notes);
                }
                _ => {}
            }
        }
    }
}

fn attribute<'a>(block: &'a Block<'a>, name: &str) -> Option<&'a str> {
    let own = match block {
        Block::Media(media) => media.macro_attrlist().named_attribute(name),
        _ => None,
    };
    own.or_else(|| block.attrlist()?.named_attribute(name))
        .map(|attribute| attribute.value())
}

/// What the reader sees of a piece of markup.
pub(super) fn plain(html: &str) -> String {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^<>]*>").expect("tags"));
    let text = TAGS.replace_all(html, "");
    html_escape::decode_html_entities(&text).into_owned()
}

/// Each found element: what it says, and where a note goes in its tag.
type Elements = Vec<(String, usize)>;

/// Headings and captions.
fn titles(html: &str) -> Elements {
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<(?:(h[1-6])(?: [^<>]*)?|(caption|div) class="title")>"#).expect("titles")
    });
    let starts = START.captures_iter(html).filter_map(|found| {
        let name = found.get(1).or(found.get(2))?;
        let from = found.get(0)?.end();
        let length = html[from..].find(&format!("</{}>", name.as_str()))?;
        Some((plain(&html[from..from + length]), name.end()))
    });
    starts.collect()
}

/// Links to a place on the same page, except those in a table of contents.
fn references(html: &str) -> Elements {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r##"<a href="(#[^"]*)""##).expect("links"));
    let links = LINK.captures_iter(html).filter_map(|found| {
        let tag = found.get(0)?;
        let address = html_escape::decode_html_entities(found.get(1)?.as_str());
        (!html[..tag.start()].ends_with("<li>")).then(|| (address.into_owned(), tag.end()))
    });
    links.collect()
}

/// Callouts in a listing. Those in the list below it have no brackets.
fn callouts(html: &str) -> Elements {
    static CALLOUT: LazyLock<Regex> = LazyLock::new(|| {
        let forms = [
            r#"<b( class="conum")>\([0-9]+\)</b>"#,
            r#"<i class="conum" data-value="[0-9]+"></i><b()>\([0-9]+\)</b>"#,
            r#"<img( src="[^"]*callouts/[0-9]+\.[^"]*" alt="[0-9]+")>"#,
        ];
        Regex::new(&forms.join("|")).expect("callouts")
    });
    let found = CALLOUT.captures_iter(html).filter_map(|found| {
        let all = found.get(0)?;
        if html[..all.start()].ends_with("<td>") {
            return None;
        }
        let at = (1..=3).find_map(|form| found.get(form))?.start();
        let ends = |c: char| !c.is_ascii_digit();
        // The number stands last in every form.
        let number = all.as_str().trim_end_matches("</b>").trim_end_matches(ends);
        let from = number.rfind(ends).map_or(0, |at| at + 1);
        Some((number[from..].to_owned(), at))
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use crate::render;

    fn rendered(source: &str) -> String {
        render::render_compared(source, None, &Default::default()).html
    }

    /// What the page shows in each element with a number of its own, and the
    /// number.
    fn numbers(source: &str) -> Vec<(String, String)> {
        let html = rendered(source);
        html.match_indices(" data-page-number=\"")
            .map(|(at, note)| {
                let from = at + note.len();
                let to = from + html[from..].find('"').unwrap();
                let tag = html[..at].rfind('<').unwrap();
                let name = html[tag + 1..].split([' ', '>']).next().unwrap();
                let start = to + html[to..].find('>').unwrap() + 1;
                let end = html[start..].find(&format!("</{name}>")).unwrap();
                (
                    super::plain(&html[from..to]),
                    super::plain(&html[start..start + end]),
                )
            })
            .collect()
    }

    fn assert_numbers(source: &str, expected: &[(&str, &str)]) {
        let expected: Vec<(String, String)> = expected
            .iter()
            .map(|(number, text)| (number.to_string(), text.to_string()))
            .collect();
        assert_eq!(numbers(source), expected, "{source}");
    }

    #[test]
    fn only_a_compared_page_has_the_notes() {
        let source = ":sectnums:\n\n== Roof\n\n.Sizes\n|===\n|a\n|===\n";
        assert_eq!(numbers(source).len(), 2);
        for rich in [true, false] {
            assert!(!render::render(source, rich).html.contains("data-page"));
        }
        // Without a number of its own a page stays as it is.
        let plain = "== 1. Roof\n\nText.\n";
        assert_eq!(rendered(plain), render::render(plain, false).html);
    }

    #[test]
    fn sections_are_numbered_only_where_the_document_says_so() {
        assert_numbers(
            "= Guide\n\n== 3. Vents\n\nOpen.\n\n:sectnums:\n\n== Roof\n\n=== 1. Vents & fans\n\nText.\n\n:sectnums!:\n\n== 1. Roof\n\nText.\n\n[appendix]\n== Parts\n\nText.\n",
            &[
                ("1. ", "1. Roof"),
                ("1.1. ", "1.1. 1. Vents & fans"),
                ("Appendix A: ", "Appendix A: Parts"),
            ],
        );
    }

    #[test]
    fn chapters_and_parts_have_their_labels() {
        assert_numbers(
            "= Book\n:doctype: book\n:sectnums:\n:partnums:\n:chapter-signifier: Kapitel\n:sectanchors:\n:sectlinks:\n\n= Start\n\n== *First* steps\n\nText.\n\n=== Tools\n\nText.\n\n[discrete]\n=== 2. Loose\n",
            &[
                ("I: ", "I: Start"),
                ("Kapitel 1. ", "Kapitel 1. First steps"),
                ("1.1. ", "1.1. Tools"),
            ],
        );
    }

    #[test]
    fn captions_that_the_writer_typed_have_no_number() {
        assert_numbers(
            ":listing-caption: Kod\n:table-caption: Tabell\n\n.Sizes\n|===\n|a\n|===\n\n[caption=\"Table 9. \"]\n.Typed\n|===\n|a\n|===\n\n.Table 7. Also typed\nA paragraph.\n\n.Start\n----\nrun\n----\n\n.A pump\nimage::pump.png[]\n\n.Try\n====\n.Inner\nimage::pump.png[]\n====\n\n.More\n[%collapsible]\n====\nText.\n====\n",
            &[
                ("Tabell 1. ", "Tabell 1. Sizes"),
                ("Kod 1. ", "Kod 1. Start"),
                ("Figure 1. ", "Figure 1. A pump"),
                ("Example 1. ", "Example 1. Try"),
                ("Figure 2. ", "Figure 2. Inner"),
            ],
        );
        assert_numbers(
            ":figure-caption!:\n\n.Table 1. A pump\nimage::pump.png[]\n",
            &[],
        );
        assert_numbers(":caption: Table 4.\n\n.Sizes\n|===\n|a\n|===\n", &[]);
        assert_numbers(
            ":table-number: C\n\n.Sizes\n|===\n|a\n|===\n",
            &[("Table D. ", "Table D. Sizes")],
        );
    }

    #[test]
    fn tables_in_cells_and_raw_markup_dont_shift_the_numbers() {
        assert_numbers(
            "= Notes\n:sectnums:\n\n++++\n<h2>1. Raw</h2>\n<div class=\"title\">Table 1. Raw</div>\n++++\n\n== One\n\n.Outer\n[cols=\"a\"]\n|===\n|\n.Inner\n!===\n!x\n!===\n|===\n\n== Two\n\n.Last\n|===\n|x\n|===\n",
            &[
                ("1. ", "1. One"),
                ("Table 1. ", "Table 1. Outer"),
                ("Table 2. ", "Table 2. Inner"),
                ("2. ", "2. Two"),
                ("Table 3. ", "Table 3. Last"),
            ],
        );
    }

    #[test]
    fn a_reference_that_the_page_wrote_is_told_from_a_typed_one() {
        assert_numbers(
            "= Notes\n:sectnums:\n:toc:\n:xrefstyle: short\n\n== One\n\nSee <<sizes>>, <<sizes,Table 1>> and xref:_one[xrefstyle=full].\n\n* Also <<_one>>.\n\n[#sizes]\n.Sizes\n|===\n|<<sizes>>\n|===\n",
            &[
                ("1. ", "1. One"),
                ("Table 1", "Table 1"),
                ("Section 1", "Section 1, \u{201c}One\u{201d}"),
                ("Section 1", "Section 1"),
                ("Table 1. ", "Table 1. Sizes"),
                ("Table 1", "Table 1"),
            ],
        );
        // Without a style a reference shows the title alone.
        assert_numbers(
            "[#sizes]\n.Sizes\n|===\n|a\n|===\n\nSee <<sizes>>.\n",
            &[("Table 1. ", "Table 1. Sizes")],
        );
    }

    #[test]
    fn callouts_that_count_themselves_are_told_from_typed_ones() {
        for icons in ["", ":icons: font\n\n"] {
            assert_numbers(
                &format!(
                    "{icons}----\na <.>\nb <.>\n----\n<.> A\n<.> B\n\n----\nc <1>\n----\n<1> C\n"
                ),
                &[("1", "(1)"), ("2", "(2)")],
            );
        }
    }
}
