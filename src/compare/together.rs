//! Keeps the two pages beside each other, while the reader scrolls one of them
//! or goes to a change.

use super::{
    marks::{Marks, Side},
    scroll::{Spot, Window, across, aim, follow},
};
use crate::page_view::preview_document;
use leptos::{html, prelude::*};
use web_sys::Element;

/// Where a page stands: how far to the side, and how far down.
type Place = (f64, f64);

#[derive(Clone, Copy)]
pub(super) struct Together {
    frames: [NodeRef<html::Iframe>; 2],
    /// Where the pages stood when they were last put beside each other.
    at: StoredValue<[Place; 2]>,
    /// The page that the reader scrolled last. `None` while the current change
    /// is in its place.
    moved: StoredValue<Option<usize>>,
    /// The heights that belong together, for windows of these sizes.
    anchors: StoredValue<([Window; 2], Vec<(f64, f64)>)>,
}

impl Together {
    pub(super) fn new(frames: [NodeRef<html::Iframe>; 2]) -> Self {
        let none = Window { view: 0., page: 0. };
        Self {
            frames,
            at: StoredValue::new([(0., 0.); 2]),
            moved: StoredValue::new(None),
            anchors: StoredValue::new(([none, none], Vec::new())),
        }
    }

    /// Goes to a change, wherever the reader has scrolled.
    pub(super) fn go_to(self, marks: &Marks, change: Option<usize>) {
        self.moved.set_value(None);
        self.settle(marks, change);
    }

    /// Puts the pages beside each other again after something on them got
    /// another size, such as a picture that has come in.
    pub(super) fn settle(self, marks: &Marks, change: Option<usize>) {
        match self.moved.get_value() {
            Some(moved) => self.follow(marks, moved),
            None => {
                let places = change.and_then(|change| self.places(marks, change));
                for (at, place) in places.into_iter().flatten().enumerate() {
                    self.scroll(at, place);
                }
            }
        }
    }

    /// The reader has scrolled one page. The other one goes along.
    pub(super) fn scrolled(self, marks: &Marks, at: usize) {
        let Some((x, y)) = self.place(at) else {
            return;
        };
        let (known_x, known_y) = self.at.get_value()[at];
        // Else it is what `scroll` did.
        if (x - known_x).abs() >= 1. || (y - known_y).abs() >= 1. {
            self.moved.set_value(Some(at));
            self.follow(marks, at);
        }
    }

    /// Where the pages belong to show a change: the top of its block, or its
    /// words when those are too far from there.
    fn places(self, marks: &Marks, change: usize) -> Option<[Place; 2]> {
        let windows = self.windows()?;
        let blocks = [
            marks.place(change, Side::Old)?,
            marks.place(change, Side::New)?,
        ];
        let words = blocks.map(first_word);
        for word in words.iter().flatten() {
            bring_into_its_box(word);
        }
        let blocks = [spot(blocks[0])?, spot(blocks[1])?];
        let words = words.map(|word| word.as_ref().and_then(spot));
        let tops = aim(windows, blocks, words);
        // The columns of a table stand at the same place on both pages.
        let width = self.width()?;
        let far = || blocks.into_iter().rev().find(|block| block.left >= width);
        let goal = words[1].or(words[0]).or_else(far);
        let x = goal.map_or(0., |goal| across(goal.left, goal.right, width));
        Some([0, 1].map(|at| (x, windows[at].scroll_to(tops[at]))))
    }

    fn follow(self, marks: &Marks, moved: usize) {
        let (Some(windows), Some((x, y))) = (self.windows(), self.place(moved)) else {
            return;
        };
        self.at.update_value(|at| at[moved] = (x, y));
        if self.anchors.with_value(|(of, _)| *of != windows) {
            self.anchors.set_value((windows, marks.anchors()));
        }
        let mut anchors = self.anchors.with_value(|(_, anchors)| anchors.clone());
        if moved == 1 {
            anchors.iter_mut().for_each(|(a, b)| std::mem::swap(a, b));
        }
        let other = 1 - moved;
        let y = follow(&anchors, windows[moved], windows[other], y);
        self.scroll(other, (x, y));
    }

    fn scroll(self, at: usize, (x, y): Place) {
        if let Some(window) = self.window(at) {
            window.scroll_to_with_x_and_y(x, y);
            // It can stop earlier, and it counts in the screen's own points.
            let place = self.place(at).unwrap_or((x, y));
            self.at.update_value(|places| places[at] = place);
        }
    }

    fn window(self, at: usize) -> Option<web_sys::Window> {
        preview_document(self.frames[at])?.default_view()
    }

    fn place(self, at: usize) -> Option<Place> {
        let window = self.window(at)?;
        Some((window.scroll_x().ok()?, window.scroll_y().ok()?))
    }

    fn windows(self) -> Option<[Window; 2]> {
        let window = |at: usize| {
            let root = preview_document(self.frames[at])?.document_element()?;
            Some(Window {
                view: root.client_height().into(),
                page: root.scroll_height().into(),
            })
        };
        Some([window(0)?, window(1)?])
    }

    /// How wide the windows are. Both have the same width.
    fn width(self) -> Option<f64> {
        let root = preview_document(self.frames[0])?.document_element()?;
        Some(root.client_width().into())
    }
}

/// The first changed words in a block that the page shows.
fn first_word(block: &Element) -> Option<Element> {
    let words = block.query_selector_all("[data-compare=word]").ok()?;
    (0..words.length())
        .filter_map(|at| words.item(at))
        .map(wasm_bindgen::JsCast::unchecked_into)
        .find(|word: &Element| word.get_bounding_client_rect().height() > 0.)
}

/// Where an element stands on its page, however far that is scrolled.
fn spot(element: &Element) -> Option<Spot> {
    let root = element.owner_document()?.document_element()?;
    let (root, own) = (
        root.get_bounding_client_rect(),
        element.get_bounding_client_rect(),
    );
    Some(Spot {
        left: own.left() - root.left(),
        right: own.right() - root.left(),
        top: own.top() - root.top(),
        bottom: own.bottom() - root.top(),
    })
}

/// Shows a word in the boxes around it that scroll by themselves, such as code
/// whose lines don't wrap.
fn bring_into_its_box(word: &Element) {
    let mut next = word.parent_element();
    while let Some(around) = next.filter(|around| around.local_name() != "body") {
        if around.scroll_width() > around.client_width() {
            let (own, shown) = (
                word.get_bounding_client_rect(),
                around.get_bounding_client_rect(),
            );
            let start = shown.left() - f64::from(around.scroll_left());
            let width = around.client_width().into();
            let x = across(own.left() - start, own.right() - start, width);
            around.set_scroll_left(x as i32);
        }
        next = around.parent_element();
    }
}
