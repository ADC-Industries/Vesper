//! The site: IDN's Site Manager running as a module of the server, on loopback ports.
//! Machines are IDN `Enrollment`s in temporary folders (the same library every IDN program
//! joins a site with), talking to the server's discovery server on 127.0.0.1.
//!
//! - joining in `code_or_approval` (a typed code joins at once; without one, the approval
//!   window and approve, under a name given there, / deny), Remove and allow again, the typed events on the WebSocket
//!   and the audit with who and where;
//! - `code_and_approval` (a right code still waits for approval), wrong codes counting down
//!   to the burn, a code taken back, the settings' `If-Match`;
//! - the access setups: `open` (every paired PC is the site's admin), `operatorPcs` (a PC's
//!   role; a session unlocked with the admin password; idle re-lock, lock on demand, lockout
//!   after wrong passwords), `users` (users, roles, sign-in per session, the user's own role, not the PC's
//!   role, engine tokens per scope and role), switching between them and their audit (the
//!   existing pairing is used to get the clients);
//! - turning the module off and on, and a restart keeping the site.
//!
//! The code's 10-minute expiry is checked by an ignored test (`--ignored`): it waits it out.
//!
//! Paired clients' site keys across several Vesper servers of one site, joining another
//! server's site and leaving it: [`keys`]. The site's server marking its Vesper boxes pairing
//! relays: [`relays`]. Mosaic's display boxes and channels against fake Vesper Mosaic boxes:
//! [`mosaic`]. How the server has the machine's IDN Node (`SiteStatus.idnNode`): [`idn_node`].
//! IDN's network checks (`GET /api/v1/diagnostics/idn`) and who may run them: [`idn_doctor`].
//! The site's name and who may set it: [`naming`]. PCs, codes with a role, the set-up flag,
//! the admin password and the server machine's Launcher: [`access`]. What Vesper Site Manager
//! reads (outputs' status, the machine's details, the logs, the events-only WebSocket):
//! [`admin_status`]. Remote access (the link component, its settings and tokens, the Vesper API
//! over a link stream): [`remote_access`]. PCs on the site's link (a Launcher's enrolment token, the
//! local proxy, HTTP and WebSocket over it, a dropped link, a removed PC): [`link_pcs`]. The IDN
//! stream class each of a PC's proxied connections is opened in: [`link_classes`]. Cloud backup
//! (the Site Manager's, through Vesper's admin-only layer; a folder remote): [`cloud_backup`]. The media library kept in the
//! cloud: [`cloud_library`]. The site's identity on the network video that is sent and received:
//! [`site_video`]. Alerts an admin acknowledged: [`alerts`].

mod access;
mod admin_status;
mod alerts;
mod android_display;
mod bugrun3_w1;
mod cloud_backup;
mod cloud_library;
mod codex_member;
mod hardening;
mod idn_doctor;
mod idn_node;
pub(crate) mod keys;
mod link_classes;
mod link_hooks;
mod link_latency;
mod link_pcs;
mod link_speed;
mod mosaic;
mod naming;
mod off_site_join;
mod off_site_launcher;
mod relays;
mod remote_access;
mod site_video;

use crate::common::*;
use idn_open_protocol::trust::{DeviceRole, Enrollment, EnrollmentConfig, TrustState};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

async fn start_site(fx: &Fixture, trust_localhost: bool) -> RunningServer {
    start_with(fx, trust_localhost, SiteConfig::loopback()).await
}

async fn start_with(fx: &Fixture, trust_localhost: bool, site: SiteConfig) -> RunningServer {
    start_with_codex(fx, trust_localhost, site, Default::default()).await
}

/// [`start_with`] with the Codex's options.
pub(crate) async fn start_with_codex(
    fx: &Fixture,
    trust_localhost: bool,
    site: SiteConfig,
    codex: vesper_server::codex::CodexOptions,
) -> RunningServer {
    start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost,
        mdns: false,
        site,
        codex,
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts")
}

/// Free loopback ports for a link that keeps its ports (as 8080 and 29206 are in a real site):
/// the TCP one and the QUIC one. Outside the range the system gives out by itself: a free port
/// asked of the system may be another program's connection before the server, seconds later,
/// takes it, and the link then doesn't start. Each process tries its own places first.
fn link_ports() -> (SocketAddr, SocketAddr) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let at = |port: u32| SocketAddr::from(([127, 0, 0, 1], port as u16));
    for _ in 0..1000 {
        let n = std::process::id() + NEXT.fetch_add(1, Ordering::Relaxed);
        let (tcp, udp) = (at(20_000 + n % 6000 * 2), at(20_001 + n % 6000 * 2));
        if std::net::TcpListener::bind(tcp).is_ok() && std::net::UdpSocket::bind(udp).is_ok() {
            return (tcp, udp);
        }
    }
    panic!("no free ports for the link");
}

/// Pairs a client with the server's pairing code; its token.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": name})),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

/// `PUT /api/v1/site/settings` with the current join mode.
pub(crate) async fn set_access(addr: SocketAddr, auth: Option<&str>, access: &str) -> Resp {
    let body = json!({"enabled": true, "joinMode": "code_or_approval", "access": access});
    call(addr, "PUT", "/api/v1/site/settings", auth, Some(body)).await
}

/// The admin password the tests set.
pub(crate) const ADMIN_PW: &str = "correct horse";

/// Access `operatorPcs` with the admin password [`ADMIN_PW`], made by `auth` (an admin: the
/// server machine, or any PC while the site is open), every PC paired so far an operator: no
/// PC is an admin until a session unlocks.
pub(crate) async fn operator_pcs(addr: SocketAddr, auth: Option<&str>) {
    let st = get_json_auth(addr, "/api/v1/site", auth).await;
    let set_up = st["setup"]["setUp"] == true;
    if !set_up {
        ok(
            &call(
                addr,
                "POST",
                "/api/v1/site/setup/take-over",
                auth,
                Some(json!({})),
            )
            .await,
            200,
            "take the setup over",
        );
    }
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/admin-password",
            auth,
            Some(json!({"password": ADMIN_PW})),
        )
        .await,
        204,
        "the admin password",
    );
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", auth).await;
    for pc in pcs.as_array().unwrap() {
        let path = format!("/api/v1/site/pcs/{}", pc["id"].as_str().unwrap());
        ok(
            &call(addr, "PUT", &path, auth, Some(json!({"role": "operator"}))).await,
            200,
            "an operator PC",
        );
    }
    if set_up {
        ok(
            &set_access(addr, auth, "operatorPcs").await,
            200,
            "operatorPcs",
        );
    } else {
        ok(
            &call(
                addr,
                "POST",
                "/api/v1/site/setup",
                auth,
                Some(json!({"access": "operatorPcs"})),
            )
            .await,
            200,
            "set up as operatorPcs",
        );
    }
}

/// Unlocks a session of the PC of key `key` with [`ADMIN_PW`]: `key#session` for [`call`].
pub(crate) async fn unlocked(addr: SocketAddr, key: &str) -> String {
    let s = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/unlock",
            Some(key),
            Some(json!({"password": ADMIN_PW})),
        )
        .await,
        200,
        "unlock",
    );
    format!("{key}#{}", s["session"].as_str().unwrap())
}

/// A machine asking to join the site at `ds_port`.
fn machine(fx: &Fixture, ds_port: u16, name: &str) -> Arc<Enrollment> {
    Enrollment::start(EnrollmentConfig {
        discovery_server: format!("127.0.0.1:{ds_port}"),
        state_dir: fx.dir.join("machines").join(name),
        name: format!("{name} (Test)"),
        role: DeviceRole::App,
        passphrase: None,
    })
    .expect("enrollment starts")
}

/// Waits (off the async threads) until the machine's trust state matches.
async fn until(m: &Arc<Enrollment>, what: &str, pred: fn(&TrustState) -> bool) -> TrustState {
    let m = m.clone();
    let what = what.to_string();
    tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let s = m.state();
            if pred(&s) {
                return s;
            }
            assert!(Instant::now() < deadline, "{what}: stuck in {s:?}");
            let _ = m.recv(Duration::from_millis(100));
        }
    })
    .await
    .unwrap()
}

/// A request with `auth`: a key, or `key#session` (a session's token in its header too).
pub(crate) async fn call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: Option<Value>,
) -> Resp {
    let (key, session) = match auth.map(|a| a.split_once('#')) {
        Some(Some((k, s))) => (Some(k), Some(s)),
        Some(None) => (auth, None),
        None => (None, None),
    };
    let bearer = key.map(|t| format!("Bearer {t}"));
    let mut headers: Vec<(&str, &str)> = bearer
        .as_deref()
        .map(|b| vec![("Authorization", b)])
        .unwrap_or_default();
    if let Some(s) = session {
        headers.push(("X-Vesper-Session", s));
    }
    http(addr, method, path, &headers, body).await
}

pub(crate) fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

/// The next `siteEvent` named `name` (others are kept in `client.events`).
async fn site_event(c: &mut Client, name: &str) -> Value {
    if let Some(i) = c
        .events
        .iter()
        .position(|m| m["type"] == "siteEvent" && m["event"]["name"] == name)
    {
        return c.events.remove(i)["event"].clone();
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(
            Instant::now() < deadline,
            "no {name} event; seen: {:?}",
            c.events
                .iter()
                .filter(|m| m["type"] == "siteEvent")
                .map(|m| m["event"]["name"].clone())
                .collect::<Vec<_>>()
        );
        let m = c.next_any().await;
        if m["type"] == "siteEvent" && m["event"]["name"] == name {
            return m["event"].clone();
        }
        if m.get("binary").is_none() {
            c.absorb(&m);
        }
    }
}

fn audit_has(audit: &Value, action: &str, pred: impl Fn(&Value) -> bool) -> bool {
    audit
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["action"] == action && pred(e))
}

fn has_site_ca(dir: &Path) -> bool {
    dir.join("machine/site-manager/ca.key").is_file()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn code_or_approval_joins_removes_and_audits() {
    let fx = fixture("site-join");
    let server = start_site(&fx, true).await;
    let addr = server.addr;

    let st = get_json(addr, "/api/v1/site").await;
    assert_eq!(st["enabled"], true);
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["joinMode"], "code_or_approval", "the default");
    assert_eq!(st["pairingOpen"], false);
    assert_eq!(
        st["you"]["user"], "admin",
        "the server machine acts as admin"
    );
    assert_eq!(st["you"]["role"], "admin");
    assert_eq!(st["siteId"].as_str().unwrap().len(), 16);
    let ds = st["discoveryPort"].as_u64().unwrap() as u16;
    assert!(st["apiPort"].as_u64().is_some());
    assert!(
        has_site_ca(&fx.dir),
        "the site CA lives in the server's machine folder"
    );
    let info = get_json(addr, "/api/v1/server").await;
    assert!(
        info["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("site"))
    );
    // Only the box's own Codex is a member yet (see `codex_member`).
    let devs = get_json(addr, "/api/v1/site/devices").await;
    assert_eq!(devs.as_array().unwrap().len(), 1, "{devs}");
    assert_eq!(devs[0]["name"], "Codex", "{devs}");
    assert_eq!(
        call(addr, "GET", "/api/v1/site/join-code", None, None)
            .await
            .status,
        404,
        "no site code yet"
    );

    let mut ws = Client::connect(addr, "protocolVersion=1").await;

    // A site code: six digits shown "xxx xxx", 10 minutes, 5 tries.
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "new code",
    );
    let shown = code["code"].as_str().unwrap().to_string();
    assert!(
        shown.len() == 7
            && shown.as_bytes()[3] == b' '
            && shown.replace(' ', "").chars().all(|c| c.is_ascii_digit()),
        "{shown}"
    );
    let left = code["expiresInSeconds"].as_u64().unwrap();
    assert!((590..=600).contains(&left), "{left}");
    assert_eq!(code["triesLeft"], 5);
    assert_eq!(code["issuer"], "admin");
    // The same code when read again (its seconds left may have counted down by then).
    let mut read = get_json(addr, "/api/v1/site/join-code").await;
    let again = read["expiresInSeconds"].as_u64().unwrap();
    assert!(again <= left && again + 5 >= left, "{again} after {left}");
    read["expiresInSeconds"] = code["expiresInSeconds"].clone();
    assert_eq!(read, code);
    let issued = site_event(&mut ws, "join_code_issued").await;
    assert_eq!(issued["codeId"], code["id"]);

    // A machine that types it joins at once.
    let one = machine(&fx, ds, "BOX-1");
    one.join_with_code(&shown).unwrap();
    until(&one, "BOX-1 joins by code", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let used = site_event(&mut ws, "join_code_used").await;
    assert_eq!(used["codeId"], code["id"]);
    let joined = site_event(&mut ws, "device_joined").await;
    assert_eq!(joined["fingerprint"], one.fingerprint());
    assert_eq!(joined["machine"], "BOX-1 (Test)");
    // (BOX-1's: the Codex's own may come too.)
    while site_event(&mut ws, "device_online").await["fingerprint"] != one.fingerprint() {}
    let devs = get_json(addr, "/api/v1/site/devices").await;
    assert_eq!(devs[0]["fingerprint"], one.fingerprint());
    assert_eq!(devs[0]["health"], "online", "{devs}");
    assert_eq!(devs[0]["node"], false);
    // The Site Manager's health: nothing needs attention, no Node to report a build.
    assert_eq!(devs[0]["problems"], json!([]), "{devs}");
    assert_eq!(devs[0]["restarting"], json!([]));
    assert!(devs[0].get("version").is_none() && devs[0].get("updating").is_none());
    assert!(devs[0]["lastSeen"].is_string());
    // IDN's machine list: connected on the LAN's trust connection (a Vesper site has no link);
    // no version, so nothing to judge it by.
    assert_eq!(devs[0]["connections"], json!(["lan"]), "{devs}");
    assert!(devs[0].get("idnCompat").is_none(), "{devs}");
    assert_eq!(
        call(addr, "GET", "/api/v1/site/join-code", None, None)
            .await
            .status,
        404,
        "single use"
    );

    // Without a code it needs the approval window, then an operator.
    let two = machine(&fx, ds, "BOX-2");
    until(&two, "BOX-2 waits for the window", |s| {
        matches!(s, TrustState::WaitingForPairing)
    })
    .await;
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/pairing",
            None,
            Some(json!({"seconds": 120})),
        )
        .await,
        204,
        "open window",
    );
    two.retry_now();
    let TrustState::Pending { code: compare } = until(&two, "BOX-2 asks", |s| {
        matches!(s, TrustState::Pending { .. })
    })
    .await
    else {
        unreachable!()
    };
    let asked = site_event(&mut ws, "join_requested").await;
    assert_eq!(asked["fingerprint"], two.fingerprint());
    assert_eq!(asked["address"], "127.0.0.1");
    let reqs = get_json(addr, "/api/v1/site/join-requests").await;
    assert_eq!(reqs.as_array().unwrap().len(), 1, "{reqs}");
    assert_eq!(
        reqs[0]["code"],
        idn_open_protocol::trust::show_code(&compare),
        "both screens show the same code"
    );
    assert_eq!(reqs[0]["byCode"], false);
    assert_eq!(get_json(addr, "/api/v1/site").await["pairingOpen"], true);
    let id = reqs[0]["id"].as_u64().unwrap();
    assert_eq!(asked["requestId"], id);
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/join-requests/999/approve",
            None,
            None
        )
        .await
        .status,
        404
    );
    // Approved under another name than the one it asked with: its certificate carries it,
    // so the site's device list and the machine itself show it.
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/site/join-requests/{id}/approve"),
            None,
            Some(json!({"name": "Front of House"})),
        )
        .await,
        204,
        "approve",
    );
    until(&two, "BOX-2 approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let joined = site_event(&mut ws, "device_joined").await;
    assert_eq!(joined["fingerprint"], two.fingerprint());
    assert_eq!(two.name_in_site().as_deref(), Some("Front of House"));
    let d = get_json(addr, &format!("/api/v1/site/devices/{}", two.fingerprint())).await;
    assert_eq!(d["name"], "Front of House", "the approved name: {d}");
    let devs = get_json(addr, "/api/v1/site/devices").await;
    assert!(
        devs.as_array()
            .unwrap()
            .iter()
            .any(|x| x["fingerprint"] == two.fingerprint() && x["name"] == "Front of House"),
        "{devs}"
    );
    // A machine without an IDN Node reports no services.
    assert_eq!(d["services"], json!([]), "{d}");

    // A third is denied.
    let three = machine(&fx, ds, "BOX-3");
    until(&three, "BOX-3 asks", |s| {
        matches!(s, TrustState::Pending { .. })
    })
    .await;
    let asked = site_event(&mut ws, "join_requested").await;
    let id = asked["requestId"].as_u64().unwrap();
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/site/join-requests/{id}/deny"),
            None,
            None,
        )
        .await,
        204,
        "deny",
    );
    until(&three, "BOX-3 denied", |s| matches!(s, TrustState::Denied)).await;
    let denied = site_event(&mut ws, "join_denied").await;
    assert_eq!(denied["fingerprint"], three.fingerprint());
    assert_eq!(denied["level"], "warning");
    assert!(
        !ws.events
            .iter()
            .any(|m| m["event"]["name"] == "join_cancelled"),
        "a denied request isn't 'cancelled'"
    );
    ok(
        &call(addr, "DELETE", "/api/v1/site/pairing", None, None).await,
        204,
        "close window",
    );

    // Remove BOX-1: it is cut off and listed as removed; allowing it lets it ask again.
    let fp = one.fingerprint();
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/devices/{fp}"),
            None,
            None,
        )
        .await,
        204,
        "remove",
    );
    until(&one, "BOX-1 revoked", |s| matches!(s, TrustState::Revoked)).await;
    let revoked = site_event(&mut ws, "device_revoked").await;
    assert_eq!(revoked["fingerprint"], fp);
    let d = get_json(addr, &format!("/api/v1/site/devices/{fp}")).await;
    assert_eq!(d["health"], "removed");
    assert!(d["lastSeen"].is_string(), "{d}");
    assert!(
        d.get("connections").is_none(),
        "removed: not connected: {d}"
    );
    assert_eq!(
        call(
            addr,
            "DELETE",
            &format!("/api/v1/site/devices/{fp}"),
            None,
            None
        )
        .await
        .status,
        409,
        "already removed"
    );
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/site/devices/{fp}/allow"),
            None,
            None,
        )
        .await,
        204,
        "allow again",
    );
    // Identify needs an IDN Node on the machine: refused with the reason.
    let fp2 = two.fingerprint();
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/devices/{fp2}/identify"),
        None,
        None,
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(
        call(addr, "GET", "/api/v1/site/devices/abc", None, None)
            .await
            .status,
        404
    );

    // The audit: every change with who, from where, and the machines' own entries.
    let audit = get_json(addr, "/api/v1/site/audit?n=100").await;
    for action in [
        "join_code",
        "pairing",
        "approve",
        "deny",
        "close",
        "revoke",
        "clear",
    ] {
        assert!(
            audit_has(&audit, action, |e| e["user"] == "admin"
                && e["peer"] == "127.0.0.1"
                && e["client"] == "server machine"
                && e["source"] == "siteManager"
                && e["ok"] == true),
            "{action} in {audit:#}"
        );
    }
    assert!(audit_has(&audit, "identify", |e| e["ok"] == false));
    assert!(
        audit_has(&audit, "join_code/use", |e| e["source"] == "siteManager"
            && e["user"] == ""),
        "the machine's code use, from the Site Manager's audit: {audit:#}"
    );
    let ats: Vec<&str> = audit
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["at"].as_str().unwrap())
        .collect();
    assert!(ats.windows(2).all(|w| w[0] >= w[1]), "newest first");
    let recent = get_json(addr, "/api/v1/site/events?n=5").await;
    assert_eq!(recent.as_array().unwrap().len(), 5);
    assert!(
        ws.events.iter().any(|m| m["type"] == "siteChanged"
            && m["parts"].as_array().unwrap().contains(&json!("devices"))),
        "siteChanged for the device list"
    );
    drop((one, two, three));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn code_and_approval_wrong_codes_and_lockout() {
    let fx = fixture("site-codes");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;

    // The settings: If-Match guards them.
    let r = call(addr, "GET", "/api/v1/site/settings", None, None).await;
    let settings = ok(&r, 200, "settings");
    let etag = r.header("etag").unwrap().to_string();
    assert_eq!(
        settings["revision"].as_str().unwrap(),
        etag.trim_matches('"')
    );
    let stale = http(
        addr,
        "PUT",
        "/api/v1/site/settings",
        &[("If-Match", "\"0000\"")],
        Some(json!({"enabled": true, "joinMode": "code_and_approval", "access": "open"})),
    )
    .await;
    assert_eq!(stale.status, 409);
    assert_eq!(stale.json()["current"]["joinMode"], "code_or_approval");
    let bad = http(
        addr,
        "PUT",
        "/api/v1/site/settings",
        &[("If-Match", etag.as_str())],
        Some(json!({"enabled": true, "joinMode": "whenever", "access": "open"})),
    )
    .await;
    assert_eq!(bad.status, 400);
    let r = http(
        addr,
        "PUT",
        "/api/v1/site/settings",
        &[("If-Match", etag.as_str())],
        Some(json!({"enabled": true, "joinMode": "code_and_approval", "access": "open"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "join mode")["joinMode"], "code_and_approval");
    assert_ne!(r.header("etag").unwrap(), etag);
    assert_eq!(
        get_json(addr, "/api/v1/site").await["joinMode"],
        "code_and_approval"
    );

    // A right code still waits for approval.
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let one = machine(&fx, ds, "BOX-1");
    one.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&one, "BOX-1 code accepted", |s| {
        matches!(s, TrustState::CodeAccepted)
    })
    .await;
    let asked = site_event(&mut ws, "join_requested").await;
    let reqs = get_json(addr, "/api/v1/site/join-requests").await;
    assert_eq!(reqs[0]["byCode"], true, "{reqs}");
    assert!(reqs[0].get("code").is_none(), "no comparison code by code");
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/site/join-requests/{}/approve", asked["requestId"]),
            None,
            Some(json!({"name": "Booth"})),
        )
        .await,
        204,
        "approve",
    );
    until(&one, "BOX-1 in", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;

    // Wrong codes count the site code's tries down; the fifth burns it.
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let right = code["code"].as_str().unwrap().replace(' ', "");
    let wrong = if right == "000000" {
        "000001"
    } else {
        "000000"
    };
    let mut tries = Vec::new();
    for k in 0..5u32 {
        let m = machine(&fx, ds, &format!("GUESS-{k}"));
        m.join_with_code(wrong).unwrap();
        let s = until(&m, "a wrong code", |s| {
            matches!(s, TrustState::WrongCode { .. })
        })
        .await;
        assert_eq!(s, TrustState::WrongCode { left: 4 - k });
        let e = site_event(&mut ws, "join_code_wrong").await;
        assert_eq!(e["triesLeft"], 4 - k, "{e}");
        assert_eq!(e["address"], "127.0.0.1");
        if k < 4 {
            assert_eq!(
                get_json(addr, "/api/v1/site/join-code").await["triesLeft"],
                4 - k
            );
        }
        tries.push(m);
    }
    let burned = site_event(&mut ws, "join_code_burned").await;
    assert_eq!(burned["codeId"], code["id"]);
    assert_eq!(get_json(addr, "/api/v1/site/join-codes").await, json!([]));
    assert_eq!(
        call(addr, "GET", "/api/v1/site/join-code", None, None)
            .await
            .status,
        404
    );

    // A code taken back can't be used: the machine is told the site has no code waiting.
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    // A newer site code takes the older one back (one code shown at a time).
    let newer = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "newer code",
    );
    let cancelled = site_event(&mut ws, "join_code_cancelled").await;
    assert_eq!(cancelled["codeId"], code["id"]);
    let waiting = get_json(addr, "/api/v1/site/join-codes").await;
    assert_eq!(waiting.as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(waiting[0]["id"], newer["id"]);
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/join-codes/{}", newer["id"]),
            None,
            None,
        )
        .await,
        204,
        "take back",
    );
    site_event(&mut ws, "join_code_cancelled").await;
    let late = machine(&fx, ds, "LATE");
    late.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&late, "a code no longer waiting", |s| {
        matches!(s, TrustState::CodeExpired)
    })
    .await;

    let audit = get_json(addr, "/api/v1/site/audit").await;
    assert!(audit_has(&audit, "option", |e| e["detail"]["value"]
        == "code_and_approval"
        && e["user"] == "admin"));
    assert!(audit_has(&audit, "join_code/wrong", |e| e["source"]
        == "siteManager"
        && e["peer"] == "127.0.0.1"));
    drop((one, tries, late));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn users_roles_sessions_and_tokens() {
    let fx = fixture("site-users");
    // Remote-style clients: they pair with the existing pairing code first.
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a, b) = (Some(a.as_str()), Some(b.as_str()));
    assert_eq!(
        call(addr, "GET", "/api/v1/site", None, None).await.status,
        401,
        "the site API needs pairing like the rest"
    );

    // Access "open" (the default): a paired PC acts as admin and adds the users. Paired while
    // the site isn't set up, with the rolling code, it is an admin PC.
    let s = ok(
        &call(addr, "GET", "/api/v1/site/session", a, None).await,
        200,
        "session",
    );
    assert_eq!(
        (
            &s["access"],
            &s["user"],
            &s["role"],
            &s["signedIn"],
            &s["unlocked"]
        ),
        (
            &json!("open"),
            &json!("admin"),
            &json!("admin"),
            &json!(false),
            &json!(false)
        ),
        "{s}"
    );
    assert_eq!(
        (&s["pc"]["name"], &s["pc"]["role"]),
        (&json!("Booth"), &json!("admin"))
    );
    for (name, role) in [("alice", "operator"), ("vic", "viewer")] {
        let r = call(
            addr,
            "PUT",
            &format!("/api/v1/site/users/{name}"),
            a,
            Some(json!({"role": role, "password": format!("{name}-password")})),
        )
        .await;
        let u = ok(&r, 200, "add user");
        assert_eq!(u["role"], role);
        assert_eq!(r.header("etag").unwrap().trim_matches('"'), u["revision"]);
    }
    // The Site Manager's rules: names of letters, digits and . _ - @; passwords of 8 or more.
    for (name, password, why) in [
        ("a%20b", "long-enough-1", "a space in the name"),
        ("a%2Fb", "long-enough-1", "a slash in the name"),
        ("shorty", "short1", "a 6-character password"),
    ] {
        let r = call(
            addr,
            "PUT",
            &format!("/api/v1/site/users/{name}"),
            a,
            Some(json!({"role": "viewer", "password": password})),
        )
        .await;
        assert_eq!(r.status, 400, "{why}: {}", String::from_utf8_lossy(&r.body));
        let msg = r.json()["error"]["message"].as_str().unwrap().to_string();
        assert!(!msg.is_empty() && !msg.contains("Error {"), "{why}: {msg}");
    }
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/password",
        a,
        Some(json!({"password": "short12"})),
    )
    .await;
    assert_eq!(r.status, 400, "a 7-character site password");
    let r = set_access(addr, a, "users").await;
    assert_eq!(r.status, 409, "access \"users\" needs an admin user");
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/settings", a).await["access"],
        "open"
    );
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/users/root",
            a,
            Some(json!({"role": "admin", "password": "root-password"})),
        )
        .await,
        200,
        "add an admin",
    );
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/session",
            a,
            Some(json!({"user": "root", "password": "root-password"}))
        )
        .await
        .status,
        409,
        "signing in is for access \"users\""
    );
    // The tablet becomes an operator PC.
    let b_pc = get_json_auth(addr, "/api/v1/site/session", b).await["pc"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/site/pcs/{b_pc}"),
            a,
            Some(json!({"role": "operator"})),
        )
        .await,
        200,
        "an operator PC",
    );
    let s = ok(&set_access(addr, a, "users").await, 200, "users");
    assert_eq!(s["access"], "users");
    assert_eq!(s["adminPasswordSet"], false);
    let users = ok(
        &call(addr, "GET", "/api/v1/site/users", a, None).await,
        200,
        "users",
    );
    assert_eq!(users.as_array().unwrap().len(), 3, "{users}");

    // Access "users": with nobody signed in, a PC only views, whatever its role.
    for pc in [a, b] {
        let s = ok(
            &call(addr, "GET", "/api/v1/site/session", pc, None).await,
            200,
            "session",
        );
        assert_eq!(
            (&s["access"], &s["role"], &s["signedIn"]),
            (&json!("users"), &json!("viewer"), &json!(false)),
            "{s}"
        );
    }
    assert_eq!(set_access(addr, b, "open").await.status, 403);
    let r = call(addr, "POST", "/api/v1/site/join-code", a, None).await;
    assert_eq!(r.status, 403, "an admin PC with nobody signed in");
    assert_eq!(r.json()["error"]["code"], "forbidden");
    ok(
        &call(addr, "GET", "/api/v1/site/devices", b, None).await,
        200,
        "read",
    );
    ok(
        &call(addr, "GET", "/api/v1/site/audit", b, None).await,
        200,
        "a viewer reads the audit",
    );

    // Sign in (wrong password first): the session's token comes back once.
    let r = call(
        addr,
        "POST",
        "/api/v1/site/session",
        b,
        Some(json!({"user": "vic", "password": "nope-nope"})),
    )
    .await;
    assert_eq!(r.status, 401);
    let s = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/session",
            b,
            Some(json!({"user": "vic", "password": "vic-password"})),
        )
        .await,
        200,
        "sign in",
    );
    // A viewer on an operator PC stays a viewer: in `users` the PC's role doesn't apply.
    assert_eq!(
        (&s["user"], &s["role"], &s["userRole"], &s["signedIn"]),
        (
            &json!("vic"),
            &json!("viewer"),
            &json!("viewer"),
            &json!(true)
        ),
        "{s}"
    );
    let bv = format!("{}#{}", b.unwrap(), s["session"].as_str().unwrap());
    let bv = Some(bv.as_str());
    assert_eq!(
        get_json_auth(addr, "/api/v1/site", bv).await["you"]["user"],
        "vic"
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", b).await["signedIn"],
        false,
        "a sign-in is its session's: another window of the PC isn't signed in"
    );
    assert!(
        get_json_auth(addr, "/api/v1/site/session", bv)
            .await
            .get("session")
            .is_none()
    );

    // Tokens: only what the user's own role allows.
    let token = |scope: &str, ttl: Option<u64>| {
        let mut body = json!({"engine": "desk", "scope": scope});
        if let Some(t) = ttl {
            body["ttlSeconds"] = json!(t);
        }
        body
    };
    let t = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/tokens",
            bv,
            Some(token("read", None)),
        )
        .await,
        201,
        "viewer read token",
    );
    assert!(t["token"].as_str().unwrap().starts_with("idn1."));
    assert_eq!(t["user"], "vic");
    assert_eq!(t["scope"], "read");
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/tokens",
            bv,
            Some(token("control", None)),
        )
        .await
        .status,
        403,
        "a viewer may not take a control token, whatever the PC's role"
    );
    assert_eq!(
        call(addr, "POST", "/api/v1/site/join-code", bv, None)
            .await
            .status,
        403,
        "an operator may not issue join codes"
    );

    // An operator (another window of the tablet): control, a bus, an IEM mix; not past 12 h.
    let s = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/session",
            b,
            Some(json!({"user": "alice", "password": "alice-password"})),
        )
        .await,
        200,
        "alice signs in",
    );
    let ba = format!("{}#{}", b.unwrap(), s["session"].as_str().unwrap());
    let ba = Some(ba.as_str());
    for scope in ["read", "control", "bus:main", "iem:3"] {
        let t = ok(
            &call(
                addr,
                "POST",
                "/api/v1/site/tokens",
                ba,
                Some(token(scope, Some(3600))),
            )
            .await,
            201,
            scope,
        );
        assert_eq!(t["scope"], scope);
        assert_eq!(t["user"], "alice");
    }
    for (body, status) in [
        (token("control", Some(13 * 3600)), 400),
        (json!({"engine": "vesper", "scope": "read"}), 400),
        (token("everything", None), 400),
    ] {
        let r = call(addr, "POST", "/api/v1/site/tokens", ba, Some(body.clone())).await;
        assert_eq!(
            r.status,
            status,
            "{body}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    assert_eq!(
        call(addr, "DELETE", "/api/v1/site/tokens/vic", ba, None)
            .await
            .status,
        403,
        "only admins withdraw another user's tokens"
    );
    ok(
        &call(addr, "DELETE", "/api/v1/site/tokens/vic", bv, None).await,
        204,
        "vic withdraws their own",
    );

    // An admin (root on the booth) changes a role with If-Match, removes a user.
    let s = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/session",
            a,
            Some(json!({"user": "root", "password": "root-password"})),
        )
        .await,
        200,
        "root signs in",
    );
    let ar_session = s["session"].as_str().unwrap().to_string();
    let ar = format!("{}#{ar_session}", a.unwrap());
    let ar = Some(ar.as_str());
    let vic = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "vic")
        .unwrap()
        .clone();
    let bearer = format!("Bearer {}", a.unwrap());
    let headers = |m: &'static str| {
        [
            ("Authorization", bearer.clone()),
            ("X-Vesper-Session", ar_session.clone()),
            ("If-Match", m.to_string()),
        ]
    };
    let h = headers("\"stale\"");
    let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let r = http(
        addr,
        "PUT",
        "/api/v1/site/users/vic",
        &h,
        Some(json!({"role": "operator"})),
    )
    .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["current"]["role"], "viewer");
    let rev = format!("\"{}\"", vic["revision"].as_str().unwrap());
    let mut h = h.clone();
    h[2] = ("If-Match", rev.as_str());
    let r = http(
        addr,
        "PUT",
        "/api/v1/site/users/vic",
        &h,
        Some(json!({"role": "operator"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "promote")["role"], "operator");
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", bv).await["userRole"],
        "operator",
        "the role is read at each request"
    );
    // A new password (the old one leaked) ends the user's other sign-ins; the admin's own new
    // password keeps the admin's own session.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/users/vic",
            ar,
            Some(json!({"password": "vic-password-2"})),
        )
        .await,
        200,
        "vic's new password",
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", bv).await["signedIn"],
        false,
        "signed out by the new password"
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", ba).await["user"],
        "alice",
        "another user's session stays"
    );
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/users/root",
            ar,
            Some(json!({"password": "root-password"})),
        )
        .await,
        200,
        "root's own new password",
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", ar).await["user"],
        "root",
        "still signed in"
    );
    ok(
        &call(addr, "DELETE", "/api/v1/site/users/alice", ar, None).await,
        204,
        "remove alice",
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", ba).await["signedIn"],
        false,
        "removed: signed out"
    );
    // The last admin user stays one while the access is "users".
    assert_eq!(
        call(
            addr,
            "PUT",
            "/api/v1/site/users/root",
            ar,
            Some(json!({"role": "operator"}))
        )
        .await
        .status,
        409,
        "demote the last admin"
    );
    assert_eq!(
        call(addr, "DELETE", "/api/v1/site/users/root", ar, None)
            .await
            .status,
        409,
        "remove the last admin"
    );
    assert_eq!(
        call(addr, "DELETE", "/api/v1/site/users/alice", ar, None)
            .await
            .status,
        404
    );
    ok(
        &call(addr, "DELETE", "/api/v1/site/session", ar, None).await,
        204,
        "sign out",
    );
    let s = get_json_auth(addr, "/api/v1/site/session", ar).await;
    assert_eq!(
        (&s["signedIn"], &s["role"]),
        (&json!(false), &json!("viewer")),
        "signing out doesn't make a PC admin again: {s}"
    );

    // The audit: who, which client, from where; no secrets.
    let ar2 = {
        let s = ok(
            &call(
                addr,
                "POST",
                "/api/v1/site/session",
                a,
                Some(json!({"user": "root", "password": "root-password"})),
            )
            .await,
            200,
            "root again",
        );
        format!("{}#{}", a.unwrap(), s["session"].as_str().unwrap())
    };
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit?n=500", Some(&ar2), None).await,
        200,
        "audit",
    );
    // Tokens issued: the Site Manager's entry, with the client and its address.
    assert!(audit_has(&audit, "token (host)", |e| e["user"] == "alice"
        && e["client"] == "Oriel – Tablet"
        && e["peer"] == "127.0.0.1"
        && e["source"] == "siteManager"
        && e["detail"]["scope"] == "bus:main"));
    assert!(audit_has(&audit, "token", |e| e["ok"] == false
        && e["client"] == "Oriel – Tablet"));
    assert!(audit_has(&audit, "sign_in", |e| e["ok"] == false));
    assert!(audit_has(&audit, "sign_out", |e| e["user"] == "root"));
    assert!(audit_has(&audit, "user", |e| e["detail"]["name"]
        == "alice"
        && e["detail"]["action"] == "remove"
        && e["user"] == "root"));
    assert!(audit_has(&audit, "pc/update", |e| e["detail"]["pc"]
        == b_pc
        && e["ok"] == true));
    let text = audit.to_string();
    for secret in ["root-password", "alice-password", "vic-password", "idn1."] {
        assert!(!text.contains(secret), "{secret} in the audit");
    }
    assert!(audit_has(&audit, "settings", |e| e["detail"]["access"]
        == "users"
        && e["ok"] == true
        && e["client"] == "Oriel – Booth"));
    assert!(audit_has(&audit, "settings", |e| e["detail"]["access"]
        == "users"
        && e["ok"] == false));
    let stored = std::fs::read_to_string(fx.dir.join("machine/site.json")).unwrap();
    assert!(!stored.contains("password"));

    // Back to "open" (an admin's change): every paired PC is admin again; the sign-ins end.
    ok(&set_access(addr, Some(&ar2), "open").await, 200, "open");
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", Some(&ar2)).await["signedIn"],
        false,
        "the sign-ins ended"
    );
    let s = get_json_auth(addr, "/api/v1/site/session", b).await;
    assert_eq!((&s["role"], &s["user"]), (&json!("admin"), &json!("admin")));
    let t = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/tokens",
            b,
            Some(json!({"engine": "switcher", "scope": "control"})),
        )
        .await,
        201,
        "open: a token of the PC's own",
    );
    assert_eq!(t["user"], format!("vesper:{b_pc}"));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn access_operator_pcs_unlock_lock_timeout_and_lockout() {
    let fx = fixture("site-operator-pcs");
    let idle = Duration::from_secs(3);
    let server = start_with(
        &fx,
        false,
        SiteConfig {
            unlock_idle: idle,
            password_lockout: Duration::from_secs(1),
            ..SiteConfig::loopback()
        },
    )
    .await;
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a, b) = (Some(a.as_str()), Some(b.as_str()));
    let mut ws = Client::connect(addr, &format!("protocolVersion=1&token={}", a.unwrap())).await;

    // "open" (the default): a paired PC does admin actions without a password.
    let st = get_json_auth(addr, "/api/v1/site", b).await;
    assert_eq!(st["you"]["access"], "open");
    assert_eq!(st["setup"]["setUp"], false);
    assert_eq!(
        st["setup"]["holder"]["name"], "Booth",
        "the first PC paired holds the setup"
    );
    ok(
        &call(addr, "POST", "/api/v1/site/join-code", b, None).await,
        201,
        "open: a join code",
    );
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/unlock",
            b,
            Some(json!({"password": ADMIN_PW}))
        )
        .await
        .status,
        409,
        "no unlock with access \"open\""
    );

    // To "operatorPcs": the admin password first, 8 characters or more, stored hashed.
    assert_eq!(
        set_access(addr, a, "operatorPcs").await.status,
        409,
        "no password yet"
    );
    let pw = |p: &str| json!({"password": p});
    assert_eq!(
        call(
            addr,
            "PUT",
            "/api/v1/site/admin-password",
            a,
            Some(pw("short"))
        )
        .await
        .status,
        400
    );
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/admin-password",
        b,
        Some(pw(ADMIN_PW)),
    )
    .await;
    assert_eq!(r.status, 409, "the setup is held by the booth");
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Booth"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/admin-password",
            a,
            Some(pw(ADMIN_PW)),
        )
        .await,
        204,
        "the admin password",
    );
    let s = get_json_auth(addr, "/api/v1/site/settings", a).await;
    assert_eq!(s["adminPasswordSet"], true);
    assert!(!s.to_string().contains(ADMIN_PW), "never out: {s}");
    let stored = std::fs::read_to_string(fx.dir.join("machine/site.json")).unwrap();
    assert!(
        !stored.contains(ADMIN_PW) && stored.contains("$argon2id$"),
        "stored hashed"
    );
    // The booth finishes the setup; the tablet (an admin PC, paired before) becomes an
    // operator.
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/setup",
            b,
            Some(json!({"access": "operatorPcs"}))
        )
        .await
        .status,
        409
    );
    let st = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/setup",
            a,
            Some(json!({"access": "operatorPcs"})),
        )
        .await,
        200,
        "set up",
    );
    assert_eq!(st["setup"]["setUp"], true);
    assert!(st["setup"].get("holder").is_none(), "{st}");
    assert_eq!(st["you"]["role"], "admin", "the booth is an admin PC");
    let b_pc = get_json_auth(addr, "/api/v1/site/session", b).await["pc"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/site/pcs/{b_pc}"),
            a,
            Some(json!({"role": "operator"})),
        )
        .await,
        200,
        "an operator PC",
    );

    // An operator PC: it reads, and runs; admin changes need an unlock.
    let s = get_json_auth(addr, "/api/v1/site/session", b).await;
    assert_eq!(
        (&s["access"], &s["role"], &s["unlocked"], &s["pc"]["role"]),
        (
            &json!("operatorPcs"),
            &json!("operator"),
            &json!(false),
            &json!("operator")
        ),
        "{s}"
    );
    for path in [
        "/api/v1/site",
        "/api/v1/site/devices",
        "/api/v1/site/join-requests",
        "/api/v1/site/join-codes",
        "/api/v1/site/users",
        "/api/v1/site/settings",
        "/api/v1/site/audit",
        "/api/v1/site/events",
        "/api/v1/site/pcs",
    ] {
        get_json_auth(addr, path, b).await;
    }
    for (method, path, body) in [
        ("POST", "/api/v1/site/join-code", None),
        ("POST", "/api/v1/site/pairing", None),
        (
            "POST",
            "/api/v1/site/pairing-codes",
            Some(json!({"role": "admin"})),
        ),
        (
            "PUT",
            "/api/v1/site/users/eve",
            Some(json!({"role": "admin", "password": "eve-password"})),
        ),
        (
            "PUT",
            "/api/v1/site/settings",
            Some(json!({"enabled": true, "joinMode": "code_or_approval", "access": "open"})),
        ),
        ("PUT", "/api/v1/site/pcs/x", Some(json!({"role": "admin"}))),
    ] {
        let r = call(addr, method, path, b, body).await;
        assert_eq!(r.status, 403, "{method} {path}");
        assert!(
            r.json()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("unlock"),
            "{}",
            String::from_utf8_lossy(&r.body)
        );
    }

    // Unlock: a wrong password, then the right one; admin in that session until it locks.
    let r = call(
        addr,
        "POST",
        "/api/v1/site/unlock",
        b,
        Some(pw("wrong password")),
    )
    .await;
    assert_eq!(r.status, 401);
    let s = ok(
        &call(addr, "POST", "/api/v1/site/unlock", b, Some(pw(ADMIN_PW))).await,
        200,
        "unlock",
    );
    assert_eq!(s["user"], "admin");
    assert_eq!(s["unlocked"], true);
    assert_eq!(s["unlockSecondsLeft"], idle.as_secs());
    let bs = format!("{}#{}", b.unwrap(), s["session"].as_str().unwrap());
    let bs = Some(bs.as_str());
    ok(
        &call(addr, "POST", "/api/v1/site/join-code", bs, None).await,
        201,
        "unlocked: a join code",
    );
    let t = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/tokens",
            bs,
            Some(json!({"engine": "desk", "scope": "bus:main"})),
        )
        .await,
        201,
        "unlocked: a token of the PC's own",
    );
    assert_eq!(t["user"], format!("vesper:{b_pc}"));
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", b).await["unlocked"],
        false,
        "an unlock is its session's: another window of the PC isn't"
    );
    ok(
        &call(addr, "DELETE", "/api/v1/site/unlock", bs, None).await,
        204,
        "lock",
    );
    assert_eq!(
        call(addr, "POST", "/api/v1/site/join-code", bs, None)
            .await
            .status,
        403,
        "locked again"
    );
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/tokens/vesper:{b_pc}"),
            b,
            None,
        )
        .await,
        204,
        "the PC withdraws its own tokens, locked",
    );

    // Idle: each admin action starts the time again; without one it locks by itself.
    let bs = unlocked(addr, b.unwrap()).await;
    let bs = Some(bs.as_str());
    tokio::time::sleep(idle / 2).await;
    ok(
        &call(addr, "DELETE", "/api/v1/site/pairing", bs, None).await,
        204,
        "an admin action",
    );
    tokio::time::sleep(idle / 2 + Duration::from_millis(300)).await;
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", bs).await["unlocked"],
        true,
        "still unlocked: the action restarted the idle time"
    );
    tokio::time::sleep(idle).await;
    let s = get_json_auth(addr, "/api/v1/site/session", bs).await;
    assert_eq!(
        (&s["unlocked"], &s["role"]),
        (&json!(false), &json!("operator")),
        "{s}"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ws.events.iter().any(|m| {
        m["type"] == "siteChanged" && m["parts"].as_array().unwrap().contains(&json!("session"))
    }) {
        assert!(Instant::now() < deadline, "siteChanged session");
        let m = ws.next_any().await;
        if m.get("binary").is_none() {
            ws.absorb(&m);
        }
    }

    // Wrong passwords: 5 in a row lock the PC out (429), longer each time; the right password
    // after the lockout works and starts the count again.
    let unlock = |p: &'static str| {
        call(
            addr,
            "POST",
            "/api/v1/site/unlock",
            b,
            Some(json!({"password": p})),
        )
    };
    for k in 0..5 {
        assert_eq!(unlock("wrong password").await.status, 401, "wrong {k}");
    }
    let r = unlock(ADMIN_PW).await;
    assert_eq!(r.status, 429, "locked out, even with the right password");
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("try again")
    );
    ok(
        &call(addr, "GET", "/api/v1/site/session", a, None).await,
        200,
        "another PC isn't locked out",
    );
    tokio::time::sleep(Duration::from_millis(1100)).await;
    for k in 0..5 {
        assert_eq!(
            unlock("wrong password").await.status,
            401,
            "wrong again {k}"
        );
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        unlock(ADMIN_PW).await.status,
        429,
        "the second lockout is longer"
    );
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let bs = ok(&unlock(ADMIN_PW).await, 200, "after the lockout");
    let bs = format!("{}#{}", b.unwrap(), bs["session"].as_str().unwrap());
    let bs = Some(bs.as_str());

    // A new password: given with the current one (an unlocked operator PC must), it locks the
    // other unlocked sessions, not the one setting it.
    let as_ = unlocked(addr, a.unwrap()).await;
    let as_ = Some(as_.as_str());
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/admin-password",
        bs,
        Some(pw("new password 2")),
    )
    .await;
    assert_eq!(r.status, 401, "without the current one");
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/admin-password",
            bs,
            Some(json!({"current": ADMIN_PW, "password": "new password 2"})),
        )
        .await,
        204,
        "a new password",
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", bs).await["unlocked"],
        true
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/session", as_).await["unlocked"],
        false
    );
    assert_eq!(unlock(ADMIN_PW).await.status, 401, "the old password");
    ok(&unlock("new password 2").await, 200, "the new password");

    // Switching setups: "users" needs an admin user; the admin password stays; every session
    // ends.
    assert_eq!(set_access(addr, bs, "users").await.status, 409);
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/users/root",
            bs,
            Some(json!({"role": "admin", "password": "root-password"})),
        )
        .await,
        200,
        "an admin user",
    );
    ok(&set_access(addr, bs, "users").await, 200, "users");
    let s = get_json_auth(addr, "/api/v1/site/session", bs).await;
    assert_eq!(
        (&s["access"], &s["role"], &s["unlocked"]),
        (&json!("users"), &json!("viewer"), &json!(false)),
        "{s}"
    );
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/settings", b).await["adminPasswordSet"],
        true,
        "the admin password stays"
    );
    assert_eq!(set_access(addr, b, "open").await.status, 403);

    // The audit: unlocks (right, wrong, locked out), locks, the password and the setups; no
    // secrets.
    let s = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/session",
            a,
            Some(json!({"user": "root", "password": "root-password"})),
        )
        .await,
        200,
        "root signs in",
    );
    let ar = format!("{}#{}", a.unwrap(), s["session"].as_str().unwrap());
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=500", Some(&ar)).await;
    assert!(audit_has(&audit, "unlock", |e| e["ok"] == true
        && e["client"] == "Oriel – Tablet"
        && e["peer"] == "127.0.0.1"));
    assert!(audit_has(&audit, "unlock", |e| e["ok"] == false
        && e["error"]
            .as_str()
            .unwrap()
            .starts_with("wrong admin password (")));
    assert!(audit_has(&audit, "unlock", |e| e["ok"] == false
        && e["error"].as_str().unwrap().contains("too many")));
    assert!(audit_has(&audit, "lock", |e| e["client"] == "Oriel – Tablet"));
    assert!(audit_has(&audit, "admin_password/set", |e| e["ok"] == true
        && e["client"] == "Oriel – Booth"));
    assert!(audit_has(&audit, "admin_password/set", |e| e["ok"] == true
        && e["client"] == "Oriel – Tablet"));
    assert!(audit_has(&audit, "setup/done", |e| e["detail"]["access"]
        == "operatorPcs"
        && e["ok"] == true));
    assert!(audit_has(&audit, "setup/done", |e| e["ok"] == false));
    assert!(audit_has(&audit, "settings", |e| e["detail"]["access"]
        == "users"
        && e["ok"] == true));
    assert!(audit_has(&audit, "join_code", |e| e["user"] == "admin"
        && e["client"] == "Oriel – Tablet"
        && e["ok"] == true));
    let text = audit.to_string();
    for secret in [ADMIN_PW, "new password 2", "root-password", "idn1."] {
        assert!(!text.contains(secret), "{secret} in the audit");
    }
    drop(ws);
    server.shutdown().await.unwrap();
}

pub(crate) async fn get_json_auth(addr: SocketAddr, path: &str, token: Option<&str>) -> Value {
    let r = call(addr, "GET", path, token, None).await;
    ok(&r, 200, path)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn own_site_stays_on_and_survives_a_restart() {
    let fx = fixture("site-life");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let st = get_json(addr, "/api/v1/site").await;
    let site_id = st["siteId"].clone();
    let ds = st["discoveryPort"].as_u64().unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let one = machine(&fx, ds, "BOX-1");
    one.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&one, "joins", |s| matches!(s, TrustState::Enrolled { .. })).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while get_json(addr, "/api/v1/site/devices").await[0]["health"] != "online" {
        assert!(Instant::now() < deadline, "BOX-1 online");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Every server is in a site: its own Site Manager can't be turned off while it isn't in
    // another server's site (joining one turns it off: see `keys`).
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": false, "joinMode": "code_or_approval", "access": "open"})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("joins another server's site"),
        "{}",
        r.json()
    );
    let st = get_json(addr, "/api/v1/site").await;
    assert_eq!(
        (st["enabled"].clone(), st["running"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(
        st["membership"],
        json!({"state": "none", "connected": false})
    );
    // The join mode changes as before.
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "approval", "access": "open"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "join mode")["joinMode"], "approval");
    let devs = get_json(addr, "/api/v1/site/devices").await;
    assert_eq!(devs[0]["fingerprint"], one.fingerprint(), "{devs}");
    // Seen by the site before the restart (what the restart must keep): the Site Manager's
    // "online" can lag the join on a busy machine.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let devs = get_json(addr, "/api/v1/site/devices").await;
        if devs[0]["lastSeen"].is_string() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never seen online: {devs}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop(one);
    server.shutdown().await.unwrap();

    // A restart keeps the site, its join mode and the designation.
    let server = start_site(&fx, true).await;
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_eq!(st["running"], true);
    assert_eq!(st["siteId"], site_id);
    assert_eq!(st["joinMode"], "approval");
    let devs = get_json(server.addr, "/api/v1/site/devices").await;
    assert_eq!(devs[0]["health"], "offline", "{devs}");
    assert!(devs[0]["lastSeen"].is_string(), "{devs}");
    server.shutdown().await.unwrap();

    // Not designated: off on the command line.
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        mdns: false,
        site: SiteConfig::off(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .unwrap();
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_eq!(st["running"], false);
    assert!(
        st["error"].as_str().unwrap().contains("command line"),
        "{st}"
    );
    server.shutdown().await.unwrap();
}

/// The code's 10 minutes: run with `--ignored` (it waits them out).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "waits 10 minutes for a join code to expire"]
async fn join_code_expires_after_ten_minutes() {
    let fx = fixture("site-expiry");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    // Connected only shortly before: a client that reads nothing for long is let go of.
    tokio::time::sleep(Duration::from_secs(580)).await;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;
    let mut expired = None;
    while expired.is_none() {
        let m = ws.next_any().await;
        if m["type"] == "siteEvent" && m["event"]["name"] == "join_code_expired" {
            expired = Some(m["event"].clone());
        }
    }
    assert_eq!(expired.unwrap()["codeId"], code["id"]);
    let late = machine(&fx, ds, "LATE");
    late.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&late, "expired code", |s| {
        matches!(s, TrustState::CodeExpired)
    })
    .await;
    server.shutdown().await.unwrap();
}

/// Backing up a collection (its Vesper package) and importing a package are an operator's by
/// default; the site's admin may make either admin-only (`PUT /codex/package-settings`,
/// audited). A viewer may do neither.
#[tokio::test]
async fn package_rules_default_to_operators_and_the_admin_chooses() {
    let fx = fixture("site-package-roles");
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let a = Some(a.as_str());
    for (name, role) in [("root", "admin"), ("alice", "operator"), ("vic", "viewer")] {
        ok(
            &call(
                addr,
                "PUT",
                &format!("/api/v1/site/users/{name}"),
                a,
                Some(json!({"role": role, "password": format!("{name}-password")})),
            )
            .await,
            200,
            "add user",
        );
    }
    // Set up as "users": a signed-in session has the user's own role, a PC nobody signed in
    // on is a viewer.
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/setup",
            a,
            Some(json!({"access": "users"})),
        )
        .await,
        200,
        "users",
    );
    let signed_in = async |user: &str| {
        let t = pair(&server, user).await;
        let s = ok(
            &call(
                addr,
                "POST",
                "/api/v1/site/session",
                Some(&t),
                Some(json!({"user": user, "password": format!("{user}-password")})),
            )
            .await,
            200,
            "sign in",
        );
        format!("{t}#{}", s["session"].as_str().unwrap())
    };
    let root = signed_in("root").await;
    let alice = signed_in("alice").await;
    let vic = signed_in("vic").await;
    // Not a package: a caller allowed gets past the role check to the file's own refusal.
    let upload = |t: String| async move {
        call(
            addr,
            "POST",
            "/api/v1/codex/package-imports",
            Some(&t),
            Some(json!({"not": "a zip"})),
        )
        .await
    };
    let apply = |t: String| async move {
        call(
            addr,
            "POST",
            "/api/v1/codex/package-imports/nope/apply",
            Some(&t),
            Some(json!({})),
        )
        .await
    };
    let backup = |t: String| async move {
        call(
            addr,
            "POST",
            "/api/v1/codex/packages",
            Some(&t),
            Some(json!({})),
        )
        .await
    };
    let settings = |t: String, body: Value| async move {
        call(
            addr,
            "PUT",
            "/api/v1/codex/package-settings",
            Some(&t),
            Some(body),
        )
        .await
    };

    // The defaults, readable by anyone paired (a viewer too).
    let s = ok(
        &call(
            addr,
            "GET",
            "/api/v1/codex/package-settings",
            Some(&vic),
            None,
        )
        .await,
        200,
        "settings",
    );
    assert_eq!(s, json!({"backup": "operator", "import": "operator"}));
    // Operators by default: both pass the role check; a viewer neither.
    let r = upload(alice.clone()).await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    ok(&backup(alice.clone()).await, 201, "an operator backs up");
    for r in [
        upload(vic.clone()).await,
        apply(vic.clone()).await,
        backup(vic.clone()).await,
    ] {
        assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    }
    // An import refusal names the role needed (Send to shows it); `media/have` is the
    // import's too.
    let r = upload(vic.clone()).await;
    let msg = r.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(
        msg.contains("needs the operator role") && msg.contains("viewer"),
        "{msg}"
    );
    let have = call(
        addr,
        "POST",
        "/api/v1/codex/media/have",
        Some(&vic),
        Some(json!({"sha256s": []})),
    )
    .await;
    assert_eq!(have.status, 403, "{}", String::from_utf8_lossy(&have.body));

    // Only the admin changes them; a viewer as the least role is refused.
    let both_admin = json!({"backup": "admin", "import": "admin"});
    assert_eq!(
        settings(alice.clone(), both_admin.clone()).await.status,
        403
    );
    assert_eq!(settings(vic.clone(), both_admin.clone()).await.status, 403);
    let r = settings(root.clone(), json!({"import": "viewer"})).await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["error"]["field"], "import");
    let s = ok(
        &settings(root.clone(), both_admin.clone()).await,
        200,
        "set",
    );
    assert_eq!(s, both_admin);
    let s = ok(
        &call(
            addr,
            "GET",
            "/api/v1/codex/package-settings",
            Some(&alice),
            None,
        )
        .await,
        200,
        "settings again",
    );
    assert_eq!(s, both_admin);
    assert!(
        fx.dir.join("codex/package-settings.json").is_file(),
        "kept on the Codex box"
    );

    // Admin only now: the operator is refused, the admin allowed.
    for r in [
        upload(alice.clone()).await,
        apply(alice.clone()).await,
        backup(alice.clone()).await,
    ] {
        assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    }
    let r = upload(root.clone()).await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    ok(&backup(root.clone()).await, 201, "the admin backs up");

    // One of them back to operators: the other stays the admin's.
    ok(
        &settings(root.clone(), json!({"backup": "operator"})).await,
        200,
        "backup to operators",
    );
    ok(
        &backup(alice.clone()).await,
        201,
        "an operator backs up again",
    );
    assert_eq!(upload(alice.clone()).await.status, 403);

    // Changes and refusals are audited.
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit?n=500", Some(&root), None).await,
        200,
        "audit",
    );
    assert!(audit_has(&audit, "codex.packageSettings", |e| e["user"]
        == "root"
        && e["ok"] == true
        && e["detail"]["import"] == "admin"));
    assert!(audit_has(&audit, "codex.packageSettings", |e| e["user"]
        == "alice"
        && e["ok"] == false));
    assert!(audit_has(&audit, "codex.package", |e| e["user"] == "alice"
        && e["ok"] == false));
    assert!(audit_has(&audit, "codex.packageUpload", |e| e["user"]
        == "alice"
        && e["ok"] == false));
    assert!(audit_has(&audit, "codex.package", |e| e["user"] == "alice"
        && e["ok"] == true));
    server.shutdown().await.unwrap();
}
