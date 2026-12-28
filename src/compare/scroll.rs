//! Keeps two pages at the same place while one of them scrolls.

/// The height on the other page that belongs to the height `y` on this one.
/// `anchors` holds the heights of the places that both pages have, this page
/// first, from the top down.
///
/// Between two of them the way is divided evenly. Outside them the distance
/// to the nearest one is kept.
pub(crate) fn counterpart(anchors: &[(f64, f64)], y: f64) -> f64 {
    let next = anchors.partition_point(|(here, _)| *here <= y);
    match (next.checked_sub(1).map(|at| anchors[at]), anchors.get(next)) {
        (Some((from, there)), Some((to, end))) => there + (end - there) * (y - from) / (to - from),
        (Some((here, there)), None) => there + y - here,
        (None, Some((here, there))) => there + y - here,
        (None, None) => y,
    }
}

/// A window on a page: how much of the page it shows, and how high the page is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Window {
    pub view: f64,
    pub page: f64,
}

impl Window {
    /// The height on the page that a reader looks at, for the ways that the
    /// window can be scrolled. It is a third down the window, but at both ends
    /// of the page it moves to the end, so that two pages end together.
    fn sight(self) -> Vec<(f64, f64)> {
        let last = (self.page - self.view).max(0.);
        let third = self.view / 3.;
        let mut sight = vec![(0., 0.)];
        if last > self.view {
            sight.push((third, 2. * third));
            sight.push((last - self.view + third, last - self.view + 2. * third));
        }
        sight.push((last, self.page));
        sight
    }

    /// How far to scroll down to look at a height on the page.
    pub(crate) fn scroll_to(self, height: f64) -> f64 {
        let back: Vec<_> = self.sight().iter().map(|(y, seen)| (*seen, *y)).collect();
        let last = (self.page - self.view).max(0.);
        counterpart(&back, height).clamp(0., last)
    }
}

/// How far the other window belongs down its page when this one is at `y`.
/// `anchors` are as for [`counterpart`].
pub(crate) fn follow(anchors: &[(f64, f64)], here: Window, there: Window, y: f64) -> f64 {
    let inside = anchors
        .iter()
        .copied()
        .filter(|(a, b)| *a > 0. && *b > 0. && *a < here.page && *b < there.page);
    let anchors: Vec<_> = std::iter::once((0., 0.))
        .chain(inside)
        .chain([(here.page, there.page)])
        .collect();
    there.scroll_to(counterpart(&anchors, counterpart(&here.sight(), y)))
}

/// Where something stands on its page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

/// The heights to look at for a change, one on each page: the tops of its
/// `blocks`, or the first changed `words` when those wouldn't be in the window
/// then. A page without words there goes as far into its block as the other.
pub(crate) fn aim(windows: [Window; 2], blocks: [Spot; 2], words: [Option<Spot>; 2]) -> [f64; 2] {
    let tops = blocks.map(|block| block.top);
    let into = |at: usize| {
        let (word, block) = (words[at]?, blocks[at]);
        Some((word.top - block.top) / (block.bottom - block.top).max(1.))
    };
    let Some(first) = [into(0), into(1)].into_iter().flatten().reduce(f64::min) else {
        return tops;
    };
    let mut seen = true;
    let aimed = [0, 1].map(|at| {
        let (window, block) = (windows[at], blocks[at]);
        let there = block.top + first * (block.bottom - block.top);
        // Else the page has other words, further down.
        let near = |word: &Spot| (word.top - there).abs() < window.view / 3.;
        let Some(word) = words[at].filter(near) else {
            return there;
        };
        let from = window.scroll_to(block.top);
        seen &= word.top >= from && word.bottom <= from + window.view;
        word.top
    });
    if seen { tops } else { aimed }
}

/// How far to scroll to the side to see something from `left` to `right` in a
/// window of this width. Not at all if it is seen without that.
pub(crate) fn across(left: f64, right: f64, width: f64) -> f64 {
    if right <= width {
        0.
    } else {
        left - (width - (right - left)).max(0.) / 2.
    }
}

#[cfg(test)]
mod tests {
    use super::{Spot, Window, across, aim, counterpart, follow};

    #[test]
    fn a_change_far_into_its_block_is_looked_at_itself() {
        let window = Window {
            view: 600.,
            page: 9000.,
        };
        let spot = |top, bottom| Spot {
            left: 0.,
            right: 50.,
            top,
            bottom,
        };
        let aim = |blocks, words| aim([window; 2], blocks, words);
        let blocks = [spot(1000., 3000.), spot(1100., 5100.)];
        // In the window together with the top of the block.
        let near = [Some(spot(1100., 1120.)), Some(spot(1290., 1310.))];
        assert_eq!(aim(blocks, near), [1000., 1100.]);
        assert_eq!(aim(blocks, [None, None]), [1000., 1100.]);
        let far = [Some(spot(2000., 2020.)), Some(spot(3150., 3170.))];
        assert_eq!(aim(blocks, far), [2000., 3150.]);
        // Only one page has words, or the other one has them elsewhere.
        assert_eq!(aim(blocks, [far[0], None]), [2000., 3100.]);
        assert_eq!(aim(blocks, [None, far[1]]), [2025., 3150.]);
        assert_eq!(
            aim(blocks, [far[0], Some(spot(5000., 5020.))]),
            [2000., 3100.]
        );
    }

    #[test]
    fn a_page_goes_to_the_side_only_when_it_must() {
        assert_eq!(across(300., 380., 400.), 0.);
        assert_eq!(across(900., 1000., 400.), 750.);
        assert_eq!(across(900., 1500., 400.), 900.);
    }

    #[test]
    fn two_pages_begin_and_end_together() {
        let window = |page| Window { view: 600., page };
        // The new page has 900 more in its first screen, and 300 less later.
        let anchors = [(100., 100.), (200., 1100.), (4000., 4600.)];
        let (old, new) = (window(5000.), window(5600.));
        assert_eq!(follow(&anchors, old, new, 0.), 0.);
        assert_eq!(follow(&anchors, old, new, 4400.), 5000.);
        // In between, the same place stands at the same height.
        assert_eq!(follow(&anchors, old, new, 3800.), 4400.);
        let mut last = -1.;
        for y in (0..=4400).step_by(50).map(f64::from) {
            let there = follow(&anchors, old, new, y);
            assert!(there > last, "{y} goes back");
            last = there;
            let back: Vec<_> = anchors.iter().map(|(a, b)| (*b, *a)).collect();
            assert!((follow(&back, new, old, there) - y).abs() < 0.001, "{y}");
        }
    }

    #[test]
    fn a_page_that_fits_in_its_window_stays() {
        let (short, long) = (
            Window {
                view: 600.,
                page: 400.,
            },
            Window {
                view: 600.,
                page: 3000.,
            },
        );
        assert_eq!(follow(&[(50., 50.)], long, short, 1200.), 0.);
        assert_eq!(follow(&[], long, long, 700.), 700.);
    }

    #[test]
    fn a_place_between_two_anchors_is_divided_evenly() {
        assert_eq!(counterpart(&[(0., 0.), (100., 300.)], 50.), 150.);
        let anchors = [(0., 0.), (100., 300.), (200., 310.)];
        assert_eq!(counterpart(&anchors, 100.), 300.);
        assert_eq!(counterpart(&anchors, 150.), 305.);
    }

    #[test]
    fn outside_the_anchors_the_distance_is_kept() {
        let anchors = [(40., 60.), (100., 300.)];
        assert_eq!(counterpart(&anchors, 10.), 30.);
        assert_eq!(counterpart(&anchors, 130.), 330.);
        assert_eq!(counterpart(&[], 70.), 70.);
    }

    #[test]
    fn anchors_at_the_same_height_give_a_height() {
        // A block that takes no room, such as a hidden one.
        let anchors = [(10., 20.), (10., 50.), (30., 70.)];
        assert_eq!(counterpart(&anchors, 10.), 50.);
        assert_eq!(counterpart(&anchors, 20.), 60.);
    }
}
