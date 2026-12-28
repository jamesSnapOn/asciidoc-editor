//! Matches two sequences, to tell what stayed from what changed.
//!
//! Pure: only std, so the service crate can share it.

use std::{collections::HashMap, hash::Hash, ops::Range};

/// The largest `old * new` that a table of common subsequences is made for.
const TABLE_LIMIT: usize = 1_000_000;

/// The positions of the items that `old` and `new` have in common, as pairs
/// that increase on both sides.
///
/// Items that occur once on each side hold the two together. A stretch with
/// none of those, and too long to compare item by item, is left unmatched:
/// that is better than pairing unrelated items.
pub fn matches<T: Eq + Hash>(old: &[T], new: &[T]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    // The stretches still to match. A list instead of recursion, which could
    // go as deep as the input is long and overflow the small stack of WASM.
    let mut stretches = vec![(0..old.len(), 0..new.len())];
    while let Some((mut a, mut b)) = stretches.pop() {
        while !a.is_empty() && !b.is_empty() && old[a.start] == new[b.start] {
            found.push((a.start, b.start));
            a.start += 1;
            b.start += 1;
        }
        while !a.is_empty() && !b.is_empty() && old[a.end - 1] == new[b.end - 1] {
            a.end -= 1;
            b.end -= 1;
            found.push((a.end, b.end));
        }
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let anchors = anchors(old, new, a.clone(), b.clone());
        if anchors.is_empty() {
            if a.len().saturating_mul(b.len()) <= TABLE_LIMIT {
                common(old, new, a, b, &mut found);
            }
            continue;
        }
        let (mut from_a, mut from_b) = (a.start, b.start);
        for (i, j) in anchors {
            found.push((i, j));
            stretches.push((from_a..i, from_b..j));
            (from_a, from_b) = (i + 1, j + 1);
        }
        stretches.push((from_a..a.end, from_b..b.end));
    }
    found.sort_unstable();
    found
}

/// The longest run, in the same order on both sides, of the items that occur
/// exactly once in each stretch.
fn anchors<T: Eq + Hash>(
    old: &[T],
    new: &[T],
    a: Range<usize>,
    b: Range<usize>,
) -> Vec<(usize, usize)> {
    // For each item: how often it occurs on each side, and where in `new`.
    let mut seen: HashMap<&T, (usize, usize, usize)> = HashMap::new();
    for i in a.clone() {
        seen.entry(&old[i]).or_default().0 += 1;
    }
    for j in b {
        if let Some(entry) = seen.get_mut(&new[j]) {
            entry.1 += 1;
            entry.2 = j;
        }
    }
    let pairs: Vec<(usize, usize)> = a
        .filter_map(|i| match seen[&old[i]] {
            (1, 1, j) => Some((i, j)),
            _ => None,
        })
        .collect();
    // Patience sorting: `ends[n]` is the pair with the lowest position in `new`
    // that ends a run of `n + 1`, and `before` links each pair to its run.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = Vec::with_capacity(pairs.len());
    for (k, &(_, j)) in pairs.iter().enumerate() {
        let length = ends.partition_point(|&end| pairs[end].1 < j);
        before.push(length.checked_sub(1).map(|shorter| ends[shorter]));
        if length == ends.len() {
            ends.push(k);
        } else {
            ends[length] = k;
        }
    }
    let mut run = Vec::with_capacity(ends.len());
    let mut next = ends.last().copied();
    while let Some(k) = next {
        run.push(pairs[k]);
        next = before[k];
    }
    run.reverse();
    run
}

/// Adds a longest common subsequence of the two stretches to `found`.
fn common<T: Eq>(
    old: &[T],
    new: &[T],
    a: Range<usize>,
    b: Range<usize>,
    found: &mut Vec<(usize, usize)>,
) {
    let width = b.len() + 1;
    // The length of the longest one from each pair of positions to the ends.
    let mut table = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * width + j] = if old[a.start + i] == new[b.start + j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if old[a.start + i] == new[b.start + j] {
            found.push((a.start + i, b.start + j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn keeps_what_both_sides_have() {
        assert_eq!(
            matches(&["a", "b", "c"], &["a", "x", "c"]),
            [(0, 0), (2, 2)]
        );
        assert_eq!(matches(&["a", "b"], &["b", "a", "b"]), [(0, 1), (1, 2)]);
        assert_eq!(matches::<&str>(&[], &["a"]), []);
        assert_eq!(matches::<&str>(&["a"], &[]), []);
    }

    #[test]
    fn unrelated_long_inputs_finish_quickly() {
        let old: Vec<u32> = (0..20_000).collect();
        let new: Vec<u32> = (20_000..40_000).collect();
        let started = Instant::now();
        assert_eq!(matches(&old, &new), []);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn moved_and_repeated_items_stay_in_order() {
        // The longest run in the same order wins over an item that moved.
        assert_eq!(
            matches(&["m", "a", "b", "c", "."], &["a", "b", "c", "m", "!"]),
            [(1, 0), (2, 1), (3, 2)]
        );
        // Repeated items between items that occur once are matched too.
        assert_eq!(
            matches(&["1", "-", "-", "one", "2"], &["0", "-", "-", "one", "3"]),
            [(1, 1), (2, 2), (3, 3)]
        );
        // With no item that occurs once, the common subsequence is found.
        assert_eq!(
            matches(&["x", "y", "x", "y", "p"], &["y", "x", "y", "x", "q"]).len(),
            3
        );
    }

    #[test]
    fn a_long_edited_input_is_matched_quickly() {
        // Every tenth line is blank, and every seventh other line was rewritten.
        let line = |i: u32| if i % 10 == 0 { 0 } else { i };
        let old: Vec<u32> = (0..20_000).map(line).collect();
        let new: Vec<u32> = (0..20_000)
            .map(|i| if i % 7 == 0 { i + 100_000 } else { line(i) })
            .collect();
        let started = Instant::now();
        let found = matches(&old, &new);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(found.iter().all(|&(a, b)| old[a] == new[b]));
        assert!(found.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
        assert_eq!(
            found.len(),
            old.iter().zip(&new).filter(|(a, b)| a == b).count()
        );
    }
}
