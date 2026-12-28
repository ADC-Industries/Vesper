//! Vesper Cantor's desk as the server uses it, wherever it runs ([`DeskLink`]): in this process
//! (`--one-process`, tests), or in the desk program ([`crate::programs::desk`]), which this one
//! follows ([`RemoteDesk`]).
//!
//! While the desk program is away every question is answered at once: the desk doesn't run, and
//! why in plain words (its status's `problem`; every app is told with `cantorChanged`). No call
//! waits longer than its limit. Unless said otherwise the calls here block.

use crate::cantor::client::{Client, RemoteTap};
use crate::cantor::markers::ShowCue;
use crate::cantor::serve::DeskStatus;
use crate::cantor::stream::BusTap;
use crate::cantor::{Cantor, SETTINGS_FILE, alerts};
use crate::programs::remote::wait;
use crate::programs::told::{DESK_EVENTS, DeskTold};
use crate::{Shared, lock};
use axum::http::HeaderMap;
use protocol::{
    ApiError, CantorStatus, NoticeLevel, PatchTranseptSoundLevel, ProgramRole, ProgramState,
    ServerMessage, TranseptCantorMix,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use vesper_programs::local::{self, Heard};

/// How long the desk may take for what Transept's sound asks it several times a second.
const OFTEN: Duration = Duration::from_millis(300);

/// Why the desk doesn't run while its program is away.
const STARTS_AGAIN: &str = "the server's sound desk isn't running now; it is started again by itself, with its settings as they were";

/// The desk of this server.
pub enum DeskLink {
    /// In this process.
    Here(Arc<Cantor>),
    /// In the desk program.
    There(Arc<RemoteDesk>),
}

impl DeskLink {
    /// The desk in this process (`None`: it is a program of its own).
    pub fn here(&self) -> Option<&Arc<Cantor>> {
        match self {
            DeskLink::Here(c) => Some(c),
            DeskLink::There(_) => None,
        }
    }

    /// The desk runs.
    pub fn running(&self) -> bool {
        match self {
            DeskLink::Here(c) => c.running(),
            DeskLink::There(d) => d.told().is_some_and(|t| t.desk.running),
        }
    }

    /// The desk's version: grows with every change of it.
    pub fn desk_version(&self) -> u64 {
        match self {
            DeskLink::Here(c) => c.desk_version(),
            DeskLink::There(d) => d.told().map_or(0, |t| t.desk.version),
        }
    }

    /// A show cue may give the desk's recording a marker now.
    pub fn auto_markers_wanted(&self) -> bool {
        match self {
            DeskLink::Here(c) => c.auto_markers_wanted(),
            DeskLink::There(d) => d.told().is_some_and(|t| t.desk.auto_markers),
        }
    }

    /// The show's cue, which happened at `at`.
    pub fn show_cue(&self, cue: &ShowCue, at: Instant) {
        match self {
            DeskLink::Here(c) => c.show_cue(cue, at),
            DeskLink::There(d) => {
                if let Err(e) = wait(&d.rt, d.client.show_cue(cue.clone(), at)) {
                    tracing::warn!("Cantor: no automatic marker for the cue: {}", e.message);
                }
            }
        }
    }

    /// Takes the settings a restore wrote.
    pub fn reload_restored(&self) {
        match self {
            DeskLink::Here(c) => c.reload_restored(),
            DeskLink::There(d) => {
                // (A desk that is away takes them as it starts.)
                if let Err(e) = wait(&d.rt, d.client.reload_restored()) {
                    tracing::warn!("Cantor: the restored settings: {}", e.message);
                }
            }
        }
    }

    /// The stream mix strip.
    pub fn stream_view(&self, bus: &str) -> Option<TranseptCantorMix> {
        match self {
            DeskLink::Here(c) => c.stream_view(bus),
            DeskLink::There(d) => wait(&d.rt, d.client.stream_view(bus)).ok().flatten(),
        }
    }

    /// A move on it.
    pub fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError> {
        match self {
            DeskLink::Here(c) => c.stream_level(id, patch),
            DeskLink::There(d) => wait(&d.rt, d.client.stream_level(id, patch)),
        }
    }

    /// Each desk channel's peak and RMS after its fader (none while the desk doesn't say in
    /// time).
    pub fn stream_meters(&self) -> Vec<(String, f64, f64)> {
        match self {
            DeskLink::Here(c) => c.stream_meters(),
            DeskLink::There(d) => wait(&d.rt, async {
                tokio::time::timeout(OFTEN, d.client.stream_meters()).await
            })
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        }
    }

    /// The outputs carrying each of `buses` (`None`: not all are).
    pub fn bus_outputs(&self, buses: &[String]) -> Option<Vec<[usize; 2]>> {
        match self {
            DeskLink::Here(c) => c.bus_outputs(buses),
            DeskLink::There(d) => wait(&d.rt, d.client.bus_outputs(buses)).ok().flatten(),
        }
    }

    /// The desk's `buses` as sound: `f` gets each block. From the desk program it comes over
    /// IDN's same-machine path.
    pub fn tap_buses(
        &self,
        buses: &[String],
        f: impl Fn(&[[&[f32]; 2]], u32) + Send + Sync + 'static,
    ) -> Result<DeskTap, ApiError> {
        match self {
            DeskLink::Here(c) => c.tap_buses(buses, f).map(DeskTap::Here),
            DeskLink::There(d) => {
                // (The desk's sound is encrypted with the machine's Node, when it has one.)
                let secure = d
                    .server()
                    .and_then(|sh| sh.mosaic.machine_node())
                    .map(|n| n.secure_config());
                wait(&d.rt, d.client.tap_buses(buses, secure, f))
                    .map(|t| DeskTap::There(t, d.rt.clone()))
            }
        }
    }

    /// The server stops: a desk in this process with it. (The desk program is stopped by the
    /// starter.)
    pub fn stop(&self) {
        if let DeskLink::Here(c) = self {
            c.stop();
        }
    }
}

/// The desk's buses tapped ([`DeskLink::tap_buses`]); dropped, it stops.
pub enum DeskTap {
    Here(BusTap),
    There(RemoteTap, Handle),
}

impl DeskTap {
    /// The desk's sound still comes; else let go of it and tap again.
    pub fn alive(&self) -> bool {
        match self {
            DeskTap::Here(t) => t.alive(),
            DeskTap::There(t, _) => t.alive(),
        }
    }

    pub fn buses(&self) -> &[String] {
        match self {
            DeskTap::Here(t) => &t.buses,
            DeskTap::There(t, _) => &t.buses,
        }
    }

    pub fn outputs(&self) -> &Vec<[usize; 2]> {
        match self {
            DeskTap::Here(t) => &t.outputs,
            DeskTap::There(t, _) => &t.outputs,
        }
    }

    /// Stops it and frees the outputs patched for it.
    pub fn release(self) {
        match self {
            DeskTap::Here(t) => t.release(),
            DeskTap::There(t, rt) => {
                // (A desk that is gone took them with it.)
                let _ = wait(&rt, t.release());
            }
        }
    }
}

/// The desk in the desk program.
pub struct RemoteDesk {
    client: Client,
    programs: local::Client,
    rt: Handle,
    settings: PathBuf,
    server: OnceLock<Weak<Shared>>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// The desk program answers.
    here: bool,
    told: Option<DeskTold>,
    /// The status the apps were told last.
    sent: Option<CantorStatus>,
    notice: Option<String>,
}

impl RemoteDesk {
    /// The desk program at `programs`; `data`: the data folder. (Within the runtime that does
    /// the work.) Followed from [`RemoteDesk::bind`] on.
    pub fn new(programs: local::Client, data: &Path) -> Arc<RemoteDesk> {
        let (name, key) = programs.key();
        let to = programs.clone();
        let connect = move || {
            let to = to.clone();
            async move { to.connect().await.map_err(std::io::Error::from) }
        };
        Arc::new(RemoteDesk {
            client: Client::new(connect, HeaderMap::from_iter([(name, key)])),
            programs,
            rt: Handle::current(),
            settings: data.join(SETTINGS_FILE),
            server: OnceLock::new(),
            known: Mutex::default(),
        })
    }

    /// The way to the desk, for the apps' requests.
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The desk program answers.
    pub fn is_there(&self) -> bool {
        lock(&self.known).here
    }

    /// Follows the desk program, telling `server`'s apps what it says.
    pub fn bind(self: &Arc<Self>, server: &Arc<Shared>) {
        if self.server.set(Arc::downgrade(server)).is_err() {
            return;
        }
        let weak = Arc::downgrade(self);
        let programs = self.programs.clone();
        self.rt.spawn(programs.follow(DESK_EVENTS, move |h| {
            let Some(me) = weak.upgrade() else {
                return false;
            };
            me.heard(h);
            true
        }));
    }

    fn server(&self) -> Option<Arc<Shared>> {
        self.server.get().and_then(Weak::upgrade)
    }

    /// What the desk program said last, while it is there.
    fn told(&self) -> Option<DeskTold> {
        let k = lock(&self.known);
        k.told.clone().filter(|_| k.here)
    }

    fn heard(&self, h: Heard) {
        let Some(sh) = self.server() else { return };
        let told = match h {
            Heard::Event(v) => match serde_json::from_value::<DeskTold>(v) {
                Ok(t) => Some(t),
                Err(e) => return tracing::warn!("the desk program said something unknown: {e}"),
            },
            Heard::Lost(why) => {
                tracing::debug!("the desk program can't be heard: {why}");
                None
            }
        };
        if told.is_none() && stopping(&sh) {
            // (The desk stops first: nothing to tell anybody.)
            lock(&self.known).here = false;
            return;
        }
        if let Some(fp) = told.as_ref().and_then(|t| t.member.as_deref()) {
            sh.site.note_own_service(fp);
        }
        let (status, notice) = {
            let mut k = lock(&self.known);
            k.here = told.is_some();
            // (A notice stays while the desk is away: what it says still holds.)
            let notice = told
                .as_ref()
                .filter(|t| t.notice != k.notice)
                .map(|t| t.notice.clone());
            if let Some(n) = &notice {
                k.notice.clone_from(n);
            }
            if told.is_some() {
                k.told = told;
            }
            let status = match &k.told {
                Some(t) if k.here => t.desk.status.clone(),
                _ => self.away(&k),
            };
            let new = k.sent.as_ref() != Some(&status);
            k.sent = Some(status.clone());
            (new.then_some(status), notice)
        };
        if let Some(cantor) = status {
            let _ = sh
                .events
                .send(Arc::new(ServerMessage::CantorChanged { cantor }));
        }
        let key = alerts::NOTICE_KEY;
        match notice {
            Some(Some(m)) => sh.notice_keyed(NoticeLevel::Error, m, Some(key.into())),
            Some(None) => sh.drop_notice(key),
            None => {}
        }
    }

    /// The status while the desk program can't be asked.
    pub fn away_status(&self) -> CantorStatus {
        self.away(&lock(&self.known))
    }

    fn away(&self, k: &Known) -> CantorStatus {
        let DeskStatus { status, .. } = k.told.clone().map(|t| t.desk).unwrap_or_else(|| {
            let kept = std::fs::read(&self.settings)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
            DeskStatus {
                status: CantorStatus {
                    enabled: kept.is_some_and(|v| v["enabled"] == true),
                    ..CantorStatus::default()
                },
                ..DeskStatus::default()
            }
        });
        CantorStatus {
            running: false,
            version: 0,
            problem: status.enabled.then(|| STARTS_AGAIN.to_owned()),
            talker: false,
            feedback: Vec::new(),
            osc: None,
            behind: None,
            problems: Vec::new(),
            ..status
        }
    }
}

/// The server is being stopped, the desk with it.
fn stopping(sh: &Shared) -> bool {
    crate::programs::statuses(sh)
        .iter()
        .any(|p| p.role == ProgramRole::Desk && p.state == ProgramState::Stopping)
}
