//! The box's diagnostics (`GET /api/v1/diagnostics`, plan §8): the "Display box" section
//! (site membership and LAN certificate, the site's server's last contact and whether its
//! token was taken, each screen: connected, mode, receiving, fps, late pictures, sync group
//! and delay, fallback, the logo) and IDN's network checks run in this process.
//!
//! The section is made from what the API already reports ([`crate::App`]'s `GET state`), so a
//! screen's sync or fallback appears here as soon as the box reports it, "not reported"
//! before. IDN's checks take a few seconds (they listen on the network): they run on a thread
//! of their own ([`IdnChecks`]), and a report answers with the last run's result and
//! `idnPending` while a newer one is on its way.

use crate::api::Tokens;
use protocol::IdnDoctorReport;
use protocol::diag::{BOX_SECTION, DiagCheck, DiagMark, DiagReport, DiagSection};
use protocol::idn_doctor::NodeUse;
use protocol::mosaic::{MosaicFallback, MosaicScreenStatus};
use protocol::mosaic_box::{BoxScreen, BoxState};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A LAN certificate with less than this left is worth checking (the Node renews it).
pub const CERT_LOW: Duration = Duration::from_secs(7 * 24 * 3600);
/// The site's server reads every box every few seconds: longer than this without a call is
/// worth checking.
pub const CONTACT_STALE: Duration = Duration::from_secs(120);
/// IDN's checks are run again when the last run is older than this.
pub const IDN_REUSE: Duration = Duration::from_secs(10);
/// How long IDN's checks may take before the run is given up.
pub const IDN_TIMEOUT: Duration = Duration::from_secs(45);
/// Fewer pictures a second than this on a screen that shows a feed is worth checking.
pub const LOW_FPS: f32 = 10.0;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Unix time in milliseconds.
pub fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The calls from the network: when a site token was last taken, and the last one refused
/// (why). Filled in by [`Recorded`].
#[derive(Debug, Default)]
pub struct Contact {
    inner: Mutex<ContactSeen>,
}

/// What [`Contact`] saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContactSeen {
    /// When a call's token was last taken.
    pub accepted: Option<SystemTime>,
    /// When a call's token was last refused, and why.
    pub refused: Option<(SystemTime, String)>,
}

impl Contact {
    /// Notes a token taken now.
    pub fn accepted(&self, at: SystemTime) {
        lock(&self.inner).accepted = Some(at);
    }
    /// Notes a token refused now.
    pub fn refused(&self, at: SystemTime, why: &str) {
        lock(&self.inner).refused = Some((at, why.to_string()));
    }
    /// What it saw.
    pub fn seen(&self) -> ContactSeen {
        lock(&self.inner).clone()
    }
}

/// A token check that notes each outcome in a [`Contact`].
pub struct Recorded {
    /// The check.
    pub inner: Arc<dyn Tokens>,
    /// Where outcomes go.
    pub contact: Arc<Contact>,
}

impl Tokens for Recorded {
    fn check(&self, token: &str) -> Result<(), String> {
        let r = self.inner.check(token);
        match &r {
            Ok(()) => self.contact.accepted(SystemTime::now()),
            Err(why) => self.contact.refused(SystemTime::now(), why),
        }
        r
    }
}

/// What runs IDN's checks (blocking; the real one: [`run_idn_checks`]).
pub type IdnRun = Arc<dyn Fn() -> IdnDoctorReport + Send + Sync>;

#[derive(Default)]
struct IdnState {
    last: Option<(Instant, IdnDoctorReport)>,
    running: bool,
}

/// IDN's network checks on the box, run on a thread of their own, one run at a time.
pub struct IdnChecks {
    run: IdnRun,
    state: Arc<Mutex<IdnState>>,
}

impl IdnChecks {
    /// Checks run by `run`.
    pub fn new(run: IdnRun) -> Self {
        IdnChecks {
            run,
            state: Arc::new(Mutex::new(IdnState::default())),
        }
    }

    /// The last run's report (none yet: `None`), and whether a newer one is on its way: a
    /// run starts when the last is older than [`IDN_REUSE`] and none runs.
    pub fn current(&self) -> (Option<IdnDoctorReport>, bool) {
        let mut st = lock(&self.state);
        let fresh = st
            .last
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < IDN_REUSE);
        if !fresh && !st.running {
            st.running = true;
            let run = self.run.clone();
            let state = self.state.clone();
            let started = std::thread::Builder::new()
                .name("idn-checks".into())
                .spawn(move || {
                    let r = run();
                    let mut st = lock(&state);
                    st.last = Some((Instant::now(), r));
                    st.running = false;
                });
            if let Err(e) = started {
                st.running = false;
                st.last = Some((
                    Instant::now(),
                    IdnDoctorReport::not_run(
                        "The network check couldn't start.",
                        format!("IDN's checks couldn't start: {e}"),
                    ),
                ));
            }
        }
        (st.last.as_ref().map(|(_, r)| r.clone()), st.running)
    }
}

/// IDN's checks as the box runs them: every group but the media tests (they need a source
/// named), short waits; the Node's own checks count when the box has a Node (hosted, or one it
/// is a client of), else they read "not used by this machine yet". `hosting_failed`: why the
/// Node the box should host doesn't run (a problem in the report). The doctor probes the Node
/// itself (`Node::probe`), leaving the box's connection alone.
pub fn run_idn_checks(node: NodeUse, hosting_failed: Option<String>) -> IdnDoctorReport {
    use idn_open_protocol::doctor::{self, Group, Options};
    let opts = Options {
        groups: Some(vec![
            Group::Network,
            Group::Node,
            Group::Clock,
            Group::Firewall,
            Group::SharedNetwork,
            Group::Discovery,
        ]),
        use_node: node == NodeUse::Installed,
        app_name: protocol::mosaic_box::PRODUCT.into(),
        discovery_time: Duration::from_secs(3),
        service_types_time: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(2),
        ..Options::default()
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("idn-doctor".into())
        .spawn(move || {
            let _ = tx.send(doctor::run(&opts));
        });
    let report = match spawned.map(|_| rx.recv_timeout(IDN_TIMEOUT)) {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => {
            return IdnDoctorReport::not_run(
                "The network check didn't finish.",
                format!(
                    "IDN's checks didn't finish within {} s",
                    IDN_TIMEOUT.as_secs()
                ),
            );
        }
        Err(e) => {
            return IdnDoctorReport::not_run(
                "The network check couldn't start.",
                format!("IDN's checks couldn't start: {e}"),
            );
        }
    };
    let mut r = protocol::idn_doctor::from_report(&report, node);
    if let Some(why) = hosting_failed {
        protocol::idn_doctor::hosting_failed(&mut r, &why);
    }
    r
}

/// Everything the box's section is made from (see [`box_section`]).
#[derive(Clone, Debug, Default)]
pub struct BoxFacts {
    /// The box's fingerprint in its site (none: not enrolled).
    pub fingerprint: Option<String>,
    /// The site LAN certificate's end, Unix seconds (none: the site hasn't issued one, so
    /// the HTTPS port shows a self-signed one).
    pub lan_cert_until: Option<i64>,
    /// Why the box can't be managed (no Node, another program's Node, not in a site).
    pub identity_warning: Option<String>,
    /// A box-wide problem (no GPU renderer).
    pub problem: Option<String>,
    /// The display source's problem.
    pub displays_problem: Option<String>,
    /// How screens are driven (`kms`, `window`, `fake`, `none`).
    pub displays: String,
    /// The calls from the network.
    pub contact: ContactSeen,
    /// The screens (`GET state`).
    pub state: BoxState,
    /// The site's logo is in the box's media folder (`None`: this version doesn't say).
    pub logo: Option<bool>,
    /// The HDMI-CEC devices found (`None`: not looked for).
    pub cec: Option<Vec<String>>,
    /// Now.
    pub now: Option<SystemTime>,
}

fn ago(now: SystemTime, then: SystemTime) -> String {
    let s = now.duration_since(then).unwrap_or_default().as_secs();
    match s {
        0..=1 => "just now".into(),
        2..=119 => format!("{s} s ago"),
        120..=7199 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

fn short_fp(fp: &str) -> &str {
    fp.get(..12).unwrap_or(fp)
}

/// A remembered site's name for people (its id while it has no name).
fn site_name(s: &protocol::IdnSite) -> String {
    if s.name.trim().is_empty() {
        s.id.clone().unwrap_or_else(|| s.server.clone())
    } else {
        s.name.clone()
    }
}

/// `box.sites`: the sites the box's IDN Node remembers (none: no check).
fn sites_check(sites: &[protocol::IdnSite]) -> Option<DiagCheck> {
    if sites.is_empty() {
        return None;
    }
    let list: Vec<String> = sites
        .iter()
        .map(|s| {
            let mut how = Vec::new();
            if s.active {
                how.push("active");
            }
            if !s.joined {
                how.push("waiting to join");
            }
            if s.revoked {
                how.push("revoked");
            } else if !s.found && !s.active {
                how.push("not found on the network");
            }
            if s.admin {
                how.push("administrator");
            }
            if how.is_empty() {
                site_name(s)
            } else {
                format!("{} ({})", site_name(s), how.join(", "))
            }
        })
        .collect();
    let text = format!("Sites remembered: {}.", list.join("; "));
    // A revoked active site (the usual case: the Node learns of a revocation from its active
    // site) can't be forgotten while active (`forget` refuses it): it's left first.
    let revoked_active: Vec<String> = sites
        .iter()
        .filter(|s| s.revoked && s.active)
        .map(site_name)
        .collect();
    let revoked: Vec<String> = sites
        .iter()
        .filter(|s| s.revoked && !s.active)
        .map(site_name)
        .collect();
    Some(if !revoked_active.is_empty() {
        DiagCheck::new("box.sites", DiagMark::Warn, text).hint(format!(
            "{} removed this box. Leave it on the box (with the box's service stopped: \
             `vesper-mosaic-display leave`), then join a site with a new code \
             (`vesper-mosaic-display join CODE --site HOST`).",
            revoked_active.join(", ")
        ))
    } else if !revoked.is_empty() {
        DiagCheck::new("box.sites", DiagMark::Warn, text).hint(format!(
            "{} refused this box: it can't be switched back to. Forget it on the box (with the \
             box's service stopped: `vesper-mosaic-display forget NAME`), or join it again with \
             a new code.",
            revoked.join(", ")
        ))
    } else if !sites.iter().any(|s| s.active) {
        DiagCheck::new("box.sites", DiagMark::Warn, text).hint(
            "No site is active: join one with `vesper-mosaic-display join CODE --site HOST` \
             (a site the box remembers is switched back to without a code).",
        )
    } else {
        DiagCheck::new("box.sites", DiagMark::Ok, text)
    })
}

/// `box.site-notice`: the box's IDN Node's latest site switch, revocation or "too many".
fn site_notice_check(n: &protocol::IdnSiteNotice, now: SystemTime) -> DiagCheck {
    use protocol::IdnSiteNoticeKind as K;
    let when = ago(now, UNIX_EPOCH + Duration::from_secs(n.at));
    let site = n.site.clone().unwrap_or_else(|| "another site".into());
    match n.kind {
        K::Switched if n.auto => DiagCheck::new(
            "box.site-notice",
            DiagMark::Warn,
            format!(
                "The IDN Node switched to {site} by itself {when}{}.",
                n.from
                    .as_ref()
                    .map(|f| format!(" ({f} was out of reach)"))
                    .unwrap_or_default()
            ),
        )
        .hint("A box moved between sites follows the one it finds. If it should stay in this site, check that the site's server is on and reachable."),
        K::Switched => DiagCheck::new(
            "box.site-notice",
            DiagMark::Ok,
            format!("Switched to {site} {when}."),
        ),
        K::Revoked => DiagCheck::new(
            "box.site-notice",
            DiagMark::Warn,
            format!("{site} revoked this box {when}."),
        )
        .hint("An admin of that site removed the box. Join it again with a new code if that was a mistake."),
        K::TooMany => DiagCheck::new(
            "box.site-notice",
            DiagMark::Warn,
            format!(
                "The IDN Node remembers too many sites (at most {}) {when}.",
                n.max.map(|m| m.to_string()).unwrap_or_else(|| "its limit".into())
            ),
        )
        .hint("Forget a site the box no longer serves (with the box's service stopped: `vesper-mosaic-display forget NAME`), then join again."),
        K::Unknown => DiagCheck::new(
            "box.site-notice",
            DiagMark::Ok,
            format!("{} {when}.", if n.text.is_empty() { "A site notice this version doesn't know" } else { n.text.trim_end_matches('.') }),
        ),
    }
}

/// The "Display box" section.
pub fn box_section(f: &BoxFacts) -> DiagSection {
    let now = f.now.unwrap_or_else(SystemTime::now);
    let mut checks = Vec::new();

    // Membership and the LAN certificate.
    let enrolled = f.fingerprint.is_some();
    checks.push(match &f.fingerprint {
        Some(fp) => DiagCheck::new(
            "box.enrolled",
            DiagMark::Ok,
            format!("In the site (fingerprint {}…).", short_fp(fp)),
        ),
        None => DiagCheck::new("box.enrolled", DiagMark::Fail, "Not in a site yet: the site's server can't manage this box.")
            .hint("On the box, run `vesper-mosaic-display join CODE` with a join code from Site ▸ Join (or use the Vesper Launcher's Join)."),
    });
    if let Some(w) = &f.identity_warning
        && enrolled
    {
        checks.push(
            DiagCheck::new("box.node", DiagMark::Fail, format!("IDN Node: {w}."))
                .hint("Restart Vesper Mosaic Display (the Launcher's Restart, or `systemctl restart vesper-mosaic-display`) and look at its log."),
        );
    }
    let now_s = unix_ms(now) as i64 / 1000;
    checks.push(match (enrolled, f.lan_cert_until) {
        (false, _) => DiagCheck::new(
            "box.lan-cert",
            DiagMark::Skipped,
            "Site LAN certificate: none until the box is in a site.",
        ),
        (true, None) => DiagCheck::new("box.lan-cert", DiagMark::Warn, "No site LAN certificate yet: the box's HTTPS port shows a self-signed one, which the site's server doesn't talk to.")
            .hint("Wait a minute after joining; if it stays, check the box's clock and that its IDN Node reaches the site's server."),
        (true, Some(until)) if until <= now_s => DiagCheck::new("box.lan-cert", DiagMark::Fail, "The site LAN certificate has run out: the site's server won't talk to the box.")
            .hint("Check the box's clock (Network (IDN) ▸ Clock below); restart Vesper Mosaic Display so its IDN Node asks for a new one."),
        (true, Some(until)) if until - now_s < CERT_LOW.as_secs() as i64 => DiagCheck::new(
            "box.lan-cert",
            DiagMark::Warn,
            format!("The site LAN certificate runs out in {} h.", (until - now_s) / 3600),
        )
        .hint("It renews by itself while the box reaches the site's server; check the box's clock."),
        (true, Some(until)) => DiagCheck::new(
            "box.lan-cert",
            DiagMark::Ok,
            format!("Site LAN certificate valid for {} more days.", (until - now_s) / 86_400),
        ),
    });

    // The sites the box's IDN Node remembers, and what it last did with them.
    if let Some(c) = sites_check(&f.state.sites) {
        checks.push(c);
    }
    if let Some(n) = &f.state.site_notice {
        checks.push(site_notice_check(n, now));
    }

    // The site's server.
    let c = &f.contact;
    let refused_last = match (&c.refused, c.accepted) {
        (Some((r, _)), Some(a)) => *r > a,
        (Some(_), None) => true,
        _ => false,
    };
    checks.push(if refused_last {
        let (at, why) = c.refused.clone().unwrap_or((now, String::new()));
        DiagCheck::new(
            "box.contact",
            DiagMark::Fail,
            format!("The last call from the network ({}) was refused: {why}.", ago(now, at)),
        )
        .hint("The site's server and the box must be in the same site: if the box was joined to another site, join it again with a code from this site.")
    } else {
        match c.accepted {
            Some(at) if now.duration_since(at).unwrap_or_default() <= CONTACT_STALE => {
                DiagCheck::new(
                    "box.contact",
                    DiagMark::Ok,
                    format!("The site's server last called {}; its token was accepted.", ago(now, at)),
                )
            }
            Some(at) => DiagCheck::new(
                "box.contact",
                DiagMark::Warn,
                format!("The site's server last called {}.", ago(now, at)),
            )
            .hint("Check the site's server runs and reaches the box (its address in Site ▸ Displays, a firewall on port 5557)."),
            None => DiagCheck::new(
                "box.contact",
                DiagMark::Warn,
                "The site's server hasn't called this box since it started.",
            )
            .hint("Check the box appears in Site ▸ Displays and the network between them (port 5557)."),
        }
    });

    // The box as a whole.
    if let Some(p) = &f.problem {
        checks.push(
            DiagCheck::new("box.gpu", DiagMark::Fail, format!("{p}."))
                .hint("Check the graphics driver (Mesa on Linux) and that the service's user is in the `render` and `video` groups."),
        );
    }
    if let Some(p) = &f.displays_problem {
        checks.push(DiagCheck::new(
            "box.displays",
            DiagMark::Fail,
            format!("Displays: {p}."),
        ));
    } else if f.displays == "window" && cfg!(target_os = "linux") {
        checks.push(
            DiagCheck::new("box.displays", DiagMark::Warn, "A desktop runs on the display card: screens are shown as windows.")
                .hint("For a dedicated box, stop the desktop (boot to the console) so the box drives its screens directly (KMS)."),
        );
    } else if !f.displays.is_empty() {
        checks.push(DiagCheck::new(
            "box.displays",
            DiagMark::Ok,
            format!("Screens driven by {}.", displays_word(&f.displays)),
        ));
    }

    // HDMI-CEC.
    if let Some(devices) = &f.cec {
        checks.push(cec_check(devices, &f.state));
    }

    // Each screen.
    for s in &f.state.screens {
        checks.extend(screen_checks(s));
    }
    if f.state.screens.is_empty() {
        checks.push(
            DiagCheck::new("screens", DiagMark::Warn, "No screen found on the box.")
                .hint("Plug a display in (HDMI or DisplayPort) and check its cable."),
        );
    }

    // The logo.
    let uses_logo = f
        .state
        .screens
        .iter()
        .any(|s| s.settings.mosaic.fallback == MosaicFallback::Logo);
    checks.push(match f.logo {
        Some(true) => DiagCheck::new("box.logo", DiagMark::Ok, "The site's logo is on the box."),
        Some(false) if uses_logo => DiagCheck::new(
            "box.logo",
            DiagMark::Warn,
            "The site's logo isn't on the box: screens whose feed goes show black.",
        )
        .hint("Set a logo in Site ▸ Displays ▸ Site logo; the site's server sends it to the box."),
        Some(false) => DiagCheck::new(
            "box.logo",
            DiagMark::Ok,
            "No logo on the box (no screen falls back to it).",
        ),
        None => DiagCheck::new(
            "box.logo",
            DiagMark::Skipped,
            "The site's logo: not reported by this version.",
        ),
    });

    if let Some(c) = slideshow_check(f, now) {
        checks.push(c);
    }

    DiagSection {
        id: BOX_SECTION.into(),
        title: "Display box".into(),
        mark: DiagMark::Skipped,
        checks,
    }
}

/// "CEC present": the devices, and the screens that use them.
fn cec_check(devices: &[String], state: &BoxState) -> DiagCheck {
    if devices.is_empty() {
        let wanted = state
            .screens
            .iter()
            .any(|s| s.power.as_ref().is_some_and(|p| p.cec));
        return DiagCheck::new(
            "box.cec",
            if wanted { DiagMark::Warn } else { DiagMark::Ok },
            "No HDMI-CEC device: displays are switched off and on with DPMS only.",
        )
        .hint("Most PC graphics have no CEC on their HDMI: a USB-CEC adapter between the box and the TV adds it (docs/MOSAIC-DISPLAY-PLAN.md, \"HDMI-CEC on a PC without it\").");
    }
    let used: Vec<String> = state
        .screens
        .iter()
        .filter_map(|s| {
            let p = s.power.as_ref()?;
            let d = p.cec_device.as_ref()?;
            Some(format!(
                "screen {} on {d}{}",
                s.number,
                if p.cec { "" } else { " (not used)" }
            ))
        })
        .collect();
    let text = if used.is_empty() {
        format!(
            "HDMI-CEC present: {} (no screen it reaches).",
            devices.join(", ")
        )
    } else {
        format!("HDMI-CEC present: {}.", used.join("; "))
    };
    DiagCheck::new("box.cec", DiagMark::Ok, text)
}

/// The screens' fallback slideshows on the box (none: no check).
fn slideshow_check(f: &BoxFacts, now: SystemTime) -> Option<DiagCheck> {
    if f.state.slideshows.is_empty() {
        return None;
    }
    let parts: Vec<String> = f
        .state
        .slideshows
        .iter()
        .map(|s| {
            let put = UNIX_EPOCH + std::time::Duration::from_secs(s.pushed_at);
            format!(
                "screen {} ({} still{}, {:.1} MB, put {}{})",
                s.screen,
                s.images,
                if s.images == 1 { "" } else { "s" },
                s.bytes as f64 / 1_048_576.0,
                ago(now, put),
                if s.playing { ", playing now" } else { "" }
            )
        })
        .collect();
    Some(DiagCheck::new(
        "box.slideshow",
        DiagMark::Ok,
        format!("Fallback slideshows on the box: {}.", parts.join("; ")),
    ))
}

fn displays_word(d: &str) -> &str {
    match d {
        "kms" => "KMS (no desktop)",
        "window" => "windows on a desktop",
        "fake" => "test screens",
        other => other,
    }
}

fn mode_text(s: &BoxScreen) -> String {
    match s.current_mode {
        Some(m) => format!(
            "{}×{} at {} Hz",
            m.width,
            m.height,
            (m.refresh_mhz as f32 / 1000.0).round()
        ),
        None => "not showing".into(),
    }
}

/// A screen's checks: its state, and its sync where it is a wall's tile.
pub fn screen_checks(s: &BoxScreen) -> Vec<DiagCheck> {
    let id = format!("screen.{}", s.number);
    let who = format!("Screen {} ({})", s.number, s.name);
    let feed = s.feed.as_deref().unwrap_or("");
    let mut out = Vec::new();
    if !s.connected {
        out.push(if feed.is_empty() {
            DiagCheck::new(&id, DiagMark::Skipped, format!("{who}: no display plugged in."))
        } else {
            DiagCheck::new(&id, DiagMark::Warn, format!("{who}: no display plugged in; it should show {feed}."))
                .hint("Plug the display in and check its cable and input; the screen starts again by itself.")
        });
        return out;
    }
    let mode = mode_text(s);
    let stats = s.stats.as_ref();
    let fps = stats.map_or(0.0, |st| st.fps);
    let figures = stats.map_or(String::new(), |st| {
        let mut t = format!(", {:.0} fps", st.fps);
        if st.dropped > 0 {
            t.push_str(&format!(", {} dropped", st.dropped));
        }
        if st.decode_errors > 0 {
            t.push_str(&format!(", {} decode errors", st.decode_errors));
        }
        t
    });
    let check = match s.status {
        _ if s.problem.is_some() => DiagCheck::new(
            &id,
            DiagMark::Fail,
            format!("{who}: {}.", s.problem.as_deref().unwrap_or_default()),
        )
        .hint("Pick another display mode in its panel, or restart Vesper Mosaic Display; its log has the details."),
        MosaicScreenStatus::Error => DiagCheck::new(&id, DiagMark::Fail, format!("{who}: an error, no picture."))
            .hint("Restart Vesper Mosaic Display; its log has the details."),
        MosaicScreenStatus::Showing if fps < LOW_FPS && stats.is_some() => DiagCheck::new(
            &id,
            DiagMark::Warn,
            format!("{who}: receiving {feed}, {mode}{figures}: few pictures a second."),
        )
        .hint("Check the network between the source and the box (wired, not Wi-Fi) and the source's own rate."),
        MosaicScreenStatus::Showing if stats.is_some_and(|st| st.decode_errors > 0) => DiagCheck::new(
            &id,
            DiagMark::Warn,
            format!("{who}: receiving {feed}, {mode}{figures}."),
        )
        .hint("Pictures that can't be decoded come from a lossy network or an overloaded source."),
        MosaicScreenStatus::Showing => DiagCheck::new(
            &id,
            DiagMark::Ok,
            format!("{who}: receiving {feed}, {mode}{figures}."),
        ),
        MosaicScreenStatus::Connecting => DiagCheck::new(&id, DiagMark::Warn, format!("{who}: connecting to {feed}, {mode}."))
            .hint("Check the source is on and seen on the network (Network (IDN) ▸ Sources below)."),
        MosaicScreenStatus::Lost => DiagCheck::new(&id, DiagMark::Warn, format!("{who}: {feed} went; the last picture holds, {mode}."))
            .hint("Check the source still runs and the network between it and the box."),
        MosaicScreenStatus::Fallback => DiagCheck::new(
            &id,
            DiagMark::Warn,
            format!(
                "{who}: fallback active ({}): {feed} is gone, {mode}.",
                fallback_word(s.settings.mosaic.fallback)
            ),
        )
        .hint("Check the source still runs and is seen on the network (Network (IDN) ▸ Sources below)."),
        MosaicScreenStatus::Idle | MosaicScreenStatus::Offline if feed.is_empty() => {
            DiagCheck::new(&id, DiagMark::Ok, format!("{who}: no feed given, {mode}."))
        }
        MosaicScreenStatus::Idle | MosaicScreenStatus::Offline => {
            DiagCheck::new(&id, DiagMark::Warn, format!("{who}: should show {feed} but doesn't, {mode}."))
                .hint("Restart Vesper Mosaic Display; its log has the details.")
        }
        MosaicScreenStatus::Unknown => DiagCheck::new(&id, DiagMark::Warn, format!("{who}: unknown state, {mode}.")),
    };
    out.push(check);
    if s.settings.mosaic.tile.is_some() {
        out.push(match &s.sync {
            Some(sy) if sy.late_recently > 0 => DiagCheck::new(
                format!("{id}.sync"),
                DiagMark::Warn,
                format!(
                    "{who}: sync group {}, delay {:.0} ms; {} pictures came too late lately ({} in all).",
                    sy.group, sy.delay_ms, sy.late_recently, sy.late
                ),
            )
            .hint("Late pictures put the wall's tiles out of step: check the network (wired, one switch) and the site clock (Network (IDN) ▸ Clock)."),
            Some(sy) => DiagCheck::new(
                format!("{id}.sync"),
                DiagMark::Ok,
                format!(
                    "{who}: sync group {}, delay {:.0} ms, {} late pictures in all.",
                    sy.group, sy.delay_ms, sy.late
                ),
            ),
            None => DiagCheck::new(
                format!("{id}.sync"),
                DiagMark::Skipped,
                format!("{who}: a wall's tile; its sync is not reported by this version."),
            ),
        });
    }
    out
}

fn fallback_word(f: MosaicFallback) -> &'static str {
    match f {
        MosaicFallback::Logo => "the site's logo",
        MosaicFallback::Last => "the last picture",
        MosaicFallback::Black => "black",
    }
}

/// The box's diagnostics: the contact log and IDN's checks.
pub struct Diag {
    /// The calls from the network.
    pub contact: Arc<Contact>,
    /// IDN's checks.
    pub idn: IdnChecks,
}

impl Diag {
    /// With IDN's checks run by `run`.
    pub fn new(run: IdnRun) -> Self {
        Diag {
            contact: Arc::new(Contact::default()),
            idn: IdnChecks::new(run),
        }
    }

    /// The report: the box's section from `facts` (its `contact` filled in here) and the last
    /// IDN report.
    pub fn report(&self, mut facts: BoxFacts) -> DiagReport {
        facts.contact = self.contact.seen();
        let now = facts.now.unwrap_or_else(SystemTime::now);
        let mut r = DiagReport::new(
            protocol::mosaic_box::PRODUCT,
            crate::VERSION,
            unix_ms(now),
            vec![box_section(&facts)],
        );
        let (idn, pending) = self.idn.current();
        r.idn = idn;
        r.idn_pending = pending;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::DisplayMode;
    use protocol::mosaic::{MosaicSync, MosaicTile};
    use protocol::mosaic_box::{BoxScreenSettings, BoxScreenStats};

    const HD: DisplayMode = DisplayMode {
        width: 1920,
        height: 1080,
        refresh_mhz: 59940,
    };

    fn screen(status: MosaicScreenStatus) -> BoxScreen {
        BoxScreen {
            connector: "HDMI-A-1".into(),
            number: 1,
            name: "Example Monitor".into(),
            connected: true,
            modes: vec![HD],
            current_mode: Some(HD),
            feed: Some("STUDIO (Program)".into()),
            settings: BoxScreenSettings::default(),
            status,
            problem: None,
            test_pattern: false,
            stats: Some(BoxScreenStats {
                fps: 59.9,
                dropped: 0,
                decode_errors: 0,
            }),
            sync: None,
            power: None,
        }
    }

    fn marks(s: &BoxScreen) -> Vec<(String, DiagMark)> {
        screen_checks(s)
            .into_iter()
            .map(|c| (c.id, c.mark))
            .collect()
    }

    #[test]
    fn a_screens_state_becomes_its_check() {
        let ok = screen_checks(&screen(MosaicScreenStatus::Showing));
        assert_eq!(ok[0].mark, DiagMark::Ok);
        assert_eq!(
            ok[0].text,
            "Screen 1 (Example Monitor): receiving STUDIO (Program), 1920×1080 at 60 Hz, 60 fps."
        );
        let mut slow = screen(MosaicScreenStatus::Showing);
        slow.stats.as_mut().unwrap().fps = 4.0;
        assert_eq!(marks(&slow)[0].1, DiagMark::Warn);
        let fb = screen_checks(&screen(MosaicScreenStatus::Fallback));
        assert_eq!(fb[0].mark, DiagMark::Warn);
        assert!(
            fb[0].text.contains("fallback active (the site's logo)"),
            "{}",
            fb[0].text
        );
        assert!(fb[0].hint.is_some());
        let mut broken = screen(MosaicScreenStatus::Error);
        broken.problem = Some("the mode couldn't be set".into());
        let b = screen_checks(&broken);
        assert_eq!(b[0].mark, DiagMark::Fail);
        assert!(b[0].text.ends_with("the mode couldn't be set."));
        let mut gone = screen(MosaicScreenStatus::Idle);
        gone.connected = false;
        assert_eq!(marks(&gone)[0].1, DiagMark::Warn, "unplugged with a feed");
        gone.feed = None;
        assert_eq!(marks(&gone)[0].1, DiagMark::Skipped, "unplugged, unused");
    }

    #[test]
    fn a_walls_tile_reports_its_sync_when_the_box_does() {
        let mut s = screen(MosaicScreenStatus::Showing);
        s.settings.mosaic.tile = Some(MosaicTile {
            rows: 1,
            columns: 2,
            row: 0,
            column: 1,
            bezel_mm: [0.0, 0.0],
            screen_mm: None,
            group: Some("wall:Front".into()),
        });
        assert_eq!(marks(&s)[1], ("screen.1.sync".into(), DiagMark::Skipped));
        s.sync = Some(MosaicSync {
            group: "wall:Front".into(),
            mode: "auto".into(),
            delay_ms: 48.0,
            late: 3,
            late_recently: 0,
        });
        let c = screen_checks(&s);
        assert_eq!(c[1].mark, DiagMark::Ok);
        assert!(
            c[1].text.contains("sync group wall:Front, delay 48 ms"),
            "{}",
            c[1].text
        );
        s.sync.as_mut().unwrap().late_recently = 2;
        assert_eq!(marks(&s)[1].1, DiagMark::Warn);
    }

    #[test]
    fn the_lan_certificate_and_the_logo() {
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let at = |secs: i64| BoxFacts {
            fingerprint: Some("fp".into()),
            lan_cert_until: Some(1_800_000_000 + secs),
            now: Some(now),
            ..Default::default()
        };
        let mark = |f: &BoxFacts, id: &str| {
            box_section(f)
                .checks
                .into_iter()
                .find(|c| c.id == id)
                .map(|c| c.mark)
        };
        assert_eq!(mark(&at(30 * 86_400), "box.lan-cert"), Some(DiagMark::Ok));
        assert_eq!(mark(&at(3600), "box.lan-cert"), Some(DiagMark::Warn));
        assert_eq!(mark(&at(-1), "box.lan-cert"), Some(DiagMark::Fail));
        let mut none = at(0);
        none.lan_cert_until = None;
        assert_eq!(mark(&none, "box.lan-cert"), Some(DiagMark::Warn));

        let mut f = at(30 * 86_400);
        f.state.screens = vec![screen(MosaicScreenStatus::Showing)];
        f.logo = Some(false);
        assert_eq!(
            mark(&f, "box.logo"),
            Some(DiagMark::Warn),
            "falls back to a missing logo"
        );
        f.logo = Some(true);
        assert_eq!(mark(&f, "box.logo"), Some(DiagMark::Ok));
        // An old contact is worth checking; a recent one is fine.
        f.contact.accepted = Some(now - Duration::from_secs(600));
        assert_eq!(mark(&f, "box.contact"), Some(DiagMark::Warn));
        f.contact.accepted = Some(now - Duration::from_secs(5));
        assert_eq!(mark(&f, "box.contact"), Some(DiagMark::Ok));
    }

    #[test]
    fn slideshows_on_the_box_are_listed() {
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut f = BoxFacts {
            now: Some(now),
            ..Default::default()
        };
        let find = |f: &BoxFacts| {
            box_section(f)
                .checks
                .into_iter()
                .find(|c| c.id == "box.slideshow")
        };
        assert!(find(&f).is_none(), "none on the box: no check");
        f.state.slideshows = vec![protocol::mosaic_box::BoxSlideshowInfo {
            screen: 2,
            hash: "h".into(),
            images: 3,
            bytes: 3 * 1_048_576,
            pushed_at: 1_800_000_000 - 600,
            playing: true,
            no_mark: false,
        }];
        let c = find(&f).unwrap();
        assert_eq!(c.mark, DiagMark::Ok);
        assert_eq!(
            c.text,
            "Fallback slideshows on the box: screen 2 (3 stills, 3.0 MB, put 10 min ago, playing now)."
        );
    }

    #[test]
    fn remembered_sites_and_the_latest_switch_are_shown() {
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut f = BoxFacts {
            now: Some(now),
            ..Default::default()
        };
        let find = |f: &BoxFacts, id: &str| box_section(f).checks.into_iter().find(|c| c.id == id);
        assert!(find(&f, "box.sites").is_none(), "none remembered: no check");
        let site = |name: &str, active, found, revoked| protocol::IdnSite {
            name: name.into(),
            active,
            found,
            revoked,
            joined: true,
            ..Default::default()
        };
        f.state.sites = vec![
            site("Main Campus", true, true, false),
            site("Chapel", false, false, false),
        ];
        let c = find(&f, "box.sites").unwrap();
        assert_eq!(c.mark, DiagMark::Ok);
        assert_eq!(
            c.text,
            "Sites remembered: Main Campus (active); Chapel (not found on the network)."
        );
        f.state.sites.push(site("Old Hall", false, true, true));
        let c = find(&f, "box.sites").unwrap();
        assert_eq!(c.mark, DiagMark::Warn);
        let hint = c.hint.unwrap();
        assert!(hint.starts_with("Old Hall refused"), "{hint}");
        assert!(
            hint.contains("vesper-mosaic-display forget NAME") && !hint.contains("idn-node"),
            "{hint}"
        );

        // The active site revoked the box (the usual case): `forget` refuses an active site,
        // so the hint says to leave it.
        let mut g = f.clone();
        g.state.sites = vec![site("Main Campus", true, true, true)];
        let c = find(&g, "box.sites").unwrap();
        assert_eq!(c.mark, DiagMark::Warn);
        let hint = c.hint.unwrap();
        assert!(hint.starts_with("Main Campus removed this box"), "{hint}");
        assert!(
            hint.contains("vesper-mosaic-display leave") && !hint.contains("forget"),
            "{hint}"
        );

        f.state.site_notice = Some(protocol::IdnSiteNotice {
            kind: protocol::IdnSiteNoticeKind::Switched,
            site: Some("Main Campus".into()),
            from: Some("Chapel".into()),
            auto: true,
            at: 1_800_000_000 - 300,
            ..Default::default()
        });
        let c = find(&f, "box.site-notice").unwrap();
        assert_eq!(c.mark, DiagMark::Warn);
        assert_eq!(
            c.text,
            "The IDN Node switched to Main Campus by itself 5 min ago (Chapel was out of reach)."
        );
        f.state.site_notice = Some(protocol::IdnSiteNotice {
            kind: protocol::IdnSiteNoticeKind::Revoked,
            site: Some("Old Hall".into()),
            at: 1_800_000_000 - 30,
            ..Default::default()
        });
        assert_eq!(
            find(&f, "box.site-notice").unwrap().text,
            "Old Hall revoked this box 30 s ago."
        );
        f.state.site_notice = Some(protocol::IdnSiteNotice {
            kind: protocol::IdnSiteNoticeKind::TooMany,
            max: Some(8),
            at: 1_800_000_000 - 30,
            ..Default::default()
        });
        let c = find(&f, "box.site-notice").unwrap();
        assert_eq!(c.mark, DiagMark::Warn);
        let hint = c.hint.unwrap();
        assert!(
            hint.contains("vesper-mosaic-display forget NAME") && !hint.contains("idn-node"),
            "{hint}"
        );
    }
}
