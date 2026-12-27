//! # `vesper-server` — Vesper, the headless render/playout server (binary `vesper`)
//!
//! ```text
//!  data dir ──load / reload──► ShowData (immutable; a reload swaps in a new one)
//!  (codex/: the active collection's content; portable/, machine/: this box's documents)
//!
//!  clients (control app, browser, scripts)
//!     │ REST /api/v1/*   WebSocket /api/v1/ws        (auth: site API key or same machine)
//!     ▼
//!  api / ws ──commands (in order)──► show actor ──state + revision──► every WebSocket
//!     │                                  │ publishes ShowState
//!     │ thumbnails (low priority)        ▼
//!     └──────────────────────────► render thread (Renderer, wgpu) ◄── wake
//!                                        │ renders changed screens first, then thumbnails
//!        preview JPEGs ◄── latest frame per screen ──► one clock thread per screen
//!                                                       │ offers the latest frame, never waits
//!                                        one worker thread per output (IDN, PNG, ffplay)
//! ```
//!
//! - [`data`] (from `vesper-codex`): loads a `pro-import`-style data directory, migrating every
//!   document: this box's documents ([`ShowData`]) and the collection content it shows
//!   ([`data::CollectionContent`], shared as an `Arc` and swapped by content edits).
//! - [`show`]: what is live and the commands that change it (playlist-aware `next` / `prev`,
//!   clear groups, looks), and how a screen turns the state into layers.
//! - [`actor`]: the single owner of the show state. Applies commands one at a time and
//!   broadcasts the full [`protocol::ShowState`] with a monotonic revision after every change
//!   (no locks are held across awaits; the render thread gets a copy).
//! - [`engine`]: the render thread (live screens first, then queued thumbnails) and one clock
//!   thread per screen (re-sends the latest frame at the screen's frame rate).
//! - [`outputs`]: sink worker threads built from the machine's output bindings and CLI flags
//!   (mode / alpha overrides, video delay).
//! - [`config`] / [`store`]: editing screens and output bindings (validation, revisions,
//!   cascades) and atomic document writes; [`engine::apply_config`] applies them live.
//! - [`edit`] / [`content`]: library content editing: id-addressed presentation and playlist
//!   edit ops with inverses (undo), library / presentation / playlist CRUD with revisions,
//!   live re-render of edited live slides (a deleted live slide stays on screen until the next
//!   trigger), `documentChanged` with the applied ops.
//! - [`api`] / [`ws`]: the control protocol (see `crates/protocol/README.md`).
//! - [`thumbs`]: slide thumbnails (render on demand, memory LRU + disk cache, prefetch).
//! - [`preview`]: live screen previews as JPEG over the WebSocket.
//! - [`heap`]: the heap's numbers for `/server/stats` and the trimmer that gives freed memory
//!   back to the system (glibc).
//! - [`auth`]: server identity, pairing codes, who a request comes from (site keys checked by
//!   [`site`], credentials from before keys until swapped).
//! - [`codex`]: Vesper Codex (its own crate, `crates/vesper-codex`, re-exported with the
//!   server's side of it: its routes, [`codex::Server`] for the server's state, presence over
//!   the link), the site's content store: collections of content documents
//!   (`codex/`), this box's active collection (`machine/codex.json`), the resumable migration
//!   of a standalone install's data folder into its own Codex, the one serialized writer of
//!   every collection (content edits included), collection CRUD and this box's assignment,
//!   the change log and trash, the media library (IDN's) and uploads, search, settings
//!   backups, and show boxes (a mirror of one collection, write-through edits)
//!   (`/api/v1/codex`).
//! - [`site`]: the site this server is in: its own IDN Site Manager as a module (unless it is a
//!   machine of another server's site), joins, join codes, devices, users, paired clients'
//!   keys, engine tokens, audit, typed site events; joining and leaving another site.
//!
//! Operator notices are summarised: rolling notices with stable keys (fonts, unsupported
//! features, render notes) and one missing-media summary per presentation opened or
//! triggered, instead of one notice per file ([`Diagnostics`]). Audience / stage screens can be
//! switched off per role: they keep sending, black (see [`show`]). The built control UI can be
//! served at `/` ([`ServerConfig::ui_dir`]).
//!
//! - [`playback`]: video playback (players decoding ahead with VA-API, media clocks, end
//!   behaviour, fades, transport); the engine renders video screens every tick and runs layer
//!   transitions (dissolves in linear light).
//! - [`sound`]: the audio bus (video soundtracks, the audio layer, audio playlists, levels),
//!   the sound as the clock of videos with sound, embedded audio on IDN outputs.
//! - [`timers`] / [`live`] / [`showdocs`]: timers (pure engine with an injectable clock), live
//!   data in rendered slides (data-link text, visibility conditions, colour triggers; screens
//!   re-render when a value they show changes, at most once a second for clocks and timers),
//!   messages (token substitution, template or built-in banner) and props; their REST CRUD.
//!   Slide actions run when a slide is triggered (see [`show`]).
//! - [`stage`]: stage display. Stage screens draw their stage layout (data links, slide
//!   pictures) and the stage message, never the audience layers; the layout per screen,
//!   built-in templates. Stage layouts are edited through [`showdocs`].
//!
//! ## Not yet (later milestones)
//! - Soft loops, sound at playback rates other than 1, masks, video inputs.
//!   `triggerVideoInput` answers `notImplemented`.
//! - Output regions, display and SDI outputs, OMT outputs and inputs (`docs/OMT-PLAN.md`).
//! - Navigation follows document order, not arrangements.
//! - Editing looks, global groups and media bins (read-only; `reloadData` picks up changes on
//!   disk). Presentations, libraries, playlists and themes are editable ([`content`],
//!   [`themes`]: linked themes), screens and output bindings too ([`config`]).
//!
//! [`start`] wires everything together and returns a [`RunningServer`]; `vesper` (the
//! binary) and the integration tests both use it.
// Proving wgpu's types `Send` and `Sync` (Transept's engine is handed the renderer's device,
// and idn-switcher's GPU compositor is built in) goes deeper than the default limit of 128.
#![recursion_limit = "256"]

pub mod actor;
pub mod api;
pub mod audio_inputs;
pub mod cantor;
pub mod captions;
pub mod ccli;
pub mod cloud_restore;
pub mod codex;
pub mod communication;
pub mod config;
pub mod content;
pub mod displays;
pub mod doc_times;
pub mod edit;
pub mod element_video;
pub mod engine;
pub mod exports;
pub mod fonts_missing;
pub mod gateways;
pub mod gpu_load;
pub mod heap;
pub mod idn_doctor;
pub mod inputs;
pub mod last_used;
pub mod link_api;
pub mod live;
pub mod live_sound;
pub mod live_sources;
pub mod log_tail;
pub mod look_import;
pub mod machine;
pub mod media_worker;
pub mod mono;
pub mod mosaic;
pub mod outputs;
pub mod own_address;
pub mod playback;
pub mod presence;
pub mod preview;
pub mod releases;
pub mod remote_compat;
pub mod resume;
pub mod service_on;
pub mod shadow;
pub mod show;
pub mod showdocs;
pub mod signage;
pub mod sound;
pub mod stage;
pub mod themes;
pub mod thumbs;
pub mod timers;
pub mod transept;
pub mod transept_sound;
pub mod transept_streams;
pub mod transept_video;
pub mod translate;
pub mod updates;
pub mod ws;

// The site and who a request comes from live in their own crate (`crates/vesper-site`); the
// helpers every part shares in `crates/vesper-core`. Re-exported under their old paths.
pub use vesper_core::lock;
pub use vesper_site as site;
pub use vesper_site::auth;
// The Codex's crate (`crates/vesper-codex`) holds the documents' loading and atomic writes too.
pub use vesper_codex::{data, store};

use data::ShowData;
use engine::{Cmd, Engine, ScreenStats};
use model::Screen;
use outputs::DevOutputs;
use protocol::{
    DiagnosticsReport, DiagnosticsSummary, FontIssueInfo, IssueCount, LoadIssueInfo, NoticeLevel,
    ServerMessage,
};
use render::{RenderReport, RenderedFrame, RendererOptions};
use show::ShowState;
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::sync::{Notify, broadcast};

/// Server software version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Server settings.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Data directory (`portable/`, `machine/`).
    pub data_dir: PathBuf,
    /// HTTP listen address (port 0 = any free port).
    pub listen: SocketAddr,
    /// Development outputs from the command line.
    pub dev: DevOutputs,
    /// Renderer options. `wait_for_images` is turned off (images decode on the renderer's
    /// worker pool, see [`engine`]). `font_substitutions` is replaced by the data directory's
    /// table and `<data>/fonts` is added to `font_dirs` when it exists.
    pub renderer: RendererOptions,
    /// Requests from 127.0.0.1 / ::1 need no token (the same-machine control app).
    pub trust_localhost: bool,
    /// Advertise the server over mDNS.
    pub mdns: bool,
    /// Built control UI to serve at `/` (`None` = no UI; `/` answers 404).
    pub ui_dir: Option<PathBuf>,
    /// Audio device to use instead of the machine's audio device configuration (`""` = none).
    pub audio_device: Option<String>,
    /// The site's Site Manager module (see [`site`]).
    pub site: site::SiteConfig,
    /// The Codex's media limits (uploads, free space, media workers).
    pub codex: codex::CodexOptions,
    /// The bundled Bible translations (`*.vbible`, read-only; `None` = none). The data
    /// folder's `scripture/` is read too (see [`vesper_scripture`]).
    pub scripture_dir: Option<PathBuf>,
    /// YouVersion Platform's API for online Bibles (`None`: off, as in tests; the `vesper`
    /// binary passes YouVersion's, see [`vesper_scripture::youversion`]).
    pub youversion_api: Option<String>,
    /// The YouVersion app key compiled into this build (`None`: not configured unless the
    /// church saves its own key in Settings ▸ Bible).
    pub youversion_key: Option<String>,
    /// Where display outputs come from (`None` = this platform's, see [`displays`]; tests
    /// pass a [`displays::FakeDisplays`]).
    pub displays: Option<Arc<dyn displays::DisplaySource>>,
    /// How often WebSocket clients are pinged; one that sends nothing (not even the pong
    /// every WebSocket client answers a ping with) for three of these is dropped.
    pub ws_ping: std::time::Duration,
    /// More update signing keys (minisign public key text) for the site's update channel,
    /// besides the compiled-in release keys (see [`updates`]).
    pub update_keys: Vec<String>,
    /// GitHub's API, where the server checks Vesper's releases for the site's update channel
    /// (see [`releases`]; `None`: never, as in tests; the `vesper` binary passes GitHub's).
    pub github_api: Option<String>,
    /// How often the release checker looks whether a check is due (60 s; tests shorten it).
    pub github_tick: std::time::Duration,
    /// Open-Meteo's forecast and geocoding addresses, where signage reads the weather and
    /// finds places (see [`signage::weather`]; `None`: never, as in tests; the `vesper`
    /// binary passes Open-Meteo's).
    pub open_meteo: Option<signage::weather::OpenMeteo>,
    /// How often the site's display boxes are read (see [`mosaic`]; 5 s).
    pub mosaic_poll: std::time::Duration,
    /// The IDN Nodes Mosaic works with (`None`: the Site Manager's only, never this machine's
    /// own Node, as in tests; the `vesper` binary passes [`mosaic::IdnNodes`] with it).
    pub mosaic_nodes: Option<Arc<dyn mosaic::Nodes>>,
    /// How PowerPoint imports draw slide pictures for what isn't editable (default: LibreOffice
    /// when installed, see [`pptx_import::render::Renderer::Auto`]).
    pub slide_pictures: pptx_import::render::Renderer,
    /// Machine translation's engine, pairs and model source (tests replace them; see
    /// [`translate::TranslateOptions`]).
    pub translation: translate::TranslateOptions,
    /// How live captions' speech engine runs: the program whisper runs in (see
    /// [`captions::CaptionsOptions`]; the `vesper` binary passes itself).
    pub captions: captions::CaptionsOptions,
    /// What makes the IDN doctor report of `GET /api/v1/diagnostics/idn` (`None`: IDN's checks
    /// on this machine, [`idn_doctor::run_checks`]; tests pass a synthetic report).
    pub idn_doctor: Option<idn_doctor::DoctorRun>,
    /// The Vesper Launcher's local API on this machine (`http://127.0.0.1:5556`), which
    /// `/api/v1/server-machine` passes admins' requests on to (tests: a fake Launcher).
    pub launcher_api: String,
    /// Vesper Cantor's in-ear phones' HTTPS port ([`protocol::CANTOR_PHONE_PORT`], IDN's desk
    /// network port; 0: any free one, as tests use), opened while Cantor's desk runs (see
    /// [`cantor::iem_port`]).
    pub cantor_phone_port: u16,
}

impl ServerConfig {
    /// Defaults for a data directory: listen on `0.0.0.0:5555`, trust localhost, mDNS on.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        ServerConfig {
            data_dir: data_dir.into(),
            listen: SocketAddr::from(([0, 0, 0, 0], protocol::DEFAULT_PORT)),
            dev: DevOutputs::default(),
            renderer: RendererOptions::default(),
            trust_localhost: true,
            mdns: true,
            ui_dir: None,
            audio_device: None,
            site: site::SiteConfig::default(),
            codex: codex::CodexOptions::default(),
            scripture_dir: None,
            youversion_api: None,
            youversion_key: None,
            displays: None,
            ws_ping: std::time::Duration::from_secs(20),
            update_keys: Vec::new(),
            github_api: None,
            github_tick: std::time::Duration::from_secs(60),
            open_meteo: None,
            mosaic_poll: mosaic::DEFAULT_POLL,
            mosaic_nodes: None,
            slide_pictures: pptx_import::render::Renderer::Auto,
            translation: translate::TranslateOptions::default(),
            captions: captions::CaptionsOptions::default(),
            idn_doctor: None,
            launcher_api: format!("http://{}", vesper_launcher::config::DEFAULT_LISTEN),
            cantor_phone_port: protocol::CANTOR_PHONE_PORT,
        }
    }
}

/// What Transept's library borrows of this server: its screens' pictures, the media
/// library's images and the collection's documents (see [`transept::Host`]). Both weak: the
/// host lives in the shared state, which the show actor holds.
struct TranseptHost(std::sync::Weak<Shared>, actor::WeakShowHandle);

impl TranseptHost {
    /// Runs one change of a Transept document: through the Codex writer on this box, or
    /// forwarded to the site's Codex from a show box (as a client's write is).
    fn write_one(
        &self,
        sh: &Arc<Shared>,
        rt: &tokio::runtime::Handle,
        op: showdocs::DocOp,
    ) -> Result<(), protocol::ApiError> {
        use protocol::{ApiError, ErrorCode};
        if sh.codex().config.role != model::CodexRole::Client {
            let by = model::ChangeBy {
                client: "Transept".into(),
                client_id: None,
                machine: sh.auth.identity().id.to_string(),
            };
            let show = self
                .1
                .upgrade()
                .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the server is stopping"))?;
            return rt
                .block_on(codex::server::docs(sh, &show, op, None, by))
                .map(|_| ())
                .map_err(|e| e.error);
        }
        let (method, path, body) = match op {
            showdocs::DocOp::Create(kind, v) => ("POST", docs_path(kind).to_string(), v),
            showdocs::DocOp::Update { kind, id, body, .. } => {
                ("PUT", format!("{}/{id}", docs_path(kind)), body)
            }
            showdocs::DocOp::Delete { kind, id, .. } => (
                "DELETE",
                format!("{}/{id}", docs_path(kind)),
                serde_json::Value::Null,
            ),
            _ => {
                return Err(ApiError::new(
                    ErrorCode::Internal,
                    "not a Transept document",
                ));
            }
        };
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", protocol::API_PREFIX))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body))
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        req.extensions_mut().insert(auth::Access::Local);
        rt.block_on(async {
            let r = codex::write_through::forward(&sh.codex_server(), req).await;
            if r.status().is_success() {
                return Ok(());
            }
            let status = r.status();
            let bytes = axum::body::to_bytes(r.into_body(), 1 << 20)
                .await
                .unwrap_or_default();
            Err(serde_json::from_slice::<protocol::ErrorResponse>(&bytes)
                .map(|e| e.error)
                .unwrap_or_else(|_| {
                    ApiError::new(
                        ErrorCode::Unavailable,
                        format!("the site's Codex answered {status}"),
                    )
                }))
        })
    }
}

/// The REST path of Transept's documents of `kind`.
fn docs_path(kind: showdocs::DocKind) -> &'static str {
    match kind {
        showdocs::DocKind::TranseptTitle => "/transept-titles",
        _ => "/transept-scenes",
    }
}

impl transept::Host for TranseptHost {
    fn screen_frame(&self, screen: &str) -> Option<Arc<RenderedFrame>> {
        let sh = self.0.upgrade()?;
        let id: model::ScreenId = screen.parse().ok()?;
        let rt = sh.screen(id)?;
        lock(&rt.latest).clone()
    }

    fn has_screen(&self, screen: &str) -> bool {
        let Some(sh) = self.0.upgrade() else {
            return false;
        };
        let Ok(id) = screen.parse::<model::ScreenId>() else {
            return false;
        };
        sh.data().screens.iter().any(|s| s.id == id)
    }

    fn still_path(&self, media: &str) -> Result<std::path::PathBuf, String> {
        let sh = self.0.upgrade().ok_or("the server is stopping")?;
        let id: model::MediaAssetId = media
            .parse()
            .map_err(|_| "a still is a media asset's ID".to_string())?;
        let d = sh.data();
        let asset = d
            .content
            .assets
            .get(&id)
            .ok_or_else(|| format!("no media asset {media}"))?;
        if asset.kind != model::MediaKind::Image {
            return Err(format!("{} isn't a picture", asset.name));
        }
        d.content.asset_path(id)
    }

    fn documents(&self) -> Option<transept::Documents> {
        let sh = self.0.upgrade()?;
        let d = sh.data();
        Some(transept::Documents {
            scenes: d.content.transept_scenes.clone(),
            titles: d.content.transept_titles.clone(),
        })
    }

    fn write_documents(&self, changes: Vec<transept::DocChange>) -> Result<(), protocol::ApiError> {
        use protocol::{ApiError, ErrorCode};
        use showdocs::{DocKind, DocOp};
        let sh = self
            .0
            .upgrade()
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the server is stopping"))?;
        let rt = tokio::runtime::Handle::try_current().map_err(|_| {
            ApiError::new(ErrorCode::Internal, "Transept's documents: no runtime here")
        })?;
        for c in changes {
            let d = sh.data();
            let (kind, id, doc, exists) = match c {
                transept::DocChange::Scene(id, doc) => {
                    let exists = d.content.transept_scenes.iter().any(|x| x.id == id);
                    let doc = doc.map(|x| serde_json::to_value(x).unwrap_or_default());
                    (DocKind::TranseptScene, id, doc, exists)
                }
                transept::DocChange::Title(id, doc) => {
                    let exists = d.content.transept_titles.iter().any(|x| x.id == id);
                    let doc = doc.map(|x| serde_json::to_value(x).unwrap_or_default());
                    (DocKind::TranseptTitle, id, doc, exists)
                }
            };
            let uuid: uuid::Uuid = id
                .parse()
                .map_err(|_| ApiError::invalid("id", "a Transept document's ID is a UUID"))?;
            let op = match (doc, exists) {
                (Some(body), true) => DocOp::Update {
                    kind,
                    id: uuid,
                    body,
                    if_match: None,
                },
                (Some(body), false) => DocOp::Create(kind, body),
                (None, true) => DocOp::Delete {
                    kind,
                    id: uuid,
                    if_match: None,
                },
                (None, false) => continue,
            };
            // On a thread of its own: the caller may be any thread (blocking it is the point).
            std::thread::scope(|s| {
                s.spawn(|| self.write_one(&sh, &rt, op))
                    .join()
                    .unwrap_or_else(|_| {
                        Err(ApiError::new(
                            ErrorCode::Internal,
                            "writing a Transept document failed",
                        ))
                    })
            })?;
        }
        Ok(())
    }
}

/// Per-screen runtime shared between the render thread, the screen's clock thread and the
/// API. Lives as long as the screen exists and is enabled; its configuration can change
/// underneath (see [`engine::apply_config`]).
pub struct ScreenRuntime {
    /// The screen's ID.
    pub id: model::ScreenId,
    config: RwLock<Screen>,
    /// Latest rendered frame.
    pub latest: Mutex<Option<Arc<RenderedFrame>>>,
    /// Live numbers.
    pub stats: Mutex<ScreenStats>,
    /// Its outputs (the clock offers frames to each one that has no clock of its own).
    pub outputs: Mutex<Vec<Arc<outputs::OutputRuntime>>>,
    /// Tells the clock thread to stop.
    pub(crate) stop: std::sync::atomic::AtomicBool,
    /// The clock thread.
    pub(crate) clock: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// The screen shows an animated test pattern: its clock asks for a render every tick.
    pub(crate) animated: std::sync::atomic::AtomicBool,
}

impl ScreenRuntime {
    /// A runtime for `screen` (no clock, no outputs yet).
    pub fn new(screen: Screen) -> Self {
        ScreenRuntime {
            id: screen.id,
            config: RwLock::new(screen),
            latest: Mutex::new(None),
            stats: Mutex::new(ScreenStats::default()),
            outputs: Mutex::new(Vec::new()),
            stop: std::sync::atomic::AtomicBool::new(false),
            clock: Mutex::new(None),
            animated: std::sync::atomic::AtomicBool::new(false),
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

    pub(crate) fn set_screen(&self, screen: Screen) {
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = screen;
    }

    /// Snapshot of the outputs.
    pub fn outputs(&self) -> Vec<Arc<outputs::OutputRuntime>> {
        lock(&self.outputs).clone()
    }
}

/// How often what waits for the machine's IDN Node is looked at ([`Shared::look_for_node`]).
const NODE_LOOK: std::time::Duration = std::time::Duration::from_secs(5);

/// Notices kept for clients that connect later.
const RECENT_NOTICES: usize = 20;

/// State shared by the API, the show actor and the render thread.
pub struct Shared {
    data: RwLock<Arc<ShowData>>,
    codex: RwLock<Arc<codex::CodexState>>,
    /// The one serialized writer of every Codex collection (see [`codex::writer`]).
    pub codex_writer: codex::writer::Writer,
    /// Media uploads in progress (see [`codex::uploads`]).
    pub uploads: codex::uploads::Uploads,
    /// The Codex's own membership of its site (see [`codex::member`]).
    pub codex_member: codex::member::OwnMembership,
    /// The Codex's media library (see [`codex::library`]).
    pub library: Arc<codex::library::MediaLibrary>,
    /// The Codex's side of the box-to-Codex link: its channel in the site (see
    /// [`codex::link`]).
    pub codex_link: Arc<codex::link::Link>,
    /// A show box's mirror of the site's Codex (see [`codex::mirror`]).
    pub mirror: Arc<codex::mirror::Mirror>,
    /// The search index of the collections (see [`codex::search`]); told of every change of
    /// the documents by the setters below.
    pub search: codex::search::SearchIndex,
    /// Settings backups (see [`codex::backups`]).
    pub backups: codex::backups::Backups,
    /// The Codex's encrypted exports and imports (see [`codex::export`]).
    pub exports: codex::export::Exports,
    /// A lost server brought back from the cloud copies ([`cloud_restore`]).
    pub cloud_restore: cloud_restore::CloudRestore,
    /// A show box's upload of its dormant collection to the site's Codex (G15).
    pub adopt: codex::adopt::Adopter,
    /// The server is announced over mDNS (the `mdns` capability).
    pub mdns_on: std::sync::atomic::AtomicBool,
    /// The address the API listens on (set once it is bound).
    pub listening: std::sync::OnceLock<SocketAddr>,
    show: Mutex<ShowState>,
    version: AtomicU64,
    /// Running screens in sort order (replaced as a whole when the configuration changes).
    screens: RwLock<Arc<Vec<Arc<ScreenRuntime>>>>,
    /// Command-line development outputs (added to every screen, including new ones).
    pub dev: DevOutputs,
    /// Serializes configuration changes of the engine.
    pub(crate) config_lock: Mutex<()>,
    /// Deduplicated render diagnostics.
    pub diagnostics: Mutex<Diagnostics>,
    /// The GPU adapter the renderer uses (set once the renderer is up).
    pub adapter: Mutex<Option<render::AdapterSummary>>,
    /// The renderer's cache sizes, published by the render thread every few seconds
    /// (`/server/stats`).
    pub render_caches: Mutex<Vec<render::CacheSize>>,
    /// Installed font families and the fallback family (set once the renderer is up, again
    /// whenever the media library's fonts it takes in change).
    pub fonts: Mutex<(Vec<render::FontFamily>, String)>,
    /// Up with every change of [`Shared::fonts`].
    pub fonts_generation: AtomicU64,
    /// The media library's font files on this box, for the renderer and the measurer (set
    /// by the Codex's media library, [`codex::library::MediaLibrary::set_font_sink`]).
    pub library_fonts: Arc<render::LibraryFonts>,
    /// The shown collection's fonts this box lacks, as last worked out
    /// ([`fonts_missing::collection_missing`]).
    pub(crate) fonts_missing_memo: Mutex<Option<fonts_missing::Memo>>,
    /// The sans-serif face of printouts' text ([`exports`]), from the renderer's fonts.
    pub print_fonts: exports::PrintFonts,
    /// Slide exports: their spool folder, one at a time.
    pub slide_exports: exports::SlideExports,
    /// The renderer's image decoder (set once the renderer is up; counters for diagnostics
    /// and tests).
    pub decoder: std::sync::OnceLock<Arc<render::ImageDecoder>>,
    /// The renderer's font options (fonts, fallback, substitutions), for [`Shared::measurer`].
    font_options: RendererOptions,
    /// Text layout off the render thread (scripture splits), built on first use.
    measurer: std::sync::OnceLock<Mutex<render::TextMeasurer>>,
    wake: Mutex<Sender<Cmd>>,
    /// Server start time.
    pub started: Instant,
    /// Events for every WebSocket (notices, document changes).
    pub events: broadcast::Sender<Arc<ServerMessage>>,
    recent_notices: Mutex<VecDeque<Arc<ServerMessage>>>,
    /// Presentations whose missing media were announced (since the last data load).
    announced: Mutex<std::collections::HashSet<model::PresentationId>>,
    /// Wakes the show actor when screen / output / diagnostics status may have changed.
    pub status_changed: Notify,
    /// Server identity and pairing.
    pub auth: auth::Auth,
    /// The site (the Site Manager module).
    pub site: Arc<site::Site>,
    /// Video players by play ID (see [`playback`]); kept in step with the show state by the
    /// show actor.
    pub videos: Mutex<std::collections::HashMap<u64, Arc<playback::LiveVideo>>>,
    /// Video elements of the live slide playing with sound (see [`element_video`]); kept in
    /// step with the show state by the show actor.
    pub element_plays: element_video::ElementPlays,
    /// The video-input layer's live source whose sound plays (see [`live_sound`]); kept in
    /// step with the show state by the show actor.
    pub live_sound: Mutex<Option<live_sound::Playing>>,
    /// Experiment: what a separate display program would hold ([`shadow`]).
    pub shadow: shadow::Shadow,
    /// Video thumbnails (JPEG) by file, size, modification time and width.
    pub video_thumbs: Mutex<thumbs::BytesLru>,
    /// Durations of video files without a probe in their asset, by path.
    pub video_durations: Mutex<std::collections::HashMap<PathBuf, Option<f64>>>,
    /// The audio bus.
    pub sound: sound::Hub,
    /// Live network video sources and their receivers (see [`live_sources`]).
    pub live_sources: live_sources::LiveSources,
    /// The box's physical displays (see [`displays`]).
    pub displays: displays::Displays,
    /// The "Keep in step" groups of IDN outputs and their senders (see [`outputs::StepGroups`]).
    pub step_groups: Arc<outputs::StepGroups>,
    /// Plays of the audio layer by play ID (kept in step with the show state by the actor).
    pub audios: Mutex<std::collections::HashMap<u64, Arc<sound::LiveAudio>>>,
    /// Who has what open, and the edit locks (see [`presence`]).
    pub presence: presence::Presence,
    /// Live captions (see [`captions`]).
    pub captions: captions::Hub,
    /// Recording and streaming screens (see [`gateways`]).
    pub gateways: gateways::Gateways,
    /// CCLI song usage (see [`ccli`]).
    pub ccli: ccli::CcliLog,
    /// When this server last showed each presentation and playlist live (see [`last_used`]).
    pub last_used: last_used::LastUsed,
    /// When a client last put something live ([`service_on`]).
    pub cues: service_on::Cues,
    /// The site's update channel and its Launchers (see [`updates`]).
    pub updates: updates::Updates,
    /// Vesper's releases on GitHub, brought into the update channel (see [`releases`]).
    pub releases: Arc<releases::Releases>,
    /// The site's display boxes and channels (see [`mosaic`]): on the site's server.
    pub mosaic: mosaic::Mosaic,
    /// The site's signage channels (see [`signage`]): rendered on the site's server.
    pub signage: Arc<signage::Signage>,
    /// Machine translation: the model store and previews (see [`translate`]).
    pub translate: translate::Translation,
    /// IDN's network checks on this machine (see [`idn_doctor`]).
    pub idn_doctor: idn_doctor::IdnDoctor,
    /// The machine's Vesper Launcher's local API ([`ServerConfig::launcher_api`]).
    pub launcher_api: String,
    /// Vesper Transept: the switcher engine and its cameras (see [`transept`]).
    pub transept: Arc<transept::Transept>,
    /// Transept's preview video: the streams and their subscribers (see [`transept_video`]).
    pub transept_video: Arc<transept_video::VideoHub>,
    /// Transept's streams and recording (see [`transept_streams`]).
    pub transept_streams: Arc<transept_streams::TranseptStreams>,
    /// Transept's stream mix: the sound of the streams and recordings (see
    /// [`transept_sound`]).
    pub transept_sound: Arc<transept_sound::TranseptSound>,
    /// Vesper Cantor: the mixing desk (see [`cantor`]).
    pub cantor: Arc<cantor::Cantor>,
}

impl Shared {
    /// The text measurer: the renderer's fonts, fallback and substitution table without a GPU
    /// (loading the fonts on first use; call it from a blocking thread).
    pub fn measurer(&self) -> &Mutex<render::TextMeasurer> {
        self.measurer
            .get_or_init(|| Mutex::new(render::TextMeasurer::new(&self.font_options)))
    }

    /// Who makes a request (see [`auth::Auth::classify`]).
    pub fn classify(&self, ip: std::net::IpAddr, token: Option<&str>) -> auth::Access {
        self.auth.classify(&self.site, ip, token)
    }

    /// The rolling pairing code this server shows (in its log, `GET
    /// /api/v1/site/pairing-code`): its own, with the role it gives, or at a machine of another
    /// server's site (a relay) the one the site's Site Manager gave it (`None` until it has).
    pub fn pairing_code(&self) -> Option<protocol::SitePairingCode> {
        if self.site.relays_pairings() {
            self.site.relay_code()
        } else {
            Some(self.auth.pairing_code(self.site.rolling_role()))
        }
    }

    /// What Transept's engine is handed at a start: where it finds and announces sources, the
    /// renderer's GPU device and the machine's IDN Node (see [`transept::Discovery`]).
    pub fn transept_discovery(&self) -> transept::Discovery {
        transept::Discovery {
            mdns: self.mdns_on.load(Ordering::Relaxed),
            server: live_sources::discovery_server(self),
            // The renderer's device, when it is a hardware GPU (a software adapter composites
            // slower than the engine's CPU path).
            gpu: render::process_device()
                .filter(|(_, _, a)| !a.is_software)
                .map(|(d, q, _)| (d, q)),
            node: self.mosaic.machine_node(),
            node_awaited: self.mosaic.node_awaited(),
        }
    }

    /// What Cantor's desk is handed at a start: where it announces itself and the machine's
    /// IDN Node (see [`cantor::Discovery`]).
    pub fn cantor_discovery(&self) -> cantor::Discovery {
        cantor::Discovery {
            mdns: self.mdns_on.load(Ordering::Relaxed),
            server: live_sources::discovery_server(self),
            node: self.mosaic.machine_node(),
            node_awaited: self.mosaic.node_awaited(),
        }
    }

    /// Gives the machine's IDN Node to what started without it: Transept's running outputs
    /// and Cantor's desk take it as they run (blocking; every
    /// [`NODE_LOOK`]).
    fn look_for_node(&self) {
        if self.transept.waits_for_node()
            && let Some(node) = self.mosaic.machine_node()
        {
            self.transept.node_came(node);
        }
        if self.cantor.looks_again() {
            // A stream or recording of Transept's may carry the desk's sound.
            let streaming = self.transept_streams.status().busy;
            self.cantor.look_again(&self.cantor_discovery(), streaming);
        }
    }

    /// Cantor's recordings go into the Codex's media library: this box hosts the Codex and its
    /// library is open ([`cantor::Cantor::set_library`]).
    pub fn cantor_library(&self) -> bool {
        self.codex_is_host() && self.library.is_open()
    }

    /// This box holds the site's Codex (role `host`).
    pub fn codex_is_host(&self) -> bool {
        self.codex().config.role == model::CodexRole::Host
    }

    /// The current documents.
    pub fn data(&self) -> Arc<ShowData> {
        self.data.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Replaces the documents (reload).
    pub fn set_data(&self, data: Arc<ShowData>) {
        let old = std::mem::replace(
            &mut *self.data.write().unwrap_or_else(|e| e.into_inner()),
            data.clone(),
        );
        self.search.changed();
        self.transept_follows(&old, &data);
    }

    /// Transept takes the collection's scenes and titles when they changed (off this thread:
    /// it may wait for Transept's own change that wrote them).
    fn transept_follows(&self, old: &ShowData, new: &ShowData) {
        if Arc::ptr_eq(&old.content.transept_scenes, &new.content.transept_scenes)
            && Arc::ptr_eq(&old.content.transept_titles, &new.content.transept_titles)
        {
            return;
        }
        let t = self.transept.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn_blocking(move || t.take_documents());
            }
            Err(_) => {
                std::thread::spawn(move || t.take_documents());
            }
        }
    }

    /// The Codex: its collections and this box's active one, with every other collection's
    /// documents. The active collection's documents are [`ShowData::content`] (see
    /// [`codex`]); [`Shared::collection_content`] reads either.
    pub fn codex(&self) -> Arc<codex::CodexState> {
        self.codex.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Replaces the Codex state (reload, the Codex writer, a switch of the active collection).
    pub fn set_codex(&self, codex: Arc<codex::CodexState>) {
        *self.codex.write().unwrap_or_else(|e| e.into_inner()) = codex;
        self.search.changed();
    }

    /// A collection's current documents: the show's for the active collection, the Codex
    /// state's for any other. `None` for a collection that isn't there.
    pub fn collection_content(
        &self,
        id: model::CollectionId,
    ) -> Option<Arc<data::CollectionContent>> {
        // Both locks, the Codex's first (as in `set_both`): a switch of the active collection
        // is never seen half done.
        let codex = self.codex.read().unwrap_or_else(|e| e.into_inner());
        if codex.active == id {
            let data = self.data.read().unwrap_or_else(|e| e.into_inner());
            return Some(data.content.clone());
        }
        codex.collection(id)?.content.clone()
    }

    /// Replaces the documents and the Codex state together (a switch of the active collection,
    /// a reload): readers of [`Shared::collection_content`] see both or neither.
    pub fn set_both(&self, data: Arc<ShowData>, codex: Arc<codex::CodexState>) {
        let old;
        {
            let mut c = self.codex.write().unwrap_or_else(|e| e.into_inner());
            let mut d = self.data.write().unwrap_or_else(|e| e.into_inner());
            old = std::mem::replace(&mut *d, data.clone());
            *c = codex;
        }
        self.search.changed();
        self.transept_follows(&old, &data);
    }

    /// Render-side version of the show state (bumped on every publish).
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// The render-side copy of the show state.
    pub fn state(&self) -> ShowState {
        lock(&self.show).clone()
    }

    /// Hands a new show state to the render thread (called by the show actor only).
    pub fn publish(&self, state: ShowState) {
        self.shadow.take(&self.data(), &state, &self.signage);
        *lock(&self.show) = state;
        self.version.fetch_add(1, Ordering::AcqRel);
        self.send_render(Cmd::Wake);
    }

    /// Asks the render thread to plan every screen again without a show state change (signage
    /// channels' new pictures).
    pub fn wake_render(&self) {
        self.shadow.take(&self.data(), &self.state(), &self.signage);
        self.version.fetch_add(1, Ordering::AcqRel);
        self.send_render(Cmd::Wake);
    }

    /// Sends a message to the render thread (false when it is gone).
    pub fn send_render(&self, cmd: Cmd) -> bool {
        lock(&self.wake).send(cmd).is_ok()
    }

    /// Logs a notice and sends it to every client (and to clients that connect soon after).
    pub fn notice(&self, level: NoticeLevel, message: impl Into<String>) {
        self.notice_keyed(level, message, None);
    }

    /// A notice with a stable `key`: clients replace an earlier notice with the same key
    /// instead of stacking it, and so does the list replayed to new connections.
    pub fn notice_keyed(
        &self,
        level: NoticeLevel,
        message: impl Into<String>,
        key: Option<String>,
    ) {
        let message = message.into();
        match level {
            NoticeLevel::Info => tracing::info!("{message}"),
            NoticeLevel::Warning => tracing::warn!("{message}"),
            NoticeLevel::Error => tracing::error!("{message}"),
        }
        let m = Arc::new(ServerMessage::Notice {
            level,
            message,
            key: key.clone(),
        });
        {
            let mut r = lock(&self.recent_notices);
            if let Some(k) = &key {
                r.retain(|old| {
                    !matches!(old.as_ref(), ServerMessage::Notice { key: Some(o), .. } if o == k)
                });
            }
            if r.len() == RECENT_NOTICES {
                r.pop_front();
            }
            r.push_back(m.clone());
        }
        let _ = self.events.send(m);
    }

    /// Forgets the notice with `key`: clients that connect from now on aren't told of it.
    pub fn drop_notice(&self, key: &str) {
        lock(&self.recent_notices).retain(
            |old| !matches!(old.as_ref(), ServerMessage::Notice { key: Some(o), .. } if o == key),
        );
    }

    /// The most recent notices (oldest first).
    pub fn recent_notices(&self) -> Vec<Arc<ServerMessage>> {
        lock(&self.recent_notices).iter().cloned().collect()
    }

    /// Announces the media files a presentation is missing, once per presentation per data
    /// load (when it is opened or triggered): one notice keyed `missingMedia:<id>`. The files
    /// are added to the diagnostics' missing-media list. Does file I/O (one `stat` per asset).
    pub fn announce_presentation_media(&self, id: model::PresentationId) {
        let data = self.data();
        let Some(p) = data.content.presentation(id) else {
            return;
        };
        if !lock(&self.announced).insert(id) {
            return;
        }
        let assets = data.content.presentation_assets(p);
        // A show box copies what it doesn't have yet (the presentation is about to be shown).
        codex::mirror::want(self, &assets);
        let missing: Vec<String> = assets
            .into_iter()
            .filter_map(|a| data.content.asset_path(a).err())
            .collect();
        if missing.is_empty() {
            return;
        }
        {
            let mut d = lock(&self.diagnostics);
            for why in &missing {
                d.known_missing(why);
            }
        }
        self.status_changed.notify_one();
        let n = missing.len();
        self.notice_keyed(
            NoticeLevel::Warning,
            format!(
                "{n} media file{} missing in '{}'",
                if n == 1 { "" } else { "s" },
                p.name
            ),
            Some(format!("missingMedia:{}", id.0)),
        );
    }

    /// Forgets which presentations were announced (after a reload).
    pub fn reset_announced(&self) {
        lock(&self.announced).clear();
    }

    /// The running screens, in sort order.
    pub fn screens(&self) -> Arc<Vec<Arc<ScreenRuntime>>> {
        self.screens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn set_screens(&self, list: Vec<Arc<ScreenRuntime>>) {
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

    /// Asks the render thread to re-render (screens were added or reconfigured).
    pub fn rerender(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
        self.send_render(Cmd::Wake);
    }
}

/// A font that did not resolve exactly, with its use count.
#[derive(Clone, Debug)]
struct FontDiag {
    info: FontIssueInfo,
}

/// Render diagnostics accumulated since start, deduplicated.
///
/// Operators see them as a few **rolling notices** with stable keys (`fonts`, `unsupported`,
/// `notes`) that are re-sent, replacing the previous one, only when their count grows; the full
/// lists are in `GET /api/v1/diagnostics`. Missing media are announced per presentation (see
/// [`Shared::announce_presentation_media`]), not per file.
#[derive(Default)]
pub struct Diagnostics {
    fonts: BTreeMap<String, FontDiag>,
    media: BTreeMap<(String, String), u64>,
    unsupported: BTreeMap<String, u64>,
    notes: BTreeMap<String, u64>,
    /// Categories whose rolling notice is out of date.
    fonts_changed: bool,
    unsupported_changed: bool,
    /// The newest note, when a new one arrived since the last notice.
    new_note: Option<String>,
}

impl Diagnostics {
    /// Adds a renderer report.
    pub fn merge(&mut self, r: &RenderReport) {
        for f in &r.fonts {
            let matched = format!("{:?}", f.matched);
            let matched = matched[..1].to_lowercase() + &matched[1..];
            let key = format!(
                "{}|{}|{}|{:?}|{}|{}|{}|{}",
                f.requested.family,
                f.requested.weight,
                f.requested.italic,
                f.requested.postscript_name,
                f.used_family,
                matched,
                f.synthetic_bold,
                f.synthetic_italic
            );
            match self.fonts.get_mut(&key) {
                Some(e) => e.info.uses += f.uses,
                None => {
                    self.fonts_changed = true;
                    self.fonts.insert(
                        key,
                        FontDiag {
                            info: FontIssueInfo {
                                family: f.requested.family.clone(),
                                weight: f.requested.weight as u32,
                                italic: f.requested.italic,
                                used_family: f.used_family.clone(),
                                matched,
                                synthetic_bold: f.synthetic_bold,
                                synthetic_italic: f.synthetic_italic,
                                uses: f.uses,
                            },
                        },
                    );
                }
            }
        }
        for m in &r.media {
            self.media_issue(&m.source, &m.problem, m.uses);
        }
        for (u, n) in &r.unsupported {
            let e = self.unsupported.entry(u.clone()).or_default();
            if *e == 0 {
                self.unsupported_changed = true;
            }
            *e += n;
        }
    }

    fn media_issue(&mut self, source: &str, problem: &str, uses: u64) {
        *self
            .media
            .entry((source.to_string(), problem.to_string()))
            .or_default() += uses;
    }

    /// Records a media file found missing without drawing it (a presentation's media list):
    /// it shows in the diagnostics list with no uses yet.
    pub fn known_missing(&mut self, why: &str) {
        self.media_issue(why, "not located", 0);
    }

    /// Records a server-side issue: `kind` `media` = a background that could not be located,
    /// anything else = a note.
    pub fn note(&mut self, kind: &str, text: &str) {
        if kind == "media" {
            self.media_issue(text, "not located", 1);
            return;
        }
        let e = self.notes.entry(text.to_string()).or_default();
        if *e == 0 {
            self.new_note = Some(text.to_string());
        }
        *e += 1;
    }

    /// The rolling notices that changed since the last call: `(level, message, key)`.
    pub fn take_new(&mut self) -> Vec<(NoticeLevel, String, String)> {
        let mut out = Vec::new();
        if std::mem::take(&mut self.fonts_changed) {
            let fonts = self.fonts_sorted();
            let n = fonts.len();
            let list: Vec<String> = fonts
                .iter()
                .take(3)
                .map(|f| {
                    format!(
                        "{}{}{} → {}",
                        f.family,
                        if f.weight == 400 {
                            String::new()
                        } else {
                            format!(" {}", f.weight)
                        },
                        if f.italic { " italic" } else { "" },
                        f.used_family
                    )
                })
                .collect();
            let mut msg = format!(
                "{n} font{} not matched exactly: {}",
                if n == 1 { "" } else { "s" },
                list.join("; ")
            );
            if n > list.len() {
                msg.push_str(&format!("; and {} more", n - list.len()));
            }
            msg.push_str(" (see Diagnostics)");
            out.push((NoticeLevel::Info, msg, "fonts".to_string()));
        }
        if std::mem::take(&mut self.unsupported_changed) {
            let n = self.unsupported.len();
            let list: Vec<&str> = self
                .unsupported
                .keys()
                .take(3)
                .map(String::as_str)
                .collect();
            let more = if n > list.len() { ", …" } else { "" };
            out.push((
                NoticeLevel::Info,
                format!(
                    "{n} unsupported feature{} met: {}{more} (see Diagnostics)",
                    if n == 1 { "" } else { "s" },
                    list.join(", ")
                ),
                "unsupported".to_string(),
            ));
        }
        if let Some(note) = self.new_note.take() {
            let others = self.notes.len().saturating_sub(1);
            let msg = if others > 0 {
                format!(
                    "{note} (and {others} other note{}, see Diagnostics)",
                    if others == 1 { "" } else { "s" }
                )
            } else {
                note
            };
            out.push((NoticeLevel::Warning, msg, "notes".to_string()));
        }
        out
    }

    fn fonts_sorted(&self) -> Vec<FontIssueInfo> {
        let mut fonts: Vec<FontIssueInfo> = self.fonts.values().map(|f| f.info.clone()).collect();
        fonts.sort_by_key(|f| std::cmp::Reverse(f.uses));
        fonts
    }

    /// Issue counts.
    pub fn summary(&self, load_issues: usize) -> DiagnosticsSummary {
        let fonts = self.fonts.values().map(|f| f.info.matched.as_str());
        let (mut subs, mut misses) = (0, 0);
        for m in fonts {
            match m {
                "substituted" => subs += 1,
                "fallback" => misses += 1,
                _ => {}
            }
        }
        DiagnosticsSummary {
            font_substitutions: subs,
            font_misses: misses,
            missing_media: self.media.len() as u32,
            unsupported: self.unsupported.len() as u32,
            notes: self.notes.len() as u32,
            load_issues: load_issues as u32,
            skipped_actions: 0,
        }
    }

    /// Full report.
    pub fn report(&self, shared: &Shared) -> DiagnosticsReport {
        let count = |m: &BTreeMap<String, u64>| -> Vec<IssueCount> {
            m.iter()
                .map(|(k, n)| IssueCount {
                    what: k.clone(),
                    detail: String::new(),
                    count: *n,
                })
                .collect()
        };
        let data = shared.data();
        DiagnosticsReport {
            adapter: lock(&shared.adapter).as_ref().map(|a| a.to_string()),
            uptime_seconds: shared.started.elapsed().as_secs(),
            fonts: self.fonts_sorted(),
            missing_media: self
                .media
                .iter()
                .map(|((s, p), n)| IssueCount {
                    what: s.clone(),
                    detail: p.clone(),
                    count: *n,
                })
                .collect(),
            unsupported: count(&self.unsupported),
            notes: count(&self.notes),
            load_issues: data
                .report
                .issues
                .iter()
                .map(|i| LoadIssueInfo {
                    file: std::path::Path::new(&i.file)
                        .strip_prefix(&data.root)
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|_| i.file.clone()),
                    error: i.error.clone(),
                    too_new: i.too_new,
                })
                .collect(),
        }
    }
}

/// A running server (API + show actor + render thread + outputs + mDNS).
pub struct RunningServer {
    /// The address the API listens on.
    pub addr: SocketAddr,
    /// Shared state (tests inspect it).
    pub shared: Arc<Shared>,
    shutdown: Option<tokio::sync::watch::Sender<bool>>,
    /// Stops the media jobs (probes and media preparation) first thing in a shutdown, before
    /// anything else stops: a conversion cut off by the stop is kept for the next start, never
    /// taken for a failure (R1-1).
    media_stop: tokio::sync::watch::Sender<bool>,
    task: Option<tokio::task::JoinHandle<anyhow::Result<()>>>,
    mdns: Option<protocol::discover::Advertiser>,
}

impl RunningServer {
    /// Stops the recording and streams (files finished), the API (in-flight requests finish,
    /// WebSockets close), the render thread, every output and the mDNS advertisement.
    pub async fn shutdown(mut self) -> anyhow::Result<()> {
        let _ = self.media_stop.send(true);
        if let Some(ad) = self.mdns.take() {
            tokio::task::spawn_blocking(move || ad.stop()).await?;
        }
        let sh = self.shared.clone();
        tokio::task::spawn_blocking(move || {
            // First, while the render thread still runs: recordings are finished (trailer
            // written) and streams closed (X3-1).
            sh.gateways.shutdown();
            sh.mirror.stop();
            sh.codex_link.stop();
            sh.site.shutdown();
            sh.codex_member.stop();
            sh.library.stop();
            sh.live_sources.shutdown();
            sh.captions.stop();
            sh.transept_streams.shutdown();
            sh.transept_sound.shutdown();
            sh.transept.stop();
            sh.cantor.stop();
        })
        .await?;
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(true);
        }
        match self.task.take() {
            Some(task) => task.await?,
            None => Ok(()),
        }
    }

    /// The current pairing code (what the server log shows; empty at a relay that has no code
    /// from its site yet).
    pub fn pairing_code(&self) -> String {
        self.shared
            .pairing_code()
            .map(|c| c.code)
            .unwrap_or_default()
    }
}

/// Dropped without [`RunningServer::shutdown`] (a panicking test, an aborted start-up): the
/// server still stops, without blocking the caller, which may be an async thread or a runtime
/// being torn down. The API, the render thread and the outputs stop through the shutdown
/// signal (or with the runtime's tasks); the recording and streams, the Site Manager and the
/// mDNS advertisement, which hold threads and ports of their own, stop on a thread of their
/// own.
impl Drop for RunningServer {
    fn drop(&mut self) {
        let Some(tx) = self.shutdown.take() else {
            return;
        };
        let _ = self.media_stop.send(true);
        let _ = tx.send(true);
        let (sh, mdns) = (self.shared.clone(), self.mdns.take());
        let stop = move || {
            sh.gateways.shutdown();
            sh.mirror.stop();
            sh.codex_link.stop();
            sh.library.stop();
            if let Some(ad) = mdns {
                ad.stop();
            }
            sh.site.shutdown();
            sh.codex_member.stop();
            sh.live_sources.shutdown();
            sh.captions.stop();
            sh.transept_streams.shutdown();
            sh.transept_sound.shutdown();
            sh.transept.stop();
            sh.cantor.stop();
        };
        if let Err(e) = std::thread::Builder::new()
            .name("server-drop".into())
            .spawn(stop)
        {
            tracing::warn!("stopping the dropped server's site: {e}");
        }
    }
}

/// Keeps the mDNS record's site name (TXT `site`) up to date: looked at again whenever the
/// site's status changes (`siteChanged` `status`: renamed, joined another site, left it).
fn advertise_site_name(
    shared: &Arc<Shared>,
    updater: protocol::discover::AdvertUpdater,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let sh = shared.clone();
    let mut events = shared.events.subscribe();
    let mut shown = shared.site.advertised_name();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                ev = events.recv() => match ev {
                    Ok(m) => {
                        let status = matches!(&*m, ServerMessage::SiteChanged { parts }
                            if parts.contains(&protocol::SitePart::Status));
                        if !status {
                            continue;
                        }
                    }
                    // Missed some: look again.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
                _ = stop.wait_for(|s| *s) => break,
            }
            let site = sh.site.clone();
            let Ok(now) = tokio::task::spawn_blocking(move || site.advertised_name()).await else {
                break;
            };
            if now == shown {
                continue;
            }
            match updater.set_site(now.as_deref()) {
                Ok(()) => tracing::info!(site = ?now, "the mDNS record's site name changed"),
                Err(e) => tracing::warn!("updating the mDNS record's site name: {e}"),
            }
            shown = now;
        }
    });
}

/// The environment variable that keeps FFmpeg's Vulkan Video encoders out of IDN's FFmpeg
/// probe ([`vulkan_encode_off`]).
pub const VULKAN_ENCODE_SWITCH: &str = "IDN_VULKAN_ENCODE";

/// Turns IDN's Vulkan Video encoders off for this process (`IDN_VULKAN_ENCODE=off`), unless
/// the variable is already set (the user's choice wins). The renderer owns Vulkan in this
/// process: with the switch off, IDN's FFmpeg probe makes neither its own wgpu instance nor
/// an FFmpeg Vulkan device, and no Vulkan Video encoder opens one later (for example when a
/// recording starts while the renderer draws), so nothing else creates Vulkan instances or
/// devices beside the renderer (the Vulkan loader race in the `render` crate docs; M-4).
/// VA-API, NVENC and the CPU encoders still work.
///
/// Call it at the very start of the process, before any thread is started: setting the
/// environment is unsafe while other threads may read it. The `vesper` binary does this in
/// `main`; an embedder of [`start`] must do it itself (or set the variable before launching
/// the process), as [`start`] runs inside an async runtime whose threads already exist.
pub fn vulkan_encode_off() {
    if std::env::var_os(VULKAN_ENCODE_SWITCH).is_none() {
        // SAFETY: documented to run before the process starts any thread.
        unsafe { std::env::set_var(VULKAN_ENCODE_SWITCH, "off") };
    }
}

/// Loads the data directory, starts the render thread, the outputs, the show actor, the API
/// and the mDNS advertisement.
///
/// Call [`vulkan_encode_off`] first, before the process starts any thread (the `vesper`
/// binary does): it isn't safe to set here.
pub async fn start(config: ServerConfig) -> anyhow::Result<RunningServer> {
    let t0 = Instant::now();
    let config_github_tick = config.github_tick;
    // An empty data folder (a fresh install) becomes a data directory; a missing one is
    // refused (a mistyped --data path).
    anyhow::ensure!(
        config.data_dir.is_dir(),
        "the data directory {} does not exist",
        config.data_dir.display()
    );
    let portable = config.data_dir.join("portable");
    if !portable.is_dir() {
        std::fs::create_dir_all(&portable)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", portable.display()))?;
        tracing::info!("created {}", portable.display());
    }
    // The server's identity first: a new Codex collection is named after the server.
    let dir = config.data_dir.clone();
    let trust = config.trust_localhost;
    let auth = tokio::task::spawn_blocking(move || auth::Auth::load(&dir, trust)).await??;
    let dir = config.data_dir.clone();
    let name = auth.identity().name;
    let library = codex::library::MediaLibrary::new();
    let lib = library.clone();
    let (data, codex) =
        tokio::task::spawn_blocking(move || codex::load(&dir, &name, &lib)).await??;
    tracing::info!(
        presentations = data.content.presentations.len(),
        playlists = data.content.playlists.len(),
        screens = data.screens.len(),
        looks = data.looks.len(),
        media_assets = data.content.assets.len(),
        output_bindings = data.outputs.len(),
        issues = data.report.issues.len(),
        ms = t0.elapsed().as_millis() as u64,
        "data directory loaded from {}",
        config.data_dir.display()
    );
    let too_new = data.report.issues.iter().filter(|i| i.too_new).count();
    if too_new > 0 {
        tracing::warn!("{too_new} documents come from a newer schema and were refused");
    }
    if data.screens.is_empty() {
        tracing::warn!("the data directory has no screens; nothing will be rendered");
    }
    mono::mark("documents read");
    let data = Arc::new(data);
    // Room for a collection switch's or a reload's burst of documentChanged events (one per
    // document); a client that still falls behind gets the `lagged` notice and reloads.
    let (events, _) = broadcast::channel(4096);
    library.set_events(events.clone());
    let dir = config.data_dir.clone();
    let (site_cfg, tx_events, name) = (config.site.clone(), events.clone(), auth.identity().name);
    let site =
        tokio::task::spawn_blocking(move || site::Site::load(&dir, &name, site_cfg, tx_events))
            .await??;
    // The machine's IDN Node (hosted here, a client, or none), for `SiteStatus.idnNode` and
    // Mosaic.
    let mosaic_nodes: Arc<dyn mosaic::Nodes> = config
        .mosaic_nodes
        .clone()
        .unwrap_or_else(|| Arc::new(mosaic::IdnNodes::new(false)));
    site.report_idn_node({
        let nodes = mosaic_nodes.clone();
        Arc::new(move || nodes.status())
    });
    // The Node hosted here, named to the site's Site Manager at each of its starts. `vesper`
    // opens its Node before the server starts, so the first start has it already.
    site.report_host_node({
        let nodes = mosaic_nodes.clone();
        Arc::new(move || nodes.host_identity())
    });
    // ...and told, after each of those starts, that this Site Manager is its own: in the site
    // with no join code or approval, and in the restored site after a restore.
    site.report_own_site_manager({
        let nodes = mosaic_nodes.clone();
        Arc::new(move |sm| nodes.own_site_manager(sm))
    });

    let mut ropts = config.renderer.clone();
    ropts.font_substitutions = data.font_substitutions.clone();
    // Images decode on the renderer's worker pool; live renders never wait for them.
    ropts.wait_for_images = false;
    let font_dir = data.root.join("fonts");
    if font_dir.is_dir() {
        ropts.font_dirs.push(font_dir);
    }
    // The media library's fonts on this box: the renderer and the measurer take them in
    // whenever they change.
    let library_fonts = render::LibraryFonts::new();
    ropts.library_fonts = Some(library_fonts.clone());
    {
        let lf = library_fonts.clone();
        library.set_font_sink(Box::new(move |files| {
            if lf.set(files) {
                tracing::info!("the media library's fonts on this box changed");
            }
        }));
    }

    let (tx, rx) = std::sync::mpsc::channel();
    mono::mark("site read");
    let resumed = resume::load();
    let resuming = resumed.is_some();
    let initial =
        resumed.unwrap_or_else(|| ShowState::initial(&data, show::load_live_look(&data.root)));
    let transept = Arc::new(transept::Transept::load(&config.data_dir, events.clone()));
    let transept_sound = Arc::new(transept_sound::TranseptSound::new(
        transept.clone(),
        events.clone(),
    ));
    let transept_streams = Arc::new(transept_streams::TranseptStreams::load(
        &config.data_dir,
        transept.clone(),
        transept_sound.clone(),
        events.clone(),
    ));
    let shared = Arc::new(Shared {
        decoder: std::sync::OnceLock::new(),
        show: Mutex::new(initial.clone()),
        data: RwLock::new(data.clone()),
        codex: RwLock::new(Arc::new(codex)),
        codex_writer: codex::writer::Writer::new(),
        uploads: codex::uploads::Uploads::new(config.codex.clone()),
        codex_member: codex::member::OwnMembership::new(&config.data_dir),
        library: library.clone(),
        codex_link: codex::link::Link::new(&config.codex),
        mirror: codex::mirror::Mirror::new(&config.codex),
        search: codex::search::SearchIndex::new(),
        backups: codex::backups::Backups::new(config.codex.backups.clone()),
        exports: codex::export::Exports::new(config.codex.export.clone()),
        adopt: codex::adopt::Adopter::new(),
        mdns_on: std::sync::atomic::AtomicBool::new(false),
        listening: std::sync::OnceLock::new(),
        version: AtomicU64::new(0),
        screens: RwLock::new(Arc::new(Vec::new())),
        dev: config.dev.clone(),
        config_lock: Mutex::new(()),
        diagnostics: Mutex::new(Diagnostics::default()),
        adapter: Mutex::new(None),
        render_caches: Mutex::new(Vec::new()),
        fonts: Mutex::new((Vec::new(), String::new())),
        fonts_generation: AtomicU64::new(0),
        library_fonts,
        fonts_missing_memo: Mutex::new(None),
        print_fonts: exports::PrintFonts::new(ropts.font_dirs.clone(), ropts.system_fonts),
        slide_exports: exports::SlideExports::new(config.data_dir.join("export-spool")),
        font_options: ropts.clone(),
        measurer: std::sync::OnceLock::new(),
        wake: Mutex::new(tx.clone()),
        started: Instant::now(),
        presence: presence::Presence::new(events.clone()),
        updates: updates::Updates::open(&config.data_dir, &config.update_keys)?,
        releases: Arc::new(releases::Releases::open(
            &config.data_dir,
            config.github_api.clone(),
        )),
        mosaic: mosaic::Mosaic::load(&config.data_dir, config.mosaic_poll, mosaic_nodes.clone()),
        transept,
        transept_streams,
        transept_sound,
        transept_video: Arc::new(transept_video::VideoHub::new()),
        cantor: Arc::new(cantor::Cantor::load(
            &config.data_dir,
            events.clone(),
            config.cantor_phone_port,
        )),
        signage: Arc::new(signage::Signage::load(
            &config.data_dir,
            config.open_meteo.clone(),
        )),
        events,
        recent_notices: Mutex::new(VecDeque::new()),
        announced: Mutex::new(Default::default()),
        status_changed: Notify::new(),
        auth,
        site,
        videos: Mutex::new(Default::default()),
        element_plays: Default::default(),
        live_sound: Mutex::new(None),
        shadow: shadow::Shadow::default(),
        video_thumbs: Mutex::new(thumbs::BytesLru::new(32 << 20)),
        video_durations: Mutex::new(Default::default()),
        sound: sound::Hub::start(&data.audio_device, config.audio_device.clone()),
        live_sources: live_sources::LiveSources::default(),
        step_groups: Arc::default(),
        displays: displays::Displays::new(
            config
                .displays
                .clone()
                .unwrap_or_else(displays::platform_source),
        ),
        audios: Mutex::new(Default::default()),
        captions: captions::Hub::with_options(&data.root, config.captions.clone()),
        gateways: gateways::Gateways::load(&config.data_dir),
        ccli: ccli::CcliLog::new(&config.data_dir),
        last_used: last_used::LastUsed::new(&config.data_dir),
        cues: service_on::Cues::default(),
        cloud_restore: cloud_restore::CloudRestore::load(&config.data_dir),
        translate: translate::Translation::new(&data.root, &config.translation),
        launcher_api: config.launcher_api.clone(),
        idn_doctor: idn_doctor::IdnDoctor::new(
            config.idn_doctor.clone(),
            {
                let nodes = mosaic_nodes.clone();
                Arc::new(move || {
                    if let Some(why) = nodes.hosting_failed() {
                        idn_doctor::MachineNode::Failed(why)
                    } else if nodes.status().mode != protocol::IdnNodeMode::Unavailable {
                        idn_doctor::MachineNode::InUse
                    } else {
                        idn_doctor::MachineNode::NotUsed
                    }
                })
            },
            {
                let nodes = mosaic_nodes.clone();
                Arc::new(move || nodes.doctor_node())
            },
        ),
    });
    shared.live_sources.bind(Arc::downgrade(&shared));
    shared.captions.bind(Arc::downgrade(&shared));
    if let Some(look) = initial
        .look
        .and_then(|id| data.looks.iter().find(|l| l.id == id))
    {
        tracing::info!(look = %look.name, "active look");
    }
    if !data.report.issues.is_empty() {
        shared.notice(
            NoticeLevel::Warning,
            format!(
                "{} documents could not be loaded (see diagnostics)",
                data.report.issues.len()
            ),
        );
    }

    // FFmpeg is probed (once per process) before the render thread makes its GPU device:
    // the probe stands up FFmpeg's own Vulkan instance and device, and creating an instance
    // while another thread renders through the Vulkan loader can crash it (see the `render`
    // crate docs, "One GPU device per process"; M-4).
    mono::mark("server state made");
    tokio::task::spawn_blocking(media::warm_up).await?;
    mono::mark("ffmpeg looked at");
    let sh = shared.clone();
    let engine = tokio::task::spawn_blocking(move || Engine::start(sh, ropts, tx, rx)).await??;
    mono::mark("renderer ready");
    let plays: Vec<u64> = initial.continues.keys().copied().collect();
    let show = actor::spawn(shared.clone(), initial);
    if resuming {
        // The outputs open once what was live can be drawn.
        let limit = Instant::now() + std::time::Duration::from_secs(5);
        while plays.iter().any(|p| shared.video(*p).is_none()) && Instant::now() < limit {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        mono::mark("videos open");
    }
    let sh = shared.clone();
    let d = data.clone();
    tokio::task::spawn_blocking(move || engine::apply_config(&sh, &d)).await?;
    mono::mark("outputs open");
    resume::keep(&shared);
    gpu_load::from_env();
    let signage_show = show.clone();
    let mirror_show = show.clone();
    let transept_show = show.clone();
    let bins_show = show.clone();
    let thumbs = Arc::new(thumbs::Thumbnails::new(shared.clone()));
    let (stx, srx) = tokio::sync::watch::channel(false);
    let (media_stop, media_srx) = tokio::sync::watch::channel(false);
    let media_jobs = codex::worker::MediaWorker::start(
        shared.codex_server(),
        Arc::new(show.clone()),
        config.codex.media_workers,
        config.codex.media_prep,
        config.codex.converter.clone(),
        media_srx,
    );
    codex::search::start(&shared.codex_server());
    let app = api::AppState {
        shared: shared.clone(),
        codex: shared.codex_server(),
        show,
        thumbs,
        previews: Arc::new(preview::PreviewHub::default()),
        shutdown: srx.clone(),
        ui_dir: config
            .ui_dir
            .clone()
            .filter(|d| d.join("index.html").is_file()),
        media_thumbs: Arc::new(tokio::sync::Semaphore::new(4)),
        media_jobs,
        ws_ping: config.ws_ping.max(std::time::Duration::from_millis(10)),
        resplits: Default::default(),
        pptx: Arc::new(codex::pptx::PptxJobs::new(config.slide_pictures.clone())),
        remote_compat: Arc::new(remote_compat::RemoteCompat::new(config.listen.ip())),
        scripture: {
            let mut dirs = Vec::new();
            if let Some(d) = &config.scripture_dir {
                dirs.push((d.clone(), protocol::ScriptureOrigin::Bundled));
            }
            dirs.push((
                config.data_dir.join("scripture"),
                protocol::ScriptureOrigin::Local,
            ));
            let yv = vesper_scripture::youversion::Options {
                api: config.youversion_api.clone(),
                built_in_key: config.youversion_key.clone(),
                data_dir: Some(config.data_dir.clone()),
            };
            Arc::new(
                tokio::task::spawn_blocking(move || {
                    vesper_scripture::Scripture::load(&dirs).with_youversion(Arc::new(
                        vesper_scripture::youversion::YouVersion::new(&yv),
                    ))
                })
                .await?,
            )
        },
    };
    match (&config.ui_dir, &app.ui_dir) {
        (Some(_), Some(d)) => tracing::info!("serving the control UI from {}", d.display()),
        (Some(d), None) => tracing::warn!(
            "no control UI at {} (index.html missing); / will answer 404",
            d.display()
        ),
        _ => {}
    }

    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    mono::mark("API listening");
    let _ = shared.listening.set(addr);
    let identity = shared.auth.identity();
    tracing::info!(
        server = %identity.name,
        id = %identity.id,
        trust_localhost = config.trust_localhost,
        "control API listening on http://{addr}{}/",
        protocol::API_PREFIX
    );
    // Remote API compatibility (off unless switched on), on the API's interface.
    let compat = app.remote_compat.clone();
    let root = config.data_dir.clone();
    let compat_settings =
        tokio::task::spawn_blocking(move || remote_compat::load_settings(&root)).await?;
    compat.apply(&app, compat_settings).await;
    let router = api::router(app);
    // The Vesper API over IDN's link (the LAN's PCs and remote access): served into this
    // router in-process.
    {
        let site = shared.site.clone();
        let h = link_api::handler(router.clone(), tokio::runtime::Handle::current());
        // The pairing routes alone, for machines joined with an off-site join token.
        let pairing = link_api::pairing_handler(router.clone(), tokio::runtime::Handle::current());
        // The site's Codex to the site's machines over the link (L3b), in-process too.
        let codex = vesper_codex::link_stream::site_service(
            &shared.codex_server(),
            tokio::runtime::Handle::current(),
        );
        // And its media library (`codex::link_library`), at every start of the link.
        let cs = shared.codex_server();
        tokio::task::spawn_blocking(move || {
            site.set_link_api(h);
            site.set_link_service(protocol::LINK_PAIRING_SERVICE, pairing);
            site.set_link_service(protocol::LINK_CODEX_SERVICE, codex);
            vesper_codex::link_library::apply(&cs);
        })
        .await?;
    }
    // The Codex runs show boxes' forwarded writes through these routes (write-through).
    shared.codex_link.set_router(router.clone(), addr);
    let mut srx_serve = srx;
    let task = tokio::spawn(async move {
        // TCP_NODELAY: state + result are two small WebSocket frames written back to back;
        // with Nagle's algorithm the second waits for the client's delayed ACK (~40 ms).
        let listener = axum::serve::ListenerExt::tap_io(listener, |tcp| {
            if let Err(e) = tcp.set_nodelay(true) {
                tracing::debug!("TCP_NODELAY: {e}");
            }
        });
        let served = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = srx_serve.wait_for(|stop| *stop).await;
        })
        .await;
        tracing::info!("API stopped; stopping the render thread");
        tokio::task::spawn_blocking(move || engine.stop()).await?;
        tracing::info!("server stopped");
        served.map_err(anyhow::Error::from)
    });

    let mdns = if config.mdns {
        let ad = protocol::discover::Advertisement {
            id: identity.id.to_string(),
            name: identity.name.clone(),
            site: shared.site.advertised_name(),
            version: VERSION.to_string(),
            port: addr.port(),
        };
        match tokio::task::spawn_blocking(move || protocol::discover::Advertiser::start(&ad))
            .await?
        {
            Ok(a) => {
                tracing::info!(
                    "advertising {} over mDNS ({})",
                    a.fullname(),
                    protocol::MDNS_SERVICE_TYPE
                );
                shared.mdns_on.store(true, Ordering::Release);
                if let Some(u) = a.updater() {
                    advertise_site_name(&shared, u, stx.subscribe());
                }
                Some(a)
            }
            Err(e) => {
                shared.notice(
                    NoticeLevel::Warning,
                    format!("mDNS advertisement failed ({e}); clients must enter the address"),
                );
                None
            }
        }
    } else {
        None
    };

    // Hot-plug of the attached displays.
    displays::watch(shared.clone(), stx.subscribe());

    // Live meters (the master bus, the audio inputs): at most 10 a second, only while a level
    // changes.
    let sh = shared.clone();
    let mut stop_levels = stx.subscribe();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(100));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last = (Vec::new(), 0, Vec::new());
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                _ = stop_levels.wait_for(|s| *s) => break,
            }
            let now = (
                sh.sound.engine.levels(),
                sh.sound.engine.xruns(),
                sh.sound.inputs.levels(),
            );
            if now != last {
                last = now.clone();
                let _ = sh.events.send(Arc::new(ServerMessage::AudioLevels {
                    levels: now.0,
                    xruns: now.1,
                    inputs: now.2,
                }));
            }
        }
    });

    // The site: start the Site Manager on the designated server (its events come on a thread
    // of its own), then look at what isn't an event (the approval window, PIN unlocks).
    let sh = shared.clone();
    tokio::task::spawn_blocking(move || {
        sh.site.start_up();
        // The Codex joins its own site (at once: the Site Manager runs beside it).
        sh.codex_member.follow(&sh.site, sh.codex_is_host());
        // So does Cantor's desk while Cantor is on (its phones' tokens and port).
        sh.cantor.follow_site(&sh.site);
        sh.codex_link
            .follow(&sh.codex_server(), sh.codex_member.enrollment());
    })
    .await?;
    // A show box follows the site's Codex (and a box that joins a site with one starts to).
    shared
        .mirror
        .start(&shared.codex_server(), Arc::new(mirror_show));
    // At a relay (a machine of another server's site) the site's code is shown, not this
    // server's own (logged once the site gives it).
    shared
        .auth
        .set_local_code_shown(!shared.site.relays_pairings());
    shared.auth.log_pairing_code();
    // Each new rolling code is told (`siteChanged pairingCodes`): the screens showing it
    // refetch.
    let site = std::sync::Arc::downgrade(&shared.site);
    shared.auth.set_on_change(move || {
        if let Some(s) = site.upgrade() {
            s.changed([protocol::SitePart::PairingCodes]);
        }
    });
    let sh = shared.clone();
    let mut stop_site = stx.subscribe();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(sh.site.config().tick);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                _ = stop_site.wait_for(|s| *s) => break,
            }
            let s = sh.clone();
            let ticked = tokio::task::spawn_blocking(move || {
                s.site.tick();
                s.codex_member.follow(&s.site, s.codex_is_host());
                s.cantor.follow_site(&s.site);
                s.cantor.set_library(s.cantor_library());
                s.codex_link
                    .follow(&s.codex_server(), s.codex_member.enrollment());
                s.adopt.resume(&s.codex_server());
            });
            if ticked.await.is_err() {
                break;
            }
            sh.auth.set_local_code_shown(!sh.site.relays_pairings());
        }
    });

    // The Codex's upkeep: expired trash entries go, change logs due are compacted (at start,
    // then hourly).
    let sh = shared.clone();
    let mut stop_codex = stx.subscribe();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                _ = stop_codex.wait_for(|s| *s) => break,
            }
            let cx = sh.codex_server();
            sh.codex_writer
                .tick(&cx, std::time::SystemTime::now())
                .await;
            sh.uploads.clean(&*sh, std::time::SystemTime::now()).await;
        }
    });

    // Vesper Transept: its preview video from the engine's pictures, and the engine itself
    // when the setting is on.
    shared
        .transept_video
        .set_source(Arc::new(transept_video::TranseptSource::new(
            &shared.transept,
        )));
    shared.transept_streams.start();
    shared.transept_sound.start(shared.sound.engine.tap());
    shared.transept_sound.set_cantor(&shared.cantor);
    shared.transept.set_host(Arc::new(TranseptHost(
        Arc::downgrade(&shared),
        transept_show.downgrade(),
    )));
    let sh = shared.clone();
    tokio::task::spawn_blocking(move || {
        let discovery = sh.transept_discovery();
        sh.transept.start_saved(&discovery);
    });

    // Vesper Cantor: the desk takes Vesper's program sound, and starts when the setting is on.
    let weak = Arc::downgrade(&shared);
    shared.cantor.set_tap(Arc::new(move || {
        weak.upgrade().map(|sh| sh.sound.engine.tap())
    }));
    // A recording that stopped by itself is told to every client (Oriel shows notices).
    let weak = Arc::downgrade(&shared);
    shared.cantor.set_notifier(Arc::new(move |message| {
        let Some(sh) = weak.upgrade() else { return };
        let key = cantor::alerts::NOTICE_KEY;
        match message {
            Some(m) => sh.notice_keyed(NoticeLevel::Error, m, Some(key.to_string())),
            None => sh.drop_notice(key),
        }
    }));
    let sh = shared.clone();
    tokio::task::spawn_blocking(move || {
        let discovery = sh.cantor_discovery();
        // Recordings into the Codex's media library while this box hosts it.
        sh.cantor.set_library(sh.cantor_library());
        sh.cantor.start_saved(&discovery);
    });

    // What started without the machine's IDN Node (nothing of it goes out until the Node is
    // there), and a desk whose folder another one still held: looked at again.
    let weak = Arc::downgrade(&shared);
    let mut stop_waits = stx.subscribe();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = tokio::time::sleep(NODE_LOOK) => {}
                _ = stop_waits.wait_for(|s| *s) => break,
            }
            let Some(sh) = weak.upgrade() else { break };
            let _ = tokio::task::spawn_blocking(move || sh.look_for_node()).await;
        }
    });

    // Cantor's phones: their expiry dates, looked at every second.
    cantor::voice::start(&shared, stx.subscribe());

    // Mosaic: the site's display boxes, read every few seconds (on the site's server).
    mosaic::start(&shared, stx.subscribe());
    mosaic::slideshow::start(&shared, stx.subscribe());

    // Signage: the channels' screens and outputs, their schedules and feeds (on the site's
    // server).
    signage::start(&shared, signage_show, stx.subscribe());

    // Presence and edit locks site-wide (a show box reports to the site's Codex; the Codex box
    // pushes the site's list to the boxes).
    codex::site_presence::start(&shared);
    // The Codex on this machine's own link, where this server is a machine of another
    // server's site (L3b).
    codex::link_service::start(&shared);

    // Settings backups: this box's settings looked at every `poll` (the daily snapshot, and
    // one a while after they last changed).
    let sh = shared.clone();
    let mut stop_backups = stx.subscribe();
    tokio::spawn(async move {
        let poll = sh.backups.options().poll;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(poll) => {}
                _ = stop_backups.wait_for(|s| *s) => break,
            }
            sh.backups
                .tick(&sh.codex_server(), std::time::SystemTime::now())
                .await;
        }
    });

    // Scheduled Codex exports: the schedule looked at every `tick` (and uploaded imports that
    // waited too long dropped). Their folder is told to the machine's IDN Node, whose part of
    // the site's cloud backup copies it: at the first look, again until it was taken, then
    // every ten minutes (a Node whose state was cleared learns it anew).
    let sh = shared.clone();
    let mut stop_exports = stx.subscribe();
    let nodes = mosaic_nodes.clone();
    tokio::spawn(async move {
        const TOLD_AGAIN: std::time::Duration = std::time::Duration::from_secs(600);
        let tick = sh.exports.options().tick;
        let folder =
            vesper_codex::export::Paths::new(&sh.codex_server().data().root).default_folder();
        let mut told: Option<std::time::Instant> = None;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(tick) => {}
                _ = stop_exports.wait_for(|s| *s) => break,
            }
            sh.exports.tick(&sh.codex_server()).await;
            // Once they are on, though the first isn't made yet: the backup then lists them.
            if told.is_none_or(|t| t.elapsed() >= TOLD_AGAIN)
                && (folder.is_dir()
                    || (sh.exports.status(&sh.codex_server()).await).is_ok_and(|s| s.active))
            {
                let (nodes, folder) = (nodes.clone(), folder.clone());
                match tokio::task::spawn_blocking(move || nodes.tell_exports(&folder)).await {
                    Ok(Ok(())) => told = Some(std::time::Instant::now()),
                    Ok(Err(e)) => tracing::debug!("the exports' folder for the cloud backup: {e}"),
                    Err(e) => tracing::warn!("the exports' folder for the cloud backup: {e}"),
                }
            }
        }
    });

    // A lost server restored here: its media, once the server started as it.
    tokio::spawn(cloud_restore::run(shared.clone(), stx.subscribe()));

    // The site's transfers to and from storage are paused while a service is on.
    let sh = shared.clone();
    let mut stop_service = stx.subscribe();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = tokio::time::sleep(service_on::EVERY) => {}
                _ = stop_service.wait_for(|s| *s) => break,
            }
            let sh = sh.clone();
            let told = tokio::task::spawn_blocking(move || {
                let restoring = sh.library.restoring();
                sh.site.service_on(service_on::on(&sh), restoring);
            });
            if let Err(e) = told.await {
                tracing::warn!("pausing transfers for a service: {e}");
            }
        }
    });

    // Changes noted as pending in the collections' change logs (a stop between a write and
    // its log entry, a failed append, the start's migrations): logged now, for show boxes.
    let sh = shared.clone();
    tokio::spawn(async move { sh.codex_writer.log_pending(&sh.codex_server()).await });

    // The media library's "in use" marks: at start, then after writes that change media
    // references (gathered for half a second).
    let sh = shared.clone();
    let mut stop_marks = stx.subscribe();
    shared.library.marks_due();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = sh.library.wait_marks_due() => {}
                _ = stop_marks.wait_for(|s| *s) => break,
            }
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                _ = stop_marks.wait_for(|s| *s) => break,
            }
            sh.codex_writer.refresh_marks(&sh.codex_server()).await;
        }
    });

    // Manual media bins on the media library's sets (on the box that hosts the Codex): the
    // one-time conversion at the first pass, then after writes and the library's set changes.
    tokio::spawn(codex::bin_sets::run(
        shared.codex_server(),
        Arc::new(bins_show.clone()),
        stx.subscribe(),
    ));
    // Media files' settings changed elsewhere (the library's `data_changed`), into what their
    // assets leave unset.
    tokio::spawn(codex::item_data::run(
        shared.codex_server(),
        Arc::new(bins_show),
        stx.subscribe(),
    ));

    // Vesper's releases on GitHub, into the site's update channel (when a check is due).
    let sh = shared.clone();
    let stop_releases = stx.subscribe();
    let tick = config_github_tick;
    tokio::spawn(async move {
        sh.releases
            .clone()
            .run(sh.clone(), tick, stop_releases)
            .await
    });

    // Rotate the pairing code on schedule so the log always shows a valid one.
    let sh = shared.clone();
    let mut stop = stx.subscribe();
    tokio::spawn(async move {
        loop {
            let left = sh
                .auth
                .pairing_code(protocol::PcRole::Operator)
                .expires_in_seconds
                .max(1);
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs(left)) => {
                    sh.auth.rotate_if_expired();
                }
                _ = stop.wait_for(|s| *s) => break,
            }
        }
    });

    Ok(RunningServer {
        addr,
        shared,
        shutdown: Some(stx),
        media_stop,
        task: Some(task),
        mdns,
    })
}
