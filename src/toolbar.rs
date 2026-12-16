//! The toolbar commands a host page wants. Visual groups are styled in workspace.css.
//!
//! The page names buttons by stable ids — or whole groups of them — in the
//! `toolbar` option of `mount`: `show` keeps only those, `hide` takes those
//! away. Everything here is plain data, so it is tested without a browser.

/// One thing on the toolbar a page can show or hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The "AsciiDoc" label.
    Brand,
    /// The Rich text / Source switch.
    Mode,
    Bold,
    Italic,
    Link,
    /// Inline monospace.
    Code,
    TextStyles,
    BulletList,
    NumberedList,
    Admonition,
    /// Back to an ordinary paragraph.
    Body,
    Quote,
    CodeBlock,
    /// Heading styles and section navigation.
    Headings,
    Undo,
    Redo,
    Table,
    Rule,
    PageBreak,
    Image,
    InsertBlock,
    InlineElement,
    NewDocument,
    DocumentSettings,
    DocumentAttributes,
    FindReplace,
    /// Open a file from disk.
    Open,
    /// Download the document as `.adoc`.
    SaveAdoc,
    /// Download the rendering as `.html`.
    ExportHtml,
    PdfPreview,
}

/// Groups supported by the host configuration, independent of visual order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// The label and the mode switch.
    Lead,
    Format,
    Lists,
    Blocks,
    History,
    Insert,
    File,
}

impl Group {
    const ALL: [Group; 7] = [
        Group::Lead,
        Group::Format,
        Group::Lists,
        Group::Blocks,
        Group::History,
        Group::Insert,
        Group::File,
    ];

    /// What a page calls the group, if it can name it as a whole.
    fn id(self) -> Option<&'static str> {
        match self {
            Group::Lead => None,
            Group::Format => Some("format"),
            Group::Lists => Some("lists"),
            Group::Blocks => Some("blocks"),
            Group::History => Some("history"),
            Group::Insert => Some("insert"),
            Group::File => Some("file"),
        }
    }

    fn items(self) -> &'static [Item] {
        match self {
            Group::Lead => &[Item::Brand, Item::Mode],
            Group::Format => &[
                Item::Bold,
                Item::Italic,
                Item::Link,
                Item::Code,
                Item::TextStyles,
            ],
            Group::Lists => &[Item::BulletList, Item::Admonition, Item::NumberedList],
            Group::Blocks => &[Item::Body, Item::Quote, Item::CodeBlock, Item::Headings],
            Group::History => &[Item::Undo, Item::Redo],
            Group::Insert => &[
                Item::Table,
                Item::Rule,
                Item::PageBreak,
                Item::Image,
                Item::InsertBlock,
                Item::InlineElement,
            ],
            Group::File => &[
                Item::NewDocument,
                Item::DocumentSettings,
                Item::DocumentAttributes,
                Item::FindReplace,
                Item::Open,
                Item::SaveAdoc,
                Item::ExportHtml,
                Item::PdfPreview,
            ],
        }
    }

    /// Only there in rich text mode: they act on the block being edited.
    fn rich_only(self) -> bool {
        matches!(self, Group::Format | Group::Lists | Group::Blocks)
    }
}

impl Item {
    const ALL: [Item; 30] = [
        Item::Brand,
        Item::Mode,
        Item::Bold,
        Item::Italic,
        Item::Link,
        Item::Code,
        Item::TextStyles,
        Item::BulletList,
        Item::NumberedList,
        Item::Admonition,
        Item::Body,
        Item::Quote,
        Item::CodeBlock,
        Item::Headings,
        Item::Undo,
        Item::Redo,
        Item::Table,
        Item::Rule,
        Item::PageBreak,
        Item::Image,
        Item::InsertBlock,
        Item::InlineElement,
        Item::NewDocument,
        Item::DocumentSettings,
        Item::DocumentAttributes,
        Item::FindReplace,
        Item::Open,
        Item::SaveAdoc,
        Item::ExportHtml,
        Item::PdfPreview,
    ];

    /// The id a page names the item by. These are part of the API: never
    /// rename one.
    pub fn id(self) -> &'static str {
        match self {
            Item::Brand => "brand",
            Item::Mode => "mode",
            Item::Bold => "bold",
            Item::Italic => "italic",
            Item::Link => "link",
            Item::Code => "code",
            Item::TextStyles => "textStyles",
            Item::BulletList => "bulletList",
            Item::NumberedList => "numberedList",
            Item::Admonition => "admonition",
            Item::Body => "body",
            Item::Quote => "quote",
            Item::CodeBlock => "codeBlock",
            Item::Headings => "headings",
            Item::Undo => "undo",
            Item::Redo => "redo",
            Item::Table => "table",
            Item::Rule => "rule",
            Item::PageBreak => "pageBreak",
            Item::Image => "image",
            Item::InsertBlock => "insertBlock",
            Item::InlineElement => "inlineElement",
            Item::NewDocument => "newDocument",
            Item::DocumentSettings => "documentSettings",
            Item::DocumentAttributes => "documentAttributes",
            Item::FindReplace => "findReplace",
            Item::Open => "open",
            Item::SaveAdoc => "saveAdoc",
            Item::ExportHtml => "exportHtml",
            Item::PdfPreview => "pdfPreview",
        }
    }

    fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// The items a name stands for: one item, or every item of a group.
fn expand(name: &str) -> Result<u32, String> {
    if let Some(item) = Item::ALL.iter().find(|item| item.id() == name) {
        return Ok(item.bit());
    }

    Group::ALL
        .iter()
        .find(|group| group.id() == Some(name))
        .map(|group| group.items().iter().fold(0, |bits, item| bits | item.bit()))
        .ok_or_else(|| {
            let known: Vec<&str> = Group::ALL
                .iter()
                .filter_map(|group| group.id())
                .chain(Item::ALL.iter().map(|item| item.id()))
                .collect();
            format!(
                "toolbar: unknown item \"{name}\"; known: {}",
                known.join(", ")
            )
        })
}

/// The buttons a page asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Toolbar {
    shown: u32,
}

impl Default for Toolbar {
    /// Every button.
    fn default() -> Self {
        Toolbar {
            shown: Item::ALL.iter().fold(0, |bits, item| bits | item.bit()),
        }
    }
}

impl Toolbar {
    /// `show`, when given, keeps only the items it names; `hide` then takes
    /// away the items it names. Either may name groups. A name that is
    /// neither is refused rather than ignored: a typo would otherwise
    /// quietly leave a button on the page.
    pub fn new<S: AsRef<str>>(show: Option<&[S]>, hide: &[S]) -> Result<Toolbar, String> {
        let mut shown = match show {
            Some(names) => names.iter().try_fold(0, |bits, name| {
                Ok::<_, String>(bits | expand(name.as_ref())?)
            })?,
            None => Toolbar::default().shown,
        };
        for name in hide {
            shown &= !expand(name.as_ref())?;
        }
        Ok(Toolbar { shown })
    }

    pub fn shows(self, item: Item) -> bool {
        self.shown & item.bit() != 0
    }

    pub fn without(self, item: Item) -> Self {
        Self {
            shown: self.shown & !item.bit(),
        }
    }

    /// Whether anything of `group` is on the bar, in rich text mode or not.
    pub fn shows_group(self, group: Group, rich: bool) -> bool {
        (rich || !group.rich_only()) && group.items().iter().any(|item| self.shows(*item))
    }

    /// Whether the bar has anything on it at all; with nothing, it is left
    /// out rather than drawn as an empty strip.
    pub fn is_empty(self, rich: bool) -> bool {
        !Group::ALL
            .iter()
            .any(|group| self.shows_group(*group, rich))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toolbar(show: Option<&[&str]>, hide: &[&str]) -> Toolbar {
        Toolbar::new(show, hide).unwrap()
    }

    #[test]
    fn everything_shows_by_default() {
        let bar = Toolbar::default();
        assert!(Item::ALL.iter().all(|item| bar.shows(*item)));
        assert_eq!(toolbar(None, &[]), bar);
    }

    #[test]
    fn every_item_has_its_own_bit_and_id() {
        for (index, item) in Item::ALL.iter().enumerate() {
            assert_eq!(*item as usize, index, "{item:?} out of order");
            assert_eq!(expand(item.id()), Ok(item.bit()));
        }
        assert!(Item::ALL.len() < 32);
    }

    #[test]
    fn every_item_is_in_exactly_one_group() {
        for item in Item::ALL {
            let groups = Group::ALL
                .iter()
                .filter(|group| group.items().contains(&item))
                .count();
            assert_eq!(groups, 1, "{item:?}");
        }
    }

    #[test]
    fn hide_takes_items_away() {
        let bar = toolbar(None, &["open", "saveAdoc", "exportHtml", "brand"]);
        assert!(!bar.shows(Item::Open));
        assert!(!bar.shows(Item::SaveAdoc));
        assert!(!bar.shows(Item::ExportHtml));
        assert!(!bar.shows(Item::Brand));
        assert!(bar.shows(Item::Bold));
        assert!(bar.shows(Item::Mode));
    }

    #[test]
    fn a_group_stands_for_its_items() {
        assert_eq!(
            toolbar(None, &["file"]),
            toolbar(
                None,
                &[
                    "newDocument",
                    "documentSettings",
                    "documentAttributes",
                    "findReplace",
                    "open",
                    "saveAdoc",
                    "exportHtml",
                    "pdfPreview",
                ]
            )
        );

        let bar = toolbar(Some(&["format", "undo"]), &[]);
        assert!(bar.shows(Item::Bold) && bar.shows(Item::Link) && bar.shows(Item::Code));
        assert!(bar.shows(Item::Undo));
        assert!(!bar.shows(Item::Redo));
        assert!(!bar.shows(Item::Mode));
    }

    #[test]
    fn hide_applies_after_show() {
        let bar = toolbar(Some(&["format"]), &["link"]);
        assert!(bar.shows(Item::Bold));
        assert!(!bar.shows(Item::Link));
    }

    #[test]
    fn unknown_names_are_refused() {
        let error = Toolbar::new(None, &["bolt"]).unwrap_err();
        assert!(error.contains("\"bolt\""), "{error}");
        assert!(error.contains("saveAdoc"), "lists the known ids: {error}");
        assert!(
            Toolbar::new(Some(&["Bold"]), &[]).is_err(),
            "ids are case-sensitive"
        );
    }

    #[test]
    fn visibility_follows_the_remaining_commands_in_a_group() {
        let bar = toolbar(None, &["lists", "body", "codeBlock", "quote"]);
        assert!(!bar.shows_group(Group::Lists, true));
        assert!(bar.shows_group(Group::Blocks, true));
        assert!(!bar.without(Item::Headings).shows_group(Group::Blocks, true));
    }

    #[test]
    fn source_mode_drops_the_rich_text_groups() {
        let all = Toolbar::default();
        for group in [Group::Format, Group::Lists, Group::Blocks] {
            assert!(all.shows_group(group, true));
            assert!(!all.shows_group(group, false));
        }
        assert!(all.shows_group(Group::History, false));
        assert!(all.shows_group(Group::File, false));
    }

    #[test]
    fn an_empty_bar_is_known_to_be_empty() {
        assert!(toolbar(Some(&[]), &[]).is_empty(true));
        assert!(!Toolbar::default().is_empty(false));

        let rich_only = toolbar(Some(&["format"]), &[]);
        assert!(!rich_only.is_empty(true));
        assert!(rich_only.is_empty(false));
    }
}
