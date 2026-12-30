//! The site's link for PCs (`docs/REMOTE-ACCESS-PLAN.md`, R3): the link runs with remote
//! access off (the LAN's PCs use it too); a Launcher's pairing hands the PC an enrolment token
//! (an Oriel's doesn't); a Launcher-like client (`vesper-link-client`: an IDN Node hosted
//! here, joined with that token, and the local proxy) reaches the Vesper API over the link,
//! HTTP and a WebSocket, never as the server machine; the link drops (the site's Site Manager
//! restarted) and the proxy works again once IDN has linked again; removing the PC revokes
//! its machine. Over the link the PC is who its key says (its row's role: an operator's
//! setup refused there as on the LAN), and binary WebSocket frames (Cantor's meters) cross.
//! On a machine whose one IDN Node another Vesper program hosts (a server, a
//! display box: `vesper_idn_host`'s Node with the link and its local API), the Launcher-like
//! client starts no Node: it joins and carries its streams through that Node's local API. A
//! PC row that goes because its keys were revoked elsewhere revokes its machine too, and so
//! does a PC pairing again (its new token makes it a new machine). A PC's machine is named by
//! its row, through its IDN Node (the token's name is only the label it enrolls as).
//!
//! Synthetic names only; nothing goes to the internet (`SiteConfig::loopback()`).

use super::*;
use futures_util::StreamExt as _;
use vesper_link_client::local::LocalApi;
use vesper_link_client::node::LinkNode;
use vesper_link_client::proxy::Proxy;
use vesper_link_client::{lan_first, lan_urls};

const RA: &str = "/api/v1/site/remote-access";

/// Polls `f` every 200 ms for up to `secs`; panics with `what` otherwise.
async fn eventually<F, Fut>(secs: u64, what: &str, mut f: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("not within {secs} s: {what}");
}

/// The machines linked now, as the remote access status lists them.
async fn linked(addr: SocketAddr) -> Vec<Value> {
    get_json_auth(addr, RA, None).await["status"]["machines"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launchers_pc_links_and_its_apps_reach_the_api_through_the_proxy() {
    let fx = fixture("link-pcs");
    // Trusting its own machine: requests over the link still aren't that machine.
    // The link's ports fixed (as 8080 and 29206 are in a real site): the PC links to the same
    // address again after the Site Manager restarts.
    let (link_http, link_quic) = link_ports();
    let site = SiteConfig {
        link_http,
        link_quic,
        ..SiteConfig::loopback()
    };
    let server = start_with(&fx, true, site).await;
    let addr = server.addr;

    // The link runs with nothing set for remote access; no public address is given.
    let ra = get_json_auth(addr, RA, None).await;
    assert_eq!(ra["settings"]["publicUrls"], json!([]), "{ra}");
    assert_eq!(
        ra["status"]["running"], true,
        "the link runs on the LAN: {ra}"
    );
    assert_eq!(ra["status"]["publicUrls"], json!([]), "{ra}");
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;

    // An Oriel pairing: no token. A Launcher's: one.
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Laptop"})),
    )
    .await;
    assert!(ok(&r, 200, "Oriel pairs").get("linkToken").is_none());
    let machine = "6d6f636b-0000-4000-8000-0000000000b1";
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Lobby PC", "launcher": machine})),
    )
    .await;
    let got = ok(&r, 200, "a Launcher pairs");
    let token = got["linkToken"]
        .as_str()
        .unwrap_or_else(|| panic!("an enrolment token: {got}"))
        .to_string();
    assert!(token.starts_with("IDNJ1-"), "{token}");
    let oriel = got["appKeys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["app"] == "oriel")
        .unwrap()["key"]["token"]
        .as_str()
        .unwrap()
        .to_string();

    // The Launcher-like client: the server's LAN address first, a Node joined with the token.
    let token = lan_first(&token, &lan_urls("127.0.0.1", http_port, 0)).unwrap();
    let state = fx.dir.join("pc-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the PC joins the site over the link");
    let node = Arc::new(node);
    {
        let n = node.clone();
        eventually(30, "the PC's link is up", move || {
            let n = n.clone();
            async move { n.state().connected }
        })
        .await;
    }
    assert!(node.state().enrolled);
    eventually(30, "the site lists the PC's machine as linked", || async {
        let st = get_json_auth(addr, RA, None).await;
        st["status"]["machines"]
            .as_array()
            .is_some_and(|m| !m.is_empty())
    })
    .await;
    let fp = linked(addr).await[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_string();

    // The proxy: HTTP over the link.
    let proxy = Proxy::start(
        ([127, 0, 0, 1], 0).into(),
        node.opener(),
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    let paddr = proxy.addr();
    let r = http(paddr, "GET", "/api/v1/server", &[], None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let id = server.shared.auth.identity().id.to_string();
    assert!(
        String::from_utf8_lossy(&r.body).contains(&id),
        "this server answered"
    );
    let r = http(paddr, "GET", RA, &[], None).await;
    assert_eq!(r.status, 401, "never the server machine over the link");
    let r = call(paddr, "GET", "/api/v1/state", Some(&oriel), None).await;
    assert_eq!(r.status, 200, "the PC's Oriel key over the link");
    // A WebSocket through it.
    let mut ws = Client::connect(paddr, &format!("protocolVersion=1&token={oriel}")).await;
    assert!(ws.revision > 0);

    // Who the PC is over the link: its Oriel key's PC row and role, the same as on the LAN.
    // Every PC an operator: an operator's command passes, an admin's setup is refused, over
    // the link and directly alike.
    super::operator_pcs(addr, None).await;
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    let row = pcs
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == machine)
        .unwrap_or_else(|| panic!("the Launcher's PC row: {pcs}"))
        .clone();
    assert_eq!(row["role"], "operator", "{row}");
    for (to, how) in [(paddr, "over the link"), (addr, "directly")] {
        let r = call(
            to,
            "PUT",
            "/api/v1/cantor",
            Some(&oriel),
            Some(json!({"enabled": true})),
        )
        .await;
        assert_eq!(
            r.status,
            403,
            "an operator PC's setup is refused {how}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    let r = call(paddr, "GET", "/api/v1/site/pcs", Some(&oriel), None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // The site server's own setup (trusted here): Cantor on, its meters socket through the
    // proxy as the PC (an operator): binary frames cross the link.
    let r = http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    {
        use tokio_tungstenite::tungstenite::Message;
        let (mut meters, _) = tokio_tungstenite::connect_async(format!(
            "ws://{paddr}/api/v1/cantor/meters?token={oriel}"
        ))
        .await
        .expect("the meters socket through the proxy");
        let mut frames = 0;
        let until = Instant::now() + Duration::from_secs(20);
        while frames < 3 {
            assert!(Instant::now() < until, "binary meter frames over the link");
            let m = tokio::time::timeout(Duration::from_secs(10), meters.next())
                .await
                .expect("a frame within 10 s")
                .expect("the socket is open")
                .expect("a message");
            if let Message::Binary(b) = m {
                protocol::cantor::decode_meters(&b).expect("a whole meters frame");
                frames += 1;
            }
        }
    }
    let r = http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));

    // The link drops: new public addresses (a start setting of the link) restart the site's
    // Site Manager. The WebSocket over it ends; the proxy carries new connections once IDN
    // has linked again.
    let r = call(
        addr,
        "PUT",
        RA,
        None,
        Some(json!({"publicUrls": ["idn://site-a.example.invalid:29206"]})),
    )
    .await;
    ok(&r, 200, "a public address: the Site Manager restarts");
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match ws.ws.next().await {
                None
                | Some(Err(_))
                | Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .expect("the WebSocket over the dropped link ends");
    eventually(45, "the proxy reaches the API again", || {
        let oriel = oriel.clone();
        async move {
            let r = call(paddr, "GET", "/api/v1/state", Some(&oriel), None).await;
            if r.status != 200 {
                eprintln!("proxy: {} {}", r.status, String::from_utf8_lossy(&r.body));
            }
            r.status == 200
        }
    })
    .await;
    let ws = Client::connect(paddr, &format!("protocolVersion=1&token={oriel}")).await;
    assert!(ws.revision > 0, "a WebSocket after the reconnect");
    drop(ws);

    // Removing the PC revokes its machine: its link closes and stays closed.
    let r = call(
        addr,
        "DELETE",
        &format!("/api/v1/site/pcs/{machine}"),
        None,
        None,
    )
    .await;
    assert!(
        r.status < 300,
        "removed: {}",
        String::from_utf8_lossy(&r.body)
    );
    eventually(
        30,
        "the removed PC's machine is no longer linked",
        || async {
            !linked(addr)
                .await
                .iter()
                .any(|m| m["fingerprint"] == fp.as_str())
        },
    )
    .await;
    let r = http(paddr, "GET", "/api/v1/server", &[], None).await;
    assert_eq!(
        r.status,
        503,
        "no link for a removed PC: {}",
        String::from_utf8_lossy(&r.body)
    );

    drop(proxy);
    let node = Arc::try_unwrap(node).expect("the only holder");
    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}

/// A site whose link runs on fixed free loopback ports (as 8080 and 29206 are in a real
/// site), and the link's HTTP port.
async fn linked_site(fx: &Fixture) -> (RunningServer, u16) {
    let (link_http, link_quic) = link_ports();
    let site = SiteConfig {
        link_http,
        link_quic,
        ..SiteConfig::loopback()
    };
    let server = start_with(fx, true, site).await;
    let ra = get_json_auth(server.addr, RA, None).await;
    assert_eq!(ra["status"]["running"], true, "the link runs: {ra}");
    let port = ra["status"]["httpPort"].as_u64();
    let port = port.unwrap_or_else(|| panic!("the link has no port: {ra}"));
    (server, port as u16)
}

/// A Launcher's pairing as machine `machine`: the answer (its `linkToken`, keys).
async fn launcher_pairs(server: &RunningServer, machine: &str, name: &str) -> Value {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": name, "launcher": machine})),
    )
    .await;
    let got = ok(&r, 200, "a Launcher pairs").clone();
    assert!(
        got["linkToken"]
            .as_str()
            .is_some_and(|t| t.starts_with("IDNJ1-")),
        "an enrolment token: {got}"
    );
    got
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launcher_beside_a_vesper_program_links_through_the_machines_one_node() {
    let fx = fixture("link-machine-node");
    let (server, http_port) = linked_site(&fx).await;
    let addr = server.addr;
    let machine = "6d6f636b-0000-4000-8000-0000000000c1";
    let got = launcher_pairs(&server, machine, "Booth PC").await;
    let token = lan_first(
        got["linkToken"].as_str().unwrap(),
        &lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let oriel = got["appKeys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["app"] == "oriel")
        .unwrap()["key"]["token"]
        .as_str()
        .unwrap()
        .to_string();

    // The machine's one Node, as a Vesper server or display box hosts it (`vesper_idn_host`:
    // the link and the local API), here on ports and an endpoint of the test's own. It joins
    // only by token (never a site it finds on the network).
    let api_addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let node_dir = fx.dir.join("server-data").join(vesper_idn_host::STATE_DIR);
    std::fs::create_dir_all(&node_dir).unwrap();
    std::fs::write(node_dir.join("node.toml"), "auto_site = false\n").unwrap();
    let idn = vesper_idn_host::Idn {
        carrier: None,
        auto_switch: Some(false),
        link_api: Some(api_addr),
        endpoint: None,
    };
    let endpoint = std::env::temp_dir()
        .join(format!("vesper-l3-{}.sock", std::process::id()))
        .to_string_lossy()
        .into_owned();
    let nd = node_dir.clone();
    let hosted = tokio::task::spawn_blocking(move || idn.start_at(&nd, &endpoint))
        .await
        .unwrap()
        .expect("the machine's Node starts");
    assert!(hosted.link().is_some(), "the machine's Node runs the link");
    let token_file = vesper_idn_host::api_token_path(&fx.dir.join("server-data"));
    {
        let f = token_file.clone();
        eventually(20, "the Node's local API token is written", move || {
            let f = f.clone();
            async move { f.exists() }
        })
        .await;
    }

    // The Launcher-like client: no Node of its own, the machine's through its local API.
    let api = LocalApi::from_token_file(api_addr, &token_file).unwrap();
    let pc = LinkNode::machine(api, &fx.dir.join("pc-link"));
    assert!(pc.machine_api().is_some());
    let pc = Arc::new(pc);
    {
        let pc = pc.clone();
        tokio::task::spawn_blocking(move || pc.enrol(&token, Duration::from_secs(30)))
            .await
            .unwrap()
            .expect("the PC joins through the machine's Node");
    }
    // The link up, seen both through the local API and in-process.
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let p = pc.clone();
        let st = tokio::task::spawn_blocking(move || p.state())
            .await
            .unwrap();
        if st.connected {
            break;
        }
        if Instant::now() > until {
            panic!(
                "the machine's link isn't up: through the API {st:?} ({:?}); in-process {:?}; sites {:?}",
                pc.machine_api()
                    .map(|a| a.status_json().map(|v| v.to_string())),
                hosted
                    .link()
                    .map(|l| l.status().map(|s| (s.enrolled, s.connected, s.last_error))),
                hosted
                    .sites()
                    .iter()
                    .map(|r| (r.slot.clone(), r.active))
                    .collect::<Vec<_>>()
            );
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    eventually(30, "the site lists the machine as linked", || async {
        !linked(addr).await.is_empty()
    })
    .await;
    assert_eq!(
        linked(addr).await.len(),
        1,
        "one machine on the link: the machine's one Node"
    );

    // The apps through the proxy, over the machine's Node: HTTP and a WebSocket.
    let proxy = Proxy::start(
        ([127, 0, 0, 1], 0).into(),
        pc.opener(),
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    let paddr = proxy.addr();
    let r = http(paddr, "GET", "/api/v1/server", &[], None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let id = server.shared.auth.identity().id.to_string();
    assert!(String::from_utf8_lossy(&r.body).contains(&id));
    let r = http(paddr, "GET", RA, &[], None).await;
    assert_eq!(r.status, 401, "never the server machine over the link");
    let r = call(paddr, "GET", "/api/v1/state", Some(&oriel), None).await;
    assert_eq!(r.status, 200, "the PC's Oriel key over the machine's link");
    let ws = Client::connect(paddr, &format!("protocolVersion=1&token={oriel}")).await;
    assert!(ws.revision > 0, "a WebSocket over the machine's link");
    drop(ws);

    // The client stopping leaves the machine's Node (its program's) running and linked.
    drop(proxy);
    let pc = Arc::try_unwrap(pc).expect("the only holder");
    tokio::task::spawn_blocking(move || pc.stop())
        .await
        .unwrap()
        .unwrap();
    assert!(
        hosted.link().unwrap().status().unwrap().connected,
        "the machine's Node still links"
    );
    assert_eq!(linked(addr).await.len(), 1);

    tokio::task::spawn_blocking(move || hosted.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pc_row_pruned_for_its_revoked_keys_revokes_its_link_machine() {
    let fx = fixture("link-pc-pruned");
    let (server, http_port) = linked_site(&fx).await;
    let addr = server.addr;
    let machine = "6d6f636b-0000-4000-8000-0000000000d1";
    let got = launcher_pairs(&server, machine, "Office PC").await;
    let token = lan_first(
        got["linkToken"].as_str().unwrap(),
        &lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let mut keys = vec![got["clientId"].as_str().unwrap().to_string()];
    for k in got["appKeys"].as_array().unwrap() {
        keys.push(k["key"]["keyId"].as_str().unwrap().to_string());
    }

    let state = fx.dir.join("pc-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the PC joins the site over the link");
    eventually(30, "the site lists the PC's machine as linked", || async {
        !linked(addr).await.is_empty()
    })
    .await;
    let fp = linked(addr).await[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_string();

    // Every key of the row revoked in Vesper Site Manager ▸ Security: the row goes, and its machine.
    for k in &keys {
        let r = call(
            addr,
            "DELETE",
            &format!("/api/v1/site/api-keys/{k}"),
            None,
            None,
        )
        .await;
        assert!(
            r.status < 300,
            "key {k} revoked: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    assert!(
        !pcs.to_string().contains(machine),
        "the row went with its keys: {pcs}"
    );
    eventually(
        30,
        "the pruned PC's machine is no longer linked",
        || async {
            !linked(addr)
                .await
                .iter()
                .any(|m| m["fingerprint"] == fp.as_str())
        },
    )
    .await;

    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pc_pairing_again_revokes_its_link_machine_from_before() {
    let fx = fixture("link-pc-again");
    let (server, http_port) = linked_site(&fx).await;
    let addr = server.addr;
    let machine = "6d6f636b-0000-4000-8000-0000000000d2";
    let got = launcher_pairs(&server, machine, "Office PC").await;
    let token = lan_first(
        got["linkToken"].as_str().unwrap(),
        &lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let state = fx.dir.join("pc-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the PC joins the site over the link");
    eventually(30, "the site lists the PC's machine as linked", || async {
        !linked(addr).await.is_empty()
    })
    .await;
    let fp = linked(addr).await[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_string();

    // The same Launcher pairs again (reinstalled, its link state lost): one row still, a new
    // enrolment token, and the machine from before is revoked.
    let again = launcher_pairs(&server, machine, "Office PC").await;
    assert_ne!(again["linkToken"], got["linkToken"], "a new token");
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    assert_eq!(
        pcs.as_array()
            .unwrap()
            .iter()
            .filter(|p| p["id"] == machine)
            .count(),
        1,
        "one row for the machine: {pcs}"
    );
    eventually(
        30,
        "the machine from before is no longer linked",
        || async {
            !linked(addr)
                .await
                .iter()
                .any(|m| m["fingerprint"] == fp.as_str())
        },
    )
    .await;

    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}

/// Lane N1 A: one name per machine, its IDN Node's own. A Launcher's PC joins with its token
/// (whose name is only the label it enrolls as) and its Node is named after the PC's row; a
/// rename of the row renames the Node; the site's lists (devices, linked machines) show it.
/// The machine is on the link alone: the Site Manager sends its Node settings there (IDN
/// v0.4.29-Beta64+).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pcs_machine_is_named_by_its_row_through_its_node() {
    let fx = fixture("link-pc-names");
    let (server, http_port) = linked_site(&fx).await;
    let addr = server.addr;
    let machine = "6d6f636b-0000-4000-8000-0000000000e1";
    let got = launcher_pairs(&server, machine, "Vestry Laptop").await;
    let token = lan_first(
        got["linkToken"].as_str().unwrap(),
        &lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let state = fx.dir.join("pc-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the PC joins the site over the link");
    eventually(30, "the site lists the PC's machine as linked", || async {
        !linked(addr).await.is_empty()
    })
    .await;
    let fp = linked(addr).await[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_string();
    let device_name = |fp: String| async move {
        let ds = get_json_auth(addr, "/api/v1/site/devices", None).await;
        ds.as_array()
            .and_then(|ds| ds.iter().find(|d| d["fingerprint"] == fp.as_str()))
            .map(|d| d["name"].as_str().unwrap_or_default().to_string())
    };
    let linked_name = |fp: String| async move {
        linked(addr)
            .await
            .iter()
            .find(|m| m["fingerprint"] == fp.as_str())
            .map(|m| m["name"].as_str().unwrap_or_default().to_string())
    };
    // Listed among the site's devices (first by the label its token enrolled it as, then by
    // its Node's own name, the PC's host name, until the Node takes the row's).
    {
        let fp = fp.clone();
        eventually(30, "the PC's machine is a device of the site", move || {
            let fp = fp.clone();
            async move { device_name(fp).await.is_some() }
        })
        .await;
    }
    // Renamed in Vesper Site Manager ▸ Devices: the Node's name follows, in every list of the site.
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/site/pcs/{machine}"),
        None,
        Some(json!({"name": "Vestry Desk"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "rename")["name"], "Vestry Desk");
    // The change the server makes (IDN's documented machine settings change, `name`) is
    // taken for a machine on the link.
    let answer = {
        let (site, fp) = (server.shared.site.clone(), fp.clone());
        tokio::task::spawn_blocking(move || {
            let settings = serde_json::Map::from_iter([("name".to_string(), json!("Vestry Desk"))]);
            let cmd = idn_site_manager::typed::SiteCommand::Node {
                fingerprint: fp,
                settings: idn_site_manager::typed::Settings(settings),
            };
            let h = site.handle().expect("the site's Site Manager runs");
            h.run(idn_site_manager::users::ADMIN, &cmd)
        })
        .await
        .unwrap()
    };
    assert!(
        answer.is_ok(),
        "the Site Manager refuses the Node's new name: {answer:?}"
    );
    {
        let fp = fp.clone();
        eventually(40, "the renamed PC's Node has the new name", move || {
            let fp = fp.clone();
            async move { device_name(fp).await.as_deref() == Some("Vestry Desk") }
        })
        .await;
    }
    {
        let fp = fp.clone();
        eventually(20, "the linked machines show the Node's name", move || {
            let fp = fp.clone();
            async move { linked_name(fp).await.as_deref() == Some("Vestry Desk") }
        })
        .await;
    }

    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}

/// A PC whose site's server runs on it: its apps reach that server through the Launcher's proxy
/// straight over loopback, with no link (`vesper_link_client::here`), as a paired PC and never as
/// the server machine; only a program on the machine that asks for it opens that way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_apps_on_the_servers_own_pc_reach_it_straight_with_their_keys() {
    let fx = fixture("own-pc");
    let (server, _) = linked_site(&fx).await;
    let addr = server.addr;
    let machine = "6d6f636b-0000-4000-8000-0000000000e1";
    let got = launcher_pairs(&server, machine, "Server PC").await;
    let oriel = got["appKeys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["app"] == "oriel")
        .unwrap()["key"]["token"]
        .as_str()
        .unwrap()
        .to_string();

    let here = vesper_link_client::here::Here::new(&format!("http://{addr}")).unwrap();
    let pc = Arc::new(LinkNode::here(here, &fx.dir.join("pc-link")));
    let p = pc.clone();
    let st = tokio::task::spawn_blocking(move || p.state())
        .await
        .unwrap();
    assert!(st.enrolled && st.connected, "{st:?}");
    let proxy = Proxy::start(
        ([127, 0, 0, 1], 0).into(),
        pc.opener(),
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    let paddr = proxy.addr();
    let r = http(paddr, "GET", "/api/v1/server", &[], None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // The server machine itself needs no key; the same machine's apps through the proxy do.
    assert_eq!(http(addr, "GET", RA, &[], None).await.status, 200);
    let r = http(paddr, "GET", RA, &[], None).await;
    assert_eq!(r.status, 401, "never the server machine through the proxy");
    let r = call(paddr, "GET", "/api/v1/state", Some(&oriel), None).await;
    assert_eq!(r.status, 200, "the PC's Oriel key");
    let ws = Client::connect(paddr, &format!("protocolVersion=1&token={oriel}")).await;
    assert!(ws.revision > 0, "a WebSocket through the proxy");
    drop(ws);

    // Not without asking for it, not for a web page, not for what a proxy passed on; and what
    // comes through it can't open it again.
    let door = protocol::PC_DOOR_PATH;
    let up = ("Upgrade", protocol::PC_DOOR_UPGRADE);
    for (headers, what) in [
        (vec![], "a plain request"),
        (vec![up, ("Origin", "http://example.org")], "a web page"),
        (vec![up, ("X-Forwarded-For", "192.0.2.7")], "passed on"),
        (
            vec![up, ("Host", "vesper.example.org")],
            "another host name",
        ),
    ] {
        let r = http(addr, "GET", door, &headers, None).await;
        assert_eq!(r.status, 403, "{what}");
    }
    let r = http(paddr, "GET", door, &[up], None).await;
    assert_eq!(r.status, 401, "not through itself");

    server.shutdown().await.unwrap();
    let p = pc.clone();
    let st = tokio::task::spawn_blocking(move || p.state())
        .await
        .unwrap();
    assert!(!st.connected, "the server stopped: {st:?}");
    assert!(st.error.unwrap().contains("isn't running"));
}
