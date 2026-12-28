//! What Vesper Site Manager reads about the server and its machine (README, "The server's
//! machine (for Vesper Site Manager)"): its outputs' live status (`GET /api/v1/outputs/status`),
//! the machine's GPU, network and storage (`GET /api/v1/server/machine`, admins) and logs
//! (`GET /api/v1/server/log`, the Launcher's through `GET /api/v1/server-machine/log`).

use crate::state::OutputState;
use model::{OutputId, ScreenId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One output of the server, `GET /api/v1/outputs/status`: every output binding (switched on
/// or not) and every command-line output, with its screen and, while it runs, its live status
/// (the same as the show state's `screens[].outputs[]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputReport {
    /// The output binding (`GET /api/v1/outputs`); `null` for a command-line output.
    pub binding: Option<OutputId>,
    /// Its name.
    pub name: String,
    /// The screen it shows.
    pub screen: ScreenId,
    /// That screen's name (empty when the screen is gone).
    pub screen_name: String,
    /// That screen is switched on (a switched-off screen sends black).
    pub screen_enabled: bool,
    /// How it sends: `idn` (IDN Open Protocol, compatible with NDI®), `omt`, `display`
    /// (full screen), `window` (a display output in a window), `sdi`, `png`, `preview`,
    /// `placeholder` (a slot without hardware), `unknown`.
    pub transport: String,
    /// The binding is switched on (command-line outputs always are).
    pub enabled: bool,
    /// Its live status while it runs: sending (`ok`), `unavailable` or `error` with the reason
    /// (`detail`), the delivered mode and its frame counters. `null`: not running (switched
    /// off, or its screen isn't running).
    pub live: Option<OutputState>,
}

/// `GET /api/v1/server/machine` (admins): the server machine's GPU, network and storage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MachineDetails {
    /// The GPU the server renders on, and video decoding.
    pub gpu: GpuDetails,
    /// Interfaces, addresses and ports.
    pub network: NetworkDetails,
    /// The volumes holding the server's folders (one entry per volume).
    pub volumes: Vec<VolumeInfo>,
}

/// The GPU the renderer uses (the one device the server has; nothing else is opened to read
/// these).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GpuDetails {
    /// The adapter's name (`null` until the renderer runs).
    pub name: Option<String>,
    /// Its graphics backend (`Vulkan`, `Dx12`, `Gl`, …).
    pub backend: Option<String>,
    /// `IntegratedGpu`, `DiscreteGpu`, `VirtualGpu`, `Cpu`, `Other`.
    pub device_type: Option<String>,
    /// The driver's name and version, as the driver says.
    pub driver: Option<String>,
    /// A software rasterizer (fine for tests, too slow for playout).
    pub software: bool,
    /// Video memory in all, bytes, where the system says (Linux: AMD GPUs).
    pub vram_total: Option<u64>,
    /// Video memory in use, bytes, where the system says.
    pub vram_used: Option<u64>,
    /// The GPU video decoder in use (`VA-API` on Linux); `null`: videos decode in software.
    pub video_decoder: Option<String>,
    /// Software decoding was asked for (`--software-decode`, `VESPER_VIDEO_DECODE=software`).
    pub software_decode: bool,
}

/// The machine's network as the server sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDetails {
    /// Its interfaces with addresses, by name (loopback last).
    pub interfaces: Vec<NetInterface>,
    /// The server announces itself over mDNS (on every interface marked `mdns`).
    pub mdns: bool,
    /// The ports the server and its parts listen on.
    pub ports: Vec<ListenPort>,
}

/// One network interface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NetInterface {
    /// Its name (`eth0`, `Ethernet 2`).
    pub name: String,
    /// It is up.
    pub up: bool,
    /// The loopback interface (this machine only).
    pub loopback: bool,
    /// Its IPv4 addresses.
    pub ipv4: Vec<String>,
    /// Its IPv6 addresses.
    pub ipv6: Vec<String>,
    /// The server's mDNS announcement goes out on it (up, not loopback, not point-to-point).
    pub mdns: bool,
}

/// A port the server (or a part of it) listens on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListenPort {
    /// The port.
    pub port: u16,
    /// What answers there: `api` (this API and Oriel), `siteDiscovery` (IDN's discovery
    /// service of the site), `siteManager` (the Site Manager's API), `remoteCompat` (the
    /// Remote API compatibility listener), `launcher` (the Launcher's local API, this machine
    /// only).
    pub what: String,
    /// The address it is bound to (`0.0.0.0`: every interface).
    pub address: String,
}

/// One volume (filesystem) holding the server's folders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VolumeInfo {
    /// Where it is mounted (`/`, `/srv`, `C:\`), when the system says.
    pub mount: Option<String>,
    /// The filesystem's type (`ext4`, `btrfs`; Linux).
    pub filesystem: Option<String>,
    /// Bytes on it.
    pub total: u64,
    /// Bytes the server can still write.
    pub available: u64,
    /// The server's folders on it: `{what, path}` with `what` one of `data` (the data folder),
    /// `codex` (the Codex's folder), `mediaLibrary` (its media library), `media` (the data
    /// folder's own media).
    pub folders: Vec<VolumeFolder>,
}

/// One of the server's folders on a volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VolumeFolder {
    /// Which folder.
    pub what: String,
    /// Its path.
    pub path: String,
}

/// The end of a log: `GET /api/v1/server/log` (the server's own, kept in memory since it
/// started) and `GET /api/v1/server-machine/log` (the server machine's Launcher's).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LogTail {
    /// The last lines (at most the bytes asked for, cut at a line's start).
    pub text: String,
    /// Older lines aren't in `text` (cut off, or no longer kept).
    pub truncated: bool,
    /// Bytes of log there are in all (kept in memory, or the log file's size).
    pub size: u64,
    /// Where it comes from: `memory` (the server's, since it started), `file` (a log file),
    /// `journal` (systemd's journal), `none` (no log to read: `note` says why).
    pub source: String,
    /// The log file, for `file`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    /// Words for people when there is nothing to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub note: Option<String>,
}
