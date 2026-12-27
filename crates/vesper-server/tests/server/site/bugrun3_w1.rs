//! Bug run 3 (W1): a site key that can't be checked right now (the site's Site Manager
//! restarting) is answered "try again" (`503`, `auth: unchecked`), never `401` /
//! `unpaired`. Synthetic names only; loopback only.

use super::*;

/// A Launcher on another PC reports with its Launcher key while the site's Site Manager
/// restarts (a remote access change of the public addresses). The Launcher forgets every app
/// key it holds on a 401 (`channel::report_once` -> `launcher_key_refused`), so the server
/// must not answer 401 for a key that is fine but can't be checked right now (503 would be
/// right). The same window exists after every server start (the API serves before
/// `site.start_up()`), i.e. after every server update.
#[tokio::test(flavor = "multi_thread")]
async fn a_launcher_key_is_never_refused_while_the_site_manager_restarts() {
    let fx = fixture("w1-restart");
    let server = start_with_site(&fx, true, SiteConfig::loopback()).await;
    let addr = server.addr;
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Lobby PC", "launcher": "m-w1"})),
    )
    .await;
    assert_eq!(
        r.status,
        200,
        "a Launcher pairs: {}",
        String::from_utf8_lossy(&r.body)
    );
    let key = r.json()["token"].as_str().unwrap().to_string();
    let auth = format!("Bearer {key}");
    // The PC's Oriel key, held by the Launcher (an app's site key).
    let oriel = r.json()["appKeys"][0]["key"]["token"]
        .as_str()
        .expect("an app key")
        .to_string();
    let oriel_auth = format!("Bearer {oriel}");
    let app = [
        ("Host", "lobby-server.example.invalid:5555"),
        ("Authorization", oriel_auth.as_str()),
    ];
    let r = http(addr, "GET", "/api/v1/server", &app, None).await;
    assert_eq!(
        r.json()["auth"],
        "paired",
        "the app key, the Site Manager running"
    );
    // Another machine's request (a Host that isn't this machine's name): no local trust.
    let remote = [
        ("Host", "lobby-server.example.invalid:5555"),
        ("Authorization", auth.as_str()),
    ];
    let r = http(addr, "GET", "/api/v1/updates/packages", &remote, None).await;
    assert_eq!(
        r.status, 200,
        "the Launcher key from another PC, the Site Manager running"
    );
    // Restarted again and again in the window (each new public address restarts it): every
    // stop and start is a chance to answer a good key from a moment when nothing checked it.
    let restarts = tokio::spawn(async move {
        let mut asked = 0;
        for i in 0..6 {
            let r = http(
                addr,
                "PUT",
                "/api/v1/site/remote-access",
                &[],
                Some(json!({"publicUrls": [format!("idn://site-w1-{i}.example.invalid:29206")]})),
            )
            .await;
            asked += u32::from(r.status == 200);
            tokio::time::sleep(Duration::from_millis(2500)).await;
        }
        asked
    });
    let mut seen = std::collections::BTreeMap::<u16, u32>::new();
    let mut auth = std::collections::BTreeMap::<String, u32>::new();
    let until = Instant::now() + Duration::from_secs(25);
    while Instant::now() < until {
        let r = http(addr, "GET", "/api/v1/updates/packages", &remote, None).await;
        *seen.entry(r.status).or_default() += 1;
        if r.status == 503 {
            let m = r.json()["error"]["message"]
                .as_str()
                .unwrap_or("")
                .to_string();
            assert!(m.contains("try again"), "a plain reason: {m}");
        }
        let r = http(addr, "GET", "/api/v1/server", &app, None).await;
        let a = r.json()["auth"].as_str().unwrap_or("?").to_string();
        *auth.entry(a).or_default() += 1;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let asked = restarts.await.unwrap();
    assert!(asked >= 3, "restarts asked: {asked} of 6");
    eprintln!("during the restart: statuses {seen:?}, server auth {auth:?}");
    assert!(
        !seen.contains_key(&401),
        "a good Launcher key answered 401 while the Site Manager restarted (the Launcher then forgets its app keys): {seen:?}"
    );
    assert!(
        !auth.contains_key("unpaired"),
        "GET /server said unpaired for a good key while the Site Manager restarted: {auth:?}"
    );
    let r = http(addr, "GET", "/api/v1/state", &app, None).await;
    assert_eq!(r.status, 200, "the app key works after the restart");
    assert!(
        seen.contains_key(&200),
        "the key works again after the restart: {seen:?}"
    );
    server.shutdown().await.unwrap();
}

/// Bug run 4 X3-6: the compatibility Remote API answers a good site key "try again" (`503`),
/// never `401`, while the site's Site Manager restarts, as `/api/v1` does (one check for both).
#[tokio::test(flavor = "multi_thread")]
async fn the_compat_api_never_refuses_a_good_key_while_the_site_manager_restarts() {
    let fx = fixture("x3-compat-restart");
    let server = start_with_site(&fx, true, SiteConfig::loopback()).await;
    let addr = server.addr;
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Stage PC", "launcher": "m-x3"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let oriel = r.json()["appKeys"][0]["key"]["token"]
        .as_str()
        .expect("an app key")
        .to_string();
    let oriel_auth = format!("Bearer {oriel}");
    // The compat layer on, from this machine.
    let r = http(
        addr,
        "PUT",
        "/api/v1/remote-compat",
        &[],
        Some(json!({"enabled": true, "port": 0})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let port = r.json()["listeningPort"].as_u64().unwrap() as u16;
    let rc = SocketAddr::from(([127, 0, 0, 1], port));
    // Another machine's request with the PC's app key.
    let remote = [
        ("Host", "stage-server.example.invalid:50001"),
        ("Authorization", oriel_auth.as_str()),
    ];
    assert_eq!(http(rc, "GET", "/version", &remote, None).await.status, 200);
    let restarts = tokio::spawn(async move {
        let mut asked = 0;
        for i in 0..4 {
            let r = http(
                addr,
                "PUT",
                "/api/v1/site/remote-access",
                &[],
                Some(json!({"publicUrls": [format!("idn://site-x3-{i}.example.invalid:29206")]})),
            )
            .await;
            asked += u32::from(r.status == 200);
            tokio::time::sleep(Duration::from_millis(2500)).await;
        }
        asked
    });
    let mut seen = std::collections::BTreeMap::<u16, u32>::new();
    let until = Instant::now() + Duration::from_secs(16);
    while Instant::now() < until {
        let r = http(rc, "GET", "/version", &remote, None).await;
        *seen.entry(r.status).or_default() += 1;
        if r.status == 503 {
            let m = r.json()["error"]["message"]
                .as_str()
                .unwrap_or("")
                .to_string();
            assert!(m.contains("try again"), "a plain reason: {m}");
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let asked = restarts.await.unwrap();
    assert!(asked >= 2, "restarts asked: {asked} of 4");
    eprintln!("compat API during the restarts: statuses {seen:?}");
    assert!(
        !seen.contains_key(&401),
        "a good key answered 401 on the compat API while the Site Manager restarted: {seen:?}"
    );
    assert_eq!(http(rc, "GET", "/version", &remote, None).await.status, 200);
    server.shutdown().await.unwrap();
}

/// The Site Manager restarted inside this process with a machine connected (a remote access
/// change): the machine is back by itself, the outage is told once at most, and the server
/// then closes well within IDN's 10 s with the machine still connected.
#[tokio::test(flavor = "multi_thread")]
async fn a_site_restart_with_a_machine_connected_is_one_outage_at_most() {
    let fx = fixture("w1-outage");
    // One port across the restart, as a real site has: the machine looks for it there.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .unwrap()
        .port();
    let cfg = SiteConfig {
        discovery_port: port,
        ..SiteConfig::loopback()
    };
    let server = start_with_site(&fx, true, cfg).await;
    let addr = server.addr;
    let st = get_json(addr, "/api/v1/site").await;
    let ds = st["discoveryPort"].as_u64().unwrap() as u16;
    let r = call(addr, "POST", "/api/v1/site/join-code", None, None).await;
    let code = ok(&r, 201, "code");
    let one = machine(&fx, ds, "BOX-1");
    one.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&one, "joins", |s| matches!(s, TrustState::Enrolled { .. })).await;
    let fp = one.fingerprint();
    // (Null while the Site Manager restarts, which takes longer on a busy machine: 503.)
    let health = || async {
        let r = http(
            addr,
            "GET",
            &format!("/api/v1/site/devices/{fp}"),
            &[],
            None,
        )
        .await;
        if r.status == 503 {
            return Value::Null;
        }
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        serde_json::from_slice::<Value>(&r.body).unwrap()["health"].clone()
    };
    let told = |events: &Value, name: &str| {
        events
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["name"] == name && e["fingerprint"] == fp.as_str())
            .count()
    };
    let online = |what: &'static str| async move {
        let end = Instant::now() + Duration::from_secs(30);
        while health().await != "online" {
            assert!(Instant::now() < end, "BOX-1 online {what}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    online("at first").await;
    // (Its event may come a moment after its health.)
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let before = get_json(addr, "/api/v1/site/events?n=200").await;
        if told(&before, "device_online") == 1 {
            break;
        }
        assert!(Instant::now() < end, "told online once: {before}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let r = http(
        addr,
        "PUT",
        "/api/v1/site/remote-access",
        &[],
        Some(json!({"publicUrls": ["idn://site-w1.example.invalid:29206"]})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // (The restart itself, then whatever is still to be told about it.)
    tokio::time::sleep(Duration::from_secs(5)).await;
    online("after the restart").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let after = get_json(addr, "/api/v1/site/events?n=200").await;
    let (off, on) = (
        told(&after, "device_offline"),
        told(&after, "device_online") - 1,
    );
    assert!(
        off <= 1 && on == off,
        "offline {off} times, online again {on} times: {after}"
    );
    eprintln!("the restart: offline {off} times, online again {on} times");

    let t = Instant::now();
    server.shutdown().await.unwrap();
    assert!(
        t.elapsed() < Duration::from_secs(10),
        "closed in {:?}",
        t.elapsed()
    );
    eprintln!("closed in {:?}", t.elapsed());
    drop(one);
}
