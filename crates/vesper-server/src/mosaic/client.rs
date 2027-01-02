//! The client for one display box, Vesper Mosaic (its API under `/api/v1/`,
//! [`protocol::mosaic_box`]; `docs/MOSAIC-DISPLAY-PLAN.md` §6), behind [`BoxApi`].
//!
//! Mosaic keeps and compares a screen's settings as JSON in one shape ([`settings_body`]: `fit`,
//! `rotation`, `overscan`, `audio`, `fallback`, `wall`, `mode`); the client turns them into the
//! box's [`BoxSettings`], sends only what the box says it can do ([`BoxCapability`]) and answers
//! "update this box" for the rest.
//!
//! - Every request carries the box's site token (`Authorization: Bearer idn1.…`, audience
//!   `app:vesper-mosaic-display`, pinned to the box's fingerprint). Errors are `{"error"}`.
//! - Video walls (`settings.wall`): `{rows, cols, row, col, bezel_mm: {h, v}, screen_mm?: {w, h},
//!   group?}`; every tile of a wall gets the same geometry with its own row and column, the same
//!   group and the same feed, and then shows each picture within one refresh of the others
//!   (`stats.sync {group, mode, delay_ms, late}` per screen).
//!
//! **Over the site's link** (`docs/REMOTE-ACCESS-PLAN.md`, L3c): every call goes to the box's
//! link service [`protocol::LINK_MOSAIC_SERVICE`] through the site's Site Manager
//! ([`SiteLink`], `Site::ask_machine`): HTTP/1.1, one request per stream, control calls in the
//! normal class, files (`PUT media/…`, slideshow stills) in bulk. The link is the box's own
//! machine, authenticated by IDN (no TLS on the stream); the box still checks the token. A
//! box not on the link yet answers nothing: the call fails with [`NOT_ON_LINK`] and the
//! round asks again.
//!
//! **One call goes straight to the box: `POST link`** ([`VesperClient::link`]), the token its
//! Node joins the link with (and `GET link`, [`VesperClient::link_state`]: how that join went). It goes over HTTPS through `Authority::lan_client_config(fp)` of
//! the site this server hosts, which trusts only the site CA and only the box's own LAN
//! certificate (its machine fingerprint), at whatever address it was reached: another machine
//! of the site with a valid certificate of its own can't answer for it, and a box that offers
//! only its self-signed certificate isn't talked to. Plain `http://` is used only for a loopback
//! URL an admin (or a test) gives.
//!
//! Blocking: call from `spawn_blocking`.

use crate::site::Site;
use crate::site::remote::{DisplayAsk, MachineAsk, MachineAskError};
use idn_web::httpc;
use model::DisplayMode;
use protocol::mosaic_box::{self, BoxCapability, BoxInfo, BoxMediaList, BoxSettings};
use protocol::{
    MosaicFallback, MosaicFit, MosaicScreenSettings, MosaicScreenStatus, MosaicSound, MosaicTile,
};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;
use vesper_idn_host::StreamClass;

/// How long a request straight to a box (`POST link`) may take, per read or write.
const TIMEOUT: Duration = Duration::from_secs(4);

/// A box's base URL for its address: a full URL as it is, an address with a port over HTTPS,
/// else HTTPS on `port`.
pub fn base_url_on(address: &str, port: u16) -> String {
    let a = address.trim().trim_end_matches('/');
    if a.contains("://") {
        return a.to_string();
    }
    let has_port = if let Some(rest) = a.strip_prefix('[') {
        rest.split_once(']')
            .is_some_and(|(_, p)| p.starts_with(':'))
    } else {
        a.matches(':').count() == 1
    };
    if has_port {
        format!("https://{a}")
    } else if a.contains(':') {
        format!("https://[{a}]:{port}")
    } else {
        format!("https://{a}:{port}")
    }
}

/// The site address a Vesper box reported, as Mosaic takes it: a bare IP address of another
/// machine (not loopback, unspecified, multicast or broadcast), written as an address (`None`:
/// not taken). The URL is then built from it ([`base_url_on`]): HTTPS, the box's port. A URL
/// (any scheme, a path) and plain `http://` come only from an admin's address (R9 A2-3).
pub fn box_site_address(a: &str) -> Option<String> {
    let ip: std::net::IpAddr = a.trim().parse().ok()?;
    let ip = match ip {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, std::net::IpAddr::V4),
        v4 => v4,
    };
    let bad = ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || matches!(ip, std::net::IpAddr::V4(v4) if v4.is_broadcast());
    (!bad).then(|| ip.to_string())
}

/// One screen as the box's `state` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenState {
    pub number: u32,
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Its feed (empty: none).
    pub feed: String,
    pub status: MosaicScreenStatus,
    /// Its error, or the status's reason.
    pub problem: Option<String>,
    pub test_pattern: bool,
    /// Its settings as the box has them, in Mosaic's shape ([`settings_body`], with its display
    /// `mode`: `null`, the preferred one; `None`: it didn't say).
    pub settings: Option<Value>,
    /// Its frame sync (`stats.sync`).
    pub sync: Option<SyncStats>,
    /// A display is plugged in (`None`: the box doesn't say).
    pub connected: Option<bool>,
    /// The display's modes.
    pub modes: Vec<DisplayMode>,
    /// The mode it shows in now.
    pub current_mode: Option<DisplayMode>,
    /// Its display's power (Vesper boxes that switch displays off).
    pub power: Option<mosaic_box::BoxScreenPower>,
}

/// A screen's `stats.sync`.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncStats {
    pub group: String,
    pub mode: String,
    pub delay_ms: f32,
    pub late: u64,
}

/// What a box's `state` gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxState {
    pub screens: Vec<ScreenState>,
    /// What the box is (`GET box`).
    pub info: Option<BoxInfo>,
    /// The address its embedded Node reports to the site.
    pub site_address: Option<String>,
    /// The sites its IDN Node remembers, and its latest site notice (switched, revoked).
    pub sites: Vec<protocol::IdnSite>,
    pub site_notice: Option<protocol::IdnSiteNotice>,
}

/// A read that failed.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadError {
    /// The box refused the token (`401`: bad, expired or another audience's): a new one is
    /// needed.
    pub token_refused: bool,
    /// The box isn't on the site's link yet ([`NOT_ON_LINK`]): it is handed its link token.
    pub not_on_link: bool,
    pub message: String,
}

/// Why `POST link` failed.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkRefusal {
    /// The box didn't answer at its address (the next address is tried).
    NoAnswer(String),
    /// It answered, and didn't take the token.
    Refused(String),
}

impl std::fmt::Display for LinkRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkRefusal::NoAnswer(e) | LinkRefusal::Refused(e) => f.write_str(e),
        }
    }
}

/// What Mosaic asks of a display box.
pub trait BoxApi {
    /// Its screens, what it is and its site address.
    fn state(&self) -> Result<BoxState, ReadError>;
    /// A change: `settings` (in Mosaic's shape, see [`settings_body`]),
    /// `identify` or `test_pattern` (`screen`: a number or `"all"`).
    fn post(&self, cmd: &str, body: &Value) -> Result<(), String>;
    /// Shows `source` on screen `number` (`""`: none).
    fn feed(&self, number: u32, source: &str) -> Result<(), String>;
    /// A JPEG of what screen `number` shows (`None`: it shows nothing).
    fn thumbnail(&self, number: u32, width: u32) -> Result<Option<Vec<u8>>, String>;
}

/// How long a control call over the link may take, its stream's opening included.
pub const CALL_WITHIN: Duration = Duration::from_secs(10);
/// How long a file (a still, the logo) may take over the link.
pub const FILE_WITHIN: Duration = Duration::from_secs(120);

/// What a call says when the box isn't on the site's link yet (just joined, its enrolment
/// still running, an older box that can't join): the round asks again; meanwhile the box
/// gets its link token over HTTPS ([`VesperClient::link`]).
pub const NOT_ON_LINK: &str = "the box isn't on the site's link yet";

/// A box's API over the site's link ([`protocol::LINK_MOSAIC_SERVICE`]): HTTP/1.1, one
/// request per stream.
pub trait BoxLink {
    /// Sends `request` (a whole HTTP/1.1 request) on a new stream in `class`; the box's raw
    /// answer, all within `within`.
    fn exchange(
        &self,
        class: StreamClass,
        request: &[u8],
        within: Duration,
    ) -> Result<Vec<u8>, MachineAskError>;
}

/// Display box `machine` through the site's link, from the site's server
/// ([`Site::ask_machine`]).
pub struct SiteLink<'a> {
    pub site: &'a Site,
    /// Its fingerprint (the device's).
    pub machine: String,
}

impl BoxLink for SiteLink<'_> {
    fn exchange(
        &self,
        class: StreamClass,
        request: &[u8],
        within: Duration,
    ) -> Result<Vec<u8>, MachineAskError> {
        self.site.ask_machine(
            &self.machine,
            MachineAsk {
                service: protocol::LINK_MOSAIC_SERVICE,
                class,
                request,
                whole: &answer_complete,
                max: MAX_ANSWER,
                within,
            },
        )
    }
}

/// A call that failed: why, and whether it is because the box isn't on the site's link yet.
#[derive(Clone, Debug, PartialEq)]
pub struct CallError {
    pub message: String,
    pub not_on_link: bool,
}

impl CallError {
    fn plain(message: String) -> CallError {
        CallError {
            message,
            not_on_link: false,
        }
    }
}

impl From<CallError> for String {
    fn from(e: CallError) -> String {
        e.message
    }
}

/// A failure on the link in the words the Mosaic page shows.
fn link_failure(e: &MachineAskError) -> CallError {
    let message = match e {
        MachineAskError::NoLink => "the site's link isn't running on this server".to_string(),
        MachineAskError::NotOnLink => NOT_ON_LINK.to_string(),
        // Joined but not connected yet (just enrolled), or its link down: the round asks again.
        MachineAskError::NotConnected => {
            "the box isn't connected to the site's link yet".to_string()
        }
        MachineAskError::NoService => {
            "the box doesn't offer its API on the site's link yet".to_string()
        }
        MachineAskError::Failed(e) => format!("the box didn't answer over the site's link ({e})"),
    };
    CallError {
        message,
        not_on_link: matches!(e, MachineAskError::NotOnLink),
    }
}

/// One HTTP/1.1 request (`Connection: close`, the body's length given).
fn request_bytes(
    method: &str,
    path: &str,
    host: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> Vec<u8> {
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!(
        "Content-Length: {}\r\n\r\n",
        body.map_or(0, <[u8]>::len)
    ));
    let mut out = req.into_bytes();
    out.extend_from_slice(body.unwrap_or_default());
    out
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Its answer's error text (`{"error"}`), else the status.
fn refused(status: u16, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    match v["error"].as_str() {
        Some(e) => format!("the box refused it: {e}"),
        None => format!("the box answered {status}"),
    }
}

/// One Vesper Mosaic box ([`protocol::mosaic_box`]).
pub struct VesperClient<'a> {
    /// The box over the site's link: every call but [`VesperClient::link`].
    pub over: &'a dyn BoxLink,
    /// Its direct address, for [`VesperClient::link`] alone (the token it joins the link
    /// with: a box can't be reached over the link before it has joined it).
    pub base: &'a str,
    pub token: &'a str,
    /// How its HTTPS certificate is checked on that one call: only that box's
    /// (`lan_client_config`). `None`: an `https://` base isn't used.
    pub tls: Option<&'a Arc<rustls::ClientConfig>>,
    /// What it said it is the last time it was read (`None`: not read yet: nothing beyond one
    /// source per screen is sent).
    pub info: Option<&'a BoxInfo>,
}

impl VesperClient<'_> {
    fn headers(&self, extra: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut headers = vec![(
            "Authorization".to_string(),
            format!("Bearer {}", self.token),
        )];
        for (k, v) in extra {
            headers.push((k.to_string(), v.to_string()));
        }
        headers
    }

    /// One request under `/api/v1/` over the site's link, in `class`: `(status, body)`.
    fn call_in(
        &self,
        class: StreamClass,
        method: &str,
        path: &str,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), CallError> {
        let req = request_bytes(
            method,
            &format!("/api/v1/{path}"),
            protocol::LINK_MOSAIC_SERVICE,
            &self.headers(extra),
            body,
        );
        let within = match class {
            StreamClass::Bulk => FILE_WITHIN,
            _ => CALL_WITHIN,
        };
        let raw = self
            .over
            .exchange(class, &req, within)
            .map_err(|e| link_failure(&e))?;
        parse_answer(&raw).ok_or_else(|| {
            CallError::plain("the box's answer over the site's link isn't HTTP".into())
        })
    }

    /// A control call over the site's link (normal class).
    fn call(
        &self,
        method: &str,
        path: &str,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), CallError> {
        self.call_in(StreamClass::Normal, method, path, extra, body)
    }

    /// One request under `/api/v1/` straight to the box's address (HTTPS checking its own
    /// certificate; plain HTTP only to this machine): `POST link` alone.
    fn direct(
        &self,
        method: &str,
        path: &str,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), String> {
        let url = format!("{}/api/v1/{path}", self.base);
        let headers = self.headers(extra);
        let r = if url.starts_with("https://") {
            let tls = self
                .tls
                .ok_or("the box's certificate can't be checked (no site authority here)")?;
            https(tls, method, &url, &headers, body)
        } else if loopback_http(&url) {
            httpc::request(method, &url, &headers, body, false, TIMEOUT)
        } else {
            return Err(
                "only https:// reaches a display box (http:// only on this machine)".into(),
            );
        };
        r.map_err(|e| {
            if e.get_ref()
                .is_some_and(|x| x.downcast_ref::<rustls::Error>().is_some())
            {
                format!("the box's certificate isn't its own site certificate: not talked to ({e})")
            } else {
                format!("the box didn't answer ({e})")
            }
        })
    }

    fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ReadError> {
        let failed = |message: String| ReadError {
            token_refused: false,
            not_on_link: false,
            message,
        };
        let (status, body) = self.call("GET", path, &[], None).map_err(|e| ReadError {
            token_refused: false,
            not_on_link: e.not_on_link,
            message: e.message,
        })?;
        if status != 200 {
            return Err(ReadError {
                token_refused: status == 401,
                not_on_link: false,
                message: refused(status, &body),
            });
        }
        serde_json::from_slice(&body).map_err(|e| failed(format!("the box's {path}: {e}")))
    }

    fn post_json(&self, cmd: &str, body: &impl serde::Serialize) -> Result<(), String> {
        let bytes = serde_json::to_vec(body).map_err(text)?;
        let (status, answer) = self.call(
            "POST",
            cmd,
            &[("Content-Type", "application/json")],
            Some(&bytes),
        )?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(refused(status, &answer))
        }
    }

    fn can(&self, c: BoxCapability) -> bool {
        self.info.is_some_and(|i| i.capabilities.contains(&c))
    }

    /// `GET media`: the files the box has, by hash.
    pub fn media(&self) -> Result<BoxMediaList, String> {
        self.get_json("media").map_err(|e| e.message)
    }

    /// `PUT media/{name}`: a file for the box's media folder (the box checks it is whole and
    /// writes it atomically).
    pub fn put_media(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let (status, answer) = self.call_in(
            StreamClass::Bulk,
            "PUT",
            &format!("media/{name}"),
            &[("Content-Type", "application/octet-stream")],
            Some(bytes),
        )?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(refused(status, &answer))
        }
    }
}

impl VesperClient<'_> {
    /// `GET slideshow`: the screens' fallback slideshows and the stills the box has.
    pub fn slideshows(&self) -> Result<mosaic_box::BoxSlideshows, String> {
        self.get_json("slideshow").map_err(|e| e.message)
    }

    /// `PUT slideshow/stills/{sha256}`: a slideshow still (PNG).
    pub fn put_still(&self, sha256: &str, png: &[u8]) -> Result<(), String> {
        let (status, answer) = self.call_in(
            StreamClass::Bulk,
            "PUT",
            &format!("slideshow/stills/{sha256}"),
            &[("Content-Type", "image/png")],
            Some(png),
        )?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(refused(status, &answer))
        }
    }

    /// `POST slideshow`: a screen's fallback slideshow (no items: none).
    pub fn set_slideshow(&self, show: &mosaic_box::BoxSlideshow) -> Result<(), String> {
        self.post_json("slideshow", show)
    }
}

impl VesperClient<'_> {
    /// `GET diagnostics`: the box's diagnostics (its "Display box" section and IDN's network
    /// checks run on the box; `idnPending` while a newer run of those is on its way).
    pub fn diagnostics(&self) -> Result<protocol::DiagReport, ReadError> {
        self.get_json("diagnostics")
    }

    /// `GET sound/devices`: the box's sound cards (capability `audio`).
    pub fn sound_devices(&self) -> Result<protocol::MosaicSoundDevices, ReadError> {
        self.get_json("sound/devices")
    }

    /// `POST link`: the site's enrolment token for the box's IDN Node, which joins the site's
    /// link with it (`docs/REMOTE-ACCESS-PLAN.md`, L3b). The box takes it at once (`202`, the
    /// join in the background, `joining`; an older box answers `200` after the join) and
    /// answers its link. One of the calls straight to the box's address (HTTPS, its own
    /// certificate): a box isn't on the link before it has joined it.
    pub fn link(&self, token: &str) -> Result<mosaic_box::BoxLinkState, LinkRefusal> {
        let bytes = serde_json::to_vec(&mosaic_box::BoxLink {
            token: token.to_string(),
        })
        .map_err(|e| LinkRefusal::Refused(text(e)))?;
        let (status, answer) = self
            .direct(
                "POST",
                "link",
                &[("Content-Type", "application/json")],
                Some(&bytes),
            )
            .map_err(LinkRefusal::NoAnswer)?;
        if status == 404 {
            return Err(LinkRefusal::Refused(
                "update this box: it can't join the site's link".into(),
            ));
        }
        if !(200..300).contains(&status) {
            return Err(LinkRefusal::Refused(refused(status, &answer)));
        }
        serde_json::from_slice(&answer)
            .map_err(|e| LinkRefusal::Refused(format!("the box's link: {e}")))
    }

    /// `GET link`: the box's link now, and why its last join failed, straight at its address
    /// as [`VesperClient::link`] (asked while a token it took hasn't brought it onto the link).
    pub fn link_state(&self) -> Result<mosaic_box::BoxLinkState, String> {
        let (status, answer) = self.direct("GET", "link", &[], None)?;
        if status != 200 {
            return Err(refused(status, &answer));
        }
        serde_json::from_slice(&answer).map_err(|e| format!("the box's link: {e}"))
    }

    /// `GET box`: what the box says it is (Vesper Mosaic, or an error).
    pub fn info(&self) -> Result<BoxInfo, ReadError> {
        let info: BoxInfo = self.get_json("box")?;
        if info.product != mosaic_box::PRODUCT {
            return Err(ReadError {
                token_refused: false,
                not_on_link: false,
                message: format!("not Vesper Mosaic there ({})", info.product),
            });
        }
        Ok(info)
    }
}

impl BoxApi for VesperClient<'_> {
    /// `GET box` and `GET state`, in Mosaic's terms.
    fn state(&self) -> Result<BoxState, ReadError> {
        let info = self.info()?;
        let st: mosaic_box::BoxState = self.get_json("state")?;
        let mut screens: Vec<ScreenState> = st.screens.iter().map(vesper_screen).collect();
        screens.sort_by_key(|s| s.number);
        Ok(BoxState {
            screens,
            // Only a bare address of another machine: a URL (a scheme, a path) or this machine
            // never comes from a box (R9 A2-3).
            site_address: st.site_address.as_deref().and_then(box_site_address),
            info: Some(info),
            sites: st.sites,
            site_notice: st.site_notice,
        })
    }

    /// A settings command (Mosaic's shape) as the box's [`BoxSettings`], with only the
    /// fields its capabilities allow; the rest is refused with "update this box". `identify`
    /// and `test_pattern` as they are (`"all"`: no screen).
    fn post(&self, cmd: &str, body: &Value) -> Result<(), String> {
        match cmd {
            "settings" => {
                let (patch, missing) = box_settings(body, |c| self.can(c));
                if patch
                    != (BoxSettings {
                        screen: patch.screen,
                        ..Default::default()
                    })
                {
                    self.post_json("settings", &patch)?;
                }
                match update_needed(self.info, &missing) {
                    Some(m) => Err(m),
                    None => Ok(()),
                }
            }
            "identify" | "test_pattern" => {
                let mut b = body.clone();
                if b["screen"] == "all"
                    && let Some(o) = b.as_object_mut()
                {
                    o.remove("screen");
                }
                self.post_json(cmd, &b)
            }
            "power" if self.can(BoxCapability::Power) => self.post_json("power", body),
            "power" => Err(update_needed(self.info, &["display power"]).unwrap_or_default()),
            "tv" if self.can(BoxCapability::Tv) => self.post_json("tv", body),
            "tv" => Err(update_needed(self.info, &["TV control"]).unwrap_or_default()),
            other => Err(format!("Vesper Mosaic has no {other}")),
        }
    }

    fn feed(&self, number: u32, source: &str) -> Result<(), String> {
        self.post_json(
            "feed",
            &mosaic_box::BoxFeed {
                screen: number,
                source: (!source.is_empty()).then(|| source.to_string()),
            },
        )
    }

    fn thumbnail(&self, number: u32, width: u32) -> Result<Option<Vec<u8>>, String> {
        let (status, body) = self.call(
            "GET",
            &format!("thumbnail?screen={number}&width={}", width.clamp(16, 1920)),
            &[],
            None,
        )?;
        match status {
            200 => Ok(Some(body)),
            404 => Ok(None),
            s => Err(refused(s, &body)),
        }
    }
}

/// The engine IDN's display service takes site tokens for.
pub const DISPLAY_ENGINE: &str = "display";

/// A display of the site with no Vesper Mosaic and no Launcher on it: an Android display, whose
/// app has IDN's display library. It is driven through the site over its own link, by IDN's
/// display service API ([`super::Nodes::ask_display`]), and takes a source, `identify` and
/// `test_pattern`, and gives a thumbnail.
pub struct DisplayClient<'a> {
    pub nodes: &'a dyn super::Nodes,
    pub site: &'a Site,
    /// Its fingerprint.
    pub machine: &'a str,
    /// A site token for it ([`DISPLAY_ENGINE`]).
    pub token: String,
}

/// Why a display didn't do what was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum DisplayError {
    /// It offers no display API: not a display.
    NoService,
    /// It refused the token: a new one is needed.
    TokenRefused(String),
    Failed(String),
}

impl From<DisplayError> for String {
    fn from(e: DisplayError) -> String {
        match e {
            DisplayError::NoService => "it doesn't offer its display on the site's link".into(),
            DisplayError::TokenRefused(e) | DisplayError::Failed(e) => e,
        }
    }
}

impl DisplayClient<'_> {
    /// One request under `/api/v1/`; an answer that isn't a success is an error.
    fn call(
        &self,
        method: &str,
        cmd: &str,
        query: &str,
        body: &[u8],
    ) -> Result<Vec<u8>, DisplayError> {
        let (status, answer) = self
            .nodes
            .ask_display(
                self.site,
                self.machine,
                DisplayAsk {
                    method,
                    path: &format!("/api/v1/{cmd}"),
                    query,
                    token: &self.token,
                    body,
                    within: CALL_WITHIN,
                },
            )
            .map_err(|e| match e {
                MachineAskError::NoService => DisplayError::NoService,
                e => DisplayError::Failed(e.to_string()),
            })?;
        match status {
            200..=299 => Ok(answer),
            401 => Err(DisplayError::TokenRefused(refused(status, &answer))),
            _ => Err(DisplayError::Failed(refused(status, &answer))),
        }
    }

    /// Its screens (`GET state`), those there now.
    pub fn screens(&self) -> Result<Vec<ScreenState>, DisplayError> {
        let body = self.call("GET", "state", "", &[])?;
        let state: Value = serde_json::from_slice(&body)
            .map_err(|e| DisplayError::Failed(format!("the display's state: {e}")))?;
        let screens = state["screens"]
            .as_array()
            .ok_or_else(|| DisplayError::Failed("the display's state has no screens".into()))?;
        Ok(screens.iter().filter_map(display_screen).collect())
    }
}

impl BoxApi for DisplayClient<'_> {
    fn state(&self) -> Result<BoxState, ReadError> {
        match self.screens() {
            Ok(screens) => Ok(BoxState {
                screens,
                ..Default::default()
            }),
            Err(e) => Err(ReadError {
                token_refused: matches!(e, DisplayError::TokenRefused(_)),
                not_on_link: false,
                message: e.into(),
            }),
        }
    }

    fn post(&self, cmd: &str, body: &Value) -> Result<(), String> {
        if !matches!(cmd, "feed" | "identify" | "test_pattern") {
            return Err(format!("this display has no {cmd}"));
        }
        // A test pattern is put up on one screen at a time.
        if cmd == "test_pattern" && body["screen"] == "all" {
            for s in self.screens()? {
                let mut one = body.clone();
                one["screen"] = s.number.into();
                self.post(cmd, &one)?;
            }
            return Ok(());
        }
        let bytes = serde_json::to_vec(body).map_err(text)?;
        self.call("POST", cmd, "", &bytes)?;
        Ok(())
    }

    fn feed(&self, number: u32, source: &str) -> Result<(), String> {
        self.post("feed", &json!({"screen": number, "source": source}))
    }

    fn thumbnail(&self, number: u32, width: u32) -> Result<Option<Vec<u8>>, String> {
        let query = format!("screen={number}&width={}", width.clamp(16, 1920));
        Ok(Some(self.call("GET", "thumbnail", &query, &[])?))
    }
}

/// A screen of a display's state (IDN's display service) in Mosaic's terms. `None`: one that
/// isn't there now (it has no number).
fn display_screen(v: &Value) -> Option<ScreenState> {
    let count = |k: &str| v[k].as_u64().and_then(|n| u32::try_from(n).ok());
    let said = |k: &str| v[k].as_str().unwrap_or_default().trim();
    let number = count("number")?;
    let reason = v["status"]["reason"].as_str().unwrap_or_default().trim();
    let (status, why) = match v["status"]["state"].as_str() {
        Some("idle") => (MosaicScreenStatus::Idle, ""),
        Some("connecting") => (MosaicScreenStatus::Connecting, reason),
        Some("playing") => (MosaicScreenStatus::Showing, ""),
        Some("hidden") => (
            MosaicScreenStatus::Error,
            "another app is in front of it on the display: its picture isn't seen",
        ),
        Some("lost") => (MosaicScreenStatus::Lost, reason),
        Some("fallback") => (MosaicScreenStatus::Fallback, reason),
        _ => (MosaicScreenStatus::Unknown, reason),
    };
    Some(ScreenState {
        number,
        name: [said("label"), said("name")]
            .into_iter()
            .find(|n| !n.is_empty())
            .unwrap_or_default()
            .to_string(),
        width: count("width"),
        height: count("height"),
        feed: said("feed").to_string(),
        status,
        problem: [said("error"), why]
            .into_iter()
            .find(|p| !p.is_empty())
            .map(str::to_string),
        test_pattern: v["test_pattern"].as_bool().unwrap_or_default(),
        settings: None,
        sync: None,
        connected: v["connected"].as_bool(),
        modes: Vec::new(),
        current_mode: None,
        power: None,
    })
}

/// "Update this box" for what a Vesper box can't do (`missing`: what was left out).
pub fn update_needed(info: Option<&BoxInfo>, missing: &[&str]) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let version = info.map_or_else(|| "this version".to_string(), |i| i.version.clone());
    Some(format!(
        "update this box: Vesper Mosaic {version} can't do {} (not sent)",
        missing.join(" or ")
    ))
}

/// A box's screen in Mosaic's terms (its settings in Mosaic's shape, with `mode`).
fn vesper_screen(b: &mosaic_box::BoxScreen) -> ScreenState {
    let mut settings = settings_body(b.number, &b.settings.mosaic);
    if let Some(o) = settings.as_object_mut() {
        o.remove("screen");
        o.insert("mode".into(), json!(b.settings.mode));
    }
    ScreenState {
        number: b.number,
        name: b.name.clone(),
        width: b.current_mode.map(|m| m.width),
        height: b.current_mode.map(|m| m.height),
        feed: b.feed.clone().unwrap_or_default(),
        status: b.status,
        problem: b.problem.clone(),
        test_pattern: b.test_pattern,
        settings: Some(settings),
        sync: b.sync.as_ref().map(|y| SyncStats {
            group: y.group.clone(),
            mode: y.mode.clone(),
            delay_ms: y.delay_ms,
            late: y.late,
        }),
        connected: Some(b.connected),
        modes: b.modes.clone(),
        current_mode: b.current_mode,
        power: b.power.clone(),
    }
}

/// A settings command in Mosaic's shape ([`settings_body`], a tile alone, a `mode`) as a box's
/// [`BoxSettings`]: only the fields it carries, and of those only
/// what the box `can` do; what was left out, for people (`video walls`, `sound`).
pub fn box_settings(
    body: &Value,
    can: impl Fn(BoxCapability) -> bool,
) -> (BoxSettings, Vec<&'static str>) {
    let mut missing = Vec::new();
    let u16_of = |x: &Value| x.as_u64().and_then(|n| u16::try_from(n).ok());
    let f32_of = |x: &Value| x.as_f64().filter(|f| f.is_finite()).map(|f| f as f32);
    let full = read_settings(body);
    let mut p = BoxSettings {
        screen: body["screen"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        ..Default::default()
    };
    if body.get("fit").is_some() {
        p.fit = Some(full.fit);
    }
    if let Some(r) = body.get("rotation").and_then(u16_of) {
        p.rotation = Some(r);
    }
    if let Some(o) = body.get("overscan").and_then(f32_of) {
        p.overscan = Some(o);
    }
    if let Some(fb) = body.get("fallback").filter(|f| f.is_object()) {
        if fb.get("show").is_some() {
            p.fallback = Some(full.fallback);
        }
        if fb.get("after_s").is_some() {
            p.fallback_after_seconds = Some(full.fallback_after_seconds);
        }
    }
    if body.get("audio").is_some() {
        match full.sound {
            Some(s) if can(BoxCapability::Audio) => p.sound = Some(Some(s)),
            Some(_) => missing.push("sound"),
            // No sound: only for a box that has sound at all.
            None if can(BoxCapability::Audio) => p.sound = Some(None),
            None => {}
        }
    }
    if let Some(w) = body.get("wall") {
        match full.tile {
            Some(t) if w.is_object() && can(BoxCapability::Walls) => p.tile = Some(Some(t)),
            Some(_) => missing.push("video walls"),
            None if can(BoxCapability::Walls) => p.tile = Some(None),
            None => {}
        }
    }
    if let Some(m) = body.get("mode") {
        p.mode = Some(serde_json::from_value::<DisplayMode>(m.clone()).ok());
    }
    (p, missing)
}

/// Whether `url` is plain HTTP to this machine (`127.0.0.1`, `::1`, `localhost`).
fn loopback_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = host_port(rest.split('/').next().unwrap_or("")).0;
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// `host[:port]` or `[v6][:port]`: the host (without brackets) and the port, if given.
fn host_port(hp: &str) -> (&str, Option<u16>) {
    if let Some(rest) = hp.strip_prefix('[') {
        let (h, after) = rest.split_once(']').unwrap_or((rest, ""));
        return (h, after.strip_prefix(':').and_then(|p| p.parse().ok()));
    }
    match hp.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h, p.parse().ok()),
        _ => (hp, None),
    }
}

/// The longest answer read.
const MAX_ANSWER: usize = 16 << 20;

/// One HTTPS request (HTTP/1.1, one per connection) with `tls` deciding which certificate
/// passes: `(status, body)`.
fn https(
    tls: &Arc<rustls::ClientConfig>,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> io::Result<(u16, Vec<u8>)> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| bad("not https"))?;
    let (hp, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = host_port(hp);
    let addr = (host, port.unwrap_or(443))
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| bad("no address"))?;
    let tcp = TcpStream::connect_timeout(&addr, TIMEOUT)?;
    tcp.set_read_timeout(Some(TIMEOUT))?;
    tcp.set_write_timeout(Some(TIMEOUT))?;
    // The name only goes out as SNI: the certificate is checked against the machine, not it.
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| bad("not a host name"))?;
    let conn = rustls::ClientConnection::new(tls.clone(), name).map_err(io::Error::other)?;
    let mut s = rustls::StreamOwned::new(conn, tcp);
    s.write_all(&request_bytes(method, path, hp, headers, body))?;
    s.flush()?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 16 << 10];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > MAX_ANSWER {
                    return Err(bad("the answer is too long"));
                }
                if answer_complete(&raw) {
                    break;
                }
            }
            // A peer closing without TLS's close_notify: what came is the answer.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof && !raw.is_empty() => break,
            Err(e) => return Err(e),
        }
    }
    parse_answer(&raw).ok_or_else(|| bad("not an HTTP answer"))
}

/// The answer's head (status, `Content-Length`, chunked) and where its body starts.
fn answer_head(raw: &[u8]) -> Option<(u16, Option<usize>, bool, usize)> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let mut length = None;
    let mut chunked = false;
    for l in lines {
        let (k, v) = l.split_once(':')?;
        let v = v.trim();
        if k.eq_ignore_ascii_case("content-length") {
            length = v.parse().ok();
        } else if k.eq_ignore_ascii_case("transfer-encoding") {
            chunked = v.to_ascii_lowercase().contains("chunked");
        }
    }
    Some((status, length, chunked, end + 4))
}

/// The whole answer is in (by its length; chunked and unsized ones end with the connection).
fn answer_complete(raw: &[u8]) -> bool {
    matches!(answer_head(raw), Some((_, Some(n), false, at)) if raw.len() >= at + n)
}

fn parse_answer(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let (status, length, chunked, at) = answer_head(raw)?;
    let rest = &raw[at..];
    let body = if chunked {
        let mut out = Vec::new();
        let mut r = rest;
        loop {
            let nl = r.windows(2).position(|w| w == b"\r\n")?;
            let size = std::str::from_utf8(&r[..nl]).ok()?;
            let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
            r = &r[nl + 2..];
            if size == 0 {
                break;
            }
            out.extend_from_slice(r.get(..size)?);
            r = r.get(size + 2..)?;
        }
        out
    } else {
        match length {
            Some(n) => rest.get(..n)?.to_vec(),
            None => rest.to_vec(),
        }
    };
    Some((status, body))
}

/// Whether the settings a box has lost what Vesper set (`wanted`: a `settings` command): every
/// field `wanted` sets (fit, rotation, overscan, the display mode, the sound's card, volume and
/// mute, the fallback's show and delay, the wall tile). Fields the box doesn't report are taken as kept;
/// an absent or `null` wall is none, a `null` sound none; "" and "default" are the same card.
pub fn settings_lost(wanted: &Value, has: &Value) -> bool {
    let num = |a: &Value, b: &Value| match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() > 0.01,
        _ => a != b,
    };
    for k in ["fit", "rotation", "overscan"] {
        if let (Some(w), Some(h)) = (wanted.get(k), has.get(k))
            && num(w, h)
        {
            return true;
        }
    }
    // The display mode (`null`: the preferred one).
    if let (Some(w), Some(h)) = (wanted.get("mode"), has.get("mode"))
        && w != h
    {
        return true;
    }
    if let (Some(wf), Some(hf)) = (wanted.get("fallback"), has.get("fallback"))
        && hf.is_object()
        && ["show", "after_s"].iter().any(|k| {
            wf.get(k)
                .is_some_and(|w| hf.get(k).is_some_and(|h| num(w, h)))
        })
    {
        return true;
    }
    if let (Some(wa), Some(ha)) = (wanted.get("audio"), has.get("audio")) {
        // A sound card's name, `None`: no sound.
        fn card(a: &Value) -> Option<&str> {
            match a["device"].as_str() {
                None => None,
                Some("") | Some("default") => Some("default"),
                Some(d) => Some(d),
            }
        }
        let reported = ha.is_null() || ha.get("device").is_some();
        if reported && card(wa) != card(ha) {
            return true;
        }
        if card(wa).is_some()
            && ["volume_db", "mute"]
                .iter()
                .any(|k| ha.get(k).is_some_and(|h| num(&wa[k], h)))
        {
            return true;
        }
    }
    let (Some(ww), Some(hw)) = (wanted.get("wall"), has.get("wall")) else {
        return false;
    };
    match (ww.is_object(), hw.is_object()) {
        (false, false) => false,
        (true, true) => {
            ["rows", "cols", "row", "col"]
                .iter()
                .any(|k| num(&ww[k], &hw[k]))
                || ["h", "v"]
                    .iter()
                    .any(|k| num(&ww["bezel_mm"][k], &hw["bezel_mm"][k]))
                || (ww["screen_mm"].is_object()
                    && ["w", "h"]
                        .iter()
                        .any(|k| num(&ww["screen_mm"][k], &hw["screen_mm"][k])))
                || (ww["group"].is_string() && ww["group"] != hw["group"])
        }
        _ => true,
    }
}

/// What a box has after it took a `settings` command (`body`): the fields sent replace its
/// own (`audio`, `fallback` and `wall` whole), the rest stay.
pub fn took_settings(has: &mut Option<Value>, body: &Value) {
    let h = has.get_or_insert_with(|| json!({}));
    if let (Some(h), Some(b)) = (h.as_object_mut(), body.as_object()) {
        for (k, v) in b {
            if k != "screen" {
                h.insert(k.clone(), v.clone());
            }
        }
    }
}

/// The `settings` command for a screen's settings (the whole of `audio`, `fallback` and `wall`
/// each time).
pub fn settings_body(number: u32, s: &MosaicScreenSettings) -> Value {
    let fit = match s.fit {
        MosaicFit::Fit => "fit",
        MosaicFit::Fill => "fill",
        MosaicFit::Stretch => "stretch",
    };
    let show = match s.fallback {
        MosaicFallback::Logo => "logo",
        MosaicFallback::Last => "last",
        MosaicFallback::Black => "black",
    };
    let audio = match &s.sound {
        Some(a) => json!({"device": a.device, "volume_db": a.volume_db, "mute": a.mute}),
        None => json!({"device": null}),
    };
    let wall = s.tile.as_ref().map(wall_json);
    json!({
        "screen": number,
        "fit": fit,
        "rotation": s.rotation,
        "overscan": s.overscan,
        "audio": audio,
        "fallback": {"show": show, "after_s": s.fallback_after_seconds},
        "wall": wall,
    })
}

/// A screen's settings as the box has them (its `state`'s `settings`), in Vesper's terms: what a
/// screen Vesper never set reports, so that a change made in Vesper starts from them. What
/// Vesper doesn't have is left out.
pub fn read_settings(v: &Value) -> MosaicScreenSettings {
    let d = MosaicScreenSettings::default();
    let u16_of = |x: &Value| x.as_u64().and_then(|n| u16::try_from(n).ok());
    let f32_of = |x: &Value| x.as_f64().filter(|f| f.is_finite()).map(|f| f as f32);
    let fb = &v["fallback"];
    let audio = &v["audio"];
    let wall = &v["wall"];
    MosaicScreenSettings {
        fit: match v["fit"].as_str() {
            Some("fill") => MosaicFit::Fill,
            Some("stretch") => MosaicFit::Stretch,
            _ => MosaicFit::Fit,
        },
        rotation: u16_of(&v["rotation"])
            .filter(|r| [0, 90, 180, 270].contains(r))
            .unwrap_or(d.rotation),
        overscan: f32_of(&v["overscan"])
            .map(|o| o.clamp(0.0, 20.0))
            .unwrap_or(d.overscan),
        sound: audio["device"].as_str().map(|dev| MosaicSound {
            device: if dev.is_empty() { "default" } else { dev }.to_string(),
            volume_db: f32_of(&audio["volume_db"])
                .map(|x| x.clamp(-60.0, 12.0))
                .unwrap_or(0.0),
            mute: audio["mute"].as_bool().unwrap_or(false),
        }),
        fallback: match fb["show"].as_str() {
            Some("last") => MosaicFallback::Last,
            Some("black") => MosaicFallback::Black,
            _ => MosaicFallback::Logo,
        },
        fallback_after_seconds: fb["after_s"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(|n| n.min(3600))
            .unwrap_or(d.fallback_after_seconds),
        tile: wall.is_object().then(|| MosaicTile {
            rows: u16_of(&wall["rows"]).unwrap_or(1),
            columns: u16_of(&wall["cols"]).unwrap_or(1),
            row: u16_of(&wall["row"]).unwrap_or(0),
            column: u16_of(&wall["col"]).unwrap_or(0),
            bezel_mm: [
                f32_of(&wall["bezel_mm"]["h"]).unwrap_or(0.0),
                f32_of(&wall["bezel_mm"]["v"]).unwrap_or(0.0),
            ],
            screen_mm: wall["screen_mm"].is_object().then(|| {
                [
                    f32_of(&wall["screen_mm"]["w"]).unwrap_or(0.0),
                    f32_of(&wall["screen_mm"]["h"]).unwrap_or(0.0),
                ]
            }),
            group: wall["group"].as_str().map(str::to_string),
        }),
        // A lone screen kept in step reports its 1×1 wall in the group `step:NAME`.
        step_group: wall["group"]
            .as_str()
            .and_then(|g| g.strip_prefix(protocol::STEP_PREFIX))
            .map(str::to_string),
    }
}

/// A tile as `settings.wall`.
pub fn wall_json(t: &MosaicTile) -> Value {
    let mut w = json!({
        "rows": t.rows, "cols": t.columns, "row": t.row, "col": t.column,
        "bezel_mm": {"h": t.bezel_mm[0], "v": t.bezel_mm[1]},
    });
    if let Some([sw, sh]) = t.screen_mm {
        w["screen_mm"] = json!({"w": sw, "h": sh});
    }
    if let Some(g) = &t.group {
        w["group"] = json!(g);
    }
    w
}

/// Checks settings against their ranges.
pub fn check_settings(s: &MosaicScreenSettings) -> Result<(), String> {
    if ![0, 90, 180, 270].contains(&s.rotation) {
        return Err("rotation: 0, 90, 180 or 270".into());
    }
    if !(0.0..=20.0).contains(&s.overscan) {
        return Err("overscan: 0 to 20 percent".into());
    }
    if s.fallback_after_seconds > 3600 {
        return Err("fallbackAfterSeconds: 0 to 3600".into());
    }
    if let Some(a) = &s.sound
        && !(-60.0..=12.0).contains(&a.volume_db)
    {
        return Err("sound.volumeDb: −60 to 12".into());
    }
    if let Some(t) = &s.tile {
        let ok = (1..=16).contains(&t.rows)
            && (1..=16).contains(&t.columns)
            && t.row < t.rows
            && t.column < t.columns
            && t.bezel_mm.iter().all(|b| (0.0..=10000.0).contains(b))
            && (t.bezel_mm == [0.0, 0.0] || t.screen_mm.is_some_and(|[w, h]| w > 0.0 && h > 0.0))
            && t.group.as_ref().is_none_or(|g| g.len() <= 64);
        if !ok {
            return Err("tile: 1–16 rows and columns, its row and column inside, bezels 0–10000 mm (with the screen's size), group ≤ 64 characters".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A display's state (IDN's display service) in Mosaic's terms.
    #[test]
    fn a_displays_screen_is_read() {
        let tv = json!({
            "id": "HDMI-A-1", "name": "HDMI", "label": "", "number": 1,
            "width": 3840, "height": 2160, "feed": "BOOTH (Program)", "test_pattern": false,
            "error": null, "connected": true,
            "status": {"state": "playing", "showing": "BOOTH (Program)"},
        });
        let s = display_screen(&tv).unwrap();
        assert_eq!((s.number, s.name.as_str()), (1, "HDMI"));
        assert_eq!((s.width, s.height), (Some(3840), Some(2160)));
        assert_eq!(s.feed, "BOOTH (Program)");
        assert_eq!(s.status, MosaicScreenStatus::Showing);
        assert_eq!((s.problem, s.connected), (None, Some(true)));

        let with = |k: &str, v: Value| {
            let mut t = tv.clone();
            t[k] = v;
            display_screen(&t)
        };
        assert_eq!(with("label", json!("Nursery")).unwrap().name, "Nursery");
        let lost = with("status", json!({"state": "lost", "reason": "no pictures"})).unwrap();
        assert_eq!(lost.status, MosaicScreenStatus::Lost);
        assert_eq!(lost.problem.as_deref(), Some("no pictures"));
        // Another app over ours: said, not "showing".
        let hidden = with("status", json!({"state": "hidden"})).unwrap();
        assert_eq!(hidden.status, MosaicScreenStatus::Error);
        assert!(hidden.problem.is_some_and(|p| p.contains("another app")));
        // A screen that isn't there now has no number.
        assert!(with("number", Value::Null).is_none());
    }

    #[test]
    fn base_urls() {
        assert_eq!(base_url_on("192.0.2.40", 5557), "https://192.0.2.40:5557");
        assert_eq!(
            base_url_on("lobby.local:4000", 5557),
            "https://lobby.local:4000"
        );
        assert_eq!(
            base_url_on("2001:db8::7", 5557),
            "https://[2001:db8::7]:5557"
        );
        assert_eq!(
            base_url_on("[2001:db8::7]:5", 5557),
            "https://[2001:db8::7]:5"
        );
        assert_eq!(
            base_url_on("http://127.0.0.1:9/", 5557),
            "http://127.0.0.1:9"
        );
    }

    #[test]
    fn settings_go_as_the_box_takes_them() {
        let mut s = MosaicScreenSettings::default();
        let b = settings_body(1, &s);
        assert_eq!(b["fallback"], json!({"show": "logo", "after_s": 5}));
        assert_eq!(b["audio"], json!({"device": null}));
        assert_eq!(b["wall"], Value::Null);
        s.rotation = 45;
        assert!(check_settings(&s).is_err());
        s.rotation = 90;
        s.overscan = 25.0;
        assert!(check_settings(&s).is_err());
        s.overscan = 2.5;
        s.tile = Some(protocol::MosaicTile {
            rows: 1,
            columns: 2,
            row: 0,
            column: 1,
            bezel_mm: [12.0, 0.0],
            screen_mm: None,
            group: None,
        });
        assert!(
            check_settings(&s).is_err(),
            "a bezel needs the screen's size"
        );
        s.tile.as_mut().unwrap().screen_mm = Some([1210.0, 680.0]);
        assert!(check_settings(&s).is_ok());
        let b = settings_body(1, &s);
        assert_eq!(b["wall"]["cols"], 2);
        assert_eq!(b["wall"]["bezel_mm"], json!({"h": 12.0, "v": 0.0}));
    }

    #[test]
    fn lost_settings_are_noticed() {
        let mut s = MosaicScreenSettings {
            tile: Some(protocol::MosaicTile {
                rows: 2,
                columns: 2,
                row: 1,
                column: 0,
                bezel_mm: [8.0, 8.0],
                screen_mm: Some([1210.0, 680.0]),
                group: Some("wall:Front".into()),
            }),
            ..Default::default()
        };
        let want = settings_body(3, &s);
        // As the box has it again (`screen` isn't part of its settings; extra fields are its own).
        let mut has = want.clone();
        has.as_object_mut().unwrap().remove("screen");
        has["idle"] = json!("desktop");
        has["wall"]["bezel_mm"] = json!({"h": 8, "v": 8.0});
        assert!(!settings_lost(&want, &has));
        assert!(!settings_lost(&want, &json!({})), "nothing said: kept");
        assert!(
            settings_lost(&want, &json!({"wall": null})),
            "the wall went"
        );
        has["wall"]["row"] = json!(0);
        assert!(settings_lost(&want, &has), "another tile");
        has["wall"]["row"] = json!(1);
        has["wall"]["group"] = json!("wall:BOOTH (Program)");
        assert!(settings_lost(&want, &has), "another group");
        s.tile = None;
        let want = settings_body(3, &s);
        assert!(settings_lost(&want, &has), "a wall it shouldn't have");
        assert!(!settings_lost(
            &want,
            &json!({"fit": "fit", "rotation": 0, "wall": null})
        ));
        assert!(settings_lost(&want, &json!({"fit": "fill"})));
        // Only the tile sent (the box's own settings left alone).
        let only = json!({"screen": 3, "wall": null});
        assert!(!settings_lost(
            &only,
            &json!({"fit": "stretch", "rotation": 90})
        ));
        assert!(settings_lost(
            &only,
            &json!({"fit": "stretch", "wall": {"rows": 1}})
        ));
    }

    /// H01-5: overscan, the sound and the fallback lost are noticed as well.
    #[test]
    fn every_setting_sent_is_compared() {
        let s = MosaicScreenSettings {
            overscan: 2.0,
            sound: Some(MosaicSound {
                device: "HDMI 1".into(),
                volume_db: -6.0,
                mute: false,
            }),
            fallback: MosaicFallback::Black,
            ..Default::default()
        };
        let want = settings_body(1, &s);
        // As the box has it (with fields of its own).
        let has = json!({"fit": "fit", "rotation": 0, "overscan": 2, "idle": "desktop",
            "audio": {"device": "HDMI 1", "channels": [0, 1], "volume_db": -6, "mute": false},
            "fallback": {"show": "black", "after_s": 5, "logo": ""}, "wall": null});
        assert!(!settings_lost(&want, &has));
        for (k, v) in [
            ("overscan", json!(0)),
            (
                "audio",
                json!({"device": "HDMI 1", "volume_db": -6, "mute": true}),
            ),
            (
                "audio",
                json!({"device": "default", "volume_db": -6, "mute": false}),
            ),
            ("audio", json!(null)),
            ("fallback", json!({"show": "logo", "after_s": 5})),
            ("fallback", json!({"show": "black", "after_s": 30})),
        ] {
            let mut h = has.clone();
            h[k] = v.clone();
            assert!(settings_lost(&want, &h), "{k}: {v}");
        }
        // No sound: a box with none, or the same card spelt "" / "default".
        let none = settings_body(1, &MosaicScreenSettings::default());
        assert!(!settings_lost(&none, &json!({"audio": null})));
        assert!(!settings_lost(
            &none,
            &json!({"audio": {"device": null, "channels": [0, 1]}})
        ));
        assert!(settings_lost(&none, &json!({"audio": {"device": ""}})));
        let mut sys = s.clone();
        sys.sound.as_mut().unwrap().device = "default".into();
        let sys = settings_body(1, &sys);
        assert!(!settings_lost(
            &sys,
            &json!({"audio": {"device": "", "volume_db": -6, "mute": false}})
        ));
        // Nothing said about them: kept.
        assert!(!settings_lost(&want, &json!({"fit": "fit"})));
    }

    /// H01-6: a box's own settings read in Vesper's terms, and sent back as they were.
    #[test]
    fn a_boxs_own_settings_are_read() {
        let has = json!({"fit": "stretch", "rotation": 270, "overscan": 3.5,
            "audio": {"device": "Speakers", "channels": [0, 1], "volume_db": -12, "mute": true},
            "fallback": {"show": "last", "after_s": 20}, "idle": "fallback",
            "wall": {"rows": 1, "cols": 2, "row": 0, "col": 1, "bezel_mm": {"h": 0, "v": 0}, "group": "wall:Side"}});
        let s = read_settings(&has);
        assert_eq!(s.fit, MosaicFit::Stretch);
        assert_eq!(s.rotation, 270);
        assert_eq!(s.overscan, 3.5);
        assert_eq!(
            s.sound,
            Some(MosaicSound {
                device: "Speakers".into(),
                volume_db: -12.0,
                mute: true
            })
        );
        assert_eq!(s.fallback, MosaicFallback::Last);
        assert_eq!(s.fallback_after_seconds, 20);
        assert_eq!(s.tile.as_ref().unwrap().column, 1);
        assert_eq!(s.tile.as_ref().unwrap().group.as_deref(), Some("wall:Side"));
        assert!(check_settings(&s).is_ok());
        assert!(!settings_lost(&settings_body(4, &s), &has));
        // What it has after taking a command: the fields sent, its own kept.
        let mut after = Some(has.clone());
        took_settings(&mut after, &json!({"screen": 4, "wall": null}));
        let after = after.unwrap();
        assert_eq!(after["wall"], Value::Null);
        assert_eq!(after["rotation"], 270);
        assert!(after.get("screen").is_none());
        // Nothing (or nothing known): the defaults.
        assert_eq!(read_settings(&json!({})), MosaicScreenSettings::default());
        assert_eq!(
            read_settings(&json!({"rotation": 45, "audio": {"device": null}})),
            MosaicScreenSettings::default()
        );
    }

    /// A one-connection-at-a-time HTTPS server presenting `cert` (with the CA) for `key`,
    /// answering every request with an empty state. Its address.
    fn tls_box(cert: Vec<u8>, ca: Vec<u8>, key: &[u8]) -> std::net::SocketAddr {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = Arc::new(
            rustls::ServerConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from(cert), CertificateDer::from(ca)],
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
                )
                .unwrap(),
        );
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for tcp in l.incoming().flatten() {
                let Ok(conn) = rustls::ServerConnection::new(cfg.clone()) else {
                    continue;
                };
                let _ = tcp.set_read_timeout(Some(Duration::from_secs(5)));
                let mut s = rustls::StreamOwned::new(conn, tcp);
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                if got.is_empty() {
                    continue; // the client refused the certificate
                }
                // The box's `POST link`, else an empty answer.
                let body: &[u8] = if got.starts_with(b"POST /api/v1/link ") {
                    br#"{"enrolled":true,"connected":true}"#
                } else {
                    br#"{}"#
                };
                let _ = s.write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes(),
                );
                let _ = s.write_all(body);
                let _ = s.flush();
                s.conn.send_close_notify();
                let _ = s.flush();
            }
        });
        addr
    }

    #[test]
    fn reads_http_answers() {
        assert_eq!(
            parse_answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"),
            Some((200, b"hi".to_vec()))
        );
        assert!(answer_complete(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"
        ));
        assert!(!answer_complete(
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nhi"
        ));
        assert_eq!(
            parse_answer(b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"),
            Some((404, b"abcde".to_vec()))
        );
        assert_eq!(host_port("[2001:db8::7]:5"), ("2001:db8::7", Some(5)));
        assert_eq!(host_port("lobby.local:5557"), ("lobby.local", Some(5557)));
        assert_eq!(host_port("2001:db8::7"), ("2001:db8::7", None));
    }

    /// A link that never reaches the box (it isn't on the site's link).
    struct NoLink;

    impl BoxLink for NoLink {
        fn exchange(
            &self,
            _: StreamClass,
            _: &[u8],
            _: Duration,
        ) -> Result<Vec<u8>, MachineAskError> {
            Err(MachineAskError::NotOnLink)
        }
    }

    /// Batch 15 M3-1, D3, L3c: the one call straight to a box (`POST link`, its link token) goes
    /// only to its own LAN certificate of the site: another machine of the site answering with
    /// its valid certificate is refused, and so is a box whose certificate is another site's;
    /// plain HTTP only to this machine. It works while the box isn't on the link.
    #[test]
    fn a_box_is_reached_only_with_its_own_certificate() {
        use idn_open_protocol::trust::pki::{Anchor, Ca, KeyFile};
        let ca = Ca::from_key(KeyFile::generate().unwrap()).unwrap();
        let anchor = Arc::new(Anchor::new(ca.cert_der()).unwrap());
        let lobby = KeyFile::generate().unwrap();
        let side = KeyFile::generate().unwrap();
        let localhost = [std::net::IpAddr::from([127, 0, 0, 1])];
        let cert = ca
            .issue_lan(&side.spki(), "SIDE", &["side".into()], &localhost)
            .unwrap();
        let at = tls_box(cert, ca.cert_der(), side.pkcs8());
        let base = format!("https://{at}");
        let tls_for = |fp: &str| Arc::new(anchor.lan_client_config(fp).unwrap());
        let tls = tls_for(&side.fingerprint());
        let c = VesperClient {
            over: &NoLink,
            base: &base,
            token: "t",
            tls: Some(&tls),
            info: None,
        };
        // Not on the link: its calls say so; its link token still reaches it.
        let e = c.state().unwrap_err();
        assert!(e.not_on_link, "{e:?}");
        assert_eq!(e.message, NOT_ON_LINK);
        let st = c.link("IDNJ1-x").expect("its own certificate passes");
        assert!(st.enrolled);
        let wrong = tls_for(&lobby.fingerprint());
        let c = VesperClient {
            over: &NoLink,
            base: &base,
            token: "t",
            tls: Some(&wrong),
            info: None,
        };
        let e = c.link("IDNJ1-x").unwrap_err();
        assert!(matches!(e, LinkRefusal::NoAnswer(_)), "{e:?}");
        assert!(e.to_string().contains("certificate"), "{e}");
        let none = VesperClient {
            over: &NoLink,
            base: &base,
            token: "t",
            tls: None,
            info: None,
        };
        assert!(
            none.link("IDNJ1-x")
                .unwrap_err()
                .to_string()
                .contains("can't be checked")
        );
        // Another site's CA: refused, even for the right machine.
        let other = Ca::from_key(KeyFile::generate().unwrap()).unwrap();
        let other = Arc::new(Anchor::new(other.cert_der()).unwrap());
        let other = Arc::new(other.lan_client_config(&side.fingerprint()).unwrap());
        let c = VesperClient {
            over: &NoLink,
            base: &base,
            token: "t",
            tls: Some(&other),
            info: None,
        };
        assert!(c.link("IDNJ1-x").is_err());
        // Plain HTTP goes only to this machine.
        let plain = VesperClient {
            over: &NoLink,
            base: "http://192.0.2.40:5557",
            token: "t",
            tls: None,
            info: None,
        };
        assert!(
            plain
                .link("IDNJ1-x")
                .unwrap_err()
                .to_string()
                .contains("only https://")
        );
        assert!(loopback_http("http://127.0.0.1:9/api/v1/state"));
        assert!(loopback_http("http://[::1]:9/x"));
        assert!(loopback_http("http://localhost:9"));
        assert!(!loopback_http("http://192.0.2.40:9"));
        assert!(!loopback_http("https://127.0.0.1:9"));
    }

    /// A box's link service as a TCP box on loopback (as a box's Node hands each stream to its
    /// API): the request written there, the answer read to its end. Each exchange's class is
    /// noted.
    struct TcpLink {
        at: std::net::SocketAddr,
        classes: std::sync::Mutex<Vec<StreamClass>>,
    }

    impl TcpLink {
        fn to(at: std::net::SocketAddr) -> TcpLink {
            TcpLink {
                at,
                classes: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl BoxLink for TcpLink {
        fn exchange(
            &self,
            class: StreamClass,
            request: &[u8],
            within: Duration,
        ) -> Result<Vec<u8>, MachineAskError> {
            self.classes.lock().unwrap().push(class);
            let mut s = TcpStream::connect(self.at).map_err(MachineAskError::Failed)?;
            s.set_read_timeout(Some(within)).unwrap();
            s.write_all(request).map_err(MachineAskError::Failed)?;
            let mut raw = Vec::new();
            let _ = s.read_to_end(&mut raw);
            Ok(raw)
        }
    }

    /// A box that notes each request's head and answers `204` (`{}` for a GET).
    fn noting_box() -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let h = heard.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut got = Vec::new();
                let mut buf = [0u8; 64 << 10];
                // The head, then the body by its length.
                loop {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                    if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&got[..end]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if got.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                let head = String::from_utf8_lossy(&got)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let get = head.starts_with("GET ");
                h.lock().unwrap().push(head);
                let _ = if get {
                    s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                } else {
                    s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                };
            }
        });
        (at, heard)
    }

    /// L3c: a box's calls go over its link service, control calls in the normal class and
    /// files (the logo, a slideshow still) in bulk; nothing goes to its address.
    #[test]
    fn calls_go_over_the_link_in_their_class() {
        let (at, heard) = noting_box();
        let link = TcpLink::to(at);
        let c = VesperClient {
            over: &link,
            // Nothing listens there: only `POST link` would use it.
            base: "https://192.0.2.40:5557",
            token: "t",
            tls: None,
            info: None,
        };
        c.feed(1, "STUDIO (Program)").expect("a control call");
        c.put_media(mosaic_box::LOGO_MEDIA, &[7u8; 300 << 10])
            .expect("a file");
        c.put_still(&"a".repeat(64), &[1u8; 1000]).expect("a still");
        assert_eq!(
            *link.classes.lock().unwrap(),
            vec![StreamClass::Normal, StreamClass::Bulk, StreamClass::Bulk]
        );
        let heard = heard.lock().unwrap().clone();
        assert_eq!(heard.len(), 3, "{heard:?}");
        assert!(
            heard[0].starts_with("POST /api/v1/feed HTTP/1.1"),
            "{heard:?}"
        );
        assert!(
            heard[1].starts_with(&format!(
                "PUT /api/v1/media/{} HTTP/1.1",
                mosaic_box::LOGO_MEDIA
            )),
            "{heard:?}"
        );
        assert!(
            heard[2].starts_with("PUT /api/v1/slideshow/stills/"),
            "{heard:?}"
        );
    }

    /// L3c: a box not on the site's link (or not connected, or not offering its API there)
    /// fails with a plain reason; only "not on the link yet" asks for its link token.
    #[test]
    fn a_box_off_the_link_gives_a_plain_reason() {
        let c = VesperClient {
            over: &NoLink,
            base: "",
            token: "t",
            tls: None,
            info: None,
        };
        let e = c.info().unwrap_err();
        assert!(e.not_on_link && !e.token_refused, "{e:?}");
        assert_eq!(e.message, "the box isn't on the site's link yet");
        assert_eq!(
            c.feed(1, "X").unwrap_err(),
            "the box isn't on the site's link yet"
        );
        for (e, says) in [
            (
                MachineAskError::NotConnected,
                "isn't connected to the site's link",
            ),
            (
                MachineAskError::NoService,
                "doesn't offer its API on the site's link",
            ),
            (MachineAskError::NoLink, "the site's link isn't running"),
            (
                MachineAskError::Failed(io::Error::new(io::ErrorKind::TimedOut, "late")),
                "didn't answer over the site's link",
            ),
        ] {
            let f = link_failure(&e);
            assert!(!f.not_on_link, "{f:?}");
            assert!(f.message.contains(says), "{f:?}");
        }
    }

    /// A plain HTTP box on loopback answering `GET box` and `GET state` with `site_address`.
    fn http_box(site_address: &str) -> std::net::SocketAddr {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let state = json!({"screens": [], "siteAddress": site_address}).to_string();
        let info = serde_json::to_string(&info(&[])).unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(8) {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = if req.starts_with("GET /api/v1/box") {
                    &info
                } else {
                    &state
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        at
    }

    /// R9 A2-3: a box's site address is taken only as a bare address of another machine; a URL
    /// or this machine is dropped, so the box can't point Vesper's requests anywhere else.
    #[test]
    fn a_boxs_site_address_is_only_a_bare_address() {
        for (said, taken) in [
            ("192.0.2.57", Some("192.0.2.57")),
            (" 2001:db8::7 ", Some("2001:db8::7")),
            ("http://127.0.0.1:5550/api/v1/recording/stop?", None),
            ("https://192.0.2.57:5557", None),
            ("192.0.2.57:5557", None),
            ("127.0.0.1", None),
            ("::1", None),
            ("::ffff:127.0.0.1", None),
            ("0.0.0.0", None),
            ("255.255.255.255", None),
            ("224.0.0.1", None),
            ("lobby.local", None),
            ("", None),
        ] {
            assert_eq!(box_site_address(said).as_deref(), taken, "{said}");
            let at = http_box(said);
            let link = TcpLink::to(at);
            let c = VesperClient {
                over: &link,
                base: "",
                token: "t",
                tls: None,
                info: None,
            };
            let st = c.state().expect("read");
            assert_eq!(st.site_address.as_deref(), taken, "{said}");
        }
    }

    fn info(caps: &[BoxCapability]) -> BoxInfo {
        BoxInfo {
            product: mosaic_box::PRODUCT.into(),
            version: "0.1.0".into(),
            api: 1,
            capabilities: caps.to_vec(),
            fingerprint: Some("fp".into()),
            machine: "m".into(),
        }
    }

    /// D3: settings go to a Vesper box only as far as it can take them; the rest is "update
    /// this box".
    #[test]
    fn a_vesper_box_gets_only_what_it_can_do() {
        let tile = protocol::MosaicTile {
            rows: 1,
            columns: 2,
            row: 0,
            column: 1,
            bezel_mm: [0.0, 0.0],
            screen_mm: None,
            group: Some("wall:Front".into()),
        };
        let mut s = MosaicScreenSettings {
            rotation: 90,
            tile: Some(tile.clone()),
            sound: Some(MosaicSound {
                device: "HDMI 1".into(),
                volume_db: -6.0,
                mute: false,
            }),
            ..Default::default()
        };
        let body = settings_body(2, &s);
        let basic = info(&[]);
        let (p, missing) = box_settings(&body, |c| basic.capabilities.contains(&c));
        assert_eq!(p.screen, 2);
        assert_eq!(p.rotation, Some(90));
        assert_eq!(p.fit, Some(MosaicFit::Fit));
        assert_eq!(p.fallback, Some(MosaicFallback::Logo));
        assert_eq!((p.tile.clone(), p.sound.clone()), (None, None), "not sent");
        assert_eq!(missing, vec!["sound", "video walls"]);
        let m = update_needed(Some(&basic), &missing).unwrap();
        assert!(m.starts_with("update this box"), "{m}");
        assert!(m.contains("0.1.0") && m.contains("video walls"), "{m}");

        let full = info(&[BoxCapability::Walls, BoxCapability::Audio]);
        let (p, missing) = box_settings(&body, |c| full.capabilities.contains(&c));
        assert!(missing.is_empty());
        assert_eq!(p.tile, Some(Some(tile)));
        assert_eq!(p.sound.clone().unwrap().unwrap().device, "HDMI 1");
        // Leaving a wall: `null` to a box with walls, nothing to one without.
        s.tile = None;
        s.sound = None;
        let body = settings_body(2, &s);
        let (p, _) = box_settings(&body, |c| full.capabilities.contains(&c));
        assert_eq!((p.tile, p.sound), (Some(None), Some(None)));
        let (p, missing) = box_settings(&json!({"screen": 2, "wall": null}), |_| false);
        assert!(missing.is_empty());
        assert_eq!(
            p,
            BoxSettings {
                screen: 2,
                ..Default::default()
            }
        );
        // A mode, and back to the preferred one.
        let hd = json!({"width": 1920, "height": 1080, "refreshMhz": 60000});
        let (p, _) = box_settings(&json!({"screen": 1, "mode": hd}), |_| false);
        assert_eq!(p.mode.unwrap().unwrap().width, 1920);
        let (p, _) = box_settings(&json!({"screen": 1, "mode": null}), |_| false);
        assert_eq!(p.mode, Some(None));
        // Only the fields sent.
        let (p, _) = box_settings(&json!({"screen": 1, "wall": null}), |_| true);
        assert_eq!((p.fit, p.rotation, p.fallback), (None, None, None));
    }

    /// D3: a box's screen reads in Mosaic's terms, so the poll compares it the
    /// same way (its `mode` too).
    #[test]
    fn a_boxs_screen_reads_in_mosaics_terms() {
        let hd = DisplayMode {
            width: 1920,
            height: 1080,
            refresh_mhz: 60000,
        };
        let mut settings = mosaic_box::BoxScreenSettings {
            mode: Some(hd),
            ..Default::default()
        };
        settings.mosaic.fallback = MosaicFallback::Black;
        let b = mosaic_box::BoxScreen {
            connector: "HDMI-A-1".into(),
            number: 1,
            name: "Example Monitor".into(),
            connected: true,
            modes: vec![hd],
            current_mode: Some(hd),
            feed: Some("STUDIO (Program)".into()),
            settings,
            status: MosaicScreenStatus::Showing,
            problem: None,
            test_pattern: false,
            stats: None,
            sync: None,
            power: None,
        };
        let sc = vesper_screen(&b);
        assert_eq!((sc.width, sc.height), (Some(1920), Some(1080)));
        assert_eq!(sc.connected, Some(true));
        assert_eq!(sc.feed, "STUDIO (Program)");
        let has = sc.settings.unwrap();
        let s = MosaicScreenSettings {
            fallback: MosaicFallback::Black,
            ..Default::default()
        };
        let mut want = settings_body(1, &s);
        assert!(!settings_lost(&want, &has));
        want["mode"] = json!(hd);
        assert!(!settings_lost(&want, &has));
        want["mode"] = Value::Null;
        assert!(settings_lost(&want, &has), "another mode");
    }
}
