//! Native disclosures keep the toolbar's actual buttons and their shortcuts.
//! A pointer can use them without moving the caret out of the editor iframe.
use leptos::{html, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, KeyboardEvent, MouseEvent};

pub(crate) type Bar = NodeRef<html::Div>;

fn element(event: &web_sys::Event) -> Option<Element> {
    event.target()?.dyn_into().ok()
}

fn dismiss(bar: Bar, keep: Option<&Element>, focus: bool) -> bool {
    let Some(bar) = bar.try_get_untracked().flatten() else {
        return false;
    };
    let Ok(items) = bar.query_selector_all("details.command-menu[open]") else {
        return false;
    };
    for i in 0..items.length() {
        let Some(node) = items.item(i) else { continue };
        let details = node.unchecked_into::<Element>();
        if keep == Some(&details) {
            continue;
        }
        let _ = details.remove_attribute("open");
        if focus && let Ok(Some(label)) = details.query_selector("summary") {
            let _ = label.unchecked_into::<HtmlElement>().focus();
        }
    }
    items.length() > 0
}

pub(crate) fn attach(bar: Bar) {
    // Listen outside this mount too. Other editors only close their own menus.
    let outside = window_event_listener(leptos::ev::mousedown, move |event| {
        if let Some(target) = element(&event)
            && bar
                .try_get_untracked()
                .flatten()
                .is_some_and(|host| !host.contains(Some(&target)))
        {
            dismiss(bar, None, false);
        }
    });
    // Tab can leave an open disclosure without sending a pointer event.
    let tab = window_event_listener(leptos::ev::focusin, move |event| {
        let keep = element(&event).and_then(|el| el.closest(".command-menu").ok().flatten());
        dismiss(bar, keep.as_ref(), false);
    });
    // A summary opened with the mouse can leave focus on the host body.
    // Escape must work even before the writer has placed a caret.
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape"
            && !event.is_composing()
            && !event.default_prevented()
            && dismiss(bar, None, false)
        {
            event.prevent_default();
        }
    });
    on_cleanup(move || {
        outside.remove();
        tab.remove();
        escape.remove();
    });
}

pub(crate) fn leave(bar: Bar) {
    dismiss(bar, None, false);
}

pub(crate) fn click(bar: Bar, event: MouseEvent) {
    let summary =
        element(&event).and_then(|el| el.closest(".command-menu > summary").ok().flatten());
    let keep = summary.and_then(|el| el.parent_element()).or_else(|| {
        element(&event)?.closest("details.preferences").ok().flatten()
    });
    dismiss(bar, keep.as_ref(), false);
    // Source mode and custom host toolbars can put a menu at either edge.
    if let Some(details) = keep
        && let Some(host) = bar.try_get_untracked().flatten()
    {
        let bounds = host.get_bounding_client_rect();
        let trigger = details.get_bounding_client_rect();
        if trigger.left() + trigger.right() < bounds.left() + bounds.right() {
            let _ = details.set_attribute("data-align", "start");
        } else {
            let _ = details.set_attribute("data-align", "end");
        }
    }
}

pub(crate) fn from_canvas(bar: Bar, event: &KeyboardEvent) -> bool {
    if event.is_composing() {
        return false;
    }
    if event.key() == "Escape" && dismiss(bar, None, false) {
        event.prevent_default();
        return true;
    }
    if event.alt_key()
        && event.key() == "F10"
        && let Some(host) = bar.try_get_untracked().flatten()
        && let Ok(Some(item)) =
            host.query_selector(".command-row summary, .command-row button:enabled")
    {
        event.prevent_default();
        let _ = item.unchecked_into::<HtmlElement>().focus();
        return true;
    }
    false
}

pub(crate) fn key(bar: Bar, event: KeyboardEvent) {
    if event.is_composing() {
        return;
    }
    let Some(target) = element(&event) else {
        return;
    };
    let key = event.key();
    if key == "Escape" {
        if dismiss(bar, None, true) {
            event.prevent_default();
            event.stop_propagation();
        }
        return;
    }
    let Some(details) = target.closest(".command-menu").ok().flatten() else {
        return;
    };
    if !matches!(key.as_str(), "ArrowDown" | "ArrowUp" | "Home" | "End") {
        return;
    }
    if !details.has_attribute("open") {
        let _ = target.unchecked_ref::<HtmlElement>().click();
    }
    if let Ok(buttons) = details.query_selector_all("button:enabled") {
        let count = buttons.length();
        if count == 0 {
            return;
        }
        let index = (0..count).find(|i| {
            buttons
                .item(*i)
                .is_some_and(|node| node.is_same_node(Some(&target)))
        });
        let next = match key.as_str() {
            "Home" => 0,
            "End" => count - 1,
            "ArrowUp" => index.filter(|i| *i != 0).unwrap_or(count) - 1,
            _ => index.map_or(0, |i| (i + 1) % count),
        };
        if let Some(item) = buttons.item(next) {
            event.prevent_default();
            let _ = item.unchecked_into::<HtmlElement>().focus();
        }
    }
}

use crate::table_structure::TableAction;

type TableGroup = (&'static str, Vec<(TableAction, String)>);

/// Render only groups that contain an applicable action at this cell.
pub(crate) fn table_groups(available: &[TableAction], rows: usize) -> Vec<TableGroup> {
    use TableAction::*;
    let groups: &[(&str, &[(TableAction, &str)])] = &[
        (
            "Cells",
            &[
                (MergeRight, "Merge with next cell"),
                (MergeDown, "Merge with cell below"),
                (Split, "Split cell"),
            ],
        ),
        (
            "Rows",
            &[
                (InsertRowBefore, "Insert row before"),
                (InsertRowAfter, "Insert row after"),
                (DuplicateRow, "Duplicate row"),
                (DuplicateRowGroup, "Duplicate spanned rows"),
                (DeleteRow, "Delete row"),
                (DeleteOnlyRow, "Delete selected row only"),
                (MoveRowUp, "Move row up"),
                (MoveRowDown, "Move row down"),
                (MoveOnlyRowUp, "Move selected row only up"),
                (MoveOnlyRowDown, "Move selected row only down"),
            ],
        ),
        (
            "Columns",
            &[
                (MoveColumnLeft, "Move column left"),
                (MoveColumnRight, "Move column right"),
                (DuplicateColumn, "Duplicate column"),
                (DuplicateColumnGroup, "Duplicate spanned columns"),
                (InsertColumnBefore, "Insert column before"),
                (InsertColumnAfter, "Insert column after"),
                (DeleteColumn, "Delete column"),
            ],
        ),
    ];
    groups
        .iter()
        .filter_map(|&(group, actions)| {
            let commands = actions
                .iter()
                .copied()
                .filter(|(action, _)| available.contains(action))
                .map(|(action, label)| {
                    let name = match action {
                        DuplicateRowGroup if rows > 1 => format!("Duplicate {rows} rows"),
                        DeleteRow if rows > 1 => format!("Delete {rows} rows"),
                        MoveRowUp if rows > 1 => format!("Move {rows} rows up"),
                        MoveRowDown if rows > 1 => format!("Move {rows} rows down"),
                        _ => label.to_owned(),
                    };
                    (action, name)
                })
                .collect::<Vec<_>>();
            (!commands.is_empty()).then_some((group, commands))
        })
        .collect()
}
