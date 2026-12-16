use asciidoc_project::{Config, Service};
use clap::Parser;

fn main() -> anyhow::Result<()> {
    let config = Config::parse();
    let service = Service::start(config, |_| {})?;
    println!("Project editor at {}", service.url());
    loop {
        std::thread::park();
    }
}
