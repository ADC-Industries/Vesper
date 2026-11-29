//! `vesper-mosaic-display`: see the crate docs.

use clap::Parser;
use std::process::ExitCode;
use std::time::Duration;
use vesper_mosaic_display::cli::{Cli, Command};
use vesper_mosaic_display::node;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        // journald (the service) gets plain text.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    let cli = Cli::parse();
    // join / leave run as root: as the state folder's owner (the service's user) from here
    // on, so nothing they write is root's (vesper_mosaic_display::privileges).
    if matches!(cli.command, Some(Command::Join { .. } | Command::Leave))
        && let Err(f) = vesper_mosaic_display::privileges::become_state_owner(&cli.state_dir())
    {
        eprintln!("vesper-mosaic-display: {f}");
        return ExitCode::from(f.code);
    }
    let said = match &cli.command {
        None | Some(Command::Run) => None,
        Some(Command::Join { code, site, wait }) => Some(node::join(
            code,
            site.as_deref(),
            &cli.state_dir(),
            cli.idn_node,
            cli.loopback_port,
            Duration::from_secs(*wait),
        )),
        Some(Command::Leave) => Some(node::leave(&cli.state_dir(), cli.idn_node)),
    };
    if let Some(said) = said {
        return match said {
            Ok(said) => {
                println!("{said}");
                ExitCode::from(node::exit::OK)
            }
            Err(f) => {
                eprintln!("vesper-mosaic-display: {f}");
                ExitCode::from(f.code)
            }
        };
    }
    match vesper_mosaic_display::run(cli.run_options()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vesper-mosaic-display: {e:#}");
            ExitCode::from(node::exit::FAILED)
        }
    }
}
