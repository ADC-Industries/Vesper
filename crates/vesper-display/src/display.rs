//! The display side: everything that is seen and heard.
//!
//! [`DisplaySide`] holds the players, the mixer, the renderer's screens, the outputs, the
//! captions, the recording and the streams. It knows no documents of its own: a thread
//! ([`crate::follow`]) takes the show states control sends ([`crate::wire`]), with the
//! documents they name, and makes the screens and the sound follow. What it has to say goes
//! back through [`DisplaySide::tell`].
//!
//! Nothing here can reach the control side, and control reaches nothing here but through the
//! connection (control's end is `vesper-server`'s `display_link`). Pictures and sound for other
//! programs of this server go as private IDN sources ([`crate::lent`]).

use crate::data::ShowData;
use crate::engine::{Cmd, Engine, ScreenStats};
use crate::outputs::{self, DevOutputs};
use crate::show::ShowState;
use crate::signage::{Playing, Programme};
use crate::wire::{FromDisplay, Report, ToDisplay};
use crate::{
    captions, displays, element_video, gateways, live_sound, live_sources, lock, playback,
};
use crate::{pictures, sound};
use model::Screen;
use protocol::NoticeLevel;
use render::{RenderedFrame, RendererOptions};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use vesper_programs::local::{Address, Listener};
use vesper_programs::talk::{Key, Place};

/// Per-screen runtime shared between the render thread, the screen's clock thread and the
/// previews. Lives as long as the screen exists and is enabled; its configuration can change
/// underneath (see [`engine::apply_config`]).
pub struct ScreenRuntime {
    /// The screen's ID.
    pub id: model::ScreenId,
    config: RwLock<Screen>,
    /// Latest rendered frame.
    pub latest: Mutex<Option<Arc<RenderedFrame>>>,
    /// Until then, or its first whole picture of what was on before a crash, nobody gets one
    /// ([`outgoing`](Self::outgoing)).
    pub waits: Mutex<Option<std::time::Instant>>,
    /// Told when there is a newer one.
    pub drawn: Condvar,
    /// Live numbers.
    pub stats: Mutex<ScreenStats>,
    /// Its outputs (the clock offers frames to each one that has no clock of its own).
    pub outputs: Mutex<Vec<Arc<outputs::OutputRuntime>>>,
    /// Tells the clock thread to stop.
    pub stop: AtomicBool,
    /// The clock thread.
    pub clock: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// The screen shows an animated test pattern: its clock asks for a render every tick.
    pub animated: AtomicBool,
}

impl ScreenRuntime {
    /// A runtime for `screen` (no clock, no outputs yet).
    pub fn new(screen: Screen) -> Self {
        ScreenRuntime {
            id: screen.id,
            config: RwLock::new(screen),
            latest: Mutex::new(None),
            waits: Mutex::new(None),
            drawn: Condvar::new(),
            stats: Mutex::new(ScreenStats::default()),
            outputs: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            clock: Mutex::new(None),
            animated: AtomicBool::new(false),
        }
    }

    /// The screen's current configuration.
    pub fn screen(&self) -> Screen {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The screen's frame rate.
    pub fn frame_rate(&self) -> model::FrameRate {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .frame_rate
    }

    /// The latest frame, for whoever shows it: none yet while what was on before a crash is
    /// still being put together, so that nobody sees black, or half of it, in between.
    pub fn outgoing(&self) -> Option<Arc<RenderedFrame>> {
        {
            let mut w = lock(&self.waits);
            if let Some(until) = *w {
                if std::time::Instant::now() < until {
                    return None;
                }
                *w = None;
            }
        }
        lock(&self.latest).clone()
    }

    pub fn set_screen(&self, screen: Screen) {
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = screen;
    }

    /// Snapshot of the outputs.
    pub fn outputs(&self) -> Vec<Arc<outputs::OutputRuntime>> {
        lock(&self.outputs).clone()
    }
}

/// What the follower's thread hears.
pub enum In {
    /// Control is there, new: it knows nothing of what was said before.
    Connected,
    /// From control.
    Told(ToDisplay),
    /// What the run before this one, which crashed, had on.
    Before(Box<crate::kept::Before>),
    /// A player is open, or can't be opened.
    Opened(Box<crate::follow::Opened>),
    /// The screens and outputs run as this state (its number) has them.
    Configured(u64),
    /// How something is may have changed.
    Status,
    /// The caption lines, or the captions engine.
    Captions,
    /// The display stops.
    Stop,
}

/// Whom a [`Knock`] wakes, and what they hear.
type Rings = (Sender<In>, fn() -> In);

/// A bell: rung any number of times, heard once.
#[derive(Default)]
pub struct Knock {
    rung: AtomicBool,
    to: OnceLock<Rings>,
}

impl Knock {
    fn bind(&self, to: Sender<In>, what: fn() -> In) {
        let _ = self.to.set((to, what));
        self.notify_one();
    }

    /// Rings it.
    pub fn notify_one(&self) {
        if let Some((to, what)) = self.to.get()
            && !self.rung.swap(true, Ordering::AcqRel)
        {
            let _ = to.send(what());
        }
    }

    /// It was heard; from now on it rings again.
    pub fn heard(&self) {
        self.rung.store(false, Ordering::Release);
    }
}

/// What the display is started with.
#[derive(Clone, Debug)]
pub struct Options {
    /// The data folder: the captions' and the recordings' settings are the display's own.
    pub data_dir: PathBuf,
    /// Development outputs from the command line.
    pub dev: DevOutputs,
    /// The renderer's.
    pub renderer: RendererOptions,
    /// Audio device to use instead of the configured one.
    pub audio_device: Option<String>,
    /// The audio device's settings to start with (the first state has them too).
    pub sound: model::AudioDeviceConfig,
    /// Where display outputs come from (`None`: this platform's).
    pub displays: Option<Arc<dyn displays::DisplaySource>>,
    /// How the captions' speech engine runs.
    pub captions: captions::CaptionsOptions,
    /// Where it keeps what it shows, for a run after a crash ([`crate::kept`]; `None`: nowhere).
    pub keep: Option<PathBuf>,
}

/// The display side (see the [module docs](self)).
pub struct DisplaySide {
    /// The documents and the state on the screens, always from the same moment.
    now: Mutex<(Arc<ShowData>, ShowState)>,
    version: AtomicU64,
    /// The newest documents, for the screens and outputs ([`engine::apply_config`]).
    configuration: Mutex<Arc<ShowData>>,
    /// Running screens in sort order (replaced as a whole when the configuration changes).
    screens: RwLock<Arc<Vec<Arc<ScreenRuntime>>>>,
    /// Command-line development outputs (added to every screen, including new ones).
    pub dev: DevOutputs,
    /// Serializes configuration changes of the engine.
    pub config_lock: Mutex<()>,
    /// The GPU adapter the renderer uses (set once the renderer is up).
    pub adapter: Mutex<Option<render::AdapterSummary>>,
    /// The renderer's cache sizes, published by the render thread every few seconds
    /// (`/server/stats`).
    pub render_caches: Mutex<Vec<render::CacheSize>>,
    /// The renderer's image decoder (set once the renderer is up; counters for diagnostics
    /// and tests).
    pub decoder: OnceLock<Arc<render::ImageDecoder>>,
    pub wake: Mutex<Sender<Cmd>>,
    /// Video players by play ID (see [`playback`]).
    pub videos: Mutex<HashMap<u64, Arc<playback::LiveVideo>>>,
    /// Plays of the audio layer by play ID.
    pub audios: Mutex<HashMap<u64, Arc<sound::LiveAudio>>>,
    /// Video elements of the live slide playing with sound (see [`element_video`]).
    pub element_plays: element_video::ElementPlays,
    /// The video-input layer's live source whose sound plays (see [`live_sound`]).
    pub live_sound: Mutex<Option<live_sound::Playing>>,
    /// The audio bus.
    pub sound: sound::Hub,
    /// Live network video sources and their receivers (see [`live_sources`]).
    pub live_sources: live_sources::LiveSources,
    /// The box's physical displays (see [`displays`]).
    pub displays: displays::Displays,
    /// The "Keep in step" groups of IDN outputs and their senders (see [`outputs::StepGroups`]).
    pub step_groups: Arc<outputs::StepGroups>,
    /// Live captions (see [`captions`]).
    pub captions: captions::Hub,
    /// Recording and streaming screens (see [`gateways`]).
    pub gateways: gateways::Gateways,
    /// The signage channels as they play.
    pub signage: Playing,
    /// What they play.
    pub programme: Mutex<Arc<Programme>>,
    /// Told when the programme changed.
    pub programme_changed: Mutex<Option<Sender<()>>>,
    /// Control wants to know when the render thread is done with each pass
    /// ([`FromDisplay::Pass`]).
    pub tell_passes: AtomicBool,
    /// The pass over the screens under way began then.
    pub pass_began: Mutex<Option<std::time::Instant>>,
    /// When a moving screen needs the next pass (`None`: nothing moves).
    pub next_pass: Mutex<Option<std::time::Instant>>,
    /// What was on before a crash is being put together again: new screens wait until then for
    /// their first picture ([`ScreenRuntime::outgoing`]).
    pub returning: Mutex<Option<std::time::Instant>>,
    /// All of it is there that could be opened.
    pub returned: AtomicBool,
    /// What other programs take of it.
    pub lent: crate::lent::Lent,
    pub library_fonts: Arc<render::LibraryFonts>,
    pub discovery: Mutex<Option<String>>,
    pub reports: Mutex<Report>,
    pub previews: pictures::PreviewHub,
    /// Rung when something of [`crate::wire::Status`] may have changed.
    pub status_changed: Knock,
    pub inbox: Sender<In>,
    out: UnboundedSender<FromDisplay>,
    /// Control listens ([`crate::serve`]).
    pub connected: AtomicBool,
}

impl DisplaySide {
    /// The discovery server to find network sources with.
    pub fn discovery(&self) -> Option<String> {
        lock(&self.discovery).clone()
    }

    /// Says something to control.
    ///
    /// While nobody listens only what is worth telling later is kept ([`crate::serve::keeps`]).
    pub fn tell(&self, m: FromDisplay) {
        if self.connected.load(Ordering::Acquire) || crate::serve::keeps(&m) {
            let _ = self.out.send(m);
        }
    }

    /// Something for the operators.
    pub fn notice(&self, level: NoticeLevel, message: impl Into<String>) {
        self.notice_keyed(level, message, None);
    }

    /// A notice that replaces the one with the same `key`.
    pub fn notice_keyed(
        &self,
        level: NoticeLevel,
        message: impl Into<String>,
        key: Option<String>,
    ) {
        self.tell(FromDisplay::Notice {
            level,
            message: message.into(),
            key,
        });
    }

    /// Something for the diagnostics.
    pub fn report(&self, r: Report) {
        if r.is_empty() {
            return;
        }
        lock(&self.reports).add(r);
        self.status_changed.notify_one();
    }

    /// The documents and the state on the screens.
    pub fn now(&self) -> (Arc<ShowData>, ShowState) {
        lock(&self.now).clone()
    }

    /// The documents of the state on the screens.
    pub fn data(&self) -> Arc<ShowData> {
        lock(&self.now).0.clone()
    }

    /// The state on the screens.
    pub fn state(&self) -> ShowState {
        lock(&self.now).1.clone()
    }

    /// The documents the screens and outputs are set up by.
    pub fn configuration(&self) -> Arc<ShowData> {
        lock(&self.configuration).clone()
    }

    pub fn configure(&self, data: Arc<ShowData>) {
        *lock(&self.configuration) = data;
    }

    /// The version of [`DisplaySide::now`] (and of what else is drawn).
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Puts a state on the screens.
    pub fn show(&self, data: Arc<ShowData>, state: ShowState) {
        *lock(&self.now) = (data, state);
        self.rerender();
    }

    /// Asks the render thread to plan every screen again.
    pub fn rerender(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
        self.send_render(Cmd::Wake);
    }

    /// Sends a message to the render thread (false when it is gone).
    pub fn send_render(&self, cmd: Cmd) -> bool {
        lock(&self.wake).send(cmd).is_ok()
    }

    /// The running screens, in sort order.
    pub fn screens(&self) -> Arc<Vec<Arc<ScreenRuntime>>> {
        self.screens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_screens(&self, list: Vec<Arc<ScreenRuntime>>) {
        *self.screens.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(list);
    }

    /// Screen runtime by ID.
    pub fn screen(&self, id: model::ScreenId) -> Option<Arc<ScreenRuntime>> {
        self.screens().iter().find(|s| s.id == id).cloned()
    }

    /// The live audio of a play.
    pub fn live_audio(&self, play: u64) -> Option<Arc<sound::LiveAudio>> {
        lock(&self.audios).get(&play).cloned()
    }

    /// The live video of a play.
    pub fn video(&self, play: u64) -> Option<Arc<playback::LiveVideo>> {
        lock(&self.videos).get(&play).cloned()
    }
}

/// A running display.
pub struct Display {
    /// It (tests look into it; nothing else does).
    pub side: Arc<DisplaySide>,
    engine: Option<Engine>,
    follower: Option<std::thread::JoinHandle<()>>,
    signage: Option<std::thread::JoinHandle<()>>,
    watch: tokio::sync::watch::Sender<bool>,
    /// What it says, until [`Display::serve`] takes it.
    said: Option<UnboundedReceiver<FromDisplay>>,
    serving: Option<oneshot::Sender<()>>,
}

impl Display {
    /// Starts the renderer, the sound and the threads (blocking; in a Tokio runtime). Nothing
    /// shows until control has come ([`Display::serve`]).
    pub fn start(o: Options) -> anyhow::Result<Display> {
        let before = o.keep.as_deref().and_then(crate::kept::read);
        let sound = (before.as_ref().and_then(|b| b.sound())).unwrap_or(o.sound);
        let (wake, cmds) = std::sync::mpsc::channel();
        let (inbox, heard) = std::sync::mpsc::channel();
        let (out, said) = unbounded_channel();
        let library_fonts = render::LibraryFonts::new();
        let renderer = RendererOptions {
            library_fonts: Some(library_fonts.clone()),
            ..o.renderer
        };
        let nothing = Arc::new(crate::bundle::Holder::default().nothing());
        let side = Arc::new(DisplaySide {
            now: Mutex::new((nothing.clone(), ShowState::default())),
            // (A new one after each start: nothing drawn before counts.)
            version: AtomicU64::new(vesper_clock::fresh()),
            configuration: Mutex::new(nothing),
            screens: RwLock::new(Arc::new(Vec::new())),
            dev: o.dev,
            config_lock: Mutex::new(()),
            adapter: Mutex::new(None),
            render_caches: Mutex::new(Vec::new()),
            decoder: OnceLock::new(),
            wake: Mutex::new(wake.clone()),
            videos: Mutex::default(),
            audios: Mutex::default(),
            element_plays: Default::default(),
            live_sound: Mutex::new(None),
            sound: sound::Hub::start(&sound, o.audio_device),
            live_sources: live_sources::LiveSources::default(),
            displays: displays::Displays::new(o.displays.unwrap_or_else(displays::platform_source)),
            step_groups: Arc::default(),
            captions: captions::Hub::with_options(&o.data_dir, o.captions),
            gateways: gateways::Gateways::load(&o.data_dir),
            signage: Playing::default(),
            programme: Mutex::default(),
            programme_changed: Mutex::new(None),
            tell_passes: AtomicBool::new(false),
            pass_began: Mutex::new(None),
            next_pass: Mutex::new(None),
            returning: Mutex::new(None),
            returned: AtomicBool::new(true),
            lent: Default::default(),
            library_fonts,
            discovery: Mutex::new(None),
            reports: Mutex::default(),
            previews: pictures::PreviewHub::default(),
            status_changed: Knock::default(),
            inbox: inbox.clone(),
            out,
            connected: AtomicBool::new(false),
        });
        side.live_sources.bind(Arc::downgrade(&side));
        side.captions.bind(Arc::downgrade(&side));
        // FFmpeg is probed (once per process) before the render thread makes its GPU device:
        // the probe stands up FFmpeg's own Vulkan instance and device, and creating an instance
        // while another thread renders through the Vulkan loader can crash it (see the `render`
        // crate docs, "One GPU device per process"; M-4).
        media::warm_up();
        let engine = Engine::start(side.clone(), renderer, wake, cmds)?;
        side.status_changed.bind(inbox.clone(), || In::Status);
        side.captions.changed.bind(inbox.clone(), || In::Captions);
        let keeper = match &o.keep {
            Some(folder) => Some(crate::kept::Keeper::start(folder)?),
            None => None,
        };
        if let Some(b) = before {
            tracing::info!("this program was started again: the screens go on as they were");
            let _ = inbox.send(In::Before(Box::new(b)));
        }
        let follower = {
            let (d, rt) = (side.clone(), tokio::runtime::Handle::current());
            std::thread::Builder::new()
                .name("display".into())
                .spawn(move || crate::follow::run(d, heard, rt, keeper))?
        };
        let signage = crate::follow::signage(&side)?;
        // Hot-plug of the attached displays.
        let (watch, stop) = tokio::sync::watch::channel(false);
        displays::watch(side.clone(), stop);
        Ok(Display {
            side,
            engine: Some(engine),
            follower: Some(follower),
            signage: Some(signage),
            watch,
            said: Some(said),
            serving: None,
        })
    }

    /// Listens at `place` for a control that has `key` ([`Display::serve_on`]).
    pub fn serve(&mut self, place: &Place, key: Key) -> std::io::Result<Address> {
        self.serve_on(Listener::bind(place, key)?)
    }

    /// Answers control and the server's other programs at `l` ([`crate::serve`]; once, in a
    /// Tokio runtime).
    pub fn serve_on(&mut self, l: Listener) -> std::io::Result<Address> {
        let at = l.address();
        let said = self.said.take().ok_or(std::io::ErrorKind::AlreadyExists)?;
        let (stop, stopped) = oneshot::channel::<()>();
        let routes = crate::serve::routes(self.side.clone(), said);
        tokio::spawn(async move {
            // (Until told, or dropped.)
            let stopped = async { drop(stopped.await) };
            if let Err(e) = l.serve(routes, stopped).await {
                tracing::error!("control can't reach the display any more: {e}");
            }
        });
        self.serving = Some(stop);
        Ok(at)
    }

    /// Whether the render thread has hung in one pass for so long (the GPU's driver doesn't
    /// come back): only a new start of the program helps.
    pub fn hangs(&self, longer_than: std::time::Duration) -> bool {
        lock(&self.side.pass_began).is_some_and(|t| t.elapsed() > longer_than)
    }

    /// Finishes the recording and the streams while the render thread still runs, and closes
    /// what listens (X3-1; blocking). The screens stay until [`Display::stop`].
    pub fn finish(side: &DisplaySide) {
        side.gateways.shutdown();
        side.live_sources.shutdown();
        side.captions.stop();
        side.lent.stop();
    }

    /// Stops everything (blocking): the outputs are flushed and closed.
    pub fn stop(mut self) {
        Display::finish(&self.side);
        self.halt();
        if let Some(e) = self.engine.take() {
            e.stop();
        }
    }

    fn halt(&mut self) {
        self.serving = None;
        let _ = self.watch.send(true);
        *lock(&self.side.programme_changed) = None;
        let _ = self.side.inbox.send(In::Stop);
        for t in [self.follower.take(), self.signage.take()]
            .into_iter()
            .flatten()
        {
            let _ = t.join();
        }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        self.halt();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_screen_that_comes_back_shows_nothing_until_it_is_whole() {
        let rt = ScreenRuntime::new(Screen::default());
        *lock(&rt.latest) = Some(Arc::new(RenderedFrame {
            width: 1,
            height: 1,
            data: vec![0; 4],
            alpha: model::AlphaMode::Opaque,
            sequence: 1,
        }));
        assert!(rt.outgoing().is_some(), "nothing to wait for");
        *lock(&rt.waits) = Some(Instant::now() + Duration::from_secs(60));
        assert!(rt.outgoing().is_none());
        // Not longer than that, whole or not.
        *lock(&rt.waits) = Some(Instant::now());
        assert!(rt.outgoing().is_some());
        assert!(lock(&rt.waits).is_none());
    }
}
