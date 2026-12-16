use super::{Assets, attr, local};
use anyhow::Result;
use asciidoc_parser::Document;
use regex::Regex;
use serde_yaml_ng::Value;
use std::{collections::HashMap, fmt::Write};
use std::{fs, path::Path};

pub struct Layout<'a, 'b> {
    doc: &'a Document<'b>,
    root: &'a Path,
    base: &'a Path,
    theme: Value,
}
fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}
fn expand(doc: &Document<'_>, s: &str) -> String {
    Regex::new(r"\{([\w-]+)\}")
        .unwrap()
        .replace_all(s, |c: &regex::Captures| {
            attr(doc, &c[1]).unwrap_or_else(|| c[0].to_owned())
        })
        .into_owned()
}

impl<'a, 'b> Layout<'a, 'b> {
    pub fn new(
        doc: &'a Document<'b>,
        root: &'a Path,
        base: &'a Path,
        theme: Option<String>,
        dir: Option<String>,
    ) -> Result<Self> {
        let mut yaml = Value::Null;
        if let Some(name) = theme.or_else(|| attr(doc, "pdf-theme")) {
            let folder = dir
                .or_else(|| attr(doc, "pdf-themesdir"))
                .unwrap_or_default();
            let folder = base.join(expand(doc, &folder));
            let name = expand(doc, &name);
            let path = folder.join(&name);
            let path = if path.extension().is_none() {
                folder.join(format!("{name}-theme.yml"))
            } else {
                path
            };
            if let Ok(path) = local(root, &path) {
                yaml = serde_yaml_ng::from_str(&fs::read_to_string(path)?)?;
            } else {
                eprintln!("Theme {name} unavailable. Using Typst defaults.");
            }
        }
        Ok(Self {
            doc,
            root,
            base,
            theme: yaml,
        })
    }

    pub fn custom_cover(&self) -> bool {
        self.theme["title_page"]["background-image"].is_string() && self.doc.doctitle().is_some()
    }

    // The parser's HTML inline image only retains the HTML sizes. Recover an
    // explicit PDF width from the original macro when there is one.
    pub fn figures(
        &self,
        src: &mut String,
        assets: &mut Assets,
        images: Vec<(String, Vec<u8>)>,
        sources: &[String],
    ) -> Result<()> {
        let pattern = Regex::new(r"(?m)^[ \t]*image::?([^\[\r\n]+)\[([^\]\n]*?)\]")?;
        let mut widths = HashMap::new();
        for source in sources {
            for cap in pattern.captures_iter(source) {
                if let Some(width) = option(&cap[2], "pdfwidth").and_then(length) {
                    let target = expand(self.doc, &cap[1]);
                    widths.insert(target, (width, option(&cap[2], "align") == Some("center")));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for (original, bytes) in images {
            if !seen.insert(original.clone()) {
                continue;
            }
            let target = original.trim_start_matches('/');
            let name = format!("/figure-{}.{}", assets.len(), extension(target));
            let path = quote(&name);
            *src = src.replace(&quote(&original), &path);
            if let Some((width, center)) = widths.get(target) {
                let sized = format!("image({path}, width: {width})");
                let inline = if *center {
                    format!("#align(center, {sized})")
                } else {
                    format!("#{sized}")
                };
                *src = src
                    .replace(&format!("#box(image({path}, height: 1em))"), &inline)
                    .replace(&format!("fitted(image({path}))"), &sized);
            }
            assets.insert(name, bytes);
        }
        Ok(())
    }

    fn image(&self, raw: &str, assets: &mut Assets) -> Option<String> {
        let target = expand(self.doc, raw);
        let target = target
            .strip_prefix("image:")
            .unwrap_or(&target)
            .split('[')
            .next()?;
        let Ok(file) = local(self.root, &self.base.join(target)) else {
            eprintln!("Unavailable theme image: {target}");
            return None;
        };
        let name = format!("/decoration-{}.{}", assets.len(), extension(target));
        assets.insert(name.clone(), fs::read(file).ok()?);
        Some(quote(&name))
    }

    fn cover(&self, out: &mut String, assets: &mut Assets) {
        let page = &self.theme["title_page"];
        let front = page["background-image"]
            .as_str()
            .and_then(|s| self.image(s, assets));
        let bg = front
            .as_ref()
            .map(|name| background(name))
            .unwrap_or_default();
        let title = quote(self.doc.header().main_title().unwrap_or_default());
        let sub = quote(self.doc.subtitle().unwrap_or_default());
        let rev = quote(&attr(self.doc, "revnumber").unwrap_or_default());
        let color = if front.is_some() { "white" } else { "black" };
        let size = page["title"]["font-size"].as_u64().unwrap_or(24);
        let y = page["title"]["top"]
            .as_str()
            .and_then(length)
            .unwrap_or_else(|| "65%".into());
        let _ = writeln!(out, "#page({bg})[");
        if let Some(m) = attr(self.doc, "title-logo-image")
            && let Some(pic) = self.image(&m, assets)
        {
            let w = option(&m, "pdfwidth")
                .and_then(length)
                .unwrap_or("20%".into());
            let top = option(&m, "top").and_then(length).unwrap_or("50%".into());
            let _ = writeln!(out, "#place(top+left,dy:{top},image({pic},width:{w}))");
        }
        let _ = writeln!(
            out,
            r#"#place(top+right,dy:{y})[
#set text(fill:{color})
#align(right)[#text(size:{size}pt,{title})\ #text(size:14pt,{sub})\ #text(size:10pt,{rev})]
]
]"#
        );
    }

    fn running(&self, part: &str, assets: &mut Assets) -> String {
        let style = &self.theme[part];
        if style.is_null() {
            return "none".into();
        }
        let mut sides = Vec::new();
        let size = style["font-size"].as_u64().unwrap_or(10);
        for side in ["recto", "verso"] {
            let mut cells = Vec::new();
            for pos in ["left", "center", "right"] {
                let value = style[side][pos]["content"].as_str().unwrap_or_default();
                let text = match value {
                    "{chapter-title}" => "chapter".into(),
                    "{page-number}" => "counter(page).display(\"1\")".into(),
                    m if m.starts_with("image:") => {
                        let width = option(m, "pdfwidth")
                            .and_then(length)
                            .unwrap_or("30mm".into());
                        self.image(m, assets)
                            .map(|p| format!("image({p},width:{width})"))
                            .unwrap_or("none".into())
                    }
                    v => quote(&expand(self.doc, v)),
                };
                cells.push(format!("align({pos}+bottom,{text})"));
            }
            let columns = if part == "header" {
                "(1fr,auto,1fr)"
            } else {
                "(40%,20%,40%)"
            };
            sides.push(format!("grid(columns:{columns},{})", cells.join(",")));
        }
        let rule = "line(length:100%,stroke:0.5pt+luma(205))";
        let grid = format!(
            "if calc.odd(counter(page).get().first()) {{ {} }} else {{ {} }}",
            sides[0], sides[1]
        );
        let stack = if part == "header" {
            format!("{grid},{rule}")
        } else {
            format!("{rule},{grid}")
        };
        format!(
            "context {{ set text(size:{size}pt); set par(justify:false); stack(spacing:4pt,{stack}) }}"
        )
    }

    pub fn apply(&self, mut out: String, body: &str, assets: &mut Assets) -> Result<String> {
        let page = &self.theme["page"];
        let paper = match page["size"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "letter" => "us-letter",
            "a3" => "a3",
            "a5" => "a5",
            _ => "a4",
        };
        let margins = page["margin"]
            .as_sequence()
            .and_then(|v| {
                let v: Vec<_> = v.iter().filter_map(|m| length(m.as_str()?)).collect();
                match v.as_slice() {
                    [t, r, b, l] => Some(format!("(top:{t},right:{r},bottom:{b},left:{l})")),
                    _ => None,
                }
            })
            .unwrap_or("2.2cm".into());
        let _ = writeln!(
            out,
            "#set page(paper:\"{paper}\",margin:{margins},numbering:none)"
        );
        let base = &self.theme["base"];
        if let Some(font) = base["font-family"].as_str() {
            let _ = writeln!(
                out,
                "#set text(font:({},\"Libertinus Serif\"))",
                quote(font)
            );
        }
        if let Some(size) = base["font-size"].as_u64() {
            let _ = writeln!(out, "#set text(size:{size}pt)");
        }
        if !self.theme.is_null() {
            out.push_str(
                r#"#show heading.where(level:1): set text(size:22pt,weight:"regular")
#show heading.where(level:2): set text(size:18pt,weight:"regular")
#show heading.where(level:3): set text(size:14pt,weight:"regular")
"#,
            );
        }
        let odd = attr(self.doc, "media").as_deref() == Some("prepress");
        let chapter_break = if odd {
            "#pagebreak(weak:true,to:\"odd\")"
        } else {
            "#pagebreak(weak:true)"
        };
        if self.custom_cover() {
            self.cover(&mut out, assets);
            writeln!(out, "{chapter_break}")?;
        }
        let book = attr(self.doc, "doctype").as_deref() == Some("book");
        let header = self.running("header", assets);
        let footer = self.running("footer", assets);
        let mut first = true;
        if !book {
            out.push_str("#set page(numbering:\"1\")\n");
        }
        for line in body.lines() {
            if book && let Some(title) = line.strip_prefix("#let adocchapter = ") {
                writeln!(out, "{chapter_break}\n#let chapter={title}")?;
                if footer == "none" {
                    writeln!(out, "#set page(header:{header},numbering:\"1\")")?;
                } else {
                    writeln!(out, "#set page(header:{header},footer:{footer})")?;
                }
                if first {
                    out.push_str("#counter(page).update(1)\n");
                    first = false;
                }
                continue;
            }
            writeln!(out, "{line}")?;
        }
        if let Some(image) = self.theme["cover"]["back"]["image"]
            .as_str()
            .and_then(|v| self.image(v, assets))
        {
            if odd {
                out.push_str("#pagebreak(weak:true,to:\"even\")\n");
            }
            writeln!(
                out,
                "#page(header:none,footer:none,numbering:none,{})[]",
                background(&image)
            )?;
        }
        Ok(out)
    }
}

fn background(path: &str) -> String {
    format!("background:image({path},width:100%,height:100%,fit:\"contain\")")
}
fn extension(target: &str) -> &str {
    Path::new(target)
        .extension()
        .and_then(|v| v.to_str())
        .filter(|v| v.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("bin")
}
fn option<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.split(['[', ',', ']']).find_map(|part| {
        let (k, v) = part.split_once('=')?;
        (k.trim() == key).then_some(v.trim().trim_matches('"'))
    })
}
// Never splice arbitrary theme values into Typst code.
fn length(value: &str) -> Option<String> {
    for unit in ["mm", "cm", "pt", "in", "%"] {
        if let Some(n) = value.strip_suffix(unit) {
            let n: f64 = n.trim().parse().ok()?;
            if !n.is_finite() || n < 0. {
                return None;
            }
            return Some(format!("{n}{unit}"));
        }
    }
    None
}
