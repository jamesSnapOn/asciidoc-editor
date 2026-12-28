//! Visual properties for authored audio, video, and SVG block macros.

use std::ops::Range;

use asciidoc_parser::{
    Document, HasSpan,
    blocks::{Block, BlockSelector, FindBlocks, IsBlock, MediaBlock, MediaType},
    document::InterpretedValue,
    parser::{DefaultPathResolver, PathResolver},
};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{DocumentFragment, Element, HtmlImageElement, HtmlTemplateElement, Url};

use crate::render::{SourceLocations, preview_options};

const PROJECT_FILE_ICON: &str = "data-preview-project-file-icon";

#[derive(Clone)]
pub(crate) struct ProjectIconFiles {
    pub(crate) owner: String,
    base: String,
    assets_root: String,
    folder: String,
    extension: String,
}

impl ProjectIconFiles {
    pub(crate) fn from_preview(
        fragment: &DocumentFragment,
        document: &web_sys::Document,
        owner: String,
        name: &str,
        assets_root: &str,
    ) -> Option<Self> {
        if !crate::inline_icon::valid_name_part(name) {
            return None;
        }
        let icon = fragment
            .query_selector(&format!("span.icon [{PROJECT_FILE_ICON}]"))
            .ok()
            .flatten()?;
        let source = icon.get_attribute(PROJECT_FILE_ICON)?;
        let base = project_icon_base(&document.base_uri().ok().flatten()?, assets_root)?;
        let path = resolve_project_icon(&source, &base, assets_root)?.pathname();
        let (folder, filename) = path.rsplit_once('/')?;
        let extension = filename.strip_prefix(name)?.strip_prefix('.')?;
        if extension.is_empty() || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return None;
        }
        Some(Self {
            owner,
            base: base.href(),
            assets_root: assets_root.into(),
            folder: folder.into(),
            extension: extension.into(),
        })
    }

    pub(crate) fn target(&self, selected: &str) -> Result<String, String> {
        let choose_current = || {
            format!(
                "Choose a .{} file from the current icon folder.",
                self.extension
            )
        };
        let base = project_icon_base(&self.base, &self.assets_root).ok_or_else(choose_current)?;
        let path = resolve_project_icon(selected, &base, &self.assets_root)
            .ok_or_else(choose_current)?
            .pathname();
        let (folder, filename) = path.rsplit_once('/').ok_or_else(choose_current)?;
        let suffix = format!(".{}", self.extension);
        let name = filename
            .strip_suffix(&suffix)
            .filter(|_| folder == self.folder)
            .ok_or_else(choose_current)?;
        if !crate::inline_icon::valid_name_part(name) {
            return Err(
                "Choose an icon file with letters, numbers, hyphens, or underscores in its name."
                    .into(),
            );
        }
        Ok(name.into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MediaKind {
    #[default]
    Audio,
    Video,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MediaProperties {
    pub(crate) kind: MediaKind,
    pub(crate) target: String,
    pub(crate) title: String,
    pub(crate) poster: String,
    pub(crate) width: String,
    pub(crate) height: String,
    pub(crate) start: String,
    pub(crate) end: String,
    pub(crate) align: String,
    pub(crate) float: String,
    pub(crate) preload: String,
    pub(crate) theme: String,
    pub(crate) lang: String,
    pub(crate) playlist_id: String,
    pub(crate) playlist: String,
    pub(crate) controls: bool,
    pub(crate) fullscreen: bool,
    pub(crate) autoplay: bool,
    pub(crate) loop_playback: bool,
    pub(crate) muted: bool,
    pub(crate) modest: bool,
}

impl Default for MediaProperties {
    fn default() -> Self {
        Self {
            kind: MediaKind::Audio,
            target: String::new(),
            title: String::new(),
            poster: String::new(),
            width: String::new(),
            height: String::new(),
            start: String::new(),
            end: String::new(),
            align: String::new(),
            float: String::new(),
            preload: String::new(),
            theme: String::new(),
            lang: String::new(),
            playlist_id: String::new(),
            playlist: String::new(),
            controls: true,
            fullscreen: true,
            autoplay: false,
            loop_playback: false,
            muted: false,
            modest: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SvgMode {
    #[default]
    Static,
    Inline,
    Interactive,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SvgProperties {
    pub(crate) mode: SvgMode,
    pub(crate) fallback: String,
}

pub(crate) struct ImagePreview {
    pub(crate) line: usize,
    primary: String,
    scoped_directory: bool,
    fallback: Option<String>,
    alt: String,
    width: Option<String>,
    height: Option<String>,
}

pub(crate) struct PlaybackPreview {
    pub(crate) line: usize,
    source: String,
    old_source: String,
    poster: Option<String>,
}

pub(crate) fn scoped_playback(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
) -> Vec<PlaybackPreview> {
    let default_directory = match document.attribute_value("imagesdir") {
        InterpretedValue::Value(value) => value,
        _ => String::new(),
    };
    document
        .descendant_blocks()
        .filter_map(|block| {
            let Block::Media(media) = block else {
                return None;
            };
            let directory = media.imagesdir().unwrap_or_default();
            if media.type_() == MediaType::Image || directory == default_directory {
                return None;
            }
            let poster = media
                .macro_attrlist()
                .named_or_positional_attribute("poster", 1)
                .map(|attribute| attribute.value());
            if matches!(poster, Some("youtube" | "vimeo")) {
                return None;
            }
            let target = media.resolved_target();
            Some(PlaybackPreview {
                line: locations.parsed_span_start(block.span())?,
                source: canvas_asset_path(target, directory),
                old_source: canvas_asset_path(target, &default_directory),
                poster: poster
                    .filter(|poster| !poster.is_empty())
                    .map(|poster| canvas_asset_path(poster, directory)),
            })
        })
        .collect()
}

pub(crate) fn image_previews(
    document: &Document<'_>,
    locations: &SourceLocations<'_>,
) -> Vec<ImagePreview> {
    let default_directory = match document.attribute_value("imagesdir") {
        InterpretedValue::Value(value) => value,
        _ => String::new(),
    };
    document
        .descendant_blocks()
        .filter_map(|block| {
            let Block::Media(media) = block else {
                return None;
            };
            let attrs = media.macro_attrlist();
            let named = |name| {
                attrs
                    .named_attribute(name)
                    .or_else(|| block.attrlist()?.named_attribute(name))
                    .map(|attribute| attribute.value())
            };
            if media.type_() != MediaType::Image {
                return None;
            }
            let directory = media.imagesdir().unwrap_or_default();
            let scoped_directory = directory != default_directory;
            let svg = is_svg(media)
                || named("format").is_some_and(|format| format.eq_ignore_ascii_case("svg"));
            let has_option = |name| {
                attrs.has_option(name)
                    || block.attrlist().is_some_and(|attrs| attrs.has_option(name))
            };
            let inline = svg && has_option("inline");
            let interactive = svg && has_option("interactive");
            if !scoped_directory && !inline && !interactive {
                return None;
            }
            let field = |name, position| {
                attrs
                    .named_or_positional_attribute(name, position)
                    .or_else(|| block.attrlist()?.named_attribute(name))
                    .map(|attribute| attribute.value().to_owned())
            };
            let target = media.resolved_target();
            let filename = target.rsplit(['/', '\\']).next().unwrap_or(target);
            let alt = field("alt", 1)
                .or_else(|| block.declared_style().map(str::to_owned))
                .unwrap_or_else(|| {
                    filename
                        .rsplit_once('.')
                        .map_or(filename, |(stem, _)| stem)
                        .replace(['-', '_'], " ")
                });
            let fallback = (!inline && interactive)
                .then(|| named("fallback"))
                .flatten()
                .filter(|target| !target.trim().is_empty())
                .map(|target| canvas_asset_path(target, directory));
            Some(ImagePreview {
                line: locations.parsed_span_start(block.span())?,
                primary: canvas_asset_path(target, directory),
                scoped_directory,
                fallback,
                alt,
                width: field("width", 2),
                height: field("height", 3),
            })
        })
        .collect()
}

/// The addresses of the pictures, video and sound that a page shows, as the
/// page has them. The document needs a catalog of its assets.
pub(crate) fn addresses(document: &Document<'_>) -> Vec<String> {
    let pictures = document.catalog().images().iter().map(|picture| {
        canvas_asset_path(
            &picture.target,
            picture.imagesdir.as_deref().unwrap_or_default(),
        )
    });
    let mut addresses: Vec<String> = pictures.collect();
    // Also in table cells that hold a document of their own.
    let everywhere = BlockSelector::new().traverse_documents(true);
    for block in document.find_blocks(&everywhere) {
        let Block::Media(media) = block else {
            continue;
        };
        let attrs = media.macro_attrlist();
        let directory = media.imagesdir().unwrap_or_default();
        let mut add = |target: &str| {
            if !target.trim().is_empty() {
                addresses.push(canvas_asset_path(target, directory));
            }
        };
        if media.type_() == MediaType::Image {
            // What a drawing that can't be shown is replaced with.
            let fallback = attrs
                .named_attribute("fallback")
                .or_else(|| block.attrlist()?.named_attribute("fallback"));
            if let Some(fallback) = fallback {
                add(fallback.value());
            }
            continue;
        }
        let poster = (media.type_() == MediaType::Video)
            .then(|| attrs.named_or_positional_attribute("poster", 1))
            .flatten()
            .map(|poster| poster.value());
        // For these, the target is a number and not a file.
        if matches!(poster, Some("youtube" | "vimeo")) {
            continue;
        }
        add(media.resolved_target());
        add(poster.unwrap_or_default());
    }
    addresses
}

fn canvas_asset_path(target: &str, imagesdir: &str) -> String {
    let target = target.trim();
    if target.starts_with("//")
        || target.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'+' | b'-' | b'.'))
        })
    {
        target.replace(' ', "%20")
    } else {
        DefaultPathResolver::default().web_path(target, Some(imagesdir))
    }
}

/// Render images with their source-scoped directory and represent SVG objects
/// as inert image elements in the canvas. Leaves out the `meta` elements.
pub(crate) fn set_canvas_media(
    content: &Element,
    html: &str,
    images: Vec<ImagePreview>,
    playback: Vec<PlaybackPreview>,
    assets_root: Option<&str>,
    bind_media: Option<js_sys::Function>,
) {
    let has_file_icons = html.contains("<span class=\"icon") && html.contains("<img");
    let mut names = html.as_bytes().windows(5);
    let has_meta = names.any(|name| name.eq_ignore_ascii_case(b"<meta"));
    if bind_media.is_none()
        && images.is_empty()
        && playback.is_empty()
        && !html.contains("<object")
        && !has_file_icons
        && !has_meta
    {
        content.set_inner_html(html);
        if let Ok(tables) = content.query_selector_all("table[data-preview-compound-cells]") {
            crate::wysiwyg::scope_compound_data_table_cells(tables);
        }
        return;
    }
    let Some(document) = content.owner_document() else {
        return;
    };
    let Ok(node) = document.create_element("template") else {
        return;
    };
    let template: HtmlTemplateElement = node.unchecked_into();
    template.set_inner_html(html);
    let fragment = template.content();
    // Raw HTML can ask for another page in the place of this one. The browser
    // does so as soon as the element is on the page, whatever its sandbox.
    if has_meta && let Ok(found) = fragment.query_selector_all("meta") {
        for index in 0..found.length() {
            if let Some(meta) = found.item(index) {
                meta.unchecked_into::<Element>().remove();
            }
        }
    }
    if let Ok(tables) = fragment.query_selector_all("table[data-preview-compound-cells]") {
        crate::wysiwyg::scope_compound_data_table_cells(tables);
    }
    let base = document.base_uri().ok().flatten().unwrap_or_default();
    if has_file_icons && let Ok(icons) = fragment.query_selector_all("span.icon img") {
        let project_base =
            assets_root.and_then(|root| Some((root, project_icon_base(&base, root)?)));
        for index in 0..icons.length() {
            let Some(node) = icons.item(index) else {
                continue;
            };
            let image: HtmlImageElement = node.unchecked_into();
            let source = image.get_attribute("src").unwrap_or_default();
            if project_base
                .as_ref()
                .and_then(|(root, base)| resolve_project_icon(&source, base, root))
                .is_some()
            {
                let _ = image.set_attribute(PROJECT_FILE_ICON, &source);
            } else {
                show_file_icon_fallback(&image);
            }
        }
    }
    for spec in playback {
        let selector = format!(
            "[data-preview-playback-line='{}'] :is(video, audio)",
            spec.line
        );
        let Ok(Some(media)) = fragment.query_selector(&selector) else {
            continue;
        };
        if let Some(old) = media.get_attribute("src")
            && let Some(suffix) = old.strip_prefix(&spec.old_source)
            && (suffix.is_empty() || suffix.starts_with("#t="))
            && Url::new_with_base(&spec.source, &base)
                .is_ok_and(|url| matches!(url.protocol().as_str(), "http:" | "https:"))
        {
            let _ = media.set_attribute("src", &format!("{}{suffix}", spec.source));
        }
        if let Some(poster) = spec.poster.filter(|path| safe_canvas_image(path, &base)) {
            let _ = media.set_attribute("poster", &poster);
        }
    }
    let mut pending = Vec::new();
    for spec in images {
        let selector = format!("[data-preview-image-line='{}'] > .content", spec.line);
        let Ok(Some(body)) = fragment.query_selector(&selector) else {
            continue;
        };
        let Ok(Some(represented)) = body.query_selector("img, object, svg, span.alt") else {
            continue;
        };
        let existing = represented.tag_name() == "IMG";
        let image: HtmlImageElement = if existing {
            represented.unchecked_into()
        } else {
            let Ok(image) = document.create_element("img") else {
                continue;
            };
            if let Some(width) = &spec.width {
                let _ = image.set_attribute("width", width);
            }
            if let Some(height) = &spec.height {
                let _ = image.set_attribute("height", height);
            }
            let alt = if represented.tag_name() == "SPAN" {
                represented.text_content().unwrap_or(spec.alt)
            } else {
                spec.alt
            };
            let _ = image.set_attribute("alt", &alt);
            if represented.replace_with_with_node_1(&image).is_err() {
                continue;
            }
            image.unchecked_into()
        };
        let primary = if spec.scoped_directory {
            spec.primary
        } else {
            image.get_attribute("src").unwrap_or(spec.primary)
        };
        let fallback = spec.fallback.filter(|path| safe_canvas_image(path, &base));
        prepare_image(image, &primary, fallback, &base, &mut pending);
    }

    // The converter also uses SVG objects for interactive inline images in
    // Safe mode. Those are not registered figure settings, but use the same
    // inert image representation in the preview.
    if let Ok(objects) = fragment.query_selector_all("object[type='image/svg+xml' i]") {
        for index in 0..objects.length() {
            let Some(node) = objects.item(index) else {
                continue;
            };
            let object: Element = node.unchecked_into();
            let fallback_img = object.query_selector("img").ok().flatten();
            let fallback = fallback_img
                .as_ref()
                .and_then(|image| image.get_attribute("src"))
                .filter(|path| safe_canvas_image(path, &base));
            let Ok(image) = document.create_element("img") else {
                object.remove();
                continue;
            };
            for name in ["width", "height"] {
                if let Some(value) = object.get_attribute(name) {
                    let _ = image.set_attribute(name, &value);
                }
            }
            let alt = fallback_img
                .and_then(|image| image.get_attribute("alt"))
                .or_else(|| object.text_content())
                .unwrap_or_default();
            let _ = image.set_attribute("alt", &alt);
            let primary = object.get_attribute("data").unwrap_or_default();
            if object.replace_with_with_node_1(&image).is_err() {
                object.remove();
                continue;
            }
            prepare_image(
                image.unchecked_into(),
                &primary,
                fallback,
                &base,
                &mut pending,
            );
        }
    }
    if let Some(bind) = bind_media {
        let _ = bind.call2(&wasm_bindgen::JsValue::NULL, &fragment, &base.into());
    }
    content.replace_children_with_node_1(&fragment);
    for (image, primary, fallback) in pending {
        spawn_local(async move {
            if JsFuture::from(image.decode()).await.is_err()
                && image.is_connected()
                && image.get_attribute("src").as_deref() == Some(primary.as_str())
            {
                image.set_src(&fallback);
            }
        });
    }
}

/// Decodes the final images after Rich text has cloned the inline source nodes.
pub(crate) fn settle_project_icon_files(content: &Element) {
    let Ok(images) = content.query_selector_all(&format!("img[{PROJECT_FILE_ICON}]")) else {
        return;
    };
    for index in 0..images.length() {
        let Some(node) = images.item(index) else {
            continue;
        };
        let image: HtmlImageElement = node.unchecked_into();
        let source = image.get_attribute("src");
        spawn_local(async move {
            if JsFuture::from(image.decode()).await.is_err()
                && image.is_connected()
                && image.get_attribute("src") == source
            {
                show_file_icon_fallback(&image);
            }
        });
    }
}

fn project_icon_base(base: &str, root: &str) -> Option<Url> {
    let origin = web_sys::window()?.location().origin().ok()?;
    Url::new(base)
        .ok()
        .filter(|url| url.origin() == origin && url.pathname().starts_with(root))
}

fn resolve_project_icon(source: &str, base: &Url, root: &str) -> Option<Url> {
    if source.is_empty() {
        return None;
    }
    Url::new_with_base(source, &base.href())
        .ok()
        .filter(|url| url.origin() == base.origin() && url.pathname().starts_with(root))
}

fn show_file_icon_fallback(image: &HtmlImageElement) {
    let Some(document) = image.owner_document() else {
        return;
    };
    let Ok(fallback) = document.create_element("span") else {
        return;
    };
    let alt = image.alt();
    let text = if alt.trim().is_empty() {
        "Image icon"
    } else {
        &alt
    };
    fallback.set_class_name("ade-file-icon-fallback");
    fallback.set_text_content(Some(&format!("[{text}]")));
    if let Some(title) = image.get_attribute("title") {
        let _ = fallback.set_attribute("title", &title);
    }
    if let Some(source) = image.get_attribute(PROJECT_FILE_ICON) {
        let _ = fallback.set_attribute(PROJECT_FILE_ICON, &source);
    }
    let _ = image.replace_with_with_node_1(&fallback);
}

fn safe_canvas_image(source: &str, base: &str) -> bool {
    if source.is_empty() {
        return false;
    }
    Url::new_with_base(source, base).is_ok_and(|url| match url.protocol().as_str() {
        "http:" | "https:" => true,
        "data:" => url.href().to_ascii_lowercase().starts_with("data:image/"),
        _ => false,
    })
}

fn prepare_image(
    image: HtmlImageElement,
    primary: &str,
    fallback: Option<String>,
    base: &str,
    pending: &mut Vec<(HtmlImageElement, String, String)>,
) {
    if safe_canvas_image(primary, base) {
        if image.get_attribute("src").as_deref() != Some(primary) {
            image.set_src(primary);
        }
        if let Some(fallback) = fallback.filter(|path| path != primary) {
            pending.push((image, primary.to_owned(), fallback));
        }
    } else if let Some(fallback) = fallback {
        image.set_src(&fallback);
    } else {
        let _ = image.remove_attribute("src");
    }
}

const UNMAPPED: &str = "This media block does not map unambiguously to editable source.";
const OPTIONS: &[&str] = &[
    "controls",
    "nocontrols",
    "nofullscreen",
    "autoplay",
    "loop",
    "muted",
    "modest",
];

pub(crate) fn read(source: &str, line: usize) -> Result<MediaProperties, String> {
    inspect(source, line, false, |found, block, media| {
        media_values(&found, block, media)
    })
}

pub(crate) fn image_probe(source: &str, line: usize, target: &str) -> Result<String, String> {
    inspect(source, line, false, |found, _, _| {
        let mut candidate = source.to_owned();
        candidate.replace_range(
            found.macro_start..found.attrs.end + 1,
            &crate::source::image_macro(target, ""),
        );
        candidate
    })
}
pub(crate) fn build(properties: &MediaProperties) -> Result<String, String> {
    let target = properties.target.trim();
    if !valid_target(target) {
        return Err("Enter a supported media URL or path.".into());
    }
    let prefix = match properties.kind {
        MediaKind::Audio => "audio",
        MediaKind::Video => "video",
    };
    apply(&format!("{prefix}::{target}[]"), 1, properties).map(|(source, _)| source)
}

pub(crate) fn apply(
    source: &str,
    line: usize,
    requested: &MediaProperties,
) -> Result<(String, usize), String> {
    inspect(source, line, false, |found, block, media| {
        let current = media_values(&found, block, media);
        let requested = requested.trimmed();
        if current == requested {
            return Ok((source.into(), found.line));
        }
        requested.validate(&current)?;
        let mut fields = AttrFields::parse(&source[found.attrs.clone()])?;
        for ((key, position, previous), (_, _, value)) in
            current.values().into_iter().zip(requested.values())
        {
            if previous != value {
                fields.set(key, position, value);
            }
        }
        let toggles: Vec<_> = current
            .options()
            .into_iter()
            .zip(requested.options())
            .filter_map(|((key, prior), (_, enabled))| (prior != enabled).then_some((key, enabled)))
            .collect();
        fields.options(&toggles, OPTIONS)?;

        let mut edited = source.to_owned();
        edited.replace_range(found.attrs.clone(), &fields.finish());
        if requested.target != current.target {
            edited.replace_range(found.target.clone(), &requested.target);
        }
        let mut focus = found.line;
        if requested.title != current.title {
            let title = encode_title(&requested.title);
            if let Some((title_text, title_line)) = found.title {
                if requested.title.is_empty() {
                    edited.replace_range(title_line, "");
                    focus -= 1;
                } else {
                    edited.replace_range(title_text, &title);
                }
            } else if !title.is_empty() {
                let eol = if found.line_ending == "\r\n" {
                    "\r\n"
                } else {
                    "\n"
                };
                edited.insert_str(found.block_start, &format!(".{title}{eol}"));
                focus += 1;
            }
        }
        if read(&edited, focus)? != requested {
            return Err("The media macro did not recognize the requested properties.".into());
        }
        Ok((edited, focus))
    })?
}

pub(crate) fn read_svg(source: &str, line: usize) -> Result<SvgProperties, String> {
    inspect(source, line, true, |_, _, media| svg_values(media))
}

pub(crate) fn apply_svg(
    source: &str,
    line: usize,
    requested: &SvgProperties,
) -> Result<(String, usize), String> {
    inspect(source, line, true, |found, _, media| {
        let current = svg_values(media);
        let requested = SvgProperties {
            mode: requested.mode,
            fallback: requested.fallback.trim().into(),
        };
        if requested == current {
            return Ok((source.into(), found.line));
        }
        if requested.fallback != current.fallback
            && !requested.fallback.is_empty()
            && !valid_target(&requested.fallback)
        {
            return Err("Enter a supported fallback image URL or path.".into());
        }
        let mut fields = AttrFields::parse(&source[found.attrs.clone()])?;
        if requested.fallback != current.fallback {
            fields.set("fallback", None, &requested.fallback);
        }
        if requested.mode != current.mode {
            fields.options(
                &[
                    ("inline", requested.mode == SvgMode::Inline),
                    ("interactive", requested.mode == SvgMode::Interactive),
                ],
                &["inline", "interactive"],
            )?;
        }
        let mut edited = source.to_owned();
        edited.replace_range(found.attrs, &fields.finish());
        if read_svg(&edited, found.line)? != requested {
            return Err("The SVG macro did not recognize the requested properties.".into());
        }
        Ok((edited, found.line))
    })?
}

impl MediaProperties {
    fn values(&self) -> [(&'static str, Option<usize>, &str); 12] {
        [
            ("poster", Some(1), &self.poster),
            ("width", Some(2), &self.width),
            ("height", Some(3), &self.height),
            ("start", None, &self.start),
            ("end", None, &self.end),
            ("align", None, &self.align),
            ("float", None, &self.float),
            ("preload", None, &self.preload),
            ("theme", None, &self.theme),
            ("lang", None, &self.lang),
            ("list", None, &self.playlist_id),
            ("playlist", None, &self.playlist),
        ]
    }

    fn options(&self) -> [(&'static str, bool); 6] {
        [
            ("nocontrols", !self.controls),
            ("nofullscreen", !self.fullscreen),
            ("autoplay", self.autoplay),
            ("loop", self.loop_playback),
            ("muted", self.muted),
            ("modest", self.modest),
        ]
    }

    fn trimmed(&self) -> Self {
        let mut result = self.clone();
        for value in [
            &mut result.target,
            &mut result.title,
            &mut result.poster,
            &mut result.width,
            &mut result.height,
            &mut result.start,
            &mut result.end,
            &mut result.align,
            &mut result.float,
            &mut result.preload,
            &mut result.theme,
            &mut result.lang,
            &mut result.playlist_id,
            &mut result.playlist,
        ] {
            *value = value.trim().into();
        }
        result
    }

    fn validate(&self, current: &Self) -> Result<(), String> {
        if self.kind != current.kind {
            return Err("Audio and video use different AsciiDoc macros.".into());
        }
        if self.target != current.target && !valid_target(&self.target) {
            return Err("Enter a supported media URL or path.".into());
        }
        if self.title != current.title && self.title.chars().any(char::is_control) {
            return Err("The media title must fit on one line.".into());
        }
        if self.poster != current.poster && !self.poster.is_empty() && !valid_target(&self.poster) {
            return Err("Enter a supported poster URL, path, or video service.".into());
        }
        for (prior, value) in [
            (&current.width, &self.width),
            (&current.height, &self.height),
        ] {
            if value != prior
                && !value.is_empty()
                && !value.parse::<u32>().is_ok_and(|pixels| pixels > 0)
            {
                return Err("Enter width and height in positive whole pixels.".into());
            }
        }
        let time = |value: &str| {
            value
                .parse::<f64>()
                .ok()
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        };
        for (prior, value) in [(&current.start, &self.start), (&current.end, &self.end)] {
            if value != prior && !value.is_empty() && time(value).is_none() {
                return Err("Enter start and end times in nonnegative seconds.".into());
            }
        }
        if (self.start != current.start || self.end != current.end)
            && let Some(end) = time(&self.end)
            && end <= time(&self.start).unwrap_or_default()
        {
            return Err("The end time must follow the start time.".into());
        }
        for (previous, value, allowed) in [
            (
                &current.align,
                &self.align,
                &["", "left", "center", "right"][..],
            ),
            (&current.float, &self.float, &["", "left", "right"][..]),
            (
                &current.preload,
                &self.preload,
                &["", "none", "metadata", "auto"][..],
            ),
            (&current.theme, &self.theme, &["", "dark", "light"][..]),
        ] {
            if value != previous && !allowed.contains(&value.as_str()) {
                return Err("Choose one of the available media settings.".into());
            }
        }
        for (previous, value) in [
            (&current.lang, &self.lang),
            (&current.playlist_id, &self.playlist_id),
            (&current.playlist, &self.playlist),
        ] {
            if value != previous
                && !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b','))
            {
                return Err(
                    "Use a language tag or video IDs separated by commas as appropriate.".into(),
                );
            }
        }
        if self.kind == MediaKind::Audio
            && (self.fullscreen != current.fullscreen
                || self.muted != current.muted
                || self.modest != current.modest
                || self.values().into_iter().zip(current.values()).any(
                    |((key, _, value), (_, _, previous))| {
                        !matches!(key, "start" | "end") && value != previous
                    },
                ))
        {
            return Err("These fields apply to video blocks.".into());
        }
        Ok(())
    }
}

fn media_values(found: &Found<'_>, block: &Block<'_>, media: &MediaBlock<'_>) -> MediaProperties {
    let attrs = media.macro_attrlist();
    let named = |key| {
        attrs
            .named_attribute(key)
            .map(|value| value.value().to_string())
            .unwrap_or_default()
    };
    let positional = |key, index| {
        attrs
            .named_or_positional_attribute(key, index)
            .map(|value| value.value().to_string())
            .unwrap_or_default()
    };
    MediaProperties {
        kind: if media.type_() == MediaType::Audio {
            MediaKind::Audio
        } else {
            MediaKind::Video
        },
        target: found.target_text.to_owned(),
        title: block.title().map(plain_title).unwrap_or_default(),
        poster: positional("poster", 1),
        width: positional("width", 2),
        height: positional("height", 3),
        start: named("start"),
        end: named("end"),
        align: named("align"),
        float: named("float"),
        preload: named("preload"),
        theme: named("theme"),
        lang: named("lang"),
        playlist_id: named("list"),
        playlist: named("playlist"),
        controls: !attrs.has_option("nocontrols"),
        fullscreen: !attrs.has_option("nofullscreen"),
        autoplay: attrs.has_option("autoplay"),
        loop_playback: attrs.has_option("loop"),
        muted: attrs.has_option("muted"),
        modest: attrs.has_option("modest"),
    }
    .trimmed()
}

fn svg_values(media: &MediaBlock<'_>) -> SvgProperties {
    let attrs = media.macro_attrlist();
    let mode = if attrs.has_option("inline") {
        SvgMode::Inline
    } else if attrs.has_option("interactive") {
        SvgMode::Interactive
    } else {
        SvgMode::Static
    };
    SvgProperties {
        mode,
        fallback: attrs
            .named_attribute("fallback")
            .map(|value| value.value().trim().to_string())
            .unwrap_or_default(),
    }
}

struct Found<'a> {
    line: usize,
    line_ending: &'a str,
    block_start: usize,
    macro_start: usize,
    target: Range<usize>,
    target_text: &'a str,
    attrs: Range<usize>,
    title: Option<(Range<usize>, Range<usize>)>,
}

fn inspect<T>(
    source: &str,
    line: usize,
    svg: bool,
    use_block: impl FnOnce(Found<'_>, &Block<'_>, &MediaBlock<'_>) -> T,
) -> Result<T, String> {
    let document = asciidoc_html5::load_with(source, &preview_options());
    let locations = SourceLocations::new(&document, source);
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let full_line = |line: usize| {
        Some(*starts.get(line.checked_sub(1)?)?..starts.get(line).copied().unwrap_or(source.len()))
    };
    let mut candidates = document.descendant_blocks().filter_map(|block| {
        let Block::Media(media) = block else {
            return None;
        };
        let prefix = match media.type_() {
            MediaType::Audio if !svg => "audio::",
            MediaType::Video if !svg => "video::",
            MediaType::Image if svg && is_svg(media) => "image::",
            _ => return None,
        };
        let target = media.target()?;
        let macro_line = locations.range(*target)?.start;
        let block_line = locations.line(block.span().line())?;
        if line != macro_line && line != block_line {
            return None;
        }
        let whole = full_line(macro_line)?;
        let text = &source[whole.clone()];
        let trimmed = text.trim();
        let body = trimmed.strip_prefix(prefix)?;
        let rest = body.strip_prefix(target.data())?;
        let attrs = rest.strip_prefix('[')?.strip_suffix(']')?;
        let target_start = whole.start + text.len() - text.trim_start().len() + prefix.len();
        let target = target_start..target_start + target.data().len();
        let attr_start = target.end + 1;
        let title = if svg {
            None
        } else if let Some(span) = block.title_source() {
            let title_line = full_line(locations.range(span)?.start)?;
            let raw = &source[title_line.clone()];
            let offset = raw.len() - raw.trim_start().len() + 1;
            if raw.get(offset - 1..offset)? != "." || !raw[offset..].starts_with(span.data()) {
                return None;
            }
            Some((
                title_line.start + offset..title_line.start + offset + span.data().len(),
                title_line,
            ))
        } else {
            None
        };
        let found = Found {
            line: macro_line,
            line_ending: &text[text.trim_end_matches(['\n', '\r']).len()..],
            block_start: full_line(block_line)?.start,
            macro_start: target_start - prefix.len(),
            target_text: &source[target.clone()],
            target,
            attrs: attr_start..attr_start + attrs.len(),
            title,
        };
        Some((found, block, media))
    });
    let (found, block, media) = candidates
        .next()
        .filter(|_| candidates.next().is_none())
        .ok_or(UNMAPPED)?;
    Ok(use_block(found, block, media))
}

fn is_svg(media: &MediaBlock<'_>) -> bool {
    let target = media.resolved_target().to_ascii_lowercase();
    target.starts_with("data:image/svg+xml")
        || target
            .split(['?', '#'])
            .next()
            .is_some_and(|path| path.ends_with(".svg"))
        || media
            .macro_attrlist()
            .named_attribute("format")
            .is_some_and(|value| value.value().eq_ignore_ascii_case("svg"))
}

fn valid_target(value: &str) -> bool {
    !value.is_empty()
        && !value
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '[' | ']' | '<' | '>' | '"'))
}

fn encode_title(text: &str) -> String {
    let mut encoded = String::new();
    for ch in text.chars() {
        if "&*_{}`#^~+<>=[]".contains(ch) {
            encoded.push_str(&format!("&#{};", u32::from(ch)));
        } else {
            encoded.push(ch);
        }
    }
    encoded
}

fn plain_title(rendered: &str) -> String {
    static TAGS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"<[^<>]+>").expect("rendered media title tags")
    });
    let text = TAGS.replace_all(rendered, "");
    static ENTITY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"&(?:#(\d+)|(amp|quot|apos|lt|gt));").expect("HTML entities")
    });
    ENTITY
        .replace_all(&text, |matched: &regex::Captures<'_>| {
            match matched.get(2).map(|entity| entity.as_str()) {
                Some("amp") => "&".into(),
                Some("quot") => "\"".into(),
                Some("apos") => "'".into(),
                Some("lt") => "<".into(),
                Some("gt") => ">".into(),
                _ => matched
                    .get(1)
                    .and_then(|entity| entity.as_str().parse().ok())
                    .and_then(char::from_u32)
                    .map_or_else(|| matched[0].to_owned(), |ch| ch.to_string()),
            }
        })
        .into_owned()
}

/// Keeps field order, spacing, quotes, and the empty slots used by positional
/// media attributes. Only the fields the writer changed are rewritten.
pub(crate) struct AttrFields(Vec<Field>);

struct Field {
    raw: String,
    name: Option<String>,
    position: Option<usize>,
}

impl AttrFields {
    pub(crate) fn parse(source: &str) -> Result<Self, String> {
        if source.is_empty() {
            return Ok(Self(Vec::new()));
        }
        let mut start = 0;
        let mut raw = Vec::new();
        let mut quote = None;
        let mut escaped = false;
        for (index, ch) in source.char_indices() {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if let Some(delimiter) = quote {
                if ch == delimiter {
                    quote = None;
                }
            } else if ch == ',' {
                raw.push(&source[start..index]);
                start = index + 1;
            } else if matches!(ch, '\'' | '"') {
                let preceding = source[start..index].trim();
                if preceding.is_empty() || preceding.ends_with('=') {
                    quote = Some(ch);
                }
            }
        }
        if quote.is_some() {
            return Err("The media attributes contain an ambiguous quotation mark.".into());
        }
        raw.push(&source[start..]);
        let mut position = 0;
        Ok(Self(
            raw.into_iter()
                .map(|text| {
                    let name = text
                        .split_once('=')
                        .map(|(name, _)| name.trim())
                        .filter(|name| {
                            !name.is_empty()
                                && name
                                    .chars()
                                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
                        })
                        .map(str::to_owned);
                    let ordinal = name.is_none().then(|| {
                        position += 1;
                        position
                    });
                    Field {
                        raw: text.into(),
                        name,
                        position: ordinal,
                    }
                })
                .collect(),
        ))
    }

    pub(crate) fn named(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .rev()
            .find(|field| field.name.as_deref() == Some(name))
            .map(Field::value)
    }

    pub(crate) fn positional(&self, position: usize) -> Option<&str> {
        self.0
            .iter()
            .find(|field| field.position == Some(position))
            .map(Field::value)
    }

    pub(crate) fn has_named(&self) -> bool {
        self.0.iter().any(|field| field.name.is_some())
    }

    pub(crate) fn set(&mut self, name: &str, position: Option<usize>, value: &str) {
        let named = self
            .0
            .iter()
            .any(|field| field.name.as_deref() == Some(name));
        let mut found = false;
        self.0.retain_mut(|field| {
            if field.name.as_deref() == Some(name) {
                if value.is_empty() {
                    return false;
                }
                field.set(value);
                found = true;
            } else if position.is_some()
                && field.position == position
                && (!named || value.is_empty())
            {
                field.set(value);
                found = true;
            }
            true
        });
        if !found && !value.is_empty() {
            self.push(name, value);
        }
    }

    fn push(&mut self, name: &str, value: &str) {
        let mut field = Field {
            raw: format!("{name}="),
            name: Some(name.into()),
            position: None,
        };
        field.set(value);
        self.0.push(field);
    }

    pub(crate) fn options(
        &mut self,
        toggles: &[(&str, bool)],
        supported: &[&str],
    ) -> Result<(), String> {
        if toggles.is_empty() {
            return Ok(());
        }
        if toggles.iter().any(|(name, _)| !supported.contains(name)) {
            return Err("An unsupported media option was requested.".into());
        }
        let mut additions: Vec<_> = toggles
            .iter()
            .filter_map(|(name, enabled)| enabled.then_some(*name))
            .collect();
        let last = self.0.iter().rposition(Field::is_options);
        for (index, field) in self.0.iter_mut().enumerate() {
            if !field.is_options() {
                continue;
            }
            let original = field.value();
            let mut retained: Vec<_> = original
                .split(',')
                .filter(|value| {
                    let name = value.trim();
                    !name.is_empty()
                        && !toggles.iter().any(|(changed, _)| {
                            name == *changed || name == "controls" && *changed == "nocontrols"
                        })
                })
                .collect();
            if Some(index) == last {
                retained.extend(additions.iter().copied());
                additions.clear();
            }
            let updated = retained.join(",");
            if original != updated {
                field.set(&updated);
            }
        }
        self.0
            .retain(|field| !field.is_options() || !field.value().is_empty());
        if !additions.is_empty() {
            self.push("opts", &additions.join(","));
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> String {
        self.0
            .into_iter()
            .map(|field| field.raw)
            .collect::<Vec<_>>()
            .join(",")
    }
}

impl Field {
    fn prefix_len(&self) -> usize {
        self.name
            .as_ref()
            .and_then(|_| self.raw.find('='))
            .map_or(0, |index| index + 1)
    }

    fn is_options(&self) -> bool {
        matches!(self.name.as_deref(), Some("opts" | "options"))
    }

    fn value(&self) -> &str {
        unquote(self.raw[self.prefix_len()..].trim()).0
    }

    fn set(&mut self, wanted: &str) {
        let prefix = self.prefix_len();
        let value = &self.raw[prefix..];
        let trimmed = value.trim();
        let leading = value.len() - value.trim_start().len();
        let start = prefix + leading;
        let end = start + trimmed.len();
        let (_, previous_quote) = unquote(trimmed);
        let quote = if !previous_quote.is_empty() && !wanted.contains(previous_quote) {
            previous_quote
        } else if wanted.contains([',', '\'', '=']) {
            "\""
        } else {
            ""
        };
        let rendered = format!("{quote}{wanted}{quote}");
        self.raw.replace_range(start..end, &rendered);
    }
}

fn unquote(value: &str) -> (&str, &str) {
    if value.len() >= 2 && value.starts_with(['\'', '"']) && value.ends_with(&value[..1]) {
        (&value[1..value.len() - 1], &value[..1])
    } else {
        (value, "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_only_registered_svg_options_and_resolves_fallback_from_imagesdir() {
        let source = "= Assets\n:imagesdir: media\n\n[[overview]]\n.Overview\nimage::nested/flow.svg[Flow,64,48,opts=interactive,fallback=\"backups/still frame.png\"]\n\nimage::static.svg[Static,fallback=unused.png]\n\nimage::inline.svg[Inline,opts=\"interactive,inline\",fallback=unused.png]\n";
        let doc = asciidoc_html5::load_with(source, &preview_options());
        let locations = SourceLocations::new(&doc, source);
        let images = image_previews(&doc, &locations);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].line, 4);
        assert_eq!(images[0].primary, "media/nested/flow.svg");
        assert_eq!(
            images[0].fallback.as_deref(),
            Some("media/backups/still%20frame.png")
        );
        assert_eq!(images[0].alt, "Flow");
        assert_eq!(images[0].width.as_deref(), Some("64"));
        assert_eq!(images[0].height.as_deref(), Some("48"));
        assert_eq!(images[1].fallback, None);
        let preview = crate::render::render(source, true);
        assert!(preview.html.contains("data-preview-image-line=\"4\""));
    }

    #[test]
    fn projects_the_directory_each_image_inherits_at_its_own_source_position() {
        let source = "= Assets\n:imagesdir: first\n\nimage::same.png[One]\n\n:imagesdir: second\n\nimage::same.png[Two]\n\n:!imagesdir:\n\n[role=sample]\nimage::same.png[Three]\n";
        let doc = asciidoc_html5::load_with(source, &preview_options());
        let locations = SourceLocations::new(&doc, source);
        let directories = doc
            .descendant_blocks()
            .filter_map(|block| {
                let Block::Media(media) = block else {
                    return None;
                };
                Some(media.imagesdir())
            })
            .collect::<Vec<_>>();
        assert_eq!(directories, [Some("first"), Some("second"), None]);

        // The global directory is unset at the end of the document. The
        // converter already emits the correct relative path for Three.
        let html = asciidoc_html5::convert_document_with(&doc, &preview_options());
        assert!(html.contains(r#"<img src="same.png" alt="Three">"#));
        let images = image_previews(&doc, &locations);
        assert_eq!(
            images
                .iter()
                .map(|image| (image.line, image.primary.as_str()))
                .collect::<Vec<_>>(),
            [(4, "first/same.png"), (8, "second/same.png")],
        );
    }

    #[test]
    fn edits_positional_video_fields_and_preserves_surrounding_source() {
        let source = "= Media\r\n\r\n[#demo.sample]\r\n.A walkthrough\r\nvideo::capture.mp4[thumb.png,640,480,start=30,opts='loop,custom',vendor=\"a,b\"]\r\n\r\nAfter.\r\n";
        let mut properties = read(source, 3).unwrap();
        assert_eq!(properties.title, "A walkthrough");
        assert_eq!(properties.poster, "thumb.png");
        assert_eq!(properties.width, "640");
        properties.poster = "cover.png".into();
        properties.width = "800".into();
        properties.end = "75".into();
        properties.controls = false;
        properties.autoplay = true;
        let (updated, line) = apply(source, 3, &properties).unwrap();
        assert_eq!(line, 5);
        assert_eq!(updated, source.replace("thumb.png,640,480,start=30,opts='loop,custom',vendor=\"a,b\"", "cover.png,800,480,start=30,opts='loop,custom,nocontrols,autoplay',vendor=\"a,b\",end=75"));
        let html = asciidoc_html5::convert(&updated);
        assert!(
            html.contains(
                "capture.mp4#t=30,75\" width=\"800\" height=\"480\" poster=\"cover.png\""
            ),
            "{html}"
        );
        assert!(!html.contains(" controls"), "{html}");
    }

    #[test]
    fn clearing_a_positional_poster_keeps_width_and_height_in_their_slots() {
        let source = "video::capture.mp4[thumb.png,640,480]";
        let mut properties = read(source, 1).unwrap();
        properties.poster.clear();
        let (updated, _) = apply(source, 1, &properties).unwrap();
        assert_eq!(updated, "video::capture.mp4[,640,480]");
        assert_eq!(read(&updated, 1).unwrap(), properties);
    }

    #[test]
    fn builds_audio_with_a_title_playback_options_and_a_time_fragment() {
        let properties = MediaProperties {
            target: "samples/ocean.wav".into(),
            title: "Ocean & waves".into(),
            start: "30".into(),
            autoplay: true,
            loop_playback: true,
            ..MediaProperties::default()
        };
        let source = build(&properties).unwrap();
        assert_eq!(
            source,
            ".Ocean &#38; waves\naudio::samples/ocean.wav[start=30,opts=\"autoplay,loop\"]"
        );
        let html = asciidoc_html5::convert(&source);
        assert!(
            html.contains("<audio src=\"samples/ocean.wav#t=30\" autoplay controls loop>"),
            "{html}"
        );
    }

    #[test]
    fn creates_hosted_video_options_that_the_renderer_uses() {
        let properties = MediaProperties {
            kind: MediaKind::Video,
            target: "videoId".into(),
            poster: "youtube".into(),
            width: "640".into(),
            start: "30".into(),
            theme: "light".into(),
            playlist: "a,b".into(),
            muted: true,
            ..MediaProperties::default()
        };
        let source = build(&properties).unwrap();
        let html = asciidoc_html5::convert(&source);
        assert!(
            html.contains("youtube.com/embed/videoId?rel=0&amp;start=30"),
            "{html}"
        );
        assert!(
            html.contains("&amp;mute=1") && html.contains("&amp;playlist=videoId,a,b"),
            "{html}"
        );
    }

    #[test]
    fn switches_svg_modes_and_retains_dimensions_and_unfamiliar_options() {
        let source = "image::diagram.svg[Flow,640,480,opts=\"noopener,inline\",custom='a,b']\n";
        let initial = read_svg(source, 1).unwrap();
        assert_eq!(initial.mode, SvgMode::Inline);
        let requested = SvgProperties {
            mode: SvgMode::Interactive,
            fallback: "fallback.png".into(),
        };
        let (edited, line) = apply_svg(source, 1, &requested).unwrap();
        assert_eq!(
            edited,
            "image::diagram.svg[Flow,640,480,opts=\"noopener,interactive\",custom='a,b',fallback=fallback.png]\n"
        );
        assert_eq!(read_svg(&edited, line).unwrap(), requested);
    }

    #[test]
    fn rejects_non_numeric_time_and_requires_video_for_video_only_fields() {
        let mut properties = read("audio::sample.wav[]", 1).unwrap();
        properties.end = "slow".into();
        assert!(apply("audio::sample.wav[]", 1, &properties).is_err());
        properties.end.clear();
        properties.width = "640".into();
        assert!(apply("audio::sample.wav[]", 1, &properties).is_err());
    }
}
