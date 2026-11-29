//! The box's site membership: the machine's IDN Node, hosted in this program
//! (`vesper-idn-host`) or the one already running here. Tokens are checked with a check that
//! follows the hosted Node's membership ([`SiteTokens`]); `vesper-mosaic-display join CODE`
//! joins the site with its join code ([`join`]) and `leave` leaves it ([`leave`]), both
//! through the Node this program hosts (`MachineNode::join_with_code`, `leave_site`).
//!
//! A join or leave changes the machine's membership, which only the program hosting the Node
//! may do: while the box's service runs (it hosts the Node), stop it first; the command then
//! hosts the Node with the box's state folder for the join, and the service carries on with
//! the membership once started again. Run as root, the command first becomes the state
//! folder's owner ([`crate::privileges`]), so the Node it hosts never leaves root's files there.

use crate::api::Tokens;
use idn_open_protocol::web::TokenCheck;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use vesper_idn_host::{Backend, Hosting, MachineNode, Mode, Options, SiteStatus};

/// The name this program shows in the Node's list of programs, and as the product that
/// manages the Node it hosts (the Site Manager's "managed by").
pub const APP_NAME: &str = "Vesper Mosaic Display";

/// Why every token is refused while the box isn't in a site.
pub const NOT_ENROLLED: &str =
    "this display box isn't in a site yet (vesper-mosaic-display join CODE): it takes no tokens";

/// Where the token check comes from: the hosted Node's ([`MachineNode::token_check`] for
/// [`AUDIENCE`](protocol::mosaic_box::AUDIENCE)); `None` without one (a client of another Node, or none).
pub type CheckSource = Arc<dyn Fn() -> Option<Arc<TokenCheck>> + Send + Sync>;

/// Site tokens for [`AUDIENCE`](protocol::mosaic_box::AUDIENCE), for this machine alone (`token_check(AUDIENCE).pinned()`),
/// following the Node's membership: a site joined, left or changed while the box runs needs
/// no restart.
pub struct SiteTokens {
    source: CheckSource,
    check: OnceLock<Arc<TokenCheck>>,
}

impl SiteTokens {
    /// Tokens checked with what `source` gives (none: every token refused).
    pub fn new(source: CheckSource) -> SiteTokens {
        SiteTokens {
            source,
            check: OnceLock::new(),
        }
    }

    /// The pinned check, made once the source has one.
    fn check_now(&self) -> Option<Arc<TokenCheck>> {
        if let Some(c) = self.check.get() {
            return Some(c.clone());
        }
        let c = (self.source)()?.pinned();
        Some(self.check.get_or_init(|| c).clone())
    }
}

impl Tokens for SiteTokens {
    fn check(&self, token: &str) -> Result<(), String> {
        let Some(check) = self.check_now().filter(|c| c.available()) else {
            return Err(NOT_ENROLLED.into());
        };
        check.check(token).map(|_| ()).map_err(|e| e.to_string())
    }
}

/// A join code as typed (`482 913`, `482-913`): its six digits.
pub fn normalize_code(code: &str) -> Option<String> {
    let digits: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_digit())).then_some(digits)
}

/// The exit codes of `join` and `leave` (documented in `--help`).
pub mod exit {
    /// Joined (or left).
    pub const OK: u8 = 0;
    /// Something else went wrong.
    pub const FAILED: u8 = 1;
    /// The input: a code that isn't six digits, a `--site` with a port, or several sites found
    /// and no `--site`.
    pub const USAGE: u8 = 2;
    /// Can't from here: the machine's IDN Node runs in another program, none can run, or no
    /// site was found.
    pub const NOT_HERE: u8 = 3;
    /// The site took the code and waits for an admin to approve the box.
    pub const WAITING: u8 = 4;
    /// The site (or the Node) refused: wrong or expired code, denied, already in a site.
    pub const REFUSED: u8 = 5;
    /// No answer from the site in time.
    pub const NO_ANSWER: u8 = 6;
    /// The box's running service can't join: the machine's IDN Node runs in another program
    /// (the service answered `409 otherIdnNode`). Not worth trying again until that Node is
    /// removed and the service restarted.
    pub const OTHER_NODE: u8 = 7;
}

/// Why `join` / `leave` ended without doing it: the sentence and the exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// One of [`exit`].
    pub code: u8,
    /// What to tell the person.
    pub message: String,
}

impl Failure {
    pub fn new(code: u8, message: impl Into<String>) -> Failure {
        Failure {
            code,
            message: message.into(),
        }
    }
}

impl Failure {
    /// As the loopback API answers it (its HTTP status gives the CLI the exit code back,
    /// [`crate::loopback::parse`]).
    pub fn to_api(&self) -> protocol::ApiError {
        use protocol::ErrorCode;
        let code = match self.code {
            exit::USAGE => ErrorCode::BadRequest,
            exit::NOT_HERE => ErrorCode::Unavailable,
            exit::REFUSED => ErrorCode::Conflict,
            exit::OTHER_NODE => ErrorCode::OtherIdnNode,
            _ => ErrorCode::Internal,
        };
        protocol::ApiError::new(code, self.message.clone())
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// What `join` / `leave` did, or why not.
pub type Outcome = Result<String, Failure>;

/// How long a join waits and how often it looks.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// For the site's answer.
    pub wait: Duration,
    /// For sites on the network, when the box has no site address.
    pub search: Duration,
    /// Between looks at the membership.
    pub poll: Duration,
    /// Right after the code went, the membership may still show the state from before it (an
    /// earlier attempt's `wrong_code`, `code_expired`, …, or `code_needed`): an answer that
    /// looks the same as before counts only after this.
    pub grace: Duration,
}

impl Timing {
    /// Waiting `wait` for the answer.
    pub fn new(wait: Duration) -> Timing {
        Timing {
            wait,
            search: Duration::from_secs(4),
            poll: Duration::from_millis(250),
            grace: Duration::from_secs(3),
        }
    }
}

/// Why this program can't change the membership with this Node (`None`: it hosts it);
/// `hint`: what to do when another program runs the machine's Node.
fn not_here<B: Backend>(node: &MachineNode<B>, hint: &str) -> Option<Failure> {
    match node.mode() {
        Mode::Hosted => None,
        Mode::Client => Some(Failure::new(
            exit::NOT_HERE,
            format!(
                "this machine's IDN Node runs in another program ({}): {hint}",
                node.endpoint().unwrap_or_default()
            ),
        )),
        Mode::Unavailable => Some(Failure::new(
            exit::NOT_HERE,
            format!(
                "no IDN Node to join with: {}",
                node.reason().unwrap_or_default()
            ),
        )),
    }
}

/// What to do when the machine's Node runs elsewhere and the service didn't take the code.
const JOIN_ELSEWHERE: &str = "the box's service, which takes the code on its loopback port, \
    doesn't answer there yet (no IDN Node to join with through it): if it is starting, try again \
    in a moment; another IDN Node on the box joins with its own tools (idn-node join CODE) and \
    should be removed before the box runs";
/// The same for `leave`.
const LEAVE_ELSEWHERE: &str = "stop the box's service first (systemctl stop \
    vesper-mosaic-display), run this again, then start the service";

/// Why the box's running service can't take a code while it is another Node's client
/// (`None`: it isn't). Distinct from [`JOIN_ELSEWHERE`] (`exit::OTHER_NODE`, `409
/// otherIdnNode`): the service did answer, and trying again won't help.
fn other_node<B: Backend>(node: &MachineNode<B>) -> Option<Failure> {
    (node.mode() == Mode::Client).then(|| {
        Failure::new(
            exit::OTHER_NODE,
            format!(
                "this machine's IDN Node runs in another program ({}), so the box's service \
                 can't join a site with it: remove that IDN Node and restart the service \
                 (systemctl restart vesper-mosaic-display), or join that Node with its own tools",
                node.endpoint().unwrap_or_default()
            ),
        )
    })
}

/// The site's address to join: `--site`, else the one the box has, else the one site found
/// on the network (set on the Node when it isn't the box's already).
fn choose_site<B: Backend>(
    node: &MachineNode<B>,
    site: Option<&str>,
    t: &Timing,
) -> Result<String, Failure> {
    let refused = |e: String| Failure::new(exit::REFUSED, format!("the site's address: {e}"));
    if let Some(s) = site.map(str::trim).filter(|s| !s.is_empty()) {
        // Its host alone: a site's discovery server is always on IDN's port.
        let s = protocol::site_discovery_address(s)
            .map_err(|e| Failure::new(exit::USAGE, format!("--site: {e}")))?;
        node.set_site(Some(&s)).map_err(refused)?;
        return Ok(s);
    }
    if let Some(s) = node.site_status().and_then(|st| st.server) {
        return Ok(s);
    }
    node.search_sites();
    let until = Instant::now() + t.search;
    let found = loop {
        let found = node.sites_found();
        if !found.is_empty() || Instant::now() >= until {
            break found;
        }
        std::thread::sleep(t.poll);
    };
    match found.as_slice() {
        [] => Err(Failure::new(
            exit::NOT_HERE,
            "no site found on the network: give the site's address with --site HOST \
             (the site's server, as Site ▸ Devices shows it)",
        )),
        [one] => {
            let s = one.server();
            node.set_site(Some(&s)).map_err(refused)?;
            Ok(s)
        }
        many => Err(Failure::new(
            exit::USAGE,
            format!(
                "{} sites found on the network: choose one with --site HOST ({})",
                many.len(),
                many.iter()
                    .map(|s| format!("{} at {}", s.name, s.server()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

/// Hands `code` to the site through `node`, which must host the machine's Node: the site's
/// address from `site`, the box's own, or site search. Returns the site's address; the answer
/// comes in the membership ([`follow`]). What the service's loopback `POST join` runs.
pub fn start_join<B: Backend>(
    node: &MachineNode<B>,
    code: &str,
    site: Option<&str>,
    t: &Timing,
) -> Result<String, Failure> {
    let code = normalize_code(code).ok_or_else(|| {
        Failure::new(
            exit::USAGE,
            "a join code is six digits (as the site shows it)",
        )
    })?;
    if let Some(f) = not_here(node, JOIN_ELSEWHERE) {
        return Err(f);
    }
    if let Some(st) = node.site_status().filter(|s| s.state == "enrolled") {
        return Err(Failure::new(
            exit::REFUSED,
            format!(
                "this box is in a site already ({}): vesper-mosaic-display leave first to join \
                 another",
                st.server.unwrap_or_else(|| "its address unknown".into())
            ),
        ));
    }
    let server = choose_site(node, site, t)?;
    node.join_with_code(&code).map_err(|e| {
        Failure::new(
            exit::REFUSED,
            format!("the IDN Node refused the code for {server}: {e}"),
        )
    })?;
    Ok(server)
}

/// Whether `now` may still be the membership from before the code went (`before`, read just
/// before it): the same final state with the same tries left. `code_needed` always may.
fn maybe_stale(now: &SiteStatus, before: Option<&SiteStatus>) -> bool {
    now.state == "code_needed"
        || before.is_some_and(|b| b.state == now.state && b.code_left == now.code_left)
}

/// What the service's loopback `POST join` runs: [`start_join`], refused at once with
/// [`exit::OTHER_NODE`] while the service is another Node's client.
pub fn service_join<B: Backend>(
    node: &MachineNode<B>,
    code: &str,
    site: Option<&str>,
    t: &Timing,
) -> Result<String, Failure> {
    if normalize_code(code).is_some()
        && let Some(f) = other_node(node)
    {
        return Err(f);
    }
    start_join(node, code, site, t)
}

/// Follows the membership `status` reads after the code went to the site at `server`, until
/// the site's answer or `t.wait`. `before`: the membership read just before the code went;
/// a final state that looks the same as it is the site's answer only after `t.grace`.
pub fn follow(
    mut status: impl FnMut() -> Result<SiteStatus, Failure>,
    before: Option<&SiteStatus>,
    server: &str,
    t: Timing,
) -> Outcome {
    let sent = Instant::now();
    loop {
        let st = status()?;
        let after_grace = sent.elapsed() >= t.grace;
        let answer = st.state == "enrolled" || after_grace || !maybe_stale(&st, before);
        match st.state.as_str() {
            _ if !answer => {}
            "enrolled" => return Ok(format!("joined the site at {server}")),
            "wrong_code" => {
                return Err(Failure::new(
                    exit::REFUSED,
                    format!(
                        "the site says the code is wrong ({} tries left): check it in Site ▸ \
                         Devices and join again",
                        st.code_left.unwrap_or(0)
                    ),
                ));
            }
            "code_expired" => {
                return Err(Failure::new(
                    exit::REFUSED,
                    "the code has expired: make a new one for this box in the site and join \
                     again",
                ));
            }
            "denied" | "revoked" => {
                return Err(Failure::new(
                    exit::REFUSED,
                    "the site refused this box (denied): an admin can allow it in Site ▸ Devices",
                ));
            }
            "error" => {
                return Err(Failure::new(
                    exit::REFUSED,
                    format!(
                        "joining failed: {}",
                        st.error.unwrap_or_else(|| "no reason given".into())
                    ),
                ));
            }
            "code_needed" if after_grace => {
                return Err(Failure::new(
                    exit::REFUSED,
                    "the site still asks for a join code: the code wasn't taken, make a new one \
                     and join again",
                ));
            }
            _ => {}
        }
        if sent.elapsed() >= t.wait {
            return Err(if st.state == "code_accepted" {
                Failure::new(
                    exit::WAITING,
                    "the site took the code and waits for an admin to approve this box (Site ▸ \
                     Devices); it joins once approved, while the box's service runs",
                )
            } else {
                Failure::new(
                    exit::NO_ANSWER,
                    format!(
                        "no answer from the site at {server} within {} s (state: {}): check \
                         the address and the network, then join again",
                        t.wait.as_secs(),
                        if st.state.is_empty() {
                            "unknown"
                        } else {
                            &st.state
                        }
                    ),
                )
            });
        }
        std::thread::sleep(t.poll);
    }
}

/// Joins the site with `code` through `node`, which must host the machine's Node
/// ([`start_join`], then [`follow`]).
pub fn join_with<B: Backend>(
    node: &MachineNode<B>,
    code: &str,
    site: Option<&str>,
    t: Timing,
) -> Outcome {
    let before = node.site_status();
    let server = start_join(node, code, site, &t)?;
    follow(
        || Ok(node.site_status().unwrap_or_default()),
        before.as_ref(),
        &server,
        t,
    )
}

/// Leaves the site (or cancels a join still waiting) through `node`, which must host the
/// machine's Node.
pub fn leave_with<B: Backend>(node: &MachineNode<B>) -> Outcome {
    if let Some(f) = not_here(node, LEAVE_ELSEWHERE) {
        return Err(f);
    }
    let st = node.site_status().unwrap_or_default();
    if matches!(st.state.as_str(), "none" | "") && st.server.is_none() {
        return Ok("this box isn't in a site".into());
    }
    node.leave_site()
        .map(|()| "left the site".into())
        .map_err(|e| Failure::new(exit::REFUSED, format!("the IDN Node didn't leave: {e}")))
}

/// Opens the machine's Node as the box does (hosted with the state in `state_dir`, when
/// `hosting` allows), runs `f` with it, and stops it.
fn with_node(
    state_dir: &Path,
    hosting: Hosting,
    f: impl FnOnce(&MachineNode) -> Outcome,
) -> Outcome {
    let mut opts = Options::new(state_dir).product(APP_NAME);
    opts.hosting = hosting;
    let node = MachineNode::open(opts);
    let r = f(&node);
    if let Err(e) = node.stop() {
        tracing::warn!("stopping the IDN Node: {e}");
    }
    r
}

/// `vesper-mosaic-display join CODE [--site HOST]`: the code checked first; handed to
/// the box's running service on its loopback port (`POST join`, then `GET join` followed),
/// else, with no service answering, joined here by hosting the machine's Node with the box's
/// state (when `hosting` allows).
pub fn join(
    code: &str,
    site: Option<&str>,
    state_dir: &Path,
    hosting: Hosting,
    loopback_port: u16,
    wait: Duration,
) -> Outcome {
    let t = Timing::new(wait);
    if normalize_code(code).is_none() {
        return Err(Failure::new(
            exit::USAGE,
            "a join code is six digits (as the site shows it)",
        ));
    }
    let service = crate::loopback::Service::of_state(loopback_port, state_dir);
    // The membership before the code (an earlier attempt's answer), to tell this code's from it.
    let before = service.join_state().ok();
    match service.join(code, site) {
        Ok(started) => {
            let server = started.server.unwrap_or_else(|| "the site".into());
            follow(|| service.join_state(), before.as_ref(), &server, t)
        }
        Err(crate::loopback::Error::NoService) => {
            with_node(state_dir, hosting, |n| join_with(n, code, site, t))
        }
        Err(crate::loopback::Error::Failed(f)) => Err(f),
    }
}

/// `vesper-mosaic-display leave` (the service stopped).
pub fn leave(state_dir: &Path, hosting: Hosting) -> Outcome {
    with_node(state_dir, hosting, leave_with)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::mosaic_box::AUDIENCE;

    #[test]
    fn codes_are_six_digits_as_typed() {
        assert_eq!(normalize_code("482913").as_deref(), Some("482913"));
        assert_eq!(normalize_code(" 482 913 ").as_deref(), Some("482913"));
        assert_eq!(normalize_code("482-913").as_deref(), Some("482913"));
        assert_eq!(normalize_code("48291"), None);
        assert_eq!(normalize_code("48291x"), None);
        assert_eq!(normalize_code("4829134"), None);
    }

    #[test]
    fn without_a_site_every_token_is_refused() {
        let t = SiteTokens::new(Arc::new(|| None));
        assert_eq!(t.check("idn1.anything"), Err(NOT_ENROLLED.to_string()));
        // A check without a membership behind it (hosted, not joined yet) refuses alike.
        let t = SiteTokens::new(Arc::new(|| Some(TokenCheck::new(AUDIENCE, || None))));
        assert_eq!(t.check("idn1.anything"), Err(NOT_ENROLLED.to_string()));
    }

    #[test]
    fn a_bad_code_is_refused_before_any_node() {
        let e = join(
            "12345",
            None,
            Path::new("/nonexistent"),
            Hosting::ClientOnly,
            1,
            Duration::ZERO,
        )
        .unwrap_err();
        assert_eq!(e.code, exit::USAGE);
        assert!(e.message.contains("six digits"));
    }
}
