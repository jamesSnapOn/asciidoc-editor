//! Asciidoctor is the publishing authority. Drafts and generated assets live
//! in a fresh temporary directory for each conversion.
use crate::{Config, diagram_model::Diagram};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Read, Seek, Write},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const LIMIT: u64 = 128 * 1024 * 1024;
type Output = (Vec<u8>, String);

fn command(cfg: &Config, program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    if let Some(gems) = &cfg.gems {
        for key in ["RUBYOPT", "RUBYLIB", "RUBYGEMS_GEMDEPS", "BUNDLE_GEMFILE"] {
            cmd.env_remove(key);
        }
        cmd.env("GEM_HOME", gems).env("GEM_PATH", gems);
        if let Some(bin) = cfg.ruby.as_deref().and_then(Path::parent) {
            let paths = env::var_os("PATH").unwrap_or_default();
            if let Ok(path) =
                env::join_paths(std::iter::once(bin.to_owned()).chain(env::split_paths(&paths)))
            {
                cmd.env("PATH", path);
            }
        }
    }
    cmd
}
fn converter(cfg: &Config) -> Command {
    let exe = cfg.asciidoctor_pdf.as_deref().unwrap();
    if let Some(ruby) = &cfg.ruby {
        let mut cmd = command(cfg, ruby);
        cmd.arg("-EUTF-8").arg(exe);
        cmd
    } else {
        command(cfg, exe)
    }
}

// File-backed streams avoid pipe deadlocks, including when a converter fails
// before consuming a large embedded image. Timeout applies to the whole job.
fn run(cmd: &mut Command, source: &[u8], seconds: u64) -> Result<Output> {
    let mut input = tempfile::tempfile()?;
    input.write_all(source)?;
    input.rewind()?;
    let mut out = tempfile::tempfile()?;
    let mut err = tempfile::tempfile()?;
    let mut child = cmd
        .stdin(input)
        .stdout(out.try_clone()?)
        .stderr(err.try_clone()?)
        .spawn()
        .context("Could not start the publishing converter")?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("The publishing converter timed out.")
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    err.rewind()?;
    let mut bytes = Vec::new();
    err.take(16384).read_to_end(&mut bytes)?;
    let diagnostic = String::from_utf8_lossy(&bytes).trim().to_string();
    ensure!(
        status.success(),
        "{}",
        if diagnostic.is_empty() {
            format!("Publishing failed ({status}).")
        } else {
            diagnostic
        }
    );
    out.rewind()?;
    Ok((read(out)?, diagnostic))
}
fn read(file: fs::File) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut result)?;
    ensure!(
        result.len() as u64 <= LIMIT,
        "The rendered file exceeds the preview size limit."
    );
    Ok(result)
}

pub fn metadata(cfg: &Config, items: &mut [Value]) {
    let mut themed: Vec<_> = items
        .iter_mut()
        .filter(|t| t["theme"].is_string())
        .collect();
    // Reading the themes needs Ruby and the publisher's libraries.
    if themed.is_empty() || cfg.pdf_missing.is_some() {
        return;
    }
    let mut cmd = command(cfg, cfg.ruby.as_deref().unwrap_or(Path::new("ruby")));
    cmd.current_dir(cfg.work()).args([
        "-EUTF-8",
        "-e",
        include_str!("../../tools/pdf-theme-catalog.rb"),
    ]);
    let result = run(&mut cmd, &serde_json::to_vec(&themed).unwrap(), 60)
        .and_then(|(out, _)| Ok(serde_json::from_slice::<Vec<Value>>(&out)?));
    match result {
        Ok(values) if values.len() == themed.len() => {
            for (item, info) in themed.iter_mut().zip(values) {
                for key in ["styles", "running_fields", "diagnostic"] {
                    if let Some(value) = info.get(key) {
                        item[key] = value.clone()
                    }
                }
            }
        }
        _ => eprintln!("Could not read the PDF theme catalog. Check the Ruby installation."),
    }
}

pub fn variants(source: &str, values: &Value) -> Result<Vec<String>> {
    let conditions = Regex::new(r"(?m)^\s*(ifdef|ifndef|ifeval)::([^\[\r\n]*)\[([^\r\n]*)\]")?;
    let attrs = Regex::new(r"\{([\w-]+)\}")?;
    let names = Regex::new(r"^\w[\w-]*$")?;
    let mut allowed = std::collections::HashSet::new();
    for cap in conditions.captures_iter(source) {
        if &cap[1] == "ifeval" {
            allowed.extend(attrs.captures_iter(&cap[3]).map(|c| c[1].to_lowercase()));
        } else {
            allowed.extend(cap[2].split([',', '+']).map(|n| n.trim().to_lowercase()));
        }
    }
    let mut args = vec![];
    for pair in values
        .as_array()
        .context("Send preview settings as pairs.")?
    {
        ensure!(
            pair.as_array().is_some_and(|p| p.len() == 2),
            "Invalid preview setting"
        );
        let name = pair[0].as_str().context("Invalid attribute name")?;
        ensure!(
            names.is_match(name) && allowed.remove(name),
            "Choose a unique attribute used by a content condition."
        );
        args.push(if pair[1].is_null() {
            format!("{name}!")
        } else {
            let value = pair[1].as_str().context("Invalid value")?;
            ensure!(
                !value.ends_with('@') && !value.chars().any(char::is_control),
                "Use a single-line preview value that does not end with @."
            );
            format!("{name}={value}")
        });
    }
    Ok(args)
}

pub struct Proof<'a> {
    pub cfg: &'a Config,
    pub source: &'a str,
    pub file: &'a str,
    pub draft: Option<&'a str>,
}
impl Proof<'_> {
    /// The optional renderer receives the current buffer, never a path to a saved draft.
    /// Keep its dependencies and failure modes outside the shipping editor.
    pub fn typst(&self, variants: &[String]) -> Result<Output> {
        let cfg = self.cfg;
        let adapter = cfg
            .typst_adapter
            .as_ref()
            .context("Typst adapter unavailable")?;
        let input = json!({
            "root": cfg.project_root,
            "file": self.file,
            "draft": self.draft,
            "source": self.source,
            "attributes": cfg.attribute.iter().chain(variants).collect::<Vec<_>>(),
            "theme": cfg.theme,
            "themes_dir": cfg.themes_dir,
        });
        let mut cmd = Command::new(adapter);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.current_dir(cfg.work());
        let (pdf, mut log) = run(&mut cmd, &serde_json::to_vec(&input)?, 240)?;
        ensure!(pdf.starts_with(b"%PDF-"), "Typst did not produce a PDF");
        if !cfg.require.is_empty() {
            log.push_str("\nTypst skips Asciidoctor extensions.");
        }
        Ok((pdf, log))
    }

    pub fn render(&self, variants: &[String]) -> Result<Output> {
        let cfg = self.cfg;
        let temp = tempfile::tempdir()?;
        let path = cfg.project_root.join(self.file);
        let dir = path.parent().unwrap();
        let output = temp
            .path()
            .join(path.file_name().unwrap())
            .with_extension("pdf");
        let mut cmd = converter(cfg);
        cmd.current_dir(cfg.work())
            .args(["--safe-mode", &cfg.safe_mode, "--base-dir"])
            .arg(dir)
            .args(["--failure-level", "ERROR", "--verbose"]);
        for lib in &cfg.require {
            cmd.arg("--require").arg(lib);
        }
        let mut attr = |name: &str, value: &str| {
            cmd.arg("--attribute").arg(format!("{name}={value}"));
        };
        if self.draft.is_none() && env::var_os("SOURCE_DATE_EPOCH").is_none_or(|v| v.is_empty()) {
            let time: chrono::DateTime<chrono::Local> = path.metadata()?.modified()?.into();
            attr("docdate", &time.format("%Y-%m-%d@").to_string());
            attr(
                "doctime",
                &time
                    .format(if time.offset().local_minus_utc() == 0 {
                        "%H:%M:%S UTC@"
                    } else {
                        "%H:%M:%S %z@"
                    })
                    .to_string(),
            );
        }
        for arg in cfg.attribute.iter().chain(variants) {
            cmd.arg("--attribute").arg(arg);
        }
        for (key, value) in [
            ("pdf-theme", &cfg.theme),
            ("pdf-themesdir", &cfg.themes_dir),
            ("pdf-fontsdir", &cfg.fonts_dir),
        ] {
            if let Some(v) = value {
                cmd.arg("--attribute").arg(format!("{key}={v}"));
            }
        }
        let identity = self.draft.map_or(path.clone(), |d| dir.join(d));
        let name = identity.file_stem().unwrap().to_string_lossy();
        let suffix = identity.extension().unwrap().to_string_lossy();
        for arg in [
            format!("docfile={}", identity.display()),
            format!("docdir={}", dir.display()),
            format!("docname={name}"),
            format!("docfilesuffix=.{suffix}"),
        ] {
            cmd.arg("--attribute").arg(arg);
        }
        if cfg.diagram() || cfg.math() {
            cmd.arg("--attribute")
                .arg(format!("imagesoutdir={}", temp.path().display()));
        }
        if cfg.diagram() {
            cmd.arg("--attribute")
                .arg(format!("diagram-cachedir={}", temp.path().display()));
        }
        cmd.arg("--out-file").arg(&output).arg("-");
        let (_, log) = run(&mut cmd, self.source.as_bytes(), 240)?;
        let bytes = read(fs::File::open(output)?)?;
        ensure!(
            bytes.starts_with(b"%PDF-"),
            "Asciidoctor PDF did not produce a valid PDF."
        );
        Ok((
            bytes,
            log.lines()
                .filter(|s| {
                    !s.starts_with("asciidoctor: INFO: ")
                        || s.starts_with("asciidoctor: INFO: possible invalid reference: ")
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ))
    }

    pub fn legacy(&self, sections: bool) -> Result<Value> {
        if self.cfg.require.iter().any(|lib| {
            !matches!(
                lib.as_str(),
                "rouge" | "text/hyphen" | "asciidoctor-mathematical"
            )
        }) {
            return Ok(json!({"status":"blocked"}));
        }
        let input =
            json!({"source":self.source,"attributes":self.cfg.attribute,"sections":sections});
        let data = helper(
            self.cfg,
            include_str!("../../tools/legacy-title-conversion.rb"),
            input,
        )?;
        let proof: Value = serde_json::from_slice(&data)?;
        if proof["status"] != "ready" {
            return Ok(proof);
        }
        let mut lines = self
            .source
            .split('\n')
            .map(String::from)
            .collect::<Vec<_>>();
        let edits = if sections {
            proof["edits"]
                .as_array()
                .context("Missing edits")?
                .as_slice()
        } else {
            std::slice::from_ref(&proof)
        };
        let mut next = lines.len();
        for edit in edits.iter().rev() {
            let n = edit["line"].as_u64().context("Missing heading")? as usize;
            let level = edit["level"].as_u64().unwrap_or(0) as usize;
            ensure!(
                n > 0
                    && n < next
                    && level <= 4
                    && edit["title"] == lines[n - 1].trim_end_matches('\r')
                    && edit["underline"] == lines[n].trim_end_matches('\r'),
                "Invalid heading edit"
            );
            lines[n - 1] = format!("{} {}", "=".repeat(level + 1), lines[n - 1]);
            lines.remove(n);
            next = n - 1;
        }
        let source = lines.join("\n");
        let attrs = ["reproducible".into()];
        let converted = Proof {
            source: &source,
            ..*self
        };
        if self.render(&attrs)? != converted.render(&attrs)? {
            return Ok(json!({"status":"blocked","destinations":proof["destinations"]}));
        }
        Ok(proof)
    }
}
fn helper(cfg: &Config, script: &str, input: Value) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("helper.rb");
    fs::write(&path, script)?;
    let mut cmd = converter(cfg);
    cmd.current_dir(dir.path())
        .arg("--require")
        .arg(path)
        .args(["--out-file", "-", "-"]);
    Ok(run(&mut cmd, &serde_json::to_vec(&input)?, 60)?.0)
}
impl Config {
    pub fn diagram(&self) -> bool {
        self.require.iter().any(|s| s == "asciidoctor-diagram")
    }
    pub fn graphviz(&self) -> bool {
        self.diagram()
            && crate::config::find(Path::new(if cfg!(windows) { "dot.exe" } else { "dot" }))
                .is_some()
    }
    pub fn math(&self) -> bool {
        self.require.iter().any(|s| s == "asciidoctor-mathematical")
    }
    pub fn equation(&self, input: Value) -> Result<Value> {
        let bytes = helper(self, include_str!("../../tools/render-equation.rb"), input)?;
        ensure!(
            bytes.starts_with(b"<svg ") && bytes.trim_ascii_end().ends_with(b"</svg>"),
            "The converter returned an invalid equation"
        );
        Ok(json!({"image":format!("data:image/svg+xml;base64,{}",STANDARD.encode(bytes))}))
    }
    pub fn draw(&self, kind: &str, source: &str) -> Result<Value> {
        let dir = tempfile::tempdir()?;
        let mut cmd = converter(self);
        cmd.current_dir(dir.path())
            .env("PLANTUML_SECURITY_PROFILE", "SANDBOX")
            .args(["--backend", "html5", "--base-dir"])
            .arg(dir.path())
            .args([
                "--safe-mode",
                "unsafe",
                "--failure-level",
                "ERROR",
                "--require",
                "asciidoctor-diagram",
            ]);
        for key in ["imagesoutdir", "diagram-cachedir"] {
            cmd.arg("--attribute")
                .arg(format!("{key}={}", dir.path().display()));
        }
        cmd.arg("--out-file")
            .arg(dir.path().join("preview.html"))
            .arg("-");
        run(
            &mut cmd,
            format!("[{kind},preview,svg]\n----\n{source}\n----\n").as_bytes(),
            60,
        )?;
        let bytes = read(fs::File::open(dir.path().join("preview.svg"))?)?;
        ensure!(
            bytes.windows(5).any(|s| s == b"<svg "),
            "The renderer returned an invalid diagram"
        );
        Ok(json!({"image":format!("data:image/svg+xml;base64,{}",STANDARD.encode(bytes))}))
    }
}
// Graphviz allows a cluster to list its members after nested clusters.
// The visual editor serializes direct members first. Move only complete
// member lines in the validation copy, preserving indentation and scope.
fn members_first(source: &str) -> String {
    let mut groups = Vec::new();
    let mut lines = Vec::new();
    let mut members = std::collections::BTreeMap::<usize, Vec<&str>>::new();
    for line in source.split('\n') {
        let statement = line.trim_start_matches(' ');
        if statement.starts_with("subgraph cluster_") {
            groups.push(lines.len());
        } else if statement == "}" {
            groups.pop();
        } else if let Some(position) = groups.last_mut() {
            if statement.starts_with("label=") && *position + 1 == lines.len() {
                *position += 1;
            } else if let Some(id) = statement
                .strip_prefix('n')
                .and_then(|s| s.strip_suffix(';'))
                && !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_digit())
            {
                members.entry(*position).or_default().push(line);
                continue;
            }
        }
        lines.push(line);
    }
    let mut ordered = Vec::new();
    for (index, line) in lines.into_iter().enumerate() {
        ordered.push(line);
        if let Some(nodes) = members.remove(&index) {
            ordered.extend(nodes);
        }
    }
    ordered.join("\n")
}

pub fn diagram_valid(kind: &str, s: &str) -> bool {
    match kind {
        "graphviz" => Diagram::parse_graph(&members_first(s), String::new()).is_some(),
        "plantuml" => Diagram::parse_sequence(s, String::new()).is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publisher_timeout_reaps_the_child() {
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.args(["--exact", "publishing::tests::pending_job", "--ignored"]);
        assert!(
            run(&mut cmd, b"", 0)
                .unwrap_err()
                .to_string()
                .contains("timed out")
        );
    }

    #[test]
    #[ignore = "child process for publisher timeout test"]
    fn pending_job() {
        std::thread::sleep(Duration::from_secs(3));
    }

    #[test]
    fn variants_only_allow_referenced_attributes() {
        let source = "ifdef::beta[]\nendif::[]\nifeval::[\"{lang}\" == \"en\"]\nendif::[]";
        assert_eq!(
            variants(source, &json!([["beta", null], ["lang", "sv"]])).unwrap(),
            ["beta!", "lang=sv"]
        );
        assert!(variants(source, &json!([["pdf-theme", "custom"]])).is_err());
    }
}
