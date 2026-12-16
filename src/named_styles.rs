//! Named styles defined by the active Asciidoctor PDF theme.

use crate::i18n::{tr, ui};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, Node, Range};

use crate::{inline, inline_authoring::InlineMarkup, wysiwyg};

pub(crate) const STYLESHEET: &str = "asciidoc-editor-named-styles";

const STANDARD_ROLES: &[(&str, &str, &str, &str)] = &[
    ("underline", "Underline", "text_decoration", "underline"),
    (
        "line-through",
        "Strikethrough",
        "text_decoration",
        "line-through",
    ),
    ("overline", "Overline (HTML)", "text_decoration", "overline"),
    (
        "nobreak",
        "Keep words intact (HTML)",
        "overflow_wrap",
        "normal",
    ),
    (
        "nowrap",
        "Keep phrase on one line (HTML)",
        "white_space",
        "nowrap",
    ),
    (
        "pre-wrap",
        "Preserve whitespace (HTML)",
        "white_space",
        "pre-wrap",
    ),
    ("big", "Larger text", "font_size", "larger"),
    ("small", "Smaller text", "font_size", "smaller"),
];

pub(crate) fn with_standard_roles(mut styles: Vec<NamedStyle>) -> Vec<NamedStyle> {
    for &(role, _, property, value) in STANDARD_ROLES {
        if let Some(style) = styles.iter_mut().find(|style| style.role == role) {
            style
                .formatting
                .entry(property.into())
                .or_insert_with(|| value.into());
        } else {
            styles.push(NamedStyle {
                role: role.into(),
                formatting: BTreeMap::from([(property.into(), value.into())]),
            });
        }
    }
    styles
}

/// A theme name without a directory is resolved by the converter against
/// its bundled themes. Match project paths only when their base is known.
pub(crate) fn theme_path(theme: Option<&str>, directory: Option<&str>) -> Option<PathBuf> {
    let theme = theme.filter(|theme| !theme.is_empty())?;
    let path = if theme.ends_with(".yml") {
        Path::new(directory.unwrap_or_default()).join(theme)
    } else {
        Path::new(directory?).join(format!("{theme}-theme.yml"))
    };
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if resolved.file_name().is_some_and(|part| part != "..") => {
                resolved.pop();
            }
            Component::ParentDir if resolved.has_root() => {}
            _ => resolved.push(component.as_os_str()),
        }
    }
    Some(resolved)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedStyle {
    pub(crate) role: String,
    pub(crate) formatting: BTreeMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Phrase,
    Paragraph,
}

impl NamedStyle {
    /// Only offer a theme role as an image frame if it draws a visible line.
    /// Do not apply a role's typography or paragraph layout to a figure.
    pub(crate) fn frame_css(&self) -> Option<String> {
        if !crate::source::valid_frame_role(&self.role)
            || matches!(self.role.as_str(), "image" | "imageblock" | "content")
            || self.formatting.get("border_color").is_some_and(|s| s == "transparent")
        {
            return None;
        }
        let (width, unit) = length(self.formatting.get("border_width")?)?;
        if width.parse::<f64>().ok()? == 0.0 || unit == "%" {
            return None;
        }
        let mut css = format!("border-style:solid;border-width:{width}{unit};");
        let mut put = |property: &str, value: &str| css.push_str(&format!("{property}:{value};"));
        if let Some(color) = self.formatting.get("border_color") {
            set_color(&mut put, "border-color", color);
        }
        if let Some(radius) = self.formatting.get("border_radius") {
            set_length(&mut put, "border-radius", radius);
        }
        Some(css)
    }

    pub(crate) fn supports(&self, scope: Scope) -> bool {
        !self.declarations(scope).is_empty()
    }

    fn declarations(&self, scope: Scope) -> String {
        let mut css = String::new();
        let mut put = |property: &str, value: &str| css.push_str(&format!("{property}:{value};"));
        for (key, value) in &self.formatting {
            let value = value.as_str();
            match key.as_str() {
                "font_color" => set_color(&mut put, "color", value),
                "font_size" if matches!(value, "larger" | "smaller") => put("font-size", value),
                "font_size" => set_length(&mut put, "font-size", value),
                "font_family" if valid_family(value) => put("font-family", &format!("\"{value}\"")),
                "font_style" => match value {
                    "normal" => {
                        put("font-style", "normal");
                        put("font-weight", "normal");
                    }
                    "bold" => put("font-weight", "bold"),
                    "italic" | "normal_italic" => put("font-style", "italic"),
                    "bold_italic" | "bold-italic" => {
                        put("font-style", "italic");
                        put("font-weight", "bold");
                    }
                    _ => {}
                },
                "text_transform"
                    if matches!(value, "none" | "uppercase" | "lowercase" | "capitalize") =>
                {
                    put("text-transform", value)
                }
                "text_align"
                    if scope == Scope::Paragraph
                        && matches!(value, "left" | "center" | "right" | "justify") =>
                {
                    put("text-align", value)
                }
                "background_color" if scope == Scope::Phrase => {
                    set_color(&mut put, "background-color", value)
                }
                "border_color" if scope == Scope::Phrase => {
                    set_color(&mut put, "border-color", value)
                }
                "border_radius" if scope == Scope::Phrase => {
                    set_length(&mut put, "border-radius", value)
                }
                "border_width" if scope == Scope::Phrase && length(value).is_some() => {
                    put("border-style", "solid");
                    set_length(&mut put, "border-width", value);
                }
                "text_decoration"
                    if scope == Scope::Phrase
                        && matches!(value, "none" | "underline" | "line-through" | "overline") =>
                {
                    put("text-decoration-line", value)
                }
                "white_space"
                    if scope == Scope::Phrase && matches!(value, "nowrap" | "pre-wrap") =>
                {
                    put("white-space", value);
                }
                "overflow_wrap" if scope == Scope::Phrase && value == "normal" => {
                    put("overflow-wrap", value);
                }
                "text_decoration_color" if scope == Scope::Phrase => {
                    set_color(&mut put, "text-decoration-color", value)
                }
                "text_decoration_width" if scope == Scope::Phrase => {
                    set_length(&mut put, "text-decoration-thickness", value)
                }
                _ => {}
            }
        }
        css
    }

    pub(crate) fn label(&self) -> String {
        if let Some((_, label, _, _)) = STANDARD_ROLES
            .iter()
            .find(|(role, _, _, _)| *role == self.role)
        {
            return (*label).into();
        }
        let mut letters = self.role.chars();
        let first = letters
            .next()
            .map(|ch| ch.to_uppercase().collect::<String>())
            .unwrap_or_default();
        format!("{first}{}", letters.as_str().replace('-', " "))
    }
}

pub(crate) fn stylesheet(styles: &[NamedStyle]) -> String {
    let mut css = String::new();
    for style in styles.iter().filter(|style| valid_role(&style.role)) {
        let role = &style.role;
        if let Some(frame) = style.frame_css() {
            css.push_str(&format!(
                "#content .imageblock[class~=\"{role}\"] > .content img{{{frame}}}\n"
            ));
        }
        let phrase = style.declarations(Scope::Phrase);
        if !phrase.is_empty() {
            css.push_str(&format!(
                "#content :is(span,strong,em,code,mark,sup,sub)[class~=\"{role}\"]{{{phrase}}}\n"
            ));
        }
        let paragraph = style.declarations(Scope::Paragraph);
        if !paragraph.is_empty() {
            css.push_str(&format!(
                "#content .paragraph[class~=\"{role}\"]>p{{{paragraph}}}\n"
            ));
        }
    }
    css
}

pub(crate) fn valid_role(role: &str) -> bool {
    !role.is_empty()
        && role
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn valid_family(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '+' | '-' | '_' | '.'))
}

fn set_color(put: &mut impl FnMut(&str, &str), property: &str, value: &str) {
    if value == "transparent" {
        put(property, value);
    } else {
        let hex = value.trim_start_matches('#');
        if matches!(hex.len(), 3 | 6) && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            put(property, &format!("#{hex}"));
        }
    }
}

fn length(value: &str) -> Option<(&str, &str)> {
    let end = value
        .bytes()
        .take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
        .count();
    let (number, unit) = value.split_at(end);
    let unit = match unit {
        "" => "pt",
        "pt" | "px" | "em" | "rem" | "%" => unit,
        _ => return None,
    };
    number
        .parse::<f64>()
        .ok()
        .filter(|amount| amount.is_finite() && *amount >= 0.0)?;
    Some((number, unit))
}

fn set_length(put: &mut impl FnMut(&str, &str), property: &str, value: &str) {
    if let Some((number, unit)) = length(value) {
        put(property, &format!("{number}{unit}"));
    }
}

pub(crate) fn current_roles<'a>(
    roles: impl Iterator<Item = &'a str>,
    catalog: &[NamedStyle],
    scope: Scope,
) -> Vec<String> {
    roles
        .filter(|role| {
            catalog
                .iter()
                .any(|style| style.role == *role && style.supports(scope))
        })
        .map(str::to_owned)
        .collect()
}

pub(crate) fn update_block_roles(roles: &str, current: &str, requested: &str) -> String {
    if current == requested {
        return roles.to_owned();
    }
    let mut roles = roles.split_whitespace().collect::<Vec<_>>();
    if let Some(index) = roles.iter().position(|role| *role == current) {
        if requested.is_empty() || roles.contains(&requested) {
            roles.remove(index);
        } else {
            roles[index] = requested;
        }
    } else if !requested.is_empty() && !roles.contains(&requested) {
        roles.push(requested);
    }
    roles.join(" ")
}

#[derive(Clone)]
pub(crate) struct InlineTarget {
    pub(crate) range: Range,
    body: String,
    visible: String,
    saved: Option<(String, String)>,
}

pub(crate) fn capture_inline(document: &Document) -> Option<InlineTarget> {
    let (range, display) = wysiwyg::selection_range(document)?;
    let node = range.common_ancestor_container().ok()?;
    let element = if node.node_type() == Node::ELEMENT_NODE {
        node.unchecked_into::<Element>()
    } else {
        node.parent_element()?
    };
    if let Some(span) = element
        .closest(&format!("[{}]", inline::STYLE_PREFIX))
        .ok()?
    {
        return capture_styled(range, span);
    }
    if display.trim().is_empty() || display.contains(['\n', '\r']) {
        return None;
    }
    let fragment = range.clone_contents().ok()?;
    Some(InlineTarget {
        range,
        body: inline::to_asciidoc(&inline::from_node(&fragment)),
        visible: display,
        saved: None,
    })
}

fn capture_styled(range: Range, span: Element) -> Option<InlineTarget> {
    let prefix = span.get_attribute(inline::STYLE_PREFIX)?;
    let delimiter = span.get_attribute(inline::SOURCE_DELIMITER)?;
    range.select_node(&span).ok()?;
    Some(InlineTarget {
        range,
        body: inline::to_asciidoc(&inline::from_node(&span)),
        visible: span.text_content()?,
        saved: Some((prefix, delimiter)),
    })
}

impl InlineTarget {
    pub(crate) fn current(&self, styles: &[NamedStyle]) -> Vec<String> {
        self.saved.as_ref().map_or_else(Vec::new, |(prefix, _)| {
            let roles = inline_role_ranges(prefix);
            current_roles(roles.iter().map(|(_, role)| *role), styles, Scope::Phrase)
        })
    }

    pub(crate) fn markup(&self, current: &str, requested: &str) -> Result<InlineMarkup, String> {
        let source = if let Some((prefix, delimiter)) = &self.saved {
            let prefix = change_inline_roles(prefix, current, requested)?;
            if prefix.is_empty() && matches!(delimiter.as_str(), "#" | "##") {
                self.body.clone()
            } else {
                format!("{prefix}{delimiter}{}{delimiter}", self.body)
            }
        } else if requested.is_empty() {
            self.body.clone()
        } else if valid_role(requested) && !self.body.contains("##") {
            format!("[.{requested}]##{}##", self.body)
        } else {
            return Err("Select text within one styled phrase to change its style.".into());
        };
        Ok(InlineMarkup {
            source,
            display: self.visible.clone(),
        })
    }
}

fn inline_role_ranges(prefix: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let Some(attributes) = prefix
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    else {
        return Vec::new();
    };
    if valid_role(attributes) {
        return vec![(1..prefix.len() - 1, attributes)];
    }
    if !attributes.starts_with(['.', '#', '%']) {
        return Vec::new();
    }
    prefix
        .match_indices('.')
        .filter_map(|(start, _)| {
            let raw = &prefix[start + 1..];
            let name = &raw[..raw.find(['.', '#', '%', ']']).unwrap_or(raw.len())];
            valid_role(name).then_some((start..start + 1 + name.len(), name))
        })
        .collect()
}

fn change_inline_roles(prefix: &str, current: &str, requested: &str) -> Result<String, String> {
    if current == requested {
        return Ok(prefix.to_owned());
    }
    if !requested.is_empty() && !valid_role(requested) {
        return Err("Choose one of the template’s named styles.".into());
    }
    let Some(attributes) = prefix
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    else {
        return Err("The existing phrase attributes could not be located.".into());
    };
    if valid_role(attributes) {
        return Ok(if attributes == current {
            if requested.is_empty() {
                String::new()
            } else {
                format!("[{requested}]")
            }
        } else if requested.is_empty() || attributes == requested {
            prefix.into()
        } else {
            format!("[.{attributes}.{requested}]")
        });
    }
    if !attributes.starts_with(['.', '#', '%']) {
        return Err("This phrase uses an attribute format that cannot be changed here.".into());
    }
    let roles = inline_role_ranges(prefix);
    let mut next = prefix.to_owned();
    if let Some((range, _)) = roles.iter().find(|(_, role)| *role == current) {
        let replacement =
            if requested.is_empty() || roles.iter().any(|(_, role)| *role == requested) {
                String::new()
            } else {
                format!(".{requested}")
            };
        next.replace_range(range.clone(), &replacement);
    } else if !requested.is_empty() && !roles.iter().any(|(_, role)| *role == requested) {
        let insertion = roles.last().map_or_else(
            || prefix.find('%').unwrap_or(prefix.len() - 1),
            |(range, _)| range.end,
        );
        next.insert_str(insertion, &format!(".{requested}"));
    }
    if next == "[]" {
        next.clear();
    }
    Ok(next)
}

#[component]
pub(crate) fn NamedStylePanel(
    styles: Vec<NamedStyle>,
    scope: Scope,
    initial: Vec<String>,
    apply: Callback<(String, String), Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let first = initial.first().cloned().unwrap_or_default();
    let chosen = RwSignal::new(first.clone());
    let applied = RwSignal::new(first);
    let error = RwSignal::new(None::<String>);
    let style_label = |style: &NamedStyle| {
        let label = style.label();
        if STANDARD_ROLES.iter().any(|(role, ..)| *role == style.role) {
            ui(label).into_any()
        } else {
            label.into_any()
        }
    };
    let attached = initial.into_iter().filter_map(|role| {
        let label = style_label(styles.iter().find(|style| style.role == role)?);
        let selected = role.clone();
        Some(view! { <option value=role selected=move || applied.with(|old| *old == selected)>{label}</option> })
    }).collect_view();
    let controls = styles.into_iter().filter(|style| style.supports(scope)).map(|style| {
        let label = style_label(&style);
        let value = style.role;
        let selected = value.clone();
        view! { <option value=value selected=move || chosen.with(|current| *current == selected)>{label}</option> }
    }).collect_view();
    let label = if scope == Scope::Phrase {
        "Phrase style"
    } else {
        "Paragraph style"
    };
    view! {
        <form class="panel image-panel" aria-label=tr("Named style") node_ref=crate::authoring_panel::focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                match apply.run((applied.get_untracked(), chosen.get_untracked())) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            {(!attached.is_empty()).then(|| view! {
                <label>{tr("Applied style")}
                    <select aria-label=tr("Applied style") on:change=move |event| {
                        let role = event_target_value(&event);
                        applied.set(role.clone());
                        chosen.set(role);
                    }>
                        {attached}
                        <option value="" selected=move || applied.with(String::is_empty)>{tr("Add another style")}</option>
                    </select>
                </label>
            })}
            <label>{label}
                <select data-panel-focus="" aria-label=ui(label) on:change=move |event| chosen.set(event_target_value(&event))>
                    <option value="" selected=move || chosen.with(String::is_empty)>{tr("Use template default")}</option>
                    {controls}
                </select>
            </label>
            <button type="submit" class="button">{tr("Apply named style")}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_standard_roles_and_keeps_active_template_values() {
        let styles = with_standard_roles(vec![NamedStyle {
            role: "big".into(),
            formatting: BTreeMap::from([("font_size".into(), "24pt".into())]),
        }]);
        assert_eq!(styles.iter().filter(|style| style.role == "big").count(), 1);
        assert_eq!(styles[0].declarations(Scope::Phrase), "font-size:24pt;");
        let css = stylesheet(&styles);
        for setting in [
            "text-decoration-line:overline",
            "white-space:nowrap",
            "white-space:pre-wrap",
            "overflow-wrap:normal",
        ] {
            assert!(css.contains(setting));
        }
    }

    #[test]
    fn resolves_equivalent_theme_locations_without_matching_bundled_names() {
        assert_eq!(
            theme_path(Some("named-style"), Some("../_themes/.")),
            theme_path(Some("../_themes/named-style-theme.yml"), None),
        );
        assert_eq!(
            theme_path(
                Some("named-style-theme.yml"),
                Some("/profile/theme/../_themes")
            ),
            Some(PathBuf::from("/profile/_themes/named-style-theme.yml")),
        );
        assert_eq!(theme_path(Some("named-style"), None), None);
    }

    #[test]
    fn maps_theme_properties_to_the_supported_canvas_scope() {
        let style = NamedStyle {
            role: "inspection-note".into(),
            formatting: [
                ("font_color", "146F4A"),
                ("font_size", "15"),
                ("background_color", "f0f0f0"),
                ("text_align", "center"),
                ("font_family", "test;url(example)"),
            ]
            .map(|(name, value)| (name.into(), value.into()))
            .into_iter()
            .collect(),
        };
        let phrase = style.declarations(Scope::Phrase);
        assert!(phrase.contains("color:#146F4A;") && phrase.contains("font-size:15pt;"));
        assert!(phrase.contains("background-color:#f0f0f0;") && !phrase.contains("text-align"));
        let paragraph = style.declarations(Scope::Paragraph);
        assert!(
            paragraph.contains("text-align:center;") && !paragraph.contains("background-color")
        );
        assert!(!stylesheet(&[style]).contains("url("));
    }

    #[test]
    fn changes_only_the_chosen_role() {
        assert_eq!(
            update_block_roles("part instruction note", "instruction", "caution"),
            "part caution note"
        );
        assert_eq!(
            update_block_roles("part caution note", "caution", ""),
            "part note"
        );
        assert_eq!(
            change_inline_roles("[.component.instruction#panel]", "instruction", "caution")
                .unwrap(),
            "[.component.caution#panel]"
        );
        assert_eq!(
            change_inline_roles("[.component.caution#panel]", "caution", "").unwrap(),
            "[.component#panel]"
        );
        assert_eq!(
            change_inline_roles("[.instruction]", "instruction", "").unwrap(),
            ""
        );
    }

    #[test]
    fn preserves_legacy_single_roles_when_adding_or_switching_styles() {
        assert_eq!(
            change_inline_roles("[component]", "", "warning").unwrap(),
            "[.component.warning]"
        );
        assert_eq!(
            change_inline_roles("[warning]", "warning", "declared").unwrap(),
            "[declared]"
        );
        assert_eq!(change_inline_roles("[warning]", "warning", "").unwrap(), "");
        assert!(change_inline_roles("[a.legacy-role]", "", "warning").is_err());
    }
}
