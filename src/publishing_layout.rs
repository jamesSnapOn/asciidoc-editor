//! Source-backed publishing overrides for Asciidoctor PDF.

use crate::i18n::{tr, ui};
use std::sync::LazyLock;

use asciidoc_parser::document::InterpretedValue;
use leptos::{html, prelude::*};
use regex::Regex;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, KeyboardEvent};

use crate::document_settings::{self, AttributeChange};
use crate::media_properties::AttrFields;
use crate::source::PDF_WIDTH_UNITS;

const FOLIO_PLACEMENTS: [(&str, &str); 5] = [
    ("", "Use publishing default"),
    ("virtual", "Printed page numbers"),
    ("virtual-inverted", "Printed page numbers, sides reversed"),
    ("physical", "Physical page numbers"),
    ("physical-inverted", "Physical page numbers, sides reversed"),
];

const PDF_OUTPUT_MODES: [(&str, &str); 4] = [
    ("", "Use publishing default"),
    ("screen", "Screen"),
    ("print", "Print"),
    ("prepress", "Prepress (facing pages)"),
];

const PDF_VERSIONS: [(&str, &str); 6] = [
    ("", "Use publishing default"),
    ("1.3", "1.3"),
    ("1.4", "1.4"),
    ("1.5", "1.5"),
    ("1.6", "1.6"),
    ("1.7", "1.7"),
];

const PDF_TEXT_ALIGNMENTS: [(&str, &str); 5] = [
    ("", "Use publishing default"),
    ("left", "Left"),
    ("center", "Center"),
    ("right", "Right"),
    ("justify", "Justify"),
];

const PDF_INDEX_REFERENCES: [(&str, &str); 4] = [
    ("", "Use publishing default"),
    ("term", "One link per occurrence"),
    ("page", "One link per page"),
    ("range", "One link per page range"),
];

const XREF_LABEL_STYLES: [(&str, &str); 4] = [
    ("", "Use publishing default"),
    ("basic", "Titles"),
    ("short", "Names and numbers"),
    ("full", "Names, numbers, and titles"),
];

const XREF_PREFIXES: [(&str, &str, bool); 4] = [
    ("section-refsig", "Section", false),
    ("chapter-refsig", "Chapter", true),
    ("appendix-refsig", "Appendix", false),
    ("part-refsig", "Part", true),
];

const LINK_ADDRESSES: [(&str, &str, PdfFlag); 3] = [
    ("", "Follow output mode", PdfFlag::Default),
    ("show", "Show", PdfFlag::Enabled),
    ("hide", "Hide", PdfFlag::Disabled),
];

const LINK_PREFIXES: [(&str, &str, PdfFlag); 3] = [
    ("", "Use document default", PdfFlag::Default),
    ("hide", "Hide prefixes", PdfFlag::Enabled),
    ("show", "Show prefixes", PdfFlag::Disabled),
];

const PDF_COMPRESSION: [(&str, &str, PdfFlag); 3] = [
    ("", "Use publishing default", PdfFlag::Default),
    ("on", "Compressed", PdfFlag::Enabled),
    ("off", "Uncompressed", PdfFlag::Disabled),
];

const PDF_REPRODUCIBILITY: [(&str, &str, PdfFlag); 3] = [
    ("", "Use publishing default", PdfFlag::Default),
    ("on", "Omit build timestamps", PdfFlag::Enabled),
    ("off", "Include build timestamps", PdfFlag::Disabled),
];

const PDF_METADATA: [(&str, &str); 4] = [
    ("subject", "PDF subject"),
    ("keywords", "PDF keywords"),
    ("publisher", "PDF publisher"),
    ("producer", "PDF producer"),
];

static PDF_TEXT_TAGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[^>]+>\x00?").expect("PDF text tags"));

#[derive(Clone, Copy)]
enum NumberedItem {
    Footnote,
    Figure,
    Table,
    Example,
    Listing,
    Chapter,
}

impl NumberedItem {
    const ALL: [Self; 6] = [
        Self::Footnote,
        Self::Figure,
        Self::Table,
        Self::Example,
        Self::Listing,
        Self::Chapter,
    ];
    const fn attribute(self) -> &'static str {
        match self {
            Self::Footnote => "footnote-number",
            Self::Figure => "figure-number",
            Self::Table => "table-number",
            Self::Example => "example-number",
            Self::Listing => "listing-number",
            Self::Chapter => "chapter-number",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Footnote => "footnote",
            Self::Figure => "figure",
            Self::Table => "table",
            Self::Example => "example",
            Self::Listing => "listing",
            Self::Chapter => "chapter",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum LabelOverride {
    #[default]
    Default,
    Disabled,
    Label(String),
}

#[derive(Clone, Copy)]
struct CaptionSpec {
    item: NumberedItem,
    attribute: &'static str,
    default_label: Option<&'static str>,
}

const CAPTION_SPECS: [CaptionSpec; 4] = [
    CaptionSpec {
        item: NumberedItem::Figure,
        attribute: "figure-caption",
        default_label: Some("Figure"),
    },
    CaptionSpec {
        item: NumberedItem::Table,
        attribute: "table-caption",
        default_label: Some("Table"),
    },
    CaptionSpec {
        item: NumberedItem::Example,
        attribute: "example-caption",
        default_label: Some("Example"),
    },
    CaptionSpec {
        item: NumberedItem::Listing,
        attribute: "listing-caption",
        default_label: None,
    },
];

const ADMONITION_CAPTIONS: [(&str, &str); 5] = [
    ("note-caption", "Note"),
    ("tip-caption", "Tip"),
    ("important-caption", "Important"),
    ("caution-caption", "Caution"),
    ("warning-caption", "Warning"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum IconDisplay {
    #[default]
    Default,
    Text,
    Font,
    Images,
}

const ICON_DISPLAYS: [(&str, &str, IconDisplay); 4] = [
    ("", "Use publishing default", IconDisplay::Default),
    ("text", "Text labels", IconDisplay::Text),
    ("font", "Font icons", IconDisplay::Font),
    ("image", "Image files", IconDisplay::Images),
];

const ICON_FILE_TYPES: [(&str, &str); 5] = [
    ("", "Use document default"),
    ("png", "PNG"),
    ("jpg", "JPEG (.jpg)"),
    ("jpeg", "JPEG (.jpeg)"),
    ("svg", "SVG"),
];

const FONT_ICON_SETS: [(&str, &str); 7] = [
    ("", "Use publishing default"),
    ("fa", "Legacy names and automatic matching"),
    ("fas", "Font Awesome Solid"),
    ("far", "Font Awesome Regular"),
    ("fab", "Font Awesome Brands"),
    ("fi", "Foundation Icons"),
    ("pf", "PaymentFont"),
];

// Dictionary identifiers that load with text-hyphen 1.5 on the publishing Ruby.
const HYPHENATION_DICTIONARIES: &[(&str, &str)] = &[
    ("eu", "Basque"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en_uk", "English (United Kingdom)"),
    ("en_us", "English (United States)"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("de1", "German (reformed spelling)"),
    ("de2", "German (traditional spelling)"),
    ("hu", "Hungarian"),
    ("hu1", "Hungarian (hu1)"),
    ("is", "Icelandic"),
    ("id", "Indonesian"),
    ("ia", "Interlingua"),
    ("ga", "Irish"),
    ("it", "Italian"),
    ("la", "Latin"),
    ("lt", "Lithuanian"),
    ("ms", "Malay"),
    ("mn", "Mongolian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("hsb", "Upper Sorbian"),
];

const PDF_OPEN_MODES: [(&str, &str); 8] = [
    ("", "Use publishing default"),
    ("outline", "Bookmark sidebar"),
    ("none", "Page only"),
    ("thumbs", "Thumbnails"),
    ("fullscreen", "Full screen"),
    ("fullscreen outline", "Full screen, then bookmarks"),
    ("fullscreen none", "Full screen, then page only"),
    ("fullscreen thumbs", "Full screen, then thumbnails"),
];

const ARTWORK: [(&str, &str); 6] = [
    ("title-logo-image", "Title page logo"),
    ("title-page-background-image", "Title page background"),
    ("page-background-image", "Page background"),
    ("page-background-image-recto", "Right-hand page background"),
    ("page-background-image-verso", "Left-hand page background"),
    ("page-foreground-image", "Page foreground"),
];

pub(crate) fn missing_artwork(diagnostic: &str) -> impl Iterator<Item = (usize, &'static str)> {
    ARTWORK
        .into_iter()
        .enumerate()
        .skip(1)
        .filter_map(move |(index, (attribute, label))| {
            let warning = format!(
                "WARNING: {} not found or readable: ",
                attribute.replace('-', " ")
            );
            diagnostic
                .lines()
                .any(|line| line.contains(&warning))
                .then_some((index, label))
        })
}

const LOGO_ALIGN: [(&str, &str); 3] = [("left", "Left"), ("center", "Center"), ("right", "Right")];
const ARTWORK_PAGE_LAYOUT: &str = r"\{page-layout}";
const ARTWORK_POSITIONS: [(&str, &str); 9] = [
    ("left top", "Top left"),
    ("top", "Top center"),
    ("right top", "Top right"),
    ("left", "Center left"),
    ("center", "Center"),
    ("right", "Center right"),
    ("left bottom", "Bottom left"),
    ("bottom", "Bottom center"),
    ("right bottom", "Bottom right"),
];
const ARTWORK_FIT: [(&str, &str); 5] = [
    ("contain", "Fit within the page"),
    ("cover", "Cover the page"),
    ("fill", "Stretch to fill the page"),
    ("none", "Use intrinsic size or the width below"),
    ("scale-down", "Shrink to fit if needed"),
];
const LOGO_TOP_UNITS: [(&str, &str); 8] = [
    ("", "Points (default)"),
    ("pt", "Points (pt)"),
    ("in", "Inches (in)"),
    ("cm", "Centimeters (cm)"),
    ("mm", "Millimeters (mm)"),
    ("px", "Pixels (px)"),
    ("%", "Percent of content height"),
    ("vh", "Percent of page height"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TitlePage {
    #[default]
    Default,
    Dedicated,
    HideTitle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum PdfChoice {
    #[default]
    Default,
    // Keep an imported value or explicit unset even when the chooser has no
    // corresponding standard Asciidoctor PDF option.
    Authored(Option<String>),
    Resolved {
        authored: String,
        visible: String,
    },
    Invalid,
}

impl PdfChoice {
    fn choice(&self, choices: &[(&str, &str)]) -> &str {
        match self {
            Self::Default => "",
            Self::Authored(Some(value)) if Self::supported(value, choices) => value,
            Self::Authored(_) | Self::Resolved { .. } | Self::Invalid => "saved",
        }
    }

    fn supported(value: &str, choices: &[(&str, &str)]) -> bool {
        !value.is_empty() && choices.iter().any(|&(option, _)| option == value)
    }

    fn selected(value: String, choices: &[(&str, &str)]) -> Option<Self> {
        if value.is_empty() {
            Some(Self::Default)
        } else {
            Self::supported(&value, choices).then_some(Self::Authored(Some(value)))
        }
    }

    fn declaration(&self, choices: &[(&str, &str)]) -> Option<AttributeChange<'_>> {
        match self {
            Self::Default => Some(AttributeChange::Clear),
            Self::Authored(Some(value)) if Self::supported(value, choices) => {
                Some(AttributeChange::Set(value))
            }
            Self::Authored(_) | Self::Resolved { .. } | Self::Invalid => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PdfFlag {
    #[default]
    Default,
    Enabled,
    Disabled,
}

impl PdfFlag {
    fn declaration(self) -> AttributeChange<'static> {
        match self {
            Self::Default => AttributeChange::Clear,
            Self::Enabled => AttributeChange::Set(""),
            Self::Disabled => AttributeChange::Unset,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum LineBreakingSetting {
    #[default]
    Inherit,
    Disabled,
    Value(String),
}

impl LineBreakingSetting {
    fn from_choice(field: LineBreakingField, value: String) -> Option<Self> {
        match value.as_str() {
            "" => Some(Self::Inherit),
            "off" => Some(Self::Disabled),
            "language" if field == LineBreakingField::Hyphens => Some(Self::Value(String::new())),
            _ if field.supports(&value) => Some(Self::Value(value)),
            _ => None,
        }
    }

    fn choice(&self, field: LineBreakingField) -> &str {
        match self {
            Self::Inherit => "",
            Self::Disabled => "off",
            Self::Value(value) if field == LineBreakingField::Hyphens && value.is_empty() => {
                "language"
            }
            Self::Value(value) if field.supports(value) => value,
            Self::Value(_) => "saved",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineBreakingField {
    Scripts,
    Hyphens,
}

impl LineBreakingField {
    fn attribute(self) -> &'static str {
        match self {
            Self::Scripts => "scripts",
            Self::Hyphens => "hyphens",
        }
    }

    fn supports(self, value: &str) -> bool {
        match self {
            Self::Scripts => value == "cjk",
            Self::Hyphens => HYPHENATION_DICTIONARIES
                .iter()
                .any(|&(code, _)| code == value),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Cover {
    #[default]
    Template,
    Image {
        artwork: ArtworkImage,
        requested_page: Option<String>,
    },
    Blank,
    Omit,
}

impl Cover {
    fn from_attribute(value: Option<&str>) -> Self {
        match value {
            None => Self::Template,
            Some("") => Self::Blank,
            Some("~" | "none") => Self::Omit,
            Some(target) => Self::image(target),
        }
    }

    fn image(source: &str) -> Self {
        Self::Image {
            artwork: ArtworkImage::read(source),
            requested_page: None,
        }
    }

    fn artwork(&self) -> Option<&ArtworkImage> {
        match self {
            Self::Image { artwork, .. } => Some(artwork),
            _ => None,
        }
    }

    fn set_target(&mut self, value: String) {
        if let Self::Image {
            artwork,
            requested_page,
        } = self
        {
            let pasted = ArtworkImage::read(&value);
            if pasted.macro_options.is_some() {
                *artwork = pasted;
                *requested_page = None;
            } else {
                artwork.target = value;
                if !artwork.is_pdf() {
                    *requested_page = None;
                }
            }
        }
    }

    fn set_project_target(&mut self, file: String) -> Result<(), String> {
        let Self::Image {
            artwork,
            requested_page,
        } = self
        else {
            return Err("Choose Image or PDF for the cover first.".into());
        };
        let mut selected = artwork.with_project_target(file)?;
        if !selected.is_pdf() {
            selected.set_option("page", "")?;
            *requested_page = None;
        }
        *artwork = selected;
        Ok(())
    }

    fn set_embedded_pdf(&mut self, data_url: &str) -> Result<(), String> {
        let invalid = || "Choose a PDF file for the cover.".to_string();
        let Self::Image { artwork, .. } = self else {
            return Err(invalid());
        };
        artwork.set_pdf_target(data_url).ok_or_else(invalid)
    }

    fn set_embedded_image(&mut self, data: String) -> Result<(), String> {
        let Self::Image {
            artwork,
            requested_page,
        } = self
        else {
            return Err("Choose Image or PDF for the cover first.".into());
        };
        *artwork = artwork.with_embedded_image(data)?;
        *requested_page = None;
        Ok(())
    }

    fn update(&mut self, before: &Self, candidate: &mut String, name: &str) -> Result<(), String> {
        if let Self::Image {
            artwork,
            requested_page,
        } = self
        {
            if artwork.macro_options.is_none() {
                artwork.target = artwork.target.trim().into();
            }
            if let Some(page) = requested_page.take() {
                if !artwork.is_pdf() || !page.is_empty() && !valid_cover_page(&page) {
                    return Err("Enter a positive page number for the cover PDF.".into());
                }
                artwork.set_option("page", &page)?;
            }
        }
        if self == before {
            return Ok(());
        }
        let declaration = match self {
            Self::Template => AttributeChange::Clear,
            Self::Blank => AttributeChange::Set(""),
            Self::Omit => AttributeChange::Set("none"),
            Self::Image { artwork, .. } => {
                if matches!(artwork.target.trim(), "" | "~" | "none")
                    || artwork.target.contains(['\n', '\r'])
                    || artwork.macro_options.is_some() && artwork.target.contains(['[', ']'])
                {
                    return Err("Enter a path to the cover image or PDF.".into());
                }
                if !artwork.is_pdf() {
                    artwork.validate_layout(before.artwork(), false)?;
                }
                return change(
                    candidate,
                    name,
                    AttributeChange::Set(&artwork.to_attribute()),
                );
            }
        };
        change(candidate, name, declaration)
    }
}

fn valid_cover_page(value: &str) -> bool {
    value.bytes().all(|byte| byte.is_ascii_digit())
        && value.parse::<u32>().is_ok_and(|page| page > 0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PublishingLayout {
    book: bool,
    pub(crate) title_page: TitlePage,
    front_cover: Cover,
    back_cover: Cover,
    pub(crate) page_numbers: bool,
    pub(crate) running_header: bool,
    pub(crate) running_footer: bool,
    pub(crate) folio_placement: String,
    pub(crate) margins: String,
    pub(crate) rotated_margins: String,
    output_mode: PdfChoice,
    pdf_version: PdfChoice,
    text_alignment: PdfChoice,
    index_references: PdfChoice,
    xref_style: PdfChoice,
    xref_names: [LabelOverride; XREF_PREFIXES.len()],
    contents_page_digits: PdfChoice,
    link_addresses: PdfFlag,
    link_prefixes: PdfFlag,
    pdf_compression: PdfFlag,
    pdf_reproducibility: PdfFlag,
    pdf_metadata: [Option<String>; PDF_METADATA.len()],
    footnotes_title: Option<String>,
    caption_labels: [LabelOverride; CAPTION_SPECS.len()],
    icon_display: IconDisplay,
    font_icon_set: PdfChoice,
    icon_folder: PdfChoice,
    icon_file_type: PdfChoice,
    admonition_captions: [LabelOverride; ADMONITION_CAPTIONS.len()],
    starting_numbers: [PdfChoice; NumberedItem::ALL.len()],
    appendix_number: PdfChoice,
    autofit_verbatim: bool,
    scripts: LineBreakingSetting,
    hyphens: LineBreakingSetting,
    navigation: PdfNavigation,
    running_fields: Vec<RunningField>,
    artwork: [Option<ArtworkImage>; ARTWORK.len()],
    artwork_pages: [Option<String>; ARTWORK.len()],
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RunningField {
    name: String,
    value: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ArtworkImage {
    target: String,
    macro_options: Option<String>,
    double_colon: bool,
}

impl ArtworkImage {
    fn read(value: &str) -> Self {
        if let Some((target, options)) = value
            .strip_prefix("image:")
            .and_then(|macro_text| macro_text.strip_suffix(']'))
            .and_then(|macro_text| macro_text.split_once('['))
        {
            let double_colon = target.starts_with(':');
            return Self {
                target: target.strip_prefix(':').unwrap_or(target).into(),
                macro_options: Some(options.into()),
                double_colon,
            };
        }
        Self {
            target: value.into(),
            macro_options: None,
            double_colon: false,
        }
    }

    fn embedded(&self) -> bool {
        self.target.starts_with("data:image/")
    }

    fn set_pdf_target(&mut self, data_url: &str) -> Option<()> {
        let (_, data) = data_url.strip_prefix("data:")?.split_once(";base64,")?;
        if !data.starts_with("JVBERi0") {
            return None;
        }
        // Asciidoctor PDF accepts embedded artwork through an image/pdf URI.
        self.target = format!("data:image/pdf;base64,{data}");
        self.macro_options.get_or_insert_with(String::new);
        Some(())
    }

    fn with_embedded_image(&self, data: String) -> Result<Self, String> {
        let mime = data
            .strip_prefix("data:image/")
            .and_then(|value| value.split_once(";base64,"))
            .map(|(format, _)| format)
            .filter(|&format| !format.is_empty() && format != "pdf")
            .ok_or("Choose an image file.")?;
        let image_format = if mime == "svg+xml" { "svg" } else { mime };
        let declared = self.option("format");
        let declared = if declared == "jpg" { "jpeg" } else { &declared };
        let clear_format = !declared.is_empty() && declared != image_format;
        let mut selected = self.clone();
        selected.target = data;
        selected.macro_options.get_or_insert_with(String::new);
        selected.set_option("page", "")?;
        if clear_format {
            selected.set_option("format", "")?;
        }
        Ok(selected)
    }

    fn with_project_target(&self, file: String) -> Result<Self, String> {
        let extension = file
            .rsplit_once('.')
            .map_or_else(String::new, |(_, extension)| extension.to_ascii_lowercase());
        let mut selected = self.clone();
        selected.target = if selected.macro_options.is_some() {
            // Artwork macros use imagesdir. Project choices are already
            // relative to the owning document.
            format!("{{docdir}}/{file}")
        } else {
            file
        };
        let format = selected.option("format");
        if !format.is_empty() && format != extension {
            selected.set_option("format", "")?;
        }
        Ok(selected)
    }

    fn to_attribute(&self) -> String {
        self.macro_options.as_ref().map_or_else(
            || self.target.clone(),
            |options| {
                let prefix = if self.double_colon {
                    "image::"
                } else {
                    "image:"
                };
                format!("{prefix}{}[{options}]", self.target)
            },
        )
    }

    fn option(&self, name: &str) -> String {
        self.macro_options
            .as_deref()
            .and_then(|options| AttrFields::parse(options).ok())
            .and_then(|options| options.named(name).map(str::to_owned))
            .unwrap_or_default()
    }

    fn set_option(&mut self, name: &str, value: &str) -> Result<(), String> {
        let mut options = AttrFields::parse(self.macro_options.as_deref().unwrap_or_default())?;
        let clears_float =
            name == "align" && matches!(options.named("float"), Some("left" | "right"));
        if options.named(name).unwrap_or_default() == value && !clears_float {
            return Ok(());
        }
        if self.macro_options.is_none()
            && self.target.starts_with('{')
            && !self.target.starts_with("{docdir}/")
        {
            return Err("Choose an explicit artwork path before changing placement for an attribute-based path.".into());
        }
        if self.macro_options.is_none()
            && !self.target.starts_with(['/', '\\', '{'])
            && !self
                .target
                .split('/')
                .next()
                .is_some_and(|first| first.contains(':'))
        {
            // Bare artwork paths use the document directory, whereas image
            // macros normally use imagesdir. Keep the original asset when
            // adding the first layout option.
            self.target.insert_str(0, "{docdir}/");
        }
        if clears_float {
            options.set("float", None, "");
        }
        options.set(name, None, value);
        self.macro_options = Some(options.finish());
        Ok(())
    }

    fn format_is(&self, wanted: &str) -> bool {
        self.option("format").eq_ignore_ascii_case(wanted)
            || self.target.starts_with(&format!("data:image/{wanted}"))
            || self
                .target
                .split(['?', '#'])
                .next()
                .and_then(|path| path.rsplit_once('.'))
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case(wanted))
    }

    fn is_pdf(&self) -> bool {
        if self.target.starts_with("data:image/pdf;base64,") {
            return true;
        }
        let format = self.option("format");
        if format.is_empty() {
            self.format_is("pdf")
        } else {
            format == "pdf"
        }
    }

    fn is_hidden(&self) -> bool {
        self.macro_options.is_none() && self.target == "none"
    }

    fn layout_files(&self) -> Option<[String; 2]> {
        let target = self
            .target
            .strip_prefix("{docdir}/")
            .unwrap_or(&self.target);
        let (before, after) = target.split_once(ARTWORK_PAGE_LAYOUT)?;
        Some([
            format!("{before}portrait{after}"),
            format!("{before}landscape{after}"),
        ])
    }

    fn has_image_layout(&self) -> bool {
        !matches!(self.target.trim(), "" | "none" | "~") && !self.is_pdf()
    }

    fn validate_layout(&self, before: Option<&Self>, logo: bool) -> Result<(), String> {
        let changed = |name| {
            let value = self.option(name);
            (value != before.map_or_else(String::new, |image| image.option(name))).then_some(value)
        };
        if let Some(width) = changed("pdfwidth")
            && !valid_artwork_measurement(&width, PDF_WIDTH_UNITS, false, |unit| {
                logo || !matches!(unit, "iw" | "vw")
            })
        {
            return Err(
                "Enter a positive PDF width using a unit available for this artwork.".into(),
            );
        }
        if logo {
            if let Some(top) = changed("top")
                && !valid_artwork_measurement(&top, &LOGO_TOP_UNITS, true, |_| true)
            {
                return Err("Enter a nonnegative logo offset using the selected units.".into());
            }
        } else if changed("fit").as_deref() == Some("fill") && self.format_is("svg") {
            return Err("Choose a proportional fit for SVG artwork.".into());
        }
        Ok(())
    }
}

fn valid_artwork_measurement(
    value: &str,
    units: &[(&str, &str)],
    allow_zero: bool,
    allowed: impl Fn(&str) -> bool,
) -> bool {
    if value.is_empty() {
        return true;
    }
    let (number, unit) = crate::source::split_print_width(value);
    units.iter().any(|(choice, _)| unit == *choice)
        && allowed(unit)
        && number
            .parse::<f64>()
            .is_ok_and(|amount| amount.is_finite() && (amount > 0.0 || allow_zero && amount == 0.0))
}

fn layout_artwork_target(portrait: &str, landscape: &str) -> Option<String> {
    if portrait.contains(['{', '}', '[', ']', '\\', '\n', '\r']) {
        return None;
    }
    portrait
        .match_indices("portrait")
        .find_map(|(start, keyword)| {
            let before = &portrait[..start];
            let after = &portrait[start + keyword.len()..];
            (landscape == format!("{before}landscape{after}"))
                .then(|| format!("{before}{ARTWORK_PAGE_LAYOUT}{after}"))
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PdfNavigation {
    bookmarks: bool,
    document_bookmark: bool,
    label: String,
    depth: String,
    expanded: String,
    open_mode: String,
}

impl Default for PdfNavigation {
    fn default() -> Self {
        Self {
            bookmarks: true,
            document_bookmark: true,
            label: String::new(),
            depth: String::new(),
            expanded: String::new(),
            open_mode: String::new(),
        }
    }
}

impl Default for PublishingLayout {
    fn default() -> Self {
        Self {
            book: false,
            title_page: TitlePage::Default,
            front_cover: Cover::Template,
            back_cover: Cover::Template,
            page_numbers: true,
            running_header: true,
            running_footer: true,
            folio_placement: String::new(),
            margins: String::new(),
            rotated_margins: String::new(),
            output_mode: PdfChoice::default(),
            pdf_version: PdfChoice::default(),
            text_alignment: PdfChoice::default(),
            index_references: PdfChoice::default(),
            xref_style: PdfChoice::default(),
            xref_names: Default::default(),
            contents_page_digits: PdfChoice::default(),
            link_addresses: PdfFlag::default(),
            link_prefixes: PdfFlag::default(),
            pdf_compression: PdfFlag::default(),
            pdf_reproducibility: PdfFlag::default(),
            pdf_metadata: Default::default(),
            footnotes_title: None,
            caption_labels: Default::default(),
            icon_display: IconDisplay::Default,
            font_icon_set: PdfChoice::Default,
            icon_folder: PdfChoice::Default,
            icon_file_type: PdfChoice::Default,
            admonition_captions: Default::default(),
            starting_numbers: Default::default(),
            appendix_number: PdfChoice::default(),
            autofit_verbatim: false,
            scripts: LineBreakingSetting::default(),
            hyphens: LineBreakingSetting::default(),
            navigation: PdfNavigation::default(),
            running_fields: Vec::new(),
            artwork: Default::default(),
            artwork_pages: Default::default(),
        }
    }
}

#[cfg(test)]
fn read(source: &str) -> PublishingLayout {
    read_with_running_fields(source, &[])
}

pub(crate) fn valid_running_field(name: &str) -> bool {
    !matches!(
        name,
        "media"
            | "pdf-version"
            | "text-align"
            | "index-pagenum-sequence-style"
            | "xrefstyle"
            | "toc-max-pagenum-digits"
            | "show-link-uri"
            | "hide-uri-scheme"
            | "compress"
            | "reproducible"
            | "footnotes-title"
            | "icons"
            | "icon-set"
            | "iconsdir"
            | "icontype"
            | "appendix-number"
            | "autofit-option"
            | "scripts"
            | "hyphens"
            | "outline"
            | "outline-title"
            | "outlinelevels"
            | "pdf-page-mode"
    ) && !PDF_METADATA.iter().any(|&(attribute, _)| name == attribute)
        && !CAPTION_SPECS.iter().any(|spec| name == spec.attribute)
        && !ADMONITION_CAPTIONS
            .iter()
            .any(|&(attribute, _)| name == attribute)
        && !XREF_PREFIXES
            .iter()
            .any(|&(attribute, _, _)| name == attribute)
        && !NumberedItem::ALL
            .into_iter()
            .any(|item| name == item.attribute())
        && name.starts_with(|character: char| character.is_ascii_lowercase() || character == '_')
        && name.bytes().any(|byte| byte.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

pub(crate) fn read_with_running_fields(source: &str, names: &[String]) -> PublishingLayout {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    let attributes = document_settings::list_attributes_in(&document, source);
    let mut pdf_metadata = [const { None }; PDF_METADATA.len()];
    for entry in document.header().attributes() {
        if let Some(index) = PDF_METADATA
            .iter()
            .position(|&(attribute, _)| entry.name().data().eq_ignore_ascii_case(attribute))
        {
            let text = match entry.value() {
                InterpretedValue::Value(value) => pdf_metadata_text(value),
                InterpretedValue::Set | InterpretedValue::Unset => String::new(),
            };
            pdf_metadata[index] = Some(text);
        }
    }
    let attribute = |name: &str| {
        attributes
            .iter()
            .rev()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    };
    let value = |name: &str| attribute(name).and_then(|entry| entry.value.as_deref());
    let header_entry = |name: &str| {
        document
            .header()
            .attributes()
            .filter(|field| field.name().data().eq_ignore_ascii_case(name))
            .last()
    };
    let interpreted = |name| {
        header_entry(name).and_then(|field| match field.value() {
            InterpretedValue::Value(value) => Some(value.as_str()),
            _ => None,
        })
    };
    let interpreted_choice = |name, visible: Option<&str>| {
        attribute(name).map_or(PdfChoice::Default, |entry| {
            match (entry.value.as_deref(), visible) {
                (Some(authored), Some(visible)) if authored != visible => PdfChoice::Resolved {
                    authored: authored.into(),
                    visible: visible.into(),
                },
                _ => PdfChoice::Authored(entry.value.clone()),
            }
        })
    };
    let flag = |name: &str| match attribute(name) {
        None => PdfFlag::Default,
        Some(entry) if entry.value.is_some() => PdfFlag::Enabled,
        Some(_) => PdfFlag::Disabled,
    };
    let line_breaking = |field: LineBreakingField| match attribute(field.attribute()) {
        None => LineBreakingSetting::Inherit,
        Some(entry) => match &entry.value {
            Some(value) => LineBreakingSetting::Value(value.clone()),
            None => LineBreakingSetting::Disabled,
        },
    };
    let margins = |name| {
        let value = value(name).unwrap_or_default();
        margin_values(value).map_or_else(|| value.into(), |values| values.join(" "))
    };
    let read_label = |name| {
        header_entry(name).map_or(LabelOverride::Default, |entry| match entry.value() {
            InterpretedValue::Value(value) => LabelOverride::Label(pdf_caption_text(value)),
            InterpretedValue::Set => LabelOverride::Label(String::new()),
            InterpretedValue::Unset => LabelOverride::Disabled,
        })
    };
    let outline_levels = interpreted("outlinelevels").unwrap_or_default();
    let (depth, expanded) = outline_levels
        .split_once(':')
        .unwrap_or((outline_levels, ""));
    PublishingLayout {
        book: interpreted("doctype") == Some("book"),
        title_page: if value("notitle").is_some() {
            TitlePage::HideTitle
        } else if value("title-page").is_some() {
            TitlePage::Dedicated
        } else {
            TitlePage::Default
        },
        front_cover: Cover::from_attribute(value("front-cover-image")),
        back_cover: Cover::from_attribute(value("back-cover-image")),
        page_numbers: attribute("pagenums").is_none_or(|entry| entry.value.is_some()),
        running_header: value("noheader").is_none(),
        running_footer: value("nofooter").is_none(),
        folio_placement: value("pdf-folio-placement").unwrap_or_default().into(),
        margins: margins("pdf-page-margin"),
        rotated_margins: margins("pdf-page-margin-rotated"),
        output_mode: attribute("media").map_or(PdfChoice::Default, |entry| {
            PdfChoice::Authored(entry.value.clone())
        }),
        pdf_version: interpreted_choice(
            "pdf-version",
            interpreted("pdf-version").filter(|value| PdfChoice::supported(value, &PDF_VERSIONS)),
        ),
        text_alignment: attribute("text-align").map_or(PdfChoice::Default, |entry| {
            PdfChoice::Authored(entry.value.clone())
        }),
        index_references: attribute("index-pagenum-sequence-style")
            .map_or(PdfChoice::Default, |entry| {
                PdfChoice::Authored(entry.value.clone())
            }),
        xref_style: interpreted_choice(
            "xrefstyle",
            interpreted("xrefstyle")
                .filter(|value| PdfChoice::supported(value, &XREF_LABEL_STYLES)),
        ),
        xref_names: XREF_PREFIXES.map(|(attribute, _, _)| read_label(attribute)),
        contents_page_digits: attribute("toc-max-pagenum-digits")
            .map_or(PdfChoice::Default, |entry| {
                PdfChoice::Authored(entry.value.clone())
            }),
        link_addresses: flag("show-link-uri"),
        link_prefixes: flag("hide-uri-scheme"),
        pdf_compression: flag("compress"),
        pdf_reproducibility: flag("reproducible"),
        pdf_metadata,
        footnotes_title: header_entry("footnotes-title").map(|entry| match entry.value() {
            InterpretedValue::Value(value) => pdf_caption_text(value),
            InterpretedValue::Set | InterpretedValue::Unset => String::new(),
        }),
        caption_labels: CAPTION_SPECS.map(|spec| read_label(spec.attribute)),
        icon_display: header_entry("icons").map_or(IconDisplay::Default, |entry| {
            match entry.value() {
                InterpretedValue::Unset => IconDisplay::Text,
                InterpretedValue::Value(value) if value == "font" => IconDisplay::Font,
                _ => IconDisplay::Images,
            }
        }),
        font_icon_set: interpreted_choice("icon-set", interpreted("icon-set")),
        icon_folder: interpreted_choice("iconsdir", interpreted("iconsdir")),
        icon_file_type: interpreted_choice("icontype", interpreted("icontype")),
        admonition_captions: ADMONITION_CAPTIONS.map(|(attribute, _)| read_label(attribute)),
        starting_numbers: NumberedItem::ALL.map(|item| {
            let name = item.attribute();
            interpreted_choice(
                name,
                interpreted(name).filter(|value| whole_sequence_number(value).is_some()),
            )
        }),
        appendix_number: interpreted_choice(
            "appendix-number",
            interpreted("appendix-number").filter(|value| next_appendix_letter(value).is_some()),
        ),
        autofit_verbatim: value("autofit-option").is_some(),
        scripts: line_breaking(LineBreakingField::Scripts),
        hyphens: line_breaking(LineBreakingField::Hyphens),
        navigation: PdfNavigation {
            bookmarks: attribute("outline").is_none_or(|entry| entry.value.is_some()),
            document_bookmark: attribute("outline-title").is_none_or(|entry| entry.value.is_some()),
            label: interpreted("outline-title").map_or_else(String::new, pdf_metadata_text),
            depth: depth.into(),
            expanded: expanded.into(),
            open_mode: interpreted("pdf-page-mode").unwrap_or_default().into(),
        },
        running_fields: names
            .iter()
            .filter(|name| valid_running_field(name))
            .map(|name| RunningField {
                name: name.clone(),
                value: value(name).map(str::to_owned),
            })
            .collect(),
        artwork: ARTWORK.map(|(attribute, _)| value(attribute).map(ArtworkImage::read)),
        artwork_pages: Default::default(),
    }
}

pub(crate) fn apply(source: &str, requested: &PublishingLayout) -> Result<String, String> {
    let names = requested
        .running_fields
        .iter()
        .map(|field| field.name.clone())
        .collect::<Vec<_>>();
    let current = read_with_running_fields(source, &names);
    let mut desired = requested.clone();
    let mut candidate = source.to_string();

    if desired.title_page != current.title_page {
        let declaration = |enabled| {
            if enabled {
                AttributeChange::Set("")
            } else {
                AttributeChange::Clear
            }
        };
        change(
            &mut candidate,
            "title-page",
            declaration(desired.title_page == TitlePage::Dedicated),
        )?;
        change(
            &mut candidate,
            "notitle",
            declaration(desired.title_page == TitlePage::HideTitle),
        )?;
    }
    if desired.page_numbers != current.page_numbers {
        change(
            &mut candidate,
            "pagenums",
            if desired.page_numbers {
                AttributeChange::Clear
            } else {
                AttributeChange::Unset
            },
        )?;
    }
    for (name, visible, was_visible) in [
        ("noheader", desired.running_header, current.running_header),
        ("nofooter", desired.running_footer, current.running_footer),
    ] {
        if visible != was_visible {
            let declaration = if visible {
                AttributeChange::Clear
            } else {
                AttributeChange::Set("")
            };
            change(&mut candidate, name, declaration)?;
        }
    }
    if desired.folio_placement != current.folio_placement {
        let value = desired.folio_placement.as_str();
        if !FOLIO_PLACEMENTS.iter().any(|&(option, _)| option == value) {
            return Err("Choose one of the folio placement options.".into());
        }
        let declaration = if value.is_empty() {
            AttributeChange::Clear
        } else {
            AttributeChange::Set(value)
        };
        change(&mut candidate, "pdf-folio-placement", declaration)?;
    }
    for (name, requested, current, choices, message) in [
        (
            "media",
            &desired.output_mode,
            &current.output_mode,
            PDF_OUTPUT_MODES.as_slice(),
            "Choose one of the PDF output modes.",
        ),
        (
            "pdf-version",
            &desired.pdf_version,
            &current.pdf_version,
            PDF_VERSIONS.as_slice(),
            "Choose one of the PDF versions supported by the publisher.",
        ),
        (
            "text-align",
            &desired.text_alignment,
            &current.text_alignment,
            PDF_TEXT_ALIGNMENTS.as_slice(),
            "Choose one of the PDF text alignments.",
        ),
        (
            "index-pagenum-sequence-style",
            &desired.index_references,
            &current.index_references,
            PDF_INDEX_REFERENCES.as_slice(),
            "Choose one of the screen PDF index reference styles.",
        ),
        (
            "xrefstyle",
            &desired.xref_style,
            &current.xref_style,
            XREF_LABEL_STYLES.as_slice(),
            "Choose one of the cross-reference label styles.",
        ),
    ] {
        if requested != current {
            let declaration = requested.declaration(choices).ok_or(message)?;
            change(&mut candidate, name, declaration)?;
        }
    }
    if desired.contents_page_digits != current.contents_page_digits {
        let declaration = match &desired.contents_page_digits {
            PdfChoice::Default => AttributeChange::Clear,
            choice => AttributeChange::Set(contents_page_digits(choice).ok_or(
                "Enter a whole number between 0 and 65,535 for PDF contents page-number digits.",
            )?),
        };
        change(&mut candidate, "toc-max-pagenum-digits", declaration)?;
    }
    for (name, requested, current) in [
        (
            "show-link-uri",
            desired.link_addresses,
            current.link_addresses,
        ),
        (
            "hide-uri-scheme",
            desired.link_prefixes,
            current.link_prefixes,
        ),
        ("compress", desired.pdf_compression, current.pdf_compression),
        (
            "reproducible",
            desired.pdf_reproducibility,
            current.pdf_reproducibility,
        ),
    ] {
        if requested != current {
            change(&mut candidate, name, requested.declaration())?;
        }
    }
    if desired.autofit_verbatim != current.autofit_verbatim {
        let declaration = if desired.autofit_verbatim {
            AttributeChange::Set("")
        } else {
            AttributeChange::Clear
        };
        change(&mut candidate, "autofit-option", declaration)?;
    }
    for (field, requested, current) in [
        (
            LineBreakingField::Scripts,
            &desired.scripts,
            &current.scripts,
        ),
        (
            LineBreakingField::Hyphens,
            &desired.hyphens,
            &current.hyphens,
        ),
    ] {
        if requested != current {
            let declaration = match requested {
                LineBreakingSetting::Inherit => AttributeChange::Clear,
                LineBreakingSetting::Disabled => AttributeChange::Unset,
                LineBreakingSetting::Value(value)
                    if field == LineBreakingField::Hyphens && value.is_empty() =>
                {
                    validate_document_dictionary(&candidate)?;
                    AttributeChange::Set("")
                }
                LineBreakingSetting::Value(value) if field.supports(value) => {
                    AttributeChange::Set(value)
                }
                _ => return Err("Choose one of the PDF line-breaking options.".into()),
            };
            change(&mut candidate, field.attribute(), declaration)?;
        }
    }
    for (name, requested, current) in [
        (
            "front-cover-image",
            &mut desired.front_cover,
            &current.front_cover,
        ),
        (
            "back-cover-image",
            &mut desired.back_cover,
            &current.back_cover,
        ),
    ] {
        requested.update(current, &mut candidate, name)?;
    }
    update_margins(
        &mut candidate,
        "pdf-page-margin",
        &mut desired.margins,
        &current.margins,
    )?;
    update_margins(
        &mut candidate,
        "pdf-page-margin-rotated",
        &mut desired.rotated_margins,
        &current.rotated_margins,
    )?;
    update_navigation(&mut candidate, &mut desired.navigation, &current.navigation)?;
    for (field, previous) in desired
        .running_fields
        .iter_mut()
        .zip(&current.running_fields)
    {
        if field != previous {
            if let Some(value) = &mut field.value {
                *value = value.trim().into();
            }
            let declaration = field
                .value
                .as_deref()
                .map_or(AttributeChange::Clear, AttributeChange::Set);
            change(&mut candidate, &field.name, declaration)?;
        }
    }

    for (index, (attribute, _)) in ARTWORK.iter().enumerate() {
        let item = &mut desired.artwork[index];
        if let Some(page) = desired.artwork_pages[index].take()
            && let Some(image) = item.as_mut().filter(|image| image.is_pdf())
        {
            if !page.is_empty() && !valid_cover_page(&page) {
                return Err("Enter a positive page number for the background PDF.".into());
            }
            image.set_option("page", &page)?;
        }
        if *item == current.artwork[index] {
            continue;
        }
        if let Some(image) = item {
            image.target = image.target.trim().into();
            if image.embedded() {
                image.macro_options.get_or_insert_with(String::new);
            }
            if image.target.contains(['\n', '\r'])
                || image.macro_options.is_some() && image.target.contains(['[', ']'])
            {
                return Err(
                    "Choose an image or enter a path supported by the artwork setting.".into(),
                );
            }
            image.validate_layout(current.artwork[index].as_ref(), index == 0)?;
        }
        let value = item.as_ref().map(ArtworkImage::to_attribute);
        change(
            &mut candidate,
            attribute,
            value
                .as_deref()
                .map_or(AttributeChange::Clear, AttributeChange::Set),
        )?;
    }
    for (index, (attribute, _)) in PDF_METADATA.into_iter().enumerate() {
        let value = &mut desired.pdf_metadata[index];
        if *value == current.pdf_metadata[index] {
            continue;
        }
        *value = value
            .take()
            .map(compact_metadata)
            .filter(|text| !text.is_empty());
        let literal = value.as_deref().map(document_settings::literal_title);
        change(
            &mut candidate,
            attribute,
            literal
                .as_deref()
                .map_or(AttributeChange::Clear, AttributeChange::Set),
        )?;
    }
    if desired.footnotes_title != current.footnotes_title {
        desired.footnotes_title = desired
            .footnotes_title
            .take()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let literal = desired
            .footnotes_title
            .as_ref()
            .map(|text| format!("pass:specialcharacters[{text}]"));
        change(
            &mut candidate,
            "footnotes-title",
            literal
                .as_deref()
                .map_or(AttributeChange::Clear, AttributeChange::Set),
        )?;
    }
    for (index, spec) in CAPTION_SPECS.into_iter().enumerate() {
        update_label(
            &mut candidate,
            spec.attribute,
            &mut desired.caption_labels[index],
            &current.caption_labels[index],
        )?;
    }
    for (index, (attribute, _, _)) in XREF_PREFIXES.into_iter().enumerate() {
        update_label(
            &mut candidate,
            attribute,
            &mut desired.xref_names[index],
            &current.xref_names[index],
        )?;
    }
    for (index, (attribute, _)) in ADMONITION_CAPTIONS.into_iter().enumerate() {
        update_label(
            &mut candidate,
            attribute,
            &mut desired.admonition_captions[index],
            &current.admonition_captions[index],
        )?;
    }
    if desired.icon_display != current.icon_display {
        let declaration = match desired.icon_display {
            IconDisplay::Default => AttributeChange::Clear,
            IconDisplay::Text => AttributeChange::Unset,
            IconDisplay::Font => AttributeChange::Set("font"),
            IconDisplay::Images => AttributeChange::Set("image"),
        };
        change(&mut candidate, "icons", declaration)?;
    }
    if desired.font_icon_set != current.font_icon_set {
        let declaration = desired
            .font_icon_set
            .declaration(&FONT_ICON_SETS)
            .ok_or("Choose a supported font icon set.")?;
        change(&mut candidate, "icon-set", declaration)?;
    }
    if desired.icon_folder != current.icon_folder {
        let declaration = match &desired.icon_folder {
            PdfChoice::Default => AttributeChange::Clear,
            PdfChoice::Authored(Some(folder)) if folder.contains(' ') => {
                return Err("The configured PDF publisher cannot load image icons from a folder path containing spaces.".into());
            }
            PdfChoice::Authored(Some(folder)) if project_icon_folder(folder) => {
                AttributeChange::Set(folder)
            }
            _ => return Err("Choose an icon folder in the project.".into()),
        };
        change(&mut candidate, "iconsdir", declaration)?;
    }
    if desired.icon_file_type != current.icon_file_type {
        let declaration = desired
            .icon_file_type
            .declaration(&ICON_FILE_TYPES)
            .ok_or("Choose a supported icon file type.")?;
        change(&mut candidate, "icontype", declaration)?;
    }
    for (index, item) in NumberedItem::ALL.into_iter().enumerate() {
        if desired.starting_numbers[index] != current.starting_numbers[index] {
            let declaration = match &desired.starting_numbers[index] {
                PdfChoice::Default => AttributeChange::Clear,
                choice @ PdfChoice::Authored(Some(seed))
                    if first_sequence_number(choice).is_some() =>
                {
                    AttributeChange::Set(seed)
                }
                _ => {
                    return Err(format!(
                        "Enter a positive whole number for the first {}.",
                        item.label()
                    ));
                }
            };
            change(&mut candidate, item.attribute(), declaration)?;
        }
    }
    if desired.appendix_number != current.appendix_number {
        let declaration = match &desired.appendix_number {
            PdfChoice::Default => AttributeChange::Clear,
            PdfChoice::Authored(Some(seed)) if next_appendix_letter(seed).is_some() => {
                AttributeChange::Set(seed)
            }
            _ => {
                return Err(
                    "Use uppercase or lowercase letters for the first appendix label.".into(),
                );
            }
        };
        change(&mut candidate, "appendix-number", declaration)?;
    }
    let updated = read_with_running_fields(&candidate, &names);
    desired.book = updated.book;
    if requested.navigation.label == current.navigation.label
        && requested.navigation.document_bookmark == current.navigation.document_bookmark
    {
        desired
            .navigation
            .label
            .clone_from(&updated.navigation.label);
    }
    if requested.navigation.depth == current.navigation.depth {
        desired
            .navigation
            .depth
            .clone_from(&updated.navigation.depth);
    }
    if requested.navigation.expanded == current.navigation.expanded {
        desired
            .navigation
            .expanded
            .clone_from(&updated.navigation.expanded);
    }
    if requested.navigation.open_mode == current.navigation.open_mode {
        desired
            .navigation
            .open_mode
            .clone_from(&updated.navigation.open_mode);
    }
    if requested.pdf_version == current.pdf_version {
        desired.pdf_version.clone_from(&updated.pdf_version);
    }
    if requested.xref_style == current.xref_style {
        desired.xref_style.clone_from(&updated.xref_style);
    }
    for index in 0..XREF_PREFIXES.len() {
        if requested.xref_names[index] == current.xref_names[index] {
            desired.xref_names[index].clone_from(&updated.xref_names[index]);
        }
    }
    if requested.footnotes_title == current.footnotes_title {
        desired.footnotes_title.clone_from(&updated.footnotes_title);
    }
    if requested.appendix_number == current.appendix_number {
        desired.appendix_number.clone_from(&updated.appendix_number);
    }
    for index in 0..CAPTION_SPECS.len() {
        if requested.caption_labels[index] == current.caption_labels[index] {
            desired.caption_labels[index].clone_from(&updated.caption_labels[index]);
        }
    }
    for index in 0..ADMONITION_CAPTIONS.len() {
        if requested.admonition_captions[index] == current.admonition_captions[index] {
            desired.admonition_captions[index].clone_from(&updated.admonition_captions[index]);
        }
    }
    if requested.icon_display == current.icon_display {
        desired.icon_display = updated.icon_display;
    }
    if requested.font_icon_set == current.font_icon_set {
        desired.font_icon_set.clone_from(&updated.font_icon_set);
    }
    if requested.icon_folder == current.icon_folder {
        desired.icon_folder.clone_from(&updated.icon_folder);
    }
    if requested.icon_file_type == current.icon_file_type {
        desired.icon_file_type.clone_from(&updated.icon_file_type);
    }
    for index in 0..NumberedItem::ALL.len() {
        if requested.starting_numbers[index] == current.starting_numbers[index] {
            desired.starting_numbers[index].clone_from(&updated.starting_numbers[index]);
        }
    }
    for index in 0..PDF_METADATA.len() {
        if requested.pdf_metadata[index] == current.pdf_metadata[index] {
            // An unchanged value may refer to another field edited in this form.
            desired.pdf_metadata[index].clone_from(&updated.pdf_metadata[index]);
        }
    }
    if updated != desired {
        return Err(
            "The document header did not recognize the requested publishing settings.".into(),
        );
    }
    Ok(candidate)
}

fn validate_document_dictionary(source: &str) -> Result<(), String> {
    let document = asciidoc_html5::load_with(source, &crate::render::preview_options());
    if let InterpretedValue::Value(language) = document.attribute_value("lang") {
        let dictionary = language.replace('-', "_").to_ascii_lowercase();
        if !matches!(dictionary.as_str(), "" | "en")
            && !LineBreakingField::Hyphens.supports(&dictionary)
        {
            return Err(format!(
                "Choose a hyphenation dictionary for the document language “{language}”."
            ));
        }
    }
    Ok(())
}

fn compact_metadata(text: impl AsRef<str>) -> String {
    text.as_ref()
        .trim()
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn pdf_caption_text(value: &str) -> String {
    document_settings::plain_text(&PDF_TEXT_TAGS.replace_all(value, ""))
}

fn pdf_metadata_text(value: &str) -> String {
    // Asciidoctor PDF strips tags before decoding entities in document metadata.
    static ENTITIES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"&(?:amp;)?([a-z][a-z]+[0-9]{0,2}|#(?:[0-9]{2,6}|x[0-9a-fA-F]{2,5}));")
            .expect("PDF metadata entities")
    });
    let stripped = PDF_TEXT_TAGS.replace_all(value, "");
    let decoded = ENTITIES.replace_all(&stripped, |entity: &regex::Captures<'_>| {
        if &entity[1] == "nbsp" {
            return " ".to_owned();
        }
        let encoded = format!("&{};", &entity[1]);
        let text = document_settings::plain_text(&encoded);
        if text == encoded { "?".into() } else { text }
    });
    compact_metadata(decoded)
}

fn update_navigation(
    candidate: &mut String,
    desired: &mut PdfNavigation,
    current: &PdfNavigation,
) -> Result<(), String> {
    if desired.depth != current.depth || desired.expanded != current.expanded {
        for (value, previous) in [
            (&mut desired.depth, &current.depth),
            (&mut desired.expanded, &current.expanded),
        ] {
            if value == previous {
                continue;
            }
            *value = value.trim().into();
            if !value.is_empty()
                && (!value.bytes().all(|byte| byte.is_ascii_digit())
                    || value.parse::<u16>().is_err())
            {
                return Err(
                    "Enter a whole number of bookmark levels or leave the field blank.".into(),
                );
            }
        }
        let authored = document_settings::list_attributes(candidate)
            .into_iter()
            .rfind(|entry| entry.name.eq_ignore_ascii_case("outlinelevels"))
            .and_then(|entry| entry.value);
        let authored_fields = authored
            .as_deref()
            .and_then(|value| independent_outline_levels(value, &current.expanded));
        let depth = if desired.depth == current.depth {
            authored_fields.map_or(desired.depth.as_str(), |(depth, _)| depth)
        } else {
            &desired.depth
        };
        let expanded = if desired.expanded == current.expanded {
            authored_fields.map_or(desired.expanded.as_str(), |(_, expanded)| expanded)
        } else {
            &desired.expanded
        };
        let levels = if expanded.is_empty() {
            depth.to_owned()
        } else {
            format!("{depth}:{expanded}")
        };
        let declaration = if levels.is_empty() {
            AttributeChange::Clear
        } else {
            AttributeChange::Set(&levels)
        };
        change(candidate, "outlinelevels", declaration)?;
    }
    if desired.document_bookmark != current.document_bookmark || desired.label != current.label {
        desired.label = compact_metadata(&desired.label);
        let literal = document_settings::literal_title(&desired.label);
        let declaration = if !desired.document_bookmark {
            desired.label.clear();
            AttributeChange::Unset
        } else if desired.label.is_empty() {
            AttributeChange::Clear
        } else {
            AttributeChange::Set(&literal)
        };
        change(candidate, "outline-title", declaration)?;
    }
    if desired.bookmarks != current.bookmarks {
        change(
            candidate,
            "outline",
            if desired.bookmarks {
                AttributeChange::Clear
            } else {
                AttributeChange::Unset
            },
        )?;
    }
    if desired.open_mode != current.open_mode {
        let value = desired.open_mode.as_str();
        if !PDF_OPEN_MODES.iter().any(|&(option, _)| option == value) {
            return Err("Choose one of the PDF opening views.".into());
        }
        change(
            candidate,
            "pdf-page-mode",
            if value.is_empty() {
                AttributeChange::Clear
            } else {
                AttributeChange::Set(value)
            },
        )?;
    }
    Ok(())
}

fn independent_outline_levels<'a>(authored: &'a str, expanded: &str) -> Option<(&'a str, &'a str)> {
    // A reference can supply the entire pair. Only retain a raw component when
    // each authored field is independently identifiable.
    static FIELDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([0-9]*|\{[a-zA-Z0-9_-]+\})(?::([0-9]*|\{[a-zA-Z0-9_-]+\}))?$")
            .expect("independent PDF outline depths")
    });
    if expanded.contains(':') || !expanded.is_empty() && !authored.contains(':') {
        return None;
    }
    let fields = FIELDS.captures(authored)?;
    let depth = fields.get(1)?.as_str();
    let expansion = fields.get(2).map_or("", |value| value.as_str());
    Some((depth, expansion))
}

fn change(candidate: &mut String, name: &str, value: AttributeChange<'_>) -> Result<(), String> {
    *candidate = document_settings::change_attribute(candidate, name, value)?;
    Ok(())
}

fn project_icon_folder(folder: &str) -> bool {
    !folder.is_empty()
        && folder == folder.trim()
        && !folder.starts_with('/')
        && !folder.contains([':', '\\', '{', '}'])
        && !folder.chars().any(char::is_control)
}

fn update_label(
    candidate: &mut String,
    attribute: &str,
    label: &mut LabelOverride,
    previous: &LabelOverride,
) -> Result<(), String> {
    if label == previous {
        return Ok(());
    }
    let literal;
    let declaration = match label {
        LabelOverride::Default => AttributeChange::Clear,
        LabelOverride::Disabled => AttributeChange::Unset,
        LabelOverride::Label(label) => {
            *label = label.trim().into();
            literal = (!label.is_empty()).then(|| format!("pass:specialcharacters[{label}]"));
            AttributeChange::Set(literal.as_deref().unwrap_or_default())
        }
    };
    change(candidate, attribute, declaration)
}

fn update_margins(
    candidate: &mut String,
    name: &str,
    desired: &mut String,
    current: &str,
) -> Result<(), String> {
    if desired == current {
        return Ok(());
    }
    let values = margin_values(desired)
        .ok_or("Enter one to four nonnegative measurements in points, inches, centimetres, or millimetres.")?;
    *desired = values.join(" ");
    if desired == current {
        return Ok(());
    }
    match values.as_slice() {
        [] => change(candidate, name, AttributeChange::Clear),
        [value] => change(candidate, name, AttributeChange::Set(value)),
        _ => change(
            candidate,
            name,
            AttributeChange::Set(&format!("[{}]", values.join(", "))),
        ),
    }
}

fn margin_values(input: &str) -> Option<Vec<String>> {
    if input.contains(['\r', '\n']) {
        return None;
    }
    let input = input.trim();
    if input.is_empty() {
        return Some(Vec::new());
    }
    let input = if let Some(inner) = input.strip_prefix('[') {
        inner.strip_suffix(']')?
    } else {
        input
    };
    let values: Vec<_> = if input.contains(',') {
        input.split(',').map(str::trim).collect()
    } else {
        input.split_whitespace().collect()
    };
    if !(1..=4).contains(&values.len()) {
        return None;
    }
    values
        .into_iter()
        .map(|value| {
            let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            let units = value[number.len()..].to_ascii_lowercase();
            if !matches!(units.as_str(), "" | "pt" | "in" | "cm" | "mm")
                || !number.chars().all(|c| c.is_ascii_digit() || c == '.')
                || !number.parse::<f64>().is_ok_and(f64::is_finite)
            {
                return None;
            }
            Some(format!("{number}{units}"))
        })
        .collect()
}

#[component]
pub(crate) fn PublishingLayoutPanel(
    initial: PublishingLayout,
    apply: Callback<PublishingLayout, Result<(), String>>,
    cancel: Callback<()>,
    project_artwork_owner: Signal<Option<String>>,
    artwork_focus: Option<usize>,
) -> impl IntoView {
    let settings = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    let pending_artwork = RwSignal::new(0_usize);
    let titles = [
        ("default", "Use document default", TitlePage::Default),
        ("dedicated", "Add title page", TitlePage::Dedicated),
        ("hidden", "Hide document title", TitlePage::HideTitle),
    ];
    view! {
        <form class="panel image-panel" aria-label=tr("PDF publishing layout") node_ref=crate::authoring_panel::focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(settings.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>{tr("Title page")}
                <select data-panel-focus=artwork_focus.is_none().then_some("") aria-label=tr("Title page") on:change=move |event| {
                    let value = event_target_value(&event);
                    if let Some((_, _, title)) = titles.iter().find(|(key, _, _)| *key == value) {
                        settings.update(|state| state.title_page = *title);
                    }
                }>
                    {titles.into_iter().map(|(key, label, title)| view! {
                        <option value=key selected=move || settings.with(|state| state.title_page == title)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <CoverFields settings error pending=pending_artwork side=CoverSide::Front project_artwork_owner />
            <CoverFields settings error pending=pending_artwork side=CoverSide::Back project_artwork_owner />
            <h3 class="sheet-group">{tr("Page layout")}</h3>
            <label>{tr("Page margins")}
                <input type="text" aria-label=tr("Page margins") placeholder="1in 0.75in" aria-describedby="publishing-margin-help"
                    prop:value=move || settings.with(|state| state.margins.clone())
                    on:input=move |event| settings.update(|state| state.margins = event_target_value(&event)) />
                <small id="publishing-margin-help">{tr("Use one to four values in top, right, bottom, left order. Leave blank for template margins.")}</small>
            </label>
            <label>{tr("Rotated page margins")}
                <input type="text" aria-label=tr("Rotated page margins") placeholder="0.5in 0.75in" aria-describedby="publishing-margin-help"
                    prop:value=move || settings.with(|state| state.rotated_margins.clone())
                    on:input=move |event| settings.update(|state| state.rotated_margins = event_target_value(&event)) />
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || settings.with(|state| state.page_numbers)
                    on:change=move |event| settings.update(|state| state.page_numbers = event_target_checked(&event)) />
                {tr("Show page numbers")}
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || settings.with(|state| state.running_header)
                    on:change=move |event| settings.update(|state| state.running_header = event_target_checked(&event)) />
                {tr("Show running headers")}
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || settings.with(|state| state.running_footer)
                    on:change=move |event| settings.update(|state| state.running_footer = event_target_checked(&event)) />
                {tr("Show running footers")}
            </label>
            <label>{tr("Folio placement")}
                <select aria-label=tr("Folio placement") aria-describedby="publishing-folio-help"
                    on:change=move |event| settings.update(|state| state.folio_placement = event_target_value(&event))>
                    {move || settings.with(|state| {
                        (!FOLIO_PLACEMENTS.iter().any(|&(value, _)| value == state.folio_placement))
                            .then(|| view! { <option value=state.folio_placement.clone() selected>{tr("Use saved setting")}</option> })
                    })}
                    {FOLIO_PLACEMENTS.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.folio_placement == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
                <small id="publishing-folio-help">{tr("Choose which page numbers determine the template’s left and right sides.")}</small>
            </label>
            <h3 class="sheet-group">{tr("File settings")}</h3>
            <label>{tr("PDF output mode")}
                <select aria-label=tr("PDF output mode") on:change=move |event| {
                    if let Some(output) = PdfChoice::selected(event_target_value(&event), &PDF_OUTPUT_MODES) {
                        settings.update(|state| state.output_mode = output);
                    }
                }>
                    <Show when=move || settings.with(|state| state.output_mode.choice(&PDF_OUTPUT_MODES) == "saved")>
                        <option value="saved" selected>{tr("Use saved setting")}</option>
                    </Show>
                    {PDF_OUTPUT_MODES.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.output_mode.choice(&PDF_OUTPUT_MODES) == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{tr("Minimum PDF version")}
                <select aria-label=tr("Minimum PDF version") on:change=move |event| {
                    if let Some(version) = PdfChoice::selected(event_target_value(&event), &PDF_VERSIONS) {
                        settings.update(|state| state.pdf_version = version);
                    }
                }>
                    <Show when=move || settings.with(|state| state.pdf_version.choice(&PDF_VERSIONS) == "saved")>
                        <option value="saved" selected>{move || settings.with(|state| match &state.pdf_version {
                            PdfChoice::Resolved { visible, .. } => format!("Use saved setting ({visible})"),
                            _ => "Use saved setting".into(),
                        })}</option>
                    </Show>
                    {PDF_VERSIONS.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.pdf_version.choice(&PDF_VERSIONS) == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{tr("PDF content compression")}
                <select aria-label=tr("PDF content compression") on:change=move |event| {
                    let choice = event_target_value(&event);
                    if let Some((_, _, compression)) = PDF_COMPRESSION.iter().find(|(value, _, _)| *value == choice) {
                        settings.update(|state| state.pdf_compression = *compression);
                    }
                }>
                    {PDF_COMPRESSION.into_iter().map(|(value, label, compression)| view! {
                        <option value=value selected=move || settings.with(|state| state.pdf_compression == compression)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{tr("Reproducible PDF")}
                <select aria-label=tr("Reproducible PDF") on:change=move |event| {
                    let choice = event_target_value(&event);
                    if let Some((_, _, reproducibility)) = PDF_REPRODUCIBILITY.iter().find(|(value, _, _)| *value == choice) {
                        settings.update(|state| state.pdf_reproducibility = *reproducibility);
                    }
                }>
                    {PDF_REPRODUCIBILITY.into_iter().map(|(value, label, reproducibility)| view! {
                        <option value=value selected=move || settings.with(|state| state.pdf_reproducibility == reproducibility)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <h3 class="sheet-group">{tr("Text and links")}</h3>
            <label>{tr("PDF text alignment")}
                <select aria-label=tr("PDF text alignment") on:change=move |event| {
                    if let Some(alignment) = PdfChoice::selected(event_target_value(&event), &PDF_TEXT_ALIGNMENTS) {
                        settings.update(|state| state.text_alignment = alignment);
                    }
                }>
                    <Show when=move || settings.with(|state| state.text_alignment.choice(&PDF_TEXT_ALIGNMENTS) == "saved")>
                        <option value="saved" selected>{tr("Use saved alignment")}</option>
                    </Show>
                    {PDF_TEXT_ALIGNMENTS.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.text_alignment.choice(&PDF_TEXT_ALIGNMENTS) == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{tr("Screen PDF index references")}
                <select aria-label=tr("Screen PDF index references") aria-describedby="publishing-index-refs-help" on:change=move |event| {
                    if let Some(references) = PdfChoice::selected(event_target_value(&event), &PDF_INDEX_REFERENCES) {
                        settings.update(|state| state.index_references = references);
                    }
                }>
                    <Show when=move || settings.with(|state| state.index_references.choice(&PDF_INDEX_REFERENCES) == "saved")>
                        <option value="saved" selected>{tr("Use saved index style")}</option>
                    </Show>
                    {PDF_INDEX_REFERENCES.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.index_references.choice(&PDF_INDEX_REFERENCES) == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
                <small id="publishing-index-refs-help">{tr("A linked range opens its first occurrence. Print and prepress use page ranges without links.")}</small>
            </label>
            <label>{tr("Web addresses beside links")}
                <select aria-label=tr("Web addresses beside links") on:change=move |event| {
                    let choice = event_target_value(&event);
                    if let Some((_, _, appearance)) = LINK_ADDRESSES.iter().find(|(value, _, _)| *value == choice) {
                        settings.update(|state| state.link_addresses = *appearance);
                    }
                }>
                    {LINK_ADDRESSES.into_iter().map(|(value, label, appearance)| view! {
                        <option value=value selected=move || settings.with(|state| state.link_addresses == appearance)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{tr("Web address prefixes")}
                <select aria-label=tr("Web address prefixes") aria-describedby="publishing-link-prefixes-help" on:change=move |event| {
                    let choice = event_target_value(&event);
                    if let Some((_, _, appearance)) = LINK_PREFIXES.iter().find(|(value, _, _)| *value == choice) {
                        settings.update(|state| state.link_prefixes = *appearance);
                    }
                }>
                    {LINK_PREFIXES.into_iter().map(|(value, label, appearance)| view! {
                        <option value=value selected=move || settings.with(|state| state.link_prefixes == appearance)>{ui(label)}</option>
                    }).collect_view()}
                </select>
                <small id="publishing-link-prefixes-help">{tr("Hiding prefixes displays https://example.com as example.com. Links keep their full destination.")}</small>
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || settings.with(|state| state.autofit_verbatim)
                    on:change=move |event| settings.update(|state| state.autofit_verbatim = event_target_checked(&event)) />
                {tr("Fit verbatim blocks to PDF width")}
            </label>
            <LineBreakingFields settings />
            <PdfContentsDigits settings />
            <h3 class="sheet-group">{tr("Notes and numbering")}</h3>
            <label>{tr("PDF footnotes heading")}
                <input type="text" placeholder=tr("Use publishing default")
                    prop:value=move || settings.with(|state| state.footnotes_title.clone().unwrap_or_default())
                    on:input=move |event| {
                        let title = event_target_value(&event);
                        settings.update(|state| state.footnotes_title = (!title.is_empty()).then_some(title));
                    } />
            </label>
            <button type="button" class="button" aria-label=tr("Reset PDF footnotes heading")
                disabled=move || settings.with(|state| state.footnotes_title.is_none())
                on:click=move |_| settings.update(|state| state.footnotes_title = None)>{tr("Use publishing default")}</button>
            <FirstSequenceNumber settings item=NumberedItem::Footnote />
            <Show when=move || settings.with(|state| state.book)>
                <FirstSequenceNumber settings item=NumberedItem::Chapter />
            </Show>
            <FirstAppendixLetter settings />
            <label>{tr("Cross-reference labels")}
                <select aria-label=tr("Cross-reference labels") on:change=move |event| {
                    if let Some(style) = PdfChoice::selected(event_target_value(&event), &XREF_LABEL_STYLES) {
                        settings.update(|state| state.xref_style = style);
                    }
                }>
                    <Show when=move || settings.with(|state| state.xref_style.choice(&XREF_LABEL_STYLES) == "saved")>
                        <option value="saved" selected>{move || settings.with(|state| match &state.xref_style {
                            PdfChoice::Resolved { visible, .. } => XREF_LABEL_STYLES.iter()
                                .find(|(value, _)| *value == visible.as_str())
                                .map_or_else(|| "Use saved style".into(), |(_, label)| format!("Use saved style ({label})")),
                            _ => "Use saved style".into(),
                        })}</option>
                    </Show>
                    {XREF_LABEL_STYLES.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.xref_style.choice(&XREF_LABEL_STYLES) == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <ReferenceNameFields settings />
            <details>
                <summary>{tr("Caption numbering")}</summary>
                {CAPTION_SPECS.into_iter().enumerate().map(|(index, spec)| view! {
                    <CaptionLabelFields settings index spec />
                    <FirstSequenceNumber settings item=spec.item />
                }).collect_view()}
            </details>
            <DocumentIconFields settings project_artwork_owner />
            <AdmonitionCaptionFields settings />
            <PdfNavigationFields settings />
            <PdfMetadataFields settings />
            <RunningContentFields settings />
            <PageArtworkFields settings error pending=pending_artwork project_artwork_owner artwork_focus />
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
            <div class="sheet-footer">
                <button type="submit" class="button" disabled=move || pending_artwork.get() != 0>{tr("Apply publishing layout")}</button>
                <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
        </form>
    }
}

#[component]
fn LineBreakingFields(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    let scripts_choice = move |choice: &str| {
        settings.with(|state| state.scripts.choice(LineBreakingField::Scripts) == choice)
    };
    let hyphens_choice = move |choice: &str| {
        settings.with(|state| state.hyphens.choice(LineBreakingField::Hyphens) == choice)
    };
    view! {
        <label>{tr("Chinese and Japanese line breaks")}
            <select aria-label=tr("Chinese and Japanese line breaks") on:change=move |event| {
                if let Some(value) = LineBreakingSetting::from_choice(LineBreakingField::Scripts, event_target_value(&event)) {
                    settings.update(|state| state.scripts = value);
                }
            }>
                <Show when=move || scripts_choice("saved")>
                    <option value="saved" selected>{tr("Use saved setting")}</option>
                </Show>
                <option value="" selected=move || scripts_choice("")>{tr("Use publishing default")}</option>
                <option value="cjk" selected=move || scripts_choice("cjk")>{tr("Enable")}</option>
                <option value="off" selected=move || scripts_choice("off")>{tr("Use standard line breaks")}</option>
            </select>
        </label>
        <label>{tr("Word hyphenation")}
            <select aria-label=tr("Word hyphenation") aria-describedby="publishing-hyphens-help" on:change=move |event| {
                if let Some(value) = LineBreakingSetting::from_choice(LineBreakingField::Hyphens, event_target_value(&event)) {
                    settings.update(|state| state.hyphens = value);
                }
            }>
                <Show when=move || hyphens_choice("saved")>
                    <option value="saved" selected>{tr("Use saved setting")}</option>
                </Show>
                <option value="" selected=move || hyphens_choice("")>{tr("Use publishing default")}</option>
                <option value="off" selected=move || hyphens_choice("off")>{tr("Off")}</option>
                <option value="language" selected=move || hyphens_choice("language")>{tr("Use document language")}</option>
                {HYPHENATION_DICTIONARIES.iter().map(|&(code, label)| view! {
                    <option value=code selected=move || hyphens_choice(code)>{ui(label)}</option>
                }).collect_view()}
            </select>
            <small id="publishing-hyphens-help">{tr("Requires hyphenation dictionaries in the publishing profile.")}</small>
        </label>
    }
}

#[component]
fn PageArtworkFields(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    pending: RwSignal<usize>,
    project_artwork_owner: Signal<Option<String>>,
    artwork_focus: Option<usize>,
) -> impl IntoView {
    view! {
        <details open=artwork_focus.is_some()>
            <summary>{tr("Page artwork")}</summary>
            <div class="document-layout-fields">
                {ARTWORK.into_iter().enumerate().map(|(index, (_, label))| {
                    let accepts_pdf = matches!(index, 2..=4);
                    let asset_kind = if accepts_pdf {
                        crate::project::ProjectFileKind::Artwork
                    } else {
                        crate::project::ProjectFileKind::Image
                    };
                    let revision = RwSignal::new(0_u64);
                    let previous_image = StoredValue::new(None::<ArtworkImage>);
                    let hidden = move || index != 0 && settings.with(|state| {
                        state.artwork[index].as_ref().is_some_and(ArtworkImage::is_hidden)
                    });
                    let is_pdf = move || accepts_pdf && settings.with(|state| {
                        state.artwork[index].as_ref().is_some_and(ArtworkImage::is_pdf)
                    });
                    let page_field = move || settings.with(|state| {
                        artwork_page_field(state.artwork[index].as_ref(), state.artwork_pages[index].as_deref())
                    });
                    let name = label.to_ascii_lowercase();
                    let hide_label = format!("Hide {name}");
                    let page_label = StoredValue::new(format!("{label} PDF page"));
                    let upload_label = StoredValue::new(format!("Upload {name}"));
                    let project_label = StoredValue::new(format!("Choose {name} from project…"));
                    let reset_label = format!("Reset {name}");
                    view! {
                        <div>
                            {(index != 0).then(|| view! {
                                <label class="table-option">
                                    <input type="checkbox" aria-label=ui(&hide_label) prop:checked=hidden
                                        on:change=move |event| {
                                            revision.update(|value| *value += 1);
                                            error.set(None);
                                            settings.update(|state| {
                                                let image = &mut state.artwork[index];
                                                if event_target_checked(&event) {
                                                    previous_image.set_value(image.replace(ArtworkImage::read("none")));
                                                } else {
                                                    *image = previous_image.get_value();
                                                }
                                            });
                                        } />
                                    {ui(hide_label)}
                                </label>
                            })}
                            <Show when=move || !hidden()>
                            <label>{ui(label)}
                                <input type="text" placeholder=tr("Image URL or path")
                                    data-panel-focus=(artwork_focus == Some(index)).then_some("")
                                    prop:value=move || settings.with(|state| {
                                        state.artwork[index].as_ref().filter(|image| !image.embedded())
                                            .map_or_else(String::new, |image| image.target.clone())
                                    })
                                    on:input=move |event| {
                                        revision.update(|value| *value += 1);
                                        let target = event_target_value(&event);
                                        settings.update(|state| {
                                            if target.is_empty() {
                                                state.artwork[index] = None;
                                                state.artwork_pages[index] = None;
                                            } else {
                                                state.artwork[index].get_or_insert_with(ArtworkImage::default).target = target;
                                            }
                                        });
                                    } />
                            </label>
                            {move || project_artwork_owner.get().map(|owner| view! {
                                <crate::include_panel::ProjectAssetPicker owner label=project_label.get_value() kind=asset_kind
                                    choose=Callback::new(move |path| {
                                        revision.update(|value| *value += 1);
                                        let change = settings.try_update(|state| {
                                            let image = state.artwork[index].as_ref().cloned().unwrap_or_default();
                                            let mut selected = image.with_project_target(path)?;
                                            if accepts_pdf && !selected.is_pdf() {
                                                selected.set_option("page", "")?;
                                                state.artwork_pages[index] = None;
                                            }
                                            state.artwork[index] = Some(selected);
                                            Ok::<(), String>(())
                                        });
                                        error.set(change.and_then(|result| result.err()));
                                    }) />
                            })}
                            {accepts_pdf.then(|| view! {
                                <LayoutArtworkFiles settings error revision index label project_artwork_owner />
                            })}
                            <Show when=move || settings.with(|state| state.artwork[index].as_ref().is_some_and(ArtworkImage::embedded))>
                                <small>{move || crate::i18n::text(if is_pdf() { "Embedded background PDF" } else { "Embedded image" })}</small>
                            </Show>
                            <input type="file" accept={tr(if accepts_pdf { "image/*,.pdf,application/pdf" } else { "image/*" })}
                                aria-label=upload_label.get_value() on:change=move |event| {
                                let Some(file) = event.target().and_then(|target| target.dyn_into::<HtmlInputElement>().ok())
                                    .and_then(|input| input.files()?.item(0)) else { return; };
                                revision.update(|value| *value += 1);
                                let reading = revision.get_untracked();
                                pending.update(|value| *value += 1);
                                spawn_local(async move {
                                    let data = crate::storage::read_data_url(&file).await;
                                    pending.try_update(|value| *value -= 1);
                                    if revision.try_get_untracked() != Some(reading) {
                                        return;
                                    }
                                    let applied = data.ok().and_then(|target| settings.try_update(|state| {
                                        let mut image = state.artwork[index].as_ref().cloned().unwrap_or_default();
                                        if accepts_pdf && image.set_pdf_target(&target).is_some() {
                                            if image.option("format") != "pdf" {
                                                image.set_option("format", "")?;
                                            }
                                            state.artwork[index] = Some(image);
                                            return Ok(());
                                        }
                                        state.artwork[index] = Some(image.with_embedded_image(target)?);
                                        state.artwork_pages[index] = None;
                                        Ok(())
                                    }));
                                    error.set(applied.unwrap_or_else(|| Err("Could not read the selected file.".into())).err());
                                });
                            } />
                            <Show when=is_pdf>
                                <label>{page_label.get_value()}
                                    <input type="number" min="1" step="1" placeholder=move || page_field().1
                                        aria-label=page_label.get_value()
                                        prop:value=move || page_field().0
                                        on:input=move |event| settings.update(|state| {
                                            state.artwork_pages[index] = Some(event_target_value(&event));
                                        }) />
                                    <small>{tr("Choose a PDF page that matches the paper size.")}</small>
                                </label>
                            </Show>
                            </Show>
                            <button class="button" type="button" aria-label=ui(reset_label)
                                disabled=move || settings.with(|state| state.artwork[index].is_none())
                                on:click=move |_| {
                                    revision.update(|value| *value += 1);
                                    previous_image.set_value(None);
                                    settings.update(|state| {
                                        state.artwork[index] = None;
                                        state.artwork_pages[index] = None;
                                    });
                                }>{tr("Use template default")}</button>
                            <Show when=move || settings.with(|state| state.artwork[index].as_ref().is_some_and(ArtworkImage::has_image_layout))>
                                <ArtworkLayoutFields settings error location=ArtworkSlot::Page(index) label />
                            </Show>
                        </div>
                    }
                }).collect_view()}
            </div>
            <Show when=move || pending.get() != 0><small role="status">{tr("Reading image…")}</small></Show>
        </details>
    }
}

#[component]
fn LayoutArtworkFiles(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    revision: RwSignal<u64>,
    index: usize,
    label: &'static str,
    project_artwork_owner: Signal<Option<String>>,
) -> impl IntoView {
    let paths = RwSignal::new(settings.with_untracked(|state| {
        state.artwork[index]
            .as_ref()
            .and_then(ArtworkImage::layout_files)
            .unwrap_or_default()
    }));
    move || {
        project_artwork_owner.get().map(|owner| view! {
        <details>
            <summary>{crate::i18n::ui(format!("Portrait and landscape files for {label}"))}</summary>
            <small>{tr("Choose files whose paths differ only by portrait and landscape.")}</small>
            {[("portrait", "Portrait"), ("landscape", "Landscape")].into_iter().enumerate()
                .map(|(orientation, (keyword, title))| view! {
                    <p><output aria-label=crate::i18n::ui(format!("{title} file for {label}"))>
                        {move || paths.with(|paths| paths[orientation].clone())}
                    </output></p>
                    <crate::include_panel::ProjectAssetPicker owner=owner.clone()
                        kind=crate::project::ProjectFileKind::Artwork
                        label=format!("Choose {keyword} file for {label}…")
                        choose=Callback::new(move |file: String| paths.update(|paths| paths[orientation] = file)) />
                }).collect_view()}
            <button type="button" class="button"
                disabled=move || paths.with(|paths| paths.iter().any(String::is_empty))
                on:click=move |_| {
                    let Some(target) = paths.with(|[portrait, landscape]| layout_artwork_target(portrait, landscape)) else {
                        error.set(Some("Choose a matching portrait and landscape file.".into()));
                        return;
                    };
                    revision.update(|value| *value += 1);
                    let result = settings.try_update(|state| {
                        let image = state.artwork[index].as_ref().cloned().unwrap_or_default();
                        let mut selected = image.with_project_target(target)?;
                        if !selected.is_pdf() {
                            selected.set_option("page", "")?;
                            state.artwork_pages[index] = None;
                        }
                        state.artwork[index] = Some(selected);
                        Ok::<(), String>(())
                    });
                    error.set(result.and_then(Result::err));
                }>{crate::i18n::ui(format!("Use both files for {label}"))}</button>
        </details>
    })
    }
}

#[derive(Clone, Copy)]
enum ArtworkSlot {
    Page(usize),
    Cover(CoverSide),
}

impl ArtworkSlot {
    fn image(self, state: &PublishingLayout) -> Option<&ArtworkImage> {
        match self {
            Self::Page(index) => state.artwork[index].as_ref(),
            Self::Cover(side) => side.read(state).artwork(),
        }
    }

    fn image_mut(self, state: &mut PublishingLayout) -> Option<&mut ArtworkImage> {
        match self {
            Self::Page(index) => state.artwork[index].as_mut(),
            Self::Cover(side) => match side.write(state) {
                Cover::Image { artwork, .. } => Some(artwork),
                _ => None,
            },
        }
    }

    fn is_logo(self) -> bool {
        matches!(self, Self::Page(0))
    }
}

#[component]
fn ArtworkLayoutFields(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    location: ArtworkSlot,
    label: &'static str,
) -> impl IntoView {
    let logo = location.is_logo();
    view! {
        <details>
            <summary>{crate::i18n::ui(format!("{label} placement and size"))}</summary>
            <div class="document-layout-fields">
                {if logo {
                    view! {
                        <ArtworkSelect settings error location name="align" label=format!("{label} alignment") choices=&LOGO_ALIGN />
                        <ArtworkMeasurement settings error location name="top" label=format!("{label} top offset") units=&LOGO_TOP_UNITS />
                    }.into_any()
                } else {
                    view! {
                        <ArtworkSelect settings error location name="position" label=format!("{label} position") choices=&ARTWORK_POSITIONS />
                        <ArtworkSelect settings error location name="fit" label=format!("{label} fit") choices=&ARTWORK_FIT />
                    }.into_any()
                }}
                <Show when=move || logo || settings.with(|state| location.image(state)
                    .is_some_and(|image| matches!(image.option("fit").as_str(), "none" | "scale-down")))>
                    <ArtworkMeasurement settings error location name="pdfwidth" label=format!("{label} PDF width") units=PDF_WIDTH_UNITS />
                </Show>
            </div>
        </details>
    }
}

fn change_artwork_option(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    location: ArtworkSlot,
    name: &'static str,
    value: &str,
) {
    let mut result = Ok(());
    settings.update(|state| {
        if let Some(image) = location.image_mut(state) {
            result = image.set_option(name, value);
        }
    });
    error.set(result.err());
}

#[component]
fn ArtworkSelect(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    location: ArtworkSlot,
    name: &'static str,
    label: String,
    choices: &'static [(&'static str, &'static str)],
) -> impl IntoView {
    let current = move || {
        settings.with(|state| {
            let Some(image) = location.image(state) else {
                return String::new();
            };
            if name == "align" {
                let float = image.option("float");
                if matches!(float.as_str(), "left" | "right") {
                    return float;
                }
            }
            let value = image.option(name);
            if name != "position" || value.is_empty() {
                return value;
            }
            // The converter also accepts the two axes in reverse order.
            position_choice(&value).unwrap_or(&value).to_owned()
        })
    };
    view! {
        <label>{ui(label)}
            <select on:change=move |event| change_artwork_option(
                settings, error, location, name, &event_target_value(&event)
            )>
                <option value="" selected=move || current().is_empty()>{tr("Use publishing default")}</option>
                {choices.iter().map(|&(value, text)| view! {
                    <option value=value selected=move || current() == value
                        disabled=move || value == "fill" && settings.with(|state|
                            location.image(state).is_some_and(|image| image.format_is("svg")))>
                        {text}
                    </option>
                }).collect_view()}
            </select>
        </label>
    }
}

fn position_choice(value: &str) -> Option<&'static str> {
    if let Some((horizontal, vertical)) = value.split_once(' ') {
        return ARTWORK_POSITIONS
            .iter()
            .find_map(|&(choice, _)| {
                (choice == value || choice.split_once(' ') == Some((vertical, horizontal)))
                    .then_some(choice)
            })
            .or_else(|| {
                if horizontal == "center" {
                    Some(match vertical {
                        "top" => "top",
                        "bottom" => "bottom",
                        "left" => "left",
                        "right" => "right",
                        "center" => "center",
                        _ => return None,
                    })
                } else if vertical == "center" {
                    position_choice(horizontal)
                } else {
                    None
                }
            });
    }
    ARTWORK_POSITIONS
        .iter()
        .find_map(|&(choice, _)| (choice == value).then_some(choice))
}

#[component]
fn ArtworkMeasurement(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    location: ArtworkSlot,
    name: &'static str,
    label: String,
    units: &'static [(&'static str, &'static str)],
) -> impl IntoView {
    let current = move || {
        settings.with(|state| {
            location
                .image(state)
                .map_or_else(String::new, |image| image.option(name))
        })
    };
    let allowed = move |unit: &str| location.is_logo() || !matches!(unit, "iw" | "vw");
    let read_measurement = move || {
        let value = current();
        let (amount, unit) = crate::source::split_print_width(&value);
        if units.iter().any(|(choice, _)| unit == *choice) && allowed(unit) {
            (amount.to_owned(), unit.to_owned())
        } else {
            (value, String::new())
        }
    };
    let unit = RwSignal::new(read_measurement().1);
    let update = move |amount: &str, unit: &str| {
        let value = if amount.trim().is_empty() {
            String::new()
        } else {
            format!("{}{unit}", amount.trim())
        };
        change_artwork_option(settings, error, location, name, &value);
    };
    let unit_label = format!("{label} unit");
    view! {
        <label>{ui(label)}
            <input type="text" inputmode="decimal" placeholder=tr("Publishing default")
                prop:value=move || read_measurement().0
                on:input=move |event| update(&event_target_value(&event), &unit.get_untracked()) />
        </label>
        <label>{ui(unit_label)}
            <select on:change=move |event| {
                let selected = event_target_value(&event);
                let amount = read_measurement().0;
                unit.set(selected.clone());
                update(&amount, &selected);
            }>
                {units.iter().filter(|(choice, _)| allowed(choice)).map(|&(value, text)| {
                    let text = if !location.is_logo() && value == "%" { "Percent of page width" } else { text };
                    view! { <option value=value selected=move || unit.with(|unit| unit == value)>{ui(text)}</option> }
                }).collect_view()}
            </select>
        </label>
    }
}

#[component]
fn PdfMetadataFields(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    view! {
        <details>
            <summary>{tr("PDF metadata")}</summary>
            {PDF_METADATA.into_iter().enumerate().map(|(index, (attribute, label))| {
                let reset = format!("Reset PDF {attribute}");
                view! {
                    <label>{ui(label)}
                        <input type="text" prop:value=move || settings.with(|state| state.pdf_metadata[index].clone().unwrap_or_default())
                            on:input=move |event| {
                                let value = event_target_value(&event);
                                settings.update(|state| state.pdf_metadata[index] = (!value.is_empty()).then_some(value));
                            } />
                    </label>
                    <button class="button" type="button" aria-label=ui(reset)
                        disabled=move || settings.with(|state| state.pdf_metadata[index].is_none())
                        on:click=move |_| settings.update(|state| state.pdf_metadata[index] = None)>{tr("Use publishing default")}</button>
                }
            }).collect_view()}
        </details>
    }
}

#[component]
fn RunningContentFields(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    let fields = settings.with_untracked(|state| state.running_fields.clone());
    (!fields.is_empty()).then(|| view! {
        <details>
            <summary>{tr("Template header and footer fields")}</summary>
            {fields.into_iter().enumerate().map(|(index, field)| {
                let words = field.name.split(['_', '-']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
                let mut characters = words.chars();
                let label = characters.next().map_or(words.clone(), |first| format!("{}{}", first.to_ascii_uppercase(), characters.as_str()));
                let reset = format!("Reset {label}");
                view! {
                    <label>{ui(label)}
                        <input type="text" placeholder=tr("Template default")
                            prop:value=move || settings.with(|state| state.running_fields[index].value.clone().unwrap_or_default())
                            on:input=move |event| settings.update(|state| state.running_fields[index].value = Some(event_target_value(&event))) />
                    </label>
                    <button class="button" type="button" aria-label=ui(reset)
                        disabled=move || settings.with(|state| state.running_fields[index].value.is_none())
                        on:click=move |_| settings.update(|state| state.running_fields[index].value = None)>{tr("Use template default")}</button>
                }
            }).collect_view()}
        </details>
    })
}

#[component]
fn ReferenceNameFields(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    view! {
        <details>
            <summary>{tr("Reference names")}</summary>
            <small>{tr("Used by cross-references that show numbers.")}</small>
            {XREF_PREFIXES.into_iter().enumerate().map(|(index, (_, default_label, book_only))| {
                let label = format!("{default_label} reference prefix");
                let reset = format!("Reset {} reference prefix", default_label.to_ascii_lowercase());
                view! {
                    <Show when=move || !book_only || settings.with(|state| state.book)>
                        <label>{ui(&label)}
                            <input type="text" placeholder=tr("Number only") prop:value=move || settings.with(|state| match &state.xref_names[index] {
                                LabelOverride::Default => default_label.into(),
                                LabelOverride::Disabled => String::new(),
                                LabelOverride::Label(label) => label.clone(),
                            }) on:input=move |event| {
                                let label = event_target_value(&event);
                                let value = if label.trim().is_empty() { LabelOverride::Disabled } else { LabelOverride::Label(label) };
                                settings.update(|state| state.xref_names[index] = value);
                            } />
                        </label>
                        <button type="button" class="button" aria-label=ui(&reset)
                            disabled=move || settings.with(|state| state.xref_names[index] == LabelOverride::Default)
                            on:click=move |_| settings.update(|state| state.xref_names[index] = LabelOverride::Default)>{tr("Use publishing default")}</button>
                    </Show>
                }
            }).collect_view()}
        </details>
    }
}

#[component]
fn DocumentIconFields(
    settings: RwSignal<PublishingLayout>,
    project_artwork_owner: Signal<Option<String>>,
) -> impl IntoView {
    view! {
        <details>
            <summary>{tr("Document icons")}</summary>
            <label>{tr("Icon display")}
                <select aria-label=tr("Icon display") on:change=move |event| {
                    let value = event_target_value(&event);
                    if let Some((_, _, choice)) = ICON_DISPLAYS.iter().find(|(option, _, _)| *option == value) {
                        settings.update(|state| state.icon_display = *choice);
                    }
                }>
                    {ICON_DISPLAYS.into_iter().map(|(value, label, choice)| view! {
                        <option value=value prop:selected=move || settings.with(|state| state.icon_display == choice)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || settings.with(|state| state.icon_display == IconDisplay::Font)>
                <label>{tr("Default font icon set")}
                    <select aria-label=tr("Default font icon set") on:change=move |event| {
                        if let Some(choice) = PdfChoice::selected(event_target_value(&event), &FONT_ICON_SETS) {
                            settings.update(|state| state.font_icon_set = choice);
                        }
                    }>
                        <Show when=move || settings.with(|state| state.font_icon_set.choice(&FONT_ICON_SETS) == "saved")>
                            <option value="saved" selected=true>{move || settings.with(|state| match &state.font_icon_set {
                                PdfChoice::Authored(Some(value)) | PdfChoice::Resolved { visible: value, .. } => format!("Current font icon set ({value})"),
                                PdfChoice::Authored(None) => "Default font icon set (explicitly unset)".into(),
                                _ => "Current font icon set".into(),
                            })}</option>
                        </Show>
                        {FONT_ICON_SETS.into_iter().map(|(value, label)| view! {
                            <option value=value prop:selected=move || settings.with(|state| state.font_icon_set.choice(&FONT_ICON_SETS) == value)>{ui(label)}</option>
                        }).collect_view()}
                    </select>
                </label>
            </Show>
            <Show when=move || settings.with(|state| state.icon_display == IconDisplay::Images)>
                <p>{tr("Icon folder ")}
                    <output aria-label=tr("Icon folder")>
                        {move || settings.with(|state| match &state.icon_folder {
                            PdfChoice::Authored(Some(folder)) => folder.clone(),
                            PdfChoice::Resolved { visible, .. } => visible.clone(),
                            PdfChoice::Authored(None) => "Unavailable".into(),
                            _ => "Document default".into(),
                        })}
                    </output>
                </p>
                {move || project_artwork_owner.get().map(|owner| {
                    let document = StoredValue::new(owner.clone());
                    view! {
                        <crate::include_panel::ProjectAssetPicker owner folders_only=true label="Choose icon folder from project…"
                            choose=Callback::new(move |path: String| {
                                if let Some(mut folder) = document.with_value(|owner| crate::project_images::folder_target(owner, &path)) {
                                    if folder.is_empty() {
                                        folder.push('.');
                                    }
                                    settings.update(|state| state.icon_folder = PdfChoice::Authored(Some(folder)));
                                }
                            }) />
                    }
                })}
                <button type="button" class="button"
                    disabled=move || settings.with(|state| state.icon_folder == PdfChoice::Default)
                    on:click=move |_| settings.update(|state| state.icon_folder = PdfChoice::Default)
                >{tr("Use default icon folder")}</button>
                <label>{tr("Icon file type")}
                    <select aria-label=tr("Icon file type") on:change=move |event| {
                        if let Some(choice) = PdfChoice::selected(event_target_value(&event), &ICON_FILE_TYPES) {
                            settings.update(|state| state.icon_file_type = choice);
                        }
                    }>
                        <Show when=move || settings.with(|state| state.icon_file_type.choice(&ICON_FILE_TYPES) == "saved")>
                            <option value="saved" selected=true>{move || settings.with(|state| match &state.icon_file_type {
                                PdfChoice::Authored(Some(value)) | PdfChoice::Resolved { visible: value, .. } => format!("Current file type ({value})"),
                                _ => "Current file type".into(),
                            })}</option>
                        </Show>
                        {ICON_FILE_TYPES.into_iter().map(|(value, label)| view! {
                            <option value=value prop:selected=move || settings.with(|state| state.icon_file_type.choice(&ICON_FILE_TYPES) == value)>{ui(label)}</option>
                        }).collect_view()}
                    </select>
                </label>
            </Show>
        </details>
    }
}

#[component]
fn AdmonitionCaptionFields(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    view! {
        <details>
            <summary>{tr("Admonition captions")}</summary>
            <small>{tr("These captions appear when the document uses text labels.")}</small>
            {ADMONITION_CAPTIONS.into_iter().enumerate().map(|(index, (_, default))| {
                let entered = RwSignal::new(settings.with_untracked(|state| match &state.admonition_captions[index] {
                    LabelOverride::Label(label) => label.clone(),
                    _ => String::new(),
                }));
                let hidden = move || settings.with(|state| match &state.admonition_captions[index] {
                    LabelOverride::Default => false,
                    LabelOverride::Disabled => true,
                    LabelOverride::Label(label) => label.is_empty(),
                });
                let change_label = move |text: String| {
                    settings.update(|state| state.admonition_captions[index] = if text.trim().is_empty() {
                        LabelOverride::Default
                    } else {
                        LabelOverride::Label(text)
                    });
                };
                view! {
                    <label>{crate::i18n::ui(format!("{default} caption"))}
                        <input type="text" placeholder=default prop:value=entered disabled=hidden
                            on:input=move |event| {
                                let text = event_target_value(&event);
                                entered.set(text.clone());
                                change_label(text);
                            } />
                    </label>
                    <label class="table-option">
                        <input type="checkbox" aria-label=crate::i18n::ui(format!("Hide {default} caption"))
                            prop:checked=hidden on:change=move |event| {
                                if event_target_checked(&event) {
                                    settings.update(|state| state.admonition_captions[index] = LabelOverride::Label(String::new()));
                                } else {
                                    change_label(entered.get_untracked());
                                }
                            } />
                        {tr("Hide caption")}
                    </label>
                    <button type="button" class="button" aria-label=crate::i18n::ui(format!("Reset {default} caption"))
                        disabled=move || settings.with(|state| state.admonition_captions[index] == LabelOverride::Default)
                        on:click=move |_| {
                            entered.set(String::new());
                            change_label(String::new());
                        }>{tr("Use publishing default")}</button>
                }
            }).collect_view()}
        </details>
    }
}

#[component]
fn CaptionLabelFields(
    settings: RwSignal<PublishingLayout>,
    index: usize,
    spec: CaptionSpec,
) -> impl IntoView {
    let enabled = move || {
        settings.with(|state| match &state.caption_labels[index] {
            LabelOverride::Default => spec.default_label.is_some(),
            LabelOverride::Disabled => false,
            LabelOverride::Label(_) => true,
        })
    };
    let default_label = spec.default_label.unwrap_or("Listing");
    let toggle_label = format!("Number {} captions", spec.item.label());
    let label = format!("{default_label} caption label");
    let reset = format!("Reset {} caption label", spec.item.label());
    let entered =
        RwSignal::new(
            settings.with_untracked(|state| match &state.caption_labels[index] {
                LabelOverride::Label(label) => label.clone(),
                _ => default_label.into(),
            }),
        );
    view! {
        <label class="table-option">
            <input type="checkbox" prop:checked=enabled on:change=move |event| {
                let caption = if event_target_checked(&event) {
                    LabelOverride::Label(entered.get_untracked())
                } else {
                    LabelOverride::Disabled
                };
                settings.update(|state| state.caption_labels[index] = caption);
            } />
            {ui(toggle_label)}
        </label>
        <Show when=enabled>
            <label>{ui(&label)}
                <input type="text" placeholder=tr("Number only") prop:value=entered on:input=move |event| {
                    let label = event_target_value(&event);
                    entered.set(label.clone());
                    settings.update(|state| state.caption_labels[index] = LabelOverride::Label(label));
                } />
            </label>
        </Show>
        <button type="button" class="button" aria-label=ui(reset)
            disabled=move || settings.with(|state| state.caption_labels[index] == LabelOverride::Default)
            on:click=move |_| {
                entered.set(default_label.into());
                settings.update(|state| state.caption_labels[index] = LabelOverride::Default);
            }>{tr("Use publishing default")}</button>
    }
}

fn whole_sequence_number(value: &str) -> Option<u32> {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then_some(())?;
    value.parse().ok()
}

fn first_sequence_number(setting: &PdfChoice) -> Option<u32> {
    let seed = match setting {
        PdfChoice::Authored(Some(value)) | PdfChoice::Resolved { visible: value, .. } => value,
        _ => return None,
    };
    whole_sequence_number(seed)?.checked_add(1)
}

#[component]
fn FirstSequenceNumber(settings: RwSignal<PublishingLayout>, item: NumberedItem) -> impl IntoView {
    let index = item as usize;
    let initial = settings.with_untracked(|state| state.starting_numbers[index].clone());
    let original = first_sequence_number(&initial);
    let label = format!("First {} number", item.label());
    let reset = format!("Reset first {} number", item.label());
    let entered = RwSignal::new(
        original
            .map(|number| number.to_string())
            .unwrap_or_default(),
    );
    let placeholder = move || {
        settings.with(|state| {
            if state.starting_numbers[index] != PdfChoice::Default
                && first_sequence_number(&state.starting_numbers[index]).is_none()
            {
                "Use saved setting"
            } else {
                "1 (publishing default)"
            }
        })
    };
    view! {
        <label>{ui(label)}
            <input type="text" inputmode="numeric" placeholder=placeholder prop:value=entered
                on:input=move |event| {
                    let value = event_target_value(&event);
                    let number = value.trim();
                    let choice = match whole_sequence_number(number) {
                        Some(number) if Some(number) == original => initial.clone(),
                        Some(number) if number > 0 => PdfChoice::Authored(Some((number - 1).to_string())),
                        _ if number.is_empty() => PdfChoice::Default,
                        _ => PdfChoice::Invalid,
                    };
                    entered.set(value);
                    settings.update(|state| state.starting_numbers[index] = choice);
                } />
        </label>
        <button type="button" class="button" aria-label=ui(reset)
            disabled=move || settings.with(|state| state.starting_numbers[index] == PdfChoice::Default)
            on:click=move |_| {
                entered.set(String::new());
                settings.update(|state| state.starting_numbers[index] = PdfChoice::Default);
            }>{tr("Use publishing default")}</button>
    }
}

fn appendix_letter_bounds(letters: &str) -> Option<(u8, u8)> {
    let (first, last) = match letters.bytes().next()? {
        b'A'..=b'Z' => (b'A', b'Z'),
        b'a'..=b'z' => (b'a', b'z'),
        _ => return None,
    };
    letters
        .bytes()
        .all(|letter| (first..=last).contains(&letter))
        .then_some((first, last))
}

fn next_appendix_letter(seed: &str) -> Option<String> {
    match seed {
        "@" => return Some("A".into()),
        "`" => return Some("a".into()),
        _ => {}
    }
    let (first, last) = appendix_letter_bounds(seed)?;
    let pivot = seed.trim_end_matches(char::from(last)).len();
    let first = char::from(first).to_string();
    if pivot == 0 {
        return Some(first.repeat(seed.len() + 1));
    }
    let advanced = char::from(seed.as_bytes()[pivot - 1] + 1);
    Some(format!(
        "{}{advanced}{}",
        &seed[..pivot - 1],
        first.repeat(seed.len() - pivot)
    ))
}

fn appendix_seed_before(letter: &str) -> Option<String> {
    let (first, last) = appendix_letter_bounds(letter)?;
    let pivot = letter.trim_end_matches(char::from(first)).len();
    let last = char::from(last).to_string();
    if pivot == 0 {
        return if letter.len() == 1 {
            Some(char::from(first - 1).to_string())
        } else {
            Some(last.repeat(letter.len() - 1))
        };
    }
    let previous = char::from(letter.as_bytes()[pivot - 1] - 1);
    Some(format!(
        "{}{previous}{}",
        &letter[..pivot - 1],
        last.repeat(letter.len() - pivot)
    ))
}

fn first_appendix_letter(setting: &PdfChoice) -> Option<String> {
    match setting {
        PdfChoice::Authored(Some(seed)) | PdfChoice::Resolved { visible: seed, .. } => {
            next_appendix_letter(seed)
        }
        _ => None,
    }
}

#[component]
fn FirstAppendixLetter(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    let initial = settings.with_untracked(|state| state.appendix_number.clone());
    let original = first_appendix_letter(&initial);
    let entered = RwSignal::new(original.clone().unwrap_or_default());
    let placeholder = move || {
        settings.with(|state| {
            if state.appendix_number != PdfChoice::Default
                && first_appendix_letter(&state.appendix_number).is_none()
            {
                "Use saved setting"
            } else {
                "A (publishing default)"
            }
        })
    };
    view! {
        <label>{tr("First appendix letter")}
            <input type="text" placeholder=placeholder prop:value=entered on:input=move |event| {
                let value = event_target_value(&event);
                let letter = value.trim();
                let choice = if letter.is_empty() {
                    PdfChoice::Default
                } else if original.as_deref() == Some(letter) {
                    initial.clone()
                } else if let Some(seed) = appendix_seed_before(letter) {
                    PdfChoice::Authored(Some(seed))
                } else {
                    PdfChoice::Invalid
                };
                entered.set(value);
                settings.update(|state| state.appendix_number = choice);
            } />
        </label>
        <button type="button" class="button" aria-label=tr("Reset first appendix letter")
            disabled=move || settings.with(|state| state.appendix_number == PdfChoice::Default)
            on:click=move |_| {
                entered.set(String::new());
                settings.update(|state| state.appendix_number = PdfChoice::Default);
            }>{tr("Use publishing default")}</button>
    }
}

fn contents_page_digits(setting: &PdfChoice) -> Option<&str> {
    match setting {
        PdfChoice::Authored(Some(value))
            if value.bytes().all(|byte| byte.is_ascii_digit()) && value.parse::<u16>().is_ok() =>
        {
            Some(value)
        }
        _ => None,
    }
}

#[component]
fn PdfContentsDigits(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    let entered = RwSignal::new(settings.with_untracked(|state| {
        contents_page_digits(&state.contents_page_digits)
            .unwrap_or_default()
            .to_owned()
    }));
    let placeholder = move || {
        settings.with(|state| {
            if state.contents_page_digits != PdfChoice::Default
                && contents_page_digits(&state.contents_page_digits).is_none()
            {
                "Use saved setting"
            } else {
                "3 (publishing default)"
            }
        })
    };
    view! {
        <label>{tr("PDF contents page-number digits")}
            <input type="text" inputmode="numeric" aria-label=tr("PDF contents page-number digits")
                aria-describedby="publishing-toc-digits-help" placeholder=placeholder prop:value=entered
                on:input=move |event| {
                    let value = event_target_value(&event);
                    let digits = value.trim().to_owned();
                    entered.set(value);
                    settings.update(|state| state.contents_page_digits = if digits.is_empty() {
                        PdfChoice::Default
                    } else {
                        PdfChoice::Authored(Some(digits))
                    });
                } />
            <small id="publishing-toc-digits-help">{tr("Reserve room for longer page numbers in the table of contents.")}</small>
        </label>
        <button class="button" type="button" aria-label=tr("Reset PDF contents page-number digits")
            disabled=move || settings.with(|state| state.contents_page_digits == PdfChoice::Default)
            on:click=move |_| {
                entered.set(String::new());
                settings.update(|state| state.contents_page_digits = PdfChoice::Default);
            }>{tr("Use publishing default")}</button>
    }
}

#[component]
fn PdfNavigationFields(settings: RwSignal<PublishingLayout>) -> impl IntoView {
    view! {
        <details>
            <summary>{tr("PDF bookmarks and opening view")}</summary>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || settings.with(|state| state.navigation.bookmarks)
                    on:change=move |event| settings.update(|state| state.navigation.bookmarks = event_target_checked(&event)) />
                {tr("Include PDF bookmarks")}
            </label>
            <Show when=move || settings.with(|state| state.navigation.bookmarks)>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || settings.with(|state| state.navigation.document_bookmark)
                        on:change=move |event| settings.update(|state| state.navigation.document_bookmark = event_target_checked(&event)) />
                    {tr("Include document bookmark")}
                </label>
                <Show when=move || settings.with(|state| state.navigation.document_bookmark)>
                    <label>{tr("Document bookmark label")}
                        <input type="text" placeholder=tr("Document title")
                            prop:value=move || settings.with(|state| state.navigation.label.clone())
                            on:input=move |event| settings.update(|state| state.navigation.label = event_target_value(&event)) />
                    </label>
                </Show>
                <label>{tr("Bookmark depth")}
                    <input type="text" inputmode="numeric" placeholder=tr("Use contents depth")
                        prop:value=move || settings.with(|state| state.navigation.depth.clone())
                        on:input=move |event| settings.update(|state| state.navigation.depth = event_target_value(&event)) />
                </label>
                <label>{tr("Expanded bookmark depth")}
                    <input type="text" inputmode="numeric" placeholder=tr("Expand all levels")
                        aria-label=tr("Expanded bookmark depth") aria-describedby="publishing-bookmark-expansion-help"
                        prop:value=move || settings.with(|state| state.navigation.expanded.clone())
                        on:input=move |event| settings.update(|state| state.navigation.expanded = event_target_value(&event)) />
                </label>
                <small id="publishing-bookmark-expansion-help">{tr("Enter 0 to start with nested bookmarks collapsed.")}</small>
            </Show>
            <label>{tr("Open PDF with")}
                <select aria-label=tr("Open PDF with") on:change=move |event| settings.update(|state| state.navigation.open_mode = event_target_value(&event))>
                    {move || settings.with(|state| {
                        (!PDF_OPEN_MODES.iter().any(|&(value, _)| value == state.navigation.open_mode))
                            .then(|| view! { <option value=state.navigation.open_mode.clone() selected>{tr("Use saved setting")}</option> })
                    })}
                    {PDF_OPEN_MODES.into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || settings.with(|state| state.navigation.open_mode == value)>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
        </details>
    }
}

#[derive(Clone, Copy)]
enum CoverSide {
    Front,
    Back,
}

fn artwork_page_field(
    artwork: Option<&ArtworkImage>,
    drafted: Option<&str>,
) -> (String, &'static str) {
    if let Some(page) = drafted {
        return (page.into(), "First page");
    }
    let page = artwork.map_or_else(String::new, |artwork| artwork.option("page"));
    if page.is_empty() || valid_cover_page(&page) {
        (page, "First page")
    } else {
        (String::new(), "Use saved page")
    }
}

impl CoverSide {
    fn read(self, settings: &PublishingLayout) -> &Cover {
        match self {
            Self::Front => &settings.front_cover,
            Self::Back => &settings.back_cover,
        }
    }

    fn write(self, settings: &mut PublishingLayout) -> &mut Cover {
        match self {
            Self::Front => &mut settings.front_cover,
            Self::Back => &mut settings.back_cover,
        }
    }
}

#[component]
fn CoverFields(
    settings: RwSignal<PublishingLayout>,
    error: RwSignal<Option<String>>,
    pending: RwSignal<usize>,
    side: CoverSide,
    project_artwork_owner: Signal<Option<String>>,
) -> impl IntoView {
    let (label, file_label, page_label, upload_label, project_label) = match side {
        CoverSide::Front => (
            "Front cover",
            "Front cover file",
            "Front cover PDF page",
            "Choose front cover file…",
            "Choose front cover from project…",
        ),
        CoverSide::Back => (
            "Back cover",
            "Back cover file",
            "Back cover PDF page",
            "Choose back cover file…",
            "Choose back cover from project…",
        ),
    };
    let revision = RwSignal::new(0_u64);
    let upload_error = RwSignal::new(None::<String>);
    let picker = NodeRef::<html::Input>::new();
    let choice = move || {
        settings.with(|state| match side.read(state) {
            Cover::Template => "template",
            Cover::Image { .. } => "image",
            Cover::Blank => "blank",
            Cover::Omit => "omit",
        })
    };
    let is_pdf = move || {
        settings.with(
            |state| matches!(side.read(state), Cover::Image { artwork, .. } if artwork.is_pdf()),
        )
    };
    let page_field = move || {
        settings.with(|state| match side.read(state) {
            Cover::Image {
                artwork,
                requested_page,
            } => artwork_page_field(Some(artwork), requested_page.as_deref()),
            _ => artwork_page_field(None, None),
        })
    };
    view! {
        <label>{ui(label)}
            <select aria-label=ui(label) on:change=move |event| {
                revision.update(|value| *value += 1);
                upload_error.set(None);
                let selection = event_target_value(&event);
                settings.update(|state| *side.write(state) = match selection.as_str() {
                    "image" => Cover::image(""),
                    "blank" => Cover::Blank,
                    "omit" => Cover::Omit,
                    _ => Cover::Template,
                });
            }>
                {[("template", "Use template cover"), ("image", "Image or PDF"), ("blank", "Blank page"), ("omit", "Omit cover")].into_iter().map(|(key, title)| view! {
                    <option value=key selected=move || choice() == key>{ui(title)}</option>
                }).collect_view()}
            </select>
        </label>
        <Show when=move || choice() == "image">
            <label>{ui(file_label)}
                <input type="text" aria-label=ui(file_label) placeholder="covers/cover.pdf"
                    prop:value=move || settings.with(|state| {
                        side.read(state).artwork().filter(|artwork| !artwork.embedded())
                            .map_or_else(String::new, |artwork| artwork.target.clone())
                    })
                    on:input=move |event| {
                        revision.update(|value| *value += 1);
                        upload_error.set(None);
                        settings.update(|state| side.write(state).set_target(event_target_value(&event)));
                    } />
            </label>
            {move || project_artwork_owner.get().map(|owner| view! {
                <crate::include_panel::ProjectAssetPicker owner label=project_label kind=crate::project::ProjectFileKind::Artwork
                    choose=Callback::new(move |path| {
                        revision.update(|value| *value += 1);
                        let error = settings.try_update(|state| side.write(state).set_project_target(path))
                            .and_then(|result| result.err());
                        upload_error.set(error);
                    }) />
            })}
            {move || settings.with(|state| {
                side.read(state).artwork().filter(|artwork| artwork.embedded())
                    .map(|artwork| if artwork.is_pdf() { "Embedded cover PDF" } else { "Embedded cover image" })
            }).map(|description| view! { <small>{description}</small> })}
            <button type="button" class="button" on:click=move |_| {
                if let Some(input) = picker.get() {
                    input.click();
                }
            }>{ui(upload_label)}</button>
            <input type="file" accept=".pdf,application/pdf,image/png,image/jpeg,image/svg+xml" node_ref=picker on:change=move |event| {
                let Some(input) = event.target().and_then(|target| target.dyn_into::<HtmlInputElement>().ok()) else { return; };
                let Some(file) = input.files().and_then(|files| files.item(0)) else { return; };
                input.set_value("");
                upload_error.set(None);
                revision.update(|value| *value += 1);
                let reading = revision.get_untracked();
                pending.update(|value| *value += 1);
                spawn_local(async move {
                    let pdf = file.type_() == "application/pdf" || file.name().rsplit_once('.')
                        .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("pdf"));
                    let data = if pdf {
                        crate::storage::read_data_url(&file).await
                            .map_err(|_| "Could not read the selected cover PDF.".to_string())
                    } else {
                        crate::storage::load_image_file(file).await.map(|image| image.data)
                    };
                    pending.try_update(|value| *value -= 1);
                    if revision.try_get_untracked() != Some(reading) {
                        return;
                    }
                    let message = data.and_then(|data| settings.try_update(|state| {
                        let cover = side.write(state);
                        if pdf { cover.set_embedded_pdf(&data) } else { cover.set_embedded_image(data) }
                    }).unwrap_or(Ok(()))).err();
                    upload_error.set(message);
                });
            } />
            {move || upload_error.get().map(|message| view! {
                <small class="image-error" role="alert">{ui(message)}</small>
            })}
        </Show>
        <Show when=is_pdf>
            <label>{ui(page_label)}
                <input type="number" min="1" max="4294967295" aria-label=ui(page_label)
                    placeholder=move || page_field().1
                    prop:value=move || page_field().0
                    on:input=move |event| settings.update(|state| {
                        if let Cover::Image { requested_page, .. } = side.write(state) {
                            *requested_page = Some(event_target_value(&event));
                        }
                    }) />
            </label>
        </Show>
        <Show when=move || settings.with(|state| side.read(state).artwork()
            .is_some_and(ArtworkImage::has_image_layout))>
            <ArtworkLayoutFields settings error location=ArtworkSlot::Cover(side) label />
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_reopens_a_page_from_an_existing_background_pdf() {
        let source = "= Guide\r\n:page-background-image: image:stock.pdf[page='1',keep=metadata]\r\n\r\nKeep this paragraph.  \r\n";
        let mut layout = read(source);
        layout.artwork_pages[2] = Some("2".into());
        let updated = apply(source, &layout).unwrap();
        assert_eq!(updated, source.replace("page='1'", "page='2'"));
        assert_eq!(
            read(&updated).artwork[2].as_ref().unwrap().option("page"),
            "2"
        );
    }

    #[test]
    fn keeps_an_orientation_pair_with_its_existing_artwork_attributes() {
        let portrait = "../stationery/Workshop portrait.svg";
        let landscape = "../stationery/Workshop landscape.svg";
        let target = layout_artwork_target(portrait, landscape).unwrap();
        let prior = ArtworkImage::read("image:old.svg[keep='a,b',position=top left,fit=none]");
        let artwork = prior.with_project_target(target).unwrap();
        assert_eq!(
            artwork.to_attribute(),
            r"image:{docdir}/../stationery/Workshop \{page-layout}.svg[keep='a,b',position=top left,fit=none]"
        );
        assert_eq!(
            artwork.layout_files(),
            Some([portrait.into(), landscape.into()])
        );
        assert!(layout_artwork_target(portrait, "../stationery/Other landscape.svg").is_none());
        assert!(layout_artwork_target("{place}/portrait.svg", "{place}/landscape.svg").is_none());
    }

    #[test]
    fn edits_only_the_artwork_placement_options_the_writer_changed() {
        let source = "= Guide\r\n:title-logo-image: image::logo.png[Logo,80,60, align=left,top=10vh,custom=\"a,b\"]\r\n:page-background-image: image:back.png[fit=contain, note='a,b']\r\n\r\nBody.\r\n";
        assert_eq!(apply(source, &read(source)).unwrap(), source);
        let mut properties = read(source);
        let logo = properties.artwork[0].as_mut().unwrap();
        logo.set_option("align", "right").unwrap();
        logo.set_option("top", "20vh").unwrap();
        logo.set_option("pdfwidth", "20vw").unwrap();
        let background = properties.artwork[2].as_mut().unwrap();
        background.set_option("fit", "none").unwrap();
        background.set_option("position", "left top").unwrap();
        background.set_option("pdfwidth", "24mm").unwrap();
        assert_eq!(
            apply(source, &properties).unwrap(),
            source
                .replace(
                    "align=left,top=10vh,custom=\"a,b\"",
                    "align=right,top=20vh,custom=\"a,b\",pdfwidth=20vw"
                )
                .replace(
                    "fit=contain, note='a,b'",
                    "fit=none, note='a,b',position=left top,pdfwidth=24mm"
                )
        );
        assert_eq!(position_choice("bottom left"), Some("left bottom"));
        assert_eq!(position_choice("center left"), Some("left"));
    }

    #[test]
    fn wraps_document_relative_artwork_without_changing_its_asset_directory() {
        let source = "= Guide\n:imagesdir: assets\n:title-logo-image: logo.png\n\nBody.\n";
        let mut properties = read(source);
        let logo = properties.artwork[0].as_mut().unwrap();
        logo.set_option("align", "right").unwrap();
        logo.set_option("pdfwidth", "1in").unwrap();
        assert_eq!(
            apply(source, &properties).unwrap(),
            source.replace(
                "logo.png",
                "image:{docdir}/logo.png[align=right,pdfwidth=1in]"
            )
        );
    }

    #[test]
    fn replaces_artwork_without_changing_imported_image_options() {
        let source = "= Guide\r\n:title-logo-image: image:old.png[pdfwidth=30%,align=center,top=15%]\r\n:page-background-image-verso: none\r\n\r\nBody.\r\n";
        let mut properties = read(source);
        assert_eq!(apply(source, &properties).unwrap(), source);
        properties.artwork[0].as_mut().unwrap().target = "new.png".into();
        assert_eq!(
            apply(source, &properties).unwrap(),
            source.replace("old.png", "new.png")
        );
        properties.artwork[0] = None;
        assert_eq!(
            apply(source, &properties).unwrap(),
            "= Guide\r\n:page-background-image-verso: none\r\n\r\nBody.\r\n"
        );
    }

    #[test]
    fn keeps_an_imported_publishing_layout_byte_exact_on_noop() {
        let source = "= Guide\r\nRae Example\r\nv2.0, 2026-01-15: Draft\r\n:pdf-theme: my-theme.yml  \r\n:pdf-themesdir: themes\r\n:title-page:\r\n:front-cover-image: image:cover.pdf[page=2]\r\n:back-cover-image: ~\r\n:pdf-page-margin: [1in, 0.5in]\r\n:!pagenums:\r\n\r\nBody.  \r\n";
        let layout = read(source);
        assert_eq!(layout.title_page, TitlePage::Dedicated);
        assert_eq!(layout.front_cover, Cover::image("image:cover.pdf[page=2]"));
        assert_eq!(layout.back_cover, Cover::Omit);
        assert_eq!(layout.margins, "1in 0.5in");
        assert!(!layout.page_numbers);
        assert_eq!(apply(source, &layout).unwrap(), source);
    }

    #[test]
    fn selects_two_cover_pdf_pages_and_preserves_every_other_option() {
        let source = "= Guide\r\nRae Example\r\nv2.0, 2025-01-01: Draft\r\n:front-cover-image: image:source.pdf[Cover art, keep=\"a,b\", page='1', format=pdf]\r\n:back-cover-image: image:source.pdf[page=2, keep=metadata]\r\n:imagesdir: nested\r\n\r\nBody.  \r\n";
        let mut layout = read(source);
        assert_eq!(apply(source, &layout).unwrap(), source);
        let Cover::Image { requested_page, .. } = &mut layout.front_cover else {
            panic!("the imported front cover is an image");
        };
        *requested_page = Some("2".into());
        let Cover::Image { requested_page, .. } = &mut layout.back_cover else {
            panic!("the imported back cover is an image");
        };
        *requested_page = Some("3".into());
        let updated = apply(source, &layout).unwrap();
        assert_eq!(
            updated,
            source
                .replace("page='1'", "page='2'")
                .replace("page=2,", "page=3,")
        );

        let mut layout = read(&updated);
        let Cover::Image { requested_page, .. } = &mut layout.front_cover else {
            panic!("the saved front cover is an image");
        };
        *requested_page = Some(String::new());
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            updated.replace(", page='2'", "")
        );
    }

    #[test]
    fn adding_a_cover_pdf_page_keeps_its_document_relative_path() {
        let source =
            "= Guide\n:front-cover-image: covers/manual.pdf\n:imagesdir: unrelated\n\nBody.\n";
        let mut layout = read(source);
        let Cover::Image { requested_page, .. } = &mut layout.front_cover else {
            panic!("the imported front cover is an image");
        };
        *requested_page = Some("0".into());
        assert!(apply(source, &layout).is_err_and(|error| error.contains("positive page number")));
        let Cover::Image { requested_page, .. } = &mut layout.front_cover else {
            unreachable!();
        };
        *requested_page = Some("3".into());
        assert_eq!(
            apply(source, &layout).unwrap(),
            source.replace(
                "covers/manual.pdf",
                "image:{docdir}/covers/manual.pdf[page=3]"
            )
        );
        assert!(!ArtworkImage::read("image:raster.pdf[format=png]").is_pdf());
        assert!(ArtworkImage::read("image:unknown.asset[format=pdf]").is_pdf());
    }

    #[test]
    fn replacing_a_linked_project_cover_keeps_its_other_options_and_document_base() {
        let mut cover =
            Cover::image("image:old.pdf[Cover art, keep=\"a,b\", page='3', format=pdf]");
        cover
            .set_project_target("../art/Spare cover.PDF".into())
            .unwrap();
        let edited = cover.artwork().unwrap();
        assert_eq!(edited.target, "{docdir}/../art/Spare cover.PDF");
        assert_eq!(edited.option("page"), "3");
        assert_eq!(edited.option("keep"), "a,b");
        assert!(edited.is_pdf());
        cover
            .set_project_target("../art/Print cover.JPG".into())
            .unwrap();
        let edited = cover.artwork().unwrap();
        assert_eq!(edited.target, "{docdir}/../art/Print cover.JPG");
        assert!(edited.option("page").is_empty());
        assert!(edited.option("format").is_empty());
        assert_eq!(edited.option("keep"), "a,b");
        assert!(!edited.is_pdf());
    }

    #[test]
    fn formats_each_raster_cover_through_the_shared_artwork_properties() {
        let source = "= Guide\r\n:front-cover-image: image:cover.png[Front art, keep=\"a,b\", fit='none', position='top left', pdfwidth=80pt]\r\n:back-cover-image: image:last.png[Back art, fit=none, position=right bottom, pdfwidth=64pt]\r\n\r\nBody.  \r\n";
        let front = ArtworkSlot::Cover(CoverSide::Front);
        let back = ArtworkSlot::Cover(CoverSide::Back);
        let mut layout = read(source);
        assert_eq!(apply(source, &layout).unwrap(), source);
        let front_artwork = front.image_mut(&mut layout).unwrap();
        front_artwork
            .set_option("position", "right bottom")
            .unwrap();
        front_artwork.set_option("pdfwidth", "160pt").unwrap();
        back.image_mut(&mut layout)
            .unwrap()
            .set_option("fit", "fill")
            .unwrap();

        let updated = apply(source, &layout).unwrap();
        assert_eq!(
            updated,
            source
                .replace("'top left'", "'right bottom'")
                .replace("80pt", "160pt")
                .replace("fit=none", "fit=fill")
        );
        let mut layout = read(&updated);
        assert_eq!(back.image(&layout).unwrap().option("pdfwidth"), "64pt");
        front
            .image_mut(&mut layout)
            .unwrap()
            .set_option("pdfwidth", "-20pt")
            .unwrap();
        assert!(apply(&updated, &layout).is_err_and(|error| error.contains("positive PDF width")));
    }

    #[test]
    fn embeds_a_cover_pdf_using_the_publishers_data_uri_and_preserves_page_options() {
        let source = "= Guide\r\n:front-cover-image: image:old.pdf[Cover art, keep=\"a,b\", page='3']\r\n\r\nText.\r\n";
        let mut layout = read(source);
        assert!(
            layout
                .front_cover
                .set_embedded_pdf("data:application/pdf;base64,NotAPdf")
                .is_err()
        );
        assert_eq!(apply(source, &layout).unwrap(), source);
        // FileReader normally labels these bytes application/pdf. An
        // untyped local file can also arrive as application/octet-stream.
        layout
            .front_cover
            .set_embedded_pdf("data:application/octet-stream;base64,JVBERi0xLjQ=")
            .unwrap();
        let updated = apply(source, &layout).unwrap();
        assert_eq!(
            updated,
            source.replace("old.pdf", "data:image/pdf;base64,JVBERi0xLjQ=")
        );
        let mut reopened = read(&updated);
        let Cover::Image {
            artwork,
            requested_page,
        } = &mut reopened.front_cover
        else {
            panic!("the embedded cover is available after reopening");
        };
        assert!(artwork.embedded() && artwork.is_pdf());
        assert_eq!(artwork.option("page"), "3");
        *requested_page = Some("2".into());
        assert_eq!(
            apply(&updated, &reopened).unwrap(),
            updated.replace("page='3'", "page='2'")
        );
    }

    #[test]
    fn preserves_imported_output_modes_and_changes_only_the_chosen_attributes() {
        assert_eq!(
            read_with_running_fields(
                "= Guide\n\nBody.\n",
                &[
                    "media".into(),
                    "show-link-uri".into(),
                    "document-number".into()
                ],
            )
            .running_fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>(),
            ["document-number"],
        );
        for authored in [":!media:", ":media: {publishing-mode}", ":media: custom"] {
            let source = format!(
                "= Guide\r\n:publishing-mode: print\r\n{authored}\r\n:!show-link-uri:\r\n\r\nBody.  \r\n"
            );
            let mut layout = read(&source);
            assert_eq!(layout.output_mode.choice(&PDF_OUTPUT_MODES), "saved");
            assert_eq!(layout.link_addresses, PdfFlag::Disabled);
            assert_eq!(apply(&source, &layout).unwrap(), source);
            layout.output_mode = PdfChoice::Authored(Some("prepress".into()));
            layout.link_addresses = PdfFlag::Enabled;
            let updated = apply(&source, &layout).unwrap();
            assert_eq!(
                updated,
                "= Guide\r\n:publishing-mode: print\r\n:media: prepress\r\n:show-link-uri:\r\n\r\nBody.  \r\n"
            );
            assert_eq!(read(&updated), layout);
            layout.output_mode = PdfChoice::Default;
            layout.link_addresses = PdfFlag::Default;
            assert_eq!(
                apply(&updated, &layout).unwrap(),
                "= Guide\r\n:publishing-mode: print\r\n\r\nBody.  \r\n"
            );
        }
    }

    #[test]
    fn sets_web_address_prefix_visibility_without_rewriting_urls() {
        let body = "\r\nOpen https://example.net/direct and https://example.net/service[Service portal].\r\n";
        let attributes = "= Guide\r\n:media: print  \r\n:print-setting: short\r\n:show-link-uri:\r\n:hide-uri-scheme: {print-setting}  \r\n";
        let source = format!("{attributes}{body}");
        let mut layout = read(&source);
        assert_eq!(layout.link_prefixes, PdfFlag::Enabled);
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.link_prefixes = PdfFlag::Disabled;
        let full = apply(&source, &layout).unwrap();
        assert_eq!(
            full,
            source.replace(":hide-uri-scheme: {print-setting}", ":!hide-uri-scheme:")
        );
        layout.link_prefixes = PdfFlag::Default;
        let inherited = apply(&full, &layout).unwrap();
        assert_eq!(
            inherited,
            source.replace(":hide-uri-scheme: {print-setting}  \r\n", "")
        );
        layout.link_prefixes = PdfFlag::Enabled;
        let short = apply(&inherited, &layout).unwrap();
        assert_eq!(
            short,
            source.replace(":hide-uri-scheme: {print-setting}  ", ":hide-uri-scheme:")
        );
        assert_eq!(read(&short), layout);
    }

    #[test]
    fn sets_reference_names_independently_of_numbered_headings() {
        let body = "\r\n[#operations]\r\n= Operations\r\n\r\n[#inspection]\r\n== Inspection\r\n\r\nRead <<operations>>, <<inspection>>, <<lock>>, and <<forms>>.\r\n\r\n[#lock]\r\n=== Lock\r\n\r\nKeep this text.  \r\n\r\n[appendix]\r\n[#forms]\r\n== Forms\r\n";
        let attributes = "= Guide\r\n:doctype: book\r\n:sectnums:\r\n:partnums:\r\n:xrefstyle: short\r\n:chapter-number: 4\r\n:part-signifier: Unit\r\n:name-for-parts: Division\r\n";
        let source = format!("{attributes}:part-refsig: {{name-for-parts}}  \r\n{body}");
        let mut layout = read(&source);
        assert_eq!(
            layout.xref_names[3],
            LabelOverride::Label("Division".into())
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.xref_names = [
            LabelOverride::Disabled,
            LabelOverride::Label("Procedure".into()),
            LabelOverride::Label("Supplement".into()),
            LabelOverride::Label("Volume".into()),
        ];
        let changed = apply(&source, &layout).unwrap();
        assert_eq!(
            changed,
            format!(
                "{attributes}:part-refsig: pass:specialcharacters[Volume]  \r\n:!section-refsig:\r\n:chapter-refsig: pass:specialcharacters[Procedure]\r\n:appendix-refsig: pass:specialcharacters[Supplement]\r\n{body}"
            )
        );
        let rendered = asciidoc_html5::convert_with(
            &changed,
            &crate::render::preview_options().doctype("book"),
        );
        assert!(rendered.contains("Unit I: Operations"));
        assert!(rendered.contains("Appendix A: Forms"));
        assert!(rendered.contains(r##"href="#operations">Volume I"##));
        assert!(rendered.contains(r##"href="#inspection">Procedure 5"##));
        assert!(rendered.contains(r##"href="#lock">5.1"##));
        assert!(rendered.contains(r##"href="#forms">Supplement A"##));
        layout.xref_names = Default::default();
        assert_eq!(
            apply(&changed, &layout).unwrap(),
            format!("{attributes}{body}")
        );
        assert!(!valid_running_field("part-refsig"));
    }

    #[test]
    fn sets_document_reference_style_and_keeps_each_explicit_label_or_override() {
        let body = "\r\nRead <<verify>> and <<gauge>>.\r\n\r\nUse <<verify,the operator checklist>> or xref:gauge[xrefstyle=short].\r\n\r\n[#verify]\r\n== Verification\r\n\r\nKeep this text.  \r\n\r\n[#gauge]\r\n.Gauge position\r\nimage::gauge.png[]\r\n";
        let attributes = "= Guide\r\n:sectnums:\r\n:figure-number: 4\r\n:link-style: short\r\n";
        let source = format!("{attributes}:xrefstyle: {{link-style}}  \r\n{body}");
        let mut layout = read(&source);
        assert_eq!(
            layout.xref_style,
            PdfChoice::Resolved {
                authored: "{link-style}".into(),
                visible: "short".into()
            }
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.xref_style = PdfChoice::selected("full".into(), &XREF_LABEL_STYLES).unwrap();
        let changed = apply(&source, &layout).unwrap();
        assert_eq!(
            changed,
            source.replace(":xrefstyle: {link-style}", ":xrefstyle: full")
        );
        let rendered = asciidoc_html5::convert_with(&changed, &crate::render::preview_options());
        assert!(rendered.contains(r##"href="#verify">Section 1, &#8220;Verification&#8221;"##));
        assert!(rendered.contains(r##"href="#gauge">Figure 5, &#8220;Gauge position&#8221;"##));
        assert!(rendered.contains(r##"href="#verify">the operator checklist"##));
        assert!(rendered.contains(r##"href="#gauge">Figure 5</a>"##));
        layout.xref_style = PdfChoice::Default;
        assert_eq!(
            apply(&changed, &layout).unwrap(),
            format!("{attributes}{body}")
        );
        assert!(!valid_running_field("xrefstyle"));
    }

    #[test]
    fn sets_the_first_appendix_letter_across_alphabetic_carry() {
        for (letter, seed) in [
            ("A", "@"),
            ("Z", "Y"),
            ("AA", "Z"),
            ("AB", "AA"),
            ("AAA", "ZZ"),
            ("a", "`"),
            ("aa", "z"),
            ("ba", "az"),
        ] {
            assert_eq!(appendix_seed_before(letter).as_deref(), Some(seed));
            assert_eq!(next_appendix_letter(seed).as_deref(), Some(letter));
        }
        assert!(appendix_seed_before("Aa").is_none());
        assert!(appendix_seed_before("2").is_none());

        let body = "\r\nSee <<electrical>> and <<hydraulics>>.\r\n\r\n[appendix]\r\n[#electrical]\r\n== Electrical\r\n\r\n[appendix]\r\n[#hydraulics]\r\n== Hydraulics\r\n";
        let source = format!(
            "= Guide\r\n:sectnums:\r\n:xrefstyle: short\r\n:appendix-seed: Y\r\n:appendix-number: {{appendix-seed}}  \r\n{body}"
        );
        let mut layout = read(&source);
        assert_eq!(
            first_appendix_letter(&layout.appendix_number).as_deref(),
            Some("Z")
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.appendix_number = PdfChoice::Authored(appendix_seed_before("AB"));
        let updated = apply(&source, &layout).unwrap();
        assert_eq!(
            updated,
            source.replace(":appendix-number: {appendix-seed}", ":appendix-number: AA")
        );
        let rendered = asciidoc_html5::convert_with(&updated, &crate::render::preview_options());
        assert!(rendered.contains("Appendix AB: Electrical"));
        assert!(rendered.contains("Appendix AC: Hydraulics"));
        assert!(rendered.contains(r##"href="#electrical">Appendix AB"##));
        assert!(rendered.contains(r##"href="#hydraulics">Appendix AC"##));
        layout.appendix_number = PdfChoice::Default;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            source.replace(":appendix-number: {appendix-seed}  \r\n", "")
        );
        let existing = source.replace("{appendix-seed}", "β");
        assert_eq!(apply(&existing, &read(&existing)).unwrap(), existing);
    }

    #[test]
    fn sets_the_first_book_chapter_number_without_rewriting_sections_or_labels() {
        let body = "\r\n[#inspection]\r\n== Inspection\r\n\r\nSee <<follow-up>>.\r\n\r\n[#follow-up]\r\n== Follow-up\r\n\r\nRecord the equipment controls.  \r\n";
        let source = format!(
            "= Guide\r\n:doctype: book\r\n:sectnums:\r\n:chapter-seed: 4\r\n:chapter-number: {{chapter-seed}}  \r\n{body}"
        );
        let chapter = NumberedItem::Chapter as usize;
        let mut layout = read(&source);
        assert!(layout.book);
        assert_eq!(
            first_sequence_number(&layout.starting_numbers[chapter]),
            Some(5)
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.starting_numbers[chapter] = PdfChoice::Authored(Some("12".into()));
        let updated = apply(&source, &layout).unwrap();
        assert_eq!(
            updated,
            source.replace(":chapter-number: {chapter-seed}", ":chapter-number: 12")
        );
        layout.starting_numbers[chapter] = PdfChoice::Default;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            source.replace(":chapter-number: {chapter-seed}  \r\n", "")
        );
        assert!(!read(&source.replace(":doctype: book", ":doctype: article")).book);
    }

    #[test]
    fn sets_document_caption_labels_without_rewriting_seeds_or_local_overrides() {
        let body = "\r\nReread <<position>>, <<checks>> and <<pattern>>.\r\n\r\n[#position]\r\n.Orientation\r\nimage::gauge.png[]\r\n\r\n[#checks]\r\n.Procedure\r\n|===\r\n|Valve |Lock\r\n|===\r\n\r\n[caption=\"Local. \"]\r\n.Overrides this caption\r\n====\r\nKeep this example.  \r\n====\r\n\r\n[#pattern]\r\n.Record sample\r\n====\r\nRecord the equipment controls.\r\n====\r\n";
        let attributes = "= Guide\r\n:xrefstyle: short\r\n:house-figure: Plate\r\n:figure-number: 4\r\n:table-number: 6\r\n:example-number: 10\r\n";
        let source = format!(
            "{attributes}:figure-caption: {{house-figure}}  \r\n:table-caption: Data  \r\n{body}"
        );
        let mut layout = read(&source);
        assert_eq!(
            layout.caption_labels,
            [
                LabelOverride::Label("Plate".into()),
                LabelOverride::Label("Data".into()),
                LabelOverride::Default,
                LabelOverride::Default
            ]
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.caption_labels = [
            LabelOverride::Label("Drawing <12> & {review}".into()),
            LabelOverride::Label(String::new()),
            LabelOverride::Label("Sample".into()),
            LabelOverride::Default,
        ];
        let changed = apply(&source, &layout).unwrap();
        assert_eq!(
            changed,
            format!(
                "{attributes}:figure-caption: pass:specialcharacters[Drawing <12> & {{review}}]  \r\n:table-caption:   \r\n:example-caption: pass:specialcharacters[Sample]\r\n{body}"
            )
        );
        let rendered = asciidoc_html5::convert_with(&changed, &crate::render::preview_options());
        assert!(rendered.contains("Drawing &lt;12&gt; &amp; {review} 5. Orientation"));
        assert!(rendered.contains(" 7. Procedure"));
        assert!(rendered.contains("Sample 11. Record sample"));
        assert!(rendered.contains("Local. Overrides this caption"));
        layout.caption_labels[2] = LabelOverride::Disabled;
        assert_eq!(
            apply(&changed, &layout).unwrap(),
            changed.replace(
                ":example-caption: pass:specialcharacters[Sample]",
                ":!example-caption:"
            )
        );
        layout.caption_labels = Default::default();
        assert_eq!(
            apply(&changed, &layout).unwrap(),
            format!("{attributes}{body}")
        );
    }

    #[test]
    fn sets_document_icon_mode_without_rewriting_related_assets_or_captions() {
        let attributes = "= Guide\r\n:icon-style: svg\r\n:icons: {icon-style}  \r\n:iconsdir: assets/symbols\r\n:warning-caption: Alert\r\n";
        let body = "\r\nWARNING: Protect the equipment.  \r\n";
        let original = format!("{attributes}{body}");
        let mut layout = read(&original);
        assert_eq!(layout.icon_display, IconDisplay::Images);
        assert_eq!(apply(&original, &layout).unwrap(), original);
        let render = |source| crate::render::render(source, true).html;
        assert!(render(&original).contains("assets/symbols/warning.svg"));

        layout.icon_display = IconDisplay::Font;
        let font = apply(&original, &layout).unwrap();
        assert_eq!(
            font,
            original.replace(":icons: {icon-style}", ":icons: font")
        );
        assert!(render(&font).contains("class=\"fa icon-warning\" title=\"Alert\""));

        layout.icon_display = IconDisplay::Text;
        let text = apply(&font, &layout).unwrap();
        assert_eq!(text, original.replace(":icons: {icon-style}", ":!icons:"));
        assert!(render(&text).contains("class=\"title\">Alert</div>"));

        layout.icon_display = IconDisplay::Default;
        assert_eq!(
            apply(&text, &layout).unwrap(),
            original.replace(":icons: {icon-style}  \r\n", "")
        );

        layout.icon_display = IconDisplay::Images;
        let image = apply(&text, &layout).unwrap();
        assert_eq!(
            image,
            original.replace(":icons: {icon-style}", ":icons: image")
        );
        assert!(render(&image).contains("assets/symbols/warning.png"));
    }

    #[test]
    fn sets_the_default_font_icon_set_without_touching_other_declarations() {
        let source = concat!(
            "= Guide\r\n:icons: font\r\n:house-face: far\r\n:icon-set: {house-face}  \r\n",
            "\r\nDefault icon:heart[], explicit icon:heart@far[].  \r\n",
            "\r\n:icon-set: fab\r\n\r\nAn independent icon:github[].\r\n",
        );
        let mut layout = read(source);
        assert_eq!(
            layout.font_icon_set,
            PdfChoice::Resolved {
                authored: "{house-face}".into(),
                visible: "far".into(),
            }
        );
        assert_eq!(apply(source, &layout).unwrap(), source);

        layout.font_icon_set = PdfChoice::Authored(Some("fas".into()));
        let updated = apply(source, &layout).unwrap();
        assert_eq!(
            updated,
            source.replace(":icon-set: {house-face}", ":icon-set: fas")
        );

        layout.font_icon_set = PdfChoice::Default;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            source.replace(":icon-set: {house-face}  \r\n", "")
        );
        layout.font_icon_set = PdfChoice::Authored(Some("unknown".into()));
        assert!(apply(source, &layout).is_err());

        let imported = source.replace("{house-face}", "fi");
        assert_eq!(apply(&imported, &read(&imported)).unwrap(), imported);
        assert!(!valid_running_field("icon-set"));
    }

    #[test]
    fn sets_project_icon_folder_and_file_type_without_rewriting_the_mode_alias() {
        let body = "\r\nWARNING: Use the fixture.  \r\n";
        let source = format!(
            "= Guide\r\n:icon-folder: ../art/a\r\n:icon-format: png\r\n:icons: image\r\n:iconsdir: {{icon-folder}}  \r\n:icontype: {{icon-format}}  \r\n{body}"
        );
        let mut layout = read(&source);
        assert_eq!(
            layout.icon_folder,
            PdfChoice::Resolved {
                authored: "{icon-folder}".into(),
                visible: "../art/a".into()
            }
        );
        assert_eq!(
            layout.icon_file_type,
            PdfChoice::Resolved {
                authored: "{icon-format}".into(),
                visible: "png".into()
            }
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);

        layout.icon_folder = PdfChoice::Authored(Some("../art/new-icons".into()));
        layout.icon_file_type = PdfChoice::Authored(Some("svg".into()));
        let selected = apply(&source, &layout).unwrap();
        assert_eq!(
            selected,
            source
                .replace(":iconsdir: {icon-folder}", ":iconsdir: ../art/new-icons")
                .replace(":icontype: {icon-format}", ":icontype: svg")
        );
        let rendered = crate::render::render(&selected, true).html;
        assert!(
            rendered.contains("../art/new-icons/warning.svg"),
            "{rendered}"
        );

        layout.icon_folder = PdfChoice::Authored(Some(".".into()));
        assert_eq!(
            apply(&selected, &layout).unwrap(),
            selected.replace("../art/new-icons", ".")
        );
        layout.icon_folder = PdfChoice::Authored(Some("../art/new icons".into()));
        assert!(
            apply(&selected, &layout)
                .unwrap_err()
                .contains("folder path containing spaces")
        );
        let imported_spaces = selected.replace("../art/new-icons", "../art/new icons");
        assert_eq!(
            apply(&imported_spaces, &read(&imported_spaces)).unwrap(),
            imported_spaces
        );
        layout.icon_folder = PdfChoice::Authored(Some("https://example.test/icons".into()));
        assert!(apply(&selected, &layout).is_err());
        layout.icon_folder = PdfChoice::Authored(Some("{indirect-folder}".into()));
        assert!(apply(&selected, &layout).is_err());

        layout.icon_folder = PdfChoice::Default;
        layout.icon_file_type = PdfChoice::Default;
        assert_eq!(
            apply(&selected, &layout).unwrap(),
            format!(
                "= Guide\r\n:icon-folder: ../art/a\r\n:icon-format: png\r\n:icons: image\r\n{body}"
            )
        );
    }

    #[test]
    fn sets_admonition_captions_without_changing_icons_or_local_overrides() {
        let attributes = "= Guide\r\n:advisory-name: Advisory\r\n:tip-caption: Shortcut\r\n:important-caption: Required\r\n:note-caption: {advisory-name}  \r\n:!icons:\r\n";
        let body = "\r\nNOTE: Check the label.\r\n\r\nWARNING: Keep the cover closed.\r\n\r\n:warning-caption: Local warning\r\n\r\nWARNING: Apply the local procedure.  \r\n";
        let source = format!("{attributes}{body}");
        let mut layout = read(&source);
        assert_eq!(
            layout.admonition_captions,
            [
                LabelOverride::Label("Advisory".into()),
                LabelOverride::Label("Shortcut".into()),
                LabelOverride::Label("Required".into()),
                LabelOverride::Default,
                LabelOverride::Default,
            ]
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.admonition_captions[1] = LabelOverride::Default;
        layout.admonition_captions[4] = LabelOverride::Label("Care <12> & {review}".into());
        let changed = apply(&source, &layout).unwrap();
        assert_eq!(
            changed,
            format!(
                "{}:warning-caption: pass:specialcharacters[Care <12> & {{review}}]\r\n{body}",
                attributes.replace(":tip-caption: Shortcut\r\n", "")
            )
        );
        assert_eq!(read(&changed), layout);
        let rendered = asciidoc_html5::convert_with(&changed, &crate::render::preview_options());
        assert!(rendered.contains("<div class=\"title\">Care &lt;12&gt; &amp; {review}</div>"));
        assert!(rendered.contains("<div class=\"title\">Local warning</div>"));
        layout.admonition_captions = Default::default();
        assert_eq!(
            apply(&changed, &layout).unwrap(),
            format!("= Guide\r\n:advisory-name: Advisory\r\n:!icons:\r\n{body}")
        );
    }

    #[test]
    fn hides_and_restores_an_admonition_caption_with_native_empty_syntax() {
        let body = "\r\nWARNING: Use the fixture.\r\n\r\n:warning-caption: Local alert\r\n\r\nWARNING: Inspect the fixture.\r\n";
        let source = format!(
            "= Guide\r\n:warning-word: Alert\r\n:warning-caption: {{warning-word}}  \r\n{body}"
        );
        let mut layout = read(&source);
        layout.admonition_captions[4] = LabelOverride::Label(String::new());
        let hidden = apply(&source, &layout).unwrap();
        assert_eq!(hidden, source.replace("{warning-word}", ""));
        assert_eq!(read(&hidden), layout);
        let visible = asciidoc_html5::convert_with(&hidden, &crate::render::preview_options());
        assert!(visible.contains("<div class=\"title\"></div>"));
        assert!(visible.contains("<div class=\"title\">Local alert</div>"));

        layout.admonition_captions[4] = LabelOverride::Default;
        let reset = apply(&hidden, &layout).unwrap();
        assert_eq!(reset, format!("= Guide\r\n:warning-word: Alert\r\n{body}"));
        assert!(
            asciidoc_html5::convert_with(&reset, &crate::render::preview_options())
                .contains("<div class=\"title\">Warning</div>")
        );
    }

    #[test]
    fn sets_a_literal_listing_caption_and_its_own_numbering() {
        let body = "\r\nSee <<reset>> and <<follow-up>>.\r\n\r\n[#reset]\r\n.Reset valve\r\n[source,shell]\r\n----\r\nconfirm valve\r\n----\r\n\r\n[#follow-up]\r\n.Verify position\r\n[listing]\r\n....\r\nVerify the pressure.  \r\n....\r\n";
        let source = format!(
            "= Guide\r\n:xrefstyle: short\r\n:code-label: Procedure\r\n:code-seed: 4\r\n:listing-caption: {{code-label}}  \r\n:listing-number: {{code-seed}}  \r\n{body}"
        );
        let listing = NumberedItem::Listing as usize;
        let label = CAPTION_SPECS
            .iter()
            .position(|spec| matches!(spec.item, NumberedItem::Listing))
            .unwrap();
        let mut layout = read(&source);
        assert_eq!(
            layout.caption_labels[label],
            LabelOverride::Label("Procedure".into())
        );
        assert_eq!(
            first_sequence_number(&layout.starting_numbers[listing]),
            Some(5)
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.caption_labels[label] = LabelOverride::Label("Checklist <12> & {review}".into());
        layout.starting_numbers[listing] = PdfChoice::Authored(Some("8".into()));
        let updated = apply(&source, &layout).unwrap();
        assert_eq!(
            updated,
            source
                .replace(
                    ":listing-caption: {code-label}",
                    ":listing-caption: pass:specialcharacters[Checklist <12> & {review}]"
                )
                .replace(":listing-number: {code-seed}", ":listing-number: 8")
        );
        let rendered = asciidoc_html5::convert_with(&updated, &crate::render::preview_options());
        assert!(rendered.contains("Checklist &lt;12&gt; &amp; {review} 9. Reset valve"));
        assert!(rendered.contains("Checklist &lt;12&gt; &amp; {review} 10. Verify position"));
        assert!(rendered.contains(r##"href="#reset">Checklist &lt;12&gt; &amp; {review} 9"##));
        assert!(rendered.contains(r##"href="#follow-up">Checklist &lt;12&gt; &amp; {review} 10"##));
        layout.caption_labels[label] = LabelOverride::Disabled;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            updated.replace(
                ":listing-caption: pass:specialcharacters[Checklist <12> & {review}]",
                ":!listing-caption:"
            )
        );
        layout.caption_labels[label] = LabelOverride::Label(String::new());
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            updated.replace(
                ":listing-caption: pass:specialcharacters[Checklist <12> & {review}]",
                ":listing-caption: "
            )
        );
        let empty = source.replace(":listing-caption: {code-label}", ":listing-caption:");
        assert_eq!(apply(&empty, &read(&empty)).unwrap(), empty);
    }

    #[test]
    fn sets_independent_caption_start_numbers_and_updates_link_labels() {
        let body = "\r\nReread <<position>>, <<checks>> and <<pattern>>.\r\n\r\n[#position]\r\n.Orientation\r\nimage::gauge.png[]\r\n\r\n[#checks]\r\n.Procedure\r\n|===\r\n|Valve |Lock\r\n|===\r\n\r\n[#pattern]\r\n.Record sample\r\n====\r\nRecord the equipment controls.  \r\n====\r\n";
        let source = format!(
            "= Guide\r\n:xrefstyle: short\r\n:caption-seed: 4\r\n:figure-number: {{caption-seed}}  \r\n:table-number: 6  \r\n:example-number: 10  \r\n{body}"
        );
        let mut layout = read(&source);
        let caption_items = [
            NumberedItem::Figure,
            NumberedItem::Table,
            NumberedItem::Example,
        ];
        let first = |layout: &PublishingLayout| {
            caption_items.map(|item| first_sequence_number(&layout.starting_numbers[item as usize]))
        };
        assert_eq!(first(&layout), [Some(5), Some(7), Some(11)]);
        assert_eq!(apply(&source, &layout).unwrap(), source);
        for (item, seed) in caption_items.into_iter().zip(["8", "12", "2"]) {
            layout.starting_numbers[item as usize] = PdfChoice::Authored(Some(seed.into()));
        }
        let updated = apply(&source, &layout).unwrap();
        assert_eq!(
            updated,
            source
                .replace(":figure-number: {caption-seed}", ":figure-number: 8")
                .replace(":table-number: 6", ":table-number: 12")
                .replace(":example-number: 10", ":example-number: 2")
        );
        assert_eq!(first(&read(&updated)), [Some(9), Some(13), Some(3)]);
        let rendered = asciidoc_html5::convert_with(&updated, &crate::render::preview_options());
        assert!(rendered.contains("Figure 9. Orientation"));
        assert!(rendered.contains("Table 13. Procedure"));
        assert!(rendered.contains("Example 3. Record sample"));
        assert!(rendered.contains(r##"href="#position">Figure 9"##));
        assert!(rendered.contains(r##"href="#checks">Table 13"##));
        assert!(rendered.contains(r##"href="#pattern">Example 3"##));

        layout.starting_numbers[NumberedItem::Table as usize] = PdfChoice::Default;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            updated.replace(":table-number: 12  \r\n", "")
        );
        assert!(!valid_running_field("figure-number"));
    }

    #[test]
    fn sets_the_first_footnote_number_without_rewriting_named_references() {
        let body = "\r\nRead.footnote:station[Lock the control panel.]\r\n\r\nRepeat.footnote:station[]\r\n\r\nCall.footnote:review[Call the duty technician.]  \r\n";
        let source =
            format!("= Guide\r\n:note-seed: 4\r\n:footnote-number: {{note-seed}}  \r\n{body}");
        let mut layout = read(&source);
        let footnote = NumberedItem::Footnote as usize;
        assert_eq!(
            first_sequence_number(&layout.starting_numbers[footnote]),
            Some(5)
        );
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.starting_numbers[footnote] = PdfChoice::Authored(Some("8".into()));
        let updated = apply(&source, &layout).unwrap();
        assert_eq!(
            updated,
            source.replace(":footnote-number: {note-seed}", ":footnote-number: 8")
        );
        assert_eq!(read(&updated), layout);
        let rendered = asciidoc_html5::convert_with(&updated, &crate::render::preview_options());
        assert_eq!(rendered.matches("href=\"#_footnotedef_9\"").count(), 2);
        assert!(rendered.contains("href=\"#_footnotedef_10\""));
        layout.starting_numbers[footnote] = PdfChoice::Invalid;
        assert!(apply(&source, &layout).is_err());
        layout.starting_numbers[footnote] = PdfChoice::Default;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            source.replace(":footnote-number: {note-seed}  \r\n", "")
        );
        assert!(!valid_running_field("footnote-number"));
    }

    #[test]
    fn sets_a_literal_pdf_footnotes_heading_and_preserves_imported_reference_bytes() {
        let source = "= Guide\r\n:doctype: book\r\n:group-label: Maintenance notes\r\n:footnotes-title: {group-label}  \r\n\r\n== Inspection\r\n\r\nRead.footnote:station[Lock the control panel.]  \r\n";
        let mut layout = read(source);
        assert_eq!(layout.footnotes_title.as_deref(), Some("Maintenance notes"));
        assert_eq!(apply(source, &layout).unwrap(), source);
        layout.footnotes_title = Some("Inspection <12> & {group-label} [review]".into());
        let updated = apply(source, &layout).unwrap();
        assert_eq!(updated, source.replace(
            ":footnotes-title: {group-label}",
            ":footnotes-title: pass:specialcharacters[Inspection <12> & {group-label} [review]]",
        ));
        assert_eq!(read(&updated), layout);
        layout.footnotes_title = None;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            source.replace(":footnotes-title: {group-label}  \r\n", ""),
        );
        assert!(!valid_running_field("footnotes-title"));
    }

    #[test]
    fn sets_minimum_pdf_version_without_rewriting_saved_references() {
        for authored in [
            ":pdf-version: {house-version}",
            ":pdf-version: 2.0",
            ":!pdf-version:",
        ] {
            let source = format!(
                "= Guide\r\n:house-version: 1.5\r\n{authored}\r\n:media: prepress\r\n\r\nBody.  \r\n"
            );
            let mut layout = read(&source);
            assert_eq!(layout.pdf_version.choice(&PDF_VERSIONS), "saved");
            if authored == ":pdf-version: {house-version}" {
                assert_eq!(
                    layout.pdf_version,
                    PdfChoice::Resolved {
                        authored: "{house-version}".into(),
                        visible: "1.5".into(),
                    }
                );
            }
            assert_eq!(apply(&source, &layout).unwrap(), source);
            layout.pdf_version = PdfChoice::selected("1.7".into(), &PDF_VERSIONS).unwrap();
            let updated = apply(&source, &layout).unwrap();
            assert_eq!(updated, source.replace(authored, ":pdf-version: 1.7"));
            assert_eq!(read(&updated), layout);
            layout.pdf_version = PdfChoice::Default;
            assert_eq!(
                apply(&updated, &layout).unwrap(),
                source.replace(&format!("{authored}\r\n"), "")
            );
        }
        assert!(PdfChoice::selected("2.0".into(), &PDF_VERSIONS).is_none());
        assert!(!valid_running_field("pdf-version"));
    }

    #[test]
    fn sets_reproducibility_without_rewriting_an_unchanged_flag_expression() {
        let source = "= Guide\r\n:build-policy: retained\r\n:reproducible: {build-policy}  \r\n:producer: Service Desk\r\n:compress:\r\n\r\nBody.  \r\n";
        let mut layout = read(source);
        assert_eq!(layout.pdf_reproducibility, PdfFlag::Enabled);
        assert_eq!(apply(source, &layout).unwrap(), source);
        layout.pdf_reproducibility = PdfFlag::Disabled;
        let disabled = apply(source, &layout).unwrap();
        assert_eq!(
            disabled,
            source.replace(":reproducible: {build-policy}", ":!reproducible:")
        );
        layout.pdf_reproducibility = PdfFlag::Enabled;
        assert_eq!(
            apply(&disabled, &layout).unwrap(),
            source.replace(":reproducible: {build-policy}", ":reproducible:"),
        );
        layout.pdf_reproducibility = PdfFlag::Default;
        assert_eq!(
            apply(&disabled, &layout).unwrap(),
            source.replace(":reproducible: {build-policy}  \r\n", ""),
        );
        assert!(!valid_running_field("reproducible"));
    }

    #[test]
    fn sets_pdf_compression_without_rewriting_imported_flags_or_body() {
        for (authored, expected, changed, declaration) in [
            (
                ":compress!:  ",
                PdfFlag::Disabled,
                PdfFlag::Enabled,
                ":compress:  ",
            ),
            (
                ":!compress:",
                PdfFlag::Disabled,
                PdfFlag::Enabled,
                ":compress:",
            ),
            (
                ":compress: {existing-value}  ",
                PdfFlag::Enabled,
                PdfFlag::Disabled,
                ":!compress:  ",
            ),
        ] {
            let source = format!("= Guide\r\n{authored}\r\n:unrelated: yes\r\n\r\nBody.  \r\n");
            let mut layout = read(&source);
            assert_eq!(layout.pdf_compression, expected);
            assert_eq!(apply(&source, &layout).unwrap(), source);
            layout.pdf_compression = changed;
            let updated = apply(&source, &layout).unwrap();
            assert_eq!(updated, source.replace(authored, declaration));
            assert_eq!(read(&updated), layout);
            layout.pdf_compression = PdfFlag::Default;
            assert_eq!(
                apply(&updated, &layout).unwrap(),
                "= Guide\r\n:unrelated: yes\r\n\r\nBody.  \r\n",
            );
        }
        assert!(!valid_running_field("compress"));
    }

    #[test]
    fn edits_effective_metadata_as_literal_text_and_preserves_untouched_references() {
        let source = "= Guide\r\nHarper Jones\r\n:equipment: lifting arms\r\n:subject: Maintenance for {equipment}  \r\n:keywords: seals, hydraulic fluid  \r\n:publisher: Field Service\r\n:!producer:\r\n\r\nBody.  \r\n";
        let mut layout = read(source);
        assert_eq!(
            layout.pdf_metadata,
            [
                Some("Maintenance for lifting arms".into()),
                Some("seals, hydraulic fluid".into()),
                Some("Field Service".into()),
                Some(String::new()),
            ],
        );
        assert_eq!(apply(source, &layout).unwrap(), source);
        layout.pdf_metadata[0] = Some("Inspection <12> & {seals}".into());
        layout.pdf_metadata[3] = Some("Service Desk".into());
        let updated = apply(source, &layout).unwrap();
        assert_eq!(
            updated,
            source
                .replace(
                    "Maintenance for {equipment}",
                    "Inspection &#60;12&#62; &#38; &#123;seals&#125;"
                )
                .replace(":!producer:", ":producer: Service Desk"),
        );
        assert_eq!(read(&updated), layout);
        layout.pdf_metadata[0] = None;
        assert_eq!(
            apply(&updated, &layout).unwrap(),
            updated.replace(
                ":subject: Inspection &#60;12&#62; &#38; &#123;seals&#125;  \r\n",
                ""
            ),
        );

        let names = ["equipment".into(), "subject".into()];
        let mut layout = read_with_running_fields(source, &names);
        assert_eq!(layout.running_fields.len(), 1);
        layout.running_fields[0].value = Some("frames".into());
        let updated = apply(source, &layout).unwrap();
        assert_eq!(updated, source.replace("lifting arms", "frames"));
        assert_eq!(
            read(&updated).pdf_metadata[0].as_deref(),
            Some("Maintenance for frames")
        );
        assert_eq!(
            pdf_metadata_text("<strong> Review &amp;#60;12&amp;#62;</strong>&nbsp; now"),
            "Review <12> now"
        );
    }

    #[test]
    fn sets_pdf_text_alignment_with_exact_inheritance_and_block_alignment_preservation() {
        let body = "\r\nAn ordinary paragraph.\r\n\r\n[.text-left]\r\nKeep this independent.  \r\n";
        for authored in [
            ":!text-align:",
            ":text-align: {house-alignment}",
            ":text-align: custom",
            ":text-align:",
        ] {
            let source = format!("= Guide\r\n:house-alignment: right\r\n{authored}\r\n{body}");
            let mut layout = read(&source);
            assert_eq!(layout.text_alignment.choice(&PDF_TEXT_ALIGNMENTS), "saved");
            assert_eq!(apply(&source, &layout).unwrap(), source);
            for value in ["left", "center", "right", "justify"] {
                layout.text_alignment =
                    PdfChoice::selected(value.into(), &PDF_TEXT_ALIGNMENTS).unwrap();
                let updated = apply(&source, &layout).unwrap();
                assert_eq!(
                    updated,
                    source.replace(authored, &format!(":text-align: {value}"))
                );
                assert_eq!(read(&updated), layout);
            }
            layout.text_alignment = PdfChoice::Default;
            assert_eq!(
                apply(&source, &layout).unwrap(),
                source.replace(&format!("{authored}\r\n"), "")
            );
        }
        assert!(PdfChoice::selected("screen".into(), &PDF_TEXT_ALIGNMENTS).is_none());
    }

    #[test]
    fn sets_only_the_document_index_style_for_screen_pdfs() {
        let body = "\r\nAn indexed reference. indexterm:[Valve calibration]\r\n\r\n:index-pagenum-sequence-style: range\r\n\r\n[index]\r\n== Index\r\n";
        for authored in [
            ":!index-pagenum-sequence-style:",
            ":index-pagenum-sequence-style: {house-index}",
        ] {
            let source =
                format!("= Guide\r\n:media: screen\r\n:house-index: term\r\n{authored}\r\n{body}");
            let mut layout = read(&source);
            assert_eq!(
                layout.index_references.choice(&PDF_INDEX_REFERENCES),
                "saved"
            );
            assert_eq!(apply(&source, &layout).unwrap(), source);
            for value in ["term", "page", "range"] {
                layout.index_references =
                    PdfChoice::selected(value.into(), &PDF_INDEX_REFERENCES).unwrap();
                let updated = apply(&source, &layout).unwrap();
                assert_eq!(
                    updated,
                    source.replace(authored, &format!(":index-pagenum-sequence-style: {value}"))
                );
                assert_eq!(read(&updated), layout);
            }
            layout.output_mode = PdfChoice::selected("prepress".into(), &PDF_OUTPUT_MODES).unwrap();
            layout.index_references = PdfChoice::Default;
            assert_eq!(
                apply(&source, &layout).unwrap(),
                source
                    .replace(":media: screen", ":media: prepress")
                    .replace(&format!("{authored}\r\n"), "")
            );
        }
    }

    #[test]
    fn sets_and_resets_the_pdf_contents_digit_reserve_without_rewriting_source() {
        let body =
            "\r\n[#startup-checks]\r\n== Startup checks\r\n\r\nRecord the verification.  \r\n";
        for authored in [
            ":!toc-max-pagenum-digits:",
            ":toc-max-pagenum-digits: {reserve}",
            ":toc-max-pagenum-digits: 003",
        ] {
            let source = format!(
                "= Guide\r\n:toc:\r\n:toc-title: Contents\r\n:reserve: 3\r\n{authored}\r\n{body}"
            );
            let mut layout = read(&source);
            assert_eq!(apply(&source, &layout).unwrap(), source);
            layout.contents_page_digits = PdfChoice::Authored(Some("8".into()));
            let updated = apply(&source, &layout).unwrap();
            assert_eq!(
                updated,
                source.replace(authored, ":toc-max-pagenum-digits: 8")
            );
            assert_eq!(
                contents_page_digits(&read(&updated).contents_page_digits),
                Some("8")
            );
            layout.contents_page_digits = PdfChoice::Default;
            assert_eq!(
                apply(&updated, &layout).unwrap(),
                source.replace(&format!("{authored}\r\n"), "")
            );
        }
        assert_eq!(
            contents_page_digits(&PdfChoice::Authored(Some("0".into()))),
            Some("0")
        );
        assert!(contents_page_digits(&PdfChoice::Authored(Some("-1".into()))).is_none());
    }

    #[test]
    fn limits_document_autofit_to_the_header_declaration() {
        let body = "\r\n[%autofit]\r\n----\r\nPreserve the block option.\r\n----\r\n\r\n:autofit-option:  \r\n\r\n....\r\nPreserve the body declaration.\r\n....\r\n";
        let source = format!("= Guide\r\n:!autofit-option:\r\n{body}");
        let mut layout = read(&source);
        assert!(!layout.autofit_verbatim);
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.autofit_verbatim = true;
        let published = apply(&source, &layout).unwrap();
        assert_eq!(published, format!("= Guide\r\n:autofit-option:\r\n{body}"));
        let mut reopened = read(&published);
        assert!(reopened.autofit_verbatim);
        reopened.autofit_verbatim = false;
        assert_eq!(
            apply(&published, &reopened).unwrap(),
            format!("= Guide\r\n{body}")
        );
    }

    #[test]
    fn keeps_imported_line_breaking_values_and_authors_explicit_overrides() {
        let source = "= Guide\r\n:scripts: {profile-scripts}  \r\n:hyphens: custom_dictionary\r\n\r\n日本語 and adjacent text.  \r\n";
        let mut layout = read(source);
        assert_eq!(layout.scripts.choice(LineBreakingField::Scripts), "saved");
        assert_eq!(layout.hyphens.choice(LineBreakingField::Hyphens), "saved");
        assert_eq!(apply(source, &layout).unwrap(), source);
        layout.scripts = LineBreakingSetting::Disabled;
        layout.hyphens = LineBreakingSetting::Value("en_uk".into());
        let edited = apply(source, &layout).unwrap();
        assert_eq!(
            edited,
            "= Guide\r\n:!scripts:  \r\n:hyphens: en_uk\r\n\r\n日本語 and adjacent text.  \r\n"
        );
        assert_eq!(read(&edited), layout);
        layout.scripts = LineBreakingSetting::Inherit;
        layout.hyphens = LineBreakingSetting::Inherit;
        assert_eq!(
            apply(&edited, &layout).unwrap(),
            "= Guide\r\n\r\n日本語 and adjacent text.  \r\n"
        );
    }

    #[test]
    fn using_document_language_requires_a_loadable_hyphenation_dictionary() {
        let source = "= Guide\n:lang: en-GB\n\nBody.\n";
        let mut layout = read(source);
        layout.hyphens = LineBreakingSetting::Value(String::new());
        assert!(
            apply(source, &layout)
                .unwrap_err()
                .contains("Choose a hyphenation dictionary")
        );
        let japanese = source.replace("en-GB", "ja");
        assert!(apply(&japanese, &layout).is_err());
        let english = source.replace("en-GB", "en-US");
        assert_eq!(
            apply(&english, &layout).unwrap(),
            "= Guide\n:lang: en-US\n:hyphens:\n\nBody.\n"
        );
        layout.hyphens = LineBreakingSetting::Value("en_uk".into());
        assert_eq!(
            apply(source, &layout).unwrap(),
            "= Guide\n:lang: en-GB\n:hyphens: en_uk\n\nBody.\n"
        );
    }

    #[test]
    fn writes_only_authored_pdf_controls_and_restores_template_defaults() {
        let source = "= Guide\r\n:doctype: book\r\n:pdf-theme: my-theme.yml  \r\n\r\nBody.  \r\n";
        let mut layout = read(source);
        layout.title_page = TitlePage::HideTitle;
        layout.front_cover = Cover::image("covers/guide front.pdf");
        layout.back_cover = Cover::Blank;
        layout.margins = "1in 20mm 1in 20mm".into();
        layout.rotated_margins = "0.5in 1in".into();
        layout.page_numbers = false;
        let edited = apply(source, &layout).unwrap();
        assert!(edited.contains(":pdf-theme: my-theme.yml  \r\n"));
        assert!(edited.contains(":notitle:\r\n"));
        assert!(edited.contains(":front-cover-image: covers/guide front.pdf\r\n"));
        assert!(edited.contains(":back-cover-image:\r\n"));
        assert!(edited.contains(":pdf-page-margin: [1in, 20mm, 1in, 20mm]\r\n"));
        assert!(edited.contains(":pdf-page-margin-rotated: [0.5in, 1in]\r\n"));
        assert!(edited.contains(":!pagenums:\r\n"));
        assert!(edited.ends_with("\r\nBody.  \r\n"));
        assert_eq!(read(&edited), layout);
        assert_eq!(
            apply(&edited, &PublishingLayout::default()).unwrap(),
            source
        );
    }

    #[test]
    fn keeps_an_indirect_margin_when_the_writer_changes_something_else() {
        let source = "= Guide\n:custom-margins: [1in, 0.5in]\n:pdf-page-margin: {custom-margins}\n:front-cover-image: {selected-cover}\n\nBody.\n";
        let mut layout = read(source);
        layout.page_numbers = false;
        let edited = apply(source, &layout).unwrap();
        assert_eq!(
            edited,
            source.replace("\n\nBody.\n", "\n:!pagenums:\n\nBody.\n")
        );
    }

    #[test]
    fn sets_document_running_content_visibility_and_folio_placement() {
        let source = "= Guide\r\n:pdf-theme: internal  \r\n\r\nBody.\r\n";
        let mut layout = read(source);
        assert!(layout.running_header && layout.running_footer);
        layout.running_header = false;
        layout.running_footer = false;
        layout.folio_placement = "physical-inverted".into();
        let edited = apply(source, &layout).unwrap();
        assert_eq!(edited, source.replace("\r\n\r\nBody.", "\r\n:noheader:\r\n:nofooter:\r\n:pdf-folio-placement: physical-inverted\r\n\r\nBody."));
        assert_eq!(read(&edited), layout);
        assert_eq!(
            apply(&edited, &PublishingLayout::default()).unwrap(),
            source
        );
    }

    #[test]
    fn preserves_explicit_running_content_unsets_and_profile_references_until_changed() {
        let source = "= Guide\n:!noheader:\n:nofooter: off\n:folio: physical\n:pdf-folio-placement: {folio}\n\nBody.\n";
        let mut layout = read(source);
        assert!(layout.running_header);
        assert!(!layout.running_footer);
        assert_eq!(layout.folio_placement, "{folio}");
        layout.page_numbers = false;
        let edited = apply(source, &layout).unwrap();
        assert_eq!(
            edited,
            source.replace("\n\nBody.", "\n:!pagenums:\n\nBody.")
        );
        layout.folio_placement = "different".into();
        assert!(apply(source, &layout).is_err());
    }

    #[test]
    fn edits_pdf_bookmark_controls_without_overwriting_other_layout_settings() {
        let source = "= Guide\r\n:outlinelevels: {max-depth}:1\r\n:!outline-title:\r\n:folio: physical\r\n:pdf-folio-placement: {folio}  \r\n\r\nBody.\r\n";
        let mut layout = read(source);
        assert_eq!(apply(source, &layout).unwrap(), source);
        layout.navigation.expanded = "0".into();
        layout.navigation.document_bookmark = true;
        layout.navigation.label = "Field service handbook".into();
        layout.navigation.open_mode = "fullscreen thumbs".into();
        let expected = source
            .replace("{max-depth}:1", "{max-depth}:0")
            .replace(":!outline-title:", ":outline-title: Field service handbook")
            .replace(
                "\r\n\r\nBody.",
                "\r\n:pdf-page-mode: fullscreen thumbs\r\n\r\nBody.",
            );
        assert_eq!(apply(source, &layout).unwrap(), expected);
        assert_eq!(read(&expected), layout);
        layout.navigation.expanded = "-1".into();
        assert!(apply(source, &layout).is_err());
    }

    #[test]
    fn resolves_pdf_navigation_and_keeps_independent_depth_references() {
        let source = "= Guide\r\n:book-label: Inspection & service\r\n:max-depth: 3\r\n:open-depth: 1\r\n:open-view: outline\r\n:outline-title: {book-label}  \r\n:outlinelevels: {max-depth}:{open-depth} \r\n:pdf-page-mode: {open-view}  \r\n\r\nBody.\r\n";
        let mut layout = read(source);
        assert_eq!(layout.navigation.label, "Inspection & service");
        assert_eq!(layout.navigation.depth, "3");
        assert_eq!(layout.navigation.expanded, "1");
        assert_eq!(layout.navigation.open_mode, "outline");
        assert_eq!(apply(source, &layout).unwrap(), source);

        layout.navigation.expanded = "0".into();
        layout.navigation.label = "Guide <12> & {field}".into();
        let changed = apply(source, &layout).unwrap();
        assert_eq!(
            changed,
            source
                .replace(
                    ":outline-title: {book-label}",
                    ":outline-title: Guide &#60;12&#62; &#38; &#123;field&#125;"
                )
                .replace(
                    ":outlinelevels: {max-depth}:{open-depth}",
                    ":outlinelevels: {max-depth}:0"
                )
        );
        assert_eq!(read(&changed), layout);

        let source = source.replace(
            ":outlinelevels: {max-depth}:{open-depth}",
            ":outline-setting: {max-depth}:{open-depth}\r\n:outlinelevels: {outline-setting}",
        );
        let mut layout = read(&source);
        assert_eq!(layout.navigation.depth, "3");
        assert_eq!(layout.navigation.expanded, "1");
        assert_eq!(apply(&source, &layout).unwrap(), source);
        layout.navigation.depth = "2".into();
        assert_eq!(
            apply(&source, &layout).unwrap(),
            source.replace(":outlinelevels: {outline-setting}", ":outlinelevels: 2:1")
        );
    }

    #[test]
    fn edits_template_running_content_as_document_fields() {
        let names = ["_document_number".into(), "_type_of_manual".into()];
        let source = "= Guide\r\n:_document_number: {manual-number}  \r\n:!_type_of_manual:\r\n\r\nBody.\r\n";
        let mut layout = read_with_running_fields(source, &names);
        assert_eq!(apply(source, &layout).unwrap(), source);
        layout.running_fields[1].value = Some("Service guide".into());
        let expected = source.replace(":!_type_of_manual:", ":_type_of_manual: Service guide");
        assert_eq!(apply(source, &layout).unwrap(), expected);
        layout.running_fields[1].value = None;
        assert_eq!(
            apply(&expected, &layout).unwrap(),
            source.replace(":!_type_of_manual:\r\n", "")
        );
        layout.running_fields[1].value = Some("Service guide\n:doctype: book".into());
        assert!(apply(source, &layout).is_err());
    }

    #[test]
    fn rejects_invalid_margin_and_cover_values_instead_of_changing_the_header() {
        let source = "= Guide\n\nBody.\n";
        for margin in ["1in 2in 3in 4in 5in", "1km", "-3mm", "1e999pt", "12%"] {
            let layout = PublishingLayout {
                margins: margin.into(),
                ..Default::default()
            };
            assert!(apply(source, &layout).is_err(), "{margin}");
        }
        let layout = PublishingLayout {
            front_cover: Cover::image("first.pdf\n:doctype: book"),
            ..Default::default()
        };
        assert!(apply(source, &layout).is_err());
        assert_eq!(read(source), PublishingLayout::default());
    }
}
