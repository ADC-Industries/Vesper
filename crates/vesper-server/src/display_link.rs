//! The display as control uses it, wherever it runs ([`DisplayLink`]).
//!
//! Control never touches a player, a screen or the mixer. It says what should be on
//! ([`DisplayLink::show`]) and hears how that goes ([`crate::wire`]). This end knows what the
//! display holds: it sends only the documents it doesn't have, and all of them again when it
//! refuses one, or after a new connection.
//!
//! The connection is [`vesper_programs::local::talk`]'s, made by [`connect`] and made again
//! whenever it is lost, the same whether the display runs in this process or elsewhere.
//!
//! What comes back is taken by [`hear`]: the status is kept for everyone who asks
//! ([`DisplayLink::status`]), answers go to whoever asked, and what the show follows goes to
//! the show actor in the order it came ([`Event`]).

use crate::bundle::{Builder, Bundle, Sender};
use crate::data::ShowData;
use crate::gate::Gate;
use crate::show::ShowState;
use crate::signage::Programme;
use crate::wire::{Ask, FromDisplay, PlayNow, Show, Status, ToDisplay, TransportOp};
use crate::{Shared, lock};
use model::{Layer, ScreenId};
use protocol::{ApiError, ErrorCode, ProgramRole, ProgramState, ServerMessage};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{oneshot, watch};
use vesper_display::serve::SHOW;
use vesper_programs::local::{self, Client};

/// How often in a row everything is sent again before giving up on it.
const TRIES: u32 = 3;

/// What the show actor hears, in the order the display said it.
#[derive(Debug)]
pub enum Event {
    /// State `0` is on.
    Done(u64),
    /// The states since `from` were refused; `to` has them all.
    Again {
        /// The first one refused.
        from: u64,
        /// The one that takes their place.
        to: u64,
    },
    /// A play is open.
    Opened {
        /// The play.
        play: u64,
        /// Its layer.
        layer: Layer,
        /// The layer's change it belongs to.
        change: Option<u64>,
        /// When.
        at: Instant,
    },
    /// A play can't be opened.
    Failed(u64),
    /// What plays.
    Plays(Vec<PlayNow>),
    /// [`DisplayLink::status`] changed.
    Status,
    /// The answer to a [`DisplayLink::transport`].
    Answer(u64, Result<Value, ApiError>),
    /// The display is away: nothing asked of it so far is answered any more.
    Gone,
}

/// The sending end.
struct Out {
    /// `None`: the display is away.
    to: Option<UnboundedSender<ToDisplay>>,
    builder: Builder,
    sender: Sender,
    seq: u64,
    data: Option<Arc<ShowData>>,
    state: ShowState,
    /// (`None`: this control doesn't know yet. The display then keeps what it has; the same
    /// for the fonts and the discovery server.)
    programme: Option<Programme>,
    /// The last bundle sent.
    last: Option<Bundle>,
    fonts: Option<Vec<PathBuf>>,
    discovery: Option<Option<String>>,
    /// Everything was sent anew with this state.
    fresh: u64,
    /// So many times in a row.
    tries: u32,
}

/// The way to the display.
pub struct DisplayLink {
    out: Mutex<Out>,
    asks: Mutex<HashMap<u64, oneshot::Sender<Result<Value, ApiError>>>>,
    id: AtomicU64,
    status: Mutex<Arc<Status>>,
    plays: Mutex<Vec<PlayNow>>,
    /// Who waits for the state the display has.
    kept: Mutex<Option<oneshot::Sender<Option<ShowState>>>>,
    events: Mutex<Option<UnboundedSender<Event>>>,
    /// Screens is turned off ([`crate::services`]): there is no display to wait for.
    off: AtomicBool,
    /// When its renderer has time to spare.
    pub gate: Gate,
}

impl Default for DisplayLink {
    fn default() -> Self {
        DisplayLink {
            out: Mutex::new(Out {
                to: None,
                builder: Builder::default(),
                sender: Sender::default(),
                seq: 0,
                data: None,
                state: ShowState::default(),
                programme: None,
                last: None,
                fonts: None,
                discovery: None,
                fresh: 0,
                tries: 0,
            }),
            asks: Mutex::default(),
            id: AtomicU64::new(1),
            status: Mutex::default(),
            plays: Mutex::default(),
            kept: Mutex::default(),
            events: Mutex::new(None),
            off: AtomicBool::new(false),
            gate: Gate::default(),
        }
    }
}

impl Out {
    fn tell(&self, m: ToDisplay) -> bool {
        self.to.as_ref().is_some_and(|to| to.send(m).is_ok())
    }

    /// Sends the state and what the display lacks of its documents. `also`: signage that
    /// played until now still finds its documents.
    fn send(&mut self, also: Option<&Programme>) -> u64 {
        let Some(data) = self.data.clone() else {
            return self.seq;
        };
        let mut uses = self.uses();
        if let Some(p) = also {
            let old = p.uses();
            uses.presentations.extend(old.presentations);
            uses.assets.extend(old.assets);
        }
        let bundle = self.builder.build(&data, &self.state, &uses);
        self.seq += 1;
        for d in self.sender.docs(&data, &bundle) {
            self.tell(ToDisplay::Doc(d));
        }
        self.last = Some(bundle.clone());
        self.tell(ToDisplay::Show(Box::new(Show {
            seq: self.seq,
            bundle,
        })));
        self.seq
    }

    /// What the signage channels use.
    fn uses(&self) -> crate::bundle::Uses {
        (self.programme.as_ref()).map_or_else(Default::default, |p| p.uses())
    }

    fn everything(&mut self) -> u64 {
        self.sender = Sender::default();
        if let Some(f) = &self.fonts {
            self.tell(ToDisplay::Fonts(f.clone()));
        }
        if let Some(d) = &self.discovery {
            self.tell(ToDisplay::Discovery(d.clone()));
        }
        let seq = self.send(None);
        if let Some(p) = &self.programme {
            self.tell(ToDisplay::Signage(Box::new(p.clone())));
        }
        self.fresh = seq;
        seq
    }
}

impl DisplayLink {
    /// The display is there: `to` takes what is said to it, in order. It gets everything.
    fn connected(&self, to: UnboundedSender<ToDisplay>) {
        let mut o = lock(&self.out);
        o.to = Some(to);
        o.tries = 0;
        o.everything();
        if self.gate.asked() {
            o.tell(ToDisplay::Passes(true));
        }
    }

    /// Whether the display is to say when its renderer is done with each pass
    /// ([`DisplayLink::gate`]). Asked for the first time it waits a moment for the answer.
    pub fn tell_passes(&self, on: bool) {
        let before = self.gate.passes();
        if self.gate.ask(on) && lock(&self.out).tell(ToDisplay::Passes(on)) && on {
            self.gate.answered(before);
        }
    }

    /// Where the show actor hears ([`Event`]).
    pub(crate) fn events(&self) -> UnboundedReceiver<Event> {
        let (tx, rx) = unbounded_channel();
        // (What played before anyone listened.)
        let _ = tx.send(Event::Plays(lock(&self.plays).clone()));
        *lock(&self.events) = Some(tx);
        rx
    }

    /// Puts `state` on the screens; [`Event::Done`] names the number returned (at once while
    /// the display is away).
    pub fn show(&self, data: Arc<ShowData>, state: ShowState) -> u64 {
        let mut o = lock(&self.out);
        o.data = Some(data);
        o.state = state;
        let seq = o.send(None);
        let away = o.to.is_none();
        drop(o);
        if away {
            // Nobody waits for it: it gets the state when it is back.
            self.event(Event::Done(seq));
        }
        seq
    }

    /// The documents changed, the state didn't: sent if it is any different for the display.
    pub fn set_data(&self, data: Arc<ShowData>) {
        let mut o = lock(&self.out);
        o.data = Some(data);
        o.look_again();
    }

    /// Looks at the media files of what is shown: one may have come, gone or moved.
    pub fn look_at_files(&self) {
        let mut o = lock(&self.out);
        let (Some(data), Some(last)) = (&o.data, &o.last) else {
            return;
        };
        if o.builder.paths_changed(data, &last.paths) {
            o.look_again();
        }
    }

    /// A file of what is shown isn't here.
    pub fn files_missing(&self) -> bool {
        let o = lock(&self.out);
        o.last
            .as_ref()
            .is_some_and(|b| b.paths.values().any(Result::is_err))
    }

    /// What the signage channels play.
    pub fn set_programme(&self, p: Programme) {
        let mut o = lock(&self.out);
        if o.programme.as_ref() == Some(&p) {
            return;
        }
        let m = ToDisplay::Signage(Box::new(p.clone()));
        let old = o.programme.replace(p).unwrap_or_default();
        if old.uses() != o.uses() {
            // The documents first; those only the old one uses go with the next state.
            o.send(Some(&old));
        }
        o.tell(m);
    }

    /// The media library's font files.
    pub fn set_fonts(&self, files: Vec<PathBuf>) {
        let mut o = lock(&self.out);
        if o.fonts.as_ref() != Some(&files) {
            o.fonts = Some(files.clone());
            o.tell(ToDisplay::Fonts(files));
        }
    }

    /// The discovery server network sources are found with.
    pub fn set_discovery(&self, server: Option<String>) {
        let mut o = lock(&self.out);
        if o.discovery.as_ref() != Some(&server) {
            o.discovery = Some(server.clone());
            o.tell(ToDisplay::Discovery(server));
        }
    }

    /// A transport command; [`Event::Answer`] names the ID returned (`None`: the display is
    /// away).
    pub fn transport(&self, play: u64, op: TransportOp) -> Option<u64> {
        let id = self.id.fetch_add(1, Ordering::Relaxed);
        (lock(&self.out).tell(ToDisplay::Transport { id, play, op })).then_some(id)
    }

    /// As [`DisplayLink::ask`], answered to the show actor.
    pub(crate) fn ask_for_actor(&self, ask: Ask) -> Option<u64> {
        let id = self.id.fetch_add(1, Ordering::Relaxed);
        (lock(&self.out).tell(ToDisplay::Ask { id, ask })).then_some(id)
    }

    fn put(&self, ask: Ask) -> oneshot::Receiver<Result<Value, ApiError>> {
        let id = self.id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.asks).insert(id, tx);
        if !lock(&self.out).tell(ToDisplay::Ask { id, ask }) {
            lock(&self.asks).remove(&id);
        }
        rx
    }

    /// Asks the display something ([`Ask`] says what comes back).
    pub async fn ask<T: DeserializeOwned>(&self, ask: Ask) -> Result<T, ApiError> {
        self.read(self.put(ask).await)
    }

    /// The same from a blocking thread.
    pub fn ask_blocking<T: DeserializeOwned>(&self, ask: Ask) -> Result<T, ApiError> {
        self.read(self.put(ask).blocking_recv())
    }

    fn read<T: DeserializeOwned>(
        &self,
        r: Result<Result<Value, ApiError>, oneshot::error::RecvError>,
    ) -> Result<T, ApiError> {
        let v = r.map_err(|_| self.away())??;
        serde_json::from_value(v).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the display's answer can't be read: {e}"),
            )
        })
    }

    /// How the display is.
    pub fn status(&self) -> Arc<Status> {
        lock(&self.status).clone()
    }

    /// The display is there. (While it is away [`DisplayLink::status`] is what it said last.)
    pub fn is_there(&self) -> bool {
        lock(&self.out).to.is_some()
    }

    /// Screens is turned on or off here ([`crate::services`]).
    pub(crate) fn set_off(&self, off: bool) {
        if self.off.swap(off, Ordering::SeqCst) != off && off && !self.is_there() {
            self.nothing_runs();
        }
    }

    /// Screens is turned off.
    pub fn is_off(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }

    /// Why it doesn't answer.
    pub(crate) fn away(&self) -> ApiError {
        let why = if self.is_off() {
            "Screens is turned off on this server"
        } else {
            "the display is not running"
        };
        ApiError::new(ErrorCode::Unavailable, why)
    }

    /// Nothing of what it said last is so any more.
    fn nothing_runs(&self) {
        *lock(&self.status) = Arc::default();
        self.event(Event::Plays(Vec::new()));
        self.event(Event::Status);
    }

    /// The screen runs.
    pub fn has_screen(&self, id: ScreenId) -> bool {
        self.status().screens.iter().any(|s| s.id == id)
    }

    fn refused(&self, seq: u64, why: &str) -> Option<Event> {
        let mut o = lock(&self.out);
        if seq < o.fresh {
            // Everything was sent since.
            return None;
        }
        o.tries += 1;
        if o.tries > TRIES {
            tracing::error!("the display can't take the show: {why}");
            return None;
        }
        tracing::warn!("the display asks for every document again: {why}");
        let to = o.everything();
        Some(Event::Again { from: seq, to })
    }

    fn event(&self, e: Event) {
        if let Some(to) = &*lock(&self.events) {
            let _ = to.send(e);
        }
    }

    /// The display is gone: nobody waits for an answer any more.
    fn gone(&self) {
        lock(&self.out).to = None;
        lock(&self.asks).clear();
        self.gate.ends(None);
        self.event(Event::Gone);
        if self.is_off() {
            self.nothing_runs();
        }
    }
}

impl Out {
    /// Sends the state again if it comes out different.
    fn look_again(&mut self) {
        let Some(data) = &self.data else { return };
        let uses = self.uses();
        let b = (self.builder).build(data, &self.state, &uses);
        if self.last.as_ref() != Some(&b) {
            self.send(None);
        }
    }
}

/// How long the display may take to answer a connection.
const OPEN: Duration = Duration::from_secs(5);
/// Between two tries for a new one.
const AGAIN: Duration = Duration::from_millis(100);

/// How the display runs when it is a program of its own.
#[derive(Clone)]
pub struct Program {
    /// The way to it.
    pub client: Client,
    /// Says that it hangs: it is ended and started again.
    pub hangs: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program").finish_non_exhaustive()
    }
}

/// Connects with the display and stays connected until `stop`: a lost connection is made again.
/// Returns once the first is there, with the state the display has already (this control was
/// started again), or after `wait` without one.
pub(crate) async fn connect(
    shared: &Arc<Shared>,
    display: Program,
    mut stop: watch::Receiver<bool>,
    wait: Duration,
) -> Result<Option<ShowState>, String> {
    let (tx, kept) = oneshot::channel();
    *lock(&shared.display.kept) = Some(tx);
    let shared = Arc::downgrade(shared);
    let weak = shared.clone();
    let Program { client, hangs } = display;
    let going = async move {
        let mut said = String::new();
        let mut before = false;
        // It runs, but doesn't answer: so often in a row.
        let mut silent = 0;
        loop {
            let why = match client.open(SHOW, OPEN).await {
                Err(e) => {
                    silent = match e.kind() {
                        std::io::ErrorKind::TimedOut => silent + 1,
                        _ => 0,
                    };
                    e.to_string()
                }
                Ok(s) => {
                    let Some(sh) = shared.upgrade() else { return };
                    let (tx, mut out) = unbounded_channel();
                    sh.display.connected(tx);
                    drop(sh);
                    if std::mem::replace(&mut before, true) {
                        tracing::info!("connected with the display again");
                    }
                    said.clear();
                    let on = |m| match shared.upgrade() {
                        Some(sh) => {
                            hear(&sh, m);
                            true
                        }
                        None => false,
                    };
                    let why = local::talk(s, &mut out, on).await;
                    let Some(sh) = shared.upgrade() else { return };
                    sh.display.gone();
                    silent = u32::from(why == local::WENT_SILENT);
                    why
                }
            };
            if silent >= 2 {
                hangs();
                silent = 0;
            }
            // (Once for each reason, not at every try.)
            if said != why && !stops(&shared) {
                tracing::warn!("the display can't be reached: {why}");
                said = why;
            }
            tokio::time::sleep(AGAIN).await;
        }
    };
    tokio::spawn(async move {
        tokio::select! {
            _ = going => {}
            _ = stop.wait_for(|s| *s) => {}
        }
        if let Some(sh) = weak.upgrade() {
            sh.display.gone();
        }
    });
    match tokio::time::timeout(wait, kept).await {
        Ok(Ok(state)) => Ok(state),
        _ => Err(format!("no word from it in {wait:?}")),
    }
}

/// The display was told to stop, or is off: its going is nothing to say.
fn stops(sh: &std::sync::Weak<Shared>) -> bool {
    let Some(sh) = sh.upgrade() else { return true };
    let of = |p: &vesper_programs::Entry| {
        p.status.role == ProgramRole::Display
            && matches!(p.status.state, ProgramState::Stopping | ProgramState::Off)
    };
    sh.display.is_off() || (sh.programs.as_ref()).is_some_and(|p| p.borrow().iter().any(of))
}

/// Takes what the display says.
fn hear(sh: &Shared, m: FromDisplay) {
    let link = &sh.display;
    match m {
        FromDisplay::Done { seq } => {
            {
                let mut o = lock(&link.out);
                if seq >= o.fresh {
                    o.tries = 0;
                }
            }
            link.event(Event::Done(seq));
        }
        FromDisplay::Refused { seq, why } => {
            if let Some(e) = link.refused(seq, &why) {
                link.event(e);
            }
        }
        FromDisplay::Opened {
            play,
            layer,
            change,
            at,
        } => link.event(Event::Opened {
            play,
            layer,
            change,
            at,
        }),
        FromDisplay::Failed { play } => link.event(Event::Failed(play)),
        FromDisplay::Plays(p) => {
            lock(&link.plays).clone_from(&p);
            link.event(Event::Plays(p));
        }
        FromDisplay::Kept(state) => {
            // (Only a control that just started goes by it.)
            if let Some(to) = lock(&link.kept).take() {
                let _ = to.send(state.map(|s| *s));
            }
        }
        FromDisplay::Status(s) => {
            *lock(&link.status) = Arc::new(*s);
            link.event(Event::Status);
        }
        FromDisplay::Meters(m) => {
            let _ = sh.events.send(Arc::new(ServerMessage::AudioLevels {
                levels: m.levels,
                xruns: m.xruns,
                inputs: m.inputs,
            }));
        }
        FromDisplay::Pass { next } => link.gate.ends(next),
        FromDisplay::Notice {
            level,
            message,
            key,
        } => sh.notice_keyed(level, message, key),
        FromDisplay::Report(r) => sh.report(r),
        FromDisplay::Sources(sources) => {
            let _ = sh
                .events
                .send(Arc::new(ServerMessage::SourcesChanged { sources }));
        }
        FromDisplay::Answer { id, result } => {
            let asked = lock(&link.asks).remove(&id);
            match asked {
                Some(to) => {
                    let _ = to.send(result);
                }
                None => link.event(Event::Answer(id, result)),
            }
        }
    }
}

/// The discovery server to browse with: the site's while this box is enrolled in another
/// server's site, else none (mDNS).
pub(crate) fn discovery_server(sh: &Shared) -> Option<String> {
    let m = sh.site.membership();
    (m.state == protocol::MembershipState::Enrolled)
        .then_some(m.server)
        .flatten()
}

impl Shared {
    /// Adds to the diagnostics and announces what is new.
    pub(crate) fn report(&self, r: crate::wire::Report) {
        let new = {
            let mut d = lock(&self.diagnostics);
            d.merge(r);
            d.take_new()
        };
        if new.is_empty() {
            return;
        }
        for (level, msg, key) in new {
            self.notice_keyed(level, msg, Some(key));
        }
        self.status_changed.notify_one();
    }
}
