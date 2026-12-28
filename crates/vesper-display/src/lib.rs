//! # `vesper-display` — what the Vesper server's screens show and its speakers play
//!
//! ```text
//!  control (`vesper-server`)
//!     │ states with the documents they name      ▲ done, what plays, status, answers
//!  ═══▼═══════════ one connection (`vesper_show::wire`) ══════════════════════════════
//!  follow ──► players (playback, element_video), sound, captions, gateways, live_sources
//!     └─state─► engine: the render thread ──► one clock thread per screen ──► outputs
//! ```
//!
//! [`serve`] is this end of the connection. [`display`] holds it all; [`follow`] makes it match the states control sends. The crate
//! doesn't know the server: what it needs comes over the connection. [`lent`] is what other
//! programs take of it. The server's drawer of thumbnails uses [`drawing`] and [`pictures`].

pub mod audio_inputs;
pub mod captions;
pub mod display;
pub mod displays;
pub mod drawing;
pub mod element_video;
pub mod engine;
pub mod follow;
pub mod gateways;
pub mod kept;
pub mod lent;
pub mod live_sound;
pub mod live_sources;
pub mod outputs;
pub mod pictures;
pub mod playback;
pub mod serve;
pub mod sound;

pub use display::ScreenRuntime;
pub use vesper_core::lock;
use vesper_show::{bundle, data, live, playout, show, signage, store, timers, wire};
