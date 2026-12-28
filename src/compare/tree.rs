//! A page as a tree of its own, apart from the browser.

use super::{notes, page::SOURCE};

/// An element of a page.
pub(super) struct Tag {
    pub(super) place: usize,
    pub(super) name: String,
    pub(super) attributes: Vec<(String, String)>,
    pub(super) children: Vec<Child>,
}

pub(super) enum Child {
    Tag(Tag),
    Text(usize, String),
}

impl Tag {
    pub(super) fn get(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    pub(super) fn has_class(&self, class: &str) -> bool {
        self.classes().any(|known| known == class)
    }

    pub(super) fn classes(&self) -> impl Iterator<Item = &str> {
        self.get("class").unwrap_or_default().split_whitespace()
    }

    pub(super) fn tags(&self) -> impl Iterator<Item = &Tag> {
        self.children.iter().filter_map(|child| match child {
            Child::Tag(tag) => Some(tag),
            Child::Text(..) => None,
        })
    }

    /// Nothing of these shows on a page.
    pub(super) fn is_hidden(&self) -> bool {
        matches!(
            self.name.as_str(),
            "script"
                | "style"
                | "template"
                | "noscript"
                | "head"
                | "title"
                | "meta"
                | "link"
                | "base"
                | "param"
                | "source"
                | "track"
                | "datalist"
        )
    }

    /// Whether it begins a line of its own.
    pub(super) fn is_block(&self) -> bool {
        matches!(
            self.name.as_str(),
            "address"
                | "article"
                | "aside"
                | "blockquote"
                | "caption"
                | "center"
                | "col"
                | "colgroup"
                | "dd"
                | "details"
                | "dialog"
                | "dir"
                | "div"
                | "dl"
                | "dt"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "hgroup"
                | "hr"
                | "legend"
                | "li"
                | "main"
                | "menu"
                | "nav"
                | "ol"
                | "p"
                | "pre"
                | "search"
                | "section"
                | "summary"
                | "table"
                | "tbody"
                | "td"
                | "tfoot"
                | "th"
                | "thead"
                | "tr"
                | "ul"
        )
    }

    /// Shown as one thing. Nothing can be marked inside it.
    pub(super) fn is_drawn(&self) -> bool {
        matches!(
            self.name.as_str(),
            "svg" | "math" | "canvas" | "select" | "textarea" | "button" | "meter" | "progress"
        )
    }

    pub(super) fn contains_block(&self) -> bool {
        !self.is_drawn()
            && self
                .tags()
                .any(|tag| tag.is_block() || tag.contains_block())
    }

    /// Whether a reader sees anything of it.
    pub(super) fn shows(&self) -> bool {
        if self.is_hidden() {
            return false;
        }
        if self.is_drawn()
            || self.is_file()
            || self.get(SOURCE).is_some()
            || matches!(self.name.as_str(), "input" | "i")
        {
            return true;
        }
        self.children.iter().any(|child| match child {
            Child::Tag(tag) => tag.shows(),
            Child::Text(_, text) => !text.chars().all(collapses),
        })
    }

    /// Whether it shows a file.
    pub(super) fn is_file(&self) -> bool {
        matches!(
            self.name.as_str(),
            "img" | "video" | "audio" | "iframe" | "embed" | "object" | "image"
        ) || self.has_class("ade-file-icon-fallback")
    }

    /// The table of contents that the page made. Its id can be chosen, and its
    /// title has the same one with `title` after it.
    pub(super) fn is_contents(&self) -> bool {
        let Some(id) = self.get("id").filter(|id| !id.is_empty()) else {
            return false;
        };
        let title = format!("{id}title");
        self.tags().any(|tag| tag.get("id") == Some(&title))
            && self.tags().any(|tag| {
                tag.name == "ul" && tag.classes().any(|class| class.starts_with("sectlevel"))
            })
    }

    pub(super) fn is_page_break(&self) -> bool {
        self.get("style")
            .is_some_and(|style| style.contains("page-break-after"))
            && self.children.is_empty()
    }

    pub(super) fn heading_level(&self) -> Option<u32> {
        let level = self.name.strip_prefix('h')?.parse().ok()?;
        (1..=6).contains(&level).then_some(level)
    }

    /// Whether it leads to the heading that it stands in, or from a note back
    /// to where that is used.
    pub(super) fn leads_home(&self) -> bool {
        self.get("href").is_some_and(|address| {
            address.starts_with("#_footnoteref_")
                || self.has_class("anchor")
                || self.has_class("link") && address.starts_with('#')
        })
    }

    /// The text of it and all in it.
    pub(super) fn full_text(&self) -> String {
        let mut text = String::new();
        for child in &self.children {
            match child {
                Child::Text(_, part) => text.push_str(part),
                Child::Tag(tag) => text.push_str(&tag.full_text()),
            }
        }
        text
    }

    /// Its tag as a part of how a block looks: without ids, notes for the
    /// editor, and addresses that are compared elsewhere.
    pub(super) fn look(&self) -> String {
        self.look_of(false)
    }

    /// Its tag as [`look`](Self::look) gives it. `leads` says that it is a
    /// reference to a place on the page, which is compared by itself.
    pub(super) fn look_of(&self, leads: bool) -> String {
        let mut look = format!("<{}", self.name);
        for (name, value) in &self.attributes {
            let left_out = match name.as_str() {
                "id" | "src" | "srcset" | "poster" | "data" => true,
                "href" => leads || self.leads_home(),
                _ => name.starts_with("data-") && !notes::LOOKS.contains(&name.as_str()),
            };
            if !left_out {
                look.push(' ');
                look.push_str(name);
                look.push_str("=\"");
                value.chars().for_each(|c| push_escaped(&mut look, c));
                look.push('"');
            }
        }
        look.push('>');
        look
    }
}

/// Writes a character as the matcher expects it between tags.
pub(super) fn push_escaped(look: &mut String, c: char) {
    match c {
        '&' => look.push_str("&amp;"),
        '<' => look.push_str("&lt;"),
        '>' => look.push_str("&gt;"),
        '\u{a0}' => look.push_str("&nbsp;"),
        c => look.push(c),
    }
}

/// Whether a page shows several of these as one space.
pub(super) fn collapses(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\u{c}')
}

/// The level of the section that begins with an element. A part of a book, at
/// level 0, begins with its heading and has no element around it.
pub(super) fn section_level(tag: &Tag) -> Option<u32> {
    let of = |class: &str| class.strip_prefix("sect")?.parse().ok();
    let level = tag.classes().find_map(of)?;
    match tag.name.as_str() {
        "div" if level > 0 => Some(level),
        "h1" if level == 0 => Some(level),
        _ => None,
    }
}

/// The cells of the first table in an element.
pub(super) fn cells(tag: &Tag) -> Vec<&Tag> {
    let mut cells = Vec::new();
    for inner in tag.tags() {
        match inner.name.as_str() {
            "td" | "th" => cells.push(inner),
            "table" | "tbody" | "tr" => cells.extend(self::cells(inner)),
            _ => {}
        }
    }
    cells
}

/// Whether an element has nothing in it but one other.
pub(super) fn only_child(tag: &Tag) -> bool {
    tag.tags().count() == 1
        && tag.children.iter().all(|child| match child {
            Child::Tag(_) => true,
            Child::Text(_, text) => text.chars().all(collapses),
        })
}

pub(super) fn next_tag<'a>(parent: &'a Tag, tag: &Tag) -> Option<&'a Tag> {
    parent
        .tags()
        .skip_while(|known| known.place != tag.place)
        .nth(1)
}

pub(super) fn previous_tag<'a>(parent: &'a Tag, tag: &Tag) -> Option<&'a Tag> {
    parent
        .tags()
        .take_while(|known| known.place != tag.place)
        .last()
}

/// The markup of something drawn.
pub(super) fn full_look(tag: &Tag) -> String {
    let mut look = tag.look();
    for child in &tag.children {
        match child {
            Child::Tag(tag) => look.push_str(&full_look(tag)),
            Child::Text(_, text) => text.chars().for_each(|c| push_escaped(&mut look, c)),
        }
    }
    look.push_str(&format!("</{}>", tag.name));
    look
}
