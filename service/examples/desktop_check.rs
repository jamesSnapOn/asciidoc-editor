//! Run Tauri's actual project configuration without a graphical window for CI.
//!
//! Arguments: `[root file] [--reader] [--settings PATH]`. The flags follow the
//! project folder and manual and may come in any order.
use anyhow::Context;
use asciidoc_project::{Config, Service};
use std::{env, io, path::PathBuf};

fn main() -> anyhow::Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    let mut positional: Vec<PathBuf> = Vec::new();
    while let Some(arg) = args.next_if(|a| !a.to_string_lossy().starts_with("--")) {
        positional.push(arg.into());
    }
    let (mut reader, mut settings) = (false, None);
    while let Some(flag) = args.next() {
        if flag == "--reader" {
            reader = true;
        } else if flag == "--settings" {
            settings = Some(PathBuf::from(
                args.next().context("--settings needs a path")?,
            ));
        } else {
            anyhow::bail!("Unexpected argument {}", flag.to_string_lossy());
        }
    }
    let selection = match positional.as_slice() {
        [] => None,
        [root, file] => Some((root.clone(), file.clone())),
        _ => anyhow::bail!("Expected a project folder and a manual"),
    };
    let mut cfg = Config::desktop(&env::current_dir()?, selection)?;
    cfg.no_pdf = reader;
    cfg.read_only |= reader;
    cfg.settings = settings;
    let service = Service::start(cfg, |sv| {
        println!("language {}", if sv { "sv" } else { "en" })
    })?;
    println!("{}", service.url());
    io::stdin().read_line(&mut String::new())?;
    Ok(())
}
