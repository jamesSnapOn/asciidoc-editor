//! Search logical project paths. Filesystem access stays with the catalog.
use glob::{MatchOptions, Pattern};

pub(crate) struct Query {
    text: String,
    pattern: Option<Pattern>,
}

impl Query {
    pub fn new(input: &str) -> Self {
        let text = input.trim().replace('\\', "/").to_lowercase();
        let pattern = text
            .contains(['*', '?', '['])
            .then(|| Pattern::new(&text).ok())
            .flatten();
        Self { text, pattern }
    }

    pub fn recursive(&self) -> bool {
        self.pattern.is_some()
    }

    pub fn matches(&self, path: &str) -> bool {
        let Some(pattern) = &self.pattern else {
            return path.to_lowercase().contains(&self.text);
        };
        let candidate = if self.text.contains('/') {
            path
        } else {
            path.rsplit('/').next().unwrap_or(path)
        };
        pattern.matches_with(
            &candidate.to_lowercase(),
            MatchOptions {
                require_literal_separator: true,
                ..MatchOptions::new()
            },
        )
    }
}

// The initial browser-folder dialog runs before a document is mounted.
#[wasm_bindgen::prelude::wasm_bindgen(js_name = filterProjectPaths)]
pub fn filter_project_paths(input: &str, paths: Vec<String>) -> Vec<String> {
    let query = Query::new(input);
    paths
        .into_iter()
        .filter(|path| query.matches(path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_names_and_relative_paths() {
        let path = "Art/Detail/RÄMP-7.PNG";
        for input in [
            "rämp",
            "*.png",
            "RÄMP-?.png",
            "rämp-[0-9].pNg",
            "art/**/*.png",
            "**/rämp*.png",
        ] {
            assert!(Query::new(input).matches(path), "{input}");
        }
        for input in ["*.jpg", "art/*.png", "rämp-??.png", "*.pn"] {
            assert!(!Query::new(input).matches(path), "{input}");
        }
        assert!(!Query::new("*.png").matches("map.png.bak"));
        assert!(Query::new("**/*.png").matches("map.png"));
        assert!(Query::new("[").matches("notes [draft]"));
        assert!(!Query::new("manual").recursive());
    }
}
