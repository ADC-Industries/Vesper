//! Vesper Mosaic Display on this machine, for the Launcher's report
//! (`LauncherReport.mosaicDisplay`): its `GET box` on loopback (plain HTTP on
//! `127.0.0.1:5558`), so the site's server knows the box's fingerprint, port and
//! version (`docs/MOSAIC-DISPLAY-PLAN.md`, "Finding a box").

use protocol::LauncherMosaicDisplay;
use protocol::mosaic_box::{API_BASE, BoxInfo, HTTPS_PORT, PRODUCT};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// The product's name in the Launcher.
pub const PRODUCT_ID: &str = PRODUCT;

/// Its systemd unit (Linux).
pub const UNIT: &str = "vesper-mosaic-display.service";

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
    fn the_health_check_is_the_boxs_loopback_api() {
        assert_eq!(
            HEALTH_URL,
            format!("http://127.0.0.1:{LOOPBACK_PORT}{API_BASE}box")
        );
        assert_eq!(UNIT, format!("{PRODUCT_ID}.service"));
    }

    #[test]
    fn nothing_listening_is_none() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        assert!(probe_at(addr).is_none());
    }
}
