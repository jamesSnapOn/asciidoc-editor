//! Translate UI copy at the point where it is displayed. The document, form
//! values, filenames, custom style names and command IDs stay in their original language.
use crate::preferences::Preferences;
use leptos::prelude::*;
use std::{collections::HashMap, sync::LazyLock};

const SV: &str = include_str!("../assets/sv.tsv");
static LABELS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    SV.lines()
        .filter_map(|line| line.split_once('\t'))
        .collect()
});

pub(crate) fn swedish() -> bool {
    use_context::<Preferences>().is_some_and(|p| p.swedish.get())
}

pub(crate) fn lookup(key: &str) -> &str {
    LABELS.get(key).copied().unwrap_or(key)
}

/// Static labels subscribe independently so changing language keeps the
/// current draft, selection, open panels and unsaved form inputs intact.
pub(crate) fn tr(key: &'static str) -> Signal<&'static str> {
    let prefs = use_context::<Preferences>();
    Signal::derive(move || {
        if prefs.is_some_and(|p| p.swedish.get()) {
            lookup(key)
        } else {
            key
        }
    })
}

/// Labels computed once when building a panel, including numbered fields.
pub(crate) fn ui(key: impl AsRef<str>) -> Signal<String> {
    let key = key.as_ref().to_owned();
    let prefs = use_context::<Preferences>();
    Signal::derive(move || {
        if prefs.is_some_and(|p| p.swedish.get()) {
            translate(&key)
        } else {
            key.clone()
        }
    })
}

/// For a label already inside a reactive view.
pub(crate) fn text(key: impl AsRef<str>) -> String {
    text_in(key.as_ref(), swedish())
}

/// The same in a language that the caller has already asked for.
pub(crate) fn text_in(key: &str, swedish: bool) -> String {
    if swedish {
        translate(key)
    } else {
        key.to_owned()
    }
}

// Interpolate labels without interpreting an inserted filename, title or
// number as another translation key. Some controls contain two counts.
fn translate(key: &str) -> String {
    if let Some(value) = LABELS.get(key) {
        return value.to_string();
    }
    for (before, between, after, sv) in PATTERNS.iter() {
        if let Some(value) = key.strip_prefix(before).and_then(|s| s.strip_suffix(after)) {
            if let Some(separator) = between {
                if let Some((a, b)) = value.split_once(separator)
                    && let Some((left, right)) = sv.split_once("{}")
                {
                    return format!("{left}{a}{}", right.replace("{}", b));
                }
            } else {
                return sv.replace("{}", value);
            }
        }
    }
    key.to_owned()
}

type Pattern = (
    &'static str,
    Option<&'static str>,
    &'static str,
    &'static str,
);
static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let mut list: Vec<_> = LABELS
        .iter()
        .filter_map(|(key, value)| {
            let (before, after) = key.split_once("{}")?;
            let (between, after) = match after.split_once("{}") {
                Some((middle, end)) => (Some(middle), end),
                None => (None, after),
            };
            Some((before, between, after, *value))
        })
        .collect();
    list.sort_unstable_by_key(|(before, between, after, _)| {
        std::cmp::Reverse(before.len() + between.unwrap_or_default().len() + after.len())
    });
    list
});

// Preview controls and native confirmation dialogs run outside the Leptos owner.
pub(crate) fn action(key: &str) -> &str {
    if swedish_page() { lookup(key) } else { key }
}

/// The same for a message that can have a name or a number in it, such as the
/// answer to a request.
pub(crate) fn message(key: &str) -> String {
    if swedish_page() {
        translate(key)
    } else {
        key.to_owned()
    }
}

fn swedish_page() -> bool {
    // A test on the computer has no page.
    cfg!(target_arch = "wasm32")
        && window().document().is_some_and(|d| {
            d.body()
                .is_some_and(|b| b.has_attribute("data-asciidoc-desktop"))
                && d.document_element()
                    .is_some_and(|e| e.get_attribute("lang").as_deref() == Some("sv"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swedish_labels_are_unique_and_keep_placeholders() {
        assert_eq!(SV.lines().count(), LABELS.len());
        for (en, sv) in LABELS.iter() {
            assert!(!en.trim().is_empty() && !sv.trim().is_empty() && !sv.contains('\t'));
            assert_eq!(en.matches("{}").count(), sv.matches("{}").count(), "{en}");
        }
        assert_eq!(translate("Heading 2"), "Rubrik 2");
        assert_eq!(translate("Field 2 for node 3"), "Fält 2 för nod 3");
        assert_eq!(translate("Open Book.adoc"), "Öppna Book.adoc");
        assert_eq!(translate("Unknown command"), "Unknown command");
    }
}
