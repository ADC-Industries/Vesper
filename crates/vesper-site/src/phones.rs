//! The site's phones (README, "The site's phones"; protocol `phones`): who they are. What a
//! phone may do is its program's (today the sound desk's: `vesper-desk`, `voice`); no program
//! has to run for the phones to be here.
//!
//! - **One row per phone** (`site.json` `phones`, at the site's server): its name, its
//!   credential's hash, its pairing code's hash while one waits, its expiry. Its name in the
//!   site is `phone:<id>`: IDN Voice and the desk know it by that, and its tokens are issued
//!   to it.
//! - **Pairing**: [`Site::add_phone`] makes the row and its code; the phone sends the code
//!   ([`Site::enrol_phone`], no key; wrong ones counted per address) and gets a credential,
//!   once. The credential opens [`Site::phone_of`] and nothing else: it is no key of the site.
//!   A tablet's browser pairs the same way, on the server's mix page; it gets no tokens.
//! - **Who may**: a new phone with its name, and a new code for one that never paired, operators
//!   (they are adding it); everything else about a phone, admins.
//! - **An end** (archived, removed, a new code, an expiry passed) is an end at once: the row is
//!   changed first, then the phone's tokens are withdrawn (Voice and the desk drop it), then
//!   every program that follows [`Site::phones_watch`] hears of it.

use super::*;
use protocol::{
    AddPhone, MIX_PAGE, PHONE_CODE_ALPHABET, PHONE_CODE_LEN, PHONE_CODE_SECONDS,
    PHONE_ENROL_PER_MINUTE, PHONE_MAX_NAME, PHONES_MAX, PatchPhone, Phone, PhoneDesk, PhoneEnrol,
    PhoneEnrolled, PhoneExpiry, PhoneKind, PhonePairing, PhoneSession, PhoneState, phone_user,
};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

/// A phone's credential starts with this.
const CREDENTIAL_PREFIX: &str = "vph1.";

/// How long a phone's tokens live (IDN's most: 12 hours).
const TOKEN_LIFE: Duration = Duration::from_secs(12 * 3600);

/// "Last seen" of a phone that stays connected is written no more often than this.
const SEEN_EVERY_MS: u64 = 60_000;

/// A phone in `site.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct KeptPhone {
    name: String,
    #[serde(default)]
    kind: PhoneKind,
    state: PhoneState,
    created_ms: u64,
    /// When it last paired (kept with a new code: it isn't a new phone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paired_ms: Option<u64>,
    /// The waiting code's SHA-256 (hex, of the code without its dash, in capitals).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code_expires_ms: Option<u64>,
    /// The credential's secret's SHA-256 (hex).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_ms: Option<u64>,
    #[serde(default)]
    on_expiry: PhoneExpiry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_seen_ms: Option<u64>,
}

impl KeptPhone {
    fn view(&self, id: &str) -> Phone {
        Phone {
            id: id.to_string(),
            name: self.name.clone(),
            user: phone_user(id),
            kind: self.kind,
            state: self.state,
            created_ms: self.created_ms,
            paired_ms: self.paired_ms,
            code_expires_ms: self.code_expires_ms,
            expires_ms: self.expires_ms,
            on_expiry: self.on_expiry,
            model: self.model.clone(),
            last_seen_ms: self.last_seen_ms,
            connected: false,
            mixes: None,
            packs: None,
        }
    }

    /// Its adding isn't finished: no phone ever used it.
    fn never_paired(&self) -> bool {
        self.state == PhoneState::Pending && self.paired_ms.is_none()
    }

    /// Off, and kept.
    fn archive(&mut self) {
        self.state = PhoneState::Archived;
        self.code_hash = None;
        self.code_expires_ms = None;
    }

    /// Waits for `code` until `expires`; the credential it had is no longer one.
    fn wait_for(&mut self, code: &str, now: u64, expires: u64) {
        self.state = PhoneState::Pending;
        self.code_hash = Some(sha_hex(code));
        self.code_expires_ms = Some(expires);
        self.secret_hash = None;
        // (A passed expiry would archive it again at once.)
        self.expires_ms = self.expires_ms.filter(|e| *e > now);
    }
}

/// Wrong pairing codes per address in the current minute.
#[derive(Default)]
pub(crate) struct Tries {
    by_addr: HashMap<IpAddr, (Instant, u32)>,
}

impl Tries {
    /// Whether `addr` may try now (fewer than [`PHONE_ENROL_PER_MINUTE`] wrong ones in its
    /// minute).
    fn allowed(&mut self, addr: IpAddr) -> bool {
        let now = Instant::now();
        self.by_addr
            .retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(60));
        self.by_addr
            .get(&addr)
            .is_none_or(|(_, n)| *n < PHONE_ENROL_PER_MINUTE)
    }

    fn wrong(&mut self, addr: IpAddr) {
        let e = self.by_addr.entry(addr).or_insert((Instant::now(), 0));
        e.1 += 1;
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the operating system's random source failed");
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha_hex(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

/// `N` characters of `alphabet`, which has 32 of them (so none is likelier than another).
fn word<const N: usize>(alphabet: &str) -> String {
    let a = alphabet.as_bytes();
    debug_assert_eq!(a.len(), 32);
    random::<N>()
        .iter()
        .map(|x| a[usize::from(*x) % a.len()] as char)
        .collect()
}

fn new_id() -> String {
    word::<10>("abcdefghijkmnpqrstuvwxyz23456789")
}

fn new_code() -> String {
    word::<PHONE_CODE_LEN>(PHONE_CODE_ALPHABET)
}

/// A code as typed, made comparable: capitals, no dashes or spaces.
fn normal_code(code: &str) -> String {
    code.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A code shown to people: `XXXXX-XXXXX`.
fn shown_code(code: &str) -> String {
    let (a, b) = code.split_at(code.len() / 2);
    format!("{a}-{b}")
}

/// What the QR code of `code` holds, for a phone that reaches this server at `server`: the
/// app's link, or for a browser the mix page's address (the code after the `#`: a browser sends
/// that part to nobody).
fn pairing_link(kind: PhoneKind, server: &str, code: &str) -> String {
    match kind {
        PhoneKind::Phone => format!("vesper-herald://pair?server={server}&code={code}"),
        PhoneKind::Browser => format!("http://{server}{MIX_PAGE}#{code}"),
    }
}

fn checked_name(name: &str) -> Result<String, ApiError> {
    let n = name.trim();
    let len = n.chars().count();
    if len == 0 || len > PHONE_MAX_NAME || n.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "name",
            format!("a phone's name is 1 to {PHONE_MAX_NAME} characters"),
        ));
    }
    Ok(n.to_string())
}

fn no_phone(id: &str) -> ApiError {
    api_err(ErrorCode::NotFound, format!("no phone \"{id}\""))
}

/// The first "New phone N" ("New browser N") no phone is called.
fn free_name(kind: PhoneKind, phones: &BTreeMap<String, KeptPhone>) -> String {
    let what = match kind {
        PhoneKind::Phone => "phone",
        PhoneKind::Browser => "browser",
    };
    (1..)
        .map(|n| format!("New {what} {n}"))
        .find(|n| phones.values().all(|p| p.name != *n))
        .unwrap_or_default()
}

impl Site {
    /// The phones, by name, archived ones too (`connected`, `mixes` and `packs` are the
    /// programs' to say).
    pub fn phones(&self) -> Vec<Phone> {
        let mut out: Vec<Phone> = {
            let st = lock(&self.state);
            st.stored.phones.iter().map(|(id, p)| p.view(id)).collect()
        };
        out.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        out
    }

    /// Grows with every change of the phones (not with when they were last seen).
    pub fn phones_watch(&self) -> watch::Receiver<u64> {
        self.phones_changed.subscribe()
    }

    fn phones_did_change(&self) {
        self.phones_changed.send_modify(|n| *n += 1);
        self.changed([SitePart::Phones]);
    }

    /// Changes phone `id` for `actor`, who needs `least` of the row: saved, written in the
    /// audit as `action`, everyone told. The phone then. `f` may refuse.
    fn change_phone(
        &self,
        actor: &Actor,
        id: &str,
        action: &str,
        detail: Value,
        least: impl Fn(&KeptPhone) -> Role,
        f: impl FnOnce(&mut KeptPhone) -> Result<(), ApiError>,
    ) -> Result<Phone, ApiError> {
        let mut detail = detail;
        detail["phone"] = json!(id);
        let r = (|| {
            let row = lock(&self.state).stored.phones.get(id).cloned();
            let needs = row.as_ref().map_or(Role::Operator, &least);
            self.require(actor, needs)?;
            self.running()?;
            let mut st = lock(&self.state);
            let p = st.stored.phones.get_mut(id).ok_or_else(|| no_phone(id))?;
            if least(p) > needs {
                return Err(api_err(
                    ErrorCode::Conflict,
                    format!("{} paired just now", p.name),
                ));
            }
            let before = p.clone();
            if let Err(e) = f(p) {
                *p = before;
                return Err(e);
            }
            detail["name"] = json!(p.name);
            let now = p.view(id);
            let new = *p != before;
            if new {
                self.save(&st);
            }
            Ok((now, new))
        })();
        let error = r.as_ref().err().map(|e| e.message.clone());
        self.audit(actor, action, &detail, error.as_deref());
        let (now, new) = r?;
        if new {
            self.phones_did_change();
        }
        Ok(now)
    }

    /// `POST /api/v1/phones` (operators): a new phone, waiting for its pairing code. `server`:
    /// where the phone reaches this server, for the QR code.
    pub fn add_phone(
        &self,
        actor: &Actor,
        want: &AddPhone,
        server: &str,
    ) -> Result<PhonePairing, ApiError> {
        let (id, code) = (new_id(), new_code());
        let now = now_ms();
        let expires = now + PHONE_CODE_SECONDS * 1000;
        let r = (|| {
            self.require(actor, Role::Operator)?;
            self.running()?;
            let name = want.name.as_deref().map(checked_name).transpose()?;
            let kind = want.kind.unwrap_or_default();
            let mut st = lock(&self.state);
            let phones = &mut st.stored.phones;
            if phones.len() >= PHONES_MAX {
                return Err(api_err(
                    ErrorCode::Conflict,
                    format!(
                        "a site pairs at most {PHONES_MAX} phones and browsers (archived ones counted): remove one first"
                    ),
                ));
            }
            let mut p = KeptPhone {
                name: name.unwrap_or_else(|| free_name(kind, phones)),
                kind,
                created_ms: now,
                ..KeptPhone::default()
            };
            p.wait_for(&code, now, expires);
            let view = p.view(&id);
            phones.insert(id.clone(), p);
            self.save(&st);
            Ok(view)
        })();
        self.audit(
            actor,
            "phone/add",
            &json!({"phone": id, "name": r.as_ref().ok().map(|p| p.name.clone())}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        let phone = r?;
        self.phones_did_change();
        Ok(pairing(phone, &code, server, expires))
    }

    /// `POST /api/v1/phones/{id}/code` (admins; operators for one that never paired): a new
    /// pairing code. The credential the phone had ends at once.
    pub fn new_phone_code(
        &self,
        actor: &Actor,
        id: &str,
        server: &str,
    ) -> Result<PhonePairing, ApiError> {
        let code = new_code();
        let now = now_ms();
        let expires = now + PHONE_CODE_SECONDS * 1000;
        let phone = self.change_phone(
            actor,
            id,
            "phone/code",
            json!({}),
            |p| {
                if p.never_paired() {
                    Role::Operator
                } else {
                    Role::Admin
                }
            },
            |p| {
                p.wait_for(&code, now, expires);
                Ok(())
            },
        )?;
        self.end_phone_tokens(id);
        Ok(pairing(phone, &code, server, expires))
    }

    /// `PATCH /api/v1/phones/{id}` (admins): its name, its expiry.
    pub fn patch_phone(
        &self,
        actor: &Actor,
        id: &str,
        want: &PatchPhone,
    ) -> Result<Phone, ApiError> {
        let name = want.name.as_deref().map(checked_name).transpose()?;
        self.change_phone(
            actor,
            id,
            "phone/update",
            json!(want),
            |_| Role::Admin,
            |p| {
                if let Some(n) = name {
                    p.name = n;
                }
                if let Some(e) = want.expires_ms {
                    p.expires_ms = e;
                }
                if let Some(o) = want.on_expiry {
                    p.on_expiry = o;
                }
                Ok(())
            },
        )
    }

    /// `POST /api/v1/phones/{id}/archive` (admins): off, and kept.
    pub fn archive_phone(&self, actor: &Actor, id: &str) -> Result<Phone, ApiError> {
        let p = self.change_phone(
            actor,
            id,
            "phone/archive",
            json!({}),
            |_| Role::Admin,
            |p| {
                p.archive();
                Ok(())
            },
        )?;
        self.end_phone_tokens(id);
        Ok(p)
    }

    /// `POST /api/v1/phones/{id}/reactivate` (admins): an archived phone is on again with the
    /// credential it had. A passed expiry is taken off. `409` for one that isn't archived, or
    /// that has no credential (it needs a new code).
    pub fn reactivate_phone(&self, actor: &Actor, id: &str) -> Result<Phone, ApiError> {
        let now = now_ms();
        self.change_phone(
            actor,
            id,
            "phone/reactivate",
            json!({}),
            |_| Role::Admin,
            |p| {
                let no = |why: String| Err(api_err(ErrorCode::Conflict, why));
                if p.state != PhoneState::Archived {
                    return no(format!("{} isn't archived", p.name));
                }
                if p.secret_hash.is_none() {
                    return no(format!(
                        "{} isn't paired with a phone: give it a new pairing code",
                        p.name
                    ));
                }
                p.state = PhoneState::Active;
                p.expires_ms = p.expires_ms.filter(|e| *e > now);
                Ok(())
            },
        )
    }

    /// `DELETE /api/v1/phones/{id}` (admins): gone from the site, and so from every program.
    pub fn remove_phone(&self, actor: &Actor, id: &str) -> Result<(), ApiError> {
        let r = (|| {
            self.require(actor, Role::Admin)?;
            self.running()?;
            let mut st = lock(&self.state);
            let p = st.stored.phones.remove(id).ok_or_else(|| no_phone(id))?;
            self.save(&st);
            Ok(p.name)
        })();
        self.audit(
            actor,
            "phone/remove",
            &json!({"phone": id, "name": r.as_ref().ok()}),
            r.as_ref().err().map(|e: &ApiError| e.message.as_str()),
        );
        r?;
        self.end_phone_tokens(id);
        self.phones_did_change();
        Ok(())
    }

    /// Ends the tokens phone `id` holds (its row says no already: it gets no new ones).
    fn end_phone_tokens(&self, id: &str) {
        if let Some(h) = self.handle()
            && let Err(e) = h.withdraw_tokens(&phone_user(id))
        {
            tracing::warn!(phone = %id, "a phone's tokens weren't withdrawn: {e}");
        }
    }

    /// `POST /api/v1/phones/enrol` (the phone, no key; from `addr`): its code for its
    /// credential, once. `429` after too many wrong ones from there.
    pub fn enrol_phone(&self, addr: IpAddr, b: &PhoneEnrol) -> Result<PhoneEnrolled, ApiError> {
        self.running()?;
        // (Held to the end: many tries at once are counted one by one.)
        let mut tries = lock(&self.phone_tries);
        if !tries.allowed(addr) {
            return Err(api_err(
                ErrorCode::RateLimited,
                "too many wrong codes: wait a minute",
            ));
        }
        let hash = sha_hex(&normal_code(&b.code));
        let now = now_ms();
        let secret = hex(&random::<32>());
        let model = b.model.as_deref().map(|m| {
            m.chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect::<String>()
        });
        let paired = {
            let mut st = lock(&self.state);
            let found = st.stored.phones.iter_mut().find(|(_, p)| {
                p.state == PhoneState::Pending
                    && p.code_hash.as_deref() == Some(hash.as_str())
                    && p.code_expires_ms.is_some_and(|e| e > now)
            });
            let paired = found.map(|(id, p)| {
                p.state = PhoneState::Active;
                p.code_hash = None;
                p.code_expires_ms = None;
                p.secret_hash = Some(sha_hex(&secret));
                p.paired_ms = Some(now);
                p.last_seen_ms = Some(now);
                p.model = model;
                (id.clone(), p.name.clone(), p.kind)
            });
            if paired.is_some() {
                self.save(&st);
            }
            paired
        };
        let Some((id, name, kind)) = paired else {
            tries.wrong(addr);
            return Err(api_err(
                ErrorCode::Forbidden,
                "wrong or expired pairing code",
            ));
        };
        drop(tries);
        let phone = Actor {
            user: None,
            role: None,
            local: false,
            client: name.clone(),
            peer: addr.to_string(),
            ..self.server_actor()
        };
        self.audit(
            &phone,
            "phone/pair",
            &json!({"phone": id, "name": name}),
            None,
        );
        self.phones_did_change();
        Ok(PhoneEnrolled {
            credential: format!("{CREDENTIAL_PREFIX}{id}.{secret}"),
            phone_id: id,
            name,
            kind,
        })
    }

    /// The paired phone `credential` is (`401`: none, archived or removed).
    pub fn phone_of(&self, credential: &str) -> Result<Phone, ApiError> {
        let found = || {
            let (id, secret) = credential
                .strip_prefix(CREDENTIAL_PREFIX)?
                .split_once('.')?;
            let st = lock(&self.state);
            let p = st.stored.phones.get(id)?;
            (p.state == PhoneState::Active
                && p.secret_hash.as_deref() == Some(sha_hex(secret).as_str()))
            .then(|| p.view(id))
        };
        found().ok_or_else(|| {
            api_err(
                ErrorCode::Unauthorized,
                "not a phone paired with this site (any more)",
            )
        })
    }

    /// `POST /api/v1/phones/session`'s answer as far as the site gives it: how to trust the
    /// site's machines, where IDN Voice is and a token for it. What the programs give the
    /// phone is theirs to add; then ask [`Site::phone_still`]. Blocking.
    pub fn phone_session(&self, credential: &str) -> Result<PhoneSession, ApiError> {
        let phone = self.phone_of(credential)?;
        if phone.kind == PhoneKind::Browser {
            return Err(api_err(
                ErrorCode::Forbidden,
                format!(
                    "{} was added as a browser for an in-ear mix: add the phone with a code of its own",
                    phone.name
                ),
            ));
        }
        let h = self.running()?;
        let aud = TokenAud {
            engine: "app:voice".into(),
            machine: None,
        };
        let v = h
            .issue_token(&phone.user, &aud, "read", Some(TOKEN_LIFE))
            .map_err(|e| api_err(ErrorCode::Unavailable, format!("no token: {e}")))?;
        let voice_token = v["token"].as_str().unwrap_or_default().to_string();
        if voice_token.is_empty() {
            return Err(api_err(ErrorCode::Internal, "no token"));
        }
        self.phones_seen(&BTreeSet::from([phone.id.clone()]));
        let a = h.authority();
        Ok(PhoneSession {
            phone_id: phone.id,
            name: phone.name,
            user: phone.user,
            site_ca: a.ca_pem(),
            site_ca_fingerprint: a.ca_fingerprint(),
            voice: h.voice_info().unwrap_or(json!({"enabled": false})),
            voice_token,
            expires_ms: v["exp"].as_u64().unwrap_or(0) * 1000,
            desk: PhoneDesk::default(),
        })
    }

    /// The phone of `credential` is still paired, after its tokens were made: one ended in
    /// between keeps none of them.
    pub fn phone_still(&self, credential: &str) -> Result<(), ApiError> {
        self.phone_of(credential).map(|_| ()).inspect_err(|_| {
            if let Some((id, _)) = credential
                .strip_prefix(CREDENTIAL_PREFIX)
                .and_then(|r| r.split_once('.'))
            {
                self.end_phone_tokens(id);
            }
        })
    }

    /// Phones `ids` are here now.
    pub fn phones_seen(&self, ids: &BTreeSet<String>) {
        let now = now_ms();
        let mut st = lock(&self.state);
        let mut new = false;
        for (id, p) in &mut st.stored.phones {
            if ids.contains(id)
                && p.last_seen_ms
                    .is_none_or(|t| now.saturating_sub(t) >= SEEN_EVERY_MS)
            {
                p.last_seen_ms = Some(now);
                new = true;
            }
        }
        if new {
            self.save(&st);
        }
    }

    /// Archives or removes the phones whose expiry passed (the tick).
    pub(crate) fn expire_phones(&self) {
        let now = now_ms();
        let mut ended: Vec<(String, String, PhoneExpiry)> = Vec::new();
        {
            let mut st = lock(&self.state);
            st.stored.phones.retain(|id, p| {
                let passed = p.expires_ms.is_some_and(|e| e <= now);
                let archived = p.state == PhoneState::Archived;
                if !passed || (archived && p.on_expiry == PhoneExpiry::Archive) {
                    return true;
                }
                ended.push((id.clone(), p.name.clone(), p.on_expiry));
                p.archive();
                p.on_expiry == PhoneExpiry::Archive
            });
            if ended.is_empty() {
                return;
            }
            self.save(&st);
        }
        for (id, name, what) in &ended {
            self.end_phone_tokens(id);
            self.audit(
                &self.server_actor(),
                "phone/expired",
                &json!({"phone": id, "name": name, "onExpiry": what}),
                None,
            );
        }
        self.phones_did_change();
    }
}

fn pairing(phone: Phone, code: &str, server: &str, expires_ms: u64) -> PhonePairing {
    let link = pairing_link(phone.kind, server, code);
    PhonePairing {
        phone,
        code: shown_code(code),
        qr_svg: vesper_core::qr::qr_svg(&link),
        link,
        expires_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_made_compared_and_shown_alike() {
        let c = new_code();
        assert_eq!(c.len(), PHONE_CODE_LEN);
        assert!(c.chars().all(|x| PHONE_CODE_ALPHABET.contains(x)), "{c}");
        let shown = shown_code(&c);
        assert_eq!(shown.len(), PHONE_CODE_LEN + 1);
        assert_eq!(normal_code(&shown.to_lowercase()), c);
        assert_eq!(normal_code("k7mpq 2xhwd"), "K7MPQ2XHWD");
        assert_ne!(new_code(), new_code());
        let p = pairing(Phone::default(), "ABCDE23456", "192.0.2.10:48080", 1);
        assert_eq!(
            p.link,
            "vesper-herald://pair?server=192.0.2.10:48080&code=ABCDE23456"
        );
        assert!(p.qr_svg.starts_with("<svg") && p.qr_svg.contains("<path d=\"M"));
        // A browser's code opens the mix page.
        let tablet = Phone {
            kind: PhoneKind::Browser,
            ..Phone::default()
        };
        let p = pairing(tablet, "ABCDE23456", "192.0.2.10:48080", 1);
        assert_eq!(p.link, "http://192.0.2.10:48080/mix/#ABCDE23456");
    }

    #[test]
    fn wrong_codes_are_counted_per_address() {
        let mut t = Tries::default();
        let a: IpAddr = "192.0.2.7".parse().unwrap();
        let b: IpAddr = "192.0.2.8".parse().unwrap();
        for _ in 0..PHONE_ENROL_PER_MINUTE {
            assert!(t.allowed(a));
            t.wrong(a);
        }
        assert!(!t.allowed(a));
        assert!(t.allowed(b));
    }

    #[test]
    fn a_new_phone_takes_the_first_free_name() {
        let named = |n: &str| KeptPhone {
            name: n.into(),
            ..KeptPhone::default()
        };
        let mut phones = BTreeMap::new();
        assert_eq!(free_name(PhoneKind::Phone, &phones), "New phone 1");
        phones.insert("a".into(), named("New phone 1"));
        phones.insert("b".into(), named("Drums"));
        phones.insert("c".into(), named("New phone 3"));
        assert_eq!(free_name(PhoneKind::Phone, &phones), "New phone 2");
        assert_eq!(free_name(PhoneKind::Browser, &phones), "New browser 1");
        assert!(checked_name("  ").is_err());
        assert_eq!(checked_name(" Drums ").unwrap(), "Drums");
    }

    #[test]
    fn a_new_code_ends_the_credential_and_a_passed_expiry() {
        let mut p = KeptPhone {
            state: PhoneState::Active,
            paired_ms: Some(1),
            secret_hash: Some("x".into()),
            expires_ms: Some(5),
            ..KeptPhone::default()
        };
        assert!(!p.never_paired());
        p.wait_for("ABCDE23456", 10, 20);
        assert_eq!((p.state, p.expires_ms), (PhoneState::Pending, None));
        assert!(p.secret_hash.is_none());
        // It paired once: only an admin has it paired again.
        assert!(!p.never_paired());
        p.archive();
        assert_eq!((p.state, p.code_hash), (PhoneState::Archived, None));
    }
}
