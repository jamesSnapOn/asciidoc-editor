use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use regex::Regex;
use sha2::{Digest, Sha256, Sha384};
use std::{fs, io::Write, path::Path};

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

fn pack(data: &[u8]) -> Result<String> {
    let mut output = GzEncoder::new(Vec::new(), Compression::default());
    output.write_all(data)?;
    Ok(STANDARD.encode(output.finish()?))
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
        ensure!(
            contains(&wasm.1, b"data-asciidoc-review"),
            "Rebuild the editor for offline use"
        );
        Ok(Self { index, js, wasm })
    }

    pub fn check_desktop(&self) -> Result<()> {
        ensure!(
            self.index.contains("data-asciidoc-desktop")
                && contains(&self.wasm.1, b"composeOnOpen"),
            "Rebuild the project-enabled editor before packaging"
        );
        Ok(())
    }

    pub fn offline(&self) -> Result<String> {
        let mut notices = format!(
            "LICENSE\n{}",
            fs::read_to_string(crate::repo().join("LICENSE"))?
        );
        for file in NOTICES {
            let name = file.rsplit('/').next().unwrap();
            let text = fs::read_to_string(crate::repo().join("assets").join(file))?;
            notices.push_str(&format!("\n\n{name}\n{text}"));
        }
        let escaped = notices
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        // HTML parsing normalizes CRLF before the browser checks the script hash.
        let boot = include_str!("../boot.js").replace("\r\n", "\n");
        Ok(include_str!("../index.html")
            .replace("@HASH@", &STANDARD.encode(Sha256::digest(boot.as_bytes())))
            .replace("@BOOT@", &boot)
            .replace("@LICENSES@", &escaped)
            .replace("@BINDINGS@", &pack(&self.js.1)?)
            .replace("@ENGINE@", &pack(&self.wasm.1)?))
    }
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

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
    fn offline_payload_and_policy_match_the_indexed_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fixture(dir, b"\0asm\xffdata-asciidoc-review")?;
        fs::write(dir.join("asciidoc-editor-dead.js"), "old")?;
        let editor = Editor::load(dir)?;
        assert!(editor.check_desktop().is_err());
        let html = editor.offline()?;
        for (id, expected) in [("bindings", editor.js.1), ("engine", editor.wasm.1)] {
            let value = html
                .split_once(&format!("id=\"{id}\">"))
                .unwrap()
                .1
                .split('<')
                .next()
                .unwrap();
            let data = STANDARD.decode(value)?;
            let mut actual = vec![];
            flate2::read::GzDecoder::new(&data[..]).read_to_end(&mut actual)?;
            assert_eq!(expected, actual);
        }
        let script = html
            .split_once("<script type=\"module\">")
            .unwrap()
            .1
            .split_once("</script>")
            .unwrap()
            .0;
        assert_eq!(script, include_str!("../boot.js").replace("\r\n", "\n"));
        assert!(html.contains(&format!(
            "script-src 'sha256-{}'",
            STANDARD.encode(Sha256::digest(script))
        )));
        Ok(())
    }

    #[test]
    fn rejects_old_stale_duplicate_incomplete_or_linked_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fixture(dir, b"old")?;
        assert!(Editor::load(dir).is_err());
        let index = dir.join("index.html");
        let html = fixture(dir, b"data-asciidoc-review")?;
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
