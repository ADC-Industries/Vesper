//! The PC's Oriel key from the Vesper Launcher on this machine (its local API on loopback,
//! `127.0.0.1:5556`): `GET /launcher/v1/oriel-key` hands it over (`protocol::OrielKeyHandoff`),
//! `POST /launcher/v1/oriel-key/reissue` asks the site for a fresh one after the site refused
//! it. That API refuses requests a browser makes for a web page, so Oriel asks from here, not
//! from its webview: a plain HTTP/1.1 request over loopback, without `Origin` or `Referer`,
//! addressed to `127.0.0.1`, with `Content-Type: application/json` on the `POST`.
//!
//! `Ok(None)`: the Launcher answered `404` (this PC isn't in a site, or has no Oriel key).
//! `Err`: no Launcher answered, or it answered something else (the frontend treats it as "no
//! key from the Launcher" and pairs as before).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use protocol::OrielKeyHandoff;

/// The Launcher's local API.
pub const LAUNCHER_API: &str = "127.0.0.1:5556";

/// The handoff route.
const ORIEL_KEY: &str = "/launcher/v1/oriel-key";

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

/// The PC's Oriel key from the Launcher at `addr`: handed over, or (`reissue`) made afresh.
pub fn oriel_key(addr: SocketAddr, reissue: bool) -> Result<Option<OrielKeyHandoff>, String> {
    let answer = if reissue {
        // The Launcher asks the site's server for it: give it time.
        request(
            addr,
            "POST",
            &format!("{ORIEL_KEY}/reissue"),
            Some("{}"),
            Duration::from_secs(20),
        )?
    } else {
        request(addr, "GET", ORIEL_KEY, None, Duration::from_secs(5))?
    };
    match answer.status {
        200 | 201 => serde_json::from_slice(&answer.body)
            .map(Some)
            .map_err(|e| format!("the Vesper Launcher's key isn't readable: {e}")),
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

/// The Launcher's address on this machine.
fn launcher_addr() -> SocketAddr {
    LAUNCHER_API.parse().expect("a socket address")
}

/// The PC's Oriel key as this machine's Launcher hands it over (`None`: it has none).
#[tauri::command]
pub async fn launcher_oriel_key() -> Result<Option<OrielKeyHandoff>, String> {
    tauri::async_runtime::spawn_blocking(|| oriel_key(launcher_addr(), false))
        .await
        .map_err(|e| e.to_string())?
}

/// A fresh Oriel key for this PC, through its Launcher (the site refused the one before).
#[tauri::command]
pub async fn launcher_oriel_key_reissue() -> Result<Option<OrielKeyHandoff>, String> {
    tauri::async_runtime::spawn_blocking(|| oriel_key(launcher_addr(), true))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    const HANDOFF: &str = r#"{"siteId":"3f9a0c12d4e5b6a7","siteName":"Grace Fellowship","serverId":"ef405d09-d621-4bc9-8846-beefcf530b86","baseUrl":"http://192.0.2.10:5555","pcId":"6d6f636b-0000-4000-8000-000000000001","key":{"token":"idn1.e30.c2ln","keyId":"k42"}}"#;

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
        let got = oriel_key(addr, false).unwrap().unwrap();
        assert_eq!(got.site_id, "3f9a0c12d4e5b6a7");
        assert_eq!(got.key.key_id, "k42");
        assert_eq!(got.base_url, "http://192.0.2.10:5555");
        let req = h.join().unwrap();
        assert!(req.starts_with("GET /launcher/v1/oriel-key HTTP/1.1\r\n"));
        assert!(req.contains(&format!("\r\nHost: 127.0.0.1:{}\r\n", addr.port())));
        let lower = req.to_ascii_lowercase();
        assert!(!lower.contains("\r\norigin:") && !lower.contains("\r\nreferer:"));
        assert!(!lower.contains("sec-fetch"));
    }

    #[test]
    fn a_reissue_is_a_json_post() {
        let (addr, h) = fake(http("201 Created", HANDOFF));
        let got = oriel_key(addr, true).unwrap().unwrap();
        assert_eq!(got.pc_id, "6d6f636b-0000-4000-8000-000000000001");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /launcher/v1/oriel-key/reissue HTTP/1.1\r\n"));
        assert!(req.contains("\r\nContent-Type: application/json\r\n"));
        assert!(req.ends_with("\r\n\r\n{}"));
    }

    #[test]
    fn no_key_no_launcher_and_other_answers() {
        let (addr, h) = fake(http(
            "404 Not Found",
            r#"{"error":{"code":"notFound","message":"not in a site"}}"#,
        ));
        assert_eq!(oriel_key(addr, false).unwrap(), None);
        h.join().unwrap();

        let (addr, h) = fake(http(
            "403 Forbidden",
            r#"{"error":{"code":"forbidden","message":"no"}}"#,
        ));
        let e = oriel_key(addr, false).unwrap_err();
        assert!(e.contains("403"), "{e}");
        h.join().unwrap();

        // Nothing listens: no Launcher on this PC.
        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(oriel_key(free, false)
            .unwrap_err()
            .contains("doesn't answer"));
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
