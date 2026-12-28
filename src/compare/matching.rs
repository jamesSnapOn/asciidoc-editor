//! Matches the blocks of two rendered pages, and the words inside a pair.
//!
//! Pure: it knows nothing of the page, so a caller reads the blocks from it
//! first.

use std::{
    borrow::{Borrow, Cow},
    cell::OnceCell,
    cmp::Ordering,
    collections::HashMap,
    ops::Range,
};

use crate::versions::diff::matches;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Heading,
    Caption,
    Paragraph,
    ListItem,
    Term,
    Row,
    Admonition,
    Code,
    Picture,
    Drawing,
    Other,
}

/// One block of a rendered page.
pub(crate) struct Block {
    pub kind: Kind,
    /// What the reader sees.
    pub text: String,
    /// How many bytes at the start of `text` the page numbered by itself, such
    /// as `Table 3. `. 0 when there are none, also for a number that the writer
    /// typed: only the page can tell the two apart.
    pub number: usize,
    /// The content ids of the pictures in it.
    pub pictures: String,
    /// The project path of its first picture.
    pub address: String,
    /// The markup without ids, `data-` attributes and picture addresses.
    pub look: String,
    /// Its changed words, once it is paired with a block whose references had a
    /// say in them. See [`compare_with_references`].
    pub changed: OnceCell<Ranges>,
}

/// What became of a block. The numbers are positions in the old page, the new
/// page, or both in that order.
#[derive(Debug, PartialEq)]
pub(crate) enum Pair {
    Same(usize, usize),
    Changed(usize, usize),
    Removed(usize),
    Added(usize),
}

/// Bytes in a block's text.
pub(crate) type Ranges = Vec<Range<usize>>;

/// The most pairs of blocks between two matches that are compared. With more
/// blocks than that allows, each is compared only with those near the same
/// place on the other page.
const PAIR_LIMIT: usize = 500_000;

/// The most bytes of text that all those comparisons read together. Pages with
/// very long blocks reach this before they reach the limit above.
const READ_LIMIT: u64 = 1_000_000_000;

/// The most pieces, words or else lines, that are compared on one side.
const PIECE_LIMIT: usize = 20_000;

/// The likeness of two blocks that say the same.
const ALIKE: u64 = 1_000_000;

/// Whether the two sides share at least 0.4 of all their words.
fn enough(shared: usize, all: usize) -> bool {
    5 * shared >= all
}

/// Pairs the blocks of two pages, in reading order. Where blocks were
/// replaced, the removed ones stand before the added ones.
pub(crate) fn match_blocks<B: Borrow<Block>>(old: &[B], new: &[B]) -> Vec<Pair> {
    let old: Vec<&Block> = old.iter().map(Borrow::borrow).collect();
    let new: Vec<&Block> = new.iter().map(Borrow::borrow).collect();
    let old_faces: Vec<Face> = old.iter().map(|block| Face::new(block)).collect();
    let new_faces: Vec<Face> = new.iter().map(|block| Face::new(block)).collect();
    let mut left = READ_LIMIT;
    let ends = (old.len(), new.len());
    let kept = fill(matches(&old_faces, &new_faces), ends, |a, b| {
        pair_changed(&old[a], &new[b], &mut left)
    });

    let mut pairs = Vec::with_capacity(old.len().max(new.len()));
    let (mut from_a, mut from_b) = (0, 0);
    for (i, j) in kept.into_iter().chain([ends]) {
        pairs.extend((from_a..i).map(Pair::Removed));
        pairs.extend((from_b..j).map(Pair::Added));
        if (i, j) != ends {
            let same = old_faces[i] == new_faces[j] && labels(old[i], new[j]).is_none();
            pairs.push(match same {
                true => Pair::Same(i, j),
                false => Pair::Changed(i, j),
            });
        }
        (from_a, from_b) = (i + 1, j + 1);
    }
    pairs
}

/// The pairs in `found`, and those that `pair` makes in each stretch between
/// two of them. `pair` counts from the start of its stretch.
fn fill(
    found: Vec<(usize, usize)>,
    ends: (usize, usize),
    mut pair: impl FnMut(Range<usize>, Range<usize>) -> Vec<(usize, usize)>,
) -> Vec<(usize, usize)> {
    let mut all = Vec::with_capacity(found.len());
    let (mut from_a, mut from_b) = (0, 0);
    for (i, j) in found.into_iter().chain([ends]) {
        let between = pair(from_a..i, from_b..j);
        all.extend(between.into_iter().map(|(x, y)| (from_a + x, from_b + y)));
        if (i, j) != ends {
            all.push((i, j));
        }
        (from_a, from_b) = (i + 1, j + 1);
    }
    all
}

impl Block {
    /// The number that the page gave the block, and the writer's own text.
    fn parts(&self) -> (&str, &str) {
        self.text
            .split_at_checked(self.number)
            .unwrap_or(("", &self.text))
    }
}

/// The labels in the numbers that the page gave two blocks, when they differ:
/// `Table` and `Tabell`. `None` when a number is missing, because numbering
/// that was turned on or off changes nothing that the writer wrote.
fn labels<'a>(old: &'a Block, new: &'a Block) -> Option<(&'a str, &'a str)> {
    fn label(number: &str) -> &str {
        let number = number.trim_end();
        number
            .rfind(char::is_whitespace)
            .map_or("", |end| number[..end].trim_end())
    }
    let (old, new) = (old.parts().0, new.parts().0);
    let labels = (label(old), label(new));
    (!old.is_empty() && !new.is_empty() && labels.0 != labels.1).then_some(labels)
}

/// What makes two blocks the same to a reader. The number that the page gives
/// a heading or a caption is left out: it changes when another one is added.
/// Its label is compared later, by `labels`.
#[derive(PartialEq, Eq, Hash)]
struct Face<'a> {
    kind: Kind,
    text: &'a str,
    pictures: &'a str,
    look: Cow<'a, str>,
}

impl<'a> Face<'a> {
    fn new(block: &'a Block) -> Self {
        let (number, text) = block.parts();
        Self {
            kind: block.kind,
            text,
            pictures: &block.pictures,
            look: without_number(&block.look, number),
        }
    }
}

/// Whether two blocks show the same, apart from a number of the page's own.
pub(super) fn show_the_same(old: &Block, new: &Block) -> bool {
    Face::new(old) == Face::new(new)
}

/// The markup without the number, which is the first text between the tags.
/// Unchanged when it starts with another text.
fn without_number<'a>(look: &'a str, number: &str) -> Cow<'a, str> {
    // Spaces are passed over: markup can have others than the text has.
    let mut number = number.chars().filter(|c| !c.is_whitespace()).peekable();
    if number.peek().is_none() {
        return Cow::Borrowed(look);
    }
    let mut kept = String::with_capacity(look.len());
    let mut left = look;
    while let Some(first) = left.chars().next() {
        let length = if first == '<' {
            let tag = left.find('>').map_or(left.len(), |end| end + 1);
            kept.push_str(&left[..tag]);
            tag
        } else {
            // What a browser escapes in a text that it writes as markup.
            let (sign, length) = [
                ("&amp;", '&'),
                ("&lt;", '<'),
                ("&gt;", '>'),
                ("&nbsp;", ' '),
            ]
            .into_iter()
            .find(|(escaped, _)| left.starts_with(escaped))
            .map_or((first, first.len_utf8()), |(escaped, sign)| {
                (sign, escaped.len())
            });
            if !sign.is_whitespace() && number.next() != Some(sign) {
                return Cow::Borrowed(look);
            }
            length
        };
        left = &left[length..];
        if number.peek().is_none() {
            kept.push_str(left.trim_start());
            return Cow::Owned(kept);
        }
    }
    Cow::Borrowed(look)
}

/// Pairs the blocks of a stretch in which none is the same on both sides.
fn pair_changed(old: &[&Block], new: &[&Block], left: &mut u64) -> Vec<(usize, usize)> {
    if band(old, new, *left).0 == new.len() {
        return most_alike(old, new, left);
    }
    // Too many to compare each with every other. Blocks that say the same hold
    // the pages together, also where much was added in one place.
    fill(same_text(old, new), (old.len(), new.len()), |a, b| {
        most_alike(&old[a], &new[b], left)
    })
}

/// With how many blocks of `new` each block of `old` is compared. 0 when even
/// one takes too long. Also how much of `left` that uses.
fn band(old: &[&Block], new: &[&Block], left: u64) -> (usize, u64) {
    if old.is_empty() || new.is_empty() {
        return (new.len(), 0);
    }
    // Every comparison takes some time, also with little text. Finding the
    // words takes longer than comparing them.
    let size = |side: &[&Block]| side.iter().map(|b| b.text.len() as u64 + 16).sum::<u64>();
    let (old_size, new_size) = (size(old), size(new));
    let (rows, columns) = (old.len() as u64, new.len() as u64);
    let cost = |band: usize| {
        let band = band as u64;
        let back = rows.min(band * rows / columns + 1);
        16 * (old_size + new_size) + band * old_size + back * new_size
    };
    let mut band = new.len().min(PAIR_LIMIT / old.len());
    // Half of what is left, so that one stretch doesn't take it all.
    while band > 0 && cost(band) > left / 2 {
        band /= 2;
    }
    (band, cost(band))
}

/// Pairs blocks in order so that their likeness has the highest total. In a
/// long stretch, only blocks near the same place are compared.
fn most_alike(old: &[&Block], new: &[&Block], left: &mut u64) -> Vec<(usize, usize)> {
    let (band, cost) = band(old, new, *left);
    if band == 0 {
        return Vec::new();
    }
    *left -= cost;

    let mut numbers = HashMap::new();
    let old: Vec<Content> = old.iter().map(|b| Content::new(b, &mut numbers)).collect();
    let new: Vec<Content> = new.iter().map(|b| Content::new(b, &mut numbers)).collect();
    // The first block of `new` that block `i` of `old` is compared with.
    let start = |i: usize| {
        let middle = (i as u64 * new.len() as u64 / old.len() as u64) as usize;
        middle.saturating_sub(band / 2).min(new.len() - band)
    };
    // One row for each block of `old`, and one after the last. A row has one
    // more place than the band, for the total when `i` is passed over.
    let width = band + 1;
    let place = |i: usize, j: usize| {
        let start = start(i);
        i * width + j.max(start) - start
    };
    let mut likeness = vec![0; old.len() * width];
    // The highest total from each pair of positions to the ends.
    let mut total = vec![0u64; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        let start = start(i);
        total[place(i, start + band)] = total[place(i + 1, start + band)];
        for j in (start..start + band).rev() {
            let here = old[i].likeness(&new[j]);
            let apart = total[place(i + 1, j)].max(total[place(i, j + 1)]);
            let at = place(i, j);
            likeness[at] = here;
            total[at] = match here {
                0 => apart,
                _ => apart.max(here + total[place(i + 1, j + 1)]),
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        j = j.max(start(i));
        let at = place(i, j);
        if likeness[at] > 0 && total[at] == likeness[at] + total[place(i + 1, j + 1)] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if total[at] == total[place(i + 1, j)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// Pairs only blocks that say the same, for when there are too many to compare.
fn same_text(old: &[&Block], new: &[&Block]) -> Vec<(usize, usize)> {
    fn key(block: &Block) -> (Kind, &str, &str) {
        match block.parts().1 {
            // Two blocks without a text are the same only by their pictures.
            "" if block.address.is_empty() => (block.kind, "", &block.pictures),
            "" => (block.kind, "", &block.address),
            text => (block.kind, text, ""),
        }
    }
    let old: Vec<_> = old.iter().map(|block| key(block)).collect();
    let new: Vec<_> = new.iter().map(|block| key(block)).collect();
    matches(&old, &new)
}

/// A block, ready to be compared with many others.
struct Content<'a> {
    block: &'a Block,
    text: &'a str,
    /// A number for each word, sorted.
    words: Vec<usize>,
    /// The same for the other signs, which count when there are no words.
    signs: Vec<usize>,
}

impl<'a> Content<'a> {
    fn new(block: &'a Block, numbers: &mut HashMap<&'a str, usize>) -> Self {
        let text = block.parts().1;
        let (mut words, mut signs) = (Vec::new(), Vec::new());
        for piece in split_words(text) {
            let list = match piece.sort {
                Sort::Word => &mut words,
                Sort::Sign => &mut signs,
                Sort::Space => continue,
            };
            let next = numbers.len();
            list.push(*numbers.entry(piece.text).or_insert(next));
        }
        words.sort_unstable();
        signs.sort_unstable();
        Self {
            block,
            text,
            words,
            signs,
        }
    }

    /// From 0, for blocks that don't belong together, to `ALIKE`.
    fn likeness(&self, other: &Self) -> u64 {
        if self.block.kind != other.block.kind {
            return 0;
        }
        let no_text = self.text.is_empty() && other.text.is_empty();
        if (no_text || self.block.kind == Kind::Picture)
            && !self.block.address.is_empty()
            && self.block.address == other.block.address
        {
            return ALIKE;
        }
        if no_text {
            return match self.block.pictures == other.block.pictures {
                true => ALIKE,
                false => 0,
            };
        }
        if self.text == other.text {
            return ALIKE;
        }
        let (a, b) = match self.words.is_empty() && other.words.is_empty() {
            true => (&self.signs, &other.signs),
            false => (&self.words, &other.words),
        };
        let all = a.len() + b.len();
        if !enough(a.len().min(b.len()), all) {
            return 0;
        }
        let shared = shared(a, b);
        match all > 0 && enough(shared, all) {
            true => 2 * shared as u64 * ALIKE / all as u64,
            false => 0,
        }
    }
}

/// How many items two sorted lists have in common.
fn shared(a: &[usize], b: &[usize]) -> usize {
    let (mut i, mut j, mut count) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                count += 1;
                i += 1;
                j += 1;
            }
        }
    }
    count
}

/// The changed words of a pair. In a number that the page gave a block, only
/// the label can be one of them.
pub(crate) fn changed_block_words(old: &Block, new: &Block) -> (Ranges, Ranges) {
    if let (Some(old), Some(new)) = (old.changed.get(), new.changed.get()) {
        return (old.clone(), new.clone());
    }
    let (mut a, mut b) = labels(old, new)
        .map(|(old, new)| changed_words(old, new))
        .unwrap_or_default();
    let ((old_number, old), (new_number, new)) = (old.parts(), new.parts());
    let (a_text, b_text) = changed_words(old, new);
    a.extend(after(a_text, old_number));
    b.extend(after(b_text, new_number));
    (a, b)
}

/// The ranges in a text that comes after `number`.
fn after(ranges: Ranges, number: &str) -> impl Iterator<Item = Range<usize>> {
    let length = number.len();
    ranges
        .into_iter()
        .map(move |range| range.start + length..range.end + length)
}

/// The largest table that is made to choose which words stay.
const TABLE_LIMIT: usize = 1_000_000;

/// What it is worth that a word stays, or a piece of a reference that leads to
/// the same place, or a sign. References often say the same, so theirs counts
/// for more than a word between them.
const WORD: u32 = 100;
const REFERENCE: u32 = 150;
const SIGN: u32 = 1;

/// Compares two blocks again so that references with the same words stay with
/// the ones that lead to the same place, and keeps the answer in the blocks for
/// [`changed_block_words`]. `references` has their bytes in the two texts, and
/// `same` says whether two of them lead to the same place.
pub(super) fn compare_with_references(
    [old, new]: [&Block; 2],
    references: [&[Range<usize>]; 2],
    mut same: impl FnMut(usize, usize) -> bool,
) {
    let ((old_number, old_text), (new_number, new_text)) = (old.parts(), new.parts());
    let Some((a, b)) = up_to_limit(split_words(old_text), split_words(new_text)) else {
        return;
    };
    // The pieces that a reader sees, each with its reference.
    let shown = |pieces: &[Piece], number: &str, references: &[Range<usize>]| -> Vec<_> {
        let mut references = references.iter().enumerate().peekable();
        let mut shown = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let start = piece.start + number.len();
            while references.next_if(|(_, it)| it.end <= start).is_some() {}
            let inside = references.peek();
            let inside = inside.filter(|(_, it)| it.start < start + piece.text.len());
            if piece.sort != Sort::Space {
                shown.push((at, inside.map(|(reference, _)| *reference)));
            }
        }
        shown
    };
    let (a_shown, b_shown) = (
        shown(&a, old_number, references[0]),
        shown(&b, new_number, references[1]),
    );
    let worth = |i: usize, j: usize| {
        let ((x, from), (y, to)) = (a_shown[i], b_shown[j]);
        if a[x].text != b[y].text {
            return None;
        }
        match (from, to) {
            (None, None) if a[x].sort == Sort::Word => Some(WORD),
            (None, None) => Some(SIGN),
            (Some(from), Some(to)) if same(from, to) => Some(REFERENCE),
            _ => None,
        }
    };
    let Some(shared) = best_pairs(a_shown.len(), b_shown.len(), worth) else {
        return;
    };
    let shared = shared
        .into_iter()
        .map(|(i, j)| (a_shown[i].0, b_shown[j].0));
    // What is left between them stays by its text alone, as in other blocks.
    let stays = fill(shared.collect(), (a.len(), b.len()), |x, y| {
        let (a, b) = (&a[x], &b[y]);
        with_the_rest(words_that_stay(a, b).0, a, b)
    });
    let (gone, added) = that_changed([old_text, new_text], [&a, &b], stays);
    let (mut from, mut to) = labels(old, new)
        .map(|(old, new)| changed_words(old, new))
        .unwrap_or_default();
    from.extend(after(gone, old_number));
    to.extend(after(added, new_number));
    let _ = old.changed.set(from);
    let _ = new.changed.set(to);
}

/// The pairs of items, in order on both sides, that are worth the most
/// together. Of several ways, the one that keeps more neighbours together, and
/// then the first. `None` when there are too many items to compare.
fn best_pairs(
    old: usize,
    new: usize,
    mut worth: impl FnMut(usize, usize) -> Option<u32>,
) -> Option<Vec<(usize, usize)>> {
    let (mut from, mut to) = (0, [old, new]);
    if old.saturating_mul(new) > TABLE_LIMIT {
        while from < old.min(new) && worth(from, from).is_some() {
            from += 1;
        }
        while from < to[0].min(to[1]) && worth(to[0] - 1, to[1] - 1).is_some() {
            to = to.map(|to| to - 1);
        }
    }
    let (rows, columns) = (to[0] - from, to[1] - from);
    if rows.saturating_mul(columns) > TABLE_LIMIT {
        return None;
    }

    // Neighbours only decide between ways that are worth the same.
    let scale = 3 * rows.min(columns) as u32 + 3;
    let cell = |i: usize, j: usize| i * (columns + 1) + j;
    let end = cell(rows, columns);
    let mut worths = vec![0; end + 1];
    // The most from each two items on, and the most when those two are a pair.
    let mut most = vec![0; end + 1];
    let mut paired = vec![0; end + 1];
    // What it adds that a pair comes right after another: more than to stand at
    // an end of both. A reference belongs to the signs around it more than
    // those do to others.
    let close = |worths: &[u32], at: usize, next: usize| {
        2 + u32::from(worths[at] == REFERENCE || worths[next] == REFERENCE)
    };
    for i in (0..rows).rev() {
        for j in (0..columns).rev() {
            let (at, next) = (cell(i, j), cell(i + 1, j + 1));
            if let Some(worth) = worth(from + i, from + j) {
                worths[at] = worth;
                let beside = match paired[next] {
                    0 => u32::from(next == end),
                    more => more + close(&worths, at, next),
                };
                paired[at] = worth * scale + beside.max(most[next]) + u32::from(at == 0);
            }
            most[at] = paired[at]
                .max(most[cell(i + 1, j)])
                .max(most[cell(i, j + 1)]);
        }
    }

    let mut pairs: Vec<_> = (0..from).map(|at| (at, at)).collect();
    let (mut i, mut j, mut beside) = (0, 0, false);
    while i < rows && j < columns {
        let (at, next) = (cell(i, j), cell(i + 1, j + 1));
        if beside || paired[at] == most[at] && paired[at] > 0 {
            pairs.push((from + i, from + j));
            beside = paired[next] > 0 && paired[next] + close(&worths, at, next) >= most[next];
            (i, j) = (i + 1, j + 1);
        } else if most[cell(i + 1, j)] == most[at] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs.extend((to[0]..old).zip(to[1]..new));
    Some(pairs)
}

/// The words of `old` that are gone, and the words of `new` that are new.
///
/// Texts with little in common are marked whole, because a word shared here
/// and there only makes them harder to read. A change in the spaces alone
/// marks nothing. A very long text is compared by lines instead of words, and
/// marked whole when it has too many of those too.
pub(crate) fn changed_words(old: &str, new: &str) -> (Ranges, Ranges) {
    if old == new {
        return Default::default();
    }
    let whole = || (whole(old), whole(new));
    let Some((a, b)) = up_to_limit(split_words(old), split_words(new))
        .or_else(|| up_to_limit(split_lines(old), split_lines(new)))
    else {
        return whole();
    };

    let (words, all) = words_that_stay(&a, &b);
    if !enough(words.len(), all) {
        return whole();
    }
    let stays = with_the_rest(words, &a, &b);
    that_changed([old, new], [&a, &b], stays)
}

/// The pairs of words that stay, and how many words there are on both sides.
///
/// Words are matched first. Spaces and signs occur so often that they would
/// otherwise pull apart words that belong together.
fn words_that_stay(a: &[Piece], b: &[Piece]) -> (Vec<(usize, usize)>, usize) {
    let has_words = a.iter().chain(b).any(|piece| piece.sort == Sort::Word);
    let counted = if has_words { Sort::Word } else { Sort::Sign };
    let positions = |pieces: &[Piece]| -> Vec<usize> {
        (0..pieces.len())
            .filter(|&at| pieces[at].sort == counted)
            .collect()
    };
    let (a_words, b_words) = (positions(a), positions(b));
    let (a_texts, b_texts) = (texts(a), texts(b));
    let shared = matches(
        &a_words.iter().map(|&at| a_texts[at]).collect::<Vec<_>>(),
        &b_words.iter().map(|&at| b_texts[at]).collect::<Vec<_>>(),
    );
    let shared = shared.into_iter().map(|(x, y)| (a_words[x], b_words[y]));
    (shared.collect(), a_words.len() + b_words.len())
}

/// Adds what stays between the pairs in `found`.
fn with_the_rest(found: Vec<(usize, usize)>, a: &[Piece], b: &[Piece]) -> Vec<(usize, usize)> {
    let (a_texts, b_texts) = (texts(a), texts(b));
    fill(found, (a.len(), b.len()), |x, y| {
        matches(&a_texts[x], &b_texts[y])
    })
}

/// What isn't in the pairs that stay.
fn that_changed(
    [old, new]: [&str; 2],
    [a, b]: [&[Piece]; 2],
    stays: Vec<(usize, usize)>,
) -> (Ranges, Ranges) {
    let (mut a_stays, mut b_stays) = (vec![false; a.len()], vec![false; b.len()]);
    for (i, j) in stays {
        a_stays[i] = true;
        b_stays[j] = true;
    }
    (joined(old, a, &a_stays), joined(new, b, &b_stays))
}

/// All of a text except the spaces around it.
fn whole(text: &str) -> Ranges {
    let start = text.len() - text.trim_start().len();
    let length = text.trim().len();
    match length {
        0 => Vec::new(),
        _ => std::iter::once(start..start + length).collect(),
    }
}

/// The pieces that didn't stay, with those joined that have only spaces
/// between them.
fn joined(text: &str, pieces: &[Piece], stays: &[bool]) -> Ranges {
    let mut ranges = Ranges::new();
    for (piece, stays) in pieces.iter().zip(stays) {
        if *stays || piece.sort == Sort::Space {
            continue;
        }
        let end = piece.start + piece.text.len();
        match ranges.last_mut() {
            Some(last) if text[last.end..piece.start].trim().is_empty() => last.end = end,
            _ => ranges.push(piece.start..end),
        }
    }
    ranges
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Word,
    Space,
    Sign,
}

/// A part of a text, at `start` bytes from its beginning.
struct Piece<'a> {
    sort: Sort,
    start: usize,
    text: &'a str,
}

/// What to compare the pieces by. All spaces are the same: a page shows a line
/// break in a paragraph as a space.
fn texts<'a>(pieces: &[Piece<'a>]) -> Vec<&'a str> {
    pieces
        .iter()
        .map(|piece| match piece.sort {
            Sort::Space => " ",
            _ => piece.text,
        })
        .collect()
}

/// The pieces of both sides, unless one side has too many.
fn up_to_limit<'a>(
    old: impl Iterator<Item = Piece<'a>>,
    new: impl Iterator<Item = Piece<'a>>,
) -> Option<(Vec<Piece<'a>>, Vec<Piece<'a>>)> {
    let old: Vec<_> = old.take(PIECE_LIMIT + 1).collect();
    let new: Vec<_> = new.take(PIECE_LIMIT + 1).collect();
    (old.len().max(new.len()) <= PIECE_LIMIT).then_some((old, new))
}

/// Runs of letters and digits, runs of spaces, and single other characters.
fn split_words(text: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut start = 0;
    std::iter::from_fn(move || {
        let left = &text[start..];
        let first = left.chars().next()?;
        let (sort, length) = if first.is_whitespace() {
            (Sort::Space, left.len() - left.trim_start().len())
        } else if first.is_alphanumeric() {
            (Sort::Word, word_length(left))
        } else {
            (Sort::Sign, sign_length(left))
        };
        let piece = Piece {
            sort,
            start,
            text: &left[..length],
        };
        start += length;
        Some(piece)
    })
}

/// The lines without the spaces at their ends. An empty line counts as a space.
fn split_lines(text: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut next = 0;
    text.split_inclusive('\n').map(move |line| {
        let shown = line.trim();
        let start = next + line.len() - line.trim_start().len();
        next += line.len();
        match shown {
            "" => Piece {
                sort: Sort::Space,
                start: next - line.len(),
                text: line,
            },
            _ => Piece {
                sort: Sort::Word,
                start,
                text: shown,
            },
        }
    })
}

/// How far the word at the start of `text` goes. `2,5`, `1.2` and `don't` are
/// one word each.
fn word_length(text: &str) -> usize {
    let mut end = 0;
    let mut last = ' ';
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map_or(' ', |&(_, next)| next);
        let inside = match c {
            '\'' | '\u{2019}' => last.is_alphanumeric() && next.is_alphanumeric(),
            '.' | ',' => last.is_ascii_digit() && next.is_ascii_digit(),
            _ => c.is_alphanumeric() || belongs_to_previous(c),
        };
        if !inside {
            break;
        }
        end = at + c.len_utf8();
        if !belongs_to_previous(c) {
            last = c;
        }
    }
    end
}

/// How far the sign at the start of `text` goes. An emoji can be several signs
/// with joiners between them.
fn sign_length(text: &str) -> usize {
    let mut end = 0;
    let mut last = JOINER;
    for (at, c) in text.char_indices() {
        let joined = last == JOINER && !c.is_whitespace() && !c.is_alphanumeric();
        if !joined && !belongs_to_previous(c) {
            break;
        }
        end = at + c.len_utf8();
        last = c;
    }
    end
}

/// Makes one emoji of those around it.
const JOINER: char = '\u{200d}';

/// Whether a character shows only as a part of the one before it, or not at
/// all.
fn belongs_to_previous(c: char) -> bool {
    matches!(
        c,
        // A soft hyphen, and joiners.
        '\u{ad}' | '\u{200c}' | JOINER
        // Accents of their own, and the frame of a keycap.
        | '\u{300}'..='\u{36f}' | '\u{20e3}'
        // The choice between a sign and its emoji, skin tones, and the letters
        // in some flags.
        | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pair::{Added, Changed, Removed, Same};
    use std::time::{Duration, Instant};

    fn block(kind: Kind, text: &str) -> Block {
        Block {
            kind,
            text: text.into(),
            number: 0,
            pictures: String::new(),
            address: String::new(),
            look: format!("<p>{text}</p>"),
            changed: OnceCell::new(),
        }
    }

    fn paragraphs(texts: &[&str]) -> Vec<Block> {
        texts
            .iter()
            .map(|text| block(Kind::Paragraph, text))
            .collect()
    }

    fn picture(address: &str, content: &str) -> Block {
        Block {
            pictures: content.into(),
            address: address.into(),
            look: "<div><img></div>".into(),
            ..block(Kind::Picture, "")
        }
    }

    /// The changed words themselves, which are easier to read than bytes.
    fn words<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
        let (a, b) = changed_words(old, new);
        (
            a.into_iter().map(|range| &old[range]).collect(),
            b.into_iter().map(|range| &new[range]).collect(),
        )
    }

    /// Every block once, and in reading order on both sides.
    fn assert_complete(pairs: &[Pair], old: usize, new: usize) {
        let (mut i, mut j) = (0, 0);
        let mut added = false;
        for pair in pairs {
            let (a, b) = match *pair {
                Same(a, b) | Changed(a, b) => (Some(a), Some(b)),
                Removed(a) => (Some(a), None),
                Added(b) => (None, Some(b)),
            };
            assert!(!(added && b.is_none()), "removed after added: {pairs:?}");
            added = a.is_none();
            if let Some(a) = a {
                assert_eq!(a, i);
                i += 1;
            }
            if let Some(b) = b {
                assert_eq!(b, j);
                j += 1;
            }
        }
        assert_eq!((i, j), (old, new));
    }

    #[test]
    fn unchanged_blocks_stay_matched_around_an_insertion() {
        let old = paragraphs(&["Open the lid.", "Fill the tank."]);
        let new = paragraphs(&["Open the lid.", "Wear gloves!", "Fill the tank."]);
        assert_eq!(match_blocks(&old, &new), [Same(0, 0), Added(1), Same(1, 2)]);
        assert_eq!(
            match_blocks(&new, &old),
            [Same(0, 0), Removed(1), Same(2, 1)]
        );
        assert_eq!(match_blocks(&[], &old), [Added(0), Added(1)]);
        assert_eq!(match_blocks(&old, &[]), [Removed(0), Removed(1)]);
    }

    #[test]
    fn a_reworded_paragraph_is_one_change() {
        let (old, new) = ("Make sure the hatch is shut.", "Make sure the hatch locks.");
        assert_eq!(
            match_blocks(&paragraphs(&[old]), &paragraphs(&[new])),
            [Changed(0, 0)]
        );
        assert_eq!(words(old, new), (vec!["is shut"], vec!["locks"]));
    }

    #[test]
    fn unrelated_paragraphs_are_removed_and_added() {
        let old = paragraphs(&["Store the pump in a dry room, away from frost."]);
        let new = paragraphs(&["Contact your dealer, who orders spare parts."]);
        assert_eq!(match_blocks(&old, &new), [Removed(0), Added(0)]);
    }

    #[test]
    fn a_removed_block_stands_before_what_was_added_there() {
        let old = paragraphs(&[
            "Start.",
            "Grease every bearing.",
            "Lift both handles.",
            "End.",
        ]);
        let new = paragraphs(&[
            "Start.",
            "Charge batteries overnight.",
            "Call support.",
            "End.",
        ]);
        assert_eq!(
            match_blocks(&old, &new),
            [
                Same(0, 0),
                Removed(1),
                Removed(2),
                Added(1),
                Added(2),
                Same(3, 3)
            ]
        );
    }

    #[test]
    fn a_moved_section_is_removed_and_added() {
        let old = paragraphs(&[
            "Safety",
            "Wear gloves.",
            "Usage",
            "Press start.",
            "Wait here.",
        ]);
        let new = paragraphs(&[
            "Usage",
            "Press start.",
            "Wait here.",
            "Safety",
            "Wear gloves.",
        ]);
        assert_eq!(
            match_blocks(&old, &new),
            [
                Removed(0),
                Removed(1),
                Same(2, 0),
                Same(3, 1),
                Same(4, 2),
                Added(3),
                Added(4)
            ]
        );
    }

    #[test]
    fn a_list_item_never_matches_a_paragraph() {
        let old = [block(Kind::ListItem, "Open the lid.")];
        let new = [block(Kind::Paragraph, "Open the lid.")];
        assert_eq!(match_blocks(&old, &new), [Removed(0), Added(0)]);
    }

    #[test]
    fn the_most_alike_blocks_are_paired() {
        let old = paragraphs(&["Turn the red valve to the left."]);
        let new = paragraphs(&[
            "Turn the pump on, then to the left.",
            "Turn the red valve to the right.",
        ]);
        assert_eq!(match_blocks(&old, &new), [Added(0), Changed(0, 1)]);
    }

    fn numbered(kind: Kind, number: &str, text: &str) -> Block {
        Block {
            number: number.len(),
            ..block(kind, &format!("{number}{text}"))
        }
    }

    #[test]
    fn renumbered_headings_are_unchanged() {
        for (kind, old, new, text) in [
            (Kind::Heading, "2. ", "3. ", "Vents"),
            (Kind::Heading, "1.2. ", "1.10. ", "Vents"),
            (Kind::Heading, "Appendix A: ", "Appendix B: ", "Vents"),
            (Kind::Heading, "", "1. ", "Vents"),
            (Kind::Caption, "Table 1. ", "Table 2. ", "Water"),
            (Kind::Caption, "Tabell 9. ", "Tabell 10. ", "Vatten"),
        ] {
            let pairs = match_blocks(&[numbered(kind, old, text)], &[numbered(kind, new, text)]);
            assert_eq!(pairs, [Same(0, 0)], "{old} / {new}");
        }
        // The number may have markup of its own, and escaped signs.
        let marked = |digit: u8, text: &str| Block {
            look: format!("<h2 class=\"h2\"><b>Q&amp;A&nbsp;{digit}.</b> {text}</h2>"),
            ..numbered(Kind::Heading, &format!("Q&A {digit}. "), "Vents")
        };
        let old = [marked(2, "Vents")];
        assert_eq!(match_blocks(&old, &[marked(3, "Vents")]), [Same(0, 0)]);
        assert_eq!(
            match_blocks(&old, &[marked(3, "<i>Vents</i>")]),
            [Changed(0, 0)]
        );
    }

    #[test]
    fn a_number_that_the_writer_typed_is_a_change() {
        for (kind, old, new) in [
            (Kind::Caption, "Valve 3. Closed", "Valve 4. Closed"),
            (Kind::Heading, "Valve 3. Closed", "Valve 4. Closed"),
            (Kind::Heading, "2. Vents", "3. Vents"),
            (Kind::Paragraph, "2. Vents", "3. Vents"),
        ] {
            let (old, new) = (block(kind, old), block(kind, new));
            let (a, b) = changed_block_words(&old, &new);
            assert_eq!((a.len(), b.len()), (1, 1));
            assert!(old.text[a[0].clone()].parse::<u8>().is_ok());
            assert!(new.text[b[0].clone()].parse::<u8>().is_ok());
            assert_eq!(match_blocks(&[old], &[new]), [Changed(0, 0)]);
        }
    }

    #[test]
    fn a_number_from_the_page_is_never_marked() {
        let old = numbered(Kind::Caption, "Table 9. ", "Water for pumps");
        let new = numbered(Kind::Caption, "Table 10. ", "Water for fans");
        let (a, b) = changed_block_words(&old, &new);
        assert_eq!((a.len(), b.len()), (1, 1));
        assert_eq!(&old.text[a[0].clone()], "pumps");
        assert_eq!(&new.text[b[0].clone()], "fans");
        assert_eq!(match_blocks(&[old], &[new]), [Changed(0, 0)]);
        // Nor when the whole text is.
        let old = numbered(Kind::Heading, "1. ", "Safety");
        let new = numbered(Kind::Heading, "2. ", "Storage");
        assert_eq!(
            changed_block_words(&old, &new),
            (whole_after(3, "Safety"), whole_after(3, "Storage"))
        );
    }

    fn whole_after(number: usize, text: &str) -> Ranges {
        std::iter::once(number..number + text.len()).collect()
    }

    #[test]
    fn a_replaced_picture_is_a_change() {
        let old = [picture("art/pump.png", "one")];
        assert_eq!(
            match_blocks(&old, &[picture("art/pump.png", "two")]),
            [Changed(0, 0)]
        );
        assert_eq!(
            match_blocks(&old, &[picture("art/fan.png", "three")]),
            [Removed(0), Added(0)]
        );
        // Only its file has another name.
        assert_eq!(
            match_blocks(&old, &[picture("images/pump.png", "one")]),
            [Same(0, 0)]
        );
    }

    #[test]
    fn a_picture_inside_a_text_counts() {
        let row = |content: &str| Block {
            pictures: content.into(),
            address: "icons/ok.svg".into(),
            ..block(Kind::Row, "Ready")
        };
        assert_eq!(match_blocks(&[row("one")], &[row("two")]), [Changed(0, 0)]);
    }

    #[test]
    fn a_formatting_change_is_a_change_without_words() {
        let old = block(Kind::Paragraph, "Shut the hatch.");
        let new = Block {
            look: "<p>Shut the <strong>hatch</strong>.</p>".into(),
            ..block(Kind::Paragraph, "Shut the hatch.")
        };
        let ranges = changed_words(&old.text, &new.text);
        assert_eq!(match_blocks(&[old], &[new]), [Changed(0, 0)]);
        assert_eq!(ranges, (vec![], vec![]));
    }

    #[test]
    fn words_with_accents_keep_character_boundaries() {
        assert_eq!(
            words(
                "Stäng den blå luckan före körning.",
                "Stäng den gröna luckan före körning."
            ),
            (vec!["blå"], vec!["gröna"])
        );
        // The same letters written as a letter and a separate accent.
        assert_eq!(
            words("Un cafe\u{301} noir ici.", "Un cafe noir ici."),
            (vec!["cafe\u{301}"], vec!["cafe"])
        );
        assert_eq!(
            words("Klar 👍 nu då", "Klar 🎉 nu då"),
            (vec!["👍"], vec!["🎉"])
        );
    }

    #[test]
    fn changed_words_are_whole_and_apart() {
        // Two changes around a word that stayed.
        assert_eq!(
            words(
                "Turn the red valve slowly to the left.",
                "Turn the blue valve quickly to the left."
            ),
            (vec!["red", "slowly"], vec!["blue", "quickly"])
        );
        // Two changed words in a row are one change.
        assert_eq!(
            words("Lift the old red hatch up.", "Lift the new blue hatch up."),
            (vec!["old red"], vec!["new blue"])
        );
        assert_eq!(
            words(
                "Kontrollera kylvattenpumpen varje dag.",
                "Kontrollera kylvattenpumpar varje dag."
            ),
            (vec!["kylvattenpumpen"], vec!["kylvattenpumpar"])
        );
        // A word that occurs more often on one side still counts as shared.
        assert_eq!(
            words("the a the b c d", "x y the z b c d"),
            (vec!["the a"], vec!["x y", "z"])
        );
    }

    #[test]
    fn numbers_and_apostrophes_belong_to_their_word() {
        assert_eq!(
            words("Tighten to 35 Nm.", "Tighten to 40 Nm."),
            (vec!["35"], vec!["40"])
        );
        assert_eq!(
            words("Fyll på 2,5 liter vatten.", "Fyll på 2,75 liter vatten."),
            (vec!["2,5"], vec!["2,75"])
        );
        assert_eq!(
            words("Use version 1.2 of it.", "Use version 1.3 of it."),
            (vec!["1.2"], vec!["1.3"])
        );
        for apostrophe in ['\'', '\u{2019}'] {
            let old = format!("It doesn{apostrophe}t open now.");
            assert_eq!(
                words(&old, "It does open now."),
                (vec![&old[3..old.len() - 10]], vec!["does"])
            );
        }
        // Punctuation at the end of a number or a word stays outside it.
        assert_eq!(
            words("Fill in 5, then 'stop'.", "Fill in 6, then 'wait'."),
            (vec!["5", "stop"], vec!["6", "wait"])
        );
    }

    #[test]
    fn a_change_has_no_spaces_at_its_ends() {
        assert_eq!(
            words("Shut the hatch.", "Shut the front hatch."),
            (vec![], vec!["front"])
        );
        assert_eq!(
            words("Shut the hatch", "Shut the hatch and wait "),
            (vec![], vec!["and wait"])
        );
        assert_eq!(
            words(" Now shut the hatch", "shut the hatch"),
            (vec!["Now"], vec![])
        );
        // More space between the same words is no changed word.
        assert_eq!(
            words("Shut the hatch", "Shut  the\nhatch"),
            (vec![], vec![])
        );
        assert_eq!(words("", " Shut it "), (vec![], vec!["Shut it"]));
        assert_eq!(words("", "  "), (vec![], vec![]));
    }

    #[test]
    fn a_text_with_little_in_common_is_marked_whole() {
        assert_eq!(
            words(" Store it dry.", "Call the dealer, it helps."),
            (vec!["Store it dry."], vec!["Call the dealer, it helps."])
        );
        // Signs count where there are no words at all.
        assert_eq!(words("( ) + -", "( ) + *"), (vec!["-"], vec!["*"]));
    }

    #[test]
    fn a_rewritten_long_document_is_matched_quickly() {
        let page = |side: &str| -> Vec<Block> {
            (0..5_000)
                .map(|n| {
                    block(
                        Kind::Paragraph,
                        &format!("{side}{n} has {side}words{n} in it"),
                    )
                })
                .collect()
        };
        let (old, new) = (page("old"), page("new"));
        let started = Instant::now();
        let pairs = match_blocks(&old, &new);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_complete(&pairs, old.len(), new.len());
    }

    #[test]
    fn a_long_restyled_document_keeps_its_blocks() {
        // Too much for comparing every block with every other.
        let page = |look: &str| -> Vec<Block> {
            (0..1_000)
                .map(|n| Block {
                    look: look.into(),
                    ..match n % 10 {
                        0 => picture(&format!("art/{n}.png"), look),
                        _ => block(Kind::ListItem, &format!("Part {n}")),
                    }
                })
                .collect()
        };
        let pairs = match_blocks(&page("a"), &page("b"));
        let expected: Vec<Pair> = (0..1_000).map(|n| Changed(n, n)).collect();
        assert_eq!(pairs, expected);
    }

    #[test]
    fn a_change_in_every_row_of_a_long_table_pairs_the_rows() {
        let table = |torque: u32| -> Vec<Block> {
            (0..300)
                .map(|n| block(Kind::Row, &format!("Bolt {n} M{} {torque} Nm", n % 9)))
                .collect()
        };
        let (old, new) = (table(35), table(40));
        let expected: Vec<Pair> = (0..300).map(|n| Changed(n, n)).collect();
        assert_eq!(match_blocks(&old, &new), expected);
    }

    #[test]
    fn a_renamed_term_in_a_long_chapter_pairs_the_paragraphs() {
        let chapter = |term: &str| -> Vec<Block> {
            (0..1_000)
                .map(|n| {
                    let text = format!("Step {n}: open the {term} and wait for signal {n}.");
                    block(Kind::Paragraph, &text)
                })
                .collect()
        };
        let (old, mut new) = (chapter("valve"), chapter("tap"));
        new.insert(400, block(Kind::Paragraph, "Never work alone here."));
        let started = Instant::now();
        let pairs = match_blocks(&old, &new);
        assert!(started.elapsed() < Duration::from_secs(2));
        let mut expected: Vec<Pair> = (0..1_000)
            .map(|n| Changed(n, n + usize::from(n >= 400)))
            .collect();
        expected.insert(400, Added(400));
        assert_eq!(pairs, expected);
    }

    #[test]
    fn a_word_in_every_paragraph_of_a_book_pairs_them_all() {
        let filler = "The pump runs until the tank is full and then it stops. ".repeat(12);
        let book = |term: &str| -> Vec<Block> {
            (0..12 * 301)
                .map(|n| match n % 301 {
                    0 => block(Kind::Heading, &format!("Chapter {}", n / 301)),
                    _ => block(Kind::Paragraph, &format!("Step {n}: {term}. {filler}")),
                })
                .collect()
        };
        let (old, new) = (book("valve"), book("tap"));
        let started = Instant::now();
        let pairs = match_blocks(&old, &new);
        assert!(started.elapsed() < Duration::from_secs(6));
        let missed = pairs.iter().filter(|pair| matches!(pair, Removed(_)));
        assert_eq!(missed.count(), 0);
        assert_eq!(pairs.len(), 12 * 301);
    }

    #[test]
    fn edits_far_apart_among_equal_rows_leave_the_rest_matched() {
        let old: Vec<Block> = (0..3_000).map(|_| block(Kind::Row, "Checked OK")).collect();
        let mut new: Vec<Block> = (0..3_000).map(|_| block(Kind::Row, "Checked OK")).collect();
        new[10] = block(Kind::Row, "Checked twice");
        new[2_990] = block(Kind::Row, "Checked late");
        new.insert(1_500, block(Kind::Row, "Replaced by hand"));
        let pairs = match_blocks(&old, &new);
        assert_complete(&pairs, old.len(), new.len());
        let same = pairs.iter().filter(|pair| matches!(pair, Same(..)));
        assert_eq!(same.count(), 2_998);
        assert!(pairs.contains(&Added(1_500)));
        assert!(pairs.contains(&Changed(10, 10)) && pairs.contains(&Changed(2_990, 2_991)));
    }

    #[test]
    fn another_caption_label_is_a_change() {
        for (kind, old, new, marked) in [
            (
                Kind::Caption,
                "Table 3. ",
                "Tabell 3. ",
                (vec!["Table"], vec!["Tabell"]),
            ),
            (
                Kind::Caption,
                "Table 3. ",
                "Tabell 4. ",
                (vec!["Table"], vec!["Tabell"]),
            ),
            (
                Kind::Heading,
                "Appendix A: ",
                "Bilaga A: ",
                (vec!["Appendix"], vec!["Bilaga"]),
            ),
            (
                Kind::Heading,
                "1. ",
                "Chapter 1. ",
                (vec![], vec!["Chapter"]),
            ),
        ] {
            let (old, new) = (numbered(kind, old, "Water"), numbered(kind, new, "Water"));
            let (a, b) = changed_block_words(&old, &new);
            let a: Vec<&str> = a.into_iter().map(|range| &old.text[range]).collect();
            let b: Vec<&str> = b.into_iter().map(|range| &new.text[range]).collect();
            assert_eq!((a, b), marked);
            assert_eq!(match_blocks(&[old], &[new]), [Changed(0, 0)]);
        }
        // Numbering turned on or off changes nothing that the writer wrote.
        let old = numbered(Kind::Caption, "Table 3. ", "Water");
        let new = numbered(Kind::Caption, "", "Water");
        assert_eq!(changed_block_words(&old, &new), (vec![], vec![]));
        assert_eq!(match_blocks(&[old], &[new]), [Same(0, 0)]);
    }

    #[test]
    fn invisible_signs_stay_inside_their_word_or_emoji() {
        assert_eq!(
            words(
                "Fyll på kyl\u{ad}vatten nu igen.",
                "Fyll på kyl\u{ad}medel nu igen."
            ),
            (vec!["kyl\u{ad}vatten"], vec!["kyl\u{ad}medel"])
        );
        // One emoji made of two with a joiner, and one with a skin tone.
        assert_eq!(
            words("Klar 👩\u{200d}🔧 nu då", "Klar 👩\u{200d}🚒 nu då"),
            (vec!["👩\u{200d}🔧"], vec!["👩\u{200d}🚒"])
        );
        assert_eq!(
            words("Klar 👍🏻 nu då", "Klar 👍🏿 nu då"),
            (vec!["👍🏻"], vec!["👍🏿"])
        );
    }

    #[test]
    fn long_blocks_are_matched_quickly() {
        // Few enough words to compare all blocks, those near each other, and
        // none.
        for (length, expected) in [
            (250, Changed(0, 0)),
            (1_500, Changed(0, 0)),
            (15_000, Removed(0)),
        ] {
            let page = |side: &str| -> Vec<Block> {
                (0..200)
                    .map(|n| {
                        let text: String = (0..length)
                            .map(|w| format!("{side}{} a b ", n + w))
                            .collect();
                        block(Kind::Code, &text)
                    })
                    .collect()
            };
            let (old, new) = (page("x"), page("y"));
            let started = Instant::now();
            let pairs = match_blocks(&old, &new);
            assert!(started.elapsed() < Duration::from_secs(4));
            assert_complete(&pairs, old.len(), new.len());
            assert_eq!(pairs[0], expected);
        }
    }

    #[test]
    fn a_long_listing_is_compared_quickly() {
        let listing = |changed: usize| -> String {
            (0..40_000)
                .map(|n| match n == changed {
                    true => "    let other = none;\n".to_string(),
                    false => format!("    let v{n} = {};\n", n % 7),
                })
                .collect()
        };
        let (old, new) = (listing(20_000), listing(usize::MAX));
        let started = Instant::now();
        // More lines than are compared, so everything is marked.
        assert_eq!(words(&old, &new), (vec![old.trim()], vec![new.trim()]));
        // Few enough lines, so the changed line is marked.
        let (old, new) = (&old[old.len() / 3..], &new[new.len() / 3..]);
        let (old, new) = (
            old.split_once('\n').unwrap().1,
            new.split_once('\n').unwrap().1,
        );
        let cut = |text: &'_ str| text.lines().take(15_000).collect::<Vec<_>>().join("\n");
        let (old, new) = (cut(old), cut(new));
        assert_eq!(
            words(&old, &new),
            (vec!["let other = none;"], vec!["let v20000 = 1;"])
        );
        // One line without an end, and signs only.
        for unit in ["ab ", "(", "\n", "a\n", "é"] {
            let old = unit.repeat(1_000_000 / unit.len());
            let new = format!("{old}x");
            let (a, b) = changed_words(&old, &new);
            assert!(a.len() <= 1 && b.len() == 1, "{unit:?}");
        }
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn any_two_texts_give_ordered_ranges_and_complete_pairs() {
        const PARTS: [&str; 16] = [
            "a", "b", "é", "\u{200d}", " ", "  ", "\n", ",", ".", "'", "3", "å", "👍", "\u{a0}",
            "\u{301}", "-",
        ];
        // A small generator with a fixed start, so a failure comes back.
        let mut state = 7u32;
        let mut next = |below: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as usize % below
        };
        let mut text = |longest: usize| -> String {
            let length = next(longest);
            (0..length).map(|_| PARTS[next(PARTS.len())]).collect()
        };
        for _ in 0..3_000 {
            let (old, new) = (text(24), text(24));
            let found = changed_words(&old, &new);
            assert_eq!(found, changed_words(&old, &new));
            for (side, ranges) in [(&old, &found.0), (&new, &found.1)] {
                for range in ranges {
                    let part = &side[range.clone()];
                    assert!(!part.is_empty() && part == part.trim(), "{old:?} {new:?}");
                }
                for two in ranges.windows(2) {
                    let between = &side[two[0].end..two[1].start];
                    assert!(!between.trim().is_empty(), "{old:?} {new:?}");
                }
            }
            let page = |text: &str| paragraphs(&text.split('.').collect::<Vec<_>>());
            let (old, new) = (page(&old), page(&new));
            let pairs = match_blocks(&old, &new);
            assert_eq!(pairs, match_blocks(&old, &new));
            assert_complete(&pairs, old.len(), new.len());
        }
    }
}
