use asciidoc_project::{Config, Service, StartScreen};
use clap::Parser;

fn main() -> anyhow::Result<()> {
    let config = Config::parse();
    if config.start_screen() {
        let screen = StartScreen::start(config)?;
        println!("Project editor at {}", screen.url());
        screen.run();
        return Ok(());
    }
    let service = Service::start(config, |_| {})?;
    println!("Project editor at {}", service.url());
    loop {
        std::thread::park();
    }
}
