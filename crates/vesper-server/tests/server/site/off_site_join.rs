//! Off-site first join (`/api/v1/site/off-site-joins`): an admin makes an IDN join token
//! (`IDNJ1-…`) with which a machine outside the site's network asks to join. Refused without a
//! public address for remote access; shown once (never in the list, the audit or a file of the
//! data folder in plain); its life checked; admins only (an operator PC refused); an unused one
//! taken back.
//!
//! **Security: a machine never joins before a person approves it.** The token is always IDN's
//! kind that waits (never a plain one: checked on IDN's own record); a machine asking with it
//! (a hosted IDN Node, loopback: the token's addresses with the server's own put first) is in
//! Vesper Site Manager ▸ Devices as `j<n>` from IDN's `join_waiting` event and is no machine of the site,
//! asked again by IDN past its 10 s, until it is approved (it then joins: `join_waiting_ended`
//! admitted, the token used, not taken back). Denied, its token taken back while it asks, or
//! unanswered within the site's `offsite_ask_life`, it is refused and stays out.
//!
//! A real off-site join (another network, the public address) can't be run here.

use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use vesper_link_client::node::LinkNode;
use vesper_link_client::{lan_first, lan_urls};

const PATH: &str = "/api/v1/site/off-site-joins";
const RA: &str = "/api/v1/site/remote-access";

/// Every file under `dir` holding `needle` in plain.
pub(super) fn files_holding(dir: &Path, needle: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(b) = std::fs::read(&p)
                && b.windows(needle.len()).any(|w| w == needle)
            {
                out.push(p.display().to_string());
            }
        }
    }
    out
}

/// The remote access status once the link runs and `want` holds.
pub(super) async fn until_link(addr: SocketAddr, want: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // 503 while the Site Manager starts again with the new public addresses.
        let r = call(addr, "GET", RA, None, None).await;
        let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        if r.status == 200 && v["status"]["running"] == true && want(&v["status"]) {
            return v;
        }
        assert!(Instant::now() < deadline, "the link didn't restart: {v}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_off_site_machine_only_asks_and_joins_once_a_person_approves_it() {
    let fx = fixture("off-site-join");
    let server = start_site(&fx, true).await;
    let addr = server.addr;

    // No public address yet: refused, plainly.
    let r = call(
        addr,
        "POST",
        PATH,
        None,
        Some(json!({"name": "Youth Room PC"})),
    )
    .await;
    let e = ok(&r, 409, "no public address");
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("Set up remote access first"),
        "{e}"
    );

    // A public address for the link.
    let r = call(
        addr,
        "PUT",
        RA,
        None,
        Some(json!({"publicUrls": ["idn://site-a.example.invalid:29206"]})),
    )
    .await;
    ok(&r, 200, "a public address");
    let ra = until_link(addr, |s| {
        s["publicUrls"] == json!(["idn://site-a.example.invalid:29206"])
    })
    .await;
    let http_port = ra["status"]["httpPort"].as_u64().unwrap() as u16;

    // Its life is checked.
    for hours in [0, 169] {
        let r = call(addr, "POST", PATH, None, Some(json!({"hours": hours}))).await;
        let e = ok(&r, 400, "a life out of range");
        assert_eq!(e["error"]["field"], "hours", "{e}");
    }

    // Made: the token this once, its end 2 hours on.
    let r = call(
        addr,
        "POST",
        PATH,
        None,
        Some(json!({"name": "Youth Room PC", "hours": 2})),
    )
    .await;
    let made = ok(&r, 201, "an off-site join token");
    let token = made["token"].as_str().expect("the token").to_string();
    assert!(token.starts_with("IDNJ1-"), "{made}");
    assert!(
        made["qrSvg"].as_str().unwrap_or("").starts_with("<svg"),
        "its QR code: {made}"
    );
    let join = &made["join"];
    let id = join["id"].as_str().unwrap().to_string();
    assert_eq!(join["state"], "waiting", "{made}");
    assert_eq!(join["name"], "Youth Room PC", "{made}");
    let life = chrono::DateTime::parse_from_rfc3339(join["expiresAt"].as_str().unwrap()).unwrap()
        - chrono::DateTime::parse_from_rfc3339(join["createdAt"].as_str().unwrap()).unwrap();
    assert!(
        (7100..=7300).contains(&life.num_seconds()),
        "2 hours: {made}"
    );

    // Listed without the token; nowhere in the audit or a file in plain.
    let r = call(addr, "GET", PATH, None, None).await;
    let list = ok(&r, 200, "the list");
    assert!(!String::from_utf8_lossy(&r.body).contains(&token));
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .any(|j| j["id"] == id.as_str() && j["state"] == "waiting"),
        "{list}"
    );
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=50", None)
        .await
        .to_string();
    assert!(audit.contains("offSiteJoinMade"), "{audit}");
    assert!(!audit.contains(&token), "the token in the audit: {audit}");
    let secret = token.trim_start_matches("IDNJ1-");
    let held = files_holding(&fx.dir, secret.as_bytes());
    assert!(held.is_empty(), "the token in plain in: {held:?}");

    // Every off-site token is IDN's kind that waits: never a plain one on this route.
    assert_all_wait(&server);

    // Taken back while unused: no longer waiting.
    let r = call(addr, "DELETE", &format!("{PATH}/{id}"), None, None).await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let list = get_json_auth(addr, PATH, None).await;
    assert!(
        !list
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["id"] == id.as_str() && j["state"] == "waiting"),
        "{list}"
    );

    // Another, asked with (on loopback: the server's address put first).
    let mut ws = Client::connect(addr, "protocolVersion=1").await;
    let made = ok(
        &call(
            addr,
            "POST",
            PATH,
            None,
            Some(json!({"name": "Youth Room PC"})),
        )
        .await,
        201,
        "another",
    );
    let id = made["join"]["id"].as_str().unwrap().to_string();
    assert!(made["join"]["expiresAt"].as_str().is_some(), "{made}");
    assert_all_wait(&server);
    let token = loopback(made["token"].as_str().unwrap(), http_port);
    let node = asking_node(fx.dir.join("off-site-node"), token).await;

    // Asking: in Vesper Site Manager ▸ Devices (told by IDN's event), the token "asking", the machine not on
    // the site at all, past IDN's next askings.
    let ev = site_event(&mut ws, "join_waiting").await;
    let jid = ev["detail"]["pairing"]
        .as_str()
        .expect("its pairing id")
        .to_string();
    assert!(jid.starts_with('j'), "{ev}");
    assert_eq!(ev["detail"]["token"], id.as_str(), "{ev}");
    let fp = ev["fingerprint"].as_str().expect("the machine").to_string();
    let req = asking_request(addr, &jid).await;
    assert_eq!(req["askingToJoin"], true, "{req}");
    assert_eq!(req["offSiteJoin"], "Youth Room PC", "{req}");
    assert!(
        req.get("launcher").is_none() && req.get("checkCode").is_none(),
        "{req}"
    );
    let j = token_entry(addr, &id).await;
    assert_eq!(j["state"], "asking", "{j}");
    assert_eq!(j["usedBy"], fp.as_str(), "{j}");
    never_joins(&server, addr, &node, &fp, Duration::from_secs(14)).await;

    // Approved: IDN admits it and it joins (by itself, at its next asking).
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/approve"),
        None,
        Some(json!({"role": "operator"})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let ended = site_event(&mut ws, "join_waiting_ended").await;
    assert_eq!(ended["detail"]["admitted"], true, "{ended}");
    until_enrolled(&node).await;
    assert!(
        on_link(&server, &fp),
        "admitted: a machine of the site's link"
    );
    let used = token_entry(addr, &id).await;
    assert_eq!(used["state"], "used", "{used}");
    assert!(
        !asking_list(addr)
            .await
            .iter()
            .any(|p| p["id"] == jid.as_str()),
        "answered: no longer listed"
    );
    // Approving it again: it was answered.
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/approve"),
        None,
        Some(json!({})),
    )
    .await;
    ok(&r, 404, "approved already");
    let r = call(addr, "DELETE", &format!("{PATH}/{id}"), None, None).await;
    assert_eq!(
        r.status,
        409,
        "a used token: {}",
        String::from_utf8_lossy(&r.body)
    );
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=100", None).await;
    assert!(
        audit_has(&audit, "pairing/approve", |e| e["detail"]["id"]
            == jid.as_str()
            && e["detail"]["offSiteJoin"] == "Youth Room PC"),
        "{audit}"
    );
    drop(node);

    // Denied: refused, it stops asking and stays out.
    let made = ok(
        &call(
            addr,
            "POST",
            PATH,
            None,
            Some(json!({"name": "Unknown PC"})),
        )
        .await,
        201,
        "a third",
    );
    let id = made["join"]["id"].as_str().unwrap().to_string();
    let node = asking_node(
        fx.dir.join("denied-node"),
        loopback(made["token"].as_str().unwrap(), http_port),
    )
    .await;
    let ev = site_event(&mut ws, "join_waiting").await;
    let jid = ev["detail"]["pairing"].as_str().unwrap().to_string();
    let fp = ev["fingerprint"].as_str().unwrap().to_string();
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/deny"),
        None,
        Some(json!({"reason": "not one of ours"})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let ended = site_event(&mut ws, "join_waiting_ended").await;
    assert_eq!(ended["detail"]["admitted"], false, "{ended}");
    until_refused(&node).await;
    assert!(!on_link(&server, &fp), "refused: never on the site");
    assert_eq!(token_entry(addr, &id).await["state"], "refused");
    let r = call(addr, "DELETE", &format!("{PATH}/{id}"), None, None).await;
    ok(&r, 409, "refused already");
    drop(node);

    // Its token taken back while it asks: refused too.
    let made = ok(
        &call(addr, "POST", PATH, None, Some(json!({}))).await,
        201,
        "a fourth",
    );
    let id = made["join"]["id"].as_str().unwrap().to_string();
    let node = asking_node(
        fx.dir.join("withdrawn-node"),
        loopback(made["token"].as_str().unwrap(), http_port),
    )
    .await;
    let ev = site_event(&mut ws, "join_waiting").await;
    let fp = ev["fingerprint"].as_str().unwrap().to_string();
    assert_eq!(token_entry(addr, &id).await["state"], "asking");
    let r = call(addr, "DELETE", &format!("{PATH}/{id}"), None, None).await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    until_refused(&node).await;
    assert!(!on_link(&server, &fp), "taken back: never on the site");
    assert_eq!(token_entry(addr, &id).await["state"], "refused");
    assert!(
        !asking_list(addr)
            .await
            .iter()
            .any(|p| p["offSiteJoin"] == id.as_str()),
        "no longer listed"
    );
    drop(node);
    assert_all_wait(&server);
    server.shutdown().await.unwrap();
}

/// Unanswered within the site's `offsite_ask_life`: refused (`key_request_cancelled`), never
/// on the site.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unanswered_off_site_request_is_refused_when_it_runs_out() {
    let fx = fixture("off-site-join-expiry");
    let site = SiteConfig {
        offsite_ask_life: Duration::from_secs(4),
        ..SiteConfig::loopback()
    };
    let server = start_with(&fx, true, site).await;
    let addr = server.addr;
    let http_port = public_link(addr).await;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;
    let made = ok(
        &call(addr, "POST", PATH, None, Some(json!({"name": "Late PC"}))).await,
        201,
        "a token",
    );
    let id = made["join"]["id"].as_str().unwrap().to_string();
    let node = asking_node(
        fx.dir.join("late-node"),
        loopback(made["token"].as_str().unwrap(), http_port),
    )
    .await;
    let ev = site_event(&mut ws, "join_waiting").await;
    let jid = ev["detail"]["pairing"].as_str().unwrap().to_string();
    let fp = ev["fingerprint"].as_str().unwrap().to_string();
    let gone = site_event(&mut ws, "key_request_cancelled").await;
    assert_eq!(gone["detail"]["pairing"], jid.as_str(), "{gone}");
    until_refused(&node).await;
    assert!(!on_link(&server, &fp), "ran out: never on the site");
    assert_eq!(token_entry(addr, &id).await["state"], "refused");
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/approve"),
        None,
        Some(json!({})),
    )
    .await;
    ok(&r, 404, "ran out: can't be approved any more");
    drop(node);
    server.shutdown().await.unwrap();
}

/// A public address for the link, set, and the link up: its HTTP port.
pub(super) async fn public_link(addr: SocketAddr) -> u16 {
    let r = call(
        addr,
        "PUT",
        RA,
        None,
        Some(json!({"publicUrls": ["idn://site-a.example.invalid:29206"]})),
    )
    .await;
    ok(&r, 200, "a public address");
    let ra = until_link(addr, |s| {
        s["publicUrls"] == json!(["idn://site-a.example.invalid:29206"])
    })
    .await;
    ra["status"]["httpPort"].as_u64().unwrap() as u16
}

/// `token` as joined with on loopback (the server's own address first).
pub(super) fn loopback(token: &str, http_port: u16) -> String {
    lan_first(token, &lan_urls("127.0.0.1", http_port, 0)).unwrap()
}

/// Every off-site join token IDN holds is of the kind that waits: none plain (checked on
/// IDN's own records, which the API doesn't show).
pub(super) fn assert_all_wait(server: &RunningServer) {
    let h = server.shared.site.handle().expect("the Site Manager");
    let link = h.link().expect("the site's link");
    let tokens = link.tokens().expect("the tokens");
    let off: Vec<_> = tokens
        .iter()
        .filter(|t| t.tags.contains_key(protocol::LINK_OFFSITE_TAG))
        .collect();
    assert!(!off.is_empty(), "an off-site join token made");
    for t in off {
        // (IDN clears `waiting` once it admits the machine; the request it keeps, `asked`, is
        // only ever a waiting token's.)
        assert!(
            t.waiting || t.asked.is_some(),
            "a plain token on the off-site route: {} {:?}",
            t.id,
            t.asked
        );
    }
}

/// A hosted IDN Node in `state` asking to join with `token`: IDN answers that it waits.
pub(super) async fn asking_node(state: std::path::PathBuf, token: String) -> LinkNode {
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        let st = n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>((n, st))
    })
    .await
    .unwrap();
    let (node, st) = node.expect("a machine asks with the token");
    assert!(st.waiting.is_some(), "asking, not joined: {st:?}");
    assert!(!st.enrolled, "no certificate before approval: {st:?}");
    node
}

/// The off-site join `id` as listed.
pub(super) async fn token_entry(addr: SocketAddr, id: &str) -> Value {
    let list = get_json_auth(addr, PATH, None).await;
    list.as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no token {id}: {list}"))
}

/// The machines asking to join, as Vesper Site Manager ▸ Devices lists them.
pub(super) async fn asking_list(addr: SocketAddr) -> Vec<Value> {
    let list = get_json_auth(addr, "/api/v1/site/pairings", None).await;
    list.as_array()
        .unwrap()
        .iter()
        .filter(|p| p["askingToJoin"] == true)
        .cloned()
        .collect()
}

/// Request `id` in Vesper Site Manager ▸ Devices.
pub(super) async fn asking_request(addr: SocketAddr, id: &str) -> Value {
    asking_list(addr)
        .await
        .into_iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("{id} isn't asking in Pairings"))
}

/// Machine `fp` is a machine of the site's link (listed by IDN, not revoked).
pub(super) fn on_link(server: &RunningServer, fp: &str) -> bool {
    let h = server.shared.site.handle().expect("the Site Manager");
    let link = h.link().expect("the site's link");
    link.machines()
        .expect("the link's machines")
        .iter()
        .any(|m| m.fingerprint == fp && !m.revoked && !m.left)
}

/// For `wait`, looked at again and again: asking machine `fp` (its Node `node`) is no machine
/// of the site: not on the link, not in Devices, holding no certificate, still asking.
pub(super) async fn never_joins(
    server: &RunningServer,
    addr: SocketAddr,
    node: &LinkNode,
    fp: &str,
    wait: Duration,
) {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        assert!(!on_link(server, fp), "joined before anyone approved it");
        let devices = get_json_auth(addr, "/api/v1/site/devices", None).await;
        assert!(
            !devices
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["fingerprint"] == fp),
            "in Devices before anyone approved it: {devices}"
        );
        let st = node.state();
        assert!(!st.enrolled, "a certificate before approval: {st:?}");
        assert!(st.waiting.is_some(), "stopped asking: {st:?}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Waits until `node` holds the site's certificate.
pub(super) async fn until_enrolled(node: &LinkNode) {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let st = node.state();
        if st.enrolled && st.waiting.is_none() {
            return;
        }
        assert!(Instant::now() < deadline, "not admitted: {st:?}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Waits until `node` is told it was refused.
pub(super) async fn until_refused(node: &LinkNode) {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let st = node.state();
        assert!(!st.enrolled, "refused, yet enrolled: {st:?}");
        if st.waiting_error.is_some() {
            return;
        }
        assert!(Instant::now() < deadline, "not refused: {st:?}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// A real server gives the link its LAN addresses too (`SiteConfig::lan_hosts`, fixed ports):
/// those alone aren't a public address, so a token is still refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lan_addresses_alone_are_no_public_address() {
    let fx = fixture("off-site-join-lan");
    let (link_http, link_quic) = link_ports();
    let site = SiteConfig {
        link_http,
        link_quic,
        lan_hosts: vec!["192.0.2.10".to_string()],
        ..SiteConfig::loopback()
    };
    let server = start_with(&fx, true, site).await;
    let addr = server.addr;

    // The link gives machines the LAN addresses, no public one.
    let ra = until_link(addr, |s| {
        s["publicUrls"].as_array().is_some_and(|u| !u.is_empty())
    })
    .await;
    assert!(
        ra["status"]["publicUrls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u.as_str().unwrap_or("").contains("192.0.2.10")),
        "{ra}"
    );
    let r = call(
        addr,
        "POST",
        PATH,
        None,
        Some(json!({"name": "Youth Room PC"})),
    )
    .await;
    let e = ok(&r, 409, "LAN addresses only");
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("Set up remote access first"),
        "{e}"
    );

    // One address more (a VPN): nothing starts again. Another address in place of them all
    // (the router gave the machine a new one): machines are given that one, at once.
    let site = server.shared.site.clone();
    tokio::task::spawn_blocking(move || {
        let urls = || -> Vec<String> {
            let h = site.handle().expect("the site runs");
            h.link().expect("with its link").public_urls()
        };
        let before = urls();
        site.lan_hosts_now(vec!["192.0.2.10".into(), "198.51.100.4".into()]);
        assert_eq!(urls(), before, "nothing started again");
        site.lan_hosts_now(vec!["192.0.2.77".into()]);
    })
    .await
    .unwrap();
    until_link(addr, |s| {
        s["publicUrls"].as_array().is_some_and(|u| {
            !u.is_empty()
                && (u.iter()).all(|u| u.as_str().is_some_and(|u| u.contains("192.0.2.77")))
        })
    })
    .await;
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_site_joins_are_for_admins_only() {
    let fx = fixture("off-site-join-admin");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Booth laptop").await;
    operator_pcs(addr, None).await;
    for (method, path) in [
        ("GET", PATH.to_string()),
        ("POST", PATH.to_string()),
        ("DELETE", format!("{PATH}/t1")),
    ] {
        let body = (method == "POST").then(|| json!({}));
        let r = call(addr, method, &path, Some(&key), body).await;
        ok(&r, 403, &format!("an operator PC: {method} {path}"));
    }
    server.shutdown().await.unwrap();
}

/// `POST /api/v1/pair` with `body`, sent by link machine `node` over the pairing service (as
/// an off-site joined Launcher asks): the answer's status and whole text.
async fn pair_over_link(node: &LinkNode, body: Value) -> (u16, String) {
    let body = body.to_string();
    let req = format!(
        "POST /api/v1/pair HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut s = loop {
        match node.open(protocol::LINK_PAIRING_SERVICE).await {
            Ok(s) => break s,
            Err(e) => assert!(Instant::now() < deadline, "the pairing service opens: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    s.write_all(req.as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), s.read_to_end(&mut resp))
        .await
        .expect("an answer over the link")
        .unwrap();
    let text = String::from_utf8_lossy(&resp).to_string();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, text)
}

/// **Security.** An approved off-site machine whose Launcher gives the machine ID of a PC the
/// site has is not paired at once on its approval to join: that would revoke the PC's keys
/// and take its row. Its pairing waits for a person instead, marked with the PC it would
/// replace, and the PC's key keeps working. The kept approval is used up by that request.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_off_site_machine_never_takes_an_existing_pcs_place_unasked() {
    let fx = fixture("off-site-join-claims-pc");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let http_port = public_link(addr).await;

    // A PC paired on site with its Launcher.
    let held = "6d6f636b-0000-4000-8000-0000000000d1";
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Lobby PC", "launcher": held})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let key = r.json()["token"].as_str().unwrap().to_string();
    let auth = format!("Bearer {key}");
    let remote = [
        ("Host", "lobby-server.example.invalid:5555"),
        ("Authorization", auth.as_str()),
    ];
    let r = http(addr, "GET", "/api/v1/updates/packages", &remote, None).await;
    assert_eq!(r.status, 200, "the PC's Launcher key works");

    // A machine asks off site and a person approves it (to join).
    let made = ok(
        &call(addr, "POST", PATH, None, Some(json!({"name": "Visitor"}))).await,
        201,
        "an off-site join token",
    );
    let raw = made["token"].as_str().unwrap().to_string();
    let node = asking_node(fx.dir.join("visitor-node"), loopback(&raw, http_port)).await;
    let jid = loop {
        if let Some(p) = asking_list(addr)
            .await
            .into_iter()
            .find(|p| p["offSiteJoin"] == "Visitor")
        {
            break p["id"].as_str().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/approve"),
        None,
        Some(json!({"role": "admin"})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    until_enrolled(&node).await;

    // Its "Launcher" gives the PC's machine ID: it waits for a person, not paired.
    let (status, text) = pair_over_link(
        &node,
        json!({"clientName": "Lobby PC", "launcher": held, "appKeys": true}),
    )
    .await;
    assert_eq!(status, 202, "waits for a person: {text}");
    assert!(text.contains("pairingId"), "{text}");
    let r = http(addr, "GET", "/api/v1/updates/packages", &remote, None).await;
    assert_eq!(r.status, 200, "the PC's Launcher key still works");
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    let row = pcs
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == held)
        .unwrap_or_else(|| panic!("the PC's row stays: {pcs}"));
    assert_eq!(row["name"], "Lobby PC", "{row}");
    let list = get_json_auth(addr, "/api/v1/site/pairings", None).await;
    let req = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["launcher"] == held)
        .unwrap_or_else(|| panic!("listed for a person's approval: {list}"));
    assert_eq!(req["replacesPc"], "Lobby PC", "marked: {req}");
    assert_eq!(req["offSiteJoin"], "Visitor", "{req}");
    assert!(req["checkCode"].is_string(), "{req}");

    // The kept approval went with that request: a new machine ID now waits too.
    let (status, text) = pair_over_link(
        &node,
        json!({"clientName": "Visitor", "launcher": "6d6f636b-0000-4000-8000-0000000000d2"}),
    )
    .await;
    assert_eq!(status, 202, "the approval is used up: {text}");
    let list = get_json_auth(addr, "/api/v1/site/pairings", None).await;
    let fresh = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["launcher"] == "6d6f636b-0000-4000-8000-0000000000d2")
        .unwrap_or_else(|| panic!("{list}"));
    assert!(
        fresh.get("replacesPc").is_none(),
        "no PC has that ID: {fresh}"
    );

    drop(node);
    server.shutdown().await.unwrap();
}
