//! # Vesper client
//!
//! Vesper's shared Rust client for a site's Vesper server, used by the Vesper Launcher (its
//! pairing, the update channel, the PC's app keys it holds) and meant for Oriel's native side
//! and Vesper Mosaic Display:
//!
//! - [`pairing`]: `POST /api/v1/pair` and waiting for an admin's approval, answers in words for
//!   people;
//! - [`Client`]: a typed REST client over the `protocol` types, with the bearer key and a
//!   session's token (`X-Vesper-Session`); errors mapped from the server's `ErrorResponse`
//!   ([`ClientError`]);
//! - [`keys`]: the stored site keys ([`SiteKeys`]: a Launcher's own key and the PC's app keys
//!   it holds, one per app) and private JSON files;
//! - [`http`]: the minimal blocking HTTP/1.0 client underneath (plain `http://` on the LAN).
//!
//! Every call blocks: from async code, run it in `spawn_blocking`.
//!
//! ```no_run
//! use vesper_client::{Client, pairing::{self, PairAnswer}};
//! use std::time::{Duration, Instant};
//!
//! let server = Client::new("http://192.0.2.10:5555");
//! let req = protocol::PairRequest {
//!     code: None,
//!     client_name: "Booth PC".into(),
//!     browser: None,
//!     launcher: None,
//!     app_keys: None,
//! };
//! let answer = match pairing::pair(&server, &req) {
//!     PairAnswer::Waiting(p) => {
//!         let until = Instant::now() + Duration::from_secs(600);
//!         pairing::wait(&server, &p, Duration::from_secs(2), until, &mut |_| true)
//!     }
//!     a => a,
//! };
//! if let PairAnswer::Paired(r) = answer {
//!     let site = server.with_key(r.token).site()?;
//!     println!("paired with {}", site.name);
//! }
//! # Ok::<(), vesper_client::ClientError>(())
//! ```

#![warn(missing_docs)]

mod client;
mod error;
pub mod http;
pub mod keys;
pub mod pairing;

pub use client::{Client, DEFAULT_TIMEOUT, ServerIdentity};
pub use error::ClientError;
pub use keys::SiteKeys;

#[cfg(test)]
mod tests {
    //! The pairing flow and the REST client against a fake site's server.

    use super::*;
    use pairing::PairAnswer;
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// A fake server: `answer(method, path, headers, body)` → `(status line, body)`; the
    /// requests it was asked, as `METHOD path`.
    fn fake(
        answer: impl Fn(&str, &str, &str, &str) -> (&'static str, String) + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let asked2 = asked.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, mut body) = loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break (String::from_utf8_lossy(&buf).into_owned(), Vec::new());
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&buf[..i]).into_owned(),
                            buf[i + 4..].to_vec(),
                        );
                    }
                };
                let len: usize = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())?
                    })
                    .unwrap_or(0);
                while body.len() < len {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                let mut w = head.split_whitespace();
                let (method, path) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
                asked2.lock().unwrap().push(format!("{method} {path}"));
                let (status, answer) = answer(method, path, &head, &String::from_utf8_lossy(&body));
                let _ = write!(
                    s,
                    "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        (format!("http://{addr}"), asked)
    }

    #[test]
    fn a_pairing_waits_for_its_approval() {
        let polls = Arc::new(Mutex::new(0));
        let polls2 = polls.clone();
        let (url, asked) = fake(move |method, path, _, body| match (method, path) {
            ("POST", "/api/v1/pair") => {
                let req: protocol::PairRequest = serde_json::from_str(body).unwrap();
                assert_eq!(req.launcher.as_deref(), Some("m-1"));
                assert_eq!(req.app_keys, Some(false));
                (
                    "202 Accepted",
                    r#"{"pairingId":"p-1","expiresInSeconds":600,"checkCode":"305718"}"#.into(),
                )
            }
            ("GET", "/api/v1/pair/p-1") => {
                let mut n = polls2.lock().unwrap();
                *n += 1;
                if *n < 3 {
                    (
                        "202 Accepted",
                        r#"{"pairingId":"p-1","expiresInSeconds":590}"#.into(),
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"token":"idn1.t","clientId":"k-1","pcId":"m-1","role":"operator"}"#
                            .into(),
                    )
                }
            }
            _ => ("404 Not Found", "{}".into()),
        });
        let c = Client::new(&url);
        let req = protocol::PairRequest {
            code: None,
            client_name: "Lobby Box".into(),
            browser: None,
            launcher: Some("m-1".into()),
            app_keys: Some(false),
        };
        let PairAnswer::Waiting(p) = pairing::pair(&c, &req) else {
            panic!("waiting")
        };
        assert_eq!(p.check_code.as_deref(), Some("305718"));
        let mut heard = 0;
        let a = pairing::wait(
            &c,
            &p,
            Duration::from_millis(10),
            Instant::now() + Duration::from_secs(10),
            &mut |_| {
                heard += 1;
                true
            },
        );
        let PairAnswer::Paired(r) = a else {
            panic!("paired: {a:?}")
        };
        assert_eq!((r.token.as_str(), r.client_id.as_str()), ("idn1.t", "k-1"));
        assert_eq!(r.role, Some(protocol::PcRole::Operator));
        assert!(r.app_keys.is_empty());
        assert_eq!(heard, 3);
        assert_eq!(asked.lock().unwrap().len(), 4);
    }

    #[test]
    fn a_wait_stopped_or_out_of_time_takes_the_pairing_back() {
        let (url, asked) = fake(|method, path, _, _| match (method, path) {
            ("GET", "/api/v1/pair/p-2") => (
                "202 Accepted",
                r#"{"pairingId":"p-2","expiresInSeconds":600}"#.into(),
            ),
            ("DELETE", "/api/v1/pair/p-2") => ("204 No Content", String::new()),
            ("GET", "/api/v1/pair/p-3") => (
                "403 Forbidden",
                r#"{"error":{"code":"forbidden","message":"not this one"}}"#.into(),
            ),
            _ => ("404 Not Found", "{}".into()),
        });
        let c = Client::new(&url);
        let p: protocol::PairPending =
            serde_json::from_str(r#"{"pairingId":"p-2","expiresInSeconds":600}"#).unwrap();
        let a = pairing::wait(
            &c,
            &p,
            Duration::from_millis(5),
            Instant::now() + Duration::from_secs(10),
            &mut |_| false,
        );
        assert!(
            matches!(a, PairAnswer::No(ref m) if m.contains("stopped")),
            "{a:?}"
        );
        let a = pairing::wait(
            &c,
            &p,
            Duration::from_millis(5),
            Instant::now(),
            &mut |_| true,
        );
        assert!(
            matches!(a, PairAnswer::No(ref m) if m.contains("in time")),
            "{a:?}"
        );
        assert_eq!(
            asked.lock().unwrap().as_slice(),
            ["DELETE /api/v1/pair/p-2", "DELETE /api/v1/pair/p-2"]
        );
        // Denied while waiting: the admin's reason.
        let a = pairing::status(&c, "p-3").unwrap();
        assert_eq!(a, PairAnswer::No("refused: not this one".into()));
        // A server that doesn't answer.
        let gone = Client::new("http://127.0.0.1:9").with_timeout(Duration::from_secs(1));
        assert!(pairing::status(&gone, "p-2").is_none());
        let a = pairing::pair(
            &gone,
            &protocol::PairRequest {
                code: Some("123456".into()),
                client_name: "x".into(),
                browser: None,
                launcher: None,
                app_keys: None,
            },
        );
        assert!(
            matches!(a, PairAnswer::No(ref m) if m.contains("can't be reached")),
            "{a:?}"
        );
    }

    #[test]
    fn rest_calls_carry_the_key_and_map_errors() {
        let (url, _) = fake(|method, path, head, _| {
            let authed = head.contains("Authorization: Bearer idn1.k");
            let session = head.contains("X-Vesper-Session: s-1");
            match (method, path) {
                ("GET", "/api/v1/server") => (
                    "200 OK",
                    r#"{"id":"srv-1","name":"Main Server","version":"0.5.0","protocolVersion":1,"capabilities":[],"auth":"unpaired","siteId":"0123456789abcdef"}"#.into(),
                ),
                ("GET", "/api/v1/site/pairing-code") if authed && session => (
                    "200 OK",
                    r#"{"code":"482913","role":"admin","kind":"rolling","expiresInSeconds":540}"#.into(),
                ),
                ("POST", "/api/v1/updates/launchers/m-1/app-key/transept") if authed => (
                    "201 Created",
                    r#"{"token":"idn1.o2","keyId":"k-o2"}"#.into(),
                ),
                ("PUT", "/api/v1/site/admin-password") => ("204 No Content", String::new()),
                ("GET", "/api/v1/site") => ("200 OK", "[]".into()),
                _ => (
                    "401 Unauthorized",
                    r#"{"error":{"code":"unauthorized","message":"this key was revoked"}}"#.into(),
                ),
            }
        });
        let c = Client::new(&url);
        let s = c.server().unwrap();
        assert_eq!(
            (s.id.as_str(), s.name.as_str(), s.site_id.as_deref()),
            ("srv-1", "Main Server", Some("0123456789abcdef"))
        );
        let e = c.pairing_code().unwrap_err();
        assert!(e.is_unauthorized());
        assert_eq!(e.message(), "this key was revoked");
        let k = c.clone().with_key("idn1.k");
        assert!(k.pairing_code().is_err(), "no session");
        let code = k
            .clone()
            .with_session(Some("s-1".into()))
            .pairing_code()
            .unwrap();
        assert_eq!(
            (code.code.as_str(), code.role),
            ("482913", protocol::PcRole::Admin)
        );
        assert_eq!(
            k.app_key("m-1", protocol::PcApp::Transept).unwrap().key_id,
            "k-o2"
        );
        c.set_admin_password(&protocol::SetAdminPassword {
            current: None,
            password: "correct horse".into(),
        })
        .unwrap();
        assert!(matches!(c.site().unwrap_err(), ClientError::Unexpected(_)));
    }

    #[test]
    fn a_package_is_uploaded_from_its_file_with_progress() {
        let (url, asked) = fake(|method, path, head, body| match (method, path) {
            ("POST", "/api/v1/codex/package-imports") => {
                assert!(head.contains("Authorization: Bearer k-1"), "{head}");
                assert!(
                    head.contains("Content-Type: application/octet-stream"),
                    "{head}"
                );
                // (A stopped upload's request comes without its body.)
                if body != "made-up package bytes" {
                    return (
                        "400 Bad Request",
                        r#"{"error":{"code":"badRequest","message":"cut short"}}"#.into(),
                    );
                }
                (
                    "201 Created",
                    r#"{"id":"u-1","manifest":{"format":"vesper-package","version":1,"kind":"collection","createdAt":"2026-01-01T00:00:00Z","source":{"id":"00000000-0000-0000-0000-000000000007","name":"Made-up"},"documents":[],"media":[]},"mediaBytes":0,"items":[]}"#.into(),
                )
            }
            ("POST", "/api/v1/codex/media/have") => {
                let req: protocol::MediaHave = serde_json::from_str(body).unwrap();
                assert_eq!(req.sha256s.len(), 2);
                ("200 OK", format!(r#"{{"have":["{}"]}}"#, req.sha256s[0]))
            }
            _ => (
                "404 Not Found",
                r#"{"error":{"code":"notFound","message":"no"}}"#.into(),
            ),
        });
        let dir = std::env::temp_dir().join(format!("vesper-client-upload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("p.vespercollection");
        std::fs::write(&f, b"made-up package bytes").unwrap();
        let c = Client::new(url).with_key("k-1");
        let mut seen = Vec::new();
        let p = c
            .upload_package(&f, &mut |sent, size| {
                seen.push((sent, size));
                true
            })
            .unwrap();
        assert_eq!(p.id, "u-1");
        assert_eq!(seen.first(), Some(&(0, 21)));
        assert_eq!(seen.last(), Some(&(21, 21)));
        // Stopped by its progress: no request answered.
        let e = c.upload_package(&f, &mut |_, _| false).unwrap_err();
        assert!(e.to_string().contains("stopped"), "{e}");
        let h = c.media_have(vec!["a".repeat(64), "b".repeat(64)]).unwrap();
        assert_eq!(h.have, ["a".repeat(64)]);
        assert!(
            asked
                .lock()
                .unwrap()
                .contains(&"POST /api/v1/codex/package-imports".to_string())
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
