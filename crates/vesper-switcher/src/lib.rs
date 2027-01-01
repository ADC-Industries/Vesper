//! # `vesper-switcher` — Vesper Transept, the livestream switcher
//!
//! IDN's `idn-switcher` engine with its cameras, scenes and titles ([`transept`]), the stream's
//! sound ([`sound`]), the streams and the recording ([`streams`]) and the apps' preview video
//! ([`video`]). Beside it, and without it: recording and streaming a Vesper screen
//! ([`gateways`]). What was on air when it ended by itself goes on at the next start ([`again`]).
//! `docs/TRANSEPT-PLAN.md` has the plan. It runs in a program of its own
//! (`docs/SWITCHER-PROGRAM-DESIGN.md`), or in the server's process (`--one-process`, tests):
//!
//! - **What it needs of the server** is behind one trait, [`Host`]. It knows none of the
//!   server's types.
//! - **What it offers** are its routes and sockets ([`api`]), which trust whoever calls them:
//!   the server checks who asks and what they may do ([`access`] says what each request
//!   needs), then passes the request on with who asks ([`vesper_core::passed::Caller`]).
//!   [`serve`] has them for the private connection between the server's programs.

// Proving wgpu's types `Send` and `Sync` (the engine is handed a GPU device, and idn-switcher's
// compositor is built in) goes deeper than the default limit of 128.
#![recursion_limit = "256"]

pub mod access;
pub mod again;
pub mod api;
pub mod gateways;
mod give_way;
pub mod host;
pub mod serve;
pub mod sound;
pub mod streams;
pub mod transept;
pub mod video;

pub use host::{
    BusBlocks, Desk, DeskTap, Discovery, Gpu, Host, ScreenInfo, ScreenPicture, ScreenPictures,
    ScreenPlace,
};

use again::Again;
use gateways::Gateways;
use protocol::{ApiError, ServerMessage, StreamingStatus, TranseptStatus, TranseptStreamsStatus};
use serde::{Deserialize, Serialize};
use sound::TranseptSound;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use streams::TranseptStreams;
use tokio::sync::broadcast;
use transept::Transept;
use video::{TranseptSource, VideoHub};

/// Compiles the engine's shaders on `gpu` into the driver's cache on disk (blocking; seconds
/// and several hundred MB when they aren't there yet), and lets them go. Returns what this GPU
/// can't run, each with why: the engine does without it. `Err`: the engine doesn't composite on
/// this GPU at all.
pub fn prepare_gpu((device, queue): Gpu) -> Result<Vec<String>, String> {
    idn_switcher::prepare_gpu_on(device, queue).map(|r| r.left_out)
}

/// What the switcher records and streams: Vesper's screens, and Transept's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Work {
    pub screens: StreamingStatus,
    pub transept: TranseptStreamsStatus,
}

/// The switcher whole (see the module docs).
pub struct Service {
    /// The engine and its cameras, scenes and titles.
    pub transept: Arc<Transept>,
    /// The sound of the streams and recordings.
    pub sound: Arc<TranseptSound>,
    /// The streams and the recording.
    pub streams: Arc<TranseptStreams>,
    /// The preview video: the streams and their subscribers.
    pub video: Arc<VideoHub>,
    /// The recording and the streams of Vesper's screens.
    pub gateways: Arc<Gateways>,
    again: Arc<Again>,
}

impl Service {
    /// The switcher of data folder `data`, as its settings say; `events`: what every app is
    /// told. Nothing runs until [`Service::start`].
    pub fn load(data: &Path, events: broadcast::Sender<Arc<ServerMessage>>) -> Service {
        let transept = Arc::new(Transept::load(data, events.clone()));
        let again = Arc::new(Again::new(data));
        let sound = Arc::new(TranseptSound::new(transept.clone(), events.clone()));
        let streams = Arc::new(TranseptStreams::load(
            data,
            transept.clone(),
            sound.clone(),
            events,
            again.clone(),
        ));
        let video = Arc::new(VideoHub::new());
        video.set_source(Arc::new(TranseptSource::new(&transept)));
        Service {
            transept,
            sound,
            streams,
            video,
            gateways: Gateways::load(data, again.clone()),
            again,
        }
    }

    /// Gives it its server and starts what always runs; the engine is started by
    /// [`Service::start_saved`].
    pub fn start(&self, host: Arc<dyn Host>) {
        self.gateways.start(host.clone());
        self.transept.set_host(host);
        self.streams.start();
        self.sound.start();
    }

    /// Transept streams or records.
    pub fn busy(&self) -> bool {
        self.streams.busy()
    }

    /// What it records and streams now.
    pub fn work(&self) -> Work {
        Work {
            screens: self.gateways.status(),
            transept: self.streams.status(),
        }
    }

    /// Turns Transept on or off (blocking). Off: its recording's files are finished and its
    /// streams closed first.
    pub fn set_enabled(&self, on: bool) -> Result<TranseptStatus, ApiError> {
        if !on {
            // (Neither is an error when there is nothing to stop.)
            let _ = self.streams.stop_streams(None);
            let _ = self.streams.stop_recording();
        }
        self.transept.set_enabled(on, &self.transept.discovery())
    }

    /// Ends the recording and the streams of Vesper's screens, the file finished (blocking).
    pub fn stop_screens(&self) {
        // (Neither is an error when one ended by itself meanwhile.)
        for s in self.gateways.status().streams {
            let _ = self.gateways.stop_stream(&s.id);
        }
        let _ = self.gateways.stop_recording();
    }

    /// Takes the settings a restore wrote (blocking).
    pub fn reload_restored(&self) {
        self.transept.reload_restored(|| self.transept.discovery());
    }

    /// The engine runs and hasn't come back for `limit` (its state, or the pictures of what
    /// streams or records): only a new start of the program helps.
    pub fn hangs(&self, limit: Duration) -> bool {
        self.transept.hangs(limit) || self.streams.hangs(limit)
    }

    /// Stops it all (blocking): the recordings' files finished and the streams closed first.
    /// `told`: somebody stopped it, so none of it goes on at the next start ([`again`]).
    pub fn shutdown(&self, told: bool) {
        self.again.end(told);
        std::thread::scope(|s| {
            s.spawn(|| self.gateways.shutdown());
            self.streams.shutdown();
        });
        self.sound.shutdown();
        self.transept.stop();
    }
}
