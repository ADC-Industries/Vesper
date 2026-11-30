//! Vesper Mosaic Display on this machine, for the Launcher's report
//! (`LauncherReport.mosaicDisplay`): its `GET box` on loopback (plain HTTP on
//! `127.0.0.1:5558`), so the site's server knows the box's fingerprint, port and
//! version (`docs/MOSAIC-DISPLAY-PLAN.md`, "Finding a box"); and what the display box role
//! needs of it on Windows (its scheduled task, the machine ID handed to it).

use protocol::LauncherMosaicDisplay;
use protocol::mosaic_box::{API_BASE, BoxInfo, HTTPS_PORT, PRODUCT};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// The product's name in the Launcher.
pub const PRODUCT_ID: &str = PRODUCT;

/// Its systemd unit (Linux).
pub const UNIT: &str = "vesper-mosaic-display.service";

/// Its scheduled task (Windows: at the display account's logon, in its session; its installer
/// registers it).
pub const TASK: &str = "Vesper Mosaic Display";

/// The box's state folder's subfolder for the Launcher (Windows): made by the box's installer
/// (`vesper-mosaic-display-task.ps1`) for SYSTEM and Administrators alone, the display account
/// may only read it (`vesper_mosaic_display::LAUNCHER_DIR`).
pub const LAUNCHER_DIR: &str = "launcher";

/// The copy of the Launcher's machine ID in the box's state folder, in [`LAUNCHER_DIR`]
/// (Windows: the box runs as the display account, which can't read the Launcher's own state
/// folder; the box reads this file, `vesper_mosaic_display::LAUNCHER_MACHINE_ID_COPY`).
pub const MACHINE_ID_COPY: &str = "launcher-machine-id";

/// Writes the machine ID `id` for the box into its state folder `state_dir`
/// ([`LAUNCHER_DIR`]/[`MACHINE_ID_COPY`]), unless it is there already: whether it was written
/// (a running box then still has the ID it started with). Atomic: a box starting meanwhile
/// reads the old ID or the new one.
///
/// The Launcher runs as SYSTEM and the display account can write in the state folder (R11
/// B3-6), so: the folder is never made here (its installer makes it, for SYSTEM alone), a
/// folder that is a link or junction is refused, and the new file has a name no one can
/// guess, made new (never an existing file or link), not followed if it is a link.
pub fn write_machine_id_copy(state_dir: &std::path::Path, id: &str) -> std::io::Result<bool> {
    use std::io::{Error, ErrorKind};
    let dir = state_dir.join(LAUNCHER_DIR);
    for d in [state_dir, dir.as_path()] {
        let m = std::fs::symlink_metadata(d).map_err(|e| {
            Error::new(
                e.kind(),
                format!(
                    "{}: {e} (Vesper Mosaic Display's installer makes it: update Vesper Mosaic                      Display or run its installer again)",
                    d.display()
                ),
            )
        })?;
        if is_link(&m) || !m.is_dir() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "{} isn't a plain folder (a link?): nothing is written through it; run                      Vesper Mosaic Display's installer again",
                    d.display()
                ),
            ));
        }
    }
    let path = dir.join(MACHINE_ID_COPY);
    if std::fs::read_to_string(&path).is_ok_and(|s| s.trim() == id) {
        return Ok(false);
    }
    let tmp = dir.join(format!(
        "{MACHINE_ID_COPY}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: a link put there is opened itself, not followed.
        open.custom_flags(0x0020_0000);
    }
    let written = open
        .open(&tmp)
        .and_then(|mut f| f.write_all(id.as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map(|()| true)
}

/// Whether `m` is a link, or (Windows) any reparse point such as a junction.
fn is_link(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.file_type().is_symlink()
}

/// Its health check: `GET box` on loopback.
pub const HEALTH_URL: &str = "http://127.0.0.1:5558/api/v1/box";

/// How long the box may take to answer.
const TIMEOUT: Duration = Duration::from_millis(500);

/// The box's `GET box` at `addr` (its loopback API, `127.0.0.1:5558`), as the
/// report carries it (`None`: it doesn't answer). `fingerprint` is `None` until the box is in
/// a site.
pub fn probe_at(addr: SocketAddr) -> Option<LauncherMosaicDisplay> {
    parse(&get(addr, "box")?)
}

/// What is wrong with the box as a whole, as its loopback `GET state` says (`warning`: no IDN
/// Node and why, another program's Node, not in a site, …); `None` when it doesn't answer or
/// says nothing is wrong.
pub fn warning_at(addr: SocketAddr) -> Option<String> {
    parse_warning(&get(addr, "state")?)
}

/// The sites the box's IDN Node remembers and its latest site notice, as its loopback
/// `GET state` says (`None`: it doesn't answer).
pub fn sites_at(addr: SocketAddr) -> Option<IdnSites> {
    parse_sites(&get(addr, "state")?)
}

/// A machine's IDN Node's remembered sites (one active) and latest site notice.
pub type IdnSites = (Vec<protocol::IdnSite>, Option<protocol::IdnSiteNotice>);

/// An HTTP answer to `GET state`: its `sites` and `siteNotice` (absent: none, or an older box).
fn parse_sites(raw: &[u8]) -> Option<IdnSites> {
    let state: serde_json::Value = serde_json::from_slice(body_of(raw)?).ok()?;
    let sites = state
        .get("sites")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let notice = state
        .get("siteNotice")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    Some((sites, notice))
}

/// Whether the box's active site is this one: the site whose id is `site_id` (what its server
/// says in `GET /api/v1/server`), or whose server is at `host` (by its server as set,
/// `HOST:PORT`). `None` when the box says nothing about its sites (an older box, or none).
///
/// The id counts first: the box may know the site's server under another address than the
/// Launcher (an old IP, or the one a site search found, while the Launcher has its name), and
/// the box matches its remembered sites by their last address too, which it doesn't report
/// (R12 B3-2).
pub fn active_site_is(
    sites: &[protocol::IdnSite],
    host: &str,
    site_id: Option<&str>,
) -> Option<bool> {
    if sites.is_empty() {
        return None;
    }
    let site_id = site_id.map(str::trim).filter(|i| !i.is_empty());
    let host_of = |s: &str| {
        let s = s.trim();
        let h = match s.rsplit_once(':') {
            Some((h, p)) if (!h.contains(':') || h.ends_with(']')) && p.parse::<u16>().is_ok() => h,
            _ => s,
        };
        h.trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase()
    };
    let want = host_of(host);
    Some(
        sites
            .iter()
            .filter(|s| s.active && s.joined)
            .any(|s| {
                let same_id = matches!((site_id, s.id.as_deref()), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b.trim()));
                same_id || host_of(&s.server) == want
            }),
    )
}

/// The box's warning when its IDN Node runs in another program (it is that Node's client), so
/// it can't join the site through its own Node (R10 B3-4).
pub fn another_node(warning: &str) -> bool {
    warning.starts_with("another IDN Node runs")
}

/// The reason in the box's warning when it should host the machine's IDN Node but has none
/// (`no IDN Node: <reason>`; R10 B6-1).
pub fn hosting_failed(warning: &str) -> Option<&str> {
    warning
        .strip_prefix("no IDN Node: ")
        .map(str::trim)
        .filter(|r| !r.is_empty())
}

/// `GET <path>` on the box's loopback API: the raw answer.
fn get(addr: SocketAddr, path: &str) -> Option<Vec<u8>> {
    let mut s = TcpStream::connect_timeout(&addr, TIMEOUT).ok()?;
    s.set_read_timeout(Some(TIMEOUT)).ok()?;
    s.set_write_timeout(Some(TIMEOUT)).ok()?;
    let req =
        format!("GET {API_BASE}{path} HTTP/1.0\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).ok()?;
    let mut raw = Vec::new();
    s.take(256 << 10).read_to_end(&mut raw).ok()?;
    Some(raw)
}

/// The body of a `200` answer.
fn body_of(raw: &[u8]) -> Option<&[u8]> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    (head.split_whitespace().nth(1) == Some("200")).then(|| &raw[end + 4..])
}

/// An HTTP answer to `GET state` (`BoxState`): its `warning`.
fn parse_warning(raw: &[u8]) -> Option<String> {
    // Only the warning is read (the screens may carry more than this version knows).
    let state: serde_json::Value = serde_json::from_slice(body_of(raw)?).ok()?;
    let w = state.get("warning")?.as_str()?.trim();
    (!w.is_empty()).then(|| w.to_string())
}

/// An HTTP answer to `GET box` as the report's entry.
fn parse(raw: &[u8]) -> Option<LauncherMosaicDisplay> {
    let info: BoxInfo = serde_json::from_slice(body_of(raw)?).ok()?;
    (info.product == PRODUCT).then_some(LauncherMosaicDisplay {
        fingerprint: info.fingerprint,
        port: HTTPS_PORT,
        version: info.version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::mosaic_box::LOOPBACK_PORT;

    #[test]
    fn reads_the_boxs_answer() {
        let body = r#"{"product":"vesper-mosaic-display","version":"0.1.0","api":1,"capabilities":[],"fingerprint":"fp-1","machine":"m-1"}"#;
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let d = parse(raw.as_bytes()).unwrap();
        assert_eq!(d.fingerprint.as_deref(), Some("fp-1"));
        assert_eq!((d.port, d.version.as_str()), (HTTPS_PORT, "0.1.0"));
        assert!(parse(b"HTTP/1.1 503 Busy\r\n\r\n{}").is_none());
        let other = raw.replace("vesper-mosaic-display", "something-else");
        assert!(parse(other.as_bytes()).is_none());
    }

    #[test]
    fn reads_the_boxs_warning() {
        let answer = |body: &str| {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        };
        let w = parse_warning(
            answer(r#"{"screens":[],"warning":"no IDN Node: the IDN Node couldn't start in this program (port taken)"}"#)
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(
            hosting_failed(&w),
            Some("the IDN Node couldn't start in this program (port taken)")
        );
        assert!(!another_node(&w));
        let w = parse_warning(
            answer(r#"{"screens":[],"warning":"another IDN Node runs on this machine: the box can't check site tokens"}"#)
                .as_bytes(),
        )
        .unwrap();
        assert!(another_node(&w));
        assert_eq!(hosting_failed(&w), None);
        assert_eq!(parse_warning(answer(r#"{"screens":[]}"#).as_bytes()), None);
        assert_eq!(parse_warning(b"HTTP/1.1 404 No\r\n\r\n{}"), None);
    }

    #[test]
    fn reads_the_boxs_remembered_sites() {
        let ok = b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"screens\":[],\"sites\":[{\"name\":\"Main Campus\",\"server\":\"192.0.2.10:5959\",\"active\":true,\"found\":true,\"joined\":true},{\"name\":\"Chapel\",\"server\":\"chapel.example:5959\",\"active\":false,\"found\":false,\"joined\":true}],\"siteNotice\":{\"kind\":\"switched\",\"site\":\"Main Campus\",\"auto\":true,\"text\":\"\",\"at\":1}}";
        let (sites, notice) = parse_sites(ok).unwrap();
        assert_eq!(sites.len(), 2);
        assert!(notice.unwrap().auto);
        assert_eq!(active_site_is(&sites, "192.0.2.10", None), Some(true));
        assert_eq!(active_site_is(&sites, "chapel.example", None), Some(false));
        assert_eq!(
            active_site_is(&sites, "Chapel.example:5959", None),
            Some(false)
        );
        // An older box says nothing about its sites.
        let old = b"HTTP/1.0 200 OK\r\n\r\n{\"screens\":[]}";
        let (sites, notice) = parse_sites(old).unwrap();
        assert!(sites.is_empty() && notice.is_none());
        assert_eq!(active_site_is(&sites, "192.0.2.10", None), None);
        assert!(parse_sites(b"HTTP/1.0 500 Oops\r\n\r\n{}").is_none());
    }

    #[test]
    fn the_boxs_active_site_is_matched_by_its_id_under_any_address() {
        // The box set this site at an old address; the Launcher knows its server by name.
        let site = |id: Option<&str>, server: &str, active: bool| protocol::IdnSite {
            name: "Main Campus".into(),
            id: id.map(str::to_string),
            server: server.into(),
            active,
            found: true,
            joined: true,
            ..Default::default()
        };
        let sites = vec![
            site(Some("0123456789ABCDEF"), "192.0.2.20:5959", true),
            site(Some("fedcba9876543210"), "chapel.example:5959", false),
        ];
        // By the id its server reports: in this site, whatever address it was set with.
        assert_eq!(
            active_site_is(&sites, "main-server.example", Some("0123456789abcdef")),
            Some(true)
        );
        // Another site's id, and no address that matches: not in this site.
        assert_eq!(
            active_site_is(&sites, "chapel.example", Some("fedcba9876543210")),
            Some(false)
        );
        // A server that reports no id: its address as before.
        assert_eq!(active_site_is(&sites, "192.0.2.20", None), Some(true));
        assert_eq!(
            active_site_is(&sites, "main-server.example", None),
            Some(false)
        );
        // A site the box is still waiting to join (no id yet) isn't taken for this one.
        let waiting = vec![protocol::IdnSite {
            joined: false,
            ..site(None, "192.0.2.20:5959", true)
        }];
        assert_eq!(
            active_site_is(&waiting, "main-server.example", Some("0123456789abcdef")),
            Some(false)
        );
    }

    #[test]
    fn the_health_check_is_the_boxs_loopback_api() {
        assert_eq!(
            HEALTH_URL,
            format!("http://127.0.0.1:{LOOPBACK_PORT}{API_BASE}box")
        );
        assert_eq!(UNIT, format!("{PRODUCT_ID}.service"));
    }

    #[test]
    fn the_machine_id_is_copied_for_the_box_once() {
        let dir = std::env::temp_dir().join(format!("vesper-mid-{}", uuid::Uuid::new_v4()));
        let sub = dir.join(LAUNCHER_DIR);
        // The installer makes the folder: never made here.
        let e = write_machine_id_copy(&dir, "m-1").unwrap_err();
        assert!(e.to_string().contains("installer"), "{e}");
        assert!(!dir.exists());
        std::fs::create_dir_all(&sub).unwrap();
        assert!(write_machine_id_copy(&dir, "m-1").unwrap(), "written");
        assert!(
            !write_machine_id_copy(&dir, "m-1").unwrap(),
            "already there"
        );
        assert!(write_machine_id_copy(&dir, "m-2").unwrap(), "changed");
        assert_eq!(
            std::fs::read_to_string(sub.join(MACHINE_ID_COPY)).unwrap(),
            "m-2"
        );
        let names: Vec<_> = std::fs::read_dir(&sub)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [MACHINE_ID_COPY], "no temporary file left");
        // The names the box reads.
        assert_eq!(
            (LAUNCHER_DIR, MACHINE_ID_COPY),
            ("launcher", "launcher-machine-id")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The state folder, or its folder for the Launcher, swapped for a link by the display
    /// account: nothing is written through it (R11 B3-6).
    #[cfg(unix)]
    #[test]
    fn the_machine_id_is_never_written_through_a_link() {
        let root = std::env::temp_dir().join(format!("vesper-mid-{}", uuid::Uuid::new_v4()));
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join(LAUNCHER_DIR)).unwrap();
        // The state folder is a link.
        let state = root.join("state");
        std::os::unix::fs::symlink(&elsewhere, &state).unwrap();
        let e = write_machine_id_copy(&state, "m-1").unwrap_err();
        assert!(e.to_string().contains("isn't a plain folder"), "{e}");
        // Its folder for the Launcher is a link.
        std::fs::remove_file(&state).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::os::unix::fs::symlink(elsewhere.join(LAUNCHER_DIR), state.join(LAUNCHER_DIR)).unwrap();
        let e = write_machine_id_copy(&state, "m-1").unwrap_err();
        assert!(e.to_string().contains("isn't a plain folder"), "{e}");
        assert_eq!(
            std::fs::read_dir(elsewhere.join(LAUNCHER_DIR))
                .unwrap()
                .count(),
            0,
            "nothing written where the link points"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_listening_is_none() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        assert!(probe_at(addr).is_none());
    }
}
