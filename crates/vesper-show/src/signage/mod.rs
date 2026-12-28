//! Signage as it plays: which item of a channel is on ([`playing`], [`schedule`]) and its
//! slides ([`compose`], [`tokens`], [`icons`]). The server keeps the channels, reads the feeds
//! and the weather, and sends them as a [`Programme`].

pub mod compose;
pub mod feeds;
pub mod icons;
pub mod playing;
pub mod schedule;
pub mod tokens;
pub mod weather;

pub use playing::{Playing, Programme, TICK};
