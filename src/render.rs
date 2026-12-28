//! AsciiDoc -> HTML5, the only place the `asciidoc-html5` crate is touched.
//!
//! Only the in-memory entry points are used. `convert_file`/`load_file` compile
//! for wasm but hit `std::fs`, which does not exist in the browser.

use asciidoc_html5::{Options, ReferenceTime, SafeMode};
use asciidoc_parser::{
    Document, HasSpan, Parser, Span,
    blocks::{Block, FindBlocks, IsBlock},
    content::{SubstitutionGroup, SubstitutionStep},
    document::InterpretedValue,
    parser::Fidelity,
};
use regex::{Captures, Regex};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    sync::{LazyLock, OnceLock},
};

use crate::{link_edit, prose, source::LineRange, toc};

/// Body-only HTML for the preview pane, annotated with `data-source-line`.
pub(crate) fn preview_options() -> Options {
    // The document title is part of what a rich-text editor should show and
    // let you edit; embedded output leaves it out unless asked.
    pinned(
        Options::new()
            .embedded(true)
            .source_locations(true)
            .set_default("showtitle"),
    )
}

/// Pins the clock that drives `docdate`, `doctime` and their `local*` siblings.
///
/// Without this the renderer calls `SystemTime::now()`, which on
/// `wasm32-unknown-unknown` is not merely unavailable but *panics* — and a
/// panic aborts the whole wasm module, taking the editor down with it. The
/// browser has a perfectly good clock; hand it over instead.
fn pinned(options: Options) -> Options {
    let now = now();
    options.reference_time(now.clone()).input_mtime(now)
}

#[cfg(target_arch = "wasm32")]
fn now() -> ReferenceTime {
    let now = js_sys::Date::new_0();

    ReferenceTime::from_local(
        i64::from(now.get_full_year()),
        now.get_month() + 1, // JS months are 0-based.
        now.get_date(),
        now.get_hours(),
        now.get_minutes(),
        now.get_seconds(),
        // JS reports minutes *behind* UTC; the crate wants seconds ahead of it.
        -(now.get_timezone_offset() as i32) * 60,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn now() -> ReferenceTime {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);

    ReferenceTime::from_unix_timestamp(secs)
}

pub struct Preview {
    pub html: String,
    pub warnings: Vec<Warning>,
    pub paragraphs: prose::Paragraphs,
    pub(crate) headings: HeadingProjections,
    pub lists: crate::list_projection::Plans,
    pub verbatim: crate::verbatim_edit::Projections,
    pub(crate) passthroughs: Vec<crate::passthrough_block::PlainBlock>,
    pub toc_title: Option<toc::Title>,
    pub(crate) contents_id: Option<String>,
    pub(crate) has_placed_contents: bool,
    pub toc_entries: toc::Entries,
    pub links: link_edit::Links,
    pub(crate) include_targets: HashMap<usize, String>,
    pub(crate) reference_targets: crate::reference_targets::NativeTargets,
    pub diagrams: Vec<crate::diagram_edit::Projection>,
    pub(crate) images: Vec<crate::media_properties::ImagePreview>,
    pub(crate) playback: Vec<crate::media_properties::PlaybackPreview>,
    pub(crate) owned: Vec<crate::include_edit::compose::OwnedLine>,
    /// Whether it is a page of a comparison, which also shows what the reader
    /// of the published document sees and the converter leaves out.
    pub(crate) compared: bool,
    /// Whether the document has turned equations on, also in an included file.
    /// Only a comparison asks for it.
    pub(crate) equations: bool,
}

#[derive(Default)]
pub(crate) struct HeadingProjections {
    pub(crate) title: Option<HeadingProjection>,
    sections: HashMap<usize, Option<HeadingProjection>>,
}

impl HeadingProjections {
    pub(crate) fn section(&self, line: usize) -> Option<&HeadingProjection> {
        self.sections.get(&line)?.as_ref()
    }

    fn new(document: &Document<'_>, locations: &SourceLocations<'_>, source: &str) -> Self {
        let lines: Vec<_> = source.lines().collect();
        let project = |span: Span<'_>, level, caption: Option<&str>| {
            let range = locations.range(span)?;
            if range.start != range.end {
                return None;
            }
            let authored = *lines.get(range.start - 1)?;
            HeadingProjection::from_span(authored, span, range.start, level, caption)
        };
        let title = document
            .header()
            .title_source()
            .and_then(|span| project(span, 1, None));
        let mut sections = HashMap::new();
        for block in document.descendant_blocks() {
            let Block::Section(section) = block else {
                continue;
            };
            let Some(mut projection) = project(
                section.section_title_source(),
                section.level() + 1,
                block.caption(),
            ) else {
                continue;
            };
            projection.implicit_anchor = section.anchor().is_none()
                && section
                    .attrlist()
                    .and_then(|attributes| attributes.id())
                    .is_none()
                && !projection.suffix.contains("[[");
            let Some(rendered_line) = locations.line(section.span().line()) else {
                continue;
            };
            // The converter can attach the source location to the heading or
            // its section wrapper. Both coordinates must refer to this title.
            if projection.line != rendered_line {
                sections
                    .entry(projection.line)
                    .and_modify(|previous| *previous = None)
                    .or_insert(Some(projection.clone()));
            }
            sections
                .entry(rendered_line)
                .and_modify(|previous| *previous = None)
                .or_insert(Some(projection));
        }
        Self { title, sections }
    }
}

#[derive(Clone)]
pub(crate) struct HeadingProjection {
    pub(crate) line: usize,
    pub(crate) level: usize,
    pub(crate) text: String,
    pub(crate) prefix: String,
    pub(crate) suffix: String,
    pub(crate) caption: Option<String>,
    pub(crate) implicit_anchor: bool,
}

impl HeadingProjection {
    pub(crate) fn from_span(
        authored: &str,
        span: Span<'_>,
        line: usize,
        level: usize,
        caption: Option<&str>,
    ) -> Option<Self> {
        let offset = authored.char_indices().nth(span.col().checked_sub(1)?)?.0;
        let prefix = authored.get(..offset)?;
        if !prefix.starts_with(['=', '#']) {
            return None;
        }
        let text = span.data().trim_end_matches([' ', '\t']);
        let suffix = authored.get(offset..)?.strip_prefix(text)?;
        Some(Self {
            line,
            level,
            text: text.to_owned(),
            prefix: prefix.to_owned(),
            suffix: suffix.to_owned(),
            caption: caption.map(str::to_owned),
            implicit_anchor: false,
        })
    }
}

/// Translates the converter's preprocessed line numbers to verified lines in
/// the document being edited. A line from an include or a generated rewrite
/// does not have a writable location in that document.
pub(crate) struct SourceLocations<'source> {
    root: Span<'source>,
    mapped: Vec<Option<usize>>,
}

impl<'source> SourceLocations<'source> {
    pub(crate) fn new(document: &'source Document<'_>, source: &str) -> Self {
        let original: Vec<_> = source.lines().collect();
        let root = document.span();
        let mapped = root
            .data()
            .lines()
            .enumerate()
            .map(|(index, parsed)| {
                let origin = document.source_map().origin_at(index + 1, 1);
                let raw = original.get(origin.line.checked_sub(1)?)?;
                (origin.file.is_none()
                    && origin.fidelity == Fidelity::Verbatim
                    && raw.trim_end() == parsed.trim_end())
                .then_some(origin.line)
            })
            .collect();
        Self { root, mapped }
    }

    pub(crate) fn line(&self, parsed: usize) -> Option<usize> {
        self.mapped.get(parsed.checked_sub(1)?).copied().flatten()
    }

    pub(crate) fn range(&self, span: Span<'_>) -> Option<LineRange> {
        let parsed = self.parsed_span_start(span)?;
        let start = self.line(parsed)?;
        let last = span.data().lines().count().saturating_sub(1);
        (1..=last)
            .all(|offset| self.line(parsed + offset) == Some(start + offset))
            .then_some(LineRange {
                start,
                end: start + last,
            })
    }

    pub(crate) fn parsed_span_start(&self, span: Span<'_>) -> Option<usize> {
        // Independently parsed nested content has its own offsets. Equal
        // text at a coinciding offset is insufficient to identify its source.
        let offset = span.byte_offset().checked_sub(self.root.byte_offset())?;
        let in_root = self.root.data().get(offset..offset + span.data().len())?;
        std::ptr::eq(in_root, span.data()).then_some(span.line())
    }

    // Each argument is a separate lookup, and the only caller passes them all.
    #[allow(clippy::too_many_arguments)]
    fn annotate_html(
        &self,
        html: &str,
        includes: &HashMap<usize, String>,
        owned: &HashSet<usize>,
        images: &HashSet<usize>,
        media_targets: &HashMap<usize, usize>,
        playback: &HashSet<usize>,
        markdown_quotes: &HashSet<usize>,
        compound_data_cells: &HashMap<usize, String>,
    ) -> String {
        // Match attributes within start tags, keeping identical text in prose
        // and in other quoted attributes intact.
        static SOURCE_LINE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(<[A-Za-z][\w:-]*(?:\s+[\w:-]+(?:=(?:"[^"]*"|'[^']*'|[^\s"'=<>]+))?)*?) data-source-line="([0-9]+)""#)
                .expect("valid source-line markup pattern")
        });
        SOURCE_LINE
            .replace_all(html, |captures: &Captures<'_>| {
                let tag_start = &captures[1];
                let Some(parsed) = captures[2].parse().ok() else {
                    return tag_start.to_string();
                };
                let mut annotated = tag_start.to_owned();
                if !compound_data_cells.is_empty() {
                    // A private cell has its own line numbering. Keep this value
                    // until the DOM can distinguish cell and document coordinates.
                    let _ = write!(annotated, " data-preview-parser-line=\"{parsed}\"");
                    if tag_start.starts_with("<table class=\"tableblock ")
                        && let Some(coordinates) = compound_data_cells.get(&parsed)
                    {
                        let _ = write!(annotated, " data-preview-compound-cells=\"{coordinates}\"");
                    }
                }
                if let Some(line) = self.line(parsed) {
                    annotated.push_str(&format!(" data-source-line=\"{line}\""));
                }
                if markdown_quotes.contains(&parsed)
                    && (tag_start.contains(" class=\"quoteblock\"")
                        || tag_start.contains(" class=\"quoteblock "))
                {
                    annotated.push_str(" data-preview-markdown-quote=\"\"");
                }
                if [
                    "<div class=\"paragraph\"",
                    "<div class=\"listingblock",
                    "<div class=\"literalblock",
                ]
                .iter()
                .any(|prefix| tag_start.starts_with(prefix))
                    && let Some(marker) = includes.get(&parsed)
                {
                    annotated.push_str(&format!(" data-edit-includes=\"{marker}\""));
                }
                if owned.contains(&parsed) {
                    annotated.push_str(&format!(" data-owned-line=\"{parsed}\""));
                }
                if (tag_start.starts_with("<div class=\"imageblock")
                    || tag_start.starts_with("<div class=\"videoblock")
                    || tag_start.starts_with("<div class=\"audioblock"))
                    && let Some(target) = media_targets.get(&parsed)
                {
                    let _ = write!(annotated, " data-edit-media-line=\"{target}\"");
                }
                if images.contains(&parsed)
                    && (tag_start.contains(" class=\"imageblock\"")
                        || tag_start.contains(" class=\"imageblock "))
                {
                    annotated.push_str(&format!(" data-preview-image-line=\"{parsed}\""));
                }
                if playback.contains(&parsed)
                    && ["audioblock", "videoblock"].iter().any(|kind| {
                        tag_start.contains(&format!(" class=\"{kind}\""))
                            || tag_start.contains(&format!(" class=\"{kind} "))
                    })
                {
                    annotated.push_str(&format!(" data-preview-playback-line=\"{parsed}\""));
                }
                annotated
            })
            .into_owned()
    }
}

/// Renders `src` and records which generated content maps back to its source.
#[cfg(test)]
pub fn render(src: &str, rich: bool) -> Preview {
    render_project(src, rich, None)
}

pub(crate) fn render_project(
    src: &str,
    rich: bool,
    composition: Option<&crate::include_edit::compose::Composition>,
) -> Preview {
    render_with_variant(src, rich, composition, &Default::default())
}

pub(crate) fn render_with_variant(
    src: &str,
    rich: bool,
    composition: Option<&crate::include_edit::compose::Composition>,
    overrides: &crate::preview_variant::Overrides,
) -> Preview {
    render_as(src, (rich, false), composition, overrides)
}

/// Renders a page that is only read, for comparing it with another one.
pub(crate) fn render_compared(
    src: &str,
    composition: Option<&crate::include_edit::compose::Composition>,
    overrides: &crate::preview_variant::Overrides,
) -> Preview {
    render_as(src, (false, true), composition, overrides)
}

fn render_as(
    src: &str,
    (rich, compared): (bool, bool),
    composition: Option<&crate::include_edit::compose::Composition>,
    overrides: &crate::preview_variant::Overrides,
) -> Preview {
    // The pinned publisher initializes iconsdir from API settings before
    // processing the source header. The spelling avoids a second derivation
    // from an authored imagesdir in the HTML parser.
    let default_icons = overrides
        .get("imagesdir")
        .and_then(Option::as_deref)
        .map_or_else(
            || "images/icons".to_owned(),
            |directory| format!("{}/icons", directory.trim_end_matches('/')),
        );
    let base = preview_options().attribute_default("iconsdir", default_icons);
    let mut options = crate::preview_variant::configure(base, overrides);
    if rich {
        options = options.set("asciidoc-editor-icon-set-metadata");
    }
    if let Some(composition) = composition {
        options = composition.options(options, src);
    }
    let (mut doc, mut options) = crate::section_styles::load_with_options(src, options);
    if !overrides.contains_key("icons")
        && let Some(mode) = local_icon_mode(&doc)
    {
        let configured = options.attribute("icons", mode);
        (doc, options) = crate::section_styles::load_with_options(src, configured);
    }
    let locations = SourceLocations::new(&doc, src);
    let compound_data_cells =
        crate::table_structure::compound_data_cell_coordinates(&doc, &locations);
    let warnings = doc
        .warnings()
        .map(|w| Warning {
            line: doc.origin_of(w.source).line,
            message: humanize(&format!("{:?}", w.warning)),
        })
        .collect();
    let includes = if src.contains("include::") {
        crate::include_edit::preview_link_map(&doc, src)
    } else {
        Default::default()
    };

    let owned = composition
        .map(|workspace| workspace.projections(&doc))
        .unwrap_or_default();
    let owned_lines = owned.iter().map(|block| block.rendered).collect();
    // A block starts at its first title or attribute list. The media
    // target may be several metadata groups (and blank lines) later.
    // Use the parser's verified target instead of searching ahead in prose.
    let media_targets = doc
        .descendant_blocks()
        .filter_map(|block| {
            let Block::Media(media) = block else {
                return None;
            };
            let first = media.span().line();
            let target = locations.range(*media.target()?)?.start;
            (locations.line(first)? != target).then_some((first, target))
        })
        .collect();
    let images = crate::media_properties::image_previews(&doc, &locations);
    let image_lines = images.iter().map(|image| image.line).collect();
    let playback = crate::media_properties::scoped_playback(&doc, &locations);
    let playback_lines = playback.iter().map(|media| media.line).collect();
    let paragraphs = if rich {
        prose::from_document(&doc, &locations, src)
    } else {
        prose::Paragraphs::default()
    };
    let html = with_document_details(&doc, canvas_document_html(&doc, &options));
    let mut preview = Preview {
        owned,
        compared,
        equations: !matches!(doc.attribute_value("stem"), InterpretedValue::Unset),
        html: locations.annotate_html(
            &html,
            &includes.markers,
            &owned_lines,
            &image_lines,
            &media_targets,
            &playback_lines,
            paragraphs.markdown_quote_lines(),
            &compound_data_cells,
        ),
        include_targets: includes.targets,
        images,
        playback,
        warnings,
        diagrams: crate::diagram_edit::from_document(&doc, &locations, src),
        paragraphs,
        headings: if rich {
            HeadingProjections::new(&doc, &locations, src)
        } else {
            HeadingProjections::default()
        },
        lists: if rich {
            crate::list_projection::from_document(&doc, &locations, src)
        } else {
            crate::list_projection::Plans::default()
        },
        verbatim: if rich {
            crate::verbatim_edit::from_document(&doc, &locations)
        } else {
            crate::verbatim_edit::Projections::default()
        },
        passthroughs: if rich {
            crate::passthrough_block::from_document(&doc, &locations, src)
        } else {
            Vec::new()
        },
        toc_title: if rich {
            toc::from_document(&doc, src)
        } else {
            None
        },
        contents_id: if rich { toc::contents_id(&doc) } else { None },
        has_placed_contents: rich
            && doc.toc_mode() == asciidoc_parser::document::TocMode::Macro
            && toc::contents_id(&doc).is_some(),
        toc_entries: if rich {
            toc::entries_from_document(&doc, src)
        } else {
            toc::Entries::default()
        },
        reference_targets: if rich {
            crate::reference_targets::NativeTargets::from_document(&doc, &locations)
        } else {
            crate::reference_targets::NativeTargets::default()
        },
        links: if rich {
            link_edit::from_document(&doc, src)
                .into_iter()
                .filter_map(|(line, edits)| Some((locations.line(line)?, edits)))
                .collect()
        } else {
            link_edit::Links::default()
        },
    };
    if compared {
        preview.html = crate::compare::notes::note(preview.html, &doc);
    }
    preview
}

/// Secure previews opt in only to native font and relative file icons. Keep
/// server-side resource handling and unrelated document attributes in Secure.
fn local_icon_mode(document: &Document<'_>) -> Option<String> {
    let authored = document
        .header()
        .attributes()
        .rfind(|entry| entry.name().data().eq_ignore_ascii_case("icons"))?;
    let mode = match authored.value() {
        InterpretedValue::Unset => return None,
        InterpretedValue::Value(value) => value.as_str(),
        InterpretedValue::Set => "image",
    };
    if matches!(document.attribute_value("iconsdir"), InterpretedValue::Value(path) if !relative_icon_path(&path))
    {
        return None;
    }
    if document.descendant_blocks().any(|block| {
        matches!(block, Block::Admonition(_))
            && block
                .attrlist()
                .and_then(|attributes| attributes.named_attribute("icon"))
                .is_some_and(|icon| !relative_icon_path(icon.value()))
    }) {
        return None;
    }
    if mode == "font" {
        return Some("font".into());
    }
    if !mode.bytes().all(|byte| byte.is_ascii_alphanumeric())
        || matches!(document.attribute_value("icontype"), InterpretedValue::Value(value) if !value.bytes().all(|byte| byte.is_ascii_alphanumeric()))
    {
        return None;
    }
    Some(mode.to_string())
}

fn relative_icon_path(value: &str) -> bool {
    !value.trim_start().starts_with('/')
        && !value.contains([':', '\\'])
        && !value.chars().any(char::is_control)
}

pub(crate) fn canvas_document_html(document: &Document<'_>, options: &Options) -> String {
    let mut html = asciidoc_html5::convert_document_with(document, options);
    // Comment-only preambles in the Rust parser produce an empty wrapper.
    // Asciidoctor suppresses that wrapper, including before a tagged section.
    const EMPTY_PREAMBLE: &str =
        "<div id=\"preamble\">\n<div class=\"sectionbody\">\n</div>\n</div>\n";
    if let Some(start) = html.find(EMPTY_PREAMBLE)
        && document.child_blocks().any(|block| {
            matches!(block, Block::Preamble(preamble) if preamble.span().data().lines().all(|line| {
                let line = line.trim();
                line.is_empty() || line.starts_with("//")
            }))
        })
    {
        html.replace_range(start..start + EMPTY_PREAMBLE.len(), "");
    }
    html
}

/// Embedded HTML omits the byline. Insert the resolved document metadata
/// between the document title and the following content in the editor canvas.
fn with_document_details(document: &Document<'_>, mut html: String) -> String {
    if document.is_attribute_set("noheader") {
        return html;
    }
    let attribute = |name| match document.attribute_value(name) {
        InterpretedValue::Value(value) if !value.is_empty() => Some(value),
        _ => None,
    };
    let authors = document.header().authors();
    let number = attribute("revnumber");
    let date = attribute("revdate");
    let remark = attribute("revremark");
    if authors.is_empty() && number.is_none() && date.is_none() && remark.is_none() {
        return html;
    }

    let parser = Parser::default();
    let replacements = SubstitutionGroup::Custom(vec![SubstitutionStep::CharacterReplacements]);
    let mut details = String::from("<div class=\"document-details\">");
    for author in authors {
        let name = parser.apply_substitutions(author.name(), &replacements);
        let name = metadata_text(&name);
        write!(&mut details, "<span class=\"author\">{name}</span><br>").unwrap();
        if let Some(contact) = author.email().filter(|contact| !contact.is_empty()) {
            let scheme = if contact.starts_with("https://") || contact.starts_with("http://") {
                ""
            } else {
                "mailto:"
            };
            let contact = metadata_text(contact);
            write!(
                &mut details,
                "<a href=\"{scheme}{contact}\">{contact}</a><br>"
            )
            .unwrap();
        }
    }
    if let Some(number) = number {
        let label = attribute("version-label")
            .unwrap_or_default()
            .to_lowercase();
        let comma = if date.is_some() { "," } else { "" };
        let label = metadata_text(&label);
        let number = metadata_text(&number);
        write!(
            &mut details,
            "<span class=\"revision-number\">{label} {number}{comma}</span>"
        )
        .unwrap();
    }
    if let Some(date) = date {
        write!(
            &mut details,
            " <span class=\"revision-date\">{}</span>",
            metadata_text(&date)
        )
        .unwrap();
    }
    if let Some(remark) = remark {
        write!(
            &mut details,
            "<br><span class=\"revision-remark\">{}</span>",
            metadata_text(&remark)
        )
        .unwrap();
    }
    details.push_str("</div>\n");

    let offset = document
        .doctitle()
        .map(|title| format!("<h1>{title}</h1>\n"))
        .filter(|heading| html.starts_with(heading))
        .map_or(0, |heading| heading.len());
    html.insert_str(offset, &details);
    html
}

fn metadata_text(value: &str) -> String {
    crate::document_settings::plain_text(value)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Refreshes the edit plan when the title changes while the preview is held.
pub fn toc_title(src: &str) -> Option<toc::Title> {
    let doc = asciidoc_html5::load_with(src, &preview_options());
    toc::from_document(&doc, src)
}

/// Renders a complete, self-contained HTML file for download.
///
/// `SafeMode::Secure` (the default) forces `linkcss`, which would leave the
/// downloaded file unstyled when opened from `file://`; `Safe` embeds the
/// stylesheet instead. There is no filesystem to protect in wasm, so the
/// relaxation costs nothing here.
pub fn render_standalone(src: &str) -> String {
    let opts = pinned(
        Options::new()
            .standalone(true)
            .safe_mode(SafeMode::Safe)
            .unset("linkcss"),
    );

    asciidoc_html5::convert_with(src, &opts)
}

/// Asciidoctor's own stylesheet, taken back out of a standalone render.
///
/// The renderer embeds this already and picks it whenever the caller supplies
/// no stylesheet of its own, so the string is in the wasm either way. Keeping
/// a second copy to style the preview with would be 29 KB spent on nothing.
///
/// Rendering an empty document is the only way to it: the constant is private
/// to the renderer, and `Options::stylesheet_content` only sets one.
pub fn stylesheet() -> &'static str {
    static EXTRACTED: OnceLock<String> = OnceLock::new();

    EXTRACTED.get_or_init(|| {
        let html = render_standalone("");

        html.split_once("<style>")
            .and_then(|(_, rest)| rest.split_once("</style>"))
            .map(|(css, _)| css.trim().to_string())
            .unwrap_or_default()
    })
}

/// Turns a `WarningType` debug string into something readable in a status bar:
/// `UnterminatedDelimitedBlock` -> `unterminated delimited block`.
///
/// The crate does not implement `Display` for its warning types, and the debug
/// form is close enough to prose to be worth reshaping rather than maintaining
/// a match arm per variant.
fn humanize(debug: &str) -> String {
    // Debug prints the full path, e.g. `WarningType::UnterminatedDelimitedBlock`.
    let debug = debug.rsplit("::").next().unwrap_or(debug);

    // Variants with payloads debug as `Name(..)`; only the name is reshaped.
    let (name, payload) = match debug.find('(') {
        Some(at) => (&debug[..at], &debug[at..]),
        None => (debug, ""),
    };

    let mut words = String::with_capacity(name.len() + 8);
    for (i, c) in name.char_indices() {
        if c.is_uppercase() && i > 0 {
            words.push(' ');
        }
        words.extend(c.to_lowercase());
    }
    words.push_str(payload);
    words
}

/// A parser warning, flattened for display.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub line: usize,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separated_metadata_groups_keep_the_final_title_and_the_list_start() {
        let source = "= Guide\r\n:art: figures\r\n\r\n\
            .Earlier caption\r\n\r\n.Final caption\r\nimage::{art}/scale.png[Scale]\r\n\r\n\
            .Instructions\r\n\r\n[start=7]\r\n. Inspect\r\n+\r\nimage::{art}/dial.svg[Dial]\r\n+\r\n[NOTE]\r\nKeep working.\r\n. Finish\r\n";
        let doc = asciidoc_html5::load_with(source, &preview_options());
        let image = doc
            .descendant_blocks()
            .find(|b| matches!(b, Block::Media(_)))
            .unwrap();
        let title = image.title_source().unwrap();
        assert_eq!((title.line(), title.data()), (6, "Final caption"));
        let list = doc
            .descendant_blocks()
            .find(|b| matches!(b, Block::List(_)))
            .unwrap();
        assert_eq!(list.title_source().unwrap().data(), "Instructions");
        assert!(matches!(list, Block::List(inner) if inner.start() == Some(7)));
        assert_eq!(list.child_blocks().count(), 2);
        let first = list.child_blocks().next().unwrap();
        assert!(
            matches!(first.child_blocks().nth(1), Some(Block::Media(media)) if media.resolved_target() == "figures/dial.svg")
        );
        let html = render(source, true).html;
        assert!(
            !html.contains("image::") && !html.contains("Earlier caption"),
            "{html}"
        );
        assert!(html.contains("figures/scale.png"), "{html}");
        assert!(html.contains("data-edit-media-line=\"7\""), "{html}");
    }

    #[test]
    fn compact_styled_list_admonitions_keep_following_paragraphs_and_images_on_the_item() {
        for label in ["NOTE", "TIP", "WARNING", "CAUTION", "IMPORTANT"] {
            let source = format!(
                ". Start +\n[{label}] \nCheck the dial. \n+\nTry again. \n..Use the scale.\n+\nimage::dial.svg[Dial]\n\n. Finish\n"
            );
            let doc = asciidoc_html5::load_with(&source, &preview_options());
            let list = doc
                .descendant_blocks()
                .find(|b| matches!(b, Block::List(_)))
                .unwrap();
            assert_eq!(list.child_blocks().count(), 2);
            let first = list.child_blocks().next().unwrap();
            let blocks = first.child_blocks().collect::<Vec<_>>();
            assert!(matches!(
                blocks.as_slice(),
                [
                    Block::Simple(_),
                    Block::Admonition(_),
                    Block::Simple(_),
                    Block::Media(_)
                ]
            ));
            assert_eq!(blocks[3].span().line(), 8);
        }
        for standalone in ["[NOTE]\n====\nSeparate.\n====", "[WARNING]\nSeparate."] {
            let source = format!("* Last item\n\n{standalone}\n");
            let doc = asciidoc_html5::load_with(&source, &preview_options());
            let item = doc
                .descendant_blocks()
                .find(|b| matches!(b, Block::ListItem(_)))
                .unwrap();
            assert_eq!(item.child_blocks().count(), 1);
        }
    }

    #[test]
    fn comments_do_not_consume_following_block_macros_or_admonitions() {
        let source = "= Guide\r\n:toc: macro\r\n:artwork: figures\r\n\r\n\
            // Art\r\n// Translation\r\nimage::{artwork}/dial.svg[Dial]\r\n\r\n\
            // Sound\r\naudio::dial.ogg[]\r\n\r\n// Film\r\nvideo::dial.mp4[]\r\n\r\n\
            // Reminder\r\nNOTE: Check the dial.\r\n\r\n// Index\r\ntoc::[]\r\n\r\n\
            == Setup\r\n\r\nA paragraph\r\n// An internal comment\r\nNOTE: still prose.\r\n";
        let document = asciidoc_html5::load_with(source, &preview_options());
        let lines: Vec<_> = document
            .descendant_blocks()
            .filter(|block| matches!(block, Block::Media(_) | Block::Toc(_) | Block::Admonition(_)))
            .map(|block| block.span().line())
            .collect();
        assert_eq!(lines, [7, 10, 13, 16, 19]);
        let html = render(source, true).html;
        assert!(html.contains("figures/dial.svg"), "{html}");
        assert!(html.contains("NOTE: still prose."), "{html}");
    }

    #[test]
    fn identifies_the_generated_caption_at_the_authored_section_heading() {
        let preview = render(
            "= Guide\n:appendix-caption: Supplement\n:sectnums:\n\n== Procedure\n\n[appendix]\n== *Settings*\n",
            true,
        );
        let heading = preview.headings.section(8).unwrap();
        assert_eq!(heading.caption.as_deref(), Some("Supplement A: "));
        assert_eq!(heading.text, "*Settings*");
        assert_eq!(preview.headings.section(7).unwrap().line, 8);
        assert!(
            preview
                .html
                .contains("Supplement A: <strong>Settings</strong>")
        );
    }

    #[test]
    fn maps_only_the_parser_title_inside_hash_markers_padding_and_inline_anchors() {
        let preview = render(
            "#  Guide #\r\n\r\n##\t*Gauge* setup [[inspection]]\t##\r\n\r\nDetails.\r\n",
            true,
        );
        let title = preview.headings.title.as_ref().unwrap();
        assert_eq!((title.line, title.level), (1, 1));
        assert_eq!(
            (
                title.prefix.as_str(),
                title.text.as_str(),
                title.suffix.as_str()
            ),
            ("#  ", "Guide", " #")
        );
        let section = preview.headings.section(3).unwrap();
        assert_eq!((section.line, section.level), (3, 2));
        assert_eq!(
            (
                section.prefix.as_str(),
                section.text.as_str(),
                section.suffix.as_str()
            ),
            ("##\t", "*Gauge* setup", " [[inspection]]\t##")
        );
    }

    #[test]
    fn the_stylesheet_can_be_taken_back_out_of_a_render() {
        let css = stylesheet();

        assert!(css.len() > 20_000, "only got {} bytes", css.len());
        assert!(css.starts_with("/*! Asciidoctor default stylesheet"));
        assert!(css.contains(".admonitionblock"), "not the whole stylesheet");
    }

    #[test]
    fn renders_body_only_with_source_lines() {
        let Preview { html, warnings, .. } = render("= Title\n\nHello *world*.", true);

        assert!(html.contains("<strong>world</strong>"));
        assert!(html.contains("data-source-line="));
        assert!(!html.contains("<html"), "embedded output must be body-only");
        assert!(warnings.is_empty());
    }

    #[test]
    fn secure_preview_accepts_local_icon_assets_and_keeps_remote_icons_as_text() {
        let template = "= Guide\n:icons: image\n:iconsdir: ICONS\n\nWARNING: Use this fixture.";
        let local = render(&template.replace("ICONS", "artwork/icons"), true);
        assert!(local.html.contains(r#"src="artwork/icons/warning.png""#));

        let remote = render(
            &template.replace("ICONS", "https://example.test/icons"),
            true,
        );
        assert!(remote.html.contains(r#"<div class="title">Warning</div>"#));
        assert!(!remote.html.contains("example.test"));

        let override_source = "= Guide\n:icons: font\n\n[icon=//example.test/caution.svg]\nWARNING: Use this fixture.";
        let override_preview = render(override_source, true);
        assert!(
            override_preview
                .html
                .contains(r#"<div class="title">Warning</div>"#)
        );
        assert!(!override_preview.html.contains("example.test"));

        let inline = render(
            &template.replace("ICONS", "artwork/icons").replace(
                "WARNING: Use this fixture.",
                "Inspect icon:warning[alt=Safety marker].\n\nWARNING: Use this fixture.",
            ),
            true,
        );
        assert!(
            inline.html.contains(
                r#"<span class="icon"><img src="artwork/icons/warning.png" alt="Safety marker""#
            ),
            "{}",
            inline.html
        );
        assert!(
            inline
                .html
                .contains(r#"<div class="admonitionblock warning""#)
        );
    }

    #[test]
    fn preview_font_icon_metadata_uses_each_parsed_scope_and_stays_out_of_export() {
        let source = concat!(
            "= Guide\n:icons: font\n:house-face: far\n:brand-face: fab\n:icon-set: {house-face}\n",
            "\nFirst icon:heart[].\n\n:icon-set: fas\n",
            "\nSecond icon:heart[], explicit icon:github[set={brand-face}].\n",
            "\n:icon-set: fab\n\nThird icon:github[].\n",
        );
        let html = render(source, true).html;
        for expected in [
            r#"class="fa fa-heart" data-preview-icon-default-set="far""#,
            r#"class="fa fa-heart" data-preview-icon-default-set="fas""#,
            r#"class="fa fa-github" data-preview-icon-default-set="fas" data-preview-icon-macro-set="fab""#,
            r#"class="fa fa-github" data-preview-icon-default-set="fab""#,
        ] {
            assert!(html.contains(expected), "{expected} missing from {html}");
        }
        let export = render_standalone(source);
        assert!(export.contains(r#"<i class="fa fa-heart"></i>"#));
        assert!(!export.contains("data-preview-icon-"));
    }

    #[test]
    fn preview_font_icon_fallback_metadata_uses_native_alt_substitutions() {
        let source = "= Guide\n:icons: font\n:advisory-name: Inspect first\n\nUse icon:some-icon[alt='{advisory-name}'] and icon:another-icon[].";
        let canvas = render(source, true).html;
        assert!(
            canvas.contains(r#"data-preview-icon-alt="Inspect first""#),
            "{canvas}"
        );
        assert!(
            canvas.contains(r#"data-preview-icon-alt="another icon""#),
            "{canvas}"
        );
        let html = render_standalone(source);
        assert!(
            html.contains(r#"<i class="fa fa-some-icon"></i>"#),
            "{html}"
        );
        assert!(!html.contains("data-preview-icon-alt"));
    }

    #[test]
    fn icon_defaults_match_the_pinned_publisher_with_authored_and_variant_artwork_folders() {
        let source =
            "= Guide\n:icons: image\n:imagesdir: authored-art\n\nWARNING: Use this fixture.";
        let published_default = render(source, true);
        assert!(
            published_default
                .html
                .contains(r#"src="images/icons/warning.png""#)
        );
        assert!(!published_default.html.contains("authored-art/icons"));

        let variant = crate::preview_variant::Overrides::from([(
            "imagesdir".into(),
            Some("variant-art".into()),
        )]);
        let changed = render_with_variant(source, true, None, &variant);
        assert!(
            changed
                .html
                .contains(r#"src="variant-art/icons/warning.png""#)
        );

        let source = source.replace(":imagesdir:", ":iconsdir: authored-symbols\n:imagesdir:");
        let explicit = render_with_variant(&source, true, None, &variant);
        assert!(
            explicit
                .html
                .contains(r#"src="authored-symbols/warning.png""#)
        );

        let mut variant = variant;
        variant.insert("iconsdir".into(), Some("variant-symbols".into()));
        let explicit_variant = render_with_variant(&source, true, None, &variant);
        assert!(
            explicit_variant
                .html
                .contains(r#"src="variant-symbols/warning.png""#)
        );
    }

    #[test]
    fn document_details_follow_the_title_and_escape_authored_markup() {
        let source = "= Guide\nLina O'Brien <https://example.org/person?a=1&b=2>\nv2.0, 2026-03-04: Keep <start> and &#60;end&#62;\n:toc:\n\n== Overview\n\nBody.\n";
        let html = render(source, true).html;
        let details = html.find("<div class=\"document-details\">").unwrap();
        assert!(html.find("</h1>").unwrap() < details);
        assert!(details < html.find("id=\"toc\"").unwrap());
        assert!(html.contains("Lina O’Brien"), "{html}");
        assert!(
            html.contains("href=\"https://example.org/person?a=1&amp;b=2\""),
            "{html}"
        );
        assert!(
            html.contains("Keep &lt;start&gt; and &amp;#60;end&amp;#62;"),
            "{html}"
        );
        let hidden = source.replace(":toc:", ":toc:\n:noheader:");
        assert!(!render(&hidden, true).html.contains("document-details"));
    }

    #[test]
    fn body_attributes_after_comments_keep_their_lines_and_apply_once() {
        let source = "= Guide\r\n:color: white\r\n:weight: heavy\r\n\r\nIntro.\r\n\r\n\
            // Options\r\n// For this topic\r\n:color: black\r\n:weight:\tlight\r\n\
            // Numbering\r\n:serial: {counter:batch}\r\n\r\n\
            Use {color} {weight} {serial} and {counter:batch}.\r\n\r\n\
            // Reset\r\n:weight!:\r\n\r\n\
            More prose.\r\n// Internal comment\r\n:color: blue\r\n\r\nStill {color}.\r\n";
        let document = asciidoc_html5::load_with(source, &preview_options());
        let lines: Vec<_> = document
            .descendant_blocks()
            .filter(|block| matches!(block, Block::DocumentAttribute(_)))
            .map(|block| block.span().line())
            .collect();
        assert_eq!(lines, [9, 10, 12, 17]);
        let html = render(source, true).html;
        assert!(!html.contains(":color: black"), "{html}");
        assert!(!html.contains(":weight!:"), "{html}");
        assert!(html.contains("Use black light 1 and 2."), "{html}");
        assert!(html.contains(":color: blue"), "{html}");
        assert!(html.contains("Still black."), "{html}");
    }

    #[test]
    fn comments_above_nested_include_attributes_do_not_expose_metadata() {
        use asciidoc_parser::{
            attributes::Attrlist,
            parser::{IncludeContent, IncludeFileHandler, IncludeResolution},
        };

        #[derive(Debug)]
        struct Topics;
        impl IncludeFileHandler for Topics {
            fn resolve_target(
                &self,
                _: Option<&str>,
                target: &str,
                _: &Attrlist<'_>,
                _: &Parser,
            ) -> IncludeResolution {
                let source = match target {
                    "topic.adoc" => "// Topic options\n:device: Gauge\n\ninclude::details.adoc[]\n",
                    "details.adoc" => "// Units\n:units: mm\n\n{device} reads in {units}.\n",
                    _ => return IncludeResolution::NotFound,
                };
                IncludeContent::new(source.to_owned()).into()
            }
        }

        let source = "= Guide\n\nIntroduction.\n\ninclude::topic.adoc[]\n";
        let options = preview_options()
            .safe_mode(SafeMode::Safe)
            .include_file_handler(Topics);
        let document = asciidoc_html5::load_with(source, &options);
        let html = canvas_document_html(&document, &options);
        assert!(!html.contains(":device:"), "{html}");
        assert!(!html.contains(":units:"), "{html}");
        assert!(html.contains("Gauge reads in mm."), "{html}");
    }

    #[test]
    fn consumes_comment_adjacent_legacy_unsets_without_rewriting_literal_text() {
        let source = "= Guide\r\n:icons: font\r\n\r\n// Unset the document option\r\n:!icons:\r\n// Keep this comment\r\n\r\n[source]\r\n----\r\n// A literal example\r\n:!literal:\r\n----\r\n\r\nContinue with the instructions.\r\n";
        let original = asciidoc_html5::load_with(source, &preview_options());
        let unset = original
            .descendant_blocks()
            .find(|block| matches!(block, Block::DocumentAttribute(_)))
            .unwrap();
        assert_eq!((unset.span().line(), unset.span().data()), (5, ":!icons:"));

        let html = render(source, true).html;
        assert!(!html.contains(":!icons:"), "{html}");
        assert!(html.contains(":!literal:"), "{html}");
        assert!(html.contains("data-source-line=\"14\""), "{html}");
        assert!(html.contains("Continue with the instructions."), "{html}");
    }

    #[test]
    fn preview_coordinates_use_the_original_line_after_hidden_content() {
        let src = "= Guide\n\nifdef::missing[]\nSame.\n\nendif::[]\n\nSame.\n";
        let html = render(src, true).html;
        assert!(
            html.contains("<div class=\"paragraph\" data-source-line=\"8\">"),
            "{html}"
        );
        assert!(
            !html.contains("<div class=\"paragraph\" data-source-line=\"4\">"),
            "{html}"
        );
    }

    /// Time-dependent attributes must resolve without touching `SystemTime`.
    #[test]
    fn resolves_date_attributes() {
        let html = render("= Title\n\nBuilt {docdate} at {doctime}.", false).html;

        assert!(
            !html.contains("{docdate}"),
            "docdate should resolve: {html}"
        );
        assert!(
            !html.contains("{doctime}"),
            "doctime should resolve: {html}"
        );
    }

    #[test]
    fn standalone_output_embeds_the_stylesheet() {
        let html = render_standalone("= Title\n\nBody.");

        assert!(html.contains("<html"));
        assert!(
            html.contains("<style>"),
            "export must not link the stylesheet"
        );
    }

    #[test]
    fn humanizes_warning_names() {
        assert_eq!(
            humanize("WarningType::UnterminatedDelimitedBlock"),
            "unterminated delimited block"
        );
        assert_eq!(
            humanize("UnterminatedDelimitedBlock"),
            "unterminated delimited block"
        );
        assert_eq!(
            humanize("MissingAttribute(\"x\")"),
            "missing attribute(\"x\")"
        );
        assert_eq!(humanize("Empty"), "empty");
    }

    #[test]
    fn warnings_carry_a_line_number() {
        // An unterminated delimited block is a classic silent-failure mode.
        let warnings = render("= Title\n\n----\nnever closed\n", false).warnings;

        assert!(!warnings.is_empty(), "expected a warning");
        assert!(warnings[0].line > 0);
    }
}
