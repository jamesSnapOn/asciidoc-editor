//! Source-backed document properties and template settings.

use std::{collections::BTreeMap, ops::Range, sync::LazyLock};

use asciidoc_html5::Options;
use asciidoc_parser::{
    Document, HasSpan, Span,
    blocks::{Block, FindBlocks, SimpleBlockStyle},
    document::{Attribute, InterpretedValue, RevisionLine},
    parser::Fidelity,
    warnings::WarningType,
};
use regex::Regex;

const TEMPLATE_ATTRIBUTES: &[&str] = &[
    "doctype",
    "pdf-theme",
    "pdf-themesdir",
    "pdf-fontsdir",
    "pdf-page-size",
    "pdf-page-layout",
    "imagesdir",
    "toc",
    "toc-title",
    "toclevels",
    "sectnums",
    "sectnumlevels",
    "partnums",
    "appendix-caption",
    "part-signifier",
    "chapter-signifier",
    "lang",
    "source-highlighter",
    "source-language",
    "table-frame",
    "table-grid",
    "table-stripes",
    "experimental",
    "stem",
    "icons",
];

/// Standard sheet sizes recognized by the PDF publisher's pdf-core.
pub(crate) const PAPER_SIZES: &[&str] = &[
    "A0",
    "A1",
    "A2",
    "A3",
    "A4",
    "A5",
    "A6",
    "A7",
    "A8",
    "A9",
    "A10",
    "2A0",
    "4A0",
    "B0",
    "B1",
    "B2",
    "B3",
    "B4",
    "B5",
    "B6",
    "B7",
    "B8",
    "B9",
    "B10",
    "C0",
    "C1",
    "C2",
    "C3",
    "C4",
    "C5",
    "C6",
    "C7",
    "C8",
    "C9",
    "C10",
    "RA0",
    "RA1",
    "RA2",
    "RA3",
    "RA4",
    "SRA0",
    "SRA1",
    "SRA2",
    "SRA3",
    "SRA4",
    "Executive",
    "Folio",
    "Legal",
    "Letter",
    "Tabloid",
];

type Edit = (Range<usize>, String);

pub(crate) struct DocumentSettings {
    pub title: String,
    pub author: String,
    pub attributes: BTreeMap<String, String>,
    hide_part_label: bool,
    hide_chapter_label: bool,
}

#[derive(Clone, Default)]
pub(crate) struct DocumentFormatting {
    pub book: bool,
    pub toc_position: String,
    pub toc_title: String,
    pub toc_depth: String,
    pub numbered: bool,
    pub number_special: bool,
    pub number_parts: bool,
    pub number_depth: String,
    pub appendix_label: String,
    pub part_label: String,
    pub chapter_label: String,
    pub hide_part_label: bool,
    pub hide_chapter_label: bool,
    pub language: String,
    pub source_highlighter: String,
    pub source_language: String,
    table_defaults: [Option<String>; TableDefault::ALL.len()],
    pub paper_size: String,
    pub orientation: String,
}

#[derive(Clone, Copy)]
pub(crate) enum TableDefault {
    Frame,
    Grid,
    Stripes,
}

impl TableDefault {
    pub(crate) const ALL: [Self; 3] = [Self::Frame, Self::Grid, Self::Stripes];

    fn attribute(self) -> &'static str {
        match self {
            Self::Frame => "table-frame",
            Self::Grid => "table-grid",
            Self::Stripes => "table-stripes",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Frame => "Table frame",
            Self::Grid => "Table grid lines",
            Self::Stripes => "Table row shading",
        }
    }

    pub(crate) fn choices(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Frame => &[
                ("all", "All sides"),
                ("ends", "Top and bottom"),
                ("sides", "Left and right"),
                ("none", "No frame"),
            ],
            Self::Grid => &[
                ("all", "Rows and columns"),
                ("rows", "Rows"),
                ("cols", "Columns"),
                ("none", "No grid lines"),
            ],
            Self::Stripes => &[
                ("none", "No shading"),
                ("even", "Even rows"),
                ("odd", "Odd rows"),
                ("hover", "Row under pointer (HTML)"),
                ("all", "All rows"),
            ],
        }
    }

    fn supports(self, value: &str) -> bool {
        self.choices().iter().any(|&(option, _)| option == value)
    }
}

impl DocumentFormatting {
    pub(crate) fn from_settings(settings: &DocumentSettings) -> Self {
        Self {
            hide_part_label: settings.hide_part_label,
            hide_chapter_label: settings.hide_chapter_label,
            ..Self::from_attributes(&settings.attributes)
        }
    }

    fn from_attributes(attributes: &BTreeMap<String, String>) -> Self {
        let value = |name| attributes.get(name).cloned().unwrap_or_default();
        Self {
            book: value("doctype") == "book",
            toc_position: value("toc"),
            toc_title: value("toc-title"),
            toc_depth: value("toclevels"),
            numbered: attributes.contains_key("sectnums"),
            number_special: value("sectnums") == "all",
            number_parts: attributes.contains_key("partnums"),
            number_depth: value("sectnumlevels"),
            appendix_label: value("appendix-caption"),
            part_label: value("part-signifier"),
            chapter_label: value("chapter-signifier"),
            hide_part_label: false,
            hide_chapter_label: false,
            language: value("lang"),
            source_highlighter: value("source-highlighter"),
            source_language: value("source-language"),
            table_defaults: TableDefault::ALL
                .map(|field| attributes.get(field.attribute()).cloned()),
            paper_size: value("pdf-page-size"),
            orientation: value("pdf-page-layout"),
        }
    }

    pub(crate) fn table_default(&self, field: TableDefault) -> Option<&str> {
        self.table_defaults[field as usize].as_deref()
    }

    pub(crate) fn set_table_default(&mut self, field: TableDefault, choice: String) {
        if choice.is_empty() || field.supports(&choice) {
            self.table_defaults[field as usize] = (!choice.is_empty()).then_some(choice);
        }
    }

    pub(crate) fn changes<'a>(
        &'a self,
        previous: &Self,
        show_contents: bool,
        showed_contents: bool,
    ) -> Vec<(&'static str, Option<&'a str>)> {
        let mut attributes = Vec::new();
        if show_contents != showed_contents
            || (show_contents && self.toc_position != previous.toc_position)
        {
            attributes.push(("toc", show_contents.then_some(self.toc_position.as_str())));
        }
        if self.numbered != previous.numbered
            || self.numbered && self.number_special != previous.number_special
        {
            attributes.push((
                "sectnums",
                self.numbered
                    .then_some(if self.number_special { "all" } else { "" }),
            ));
        }
        if self.number_parts != previous.number_parts {
            attributes.push(("partnums", self.number_parts.then_some("")));
        }
        for (name, value, old) in [
            ("toc-title", &self.toc_title, &previous.toc_title),
            ("toclevels", &self.toc_depth, &previous.toc_depth),
            ("sectnumlevels", &self.number_depth, &previous.number_depth),
            (
                "appendix-caption",
                &self.appendix_label,
                &previous.appendix_label,
            ),
            ("lang", &self.language, &previous.language),
            (
                "source-highlighter",
                &self.source_highlighter,
                &previous.source_highlighter,
            ),
            (
                "source-language",
                &self.source_language,
                &previous.source_language,
            ),
            ("pdf-page-size", &self.paper_size, &previous.paper_size),
            ("pdf-page-layout", &self.orientation, &previous.orientation),
        ] {
            if value != old {
                let value = value.trim();
                attributes.push((name, (!value.is_empty()).then_some(value)));
            }
        }
        for (name, text, prior_text, hidden, previously_hidden) in [
            (
                "part-signifier",
                &self.part_label,
                &previous.part_label,
                self.hide_part_label,
                previous.hide_part_label,
            ),
            (
                "chapter-signifier",
                &self.chapter_label,
                &previous.chapter_label,
                self.hide_chapter_label,
                previous.hide_chapter_label,
            ),
        ] {
            if !hidden && !previously_hidden && text != prior_text {
                let text = text.trim();
                attributes.push((name, (!text.is_empty()).then_some(text)));
            }
        }
        for field in TableDefault::ALL {
            let value = self.table_default(field);
            if value != previous.table_default(field) {
                attributes.push((field.attribute(), value));
            }
        }
        attributes
    }

    pub(crate) fn apply_heading_label_visibility(
        &self,
        mut source: String,
        previous: &Self,
    ) -> Result<String, String> {
        for (name, label, hidden, previously_hidden) in [
            (
                "part-signifier",
                &self.part_label,
                self.hide_part_label,
                previous.hide_part_label,
            ),
            (
                "chapter-signifier",
                &self.chapter_label,
                self.hide_chapter_label,
                previous.hide_chapter_label,
            ),
        ] {
            if hidden != previously_hidden {
                let declaration = match (hidden, label.trim()) {
                    (true, _) => AttributeChange::Unset,
                    (false, "") => AttributeChange::Clear,
                    (false, label) => AttributeChange::Set(label),
                };
                source = change_attribute(&source, name, declaration)?;
            }
        }
        Ok(source)
    }

    pub(crate) fn validate(&self, previous: &Self) -> Result<(), String> {
        if self.paper_size == previous.paper_size {
            return Ok(());
        }
        let value = self.paper_size.trim();
        if let Some((width, height)) = paper_dimensions(value) {
            static MEASUREMENT: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"^([0-9]+(?:\.[0-9]+)?)(?:in|cm|mm|p[txc])?$").unwrap()
            });
            let valid = |dimension| {
                MEASUREMENT.captures(dimension).is_some_and(|captures| {
                    captures[1]
                        .parse::<f64>()
                        .is_ok_and(|amount| amount.is_finite() && amount > 0.0)
                })
            };
            if !valid(width) || !valid(height) {
                return Err("Enter a positive width and height in points, inches, centimetres, or millimetres.".into());
            }
        } else if !value.is_empty()
            && !PAPER_SIZES
                .iter()
                .any(|name| name.eq_ignore_ascii_case(value))
        {
            return Err(
                "Enter a standard paper size such as A4 or Letter, or choose Custom paper size."
                    .into(),
            );
        }
        Ok(())
    }
}

pub(crate) fn paper_dimensions(value: &str) -> Option<(&str, &str)> {
    let value = value.trim();
    let dimensions = if let Some(inner) = value.strip_prefix('[') {
        inner.strip_suffix(']')?.split_once(',')?
    } else {
        let (width, height) = value.split_once('x')?;
        if !width.starts_with(|character: char| character.is_ascii_digit()) {
            return None;
        }
        (width, height)
    };
    Some((dimensions.0.trim(), dimensions.1.trim()))
}

pub(crate) fn read(source: &str) -> DocumentSettings {
    properties(&asciidoc_html5::load_with(
        source,
        &crate::render::preview_options(),
    ))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ManualPage {
    pub(crate) command: String,
    pub(crate) volume: String,
    pub(crate) purpose: String,
}

impl Default for ManualPage {
    fn default() -> Self {
        Self {
            command: String::new(),
            volume: "1".into(),
            purpose: String::new(),
        }
    }
}

pub(crate) fn read_manual_page(source: &str) -> ManualPage {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    let mut fields = ManualPage::default();
    if let Some((command, volume)) = manual_title(&document) {
        fields.command = command;
        fields.volume = volume;
    }
    if let Ok(Some(line)) = manual_name_line(&document, source)
        && let Some((_, purpose)) = manual_name_parts(&source[line.clone()])
    {
        fields.purpose = plain_text(&source[line.start + purpose.start..line.start + purpose.end]);
    }
    fields
}

pub(crate) fn apply_manual_page(source: &str, requested: &ManualPage) -> Result<String, String> {
    let command = requested.command.trim();
    let volume = requested.volume.trim();
    let purpose = requested.purpose.trim();
    let name_character = |character: char| {
        !character.is_whitespace() && !character.is_control() && !"(),".contains(character)
    };
    if command.is_empty() || !command.chars().all(name_character) {
        return Err("Enter one command name without spaces, commas or parentheses.".into());
    }
    let mut volume_chars = volume.chars();
    if !volume_chars
        .next()
        .is_some_and(|digit| digit.is_ascii_digit())
        || !volume_chars.next().is_none_or(name_character)
        || volume_chars.next().is_some()
    {
        return Err(
            "Enter a volume with one digit and an optional suffix, such as 1 or 3p.".into(),
        );
    }
    if purpose.is_empty() || !single_line(purpose) {
        return Err("Enter a purpose on one line.".into());
    }

    let options = crate::render::preview_options();
    let original = asciidoc_html5::load_with(source, &options);
    let previous = properties(&original);
    let previously_manual = previous
        .attributes
        .get("doctype")
        .is_some_and(|kind| kind == "manpage");
    let title = format!("{command}({volume})");
    let mut edited = apply(
        source,
        &title,
        &previous.author,
        &[("doctype", Some("manpage"))],
    )?;
    let updated = asciidoc_html5::load_with(&edited, &options);
    let line = manual_name_line(&updated, &edited)?;
    if let Some(line) = line {
        let (primary, old_purpose) = manual_name_parts(&edited[line.clone()]).ok_or(
            "The NAME section needs one line containing a command, a dash, and a purpose.",
        )?;
        let primary = line.start + primary.start..line.start + primary.end;
        let old_purpose = line.start + old_purpose.start..line.start + old_purpose.end;
        let source_command = plain_text(&edited[primary.clone()]);
        let old_command = manual_title(&original).map(|(command, _)| command);
        let rename_primary = source_command != command
            && (!previously_manual || old_command.as_deref() == Some(source_command.as_str()));
        if previously_manual
            && old_command.as_deref() != Some(command)
            && !rename_primary
            && source_command != command
        {
            return Err("The NAME section uses a different primary command. Its name could not be changed safely.".into());
        }
        if plain_text(&edited[old_purpose.clone()]) != purpose {
            edited.replace_range(old_purpose, &literal_title(purpose));
        }
        if rename_primary {
            edited.replace_range(primary, &literal_title(command));
        }
    } else {
        if previously_manual || updated.child_blocks().any(is_manual_name_heading) {
            return Err("The NAME section must be the first section of the manual page.".into());
        }
        let (range, name) = insert_entries(
            &updated,
            &edited,
            &[
                String::new(),
                "== NAME".into(),
                String::new(),
                format!("{} - {}", literal_title(command), literal_title(purpose)),
            ],
        )?;
        edited.replace_range(range, &name);
    }
    let fields = read_manual_page(&edited);
    if fields.command != command || fields.volume != volume || fields.purpose != purpose {
        return Err("The document did not recognize the requested manual page metadata.".into());
    }
    Ok(edited)
}

fn manual_title(document: &Document<'_>) -> Option<(String, String)> {
    let title = plain_text(document.header().title_source()?.data());
    let (command, volume) = title.trim().strip_suffix(')')?.rsplit_once('(')?;
    Some((command.trim().to_owned(), volume.trim().to_owned()))
}

fn is_manual_name_heading(block: &Block<'_>) -> bool {
    matches!(block, Block::Section(section)
        if section.level() == 1 && section.section_title_source().data().trim().eq_ignore_ascii_case("name"))
}

fn manual_name_line(document: &Document<'_>, source: &str) -> Result<Option<Range<usize>>, String> {
    let Some(block @ Block::Section(section)) = document.child_blocks().next() else {
        return Ok(None);
    };
    if !is_manual_name_heading(block) {
        return Ok(None);
    }
    let mut children = section.child_blocks();
    if let Some(Block::Simple(paragraph)) = children.next()
        && paragraph.style() == SimpleBlockStyle::Paragraph
        && children.next().is_none()
    {
        let content = paragraph.content().original();
        if single_line(content.data()) {
            return local_range(document, source, content).map(Some);
        }
    }
    Err("The NAME section needs one paragraph with the command and purpose on one line.".into())
}

fn manual_name_parts(line: &str) -> Option<(Range<usize>, Range<usize>)> {
    static DASH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[ \t]+-[ \t]+").expect("manual name separator"));
    let separator = DASH.find(line)?;
    let primary = line[..separator.start()].split(',').next()?;
    let command = primary.len() - primary.trim_start().len()..primary.trim_end().len();
    let purpose = separator.end()..line.trim_end().len();
    (!command.is_empty() && !purpose.is_empty()).then_some((command, purpose))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AuthorDetails {
    pub(crate) name: String,
    pub(crate) email: String,
}

pub(crate) fn read_authors(source: &str) -> Vec<AuthorDetails> {
    author_values(&asciidoc_html5::load_with(
        source,
        &crate::render::preview_options(),
    ))
}

fn author_values(document: &Document<'_>) -> Vec<AuthorDetails> {
    document
        .header()
        .authors()
        .iter()
        .map(|author| AuthorDetails {
            name: plain_text(author.name()),
            email: author.email().map_or_else(String::new, plain_text),
        })
        .collect()
}

pub(crate) fn apply_authors(source: &str, requested: &[AuthorDetails]) -> Result<String, String> {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    let before = author_values(&document);
    let change = requested
        .iter()
        .map(|author| AuthorDetails {
            name: author.name.trim().to_owned(),
            email: author.email.trim().to_owned(),
        })
        .filter(|author| !author.name.is_empty() || !author.email.is_empty())
        .collect::<Vec<_>>();
    if change == before {
        return Ok(source.to_owned());
    }
    for author in &change {
        if author.name.is_empty() {
            return Err("Enter a name for each author with an email or website.".into());
        }
        if !single_line(&author.name) || !single_line(&author.email) {
            return Err("Each author name and contact must fit on one line.".into());
        }
        if author.email.contains(['<', '>']) {
            return Err("Enter the email address or website on its own.".into());
        }
    }

    let header = document.header();
    let implicit = header.author_line();
    if change.is_empty() && implicit.is_some() && header.revision_line().is_some() {
        // A revision line is valid only after an author line. Move its three
        // fields into the header before returning an authorless document.
        let revision = revision_values(&document);
        let without_revision = apply_revision(source, &RevisionSettings::default())?;
        let updated =
            asciidoc_html5::load_with(&without_revision, &crate::render::preview_options());
        if updated.header().revision_line().is_some() {
            return Err(
                "The attached revision could not be moved into the document header.".into(),
            );
        }
        return apply_revision(&apply_authors(&without_revision, &[])?, &revision);
    }

    let uses_author_line = implicit.is_some() || change.len() > 1;
    let mut entries = Vec::new();
    let mut edits = Vec::new();
    for (field, role) in [("author", "name"), ("email", "contact")] {
        let mut matching = header
            .attributes()
            .filter(|entry| attribute_key(entry.name().data()) == field);
        let entry = matching.next();
        if matching.next().is_some() || (implicit.is_some() && entry.is_some()) {
            return Err(format!(
                "The header contains overlapping definitions for an author's {role}."
            ));
        }
        if locked_attribute(&document, field) {
            return Err(format!(
                "The active preview processor controls the author's {role}."
            ));
        }
        if let Some(entry) = entry {
            writable_entry(&document, source, entry)?;
        }
        let value = change.first().and_then(|author| {
            let value = if field == "author" {
                &author.name
            } else {
                &author.email
            };
            (!uses_author_line && !value.is_empty()).then_some(value.as_str())
        });
        if value.is_some_and(continues_attribute) {
            return Err(format!(
                "The author's {role} ends with a continuation marker."
            ));
        }
        edit_attribute(&document, source, field, value, &mut edits, &mut entries)?;
    }
    if uses_author_line
        && header.attributes().any(|entry| {
            let name = attribute_key(entry.name().data());
            name == "authors"
                || matches!(
                    name.split_once('_').map(|(key, _)| key),
                    Some("author" | "email")
                )
        })
    {
        return Err("The header contains separate declarations for the author list.".into());
    }

    if uses_author_line {
        let old_line = implicit.map(|line| line.span());
        let replacement = author_line_text(old_line.map(|span| span.data()), &before, &change)?;
        if let Some(span) = old_line {
            let range = local_range(&document, source, span)?;
            edits.push((
                if replacement.is_empty() {
                    full_line(source, range)
                } else {
                    range
                },
                replacement,
            ));
        } else {
            let title = header
                .title_source()
                .ok_or("Enter a document title to publish more than one author.")?;
            let after_title = full_line(source, local_range(&document, source, title)?).end;
            let mut insertion = String::new();
            let eol = if source[..after_title].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            if !source[..after_title].ends_with('\n') {
                insertion.push_str(eol);
            }
            insertion.push_str(&replacement);
            insertion.push_str(eol);
            edits.push((after_title..after_title, insertion));
        }
    }
    if !entries.is_empty() {
        edits.push(insert_entries(&document, source, &entries)?);
    }

    let mut result = source.to_owned();
    edits.sort_by_key(|(range, _)| (std::cmp::Reverse(range.start), std::cmp::Reverse(range.end)));
    let mut end = source.len();
    for (range, value) in edits {
        if range.end > end {
            return Err(unmapped());
        }
        end = range.start;
        result.replace_range(range, &value);
    }
    let updated = asciidoc_html5::load_with(&result, &crate::render::preview_options());
    if author_values(&updated) != change || revision_values(&updated) != revision_values(&document)
    {
        return Err("The document header did not recognize the requested names and contacts. Check each author and email or website.".into());
    }
    Ok(result)
}

fn author_line_text(
    previous: Option<&str>,
    before: &[AuthorDetails],
    desired: &[AuthorDetails],
) -> Result<String, String> {
    // Match the source author delimiter, including the numeric entity
    // exception used by the parser for existing imported author lines.
    static AUTHOR_DELIMITERS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"&#(?:[0-9]+|[xX][0-9a-fA-F]+);|;(?: |$)").expect("valid author separator")
    });
    let mut authored = Vec::new();
    if let Some(previous) = previous {
        let mut start = 0;
        for separator in AUTHOR_DELIMITERS
            .find_iter(previous)
            .filter(|m| m.as_str().starts_with(';'))
        {
            authored.push(previous[start..separator.start()].trim());
            start = separator.end();
        }
        authored.push(previous[start..].trim());
        authored.retain(|part| !part.is_empty());
        if authored.len() != before.len() {
            return Err(
                "The imported author list could not be separated into distinct names.".into(),
            );
        }
    }
    let imported: Vec<_> = before.iter().zip(authored).collect();
    let mut retained = imported.iter().copied().map(Some).collect::<Vec<_>>();
    let mut parts = Vec::new();
    for author in desired {
        if let Some(existing) = retained
            .iter_mut()
            .find(|row| row.is_some_and(|(details, _)| details == author))
        {
            let (_, original) = existing.take().expect("matched an unchanged author");
            parts.push(original.to_owned());
            continue;
        }
        let mut saved_names = imported
            .iter()
            .filter(|(details, _)| details.name == author.name)
            .filter_map(|(details, raw)| {
                if details.email.is_empty() {
                    Some(*raw)
                } else {
                    raw.rsplit_once(" <").map(|(name, _)| name)
                }
            });
        let encoded = saved_names
            .next()
            .filter(|first| saved_names.all(|other| other == *first))
            .map_or_else(|| encode_author_name(&author.name), str::to_owned);
        parts.push(if author.email.is_empty() {
            encoded
        } else {
            format!(
                "{encoded} <{}>",
                author.email.replace("; ", "&#59;{empty} ")
            )
        });
    }
    Ok(parts.join("; "))
}

fn encode_author_name(name: &str) -> String {
    let name = name.replace(';', "&#59;{empty}");
    let mut words = name.split_whitespace();
    let mut components = (&mut words).take(2).map(str::to_owned).collect::<Vec<_>>();
    let last = words.collect::<Vec<_>>().join("_");
    if !last.is_empty() {
        components.push(last);
    }
    components.join(" ")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TitleParts {
    pub(crate) main: String,
    pub(crate) subtitle: String,
}

pub(crate) fn read_title_parts(source: &str) -> TitleParts {
    title_parts(&asciidoc_html5::load_with(
        source,
        &crate::render::preview_options(),
    ))
}

/// Writes the title line only. Reusing the unchanged authored segment keeps
/// its inline markup and attribute references intact.
pub(crate) fn apply_title_parts(source: &str, requested: &TitleParts) -> Result<String, String> {
    if !single_line(&requested.main) || !single_line(&requested.subtitle) {
        return Err("The title and subtitle must each fit on one line.".into());
    }
    let desired = TitleParts {
        main: requested.main.trim().into(),
        subtitle: requested.subtitle.trim().into(),
    };
    let options = crate::render::preview_options();
    let before = asciidoc_html5::load_with(source, &options);
    let current = title_parts(&before);
    if desired == current {
        return Ok(source.into());
    }
    if desired.main.is_empty() {
        if !desired.subtitle.is_empty() {
            return Err("Enter a title before adding a subtitle.".into());
        }
        return apply(source, "", &properties(&before).author, &[]);
    }

    let header = before.header();
    if header.attributes().any(|entry| {
        matches!(
            entry.name().data().to_ascii_lowercase().as_str(),
            "doctitle" | "title"
        )
    }) {
        return Err("This document uses an explicit title attribute.".into());
    }
    let separator = title_separator(&before);
    let check = |candidate: String| {
        let updated = asciidoc_html5::load_with(&candidate, &options);
        let updated_header = updated.header();
        let same_main = desired.main != current.main
            || same_title_markup(header.main_title(), updated_header.main_title());
        let same_subtitle = desired.subtitle != current.subtitle
            || same_title_markup(header.subtitle(), updated_header.subtitle());
        let same_metadata = header.author_line().map(|line| line.span().data())
            == updated_header.author_line().map(|line| line.span().data())
            && header.revision_line().map(|line| line.span().data())
                == updated_header
                    .revision_line()
                    .map(|line| line.span().data())
            && header.id() == updated_header.id()
            && header.roles() == updated_header.roles();
        (title_parts(&updated) == desired && same_main && same_subtitle && same_metadata)
            .then_some(candidate)
    };

    let new_main = protect_title_separators(&literal_title(&desired.main), &separator);
    let new_subtitle = protect_title_separators(&literal_title(&desired.subtitle), &separator);
    if let Some(span) = header.title_source() {
        let range = local_range(&before, source, span)?;
        let raw = &source[range.clone()];
        let (old_main, old_subtitle) = if header.subtitle().is_some() {
            let (main, subtitle) = raw.rsplit_once(&separator)
                .ok_or("The existing title separator is generated by a substitution and cannot be changed here.")?;
            (main, Some(subtitle))
        } else {
            (raw, None)
        };
        let main = if desired.main == current.main {
            old_main
        } else {
            &new_main
        };
        let subtitle = if desired.subtitle == current.subtitle {
            old_subtitle.unwrap_or_default()
        } else {
            &new_subtitle
        };
        let build = |main: &str, subtitle: &str| {
            let mut candidate = source.to_owned();
            let title = join_title(main, subtitle, &separator);
            candidate.replace_range(range.clone(), &title);
            candidate
        };
        if let Some(edited) = check(build(main, subtitle)) {
            return Ok(edited);
        }
        // A formatting span can enclose both title parts, with its opening
        // and closing markers on opposite sides of the separator.
        if let Some((opening, closing)) = shared_title_marks(old_main, old_subtitle) {
            let mut styled_main = if desired.main == current.main {
                main.to_owned()
            } else {
                format!("{opening}{main}")
            };
            let styled_subtitle = if subtitle.is_empty() {
                styled_main.push_str(&closing);
                styled_main = protect_title_separators(&styled_main, &separator);
                String::new()
            } else if desired.subtitle == current.subtitle {
                subtitle.to_owned()
            } else {
                format!("{subtitle}{closing}")
            };
            if let Some(edited) = check(build(&styled_main, &styled_subtitle)) {
                return Ok(edited);
            }
        }
        // Removing the final subtitle can expose an earlier separator inside
        // the main title. Escape only those now-visible separator characters.
        if subtitle.is_empty()
            && main.contains(&separator)
            && let Some(edited) =
                check(build(&protect_title_separators(main, &separator), subtitle))
        {
            return Ok(edited);
        }
    } else {
        let line = format!("= {}", join_title(&new_main, &new_subtitle, &separator));
        let (range, insertion) = insert_entries(&before, source, std::slice::from_ref(&line))?;
        let mut candidate = source.to_owned();
        candidate.replace_range(range, &insertion);
        if let Some(edited) = check(candidate) {
            return Ok(edited);
        }
        // An existing header can begin with attributes and have no title.
        // The title belongs above those declarations.
        if !header.span().data().is_empty() {
            let span = local_range(&before, source, header.span())?;
            let start = full_line(source, span).start;
            let eol = if source[start..]
                .split_once('\n')
                .is_some_and(|(line, _)| line.ends_with('\r'))
            {
                "\r\n"
            } else {
                "\n"
            };
            let mut candidate = source.to_owned();
            candidate.insert_str(start, &format!("{line}{eol}"));
            if let Some(edited) = check(candidate) {
                return Ok(edited);
            }
        }
    }
    Err("The document header did not recognize both title parts without changing existing title formatting.".into())
}

fn title_parts(document: &Document<'_>) -> TitleParts {
    let header = document.header();
    let visible = |part: Option<&str>| {
        static TAGS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"<[^<>]+>").expect("rendered title tags"));
        plain_text(&TAGS.replace_all(part.unwrap_or_default(), ""))
            .trim()
            .to_owned()
    };
    TitleParts {
        main: visible(header.main_title()),
        subtitle: visible(header.subtitle()),
    }
}

fn same_title_markup(before: Option<&str>, after: Option<&str>) -> bool {
    static CLOSING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:</[a-z][a-z0-9-]*>)+$").expect("closing title tags"));
    let markup = |value: &str| plain_text(&CLOSING.replace(value, ""));
    before.map(markup) == after.map(markup)
}

fn shared_title_marks<'a>(main: &'a str, subtitle: Option<&str>) -> Option<(&'a str, String)> {
    let opening = main.trim_start();
    let marks = opening.trim_start_matches(['*', '_', '`', '#', '^', '~']);
    let opening = &opening[..opening.len() - marks.len()];
    if opening.is_empty() {
        return None;
    }
    let closing: String = opening.chars().rev().collect();
    subtitle?.ends_with(&closing).then_some((opening, closing))
}

fn title_separator(document: &Document<'_>) -> String {
    let header = document.header();
    if let (Some(full), Some(main), Some(subtitle)) =
        (header.title(), header.main_title(), header.subtitle())
        && let Some(separator) = full
            .strip_prefix(main)
            .and_then(|tail| tail.strip_suffix(subtitle))
    {
        return separator.into();
    }
    match document.attribute_value("title-separator") {
        InterpretedValue::Value(value) if !value.is_empty() => format!("{value} "),
        _ => ": ".into(),
    }
}

fn protect_title_separators(value: &str, separator: &str) -> String {
    let first = separator
        .chars()
        .next()
        .expect("title separator ends with a space");
    let replacement = format!("&#{};{}", u32::from(first), &separator[first.len_utf8()..]);
    value.replace(separator, &replacement)
}

fn join_title(main: &str, subtitle: &str, separator: &str) -> String {
    if subtitle.is_empty() {
        main.into()
    } else {
        format!("{main}{separator}{subtitle}")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RevisionSettings {
    pub number: String,
    pub date: String,
    pub remark: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum RevisionLabel {
    #[default]
    Default,
    Hidden,
    Custom(String),
}

impl RevisionLabel {
    pub(crate) fn choice(&self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Hidden => "hidden",
            Self::Custom(_) => "custom",
        }
    }
}

pub(crate) fn read_revision_label(source: &str) -> RevisionLabel {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    document
        .header()
        .attributes()
        .filter(|entry| entry.name().data().eq_ignore_ascii_case("version-label"))
        .last()
        .map_or(RevisionLabel::Default, |entry| match entry.value() {
            InterpretedValue::Value(value) => RevisionLabel::Custom(plain_text(value)),
            InterpretedValue::Set | InterpretedValue::Unset => RevisionLabel::Hidden,
        })
}

pub(crate) fn apply_revision_label(
    source: &str,
    requested: &RevisionLabel,
) -> Result<String, String> {
    if read_revision_label(source) == *requested {
        return Ok(source.to_owned());
    }
    let declaration = match requested {
        RevisionLabel::Default => AttributeChange::Clear,
        RevisionLabel::Hidden => AttributeChange::Unset,
        RevisionLabel::Custom(text) if !text.trim().is_empty() && single_line(text) => {
            let text = text.trim();
            let encoded = text.replace('{', "\\{");
            let desired = RevisionLabel::Custom(text.into());
            let candidate =
                change_attribute(source, "version-label", AttributeChange::Set(&encoded))?;
            return (read_revision_label(&candidate) == desired)
                .then_some(candidate)
                .ok_or_else(|| {
                    "AsciiDoc could not preserve this text as a revision label.".into()
                });
        }
        RevisionLabel::Custom(_) => return Err("Enter a custom revision label on one line.".into()),
    };
    change_attribute(source, "version-label", declaration)
}

#[derive(Clone, Copy)]
enum RevisionField {
    Number,
    Date,
    Remark,
}

impl RevisionField {
    const ALL: [Self; 3] = [Self::Number, Self::Date, Self::Remark];

    fn key(self) -> &'static str {
        match self {
            Self::Number => "revnumber",
            Self::Date => "revdate",
            Self::Remark => "revremark",
        }
    }

    fn value(self, revision: &RevisionSettings) -> &str {
        match self {
            Self::Number => &revision.number,
            Self::Date => &revision.date,
            Self::Remark => &revision.remark,
        }
    }

    fn set(self, revision: &mut RevisionSettings, value: String) {
        *match self {
            Self::Number => &mut revision.number,
            Self::Date => &mut revision.date,
            Self::Remark => &mut revision.remark,
        } = value;
    }

    fn legacy_value(self, line: &RevisionLine<'_>) -> Option<String> {
        match self {
            Self::Number => line.revnumber(),
            Self::Date => (!line.revdate().is_empty()).then(|| line.revdate()),
            Self::Remark => line.revremark(),
        }
        .map(plain_text)
    }
}

pub(crate) fn read_revision(source: &str) -> RevisionSettings {
    revision_values(&asciidoc_html5::load_with(
        source,
        &crate::render::preview_options(),
    ))
}

pub(crate) fn apply_revision(source: &str, requested: &RevisionSettings) -> Result<String, String> {
    let options = crate::render::preview_options();
    let original = asciidoc_html5::load_with(source, &options);
    let mut desired = RevisionSettings::default();
    let current = revision_values(&original);
    for field in RevisionField::ALL {
        let value = field.value(requested).trim();
        if value != field.value(&current) && !single_line(field.value(requested)) {
            return Err("Each revision field needs to fit on one line.".into());
        }
        field.set(&mut desired, value.to_owned());
    }
    if desired == current {
        return Ok(source.to_owned());
    }

    if desired == RevisionSettings::default()
        && let Some(line) = original.header().revision_line()
        && !original
            .header()
            .attributes()
            .any(|entry| is_revision_attribute(entry.name().data()))
        && !RevisionField::ALL
            .into_iter()
            .any(|field| locked_attribute(&original, field.key()))
    {
        let located = local_range(&original, source, line.span())?;
        let mut candidate = source.to_owned();
        candidate.replace_range(full_line(source, located), "");
        let updated = asciidoc_html5::load_with(&candidate, &options);
        if updated.header().revision_line().is_none()
            && revision_matches(&original, &updated, &desired)
        {
            return Ok(candidate);
        }
    }

    let mut result = source.to_owned();
    for field in RevisionField::ALL {
        let document = asciidoc_html5::load_with(&result, &options);
        let values = revision_values(&document);
        let value = field.value(&desired);
        if field.value(&values) == value {
            continue;
        }
        if locked_attribute(&document, field.key()) {
            return Err("The active preview processor controls this revision field.".into());
        }
        let mut entries = revision_entries(&document, field);
        let entry = entries.next();
        if entries.next().is_some() {
            return Err("The header has more than one declaration for this revision field.".into());
        }
        let legacy = document
            .header()
            .revision_line()
            .filter(|line| field.legacy_value(line).is_some());
        let mut expected = values;
        field.set(&mut expected, value.to_owned());

        if let Some(line) = legacy.filter(|line| legacy_wins(line, entry)) {
            let range = local_range(&document, &result, line.span())?;
            if let Some((range, replacement)) =
                revise_legacy_field(&result, range, line, field, value)
            {
                let mut candidate = result.clone();
                candidate.replace_range(range, &replacement);
                let updated = asciidoc_html5::load_with(&candidate, &options);
                if updated.header().revision_line().is_some()
                    && revision_matches(&document, &updated, &expected)
                {
                    result = candidate;
                    continue;
                }
            }
            if entry.is_some() {
                return Err("This field has both a revision line value and an earlier attribute declaration.".into());
            }
        }

        // Attribute entries can express values independently of the syntax
        // and position of an existing revision line.
        let (range, replacement) =
            revision_attribute_edit(&document, &result, field, entry, legacy, value)?;
        let mut candidate = result.clone();
        candidate.replace_range(range, &replacement);
        let updated = asciidoc_html5::load_with(&candidate, &options);
        if !revision_matches(&document, &updated, &expected) {
            return Err(
                "The document header did not recognize the requested revision value.".into(),
            );
        }
        result = candidate;
    }
    Ok(result)
}

fn revision_entries<'a>(
    document: &'a Document<'_>,
    field: RevisionField,
) -> impl Iterator<Item = &'a Attribute<'a>> {
    document
        .header()
        .attributes()
        .filter(move |entry| entry.name().data().eq_ignore_ascii_case(field.key()))
}

fn is_revision_attribute(name: &str) -> bool {
    RevisionField::ALL
        .into_iter()
        .any(|field| name.eq_ignore_ascii_case(field.key()))
}

fn legacy_wins(line: &RevisionLine<'_>, entry: Option<&Attribute<'_>>) -> bool {
    entry.is_none_or(|entry| entry.span().byte_offset() < line.span().byte_offset())
}

fn revision_values(document: &Document<'_>) -> RevisionSettings {
    let mut revision = RevisionSettings::default();
    for field in RevisionField::ALL {
        let entry = revision_entries(document, field).last();
        let legacy = document
            .header()
            .revision_line()
            .filter(|line| legacy_wins(line, entry));
        let value = legacy
            .and_then(|line| field.legacy_value(line))
            .or_else(|| match entry?.value() {
                InterpretedValue::Value(value) => Some(plain_text(value)),
                InterpretedValue::Set | InterpretedValue::Unset => None,
            })
            .unwrap_or_default();
        field.set(&mut revision, value);
    }
    revision
}

fn revision_matches(
    original: &Document<'_>,
    updated: &Document<'_>,
    expected: &RevisionSettings,
) -> bool {
    fn unrelated<'a>(document: &'a Document<'_>) -> impl Iterator<Item = &'a str> {
        document
            .header()
            .attributes()
            .filter(|entry| !is_revision_attribute(entry.name().data()))
            .map(|entry| entry.span().data())
    }
    let before = original.header();
    let after = updated.header();
    before.title_source().map(|title| title.data())
        == after.title_source().map(|title| title.data())
        && before.author_line().map(|author| author.span().data())
            == after.author_line().map(|author| author.span().data())
        && unrelated(original).eq(unrelated(updated))
        && revision_values(updated) == *expected
}

fn revise_legacy_field(
    source: &str,
    range: Range<usize>,
    parsed: &RevisionLine<'_>,
    field: RevisionField,
    value: &str,
) -> Option<Edit> {
    let line = &source[range.clone()];
    let colon = line.find(':');
    let head = colon.unwrap_or(line.len());
    let comma = line[..head].find(',');
    let field_range = match field {
        RevisionField::Number if !value.is_empty() => {
            let head = comma.unwrap_or(head);
            let first = line[..head].find(|ch: char| ch.is_ascii_digit() || ch == '{')?;
            first..head
        }
        RevisionField::Number => return None,
        RevisionField::Date if value.is_empty() => {
            return Some((range.start + comma?..range.start + head, String::new()));
        }
        RevisionField::Date => {
            let start = match comma {
                Some(comma) => comma + 1,
                None if parsed.revnumber().is_none() => 0,
                None => return None,
            };
            start..head
        }
        RevisionField::Remark if value.is_empty() => {
            return Some((range.start + colon?..range.end, String::new()));
        }
        RevisionField::Remark => colon? + 1..line.len(),
    };
    let authored = &line[field_range.clone()];
    let leading = authored.len() - authored.trim_start().len();
    let postfix = authored.trim().len();
    let start = range.start + field_range.start + leading;
    Some((start..start + postfix, value.to_owned()))
}

fn revision_attribute_edit(
    document: &Document<'_>,
    source: &str,
    field: RevisionField,
    entry: Option<&Attribute<'_>>,
    legacy: Option<&RevisionLine<'_>>,
    value: &str,
) -> Result<Edit, String> {
    let encoded = if value.contains('{')
        || value.contains("pass:")
        || value.contains("+++")
        || continues_attribute(value)
    {
        // Attribute values apply header substitutions and recognize a
        // trailing continuation marker. Hold the writer's literal text in a
        // passthrough with HTML-sensitive characters encoded.
        format!("pass:[{}]", literal_title(value))
    } else {
        value.to_owned()
    };
    let legacy_fallback = legacy
        .and_then(|line| field.legacy_value(line))
        .is_some_and(|value| !value.is_empty());
    let name = entry.map_or(field.key(), |entry| entry.name().data());
    let declaration = if value.is_empty() {
        format!(":!{name}:")
    } else {
        attribute_entry(name, &encoded)
    };
    let Some(entry) = entry else {
        return insert_entries(document, source, &[declaration]);
    };
    let owned = writable_entry(document, source, entry)?;
    if value.is_empty() {
        return if legacy_fallback {
            Ok((owned, declaration))
        } else {
            Ok((full_line(source, owned), String::new()))
        };
    }
    match (entry.value(), entry.raw_value()) {
        (InterpretedValue::Unset, _) => Ok((owned, declaration)),
        (_, Some(raw)) => Ok((local_range(document, source, raw)?, encoded)),
        (_, None) => Ok((owned.end..owned.end, format!(" {encoded}"))),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HeaderAttribute {
    pub name: String,
    /// An unset entry has no value. An enabled flag has an empty value.
    pub value: Option<String>,
    pub editable: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum AttributeChange<'a> {
    Set(&'a str),
    Unset,
    Clear,
}

/// Lists authored declarations in source order. The value comes from the
/// source rather than its expansion so a reference survives reopening a form.
pub(crate) fn list_attributes(source: &str) -> Vec<HeaderAttribute> {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    list_attributes_in(&document, source)
}

pub(crate) fn list_attributes_in(document: &Document<'_>, source: &str) -> Vec<HeaderAttribute> {
    summarize_attributes(document, source, document.header().attributes().collect())
}

fn summarize_attributes(
    document: &Document<'_>,
    source: &str,
    entries: Vec<&Attribute<'_>>,
) -> Vec<HeaderAttribute> {
    let mut counts = BTreeMap::new();
    for entry in &entries {
        *counts
            .entry(attribute_key(entry.name().data()))
            .or_insert(0) += 1;
    }

    entries
        .into_iter()
        .map(|entry| {
            let name = entry.name().data();
            let key = attribute_key(name);
            HeaderAttribute {
                name: name.to_string(),
                value: authored_value(entry).map(str::to_string),
                editable: counts[&key] == 1
                    && attribute_available(document, &key).is_ok()
                    && writable_entry(document, source, entry).is_ok(),
            }
        })
        .collect()
}

/// Changes only the selected declaration in the document header.
pub(crate) fn change_attribute(
    source: &str,
    name: &str,
    change: AttributeChange<'_>,
) -> Result<String, String> {
    let (name, change) = checked_attribute_change(name, change)?;
    let key = attribute_key(name);
    let options = crate::render::preview_options();
    let document = asciidoc_html5::load_with(source, &options);
    attribute_available(&document, &key)?;
    let mut matching = document
        .header()
        .attributes()
        .filter(|entry| attribute_key(entry.name().data()) == key);
    let entry = matching.next();
    if matching.next().is_some() {
        return Err("The header has more than one declaration for this attribute.".into());
    }

    let (range, replacement) = match entry {
        Some(entry) => {
            let Some(edit) = change_existing_attribute(&document, source, entry, change)? else {
                return Ok(source.to_owned());
            };
            edit
        }
        None => {
            let declaration = match change {
                AttributeChange::Clear => return Ok(source.to_owned()),
                AttributeChange::Set(value) => attribute_entry(name, value),
                AttributeChange::Unset => format!(":!{name}:"),
            };
            insert_entries(&document, source, &[declaration])?
        }
    };

    let mut candidate = source.to_owned();
    candidate.replace_range(range, &replacement);
    let updated = asciidoc_html5::load_with(&candidate, &options);
    attribute_available(&updated, &key)?;
    let mut found = updated
        .header()
        .attributes()
        .filter(|entry| attribute_key(entry.name().data()) == key);
    if found.next().map(authored_value) != selected_attribute_value(change)
        || found.next().is_some()
    {
        return Err("The document header did not recognize the requested attribute change.".into());
    }
    Ok(candidate)
}

fn checked_attribute_change<'n, 'v>(
    name: &'n str,
    change: AttributeChange<'v>,
) -> Result<(&'n str, AttributeChange<'v>), String> {
    let name = name.trim();
    if !valid_attribute_name(name) {
        return Err("Start the name with a letter, digit, or underscore. Use letters, digits, underscores, and hyphens.".into());
    }
    let change = match change {
        AttributeChange::Set(value) if !single_line(value) || continues_attribute(value) => {
            return Err("Enter a value that fits on one line.".into());
        }
        AttributeChange::Set(value) => AttributeChange::Set(value.trim()),
        change => change,
    };
    Ok((name, change))
}

fn selected_attribute_value(change: AttributeChange<'_>) -> Option<Option<&str>> {
    match change {
        AttributeChange::Clear => None,
        AttributeChange::Unset => Some(None),
        AttributeChange::Set(value) => Some(Some(value)),
    }
}

fn change_existing_attribute(
    document: &Document<'_>,
    source: &str,
    entry: &Attribute<'_>,
    change: AttributeChange<'_>,
) -> Result<Option<(Range<usize>, String)>, String> {
    let whole = writable_entry(document, source, entry)?;
    let spelling = entry.name().data();
    let existing = authored_value(entry);
    let edit = match change {
        AttributeChange::Clear => (full_line(source, whole), String::new()),
        _ if Some(existing) == selected_attribute_value(change) => return Ok(None),
        AttributeChange::Unset => (whole, format!(":!{spelling}:")),
        AttributeChange::Set(value) if existing.is_none() => {
            (whole, attribute_entry(spelling, value))
        }
        AttributeChange::Set(value) => match entry.raw_value() {
            Some(raw) => (local_range(document, source, raw)?, value.to_string()),
            None => (whole.end..whole.end, format!(" {value}")),
        },
    };
    Ok(Some(edit))
}

const UNMAPPED_PARAGRAPH: &str = "Choose an ordinary paragraph in the current document.";

struct ParagraphAttributeSite<'a> {
    start: usize,
    line: usize,
    entries: Vec<&'a Attribute<'a>>,
}

fn guarded_attribute_gap(
    document: &Document<'_>,
    source: &str,
    entry: Span<'_>,
    following: Span<'_>,
) -> bool {
    let root = document.span();
    let Some(end) = following.byte_offset().checked_sub(root.byte_offset()) else {
        return false;
    };
    let Some(start) = (entry.byte_offset() + entry.data().len()).checked_sub(root.byte_offset())
    else {
        return false;
    };
    // The active statement must touch the paragraph in the preprocessed
    // document. The physical gap can contain that statement's closing
    // directive and any branches skipped in the current preview variant.
    root.data().get(start..end).is_some_and(|gap| gap.trim().is_empty())
        && crate::conditional_edit::guard_closes_between(
            source,
            document.origin_of(entry).line,
            document.origin_of(following).line,
        )
}

fn paragraph_attribute_site<'a>(
    document: &'a Document<'_>,
    source: &str,
    line: usize,
) -> Option<ParagraphAttributeSite<'a>> {
    fn find<'a>(
        document: &'a Document<'_>,
        siblings: impl Iterator<Item = &'a Block<'a>>,
        source: &str,
        line: usize,
    ) -> Option<ParagraphAttributeSite<'a>> {
        let mut preceding = Vec::new();
        for block in siblings {
            match block {
                Block::DocumentAttribute(entry) => {
                    preceding.push(entry);
                    continue;
                }
                Block::Preamble(_) | Block::Section(_) => {
                    if let Some(site) = find(document, block.child_blocks(), source, line) {
                        return Some(site);
                    }
                }
                Block::Simple(paragraph) if paragraph.style() == SimpleBlockStyle::Paragraph => {
                    let body = document.origin_of(paragraph.content().original());
                    if body.file.is_none()
                        && body.line == line
                        && let Ok(span) = local_range(document, source, block.span())
                    {
                        let start = full_line(source, span).start;
                        let mut adjacent = start;
                        let mut following = block.span();
                        let mut entries = Vec::new();
                        for entry in preceding.into_iter().rev() {
                            let Some(range) = local_range(document, source, entry.span())
                                .ok()
                                .map(|range| full_line(source, range))
                            else {
                                break;
                            };
                            if range.end != adjacent
                                && !guarded_attribute_gap(document, source, entry.span(), following)
                            {
                                break;
                            }
                            entries.push(entry);
                            adjacent = range.start;
                            following = entry.span();
                        }
                        entries.reverse();
                        return Some(ParagraphAttributeSite {
                            start,
                            line,
                            entries,
                        });
                    }
                }
                _ => {}
            }
            preceding.clear();
        }
        None
    }
    find(document, document.child_blocks(), source, line)
}

pub(crate) fn list_paragraph_attributes(
    source: &str,
    line: usize,
    options: &Options,
) -> Option<Vec<HeaderAttribute>> {
    let document = asciidoc_html5::load_with(source, options);
    let site = paragraph_attribute_site(&document, source, line)?;
    Some(summarize_attributes(&document, source, site.entries))
}

pub(crate) fn change_paragraph_attribute(
    source: &str,
    line: usize,
    name: &str,
    change: AttributeChange<'_>,
    options: &Options,
) -> Result<(String, usize), String> {
    let (name, change) = checked_attribute_change(name, change)?;
    let key = attribute_key(name);
    let before = asciidoc_html5::load_with(source, options);
    attribute_available(&before, &key)?;
    let site = paragraph_attribute_site(&before, source, line).ok_or(UNMAPPED_PARAGRAPH)?;
    let mut matching = site
        .entries
        .into_iter()
        .filter(|entry| attribute_key(entry.name().data()) == key);
    let entry = matching.next();
    if matching.next().is_some() {
        return Err("More than one declaration for this attribute precedes the paragraph.".into());
    }
    let original_line = entry.map(|entry| before.origin_of(entry.span()).line);
    let (range, replacement) = match entry {
        Some(entry) => {
            let Some(edit) = change_existing_attribute(&before, source, entry, change)? else {
                return Ok((source.to_owned(), line));
            };
            edit
        }
        None => {
            let declaration = match change {
                AttributeChange::Clear => return Ok((source.to_owned(), line)),
                AttributeChange::Set(value) => attribute_entry(name, value),
                AttributeChange::Unset => format!(":!{name}:"),
            };
            let eol = if source[site.start..]
                .split_inclusive('\n')
                .next()
                .is_some_and(|text| text.ends_with("\r\n"))
                || !source[site.start..].contains('\n') && source[..site.start].ends_with("\r\n")
            {
                "\r\n"
            } else {
                "\n"
            };
            (site.start..site.start, format!("{declaration}{eol}"))
        }
    };
    let new_lines = replacement.bytes().filter(|&byte| byte == b'\n').count();
    let old_lines = source[range.clone()]
        .bytes()
        .filter(|&byte| byte == b'\n')
        .count();
    let next_line = site.line + new_lines - old_lines;
    let mut candidate = source.to_owned();
    candidate.replace_range(range, &replacement);
    let after = asciidoc_html5::load_with(&candidate, options);
    attribute_available(&after, &key)?;
    let updated =
        paragraph_attribute_site(&after, &candidate, next_line).ok_or(UNMAPPED_PARAGRAPH)?;
    let mut matching = updated
        .entries
        .into_iter()
        .filter(|entry| attribute_key(entry.name().data()) == key);
    let changed = matching.next();
    if changed.map(authored_value) != selected_attribute_value(change)
        || changed
            .zip(original_line)
            .is_some_and(|(entry, line)| after.origin_of(entry.span()).line != line)
        || matching.next().is_some()
    {
        return Err("The paragraph did not recognize the requested attribute change.".into());
    }
    let original_html = asciidoc_html5::convert_document_with(&before, options);
    let edited_html = asciidoc_html5::convert_document_with(&after, options);
    if let Some(id) =
        crate::section_edit::broken_target(&before, &after, &original_html, &edited_html)
    {
        return Err(format!(
            "This setting would leave a link to “{id}” without a destination."
        ));
    }
    Ok((candidate, next_line))
}

#[cfg(test)]
pub(crate) fn create(
    title: &str,
    author: &str,
    attributes: &[(&str, Option<&str>)],
) -> Result<String, String> {
    apply("", title, author, attributes)
}

pub(crate) fn apply(
    source: &str,
    title: &str,
    author: &str,
    attributes: &[(&str, Option<&str>)],
) -> Result<String, String> {
    if !single_line(title) || !single_line(author) || continues_attribute(author) {
        return Err("The title and author must each fit on one line.".to_string());
    }
    let mut changes = BTreeMap::new();
    for (name, value) in attributes {
        let name = name.to_ascii_lowercase();
        if !TEMPLATE_ATTRIBUTES.contains(&name.as_str())
            || value.is_some_and(|value| !single_line(value) || continues_attribute(value))
            || changes.insert(name, *value).is_some()
        {
            return Err("The template contains an invalid document setting.".to_string());
        }
    }

    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    let current = properties(&document);
    let title = title.trim();
    let author = author.trim();
    let mut edits = Vec::new();
    let mut entries = Vec::new();

    if title != current.title {
        edit_title(&document, source, title, author, &mut edits, &mut entries)?;
    }
    if author != current.author {
        edit_author(&document, source, author, &mut edits, &mut entries)?;
    }
    for (name, value) in changes {
        edit_attribute(&document, source, &name, value, &mut edits, &mut entries)?;
    }
    if !entries.is_empty() {
        edits.push(insert_entries(&document, source, &entries)?);
    }

    let mut result = source.to_string();
    edits.sort_by_key(|(range, _)| (std::cmp::Reverse(range.start), std::cmp::Reverse(range.end)));
    let mut end = source.len();
    for (range, value) in edits {
        if range.end > end {
            return Err(unmapped());
        }
        end = range.start;
        result.replace_range(range, &value);
    }

    if title != current.title || author != current.author {
        let updated = read(&result);
        if updated.title != title || updated.author != author {
            return Err(
                "The document header did not recognize the new title or author.".to_string(),
            );
        }
    }
    Ok(result)
}

fn properties(document: &Document<'_>) -> DocumentSettings {
    let header = document.header();
    let author = header
        .author_line()
        .map(|line| line.span().data().to_string())
        .or_else(|| owned_attribute(document, "author"))
        .unwrap_or_else(|| {
            header
                .authors()
                .iter()
                .map(|author| author.name())
                .collect::<Vec<_>>()
                .join("; ")
        });
    let heading_label_hidden = |name| {
        header
            .attributes()
            .filter(|entry| entry.name().data().eq_ignore_ascii_case(name))
            .last()
            .is_some_and(|entry| match entry.value() {
                InterpretedValue::Set | InterpretedValue::Unset => true,
                InterpretedValue::Value(value) => value.is_empty(),
            })
    };
    DocumentSettings {
        title: plain_text(&document.doctitle_sanitized().unwrap_or_default()),
        author: author.trim().to_string(),
        hide_part_label: heading_label_hidden("part-signifier"),
        hide_chapter_label: heading_label_hidden("chapter-signifier"),
        attributes: TEMPLATE_ATTRIBUTES
            .iter()
            .filter_map(|name| {
                owned_attribute(document, name).map(|value| (name.to_string(), value))
            })
            .collect(),
    }
}

fn owned_attribute(document: &Document<'_>, name: &str) -> Option<String> {
    let attribute = document
        .header()
        .attributes()
        .filter(|entry| entry.name().data().eq_ignore_ascii_case(name))
        .last()?;
    match attribute.value() {
        InterpretedValue::Unset => None,
        InterpretedValue::Set => Some(String::new()),
        InterpretedValue::Value(value) => Some(plain_text(value)),
    }
}

fn valid_attribute_name(name: &str) -> bool {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\w[\w-]*$").expect("valid attribute name expression"));
    NAME.is_match(name)
}

fn attribute_key(name: &str) -> String {
    // Match the parser's canonical names, including historical aliases. An
    // imported declaration can have characters older processors stripped.
    static INVALID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\w-]").expect("valid attribute name expression"));
    let key = INVALID.replace_all(name, "").to_lowercase();
    match key.as_str() {
        "numbered" => "sectnums".into(),
        "hardbreaks" => "hardbreaks-option".into(),
        _ => key,
    }
}

fn authored_value<'a>(entry: &'a Attribute<'a>) -> Option<&'a str> {
    match entry.value() {
        InterpretedValue::Unset => None,
        _ => Some(entry.raw_value().map_or("", |value| value.data().trim())),
    }
}

fn writable_entry(
    document: &Document<'_>,
    source: &str,
    entry: &Attribute<'_>,
) -> Result<Range<usize>, String> {
    if !valid_attribute_name(entry.name().data()) {
        return Err(
            "This declaration uses a historical attribute name that could not be edited safely."
                .into(),
        );
    }
    if !single_line(entry.span().data()) {
        return Err("This declaration spans multiple lines.".into());
    }
    local_range(document, source, entry.span())
}

fn attribute_available(document: &Document<'_>, key: &str) -> Result<(), String> {
    let header = document.header();
    if locked_attribute(document, key) {
        return Err("This attribute is controlled by the active preview processor.".into());
    }

    let author_field = key.split_once('_').map_or(key, |(stem, _)| stem);
    if header.author_line().is_some()
        && matches!(
            author_field,
            "author"
                | "authors"
                | "authorinitials"
                | "firstname"
                | "middlename"
                | "lastname"
                | "email"
        )
    {
        return Err("The original author line controls this attribute.".into());
    }
    if header.revision_line().is_some() && matches!(key, "revnumber" | "revdate" | "revremark") {
        return Err("The original revision line controls this attribute.".into());
    }
    if (header.id().is_some() && key == "id") || (!header.roles().is_empty() && key == "role") {
        return Err("The document title's block metadata controls this attribute.".into());
    }
    Ok(())
}

fn locked_attribute(document: &Document<'_>, key: &str) -> bool {
    let span = document.header().span();
    let start = span.byte_offset();
    let header_bounds = start..start + span.data().len();
    processor_attribute(document, key)
        || document.warnings().any(|warning| {
            matches!(&warning.warning, WarningType::AttributeValueIsLocked(name) if name == key)
                && header_bounds.contains(&warning.source.byte_offset())
        })
}

fn processor_attribute(document: &Document<'_>, key: &str) -> bool {
    // The HTML renderer seeds these intrinsics as silent, locked attributes.
    // Its canvas does not use a document's publishing doctype. The template
    // settings continue to write that choice for the publishing converter.
    if matches!(
        key,
        "backend"
            | "basebackend"
            | "doctype"
            | "filetype"
            | "docdir"
            | "asciidoctor-version"
            | "asciidoc-html5-version"
    ) || ((key.starts_with("backend-") || key.starts_with("basebackend-"))
        && key.contains("-doctype-"))
    {
        return true;
    }
    [
        ("backend", "backend-"),
        ("basebackend", "basebackend-"),
        ("filetype", "filetype-"),
        ("doctype", "doctype-"),
        ("safe-mode-name", "safe-mode-"),
    ]
    .into_iter()
    .any(|(attribute, prefix)| {
        key.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(document.attribute_value(attribute), InterpretedValue::Value(value) if value == suffix)
        })
    })
}

fn edit_title(
    document: &Document<'_>,
    source: &str,
    title: &str,
    author: &str,
    edits: &mut Vec<Edit>,
    entries: &mut Vec<String>,
) -> Result<(), String> {
    let header = document.header();
    if header.attributes().any(|entry| {
        matches!(
            entry.name().data().to_ascii_lowercase().as_str(),
            "doctitle" | "title"
        )
    }) {
        return Err("This document uses an explicit title attribute.".to_string());
    }
    let encoded = literal_title(title);
    if let Some(span) = header.title_source() {
        let range = local_range(document, source, span)?;
        if title.is_empty() {
            if (header.author_line().is_some() && !author.is_empty())
                || header.revision_line().is_some()
                || header.id().is_some()
                || !header.roles().is_empty()
            {
                return Err(
                    "The document needs its title to retain the attached header information."
                        .to_string(),
                );
            }
            edits.push((full_line(source, range), String::new()));
        } else {
            edits.push((range, encoded));
        }
    } else if !title.is_empty() {
        entries.push(format!("= {encoded}"));
    }
    Ok(())
}

fn edit_author(
    document: &Document<'_>,
    source: &str,
    author: &str,
    edits: &mut Vec<Edit>,
    entries: &mut Vec<String>,
) -> Result<(), String> {
    let header = document.header();
    if header.attributes().any(|entry| {
        let name = entry.name().data().to_ascii_lowercase();
        name == "authors"
            || name.starts_with("author_")
            || (name == "author" && header.author_line().is_some())
    }) {
        return Err("This document uses multiple author declarations.".to_string());
    }
    if let Some(line) = header.author_line() {
        let range = local_range(document, source, line.span())?;
        if author.is_empty() {
            if header.revision_line().is_some() {
                return Err(
                    "The document needs its author to retain the revision line.".to_string()
                );
            }
            edits.push((full_line(source, range), String::new()));
        } else {
            edits.push((range, author.to_string()));
        }
    } else {
        edit_attribute(
            document,
            source,
            "author",
            (!author.is_empty()).then_some(author),
            edits,
            entries,
        )?;
    }
    Ok(())
}

fn edit_attribute(
    document: &Document<'_>,
    source: &str,
    name: &str,
    value: Option<&str>,
    edits: &mut Vec<Edit>,
    entries: &mut Vec<String>,
) -> Result<(), String> {
    let matching = document
        .header()
        .attributes()
        .filter(|entry| entry.name().data().eq_ignore_ascii_case(name));
    let Some(value) = value else {
        for entry in matching {
            let range = local_range(document, source, entry.span())?;
            edits.push((full_line(source, range), String::new()));
        }
        return Ok(());
    };

    let Some(entry) = matching.last() else {
        entries.push(attribute_entry(name, value));
        return Ok(());
    };
    if owned_attribute(document, name).as_deref() == Some(value) {
        return Ok(());
    }
    let range = local_range(document, source, entry.span())?;
    if matches!(entry.value(), InterpretedValue::Unset) {
        edits.push((range, attribute_entry(entry.name().data(), value)));
    } else if let Some(raw) = entry.raw_value() {
        edits.push((local_range(document, source, raw)?, value.to_string()));
    } else if !value.is_empty() {
        edits.push((range.end..range.end, format!(" {value}")));
    }
    Ok(())
}

fn attribute_entry(name: &str, value: &str) -> String {
    if value.is_empty() {
        format!(":{name}:")
    } else {
        format!(":{name}: {value}")
    }
}

fn insert_entries(
    document: &Document<'_>,
    source: &str,
    entries: &[String],
) -> Result<Edit, String> {
    let bom = if source.starts_with('\u{feff}') {
        '\u{feff}'.len_utf8()
    } else {
        0
    };
    let span = document.header().span();
    let start = if span.data().is_empty() {
        bom
    } else {
        full_line(source, local_range(document, source, span)?).end
    };
    let eol = if source[..start]
        .rfind('\n')
        .or_else(|| source.find('\n'))
        .is_some_and(|offset| source[..offset].ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let mut insertion = String::new();
    if start > bom && !source[..start].ends_with('\n') {
        insertion.push_str(eol);
    }
    for entry in entries {
        insertion.push_str(entry);
        insertion.push_str(eol);
    }
    if source[start..]
        .lines()
        .next()
        .is_some_and(|line| !line.trim().is_empty())
    {
        insertion.push_str(eol);
    }
    Ok((start..start, insertion))
}

fn unmapped() -> String {
    "This part of the document header could not be located in the original source.".to_string()
}

fn local_range(
    document: &Document<'_>,
    source: &str,
    span: Span<'_>,
) -> Result<Range<usize>, String> {
    let origin = document.origin_of(span);
    if origin.file.is_some() || origin.fidelity != Fidelity::Verbatim {
        return Err(unmapped());
    }
    let line = if origin.line == 1 {
        0
    } else {
        source
            .match_indices('\n')
            .nth(origin.line.checked_sub(2).ok_or_else(unmapped)?)
            .map(|(index, _)| index + 1)
            .ok_or_else(unmapped)?
    };
    let column = origin
        .col
        .and_then(|column| column.checked_sub(1))
        .ok_or_else(unmapped)?;
    let raw = &source[line..];
    let from_line = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let start = line + raw.len() - from_line.len()
        + from_line
            .char_indices()
            .nth(column)
            .map(|(index, _)| index)
            .ok_or_else(unmapped)?;
    // Validate the full span, accepting the parser's normalization of CRLF.
    // Only the verified original byte range is used for the edit.
    let expected = span.data().replace("\r\n", "\n");
    let mut cursor = start;
    for character in expected.chars() {
        if character == '\n' && source[cursor..].starts_with("\r\n") {
            cursor += 2;
        } else if source[cursor..].starts_with(character) {
            cursor += character.len_utf8();
        } else {
            return Err(unmapped());
        }
    }
    Ok(start..cursor)
}

fn full_line(source: &str, range: Range<usize>) -> Range<usize> {
    let start = source[..range.start].rfind('\n').map_or_else(
        || {
            if source.starts_with('\u{feff}') {
                '\u{feff}'.len_utf8()
            } else {
                0
            }
        },
        |index| index + 1,
    );
    let end = source[range.end..]
        .find('\n')
        .map_or(source.len(), |index| range.end + index + 1);
    start..end
}

fn single_line(text: &str) -> bool {
    !text.contains(['\n', '\r', '\0'])
}

fn continues_attribute(value: &str) -> bool {
    let value = value.trim_end();
    [" \\", " +", "\t\\", "\t+"]
        .iter()
        .any(|suffix| value.ends_with(suffix))
}

pub(crate) fn literal_document_title(
    document: &asciidoc_parser::Document<'_>,
    text: &str,
) -> String {
    protect_title_separators(&literal_title(text), &title_separator(document))
}

pub(crate) fn literal_title(text: &str) -> String {
    let mut encoded = String::new();
    for character in text.chars() {
        if "&*_{}`#^~+<>=[]".contains(character) {
            encoded.push_str(&format!("&#{};", u32::from(character)));
        } else {
            encoded.push(character);
        }
    }
    encoded
}

pub(crate) fn plain_text(text: &str) -> String {
    let mut decoded = String::new();
    let mut rest = text;
    while let Some((prefix, suffix)) = rest.split_once('&') {
        decoded.push_str(prefix);
        if let Some((entity, after)) = suffix.split_once(';')
            && let Some(character) = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => entity
                    .strip_prefix('#')
                    .and_then(|number| match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => number.parse().ok(),
                    })
                    .and_then(char::from_u32),
            }
        {
            decoded.push(character);
            rest = after;
        } else {
            decoded.push('&');
            rest = suffix;
        }
    }
    decoded.push_str(rest);
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_and_removes_a_sequence_reset_at_the_selected_paragraph() {
        let source = "= Guide\r\n\r\nRead {counter:lot:4}, {counter:lot}.\r\n\r\n== Review\r\n\r\nCheck {counter:lot}.  \r\n";
        let options = crate::render::preview_options();
        let (updated, line) = change_paragraph_attribute(
            source, 7, "lot", AttributeChange::Unset, &options,
        )
        .unwrap();
        assert_eq!(updated, source.replace("Check", ":!lot:\r\nCheck"));
        assert_eq!(line, 8);
        assert_eq!(
            list_paragraph_attributes(&updated, line, &options).unwrap(),
            [HeaderAttribute {
                name: "lot".into(),
                value: None,
                editable: true,
            }]
        );
        let html = asciidoc_html5::convert(&updated);
        assert!(
            html.contains("Read 4, 5.") && html.contains("Check 1."),
            "{html}"
        );
        assert_eq!(
            change_paragraph_attribute(&updated, line, "lot", AttributeChange::Clear, &options)
                .unwrap(),
            (source.into(), 7)
        );
    }

    #[test]
    fn changes_the_local_attribute_and_leaves_the_header_and_another_value_untouched() {
        let source = "= Guide\r\n:tier: first\r\n\r\nUse {tier}.\r\n\r\n:tier: {profile}\r\n:unit: mm\r\n.Parameters\r\nInspect {tier} in {unit}.  \r\n";
        let options = crate::render::preview_options();
        let entries = list_paragraph_attributes(source, 9, &options).unwrap();
        assert_eq!(entries[0].value.as_deref(), Some("{profile}"));
        let (updated, line) = change_paragraph_attribute(
            source, 9, "tier", AttributeChange::Set("12"), &options,
        )
        .unwrap();
        assert_eq!(updated, source.replace(":tier: {profile}", ":tier: 12"));
        assert_eq!(line, 9);
        let html = asciidoc_html5::convert(&updated);
        assert!(
            html.contains("Use first.") && html.contains("Inspect 12 in mm."),
            "{html}"
        );
    }

    #[test]
    fn edits_the_guarded_attribute_from_the_active_branch() {
        let source = concat!(
            "= Guide\r\n:duty: Standard duty\r\n\r\n",
            "Keep {duty}.\r\n\r\n",
            "ifdef::training[]\r\n:duty: Training duty\r\nendif::training[]\r\n",
            "ifndef::training[]\r\n:duty: Routine duty\r\nendif::training[]\r\n",
            "Inspect {duty}.  \r\n",
        );
        let line = source
            .lines()
            .position(|line| line.starts_with("Inspect"))
            .unwrap()
            + 1;
        for (options, original) in [
            (
                crate::render::preview_options().attribute("training", ""),
                "Training duty",
            ),
            (crate::render::preview_options(), "Routine duty"),
        ] {
            let entries = list_paragraph_attributes(source, line, &options).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].value.as_deref(), Some(original));
            let (changed, focus) = change_paragraph_attribute(
                source,
                line,
                "duty",
                AttributeChange::Set("Revised duty"),
                &options,
            )
            .unwrap();
            assert_eq!(focus, line);
            assert_eq!(changed, source.replace(original, "Revised duty"));
            let html = asciidoc_html5::convert_with(&changed, &options);
            assert!(html.contains("Keep Standard duty."));
            assert!(html.contains("Inspect Revised duty."));
        }
    }

    #[test]
    fn authors_a_standard_manual_page_from_blank() {
        let fields = ManualPage {
            command: "gauge-check".into(),
            volume: "3p".into(),
            purpose: "Check a pressure gauge.".into(),
        };
        let written = apply_manual_page("", &fields).unwrap();
        assert_eq!(
            written,
            "= gauge-check(3p)\n:doctype: manpage\n\n== NAME\n\ngauge-check - Check a pressure gauge.\n"
        );
        assert_eq!(read_manual_page(&written), fields);
        assert_eq!(apply_manual_page(&written, &fields).unwrap(), written);
    }

    #[test]
    fn edits_manual_metadata_without_replacing_aliases_or_body() {
        let source = "= gauge-check(1)\r\nAda Lovelace\r\n:doctype: manpage\r\n\r\n[#name]\r\n== Name\r\n\r\ngauge-check,  gauge-old  -   Check the gauge.  \r\n\r\n== Description\r\n\r\nInspect the needle.\r\n";
        let mut fields = read_manual_page(source);
        fields.command = "valve-check".into();
        fields.volume = "8".into();
        fields.purpose = "Check a pressure valve.".into();
        let expected = source
            .replace("gauge-check(1)", "valve-check(8)")
            .replace("gauge-check,", "valve-check,")
            .replace("Check the gauge.", "Check a pressure valve.");
        assert_eq!(apply_manual_page(source, &fields).unwrap(), expected);
        assert_eq!(read_manual_page(&expected), fields);
        fields.volume = "123".into();
        assert!(
            apply_manual_page(source, &fields)
                .unwrap_err()
                .contains("volume")
        );
    }

    #[test]
    fn edits_book_numbering_and_keeps_numbering_labels_independent() {
        let source = "= Guide\r\n:doctype: book\r\n:partnums:\r\n:sectnums: all\r\n:part-signifier: Division\r\n\r\nBody.\r\n";
        let previous = DocumentFormatting::from_attributes(&read(source).attributes);
        assert!(
            previous.book && previous.numbered && previous.number_parts && previous.number_special
        );
        assert_eq!(previous.part_label, "Division");
        let requested = DocumentFormatting {
            number_special: false,
            ..previous.clone()
        };
        assert_eq!(
            requested.changes(&previous, false, false),
            vec![("sectnums", Some(""))]
        );
        let requested = DocumentFormatting {
            number_parts: false,
            chapter_label: "Procedure".into(),
            ..previous.clone()
        };
        assert_eq!(
            requested.changes(&previous, false, false),
            vec![("partnums", None), ("chapter-signifier", Some("Procedure"))]
        );
    }

    #[test]
    fn sets_and_resets_explicitly_hidden_book_heading_labels() {
        let source = "= Guide\r\n:doctype: book\r\n:partnums:\r\n:sectnums:\r\n:heading-word: Division\r\n:part-signifier: {heading-word}  \r\n:chapter-signifier: Procedure  \r\n:chapter-refsig: Step\r\n\r\n= Plan\r\n\r\n== Inspect\r\n";
        let previous = DocumentFormatting::from_settings(&read(source));
        assert_eq!(previous.part_label, "Division");
        assert!(!previous.hide_part_label && !previous.hide_chapter_label);

        let mut hidden = previous.clone();
        hidden.hide_chapter_label = true;
        assert!(hidden.changes(&previous, false, false).is_empty());
        let chapter_hidden = hidden
            .apply_heading_label_visibility(source.into(), &previous)
            .unwrap();
        assert_eq!(
            chapter_hidden,
            source.replace(":chapter-signifier: Procedure", ":!chapter-signifier:")
        );
        let previous = DocumentFormatting::from_settings(&read(&chapter_hidden));
        assert!(!previous.hide_part_label && previous.hide_chapter_label);
        assert!(previous.chapter_label.is_empty());

        let mut hidden = previous.clone();
        hidden.hide_part_label = true;
        let hidden_source = hidden
            .apply_heading_label_visibility(chapter_hidden.clone(), &previous)
            .unwrap();
        assert_eq!(
            hidden_source,
            chapter_hidden.replace(":part-signifier: {heading-word}", ":!part-signifier:")
        );
        let previous = DocumentFormatting::from_settings(&read(&hidden_source));
        assert!(previous.hide_part_label && previous.hide_chapter_label);

        let mut reset = previous.clone();
        reset.hide_part_label = false;
        reset.hide_chapter_label = false;
        let restored = reset
            .apply_heading_label_visibility(hidden_source, &previous)
            .unwrap();
        assert_eq!(
            restored,
            source.replace(
                ":part-signifier: {heading-word}  \r\n:chapter-signifier: Procedure  \r\n",
                ""
            )
        );
        let current = DocumentFormatting::from_settings(&read(&restored));
        assert!(!current.hide_part_label && !current.hide_chapter_label);
    }

    #[test]
    fn keeps_an_imported_highlighter_when_setting_the_default_code_language() {
        let source = "= Guide\r\n:source-highlighter: custom-engine\r\n\r\n[source]\r\n----\r\nputs valve\r\n----\r\n";
        let original = read(source);
        let previous = DocumentFormatting::from_attributes(&original.attributes);
        assert_eq!(previous.source_highlighter, "custom-engine");
        let requested = DocumentFormatting {
            source_language: "ruby".into(),
            ..previous.clone()
        };
        let attributes = requested.changes(&previous, false, false);
        let result = apply(source, &original.title, &original.author, &attributes).unwrap();
        assert_eq!(
            result,
            source.replace(
                ":source-highlighter: custom-engine\r\n",
                ":source-highlighter: custom-engine\r\n:source-language: ruby\r\n"
            )
        );
    }

    #[test]
    fn changes_only_header_table_defaults_and_keeps_local_table_properties() {
        let source = "= Guide\r\n:frame-choice: all\r\n:table-frame: {frame-choice}  \r\n:table-grid: all\r\n:table-stripes:\r\n\r\n[frame=all,stripes=none]\r\n|===\r\n|Low |13\r\n|===\r\n\r\n:table-grid: cols\r\n\r\n|===\r\n|High |24\r\n|===\r\n";
        let original = read(source);
        let previous = DocumentFormatting::from_attributes(&original.attributes);
        assert_eq!(previous.table_default(TableDefault::Frame), Some("all"));
        assert_eq!(previous.table_default(TableDefault::Grid), Some("all"));
        assert_eq!(previous.table_default(TableDefault::Stripes), Some(""));
        let mut requested = previous.clone();
        requested.set_table_default(TableDefault::Grid, "unsupported".into());
        assert!(requested.changes(&previous, false, false).is_empty());
        requested.set_table_default(TableDefault::Frame, "ends".into());
        requested.set_table_default(TableDefault::Grid, "rows".into());
        requested.set_table_default(TableDefault::Stripes, "even".into());
        let attributes = requested.changes(&previous, false, false);
        let result = apply(source, &original.title, &original.author, &attributes).unwrap();
        assert_eq!(
            result,
            source
                .replace(":table-frame: {frame-choice}", ":table-frame: ends")
                .replace(":table-grid: all", ":table-grid: rows")
                .replace(":table-stripes:", ":table-stripes: even")
        );
        let mut reset = requested.clone();
        for field in TableDefault::ALL {
            reset.set_table_default(field, String::new());
        }
        let attributes = reset.changes(&requested, false, false);
        assert_eq!(
            apply(&result, &original.title, &original.author, &attributes).unwrap(),
            source.replace(
                ":table-frame: {frame-choice}  \r\n:table-grid: all\r\n:table-stripes:\r\n",
                ""
            )
        );
    }

    #[test]
    fn validates_new_paper_sizes_while_preserving_imported_settings() {
        let previous = DocumentFormatting {
            paper_size: "{manual-paper}".into(),
            ..Default::default()
        };
        assert!(previous.validate(&previous).is_ok());
        assert_eq!(paper_dimensions("6in x 9in"), Some(("6in", "9in")));
        assert_eq!(paper_dimensions("[5in, 8in]"), Some(("5in", "8in")));
        for size in [
            "",
            "letter",
            "SRA4",
            "[5in, 210mm]",
            "216x279",
            "[42pc, 1000px]",
        ] {
            let requested = DocumentFormatting {
                paper_size: size.into(),
                ..Default::default()
            };
            assert!(requested.validate(&previous).is_ok(), "{size}");
        }
        for size in ["[0in, 8in]", "[5in, ]", "[5%, 10in]", "A11"] {
            let requested = DocumentFormatting {
                paper_size: size.into(),
                ..Default::default()
            };
            assert!(requested.validate(&previous).is_err(), "{size}");
        }
    }

    #[test]
    fn preserves_a_formatting_span_that_covers_both_title_parts() {
        let source = "= *Valve Manual: Installation*\n\nBody.\n";
        let mut parts = read_title_parts(source);
        parts.subtitle = "Maintenance".into();
        let updated = apply_title_parts(source, &parts).unwrap();
        assert_eq!(updated, "= *Valve Manual: Maintenance*\n\nBody.\n");
        parts.subtitle.clear();
        assert_eq!(
            apply_title_parts(&updated, &parts).unwrap(),
            "= *Valve Manual*\n\nBody.\n"
        );
    }

    #[test]
    fn edits_subtitle_preserving_formatted_main_author_revision_and_crlf() {
        let source = "= *Valve* Manual: Old subtitle\r\nAda Lovelace <ada@example.org>\r\n2.1, 2025-01-01: Initial edition\r\n:custom: value\r\n\r\nBody.\r\n";
        let mut parts = read_title_parts(source);
        assert_eq!(parts.main, "Valve Manual");
        assert_eq!(parts.subtitle, "Old subtitle");
        parts.subtitle = "Installation & setup".into();
        let updated = apply_title_parts(source, &parts).unwrap();
        assert_eq!(
            updated,
            source.replace("Old subtitle", "Installation &#38; setup")
        );
        assert_eq!(read_title_parts(&updated), parts);
    }

    #[test]
    fn supports_header_and_block_defined_custom_title_separators() {
        for source in [
            "= *Valve* Manual:: Old\n:title-separator: ::\n\nBody.\n",
            "[separator=::]\n= *Valve* Manual:: Old\n\nBody.\n",
        ] {
            let mut parts = read_title_parts(source);
            assert_eq!(parts.subtitle, "Old");
            parts.subtitle = "New".into();
            assert_eq!(
                apply_title_parts(source, &parts).unwrap(),
                source.replace(":: Old", ":: New")
            );
        }
        let source = "= *Valve* Manual\n:title-separator: ::\n\nBody.\n";
        let mut parts = read_title_parts(source);
        parts.subtitle = "New".into();
        assert_eq!(
            apply_title_parts(source, &parts).unwrap(),
            source.replace("Manual\n", "Manual:: New\n")
        );
    }

    #[test]
    fn changes_the_main_title_without_rewriting_subtitle_markup() {
        let source = "= Old title: _Installation_\n\nBody.\n";
        let mut parts = read_title_parts(source);
        parts.main = "New title".into();
        assert_eq!(
            apply_title_parts(source, &parts).unwrap(),
            source.replace("Old title", "New title")
        );
    }

    #[test]
    fn creates_new_document_title_and_subtitle_from_plain_fields() {
        let parts = TitleParts {
            main: "Valve Manual".into(),
            subtitle: "Installation: Step one".into(),
        };
        let updated = apply_title_parts("", &parts).unwrap();
        assert_eq!(updated, "= Valve Manual: Installation&#58; Step one\n");
        assert_eq!(read_title_parts(&updated), parts);
    }

    #[test]
    fn removing_subtitle_preserves_formatting_and_visible_earlier_colon() {
        let source = "= *Manual*: Valve guide: Installation\n\nBody.\n";
        let mut parts = read_title_parts(source);
        parts.subtitle.clear();
        let updated = apply_title_parts(source, &parts).unwrap();
        assert_eq!(updated, "= *Manual*&#58; Valve guide\n\nBody.\n");
        assert_eq!(read_title_parts(&updated), parts);
    }

    #[test]
    fn edits_one_legacy_field_and_preserves_its_authored_prefix_and_other_fields() {
        let source = "= Guide\r\nAda Lovelace <ada@example.org>\r\nLPR2.1  ,   {docdate}  :  Initial edition  \r\n:custom: value\r\n\r\nBody.\r\n";
        let mut requested = read_revision(source);
        assert_eq!(requested.number, "2.1");
        assert_eq!(requested.remark, "Initial edition");
        requested.number = "3.4".into();
        assert_eq!(
            apply_revision(source, &requested).unwrap(),
            source.replace("LPR2.1", "LPR3.4")
        );
    }

    #[test]
    fn authors_can_move_from_header_attributes_to_a_standard_ordered_byline() {
        let source = "\u{feff}= Valve Guide\r\n:author: Ada Lovelace\r\n:email: ada@example.org\r\n:custom: intact\r\n\r\nBody.\r\n";
        let mut authors = read_authors(source);
        assert_eq!(authors, [author("Ada Lovelace", "ada@example.org")]);
        assert_eq!(apply_authors(source, &authors).unwrap(), source);
        authors.insert(0, author("Grace Hopper", "https://example.org/grace"));
        let updated = apply_authors(source, &authors).unwrap();
        assert_eq!(
            updated,
            "\u{feff}= Valve Guide\r\nGrace Hopper <https://example.org/grace>; Ada Lovelace <ada@example.org>\r\n:custom: intact\r\n\r\nBody.\r\n"
        );
        assert_eq!(read_authors(&updated), authors);
    }

    #[test]
    fn reordering_an_imported_byline_preserves_unchanged_author_spelling() {
        let source = "= Guide\nAda   Lovelace <ada@example.org>; María García_Moreno; Lin Park\n:custom: intact\n\nBody.\n";
        let mut authors = read_authors(source);
        assert_eq!(authors[1].name, "María García Moreno");
        assert_eq!(apply_authors(source, &authors).unwrap(), source);
        authors.swap(0, 1);
        authors[2].name = "Lin Lee Park".into();
        assert_eq!(
            apply_authors(source, &authors).unwrap(),
            "= Guide\nMaría García_Moreno; Ada   Lovelace <ada@example.org>; Lin Lee Park\n:custom: intact\n\nBody.\n"
        );
    }

    #[test]
    fn editing_only_the_contact_preserves_compound_name_boundaries() {
        let source = "= Guide\nMaria de_la Cruz <maria@example.org>; Grace Hopper\n\nBody.\n";
        let mut authors = read_authors(source);
        authors[0].email = "https://example.org/maria".into();
        assert_eq!(
            apply_authors(source, &authors).unwrap(),
            source.replace("maria@example.org", "https://example.org/maria")
        );
    }

    #[test]
    fn author_deletion_preserves_attached_revision_and_body() {
        let source = "= Guide\r\nAda Lovelace\r\nv2.1, 2025-02-01: Draft\r\n:custom: intact\r\n\r\nBody.\r\n";
        let result = apply_authors(source, &[]).unwrap();
        assert!(read_authors(&result).is_empty());
        assert_eq!(read_revision(&result), read_revision(source));
        assert!(result.ends_with(":revremark: Draft\r\n\r\nBody.\r\n"));
        assert!(result.contains(":custom: intact\r\n"));
    }

    #[test]
    fn compound_author_with_contact_remains_separate_on_reopen() {
        let authors = [
            author("Martha Leona van der Meer", "martha@example.org"),
            author("Grace Hopper", ""),
        ];
        let updated = apply_authors("= Guide\n\nBody.\n", &authors).unwrap();
        assert_eq!(read_authors(&updated), authors);
        assert!(updated.contains("Martha Leona van_der_Meer <martha@example.org>; Grace Hopper"));
    }

    fn author(name: &str, email: &str) -> AuthorDetails {
        AuthorDetails {
            name: name.into(),
            email: email.into(),
        }
    }

    #[test]
    fn edits_and_clears_legacy_revision_fields_without_touching_the_author_or_attributes() {
        let source = "= Guide\nAda Lovelace\nv2.1, 2025-02-01: Draft\n:custom: entry\n\nBody.\n";
        let mut requested = read_revision(source);
        requested.remark.clear();
        let expected = source.replace(": Draft", "");
        assert_eq!(apply_revision(source, &requested).unwrap(), expected);
        assert_eq!(
            apply_revision(source, &RevisionSettings::default()).unwrap(),
            source.replace("v2.1, 2025-02-01: Draft\n", "")
        );
    }

    #[test]
    fn uses_attribute_entries_to_set_revision_on_an_authorless_document() {
        let source = "= Guide\n:custom: keep\n\nBody.\n";
        let requested = RevisionSettings {
            number: "Release candidate".into(),
            date: "Next Thursday".into(),
            remark: "Ready for review".into(),
        };
        let updated = apply_revision(source, &requested).unwrap();
        assert!(updated.starts_with("= Guide\n:custom: keep\n:revnumber: Release candidate\n:revdate: Next Thursday\n:revremark: Ready for review\n\n"));
        assert_eq!(read_revision(&updated), requested);
        assert_eq!(
            apply_revision(&updated, &RevisionSettings::default()).unwrap(),
            source
        );
    }

    #[test]
    fn preserves_untouched_revision_attributes_and_body_overrides() {
        let source = "= Guide\r\n:stage: draft\r\n:RevNumber:\tlegacy  \r\n:REVREMARK: {stage}\r\n\r\nBody.\r\n\r\n:revdate: body-date\r\n\r\nNext.\r\n";
        let mut requested = read_revision(source);
        assert!(requested.date.is_empty());
        requested.number = "Final version".into();
        let updated = apply_revision(source, &requested).unwrap();
        assert_eq!(updated, source.replace("\tlegacy", "\tFinal version"));
        assert_eq!(read_revision(&updated), requested);
    }

    #[test]
    fn uses_an_attribute_for_a_value_that_a_legacy_revision_line_cannot_hold() {
        let source = "= Guide\nAda Lovelace\nLPR2.1, {docdate}: Draft\n\nBody.\n";
        let mut requested = read_revision(source);
        requested.number = "Final".into();
        let updated = apply_revision(source, &requested).unwrap();
        assert_eq!(
            updated,
            source.replace("Draft\n", "Draft\n:revnumber: Final\n")
        );
        assert_eq!(read_revision(&updated), requested);
        requested.number.clear();
        let cleared = apply_revision(&updated, &requested).unwrap();
        assert_eq!(
            cleared,
            updated.replace(":revnumber: Final", ":!revnumber:")
        );
        assert_eq!(read_revision(&cleared), requested);
    }

    #[test]
    fn honors_the_order_of_explicit_and_implicit_revision_declarations() {
        let source = ":revnumber: Earlier\n= Guide\nAda Lovelace\nv2.1, January 15, 2025: Draft\n:REVREMARK: After\n\nBody.\n";
        let mut requested = read_revision(source);
        assert_eq!(requested.number, "2.1");
        assert_eq!(requested.date, "January 15, 2025");
        assert_eq!(requested.remark, "After");
        requested.number = "3.4".into();
        requested.remark.clear();
        let updated = apply_revision(source, &requested).unwrap();
        assert_eq!(
            updated,
            source
                .replace("v2.1", "v3.4")
                .replace(":REVREMARK: After", ":!REVREMARK:")
        );
        let document = asciidoc_html5::load_with(&updated, &crate::render::preview_options());
        assert_eq!(
            document.attribute_value("revnumber"),
            InterpretedValue::Value("3.4".into())
        );
        assert_eq!(
            document.attribute_value("revremark"),
            InterpretedValue::Unset
        );
    }

    #[test]
    fn revision_inputs_write_literal_punctuation_including_attribute_markers() {
        let source = "= Guide\n:code: CD\n\nBody.\n";
        let requested = RevisionSettings {
            remark: "<Reviewed> & {code} +".into(),
            ..RevisionSettings::default()
        };
        let updated = apply_revision(source, &requested).unwrap();
        assert_eq!(read_revision(&updated), requested);
        assert!(updated.contains(":code: CD"));
    }

    #[test]
    fn sets_the_revision_label_without_changing_the_original_byline() {
        let source = "= Guide\r\nAda Smith <ada@example.org>\r\nv5.1, 2026-04-04: Field proof\r\n:edition-name: Edition\r\n:mode: private\r\n:version-label: {edition-name}  \r\n\r\nKeep this.  \r\n";
        let imported = read_revision_label(source);
        assert_eq!(imported, RevisionLabel::Custom("Edition".into()));
        assert_eq!(apply_revision_label(source, &imported).unwrap(), source);
        let literal = RevisionLabel::Custom("Service & <12> [tier] {mode}".into());
        let updated = apply_revision_label(source, &literal).unwrap();
        assert_eq!(
            updated,
            source.replace("{edition-name}", "Service & <12> [tier] \\{mode}")
        );
        assert_eq!(read_revision_label(&updated), literal);
        assert_eq!(read_revision(&updated), read_revision(source));
        let hidden = apply_revision_label(&updated, &RevisionLabel::Hidden).unwrap();
        assert_eq!(
            hidden,
            source.replace(":version-label: {edition-name}", ":!version-label:")
        );
        let inherited = apply_revision_label(&hidden, &RevisionLabel::Default).unwrap();
        assert_eq!(
            inherited,
            source.replace(":version-label: {edition-name}  \r\n", "")
        );
        assert!(
            apply_revision_label(source, &RevisionLabel::Custom("Risk\n:toc:".into())).is_err()
        );
    }

    #[test]
    fn rejects_a_multiline_revision_or_ambiguous_revision_entries() {
        let requested = RevisionSettings {
            number: "Candidate".into(),
            ..RevisionSettings::default()
        };
        let source = "= Guide\n:revnumber: first\n:REVNUMBER: second\n\nBody.\n";
        assert!(apply_revision(source, &requested).is_err());
        let injected = RevisionSettings {
            remark: "Safe\n:stem:".into(),
            ..RevisionSettings::default()
        };
        assert!(apply_revision("= Guide\n\nBody.", &injected).is_err());
    }

    #[test]
    fn attribute_inventory_distinguishes_empty_values_from_unset_declarations() {
        let source = "= Guide\n:Enabled:\n:Disabled!:\n:location: {root}/docs\n\nBody.\n";
        assert_eq!(
            list_attributes(source),
            vec![
                HeaderAttribute {
                    name: "Enabled".into(),
                    value: Some(String::new()),
                    editable: true
                },
                HeaderAttribute {
                    name: "Disabled".into(),
                    value: None,
                    editable: true
                },
                HeaderAttribute {
                    name: "location".into(),
                    value: Some("{root}/docs".into()),
                    editable: true
                }
            ]
        );
    }

    #[test]
    fn edits_the_owned_header_entry_and_leaves_the_legacy_header_and_body_intact() {
        let source = "// Comments\r\n= Guide\r\nAda Lovelace <ada@example.org>\r\nv2.1, 2025-02-01: Draft\r\n:Asset-Path:\told  \r\n\r\nBody.\r\n\r\n:asset-path: other\r\n\r\nNext.\r\n";
        assert_eq!(
            change_attribute(source, "asset-path", AttributeChange::Set("{root}/new")).unwrap(),
            source.replace(":\told  \r\n", ":\t{root}/new  \r\n"),
        );
        assert!(
            change_attribute(source, "revnumber", AttributeChange::Set("3.0")).is_err(),
            "The original revision line owns the revision metadata"
        );
    }

    #[test]
    fn unsetting_and_clearing_have_distinct_source_and_inherited_behavior() {
        let source = "= Manual\n:sectids:\n\n== First section\n\nText.\n";
        let unset = change_attribute(source, "sectids", AttributeChange::Unset).unwrap();
        assert_eq!(unset, source.replace(":sectids:", ":!sectids:"));
        assert_eq!(list_attributes(&unset)[0].value, None);
        let cleared = change_attribute(&unset, "sectids", AttributeChange::Clear).unwrap();
        assert_eq!(cleared, source.replace(":sectids:\n", ""));
        assert_eq!(
            change_attribute(&cleared, "sectids", AttributeChange::Set("")).unwrap(),
            source,
        );
    }

    #[test]
    fn protects_ambiguous_names_and_accepts_a_single_legacy_alias() {
        let source = "= Manual\n:numbered:\n:!sectnums:\n\nBody.\n";
        assert!(list_attributes(source).iter().all(|entry| !entry.editable));
        assert!(change_attribute(source, "numbered", AttributeChange::Clear).is_err());
        let single = "= Manual\n:NUMBERED!:\n\nBody.\n";
        assert_eq!(
            change_attribute(single, "sectnums", AttributeChange::Set("")).unwrap(),
            single.replace("NUMBERED!:", "NUMBERED:"),
        );
    }

    #[test]
    fn guards_locked_attribute_names_and_rejects_an_injected_entry() {
        let source = "= Manual\n:asciidoctor-version: old\n\nBody.\n";
        assert!(!list_attributes(source)[0].editable);
        assert!(change_attribute(source, "backend", AttributeChange::Set("docbook5")).is_err());
        assert!(
            change_attribute(source, "asciidoctor-version", AttributeChange::Set("new")).is_err()
        );
        assert!(
            change_attribute(
                "Body.\n",
                "asciidoctor-version",
                AttributeChange::Set("new")
            )
            .is_err()
        );
        assert!(change_attribute("Body.\n", "basebackend", AttributeChange::Unset).is_err());
        assert!(change_attribute(source, "custom:name", AttributeChange::Set("x")).is_err());
        assert!(change_attribute(source, "custom", AttributeChange::Set("safe\n:stem:")).is_err());
        assert!(change_attribute(source, "custom", AttributeChange::Set("safe \\  ")).is_err());
    }

    #[test]
    fn edits_a_single_unicode_attribute_without_rewriting_its_spelling() {
        let source = "= Guide\n:Édition: ancienne\n\nBody.\n";
        assert_eq!(
            change_attribute(source, "édition", AttributeChange::Set("nouvelle")).unwrap(),
            source.replace("ancienne", "nouvelle"),
        );
    }

    #[test]
    fn does_not_overwrite_multiline_entries_or_conditional_boundaries() {
        let source = "= Manual\n:edition: print\nifdef::edition[]\n:asset-dir: first \\\nsecond\nendif::[]\n\nBody.\n";
        let entries = list_attributes(source);
        assert!(
            !entries
                .iter()
                .find(|entry| entry.name == "asset-dir")
                .unwrap()
                .editable
        );
        assert!(change_attribute(source, "asset-dir", AttributeChange::Clear).is_err());
        let edited = change_attribute(source, "edition", AttributeChange::Set("screen")).unwrap();
        assert_eq!(
            edited,
            source.replace(":edition: print", ":edition: screen")
        );
    }

    #[test]
    fn blank_documents_have_no_placeholder_content() {
        assert_eq!(create("", "", &[]).unwrap(), "");
        let source = create(
            "Field guide",
            "Ada Lovelace",
            &[("doctype", Some("book")), ("toc", Some(""))],
        )
        .unwrap();
        assert_eq!(
            source,
            "= Field guide\n:author: Ada Lovelace\n:doctype: book\n:toc:\n"
        );
        let settings = read(&source);
        assert_eq!(settings.title, "Field guide");
        assert_eq!(settings.author, "Ada Lovelace");
        assert_eq!(settings.attributes["doctype"], "book");
        assert_eq!(settings.attributes["toc"], "");
    }

    #[test]
    fn settings_change_header_values_and_preserve_unrelated_source() {
        let source = "// Notes\r\n= Manual\r\nAda Lovelace <ada@example.org>\r\n:PDF-THEME:\told.yml  \r\n:custom: keep\r\n\r\nText.  \r\n\r\n:pdf-theme: body.yml\n\r\nDone.\r\n";
        let settings = read(source);
        assert_eq!(settings.attributes["pdf-theme"], "old.yml");
        let result = apply(
            source,
            "New manual",
            &settings.author,
            &[("pdf-theme", Some("new.yml")), ("toc", Some(""))],
        )
        .unwrap();
        assert_eq!(
            result,
            "// Notes\r\n= New manual\r\nAda Lovelace <ada@example.org>\r\n:PDF-THEME:\tnew.yml  \r\n:custom: keep\r\n:toc:\r\n\r\nText.  \r\n\r\n:pdf-theme: body.yml\n\r\nDone.\r\n"
        );
    }

    #[test]
    fn template_only_change_keeps_authored_title_markup() {
        let source = "= *Manual* & Reference\n\nBody.\n";
        let settings = read(source);
        assert_eq!(settings.title, "Manual & Reference");
        let result = apply(source, &settings.title, "", &[("doctype", Some("book"))]).unwrap();
        assert_eq!(result, "= *Manual* & Reference\n:doctype: book\n\nBody.\n");
    }

    #[test]
    fn document_properties_display_literal_punctuation() {
        let title = "Using [A]* & {topic}";
        let author = "Ada & Bob";
        let source = create(title, author, &[]).unwrap();
        let settings = read(&source);
        assert_eq!(settings.title, title);
        assert_eq!(settings.author, author);
    }

    #[test]
    fn keeps_the_bom_when_changing_a_header() {
        let source = "\u{feff}= Draft\r\n\r\nWords.\r\n";
        assert_eq!(
            apply(source, "Notes", "", &[]).unwrap(),
            "\u{feff}= Notes\r\n\r\nWords.\r\n"
        );
    }

    #[test]
    fn adds_a_header_without_absorbing_the_first_paragraph() {
        let source = "Body line.\r\n";
        assert_eq!(
            apply(source, "Notes", "", &[]).unwrap(),
            "= Notes\r\n\r\nBody line.\r\n"
        );
    }

    #[test]
    fn authorless_documents_can_store_template_attributes() {
        assert_eq!(
            apply("Words.\n", "", "", &[("doctype", Some("book"))]).unwrap(),
            ":doctype: book\n\nWords.\n"
        );
    }

    #[test]
    fn clearing_author_preserves_implicit_revision_by_rejecting_the_edit() {
        let source = "= Notes\nAda Lovelace\nv1.2, 2025-02-01: Draft\n\nWords.\n";
        assert!(apply(source, "Notes", "", &[]).is_err());
    }

    #[test]
    fn removal_clears_all_header_declarations_of_an_attribute() {
        let source = "= Manual\n:toc: left\n:!toc:\n\nWords.\n";
        assert_eq!(
            apply(source, "Manual", "", &[("toc", None)]).unwrap(),
            "= Manual\n\nWords.\n"
        );
    }

    #[test]
    fn refuses_multiline_properties_and_attributes() {
        assert!(create("One\nTwo", "", &[]).is_err());
        assert!(create("One", "", &[("toc", Some("auto\n:toc-title: Wrong"))]).is_err());
        assert!(create("One", "", &[("toc:broken", Some("auto"))]).is_err());
        assert!(create("One", "", &[("toc", Some("auto \\   "))]).is_err());
    }
}
