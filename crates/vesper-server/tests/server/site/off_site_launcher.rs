//! A PC joins off site with an off-site join token through its Vesper Launcher (the real
//! Launcher, a state folder of its own, on loopback: the token's addresses with the server's
//! own put first, as `off_site_join` does). **The token only lets it ask**: the PC is listed in
//! Vesper Site Manager ▸ Devices as asking to join (the token's name, no check code), and it is no machine of
//! the site (no link, no proxy, nothing reachable) until a person approves it, looked at past
//! IDN's next askings. Approved, it joins the site's link and its Launcher is paired at once with
//! the role chosen (no second approval): an ordinary linked PC (its keys, the Vesper API over its
//! link). Over its link before that hand-over a machine admitted with such a token reaches the
//! pairing routes only (a bare one can't even open the Vesper API's service). A denied PC, one
//! whose token is taken back while it asks, and one nobody answers in time each stop at once
//! with a plain message, keeping nothing. A used token and a token taken back before use are
//! refused in plain words; a pairing code with the token is refused. The token's bytes are in no
//! file of the Launcher's folder.
//!
//! A real join from another network (the public address, a router) can't be run here.

use super::off_site_join::{
    asking_list, asking_node, files_holding, on_link, token_entry, until_enrolled, until_link,
};
use super::*;
use vesper_launcher::{Config, Launcher};
use vesper_link_client::{lan_first, lan_urls};

const OFFSITE: &str = "/api/v1/site/off-site-joins";
const RA: &str = "/api/v1/site/remote-access";
const PUBLIC: &str = "idn://site-a.example.invalid:29206";

/// A Vesper Launcher with its state under `dir`, named `name`, managing no product.
fn launcher(dir: &Path, name: &str) -> Arc<Launcher> {
    let cfg: Config = serde_json::from_value(json!({
        "stateDir": dir.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "keys": [],
        "roles": [],
        "machineName": name,
        "uiDir": dir.join("ui"),
        "products": [],
    }))
    .unwrap();
    Launcher::open(cfg).unwrap()
}

/// `http://127.0.0.1:PORT` as an address.
fn addr_of(url: &str) -> SocketAddr {
    url.trim_start_matches("http://")
        .trim_end_matches('/')
        .parse()
        .unwrap_or_else(|e| panic!("{url}: {e}"))
}

/// A site with a public address and its link up: the link's HTTP port.
async fn site_with_remote_access(addr: SocketAddr) -> u16 {
    let r = call(addr, "PUT", RA, None, Some(json!({"publicUrls": [PUBLIC]}))).await;
    ok(&r, 200, "a public address");
    let ra = until_link(addr, |s| s["publicUrls"] == json!([PUBLIC])).await;
    ra["status"]["httpPort"].as_u64().unwrap() as u16
}

/// A new off-site join token named `name`: its id, the token as made, and as joined with
/// here (the server's loopback address first).
async fn token(addr: SocketAddr, http_port: u16, name: &str) -> (String, String, String) {
    let made = ok(
        &call(addr, "POST", OFFSITE, None, Some(json!({"name": name}))).await,
        201,
        "an off-site join token",
    );
    let raw = made["token"].as_str().unwrap().to_string();
    let joined = lan_first(&raw, &lan_urls("127.0.0.1", http_port, 0)).unwrap();
    (
        made["join"]["id"].as_str().unwrap().to_string(),
        raw,
        joined,
    )
}

/// The files of `dir` holding the token `raw` in any form: its text, its text after the
/// prefix, its secret's bytes.
fn token_in(dir: &Path, raw: &str) -> Vec<String> {
    let secret = idn_link::token::Token::decode(raw).unwrap().secret;
    let mut held = files_holding(dir, raw.as_bytes());
    held.extend(files_holding(
        dir,
        raw.trim_start_matches("IDNJ1-").as_bytes(),
    ));
    held.extend(files_holding(dir, &secret));
    held
}

/// The setup's join state as the Launcher's API shows it.
fn join_json(l: &Launcher) -> Value {
    serde_json::to_value(l.setup_view().join).unwrap()
}

/// Asks to join with `joined` through `l`: the state then (asking, off site, no check code).
async fn ask(l: &Arc<Launcher>, joined: &str) -> Value {
    let st = match l.join(joined, None, None).await {
        Ok(s) => serde_json::to_value(s).unwrap(),
        Err(e) => panic!("the off-site join: {e}"),
    };
    assert_eq!(st["state"], "waiting", "{st}");
    assert_eq!(st["offSite"], true, "{st}");
    assert_eq!(st["asking"], true, "{st}");
    assert!(
        st.get("checkCode").is_none(),
        "no check code while asking: {st}"
    );
    st
}

/// The request of the machine asking with token `id` in Vesper Site Manager ▸ Devices: its `j<n>` and the
/// machine's fingerprint (the token's `usedBy`).
async fn asking_of(addr: SocketAddr, id: &str, name: &str) -> (String, String) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let j = token_entry(addr, id).await;
        if j["state"] == "asking"
            && let Some(p) = asking_list(addr)
                .await
                .into_iter()
                .find(|p| p["offSiteJoin"] == name)
        {
            return (
                p["id"].as_str().unwrap().to_string(),
                j["usedBy"].as_str().unwrap().to_string(),
            );
        }
        assert!(Instant::now() < deadline, "not asking in Pairings: {j}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Waits until `l` is paired and its link opens the Vesper API: the proxy's address.
async fn until_paired(l: &Arc<Launcher>) -> String {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        l.link_look().await;
        if l.site().is_some()
            && let Some(p) = l.link_view().proxy
        {
            return p;
        }
        assert!(
            Instant::now() < deadline,
            "not paired: {} / {:?}",
            join_json(l),
            l.link_view()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Waits until `l`'s join ended with a problem holding `words`; nothing of the link kept in
/// `dir`.
async fn until_stopped(l: &Arc<Launcher>, dir: &Path, words: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let j = join_json(l);
        if j["state"] == "notJoined" {
            let p = j["problem"].as_str().unwrap_or("");
            assert!(p.contains(words), "{j}");
            break;
        }
        assert!(Instant::now() < deadline, "not stopped: {j}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // Its Node's folder goes as it leaves (on a thread of its own).
    let deadline = Instant::now() + Duration::from_secs(10);
    while dir.join("state/link-node").exists() {
        assert!(Instant::now() < deadline, "the link's folder stays");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(l.off_site_proxy().is_none());
    assert!(l.site().is_none());
    join_json(l)
}

/// The asking PC `l` is nothing of the site: no link, no proxy, still asking.
fn asks_only(l: &Launcher) {
    assert!(l.off_site_proxy().is_none(), "a proxy before approval");
    assert!(l.link_view().proxy.is_none(), "a link before approval");
    assert!(l.site().is_none(), "keys before approval");
    let j = join_json(l);
    assert_eq!(j["asking"], true, "{j}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_off_site_pc_joins_only_once_a_person_approves_it() {
    let fx = fixture("off-site-launcher");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let http_port = site_with_remote_access(addr).await;
    let (tid, raw, joined) = token(addr, http_port, "Youth Room PC").await;

    // A pairing code with the token: refused before anything is sent.
    let dir_x = fx.dir.join("pc-x");
    let lx = launcher(&dir_x, "Coded PC");
    let e = lx
        .join(&joined, Some(server.pairing_code()), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("a pairing code can't be used"), "{e}");
    assert!(!dir_x.join("state/link-node").exists(), "nothing kept");
    assert_eq!(
        token_entry(addr, &tid).await["state"],
        "waiting",
        "the token unused"
    );

    // Asking: listed with the token's name, no check code, no Launcher id yet.
    let dir = fx.dir.join("pc-a");
    let l = launcher(&dir, "Youth Room PC");
    ask(&l, &joined).await;
    let (jid, fp) = asking_of(addr, &tid, "Youth Room PC").await;
    let req = asking_list(addr)
        .await
        .into_iter()
        .find(|p| p["id"] == jid.as_str())
        .unwrap();
    assert!(
        req.get("checkCode").is_none() && req.get("launcher").is_none(),
        "{req}"
    );

    // Not on the site, past IDN's next askings (it asks every 10 s): no link machine, not in
    // Devices, no certificate; the Launcher has no link, no proxy, no keys.
    let node_dir = dir.join("state/link-node");
    assert!(
        node_dir.join("off-site-join").exists(),
        "the mark while it asks"
    );
    let until = Instant::now() + Duration::from_secs(14);
    while Instant::now() < until {
        assert!(!on_link(&server, &fp), "joined before anyone approved it");
        let devices = get_json_auth(addr, "/api/v1/site/devices", None).await;
        assert!(
            !devices
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["fingerprint"] == fp.as_str()),
            "in Devices before approval: {devices}"
        );
        l.link_look().await;
        asks_only(&l);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    assert!(
        !pcs.as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == l.machine_id()),
        "a PC row before approval: {pcs}"
    );
    let held = token_in(&dir, &raw);
    assert!(held.is_empty(), "the token in: {held:?}");

    // Approved once, with a role: it joins, and its Launcher is paired at once.
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/approve"),
        None,
        Some(json!({"role": "operator"})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let proxy = until_paired(&l).await;
    let site = l.site().unwrap();
    assert!(site.via_link, "joined off site");
    assert_eq!(
        site.role,
        Some(protocol::PcRole::Operator),
        "the role chosen"
    );
    assert_eq!(
        site.server, proxy,
        "the server is reached through the proxy"
    );
    assert!(site.link_token.is_none(), "no second enrolment token");
    assert!(l.off_site_proxy().is_none());
    let api = addr_of(&proxy);
    let oriel = site.app_keys[&protocol::PcApp::Oriel].token.clone();
    ok(
        &call(api, "GET", "/api/v1/state", Some(&oriel), None).await,
        200,
        "the Vesper API over the PC's link with its Oriel key",
    );
    ok(
        &call(api, "GET", "/api/v1/server", Some(&oriel), None).await,
        200,
        "the server over the PC's link",
    );
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    assert!(
        pcs.as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == l.machine_id()),
        "{pcs}"
    );
    let left = get_json_auth(addr, "/api/v1/site/pairings", None).await;
    assert!(
        !left
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == jid.as_str() || p["launcher"] == l.machine_id()),
        "no second approval asked: {left}"
    );
    assert!(
        !node_dir.join("off-site-join").exists(),
        "the mark goes once paired"
    );
    assert_eq!(token_entry(addr, &tid).await["state"], "used");
    let held = token_in(&dir, &raw);
    assert!(held.is_empty(), "the token in: {held:?}");

    // The used token: refused in plain words, nothing kept.
    let dir_b = fx.dir.join("pc-b");
    let lb = launcher(&dir_b, "Second PC");
    let e = lb.join(&joined, None, None).await.unwrap_err().to_string();
    assert!(e.contains("used already"), "{e}");
    assert!(!dir_b.join("state/link-node").exists(), "nothing kept");
    assert!(token_in(&dir_b, &raw).is_empty());
    assert!(lb.site().is_none());

    // A token taken back before use: refused too.
    let (tid_c, raw_c, joined_c) = token(addr, http_port, "Taken back").await;
    let r = call(addr, "DELETE", &format!("{OFFSITE}/{tid_c}"), None, None).await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let dir_c = fx.dir.join("pc-c");
    let lc = launcher(&dir_c, "Third PC");
    let e = lc
        .join(&joined_c, None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("taken back"), "{e}");
    assert!(!dir_c.join("state/link-node").exists(), "nothing kept");
    assert!(token_in(&dir_c, &raw_c).is_empty());

    // Not a whole token: refused before anything is sent.
    let e = lc
        .join(&joined_c[..joined_c.len() - 12], None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        e.starts_with("That isn't a whole off-site join token"),
        "{e}"
    );

    // A bare machine admitted with a token: the pairing service opens, IDN refuses it the
    // Vesper API's service by its tag.
    let (_, _, bare_token) = token(addr, http_port, "Bare machine").await;
    let bare = asking_node(fx.dir.join("bare-node"), bare_token).await;
    let jb = loop {
        if let Some(p) = asking_list(addr)
            .await
            .into_iter()
            .find(|p| p["offSiteJoin"] == "Bare machine")
        {
            break p["id"].as_str().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jb}/approve"),
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    until_enrolled(&bare).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    let svc = loop {
        match bare.open(protocol::LINK_PAIRING_SERVICE).await {
            Ok(s) => break s,
            Err(e) => assert!(Instant::now() < deadline, "the pairing service opens: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    drop(svc);
    match bare.open(protocol::LINK_API_SERVICE).await {
        Ok(_) => panic!("the Vesper API's link service is refused to a machine admitted by token"),
        Err(e) => eprintln!("the Vesper API's service, refused: {e}"),
    }
    drop(bare);

    drop((l, lb, lc, lx));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_off_site_pc_refused_stops_at_once_and_keeps_nothing() {
    let fx = fixture("off-site-launcher-refused");
    let site = SiteConfig {
        offsite_ask_life: Duration::from_secs(25),
        ..SiteConfig::loopback()
    };
    let server = start_with(&fx, true, site).await;
    let addr = server.addr;
    let http_port = site_with_remote_access(addr).await;

    // Denied: it stops asking at once, says why plainly, keeps nothing, never joined.
    let (tid, raw, joined) = token(addr, http_port, "Unknown PC").await;
    let dir = fx.dir.join("pc-denied");
    let l = launcher(&dir, "Unknown PC");
    ask(&l, &joined).await;
    let (jid, fp) = asking_of(addr, &tid, "Unknown PC").await;
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/pairings/{jid}/deny"),
        None,
        Some(json!({"reason": "not one of ours"})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let j = until_stopped(&l, &dir, "didn't let this PC join").await;
    assert!(
        j["problem"].as_str().unwrap().contains("Off-site join"),
        "{j}"
    );
    assert!(!on_link(&server, &fp), "denied: never on the site");
    assert!(token_in(&dir, &raw).is_empty());
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    assert!(
        !pcs.as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == l.machine_id()),
        "{pcs}"
    );

    // Its token taken back while it asks: the same.
    let (tid, _, joined) = token(addr, http_port, "Withdrawn PC").await;
    let dir_w = fx.dir.join("pc-withdrawn");
    let lw = launcher(&dir_w, "Withdrawn PC");
    ask(&lw, &joined).await;
    let (_, fp) = asking_of(addr, &tid, "Withdrawn PC").await;
    let r = call(addr, "DELETE", &format!("{OFFSITE}/{tid}"), None, None).await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    until_stopped(&lw, &dir_w, "didn't let this PC join").await;
    assert!(!on_link(&server, &fp));

    // Nobody answered within the site's time for it (25 s here): refused, the same.
    let (tid, _, joined) = token(addr, http_port, "Late PC").await;
    let dir_t = fx.dir.join("pc-late");
    let lt = launcher(&dir_t, "Late PC");
    ask(&lt, &joined).await;
    let (_, fp) = asking_of(addr, &tid, "Late PC").await;
    until_stopped(&lt, &dir_t, "didn't let this PC join").await;
    assert!(!on_link(&server, &fp), "ran out: never on the site");
    assert_eq!(token_entry(addr, &tid).await["state"], "refused");

    // Cancelled while it asks: it stops asking, keeps nothing; the request is refused when it
    // runs out, never admitting a machine that went.
    let (tid, raw, joined) = token(addr, http_port, "Cancelled PC").await;
    let dir_c = fx.dir.join("pc-cancelled");
    let lc = launcher(&dir_c, "Cancelled PC");
    ask(&lc, &joined).await;
    asking_of(addr, &tid, "Cancelled PC").await;
    lc.cancel_join();
    let deadline = Instant::now() + Duration::from_secs(10);
    while dir_c.join("state/link-node").exists() {
        assert!(
            Instant::now() < deadline,
            "the link's folder stays after Cancel"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(join_json(&lc)["state"], "notJoined");
    assert!(token_in(&dir_c, &raw).is_empty());

    drop((l, lw, lt, lc));
    server.shutdown().await.unwrap();
}
