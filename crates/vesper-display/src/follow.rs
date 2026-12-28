//! The display follows the show: what is on the screens and in the mix is made to match the
//! last state control sent ([`crate::wire::Show`]).
//!
//! One thread takes everything in order: states, transport commands, players that opened,
//! caption lines, the ticks. It never waits: files are opened, screens and outputs set up and
//! questions answered on other threads.
//!
//! **A video that takes a while to open.** The picture before stays as it is until the video
//! has one, so a trigger's text and background change together, as long as nothing else
//! happens and for [`HOLD`] at most. After that, or as soon as the next state comes, everything
//! else of the state shows and only the video's layer keeps what it had. The layer's
//! transition starts when the video is open.
//!
//! A state is done ([`FromDisplay::Done`]) when the screens and outputs run as it has them and
//! the plays it brought are open, failed, or replaced by a later state. A later state is often
//! done first.

use crate::bundle::{Holder, joined};
use crate::data::ShowData;
use crate::display::{DisplaySide, In};
use crate::playback::LiveVideo;
use crate::playout::Levels;
use crate::show::{Continue, LiveMedia, ShowState};
use crate::sound::{LiveAudio, PlaySource, params_of};
use crate::timers::Clock;
use crate::wire::{
    Ask, Capture, FromDisplay, Jpeg, Meters, Numbers, PlayNow, Show, Status, ToDisplay, TransportOp,
};
use crate::{element_video, engine, live_sound, lock};
use model::Layer;
use protocol::{ApiError, ErrorCode, NoticeLevel, PlaybackState, TimerRunState};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How long the whole picture waits for a video at most.
pub const HOLD: Duration = Duration::from_millis(400);

/// How long new screens wait at most for what was on before a crash.
const RETURN: Duration = Duration::from_millis(1500);

/// Cross-fade of the sound when a play continues another one (`mediaSetLoop`), s.
const CONTINUE_FADE: f64 = 0.05;

/// How often everything that moves by itself is looked at.
const TICK: Duration = Duration::from_millis(250);

/// How often plays are looked at while there are any (their end).
const PLAYS: Duration = Duration::from_millis(50);

/// How often the meters go out, while they move.
const METERS: Duration = Duration::from_millis(100);

/// How often the status goes out by itself (its counters).
const STATUS: Duration = Duration::from_secs(1);

/// A player that was opened on a thread of its own.
pub struct Opened {
    play: u64,
    player: anyhow::Result<Player>,
}

enum Player {
    Video(Box<LiveVideo>),
    Audio(Box<LiveAudio>, media::AudioTap),
}

/// A player being opened.
struct Opening {
    media: LiveMedia,
    layer: Layer,
    /// The layer's change it came with.
    change: Option<u64>,
    /// The play it goes on for.
    cont: Option<Continue>,
    /// Where it starts, seconds.
    start: f64,
    /// It starts paused.
    paused: bool,
    /// The sound comes in over this, seconds (audio; a video's over its layer's transition).
    fade_in: f64,
    /// Transport commands that came meanwhile.
    ops: Vec<(u64, TransportOp)>,
}

/// A state that isn't done.
struct Wait {
    seq: u64,
    /// Its plays that are being opened.
    plays: HashSet<u64>,
    /// Its screens and outputs are being set up.
    configuring: bool,
}

struct Follower {
    d: Arc<DisplaySide>,
    rt: tokio::runtime::Handle,
    /// Sets up screens and outputs, one state after the other.
    configure: Sender<u64>,
    holder: Holder,
    /// What control wants shown.
    data: Arc<ShowData>,
    wanted: ShowState,
    opening: BTreeMap<u64, Opening>,
    /// Plays that can't be opened.
    failed: HashSet<u64>,
    waits: Vec<Wait>,
    /// Until when the whole picture waits for a video.
    hold: Option<Instant>,
    /// When each layer's change really started: its number, and when its video was open.
    starts: HashMap<Layer, (u64, Instant)>,
    levels: Option<Levels>,
    step0: element_video::Step0,
    /// When a timed build of the live slide starts or ends: element sounds are checked again.
    recheck: Option<Instant>,
    timers: Vec<TimerRunState>,
    plays: Vec<PlayNow>,
    status: Status,
    told_status: Instant,
    meters: Meters,
    /// The last state as control sent it.
    sent: Option<ShowState>,
    /// Control is new and hasn't sent the signage yet: what the channels use is kept.
    signage_due: bool,
    keeper: Option<crate::kept::Keeper>,
    /// What a run before this one couldn't survive.
    guard: crate::kept::Guard,
    /// What it recorded and streamed: started again once the screens run.
    resume: Option<crate::kept::Captures>,
}

/// The thread.
pub fn run(
    d: Arc<DisplaySide>,
    rx: Receiver<In>,
    rt: tokio::runtime::Handle,
    keeper: Option<crate::kept::Keeper>,
) {
    let (configure, todo) = std::sync::mpsc::channel::<u64>();
    let side = d.clone();
    let configurer = std::thread::Builder::new()
        .name("outputs".into())
        .spawn(move || {
            for seq in todo {
                engine::apply_config(&side);
                let _ = side.inbox.send(In::Configured(seq));
            }
        });
    if let Err(e) = &configurer {
        tracing::error!("no screens and outputs: {e}");
    }
    let now = Instant::now();
    let mut f = Follower {
        rt,
        configure,
        holder: Holder::default(),
        data: d.data(),
        wanted: ShowState::default(),
        opening: BTreeMap::new(),
        failed: HashSet::new(),
        waits: Vec::new(),
        hold: None,
        starts: HashMap::new(),
        levels: None,
        step0: Default::default(),
        recheck: None,
        timers: Vec::new(),
        plays: Vec::new(),
        status: Status::default(),
        told_status: now,
        meters: Meters::default(),
        sent: None,
        signage_due: false,
        keeper,
        guard: Default::default(),
        resume: None,
        d,
    };
    let (mut tick, mut plays, mut meters) = (now, now, now);
    loop {
        let now = Instant::now();
        let any = !f.plays.is_empty() || !f.opening.is_empty();
        let mut until = tick.min(meters);
        if any {
            until = until.min(plays);
        }
        for at in [f.hold, f.recheck].into_iter().flatten() {
            until = until.min(at);
        }
        match rx.recv_timeout(until.saturating_duration_since(now)) {
            Ok(In::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(m) => f.hear(m),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        if f.hold.is_some_and(|h| now >= h) {
            f.hold = None;
            f.present();
        }
        if f.recheck.is_some_and(|r| now >= r) {
            f.recheck = None;
            f.element_sounds();
        }
        if now >= plays {
            plays = now + PLAYS;
            f.tell_plays();
        }
        if now >= meters {
            meters = now + METERS;
            f.tell_meters();
        }
        if now >= tick {
            tick = now + TICK;
            f.tick();
        }
    }
    let Follower { configure, .. } = f;
    drop(configure);
    if let Ok(t) = configurer {
        let _ = t.join();
    }
    tracing::debug!("the display's follower stopped");
}

/// Applies `op` to a player (videos and audio have the same methods).
macro_rules! apply {
    ($p:expr, $op:expr, $now:expr) => {
        match $op {
            TransportOp::Play => $p.play($now),
            TransportOp::Pause => $p.pause($now),
            TransportOp::Toggle => {
                if $p.state_at($now) == PlaybackState::Playing {
                    $p.pause($now)
                } else {
                    $p.play($now)
                }
            }
            TransportOp::Seek(s) => $p.seek_position(s, $now),
            TransportOp::Skip(s) => $p.skip(s, $now),
            TransportOp::Restart => $p.restart($now),
        }
    };
}

/// Drops players off this thread (that joins their decoders).
fn drop_later<T: Send + 'static>(v: T) {
    std::thread::spawn(move || drop(v));
}

/// The fade of a layer's sound for its last change: the dissolve's length (0 for cuts).
fn layer_fade(s: &ShowState, layer: Layer) -> f64 {
    (s.changes.get(&layer))
        .map(|c| c.transition.renderable())
        .filter(|t| t.kind != model::TransitionKind::Cut)
        .map_or(0.0, |t| t.duration)
}

/// A use's level with its asset's loudness gain (media preparation) added.
fn levelled(data: &ShowData, m: &LiveMedia) -> model::AudioSettings {
    match data.content.assets.get(&m.asset) {
        Some(a) => a.levelled(&m.audio),
        None => m.audio.clone(),
    }
}

/// How the asset plays: its trim is the use's default range (media preparation).
fn trimmed(data: &ShowData, m: &LiveMedia) -> model::Playback {
    match data.content.assets.get(&m.asset) {
        Some(a) => a.trimmed(&m.playback),
        None => m.playback.clone(),
    }
}

impl Follower {
    fn hear(&mut self, m: In) {
        match m {
            In::Connected => self.connected(),
            In::Told(m) => self.told(m),
            In::Before(b) => self.before(*b),
            In::Opened(o) => self.opened(*o),
            In::Configured(seq) => {
                for w in self.waits.iter_mut().filter(|w| w.seq == seq) {
                    w.configuring = false;
                }
                self.finish();
                if let Some(c) = self.resume.take() {
                    self.capture_again(c);
                }
            }
            In::Status => {
                self.d.status_changed.heard();
                self.tell_status(false);
            }
            In::Captions => {
                self.d.captions.changed.heard();
                self.captions();
                self.tell_status(false);
            }
            In::Stop => {}
        }
    }

    /// A new control: it hears how everything is, and all it sends is news.
    fn connected(&mut self) {
        self.waits.clear();
        // (What couldn't be opened is tried again: the one before was told, this one wasn't.)
        self.failed = self.guard.left_out.iter().copied().collect();
        let mut kept = self.sent.clone();
        if let Some(s) = &mut kept {
            let lines = self.plays.iter().map(|p| (p.play, p.line));
            s.playout.transports.extend(lines);
        }
        self.d.tell(FromDisplay::Kept(kept.map(Box::new)));
        for play in &self.guard.left_out {
            self.d.tell(FromDisplay::Failed { play: *play });
        }
        self.signage_due = true;
        self.d.tell(FromDisplay::Plays(self.plays.clone()));
        self.tell_plays();
        self.status = status(&self.d);
        let now = Box::new(self.status.clone());
        self.d.tell(FromDisplay::Status(now));
    }

    fn told(&mut self, m: ToDisplay) {
        match m {
            ToDisplay::Doc(d) => {
                if let Some(k) = &self.keeper {
                    k.doc(d.clone());
                }
                // (The state that names it is refused.)
                if let Err(e) = self.holder.take(d) {
                    tracing::error!("a document is not taken: {e}");
                }
            }
            ToDisplay::Show(s) => self.follow(*s),
            ToDisplay::Signage(p) => {
                self.signage_due = false;
                if **lock(&self.d.programme) == *p {
                    // (From a control that was started again: nothing starts over.)
                    return;
                }
                if let Some(k) = &self.keeper {
                    k.signage(p.clone());
                }
                *lock(&self.d.programme) = Arc::new(*p);
                if let Some(t) = &*lock(&self.d.programme_changed) {
                    let _ = t.send(());
                }
            }
            ToDisplay::Fonts(files) => {
                if let Some(k) = &self.keeper {
                    k.fonts(files.clone());
                }
                if self.d.library_fonts.set(files) {
                    // (The render thread takes them in at its next look.)
                    self.d.send_render(engine::Cmd::Wake);
                }
            }
            ToDisplay::Discovery(server) => {
                if let Some(k) = &self.keeper {
                    k.discovery(server.clone());
                }
                *lock(&self.d.discovery) = server;
            }
            ToDisplay::Passes(on) => {
                self.d.tell_passes.store(on, Ordering::Relaxed);
                if on {
                    let next = *lock(&self.d.next_pass);
                    self.d.tell(FromDisplay::Pass { next });
                }
            }
            ToDisplay::Transport { id, play, op } => self.transport(id, play, op),
            ToDisplay::Ask { id, ask } => self.ask(id, ask),
        }
    }

    /// The program was started again after a crash: what it had on comes back.
    fn before(&mut self, b: crate::kept::Before) {
        self.guard = b.guard;
        self.failed.extend(&self.guard.left_out);
        if let Some(text) = self.guard.says() {
            tracing::error!("{text}");
            let key = Some("screens-left-out".to_owned());
            self.d.notice_keyed(NoticeLevel::Error, text, key);
        }
        self.resume = Some(b.captures).filter(|c| c.any());
        self.d.returned.store(false, Ordering::Release);
        *lock(&self.d.returning) = Some(Instant::now() + RETURN);
        b.told.into_iter().for_each(|m| self.told(m));
        self.returned();
    }

    /// Once every video that was on before a crash is open, or can't be, the screens may show.
    fn returned(&self) {
        let opens = self.opening.values().any(|o| o.layer != Layer::Audio);
        if !opens && !self.d.returned.swap(true, Ordering::AcqRel) {
            self.d.rerender();
        }
    }

    /// The recording and the streams a crash ended go on, each as a new one.
    fn capture_again(&self, c: crate::kept::Captures) {
        let d = self.d.clone();
        self.rt.spawn_blocking(move || {
            let mut left = c.streams.iter().filter_map(|(id, screen)| {
                (d.gateways.start_stream(&d, id, Some(*screen)).err()).map(|e| e.1)
            });
            let stream = left.next();
            drop(left);
            let recording = c.recording.and_then(|screen| {
                let begun = d.gateways.start_recording(&d, Some(screen));
                begun.err().map(|e| e.1)
            });
            for (what, why) in [("recording", recording), ("stream", stream)] {
                if let Some(why) = why {
                    let text = format!(
                        "The {what} ended when the screens stopped and couldn't go on: {why}"
                    );
                    d.notice(NoticeLevel::Error, text);
                }
            }
            if c.recording.is_some() {
                tracing::info!("the recording goes on in a new file");
            }
        });
    }

    /// A new state.
    fn follow(&mut self, mut s: Show) {
        self.sent = Some(s.bundle.state.clone());
        if self.guard.applies(&s.bundle.state) {
            crate::kept::strip(&mut s.bundle.state);
        }
        let (data, state) = match self.holder.apply(&s.bundle) {
            Ok(x) => x,
            Err(e) => {
                self.d.tell(FromDisplay::Refused {
                    seq: s.seq,
                    why: e.to_string(),
                });
                return;
            }
        };
        let data = if self.signage_due && lock(&self.d.programme).managed {
            joined(&data, &self.data)
        } else {
            data
        };
        let data = Arc::new(data);
        if let Some(k) = &self.keeper {
            let mut b = s.bundle;
            b.state = self.sent.clone().unwrap_or_default();
            k.show(b);
        }
        let was = std::mem::replace(&mut self.data, data.clone());
        // (Only its documents are new: whatever waits goes on waiting.)
        let same = {
            let mut old = std::mem::take(&mut self.wanted);
            old.playout = state.playout.clone();
            old == state
        };
        self.wanted = state;
        let configuring = was.screens != data.screens || was.outputs != data.outputs;
        self.d.configure(data.clone());
        if configuring {
            let _ = self.configure.send(s.seq);
        }
        let hub = &self.d.sound;
        if data.audio_device != hub.config() {
            hub.apply_config(&data.audio_device);
            self.levels = None;
        }
        if let Some(l) = &self.wanted.playout.levels
            && self.levels.as_ref() != Some(l)
        {
            hub.set_levels(l);
            self.levels = Some(l.clone());
        }
        let before: HashSet<u64> = self.opening.keys().copied().collect();
        self.follow_videos();
        self.follow_audio();
        self.failed.retain(|p| wants(&self.wanted, *p));
        let new: HashSet<u64> = (self.opening.keys())
            .filter(|p| !before.contains(p))
            .copied()
            .collect();
        // The whole picture waits for a lone video; two at a time, or anything after it, don't.
        let video = |p: &u64| self.opening[p].layer != Layer::Audio;
        let waiting = self.opening.keys().filter(|p| video(p)).count();
        let lone = waiting > 0
            && self
                .opening
                .keys()
                .filter(|p| video(p))
                .all(|p| new.contains(p));
        let changes = new
            .iter()
            .any(|p| video(p) && self.opening[p].cont.is_none());
        if !same {
            self.hold = (lone && changes).then(|| Instant::now() + HOLD);
        }
        if self.hold.is_some() && lock(&self.d.programme).managed {
            // What the signage channels show from now on is there while the show waits.
            let (old, state) = self.d.now();
            self.d.show(Arc::new(joined(&old, &data)), state);
        }
        self.waits.push(Wait {
            seq: s.seq,
            plays: new,
            configuring,
        });
        self.present();
        self.finish();
    }

    /// Opens the videos the state brings; those being opened that it no longer wants are let go.
    fn follow_videos(&mut self) {
        let wanted: Vec<(Layer, LiveMedia, u64)> = [Layer::Media, Layer::Slide]
            .into_iter()
            .filter_map(|l| {
                let m = self.wanted.layer_media(l)?;
                Some((l, m.clone(), m.play?))
            })
            .collect();
        self.let_go(|o, p| {
            o.layer != Layer::Audio && !wanted.iter().any(|(l, _, w)| *w == p && *l == o.layer)
        });
        for (layer, m, play) in wanted {
            if self.opening.contains_key(&play)
                || self.failed.contains(&play)
                || self.d.video(play).is_some()
            {
                continue;
            }
            let cont = self.wanted.continues.get(&play).copied();
            // The play it goes on for shows under its ID until it is open.
            if let Some(old) = cont.and_then(|c| self.d.video(c.from)) {
                lock(&self.d.videos).insert(play, old);
            }
            self.open(layer, m, play, cont, 0.0);
        }
    }

    /// The audio layer: the new file cross-fades with the old one (its fade-in, else the
    /// show's default media fade); a cleared layer fades out (the play's fade-out, else the
    /// default).
    fn follow_audio(&mut self) {
        let default = self.data.settings.default_media_fade;
        let want = (self.wanted.audio.clone()).and_then(|m| Some((m.play?, m)));
        let keep = want.as_ref().map(|w| w.0);
        self.let_go(|o, p| o.layer == Layer::Audio && Some(p) != keep);
        let cont = keep.and_then(|p| self.wanted.continues.get(&p).copied());
        let from = cont.map(|c| c.from);
        let dropped: Vec<Arc<LiveAudio>> = {
            let mut reg = lock(&self.d.audios);
            let gone: Vec<u64> = (reg.keys())
                .filter(|k| Some(**k) != keep && Some(**k) != from)
                .copied()
                .collect();
            gone.iter().filter_map(|k| reg.remove(k)).collect()
        };
        let new = want.filter(|(p, _)| {
            self.d.live_audio(*p).is_none()
                && !self.failed.contains(p)
                && !self.opening.contains_key(p)
        });
        let replacing = !dropped.is_empty() && new.is_some();
        let cross = (new.as_ref())
            .and_then(|(_, m)| m.playback.fade_in.effective(default))
            .unwrap_or(default);
        for a in &dropped {
            let fade = if replacing {
                cross
            } else {
                a.playback.fade_out.effective(default).unwrap_or(default)
            };
            self.d.sound.engine.remove_source(a.play, fade);
        }
        if !dropped.is_empty() {
            drop_later(dropped);
        }
        let Some((play, m)) = new else { return };
        if let Some(old) = from.and_then(|f| self.d.live_audio(f)) {
            lock(&self.d.audios).insert(play, old);
        }
        let fade_in = if replacing {
            cross
        } else {
            m.playback.fade_in.effective(default).unwrap_or(0.0)
        };
        self.open(Layer::Audio, m, play, cont, fade_in);
    }

    /// Lets go of the players being opened that `which` names.
    fn let_go(&mut self, which: impl Fn(&Opening, u64) -> bool) {
        let gone: Vec<u64> = (self.opening.iter())
            .filter(|(p, o)| which(o, **p))
            .map(|(p, _)| *p)
            .collect();
        for p in gone {
            let Some(o) = self.opening.remove(&p) else {
                continue;
            };
            // (The ID it borrowed.)
            if o.layer == Layer::Audio {
                lock(&self.d.audios).remove(&p);
            } else {
                lock(&self.d.videos).remove(&p);
            }
            for (id, _) in o.ops {
                self.answer(id, Err(nothing(o.layer)));
            }
        }
    }

    /// Opens a player on a thread of its own.
    fn open(&mut self, layer: Layer, m: LiveMedia, play: u64, cont: Option<Continue>, fade: f64) {
        // A play this display never had (it was started again) goes on where it is by now.
        let line = self.wanted.playout.transports.get(&play);
        let (start, paused) = match (cont, line) {
            (Some(c), _) => (c.at, c.paused),
            (None, Some(l)) => (l.position_at(Instant::now()), l.paused),
            (None, None) => (0.0, false),
        };
        let data = &self.data;
        let path = data.content.asset_path(m.asset);
        let name = data.content.asset_name(m.asset);
        let (playback, sound) = (trimmed(data, &m), levelled(data, &m));
        let (asset, fades) = (m.asset, data.settings.default_media_fade);
        let (ch, to) = (self.d.sound.channels(), self.d.inbox.clone());
        let open = move || {
            let path: PathBuf = path.map_err(|why| anyhow::anyhow!(why))?;
            if layer == Layer::Audio {
                LiveAudio::open(play, asset, name, &path, &playback, &sound, ch, start)
                    .map(|(a, tap)| Player::Audio(Box::new(a), tap))
            } else {
                let ch = Some(ch);
                LiveVideo::open(play, asset, name, layer, &path, &playback, fades, ch, start)
                    .map(|v| Player::Video(Box::new(v)))
            }
        };
        if layer != Layer::Audio {
            // Nothing new to see yet, but with a pass now a video on a still screen shows about
            // 2 ms sooner (measured; the GPU seems to sleep otherwise).
            self.d.rerender();
        }
        let spawned = std::thread::Builder::new()
            .name("open media".into())
            .spawn(move || {
                let player = std::panic::catch_unwind(std::panic::AssertUnwindSafe(open))
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("the player failed")));
                let _ = to.send(In::Opened(Box::new(Opened { play, player })));
            });
        if let Err(e) = spawned {
            let player = Err(e.into());
            let _ = (self.d.inbox).send(In::Opened(Box::new(Opened { play, player })));
        }
        self.opening.insert(
            play,
            Opening {
                // (One that goes on came in before: its transition isn't played again.)
                change: (self.wanted.changes.get(&layer))
                    .filter(|_| line.is_none())
                    .map(|c| c.seq),
                media: m,
                layer,
                cont,
                start,
                paused,
                fade_in: fade,
                ops: Vec::new(),
            },
        );
    }

    /// A player is there, or not.
    fn opened(&mut self, o: Opened) {
        let play = o.play;
        let Some(w) = self.opening.remove(&play) else {
            // No longer wanted.
            drop_later(o.player);
            return;
        };
        // The play it goes on for ends now, open or not.
        if let Some(c) = w.cont {
            let (v, a) = (
                {
                    let mut reg = lock(&self.d.videos);
                    reg.remove(&play);
                    reg.remove(&c.from)
                },
                {
                    let mut reg = lock(&self.d.audios);
                    reg.remove(&play);
                    reg.remove(&c.from)
                },
            );
            if let Some(id) = (v.as_ref().map(|v| v.play)).or(a.as_ref().map(|a| a.play)) {
                self.d.sound.engine.remove_source(id, CONTINUE_FADE);
            }
            drop_later((v, a));
        }
        match o.player {
            Ok(p) => {
                self.start(play, &w, p);
                let now = Instant::now();
                // A play that goes on is no change of its layer.
                let change = w.change.filter(|_| w.cont.is_none());
                if let Some(seq) = change.filter(|_| w.layer != Layer::Audio) {
                    self.starts.insert(w.layer, (seq, now));
                }
                self.d.tell(FromDisplay::Opened {
                    play,
                    layer: w.layer,
                    change,
                    at: now,
                });
            }
            Err(e) => {
                self.failed.insert(play);
                let kind = if w.layer == Layer::Audio {
                    "audio"
                } else {
                    "video"
                };
                self.d.notice_keyed(
                    NoticeLevel::Warning,
                    format!(
                        "cannot play {}: {e:#}",
                        self.data.content.asset_name(w.media.asset)
                    ),
                    Some(format!("{kind}:{}", w.media.asset.0)),
                );
                self.d.tell(FromDisplay::Failed { play });
            }
        }
        for (id, op) in w.ops {
            self.transport(id, play, op);
        }
        if !self.opening.values().any(|o| o.layer != Layer::Audio) {
            self.hold = None;
        }
        self.present();
        self.returned();
        self.finish();
    }

    /// Starts an open player, its sound in the mix.
    fn start(&self, play: u64, w: &Opening, p: Player) {
        let hub = &self.d.sound;
        let now = Instant::now();
        let params = params_of(w.layer, &levelled(&self.data, &w.media));
        let fade = |own: f64| {
            if w.cont.is_some() { CONTINUE_FADE } else { own }
        };
        match p {
            Player::Video(v) => {
                match v.take_audio() {
                    Some((tap, sync)) => {
                        // Starts when its first sound is heard (the output's latency from
                        // now), so the sound starts at its first sample.
                        v.start_at(now + hub.latency(), w.start);
                        let src = PlaySource::new(tap, sync, v.sound_fade_in(), v.sound_fade_out());
                        let fade = fade(layer_fade(&self.wanted, w.layer));
                        hub.engine.add_source(play, Box::new(src), params, fade);
                    }
                    None => v.start_at(now, w.start),
                }
                if w.paused {
                    v.pause(now);
                }
                lock(&self.d.videos).insert(play, Arc::from(v));
            }
            Player::Audio(a, tap) => {
                a.start_at(now + hub.latency(), w.start);
                if w.paused {
                    a.pause(now);
                }
                let src = PlaySource::new(tap, a.sync(), 0.0, None);
                hub.engine
                    .add_source(play, Box::new(src), params, fade(w.fade_in));
                lock(&self.d.audios).insert(play, Arc::from(a));
            }
        }
    }

    /// Puts what is wanted on the screens, as far as it can be drawn.
    fn present(&mut self) {
        if self.hold.is_some() {
            return;
        }
        let (mut data, mut state) = (self.data.clone(), self.wanted.clone());
        for (layer, (seq, at)) in &self.starts {
            if let Some(c) = state.changes.get_mut(layer).filter(|c| c.seq == *seq) {
                c.at = *at;
            }
        }
        for slot in [&mut state.media, &mut state.slide_media, &mut state.audio] {
            if let Some(m) = slot
                && m.play.is_some_and(|p| self.failed.contains(&p))
            {
                m.play = None;
            }
        }
        // Layers whose video isn't open yet keep what they had.
        let late: Vec<Layer> = (self.opening.values())
            .filter(|o| o.layer != Layer::Audio && o.cont.is_none())
            .map(|o| o.layer)
            .collect();
        if !late.is_empty() {
            let (old, before) = self.d.now();
            for l in late {
                state.keep_layer(l, &before);
            }
            data = Arc::new(joined(&data, &old));
        }
        state.captions = self.d.captions.shown(Instant::now());
        // Before the state goes out, so the render thread finds the plays.
        self.follow_sounds(&data, &state);
        self.d.show(data, state);
        self.retire_videos();
        self.tell_plays();
    }

    /// Drops the videos nothing refers to any more, once the state without them is out: the
    /// render thread never finds a play missing that it still draws.
    fn retire_videos(&self) {
        let shown = self.d.state();
        let keep: HashSet<u64> = [&shown, &self.wanted]
            .into_iter()
            .flat_map(|s| [&s.media, &s.slide_media])
            .filter_map(|m| m.as_ref()?.play)
            .chain(self.opening.values().filter_map(|o| Some(o.cont?.from)))
            .collect();
        let dropped: Vec<Arc<LiveVideo>> = {
            let mut reg = lock(&self.d.videos);
            let gone: Vec<u64> = reg.keys().filter(|k| !keep.contains(k)).copied().collect();
            gone.iter().filter_map(|k| reg.remove(k)).collect()
        };
        // Their sound fades out with the layer's change (a cut: a short de-click ramp).
        for v in &dropped {
            let fade = layer_fade(&self.wanted, v.layer);
            self.d.sound.engine.remove_source(v.play, fade);
        }
        if !dropped.is_empty() {
            drop_later(dropped);
        }
    }

    /// The sounds of a state that is about to show: its slide's video elements, the live
    /// source, the audio inputs.
    fn follow_sounds(&mut self, data: &Arc<ShowData>, state: &ShowState) {
        self.sync_elements(data, state);
        let want = (state.video_input.as_ref()).map(|v| (v.source.clone(), v.audio.clone()));
        live_sound::sync(&self.d, want, layer_fade(state, Layer::VideoInput));
        let hub = &self.d.sound;
        hub.inputs.configure(&hub.engine, data);
        hub.inputs.sync(&hub.engine, data, &state.audio_inputs);
    }

    fn sync_elements(&mut self, data: &Arc<ShowData>, state: &ShowState) {
        let step0 = self.step0.follow(data, state);
        let (wanted, recheck) =
            element_video::sounding(&self.d, data, state, step0, Instant::now());
        self.recheck = recheck;
        let change = state.changes.get(&Layer::Slide);
        element_video::sync_plays(
            &self.d,
            data,
            wanted,
            layer_fade(state, Layer::Slide),
            change.map_or(0, |c| c.seq),
            change.map(|c| c.at),
        );
    }

    /// The element sounds of what shows, looked at again.
    fn element_sounds(&mut self) {
        let (data, state) = self.d.now();
        self.sync_elements(&data, &state);
    }

    fn captions(&mut self) {
        let (data, mut state) = self.d.now();
        let shown = self.d.captions.shown(Instant::now());
        if shown != state.captions {
            state.captions = shown;
            self.d.show(data, state);
        }
    }

    fn tick(&mut self) {
        if let Some(k) = &self.keeper {
            // (Those that are about to go on, too.)
            let captures = (self.resume.clone()).unwrap_or_else(|| self.d.gateways.captures());
            k.now(&self.plays, captures, &self.guard);
        }
        self.captions();
        let (data, state) = self.d.now();
        // A timer that ran out shows or hides elements with a timer condition, a video's end
        // those with a media condition: so are their video elements' sounds.
        let timers: Vec<TimerRunState> = if data.content.timers.is_empty() {
            Vec::new()
        } else {
            let t = state.timers.states(&data.content.timers, Clock::now());
            t.iter().map(|t| t.state).collect()
        };
        let playing = !self.plays.is_empty() && !lock(&self.d.element_plays).is_empty();
        if std::mem::replace(&mut self.timers, timers.clone()) != timers || playing {
            self.sync_elements(&data, &state);
        }
        if self.told_status.elapsed() >= STATUS {
            self.tell_status(true);
        }
    }

    /// Tells the states that are done.
    fn finish(&mut self) {
        let opening = &self.opening;
        let (done, waits) = std::mem::take(&mut self.waits)
            .into_iter()
            .partition::<Vec<_>, _>(|w| {
                !w.configuring && !w.plays.iter().any(|p| opening.contains_key(p))
            });
        self.waits = waits;
        if done.is_empty() {
            return;
        }
        // First how everything is by now.
        self.tell_plays();
        self.tell_status(false);
        for w in done {
            self.d.tell(FromDisplay::Done { seq: w.seq });
        }
    }

    fn tell_plays(&mut self) {
        let now = Instant::now();
        let line = |play, line: crate::playout::Transport| {
            let old = self.plays.iter().find(|p| p.play == play);
            old.map_or(line, |o| o.line.or(line))
        };
        let mut plays: Vec<PlayNow> = Vec::new();
        for (id, v) in lock(&self.d.videos).iter() {
            // (One lent to a play that is being opened tells of itself.)
            if *id == v.play {
                plays.push(PlayNow {
                    play: *id,
                    layer: v.layer,
                    line: line(*id, of_video(v, now)),
                    end: v.end(),
                    state: v.state_at(now),
                    hw: v.player.info().hw,
                });
            }
        }
        for (id, a) in lock(&self.d.audios).iter() {
            if *id == a.play {
                plays.push(PlayNow {
                    play: *id,
                    layer: Layer::Audio,
                    line: line(*id, of_audio(a, now)),
                    end: a.end(),
                    state: a.state_at(now),
                    hw: false,
                });
            }
        }
        plays.sort_by_key(|p| p.play);
        if plays != self.plays {
            self.plays = plays.clone();
            self.d.tell(FromDisplay::Plays(plays));
        }
    }

    fn tell_status(&mut self, counters: bool) {
        let r = std::mem::take(&mut *lock(&self.d.reports));
        if !r.is_empty() {
            self.d.tell(FromDisplay::Report(r));
        }
        let now = status(&self.d);
        if counters {
            self.told_status = Instant::now();
        }
        if now != self.status {
            self.status = now.clone();
            self.d.tell(FromDisplay::Status(Box::new(now)));
        }
    }

    fn tell_meters(&mut self) {
        let hub = &self.d.sound;
        let now = Meters {
            levels: hub.engine.levels(),
            xruns: hub.engine.xruns(),
            inputs: hub.inputs.levels(),
        };
        if now != self.meters {
            self.meters = now.clone();
            self.d.tell(FromDisplay::Meters(now));
        }
    }

    fn answer(&self, id: u64, result: Result<Value, ApiError>) {
        self.d.tell(FromDisplay::Answer { id, result });
    }

    fn transport(&mut self, id: u64, play: u64, op: TransportOp) {
        if let Some(o) = self.opening.get_mut(&play) {
            o.ops.push((id, op));
            return;
        }
        let now = Instant::now();
        if let Some(v) = self.d.video(play) {
            apply!(v, op, now);
        } else if let Some(a) = self.d.live_audio(play) {
            apply!(a, op, now);
        } else {
            self.answer(id, Err(nothing(Layer::Audio)));
            return;
        }
        // (A paused video shows another picture.)
        self.d.rerender();
        self.tell_plays();
        self.answer(id, Ok(Value::Null));
    }

    fn ask(&mut self, id: u64, ask: Ask) {
        match ask {
            // Quick ones, in order with the states.
            Ask::Tone(f, seconds) => {
                self.d.sound.test_tone(f, seconds);
                self.answer(id, Ok(Value::Null));
            }
            Ask::ClearCaptions => {
                self.d.captions.clear();
                self.captions();
                self.tell_status(false);
                self.answer(id, Ok(Value::Null));
            }
            Ask::CaptionLine { text, is_final } => {
                self.d.captions.line(&text, is_final);
                self.captions();
                self.tell_status(false);
                self.answer(id, Ok(Value::Null));
            }
            // The others take as long as they take, side by side.
            ask => {
                let d = self.d.clone();
                self.rt.spawn_blocking(move || {
                    let result = reply(&d, ask);
                    d.tell(FromDisplay::Answer { id, result });
                });
            }
        }
    }
}

/// Whether `s` has play `p`.
fn wants(s: &ShowState, p: u64) -> bool {
    [&s.media, &s.slide_media, &s.audio]
        .into_iter()
        .flatten()
        .any(|m| m.play == Some(p))
}

fn nothing(layer: Layer) -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        match layer {
            Layer::Audio => "nothing is playing",
            _ => "no video is live",
        },
    )
}

fn of_video(v: &LiveVideo, now: Instant) -> crate::playout::Transport {
    crate::playout::Transport {
        at: now,
        time: v.time_at(now),
        rate: v.clock().rate(),
        paused: v.clock().is_paused(),
        looping: v.looping(),
        length: v.region_len(),
    }
}

fn of_audio(a: &LiveAudio, now: Instant) -> crate::playout::Transport {
    crate::playout::Transport {
        at: now,
        time: a.time_at(now),
        rate: a.rate(),
        paused: a.state_at(now) == PlaybackState::Paused,
        looping: a.looping(),
        length: a.region_len(),
    }
}

/// How the display is.
fn status(d: &DisplaySide) -> Status {
    let screens = (d.screens().iter())
        .map(|rt| {
            let (fps, ms) = {
                let st = lock(&rt.stats);
                (st.fps, st.last_render_ms)
            };
            let screen = rt.screen();
            protocol::ScreenState {
                id: screen.id,
                name: screen.name.clone(),
                role: crate::show::screen_role(&screen),
                enabled: true,
                width: screen.size.width.round().max(1.0) as u32,
                height: screen.size.height.round().max(1.0) as u32,
                frame_rate: screen.frame_rate,
                measured_fps: (fps * 10.0).round() / 10.0,
                last_render_ms: ms.map(|m| (m * 10.0).round() / 10.0),
                test_pattern: None,
                outputs: rt.outputs().iter().map(|o| o.state(&screen)).collect(),
                signage: match &screen.kind {
                    model::ScreenKind::Signage { channel } => Some(channel.clone()),
                    _ => None,
                },
            }
        })
        .collect();
    Status {
        adapter: lock(&d.adapter).clone(),
        screens,
        displays: d.displays.list(),
        display_backend: d.displays.backend().to_string(),
        display_problem: d.displays.problem(),
        sound: d.sound.now(),
        inputs: d.sound.inputs.devices_now(),
        captions: d.captions.state(),
        recording: d.gateways.recording(),
        streaming: d.gateways.streaming(),
    }
}

/// Answers a question that may take a while.
fn reply(d: &Arc<DisplaySide>, ask: Ask) -> Result<Value, ApiError> {
    fn json<T: serde::Serialize>(v: T) -> Result<Value, ApiError> {
        serde_json::to_value(v).map_err(internal)
    }
    fn internal(e: impl std::fmt::Display) -> ApiError {
        ApiError::new(ErrorCode::Internal, e.to_string())
    }
    match ask {
        Ask::Tone(..) | Ask::ClearCaptions | Ask::CaptionLine { .. } => json(()),
        Ask::CaptionsConfig => json(d.captions.config()),
        Ask::SaveCaptions(c) => {
            json((d.captions.save(*c)).map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?)
        }
        Ask::CaptionModels => json(d.captions.models()),
        Ask::CaptionGpus => {
            json((d.captions.gpus()).map_err(|e| internal(format!("listing the GPUs: {e}")))?)
        }
        Ask::AudioDevices => {
            let open = d.sound.engine.status().open;
            let list = (audio::device::list(Some(&open)).into_iter())
                .map(|d| protocol::AudioDeviceInfo {
                    name: d.name,
                    description: d.description,
                    available: d.available,
                    problem: d.problem,
                    channels: d.channels,
                })
                .collect::<Vec<_>>();
            json(list)
        }
        Ask::Sources => json(d.live_sources.list()),
        Ask::SourcePicture { source, width } => {
            let Some(f) = d.live_sources.thumbnail(&source) else {
                return json(None::<Jpeg>);
            };
            let mut out = Vec::new();
            let quality = crate::pictures::SMALL_QUALITY;
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
                .encode_image(&f.to_rgb(width))
                .map_err(internal)?;
            json(Some(Jpeg(out)))
        }
        Ask::Preview {
            screen,
            width,
            seen,
        } => {
            let latest = d.screen(screen).and_then(|rt| lock(&rt.latest).clone());
            json((d.previews.newer(screen, width, latest, seen)).map_err(internal)?)
        }
        Ask::Numbers => json(numbers(d)),
        Ask::IdentifyDisplay(id) => json(identify(d, &id)?),
        Ask::Capture(c) => capture(d, c),
    }
}

fn numbers(d: &DisplaySide) -> Numbers {
    use std::sync::atomic::Ordering::Relaxed;
    let screens = (d.screens().iter())
        .map(|rt| {
            let st = lock(&rt.stats).clone();
            let outputs = rt.outputs();
            let dropped = outputs.iter().map(|o| o.stats.dropped.load(Relaxed));
            protocol::ScreenPacing {
                id: rt.id,
                name: rt.screen().name.clone(),
                ticks: st.ticks,
                late_ticks: st.late_ticks,
                late_renders: st.late_renders,
                renders: st.renders,
                max_render_ms: st.max_render_ms,
                p95_render_ms: st.percentiles().map(|p| p.1),
                frames_dropped: dropped.sum(),
            }
        })
        .collect();
    let videos = (lock(&d.videos).values())
        .map(|v| {
            let p = v.player.stats();
            protocol::VideoStats {
                name: v.name.clone(),
                shown: p.shown,
                skipped: p.skipped,
                late: p.late,
                errors: p.errors,
            }
        })
        .collect();
    let caches = (lock(&d.render_caches).iter())
        .map(|c| protocol::CacheSize {
            name: c.name.to_string(),
            entries: c.entries,
            bytes: c.bytes,
        })
        .collect();
    Numbers {
        screens,
        videos,
        caches,
        xruns: d.sound.engine.xruns(),
    }
}

/// A display no output uses shows its name full screen for a few seconds.
fn identify(d: &Arc<DisplaySide>, id: &str) -> Result<(), ApiError> {
    let conflict = |m: String| ApiError::new(ErrorCode::Conflict, m);
    let gone = |m: &str| ApiError::new(ErrorCode::Unavailable, m);
    let on = crate::displays::identify_check(&d.displays, &d.configuration().outputs, id)
        .map_err(|(code, m)| ApiError::new(code, m))?;
    let mode = (on.resolve_mode(None))
        .ok_or_else(|| conflict(format!("{} reports no modes", on.connector)))?;
    let (w, h) = (mode.width, mode.height);
    let lines = crate::displays::identify_lines(&on, mode);
    let (reply, rx) = tokio::sync::oneshot::channel();
    let job = crate::drawing::ThumbJob {
        slide: render::patterns::identify_overlay(&lines, (w, h)).slide,
        canvas: model::Size::new(w as f64, h as f64),
        background: None,
        width: w,
        height: h,
        interactive: true,
        transparent: false,
        reply,
    };
    if !d.send_render(engine::Cmd::Picture(Box::new(job))) {
        return Err(gone("the renderer is not running"));
    }
    let frame = (rx
        .blocking_recv()
        .map_err(|_| gone("the renderer stopped"))?)
    .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?;
    crate::displays::identify_show(d.clone(), on, mode, frame)
        .map_err(|e| conflict(format!("{e:#}")))
}

fn capture(d: &Arc<DisplaySide>, c: Capture) -> Result<Value, ApiError> {
    let g = &d.gateways;
    let err = |(code, m): crate::gateways::GwError| ApiError::new(code, m);
    let status = || g.status(d);
    let r = match c {
        Capture::Settings => serde_json::to_value(g.settings()),
        Capture::Status => serde_json::to_value(status()),
        Capture::SetRecording(r) => serde_json::to_value(g.set_recording(r).map_err(err)?),
        Capture::AddTarget(t) => serde_json::to_value(g.add_target(t).map_err(err)?),
        Capture::UpdateTarget(id, t) => serde_json::to_value(g.update_target(&id, t).map_err(err)?),
        Capture::DeleteTarget(id) => serde_json::to_value(g.delete_target(&id).map_err(err)?),
        Capture::StartStream(id, screen) => {
            serde_json::to_value(g.start_stream(d, &id, screen).map_err(err)?)
        }
        Capture::StopStream(id) => {
            g.stop_stream(&id).map_err(err)?;
            serde_json::to_value(status())
        }
        Capture::StartRecording(screen) => {
            serde_json::to_value(g.start_recording(d, screen).map_err(err)?)
        }
        Capture::StopRecording => {
            g.stop_recording().map_err(err)?;
            serde_json::to_value(status())
        }
        Capture::SplitRecording => serde_json::to_value(g.split_recording(d).map_err(err)?),
        Capture::Run(op) => {
            (g.run(d, &op)).map_err(|why| ApiError::new(ErrorCode::Conflict, why))?;
            serde_json::to_value(())
        }
    };
    d.status_changed.notify_one();
    r.map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// The thread that plays the signage channels.
pub fn signage(d: &Arc<DisplaySide>) -> std::io::Result<std::thread::JoinHandle<()>> {
    let (tx, rx) = std::sync::mpsc::channel();
    *lock(&d.programme_changed) = Some(tx);
    let d = Arc::downgrade(d);
    std::thread::Builder::new()
        .name("signage".into())
        .spawn(move || {
            while let Ok(()) | Err(RecvTimeoutError::Timeout) =
                rx.recv_timeout(crate::signage::TICK)
            {
                while rx.try_recv().is_ok() {}
                let Some(d) = d.upgrade() else { break };
                let p = lock(&d.programme).clone();
                let data = d.configuration();
                // No longer the site's server: the screens go blank rather than freeze on their
                // last frame (H02-8).
                let dirty = if p.managed {
                    let (at, now) = (Instant::now(), chrono::Local::now());
                    d.signage.tick(&p, &data, now, at)
                } else {
                    d.signage.stand_down()
                };
                if dirty {
                    d.rerender();
                }
                let sounds = lock(&d.signage.sounds).clone();
                element_video::sync_signage_plays(&d, &data, sounds);
            }
        })
}
