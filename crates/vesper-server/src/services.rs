//! The server's services ([`protocol::services`]): each can be turned off on a server that
//! isn't meant for it. One that is off doesn't run and takes no memory; its settings and files
//! stay.
//!
//! | Service | Runs in | On is kept in |
//! |---|---|---|
//! | Screens | the display program | `machine/services.json` (`{"off": ["screens"]}`) |
//! | Cantor | the desk program | its own `enabled` (`machine/cantor.json`) |
//! | Transept | the switcher program, which also records and streams the screens | its own `enabled` (`machine/transept.json`) |
//! | Codex | control | which library this box shows ([`crate::codex::site_codexes`]) |
//! | Core | control and the node program | always on |
//!
//! Those files are the one truth. [`turned_off`] reads from them which programs aren't needed:
//! the starter before it starts any, control from then on ([`Services::reconcile`], which tells
//! the starter). A file that is missing or damaged never keeps a program from running.
//!
//! One switch at a time ([`Services::turn`]), the old ways to turn Cantor and Transept on and
//! off too ([`passed_on`]). With everything in one process (`--one-process`) Cantor and Transept
//! are turned on and off where they are; the screens can't be.

use crate::desk_link::DeskLink;
use crate::programs;
use crate::switcher::Work;
use crate::switcher_link::SwitcherLink;
use crate::{Shared, actor::WeakShowHandle, lock};
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use protocol::{
    ApiError, Command, ErrorCode, GatewayState, ProgramRole, ProgramState, ProgramStatus,
    ServerMessage, ServerServices, ServiceId, ServiceState, ServiceStatus, ServiceUse,
    ServiceUseKind, TranseptStatus, TranseptStreamState,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime};
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};
use vesper_codex::link;

/// Which services are off that have no setting of their own (the screens).
pub const FILE: &str = "machine/services.json";

/// How long a program that is turned on may take to be there.
const COMES: Duration = Duration::from_secs(30);
/// ... one that is turned off to be gone, its recording finished (the starter ends one that
/// hangs before this).
const GOES: Duration = Duration::from_secs(25);
/// ... the switcher to finish what it records and close its streams.
const FINISHES: Duration = Duration::from_secs(60);
/// ... the node program to be there again when the core is restarted, before control goes on
/// without it (the apps take one that still answers after 15 s for the new one).
const NODE: Duration = Duration::from_secs(10);
/// ... the switcher to be there again right after a start, before it is said that it isn't.
const BACK: Duration = Duration::from_secs(10);
/// ... a box to show the other library.
const LIBRARY: Duration = Duration::from_secs(20);
/// How long a question about what is in use may take: one that hangs doesn't hold up the list.
const ASK: Duration = Duration::from_millis(1500);
/// How often everything is looked at, besides at each change.
const LOOK: Duration = Duration::from_secs(2);
/// `servicesChanged` at most this often.
const TELL: Duration = Duration::from_millis(500);
/// How long an app's own request waits for a switch; it goes on after the answer.
pub const WAITS: Duration = Duration::from_secs(30);
/// ... another server's, over the site's link.
pub const WAITS_FAR: Duration = Duration::from_secs(8);

/// How control tells the starter.
#[derive(Clone)]
pub struct Starter {
    /// These programs are turned off, and no others.
    pub off: Arc<dyn Fn(Vec<ProgramRole>) + Send + Sync>,
    /// Stop it in order, and start it again.
    pub restart: Arc<dyn Fn(ProgramRole) + Send + Sync>,
}

impl std::fmt::Debug for Starter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Starter").finish_non_exhaustive()
    }
}

/// The programs that needn't run, as the settings in `data` say.
pub fn turned_off(data: &Path) -> Vec<ProgramRole> {
    let off = |file: &str| enabled_in(&data.join(file)) == Some(false);
    let screens = screens_on(data);
    let mut roles = Vec::new();
    if off(crate::cantor::SETTINGS_FILE) {
        roles.push(ProgramRole::Desk);
    }
    if !screens {
        roles.push(ProgramRole::Display);
    }
    // (The switcher records and streams the screens too.)
    if !screens && off(crate::switcher::transept::SETTINGS_FILE) {
        roles.push(ProgramRole::Switcher);
    }
    roles
}

/// The screens are turned on.
pub fn screens_on(data: &Path) -> bool {
    let kept = std::fs::read(data.join(FILE)).ok();
    let kept = kept.and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let off = kept.as_ref().and_then(|v| v["off"].as_array());
    !off.is_some_and(|l| l.iter().any(|s| s == ServiceId::Screens.as_str()))
}

fn keep_screens(data: &Path, on: bool) -> Result<(), ApiError> {
    let off: &[ServiceId] = if on { &[] } else { &[ServiceId::Screens] };
    write_json(&data.join(FILE), &json!({ "off": off }))
}

/// `enabled` of a service's own settings (`Some(false)`: also without any; `None`: they can't
/// be read, and its program says what it makes of them).
fn enabled_in(file: &Path) -> Option<bool> {
    match std::fs::read(file) {
        Ok(b) => {
            let v: Value = serde_json::from_slice(&b).ok()?;
            Some(v.as_object()?.get("enabled") == Some(&Value::Bool(true)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// Turns a service off in its own settings, everything else in them as it is (its program
/// doesn't run).
fn keep_off(file: &Path) -> Result<(), ApiError> {
    if enabled_in(file) == Some(false) {
        return Ok(());
    }
    let kept = std::fs::read(file).ok();
    let kept = kept.and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let mut v = kept.filter(Value::is_object).unwrap_or_else(|| json!({}));
    v["enabled"] = json!(false);
    write_json(file, &v)
}

fn write_json(file: &Path, v: &Value) -> Result<(), ApiError> {
    let b = serde_json::to_vec_pretty(v).unwrap_or_default();
    vesper_core::fs::write_atomic(file, &b).map_err(|e| {
        ApiError::new(
            ErrorCode::Internal,
            format!("the setting can't be saved ({}): {e}", file.display()),
        )
    })
}

/// What is done with a service now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    On,
    Off,
    Restart,
}

/// An app's open connection.
#[derive(Clone, Debug, Default)]
pub struct App {
    /// What it says it is (`Vesper Oriel`).
    pub says: Option<String>,
    /// Its key's name (`Vesper Oriel – Booth PC`).
    pub key: String,
    /// The computer it is on.
    pub computer: Option<String>,
    /// It is on this server.
    pub local: bool,
}

impl App {
    /// `Oriel`, `Cantor | Live`, `Transept`, `Site Manager`, or what it calls itself.
    fn name(&self) -> String {
        let of_key = self.key.split(" – ").next().unwrap_or_default();
        let says = self.says.as_deref().unwrap_or(of_key).trim();
        let name = says.strip_prefix("Vesper ").unwrap_or(says);
        if name.is_empty() {
            return "An app".into();
        }
        name.to_owned()
    }

    fn text(&self) -> String {
        let key = self.key.split_once(" – ").map(|(_, pc)| pc);
        match (self.local, self.computer.as_deref().or(key)) {
            (true, _) => format!("{} on this server", self.name()),
            (false, Some(pc)) if !pc.trim().is_empty() => format!("{} on {}", self.name(), pc),
            _ => self.name(),
        }
    }

    /// It works with service `id`.
    fn uses(&self, id: ServiceId) -> bool {
        let name = self.name();
        match id {
            ServiceId::Screens | ServiceId::Codex => name == "Oriel",
            ServiceId::Cantor => name.starts_with("Cantor"),
            ServiceId::Transept => name == "Transept",
            ServiceId::Core => true,
        }
    }
}

#[derive(Default)]
struct Now {
    /// The programs the starter was told are off (`None`: not told yet).
    told: Option<Vec<ProgramRole>>,
    doing: Option<(ServiceId, Doing)>,
    /// A program that is to run, or not to, whatever the settings say meanwhile.
    held: Option<(ProgramRole, bool)>,
    apps: BTreeMap<u64, App>,
}

/// This server's services.
pub struct Services {
    data: PathBuf,
    /// `None`: everything is one process.
    starter: Option<Starter>,
    rt: Handle,
    server: OnceLock<Weak<Shared>>,
    show: OnceLock<WeakShowHandle>,
    turn: tokio::sync::Mutex<()>,
    now: Mutex<Now>,
    changed: Notify,
    /// What the site's other servers said last, by fingerprint.
    others: Mutex<HashMap<String, ServerServices>>,
    /// The services that are down, each since when that was first seen.
    down: Mutex<HashMap<ServiceId, SystemTime>>,
}

impl Services {
    /// (Within the server's runtime.)
    pub fn new(data: &Path, starter: Option<Starter>) -> Services {
        Services {
            data: data.to_owned(),
            starter,
            rt: Handle::current(),
            server: OnceLock::new(),
            show: OnceLock::new(),
            turn: tokio::sync::Mutex::new(()),
            now: Mutex::default(),
            changed: Notify::new(),
            others: Mutex::default(),
            down: Mutex::default(),
        }
    }

    /// Something of a service may have changed.
    pub fn look(&self) {
        self.changed.notify_one();
    }

    /// Program `role` is turned off.
    pub fn is_off(&self, role: ProgramRole) -> bool {
        (lock(&self.now).told.as_ref()).is_some_and(|off| off.contains(&role))
    }

    /// Program `role` stops because of a switch or a restart here, not with the server.
    pub fn stops_alone(&self, role: ProgramRole) -> bool {
        let n = lock(&self.now);
        let restarts = matches!(n.doing, Some((id, Doing::Restart)) if restarts_with(id, role));
        restarts || n.told.as_ref().is_some_and(|off| off.contains(&role))
    }

    /// An app's connection `id` opened, or says more of itself.
    pub fn app(&self, id: u64, app: App) {
        lock(&self.now).apps.insert(id, app);
    }

    /// Its connection closed.
    pub fn app_gone(&self, id: u64) {
        lock(&self.now).apps.remove(&id);
    }

    /// Tells the starter which programs needn't run, if that is any different.
    fn reconcile(&self) {
        let Some(starter) = &self.starter else { return };
        let mut n = lock(&self.now);
        let mut off = turned_off(&self.data);
        if let Some((role, runs)) = n.held {
            off.retain(|r| *r != role);
            if !runs {
                off.push(role);
            }
        }
        off.sort_by_key(|r| r.as_str());
        if n.told.as_ref() != Some(&off) {
            // (Told in the order it is decided: under the lock.)
            (starter.off)(off.clone());
            n.told = Some(off);
        }
    }

    fn hold(&self, role: ProgramRole, runs: bool) {
        lock(&self.now).held = Some((role, runs));
        self.reconcile();
    }

    fn server(&self) -> Result<Arc<Shared>, ApiError> {
        (self.server.get().and_then(Weak::upgrade))
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the server is starting"))
    }

    /// Runs `f` to its end, whoever asked for it goes or not, and gives its answer for a
    /// caller on a thread of its own.
    pub fn run_blocking<T: Send + 'static>(
        &self,
        f: impl Future<Output = T> + Send + 'static,
        limit: Duration,
    ) -> Option<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.rt.spawn(async move {
            let _ = tx.send(f.await);
        });
        rx.recv_timeout(limit).ok()
    }

    /// What server `fingerprint` said last; `said`: it says this now.
    pub fn other(
        &self,
        fingerprint: &str,
        said: Option<&ServerServices>,
    ) -> Option<ServerServices> {
        let mut m = lock(&self.others);
        if let Some(s) = said {
            m.insert(fingerprint.to_owned(), s.clone());
        }
        m.get(fingerprint).cloned()
    }
}

/// A switch or restart going on: over when this is dropped, however it ended.
struct Turning<'a>(&'a Services);

impl<'a> Turning<'a> {
    fn begin(s: &'a Services, id: ServiceId, what: Doing) -> Turning<'a> {
        lock(&s.now).doing = Some((id, what));
        s.look();
        Turning(s)
    }
}

impl Drop for Turning<'_> {
    fn drop(&mut self) {
        {
            let mut n = lock(&self.0.now);
            n.doing = None;
            n.held = None;
        }
        self.0.reconcile();
        self.0.look();
    }
}

/// Before the server's parts ask for its programs: which of them are off.
pub(crate) fn bind(sh: &Arc<Shared>) {
    let s = &sh.services;
    let _ = s.server.set(Arc::downgrade(sh));
    s.reconcile();
    sh.display.set_off(s.is_off(ProgramRole::Display));
}

/// The show actor is there: from now on a change of a service is told to every client.
pub(crate) fn start(sh: &Arc<Shared>, show: WeakShowHandle, mut stop: watch::Receiver<bool>) {
    let _ = sh.services.show.set(show);
    let weak = Arc::downgrade(sh);
    let mut programs = sh.programs.clone();
    tokio::spawn(async move {
        let mut said: Option<Vec<ServiceStatus>> = None;
        loop {
            let Some(sh) = weak.upgrade() else { return };
            // (During a switch, it says what runs.)
            if let Ok(_turn) = sh.services.turn.try_lock() {
                let s = sh.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    s.services.reconcile();
                    s.display.set_off(s.services.is_off(ProgramRole::Display));
                })
                .await;
            }
            let now = statuses(&sh).await;
            if said.as_ref().is_some_and(|s| *s != now) {
                let services = list(&sh, now.clone()).await;
                let _ = (sh.events).send(Arc::new(ServerMessage::ServicesChanged { services }));
            }
            said = Some(now);
            tokio::select! {
                _ = tokio::time::sleep(TELL) => {}
                _ = stop.wait_for(|s| *s) => return,
            }
            let program = async {
                let changed = match &mut programs {
                    Some(p) => p.changed().await.is_ok(),
                    None => false,
                };
                if !changed {
                    std::future::pending::<()>().await;
                }
            };
            tokio::select! {
                _ = sh.services.changed.notified() => {}
                _ = program => {}
                _ = tokio::time::sleep(LOOK) => {}
                _ = stop.wait_for(|s| *s) => return,
            }
        }
    });
}

/// The services as they are, with who uses each.
pub async fn now(sh: &Arc<Shared>) -> ServerServices {
    let all = statuses(sh).await;
    list(sh, all).await
}

async fn list(sh: &Arc<Shared>, mut services: Vec<ServiceStatus>) -> ServerServices {
    let work = AtWork::ask(sh).await;
    for s in &mut services {
        if s.enabled {
            s.uses = uses(sh, s.id, &work);
        }
        s.off_means = off_means(s.id, &s.uses);
    }
    ServerServices {
        server: sh.auth.identity().name,
        reachable: true,
        at: crate::auth::rfc3339(SystemTime::now(), true),
        services,
    }
}

/// The services without who uses them (`uses` empty).
async fn statuses(sh: &Arc<Shared>) -> Vec<ServiceStatus> {
    let s = sh.clone();
    tokio::task::spawn_blocking(move || seen(&s, &programs::statuses(&s)))
        .await
        .unwrap_or_default()
}

/// [`statuses`] while the programs do as `programs` says; notes since when one is down.
fn seen(sh: &Shared, programs: &[ProgramStatus]) -> Vec<ServiceStatus> {
    let all: Vec<_> = (ServiceId::ALL.into_iter())
        .map(|id| status(sh, id, programs))
        .collect();
    let mut down = lock(&sh.services.down);
    for s in &all {
        if s.state == ServiceState::Down {
            down.entry(s.id).or_insert_with(SystemTime::now);
        } else {
            down.remove(&s.id);
        }
    }
    drop(down);
    all
}

/// A service that is turned on and doesn't run.
#[derive(Clone, Debug)]
pub struct NotRunning {
    /// The program it runs in.
    pub role: ProgramRole,
    /// Why, in plain words.
    pub problem: String,
    /// Since when that is seen (RFC 3339).
    pub since: String,
}

/// The services that don't run though they are turned on ([`ServiceState::Down`]). Blocking.
pub fn not_running(sh: &Shared, programs: &[ProgramStatus]) -> Vec<NotRunning> {
    let all = seen(sh, programs);
    let since = lock(&sh.services.down);
    (all.into_iter())
        .filter_map(|s| {
            Some(NotRunning {
                role: program_of(s.id),
                problem: s.problem?,
                since: crate::auth::rfc3339(*since.get(&s.id)?, true),
            })
        })
        .collect()
}

/// Whether program `role` stops when service `id` is restarted (the core is control and the
/// node program).
fn restarts_with(id: ServiceId, role: ProgramRole) -> bool {
    program_of(id) == role || (id == ServiceId::Core && role == ProgramRole::Node)
}

/// The program a service runs in.
fn program_of(id: ServiceId) -> ProgramRole {
    match id {
        ServiceId::Screens => ProgramRole::Display,
        ServiceId::Cantor => ProgramRole::Desk,
        ServiceId::Transept => ProgramRole::Switcher,
        ServiceId::Codex | ServiceId::Core => ProgramRole::Control,
    }
}

/// How the part of a service inside its program does.
#[derive(Default)]
struct Inside {
    runs: bool,
    problem: Option<String>,
}

fn status(sh: &Shared, id: ServiceId, programs: &[ProgramStatus]) -> ServiceStatus {
    let doing = lock(&sh.services.now).doing;
    let doing = doing.filter(|d| d.0 == id).map(|d| d.1);
    let program = programs.iter().find(|p| p.role == program_of(id));
    let on = match doing {
        Some(Doing::Off) => false,
        Some(_) => true,
        None => is_on(sh, id),
    };
    let inside = match id {
        ServiceId::Screens => Inside {
            runs: sh.display.is_there(),
            problem: None,
        },
        ServiceId::Cantor => {
            let c = match &*sh.cantor {
                DeskLink::Here(c) => c.status(),
                DeskLink::There(d) => d.status(),
            };
            Inside {
                runs: c.running,
                problem: c.problem,
            }
        }
        ServiceId::Transept => {
            let t = transept_status(sh);
            Inside {
                runs: t.running,
                problem: t.problem,
            }
        }
        ServiceId::Codex | ServiceId::Core => Inside {
            runs: true,
            problem: None,
        },
    };
    // (The Codex and the core are where the answer comes from.)
    let program = program.filter(|p| p.role != ProgramRole::Control);
    let (state, problem) = state(on, doing, program, inside);
    let restarts =
        |role: ProgramRole| (programs.iter().find(|p| p.role == role)).map_or(0, |p| p.restarts);
    let (name, about) = words(id);
    ServiceStatus {
        id,
        name: name.into(),
        about: about.into(),
        enabled: on,
        state,
        locked: locked(sh, id, on),
        problem,
        uses: Vec::new(),
        off_means: String::new(),
        restarts: match id {
            ServiceId::Core => restarts(ProgramRole::Control) + restarts(ProgramRole::Node),
            ServiceId::Codex => 0,
            _ => restarts(program_of(id)),
        },
    }
}

/// How a service does, and why it doesn't run.
fn state(
    on: bool,
    doing: Option<Doing>,
    program: Option<&ProgramStatus>,
    inside: Inside,
) -> (ServiceState, Option<String>) {
    if !on {
        let state = match doing {
            Some(_) => ServiceState::Stopping,
            None => ServiceState::Off,
        };
        return (state, None);
    }
    if doing == Some(Doing::On) {
        return (ServiceState::Starting, None);
    }
    match program.map(|p| (p.state, &p.text)) {
        Some((ProgramState::Stopping, _)) => (ServiceState::Stopping, None),
        Some((ProgramState::Down, t)) | Some((ProgramState::Starting, t @ Some(_))) => {
            (ServiceState::Down, t.clone())
        }
        Some((ProgramState::Starting | ProgramState::Off, _)) => (ServiceState::Starting, None),
        None | Some((ProgramState::Running, _)) => match inside {
            Inside { runs: true, .. } => (ServiceState::Running, None),
            Inside { problem: None, .. } => (ServiceState::Starting, None),
            Inside { problem, .. } => (ServiceState::Down, problem),
        },
    }
}

fn words(id: ServiceId) -> (&'static str, &'static str) {
    match id {
        ServiceId::Screens => ("Screens", "Slides, videos and outputs"),
        ServiceId::Cantor => ("Cantor", "Sound desk and in-ear mixes"),
        ServiceId::Transept => ("Transept", "Livestream switcher"),
        ServiceId::Codex => ("Codex", "This server's own library"),
        ServiceId::Core => ("Core", "The apps' connection, the site and the network"),
    }
}

fn transept_status(sh: &Shared) -> TranseptStatus {
    match &sh.switcher {
        SwitcherLink::Here(s) => s.transept.status(),
        SwitcherLink::There(r) => r.status(),
    }
}

/// Service `id` is turned on.
fn is_on(sh: &Shared, id: ServiceId) -> bool {
    let data = &sh.services.data;
    match id {
        ServiceId::Screens => sh.services.starter.is_none() || screens_on(data),
        ServiceId::Cantor => match &*sh.cantor {
            DeskLink::Here(c) => c.status().enabled,
            DeskLink::There(d) => enabled_in(&data.join(crate::cantor::SETTINGS_FILE))
                .unwrap_or_else(|| d.status().enabled),
        },
        ServiceId::Transept => match &sh.switcher {
            SwitcherLink::Here(s) => s.transept.status().enabled,
            SwitcherLink::There(r) => {
                enabled_in(&data.join(crate::switcher::transept::SETTINGS_FILE))
                    .unwrap_or_else(|| r.status().enabled)
            }
        },
        ServiceId::Codex => own_library(sh),
        ServiceId::Core => true,
    }
}

/// This server shows its own library.
fn own_library(sh: &Shared) -> bool {
    sh.codex().config.role == model::CodexRole::Host
}

/// Why service `id`, on or not, can't be switched.
fn locked(sh: &Shared, id: ServiceId, on: bool) -> Option<String> {
    let why = match id {
        ServiceId::Core => "The core always runs: the apps and the site need it",
        ServiceId::Screens if sh.services.starter.is_none() => {
            "This server runs as one program (--one-process): its screens can't be turned off"
        }
        ServiceId::Codex if !on => return None,
        ServiceId::Codex if sh.site.handle().is_some() => {
            "This is the site's server: the site's library is here"
        }
        ServiceId::Codex if !sh.site.has_member() => {
            "This server hasn't joined another server's site, so there is no other library to use"
        }
        _ => return None,
    };
    Some(why.into())
}

/// What stops with service `id`, used as `uses` say.
fn off_means(id: ServiceId, uses: &[ServiceUse]) -> String {
    let any = |k| uses.iter().any(|u| u.kind == k);
    let first = match (
        any(ServiceUseKind::Recording),
        any(ServiceUseKind::Streaming),
    ) {
        (true, true) => "The recording is finished and saved, the stream ends, and ",
        (true, false) => "The recording is finished and saved, and ",
        (false, true) => "The stream ends, and ",
        (false, false) => "",
    };
    let then = match id {
        ServiceId::Screens => "the screens go dark and their sound stops.",
        ServiceId::Cantor => "the room has no sound from this desk, nor the in-ear mixes.",
        ServiceId::Transept => "the livestream has no picture from this switcher.",
        ServiceId::Codex => {
            "this server shows the site's library; its own is kept, and comes back when this is turned on again."
        }
        ServiceId::Core => "the apps lose their connection to this server for a moment.",
    };
    let all = format!("{first}{then}");
    // (Its first letter.)
    let mut c = all.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// What the desk and the switcher do now.
#[derive(Default)]
struct AtWork {
    /// The desk's recording and its length (`None`: not known).
    desk: Option<(String, Option<f64>)>,
    soundcheck: Option<String>,
    switcher: Work,
    /// The switcher didn't say: a screen is recorded, streamed, as last heard.
    screens: (bool, bool),
}

impl AtWork {
    async fn ask(sh: &Arc<Shared>) -> AtWork {
        let desk = async {
            match &*sh.cantor {
                DeskLink::Here(c) => c.recording_now().map(|(n, s)| (n, Some(s))),
                DeskLink::There(d) if !d.is_there() => None,
                DeskLink::There(d) => match tokio::time::timeout(ASK, d.client().recording()).await
                {
                    Ok(Ok(r)) => r.map(|r| (r.name, Some(r.seconds))),
                    // (As last heard.)
                    _ => sh.cantor.is_recording().then(|| (String::new(), None)),
                },
            }
        };
        let switcher = async {
            match &sh.switcher {
                SwitcherLink::Here(s) => Some(s.work()),
                SwitcherLink::There(r) if !r.is_there() => None,
                SwitcherLink::There(r) => {
                    let asked = r.way().get::<Work>("/switcher/work");
                    tokio::time::timeout(ASK, asked).await.ok()?.ok()
                }
            }
        };
        let (desk, switcher) = tokio::join!(desk, switcher);
        let heard = sh.switcher.screens();
        AtWork {
            desk,
            soundcheck: sh.cantor.soundcheck(),
            screens: match &switcher {
                Some(_) => (false, false),
                None => (heard.recording, heard.streaming),
            },
            switcher: switcher.unwrap_or_default(),
        }
    }
}

fn of(kind: ServiceUseKind, text: impl Into<String>) -> ServiceUse {
    ServiceUse {
        kind,
        text: text.into(),
    }
}

/// `Recording “Sunday” for 42 minutes`.
fn takes(what: &str, name: &str, seconds: Option<f64>) -> String {
    let name = match name.trim() {
        "" => String::new(),
        n => format!(" “{n}”"),
    };
    let long = seconds.map_or(String::new(), |s| format!(" for {}", duration(s)));
    format!("{what}{name}{long}")
}

fn duration(seconds: f64) -> String {
    let minutes = (seconds.max(0.0) / 60.0) as u64;
    let of = |n: u64, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    match (minutes / 60, minutes % 60) {
        (0, 0) => "less than a minute".into(),
        (0, m) => of(m, "minute"),
        (h, 0) => of(h, "hour"),
        (h, m) => format!("{} {}", of(h, "hour"), of(m, "minute")),
    }
}

/// Who and what uses service `id`, which is on.
fn uses(sh: &Shared, id: ServiceId, work: &AtWork) -> Vec<ServiceUse> {
    use ServiceUseKind::*;
    let apps: BTreeSet<String> = (lock(&sh.services.now).apps.values())
        .filter(|a| a.uses(id))
        .map(|a| a.text())
        .collect();
    let mut all: Vec<ServiceUse> = apps.into_iter().map(|a| of(App, a)).collect();
    match id {
        ServiceId::Screens => {
            for item in crate::codex::server::live_items(sh) {
                let mut c = item.chars();
                let text = c
                    .next()
                    .map(|f| f.to_uppercase().chain(c).collect::<String>());
                all.push(of(
                    Live,
                    format!("{} on the screens", text.unwrap_or_default()),
                ));
            }
            let s = &work.switcher.screens;
            if let Some(r) = &s.recording
                && !matches!(r.state, GatewayState::Idle | GatewayState::Failed)
            {
                all.push(of(Recording, takes("Recording", &r.file, Some(r.seconds))));
            }
            for t in &s.streams {
                if !matches!(t.state, GatewayState::Idle | GatewayState::Failed) {
                    all.push(of(
                        Streaming,
                        takes("Streaming to", &t.name, Some(t.seconds)),
                    ));
                }
            }
            if work.screens.0 {
                all.push(of(Recording, "Recording a screen"));
            }
            if work.screens.1 {
                all.push(of(Streaming, "Streaming a screen"));
            }
        }
        ServiceId::Cantor => {
            if let Some((name, seconds)) = &work.desk {
                all.push(of(Recording, takes("Recording", name, *seconds)));
            }
            if let Some(name) = &work.soundcheck {
                all.push(of(Live, takes("Playing", name, None) + " for a soundcheck"));
            }
        }
        ServiceId::Transept => {
            let t = &work.switcher.transept;
            if let Some(r) = &t.recording
                && r.state != TranseptStreamState::Failed
            {
                let long = Some(r.duration_s as f64);
                all.push(of(Recording, takes("Recording", &r.file, long)));
            }
            for s in &t.streams {
                let long = Some(s.duration_s as f64);
                all.push(of(Streaming, takes("Streaming to", &s.name, long)));
            }
        }
        ServiceId::Codex => {
            for (_, b) in sh.codex_link.mirror_boxes() {
                if b.at.elapsed() < link::MIRROR_TTL {
                    all.push(of(Machine, format!("{} shows this library", b.name)));
                }
            }
        }
        ServiceId::Core => {}
    }
    all
}

fn in_use(id: ServiceId, uses: Vec<ServiceUse>, to: &str) -> ApiError {
    let live: Vec<String> = uses.into_iter().map(|u| u.text).collect();
    ApiError {
        live: Some(Box::new(live.clone())),
        ..ApiError::new(
            ErrorCode::LiveShow,
            format!(
                "{} is in use ({}): confirm to {to}",
                words(id).0,
                live.join(", ")
            ),
        )
    }
}

fn conflict(why: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Conflict, why)
}

/// Turns service `id` on or off. Within `wait` the answer is how it came out; a switch that
/// takes longer goes on, and the answer is how it is by then.
pub async fn set(
    sh: &Arc<Shared>,
    id: ServiceId,
    on: bool,
    confirm: bool,
    wait: Duration,
) -> Result<ServerServices, ApiError> {
    let before = now(sh).await;
    let Some(s) = before.services.iter().find(|s| s.id == id).cloned() else {
        return Err(ApiError::new(
            ErrorCode::Internal,
            "the services can't be read",
        ));
    };
    if s.enabled == on {
        return Ok(before);
    }
    if let Some(why) = s.locked {
        return Err(conflict(why));
    }
    if !on && !confirm && !s.uses.is_empty() {
        return Err(in_use(id, s.uses, "turn it off"));
    }
    let me = sh.clone();
    after(sh, wait, async move { switch(&me, id, on).await }).await
}

/// Restarts service `id`, as [`set`].
pub async fn restart(
    sh: &Arc<Shared>,
    id: ServiceId,
    confirm: bool,
    wait: Duration,
) -> Result<ServerServices, ApiError> {
    let before = now(sh).await;
    let Some(s) = before.services.iter().find(|s| s.id == id).cloned() else {
        return Err(ApiError::new(
            ErrorCode::Internal,
            "the services can't be read",
        ));
    };
    let one = sh.services.starter.is_none();
    match id {
        ServiceId::Codex => {
            return Err(conflict(
                "The library is part of the core: restart Core instead",
            ));
        }
        ServiceId::Core | ServiceId::Screens if one => {
            return Err(conflict(
                "This server runs as one program (--one-process): restart all of it",
            ));
        }
        _ if !s.enabled => return Err(conflict(format!("{} is turned off", s.name))),
        _ => {}
    }
    let mut uses = s.uses;
    if id == ServiceId::Transept && !one {
        // (Its program records and streams the screens too.)
        let screens = before.services.iter().find(|s| s.id == ServiceId::Screens);
        let too = screens.into_iter().flat_map(|s| &s.uses);
        let too = too.filter(|u| {
            matches!(
                u.kind,
                ServiceUseKind::Recording | ServiceUseKind::Streaming
            )
        });
        uses.extend(too.cloned());
    }
    if !confirm && !uses.is_empty() {
        return Err(in_use(id, uses, "restart it"));
    }
    let me = sh.clone();
    if id == ServiceId::Core {
        // (The answer first: this is the program that ends.)
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            core_anew(&me).await;
        });
        return Ok(before);
    }
    after(sh, wait, async move { anew(&me, id).await }).await
}

/// Does `work` to its end, and answers within `wait` how things are.
async fn after(
    sh: &Arc<Shared>,
    wait: Duration,
    work: impl Future<Output = Result<(), ApiError>> + Send + 'static,
) -> Result<ServerServices, ApiError> {
    let done = tokio::spawn(async move {
        let r = work.await;
        if let Err(e) = &r {
            tracing::warn!("a service couldn't be switched: {}", e.message);
        }
        r
    });
    match tokio::time::timeout(wait, done).await {
        Ok(Ok(Err(e))) => return Err(e),
        Ok(Err(e)) => return Err(ApiError::new(ErrorCode::Internal, e.to_string())),
        Ok(Ok(Ok(()))) | Err(_) => {}
    }
    Ok(now(sh).await)
}

/// The switch itself; it is on or off as told when it returns without an error.
async fn switch(sh: &Arc<Shared>, id: ServiceId, on: bool) -> Result<(), ApiError> {
    let s = &sh.services;
    let _turn = s.turn.lock().await;
    if is_on(sh, id) == on {
        return Ok(());
    }
    tracing::info!(
        "{} is turned {}",
        words(id).0,
        if on { "on" } else { "off" }
    );
    let turning = Turning::begin(s, id, if on { Doing::On } else { Doing::Off });
    match (id, on) {
        (ServiceId::Screens, true) => screens_back(sh).await?,
        (ServiceId::Screens, false) => screens_away(sh).await?,
        (ServiceId::Cantor, _) => cantor(sh, on).await?,
        (ServiceId::Transept, _) => transept(sh, on).await?,
        (ServiceId::Codex, _) => library(sh, on).await?,
        (ServiceId::Core, _) => {}
    }
    drop(turning);
    settled(sh, id).await;
    Ok(())
}

/// Waits a moment for service `id` to have started or stopped.
async fn settled(sh: &Arc<Shared>, id: ServiceId) {
    let moves = |s: &ServiceStatus| {
        s.id == id && matches!(s.state, ServiceState::Starting | ServiceState::Stopping)
    };
    for _ in 0..50 {
        if !statuses(sh).await.iter().any(moves) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Program `role` is there, turned on for this.
async fn comes(sh: &Arc<Shared>, role: ProgramRole) -> Result<(), ApiError> {
    sh.services.hold(role, true);
    let there = async {
        while !answers(sh, role) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(COMES, there).await.map_err(|_| {
        let all = programs::statuses(sh);
        let why = all.into_iter().find(|p| p.role == role);
        let why = why.and_then(|p| p.text);
        ApiError::new(
            ErrorCode::Unavailable,
            why.unwrap_or_else(|| "It doesn't start: the server's log says more".into()),
        )
    })
}

fn answers(sh: &Shared, role: ProgramRole) -> bool {
    match role {
        ProgramRole::Desk => match &*sh.cantor {
            DeskLink::Here(_) => true,
            DeskLink::There(d) => d.is_there(),
        },
        ProgramRole::Switcher => sh.switcher.there().is_none_or(|r| r.is_there()),
        ProgramRole::Display => sh.display.is_there(),
        ProgramRole::Control | ProgramRole::Node => true,
    }
}

/// Waits for program `role`, told to stop for good, to be gone.
async fn goes(sh: &Shared, role: ProgramRole) -> Result<(), ApiError> {
    let Some(mut programs) = sh.programs.clone() else {
        return Ok(());
    };
    let gone = programs.wait_for(|all| {
        (all.iter()).any(|e| e.status.role == role && e.status.state == ProgramState::Off)
    });
    match tokio::time::timeout(GOES, gone).await {
        Ok(Ok(_)) => Ok(()),
        _ => Err(ApiError::new(
            ErrorCode::Unavailable,
            "It is turned off, but hasn't stopped yet",
        )),
    }
}

async fn cantor(sh: &Arc<Shared>, on: bool) -> Result<(), ApiError> {
    let d = match &*sh.cantor {
        DeskLink::Here(c) => {
            let c = c.clone();
            return blocking(move || c.set_enabled(on, None).map(drop)).await;
        }
        DeskLink::There(d) => d.clone(),
    };
    if on {
        comes(sh, ProgramRole::Desk).await?;
        return d.client().set_enabled(true).await.map(drop);
    }
    if d.is_there() {
        match d.client().set_enabled(false).await {
            Ok(_) => {
                sh.services.reconcile();
                return goes(sh, ProgramRole::Desk).await;
            }
            Err(e) if e.code == ErrorCode::Unavailable => {
                tracing::warn!("the desk doesn't turn off by itself: {}", e.message);
            }
            Err(e) => return Err(e),
        }
    }
    stopped_then_off(sh, ProgramRole::Desk, crate::cantor::SETTINGS_FILE).await
}

/// Turns a service off whose program can't be asked to: it is stopped first, so that it can't
/// write its settings over.
async fn stopped_then_off(
    sh: &Arc<Shared>,
    role: ProgramRole,
    settings: &str,
) -> Result<(), ApiError> {
    sh.services.hold(role, false);
    goes(sh, role).await?;
    let file = sh.services.data.join(settings);
    blocking(move || keep_off(&file)).await
}

async fn transept(sh: &Arc<Shared>, on: bool) -> Result<(), ApiError> {
    let r = match &sh.switcher {
        SwitcherLink::Here(s) => {
            let s = s.clone();
            return blocking(move || s.set_enabled(on).map(drop)).await;
        }
        SwitcherLink::There(r) => r.clone(),
    };
    let set = |on: bool| {
        let way = r.way().clone();
        async move {
            let set = way.post::<TranseptStatus>("/switcher/enabled", &on, FINISHES);
            set.await.map(drop)
        }
    };
    if on {
        comes(sh, ProgramRole::Switcher).await?;
        return set(true).await;
    }
    let screens = screens_on(&sh.services.data);
    // (Right after a start, the core's or its own, it is there in a moment.)
    let there = async {
        while screens && !r.is_there() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let _ = tokio::time::timeout(BACK, there).await;
    if r.is_there() {
        match set(false).await {
            Ok(()) if screens => return Ok(()),
            Ok(()) => {
                sh.services.reconcile();
                return goes(sh, ProgramRole::Switcher).await;
            }
            Err(e) if !screens && e.code == ErrorCode::Unavailable => {
                tracing::warn!("the switcher doesn't turn off by itself: {}", e.message);
            }
            Err(e) => return Err(e),
        }
    } else if screens {
        // (The screens need it, so it is not stopped for this.)
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "The livestream switcher is just being started again: try it in a moment",
        ));
    }
    let settings = crate::switcher::transept::SETTINGS_FILE;
    stopped_then_off(sh, ProgramRole::Switcher, settings).await
}

async fn screens_away(sh: &Arc<Shared>) -> Result<(), ApiError> {
    let data = sh.services.data.clone();
    blocking(move || keep_screens(&data, false)).await?;
    if let Some(r) = sh.switcher.there()
        && r.is_there()
        && let Err(e) = r
            .way()
            .post::<()>("/switcher/stop-screens", &(), FINISHES)
            .await
    {
        tracing::warn!("the screens' recording and streams: {}", e.message);
    }
    // (Nothing is on them when they come back until somebody shows it.)
    if let Some(show) = sh.services.show.get().and_then(WeakShowHandle::upgrade) {
        let cleared = show.apply(Command::ClearAll);
        let _ = tokio::time::timeout(Duration::from_secs(5), cleared).await;
    }
    sh.display.set_off(true);
    sh.services.reconcile();
    goes(sh, ProgramRole::Display).await
}

async fn screens_back(sh: &Arc<Shared>) -> Result<(), ApiError> {
    let data = sh.services.data.clone();
    blocking(move || keep_screens(&data, true)).await?;
    sh.display.set_off(false);
    comes(sh, ProgramRole::Display).await
}

/// This box shows its own library, or the site's.
async fn library(sh: &Arc<Shared>, own: bool) -> Result<(), ApiError> {
    let me = sh.clone();
    blocking(move || me.mirror.set_follow(own)).await?;
    let shown = async {
        while own_library(sh) != own {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(LIBRARY, shown).await.map_err(|_| {
        ApiError::new(
            ErrorCode::Unavailable,
            "The site's server took it, but the library here hasn't changed yet",
        )
    })
}

/// Has the starter stop program `role` in order and start it again, and waits for the new one.
async fn program_anew(
    sh: &Shared,
    starter: &Starter,
    role: ProgramRole,
    limit: Duration,
) -> Result<(), ApiError> {
    let Some(mut programs) = sh.programs.clone() else {
        return Ok(());
    };
    let is = |p: &ProgramStatus| p.role == role;
    let was = programs::statuses(sh)
        .into_iter()
        .find(is)
        .and_then(|p| p.pid);
    (starter.restart)(role);
    let new = programs.wait_for(|all| {
        all.iter().any(|e| {
            is(&e.status) && e.status.state == ProgramState::Running && e.status.pid != was
        })
    });
    match tokio::time::timeout(limit, new).await {
        Ok(Ok(_)) => Ok(()),
        _ => Err(ApiError::new(
            ErrorCode::Unavailable,
            "It hasn't started again yet: the server's log says more",
        )),
    }
}

/// Restarts the core: the node program, then control (this one). The others go on, as when one
/// of these crashes.
async fn core_anew(sh: &Arc<Shared>) {
    let s = &sh.services;
    let Some(starter) = &s.starter else { return };
    // (No switch is cut short by it.)
    let _turn = s.turn.lock().await;
    let _turning = Turning::begin(s, ServiceId::Core, Doing::Restart);
    tracing::info!("the core is restarted");
    if let Err(e) = program_anew(sh, starter, ProgramRole::Node, NODE).await {
        tracing::warn!("the node program: {}", e.message);
    }
    (starter.restart)(ProgramRole::Control);
}

async fn anew(sh: &Arc<Shared>, id: ServiceId) -> Result<(), ApiError> {
    let s = &sh.services;
    let _turn = s.turn.lock().await;
    tracing::info!("{} is restarted", words(id).0);
    let turning = Turning::begin(s, id, Doing::Restart);
    match &s.starter {
        Some(starter) => program_anew(sh, starter, program_of(id), GOES + COMES).await?,
        None => match id {
            ServiceId::Cantor => {
                cantor(sh, false).await?;
                cantor(sh, true).await?;
            }
            _ => {
                if let SwitcherLink::Here(t) = &sh.switcher {
                    let t = t.clone();
                    let again = move || t.transept.restart(&t.transept.discovery()).map(drop);
                    blocking(again).await?;
                }
            }
        },
    }
    drop(turning);
    settled(sh, id).await;
    Ok(())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())))
}

/// `PUT /cantor`, `PUT /transept` (`{enabled, confirm?, …}`): the same switch, refused while in
/// use as [`set`] does. The request `req` goes to the service's program by `forward`, which is
/// started for it when it was off. `None`: it was off already, or is turned off without its
/// program; the caller says how it is.
pub async fn passed_on<F, Fut>(
    sh: &Arc<Shared>,
    id: ServiceId,
    req: Request,
    forward: F,
) -> Option<Response>
where
    F: FnOnce(Request) -> Fut,
    Fut: Future<Output = Response>,
{
    let refused = |e: ApiError| Some(vesper_core::http::Error(e).into_response());
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, 64 << 10)
        .await
        .unwrap_or_default();
    let asked = serde_json::from_slice::<Value>(&body).unwrap_or_default();
    let on = asked["enabled"].as_bool();
    if on == Some(false) && asked["confirm"] != true && is_on(sh, id) {
        let all = now(sh).await.services;
        let uses = all.into_iter().find(|s| s.id == id).map(|s| s.uses);
        if let Some(uses) = uses.filter(|u| !u.is_empty()) {
            return refused(in_use(id, uses, "turn it off"));
        }
    }
    let req = Request::from_parts(parts, body.into());
    let role = program_of(id);
    if on == Some(false) && !answers(sh, role) {
        return match switch(sh, id, false).await {
            Ok(()) => None,
            Err(e) => refused(e),
        };
    }
    let _turn = sh.services.turn.lock().await;
    let doing = match (on, is_on(sh, id)) {
        (Some(true), false) => Doing::On,
        (Some(false), true) => Doing::Off,
        // (Another setting of it, or a body the program itself refuses.)
        (_, false) if !answers(sh, role) => return refused(off(id)),
        _ => return Some(forward(req).await),
    };
    let _turning = Turning::begin(&sh.services, id, doing);
    if doing == Doing::On
        && let Err(e) = comes(sh, role).await
    {
        return refused(e);
    }
    Some(forward(req).await)
}

/// The refusal of anything asked of service `id` while it is off.
pub fn off(id: ServiceId) -> ApiError {
    conflict(format!(
        "{} is off on this server: turn it on first",
        words(id).0
    ))
}

// Another server's services, over the site's link.

/// The site's server asks one of its servers about its services, or switches one
/// ([`link::SERVICES`]).
pub async fn ask_other(
    sh: &Arc<Shared>,
    fingerprint: &str,
    ask: link::ServicesAsked,
) -> Result<ServerServices, ApiError> {
    let (me, fp) = (sh.clone(), fingerprint.to_owned());
    let r = blocking(move || me.codex_link.ask_box(&fp, link::SERVICES, &ask)).await;
    if let Ok(s) = &r {
        sh.services.other(fingerprint, Some(s));
    }
    r
}

impl Services {
    /// Answers the site's server ([`link::SERVICES`]; the caller checked that it is). Blocking.
    pub fn answer(&self, payload: &[u8]) -> Result<ServerServices, ApiError> {
        let asked: link::ServicesAsked = serde_json::from_slice(payload)
            .map_err(|e| ApiError::new(ErrorCode::BadRequest, e.to_string()))?;
        let sh = self.server()?;
        let limit = WAITS_FAR + ASK * 4;
        let done = self.run_blocking(async move { answer(&sh, asked).await }, limit);
        done.unwrap_or_else(|| {
            Err(ApiError::new(
                ErrorCode::Unavailable,
                "the server took too long to answer",
            ))
        })
    }
}

async fn answer(sh: &Arc<Shared>, asked: link::ServicesAsked) -> Result<ServerServices, ApiError> {
    use link::ServicesDo::*;
    if !matches!(asked.what, Tell) {
        let who = asked.by.as_deref().unwrap_or("an admin");
        tracing::info!(
            "services: {:?} from the site's server, by {who}",
            asked.what
        );
    }
    match asked.what {
        Tell => Ok(now(sh).await),
        Set {
            id: ServiceId::Codex,
            ..
        } => Err(conflict(
            "the site's server itself says which library a server shows",
        )),
        Set {
            id,
            enabled,
            confirm,
        } => set(sh, id, enabled, confirm, WAITS_FAR).await,
        Restart { id, confirm } => restart(sh, id, confirm, WAITS_FAR).await,
    }
}

/// On the site's server: which library server `fingerprint` shows, its own or the site's.
pub async fn set_other_library(
    sh: &Arc<Shared>,
    fingerprint: &str,
    own: bool,
    confirm: bool,
) -> Result<ServerServices, ApiError> {
    let tell = || link::ServicesAsked::new(link::ServicesDo::Tell, None);
    let codex = |s: &ServerServices| {
        s.services
            .iter()
            .find(|s| s.id == ServiceId::Codex)
            .cloned()
    };
    let before = ask_other(sh, fingerprint, tell()).await?;
    let Some(s) = codex(&before) else {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "it didn't say how its library is",
        ));
    };
    if s.enabled == own {
        return Ok(before);
    }
    if let Some(why) = s.locked {
        return Err(conflict(why));
    }
    if !own && !confirm && !s.uses.is_empty() {
        return Err(in_use(ServiceId::Codex, s.uses, "turn it off"));
    }
    let (me, fp) = (sh.clone(), fingerprint.to_owned());
    blocking(move || {
        crate::codex::site_codexes::set_own(&*me, &fp, own)?;
        crate::codex::writer::codex_changed(&*me, &[protocol::CodexPart::Status], None);
        Ok(())
    })
    .await?;
    // (The box takes it at once; until it has, the last answer says so.)
    let taken = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if let Ok(s) = ask_other(sh, fingerprint, tell()).await
                && codex(&s).is_some_and(|s| s.enabled == own)
            {
                return s;
            }
        }
    };
    match tokio::time::timeout(LIBRARY, taken).await {
        Ok(s) => Ok(s),
        Err(_) => Ok(sh.services.other(fingerprint, None).unwrap_or(before)),
    }
}

/// Checks the site's admin `password` for a change from this server's Launcher: the site's
/// server knows it. Blocking.
pub fn check_password(sh: &Shared, password: &str) -> Result<(), ApiError> {
    const WHO: &str = "the server machine's Launcher";
    if sh.site.has_member() && sh.site.handle().is_none() {
        return sh.mirror.check_admin_password(password);
    }
    sh.site.admin_password_is(WHO, password)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("machine")).unwrap();
        d
    }

    fn write(d: &tempfile::TempDir, file: &str, text: &str) {
        std::fs::write(d.path().join(file), text).unwrap();
    }

    const CANTOR: &str = crate::cantor::SETTINGS_FILE;
    const TRANSEPT: &str = crate::switcher::transept::SETTINGS_FILE;

    #[test]
    fn a_new_server_needs_no_desk_and_a_damaged_file_stops_nothing() {
        use ProgramRole::*;
        let d = data();
        assert_eq!(turned_off(d.path()), [Desk], "Cantor starts off");
        for f in [FILE, CANTOR, TRANSEPT] {
            write(&d, f, "{ not");
        }
        assert_eq!(turned_off(d.path()), []);
        write(&d, FILE, r#"{"off": "screens"}"#);
        write(&d, CANTOR, "[]");
        assert_eq!(turned_off(d.path()), []);
    }

    #[test]
    fn the_switcher_runs_while_transept_or_the_screens_are_on() {
        use ProgramRole::*;
        let d = data();
        write(&d, CANTOR, r#"{"enabled": true}"#);
        write(&d, TRANSEPT, r#"{"enabled": false}"#);
        assert_eq!(turned_off(d.path()), []);
        keep_screens(d.path(), false).unwrap();
        assert_eq!(turned_off(d.path()), [Display, Switcher]);
        write(&d, TRANSEPT, r#"{"enabled": true}"#);
        assert_eq!(turned_off(d.path()), [Display]);
        keep_screens(d.path(), true).unwrap();
        assert_eq!(turned_off(d.path()), []);
    }

    #[test]
    fn turning_off_keeps_every_other_setting() {
        let d = data();
        write(
            &d,
            CANTOR,
            r#"{"enabled": true, "block": 128, "desk": {"a": 1}}"#,
        );
        let file = d.path().join(CANTOR);
        keep_off(&file).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(v, json!({"enabled": false, "block": 128, "desk": {"a": 1}}));
    }

    #[test]
    fn how_a_service_does() {
        let program = |state, text: Option<&str>| ProgramStatus {
            role: ProgramRole::Desk,
            state,
            since: String::new(),
            pid: None,
            restarts: 0,
            ended: None,
            crashes: Vec::new(),
            starts_again_at: None,
            text: text.map(Into::into),
        };
        let does = |on, doing, p: &ProgramStatus, runs, problem: Option<&str>| {
            let problem = problem.map(str::to_owned);
            state(on, doing, Some(p), Inside { runs, problem })
        };
        let runs = program(ProgramState::Running, None);
        assert_eq!(
            does(true, None, &runs, true, None),
            (ServiceState::Running, None)
        );
        assert_eq!(
            does(true, None, &runs, false, None),
            (ServiceState::Starting, None)
        );
        let why = Some("no sound card".to_owned());
        assert_eq!(
            does(true, None, &runs, false, Some("no sound card")),
            (ServiceState::Down, why)
        );
        assert_eq!(
            does(false, None, &runs, false, None),
            (ServiceState::Off, None)
        );
        assert_eq!(
            does(false, Some(Doing::Off), &runs, true, None),
            (ServiceState::Stopping, None)
        );
        let crashed = program(ProgramState::Starting, Some("It crashed."));
        assert_eq!(
            does(true, None, &crashed, false, None),
            (ServiceState::Down, Some("It crashed.".into()))
        );
        let first = program(ProgramState::Starting, None);
        assert_eq!(
            does(true, None, &first, false, None).0,
            ServiceState::Starting
        );
    }

    #[test]
    fn an_app_is_named_with_its_computer() {
        let app = |says: Option<&str>, key: &str, computer: Option<&str>, local| App {
            says: says.map(Into::into),
            key: key.into(),
            computer: computer.map(Into::into),
            local,
        };
        let a = app(Some("Vesper Oriel"), "Vesper Oriel – Booth PC", None, false);
        assert_eq!(a.text(), "Oriel on Booth PC");
        assert!(a.uses(ServiceId::Screens) && !a.uses(ServiceId::Cantor));
        let a = app(Some("Vesper Cantor | Live"), "x", Some("Sound PC"), false);
        assert_eq!(a.text(), "Cantor | Live on Sound PC");
        assert!(a.uses(ServiceId::Cantor) && a.uses(ServiceId::Core));
        let a = app(Some("Vesper Transept"), "server machine", None, true);
        assert_eq!(a.text(), "Transept on this server");
    }

    #[test]
    fn what_is_in_use_reads_well() {
        assert_eq!(
            takes("Recording", "Sunday morning", Some(42.0 * 60.0)),
            "Recording “Sunday morning” for 42 minutes"
        );
        assert_eq!(duration(12.0), "less than a minute");
        assert_eq!(duration(3661.0), "1 hour 1 minute");
        assert_eq!(duration(7200.0), "2 hours");
        let rec = [of(ServiceUseKind::Recording, "Recording")];
        assert_eq!(
            off_means(ServiceId::Cantor, &rec),
            "The recording is finished and saved, and the room has no sound from this desk, nor the in-ear mixes."
        );
        assert!(off_means(ServiceId::Screens, &[]).starts_with("The screens"));
    }
}
