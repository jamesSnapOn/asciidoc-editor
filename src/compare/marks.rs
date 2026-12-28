//! Puts the marks of a comparison on two pages.
//!
//! Everything that is put on a page is either an element with [`ADDED`] or an
//! attribute that begins with that name. The page's own nodes stay the same
//! ones, so that nothing on it loads or starts again.

use std::{collections::BTreeMap, ops::Range};

use js_sys::{Array, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, HtmlElement, Node, Text};

use super::{
    blocks::{PICTURE, Run, Shown},
    matching::{Block, Kind, Pair, Ranges, changed_block_words, match_blocks},
    notes::DIAGRAM,
    page::{ADDED, Found, Page, read},
    references,
};
use crate::{i18n::text_in, style};

/// What became of a block, on the element that shows it.
const MARK: &str = "data-compare-mark";
/// On the blocks and the boxes of the change that the reader has come to. Its
/// value is `part` when one line goes around several of them.
const CURRENT: &str = "data-compare-current";
/// On a part of the page that is left out for now.
const HIDDEN: &str = "data-compare-hidden";

const STYLE: &str = include_str!("../../assets/compare-page.css");

/// The two pages of a comparison. The old one stands to the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Old,
    New,
}

/// A page that is ready to be shown, and where its files come from.
#[derive(Clone, Copy)]
pub(crate) struct Drawn<'a> {
    pub content: &'a Element,
    /// The content id of each project file, by its path.
    pub pictures: &'a BTreeMap<String, Option<String>>,
    pub assets_root: &'a str,
}

/// The marks on two pages.
pub(crate) struct Marks {
    pages: [Page; 2],
    pairs: Vec<Pair>,
    /// For each pair, what shows it on the old page and on the new one.
    places: Vec<[Element; 2]>,
    changes: Vec<Change>,
    current: Option<usize>,
    /// The line around the current change on each page, if it has more blocks.
    outlines: [Element; 2],
    /// The stretches of sections without a change on each page.
    quiet: [Vec<Quiet>; 2],
    /// The lines that stand for them while they are left out.
    lines: Vec<Element>,
}

/// A change as a reader counts them.
struct Change {
    /// The pairs that it is made of, see [`runs`].
    pairs: Range<usize>,
    /// What happened, in a word or two.
    label: &'static str,
}

/// Sections next to each other without a change.
struct Quiet {
    elements: Vec<Element>,
    line: String,
}

/// A text with marks in it. The node keeps what stands before the first.
struct Split {
    node: Text,
    /// The nodes that took over the rest, each from this place on. Counted as
    /// the browser does.
    parts: Vec<(u32, Text)>,
}

/// A stretch of code that is highlighted without any element around it.
struct Highlighted {
    range: web_sys::Range,
    start: (Node, u32),
    end: (Node, u32),
}

/// Gives a page the looks of the marks, and of what else the comparison adds.
pub(super) fn adopt_style(page: &Document) {
    if let Err(error) = style::adopt(page, STYLE, "asciidoc-editor-compare-page") {
        web_sys::console::error_1(&error);
    }
}

impl Marks {
    /// Compares two pages and marks the changes on them, the old page first.
    ///
    /// All in one go, because a page isn't finished when it is first shown: a
    /// picture that turns out to be missing gives way to its text later. A
    /// mark for a picture that is gone by then would show nowhere.
    pub(crate) fn put(drawn: [Drawn; 2], swedish: bool) -> Self {
        let pages = drawn.map(|page| read(page.content, page.pictures, page.assets_root));
        let mut pairs = match_blocks(&pages[0].blocks, &pages[1].blocks);
        // The references that lead elsewhere, for the pairs that have any.
        let elsewhere = references::led_elsewhere(
            [&pages[0].blocks, &pages[1].blocks],
            [&pages[0].links, &pages[1].links],
            &mut pairs,
        );
        let contents = drawn.map(|page| page.content);
        let documents =
            contents.map(|content| content.owner_document().expect("a page is in a document"));
        let writers = [
            Writer::new(&documents[0], Side::Old, swedish),
            Writer::new(&documents[1], Side::New, swedish),
        ];
        let highlights = [0, 1].map(|at: usize| Highlighted::all(&documents[at]));
        let mut splits = [Vec::new(), Vec::new()];
        let [old, new] = &pages;

        // What shows each block that a page has. The boxes come after.
        let mut places: Vec<[Option<Element>; 2]> = Vec::with_capacity(pairs.len());
        let mut labels = vec![""; pairs.len()];
        for (at, pair) in pairs.iter().enumerate() {
            places.push(match *pair {
                Pair::Same(i, j) => {
                    let place = |at: usize, block: &Found| match block.stretch {
                        // Its element holds other blocks too, so a box beside
                        // that would stand at the wrong place.
                        Some(_) => writers[at].host(block),
                        None => block.element.clone(),
                    };
                    let shown = [place(0, &old.blocks[i]), place(1, &new.blocks[j])];
                    shown.map(Some)
                }
                Pair::Changed(i, j) => {
                    let (a, b) = (&old.blocks[i], &new.blocks[j]);
                    let words = changed_pieces(a, b, elsewhere.get(&at));
                    let tag = tag(a, b, words.iter().any(|words| !words.is_empty()));
                    labels[at] = tag.unwrap_or("Changed");
                    let mut shown = [None, None];
                    for (at, block) in [a, b].into_iter().enumerate() {
                        let writer = &writers[at];
                        // Before the words, which put more nodes beside its own.
                        let host = writer.host(block);
                        writer.words(&words[at], &mut splits[at]);
                        writer.bar(&host, block.block.kind, "changed", tag);
                        shown[at] = Some(host);
                    }
                    shown
                }
                Pair::Removed(i) => {
                    let block = &old.blocks[i];
                    labels[at] = "Removed";
                    [Some(writers[0].whole(block, "removed", "Removed")), None]
                }
                Pair::Added(j) => {
                    let block = &new.blocks[j];
                    labels[at] = "Added";
                    [None, Some(writers[1].whole(block, "added", "Added"))]
                }
            });
        }
        for at in [0, 1] {
            boxes(at, &mut places, contents, &writers[at]);
            keep_highlights(&highlights[at], &splits[at]);
        }
        let places: Vec<[Element; 2]> = places
            .into_iter()
            .map(|place| place.map(|shown| shown.expect("each pair has a place on both pages")))
            .collect();

        let changes: Vec<Change> = runs(&pairs, [&old.outline(), &new.outline()])
            .into_iter()
            .map(|pairs| Change {
                label: labels[pairs.start],
                pairs,
            })
            .collect();
        for change in &changes {
            for places in &places[change.pairs.clone()] {
                for (place, content) in places.iter().zip(contents) {
                    open_around(place, content);
                }
            }
        }
        let quiet = quiet([old, new], &pairs, &places, swedish);
        let outlines = [0, 1].map(|at: usize| {
            let outline = writers[at].element("div", "outline");
            let _ = contents[at].append_child(&outline);
            outline
        });
        Self {
            pages,
            pairs,
            places,
            changes,
            current: None,
            outlines,
            quiet,
            lines: Vec::new(),
        }
    }

    /// How many changes there are.
    pub(crate) fn count(&self) -> usize {
        self.changes.len()
    }

    /// What happened in a change, what to know it by, and how many more blocks
    /// it has than the one with that text.
    pub(crate) fn describe(&self, change: usize) -> (&'static str, String, usize) {
        let Change { pairs, label } = &self.changes[change];
        let mut texts = self.pairs[pairs.clone()].iter().map(|pair| self.text(pair));
        let text = texts.find(|text| !text.is_empty()).unwrap_or_default();
        (label, text, pairs.len() - 1)
    }

    /// The text of a block, or the one that stands in for its picture. The new
    /// page's, if it has the block.
    fn text(&self, pair: &Pair) -> String {
        let found = match *pair {
            Pair::Same(_, at) | Pair::Changed(_, at) | Pair::Added(at) => &self.pages[1].blocks[at],
            Pair::Removed(at) => &self.pages[0].blocks[at],
        };
        // Without the signs that the converter puts around an equation.
        let mut text = found.block.text.clone();
        for sign in [r"\$", r"\(", r"\)", r"\[", r"\]"] {
            text = text.replace(sign, "");
        }
        let mut text = in_one_line(&text);
        if text.is_empty()
            && let Some(picture) = found.pictures.first()
        {
            let picture: &Element = picture.unchecked_ref();
            let known = ["alt", "title", "aria-label"];
            let known = known.iter().find_map(|name| picture.get_attribute(name));
            text = in_one_line(&known.unwrap_or_default());
        }
        text
    }

    /// What shows a change on a page: its first block, or the box where the
    /// page doesn't have it.
    pub(crate) fn place(&self, change: usize, side: Side) -> Option<&Element> {
        let change = self.changes.get(change)?;
        Some(&self.places[change.pairs.start][side as usize])
    }

    /// Shows which change the reader has come to, on both pages.
    pub(crate) fn set_current(&mut self, change: Option<usize>) {
        for (change, on) in [(self.current, false), (change, true)] {
            let Some(Change { pairs, .. }) = change.and_then(|at| self.changes.get(at)) else {
                continue;
            };
            let value = if pairs.len() > 1 { "part" } else { "" };
            for place in self.places[pairs.clone()].iter().flatten() {
                let _ = match on {
                    true => place.set_attribute(CURRENT, value),
                    false => place.remove_attribute(CURRENT),
                };
            }
        }
        self.current = change;
        self.outline();
    }

    /// Draws one line around all the blocks of the current change, if it has
    /// more than one. Draw it again after anything on a page got another size.
    pub(crate) fn outline(&self) {
        let pairs = self.current.and_then(|change| self.changes.get(change));
        let pairs = pairs.map(|change| change.pairs.clone());
        let places = &self.places[pairs.filter(|pairs| pairs.len() > 1).unwrap_or_default()];
        for (at, outline) in self.outlines.iter().enumerate() {
            let shown = places
                .iter()
                .map(|places| places[at].get_bounding_client_rect());
            let shown = shown.filter(|place| place.height() > 0.);
            let sides =
                shown.map(|place| [place.left(), place.top(), place.right(), place.bottom()]);
            let around = sides.reduce(|[a, b, c, d], [left, top, right, bottom]| {
                [a.min(left), b.min(top), c.max(right), d.max(bottom)]
            });
            let style = outline.unchecked_ref::<HtmlElement>().style();
            let set = |name: &str, value: f64| {
                let _ = style.set_property(name, &format!("{value}px"));
            };
            let Some([left, top, right, bottom]) = around else {
                let _ = style.set_property("display", "none");
                continue;
            };
            let _ = style.set_property("display", "block");
            // Counted from wherever the page's own styles make it start.
            set("left", 0.);
            set("top", 0.);
            let origin = outline.get_bounding_client_rect();
            set("left", left - origin.left());
            set("top", top - origin.top());
            set("width", right - left);
            set("height", bottom - top);
        }
    }

    /// Leaves out the sections without a change, with a line that names them
    /// in their place, or shows them again.
    pub(crate) fn show_only_changed(&mut self, on: bool) {
        for line in self.lines.drain(..) {
            line.remove();
        }
        for quiet in self.quiet.iter().flatten() {
            for element in &quiet.elements {
                let _ = match on {
                    true => element.set_attribute(HIDDEN, ""),
                    false => element.remove_attribute(HIDDEN),
                };
            }
            if !on {
                continue;
            }
            let first = &quiet.elements[0];
            if let Some(document) = first.owner_document()
                && let Some(line) = element(&document, "p", "line")
                && let Some(parent) = first.parent_node()
            {
                line.set_text_content(Some(&quiet.line));
                let _ = parent.insert_before(&line, Some(first));
                self.lines.push(line);
            }
        }
    }

    /// The heights of the places that both pages have now, old page first,
    /// from the top down. For [`super::scroll::counterpart`]. Read them again
    /// after anything on a page got another size.
    pub(crate) fn anchors(&self) -> Vec<(f64, f64)> {
        let Some(first) = self.places.first() else {
            return Vec::new();
        };
        let origin = |place: &Element| -> f64 {
            let root = place
                .owner_document()
                .and_then(|page| page.document_element());
            root.map_or(0., |root| root.get_bounding_client_rect().top())
        };
        let origins = [origin(&first[0]), origin(&first[1])];
        let mut anchors: Vec<(f64, f64)> = Vec::with_capacity(self.places.len());
        for [old, new] in &self.places {
            let tops = [(old, origins[0]), (new, origins[1])].map(|(place, origin)| {
                let shown = place.get_bounding_client_rect();
                let seen = shown.height() > 0. || shown.width() > 0.;
                seen.then(|| shown.top() - origin)
            });
            if let [Some(a), Some(b)] = tops
                && anchors.last().is_none_or(|(x, y)| a > *x && b > *y)
            {
                anchors.push((a, b));
            }
        }
        anchors
    }
}

/// The section of each block of a page, and whether the block is the heading
/// that opens it. Then the section around each section.
type Outline = (Vec<(Option<usize>, bool)>, Vec<Option<usize>>);

impl Page {
    fn outline(&self) -> Outline {
        let mut before = None;
        let blocks = self.blocks.iter().map(|found| {
            let opens = found.block.kind == Kind::Heading && found.section != before;
            before = found.section;
            (found.section, opens)
        });
        let blocks = blocks.collect();
        (blocks, self.sections.iter().map(|s| s.parent).collect())
    }
}

/// The changes as a reader counts them, each with its pairs. Blocks next to
/// each other in a section are one change when all of them are new, or all of
/// them are gone. A section with its heading is one, with all that is in it.
fn runs(pairs: &[Pair], outlines: [&Outline; 2]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    // The page of the last run, its section, and whether all of that is in it.
    let mut last: Option<(usize, Option<usize>, bool)> = None;
    for (at, pair) in pairs.iter().enumerate() {
        let (page, block) = match *pair {
            Pair::Same(..) => {
                last = None;
                continue;
            }
            Pair::Changed(..) => {
                last = None;
                runs.push(at..at + 1);
                continue;
            }
            Pair::Removed(i) => (0, i),
            Pair::Added(j) => (1, j),
        };
        let (blocks, parents) = outlines[page];
        let (section, opens) = blocks[block];
        let goes_on = last.is_some_and(|(of, around, whole)| {
            let mut out = std::iter::successors(section, |section| parents[*section]);
            of == page && (section == around && !opens || whole && out.any(|s| Some(s) == around))
        });
        match runs.last_mut().filter(|_| goes_on) {
            Some(run) => run.end = at + 1,
            None => {
                last = Some((page, section, opens));
                runs.push(at..at + 1);
            }
        }
    }
    runs
}

/// Puts the highlights of code back on their text. They lose it where a text
/// was split, and where an element around it was moved.
fn keep_highlights(highlights: &[Highlighted], texts: &[Split]) {
    if highlights.is_empty() {
        return;
    }
    let splits = js_sys::Map::new();
    for (at, split) in texts.iter().enumerate() {
        splits.set(&split.node, &(at as u32).into());
    }
    let now = |place: &(Node, u32), ends| match splits.get(&place.0).as_f64() {
        Some(at) => texts[at as usize].now(place.1, ends),
        None => place.clone(),
    };
    for highlighted in highlights {
        highlighted.set(
            &now(&highlighted.start, false),
            &now(&highlighted.end, true),
        );
    }
}

/// Opens the closed parts of the page around a change.
fn open_around(place: &Element, content: &Element) {
    let mut next = place.parent_element();
    while let Some(element) = next.filter(|element| element != content) {
        if element.local_name() == "details" {
            let _ = element.set_attribute("open", "");
        }
        next = element.parent_element();
    }
}

impl Highlighted {
    /// The highlights of a page that begin or end in a text.
    fn all(document: &Document) -> Vec<Self> {
        let get = |of: &JsValue, name: &str| Reflect::get(of, &name.into()).ok();
        let found = (|| {
            let window = document.default_view()?;
            let registry = get(&get(window.as_ref(), "CSS")?, "highlights")?;
            let entries: js_sys::Map = registry.is_object().then(|| registry.unchecked_into())?;
            Some(Array::from(&entries.values()))
        })();
        let mut all = Vec::new();
        for highlight in found.unwrap_or_default().iter() {
            for range in Array::from(&highlight).iter() {
                let range: web_sys::Range = range.unchecked_into();
                if let (Ok(start), Ok(from), Ok(end), Ok(to)) = (
                    range.start_container(),
                    range.start_offset(),
                    range.end_container(),
                    range.end_offset(),
                ) {
                    all.push(Self {
                        range,
                        start: (start, from),
                        end: (end, to),
                    });
                }
            }
        }
        all
    }

    fn set(&self, start: &(Node, u32), end: &(Node, u32)) {
        let _ = self.range.set_start(&start.0, start.1);
        let _ = self.range.set_end(&end.0, end.1);
    }
}

impl Split {
    /// Where a place in the text is now.
    fn now(&self, place: u32, ends: bool) -> (Node, u32) {
        let before = |(from, _): &(u32, Text)| *from < place || *from == place && !ends;
        match self.parts.partition_point(before).checked_sub(1) {
            Some(at) => {
                let (from, part) = &self.parts[at];
                (part.clone().into(), place - from)
            }
            None => (self.node.clone().into(), place),
        }
    }
}

/// Makes the marks for one page.
struct Writer {
    document: Document,
    side: Side,
    swedish: bool,
}

impl Writer {
    fn new(document: &Document, side: Side, swedish: bool) -> Self {
        Self {
            document: document.clone(),
            side,
            swedish,
        }
    }

    fn element(&self, name: &str, sort: &str) -> Element {
        element(&self.document, name, sort).expect("a page can make its own elements")
    }

    /// A text of the comparison's own.
    fn says(&self, name: &str, sort: &str, text: &str) -> Element {
        let element = self.element(name, sort);
        element.set_text_content(Some(&text_in(text, self.swedish)));
        element
    }

    /// The element around changed words, with its meaning for those who don't
    /// see it.
    fn word(&self, first: bool) -> Element {
        let (name, label) = match self.side {
            Side::Old => ("del", "Removed:"),
            Side::New => ("ins", "Added:"),
        };
        let word = self.element(name, "word");
        if first {
            let label = self.says("span", "label", label);
            let _ = label.append_with_str_1(" ");
            let _ = word.append_child(&label);
        }
        word
    }

    fn words(&self, pieces: &[Piece<Node>], splits: &mut Vec<Split>) {
        let mut pieces = pieces.iter().peekable();
        while let Some(piece) = pieces.next() {
            match &piece.shown {
                Marking::Whole(first, last) => {
                    let word = self.word(piece.first);
                    enclose(&word, first.clone(), last);
                    // Its icon can come from a font that isn't there, and says
                    // nothing to those who don't see it.
                    if let Some(name) = &piece.sign {
                        let sign = self.element("span", "sign");
                        sign.set_text_content(Some(name));
                        let first: &Node = first;
                        if let Some(word) = first.parent_node() {
                            let _ = word.insert_before(&sign, Some(first));
                        }
                    }
                }
                Marking::Text(node, range) => {
                    let mut ranges = vec![(range.clone(), piece.first)];
                    while let Some(Piece {
                        first,
                        shown: Marking::Text(_, range),
                        ..
                    }) = pieces.next_if(
                        |next| matches!(&next.shown, Marking::Text(other, _) if other == node),
                    ) {
                        ranges.push((range.clone(), *first));
                    }
                    splits.extend(self.split(node.unchecked_ref(), &ranges));
                }
            }
        }
    }

    /// Puts marks around parts of a text.
    fn split(&self, node: &Text, ranges: &[(Range<usize>, bool)]) -> Option<Split> {
        let text = node.data();
        let parent = node.parent_node()?;
        let after = node.next_sibling();
        let mut split = Split {
            node: node.clone(),
            parts: Vec::new(),
        };
        // How far the text is counted: its bytes, and the browser's units.
        let mut counted = (0, 0);
        let mut units = |to: usize| {
            counted.1 += text[counted.0..to].encode_utf16().count() as u32;
            counted.0 = to;
            counted.1
        };
        for (at, (range, first)) in ranges.iter().enumerate() {
            let word = self.word(*first);
            let marked = self.document.create_text_node(&text[range.clone()]);
            let _ = word.append_child(&marked);
            let _ = parent.insert_before(&word, after.as_ref());
            split.parts.push((units(range.start), marked));
            let next = ranges
                .get(at + 1)
                .map_or(text.len(), |(next, _)| next.start);
            if range.end < next {
                let rest = self.document.create_text_node(&text[range.end..next]);
                let _ = parent.insert_before(&rest, after.as_ref());
                split.parts.push((units(range.end), rest));
            }
        }
        node.set_data(&text[..ranges[0].0.start]);
        Some(split)
    }

    /// The element for the marks of a block.
    fn host(&self, block: &Found) -> Element {
        let element = &block.element;
        let (first, last) = match &block.stretch {
            Some((first, last)) => (first.clone(), last.clone()),
            // These can't have a bar in them, or cut it off. An equation or a
            // diagram is drawn later, in place of all that is in its element.
            None if block.block.kind == Kind::Drawing
                || matches!(element.local_name().as_str(), "hr" | "pre") =>
            {
                (element.clone().into(), element.clone().into())
            }
            None => return element.clone(),
        };
        let around = self.element("div", "around");
        enclose(&around, first, &last);
        around
    }

    /// Marks a block that only this page has.
    fn whole(&self, block: &Found, mark: &str, tag: &'static str) -> Element {
        let host = self.host(block);
        self.bar(&host, block.block.kind, mark, Some(tag));
        host
    }

    /// Gives a block its bar, and the tag that names what became of it.
    fn bar(&self, host: &Element, kind: Kind, mark: &str, tag: Option<&'static str>) {
        let _ = host.set_attribute(MARK, mark);
        // The cells of a row share its marks.
        let (first, last) = match host.local_name() == "tr" {
            true => (host.first_element_child(), host.last_element_child()),
            false => (None, None),
        };
        let (first, last) = (first.unwrap_or(host.clone()), last.unwrap_or(host.clone()));
        let bar = match tag {
            Some(_) => self.element("span", "bar"),
            // Only the words show what it is, and there may be none here.
            None => {
                let bar = self.says("span", "bar", "Changed");
                let _ = bar.append_with_str_1(" ");
                bar
            }
        };
        let tag = tag.map(|tag| self.says("span", "tag", tag));
        let in_words = matches!(
            kind,
            Kind::Heading | Kind::Paragraph | Kind::ListItem | Kind::Term | Kind::Caption
        ) && host.local_name() != "tr";
        for (mark, host) in [(tag, &last), (Some(bar), &first)] {
            if let Some(mark) = mark {
                if in_words {
                    let _ = mark.set_attribute("data-compare-in", "words");
                }
                let _ = host.insert_before(&mark, host.first_child().as_ref());
            }
        }
    }

    /// The box that stands where the other page has a block that this one
    /// doesn't have. Made to fit in `parent`.
    fn missing(&self, parent: &Element, caption: bool) -> Element {
        let says = |name| self.says(name, "missing", "Not in this version");
        let cell = |columns: u32| {
            let cell = says("td");
            let _ = cell.set_attribute("colspan", &columns.max(1).to_string());
            let row = self.element("tr", "missing-row");
            let _ = row.append_child(&cell);
            row
        };
        match parent.local_name().as_str() {
            "ul" | "ol" | "menu" => says("li"),
            "dl" => says("dd"),
            "table" if caption => says("caption"),
            "table" => {
                let body = self.element("tbody", "missing-row");
                let _ = body.append_child(&cell(columns(parent)));
                body
            }
            "tbody" | "thead" | "tfoot" => {
                let table = parent.parent_element();
                cell(table.as_ref().map_or(1, columns))
            }
            _ => says("div"),
        }
    }
}

fn element(document: &Document, name: &str, sort: &str) -> Option<Element> {
    let element = document.create_element(name).ok()?;
    element.set_attribute(ADDED, sort).ok()?;
    Some(element)
}

/// Puts an element around siblings, from the first to the last.
fn enclose(around: &Element, first: Node, last: &Node) {
    if let Some(parent) = first.parent_node() {
        let _ = parent.insert_before(around, Some(&first));
    }
    let mut next = Some(first);
    while let Some(node) = next {
        next = match node == *last {
            true => None,
            false => node.next_sibling(),
        };
        let _ = around.append_child(&node);
    }
}

fn columns(table: &Element) -> u32 {
    let named = table.query_selector_all(":scope > colgroup > col");
    let named = named.map_or(0, |columns| columns.length());
    let cells = table.query_selector_all(":scope > * > tr:first-child > *");
    named.max(cells.map_or(0, |cells| cells.length()))
}

/// A text for a list, cut off at the end of a word.
fn in_one_line(text: &str) -> String {
    const LONGEST: usize = 90;
    let mut line = String::new();
    for word in text.split(|c: char| c.is_whitespace() || c == PICTURE) {
        if word.is_empty() {
            continue;
        }
        if !line.is_empty() {
            if line.chars().count() + word.chars().count() >= LONGEST {
                line.push('…');
                return line;
            }
            line.push(' ');
        }
        line.extend(word.chars().take(LONGEST));
    }
    line
}

/// The tag for a changed block. `None` when marked words show the change.
fn tag(old: &Found, new: &Found, words: bool) -> Option<&'static str> {
    let (a, b) = (&old.block, &new.block);
    if a.pictures != b.pictures && !(words && old.pictures.len() != new.pictures.len()) {
        let pictures = a.pictures.lines().zip(b.pictures.lines());
        let replaced = pictures.zip(&new.pictures).find(|((a, b), _)| a != b);
        let name = replaced.map(|(_, node)| node.unchecked_ref::<Element>().local_name());
        return Some(match name.as_deref() {
            Some("video") => "Video replaced",
            Some("audio") => "Sound replaced",
            _ => "Picture replaced",
        });
    }
    let drawn = |block: &Block| {
        let kind = block.look.split_once(DIAGRAM);
        let kind = kind.and_then(|(_, kind)| kind.split('"').nth(1));
        (block.text.clone(), kind.map(str::to_owned))
    };
    match (a.kind == Kind::Drawing && drawn(a) != drawn(b), words) {
        (true, _) => Some("Changed"),
        (false, true) => None,
        (false, false) => Some("Formatting changed"),
    }
}

/// A part of the page that gets a mark.
#[derive(Clone, Debug, PartialEq)]
struct Piece<N> {
    /// Whether it begins a change, and not goes on with one.
    first: bool,
    shown: Marking<N>,
    /// What to show beside a sign that has no text.
    sign: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Marking<N> {
    /// Bytes of a text node.
    Text(N, Range<usize>),
    /// Siblings, from the first to the last.
    Whole(N, N),
}

/// What shows the changed words of a pair, on the old page and on the new one.
/// `elsewhere` has its references that lead to another place now.
fn changed_pieces(
    old: &Found,
    new: &Found,
    elsewhere: Option<&[Ranges; 2]>,
) -> [Vec<Piece<Node>>; 2] {
    let (gone, added) = changed_block_words(&old.block, &new.block);
    let [gone, added] = match elsewhere {
        Some([from, to]) => [
            references::joined(gone, from),
            references::joined(added, to),
        ],
        None => [gone, added],
    };
    let names = || old.block.pictures.lines().zip(new.block.pictures.lines());
    [(old, gone), (new, added)].map(|(block, ranges)| {
        let mut pieces = pieces(&block.text, &ranges);
        // A picture between words looks the same to the words around it, also
        // when another one took its place.
        if block.block.kind != Kind::Picture && old.pictures.len() == new.pictures.len() {
            for (node, (a, b)) in block.pictures.iter().zip(names()) {
                let whole = Marking::Whole(node.clone(), node.clone());
                if a != b && pieces.iter().all(|piece| piece.shown != whole) {
                    pieces.push(Piece {
                        first: true,
                        shown: whole,
                        sign: None,
                    });
                }
            }
        }
        for piece in &mut pieces {
            let Marking::Whole(node, _) = &piece.shown else {
                continue;
            };
            let element: &Element = node.unchecked_ref();
            // Others have a text of their own, or a name for a reader who
            // doesn't see them. A callout shows its number.
            if node.node_type() == Node::ELEMENT_NODE
                && matches!(element.local_name().as_str(), "i" | "input")
                && element.class_name() != "conum"
            {
                let mut runs = block.text.iter();
                let run =
                    runs.find(|run| matches!(&run.shown, Shown::Whole(first, _) if first == node));
                let text = run.map(|run| &block.block.text[run.range.clone()]);
                piece.sign = sign_name(text.unwrap_or_default(), &element.class_name());
            }
        }
        pieces
    })
}

/// What a sign says: the text that stands for it in its block, or the name of
/// the icon that its classes ask for.
fn sign_name(text: &str, classes: &str) -> Option<String> {
    let text = text.trim();
    if !text.is_empty() && text != PICTURE.to_string() {
        return Some(text.to_owned());
    }
    let mut classes = classes.split_whitespace();
    let icon = classes.clone().find_map(|class| class.strip_prefix("fa-"));
    let name = icon.or_else(|| classes.next())?;
    Some(name.replace('-', " "))
}

/// Finds what shows some parts of a block's text.
fn pieces<N: Clone + PartialEq>(runs: &[Run<N>], ranges: &Ranges) -> Vec<Piece<N>> {
    let mut pieces: Vec<Piece<N>> = Vec::new();
    let mut from = 0;
    for range in ranges {
        from += runs[from..].partition_point(|run| run.range.end <= range.start);
        let mut first = true;
        for run in runs[from..]
            .iter()
            .take_while(|run| run.range.start < range.end)
        {
            let shown = match &run.shown {
                Shown::Text(node, at) => {
                    let start = range.start.max(run.range.start) - run.range.start;
                    let end = range.end.min(run.range.end) - run.range.start;
                    Marking::Text(node.clone(), at + start..at + end)
                }
                Shown::Part(node, part) => Marking::Text(node.clone(), part.clone()),
                Shown::Whole(first, last) => Marking::Whole(first.clone(), last.clone()),
            };
            match (pieces.last_mut(), &shown) {
                // Two changes in one picture or equation.
                (Some(last), Marking::Whole(..)) if last.shown == shown => {}
                // Only spaces that the page doesn't show are between them.
                (
                    Some(Piece {
                        shown: Marking::Text(known, before),
                        ..
                    }),
                    Marking::Text(node, now),
                ) if !first && known == node => before.end = now.end,
                _ => pieces.push(Piece {
                    first,
                    shown,
                    sign: None,
                }),
            }
            first = false;
        }
    }
    pieces
}

/// Puts a box on the page `at` for each pair that it has no block for, at the
/// same place as on the other page.
fn boxes(at: usize, places: &mut [[Option<Element>; 2]], contents: [&Element; 2], writer: &Writer) {
    let other = 1 - at;
    let (here, there) = (contents[at], contents[other]);
    // The next pair that this page has a block for, from each pair on.
    let mut next = vec![None; places.len() + 1];
    for pair in (0..places.len()).rev() {
        next[pair] = match places[pair][at] {
            Some(_) => Some(pair),
            None => next[pair + 1],
        };
    }
    // The last block that is missing here, and the box for it.
    let mut whole: Option<[Element; 2]> = None;
    for pair in 0..places.len() {
        if places[pair][at].is_some() {
            continue;
        }
        let block = places[pair][other].clone().expect("one page has the block");
        // What stands in a missing row or admonition is missing with it. Not
        // after something that this page has: the box would come too early.
        if let Some([outer, missing]) = &whole
            && outer.contains(Some(&block))
            && places[pair - 1][at].as_ref() == Some(missing)
        {
            places[pair][at] = Some(missing.clone());
            continue;
        }
        let caption = block.local_name() == "caption";
        let before = pair.checked_sub(1).map(|pair| &places[pair]);
        let after = next[pair].map(|pair| &places[pair]);
        let limit =
            |place: Option<&[Option<Element>; 2]>| place.and_then(|place| place[at].clone());
        let (previous, following) = (limit(before), limit(after));
        // The one that stands closer to the block on its own page.
        let near = |place: Option<&[Option<Element>; 2]>| -> Option<Near> {
            let place = place?;
            let from = place[other].as_ref()?;
            near(from, &block, there)
        };
        let (left, right) = (near(before), near(after));
        let use_left = match (&left, &right) {
            (Some(left), Some(right)) => left.depth >= right.depth,
            (left, _) => left.is_some(),
        };
        let place = if use_left {
            let start = previous.clone().expect("the pair before has a place");
            let steps = left.map(|left| left.steps).unwrap_or_default();
            let from = climb(start, &steps, here, following.as_ref());
            match from.parent_element() {
                Some(row) if row.local_name() == "tr" => Some((from, None)),
                Some(parent) => Some((parent, from.next_sibling())),
                None => None,
            }
        } else if let Some(start) = following.clone() {
            let steps = right.map(|right| right.steps).unwrap_or_default();
            let from = climb(start, &steps, here, previous.as_ref());
            match from.parent_element() {
                Some(row) if row.local_name() == "tr" => {
                    let first = from.first_child();
                    Some((from, first))
                }
                Some(parent) => Some((parent, Some(from.into()))),
                None => None,
            }
        } else {
            // The first in a block that has blocks in it, or on the page.
            let inside = previous.as_ref().map(|previous| {
                let cells = previous.query_selector_all(":scope > *, td.content");
                let cells = cells.ok().filter(|cells| cells.length() > 0);
                let last = cells.and_then(|cells| cells.item(cells.length() - 1));
                last.map_or(previous.clone(), |last| last.unchecked_into())
            });
            Some((inside.unwrap_or_else(|| here.clone()), None))
        };
        // Every element of a page has one around it.
        let (parent, next) = place.unwrap_or_else(|| (here.clone(), None));
        let named = parent.query_selector(":scope > caption");
        let caption = caption && matches!(named, Ok(None));
        let missing = writer.missing(&parent, caption);
        if parent.local_name() == "ol" {
            let _ = missing.set_attribute("value", &counted(&parent, next.as_ref()).to_string());
        }
        let _ = parent.insert_before(&missing, next.as_ref());
        whole = Some([block, missing.clone()]);
        places[pair][at] = Some(missing);
    }
}

/// How two elements of a page stand to each other.
struct Near {
    /// How deep the innermost element around both is.
    depth: usize,
    /// The names of the elements around the first one, up to that.
    steps: Vec<String>,
}

fn near(from: &Element, to: &Element, content: &Element) -> Option<Near> {
    let depth = |element: &Element| {
        let mut depth = 0;
        let mut next = Some(element.clone());
        while let Some(element) = next.filter(|element| element != content) {
            depth += 1;
            next = element.parent_element();
        }
        depth
    };
    if from.contains(Some(to)) {
        return None;
    }
    let mut steps = Vec::new();
    let mut around = from.parent_element()?;
    while !around.contains(Some(to)) {
        steps.push(around.local_name());
        around = around.parent_element()?;
    }
    Some(Near {
        depth: depth(&around),
        steps,
    })
}

/// Goes out from an element as far as the other page does, without passing
/// the element `stop`.
fn climb(from: Element, steps: &[String], content: &Element, stop: Option<&Element>) -> Element {
    let mut now = from;
    let mut left = steps.iter();
    loop {
        let Some(parent) = now.parent_element().filter(|parent| parent != content) else {
            return now;
        };
        // A row can't have a box between its cells.
        let passes = |around: &Element| stop.is_some_and(|stop| around.contains(Some(stop)));
        let mut around = parent.clone();
        if matches!(around.local_name().as_str(), "td" | "th")
            && let Some(row) = around.parent_element()
        {
            // A box more in the row would move the others to other columns, so
            // it goes past the whole row or stays in the cell.
            around = row;
        }
        let goes = left.next() == Some(&parent.local_name()) || parent.local_name() == "tr";
        if !goes || passes(&around) {
            return now;
        }
        now = parent;
    }
}

/// The number of the last item of an ordered list before `next`, so that a
/// box between the items isn't counted.
fn counted(list: &Element, next: Option<&Node>) -> i32 {
    let start = list.get_attribute("start");
    let mut number = start.and_then(|start| start.parse().ok()).unwrap_or(1) - 1;
    let step = if list.has_attribute("reversed") {
        -1
    } else {
        1
    };
    let mut item = list.first_child();
    while let Some(node) = item.filter(|item| Some(item) != next) {
        // An element of a frame isn't one of this window's to ask about.
        let element: &Element = node.unchecked_ref();
        if node.node_type() == Node::ELEMENT_NODE && !element.has_attribute(ADDED) {
            number += step;
        }
        item = node.next_sibling();
    }
    number
}

/// The sections of each page to leave out when only the changed ones show.
fn quiet(
    pages: [&Page; 2],
    pairs: &[Pair],
    places: &[[Element; 2]],
    swedish: bool,
) -> [Vec<Quiet>; 2] {
    let mut changed = pages.map(|page| vec![false; page.sections.len()]);
    let mut same = Vec::new();
    for (pair, places) in pairs.iter().zip(places) {
        let sections = match *pair {
            Pair::Same(i, j) | Pair::Changed(i, j) => {
                [pages[0].blocks[i].section, pages[1].blocks[j].section]
            }
            Pair::Removed(i) => [pages[0].blocks[i].section, around(pages[1], &places[1])],
            Pair::Added(j) => [around(pages[0], &places[0]), pages[1].blocks[j].section],
        };
        if matches!(pair, Pair::Same(..) | Pair::Changed(..))
            && let [Some(a), Some(b)] = sections
        {
            same.push((a, b));
        }
        if !matches!(pair, Pair::Same(..)) {
            for (changed, section) in changed.iter_mut().zip(sections) {
                if let Some(section) = section {
                    changed[section] = true;
                }
            }
        }
    }
    same.sort_unstable();
    same.dedup();
    let parents = pages.map(|page| page.sections.iter().map(|s| s.parent).collect::<Vec<_>>());
    let shown = shown_sections([&parents[0], &parents[1]], changed, &same);

    [0, 1].map(|at| {
        let sections = &pages[at].sections;
        let mut groups: Vec<(Vec<Element>, Vec<String>)> = Vec::new();
        for (index, section) in sections.iter().enumerate() {
            let inside = section.parent.is_some_and(|parent| !shown[at][parent]);
            if shown[at][index] || inside || section.elements.is_empty() {
                continue;
            }
            let name = section.name.clone();
            let name = name.unwrap_or_else(|| text_in("Introduction", swedish));
            // The last one goes on when nothing stands between them.
            let goes_on = groups.last().is_some_and(|(elements, _)| {
                let next = elements.last().and_then(Element::next_element_sibling);
                next.as_ref() == section.elements.first()
            });
            if !goes_on {
                groups.push(Default::default());
            }
            let (elements, names) = groups.last_mut().unwrap();
            elements.extend(section.elements.iter().cloned());
            names.push(name);
        }
        let quiet = groups.into_iter().map(|(elements, names)| Quiet {
            elements,
            line: text_in(&line(&names), swedish),
        });
        quiet.collect()
    })
}

/// The innermost section around a box.
fn around(page: &Page, place: &Element) -> Option<usize> {
    let holds = |section: &super::page::Section| {
        let mut elements = section.elements.iter();
        elements.any(|element| element.contains(Some(place)))
    };
    page.sections.iter().rposition(holds)
}

fn line(names: &[String]) -> String {
    match names {
        [name] => format!("1 section without changes: {name}"),
        names => format!(
            "{} sections without changes: {}",
            names.len(),
            names.join(", ")
        ),
    }
}

/// Which sections of two pages have a change in them, or belong to one on the
/// other page that has. `same` holds the sections that share a block.
fn shown_sections(
    parents: [&[Option<usize>]; 2],
    mut shown: [Vec<bool>; 2],
    same: &[(usize, usize)],
) -> [Vec<bool>; 2] {
    loop {
        let mut more = false;
        for (parents, shown) in parents.iter().zip(&mut shown) {
            // Those inside stand after those around them.
            for section in (0..parents.len()).rev() {
                if let Some(parent) = parents[section]
                    && shown[section]
                    && !shown[parent]
                {
                    shown[parent] = true;
                    more = true;
                }
            }
        }
        for (a, b) in same {
            if shown[0][*a] != shown[1][*b] {
                (shown[0][*a], shown[1][*b]) = (true, true);
                more = true;
            }
        }
        if !more {
            return shown;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(range: Range<usize>, shown: Shown<char>) -> Run<char> {
        Run { range, shown }
    }

    fn piece(first: bool, shown: Marking<char>) -> Piece<char> {
        Piece {
            first,
            shown,
            sign: None,
        }
    }

    #[test]
    fn a_long_text_fits_on_one_line() {
        assert_eq!(
            in_one_line(" Two\n words\t\u{fffc} here "),
            "Two words here"
        );
        let long = in_one_line(&"seven77 ".repeat(40));
        assert!(
            long.ends_with("seven77…") && long.chars().count() <= 91,
            "{long}"
        );
        assert_eq!(in_one_line(&"å".repeat(200)).chars().count(), 90);
    }

    #[test]
    fn blocks_that_are_new_together_are_one_change() {
        use Pair::{Added, Changed, Removed, Same};
        // Roof (Vents), Floor, with a text in each.
        let sections = [0, 0, 1, 1, 2, 2].map(Some).into_iter();
        let blocks: Vec<_> = sections.zip([true, false].into_iter().cycle()).collect();
        let outline = (blocks, vec![None, Some(0), None]);
        let count = |pairs: &[Pair]| -> Vec<usize> {
            let runs = runs(pairs, [&outline, &outline]);
            runs.into_iter().map(|run| run.len()).collect()
        };
        let all: Vec<_> = (0..6).map(Added).collect();
        assert_eq!(count(&all), [4, 2], "a section with those inside it");
        // The text before a new section isn't a part of it.
        assert_eq!(count(&all[1..]), [1, 2, 2]);
        assert_eq!(count(&[Same(0, 0), Added(1), Removed(1)]), [1, 1]);
        assert_eq!(count(&[Added(4), Changed(4, 5), Added(5)]), [1, 1, 1]);
        assert_eq!(count(&[Removed(4), Removed(5), Same(5, 5)]), [2]);

        // Texts without a section, such as those of a short page.
        let outline = (vec![(None, false); 4], Vec::new());
        let gone = [Removed(0), Removed(1), Same(2, 0), Removed(3)];
        assert_eq!(runs(&gone, [&outline, &outline]), [0..2, 3..4]);
    }

    #[test]
    fn a_change_goes_on_over_bold_words() {
        // "open the valve", with "the" in bold.
        let runs = [
            run(0..5, Shown::Text('a', 0)),
            run(5..8, Shown::Text('b', 0)),
            run(8..14, Shown::Text('c', 0)),
        ];
        assert_eq!(
            pieces(&runs, &vec![2..10, 12..14]),
            [
                piece(true, Marking::Text('a', 2..5)),
                piece(false, Marking::Text('b', 0..3)),
                piece(false, Marking::Text('c', 0..2)),
                piece(true, Marking::Text('c', 4..6)),
            ]
        );
        assert_eq!(pieces(&runs, &vec![]), []);
    }

    #[test]
    fn spaces_that_the_page_leaves_out_are_inside_the_mark() {
        // "a\n  b" in the page, "a b" to the reader.
        let runs = [
            run(0..2, Shown::Text('a', 0)),
            run(2..3, Shown::Text('a', 4)),
        ];
        assert_eq!(
            pieces(&runs, &vec![0..3]),
            [piece(true, Marking::Text('a', 0..5))]
        );
    }

    #[test]
    fn what_is_drawn_is_marked_whole_and_once() {
        let runs = [
            run(0..5, Shown::Whole('i', 'b')),
            // The tab between two cells has no place on the page.
            run(6..9, Shown::Part('t', 1..2)),
        ];
        assert_eq!(
            pieces(&runs, &vec![0..1, 3..7]),
            [
                piece(true, Marking::Whole('i', 'b')),
                piece(false, Marking::Text('t', 1..2)),
            ]
        );
        assert_eq!(pieces(&runs, &vec![5..6]), []);
    }

    #[test]
    fn a_sign_without_a_text_has_a_name() {
        let name = |text, classes| sign_name(text, classes);
        assert_eq!(
            name("\u{2713}", "fa fa-check-square-o").unwrap(),
            "\u{2713}"
        );
        assert_eq!(name("Tip", "fa icon-tip").unwrap(), "Tip");
        assert_eq!(
            name("\u{fffc}", "fa fa-arrow-up fa-2x").unwrap(),
            "arrow up"
        );
        assert_eq!(name("\u{fffc}", "x").unwrap(), "x");
        assert_eq!(name("", ""), None);
    }

    #[test]
    fn a_section_shows_with_a_change_in_it_and_those_around_it() {
        // Roof (Vents, Hatch), Floor.
        let parents = [None, Some(0), Some(0), None];
        let shown = shown_sections(
            [&parents, &parents],
            [vec![false; 4], vec![false, true, false, false]],
            &[(0, 0), (1, 1), (2, 2), (3, 3)],
        );
        let expected = vec![true, true, false, false];
        assert_eq!(shown, [expected.clone(), expected]);
    }

    #[test]
    fn a_section_that_moved_shows_on_both_pages() {
        // Vents stands under Roof on one page, and under Floor on the other.
        let shown = shown_sections(
            [&[None, Some(0), None], &[None, None, Some(1)]],
            [vec![false; 3], vec![false, false, true]],
            &[(0, 0), (1, 2), (2, 1)],
        );
        assert_eq!(shown, [vec![true, true, true], vec![true, true, true]]);
    }

    #[test]
    fn the_line_counts_and_names_the_sections() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            line(&names(&["Roof vents"])),
            "1 section without changes: Roof vents"
        );
        assert_eq!(
            line(&names(&["Roof", "Floor"])),
            "2 sections without changes: Roof, Floor"
        );
    }
}
