//! Reads the blocks of a finished page, for comparing it with another.
//!
//! The page is first taken over as a tree of its own. That keeps the rules
//! apart from the browser, so they can be tried without one. Every text and
//! picture that a reader sees ends up in a block: what no rule covers becomes
//! one of [`Kind::Other`].

use std::ops::Range;

use super::{
    matching::{Block, Kind},
    numbers::NUMBER,
    page::SOURCE,
    references::{Aim, Links, Places},
    tree::{
        Child, Tag, cells, collapses, full_look, next_tag, only_child, previous_tag, push_escaped,
        section_level,
    },
};
use crate::verbatim_edit::CODE_GUTTER;

/// Stands in a block's text for a number that the page made by itself.
const OWN_NUMBER: char = '\u{e000}';

/// Stands in a block's text for a picture between the words.
pub(super) const PICTURE: char = '\u{fffc}';

/// A stretch of a block's text, and what it is on the page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run<N> {
    /// Bytes in the block's text.
    pub range: Range<usize>,
    pub shown: Shown<N>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shown<N> {
    /// The same characters in a text node, from this byte on. A space can be
    /// another kind of space there, which is one byte too.
    Text(N, usize),
    /// Something else in a text node, at these bytes.
    Part(N, Range<usize>),
    /// These siblings, from the first to the last.
    Whole(N, N),
}

/// A file that a page shows.
pub(super) struct File {
    pub address: String,
    pub content: Option<String>,
}

/// A block, with the places of its nodes.
pub(super) struct Draft {
    pub element: usize,
    pub stretch: Option<(usize, usize)>,
    pub block: Block,
    pub runs: Vec<Run<usize>>,
    pub shown_pictures: Vec<usize>,
    pub section: Option<usize>,
    /// The references in it: their bytes in the text, and what they lead to.
    leads: Vec<(Range<usize>, Aim)>,
}

impl Draft {
    fn new(element: usize, kind: Kind, section: Option<usize>) -> Self {
        Self {
            element,
            stretch: None,
            block: Block {
                kind,
                text: String::new(),
                number: 0,
                pictures: String::new(),
                address: String::new(),
                look: String::new(),
                changed: Default::default(),
            },
            runs: Vec::new(),
            shown_pictures: Vec::new(),
            section,
            leads: Vec::new(),
        }
    }

    /// The text without the number at its start and without stand-ins.
    pub fn name(&self) -> String {
        let text = &self.block.text[self.block.number..];
        text.replace([OWN_NUMBER, PICTURE], "").trim().to_owned()
    }

    /// Adds the text of a node, from the byte `from` on.
    fn text(&mut self, node: usize, text: &str, from: usize, exact: bool) {
        for (at, c) in text.char_indices() {
            let c = if exact || !collapses(c) {
                c
            } else if self.block.text.is_empty() || self.block.text.ends_with(collapses) {
                continue;
            } else {
                ' '
            };
            let start = self.block.text.len();
            self.block.text.push(c);
            push_escaped(&mut self.block.look, c);
            let end = self.block.text.len();
            match self.runs.last_mut() {
                Some(Run {
                    range,
                    shown: Shown::Text(known, first),
                }) if *known == node && range.end == start && *first + range.len() == from + at => {
                    range.end = end;
                }
                _ => self.runs.push(Run {
                    range: start..end,
                    shown: Shown::Text(node, from + at),
                }),
            }
        }
    }

    /// Adds a text that stands for something else on the page.
    fn stand_in(&mut self, text: &str, shown: Shown<usize>) {
        let start = self.block.text.len();
        self.block.text.push_str(text);
        for c in text.chars() {
            push_escaped(&mut self.block.look, c);
        }
        self.runs.push(Run {
            range: start..self.block.text.len(),
            shown,
        });
    }

    fn picture(&mut self, tag: &Tag, name: &str) {
        if !self.block.pictures.is_empty() {
            self.block.pictures.push('\n');
        }
        self.block.pictures.push_str(name);
        self.shown_pictures.push(tag.place);
    }

    /// Ends a line, or a cell with a tab.
    fn separate(&mut self, sign: char) {
        self.trim_end();
        let shown = self.runs.last().map_or(0, |run| run.range.end);
        let text = &mut self.block.text;
        if sign == '\t' && text.len() > shown && text.ends_with('\n') {
            // The cell ends the line in it too.
            text.pop();
        }
        if sign == '\t' || !text.is_empty() && !text.ends_with(['\n', '\t']) {
            text.push(sign);
        }
    }

    /// Takes away a space that the page doesn't show, because a line ends
    /// after it.
    fn trim_end(&mut self) {
        let end = self.block.text.len();
        if let Some(run) = self.runs.last_mut()
            && matches!(run.shown, Shown::Text(..))
            && run.range.end == end
            && self.block.text.ends_with(' ')
        {
            self.block.text.pop();
            run.range.end -= 1;
            if self.block.look.ends_with(' ') {
                self.block.look.pop();
            }
            if run.range.is_empty() {
                self.runs.pop();
            }
        }
    }

    /// Notes how much of the text the page wrote before the block's own.
    fn number(&mut self, written: &str) {
        let written: Vec<&str> = written.split_ascii_whitespace().collect();
        let written = written.join(" ");
        if !written.is_empty()
            && let Some(rest) = self.block.text.strip_prefix(&written)
        {
            self.block.number = self.block.text.len() - rest.trim_start_matches(collapses).len();
        }
    }
}

/// A section, with the places of its nodes.
pub(super) struct Part {
    pub parent: Option<usize>,
    pub elements: Vec<usize>,
    pub heading: Option<usize>,
}

struct Walk<'a> {
    file: &'a dyn Fn(&str) -> File,
    places: &'a Places<'a>,
    blocks: Vec<Draft>,
    parts: Vec<Part>,
    section: Option<usize>,
    /// The tags around the place, as far as they change how a block looks.
    around: Vec<String>,
    /// Where the innermost list begins in `around`.
    list: usize,
    /// Whether the place is inside a block, where no section begins.
    inside: bool,
}

/// Where the text goes that stands directly in an element, between other
/// blocks or without any.
struct Loose {
    element: usize,
    kind: Kind,
    /// The block for it. It is made when there is such a text, and ends where
    /// another block begins.
    block: Option<usize>,
    /// Whether all of it belongs to the block that the element is.
    joined: bool,
    /// Whether there are other blocks in the element.
    beside: bool,
}

impl Loose {
    fn new(tag: &Tag, kind: Kind) -> Self {
        Self {
            element: tag.place,
            kind,
            block: None,
            joined: false,
            beside: tag.contains_block(),
        }
    }
}

/// The blocks of a page, its sections and its references.
pub(super) fn blocks(page: &Tag, file: &dyn Fn(&str) -> File) -> (Vec<Draft>, Vec<Part>, Links) {
    let places = Places::of(page);
    let mut walk = Walk {
        file,
        places: &places,
        blocks: Vec::new(),
        parts: Vec::new(),
        section: None,
        around: Vec::new(),
        list: 0,
        inside: false,
    };
    walk.page(page);
    for draft in &mut walk.blocks {
        if draft.block.kind != Kind::Code {
            draft.trim_end();
        }
        let shown = draft.runs.last().map_or(0, |run| run.range.end);
        while draft.block.text.len() > shown && draft.block.text.ends_with('\n') {
            draft.block.text.pop();
        }
    }
    let drafts = walk.blocks.iter_mut();
    let leads = drafts.map(|draft| {
        // The space at its end is gone where the block ends with it.
        let end = draft.block.text.len();
        for (range, _) in &mut draft.leads {
            *range = range.start.min(end)..range.end.min(end);
        }
        std::mem::take(&mut draft.leads)
    });
    let leads = leads.collect();
    let starts = walk.blocks.iter();
    let starts: Vec<usize> = starts
        .map(|draft| draft.stretch.map_or(draft.element, |(first, _)| first))
        .collect();
    (walk.blocks, walk.parts, Links::new(&starts, leads))
}

impl Walk<'_> {
    /// The page itself, where the sections begin.
    fn page(&mut self, page: &Tag) {
        let is_section = |tag: &Tag| section_level(tag).is_some();
        let sections = page.tags().any(is_section);
        let mut loose = Loose::new(page, Kind::Other);
        // The section without an element of its own around it: what stands
        // before the first heading, or a part of a book.
        let mut open = None;
        let mut started = false;
        for child in &page.children {
            let Child::Tag(tag) = child else {
                self.child(page, child, &mut loose);
                continue;
            };
            let level = section_level(tag);
            let preamble = tag.get("id") == Some("preamble");
            // These stand by themselves.
            let apart = tag.name == "h1" && level.is_none()
                || tag.has_class("document-details")
                || tag.get("id") == Some("footnotes")
                || tag.is_contents()
                || !tag.shows();
            if level == Some(0) || preamble {
                open = Some(self.part(None, Vec::new()));
            } else if level.is_some() && !started {
                open = None;
            } else if open.is_none() && sections && !started && !apart {
                open = Some(self.part(None, Vec::new()));
            }
            started |= level.is_some() || preamble;
            self.section = open.filter(|_| !apart);
            if let Some(section) = self.section {
                self.parts[section].elements.push(tag.place);
            }
            self.child(page, child, &mut loose);
            if preamble {
                open = None;
            }
        }
        self.section = None;
    }

    fn part(&mut self, parent: Option<usize>, elements: Vec<usize>) -> usize {
        self.parts.push(Part {
            parent,
            elements,
            heading: None,
        });
        self.parts.len() - 1
    }

    fn draft(&mut self, element: usize, kind: Kind) -> usize {
        let mut draft = Draft::new(element, kind, self.section);
        let around = match kind {
            // What a caption belongs to has blocks of its own.
            Kind::Caption => &self.around[..self.around.len().saturating_sub(1)],
            _ => &self.around[..],
        };
        draft.block.look = around.concat();
        self.blocks.push(draft);
        self.blocks.len() - 1
    }

    /// Goes through what stands in an element.
    fn children(&mut self, tag: &Tag, loose: &mut Loose) {
        for child in &tag.children {
            self.child(tag, child, loose);
        }
    }

    fn child(&mut self, parent: &Tag, child: &Child, loose: &mut Loose) {
        match child {
            Child::Tag(tag) if tag.is_hidden() || tag.is_contents() => {}
            Child::Tag(tag) if tag.is_block() || tag.contains_block() => {
                if !loose.joined {
                    loose.block = None;
                } else if let Some(at) = loose.block {
                    self.blocks[at].separate('\n');
                }
                self.block(parent, tag);
            }
            Child::Tag(tag) => {
                if loose.block.is_none() && !tag.shows() {
                    return;
                }
                let at = self.loose(loose, tag.shows().then_some(tag.place));
                // An icon callout and the number after it are gathered from
                // their parent.
                self.gather_tag(at, parent, tag, false);
            }
            Child::Text(node, text) => {
                if loose.block.is_none() && text.chars().all(collapses) {
                    return;
                }
                let shows = !text.chars().all(collapses);
                let at = self.loose(loose, shows.then_some(*node));
                self.blocks[at].text(*node, text, 0, false);
            }
        }
    }

    /// The block for a loose node, which gets longer up to it if it shows.
    fn loose(&mut self, loose: &mut Loose, node: Option<usize>) -> usize {
        let at = *loose
            .block
            .get_or_insert_with(|| self.draft(loose.element, loose.kind));
        if let Some(node) = node.filter(|_| loose.beside && !loose.joined) {
            let first = self.blocks[at].stretch.map_or(node, |(first, _)| first);
            self.blocks[at].stretch = Some((first, node));
        }
        at
    }

    /// An element with a line of its own.
    fn block(&mut self, parent: &Tag, tag: &Tag) {
        let name = tag.name.as_str();
        if tag.heading_level().is_some() {
            // Only the heading shows how its section looks.
            let section = section_level(parent).map(|_| parent.look());
            let steps = self.around.len();
            self.around.extend(section);
            self.leaf(tag, tag, Kind::Heading);
            self.around.truncate(steps);
            let at = self.blocks.len() - 1;
            if let Some(section) = self.section
                && self.parts[section].heading.is_none()
                && !self.inside
                && !["float", "discrete"]
                    .iter()
                    .any(|class| tag.has_class(class))
                && (section_level(parent).is_some() || section_level(tag).is_some())
            {
                self.parts[section].heading = Some(at);
            }
        } else if matches!(name, "caption" | "summary") || name == "div" && tag.has_class("title") {
            self.leaf(tag, tag, Kind::Caption);
        } else if name == "p" {
            let term = parent.name == "li"
                && self
                    .around
                    .iter()
                    .rev()
                    .take(3)
                    .any(|step| step.contains("qanda"));
            let kind = match parent.name.as_str() {
                "li" if term && tag.tags().any(|tag| tag.name == "em") && only_child(tag) => {
                    Kind::Term
                }
                "li" if !term => Kind::ListItem,
                _ => Kind::Paragraph,
            };
            // An empty item still has its sign, but an empty paragraph shows
            // nothing.
            if tag.shows() || kind == Kind::ListItem {
                self.leaf(tag, tag, kind);
            }
        } else if name == "dt" || name == "td" && tag.has_class("hdlist1") {
            self.leaf(tag, tag, Kind::Term);
        } else if name == "pre" {
            let verse = parent.has_class("verseblock");
            // The frame around a listing stays in place when it scrolls.
            let beside = |inner: &Tag| inner.place != tag.place && inner.get(CODE_GUTTER).is_none();
            let framed = parent.has_class("content") && !parent.tags().any(beside);
            let element = if framed { parent } else { tag };
            let kind = if verse { Kind::Paragraph } else { Kind::Code };
            self.leaf(element, tag, kind);
        } else if name == "hr" || tag.is_page_break() {
            // The line above the footnotes comes with them.
            if parent.get("id") != Some("footnotes") {
                self.leaf(tag, tag, Kind::Other);
            }
        } else if name == "div"
            && tag.has_class("footnote")
            && parent.get("id") == Some("footnotes")
        {
            self.leaf(tag, tag, Kind::Other);
            if let Some(number) = tag.tags().next() {
                let number = format!("{}. ", number.full_text());
                self.blocks.last_mut().unwrap().number(&number);
            }
        } else if name == "div" && tag.has_class("content") && is_figure(parent) {
            self.figure(parent, tag);
        } else if name == "div" && tag.has_class("admonitionblock") {
            self.admonition(tag);
        } else if name == "tr" {
            self.row(tag);
        } else if matches!(name, "col" | "colgroup") {
            // A part of how the table looks.
        } else {
            self.container(parent, tag);
        }
    }

    /// A block that has no other blocks in it. `element` is what gets the
    /// marks.
    fn leaf(&mut self, element: &Tag, tag: &Tag, kind: Kind) {
        let at = self.draft(element.place, kind);
        self.gather_tag(at, tag, tag, false);
        if let Some(number) = tag.get(NUMBER) {
            self.blocks[at].number(number);
        }
    }

    /// The picture, drawing or recording of a figure. Its caption is a block
    /// of its own.
    fn figure(&mut self, parent: &Tag, tag: &Tag) {
        let source = tag.get(SOURCE);
        let kind = match source.is_some() || parent.has_class("stemblock") {
            true => Kind::Drawing,
            false => Kind::Picture,
        };
        let at = self.draft(tag.place, kind);
        if let Some(source) = source {
            self.blocks[at].block.text.push_str(source);
        } else {
            self.gather_tag(at, tag, tag, false);
        }
    }

    /// An admonition is a block for its label, with its text if that has no
    /// blocks of its own.
    fn admonition(&mut self, tag: &Tag) {
        self.around.push(tag.look());
        let at = self.draft(tag.place, Kind::Admonition);
        self.around.pop();
        let mut loose = Loose {
            block: Some(at),
            joined: true,
            ..Loose::new(tag, Kind::Admonition)
        };
        self.within("<admonition>", |walk| {
            for cell in cells(tag) {
                if cell.has_class("icon") {
                    walk.gather(at, cell, false);
                    walk.blocks[at].separate('\t');
                } else {
                    walk.children(cell, &mut loose);
                }
            }
        });
    }

    /// A row is a block for all its cells but those with blocks of their own.
    fn row(&mut self, tag: &Tag) {
        if tag.tags().any(|cell| cell.has_class("hdlist1")) {
            for cell in tag.tags() {
                self.block(tag, cell);
            }
            return;
        }
        // In the list itself, not in a table in one of its items.
        let mut near = self.around.iter().rev().take(3);
        let callout = near.any(|step| step.contains("\"colist"));
        let kind = if callout { Kind::ListItem } else { Kind::Row };
        let at = self.draft(tag.place, kind);
        self.blocks[at].block.look.push_str(&tag.look());
        let mut loose = Loose {
            block: Some(at),
            joined: true,
            ..Loose::new(tag, kind)
        };
        for (index, cell) in tag.tags().enumerate() {
            if index > 0 {
                self.blocks[at].separate('\t');
            }
            self.blocks[at].block.look.push_str(&cell.look());
            if callout && index == 0 {
                // Counted by the page. A drawn number says nothing.
                if !cell.full_text().trim().is_empty() {
                    self.gather(at, cell, false);
                }
                continue;
            }
            let compound = cell
                .tags()
                .find(|tag| tag.has_class("content") && cell.has_class("tableblock"));
            if let Some(content) = compound {
                let place = format!("<cell place=\"{index}\">");
                self.within(&place, |walk| walk.children(content, &mut loose));
            } else if callout {
                self.within("<callout>", |walk| walk.children(cell, &mut loose));
            } else {
                self.gather(at, cell, false);
            }
        }
        if callout && let Some(number) = tag.tags().next() {
            self.blocks[at].number(&number.full_text());
        }
    }

    /// Goes on inside a block. What is around the block is a matter of the
    /// block, so only that they stand in it counts for those inside.
    fn within(&mut self, step: &str, go_on: impl FnOnce(&mut Self)) {
        let around = std::mem::replace(&mut self.around, vec![step.to_owned()]);
        let list = std::mem::take(&mut self.list);
        let inside = std::mem::replace(&mut self.inside, true);
        go_on(self);
        (self.around, self.list, self.inside) = (around, list, inside);
    }

    /// Any other element: the blocks in it, and the text between them.
    fn container(&mut self, parent: &Tag, tag: &Tag) {
        let (section, steps, list) = (self.section, self.around.len(), self.list);
        if section_level(tag).is_some() {
            if !self.inside {
                self.section = Some(self.part(section, vec![tag.place]));
            }
        } else if !tag.has_class("sectionbody") && tag.get("id") != Some("preamble") {
            if is_list(tag) && !is_list(parent) {
                self.list = steps;
            }
            let mut look = tag.look();
            let columns = tag.tags().filter(|tag| tag.name == "colgroup");
            for column in columns.flat_map(Tag::tags) {
                look.push_str(&column.look());
            }
            self.around.push(look);
        }

        let kind = match tag.name.as_str() {
            "li" => Kind::ListItem,
            "dd" | "blockquote" | "td" | "th" => Kind::Paragraph,
            "div" if tag.has_class("content") => Kind::Paragraph,
            _ => Kind::Other,
        };
        let mut loose = Loose::new(tag, kind);
        let mut first = true;
        // What the item takes away from `around` belongs to the next one too.
        let mut held = None;
        for child in &tag.children {
            if tag.name == "li"
                && let Child::Tag(inner) = child
                && inner.is_block()
            {
                if held.is_none() && (!first || inner.name != "p") {
                    // The sign or number of an item is a matter of its text.
                    let around = held.insert(self.around.split_off(self.list));
                    let answer = around.iter().any(|step| step.contains("qanda"));
                    let step = if answer { "<qanda>" } else { "<item>" };
                    self.around.push(step.to_owned());
                }
                first = false;
            }
            self.child(tag, child, &mut loose);
        }
        if let Some(held) = held {
            self.around.truncate(self.list);
            self.around.extend(held);
        }
        self.around.truncate(steps);
        (self.section, self.list) = (section, list);
    }

    /// Adds what stands in `tag` to a block.
    fn gather(&mut self, at: usize, tag: &Tag, exact: bool) {
        for child in &tag.children {
            match child {
                Child::Text(node, text) => self.blocks[at].text(*node, text, 0, exact),
                Child::Tag(inner) => self.gather_tag(at, tag, inner, exact),
            }
        }
    }

    fn gather_tag(&mut self, at: usize, parent: &Tag, tag: &Tag, exact: bool) {
        if tag.is_hidden() {
            return;
        }
        let whole = Shown::Whole(tag.place, tag.place);
        let class = tag.get("class").unwrap_or_default();
        if let Some(source) = tag.get(SOURCE) {
            self.blocks[at].stand_in(source, whole);
            return;
        }
        if tag.is_file() {
            self.file(at, tag);
            return;
        }
        let draft = &mut self.blocks[at];
        if tag.is_drawn() {
            draft.block.look.push_str(&full_look(tag));
            let text = tag.full_text();
            let text: Vec<&str> = text.split_whitespace().collect();
            let text = match text.is_empty() {
                true => PICTURE.to_string(),
                false => text.join(" "),
            };
            draft.stand_in(&text, whole);
            return;
        }
        match tag.name.as_str() {
            "br" => {
                draft.trim_end();
                draft.block.text.push('\n');
                draft.block.look.push_str("<br>");
                return;
            }
            "input" => {
                draft.block.look.push_str(&tag.look());
                let checked = tag.get("checked").is_some();
                let sign = match tag.get("type") {
                    Some("checkbox" | "radio") if checked => "\u{2713}",
                    Some("checkbox" | "radio") => "\u{2751}",
                    Some("hidden") => return,
                    _ => tag.get("value").unwrap_or_default(),
                };
                draft.stand_in(sign, whole);
                return;
            }
            // Icons from a font have no text.
            "i" if tag.children.is_empty() => {
                if class == "conum" {
                    // The number for a page without the font comes after it.
                    let number = next_tag(parent, tag).filter(|next| next.name == "b");
                    if let Some(number) = number.filter(|_| parent.name != "td") {
                        let own = number.get(NUMBER).is_some();
                        let text = if own {
                            format!("({OWN_NUMBER})")
                        } else {
                            number.full_text()
                        };
                        draft.stand_in(&text, Shown::Whole(tag.place, number.place));
                    }
                } else if tag.has_class("fa-check-square-o") {
                    draft.stand_in("\u{2713}", whole);
                } else if tag.has_class("fa-square-o") {
                    draft.stand_in("\u{2751}", whole);
                } else if let Some(title) = tag.get("title").filter(|title| !title.is_empty()) {
                    draft.block.look.push_str(&tag.look());
                    draft.stand_in(title, whole);
                } else if !class.is_empty() {
                    draft.block.look.push_str(&tag.look());
                    draft.stand_in(PICTURE.encode_utf8(&mut [0; 4]), whole);
                    draft.picture(tag, class);
                }
                return;
            }
            "b" if parent.name != "td"
                && previous_tag(parent, tag).is_some_and(|before| {
                    before.get("class") == Some("conum") && before.name == "i"
                }) =>
            {
                return;
            }
            "a" if !tag.shows() => return,
            _ => {}
        }

        let block = tag.is_block() && tag.place != parent.place;
        if block {
            draft.separate(match tag.name.as_str() {
                "td" | "th" => '\t',
                _ => '\n',
            });
        }
        let lead = self.places.led_to_by(tag);
        draft.block.look.push_str(&tag.look_of(lead.is_some()));
        let start = draft.block.text.len();
        let exact = exact || tag.name == "pre";
        let own = if parent.name == "sup" && tag.has_class("footnote") {
            Some(tag.full_text())
        } else if tag.is_block() {
            None
        } else {
            tag.get(NUMBER).map(str::to_owned)
        };
        match own {
            Some(written) => self.gather_numbered(at, tag, &written, exact),
            None => self.gather(at, tag, exact),
        }
        let draft = &mut self.blocks[at];
        if block {
            draft.separate('\n');
        }
        draft.block.look.push_str(&format!("</{}>", tag.name));
        if let Some(aim) = lead {
            draft.leads.push((start..draft.block.text.len(), aim));
        }
    }

    /// Adds an element in which the page wrote `written`, with a stand-in for
    /// the number at the end of that.
    fn gather_numbered(&mut self, at: usize, tag: &Tag, written: &str, exact: bool) {
        let number = written.rsplit(collapses).next().unwrap_or_default();
        let mut found = false;
        for child in &tag.children {
            match child {
                Child::Text(node, text) if !found && !number.is_empty() => {
                    let from = text
                        .find(written)
                        .map(|at| at + written.len() - number.len());
                    let Some(from) = from else {
                        self.blocks[at].text(*node, text, 0, exact);
                        continue;
                    };
                    found = true;
                    let to = from + number.len();
                    let draft = &mut self.blocks[at];
                    draft.text(*node, &text[..from], 0, exact);
                    let sign = &mut [0; 4];
                    draft.stand_in(OWN_NUMBER.encode_utf8(sign), Shown::Part(*node, from..to));
                    draft.text(*node, &text[to..], to, exact);
                }
                Child::Text(node, text) => self.blocks[at].text(*node, text, 0, exact),
                Child::Tag(inner) => self.gather_tag(at, tag, inner, exact),
            }
        }
    }

    fn file(&mut self, at: usize, tag: &Tag) {
        let whole = Shown::Whole(tag.place, tag.place);
        let icon = tag.get("data-preview-project-file-icon");
        let address = ["src", "data", "href", "xlink:href"]
            .into_iter()
            .find_map(|name| tag.get(name))
            .filter(|_| tag.name != "span")
            .or(icon)
            .unwrap_or_default();
        // A drawn callout has its number as a name.
        let number = tag.get("alt").filter(|alt| {
            !alt.is_empty()
                && alt.bytes().all(|byte| byte.is_ascii_digit())
                && address.contains(&format!("callouts/{alt}."))
        });
        if let Some(number) = number {
            let own = tag.get(NUMBER).is_some();
            let text = if own {
                OWN_NUMBER.to_string()
            } else {
                number.to_owned()
            };
            self.blocks[at].stand_in(&format!("({text})"), whole);
            return;
        }

        let (address, stretch) = address.split_once('#').unwrap_or((address, ""));
        let mut shown: Vec<File> = Vec::new();
        for address in [address, tag.get("poster").unwrap_or_default()] {
            if !address.is_empty() || shown.is_empty() {
                shown.push((self.file)(address));
            }
        }
        let draft = &mut self.blocks[at];
        if icon.is_none() {
            draft.block.look.push_str(&tag.look());
        }
        // A reader sees the text in it when the file can't be shown.
        let text = tag.full_text();
        text.chars()
            .for_each(|c| push_escaped(&mut draft.block.look, c));
        // The part of a recording that it plays.
        if stretch.starts_with("t=") {
            draft.block.look.push_str(&format!("<{stretch}>"));
        }
        for file in shown {
            if draft.block.address.is_empty() {
                draft.block.address.clone_from(&file.address);
            }
            draft.picture(tag, file.content.as_deref().unwrap_or(&file.address));
        }
        if draft.block.kind != Kind::Picture {
            draft.stand_in(PICTURE.encode_utf8(&mut [0; 4]), whole);
        }
    }
}

fn is_list(tag: &Tag) -> bool {
    matches!(tag.name.as_str(), "ul" | "ol" | "menu" | "dir")
        || ["ulist", "olist", "colist", "qlist"]
            .iter()
            .any(|class| tag.has_class(class))
}

fn is_figure(tag: &Tag) -> bool {
    ["imageblock", "videoblock", "audioblock", "stemblock"]
        .iter()
        .any(|class| tag.has_class(class))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        compare::{
            matching::{Pair, changed_block_words, match_blocks},
            references::{joined, led_elsewhere},
        },
        render,
    };
    use regex::Regex;
    use std::collections::BTreeMap;

    fn rendered(source: &str) -> String {
        render::render_compared(source, None, &Default::default()).html
    }

    /// Reads the markup that the renderer writes, as a browser would.
    fn parse(html: &str) -> Tag {
        const EMPTY: [&str; 6] = ["br", "hr", "img", "col", "input", "wbr"];
        let new = |place, name: &str| Tag {
            place,
            name: name.to_owned(),
            attributes: Vec::new(),
            children: Vec::new(),
        };
        let mut place = 0;
        let mut open = vec![new(0, "div")];
        let mut rest = html;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("<!--") {
                rest = &after[after.find("-->").unwrap() + 3..];
            } else if let Some(after) = rest.strip_prefix("</") {
                let end = after.find('>').unwrap();
                let tag = open.pop().unwrap();
                assert_eq!(tag.name, after[..end]);
                open.last_mut().unwrap().children.push(Child::Tag(tag));
                rest = &after[end + 1..];
            } else if let Some(after) = rest.strip_prefix('<') {
                let end = after.find([' ', '>']).unwrap();
                place += 1;
                let mut tag = new(place, &after[..end]);
                let mut left = &after[end..];
                while !left.starts_with('>') {
                    let attribute = left.trim_start();
                    let end = attribute.find(['=', ' ', '>']).unwrap();
                    let name = attribute[..end].to_owned();
                    left = &attribute[end..];
                    let mut value = String::new();
                    if let Some(after) = left.strip_prefix("=\"") {
                        let end = after.find('"').unwrap();
                        value = html_escape::decode_html_entities(&after[..end]).into_owned();
                        left = &after[end + 1..];
                    }
                    tag.attributes.push((name, value));
                }
                rest = &left[1..];
                if tag.name == "tr" && open.last().unwrap().name == "table" {
                    place += 1;
                    open.push(new(place, "tbody"));
                } else if EMPTY.contains(&tag.name.as_str()) {
                    open.last_mut().unwrap().children.push(Child::Tag(tag));
                    continue;
                }
                open.push(tag);
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                place += 1;
                let text = html_escape::decode_html_entities(&rest[..end]).into_owned();
                open.last_mut()
                    .unwrap()
                    .children
                    .push(Child::Text(place, text));
                rest = &rest[end..];
            }
            if rest.starts_with("</table>") && open.last().unwrap().name == "tbody" {
                let body = open.pop().unwrap();
                open.last_mut().unwrap().children.push(Child::Tag(body));
            }
        }
        assert_eq!(open.len(), 1);
        open.pop().unwrap()
    }

    /// Every file has its own address as its content, but `gone.png`.
    fn file(address: &str) -> File {
        File {
            address: address.to_owned(),
            content: (address != "gone.png").then(|| format!("id of {address}")),
        }
    }

    fn page(source: &str) -> (Tag, Vec<Draft>, Vec<Part>) {
        let page = parse(&rendered(source));
        let (drafts, parts, _) = blocks(&page, &file);
        (page, drafts, parts)
    }

    fn texts(source: &str) -> Vec<(&'static str, String)> {
        let (_, drafts, _) = page(source);
        let texts = drafts.into_iter().map(|draft| {
            let kind = match draft.block.kind {
                Kind::Heading => "heading",
                Kind::Caption => "caption",
                Kind::Paragraph => "paragraph",
                Kind::ListItem => "item",
                Kind::Term => "term",
                Kind::Row => "row",
                Kind::Admonition => "admonition",
                Kind::Code => "code",
                Kind::Picture => "picture",
                Kind::Drawing => "drawing",
                Kind::Other => "other",
            };
            (kind, draft.block.text)
        });
        texts.collect()
    }

    fn assert_texts(source: &str, expected: &[(&str, &str)]) {
        let texts = texts(source);
        let texts: Vec<_> = texts
            .iter()
            .map(|(kind, text)| (*kind, text.as_str()))
            .collect();
        assert_eq!(texts, expected, "{source}");
    }

    /// What the reader is told about a change: `=` the same, `~` changed, `-`
    /// removed, `+` added.
    fn compared(old: &str, new: &str) -> String {
        let read = |source| {
            let (drafts, _, links) = blocks(&parse(&rendered(source)), &file);
            let blocks: Vec<Block> = drafts.into_iter().map(|draft| draft.block).collect();
            (blocks, links)
        };
        let ((old, from), (new, to)) = (read(old), read(new));
        let mut pairs = match_blocks(&old, &new);
        led_elsewhere([&old, &new], [&from, &to], &mut pairs);
        pairs
            .iter()
            .map(|pair| match pair {
                Pair::Same(..) => '=',
                Pair::Changed(..) => '~',
                Pair::Removed(_) => '-',
                Pair::Added(_) => '+',
            })
            .collect()
    }

    const EVERYTHING: &str = r#"= Pump *guide*
Kim Berg <kim@example.org>; Lo Dahl
2.1, 2026-05-04: Second try
:toc:
:sectnums:
:stem:
:xrefstyle: short

First words with *bold _slanted_* text, a
long line, `code`, a link:https://example.org[link], image:dot.png[Dot], stem:[x^2],
a notefootnote:[See <<sizes>>.], kbd:[Ctrl+S] and (((hidden))) ((shown)).

== Vents

.A titled paragraph
[.lead]
Text +
on two lines.

* One
+
More on one.
** Inner
* [x] Done
* [ ] Not done

. First
[loweralpha]
.. Second

[start=4]
.Steps
. Fourth
+
----
listing in an item
----

Term:: Its meaning.
Other term::
+
--
Open block.
--
Alone::

[horizontal]
Left:: Right

[qanda]
Why?:: Because.

=== Tables

[#sizes]
.Sizes
[%header%footer,cols="1,a,l,e"]
|===
|Name |Any |Plain |Slanted

|Hose
|Text in a cell.

* An item

!===
! Nested ! cell
!===
|  kept
     so
|two

parts

|End | | |
|===

NOTE: Watch out.

.Careful
[WARNING]
====
Hot.

. Wait
====

=== Blocks

====
Example text.
====

.Aside
****
Sidebar text.
****

[quote,Ada,Notes]
____
Quoted.
____

[verse,Bo]
____
Two
  lines
____

> Markdown quote

[abstract]
Short.

.Open me
[%collapsible]
====
Inside.
====

[source,ruby]
.Code
----
require 'x' <1>
puts "a < b" <.>
----
<1> Loads it.
<.> Prints it.

 literal
   text

....
more literal
....

[stem]
++++
x = y^2
++++

.A pump
image::pump.png[Pump,200]

video::tour.mp4[poster=tour.jpg]

.Hum
audio::hum.ogg[]

'''

<<<

[discrete]
== Loose heading

++++
Raw text <b>here</b>
<section><p>and there</p>and <i class="x">after</i></section>
<ul><li>bare item</li></ul>
<table><tr><td>bare</td><td>cells</td></tr></table>
++++

[appendix]
== More

See <<sizes>> and icon:heart[].

[index]
== Index
"#;

    /// The text nodes that a reader sees, outside the table of contents.
    fn visible(tag: &Tag, found: &mut Vec<(usize, String)>) {
        for child in &tag.children {
            match child {
                Child::Text(place, text) => found.push((*place, text.clone())),
                Child::Tag(tag) if tag.is_contents() || tag.is_hidden() => {}
                // Only for a browser that can't play it.
                Child::Tag(tag) if matches!(tag.name.as_str(), "video" | "audio") => {}
                Child::Tag(tag) => visible(tag, found),
            }
        }
    }

    /// The last place in the element at `place`.
    fn last_inside(tag: &Tag, place: usize) -> Option<usize> {
        fn last(tag: &Tag) -> usize {
            match tag.children.last() {
                Some(Child::Tag(tag)) => last(tag),
                Some(Child::Text(place, _)) => *place,
                None => tag.place,
            }
        }
        if tag.place == place {
            return Some(last(tag));
        }
        tag.tags().find_map(|tag| last_inside(tag, place))
    }

    #[test]
    fn every_visible_character_is_in_one_block() {
        for icons in ["", ":icons: font\n", ":icons: image\n"] {
            let source = EVERYTHING.replacen(":toc:\n", &format!(":toc:\n{icons}"), 1);
            let (tree, drafts, _) = page(&source);
            let mut left = Vec::new();
            visible(&tree, &mut left);
            assert!(left.len() > 150);
            let mut covered: BTreeMap<usize, Vec<bool>> = left
                .iter()
                .map(|(place, text)| (*place, vec![false; text.len()]))
                .collect();
            for draft in &drafts {
                let mut end = 0;
                for run in &draft.runs {
                    assert!(run.range.start >= end, "out of order");
                    end = run.range.end;
                    let shown = &draft.block.text[run.range.clone()];
                    match &run.shown {
                        Shown::Text(place, from) => {
                            let text = &left.iter().find(|(known, _)| known == place).unwrap().1;
                            let there = &text[*from..from + shown.len()];
                            let spaces = |text: &str| text.replace(collapses, " ");
                            assert_eq!(spaces(shown), spaces(there));
                            for at in *from..from + shown.len() {
                                let covered = covered.get_mut(place).unwrap();
                                assert!(!std::mem::replace(&mut covered[at], true), "twice");
                            }
                        }
                        Shown::Part(place, part) => {
                            covered.get_mut(place).unwrap()[part.clone()].fill(true);
                        }
                        // Such as an icon and the number that stands for it.
                        Shown::Whole(first, last) => {
                            let end = last_inside(&tree, *last).unwrap();
                            for (place, covered) in &mut covered {
                                if (*first..=end).contains(place) {
                                    covered.fill(true);
                                }
                            }
                        }
                    }
                }
            }
            for (place, text) in left {
                for (at, c) in text.char_indices() {
                    assert!(
                        collapses(c) || covered[&place][at],
                        "{text:?} isn't covered"
                    );
                }
            }
        }
    }

    #[test]
    fn each_kind_of_block_is_told_apart() {
        assert_texts(
            "= Guide\nKim Berg\n\nIntro\nover two lines.\n\n== Vents\n\n* One\n+\nMore.\n\n** Two\n\nWords.\n\nTerm:: Meaning.\n\n[horizontal]\nLeft:: Right\n\n[qanda]\nWhy?:: Because.\n",
            &[
                ("heading", "Guide"),
                ("other", "Kim Berg"),
                ("paragraph", "Intro over two lines."),
                ("heading", "Vents"),
                ("item", "One"),
                ("paragraph", "More."),
                ("item", "Two"),
                ("paragraph", "Words."),
                ("term", "Term"),
                ("paragraph", "Meaning."),
                ("term", "Left"),
                ("paragraph", "Right"),
                ("term", "Why?"),
                ("paragraph", "Because."),
            ],
        );
        assert_texts(
            ".Sizes\n[cols=\"1,a\"]\n|===\n|Hose\n|Text.\n\n|A\n\nB |\n|===\n\nNOTE: Watch.\n\n[TIP]\n====\nOne.\n\nTwo.\n====\n",
            &[
                ("caption", "Table 1. Sizes"),
                ("row", "Hose\t"),
                ("paragraph", "Text."),
                ("row", "A\nB\t"),
                ("admonition", "Note\tWatch."),
                ("admonition", "Tip\t"),
                ("paragraph", "One."),
                ("paragraph", "Two."),
            ],
        );
        assert_texts(
            ".Run\n----\na\n  b\n----\n\n.Pump\nimage::pump.png[]\n\n[verse,Bo]\n____\nx\n  y\n____\n\n'''\n\n[quote,Ada]\nQuoted.\n",
            &[
                ("caption", "Run"),
                ("code", "a\n  b"),
                ("picture", ""),
                ("caption", "Figure 1. Pump"),
                ("paragraph", "x\n  y"),
                ("other", "\u{2014} Bo"),
                ("other", ""),
                ("paragraph", "Quoted."),
                ("other", "\u{2014} Ada"),
            ],
        );
    }

    #[test]
    fn loose_text_beside_blocks_is_found_where_it_stands() {
        let (tree, drafts, _) = page(
            "++++\n<div>Loose <b>words</b>\n<p>A block.</p> and <i>more</i> </div>\n<ul><li>bare</li></ul>\n++++\n",
        );
        let found: Vec<_> = drafts
            .iter()
            .map(|draft| (draft.block.text.as_str(), draft.stretch.is_some()))
            .collect();
        assert_eq!(
            found,
            [
                ("Loose words", true),
                ("A block.", false),
                ("and more", true),
                ("bare", false)
            ]
        );
        let div = tree.tags().next().unwrap();
        let places: Vec<usize> = div
            .children
            .iter()
            .map(|child| match child {
                Child::Tag(tag) => tag.place,
                Child::Text(place, _) => *place,
            })
            .collect();
        assert_eq!(drafts[0].stretch, Some((places[0], places[1])));
        assert_eq!(drafts[2].stretch, Some((places[4], places[5])));
    }

    #[test]
    fn numbers_from_the_page_are_not_changes() {
        for (old, new, expected) in [
            // A new section, table, note and callout renumber those after them.
            (
                ":sectnums:\n\n== Roof\n\nText.\n",
                ":sectnums:\n\n== New\n\n== Roof\n\nText.\n",
                "+==",
            ),
            (
                ".B\n|===\n|x\n|===\n",
                ".A\n|===\n|w\n|===\n\n.B\n|===\n|x\n|===\n",
                "++==",
            ),
            (
                "Two.footnote:[b]\n",
                "One.footnote:[a]\n\nTwo.footnote:[b]\n",
                "+=+=",
            ),
            (
                ":xrefstyle: short\n\nSee <<b>>.\n\n[#b]\n.B\n|===\n|x\n|===\n",
                ":xrefstyle: short\n\nSee <<b>>.\n\n.A\n|===\n|w\n|===\n\n[#b]\n.B\n|===\n|x\n|===\n",
                "=++==",
            ),
            (
                ":icons: font\n\n----\na <1>\n----\n<1> A\n",
                ":icons: font\n\n----\na <1>\n----\n<1> A\n<1> B\n",
                "==+",
            ),
            // The same ones, typed.
            ("== 1. Roof\n", "== 2. Roof\n", "~"),
            (".Table 1. B\nText.\n", ".Table 2. B\nText.\n", "~="),
            (
                "[caption=\"Table 1. \"]\n.B\n|===\n|x\n|===\n",
                "[caption=\"Table 2. \"]\n.B\n|===\n|x\n|===\n",
                "~=",
            ),
            ("----\na <1>\n----\n", "----\na <2>\n----\n", "~"),
            ("See [1].\n", "See [2].\n", "~"),
        ] {
            assert_eq!(compared(old, new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn what_the_reader_cannot_see_is_no_change() {
        for (old, new) in [
            ("One line of text.\n", "One\nline  of\ntext.\n"),
            ("[#a]\nText.\n", "[#b]\nText.\n"),
            ("Text.\n", "// A note\nText.\n"),
            ("A term.\n", "A term(((term))).\n"),
            ("== One\n\nText.\n", "== One\n\nText.\n\n// end\n"),
        ] {
            assert!(
                !compared(old, new).contains(['~', '+', '-']),
                "{old} -> {new}"
            );
        }
    }

    #[test]
    fn a_change_of_form_is_found() {
        for (old, new, expected) in [
            ("Some *bold* text.\n", "Some bold text.\n", "~"),
            ("* A\n* B\n", ". A\n. B\n", "~~"),
            (". A\n", "[start=3]\n. A\n", "~"),
            ("* A\n* B\n", "* A\n** B\n", "=~"),
            ("|===\n|a\n|===\n", "[width=50%]\n|===\n|a\n|===\n", "~"),
            (
                "|===\n|a |b\n|===\n",
                "[cols=\"1,3\"]\n|===\n|a |b\n|===\n",
                "~",
            ),
            ("Text.\n", "****\nText.\n****\n", "~"),
            // Out of the admonition, which stays as it was.
            (
                "[TIP]\n====\nOne.\n\nTwo.\n====\n",
                "[TIP]\n====\nOne.\n====\n\nTwo.\n",
                "==~",
            ),
            (
                "[TIP]\n====\nOne.\n====\n",
                "[NOTE]\n====\nOne.\n====\n",
                "-+=",
            ),
            (
                ":icons: font\n\nTIP: One.\n",
                ":icons: font\n\nNOTE: One.\n",
                "~",
            ),
            (
                "[%collapsible]\n====\nx\n====\n",
                "[%collapsible%open]\n====\nx\n====\n",
                "=~",
            ),
            ("== A\n\nText.\n", "[.new]\n== A\n\nText.\n", "~="),
            ("'''\n", "<<<\n", "~"),
            ("video::a.mp4[]\n", "video::a.mp4[start=20]\n", "~"),
            (
                "https://a.example[Here]\n",
                "https://b.example[Here]\n",
                "~",
            ),
        ] {
            assert_eq!(compared(old, new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn what_an_item_gets_does_not_change_those_after_it() {
        let both = |old: &str, new: &str, expected: &str| {
            assert_eq!(compared(old, new), expected, "{old}\n->\n{new}");
            let back = expected.replace('+', "-");
            assert_eq!(compared(new, old), back, "{new}\n->\n{old}");
        };
        let more = [
            "Under",
            "+\nMore text.",
            "+\n----\ncode\n----",
            "+\n|===\n|cell\n|===",
        ];
        for sign in ["*", ".", "* [x]", "* [ ]"] {
            for (at, more) in more.iter().enumerate() {
                let nested = format!("{} {more}", sign[..1].repeat(2));
                let more = if at == 0 { nested.as_str() } else { more };
                both(
                    &format!("{sign} One\n{sign} Two\n{sign} Three\n"),
                    &format!("{sign} One\n{more}\n{sign} Two\n{sign} Three\n"),
                    "=+==",
                );
            }
        }
        // Lists of other sorts in an item, and in the list in an item.
        both("* One\n* Two\n", "* One\n. Under\n* Two\n", "=+=");
        both("* One\n* Two\n", "* One\nTerm:: Text\n* Two\n", "=++=");
        both(
            "* One\n** In\n** Next\n* Two\n",
            "* One\n** In\n*** Deep\n** Next\n* Two\n",
            "==+==",
        );
        both("a:: One\nb:: Two\n", "a:: One\n* Under\nb:: Two\n", "==+==");
        both(
            "----\na <1>\nb <2>\n----\n<1> One\n<2> Two\n",
            "----\na <1>\nb <2>\n----\n<1> One\n* Under\n<2> Two\n",
            "==+=",
        );
        // In a cell and in an admonition.
        both(
            "[cols=\"a\"]\n|===\n|\n* One\n* Two\n|===\n",
            "[cols=\"a\"]\n|===\n|\n* One\n** Under\n* Two\n|===\n",
            "==+=",
        );
        both(
            "NOTE: x\n\n[TIP]\n====\n* One\n* Two\n====\n",
            "NOTE: x\n\n[TIP]\n====\n* One\n** Under\n* Two\n====\n",
            "===+=",
        );
        // What comes after the list.
        both("* One\n\nText.\n", "* One\n** Under\n\nText.\n", "=+=");
        // Another sign or level is a change, also after such an item.
        for (old, new, expected) in [
            (
                "* One\n** Under\n* Two\n",
                "* One\n** Under\n** Two\n",
                "==~",
            ),
            (
                "* One\n** Under\n* Two\n",
                ". One\n** Under\n. Two\n",
                "~=~",
            ),
            (
                "* One\n** Under\n* Two\n",
                "* One\n.. Under\n* Two\n",
                "=~=",
            ),
            (
                "* One\n* Two\n",
                "[square]\n* One\n** Under\n* Two\n",
                "~+~",
            ),
        ] {
            assert_eq!(compared(old, new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn a_reference_that_leads_elsewhere_is_a_change() {
        let sections = |to: &str| {
            format!(
                ":sectnums:\n:xrefstyle: short\n\nSee <<{to}>>.\n\n[#b]\n== Same\n\nx\n\n[#c]\n== Same\n\ny\n"
            )
        };
        let figures = |first: &str, second: &str| {
            format!(
                ":xrefstyle: short\n\nSee <<fig>>.\n\n[#{first}]\n.Pump\nimage::pump.png[]\n\n[#{second}]\n.Hose\nimage::hose.png[]\n"
            )
        };
        let notes = |to: &str| {
            format!(
                "One footnote:x[Low] and two footnote:y[High].\n\nThe pump follows footnote:{to}[].\n"
            )
        };
        for (old, new, expected) in [
            (notes("x"), notes("y"), "=~=="),
            (sections("b"), sections("c"), "~===="),
            // The name moved to another figure, with nothing else to see.
            (figures("fig", "other"), figures("other", "fig"), "~===="),
            (
                "See <<t,here>>.\n\n[#t]\nOne.\n\nTwo.\n".into(),
                "See <<t,here>>.\n\nOne.\n\n[#t]\nTwo.\n".into(),
                "~==",
            ),
            // The inner of two numbered blocks.
            (
                ":xrefstyle: short\n\nSee <<e>>.\n\n[#e]\n.Outer\n====\n.Inner\n=====\nx\n=====\n====\n".into(),
                ":xrefstyle: short\n\nSee <<e>>.\n\n.Outer\n====\n[#e]\n.Inner\n=====\nx\n=====\n====\n".into(),
                "~===",
            ),
            // A name that no longer leads anywhere on the page.
            (
                "See <<a,it>>.\n\n[#a]\nOne.\n".into(),
                "See <<a,it>>.\n\nOne.\n".into(),
                "~=",
            ),
        ] {
            assert_eq!(compared(&old, &new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn the_words_of_a_reference_that_leads_elsewhere_are_marked() {
        let marked = |old: &str, new: &str| {
            let read = |source: &str| {
                let (drafts, _, links) = blocks(&parse(&rendered(source)), &file);
                let blocks: Vec<Block> = drafts.into_iter().map(|draft| draft.block).collect();
                (blocks, links)
            };
            let ((old, from), (new, to)) = (read(old), read(new));
            let mut pairs = match_blocks(&old, &new);
            let mut found = led_elsewhere([&old, &new], [&from, &to], &mut pairs);
            let [gone, added] = found.remove(&0).unwrap_or_default();
            let words = |ranges: Vec<Range<usize>>, blocks: &[Block]| {
                let words = ranges
                    .into_iter()
                    .map(|range| blocks[0].text[range].to_owned());
                words.collect::<Vec<_>>()
            };
            (words(gone, &old), words(added, &new))
        };
        let words = |gone: &[&str], added: &[&str]| {
            let owned = |words: &[&str]| words.iter().map(|word| word.to_string()).collect();
            (owned(gone), owned(added))
        };
        let places = "\n\n[#a]\nOne.\n\n[#b]\nTwo.\n";
        // The place is gone, or there is one now.
        let (with, without) = (
            "See <<a,it>> and <<b,that>>.\n\n[#a]\nOne.\n",
            "See <<a,it>> and <<b,that>>.\n\nOne.\n",
        );
        assert_eq!(marked(with, without), words(&["it"], &["it"]));
        assert_eq!(marked(without, with), words(&["it"], &["it"]));
        // Another reference before it doesn't shift the rest. The comparison of
        // the words marks that one.
        assert_eq!(
            marked(
                &format!("See <<a,it>> and <<b,that>>.{places}"),
                &format!("Or <<b,this>>, see <<a,it>> and <<a,that>>.{places}")
            ),
            words(&["that"], &["that"])
        );
        // A sentence that is put before the same one with the same places. The
        // comparison of the words marks it.
        assert_eq!(
            marked(
                &format!("See <<a,it>>, <<b,it>> and <<b,that>>.{places}"),
                &format!(
                    "See <<a,it>>, <<a,it>> and <<b,that>>. See <<a,it>>, <<b,it>> and <<b,that>>.{places}"
                )
            ),
            words(&[], &[])
        );
        // Spaces that changed don't matter.
        assert_eq!(
            marked(
                &format!("A  b &#160;<<a,it>>, <<b,that>>.{places}"),
                &format!("A&#160; b <<a,it>>, <<a,that>>.{places}")
            ),
            words(&["that"], &["that"])
        );
        // Not an added one, also among equal notes.
        assert_eq!(
            marked(
                "Afootnote:[See it.] bfootnote:[See it.] c.\n",
                "Afootnote:[See it.] bfootnote:[See it.] c.footnote:[See it.]\n"
            ),
            words(&[], &[])
        );
    }

    #[test]
    fn footnotes_with_the_same_text_are_the_same_place() {
        let page = |notes: &[(&str, &str)]| {
            let lines = notes
                .iter()
                .map(|(text, note)| format!("{text}footnote:[{note}]\n\n"));
            lines.collect::<String>()
        };
        let manual = "See the manual.";
        let (a, b, c) = (
            ("Open it.", manual),
            ("Clean it.", manual),
            ("Close it.", manual),
        );
        let new = ("Wait.", manual);
        let (low, high) = (("Fill it.", "Not too low."), ("Lift it.", "Not too high."));
        for (old, new, expected) in [
            // At the end, at the start and in the middle.
            (page(&[a, b, c]), page(&[a, b, c, new]), "===+|===+"),
            (page(&[a, b, c]), page(&[new, a, b, c]), "+===|===+"),
            (page(&[a, b, c]), page(&[a, new, b, c]), "=+==|===+"),
            (page(&[a, b, c]), page(&[a, c]), "=-=|==-"),
            // Among other notes.
            (
                page(&[low, a, high, b]),
                page(&[low, a, new, high, b]),
                "==+==|===+=",
            ),
            (
                page(&[a, low, b, high, c]),
                page(&[a, low, high, c]),
                "==-==|==-==",
            ),
            // One of them says something else.
            (
                page(&[a, b, c]),
                page(&[a, ("Clean it.", "Not hot."), c]),
                "===|==-+",
            ),
        ] {
            let found = compared(&old, &new);
            let (texts, notes) = expected.split_once('|').unwrap();
            assert_eq!(found[..texts.len()], *texts, "{old}\n->\n{new}");
            // Which of the equal notes counts as the new one doesn't matter.
            let sorted = |pairs: &str| {
                let mut pairs: Vec<char> = pairs.chars().collect();
                pairs.sort_unstable();
                pairs
            };
            assert_eq!(
                sorted(&found[texts.len()..]),
                sorted(notes),
                "{old}\n->\n{new}"
            );
        }
        // Several in one paragraph.
        assert_eq!(
            compared(
                "Afootnote:[See it.] bfootnote:[See it.] c.\n",
                "Afootnote:[See it.] bfootnote:[See it.] c. New.footnote:[See it.]\n"
            )
            .matches('+')
            .count(),
            1
        );
        // Another text is still another place, and so is another link.
        let two = |to: &str| {
            format!(
                "A footnote:x[Low] b footnote:y[High] c footnote:z[Low].\n\nSee footnote:{to}[].\n"
            )
        };
        assert_eq!(compared(&two("x"), &two("z")), "=====");
        assert_eq!(compared(&two("x"), &two("y")), "=~===");
        let links = |to: &str| {
            format!(
                "A footnote:x[https://a.example[Manual]] b footnote:y[https://b.example[Manual]].\n\nSee footnote:{to}[].\n"
            )
        };
        assert_eq!(compared(&links("x"), &links("y")), "=~==");
        // Two sections with the same title are still two places.
        let sections = |to: &str| format!("See <<{to}>>.\n\n[#b]\n== Same\n\n[#c]\n== Same\n");
        assert_eq!(compared(&sections("b"), &sections("c")), "~==");
    }

    #[test]
    fn many_references_in_a_paragraph_are_compared_quickly() {
        let text = |first: &str, count: usize| {
            let notes: String = (0..count)
                .map(|at| format!("w{at} footnote:[Note {}.] ", at % 700))
                .collect();
            format!("{first}Words {notes}\n")
        };
        let started = std::time::Instant::now();
        // One more before them, so all of them get another number.
        for count in [900, 3000] {
            let found = compared(&text("", count), &text("New footnote:[It.] ", count));
            assert_eq!(found.matches('+').count(), 1, "{found}");
            assert_eq!(found.matches(['~', '-']).count(), 1, "{found}");
        }
        assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
    }

    #[test]
    fn a_reference_that_stays_is_not_marked_beside_a_new_one() {
        // The first pair, with braces around all that is marked.
        let painted = |old: &str, new: &str| {
            let read = |source: &str| {
                let (drafts, _, links) = blocks(&parse(&rendered(source)), &file);
                let blocks: Vec<Block> = drafts.into_iter().map(|draft| draft.block).collect();
                (blocks, links)
            };
            let ((old, from), (new, to)) = (read(old), read(new));
            let mut pairs = match_blocks(&old, &new);
            let mut found = led_elsewhere([&old, &new], [&from, &to], &mut pairs);
            let at = pairs
                .iter()
                .position(|pair| matches!(pair, Pair::Changed(..)));
            let Some(Pair::Changed(i, j)) = at.map(|at| &pairs[at]) else {
                return Default::default();
            };
            let (gone, added) = changed_block_words(&old[*i], &new[*j]);
            let [from, to] = found.remove(&at.unwrap()).unwrap_or_default();
            [
                (&old[*i], joined(gone, &from)),
                (&new[*j], joined(added, &to)),
            ]
            .map(|(block, ranges)| {
                let mut text = block.text.clone();
                for range in ranges.iter().rev() {
                    text.insert(range.end, '}');
                    text.insert(range.start, '{');
                }
                text.replace(OWN_NUMBER, "#")
            })
        };
        let figures = "\n\n[#a]\n.A\nimage::a.png[]\n\n[#b]\n.B\nimage::b.png[]\n\n[#c]\n.C\nimage::c.png[]\n";
        let page = |text: &str| format!(":xrefstyle: short\n\n{text}{figures}");
        for (old, new, [gone, added]) in [
            (
                "See <<b>>.",
                "See <<a>> and <<b>>.",
                ["See Figure #.", "See {Figure # and} Figure #."],
            ),
            (
                "See <<a>>.",
                "See <<a>> and <<b>>.",
                ["See Figure #.", "See Figure # {and Figure #}."],
            ),
            (
                "See <<a>>, <<b>> and <<c>>.",
                "See <<a>> and <<b>>.",
                [
                    "See Figure #{,} Figure # {and Figure #}.",
                    "See Figure # {and} Figure #.",
                ],
            ),
            (
                "See <<a>>, <<b>> and <<c>>.",
                "See <<b>> and <<c>>.",
                [
                    "See {Figure #,} Figure # and Figure #.",
                    "See Figure # and Figure #.",
                ],
            ),
            (
                "See <<a>>, <<b>> and <<c>>.",
                "See <<a>> and <<c>>.",
                [
                    "See Figure #{, Figure #} and Figure #.",
                    "See Figure # and Figure #.",
                ],
            ),
            (
                "Open <<a>>. Open <<b>>. Open <<c>>.",
                "Open <<b>>. Open <<c>>.",
                [
                    "{Open Figure #.} Open Figure #. Open Figure #.",
                    "Open Figure #. Open Figure #.",
                ],
            ),
            (
                "Open <<b>> now.",
                "Open <<a>> now. Open <<b>> now.",
                [
                    "Open Figure # now.",
                    "{Open Figure # now.} Open Figure # now.",
                ],
            ),
            (
                "See <<a>>, <<b>> now.",
                "See <<a>>, <<a>> now. See <<a>>, <<b>> now.",
                [
                    "See Figure #, Figure # now.",
                    "{See Figure #, Figure # now.} See Figure #, Figure # now.",
                ],
            ),
            (
                "Look at <<b>> now.",
                "Look at <<a>> now. Look at <<b>> now.",
                [
                    "Look at Figure # now.",
                    "{Look at Figure # now.} Look at Figure # now.",
                ],
            ),
            // A reference that leads elsewhere is marked where it stands.
            (
                "Open <<a>>. Open <<b>>. Open <<c>>.",
                "Open <<a>>. Open <<c>>. Open <<c>>.",
                [
                    "Open Figure #. Open {Figure #}. Open Figure #.",
                    "Open Figure #. Open {Figure #}. Open Figure #.",
                ],
            ),
            (
                "Open <<a>> and wait.",
                "Open <<b>> and wait long.",
                [
                    "Open {Figure #} and wait.",
                    "Open {Figure #} and wait {long}.",
                ],
            ),
            // Its words changed, and the place is the same.
            (
                "Open <<a,the pump>> now please.",
                "Open <<a,the red pump>> now please.",
                [
                    "Open the pump now please.",
                    "Open the {red} pump now please.",
                ],
            ),
        ] {
            assert_eq!(
                painted(&page(old), &page(new)),
                [gone, added],
                "{old} -> {new}"
            );
        }
        let note = |text: &str| format!("Word{text} end here.\n");
        let (one, two) = ("footnote:[Low.]", "footnote:[High.]");
        let both = format!("{one}{two}");
        for (old, new, [gone, added]) in [
            (&*both, two, ["Word{[#]}[#] end here.", "Word[#] end here."]),
            (&both, one, ["Word[#]{[#]} end here.", "Word[#] end here."]),
            (two, &both, ["Word[#] end here.", "Word{[#]}[#] end here."]),
            (one, &both, ["Word[#] end here.", "Word[#]{[#]} end here."]),
        ] {
            assert_eq!(
                painted(&note(old), &note(new)),
                [gone, added],
                "{old} -> {new}"
            );
        }
        // In a long paragraph too.
        let long = |skip: usize| {
            let notes = (0..2000).filter(|at| *at != skip);
            let notes: String = notes.map(|at| format!("wfootnote:[N{at}.] ")).collect();
            format!("{notes}\n")
        };
        let [gone, added] = painted(&long(9999), &long(700));
        assert_eq!(
            (gone.matches('{').count(), added.matches('{').count()),
            (1, 0)
        );
    }

    #[test]
    fn a_place_that_was_rewritten_is_the_same_place() {
        for (old, new, expected) in [
            (
                "Start it. footnote:x[Not cold.]\n\nStop it. footnote:x[]\n",
                "Start it. footnote:x[Only warm.]\n\nStop it. footnote:x[]\n",
                "==-+",
            ),
            (
                "See <<fig,the picture>>.\n\n[#fig]\n.A red pump\nimage::pump.png[]\n",
                "See <<fig,the picture>>.\n\n[#fig]\n.Long hoses\nimage::hose.png[]\n",
                "=--++",
            ),
            // With another name it is another place.
            (
                "See <<a,it>>.\n\n[#a]\nRed pumps.\n",
                "See <<b,it>>.\n\n[#b]\nLong hoses!\n",
                "~-+",
            ),
        ] {
            assert_eq!(compared(old, new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn a_reference_to_the_same_place_stays_the_same() {
        let numbered = ":sectnums:\n:xrefstyle: short\n\n";
        for (old, new, expected) in [
            // Another note, table and section before it.
            (
                "A footnote:x[one]\n\nB footnote:x[]\n".to_owned(),
                "New footnote:[zero]\n\nA footnote:x[one]\n\nB footnote:x[]\n".to_owned(),
                "+==+=",
            ),
            (
                format!("{numbered}See <<b>>.\n\n[#b]\n== Roof\n\nx\n"),
                format!("{numbered}See <<b>>.\n\n== New\n\n[#b]\n== Roof\n\nx\n"),
                "=+==",
            ),
            // The place has another name now, and the reference uses it.
            (
                format!("{numbered}See <<b>>.\n\n[#b]\n== Roof\n\nx\n"),
                format!("{numbered}See <<c>>.\n\n[#c]\n== Roof\n\nx\n"),
                "===",
            ),
            // The place says something else.
            (
                "A footnote:x[Only when cold.]\n\nB footnote:x[]\n".into(),
                "A footnote:x[Only when warm.]\n\nB footnote:x[]\n".into(),
                "==~",
            ),
            (
                format!("{numbered}See <<b>>.\n\n[#b]\n== Engine\n\nStart it twice.\n"),
                format!("{numbered}See <<b>>.\n\n[#b]\n== Motor\n\nStart it twice.\n"),
                "=-+=",
            ),
            // A new first row in a table without a caption.
            (
                "See <<t,the table>>.\n\n[#t]\n|===\n|a |b\n|c |d\n|===\n".into(),
                "See <<t,the table>>.\n\n[#t]\n|===\n|new |row\n|a |b\n|c |d\n|===\n".into(),
                "=+==",
            ),
        ] {
            assert_eq!(compared(&old, &new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn a_diagram_of_another_kind_is_a_change() {
        let diagram = |kind: &str, fence: &str| format!("[{kind}]\n{fence}\na -> b\n{fence}\n");
        for fence in ["----", "...."] {
            assert_eq!(
                compared(&diagram("mermaid", fence), &diagram("ditaa", fence)),
                "~"
            );
            assert_eq!(
                compared(&diagram("ditaa", fence), &diagram("ditaa", fence)),
                "="
            );
        }
    }

    #[test]
    fn the_numbers_and_highlights_of_code_lines_are_compared() {
        let code = |options: &str| {
            format!(
                ":source-highlighter: rouge\n\n.Run\n[source,ruby{options}]\n----\na = 1 <1>\nb = 2\nc = 3\n----\n<1> A\n"
            )
        };
        for (old, new, expected) in [
            ("", ",linenums", "=~="),
            (",linenums", ",linenums,start=7", "=~="),
            (",linenums,start=1", ",linenums", "==="),
            ("", ",highlight=2", "=~="),
            (",highlight=1", ",highlight=2", "=~="),
            (",highlight=2-3", ",highlight=\"2,3\"", "==="),
            // Only numbered lines begin somewhere.
            ("", ",start=7", "==="),
        ] {
            for icons in ["", ":icons: font\n", ":icons: image\n"] {
                let (old, new) = (code(old), code(new));
                let (old, new) = (format!("{icons}{old}"), format!("{icons}{new}"));
                assert_eq!(compared(&old, &new), expected, "{old}\n->\n{new}");
            }
        }
        // Without that highlighter a reader never sees them.
        let plain = |options: &str| format!("[source,ruby{options}]\n----\na\n----\n");
        assert_eq!(compared(&plain(""), &plain(",linenums")), "=");
    }

    #[test]
    fn a_document_cannot_leave_a_text_out_of_the_comparison() {
        for markup in [
            "<p data-compare>Limit 5 bar</p>",
            "<p DATA-Compare=\"x\">Limit 5 bar</p>",
            "<p>Hi <span\ndata-compare='bar'>Limit 5 bar</span></p>",
            "<p title=\"a\"data-compare-source=\"x\">Limit 5 bar</p>",
            "<h2 data-page-number=\"Limit 5 \">Limit 5 bar</h2>",
            "<div class=\"content\"><pre>a</pre><div data-edit-code-gutter=\"1\">Limit 5 bar</div></div>",
            "<i class=\"ade-file-icon-fallback\">Limit 5 bar</i>",
            "<object data=\"x.svg\">Limit 5 bar</object>",
        ] {
            let page = |markup: &str| format!("One.\n\n++++\n{markup}\n++++\n");
            let shown = rendered(&page(markup));
            let own = Regex::new("(?i)<[^>]*data-(compare|page)").unwrap();
            assert!(!own.is_match(&shown), "{shown}");
            // The small reader of these tests knows only plain markup.
            if !markup.contains(['\'', '\n']) && !markup.contains("a\"data") {
                let new = page(&markup.replace('5', "6"));
                let pairs = compared(&page(markup), &new);
                let same = pairs.trim_end_matches('~').len();
                assert_eq!(pairs[same..].len(), 1, "{markup}: {pairs}");
                assert!(!pairs[..same].contains(|pair| pair != '='), "{markup}");
            }
        }
        // As a text it stays what it is.
        let typed = "Set `data-compare=x` and data-page-number here.\n";
        assert_eq!(
            texts(typed),
            [(
                "paragraph",
                "Set data-compare=x and data-page-number here.".into()
            )]
        );
        assert_eq!(texts("image:data-page-number[data-compare]\n").len(), 1);
    }

    #[test]
    fn pictures_are_named_by_their_content() {
        let (_, drafts, _) = page(
            "image::pump.png[]\n\nA image:dot.png[] and image:gone.png[].\n\nvideo::tour.mp4[poster=tour.jpg,start=5]\n\n|===\n|image:dot.png[]\n|===\n\nimage::https://example.org/far.png[]\n",
        );
        let found: Vec<_> = drafts
            .iter()
            .map(|draft| (draft.block.address.as_str(), draft.block.pictures.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("pump.png", "id of pump.png"),
                ("dot.png", "id of dot.png\ngone.png"),
                ("tour.mp4", "id of tour.mp4\nid of tour.jpg"),
                ("dot.png", "id of dot.png"),
                (
                    "https://example.org/far.png",
                    "id of https://example.org/far.png"
                ),
            ]
        );
        for draft in &drafts {
            assert!(!draft.block.look.contains(".png") && !draft.block.look.contains(".jpg"));
            let named = draft.block.pictures.lines().count();
            assert_eq!(draft.shown_pictures.len(), named);
        }
        assert_eq!(drafts[1].block.text, "A \u{fffc} and \u{fffc}.");
    }

    #[test]
    fn a_picture_between_words_is_a_change_at_its_place() {
        let words = |source| page(source).1.remove(0).block;
        let (old, new) = (
            words("Press the key.\n"),
            words("Press image:key.png[] the key.\n"),
        );
        let (gone, added) = super::super::matching::changed_block_words(&old, &new);
        assert_eq!((gone.len(), added.len()), (0, 1));
        assert_eq!(&new.text[added[0].clone()], "\u{fffc}");
    }

    #[test]
    fn an_equation_is_compared_by_its_source() {
        let mut tree = parse(
            "<div class=\"stemblock\"><div class=\"content\"><img alt=\"x\"></div></div><div class=\"paragraph\"><p>So <span><span hidden>$x$</span><img src=\"data:a\"></span>.</p></div>",
        );
        let Child::Tag(block) = &mut tree.children[0] else {
            unreachable!()
        };
        let Child::Tag(body) = &mut block.children[0] else {
            unreachable!()
        };
        body.attributes.push((SOURCE.into(), "x + y".into()));
        let Child::Tag(paragraph) = &mut tree.children[1] else {
            unreachable!()
        };
        let Child::Tag(paragraph) = &mut paragraph.children[0] else {
            unreachable!()
        };
        let Child::Tag(inline) = &mut paragraph.children[1] else {
            unreachable!()
        };
        inline.attributes.push((SOURCE.into(), "x".into()));
        let (drafts, ..) = blocks(&tree, &file);
        assert_eq!(drafts[0].block.text, "x + y");
        assert!(matches!(drafts[0].block.kind, Kind::Drawing));
        assert_eq!(drafts[1].block.text, "So x.");
        assert!(drafts.iter().all(|draft| draft.block.pictures.is_empty()));
    }

    #[test]
    fn sections_have_their_names_and_places() {
        let sections = |source: &str| {
            let (_, drafts, parts) = page(source);
            let parts: Vec<_> = parts
                .iter()
                .map(|part| {
                    let name = part.heading.map(|at| drafts[at].name());
                    (name.unwrap_or_default(), part.parent, part.elements.len())
                })
                .collect();
            let inside: Vec<_> = drafts.iter().map(|draft| draft.section).collect();
            (parts, inside)
        };
        let named = |name: &str, parent, elements| (name.to_owned(), parent, elements);
        assert_eq!(
            sections(
                "= Guide\n:sectnums:\n\nIntro.\n\n== Roof\n\n[discrete]\n=== Loose\n\n=== Vents\n\nText.\n\n== Floor\n\nLast.footnote:[Note]\n"
            ),
            (
                vec![
                    named("", None, 1),
                    named("Roof", None, 1),
                    named("Vents", Some(1), 1),
                    named("Floor", None, 1),
                ],
                vec![
                    None,
                    Some(0),
                    Some(1),
                    Some(1),
                    Some(2),
                    Some(2),
                    Some(3),
                    Some(3),
                    None
                ],
            )
        );
        // Without a title, nothing on the page groups the first words.
        assert_eq!(
            sections("One.\n\nTwo.\n\n== Roof\n\nText.\n").0,
            [named("", None, 2), named("Roof", None, 1)]
        );
        assert_eq!(sections("One.\n\nTwo.\n").0, []);
        assert_eq!(
            sections(
                "= Book\n:doctype: book\n\nIntro.\n\n= Start\n\nOpening.\n\n== One\n\nText.\n\n== Two\n\nText.\n\n= End\n\n== Three\n\nText.\n"
            )
            .0,
            [
                named("", None, 1),
                named("Start", None, 4),
                named("One", Some(1), 1),
                named("Two", Some(1), 1),
                named("End", None, 2),
                named("Three", Some(4), 1),
            ]
        );
    }

    #[test]
    fn a_long_page_is_read_quickly() {
        let mut source = String::from("= Long\n:sectnums:\n\n");
        for part in 0..200 {
            source += &format!("== Part {part}\n\n");
            for line in 0..20 {
                source += &format!("Paragraph {line} with *bold* words and <<_part_{part}>>.\n\n");
            }
            source += "|===\n";
            source += &"|a |b |c\n".repeat(20);
            source += "|===\n\n";
        }
        let html = rendered(&source);
        let page = parse(&html);
        let start = std::time::Instant::now();
        let (drafts, ..) = blocks(&page, &file);
        assert_eq!(drafts.len(), 1 + 200 * 41);
        assert!(start.elapsed().as_millis() < 1500, "{:?}", start.elapsed());
    }
}
