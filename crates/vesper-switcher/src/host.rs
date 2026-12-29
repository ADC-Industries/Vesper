//! What the switcher needs of the server it belongs to: one trait, [`Host`]. The switcher
//! never knows the server's types. What it tells everybody (its status, its streams, its
//! levels) goes out as events, on the channel it is given ([`Service::load`]).
//!
//! Any call may be made from any of the switcher's threads, some may block (said where).
//!
//! [`Service::load`]: super::Service::load

use super::transept::{DocChange, Documents};
use idn_open_protocol::node::Node;
use idn_open_protocol::shq::Plane;
use model::ScreenId;
use protocol::{ApiError, PatchTranseptSoundLevel, TranseptCantorMix};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vesper_core::sound::ProgramSound;

/// A GPU device to composite on.
pub type Gpu = (wgpu::Device, wgpu::Queue);

/// What the engine is handed at each start: where it finds and announces sources, the GPU
/// device and the machine's IDN Node.
#[derive(Clone, Default)]
pub struct Discovery {
    /// Announce and browse on mDNS.
    pub mdns: bool,
    /// The site's discovery server while this box is in another server's site.
    pub server: Option<String>,
    /// The process's wgpu device and queue, when they are a hardware GPU's (`None`: the
    /// engine composites on the CPU).
    pub gpu: Option<Gpu>,
    /// This machine's IDN Node, when the server has one.
    pub node: Option<Arc<Node>>,
    /// The machine is to have a Node: with none in `node` it is late, and the engine's
    /// outputs take no receiver until it came
    /// ([`Transept::node_came`](super::transept::Transept::node_came)).
    pub node_awaited: bool,
}

impl std::fmt::Debug for Discovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Discovery")
            .field("mdns", &self.mdns)
            .field("server", &self.server)
            .field("gpu", &self.gpu.is_some())
            .field("node", &self.node.is_some())
            .finish()
    }
}

/// Where a screen's pictures are.
pub trait ScreenPlace: Send {
    /// The port of the IDN source on this machine (`None`: not there yet).
    fn port(&self) -> Option<u16>;
}

/// One of the server's screens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenInfo {
    pub id: ScreenId,
    pub name: String,
    /// It is shown (not turned off in its settings).
    pub on: bool,
}

/// A picture of a screen.
pub struct ScreenPicture {
    /// When it is shown.
    pub shown: Instant,
    pub width: usize,
    pub height: usize,
    /// The screen's pictures a second (numerator, denominator).
    pub rate: (u32, u32),
    /// Y', Cb, Cr (4:2:2, BT.709, limited range) and, from a transparent screen, its straight
    /// alpha (full range).
    pub planes: Vec<Plane>,
}

/// A screen's pictures as they come. Dropped by who took it when they stop.
pub trait ScreenPictures: Send {
    /// Waits up to `timeout` for the next one. (One that stands still comes again now and then;
    /// none while nobody shows the screen.)
    fn next(&mut self, timeout: Duration) -> Option<ScreenPicture>;
}

/// What the switcher needs of its server (see the module docs).
pub trait Host: Send + Sync {
    /// Where the engine finds and announces sources, its GPU device, the machine's Node.
    fn discovery(&self) -> Discovery;

    // ---- what Vesper shows and plays ----

    /// The pictures of Vesper screen `screen`, for as long as this is held (`None`: there are
    /// none to have).
    fn screen(&self, screen: &str) -> Option<Box<dyn ScreenPlace>>;

    /// The pictures of `screen` from now on, every one of them (`None`: there are none to have).
    fn screen_pictures(&self, screen: ScreenId) -> Option<Box<dyn ScreenPictures>>;

    /// This server's screens, in order.
    fn screens(&self) -> Vec<ScreenInfo>;

    /// `screen` is one of this server's screens.
    fn has_screen(&self, screen: &str) -> bool;

    /// Vesper's program sound from now on (`None`: there is none to have).
    fn program_sound(&self) -> Option<Box<dyn ProgramSound>>;

    /// The instant the screens' frame grids are counted from.
    fn zero(&self) -> Instant;

    // ---- the library ----

    /// The file of media asset `media`, an image (`Err`: why not).
    fn still_path(&self, media: &str) -> Result<PathBuf, String>;

    /// Transept's documents (scenes made here, titles) in the collection this box shows
    /// (`None`: no collection, as in unit tests; the library is then kept in the settings
    /// file whole).
    fn documents(&self) -> Option<Documents>;

    /// Writes Transept's documents into the collection this box shows (blocking): through the
    /// Codex writer, or forwarded to the site's Codex on a show box (`503` while it can't be
    /// reached).
    fn write_documents(&self, changes: Vec<DocChange>) -> Result<(), ApiError>;

    // ---- people ----

    /// Tells the operators `message`, in place of the last one with the same `key`: what became
    /// of the streams and recordings after the switcher ended by itself, or of a full disk.
    fn notice(&self, key: &'static str, message: String);

    // ---- the sound desk ----

    /// Vesper Cantor's desk: while it runs, the stream is mixed there (`None`: this server
    /// has none).
    fn desk(&self) -> Option<Arc<dyn Desk>>;
}

/// A desk's buses as they come: a block of each (left and right) and its rate.
pub type BusBlocks = Box<dyn Fn(&[[&[f32]; 2]], u32) + Send + Sync>;

/// Vesper Cantor's sound desk, as the stream's mix uses it. The calls block.
pub trait Desk: Send + Sync {
    /// The desk runs.
    fn running(&self) -> bool;

    /// Grows with every change of the desk.
    fn version(&self) -> u64;

    /// The stream mix strip, with the vertical version's `bus`.
    fn stream_view(&self, bus: &str) -> Option<TranseptCantorMix>;

    /// A move on it: of source `id`, or the master (`None`).
    fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError>;

    /// Each desk channel's peak and RMS after its fader.
    fn stream_meters(&self) -> Vec<(String, f64, f64)>;

    /// The outputs carrying each of `buses` (`None`: not all are).
    fn bus_outputs(&self, buses: &[String]) -> Option<Vec<[usize; 2]>>;

    /// `buses` as sound: `f` gets each block, until the tap is dropped.
    fn tap(&self, buses: &[String], f: BusBlocks) -> Result<Box<dyn DeskTap>, ApiError>;
}

/// The desk's buses tapped ([`Desk::tap`]); dropped, it stops.
pub trait DeskTap: Send {
    /// The desk's sound still comes; else let go of it and tap again.
    fn alive(&self) -> bool;
    fn buses(&self) -> &[String];
    fn outputs(&self) -> &[[usize; 2]];
    /// Stops it and frees the outputs patched for it.
    fn release(self: Box<Self>);
}
