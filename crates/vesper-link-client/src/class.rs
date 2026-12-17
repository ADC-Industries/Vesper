//! Which of IDN's three stream classes a proxied request's bytes are sent in
//! (`idn_link::stream::Class`: realtime "media, control" before normal before bulk "files"),
//! from its method, path and headers ([`class_of`]), so on a slow uplink a file upload can't
//! starve the live sockets. On a fast link (the LAN) the classes cost nothing: nothing waits.
//!
//! **Realtime**: a WebSocket upgrade (`Upgrade: websocket`) to one of the server's live
//! sockets, each of which carries something late is as bad as lost:
//!
//! | Socket (under `/api/v1`) | Carries | Why realtime |
//! |---|---|---|
//! | `/ws` | the show's live state, the operator's commands and their results, slide previews | control: a Go / Next must never wait behind a file |
//! | `/cantor/meters` | Cantor's level meters, about 20 frames a second | live meters: a late frame is a wrong reading |
//! | `/cantor/headphones` | the desk's headphone bus as PCM chunks (or, `?format=idn`, where to receive it) | live audio: a late chunk is a dropout |
//! | `/cantor/talkback` | the talkback mic's PCM, up to the server | live audio |
//! | `/transept/video` | Transept's preview pictures (H.264 / JPEG) and its stream messages | live media: the director cuts on what it shows |
//! | `/transept/sound/monitor` | Transept's sound monitor as PCM chunks | live audio |
//!
//! Any other WebSocket (none today) is normal.
//!
//! **Bulk**: a request whose method and path move a file (the server's router: Codex media
//! chunks and blobs, media files, Codex packages and exports, PowerPoint imports, update
//! packages, logs; see [`BULK`]), or any request whose `Content-Length` is above
//! [`BULK_LENGTH`].
//!
//! **Normal**: everything else (the API's calls, thumbnails, lists, settings).
//!
//! **Per request, on one stream.** Opening a link stream waits for the Site Manager's answer
//! (IDN: `open_stream` gives "the stream once the Site Manager answered"; idn-link.md §L.9.3,
//! bytes flow "from `ST_OK` on"), a network round trip on a slow link. So the proxy keeps an
//! app's keep-alive connection on one stream, opened in its first request's class, and moves
//! the stream to each later request's class as that request starts (IDN's
//! `LinkStream::set_class`, "sends this side's bytes in `class` from now on"; [`Requests`]
//! finds where each request starts). The server does the same for its answers
//! (`vesper_server::link_api`). Heads end where hyper ends them (the first empty line, CRLF
//! or bare LF; empty lines before a request skipped). A chunked request body ends the
//! tracking: the connection keeps the class it has. So does a WebSocket upgrade the server
//! switched (`101`, seen in its answer: [`Requests::answer`]); one it refused leaves the
//! connection normal, never realtime.

pub use idn_link::stream::Class;

/// A request with a body longer than this is bulk, whatever its path.
pub const BULK_LENGTH: u64 = 1 << 20;

/// The longest request head looked for: a longer one (it never is) ends the tracking.
pub const HEAD_MAX: usize = 16 * 1024;

/// The live sockets opened realtime (paths under `/api/v1`, see the module's table).
pub const REALTIME_SOCKETS: &[&str] = &[
    "/ws",
    "/cantor/meters",
    "/cantor/headphones",
    "/cantor/talkback",
    "/transept/video",
    "/transept/sound/monitor",
];

/// The file transfers opened bulk: method and path under `/api/v1`, `*` one segment.
pub const BULK: &[(&str, &str)] = &[
    // A Codex media upload's chunks (Oriel's imports, Transept's library).
    ("PUT", "/codex/uploads/*"),
    // A Codex media file down.
    ("GET", "/codex/blobs/*"),
    // A show's media file down.
    ("GET", "/media/*/file"),
    // The Codex exported (the answer is the export file) and an export file up.
    ("POST", "/codex/export"),
    ("POST", "/codex/export/imports"),
    // Codex packages: one down, one up.
    ("GET", "/codex/packages/*/file"),
    ("POST", "/codex/package-imports"),
    // A PowerPoint file up.
    ("POST", "/codex/imports/pptx"),
    // Update packages (Vesper's releases): one up, one down.
    ("POST", "/updates/packages"),
    ("GET", "/updates/packages/*/file"),
    // Logs down: the server's, a device's.
    ("GET", "/server/log/download"),
    ("GET", "/site/devices/*/logs/*/*"),
];

/// The class of a connection whose first request is `method` `target` (its path, a query
/// allowed) with `headers` (names in any case).
pub fn class_of(method: &str, target: &str, headers: &[(&str, &str)]) -> Class {
    // Absolute-form (`http://host/path`): its path.
    let target = match target.split_once("://") {
        Some((_, rest)) if !target.starts_with('/') => rest.find('/').map_or("/", |i| &rest[i..]),
        _ => target,
    };
    let path = target.split(['?', '#']).next().unwrap_or_default();
    let Some(path) = path.strip_prefix(protocol::API_PREFIX) else {
        return Class::Normal;
    };
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    if header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        return if REALTIME_SOCKETS.contains(&path) {
            Class::Realtime
        } else {
            Class::Normal
        };
    }
    if BULK
        .iter()
        .any(|(m, p)| method.eq_ignore_ascii_case(m) && matches(p, path))
    {
        return Class::Bulk;
    }
    if content_length(headers).is_some_and(|l| l.is_ok_and(|l| l > BULK_LENGTH)) {
        return Class::Bulk;
    }
    Class::Normal
}

/// Whether `path` is `pattern`'s (`*`: one non-empty segment).
fn matches(pattern: &str, path: &str) -> bool {
    let mut p = pattern.split('/');
    let mut q = path.split('/');
    loop {
        match (p.next(), q.next()) {
            (None, None) => return true,
            (Some("*"), Some(s)) if !s.is_empty() => {}
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

/// A request's head as read off the start of a connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Head<'a> {
    /// `GET`, `PUT`, …
    pub method: &'a str,
    /// Its path and query (or, absolute-form, its whole URL).
    pub target: &'a str,
    /// Its headers, as sent.
    pub headers: Vec<(&'a str, &'a str)>,
}

/// Where the first request's head ends in `buf` (just past its empty line), if it has: at
/// the first empty line, `\r\n` or a bare `\n`, as hyper (httparse) ends it.
pub fn head_end(buf: &[u8]) -> Option<usize> {
    head_end_from(buf, 0)
}

/// [`head_end`], looking only at line ends from `from` on (what was looked at before had
/// none): a head that comes a byte at a time is scanned once, not again at each byte.
fn head_end_from(buf: &[u8], from: usize) -> Option<usize> {
    (from.max(1)..buf.len())
        .filter(|&i| buf[i] == b'\n')
        .find(|&i| buf[i - 1] == b'\n' || (i >= 2 && buf[i - 1] == b'\r' && buf[i - 2] == b'\n'))
        .map(|i| i + 1)
}

/// Whether `buf` (a connection's first bytes) may still be the start of an HTTP request: a
/// method (capital letters) so far, then a space. Anything else isn't waited on.
pub fn may_be_head(buf: &[u8]) -> bool {
    let method = buf.iter().take_while(|b| b.is_ascii_uppercase()).count();
    method > 0 && (method == buf.len() || buf[method] == b' ')
}

/// The head at the start of `buf` (which holds it whole, [`head_end`]); `None`: not HTTP.
pub fn parse_head(buf: &[u8]) -> Option<Head<'_>> {
    let text = std::str::from_utf8(&buf[..head_end(buf)?]).ok()?;
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let mut first = lines.next()?.split(' ');
    let method = first.next().filter(|m| !m.is_empty())?;
    // Origin-form (`/path`), or absolute-form (`http://host/path`), as hyper takes them.
    let target = first
        .next()
        .filter(|t| t.starts_with('/') || t.starts_with("http://") || t.starts_with("https://"))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim(), v.trim()))
        .collect();
    Some(Head {
        method,
        target,
        headers,
    })
}

/// A head's body length from its `Content-Length` headers, as hyper reads them: several
/// headers, or a comma list, of one value are that value. `None`: none; `Some(Err)`: not a
/// length (not digits, or values that differ): hyper refuses the request.
pub fn content_length(headers: &[(&str, &str)]) -> Option<Result<u64, ()>> {
    let mut len = None;
    for (_, v) in headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))
    {
        for part in v.split(',').map(str::trim) {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Some(Err(()));
            }
            let Ok(n) = part.parse::<u64>() else {
                return Some(Err(()));
            };
            if len.is_some_and(|l| l != n) {
                return Some(Err(()));
            }
            len = Some(n);
        }
    }
    len.map(Ok)
}

/// Where each request on an app's connection starts, from the bytes the app sends (heads,
/// and bodies by their `Content-Length`), and the class of the request they belong to.
///
/// A WebSocket upgrade's request keeps its class only if the server switches (`101`, seen in
/// the answer's first bytes, [`Requests::answer`]): refused, the connection is normal from
/// then on (no longer tracked), so a refused upgrade can't leave later requests realtime.
#[derive(Debug)]
pub struct Requests {
    state: State,
    head: Vec<u8>,
    class: Class,
    /// A head has been whole (or the tracking ended).
    begun: bool,
    /// Heads read so far.
    heads: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    /// A request's head, so far in `head`.
    Head,
    /// This many bytes of a request's body still to come.
    Body(u64),
    /// An upgrade asked: the answer's first bytes so far (whether it is `101`).
    Upgrading(Vec<u8>),
    /// No longer tracked (a WebSocket, a chunked body, bytes that aren't HTTP).
    Raw,
}

impl Default for Requests {
    fn default() -> Self {
        Requests {
            state: State::Head,
            head: Vec::new(),
            class: Class::Normal,
            begun: false,
            heads: 0,
        }
    }
}

impl Requests {
    /// The class of the request the bytes taken so far end in (normal before any).
    pub fn class(&self) -> Class {
        self.class
    }

    /// Whether the first request's head is whole yet (or the tracking ended without one).
    pub fn started(&self) -> bool {
        self.begun || self.state == State::Raw
    }

    /// Takes the next bytes the app sent.
    pub fn feed(&mut self, mut buf: &[u8]) {
        while !buf.is_empty() {
            match &self.state {
                State::Raw => return,
                State::Upgrading(_) => {
                    // The app goes on before the server answered its upgrade: not a
                    // WebSocket yet, so nothing realtime.
                    self.class = Class::Normal;
                    self.state = State::Raw;
                    return;
                }
                State::Body(n) => {
                    let n = *n;
                    let k = n.min(buf.len() as u64);
                    buf = &buf[k as usize..];
                    self.state = if n == k {
                        State::Head
                    } else {
                        State::Body(n - k)
                    };
                }
                State::Head => {
                    if self.head.is_empty() {
                        // Empty lines before a request are skipped (RFC 9112 §2.2; hyper does).
                        let skip = buf
                            .iter()
                            .take_while(|b| matches!(b, b'\r' | b'\n'))
                            .count();
                        buf = &buf[skip..];
                        if buf.is_empty() {
                            return;
                        }
                    }
                    let before = self.head.len();
                    self.head.extend_from_slice(buf);
                    let Some(end) = head_end_from(&self.head, before.saturating_sub(2)) else {
                        if self.head.len() > HEAD_MAX || !may_be_head(&self.head) {
                            self.state = State::Raw;
                            self.head = Vec::new();
                        }
                        return;
                    };
                    buf = &buf[end - before..];
                    self.begun = true;
                    self.state = self.started_one(end);
                    self.head.clear();
                }
            }
        }
    }

    /// Takes the next bytes the server answered (only an upgrade's answer is looked at).
    pub fn answer(&mut self, buf: &[u8]) {
        let State::Upgrading(seen) = &mut self.state else {
            return;
        };
        seen.extend_from_slice(&buf[..buf.len().min(16)]);
        // `HTTP/1.1 101 …`
        if seen.len() < 12 && !seen.contains(&b'\n') {
            return;
        }
        if !(seen.starts_with(b"HTTP/1.") && seen.get(8..12) == Some(&b" 101"[..])) {
            self.class = Class::Normal;
        }
        self.state = State::Raw;
    }

    /// A whole head is at the start of `head`: its class, and what follows it.
    fn started_one(&mut self, end: usize) -> State {
        let Some(h) = parse_head(&self.head[..end]) else {
            return State::Raw;
        };
        self.heads += 1;
        self.class = class_of(h.method, h.target, &h.headers);
        let header = |name: &str| {
            h.headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| *v)
        };
        if header("transfer-encoding").is_some() {
            return State::Raw;
        }
        if header("upgrade").is_some() {
            return State::Upgrading(Vec::new());
        }
        match content_length(&h.headers) {
            None | Some(Ok(0)) => State::Head,
            Some(Ok(n)) => State::Body(n),
            Some(Err(())) => State::Raw,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WS: &[(&str, &str)] = &[("Connection", "Upgrade"), ("Upgrade", "websocket")];

    /// Method, target, headers, the class wanted.
    type Row = (
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
        Class,
    );

    #[test]
    fn the_servers_routes_by_class() {
        use Class::{Bulk, Normal, Realtime};
        let table: &[Row] = &[
            // The live sockets.
            ("GET", "/api/v1/ws?protocolVersion=1&token=k", WS, Realtime),
            ("GET", "/api/v1/ws?stream=events", WS, Realtime),
            ("GET", "/api/v1/cantor/meters?token=k", WS, Realtime),
            ("GET", "/api/v1/cantor/headphones?token=k", WS, Realtime),
            ("GET", "/api/v1/cantor/talkback", WS, Realtime),
            ("GET", "/api/v1/transept/video", WS, Realtime),
            ("GET", "/api/v1/transept/sound/monitor", WS, Realtime),
            (
                "GET",
                "/api/v1/cantor/meters",
                &[("connection", "upgrade"), ("UPGRADE", "WebSocket")],
                Realtime,
            ),
            // Their paths without the upgrade, and an unknown socket: normal.
            ("GET", "/api/v1/cantor/meters", &[], Normal),
            ("GET", "/api/v1/somewhere", WS, Normal),
            // File transfers.
            ("PUT", "/api/v1/codex/uploads/0f3c", &[], Bulk),
            ("GET", "/api/v1/codex/blobs/ab12.mp4", &[], Bulk),
            ("GET", "/api/v1/media/m1/file", &[], Bulk),
            ("POST", "/api/v1/codex/export", &[], Bulk),
            ("POST", "/api/v1/codex/export/imports", &[], Bulk),
            ("GET", "/api/v1/codex/packages/p1/file", &[], Bulk),
            ("POST", "/api/v1/codex/package-imports", &[], Bulk),
            ("POST", "/api/v1/codex/imports/pptx", &[], Bulk),
            ("POST", "/api/v1/updates/packages?file=x.zip", &[], Bulk),
            ("GET", "/api/v1/updates/packages/u1/file", &[], Bulk),
            ("GET", "/api/v1/server/log/download", &[], Bulk),
            ("GET", "/api/v1/site/devices/fp/logs/s1/node.log", &[], Bulk),
            // A large body anywhere.
            (
                "POST",
                "/api/v1/presentations",
                &[("Content-Length", "1048577")],
                Bulk,
            ),
            // The rest: normal.
            (
                "POST",
                "/api/v1/presentations",
                &[("content-length", "1048576")],
                Normal,
            ),
            ("GET", "/api/v1/server", &[], Normal),
            ("GET", "/api/v1/state", &[], Normal),
            (
                "POST",
                "/api/v1/codex/uploads",
                &[("Content-Length", "80")],
                Normal,
            ),
            ("GET", "/api/v1/codex/uploads/0f3c", &[], Normal),
            ("DELETE", "/api/v1/codex/uploads/0f3c", &[], Normal),
            ("POST", "/api/v1/codex/uploads/0f3c/finish", &[], Normal),
            ("GET", "/api/v1/codex/blobs/ab12.mp4/thumbnail", &[], Normal),
            ("GET", "/api/v1/media/m1/thumbnail", &[], Normal),
            ("GET", "/api/v1/codex/export/settings", &[], Normal),
            ("GET", "/api/v1/updates/packages", &[], Normal),
            ("DELETE", "/api/v1/updates/packages/u1", &[], Normal),
            ("POST", "/api/v1/cantor/mixes", &[], Normal),
            ("GET", "/api/v1/codex/blobs/", &[], Normal),
            ("GET", "/elsewhere/media/m1/file", &[], Normal),
        ];
        for (method, target, headers, want) in table {
            assert_eq!(
                class_of(method, target, headers),
                *want,
                "{method} {target} {headers:?}"
            );
        }
    }

    #[test]
    fn a_head_is_read() {
        let raw = b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nHost: x\r\nconnection: keep-alive\r\nContent-Length: 5\r\n\r\nhello";
        let end = head_end(raw).unwrap();
        assert_eq!(&raw[end..], b"hello");
        let h = parse_head(raw).unwrap();
        assert_eq!(h.method, "PUT");
        assert_eq!(h.target, "/api/v1/codex/uploads/7");
        assert_eq!(h.headers[2], ("Content-Length", "5"));
        assert_eq!(class_of(h.method, h.target, &h.headers), Class::Bulk);
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\r\n"), None);
        // Bare LF line ends, as hyper takes them.
        assert_eq!(head_end(b"GET / HTTP/1.1\nHost: x\n\nrest"), Some(24));
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\r\n\nrest"), Some(26));
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\n\r\nrest"), Some(26));
        let h = parse_head(b"GET /api/v1/media/m/file HTTP/1.1\nHost: x\n\n").unwrap();
        assert_eq!(h.headers, [("Host", "x")]);
        assert_eq!(class_of(h.method, h.target, &h.headers), Class::Bulk);
        // Absolute-form: its path.
        assert_eq!(
            class_of("GET", "http://h:1/api/v1/media/m/file", &[]),
            Class::Bulk
        );
        // Content-Length as hyper reads it.
        assert_eq!(content_length(&[("content-length", "5, 5")]), Some(Ok(5)));
        assert_eq!(
            content_length(&[("Content-Length", "5"), ("content-length", "5")]),
            Some(Ok(5))
        );
        assert_eq!(
            content_length(&[("Content-Length", "5"), ("content-length", "6")]),
            Some(Err(()))
        );
        assert_eq!(content_length(&[("Content-Length", "+5")]), Some(Err(())));
        assert_eq!(content_length(&[("Content-Type", "x")]), None);
        assert!(may_be_head(b"GE"));
        assert!(may_be_head(b"GET /api"));
        assert!(!may_be_head(b"again"));
        assert!(!may_be_head(b""));
        assert_eq!(parse_head(b"\x16\x03\x01 tls\r\n\r\n"), None);
        assert_eq!(parse_head(b"GET / HTTP/1.1\r\n\r\n").unwrap().headers, []);
    }

    #[test]
    fn each_request_on_a_kept_connection_is_found_in_any_pieces() {
        let call = b"GET /api/v1/state HTTP/1.1\r\nHost: x\r\n\r\n".to_vec();
        let mut upload =
            b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\n"
                .to_vec();
        // A body that looks like a head is still a body.
        upload.extend_from_slice(b"GET /\r\n\r\n");
        let all = [call.clone(), upload, call].concat();
        // (Pieces smaller than a request: the proxy reads what the app sent so far, and an
        // app sends its next request only after the answer, so a read holds one request.)
        for piece in [1, 3, 7, 64] {
            let mut r = Requests::default();
            assert!(!r.started());
            let mut seen = Vec::new();
            for p in all.chunks(piece) {
                r.feed(p);
                if seen.last() != Some(&r.class()) {
                    seen.push(r.class());
                }
            }
            assert!(r.started());
            assert_eq!(
                seen,
                [Class::Normal, Class::Bulk, Class::Normal],
                "pieces of {piece}"
            );
            assert_eq!(r.state, State::Head, "pieces of {piece}");
        }
        // A WebSocket ends the tracking once the server switched: its frames are never read
        // as requests.
        let mut r = Requests::default();
        r.feed(b"GET /api/v1/cantor/meters HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        assert_eq!(r.class(), Class::Realtime);
        r.answer(b"HTTP/1.1 101 Switching Protocols\r\n");
        r.feed(b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\n\r\n");
        assert_eq!((r.class(), &r.state), (Class::Realtime, &State::Raw));
        // Refused (a wrong key): normal from then on, never realtime.
        let mut r = Requests::default();
        r.feed(b"GET /api/v1/cantor/headphones HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        r.answer(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 2\r\n\r\n{}");
        r.feed(b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc");
        assert_eq!((r.class(), &r.state), (Class::Normal, &State::Raw));
        // The answer in pieces; the app going on before any answer: normal too.
        let mut r = Requests::default();
        r.feed(b"GET /api/v1/ws HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        r.answer(b"HTTP/1.");
        assert_eq!(r.class(), Class::Realtime);
        r.answer(b"1 101 Switching");
        assert_eq!((r.class(), &r.state), (Class::Realtime, &State::Raw));
        let mut r = Requests::default();
        r.feed(b"GET /api/v1/ws HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        r.feed(b"GET /api/v1/state HTTP/1.1\r\n\r\n");
        assert_eq!((r.class(), &r.state), (Class::Normal, &State::Raw));
        // A chunked body too; bytes that aren't HTTP start nothing.
        let mut r = Requests::default();
        r.feed(b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n");
        assert_eq!((r.class(), &r.state), (Class::Bulk, &State::Raw));
        let mut r = Requests::default();
        r.feed(b"again");
        assert!(r.started());
        assert_eq!((r.class(), &r.state), (Class::Normal, &State::Raw));
    }
}

#[cfg(test)]
#[path = "class_fuzz.rs"]
mod fuzz;
