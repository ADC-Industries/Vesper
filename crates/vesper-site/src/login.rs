//! Signing in with the admin password from a computer that isn't paired (README, "Signing in
//! with the admin password"): Vesper Site Manager on another PC of the network, or of a VPN.
//!
//! - The password isn't sent ([`vesper_login`]): the client proves it knows it.
//! - A sign-in is a session without a PC: an admin until it locks, 30 minutes after its last
//!   change, or the server stops. Nothing is kept: no PC row, no key.
//! - One guess for each offer. Wrong ones are counted per address (as a PC's are) and for all
//!   addresses together ([`TRIES_ALL`]): each locks out, longer each time.
//! - Only where an admin password is set, the site is set up, and nobody signs in as a user
//!   (`users`: there, people sign in as themselves). Never from the internet
//!   ([`near`]): the Remote access page's ways in are for PCs that joined.

use super::access::{Wrong, wrong_password};
use super::*;
use crate::auth::Client;
use protocol::{AdminLoginDone, AdminLoginOffer, AdminLoginProof};
use vesper_login::{Accepted, ServerLogin, TOKEN_PREFIX};

/// Sign-ins started per address in a minute.
const STARTS_PER_MINUTE: usize = 10;
/// How long an offer waits for its answer.
const OFFER_LIFE: Duration = Duration::from_secs(60);
/// Offers waiting at once (the oldest goes first).
const OFFERS_MAX: usize = 64;
/// Wrong passwords from all addresses together before every sign-in of this kind waits.
pub(super) const TRIES_ALL: u32 = 20;
/// Who [`TRIES_ALL`] counts, among the PCs and addresses.
const EVERYONE: &str = "login:everyone";
/// A sign-in's client id (and its session's `pc`) starts with this: no key's does.
const CLIENT_PREFIX: &str = "login:";
/// The longest computer name kept.
const NAME_MAX: usize = 60;

/// The offers waiting for their answers.
#[derive(Default)]
pub(super) struct Logins {
    waiting: VecDeque<(String, Instant, ServerLogin)>,
    starts: crate::auth::PerIp,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() > 256 || !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// An address of the site's own network or a VPN: private, link-local, carrier-grade (what
/// some VPNs give out) or this machine's.
fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, ..] = v.octets();
            v.is_private() || v.is_link_local() || v.is_loopback() || (a == 100 && b & 0xc0 == 64)
        }
        IpAddr::V6(v) => match v.to_ipv4_mapped() {
            Some(v4) => near(IpAddr::V4(v4)),
            None => v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local(),
        },
    }
}

/// The computer's name as the audit shows it.
fn shown(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    match n.trim() {
        "" => "A computer".to_string(),
        n => n.chars().take(NAME_MAX).collect(),
    }
}

impl Site {
    /// The admin password's hash, where signing in with it is allowed from `ip`.
    fn login_hash(&self, ip: IpAddr) -> Result<String, ApiError> {
        if !near(ip) {
            return Err(api_err(
                ErrorCode::Forbidden,
                "the admin password signs in from the site's own network or a VPN only: elsewhere, join this PC to the site first",
            ));
        }
        if self.relays_pairings() {
            return Err(api_err(
                ErrorCode::Conflict,
                "this server is part of another server's site: sign in at the site's server",
            ));
        }
        let st = lock(&self.state);
        if st.stored.access == AccessSetup::Users {
            return Err(api_err(
                ErrorCode::Conflict,
                "people sign in to this site as themselves: pair this computer, then sign in",
            ));
        }
        match &st.stored.admin_password_hash {
            Some(h) if st.stored.set_up => Ok(h.clone()),
            _ => Err(api_err(
                ErrorCode::Conflict,
                "this site has no admin password yet: pair this computer with a code instead",
            )),
        }
    }

    /// Whether `ip`, or everyone, waits after wrong passwords.
    fn login_waits(&self, who: &str) -> Result<(), ApiError> {
        let st = lock(&self.state);
        still_locked(&st, who)?;
        still_locked(&st, EVERYONE)
    }

    /// `POST /api/v1/site/admin-login`: a sign-in started from `ip` at this server
    /// (`server_id`, which the client checks it reached).
    pub fn admin_login(&self, ip: IpAddr, server_id: &str) -> Result<AdminLoginOffer, ApiError> {
        let hash = self.login_hash(ip)?;
        self.login_waits(&address(ip))?;
        let mut l = lock(&self.logins);
        if !l.starts.attempt(ip, STARTS_PER_MINUTE) {
            return Err(api_err(
                ErrorCode::RateLimited,
                "too many sign-ins from this computer; wait a minute",
            ));
        }
        let (login, offer) = ServerLogin::start(&hash, server_id).ok_or_else(|| {
            api_err(
                ErrorCode::Internal,
                "the admin password kept here can't be used: set a new one on the server's own PC",
            )
        })?;
        l.waiting.retain(|(_, at, _)| at.elapsed() < OFFER_LIFE);
        if l.waiting.len() >= OFFERS_MAX {
            l.waiting.pop_front();
        }
        let id = access::session_token();
        l.waiting.push_back((id.clone(), Instant::now(), login));
        Ok(AdminLoginOffer {
            login_id: id,
            salt: offer.hashing.salt,
            memory_kib: offer.hashing.memory_kib,
            passes: offer.hashing.passes,
            lanes: offer.hashing.lanes,
            message: hex(&offer.message),
        })
    }

    /// `POST /api/v1/site/admin-login/{id}`: the client's answer. Right: its session is open,
    /// under the token both sides made.
    pub fn admin_login_answer(
        &self,
        ip: IpAddr,
        id: &str,
        answer: &AdminLoginProof,
    ) -> Result<AdminLoginDone, ApiError> {
        let name = shown(&answer.client_name);
        let r = self.try_login(ip, id, answer, &name);
        let mut who = self.server_actor();
        (who.local, who.user, who.role) = (false, None, None);
        who.client = format!("{name} (admin password)");
        who.peer = ip.to_string();
        if r.is_ok() {
            who.user = Some(idn_users::ADMIN.to_string());
            tracing::info!(%ip, "signed in with the admin password: {name}");
        }
        self.audit(
            &who,
            "admin_login",
            &json!({}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        r
    }

    fn try_login(
        &self,
        ip: IpAddr,
        id: &str,
        answer: &AdminLoginProof,
        name: &str,
    ) -> Result<AdminLoginDone, ApiError> {
        // One at a time, as every check of this password: a burst is counted as it goes.
        let _one = lock(&self.password_check);
        let hash = self.login_hash(ip)?;
        let who = address(ip);
        self.login_waits(&who)?;
        let login = {
            let mut l = lock(&self.logins);
            l.waiting.retain(|(_, at, _)| at.elapsed() < OFFER_LIFE);
            let at = l.waiting.iter().position(|(i, _, _)| i == id);
            at.and_then(|i| l.waiting.remove(i))
        };
        let Some((_, _, login)) = login else {
            return Err(api_err(
                ErrorCode::NotFound,
                "this sign-in took too long: try again",
            ));
        };
        let accepted = unhex(&answer.message)
            .zip(unhex(&answer.proof))
            .and_then(|(m, p)| login.finish(&m, &p));
        let mut st = lock(&self.state);
        let Some(Accepted { proof, token }) = accepted else {
            let base = self.cfg.password_lockout;
            let everyone = wrong_password(&mut st, EVERYONE, TRIES_ALL, base);
            let own = wrong_password(&mut st, &who, PASSWORD_TRIES, base);
            return Err(match everyone {
                Wrong::LockedOut(_) => everyone.error(),
                Wrong::Left(_) => own.error(),
            });
        };
        // The password was changed while this one was being typed.
        if st.stored.admin_password_hash.as_deref() != Some(hash.as_str()) {
            return Err(api_err(
                ErrorCode::Unauthorized,
                "the admin password was just changed: try again",
            ));
        }
        st.password_tries.remove(&who);
        st.password_tries.remove(EVERYONE);
        access::make_room(&mut st, &token);
        st.sessions.insert(
            token,
            Session {
                pc: format!("{CLIENT_PREFIX}{}", &access::session_token()[..16]),
                user: None,
                last: Instant::now(),
                login: Some(name.to_string()),
            },
        );
        Ok(AdminLoginDone { proof: hex(&proof) })
    }

    /// The client of a live sign-in with the admin password, by its token.
    pub(crate) fn login_client(&self, token: &str) -> Option<Client> {
        if !token.starts_with(TOKEN_PREFIX) {
            return None;
        }
        let st = lock(&self.state);
        let s = st
            .sessions
            .get(token)
            .filter(|s| s.last.elapsed() < self.cfg.unlock_idle)?;
        Some(Client {
            id: s.pc.clone(),
            name: format!("{} (admin password)", s.login.as_ref()?),
            session: Some(token.to_string()),
        })
    }

    /// A sign-in with the admin password changed something: its idle time starts again. (What
    /// its window reads by itself every few seconds doesn't.)
    pub fn login_active(&self, c: &Client) {
        if let Some(t) = c.session.as_deref().filter(|t| t.starts_with(TOKEN_PREFIX))
            && let Some(s) = lock(&self.state).sessions.get_mut(t)
        {
            s.last = Instant::now();
        }
    }
}

/// An address among those whose wrong passwords are counted (an IPv6 network's as one).
fn address(ip: IpAddr) -> String {
    format!("{CLIENT_PREFIX}{}", pairing::address_group(ip))
}

/// `who` is still locked out after wrong admin passwords.
pub(super) fn still_locked(st: &State, who: &str) -> Result<(), ApiError> {
    match st
        .password_tries
        .get(who)
        .and_then(|t| t.until)
        .and_then(|u| u.checked_duration_since(Instant::now()))
    {
        Some(left) => Err(locked_out(left)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_network_and_vpns_are_near() {
        for ip in [
            "192.168.1.20",
            "10.8.0.2",
            "172.16.0.9",
            "169.254.3.3",
            "100.101.102.103",
            "127.0.0.1",
            "fd00::5",
            "fe80::1",
            "::ffff:10.0.0.4",
        ] {
            assert!(near(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "203.0.113.7",
            "100.128.0.1",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:203.0.113.7",
        ] {
            assert!(!near(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn hex_there_and_back() {
        assert_eq!(unhex(&hex(&[0, 9, 255])).unwrap(), [0, 9, 255]);
        for bad in ["0", "zz", "é0", &"00".repeat(200)] {
            assert!(unhex(bad).is_none(), "{bad}");
        }
        assert_eq!(shown(" Office\u{7} PC "), "Office PC");
        assert_eq!(shown("  "), "A computer");
    }
}
