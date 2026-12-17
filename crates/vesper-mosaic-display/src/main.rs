//! `vesper-mosaic-display`: see the crate docs.

// On Windows a Windows (GUI) program: the logon task that runs the box opens no console window
// over its screens (`vesper_mosaic_display::win::attach_console` for `join` run from a
// console).
#![cfg_attr(windows, windows_subsystem = "windows")]

use clap::Parser;
use std::process::ExitCode;
use std::time::Duration;
use vesper_mosaic_display::cli::{Cli, Command};
use vesper_mosaic_display::node;

fn main() -> ExitCode {
    // The box hosts a Node for days: glibc's allocator kept from holding on to freed memory,
    // before any thread starts (IDN's docs/HOSTING.md, "Memory over days").
    idn_common::memory::tune();
    vesper_mosaic_display::win::attach_console();
    let cli = Cli::parse();
    let filter = || {
        tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
    };
    let run = matches!(cli.command, None | Some(Command::Run));
    // `--log-file` is the service's (join, leave and forget say what they did on stderr).
    let log_file = match cli.log_file.as_deref().filter(|_| run) {
        Some(path) => match vesper_mosaic_display::open_log_file(path) {
            Ok(f) => Some(f),
            Err(e) => {
                eprintln!("vesper-mosaic-display: {e:#}");
                None
            }
        },
        None => None,
    };
    match log_file {
        Some(file) => {
            tracing_subscriber::fmt()
                .with_env_filter(filter())
                .with_writer(std::sync::Mutex::new(file))
                .with_ansi(false)
                .init();
            // A panic goes to the log too: nobody sees stderr of a logon task.
            let default = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                tracing::error!("panic: {info}");
                default(info);
            }));
        }
        None => tracing_subscriber::fmt()
            .with_env_filter(filter())
            .with_writer(std::io::stderr)
            // journald (the service) gets plain text.
            .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
            .init(),
    }
    // join / leave / forget run as root: as the state folder's owner (the service's user)
    // from here on, so nothing they write is root's (vesper_mosaic_display::privileges).
    if matches!(
        cli.command,
        Some(Command::Join { .. } | Command::Leave | Command::Forget { .. })
    ) && let Err(f) = vesper_mosaic_display::privileges::become_state_owner(&cli.state_dir())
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
        Some(Command::Forget { site }) => Some(node::forget(site, &cli.state_dir(), cli.idn_node)),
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
            // In the log (a logon task's only output) and on stderr.
            tracing::error!("the box stopped: {e:#}");
            eprintln!("vesper-mosaic-display: {e:#}");
            ExitCode::from(node::exit::FAILED)
        }
    }
}
