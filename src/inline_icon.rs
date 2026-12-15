//! Source-backed properties for a named inline icon.

use crate::{
    inline_authoring::{
        InlineFields, InlineKind, InlineMarkup, complete_macro_value, decode_text, literal_text,
    },
    link_edit::{LinkBehavior, valid_target},
    media_properties::AttrFields,
};

const UNMAPPED: &str = "This inline icon and its properties could not be located.";

pub(crate) const SIZES: [(&str, &str); 8] = [
    ("", "Use document default"),
    ("1x", "1×"),
    ("2x", "2×"),
    ("3x", "3×"),
    ("4x", "4×"),
    ("5x", "5×"),
    ("lg", "Large"),
    ("fw", "Fixed width"),
];

pub(crate) const FONT_SETS: [(&str, &str); 6] = [
    ("fa", "Legacy names and automatic matching"),
    ("fas", "Font Awesome Solid"),
    ("far", "Font Awesome Regular"),
    ("fab", "Font Awesome Brands"),
    ("fi", "Foundation Icons"),
    ("pf", "PaymentFont"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Properties {
    pub(crate) name: String,
    pub(crate) font_set: Option<String>,
    pub(crate) size: String,
    pub(crate) alt: String,
    pub(crate) role: String,
    pub(crate) link: String,
    pub(crate) behavior: LinkBehavior,
}

impl Properties {
    pub(crate) fn fields(self) -> InlineFields {
        InlineFields {
            kind: InlineKind::Icon,
            primary: self.name,
            secondary: self.size,
            tertiary: String::new(),
        }
    }
}

pub(crate) fn read(original: &str) -> Option<Properties> {
    let (target, attributes) = parts(original)?;
    let (name, target_set) = target
        .split_once('@')
        .map_or((target, None), |(name, set)| (name, Some(set)));
    let value = |key| attributes.named(key).map(decode_text).unwrap_or_default();
    let options = attributes
        .named("opts")
        .or_else(|| attributes.named("options"));
    let has_option =
        |name| options.is_some_and(|options| options.split(',').any(|value| value.trim() == name));
    Some(Properties {
        name: name.into(),
        font_set: target_set
            .or_else(|| attributes.named("set"))
            .map(decode_text),
        size: attributes
            .named("size")
            .or_else(|| attributes.positional(1))
            .map(decode_text)
            .unwrap_or_default(),
        alt: value("alt"),
        role: value("role"),
        link: value("link"),
        behavior: LinkBehavior {
            tooltip: value("title"),
            window: value("window"),
            nofollow: has_option("nofollow"),
            noopener: has_option("noopener"),
        },
    })
}

pub(crate) fn apply(original: &str, requested: &Properties) -> Result<InlineMarkup, String> {
    let current = read(original).ok_or(UNMAPPED)?;
    let (target, mut attributes) = parts(original).ok_or(UNMAPPED)?;
    let mut desired = requested.clone();
    desired.name = desired.name.trim().into();
    desired.role = desired.role.trim().into();
    desired.link = desired.link.trim().into();

    if desired.name != current.name && !valid_name_part(&desired.name) {
        return Err("Choose a named icon such as check or exclamation-circle.".into());
    }
    let mut target_set = target.split_once('@').map(|(_, set)| set);
    if desired.font_set != current.font_set {
        let selected = desired.font_set.as_deref();
        if selected.is_some_and(|set| !FONT_SETS.iter().any(|(value, _)| *value == set)) {
            return Err("Choose a supported font icon set.".into());
        }
        if target_set.is_none() || selected.is_none() {
            attributes.set("set", None, selected.unwrap_or_default());
        }
        target_set = target_set.and(selected);
    }
    if desired.size != current.size {
        if !SIZES.iter().any(|(size, _)| *size == desired.size) {
            return Err("Choose a supported icon size.".into());
        }
        attributes.set("size", Some(1), &desired.size);
    }
    if desired.alt != current.alt {
        desired.alt = desired.alt.trim().into();
        attributes.set("alt", None, &literal_text(&desired.alt));
    }
    if desired.role != current.role {
        if !desired.role.split_whitespace().all(valid_name_part) {
            return Err("Enter role names separated by spaces.".into());
        }
        attributes.set("role", None, &desired.role);
    }
    if desired.link != current.link {
        if !desired.link.is_empty() && !valid_target(&desired.link) {
            return Err("Enter a section ID, document path, or safe URL.".into());
        }
        attributes.set("link", None, &desired.link);
    }
    desired
        .behavior
        .write_fields(&current.behavior, &mut attributes)
        .ok_or("Check the icon tooltip and link window name.")?;
    if desired.behavior.tooltip != current.behavior.tooltip {
        attributes.set("title", None, &literal_text(&desired.behavior.tooltip));
    }
    if desired.behavior.window != current.behavior.window {
        // A raw underscore can pair with emphasis outside the macro before
        // Asciidoctor substitutes the icon.
        attributes.set("window", None, &literal_text(&desired.behavior.window));
    }

    let source = if desired == current {
        original.to_owned()
    } else {
        let start = original.len() - original.trim_start().len();
        let end = start + original.trim().len();
        let mut edited = original.to_owned();
        let body = attributes.finish();
        let suffix = target_set.map(|set| format!("@{set}")).unwrap_or_default();
        edited.replace_range(
            start..end,
            &format!("icon:{}{suffix}[{body}]", desired.name),
        );
        if read(&edited).as_ref() != Some(&desired) {
            return Err("These settings could not be represented in the existing icon.".into());
        }
        edited
    };
    Ok(InlineMarkup {
        source,
        display: desired.name,
    })
}

fn parts(raw: &str) -> Option<(&str, AttrFields)> {
    let (name, attributes) = raw
        .trim()
        .strip_prefix("icon:")?
        .strip_suffix(']')?
        .split_once('[')?;
    if !valid_name(name)
        || !complete_macro_value(attributes)
        || attributes.chars().any(|ch| ch != '\t' && ch.is_control())
    {
        return None;
    }
    Some((name, AttrFields::parse(attributes).ok()?))
}

fn valid_name(name: &str) -> bool {
    name.split_once('@').map_or_else(
        || valid_authored_name(name),
        |(name, set)| valid_authored_name(name) && valid_authored_name(set),
    )
}

fn valid_authored_name(mut name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    while let Some((literal, reference)) = name.split_once('{') {
        let Some((attribute, suffix)) = reference.split_once('}') else {
            return false;
        };
        if (!literal.is_empty() && !valid_name_part(literal)) || !valid_name_part(attribute) {
            return false;
        }
        name = suffix;
    }
    name.is_empty() || valid_name_part(name)
}

pub(crate) fn valid_name_part(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_font_overrides_while_retaining_their_source_spelling() {
        let shorthand = "icon:heart@far[ 2x, title='Warning sign', set='fab', role=unchanged]";
        let mut draft = read(shorthand).unwrap();
        assert_eq!(draft.name, "heart");
        assert_eq!(draft.font_set.as_deref(), Some("far"));
        assert_eq!(apply(shorthand, &draft).unwrap().source, shorthand);
        draft.font_set = Some("fas".into());
        let selected = apply(shorthand, &draft).unwrap().source;
        assert_eq!(selected, shorthand.replace("@far", "@fas"));
        draft.font_set = None;
        assert_eq!(
            apply(&selected, &draft).unwrap().source,
            "icon:heart[ 2x, title='Warning sign', role=unchanged]"
        );

        let named = "icon:heart[title='Warning sign',set='{house-face}',custom='x,y']";
        draft = read(named).unwrap();
        assert_eq!(draft.font_set.as_deref(), Some("{house-face}"));
        assert_eq!(apply(named, &draft).unwrap().source, named);
        draft.font_set = Some("fas".into());
        let explicit = apply(named, &draft).unwrap().source;
        assert_eq!(explicit, named.replace("{house-face}", "fas"));
        draft.font_set = None;
        let inherited = apply(&explicit, &draft).unwrap().source;
        assert_eq!(inherited, "icon:heart[title='Warning sign',custom='x,y']");
        draft.font_set = Some("far".into());
        assert_eq!(
            apply(&inherited, &draft).unwrap().source,
            "icon:heart[title='Warning sign',custom='x,y',set=far]"
        );
        let empty = "icon:heart[set='']";
        assert_eq!(read(empty).unwrap().font_set.as_deref(), Some(""));
        assert_eq!(apply(empty, &read(empty).unwrap()).unwrap().source, empty);
    }

    #[test]
    fn keeps_an_authored_name_reference_until_the_writer_replaces_it() {
        let source = "icon:arrow-{direction}[1x,title='Named direction',custom='keep,exact']";
        let mut draft = read(source).unwrap();
        assert_eq!(draft.name, "arrow-{direction}");
        assert_eq!(apply(source, &draft).unwrap().source, source);
        draft.size = "2x".into();
        assert_eq!(
            apply(source, &draft).unwrap().source,
            source.replace("1x", "2x")
        );
        draft.size = "1x".into();
        draft.name = "mastercard".into();
        draft.font_set = Some("pf".into());
        assert_eq!(
            apply(source, &draft).unwrap().source,
            "icon:mastercard[1x,title='Named direction',custom='keep,exact',set=pf]"
        );
        assert!(read("icon:{direction[]").is_none());
    }

    #[test]
    fn edits_file_icon_alt_without_changing_title_or_other_fields() {
        let source = "icon:warning[alt='Original alert', title='Notice', custom='keep,exact']";
        let mut draft = read(source).unwrap();
        assert_eq!(draft.alt, "Original alert");
        draft.alt = "Verify [then continue]".into();
        assert_eq!(
            apply(source, &draft).unwrap().source,
            "icon:warning[alt='Verify &#91;then continue&#93;', title='Notice', custom='keep,exact']"
        );
        draft.alt.clear();
        assert_eq!(
            apply(source, &draft).unwrap().source,
            "icon:warning[ title='Notice', custom='keep,exact']"
        );
    }

    #[test]
    fn edits_only_requested_font_icon_properties_and_preserves_unsupported_attributes() {
        let source = "icon:check[ 2x, title='Old tip', role=big, link=\"https://example.test/initial\", window=_blank, opts=nofollow, custom='keep,exact', rotate=90]";
        let mut draft = read(source).unwrap();
        assert_eq!(draft.size, "2x");
        assert_eq!(draft.behavior.tooltip, "Old tip");
        assert_eq!(apply(source, &draft).unwrap().source, source);
        draft.size = "fw".into();
        draft.role = "small".into();
        draft.behavior.tooltip = "Verify [then continue]".into();
        draft.behavior.window = "_self".into();
        draft.link = "https://example.test/updated?q=a&state=on".into();
        let updated = apply(source, &draft).unwrap().source;
        assert_eq!(
            updated,
            "icon:check[ fw, title='Verify &#91;then continue&#93;', role=small, link=\"https://example.test/updated?q=a&state=on\", window=&#95;self, opts=nofollow, custom='keep,exact', rotate=90]"
        );
        assert_eq!(read(&updated), Some(draft));
    }

    #[test]
    fn rejects_new_unsupported_sizes_and_unsafe_icon_links() {
        let source = "icon:check[size='{profile-size}',link=https://example.test/]";
        let mut draft = read(source).unwrap();
        assert_eq!(apply(source, &draft).unwrap().source, source);
        draft.link = "javascript:alert(1)".into();
        assert!(apply(source, &draft).is_err());
        draft.link.clear();
        draft.size = "50x".into();
        assert!(apply(source, &draft).is_err());
    }
}
