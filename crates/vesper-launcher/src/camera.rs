//! **Vesper Camera**: a webcam on this PC that shows one of the site's pictures, for Zoom, Teams
//! and web browsers (picture only, no sound).
//!
//! The parts:
//!
//! - **The switch and what it shows** are kept here (the state folder's `camera.json`), with the
//!   list to choose from: the pictures the site's server sends on the network now
//!   (`GET /api/v1/updates/launchers/{machine}/pictures`, with this machine's Launcher key).
//! - **The camera itself is IDN's program** `idn-display SOURCE --virtual-camera`. It has to run
//!   in the signed-in person's session, so the tray app starts it, never this service: the tray
//!   reads [`CameraView::run`] and says how it goes ([`Launcher::camera_reported`]). The program
//!   receives the site's encrypted pictures through this PC's IDN Node ([`CameraRun::node`]: the
//!   one the Launcher hosts for the PC's link; without it the program finds the machine's own).
//! - **Windows 11** (build [`WINDOWS_11`] and newer): the Launcher's installer registers the
//!   camera's media source, `idn_camera.dll`.
//! - **Linux**: the kernel module `v4l2loopback` makes the camera's device, always
//!   `/dev/video`[`VIDEO_NR`]. This service (root) installs and loads it when the switch is first
//!   turned on ([`set_up`]); from then on the system loads it at every start.
//!
//! The camera's own name and class id: `packaging/vesper-camera.env`.

use crate::config::{CameraConfig, DpkgConfig};
use crate::launcher::{Launcher, LauncherError, lock};
use protocol::CameraPicture;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The first build of Windows 11.
pub const WINDOWS_11: u32 = 22000;

/// The camera's device on Linux is `/dev/video` and this number, so that it is the same one
/// after every start (high enough to be nobody else's).
pub const VIDEO_NR: u32 = 61;

/// The list is asked for again when it is older than this.
const LIST_AGE: Duration = Duration::from_secs(5);

/// The first answer waits this long for the list.
const LIST_WAIT: Duration = Duration::from_millis(2500);

/// The tray says how the program goes at least this often; heard nothing longer, it isn't there.
const TRAY_SILENT: Duration = Duration::from_secs(15);

/// How long the tray has to turn up after the switch or this service's start.
const TRAY_WAIT: Duration = Duration::from_secs(30);

/// `packaging/vesper-camera.env`.
const VALUES: &str = include_str!("../../../packaging/vesper-camera.env");

/// The value of `key` in [`VALUES`].
fn value(key: &str) -> &'static str {
    VALUES
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        .map(|v| v.trim().trim_matches('"'))
        .unwrap_or_default()
}

/// The name video-call programs list the camera by.
pub fn name() -> &'static str {
    value("VESPER_CAMERA_NAME")
}

/// `camera.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kept {
    /// The switch.
    pub on: bool,
    /// What it shows.
    pub picture: Option<CameraPicture>,
}

/// What `PUT /launcher/v1/camera` takes.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraChange {
    /// The switch. (On again while it is on: a setup that failed is tried again.)
    #[serde(default)]
    pub on: Option<bool>,
    /// What to show: an id of the list.
    #[serde(default)]
    pub picture: Option<String>,
}

/// How the camera stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CameraState {
    /// Switched off, or this PC can't have one.
    #[default]
    Off,
    /// Its driver is being installed (Linux).
    SettingUp,
    /// The program starts, or waits for the PC's connection to its site.
    Starting,
    /// Video-call programs can choose it.
    Ready,
    /// It doesn't show the picture: `problem` says why.
    Problem,
}

/// The program as the tray app runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraRun {
    /// The IDN source to show, `HOST (name)`.
    pub source: String,
    /// The endpoint of the IDN Node to use, when it isn't the machine's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The camera's device (Linux).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<PathBuf>,
}

/// `GET /launcher/v1/camera`.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraView {
    /// The name video-call programs list it by.
    pub name: &'static str,
    /// Why this PC can't have one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
    /// The switch.
    pub on: bool,
    /// What it shows.
    pub picture: Option<CameraPicture>,
    /// What can be chosen: what the site's server sends now.
    pub pictures: Vec<CameraPicture>,
    /// Why there is nothing to choose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty: Option<String>,
    /// How it stands.
    pub state: CameraState,
    /// Why it doesn't show the picture, and what to do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What the program or the system said, for support.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Trying again can help (`PUT {"on": true}`).
    pub retry: bool,
    /// What the tray app is to run (`None`: nothing).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<CameraRun>,
    /// With no `run`: what runs now goes on for the moment (this PC's connection to its site is
    /// starting).
    pub keep: bool,
}

/// How the tray app's program goes (`POST /launcher/v1/camera/run`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrayState {
    /// Nothing runs, and nothing is to.
    Off,
    /// Just started.
    Starting,
    /// It runs.
    Running,
    /// It ended by itself; it is started again after a wait.
    Stopped,
    /// It isn't on this PC, or didn't start.
    Missing,
}

/// The body of `POST /launcher/v1/camera/run`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrayReport {
    /// How it goes.
    pub state: TrayState,
    /// The last lines the program wrote (or why it didn't start).
    #[serde(default)]
    pub lines: Vec<String>,
}

/// Why Linux's camera driver isn't there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    /// In plain words, with what to do.
    pub problem: String,
    /// What the system said.
    pub detail: Option<String>,
}

/// The driver's setup (Linux).
#[derive(Clone, Debug, Default)]
enum Setup {
    #[default]
    NotAsked,
    Working,
    Done,
    Failed(Trouble),
}

/// The list as last asked for.
#[derive(Default)]
struct List {
    asked: Option<Instant>,
    asking: bool,
    pictures: Vec<CameraPicture>,
    /// Why it couldn't be had.
    problem: Option<String>,
    /// The server that sent it.
    server: Option<String>,
}

/// What the Launcher keeps of the camera.
pub struct Camera {
    kept: Mutex<Kept>,
    setup: Mutex<Setup>,
    list: Mutex<List>,
    tray: Mutex<Option<(Instant, TrayReport)>>,
    /// Since when the tray is waited for.
    since: Mutex<Instant>,
}

fn path(state: &Path) -> PathBuf {
    state.join("camera.json")
}

impl Camera {
    /// As kept in the state folder.
    pub(crate) fn open(state: &Path) -> anyhow::Result<Self> {
        Ok(Camera {
            kept: Mutex::new(crate::setup::read(&path(state))?.unwrap_or_default()),
            setup: Mutex::default(),
            list: Mutex::default(),
            tray: Mutex::default(),
            since: Mutex::new(Instant::now()),
        })
    }
}

/// Everything the view is made of ([`view`]).
struct Facts<'a> {
    windows: bool,
    /// Windows' build number (`None`: not known, or not Windows).
    build: Option<u32>,
    joined: bool,
    /// The link to the site: up, or started ([`protocol::LauncherLink::proxy`]).
    link: &'a protocol::LauncherLink,
    kept: Kept,
    setup: Setup,
    pictures: Vec<CameraPicture>,
    list_problem: Option<String>,
    tray: Option<TrayReport>,
    /// The tray had time to turn up.
    tray_due: bool,
}

/// What to turn on when the site sends nothing.
const NOTHING_SENT: &str = "Your site sends no picture over the network yet. In Oriel, open Configure Screens, choose a screen and use Add output with IDN Open Protocol. Transept's picture shows up here too while Transept is on.";

/// The camera as it stands.
fn view(f: Facts) -> CameraView {
    let sent = |p: &CameraPicture| f.pictures.iter().any(|x| x.id == p.id);
    let mut v = CameraView {
        name: name(),
        on: f.kept.on,
        picture: f.kept.picture.clone(),
        pictures: f.pictures.clone(),
        ..Default::default()
    };
    if f.windows && f.build.is_some_and(|b| b < WINDOWS_11) {
        v.unsupported =
            Some("Vesper Camera needs Windows 11. This PC has an older Windows.".into());
        v.on = false;
        return v;
    }
    if f.pictures.is_empty() {
        v.empty = Some(if !f.joined {
            "This PC isn't in a site yet. Join your church's site to show its pictures.".into()
        } else {
            f.list_problem.unwrap_or_else(|| NOTHING_SENT.into())
        });
    }
    if !f.kept.on {
        return v;
    }
    let trouble = |mut v: CameraView, problem: String, detail: Option<String>| {
        v.state = CameraState::Problem;
        v.problem = Some(problem);
        v.detail = detail.filter(|d| !d.trim().is_empty());
        v
    };
    match f.setup {
        Setup::Working => {
            v.state = CameraState::SettingUp;
            return v;
        }
        Setup::Failed(t) => {
            v.retry = true;
            return trouble(v, t.problem, t.detail);
        }
        Setup::Done | Setup::NotAsked => {}
    }
    let Some(picture) = f.kept.picture else {
        return match &v.empty {
            Some(why) => {
                let why = why.clone();
                trouble(v, why, None)
            }
            None => trouble(v, "Choose what to show.".into(), None),
        };
    };
    if !f.joined {
        let why = v.empty.clone().unwrap_or_default();
        return trouble(v, why, None);
    }
    if f.link.pair_again {
        let why = "This PC has to be paired with its site again.".into();
        return trouble(v, why, None);
    }
    if f.link.site.is_some() && f.link.proxy.is_none() {
        // (Its IDN Node isn't there yet: the program would get no encrypted picture.)
        v.state = CameraState::Starting;
        v.keep = true;
        return v;
    }
    v.run = Some(CameraRun {
        source: picture.source.clone(),
        node: f.link.node_endpoint.clone(),
        device: (!f.windows).then(|| PathBuf::from(format!("/dev/video{VIDEO_NR}"))),
    });
    let Some(t) = f.tray else {
        if f.tray_due {
            return trouble(v, "Vesper Camera runs with the Launcher's icon by the clock, and that isn't running. Open Vesper Launcher on this PC.".into(), None);
        }
        v.state = CameraState::Starting;
        return v;
    };
    let said = Some(t.lines.join("\n"));
    match t.state {
        TrayState::Off | TrayState::Starting => v.state = CameraState::Starting,
        TrayState::Stopped => {
            return trouble(
                v,
                "The camera stopped. It is started again by itself.".into(),
                said,
            );
        }
        TrayState::Missing => {
            return trouble(
                v,
                "The camera's program didn't start. Install the Vesper Launcher again.".into(),
                said,
            );
        }
        TrayState::Running if !sent(&picture) => {
            let why = match &v.empty {
                Some(why) if f.pictures.is_empty() => why.clone(),
                _ => format!(
                    "{} isn't being sent right now, so the camera is black.",
                    picture.name
                ),
            };
            return trouble(v, why, None);
        }
        TrayState::Running => v.state = CameraState::Ready,
    }
    v
}

impl Launcher {
    /// The camera as it stands; asks the site's server for the list when it is old.
    pub async fn camera_view(self: &Arc<Self>) -> CameraView {
        self.camera_list(LIST_WAIT).await;
        self.camera_now()
    }

    fn camera_now(&self) -> CameraView {
        let c = &self.camera;
        let tray = lock(&c.tray)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < TRAY_SILENT)
            .map(|(_, r)| r.clone());
        let (pictures, list_problem) = {
            let l = lock(&c.list);
            (l.pictures.clone(), l.problem.clone())
        };
        view(Facts {
            windows: cfg!(windows),
            build: windows_build(),
            joined: self.channel().is_some(),
            link: &self.link_view(),
            kept: lock(&c.kept).clone(),
            setup: lock(&c.setup).clone(),
            pictures,
            list_problem,
            tray,
            tray_due: lock(&c.since).elapsed() > TRAY_WAIT,
        })
    }

    /// Asks the site's server for the pictures again when they are old, waiting at most `wait`
    /// for the first ones (later ones come in the background).
    async fn camera_list(self: &Arc<Self>, wait: Duration) {
        let channel = self.channel();
        let server = channel.as_ref().map(|c| c.url.clone());
        let first = {
            let mut l = lock(&self.camera.list);
            if l.server != server {
                // Another site, or none.
                *l = List {
                    server,
                    ..List::default()
                };
            }
            if channel.is_none() || l.asking || l.asked.is_some_and(|t| t.elapsed() < LIST_AGE) {
                return;
            }
            l.asking = true;
            l.asked.is_none()
        };
        let Some(channel) = channel else { return };
        let me = self.clone();
        let ask = tokio::task::spawn_blocking(move || {
            let r = channel.client().camera_pictures(me.machine_id());
            me.camera_listed(&channel.url, r);
        });
        if first {
            let _ = tokio::time::timeout(wait, ask).await;
        }
    }

    /// The server's answer: the list, and the chosen picture's name and source as they are now.
    fn camera_listed(
        &self,
        server: &str,
        r: Result<protocol::CameraPictures, vesper_client::ClientError>,
    ) {
        let mut l = lock(&self.camera.list);
        if l.server.as_deref() != Some(server) {
            return;
        }
        (l.asking, l.asked) = (false, Some(Instant::now()));
        match r {
            Ok(p) => (l.pictures, l.problem) = (p.pictures, None),
            Err(e) => {
                // (An unanswered question leaves the list as it was.)
                l.problem = Some(match e.status() {
                    Some(401 | 404) => "Your site's server can't list its pictures for this PC. Update the Vesper server, then look again.".into(),
                    _ => "Your site's server doesn't answer right now.".to_string(),
                });
                tracing::debug!("the camera's pictures: {e}");
                return;
            }
        }
        let mut kept = lock(&self.camera.kept);
        let now = (kept.picture.as_ref())
            .and_then(|p| l.pictures.iter().find(|x| x.id == p.id && *x != p))
            .cloned();
        if now.is_some() {
            let next = Kept {
                picture: now,
                ..kept.clone()
            };
            if let Err(e) = self.keep_camera(&mut kept, next) {
                tracing::warn!("the camera's picture was renamed, which can't be kept: {e}");
            }
        }
    }

    fn keep_camera(&self, kept: &mut Kept, next: Kept) -> Result<(), LauncherError> {
        crate::setup::write(&path(&self.config().state_dir), &next, false)
            .map_err(|e| LauncherError::Io(e.to_string()))?;
        *kept = next;
        Ok(())
    }

    /// Turns the camera on or off, or shows another picture. Turned on with nothing chosen yet,
    /// it shows the first of the list.
    pub async fn set_camera(
        self: &Arc<Self>,
        c: CameraChange,
    ) -> Result<CameraView, LauncherError> {
        self.camera_list(LIST_WAIT).await;
        let now = self.camera_now();
        if let (Some(why), Some(true)) = (now.unsupported, c.on) {
            return Err(LauncherError::Invalid(why));
        }
        {
            let mut kept = lock(&self.camera.kept);
            let mut next = kept.clone();
            if let Some(id) = &c.picture {
                let p = now.pictures.iter().find(|p| p.id == *id).cloned();
                let gone = "that picture isn't being sent any more: choose another";
                next.picture = Some(p.ok_or_else(|| LauncherError::Invalid(gone.into()))?);
            }
            next.on = c.on.unwrap_or(next.on);
            if next.on && next.picture.is_none() {
                next.picture = now.pictures.first().cloned();
            }
            if next.on != kept.on {
                tracing::info!("Vesper Camera: {}", if next.on { "on" } else { "off" });
                *lock(&self.camera.since) = Instant::now();
            }
            if next != *kept {
                self.keep_camera(&mut kept, next)?;
            }
        }
        if c.on == Some(true) {
            self.set_camera_up();
        }
        Ok(self.camera_now())
    }

    /// How the tray app's program goes.
    pub fn camera_reported(&self, mut r: TrayReport) {
        r.lines.truncate(20);
        for l in &mut r.lines {
            *l = l.chars().take(300).collect();
        }
        *lock(&self.camera.tray) = Some((Instant::now(), r));
    }

    /// Makes sure the camera's driver is there while it is on (Linux; nothing to do on
    /// Windows), in the background: at the service's start and when it is switched on.
    pub fn set_camera_up(self: &Arc<Self>) {
        if cfg!(windows) || !lock(&self.camera.kept).on {
            return;
        }
        {
            let mut s = lock(&self.camera.setup);
            if matches!(*s, Setup::Working) {
                return;
            }
            *s = Setup::Working;
        }
        let me = self.clone();
        tokio::task::spawn_blocking(move || {
            let done = set_up(&me.config().system.camera, &me.config().dpkg);
            *lock(&me.camera.since) = Instant::now();
            *lock(&me.camera.setup) = match done {
                Ok(()) => Setup::Done,
                Err(t) => {
                    tracing::warn!("Vesper Camera: {} ({:?})", t.problem, t.detail);
                    Setup::Failed(t)
                }
            };
        });
    }
}

/// The build number of the Windows this runs on (asked once).
fn windows_build() -> Option<u32> {
    static BUILD: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        if !cfg!(windows) {
            return None;
        }
        let out = std::process::Command::new("reg.exe")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            ])
            .args(["/v", "CurrentBuildNumber"])
            .output()
            .ok()?;
        build_in(&String::from_utf8_lossy(&out.stdout))
    })
}

/// The build number in `reg query`'s answer.
fn build_in(text: &str) -> Option<u32> {
    let line = text.lines().find(|l| l.contains("CurrentBuildNumber"))?;
    line.split_whitespace().next_back()?.parse().ok()
}

/// The module's options, read by the system whenever it loads it. `exclusive_caps`: listed as a
/// camera only while a picture is written to it, as browsers want it.
fn module_options() -> String {
    format!(
        "# Vesper Camera (made by the Vesper Launcher).\noptions v4l2loopback video_nr={VIDEO_NR} exclusive_caps=1 card_label=\"{}\"\n",
        name()
    )
}

/// Makes the camera's device on Linux: installs `v4l2loopback` when the running kernel has none,
/// has it loaded at every start, and loads it now. Blocking; nothing to do when the device is
/// there.
pub fn set_up(c: &CameraConfig, dpkg: &DpkgConfig) -> Result<(), Trouble> {
    let at = |p: &str| c.root.join(p);
    let ready = || {
        let label =
            std::fs::read_to_string(at(&format!("sys/class/video4linux/video{VIDEO_NR}/name")));
        label.is_ok_and(|l| l.trim() == name()) && at(&format!("dev/video{VIDEO_NR}")).exists()
    };
    let failed = |problem: &str, detail: String| Trouble {
        problem: problem.into(),
        detail: Some(detail).filter(|d| !d.trim().is_empty()),
    };
    let files = [
        ("etc/modprobe.d/vesper-camera.conf", module_options()),
        (
            "etc/modules-load.d/vesper-camera.conf",
            "# Vesper Camera (made by the Vesper Launcher).\nv4l2loopback\n".to_string(),
        ),
    ];
    for (file, text) in &files {
        let file = at(file);
        if std::fs::read_to_string(&file).is_ok_and(|have| have == *text) {
            continue;
        }
        let folder = file.parent().unwrap_or(&c.root);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&file, text))
            .map_err(|e| {
                failed(
                    "The camera's driver couldn't be set up on this PC.",
                    format!("{}: {e}", file.display()),
                )
            })?;
    }
    if ready() {
        return Ok(());
    }
    if at("sys/module/v4l2loopback").exists() {
        return Err(failed(
            "Another program on this PC uses the camera's driver already. Restart this PC once, then Vesper Camera works too.",
            format!("v4l2loopback is loaded without video{VIDEO_NR}"),
        ));
    }
    let modprobe = |args: &[&str]| {
        let out = std::process::Command::new(&c.modprobe)
            .args(args)
            .arg("v4l2loopback")
            .env(crate::install::C_LOCALE.0, crate::install::C_LOCALE.1)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("{} didn't start: {e}", c.modprobe.display()))?;
        let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if out.status.success() {
            Ok(())
        } else {
            Err(said)
        }
    };
    if modprobe(&["--dry-run"]).is_err() {
        // (Built for the running kernel as it is installed, which takes the kernel's headers.)
        let kernel = std::fs::read_to_string(at("proc/sys/kernel/osrelease")).unwrap_or_default();
        let kernel = kernel.trim();
        let mut packages = vec!["v4l2loopback-dkms".to_string()];
        if !kernel.is_empty() && !at(&format!("lib/modules/{kernel}/build")).exists() {
            packages.push(format!("linux-headers-{kernel}"));
        }
        crate::install::install_named(dpkg, &packages).map_err(|e| {
            failed(
                "The camera's driver couldn't be installed. Check that this PC is on the internet, then try again.",
                e,
            )
        })?;
    }
    if let Err(said) = modprobe(&[]) {
        return Err(if blocked_by_secure_boot(&said) {
            failed(&secure_boot_words(c), said)
        } else if said.contains("not found") {
            failed(
                "The camera's driver is installed, but not for the Linux version running now. Install this PC's updates, restart it, then try again.",
                said,
            )
        } else {
            failed("The camera's driver couldn't be started.", said)
        });
    }
    let until = Instant::now() + Duration::from_secs(5);
    while !ready() {
        if Instant::now() > until {
            return Err(failed(
                "The camera's driver runs, but it made no camera. Restart this PC, then try again.",
                format!("no video{VIDEO_NR} called {}", name()),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// What `modprobe` says when Secure Boot refuses a module whose key the PC doesn't know.
fn blocked_by_secure_boot(said: &str) -> bool {
    [
        "Key was rejected",
        "Required key not available",
        "Operation not permitted",
    ]
    .iter()
    .any(|w| said.contains(w))
}

/// What to do then: the key the driver was signed with here has to be allowed once, by a person
/// at the PC (that is the point of Secure Boot, so nothing here can do it for them).
fn secure_boot_words(c: &CameraConfig) -> String {
    // Ubuntu's, then Debian's.
    let key = ["var/lib/shim-signed/mok/MOK.der", "var/lib/dkms/mok.pub"]
        .into_iter()
        .find(|k| c.root.join(k).exists())
        .unwrap_or("var/lib/dkms/mok.pub");
    format!(
        "Secure Boot on this PC blocks the camera's driver. To allow it once: open a terminal, type \"sudo mokutil --import /{key}\" and choose a password. Restart the PC, pick \"Enroll MOK\" on the blue screen and type that password. Then try again here."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main_screen() -> CameraPicture {
        CameraPicture {
            id: "1".into(),
            name: "Main screen".into(),
            source: "BOOTH (Vesper Main)".into(),
        }
    }

    fn link() -> protocol::LauncherLink {
        serde_json::from_value(serde_json::json!({
            "proxy": "http://127.0.0.1:5559", "enrolled": true, "connected": true,
            "site": "Example Church", "nodeEndpoint": "/run/example/node.sock",
        }))
        .unwrap()
    }

    /// A Linux PC in a site with the camera on, showing the main screen, and running.
    fn facts(link: &protocol::LauncherLink) -> Facts<'_> {
        Facts {
            windows: false,
            build: None,
            joined: true,
            link,
            kept: Kept {
                on: true,
                picture: Some(main_screen()),
            },
            setup: Setup::Done,
            pictures: vec![main_screen()],
            list_problem: None,
            tray: tray(TrayState::Running, &[]),
            tray_due: true,
        }
    }

    fn tray(state: TrayState, lines: &[&str]) -> Option<TrayReport> {
        Some(TrayReport {
            state,
            lines: lines.iter().map(|l| l.to_string()).collect(),
        })
    }

    fn says(v: &CameraView, words: &str) {
        assert_eq!(v.state, CameraState::Problem, "{v:?}");
        assert!(v.problem.as_ref().unwrap().contains(words), "{v:?}");
    }

    #[test]
    fn its_values_are_there_and_the_tray_gets_what_to_run() {
        assert_eq!(name(), "Vesper Camera");
        let l = link();
        let v = view(facts(&l));
        assert_eq!(v.state, CameraState::Ready, "{v:?}");
        assert_eq!(
            v.run,
            Some(CameraRun {
                source: "BOOTH (Vesper Main)".into(),
                node: Some("/run/example/node.sock".into()),
                device: Some("/dev/video61".into()),
            })
        );
        // Windows has no device to name.
        let v = view(Facts {
            windows: true,
            build: Some(WINDOWS_11),
            ..facts(&l)
        });
        assert_eq!(v.state, CameraState::Ready);
        assert_eq!(v.run.unwrap().device, None);
        // Off: nothing to run.
        let v = view(Facts {
            kept: Kept::default(),
            ..facts(&l)
        });
        assert_eq!((v.state, v.run, v.problem), (CameraState::Off, None, None));
    }

    #[test]
    fn it_says_why_it_cant_be_had() {
        let l = link();
        let v = view(Facts {
            windows: true,
            build: Some(19045),
            ..facts(&l)
        });
        assert!(v.unsupported.unwrap().contains("Windows 11"));
        assert_eq!((v.on, v.run), (false, None));
        // Nothing sent: what to turn on, and where.
        let nothing = |kept: Kept| Facts {
            kept,
            pictures: vec![],
            ..facts(&l)
        };
        let v = view(nothing(Kept::default()));
        assert!(v.empty.unwrap().contains("Configure Screens"));
        let on = Kept {
            on: true,
            picture: None,
        };
        says(&view(nothing(on)), "Configure Screens");
        // Not in a site.
        let none = protocol::LauncherLink::default();
        let v = view(Facts {
            joined: false,
            pictures: vec![],
            ..facts(&none)
        });
        says(&v, "isn't in a site");
        assert!(v.run.is_none() && !v.keep);
        let again = protocol::LauncherLink {
            pair_again: true,
            ..link()
        };
        says(&view(facts(&again)), "paired");
    }

    #[test]
    fn it_says_how_the_setup_and_the_program_go() {
        let l = link();
        let v = view(Facts {
            setup: Setup::Working,
            ..facts(&l)
        });
        assert_eq!((v.state, v.run), (CameraState::SettingUp, None));
        let v = view(Facts {
            setup: Setup::Failed(Trouble {
                problem: "Secure Boot".into(),
                detail: Some("Key was rejected".into()),
            }),
            ..facts(&l)
        });
        says(&v, "Secure Boot");
        assert!(v.retry && v.run.is_none());
        assert_eq!(v.detail.as_deref(), Some("Key was rejected"));
        // The PC's connection starts (after an update of the Launcher): what runs goes on.
        let starting = protocol::LauncherLink {
            proxy: None,
            node_endpoint: None,
            ..link()
        };
        let v = view(facts(&starting));
        assert_eq!((v.state, v.keep), (CameraState::Starting, true));
        assert!(v.run.is_none());
        // The tray: not heard yet, not there, its program stopped or missing.
        let v = view(Facts {
            tray: None,
            tray_due: false,
            ..facts(&l)
        });
        assert_eq!(v.state, CameraState::Starting);
        assert!(v.run.is_some());
        says(
            &view(Facts {
                tray: None,
                ..facts(&l)
            }),
            "Open Vesper Launcher",
        );
        let v = view(Facts {
            tray: tray(TrayState::Stopped, &["no such camera", "(ended: 1)"]),
            ..facts(&l)
        });
        says(&v, "stopped");
        assert_eq!(v.detail.as_deref(), Some("no such camera\n(ended: 1)"));
        assert!(v.run.is_some(), "it is started again");
        says(
            &view(Facts {
                tray: tray(TrayState::Missing, &[]),
                ..facts(&l)
            }),
            "Install the Vesper Launcher again",
        );
        // It runs, and its picture isn't sent.
        let stage = CameraPicture {
            id: "2".into(),
            name: "Stage".into(),
            source: "BOOTH (Stage)".into(),
        };
        let v = view(Facts {
            pictures: vec![stage],
            ..facts(&l)
        });
        says(&v, "Main screen isn't being sent right now");
    }

    #[test]
    fn windows_says_its_build() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\r\n    CurrentBuildNumber    REG_SZ    22631\r\n\r\n";
        assert_eq!(build_in(text), Some(22631));
        assert_eq!(build_in("ERROR: not found"), None);
    }

    /// Linux's driver on a stand-in system: a folder as `/`, and scripts as `modprobe` and apt.
    #[cfg(unix)]
    mod driver {
        use super::*;

        struct Box {
            dir: tempfile::TempDir,
            camera: CameraConfig,
            dpkg: DpkgConfig,
        }

        impl Box {
            /// `modprobe` runs `load` when it is to load the module, and answers a dry run with
            /// success while `$R/installed` exists; apt makes that file and notes its arguments.
            fn new(load: &str) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let r = dir.path().to_path_buf();
                let root = r.display();
                let b = Box {
                    camera: CameraConfig {
                        root: r.clone(),
                        modprobe: r.join("modprobe"),
                    },
                    dpkg: DpkgConfig {
                        apt: r.join("apt-get"),
                        admin_dir: r.join("dpkg"),
                        ..DpkgConfig::default()
                    },
                    dir,
                };
                crate::test_program(
                    &b.camera.modprobe,
                    &format!(
                        "#!/bin/sh\nR='{root}'\necho \"$*\" >> \"$R/modprobe.log\"\nif [ \"$1\" = --dry-run ]; then [ -e \"$R/installed\" ]; exit; fi\n{load}\n"
                    ),
                );
                crate::test_program(
                    &b.dpkg.apt,
                    &format!(
                        "#!/bin/sh\necho \"$*\" >> '{root}/apt.log'\ntouch '{root}/installed'\n"
                    ),
                );
                b.write("proc/sys/kernel/osrelease", "6.8.0-1-generic\n");
                b
            }
            fn write(&self, path: &str, text: &str) {
                let p = self.dir.path().join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            fn read(&self, path: &str) -> String {
                std::fs::read_to_string(self.dir.path().join(path)).unwrap_or_default()
            }
            fn set_up(&self) -> Result<(), Trouble> {
                set_up(&self.camera, &self.dpkg)
            }
        }

        /// The module loads and makes the camera.
        const LOADS: &str = "mkdir -p \"$R/sys/class/video4linux/video61\" \"$R/dev\"\necho 'Vesper Camera' > \"$R/sys/class/video4linux/video61/name\"\n: > \"$R/dev/video61\"";

        #[test]
        fn it_is_installed_loaded_and_loaded_at_every_start() {
            let b = Box::new(LOADS);
            b.set_up().unwrap();
            let apt = b.read("apt.log");
            assert!(
                apt.contains("v4l2loopback-dkms linux-headers-6.8.0-1-generic"),
                "{apt}"
            );
            let options = b.read("etc/modprobe.d/vesper-camera.conf");
            assert!(
                options.contains(
                    "options v4l2loopback video_nr=61 exclusive_caps=1 card_label=\"Vesper Camera\"\n"
                ),
                "{options}"
            );
            assert!(
                b.read("etc/modules-load.d/vesper-camera.conf")
                    .ends_with("\nv4l2loopback\n")
            );
            // Again (the service's start): nothing left to do.
            let before = b.read("modprobe.log");
            b.set_up().unwrap();
            assert_eq!(b.read("modprobe.log"), before);
            assert_eq!(b.read("apt.log"), apt);
        }

        #[test]
        fn an_installed_driver_is_only_loaded() {
            let b = Box::new(LOADS);
            b.write("installed", "");
            b.set_up().unwrap();
            assert_eq!(b.read("apt.log"), "");
            assert_eq!(b.read("modprobe.log").lines().count(), 2);
        }

        #[test]
        fn secure_boot_says_what_to_do() {
            let b = Box::new(
                "echo \"modprobe: ERROR: could not insert 'v4l2loopback': Key was rejected by service\" >&2; exit 1",
            );
            b.write("var/lib/shim-signed/mok/MOK.der", "");
            let t = b.set_up().unwrap_err();
            assert!(
                t.problem
                    .contains("mokutil --import /var/lib/shim-signed/mok/MOK.der"),
                "{t:?}"
            );
            assert!(t.detail.unwrap().contains("Key was rejected"));
        }

        #[test]
        fn a_driver_another_program_loaded_is_left_alone() {
            let b = Box::new(LOADS);
            b.write("sys/module/v4l2loopback/refcnt", "1");
            let t = b.set_up().unwrap_err();
            assert!(t.problem.contains("Restart this PC once"), "{t:?}");
            assert_eq!(b.read("modprobe.log"), "");
        }

        #[test]
        fn a_failed_install_says_so() {
            let b = Box::new(LOADS);
            crate::test_program(&b.dpkg.apt, "#!/bin/sh\necho 'E: broken' >&2\nexit 100\n");
            let t = b.set_up().unwrap_err();
            assert!(t.problem.contains("couldn't be installed"), "{t:?}");
        }
    }
}
