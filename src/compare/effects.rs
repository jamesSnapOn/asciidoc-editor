//! Finds the changes that don't show on the page, such as a changed comment.
//!
//! A change doesn't show when the newer page looks the same without it. Each is
//! tried by itself, so two changes that only show together both count as ones
//! that don't.

use std::{collections::BTreeMap, ops::Range, sync::LazyLock};

use asciidoc_parser::{
    blocks::{Block, BlockSelector, FindBlocks, IsBlock},
    parser::{RenderContext, SvgFileHandler},
};
use regex::{Captures, Regex};

use crate::{
    diagram_edit::Diagram,
    document_settings,
    include_edit::compose::Composition,
    line_ends, media_properties,
    preview_variant::{self, Overrides},
    render,
    versions::{assemble::Assembled, diff::matches},
};

/// A group of changed lines in a file that both sides have.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hunk {
    pub file: String,
    /// Lines, counted from 0.
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The changed lines, file by file. How a line ends is no change, and neither
/// is whether the last one has an end: no writer sees that.
pub(crate) fn hunks(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    for (file, new) in new {
        let Some(old) = old.get(file).filter(|old| *old != new) else {
            continue;
        };
        let old: Vec<&str> = old.lines().collect();
        let new: Vec<&str> = new.lines().collect();
        let end = (old.len(), new.len());
        let mut from = (0, 0);
        for (at_old, at_new) in matches(&old, &new).into_iter().chain([end]) {
            if from != (at_old, at_new) {
                hunks.push(Hunk {
                    file: file.clone(),
                    old: from.0..at_old,
                    new: from.1..at_new,
                });
            }
            from = (at_old + 1, at_new + 1);
        }
    }
    hunks
}

/// The files in `new`, with the old lines in the place of one change.
pub(crate) fn without(
    new: &BTreeMap<String, String>,
    old: &BTreeMap<String, String>,
    hunk: &Hunk,
) -> BTreeMap<String, String> {
    let mut files = new.clone();
    if let (Some(text), Some(old)) = (files.get_mut(&hunk.file), old.get(&hunk.file)) {
        *text = undone(text, old, hunk);
    }
    files
}

fn undone(new: &str, old: &str, hunk: &Hunk) -> String {
    // A file with a single line doesn't tell how its lines end.
    let example = if new.contains('\n') { new } else { old };
    let ending = if line_ends::is_crlf(example) {
        "\r\n"
    } else {
        "\n"
    };
    let kept: Vec<&str> = new.split_inclusive('\n').collect();
    let back = old.lines().take(hunk.old.end).skip(hunk.old.start);
    let before = kept[..hunk.new.start].iter().copied();
    let after = kept[hunk.new.end..].iter().copied();
    let mut text = String::new();
    let mut last = "";
    for line in before.chain(back).chain(after) {
        text.push_str(line);
        if !line.ends_with('\n') {
            text.push_str(ending);
        }
        last = line;
    }
    let ended = if new.is_empty() { old } else { new }.ends_with('\n');
    // An empty line without an end would be no line.
    if !ended && !last.trim_end_matches(['\r', '\n']).is_empty() {
        text.truncate(text.trim_end_matches(['\r', '\n']).len());
    }
    text
}

/// What the editor writes on a page's elements about their place in the source.
const PLACES: [&str; 9] = [
    "data-source-line",
    "data-preview-parser-line",
    "data-preview-compound-cells",
    "data-preview-markdown-quote",
    "data-preview-image-line",
    "data-preview-playback-line",
    "data-edit-includes",
    "data-edit-media-line",
    "data-owned-line",
];

/// The markup of a page without the attributes that only say where something
/// stands in the source. The document's own can show, through a style in raw
/// markup, and so do those that the comparison notes.
pub(crate) fn look(html: &str) -> String {
    const ATTRIBUTE: &str = r#"[\s/]+([^\s"'=<>/]+)(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`]+))?"#;
    static TAGS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"<[A-Za-z][^\s/<>]*(?:{ATTRIBUTE})+[\s/]*>")).expect("tags")
    });
    static ATTRIBUTES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(ATTRIBUTE).expect("attributes"));
    let kept = |attribute: &Captures<'_>| {
        if PLACES.contains(&&attribute[1]) {
            String::new()
        } else {
            attribute[0].to_owned()
        }
    };
    let tag = |tag: &Captures<'_>| ATTRIBUTES.replace_all(&tag[0], kept).into_owned();
    TAGS.replace_all(html, tag).into_owned()
}

/// What a page is made from. Two that are equal look the same.
#[derive(PartialEq)]
struct Drawn {
    look: String,
    equations: bool,
    diagrams: Vec<(String, Option<Diagram>)>,
    media: [Vec<String>; 3],
    /// What the page's styles are chosen by.
    styles: [Option<String>; 3],
}

impl Drawn {
    /// Draws the document as the comparison does. `None` when a file that it
    /// includes isn't there.
    fn new(
        composition: &Composition,
        root: &str,
        files: &BTreeMap<String, String>,
        overrides: &Overrides,
    ) -> Option<Self> {
        let source = files.get(root)?;
        let composition = composition.with_files(files);
        let preview = render::render_compared(source, Some(&composition), overrides);
        if composition.is_incomplete() {
            return None;
        }
        let drawings = preview.html.contains("<span class=\"alt\">");
        let media = media(&composition, source, overrides, drawings);
        let diagrams = preview.diagrams.into_iter();
        let mut settings = document_settings::read(source).attributes;
        Some(Self {
            look: look(&preview.html),
            equations: preview.equations,
            diagrams: diagrams
                .map(|diagram| (diagram.style, diagram.diagram))
                .collect(),
            media,
            styles: ["pdf-theme", "pdf-themesdir", "doctype"].map(|name| settings.remove(name)),
        })
    }
}

/// Stands in the page for a drawing that is put in its markup. The editor has
/// no file for it, so its page shows a text instead, which says neither which
/// drawing it is nor how large.
#[derive(Debug)]
struct Drawing;

impl SvgFileHandler for Drawing {
    fn resolve_svg(&self, _target: &str, _context: &RenderContext) -> Option<String> {
        Some("<svg data-drawing></svg>".to_owned())
    }
}

/// The addresses of the pictures and recordings, the sizes of those that are
/// blocks, and the sizes of the drawings in a text. The page's markup doesn't
/// have all of them. `drawings` says whether it has any drawing.
fn media(
    composition: &Composition,
    source: &str,
    overrides: &Overrides,
    drawings: bool,
) -> [Vec<String>; 3] {
    static DRAWING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("<svg data-drawing[^>]*>").expect("drawings"));
    let options = preview_variant::configure(render::preview_options(), overrides);
    let options = composition.options(options, source).catalog_assets(true);
    let options = options.svg_file_handler(Drawing);
    let document = asciidoc_html5::load_with(source, &options);
    let mut sizes = Vec::new();
    // Also in table cells that hold a document of their own.
    let everywhere = BlockSelector::new().traverse_documents(true);
    for block in document.find_blocks(&everywhere) {
        let Block::Media(media) = block else {
            continue;
        };
        let own = media.macro_attrlist();
        for (name, place) in [("width", 2), ("height", 3)] {
            let size = own
                .named_or_positional_attribute(name, place)
                .or_else(|| block.attrlist()?.named_attribute(name));
            sizes.push(size.map(|size| size.value().to_owned()).unwrap_or_default());
        }
    }
    let html = drawings.then(|| asciidoc_html5::convert_document_with(&document, &options));
    let drawn = DRAWING.find_iter(html.as_deref().unwrap_or_default());
    [
        media_properties::addresses(&document),
        sizes,
        drawn.map(|tag| tag.as_str().to_owned()).collect(),
    ]
}

/// Tells which changes don't show on the newer page of a comparison.
pub(crate) struct Effects {
    /// The changes to ask about. There are none when an include is missing on
    /// one of the sides, because then nobody knows what the whole page shows.
    pub hunks: Vec<Hunk>,
    old: BTreeMap<String, String>,
    new: BTreeMap<String, String>,
    root: String,
    composition: Composition,
    overrides: Overrides,
    drawn: Option<Drawn>,
}

impl Effects {
    /// Draws the newer page once more, which takes about as long as one
    /// question. `overrides` are those that both sides were drawn with.
    pub fn new(old: &Assembled, new: &Assembled, overrides: &Overrides) -> Self {
        let root = new.documents[0].clone();
        let composition = &new.composition;
        let (old_files, new_files) = (old.composition.files(), composition.files());
        let mut hunks = Vec::new();
        if !old.incomplete && !new.incomplete {
            hunks = self::hunks(&old_files, &new_files);
        }
        let drawn = (!hunks.is_empty())
            .then(|| Drawn::new(composition, &root, &new_files, overrides))
            .flatten();
        if drawn.is_none() {
            hunks.clear();
        }
        Self {
            hunks,
            composition: composition.with_files(&new_files),
            old: old_files,
            new: new_files,
            root,
            overrides: overrides.clone(),
            drawn,
        }
    }

    /// Whether the change doesn't show. Draws the whole page.
    pub fn looks_the_same_without(&self, hunk: &Hunk) -> bool {
        let files = without(&self.new, &self.old, hunk);
        let drawn = Drawn::new(&self.composition, &self.root, &files, &self.overrides);
        drawn.is_some() && drawn == self.drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::versions::assemble::tests::{Folder, drawn};

    /// The files of a project. The first one is the document.
    type Files<'a> = &'a [(&'a str, &'a str)];

    fn map(files: Files) -> BTreeMap<String, String> {
        Folder::new(files).files
    }

    /// For each change, whether the newer document looks the same without it.
    fn judged_with(old: Files, new: Files, overrides: &Overrides) -> Vec<bool> {
        let drawn = |files: Files| drawn(&Folder::new(files), files[0].0, overrides);
        let (old, new) = (drawn(old), drawn(new));
        let effects = Effects::new(&old, &new, overrides);
        let hunks = effects.hunks.iter();
        hunks
            .map(|hunk| effects.looks_the_same_without(hunk))
            .collect()
    }

    fn judged(old: Files, new: Files) -> Vec<bool> {
        judged_with(old, new, &Overrides::new())
    }

    /// The same for a document without other files.
    fn alone(old: &str, new: &str) -> Vec<bool> {
        judged(&[("notes/one.txt", old)], &[("notes/one.txt", new)])
    }

    #[test]
    fn a_changed_comment_does_not_show() {
        assert_eq!(alone("One.\n\n// a\n", "One.\n\n// b\n"), [true]);
        assert_eq!(alone("One.\n", "// New.\n\nOne.\n"), [true]);
        assert_eq!(
            alone("One.\n\n////\nx\n////\n\nTwo.\n", "One.\n\nTwo.\n"),
            [true]
        );
    }

    #[test]
    fn a_changed_word_shows() {
        assert_eq!(alone("One word.\n", "One term.\n"), [false]);
        // Text that looks like a note for the editor is text.
        assert_eq!(
            alone(
                "----\n<p data-source-line=\"1\">\n----\n",
                "----\n<p data-source-line=\"2\">\n----\n"
            ),
            [false]
        );
    }

    #[test]
    fn a_changed_attribute_shows_only_where_it_is_used() {
        let text = |limit: &str, rest: &str| format!("= A\n:limit: {limit}\n\nText.\n{rest}");
        for (rest, same) in [
            ("", true),
            ("\nAt most {limit}.\n", false),
            ("\nifeval::[{limit} > 5]\nMany.\nendif::[]\n", false),
            ("\n// {limit}\n", true),
        ] {
            assert_eq!(alone(&text("5", rest), &text("6", rest)), [same], "{rest}");
        }
    }

    #[test]
    fn a_changed_attribute_in_a_document_with_includes() {
        let book = |limit: &str| format!("= Book\n:limit: {limit}\n\ninclude::in/a.asc[]\n");
        for (part, same) in [("Text.\n", true), ("At most {limit}.\n", false)] {
            let (old, new) = (book("5"), book("6"));
            assert_eq!(
                judged(
                    &[("book.adoc", &old), ("in/a.asc", part)],
                    &[("book.adoc", &new), ("in/a.asc", part)]
                ),
                [same],
                "{part}"
            );
        }
    }

    #[test]
    fn a_change_in_an_included_file() {
        let top = ("all/top.asciidoc", "= Top\n\ninclude::../a.ad[tag=x]\n");
        let middle = ("a.ad", "// tag::x[]\ninclude::b/b.txt[]\n// end::x[]\n");
        let old = [top, middle, ("b/b.txt", "// a\n\nOne.\n\nTwo.\n")];
        let new = [top, middle, ("b/b.txt", "// b\n\nOne.\n\nThree.\n")];
        assert_eq!(judged(&old, &new), [true, false]);
        // A part of the file that isn't included.
        let new = [top, ("a.ad", &format!("{}\nMore.\n", middle.1)), old[2]];
        assert_eq!(judged(&old, &new), [true]);
    }

    #[test]
    fn changes_in_one_file_are_judged_one_by_one() {
        assert_eq!(
            alone(
                "// a\n\nOne.\n\n// b\n\nTwo.\n",
                "// c\n\nUno.\n\n// d\n\nTwo.\n"
            ),
            [true, false, true]
        );
    }

    #[test]
    fn nothing_is_said_of_a_page_that_is_not_whole() {
        let old = "// a\n\ninclude::part.adoc[]\n";
        let new = "// b\n\ninclude::part.adoc[]\n";
        let part = ("part.adoc", "Part.\n");
        let gone = ("other.adoc", "");
        assert_eq!(
            judged(&[("m.ad", old), part], &[("m.ad", new), part]),
            [true]
        );
        assert!(judged(&[("m.ad", old), gone], &[("m.ad", new), gone]).is_empty());
        assert!(judged(&[("m.ad", old), part], &[("m.ad", new), gone]).is_empty());
        assert!(judged(&[("m.ad", old), gone], &[("m.ad", new), part]).is_empty());
    }

    #[test]
    fn an_include_that_only_the_older_side_has_shows() {
        // Without the change the newer document needs a file that it never
        // read, also when nothing of it would show.
        let old = [
            ("m.ad", "One.\n\ninclude::empty.txt[]\n"),
            ("empty.txt", "// Nothing.\n"),
        ];
        assert_eq!(judged(&old, &[("m.ad", "One.\n\n// Gone.\n")]), [false]);
        // Nothing stands on the page in the place of an optional one.
        let old = [
            ("m.ad", "One.\n\ninclude::more.txt[opts=optional]\n"),
            ("more.txt", "More.\n"),
        ];
        assert_eq!(judged(&old, &[("m.ad", "One.\n\n// Gone.\n")]), [false]);
    }

    #[test]
    fn what_the_markup_does_not_tell_shows_too() {
        for (old, new) in [
            // The number of the first line and the marked lines.
            (
                ":source-highlighter: rouge\n\n[source,ruby,linenums,start=3]\n----\na\n----\n",
                ":source-highlighter: rouge\n\n[source,ruby,linenums,start=4]\n----\na\n----\n",
            ),
            // The sign after a term.
            (
                "[unordered,subject-stop=)]\nA:: b\n",
                "[unordered,subject-stop=:]\nA:: b\n",
            ),
            // Where the pictures and recordings after it are.
            (
                "= A\n\n:imagesdir: one\n\nimage::a.png[]\n",
                "= A\n\n:imagesdir: two\n\nimage::a.png[]\n",
            ),
            (
                "= A\n\n:imagesdir: one\n\nvideo::a.mp4[]\n",
                "= A\n\n:imagesdir: two\n\nvideo::a.mp4[]\n",
            ),
            // The size of a drawing that is put in the page.
            (
                "image::a.svg[A,100,opts=inline]\n",
                "image::a.svg[A,200,opts=inline]\n",
            ),
            // Whether equations are drawn.
            ("= A\n:stem:\n\nText.\n", "= A\n\nText.\n"),
            // Whether a diagram is drawn.
            (
                "= A\n:graphviz-layout: neato\n\n[graphviz]\n----\ndigraph {\n  n1 [label=\"A\"];\n}\n----\n",
                "= A\n\n[graphviz]\n----\ndigraph {\n  n1 [label=\"A\"];\n}\n----\n",
            ),
            // What the page's styles are taken from.
            (
                "= A\n:pdf-theme: one\n\nText.\n",
                "= A\n:pdf-theme: two\n\nText.\n",
            ),
        ] {
            assert_eq!(alone(old, new), [false], "{new}");
        }
        // They don't stand in the way of a change that isn't one of them.
        let same = "= A\n:stem:\n:source-highlighter: rouge\n\n:imagesdir: one\n\nimage::a.svg[A,100,opts=inline]\n\nvideo::a.mp4[]\n\n[source,ruby,linenums]\n----\na\n----\n\n[graphviz]\n----\ndigraph {\n  n1 [label=\"A\"];\n}\n----\n";
        let more = same.replace("\n\n:imagesdir", "\n\n// Here.\n\n:imagesdir");
        assert_eq!(alone(same, &more), [true]);
    }

    /// The files that an include written with `{dir}` can lead to.
    const DIRECTORIES: [(&str, &str); 3] = [
        ("one/b.ad", "One.\n"),
        ("two/b.ad", "Two.\n"),
        ("b.ad", "Three.\n"),
    ];

    /// A file with a part that doesn't have the attribute it is written with.
    fn part(dir: &str, target: &str) -> String {
        format!(":dir: {dir}\n\n// tag::x[]\ninclude::{target}[]\n// end::x[]\n")
    }

    #[test]
    fn nothing_is_said_when_only_a_file_tells_where_an_include_leads() {
        let top = |before: &str| format!("= Top\n\n{before}\n\ninclude::part.txt[tag=x]\n");
        let (plain, set) = (top("// a"), top(":dir: p"));
        let (skipped, met) = (
            top("ifdef::nope[]\n:dir: p\nendif::[]"),
            top("ifndef::nope[]\n:dir: p\nendif::[]"),
        );
        let up = "{Dir}/../b.ad";
        let (one, two) = (part("one/p", up), part("two/p", up));
        let (inner_one, inner_two) = (part("one", "{dir}/b.ad"), part("two", "{dir}/b.ad"));
        let direct = part("one/p", "b.ad");
        for (old, new) in [
            // In the header of the file.
            ((&plain, &one), (&plain, &two)),
            ((&plain, &inner_one), (&plain, &inner_two)),
            // In the text before it, also in a condition.
            ((&plain, &one), (&set, &one)),
            ((&skipped, &one), (&met, &one)),
            // Not at all.
            ((&plain, &one), (&plain, &direct)),
        ] {
            let [one, two, plain] = DIRECTORIES;
            let old = [
                ("top.adoc", old.0.as_str()),
                ("part.txt", old.1),
                one,
                two,
                plain,
            ];
            let new = [
                ("top.adoc", new.0.as_str()),
                ("part.txt", new.1),
                one,
                two,
                plain,
            ];
            assert!(!judged(&old, &new).contains(&true), "{old:?} {new:?}");
            assert!(!judged(&new, &old).contains(&true), "{new:?} {old:?}");
        }
    }

    #[test]
    fn two_files_can_write_the_same_name_for_different_files() {
        // The first of them decides what the name leads to.
        let top = |set: &str| {
            format!(
                "= Top\n\n{set}\n\nifdef::p[]\ninclude::one.txt[tag=x]\nendif::[]\n\ninclude::two.txt[tag=x]\n\nifndef::p[]\ninclude::one.txt[tag=x]\nendif::[]\n"
            )
        };
        let (one, two) = (part("one", "{dir}/b.ad"), part("two", "{dir}/b.ad"));
        let files = |top| {
            [
                ("top.adoc", top),
                ("one.txt", one.as_str()),
                ("two.txt", &two),
                DIRECTORIES[0],
                DIRECTORIES[1],
            ]
        };
        let (old, new) = (top("// a"), top(":p:"));
        assert!(judged(&files(&old), &files(&new)).is_empty());
    }

    #[test]
    fn nothing_is_said_when_a_page_can_keep_a_file_from_its_first_drawing() {
        // With a condition above the title, the parser knows the attribute only
        // after `set.txt` is read. By then the page has another file for it.
        let new = "= Top\n:dir: one/p\n\ninclude::set.txt[]\n\ninclude::{dir}/../b.ad[]\n";
        let old = format!("ifdef::nope[]\nNo.\nendif::[]\n\n{new}");
        let set = ("set.txt", ":dir: p\n\nSet.\n");
        let [one, two, plain] = DIRECTORIES;
        let files = |top| [("top.adoc", top), set, one, two, plain];
        assert!(judged(&files(&old), &files(new)).is_empty());
        assert!(judged(&files(new), &files(&old)).is_empty());
    }

    #[test]
    fn an_attribute_that_the_parser_knows_can_lead_to_a_file() {
        for target in ["{dir}/b.ad", "./{dir}/b.ad", "two/../{dir}/b.ad"] {
            let top =
                |note: &str| format!("= Top\n:dir: one\n\n// {note}\n\ninclude::{target}[]\n");
            let (old, new) = (top("a"), top("b"));
            let [one, two, plain] = DIRECTORIES;
            let files = |top| [("top.adoc", top), one, two, plain];
            assert_eq!(judged(&files(&old), &files(&new)), [true], "{target}");
            let new = old.replace(":dir: one", ":dir: two/x");
            assert!(
                !judged(&files(&old), &files(&new)).contains(&true),
                "{target}"
            );
        }
    }

    #[test]
    fn a_drawing_that_is_put_in_the_page_shows_wherever_it_is() {
        for place in [
            "Text image:{} more.\n",
            "image::{}\n",
            "Text.footnote:[See image:{}.]\n",
            "|===\n|Cell image:{}\n|===\n",
            "[cols=\"a\"]\n|===\n|\nimage::{}\n|===\n",
            "[cols=\"a\"]\n|===\n|Cell image:{}\n|===\n",
        ] {
            let page = |picture: &str| place.replace("{}", picture);
            let old = page("a.svg[Key,100,opts=inline]");
            for (new, same) in [
                ("b.svg[Key,100,opts=inline]", false),
                ("a.svg[Key,200,opts=inline]", false),
                ("a.svg[Key,100,50,opts=inline]", false),
                // Only the publisher uses this.
                ("a.svg[Key,100,opts=inline,pdfwidth=5cm]", true),
            ] {
                assert_eq!(alone(&old, &page(new)), [same], "{} {new}", old);
            }
        }
    }

    #[test]
    fn other_pictures_do_not_change_an_answer() {
        let old = "image::a.png[A]\n\nimage::a.svg[A,opts=inline]\n\nText.\n";
        let new = old.replace("[A]", "[A,pdfwidth=5cm]");
        assert_eq!(alone(old, &new), [true]);
        assert_eq!(
            alone("image::a.png[A]\n", "image::a.png[A,pdfwidth=5cm]\n"),
            [true]
        );
    }

    #[test]
    fn an_attribute_of_raw_markup_can_show() {
        let page = |value: &str| {
            format!(
                "++++\n<style>p::after{{content:attr(data-a)}}</style>\n<p data-a=\"{value}\">x</p>\n++++\n"
            )
        };
        assert_eq!(alone(&page("1"), &page("2")), [false]);
    }

    #[test]
    fn a_change_is_judged_with_the_settings_of_the_comparison() {
        let old = [("a.adoc", "One.\n\nifdef::expert[]\nTwo.\nendif::[]\n")];
        let new = [("a.adoc", "One.\n\nifdef::expert[]\nThree.\nendif::[]\n")];
        assert_eq!(judged(&old, &new), [true]);
        let expert = Overrides::from([("expert".into(), Some(String::new()))]);
        assert_eq!(judged_with(&old, &new, &expert), [false]);
    }

    fn hunk(file: &str, old: Range<usize>, new: Range<usize>) -> Hunk {
        let file = file.to_owned();
        Hunk { file, old, new }
    }

    #[test]
    fn finds_the_changed_lines_of_the_files_on_both_sides() {
        let old = map(&[
            ("a.txt", "one\ntwo\nthree\n"),
            ("b/c.ad", "x\n"),
            ("only-old.adoc", "x\n"),
            ("same.asc", "x\n"),
        ]);
        let new = map(&[
            ("a.txt", "zero\none\n2\n3\n"),
            ("b/c.ad", ""),
            ("only-new.adoc", "x\n"),
            ("same.asc", "x\n"),
        ]);
        assert_eq!(
            hunks(&old, &new),
            [
                hunk("a.txt", 0..0, 0..1),
                hunk("a.txt", 1..3, 2..4),
                hunk("b/c.ad", 0..1, 0..0),
            ]
        );
    }

    #[test]
    fn line_ends_are_no_change() {
        for (old, new) in [("a\r\nb\r\n", "a\nb\n"), ("a\nb", "a\nb\n"), ("a", "a\r\n")] {
            let (old, new) = (map(&[("f.ad", old)]), map(&[("f.ad", new)]));
            assert_eq!(hunks(&old, &new), []);
            assert_eq!(hunks(&new, &old), []);
        }
        // An empty line at the end is a line.
        let (old, new) = (map(&[("f.ad", "a\n")]), map(&[("f.ad", "a\n\n")]));
        assert_eq!(hunks(&old, &new), [hunk("f.ad", 1..1, 1..2)]);
    }

    #[test]
    fn puts_the_old_lines_back() {
        for (old, new, change, expected) in [
            ("a\nb\n", "x\nb\n", (0..1, 0..1), "a\nb\n"),
            ("a\nb\nc\n", "a\nc\n", (1..2, 1..1), "a\nb\nc\n"),
            ("a\nb\n", "a\nx\ny\n", (1..2, 1..3), "a\nb\n"),
            // The last line has no end.
            ("a\nb\n", "a\nx", (1..2, 1..2), "a\nb"),
            ("a\nb", "a\nx\n", (1..2, 1..2), "a\nb\n"),
            ("a\nb\n", "a", (1..2, 1..1), "a\nb"),
            ("a", "a\nx", (1..1, 1..2), "a"),
            ("a\n\n", "a", (1..2, 1..1), "a\n\n"),
            // As the rest of the file has them.
            (
                "a\nb\nc\n",
                "a\r\nx\r\nc\r\n",
                (1..2, 1..2),
                "a\r\nb\r\nc\r\n",
            ),
            ("a\r\nb\r\nc", "a\nx\nc", (1..2, 1..2), "a\nb\nc"),
            // One of them has no lines at all.
            ("\r\na\r\n", "", (0..2, 0..0), "\r\na\r\n"),
            ("", "x\ny\n", (0..0, 0..2), ""),
        ] {
            let old = map(&[("f.ad", old), ("other.txt", "old\n")]);
            let new = map(&[("f.ad", new), ("other.txt", "new\n")]);
            let undone = without(&new, &old, &hunk("f.ad", change.0, change.1));
            assert_eq!(undone["f.ad"], expected);
            assert_eq!(undone["other.txt"], "new\n");
        }
    }

    #[test]
    fn putting_all_the_old_lines_back_gives_the_old_file() {
        // Every text of up to four lines that are empty, `a` or `b`.
        let mut texts = vec![String::new()];
        for from in 0..40 {
            for line in ["\n", "a\n", "b\n"] {
                texts.push(format!("{}{line}", texts[from]));
            }
        }
        for old in &texts {
            for new in &texts {
                let old = map(&[("f.ad", old)]);
                let mut files = map(&[("f.ad", new)]);
                // From the last one, so that the others stay where they are.
                for hunk in hunks(&old, &files).iter().rev() {
                    files = without(&files, &old, hunk);
                }
                assert_eq!(files, old, "{new:?}");
            }
        }
    }

    #[test]
    fn the_look_is_the_markup_without_notes_on_the_source() {
        assert_eq!(
            look(
                "<div class=\"a\" data-source-line=\"3\" id=x data-owned-line><hr data-edit-includes='>'/>b</div>"
            ),
            "<div class=\"a\" id=x><hr/>b</div>"
        );
        for kept in [
            "a data-source-line=\"1\" b",
            "<pre>&lt;p data-source-line=\"1\"&gt;</pre>",
            "<p title=\"a data-source-line='1' b\">c</p>",
            // Of the document itself.
            "<p data-x=\"1\">c</p>",
            // What the comparison shows of them.
            "<div data-page-first-line=\"7\">c</div>",
            "<i class=\"conum\" data-value=\"1\"></i>",
            "a < b data-source-line=\"1\">",
        ] {
            assert_eq!(look(kept), kept);
        }
    }
}
