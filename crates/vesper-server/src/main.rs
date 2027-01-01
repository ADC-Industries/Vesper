//! `vesper`: the headless render/playout server.
//!
//! ```text
//! vesper --data <dir> [--log-file <file>] [--listen 0.0.0.0:5555] [--no-trust-localhost] [--no-mdns]
//!        [--png-dir <dir> [--png-every 30]] [--preview <screen>] [--idn-prefix <text>]
//!        [--no-bindings] [--software] [--software-decode] [--fonts <dir>]...
//!        [--ui-dir <dir>] [--scripture-dir <dir>] [--audio-device <name>]
//!        [--no-site-manager] [--site-api-port 29202]
//!        [--codex-channel-port <port>] [--codex-cache-gib 32] [--one-process]
//! vesper services [enable|disable|restart <service>] [--force] [--json] [--server <address>]
//! vesper prepare-gpu
//! ```
//!
//! `vesper services` lists what the server that runs does (screens, Cantor, Transept, Codex) and
//! turns it on or off (`vesper_server::services_cli`).
//!
//! `vesper prepare-gpu` has the GPU's driver compile the server's shaders ahead of its start and
//! ends (`vesper_server::prepare_gpu`; the installers run it).
//!
//! The server is several programs (`docs/PROGRAMS-PLAN.md`, crate `vesper_programs`), all of
//! this binary: `vesper` starts them, starts one that crashed again, and stops them in order.
//! `--role node` hosts the machine's IDN Node; `--role desk` is Vesper Cantor's sound desk;
//! `--role switcher` is Vesper Transept, the livestream switcher, and records and streams the
//! screens; `--role display` is everything seen and heard: screens, outputs, sound, captions
//! (`docs/DISPLAY-PROGRAM-DESIGN.md`); `--role control` is everything else. Only `vesper` starts
//! those. `--one-process` does it all in one, for a debugger.
//!
//! The control API (REST + WebSocket under `/api/v1/`) is documented in
//! `crates/protocol/README.md`. Remote clients pair with the 6-digit code the server logs.
//!
//! On Windows `--data` defaults to `%ProgramData%\Vesper`.
//!
//! Logs go to stderr (or `--log-file`), each line with its program's name; set `RUST_LOG` (e.g. `RUST_LOG=vesper_server=debug,info`) to change the level.
//! Stops cleanly on Ctrl-C / SIGTERM.
// Proving wgpu's types `Send` and `Sync` (idn-switcher's GPU compositor is built into the
// server) goes deeper than the default limit of 128.
#![recursion_limit = "256"]

use clap::Parser;

/// Rust's allocations go to mimalloc, which gives freed memory back to the system (glibc's
/// arenas held it free; see `vesper_server::heap`). C libraries keep glibc's `malloc`.
#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use vesper_idn_host::MachineNode;
use vesper_programs::{Duty, Role, starter};
use vesper_server::outputs::DevOutputs;
use vesper_server::programs::desk::{DeskService, RemoteHost};
use vesper_server::programs::switcher::{self, SwitcherService};
use vesper_server::programs::{self, OwnNode, RemoteNode};
use vesper_server::{ServerConfig, start};

/// How long the control program waits at its start for the node program to say how the
/// machine's Node is.
const NODE_WAIT: Duration = Duration::from_secs(10);
/// How long each program may take to stop.
const CONTROL_STOPS: Duration = Duration::from_secs(20);
const NODE_STOPS: Duration = Duration::from_secs(8);
/// (A recording is finished in it, on a slow disk too.)
const DESK_STOPS: Duration = Duration::from_secs(15);
const DISPLAY_STOPS: Duration = Duration::from_secs(15);
/// (So are the switcher's and the screens'; the streams are closed.)
const SWITCHER_STOPS: Duration = Duration::from_secs(15);
/// An engine that hasn't come back for this long never does.
const SWITCHER_HANGS: Duration = Duration::from_secs(30);
/// A pass over the screens that takes this long never ends: the GPU's driver hangs.
const DISPLAY_HANGS: Duration = Duration::from_secs(30);
/// How often an app's WebSocket is pinged.
const WS_PING: Duration = Duration::from_secs(20);

/// `--displays`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum DisplaysArg {
    Auto,
    Kms,
    Window,
    None,
}

/// Vesper: the headless render/playout server.
#[derive(Parser, Debug)]
#[command(name = "vesper", version, about)]
struct Args {
    /// Data directory (portable/ and machine/ folders, as written by pro-import). On Windows
    /// the default is %ProgramData%\Vesper.
    #[arg(long, required = cfg!(not(windows)))]
    data: Option<PathBuf>,
    /// Write the log to this file instead of stderr (the previous run's log is kept as
    /// <FILE>.old). For a server with no console, such as the Windows scheduled task.
    #[arg(long, value_name = "FILE")]
    log_file: Option<PathBuf>,
    /// Control API listen address (HTTP + WebSocket).
    #[arg(long, default_value = "0.0.0.0:5555")]
    listen: SocketAddr,
    /// Require pairing for requests from this machine too (127.0.0.1 / ::1).
    #[arg(long)]
    no_trust_localhost: bool,
    /// Do not advertise the server over mDNS.
    #[arg(long)]
    no_mdns: bool,
    /// Where display outputs (monitors and projectors on this computer) come from: `window`
    /// (a borderless window per monitor on the desktop: Windows, Linux with a desktop
    /// session), `kms` (Linux without a desktop: driven directly), `none`, or `auto` (windows
    /// in a desktop session, else KMS).
    #[arg(long, value_enum, default_value = "auto")]
    displays: DisplaysArg,
    /// Do not list or drive the monitors attached to this box (same as `--displays none`).
    #[arg(long)]
    no_displays: bool,
    /// Write PNG snapshots of every screen into <dir>/<screen name>/.
    #[arg(long, value_name = "DIR")]
    png_dir: Option<PathBuf>,
    /// With --png-dir: write every Nth frame.
    #[arg(long, value_name = "N", default_value_t = 30)]
    png_every: u64,
    /// Open an ffplay preview window for this screen (name or ID). Needs a display.
    #[arg(long, value_name = "SCREEN")]
    preview: Option<String>,
    /// Also send every screen as an IDN Open Protocol source (compatible with NDI®) named
    /// "<prefix> <screen name>".
    #[arg(long, value_name = "TEXT")]
    idn_prefix: Option<String>,
    /// Ignore the machine's output bindings (only the CLI outputs run).
    #[arg(long)]
    no_bindings: bool,
    /// Force the software renderer (lavapipe).
    #[arg(long)]
    software: bool,
    /// Decode videos in software (no VA-API). `VESPER_VIDEO_DECODE=software` does the same.
    #[arg(long)]
    software_decode: bool,
    /// Extra font file or directory (repeatable).
    #[arg(long, value_name = "DIR")]
    fonts: Vec<PathBuf>,
    /// Built control UI to serve at http://<server>:5555/ (default: apps/oriel/dist under
    /// the working directory, when it exists). Vesper Site Manager, served at /admin/, is its
    /// `admin` folder; without one, apps/site-manager/dist under the working directory.
    #[arg(long, value_name = "DIR")]
    ui_dir: Option<PathBuf>,
    /// The bundled Bible translations (`*.vbible`). Default: `scripture` next to the UI dir
    /// (`/usr/share/vesper/scripture` with the package), else `target/scripture` under the
    /// working directory (`scripts/fetch-scripture.sh`), when it exists.
    #[arg(long, value_name = "DIR")]
    scripture_dir: Option<PathBuf>,
    /// Audio output device (a sound card's name, on Linux also an ALSA name such as `hw:1,0`;
    /// `default`; `""` = none), instead of the machine's audio device configuration.
    #[arg(long, value_name = "NAME")]
    audio_device: Option<String>,
    /// Never run a Site Manager here (testing). A server that isn't in another server's site
    /// (`POST /api/v1/site/join`) is then in no site and can't pair clients.
    #[arg(long)]
    no_site_manager: bool,
    /// The machine's IDN Node: `host` runs it inside this server when no IDN Node runs on the
    /// machine yet (else the server is that Node's client); `client-only` never hosts it, for
    /// machines whose admin keeps a separately installed Node.
    #[arg(long, value_name = "MODE", default_value = "host")]
    idn_node: vesper_idn_host::Hosting,
    /// The Site Manager's HTTPS API port (IDN: 29202; IDN Voice takes the next one).
    #[arg(long, value_name = "PORT", default_value_t = vesper_server::site::SiteConfig::default().api_port)]
    site_api_port: u16,
    /// 0.2.0's `--site-discovery-port`, kept so that a server upgraded with it in its
    /// arguments (`VESPER_ARGS`) still starts: accepted and ignored with a warning (the site's
    /// discovery server is always on IDN's port 5959). Hidden from `--help`.
    #[arg(long, value_name = "PORT", hide = true)]
    site_discovery_port: Option<String>,
    /// Largest media upload into the Codex, GiB.
    #[arg(long, value_name = "GIB", default_value_t = 64)]
    max_upload_gib: u64,
    /// Media probing and thumbnail threads (low priority).
    #[arg(long, value_name = "N", default_value_t = 1)]
    media_workers: usize,
    /// Never prepare new media automatically (conversion to the house format, loudness,
    /// poster frames); "Prepare" in Oriel still works.
    #[arg(long)]
    no_media_prep: bool,
    /// The UDP port of the box-to-Codex link (IDN's channel) on this box. Default: a free one
    /// the site's directory tells the other machines. Set a fixed one where firewalls sit
    /// between buildings (VPN routed, without NAT) and open it for UDP.
    #[arg(long, value_name = "PORT", default_value_t = 0)]
    codex_channel_port: u16,
    /// A show box's media cache cap, GiB (the media its playlists and bins use are kept).
    #[arg(long, value_name = "GIB", default_value_t = 32)]
    codex_cache_gib: u64,
    /// A settings snapshot of this box at least this often, hours (on the Codex box).
    #[arg(long, value_name = "HOURS", default_value_t = 24)]
    backup_interval_hours: u64,
    /// An update signing public key (minisign `.pub` file) the site's update channel accepts
    /// packages from, besides the compiled-in release key. Repeatable.
    #[arg(long, value_name = "FILE")]
    update_key: Vec<PathBuf>,
    /// LibreOffice's `soffice` for the slide pictures of PowerPoint imports (default: found
    /// on the PATH or where LibreOffice installs; also `VESPER_SOFFICE`).
    #[arg(long, value_name = "FILE", conflicts_with = "no_slide_pictures")]
    soffice: Option<PathBuf>,
    /// PowerPoint imports make no slide pictures (what isn't editable is approximated).
    #[arg(long)]
    no_slide_pictures: bool,
    /// IDN's programs folder: where IDN finds its helper program (`idn-codec`).
    /// Default: `VESPER_IDN_PROGRAMS`, else the package's `/usr/lib/vesper/idn/bin` (Linux),
    /// else this program's own folder.
    #[arg(long, value_name = "DIR")]
    idn_programs: Option<PathBuf>,
    /// Run the whole server in this one process (for a debugger): a crash anywhere ends it all,
    /// and nothing starts it again.
    #[arg(long)]
    one_process: bool,
    /// Which of the server's programs this process is; only `vesper` itself gives it.
    #[arg(long, value_name = "ROLE", hide = true, conflicts_with = "one_process")]
    role: Option<Role>,
    /// The IDN Node's endpoint instead of the machine's (tests beside a machine's real Node;
    /// with `IDN_NODE` set to the same, for the programs that look for it).
    #[arg(long, value_name = "PATH", hide = true)]
    idn_node_endpoint: Option<String>,
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("installing the SIGTERM handler");
        tokio::select! {
            _ = ctrl_c => tracing::info!("Ctrl-C received, shutting down"),
            _ = term.recv() => tracing::info!("SIGTERM received, shutting down"),
        }
    }
    #[cfg(not(unix))]
    {
        // Without a console to send it (the Windows scheduled task), the handler may not
        // install: run until the process is ended rather than stop at once.
        if ctrl_c.await.is_err() {
            std::future::pending::<()>().await;
        }
        tracing::info!("Ctrl-C received, shutting down");
    }
}

/// The data directory when `--data` is not given (only allowed on Windows).
fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("ProgramData")
            .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
            .join("Vesper")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/vesper")
    }
}

/// The warning for 0.2.0's `--site-discovery-port`, which no longer moves anything.
fn ignored_discovery_port(port: &str) -> String {
    format!(
        "--site-discovery-port {port} is ignored (it is no longer an option): the site's \
         discovery server is always on IDN's standard port {}. Remove it from the server's \
         arguments (VESPER_ARGS); machines that joined this site at another port join it \
         again by its host alone",
        protocol::SITE_DISCOVERY_PORT
    )
}

fn main() -> std::process::ExitCode {
    // glibc's malloc for the C libraries (FFmpeg, whisper, drivers): see `heap`. Settings only,
    // no thread: first, so the child processes below (whisper's worker, IDN's helpers) have it
    // too.
    vesper_server::heap::tune_glibc();
    // `vesper --idn-captions-worker …` (hidden): IDN's captions worker, whisper in a process of
    // its own below normal priority, started by this server's captions engine (see
    // `vesper_server::captions`). Before any thread exists: the priority it sets is
    // inherited only by threads started after it. Returns at once in every other case.
    idn_captions::worker::serve_if_asked();
    // `vesper --idn-helper NAME …` (hidden): one of IDN's helpers, which this program carries
    // (the desk's plugin host), in the process IDN started for it; and every helper IDN starts
    // from here on is `vesper` too (`vesper_idn_host::helpers`). Before anything else of the
    // server: no log, no settings, no GPU in a helper's process.
    if let Some(code) = vesper_idn_host::helpers::run_if_asked("vesper") {
        return code;
    }
    // `vesper --idn-media-worker …` (hidden): IDN's media worker, where `idn-codec` isn't
    // shipped beside it (`vesper_server::media_worker`).
    if let Some(code) = vesper_server::media_worker::run_if_asked() {
        return code;
    }
    // `vesper media-convert --config FILE` (hidden): one conversion of media preparation, in a
    // child process the server starts (see `vesper_codex::prep::child`).
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref()
        == Some(std::ffi::OsStr::new(
            vesper_server::codex::prep::child::SUBCOMMAND,
        ))
    {
        std::process::exit(vesper_server::codex::prep::child::main(args.collect()));
    }
    // `vesper --black-cover …` (hidden): black windows until the screens are back.
    if let Some(code) = vesper_server::displays::cover::run_if_asked() {
        return code;
    }
    // `vesper services …`: asks the server that runs, and starts nothing.
    if let Some(code) = vesper_server::services_cli::run_if_asked() {
        return code;
    }
    // Before any thread exists (setting the environment is unsafe once threads run).
    vesper_server::vulkan_encode_off();
    // `vesper prepare-gpu`: for the installers; starts nothing.
    if let Some(code) = vesper_server::prepare_gpu::run_if_asked() {
        return code;
    }
    let a = Args::parse();
    let done = if a.role.is_none() && !a.one_process {
        start_programs(&a)
    } else {
        run(a)
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // As `main` returning the error would say it.
        Err(e) => {
            eprintln!("Error: {e:?}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// `vesper` as the service runs it: the server's programs, until a stop.
fn start_programs(a: &Args) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let log: Box<dyn std::io::Write + Send> = match &a.log_file {
        Some(path) => Box::new(
            starter::open_log_file(path)
                .with_context(|| format!("opening the log file {}", path.display()))?,
        ),
        None => Box::new(std::io::stderr()),
    };
    let own: Vec<OsString> = std::env::args_os().skip(1).collect();
    let plan = |role: Role, step, time_to_stop, hears_log| {
        let mut args = own.clone();
        args.extend([vesper_programs::ROLE_FLAG.into(), role.as_str().into()]);
        starter::Plan {
            role,
            args,
            step,
            time_to_stop,
            hears_log,
        }
    };
    let s = starter::Starter::new(starter::Options {
        program: None,
        // The switcher stops first, then the desk whose sound it takes, then the display whose
        // pictures and sound they take, then control, while the Node they all use is still there.
        plans: vec![
            plan(Role::Node, 4, NODE_STOPS, false),
            plan(Role::Desk, 1, DESK_STOPS, false),
            plan(Role::Display, 2, DISPLAY_STOPS, false),
            plan(Role::Switcher, 0, SWITCHER_STOPS, false),
            plan(Role::Control, 3, CONTROL_STOPS, true),
        ],
        version: vesper_server::VERSION.into(),
        waits: starter::Waits::default(),
        // (Linux keeps the last picture itself where it drives the displays.)
        cover: cfg!(windows).then_some(vesper_server::displays::cover::FLAG),
        log,
        off: vesper_server::services::turned_off(&a.data.clone().unwrap_or_else(default_data_dir)),
    })
    .context("starting the server's programs")?;
    if let Err(e) = starter::stop_on_signals(s.handle()) {
        // (A signal then ends the starter at once, and its programs themselves.)
        eprintln!("no signals can be heard: {e}");
    }
    s.run();
    Ok(())
}

/// Resolves when this process is to stop.
async fn stopped(duty: Option<&Duty>) {
    match duty {
        Some(d) => tokio::select! {
            _ = d.stopped() => tracing::info!("told to stop"),
            _ = shutdown_signal() => {}
        },
        None => shutdown_signal().await,
    }
}

/// One of the server's programs, or all of it (`--one-process`).
#[tokio::main]
async fn run(a: Args) -> anyhow::Result<()> {
    let duty = match a.role {
        // First: the starter's words, before anything reads standard input or is started.
        Some(_) => Some(Duty::take_up(|line| {
            vesper_server::log_tail::global().push(format!("{line}\n").as_bytes());
        })?),
        None => None,
    };
    if let Some(d) = &duty {
        // (Nothing asked for it yet.)
        audio::set_epoch(d.epoch());
    }
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info,wgpu_core=warn,wgpu_hal=warn,naga=warn".into());
    match (a.role, &a.log_file) {
        // (The starter writes the log, in one place, with the program's name on each line.)
        (Some(role), _) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(move || vesper_server::log_tail::Named(std::io::stderr(), role.as_str()))
            .with_ansi(false)
            .init(),
        (None, Some(path)) => {
            let file = starter::open_log_file(path)?;
            // (A copy is kept in memory for `GET /api/v1/server/log`, see `log_tail`.)
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(std::sync::Mutex::new(vesper_server::log_tail::Tee(file)))
                .with_ansi(false)
                .init();
        }
        (None, None) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(|| vesper_server::log_tail::Tee(std::io::stderr()))
            .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
            .init(),
    }
    if let Some(d) = &duty
        && d.version() != vesper_server::VERSION
    {
        anyhow::bail!(
            "this is Vesper {}, started by {}: restart the server",
            vesper_server::VERSION,
            d.version()
        );
    }
    match (duty, a.role) {
        (Some(duty), Some(Role::Node)) => node(a, duty).await,
        (Some(duty), Some(Role::Desk)) => desk(a, duty).await,
        (Some(duty), Some(Role::Display)) => display(a, duty).await,
        (Some(duty), Some(Role::Switcher)) => switcher(a, duty).await,
        (duty, _) => control(a, duty).await,
    }
}

/// How this server opens the machine's IDN Node.
fn node_options(a: &Args) -> vesper_idn_host::Options {
    let data_dir = a.data.clone().unwrap_or_else(default_data_dir);
    // Managed by Vesper in the Site Manager; never switching sites by itself.
    let mut opts = vesper_server::mosaic::node::host_options(data_dir, a.idn_node);
    if a.idn_node_endpoint.is_some() {
        opts.endpoint = a.idn_node_endpoint.clone();
        // (The machine's one local API is its real Node's.)
        opts.link_api = None;
    }
    opts
}

/// The machine's IDN Node, hosted in this process or a client of one already running (blocking:
/// a hosted Node is up when it returns).
async fn open_node(a: &Args) -> anyhow::Result<Arc<MachineNode>> {
    let opts = node_options(a);
    let node = Arc::new(tokio::task::spawn_blocking(move || MachineNode::open(opts)).await?);
    // A client of another program's Node: its auto-switch held again soon after that Node
    // restarts, its notices read about every second.
    MachineNode::keep_every(&node, Duration::from_secs(1));
    Ok(node)
}

async fn stop_node(node: Arc<MachineNode>) -> anyhow::Result<()> {
    if let Err(e) = tokio::task::spawn_blocking(move || node.stop()).await? {
        tracing::warn!("the hosted IDN Node didn't stop cleanly: {e}");
    }
    Ok(())
}

/// IDN's media worker, where `idn-codec` isn't shipped beside this program.
fn media_worker_stands_in() -> bool {
    std::env::current_exe().is_ok_and(vesper_server::media_worker::stand_in)
}

/// The node program: the machine's IDN Node and nothing else.
async fn node(a: Args, duty: Duty) -> anyhow::Result<()> {
    vesper_idn_host::programs::init(a.idn_programs.clone());
    media_worker_stands_in();
    let node = open_node(&a).await?;
    let n = node.clone();
    let service = tokio::task::spawn_blocking(move || programs::node::NodeService::new(n)).await?;
    let listener = duty.listen()?;
    duty.ready(Some(listener.address()));
    let done = tokio::select! {
        r = listener.serve(service.routes(), std::future::pending()) => {
            Err(anyhow::anyhow!("the private connection ended: {r:?}"))
        }
        why = service.run() => Err(anyhow::anyhow!("the IDN Node ended by itself: {why}")),
        _ = stopped(Some(&duty)) => Ok(()),
    };
    stop_node(node).await?;
    done
}

/// The desk program: Vesper Cantor's sound desk and nothing else.
async fn desk(a: Args, duty: Duty) -> anyhow::Result<()> {
    vesper_idn_host::programs::init(a.idn_programs.clone());
    media_worker_stands_in();
    let data = a.data.clone().unwrap_or_else(default_data_dir);
    let host = RemoteHost::follow(
        duty.client(Role::Control),
        duty.client(Role::Node),
        duty.client(Role::Display),
        &data,
        !a.no_mdns,
    );
    let service = DeskService::new(host, &data, protocol::CANTOR_PHONE_PORT, WS_PING);
    let listener = duty.listen()?;
    #[cfg(feature = "mimalloc")]
    vesper_server::heap::rust_on_mimalloc();
    vesper_server::heap::start_trimmer();
    duty.ready(Some(listener.address()));
    let done = tokio::select! {
        r = listener.serve(service.routes(), std::future::pending()) => {
            Err(anyhow::anyhow!("the private connection ended: {r:?}"))
        }
        _ = service.run() => Err(anyhow::anyhow!("the desk is no longer looked after")),
        _ = stopped(Some(&duty)) => Ok(()),
    };
    service.stop().await;
    done
}

/// The switcher program: Vesper Transept, the livestream switcher, and nothing else.
async fn switcher(a: Args, duty: Duty) -> anyhow::Result<()> {
    vesper_idn_host::programs::init(a.idn_programs.clone());
    media_worker_stands_in();
    if a.software_decode {
        media::set_decode_mode(media::DecodeMode::Software);
    }
    let data = a.data.clone().unwrap_or_else(default_data_dir);
    let host = switcher::RemoteHost::follow(
        duty.client(Role::Control),
        duty.client(Role::Node),
        duty.client(Role::Display),
        duty.client(Role::Desk),
        &data,
        a.software,
    );
    let service = SwitcherService::new(host, &data, WS_PING);
    let listener = duty.listen()?;
    #[cfg(feature = "mimalloc")]
    vesper_server::heap::rust_on_mimalloc();
    vesper_server::heap::start_trimmer();
    duty.ready(Some(listener.address()));
    let done = tokio::select! {
        r = listener.serve(service.routes(), std::future::pending()) => {
            Err(anyhow::anyhow!("the private connection ended: {r:?}"))
        }
        _ = service.run() => Err(anyhow::anyhow!("the switcher is no longer looked after")),
        _ = service.hangs(SWITCHER_HANGS) => {
            tracing::error!(
                "the switcher's engine hasn't come back for {} s: this program ends, to be \
                 started again",
                SWITCHER_HANGS.as_secs()
            );
            // (Nothing here can be stopped in order any more.)
            std::process::abort();
        }
        _ = stopped(Some(&duty)) => Ok(()),
    };
    // (Without its starter it goes on from here at the next start.)
    service.stop(!duty.alone()).await;
    done
}

/// What the renderer, the decoder and the outputs are told by the command line.
fn renderer_options(a: &Args) -> render::RendererOptions {
    if a.software_decode {
        media::set_decode_mode(media::DecodeMode::Software);
    }
    let mut renderer = render::RendererOptions {
        font_dirs: a.fonts.clone(),
        ..render::RendererOptions::default()
    };
    if a.software {
        renderer.adapter = render::AdapterPreference::Software;
    }
    renderer
}

fn dev_outputs(a: &Args) -> DevOutputs {
    DevOutputs {
        png_dir: a.png_dir.clone(),
        png_every: a.png_every,
        preview: a.preview.clone(),
        idn_prefix: a.idn_prefix.clone(),
        no_bindings: a.no_bindings,
    }
}

fn displays_source(a: &Args) -> Option<Arc<dyn vesper_server::displays::DisplaySource>> {
    use vesper_server::displays::{Choice, source};
    match (a.no_displays, a.displays) {
        (true, _) | (_, DisplaysArg::None) => Some(source(Choice::None)),
        (_, DisplaysArg::Kms) => Some(source(Choice::Kms)),
        (_, DisplaysArg::Window) => Some(source(Choice::Window)),
        (_, DisplaysArg::Auto) => None,
    }
}

fn log_decoding() {
    tracing::info!(
        ffmpeg = %media::ffmpeg_version(),
        decode = ?media::decode_mode(),
        gpu = ?media::hardware_decoder(),
        "video decoding (IDN media, system FFmpeg)"
    );
}

/// The starter keeps each graphics card's file open for the next run ([`vesper_programs::held`]).
#[cfg(target_os = "linux")]
struct CardsHeld(vesper_programs::held::Holder);

#[cfg(target_os = "linux")]
impl vesper_server::displays::HoldsCards for CardsHeld {
    fn take(&self, card: &std::path::Path) -> Option<std::fs::File> {
        let held = self.0.take(&card.to_string_lossy());
        held.unwrap_or_else(|e| {
            tracing::warn!("{}: no word of the run before: {e}", card.display());
            None
        })
        .map(Into::into)
    }

    fn hold(&self, card: &std::path::Path, file: &std::fs::File) {
        use std::os::fd::AsFd;
        if let Err(e) = self.0.hold(&card.to_string_lossy(), file.as_fd()) {
            tracing::warn!(
                "{}: the last picture won't stay on after a crash: {e}",
                card.display()
            );
        }
    }

    fn let_go(&self, card: &std::path::Path) {
        let _ = self.0.let_go(&card.to_string_lossy());
    }
}

/// The display program: everything seen and heard, and nothing else.
async fn display(a: Args, duty: Duty) -> anyhow::Result<()> {
    use vesper_display::display::{Display, Options};
    vesper_idn_host::programs::init(a.idn_programs.clone());
    media_worker_stands_in();
    let data = a.data.clone().unwrap_or_else(default_data_dir);
    // (A server started for the first time makes the folder in control, meanwhile.)
    let machine = data.join("machine");
    std::fs::create_dir_all(&machine)?;
    output::idn::remember_ports(machine.join("display-ports.json"));
    let mut renderer = renderer_options(&a);
    let fonts = data.join("fonts");
    if fonts.is_dir() {
        renderer.font_dirs.push(fonts);
    }
    log_decoding();
    let options = Options {
        data_dir: data,
        dev: dev_outputs(&a),
        renderer,
        audio_device: a.audio_device.clone(),
        // (The first state, or what the run before this one had on, says which.)
        sound: Default::default(),
        displays: displays_source(&a),
        captions: vesper_server::captions::CaptionsOptions::this_program(),
        keep: Some(duty.folder().to_owned()),
    };
    #[cfg(target_os = "linux")]
    vesper_server::displays::held_by(Box::new(CardsHeld(
        vesper_programs::held::Holder::in_folder(duty.folder()),
    )));
    #[cfg(windows)]
    vesper_server::displays::cover::told_to(Box::new(Duty::covers));
    // For the site's time and identity on what it sends and receives.
    let node = programs::MachineNode::new(duty.client(Role::Node), "Vesper screens");
    tokio::spawn(node.keep(output::idn::use_node));
    let start = tokio::task::spawn_blocking(move || Display::start(options));
    let mut display = tokio::select! {
        d = start => d??,
        _ = stopped(Some(&duty)) => std::process::exit(0),
    };
    let listener = duty.listen()?;
    #[cfg(feature = "mimalloc")]
    vesper_server::heap::rust_on_mimalloc();
    vesper_server::heap::start_trimmer();
    let at = display.serve_on(listener)?;
    duty.ready(Some(at));
    let mut look = tokio::time::interval(Duration::from_secs(1));
    let hangs = async {
        loop {
            look.tick().await;
            if display.hangs(DISPLAY_HANGS) {
                return;
            }
        }
    };
    tokio::select! {
        _ = stopped(Some(&duty)) => {}
        _ = hangs => {
            tracing::error!(
                "the renderer hasn't come back for {} s: this program ends, to be started again",
                DISPLAY_HANGS.as_secs()
            );
            // (Nothing here can be stopped in order any more.)
            std::process::abort();
        }
    }
    if !duty.turned_off() {
        // Its receivers wait for the next start instead of giving the source up.
        output::idn::back_soon();
    }
    tokio::task::spawn_blocking(move || display.stop()).await?;
    Ok(())
}

/// Tells the site this machine's LAN addresses as they change (another one from the router).
async fn follow_address(site: Arc<vesper_server::site::Site>) -> ! {
    /// How often they are looked at; taken once two looks in a row agree.
    const LOOK: Duration = Duration::from_secs(5);
    let mut before = Vec::new();
    loop {
        tokio::time::sleep(LOOK).await;
        let site = site.clone();
        let now = tokio::task::spawn_blocking(move || {
            let now = vesper_server::machine::lan_ipv4();
            if now == before {
                site.lan_hosts_now(now.clone());
            }
            now
        });
        before = now.await.unwrap_or_default();
    }
}

/// The control program (or the whole server, without a `duty`).
async fn control(a: Args, duty: Option<Duty>) -> anyhow::Result<()> {
    if let Some(port) = &a.site_discovery_port {
        tracing::warn!("{}", ignored_discovery_port(port));
    }
    if let Some(tuned) = vesper_server::heap::glibc_tuning() {
        tracing::info!("glibc malloc for the C libraries: {tuned}");
    }
    // IDN's programs folder, before anything of IDN starts (IDN Voice looks for `idn-codec`
    // once, when the site starts); each helper missing is said with what stops working.
    vesper_server::idn_doctor::log_helpers(vesper_idn_host::programs::init(a.idn_programs.clone()));
    if media_worker_stands_in() {
        tracing::info!(
            "IDN's media worker is this program (no idn-codec in IDN's programs folder)"
        );
    }
    let renderer = renderer_options(&a);
    log_decoding();
    let ui_dir = a.ui_dir.clone().or_else(|| {
        let d = PathBuf::from("apps/oriel/dist");
        d.join("index.html").is_file().then_some(d)
    });
    // Vesper Site Manager's browser build: in the UI's `admin` folder (the packages), else a
    // development build beside it.
    let site_manager_ui = ui_dir
        .iter()
        .map(|d| d.join("admin"))
        .chain([PathBuf::from("apps/site-manager/dist")])
        .find(|d| d.join("index.html").is_file());
    let scripture_dir = a.scripture_dir.clone().or_else(|| {
        let next_to_ui = ui_dir
            .as_ref()
            .and_then(|u| u.parent())
            .map(|p| p.join("scripture"));
        next_to_ui
            .into_iter()
            .chain([PathBuf::from("target/scripture")])
            .find(|d| d.is_dir())
    });
    let update_keys = a
        .update_key
        .iter()
        .map(|f| {
            std::fs::read_to_string(f)
                .map_err(|e| anyhow::anyhow!("can't read the update key {}: {e}", f.display()))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let data_dir = a.data.clone().unwrap_or_else(default_data_dir);
    // The machine's IDN Node: the node program's, else hosted here.
    let (remote, hosted) = match &duty {
        Some(d) => (
            Some(RemoteNode::follow(
                d.client(Role::Node),
                &data_dir,
                a.idn_node,
            )),
            None,
        ),
        None => (None, Some(open_node(&a).await?)),
    };
    if let Some(n) = &remote {
        // (The site's Site Manager is started with the Node's key.)
        tokio::select! {
            there = n.there(NODE_WAIT) => if !there {
                tracing::warn!("the node program isn't there yet: starting without it");
            },
            _ = stopped(duty.as_ref()) => return Ok(()),
        }
    }
    let own_node: Arc<dyn OwnNode> = match (&remote, &hosted) {
        (Some(n), _) => n.clone(),
        (None, Some(n)) => n.clone(),
        (None, None) => unreachable!("one or the other"),
    };
    let data = data_dir.clone();
    let config = ServerConfig {
        update_keys,
        // Vesper's releases on GitHub for the site's update channel (off in Vesper Site Manager ▸ Devices).
        github_api: Some(vesper_releases::github::DEFAULT_API.to_string()),
        github_tick: std::time::Duration::from_secs(60),
        // Signage's weather and place search (Open-Meteo; no key).
        open_meteo: Some(vesper_server::signage::weather::OpenMeteo::default()),
        data_dir,
        listen: a.listen,
        dev: dev_outputs(&a),
        renderer,
        shadow_check: cfg!(debug_assertions),
        trust_localhost: !a.no_trust_localhost,
        mdns: !a.no_mdns,
        displays: displays_source(&a),
        ui_dir: ui_dir.clone(),
        site_manager_ui,
        ws_ping: WS_PING,
        mosaic_poll: vesper_server::mosaic::DEFAULT_POLL,
        // Machine translation: OPUS-MT from its publisher, the real engine.
        translation: Default::default(),
        // IDN's network checks on this machine (`GET /api/v1/diagnostics/idn`).
        idn_doctor: None,
        launcher_api: format!("http://{}", vesper_launcher::config::DEFAULT_LISTEN),
        // Cantor's in-ear phones (IDN's desk network port, 29215).
        cantor_phone_port: protocol::CANTOR_PHONE_PORT,
        slide_pictures: match (a.no_slide_pictures, a.soffice) {
            (true, _) => pptx_import::render::Renderer::Off,
            (_, Some(p)) => pptx_import::render::Renderer::Program(p),
            _ => pptx_import::render::Renderer::Auto,
        },
        // This machine's IDN Node (which Node is this Vesper's; the site's server's routers
        // and logo push): the one hosted here, or the one already running it is a client of.
        mosaic_nodes: Some(std::sync::Arc::new(
            vesper_server::mosaic::IdnNodes::hosting(own_node),
        )),
        programs: duty.as_ref().map(|d| d.programs()),
        desk: duty.as_ref().map(|d| d.client(Role::Desk)),
        display: duty.as_ref().map(|d| vesper_server::display_link::Program {
            client: d.client(Role::Display),
            hangs: Arc::new(d.hangs(Role::Display)),
        }),
        switcher: duty.as_ref().map(|d| vesper_server::display_link::Program {
            client: d.client(Role::Switcher),
            hangs: Arc::new(d.hangs(Role::Switcher)),
        }),
        starter: duty.as_ref().map(|_| vesper_server::services::Starter {
            off: Arc::new(Duty::switch_off),
            restart: Arc::new(Duty::restart),
        }),
        audio_device: a.audio_device,
        scripture_dir,
        // YouVersion Platform: the project's app key, when the release build compiled one in
        // (`VESPER_YOUVERSION_KEY` at build time, never in the repository; docs/PACKAGING.md).
        youversion_api: Some(vesper_scripture::youversion::DEFAULT_API.to_string()),
        youversion_key: option_env!("VESPER_YOUVERSION_KEY").map(str::to_string),
        site: vesper_server::site::SiteConfig {
            available: !a.no_site_manager,
            // Always IDN's standard port (5959): nothing moves the site's discovery server.
            api_port: a.site_api_port,
            announce: !a.no_mdns,
            // The LAN addresses linked machines are given (the link runs on the LAN too).
            lan_hosts: vesper_server::machine::lan_ipv4(),
            ..Default::default()
        },
        // whisper in a worker process of this program (`vesper --idn-captions-worker`).
        captions: vesper_server::captions::CaptionsOptions::this_program(),
        // Transcripts of recordings: whisper in the same worker.
        transcripts: Default::default(),
        codex: vesper_server::codex::CodexOptions {
            max_upload_bytes: a.max_upload_gib.saturating_mul(1 << 30),
            media_workers: a.media_workers.clamp(1, 8),
            media_prep: !a.no_media_prep,
            // Conversions in a child process of this program (`vesper media-convert`).
            converter: vesper_server::codex::prep::child::Converter::this_program(),
            channel_port: a.codex_channel_port,
            cache_bytes: a.codex_cache_gib.max(1).saturating_mul(1 << 30),
            backups: vesper_server::codex::backups::BackupOptions {
                interval: std::time::Duration::from_secs(
                    a.backup_interval_hours.clamp(1, 24 * 365) * 3600,
                ),
                ..Default::default()
            },
            ..Default::default()
        },
    };
    let server = tokio::select! {
        s = start(config) => s?,
        // (Half started: nothing to finish, and its threads aren't waited for.)
        _ = stopped(duty.as_ref()) => {
            drop(duty);
            std::process::exit(0)
        }
    };
    // Freed heap goes back to the system (glibc; see `heap`).
    #[cfg(feature = "mimalloc")]
    vesper_server::heap::rust_on_mimalloc();
    vesper_server::heap::start_trimmer();
    if let Some(n) = &remote {
        n.started();
    }
    tokio::spawn(follow_address(server.shared.site.clone()));
    match &duty {
        Some(d) => {
            let listener = d.listen()?;
            d.ready(Some(listener.address()));
            let routes = programs::control::routes(&server.shared, &data);
            tokio::select! {
                r = listener.serve(routes, std::future::pending()) => {
                    // (Everything but the desk and switcher programs goes on without it.)
                    tracing::error!("the private connection ended: {r:?}");
                    stopped(Some(d)).await;
                }
                _ = stopped(Some(d)) => {}
            }
        }
        None => stopped(None).await,
    }
    server.shutdown().await?;
    // A Node hosted here last (its routers and the site link go with it); a client's is left.
    if let Some(n) = hosted {
        stop_node(n).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// Only `vesper` gives a role; it isn't in `--help`, and one process has none.
    #[test]
    fn the_roles_are_for_vesper_itself() {
        let args = |more: &[&str]| {
            let mut v = vec!["vesper", "--data", "/var/lib/vesper"];
            v.extend(more);
            Args::try_parse_from(v)
        };
        let a = args(&["--log-file", "x.log", "--role", "node"]).unwrap();
        assert_eq!(a.role, Some(Role::Node));
        let a = args(&["--role", "display"]).unwrap();
        assert_eq!(a.role, Some(Role::Display));
        let a = args(&["--role", "desk"]).unwrap();
        assert_eq!(a.role, Some(Role::Desk));
        let a = args(&["--role", "switcher"]).unwrap();
        assert_eq!(a.role, Some(Role::Switcher));
        assert!(args(&["--role", "desktop"]).is_err());
        assert!(args(&["--role", "node", "--one-process"]).is_err());
        let help = Args::command().render_long_help().to_string();
        assert!(!help.contains("--role") && !help.contains("--idn-node-endpoint"));
        assert!(help.contains("--one-process"), "{help}");
    }

    /// R11 B6-1: 0.2.0's `--site-discovery-port` still parses (an upgraded server whose
    /// `VESPER_ARGS` has it starts) and is ignored, hidden from `--help`.
    #[test]
    fn the_old_discovery_port_flag_is_accepted_ignored_and_hidden() {
        let a = Args::try_parse_from([
            "vesper",
            "--data",
            "/var/lib/vesper",
            "--site-discovery-port",
            "5960",
        ])
        .expect("the 0.2.0 flag is still accepted");
        assert_eq!(a.site_discovery_port.as_deref(), Some("5960"));
        let help = Args::command().render_long_help().to_string();
        assert!(!help.contains("site-discovery-port"), "{help}");
        assert!(help.contains("site-api-port"), "{help}");
        let w = ignored_discovery_port("5960");
        assert!(w.contains("5960") && w.contains("5959"), "{w}");
    }
}
