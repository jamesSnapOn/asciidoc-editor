//! Experimental AsciiDoc to Typst adapter. Read one trusted draft on stdin.
mod layout;
#[path = "../../../src/include_edit/paths.rs"]
mod paths;
use std::collections::HashMap;
type Values = HashMap<String, String>;

fn header(source: &str) -> Values {
    let Some(end) = source
        .lines()
        .position(|line| line.starts_with("include::"))
    else {
        return Values::new();
    };
    paths::header_values(&Parser::default().parse(source), end)
}

use anyhow::{Context, Result, ensure};
use asciidoc_parser::{
    Document, Parser, SafeMode,
    attributes::Attrlist,
    document::InterpretedValue,
    parser::{IncludeContent, IncludeFileHandler, IncludeResolution, ModificationContext},
};
use serde::Deserialize;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
use typst_as_lib::{TypstEngine, typst_kit_options::TypstKitFontOptions};

#[derive(Deserialize)]
struct Request {
    root: PathBuf,
    file: PathBuf,
    draft: Option<String>,
    source: String,
    #[serde(default)]
    attributes: Vec<String>,
    theme: Option<String>,
    themes_dir: Option<String>,
}

fn local(root: &Path, path: &Path) -> Result<PathBuf> {
    let path =
        dunce::canonicalize(path).with_context(|| format!("Cannot open {}", path.display()))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "Expected a file inside the project"
    );
    Ok(path)
}

#[derive(Debug)]
struct Includes {
    root: PathBuf,
    base: PathBuf,
    documents: RefCell<Vec<String>>,
    primary: Values,
    owners: RefCell<HashMap<String, (PathBuf, Values)>>,
}

impl IncludeFileHandler for Includes {
    fn resolve_target(
        &self,
        source: Option<&str>,
        target: &str,
        _: &Attrlist<'_>,
        parser: &Parser,
    ) -> IncludeResolution {
        let origin = paths::origin_name(source, target);
        let mut owners = self.owners.borrow_mut();
        let owner = source.and_then(|s| owners.get(s));
        let Some(target) =
            paths::expand_include_target(target, parser, owner.map(|x| &x.1), &self.primary)
        else {
            return IncludeResolution::NotFound;
        };
        let path = owner.map_or(&self.base, |x| &x.0).join(target);
        let Ok(path) = local(&self.root, &path) else {
            return IncludeResolution::NotFound;
        };
        match fs::read_to_string(&path) {
            Ok(text) => {
                owners.insert(origin, (path.parent().unwrap().to_owned(), header(&text)));
                self.documents.borrow_mut().push(text.clone());
                IncludeContent::new(text).into()
            }
            Err(_) => IncludeResolution::NotReadable,
        }
    }
}

fn attr(doc: &Document<'_>, key: &str) -> Option<String> {
    match doc.attribute_value(key) {
        InterpretedValue::Value(v) if !v.is_empty() => Some(v.clone()),
        _ => None,
    }
}

fn with_attribute(parser: Parser, s: &str) -> Parser {
    let s = s.trim_end_matches('@');
    let (name, val) = s.split_once('=').unwrap_or((s, ""));
    let mode = ModificationContext::ApiOnly;
    if let Some(key) = name.strip_prefix('!').or_else(|| name.strip_suffix('!')) {
        parser.with_intrinsic_attribute_bool(key, false, mode)
    } else if val.is_empty() {
        parser.with_intrinsic_attribute_bool(name, true, mode)
    } else {
        parser.with_intrinsic_attribute(name, val, mode)
    }
}

type Assets = BTreeMap<String, Vec<u8>>;
fn generate(req: Request) -> Result<(String, Assets)> {
    let root = dunce::canonicalize(req.root)?;
    let file = local(&root, &root.join(&req.file))?;
    let base = file.parent().unwrap();
    let name = req
        .draft
        .as_deref()
        .unwrap_or_else(|| file.file_name().unwrap().to_str().unwrap_or("draft.adoc"));
    let includes = Rc::new(Includes {
        primary: header(&req.source),
        owners: RefCell::default(),
        root: root.clone(),
        base: base.to_owned(),
        documents: RefCell::new(vec![req.source.clone()]),
    });
    let mut parser = Parser::default()
        .with_primary_file_name(name)
        .with_safe_mode(SafeMode::Safe)
        .with_include_file_handler(includes.clone())
        .with_intrinsic_attribute("backend", "pdf", ModificationContext::ApiOnly)
        .with_intrinsic_attribute_bool("backend-pdf", true, ModificationContext::ApiOnly)
        .with_intrinsic_attribute_bool("backend-html5", false, ModificationContext::ApiOnly);
    for arg in &req.attributes {
        parser = with_attribute(parser, arg);
    }
    let doc = parser.parse(&req.source);
    for warning in doc.warnings().take(15) {
        eprintln!("{}", warning.warning);
    }
    let opts = adocers_typst::Options {
        icons: attr(&doc, "icons").as_deref() == Some("font"),
        highlight: true,
        ..Default::default()
    };
    let book = layout::Layout::new(&doc, &root, base, req.theme, req.themes_dir)?;
    let mut parts = adocers_typst::project_markup(
        &doc,
        base,
        &opts,
        Some(&root.canonicalize()?),
        !book.custom_cover(),
    );
    for target in parts.missing {
        eprintln!("Missing picture: {target}");
    }
    let mut assets = Assets::new();
    book.figures(
        &mut parts.body,
        &mut assets,
        parts.images,
        &includes.documents.borrow(),
    )?;
    let markup = book.apply(parts.preamble, &parts.body, &mut assets)?;
    Ok((markup, assets))
}

fn compile(markup: String, assets: &Assets) -> Result<Vec<u8>> {
    let engine = TypstEngine::builder()
        .main_file(markup)
        .search_fonts_with(TypstKitFontOptions::default().include_system_fonts(true))
        .with_static_file_resolver(
            assets
                .iter()
                .map(|(name, data)| (name.as_str(), data.as_slice())),
        )
        .build();
    let compiled = engine.compile();
    for warning in compiled.warnings.iter().take(10) {
        eprintln!("{}", warning.message);
    }
    let doc = compiled
        .output
        .map_err(|e| anyhow::anyhow!("Typst layout failed: {e}"))?;
    typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default())
        .map_err(|e| anyhow::anyhow!("Typst PDF failed: {e:?}"))
}

fn main() -> Result<()> {
    let req: Request = serde_json::from_reader(io::stdin().lock())?;
    let (markup, assets) = generate(req)?;
    if std::env::args().nth(1).as_deref() == Some("--markup") {
        print!("{markup}");
    } else {
        io::stdout().lock().write_all(&compile(markup, &assets)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    #[test]
    fn draft_includes_variants_table_images_and_spaces() {
        let folder = tempdir().unwrap();
        let root = folder.path();
        fs::create_dir(root.join("chapters")).unwrap();
        fs::write(root.join("book.adoc"), "Old version").unwrap();
        fs::write(
            root.join("chapters/topic.adoc"),
            "== Setup\n\ninclude::figure.adoc[]\n",
        )
        .unwrap();
        fs::write(root.join("chapters/figure.adoc"),"image:step one.svg[pdfwidth=60%]\n\n[cols=\"1a,3\"]\n|===\n|image::sign.svg[]\n|Important\n|===\n").unwrap();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="10"><rect width="8" height="10"/></svg>"#;
        for img in ["step one.svg", "sign.svg"] {
            fs::write(root.join(img), svg).unwrap();
        }
        let req=Request{root:root.into(),file:"book.adoc".into(), draft:None,
            source:"= Example\n:doctype: book\n:toc:\n\nifdef::workshop[]\ninclude::chapters/topic.adoc[]\nendif::[]\n".into(),
            attributes:vec!["workshop".into()],theme:None,themes_dir:None};
        let (src, assets) = generate(req).unwrap();
        assert!(src.contains("Setup") && src.contains("Important") && !src.contains("Old version"));
        assert!(!src.contains("[Preface]"));
        assert!(src.contains("width: 60%"));
        assert_eq!(assets.len(), 2);
        let pdf = compile(src, &assets).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }
    #[test]
    fn pictures_and_includes_stay_in_project() {
        let folder = tempdir().unwrap();
        let root = folder.path().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("manual.asc"), "").unwrap();
        fs::write(folder.path().join("private.svg"), "outside document").unwrap();
        let req=Request{root,file:"manual.asc".into(), draft:None,source:"= Example\n\ninclude::../private.svg[]\n\nimage::../private.svg[]\n\nimage:../private.svg[]".into(),attributes:vec![],theme:None,themes_dir:None};
        let (src, assets) = generate(req).unwrap();
        assert!(assets.is_empty());
        assert!(!src.contains("outside document"));
    }
}
