//! # `vesper-show` — the show as control and the display both know it
//!
//! The Vesper server is two sides (`docs/DISPLAY-PROGRAM-DESIGN.md`): control (the crate
//! `vesper-server`: the API, the documents, the show actor) and the display (`vesper-display`:
//! players, sound, screens, outputs). This crate is what both are built on; it plays and draws
//! nothing and reaches neither.
//!
//! - [`show`]: what is live and the commands that change it, and how a screen turns the state
//!   into layers; with [`timers`], [`live`] (live data in slides), [`stage`], [`playout`]
//!   (levels and transport), and [`signage`] (what a channel shows when).
//! - [`element_video`], [`live_sources`], [`captions`], [`audio_inputs`], [`communication`]:
//!   what a state wants of players, receivers, the caption lines, devices and other machines.
//! - [`bundle`]: the documents a display needs for a state, sent once each; [`shadow`] checks
//!   them against the full documents.
//! - [`wire`]: what control and the display say to each other.

pub mod audio_inputs;
pub mod bundle;
pub mod captions;
pub mod communication;
pub mod element_video;
pub mod live;
pub mod live_sources;
pub mod playout;
pub mod shadow;
pub mod show;
pub mod signage;
pub mod stage;
pub mod timers;
pub mod wire;

pub use vesper_codex::{data, store};
pub use vesper_core::lock;
