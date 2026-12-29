//! # `vesper-core` — what the Vesper server's parts share
//!
//! The server (`vesper-server`) is split into crates so that an edit rebuilds only its own
//! part: this crate at the bottom, the site (`vesper-site`) on top of it, and the server on
//! top of both. What lives here is what more than one of them needs:
//!
//! - [`http`]: API errors as HTTP responses and the small request/response helpers of every
//!   route module (`If-Match`, `ETag`, JSON bodies, query parameters).
//! - [`address`]: addresses with a host and a port, read one way only.
//! - [`change`]: document revisions and a refused change ([`change::ConfigError`]).
//! - [`cantor`]: where Vesper Cantor's files are (its desk writes them, settings backups hold
//!   them).
//! - [`disk`]: how much room a disk has.
//! - [`fs`]: files written atomically and durably (flushed before and after the rename).
//! - [`idn`]: IDN's refusals as API errors.
//! - [`lock`]: locks a mutex, ignoring poisoning.
//! - [`passed`]: requests one program passes on to another (the desk, the switcher): who asks,
//!   what a request needs, the open sockets.
//! - [`qr`]: a text as a QR code (SVG).
//! - [`sound`]: Vesper's program sound as the desk and the switcher take it.
//! - [`way`]: the way to another of the server's programs over HTTP.

pub mod address;
pub mod cantor;
pub mod change;
pub mod disk;
pub mod fs;
pub mod http;
pub mod idn;
pub mod passed;
pub mod qr;
pub mod sound;
pub mod way;

use std::sync::Mutex;

/// Locks a mutex, ignoring poisoning (a panicked holder leaves consistent data here).
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
