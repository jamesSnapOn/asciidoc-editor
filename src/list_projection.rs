//! Writable principal text for lists that cannot be serialized as one block.

use std::collections::HashMap;

use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, ListItem, ListItemMarker, ListType, SimpleBlockStyle},
    inlines::InlineNode,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use crate::{list_edit::DescriptionSettings, prose, render::SourceLocations, source::LineRange};

/// List rendering strips leading indentation from soft-wrapped continuation
/// lines. Re-parse the visible fragment to recover inline source tokens, then
/// restore the physical indentation for the caller's exact round-trip check.
pub(crate) fn annotate_soft_wraps(paragraph: &Element, expected: &str) -> Option<Element> {
    if paragraph.query_selector("br").ok()?.is_some() {
        return None;
    }
    let mut lines = expected.split('\n');
    let mut visible = lines.next()?.to_owned();
    let mut indentation = Vec::new();
    for line in lines {
        let trimmed = line.trim_start_matches([' ', '\t']);
        indentation.push(&line[..line.len() - trimmed.len()]);
        visible.push('\n');
        visible.push_str(trimmed);
    }
    if indentation.iter().all(|indent| indent.is_empty()) {
        return None;
    }
    let candidate = crate::prose::annotate_fragment(paragraph, &visible).or_else(|| {
        paragraph
            .clone_node_with_deep(true)
            .ok()
            .map(JsCast::unchecked_into)
    })?;
    let mut indentation = indentation.into_iter();
    restore_continuation_indents(&candidate, &mut indentation)?;
    indentation.next().is_none().then_some(candidate)
}

fn restore_continuation_indents<'a>(
    node: &Node,
    indentation: &mut impl Iterator<Item = &'a str>,
) -> Option<()> {
    if node.node_type() == Node::TEXT_NODE {
        let value = node.node_value()?;
        if value.contains('\n') {
            let mut lines = value.split('\n');
            let mut restored = lines.next()?.to_owned();
            for line in lines {
                restored.push('\n');
                restored.push_str(indentation.next()?);
                restored.push_str(line);
            }
            node.set_node_value(Some(&restored));
        }
    } else {
        let children = node.child_nodes();
        for index in 0..children.length() {
            restore_continuation_indents(&children.item(index)?, indentation)?;
        }
    }
    Some(())
}

#[derive(Default)]
pub(crate) struct Plans {
    lists: HashMap<usize, Option<ListPlan>>,
    terms: HashMap<usize, Option<DescriptionTerm>>,
}

impl Plans {
    pub(crate) fn get(&self, line: &usize) -> Option<&ListPlan> {
        self.lists.get(line)?.as_ref()
    }

    pub(crate) fn description_term(&self, line: usize) -> Option<&DescriptionTerm> {
        self.terms.get(&line)?.as_ref()
    }
}

pub(crate) struct DescriptionTerm {
    pub(crate) expected: String,
    pub(crate) markup: Option<prose::Paragraph>,
    pub(crate) prefer_canvas: bool,
}

pub(crate) enum ListPlan {
    /// One slot for each direct `li`, whether its text is writable or not.
    Bullets(Vec<Option<Text>>),
    Description {
        settings: DescriptionSettings,
        layout_line: Option<usize>,
        groups: Vec<DescriptionGroup>,
    },
}

/// A rendered row or entry can share one description across several terms.
pub(crate) struct DescriptionGroup {
    pub(crate) terms: Vec<Option<usize>>,
    pub(crate) has_description: bool,
    pub(crate) body: Option<Text>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Text {
    pub(crate) range: LineRange,
    pub(crate) expected: String,
    pub(crate) prefix: String,
    pub(crate) suffix: String,
    pub(crate) task: Option<bool>,
}

pub(crate) fn from_document(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
    source: &str,
) -> Plans {
    let lines: Vec<_> = source.lines().collect();
    let mut plans = Plans::default();
    for block in document.descendant_blocks() {
        let Block::List(list) = block else { continue };
        let Some(line) = locations.line(block.span().line()) else {
            continue;
        };
        let items = list.child_blocks().filter_map(|block| match block {
            Block::ListItem(item) => Some(item),
            _ => None,
        });
        let plan = match list.type_() {
            ListType::Unordered | ListType::Ordered => ListPlan::Bullets(
                items
                    .map(|item| principal(item, false, locations, &lines))
                    .collect(),
            ),
            ListType::Description => {
                let layout_line = locations.range(block.span()).map(|range| range.start);
                let first_term = list.child_blocks().next().and_then(|block| {
                    let Block::ListItem(item) = block else {
                        return None;
                    };
                    locations
                        .range(item.list_item_marker().span())
                        .map(|range| range.start)
                });
                let metadata = layout_line
                    .zip(first_term)
                    .and_then(|(start, first)| lines.get(start - 1..first - 1))
                    .unwrap_or_default();
                ListPlan::Description {
                    settings: DescriptionSettings::from_block(block, metadata.iter().copied()),
                    layout_line,
                    groups: description_groups(items, locations, &lines, &mut plans.terms),
                }
            }
            _ => continue,
        };
        plans
            .lists
            .entry(line)
            .and_modify(|previous| *previous = None)
            .or_insert(Some(plan));
    }
    plans
}

fn description_groups<'a>(
    items: impl Iterator<Item = &'a ListItem<'a>>,
    locations: &SourceLocations<'_>,
    lines: &[&str],
    term_plans: &mut HashMap<usize, Option<DescriptionTerm>>,
) -> Vec<DescriptionGroup> {
    let mut groups = Vec::new();
    let mut terms = Vec::new();
    for item in items {
        let line = match item.list_item_marker() {
            ListItemMarker::DefinedTerm { term, .. } => locations
                .range(term.original())
                .filter(|range| range.start == range.end)
                .map(|range| {
                    let text = term.original().data();
                    let projection = DescriptionTerm {
                        markup: prose::Paragraph::from_content(&term, text),
                        expected: text.to_owned(),
                        prefer_canvas: term.inlines().iter().any(|inline| {
                            !matches!(inline, InlineNode::Text { .. } | InlineNode::CharRef { .. })
                        }),
                    };
                    term_plans
                        .entry(range.start)
                        .and_modify(|stored| *stored = None)
                        .or_insert(Some(projection));
                    range.start
                }),
            _ => None,
        };
        terms.push(line);
        if item.child_blocks().next().is_some() {
            groups.push(DescriptionGroup {
                terms: std::mem::take(&mut terms),
                has_description: true,
                body: principal(item, true, locations, lines),
            });
        }
    }
    if !terms.is_empty() {
        groups.push(DescriptionGroup {
            terms,
            has_description: false,
            body: None,
        });
    }
    groups
}

fn principal(
    item: &ListItem<'_>,
    description: bool,
    locations: &SourceLocations<'_>,
    lines: &[&str],
) -> Option<Text> {
    let content = principal_span(item, description)?;
    let mut text = text_at(content, locations, lines)?;
    text.task = item.checkbox();
    Some(text)
}

pub(crate) fn principal_span<'a>(item: &'a ListItem<'a>, description: bool) -> Option<Span<'a>> {
    if item.has_empty_principal_text() {
        return None;
    }
    let first = item.child_blocks().next()?;
    let Block::Simple(paragraph) = first else {
        return None;
    };
    if paragraph.style() != SimpleBlockStyle::Paragraph {
        return None;
    }

    let item_span = item.span();
    let content = paragraph.content().original();
    if description {
        // A description beginning on the next line can be folded into a
        // bare paragraph. One introduced by `+` keeps its own block wrapper.
        let boundary = first
            .span()
            .byte_offset()
            .checked_sub(item_span.byte_offset())?;
        if item_span
            .data()
            .get(..boundary)?
            .lines()
            .skip(1)
            .any(|line| line.trim() == "+")
        {
            return None;
        }
    } else if item.list_item_marker().span().line() != content.line() {
        return None;
    }

    Some(content)
}

fn text_at(span: Span<'_>, locations: &SourceLocations<'_>, lines: &[&str]) -> Option<Text> {
    text_at_range(span, locations.range(span)?, lines)
}

pub(crate) fn text_at_range(span: Span<'_>, range: LineRange, lines: &[&str]) -> Option<Text> {
    let mut original = lines.get(range.start - 1..range.end)?.iter().copied();
    let first = original.next()?;
    let (offset, _) = first.char_indices().nth(span.col().checked_sub(1)?)?;
    let prefix = first.get(..offset)?;
    let mut remaining = std::iter::once(first.get(offset..)?).chain(original);
    let mut suffix = "";
    let expected = span.data().lines().collect::<Vec<_>>().join("\n");
    for line in expected.split('\n') {
        if !suffix.is_empty() {
            return None;
        }
        suffix = remaining.next()?.strip_prefix(line)?;
    }
    if expected.is_empty() || remaining.next().is_some() {
        return None;
    }
    Some(Text {
        range,
        expected,
        prefix: prefix.to_string(),
        suffix: suffix.to_string(),
        task: None,
    })
}

pub(crate) fn matches_principal_item(source: &str, expected: &Text) -> bool {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    let locations = SourceLocations::new(&document, source);
    let plans = from_document(&document, &locations, source);
    plans
        .lists
        .values()
        .filter_map(|plan| match plan {
            Some(ListPlan::Bullets(items)) => Some(items),
            _ => None,
        })
        .flatten()
        .flatten()
        .filter(|text| *text == expected)
        .count()
        == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plans(source: &str) -> Plans {
        let document = asciidoc_html5::load(source);
        from_document(&document, &SourceLocations::new(&document, source), source)
    }

    #[test]
    fn isolates_explicit_ordered_item_text_and_retains_spacing() {
        let plans = plans("[start=3]\n3. Check the valve\n4.   Log the reading  \n");
        let Some(ListPlan::Bullets(items)) = plans.get(&1) else {
            panic!("expected a numbered list");
        };
        assert_eq!(items.len(), 2);
        let second = items[1].as_ref().unwrap();
        assert_eq!(second.range, LineRange::single(3));
        assert_eq!(second.prefix, "4.   ");
        assert_eq!(second.expected, "Log the reading");
        assert_eq!(second.suffix, "  ");
    }

    #[test]
    fn leaves_continuation_blocks_outside_the_principal_text_slice() {
        let plans = plans("* Review the handover\n+\nWrite any questions.\n* Sign the register\n");
        let Some(ListPlan::Bullets(items)) = plans.get(&1) else {
            panic!("expected a bulleted list");
        };
        let first = items[0].as_ref().unwrap();
        assert_eq!(first.range, LineRange::single(1));
        assert_eq!(first.expected, "Review the handover");
        assert_eq!(items[1].as_ref().unwrap().range, LineRange::single(4));
    }

    #[test]
    fn description_slots_follow_rendered_groups_and_unicode_columns() {
        let plans = plans(
            "Alias::\nBouée α:: Keeps boats afloat.\nCheck::\n+\nRecord the angle.\nTerm only::\n",
        );
        let Some(ListPlan::Description { groups, .. }) = plans.get(&1) else {
            panic!("expected a description list");
        };
        assert_eq!(groups.len(), 3);
        let body = groups[0].body.as_ref().unwrap();
        assert_eq!(body.range, LineRange::single(2));
        assert_eq!(body.prefix, "Bouée α:: ");
        assert_eq!(body.expected, "Keeps boats afloat.");
        assert!(groups[1].body.is_none());
    }

    #[test]
    fn maps_multiline_description_without_replacing_its_term() {
        let plans = plans("Fender::\nCushions the hull\nand protects the paint.\n");
        let Some(ListPlan::Description { groups, .. }) = plans.get(&1) else {
            panic!("expected a description list");
        };
        let body = groups[0].body.as_ref().unwrap();
        assert_eq!(body.range, LineRange { start: 2, end: 3 });
        assert_eq!(body.prefix, "");
        assert_eq!(body.expected, "Cushions the hull\nand protects the paint.");
    }

    #[test]
    fn maps_each_visible_term_including_grouped_and_trailing_terms() {
        let plans = plans("[.catalog]\nAlias::\nOfficial:: Explanation.\nTrailing term::\n");
        let Some(ListPlan::Description { groups, .. }) = plans.get(&1) else {
            panic!("expected a description list");
        };
        assert_eq!(
            groups
                .iter()
                .flat_map(|group| group.terms.iter().copied())
                .collect::<Vec<_>>(),
            [Some(2), Some(3), Some(4)]
        );
    }

    #[test]
    fn projects_both_terms_and_prefers_canvas_for_rich_content() {
        let plans = plans(
            "Alias::\nBefore **gauge** after link:https://example.invalid/guide[service guide]  ::  Keep *all* original definition bytes.  \n",
        );
        let alias = plans.description_term(1).unwrap();
        assert_eq!(alias.expected, "Alias");
        assert!(!alias.prefer_canvas);
        let term = plans.description_term(2).unwrap();
        assert_eq!(
            term.expected,
            "Before **gauge** after link:https://example.invalid/guide[service guide]  "
        );
        assert!(term.markup.is_some());
        assert!(term.prefer_canvas);
        let Some(ListPlan::Description { groups, .. }) = plans.get(&1) else {
            panic!("expected a description list");
        };
        assert_eq!(
            groups[0].body.as_ref().unwrap().expected,
            "Keep *all* original definition bytes."
        );
    }

    #[test]
    fn groups_questions_without_claiming_an_italic_answer_as_a_term() {
        let plans = plans("[qanda]\nFirst?::\nAlternate?:: *Answer.*\nOrphan?::\n");
        let Some(ListPlan::Description {
            groups, settings, ..
        }) = plans.get(&1)
        else {
            panic!("expected a question-and-answer list");
        };
        assert_eq!(
            settings.layout,
            crate::list_edit::DescriptionLayout::QuestionAndAnswer
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].terms, [Some(2), Some(3)]);
        assert_eq!(groups[0].body.as_ref().unwrap().expected, "*Answer.*");
        assert_eq!(groups[1].terms, [Some(4)]);
        assert!(!groups[1].has_description);
    }

    #[test]
    fn keeps_an_attached_block_outside_horizontal_principal_text() {
        let plans =
            plans("[horizontal]\nPart::\n+\n----\nKeep this block.\n----\nNext:: Description.\n");
        let Some(ListPlan::Description {
            groups, settings, ..
        }) = plans.get(&1)
        else {
            panic!("expected a horizontal description list");
        };
        assert_eq!(
            settings.layout,
            crate::list_edit::DescriptionLayout::Horizontal
        );
        assert_eq!(groups.len(), 2);
        assert!(groups[0].has_description);
        assert!(groups[0].body.is_none());
        assert_eq!(groups[1].body.as_ref().unwrap().range, LineRange::single(7));
    }

    #[test]
    fn there_is_no_writable_text_range_across_hidden_preprocessor_lines() {
        let plans =
            plans("* Check valve\nifdef::missing[]\nHidden body\nendif::[]\nRecord pressure.\n");
        let Some(ListPlan::Bullets(items)) = plans.get(&1) else {
            panic!("expected a bulleted list");
        };
        assert!(items[0].is_none());
    }
}
