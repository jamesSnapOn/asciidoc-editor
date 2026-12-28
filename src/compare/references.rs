//! What the references on a page lead to.
//!
//! A reference often says no more than a number that the page made, so another
//! number in it can mean two things. The place got another number, which is no
//! change, or the reference leads to another place, which is one. Only the
//! places themselves tell, once the blocks of both pages are paired.

use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use super::{
    matching::{Block, Pair, Ranges, changed_block_words, compare_with_references, show_the_same},
    tree::{Child, Tag, section_level},
};

/// The first and the last node of a place on a page.
pub(super) type Place = (usize, usize);

/// What a reference leads to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Aim {
    /// The name in the reference.
    name: String,
    /// `None` when no place on the page has the name.
    place: Option<Place>,
    /// Whether the place is a footnote.
    note: bool,
}

/// The places on a page that have a name.
pub(super) struct Places<'a> {
    named: HashMap<&'a str, Place>,
    /// The first nodes of the footnotes.
    notes: HashSet<usize>,
}

impl<'a> Places<'a> {
    pub(super) fn of(page: &'a Tag) -> Self {
        let mut places = Self {
            named: HashMap::new(),
            notes: HashSet::new(),
        };
        places.add(page);
        places
    }

    /// Adds what has a name in a tag, and says which node in it is the last.
    fn add(&mut self, tag: &'a Tag) -> usize {
        if tag.get("id") == Some("footnotes") {
            let notes = tag.tags().filter(|tag| tag.has_class("footnote"));
            self.notes.extend(notes.map(|tag| tag.place));
        }
        let mut last = tag.place;
        for child in &tag.children {
            last = match child {
                Child::Tag(tag) => self.add(tag),
                Child::Text(place, _) => *place,
            };
        }
        if let Some(name) = tag.get("id") {
            // As in a browser, the first one with a name has it.
            self.named
                .entry(name)
                .and_modify(|known| *known = (*known).min((tag.place, last)))
                .or_insert((tag.place, last));
        }
        // The name of a section stands on its heading.
        if section_level(tag).is_some()
            && let Some(heading) = tag
                .tags()
                .next()
                .filter(|tag| tag.heading_level().is_some())
            && let Some(known) = heading.get("id").and_then(|name| self.named.get_mut(name))
            && known.0 == heading.place
        {
            known.1 = last;
        }
        last
    }

    /// What on this page a link leads to. `None` for any other link.
    pub(super) fn led_to_by(&self, link: &Tag) -> Option<Aim> {
        let name = link.get("href")?.strip_prefix('#')?;
        if link.name != "a" || link.leads_home() {
            return None;
        }
        let place = self.named.get(name).copied();
        Some(Aim {
            name: name.to_owned(),
            place,
            note: place.is_some_and(|(first, _)| self.notes.contains(&first)),
        })
    }
}

/// A reference in a block.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lead {
    /// Its bytes in the block's text. There are none for a picture that leads
    /// somewhere.
    pub range: Range<usize>,
    /// Which of the page's targets it leads to.
    target: usize,
}

/// The references on a page.
#[derive(Default)]
pub(super) struct Links {
    /// Those in each block.
    leads: Vec<Vec<Lead>>,
    /// The blocks in the order of their first nodes.
    order: Vec<usize>,
    /// Where each block stands in `order`.
    positions: Vec<usize>,
    /// Each target with where its blocks stand in `order`.
    targets: Vec<(Aim, Range<usize>)>,
}

impl Links {
    /// `starts` has the first node of each block, and `found` the ranges of
    /// the references in it with what they lead to.
    pub(super) fn new(starts: &[usize], found: Vec<Vec<(Range<usize>, Aim)>>) -> Self {
        let mut order: Vec<usize> = (0..starts.len()).collect();
        order.sort_by_key(|&block| starts[block]);
        let mut positions = vec![0; order.len()];
        for (position, &block) in order.iter().enumerate() {
            positions[block] = position;
        }
        let mut targets = Vec::new();
        let mut known = BTreeMap::new();
        let mut target = |aim: Aim| {
            *known.entry(aim.clone()).or_insert_with(|| {
                let blocks = aim.place.map_or(0..0, |(first, last)| {
                    let from = order.partition_point(|&block| starts[block] < first);
                    let to = order.partition_point(|&block| starts[block] <= last);
                    if from < to {
                        return from..to;
                    }
                    // Inside a block, or between two.
                    let from = from.saturating_sub(1);
                    from..from + 1
                });
                targets.push((aim, blocks));
                targets.len() - 1
            })
        };
        let leads = found
            .into_iter()
            .map(|found| {
                let leads = found.into_iter().map(|(range, aim)| Lead {
                    range,
                    target: target(aim),
                });
                leads.collect()
            })
            .collect();
        Self {
            leads,
            order,
            positions,
            targets,
        }
    }
}

/// Finds the references that lead to another place than before, and makes the
/// pairs that have one a change. Gives their bytes in the two blocks of a pair,
/// by the place of that in `pairs`. A reference with other words isn't one of
/// them: the comparison of the words finds it.
pub(super) fn led_elsewhere<B: Borrow<Block>>(
    blocks: [&[B]; 2],
    links: [&Links; 2],
    pairs: &mut [Pair],
) -> HashMap<usize, [Ranges; 2]> {
    let mut found = HashMap::new();
    let mut targets = Targets {
        blocks,
        links,
        partners: [vec![None; blocks[0].len()], vec![None; blocks[1].len()]],
        known: HashMap::new(),
    };
    for pair in &*pairs {
        if let Pair::Same(i, j) | Pair::Changed(i, j) = *pair {
            targets.partners[0][i] = Some(j);
            targets.partners[1][j] = Some(i);
        }
    }
    for (at, pair) in pairs.iter_mut().enumerate() {
        let (Pair::Same(i, j) | Pair::Changed(i, j)) = *pair else {
            continue;
        };
        let leads = [&links[0].leads[i][..], &links[1].leads[j][..]];
        if leads.iter().all(|leads| leads.is_empty()) {
            continue;
        }
        let pair_of: [&Block; 2] = [blocks[0][i].borrow(), blocks[1][j].borrow()];
        let mut elsewhere = targets.elsewhere(pair_of, leads);
        // With other words around them, equal references may belong together in
        // another way.
        if elsewhere.iter().any(|leads| !leads.is_empty())
            && leads.iter().all(|leads| !leads.is_empty())
            && matches!(pair, Pair::Changed(..))
        {
            let ranges = leads.map(|leads| leads.iter().map(|lead| lead.range.clone()));
            let [from, to] = ranges.map(|ranges| ranges.collect::<Vec<_>>());
            compare_with_references(pair_of, [&from, &to], |old, new| {
                targets.same(leads[0][old].target, leads[1][new].target)
            });
            elsewhere = targets.elsewhere(pair_of, leads);
        }
        if elsewhere.iter().any(|leads| !leads.is_empty()) {
            *pair = Pair::Changed(i, j);
            found.insert(
                at,
                elsewhere.map(|leads| {
                    let ranges = leads.into_iter().map(|lead| lead.range.clone());
                    ranges.filter(|range| !range.is_empty()).collect()
                }),
            );
        }
    }
    found
}

/// The references in the text of a block that stays, each with its place in
/// that. The spaces don't count: they can be others and nothing marks them.
/// `changed` has the rest of the text.
fn among_kept<'a>(
    block: &Block,
    changed: &Ranges,
    leads: &'a [Lead],
) -> Vec<(Range<usize>, &'a Lead)> {
    let mut before = vec![0; block.text.len() + 1];
    let mut kept = 0;
    let mut changed = changed.iter().peekable();
    for (at, sign) in block.text.char_indices() {
        before[at] = kept;
        while changed.next_if(|range| range.end <= at).is_some() {}
        let stays = changed.peek().is_none_or(|range| at < range.start);
        // The number of the block itself is on neither page a part of this.
        kept += usize::from(stays && at >= block.number && !sign.is_whitespace());
    }
    before[block.text.len()] = kept;
    let places = leads
        .iter()
        .map(|lead| (before[lead.range.start]..before[lead.range.end], lead));
    places
        .filter(|(place, lead)| !place.is_empty() || lead.range.is_empty())
        .collect()
}

struct Targets<'a, B> {
    blocks: [&'a [B]; 2],
    links: [&'a Links; 2],
    /// For each block of a page, the one on the other page it is paired with.
    partners: [Vec<Option<usize>>; 2],
    known: HashMap<(usize, usize), bool>,
}

impl<B: Borrow<Block>> Targets<'_, B> {
    /// The references of two blocks that lead elsewhere, among those in the
    /// text that stays. The ones at the same words belong together.
    fn elsewhere<'l>(&mut self, pair: [&Block; 2], leads: [&'l [Lead]; 2]) -> [Vec<&'l Lead>; 2] {
        let (gone, added) = changed_block_words(pair[0], pair[1]);
        let stay = [
            among_kept(pair[0], &gone, leads[0]),
            among_kept(pair[1], &added, leads[1]),
        ];
        let mut elsewhere = [Vec::new(), Vec::new()];
        let (mut i, mut j) = (0, 0);
        loop {
            let (old, new) = match (stay[0].get(i), stay[1].get(j)) {
                (Some(old), Some(new)) => {
                    let (a, b) = (&old.0, &new.0);
                    match a == b || a.start.max(b.start) < a.end.min(b.end) {
                        true => (Some(old.1), Some(new.1)),
                        false if (a.end, a.start) < (b.end, b.start) => (Some(old.1), None),
                        false => (None, Some(new.1)),
                    }
                }
                (old, new) => (old.map(|old| old.1), new.map(|new| new.1)),
            };
            match (old, new) {
                (None, None) => return elsewhere,
                (Some(old), Some(new)) if self.same(old.target, new.target) => {}
                _ => {
                    elsewhere[0].extend(old);
                    elsewhere[1].extend(new);
                }
            }
            i += usize::from(old.is_some());
            j += usize::from(new.is_some());
        }
    }

    /// Whether a target on the old page and one on the new are the same place.
    fn same(&mut self, old: usize, new: usize) -> bool {
        if let Some(same) = self.known.get(&(old, new)) {
            return *same;
        }
        let same = self.compare(old, new);
        self.known.insert((old, new), same);
        same
    }

    fn compare(&self, old: usize, new: usize) -> bool {
        let [(from, _), (to, _)] = self.targets([old, new]);
        self.one_place(old, new) || from.note && to.note && self.one_note(old, new)
    }

    fn targets(&self, [old, new]: [usize; 2]) -> [&(Aim, Range<usize>); 2] {
        [&self.links[0].targets[old], &self.links[1].targets[new]]
    }

    /// Whether two footnotes say the same. A reader finds the same text at both,
    /// and of several such notes, any can be paired with any.
    fn one_note(&self, old: usize, new: usize) -> bool {
        let [(_, old), (_, new)] = self.targets([old, new]);
        let (Some(a), Some(b)) = (self.first(0, old), self.first(1, new)) else {
            return false;
        };
        // Its links can lead to different places with the same text.
        let (from, to) = (&self.links[0].leads[a], &self.links[1].leads[b]);
        show_the_same(self.blocks[0][a].borrow(), self.blocks[1][b].borrow())
            && from.len() == to.len()
            && (from.iter().zip(to)).all(|(from, to)| self.one_place(from.target, to.target))
    }

    /// Whether two targets are one place, by how the blocks are paired.
    fn one_place(&self, old: usize, new: usize) -> bool {
        let [(from, old), (to, new)] = self.targets([old, new]);
        let named = from.name == to.name;
        if from.place.is_none() || to.place.is_none() {
            return named && from.place == to.place;
        }
        let (Some(a), Some(b)) = (self.first(0, old), self.first(1, new)) else {
            return false;
        };
        // The first block of a place is its heading, its caption or its text.
        match (self.partners[0][a], self.partners[1][b]) {
            (Some(partner), _) if partner == b => true,
            // Both of them are still there, at other places.
            (Some(_), Some(_)) => false,
            // Written anew under its name. Or the same text that was moved past
            // others, which can't be paired.
            (None, None) if named || self.alike(a, b) => true,
            // Its beginning was replaced, or something was put before it.
            _ => {
                let mut blocks = self.links[0].order[old.clone()].iter();
                let place = |block: usize| self.links[1].positions[block];
                blocks.any(|&block| {
                    self.partners[0][block].is_some_and(|partner| new.contains(&place(partner)))
                })
            }
        }
    }

    /// The first block of a target.
    fn first(&self, side: usize, target: &Range<usize>) -> Option<usize> {
        self.links[side].order[target.clone()].first().copied()
    }

    fn alike(&self, a: usize, b: usize) -> bool {
        let (a, b) = (self.blocks[0][a].borrow(), self.blocks[1][b].borrow());
        a.kind == b.kind && a.text[a.number..] == b.text[b.number..] && a.pictures == b.pictures
    }
}

/// Puts two lists of ranges together, in order and without overlaps.
pub(super) fn joined(mut ranges: Ranges, more: &Ranges) -> Ranges {
    if more.is_empty() {
        return ranges;
    }
    ranges.extend(more.iter().cloned());
    ranges.sort_unstable_by_key(|range| range.start);
    let mut all = Ranges::new();
    for range in ranges {
        match all.last_mut() {
            Some(last) if range.start < last.end => last.end = last.end.max(range.end),
            _ => all.push(range),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_put_together_in_order() {
        assert_eq!(joined(vec![0..2], &vec![]), [0..2]);
        assert_eq!(
            joined(vec![4..6, 9..12], &vec![0..1, 5..8, 10..11]),
            [0..1, 4..8, 9..12]
        );
        // Two references beside each other are two changes.
        assert_eq!(joined(vec![0..2], &vec![2..4]), [0..2, 2..4]);
    }
}
