//! Off-site first join (`/api/v1/site/off-site-joins`, admins only): an IDN join token
//! (`IDNJ1-…`, IDN docs/ANDROID.md "Off-site", docs/HOSTING.md, docs/WINDOWS-COMPONENTS.md
//! `idn-node join --token`) with which a machine outside the site's network **asks** to join
//! the site over its link. It joins only once a person approves it.
//!
//! - **Made by IDN as a token that waits** (`link::server::SiteManager::mint_token_waiting`;
//!   never a plain `mint_token`, which would be an approval in itself): the machine that uses
//!   it gets no certificate and is sent nothing; its join is a request, listed in Vesper Site Manager ▸
//!   PCs (`j<n>`, [`crate::pairing`]) from IDN's `JoinWaiting` event. Approved there,
//!   IDN admits it (`admit_waiting`) and it joins at its next asking; denied, its token taken
//!   back while it asks, or unanswered for an hour, IDN refuses it (`refuse_waiting`) and it
//!   stops asking. One machine may ask with a token, only until it ends
//!   ([`OFFSITE_JOIN_HOURS`] by default, at most [`OFFSITE_JOIN_HOURS_MAX`]); an unused one
//!   is taken back with `revoke_token`.
//! - **Needs remote access** (a public address for the link): without one the token would only
//!   work on the site's own network, so making one is refused, plainly.
//! - **Shown once.** The token is in the answer to its making only; the list
//!   (`SiteManager::tokens`, those tagged [`LINK_OFFSITE_TAG`]) never carries it. It is never
//!   logged; the audit says who made or took back which token (its id), never the token.
//! - **Onto the link, nothing more** (a PC with the Vesper Launcher): admitted, the machine is
//!   tagged [`LINK_OFFSITE_TAG`], which opens one link service only,
//!   [`protocol::LINK_PAIRING_SERVICE`] (IDN checks the tag at each stream's opening,
//!   [`crate::remote`]); on it the server answers the pairing routes alone
//!   ([`offsite_may_reach`]; `vesper_server::link_api`), never the rest of the Vesper API. Its
//!   Launcher pairs there: approved already when it asked, it is paired at once with the role
//!   chosen then; its machine's tags become a paired PC's ([`Site::adopt_offsite_machine`]:
//!   [`protocol::LINK_PC_TAG`]`=<its row>`, the off-site tag gone), so it opens the Vesper API
//!   from then on; no second enrolment token is minted.

use super::*;
use protocol::{
    LINK_OFFSITE_TAG, OFFSITE_JOIN_HOURS, OFFSITE_JOIN_HOURS_MAX, OffSiteJoin, OffSiteJoinMade,
    OffSiteJoinMake, OffSiteJoinState,
};

/// A token's longest name (IDN's `TOKEN_NAME_CHARS`).
const NAME_CHARS: usize = 64;

fn ms_text(ms: i64) -> String {
    rfc3339((ms.max(0) / 1000) as u64)
}

/// A token's state at `now_ms`: `asked`, the decision on the machine that asked with it
/// (`None`: none asked; `Some(None)`: not decided yet).
fn state_of(
    used_by: bool,
    asked: Option<Option<bool>>,
    expires_ms: i64,
    now_ms: i64,
) -> OffSiteJoinState {
    match asked {
        Some(None) => OffSiteJoinState::Asking,
        Some(Some(true)) => OffSiteJoinState::Used,
        Some(Some(false)) => OffSiteJoinState::Refused,
        None if used_by => OffSiteJoinState::Used,
        None if expires_ms <= now_ms => OffSiteJoinState::Expired,
        None => OffSiteJoinState::Waiting,
    }
}

/// One of IDN's token records as listed (never its secret), its state at `now_ms`.
fn join_of(t: &idn_site_manager::link::server::TokenRecord, now_ms: i64) -> OffSiteJoin {
    let state = state_of(
        t.used_by.is_some(),
        t.asked.as_ref().map(|a| a.decision),
        t.expires_ms,
        now_ms,
    );
    OffSiteJoin {
        id: t.id.clone(),
        name: t.name.clone().filter(|n| !n.trim().is_empty()),
        created_at: ms_text(t.created_ms),
        expires_at: ms_text(t.expires_ms),
        state,
        used_by: t.used_by.clone(),
    }
}

/// The life asked, checked.
fn hours_of(want: &OffSiteJoinMake) -> Result<u32, ApiError> {
    match want.hours {
        None => Ok(OFFSITE_JOIN_HOURS),
        Some(h) if (1..=OFFSITE_JOIN_HOURS_MAX).contains(&h) => Ok(h),
        Some(_) => Err(ApiError::invalid(
            "hours",
            format!("an off-site join token lasts 1 to {OFFSITE_JOIN_HOURS_MAX} hours"),
        )),
    }
}

/// The name asked, checked (none: the machine's own).
fn name_of(want: &OffSiteJoinMake) -> Result<Option<String>, ApiError> {
    let n = want
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string);
    if n.as_ref().is_some_and(|n| n.chars().count() > NAME_CHARS) {
        return Err(ApiError::invalid(
            "name",
            format!("a machine's name is at most {NAME_CHARS} characters"),
        ));
    }
    Ok(n)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Site {
    /// The site's link, for off-site joins (admins only: checked first).
    fn offsite_link(&self, actor: &Actor) -> Result<(Arc<host::Handle>, String), ApiError> {
        let who = self.require(actor, Role::Admin)?;
        let h = self.running()?;
        if h.link().is_none() {
            return Err(api_err(
                ErrorCode::Unavailable,
                "the site's link isn't running on this server: an off-site join goes over it",
            ));
        }
        Ok((h, who))
    }

    /// Whether the link's addresses (`urls`: IDN's `public_urls`, the remote access settings'
    /// public addresses, this server's LAN ones and a tunnel's) hold one that isn't this
    /// server's on the LAN ([`crate::remote::lan_link_urls`]): a machine off site reaches the
    /// site only at such an address.
    fn has_public_link_url(&self, urls: &[String]) -> bool {
        let lan = crate::remote::lan_link_urls(
            &crate::lock(&self.lan_hosts),
            self.cfg.link_http.port(),
            self.cfg.link_quic.port(),
        );
        urls.iter().any(|u| !lan.contains(u))
    }

    /// `GET /api/v1/site/off-site-joins` (admins): the off-site join tokens, newest first
    /// (never the tokens themselves).
    pub fn off_site_joins(&self, actor: &Actor) -> Result<Vec<OffSiteJoin>, ApiError> {
        let (h, _) = self.offsite_link(actor)?;
        let link = h.link().expect("checked");
        let now = now_ms();
        Ok(link
            .tokens()
            .map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?
            .iter()
            .filter(|t| t.tags.contains_key(LINK_OFFSITE_TAG))
            .map(|t| join_of(t, now))
            .collect())
    }

    /// `POST /api/v1/site/off-site-joins` (admins): a new off-site join token, shown this once:
    /// always one that waits (the machine only asks). Refused while remote access has no
    /// public address.
    pub fn make_off_site_join(
        &self,
        actor: &Actor,
        want: OffSiteJoinMake,
    ) -> Result<OffSiteJoinMade, ApiError> {
        let r = (|| -> Result<OffSiteJoinMade, ApiError> {
            let (h, _) = self.offsite_link(actor)?;
            let hours = hours_of(&want)?;
            let name = name_of(&want)?;
            let link = h.link().expect("checked");
            if !self.has_public_link_url(&link.public_urls()) {
                return Err(api_err(
                    ErrorCode::Conflict,
                    "Set up remote access first (Vesper Site Manager ▸ Remote access: a public address): without one, a machine outside the site's network can't reach the site with the token",
                ));
            }
            let tags = BTreeMap::from([(LINK_OFFSITE_TAG.to_string(), "admin".to_string())]);
            // A token that waits: the machine that uses it only asks, and joins once a
            // person approves it in Vesper Site Manager ▸ Devices. Never a plain token here.
            let (token, rec) = link
                .mint_token_waiting(name, tags, Duration::from_secs(u64::from(hours) * 3600))
                .map_err(|e| api_err(ErrorCode::BadRequest, e.to_string()))?;
            Ok(OffSiteJoinMade {
                join: join_of(&rec, now_ms()),
                qr_svg: vesper_core::qr::qr_svg(&token),
                token,
            })
        })();
        let detail = match &r {
            Ok(m) => json!({"id": m.join.id, "name": m.join.name, "expiresAt": m.join.expires_at}),
            Err(_) => json!({"name": want.name, "hours": want.hours}),
        };
        self.audit(
            actor,
            "offSiteJoinMade",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::JoinCodes]);
        }
        r
    }

    /// `DELETE /api/v1/site/off-site-joins/{id}` (admins): takes an unused token back; one a
    /// machine asks with is taken back by refusing that machine (it stays out).
    pub fn revoke_off_site_join(&self, actor: &Actor, id: &str) -> Result<(), ApiError> {
        let r = (|| -> Result<(), ApiError> {
            let list = self.off_site_joins(actor)?;
            let Some(j) = list.iter().find(|j| j.id == id) else {
                return Err(api_err(
                    ErrorCode::NotFound,
                    format!("no off-site join token {id}"),
                ));
            };
            match j.state {
                OffSiteJoinState::Used => {
                    return Err(api_err(
                        ErrorCode::Conflict,
                        "that token was used: a machine joined with it (remove the machine in Devices instead)",
                    ));
                }
                OffSiteJoinState::Refused => {
                    return Err(api_err(
                        ErrorCode::Conflict,
                        "the machine that asked with that token was refused already",
                    ));
                }
                OffSiteJoinState::Asking => {
                    if !self.refuse_offsite_ask(id)? {
                        return Err(api_err(
                            ErrorCode::Conflict,
                            "the machine that asked with that token was answered meanwhile",
                        ));
                    }
                    return Ok(());
                }
                OffSiteJoinState::Waiting | OffSiteJoinState::Expired => {}
            }
            let h = self.running()?;
            let link = h.link().ok_or_else(not_running)?;
            link.revoke_token(id)
                .map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?;
            Ok(())
        })();
        self.audit(
            actor,
            "offSiteJoinRevoked",
            &json!({"id": id}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::JoinCodes, SitePart::Pairings]);
        }
        r
    }

    /// Link machine `fp` (a request's [`crate::remote::LinkPeer`] over
    /// [`protocol::LINK_PAIRING_SERVICE`]) as a machine admitted with an off-site join token and
    /// not paired yet: tagged [`LINK_OFFSITE_TAG`], not [`protocol::LINK_PC_TAG`], neither
    /// revoked nor left; with the token it used (by IDN's `used_by`), named by its name (else
    /// its id). `403` for any other machine (final: its Launcher leaves the link); `503` while
    /// the link isn't running or its machines can't be read (its Launcher asks again: the
    /// token is spent, so a passing fault mustn't end the join). Blocking.
    pub fn offsite_machine(&self, fp: &str) -> Result<OffSiteMachine, ApiError> {
        let h = self
            .handle()
            .ok_or_else(|| link_unreadable("it isn't running"))?;
        let link = h
            .link()
            .ok_or_else(|| link_unreadable("it isn't running"))?;
        let m = link
            .machines()
            .map_err(|e| {
                tracing::warn!("the link's machines, for an off-site pairing: {e}");
                link_unreadable(e)
            })?
            .into_iter()
            .find(|m| m.fingerprint == fp);
        offsite_verdict(m.as_ref().map(|m| (m.revoked || m.left, &m.tags)))?;
        let m = m.expect("checked");
        let token = link
            .tokens()
            .ok()
            .and_then(|ts| {
                ts.into_iter().find(|t| {
                    t.used_by.as_deref() == Some(fp) && t.tags.contains_key(LINK_OFFSITE_TAG)
                })
            })
            .map(|t| t.name.filter(|n| !n.trim().is_empty()).unwrap_or(t.id))
            .unwrap_or_else(|| "(its token is no longer listed)".to_string());
        Ok(OffSiteMachine {
            fingerprint: m.fingerprint,
            token,
        })
    }

    /// Off-site machine `m`'s Launcher was approved as PC `pc`: its link machine becomes that
    /// PC's (tagged [`protocol::LINK_PC_TAG`]`=<pc>`, [`LINK_OFFSITE_TAG`] taken off, its other
    /// tags kept), so it opens the Vesper API and no longer the pairing service. Its Node is
    /// named after the row as a PC paired on site ([`crate::machine_names`]). Blocking.
    pub(crate) fn adopt_offsite_machine(
        &self,
        m: &OffSiteMachine,
        pc: &str,
    ) -> Result<(), ApiError> {
        let h = self.running()?;
        let link = h.link().ok_or_else(not_running)?;
        let gone = || {
            api_err(
                ErrorCode::Conflict,
                "the PC's link machine is no longer on the site (revoked, left, or paired already): it joins again with a new off-site join token",
            )
        };
        let now = link
            .machines()
            .map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?
            .into_iter()
            .find(|x| x.fingerprint == m.fingerprint)
            .ok_or_else(gone)?;
        if now.revoked || now.left || !now.tags.contains_key(LINK_OFFSITE_TAG) {
            return Err(gone());
        }
        let mut tags = now.tags.clone();
        tags.remove(LINK_OFFSITE_TAG);
        tags.insert(protocol::LINK_PC_TAG.to_string(), pc.to_string());
        crate::remote::block_on_link(link.set_tags(&m.fingerprint, tags)).map_err(|e| {
            api_err(
                ErrorCode::Internal,
                format!("the PC's link machine couldn't be made a paired PC's: {e}"),
            )
        })?;
        tracing::info!(pc, machine = %m.fingerprint, "an off-site joined PC was approved: its link machine is now the PC's");
        self.owe_pc_name(pc);
        Ok(())
    }
}

/// The site's link couldn't say which machines it has (`why`): `503`, asked again.
fn link_unreadable(why: impl std::fmt::Display) -> ApiError {
    api_err(
        ErrorCode::Unavailable,
        format!("the site's link can't be asked just now ({why}): try again shortly"),
    )
}

/// Whether a link machine (`listed`: whether it is gone, revoked or left, and its tags;
/// `None`: not on the link) may pair over the pairing service: one joined with an off-site
/// join token and not paired yet. `403` otherwise.
fn offsite_verdict(listed: Option<(bool, &BTreeMap<String, String>)>) -> Result<(), ApiError> {
    match listed {
        Some((false, tags))
            if tags.contains_key(LINK_OFFSITE_TAG) && !tags.contains_key(protocol::LINK_PC_TAG) =>
        {
            Ok(())
        }
        _ => Err(api_err(
            ErrorCode::Forbidden,
            "this machine isn't one that joined with an off-site join token and waits to be paired",
        )),
    }
}

/// A link machine that joined with an off-site join token and isn't paired yet
/// ([`Site::offsite_machine`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OffSiteMachine {
    /// Its fingerprint.
    pub fingerprint: String,
    /// The token's name (its id when it has none), as Vesper Site Manager ▸ Devices marks the request.
    pub token: String,
}

/// Whether a machine joined with an off-site join token (not paired yet) may make request
/// `method` `path` over [`protocol::LINK_PAIRING_SERVICE`]: the pairing routes only, under
/// [`protocol::API_PREFIX`]: `GET /server` (which server it pairs with), `POST /pair`, and
/// `GET` / `DELETE /pair/{pairingId}` (its answer, taking it back). Exact paths (no trailing
/// slash, no further segment, no `..`); a query is not part of `path`. Everything else,
/// the server's web pages and every WebSocket included, is refused.
pub fn offsite_may_reach(method: &str, path: &str) -> bool {
    let Some(rest) = path.strip_prefix(protocol::API_PREFIX) else {
        return false;
    };
    match (method, rest) {
        ("GET", "/server") | ("POST", "/pair") => true,
        ("GET" | "DELETE", r) => r.strip_prefix("/pair/").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|b| b.is_ascii_alphanumeric())
                && id != "upgrade"
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_life_and_name_are_checked() {
        let w = |hours| OffSiteJoinMake { name: None, hours };
        assert_eq!(hours_of(&w(None)).unwrap(), OFFSITE_JOIN_HOURS);
        assert_eq!(hours_of(&w(Some(1))).unwrap(), 1);
        assert_eq!(
            hours_of(&w(Some(OFFSITE_JOIN_HOURS_MAX))).unwrap(),
            OFFSITE_JOIN_HOURS_MAX
        );
        for bad in [0, OFFSITE_JOIN_HOURS_MAX + 1] {
            let e = hours_of(&w(Some(bad))).unwrap_err();
            assert_eq!(e.field.as_deref(), Some("hours"));
        }
        let n = |s: &str| OffSiteJoinMake {
            name: Some(s.into()),
            hours: None,
        };
        assert_eq!(name_of(&n("  ")).unwrap(), None);
        assert_eq!(
            name_of(&n(" Youth Room PC ")).unwrap().as_deref(),
            Some("Youth Room PC")
        );
        assert!(name_of(&n(&"x".repeat(65))).is_err());
    }

    #[test]
    fn a_tokens_state_follows_its_request() {
        let (now, later, before) = (1_000, 2_000, 500);
        let st = |used, asked, exp| state_of(used, asked, exp, now);
        assert_eq!(st(false, None, later), OffSiteJoinState::Waiting);
        assert_eq!(st(false, None, before), OffSiteJoinState::Expired);
        // A machine asked with it: undecided, approved, refused (also once it ran out).
        assert_eq!(st(true, Some(None), later), OffSiteJoinState::Asking);
        assert_eq!(st(true, Some(None), before), OffSiteJoinState::Asking);
        assert_eq!(st(true, Some(Some(true)), before), OffSiteJoinState::Used);
        assert_eq!(
            st(true, Some(Some(false)), later),
            OffSiteJoinState::Refused
        );
        // A plain token used (not one Vesper makes any more): used.
        assert_eq!(st(true, None, later), OffSiteJoinState::Used);
    }

    #[test]
    fn only_an_offsite_machine_not_paired_yet_pairs_and_a_passing_fault_is_asked_again() {
        let tags = |t: &[&str]| -> BTreeMap<String, String> {
            t.iter().map(|k| (k.to_string(), "x".to_string())).collect()
        };
        let off = tags(&[LINK_OFFSITE_TAG]);
        assert!(offsite_verdict(Some((false, &off))).is_ok());
        for (listed, why) in [
            (None, "not on the link"),
            (Some((true, &off)), "revoked or left"),
        ] {
            let e = offsite_verdict(listed).unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{why}");
        }
        for t in [
            tags(&[LINK_OFFSITE_TAG, protocol::LINK_PC_TAG]),
            tags(&[protocol::LINK_PC_TAG]),
            tags(&[]),
        ] {
            let e = offsite_verdict(Some((false, &t))).unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{t:?}");
        }
        // The link not running, or its machines unreadable: not a refusal (the Launcher asks
        // again; a 403 would make it leave, its token spent).
        let e = link_unreadable("the store is busy");
        assert_eq!(e.code, ErrorCode::Unavailable);
        assert!(e.message.contains("the store is busy"), "{}", e.message);
    }

    #[test]
    fn an_offsite_machine_reaches_the_pairing_routes_only() {
        let id = "0123456789abcdef0123456789abcdef";
        for (m, p) in [
            ("GET", "/api/v1/server".to_string()),
            ("POST", "/api/v1/pair".to_string()),
            ("GET", format!("/api/v1/pair/{id}")),
            ("DELETE", format!("/api/v1/pair/{id}")),
        ] {
            assert!(offsite_may_reach(m, &p), "{m} {p}");
        }
        for (m, p) in [
            // Other routes, public or not.
            ("GET", "/api/v1/state"),
            ("GET", "/api/v1/ws"),
            ("GET", "/api/v1/site/pairings"),
            ("POST", "/api/v1/site/pairings/p1/approve"),
            ("GET", "/api/v1/site/pairing-code"),
            ("POST", "/api/v1/phones/enrol"),
            ("POST", "/api/v1/phones/session"),
            ("GET", "/api/v1/updates/packages"),
            ("POST", "/api/v1/pair/upgrade"),
            ("GET", "/api/v1/pair/upgrade"),
            // The pairing routes with another method, shape or prefix.
            ("PUT", "/api/v1/pair"),
            ("GET", "/api/v1/pair"),
            ("POST", "/api/v1/server"),
            ("POST", "/api/v1/pair/"),
            ("GET", "/api/v1/pair/"),
            ("GET", "/api/v1/pair/abc/def"),
            ("GET", "/api/v1/pair/../state"),
            ("GET", "/api/v1/pair/%2e%2e"),
            ("GET", "/api/v1/server/"),
            ("GET", "/api/v2/server"),
            ("GET", "/server"),
            // The web pages.
            ("GET", "/"),
            ("GET", "/index.html"),
            ("get", "/api/v1/server"),
        ] {
            assert!(!offsite_may_reach(m, p), "{m} {p}");
        }
        assert!(!offsite_may_reach(
            "GET",
            &format!("/api/v1/pair/{}", "a".repeat(65))
        ));
    }
}
