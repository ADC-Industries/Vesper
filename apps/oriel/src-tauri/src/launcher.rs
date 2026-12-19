//! The PC's app keys from the Vesper Launcher on this machine (its local API on loopback,
//! `127.0.0.1:5556`): `GET /launcher/v1/app-key/{app}` hands one over
//! (`protocol::AppKeyHandoff`), `POST /launcher/v1/app-key/{app}/reissue` asks the site for a
//! fresh one after the site refused it. Generic over the app (`protocol::PcApp`: `oriel`,
//! `transept`, `cantor`), so every Vesper desktop app carries the same two commands
//! (`launcher_app_key`, `launcher_app_key_reissue`, each with `{app}`). That API refuses requests a browser makes for a web page, so Oriel asks from here, not
//! from its webview: a plain HTTP/1.1 request over loopback, without `Origin` or `Referer`,
//! addressed to `127.0.0.1`, with `Content-Type: application/json` on the `POST`.
//!
//! The PC's link (`GET /launcher/v1/link`, `protocol::LauncherLink`, the command
//! `launcher_link`): the apps reach the site's server through the Launcher's local proxy on
//! loopback (all app traffic goes through IDN's link, the LAN included).
//!
//! Oriel's update waiting until Oriel is closed (Windows: its installer can't replace the
//! program of an open app): `GET /launcher/v1/products/vesper-oriel/waiting`
//! (`protocol::WaitingUpdate`, the command `launcher_waiting`) and the answer to it
//! (`POST …/waiting`, `protocol::WaitingAnswerBody`, the command `launcher_waiting_answer`):
//! Oriel asks "Vesper Oriel is open. Close it and update now?" itself (and says so, `asking`, so
//! the tray doesn't ask too); "Close and update" closes Oriel, the Launcher updates it and the
//! tray opens it again.
//!
//! `Ok(None)`: the Launcher answered `404` (this PC isn't in a site, or has no key for the app).
//! `Err`: no Launcher answered, or it answered something else (the frontend treats it as "no
//! key from the Launcher" and pairs as before).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use protocol::{
    AppKeyHandoff, LauncherLink, PcApp, WaitingAnswer, WaitingAnswerBody, WaitingUpdate,
};

/// Oriel's product on the Launcher.
const PRODUCT: &str = "vesper-oriel";

/// The Launcher's local API.
pub const LAUNCHER_API: &str = "127.0.0.1:5556";

/// The handoff route of `app`.
fn key_route(app: PcApp) -> String {
    format!("/launcher/v1/app-key/{app}")
}

/// How long to wait for the Launcher to accept the connection (it is on this machine).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);

/// The most an answer may be (a handoff is well under a kilobyte).
const MAX_ANSWER: u64 = 64 * 1024;

/// One answer: its status code and body.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    status: u16,
    body: Vec<u8>,
}

/// One HTTP/1.1 request to the Launcher at `addr` (`Connection: close`; the whole answer read).
fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> Result<Answer, String> {
    let mut s = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|e| format!("the Vesper Launcher doesn't answer on {addr}: {e}"))?;
    s.set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if let Some(b) = body {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    req.push_str("\r\n");
    if let Some(b) = body {
        req.push_str(b);
    }
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.take(MAX_ANSWER + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("the Vesper Launcher's answer: {e}"))?;
    if raw.len() as u64 > MAX_ANSWER {
        return Err("the Vesper Launcher's answer is too long".into());
    }
    parse_answer(&raw)
}

/// Splits an HTTP/1.1 answer into its status and body (`Content-Length`, chunked, or to the end).
fn parse_answer(raw: &[u8]) -> Result<Answer, String> {
    let bad = || "the Vesper Launcher's answer isn't HTTP".to_string();
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(bad)?;
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| bad())?;
    let rest = &raw[end + 4..];
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or_else(bad)?;
    let mut parts = status_line.split_whitespace();
    if !parts.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return Err(bad());
    }
    let status: u16 = parts.next().and_then(|c| c.parse().ok()).ok_or_else(bad)?;
    let mut length = None;
    let mut chunked = false;
    for l in lines {
        let Some((name, value)) = l.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = value.parse::<usize>().ok();
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().contains("chunked");
        }
    }
    let body = if chunked {
        dechunk(rest).ok_or_else(bad)?
    } else if let Some(n) = length {
        rest.get(..n).ok_or_else(bad)?.to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Answer { status, body })
}

/// A chunked body's bytes.
fn dechunk(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = raw.windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&raw[..eol]).ok()?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        raw = &raw[eol + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(raw.get(..size)?);
        raw = raw.get(size + 2..)?;
    }
}

/// The PC's key for `app` from the Launcher at `addr`: handed over, or (`reissue`) made
/// afresh.
pub fn app_key(
    addr: SocketAddr,
    app: PcApp,
    reissue: bool,
) -> Result<Option<AppKeyHandoff>, String> {
    let route = key_route(app);
    // The Launcher may ask the site's server for it (a re-issue, or a first key for an app
    // newer than the PC's join): give it time.
    let answer = if reissue {
        request(
            addr,
            "POST",
            &format!("{route}/reissue"),
            Some("{}"),
            Duration::from_secs(20),
        )?
    } else {
        request(addr, "GET", &route, None, Duration::from_secs(20))?
    };
    match answer.status {
        200 | 201 => {
            let h: AppKeyHandoff = serde_json::from_slice(&answer.body)
                .map_err(|e| format!("the Vesper Launcher's key isn't readable: {e}"))?;
            if h.app != app {
                return Err(format!(
                    "the Vesper Launcher handed over a {} key, not a {} key",
                    h.app.name(),
                    app.name()
                ));
            }
            Ok(Some(h))
        }
        404 => Ok(None),
        s => Err(format!(
            "the Vesper Launcher answered {s}: {}",
            String::from_utf8_lossy(&answer.body)
                .chars()
                .take(200)
                .collect::<String>()
        )),
    }
}

/// The PC's link and the apps' proxy from the Launcher at `addr` (`GET /launcher/v1/link`).
pub fn link(addr: SocketAddr) -> Result<LauncherLink, String> {
    let answer = request(
        addr,
        "GET",
        "/launcher/v1/link",
        None,
        Duration::from_secs(5),
    )?;
    match answer.status {
        200 => serde_json::from_slice(&answer.body)
            .map_err(|e| format!("the Vesper Launcher's link isn't readable: {e}")),
        s => Err(format!("the Vesper Launcher answered {s} for its link")),
    }
}

/// `product`'s update waiting until it is closed, from the Launcher at `addr` (`None`: none
/// waits), or after `answer` (`None`: none waits any more, its update is under way).
pub fn waiting(
    addr: SocketAddr,
    product: &str,
    answer: Option<WaitingAnswer>,
) -> Result<Option<WaitingUpdate>, String> {
    let path = format!("/launcher/v1/products/{product}/waiting");
    let a = match answer {
        Some(answer) => {
            let body =
                serde_json::to_string(&WaitingAnswerBody { answer }).map_err(|e| e.to_string())?;
            request(addr, "POST", &path, Some(&body), Duration::from_secs(5))?
        }
        None => request(addr, "GET", &path, None, Duration::from_secs(5))?,
    };
    match a.status {
        200 => serde_json::from_slice(&a.body)
            .map(Some)
            .map_err(|e| format!("the Vesper Launcher's waiting update isn't readable: {e}")),
        404 | 409 => Ok(None),
        s => Err(format!(
            "the Vesper Launcher answered {s} for the waiting update"
        )),
    }
}

/// The Launcher's address on this machine.
fn launcher_addr() -> SocketAddr {
    LAUNCHER_API.parse().expect("a socket address")
}

/// The PC's key for `app` as this machine's Launcher hands it over (`None`: it has none).
/// From the frontend: `invoke("launcher_app_key", { app: "oriel" })`.
#[tauri::command]
pub async fn launcher_app_key(app: PcApp) -> Result<Option<AppKeyHandoff>, String> {
    tauri::async_runtime::spawn_blocking(move || app_key(launcher_addr(), app, false))
        .await
        .map_err(|e| e.to_string())?
}

/// A fresh key for `app` on this PC, through its Launcher (the site refused the one before).
/// From the frontend: `invoke("launcher_app_key_reissue", { app: "oriel" })`.
#[tauri::command]
pub async fn launcher_app_key_reissue(app: PcApp) -> Result<Option<AppKeyHandoff>, String> {
    tauri::async_runtime::spawn_blocking(move || app_key(launcher_addr(), app, true))
        .await
        .map_err(|e| e.to_string())?
}

/// The PC's link to its site as this machine's Launcher keeps it: where the apps' proxy
/// is, and whether the link is up. From the frontend: `invoke("launcher_link")`.
#[tauri::command]
pub async fn launcher_link() -> Result<LauncherLink, String> {
    tauri::async_runtime::spawn_blocking(move || link(launcher_addr()))
        .await
        .map_err(|e| e.to_string())?
}

/// Oriel's update waiting until Oriel is closed (`None`: none waits). From the frontend:
/// `invoke("launcher_waiting")`.
#[tauri::command]
pub async fn launcher_waiting() -> Result<Option<WaitingUpdate>, String> {
    tauri::async_runtime::spawn_blocking(move || waiting(launcher_addr(), PRODUCT, None))
        .await
        .map_err(|e| e.to_string())?
}

/// The answer to Oriel's waiting update (`asking`: Oriel shows the question; `closeAndUpdate`:
/// Oriel then closes itself, the Launcher updates it and the tray opens it again; `later`).
/// From the frontend: `invoke("launcher_waiting_answer", { answer: "closeAndUpdate" })`.
#[tauri::command]
pub async fn launcher_waiting_answer(
    app: tauri::AppHandle,
    answer: WaitingAnswer,
) -> Result<Option<WaitingUpdate>, String> {
    let w = tauri::async_runtime::spawn_blocking(move || {
        waiting(launcher_addr(), PRODUCT, Some(answer))
    })
    .await
    .map_err(|e| e.to_string())??;
    if answer == WaitingAnswer::CloseAndUpdate && w.is_some() {
        // Closed as a person would close it (its windows' own close), after the answer is back.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            app.exit(0);
        });
    }
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    const HANDOFF: &str = r#"{"app":"oriel","siteId":"3f9a0c12d4e5b6a7","siteName":"Grace Fellowship","serverId":"ef405d09-d621-4bc9-8846-beefcf530b86","baseUrl":"http://192.0.2.10:5555","pcId":"6d6f636b-0000-4000-8000-000000000001","key":{"token":"idn1.e30.c2ln","keyId":"k42"}}"#;

    /// A fake Launcher API: answers one request with `answer`, and hands back what it got.
    fn fake(answer: String) -> (SocketAddr, thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            // Read the head, then the body its Content-Length says.
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                    if got.len() >= end + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            s.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(got).unwrap()
        });
        (addr, h)
    }

    fn http(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn the_handoff_is_asked_like_a_program_on_the_machine_not_a_web_page() {
        let (addr, h) = fake(http("200 OK", HANDOFF));
        let got = app_key(addr, PcApp::Oriel, false).unwrap().unwrap();
        assert_eq!(got.site_id, "3f9a0c12d4e5b6a7");
        assert_eq!(got.key.key_id, "k42");
        assert_eq!(got.base_url, "http://192.0.2.10:5555");
        let req = h.join().unwrap();
        assert!(req.starts_with("GET /launcher/v1/app-key/oriel HTTP/1.1\r\n"));
        assert!(req.contains(&format!("\r\nHost: 127.0.0.1:{}\r\n", addr.port())));
        let lower = req.to_ascii_lowercase();
        assert!(!lower.contains("\r\norigin:") && !lower.contains("\r\nreferer:"));
        assert!(!lower.contains("sec-fetch"));
    }

    #[test]
    fn the_waiting_update_is_read_and_answered() {
        let body = r#"{"to":"0.5.8","since":"2026-12-18T10:00:00Z","later":false,"closing":false,"asking":true}"#;
        let (addr, h) = fake(http("200 OK", body));
        let w = waiting(addr, PRODUCT, Some(WaitingAnswer::Asking))
            .unwrap()
            .unwrap();
        assert_eq!((w.to.as_str(), w.asking), ("0.5.8", true));
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /launcher/v1/products/vesper-oriel/waiting HTTP/1.1\r\n"));
        assert!(req.ends_with(r#"{"answer":"asking"}"#), "{req}");
        let (addr, h) = fake(http("404 Not Found", r#"{"error":{"code":"notWaiting"}}"#));
        assert_eq!(waiting(addr, PRODUCT, None).unwrap(), None);
        assert!(h
            .join()
            .unwrap()
            .starts_with("GET /launcher/v1/products/vesper-oriel/waiting "));
        let (addr, _h) = fake(http("409 Conflict", "{}"));
        assert_eq!(
            waiting(addr, PRODUCT, Some(WaitingAnswer::CloseAndUpdate)).unwrap(),
            None,
            "its update is under way already"
        );
    }

    #[test]
    fn a_reissue_is_a_json_post() {
        let transept = HANDOFF.replace(r#""app":"oriel""#, r#""app":"transept""#);
        let (addr, h) = fake(http("201 Created", &transept));
        let got = app_key(addr, PcApp::Transept, true).unwrap().unwrap();
        assert_eq!(got.pc_id, "6d6f636b-0000-4000-8000-000000000001");
        assert_eq!(got.app, PcApp::Transept);
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /launcher/v1/app-key/transept/reissue HTTP/1.1\r\n"));
        assert!(req.contains("\r\nContent-Type: application/json\r\n"));
        assert!(req.ends_with("\r\n\r\n{}"));
    }

    #[test]
    fn no_key_no_launcher_and_other_answers() {
        let (addr, h) = fake(http(
            "404 Not Found",
            r#"{"error":{"code":"notFound","message":"not in a site"}}"#,
        ));
        assert_eq!(app_key(addr, PcApp::Oriel, false).unwrap(), None);
        h.join().unwrap();

        let (addr, h) = fake(http(
            "403 Forbidden",
            r#"{"error":{"code":"forbidden","message":"no"}}"#,
        ));
        let e = app_key(addr, PcApp::Oriel, false).unwrap_err();
        assert!(e.contains("403"), "{e}");
        h.join().unwrap();

        // Nothing listens: no Launcher on this PC.
        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        // Another app's key handed over by mistake: refused.
        let (addr, h) = fake(http("200 OK", HANDOFF));
        let e = app_key(addr, PcApp::Transept, false).unwrap_err();
        assert!(e.contains("not a Transept key"), "{e}");
        h.join().unwrap();

        assert!(app_key(free, PcApp::Oriel, false)
            .unwrap_err()
            .contains("doesn't answer"));
    }

    #[test]
    fn the_link_is_asked_for_its_proxy() {
        let (addr, h) = fake(http(
            "200 OK",
            r#"{"proxy":"http://127.0.0.1:5559","enrolled":true,"connected":true,"transport":"quic","site":"Example Church","serverId":"ef405d09-d621-4bc9-8846-beefcf530b86","pairAgain":false}"#,
        ));
        let l = link(addr).unwrap();
        assert_eq!(l.proxy.as_deref(), Some("http://127.0.0.1:5559"));
        assert!(l.connected && !l.pair_again);
        assert_eq!(l.site.as_deref(), Some("Example Church"));
        assert!(h
            .join()
            .unwrap()
            .starts_with("GET /launcher/v1/link HTTP/1.1\r\n"));
        let (addr, h) = fake(http(
            "404 Not Found",
            r#"{"error":{"code":"notFound","message":"no"}}"#,
        ));
        assert!(link(addr).unwrap_err().contains("404"));
        h.join().unwrap();
    }

    #[test]
    fn answers_are_read_with_a_length_chunked_or_to_the_end() {
        let chunked = format!(
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            HANDOFF.len(),
            HANDOFF
        );
        let a = parse_answer(chunked.as_bytes()).unwrap();
        assert_eq!((a.status, a.body.as_slice()), (200, HANDOFF.as_bytes()));
        let plain = format!("HTTP/1.1 404 Not Found\r\n\r\n{HANDOFF}");
        assert_eq!(parse_answer(plain.as_bytes()).unwrap().status, 404);
        assert!(parse_answer(b"garbage").is_err());
        assert!(parse_answer(b"SSH-2.0 hello\r\n\r\n").is_err());
        // A Content-Length longer than what came.
        assert!(parse_answer(b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\n{}").is_err());
    }
}
