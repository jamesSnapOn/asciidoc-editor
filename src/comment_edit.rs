//! Draft comments are edited through a source-backed form outside the canvas.

use crate::i18n::{tr, ui};
use std::{ops::Range, sync::LazyLock};

use asciidoc_parser::{
    HasSpan,
    blocks::{Block, ContentModel, FindBlocks, IsBlock},
};
use leptos::prelude::*;
use regex::Regex;

use crate::render::{SourceLocations, preview_options};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Line,
    Block,
}

#[derive(Clone, Debug)]
enum Syntax {
    Line,
    Fence(String),
    Paragraph,
}

#[derive(Clone)]
pub(crate) struct Comment {
    line: usize,
    span: Range<usize>,
    body: Range<usize>,
    text: String,
    context: String,
    ending: &'static str,
    syntax: Syntax,
}

pub(crate) enum Action {
    Insert(Style, String),
    InsertBefore(usize, Style, String),
    Edit(usize, String),
    Delete(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    After(usize),
    AfterListText(usize),
    BetweenAttachments(usize),
}

/// Place a note above the complete block including its title, anchor and
/// attributes. A line inside a listing or a table is never a block boundary.
pub(crate) fn before_block(source: &str, line: usize) -> Option<usize> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let locations = SourceLocations::new(&document, source);
    crate::block_edit::complete_block_range(&document, &locations, line)
        .ok()?
        .start
        .checked_sub(1)
}

/// Locate a nested position whose parsed source has an unambiguous owner.
pub(crate) fn nested_placement(
    source: &str,
    selected_line: usize,
) -> Option<(Placement, &'static str)> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let locations = SourceLocations::new(&document, source);
    let authored: Vec<_> = source.lines().collect();
    let mut list_placement = None;
    for container in document.descendant_blocks() {
        let Some(parent) = locations
            .range(container.span())
            .filter(|range| (range.start..=range.end).contains(&selected_line))
        else {
            continue;
        };
        if matches!(container, Block::ListItem(_)) {
            if let Some(after) = list_attachment_boundary(
                container,
                &locations,
                &authored,
                parent.start,
                selected_line,
            ) {
                list_placement = Some((
                    Placement::BetweenAttachments(after),
                    "Between this list attachment and the next",
                ));
            }
            continue;
        }
        if container.content_model() != ContentModel::Compound
            || !matches!(
                container,
                Block::CompoundDelimited(_) | Block::Admonition(_) | Block::Quote(_)
            )
        {
            continue;
        }
        let paragraph_end = container.child_blocks().find_map(|child| {
            let range = locations.range(child.span())?;
            (child.resolved_context().as_ref() == "paragraph"
                && parent.start < range.start
                && range.end < parent.end
                && (range.start..=range.end).contains(&selected_line))
            .then_some(range.end)
        });
        if let Some(end) = paragraph_end {
            return Some((
                Placement::After(end),
                "After the paragraph inside the block",
            ));
        }
    }
    list_placement
}

fn list_attachment_boundary(
    owner: &Block<'_>,
    locations: &SourceLocations<'_>,
    authored: &[&str],
    owner_line: usize,
    selected_line: usize,
) -> Option<usize> {
    let mut children = owner
        .child_blocks()
        .filter(|child| child.resolved_context().as_ref() != "comment");
    let current = children.find_map(|child| {
        if matches!(child, Block::List(_)) {
            return None;
        }
        let range = locations.range(child.span())?;
        (owner_line < range.start && (range.start..=range.end).contains(&selected_line))
            .then_some(range)
    })?;
    let next = locations.range(children.next()?.span())?;
    crate::list_edit::attachment_connector(authored, current.start)?;
    // The following connector belongs to the next visible child. Insert
    // immediately before it, after any existing notes at the same boundary.
    let connector = crate::list_edit::attachment_connector(authored, next.start)?;
    (current.end <= connector).then_some(connector)
}

struct Line<'a> {
    raw: &'a str,
    text: &'a str,
    offset: usize,
}

impl Line<'_> {
    fn end(&self) -> usize {
        self.offset + self.raw.len()
    }

    fn ending(&self) -> Option<&'static str> {
        if self.raw.ends_with("\r\n") {
            Some("\r\n")
        } else if self.raw.ends_with('\n') {
            Some("\n")
        } else {
            None
        }
    }
}

fn lines(source: &str) -> Vec<Line<'_>> {
    let mut offset = 0;
    source
        .split_inclusive('\n')
        .map(|raw| {
            let line = Line {
                raw,
                text: raw.trim_end_matches(['\r', '\n']),
                offset,
            };
            offset += raw.len();
            line
        })
        .collect()
}

fn line_comment(text: &str) -> Option<&str> {
    text.strip_prefix("//")
        .filter(|text| !text.starts_with('/'))
}

pub(crate) fn include_marker(text: &str) -> bool {
    static TAG_DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:tag|end)::\S+?\[\]").expect("valid include tag directive")
    });
    // Include filtering also accepts markers wrapped in another language's
    // comments, or followed by a description on the same line.
    text.contains("::")
        && text.contains("[]")
        && TAG_DIRECTIVE
            .find_iter(text)
            .any(|marker| matches!(text.as_bytes().get(marker.end()), None | Some(b' ' | b'\r')))
}

fn block_fence(text: &str) -> Option<&str> {
    (text.len() >= 4 && text.bytes().all(|byte| byte == b'/')).then_some(text)
}

fn comment_style(text: &str) -> bool {
    text.strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'))
        .and_then(|attributes| attributes.split([',', '.', '#', '%']).next())
        .is_some_and(|style| style.trim_matches([' ', '\t', '\'', '"']) == "comment")
}

fn sole_text(text: &str) -> String {
    text.chars().take(80).collect()
}

pub(crate) fn read(source: &str) -> Vec<Comment> {
    let options = preview_options().source_locations(false);
    let parsed = asciidoc_html5::load_with(source, &options);
    let locations = SourceLocations::new(&parsed, source);
    let lines = lines(source);
    let attached = parsed
        .descendant_blocks()
        .filter(|block| matches!(block, Block::ListItem(_)))
        .flat_map(FindBlocks::child_blocks)
        .filter(|block| block.resolved_context().as_ref() == "comment")
        .filter_map(|block| locations.range(block.span()))
        .collect::<Vec<_>>();
    let mut active = vec![false; lines.len()];
    for (index, _) in parsed.span().data().lines().enumerate() {
        if let Some(line) = locations.line(index + 1) {
            active[line - 1] = true;
        }
    }
    for block in parsed.descendant_blocks() {
        if block.resolved_context().as_ref() != "comment"
            && matches!(
                block.content_model(),
                ContentModel::Raw | ContentModel::Verbatim
            )
            && let Some(range) = locations.range(block.span())
        {
            active[range.start - 1..range.end].fill(false);
        }
    }

    let mut comments = Vec::new();
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        if !active[index] {
            index += 1;
            continue;
        }
        let start = index;
        let ending = line.ending().unwrap_or("\n");
        let (body, syntax, end) = if let Some(text) = line_comment(line.text) {
            if text.trim().is_empty() || include_marker(text) {
                index += 1;
                continue;
            }
            let text = text.trim_start_matches([' ', '\t']);
            let end = line.offset + line.text.len();
            (end - text.len()..end, Syntax::Line, index)
        } else if let Some(fence) = block_fence(line.text.trim_end()) {
            let Some(close) = closing_line(&lines, &active, index + 1, fence) else {
                break;
            };
            (
                line.end()..lines[close].offset,
                Syntax::Fence(fence.into()),
                close,
            )
        } else if comment_style(line.text)
            && let Some(next) = lines.get(index + 1)
        {
            if next.text.trim_end() == "--" {
                let Some(close) = closing_line(&lines, &active, index + 2, "--") else {
                    break;
                };
                (
                    next.end()..lines[close].offset,
                    Syntax::Fence("--".into()),
                    close,
                )
            } else {
                let count = lines[index + 1..]
                    .iter()
                    .zip(&active[index + 1..])
                    .take_while(|(line, active)| **active && !line.text.trim().is_empty())
                    .count();
                if count == 0 {
                    index += 1;
                    continue;
                }
                let end = index + count;
                (next.offset..lines[end].end(), Syntax::Paragraph, end)
            }
        } else {
            index += 1;
            continue;
        };
        index = end + 1;
        let delete_from = if matches!(syntax, Syntax::Fence(_))
            && attached
                .iter()
                .any(|range| range.start == start + 1 && range.end == end + 1)
            && let Some(connector) = start.checked_sub(1).and_then(|index| lines.get(index))
            && connector.text.trim() == "+"
        {
            // This continuation belongs to the note as a direct list child.
            // Its successors retain their own continuation lines.
            connector.offset
        } else {
            line.offset
        };
        let span = delete_from..lines[end].end();
        let raw_body = &source[body.clone()];
        if protected_markers(raw_body).next().is_some() {
            continue;
        }
        let text = raw_body
            .strip_suffix(ending)
            .unwrap_or(raw_body)
            .replace("\r\n", "\n");
        let context = lines[..start]
            .iter()
            .rev()
            .chain(lines[end + 1..].iter())
            .map(|line| line.text.trim())
            .find(|line| line.chars().next().is_some_and(char::is_alphanumeric))
            .map_or_else(String::new, sole_text);
        comments.push(Comment {
            line: start + 1,
            span,
            body,
            text,
            context,
            ending,
            syntax,
        });
    }

    if comments.is_empty() {
        return comments;
    }
    // Text in a paragraph or table cell can resemble a comment. A content-only
    // probe verifies that every listed span is hidden in the parsed document.
    let html = asciidoc_html5::convert_document_with(&parsed, &options);
    let probe = |comment: &Comment| {
        format!(
            "Draft comment review probe.{}",
            body_ending(source, comment)
        )
    };
    let mut candidate = source.to_owned();
    for comment in comments.iter().rev() {
        candidate.replace_range(comment.body.clone(), &probe(comment));
    }
    if asciidoc_html5::convert_with(&candidate, &options) == html {
        return comments;
    }
    comments
        .into_iter()
        .filter(|comment| {
            let mut candidate = source.to_owned();
            candidate.replace_range(comment.body.clone(), &probe(comment));
            asciidoc_html5::convert_with(&candidate, &options) == html
        })
        .collect()
}

fn closing_line(lines: &[Line<'_>], active: &[bool], start: usize, fence: &str) -> Option<usize> {
    lines[start..]
        .iter()
        .zip(&active[start..])
        .take_while(|(_, active)| **active)
        .position(|(line, _)| line.text.trim_end() == fence)
        .map(|offset| start + offset)
}

fn protected_markers(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter(|line| include_marker(line))
}

fn body_ending(source: &str, comment: &Comment) -> &'static str {
    if source[comment.body.clone()].ends_with('\n') || matches!(comment.syntax, Syntax::Fence(_)) {
        comment.ending
    } else {
        ""
    }
}

pub(crate) fn apply(
    source: &str,
    comments: &[Comment],
    placement: Option<Placement>,
    action: Action,
) -> Result<String, String> {
    let mut candidate = source.to_owned();
    let before = match &action {
        Action::InsertBefore(index, _, _) => Some(*index),
        _ => None,
    };
    match action {
        Action::Insert(style, text) | Action::InsertBefore(_, style, text) => {
            let text = clean_text(&text)?;
            let lines = lines(source);
            let (index, continued) = match (before, placement) {
                (Some(index), _) => (index, false),
                (_, Some(Placement::After(line))) => (line, false),
                (_, Some(Placement::AfterListText(line))) => (line, true),
                (_, Some(Placement::BetweenAttachments(line))) => {
                    if lines.get(line).is_none_or(|line| line.text.trim() != "+") {
                        return Err("The insertion point changed. Reopen Review comments.".into());
                    }
                    (line, true)
                }
                (_, None) => (lines.len(), false),
            };
            let Some((offset, previous)) = index
                .checked_sub(1)
                .and_then(|index| lines.get(index))
                .map(|line| (line.end(), Some(line)))
                .or_else(|| (index == 0).then_some((0, None)))
            else {
                return Err("The insertion point changed. Reopen Review comments.".into());
            };
            let ending = previous
                .and_then(Line::ending)
                .or_else(|| lines.iter().rev().find_map(Line::ending))
                .unwrap_or("\n");
            let at_end = offset == source.len();
            let had_ending = source.ends_with('\n');
            let mut inserted = String::new();
            if let Some(previous) = previous
                && !previous.raw.ends_with('\n')
            {
                inserted.push_str(ending);
            }
            match style {
                Style::Line => {
                    validate_line(&text)?;
                    inserted.push_str("// ");
                    inserted.push_str(&text);
                }
                Style::Block => {
                    if continued {
                        inserted.push('+');
                        inserted.push_str(ending);
                    } else if before.is_none()
                        && previous.is_some_and(|line| !line.text.trim().is_empty())
                    {
                        inserted.push_str(ending);
                    }
                    let mut fence = "////".to_owned();
                    while text.lines().any(|line| line.trim_end() == fence) {
                        fence.push('/');
                    }
                    inserted.push_str(&format!(
                        "{fence}{ending}{}{ending}{fence}",
                        text.replace('\n', ending)
                    ));
                }
            }
            if !at_end || had_ending {
                inserted.push_str(ending);
            }
            if style == Style::Block
                && !continued
                && before.is_none()
                && !at_end
                && !lines[index].text.trim().is_empty()
            {
                inserted.push_str(ending);
            }
            candidate.insert_str(offset, &inserted);
        }
        Action::Edit(index, text) => {
            let comment = comments.get(index).ok_or("Choose a comment first.")?;
            let normalized = text.replace("\r\n", "\n");
            if normalized == comment.text {
                return Ok(candidate);
            }
            let text = clean_text(&normalized)?;
            match &comment.syntax {
                Syntax::Line => validate_line(&text)?,
                Syntax::Paragraph if text.lines().any(|line| line.trim().is_empty()) => {
                    return Err("This comment is a single paragraph. Remove any empty lines or add a new block comment.".into());
                }
                Syntax::Fence(fence) if text.lines().any(|line| line.trim_end() == fence) => {
                    return Err(
                        "Add text to the line that matches this comment’s closing marker.".into(),
                    );
                }
                _ => {}
            }
            candidate.replace_range(
                comment.body.clone(),
                &format!(
                    "{}{}",
                    text.replace('\n', comment.ending),
                    body_ending(source, comment)
                ),
            );
        }
        Action::Delete(index) => {
            let comment = comments.get(index).ok_or("Choose a comment first.")?;
            candidate.replace_range(comment.span.clone(), "");
        }
    }
    let options = preview_options().source_locations(false);
    if protected_markers(source).ne(protected_markers(&candidate))
        || asciidoc_html5::convert_with(source, &options)
            != asciidoc_html5::convert_with(&candidate, &options)
    {
        return Err("That change would affect the published content. Try writing the comment at another block boundary.".into());
    }
    Ok(candidate)
}

fn clean_text(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return Err("Enter a comment before saving.".into());
    }
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
    {
        return Err("Remove the unsupported control character from the comment.".into());
    }
    Ok(text)
}

fn validate_line(text: &str) -> Result<(), String> {
    if text.contains('\n') {
        return Err("Use a block comment for text on more than one line.".into());
    }
    if include_marker(text) {
        return Err("This text marks an include boundary. Enter a comment for the writer.".into());
    }
    Ok(())
}

pub(crate) fn retained_focus(previous: &str, updated: &str, line: usize) -> Option<usize> {
    let unchanged_prefix = previous
        .lines()
        .zip(updated.lines())
        .take_while(|(a, b)| a == b)
        .count();
    if line <= unchanged_prefix {
        return Some(line);
    }
    let unchanged_suffix = previous
        .lines()
        .rev()
        .zip(updated.lines().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let from_end = previous.lines().count().checked_sub(line)?;
    if from_end < unchanged_suffix {
        updated.lines().count().checked_sub(from_end)
    } else {
        None
    }
}

#[component]
pub(crate) fn ReviewCommentsPanel(
    comments: Vec<Comment>,
    placement: &'static str,
    before: Option<usize>,
    file: Option<String>,
    apply: Callback<Action, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let selected = RwSignal::new(None::<usize>);
    let place_before = RwSignal::new(false);
    let style = RwSignal::new(Style::Line);
    let text = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let commit = move |action| {
        if let Err(message) = apply.run(action) {
            error.set(Some(message));
        }
    };
    let comments = comments
        .into_iter()
        .enumerate()
        .map(|(index, comment)| {
            let preview = comment
                .text
                .lines()
                .find(|line| !line.trim().is_empty())
                .map_or_else(|| "Empty block comment".into(), sole_text);
            let title = if comment.context.is_empty() {
                format!("Line {}", comment.line)
            } else {
                format!("Near {} · line {}", comment.context, comment.line)
            };
            let content = comment.text;
            view! {
                <button type="button" class="button" title=title.clone() aria-description=title
                    class:active=move || selected.get() == Some(index)
                    on:click=move |_| {
                        selected.set(Some(index));
                        text.set(content.clone());
                        error.set(None);
                    }>{preview}</button>
            }
        })
        .collect_view();
    view! {
        <form class="panel comment-panel" aria-label=tr("Review comments") node_ref=crate::authoring_panel::focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                let text = text.get_untracked();
                match selected.get_untracked() {
                    Some(index) => commit(Action::Edit(index, text)),
                    None => commit(match before.filter(|_| place_before.get_untracked()) {
                        Some(index) => Action::InsertBefore(index, style.get_untracked(), text),
                        None => Action::Insert(style.get_untracked(), text),
                    }),
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            {file.map(|path| view! { <span class="image-position">{tr("File: ")}{path}</span> })}
            <div class="comment-choices" role="group" aria-label=tr("Existing comments")>{comments}</div>
            <Show when=move || selected.with(Option::is_some)>
                <button type="button" class="button" on:click=move |_| {
                    selected.set(None);
                    text.set(String::new());
                    error.set(None);
                }>{tr("New comment")}</button>
            </Show>
            <Show when=move || selected.with(Option::is_none)>
                <Show when=move || !place_before.get()>
                    <span class="image-position">{ui(placement)}</span>
                </Show>
                {before.map(|_| view! {
                    <label class="table-option">
                        <input type="checkbox" prop:checked=place_before
                            on:change=move |event| place_before.set(event_target_checked(&event)) />
                        {tr("Place before this block")}
                    </label>
                })}
                <label>{tr("Comment style")}
                    <select aria-label=tr("Comment style") on:change=move |event| {
                        style.set(if event_target_value(&event) == "block" { Style::Block } else { Style::Line });
                    }>
                        <option value="line" selected=move || style.get() == Style::Line>{tr("Line comment")}</option>
                        <option value="block" selected=move || style.get() == Style::Block>{tr("Block comment")}</option>
                    </select>
                </label>
            </Show>
            <label>{tr("Comment text")}
                <textarea rows="3" cols="35" data-panel-focus="" prop:value=move || text.get()
                    on:input=move |event| { text.set(event_target_value(&event)); error.set(None); }></textarea>
            </label>
            <button type="submit" class="button">{tr("Save comment")}</button>
            <Show when=move || selected.with(Option::is_some)>
                <button type="button" class="button danger" on:click=move |_| {
                    if let Some(index) = selected.get_untracked() { commit(Action::Delete(index)); }
                }>{tr("Delete comment")}</button>
            </Show>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_writable_comments_outside_code_and_tag_boundaries() {
        let source = "= Document\n// Title note\n\nBody text.\n\n// A note\n\n/////\nOne line\n// not a separate note\n/////\n\n[comment]\n--\nOpen comment\n--\n\n[comment]\nParagraph comment\n\n----\n// Source code\n----\n\n// tag::example[]\nRemember the context.\n// end::example[]\n";
        let comments = read(source);
        assert_eq!(
            comments
                .iter()
                .map(|comment| comment.text.as_str())
                .collect::<Vec<_>>(),
            [
                "Title note",
                "A note",
                "One line\n// not a separate note",
                "Open comment",
                "Paragraph comment"
            ]
        );
    }

    #[test]
    fn edits_exact_crlf_ranges_and_moves_focus_with_following_text() {
        let source = "= Document\r\n\r\n/////\r\nEarlier note\r\n/////\r\n\r\nRead this.\r\n";
        let comments = read(source);
        assert_eq!(comments.len(), 1);
        let updated = apply(
            source,
            &comments,
            None,
            Action::Edit(0, "Writer note\n\nSecond line".into()),
        )
        .unwrap();
        assert_eq!(
            updated,
            source.replace("Earlier note", "Writer note\r\n\r\nSecond line")
        );
        assert_eq!(retained_focus(source, &updated, 7), Some(9));
        let deleted = apply(&updated, &read(&updated), None, Action::Delete(0)).unwrap();
        assert_eq!(deleted, "= Document\r\n\r\n\r\nRead this.\r\n");
    }

    #[test]
    fn adds_comments_at_a_block_boundary_and_before_the_existing_next_line() {
        let source = "= Document\r\n\r\nFirst block.\r\n\r\nLast block.";
        let comment = apply(
            source,
            &[],
            Some(Placement::After(3)),
            Action::Insert(Style::Line, "Draft".into()),
        )
        .unwrap();
        assert_eq!(
            comment,
            "= Document\r\n\r\nFirst block.\r\n// Draft\r\n\r\nLast block."
        );
        let comment = apply(
            source,
            &[],
            None,
            Action::Insert(Style::Block, "A note\n////\nSecond paragraph".into()),
        )
        .unwrap();
        assert_eq!(
            comment,
            "= Document\r\n\r\nFirst block.\r\n\r\nLast block.\r\n\r\n/////\r\nA note\r\n////\r\nSecond paragraph\r\n/////"
        );
    }

    #[test]
    fn inserts_before_the_complete_block_or_after_the_selected_items_own_text() {
        let body = "= Manual\r\n\r\nIntro.\r\n\r\n[#check]\r\n.Readings\r\nUse the dial.\r\n";
        assert_eq!(before_block(body, 7), Some(4));
        let items = "* Start\r\n** Check the dial.\r\n+\r\nRecord the result.\r\n** Store the reading.\r\n* End\r\n";
        for (style, syntax) in [
            (Style::Line, "// Draft\r\n"),
            (Style::Block, "////\r\nDraft\r\n////\r\n"),
        ] {
            let added = apply(
                body,
                &[],
                None,
                Action::InsertBefore(4, style, "Draft".into()),
            )
            .unwrap();
            assert_eq!(
                added,
                body.replace("[#check]", &format!("{syntax}[#check]"))
            );
            assert_eq!(
                apply(&added, &read(&added), None, Action::Delete(0)).unwrap(),
                body
            );
            let added = apply(
                items,
                &[],
                Some(Placement::AfterListText(2)),
                Action::Insert(style, "Draft".into()),
            )
            .unwrap();
            let connector = if style == Style::Block { "+\r\n" } else { "" };
            assert_eq!(
                added,
                items.replace("dial.\r\n", &format!("dial.\r\n{connector}{syntax}"))
            );
            assert_eq!(
                apply(&added, &read(&added), None, Action::Delete(0)).unwrap(),
                items
            );
        }
    }

    #[test]
    fn places_both_note_styles_after_a_paragraph_inside_a_compound_list_attachment() {
        let source = [
            "= Guide",
            "",
            "* Validate the device.",
            "+",
            ".Calibration checklist",
            "====",
            "Confirm the first setting.",
            "",
            "Confirm the second setting.",
            "====",
            "+",
            "Record the completed checks.",
            "* Return the device.",
            "",
        ]
        .join("\r\n");
        let placement = |line| nested_placement(&source, line).map(|(placement, _)| placement);
        let after = placement(7);
        assert_eq!(after, Some(Placement::After(7)));
        assert_eq!(placement(9), Some(Placement::After(9)));
        assert_eq!(placement(12), None);
        for (style, text, syntax) in [
            (Style::Line, "Draft", "// Draft\r\n"),
            (
                Style::Block,
                "Draft\nDetails",
                "\r\n////\r\nDraft\r\nDetails\r\n////\r\n",
            ),
        ] {
            let added = apply(&source, &[], after, Action::Insert(style, text.into())).unwrap();
            assert_eq!(
                added,
                source.replace(
                    "Confirm the first setting.\r\n",
                    &format!("Confirm the first setting.\r\n{syntax}")
                )
            );
            let notes = read(&added);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].text, text);
        }
    }

    #[test]
    fn keeps_both_nested_attachments_and_deletes_only_the_notes_connector() {
        let source = [
            "= Guide",
            "",
            "* Inspect the instrument.",
            "** Test the display.",
            "+",
            "Read the first attachment.",
            "+",
            "Read the second attachment.",
            "** Check the reset switch.",
            "* Put the instrument away.",
            "",
        ]
        .join("\r\n");
        let placement = |line| nested_placement(&source, line).map(|(placement, _)| placement);
        assert_eq!(placement(4), None);
        assert_eq!(placement(6), Some(Placement::BetweenAttachments(6)));
        assert_eq!(placement(8), None);
        for (style, text, syntax) in [
            (Style::Line, "Draft", "// Draft\r\n"),
            (
                Style::Block,
                "Draft\nDetails",
                "+\r\n////\r\nDraft\r\nDetails\r\n////\r\n",
            ),
        ] {
            let added = apply(
                &source,
                &[],
                placement(6),
                Action::Insert(style, text.into()),
            )
            .unwrap();
            assert_eq!(
                added,
                source.replace(
                    "Read the first attachment.\r\n",
                    &format!("Read the first attachment.\r\n{syntax}")
                )
            );
            let notes = read(&added);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].text, text);
            let revised = apply(&added, &notes, None, Action::Edit(0, "Revised".into())).unwrap();
            assert_eq!(
                apply(&revised, &read(&revised), None, Action::Delete(0)).unwrap(),
                source
            );
        }

        // A visible listing inside the first attachment owns its closing
        // delimiter. When another note already precedes the second attachment,
        // keep both note connectors independent and leave all code untouched.
        let listing = source.replace(
            "Read the first attachment.\r\n",
            "[source,text]\r\n----\r\nRead the first attachment.\r\n----\r\n",
        );
        let place = |text: &str| nested_placement(text, 8).map(|(placement, _)| placement);
        assert_eq!(place(&listing), Some(Placement::BetweenAttachments(9)));
        let insert = |source: &str, text: &str| {
            apply(
                source,
                &[],
                place(source),
                Action::Insert(Style::Block, text.into()),
            )
            .unwrap()
        };
        let first = insert(&listing, "First note");
        let both = insert(&first, "Second note");
        let notes = read(&both);
        assert_eq!(notes.len(), 2);
        assert_eq!(
            apply(&both, &notes, None, Action::Delete(0)).unwrap(),
            insert(&listing, "Second note")
        );
    }

    #[test]
    fn refuses_edits_that_turn_comment_text_into_visible_content() {
        let source = "= Document\n\n----\nCode block\n----\n";
        let result = apply(
            source,
            &[],
            Some(Placement::After(4)),
            Action::Insert(Style::Line, "Would appear in listing".into()),
        );
        assert!(result.is_err());
        assert!(
            apply(
                source,
                &[],
                None,
                Action::Insert(Style::Line, "tag::example[]".into())
            )
            .is_err()
        );
    }

    #[test]
    fn protects_tag_boundaries_with_other_comment_prefixes_and_trailing_text() {
        let source = "= Document\n\n// tag::example[] description\n\nVisible.\n\n////\n<!-- end::example[] -->\n////\n\n// This is an ordinary note.\n";
        let comments = read(source);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].text, "This is an ordinary note.");
        assert!(
            apply(
                source,
                &comments,
                None,
                Action::Edit(0, "Use tag::other[] next time.".into())
            )
            .is_err()
        );
        assert!(
            apply(
                source,
                &comments,
                None,
                Action::Insert(Style::Block, "<!-- end::other[] -->".into())
            )
            .is_err()
        );
        assert!(!include_marker("Look out for tag::example[]suffix"));
    }
}
