//! Vesper Cantor's desk as the server uses it, wherever it runs ([`DeskLink`]): in this process
//! (`--one-process`, tests), or in the desk program ([`crate::programs::desk`]), which this one
//! follows ([`RemoteDesk`]).
//!
//! While the desk program is away every question is answered at once: the desk doesn't run, and
//! why in plain words (its status's `problem`; every app is told with `cantorChanged`). No call
//! waits longer than its limit. Unless said otherwise the calls here block.

use crate::cantor::client::Client;
use crate::cantor::markers::ShowCue;
use crate::cantor::serve::DeskStatus;
use crate::cantor::voice::PhoneOnDesk;
use crate::cantor::{Cantor, SETTINGS_FILE, alerts};
use crate::programs::told::{DESK_EVENTS, DeskTold};
use crate::programs::{self, remote::wait};
use crate::{Shared, lock};
use protocol::{
    ApiError, CantorStatus, ErrorCode, NoticeLevel, PhoneDesk, ProgramRole, ServerMessage,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;
use tokio::runtime::Handle;
use vesper_programs::local::{self, Heard};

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

    /// A show cue may give the desk's recording a marker now.
    pub fn auto_markers_wanted(&self) -> bool {
        match self {
            DeskLink::Here(c) => c.auto_markers_wanted(),
            DeskLink::There(d) => d.told().is_some_and(|t| t.desk.auto_markers),
        }
    }

    /// The desk records (as last heard while its program is away: one that crashed records on
    /// as it starts again).
    pub fn is_recording(&self) -> bool {
        match self {
            DeskLink::Here(c) => c.is_recording(),
            DeskLink::There(d) => (lock(&d.known).told.as_ref()).is_some_and(|t| t.desk.recording),
        }
    }

    /// The recording the desk's soundcheck plays now.
    pub fn soundcheck(&self) -> Option<String> {
        match self {
            DeskLink::Here(c) => c.soundcheck(),
            DeskLink::There(d) => (lock(&d.known).told.as_ref())?.desk.soundcheck.clone(),
        }
    }

    /// The site's phones the desk gives a mix or hears now (`None`: the desk doesn't run).
    pub fn phones(&self) -> Option<Vec<PhoneOnDesk>> {
        match self {
            DeskLink::Here(c) => c.voice_phones(),
            DeskLink::There(d) => d.told()?.desk.phones,
        }
    }

    /// What the desk gives phone `id` of the site now, which reached this server at `host`:
    /// nothing while it doesn't run or can't be asked.
    pub async fn phone(&self, id: &str, host: &str) -> PhoneDesk {
        let r = match self {
            DeskLink::Here(c) => {
                let (c, id, host) = (c.clone(), id.to_owned(), host.to_owned());
                tokio::task::spawn_blocking(move || c.voice_phone(&id, &host))
                    .await
                    .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())))
            }
            DeskLink::There(d) if !d.is_there() => return PhoneDesk::default(),
            DeskLink::There(d) => d.client.phone(id, host).await,
        };
        r.unwrap_or_else(|e| {
            tracing::warn!(phone = %id, "the desk gave a phone nothing: {}", e.message);
            PhoneDesk::default()
        })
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
                if !d.is_there() {
                    if let Some(sh) = d.server() {
                        // (It runs again if they turn it on.)
                        sh.services.look();
                    }
                    return;
                }
                if let Err(e) = wait(&d.rt, d.client.reload_restored()) {
                    tracing::warn!("Cantor: the restored settings: {}", e.message);
                }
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
        Arc::new(RemoteDesk {
            client: programs::desk_client(&programs),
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
        sh.services.look();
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
        if told.is_none() && programs::stops(&sh, ProgramRole::Desk) {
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

    /// The status, also while the desk program can't be asked.
    pub fn status(&self) -> CantorStatus {
        let k = lock(&self.known);
        match &k.told {
            Some(t) if k.here => t.desk.status.clone(),
            _ => self.away(&k),
        }
    }

    /// The status while the desk program can't be asked.
    pub fn away_status(&self) -> CantorStatus {
        self.away(&lock(&self.known))
    }

    fn away(&self, k: &Known) -> CantorStatus {
        let DeskStatus { status, .. } = k.told.clone().map(|t| t.desk).unwrap_or_default();
        // (Its settings: they may have changed since it ran.)
        let kept = std::fs::read(&self.settings)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        let enabled = kept.is_some_and(|v| v["enabled"] == true);
        CantorStatus {
            enabled,
            running: false,
            version: 0,
            problem: enabled.then(|| STARTS_AGAIN.to_owned()),
            talker: false,
            feedback: Vec::new(),
            osc: None,
            behind: None,
            problems: Vec::new(),
            ..status
        }
    }
}
