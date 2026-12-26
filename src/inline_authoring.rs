//! Semantic inline content created by the visual editor.

use asciidoc_parser::{
    HasSpan,
    blocks::{Block, FindBlocks},
    inlines::{InlineNode, RawForm, RawOrigin},
};

use crate::source;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InlineKind {
    CrossReference,
    Anchor,
    Footnote,
    FootnoteReference,
    Keyboard,
    Button,
    Menu,
    VisibleIndexTerm,
    IndexTerm,
    Image,
    Icon,
    Equation,
    AttributeReference,
    Citation,
    LiteralText,
    Symbol,
    SequenceCounter,
    AdvanceSequence,
}

pub(crate) const SYMBOLS: &[(&str, &str, &str)] = &[
    ("nbsp", "Nonbreaking space", "\u{a0}"),
    ("zwsp", "Zero-width space", "\u{200b}"),
    ("wj", "Word joiner", "\u{2060}"),
    ("sp", "Space", " "),
    ("deg", "Degree sign (°)", "°"),
    ("lsquo", "Opening single quote (‘)", "‘"),
    ("rsquo", "Closing single quote (’)", "’"),
    ("ldquo", "Opening double quote (“)", "“"),
    ("rdquo", "Closing double quote (”)", "”"),
    ("apos", "Apostrophe (')", "'"),
    ("quot", "Straight double quote (\")", "\""),
    ("plus", "Plus (+)", "+"),
    ("brvbar", "Broken bar (¦)", "¦"),
    ("vbar", "Vertical bar (|)", "|"),
    ("amp", "Ampersand (&)", "&"),
    ("lt", "Less than (<)", "<"),
    ("gt", "Greater than (>)", ">"),
    ("startsb", "Opening square bracket ([)", "["),
    ("endsb", "Closing square bracket (])", "]"),
    ("caret", "Caret (^)", "^"),
    ("asterisk", "Asterisk (*)", "*"),
    ("tilde", "Tilde (~)", "~"),
    ("backslash", "Backslash (\\)", "\\"),
    ("backtick", "Backtick (`)", "`"),
    ("two-colons", "Double colon (::)", "::"),
    ("two-semicolons", "Double semicolon (;;)", ";;"),
    ("cxx", "C++", "C++"),
    ("pp", "Double plus (++)", "++"),
];

pub(crate) fn symbol(id: &str) -> Option<&'static str> {
    SYMBOLS
        .iter()
        .find(|&(key, _, _)| *key == id)
        .map(|&(_, _, character)| character)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InlineFields {
    pub kind: InlineKind,
    pub primary: String,
    pub secondary: String,
    pub tertiary: String,
}

impl InlineFields {
    fn new(kind: InlineKind, primary: &str, secondary: &str, tertiary: &str) -> Self {
        Self {
            kind,
            primary: primary.to_owned(),
            secondary: secondary.to_owned(),
            tertiary: tertiary.to_owned(),
        }
    }

    fn build(&self) -> Result<InlineMarkup, &'static str> {
        self.kind
            .build(&self.primary, &self.secondary, &self.tertiary)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InlineMarkup {
    pub source: String,
    pub display: String,
}

// Bare `Before` and `After` would not say what the markup is placed against.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InlinePlacement {
    ReplaceSelection,
    BeforeSelection,
    AfterSelection,
}

/// Asciidoctor PDF removes spaces immediately before a hidden index marker.
/// Leave a visible word separator after the marker when inserting it there.
pub(crate) fn concealed_index_offset(text: &str, caret_utf16: u32) -> Option<u32> {
    let mut offset = 0;
    let mut spaces_start = None;
    for character in text.chars() {
        if offset == caret_utf16 {
            return if character.is_whitespace() {
                None
            } else {
                spaces_start
            };
        }
        if character == ' ' {
            spaces_start.get_or_insert(offset);
        } else {
            spaces_start = None;
        }
        offset += character.len_utf16() as u32;
    }
    None
}

impl InlineKind {
    pub const ALL: [Self; 18] = [
        Self::CrossReference,
        Self::Anchor,
        Self::Footnote,
        Self::FootnoteReference,
        Self::Keyboard,
        Self::Button,
        Self::Menu,
        Self::VisibleIndexTerm,
        Self::IndexTerm,
        Self::Image,
        Self::Icon,
        Self::Equation,
        Self::AttributeReference,
        Self::Citation,
        Self::LiteralText,
        Self::Symbol,
        Self::SequenceCounter,
        Self::AdvanceSequence,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CrossReference => "Cross-reference",
            Self::Anchor => "Anchor",
            Self::Footnote => "Footnote",
            Self::FootnoteReference => "Reference to a footnote",
            Self::Keyboard => "Keyboard shortcut",
            Self::Button => "Button name",
            Self::Menu => "Menu path",
            Self::VisibleIndexTerm => "Visible index term",
            Self::IndexTerm => "Concealed index entry",
            Self::Image => "Inline image",
            Self::Icon => "Icon",
            Self::Equation => "Equation",
            Self::AttributeReference => "Document attribute reference",
            Self::Citation => "Citation",
            Self::LiteralText => "Literal text",
            Self::Symbol => "Special character",
            Self::SequenceCounter => "Sequence counter",
            Self::AdvanceSequence => "Advance sequence without displaying a value",
        }
    }

    pub fn primary_label(self) -> &'static str {
        match self {
            Self::CrossReference => "Section ID or document address",
            Self::Anchor => "Anchor ID",
            Self::Footnote => "Footnote text",
            Self::FootnoteReference => "Existing footnote ID",
            Self::Keyboard => "Keys (for example Ctrl+S)",
            Self::Button => "Button label",
            Self::Menu => "Menu name",
            Self::VisibleIndexTerm | Self::IndexTerm => "Index term",
            Self::Image => "Image path or URL",
            Self::Icon => "Icon name",
            Self::Equation => "Equation",
            Self::AttributeReference => "Attribute name",
            Self::Citation => "Citation target",
            Self::LiteralText => "Literal text",
            Self::Symbol => "Character",
            Self::SequenceCounter | Self::AdvanceSequence => "Sequence name",
        }
    }

    pub fn secondary_label(self) -> Option<&'static str> {
        match self {
            Self::CrossReference => Some("Link text (optional)"),
            Self::Anchor => Some("Reference text (optional)"),
            Self::Footnote => Some("Footnote ID for reuse (optional)"),
            Self::Menu => Some("Items separated by > (optional)"),
            Self::IndexTerm => Some("Subentry (optional)"),
            Self::Image => Some("Description (optional)"),
            Self::Icon => Some("Size (optional, for example 2x)"),
            Self::Equation => Some("Notation (AsciiMath or LaTeX)"),
            Self::SequenceCounter | Self::AdvanceSequence => Some("Starting value (optional)"),
            _ => None,
        }
    }

    pub fn tertiary_label(self) -> Option<&'static str> {
        match self {
            Self::IndexTerm => Some("Nested subentry (optional)"),
            Self::Image => Some("Width in pixels (optional)"),
            _ => None,
        }
    }

    /// Settings the owning document must enable for these standard elements.
    pub fn document_attribute(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Keyboard | Self::Button | Self::Menu => Some(("experimental", "")),
            Self::Equation => Some(("stem", "")),
            Self::Icon => Some(("icons", "font")),
            _ => None,
        }
    }

    /// Invisible markers and annotations attach to the chosen text. The text
    /// itself remains in the document when the writer adds one.
    pub fn placement(self) -> InlinePlacement {
        match self {
            Self::Anchor | Self::IndexTerm | Self::AdvanceSequence => {
                InlinePlacement::BeforeSelection
            }
            Self::Footnote | Self::FootnoteReference => InlinePlacement::AfterSelection,
            _ => InlinePlacement::ReplaceSelection,
        }
    }

    pub fn build(
        self,
        primary: &str,
        secondary: &str,
        tertiary: &str,
    ) -> Result<InlineMarkup, &'static str> {
        let primary = if self == Self::LiteralText {
            primary
        } else {
            primary.trim()
        };
        let secondary = secondary.trim();
        let tertiary = tertiary.trim();
        if primary.is_empty() {
            return Err("Fill in the first field.");
        }
        if [primary, secondary, tertiary]
            .into_iter()
            .any(|value| value.chars().any(char::is_control))
        {
            return Err("Each inline field must fit on one line.");
        }
        let source = match self {
            Self::LiteralText => return build_literal_passthrough(primary, secondary, None),
            Self::Symbol => {
                symbol(primary).ok_or("Choose a special character.")?;
                format!("{{{primary}}}")
            }
            Self::CrossReference => {
                let target = validate_target(primary)?;
                format!("xref:{target}[{}]", literal_text(secondary))
            }
            Self::Citation => {
                if !valid_id(primary) {
                    return Err("Choose an existing bibliography entry.");
                }
                format!("<<{primary}>>")
            }
            Self::Anchor => {
                if !valid_id(primary) {
                    return Err(
                        "Use letters, numbers, hyphens, underscores, dots, or colons in the anchor ID.",
                    );
                }
                if secondary.is_empty() {
                    format!("[[{primary}]]")
                } else {
                    format!("[[{primary},{}]]", literal_text(secondary))
                }
            }
            Self::Footnote => {
                if !secondary.is_empty() && !valid_id(secondary) {
                    return Err(
                        "Use letters, numbers, hyphens, underscores, dots, or colons in the footnote ID.",
                    );
                }
                format!("footnote:{secondary}[{}]", literal_text(primary))
            }
            Self::FootnoteReference => {
                if !valid_id(primary) {
                    return Err("Enter the ID of an existing named footnote.");
                }
                format!("footnote:{primary}[]")
            }
            Self::Keyboard => {
                let keys = macro_brackets(primary);
                format!("kbd:[{keys}]")
            }
            Self::Button => format!("btn:[{}]", literal_text(primary)),
            Self::Menu => {
                if !primary.starts_with(|first: char| {
                    first.is_alphanumeric() || matches!(first, '_' | '&')
                }) {
                    return Err(
                        "Start the menu name with a letter, number, underscore, or ampersand.",
                    );
                }
                if secondary.is_empty() {
                    format!("menu:{}[]", literal_text(primary))
                } else {
                    let items: Vec<_> = secondary.split('>').map(str::trim).collect();
                    if items.iter().any(|item| item.is_empty()) {
                        return Err("Enter each menu item in order, separated by >.");
                    }
                    let items: Vec<_> = items.into_iter().map(literal_text).collect();
                    format!("menu:{}[{}]", literal_text(primary), items.join(" > "))
                }
            }
            Self::VisibleIndexTerm => format!("indexterm2:[{}]", literal_text(primary)),
            Self::IndexTerm => {
                if secondary.is_empty() && !tertiary.is_empty() {
                    return Err("Enter a subentry for the nested subentry.");
                }
                let terms: Vec<_> = [primary, secondary, tertiary]
                    .into_iter()
                    .filter(|value| !value.is_empty())
                    .map(|value| {
                        let term = literal_text(value);
                        if term.contains(',') {
                            format!("\"{term}\"")
                        } else {
                            term
                        }
                    })
                    .collect();
                format!("indexterm:[{}]", terms.join(", "))
            }
            Self::Image => {
                let target = validate_image_target(primary)?;
                let layout = source::ImageLayout {
                    width: tertiary.into(),
                    ..Default::default()
                };
                let block = source::image_with_layout(&target, secondary, &layout)
                    .map_err(|_| "Enter a valid image path and a positive whole number of pixels for its width.")?;
                inline_image(&block)?
            }
            Self::Icon => {
                if !primary
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                {
                    return Err("Use a named icon such as check or exclamation-circle.");
                }
                if !secondary.is_empty()
                    && !matches!(secondary, "lg" | "1x" | "2x" | "3x" | "4x" | "5x")
                {
                    return Err("Use lg or a size between 1x and 5x for the icon.");
                }
                format!("icon:{primary}[{secondary}]")
            }
            Self::Equation => {
                let macro_name = match secondary.to_ascii_lowercase().as_str() {
                    "" => "stem",
                    "asciimath" => "asciimath",
                    "latex" | "latexmath" => "latexmath",
                    _ => return Err("Choose AsciiMath or LaTeX notation."),
                };
                format!("{macro_name}:[{}]", macro_brackets(primary))
            }
            Self::AttributeReference => {
                if !primary.bytes().enumerate().all(|(index, byte)| {
                    byte.is_ascii_alphanumeric() || byte == b'_' || (index > 0 && byte == b'-')
                }) {
                    return Err(
                        "Use letters, numbers, hyphens, or underscores in the attribute name.",
                    );
                }
                format!("{{{primary}}}")
            }
            Self::SequenceCounter | Self::AdvanceSequence => {
                if primary.starts_with('-')
                    || !primary.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || matches!(byte, b'-' | b'_')
                    })
                {
                    return Err(
                        "Use lowercase letters, numbers, underscores, or hyphens in the sequence name.",
                    );
                }
                let directive = if self == Self::AdvanceSequence {
                    "counter2"
                } else {
                    "counter"
                };
                if secondary.is_empty() {
                    format!("{{{directive}:{primary}}}")
                } else if secondary.parse::<i64>().is_ok()
                    || matches!(secondary.as_bytes(), [letter] if letter.is_ascii_alphabetic())
                {
                    format!("{{{directive}:{primary}:{secondary}}}")
                } else {
                    return Err("Enter a whole number or an English letter as the starting value.");
                }
            }
        };
        Ok(InlineMarkup {
            source,
            display: self.display(primary, secondary),
        })
    }

    fn display(self, primary: &str, secondary: &str) -> String {
        match self {
            Self::Symbol => symbol(primary).unwrap_or_default().into(),
            Self::Anchor | Self::IndexTerm | Self::AdvanceSequence => String::new(),
            Self::CrossReference if !secondary.is_empty() => secondary.into(),
            Self::Image if !secondary.is_empty() => secondary.into(),
            Self::Menu if !secondary.is_empty() => {
                format!("{primary} › {}", secondary.replace('>', "›"))
            }
            Self::Footnote | Self::FootnoteReference => "Footnote".into(),
            Self::SequenceCounter => "Counter".into(),
            _ => primary.into(),
        }
    }
}

/// Returns existing local reference targets for a visual picker.
pub fn reference_choices(kind: InlineKind, source: &str) -> Vec<(String, String)> {
    if kind == InlineKind::Citation {
        return crate::bibliography_edit::citation_targets(source)
            .into_iter()
            .map(|entry| {
                let label = if entry.label == entry.id {
                    entry.label
                } else {
                    format!("{} · {}", entry.label, entry.id)
                };
                (entry.id, label)
            })
            .collect();
    }
    if !matches!(
        kind,
        InlineKind::CrossReference | InlineKind::FootnoteReference
    ) {
        return Vec::new();
    }
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    if kind == InlineKind::FootnoteReference {
        document
            .catalog()
            .footnotes()
            .iter()
            .filter_map(|note| {
                let id = note.id.as_ref()?;
                Some((id.clone(), format!("{} · {id}", note.index)))
            })
            .collect()
    } else {
        document
            .catalog()
            .entries()
            .map(|(id, entry)| {
                let label = entry
                    .reftext
                    .as_deref()
                    .filter(|label| !label.is_empty())
                    .map_or_else(|| id.to_owned(), |label| format!("{label} · {id}"));
                (id.to_owned(), label)
            })
            .collect()
    }
}

/// Checks identifiers the writer creates or reuses in the current document.
pub fn validate_identifiers(
    source: &str,
    old: Option<&str>,
    fields: &InlineFields,
) -> Result<(), &'static str> {
    if fields.kind == InlineKind::Citation {
        return crate::bibliography_edit::citation_markup(source, fields.primary.trim())
            .map(|_| ())
            .map_err(|_| "Choose an existing bibliography entry.");
    }
    let previous = old.and_then(parse);
    let same_primary = previous
        .as_ref()
        .is_some_and(|earlier| earlier.kind == fields.kind && earlier.primary == fields.primary);
    let same_secondary = previous.as_ref().is_some_and(|earlier| {
        earlier.kind == fields.kind && earlier.secondary == fields.secondary
    });
    let id = match fields.kind {
        InlineKind::Anchor | InlineKind::FootnoteReference if !same_primary => {
            fields.primary.trim()
        }
        InlineKind::Footnote if !same_secondary && !fields.secondary.trim().is_empty() => {
            fields.secondary.trim()
        }
        _ => return Ok(()),
    };
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    match fields.kind {
        InlineKind::Anchor if document.catalog().contains_id(id) => {
            Err("Choose an anchor ID that is unique in this document.")
        }
        InlineKind::Footnote | InlineKind::FootnoteReference => {
            let exists = document
                .catalog()
                .footnotes()
                .iter()
                .any(|note| note.id.as_deref() == Some(id));
            if fields.kind == InlineKind::Footnote && exists {
                Err("Choose a unique footnote ID, or insert a reference to the existing footnote.")
            } else if fields.kind == InlineKind::FootnoteReference && !exists {
                Err("Choose the ID of an existing named footnote.")
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

/// Rename the source-backed anchor and its local links as one change. Verify
/// the rendered ID, since the spelling may also appear in a comment or listing.
pub(crate) fn rename_inline_anchor(
    source: &str,
    original: &str,
    replacement: &InlineMarkup,
) -> Option<Result<(String, usize), String>> {
    let old = parse(original)?;
    let new = parse(&replacement.source)?;
    if old.kind != InlineKind::Anchor
        || new.kind != InlineKind::Anchor
        || old.primary == new.primary
    {
        return None;
    }
    Some((|| {
        use crate::section_edit::{broken_target, redirect_local_references, rendered_ids};
        let invalid = "The original anchor could not be located uniquely in this document.";
        let options = crate::render::preview_options();
        let before = asciidoc_html5::load_with(source, &options);
        let original_html = asciidoc_html5::convert_document_with(&before, &options);
        if !before.catalog().contains_id(&old.primary)
            || rendered_ids(&original_html)
                .filter(|id| *id == old.primary)
                .count()
                != 1
            || rendered_ids(&original_html).any(|id| id == new.primary)
        {
            return Err(invalid.into());
        }
        let (candidate, document, line) = replace_unique_anchor(
            source,
            original,
            &old.primary,
            &replacement.source,
            Some(&new.primary),
            &before,
            &options,
        )
        .ok_or(invalid)?;
        let edited = redirect_local_references(
            &document,
            &candidate,
            &(0..0),
            std::slice::from_ref(&old.primary),
            &new.primary,
        )?;
        let after = asciidoc_html5::load_with(&edited, &options);
        let edited_html = asciidoc_html5::convert_document_with(&after, &options);
        if let Some(id) = broken_target(&before, &after, &original_html, &edited_html) {
            return Err(format!(
                "A link to “{id}” could not be updated. The anchor was preserved."
            ));
        }
        Ok((edited, line))
    })())
}

fn replace_unique_anchor(
    source: &str,
    original: &str,
    old: &str,
    replacement: &str,
    new: Option<&str>,
    before: &asciidoc_parser::Document<'_>,
    options: &asciidoc_html5::Options,
) -> Option<(String, asciidoc_parser::Document<'static>, usize)> {
    use crate::section_edit::rendered_ids;
    let mut matches = source
        .match_indices(original)
        .filter_map(|(start, authored)| {
            let mut candidate = source.to_owned();
            candidate.replace_range(start..start + authored.len(), replacement);
            let after = asciidoc_html5::load_with(&candidate, options);
            if after.catalog().contains_id(old)
                || new.is_some_and(|id| !after.catalog().contains_id(id))
                || !after
                    .catalog()
                    .ids()
                    .filter(|id| Some(*id) != new)
                    .eq(before.catalog().ids().filter(|id| *id != old))
            {
                return None;
            }
            let html = asciidoc_html5::convert_document_with(&after, options);
            let valid = !rendered_ids(&html).any(|id| id == old)
                && new.is_none_or(|new| rendered_ids(&html).filter(|id| *id == new).count() == 1);
            let line = source.as_bytes()[..start]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count()
                + 1;
            valid.then_some((candidate, after, line))
        });
    matches.next().filter(|_| matches.next().is_none())
}

pub(crate) struct AnchorDeletion {
    pub(crate) source: String,
    pub(crate) line: usize,
    pub(crate) label: String,
    pub(crate) incoming: bool,
    pub(crate) targets: Vec<String>,
}

pub(crate) fn delete_inline_anchor(
    source: &str,
    original: &str,
    target: Option<&str>,
) -> Result<AnchorDeletion, String> {
    use crate::section_edit::{broken_target, redirect_local_references, rendered_ids};
    const UNMAPPED: &str = "This anchor could not be separated from surrounding content.";
    let old = parse(original)
        .filter(|fields| fields.kind == InlineKind::Anchor)
        .ok_or(UNMAPPED)?;
    let options = crate::render::preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(source, &options);
    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    if !before.catalog().contains_id(&old.primary)
        || rendered_ids(&original_html)
            .filter(|id| *id == old.primary)
            .count()
            != 1
    {
        return Err(UNMAPPED.into());
    }
    let remaining_targets = || {
        before
            .catalog()
            .ids()
            .filter(|id| {
                *id != old.primary
                    && rendered_ids(&original_html)
                        .filter(|rendered| rendered == id)
                        .count()
                        == 1
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let redirected = if let Some(target) = target {
        if !remaining_targets().iter().any(|id| id == target) {
            return Err(
                "Choose an existing link destination that will remain in the document.".into(),
            );
        }
        Some(redirect_local_references(
            &before,
            source,
            &(0..0),
            std::slice::from_ref(&old.primary),
            target,
        )?)
    } else {
        None
    };
    let redirected_document = redirected
        .as_ref()
        .map(|text| asciidoc_html5::load_with(text, &options));
    let redirected_html = redirected_document
        .as_ref()
        .map(|document| asciidoc_html5::convert_document_with(document, &options));
    let document = redirected_document.as_ref().unwrap_or(&before);
    let html = redirected_html.as_deref().unwrap_or(&original_html);
    let (source, after, line) = replace_unique_anchor(
        redirected.as_deref().unwrap_or(source),
        original,
        &old.primary,
        "",
        None,
        document,
        &options,
    )
    .ok_or(UNMAPPED)?;
    let after_html = asciidoc_html5::convert_document_with(&after, &options);
    let incoming = broken_target(document, &after, html, &after_html).is_some();
    if incoming && target.is_some() {
        return Err("A link could not be moved. The anchor was preserved.".into());
    }
    let element = format!(r#"<a id="{}"></a>"#, old.primary);
    if !incoming && html.replacen(&element, "", 1) != after_html {
        return Err(UNMAPPED.into());
    }
    let targets = if incoming {
        remaining_targets()
    } else {
        Vec::new()
    };
    Ok(AnchorDeletion {
        source,
        line,
        label: old.primary,
        incoming,
        targets,
    })
}

pub(crate) fn rename_named_footnote(
    source: &str,
    original: &str,
    replacement: &InlineMarkup,
) -> Option<Result<(String, usize), String>> {
    let old = parse(original)?;
    let new = parse(&replacement.source)?;
    if old.kind != InlineKind::Footnote
        || new.kind != InlineKind::Footnote
        || old.secondary.is_empty()
        || old.secondary == new.secondary
    {
        return None;
    }
    Some((|| {
        use crate::link_edit::source_footnotes;
        const UNMAPPED: &str =
            "The footnote and all of its references could not be located safely.";
        let options = crate::render::preview_options();
        let before = asciidoc_html5::load_with(source, &options);
        let spans = source_footnotes(&before, source, Some(&old.secondary)).ok_or(UNMAPPED)?;
        let mut definitions = spans.iter().filter(|(_, reference)| !reference);
        let (definition, _) = definitions
            .next()
            .filter(|_| definitions.next().is_none())
            .ok_or(UNMAPPED)?;
        if source.get(definition.clone()) != Some(original) {
            return Err(UNMAPPED.into());
        }
        if new.secondary.is_empty() && spans.len() > 1 {
            return Err(
                "Keep a footnote ID while the note has references elsewhere in the document."
                    .into(),
            );
        }

        let mut edited = source.to_owned();
        let mut previous_start = source.len();
        for (range, reference) in spans.iter().rev() {
            if range.end > previous_start {
                return Err(UNMAPPED.into());
            }
            if *reference {
                let raw = &source[range.clone()];
                let id = footnote_id_range(raw, &old.secondary).ok_or(UNMAPPED)?;
                edited.replace_range(range.start + id.start..range.start + id.end, &new.secondary);
            } else {
                edited.replace_range(range.clone(), &replacement.source);
            }
            previous_start = range.start;
        }
        let after = asciidoc_html5::load_with(&edited, &options);
        let expected_id = (!new.secondary.is_empty()).then_some(new.secondary.as_str());
        let intended = before
            .catalog()
            .footnotes()
            .iter()
            .map(|note| match note.id.as_deref() {
                Some(id) if id == old.secondary => expected_id,
                other => other,
            });
        if !intended.eq(after
            .catalog()
            .footnotes()
            .iter()
            .map(|note| note.id.as_deref()))
            || !source_footnotes(&after, &edited, Some(&old.secondary))
                .is_some_and(|notes| notes.is_empty())
            || expected_id.is_some_and(|id| {
                source_footnotes(&after, &edited, Some(id)).is_none_or(|notes| {
                    notes.len() != spans.len()
                        || notes.iter().filter(|(_, reference)| !reference).count() != 1
                })
            })
        {
            return Err(UNMAPPED.into());
        }
        let line = source.as_bytes()[..definition.start]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
            + 1;
        Ok((edited, line))
    })())
}

pub(crate) fn delete_named_footnote(
    source: &str,
    original: &str,
) -> Result<(String, usize), String> {
    use crate::{link_edit::source_footnotes, section_edit::broken_target};
    const UNMAPPED: &str = "The footnote and all of its references could not be located safely.";
    let note = parse(original)
        .filter(|fields| fields.kind == InlineKind::Footnote && !fields.secondary.is_empty())
        .ok_or(UNMAPPED)?;
    let options = crate::render::preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(source, &options);
    let spans = source_footnotes(&before, source, Some(&note.secondary)).ok_or(UNMAPPED)?;
    let mut definitions = spans.iter().filter(|(_, reference)| !reference);
    let (definition, _) = definitions
        .next()
        .filter(|_| definitions.next().is_none())
        .ok_or(UNMAPPED)?;
    if source.get(definition.clone()) != Some(original) {
        return Err(UNMAPPED.into());
    }
    let mut edited = source.to_owned();
    let mut previous_start = source.len();
    for (range, _) in spans.iter().rev() {
        if range.end > previous_start {
            return Err(UNMAPPED.into());
        }
        edited.replace_range(range.clone(), "");
        previous_start = range.start;
    }
    let after = asciidoc_html5::load_with(&edited, &options);
    let original_ids = before
        .catalog()
        .footnotes()
        .iter()
        .map(|note| note.id.as_deref());
    let edited_ids = after
        .catalog()
        .footnotes()
        .iter()
        .map(|note| note.id.as_deref());
    if !original_ids
        .filter(|id| *id != Some(note.secondary.as_str()))
        .eq(edited_ids)
        || source_footnotes(&after, &edited, Some(&note.secondary))
            .is_none_or(|spans| !spans.is_empty())
    {
        return Err(UNMAPPED.into());
    }
    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if let Some(id) = broken_target(&before, &after, &original_html, &edited_html) {
        return Err(format!(
            "Deleting the footnote would break a link to “{id}”."
        ));
    }
    let line = source.as_bytes()[..definition.start]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    Ok((edited, line))
}

pub(crate) struct InlineOccurrence {
    pub(crate) lines: crate::source::LineRange,
    pub(crate) position: usize,
    pub(crate) displayed_matches: usize,
}

impl InlineOccurrence {
    fn source_span(
        &self,
        source: &str,
        spelling: &str,
        spans: impl Iterator<Item = std::ops::Range<usize>>,
    ) -> Option<std::ops::Range<usize>> {
        let mut lines = source.split_inclusive('\n');
        let start = lines
            .by_ref()
            .take(self.lines.start - 1)
            .map(str::len)
            .sum::<usize>();
        let end = start
            + lines
                .take(self.lines.line_count())
                .map(str::len)
                .sum::<usize>();
        let matches: Vec<_> = spans
            .filter(|range| {
                start <= range.start
                    && range.end <= end
                    && source.get(range.clone()) == Some(spelling)
            })
            .collect();
        (matches.len() == self.displayed_matches)
            .then(|| matches.get(self.position))
            .flatten()
            .cloned()
    }
}

#[derive(Clone)]
pub(crate) struct SharedFootnoteText {
    id: String,
    pub(crate) words: Vec<SharedFootnoteWords>,
    pub(crate) context_html: Option<Vec<String>>,
    pub(crate) reference_line: usize,
}

#[derive(Clone)]
pub(crate) struct SharedFootnoteWords {
    range: std::ops::Range<usize>,
    pub(crate) text: String,
}

impl SharedFootnoteText {
    pub(crate) fn at_reference(
        source: &str,
        raw: &str,
        selected: InlineOccurrence,
    ) -> Result<Self, String> {
        use crate::link_edit::source_footnotes;
        const UNMAPPED: &str = "The shared note and its selected reference could not be located.";
        let fields = parse(raw)
            .filter(|fields| fields.kind == InlineKind::FootnoteReference)
            .ok_or(UNMAPPED)?;
        let id = fields.primary;
        let options = crate::render::preview_options().source_locations(false);
        let document = asciidoc_html5::load_with(source, &options);
        let occurrences = source_footnotes(&document, source, Some(&id)).ok_or(UNMAPPED)?;
        let reference = selected
            .source_span(
                source,
                raw,
                occurrences
                    .iter()
                    .filter(|(_, reference)| *reference)
                    .map(|(range, _)| range.clone()),
            )
            .ok_or(UNMAPPED)?;
        let mut definitions = occurrences.iter().filter(|(_, reference)| !reference);
        let (definition, _) = definitions
            .next()
            .filter(|_| definitions.next().is_none())
            .ok_or(UNMAPPED)?;
        let original = source.get(definition.clone()).ok_or(UNMAPPED)?;
        let payload = original
            .strip_suffix(']')
            .and_then(|macro_source| macro_source.split_once('['))
            .and_then(|(head, body)| {
                if head == "footnoteref:" {
                    body.split_once(',').map(|(_, text)| text)
                } else {
                    Some(body)
                }
            })
            .ok_or(UNMAPPED)?;
        let body = payload.trim();
        let text = decode_text(body);
        let note = document
            .catalog()
            .footnotes()
            .iter()
            .find(|note| note.id.as_deref() == Some(id.as_str()))
            .ok_or(UNMAPPED)?;
        if original.contains(['\n', '\r'])
            || parse(original).is_none_or(|fields| fields.secondary != id)
        {
            return Err(UNMAPPED.into());
        }
        let start = definition.end - 1 - payload.trim_start().len();
        let body_range = start..start + body.len();
        // An unset attribute can print its original spelling in the current
        // variant and still needs to survive a neighboring text edit.
        let literal_only =
            decode_text(&note.text) == text && protected_footnote_attributes(body).next().is_none();
        let (words, context_html) = if literal_only {
            (
                vec![SharedFootnoteWords {
                    range: body_range,
                    text,
                }],
                None,
            )
        } else {
            let words = shared_footnote_words(&document, source, &id, definition, &body_range)
                .filter(|words| !words.is_empty())
                .ok_or("The note has formatting or an attribute and no directly editable words.")?;
            let context = shared_footnote_context(source, &id, &note.text, &words)
                .ok_or("The visible words could not be separated from the footnote formatting.")?;
            (words, Some(context))
        };
        let reference_line = source[..reference.start]
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count()
            + 1;
        Ok(Self {
            id,
            words,
            context_html,
            reference_line,
        })
    }

    pub(crate) fn update(&self, source: &str, values: &[String]) -> Result<String, String> {
        use crate::link_edit::source_footnotes;
        if values.len() != self.words.len() {
            return Err("The selected footnote text is no longer available.".into());
        }
        let text: Vec<_> = values.iter().map(|value| value.trim()).collect();
        if text.iter().any(|text| text.chars().any(char::is_control))
            || self.context_html.is_none() && text[0].is_empty()
        {
            return Err("Enter a line of footnote text.".into());
        }
        let mut edited = source.to_owned();
        for (words, text) in self.words.iter().zip(&text).rev() {
            if words.text != *text {
                edited.replace_range(words.range.clone(), &literal_text(text));
            }
        }
        if edited == source {
            return Ok(edited);
        }
        let expected = match &self.context_html {
            Some(context) => decode_text(shared_footnote_html(context, &text).trim()),
            None => text[0].to_owned(),
        };
        let options = crate::render::preview_options().source_locations(false);
        let before = asciidoc_html5::load_with(source, &options);
        let after = asciidoc_html5::load_with(&edited, &options);
        let old = before.catalog().footnotes();
        let new = after.catalog().footnotes();
        let same_notes = old.len() == new.len()
            && old.iter().zip(new).all(|(old, new)| {
                old.id == new.id
                    && old.index == new.index
                    && if old.id.as_deref() == Some(&self.id) {
                        decode_text(&new.text) == expected
                    } else {
                        old.text == new.text
                    }
            });
        let occurrences = |document: &asciidoc_parser::Document<'_>, source: &str| {
            source_footnotes(document, source, Some(&self.id)).map(|spans| {
                spans
                    .into_iter()
                    .filter(|(_, reference)| *reference)
                    .map(|(range, _)| source[range].to_owned())
                    .collect::<Vec<_>>()
            })
        };
        let retained = occurrences(&before, source).is_some_and(|references| {
            occurrences(&after, &edited).is_some_and(|after| references == after)
        });
        if !same_notes || !retained {
            return Err(
                "These words could not be applied without changing the note or its references."
                    .into(),
            );
        }
        Ok(edited)
    }
}

fn shared_footnote_words(
    document: &asciidoc_parser::Document<'_>,
    source: &str,
    id: &str,
    definition: &std::ops::Range<usize>,
    body: &std::ops::Range<usize>,
) -> Option<Vec<SharedFootnoteWords>> {
    fn find<'a, 'src>(
        nodes: &'a [InlineNode<'src>],
        id: &str,
        raw: &str,
    ) -> Option<&'a asciidoc_parser::inlines::Footnote<'src>> {
        nodes.iter().find_map(|node| match node {
            InlineNode::Footnote(note)
                if !note.is_reference
                    && note.id.as_deref() == Some(id)
                    && note.span().data() == raw =>
            {
                Some(note.as_ref())
            }
            InlineNode::Styled(styled) => find(&styled.children, id, raw),
            InlineNode::Ref(reference) => find(&reference.children, id, raw),
            _ => None,
        })
    }
    let raw = source.get(definition.clone())?;
    let mut words = None;
    crate::link_edit::visit_source_inlines(document, |inlines| {
        if let Some(note) = find(inlines, id, raw) {
            let origin = note.span().byte_offset();
            words = Some(
                note.children
                    .iter()
                    .filter_map(|child| {
                        let InlineNode::Text { value, location } = child else {
                            return None;
                        };
                        // Expanded attributes and renderer transformations can look
                        // like text, but only a literal owned slice can be edited.
                        let raw = location.data();
                        if value.as_ref() != raw {
                            return None;
                        }
                        let start =
                            definition.start + location.byte_offset().checked_sub(origin)?;
                        let end = start + raw.len();
                        if source.get(start..end)? != raw {
                            return None;
                        }
                        Some(literal_footnote_words(raw, start, body))
                    })
                    .flatten()
                    .collect(),
            );
        }
    });
    let words: Vec<SharedFootnoteWords> = words?;
    words
        .windows(2)
        .all(|pair| pair[0].range.end <= pair[1].range.start)
        .then_some(words)
}

fn protected_footnote_attributes(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    static TOKEN: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\{[^{}\r\n]+\}").expect("attribute token"));
    TOKEN.find_iter(text).filter_map(|token| {
        let kind = parse(token.as_str())?.kind;
        matches!(
            kind,
            InlineKind::AttributeReference
                | InlineKind::Symbol
                | InlineKind::SequenceCounter
                | InlineKind::AdvanceSequence
        )
        .then(|| token.range())
    })
}

fn literal_footnote_words(
    raw: &str,
    start: usize,
    body: &std::ops::Range<usize>,
) -> Vec<SharedFootnoteWords> {
    let mut previous = 0;
    protected_footnote_attributes(raw)
        .chain(std::iter::once(raw.len()..raw.len()))
        .filter_map(|token| {
            let literal = &raw[previous..token.start];
            let text = literal.trim();
            let start = start + previous + literal.len() - literal.trim_start().len();
            let end = start + text.len();
            previous = token.end;
            (!text.is_empty() && body.start <= start && end <= body.end).then(|| {
                SharedFootnoteWords {
                    range: start..end,
                    text: text.to_owned(),
                }
            })
        })
        .collect()
}

fn shared_footnote_context(
    source: &str,
    id: &str,
    rendered: &str,
    words: &[SharedFootnoteWords],
) -> Option<Vec<String>> {
    let markers: Vec<_> = (0..words.len())
        .map(|index| format!("AsciiDocNoteWords{index}Slot"))
        .collect();
    if markers
        .iter()
        .any(|marker| source.contains(marker) || rendered.contains(marker))
    {
        return None;
    }
    let mut scratch = source.to_owned();
    for (word, marker) in words.iter().zip(&markers).rev() {
        scratch.replace_range(word.range.clone(), marker);
    }
    let options = crate::render::preview_options().source_locations(false);
    let document = asciidoc_html5::load_with(&scratch, &options);
    let note = document
        .catalog()
        .footnotes()
        .iter()
        .find(|note| note.id.as_deref() == Some(id))?;
    let mut remaining = note.text.as_str();
    let mut context = Vec::new();
    for marker in &markers {
        let (protected, rest) = remaining.split_once(marker)?;
        context.push(protected.to_owned());
        remaining = rest;
    }
    context.push(remaining.to_owned());
    let original_words: Vec<_> = words.iter().map(|word| word.text.as_str()).collect();
    (decode_text(rendered) == decode_text(&shared_footnote_html(&context, &original_words)))
        .then_some(context)
}

fn shared_footnote_html(context: &[String], text: &[&str]) -> String {
    let mut html = context[0].clone();
    for (words, after) in text.iter().zip(&context[1..]) {
        html.push_str(
            &words
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;"),
        );
        html.push_str(after);
    }
    html
}

pub(crate) fn delete_footnote_mark(
    source: &str,
    original: &str,
    selected: InlineOccurrence,
) -> Result<(String, usize), String> {
    use crate::{link_edit::source_footnotes, section_edit::broken_target};
    use asciidoc_parser::document::Footnote;
    const UNMAPPED: &str = "This note mark could not be separated from nearby content.";
    let fields = parse(original).ok_or(UNMAPPED)?;
    let id = match fields.kind {
        InlineKind::FootnoteReference => Some(fields.primary.as_str()),
        InlineKind::Footnote if fields.secondary.is_empty() => None,
        _ => return Err(UNMAPPED.into()),
    };
    let options = crate::render::preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(source, &options);
    let spans = source_footnotes(&before, source, id)
        .ok_or(UNMAPPED)?
        .into_iter()
        .filter(|(_, reference)| *reference == id.is_some())
        .map(|(range, _)| range);
    let range = selected
        .source_span(source, original, spans)
        .ok_or(UNMAPPED)?;
    let line = source.as_bytes()[..range.start]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    let mut edited = source.to_owned();
    edited.replace_range(range.clone(), "");
    let after = asciidoc_html5::load_with(&edited, &options);
    let old = before.catalog().footnotes();
    let new = after.catalog().footnotes();
    let same_note = |(old, new): (&Footnote, &Footnote)| old.id == new.id && old.text == new.text;
    let retained = if id.is_some() {
        old.len() == new.len() && old.iter().zip(new).all(same_note)
    } else {
        old.len() == new.len() + 1
            && old.iter().enumerate().any(|(index, note)| {
                note.id.is_none()
                    && old[..index]
                        .iter()
                        .chain(&old[index + 1..])
                        .zip(new)
                        .all(same_note)
            })
    };
    let original_html = asciidoc_html5::convert_document_with(&before, &options);
    let edited_html = asciidoc_html5::convert_document_with(&after, &options);
    if !retained || broken_target(&before, &after, &original_html, &edited_html).is_some() {
        return Err(UNMAPPED.into());
    }
    Ok((edited, line))
}

pub(crate) fn remove_indexing(
    source: &str,
    original: &str,
    selected: InlineOccurrence,
) -> Result<(String, usize), String> {
    use crate::link_edit::source_index_terms;
    const UNMAPPED: &str = "This index entry could not be separated from nearby content.";
    let kind = parse(original).map(|fields| fields.kind).ok_or(UNMAPPED)?;
    let replacement = match kind {
        InlineKind::IndexTerm => "",
        InlineKind::VisibleIndexTerm => original
            .strip_prefix("((")
            .and_then(|body| body.strip_suffix("))"))
            .or_else(|| {
                original
                    .strip_prefix("indexterm2:[")
                    .and_then(|body| body.strip_suffix(']'))
            })
            .ok_or(UNMAPPED)?,
        _ => return Err(UNMAPPED.into()),
    };
    let options = crate::render::preview_options().source_locations(false);
    let before = asciidoc_html5::load_with(source, &options);
    let spans = source_index_terms(&before, source, original).ok_or(UNMAPPED)?;
    let expected_remaining = spans.len().saturating_sub(1);
    let range = selected
        .source_span(source, original, spans.into_iter())
        .ok_or(UNMAPPED)?;
    let line = source.as_bytes()[..range.start]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    let mut edited = source.to_owned();
    edited.replace_range(range, replacement);
    let after = asciidoc_html5::load_with(&edited, &options);
    let edited_spans = source_index_terms(&after, &edited, original).ok_or(UNMAPPED)?;
    if edited_spans.len() != expected_remaining
        || asciidoc_html5::convert_document_with(&before, &options)
            != asciidoc_html5::convert_document_with(&after, &options)
    {
        return Err("The index entry cannot be removed without changing the visible text.".into());
    }
    Ok((edited, line))
}

fn footnote_id_range(raw: &str, expected: &str) -> Option<std::ops::Range<usize>> {
    let (tail, delimiter) = if let Some(tail) = raw.strip_prefix("footnote:") {
        (tail, tail.find('[')?)
    } else {
        let tail = raw.strip_prefix("footnoteref:[")?;
        (tail, tail.find([',', ']'])?)
    };
    let field = &tail[..delimiter];
    let start = raw.len() - tail.len() + field.len() - field.trim_start().len();
    (field.trim() == expected).then_some(start..start + expected.len())
}

/// Reads writer-facing fields from a known semantic inline source run.
/// Unknown or custom macros are left to their own adapters.
pub fn parse(source: &str) -> Option<InlineFields> {
    use InlineKind::*;

    let source = source.trim();
    if let Some(literal) = LiteralSyntax::read(source)
        && let Some(text) = literal.text()
    {
        return Some(InlineFields::new(LiteralText, &text, literal.mode.id(), ""));
    }
    if let Some(id) = source
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
    {
        if let Some((kind, counter)) = id
            .strip_prefix("counter:")
            .map(|value| (SequenceCounter, value))
            .or_else(|| {
                id.strip_prefix("counter2:")
                    .map(|value| (AdvanceSequence, value))
            })
        {
            let (name, start) = counter.split_once(':').unwrap_or((counter, ""));
            let fields = InlineFields::new(kind, name, start, "");
            return fields.build().ok().map(|_| fields);
        }
        let kind = if symbol(id).is_some() {
            Symbol
        } else {
            AttributeReference
        };
        let fields = InlineFields::new(kind, id, "", "");
        return fields.build().ok().map(|_| fields);
    }
    if let Some(anchor) = source
        .strip_prefix("[[")
        .and_then(|value| value.strip_suffix("]]"))
    {
        let (id, label) = anchor.split_once(',').unwrap_or((anchor, ""));
        let id = id.trim();
        return valid_id(id).then(|| InlineFields::new(Anchor, id, &decode_text(label.trim()), ""));
    }
    if let Some(xref) = source
        .strip_prefix("<<")
        .and_then(|value| value.strip_suffix(">>"))
    {
        let (target, label) = xref.split_once(',').unwrap_or((xref, ""));
        return InlineKind::CrossReference
            .build(target, &decode_text(label.trim()), "")
            .ok()
            .map(|_| {
                InlineFields::new(
                    CrossReference,
                    target.trim(),
                    &decode_text(label.trim()),
                    "",
                )
            });
    }
    if let Some(terms) = source
        .strip_prefix("(((")
        .and_then(|value| value.strip_suffix(")))"))
    {
        return index_fields(terms);
    }
    if let Some(term) = source
        .strip_prefix("((")
        .and_then(|value| value.strip_suffix("))"))
    {
        return Some(InlineFields::new(
            VisibleIndexTerm,
            &decode_text(term),
            "",
            "",
        ));
    }
    let (macro_name, body) = source.split_once(':')?;
    let (target, value) = body.strip_suffix(']')?.split_once('[')?;
    if !complete_macro_value(value) {
        return None;
    }
    let value = value.trim();
    let fields = match macro_name {
        "xref" => InlineFields::new(CrossReference, target, &decode_text(value), ""),
        "anchor" if valid_id(target) => InlineFields::new(Anchor, target, &decode_text(value), ""),
        "footnote" if value.is_empty() && valid_id(target) => {
            InlineFields::new(FootnoteReference, target, "", "")
        }
        "footnote" => InlineFields::new(Footnote, &decode_text(value), target, ""),
        "footnoteref" if target.is_empty() => {
            let (id, label) = value.split_once(',').unwrap_or((value, ""));
            let id = id.trim();
            if !valid_id(id) {
                return None;
            }
            if label.trim().is_empty() {
                InlineFields::new(FootnoteReference, id, "", "")
            } else {
                InlineFields::new(Footnote, &decode_text(label.trim()), id, "")
            }
        }
        "kbd" if target.is_empty() => {
            InlineFields::new(Keyboard, &unescape_brackets(value), "", "")
        }
        "btn" if target.is_empty() => InlineFields::new(Button, &decode_text(value), "", ""),
        "menu" => InlineFields::new(Menu, &decode_text(target), &decode_text(value), ""),
        "indexterm2" if target.is_empty() => {
            InlineFields::new(VisibleIndexTerm, &decode_text(value), "", "")
        }
        "indexterm" if target.is_empty() => return index_fields(value),
        "image" => {
            let block = format!("image::{body}");
            let (_, alt) = source::image_parts(&block)?;
            let layout = source::image_layout(&block, 1)?;
            InlineFields::new(Image, target, &alt, &layout.width)
        }
        "icon" => crate::inline_icon::read(source).map(crate::inline_icon::Properties::fields)
            .or_else(|| (!value.contains([',', '='])).then(|| InlineFields::new(Icon, target, value, "")))?,
        "stem" | "asciimath" | "latexmath" if target.is_empty() => {
            let notation = if macro_name == "stem" { "" } else { macro_name };
            InlineFields::new(Equation, &unescape_brackets(value), notation, "")
        }
        _ => return None,
    };
    (!fields.primary.is_empty()).then_some(fields)
}

pub(crate) const LITERAL_TEXT_MODES: &[(&str, &str)] = &[
    ("", "Keep text as typed"),
    ("escape", "Escape special characters only"),
    (
        "typography",
        "Escape special characters and replace punctuation",
    ),
    ("word", "Keep standalone words literal"),
    ("within-word", "Keep text within a word literal"),
    ("raw-text", "Keep plain passthrough text literal"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum LiteralMode {
    Literal,
    Escaped,
    Typography,
    Word,
    WithinWord,
    RawText,
}

impl LiteralMode {
    fn id(self) -> &'static str {
        match self {
            Self::Literal => "",
            Self::Escaped => "escape",
            Self::Typography => "typography",
            Self::Word => "word",
            Self::WithinWord => "within-word",
            Self::RawText => "raw-text",
        }
    }

    fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            Self::Literal => ("pass:[", "]"),
            Self::Escaped => ("pass:c[", "]"),
            Self::Typography => ("pass:c,r[", "]"),
            Self::Word => ("+", "+"),
            Self::WithinWord => ("++", "++"),
            Self::RawText => ("+++", "+++"),
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        [
            Self::Literal,
            Self::Escaped,
            Self::Typography,
            Self::Word,
            Self::WithinWord,
            Self::RawText,
        ]
        .into_iter()
        .find(|mode| mode.id() == id)
    }
}

struct LiteralSyntax<'a> {
    mode: LiteralMode,
    prefix: &'a str,
    suffix: &'static str,
    body: &'a str,
}

impl<'a> LiteralSyntax<'a> {
    fn read(source: &'a str) -> Option<Self> {
        if let Some(rest) = source.strip_prefix("pass:") {
            let (processing, body) = rest.strip_suffix(']')?.split_once('[')?;
            let mode = match processing {
                "" => LiteralMode::Literal,
                "c" | "specialchars" | "v" | "verbatim" => LiteralMode::Escaped,
                "c,r" | "c,replacements" | "specialchars,r" | "specialchars,replacements" => {
                    LiteralMode::Typography
                }
                _ => return None,
            };
            if body.ends_with('\\')
                || body.bytes().enumerate().any(|(index, byte)| {
                    byte == b']'
                        && index
                            .checked_sub(1)
                            .and_then(|index| body.as_bytes().get(index))
                            != Some(&b'\\')
                })
            {
                return None;
            }
            return Some(Self {
                mode,
                prefix: &source[..source.len() - body.len() - 1],
                suffix: "]",
                body,
            });
        }

        [
            LiteralMode::RawText,
            LiteralMode::WithinWord,
            LiteralMode::Word,
        ]
        .into_iter()
        .find_map(|mode| {
            let (prefix, suffix) = mode.delimiters();
            let body = source.strip_prefix(prefix)?.strip_suffix(suffix)?;
            Some(Self {
                mode,
                prefix,
                suffix,
                body,
            })
        })
    }

    fn text(&self) -> Option<String> {
        let text = match self.mode {
            LiteralMode::Literal => plain_passthrough_output(&unescape_brackets(self.body))?,
            LiteralMode::RawText => plain_passthrough_output(self.body)?,
            LiteralMode::Escaped | LiteralMode::Typography => unescape_brackets(self.body),
            LiteralMode::Word | LiteralMode::WithinWord => self.body.to_owned(),
        };
        (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
    }
}

fn plain_passthrough_output(value: &str) -> Option<String> {
    if value.contains('<') {
        return None;
    }
    let mut text = String::new();
    let mut remaining = value;
    while let Some((before, after)) = remaining.split_once('&') {
        text.push_str(before);
        if let Some((entity, tail)) = after.split_once(';')
            && let Some(character) = crate::prose::entity_character(entity)
        {
            text.push(character);
            remaining = tail;
        } else if after.starts_with(|first: char| first.is_ascii_alphanumeric() || first == '#') {
            return None;
        } else {
            text.push('&');
            remaining = after;
        }
    }
    text.push_str(remaining);
    Some(text)
}

pub(crate) fn literal_passthrough_display(
    raw: &str,
    value: &str,
    form: RawForm,
    origin: &RawOrigin,
) -> Option<String> {
    if !matches!(origin, RawOrigin::Passthrough(_)) {
        return None;
    }
    let literal = LiteralSyntax::read(raw)?;
    let input = literal.text()?;
    let visible = match form {
        RawForm::AsIs => plain_passthrough_output(value)?,
        RawForm::Escaped => value.to_owned(),
    };
    (literal.mode == LiteralMode::Typography || input == visible).then_some(visible)
}

pub(crate) fn literal_display_at(source: &str, offset: usize, markup: &str) -> Option<String> {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    document.descendant_blocks().find_map(|block| {
        let Block::Simple(paragraph) = block else {
            return None;
        };
        display_matching_literal(paragraph.content().inlines(), offset, markup)
    })
}

fn display_matching_literal(
    inlines: &[InlineNode<'_>],
    offset: usize,
    markup: &str,
) -> Option<String> {
    inlines.iter().find_map(|inline| match inline {
        InlineNode::Raw {
            value,
            form,
            origin,
            location,
        } if location.byte_offset() == offset && location.data() == markup => {
            literal_passthrough_display(markup, value, *form, origin)
        }
        InlineNode::Styled(styled) => display_matching_literal(&styled.children, offset, markup),
        InlineNode::Ref(reference) => display_matching_literal(&reference.children, offset, markup),
        _ => None,
    })
}

fn build_literal_passthrough(
    text: &str,
    mode: &str,
    original: Option<&str>,
) -> Result<InlineMarkup, &'static str> {
    let mode = LiteralMode::from_id(mode).ok_or("Choose how to handle the literal text.")?;
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err("Enter the literal text on one line.");
    }
    let original = original
        .and_then(LiteralSyntax::read)
        .filter(|syntax| syntax.mode == mode);
    let (prefix, suffix) = original.as_ref().map_or_else(
        || mode.delimiters(),
        |syntax| (syntax.prefix, syntax.suffix),
    );
    let body =
        if let Some(original) = original.filter(|syntax| syntax.text().as_deref() == Some(text)) {
            original.body.to_owned()
        } else {
            match mode {
                LiteralMode::Literal | LiteralMode::RawText => literal_text(text),
                LiteralMode::Escaped | LiteralMode::Typography => {
                    if text.ends_with('\\') {
                        return Err("Choose “Keep text as typed” for text ending in a backslash.");
                    }
                    text.replace(']', "\\]")
                }
                LiteralMode::Word | LiteralMode::WithinWord => text.to_owned(),
            }
        };
    let source = format!("{prefix}{body}{suffix}");
    let display = literal_display_at(&format!("Read {source} here."), "Read ".len(), &source)
        .filter(|display| mode == LiteralMode::Typography || display == text)
        .ok_or("This text needs a different literal text form.")?;
    Ok(InlineMarkup { source, display })
}

/// Changes known fields on an existing inline run and retains its unchanged
/// authored bytes. Inline images keep dimensions and other attributes outside
/// the three visible fields.
pub fn update(original: &str, fields: &InlineFields) -> Result<InlineMarkup, &'static str> {
    let old = parse(original).ok_or("This inline element cannot be mapped safely.")?;
    if old.kind != fields.kind {
        return Err("Choose a new inline element to change its type.");
    }
    if fields.kind == InlineKind::LiteralText {
        return build_literal_passthrough(&fields.primary, &fields.secondary, Some(original));
    }
    if old == *fields {
        return Ok(InlineMarkup {
            source: original.to_owned(),
            display: fields.kind.display(&fields.primary, &fields.secondary),
        });
    }
    if fields.kind == InlineKind::Image {
        let body = original
            .trim()
            .strip_prefix("image:")
            .ok_or("This inline image could not be located.")?;
        let block = format!("image::{body}");
        let target = if old.primary == fields.primary {
            fields.primary.as_str().into()
        } else {
            validate_image_target(&fields.primary)?
        };
        let mut layout =
            source::image_layout(&block, 1).ok_or("This inline image could not be located.")?;
        layout.width = fields.tertiary.trim().into();
        let (updated, _) =
            source::update_image_layout(&block, 1, &target, &fields.secondary, &layout)
                .map_err(|_| "Check the image address and the width in pixels.")?;
        return Ok(InlineMarkup {
            source: inline_image(&updated)?,
            display: fields.kind.display(&fields.primary, &fields.secondary),
        });
    }
    let mut updated = fields.build()?;
    if original.trim().starts_with("footnoteref:") && fields.kind == InlineKind::FootnoteReference {
        let raw = original.trim();
        let id =
            footnote_id_range(raw, &old.primary).ok_or("The footnote ID could not be located.")?;
        updated.source = raw.to_owned();
        updated.source.replace_range(id, fields.primary.trim());
    } else if original.trim().starts_with("footnoteref:")
        && fields.kind == InlineKind::Footnote
        && !fields.secondary.trim().is_empty()
    {
        if old.primary == fields.primary {
            let raw = original.trim();
            let id = footnote_id_range(raw, &old.secondary)
                .ok_or("The footnote ID could not be located.")?;
            updated.source = raw.to_owned();
            updated.source.replace_range(id, fields.secondary.trim());
        } else {
            updated.source = format!(
                "footnoteref:[{},{}]",
                fields.secondary.trim(),
                literal_text(fields.primary.trim())
            );
        }
    } else if original.trim().starts_with("<<") && fields.kind == InlineKind::CrossReference {
        let target = validate_target(&fields.primary)?;
        let label = fields.secondary.trim();
        updated.source = if label.is_empty() {
            format!("<<{target}>>")
        } else {
            let raw = original
                .trim()
                .strip_prefix("<<")
                .and_then(|source| source.strip_suffix(">>"))
                .and_then(|source| source.split_once(',').map(|(_, label)| label));
            let encoded = literal_text(label);
            let label = if old.secondary == fields.secondary {
                raw.unwrap_or(&encoded)
            } else {
                &encoded
            };
            format!("<<{target},{label}>>")
        };
    } else if original.trim().starts_with("anchor:") && fields.kind == InlineKind::Anchor {
        let raw = original
            .trim()
            .split_once('[')
            .map(|(_, raw)| raw)
            .ok_or("The anchor text could not be located.")?;
        let reftext = if old.secondary == fields.secondary {
            raw.strip_suffix(']')
                .ok_or("The anchor text could not be located.")?
                .to_owned()
        } else {
            literal_text(fields.secondary.trim())
        };
        updated.source = format!("anchor:{}[{reftext}]", fields.primary.trim());
    } else if original.trim().starts_with("[[")
        && fields.kind == InlineKind::Anchor
        && old.secondary == fields.secondary
        && !fields.secondary.is_empty()
    {
        let label = original
            .trim()
            .strip_prefix("[[")
            .and_then(|source| source.strip_suffix("]]"))
            .and_then(|source| source.split_once(',').map(|(_, label)| label))
            .ok_or("The anchor text could not be located.")?;
        updated.source = format!("[[{},{}]]", fields.primary.trim(), label);
    } else {
        let preserve_body = match fields.kind {
            InlineKind::CrossReference | InlineKind::Menu => old.secondary == fields.secondary,
            InlineKind::Footnote | InlineKind::Equation => old.primary == fields.primary,
            _ => false,
        };
        if preserve_body
            && let Some((_, raw)) = original.trim().split_once('[')
            && let Some((head, _)) = updated.source.split_once('[')
        {
            updated.source = format!("{head}[{raw}");
        }
    }
    Ok(updated)
}

fn inline_image(block: &str) -> Result<String, &'static str> {
    // Drop exactly one colon, leaving the verified image macro attributes.
    let body = block
        .strip_prefix("image::")
        .ok_or("This inline image could not be written.")?;
    if body.contains(['\n', '\r']) {
        return Err("This inline image could not be written.");
    }
    Ok(format!("image:{body}"))
}

fn validate_target(target: &str) -> Result<String, &'static str> {
    let target = target.trim();
    let scheme = target.split_once(':').map_or("", |(scheme, _)| scheme);
    if target.is_empty()
        || target.chars().any(char::is_control)
        || target.contains(['[', ']', '<', '>', '"', '\'', '\\', '{', '}'])
        || ["javascript", "data", "vbscript"]
            .iter()
            .any(|name| scheme.eq_ignore_ascii_case(name))
    {
        return Err("Enter a section ID, document path, or safe URL.");
    }
    Ok(target.replace(' ', "%20"))
}

fn validate_image_target(target: &str) -> Result<String, &'static str> {
    let target = target.trim();
    if let Some((kind, encoded)) = target.split_once(";base64,")
        && matches!(
            kind,
            "data:image/png" | "data:image/jpeg" | "data:image/svg+xml"
        )
        && !encoded.is_empty()
        && encoded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        return Ok(target.into());
    }
    let escaped = validate_target(target)?;
    if target.starts_with("//") || target.contains("://") {
        return Ok(escaped);
    }
    // The converter percent-encodes the canvas URL, while Asciidoctor PDF
    // opens local images by their literal filename.
    Ok(target.into())
}

pub(crate) fn document_cross_reference(
    target: &str,
    label: &str,
) -> Result<InlineMarkup, &'static str> {
    let target = target.trim();
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| (path, Some(fragment)));
    let file = path.rsplit('/').next().unwrap_or_default();
    let supported = match file.rsplit_once('.') {
        Some((_, extension)) => matches!(extension, "adoc" | "asciidoc" | "asc" | "ad"),
        None => fragment.is_some(),
    };
    if file.is_empty() || path.starts_with('/') || path.contains([':', '?']) || !supported {
        return Err("Enter a relative AsciiDoc path, such as guide.adoc#inspection.");
    }
    let mut markup = InlineKind::CrossReference.build(target, label, "")?;
    if project_reference_shorthand(target)
        && let Some((destination, body)) = markup
            .source
            .strip_prefix("xref:")
            .and_then(|source| source.strip_suffix(']'))
            .and_then(|source| source.split_once('['))
    {
        let heading = if destination.contains('#') { "" } else { "#" };
        markup.source = format!("<<{destination}{heading},{body}>>");
    }
    Ok(markup)
}

/// Asciidoctor substitutes the publishing suffix for these source extensions
/// in a double-angle reference. The xref macro recognizes only .adoc.
pub(crate) fn project_reference_shorthand(target: &str) -> bool {
    let file = target.split('#').next().unwrap_or_default();
    [".asciidoc", ".asc", ".ad"]
        .iter()
        .any(|suffix| file.ends_with(suffix))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':'))
}

fn macro_brackets(value: &str) -> String {
    let mut value = value.replace(']', "\\]");
    if value.ends_with('\\') {
        value.push(' ');
    }
    value
}

fn unescape_brackets(value: &str) -> String {
    value.replace("\\]", "]")
}

pub(crate) fn complete_macro_value(body: &str) -> bool {
    let mut escaped = false;
    for ch in body.chars() {
        if ch == ']' && !escaped {
            return false;
        }
        escaped = ch == '\\' && !escaped;
    }
    true
}

fn index_fields(value: &str) -> Option<InlineFields> {
    let mut terms = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (offset, ch) in value.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == ',' && !quoted {
            terms.push(value[start..offset].trim().trim_matches('"'));
            start = offset + 1;
        }
    }
    if quoted || terms.len() > 2 {
        return None;
    }
    terms.push(value[start..].trim().trim_matches('"'));
    let field = |index| decode_text(terms.get(index).copied().unwrap_or_default());
    (!terms[0].is_empty())
        .then(|| InlineFields::new(InlineKind::IndexTerm, &field(0), &field(1), &field(2)))
}

pub(crate) fn literal_text(value: &str) -> String {
    let mut encoded = String::new();
    for ch in value.chars() {
        match ch {
            '&' => encoded.push_str("&amp;"),
            '<' => encoded.push_str("&lt;"),
            '>' => encoded.push_str("&gt;"),
            '[' | ']' | '{' | '}' | '*' | '_' | '#' | '~' | '^' | '+' | '\x60' | '"' | '\\' => {
                encoded.push_str(&format!("&#{};", ch as u32));
            }
            _ => encoded.push(ch),
        }
    }
    encoded
}

pub(crate) fn decode_text(value: &str) -> String {
    let mut decoded = String::new();
    let mut rest = value;
    while let Some((before, after)) = rest.split_once('&') {
        decoded.push_str(before);
        if let Some((entity, tail)) = after.split_once(';') {
            let character = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                _ => entity
                    .strip_prefix('#')
                    .and_then(|number| number.parse::<u32>().ok())
                    .and_then(char::from_u32),
            };
            if let Some(character) = character {
                decoded.push(character);
                rest = tail;
                continue;
            }
        }
        decoded.push('&');
        rest = after;
    }
    decoded.push_str(rest);
    unescape_brackets(&decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_files_use_image_data_targets_without_enabling_data_links() {
        let target = "data:image/png;base64,iVBORw0KGgo=";
        let built = InlineKind::Image.build(target, "Gauge", "").unwrap();
        assert_eq!(
            built.source,
            "image:data:image/png;base64,iVBORw0KGgo=[Gauge]"
        );
        let fields = parse(&built.source).unwrap();
        assert_eq!(fields.primary, target);
        assert!(
            InlineKind::CrossReference
                .build(target, "Gauge", "")
                .is_err()
        );
        assert!(
            InlineKind::Image
                .build("data:text/html;base64,PGgxPg==", "Gauge", "")
                .is_err()
        );
    }

    #[test]
    fn removes_only_a_source_mapped_anchor_after_repairing_references() {
        let token = "[[pressure,Station slot]]";
        let source = format!(
            "= Guide\r\n\r\nSee <<pressure,*the reading*>>.\r\n\r\nRead {token}the gauge.  \r\n\r\n[#inspection]\r\n== Inspection\r\n\r\nKeep this.\r\n"
        );
        let preview = delete_inline_anchor(&source, token, None).unwrap();
        assert!(preview.incoming);
        assert_eq!(preview.targets, ["inspection"]);
        let edited = delete_inline_anchor(&source, token, Some("inspection")).unwrap();
        assert_eq!(edited.line, 5);
        assert_eq!(
            edited.source,
            source
                .replace("<<pressure,", "<<inspection,")
                .replace(token, "")
        );
        let with_raw_link = source.replace(
            "See ",
            "Open +++<a href=\"#pressure\">Raw link</a>+++ and see ",
        );
        assert!(delete_inline_anchor(&with_raw_link, token, Some("inspection")).is_err());
    }

    #[test]
    fn renames_a_named_note_and_modern_and_legacy_reuses_at_their_exact_spans() {
        let token = "footnote:reading[*Meter display.*]";
        let source = "= Guide\r\n\r\nNote.footnote:reading[*Meter display.*]\r\n\r\nRepeat.footnote:reading[]\r\n\r\nRevisit.footnoteref:[reading]\r\n\r\nAgain.footnote:reading[Ignored text.]\r\n\r\n----\r\nfootnote:reading[]\r\n----\r\n";
        let mut fields = parse(token).unwrap();
        fields.secondary = "sample".into();
        let replacement = update(token, &fields).unwrap();
        let (edited, line) = rename_named_footnote(source, token, &replacement)
            .unwrap()
            .unwrap();
        assert_eq!(
            edited,
            source
                .replace("Note.footnote:reading", "Note.footnote:sample")
                .replace("Repeat.footnote:reading", "Repeat.footnote:sample")
                .replace("footnoteref:[reading]", "footnoteref:[sample]")
                .replace("Again.footnote:reading", "Again.footnote:sample")
        );
        assert_eq!(line, 3);
        fields.secondary.clear();
        assert!(
            rename_named_footnote(source, token, &update(token, &fields).unwrap())
                .unwrap()
                .is_err()
        );
        let legacy = "footnoteref:[ reading ]";
        let mut reference = parse(legacy).unwrap();
        reference.primary = "sample".into();
        assert_eq!(
            update(legacy, &reference).unwrap().source,
            "footnoteref:[ sample ]"
        );
    }

    #[test]
    fn renames_the_inline_anchor_and_retargets_links_without_editing_matching_source_text() {
        let token = "anchor:reading[Meter display]";
        let source = "= Guide\r\n\r\nSee <<reading>> and xref:reading[_the label_].\r\n\r\nCheck anchor:reading[Meter display] the gauge.\r\n\r\n----\r\nanchor:reading[Meter display]\r\n----\r\n";
        let mut fields = parse(token).unwrap();
        fields.primary = "sample".into();
        let replacement = update(token, &fields).unwrap();
        assert_eq!(replacement.source, "anchor:sample[Meter display]");
        let (edited, line) = rename_inline_anchor(source, token, &replacement)
            .unwrap()
            .unwrap();
        assert_eq!(
            edited,
            source
                .replace("<<reading>>", "<<sample>>")
                .replace("xref:reading[", "xref:sample[")
                .replacen(token, &replacement.source, 1)
        );
        assert_eq!(line, 5);
        let raw_link = source.replace("See ", "Read +++<a href=\"#reading\">raw</a>+++ and see ");
        assert!(
            rename_inline_anchor(&raw_link, token, &replacement)
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn edits_plain_passthrough_variants_without_rewriting_their_delimiters() {
        for (old, text, updated, id) in [
            ("+*plain* < &+", "*changed* < &", "+*changed* < &+", "word"),
            (
                "++*plain* < &++",
                "*changed* < &",
                "++*changed* < &++",
                "within-word",
            ),
            ("+++a &lt; b+++", "a > b", "+++a &gt; b+++", "raw-text"),
            (
                "pass:specialchars[before \\] after]",
                "new ] text",
                "pass:specialchars[new \\] text]",
                "escape",
            ),
            (
                "pass:verbatim[one < two]",
                "three < four",
                "pass:verbatim[three < four]",
                "escape",
            ),
        ] {
            let mut fields = parse(old).expect("a plain-text passthrough");
            assert_eq!(fields.kind, InlineKind::LiteralText);
            assert_eq!(fields.secondary, id);
            assert_eq!(update(old, &fields).unwrap().source, old);
            fields.primary = text.into();
            let replacement = update(old, &fields).unwrap();
            assert_eq!(replacement.source, updated);
            assert_eq!(replacement.display, text);
        }
    }

    #[test]
    fn uses_actual_passthrough_processing_to_project_typography_and_context() {
        let markup = InlineKind::LiteralText
            .build("Mark (C) ... *literal*", "typography", "")
            .unwrap();
        assert_eq!(markup.source, "pass:c,r[Mark (C) ... *literal*]");
        assert_eq!(markup.display, "Mark © …\u{200b} *literal*");
        assert!(literal_display_at("use +same+word", "use ".len(), "+same+").is_none());
        assert_eq!(
            literal_display_at("use ++same++word", "use ".len(), "++same++").as_deref(),
            Some("same")
        );
        assert!(parse("+++<strong>raw</strong>+++").is_none());
        assert!(parse("pass:[<strong>raw</strong>]").is_none());
    }

    #[test]
    fn keeps_an_index_marker_before_the_word_separator() {
        assert_eq!(concealed_index_offset("Check the gauge", 10), Some(9));
        assert_eq!(concealed_index_offset("🔧  gauge", 4), Some(2));
        assert_eq!(concealed_index_offset("Check the gauge", 11), None);
        assert_eq!(concealed_index_offset("No selection here ", 18), None);
        assert_eq!(concealed_index_offset("Text\u{a0}joined", 5), None);
    }

    #[test]
    fn authors_and_reads_sequence_counters() {
        let first = InlineKind::SequenceCounter.build("lot", "4", "").unwrap();
        let next = InlineKind::SequenceCounter.build("lot", "", "").unwrap();
        let alpha = InlineKind::SequenceCounter.build("bay", "A", "").unwrap();
        assert_eq!(first.source, "{counter:lot:4}");
        assert_eq!(next.source, "{counter:lot}");
        assert_eq!(
            parse(&alpha.source),
            Some(InlineFields::new(
                InlineKind::SequenceCounter,
                "bay",
                "A",
                ""
            ))
        );
        let html = asciidoc_html5::convert(&format!(
            "Lots {} and {}. Bays {} and {{counter:bay}}.",
            first.source, next.source, alpha.source
        ));
        assert!(html.contains("Lots 4 and 5. Bays A and B."), "{html}");
        assert!(InlineKind::SequenceCounter.build("Lot", "4", "").is_err());
        assert!(InlineKind::SequenceCounter.build("lot", "A:B", "").is_err());
    }

    fn render_inline(kind: InlineKind, markup: &str) -> String {
        let header = kind
            .document_attribute()
            .map_or_else(String::new, |(attribute, value)| {
                format!(":{attribute}: {value}\n")
            });
        let source = format!("= Guide\n{header}\nBefore {markup} after.\n");
        crate::render::render(&source, true).html
    }

    #[test]
    fn revises_the_shared_note_from_a_source_matched_reference() {
        const REFERENCE: &str = "footnote:sample[]";
        let original = "= Notes\r\n\r\nFirst.footnoteref:[sample,  Old value.  ]\r\n\r\nAgain.footnote:sample[]\r\n\r\nRepeat.footnoteref:[sample]\r\n\r\n";
        let selection = |displayed_matches| InlineOccurrence {
            lines: crate::source::LineRange::single(5),
            position: 0,
            displayed_matches,
        };
        let note = SharedFootnoteText::at_reference(original, REFERENCE, selection(1)).unwrap();
        assert_eq!(note.words[0].text, "Old value.");
        assert_eq!(note.reference_line, 5);
        assert_eq!(
            note.update(original, &["Old value.".into()]).unwrap(),
            original
        );
        assert_eq!(
            note.update(original, &["New & measured.".into()]).unwrap(),
            original.replace("Old value.", "New &amp; measured.")
        );
        assert!(SharedFootnoteText::at_reference(original, REFERENCE, selection(2)).is_err());
        let styled = original.replace("Old value.", "*Old value.*");
        assert!(SharedFootnoteText::at_reference(&styled, REFERENCE, selection(1)).is_err());
        let padded_id = original.replace("footnoteref:[sample,", "footnoteref:[ sample ,");
        assert!(SharedFootnoteText::at_reference(&padded_id, REFERENCE, selection(1)).is_err());
        let unresolved = original.replace("Old value.", "The meter is {unconfigured}.");
        let note = SharedFootnoteText::at_reference(&unresolved, REFERENCE, selection(1)).unwrap();
        assert!(note.context_html.is_some());
        assert_eq!(note.words[0].text, "The meter is");
        assert_eq!(
            note.update(&unresolved, &["The gauge is".into(), ".".into()])
                .unwrap(),
            unresolved.replace("The meter is", "The gauge is")
        );
    }

    #[test]
    fn shared_footnote_words_preserve_rendered_marks_and_computed_values() {
        const REFERENCE: &str = "footnote:reading[]";
        let original = "= Notes\r\n:product: Flow meter\r\n\r\nFirst.footnoteref:[reading,  Compare the *calibrated* {product} and the `console` after shutdown.  ]\r\n\r\nAgain.footnote:reading[]\r\n\r\n";
        let note = SharedFootnoteText::at_reference(
            original,
            REFERENCE,
            InlineOccurrence {
                lines: crate::source::LineRange::single(6),
                position: 0,
                displayed_matches: 1,
            },
        )
        .unwrap();
        let fields: Vec<_> = note.words.iter().map(|word| word.text.as_str()).collect();
        assert_eq!(fields, ["Compare the", "and the", "after shutdown."]);
        let fields = [
            "Review the".into(),
            "alongside the".into(),
            "before the shift.".into(),
        ];
        assert_eq!(
            note.update(original, &fields).unwrap(),
            original
                .replace("Compare the", "Review the")
                .replace("and the", "alongside the")
                .replace("after shutdown.", "before the shift.")
        );
    }

    #[test]
    fn creates_and_reuses_named_footnotes_with_literal_text() {
        let note = InlineKind::Footnote
            .build("See [step 4] & notes.", "step-notes", "")
            .unwrap();
        let repeat = InlineKind::FootnoteReference
            .build("step-notes", "", "")
            .unwrap();
        assert_eq!(repeat.source, "footnote:step-notes[]");
        let source = format!(
            "First line.{}\n\nAnother line.{}",
            note.source, repeat.source
        );
        let html = crate::render::render(&source, true).html;
        assert!(
            html.contains("class=\"footnote\"") && html.contains("class=\"footnoteref\""),
            "{html}"
        );
        assert!(html.contains("See &#91;step 4&#93; &amp; notes."), "{html}");
        assert_eq!(
            parse(&note.source).unwrap().primary,
            "See [step 4] & notes."
        );
        assert_eq!(
            reference_choices(InlineKind::FootnoteReference, &source),
            vec![("step-notes".into(), "1 · step-notes".into())]
        );
    }

    #[test]
    fn document_cross_references_use_relative_document_paths() {
        for path in ["guides/inspection.adoc#setup", "../topics/inspection#setup"] {
            let link = document_cross_reference(path, "Inspection").unwrap();
            assert_eq!(link.source, format!("xref:{path}[Inspection]"));
        }
        assert_eq!(
            document_cross_reference("guide.v2.asc", "Inspection")
                .unwrap()
                .source,
            "<<guide.v2.asc#,Inspection>>",
        );
        assert_eq!(
            document_cross_reference("guide.asciidoc#setup", "Inspection")
                .unwrap()
                .source,
            "<<guide.asciidoc#setup,Inspection>>",
        );
        for path in [
            "#local",
            "https://example.test/guide.adoc",
            "/guide.adoc",
            "guides/",
        ] {
            assert!(document_cross_reference(path, "Inspection").is_err());
        }
    }

    #[test]
    fn anchors_and_cross_references_create_real_destinations_and_links() {
        let anchor = InlineKind::Anchor
            .build("valve-set", "Valve set", "")
            .unwrap();
        let cross = InlineKind::CrossReference
            .build("valve-set", "See valve set", "")
            .unwrap();
        let source = format!(
            "In this guide, {}the valves are indexed.\n\nRead {}.",
            anchor.source, cross.source
        );
        let html = crate::render::render(&source, true).html;
        assert!(html.contains("id=\"valve-set\""), "{html}");
        assert!(
            html.contains("href=\"#valve-set\">See valve set</a>"),
            "{html}"
        );
        assert_eq!(
            reference_choices(InlineKind::CrossReference, &source),
            vec![("valve-set".into(), "Valve set · valve-set".into())]
        );
        let remote = InlineKind::CrossReference
            .build("other guide.adoc#valve", "", "")
            .unwrap();
        assert_eq!(remote.source, "xref:other%20guide.adoc#valve[]");
    }

    #[test]
    fn changing_a_reference_target_preserves_authored_label_formatting() {
        for (authored, expected) in [
            ("<<valve,The *main* valve>>", "<<pump,The *main* valve>>"),
            (
                "xref:valve[The *main* valve]",
                "xref:pump[The *main* valve]",
            ),
        ] {
            let mut fields = parse(authored).unwrap();
            fields.primary = "pump".into();
            let updated = update(authored, &fields).unwrap();
            assert_eq!(updated.source, expected);
        }
        let note = "footnote:old[Check the *red* dial.]";
        let mut fields = parse(note).unwrap();
        fields.secondary = "new".into();
        assert_eq!(
            update(note, &fields).unwrap().source,
            "footnote:new[Check the *red* dial.]"
        );
    }

    #[test]
    fn creates_keyboard_buttons_and_menu_elements() {
        let kbd = InlineKind::Keyboard.build("Ctrl+]", "", "").unwrap();
        assert_eq!(kbd.source, r"kbd:[Ctrl+\]]");
        assert_eq!(parse(&kbd.source).unwrap().primary, "Ctrl+]");
        let html = render_inline(InlineKind::Keyboard, &kbd.source);
        assert!(
            html.contains("<kbd>Ctrl</kbd>") && html.contains("<kbd>]</kbd>"),
            "{html}"
        );
        assert_eq!(
            InlineKind::Keyboard.build(r"\", "", "").unwrap().source,
            r"kbd:[\ ]"
        );
        let button = InlineKind::Button.build("Save & Close", "", "").unwrap();
        let html = render_inline(InlineKind::Button, &button.source);
        assert!(html.contains("class=\"button\">Save &amp; Close"), "{html}");
        let menu = InlineKind::Menu
            .build("Tools", "Settings > General", "")
            .unwrap();
        let html = render_inline(InlineKind::Menu, &menu.source);
        assert!(html.contains("class=\"menuseq\""), "{html}");
        assert!(
            html.contains("class=\"menu\">Tools") && html.contains("class=\"menuitem\">General"),
            "{html}"
        );
        assert_eq!(
            InlineKind::Menu.build("Tools", "", "").unwrap().source,
            "menu:Tools[]"
        );
    }

    #[test]
    fn creates_visible_terms_and_hidden_hierarchical_index_entries() {
        let visible = InlineKind::VisibleIndexTerm
            .build("Drive belt", "", "")
            .unwrap();
        let concealed = InlineKind::IndexTerm
            .build("Tension, drive belt", "Adjustment", "Tools")
            .unwrap();
        assert_eq!(visible.source, "indexterm2:[Drive belt]");
        assert_eq!(
            concealed.source,
            "indexterm:[\"Tension, drive belt\", Adjustment, Tools]"
        );
        assert_eq!(
            parse(&concealed.source).unwrap().primary,
            "Tension, drive belt"
        );
        assert_eq!(parse(&concealed.source).unwrap().tertiary, "Tools");
        assert!(
            render_inline(InlineKind::VisibleIndexTerm, &visible.source).contains("Drive belt")
        );
        assert!(!render_inline(InlineKind::IndexTerm, &concealed.source).contains("Tension"));
    }

    #[test]
    fn creates_inline_images_and_keeps_optional_attributes_when_editing() {
        let image = InlineKind::Image
            .build("asset folder/a.png", "Valve [side]", "24")
            .unwrap();
        assert!(image.source.starts_with("image:asset folder/a.png["));
        assert_eq!(parse(&image.source).unwrap().secondary, "Valve [side]");
        let html = render_inline(InlineKind::Image, &image.source);
        assert!(
            html.contains(r#"class="image""#)
                && html.contains(r#"asset%20folder/a.png"#)
                && html.contains(r#"width="24""#),
            "{html}"
        );

        let original =
            r#"image:a.png[Valve, 24, 12, role=key,link="https://example.test/x?a=1&b=2"]"#;
        let mut fields = parse(original).unwrap();
        fields.primary = "b.png".into();
        fields.secondary = "New valve".into();
        let updated = update(original, &fields).unwrap();
        assert_eq!(
            updated.source,
            r#"image:b.png[New valve, 24, 12, role=key,link="https://example.test/x?a=1&b=2"]"#
        );
    }

    #[test]
    fn supports_formulas_document_attributes_and_icons() {
        let math = InlineKind::Equation
            .build(r"\frac{a}{b}", "LaTeX", "")
            .unwrap();
        assert_eq!(math.source, r"latexmath:[\frac{a}{b}]");
        assert_eq!(parse(&math.source).unwrap().primary, r"\frac{a}{b}");
        let attr = InlineKind::AttributeReference
            .build("product-name", "", "")
            .unwrap();
        let html = crate::render::render(
            &format!(
                "= Title\n:product-name: Air Filter\n\nUse the {} here.\n",
                attr.source
            ),
            true,
        )
        .html;
        assert!(html.contains("Use the Air Filter here."), "{html}");
        let icon = InlineKind::Icon.build("check", "2x", "").unwrap();
        assert_eq!(icon.source, "icon:check[2x]");
    }

    #[test]
    fn rejects_empty_or_ambiguous_authoring_inputs() {
        assert!(InlineKind::Anchor.build("two ids", "", "").is_err());
        assert!(
            InlineKind::CrossReference
                .build("javascript:alert(1)", "", "")
                .is_err()
        );
        assert!(InlineKind::Footnote.build("First\nSecond", "", "").is_err());
        assert!(InlineKind::Menu.build("Tools", "One >> Two", "").is_err());
        assert!(
            InlineKind::IndexTerm
                .build("Valve", "", "Adjusting")
                .is_err()
        );
        assert!(InlineKind::Image.build("a.png", "Valve", "50%").is_err());
        assert!(parse("custom:macro[value]").is_none());
        assert!(parse("btn:[Save] appended text").is_none());
    }

    #[test]
    fn annotations_preserve_the_selected_text_and_require_unambiguous_ids() {
        let source = "= Document\n\nParagraph with [[already-here]]an anchor and a note.footnote:check[Checked.]";
        assert_eq!(
            InlineKind::Anchor.placement(),
            InlinePlacement::BeforeSelection
        );
        assert_eq!(
            InlineKind::IndexTerm.placement(),
            InlinePlacement::BeforeSelection
        );
        assert_eq!(
            InlineKind::Footnote.placement(),
            InlinePlacement::AfterSelection
        );
        assert_eq!(
            InlineKind::CrossReference.placement(),
            InlinePlacement::ReplaceSelection
        );
        let anchor = InlineFields::new(InlineKind::Anchor, "already-here", "", "");
        assert!(validate_identifiers(source, None, &anchor).is_err());
        assert!(validate_identifiers(source, Some("[[already-here]]"), &anchor).is_ok());
        let duplicate = InlineFields::new(InlineKind::Footnote, "Different note.", "check", "");
        assert!(validate_identifiers(source, None, &duplicate).is_err());
        let reference = InlineFields::new(InlineKind::FootnoteReference, "check", "", "");
        assert!(validate_identifiers(source, None, &reference).is_ok());
        let missing = InlineFields::new(InlineKind::FootnoteReference, "missing", "", "");
        assert!(validate_identifiers(source, None, &missing).is_err());
    }
}
