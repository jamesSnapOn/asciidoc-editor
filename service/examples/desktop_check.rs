//! Run Tauri's actual project configuration without a graphical window for CI.
use asciidoc_project::{Config, Service};
use std::{env, io, path::PathBuf};

fn main() -> anyhow::Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(Into::into).collect();
    let (selection, reader) = match args.as_slice() {
        [] => (None, false),
        [root, file] => (Some((root.clone(), file.clone())), false),
        [root, file, flag] if flag == std::path::Path::new("--reader") => {
            (Some((root.clone(), file.clone())), true)
        }
        _ => anyhow::bail!("Expected a project folder and a manual"),
    };
    let mut cfg = Config::desktop(&env::current_dir()?, selection)?;
    cfg.no_pdf = reader;
    cfg.read_only = reader;
    let service = Service::start(cfg, |sv| {
        println!("language {}", if sv { "sv" } else { "en" })
    })?;
    println!("{}", service.url());
    io::stdin().read_line(&mut String::new())?;
    Ok(())
}
