//! Vesper Transept, and recording and streaming the screens, as the server uses them, wherever they run ([`SwitcherLink`]): in this process
//! (`--one-process`, tests), or in the switcher program ([`crate::programs::switcher`]), which
//! this one follows ([`RemoteSwitcher`]).
//!
//! While the switcher program is away every question is answered at once: the engine doesn't
//! run, and why in plain words (its status's `problem`; every app is told with
//! `transeptChanged`). One that hangs is told to the starter, which starts it again.

use crate::display_link::Program;
use crate::programs::told::{SWITCHER_EVENTS, SwitcherTold};
use crate::programs::{self, remote::wait};
use crate::switcher::gateways::Busy;
use crate::switcher::{Service, streams, transept};
use crate::transept_host::TranseptHost;
use crate::{Shared, lock};
use protocol::{
    ApiError, NoticeLevel, ProgramRole, ServerMessage, TranseptInputSource, TranseptStatus,
    TranseptStreamsStatus, VerticalStatus,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, watch};
use vesper_core::way::{QUICK, Way};
use vesper_programs::local::{self, Heard};

/// How long the switcher may take to take restored settings (its engine stopped and started).
const RESTORE: Duration = Duration::from_secs(60);

/// ... to do a capture action (each stream or file may take a few seconds to be closed).
const CAPTURE: Duration = Duration::from_secs(60);

/// Why the engine doesn't run while its program is away.
const STARTS_AGAIN: &str = "the server's livestream switcher isn't running now; it is started again by itself, with its settings as they were";

/// The switcher of this server.
pub enum SwitcherLink {
    /// In this process.
    Here(Arc<Service>),
    /// In the switcher program.
    There(Arc<RemoteSwitcher>),
}

impl SwitcherLink {
    /// `program`'s, or one in this process with the settings in `data`, telling `events` what
    /// changes. (Within the runtime that does the work.)
    pub fn new(
        program: Option<Program>,
        data: &Path,
        events: &broadcast::Sender<Arc<ServerMessage>>,
    ) -> SwitcherLink {
        match program {
            Some(p) => SwitcherLink::There(RemoteSwitcher::new(p, data)),
            None => SwitcherLink::Here(Arc::new(Service::load(data, events.clone()))),
        }
    }

    /// The switcher in this process (`None`: it is a program of its own).
    pub fn here(&self) -> Option<&Arc<Service>> {
        match self {
            SwitcherLink::Here(s) => Some(s),
            SwitcherLink::There(_) => None,
        }
    }

    pub fn there(&self) -> Option<&Arc<RemoteSwitcher>> {
        match self {
            SwitcherLink::Here(_) => None,
            SwitcherLink::There(r) => Some(r),
        }
    }

    /// `server` is up: the switcher gets its host, and starts as its settings say; one in its
    /// own program is followed.
    pub(crate) fn start(&self, server: &Arc<Shared>, host: Arc<TranseptHost>) {
        match self {
            SwitcherLink::Here(s) => {
                s.start(host);
                if let Some(lender) = server.lender.get() {
                    let t = Arc::downgrade(&s.transept);
                    lender.captions(move |line| {
                        t.upgrade().map(|t| t.vesper_caption(line)).is_some()
                    });
                }
                let s = s.clone();
                tokio::task::spawn_blocking(move || {
                    let before = s.resume_screens();
                    s.start_saved(before, &s.transept.discovery());
                });
            }
            SwitcherLink::There(r) => r.bind(server, host),
        }
    }

    /// Transept's status, also while its program is away.
    pub fn transept_status(&self) -> TranseptStatus {
        match self {
            SwitcherLink::Here(s) => s.transept.status(),
            SwitcherLink::There(r) => r.status(),
        }
    }

    /// Runs a capture action of the show (Record / Stream). Blocking.
    pub fn capture(&self, op: &model::CaptureOperation) -> Result<(), ApiError> {
        match self {
            SwitcherLink::Here(s) => s.gateways.run(op),
            SwitcherLink::There(r) => {
                wait(&r.rt, r.way.post::<()>("/switcher/capture", op, CAPTURE))
            }
        }
    }

    /// Whether a Vesper screen is recorded or streamed (as last heard while the program is
    /// away: it goes on by itself).
    pub fn screens(&self) -> Busy {
        match self {
            SwitcherLink::Here(s) => *s.gateways.busy().borrow(),
            SwitcherLink::There(r) => lock(&r.known).screens,
        }
    }

    /// Transept streams or records (as last heard while its program is away: it goes on by
    /// itself).
    pub fn busy(&self) -> bool {
        match self {
            SwitcherLink::Here(s) => s.busy(),
            SwitcherLink::There(r) => lock(&r.known).streams.busy,
        }
    }

    /// What, in words.
    pub fn busy_with(&self) -> Option<String> {
        match self {
            SwitcherLink::Here(s) => s.streams.busy_with(),
            SwitcherLink::There(r) => {
                let k = lock(&r.known);
                let live = k.streams.streams.iter().map(|s| s.name.as_str());
                streams::busy_words(live, k.streams.recording.is_some())
            }
        }
    }

    /// Takes the settings a restore wrote. Blocking.
    pub fn reload_restored(&self) {
        match self {
            SwitcherLink::Here(s) => s.reload_restored(),
            SwitcherLink::There(r) => {
                if !r.is_there() {
                    if let Some(sh) = r.server.get().and_then(|(s, _)| s.upgrade()) {
                        // (It takes them as it starts.)
                        sh.services.look();
                    }
                    return;
                }
                let done = r.way.post::<()>("/switcher/reload-restored", &(), RESTORE);
                if let Err(e) = wait(&r.rt, done) {
                    tracing::warn!("Transept: the restored settings: {}", e.message);
                }
            }
        }
    }

    /// The collection's scenes or titles changed: the switcher takes them. (Off this thread: it
    /// may wait for the switcher's own change that wrote them.)
    pub fn documents_changed(&self) {
        let s = match self {
            SwitcherLink::Here(s) => s,
            SwitcherLink::There(r) => return r.changed.send_modify(|n| *n += 1),
        };
        let t = s.transept.clone();
        match Handle::try_current() {
            Ok(rt) => {
                rt.spawn_blocking(move || t.take_documents());
            }
            Err(_) => {
                std::thread::spawn(move || t.take_documents());
            }
        }
    }

    /// The server stops: a switcher in this process with it. (The switcher program is stopped
    /// by the starter.) Blocking.
    pub fn stop(&self) {
        if let SwitcherLink::Here(s) = self {
            s.shutdown(true);
        }
    }
}

/// The switcher in the switcher program.
pub struct RemoteSwitcher {
    way: Way,
    program: Program,
    rt: Handle,
    settings: PathBuf,
    server: OnceLock<(Weak<Shared>, Arc<TranseptHost>)>,
    /// Grows with what the switcher is to hear of ([`crate::programs::control`]).
    pub(crate) changed: watch::Sender<u64>,
    known: Mutex<Known>,
}

/// As last heard.
#[derive(Default)]
struct Known {
    /// The program answers.
    here: bool,
    status: Option<TranseptStatus>,
    streams: TranseptStreamsStatus,
    notices: BTreeMap<String, String>,
    screens: Busy,
    /// The statuses the apps were told last.
    sent: Option<TranseptStatus>,
    sent_streams: Option<TranseptStreamsStatus>,
    /// How often in a row it was there and said nothing.
    silent: u8,
}

impl RemoteSwitcher {
    /// The switcher program; `data`: the data folder. (Within the runtime that does the work.)
    /// Followed from [`RemoteSwitcher::bind`] on.
    fn new(program: Program, data: &Path) -> Arc<RemoteSwitcher> {
        Arc::new(RemoteSwitcher {
            way: programs::way(&program.client, "The livestream switcher"),
            program,
            rt: Handle::current(),
            settings: data.join(transept::SETTINGS_FILE),
            server: OnceLock::new(),
            changed: watch::Sender::new(0),
            known: Mutex::default(),
        })
    }

    /// The way to it, for the apps' requests.
    pub fn way(&self) -> &Way {
        &self.way
    }

    /// The program answers.
    pub fn is_there(&self) -> bool {
        lock(&self.known).here
    }

    /// Input `id` is a title, as last heard.
    pub fn is_title(&self, id: &str) -> bool {
        let k = lock(&self.known);
        let mut inputs = k.status.iter().flat_map(|s| &s.inputs);
        inputs.any(|i| {
            i.input.id == id && matches!(i.input.source, TranseptInputSource::Title { .. })
        })
    }

    /// Whether the app's socket numbered `id` is open.
    pub async fn socket_open(&self, id: &str) -> Result<bool, ApiError> {
        self.way.get(&format!("/switcher/sockets/{id}")).await
    }

    /// Closes it: its caller may no longer have it. `false`: none is open.
    pub async fn end_socket(&self, id: &str) -> Result<bool, ApiError> {
        let path = format!("/switcher/sockets/{id}/end");
        self.way.post(&path, &(), QUICK).await
    }

    /// The server as the switcher needs it.
    pub(crate) fn host(&self) -> Option<&Arc<TranseptHost>> {
        self.server.get().map(|(_, h)| h)
    }

    /// Follows the program, telling `server`'s apps what it says.
    fn bind(self: &Arc<Self>, server: &Arc<Shared>, host: Arc<TranseptHost>) {
        if self.server.set((Arc::downgrade(server), host)).is_err() {
            return;
        }
        let weak = Arc::downgrade(self);
        let program = self.program.client.clone();
        self.rt.spawn(program.follow(SWITCHER_EVENTS, move |h| {
            let Some(me) = weak.upgrade() else {
                return false;
            };
            me.heard(h);
            true
        }));
    }

    fn heard(&self, h: Heard) {
        let Some(sh) = self.server.get().and_then(|(s, _)| s.upgrade()) else {
            return;
        };
        match h {
            Heard::Event(v) => {
                lock(&self.known).silent = 0;
                match serde_json::from_value::<SwitcherTold>(v) {
                    Ok(t) => self.told(&sh, t),
                    Err(e) => tracing::warn!("the switcher program said something unknown: {e}"),
                }
            }
            Heard::Lost(why) => {
                tracing::debug!("the switcher program can't be heard: {why}");
                let stops = programs::stops(&sh, ProgramRole::Switcher);
                let hangs = {
                    let mut k = lock(&self.known);
                    k.here = false;
                    // (Silent, and then no answer to being asked again.)
                    let silent = [local::WENT_SILENT, local::NO_ANSWER].contains(&why.as_str());
                    k.silent = if silent { k.silent + 1 } else { 0 };
                    k.silent == 2
                };
                // (Stopped with the server: nothing to tell anybody.)
                if !stops {
                    self.tell(&sh);
                }
                if hangs && !stops {
                    tracing::error!("the switcher program doesn't answer any more");
                    (self.program.hangs)();
                }
            }
        }
    }

    fn told(&self, sh: &Shared, t: SwitcherTold) {
        match t {
            SwitcherTold::Now {
                status,
                streams,
                notices,
                screens,
            } => {
                {
                    let mut k = lock(&self.known);
                    k.here = true;
                    k.status = Some(*status);
                    k.streams = *streams;
                    k.screens = screens;
                }
                self.tell(sh);
                self.notices(sh, notices);
            }
            SwitcherTold::Said(m) => match *m {
                ServerMessage::TranseptChanged { transept } => {
                    lock(&self.known).status = Some(transept);
                    self.tell(sh);
                }
                ServerMessage::TranseptStreamsChanged { streams } => {
                    lock(&self.known).streams = streams;
                    self.tell(sh);
                }
                m => {
                    let _ = sh.events.send(Arc::new(m));
                }
            },
            SwitcherTold::Notices(n) => self.notices(sh, n),
            SwitcherTold::Screens(b) => lock(&self.known).screens = b,
        }
    }

    /// Tells the apps what is new for them.
    fn tell(&self, sh: &Shared) {
        sh.services.look();
        let (status, streams) = {
            let mut k = lock(&self.known);
            let (status, streams) = (self.status_of(&k), Self::streams_of(&k));
            let new = k.sent.as_ref() != Some(&status);
            let new_streams = k.sent_streams.as_ref() != Some(&streams);
            k.sent = Some(status.clone());
            k.sent_streams = Some(streams.clone());
            (new.then_some(status), new_streams.then_some(streams))
        };
        if let Some(transept) = status {
            let m = ServerMessage::TranseptChanged { transept };
            let _ = sh.events.send(Arc::new(m));
        }
        if let Some(streams) = streams {
            let m = ServerMessage::TranseptStreamsChanged { streams };
            let _ = sh.events.send(Arc::new(m));
        }
    }

    /// Tells people what of `now` is new, and takes back what isn't told any more.
    fn notices(&self, sh: &Shared, now: BTreeMap<String, String>) {
        let was = std::mem::replace(&mut lock(&self.known).notices, now.clone());
        for key in was.keys().filter(|k| !now.contains_key(*k)) {
            sh.drop_notice(key);
        }
        for (key, m) in now {
            if was.get(&key) != Some(&m) {
                sh.notice_keyed(NoticeLevel::Warning, m, Some(key));
            }
        }
    }

    /// The status, also while the program can't be asked.
    pub fn status(&self) -> TranseptStatus {
        self.status_of(&lock(&self.known))
    }

    /// The streams' status, also while the program can't be asked.
    pub fn streams_status(&self) -> TranseptStreamsStatus {
        Self::streams_of(&lock(&self.known))
    }

    fn status_of(&self, k: &Known) -> TranseptStatus {
        let last = k.status.clone().unwrap_or_default();
        if k.here && k.status.is_some() {
            return last;
        }
        // (Its settings: they may have changed since it ran.)
        let enabled = self.kept_on();
        TranseptStatus {
            enabled,
            running: false,
            problem: enabled.then(|| STARTS_AGAIN.to_owned()),
            waiting_for_node: false,
            program_name: None,
            program_published: false,
            multiview: Vec::new(),
            switcher: None,
            running_format: None,
            compositor: None,
            vertical: VerticalStatus {
                running: false,
                switcher: None,
                ..last.vertical
            },
            ..last
        }
    }

    fn streams_of(k: &Known) -> TranseptStreamsStatus {
        if k.here {
            return k.streams.clone();
        }
        TranseptStreamsStatus {
            streams: Vec::new(),
            recording: None,
            alerts: Vec::new(),
            busy: false,
            ..k.streams.clone()
        }
    }

    /// The setting as its file has it.
    fn kept_on(&self) -> bool {
        std::fs::read(&self.settings)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|v| v["enabled"] == true)
    }
}
