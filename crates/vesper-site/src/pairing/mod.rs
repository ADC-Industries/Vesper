//! Pairing a client: with the code shown on the server, or by a site admin's approval.
//!
//! - **At the site's server** (this server runs the Site Manager): the right code (this
//!   server's rolling code, or a code an admin minted: [`crate::auth`], [`crate::pcs`]) makes
//!   the PC's keys and row at once, with the role the code gives. Without a code the pairing
//!   waits here for an admin to approve it (`GET /api/v1/site/pairings`, `…/{id}/approve`,
//!   `…/deny`; ids `p<n>`).
//! - **At another server of the site** (a relay: a machine of it, which the site's server marks
//!   a pairing relay as a Vesper box: [`crate::relays`]; IDN gives an unmarked one no code,
//!   `PermissionDenied`, and pairings through it wait for an admin): the code it shows is made by
//!   the site's Site Manager ([`RelayCode`], `Enrollment::pairing_code`: six digits, good for 5
//!   minutes, until used, or until 5 wrong tries burn it). The pairing is relayed to the site's
//!   server (`Enrollment::request_key`) with the code the client typed as its PIN; the relay
//!   never judges it. The Site Manager checks it and tells its host (`code_ok`): the site's
//!   server approves such a pairing at once, without anyone's click
//!   ([`Site::approve_coded_pairings`]), as a right code pairs at the site's server itself;
//!   without the right code it waits for an admin's approval there (ids `k<n>`, IDN's). The
//!   relay passes the answer on (`Enrollment::key_answer`; with a code typed it waits
//!   [`SiteConfig::relayed_code_wait`] for it, so a right code pairs in one request) and keeps
//!   no key. A relayed key lives 10 years ([`RELAYED_KEY_DAYS`]): the relayed request can't
//!   say whether its client is a browser.
//!
//! The client asks again with the pairing's secret id (`GET /api/v1/pair/{pairingId}`) until
//! it is answered, or takes it back (`DELETE /api/v1/pair/{pairingId}`: it cancels, or types
//! its code again after `codeWrong`; [`Site::withdraw_pairing`]). A pairing ends unanswered
//! after [`SiteConfig::pairing_life`] ([`PAIRING_LIFE`]), or once its client hasn't asked for
//! its answer for [`PAIRING_IDLE`]; at most [`MAX_WAITING_PER_ADDRESS`] wait from one address
//! (an IPv6 /64). A key approved here whose client hasn't fetched it within the pairing's life
//! is revoked (it reached no one). A key Vesper recorded as made for a pairing that is still unused a day
//! after it was made is revoked too ([`Site::revoke_unused_keys`]); keys are never picked by
//! name.
//!
//! A machine asking off site to join with an off-site join token is listed here too (ids
//! `j<n>`), though it is not on the site yet: approved, it joins, and its Vesper Launcher's
//! pairing over the link is paired at once ([`asking`]).
//!
//! The module's parts: the client's side of a pairing (asking, the answer, taking it back,
//! expiry: [`requests`]); the waiting list and an admin's answer ([`approvals`]); relayed
//! pairings and a relay's code ([`relay`]); the keys pairing made ([`keys`]); a Launcher's
//! check code ([`launcher_check`]); machines asking off site to join ([`asking`]).

mod approvals;
mod asking;
mod keys;
mod launcher_check;
mod relay;
mod requests;

use super::*;
use crate::offsite::OffSiteMachine;
pub use asking::OFFSITE_ASK_LIFE;
use launcher_check::check_code;
use protocol::{PairPending, PairResponse};
pub(crate) use relay::RelayCode;

/// How long a pairing waits for its answer (as IDN's relayed ones).
pub const PAIRING_LIFE: Duration = Duration::from_secs(600);
/// At most this many pairings wait at this server at once…
const MAX_WAITING: usize = 64;
/// …and this many from one address (an IPv6 /64): a device waits for one, so no one device
/// fills the room (owner, 2026-11-24).
const MAX_WAITING_PER_ADDRESS: usize = 3;
/// A pairing waiting for approval whose client hasn't asked for its answer this long ends
/// ([`SiteConfig::pairing_idle`]): a waiting client asks every second or so, one that went
/// away no longer holds its place for the whole [`PAIRING_LIFE`].
pub const PAIRING_IDLE: Duration = Duration::from_secs(60);
/// A browser client's key lives this many days; the desktop app's as long as IDN allows.
pub const BROWSER_KEY_DAYS: u32 = 365;
/// A relayed pairing's key life: as long as IDN allows (10 years), whatever the client, since
/// the relayed request doesn't say whether it is a browser.
pub const RELAYED_KEY_DAYS: Option<u32> = None;
/// A PC's key that is still unused this long after it was made is revoked (owner,
/// 2026-11-22): it most likely never reached anyone who uses it. Only PCs' keys, never by
/// name (owner, 2026-11-23); never an app key a Launcher holds while the PC's Launcher key
/// lives.
pub const UNUSED_KEY_LIFE: Duration = Duration::from_secs(24 * 3600);

/// How a pairing waits. (A local one is the bigger: there are at most 64.)
#[allow(clippy::large_enum_variant)]
enum Wait {
    /// At this server, the site's server: answered here.
    Local {
        n: u64,
        /// The name its (first) key gets, as listed.
        client: String,
        /// The PC's name.
        pc_name: String,
        address: String,
        asked_at: u64,
        browser: bool,
        /// A Vesper Launcher's pairing: its machine ID (it gets that machine's Launcher key,
        /// [`crate::launchers`]).
        launcher: Option<String>,
        /// A Launcher's pairing that asks for the PC's app keys too.
        app_keys: bool,
        /// A Launcher's pairing: its check code ([`check_code`]), given to the asker and
        /// listed with the request.
        check_code: Option<String>,
        /// A Launcher that joined the site's link with an off-site join token and asks over it
        /// ([`crate::offsite`]): approved, its link machine becomes the PC's.
        off_site: Option<OffSiteMachine>,
        /// The answer, until the client fetches it: its key, or why not.
        answer: Option<Result<PairResponse, String>>,
    },
    /// Relayed to the site's server: IDN's ticket, and whether the site said the code typed
    /// with it was wrong (it still waits for an admin there; the client may type it again).
    Relayed { ticket: u64, code_wrong: bool },
}

struct Pending {
    wait: Wait,
    since: Instant,
    /// Where it came from ([`address_group`]).
    from: IpAddr,
    /// When its client last asked for the answer.
    asked: Instant,
}

impl Pending {
    /// Still waiting for an admin's answer.
    fn unanswered(&self) -> bool {
        matches!(
            self.wait,
            Wait::Local { answer: None, .. } | Wait::Relayed { .. }
        )
    }
}

/// The address pairings are counted by: an IPv4 address, or an IPv6 address's /64 (a device
/// makes up addresses within its network's).
pub(super) fn address_group(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
        v4 => v4,
    }
}

/// The pairings waiting at this server, by their secret id; the machines asking off site to
/// join, and the approvals kept for those admitted ([`asking`]).
#[derive(Default)]
pub(super) struct Pairings {
    next: u64,
    by_secret: HashMap<String, Pending>,
    asking: Vec<asking::Asking>,
    /// By the machine's fingerprint.
    admitted: HashMap<String, asking::Admitted>,
}

/// What `POST /api/v1/pair` (and asking again) comes to.
pub enum PairOutcome {
    /// Paired: the key.
    Paired(PairResponse),
    /// Waiting for a site admin's approval.
    Waiting(PairPending),
}

/// The key's life in days for the client (`None`: as long as IDN allows).
pub fn key_days(browser: bool) -> Option<u32> {
    browser.then_some(BROWSER_KEY_DAYS)
}

fn secret() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the operating system's random source failed");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn pending(
    secret: &str,
    since: Instant,
    life: Duration,
    code_wrong: bool,
    check_code: Option<&str>,
) -> PairPending {
    PairPending {
        pairing_id: secret.to_string(),
        expires_in_seconds: life.saturating_sub(since.elapsed()).as_secs_f64().ceil() as u64,
        code_wrong,
        check_code: check_code.map(str::to_string),
    }
}

fn ended() -> ApiError {
    api_err(
        ErrorCode::NotFound,
        "no such pairing: it ended unanswered (after 10 minutes, or a minute after its client last asked), or was answered already; pair again",
    )
}

fn no_site() -> ApiError {
    api_err(
        ErrorCode::Unavailable,
        "this server's Site Manager isn't running, and it isn't in another site: pairing needs a site",
    )
}

fn refused(why: &str) -> ApiError {
    api_err(
        ErrorCode::Forbidden,
        format!("the site's administrator refused this pairing: {why}"),
    )
}

/// A relayed pairing's answer: the key (its PC's row is the site's server's).
fn granted(token: String, id: String) -> PairResponse {
    PairResponse {
        token,
        client_id: id,
        pc_id: None,
        role: None,
        app_keys: Vec::new(),
        link_token: None,
    }
}

/// What a client asks for with `POST /api/v1/pair`.
#[derive(Clone, Debug)]
pub struct PairAsk {
    /// The name it typed (the PC's name, [`crate::pcs::pc_name`]).
    pub name: String,
    /// A web browser (its key lives a year).
    pub browser: bool,
    /// A Launcher's pairing: its machine ID.
    pub launcher: Option<String>,
    /// A Launcher's pairing: make the PC's app keys too (one per [`protocol::PcApp`]).
    pub app_keys: bool,
    /// Asked over the link's pairing service by a machine joined with an off-site join token
    /// ([`Site::offsite_pairing`]): approved when it asked to join, it is paired at once
    /// ([`asking`]).
    pub off_site: Option<OffSiteMachine>,
}

impl PairAsk {
    /// The PC's name.
    fn pc_name(&self, ip: IpAddr) -> String {
        crate::pcs::pc_name(&self.name, ip, self.launcher.is_some())
    }

    /// The name of the key the client itself gets: its Launcher key, or its Oriel key.
    fn key_name(&self, ip: IpAddr) -> String {
        let pc = self.pc_name(ip);
        match self.launcher {
            Some(_) => launchers::launcher_key_name(&pc, ip),
            None => crate::auth::key_name(&pc, ip),
        }
    }
}

impl Site {
    /// A pairing asked over the link's pairing service by link machine `fp`
    /// ([`crate::remote::ViaPairingService`]): only a Vesper Launcher's (`launcher`, not a
    /// browser), only from a machine joined with an off-site join token and not paired yet,
    /// and only at the site's server. Checked before any code is used. Blocking.
    pub fn offsite_pairing(
        &self,
        fp: &str,
        launcher: bool,
        browser: bool,
    ) -> Result<OffSiteMachine, ApiError> {
        if !launcher || browser {
            return Err(api_err(
                ErrorCode::Forbidden,
                "a machine that joined with an off-site join token pairs with its Vesper Launcher only",
            ));
        }
        self.running()?;
        // 403 only for a machine that isn't one; the link not answering is a 503 (asked again).
        self.offsite_machine(fp)
    }

    /// An approved pairing's answer, handed over to a Launcher that joined the site's link with
    /// an off-site join token (`off_site`; `None`: handed over as it is): first its link machine
    /// becomes the PC's (tagged [`protocol::LINK_PC_TAG`], no longer
    /// [`protocol::LINK_OFFSITE_TAG`]). Done here, not at the approval, because until then the
    /// Launcher fetches the answer over the pairing service, which the new tags close to it.
    /// That failing (the machine revoked, left, or the link down), the answer's keys are
    /// revoked, its row goes, and the Launcher is told why. Blocking.
    pub(crate) fn hand_over_offsite(
        &self,
        r: PairResponse,
        off_site: Option<&OffSiteMachine>,
    ) -> Result<PairResponse, ApiError> {
        let Some(m) = off_site else { return Ok(r) };
        let Some(pc) = r.pc_id.clone() else {
            self.revoke_unreached(&r);
            return Err(api_err(
                ErrorCode::Internal,
                "an off-site joined Launcher's pairing made no PC row",
            ));
        };
        if let Err(e) = self.adopt_offsite_machine(m, &pc) {
            self.revoke_unreached(&r);
            return Err(e);
        }
        Ok(r)
    }

    /// Makes a PC's keys and records its row, as `user` for `caller` (the Site Manager's
    /// audit): a Launcher's pairing gets its Launcher key and (`app_keys`) one key per app
    /// ([`protocol::PcApp::ALL`]); any other its Oriel key. Keys made before a later one failed
    /// are revoked again. `off_site`: a Launcher on the link already (joined with an off-site
    /// join token): no enrolment token; its link machine becomes the PC's when the answer is
    /// handed over ([`Site::hand_over_offsite`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn issue_pairing(
        &self,
        user: &str,
        caller: &host::Caller,
        pc_name: &str,
        ip: IpAddr,
        role: PcRole,
        browser: bool,
        launcher: Option<&str>,
        app_keys: bool,
        off_site: Option<&OffSiteMachine>,
    ) -> Result<PairResponse, ApiError> {
        if off_site.is_some() && launcher.is_none() {
            return Err(api_err(
                ErrorCode::Forbidden,
                "a machine that joined with an off-site join token pairs with its Vesper Launcher only",
            ));
        }
        match launcher {
            Some(machine) => {
                let (lk, lid) = self.make_launcher_key(
                    user,
                    caller,
                    &launchers::launcher_key_name(pc_name, ip),
                )?;
                let mut made: Vec<protocol::PairedAppKey> = Vec::new();
                if app_keys {
                    for app in protocol::PcApp::ALL {
                        let name = crate::auth::app_key_name(app, pc_name, ip);
                        match self.make_key(user, caller, &name, app_audience(), None) {
                            Ok((token, key_id)) => made.push(protocol::PairedAppKey {
                                app,
                                key: protocol::PairedKey { token, key_id },
                            }),
                            Err(e) => {
                                for k in made
                                    .iter()
                                    .map(|m| m.key.key_id.as_str())
                                    .chain([lid.as_str()])
                                {
                                    let _ = self.revoke_key_as_server(k);
                                }
                                return Err(e);
                            }
                        }
                    }
                }
                let ids: BTreeMap<protocol::PcApp, String> =
                    made.iter().map(|m| (m.app, m.key.key_id.clone())).collect();
                let pc = self.add_pc(Some(machine), pc_name, role, Some(&lid), &ids, false, None);
                let mut r = PairResponse {
                    token: lk,
                    client_id: lid,
                    pc_id: Some(pc.clone()),
                    role: Some(role),
                    app_keys: made,
                    link_token: None,
                };
                // The PC joins the site as a machine over the link with it
                // (`crate::link_pcs`); on the link already (off site), its machine becomes this
                // PC's as the answer is handed over ([`Site::hand_over_offsite`]).
                if off_site.is_none() {
                    r.link_token = self.mint_pc_link_token(&pc, pc_name);
                }
                Ok(r)
            }
            None => {
                let name = crate::auth::key_name(pc_name, ip);
                let (ok, oid) =
                    self.make_key(user, caller, &name, app_audience(), key_days(browser))?;
                let ids = [(protocol::PcApp::Oriel, oid.clone())].into();
                let pc = self.add_pc(None, pc_name, role, None, &ids, browser, None);
                Ok(PairResponse {
                    token: ok,
                    client_id: oid,
                    pc_id: Some(pc),
                    role: Some(role),
                    app_keys: Vec::new(),
                    link_token: None,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairings_are_counted_per_ipv4_address_and_ipv6_network() {
        let g = |s: &str| address_group(s.parse().unwrap());
        assert_eq!(g("192.0.2.7"), g("192.0.2.7"));
        assert_ne!(g("192.0.2.7"), g("192.0.2.8"));
        assert_eq!(g("::ffff:192.0.2.7"), g("192.0.2.7"));
        assert_eq!(g("2001:db8:1:2::1"), g("2001:db8:1:2:aaaa:bbbb:cccc:dddd"));
        assert_ne!(g("2001:db8:1:2::1"), g("2001:db8:1:3::1"));
    }
}
