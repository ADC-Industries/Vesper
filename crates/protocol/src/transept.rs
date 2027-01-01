//! Vesper Transept, the livestream switcher: its engine runs inside the Vesper server when the
//! Transept setting is on (`/api/v1/transept`). It covers **PTZ cameras** (the cameras kept on
//! the box, moving them, and their presets), the **switcher core** (program and preview, cut,
//! take, the T-bar, transitions, fade to black and the program format) and the **library**:
//! inputs besides cameras (network sources, stills, colours, Vesper's own screens, titles and
//! camera presets), scenes of placed layers (each camera has an automatic one), global layers
//! and the multiview's layout (see the README, "Transept"). Streams and recording come later
//! (`docs/TRANSEPT-PLAN.md`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Presets a camera has here (numbered `1`–`16`).
pub const TRANSEPT_PRESETS: u8 = 16;

/// At most this many cameras on one box.
pub const TRANSEPT_MAX_CAMERAS: usize = 32;

/// How long a VISCA camera has to answer a command before it reads `unreachable` (ms),
/// unless its control sets `replyTimeoutMs`.
pub const TRANSEPT_REPLY_TIMEOUT_MS: u32 = 1000;

/// The range a VISCA camera's `replyTimeoutMs` takes.
pub const TRANSEPT_REPLY_TIMEOUT_RANGE_MS: (u32, u32) = (50, 60_000);

/// How VISCA reaches a camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ViscaTransport {
    /// Sony's VISCA over IP (an 8-byte header with a sequence number), UDP; port 52381 by
    /// default.
    #[default]
    Ip,
    /// Plain VISCA bytes over TCP; port 5678 by default.
    Tcp,
    /// Plain VISCA bytes over UDP; port 1259 by default.
    Udp,
}

impl ViscaTransport {
    /// The port a camera listens on unless set otherwise.
    pub fn default_port(self) -> u16 {
        match self {
            ViscaTransport::Ip => 52381,
            ViscaTransport::Tcp => 5678,
            ViscaTransport::Udp => 1259,
        }
    }
}

/// What kind of camera it is: fills in its control's defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CameraModel {
    /// Any camera: the control as given.
    #[default]
    Generic,
    /// A PTZOptics camera: plain VISCA (no Sony header) over TCP, port 5678 by default, or over
    /// UDP, port 1259. VISCA `ip` (Sony's framing) is refused for it (`400`); a VISCA control
    /// without a port gets its transport's port written in, which the user can still change.
    PtzOptics,
}

impl CameraModel {
    /// The VISCA transport a new camera of this model is set up with (clients prefill it).
    pub fn default_transport(self) -> ViscaTransport {
        match self {
            CameraModel::Generic => ViscaTransport::Ip,
            CameraModel::PtzOptics => ViscaTransport::Tcp,
        }
    }

    /// The VISCA transports this model takes.
    pub fn transports(self) -> &'static [ViscaTransport] {
        match self {
            CameraModel::Generic => &[ViscaTransport::Ip, ViscaTransport::Tcp, ViscaTransport::Udp],
            CameraModel::PtzOptics => &[ViscaTransport::Tcp, ViscaTransport::Udp],
        }
    }
}

/// How a camera is moved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CameraControl {
    /// Not moved from here (a fixed camera).
    #[default]
    None,
    /// Over its own network video connection (an IDN or NDI®-compatible PTZ camera): needs
    /// the camera's `source`.
    Network,
    /// VISCA at `address` (a host name or IP address, without the port).
    Visca {
        /// How VISCA reaches it.
        transport: ViscaTransport,
        /// Host name or IP address.
        address: String,
        /// The port (absent: the transport's default).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        port: Option<u16>,
        /// How long the camera has to answer a command before it reads `unreachable`, ms
        /// ([`TRANSEPT_REPLY_TIMEOUT_RANGE_MS`]; absent: [`TRANSEPT_REPLY_TIMEOUT_MS`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        reply_timeout_ms: Option<u32>,
    },
}

/// A preset's name (`number` 1–[`TRANSEPT_PRESETS`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CameraPreset {
    /// 1–16.
    pub number: u8,
    /// Its name ("" = none given: clients show "Preset N").
    #[serde(default)]
    pub name: String,
}

/// A camera kept on the box (`machine/transept.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCamera {
    /// UUID.
    pub id: String,
    /// Its name (1–64 characters, unique ignoring case).
    pub name: String,
    /// What kind of camera it is.
    #[serde(default)]
    pub model: CameraModel,
    /// Its picture: an IDN or NDI®-compatible network source, `HOST (name)` or `host:port`
    /// (absent: none, a camera only moved from here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
    /// Its picture stays connected while no scene on program or preview uses it, so that it is
    /// there at once. It is then received and decoded all the time.
    #[serde(default)]
    pub keep_connected: bool,
    /// How it is moved.
    #[serde(default)]
    pub control: CameraControl,
    /// Every preset, 1–16 in order, with its name.
    #[serde(default)]
    pub presets: Vec<CameraPreset>,
}

/// `POST /api/v1/transept/cameras` and `PUT /api/v1/transept/cameras/{id}`: the camera whole
/// (`presets` absent: names kept; a preset not listed keeps its name).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptCamera {
    /// 1–64 characters, unique ignoring case.
    pub name: String,
    /// What kind of camera it is (absent: generic).
    #[serde(default)]
    pub model: CameraModel,
    /// The network source (absent or empty: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
    /// Its picture stays connected while no scene on program or preview uses it, so that it is
    /// there at once. It is then received and decoded all the time. (Absent: off.)
    #[serde(default)]
    pub keep_connected: bool,
    /// How it is moved (absent: not moved from here).
    #[serde(default)]
    pub control: CameraControl,
    /// Preset names to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub presets: Option<Vec<CameraPreset>>,
}

/// What Vesper knows of a camera's link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CameraState {
    /// Transept is off (or its engine isn't running): nothing is sent.
    #[default]
    Off,
    /// Ready; nothing sent yet.
    Idle,
    /// The last command went out, and a VISCA camera answers (its replies, over UDP too).
    Online,
    /// The last command could not be sent, or a VISCA camera didn't answer one within its
    /// `replyTimeoutMs` (`lastError` says why); `online` again with its next reply.
    Unreachable,
    /// The camera can't be moved as set (`lastError` says why: network control without a
    /// source, an address the engine refused).
    Error,
    /// No control set: it isn't moved from here.
    NoControl,
}

/// What a VISCA camera's last reply said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CameraReplyState {
    /// The command was taken (ACK).
    Ack,
    /// The command is done (completion): a recalled preset reached, a move made.
    Done,
    /// The command was refused (`replyError` has VISCA's error code).
    Error,
}

/// A camera's status.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CameraStatus {
    /// Its link.
    pub state: CameraState,
    /// The last problem (sending, or setting it up), kept until a command goes out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_error: Option<String>,
    /// A VISCA camera's last reply since the engine started (absent: none yet, or not a
    /// VISCA camera).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reply: Option<CameraReplyState>,
    /// VISCA's error code of a refused command (`reply` `error`): 2 syntax, 3 command buffer
    /// full, 4 cancelled, 5 no socket, 65 (0x41) not executable now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reply_error: Option<u8>,
    /// The preset it is moving to: set by a recall, cleared when a VISCA camera says it is
    /// done, by the next move, or after [`TRANSEPT_MOVING_SECONDS`] (a backstop; a camera
    /// moved over its network connection doesn't say when it arrives).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub moving_to: Option<u8>,
    /// The preset last recalled or stored (cleared by a manual move).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_preset: Option<u8>,
}

/// How long a recalled preset stays `movingTo`.
pub const TRANSEPT_MOVING_SECONDS: u64 = 5;

/// A camera with its status (`GET /api/v1/transept/cameras`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCameraEntry {
    /// The camera.
    #[serde(flatten)]
    pub camera: TranseptCamera,
    /// Its status.
    pub status: CameraStatus,
}

/// `GET /api/v1/transept`: the setting, the engine, every camera and the switcher. Also the
/// `transeptChanged` event's body.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptStatus {
    /// The Transept setting: its engine runs in this server.
    pub enabled: bool,
    /// The engine runs and can be operated. Not while it starts: its scenes aren't on it yet.
    pub running: bool,
    /// Why the engine doesn't run while enabled (absent: it is starting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The engine runs, but this machine's IDN Node wasn't there when it started: its outputs
    /// on the network take no receiver (they would be unencrypted) until it is; then they open
    /// by themselves. Recordings and streams go on.
    #[serde(default)]
    pub waiting_for_node: bool,
    /// While the engine runs: the name part of its program output (`Transept`, offered as
    /// `HOST (Transept)` once announced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub program_name: Option<String>,
    /// The program is announced on the network (as `HOST (Transept)`): while the engine runs
    /// and has a scene to put on it.
    #[serde(default)]
    pub program_published: bool,
    /// Every camera, in the order they were added.
    pub cameras: Vec<TranseptCameraEntry>,
    /// Every scene, in order: the cameras' automatic scenes and the scenes made here, as
    /// ordered (`PUT /api/v1/transept/scene-order`).
    #[serde(default)]
    pub scenes: Vec<TranseptScene>,
    /// Every input besides the cameras, in the order they were added, with its problem.
    #[serde(default)]
    pub inputs: Vec<TranseptInputEntry>,
    /// The global layers, bottom to top: drawn over every scene, on top of its own layers.
    #[serde(default)]
    pub global_layers: Vec<SceneLayer>,
    /// The engine's multiview as laid out now (the `inputs` video stream's picture): which
    /// tile shows what, where (empty while the engine isn't running).
    #[serde(default)]
    pub multiview: Vec<MultiviewTile>,
    /// The multiview's layout chosen (`PUT /api/v1/transept/multiview`, admins; kept with the
    /// machine's settings).
    #[serde(default)]
    pub multiview_layout: MultiviewLayout,
    /// The switcher: buses, transition, fade to black (absent while the engine isn't running).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub switcher: Option<SwitcherStatus>,
    /// The rundowns, in the order they were made (capability `transeptRundowns`).
    #[serde(default)]
    pub rundowns: Vec<crate::TranseptRundown>,
    /// Where the show is in the active rundown.
    #[serde(default)]
    pub rundown: crate::RundownState,
    /// Captions: the setup, on or off, the lines on now (capability `transeptCaptions`).
    #[serde(default)]
    pub captions: crate::TranseptCaptionsStatus,
    /// The program format set (the engine runs at it from its next start).
    pub format: TranseptFormat,
    /// The program format the engine runs at now (absent while it isn't running).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub running_format: Option<TranseptFormat>,
    /// How the engine composites: `gpu` or `cpu`, as the engine says (with its reason when
    /// it fell back to the CPU); absent while it isn't running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub compositor: Option<String>,
    /// The vertical version (capability `transeptVertical`).
    #[serde(default)]
    pub vertical: crate::VerticalStatus,
    /// The stream mix (`/transept/sound…`): its sources (each with a `problem` while it
    /// carries no sound) and the master.
    #[serde(default)]
    pub stream_mix: crate::transept_sound::TranseptStreamMix,
}

/// A scene: what goes on program and preview. Every camera has one of its own, made, renamed
/// and removed with it (`camera` set), showing the camera full frame: it isn't edited (it can
/// be duplicated into a scene that is). The others are made here, of up to
/// [`TRANSEPT_MAX_LAYERS`] layers (fewer by the global layers, which every scene also
/// carries on top).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptScene {
    /// UUID, kept across restarts.
    pub id: String,
    /// Its name (a camera's scene: the camera's name).
    pub name: String,
    /// The camera this scene was made for: it follows the camera's name and goes with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub camera: Option<String>,
    /// Its layers, bottom to top.
    #[serde(default)]
    pub layers: Vec<SceneLayer>,
    /// Its layers placed by hand in the vertical version (`PUT …/scenes/{id}/vertical`);
    /// absent, and for a layer not listed: a centre crop of the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vertical: Option<Vec<crate::VerticalFrame>>,
    /// Why some of its layers show nothing on this box (a scene from the Codex naming a
    /// camera, input or scene this box doesn't have: "input missing"). Never in a request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// One layer of a scene, or a global layer: what it shows, where, and whether it shows.
/// The server always sends every field; in a request each but `source` may be left out (its
/// default), so TypeScript has them optional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SceneLayer {
    /// Its number in its scene (or among the global layers), kept while it stays there; `0`
    /// in a request: a new layer, numbered by the server.
    #[serde(default)]
    #[ts(optional, as = "Option<u32>")]
    pub id: u32,
    /// Its name for people (`""`: none; at most 64 characters).
    #[serde(default)]
    #[ts(optional, as = "Option<String>")]
    pub name: String,
    /// What it shows.
    pub source: LayerSource,
    /// x, y, width, height as fractions of the frame (absent: the whole frame).
    #[serde(default = "full_frame")]
    #[ts(optional, as = "Option<[f32; 4]>")]
    pub rect: [f32; 4],
    /// The part of its source shown: x0, y0, x1, y1 as fractions of it (absent: all of it).
    #[serde(default = "full_frame_crop")]
    #[ts(optional, as = "Option<[f32; 4]>")]
    pub crop: [f32; 4],
    /// 0–1 (absent: 1).
    #[serde(default = "one")]
    #[ts(optional, as = "Option<f32>")]
    pub opacity: f32,
    /// It shows (absent: yes). Operators show and hide layers with a fade
    /// (`POST …/layers/{layer}/visible`).
    #[serde(default = "yes")]
    #[ts(optional, as = "Option<bool>")]
    pub visible: bool,
    /// Seconds it fades in and out over when shown or hidden, 0–[`TRANSEPT_MAX_FADE_S`]
    /// (absent: [`TRANSEPT_DEFAULT_FADE_S`]).
    #[serde(default = "default_fade")]
    #[ts(optional, as = "Option<f32>")]
    pub fade: f32,
}

fn full_frame() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

fn full_frame_crop() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

fn default_fade() -> f32 {
    TRANSEPT_DEFAULT_FADE_S
}

impl SceneLayer {
    /// A layer of `source` over the whole frame, shown, with the default fade.
    pub fn full(id: u32, source: LayerSource) -> Self {
        SceneLayer {
            id,
            name: String::new(),
            source,
            rect: full_frame(),
            crop: full_frame_crop(),
            opacity: 1.0,
            visible: true,
            fade: TRANSEPT_DEFAULT_FADE_S,
        }
    }
}

/// Layers a scene holds, at most (its own and the global layers together).
pub const TRANSEPT_MAX_LAYERS: usize = 16;

/// Global layers, at most.
pub const TRANSEPT_MAX_GLOBAL_LAYERS: usize = 8;

/// Inputs besides the cameras, at most.
pub const TRANSEPT_MAX_INPUTS: usize = 64;

/// Scenes made here (besides the cameras' own), at most.
pub const TRANSEPT_MAX_SCENES: usize = 64;

/// The longest fade of a layer, seconds.
pub const TRANSEPT_MAX_FADE_S: f32 = 10.0;

/// A layer's fade unless set, seconds.
pub const TRANSEPT_DEFAULT_FADE_S: f32 = 0.5;

/// Scenes inside scenes, at most this deep (a scene showing a scene showing a scene…).
pub const TRANSEPT_MAX_NESTING: usize = 4;

/// What a scene's layer shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LayerSource {
    /// A camera's picture (its network source; black while it has none).
    Camera {
        /// The camera's ID.
        camera: String,
    },
    /// An input's picture (`TranseptInput`: a network source, a still, a colour, a Vesper
    /// screen, a title, a camera preset).
    Input {
        /// The input's ID.
        input: String,
    },
    /// Another scene, drawn here (nested at most [`TRANSEPT_MAX_NESTING`] deep, never
    /// itself). Not in a global layer.
    Scene {
        /// The scene's ID.
        scene: String,
    },
    /// A flat colour, `#rrggbb`.
    Colour {
        /// `#rrggbb`.
        colour: String,
    },
}

/// An input besides the cameras, kept on the box: what layers show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptInput {
    /// UUID.
    pub id: String,
    /// Its name (1–64 characters, unique among the inputs ignoring case).
    pub name: String,
    /// What it is.
    pub source: TranseptInputSource,
}

/// What an input is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TranseptInputSource {
    /// An IDN or NDI®-compatible network source, `HOST (name)` or `host:port`; received
    /// only while it is in use.
    Network {
        /// The source's name or address.
        source: String,
    },
    /// A picture from Vesper's media library (an image asset), shown as it is (its
    /// transparency keys it).
    Still {
        /// The media asset's ID.
        media: String,
    },
    /// A flat colour.
    Colour {
        /// `#rrggbb`.
        colour: String,
    },
    /// One of Vesper's own screens (lyrics, lower thirds, stage): rendered in this server and
    /// handed to the switcher with no network hop, its transparency keyed.
    Screen {
        /// The screen's ID.
        screen: String,
    },
    /// A title: text in a simple style, drawn by the switcher.
    Title {
        /// Its text and style.
        title: TranseptTitle,
    },
    /// A camera's preset: shows the camera, and moves it to the preset when this input's
    /// scene goes to preview (not while the camera is on air through another input) or
    /// straight to program.
    Preset {
        /// The camera's ID.
        camera: String,
        /// 1–16.
        preset: u8,
    },
}

impl TranseptInputSource {
    /// It shows moving pictures of its own: it can be recorded on its own
    /// (`TranseptRecordingSettings::iso_inputs`).
    pub fn is_video(&self) -> bool {
        matches!(
            self,
            TranseptInputSource::Network { .. } | TranseptInputSource::Screen { .. }
        )
    }
}

/// How a title is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TitleStyle {
    /// A band in the lower left: the text large, the subtext under it.
    #[default]
    LowerThird,
    /// Centred in the frame.
    Centre,
    /// A band across the top.
    Top,
}

/// A title's text and style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptTitle {
    /// How it is laid out.
    #[serde(default)]
    pub style: TitleStyle,
    /// The main line (at most 200 characters).
    #[serde(default)]
    pub text: String,
    /// A second, smaller line (at most 200 characters; `""`: none).
    #[serde(default)]
    pub subtext: String,
    /// A font family installed on the server (`""`: the default sans serif).
    #[serde(default)]
    pub font: String,
    /// The text's colour, `#rrggbb` (absent: white).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub colour: Option<String>,
    /// The band's colour, `#rrggbb` or `#rrggbbaa` (absent: the style's, a translucent dark
    /// band; `#00000000`: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub background: Option<String>,
}

/// A scene made in Transept's library, as a Vesper document of a Codex collection (kind
/// `transeptScene`, `portable/transeptScene/<id>.json`): the Codex carries it like any other
/// collection document (Send to, Open from, two-way sync, packages, the trash). Cameras' own
/// scenes are the box's and never documents. A layer naming a camera or an input the box
/// doesn't have shows nothing there and the scene says so (`TranseptScene.problem`, "input
/// missing") until one with that ID or name exists. Edited through `/api/v1/transept/scenes` (which
/// checks it against the box) or `/api/v1/transept-scenes` (a document, as a sync writes it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptSceneDoc {
    /// The schema it is written with.
    #[serde(default = "schema_one")]
    pub schema_version: u32,
    /// UUID (the scene's ID).
    pub id: String,
    /// Its name (1–64 characters).
    pub name: String,
    /// Where it goes among the scenes not yet placed by the box's own order.
    #[serde(default)]
    pub sort_key: String,
    /// Its layers, bottom to top (as [`TranseptScene::layers`]).
    #[serde(default)]
    pub layers: Vec<SceneLayer>,
    /// Its vertical framing (as [`TranseptScene::vertical`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vertical: Option<Vec<crate::VerticalFrame>>,
    /// The names of the cameras and inputs its layers show, by ID (as the box that wrote it
    /// had them): on a box without that ID, a layer shows the camera or input of the same
    /// name there (ignoring case).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[ts(optional, as = "Option<std::collections::BTreeMap<String, String>>")]
    pub names: std::collections::BTreeMap<String, String>,
}

/// A title, as a Vesper document of a Codex collection (kind `transeptTitle`): on every box
/// showing the collection it is an input of kind `title` with this ID (`TranseptInput`).
/// Its live text, as operators change it on air, is the box's own (kept on the box, never a
/// Codex write); changing the title whole starts it again from the document's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptTitleDoc {
    /// The schema it is written with.
    #[serde(default = "schema_one")]
    pub schema_version: u32,
    /// UUID (the input's ID).
    pub id: String,
    /// Its name (1–64 characters).
    pub name: String,
    /// Where it goes among the titles.
    #[serde(default)]
    pub sort_key: String,
    /// Its text and style.
    #[serde(default)]
    pub title: TranseptTitle,
}

fn schema_one() -> u32 {
    1
}

fn doc_uuid(id: &str) -> uuid::Uuid {
    id.parse().unwrap_or_default()
}

impl model::Document for TranseptSceneDoc {
    const KIND: model::DocumentKind = model::DocumentKind::TranseptScene;
    fn id(&self) -> uuid::Uuid {
        doc_uuid(&self.id)
    }
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

impl model::Document for TranseptTitleDoc {
    const KIND: model::DocumentKind = model::DocumentKind::TranseptTitle;
    fn id(&self) -> uuid::Uuid {
        doc_uuid(&self.id)
    }
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

/// `GET`, `POST`, `PUT /api/v1/transept-scenes…`: a scene document with its revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptSceneEntry {
    /// Opaque content revision.
    pub revision: String,
    /// The document.
    #[serde(flatten)]
    pub scene: TranseptSceneDoc,
}

/// `GET`, `POST`, `PUT /api/v1/transept-titles…`: a title document with its revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptTitleEntry {
    /// Opaque content revision.
    pub revision: String,
    /// The document.
    #[serde(flatten)]
    pub title: TranseptTitleDoc,
}

/// An input with its problem (`TranseptStatus.inputs`, `GET /api/v1/transept/inputs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptInputEntry {
    /// The input.
    #[serde(flatten)]
    pub input: TranseptInput,
    /// Why it shows nothing, while the engine runs (a still that can't be read, a screen
    /// that isn't on, the engine's refusal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// `POST /api/v1/transept/inputs` and `PUT /api/v1/transept/inputs/{id}` (admins): an input
/// whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptInput {
    /// 1–64 characters, unique among the inputs ignoring case.
    pub name: String,
    /// What it is.
    pub source: TranseptInputSource,
}

/// `PUT /api/v1/transept/inputs/{id}/text` (operators): a title's text, live.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTitleText {
    /// The main line.
    pub text: String,
    /// The second line (absent: kept).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subtext: Option<String>,
}

/// `POST /api/v1/transept/scenes` and `PUT /api/v1/transept/scenes/{id}` (admins): a scene
/// made here, whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptScene {
    /// 1–64 characters, unique among the scenes ignoring case.
    pub name: String,
    /// Its layers, bottom to top (a layer's `id` kept when it has one of the scene's).
    #[serde(default)]
    pub layers: Vec<SceneLayer>,
}

/// `PUT /api/v1/transept/scene-order` (admins): every scene's ID in the new order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SceneOrder {
    /// Every scene's ID, each once.
    pub scenes: Vec<String>,
}

/// `POST …/scenes/{id}/layers/{layer}/visible` and `POST …/global-layers/{id}/visible`
/// (operators): a layer shown or hidden, fading over its `fade`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LayerVisible {
    /// Shown.
    pub on: bool,
}

/// What a multiview tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MultiviewTileKind {
    /// The program.
    Program,
    /// The preview.
    Preview,
    /// A camera (`id`: the camera's ID).
    Camera,
    /// An input (`id`: the input's ID).
    Input,
    /// A scene (`id`: the scene's ID).
    Scene,
    /// Something of the engine's own that Vesper doesn't name.
    Other,
}

/// One tile of the multiview.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MultiviewTile {
    /// What it shows.
    pub kind: MultiviewTileKind,
    /// The camera's, input's or scene's ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    /// x, y, width, height as fractions of the multiview.
    pub rect: [f32; 4],
    /// It has its label strip (at its bottom).
    pub label: bool,
}

/// Which multiview layout the engine draws (`PUT /api/v1/transept/multiview`): it is the
/// `inputs` video stream's picture, cut into the app's live thumbnails. Preview and program are
/// always across the top; what is below changes. A scene left out of it gets its thumbnail from
/// `GET /api/v1/transept/scenes/{id}/thumbnail` instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MultiviewLayout {
    /// The engine's own layout: every camera, input and scene below (the default).
    #[default]
    All,
    /// Only the scenes below, in their order (larger tiles: what operators switch).
    Scenes,
    /// Only the cameras below, in the order they were added.
    Cameras,
    /// Only preview and program, side by side (the least work for the engine).
    Buses,
}

/// `PUT /api/v1/transept/multiview` (admins): the multiview's layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMultiviewLayout {
    /// The layout.
    pub layout: MultiviewLayout,
}

/// The switcher's buses and transition, as the engine reports them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SwitcherStatus {
    /// The scene on program (absent: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub program: Option<String>,
    /// The scene on preview (absent: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview: Option<String>,
    /// The next transition (a take runs it).
    pub transition: TranseptTransition,
    /// A transition is under way (a take running, or the T-bar off its ends).
    pub in_transition: bool,
    /// Where the transition is, 0–1 (the T-bar).
    pub position: f32,
    /// Fade to black is on (or fading).
    pub ftb: bool,
    /// How far the program is faded to black, 0–1.
    pub ftb_level: f32,
    /// Tally, as the engine says it: what shows on program and on preview.
    #[serde(default)]
    pub tally: TranseptTally,
}

/// Tally from the engine's state: the cameras, inputs and scenes (by Vesper's IDs, each
/// list sorted) shown on program (on air) or on preview, themselves or as a shown layer of a
/// scene there (nested scenes and the global layers included). The vertical version's
/// `SwitcherStatus` has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptTally {
    /// On program (on air; while a transition runs, what it brings in too).
    #[serde(default)]
    pub program: Vec<String>,
    /// On preview.
    #[serde(default)]
    pub preview: Vec<String>,
}

/// The kinds of transition. In TypeScript `TranseptTransitionKind`, apart from the show
/// model's `TransitionKind` (both were written to `TransitionKind.ts`, one over the
/// other).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "TranseptTransitionKind")]
pub enum TransitionKind {
    /// At once.
    Cut,
    /// A dissolve.
    #[default]
    Mix,
    /// Dip through black: the program fades out, then the preview in.
    Fade,
    /// The new scene comes in from the left edge.
    WipeLeft,
    /// From the right edge.
    WipeRight,
    /// From the bottom edge, upwards.
    WipeUp,
    /// From the top edge, downwards.
    WipeDown,
    /// A circle growing from the centre.
    WipeCircle,
    /// A luma wipe: the new scene shows where the `pattern` input's picture (a greyscale
    /// still) is darker than the transition's position (lighter with `invert`).
    Luma,
}

/// The shortest and longest transition, ms.
pub const TRANSEPT_TRANSITION_RANGE_MS: (u32, u32) = (100, 10_000);

/// The longest soft edge of a wipe (a fraction of the frame).
pub const TRANSEPT_WIPE_SOFT_MAX: f32 = 0.2;

/// The next transition. `PUT /api/v1/transept/transition` (operators) takes it whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptTransition {
    /// Its kind.
    pub kind: TransitionKind,
    /// How long it takes, ms ([`TRANSEPT_TRANSITION_RANGE_MS`]; a cut ignores it).
    pub duration_ms: u32,
    /// A wipe's soft edge, 0–[`TRANSEPT_WIPE_SOFT_MAX`] of the frame; a luma wipe's, 0–1
    /// (absent: 0, hard).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub soft: Option<f32>,
    /// A luma wipe's pattern: an input's ID (a greyscale still, usually).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pattern: Option<String>,
    /// A luma wipe goes the other way: where the pattern is lighter first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub invert: bool,
}

impl Default for TranseptTransition {
    fn default() -> Self {
        TranseptTransition {
            kind: TransitionKind::Mix,
            duration_ms: 1000,
            soft: None,
            pattern: None,
            invert: false,
        }
    }
}

/// The program's size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub enum TranseptResolution {
    /// 1280 × 720.
    #[serde(rename = "1280x720")]
    Hd720,
    /// 1920 × 1080.
    #[default]
    #[serde(rename = "1920x1080")]
    Hd1080,
    /// 2560 × 1440.
    #[serde(rename = "2560x1440")]
    Qhd1440,
    /// 3840 × 2160.
    #[serde(rename = "3840x2160")]
    Uhd2160,
    /// 1080 × 1920, a vertical program (phone-first streams).
    #[serde(rename = "1080x1920")]
    Vertical1080,
    /// 1080 × 1080, a square program (feed posts).
    #[serde(rename = "1080x1080")]
    Square1080,
}

impl TranseptResolution {
    /// Width and height in pixels.
    pub fn size(self) -> (usize, usize) {
        match self {
            TranseptResolution::Hd720 => (1280, 720),
            TranseptResolution::Hd1080 => (1920, 1080),
            TranseptResolution::Qhd1440 => (2560, 1440),
            TranseptResolution::Uhd2160 => (3840, 2160),
            TranseptResolution::Vertical1080 => (1080, 1920),
            TranseptResolution::Square1080 => (1080, 1080),
        }
    }

    /// Wider than tall: only a landscape program has a vertical version.
    pub fn landscape(self) -> bool {
        let (w, h) = self.size();
        w > h
    }
}

/// The program's frame rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub enum TranseptFrameRate {
    /// 25 fps.
    #[serde(rename = "25")]
    Fps25,
    /// 29.97 fps (30000/1001).
    #[serde(rename = "29.97")]
    Fps2997,
    /// 30 fps.
    #[default]
    #[serde(rename = "30")]
    Fps30,
    /// 50 fps.
    #[serde(rename = "50")]
    Fps50,
    /// 59.94 fps (60000/1001).
    #[serde(rename = "59.94")]
    Fps5994,
    /// 60 fps.
    #[serde(rename = "60")]
    Fps60,
}

impl TranseptFrameRate {
    /// Frames a second as a fraction: numerator, denominator.
    pub fn fraction(self) -> (u32, u32) {
        match self {
            TranseptFrameRate::Fps25 => (25, 1),
            TranseptFrameRate::Fps2997 => (30000, 1001),
            TranseptFrameRate::Fps30 => (30, 1),
            TranseptFrameRate::Fps50 => (50, 1),
            TranseptFrameRate::Fps5994 => (60000, 1001),
            TranseptFrameRate::Fps60 => (60, 1),
        }
    }
}

/// The program format. `PUT /api/v1/transept/format` (admins) takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptFormat {
    /// Its size.
    pub resolution: TranseptResolution,
    /// Its frame rate.
    pub fps: TranseptFrameRate,
}

/// `PUT /api/v1/transept/format` (admins): the program format; absent (`{}` or
/// `{"format": null}`): the default (1920 × 1080 at 30 where the engine composites on the GPU,
/// else 1280 × 720 at 30).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptFormat {
    /// The format (absent: the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub format: Option<TranseptFormat>,
}

/// `POST /api/v1/transept/preview` and `…/program` (operators): a scene for that bus.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutBus {
    /// The scene's ID.
    pub scene: String,
}

/// `POST /api/v1/transept/tbar` (operators): the T-bar moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TbarMove {
    /// Where it is, 0–1 (1 completes the transition).
    pub position: f32,
    /// The operator let go of it: from halfway on the transition runs to its end (a take
    /// from there), short of halfway it goes back to 0 (program unchanged).
    #[serde(default)]
    pub release: bool,
}

/// `POST /api/v1/transept/ftb` (operators; the body is optional): fade to black.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FadeToBlack {
    /// On or off (absent: the other way from now).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub on: Option<bool>,
}

/// `PUT /api/v1/transept`: the setting (admins).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTransept {
    /// Run the engine in this server.
    pub enabled: bool,
    /// Turn it off although it is in use (else `409 liveShow`, as
    /// [`crate::SetService::confirm`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub confirm: bool,
}

/// How to focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CameraFocus {
    /// Focus by itself.
    Auto,
    /// Focus nearer by hand at `speed` (the camera put in manual focus first).
    Near,
    /// Focus farther by hand at `speed` (the camera put in manual focus first).
    Far,
    /// Stops a manual focus (the camera stays in manual focus).
    Stop,
}

/// `POST /api/v1/transept/cameras/{id}/move` (operators).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "move",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CameraMove {
    /// Pan and tilt: directions −1–1 (right and up positive; 0 stops that axis) times
    /// `speed` (0–1, default 1).
    Drive {
        /// −1 (left) … 1 (right).
        pan: f32,
        /// −1 (down) … 1 (up).
        tilt: f32,
        /// 0–1 (absent: 1).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        speed: Option<f32>,
    },
    /// Zoom at a speed: −1 wide … +1 tele; 0 stops.
    Zoom {
        /// −1–1.
        speed: f32,
    },
    /// Focus.
    Focus {
        /// Auto, near, far or stop.
        focus: CameraFocus,
        /// Near and far: 0–1 (absent: 1; 0 stops).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        speed: Option<f32>,
    },
    /// Stops pan, tilt and zoom.
    Stop,
    /// The camera's home position.
    Home,
}

/// `POST /api/v1/transept/cameras/{id}/presets/{n}/recall` (operators; the body is optional).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecallPreset {
    /// 0–1 (absent: 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub speed: Option<f32>,
}

/// `PUT /api/v1/transept/cameras/{id}/presets/{n}` (operators): a preset's name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RenamePreset {
    /// 0–32 characters ("" clears it).
    pub name: String,
}
