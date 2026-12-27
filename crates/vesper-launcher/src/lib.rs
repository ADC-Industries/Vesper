//! # Vesper Launcher
//!
//! The small always-running service on every Vesper machine (`docs/LAUNCHER-PLAN.md`): it
//! installs and updates the Vesper products there from **signed packages** ([`sign`],
//! [`package`]), rolls an update back automatically when the new version doesn't come up
//! healthy ([`launcher`], [`health`]), restarts what it runs after a crash ([`install`]),
//! answers a local API for the tray app ([`api`]) and reports to the site's update channel on
//! the site's Vesper server, where Oriel's Site ▸ Updates shows every machine ([`channel`]).
//!
//! - [`config`]: the configuration file (products, install kind, keys, channel).
//! - [`sign`]: Ed25519 signatures in minisign's format; the compiled-in release keys.
//! - [`package`]: a package's signed product, version and platform.
//! - [`launcher`]: manifest, package store, update and rollback, health, report.
//! - [`install`]: apt (`apt-get install ./<pkg>.deb`), the silent NSIS installer, or a supervised folder install.
//! - [`uninstall`]: a product's NSIS uninstaller run in place, so its end and exit code are seen.
//! - [`health`]: product health checks and the machine's numbers.
//! - [`api`]: the local API on loopback.
//! - [`channel`]: the site's update channel client and the report loop.
//! - [`setup`]: the first-run wizard's state, joining the site, this machine's Launcher key.
//! - [`machine`]: what this PC does: roles (Both, Operator station, Server, Display box), the
//!   products they tick, the review of a change, plain words for a failed install.
//! - [`products`]: the choice saved and acted on: products installed and removed with their
//!   progress (resumed downloads, cancel), the server's backup, a server's site.
//! - [`restore`]: setting the PC up from a lost server's backup.
//! - [`roles`]: acting on the machine's roles (the Vesper server, Vesper Mosaic Display).
//! - [`diagnostics`]: IDN's network checks (its doctor library) in plain language, and a report
//!   for support.
//! - [`github`]: Vesper's releases on GitHub when there is no church server; "Add app".
//! - [`selfupdate`]: the Launcher's own update, through a helper that outlives its restart.
//! - [`settings`]: restart products that stop, when updates are installed, the tray at sign-in;
//!   the name for this PC and its short code.
//! - [`local`]: the site's "Local control of updates" on this PC, and opening its apps.
//! - [`http`]: a minimal HTTP/1.0 client for the LAN (`vesper-client`'s, which also pairs,
//!   talks to the site's server and stores the site's keys).
//! - [`link`]: the PC's link to its site over IDN's link (joined at pairing with the site's
//!   enrolment token) and the apps' local proxy to the server's API over it.
//! - [`cli`]: the command line: `vesper-launcher join` (a headless join), `site create` (a
//!   headless server's new site and its first PC's code), `admin-password reset`.

#![warn(missing_docs)]

pub mod api;
pub mod channel;
pub mod cli;
pub mod cloudflared;
pub mod config;
pub mod diagnostics;
pub mod github;
pub mod health;
pub mod install;
pub mod launcher;
pub mod link;
pub mod local;
pub mod machine;
pub mod mosaic_display;
pub mod offsite;
pub mod own_log;
pub mod products;
pub mod restore;
pub mod roles;
pub mod selfupdate;
pub mod settings;
pub mod setup;
pub mod uninstall;
pub mod waiting;

/// Package signatures and what a package is (from `vesper-releases`, shared with the server).
pub use vesper_releases::{package, sign};

/// The minimal HTTP/1.0 client for the LAN (from `vesper-client`).
pub use vesper_client::http;

pub use config::Config;
pub use launcher::Launcher;

/// The Launcher's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
