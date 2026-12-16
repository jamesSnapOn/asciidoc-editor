//! Publishing templates. Only named, validated layout choices can produce a new theme.
use crate::{Config, files, hash, legacy_json, publishing, relative};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, io::Write, path::PathBuf, sync::LazyLock};

static OPTIONS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../options.json")).unwrap());
#[derive(Default)]
pub struct Catalog {
    pub items: Vec<Value>,
    pub fixed: Value,
}

fn line(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
}
fn copy(cfg: &Config, items: &[Value], request: &Value) -> Result<(PathBuf, String, Value)> {
    let directory = cfg
        .writer_templates
        .as_ref()
        .context("Template copies are disabled")?;
    let label = request["label"]
        .as_str()
        .context("Name the template")?
        .trim();
    ensure!(
        line(&request["label"]) && label.chars().count() <= 100,
        "Enter a template name of up to 100 characters."
    );
    let base = request["base"].as_str().context("Choose a template")?;
    let parent = items
        .iter()
        .find(|t| t["id"] == base && t["writer"]["base"] == base)
        .context("Choose an available publishing template.")?;
    let values = request["values"]
        .as_object()
        .filter(|v| !v.is_empty())
        .context("Choose at least one change to the original template.")?;
    ensure!(
        request.as_object().is_some_and(|r| r.len() == 3),
        "Unexpected template fields"
    );
    ensure!(
        !values.contains_key("table-head-font-color")
            || values.get("table-head-font-color") != values.get("table-head-background-color"),
        "Choose different colors for header row text and background so the headings are visible."
    );
    let mut theme = parent["theme"].as_str().context("Missing theme")?;
    let mut dir = parent["themesdir"].as_str();
    if dir.is_none() && theme.ends_with(".yml") {
        let (d, t) = theme.rsplit_once('/').unwrap_or((".", theme));
        dir = Some(d);
        theme = t;
    }
    theme = theme.strip_prefix("./").unwrap_or(theme);
    let mut content = format!(
        "# Editor template {}\nextends: {}\n",
        legacy_json(&json!({"label":label,"base":base,"values":values})),
        legacy_json(&json!(theme))
    );
    let mut keys = values.keys().collect::<Vec<_>>();
    keys.sort();
    for key in keys {
        let value = values[key].as_str().context("Invalid template value")?;
        ensure!(
            OPTIONS
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["key"] == key.as_str()
                    && o["choices"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|c| c["value"] == value)),
            "Choose a supported template setting."
        );
        let yaml = if key.ends_with("-content") && value == "none" {
            String::from("\"\"")
        } else if !key.ends_with("-color")
            && (value == "0.5" || value.bytes().all(|b| b.is_ascii_digit()))
        {
            value.into()
        } else {
            legacy_json(&json!(value))
        };
        content.push_str(&format!("{key}: {yaml}\n"));
    }
    let lower = label.to_lowercase();
    let slug = lower
        .split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug = if slug.is_empty() {
        "layout"
    } else {
        &slug[..slug.len().min(48)]
    };
    let id = &hash(lower)[..12];
    let path = directory.join(format!("writer-{slug}-{id}.yml"));
    let root = dunce::canonicalize(cfg.work().join(dir.unwrap_or(".")))?;
    let mut item = json!({"id":format!("writer:{id}"),"label":label,"theme":relative(&path,&root)?,
        "writer":{"base":base,"values":values,"options":&*OPTIONS}});
    if let Some(dir) = dir {
        item["themesdir"] = json!(dir)
    }
    if let Some(doctype) = parent.get("doctype") {
        item["doctype"] = doctype.clone()
    }
    Ok((path, content, item))
}

impl Catalog {
    pub fn load(cfg: &Config) -> Result<Self> {
        if cfg.no_pdf {
            return Ok(Self::default());
        }
        let mut items: Vec<Value> = if let Some(path) = &cfg.templates {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            vec![]
        };
        for dir in &cfg.template_directory {
            let relative = relative(dir, cfg.work())?;
            let mut paths = fs::read_dir(dir)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect::<Vec<_>>();
            paths.sort();
            for path in paths {
                if !path.is_file()
                    || files::linked(&path)
                    || path.extension().is_none_or(|e| e != "yml")
                {
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy();
                let stem = path.file_stem().unwrap().to_string_lossy();
                let label = stem
                    .split(['-', '_', ' '])
                    .filter(|w| !w.is_empty() && !w.eq_ignore_ascii_case("theme"))
                    .map(|w| {
                        let mut chars = w.chars();
                        chars.next().unwrap().to_uppercase().collect::<String>()
                            + &chars.as_str().to_lowercase()
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                items.push(json!({"id":format!("pdf:{relative}/{name}"),"label":if label.is_empty(){&*stem}else{&label},"theme":name,"themesdir":relative}));
            }
        }
        let mut ids = std::collections::HashSet::new();
        for t in &items {
            ensure!(
                line(&t["id"])
                    && line(&t["label"])
                    && t.as_object().unwrap().iter().all(|(k, v)| matches!(
                        k.as_str(),
                        "id" | "label" | "theme" | "themesdir" | "doctype"
                    ) && line(v)),
                "Invalid template configuration"
            );
            ensure!(
                t.get("doctype")
                    .is_none_or(|v| matches!(v.as_str(), Some("article" | "book" | "manpage"))),
                "Invalid template doctype"
            );
            ensure!(
                ids.insert(t["id"].as_str().unwrap()),
                "Duplicate template id"
            );
        }
        if !items.is_empty() {
            ensure!(
                cfg.theme.is_none() && cfg.themes_dir.is_none(),
                "Fixed themes cannot be combined with a catalog"
            );
            for attr in &cfg.attribute {
                let (name, value) = attr.split_once('=').unwrap_or((attr, ""));
                ensure!(
                    value.ends_with('@')
                        || !matches!(
                            name.trim_matches('!').to_lowercase().as_str(),
                            "doctype" | "pdf-theme" | "pdf-themesdir"
                        ),
                    "Fixed template attribute conflicts with catalog"
                );
            }
        }
        let mut fixed = Value::Null;
        if let Some(name) = &cfg.theme {
            let mut theme = json!({"theme":name,"themesdir":cfg.themes_dir});
            publishing::metadata(cfg, std::slice::from_mut(&mut theme));
            fixed = theme;
        }
        publishing::metadata(cfg, &mut items);
        if let Some(dir) = &cfg.writer_templates {
            for t in &mut items {
                if t["theme"].is_string() && t["diagnostic"].is_null() {
                    t["writer"] = json!({"base":t["id"],"options":&*OPTIONS,"values":{}});
                }
            }
            if dir.exists() {
                let mut copies = vec![];
                for f in fs::read_dir(dir)?.flatten() {
                    let path = f.path();
                    if !f.file_type()?.is_file()
                        || files::linked(&path)
                        || f.metadata()?.len() > 32768
                        || !f.file_name().to_string_lossy().starts_with("writer-")
                    {
                        continue;
                    }
                    if let Ok(data) = fs::read_to_string(&path)
                        && let Some(meta) = data
                            .lines()
                            .next()
                            .and_then(|line| line.strip_prefix("# Editor template "))
                        && let Ok(request) = serde_json::from_str(meta)
                        && let Ok((expected, content, item)) = copy(cfg, &items, &request)
                        && path == expected
                        && data == content
                    {
                        copies.push(item);
                    }
                }
                copies.sort_by_key(|t| t["id"].to_string());
                publishing::metadata(cfg, &mut copies);
                items.extend(copies);
            }
        }
        Ok(Self { items, fixed })
    }

    pub fn save(&mut self, cfg: &Config, request: &Value) -> Result<Value> {
        let (path, content, mut item) = copy(cfg, &self.items, request)?;
        let dir = path.parent().unwrap();
        ensure!(!files::linked(dir), "Choose a local template directory");
        ensure!(
            !self
                .items
                .iter()
                .any(|i| i["label"].as_str().unwrap().to_lowercase()
                    == item["label"].as_str().unwrap().to_lowercase()),
            "That name is already in use. Choose another template name."
        );
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(content.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path)?;
        publishing::metadata(cfg, std::slice::from_mut(&mut item));
        self.items.push(item.clone());
        Ok(item)
    }
}
