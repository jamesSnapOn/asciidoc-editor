//! Resolve paths from the original include names reported by the parser.
use asciidoc_parser::{Document, Parser, document::InterpretedValue};
use std::collections::HashMap;

pub(crate) fn header_values(
    document: &Document<'_>,
    first_include: usize,
) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for attribute in document
        .header()
        .attributes()
        .filter(|entry| entry.name().line() <= first_include)
    {
        let name = attribute.name().data().to_ascii_lowercase();
        match attribute.value() {
            InterpretedValue::Value(value) => {
                values.insert(name, value.clone());
            }
            InterpretedValue::Set => {
                values.insert(name, String::new());
            }
            InterpretedValue::Unset => {
                values.remove(&name);
            }
        }
    }
    values
}

pub(crate) fn expand_include_target(
    target: &str,
    parser: &Parser,
    owner: Option<&HashMap<String, String>>,
    root: &HashMap<String, String>,
) -> Option<String> {
    // The preprocessor normally substitutes every path attribute. Some files
    // declare attributes before their title, where the full parser recognizes
    // the header but the include preprocessor may not. Resolve those remaining
    // references from the owning file without changing the document source.
    let mut target_rest = target;
    let mut expanded = String::new();
    while let Some((prefix, placeholder)) = target_rest.split_once('{') {
        expanded.push_str(prefix);
        let (name, rest) = placeholder.split_once('}')?;
        let name = name.to_ascii_lowercase();
        match parser.attribute_value(&name) {
            InterpretedValue::Value(value) => expanded.push_str(&value),
            InterpretedValue::Set => {}
            InterpretedValue::Unset => expanded.push_str(
                owner
                    .and_then(|values| values.get(&name))
                    .or_else(|| root.get(&name))?,
            ),
        }
        target_rest = rest;
    }
    expanded.push_str(target_rest);
    Some(expanded)
}

// The parser records local include origins relative to the primary document's
// directory. The server independently verifies and canonicalizes actual file paths.
pub(crate) fn origin_name(from: Option<&str>, target: &str) -> String {
    if target.starts_with('/') {
        return target.into();
    }
    let directory = from
        .and_then(|path| path.rsplit_once('/').map(|(dir, _)| dir))
        .unwrap_or_default();
    let mut parts = Vec::new();
    for component in directory.split('/').chain(target.split('/')) {
        match component {
            "" | "." => {}
            ".." if parts.last().is_some_and(|part| *part != "..") => {
                parts.pop();
            }
            component => parts.push(component),
        }
    }
    format!(
        "{}{}",
        if from.is_some_and(|path| path.starts_with('/')) {
            "/"
        } else {
            ""
        },
        parts.join("/")
    )
}
