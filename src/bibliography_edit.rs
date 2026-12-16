//! Source-backed bibliography anchors and same-document citations.

use crate::i18n::{tr, ui};
use std::{collections::BTreeMap, ops::Range, sync::LazyLock};

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{
        Block, FindBlocks, IsBlock, ListType, SimpleBlock, SimpleBlockStyle, TableCellContent,
    },
    document::RefType,
    inlines::{InlineNode, Ref, RefVariant},
};
use leptos::prelude::*;
use regex::Regex;
use web_sys::KeyboardEvent;

use crate::{
    render::{SourceLocations, preview_options},
    section_edit::broken_target,
};

const UNMAPPED: &str = "Select a bibliography entry owned by this document.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BibliographyEntry {
    pub(crate) id: String,
    pub(crate) label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CitationTarget {
    pub(crate) id: String,
    pub(crate) label: String,
}

pub(crate) struct BibliographyEdit {
    pub(crate) source: String,
    pub(crate) focus_line: Option<usize>,
}

pub(crate) fn read(source: &str, item_line: usize) -> Result<BibliographyEntry, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let authored = Authored::new(source, &document);
    Ok(authored.locate(item_line)?.entry())
}

pub(crate) fn citation_targets(source: &str) -> Vec<CitationTarget> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let authored = Authored::new(source, &document);
    let authored_labels: BTreeMap<_, _> = authored
        .item_contents()
        .filter_map(|(line, paragraph)| {
            let item = authored.parse_item(line, paragraph).ok()?;
            let entry = item.anchor?;
            Some((entry.id, entry.label))
        })
        .collect();
    document
        .catalog()
        .entries()
        .filter_map(|(id, entry)| {
            (entry.ref_type == RefType::Bibliography && valid_id(id)).then(|| CitationTarget {
                id: id.into(),
                label: authored_labels
                    .get(id)
                    .copied()
                    .filter(|label| !label.is_empty())
                    .unwrap_or(id)
                    .into(),
            })
        })
        .collect()
}

pub(crate) fn citation_markup(source: &str, id: &str) -> Result<String, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    if valid_id(id)
        && document
            .catalog()
            .get_ref(id)
            .is_some_and(|entry| entry.ref_type == RefType::Bibliography)
    {
        Ok(format!("<<{id}>>"))
    } else {
        Err("Choose an existing bibliography entry.".into())
    }
}

pub(crate) fn apply(
    source: &str,
    item_line: usize,
    requested: &BibliographyEntry,
) -> Result<BibliographyEdit, String> {
    let options = preview_options().source_locations(false);
    let document = asciidoc_html5::load_with(source, &options);
    let authored = Authored::new(source, &document);
    let chosen = authored.locate(item_line)?;
    let previous = chosen.entry();
    let id = requested.id.trim();
    let label = if requested.label == previous.label {
        requested.label.as_str()
    } else {
        requested.label.trim()
    };
    if id == previous.id && label == previous.label {
        return Ok(BibliographyEdit {
            source: source.into(),
            focus_line: Some(item_line),
        });
    }
    if !id.is_empty() && !valid_id(id) {
        return Err("Start the citation ID with a letter, underscore, or colon. Use letters, digits, underscores, hyphens, colons, or periods.".into());
    }
    if requested.label.chars().any(char::is_control) || label.contains("]]]") {
        return Err("Enter a display label on one line without a closing triple bracket.".into());
    }
    if id.is_empty() && !label.is_empty() {
        return Err("Enter a citation ID for this display label.".into());
    }
    if id != previous.id && document.catalog().contains_id(id) {
        return Err(format!("“{id}” is already used elsewhere in the document."));
    }

    let mut changes = vec![chosen.change(source, id, label)];
    if !previous.id.is_empty() && !id.is_empty() && id != previous.id {
        let span = &changes[0].0;
        let mut citations = authored.retarget_citations(&previous.id, id);
        // Any link inside the anchor label is owned by the anchor edit.
        citations.retain(|(range, _)| range.end <= span.start || span.end <= range.start);
        changes.extend(citations);
    }
    changes.sort_unstable_by_key(|(range, _)| (range.start, range.end));
    changes.dedup_by(|left, right| left.0 == right.0);
    if changes
        .windows(2)
        .any(|pair| pair[0].0.end > pair[1].0.start)
    {
        return Err(
            "Two source-backed citations overlap, so the citation ID could not be changed safely."
                .into(),
        );
    }

    let mut edited = source.to_string();
    for (range, replacement) in changes.into_iter().rev() {
        edited.replace_range(range, &replacement);
    }
    let updated = asciidoc_html5::load_with(&edited, &options);
    let reopened = Authored::new(&edited, &updated).locate(item_line)?.entry();
    if reopened.id != id
        || reopened.label != label
        || !id.is_empty()
            && !updated
                .catalog()
                .get_ref(id)
                .is_some_and(|entry| entry.ref_type == RefType::Bibliography)
    {
        return Err("The updated item did not parse as the requested bibliography entry.".into());
    }

    let before_html = asciidoc_html5::convert_document_with(&document, &options);
    let after_html = asciidoc_html5::convert_document_with(&updated, &options);
    if let Some(target) = broken_target(&document, &updated, &before_html, &after_html) {
        return Err(format!(
            "This change would break a link to “{target}”. Update the link first."
        ));
    }
    let existing_destination = usize::from(id != previous.id) * href_count(&before_html, id);
    if !previous.id.is_empty()
        && href_count(&before_html, &previous.id) + existing_destination
            > href_count(&after_html, id)
    {
        return Err("This change would leave an existing citation without its target.".into());
    }
    Ok(BibliographyEdit {
        source: edited,
        focus_line: Some(item_line),
    })
}

pub(crate) fn rewrite_local_references(
    source: &str,
    document: &Document<'_>,
    old: &str,
    new: &str,
) -> Result<String, String> {
    let mut changes = Authored::new(source, document).retarget_citations(old, new);
    changes.sort_unstable_by_key(|(range, _)| (range.start, range.end));
    changes.dedup_by(|left, right| left.0 == right.0);
    if changes
        .windows(2)
        .any(|pair| pair[0].0.end > pair[1].0.start)
    {
        return Err("The links to this anchor have overlapping source ranges.".into());
    }
    let mut edited = source.to_owned();
    for (range, replacement) in changes.into_iter().rev() {
        edited.replace_range(range, &replacement);
    }
    Ok(edited)
}

fn valid_id(id: &str) -> bool {
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\p{Alphabetic}_:][\p{Alphabetic}\p{Nd}_:.\-]*$")
            .expect("valid bibliography name expression")
    });
    ID.is_match(id)
}

fn href_count(html: &str, id: &str) -> usize {
    if id.is_empty() {
        return 0;
    }
    static LINKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r##"(?i)<a\b[^<>]*?\s+href\s*=\s*(?:"#([^"]+)"|'#([^']+)')"##)
            .expect("valid fragment-link pattern")
    });
    LINKS
        .captures_iter(html)
        .filter(|match_| {
            match_
                .get(1)
                .or_else(|| match_.get(2))
                .is_some_and(|value| value.as_str() == id)
        })
        .count()
}

struct Authored<'a> {
    source: &'a str,
    document: &'a Document<'a>,
    locations: SourceLocations<'a>,
    lines: Vec<usize>,
}

impl<'a> Authored<'a> {
    fn new(source: &'a str, document: &'a Document<'a>) -> Self {
        Self {
            source,
            document,
            locations: SourceLocations::new(document, source),
            lines: std::iter::once(0)
                .chain(source.match_indices('\n').map(|(index, _)| index + 1))
                .collect(),
        }
    }

    fn item_contents(&self) -> impl Iterator<Item = (usize, &'a SimpleBlock<'a>)> + '_ {
        self.document.descendant_blocks().flat_map(|block| {
            let list = match block {
                Block::List(list)
                    if list.is_bibliography() && list.type_() == ListType::Unordered =>
                {
                    Some(list)
                }
                _ => None,
            };
            list.into_iter()
                .flat_map(|list| list.child_blocks())
                .filter_map(|block| {
                    let Block::ListItem(item) = block else {
                        return None;
                    };
                    let marker = self.locations.range(item.list_item_marker().span())?;
                    let Block::Simple(paragraph) = item.child_blocks().next()? else {
                        return None;
                    };
                    if paragraph.style() != SimpleBlockStyle::Paragraph {
                        return None;
                    }
                    Some((marker.start, paragraph))
                })
        })
    }

    fn locate(&self, line: usize) -> Result<OwnedItem<'a>, String> {
        let mut selected = self
            .item_contents()
            .filter(|(candidate, _)| *candidate == line);
        let (_, paragraph) = selected
            .next()
            .filter(|_| selected.next().is_none())
            .ok_or(UNMAPPED)?;
        self.parse_item(line, paragraph)
    }

    fn parse_item(
        &self,
        line: usize,
        paragraph: &'a SimpleBlock<'a>,
    ) -> Result<OwnedItem<'a>, String> {
        let original = paragraph.content().original();
        let initial_line = original.data().lines().next().ok_or(UNMAPPED)?;
        let principal = self.local_prefix(original, initial_line).ok_or(UNMAPPED)?;
        if self.locations.line(original.line()) != Some(line) {
            return Err(UNMAPPED.into());
        }
        let anchor = match paragraph.content().inlines().first() {
            Some(InlineNode::Anchor(anchor)) if anchor.is_bibliography => {
                // Structured reftext can make the parser assign the whole
                // paragraph as the location of this otherwise valid anchor.
                // The raw prefix is writable because the principal is mapped
                // and its first parsed inline confirmed the bibliography ID.
                let (raw, _) = self.source[principal.clone()]
                    .strip_prefix("[[[")
                    .and_then(|raw| raw.split_once("]]]"))
                    .ok_or(UNMAPPED)?;
                let (id, label) = raw.split_once(',').unwrap_or((raw, ""));
                if anchor.id.as_ref() != id {
                    return Err(UNMAPPED.into());
                }
                let range = principal.start..principal.start + raw.len() + 6;
                let display = label.trim_start();
                Some(OwnedAnchor {
                    id,
                    label: display,
                    padding: &label[..label.len() - display.len()],
                    range,
                })
            }
            _ if initial_line.starts_with("[[[") => {
                return Err(
                    "This entry already contains an unrecognized bibliography anchor.".into(),
                );
            }
            _ => None,
        };
        Ok(OwnedItem {
            principal: principal.start,
            anchor,
        })
    }

    fn local_range(&self, span: Span<'_>) -> Option<Range<usize>> {
        if span.data().contains(['\n', '\r']) {
            return None;
        }
        self.local_prefix(span, span.data())
    }

    fn local_prefix(&self, span: Span<'_>, prefix: &str) -> Option<Range<usize>> {
        let line = self.locations.range(span)?;
        let beginning = *self.lines.get(line.start.checked_sub(1)?)?;
        let end = self
            .lines
            .get(line.start)
            .copied()
            .unwrap_or(self.source.len());
        let column = self.document.origin_of(span).col?.checked_sub(1)?;
        let offset = self.source[beginning..end].char_indices().nth(column)?.0;
        let start = beginning + offset;
        let range = start..start + prefix.len();
        (self.source.get(range.clone())? == prefix).then_some(range)
    }

    fn retarget_citations(&self, old: &str, new: &str) -> Vec<(Range<usize>, String)> {
        let mut edits = Vec::new();
        let fragment = format!("#{old}");
        for block in self.document.descendant_blocks() {
            if let Some(title) = block.title_content() {
                self.retarget_nodes(title.inlines(), old, &fragment, new, &mut edits);
            }
            let content = match block {
                Block::Simple(paragraph) => Some(paragraph.content()),
                Block::Quote(quote) => quote.content(),
                Block::Admonition(admonition) => admonition.content(),
                Block::Table(table) => {
                    for row in table
                        .header_row()
                        .into_iter()
                        .chain(table.body_rows())
                        .chain(table.footer_row())
                    {
                        for cell in row.cells() {
                            if let TableCellContent::Simple(content) = cell.content() {
                                self.retarget_nodes(
                                    content.inlines(),
                                    old,
                                    &fragment,
                                    new,
                                    &mut edits,
                                );
                            }
                        }
                    }
                    None
                }
                _ => None,
            };
            if let Some(content) = content {
                self.retarget_nodes(content.inlines(), old, &fragment, new, &mut edits);
            }
        }
        edits
    }

    fn retarget_nodes(
        &self,
        nodes: &[InlineNode<'_>],
        old: &str,
        fragment: &str,
        new: &str,
        edits: &mut Vec<(Range<usize>, String)>,
    ) {
        for node in nodes {
            match node {
                InlineNode::Ref(reference) => {
                    if let Some(edit) = self.retarget_ref(reference, old, fragment, new) {
                        edits.push(edit);
                    }
                    self.retarget_nodes(&reference.children, old, fragment, new, edits);
                }
                InlineNode::Styled(styled) => {
                    self.retarget_nodes(&styled.children, old, fragment, new, edits)
                }
                InlineNode::Footnote(footnote) => {
                    self.retarget_nodes(&footnote.children, old, fragment, new, edits)
                }
                _ => {}
            }
        }
    }

    fn retarget_ref(
        &self,
        reference: &Ref<'_>,
        old: &str,
        fragment: &str,
        new: &str,
    ) -> Option<(Range<usize>, String)> {
        let range = self.local_range(reference.span())?;
        let raw = &self.source[range.clone()];
        let (prefix, terminator) = match reference.variant {
            RefVariant::Xref if reference.derived.is_none() && reference.target.as_ref() == old => {
                if raw.starts_with("<<") {
                    let end = raw.strip_suffix(">>")?;
                    (2, end[2..].find(',').map_or(end.len(), |index| 2 + index))
                } else if raw.starts_with("xref:") {
                    ("xref:".len(), raw.find('[')?)
                } else {
                    return None;
                }
            }
            RefVariant::Link
                if reference.target.as_ref() == fragment && raw.starts_with("link:") =>
            {
                ("link:".len(), raw.find('[')?)
            }
            _ => return None,
        };
        let field = raw.get(prefix..terminator)?;
        let literal = field.trim();
        if literal != old && literal != fragment {
            return None;
        }
        let leading = field.len() - field.trim_start().len();
        let start = range.start + prefix + leading;
        let replacement = if literal.starts_with('#') {
            format!("#{new}")
        } else {
            new.into()
        };
        Some((start..start + literal.len(), replacement))
    }
}

struct OwnedItem<'a> {
    principal: usize,
    anchor: Option<OwnedAnchor<'a>>,
}

struct OwnedAnchor<'a> {
    id: &'a str,
    label: &'a str,
    padding: &'a str,
    range: Range<usize>,
}

impl OwnedItem<'_> {
    fn entry(&self) -> BibliographyEntry {
        self.anchor
            .as_ref()
            .map_or_else(BibliographyEntry::default, |anchor| BibliographyEntry {
                id: anchor.id.into(),
                label: anchor.label.into(),
            })
    }

    fn change(&self, source: &str, id: &str, label: &str) -> (Range<usize>, String) {
        if id.is_empty() {
            let Some(anchor) = &self.anchor else {
                return (self.principal..self.principal, String::new());
            };
            let separation = source[anchor.range.end..]
                .bytes()
                .take_while(|byte| matches!(byte, b' ' | b'\t'))
                .count();
            return (
                anchor.range.start..anchor.range.end + separation,
                String::new(),
            );
        }
        let (range, padding, separation) = self
            .anchor
            .as_ref()
            .map_or((self.principal..self.principal, "", " "), |anchor| {
                (anchor.range.clone(), anchor.padding, "")
            });
        let label_field = if label.is_empty() {
            String::new()
        } else {
            format!(",{padding}{label}")
        };
        (range, format!("[[[{id}{label_field}]]]{separation}"))
    }
}

#[component]
pub(crate) fn BibliographyPanel(
    initial: BibliographyEntry,
    apply: Callback<BibliographyEntry, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let id = RwSignal::new(initial.id);
    let label = RwSignal::new(initial.label);
    let error = RwSignal::new(None::<String>);
    view! {
        <form node_ref=crate::authoring_panel::focus_panel() class="panel image-panel" aria-label=tr("Bibliography entry")
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(BibliographyEntry { id: id.get_untracked(), label: label.get_untracked() }) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <label>{tr("Citation ID")}
                <input type="text" autofocus placeholder="service-guide"
                    prop:value=move || id.get()
                    on:input=move |event| id.set(event_target_value(&event)) />
            </label>
            <label>{tr("Display label")}
                <input type="text" placeholder=tr("Uses the citation ID when blank")
                    prop:value=move || label.get()
                    on:input=move |event| label.set(event_target_value(&event)) />
            </label>
            <button type="submit" class="button">{tr("Apply bibliography entry")}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_a_display_label_without_rewriting_entry_text_or_crlf() {
        let source = "= Guide\r\n\r\nRead <<manual>>.\r\n\r\n[bibliography]\r\n== References\r\n\r\n* [[[manual,  1]]] _Full title_ and `literal text`.  \r\nAlso a second line.\r\n* [[[other]]] Another entry.\r\n";
        let initial = read(source, 8).unwrap();
        assert_eq!(
            initial,
            BibliographyEntry {
                id: "manual".into(),
                label: "1".into()
            }
        );
        assert_eq!(apply(source, 8, &initial).unwrap().source, source);
        let updated = apply(
            source,
            8,
            &BibliographyEntry {
                label: "3".into(),
                ..initial
            },
        )
        .unwrap();
        assert_eq!(updated.focus_line, Some(8));
        assert_eq!(updated.source, source.replace("manual,  1", "manual,  3"));
        let html = crate::render::render(&updated.source, false).html;
        assert!(html.contains("href=\"#manual\">[3]</a>"));
        assert!(html.contains("<em>Full title</em> and <code>literal text</code>."));
    }

    #[test]
    fn retargets_local_literal_citations_and_keeps_custom_text() {
        let source = "= Guide\n\nRead *<<manual>>*, xref:#manual[Original wording], and link:#manual[Go].\n\n----\n<<manual>>\n----\n\n[bibliography]\n== References\n\n* [[[manual,Guide]]] A title.\n";
        let edited = apply(
            source,
            12,
            &BibliographyEntry {
                id: "replace-me".into(),
                label: "Guide".into(),
            },
        )
        .unwrap();
        assert_eq!(
            edited.source,
            source
                .replace("*<<manual>>*", "*<<replace-me>>*")
                .replace("xref:#manual[", "xref:#replace-me[")
                .replace("link:#manual[", "link:#replace-me[")
                .replace("[[[manual,", "[[[replace-me,")
        );
        let html = crate::render::render(&edited.source, false).html;
        assert!(html.contains("href=\"#replace-me\">Original wording</a>"));
        assert!(!html.contains("href=\"#manual\""));
    }

    #[test]
    fn retargets_citations_in_an_admonition_quote_and_inline_table_cell() {
        let source = "= Guide\n\nNOTE: Study <<manual>>.\n\n[quote]\nRead <<manual>>.\n\n|===\n|Check <<manual>>.\n|===\n\n[bibliography]\n== References\n\n* [[[manual]]] A title.\n";
        let edited = apply(
            source,
            15,
            &BibliographyEntry {
                id: "field-guide".into(),
                label: String::new(),
            },
        )
        .unwrap();
        assert_eq!(
            edited.source,
            source
                .replace("<<manual>>", "<<field-guide>>")
                .replace("[[[manual]]]", "[[[field-guide]]]")
        );
    }

    #[test]
    fn adds_and_removes_an_unused_anchor_on_an_explicit_bibliography_list() {
        let source = "= Guide\n\n[bibliography]\n* _An article_.\n* Another article.\n";
        assert_eq!(read(source, 4).unwrap(), BibliographyEntry::default());
        let added = apply(
            source,
            4,
            &BibliographyEntry {
                id: "article".into(),
                label: String::new(),
            },
        )
        .unwrap();
        assert_eq!(
            added.source,
            source.replace("* _An article_", "* [[[article]]] _An article_")
        );
        assert_eq!(
            citation_markup(&added.source, "article").unwrap(),
            "<<article>>"
        );
        assert_eq!(
            citation_targets(&added.source),
            vec![CitationTarget {
                id: "article".into(),
                label: "article".into()
            }]
        );
        assert_eq!(
            apply(&added.source, 4, &BibliographyEntry::default())
                .unwrap()
                .source,
            source
        );
    }

    #[test]
    fn refuses_broken_destinations_or_a_non_bibliography_list() {
        let source = "= Guide\n\nSee <<book>>.\n\n[[other]]\n== A section\n\n* A normal bullet.\n\n[bibliography]\n== References\n\n* [[[book]]] A book.\n";
        assert!(read(source, 8).is_err());
        assert!(apply(source, 13, &BibliographyEntry::default()).is_err());
        for id in ["other", "123", "bad>id"] {
            assert!(
                apply(
                    source,
                    13,
                    &BibliographyEntry {
                        id: id.into(),
                        label: String::new()
                    }
                )
                .is_err()
            );
        }
        assert!(citation_markup(source, "other").is_err());
    }
}
