//! Off-site join: a PC that can't come to the site's network first (another campus, a home
//! office) joins with an **off-site join token** an admin made in Vesper Site Manager ▸ Pairing codes
//! (`IDNJ1-…`, it carries the site's public addresses).
//!
//! 1. **The join step takes it** where the server's address goes (or the code): pasted, or the
//!    text of its QR code ([`vesper_link_client::as_join_token`]); the window says "Off-site
//!    join". Checked as a whole token before anything is sent ([`not_a_token`]); a pairing code
//!    typed where the address goes is told apart ([`not_a_code`]), and one typed with the token
//!    is refused ([`CODE_NOT_USED`]): from off site nothing reaches the site before approval.
//! 2. **It only asks.** The Launcher's own IDN Node (state in `<state>/link-node/`,
//!    [`crate::link`]) joins with the token (IDN's `LinkHandle::enrol`), from any network, at the
//!    addresses the token carries. The site makes these tokens as IDN's kind that waits: the
//!    join is a request, the Node gets no certificate and nothing of the site, and IDN asks
//!    again by itself every 10 s ([`vesper_link_client::node::LinkState::waiting`]). The PC is
//!    listed in Vesper Site Manager ▸ PCs as asking to join, marked with the token's name. A failed join
//!    keeps nothing (the Node's folder is removed); the reason is put in plain words
//!    ([`enrol_problem`]).
//! 3. **Answered at the site**: approved, IDN admits it and it joins at its next asking (this
//!    Launcher sees its Node enrolled); refused (denied, the token taken back, nobody answered
//!    for an hour), the join ends at once with a plain message and the Node's folder goes. Not
//!    admitted within [`GIVE_UP`] it stops asking too.
//! 4. **Admitted: the keys.** The site tags such a machine so it may open only the site's
//!    pairing service ([`protocol::LINK_PAIRING_SERVICE`]: `GET /server`, `POST /pair`, `GET` /
//!    `DELETE /pair/{id}`). The Launcher's proxy opens that service ([`PcLink::pairing_only`],
//!    not offered to the apps) and pairs over it: approved already, it is paired at once (should
//!    the site have lost that approval, it waits for one as on site, showing its check code).
//!    Asked again by itself when a request ends unanswered or the server can't be asked for a
//!    moment; a refusal, the site no longer having the machine (`409` at the hand-over), or the
//!    server not reachable for [`GIVE_UP`] leaves the site's link (a new token is needed).
//! 5. **Paired**: the server makes the PC's Launcher and app keys as for any PC and turns its
//!    link machine into the PC's (no second enrolment token); the keys' file names the local
//!    proxy as the site's server ([`vesper_client::SiteKeys::via_link`]) and the proxy now opens
//!    the Vesper API: an ordinary linked PC.
//! 6. **The token is never kept**: not logged, not written to any file (only the Node's own
//!    state, which IDN keeps without it, and the mark [`crate::link::OFF_SITE`], which holds
//!    only since when it asks), gone once used; it is never shown again. Restarted while it
//!    asks or waits to be paired, the Launcher takes up the Node again from its state.
//!
//! Only on a PC whose Launcher hosts its own Node: where a Vesper server or Vesper Mosaic
//! Display hosts the machine's Node (in its own site), the join is refused, plainly.
//!
//! [`PcLink::pairing_only`]: crate::link::PcLink::pairing_only

use crate::launcher::{Launcher, LauncherError, io};
use crate::link::{OFF_SITE, PcLink, lock};
use crate::setup::{JoinState, ServerAt};
use idn_common::code::{Code, code_of};
use std::io::ErrorKind as K;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use vesper_client::pairing::{self, PairAnswer};
use vesper_link_client::node::LinkNode;
use vesper_link_client::proxy::{self, Proxy};

/// How long the join waits for the Node's link to reach the site.
const ENROL_WAIT: Duration = Duration::from_secs(30);
/// How often a waiting request's answer is asked for.
const ASK_EVERY: Duration = Duration::from_secs(2);
/// A pairing that couldn't be asked (the link down a moment) is asked again this long after.
const RETRY: Duration = Duration::from_secs(5);
/// How long a new join waits for the leave of a link left a moment ago.
const LEAVE_WAIT: Duration = Duration::from_secs(30);
/// The site's server not reachable over the link this long (each try failing: the site may
/// have removed this machine), or no answer to this PC's request to join this long, the join
/// is given up: it leaves the link (stops asking) and asks for a new token. The site refuses
/// an unanswered request after the same hour (`vesper_site::pairing::OFFSITE_ASK_LIFE`).
pub const GIVE_UP: Duration = Duration::from_secs(60 * 60);
/// While asking to join, how often the Node's own status is read (nothing goes over the
/// network for it: IDN asks the site by itself).
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Neither asking, nor joined, nor refused this long (the request gone, say after a restart
/// IDN didn't carry it over): the join is given up.
const LOST_AFTER: Duration = Duration::from_secs(60);

/// Said when a pairing code is typed with an off-site join token.
pub const CODE_NOT_USED: &str = "From off site this PC asks to join, and someone at the site approves it in Vesper Site Manager › PCs: a pairing code can't be used. Choose \"Ask to join\" and paste the token again.";

/// The note of an off-site join whose pairing code wasn't right (it waits for an approval).
pub const CODE_WRONG_NOTE: &str = "The pairing code wasn't right";

/// Where to make a new token, said in each refusal.
const NEW_TOKEN: &str = "Ask the site's administrator for a new one (Vesper Site Manager › Pairing codes › Off-site join).";

/// The Node joined with an off-site join token and wasn't paired yet (`dir`: the link's
/// folder): taken up again after a restart.
pub fn waiting_to_pair(dir: &Path) -> bool {
    dir.join(OFF_SITE).exists() && dir.join("node.toml").exists()
}

/// The mark's text while the PC asks to join since `unix` seconds.
fn asking_mark(unix: u64) -> String {
    format!("asking {unix}")
}

/// Since when (Unix seconds) the PC asks to join, by the mark in `dir` (`None`: it doesn't ask:
/// admitted already, or no mark).
pub fn asking_since(dir: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(dir.join(OFF_SITE)).ok()?;
    text.trim().strip_prefix("asking ")?.trim().parse().ok()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What an asking PC's Node says now, for its loop.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// Still asking (or not told yet).
    Asking,
    /// Admitted: on the site's link.
    Admitted,
    /// Refused: IDN's words.
    Refused(String),
    /// Neither asking, nor joined, nor refused.
    Lost,
}

fn asked_of(st: &vesper_link_client::node::LinkState) -> Asked {
    if let Some(why) = st.waiting_error.as_deref() {
        return Asked::Refused(why.to_string());
    }
    if st.waiting.is_some() {
        return Asked::Asking;
    }
    if st.enrolled {
        return Asked::Admitted;
    }
    Asked::Lost
}

/// What the setup says once the site refused this PC's request (`why`: IDN's words).
fn refused_problem(why: &str) -> String {
    format!(
        "The site didn't let this PC join ({why}): someone there refused it, the token was taken back, or nobody answered in time. It has stopped asking. {NEW_TOKEN}"
    )
}

/// What the setup says once nobody answered for [`GIVE_UP`].
fn unanswered_problem() -> String {
    format!(
        "Nobody at the site answered this PC's request to join within {} minutes. It has stopped asking: to try again it needs a new off-site join token. {NEW_TOKEN}",
        GIVE_UP.as_secs() / 60
    )
}

/// What the setup says once the request went (neither asking nor joined, not refused).
fn lost_problem() -> String {
    format!(
        "This PC's request to join the site is no longer there (it may have been restarted while it asked). It has stopped asking: to try again it needs a new off-site join token. {NEW_TOKEN}"
    )
}

/// `text`, typed where the site's server's address goes, is a pairing code (six digits):
/// said plainly, rather than looked for as a server named "482913".
pub fn not_a_code(text: &str) -> Result<(), LauncherError> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(LauncherError::Invalid(
            "That's a pairing code, not an address: type the site's server's name or address, choose \"I have a pairing code\" and type the code there. From off site, paste the off-site join token (IDNJ1-…) here instead.".into(),
        ));
    }
    Ok(())
}

/// `token` (meant as one: [`vesper_link_client::as_join_token`]) is a whole enrolment token:
/// the addresses it carries. Refused in plain words otherwise.
pub fn not_a_token(token: &str) -> Result<Vec<String>, LauncherError> {
    match vesper_link_client::join_token_urls(token) {
        Ok(urls) if !urls.is_empty() => Ok(urls),
        Ok(_) => Err(LauncherError::Invalid(
            "This token carries no address of the site: it can't be used from here. Ask the site's administrator for a new one, made once remote access is set up.".into(),
        )),
        Err(_) => Err(LauncherError::Invalid(
            "That isn't a whole off-site join token: it starts with IDNJ1- and is one long line of letters and digits. Copy all of it again, or scan its QR code.".into(),
        )),
    }
}

/// The site's refusal of a join (or the network's failure), in plain words: `e` IDN's (its
/// code says which refusal), `urls` the addresses the token carries. Never carries the token.
pub fn enrol_problem(e: &std::io::Error, urls: &[String]) -> String {
    match code_of(e) {
        Code::CodeUsed => {
            return format!(
                "This off-site join token was used already: a token works once. {NEW_TOKEN}"
            );
        }
        Code::CodeExpired => {
            return format!(
                "This off-site join token ran out: it lasts only as long as was chosen when it was made. {NEW_TOKEN}"
            );
        }
        Code::CodeRevoked => {
            return format!(
                "This off-site join token was taken back by the site's administrator. {NEW_TOKEN}"
            );
        }
        Code::Busy => {
            return "The site's server is busy just now. Try the same token again in a moment: it wasn't used.".into();
        }
        _ => {}
    }
    match e.kind() {
        K::NotConnected
        | K::TimedOut
        | K::ConnectionRefused
        | K::ConnectionReset
        | K::ConnectionAborted
        | K::AddrNotAvailable
        | K::HostUnreachable
        | K::NetworkUnreachable
        | K::NetworkDown => format!(
            "The site can't be reached at the address in the token ({}). Check that remote access is set up at the site (Vesper Site Manager › Remote access: its public address, and the router or firewall letting UDP port {} in), and that this PC is on the internet. Then try the same token again: it wasn't used.",
            urls.join(", "),
            protocol::LINK_QUIC_PORT
        ),
        K::PermissionDenied | K::NotFound => format!(
            "The site refused this token: it was used already, it ran out, or it was taken back. {NEW_TOKEN}"
        ),
        K::InvalidInput | K::InvalidData => {
            "That isn't an off-site join token for this site: it may be another kind of code. Copy the off-site join token (IDNJ1-…) again, or scan its QR code.".into()
        }
        _ => format!("This PC couldn't join the site's link: {e}"),
    }
}

/// Clears [`crate::link::LinkSlot::off_site_busy`] when the join ends, however it ends.
struct Busy(Arc<Launcher>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.link.off_site_busy.store(false, Ordering::SeqCst);
    }
}

impl Launcher {
    /// `POST /launcher/v1/setup/join` with an off-site join token: asks to join the site with
    /// it (a pairing `code` is refused: nothing reaches the site before approval). The setup
    /// as it is then: asking (off site); admitted, the keys are fetched in the background.
    pub async fn join_off_site(
        self: &Arc<Self>,
        token: String,
        code: Option<String>,
    ) -> Result<JoinState, LauncherError> {
        let urls = not_a_token(&token)?;
        if code.as_deref().is_some_and(|c| !c.trim().is_empty()) {
            return Err(LauncherError::Invalid(CODE_NOT_USED.into()));
        }
        if lock(&self.site).is_some() {
            return Err(LauncherError::Invalid(
                "this machine is in a site already: leave it first".into(),
            ));
        }
        if let Some((name, _)) = self.machine_node_api() {
            return Err(LauncherError::Invalid(format!(
                "This PC runs {name}, whose IDN Node is the machine's link: an off-site join token is for a PC with only the Launcher and its apps. Join this PC on the site's network instead."
            )));
        }
        if lock(&self.link.asking).is_some() {
            return Err(LauncherError::Invalid(
                "This PC is asking to join a site already: wait for the answer, or Cancel first."
                    .into(),
            ));
        }
        if lock(&self.link.running).is_some() {
            return Err(LauncherError::Invalid(
                "This PC is on a site's link already, waiting to be paired: wait for the approval, or Cancel first.".into(),
            ));
        }
        if self.link.off_site_busy.swap(true, Ordering::SeqCst) {
            return Err(LauncherError::Invalid(
                "This PC is joining a site's link already: wait for it.".into(),
            ));
        }
        let _busy = Busy(self.clone());
        self.cancel_join();
        let round = self.link.off_site_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let dir = self.link_dir();
        let leaving = self.link.leaving.clone();
        let joined = tokio::task::spawn_blocking(move || {
            // A link left a moment ago (Cancel, a refusal) still removing its folder: done
            // first, or it would remove the new Node's state.
            if !crate::link::wait_left(&leaving, LEAVE_WAIT) {
                return Err(std::io::Error::other(
                    "This PC is still leaving the site's link it was on: try again in a moment.",
                ));
            }
            // Not in a site: anything in the link's folder is left over. A new Node.
            let _ = std::fs::remove_dir_all(&dir);
            let node = LinkNode::start(&dir)?;
            let st = match node.enrol(&token, ENROL_WAIT) {
                Ok(st) => st,
                Err(e) => {
                    // Nothing is kept that could join again: the Node's folder goes.
                    let _ = node.stop();
                    let _ = std::fs::remove_dir_all(&dir);
                    return Err(std::io::Error::new(e.kind(), enrol_problem(&e, &urls)));
                }
            };
            drop(token);
            // A token that waits (the site's off-site joins): only asking. (A plain token,
            // made elsewhere, enrols at once: then it pairs over the link straight away.)
            let asking = !st.enrolled || st.waiting.is_some();
            let mark = if asking {
                asking_mark(unix_now())
            } else {
                String::new()
            };
            std::fs::write(dir.join(OFF_SITE), mark)?;
            Ok((node, asking))
        })
        .await
        .map_err(io)?;
        let (node, asking) = match joined {
            Ok(n) => n,
            Err(e) => {
                let why = e.to_string();
                tracing::warn!("the off-site join didn't reach the site: {why}");
                *lock(&self.joining) = JoinState::NotJoined {
                    problem: Some(why.clone()),
                };
                return Err(LauncherError::Invalid(why));
            }
        };
        let node = Arc::new(node);
        if asking {
            tracing::info!(
                "this PC asks off site to join the site: waiting for someone there to approve it"
            );
            self.off_site_asking(node, round, unix_now());
            return Ok(self.join_state());
        }
        tracing::info!(
            "this PC joined the site's link with an off-site join token: asking to pair over it"
        );
        self.off_site_link(node).await?;
        // The first answer here; the rest in the background.
        self.off_site_ask(round, None).await;
        Ok(self.join_state())
    }

    /// The PC asks to join with `node` (since `since`, Unix seconds): the setup says so, and a
    /// loop reads the Node's status until it is admitted, refused, given up or cancelled
    /// (`round` no longer the loop's).
    fn off_site_asking(self: &Arc<Self>, node: Arc<LinkNode>, round: u64, since: u64) {
        *lock(&self.link.asking) = Some(node);
        *lock(&self.link.error) = None;
        *lock(&self.joining) = JoinState::Waiting {
            server: String::new(),
            server_name: String::new(),
            pairing_id: String::new(),
            expires_in_seconds: GIVE_UP
                .as_secs()
                .saturating_sub(unix_now().saturating_sub(since)),
            check_code: None,
            identity: ServerAt::default(),
            off_site: true,
            asking: true,
            note: None,
        };
        let l = self.clone();
        tokio::spawn(async move { l.off_site_await_answer(round, since).await });
    }

    /// Reads the asking Node's status every [`LOOK_EVERY`] until the site answers.
    async fn off_site_await_answer(self: Arc<Self>, round: u64, since: u64) {
        let live = |l: &Self| {
            l.link.off_site_gen.load(Ordering::SeqCst) == round && lock(&l.site).is_none()
        };
        let mut lost_since: Option<Instant> = None;
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            if !live(&self) {
                return;
            }
            let Some(node) = lock(&self.link.asking).clone() else {
                return;
            };
            let st = match tokio::task::spawn_blocking(move || node.state()).await {
                Ok(st) => st,
                Err(_) => return,
            };
            if !live(&self) {
                return;
            }
            let asked = asked_of(&st);
            if asked != Asked::Lost {
                lost_since = None;
            }
            match asked {
                Asked::Admitted => {
                    tracing::info!("the site let this PC in: fetching its keys over the link");
                    self.off_site_admitted(round).await;
                    return;
                }
                Asked::Refused(why) => {
                    tracing::warn!("the site refused this PC's request to join: {why}");
                    self.off_site_give_up(refused_problem(&why)).await;
                    return;
                }
                Asked::Lost => {
                    let at = *lost_since.get_or_insert_with(Instant::now);
                    if at.elapsed() >= LOST_AFTER {
                        tracing::warn!("this PC's request to join is gone: {:?}", st.error);
                        self.off_site_give_up(lost_problem()).await;
                        return;
                    }
                }
                Asked::Asking => {}
            }
            let waited = unix_now().saturating_sub(since);
            if waited >= GIVE_UP.as_secs() {
                tracing::warn!("nobody at the site answered this PC's request to join");
                self.off_site_give_up(unanswered_problem()).await;
                return;
            }
            if let JoinState::Waiting {
                asking: true,
                expires_in_seconds,
                ..
            } = &mut *lock(&self.joining)
            {
                *expires_in_seconds = GIVE_UP.as_secs() - waited;
            }
        }
    }

    /// Admitted: the Node is on the site's link now. The mark says so, the pairing-only proxy
    /// starts, and the Launcher pairs over it (approved already: at once).
    async fn off_site_admitted(self: &Arc<Self>, round: u64) {
        // Kept as the asking Node until the link holds it, so no look starts another Node in
        // its folder meanwhile.
        let Some(node) = lock(&self.link.asking).clone() else {
            return;
        };
        let _ = std::fs::write(self.link_dir().join(OFF_SITE), b"");
        *lock(&self.joining) = JoinState::Waiting {
            server: String::new(),
            server_name: String::new(),
            pairing_id: String::new(),
            expires_in_seconds: 0,
            check_code: None,
            identity: ServerAt::default(),
            off_site: true,
            asking: false,
            note: Some("The site let this PC in: fetching its keys…".into()),
        };
        let linked = self.off_site_link(node).await;
        lock(&self.link.asking).take();
        if let Err(e) = linked {
            tracing::warn!("the off-site join's link proxy didn't start: {e}");
            *lock(&self.link.error) = Some(e.to_string());
            return;
        }
        self.off_site_ask(round, None).await;
    }

    /// Starts the pairing-only proxy on `node` and keeps it as the PC's link.
    async fn off_site_link(&self, node: Arc<LinkNode>) -> Result<(), LauncherError> {
        let open = node.opener_for(protocol::LINK_PAIRING_SERVICE);
        let at = |port: u16| std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let p = match Proxy::start(at(protocol::LINK_PROXY_PORT), open.clone(), proxy::WAIT).await {
            Ok(p) => p,
            Err(_) => Proxy::start(at(0), open, proxy::WAIT).await.map_err(io)?,
        };
        *lock(&self.link.error) = None;
        *lock(&self.link.running) = Some(PcLink {
            node,
            proxy: p,
            pairing_only: true,
        });
        Ok(())
    }

    /// The pairing-only proxy's address while the off-site join waits to be paired (`None`
    /// otherwise). Not offered to the apps.
    pub fn off_site_proxy(&self) -> Option<String> {
        lock(&self.link.running)
            .as_ref()
            .filter(|l| l.pairing_only)
            .map(|l| l.proxy.url())
    }

    /// Asks to pair over the off-site link (with `code` the first time), and keeps asking
    /// until it is paired, refused or cancelled (`round` no longer the loop's): the first answer
    /// awaited, the rest in the background.
    async fn off_site_ask(self: &Arc<Self>, round: u64, code: Option<String>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let l = self.clone();
        tokio::spawn(async move {
            let mut first = Some(tx);
            let mut code = code;
            let mut down_since = None;
            while l
                .off_site_round(round, code.take(), &mut first, &mut down_since)
                .await
            {
                if let Some(t) = first.take() {
                    let _ = t.send(());
                }
                tokio::time::sleep(RETRY).await;
            }
            if let Some(t) = first.take() {
                let _ = t.send(());
            }
        });
        let _ = rx.await;
    }

    /// One request: asked, then waited on until it ends. `true`: ask again (ended unanswered,
    /// a wrong code, the server not reachable a moment); `false`: done (paired, refused, no
    /// longer on the site, not reachable for [`GIVE_UP`], cancelled). `down_since`: since when
    /// the server couldn't be reached, across rounds.
    async fn off_site_round(
        self: &Arc<Self>,
        round: u64,
        code: Option<String>,
        first: &mut Option<tokio::sync::oneshot::Sender<()>>,
        down_since: &mut Option<Instant>,
    ) -> bool {
        let live = |l: &Self| {
            l.link.off_site_gen.load(Ordering::SeqCst) == round && lock(&l.site).is_none()
        };
        if !live(self) {
            return false;
        }
        let Some(url) = self.off_site_proxy() else {
            return false;
        };
        let req = protocol::PairRequest {
            code: code.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()),
            client_name: self.machine_name(),
            browser: None,
            launcher: Some(self.machine_id().to_string()),
            app_keys: self.is_display_box().then_some(false),
        };
        let typed = req.code.is_some();
        let u = url.clone();
        let asked = tokio::task::spawn_blocking(move || {
            let who = crate::setup::server_identity(&u)?;
            let c = vesper_client::Client::new(&u);
            Ok::<_, String>((who, pairing::pair(&c, &req)))
        })
        .await;
        let (who, answer) = match asked {
            Ok(Ok(x)) => x,
            Ok(Err(why)) => {
                if !live(self) {
                    return false;
                }
                if given_up(down_since, Instant::now()) {
                    tracing::warn!("the off-site joined PC can't reach the site's server: {why}");
                    self.off_site_give_up(unreachable_problem(&why)).await;
                    return false;
                }
                self.off_site_note(
                    &url,
                    format!("The site's server can't be asked just now ({why}): trying again."),
                );
                return true;
            }
            Err(_) => return false,
        };
        *down_since = None;
        let at = ServerAt {
            server_id: who.id.clone(),
            site_id: who.site_id.clone().unwrap_or_default(),
            site_name: who.name.clone(),
        };
        let mut answer = answer;
        loop {
            if !live(self) {
                // Cancelled meanwhile: `cancel_join` takes the request back.
                return false;
            }
            match answer {
                PairAnswer::Paired(_) | PairAnswer::Waiting(_) => {
                    let waiting = match &answer {
                        PairAnswer::Waiting(p) => Some(p.pairing_id.clone()),
                        _ => None,
                    };
                    if let Err(e) = self.took_answer(&url, &who.name, &at, answer, true) {
                        tracing::error!("the off-site join: {e}");
                        *lock(&self.joining) = JoinState::NotJoined {
                            problem: Some(e.to_string()),
                        };
                        return false;
                    }
                    // The join's own call has its first answer.
                    if let Some(t) = first.take() {
                        let _ = t.send(());
                    }
                    let Some(id) = waiting else {
                        tracing::info!("the off-site joined PC paired with a code");
                        return false;
                    };
                    tokio::time::sleep(ASK_EVERY).await;
                    let (u, i) = (url.clone(), id.clone());
                    let next = tokio::task::spawn_blocking(move || {
                        pairing::status(&vesper_client::Client::new(&u), &i)
                    })
                    .await
                    .ok()
                    .flatten();
                    answer = match next {
                        Some(a) => {
                            *down_since = None;
                            a
                        }
                        None if given_up(down_since, Instant::now()) => {
                            if !live(self) {
                                return false;
                            }
                            tracing::warn!(
                                "the off-site joined PC can't reach the site's server while it waits"
                            );
                            self.off_site_give_up(unreachable_problem("no answer over the link"))
                                .await;
                            return false;
                        }
                        // The link down a moment: the same request, asked again.
                        None => PairAnswer::Waiting(protocol::PairPending {
                            pairing_id: id,
                            expires_in_seconds: self.waiting_expiry(),
                            code_wrong: false,
                            check_code: self.waiting_check_code(),
                        }),
                    };
                }
                PairAnswer::No(why) if pairing::is_refusal(&why) => {
                    tracing::warn!("the off-site joined PC was refused: {why}");
                    let problem = format!(
                        "The site's administrator didn't approve this PC ({}). It has left the site's link; to try again, {}",
                        why.trim_start_matches(pairing::REFUSED),
                        "ask for a new off-site join token."
                    );
                    self.off_site_give_up(problem).await;
                    return false;
                }
                PairAnswer::No(why) if pairing::is_conflict(&why) => {
                    // At the hand-over: its link machine is no longer on the site (revoked,
                    // left): asking again can't help.
                    tracing::warn!("the off-site joined PC is no longer on the site: {why}");
                    let problem = format!(
                        "This PC is no longer on the site's link (it was removed), so it couldn't be paired. To join again it needs a new off-site join token. {NEW_TOKEN}"
                    );
                    self.off_site_give_up(problem).await;
                    return false;
                }
                PairAnswer::No(why) if typed && pairing::is_code_wrong(&why) => {
                    self.off_site_note(
                        &url,
                        format!("{CODE_WRONG_NOTE} (or it changed meanwhile): this PC asks for someone to approve it instead."),
                    );
                    return true;
                }
                PairAnswer::No(why) => {
                    // Ended unanswered, or not reachable: a new request.
                    tracing::info!("the off-site joined PC asks again: {why}");
                    self.off_site_note(&url, format!("{why}: asking again."));
                    return true;
                }
            }
        }
    }

    /// The waiting request's expiry as last told (0: none waiting).
    fn waiting_expiry(&self) -> u64 {
        match &*lock(&self.joining) {
            JoinState::Waiting {
                expires_in_seconds, ..
            } => *expires_in_seconds,
            _ => 0,
        }
    }

    /// The waiting request's check code as last told.
    fn waiting_check_code(&self) -> Option<String> {
        match &*lock(&self.joining) {
            JoinState::Waiting { check_code, .. } => check_code.clone(),
            _ => None,
        }
    }

    /// The off-site join's state says `note` (the request kept as it is, or a waiting state
    /// with none yet).
    fn off_site_note(&self, url: &str, note: String) {
        let mut j = lock(&self.joining);
        match &mut *j {
            JoinState::Waiting { note: n, .. } => *n = Some(note),
            _ => {
                *j = JoinState::Waiting {
                    server: url.to_string(),
                    server_name: String::new(),
                    pairing_id: String::new(),
                    expires_in_seconds: 0,
                    check_code: None,
                    identity: ServerAt::default(),
                    off_site: true,
                    asking: false,
                    note: Some(note),
                }
            }
        }
    }

    /// Cancelled (`cancel_join`): the off-site join asking to join, or its link not paired yet,
    /// stops its loop and is taken off this Launcher; the returned work leaves the site's link
    /// (stops asking) and removes the Node's folder (blocking: run it on a thread of its own).
    /// `None`: no such join.
    pub(crate) fn off_site_cancelled(&self) -> Option<Box<dyn FnOnce() + Send + 'static>> {
        if lock(&self.site).is_some() {
            return None;
        }
        let dir = self.link_dir();
        {
            let mut asking = lock(&self.link.asking);
            if asking.is_some() {
                self.link.off_site_gen.fetch_add(1, Ordering::SeqCst);
                let leaving = self.link.leave_starts();
                let node = asking.take()?;
                drop(asking);
                // Admitted that moment: its pairing-only link (the same Node) goes too.
                let mut running = lock(&self.link.running);
                let linked = running
                    .as_ref()
                    .is_some_and(|l| l.pairing_only)
                    .then(|| running.take())
                    .flatten();
                drop(running);
                tracing::info!("the off-site join is cancelled: this PC stops asking to join");
                return Some(Box::new(move || {
                    drop(linked);
                    leave_node(node, &dir, leaving)
                }));
            }
        }
        let mut running = lock(&self.link.running);
        if !running.as_ref().is_some_and(|l| l.pairing_only) {
            return None;
        }
        self.link.off_site_gen.fetch_add(1, Ordering::SeqCst);
        let leaving = self.link.leave_starts();
        let l = running.take()?;
        drop(running);
        tracing::info!("the off-site join is cancelled: this PC leaves the site's link");
        Some(Box::new(move || leave_and_remove(l, &dir, leaving)))
    }

    /// Given up (refused, no longer on the site, not reachable): leaves the site's link, and
    /// the setup says `problem`.
    async fn off_site_give_up(&self, problem: String) {
        self.off_site_leave().await;
        *lock(&self.joining) = JoinState::NotJoined {
            problem: Some(problem),
        };
    }

    /// Refused or given up: leaves the site's link (or stops asking) and removes the Node's
    /// folder.
    async fn off_site_leave(&self) {
        self.link.off_site_gen.fetch_add(1, Ordering::SeqCst);
        let (asking, l, leaving) = {
            let mut asking = lock(&self.link.asking);
            let mut running = lock(&self.link.running);
            let leaving = (asking.is_some() || running.is_some()).then(|| self.link.leave_starts());
            (asking.take(), running.take(), leaving)
        };
        let dir = self.link_dir();
        let Some(leaving) = leaving else { return };
        let _ = tokio::task::spawn_blocking(move || match (l, asking) {
            (Some(l), a) => {
                drop(a);
                leave_and_remove(l, &dir, leaving)
            }
            (None, Some(node)) => leave_node(node, &dir, leaving),
            (None, None) => {}
        })
        .await;
    }

    /// Restarted while the off-site join asked to join or waited to be paired: the Node starts
    /// again from its state (no token: IDN holds what it needs). Asking still (the mark says
    /// since when): its loop again. Admitted: the pairing-only proxy, and a new request.
    pub(crate) async fn off_site_resume(self: &Arc<Self>) {
        if lock(&self.link.failed)
            .as_ref()
            .is_some_and(|(t, _)| t.elapsed() < crate::link::RETRY_AFTER)
        {
            return;
        }
        let dir = self.link_dir();
        let since = asking_since(&dir);
        let started = tokio::task::spawn_blocking(move || LinkNode::start(&dir)).await;
        let node = match started {
            Ok(Ok(n)) => Arc::new(n),
            Ok(Err(e)) => {
                tracing::warn!("the off-site join's link didn't start again: {e}");
                *lock(&self.link.error) = Some(e.to_string());
                *lock(&self.link.failed) = Some((std::time::Instant::now(), None));
                return;
            }
            Err(_) => return,
        };
        let round = self.link.off_site_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(since) = since {
            tracing::info!("the off-site join asks to join again after a restart");
            self.off_site_asking(node, round, since);
            return;
        }
        if let Err(e) = self.off_site_link(node).await {
            *lock(&self.link.error) = Some(e.to_string());
            *lock(&self.link.failed) = Some((std::time::Instant::now(), None));
            return;
        }
        tracing::info!("the off-site joined PC is on the site's link again: asking to pair");
        let l = self.clone();
        tokio::spawn(async move { l.off_site_ask(round, None).await });
    }

    /// Paired after joining off site: the same Node, its proxy now to the Vesper API (at the
    /// same port when free), the mark gone, the keys' file naming the proxy.
    pub(crate) async fn off_site_paired(&self) {
        self.link.off_site_gen.fetch_add(1, Ordering::SeqCst);
        let Some(old) = lock(&self.link.running).take() else {
            return;
        };
        let PcLink { node, proxy: p, .. } = old;
        let port = p
            .url()
            .rsplit(':')
            .next()
            .and_then(|x| x.parse::<u16>().ok());
        drop(p);
        let at = |port: u16| std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let mut started = None;
        for port in [
            port.unwrap_or(protocol::LINK_PROXY_PORT),
            protocol::LINK_PROXY_PORT,
            0,
        ] {
            if let Ok(p) = Proxy::start(at(port), node.opener(), proxy::WAIT).await {
                started = Some(p);
                break;
            }
        }
        let Some(p) = started else {
            *lock(&self.link.error) = Some("the proxy didn't start again".into());
            return;
        };
        let _ = std::fs::remove_file(self.link_dir().join(OFF_SITE));
        self.via_link_server(&p.url());
        tracing::info!(proxy = %p.url(), "the off-site joined PC is paired: its apps reach the server over the link");
        *lock(&self.link.error) = None;
        *lock(&self.link.running) = Some(PcLink {
            node,
            proxy: p,
            pairing_only: false,
        });
    }
}

/// The site's server couldn't be asked once more (`down_since`: since when, set here the first
/// time): whether that has gone on for [`GIVE_UP`].
fn given_up(down_since: &mut Option<Instant>, now: Instant) -> bool {
    now.saturating_duration_since(*down_since.get_or_insert(now)) >= GIVE_UP
}

/// What the setup says once the server wasn't reachable for [`GIVE_UP`] (`why`: the last
/// failure).
fn unreachable_problem(why: &str) -> String {
    format!(
        "This PC couldn't reach the site's server over the link for {} minutes ({why}): the site may have removed it. It has left the site's link: to join again it needs a new off-site join token. {NEW_TOKEN}",
        GIVE_UP.as_secs() / 60
    )
}

/// Leaves the site's link with `l`'s Node, stops it and removes its folder `dir`; the leave
/// (`leaving`) counts until then, so no new Node starts in `dir` meanwhile. Blocking.
fn leave_and_remove(l: PcLink, dir: &Path, leaving: crate::link::Leaving) {
    let PcLink { node, proxy: p, .. } = l;
    drop(p);
    leave_node(node, dir, leaving);
}

/// Leaves the site (an asking Node stops asking) with `node`, stops it and removes its folder
/// `dir`; the leave (`_leaving`) counts until then. Blocking.
fn leave_node(node: Arc<LinkNode>, dir: &Path, _leaving: crate::link::Leaving) {
    if let Err(e) = node.leave() {
        tracing::warn!("the off-site join: leaving the site's link: {e}");
    }
    if let Ok(n) = Arc::try_unwrap(node) {
        let _ = n.stop();
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_is_said_in_plain_words() {
        let urls = ["idn://site.example.invalid:29206".to_string()];
        let p = |k: K, m: &str| enrol_problem(&std::io::Error::new(k, m), &urls);
        let coded = |c: Code| enrol_problem(&c.io("no"), &urls);
        assert!(coded(Code::CodeUsed).contains("used already: a token works once"));
        assert!(coded(Code::CodeExpired).contains("token ran out"));
        assert!(coded(Code::CodeRevoked).contains("was taken back by"));
        assert!(coded(Code::Busy).contains("Try the same token again"));
        // A refusal IDN doesn't say more about: all three, and where to get a new one.
        for k in [K::PermissionDenied, K::NotFound] {
            let t = p(k, "refused");
            assert!(
                t.contains("used already, it ran out, or it was taken back"),
                "{t}"
            );
            assert!(t.contains("Off-site join"), "{t}");
        }
        // Not reachable: the token's address, remote access, and that it wasn't used.
        for k in [K::NotConnected, K::TimedOut, K::ConnectionRefused] {
            let t = p(k, "no route");
            assert!(t.contains("site.example.invalid:29206"), "{t}");
            assert!(t.contains("Remote access") && t.contains("29206"), "{t}");
            assert!(t.contains("wasn't used"), "{t}");
        }
        assert!(p(K::InvalidInput, "bad").contains("another kind of code"));
        assert!(p(K::Other, "something").ends_with("something"));
    }

    #[test]
    fn an_unreachable_server_is_given_up_after_a_while() {
        let t0 = Instant::now();
        let mut since = None;
        assert!(
            !given_up(&mut since, t0),
            "the first failure starts the count"
        );
        assert_eq!(since, Some(t0));
        assert!(!given_up(&mut since, t0 + GIVE_UP - Duration::from_secs(1)));
        assert!(given_up(&mut since, t0 + GIVE_UP));
        // An answer in between starts it over.
        since = None;
        assert!(!given_up(&mut since, t0 + GIVE_UP));
        let p = unreachable_problem("the stream didn't open");
        assert!(
            p.contains("60 minutes") && p.contains("the stream didn't open"),
            "{p}"
        );
        assert!(
            p.contains("new off-site join token") && p.contains("Off-site join"),
            "{p}"
        );
    }

    #[test]
    fn a_token_and_a_code_are_told_apart() {
        for code in ["482913", "482 913", " 482 913 "] {
            let e = not_a_code(code).unwrap_err().to_string();
            assert!(e.starts_with("That's a pairing code"), "{e}");
        }
        for fine in [
            "192.168.1.20",
            "booth-server",
            "4829130",
            "http://192.0.2.1:5555",
        ] {
            assert!(not_a_code(fine).is_ok(), "{fine}");
        }
        let e = not_a_token("IDNJ1-NOTWHOLE").unwrap_err().to_string();
        assert!(
            e.starts_with("That isn't a whole off-site join token"),
            "{e}"
        );
        let t = idn_link_token(&["idn://site.example.invalid:29206"]);
        assert_eq!(
            not_a_token(&t).unwrap(),
            ["idn://site.example.invalid:29206"]
        );
    }

    /// A synthetic token (a made-up CA) with `urls`.
    fn idn_link_token(urls: &[&str]) -> String {
        idn_link::token::Token::new(
            &"ab".repeat(32),
            urls.iter().map(|u| u.to_string()).collect(),
        )
        .unwrap()
        .encode()
    }

    #[test]
    fn an_asking_node_is_read_as_asking_admitted_refused_or_lost() {
        use vesper_link_client::node::LinkState;
        let st = |enrolled, waiting: Option<&str>, error: Option<&str>| LinkState {
            enrolled,
            waiting: waiting.map(str::to_string),
            waiting_error: error.map(str::to_string),
            ..LinkState::default()
        };
        assert_eq!(asked_of(&st(false, Some("Main"), None)), Asked::Asking);
        assert_eq!(asked_of(&st(true, None, None)), Asked::Admitted);
        // Asking still wins over a certificate the status may show a moment early.
        assert_eq!(asked_of(&st(true, Some("Main"), None)), Asked::Asking);
        assert_eq!(
            asked_of(&st(false, None, Some("refused by the site"))),
            Asked::Refused("refused by the site".into())
        );
        assert_eq!(asked_of(&st(false, None, None)), Asked::Lost);
        // A refusal is said at once, in plain words, with where to get a new token.
        let p = refused_problem("refused by the site");
        assert!(
            p.contains("didn't let this PC join") && p.contains("refused by the site"),
            "{p}"
        );
        assert!(
            p.contains("stopped asking") && p.contains("Off-site join"),
            "{p}"
        );
        let p = unanswered_problem();
        assert!(
            p.contains("60 minutes") && p.contains("new off-site join token"),
            "{p}"
        );
        assert!(lost_problem().contains("stopped asking"));
        assert!(CODE_NOT_USED.contains("Ask to join"));
        assert_eq!(
            GIVE_UP,
            Duration::from_secs(3600),
            "an hour (the owner's choice)"
        );
    }

    #[test]
    fn the_mark_says_since_when_it_asks_and_never_holds_the_token() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(asking_since(d.path()), None);
        std::fs::write(d.path().join(OFF_SITE), asking_mark(1_790_000_000)).unwrap();
        assert_eq!(asking_since(d.path()), Some(1_790_000_000));
        assert_eq!(asking_mark(5), "asking 5");
        // Admitted: empty.
        std::fs::write(d.path().join(OFF_SITE), b"").unwrap();
        assert_eq!(asking_since(d.path()), None);
        std::fs::write(d.path().join(OFF_SITE), "asking soon").unwrap();
        assert_eq!(asking_since(d.path()), None);
    }

    #[test]
    fn waiting_to_pair_needs_the_nodes_state_and_the_mark() {
        let d = tempfile::tempdir().unwrap();
        assert!(!waiting_to_pair(d.path()));
        std::fs::write(d.path().join(OFF_SITE), b"").unwrap();
        assert!(!waiting_to_pair(d.path()), "no Node state");
        std::fs::write(d.path().join("node.toml"), "auto_site = false\n").unwrap();
        assert!(waiting_to_pair(d.path()));
        std::fs::remove_file(d.path().join(OFF_SITE)).unwrap();
        assert!(!waiting_to_pair(d.path()), "paired: the mark gone");
    }
}
