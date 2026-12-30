//! Server identity, pairing, and who a request comes from.
//!
//! - **Identity:** `<data>/machine/server.json` = `{id, name}`, created on first run (name =
//!   the host name). Edit `name` there to rename the server.
//! - **Who needs a credential:** requests from 127.0.0.1 / ::1 are trusted (the control app on
//!   the server machine itself) unless the server runs with `--no-trust-localhost`, and not
//!   for a web page from elsewhere open in a browser there ([`local_origin`]), nor for a
//!   request addressed to any host name but the machine's own ([`local_host`]). Every
//!   other client pairs once and then sends its key (`Authorization: Bearer <key>`, or the
//!   `token` query parameter for the WebSocket, which browsers cannot add headers to).
//! - **Pairing** (README, "Site access and pairing"): the server's **rolling code** shows in
//!   its log and at `GET /api/v1/site/pairing-code` (the server machine and the site's
//!   admins). It rotates when used (at once, so it pairs one client), every 10 minutes, and
//!   after [`WRONG_CODES_PER_CODE`] wrong codes from any addresses; each rotation is told
//!   ([`Auth::set_on_change`]). It gives the role [`Site::rolling_role`]: admin until the site
//!   is set up, operator after. One-time codes an admin mints with a role are the site's
//!   ([`crate::Site::take_minted_code`]), checked here first. At a machine of another
//!   server's site (a relay) the code shown is the one the site's Site Manager gives it
//!   instead ([`crate::pairing`]), and this server's own isn't used or logged
//!   ([`Auth::set_local_code_shown`]). Pair attempts are limited to 5 per minute per IP
//!   address ([`PerIp`]).
//! - **Checking:** every request's key is checked locally by the site module
//!   ([`crate::Site::verify`]): the site's signature, the audience, the key's revocation
//!   (which the site pushes to every machine), and at the site's server its PC.

use crate::Site;
use protocol::{ApiError, ErrorCode, PairingCodeKind, PcRole, SitePairingCode};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

/// How long a pairing code is valid.
pub const CODE_LIFETIME: Duration = Duration::from_secs(600);
/// Pair attempts allowed per IP address per minute.
pub const PAIR_ATTEMPTS_PER_MINUTE: usize = 5;
/// Wrong codes (from any addresses) after which the code changes.
pub const WRONG_CODES_PER_CODE: usize = 10;
/// A paired client's key name: this, then the client's name (at most [`KEY_NAME_MAX`]
/// characters in all, IDN's limit). An app key a Launcher's pairing makes is named after its
/// app instead ([`app_key_name`]).
pub const KEY_NAME_PREFIX: &str = "Oriel – ";
/// The longest key name IDN takes.
pub const KEY_NAME_MAX: usize = 60;

/// The server's persistent identity (`<data>/machine/server.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// Stable ID.
    pub id: Uuid,
    /// Display name.
    pub name: String,
}

/// A paired client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    /// Its id: the key's id (a token's user).
    pub id: String,
    /// Its name (the key's: `Oriel – Booth laptop`).
    pub name: String,
    /// The session token it sent (`X-Vesper-Session`), unchecked: the site looks it up.
    pub session: Option<String>,
}

/// A request extension the server adds to `PUT /api/v1/site/name` and
/// `PUT /api/v1/site/admin-password` only: the request has no key and comes from the server
/// machine (loopback, addressed to a local host name, not a web page from elsewhere), which the
/// server doesn't trust (`--no-trust-localhost`). It may name a site that was never named (the
/// Launcher's first-run setup, [`crate::naming`]) and reset the admin password, nothing else.
#[derive(Clone, Copy, Debug)]
pub struct MachineRequest;

/// How a request is authenticated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// From the server machine (trusted).
    Local,
    /// A paired client.
    Paired(Client),
    /// Neither.
    Unpaired,
}

impl Access {
    /// Local or paired.
    pub fn allowed(&self) -> bool {
        !matches!(self, Access::Unpaired)
    }

    /// From the server machine itself.
    pub fn is_local(&self) -> bool {
        matches!(self, Access::Local)
    }

    /// The protocol's view.
    pub fn status(&self) -> protocol::AuthStatus {
        match self {
            Access::Local => protocol::AuthStatus::Local,
            Access::Paired(_) => protocol::AuthStatus::Paired,
            Access::Unpaired => protocol::AuthStatus::Unpaired,
        }
    }
}

struct Code {
    code: String,
    created: Instant,
    /// Wrong codes typed during this code's life (from any addresses).
    wrong: usize,
}

impl Code {
    fn new() -> Code {
        Code {
            code: new_code(),
            created: Instant::now(),
            wrong: 0,
        }
    }
}

/// The window of [`PerIp`].
const RATE_WINDOW: Duration = Duration::from_secs(60);

/// Attempts per IP address in the last minute (pair attempts here, sign-ins in the site).
/// Addresses without one in the last minute are forgotten (looked for once a minute), so the
/// map holds the addresses of the last two minutes at most, not every one ever seen.
#[derive(Default)]
pub struct PerIp {
    by_ip: HashMap<IpAddr, VecDeque<Instant>>,
    pruned: Option<Instant>,
}

impl PerIp {
    /// One more attempt from `ip`, unless it made `max` in the last minute already (`false`:
    /// not counted).
    pub fn attempt(&mut self, ip: IpAddr, max: usize) -> bool {
        let now = Instant::now();
        if self
            .pruned
            .is_none_or(|t| now.duration_since(t) >= RATE_WINDOW)
        {
            self.by_ip.retain(|_, q| {
                q.back()
                    .is_some_and(|t| now.duration_since(*t) < RATE_WINDOW)
            });
            self.pruned = Some(now);
        }
        let q = self.by_ip.entry(ip).or_default();
        while q
            .front()
            .is_some_and(|t| now.duration_since(*t) >= RATE_WINDOW)
        {
            q.pop_front();
        }
        if q.len() >= max {
            return false;
        }
        q.push_back(now);
        true
    }

    /// How many addresses are kept.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.by_ip.len()
    }

    /// Makes every attempt so far `d` older.
    #[cfg(test)]
    fn age(&mut self, d: Duration) {
        for t in self.by_ip.values_mut().flat_map(|q| q.iter_mut()) {
            *t = t.checked_sub(d).unwrap();
        }
        self.pruned = self.pruned.map(|t| t.checked_sub(d).unwrap());
    }
}

/// A code typed in a pairing that was right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeUse {
    /// The rolling code (its role: [`Site::rolling_role`]).
    Rolling,
    /// A minted code, with its role.
    Minted(PcRole),
}

/// Told when the rolling code changes.
type OnChange = Box<dyn Fn() + Send + Sync>;

/// Identity and the rolling pairing code.
pub struct Auth {
    identity: Identity,
    trust_localhost: bool,
    code: Mutex<Code>,
    /// Told when the code changes ([`Auth::set_on_change`]).
    on_change: OnceLock<OnChange>,
    /// This server's own code is the one shown (not at a relay).
    shown: AtomicBool,
    attempts: Mutex<PerIp>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cryptographically random bytes.
fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the operating system's random source failed");
    b
}

fn new_code() -> String {
    let n = u32::from_le_bytes(random_bytes::<4>()) % 1_000_000;
    format!("{n:06}")
}

/// Constant-time string comparison (equal lengths are compared in full).
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Writes a file atomically and durably (flushed before and after the rename).
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    vesper_core::fs::write_atomic(path, bytes)
}

/// Is this address the machine itself?
pub fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// A browser page's `Origin` that may act as the server machine itself: the desktop app's
/// pages (`tauri://localhost`, `http(s)://tauri.localhost`) and pages of this machine
/// (`localhost`, a loopback address; any port). Any other page (`null` too) open in a browser
/// on the server machine is someone else's: it needs a key, like a remote client.
pub fn local_origin(origin: &str) -> bool {
    if origin == "tauri://localhost" {
        return true;
    }
    origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .is_some_and(local_host)
}

/// A request's `Host` (`name[:port]`) that may be the server machine itself: `localhost`,
/// `tauri.localhost` or a loopback address (any port). A request to any other name, even
/// one that resolves to this machine (a DNS-rebinding page sends no `Origin` for its own
/// reads), is a remote client's: it needs a key.
pub fn local_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        // `[::1]:8080`
        Some(v6) => match v6.split_once(']') {
            Some((h, port)) if port.is_empty() || port.starts_with(':') => h,
            _ => return false,
        },
        None => match host.split_once(':') {
            Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
            Some(_) => return false,
            None => host,
        },
    };
    let name = name.strip_suffix('.').unwrap_or(name);
    name.eq_ignore_ascii_case("localhost")
        || name.eq_ignore_ascii_case("tauri.localhost")
        || name.parse::<IpAddr>().is_ok_and(is_loopback)
}

/// The site key name for a client named `client` (`Oriel – Booth laptop`), within IDN's
/// 60 characters. An empty name becomes `client at <ip>`.
pub fn key_name(client: &str, ip: IpAddr) -> String {
    app_key_name(protocol::PcApp::Oriel, client, ip)
}

/// The name of PC `client`'s key for `app` (`Transept – Booth laptop`), within IDN's 60
/// characters. An empty name becomes `client at <ip>`.
pub fn app_key_name(app: protocol::PcApp, client: &str, ip: IpAddr) -> String {
    let client = match client.trim() {
        "" => format!("client at {ip}"),
        n => n.chars().filter(|c| !c.is_control()).collect(),
    };
    format!("{} – {client}", app.name())
        .chars()
        .take(KEY_NAME_MAX)
        .collect::<String>()
        .trim_end()
        .to_string()
}

impl Auth {
    /// Loads (or creates) the identity from `<data>/machine/`.
    pub fn load(data_dir: &Path, trust_localhost: bool) -> anyhow::Result<Auth> {
        let machine = data_dir.join("machine");
        let id_path = machine.join("server.json");
        let identity = match std::fs::read(&id_path) {
            Ok(b) => serde_json::from_slice::<Identity>(&b).map_err(|e| {
                anyhow::anyhow!("{} is not a valid server identity: {e}", id_path.display())
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let host = gethostname::gethostname()
                    .to_string_lossy()
                    .trim()
                    .to_string();
                let identity = Identity {
                    id: Uuid::new_v4(),
                    name: if host.is_empty() {
                        protocol::PRODUCT_NAME.to_string()
                    } else {
                        host
                    },
                };
                write_atomic(&id_path, &serde_json::to_vec_pretty(&identity)?)?;
                tracing::info!(id = %identity.id, name = %identity.name, "created server identity {}", id_path.display());
                identity
            }
            Err(e) => return Err(anyhow::anyhow!("reading {}: {e}", id_path.display())),
        };
        Ok(Auth {
            identity,
            trust_localhost,
            code: Mutex::new(Code::new()),
            on_change: OnceLock::new(),
            shown: AtomicBool::new(true),
            attempts: Mutex::new(PerIp::default()),
        })
    }

    /// Server identity.
    pub fn identity(&self) -> Identity {
        self.identity.clone()
    }

    /// Whether localhost is trusted.
    pub fn trusts_localhost(&self) -> bool {
        self.trust_localhost
    }

    /// The current rolling code (rotated first when expired), giving `role`.
    pub fn pairing_code(&self, role: PcRole) -> SitePairingCode {
        self.rotate_if_expired();
        let c = lock(&self.code);
        SitePairingCode {
            code: c.code.clone(),
            role,
            kind: PairingCodeKind::Rolling,
            expires_in_seconds: CODE_LIFETIME.saturating_sub(c.created.elapsed()).as_secs(),
            id: None,
            made_by: None,
        }
    }

    /// `f` is called each time the rolling code changes (once; later calls are ignored).
    pub fn set_on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_change.set(Box::new(f));
    }

    fn told(&self) {
        if let Some(f) = self.on_change.get() {
            f();
        }
    }

    /// Rotates the code when it has expired (and logs the new one).
    pub fn rotate_if_expired(&self) {
        let expired = lock(&self.code).created.elapsed() >= CODE_LIFETIME;
        if expired {
            self.rotate();
        }
    }

    fn rotate(&self) {
        *lock(&self.code) = Code::new();
        self.log_pairing_code();
        self.told();
    }

    /// Whether this server's own code is the one shown: not while it relays pairings to its
    /// site's server, which gives it a code of the site's ([`crate::Site::relay_code`]);
    /// then it isn't logged. Shown again, a new one is made and logged.
    pub fn set_local_code_shown(&self, shown: bool) {
        let was = self.shown.swap(shown, Ordering::SeqCst);
        if shown && !was {
            self.rotate();
        }
    }

    /// Logs the current pairing code (when it is the one shown).
    pub fn log_pairing_code(&self) {
        if !self.shown.load(Ordering::SeqCst) {
            return;
        }
        let c = lock(&self.code).code.clone();
        tracing::info!("pairing code: {c} (valid 10 minutes or until used)");
    }

    /// Who is making a request: a client with a site key (checked by the site, here), the
    /// server machine itself, or no one paired.
    pub fn classify(&self, site: &Site, ip: IpAddr, token: Option<&str>) -> Access {
        if let Some(t) = token.filter(|t| !t.is_empty())
            && t.starts_with(idn_open_protocol::trust::token::PREFIX)
            && let Some(c) = site.verify(t)
        {
            return Access::Paired(c);
        }
        // Signed in with the admin password, without a key.
        if let Some(c) = token.and_then(|t| site.login_client(t)) {
            return Access::Paired(c);
        }
        if self.trust_localhost && is_loopback(ip) {
            Access::Local
        } else {
            Access::Unpaired
        }
    }

    /// Pairing: checks the rate limit and the code, if one was typed (`Ok(None)`: none, the
    /// pairing waits for approval). A minted code of the site's is looked for first
    /// ([`Site::take_minted_code`]), then the rolling code. A right code is used up here, at
    /// once, so it pairs one client even when sent twice at the same time (and stays used up
    /// if the pairing then fails: the next is shown). After [`WRONG_CODES_PER_CODE`] wrong
    /// codes from any addresses, the rolling code changes (minted ones stay).
    pub fn check_code(
        &self,
        site: &Site,
        ip: IpAddr,
        code: Option<&str>,
    ) -> Result<Option<CodeUse>, ApiError> {
        self.pair_attempt(ip)?;
        let Some(code) = code.map(str::trim).filter(|c| !c.is_empty()) else {
            return Ok(None);
        };
        if let Some(role) = site.take_minted_code(code) {
            tracing::info!(%ip, role = ?role, "a minted pairing code used");
            return Ok(Some(CodeUse::Minted(role)));
        }
        self.rotate_if_expired();
        let mut c = lock(&self.code);
        if same(code, &c.code) {
            *c = Code::new();
            drop(c);
            tracing::info!(%ip, "pairing code used");
            self.log_pairing_code();
            self.told();
            return Ok(Some(CodeUse::Rolling));
        }
        c.wrong += 1;
        let changed = c.wrong >= WRONG_CODES_PER_CODE;
        if changed {
            *c = Code::new();
        }
        drop(c);
        tracing::warn!(%ip, "pairing attempt with a wrong code");
        if changed {
            tracing::warn!(
                "{WRONG_CODES_PER_CODE} wrong pairing codes were tried: the pairing code changed"
            );
            self.log_pairing_code();
            self.told();
        }
        Err(ApiError::new(
            ErrorCode::Unauthorized,
            "wrong or expired pairing code",
        ))
    }

    /// One pair attempt from `ip`: refused past [`PAIR_ATTEMPTS_PER_MINUTE`] in a minute (also
    /// at a relay, which passes the code on unchecked).
    pub fn pair_attempt(&self, ip: IpAddr) -> Result<(), ApiError> {
        if !lock(&self.attempts).attempt(ip, PAIR_ATTEMPTS_PER_MINUTE) {
            tracing::warn!(%ip, "pairing rate limit hit");
            return Err(ApiError::new(
                ErrorCode::RateLimited,
                "too many pairing attempts; wait a minute",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
impl Auth {
    /// How many addresses the pair rate limit keeps.
    fn attempts_tracked(&self) -> usize {
        lock(&self.attempts).len()
    }

    /// Makes every pair attempt so far `d` older.
    fn age_attempts(&self, d: Duration) {
        lock(&self.attempts).age(d);
    }
}

/// RFC 3339 UTC timestamp (`2026-10-19T09:30:00Z`); `seconds: false` truncates to minutes.
pub fn rfc3339(t: SystemTime, seconds: bool) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, mi, s) = (
        rem / 3600,
        rem % 3600 / 60,
        if seconds { rem % 60 } else { 0 },
    );
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn timestamps() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_792_402_245); // date -u -d @1792402245
        assert_eq!(rfc3339(t, true), "2026-10-19T09:30:45Z");
        assert_eq!(rfc3339(t, false), "2026-10-19T09:30:00Z");
        assert_eq!(
            rfc3339(SystemTime::UNIX_EPOCH, true),
            "1970-01-01T00:00:00Z"
        );
    }

    #[test]
    fn codes_and_tokens() {
        let c = new_code();
        assert_eq!(c.len(), 6);
        assert!(c.chars().all(|c| c.is_ascii_digit()));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
        assert!(is_loopback("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_loopback("192.0.2.2".parse().unwrap()));
        for o in [
            "tauri://localhost",
            "http://tauri.localhost",
            "https://tauri.localhost",
            "http://localhost:5173",
            "http://127.0.0.1",
            "http://[::1]:8080",
        ] {
            assert!(local_origin(o), "{o}");
        }
        for o in [
            "null",
            "http://attacker.example",
            "http://localhost.attacker.example",
            "http://127.0.0.1.attacker.example",
            "http://[::1].attacker.example",
            "http://192.0.2.2:5555",
            "file://",
            "tauri://localhost.attacker.example",
        ] {
            assert!(!local_origin(o), "{o}");
        }
        for h in [
            "localhost",
            "LOCALHOST:5555",
            "localhost.:5555",
            "127.0.0.1:5555",
            "127.0.0.2",
            "[::1]:5555",
            "[::1]",
            "tauri.localhost",
        ] {
            assert!(local_host(h), "{h}");
        }
        for h in [
            "oriel.test:5621",
            "oriel.test",
            "localhost.attacker.example",
            "127.0.0.1.attacker.example:5555",
            "192.0.2.2:5555",
            "[::1].attacker.example",
            "localhost:x",
            "",
        ] {
            assert!(!local_host(h), "{h}");
        }
        let ip = "192.0.2.7".parse().unwrap();
        assert_eq!(key_name(" Booth laptop ", ip), "Oriel – Booth laptop");
        assert_eq!(key_name("", ip), "Oriel – client at 192.0.2.7");
        assert!(key_name("x", ip).starts_with(KEY_NAME_PREFIX));
        assert_eq!(
            app_key_name(protocol::PcApp::Transept, " Booth laptop ", ip),
            "Transept – Booth laptop"
        );
        let long = key_name(&"x".repeat(100), ip);
        assert_eq!(long.chars().count(), KEY_NAME_MAX);
    }

    /// A scratch data folder for an `Auth`.
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vesper-auth-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A site (no Site Manager) for the minted codes.
    fn site(dir: &Path) -> std::sync::Arc<Site> {
        let (tx, _) = tokio::sync::broadcast::channel(4);
        Site::load(dir, "Booth", crate::SiteConfig::off(), tx).unwrap()
    }

    /// The `n`th address of 2001:db8::/32 (documentation addresses).
    fn v6(n: u32) -> IpAddr {
        IpAddr::V6(std::net::Ipv6Addr::new(
            0x2001,
            0xdb8,
            0,
            0,
            0,
            0,
            (n >> 16) as u16,
            n as u16,
        ))
    }

    /// Guessing from many addresses (one try each, under the per-address limit): after
    /// [`WRONG_CODES_PER_CODE`] wrong codes the code changes, so a guesser can't try much of
    /// the 10^6 codes during one code's life.
    #[test]
    fn many_wrong_codes_from_many_addresses_change_the_code() {
        let dir = scratch("guess");
        let auth = Auth::load(&dir, true).unwrap();
        let site = site(&dir);
        let code = auth.pairing_code(PcRole::Admin).code;
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for n in 0..WRONG_CODES_PER_CODE {
            assert!(auth.check_code(&site, v6(n as u32), Some(wrong)).is_err());
        }
        assert_ne!(
            auth.pairing_code(PcRole::Admin).code,
            code,
            "the code changed"
        );
        // The per-address limit stays.
        let ip = v6(999);
        let wrong = "x";
        for _ in 0..PAIR_ATTEMPTS_PER_MINUTE {
            let e = auth.check_code(&site, ip, Some(wrong)).unwrap_err();
            assert_eq!(e.code, ErrorCode::Unauthorized);
        }
        let e = auth.check_code(&site, ip, Some(wrong)).unwrap_err();
        assert_eq!(e.code, ErrorCode::RateLimited);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A right code is used up at once: the same code a second time is wrong.
    #[test]
    fn a_code_works_once() {
        let dir = scratch("once");
        let auth = Auth::load(&dir, true).unwrap();
        let site = site(&dir);
        let code = auth.pairing_code(PcRole::Admin).code;
        assert!(matches!(
            auth.check_code(&site, v6(1), Some(&code)),
            Ok(Some(CodeUse::Rolling))
        ));
        assert_ne!(auth.pairing_code(PcRole::Admin).code, code);
        assert!(auth.check_code(&site, v6(2), Some(&code)).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The addresses that tried to pair are forgotten once their minute is over: the map
    /// doesn't grow with every address ever seen.
    #[test]
    fn the_pair_rate_limit_forgets_old_addresses() {
        let dir = scratch("prune");
        let auth = Auth::load(&dir, true).unwrap();
        let site = site(&dir);
        for n in 0..1000 {
            auth.check_code(&site, v6(n), None).unwrap();
        }
        assert_eq!(auth.attempts_tracked(), 1000);
        auth.age_attempts(Duration::from_secs(61));
        auth.check_code(&site, v6(5000), None).unwrap();
        assert_eq!(
            auth.attempts_tracked(),
            1,
            "only the address of the last minute"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
