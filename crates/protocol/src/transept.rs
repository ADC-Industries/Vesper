//! Vesper Transept, the livestream switcher: its engine runs inside the Vesper server when the
//! Transept setting is on (`/api/v1/transept`). This first part covers **PTZ cameras** only:
//! the cameras kept on the box, moving them, and their presets (see the README, "Transept").
//! Program and preview, scenes, transitions, streams and recording come later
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

/// `GET /api/v1/transept`: the setting, the engine and every camera. Also the
/// `transeptChanged` event's body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptStatus {
    /// The Transept setting: its engine runs in this server.
    pub enabled: bool,
    /// The engine runs.
    pub running: bool,
    /// Why the engine doesn't run while enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// While the engine runs: the name part of its program output (`Transept`, offered as
    /// `HOST (Transept)` once announced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub program_name: Option<String>,
    /// The program is announced on the network. Not yet: the engine runs its program
    /// unannounced until program and preview come (`docs/TRANSEPT-PLAN.md`).
    #[serde(default)]
    pub program_published: bool,
    /// Every camera, in the order they were added.
    pub cameras: Vec<TranseptCameraEntry>,
}

/// `PUT /api/v1/transept`: the setting (admins).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTransept {
    /// Run the engine in this server.
    pub enabled: bool,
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
