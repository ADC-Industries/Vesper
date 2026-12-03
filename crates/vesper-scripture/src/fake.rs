//! A fake YouVersion Platform for tests (feature `fake`): a local HTTP server answering the
//! endpoints [`crate::youversion`] uses (`/v1/bibles`, a Bible, its index, passages as HTML
//! with YouVersion's verse markers, `/v1/search-verses`), checking the `X-YVP-App-Key` header
//! against its keys, each licensed for some Bibles (401 for another key, 403 for a Bible the
//! key isn't licensed for, 404 for a passage crossing chapters, 429 with `Retry-After` when
//! switched on). Synthetic data only: invented Bibles and verse text, never scripture.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// The key the fake licenses for [`SYNTHETIC`] only (a stand-in for a build's key).
pub const BUILT_IN_KEY: &str = "test-built-in-key-0000";
/// The key the fake licenses for [`SYNTHETIC`] and [`SPANISH`] (a stand-in for a church's key).
pub const CHURCH_KEY: &str = "test-church-key-1111";
/// An English Bible: Genesis (3 and 2 verses) and John (2, 4 and 3 verses); Genesis 2:1-2 is
/// one combined verse ([`COMBINED`]).
pub const SYNTHETIC: u32 = 9001;
/// [`SYNTHETIC`]'s combined verse: book, chapter, first and last verse. A passage touching it
/// has all of it under one marker (`v="1-2"`), the verses' texts joined, as YouVersion does.
pub const COMBINED: (&str, u32, u32, u32) = ("GEN", 2, 1, 2);
/// A Bible no key is licensed for.
pub const LOCKED: u32 = 9002;
/// A Spanish Bible: John only.
pub const SPANISH: u32 = 9003;

/// A request the fake answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The path, without the query.
    pub path: String,
    /// The query's parameters, decoded.
    pub query: Vec<(String, String)>,
    /// The `X-YVP-App-Key` sent.
    pub key: Option<String>,
    /// The status answered.
    pub status: u16,
}

struct Bible {
    id: u32,
    abbreviation: &'static str,
    title: &'static str,
    language: &'static str,
    copyright: &'static str,
    books: &'static [(&'static str, &'static str, &'static [u32])],
}

const BIBLES: &[Bible] = &[
    Bible {
        id: SYNTHETIC,
        abbreviation: "SYN",
        title: "Synthetic Online Version",
        language: "en",
        copyright: "Synthetic text for tests.\n  Not a real Bible.",
        books: &[("GEN", "Genesis", &[3, 2]), ("JHN", "John", &[2, 4, 3])],
    },
    Bible {
        id: LOCKED,
        abbreviation: "LCK",
        title: "Locked Synthetic Version",
        language: "en",
        copyright: "Synthetic.",
        books: &[("JHN", "John", &[2, 4, 3])],
    },
    Bible {
        id: SPANISH,
        abbreviation: "PRB",
        title: "Prueba en Línea",
        language: "es",
        copyright: "Texto sintético para pruebas.",
        books: &[("JHN", "Juan", &[2, 4, 3])],
    },
];

const WORDS: &[&str] = &["river", "orchard", "bell", "harbour", "meadow", "lamp"];

/// The fake's text of a verse (invented).
pub fn verse_text(bible: u32, book: &str, c: u32, v: u32) -> String {
    if bible == SPANISH {
        return format!("Texto sintético de {book} {c}:{v}, junto al farol.");
    }
    let w = WORDS[((c * 7 + v) as usize) % WORDS.len()];
    format!("The lantern keeper of {book} {c}:{v} walked by the {w} & sang.")
}

#[derive(Default)]
struct State {
    keys: HashMap<String, Vec<u32>>,
    requests: Vec<Request>,
    retry_after: Option<u64>,
    page_size: usize,
}

/// The fake YouVersion.
pub struct FakeYouVersion {
    addr: std::net::SocketAddr,
    state: Arc<Mutex<State>>,
}

fn lock(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for FakeYouVersion {
    fn default() -> Self {
        Self::start()
    }
}

impl FakeYouVersion {
    /// Starts it on a free loopback port, with [`BUILT_IN_KEY`] and [`CHURCH_KEY`].
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let mut keys = HashMap::new();
        keys.insert(BUILT_IN_KEY.to_string(), vec![SYNTHETIC]);
        keys.insert(CHURCH_KEY.to_string(), vec![SYNTHETIC, SPANISH]);
        let state = Arc::new(Mutex::new(State {
            keys,
            page_size: 99,
            ..State::default()
        }));
        let s2 = state.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let s3 = s2.clone();
                std::thread::spawn(move || {
                    let _ = serve(c, &s3);
                });
            }
        });
        FakeYouVersion { addr, state }
    }

    /// The API's base (`http://127.0.0.1:port/v1`), for [`crate::youversion::Options::api`].
    pub fn api(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    /// The requests answered so far.
    pub fn requests(&self) -> Vec<Request> {
        lock(&self.state).requests.clone()
    }

    /// The passage requests answered so far: `(passage ID, status)`.
    pub fn passages(&self) -> Vec<(String, u16)> {
        self.requests()
            .into_iter()
            .filter(|r| r.path.contains("/passages/"))
            .map(|r| {
                (
                    r.path.rsplit('/').next().unwrap_or_default().to_string(),
                    r.status,
                )
            })
            .collect()
    }

    /// Answers every request with `429` and this `Retry-After` (`None`: normally again).
    pub fn rate_limit(&self, retry_after: Option<u64>) {
        lock(&self.state).retry_after = retry_after;
    }

    /// Lists at most this many Bibles a page.
    pub fn page_size(&self, n: usize) {
        lock(&self.state).page_size = n.max(1);
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .ok_or(())
                {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn bible_json(b: &Bible) -> serde_json::Value {
    serde_json::json!({
        "id": b.id,
        "abbreviation": b.abbreviation,
        "localized_abbreviation": b.abbreviation,
        "title": b.title,
        "localized_title": b.title,
        "info": null,
        "copyright": b.copyright,
        "promotional_content": null,
        "publisher_name": null,
        "language_tag": b.language,
        "books": b.books.iter().map(|x| x.0).collect::<Vec<_>>(),
        "youversion_deep_link": format!("https://example.invalid/bible/{}", b.id),
    })
}

fn index_json(b: &Bible) -> serde_json::Value {
    let books: Vec<serde_json::Value> = b
        .books
        .iter()
        .map(|(key, name, chapters)| {
            let chapters: Vec<serde_json::Value> = chapters
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    let c = i + 1;
                    serde_json::json!({
                        "id": c.to_string(),
                        "passage_id": format!("{key}.{c}"),
                        "title": c.to_string(),
                        "verses": (1..=n).map(|v| serde_json::json!({
                            "id": v.to_string(),
                            "passage_id": format!("{key}.{c}.{v}"),
                            "title": v.to_string(),
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            serde_json::json!({
                "id": key, "title": name, "full_title": name, "abbreviation": key,
                "canon": "new_testament", "chapters": chapters, "intro": null,
            })
        })
        .collect();
    serde_json::json!({ "text_direction": "ltr", "books": books })
}

fn passage(b: &Bible, id: &str, q: &HashMap<String, String>) -> Option<serde_json::Value> {
    let mut parts = id.split('.');
    let key = parts.next()?;
    let c: u32 = parts.next()?.parse().ok()?;
    let verses = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let (_, name, chapters) = b.books.iter().find(|x| x.0 == key)?;
    let count = *chapters.get(c as usize - 1)?;
    let (a, z) = match verses {
        None => (1, count),
        Some(v) => match v.split_once('-') {
            // A range crossing chapters (`1-2.3` never reaches here: a fourth part) or
            // backwards: 404, as YouVersion.
            Some((a, z)) => (a.parse().ok()?, z.parse().ok()?),
            None => {
                let v: u32 = v.parse().ok()?;
                (v, v)
            }
        },
    };
    if a < 1 || z < a || z > count {
        return None;
    }
    let html_wanted = q.get("format").map(String::as_str) == Some("html");
    let headings = q.get("include_headings").map(String::as_str) == Some("true");
    let notes = q.get("include_notes").map(String::as_str) == Some("true");
    let mut content = String::new();
    if html_wanted {
        content.push_str("<div>");
        if headings {
            content.push_str(r#"<div class="s1 yv-h">An invented heading</div>"#);
        }
        let (ck, cc, cf, cl) = COMBINED;
        let combined = b.id == SYNTHETIC && key == ck && c == cc;
        for v in a..=z {
            let (marker, text) = if combined && (cf..=cl).contains(&v) {
                if v > cf.max(a) {
                    continue;
                }
                let t: Vec<String> = (cf..=cl).map(|v| verse_text(b.id, key, c, v)).collect();
                (format!("{cf}-{cl}"), t.join(" "))
            } else {
                (v.to_string(), verse_text(b.id, key, c, v))
            };
            content.push_str(&format!(
                r#"<div class="p"><span class="yv-v" v="{marker}"></span><span class="yv-vlbl">{marker}</span>{}"#,
                text.replace('&', "&amp;")
            ));
            if notes {
                content.push_str(
                    r#"<span class="yv-n f"><span class="ft">An invented note.</span></span>"#,
                );
            }
            content.push_str("</div>");
        }
        content.push_str("</div>");
    } else {
        let t: Vec<String> = (a..=z).map(|v| verse_text(b.id, key, c, v)).collect();
        content = t.join(" ");
    }
    let reference = if a == z {
        format!("{name} {c}:{a}")
    } else {
        format!("{name} {c}:{a}-{z}")
    };
    Some(serde_json::json!({ "id": id, "content": content, "reference": reference }))
}

fn search(b: &Bible, query: &str, size: usize) -> serde_json::Value {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut refs = Vec::new();
    for (key, _, chapters) in b.books {
        for (i, &n) in chapters.iter().enumerate() {
            let c = i as u32 + 1;
            for v in 1..=n {
                let t = verse_text(b.id, key, c, v).to_lowercase();
                if !words.is_empty() && words.iter().all(|w| t.contains(w.as_str())) {
                    refs.push(serde_json::json!({ "reference": format!("{key}.{c}.{v}") }));
                }
            }
        }
    }
    refs.truncate(size);
    serde_json::json!({
        "verses": refs, "user_intent": "text", "did_you_mean": [],
        "search_instead_for": null, "next_page_token": null,
    })
}

fn serve(c: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    let mut r = BufReader::new(c.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let target = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let mut key = None;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.trim().eq_ignore_ascii_case("x-yvp-app-key")
        {
            key = Some(v.trim().to_string());
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let path = decode(path);
    let pairs: Vec<(String, String)> = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode(k), decode(v))
        })
        .collect();
    let q: HashMap<String, String> = pairs.iter().cloned().collect();
    let mut s = lock(state);
    let licensed = key.as_ref().and_then(|k| s.keys.get(k)).cloned();
    let mut headers: Vec<(String, String)> = Vec::new();
    let json = |v: serde_json::Value| (200u16, v.to_string());
    let not_found = (404u16, r#"{"message":"Not Found"}"#.to_string());
    let (status, body) = if let Some(secs) = s.retry_after {
        headers.push(("Retry-After".into(), secs.to_string()));
        (429, r#"{"message":"Too Many Requests"}"#.to_string())
    } else if let Some(licensed) = licensed {
        let rest: Vec<&str> = path
            .trim_start_matches("/v1/")
            .split('/')
            .filter(|p| !p.is_empty())
            .collect();
        let bible = |id: &str| BIBLES.iter().find(|b| id.parse() == Ok(b.id));
        let allowed = |b: &Bible| licensed.contains(&b.id);
        match rest.as_slice() {
            ["bibles"] => {
                let size = q
                    .get("page_size")
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(25)
                    .min(s.page_size);
                let from: usize = q
                    .get("page_token")
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0);
                let mine: Vec<&Bible> = BIBLES.iter().filter(|b| allowed(b)).collect();
                let page: Vec<serde_json::Value> = mine
                    .iter()
                    .skip(from)
                    .take(size)
                    .map(|b| bible_json(b))
                    .collect();
                let next = (from + size < mine.len()).then(|| (from + size).to_string());
                if !q.contains_key("language_ranges[]") {
                    (
                        400,
                        r#"{"message":"language_ranges is required"}"#.to_string(),
                    )
                } else {
                    json(serde_json::json!({
                        "data": page, "next_page_token": next, "total_size": mine.len(),
                    }))
                }
            }
            ["bibles", id, more @ ..] => match bible(id) {
                None => not_found,
                Some(b) if !allowed(b) => (403, r#"{"message":"Forbidden"}"#.to_string()),
                Some(b) => match more {
                    [] => json(bible_json(b)),
                    ["index"] => json(index_json(b)),
                    ["passages", pid] => passage(b, pid, &q).map_or(not_found, json),
                    _ => not_found,
                },
            },
            ["search-verses"] => match q.get("bible_id").and_then(|id| bible(id)) {
                Some(b) if allowed(b) => {
                    let size = q
                        .get("page_size")
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(25);
                    json(search(b, q.get("query").map_or("", String::as_str), size))
                }
                _ => not_found,
            },
            _ => not_found,
        }
    } else {
        (401, r#"{"message":"Unauthorized"}"#.to_string())
    };
    s.requests.push(Request {
        path: path.clone(),
        query: pairs,
        key,
        status,
    });
    drop(s);
    let mut out = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut c = c;
    c.write_all(out.as_bytes())?;
    c.write_all(body.as_bytes())?;
    c.flush()
}
