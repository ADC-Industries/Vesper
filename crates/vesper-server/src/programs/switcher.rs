//! The switcher program (`vesper --role switcher`): Vesper Transept, the livestream switcher,
//! with its streams and its recording, and recording and streaming Vesper's screens, and nothing else. It goes on while the control program,
//! the display, the desk or the node program is away.
//!
//! | Route | |
//! |---|---|
//! | `… /api/v1/transept…`, `…/streaming…`, `…/recording/…`, `/switcher/…` | [`crate::switcher::serve`] |
//! | `GET /program/events` | [`SwitcherTold`] lines |
//!
//! What the switcher needs of the server ([`Host`]) comes from where it is: the control
//! program's [`SwitcherFacts`], kept as last heard while it is away (also in [`KEPT`], for a
//! start without it), and two calls; pictures, sound and caption lines from the display
//! ([`super::sound`]); the desk's buses from the desk ([`DeskThere`]). The machine's IDN Node
//! and the GPU device are this program's own.
//!
//! It runs with Transept off too: without the engine then, and without a GPU device.

use super::desk_client;
use super::machine::MachineNode;
use super::remote::wait;
use super::sound::Lender;
use super::told::{
    DESK_EVENTS, DeskTold, NumberedDocuments, SWITCHER_EVENTS, SWITCHER_FACTS, SWITCHER_STILL,
    SWITCHER_WRITE, SwitcherFacts, SwitcherTold,
};
use crate::cantor::client::{Client as DeskClient, RemoteTap};
use crate::lock;
use crate::switcher::api::Api;
use crate::switcher::transept::{DocChange, Documents};
use crate::switcher::{
    self, BusBlocks, Discovery, Gpu, Host, ScreenInfo, ScreenPictures, ScreenPlace, Service, serve,
};
use axum::Router;
use axum::extract::Request;
use axum::routing::get;
use protocol::{ApiError, ErrorCode, PatchTranseptSoundLevel, ServerMessage, TranseptCantorMix};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc, watch};
use vesper_core::sound::ProgramSound;
use vesper_programs::local::{self, CallError, Client, Events, Heard};

/// What of the control program's words a start without it takes, under the data folder.
pub const KEPT: &str = "machine/transept-server.json";

/// This program's name at the machine's IDN Node.
const NODE_NAME: &str = "Vesper Transept";

/// How long a start waits for the control program, then for the Node.
const START: Duration = Duration::from_secs(10);
/// ... each, when something was on air when the last run ended by itself.
const HURRY: Duration = Duration::from_secs(2);
/// How long the control program is told a notice (one started again meanwhile too).
const NOTICE_FOR: Duration = Duration::from_secs(600);
/// How long the control program may take for a picture's file.
const ASK: Duration = Duration::from_secs(5);
/// ... for writing scenes and titles (on a show box the site's Codex does).
const WRITE: Duration = Duration::from_secs(60);
/// How long the desk may take for what the stream's sound asks it several times a second.
const OFTEN: Duration = Duration::from_millis(300);
/// How often the switcher looks for a Node that wasn't there.
const LOOK: Duration = Duration::from_secs(5);

const AWAY: &str = "the server's control isn't running now; it is started again by itself";

/// [`KEPT`].
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    /// (None: the control program never said any.)
    facts: Option<SwitcherFacts>,
    /// The files of the stills in use, by media asset.
    stills: BTreeMap<String, PathBuf>,
}

/// What people are told, since when, by the notices' keys.
type Notices = BTreeMap<&'static str, (String, Instant)>;

/// The server, as the switcher program sees it.
pub struct RemoteHost {
    control: Client,
    lender: Lender,
    machine: Arc<MachineNode>,
    desk: Arc<DeskThere>,
    rt: Handle,
    file: PathBuf,
    kept: watch::Sender<Kept>,
    /// The control program is here.
    heard: watch::Sender<bool>,
    /// Since when it is waited for.
    since: Instant,
    /// The process's GPU device, made at the first start of the engine (`None` in it: there is
    /// none to use).
    gpu: Mutex<Option<Option<Gpu>>>,
    notices: watch::Sender<Notices>,
}

impl RemoteHost {
    /// Follows the control program at `control` and the desk from now on. `display`: where
    /// Vesper's sound and screens are lent. `software`: no GPU is used.
    pub fn follow(
        control: Client,
        node: Client,
        display: Client,
        desk: Client,
        data: &Path,
        software: bool,
    ) -> Arc<RemoteHost> {
        let file = data.join(KEPT);
        let kept = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let machine = MachineNode::new(node, NODE_NAME);
        let me = Arc::new(RemoteHost {
            control: control.clone(),
            lender: Lender::new(display),
            desk: DeskThere::follow(desk, machine.clone()),
            machine,
            rt: Handle::current(),
            file,
            kept: watch::Sender::new(kept),
            heard: watch::Sender::new(false),
            since: Instant::now(),
            gpu: Mutex::new(software.then_some(None)),
            notices: watch::Sender::default(),
        });
        let weak = Arc::downgrade(&me);
        tokio::spawn(control.follow(SWITCHER_FACTS, move |h| {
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
            Heard::Event(v) => match serde_json::from_value::<SwitcherFacts>(v) {
                Ok(mut f) => {
                    self.keep(|k| {
                        // (An answer to a write may have brought later documents already.)
                        if let Some(old) = &k.facts
                            && !f.documents.is_news_after(&old.documents)
                        {
                            f.documents = old.documents.clone();
                        }
                        k.facts = Some(f);
                    });
                    if !self.heard.send_replace(true) {
                        tracing::info!("the control program is here");
                    }
                }
                Err(e) => tracing::warn!("the control program said something unknown: {e}"),
            },
            Heard::Lost(why) => {
                if self.heard.send_replace(false) {
                    tracing::warn!("the control program is gone ({why}): the switcher goes on");
                }
            }
        }
    }

    /// Changes what is kept; written down when that changed it.
    fn keep(&self, change: impl FnOnce(&mut Kept)) {
        let new = self.kept.send_if_modified(|k| {
            let before = k.clone();
            change(k);
            *k != before
        });
        if !new {
            return;
        }
        let now = self.kept.borrow().clone();
        let written = serde_json::to_vec_pretty(&now)
            .map_err(anyhow::Error::from)
            .and_then(|b| Ok(vesper_core::fs::write_atomic(&self.file, &b)?));
        if let Err(e) = written {
            tracing::warn!("{} can't be written: {e:#}", self.file.display());
        }
    }

    /// Waits for the control program's word and the machine's Node, each for a while: it starts
    /// without them all the same. (The very first start has no scenes and titles without the
    /// control program's word: it waits for it.) `limit`: how long for each.
    async fn ready(&self, limit: Duration) {
        let mut heard = self.heard.subscribe();
        let there = tokio::time::timeout(limit, heard.wait_for(|h| *h)).await;
        if !matches!(there, Ok(Ok(_))) {
            tracing::warn!(
                "the control program isn't there yet: the switcher starts as it did last"
            );
            let mut kept = self.kept.subscribe();
            let _ = kept.wait_for(|k| k.facts.is_some()).await;
        }
        self.machine.there(limit).await;
    }

    /// What the control program said last. Just started, this one may be asked for something
    /// before it was heard: waited for a moment.
    fn facts(&self) -> Option<SwitcherFacts> {
        if !*self.heard.borrow() && self.since.elapsed() < START {
            let mut heard = self.heard.subscribe();
            let _ = wait(&self.rt, async {
                tokio::time::timeout(HURRY, heard.wait_for(|h| *h))
                    .await
                    .is_ok()
            });
        }
        self.kept.borrow().facts.clone()
    }

    fn gpu(&self) -> Option<Gpu> {
        let made = || {
            // (Before the device, never beside it: `media::warm_up`.)
            media::warm_up();
            match render::make_process_device() {
                // (A software adapter composites slower than the engine's CPU path.)
                Ok((_, _, a)) if a.is_software => None,
                Ok((device, queue, _)) => Some((device, queue)),
                Err(e) => {
                    tracing::warn!("Transept: no GPU to composite on: {e:#}");
                    None
                }
            }
        };
        lock(&self.gpu).get_or_insert_with(made).clone()
    }

    fn discovery_with(&self, gpu: Option<Gpu>) -> Discovery {
        let (node, node_awaited) = self.machine.get();
        let k = self.kept.borrow();
        let f = k.facts.as_ref();
        Discovery {
            mdns: f.is_some_and(|f| f.mdns),
            server: f.and_then(|f| f.server.clone()),
            gpu,
            node,
            node_awaited,
        }
    }
}

impl Host for RemoteHost {
    fn discovery(&self) -> Discovery {
        let _ = self.facts();
        self.discovery_with(self.gpu())
    }

    fn screen(&self, screen: &str) -> Option<Box<dyn ScreenPlace>> {
        Some(Box::new(self.lender.screen(screen.parse().ok()?)))
    }

    fn screen_pictures(&self, screen: model::ScreenId) -> Option<Box<dyn ScreenPictures>> {
        Some(Box::new(self.lender.pictures(screen)))
    }

    fn screens(&self) -> Vec<ScreenInfo> {
        self.facts().map(|f| f.screens).unwrap_or_default()
    }

    fn has_screen(&self, screen: &str) -> bool {
        let id = screen.parse::<model::ScreenId>();
        id.is_ok_and(|id| self.screens().iter().any(|s| s.id == id))
    }

    fn zero(&self) -> Instant {
        audio::epoch()
    }

    fn program_sound(&self) -> Option<Box<dyn ProgramSound>> {
        Some(Box::new(self.lender.sound()))
    }

    fn still_path(&self, media: &str) -> Result<PathBuf, String> {
        let media_id = json!(media);
        let asked = (self.control).call(SWITCHER_STILL, Some(&media_id), ASK);
        match wait(&self.rt, asked) {
            Ok(v) => {
                let path: PathBuf = serde_json::from_value(v).map_err(|e| e.to_string())?;
                self.keep(|k| {
                    k.stills.insert(media.into(), path.clone());
                });
                Ok(path)
            }
            Err(CallError::Refused(r)) => Err(r.text),
            Err(CallError::Away(_)) => {
                let last = self.kept.borrow().stills.get(media).cloned();
                last.ok_or_else(|| AWAY.into())
            }
        }
    }

    fn documents(&self) -> Option<Documents> {
        let d = self.facts()?.documents;
        Some(Documents {
            scenes: Arc::new(d.scenes),
            titles: Arc::new(d.titles),
        })
    }

    fn write_documents(&self, changes: Vec<DocChange>) -> Result<(), ApiError> {
        let away = |e: String| {
            ApiError::new(
                ErrorCode::Unavailable,
                format!("scenes and titles can't be saved now: {e}"),
            )
        };
        let changes = json!(changes);
        let asked = (self.control).call(SWITCHER_WRITE, Some(&changes), WRITE);
        let v = wait(&self.rt, asked).map_err(|e| match e {
            CallError::Refused(r) => away(r.text),
            CallError::Away(_) => away(AWAY.into()),
        })?;
        let now = serde_json::from_value::<Result<NumberedDocuments, ApiError>>(v)
            .map_err(|e| away(e.to_string()))??;
        self.keep(|k| {
            if let Some(f) = &mut k.facts
                && now.is_news_after(&f.documents)
            {
                f.documents = now;
            }
        });
        Ok(())
    }

    fn notice(&self, key: &'static str, message: String) {
        self.notices.send_modify(|n| {
            n.insert(key, (message, Instant::now()));
        });
    }

    fn desk(&self) -> Option<Arc<dyn switcher::Desk>> {
        Some(self.desk.clone())
    }
}

/// Vesper Cantor's desk in the desk program, as the stream's mix uses it.
struct DeskThere {
    client: DeskClient,
    machine: Arc<MachineNode>,
    rt: Handle,
    /// As last heard (`None`: it can't be heard now).
    told: Mutex<Option<DeskTold>>,
}

impl DeskThere {
    fn follow(desk: Client, machine: Arc<MachineNode>) -> Arc<DeskThere> {
        let me = Arc::new(DeskThere {
            client: desk_client(&desk),
            machine,
            rt: Handle::current(),
            told: Mutex::default(),
        });
        let weak = Arc::downgrade(&me);
        tokio::spawn(desk.follow(DESK_EVENTS, move |h| {
            let Some(me) = weak.upgrade() else {
                return false;
            };
            *lock(&me.told) = match h {
                Heard::Event(v) => serde_json::from_value(v)
                    .inspect_err(|e| tracing::warn!("the desk said something unknown: {e}"))
                    .ok(),
                Heard::Lost(_) => None,
            };
            true
        }));
        me
    }
}

impl switcher::Desk for DeskThere {
    fn running(&self) -> bool {
        lock(&self.told).as_ref().is_some_and(|t| t.desk.running)
    }

    fn version(&self) -> u64 {
        lock(&self.told).as_ref().map_or(0, |t| t.desk.version)
    }

    fn stream_view(&self, bus: &str) -> Option<TranseptCantorMix> {
        wait(&self.rt, self.client.stream_view(bus)).ok().flatten()
    }

    fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError> {
        wait(&self.rt, self.client.stream_level(id, patch))
    }

    fn stream_meters(&self) -> Vec<(String, f64, f64)> {
        // (None while the desk doesn't say in time.)
        wait(&self.rt, async {
            tokio::time::timeout(OFTEN, self.client.stream_meters()).await
        })
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default()
    }

    fn bus_outputs(&self, buses: &[String]) -> Option<Vec<[usize; 2]>> {
        wait(&self.rt, self.client.bus_outputs(buses))
            .ok()
            .flatten()
    }

    /// (From the desk program over IDN's same-machine path, encrypted with the machine's Node
    /// when it has one.)
    fn tap(&self, buses: &[String], f: BusBlocks) -> Result<Box<dyn switcher::DeskTap>, ApiError> {
        let secure = self.machine.get().0.map(|n| n.secure_config());
        let tap = wait(&self.rt, self.client.tap_buses(buses, secure, f))?;
        Ok(Box::new(Tap(tap, self.rt.clone())))
    }
}

struct Tap(RemoteTap, Handle);

impl switcher::DeskTap for Tap {
    fn alive(&self) -> bool {
        self.0.alive()
    }

    fn buses(&self) -> &[String] {
        &self.0.buses
    }

    fn outputs(&self) -> &[[usize; 2]] {
        &self.0.outputs
    }

    fn release(self: Box<Self>) {
        let Tap(tap, rt) = *self;
        // (A desk that is gone took them with it.)
        let _ = wait(&rt, tap.release());
    }
}

/// The switcher with its host, as this program runs it.
pub struct SwitcherService {
    service: Arc<Service>,
    host: Arc<RemoteHost>,
    /// Something was on air when the last run ended by itself.
    hurry: bool,
    api: Api,
    events: broadcast::Sender<Arc<ServerMessage>>,
    stop: watch::Sender<bool>,
}

impl SwitcherService {
    /// The switcher kept in `data`; its engine isn't started. `ping`: how often the apps'
    /// sockets are.
    pub fn new(host: Arc<RemoteHost>, data: &Path, ping: Duration) -> SwitcherService {
        let events = broadcast::Sender::new(1024);
        let service = Arc::new(Service::load(data, events.clone()));
        service.start(host.clone());
        let t = Arc::downgrade(&service.transept);
        (host.lender).captions(move |line| t.upgrade().map(|t| t.vesper_caption(line)).is_some());
        let stop = watch::Sender::new(false);
        let api = Api::new(service.clone(), stop.subscribe(), ping);
        SwitcherService {
            service,
            host,
            hurry: switcher::again::waits(data),
            api,
            events,
            stop,
        }
    }

    /// The routes, for the private connection.
    pub fn routes(&self) -> Router {
        let (service, events) = (self.service.clone(), self.events.clone());
        let notices = self.host.notices.clone();
        let told = move |req: Request| {
            let (said, notices) = (events.subscribe(), notices.subscribe());
            std::future::ready(tell(req, service.clone(), said, notices))
        };
        serve::routes(&self.api).route(SWITCHER_EVENTS, get(told))
    }

    /// Goes on with the screens' recording and streams, starts the engine as its setting says,
    /// and looks after it for good.
    pub async fn run(&self) {
        let s = self.service.clone();
        let screens = tokio::task::spawn_blocking(move || {
            // (Looking at FFmpeg opens the GPU: only for an engine that runs, or a recording.)
            if s.transept.status().enabled {
                media::warm_up();
            }
            s.resume_screens()
        });
        let limit = if self.hurry { HURRY } else { START };
        let ((), screens) = tokio::join!(self.host.ready(limit), screens);
        let before = match screens {
            Ok(b) => b,
            Err(e) => {
                tracing::error!("the switcher can't start: {e}");
                return;
            }
        };
        let mut kept = self.host.kept.subscribe();
        kept.mark_unchanged();
        self.on_switcher(|s, h| {
            // (No GPU device for an engine that doesn't run.)
            let gpu = (s.transept.status().enabled).then(|| h.gpu()).flatten();
            s.start_saved(before, &h.discovery_with(gpu));
        })
        .await;
        let mut look = tokio::time::interval(LOOK);
        loop {
            tokio::select! {
                r = kept.changed() => {
                    if r.is_err() {
                        return;
                    }
                    self.on_switcher(|s, _| s.transept.take_documents()).await;
                }
                _ = look.tick() => {
                    self.on_switcher(|s, h| {
                        if s.transept.waits_for_node()
                            && let (Some(node), _) = h.machine.get()
                        {
                            s.transept.node_came(node);
                        }
                    })
                    .await;
                }
            }
        }
    }

    async fn on_switcher(&self, f: impl FnOnce(&Service, &RemoteHost) + Send + 'static) {
        let (s, h) = (self.service.clone(), self.host.clone());
        if let Err(e) = tokio::task::spawn_blocking(move || f(&s, &h)).await {
            tracing::warn!("Transept: {e}");
        }
    }

    /// Resolves when the engine has hung for `limit`: only a new start of the program helps.
    pub async fn hangs(&self, limit: Duration) {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let s = self.service.clone();
            let looked = tokio::task::spawn_blocking(move || s.hangs(limit));
            match tokio::time::timeout(limit, looked).await {
                Ok(Ok(false)) => {}
                Ok(Err(e)) => tracing::warn!("Transept: {e}"),
                // (Not even that can be found out: a lock is held.)
                Ok(Ok(true)) | Err(_) => return,
            }
        }
    }

    /// Stops it: the recording is finished, the streams closed, the apps' sockets ended.
    /// `told`: it was told to; otherwise the next start goes on with what is on air.
    pub async fn stop(&self, told: bool) {
        self.stop.send_replace(true);
        self.on_switcher(move |s, _| s.shutdown(told)).await;
    }
}

/// What people are told, but for what is long ago.
fn notices_of(notices: &mut watch::Receiver<Notices>) -> BTreeMap<String, String> {
    (notices.borrow_and_update().iter())
        .filter(|(_, (_, at))| at.elapsed() < NOTICE_FOR)
        .map(|(key, (message, _))| ((*key).to_owned(), message.clone()))
        .collect()
}

/// Says on `req`'s stream how `service` is, then everything it tells (`said`).
fn tell(
    req: Request,
    service: Arc<Service>,
    mut said: broadcast::Receiver<Arc<ServerMessage>>,
    mut notices: watch::Receiver<Notices>,
) -> axum::response::Response {
    local::stream(req, move |to| async move {
        let (tx, rx) = mpsc::channel(64);
        let mut screens = service.gateways.busy();
        let telling = async {
            loop {
                let s = service.clone();
                let notices_now = notices_of(&mut notices);
                let screens_now = *screens.borrow_and_update();
                let now = tokio::task::spawn_blocking(move || SwitcherTold::Now {
                    status: Box::new(s.transept.status()),
                    streams: Box::new(s.streams.status()),
                    notices: notices_now,
                    screens: screens_now,
                });
                let Ok(now) = now.await else { return };
                if tx.send(json!(now)).await.is_err() {
                    return;
                }
                loop {
                    let m = tokio::select! {
                        m = said.recv() => match m {
                            Ok(m) => SwitcherTold::Said(Box::new((*m).clone())),
                            // (Some were left out: how it is now has them all.)
                            Err(broadcast::error::RecvError::Lagged(_)) => break,
                            Err(broadcast::error::RecvError::Closed) => return,
                        },
                        Ok(()) = notices.changed() => {
                            SwitcherTold::Notices(notices_of(&mut notices))
                        }
                        Ok(()) = screens.changed() => {
                            SwitcherTold::Screens(*screens.borrow_and_update())
                        }
                    };
                    if tx.send(json!(m)).await.is_err() {
                        return;
                    }
                }
            }
        };
        tokio::select! {
            _ = Events::on(to).send(rx) => {}
            _ = telling => {}
        }
    })
}
