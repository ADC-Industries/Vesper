//! Vesper Transept's **stream mix**: the sound the stream and the program's recordings
//! carry, mixed here from the sources the admins chose (`machine/transept.json`'s
//! `streamMix`, see `transept/sound.rs`), with the operators' faders, mutes and solos. The
//! room's mix (Vesper's sound card) is never changed by it. REST in `api/transept_sound.rs`.
//!
//! - **Sources.** A camera's or input's embedded sound and a sound card come from the engine
//!   (`Switcher::tap_sound_tracks`: every program frame, the card as the engine's stream
//!   sound on channels 1–2, then each input's own sound, lined up with the program).
//!   Vesper's show sound is a tap of the program audio bus ([`audio::AudioEngine::tap`]),
//!   queued here and taken a program frame's worth at a time (kept 20–150 ms ahead, so a
//!   late bus block never clicks and the queue never grows).
//! - **Mix.** Per program frame, on the engine's tap thread (it returns at once): each source
//!   × its fader (ramped over the frame, so a fader move never clicks), unless muted, summed,
//!   × the master; the result goes to every attached gateway as sound alone with the
//!   program frame's stamps ([`TranseptSound::attach`]). The gateways take the program's
//!   pictures without the engine's own sound ([`TranseptSound::running`]).
//! - **Solo** is for monitoring only: the monitor is the soloed sources after their faders
//!   (muted ones too), or the stream mix when nothing is soloed. The stream never changes with
//!   a solo. The monitor goes to the operators' headphones as 16-bit PCM over its own socket
//!   ([`TranseptSound::monitor`], `api/transept_sound.rs`) and moves the `monitor` meter.
//! - **Meters.** Peak and RMS per source (after the fader, before mute), the master and the
//!   monitor, over the last 100 ms, sent as `transeptSoundLevels` at most
//!   [`protocol::TRANSEPT_SOUND_LEVELS_PER_SECOND`] a second, only while a level changes
//!   (whole dB) and only while the mix runs.
//! - **Watcher** (a thread): every [`PLAN_EVERY`] it plans the tap again
//!   ([`Transept::sound_plan`]) and taps again when the plan changed (another engine, the
//!   sources changed, a camera added or removed), and every 100 ms it sends the meters.
//! - **Mixed in Cantor.** While Vesper Cantor's desk runs on this server, the stream's sound
//!   is the desk's stream bus instead ([`crate::cantor::stream`]: the desk's output tapped in
//!   process, queued here as Vesper's sound is and taken a program frame's worth at a time).
//!   The switch either way is a [`CANTOR_FADE`] crossfade between the two, with no restart;
//!   Transept's own mix keeps running underneath, so it is there at once when the desk stops.
//!   The vertical version takes the stream bus too while it follows program, else the desk bus
//!   an admin chose ([`Transept::cantor_vertical_bus`]). The strip shows and moves the desk's
//!   stream sends and the stream bus's fader ([`Transept::set_cantor_mix`]); its meters are
//!   the desk's channels' and the stream as taken; the monitor is the stream (solos are the
//!   desk's).

use crate::cantor::stream::STREAM_BUS;
use crate::desk_link::{DeskLink, DeskTap};
use crate::lock;
use crate::transept::{SoundPlan, SoundRoute, SoundTap, Transept};
use audio::TapReceiver;
use idn_ffmpeg::gateway::Gateway;
use idn_open_protocol::api::TappedFrame;
use protocol::{
    ServerMessage, TRANSEPT_MONITOR_HEADER_LEN, TRANSEPT_MONITOR_SOLO,
    TRANSEPT_SOUND_LEVELS_PER_SECOND, TRANSEPT_SOUND_MIN_DB, TranseptMonitorHeader,
    TranseptSoundLevel, TranseptStreamMix,
};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// How often the watcher plans the tap again.
pub const PLAN_EVERY: Duration = Duration::from_millis(500);
/// The rate of Vesper's audio bus (and of the stream's sound).
const RATE: usize = media::AUDIO_RATE as usize;
/// Monitor chunks kept for a slow socket (about half a second at 30 frames a second).
const MONITOR_QUEUE: usize = 16;
/// Vesper's sound is taken once this much more than a frame is queued.
const PRIME: usize = RATE / 50;
/// More than this queued beyond a frame is dropped (down to [`PRIME`]).
const MAX_AHEAD: usize = RATE * 3 / 20;
/// How long after a refusal the desk's buses are asked for again.
const TAP_AGAIN: Duration = Duration::from_secs(5);

/// How long the crossfade between Transept's own mix and Cantor's takes.
pub const CANTOR_FADE: Duration = Duration::from_millis(100);

/// Stereo frames queued from a source that runs on its own clock (Cantor's desk), taken a
/// program frame's worth at a time: as Vesper's sound is, kept [`PRIME`]–[`MAX_AHEAD`] ahead.
#[derive(Default)]
struct Fifo {
    buf: VecDeque<[f32; 2]>,
    primed: bool,
}

impl Fifo {
    fn push(&mut self, l: &[f32], r: &[f32]) {
        for (i, a) in l.iter().enumerate() {
            self.buf.push_back([*a, r.get(i).copied().unwrap_or(*a)]);
        }
        let over = self.buf.len().saturating_sub(RATE);
        self.buf.drain(..over);
    }

    /// `n` frames once enough is queued (`None`: not yet, or it ran dry).
    fn take(&mut self, n: usize) -> Option<Vec<[f32; 2]>> {
        let ahead = self.buf.len().saturating_sub(n);
        if ahead > MAX_AHEAD {
            self.buf.drain(..ahead - PRIME);
        }
        if self.buf.len() >= n + PRIME {
            self.primed = true;
        }
        if self.primed && self.buf.len() >= n {
            Some(self.buf.drain(..n).collect())
        } else {
            self.primed = false;
            None
        }
    }

    fn clear(&mut self) {
        self.buf.clear();
        self.primed = false;
    }
}

/// One source's place in the running mix.
#[derive(Clone, Debug)]
struct Strip {
    id: String,
    route: SoundRoute,
    /// The fader's gain and the gain into the mix (0 when muted), as last set.
    fader: f32,
    bus: f32,
    solo: bool,
    /// The gains the last frame ended at (the ramps' start).
    cur_fader: f32,
    cur_bus: f32,
    meter: Meter,
}

/// A meter's peak and sum of squares since it was last read.
#[derive(Clone, Copy, Debug, Default)]
struct Meter {
    peak: f32,
    sum: f64,
    n: usize,
}

impl Meter {
    fn add(&mut self, l: f32, r: f32) {
        let m = l.abs().max(r.abs());
        self.peak = self.peak.max(m);
        self.sum += f64::from(l * l).max(f64::from(r * r));
        self.n += 1;
    }

    /// Peak and RMS in whole dBFS (at least the fader's floor); reset.
    fn take(&mut self) -> (f64, f64) {
        let db = |v: f64| {
            if v <= 0.0 {
                TRANSEPT_SOUND_MIN_DB
            } else {
                (20.0 * v.log10()).round().max(TRANSEPT_SOUND_MIN_DB)
            }
        };
        let rms = if self.n > 0 {
            (self.sum / self.n as f64).sqrt()
        } else {
            0.0
        };
        let out = (db(f64::from(self.peak)), db(rms));
        *self = Meter::default();
        out
    }
}

/// The running mix (behind one lock, taken once per program frame and per bus block).
#[derive(Default)]
struct Core {
    strips: Vec<Strip>,
    master: f32,
    cur_master: f32,
    master_meter: Meter,
    monitor_meter: Meter,
    /// Vesper's sound, stereo frames, waiting for program frames.
    vesper: VecDeque<[f32; 2]>,
    /// Enough is queued to take from it.
    primed: bool,
    /// The program's gateways (the streams and the recording).
    sinks: Vec<Weak<Gateway>>,
    /// A frame was mixed since the meters were last read.
    mixed: bool,
    /// A rate other than the bus's was seen (logged once).
    rate_warned: bool,
    /// The monitor's chunks for its sockets ([`TranseptSound::monitor`]); `None` in tests.
    monitor: Option<broadcast::Sender<Arc<Vec<u8>>>>,
    /// The next monitor chunk's first frame.
    monitor_seq: u64,
    /// The vertical version's gateways.
    vsinks: Vec<Weak<Gateway>>,
    /// Cantor's desk is tapped: the stream is its stream bus (faded to over [`CANTOR_FADE`]).
    cantor_on: bool,
    /// How far the crossfade is: 0 Transept's own mix, 1 Cantor's.
    cantor_x: f32,
    /// The desk's stream bus, queued.
    desk: Fifo,
    /// The vertical version takes its own desk bus ([`Core::desk_v`]), not the stream bus.
    vertical_own: bool,
    /// The desk bus the vertical version takes, queued.
    desk_v: Fifo,
    /// The desk's sound came at another rate than the bus's (logged once).
    desk_rate_warned: bool,
}

/// Vesper Transept's stream mix (see the module docs).
pub struct TranseptSound {
    transept: Arc<Transept>,
    events: broadcast::Sender<Arc<ServerMessage>>,
    core: Arc<Mutex<Core>>,
    /// The engine's tap and what it was planned from.
    tap: Mutex<Option<SoundTap>>,
    /// A tap runs: the gateways take their sound from here.
    running: Arc<AtomicBool>,
    /// The plan the engine last refused (not tried again until the plan changes).
    refused: Mutex<Option<SoundPlan>>,
    stop: Arc<AtomicBool>,
    started: OnceLock<()>,
    /// Vesper Cantor on this server ([`TranseptSound::set_cantor`]).
    cantor: OnceLock<Weak<DeskLink>>,
    /// The desk's buses tapped while the stream is mixed in Cantor.
    bus_tap: Mutex<Option<DeskTap>>,
    /// What Cantor's side was last made from: the desk's version, the vertical version's
    /// bus, and when the last tap was refused (tried again when one changes, or after
    /// [`TAP_AGAIN`]).
    cantor_seen: Mutex<Option<(u64, String, Option<Instant>)>>,
}

/// dB → gain (0 at or under the floor).
fn gain(db: f64) -> f32 {
    if db <= TRANSEPT_SOUND_MIN_DB {
        0.0
    } else {
        10f64.powf(db / 20.0) as f32
    }
}

impl TranseptSound {
    /// The stream mix of `transept`; nothing runs until [`TranseptSound::start`].
    pub fn new(transept: Arc<Transept>, events: broadcast::Sender<Arc<ServerMessage>>) -> Self {
        TranseptSound {
            transept,
            events,
            core: Arc::new(Mutex::new(Core {
                monitor: Some(broadcast::channel(MONITOR_QUEUE).0),
                ..Core::default()
            })),
            tap: Mutex::new(None),
            running: Arc::new(AtomicBool::new(false)),
            refused: Mutex::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            started: OnceLock::new(),
            cantor: OnceLock::new(),
            bus_tap: Mutex::new(None),
            cantor_seen: Mutex::new(None),
        }
    }

    /// Lends the mix Vesper Cantor (the server's start; once): while its desk runs, the stream
    /// is mixed there.
    pub fn set_cantor(&self, cantor: &Arc<DeskLink>) {
        let _ = self.cantor.set(Arc::downgrade(cantor));
    }

    /// The stream is mixed in Cantor now (its desk tapped).
    pub fn in_cantor(&self) -> bool {
        lock(&self.bus_tap).as_ref().is_some_and(DeskTap::alive)
    }

    /// Follows Cantor (watcher thread, and after a strip move with `force`): taps the desk's
    /// buses while it runs (again when the desk, the vertical version's bus or the output
    /// patch changed), lets go of them when it stops, and shows the desk's stream bus in the
    /// status.
    pub fn follow_cantor(&self, force: bool) {
        let cantor = self.cantor.get().and_then(Weak::upgrade);
        let Some(cantor) = cantor.filter(|c| c.running()) else {
            if lock(&self.bus_tap).take().is_some() {
                tracing::info!("Transept sound: Cantor's desk stopped: Transept's own mix again");
            }
            *lock(&self.cantor_seen) = None;
            lock(&self.core).cantor_on = false;
            self.transept.set_cantor_mix(None);
            return;
        };
        // The vertical version takes the stream bus while it follows program (or isn't made).
        let separate = self.transept.vertical_mix().is_some() && !self.transept.vertical_follows();
        let vbus = if separate {
            self.transept.cantor_vertical_bus()
        } else {
            STREAM_BUS.to_string()
        };
        let mut buses = vec![STREAM_BUS.to_string()];
        if separate {
            buses.push(vbus.clone());
        }
        let version = cantor.desk_version();
        let seen = lock(&self.cantor_seen).clone();
        let changed = seen
            .as_ref()
            .is_none_or(|(v, b, _)| *v != version || *b != vbus);
        let refused_before = seen.as_ref().and_then(|(_, _, r)| *r).filter(|_| !changed);
        let wait = refused_before.is_some_and(|t| t.elapsed() < TAP_AGAIN);
        let retap = {
            let t = lock(&self.bus_tap);
            match t.as_ref() {
                None => !wait,
                Some(t) => {
                    !t.alive()
                        || t.buses() != buses
                        || (changed && cantor.bus_outputs(&buses).as_ref() != Some(t.outputs()))
                }
            }
        };
        let mut refused = refused_before;
        if retap {
            // (Taken out of the lock first: releasing reads the desk.)
            let old = lock(&self.bus_tap).take();
            if let Some(old) = old {
                old.release();
            }
            {
                let mut c = lock(&self.core);
                c.desk.clear();
                c.desk_v.clear();
            }
            let core = self.core.clone();
            match cantor.tap_buses(&buses, move |pairs, rate| desk_block(&core, pairs, rate)) {
                Ok(t) => {
                    tracing::info!(buses = ?t.buses(), outputs = ?t.outputs(), "Transept sound: the stream is mixed in Cantor");
                    *lock(&self.bus_tap) = Some(t);
                    refused = None;
                }
                Err(e) => {
                    if refused_before.is_none() {
                        tracing::warn!(
                            "Transept sound: Cantor's desk can't be taken for the stream: {}",
                            e.message
                        );
                    }
                    refused = Some(Instant::now());
                }
            }
        }
        let on = self.in_cantor();
        {
            let mut c = lock(&self.core);
            c.cantor_on = on;
            c.vertical_own = on && separate;
        }
        // Re-read the desk once since this side last changed, when asked, or on a new tap.
        // (A strip move refreshes with `force`; the desk's version moves with every change.)
        *lock(&self.cantor_seen) = Some((version, vbus.clone(), refused));
        if !on {
            self.transept.set_cantor_mix(None);
        } else if force || changed || retap {
            self.transept.set_cantor_mix(cantor.stream_view(&vbus));
        }
    }

    /// The desk's channels' meters for the strip (`desk:N`), while the stream is mixed in
    /// Cantor.
    fn desk_levels(&self) -> Vec<TranseptSoundLevel> {
        let Some(cantor) = self.cantor.get().and_then(Weak::upgrade) else {
            return Vec::new();
        };
        let db = |v: f64| {
            if v.is_finite() {
                v.round().max(TRANSEPT_SOUND_MIN_DB)
            } else {
                TRANSEPT_SOUND_MIN_DB
            }
        };
        cantor
            .stream_meters()
            .into_iter()
            .map(|(id, peak, rms)| TranseptSoundLevel {
                id,
                peak: db(peak),
                rms: db(rms),
            })
            .collect()
    }

    /// The monitor's chunks (header + 16-bit PCM, one per program frame): the soloed sources,
    /// or the stream mix when none is soloed. Nothing while the mix doesn't run. A slow
    /// receiver loses the oldest chunks (`Lagged`), never holds up the mix.
    pub fn monitor(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        lock(&self.core)
            .monitor
            .as_ref()
            .map(broadcast::Sender::subscribe)
            .unwrap_or_else(|| broadcast::channel(1).1)
    }

    /// Starts the watcher and the reader of Vesper's bus (`vesper`: a tap of the program
    /// audio bus). Once; later calls do nothing.
    pub fn start(self: &Arc<Self>, vesper: TapReceiver) {
        if self.started.set(()).is_err() {
            return;
        }
        let core = self.core.clone();
        let (stop, running) = (self.stop.clone(), self.running.clone());
        if let Err(e) = std::thread::Builder::new()
            .name("transept-vesper-sound".into())
            .spawn(move || read_vesper(&vesper, &core, &stop, &running))
        {
            tracing::warn!("Transept sound: Vesper's sound can't be read: {e}");
        }
        let me = Arc::downgrade(self);
        let stop = self.stop.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("transept-sound".into())
            .spawn(move || watch(&me, &stop))
        {
            tracing::warn!("Transept sound: no watcher: {e}");
        }
    }

    /// Stops the watcher and the taps (the server's shutdown).
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.running.store(false, Ordering::Relaxed);
        lock(&self.tap).take();
        lock(&self.bus_tap).take();
    }

    /// The mix runs: the program's gateways take their sound from it (sent with
    /// [`TranseptSound::attach`]) and the engine's own sound is left out of the pictures.
    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Feeds `gw` the mixed sound, every program frame, until it is dropped.
    pub fn attach(&self, gw: &Arc<Gateway>) {
        let mut core = lock(&self.core);
        core.sinks.retain(|w| w.strong_count() > 0);
        core.sinks.push(Arc::downgrade(gw));
    }

    /// Feeds the vertical version's `gw` its sound, every program frame, until it is dropped:
    /// the stream mix, or while mixed in Cantor with the vertical version switched on its
    /// own, the desk bus chosen for it.
    pub fn attach_vertical(&self, gw: &Arc<Gateway>) {
        let mut core = lock(&self.core);
        core.vsinks.retain(|w| w.strong_count() > 0);
        core.vsinks.push(Arc::downgrade(gw));
    }

    /// The program's frame for a gateway: the picture without the engine's own sound while
    /// the mix runs (its sound comes from here), as it is otherwise. `None`: sound alone,
    /// which the mix replaces.
    pub fn picture_for_gateway<'a>(&self, f: &'a TappedFrame) -> Option<Cow<'a, TappedFrame>> {
        if !self.running() {
            return Some(Cow::Borrowed(f));
        }
        if f.width == 0 {
            return None;
        }
        let mut p = f.clone();
        p.audio.clear();
        Some(Cow::Owned(p))
    }

    /// Takes the stream mix's settings (after a REST change, at each new tap).
    pub fn apply(&self, mix: &TranseptStreamMix) {
        let mut core = lock(&self.core);
        core.master = if mix.master_muted {
            0.0
        } else {
            gain(mix.master_db)
        };
        for s in &mut core.strips {
            if let Some(m) = mix.sources.iter().find(|m| m.id == s.id) {
                s.fader = gain(m.level_db);
                s.bus = if m.muted { 0.0 } else { s.fader };
                s.solo = m.solo;
            }
        }
    }

    /// The meters since the last read (`None`: the mix didn't run).
    pub fn levels(&self) -> Option<Vec<TranseptSoundLevel>> {
        let mut core = lock(&self.core);
        if !std::mem::take(&mut core.mixed) {
            return None;
        }
        let mut out: Vec<TranseptSoundLevel> = core
            .strips
            .iter_mut()
            .map(|s| {
                let (peak, rms) = s.meter.take();
                TranseptSoundLevel {
                    id: s.id.clone(),
                    peak,
                    rms,
                }
            })
            .collect();
        let core = &mut *core;
        for (id, m) in [
            ("master", &mut core.master_meter),
            ("monitor", &mut core.monitor_meter),
        ] {
            let (peak, rms) = m.take();
            out.push(TranseptSoundLevel {
                id: id.into(),
                peak,
                rms,
            });
        }
        Some(out)
    }

    /// Taps the engine again when the plan changed (watcher thread).
    fn replan(&self) {
        let plan = self.transept.sound_plan();
        let same = lock(&self.tap).as_ref().map(|t| &t.plan) == plan.as_ref();
        if same && (plan.is_some() == self.running()) {
            return;
        }
        if plan.is_some() && *lock(&self.refused) == plan {
            return;
        }
        // The old tap ends before the strips change under it.
        lock(&self.tap).take();
        self.running.store(false, Ordering::Relaxed);
        let Some(plan) = plan else { return };
        {
            let mut core = lock(&self.core);
            let old: HashMap<String, Strip> =
                core.strips.drain(..).map(|s| (s.id.clone(), s)).collect();
            core.strips = plan
                .routes
                .iter()
                .map(|(id, route)| {
                    let mut s = old.get(id).cloned().unwrap_or(Strip {
                        id: id.clone(),
                        route: route.clone(),
                        fader: 1.0,
                        bus: 1.0,
                        solo: false,
                        cur_fader: 0.0,
                        cur_bus: 0.0,
                        meter: Meter::default(),
                    });
                    s.route = route.clone();
                    s
                })
                .collect();
        }
        self.apply(&self.transept.stream_mix());
        let core = self.core.clone();
        match self
            .transept
            .tap_stream_sound(plan.clone(), move |f| mix_frame(&core, f))
        {
            Ok(tap) => {
                *lock(&self.tap) = Some(tap);
                *lock(&self.refused) = None;
                self.running.store(true, Ordering::Relaxed);
                tracing::info!(
                    sources = plan.routes.len(),
                    "Transept sound: the stream mix runs"
                );
            }
            Err(e) => {
                tracing::warn!(
                    "Transept sound: the engine's sound can't be tapped: {}",
                    e.message
                );
                *lock(&self.refused) = Some(plan);
            }
        }
    }
}

/// The watcher: plans every [`PLAN_EVERY`], sends the meters every 100 ms while they change.
fn watch(me: &Weak<TranseptSound>, stop: &AtomicBool) {
    let every = Duration::from_millis(1000 / u64::from(TRANSEPT_SOUND_LEVELS_PER_SECOND));
    let mut last_plan = Instant::now() - PLAN_EVERY;
    let mut sent: Option<Vec<TranseptSoundLevel>> = None;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(every);
        let Some(me) = me.upgrade() else { return };
        if last_plan.elapsed() >= PLAN_EVERY {
            last_plan = Instant::now();
            me.replan();
        }
        me.follow_cantor(false);
        let levels = me.levels().map(|mut l| {
            if me.in_cantor() {
                // Transept's own sources aren't on the strip while it shows the desk.
                l.retain(|x| x.id == "master" || x.id == "monitor");
                l.extend(me.desk_levels());
            }
            l
        });
        match levels {
            Some(levels) if sent.as_ref() != Some(&levels) => {
                sent = Some(levels.clone());
                let _ = me
                    .events
                    .send(Arc::new(ServerMessage::TranseptSoundLevels { levels }));
            }
            Some(_) => {}
            None => sent = None,
        }
    }
}

/// Reads Vesper's bus into the queue (only while the mix runs; kept short otherwise).
fn read_vesper(tap: &TapReceiver, core: &Mutex<Core>, stop: &AtomicBool, running: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let Some(b) = tap.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        {
            let mut c = lock(core);
            if running.load(Ordering::Relaxed) && b.channels > 0 {
                for frame in b.data.chunks_exact(b.channels) {
                    let l = frame[0];
                    let r = if b.channels > 1 { frame[1] } else { l };
                    c.vesper.push_back([l, r]);
                }
            } else {
                c.vesper.clear();
                c.primed = false;
            }
            // Never more than a second, whatever happens to the program frames.
            let over = c.vesper.len().saturating_sub(RATE);
            c.vesper.drain(..over);
        }
        tap.recycle(b);
    }
}

/// Mixes one program frame's sound and sends it to the gateways (engine thread).
fn mix_frame(core: &Mutex<Core>, f: &TappedFrame) {
    let n = f.audio.first().map_or(0, |c| c.len());
    if n == 0 {
        return;
    }
    let mut guard = lock(core);
    let c = &mut *guard;
    let rate_ok = f.sample_rate as usize == RATE;
    if !rate_ok && !c.rate_warned {
        c.rate_warned = true;
        tracing::warn!(
            rate = f.sample_rate,
            "Transept sound: the engine's sound isn't at Vesper's rate: Vesper's sound left out"
        );
    }
    // Vesper's share of this frame, when enough is queued.
    let vesper: Option<Vec<[f32; 2]>> = if rate_ok {
        let ahead = c.vesper.len().saturating_sub(n);
        if ahead > MAX_AHEAD {
            let drop = ahead - PRIME;
            c.vesper.drain(..drop);
        }
        if c.vesper.len() >= n + PRIME {
            c.primed = true;
        }
        if c.primed && c.vesper.len() >= n {
            Some(c.vesper.drain(..n).collect())
        } else {
            c.primed = false;
            None
        }
    } else {
        None
    };
    let ch = |k: usize, i: usize| {
        f.audio
            .get(k)
            .map_or(0.0, |v| v.get(i).copied().unwrap_or(0.0))
    };
    let mut out_l = vec![0f32; n];
    let mut out_r = vec![0f32; n];
    let mut solo_l = vec![0f32; n];
    let mut solo_r = vec![0f32; n];
    let any_solo = c.strips.iter().any(|s| s.solo);
    let step = 1.0 / n as f32;
    for s in &mut c.strips {
        let (f0, f1, b0, b1) = (s.cur_fader, s.fader, s.cur_bus, s.bus);
        for i in 0..n {
            let (l, r) = match &s.route {
                SoundRoute::Vesper => vesper.as_ref().map_or((0.0, 0.0), |v| (v[i][0], v[i][1])),
                SoundRoute::Channels(k) => (ch(*k, i), ch(*k + 1, i)),
                SoundRoute::Silent => (0.0, 0.0),
            };
            let t = (i + 1) as f32 * step;
            let g = f0 + (f1 - f0) * t;
            let b = b0 + (b1 - b0) * t;
            s.meter.add(l * g, r * g);
            out_l[i] += l * b;
            out_r[i] += r * b;
            if s.solo {
                solo_l[i] += l * g;
                solo_r[i] += r * g;
            }
        }
        s.cur_fader = f1;
        s.cur_bus = b1;
    }
    let (m0, m1) = (c.cur_master, c.master);
    for i in 0..n {
        let t = (i + 1) as f32 * step;
        let m = m0 + (m1 - m0) * t;
        out_l[i] = (out_l[i] * m).clamp(-1.0, 1.0);
        out_r[i] = (out_r[i] * m).clamp(-1.0, 1.0);
    }
    c.cur_master = m1;
    // Cantor's desk: its stream bus (and the vertical version's bus), crossfaded in or out.
    let desk_on = c.cantor_on;
    let (desk, desk_v) = if desk_on && rate_ok {
        let d = c.desk.take(n);
        let v = if c.vertical_own {
            c.desk_v.take(n)
        } else {
            None
        };
        (d, v)
    } else {
        (None, None)
    };
    let vertical_own = c.vertical_own;
    // Solos are the desk's while it mixes: the monitor is the stream.
    let any_solo = any_solo && !desk_on;
    let mut v_out: Option<(Vec<f32>, Vec<f32>)> = None;
    if desk_on || c.cantor_x > 0.0 {
        let fade = 1.0 / (RATE as f32 * CANTOR_FADE.as_secs_f32());
        let target = if desk_on { 1.0 } else { 0.0 };
        let mut x = c.cantor_x;
        let (own_l, own_r) = (out_l.clone(), out_r.clone());
        let mut vl = vec![0f32; if vertical_own { n } else { 0 }];
        let mut vr = vl.clone();
        for i in 0..n {
            x = if target > x {
                (x + fade).min(target)
            } else {
                (x - fade).max(target)
            };
            // The desk's sound not here this frame (its queue ran dry, it stopped, another
            // rate): Transept's own mix underneath, never silence.
            let [dl, dr] = desk.as_ref().map_or([own_l[i], own_r[i]], |d| d[i]);
            out_l[i] = (own_l[i] * (1.0 - x) + dl * x).clamp(-1.0, 1.0);
            out_r[i] = (own_r[i] * (1.0 - x) + dr * x).clamp(-1.0, 1.0);
            if vertical_own {
                let [a, b] = desk_v.as_ref().map_or([own_l[i], own_r[i]], |d| d[i]);
                vl[i] = (own_l[i] * (1.0 - x) + a * x).clamp(-1.0, 1.0);
                vr[i] = (own_r[i] * (1.0 - x) + b * x).clamp(-1.0, 1.0);
            }
        }
        c.cantor_x = x;
        if vertical_own {
            v_out = Some((vl, vr));
        }
    }
    for i in 0..n {
        c.master_meter.add(out_l[i], out_r[i]);
        if any_solo {
            c.monitor_meter.add(solo_l[i], solo_r[i]);
        } else {
            c.monitor_meter.add(out_l[i], out_r[i]);
        }
    }
    c.mixed = true;
    let seq = c.monitor_seq;
    c.monitor_seq += n as u64;
    if let Some(tx) = c.monitor.as_ref().filter(|t| t.receiver_count() > 0) {
        let (l, r) = if any_solo {
            (&solo_l, &solo_r)
        } else {
            (&out_l, &out_r)
        };
        let _ = tx.send(Arc::new(monitor_chunk(any_solo, f.sample_rate, seq, l, r)));
    }
    c.sinks.retain(|w| w.strong_count() > 0);
    c.vsinks.retain(|w| w.strong_count() > 0);
    if c.sinks.is_empty() && c.vsinks.is_empty() {
        return;
    }
    let sinks: Vec<Arc<Gateway>> = c.sinks.iter().filter_map(Weak::upgrade).collect();
    let vsinks: Vec<Arc<Gateway>> = c.vsinks.iter().filter_map(Weak::upgrade).collect();
    drop(guard);
    let sound = |l: Vec<f32>, r: Vec<f32>| {
        TappedFrame::sound(
            vec![l, r],
            f.sample_rate,
            f.frame_rate,
            f.timecode,
            f.timestamp,
        )
    };
    let frame = sound(out_l, out_r);
    let vframe = v_out.map(|(l, r)| sound(l, r));
    for gw in sinks {
        gw.send(&frame);
    }
    for gw in vsinks {
        gw.send(vframe.as_ref().unwrap_or(&frame));
    }
}

/// Queues a block of the desk's buses (the desk's output thread): the stream bus, then the
/// vertical version's bus when it has its own.
fn desk_block(core: &Mutex<Core>, pairs: &[[&[f32]; 2]], rate: u32) {
    let mut c = lock(core);
    if rate as usize != RATE {
        if !c.desk_rate_warned {
            c.desk_rate_warned = true;
            tracing::warn!(
                rate,
                "Transept sound: Cantor's desk isn't at Vesper's rate: left out"
            );
        }
        return;
    }
    if !c.cantor_on {
        // Not taken yet (the tap was just made) or no more: kept short.
        c.desk.clear();
        c.desk_v.clear();
    }
    if let Some([l, r]) = pairs.first() {
        c.desk.push(l, r);
    }
    if let Some([l, r]) = pairs.get(1) {
        c.desk_v.push(l, r);
    }
}

/// A monitor chunk: the header (the frames' own `rate`, which may not be Vesper's), then the
/// frames as 16-bit stereo (clipped).
fn monitor_chunk(solo: bool, rate: u32, sequence: u64, l: &[f32], r: &[f32]) -> Vec<u8> {
    let h = TranseptMonitorHeader {
        flags: if solo { TRANSEPT_MONITOR_SOLO } else { 0 },
        channels: 2,
        rate,
        sequence,
    };
    let mut out = Vec::with_capacity(TRANSEPT_MONITOR_HEADER_LEN + l.len() * 4);
    out.extend_from_slice(&h.to_bytes());
    let pcm = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
    for (a, b) in l.iter().zip(r) {
        out.extend_from_slice(&pcm(*a));
        out.extend_from_slice(&pcm(*b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(id: &str, route: SoundRoute, db: f64, muted: bool, solo: bool) -> Strip {
        let g = gain(db);
        Strip {
            id: id.into(),
            route,
            fader: g,
            bus: if muted { 0.0 } else { g },
            solo,
            cur_fader: g,
            cur_bus: if muted { 0.0 } else { g },
            meter: Meter::default(),
        }
    }

    fn frame(channels: Vec<Vec<f32>>) -> TappedFrame {
        TappedFrame::sound(channels, RATE as u32, (30, 1), 0, 0)
    }

    #[test]
    fn the_monitor_is_the_solo_else_the_mix() {
        let n = 1600;
        let (tx, mut rx) = broadcast::channel(4);
        let core = Mutex::new(Core {
            strips: vec![
                strip("card", SoundRoute::Channels(0), 0.0, false, false),
                strip("camera:a", SoundRoute::Channels(2), 0.0, true, true),
            ],
            master: 1.0,
            cur_master: 1.0,
            monitor: Some(tx),
            ..Core::default()
        });
        let f = frame(vec![
            vec![0.25; n],
            vec![0.25; n],
            vec![0.5; n],
            vec![0.5; n],
        ]);
        mix_frame(&core, &f);
        let c = rx.try_recv().unwrap();
        let (h, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!(
            (h.flags, h.channels, h.rate, h.sequence),
            (TRANSEPT_MONITOR_SOLO, 2, 48_000, 0)
        );
        assert_eq!(pcm.len(), n * 4);
        // The soloed camera (muted in the stream): 0.5.
        assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), 16384);
        // Nothing soloed: the stream mix (the card alone, the camera muted).
        lock(&core).strips[1].solo = false;
        mix_frame(&core, &f);
        let c = rx.try_recv().unwrap();
        let (h, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!((h.flags, h.sequence), (0, n as u64));
        assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), 8192);
        // Program sound at another rate than Vesper's: the header says the samples' rate.
        let f = TappedFrame::sound(vec![vec![0.25; n], vec![0.25; n]], 44_100, (30, 1), 0, 0);
        mix_frame(&core, &f);
        let c = rx.try_recv().unwrap();
        let (h, _) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!(h.rate, 44_100);
    }

    /// The stream mixed in Cantor, the desk's sound not there (its queue dry, the desk gone,
    /// another rate): Transept's own mix, not silence.
    #[test]
    fn a_dry_desk_leaves_transept_s_own_mix() {
        let n = 1600;
        let core = Mutex::new(Core {
            strips: vec![strip("card", SoundRoute::Channels(0), 0.0, false, false)],
            master: 1.0,
            cur_master: 1.0,
            cantor_on: true,
            cantor_x: 1.0,
            vertical_own: true,
            ..Core::default()
        });
        let card = vec![0.5f32; n];
        mix_frame(&core, &frame(vec![card.clone(), card.clone()]));
        assert_eq!(lock(&core).master_meter.take().0, -6.0, "the own mix");
        // The desk's sound queued: the stream is the desk's.
        {
            let mut c = lock(&core);
            let quiet = vec![0.25f32; n + PRIME];
            c.desk.push(&quiet, &quiet);
        }
        mix_frame(&core, &frame(vec![card.clone(), card]));
        assert_eq!(lock(&core).master_meter.take().0, -12.0, "the desk's");
    }

    #[test]
    fn gains_and_meters() {
        assert_eq!(gain(TRANSEPT_SOUND_MIN_DB), 0.0);
        assert!((gain(-6.0) - 0.501).abs() < 0.01);
        let mut m = Meter::default();
        for _ in 0..100 {
            m.add(0.5, -0.25);
        }
        assert_eq!(m.take(), (-6.0, -6.0));
        assert_eq!(m.take(), (TRANSEPT_SOUND_MIN_DB, TRANSEPT_SOUND_MIN_DB));
    }

    #[test]
    fn mixes_levels_mutes_and_solos() {
        let n = 1600;
        let core = Mutex::new(Core {
            strips: vec![
                // The card at 0 dB, a camera at −6 dB muted but soloed, Vesper at 0 dB.
                strip("card", SoundRoute::Channels(0), 0.0, false, false),
                strip("camera:a", SoundRoute::Channels(2), -6.0, true, true),
                strip("vesper", SoundRoute::Vesper, 0.0, false, false),
            ],
            master: 1.0,
            cur_master: 1.0,
            ..Core::default()
        });
        // Vesper's queue: primed with more than a frame.
        lock(&core)
            .vesper
            .extend(std::iter::repeat_n([0.25f32, 0.25], n + PRIME));
        let card = vec![0.25f32; n];
        let cam = vec![0.5f32; n];
        mix_frame(&core, &frame(vec![card.clone(), card, cam.clone(), cam]));
        let mut c = lock(&core);
        assert!(c.mixed);
        // The master: the card and Vesper (the camera is muted): 0.5 → −6 dBFS.
        assert_eq!(c.master_meter.take().0, -6.0);
        // The monitor: the soloed camera after its fader: 0.5 × 0.5 → −12 dBFS.
        assert_eq!(c.monitor_meter.take().0, -12.0);
        // Its meter moves though muted.
        assert_eq!(c.strips[1].meter.take().0, -12.0);
        assert_eq!(c.vesper.len(), PRIME, "a frame's worth taken");
    }

    #[test]
    fn vesper_waits_until_primed_and_never_runs_far_ahead() {
        let n = 1600;
        let core = Mutex::new(Core {
            strips: vec![strip("vesper", SoundRoute::Vesper, 0.0, false, false)],
            master: 1.0,
            cur_master: 1.0,
            ..Core::default()
        });
        let silent = || frame(vec![vec![0.0; n], vec![0.0; n]]);
        // Less than a frame and the margin: silence, nothing taken.
        lock(&core)
            .vesper
            .extend(std::iter::repeat_n([0.5f32, 0.5], n));
        mix_frame(&core, &silent());
        assert_eq!(lock(&core).vesper.len(), n);
        assert_eq!(lock(&core).master_meter.take().0, TRANSEPT_SOUND_MIN_DB);
        // Far ahead: cut back to the margin, then a frame taken.
        lock(&core)
            .vesper
            .extend(std::iter::repeat_n([0.5f32, 0.5], RATE));
        mix_frame(&core, &silent());
        assert_eq!(lock(&core).vesper.len(), PRIME);
        assert_eq!(lock(&core).master_meter.take().0, -6.0);
    }
}
