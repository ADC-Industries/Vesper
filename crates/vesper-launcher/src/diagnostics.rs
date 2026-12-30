//! The diagnostics page (`GET /launcher/v1/diagnostics`): IDN's network checks (IDN Open
//! Protocol's doctor library, `::idn_doctor`) explained in plain language, with
//! the Launcher's and the products' status, and a text report for support ("Copy report") with
//! keys and tokens redacted.
//!
//! The checks run in this process, off the async threads, within [`DOCTOR_TIMEOUT`]. Their
//! report becomes a [`protocol::IdnDoctorReport`] ([`protocol::idn_doctor::from_report`]):
//! groups with a sentence saying what each checks, problems first, IDN's explanation and fix
//! for each check. Without an IDN Node (none hosted by the server or the box, none installed)
//! its checks read "not used by this machine yet"; one the server or the box should host but
//! doesn't (as they say on loopback) is a failed check. The GPU checks are the server's (`GET /api/v1/diagnostics/idn`): the Launcher doesn't
//! link FFmpeg.

use crate::launcher::Launcher;
use ::idn_doctor::{self as doctor, Group, Options};
use protocol::IdnDoctorReport;
use protocol::idn_doctor::NodeUse;
use serde::Serialize;
use std::time::Duration;

/// How long the checks may take in all.
pub const DOCTOR_TIMEOUT: Duration = Duration::from_secs(45);

/// The diagnostics page.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    /// When it ran (RFC 3339).
    pub ran_at: String,
    /// IDN's network checks.
    pub doctor: IdnDoctorReport,
    /// The Launcher and its products, in plain language: `(label, value, problem)`.
    pub launcher: Vec<(String, String, bool)>,
    /// The text report for support (keys and tokens redacted).
    pub report: String,
}

/// The checks the Launcher runs: every group but the media tests (they need a source named),
/// each wait short enough for a page someone is looking at.
pub fn options(node: NodeUse) -> Options {
    Options {
        groups: Some(vec![
            Group::Network,
            Group::Node,
            Group::Clock,
            Group::Firewall,
            Group::SharedNetwork,
            Group::Discovery,
        ]),
        // Without a Node, nothing waits for one: sources are found by mDNS.
        use_node: node == NodeUse::Installed,
        app_name: "vesper-launcher".into(),
        discovery_time: Duration::from_secs(3),
        service_types_time: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(2),
        ..Options::default()
    }
}

/// Hides keys, tokens and passphrases in text for a report: `Bearer …`, `token=…`,
/// `key: …`, `passphrase=…`, `password=…`, long runs of key-like characters, and the digits of
/// a join code after `join` (`join 482913`, `join 482 913`).
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.lines().enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let mut words: Vec<String> = Vec::new();
        let mut hide_next = false;
        let mut after_join = false;
        for w in line.split(' ') {
            let lower = w.to_ascii_lowercase();
            let digits = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if after_join && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                words.push("[redacted]".into());
                continue;
            }
            after_join = lower.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == "join";
            if hide_next && !w.is_empty() {
                words.push("[redacted]".into());
                hide_next = false;
                continue;
            }
            let secret_word = ["token", "key", "passphrase", "password", "secret", "bearer"]
                .iter()
                .any(|s| lower.trim_end_matches([':', '=']) == *s);
            if secret_word && (lower.ends_with(':') || lower == "bearer") {
                words.push(w.to_string());
                hide_next = true;
                continue;
            }
            if let Some((k, _)) = w.split_once('=')
                && ["token", "key", "passphrase", "password", "secret"]
                    .iter()
                    .any(|s| k.to_ascii_lowercase().ends_with(s))
            {
                words.push(format!("{k}=[redacted]"));
                continue;
            }
            let keyish = w.len() >= 32
                && w.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_' | '.')
                })
                && w.chars().any(|c| c.is_ascii_digit())
                && w.chars().any(|c| c.is_ascii_alphabetic())
                && !w.contains("://");
            if keyish {
                words.push("[redacted]".into());
            } else {
                words.push(w.to_string());
            }
        }
        out.push_str(&words.join(" "));
    }
    out
}

/// Whether this machine has an IDN Node: one the server or Vesper Mosaic Display hosts, or one
/// installed by hand (its endpoint exists, [`crate::config::SystemConfig::idn_node_endpoint`]).
fn node_use(l: &Launcher) -> NodeUse {
    let sys = &l.config().system;
    if endpoint_exists(&sys.idn_node_endpoint) {
        NodeUse::Installed
    } else {
        NodeUse::NotUsedYet
    }
}

/// Whether the Node's endpoint exists, without connecting to it: a socket file, or on Windows
/// a pipe in the pipe folder's listing (opening a pipe would take one of its instances).
fn endpoint_exists(ep: &str) -> bool {
    #[cfg(windows)]
    if let Some(name) = ep.strip_prefix(r"\\.\pipe\") {
        return std::fs::read_dir(r"\\.\pipe\").is_ok_and(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        });
    }
    !ep.is_empty() && std::path::Path::new(ep).exists()
}

/// Why the IDN Node a Vesper program on this machine should host isn't running, as the
/// program itself says on loopback (blocking): Vesper Mosaic Display's `GET state` warning
/// (`no IDN Node: …`), the Vesper server's `GET site` (`idnNode`: none, though hosting is
/// allowed). Without its Node there is no endpoint, which alone would read as "no IDN Node
/// used here" (R10 B6-1). Programs that don't answer say nothing here (their own rows do).
fn hosting_failures(l: &Launcher) -> Vec<String> {
    let mut why = Vec::new();
    if let Some(w) = crate::mosaic_display::warning_at(l.config().system.mosaic_display_addr)
        && let Some(r) = crate::mosaic_display::hosting_failed(&w)
    {
        why.push(format!("Vesper Mosaic Display has none ({r})"));
    }
    if let Some(url) = server_site_url(l)
        && let Ok(r) = crate::http::request("GET", &url, &[], None, Duration::from_secs(1))
        && r.status == 200
        && let Some(reason) = server_hosting_failed(&r.body)
    {
        why.push(format!("the Vesper server has none ({reason})"));
    }
    why
}

/// The Vesper server's `GET /api/v1/site` on this PC (from its health check's address), when
/// it is installed here.
pub(crate) fn server_site_url(l: &Launcher) -> Option<String> {
    l.products()
        .into_iter()
        .find(|p| p.product == protocol::PRODUCT_ID)
        .and_then(|p| {
            p.health_url
                .strip_suffix("/api/v1/server")
                .map(|base| format!("{base}/api/v1/site"))
        })
}

/// The sites the Vesper server's hosted IDN Node remembers and its latest site notice, as its
/// `GET site` answer says (`idnNode.sites`, `idnNode.siteNotice`).
pub(crate) fn server_sites(body: &[u8]) -> Option<crate::mosaic_display::IdnSites> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let n = v.get("idnNode")?;
    let sites = n
        .get("sites")
        .and_then(|s| serde_json::from_value(s.clone()).ok())
        .unwrap_or_default();
    let notice = n
        .get("siteNotice")
        .and_then(|s| serde_json::from_value(s.clone()).ok());
    Some((sites, notice))
}

/// The reason in the Vesper server's `GET site` answer when it should host the machine's IDN
/// Node but has none: `idnNode.mode` `unavailable`, hosting not turned off (`clientOnly`).
fn server_hosting_failed(body: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let n = v.get("idnNode")?;
    if n.get("mode")?.as_str()? != "unavailable"
        || n.get("clientOnly").and_then(|c| c.as_bool()) == Some(true)
    {
        return None;
    }
    let r = n.get("reason")?.as_str()?.trim();
    (!r.is_empty()).then(|| r.to_string())
}

/// Runs IDN's checks (the system's saved report instead when the configuration names one, see
/// [`crate::config::SystemConfig::idn_doctor_report`]). A Node a Vesper program here should
/// host but doesn't is a failed check ([`protocol::idn_doctor::hosting_failed`]), and the
/// Node's checks count then.
pub async fn doctor(l: &std::sync::Arc<Launcher>) -> IdnDoctorReport {
    let l2 = l.clone();
    let failures = tokio::task::spawn_blocking(move || hosting_failures(&l2))
        .await
        .unwrap_or_default();
    let node = if failures.is_empty() {
        node_use(l)
    } else {
        NodeUse::Installed
    };
    let saved = l.config().system.idn_doctor_report.clone();
    let run = tokio::time::timeout(
        DOCTOR_TIMEOUT,
        tokio::task::spawn_blocking(move || match saved {
            Some(f) => std::fs::read(&f)
                .map_err(|e| format!("can't read {}: {e}", f.display()))
                .and_then(|b| {
                    serde_json::from_slice::<doctor::Report>(&b)
                        .map_err(|e| format!("{} isn't a doctor report: {e}", f.display()))
                }),
            None => Ok(doctor::run(&options(node))),
        }),
    )
    .await;
    match run {
        Ok(Ok(Ok(r))) => {
            let mut r = protocol::idn_doctor::from_report(&r, node);
            if !failures.is_empty() {
                protocol::idn_doctor::hosting_failed(&mut r, &failures.join("; "));
            }
            r
        }
        Ok(Ok(Err(e))) => IdnDoctorReport::not_run("The network check can't run here.", e),
        Ok(Err(e)) => IdnDoctorReport::not_run(
            "The network check stopped with an error.",
            format!("IDN's checks stopped: {e}"),
        ),
        Err(_) => IdnDoctorReport::not_run(
            "The network check didn't finish.",
            format!(
                "IDN's checks didn't finish within {} s",
                DOCTOR_TIMEOUT.as_secs()
            ),
        ),
    }
}

fn state_words(s: protocol::ProductState) -> &'static str {
    use protocol::ProductState as S;
    match s {
        S::Running => "running",
        S::Stopped => "stopped",
        S::Starting => "starting",
        S::Updating => "updating",
        S::RollingBack => "rolling back",
        S::Failed => "not running (it failed to start or stopped by itself)",
        S::Installed => "installed (an app people open; the Launcher doesn't run it)",
        S::NeedsClose => "installed; its update waits until it is closed on this PC",
        S::Unknown => "unknown state",
    }
}

/// The PC's link to its site in a line, and whether it is a problem: what the apps reach the
/// server through ([`Launcher::link_view`]).
fn link_words(l: &protocol::LauncherLink) -> (String, bool) {
    let at = l
        .address
        .as_deref()
        .map(|a| format!(" to {a}"))
        .unwrap_or_default();
    let why = l
        .error
        .as_deref()
        .map(|e| format!(": {e}"))
        .unwrap_or_default();
    match (&l.proxy, l.connected) {
        (Some(p), true) => (format!("connected{at}, the apps use {p}"), false),
        (Some(_), false) => (format!("not connected{at}{why}"), true),
        (None, _) if l.pair_again => ("none: pair this PC again".into(), true),
        (None, _) => (
            if why.is_empty() {
                "not started, and no reason noted".into()
            } else {
                format!("not started{why}")
            },
            true,
        ),
    }
}

/// The diagnostics: IDN's network checks and the Launcher's status.
pub async fn run(l: &std::sync::Arc<Launcher>) -> Diagnostics {
    let doctor = doctor(l).await;
    let l2 = l.clone();
    let (o, link) = tokio::task::spawn_blocking(move || (l2.overview(), l2.link_view()))
        .await
        .map_or_else(|_| (None, Default::default()), |(o, l)| (Some(o), l));
    let mut rows: Vec<(String, String, bool)> = Vec::new();
    rows.push((
        "Launcher".into(),
        format!("version {} on {}", crate::VERSION, l.platform()),
        false,
    ));
    if let Some(o) = &o {
        let s = &o.status;
        rows.push(("Machine".into(), s.machine_name.clone(), false));
        let roles = if s.roles.is_empty() {
            "none chosen".to_string()
        } else {
            s.roles.join(", ")
        };
        rows.push(("Roles".into(), roles, false));
        if let Some(r) = &o.setup.role_status.run {
            let failed = r.steps.iter().find(|x| x.state == "failed");
            let v = match (r.state.as_str(), failed) {
                ("done", _) => "made true on this machine".to_string(),
                ("applying", _) => "being set up now".to_string(),
                (_, Some(f)) => format!(
                    "{} failed: {}",
                    f.label,
                    f.message.clone().unwrap_or_default()
                ),
                _ => r.state.clone(),
            };
            rows.push(("Setting up the roles".into(), v, r.state == "failed"));
        }
        let (site, bad) = match &o.setup.join {
            crate::setup::JoinState::Joined {
                server_name,
                server,
                ..
            } => match &o.channel.problem {
                Some(p) => (
                    format!("in the site ({server_name}, {server}), but reports fail: {p}"),
                    true,
                ),
                None => (format!("in the site ({server_name}, {server})"), false),
            },
            crate::setup::JoinState::Waiting { asking: true, .. } => (
                "asking off site to join: waiting for an admin's approval".into(),
                false,
            ),
            crate::setup::JoinState::Waiting { server, .. } => (
                format!("waiting for an admin's approval at {server}"),
                false,
            ),
            crate::setup::JoinState::NotJoined { problem } => match problem {
                Some(p) => (format!("not in a site: {p}"), true),
                None => ("not in a site".into(), false),
            },
        };
        rows.push(("Site".into(), site, bad));
        if matches!(o.setup.join, crate::setup::JoinState::Joined { .. }) {
            let (v, bad) = link_words(&link);
            rows.push(("Connection to the server".into(), v, bad));
        }
        for p in &s.products {
            let mut v = format!(
                "{}, {}",
                p.version
                    .as_deref()
                    .map_or("version not known".to_string(), |v| format!("version {v}")),
                state_words(p.state)
            );
            if p.restarts > 0 {
                v.push_str(&format!(", restarted {} times", p.restarts));
            }
            if let Some(u) = &p.last_update
                && u.result != protocol::UpdateResult::Installed
            {
                v.push_str(&format!("; the last update to {}: {}", u.to, u.message));
            }
            rows.push((p.name.clone(), v, p.state == protocol::ProductState::Failed));
        }
        let h = &s.health;
        let gib = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
        if let (Some(t), Some(f)) = (h.disk_total, h.disk_free) {
            rows.push((
                "Disk".into(),
                format!("{} free of {}", gib(f), gib(t)),
                t > 0 && f * 20 < t,
            ));
        }
        if let (Some(t), Some(a)) = (h.memory_total, h.memory_available) {
            rows.push((
                "Memory".into(),
                format!("{} available of {}", gib(a), gib(t)),
                false,
            ));
        }
    }
    let ran_at = crate::launcher::now();
    let mut report = format!("Vesper Launcher diagnostics, {ran_at}\n\n");
    for (k, v, bad) in &rows {
        report.push_str(&format!("{k}: {v}{}\n", if *bad { "  (!)" } else { "" }));
    }
    report.push('\n');
    report.push_str(&doctor.to_text());
    Diagnostics {
        ran_at,
        doctor,
        launcher: rows,
        report: redact(&report),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_says_why_the_apps_cant_reach_the_server() {
        let mut l = protocol::LauncherLink {
            proxy: Some("http://127.0.0.1:5559".into()),
            connected: true,
            address: Some("127.0.0.1:5555".into()),
            ..Default::default()
        };
        assert_eq!(
            link_words(&l),
            (
                "connected to 127.0.0.1:5555, the apps use http://127.0.0.1:5559".into(),
                false
            )
        );
        l.connected = false;
        l.error = Some("no answer".into());
        assert_eq!(
            link_words(&l),
            ("not connected to 127.0.0.1:5555: no answer".into(), true)
        );
        l.proxy = None;
        assert_eq!(link_words(&l), ("not started: no answer".into(), true));
        l.pair_again = true;
        assert_eq!(link_words(&l), ("none: pair this PC again".into(), true));
    }

    /// The server's site status read as the Launcher's diagnostics read it (R10 B6-1).
    #[test]
    fn a_server_that_should_host_its_node_but_has_none_is_a_problem() {
        let failed = br#"{"enabled":true,"idnNode":{"mode":"unavailable","reason":"the IDN Node couldn't start in this program (port 5960 taken)"}}"#;
        assert_eq!(
            server_hosting_failed(failed).as_deref(),
            Some("the IDN Node couldn't start in this program (port 5960 taken)")
        );
        // Hosting turned off (`--idn-node client-only`), a hosted or another program's Node:
        // not this failure.
        let off =
            br#"{"idnNode":{"mode":"unavailable","clientOnly":true,"reason":"no IDN Node runs"}}"#;
        assert_eq!(server_hosting_failed(off), None);
        assert_eq!(
            server_hosting_failed(br#"{"idnNode":{"mode":"hosted"}}"#),
            None
        );
        assert_eq!(
            server_hosting_failed(br#"{"idnNode":{"mode":"client"}}"#),
            None
        );
        assert_eq!(server_hosting_failed(b"{}"), None);
    }

    #[test]
    fn reports_hide_keys_and_tokens() {
        let t = "Authorization: Bearer eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJrZXk6MTIzIn0.c2lnbmF0dXJl\npassphrase=hunter2 name=Booth\nkey: abc\nfingerprint 3f9a1c0d5e7b2a4f6c8e0d1b3a5f7c9e2b4d6f8a ok\nhttp://192.0.2.10:5555/api/v1/server";
        let r = redact(t);
        assert!(!r.contains("eyJ"), "{r}");
        assert!(!r.contains("hunter2"), "{r}");
        assert!(r.contains("name=Booth"), "{r}");
        assert!(r.contains("key: [redacted]"), "{r}");
        assert!(!r.contains("3f9a1c0d5e7b"), "{r}");
        assert!(r.contains("http://192.0.2.10:5555/api/v1/server"), "{r}");
        let r = redact("`idn-node join 482913` failed\nidn-node join 482 913 / joined 3 screens");
        assert!(!r.contains("482"), "{r}");
        assert!(!r.contains("913"), "{r}");
        assert!(r.contains("joined 3 screens"), "{r}");
    }

    #[test]
    fn reads_the_servers_remembered_sites() {
        let (sites, notice) = server_sites(
            br#"{"idnNode":{"mode":"hosted","sites":[{"name":"Main Campus","active":true,"found":true,"joined":true}],"siteNotice":{"kind":"revoked","site":"Old Hall","text":"","at":1}}}"#,
        )
        .unwrap();
        assert_eq!(sites[0].name, "Main Campus");
        assert_eq!(notice.unwrap().kind, protocol::IdnSiteNoticeKind::Revoked);
        let (sites, notice) = server_sites(br#"{"idnNode":{"mode":"client"}}"#).unwrap();
        assert!(sites.is_empty() && notice.is_none());
        assert!(server_sites(br#"{"enabled":true}"#).is_none());
    }
}
