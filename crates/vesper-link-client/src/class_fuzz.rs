//! Random splits of valid and malformed request streams through [`Requests`], against a
//! reference built from the stream's own layout and against an httparse-based framer shaped
//! like hyper's (what the server really parses). Bug run 4 (X3): bare-LF heads, empty lines
//! between requests and Content-Length lists split as hyper splits them. The big runs are
//! ignored (`cargo nextest run -p vesper-link-client --run-ignored all fuzz`).
use super::*;
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// One generated request: its bytes, where its head ends (relative), its class, and whether
/// the tracking must stop after it (upgrade / chunked).
struct Req {
    bytes: Vec<u8>,
    head_len: usize,
    class: Class,
    last: bool,
}

const TRICKY_BODY: &[u8] = b"GET /api/v1/cantor/meters HTTP/1.1\r\nUpgrade: websocket\r\n\r\n";

fn gen_req(r: &mut Rng, allow_last: bool) -> Req {
    let host = if r.below(2) == 0 {
        "Host: x\r\n"
    } else {
        "host:x\r\n"
    };
    let kind = r.below(if allow_last { 9 } else { 7 });
    let (head, body, class, last): (String, Vec<u8>, Class, bool) = match kind {
        0 => (
            format!("GET /api/v1/state HTTP/1.1\r\n{host}\r\n"),
            vec![],
            Class::Normal,
            false,
        ),
        1 => {
            let n = r.below(300) + 1;
            let mut body = r.bytes(n);
            if r.below(2) == 0 {
                body.extend_from_slice(TRICKY_BODY);
            }
            let cl = if r.below(2) == 0 {
                "Content-Length"
            } else {
                "content-LENGTH"
            };
            (
                format!(
                    "PUT /api/v1/codex/uploads/a{n} HTTP/1.1\r\n{host}{cl}:  {} \r\n\r\n",
                    body.len()
                ),
                body,
                Class::Bulk,
                false,
            )
        }
        2 => (
            format!("POST /api/v1/cantor/mixes HTTP/1.1\r\n{host}Content-Length: 0\r\n\r\n"),
            vec![],
            Class::Normal,
            false,
        ),
        3 => {
            let body = b"{\"a\":1}\r\n\r\n".to_vec();
            (
                format!(
                    "POST /api/v1/presentations HTTP/1.1\r\n{host}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                ),
                body,
                Class::Normal,
                false,
            )
        }
        4 => (
            format!("HEAD /api/v1/media/m1/file HTTP/1.1\r\n{host}\r\n"),
            vec![],
            Class::Normal,
            false,
        ),
        5 => (
            format!("GET /api/v1/media/m1/file?x=1 HTTP/1.1\r\n{host}Range: bytes=0-\r\n\r\n"),
            vec![],
            Class::Bulk,
            false,
        ),
        6 => {
            // A large body anywhere is bulk (rare: costs 1 MiB).
            if r.below(40) == 0 {
                let n = (BULK_LENGTH + 1) as usize;
                (
                    format!(
                        "POST /api/v1/presentations HTTP/1.1\r\n{host}Content-Length: {n}\r\n\r\n"
                    ),
                    vec![b'x'; n],
                    Class::Bulk,
                    false,
                )
            } else {
                let body = b"abc".to_vec();
                (
                    format!(
                        "PUT /api/v1/settings HTTP/1.1\r\n{host}Expect: 100-continue\r\nContent-Length: 3\r\n\r\n"
                    ),
                    body,
                    Class::Normal,
                    false,
                )
            }
        }
        7 => (
            format!(
                "GET /api/v1/cantor/headphones?token=k HTTP/1.1\r\n{host}Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n"
            ),
            // (The handshake: nothing more is sent before the server's answer.)
            vec![],
            Class::Realtime,
            true,
        ),
        _ => (
            format!(
                "PUT /api/v1/codex/uploads/c HTTP/1.1\r\n{host}Transfer-Encoding: chunked\r\n\r\n"
            ),
            b"5\r\nhello\r\n0\r\n\r\nGET /api/v1/state HTTP/1.1\r\n\r\n".to_vec(),
            Class::Bulk,
            true,
        ),
    };
    // Bare LF line ends (hyper takes them), and empty lines before the request (skipped).
    let mut head = if r.below(4) == 0 {
        head.replace("\r\n", "\n")
    } else {
        head
    };
    match r.below(6) {
        0 => head.insert_str(0, "\r\n"),
        1 => head.insert_str(0, "\n\r\n"),
        _ => {}
    }
    let head_len = head.len();
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(&body);
    Req {
        bytes,
        head_len,
        class,
        last,
    }
}

/// A stream and, per request, (absolute head end, class).
fn gen_stream(r: &mut Rng) -> (Vec<u8>, Vec<(usize, Class)>) {
    let n = r.below(6) + 1;
    let mut all = Vec::new();
    let mut marks = Vec::new();
    for i in 0..n {
        let q = gen_req(r, i == n - 1);
        marks.push((all.len() + q.head_len, q.class));
        all.extend_from_slice(&q.bytes);
        if q.last {
            break;
        }
    }
    (all, marks)
}

fn expected_at(marks: &[(usize, Class)], consumed: usize) -> Class {
    marks
        .iter()
        .rev()
        .find(|(e, _)| *e <= consumed)
        .map_or(Class::Normal, |(_, c)| *c)
}

/// Random cut points (sorted, unique) over `len`.
fn random_cuts(r: &mut Rng, len: usize) -> Vec<usize> {
    let k = r.below(8);
    let mut cuts: Vec<usize> = (0..k).map(|_| r.below(len.max(1))).collect();
    cuts.push(len);
    cuts.sort();
    cuts.dedup();
    cuts
}

fn check_split(all: &[u8], marks: &[(usize, Class)], cuts: &[usize]) -> Result<(), String> {
    let mut q = Requests::default();
    let mut at = 0;
    for &c in cuts {
        if c <= at {
            continue;
        }
        q.feed(&all[at..c]);
        at = c;
        let want = expected_at(marks, at);
        if q.class() != want {
            return Err(format!(
                "after {at} bytes (cuts {cuts:?}): class {:?}, want {want:?}",
                q.class()
            ));
        }
        if q.started() != (at >= marks[0].0) {
            return Err(format!("after {at} bytes: started {}", q.started()));
        }
        if q.head.len() > HEAD_MAX + all.len() {
            return Err("head grew".into());
        }
    }
    Ok(())
}

#[test]
fn valid_streams_in_any_pieces() {
    valid_streams(200);
}

#[test]
#[ignore = "the big run (about 20 s)"]
fn valid_streams_in_any_pieces_big() {
    valid_streams(3000);
}

fn valid_streams(streams: usize) {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let t = Instant::now();
    let mut runs = 0usize;
    for s in 0..streams {
        let (all, marks) = gen_stream(&mut r);
        // Every two-piece split (small streams only), every one-byte piece, random cuts.
        if all.len() < 2000 {
            for cut in 1..all.len() {
                check_split(&all, &marks, &[cut, all.len()]).unwrap_or_else(|e| {
                    panic!("stream {s} {:?}: {e}", String::from_utf8_lossy(&all))
                });
                runs += 1;
            }
            let ones: Vec<usize> = (1..=all.len()).collect();
            check_split(&all, &marks, &ones).unwrap_or_else(|e| panic!("stream {s}: {e}"));
        }
        for _ in 0..20 {
            let cuts = random_cuts(&mut r, all.len());
            check_split(&all, &marks, &cuts).unwrap_or_else(|e| panic!("stream {s}: {e}"));
            runs += 1;
        }
    }
    eprintln!(
        "valid: {streams} streams, {runs} splits in {:?}",
        t.elapsed()
    );
}

/// What hyper (httparse + its Content-Length rules) frames: (head end, class) per request,
/// until a request it would refuse, an upgrade or a chunked body.
fn reference(all: &[u8]) -> (Vec<(usize, Class)>, &'static str) {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        if at >= all.len() {
            return (out, "end");
        }
        let mut hs = [httparse::EMPTY_HEADER; 64];
        let mut req = httparse::Request::new(&mut hs);
        let n = match req.parse(&all[at..]) {
            Ok(httparse::Status::Complete(n)) => n,
            Ok(httparse::Status::Partial) => return (out, "partial"),
            Err(_) => return (out, "refused"),
        };
        let headers: Vec<(&str, &str)> = req
            .headers
            .iter()
            .filter_map(|h| Some((h.name, std::str::from_utf8(h.value).ok()?.trim())))
            .collect();
        let class = class_of(req.method.unwrap(), req.path.unwrap(), &headers);
        at += n;
        out.push((at, class));
        if headers.iter().any(|(k, _)| {
            k.eq_ignore_ascii_case("transfer-encoding") || k.eq_ignore_ascii_case("upgrade")
        }) {
            return (out, "raw");
        }
        let mut len: Option<u64> = None;
        for (k, v) in &headers {
            if !k.eq_ignore_ascii_case("content-length") {
                continue;
            }
            for part in v.split(',') {
                let p = part.trim();
                if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                    return (out, "refused");
                }
                let Ok(x) = p.parse::<u64>() else {
                    return (out, "refused");
                };
                if len.is_some_and(|l| l != x) {
                    return (out, "refused");
                }
                len = Some(x);
            }
        }
        at = at.saturating_add(len.unwrap_or(0) as usize);
    }
}

/// Ours, byte by byte: (head end, class) each time a head is read, and whether it went raw.
fn ours(all: &[u8]) -> (Vec<(usize, Class)>, bool) {
    let mut q = Requests::default();
    let mut out = Vec::new();
    for i in 0..all.len() {
        let heads = q.heads;
        q.feed(&all[i..i + 1]);
        if q.heads > heads {
            out.push((i + 1, q.class()));
        }
        if q.state == State::Raw {
            return (out, true);
        }
    }
    (out, false)
}

/// Mutations a client (or a crafted request) might send.
fn mutate(r: &mut Rng, s: &str) -> String {
    let m = r.below(19);
    match m {
        0 => format!("\r\n{s}"),                                     // leading CRLF
        1 => s.replace("\r\n", "\n"),                                // LF-only
        2 => s.replacen("Content-Length: ", "Content-Length: +", 1), // "+n"
        3 => s.replacen("Content-Length: 5", "Content-Length: 5, 5", 1), // list
        4 => s.replacen(
            "Content-Length: 5",
            "Content-Length: 5\r\nContent-Length: 6",
            1,
        ),
        5 => s.replacen("Content-Length: 5", "Content-Length : 5", 1), // space before colon
        6 => s.replacen("Content-Length: 5", "Content-Length: 05", 1),
        7 => s.replacen("Host: x", "Host: x\r\n continued", 1), // obs-fold
        8 => s.replacen("GET /api", "GET  /api", 1),            // two spaces
        9 => s.replacen("Content-Length: 5", "Content-Length:\t5", 1),
        10 => s.replacen("Host: x", "Host: x\r\nX-Junk", 1), // header with no colon
        11 => s.replacen(
            "Content-Length: 5",
            "Content-Length: 18446744073709551616",
            1,
        ),
        12 => s.replacen("Host: x\r\n\r\n", "Host: x\r\n\n", 1), // mixed end
        13 => s.replacen("GET /api/v1/state", "GET http://h/api/v1/media/m1/file", 1),
        14 => s.replacen(
            "Content-Length: 5",
            "Content-Length: 5\r\nTransfer-Encoding: identity",
            1,
        ),
        15 => s.replacen("Host: x", "Host: \u{e9}x", 1),
        // Empty lines between requests (CRLF, bare LF, several): skipped, as hyper skips them.
        16 => s.replacen("helloGET ", "hello\r\nGET ", 1),
        17 => s.replacen(
            "\r\n\r\nGET /api/v1/media",
            "\r\n\r\n\n\r\n\r\nGET /api/v1/media",
            1,
        ),
        // A bare-LF head between CRLF ones.
        _ => s.replacen(
            "GET /api/v1/state HTTP/1.1\r\nHost: x\r\n\r\n",
            "GET /api/v1/state HTTP/1.1\nHost: x\n\n",
            1,
        ),
    }
}

#[test]
fn heads_split_where_hyper_splits_them() {
    let base = "PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhelloGET /api/v1/state HTTP/1.1\r\nHost: x\r\n\r\nGET /api/v1/media/m1/file HTTP/1.1\r\nHost: x\r\n\r\n";
    let mut r = Rng(42);
    let mut seen = std::collections::BTreeMap::<String, String>::new();
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for _ in 0..4000 {
        let mut s = base.to_string();
        for _ in 0..r.below(3) + 1 {
            s = mutate(&mut r, &s);
        }
        let (want, why) = reference(s.as_bytes());
        let (got, raw) = ours(s.as_bytes());
        // Compare the common prefix of request starts; then who stopped first.
        let common = want.len().min(got.len());
        let kind = if want[..common] != got[..common] {
            Some("DESYNC (both read requests, different boundaries/classes)")
        } else if got.len() > want.len() && why == "refused" {
            Some("ours reads on past what hyper refuses (harmless: hyper closes)")
        } else if got.len() < want.len() {
            Some(if raw {
                "ours stops tracking early (later requests keep a stale class)"
            } else {
                "ours never finds a head hyper reads"
            })
        } else if got.len() > want.len() {
            Some("ours finds more heads than hyper")
        } else {
            None
        };
        if let Some(k) = kind {
            *counts.entry(k).or_default() += 1;
            seen.entry(k.to_string()).or_insert_with(|| {
                format!("{s:?}\n    hyper: {want:?} ({why})\n    ours:  {got:?} raw={raw}")
            });
        }
    }
    eprintln!("against hyper: 4000 mutated streams, differences {counts:?}");
    for (k, v) in &seen {
        eprintln!("diff: {k}\n  e.g. {v}");
    }
    // Only where hyper refuses a request (and closes) may ours read on.
    seen.remove("ours reads on past what hyper refuses (harmless: hyper closes)");
    assert!(seen.is_empty(), "{seen:#?}");
}

#[test]
fn garbage_never_panics_loops_or_grows() {
    garbage(2000);
}

#[test]
#[ignore = "the big run (about 10 s)"]
fn garbage_never_panics_loops_or_grows_big() {
    garbage(20_000);
}

fn garbage(streams: usize) {
    let mut r = Rng(7);
    let t = Instant::now();
    let mut max_head = 0;
    for _ in 0..streams {
        let mut q = Requests::default();
        // Mostly-valid prefix, then garbage of capitals, spaces, CR/LF and digits.
        let alphabet = b"GETPUT /:\r\n0123456789Content-Length";
        let n = r.below(40_000);
        let mut bytes = Vec::with_capacity(n);
        for _ in 0..n {
            bytes.push(if r.below(3) == 0 {
                r.next() as u8
            } else {
                alphabet[r.below(alphabet.len())]
            });
        }
        let mut at = 0;
        while at < bytes.len() {
            let k = (r.below(9000) + 1).min(bytes.len() - at);
            q.feed(&bytes[at..at + k]);
            max_head = max_head.max(q.head.len());
            assert!(q.head.len() <= HEAD_MAX + 9000, "head {}", q.head.len());
            at += k;
        }
    }
    eprintln!(
        "garbage: {streams} streams in {:?}, max head buffered {max_head}",
        t.elapsed()
    );
}

#[test]
fn a_long_head_one_byte_at_a_time() {
    // A head just under HEAD_MAX dripped one byte at a time: each byte scanned once.
    let mut head = b"GET /api/v1/state HTTP/1.1\r\nX: ".to_vec();
    head.resize(HEAD_MAX - 10, b'a');
    head.extend_from_slice(b"\r\n\r\n");
    let t = Instant::now();
    let mut q = Requests::default();
    for b in &head {
        q.feed(std::slice::from_ref(b));
    }
    eprintln!(
        "drip: {} bytes one at a time took {:?}",
        head.len(),
        t.elapsed()
    );
    assert_eq!((q.heads, &q.state), (1, &State::Head));
}

#[test]
fn the_cases_bug_run_4_found() {
    // X3-1: a bare-LF head starts the connection (the proxy forwards it at once).
    let mut q = Requests::default();
    q.feed(b"GET /api/v1/state HTTP/1.1\nHost: x\n\n");
    assert!(q.started());
    assert_eq!(q.state, State::Head);
    // A head ending `\r\n\n` is one head; the next request is read on its own.
    let mut q = Requests::default();
    q.feed(b"GET /api/v1/state HTTP/1.1\r\nHost: x\r\n\nGET /api/v1/media/m/file HTTP/1.1\r\n\r\n");
    assert_eq!((q.heads, q.class()), (2, Class::Bulk));
    // X3-2: an empty line before the next request is skipped.
    let mut q = Requests::default();
    q.feed(b"POST /api/v1/presentations HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}\r\n");
    q.feed(b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc");
    assert_eq!((q.class(), &q.state), (Class::Bulk, &State::Head));
    // A list of one Content-Length value is that length.
    let mut q = Requests::default();
    q.feed(b"PUT /api/v1/x HTTP/1.1\r\nContent-Length: 3, 3\r\n\r\nabcGET /api/v1/media/m/file HTTP/1.1\r\n\r\n");
    assert_eq!(
        (q.heads, q.class(), &q.state),
        (2, Class::Bulk, &State::Head)
    );
    // `+3` is no length (hyper refuses it): not tracked further.
    let mut q = Requests::default();
    q.feed(b"PUT /api/v1/x HTTP/1.1\r\nContent-Length: +3\r\n\r\nabc");
    assert_eq!(q.state, State::Raw);
    // A refused WebSocket, then an upload on the same connection: normal, never realtime.
    let mut q = Requests::default();
    q.feed(b"GET /api/v1/cantor/headphones HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n");
    q.answer(b"HTTP/1.1 401 Unauthorized\r\n\r\n");
    q.feed(b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc");
    assert_eq!((q.class(), &q.state), (Class::Normal, &State::Raw));
    // `Upgrade: h2c` on a call (never switched): normal.
    let mut q = Requests::default();
    q.feed(b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nUpgrade: h2c\r\n\r\n");
    q.answer(b"HTTP/1.1 200 OK\r\n\r\n");
    assert_eq!(q.class(), Class::Normal);
}
