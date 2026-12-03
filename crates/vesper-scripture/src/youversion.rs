//! YouVersion Platform as an online Bible source (stage 5 of `docs/SCRIPTURE-PLAN.md`).
//!
//! - **Bibles**: the ones the app key is licensed for (`GET /v1/bibles?language_ranges[]=*`,
//!   never `all_available`), listed as translations with the `online` origin and the IDs
//!   `yv-<bible id>` ([`ID_PREFIX`]). A Bible's versification comes from its index
//!   (`GET /v1/bibles/{id}/index`), read when the Bible is first used.
//! - **Passages** through the official passages endpoint only, as HTML split at YouVersion's
//!   verse markers (`<span class="yv-v" v="16">`), one request per chapter of a reference (a
//!   range may not cross chapters on YouVersion), only the verses not fetched yet.
//! - **Search**: `GET /v1/search-verses` (references only, in YouVersion's order), the hits'
//!   text fetched like a passage; at most [`SEARCH_HITS`] hits.
//! - **The key**: one Vesper project app key compiled into release builds (the server's
//!   `VESPER_YOUVERSION_KEY` at build time, never in the repository), and optionally the
//!   church's own key saved on the box ([`SETTINGS_FILE`], owner-only, write-only over the
//!   API), which overrides it. Sent only as the `X-YVP-App-Key` header; never logged, never in
//!   a status or an error.
//! - **Caching**: passages are kept in memory for the server's run (a service doesn't fetch
//!   the same verses twice). Nothing is stored on disk: [`PERSISTENT_CACHE`] stays `false`
//!   until YouVersion's Terms of Use are confirmed to allow more.
//! - **Errors** (operator-facing, [`OnlineError`]): no key, the key refused (401), a Bible
//!   not licensed to the key (403), rate limited (429: no request until its `Retry-After`
//!   has passed), offline. Built-in translations keep working whatever happens here.

use crate::format::{FORMAT, Header, HeaderBook};
use crate::{LookupError, Translation, books};
use protocol::{ScriptureOrigin, ScriptureTranslation, YouVersionKeySource, YouVersionStatus};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_core::lock;

/// YouVersion Platform's API.
pub const DEFAULT_API: &str = "https://api.youversion.com/v1";

/// The IDs of YouVersion's Bibles here: `yv-3034`.
pub const ID_PREFIX: &str = "yv-";

/// Keep fetched passages on disk between runs (and offline). **Off**: YouVersion's Terms of
/// Use weren't confirmed yet; until the owner confirms what they allow, passages live in
/// memory for the server's run only. Turning this on needs a cache on disk (not written yet).
pub const PERSISTENT_CACHE: bool = false;

/// The church's key, in the data folder (owner-only on Unix, not in settings backups).
pub const SETTINGS_FILE: &str = "machine/scripture.json";

/// At most this many hits of a search get their text (each hit's chapter is one request).
pub const SEARCH_HITS: usize = 20;

/// Verses kept in memory at most (then the cache starts again).
const MAX_CACHED_VERSES: usize = 50_000;

/// How long a list of the key's Bibles is used before it is asked again.
const LIST_FRESH: Duration = Duration::from_secs(15 * 60);

/// How long a failed listing is remembered (the Bible page doesn't wait for a timeout on
/// every load while the server is offline).
const LIST_FAILED: Duration = Duration::from_secs(60);

/// At most one forced listing ([`YouVersion::status`] with `refresh`) in this long: the key
/// is shared by every server of the build, so nobody may make it list again and again.
pub const REFRESH_MIN: Duration = Duration::from_secs(30);

/// Rate limited without a usable `Retry-After`: no request for this long.
const RATE_LIMIT_WAIT: u64 = 60;

/// What talking to YouVersion can fail with. The messages are for operators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnlineError {
    /// No key: none built in, no church key saved (or online Bibles are off on this server).
    NotConfigured,
    /// The key was refused (401).
    BadKey,
    /// The key isn't licensed for this Bible (403); the Bible's name.
    NotLicensed(String),
    /// Too many requests (429): no request for this many seconds.
    RateLimited(u64),
    /// YouVersion has no such thing (404): what was asked for.
    NotFound(String),
    /// YouVersion can't be reached (no internet, DNS, timeout).
    Offline(String),
    /// Anything else (an unexpected answer).
    Other(String),
}

impl std::fmt::Display for OnlineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OnlineError::NotConfigured => f.write_str(
                "YouVersion isn't configured in this build: add the church's own YouVersion \
                 app key in Settings ▸ Bible",
            ),
            OnlineError::BadKey => f.write_str(
                "YouVersion refused the app key (401): check the key in Settings ▸ Bible",
            ),
            OnlineError::NotLicensed(b) => {
                write!(f, "YouVersion: the app key isn't licensed for {b} (403)")
            }
            OnlineError::RateLimited(s) => write!(
                f,
                "YouVersion is limiting requests from this app key: try again in {s} s"
            ),
            OnlineError::NotFound(what) => write!(f, "YouVersion has no {what}"),
            OnlineError::Offline(e) => write!(
                f,
                "can't reach YouVersion ({e}): is this server online? The built-in \
                 translations keep working"
            ),
            OnlineError::Other(e) => write!(f, "YouVersion: {e}"),
        }
    }
}

impl From<OnlineError> for LookupError {
    fn from(e: OnlineError) -> Self {
        LookupError::Online(e)
    }
}

/// How the server reaches YouVersion.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The API (`None`: online Bibles off, as in tests; the `vesper` binary passes
    /// [`DEFAULT_API`]).
    pub api: Option<String>,
    /// The key compiled into this build, if any.
    pub built_in_key: Option<String>,
    /// The data folder ([`SETTINGS_FILE`] holds the church's key; `None`: not saved).
    pub data_dir: Option<PathBuf>,
}

/// What [`SETTINGS_FILE`] holds.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    youversion_key: Option<String>,
}

/// A chapter's verse in the cache: Bible, book, chapter, verse.
type VerseKey = (u32, String, u32, u32);

/// A verse in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cached {
    /// Its text (`""`: the Bible doesn't have it).
    Text(String),
    /// Part of the combined verse that starts at this verse (`v="3-4"`: verse 4 is `In(3)`).
    In(u32),
}

#[derive(Default)]
struct ClientState {
    /// Verses fetched this run.
    verses: HashMap<VerseKey, Cached>,
    /// No request before then (rate limited).
    blocked_until: Option<Instant>,
    /// The last failure and when.
    last_error: Option<(String, String)>,
    /// A smaller cache limit than [`MAX_CACHED_VERSES`] (tests).
    #[cfg(test)]
    cap: Option<usize>,
}

/// The HTTP side: the key, requests, the verse cache. Translations hold it.
pub struct Client {
    api: Option<String>,
    built_in: Option<String>,
    church: Mutex<Option<String>>,
    settings: Option<PathBuf>,
    agent: ureq::Agent,
    state: Mutex<ClientState>,
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn non_empty(k: Option<String>) -> Option<String> {
    k.map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

impl Client {
    fn new(o: &Options) -> Client {
        let settings = o.data_dir.as_ref().map(|d| d.join(SETTINGS_FILE));
        let church = settings
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Stored>(&b).ok())
            .and_then(|s| non_empty(s.youversion_key));
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            // No redirects: the app key (a header) never goes to another host.
            .max_redirects(0)
            .user_agent(concat!("vesper/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Client {
            api: o.api.as_ref().map(|a| a.trim_end_matches('/').to_string()),
            built_in: non_empty(o.built_in_key.clone()),
            church: Mutex::new(church),
            settings,
            agent,
            state: Mutex::new(ClientState::default()),
        }
    }

    /// The key in use and where it comes from.
    fn key(&self) -> Option<(String, YouVersionKeySource)> {
        if let Some(k) = lock(&self.church).clone() {
            return Some((k, YouVersionKeySource::Church));
        }
        self.built_in
            .clone()
            .map(|k| (k, YouVersionKeySource::BuiltIn))
    }

    fn source(&self) -> YouVersionKeySource {
        match (&self.api, self.key()) {
            (Some(_), Some((_, s))) => s,
            _ => YouVersionKeySource::None,
        }
    }

    fn record(&self, r: &Result<String, OnlineError>) {
        let mut st = lock(&self.state);
        match r {
            Ok(_) => st.last_error = None,
            // A reference YouVersion lacks isn't the provider failing.
            Err(OnlineError::NotFound(_)) => {}
            Err(e) => st.last_error = Some((e.to_string(), now_rfc3339())),
        }
    }

    /// `GET {api}{path}` with the key; the body of a `200`.
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<String, OnlineError> {
        let r = self.get_now(path, query);
        self.record(&r);
        r
    }

    fn get_now(&self, path: &str, query: &[(&str, &str)]) -> Result<String, OnlineError> {
        let api = self.api.as_deref().ok_or(OnlineError::NotConfigured)?;
        let (key, _) = self.key().ok_or(OnlineError::NotConfigured)?;
        if let Some(until) = lock(&self.state).blocked_until {
            let now = Instant::now();
            if until > now {
                return Err(OnlineError::RateLimited(
                    (until - now).as_secs_f64().ceil() as u64
                ));
            }
        }
        let mut req = self
            .agent
            .get(format!("{api}{path}"))
            .header("X-YVP-App-Key", key.as_str())
            .header("Accept", "application/json");
        for (k, v) in query {
            req = req.query(*k, *v);
        }
        let mut r = req.call().map_err(|e| match e {
            ureq::Error::Io(e) => OnlineError::Offline(e.kind().to_string()),
            ureq::Error::HostNotFound => OnlineError::Offline("host not found".into()),
            ureq::Error::ConnectionFailed => OnlineError::Offline("connection failed".into()),
            ureq::Error::Timeout(t) => OnlineError::Offline(format!("timed out ({t})")),
            e => OnlineError::Other(e.to_string()),
        })?;
        let status = r.status().as_u16();
        match status {
            200 => r
                .body_mut()
                .with_config()
                .limit(32 << 20)
                .read_to_string()
                .map_err(|e| OnlineError::Offline(e.to_string())),
            401 => Err(OnlineError::BadKey),
            403 => Err(OnlineError::NotLicensed(String::new())),
            404 => Err(OnlineError::NotFound(path.to_string())),
            429 => {
                let secs = r
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(RATE_LIMIT_WAIT)
                    .clamp(1, 3600);
                lock(&self.state).blocked_until = Some(Instant::now() + Duration::from_secs(secs));
                tracing::warn!("YouVersion rate limited this server's requests for {secs} s");
                Err(OnlineError::RateLimited(secs))
            }
            s => {
                let body = r
                    .body_mut()
                    .with_config()
                    .limit(4096)
                    .read_to_string()
                    .unwrap_or_default();
                let message = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| v["message"].as_str().map(str::to_string))
                    .unwrap_or_else(|| body.trim().chars().take(160).collect());
                Err(OnlineError::Other(format!("answered {s} {message}")))
            }
        }
    }

    fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, OnlineError> {
        let body = self.get(path, query)?;
        serde_json::from_str(&body)
            .map_err(|e| OnlineError::Other(format!("unexpected answer for {path}: {e}")))
    }

    /// The verses of `spans` (`(chapter, first, last)` in `book`, each within one chapter) of
    /// Bible `bible`: from the cache, else fetched (one request per chapter, only the verses
    /// not cached yet). Verses the Bible lacks are left out. A combined verse (`3-4`) comes
    /// once, under its first verse; when that is before the span (verse 4 asked for alone),
    /// under the span's first verse.
    pub fn verses(
        &self,
        bible: u32,
        book: &HeaderBook,
        spans: &[(u32, u32, u32)],
    ) -> Result<Vec<(u32, u32, String)>, OnlineError> {
        let mut out = Vec::new();
        for &(c, from, to) in spans {
            let count = c
                .checked_sub(1)
                .and_then(|i| book.chapters.get(i as usize))
                .copied()
                .unwrap_or(0);
            let to = to.min(count);
            if from > to {
                continue;
            }
            let key = |v: u32| (bible, book.key.clone(), c, v);
            // This chapter's cached verses, copied: the passage is built from them and what is
            // fetched, never read from the cache again (it may be cleared meanwhile).
            let mut chapter: HashMap<u32, Cached> = {
                let st = lock(&self.state);
                (1..=count)
                    .filter_map(|v| st.verses.get(&key(v)).map(|x| (v, x.clone())))
                    .collect()
            };
            let missing: Vec<u32> = (from..=to).filter(|v| !chapter.contains_key(v)).collect();
            if let (Some(&a), Some(&z)) = (missing.first(), missing.last()) {
                let id = if a == 1 && z == count {
                    format!("{}.{c}", book.key)
                } else if a == z {
                    format!("{}.{c}.{a}", book.key)
                } else {
                    format!("{}.{c}.{a}-{z}", book.key)
                };
                let p: Passage = self.get_json(
                    &format!("/bibles/{bible}/passages/{id}"),
                    &[
                        ("format", "html"),
                        ("include_headings", "false"),
                        ("include_notes", "false"),
                    ],
                )?;
                let mut got = verses_from_html(&p.content);
                if got.is_empty() && a == z {
                    got.push((a, a, plain_text(&p.content)));
                }
                let mut fetched: HashMap<u32, Cached> =
                    (a..=z).map(|v| (v, Cached::Text(String::new()))).collect();
                for (first, last, text) in got {
                    fetched.insert(first, Cached::Text(text));
                    for v in first + 1..=last {
                        fetched.insert(v, Cached::In(first));
                    }
                }
                let mut st = lock(&self.state);
                #[cfg(test)]
                let cap = st.cap.unwrap_or(MAX_CACHED_VERSES);
                #[cfg(not(test))]
                let cap = MAX_CACHED_VERSES;
                if st.verses.len() > cap {
                    st.verses.clear();
                }
                for (v, x) in &fetched {
                    st.verses.insert(key(*v), x.clone());
                }
                drop(st);
                chapter.extend(fetched);
            }
            let text = |v: u32| match chapter.get(&v) {
                Some(Cached::Text(t)) if !t.is_empty() => Some(t.clone()),
                _ => None,
            };
            for v in from..=to {
                let t = match chapter.get(&v) {
                    Some(Cached::In(first)) if *first < from && v == from => text(*first),
                    Some(Cached::In(_)) => None,
                    _ => text(v),
                };
                if let Some(t) = t {
                    out.push((c, v, t));
                }
            }
        }
        Ok(out)
    }

    /// Verse references YouVersion's search finds for `q` in Bible `bible`, in its order:
    /// `(book, chapter, verse)`, at most `limit`.
    pub fn search(
        &self,
        bible: u32,
        q: &str,
        limit: usize,
    ) -> Result<Vec<(String, u32, u32)>, OnlineError> {
        let q: String = q.trim().chars().take(100).collect();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let size = limit.clamp(1, 99).to_string();
        let bible_id = bible.to_string();
        let r: SearchVerses = self.get_json(
            "/search-verses",
            &[
                ("query", q.as_str()),
                ("bible_id", bible_id.as_str()),
                ("page_size", size.as_str()),
            ],
        )?;
        let mut out = Vec::new();
        for hit in r.verses {
            for v in usfm_verses(&hit.reference) {
                if out.len() < limit && !out.contains(&v) {
                    out.push(v);
                }
            }
        }
        Ok(out)
    }
}

/// `BOOK.C.V` or `BOOK.C.V-W` as verses (a chapter alone or a malformed one: none).
pub fn usfm_verses(r: &str) -> Vec<(String, u32, u32)> {
    let mut parts = r.trim().split('.');
    let (Some(book), Some(c), Some(v), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Vec::new();
    };
    let Ok(c @ 1..) = c.parse::<u32>() else {
        return Vec::new();
    };
    let (a, z) = match v.split_once('-') {
        Some((a, z)) => (a.parse::<u32>(), z.parse::<u32>()),
        None => (v.parse::<u32>(), v.parse::<u32>()),
    };
    match (a, z) {
        (Ok(a), Ok(z)) if a >= 1 && z >= a && z - a < 200 => {
            (a..=z).map(|v| (book.to_uppercase(), c, v)).collect()
        }
        _ => Vec::new(),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Passage {
    content: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SearchVerses {
    verses: Vec<SearchHit>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SearchHit {
    reference: String,
}

/// A Bible as YouVersion lists it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Bible {
    id: u32,
    abbreviation: String,
    localized_abbreviation: Option<String>,
    title: String,
    localized_title: Option<String>,
    copyright: Option<String>,
    language_tag: String,
    books: Vec<String>,
    youversion_deep_link: Option<String>,
}

impl Bible {
    fn abbreviation(&self) -> String {
        non_empty(self.localized_abbreviation.clone())
            .or_else(|| non_empty(Some(self.abbreviation.clone())))
            .unwrap_or_else(|| format!("YV{}", self.id))
    }

    fn name(&self) -> String {
        non_empty(self.localized_title.clone())
            .or_else(|| non_empty(Some(self.title.clone())))
            .unwrap_or_else(|| self.abbreviation())
    }

    /// The copyright notice as one line (it goes on the last slide).
    fn attribution(&self) -> Option<String> {
        self.copyright
            .as_deref()
            .map(plain_text)
            .filter(|c| !c.is_empty())
    }

    fn info(&self) -> ScriptureTranslation {
        ScriptureTranslation {
            id: format!("{ID_PREFIX}{}", self.id),
            abbreviation: self.abbreviation(),
            name: self.name(),
            language: self.language_tag.clone(),
            license: LICENSE.into(),
            attribution: self.attribution(),
            origin: ScriptureOrigin::Online,
            books: self.books.len() as u32,
        }
    }
}

/// The licence line of YouVersion's Bibles.
const LICENSE: &str = "YouVersion Platform (online)";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Page<T> {
    data: Vec<T>,
    next_page_token: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Index {
    books: Vec<IndexBook>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct IndexBook {
    id: String,
    title: String,
    chapters: Vec<IndexItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct IndexItem {
    id: serde_json::Value,
    passage_id: String,
    verses: Vec<IndexItem>,
}

impl IndexItem {
    /// The number of a chapter or verse: the passage ID's last part (`JHN.3.16` → 16), else
    /// the ID (an intro or anything not numbered: `None`).
    fn number(&self) -> Option<u32> {
        let last = self.passage_id.rsplit('.').next().unwrap_or_default();
        last.parse().ok().or_else(|| match &self.id {
            serde_json::Value::Number(n) => n.as_u64().map(|n| n as u32),
            serde_json::Value::String(s) => s.rsplit('.').next()?.parse().ok(),
            _ => None,
        })
    }
}

/// The versification of an index: each book's chapters with their verse counts.
fn books_of(index: &Index) -> Vec<HeaderBook> {
    let mut out = Vec::new();
    for b in &index.books {
        let mut chapters: Vec<u32> = Vec::new();
        for c in &b.chapters {
            let Some(n) = c.number().filter(|n| *n >= 1 && *n <= 200) else {
                continue;
            };
            let verses = c
                .verses
                .iter()
                .filter_map(IndexItem::number)
                .filter(|v| *v <= 250)
                .max()
                .unwrap_or(0);
            if chapters.len() < n as usize {
                chapters.resize(n as usize, 0);
            }
            chapters[n as usize - 1] = verses;
        }
        if chapters.is_empty() || b.id.trim().is_empty() {
            continue;
        }
        let key = b.id.trim().to_uppercase();
        let name = non_empty(Some(b.title.clone()))
            .or_else(|| books::by_key(&key).map(|c| c.name.to_string()))
            .unwrap_or_else(|| key.clone());
        out.push(HeaderBook {
            key,
            name,
            chapters,
        });
    }
    out
}

#[derive(Default)]
struct YvState {
    /// The key's Bibles and when they were listed (or the failure).
    list: Option<(Instant, Result<Vec<Bible>, OnlineError>)>,
    listed_at: Option<String>,
    /// When the last forced listing was asked for ([`REFRESH_MIN`]).
    refreshed: Option<Instant>,
    /// Bibles in use, with their versification.
    translations: HashMap<u32, Arc<Translation>>,
}

/// YouVersion Platform on this server: the key's Bibles as translations.
pub struct YouVersion {
    client: Arc<Client>,
    state: Mutex<YvState>,
}

impl YouVersion {
    /// The provider, with the church's key saved in the data folder, if any.
    pub fn new(o: &Options) -> YouVersion {
        let yv = YouVersion {
            client: Arc::new(Client::new(o)),
            state: Mutex::new(YvState::default()),
        };
        match yv.client.source() {
            YouVersionKeySource::BuiltIn => tracing::info!("YouVersion: the built-in app key"),
            YouVersionKeySource::Church => tracing::info!("YouVersion: the church's app key"),
            YouVersionKeySource::None if o.api.is_some() => {
                tracing::info!("YouVersion: no app key (online Bibles not configured)")
            }
            YouVersionKeySource::None => {}
        }
        yv
    }

    /// A key is set (online Bibles may be listed).
    pub fn configured(&self) -> bool {
        self.client.source() != YouVersionKeySource::None
    }

    /// The key's Bibles (listed again when the list is old or failed a while ago).
    fn bibles(&self) -> Result<Vec<Bible>, OnlineError> {
        if !self.configured() {
            return Err(OnlineError::NotConfigured);
        }
        if let Some((at, r)) = &lock(&self.state).list {
            let fresh = if r.is_ok() { LIST_FRESH } else { LIST_FAILED };
            if at.elapsed() < fresh {
                return r.clone();
            }
        }
        let r = self.list_now();
        let mut st = lock(&self.state);
        if r.is_ok() {
            st.listed_at = Some(now_rfc3339());
        }
        st.list = Some((Instant::now(), r.clone()));
        r
    }

    fn list_now(&self) -> Result<Vec<Bible>, OnlineError> {
        let mut out: Vec<Bible> = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..20 {
            let mut q = vec![("language_ranges[]", "*"), ("page_size", "99")];
            if let Some(t) = &token {
                q.push(("page_token", t.as_str()));
            }
            let page: Page<Bible> = self.client.get_json("/bibles", &q)?;
            out.extend(page.data.into_iter().filter(|b| b.id > 0));
            token = page.next_page_token.filter(|t| !t.is_empty());
            if token.is_none() {
                break;
            }
        }
        out.sort_by_key(|b| (b.language_tag.clone(), b.abbreviation()));
        out.dedup_by_key(|b| b.id);
        Ok(out)
    }

    /// The key's Bibles as translations (none when not configured or when listing failed:
    /// [`YouVersion::status`] says why).
    pub fn translations(&self) -> Vec<ScriptureTranslation> {
        self.bibles()
            .map(|b| b.iter().map(Bible::info).collect())
            .unwrap_or_default()
    }

    /// The Bible of a translation ID (`yv-3034`); `None` when the ID isn't YouVersion's.
    pub fn bible_id(id: &str) -> Option<u32> {
        let rest = id
            .get(..ID_PREFIX.len())
            .filter(|p| p.eq_ignore_ascii_case(ID_PREFIX))
            .map(|_| &id[ID_PREFIX.len()..])?;
        rest.parse().ok().filter(|n| *n > 0)
    }

    /// A Bible as a translation, its versification read on first use.
    pub fn get(&self, id: &str) -> Result<Arc<Translation>, LookupError> {
        let bible = Self::bible_id(id).ok_or_else(|| LookupError::UnknownTranslation(id.into()))?;
        if let Some(t) = lock(&self.state).translations.get(&bible) {
            return Ok(t.clone());
        }
        if !self.configured() {
            return Err(OnlineError::NotConfigured.into());
        }
        let listed = self
            .bibles()
            .ok()
            .and_then(|l| l.into_iter().find(|b| b.id == bible));
        let named = |e: OnlineError, name: &str| match e {
            OnlineError::NotLicensed(_) => OnlineError::NotLicensed(name.to_string()),
            OnlineError::NotFound(_) => OnlineError::NotFound(format!("Bible {bible}")),
            e => e,
        };
        let meta = match listed {
            Some(b) => b,
            None => self
                .client
                .get_json::<Bible>(&format!("/bibles/{bible}"), &[])
                .map_err(|e| named(e, &format!("Bible {bible}")))?,
        };
        let index: Index = self
            .client
            .get_json(&format!("/bibles/{bible}/index"), &[])
            .map_err(|e| named(e, &meta.name()))?;
        let books = books_of(&index);
        if books.is_empty() {
            return Err(
                OnlineError::Other(format!("{} has no books in its index", meta.name())).into(),
            );
        }
        let header = Header {
            format: FORMAT.into(),
            id: format!("{ID_PREFIX}{bible}"),
            abbreviation: meta.abbreviation(),
            name: meta.name(),
            language: meta.language_tag.clone(),
            license: LICENSE.into(),
            attribution: meta.attribution(),
            source: meta.youversion_deep_link.clone(),
            books,
        };
        let t = Arc::new(Translation::online(header, self.client.clone(), bible));
        lock(&self.state).translations.insert(bible, t.clone());
        Ok(t)
    }

    /// `GET /scripture/providers/youversion`; `refresh` lists the Bibles again now, at most
    /// once in [`REFRESH_MIN`] (else the list as it is).
    pub fn status(&self, refresh: bool) -> YouVersionStatus {
        if refresh {
            let mut st = lock(&self.state);
            if st.refreshed.is_none_or(|at| at.elapsed() >= REFRESH_MIN) {
                st.refreshed = Some(Instant::now());
                st.list = None;
            }
        }
        let bibles = if self.configured() {
            self.translations()
        } else {
            Vec::new()
        };
        let st = lock(&self.state);
        let cs = lock(&self.client.state);
        let (last_error, last_error_at) = cs
            .last_error
            .clone()
            .map_or((None, None), |(e, at)| (Some(e), Some(at)));
        YouVersionStatus {
            key: self.client.source(),
            built_in: self.client.built_in.is_some() && self.client.api.is_some(),
            bibles,
            listed_at: st.listed_at.clone(),
            last_error,
            last_error_at,
            cached_verses: cs
                .verses
                .values()
                .filter(|v| matches!(v, Cached::Text(t) if !t.is_empty()))
                .count() as u32,
            persistent_cache: PERSISTENT_CACHE,
        }
    }

    /// Saves the church's key (`None` or blank: removed, the built-in key again). Everything
    /// fetched with the old key is forgotten (another key may be licensed for other Bibles).
    pub fn set_church_key(&self, key: Option<String>) -> std::io::Result<()> {
        let key = non_empty(key);
        if let Some(path) = &self.client.settings {
            let stored = Stored {
                youversion_key: key.clone(),
            };
            let bytes = serde_json::to_vec_pretty(&stored).map_err(std::io::Error::other)?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            vesper_core::fs::write_atomic_private(path, &bytes)?;
        }
        *lock(&self.client.church) = key;
        *lock(&self.state) = YvState::default();
        *lock(&self.client.state) = ClientState::default();
        tracing::info!(
            "YouVersion: {}",
            match self.client.source() {
                YouVersionKeySource::Church => "the church's app key saved",
                YouVersionKeySource::BuiltIn => "the church's app key removed; the built-in key",
                YouVersionKeySource::None => "the church's app key removed; not configured",
            }
        );
        Ok(())
    }
}

/// The verses of a passage's HTML as `(first verse, last verse, text)`: split at YouVersion's
/// verse markers (`<span class="yv-v" v="16"></span>`; `v="3-4"`: a combined verse, 3 to 4),
/// the verse labels (`yv-vlbl`), notes (`yv-n`) and headings (`yv-h`) left out, tags removed,
/// entities decoded, white space collapsed.
pub fn verses_from_html(html: &str) -> Vec<(u32, u32, String)> {
    walk(html, false).0
}

/// All the text of an HTML fragment (the same rules, no verse markers needed).
pub fn plain_text(html: &str) -> String {
    walk(html, true).1
}

/// Classes whose text isn't verse text.
const SKIPPED: &[&str] = &["yv-vlbl", "yv-n", "yv-h", "yv-c"];

const BLOCKS: &[&str] = &[
    "p", "div", "br", "li", "td", "tr", "h1", "h2", "h3", "h4", "h5", "h6",
];
const VOID: &[&str] = &["br", "hr", "img", "wbr", "meta", "link", "input"];

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let before = rest[..i].chars().last();
        let after = &rest[i + name.len()..];
        if before.is_some_and(|c| c.is_whitespace()) {
            let after = after.trim_start();
            if let Some(v) = after.strip_prefix('=') {
                let v = v.trim_start();
                let q = v.chars().next()?;
                if q == '"' || q == '\'' {
                    let end = v[1..].find(q)?;
                    return Some(&v[1..1 + end]);
                }
                let end = v.find(|c: char| c.is_whitespace() || c == '>' || c == '/');
                return Some(&v[..end.unwrap_or(v.len())]);
            }
        }
        rest = after;
    }
    None
}

fn walk(html: &str, all: bool) -> (Vec<(u32, u32, String)>, String) {
    let mut verses: Vec<(u32, u32, String)> = Vec::new();
    let mut current: Option<(u32, u32, String)> = None;
    let mut everything = String::new();
    let mut stack: Vec<bool> = Vec::new();
    let mut skipping = 0usize;
    let mut rest = html;
    let push = |current: &mut Option<(u32, u32, String)>, everything: &mut String, s: &str| {
        if all {
            everything.push_str(s);
        } else if let Some((_, _, t)) = current {
            t.push_str(s);
        }
    };
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if skipping == 0 {
                push(&mut current, &mut everything, &decode(rest));
            }
            break;
        };
        if lt > 0 && skipping == 0 {
            push(&mut current, &mut everything, &decode(&rest[..lt]));
        }
        let after = &rest[lt..];
        let Some(gt) = after.find('>') else { break };
        let tag = &after[1..gt];
        rest = &after[gt + 1..];
        if tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            if stack.pop() == Some(true) {
                skipping = skipping.saturating_sub(1);
            }
            if BLOCKS.contains(&name.as_str()) && skipping == 0 {
                push(&mut current, &mut everything, " ");
            }
            continue;
        }
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let classes: Vec<&str> = attr(tag, "class")
            .map(|c| c.split_whitespace().collect())
            .unwrap_or_default();
        let closed = tag.ends_with('/') || VOID.contains(&name.as_str());
        if BLOCKS.contains(&name.as_str()) && skipping == 0 {
            push(&mut current, &mut everything, " ");
        }
        if !all && skipping == 0 && classes.contains(&"yv-v") {
            let number = |v: &str| -> Option<u32> {
                v.trim()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok()
            };
            let n = attr(tag, "v").and_then(|v| {
                let (a, z) = v.split_once('-').unwrap_or((v, v));
                let a = number(a)?;
                // `3-4`: a combined verse (a range that isn't one: verse 3 alone).
                let z = number(z).filter(|z| *z >= a && *z - a < 200).unwrap_or(a);
                Some((a, z))
            });
            if let Some((a, z)) = n {
                if let Some(done) = current.take() {
                    verses.push(done);
                }
                current = Some((a, z, String::new()));
            }
        }
        if closed {
            continue;
        }
        let skip = classes.iter().any(|c| SKIPPED.contains(c));
        if skip {
            skipping += 1;
        }
        stack.push(skip);
    }
    if let Some(done) = current.take() {
        verses.push(done);
    }
    let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: Vec<(u32, u32, String)> = Vec::new();
    for (n, last, t) in verses {
        let t = tidy(&t);
        // A verse split by markup (two markers with the same number): joined.
        match out.iter_mut().find(|(m, _, _)| *m == n) {
            Some((_, l, prev)) => {
                *l = (*l).max(last);
                if !t.is_empty() {
                    prev.push(' ');
                    prev.push_str(&t);
                }
            }
            None => out.push((n, last, t)),
        }
    }
    (out, tidy(&everything))
}

/// HTML entities decoded (the named ones passages use, and numeric ones).
fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let end = after.find(';').filter(|e| *e <= 10);
        let Some(end) = end else {
            out.push('&');
            rest = &after[1..];
            continue;
        };
        let name = &after[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "rsquo" => Some('\u{2019}'),
            "lsquo" => Some('\u{2018}'),
            "rdquo" => Some('\u{201D}'),
            "ldquo" => Some('\u{201C}'),
            "mdash" => Some('\u{2014}'),
            "ndash" => Some('\u{2013}'),
            "hellip" => Some('\u{2026}'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verses_are_split_at_the_markers() {
        let html = r#"<div class="pi"><span class="yv-c">3</span><div class="s1 yv-h">A made-up heading</div>
<div class="p"><span class="yv-v" v="1"></span><span class="yv-vlbl">1</span>The lantern keeper &amp; his
dog walked.<span class="yv-n f"><span class="ft">a note</span></span></div>
<div class="q1"><span class="yv-v" v="2"></span><span class="yv-vlbl">2</span>&#8220;Rest,&#8221; she said</div><div class="q2">by the gate.</div>
<p><span class='yv-v' v='3-4'></span><span class="yv-vlbl">3-4</span>Two at once.<br/>End</p></div>"#;
        assert_eq!(
            verses_from_html(html),
            [
                (1, 1, "The lantern keeper & his dog walked.".to_string()),
                (
                    2,
                    2,
                    "\u{201C}Rest,\u{201D} she said by the gate.".to_string()
                ),
                (3, 4, "Two at once. End".to_string()),
            ]
        );
        assert_eq!(
            plain_text("Synthetic &copy-less\n  text  &#169; 2026"),
            "Synthetic &copy-less text © 2026"
        );
        assert!(verses_from_html("no markers").is_empty());
    }

    #[test]
    fn references_and_ids() {
        assert_eq!(
            usfm_verses("JHN.3.16-18"),
            [
                ("JHN".to_string(), 3, 16),
                ("JHN".to_string(), 3, 17),
                ("JHN".to_string(), 3, 18)
            ]
        );
        assert_eq!(usfm_verses("1jn.4.8"), [("1JN".to_string(), 4, 8)]);
        assert!(usfm_verses("JHN.3").is_empty());
        assert!(usfm_verses("JHN.0.1").is_empty(), "no chapter 0");
        assert!(usfm_verses("JHN.3.x").is_empty());
        assert_eq!(YouVersion::bible_id("yv-3034"), Some(3034));
        assert_eq!(YouVersion::bible_id("YV-12"), Some(12));
        assert_eq!(YouVersion::bible_id("KJV"), None);
        assert_eq!(YouVersion::bible_id("yv-"), None);
    }

    #[test]
    fn an_index_gives_the_versification() {
        let index: Index = serde_json::from_value(serde_json::json!({
            "text_direction": "ltr",
            "books": [
                {"id": "GEN", "title": "Genesis", "chapters": [
                    {"id": "1", "passage_id": "GEN.1", "verses": [
                        {"id": "1", "passage_id": "GEN.1.1"}, {"id": "2", "passage_id": "GEN.1.2"}]},
                    {"id": "2", "passage_id": "GEN.2", "verses": [{"id": "1", "passage_id": "GEN.2.1"}]}
                ], "intro": null},
                {"id": "JHN", "title": "", "chapters": [
                    {"id": "INTRO", "passage_id": "JHN.INTRO", "verses": []},
                    {"id": 1, "passage_id": "", "verses": [{"id": 1}, {"id": 2}, {"id": 3}]}
                ]}
            ]
        }))
        .unwrap();
        let b = books_of(&index);
        assert_eq!(b[0].chapters, [2, 1]);
        assert_eq!(
            (b[1].name.as_str(), b[1].chapters.as_slice()),
            ("John", &[3][..])
        );
    }

    #[test]
    fn not_configured_without_a_key_or_api() {
        let yv = YouVersion::new(&Options {
            api: None,
            built_in_key: Some("k".into()),
            data_dir: None,
        });
        assert!(!yv.configured());
        assert!(yv.translations().is_empty());
        let s = yv.status(false);
        assert_eq!(s.key, YouVersionKeySource::None);
        assert!(!s.persistent_cache);
        assert!(matches!(
            yv.get("yv-1"),
            Err(LookupError::Online(OnlineError::NotConfigured))
        ));
    }
}

/// Against the fake YouVersion ([`crate::fake`]): synthetic Bibles, no network.
#[cfg(test)]
mod online {
    use super::*;
    use crate::Scripture;
    use crate::fake::{self, FakeYouVersion};

    fn scripture(fake: &FakeYouVersion, key: Option<&str>, dir: Option<PathBuf>) -> Scripture {
        Scripture::default().with_youversion(Arc::new(YouVersion::new(&Options {
            api: Some(fake.api()),
            built_in_key: key.map(str::to_string),
            data_dir: dir,
        })))
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vesper-yv-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_keys_bibles_are_translations_and_passages_split_per_chapter() {
        let fake = FakeYouVersion::start();
        fake.page_size(1);
        let s = scripture(&fake, Some(fake::BUILT_IN_KEY), None);
        let list = s.translations();
        assert_eq!(list.len(), 1, "{list:?}");
        let t = &list[0];
        assert_eq!(
            (t.id.as_str(), t.abbreviation.as_str(), t.origin),
            ("yv-9001", "SYN", ScriptureOrigin::Online)
        );
        // The copyright notice, on one line, is the attribution.
        assert_eq!(
            t.attribution.as_deref(),
            Some("Synthetic text for tests. Not a real Bible.")
        );
        // Every request carried the key, and the listing asked for the key's Bibles only.
        let reqs = fake.requests();
        assert!(
            reqs.iter()
                .all(|r| r.key.as_deref() == Some(fake::BUILT_IN_KEY))
        );
        assert!(
            reqs.iter()
                .all(|r| !r.query.iter().any(|(k, _)| k == "all_available"))
        );

        let tr = s.get("YV-9001").unwrap();
        assert_eq!(tr.books()[1].chapters, [2, 4, 3]);
        // Across chapters: one request per chapter, John 1:2 and John 2:1-2.
        let p = tr.passage("John 1:2-2:2").unwrap();
        assert_eq!(p.label, "John 1:2\u{2013}2:2");
        assert_eq!(
            p.verses
                .iter()
                .map(|v| (v.chapter, v.verse))
                .collect::<Vec<_>>(),
            [(1, 2), (2, 1), (2, 2)]
        );
        assert_eq!(p.verses[0].text, fake::verse_text(9001, "JHN", 1, 2));
        assert_eq!(p.attribution, t.attribution);
        assert_eq!(
            fake.passages(),
            [("JHN.1.2".to_string(), 200), ("JHN.2.1-2".to_string(), 200)]
        );
        // Asked again (and a wider passage): only what isn't cached yet is fetched.
        tr.passage("John 1:2-2:2").unwrap();
        let whole = tr.passage("John 2").unwrap();
        assert_eq!(whole.verses.len(), 4);
        assert_eq!(fake.passages().last().unwrap().0, "JHN.2.3-4");
        tr.passage("John 3").unwrap();
        assert_eq!(fake.passages().last().unwrap().0, "JHN.3");
        // The headings and notes YouVersion can add were not asked for.
        let last = fake
            .requests()
            .into_iter()
            .rev()
            .find(|r| r.path.contains("passages"))
            .unwrap();
        assert!(
            last.query
                .contains(&("include_notes".into(), "false".into()))
        );
        assert!(last.query.contains(&("format".into(), "html".into())));

        // Search: YouVersion's hits with their text.
        let r = tr.search("keeper river", 50).unwrap();
        assert!(r.total >= 1 && r.hits.len() as u32 == r.total, "{r:?}");
        assert!(r.hits.iter().all(|h| h.text.contains("river")));
        // Status: the built-in key, the Bibles, the verses in memory, no disk cache.
        let st = s.youversion().unwrap().status(false);
        assert_eq!(st.key, YouVersionKeySource::BuiltIn);
        assert!(st.built_in && !st.persistent_cache && st.last_error.is_none());
        assert_eq!(st.bibles.len(), 1);
        assert_eq!(st.cached_verses, 8);
        let json = serde_json::to_string(&st).unwrap();
        assert!(!json.contains(fake::BUILT_IN_KEY));
    }

    #[test]
    fn combined_verses_come_once_and_for_either_verse() {
        let fake = FakeYouVersion::start();
        let s = scripture(&fake, Some(fake::BUILT_IN_KEY), None);
        let tr = s.get("yv-9001").unwrap();
        let both = format!(
            "{} {}",
            fake::verse_text(fake::SYNTHETIC, "GEN", 2, 1),
            fake::verse_text(fake::SYNTHETIC, "GEN", 2, 2)
        );
        let verses = |r: &str| -> Vec<(u32, String)> {
            let p = tr.passage(r).unwrap();
            p.verses.into_iter().map(|v| (v.verse, v.text)).collect()
        };
        // Verse 2 alone: the combined verse 1-2, not "the Bible lacks it".
        assert_eq!(verses("Genesis 2:2"), [(2, both.clone())]);
        assert_eq!(fake.passages(), [("GEN.2.2".to_string(), 200)]);
        // The chapter: the combined verse once, under its first verse, from the cache.
        assert_eq!(verses("Genesis 2"), [(1, both.clone())]);
        assert_eq!(verses("Genesis 2:1"), [(1, both)]);
        assert_eq!(fake.passages().len(), 1, "all cached");
        // A passage partly cached when the cache is cleared for what is fetched: the cached part
        // comes from the copy taken first, not from the cleared cache.
        let client = &s.youversion().unwrap().client;
        tr.passage("Genesis 1:1").unwrap();
        lock(&client.state).cap = Some(0);
        let p = tr.passage("Genesis 1:1-3").unwrap();
        assert_eq!(
            p.verses.iter().map(|v| v.verse).collect::<Vec<_>>(),
            [1, 2, 3],
            "{p:?}"
        );
        assert_eq!(fake.passages().last().unwrap().0, "GEN.1.2-3");
        // A chapter 0 (a search hit like `GEN.0.1`) is none, not a panic.
        let book = &tr.header.books[0];
        assert!(
            client
                .verses(fake::SYNTHETIC, book, &[(0, 1, 1)])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn failures_have_clear_messages_and_429_is_honoured() {
        let fake = FakeYouVersion::start();
        // A key YouVersion doesn't know.
        let s = scripture(&fake, Some("not-a-key"), None);
        assert!(s.translations().is_empty());
        let st = s.youversion().unwrap().status(false);
        assert!(
            st.last_error
                .as_deref()
                .unwrap()
                .contains("refused the app key (401)")
        );
        assert!(st.last_error_at.is_some());
        assert!(matches!(
            s.get("yv-9001"),
            Err(LookupError::Online(OnlineError::BadKey))
        ));
        // A Bible the key isn't licensed for.
        let s = scripture(&fake, Some(fake::BUILT_IN_KEY), None);
        match s.get("yv-9002").err().unwrap() {
            LookupError::Online(OnlineError::NotLicensed(name)) => assert_eq!(name, "Bible 9002"),
            e => panic!("{e:?}"),
        }
        // Rate limited: no request until Retry-After has passed.
        let tr = s.get("yv-9001").unwrap();
        fake.rate_limit(Some(30));
        let e = tr.passage("Gen 1:1").unwrap_err();
        assert_eq!(e, LookupError::Online(OnlineError::RateLimited(30)));
        assert!(e.to_string().contains("try again in 30 s"));
        fake.rate_limit(None);
        let before = fake.requests().len();
        assert!(matches!(
            tr.passage("Gen 1:2"),
            Err(LookupError::Online(OnlineError::RateLimited(s))) if s <= 30
        ));
        assert_eq!(fake.requests().len(), before);
        // Offline: a closed port.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}/v1", closed.local_addr().unwrap());
        drop(closed);
        let s = Scripture::default().with_youversion(Arc::new(YouVersion::new(&Options {
            api: Some(api),
            built_in_key: Some("k".into()),
            data_dir: None,
        })));
        assert!(s.translations().is_empty());
        let st = s.youversion().unwrap().status(false);
        assert!(st.last_error.unwrap().contains("can't reach YouVersion"));
    }

    #[test]
    fn the_churchs_key_overrides_the_built_in_one_and_is_kept() {
        let fake = FakeYouVersion::start();
        let dir = temp("church");
        let s = scripture(&fake, Some(fake::BUILT_IN_KEY), Some(dir.clone()));
        assert_eq!(s.translations().len(), 1);
        let yv = s.youversion().unwrap();
        yv.set_church_key(Some(format!("  {}  ", fake::CHURCH_KEY)))
            .unwrap();
        let list = s.translations();
        assert_eq!(
            list.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["yv-9001", "yv-9003"]
        );
        assert_eq!(
            fake.requests().last().unwrap().key.as_deref(),
            Some(fake::CHURCH_KEY)
        );
        // Spanish book names; references parse in them.
        let es = s.get("yv-9003").unwrap();
        assert_eq!(
            es.parse_feedback("Juan 2:1").label.as_deref(),
            Some("Juan 2:1")
        );
        assert_eq!(yv.status(false).key, YouVersionKeySource::Church);
        let saved = std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap();
        assert!(saved.contains(fake::CHURCH_KEY));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(SETTINGS_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        // Read again after a restart.
        let again = scripture(&fake, None, Some(dir.clone()));
        assert_eq!(
            again.youversion().unwrap().status(false).key,
            YouVersionKeySource::Church
        );
        // Removed: the built-in key again.
        yv.set_church_key(Some(String::new())).unwrap();
        assert_eq!(yv.status(false).key, YouVersionKeySource::BuiltIn);
        assert_eq!(s.translations().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
