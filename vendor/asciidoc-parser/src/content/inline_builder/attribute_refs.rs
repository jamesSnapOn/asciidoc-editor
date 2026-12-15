//! The attribute-references substitution step.

use super::{
    passthrough_step::is_special,
    quotes::{Piece, build_match_string, emit_range, single_text_value, source_slice},
    special_chars::Masked,
};
use crate::{
    Parser, Span,
    content::{ATTRIBUTE_REFERENCE, AttributeMissing},
    document::InterpretedValue,
    inlines::{InlineNode, RawForm, RawOrigin},
    parser::attribute_lookup_name,
    strings::CowStr,
    warnings::WarningType,
};

/// The attribute-references substitution, as a node transducer: descends into
/// [`Styled`](crate::inlines::Styled) children (a reference inside a rendered
/// span is recognized just as one inside rendered markup would be),
/// then matches and splices at this level.
///
/// It matches with [`ATTRIBUTE_REFERENCE`], the crate's shared,
/// `pub(crate)` recognition pattern for this construct — so only the
/// recognition *sink* differs: a resolved reference's value is spliced
/// into the node stream, classified by [`split_attribute_value`] rather
/// than written into a `&mut String`.
///
/// A `counter`/`counter2` directive (`{counter:name}`, `{counter2:name:seed}`)
/// is recognized like any other reference: it resolves *and advances* the
/// named document counter via [`Parser::counter`] — the same required side
/// effect [`apply_footnotes`](super::footnotes::apply_footnotes) performs for
/// footnote numbering, and for the same reason it cannot be deferred to the
/// post-fold side-effect pass the way every other macro family's
/// catalog/warning side effect is
/// (skipping it would leave the directive's own digits wrong, not just an
/// absent catalog entry). `counter` splices the advanced value in (classified
/// by [`split_attribute_value`] exactly like a plain reference's value);
/// `counter2` advances silently and splices nothing.
///
/// A reference to a **missing** attribute is handled per the document's
/// [`attribute-missing`] mode, exactly as `AttributeReplacer` handles it.
/// [`AttributeMissing::Skip`] (the default) and [`AttributeMissing::Warn`]
/// leave the reference literal, which this step reproduces by recording no
/// match at all — the surrounding gap logic then emits the source text
/// unchanged. [`AttributeMissing::Drop`] and [`AttributeMissing::DropLine`]
/// *remove* content instead, so they need the line granularity
/// `AttributeReplacer`'s own `apply_attributes` gets from its line loop: see
/// [`MissingHandling`] and [`surviving_lines`] for how this transducer
/// reproduces it, and for the two shapes it defers.
///
/// Both diagnosing modes' own diagnostic — Asciidoctor's "skipping reference to
/// missing attribute" under `Warn`, and "dropping line containing reference to
/// missing attribute" under `DropLine`, each recorded as a
/// [`SkippingReferenceToMissingAttribute`] warning — **is** raised here, by
/// [`record_missing_reference_warnings`], because a dropped or warned-about
/// reference leaves no node in the tree to hang a diagnostic on: unlike a
/// macro family's diagnostics, which the post-fold side-effect pass replays
/// from the finished tree, this one is recorded where it is *recognized* and
/// carried onto the real parser afterwards.
///
/// Two things about it are easy to get wrong, and both have their reasons on
/// [`record_missing_reference_warnings`]: the mode is read from
/// [`AttributeMissing`] directly rather than through [`MissingHandling`] (which
/// deliberately collapses `Skip` with `Warn`, and falls back to `Literal` for
/// the two shapes above — deferrals about output *bytes*, which are no reason
/// to stop diagnosing), and the diagnostics are ordered by source offset rather
/// than raised where they are found (the splicing recursion visits a `Styled`
/// child's content before its own level).
///
/// A literal `<`, `>`, or `&` **in the expanded value** is classified by
/// this rule: the kind a fragment becomes is decided by which
/// substitution steps still act on it under the group's effective order —
/// which for this step means one question: does a
/// [`SpecialCharacters`](crate::content::SubstitutionStep::SpecialCharacters)
/// step still run *after* this one? [`SplicedSpecials`] carries the answer,
/// and [`split_attribute_value`] acts on it.
///
/// A **character replacement** *inside* an expanded value ((C) → © and
/// friends) is, by contrast, recognized: [`build_match_string`] (shared by
/// [`apply_character_replacements`](super::char_replacements::apply_character_replacements),
/// [`apply_macros`](super::macros::apply_macros), and
/// [`apply_quotes`](super::quotes::apply_quotes)) now contributes a
/// synthesized run's own `value` to the match string too — flagged
/// [`synthesized`](super::quotes::Piece::synthesized) rather than opaque —
/// so `apply_character_replacements`'s pattern sweep, still ahead in the
/// effective order, can match inside it exactly as it would over any other
/// run (a follow-up to this step, closing the gap this doc comment used to
/// describe). Most **macro** families are recognized inside an expanded value
/// too, for the same reason and by the same mechanism: a family that computes
/// every value it holds from the match string gates recognition on
/// [`range_is_verbatim_or_synthesized`](super::macros::image::range_is_verbatim_or_synthesized)
/// rather than
/// [`range_is_verbatim`](super::macros::image::range_is_verbatim), rejecting
/// only an [`atomic`](super::quotes::Piece::atomic) piece. What still needs an
/// honest `'src` slice, and so still defers, is an
/// [`Attrlist`](crate::attributes::Attrlist)`<'src>`, which reads its own
/// source span's bytes *as content* rather than merely as a location tag: an
/// image macro's non-empty attribute list (`image:sunset.jpg[{caption}]`) and
/// a link's attribute-list-bearing display text (`link:x[{text},role=hl]`).
/// A *wholly* expanded `link:`/`mailto:` macro defers for a second reason of
/// its own — see `link_macro_level`'s own scope note in
/// [`macros::links`](super::macros).
///
/// [`AttributeMissing::Drop`]: crate::content::AttributeMissing::Drop
/// [`AttributeMissing::DropLine`]: crate::content::AttributeMissing::DropLine
/// [`AttributeMissing::Skip`]: crate::content::AttributeMissing::Skip
/// [`AttributeMissing::Warn`]: crate::content::AttributeMissing::Warn
/// [`attribute-missing`]: https://docs.asciidoctor.org/asciidoc/latest/attributes/unresolved-references/#missing
/// [`SkippingReferenceToMissingAttribute`]: crate::warnings::WarningType::SkippingReferenceToMissingAttribute
///
/// Counter advances and plain reads must share one source-order pass. The
/// rebuild visits styled children before replacing text at their parent's
/// level, so it only consumes values and missing states captured by that pass.
/// Each level owns the matches in its own match string; multiple references
/// can share a coarse source span when their text was synthesized.
pub(super) fn apply_attribute_references<'src>(
    nodes: Vec<InlineNode<'src>>,
    root: Span<'src>,
    parser: &Parser,
    specials: SplicedSpecials,
) -> Vec<InlineNode<'src>> {
    let scan = resolve_attribute_references(&nodes, parser);
    let missing = MissingHandling::for_content(&nodes, parser);

    // The `attribute-missing` diagnostic, collected across every level and
    // raised **after** the recursion — see `record_missing_reference_warnings`
    // for why it cannot be raised where it is found.
    let mut diagnostics: Vec<(Span<'src>, String)> = Vec::new();

    let nodes = apply_attribute_references_recursive(
        nodes,
        root,
        scan,
        missing,
        specials,
        &mut diagnostics,
    );

    record_missing_reference_warnings(diagnostics, parser);

    nodes
}

/// Raises the `attribute-missing` diagnostic — Asciidoctor's "skipping
/// reference to missing attribute", and under `drop-line` its "dropping line
/// containing reference to missing attribute" — for every missing reference
/// the levels found, in **source order**.
///
/// # Why the mode is read here rather than from [`MissingHandling`]
///
/// [`MissingHandling`] answers what a missing reference *renders* as, and it
/// deliberately collapses distinctions the diagnostic needs: `skip` and `warn`
/// both become [`Literal`](MissingHandling::Literal) because they emit the same
/// bytes, and [`for_content`](MissingHandling::for_content) and
/// [`nested`](MissingHandling::nested) both fall back to `Literal` for the two
/// shapes whose *line* correspondence this transducer cannot reproduce. None of
/// that is a reason to stop diagnosing: Asciidoctor's own attribute-reference
/// scan treats a span's contents as ordinary text in one flat rendered
/// string, so it warns for a nested reference and for a line-straddling span
/// alike. Reading
/// [`AttributeMissing`] directly keeps the deferrals about output bytes, where
/// they belong.
///
/// # Why the order is restored here rather than kept as found
///
/// The splicing recursion visits a [`Styled`](crate::inlines::Styled) child's
/// content *before* its own level, so a reference nested in an earlier span is
/// found before one that sits earlier still at the top level. That is the same
/// reason replacement values are resolved separately in source order. A
/// warning list is likewise compared in order (see
/// `inline_builder_side_effect_parity`). Sorting by source offset restores
/// left-to-right document order.
/// The sort is **stable**, so two references that snap to one coarse span
/// (both inside a single expanded value) keep the order they were
/// found in rather than being reordered arbitrarily.
fn record_missing_reference_warnings(mut diagnostics: Vec<(Span<'_>, String)>, parser: &Parser) {
    if diagnostics.is_empty() {
        return;
    }

    if !matches!(
        AttributeMissing::from_parser(parser),
        AttributeMissing::Warn | AttributeMissing::DropLine
    ) {
        return;
    }

    diagnostics.sort_by_key(|(source, _)| source.byte_offset());

    for (source, name) in diagnostics {
        parser.record_builder_diagnostic(
            source,
            WarningType::SkippingReferenceToMissingAttribute(name),
        );
    }
}

/// Whether a
/// [`SpecialCharacters`](crate::content::SubstitutionStep::SpecialCharacters)
/// step still runs **after** the attribute-references step under the group's
/// effective order — the one thing that decides what a literal `<`, `>`, or
/// `&` in a spliced attribute value becomes.
///
/// In every *built-in* group that runs both steps the answer is
/// [`Verbatim`](Self::Verbatim):
/// [`Normal`](crate::content::SubstitutionGroup::Normal),
/// [`Title`](crate::content::SubstitutionGroup::Title),
/// [`Header`](crate::content::SubstitutionGroup::Header), and
/// [`AttributeEntryValue`](crate::content::SubstitutionGroup::AttributeEntryValue)
/// all escape first and expand later. Only a
/// [`Custom`](crate::content::SubstitutionGroup::Custom) `subs=` list can put
/// the two the other way round — and the shorthand `subs=attributes+`, which
/// *prepends* the step, is the documented AsciiDoc idiom for inspecting a
/// stored attribute value ("Internally, the value is stored as
/// `MyApp<sup>2</sup>`"), so this is a real order, not a corner case.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SplicedSpecials {
    /// A `SpecialCharacters` step is still ahead, so it will escape the
    /// spliced value exactly as it escapes the author's own text: the value is
    /// spliced as one ordinary [`Text`](InlineNode::Text) run and left for that
    /// step to split.
    EscapedLater,

    /// No `SpecialCharacters` step runs after this one — because it already
    /// ran (the built-in orders) or because the group never runs it at all —
    /// so this step's splice leaves the value's specials untouched, and each
    /// becomes a [`Raw`](InlineNode::Raw) leaf the fold emits verbatim.
    Verbatim,
}

fn apply_attribute_references_recursive<'src>(
    mut nodes: Vec<InlineNode<'src>>,
    root: Span<'src>,
    scan: AttributeScan,
    missing: MissingHandling,
    specials: SplicedSpecials,
    diagnostics: &mut Vec<(Span<'src>, String)>,
) -> Vec<InlineNode<'src>> {
    // A missing reference inside a styled span can drop its enclosing line.
    // The scan predates replacement, so values such as `{another-attribute}`
    // cannot trigger a second lookup or a dropped line.
    let dropped_spans: Vec<_> = if missing == MissingHandling::DropLine {
        scan.children
            .iter()
            .filter_map(|(index, child)| child.has_missing().then_some(*index))
            .collect()
    } else {
        Vec::new()
    };
    for (index, child) in scan.children {
        if let Some(InlineNode::Styled(styled)) = nodes.get_mut(index) {
            styled.children = apply_attribute_references_recursive(
                std::mem::take(&mut styled.children),
                root,
                child,
                missing.nested(),
                specials,
                diagnostics,
            );
        }
    }

    attribute_references_level(
        nodes,
        root,
        scan.matches,
        missing,
        &dropped_spans,
        specials,
        diagnostics,
    )
}

/// How a level treats a reference to a **missing** attribute — this module's
/// node-transducer counterpart of the [`AttributeMissing`] mode
/// `AttributeReplacer` reads.
///
/// The two modes that *remove* content need line granularity the node stream
/// does not have on its own: `AttributeReplacer` gets it by splitting
/// `content.rendered` on `\n` and processing (and possibly discarding) one
/// line at a time. [`surviving_lines`] reproduces that split over a level's
/// own match string, whose `\n` bytes are the same ones the rendered string
/// carries — for the two shapes below, and only those.
///
/// # The shapes this defers
///
/// Both are pinned by their own divergence tests, and both fall back to
/// [`Literal`](Self::Literal) — the reference stays in place, exactly as it
/// did before this increment.
///
/// - A **`Styled` span straddling a line break** at the content's top level. A
///   span is one opaque [`SPAN_PLACEHOLDER`](super::quotes::SPAN_PLACEHOLDER)
///   piece in the match string, so its interior `\n`s are invisible here —
///   while a flat rendered string, which by this point holds the span's
///   rendered markup inline, still shows them and splits on them. The line
///   correspondence the drop rests on would therefore be wrong, so
///   [`for_content`](Self::for_content) disables dropping for the whole content
///   when it finds one. (A masked passthrough or STEM expression is *not*
///   affected: it too sits in the match string as a single opaque piece with no
///   embedded `\n`s, so a multi-line one collapses its lines there too, exactly
///   as the placeholder does here.)
///
/// - A missing reference nested inside a `Styled` span, under
///   [`DropLine`](Self::DropLine). Dropping the *enclosing* line is what
///   line-based processing does, which this level cannot see from inside the
///   span; [`nested`](Self::nested) therefore leaves such a reference literal.
///   Under [`DropReference`](Self::DropReference) the nested case *is* handled,
///   because removing the reference is a purely local edit and the span keeps
///   its enclosing line non-empty either way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MissingHandling {
    /// Leave the reference in place, recording no match at all
    /// ([`AttributeMissing::Skip`], [`AttributeMissing::Warn`], and every
    /// deferred shape above).
    Literal,

    /// Drop the reference ([`AttributeMissing::Drop`]), and with it the whole
    /// line when the drop is all the line contained (Asciidoctor's
    /// `reject_if_empty`).
    DropReference,

    /// Drop the whole line the reference sits on
    /// ([`AttributeMissing::DropLine`]).
    DropLine,
}

impl MissingHandling {
    /// The handling the **content's own top level** takes: the document's
    /// [`AttributeMissing`] mode, unless one of `nodes`'s spans straddles a
    /// line break (see the type-level docs).
    fn for_content(nodes: &[InlineNode<'_>], parser: &Parser) -> Self {
        let mode = match AttributeMissing::from_parser(parser) {
            AttributeMissing::Skip | AttributeMissing::Warn => Self::Literal,
            AttributeMissing::Drop => Self::DropReference,
            AttributeMissing::DropLine => Self::DropLine,
        };

        if mode.drops_missing() && !line_structure_is_faithful(nodes) {
            return Self::Literal;
        }

        mode
    }

    /// The handling a `Styled` span's own children take (see the type-level
    /// docs).
    fn nested(self) -> Self {
        match self {
            Self::DropLine => Self::Literal,
            other => other,
        }
    }

    /// Whether a missing reference is removed rather than left literal.
    fn drops_missing(self) -> bool {
        self != Self::Literal
    }
}

/// Reports whether the match string of a level made of `nodes` preserves the
/// content's own line structure — i.e. no [`Styled`](crate::inlines::Styled)
/// span at this level straddles a line break. See [`MissingHandling`]'s own
/// docs for why a span that does disables the line-dropping modes.
///
/// The check is on the span's *source* span rather than on what it renders to,
/// which is sound in the direction that matters: a span whose source carries
/// no `\n` cannot render one, and building the tree does not fold a span to
/// find out. (The build runs exactly one fold, and it is not an inspection: a
/// footnote's catalog entry, which is a required recognition side effect whose
/// payload is a rendered string — see
/// [`fold_deferring_xrefs`](super::fold_deferring_xrefs).)
fn line_structure_is_faithful(nodes: &[InlineNode<'_>]) -> bool {
    !nodes.iter().any(|node| match node {
        InlineNode::Styled(styled) => styled.location.data().contains('\n'),
        _ => false,
    })
}

/// Resolves this level's matches and the references inside its styled
/// children. The match string holds each child as an opaque piece; enter the
/// child when its position comes before the next match at this level.
fn resolve_attribute_references(nodes: &[InlineNode<'_>], parser: &Parser) -> AttributeScan {
    if single_text_value(nodes).is_some_and(|value| !value.contains('{')) {
        return AttributeScan::default();
    }

    let (text, pieces) = build_match_string(nodes, Masked::UNKNOWN);
    let mut children = nodes
        .iter()
        .zip(&pieces)
        .filter_map(|(node, piece)| match node {
            InlineNode::Styled(styled) => Some((piece, &styled.children)),
            _ => None,
        })
        .peekable();
    let mut scan = AttributeScan::default();
    for captures in ATTRIBUTE_REFERENCE.captures_iter(&text) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        while let Some((piece, nodes)) =
            children.next_if(|(piece, _)| piece.s_start < matched.start())
        {
            scan.children.push((
                piece.node_index,
                resolve_attribute_references(nodes, parser),
            ));
        }
        scan.matches.push(AttributeMatch {
            full: matched.range(),
            kind: resolve_attribute_match(&captures, parser),
        });
    }
    for (piece, nodes) in children {
        scan.children.push((
            piece.node_index,
            resolve_attribute_references(nodes, parser),
        ));
    }
    scan
}

/// One attribute-reference match at a level, in absolute match-string byte
/// offsets.
struct AttributeMatch {
    /// The whole match, `[start, end)`.
    full: std::ops::Range<usize>,

    kind: AttributeMatchKind,
}

enum AttributeMatchKind {
    /// An escaped reference (`\{name}`, `{name\}`, `\{name\}`): drop the
    /// escaping backslash(es) and keep the rest of the match as literal
    /// text, replacing nothing — mirroring `AttributeReplacer`'s
    /// `caps[1]`/`caps[5]` branch. One or two absolute offsets, ascending.
    Unescape { backslashes: Vec<usize> },

    /// The resolved attribute or counter value. A value-less attribute and
    /// a silent advance both splice an empty value.
    Expand { value: String },

    /// The attribute was unset at the point where it was read. Retain its
    /// authored name for diagnostics; the current missing-attribute mode
    /// decides whether the reference removes text or an entire line.
    Missing { name: String },
}

#[derive(Default)]
struct AttributeScan {
    matches: Vec<AttributeMatch>,
    children: Vec<(usize, Self)>,
}

impl AttributeScan {
    fn has_missing(&self) -> bool {
        self.matches
            .iter()
            .any(|matched| matches!(matched.kind, AttributeMatchKind::Missing { .. }))
            || self.children.iter().any(|(_, child)| child.has_missing())
    }
}

fn resolve_attribute_match(captures: &regex::Captures<'_>, parser: &Parser) -> AttributeMatchKind {
    let backslashes: Vec<usize> = [captures.get(1), captures.get(5)]
        .into_iter()
        .flatten()
        .map(|matched| matched.start())
        .collect();
    if !backslashes.is_empty() {
        return AttributeMatchKind::Unescape { backslashes };
    }

    if let (Some(directive), Some(expression)) = (captures.get(2), captures.get(3)) {
        let mut parts = expression.as_str().splitn(2, ':');
        let name = parts.next().unwrap_or_default();
        let mut value = parser.counter(name, parts.next());
        if directive.as_str() == "counter2" {
            value.clear();
        }
        return AttributeMatchKind::Expand { value };
    }

    // The only remaining branch of ATTRIBUTE_REFERENCE is a plain read.
    let name = captures.get(4).map_or("", |matched| matched.as_str());
    let lookup = attribute_lookup_name(name);
    match parser.attribute_value(&lookup) {
        InterpretedValue::Value(value) if parser.has_attribute(&lookup) => {
            AttributeMatchKind::Expand { value }
        }
        InterpretedValue::Set if parser.has_attribute(&lookup) => AttributeMatchKind::Expand {
            value: String::new(),
        },
        _ => AttributeMatchKind::Missing { name: name.into() },
    }
}

fn attribute_references_level<'src>(
    nodes: Vec<InlineNode<'src>>,
    root: Span<'src>,
    mut matches: Vec<AttributeMatch>,
    missing: MissingHandling,
    dropped_spans: &[usize],
    specials: SplicedSpecials,
    diagnostics: &mut Vec<(Span<'src>, String)>,
) -> Vec<InlineNode<'src>> {
    if matches.is_empty() && dropped_spans.is_empty() {
        return nodes;
    }

    let (text, pieces) = build_match_string(&nodes, Masked::UNKNOWN);

    // Every styled node still contributes one opaque piece after its own
    // children are rebuilt. Parent match offsets therefore have not changed.
    let drop_offsets: Vec<_> = pieces
        .iter()
        .filter(|piece| dropped_spans.contains(&piece.node_index))
        .map(|piece| piece.s_start)
        .collect();
    matches.retain(|matched| {
        if let AttributeMatchKind::Missing { name } = &matched.kind {
            diagnostics.push((
                source_slice(&pieces, matched.full.clone(), root),
                name.clone(),
            ));
            return missing.drops_missing();
        }
        true
    });

    let lines = surviving_lines(&text, &matches, &drop_offsets, missing);
    if matches.is_empty() && lines.is_none() {
        return nodes;
    }

    let lines = lines.unwrap_or_else(|| std::iter::once(0..text.len()).collect());
    rebuild_attribute_level(&nodes, &pieces, &text, &matches, root, &lines, specials)
}

/// The ranges of `s` this level still emits, one per surviving line — or
/// `None` when no line is dropped, which is every level under
/// [`MissingHandling::Literal`] and the overwhelming majority of levels under
/// the other two.
///
/// This mirrors `apply_attributes`'s own line loop (it splits
/// `content.rendered` on `\n`, replaces within each line, and skips a
/// line the mode calls for). A returned range covers a line's *content* only:
/// [`rebuild_attribute_level`] re-emits one `\n` between consecutive
/// survivors, which reproduces the same "join the kept lines"
/// shape for a drop anywhere — first line, last line, or a run in the middle.
fn surviving_lines(
    s: &str,
    matches: &[AttributeMatch],
    span_drops: &[usize],
    missing: MissingHandling,
) -> Option<Vec<std::ops::Range<usize>>> {
    if !missing.drops_missing() {
        return None;
    }

    let mut kept = Vec::new();
    let mut dropped_any = false;
    let mut start = 0usize;

    for line in s.split('\n') {
        let range = start..start + line.len();

        // Past the last line this runs off the end, which is harmless: it is
        // never read again.
        start = range.end + 1;

        let dropped = line_is_dropped(
            s,
            &range,
            matches,
            span_drops,
            missing == MissingHandling::DropLine,
        );

        if dropped {
            dropped_any = true;
        } else {
            kept.push(range);
        }
    }

    dropped_any.then_some(kept)
}

/// Whether the line covering `range` is dropped whole: unconditionally when
/// `unconditional` ([`MissingHandling::DropLine`]) once it carries a missing
/// reference, and otherwise ([`MissingHandling::DropReference`]) only when
/// removing that reference is all it took to empty the line (Asciidoctor's
/// `reject_if_empty`, implemented in
/// `drop_emptied_line`).
///
/// Only [`surviving_lines`] calls this, and only once it has established that
/// the level drops missing references at all, so
/// [`MissingHandling::Literal`] never reaches here — hence the plain flag
/// rather than the mode itself.
fn line_is_dropped(
    s: &str,
    range: &std::ops::Range<usize>,
    matches: &[AttributeMatch],
    span_drops: &[usize],
    unconditional: bool,
) -> bool {
    let has_missing = matches_in(matches, range)
        .any(|m| matches!(m.kind, AttributeMatchKind::Missing { .. }))
        || span_drops
            .iter()
            .any(|start| *start >= range.start && *start < range.end);

    if !has_missing {
        return false;
    }

    if unconditional {
        return true;
    }

    let replaced = line_replacement(s, range, matches);

    // A trailing `\r` left from a CRLF terminator is part of the line ending,
    // not content — the same guard `drop_emptied_line` applies on the string
    // side.
    replaced.strip_suffix('\r').unwrap_or(&replaced).is_empty()
}

/// The text the line covering `range` would become once every match in it is
/// replaced — `AttributeReplacer`'s `replaced` for that line, reconstructed
/// from this level's own matches so the emptied-line test above sees what
/// `apply_attributes` sees.
///
/// An opaque piece (a rendered span, a masked passthrough) contributes its
/// single [`SPAN_PLACEHOLDER`](super::quotes::SPAN_PLACEHOLDER) here where a
/// flat rendered string would hold its markup or masking token instead; the
/// two differ in length but
/// agree on the only thing this test asks, which is whether anything is left.
fn line_replacement(s: &str, range: &std::ops::Range<usize>, matches: &[AttributeMatch]) -> String {
    let mut out = String::new();
    let mut cursor = range.start;

    for m in matches_in(matches, range) {
        out.push_str(s.get(cursor..m.full.start).unwrap_or_default());

        match &m.kind {
            AttributeMatchKind::Unescape { backslashes } => {
                let mut piece_cursor = m.full.start;

                for &backslash in backslashes {
                    out.push_str(s.get(piece_cursor..backslash).unwrap_or_default());
                    piece_cursor = backslash + 1;
                }

                out.push_str(s.get(piece_cursor..m.full.end).unwrap_or_default());
            }

            AttributeMatchKind::Expand { value } => out.push_str(value),

            AttributeMatchKind::Missing { .. } => {}
        }

        cursor = m.full.end;
    }

    out.push_str(s.get(cursor..range.end).unwrap_or_default());
    out
}

/// The matches falling wholly inside `range`. A match never straddles a line
/// break (an [`ATTRIBUTE_REFERENCE`] cannot contain one), so every match is
/// either wholly inside a line or wholly outside it.
fn matches_in<'m>(
    matches: &'m [AttributeMatch],
    range: &'m std::ops::Range<usize>,
) -> impl Iterator<Item = &'m AttributeMatch> {
    matches
        .iter()
        .filter(move |m| m.full.start >= range.start && m.full.end <= range.end)
}

/// Rebuilds a level's node list from its attribute-reference matches: each gap
/// keeps its original nodes; each match becomes its unescaped literal text (an
/// [`Unescape`](AttributeMatchKind::Unescape)) or its classified expansion (an
/// [`Expand`](AttributeMatchKind::Expand)).
///
/// `lines` is the level's surviving line ranges (see [`surviving_lines`]).
/// When no line was dropped it is the single whole-level range `0..s.len()`,
/// which makes this the flat, line-agnostic walk it has always been; when
/// lines *were* dropped, each survivor is emitted in turn with one `\n` — the
/// very byte that terminated the previous *survivor* in the source — re-emitted
/// between consecutive survivors.
fn rebuild_attribute_level<'src>(
    nodes: &[InlineNode<'src>],
    pieces: &[Piece],
    text: &str,
    matches: &[AttributeMatch],
    root: Span<'src>,
    lines: &[std::ops::Range<usize>],
    specials: SplicedSpecials,
) -> Vec<InlineNode<'src>> {
    let mut out = Vec::new();
    let mut previous_end: Option<usize> = None;

    for line in lines {
        // One separator between consecutive survivors — the same "join the
        // kept lines with `\n`" shape `apply_attributes` uses. The byte emitted
        // is the `\n` that terminated the *previous survivor*, which is
        // always a real one: a line range excludes its terminator, and
        // a line followed by another always has one. Whether lines were
        // dropped in between makes no difference; exactly one separator
        // belongs here either way.
        if let Some(end) = previous_end {
            emit_range(nodes, pieces, end..end + 1, &mut out);
        }

        previous_end = Some(line.end);

        let mut cursor = line.start;

        for m in matches_in(matches, line) {
            match &m.kind {
                AttributeMatchKind::Unescape { backslashes } => {
                    // A plain attribute name can keep its entire authored
                    // span, including the backslash that is absent from the
                    // rendered text. Leave synthesized matches and counter
                    // spellings on the existing piece-by-piece path.
                    let location = source_slice(pieces, m.full.clone(), root);
                    let raw = location.data();
                    if text.get(m.full.clone()) == Some(raw)
                        && let Some(inner) = raw.strip_prefix('\\').unwrap_or(raw)
                            .strip_prefix('{').and_then(|value| value.strip_suffix('}'))
                        && !inner.contains(':')
                    {
                        let name = inner.strip_suffix('\\').unwrap_or(inner);
                        emit_range(nodes, pieces, cursor..m.full.start, &mut out);
                        out.push(InlineNode::Text {
                            value: format!("{{{name}}}").into(),
                            location,
                        });
                        cursor = m.full.end;
                        continue;
                    }
                    // Keep the match's literal text, dropping each escaping
                    // backslash in turn. `piece_cursor` starts at `cursor`
                    // (before the match), so the first `emit_range` call also
                    // absorbs the untouched gap ahead of it, exactly as
                    // `rebuild_replacements`'s `Unescape` arm does.
                    let mut piece_cursor = cursor;

                    for &backslash in backslashes {
                        emit_range(nodes, pieces, piece_cursor..backslash, &mut out);
                        piece_cursor = backslash + 1;
                    }

                    emit_range(nodes, pieces, piece_cursor..m.full.end, &mut out);
                }

                AttributeMatchKind::Expand { value } => {
                    emit_range(nodes, pieces, cursor..m.full.start, &mut out);

                    let location = source_slice(pieces, m.full.clone(), root);
                    split_attribute_value(value, location, specials, &mut out);
                }

                // A missing reference under a line-dropping mode: the match is
                // consumed and splices nothing. Its line survived, so only the
                // reference itself goes (`AttributeMissing::Drop`'s own
                // behavior; under `DropLine` a line carrying one is never a
                // survivor in the first place).
                AttributeMatchKind::Missing { .. } => {
                    emit_range(nodes, pieces, cursor..m.full.start, &mut out);
                }
            }

            cursor = m.full.end;
        }

        if cursor < line.end {
            emit_range(nodes, pieces, cursor..line.end, &mut out);
        }
    }

    out
}

/// Splices a resolved attribute `value` into the node stream, classifying its
/// literal `<`, `>`, and `&` by which substitution steps still act on it
/// under the group's effective order — which, here, is exactly the
/// question [`SplicedSpecials`] answers.
///
/// Under [`SplicedSpecials::Verbatim`] — every built-in group that runs both
/// steps, plus any order that never runs `SpecialCharacters` at all —
/// [`apply_special_characters`](super::special_chars::apply_special_characters)
/// will not act on this spliced-in content, so a literal special must **not**
/// be escaped by the fold: it becomes a [`Raw`](InlineNode::Raw) leaf
/// (verbatim) and the surrounding runs stay [`Text`](InlineNode::Text). That is
/// the classification this step has always emitted.
///
/// Under [`SplicedSpecials::EscapedLater`] the step is still ahead, so the
/// value *is* escaped later — `subs=attributes+` on a
/// verbatim block renders `pass:quotes[MyApp^2^]`'s stored
/// `MyApp<sup>2</sup>` as `MyApp&lt;sup&gt;2&lt;/sup&gt;`. The value is
/// therefore spliced as one ordinary `Text` run and **left unsplit**, for
/// `apply_special_characters` to split at its own position in the order. Doing
/// it there rather than here is what keeps the intervening steps faithful: the
/// `quotes`/`replacements`/`macros` steps match over
/// text whose specials are still literal, and a `Raw` leaf is *opaque* to
/// [`build_match_string`] where a `Text` run's bytes are not — the same
/// argument
/// [`classify_unescaped_specials`](super::special_chars::classify_unescaped_specials)
/// makes for running last.
///
/// Every node emitted carries the reference's own `location` as its coarse
/// fallback span (a synthesized value has no source of its own).
/// A run is never emitted empty, and an empty `value` (a value-less
/// `InterpretedValue::Set` attribute) emits no node at all.
///
/// A value spliced here needs no escaping of its own. It used to get one —
/// `escape_passthrough_sentinels`, a one-way guard against a resolved value
/// that happened to spell the masked-piece placeholder forging a bracket
/// restore downstream — but that covered only the one road a *spliced* value
/// took, and left the escape's own bytes in the output. The escape now lives
/// where the placeholder is written instead: `tokened_bracket`/`tokened_text`
/// escape every non-tokened byte they copy
/// ([`escape_masked_piece_bytes`](crate::attributes::element_attribute::escape_masked_piece_bytes)),
/// so a value's own copy of the pair is escaped there whether it arrived
/// through this splice or was typed in the clear — and, being two-way, comes
/// back out as the document wrote it.
///
/// Not to be confused with the *other* attribute-reference splice, the one
/// [`Attrlist::parse_tokened`](crate::attributes::Attrlist) runs inside a
/// tokened parse, which **does** escape (see
/// [`SplicedValueEscaping`](crate::attributes::element_attribute::SplicedValueEscaping)).
/// The difference is what the value is being spliced into: this step's output
/// is ordinary content, whose readers never unescape, while that one's is
/// tokened text the tokener has already escaped the rest of.
fn split_attribute_value<'src>(
    value: &str,
    location: Span<'src>,
    specials: SplicedSpecials,
    out: &mut Vec<InlineNode<'src>>,
) {
    if specials == SplicedSpecials::EscapedLater {
        if !value.is_empty() {
            out.push(InlineNode::Text {
                value: CowStr::from(value.to_string()),
                location,
            });
        }

        return;
    }

    let mut rest = value;

    while let Some(pos) = rest.find(is_special) {
        if pos > 0 {
            out.push(InlineNode::Text {
                value: CowStr::from(rest[..pos].to_string()),
                location,
            });
        }

        // The three specials are ASCII, so the match is exactly one byte
        // wide.
        let ch = rest[pos..].chars().next().unwrap_or('\u{FFFD}');

        out.push(InlineNode::Raw {
            value: CowStr::from(ch.to_string()),
            form: RawForm::AsIs,
            origin: RawOrigin::Substitution,
            location,
        });

        rest = &rest[pos + 1..];
    }

    if !rest.is_empty() {
        out.push(InlineNode::Text {
            value: CowStr::from(rest.to_string()),
            location,
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]
    #![allow(clippy::panic)]
    #![allow(clippy::unwrap_used)]

    use super::super::test_support::{
        assert_raw, assert_special_char, assert_styled, assert_text, fold_html,
    };
    use crate::{
        Parser, Span,
        content::{
            SubstitutionGroup, SubstitutionStep,
            inline_builder::{build, build_for_group},
        },
        inlines::{InlineNode, SpanForm, StyleVariant},
        parser::HtmlInlineRenderer,
        strings::CowStr,
    };

    /// A default parser with `name` set to `value` (an
    /// [`InterpretedValue::Value`]).
    fn parser_with_attribute(name: &str, value: &str) -> Parser {
        use crate::parser::ModificationContext;

        Parser::default().with_intrinsic_attribute(name, value, ModificationContext::Anywhere)
    }

    /// The frozen golden recording of the
    /// **attribute-references** step's output for `source` — what the old
    /// string-substitution implementation produced
    /// while it existed: the six steps [`build`] runs, in order
    /// (special characters, quotes, attribute references, character
    /// replacements, macros, post replacement), frozen into
    /// `snapshots/attribute_refs.txt`. The `_parser` no longer participates —
    /// a recording is keyed by source alone — but the parameter stays so the
    /// call sites that configured one do not churn.
    fn golden_attributes_with(source: &str, parser: &Parser) -> String {
        golden_attributes_in("attribute_refs", source, parser)
    }

    /// [`golden_attributes_with`], recording into a named corpus.
    ///
    /// One corpus is keyed by source alone, so the
    /// `attribute-missing=drop-line` corpus — which renders a shared source
    /// to nothing where the default leaves the reference in place — names
    /// its own.
    fn golden_attributes_in(corpus: &str, source: &str, _parser: &Parser) -> String {
        crate::content::inline_builder::snapshot::recorded(corpus, source)
    }

    #[test]
    fn fold_matches_the_string_pipeline_through_attribute_references() {
        // For each fixture, folding the single-pass tree (all six steps)
        // reproduces the golden recording's output byte-for-byte. This is the
        // differential corpus that pins the attribute-references
        // step.
        let fixtures = [
            // No reference despite brace-ish characters.
            "plain text without a reference",
            "a lone { brace and a lone } brace",
            "an empty pair {}",
            // A reference to a missing attribute, under the default
            // (`AttributeMissing::Skip`) mode, stays literal.
            "a reference to {undefined-thing} here",
            // Escapes: the reference stays literal, minus the backslash(es) —
            // whether or not the attribute is set.
            "\\{set-name} stays literal",
            "{set-name\\} stays literal",
            "\\{set-name\\} stays literal",
            "\\{undefined-thing} stays literal",
            // Multiple references on one run, and one next to plain text.
            "{greeting}, {greeting}!",
            "before{greeting}after",
            // A reference inside an already-recognized quoted span.
            "*{greeting}*",
            "_{greeting} text_",
            // Character-class coverage matching `ATTRIBUTE_REFERENCE`'s `\w`:
            // digits, `-`, and a non-ASCII (Unicode word) name.
            "{a-name-2}",
        ];

        for fixture in fixtures {
            let parser = parser_with_attribute("greeting", "Hello")
                .with_intrinsic_attribute(
                    "set-name",
                    "value",
                    crate::parser::ModificationContext::Anywhere,
                )
                .with_intrinsic_attribute(
                    "a-name-2",
                    "value",
                    crate::parser::ModificationContext::Anywhere,
                );

            let folded = fold_html(
                &build(Span::new(fixture), &parser, None),
                &HtmlInlineRenderer {},
            );

            assert_eq!(
                folded,
                golden_attributes_with(fixture, &parser),
                "fold diverged from the golden recording for {fixture:?}"
            );
        }

        // A reference expanding to a literal special character emits it
        // unescaped (`Raw`), exactly as this step's classification rule
        // requires.
        let special_fixtures = [("tag", "<b>", "a {tag} value"), ("amp", "A & B", "{amp}")];

        for (name, value, fixture) in special_fixtures {
            let parser = parser_with_attribute(name, value);

            let folded = fold_html(
                &build(Span::new(fixture), &parser, None),
                &HtmlInlineRenderer {},
            );

            assert_eq!(
                folded,
                golden_attributes_with(fixture, &parser),
                "fold diverged from the golden recording for {fixture:?}"
            );
        }

        // A value-less `Set` attribute expands to nothing, while an explicitly
        // *unset* one counts as missing — so under the default
        // (`AttributeMissing::Skip`) mode its reference stays literal rather
        // than vanishing (issue #1117).
        use crate::parser::ModificationContext;
        let bool_parser = Parser::default()
            .with_intrinsic_attribute_bool("flag-on", true, ModificationContext::Anywhere)
            .with_intrinsic_attribute_bool("flag-off", false, ModificationContext::Anywhere);

        for fixture in ["before{flag-on}after", "before{flag-off}after"] {
            let folded = fold_html(
                &build(Span::new(fixture), &bool_parser, None),
                &HtmlInlineRenderer {},
            );

            assert_eq!(
                folded,
                golden_attributes_with(fixture, &bool_parser),
                "fold diverged from the golden recording for {fixture:?}"
            );
        }
    }

    #[test]
    fn a_reference_to_a_set_attribute_expands_to_a_text_node() {
        let parser = parser_with_attribute("greeting", "Hello");
        let nodes = build(Span::new("say {greeting}!"), &parser, None);

        // [Text("say "), Text("Hello") (synthesized), Text("!")].
        assert_eq!(nodes.len(), 3);
        assert_text(&nodes[0], "say ", 1, 1);

        match &nodes[1] {
            InlineNode::Text { value, location } => {
                assert_eq!(value.as_ref(), "Hello");
                // A synthesized value has no source of its own, so it falls
                // back to the whole reference's span (its coarse fallback).
                assert_eq!(location.data(), "{greeting}");
            }

            other => panic!("expected Text(\"Hello\"), got {other:?}"),
        }

        assert_text(&nodes[2], "!", 1, 15);
    }

    #[test]
    fn a_reference_expanding_to_a_passthrough_sentinel_is_spliced_verbatim() {
        // A value carrying either codepoint of the masked-piece placeholder
        // pair — or a copy of the escape introducer the tokener's own escape
        // uses — is spliced in **as written**. This step used to escape all
        // three out (`escape_passthrough_sentinels`, retired), which was the
        // one-way guard on the one road a *spliced* value could forge a
        // bracket restore by. The escape now lives where the placeholder is
        // written, in `tokened_bracket`/`tokened_text`, so it covers a typed
        // pair too and — being two-way — leaves nothing of its own in the
        // output. Pinned end-to-end, over an actual `image:`/`link:` bracket,
        // by the `sentinels` test module's own
        // `a_placeholder_from_an_attribute_value_cannot_forge_*` tests.
        let parser = parser_with_attribute("v", "a\u{96}b\u{97}c\u{e005}d");
        let nodes = build(Span::new("{v}"), &parser, None);

        assert_eq!(nodes.len(), 1);

        match &nodes[0] {
            InlineNode::Text { value, .. } => {
                assert_eq!(value.as_ref(), "a\u{96}b\u{97}c\u{e005}d");
            }

            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[test]
    fn a_reference_to_a_missing_attribute_stays_literal() {
        let nodes = build(Span::new("{undefined-thing}"), &Parser::default(), None);

        assert_eq!(nodes.len(), 1);
        assert_text(&nodes[0], "{undefined-thing}", 1, 1);
    }

    #[test]
    fn an_escaped_reference_drops_the_backslash() {
        // The kept text is emitted as whatever nodes cover its (possibly
        // split, around the dropped backslash) source range, so this asserts
        // on the *fold*, not node count/shape — the same choice
        // `an_escaped_quote_wraps_nothing` makes for the quotes step.
        for (source, expected) in [
            ("\\{name}", "{name}"),
            ("{name\\}", "{name}"),
            ("\\{name\\}", "{name}"),
            ("\\{counter:x}", "{counter:x}"),
        ] {
            let nodes = build(Span::new(source), &Parser::default(), None);

            assert!(
                nodes.iter().all(|n| matches!(n, InlineNode::Text { .. })),
                "for {source:?}: {nodes:?}"
            );
            assert_eq!(
                fold_html(&nodes, &HtmlInlineRenderer {}),
                expected,
                "for {source:?}"
            );
            if !source.contains(':') {
                let [InlineNode::Text { location, .. }] = nodes.as_slice() else {
                    panic!("expected one literal name with its full source span: {nodes:?}");
                };
                assert_eq!(location.data(), source);
            }
        }
    }

    #[test]
    fn a_reference_expanding_to_a_special_character_becomes_raw() {
        let parser = parser_with_attribute("tag", "<b>");
        let nodes = build(Span::new("{tag}"), &parser, None);

        // The expansion splits into `Raw("<")`, `Text("b")`, `Raw(">")` —
        // the mix of node kinds this classification rule produces, since
        // `specialcharacters` has already run and will not re-escape this
        // spliced-in content.
        assert_eq!(nodes.len(), 3);
        let raw_location = assert_raw(&nodes[0], "<");

        match &nodes[1] {
            InlineNode::Text { value, location } => {
                assert_eq!(value.as_ref(), "b");
                // A synthesized value has no source of its own, so every
                // sub-node falls back to the whole reference's span — the
                // same coarse fallback as `raw_location`.
                assert_eq!(*location, raw_location);
            }

            other => panic!("expected Text(\"b\"), got {other:?}"),
        }

        assert_raw(&nodes[2], ">");

        // The fold emits the tag verbatim, unescaped.
        assert_eq!(fold_html(&nodes, &HtmlInlineRenderer {}), "<b>");
    }

    #[test]
    fn a_reference_expanding_to_a_special_character_stays_text_when_escaping_follows() {
        // The mirror image of the test above, under the one order that
        // reverses the two steps: `subs=attributes+` on a verbatim block
        // resolves to `[attributes, specialcharacters, callouts]`, so the
        // `SpecialCharacters` step is still *ahead* when the value is spliced
        // and gets escaped like any other text.
        //
        // What the fragment becomes is decided by which steps
        // still act on it, so the value is spliced as one ordinary `Text` run
        // (`SplicedSpecials::EscapedLater`) and `apply_special_characters`
        // splits it at its own position in the order — leaving the `CharRef`
        // leaves an author-written `<b>` would get under the same order, not
        // the `Raw` leaves the built-in orders produce.
        let (group, invalid) = SubstitutionGroup::from_custom_string(
            Some(&SubstitutionGroup::Verbatim),
            "attributes+",
        );
        assert!(invalid.is_empty());
        assert_eq!(
            group,
            SubstitutionGroup::Custom(vec![
                SubstitutionStep::AttributeReferences,
                SubstitutionStep::SpecialCharacters,
                SubstitutionStep::Callouts,
            ])
        );

        let parser = parser_with_attribute("tag", "<b>");
        let source = "{tag}";

        // `build_for_group` directly, not `SubstitutionGroup::apply`: this
        // test wants to inspect the produced tree's node shape itself, with
        // no `Content` to store state on and no registration to replay (see
        // `build_for_group`'s own doc comment for that split).
        let nodes = build_for_group(
            &group,
            CowStr::from(source),
            Span::new(source),
            &parser,
            None,
        );

        // `CharRef("<")`, `Text("b")`, `CharRef(">")` — not the `Raw` mix the
        // normal order yields for the same value.
        assert_eq!(nodes.len(), 3);
        let char_ref_location = assert_special_char(&nodes[0], '<');

        match &nodes[1] {
            InlineNode::Text { value, location } => {
                assert_eq!(value.as_ref(), "b");
                // Still the coarse fallback: a synthesized value has no
                // source of its own, whichever leaf kind its specials take.
                assert_eq!(*location, char_ref_location);
            }

            other => panic!("expected Text(\"b\"), got {other:?}"),
        }

        assert_special_char(&nodes[2], '>');

        // And the fold escapes the tag, byte-for-byte as the old
        // string-substitution implementation did (`&lt;b&gt;`, its recorded
        // rendering for this order) — the
        // documented `subs=attributes+` trick for inspecting a stored
        // attribute value.
        assert_eq!(fold_html(&nodes, &HtmlInlineRenderer {}), "&lt;b&gt;");
    }

    #[test]
    fn a_replacement_inside_an_expanded_value_is_recognized() {
        // `replacements` still runs over an expanded
        // value, so a `(C)` inside it becomes a `CharRef` — closing the gap
        // `build_match_string` documented as a follow-up: a synthesized
        // `Text` piece now contributes its own `value` to the match string
        // (flagged [`synthesized`](super::super::quotes::Piece::synthesized)
        // rather than opaque), so `apply_character_replacements`'s pattern
        // sweep can match inside it exactly as it would over any other run.
        let parser = parser_with_attribute("note", "(C) 2024");
        let nodes = build(Span::new("{note}"), &parser, None);

        assert!(
            nodes
                .iter()
                .any(|n| matches!(n, InlineNode::CharRef { .. })),
            "a replacement inside a spliced value must be recognized: {nodes:?}"
        );

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            golden_attributes_with("{note}", &parser),
        );
    }

    #[test]
    fn a_replacement_straddling_a_synthesized_and_a_real_piece_is_recognized() {
        // The em-dash-without-space rule (`(\w)--`) needs its leading word
        // character from one piece and its `--` from the next — exercised
        // here across the boundary between a synthesized (attribute-expanded)
        // piece and the real, verbatim text that follows it, the case that
        // first exposed `s_to_src`'s own edge-vs-interior bug (see
        // `quotes::tests::s_to_src_resolves_a_synthesized_pieces_own_edges_exactly`).
        let parser = parser_with_attribute("word", "hello");
        let source = "{word}--world";
        let nodes = build(Span::new(source), &parser, None);

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            golden_attributes_with(source, &parser),
        );
    }

    #[test]
    fn a_replacement_split_one_character_per_piece_is_recognized() {
        // The same em-dash rule with its two dashes split one-per-piece
        // across the synthesized/verbatim junction, so *neither* piece's own
        // text holds a sniffable construct. This is the shape the piecewise
        // pre-filter (`level_may_have_replacements`) cannot see inside either
        // contribution and must admit through its straddle rule — a pre-filter
        // that probed pieces alone would skip the level and leave the em dash
        // unreplaced.
        let parser = parser_with_attribute("dashed", "hello-");
        let source = "{dashed}-world";
        let nodes = build(Span::new(source), &parser, None);

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            golden_attributes_with(source, &parser),
        );
    }

    #[test]
    fn a_construct_immediately_after_a_synthesized_run_keeps_its_own_location() {
        // Regression coverage for the bug the `{sp}`-then-`image:` fixture in
        // `macros::image::tests::matches_the_golden_pipelines_registration_for_a_broad_fixture_set`
        // first caught: a construct recognized by a *later* step
        // (`apply_character_replacements`, standing in for any step that
        // shares `build_match_string`) immediately after a synthesized piece
        // must not have its own location swallow the synthesized run's
        // source bytes.
        let parser = parser_with_attribute("word", "hello");
        let nodes = build(Span::new("{word}(C)"), &parser, None);

        let replacement = nodes
            .iter()
            .find(|n| matches!(n, InlineNode::CharRef { .. }))
            .unwrap_or_else(|| panic!("expected a CharRef among {nodes:?}"));

        match replacement {
            InlineNode::CharRef { location, .. } => {
                assert_eq!(location.data(), "(C)", "{nodes:?}");
            }

            other => panic!("expected CharRef, got {other:?}"),
        }
    }

    #[test]
    fn an_attrlist_bearing_display_text_inside_an_expanded_value_is_recognized() {
        // Every macro family is now recognized inside a spliced value (see
        // this module's own doc comment, and each family's own parity corpus),
        // and so is every attribute list one of them carries: a capture with no
        // `'src` slice is parsed from the level's match string — the same
        // escaped bytes an author-written attribute list would present — and
        // owned off it, for an image's own
        // bracket (`macros/image.rs`) and for a link's display text
        // (`macros/links.rs`) alike.
        let parser = parser_with_attribute("label", "Docs");
        let source = "see link:index.html[{label},role=hl] now";
        let nodes = build(Span::new(source), &parser, None);

        assert!(
            nodes.iter().any(|n| matches!(n, InlineNode::Ref(_))),
            "an attrlist-bearing display text inside a spliced value should be recognized: \
             {nodes:?}"
        );
    }

    #[test]
    fn an_attrlist_bearing_image_inside_an_expanded_value_is_recognized() {
        // The counterpart of the divergence above, and the case this test used
        // to pin: an image macro's non-empty attribute list no longer needs an
        // `'src` slice, so a wholly-spliced `image:…[…]` is recognized.
        let parser = parser_with_attribute("imgtext", "image:sunset.jpg[Sunset]");
        let nodes = build(Span::new("see {imgtext} now"), &parser, None);

        assert!(
            nodes.iter().any(|n| matches!(n, InlineNode::Image(_))),
            "an image inside a spliced value should be recognized: {nodes:?}"
        );
    }

    #[test]
    fn a_macro_inside_an_expanded_value_is_recognized() {
        // The counterpart of the divergence above: a family that computes
        // every value it holds from the level's match string — here the
        // `link:` macro, whose own marker is written in the source — is
        // recognized inside a spliced value, with only the node's `location`
        // taking the coarse fallback.
        let parser = parser_with_attribute("target", "https://example.org");
        let nodes = build(Span::new("see link:{target}[Example] now"), &parser, None);

        assert!(
            nodes.iter().any(|n| matches!(n, InlineNode::Ref(_))),
            "a link macro over a spliced target should be recognized: {nodes:?}"
        );
    }

    #[test]
    fn a_macro_crossing_a_replacement_from_an_expanded_value_is_recognized() {
        // The two lifts composed: the replacements step recognizes a `(C)`
        // *inside* a spliced value (above), and the macro families now read
        // across the `CharRef::Replacement` leaf it produces — so an image's
        // attribute list and a link's display text, each crossing a
        // replacement that exists only because an attribute expanded, are
        // recognized using the same canonical bytes the replacements step
        // contributes to the match string.
        let parser = parser_with_attribute("note", "Pause (C) Resume");

        for source in ["image:x.png[title={note}]", "link:x.html[{note}]"] {
            let nodes = build(Span::new(source), &parser, None);

            assert_eq!(
                fold_html(&nodes, &HtmlInlineRenderer {}),
                golden_attributes_with(source, &parser),
                "fold diverged from the golden recording for {source:?}"
            );
        }
    }

    #[test]
    fn a_reference_inside_a_span_is_recognized() {
        let parser = parser_with_attribute("greeting", "Hello");
        let nodes = build(Span::new("*{greeting}*"), &parser, None);

        assert_eq!(nodes.len(), 1);
        let children = assert_styled(&nodes[0], StyleVariant::Strong, SpanForm::Constrained);

        assert_eq!(children.len(), 1);
        match &children[0] {
            InlineNode::Text { value, .. } => assert_eq!(value.as_ref(), "Hello"),
            other => panic!("expected Text(\"Hello\"), got {other:?}"),
        }
    }

    #[test]
    fn fold_matches_the_string_pipeline_through_counter_directives() {
        // For each fixture, folding the single-pass tree reproduces the
        // golden recording's output byte-for-byte. Each fixture uses its own
        // pair of *independent* default parsers (one for `build`, one for
        // `golden_attributes_with`), so the counter each one advances never
        // crosses over — the same test-independence footnote numbering needs
        // (see `fold_matches_the_string_pipeline_through_footnotes` in
        // `footnotes.rs`). As long as both recognize the same occurrences in
        // the same left-to-right order, their numbering stays in lockstep.
        let fixtures = [
            // `counter` displays the advanced value; a repeat reference to the
            // same name keeps advancing.
            "{counter:n}",
            "{counter:n}-{counter:n}",
            // `counter2` advances silently.
            "{counter2:n}{counter:n}",
            "{counter2:n}",
            // A seed supplies the first value; a later reference ignores it
            // (the counter is already set).
            "{counter:n:9}",
            "{counter:n:9}-{counter:n:1}",
            // Independent counter names track separately.
            "{counter:a}-{counter:b}-{counter:a}",
            // Next to plain text, and inside a rendered span.
            "page {counter:page} of many",
            "*{counter:n}*",
            // A directive outside a span and one nested inside it, in both
            // relative orders — regression coverage for `resolve_attribute_references`'s
            // document-order pass (see
            // `a_counter_directive_advances_in_true_document_order_across_a_span_boundary`).
            "{counter:n} *{counter:n}*",
            "*{counter:n}* {counter:n}",
            // An escaped directive stays literal and does not advance.
            "\\{counter:n} {counter:n}",
        ];

        for fixture in fixtures {
            let folded = fold_html(
                &build(Span::new(fixture), &Parser::default(), None),
                &HtmlInlineRenderer {},
            );

            assert_eq!(
                folded,
                golden_attributes_with(fixture, &Parser::default()),
                "fold diverged from the golden recording for {fixture:?}"
            );
        }
    }

    #[test]
    fn a_counter_directive_advances_and_displays_the_new_value() {
        let nodes = build(
            Span::new("{counter:n}-{counter:n}"),
            &Parser::default(),
            None,
        );

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            "1-2",
            "{nodes:?}"
        );
    }

    #[test]
    fn a_counter2_directive_advances_without_displaying() {
        let nodes = build(
            Span::new("{counter2:n}{counter:n}"),
            &Parser::default(),
            None,
        );

        // `counter2:n` advances the counter to `1` and splices no node;
        // `counter:n` then advances it again and displays `2`.
        assert_eq!(nodes.len(), 1);
        assert_eq!(fold_html(&nodes, &HtmlInlineRenderer {}), "2", "{nodes:?}");
    }

    #[test]
    fn a_counter_directive_with_a_seed_starts_from_it() {
        let nodes = build(Span::new("{counter:n:9}"), &Parser::default(), None);

        assert_eq!(fold_html(&nodes, &HtmlInlineRenderer {}), "9", "{nodes:?}");
    }

    #[test]
    fn a_counter_directive_advances_in_true_document_order_across_a_span_boundary() {
        // Regression test: `apply_attribute_references` (called recursively
        // by `apply_attribute_references_recursive`) resolves a `Styled`
        // child's own content *before* its own level, so a naive
        // find-then-advance at match time would advance the directive nested
        // in the *later* span before the plain directive that precedes it in
        // the source — reversing the numbering. `resolve_attribute_references` fixes this
        // by resolving every directive, across the whole tree, in one
        // document-order pass first.
        let nodes = build(
            Span::new("{counter:n} *{counter:n}*"),
            &Parser::default(),
            None,
        );

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            "1 <strong>2</strong>",
            "{nodes:?}"
        );

        // The reverse arrangement (the span comes first in the source) must
        // stay correct too.
        let nodes = build(
            Span::new("*{counter:n}* {counter:n}"),
            &Parser::default(),
            None,
        );

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            "<strong>1</strong> 2",
            "{nodes:?}"
        );
    }

    #[test]
    fn plain_reads_observe_the_counter_value_at_their_position() {
        let source = "Before {n}; {counter2:n:3}read *{n}*, increment {counter:n}, then {n}.";
        let nodes = build(Span::new(source), &Parser::default(), None);

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            "Before {n}; read <strong>3</strong>, increment 4, then 4."
        );
    }

    #[test]
    fn synthesized_references_keep_distinct_values_at_one_source_span() {
        let nodes = crate::content::inline_builder::build_from_value(
            CowStr::from("{counter:n:3}|{n}|{counter:n}|{n}".to_owned()),
            Span::new("authored source"),
            &Parser::default(),
            None,
        );

        assert_eq!(fold_html(&nodes, &HtmlInlineRenderer {}), "3|3|4|4");
    }

    #[test]
    fn drop_line_uses_the_missing_state_at_a_nested_read() {
        let parser = parser_with_missing_mode("drop-line");
        let source = "Keep first.\nMissing *{n}* before {counter:n:3}.\nKeep {n}.";
        let nodes = build(Span::new(source), &parser, None);

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            "Keep first.\nKeep 3."
        );
    }

    // ---- `attribute-missing` drop / drop-line ------------------------------

    /// A default parser with `attribute-missing` set to `mode`, plus three
    /// resolvable attributes a fixture can mix with a missing reference:
    /// an ordinary one, one whose value carries a **newline**, and one whose
    /// value is itself **reference-shaped**.
    ///
    /// It also carries an explicitly **unset** attribute, which counts as
    /// missing just as a never-assigned one does (issue #1117), and a
    /// value-less **set** one, which does not.
    fn parser_with_missing_mode(mode: &str) -> Parser {
        use crate::parser::ModificationContext;

        Parser::default()
            .with_intrinsic_attribute("attribute-missing", mode, ModificationContext::Anywhere)
            .with_intrinsic_attribute("greeting", "Hello", ModificationContext::Anywhere)
            .with_intrinsic_attribute("two-lines", "a\nb", ModificationContext::Anywhere)
            .with_intrinsic_attribute("looks-like-a-ref", "{nope}", ModificationContext::Anywhere)
            .with_intrinsic_attribute_bool("unset-thing", false, ModificationContext::Anywhere)
            .with_intrinsic_attribute_bool("set-flag", true, ModificationContext::Anywhere)
    }

    /// Asserts that folding the single-pass tree for `source` reproduces the
    /// golden recording's output byte-for-byte under `attribute-missing=mode`.
    ///
    /// Each side gets its own independently-built parser: a fixture carrying a
    /// `counter` directive advances a real document counter on both, so
    /// sharing one would number them twice.
    fn assert_missing_mode_parity(source: &str, mode: &str) {
        let nodes = build(Span::new(source), &parser_with_missing_mode(mode), None);

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            golden_attributes_in(
                &format!("attribute_refs_missing_{mode}"),
                source,
                &parser_with_missing_mode(mode),
            ),
            "fold diverged under attribute-missing={mode} for {source:?}"
        );
    }

    #[test]
    fn fold_matches_the_string_pipeline_under_attribute_missing_drop() {
        // `AttributeMissing::Drop` removes the reference and, when that was
        // all the line contained, the line with it (Asciidoctor's
        // `reject_if_empty`).
        let fixtures = [
            // The reference goes; the rest of the line stays.
            "before {undefined-thing} after",
            "{undefined-thing} leads the line",
            "the line trails with {undefined-thing}",
            "two {undefined-thing} on {also-undefined} one line",
            // A resolvable reference beside a missing one.
            "{greeting}, {undefined-thing}!",
            // A reference-only line is dropped entirely, wherever it sits.
            "{undefined-thing}",
            "{undefined-thing}\nsecond line",
            "first line\n{undefined-thing}",
            "first line\n{undefined-thing}\nthird line",
            "first\n{undefined-thing}\n{also-undefined}\nlast",
            // A line the drop did *not* empty survives.
            "first line\nx{undefined-thing}\nthird line",
            "first line\n{undefined-thing} \nthird line",
            // A resolvable reference that empties a line does *not* drop it:
            // only a *missing* one arms the check.
            "first line\n{empty-value}\nthird line",
            // An escaped reference is never a missing reference, so it neither
            // drops nor arms the line check.
            "\\{undefined-thing}",
            "first\n\\{undefined-thing}\nlast",
            // An escaped reference on the *same* line as a missing one: the
            // literal text it leaves behind is what keeps the line from
            // counting as emptied.
            "\\{undefined-thing}{undefined-thing}",
            "first\n\\{a\\}{undefined-thing}\nlast",
            // A `counter` directive likewise leaves its digits behind, so the
            // line survives — while `counter2`, which displays nothing, leaves
            // the line as empty as the dropped reference did.
            "{counter:n}{undefined-thing}",
            "first\n{counter2:n}{undefined-thing}\nlast",
            // Beside other constructs on the same line.
            "*bold* and {undefined-thing} here",
            "a link:index.html[Docs] then {undefined-thing}",
            // Inside a single-line span: the reference goes, the span (and so
            // the line) stays.
            "*{undefined-thing}*",
            "_text {undefined-thing} more_",
            "a line with *{undefined-thing}* in it",
            // An expanded value carrying a newline of its own: both pipelines
            // split into lines *before* expanding, so the newline the value
            // introduces is never a line boundary either drop decision sees.
            "{two-lines} {undefined-thing}",
            "{two-lines}\n{undefined-thing}",
            "{undefined-thing}\n{two-lines}",
            "*{two-lines}* {undefined-thing}",
            // A value that is itself reference-shaped: neither pipeline
            // re-scans its own replacement, so the spliced `{nope}` stays
            // literal and arms nothing.
            "{looks-like-a-ref}",
            "_{looks-like-a-ref}_",
            "keep\n_{looks-like-a-ref}_\nkeep",
            "_{looks-like-a-ref}_ and {undefined-thing}",
            // An *explicitly unset* attribute is missing too, so it drops — and
            // empties its line — exactly as a never-assigned one does (issue
            // #1117). A value-less *set* attribute is not missing: it expands
            // to nothing without arming the line check.
            "before {unset-thing} after",
            "{unset-thing}",
            "first line\n{unset-thing}\nthird line",
            "{unset-thing} and {undefined-thing} on one line",
            "*{unset-thing}*",
            "first line\n{set-flag}\nthird line",
            "{set-flag}{unset-thing}",
        ];

        for fixture in fixtures {
            assert_missing_mode_parity(fixture, "drop");
        }
    }

    #[test]
    fn fold_matches_the_string_pipeline_under_attribute_missing_drop_line() {
        // `AttributeMissing::DropLine` removes the whole line a missing
        // reference sits on, whatever else the line carried.
        let fixtures = [
            "a line with {undefined-thing} in it",
            "{undefined-thing}",
            "{undefined-thing}\nsecond line",
            "first line\n{undefined-thing}",
            "first line\nblah blah {undefined-thing}\nall there is",
            "first\n{undefined-thing}\n{also-undefined}\nlast",
            "first\n{undefined-thing}\nmiddle\n{also-undefined}\nlast",
            // Two missing references on one line drop it once, not twice.
            "keep\n{undefined-thing} and {also-undefined}\nkeep",
            // A resolvable reference on a surviving line still expands.
            "{greeting}\n{undefined-thing}\n{greeting} again",
            // An escaped reference is not a missing reference: the line stays.
            "\\{undefined-thing} stays",
            "keep\n\\{undefined-thing}\nkeep too",
            // Other constructs on the dropped line go with it.
            "keep\n*bold* and {undefined-thing}\nkeep too",
            "keep\nlink:index.html[Docs] {undefined-thing}\nkeep too",
            // A missing reference nested in a *single-line* span drops the
            // enclosing line, exactly as line-based dropping removes the line
            // the span's rendered markup sits on.
            "*{undefined-thing}*",
            "keep\na *{undefined-thing}* span\nkeep too",
            "keep\n_outer *{undefined-thing}* inner_\nkeep too",
            // An expanded value carrying a newline of its own: both pipelines
            // split into lines *before* expanding, so the newline the value
            // introduces is never a line boundary either drop decision sees.
            "{two-lines} {undefined-thing}",
            "{two-lines}\n{undefined-thing}",
            "{undefined-thing}\n{two-lines}",
            "*{two-lines}* {undefined-thing}",
            "keep\n{two-lines} {undefined-thing}\nkeep too",
            // A value that is itself reference-shaped. Neither pipeline
            // re-scans its own replacement — `replace_all` never does — so the
            // spliced `{nope}` stays literal and is *not* a missing reference:
            // it neither drops its own line nor, from inside a span, the
            // enclosing one. This is why the span-drop detection runs ahead of
            // the splicing recursion (see `AttributeScan::has_missing`).
            "{looks-like-a-ref}",
            "_{looks-like-a-ref}_",
            "keep\n_{looks-like-a-ref}_\nkeep",
            "keep\n{looks-like-a-ref}\nkeep",
            "_{looks-like-a-ref}_ and {undefined-thing}",
            "keep\n_a {looks-like-a-ref} b_\nkeep too",
            // An *explicitly unset* attribute is missing too, so it takes its
            // whole line with it exactly as a never-assigned one does (issue
            // #1117). A value-less *set* attribute is not missing: its line
            // survives, with the reference expanded to nothing.
            "keep\na line with {unset-thing} in it\nkeep too",
            "{unset-thing}",
            "keep\n*{unset-thing}*\nkeep too",
            "keep\n{unset-thing} and {undefined-thing}\nkeep too",
            "keep\n{set-flag}\nkeep too",
            "keep\n{set-flag} and {unset-thing}\nkeep too",
        ];

        for fixture in fixtures {
            assert_missing_mode_parity(fixture, "drop-line");
        }
    }

    #[test]
    fn a_reference_shaped_expansion_inside_a_span_does_not_drop_its_line() {
        // The regression the span-drop detection's own ordering guards
        // against, asserted directly rather than only through the corpus: the
        // spliced `{nope}` must reach the output literally, with its line
        // intact, exactly as `AttributeReplacer`'s single `replace_all` pass
        // leaves it.
        let source = "keep\n_{looks-like-a-ref}_\nkeep too";

        let nodes = build(
            Span::new(source),
            &parser_with_missing_mode("drop-line"),
            None,
        );

        assert_eq!(
            fold_html(&nodes, &HtmlInlineRenderer {}),
            "keep\n<em>{nope}</em>\nkeep too",
            "{nodes:?}"
        );
    }

    #[test]
    fn a_counter_directive_survives_a_dropped_neighbouring_line() {
        // A `counter` directive advances during `resolve_attribute_references`, which runs
        // over the whole tree before any line is dropped — exactly as
        // `AttributeReplacer` advances a counter as its own line loop reaches
        // it. A directive on a *dropped* line has still advanced, so
        // the survivor after it numbers from there.
        let parser = parser_with_missing_mode("drop-line");
        let source = "{counter:n}\n{undefined-thing} {counter:n}\n{counter:n}";

        let nodes = build(Span::new(source), &parser, None);
        let folded = fold_html(&nodes, &HtmlInlineRenderer {});

        assert_eq!(folded, "1\n3");

        // The golden recording, driven by its own independent parser (each
        // side advances the counter for real), agrees.
        assert_eq!(
            golden_attributes_in(
                "attribute_refs_missing_drop-line",
                source,
                &parser_with_missing_mode("drop-line"),
            ),
            folded
        );
    }

    #[test]
    fn a_dropped_line_leaves_honest_spans_on_the_survivors() {
        // Dropping a line is a matter of *which* source ranges are emitted:
        // every surviving node still borrows from `'src` with its own precise
        // line/col, including the re-emitted `\n` separator — which is the
        // byte that terminated the previous survivor (line 1 here), not the
        // one that terminated the dropped line — the honest per-node span a
        // post-hoc string recovery could not give.
        let parser = parser_with_missing_mode("drop-line");
        let source = "first\n{undefined-thing}\nthird";

        let nodes = build(Span::new(source), &parser, None);

        assert_eq!(nodes.len(), 3, "{nodes:?}");
        assert_text(&nodes[0], "first", 1, 1);
        assert_text(&nodes[1], "\n", 1, 6);
        assert_text(&nodes[2], "third", 3, 1);
    }

    #[test]
    fn a_real_documents_dropped_line_reaches_its_tree() {
        // End-to-end, through the real parse path: `attribute-missing` is read
        // off the document's own header, and `SubstitutionGroup::apply` clones
        // the parser to build each content's tree — so a real paragraph whose
        // middle line drop-line removes folds to exactly its golden
        // recording's rendered string. This is the shape that made this a
        // *blocker* for the authoritative fold rather than an unclaimed form:
        // golden tests already exercise it.
        use crate::blocks::{FindBlocks, IsBlock};

        let doc = Parser::default()
            .parse(":attribute-missing: drop-line\n\nFirst line.\nA {nope} line.\nThird line.\n");

        let blocks: Vec<_> = doc.descendant_blocks().collect();
        assert_eq!(blocks.len(), 1, "expected one paragraph: {blocks:?}");

        let rendered = blocks[0].rendered_html_content().unwrap();
        let inlines = blocks[0].inlines().unwrap();

        assert_eq!(rendered, "First line.\nThird line.");

        assert_eq!(
            super::super::fold_html(
                inlines,
                &HtmlInlineRenderer {},
                &Parser::default().render_context()
            ),
            rendered,
            "fold diverged from the rendered string for {inlines:?}"
        );
    }

    #[test]
    fn a_real_documents_prepended_attributes_step_reaches_its_tree() {
        // End-to-end, through the real parse path, for the AsciiDoc docs' own
        // `subs=attributes+` trick: a listing block whose substitution list
        // puts `attributes` *first* renders `pass:quotes[…]`'s stored markup
        // escaped, and the tree `SubstitutionGroup::apply` builds alongside it
        // must fold to exactly those bytes. This is the shape that makes the
        // reversed order a *blocker* for the authoritative fold rather than an
        // unclaimed form: a golden test already exercises it (see
        // `attribute_entry_substitutions`).
        use crate::blocks::{FindBlocks, IsBlock};

        let doc = Parser::default().parse(
            ":app-name: pass:quotes[MyApp^2^]\n\n[subs=attributes+]\n------\n{app-name}\n------\n",
        );

        let blocks: Vec<_> = doc.descendant_blocks().collect();
        assert_eq!(blocks.len(), 1, "expected one listing block: {blocks:?}");

        let rendered = blocks[0].rendered_html_content().unwrap();
        let inlines = blocks[0].inlines().unwrap();

        assert_eq!(rendered, "MyApp&lt;sup&gt;2&lt;/sup&gt;");

        assert_eq!(
            super::super::fold_html(
                inlines,
                &HtmlInlineRenderer {},
                &Parser::default().render_context()
            ),
            rendered,
            "fold diverged from the rendered string for {inlines:?}"
        );
    }

    #[test]
    fn a_missing_reference_inside_a_multi_line_span_is_a_documented_divergence() {
        // A `Styled` span is one opaque placeholder in the match string, so a
        // span straddling a line break hides the `\n`s a flat rendered string
        // would still show — and with them the line
        // correspondence a drop rests on. `MissingHandling::for_content`
        // therefore disables dropping for the whole content, leaving every
        // reference literal (this step's pre-increment behavior).
        let parser = parser_with_missing_mode("drop-line");
        let source = "_a\nb_ {undefined-thing}";

        let nodes = build(Span::new(source), &parser, None);
        let folded = fold_html(&nodes, &HtmlInlineRenderer {});

        assert!(
            folded.contains("{undefined-thing}"),
            "the reference must be left literal: {folded:?}"
        );

        // The golden recording, by contrast, drops the line the reference sits
        // on — which here is the span's own second half.
        assert_eq!(
            golden_attributes_in("attribute_refs_missing_drop-line", source, &parser),
            "<em>a"
        );
    }

    #[test]
    fn a_missing_reference_inside_a_multi_line_span_diverges_under_drop_too() {
        // The same guard applies under `drop`: it is the line *correspondence*
        // that is unsound, not the drop rule, so both modes fall back.
        let parser = parser_with_missing_mode("drop");
        let source = "_a\n{undefined-thing}\nb_";

        let nodes = build(Span::new(source), &parser, None);
        let folded = fold_html(&nodes, &HtmlInlineRenderer {});

        assert!(
            folded.contains("{undefined-thing}"),
            "the reference must be left literal: {folded:?}"
        );

        // The golden recording drops the (now empty) middle line from inside
        // the span's rendered markup.
        assert_eq!(
            golden_attributes_in("attribute_refs_missing_drop", source, &parser),
            "<em>a\nb</em>"
        );
    }
}
