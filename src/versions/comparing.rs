//! What is compared with what, and how the timeline changes that.

use super::{
    Version,
    assemble::Side,
    panel::note,
    save::settle,
    session::Session,
    when::{self, Day, Moment},
};
use crate::i18n::text_in;
use leptos::prelude::*;

impl Side {
    /// Names a version. `None` for the document as it is now.
    pub(crate) fn id(&self) -> Option<&str> {
        match self {
            Side::Now => None,
            Side::Version(version) => Some(&version.id),
        }
    }

    /// The same version can come with other counts, because those depend on
    /// what the timeline shows.
    fn is(&self, other: &Self) -> bool {
        self.id() == other.id()
    }

    /// What the writer knows it by.
    pub(crate) fn name(&self, swedish: bool) -> String {
        match self {
            Side::Now => text_in("Now", swedish),
            Side::Version(version) => note(version, swedish),
        }
    }

    /// When it was saved, as the timeline shows it. Empty when that isn't known.
    pub(crate) fn time(&self, today: Day, swedish: bool) -> String {
        let Side::Version(version) = self else {
            return String::new();
        };
        let then = Moment::read(&version.time);
        then.map_or_else(String::new, |then| when::short(then, today, swedish))
    }
}

impl Session {
    /// Shows a version beside the document as it is now.
    pub fn compare_with_now(self, version: Version) {
        self.go_on();
        settle(self);
        self.compared
            .set(Some([Side::Version(version.clone()), Side::Now]));
        self.selected.set(Some(version));
    }

    pub fn stop_comparing(self) {
        if self.compared.with_untracked(Option::is_some) {
            self.compared.set(None);
        }
    }

    /// Whether the version is on the screen beside the document as it is now.
    pub fn shows_beside_now(self, version: &Version) -> bool {
        self.compared.with(|sides| {
            sides.as_ref().is_some_and(|[old, new]| {
                old.id() == Some(version.id.as_str()) && *new == Side::Now
            })
        })
    }

    /// Whether the document can be shown as it was.
    pub fn can_compare(self) -> bool {
        self.open.document.with(Option::is_some)
    }

    /// The side that the next choice in the timeline replaces. It is the one
    /// that the timeline shows as chosen.
    pub fn is_marked(self, side: &Side) -> bool {
        self.selected
            .with(|chosen| chosen.as_ref().map(|chosen| chosen.id.as_str()) == side.id())
    }

    /// Puts what the writer chose in the timeline in the place of the marked
    /// side. A version that is on show already only becomes the marked one.
    pub(super) fn put_in_comparison(self, chosen: Option<&Version>) {
        let Some(sides) = self.compared.get_untracked() else {
            return;
        };
        let chosen = chosen.map_or(Side::Now, |version| Side::Version(version.clone()));
        if sides.iter().any(|side| side.is(&chosen)) {
            return;
        }
        let [old, new] = sides;
        let stays = match untrack(|| self.is_marked(&new)) {
            true => old,
            false => new,
        };
        let known = self.timeline.with_untracked(|shown| {
            let versions = shown.iter().flat_map(|shown| &shown.page.versions);
            versions.map(|version| version.id.clone()).collect()
        });
        self.compared.set(Some(older_first(
            [stays, chosen],
            known,
            js_sys::Date::parse,
        )));
    }
}

/// Puts the older side first. `known` has the versions of the timeline from
/// the newest on. A version that isn't in it goes by its time, which can be
/// wrong: another computer's clock may have set it.
fn older_first(sides: [Side; 2], known: Vec<String>, time: impl Fn(&str) -> f64) -> [Side; 2] {
    let [one, other] = sides;
    let place = |side: &Side| known.iter().position(|id| side.id() == Some(id));
    let one_is_newer = match (&one, &other) {
        (Side::Now, _) => true,
        (_, Side::Now) => false,
        (Side::Version(a), Side::Version(b)) => match (place(&one), place(&other)) {
            (Some(one), Some(other)) => one < other,
            _ => time(&a.time) > time(&b.time),
        },
    };
    if one_is_newer {
        [other, one]
    } else {
        [one, other]
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::VersionKind;
    use super::*;

    fn version(id: &str, time: &str) -> Side {
        Side::Version(Version {
            id: id.into(),
            note: String::new(),
            kind: VersionKind::Saved,
            author: String::new(),
            time: time.into(),
            files: 1,
            other_documents: 0,
        })
    }

    #[test]
    fn the_older_side_stands_to_the_left() {
        let order = |one: &Side, other: &Side, known: &[&str]| {
            let known = known.iter().map(|id| id.to_string()).collect();
            let time = |time: &str| time.parse().unwrap();
            let sides = older_first([one.clone(), other.clone()], known, time);
            sides.map(|side| side.id().unwrap_or("now").to_owned())
        };
        let (a, b) = (version("a", "10"), version("b", "20"));
        for (one, other) in [(&a, &b), (&b, &a)] {
            assert_eq!(order(one, other, &["b", "a"]), ["a", "b"]);
            // The clock that saved one of them was wrong.
            assert_eq!(order(one, other, &["a", "b"]), ["b", "a"]);
            // The timeline shows only one of them now.
            assert_eq!(order(one, other, &["b"]), ["a", "b"]);
        }
        assert_eq!(order(&Side::Now, &a, &["a"]), ["a", "now"]);
        assert_eq!(order(&a, &Side::Now, &[]), ["a", "now"]);
    }
}
