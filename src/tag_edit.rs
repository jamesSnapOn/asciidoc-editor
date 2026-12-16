//! Source-backed operations on named regions used by include filters.

use crate::i18n::tr;
use leptos::{html, prelude::*};
use web_sys::KeyboardEvent;

use crate::{
    block_edit,
    conditional_edit::{with_enclosing_condition, wrap_lines},
    include_edit::{selectable_tag_name, tag_marker},
    render::{SourceLocations, canvas_document_html, preview_options},
    section_edit,
    source::LineRange,
};

pub(crate) struct Region {
    blocks: LineRange,
    focus: usize,
    existing: Option<String>,
}

impl Region {
    pub(crate) fn read(source: &str, first: usize, last: Option<usize>) -> Result<Self, String> {
        let projected = source_for_mapping(source);
        let document = asciidoc_html5::load_with(&projected, &preview_options());
        let locations = SourceLocations::new(&document, &projected);
        let blocks = if let Some(last) = last {
            block_edit::sibling_block_range(&document, &locations, &projected, first, Some(last))?.0
        } else {
            let block = block_edit::complete_block_range(&document, &locations, first)?;
            with_enclosing_condition(source, block)
        };
        Self::from_blocks(source, blocks, first)
    }

    pub(crate) fn read_section(source: &str, heading: usize) -> Result<Self, String> {
        let blocks = section_edit::complete_section_range(&source_for_mapping(source), heading)
            .ok_or("The complete section could not be located in this file.")?;
        let blocks = with_enclosing_condition(source, blocks);
        Self::from_blocks(source, blocks, heading)
    }

    fn from_blocks(source: &str, blocks: LineRange, first: usize) -> Result<Self, String> {
        let lines: Vec<_> = source.split_inclusive('\n').collect();
        let interior = lines
            .get(blocks.start - 1..blocks.end)
            .ok_or("Could not identify all the original lines of the selected content.")?;
        let mut nested = Vec::new();
        for line in interior {
            if let Some((opening, marker)) = tag_marker(line) {
                if opening {
                    nested.push(marker.as_str());
                } else if nested.pop() != Some(marker.as_str()) {
                    return Err("The selection cuts through an existing reuse tag.".into());
                }
            }
        }
        if !nested.is_empty() {
            return Err("The selection cuts through an existing reuse tag.".into());
        }
        let existing = blocks.start.checked_sub(2).and_then(|index| {
            let (opening, _) = directive(lines.get(index)?, "tag")?;
            let (closing, _) = directive(lines.get(blocks.end)?, "end")?;
            (opening == closing
                && !interior.iter().any(|line| {
                    tag_marker(line).is_some_and(|(start, name)| start && name.as_str() == opening)
                }))
            .then(|| opening.to_owned())
        });
        Ok(Self {
            blocks,
            focus: first,
            existing,
        })
    }

    pub(crate) fn name(&self) -> Option<&str> {
        self.existing.as_deref()
    }

    pub(crate) fn apply(
        &self,
        source: &str,
        name: Option<&str>,
    ) -> Result<(String, usize), String> {
        if name == self.name() {
            return Ok((source.to_owned(), self.focus));
        }
        if let Some(name) = name
            && !selectable_tag_name(name)
        {
            return Err(
                "Enter a tag name without spaces, attribute references, or filter punctuation."
                    .into(),
            );
        }
        let lines: Vec<_> = source.split_inclusive('\n').collect();
        let (updated, focus) = if let Some(old) = self.name() {
            let start = self.blocks.start - 2;
            let end = self.blocks.end;
            let mut updated = lines[..start].concat();
            if let Some(name) = name {
                let (_, left) =
                    directive(lines[start], "tag").ok_or("The starting marker changed.")?;
                let (_, right) =
                    directive(lines[end], "end").ok_or("The ending marker changed.")?;
                updated.push_str(&lines[start][..left]);
                updated.push_str(name);
                updated.push_str(&lines[start][left + old.len()..]);
                updated.extend(lines[start + 1..end].iter().copied());
                updated.push_str(&lines[end][..right]);
                updated.push_str(name);
                updated.push_str(&lines[end][right + old.len()..]);
                updated.extend(lines[end + 1..].iter().copied());
                (updated, self.focus)
            } else {
                updated.extend(lines[start + 1..end].iter().copied());
                if end + 1 == lines.len() && !lines[end].ends_with('\n') {
                    updated.pop();
                    if updated.ends_with('\r') {
                        updated.pop();
                    }
                }
                updated.extend(lines[end + 1..].iter().copied());
                (updated, self.focus - 1)
            }
        } else {
            let name = name.ok_or("Enter a tag name.")?;
            let updated = wrap_lines(
                &lines,
                self.blocks,
                &format!("// tag::{name}[]"),
                &format!("// end::{name}[]"),
            );
            (updated, self.focus + 1)
        };
        if !same_layout(source, &updated) {
            return Err("This selection cannot be tagged without changing its layout. Choose complete blocks.".into());
        }
        Ok((updated, focus))
    }
}

fn source_for_mapping(source: &str) -> std::borrow::Cow<'_, str> {
    let lines = || source.split_inclusive('\n');
    let marker = |line: &str| directive(line, "tag").is_some() || directive(line, "end").is_some();
    if !lines().any(marker) {
        return source.into();
    }
    // Comment lines can be inside the parser's paragraph span. Substitute
    // blank lines for hidden markers so the mapped range ends at the text.
    let projected: String = lines()
        .map(|line| {
            if marker(line) {
                &line[line.trim_end_matches(['\r', '\n']).len()..]
            } else {
                line
            }
        })
        .collect();
    if same_layout(source, &projected) {
        projected.into()
    } else {
        source.into()
    }
}

fn same_layout(first: &str, second: &str) -> bool {
    let options = preview_options().source_locations(false);
    let html =
        |source| canvas_document_html(&asciidoc_html5::load_with(source, &options), &options);
    html(first) == html(second)
}

fn directive<'a>(line: &'a str, kind: &str) -> Option<(&'a str, usize)> {
    let tail = line.strip_prefix("//")?.trim_start_matches([' ', '\t']);
    let tail = tail.strip_prefix(kind)?.strip_prefix("::")?;
    let (_, marker) = tag_marker(line)?;
    (marker.start() == line.len() - tail.len()).then(|| (marker.as_str(), marker.start()))
}

#[component]
pub(crate) fn TagPanel(
    initial: Option<String>,
    apply: Callback<Option<String>, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let editing = initial.is_some();
    let title = if editing {
        "Edit reuse tag"
    } else {
        "Tag content"
    };
    let field = NodeRef::<html::Input>::new();
    let name = RwSignal::new(initial.unwrap_or_default());
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        if let Some(input) = field.get() {
            let _ = input.focus();
        }
    });
    let submit = move |name| match apply.run(name) {
        Ok(()) => cancel.run(()),
        Err(message) => error.set(Some(message)),
    };
    view! {
        <form class="panel image-panel" aria-label=tr(title)
            on:submit=move |event| {
                event.prevent_default();
                submit(Some(name.get_untracked()));
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <label>
                {tr("Tag name")}
                <input node_ref=field prop:value=move || name.get() required
                    on:input=move |event| name.set(event_target_value(&event)) />
            </label>
            <button type="submit" class="button">
                {tr(if editing { "Apply tag changes" } else { "Add reuse tag" })}
            </button>
            {editing.then(|| view! {
                <button type="button" class="button danger" on:click=move |_| submit(None)>
                    {tr("Remove reuse tag")}
                </button>
            })}
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <span role="alert">{crate::i18n::ui(message)}</span> })}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_a_complete_group_with_original_metadata_and_line_endings() {
        let source = "= Manual\r\n\r\nOutside.\r\n\r\n.Example title\r\n[#steps]\r\nFirst *step*.\r\n\r\nSecond step.\r\n\r\nAfter.";
        let region = Region::read(source, 7, Some(9)).unwrap();
        assert_eq!(region.name(), None);
        let (tagged, caret) = region.apply(source, Some("installation.v2")).unwrap();
        let expected = source
            .replace(
                ".Example title",
                "// tag::installation.v2[]\r\n.Example title",
            )
            .replace(
                "Second step.\r\n",
                "Second step.\r\n// end::installation.v2[]\r\n",
            );
        assert_eq!(tagged, expected);
        assert_eq!(caret, 8);
        let reopened = Region::read(&tagged, caret, Some(10)).unwrap();
        assert_eq!(reopened.name(), Some("installation.v2"));
        let (renamed, caret) = reopened.apply(&tagged, Some("réglage-a")).unwrap();
        assert_eq!(renamed, tagged.replace("installation.v2", "réglage-a"));
        let reopened = Region::read(&renamed, caret, Some(10)).unwrap();
        assert_eq!(reopened.apply(&renamed, None).unwrap(), (source.into(), 7));
    }

    #[test]
    fn preserves_no_final_newline_and_surrounding_tags() {
        let source = "= Manual\n\n// tag::outer[]\nFirst.\n\nLast.\n// end::outer[]\n\nAnother.";
        let (tagged, caret) = Region::read(source, 9, None)
            .unwrap()
            .apply(source, Some("appendix"))
            .unwrap();
        assert_eq!(
            tagged,
            source.replace(
                "Another.",
                "// tag::appendix[]\nAnother.\n// end::appendix[]"
            )
        );
        let reopened = Region::read(&tagged, caret, None).unwrap();
        assert_eq!(reopened.apply(&tagged, None).unwrap(), (source.into(), 9));
    }

    #[test]
    fn preserves_suffix_on_an_imported_boundary_and_rejects_filter_syntax() {
        let source = "= Manual\n\n// tag::published[]  owner note\nRelease instructions.\n// end::published[]  end note\n";
        let region = Region::read(source, 4, None).unwrap();
        assert_eq!(region.name(), Some("published"));
        assert_eq!(
            region.apply(source, Some("released")).unwrap().0,
            source.replace("published", "released")
        );
        for filter in ["*", "**", "!draft", "x;y", "x,y", "x y", "{tag}"] {
            assert!(region.apply(source, Some(filter)).is_err(), "{filter}");
        }
    }

    #[test]
    fn tags_a_section_and_all_its_children() {
        let source = "= Manual\n\n[#startup]\n== Start *here*\n\nFirst step.\n\n=== Adjustment\n\nTighten the housing.\n\n== Inspection\n\nKeep this independent.\n";
        let region = Region::read_section(source, 4).unwrap();
        let (tagged, caret) = region.apply(source, Some("startup")).unwrap();
        let expected = source
            .replace("[#startup]", "// tag::startup[]\n[#startup]")
            .replace(
                "Tighten the housing.\n",
                "Tighten the housing.\n// end::startup[]\n",
            );
        assert_eq!(tagged, expected);
        assert_eq!(caret, 5);
        let reopened = Region::read_section(&tagged, caret).unwrap();
        assert_eq!(reopened.name(), Some("startup"));
        assert_eq!(reopened.apply(&tagged, None).unwrap(), (source.into(), 4));
    }
}
