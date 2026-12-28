//! Local project host shared by Tauri and the developer CLI.
mod config;
pub mod dialogs;
mod files;
mod http;
mod launcher;
mod publishing;
mod start_screen;
mod templates;
mod versions;
pub mod workspace;
pub use config::Config;
pub use http::Service;
pub use launcher::{Desktop, FolderPurpose, Launcher};
pub use start_screen::StartScreen;

#[path = "../../src/project_config.rs"]
pub mod project_config;
#[path = "../../src/user_settings.rs"]
pub mod user_settings;

#[allow(dead_code)]
#[path = "../../src/diagram_arrow.rs"]
mod diagram_arrow;
#[allow(dead_code)]
#[path = "../../src/diagram_model.rs"]
mod diagram_model;
#[allow(dead_code)]
#[path = "../../src/diagram_node.rs"]
mod diagram_node;

use anyhow::Result;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

// Keep the serialized identities used by existing local drafts and template copies.
fn legacy_json(value: &Value) -> String {
    match value {
        Value::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(legacy_json)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => {
            let mut fields: Vec<_> = map
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}: {}",
                        legacy_json(&Value::String(k.clone())),
                        legacy_json(v)
                    )
                })
                .collect();
            fields.sort();
            format!("{{{}}}", fields.join(", "))
        }
        _ => {
            let mut out = String::new();
            for c in value.to_string().chars() {
                if c < '\u{7f}' {
                    out.push(c)
                } else {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        out.push_str(&format!("\\u{unit:04x}"));
                    }
                }
            }
            out
        }
    }
}

fn relative(path: &Path, base: &Path) -> Result<String> {
    let path = pathdiff::diff_paths(path, base)
        .ok_or_else(|| anyhow::anyhow!("Paths have different roots"))?;
    if path.as_os_str().is_empty() {
        return Ok(".".into());
    }
    Ok(path.to_string_lossy().replace('\\', "/"))
}

fn token() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("system random source");
    hash(bytes)
}
