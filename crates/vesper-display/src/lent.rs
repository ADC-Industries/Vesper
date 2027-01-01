//! What the display gives other programs of this server: Vesper's program sound (the desk, the
//! switcher) and the screens' pictures (the switcher), each as an IDN source of this machine
//! only, announced and listed nowhere; and the finished caption lines (the switcher).
//!
//! | Route | |
//! |---|---|
//! | `GET /lent/sound` | [`Place`] lines: the program sound |
//! | `GET /lent/screen/{id}` | [`Place`] lines: a screen, with its alpha |
//! | `GET /lent/captions` | each finished caption line, as a JSON string |
//!
//! A source is there while somebody holds such a stream (and [`LINGER`] after), so a machine
//! without a desk and a switcher pays nothing for it. `?port=` is where the asker had it last:
//! the source is put there again if it can be, so what still listens there goes on by itself.
//!
//! Each carries as its timecode ([`audio::timecode`], one scale for all of the server's
//! programs) when it is heard or shown: equal timecodes belong together. Sound isn't held back:
//! it leaves when it is mixed, the output's latency ahead of being heard. A picture leaves when
//! it is shown: it is drawn for the screen's next tick, and until then it would be early by a
//! part of a frame that nobody taking it could know.

use crate::display::DisplaySide;
use crate::lock;
use axum::Router;
use axum::extract::{Path, Query, Request};
use axum::routing::get;
use idn_open_protocol::api::{AudioBlock, AudioOptions, Output, OutputConfig};
use model::ScreenId;
use output::{Frame, FrameSink, IdnSenderConfig, IdnSink};
use render::RenderedFrame;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, watch};
use vesper_programs::local::{self, Events};

/// The program sound's route.
pub const SOUND: &str = "/lent/sound";

/// The caption lines' route.
pub const CAPTIONS: &str = "/lent/captions";

/// A screen's route.
pub fn screen_path(id: ScreenId) -> String {
    format!("/lent/screen/{id}")
}

/// Where a source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// On 127.0.0.1.
    pub port: u16,
}

#[derive(Deserialize)]
struct Before {
    #[serde(default)]
    port: u16,
}

/// A source nobody holds any more stays so long.
const LINGER: Duration = Duration::from_secs(5);
/// One that couldn't be opened is tried again after this.
const AGAIN: Duration = Duration::from_secs(1);
/// A picture that stands still is sent again so often, for a receiver that has just come.
const STILL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Thing {
    Sound,
    Screen(ScreenId),
}

/// The sources there are now.
pub struct Lent {
    held: Mutex<HashMap<Thing, Weak<Source>>>,
    stopped: AtomicBool,
    captions: broadcast::Sender<String>,
}

impl Default for Lent {
    fn default() -> Lent {
        Lent {
            held: Mutex::default(),
            stopped: AtomicBool::new(false),
            captions: broadcast::Sender::new(64),
        }
    }
}

/// One, as long as someone holds it. Its thread ends with it.
struct Source {
    port: watch::Sender<Option<u16>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Lent {
    /// A finished caption line, for whoever listens.
    pub fn caption(&self, line: &str) {
        let _ = self.captions.send(line.to_owned());
    }

    /// The display stops: every source goes.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        for (_, s) in lock(&self.held).drain() {
            if let Some(s) = s.upgrade() {
                s.stop.store(true, Ordering::Relaxed);
            }
        }
    }

    fn hold(&self, side: &Arc<DisplaySide>, what: Thing, port: u16) -> Arc<Source> {
        let mut held = lock(&self.held);
        if let Some(s) = held.get(&what).and_then(Weak::upgrade) {
            return s;
        }
        held.retain(|_, s| s.strong_count() > 0);
        let s = Arc::new(Source {
            port: watch::Sender::new(None),
            stop: Arc::new(AtomicBool::new(self.stopped.load(Ordering::Relaxed))),
        });
        held.insert(what, Arc::downgrade(&s));
        let (d, told, stop) = (Arc::downgrade(side), s.port.clone(), s.stop.clone());
        let run = move || match what {
            Thing::Sound => sound(&d, port, &told, &stop),
            Thing::Screen(id) => screen(&d, id, port, &told, &stop),
        };
        if let Err(e) = std::thread::Builder::new().name("lent".into()).spawn(run) {
            tracing::warn!("{what:?} can't be given to the server's other programs: {e}");
        }
        s
    }
}

/// Waits before the next try, unless told to stop.
fn rest(stop: &AtomicBool) {
    for _ in 0..20 {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(AGAIN / 20);
    }
}

fn sound(
    side: &Weak<DisplaySide>,
    port: u16,
    told: &watch::Sender<Option<u16>>,
    stop: &AtomicBool,
) {
    audio::sound_thread();
    let mut said = false;
    let mut warn = |e: &dyn std::fmt::Display| {
        if !std::mem::replace(&mut said, true) {
            tracing::warn!("Vesper's sound can't be given to the server's other programs: {e}");
        }
    };
    let out = loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match open_sound(port) {
            Ok(o) => break o,
            Err(e) => warn(&format!("{e:#}")),
        }
        rest(stop);
    };
    let Some(tap) = side.upgrade().map(|d| d.sound.engine.tap()) else {
        return;
    };
    told.send_replace(Some(out.port()));
    while !stop.load(Ordering::Relaxed) {
        if let Some(b) = tap.recv_timeout(Duration::from_millis(100)) {
            if let Err(e) = send_sound(&out, &b) {
                warn(&e);
            }
            tap.recycle(b);
        }
    }
}

/// The program sound's source, at `port` if that is free.
pub fn open_sound(port: u16) -> anyhow::Result<Output> {
    let cfg = OutputConfig::new("Vesper program sound");
    output::idn::open_output(&output::idn::private_publisher()?, cfg, port)
}

/// Sends a block of it as the sound engine mixed it, its timecode the time it is heard.
pub fn send_sound(
    out: &Output,
    b: &audio::TapBlock,
) -> Result<(), idn_open_protocol::api::SendError> {
    if b.channels == 0 || b.data.len() < b.channels {
        return Ok(());
    }
    let (left, right) = (b.data.chunks_exact(b.channels))
        .map(|f| (f[0], *f.get(1).unwrap_or(&f[0])))
        .unzip();
    let block = AudioBlock::new(media::AUDIO_RATE, vec![left, right]);
    // (The timestamp stays the time of sending: by it the other side knows how long the way took.)
    let opts = AudioOptions {
        timecode: Some(b.timecode),
        ..AudioOptions::default()
    };
    out.send_audio(block, opts)
}

/// When a picture that was just drawn is shown: at the screen's next tick.
fn shown_at(drawn: Instant, rate: model::FrameRate) -> Instant {
    crate::engine::on_grid(drawn, crate::engine::period_of(rate))
}

fn screen(
    side: &Weak<DisplaySide>,
    id: ScreenId,
    port: u16,
    told: &watch::Sender<Option<u16>>,
    stop: &AtomicBool,
) {
    let mut sink: Option<IdnSink> = None;
    let mut last: Option<Arc<RenderedFrame>> = None;
    let mut said = false;
    while !stop.load(Ordering::Relaxed) {
        let Some(rt) = side.upgrade().and_then(|d| d.screen(id)) else {
            // (Off, or not there yet. What is lent keeps its last picture.)
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let fr = rt.frame_rate();
        if sink.is_none() {
            let cfg = IdnSenderConfig {
                alpha: rt.screen().alpha == model::AlphaMode::Premultiplied,
                frame_rate: fr,
                port,
                private: true,
                // (With the machine's name before it, it may have 63 characters.)
                ..IdnSenderConfig::new(format!("Vesper screen {:.8}", id.to_string()))
            };
            match IdnSink::new(cfg) {
                Ok(s) => sink = Some(s),
                Err(e) => {
                    if !std::mem::replace(&mut said, true) {
                        tracing::warn!("a screen can't be given to the switcher: {e:#}");
                    }
                    rest(stop);
                    continue;
                }
            }
        }
        if last.is_none() && rt.outgoing().is_none() {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        // The next picture, or the last one again.
        let (newest, drawn) = {
            let l = lock(&rt.latest);
            let same = |f: &mut Option<Arc<RenderedFrame>>| match (&*f, &last) {
                (Some(f), Some(l)) => Arc::ptr_eq(f, l),
                (None, _) => true,
                _ => false,
            };
            let l = (rt.drawn.wait_timeout_while(l, STILL, same))
                .unwrap_or_else(|e| e.into_inner())
                .0;
            (l.clone(), *lock(&rt.drawn_at))
        };
        let (Some(f), Some(out)) = (newest, &mut sink) else {
            continue;
        };
        // (Again: shown since long, and now.)
        let again = last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &f));
        let drawn = drawn.filter(|_| !again).unwrap_or_else(Instant::now);
        let at = shown_at(drawn, fr);
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
        let sent = out.send(&Frame {
            width: f.width,
            height: f.height,
            pixels: &f.data,
            alpha: f.alpha,
            frame_rate: fr,
            timecode: audio::timecode(at),
        });
        if let Err(e) = sent
            && !std::mem::replace(&mut said, true)
        {
            tracing::warn!("a screen's picture isn't taken for the switcher: {e:#}");
        }
        let at = Some(out.port()).filter(|p| *p != 0);
        told.send_if_modified(|p| std::mem::replace(p, at) != at);
        last = Some(f);
    }
}

/// The routes, for the display's listener.
pub fn routes(side: Arc<DisplaySide>) -> Router {
    let (s, c) = (side.clone(), side.clone());
    let captions = async move |req: Request| captions(&c, req);
    let sound = async move |Query(b): Query<Before>, req: Request| lend(&s, Thing::Sound, b, req);
    let screen = async move |Path(id): Path<ScreenId>, Query(b): Query<Before>, req: Request| {
        lend(&side, Thing::Screen(id), b, req)
    };
    Router::new()
        .route(SOUND, get(sound))
        .route(CAPTIONS, get(captions))
        .route("/lent/screen/{id}", get(screen))
}

fn captions(side: &DisplaySide, req: Request) -> axum::response::Response {
    let mut lines = side.lent.captions.subscribe();
    local::stream(req, move |s| async move {
        let (tx, rx) = mpsc::channel(16);
        let told = async {
            loop {
                match lines.recv().await {
                    Ok(line) => {
                        if tx.send(serde_json::json!(line)).await.is_err() {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        };
        tokio::select! {
            _ = Events::on(s).send(rx) => {}
            _ = told => {}
        }
    })
}

fn lend(
    side: &Arc<DisplaySide>,
    what: Thing,
    before: Before,
    req: Request,
) -> axum::response::Response {
    let side = side.clone();
    local::stream(req, move |s| async move {
        let held = side.lent.hold(&side, what, before.port);
        drop(side);
        let mut port = held.port.subscribe();
        let (tx, rx) = mpsc::channel(4);
        let told = async {
            loop {
                let now = *port.borrow_and_update();
                if let Some(port) = now
                    && tx.send(serde_json::json!(Place { port })).await.is_err()
                {
                    return;
                }
                if port.changed().await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            _ = Events::on(s).send(rx) => {}
            _ = told => {}
        }
        tokio::time::sleep(LINGER).await;
        drop(held);
    })
}
