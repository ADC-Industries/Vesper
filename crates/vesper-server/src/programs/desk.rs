//! The desk program (`vesper --role desk`): Vesper Cantor's sound desk and nothing else. It
//! goes on sounding while the control program is away, and the other way round.
//!
//! | Route | |
//! |---|---|
//! | `… /api/v1/cantor…`, `/desk/…` | [`crate::cantor::serve`] |
//! | `GET /program/events` | [`DeskTold`] lines: the status, now and at each change |
//!
//! What the desk needs of the server ([`Host`]) comes over the private connection: the control
//! program's [`Facts`], kept as last heard while it is away (what a start needs of them also in
//! [`KEPT`]: a desk that starts before control is back starts as it did last), and calls with a
//! limit each, which say so while control is away. The machine's IDN Node and the desk's
//! membership of the site are this program's own; Vesper's sound comes over IDN
//! ([`super::sound`]).

use super::node::Numbered;
use super::remote::wait;
use super::sound::Lender;
use super::told::{CONTROL_FACTS, DESK_EVENTS, DeskTold, Facts, Item, OwnSite, Token, ask, tell};
use crate::cantor::api::Api;
use crate::cantor::serve::{self, DeskStatus};
use crate::cantor::{
    Cantor, Discovery, Host, LibraryItem, MEMBER_DIR, MEMBER_NAME, PhoneSite, ProgramSound,
    SiteToken, VoiceAdmin, voice,
};
use crate::lock;
use axum::Router;
use axum::extract::Request;
use axum::routing::get;
use idn_open_protocol::node::Node;
use idn_open_protocol::trust::{DeviceRole, Enrollment, EnrollmentConfig};
use protocol::{ApiError, CantorStatus, ErrorCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::watch;
use uuid::Uuid;
use vesper_programs::local::{CallError, Client, Heard};

/// What of the control program's facts a start without it takes, under the data folder.
pub const KEPT: &str = "machine/cantor-server.json";

/// This program's name at the machine's IDN Node.
const NODE_NAME: &str = "Vesper Cantor";

/// How long a start waits for the control program, then for the Node.
const START: Duration = Duration::from_secs(10);
/// How long the Node may take to say how it is.
const ASK_NODE: Duration = Duration::from_secs(2);
/// How long the control program may take for something it knows.
const ASK: Duration = Duration::from_secs(5);
/// ... for something the Site Manager or the disk is asked for.
const ASK_LONG: Duration = Duration::from_secs(20);
/// After a membership that couldn't be had, asked again no sooner than this.
const RETRY: Duration = Duration::from_secs(60);
/// How often the desk looks at what couldn't be done yet.
const LOOK: Duration = Duration::from_secs(5);

const AWAY: &str = "the server's control isn't running now; it is started again by itself";

/// The server, as the desk program sees it.
pub struct RemoteHost {
    control: Client,
    lender: Lender,
    node: Client,
    rt: Handle,
    data: PathBuf,
    /// As last heard, and whether the control program told them itself since the start.
    facts: watch::Sender<Facts>,
    heard: watch::Sender<bool>,
    /// Grows with everything told ([`DESK_EVENTS`]).
    changed: watch::Sender<u64>,
    notice: Mutex<Option<String>>,
    machine: Mutex<Machine>,
    member: Mutex<Member>,
}

/// The machine's IDN Node as last seen.
#[derive(Default)]
struct Machine {
    /// Which start of the node program the connection is to.
    node: Option<(Uuid, Arc<Node>)>,
    awaited: Option<bool>,
}

#[derive(Default)]
struct Member {
    /// The membership, and the Site Manager it is with.
    now: Option<(OwnSite, Arc<Enrollment>)>,
    retry_at: Option<Instant>,
}

impl RemoteHost {
    /// Follows the control program at `control` from now on.
    /// `display`: where Vesper's sound is lent.
    pub fn follow(
        control: Client,
        node: Client,
        display: Client,
        data: &Path,
        mdns: bool,
    ) -> Arc<RemoteHost> {
        let kept = std::fs::read(data.join(KEPT))
            .ok()
            .and_then(|b| serde_json::from_slice::<Facts>(&b).ok())
            .unwrap_or(Facts {
                mdns,
                ..Facts::default()
            });
        let me = Arc::new(RemoteHost {
            control: control.clone(),
            lender: Lender::new(display),
            node,
            rt: Handle::current(),
            data: data.to_path_buf(),
            facts: watch::Sender::new(kept),
            heard: watch::Sender::new(false),
            changed: watch::Sender::new(0),
            notice: Mutex::new(None),
            machine: Mutex::default(),
            member: Mutex::default(),
        });
        let weak = Arc::downgrade(&me);
        tokio::spawn(control.follow(CONTROL_FACTS, move |h| {
            let Some(me) = weak.upgrade() else {
                return false;
            };
            me.hear(h);
            true
        }));
        me
    }

    fn hear(&self, h: Heard) {
        match h {
            Heard::Event(v) => match serde_json::from_value::<Facts>(v) {
                Ok(f) => {
                    self.keep(&f);
                    self.facts.send_if_modified(|old| {
                        let new = *old != f;
                        *old = f;
                        new
                    });
                    if !self.heard.send_replace(true) {
                        tracing::info!("the control program is here");
                    }
                }
                Err(e) => tracing::warn!("the control program said something unknown: {e}"),
            },
            Heard::Lost(why) => {
                if self.heard.send_replace(false) {
                    tracing::warn!("the control program is gone ({why}): the desk goes on");
                }
            }
        }
    }

    /// Keeps what a start needs. (Never the key of IDN Voice's administrators.)
    fn keep(&self, f: &Facts) {
        let start = |f: &Facts| Facts {
            mdns: f.mdns,
            server: f.server.clone(),
            site: f.site.clone(),
            library_root: f.library_root.clone(),
            ..Facts::default()
        };
        let new = start(f);
        if *self.heard.borrow() && new == start(&self.facts.borrow()) {
            return;
        }
        let path = self.data.join(KEPT);
        let written = serde_json::to_vec_pretty(&new)
            .map_err(anyhow::Error::from)
            .and_then(|b| Ok(vesper_core::fs::write_atomic(&path, &b)?));
        if let Err(e) = written {
            tracing::warn!("{} can't be written: {e:#}", path.display());
        }
    }

    /// Waits for the control program's word and the machine's Node, each for a while: a desk
    /// started with both has everything at once. It starts without them all the same.
    async fn ready(self: &Arc<Self>) {
        let mut heard = self.heard.subscribe();
        let there = tokio::time::timeout(START, heard.wait_for(|h| *h)).await;
        if !matches!(there, Ok(Ok(_))) {
            tracing::warn!("the control program isn't there yet: the desk starts as it did last");
        }
        let end = Instant::now() + START;
        loop {
            let me = self.clone();
            let d = tokio::task::spawn_blocking(move || me.discovery()).await;
            if d.is_ok_and(|d| d.node.is_some() || !d.node_awaited) {
                return;
            }
            if Instant::now() >= end {
                return tracing::warn!("this machine's IDN Node isn't there yet");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn tell(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    /// The Node, connected to by this program itself, and whether there is to be one.
    /// Blocking.
    fn machine_node(&self) -> (Option<Arc<Node>>, bool) {
        if std::env::var("IDN_NODE").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
            return (None, false);
        }
        let now = wait(&self.rt, self.node.call("/node/state", None, ASK_NODE))
            .ok()
            .and_then(|v| serde_json::from_value::<Numbered>(v).ok());
        let mut m = lock(&self.machine);
        if let Some(now) = now {
            m.awaited = Some(now.state.awaited);
            let connected = m.node.as_ref().is_some_and(|(run, _)| *run == now.run);
            if let Some(ep) = now.state.endpoint.filter(|_| !connected) {
                match Node::connect_to(&ep, NODE_NAME) {
                    Ok(n) => m.node = Some((now.run, Arc::new(n))),
                    Err(e) => {
                        tracing::debug!("the IDN Node at {ep}: {e}");
                        m.node = None;
                    }
                }
            } else if !connected {
                m.node = None;
            }
        }
        // (Until the Node said otherwise there is to be one: nothing goes out unencrypted.)
        (
            m.node.as_ref().map(|(_, n)| n.clone()),
            m.awaited.unwrap_or(true),
        )
    }

    /// Asks the control program. Blocking.
    fn ask<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
        limit: Duration,
    ) -> Result<T, String> {
        match wait(&self.rt, self.control.call(path, Some(&json!(body)), limit)) {
            Ok(v) => serde_json::from_value(v).map_err(|e| e.to_string()),
            Err(CallError::Refused(r)) => Err(r.text),
            Err(CallError::Away(_)) => Err(AWAY.into()),
        }
    }

    /// The desk's own membership in `site`, kept in its folder; the control program, which
    /// runs the Site Manager, makes the folder a member first (one that is stays as it is).
    fn join(&self, site: &OwnSite) -> Result<Arc<Enrollment>, String> {
        let dir = self.data.join("machine").join(MEMBER_DIR);
        if let Err(e) = self.ask::<Value>(ask::JOIN, &(), ASK_LONG)
            && !(e == AWAY && dir.is_dir())
        {
            return Err(e);
        }
        let e = Enrollment::start(EnrollmentConfig {
            discovery_server: format!("127.0.0.1:{}", site.discovery_port),
            state_dir: dir,
            name: MEMBER_NAME.into(),
            role: DeviceRole::App,
            passphrase: None,
        })
        .map_err(|e| e.to_string())?;
        if e.creds().is_none() {
            e.close();
            return Err("its folder holds no membership".into());
        }
        Ok(e)
    }
}

impl Host for RemoteHost {
    fn discovery(&self) -> Discovery {
        let (node, node_awaited) = self.machine_node();
        let f = self.facts.borrow();
        Discovery {
            mdns: f.mdns,
            server: f.server.clone(),
            node,
            node_awaited,
        }
    }

    fn program_sound(&self) -> Option<Box<dyn ProgramSound>> {
        Some(Box::new(self.lender.sound()))
    }

    fn status_changed(&self, _: CantorStatus) {
        // (Read anew for each who listens.)
        self.tell();
    }

    fn notice(&self, message: Option<String>) {
        *lock(&self.notice) = message;
        self.tell();
    }

    fn follow_membership(&self, on: bool) {
        let site = self.facts.borrow().site.clone().filter(|_| on);
        let mut m = lock(&self.member);
        if m.now.as_ref().map(|(s, _)| s) == site.as_ref() {
            return;
        }
        if site.is_some() && m.retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        // One enrollment per identity folder: the one before goes first.
        if let Some((_, e)) = m.now.take() {
            e.close();
        }
        m.retry_at = None;
        if let Some(site) = site {
            match self.join(&site) {
                Ok(e) => {
                    tracing::info!(site = %site.id, fingerprint = %e.fingerprint(), "the desk is a member of this server's site");
                    m.now = Some((site, e));
                }
                Err(e) => {
                    tracing::warn!(
                        "the desk couldn't join this server's site (tried again in a minute): {e}"
                    );
                    m.retry_at = Some(Instant::now() + RETRY);
                }
            }
        }
        drop(m);
        self.tell();
    }

    fn leave_membership(&self) {
        if let Some((_, e)) = lock(&self.member).now.take() {
            e.close();
        }
    }

    fn membership(&self) -> Option<Arc<Enrollment>> {
        lock(&self.member).now.as_ref().map(|(_, e)| e.clone())
    }

    fn voice_admin(&self) -> Option<VoiceAdmin> {
        self.facts.borrow().voice.clone()
    }

    fn phone_site(&self) -> Option<PhoneSite> {
        self.facts.borrow().phones.clone()
    }

    fn issue_token(
        &self,
        user: &str,
        engine: &str,
        scope: &str,
        life: Duration,
    ) -> Result<SiteToken, ApiError> {
        let t = Token {
            user: user.into(),
            engine: engine.into(),
            scope: scope.into(),
            life_s: life.as_secs(),
        };
        self.ask::<Result<SiteToken, ApiError>>(ask::TOKEN, &t, ASK)
            .unwrap_or_else(|e| {
                Err(ApiError::new(
                    ErrorCode::Unavailable,
                    format!("no token: {e}"),
                ))
            })
    }

    fn withdraw_tokens(&self, user: &str) -> Result<(), String> {
        self.ask(ask::WITHDRAW, &user, ASK)
    }

    fn library_root(&self) -> Option<PathBuf> {
        self.facts.borrow().library_root.clone()
    }

    fn library_items(&self, paths: &[String]) -> Option<Vec<Option<LibraryItem>>> {
        self.ask(ask::ITEMS, &paths, ASK).ok().flatten()
    }

    fn library_rescan(&self) -> bool {
        self.ask(ask::RESCAN, &(), ASK_LONG).unwrap_or(false)
    }

    fn library_set_title(&self, id: &str, title: &str) -> Result<(), String> {
        let (id, text) = (id.into(), title.into());
        self.ask(ask::TITLE, &Item { id, text }, ASK_LONG)
    }

    fn library_delete(&self, id: &str, by: &str) -> Result<(), String> {
        let (id, text) = (id.into(), by.into());
        self.ask(ask::DELETE, &Item { id, text }, ASK_LONG)
    }
}

/// The desk with its host, as this program runs it.
pub struct DeskService {
    cantor: Arc<Cantor>,
    host: Arc<RemoteHost>,
    api: Api,
    stop: watch::Sender<bool>,
}

impl DeskService {
    /// The desk kept in `data`, not started. `phones`: the in-ear phones' port; `ping`: how
    /// often the apps' sockets are.
    pub fn new(host: Arc<RemoteHost>, data: &Path, phones: u16, ping: Duration) -> DeskService {
        let cantor = Arc::new(Cantor::load(data, phones));
        cantor.set_host(host.clone());
        let stop = watch::Sender::new(false);
        let api = Api::new(cantor.clone(), stop.subscribe(), ping);
        DeskService {
            cantor,
            host,
            api,
            stop,
        }
    }

    /// The routes, for the private connection.
    pub fn routes(&self) -> Router {
        let (cantor, host) = (self.cantor.clone(), self.host.clone());
        let events = move |req: Request| {
            let (cantor, host) = (cantor.clone(), host.clone());
            let changed = host.changed.subscribe();
            std::future::ready(tell(req, changed, move || {
                Some(DeskTold {
                    desk: DeskStatus::of(&cantor),
                    notice: lock(&host.notice).clone(),
                    member: host.membership().map(|e| e.fingerprint()),
                })
            }))
        };
        serve::routes(&self.api).route(DESK_EVENTS, get(events))
    }

    /// Starts the desk as its setting says, and looks after it for good.
    pub async fn run(&self) {
        self.host.ready().await;
        let mut facts = self.host.facts.subscribe();
        facts.mark_unchanged();
        // Recordings into the media library from the start.
        self.on_desk(|c, _| {
            c.follow_library();
            c.start_saved();
            c.follow_site();
        })
        .await;
        voice::start(&self.cantor, self.stop.subscribe());
        loop {
            tokio::select! {
                r = facts.changed() => if r.is_err() { return },
                _ = tokio::time::sleep(LOOK) => {}
            }
            facts.mark_unchanged();
            self.on_desk(|c, _| {
                c.follow_library();
                c.follow_site();
                if c.looks_again() {
                    c.look_again();
                }
            })
            .await;
        }
    }

    async fn on_desk(&self, f: impl FnOnce(&Arc<Cantor>, &RemoteHost) + Send + 'static) {
        let (c, h) = (self.cantor.clone(), self.host.clone());
        if let Err(e) = tokio::task::spawn_blocking(move || f(&c, &h)).await {
            tracing::warn!("Cantor: {e}");
        }
    }

    /// Stops the desk: a recording is finished, its settings saved, the apps' sockets closed.
    pub async fn stop(&self) {
        self.stop.send_replace(true);
        self.on_desk(|c, _| c.stop()).await;
    }
}
