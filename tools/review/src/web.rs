use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use regex::Regex;
use sha2::{Digest, Sha384};
use std::{fs, path::Path};

pub const NOTICES: &[&str] = &[
    "font-awesome/ASCIIDOCTOR-PDF-LICENSE.txt",
    "font-awesome/FONT-AWESOME-LICENSE.txt",
    "foundation-icons/FOUNDATION-ICONS-LICENSE.txt",
    "font-awesome/OFL-1.1.txt",
    "paymentfont/PAYMENTFONT-MIT-LICENSE.txt",
];

pub struct Editor {
    pub index: String,
    pub js: (String, Vec<u8>),
    pub wasm: (String, Vec<u8>),
}

fn read(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected a regular file: {}",
        path.display()
    );
    fs::read(path).with_context(|| format!("Cannot read {}", path.display()))
}

impl Editor {
    // Select only the JS and WebAssembly pair referenced by Trunk, even in a reused dist.
    pub fn load(dist: &Path) -> Result<Self> {
        let index = String::from_utf8(read(&dist.join("index.html"))?)?;
        let links = Regex::new(r"(?i)<link\s[^>]*>")?;
        let href =
            Regex::new(r#"(?i:\shref)=["']/?(asciidoc-editor-[a-f0-9]+(\.js|_bg\.wasm))["']"#)?;
        let sri = Regex::new(r#"(?i:\sintegrity)=["']sha384-([^"']+)["']"#)?;
        let asset = |suffix: &str| -> Result<_> {
            let mut selected = None;
            for tag in links.find_iter(&index) {
                let Some(m) = href.captures(tag.as_str()) else {
                    continue;
                };
                if &m[2] != suffix {
                    continue;
                }
                ensure!(selected.is_none(), "Duplicate editor asset {suffix}");
                let name = &m[1];
                let data = read(&dist.join(name))?;
                let expected = STANDARD.encode(Sha384::digest(&data));
                ensure!(
                    sri.captures(tag.as_str()).is_some_and(|s| s[1] == expected),
                    "Integrity check failed for {name}"
                );
                selected = Some((name.to_owned(), data));
            }
            selected.with_context(|| format!("Trunk index is missing {suffix}"))
        };
        let js = asset(".js")?;
        let wasm = asset("_bg.wasm")?;
        ensure!(
            js.0.trim_end_matches(".js") == wasm.0.trim_end_matches("_bg.wasm"),
            "Mismatched Trunk build hashes"
        );
        Ok(Self { index, js, wasm })
    }

    /// The files of the web build, by name.
    pub fn files(&self) -> [(&str, &[u8]); 3] {
        [
            ("index.html", self.index.as_bytes()),
            (&self.js.0, &self.js.1),
            (&self.wasm.0, &self.wasm.1),
        ]
    }

    pub fn check_desktop(&self) -> Result<()> {
        ensure!(
            self.index.contains("data-asciidoc-desktop")
                && contains(&self.wasm.1, b"composeOnOpen"),
            "Rebuild the project-enabled editor before packaging"
        );
        Ok(())
    }
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dir: &Path, wasm: &[u8]) -> Result<String> {
        let mut html = String::new();
        for (suffix, data) in [(".js", b"export default 1".as_slice()), ("_bg.wasm", wasm)] {
            let name = format!("asciidoc-editor-ab12{suffix}");
            fs::write(dir.join(&name), data)?;
            let digest = STANDARD.encode(Sha384::digest(data));
            html.push_str(&format!(
                r#"<link href="/{name}" integrity="sha384-{digest}">"#
            ));
        }
        fs::write(dir.join("index.html"), &html)?;
        Ok(html)
    }

    #[test]
    fn load_selects_the_indexed_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fixture(dir, b"\0asm\xffengine")?;
        fs::write(dir.join("asciidoc-editor-dead.js"), "old")?;
        let editor = Editor::load(dir)?;
        assert_eq!(editor.js.0, "asciidoc-editor-ab12.js");
        assert_eq!(editor.js.1, b"export default 1");
        assert_eq!(editor.wasm.0, "asciidoc-editor-ab12_bg.wasm");
        assert_eq!(editor.wasm.1, b"\0asm\xffengine");
        assert!(editor.check_desktop().is_err());
        Ok(())
    }

    #[test]
    fn rejects_stale_duplicate_incomplete_or_linked_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let index = dir.join("index.html");
        let html = fixture(dir, b"engine")?;
        for invalid in [html.repeat(2), html.split_once('>').unwrap().1.to_owned()] {
            fs::write(&index, invalid)?;
            assert!(Editor::load(dir).is_err());
        }
        let js = dir.join("asciidoc-editor-ab12.js");
        let other = dir.join("asciidoc-editor-cd34.js");
        fs::copy(&js, &other)?;
        fs::write(&index, html.replace("ab12.js", "cd34.js"))?;
        assert!(Editor::load(dir).is_err());
        fs::write(&index, html)?;
        fs::write(&js, b"changed")?;
        assert!(Editor::load(dir).is_err());
        #[cfg(unix)]
        {
            fs::remove_file(&js)?;
            std::os::unix::fs::symlink(other, js)?;
            assert!(Editor::load(dir).is_err());
        }
        Ok(())
    }
}
