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
