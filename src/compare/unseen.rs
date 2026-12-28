//! Counts what the two pages of a comparison can't show.

use std::collections::BTreeMap;

use super::effects::{Effects, hunks};
use crate::{
    preview_variant::Overrides,
    versions::{assemble::Assembled, fill},
};

/// How many changes are looked at, and for how long in milliseconds. Each
/// takes a drawing of the whole page.
const MOST: usize = 50;
const LONGEST: f64 = 3000.0;

/// One side, with the content ids of the files it shows and of those it lacks.
pub(super) type Shown<'a> = (&'a Assembled, &'a BTreeMap<String, Option<String>>);

/// What there is to know besides the marks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Unseen {
    /// The changes that don't show on the newer page.
    pub count: usize,
    /// It wasn't asked about all of them.
    pub more: bool,
    /// The text has changes that show or can't be judged. They have a mark, or
    /// nothing says where they are.
    pub others: bool,
}

impl Unseen {
    /// What there is to say about two pages without a mark. Nothing when the
    /// changes that it wasn't asked about could show.
    pub fn verdict(self) -> Option<&'static str> {
        match (self.others, self.more) {
            (true, _) => Some("The text has changes that can't be shown here."),
            (false, true) => None,
            (false, false) => Some("These versions look the same."),
        }
    }

    /// Tells the writer about the changes that don't show.
    pub fn line(self, swedish: bool) -> Option<String> {
        let line = match (self.count, self.more) {
            (0, _) => return None,
            (1, false) => "1 change doesn't show on this page",
            (1, true) => "At least 1 change doesn't show on this page",
            (_, false) => "{} changes don't show on this page",
            (_, true) => "At least {} changes don't show on this page",
        };
        Some(fill(line, &[&self.count.to_string()], swedish))
    }
}

/// Asks about one change after another. `clock` tells the milliseconds, and
/// `pause` lets everything else go first. It answers whether to go on.
pub(super) async fn count(
    [old, new]: [Shown<'_>; 2],
    overrides: &Overrides,
    clock: impl Fn() -> f64,
    pause: impl AsyncFn() -> bool,
) -> Option<Unseen> {
    let differ = have_other_texts(old, new);
    // Known without any work, so the writer needn't rest for it.
    if !differ || old.0.incomplete || new.0.incomplete {
        return Some(Unseen {
            count: 0,
            more: false,
            others: differ,
        });
    }
    if !pause().await {
        return None;
    }
    let start = clock();
    let effects = Effects::new(old.0, new.0, overrides);
    let mut worked = clock() - start;
    let (mut asked, mut count) = (0, 0);
    for hunk in &effects.hunks {
        if asked == MOST || worked >= LONGEST {
            break;
        }
        if !pause().await {
            return None;
        }
        let start = clock();
        count += usize::from(effects.looks_the_same_without(hunk));
        worked += clock() - start;
        asked += 1;
    }
    Some(Unseen {
        count,
        more: asked < effects.hunks.len(),
        // The texts differ, so without an answer nobody knows where.
        others: asked == 0 || count < asked,
    })
}

/// Whether the two sides are made from other texts, as far as anyone can tell.
fn have_other_texts(old: Shown, new: Shown) -> bool {
    let [old, new] = [old, new].map(|(side, ids)| {
        let mut texts = side.composition.files();
        // A version can have the document's name in other letters.
        let document = texts.remove(&side.documents[0]).unwrap_or_default();
        texts.insert(String::new(), document);
        let missing = side.composition.left_out().into_iter();
        let missing: Vec<_> = missing
            .map(|file| (ids.get(&file).cloned(), file))
            .collect();
        (texts, missing)
    });
    old.1 != new.1 || old.0.keys().ne(new.0.keys()) || !hunks(&old.0, &new.0).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::versions::assemble::tests::{Folder, drawn, finish};
    use std::cell::Cell;

    type Files<'a> = &'a [(&'a str, &'a str)];

    /// Each look at the clock takes `tick`, and there is time for `pauses`.
    fn counted(old: Files, new: Files, tick: f64, pauses: usize) -> Option<Unseen> {
        let sides = [old, new].map(|files| {
            let ids = files
                .iter()
                .map(|(file, text)| (file.to_string(), Some(text.to_string())));
            (
                drawn(&Folder::new(files), files[0].0, &Overrides::new()),
                ids.collect(),
            )
        });
        let (time, left) = (Cell::new(0.0), Cell::new(pauses));
        let clock = || {
            time.set(time.get() + tick);
            time.get()
        };
        let pause = async || {
            let go_on = left.get() > 0;
            left.set(left.get().saturating_sub(1));
            go_on
        };
        let sides = sides.each_ref().map(|(side, ids)| (side, ids));
        finish(count(sides, &Overrides::new(), clock, pause))
    }

    fn told(old: Files, new: Files) -> (usize, bool, bool) {
        let unseen = counted(old, new, 0.0, usize::MAX).unwrap();
        (unseen.count, unseen.more, unseen.others)
    }

    fn alone(old: &str, new: &str) -> (usize, bool, bool) {
        told(&[("a.txt", old)], &[("a.txt", new)])
    }

    /// A text in which every comment is another one.
    fn comments(count: usize, word: &str) -> String {
        (0..count)
            .map(|at| format!("Text {at}.\n\n// {word} {at}\n\n"))
            .collect()
    }

    #[test]
    fn tells_what_the_marks_leave_out() {
        assert_eq!(alone("One.\n", "One.\n"), (0, false, false));
        assert_eq!(alone("One.\r\n", "One."), (0, false, false));
        assert_eq!(alone("One.\n\n// a\n", "One.\n\n// b\n"), (1, false, false));
        assert_eq!(alone("One.\n\n// a\n", "Two.\n\n// b\n"), (1, false, true));
        assert_eq!(alone("[[a]]\nOne.\n", "[[b]]\nOne.\n"), (0, false, true));
    }

    #[test]
    fn the_line_is_in_the_language_of_the_writer() {
        let line = |count, more, swedish| {
            let unseen = Unseen {
                count,
                more,
                others: more,
            };
            unseen.line(swedish).unwrap_or_default()
        };
        assert_eq!(line(0, true, false), "");
        assert_eq!(line(1, false, false), "1 change doesn't show on this page");
        assert_eq!(line(1, false, true), "1 ändring syns inte på den här sidan");
        assert_eq!(
            line(1, true, true),
            "Minst 1 ändring syns inte på den här sidan"
        );
        assert_eq!(
            line(7, false, true),
            "7 ändringar syns inte på den här sidan"
        );
        assert_eq!(
            line(50, true, true),
            "Minst 50 ändringar syns inte på den här sidan"
        );
    }

    #[test]
    fn stops_in_time() {
        let (old, new) = (comments(60, "a"), comments(60, "b"));
        let (old, new): (Files, Files) = (&[("a.txt", &old)], &[("a.txt", &new)]);
        assert_eq!(told(old, new), (50, true, false));
        // Two looks at the clock for each piece of work, and the first piece
        // is the page as it is.
        let unseen = counted(old, new, 600.0, usize::MAX);
        assert_eq!(
            unseen,
            Some(Unseen {
                count: 4,
                more: true,
                others: false
            })
        );
        // No time to ask at all.
        let unseen = counted(old, new, 3000.0, usize::MAX).unwrap();
        assert_eq!((unseen.count, unseen.others), (0, true));
        assert_eq!(
            unseen.verdict(),
            Some("The text has changes that can't be shown here.")
        );
        // Exactly as many as there is room for.
        let (old, new) = (comments(50, "a"), comments(50, "b"));
        assert_eq!(alone(&old, &new), (50, false, false));
    }

    #[test]
    fn what_needs_no_count_is_known_at_once() {
        let known = |old: Files, new: Files| counted(old, new, 0.0, 0).map(|unseen| unseen.others);
        let same: Files = &[("a.txt", "One.\n")];
        assert_eq!(known(same, same), Some(false));
        let (old, new) = ("// a\n\ninclude::b.ad[]\n", "// b\n\ninclude::b.ad[]\n");
        assert_eq!(known(&[("a.txt", old)], &[("a.txt", new)]), Some(true));
        assert_eq!(known(&[("a.txt", old)], &[("a.txt", old)]), Some(false));
    }

    #[test]
    fn nothing_is_said_once_nobody_waits() {
        let (old, new): (Files, Files) = (&[("a.txt", "// a\n")], &[("a.txt", "// b\n")]);
        assert_eq!(counted(old, new, 0.0, 0), None);
        assert_eq!(counted(old, new, 0.0, 1), None);
        assert!(counted(old, new, 0.0, 2).is_some());
    }

    #[test]
    fn a_page_that_lacks_a_file_is_not_called_the_same_without_need() {
        let document = "One.\n\ninclude::b.ad[]\n";
        let one = ("notes/a.txt", document);
        let other = ("notes/a.txt", "One.\n\n// New.\n\ninclude::b.ad[]\n");
        // Nobody can say whether that comment shows.
        assert_eq!(told(&[one], &[other]), (0, false, true));
        assert_eq!(told(&[one], &[one]), (0, false, false));
        assert_eq!(
            told(&[one], &[one, ("notes/b.ad", "// Nothing.\n")]),
            (0, false, true)
        );
        assert_eq!(told(&[one, ("notes/b.ad", "")], &[one]), (0, false, true));
    }

    #[test]
    fn a_file_that_nobody_can_read_can_have_changed() {
        let page = drawn(
            &Folder::new(&[("a.txt", "include::b.ad[]\n")]),
            "a.txt",
            &Overrides::new(),
        );
        let ids = |id: &str| BTreeMap::from([("b.ad".to_owned(), Some(id.to_owned()))]);
        let others = |old: &str, new: &str| {
            let (old, new) = (ids(old), ids(new));
            let sides = [(&page, &old), (&page, &new)];
            let unseen = finish(count(sides, &Overrides::new(), || 0.0, async || true));
            unseen.unwrap().others
        };
        assert!(others("1", "2"));
        assert!(!others("1", "1"));
    }

    #[test]
    fn a_document_with_its_name_in_other_letters_is_the_same_one() {
        let (old, new) = ("One.\n", "One.\n\n// New.\n");
        assert_eq!(
            told(&[("Guide.txt", old)], &[("guide.txt", old)]),
            (0, false, false)
        );
        assert_eq!(
            told(&[("Guide.txt", old)], &[("guide.txt", new)]),
            (0, false, true)
        );
    }
}
