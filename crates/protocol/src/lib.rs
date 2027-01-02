//! # `protocol` — the control protocol (REST + WebSocket)
//!
//! Every type that crosses the wire between the server and its clients (the control app, a
//! browser remote, a Stream Deck/Companion script). The server serializes these types and the
//! TypeScript bindings in `crates/protocol/bindings/` are generated from them with `ts-rs`, so
//! the UI and the server cannot drift apart. See `crates/protocol/README.md` for the protocol
//! as a client author sees it (message examples, auth flow, preview frame layout).
//!
//! - [`messages`]: WebSocket messages ([`ClientMessage`], [`ServerMessage`]) and errors.
//! - [`command`]: every [`Command`] (sent over the WebSocket or `POST /api/v1/commands`).
//! - [`state`]: the full operator state ([`ShowState`]) the server broadcasts after each change.
//! - [`edit`]: content editing (presentation / playlist edit ops, library CRUD bodies).
//! - [`rest`]: REST request / response bodies (documents, pairing, server info).
//! - [`preview`]: the binary live-preview frame header.
//! - [`preview_copies`]: preview copies of the Codex's library videos (setting, maker, a copy).
//! - [`site`]: the site (the embedded IDN Site Manager): joins, devices, users, tokens, audit.
//! - [`site_access`]: site access and pairing: PCs and their app keys, codes with a role, the
//!   access setups, the admin password, the set-up flag, the server machine's Launcher.
//! - [`codex`]: Vesper Codex, the site's content store: status, collections, assignment.
//! - [`signage`]: signage channels, schedules, playlists, feeds and the override.
//! - [`slides_import`]: PowerPoint / Keynote / Google Slides import into the Codex.
//! - [`updates`]: the site's update channel and the Vesper Launchers' reports (G10).
//! - [`media_prep`]: media preparation (house-format conversion, loudness, poster, trim).
//! - [`reports`]: reports (CCLI song usage).
//! - [`diag`]: Vesper's own diagnostics ([`DiagReport`]: sections of checks), shown next to
//!   IDN's network checks.
//! - [`idn_doctor`]: IDN's network checks as Vesper shows them (feature `idn-doctor`: from IDN's
//!   doctor report).
//! - [`discover`] (feature `discover`): find servers on the LAN over mDNS.
//! - [`bindings`]: TypeScript export (used by the bindings test).
//!
//! ## Conventions
//! JSON text frames, `camelCase` fields, enums with data internally tagged with `"type"` (the
//! same conventions as `model`). Optional fields are omitted rather than `null`, except in
//! [`ShowState`], whose shape is fixed (`null` = nothing there).
//!
//! ## Versioning
//! [`PROTOCOL_VERSION`] is a major version: it changes only for incompatible changes. Adding
//! fields, commands, messages or enum values is compatible; clients ignore what they do not
//! know.

#![warn(missing_docs)]
// Wire enums are built once per message and serialized; boxing the big variants would only
// complicate the API.
#![allow(clippy::large_enum_variant)]

pub mod alerts;
pub mod backup;
pub mod bindings;
pub mod cantor;
pub mod cantor_voice;
pub mod cloud_backup;
pub mod cloud_library;
pub mod cloud_restore;
pub mod codex;
pub mod command;
pub mod diag;
#[cfg(feature = "discover")]
pub mod discover;
pub mod edit;
pub mod export;
pub mod faults;
pub mod idn_doctor;
pub mod machine_status;
pub mod media_prep;
pub mod messages;
pub mod mosaic;
pub mod mosaic_box;
pub mod package;
pub mod packs;
pub mod phones;
pub mod presence;
pub mod preview;
pub mod preview_copies;
pub mod print;
pub mod programs;
pub mod ready;
pub mod remote;
pub mod remote_access;
pub mod reports;
pub mod rest;
pub mod scripture;
pub mod services;
pub mod signage;
pub mod site;
pub mod site_access;
pub mod slides_import;
pub mod sources;
pub mod state;
pub mod storage;
pub mod streaming;
pub mod transcripts;
pub mod transept;
pub mod transept_captions;
pub mod transept_rundowns;
pub mod transept_sound;
pub mod transept_streams;
pub mod transept_vertical;
pub mod transept_video;
pub mod translate;
pub mod updates;

pub use alerts::*;
pub use backup::*;
pub use cantor::{
    CANTOR_AUDIO_CHUNK_MS, CANTOR_AUX_BUSES, CANTOR_BLOCK, CANTOR_BLOCKS, CANTOR_CHANNELS,
    CANTOR_DEFAULT_FADE_S, CANTOR_EVENTS_PER_SECOND, CANTOR_IEM_METER_HZ, CANTOR_INPUTS,
    CANTOR_MAX_COMMANDS, CANTOR_MAX_FADE_S, CANTOR_MAX_LAYER_NAME, CANTOR_MAX_LAYER_STRIPS,
    CANTOR_MAX_LAYERS, CANTOR_MAX_MARKER_NAME, CANTOR_MAX_OSC_ALLOW, CANTOR_MAX_OUTPUT_DELAY_MS,
    CANTOR_MAX_PEAK_POINTS, CANTOR_MAX_RECORDING_TITLE, CANTOR_MAX_SNAPSHOT_NAME,
    CANTOR_MAX_SNAPSHOTS, CANTOR_METERS_PER_SECOND, CANTOR_OSC_PORT, CANTOR_SAMPLE_RATE,
    CANTOR_TALKBACK_CHANNEL, CANTOR_TALKBACK_INPUT, CANTOR_TALKBACK_MAX_CHUNK,
    CANTOR_VESPER_CHANNEL, CANTOR_VESPER_INPUT, CantorBehind, CantorBehindEpisode, CantorCommand,
    CantorFeedback, CantorHeadphonesMessage, CantorLayer, CantorLayerStrip, CantorMackie,
    CantorMarker, CantorMarkerChange, CantorMetersRequest, CantorNotch, CantorOsc, CantorOscClient,
    CantorOscCount, CantorOscRefused, CantorPeaks, CantorProblem, CantorRecallScope,
    CantorRecording, CantorRecordingAgain, CantorRecordingPlace, CantorRecordingStopped,
    CantorRecordingTrack, CantorRecordings, CantorRestarted, CantorRoute, CantorSource,
    CantorSources, CantorState, CantorStatus, CantorStoppedPart, CantorSurfaces, CantorTalkReply,
    OUTPUT_LIMITER_DEFAULT_DB, OUTPUT_LIMITER_MIN_DB, OutputLimiter, PatchCantor,
    PatchCantorRecording, PostCantorMarker, PutCantor, PutCantorOsc, PutCantorSurfaces,
};
pub use cantor_voice::*;
pub use cloud_backup::*;
pub use cloud_library::*;
pub use cloud_restore::*;
pub use codex::*;
pub use command::*;
pub use diag::{DiagCheck, DiagMark, DiagReport, DiagSection};
pub use edit::*;
pub use export::*;
pub use faults::*;
pub use idn_doctor::{
    IdnCheckStatus, IdnDoctorCheck, IdnDoctorGroup, IdnDoctorLevel, IdnDoctorReport,
};
pub use machine_status::*;
pub use media_prep::*;
pub use messages::*;
pub use mosaic::*;
pub use package::*;
pub use packs::*;
pub use phones::*;
pub use presence::*;
pub use preview::{PREVIEW_HEADER_LEN, PreviewFrameHeader};
pub use preview_copies::*;
pub use print::*;
pub use programs::*;
pub use ready::*;
pub use remote::*;
pub use remote_access::*;
pub use reports::*;
pub use rest::*;
pub use scripture::*;
pub use services::*;
pub use signage::*;
pub use site::*;
pub use site_access::*;
pub use slides_import::*;
pub use sources::*;
pub use state::*;
pub use storage::*;
pub use streaming::*;
pub use transcripts::*;
pub use transept::*;
pub use transept_captions::*;
pub use transept_rundowns::*;
pub use transept_sound::*;
pub use transept_streams::*;
pub use transept_vertical::*;
pub use transept_video::*;
pub use translate::*;
pub use updates::*;

/// The server's lowercase product identifier (Vesper): the one place it is spelled for the mDNS
/// service type and the advertised host label.
#[macro_export]
macro_rules! product_id {
    () => {
        "vesper"
    };
}

/// Lowercase server product identifier (see [`product_id!`]).
pub const PRODUCT_ID: &str = product_id!();

/// The server's product name, for display (default server name, logs).
pub const PRODUCT_NAME: &str = "Vesper";

/// mDNS / DNS-SD service type the server advertises (`_vesper._tcp.local.`).
pub const MDNS_SERVICE_TYPE: &str = concat!("_", product_id!(), "._tcp.local.");

/// Protocol major version. A client and a server talk only when their majors are equal.
pub const PROTOCOL_VERSION: u32 = 1;

/// Default TCP port of the server (HTTP + WebSocket).
pub const DEFAULT_PORT: u16 = 5555;

/// Path prefix of every route.
pub const API_PREFIX: &str = "/api/v1";

/// WebSocket path.
pub const WS_PATH: &str = "/api/v1/ws";

/// Highest live-preview rate a client may ask for (frames per second).
pub const MAX_PREVIEW_FPS: f64 = 15.0;

/// Largest live-preview / thumbnail width, px.
pub const MAX_IMAGE_WIDTH: u32 = 1920;

/// Thumbnail width when the request does not say.
pub const DEFAULT_THUMBNAIL_WIDTH: u32 = 320;

/// mDNS TXT record keys.
pub mod txt {
    /// Server ID (stable UUID).
    pub const ID: &str = "id";
    /// Display name.
    pub const NAME: &str = "name";
    /// Server software version.
    pub const VERSION: &str = "version";
    /// Protocol major version.
    pub const PROTOCOL: &str = "proto";
    /// The name of the site the server runs (only while it runs its own site).
    pub const SITE: &str = "site";
}
