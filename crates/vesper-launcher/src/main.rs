//! `vesper-launcher`: the Vesper Launcher service (see the library's docs and
//! `docs/LAUNCHER-PLAN.md`).

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use vesper_launcher::{Config, Launcher};

/// Vesper Launcher: installs, updates and monitors the Vesper products on this machine.
#[derive(Parser)]
#[command(version)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// The configuration file (JSON).
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Verify a package against the configured keys and print what it is, then exit.
    #[arg(long, value_name = "PACKAGE", requires = "signature")]
    verify: Option<PathBuf>,
    /// The package's signature (`.minisig`) for --verify.
    #[arg(long, value_name = "FILE")]
    signature: Option<PathBuf>,
    /// Also write the log to this file (appended; started again past 10 MB). Windows' scheduled
    /// task passes `%ProgramData%\Vesper Launcher\logs\launcher.log`: a task has no console.
    #[arg(long, value_name = "FILE")]
    log_file: Option<PathBuf>,
    /// The folder the Launcher's window is served from (`launcher.html` and its `assets/`;
    /// default: where the package installs it). For development: `apps/oriel/dist` after
    /// `npm run build` there. `VESPER_LAUNCHER_UI_DIR` does the same.
    #[arg(long, value_name = "DIR")]
    ui_dir: Option<PathBuf>,
}

/// The log file, opened for appending (its folder made; started again past 10 MB).
fn open_log(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 10 << 20) {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

#[derive(Subcommand)]
enum Command {
    /// Joins this machine to the site (a headless box): the running Launcher service pairs
    /// with the site's server, with its pairing code or an admin's approval in Vesper Site Manager.
    Join {
        /// The pairing code the site's server shows (Vesper Site Manager); without it, an admin
        /// approves this machine.
        code: Option<String>,
        /// The site's server's name or address (default: the only Vesper server found on the
        /// network).
        #[arg(long, value_name = "HOST")]
        server: Option<String>,
        /// The machine's role, set first: `presentation` or `display` (a Mosaic display box).
        #[arg(long, value_parser = ["presentation", "display"])]
        role: Option<String>,
        /// Don't wait for an admin's approval.
        #[arg(long)]
        no_wait: bool,
        /// The Launcher service's local API.
        #[arg(long, value_name = "ADDRESS", default_value = vesper_launcher::config::DEFAULT_LISTEN)]
        api: String,
    },
    /// Leaves the site: the site's server removes this PC, this machine forgets its keys (the
    /// Launcher's and the app keys it holds), and what needs a site stops (a display box's
    /// Vesper Mosaic). Asks first on a terminal.
    Leave {
        /// Don't ask first (for scripts).
        #[arg(long, short = 'y')]
        yes: bool,
        /// The Launcher service's local API.
        #[arg(long, value_name = "ADDRESS", default_value = vesper_launcher::config::DEFAULT_LISTEN)]
        api: String,
    },
    /// The site this machine is in (or none), its role, and each product's state and version.
    Status {
        /// Print only JSON.
        #[arg(long)]
        json: bool,
        /// The Launcher service's local API.
        #[arg(long, value_name = "ADDRESS", default_value = vesper_launcher::config::DEFAULT_LISTEN)]
        api: String,
    },
    /// The site: the one this machine is in (info), or a headless server's new one (create).
    Site {
        #[command(subcommand)]
        command: SiteCommand,
    },
    /// The site's admin password, on the server machine.
    AdminPassword {
        #[command(subcommand)]
        command: AdminPasswordCommand,
    },
    /// The self-update helper (started by the Launcher itself).
    #[command(hide = true)]
    SelfUpdate {
        /// Its request file.
        #[arg(long, value_name = "FILE")]
        request: PathBuf,
    },
}

#[derive(Subcommand)]
enum SiteCommand {
    /// The site this machine is in: its name, the site's server and address, this PC's id and
    /// role, the keys it holds, when it joined and last reached the server.
    Info {
        /// Also every other site seen on the network.
        #[arg(long)]
        all: bool,
        /// Print only JSON.
        #[arg(long)]
        json: bool,
        /// The Launcher service's local API.
        #[arg(long, value_name = "ADDRESS", default_value = vesper_launcher::config::DEFAULT_LISTEN)]
        api: String,
    },
    /// Makes this server's new site: names it, then prints the pairing code for the first PC
    /// and the role it gives. Asks for the name on a terminal; give --name in a script. Run
    /// again for the current code.
    Create {
        /// The site's name (people see it: the church's name, say).
        #[arg(long)]
        name: Option<String>,
        /// The Vesper server on this machine.
        #[arg(long, value_name = "URL", default_value = vesper_launcher::cli::LOCAL_SERVER)]
        server: String,
        /// The name or address other PCs reach this server by (default: this machine's name).
        #[arg(long, value_name = "HOST")]
        host: Option<String>,
        /// Print only the result, as JSON (`{site, code}`).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AdminPasswordCommand {
    /// Sets a new admin password on the Vesper server on this machine (only the server machine
    /// may reset it). Asked twice without echo on a terminal; else read as one line from
    /// standard input.
    Reset {
        /// The Vesper server on this machine.
        #[arg(long, value_name = "URL", default_value = vesper_launcher::cli::LOCAL_SERVER)]
        server: String,
    },
}

fn main() -> anyhow::Result<()> {
    // The Launcher hosts the PC's Node for days: glibc's allocator kept from holding on to freed
    // memory, before any thread starts (IDN's docs/HOSTING.md, "Memory over days"), so before
    // the runtime.
    idn_common::memory::tune();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(launcher_main())
}

async fn launcher_main() -> anyhow::Result<()> {
    let args = Args::parse();
    let filter =
        || tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let mut log_problem = None;
    // The self-update helper (a task or a transient unit, no console): beside its request,
    // `self-update/helper.log`.
    let log_file = args.log_file.clone().or_else(|| match &args.command {
        Some(Command::SelfUpdate { request }) => request.parent().map(|d| d.join("helper.log")),
        _ => None,
    });
    match log_file.as_deref().map(|p| (p, open_log(p))) {
        Some((p, Ok(f))) => {
            vesper_launcher::own_log::set_file(p.to_path_buf());
            tracing_subscriber::fmt()
                .with_env_filter(filter())
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(f))
                .init();
        }
        other => {
            if let Some((p, Err(e))) = other {
                log_problem = Some(format!("can't write the log file {}: {e}", p.display()));
            }
            tracing_subscriber::fmt().with_env_filter(filter()).init();
        }
    }
    if let Some(m) = log_problem {
        tracing::warn!("{m}");
    }
    if let Err(e) = run(args).await {
        // A task's start-up error, in the log file too (stderr goes nowhere there).
        tracing::error!("the Launcher stopped: {e:#}");
        return Err(e);
    }
    Ok(())
}

async fn run(args: Args) -> anyhow::Result<()> {
    match args.command {
        Some(Command::Join {
            code,
            server,
            role,
            no_wait,
            api,
        }) => {
            let a = vesper_launcher::cli::JoinArgs {
                api,
                server,
                code,
                role,
                wait: !no_wait,
                wait_for: std::time::Duration::from_secs(11 * 60),
            };
            return tokio::task::spawn_blocking(move || {
                vesper_launcher::cli::join(&a, &mut std::io::stdout())
            })
            .await?;
        }
        Some(Command::Leave { yes, api }) => {
            let a = vesper_launcher::cli::LeaveArgs { api, yes };
            return tokio::task::spawn_blocking(move || {
                use std::io::IsTerminal;
                let interactive = std::io::stdin().is_terminal();
                vesper_launcher::cli::leave(
                    &a,
                    &mut std::io::stdin().lock(),
                    interactive,
                    &mut std::io::stdout(),
                )
            })
            .await?;
        }
        Some(Command::Status { json, api }) => {
            let a = vesper_launcher::cli::StatusArgs { api, json };
            return tokio::task::spawn_blocking(move || {
                vesper_launcher::cli::status(&a, &mut std::io::stdout()).map(|_| ())
            })
            .await?;
        }
        Some(Command::Site {
            command: SiteCommand::Info { all, json, api },
        }) => {
            let a = vesper_launcher::cli::SiteInfoArgs { api, all, json };
            return tokio::task::spawn_blocking(move || {
                vesper_launcher::cli::site_info(&a, &mut std::io::stdout()).map(|_| ())
            })
            .await?;
        }
        Some(Command::Site {
            command:
                SiteCommand::Create {
                    name,
                    server,
                    host,
                    json,
                },
        }) => {
            let a = vesper_launcher::cli::SiteArgs {
                server,
                name,
                host,
                json,
            };
            return tokio::task::spawn_blocking(move || {
                use std::io::IsTerminal;
                let interactive = std::io::stdin().is_terminal();
                vesper_launcher::cli::create_site(
                    &a,
                    &mut std::io::stdin().lock(),
                    interactive,
                    &mut std::io::stdout(),
                )
                .map(|_| ())
            })
            .await?;
        }
        Some(Command::AdminPassword {
            command: AdminPasswordCommand::Reset { server },
        }) => {
            return tokio::task::spawn_blocking(move || {
                use std::io::IsTerminal;
                let interactive = std::io::stdin().is_terminal();
                vesper_launcher::cli::admin_password_reset(
                    &server,
                    &mut std::io::stdin().lock(),
                    interactive,
                    &mut std::io::stderr(),
                )
            })
            .await?;
        }
        Some(Command::SelfUpdate { request }) => {
            let o = tokio::task::spawn_blocking(move || {
                vesper_launcher::selfupdate::run_helper(&request)
            })
            .await??;
            tracing::info!(
                "the Launcher's update to {}: {:?} {}",
                o.to,
                o.result,
                o.message
            );
            return Ok(());
        }
        None => {}
    }
    let path = args
        .config
        .unwrap_or_else(vesper_launcher::config::default_config_file);
    let mut cfg = Config::load(&path)?;
    if let Some(dir) = args
        .ui_dir
        .or_else(|| std::env::var_os("VESPER_LAUNCHER_UI_DIR").map(PathBuf::from))
    {
        cfg.ui_dir = Some(dir);
    }
    let launcher = Launcher::open(cfg)?;
    if let (Some(pkg), Some(sig)) = (args.verify, args.signature) {
        let d = vesper_launcher::sign::Hasher::file(&pkg)?;
        let sig = std::fs::read_to_string(sig)?;
        let v = vesper_launcher::package::verify(launcher.keys(), &d, &sig)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        println!(
            "{} {} for {}, signed with key {}",
            v.meta.product, v.meta.version, v.meta.platform, v.key_id
        );
        return Ok(());
    }
    let listener = tokio::net::TcpListener::bind(launcher.config().listen).await?;
    tracing::info!(
        "Vesper Launcher {} on {}",
        vesper_launcher::VERSION,
        listener.local_addr()?
    );
    let app = vesper_launcher::api::router(launcher.clone());
    // The local API answers (and SIGTERM is heard) while an interrupted update is finished,
    // which can take a while; then the reports and health checks start.
    let l = launcher.clone();
    let reporter = tokio::spawn(async move {
        l.start_products().await;
        vesper_launcher::channel::run(l).await
    });
    let app = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    // cloudflared for the server's Cloudflare Tunnel, while it is on.
    let cloudflared = tokio::spawn(vesper_launcher::cloudflared::run(launcher.clone()));
    // Vesper Camera's driver, while it is on (Linux: a new kernel may have come without it).
    launcher.set_camera_up();
    // The PC's link to its site and the apps' local proxy.
    let link = tokio::spawn(vesper_launcher::link::run(launcher.clone()));
    let serve = axum::serve(listener, app).with_graceful_shutdown(async {
        shutdown_signal().await;
    });
    serve.await?;
    reporter.abort();
    cloudflared.abort();
    link.abort();
    launcher.shutdown().await;
    Ok(())
}

/// Ctrl+C, or SIGTERM (systemd stopping the service).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("a SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
