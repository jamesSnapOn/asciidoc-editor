//! Offline publisher fonts for the canvas's source-backed inline icons.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Document, Element, FontFace};

struct Font {
    set: &'static str,
    family: &'static str,
    status: &'static str,
    bytes: &'static [u8],
}

// Match the pinned publisher's lookup order for an unspecified Font Awesome face.
static FONT_AWESOME: [Font; 3] = [
    Font {
        set: "fab",
        family: "Editor Font Awesome Brands",
        status: "data-ade-font-brands",
        bytes: include_bytes!("../assets/font-awesome/fa-brands.ttf"),
    },
    Font {
        set: "far",
        family: "Editor Font Awesome Regular",
        status: "data-ade-font-regular",
        bytes: include_bytes!("../assets/font-awesome/fa-regular.ttf"),
    },
    Font {
        set: "fas",
        family: "Editor Font Awesome Solid",
        status: "data-ade-font-solid",
        bytes: include_bytes!("../assets/font-awesome/fa-solid.ttf"),
    },
];

static OTHER_FONTS: [Font; 2] = [
    Font {
        set: "fi",
        family: "Editor Foundation Icons",
        status: "data-ade-font-foundation",
        bytes: include_bytes!("../assets/foundation-icons/foundation-icons.ttf"),
    },
    Font {
        set: "pf",
        family: "Editor PaymentFont",
        status: "data-ade-font-payment",
        bytes: include_bytes!("../assets/paymentfont/paymentfont-webfont.ttf"),
    },
];

static GLYPHS: LazyLock<HashMap<(&'static str, &'static str), char>> = LazyLock::new(|| {
    [
        include_str!("../assets/font-awesome/glyphs.tsv"),
        include_str!("../assets/foundation-icons/glyphs.tsv"),
        include_str!("../assets/paymentfont/glyphs.tsv"),
    ]
    .into_iter()
    .flat_map(str::lines)
    .filter_map(|row| {
        let (face, glyph) = row.split_once('\t')?;
        let (name, value) = glyph.split_once('\t')?;
        let codepoint = u32::from_str_radix(value, 16).ok()?;
        Some(((face, name), char::from_u32(codepoint)?))
    })
    .collect()
});

static LEGACY_NAMES: LazyLock<HashMap<&'static str, (&'static str, &'static str)>> =
    LazyLock::new(|| {
        include_str!("../assets/font-awesome/fa-legacy-mapping.yml")
            .lines()
            .filter_map(|row| {
                let (name, mapped) = row.split_once(": ")?;
                Some((name.strip_prefix("fa-")?, mapped.split_once('-')?))
            })
            .collect()
    });

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct GlyphChoice {
    pub(crate) set: &'static str,
    pub(crate) name: &'static str,
    pub(crate) codepoint: char,
}

pub(crate) fn search(query: &str) -> Vec<GlyphChoice> {
    let query = query.to_ascii_lowercase();
    let words: Vec<_> = query
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|word| !word.is_empty())
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let needle = words.join("-");
    let matches = |name: &str| words.iter().all(|word| name.contains(word));
    let canonical = GLYPHS.iter().filter_map(|(&(set, name), &codepoint)| {
        matches(name).then_some((
            name,
            GlyphChoice {
                set,
                name,
                codepoint,
            },
        ))
    });
    let aliases = LEGACY_NAMES.iter().filter_map(|(&alias, &(set, name))| {
        if !matches(alias) {
            return None;
        }
        let &codepoint = GLYPHS.get(&(set, name))?;
        Some((
            alias,
            GlyphChoice {
                set,
                name,
                codepoint,
            },
        ))
    });
    let mut ranked: Vec<_> = canonical.chain(aliases).collect();
    ranked.sort_unstable_by_key(|(matched, choice)| {
        (
            *matched != needle,
            !matched.starts_with(&needle),
            choice.name,
            choice.set,
        )
    });
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .map(|(_, choice)| choice)
        .filter(|choice| seen.insert((choice.set, choice.name)))
        .take(12)
        .collect()
}

fn face(set: &str) -> Option<&'static Font> {
    FONT_AWESOME
        .iter()
        .chain(OTHER_FONTS.iter())
        .find(|font| font.set == set)
}

pub(crate) const STYLE: &str = r#"
i[data-ade-icon-face] > .ade-icon-glyph{display:none}
html[data-ade-font-brands="ready"] i[data-ade-icon-face="fab"],
html[data-ade-font-regular="ready"] i[data-ade-icon-face="far"],
html[data-ade-font-solid="ready"] i[data-ade-icon-face="fas"],
html[data-ade-font-foundation="ready"] i[data-ade-icon-face="fi"],
html[data-ade-font-payment="ready"] i[data-ade-icon-face="pf"]{display:inline-block;font-style:normal;text-align:center;line-height:1}
html[data-ade-font-brands="ready"] i[data-ade-icon-face="fab"] > .ade-icon-glyph{display:inline;font-family:"Editor Font Awesome Brands"}
html[data-ade-font-regular="ready"] i[data-ade-icon-face="far"] > .ade-icon-glyph{display:inline;font-family:"Editor Font Awesome Regular"}
html[data-ade-font-solid="ready"] i[data-ade-icon-face="fas"] > .ade-icon-glyph{display:inline;font-family:"Editor Font Awesome Solid"}
html[data-ade-font-foundation="ready"] i[data-ade-icon-face="fi"] > .ade-icon-glyph{display:inline;font-family:"Editor Foundation Icons"}
html[data-ade-font-payment="ready"] i[data-ade-icon-face="pf"] > .ade-icon-glyph{display:inline;font-family:"Editor PaymentFont"}
:is(html[data-ade-font-brands="ready"] i[data-ade-icon-face="fab"],
  html[data-ade-font-regular="ready"] i[data-ade-icon-face="far"],
  html[data-ade-font-solid="ready"] i[data-ade-icon-face="fas"],
  html[data-ade-font-foundation="ready"] i[data-ade-icon-face="fi"],
  html[data-ade-font-payment="ready"] i[data-ade-icon-face="pf"]) > .ade-icon-label{
  position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap
}
i[data-ade-icon-face].fa-lg{font-size:1.33333em}
i[data-ade-icon-face].fa-2x{font-size:2em}
i[data-ade-icon-face].fa-3x{font-size:3em}
i[data-ade-icon-face].fa-4x{font-size:4em}
i[data-ade-icon-face].fa-5x{font-size:5em}
:is(html[data-ade-font-brands="ready"] i[data-ade-icon-face="fab"],
  html[data-ade-font-regular="ready"] i[data-ade-icon-face="far"],
  html[data-ade-font-solid="ready"] i[data-ade-icon-face="fas"],
  html[data-ade-font-foundation="ready"] i[data-ade-icon-face="fi"],
  html[data-ade-font-payment="ready"] i[data-ade-icon-face="pf"]).fa-fw{width:1em}
"#;

pub(crate) fn rendered_target(icon: &Element) -> Option<String> {
    let classes = icon.get_attribute("class")?;
    classes
        .split_ascii_whitespace()
        .nth(1)?
        .strip_prefix("fa-")
        .map(str::to_owned)
}

pub(crate) fn load_choices(document: &Document, choices: &[GlyphChoice]) {
    for choice in choices {
        if let Some(font) = face(choice.set) {
            let _ = load_font(document, font);
        }
    }
}

fn load_font(document: &Document, font: &Font) -> Option<()> {
    let root = document.document_element()?;
    if let Some(status) = root.get_attribute(font.status) {
        return (status != "unavailable").then_some(());
    }
    let face = FontFace::new_with_u8_array(font.family, font.bytes).ok()?;
    let loading = face.load().ok()?;
    document.fonts().add(&face).ok()?;
    let attribute = font.status;
    root.set_attribute(attribute, "loading").ok()?;
    spawn_local(async move {
        let status = if JsFuture::from(loading).await.is_ok() {
            "ready"
        } else {
            "unavailable"
        };
        let _ = root.set_attribute(attribute, status);
    });
    Some(())
}

pub(crate) fn decorate(icon: &Element) -> Option<()> {
    if icon.has_attribute("data-ade-icon-face") {
        return Some(());
    }
    let target = rendered_target(icon)?;
    let default_set = icon.get_attribute("data-preview-icon-default-set")?;
    let macro_set = icon.get_attribute("data-preview-icon-macro-set");
    let (font, codepoint) = resolve(&target, macro_set.as_deref(), &default_set)?;
    let document = icon.owner_document()?;
    load_font(&document, font)?;
    let symbol = document.create_element("span").ok()?;
    symbol.set_class_name("ade-icon-glyph");
    symbol.set_attribute("aria-hidden", "true").ok()?;
    symbol.set_text_content(Some(&codepoint.to_string()));
    let label = document.create_element("span").ok()?;
    label.set_class_name("ade-icon-label");
    label.set_text_content(icon.text_content().as_deref());

    icon.set_attribute("data-ade-icon-face", font.set).ok()?;
    icon.set_text_content(None);
    icon.append_child(&symbol).ok()?;
    icon.append_child(&label).ok()?;
    Some(())
}

fn resolve(
    target: &str,
    explicit_set: Option<&str>,
    default_set: &str,
) -> Option<(&'static Font, char)> {
    let (name, set) = target
        .split_once('@')
        .map_or((target, explicit_set), |(name, set)| (name, Some(set)));
    let requested = set.unwrap_or(default_set);
    let glyph = |font: &'static Font, name: &str| {
        GLYPHS
            .get(&(font.set, name))
            .copied()
            .map(|value| (font, value))
    };
    let result = if let Some(font) = face(requested) {
        glyph(font, name)
    } else if let Some(&(family, name)) = LEGACY_NAMES.get(name) {
        face(family).and_then(|font| glyph(font, name))
    } else {
        FONT_AWESOME.iter().find_map(|font| glyph(font, name))
    };
    if let Some(result) = result {
        return Some(result);
    }
    if set.is_none() {
        let (prefix, name) = name.split_once('-')?;
        return face(prefix).and_then(|font| glyph(font, name));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_known_font_names_faces_and_codepoints() {
        let identity = |result: Option<(&'static Font, char)>| {
            result.map(|(font, codepoint)| (font.set, codepoint))
        };
        assert_eq!(
            identity(resolve("check", None, "fa")),
            Some(("fas", '\u{f00c}'))
        );
        assert_eq!(
            identity(resolve("far-heart", None, "fa")),
            Some(("far", '\u{f004}'))
        );
        assert_eq!(
            identity(resolve("heart@far", Some("fas"), "fa")),
            Some(("far", '\u{f004}'))
        );
        assert_eq!(
            identity(resolve("heart", None, "fas")),
            Some(("fas", '\u{f004}'))
        );
        assert_eq!(
            identity(resolve("github", Some("fab"), "fa")),
            Some(("fab", '\u{f09b}'))
        );
        assert_eq!(identity(resolve("check", Some("far"), "fa")), None);
        assert_eq!(identity(resolve("not-a-published-icon", None, "fa")), None);
    }

    #[test]
    fn resolves_legacy_names_before_matching_current_families() {
        let identity = |result: Option<(&'static Font, char)>| {
            result.map(|(font, codepoint)| (font.set, codepoint))
        };
        assert_eq!(
            identity(resolve("heart", None, "fa")),
            Some(("fas", '\u{f004}'))
        );
        assert_eq!(
            identity(resolve("heart", Some("far"), "fa")),
            Some(("far", '\u{f004}'))
        );
        assert_eq!(
            identity(resolve("star-o", None, "fa")),
            Some(("far", '\u{f005}'))
        );
        assert_eq!(
            identity(resolve("gear", None, "fa")),
            Some(("fas", '\u{f013}'))
        );
        assert_eq!(
            identity(resolve("plus", None, "fa")),
            Some(("fas", '\u{f067}'))
        );
        assert_eq!(
            identity(resolve("apple", None, "fa")),
            Some(("fab", '\u{f179}'))
        );
        assert_eq!(identity(resolve("gear", Some("fas"), "fa")), None);
        assert_eq!(identity(resolve("gear", Some("fi"), "fa")), None);
        assert_eq!(
            identity(resolve("heart", Some("unknown"), "fa")),
            Some(("fas", '\u{f004}'))
        );
    }

    #[test]
    fn resolves_the_foundation_and_payment_faces_when_requested() {
        let identity = |result: Option<(&'static Font, char)>| {
            result.map(|(font, codepoint)| (font.set, codepoint))
        };
        assert_eq!(
            identity(resolve("compass", None, "fi")),
            Some(("fi", '\u{f133}'))
        );
        assert_eq!(
            identity(resolve("fi-compass", None, "fa")),
            Some(("fi", '\u{f133}'))
        );
        assert_eq!(
            identity(resolve("cash@pf", Some("fi"), "fa")),
            Some(("pf", '\u{f00c}'))
        );
        assert_eq!(
            identity(resolve("mastercard", Some("pf"), "fi")),
            Some(("pf", '\u{f02d}'))
        );
        assert_eq!(identity(resolve("cash", None, "fa")), None);
    }

    #[test]
    fn finds_exact_names_and_legacy_aliases_before_related_icons() {
        let card = search("  MasterCard  ");
        assert_eq!(
            (card[0].set, card[0].name, card[0].codepoint),
            ("pf", "mastercard", '\u{f02d}')
        );
        let gear = search("gear");
        assert_eq!((gear[0].set, gear[0].name), ("fas", "cog"));
        assert!(
            search("arrow right")
                .iter()
                .all(|choice| choice.name.contains("arrow"))
        );
        assert!(search("a").len() <= 12);
        assert!(search("---  ").is_empty());
        assert!(search("missing-serial-number").is_empty());
    }
}
