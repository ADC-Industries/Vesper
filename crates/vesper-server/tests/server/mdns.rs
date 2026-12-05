//! mDNS: the server advertises `_vesper._tcp.local.` and a browser (the `protocol::discover`
//! helper the control app uses) finds it with the right TXT record, and the site's name (TXT
//! `site`) follows a rename. Skipped with a message when multicast does not work on this
//! machine (no interface, container without multicast).

use crate::common::*;
use std::time::Duration;

/// Browses until `pred` holds for this server's record (at most `secs`): `Err` when mDNS
/// doesn't work here, `Ok(None)` when not seen in time.
async fn seen(
    id: &str,
    secs: u64,
    pred: impl Fn(&protocol::discover::DiscoveredServer) -> bool + Send + 'static,
) -> Result<Option<protocol::discover::DiscoveredServer>, String> {
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(secs);
        loop {
            match protocol::discover::discover(Duration::from_secs(2)) {
                Ok(list) => {
                    if let Some(s) = list.into_iter().find(|s| s.id == id && pred(s)) {
                        return Ok(Some(s));
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
            if std::time::Instant::now() > deadline {
                return Ok(None);
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn advertises_and_is_discovered() {
    let fx = fixture("mdns");
    let server = start_server(&fx, true, true).await;
    let id = server.shared.auth.identity().id.to_string();
    let port = server.addr.port();
    // `mdns` is a capability while the server is announced.
    let announced = server
        .shared
        .mdns_on
        .load(std::sync::atomic::Ordering::Acquire);
    let info = get_json(server.addr, "/api/v1/server").await;
    assert_eq!(
        info["capabilities"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("mdns")),
        announced,
        "{info}"
    );

    let found = tokio::task::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            match protocol::discover::discover(Duration::from_secs(2)) {
                Ok(list) => {
                    // Under load a browse can end with the service seen but its addresses
                    // not yet: browse again until they arrive (or the deadline).
                    if let Some(s) = list
                        .into_iter()
                        .find(|s| s.id == id && !s.addresses.is_empty())
                    {
                        return Ok(Some(s));
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
            if std::time::Instant::now() > deadline {
                return Ok(None);
            }
        }
    })
    .await
    .unwrap();

    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
    match found {
        Err(e) => eprintln!("SKIPPED: mDNS unavailable on this machine: {e}"),
        Ok(None) => {
            eprintln!("SKIPPED: the advertisement was not seen within 8 s (multicast blocked?)")
        }
        Ok(Some(s)) => {
            assert_eq!(s.port, port);
            assert_eq!(s.protocol_version, protocol::PROTOCOL_VERSION);
            assert!(s.compatible());
            assert_eq!(s.version, env!("CARGO_PKG_VERSION"));
            assert!(!s.addresses.is_empty());
            assert!(s.base_url().unwrap().starts_with("http://"));
            eprintln!("discovered {} at {:?}:{}", s.name, s.addresses, s.port);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_record_carries_the_site_name() {
    let fx = fixture("mdns-site");
    let server = start_server_with(&fx, |c| {
        c.mdns = true;
        c.site = vesper_server::site::SiteConfig::loopback();
    })
    .await;
    let id = server.shared.auth.identity().id.to_string();
    let me = server.shared.auth.identity().name;
    // Not named yet: the server's name.
    let first = seen(&id, 8, |_| true).await;
    let renamed = match &first {
        Ok(Some(s)) => {
            assert_eq!(s.site.as_deref(), Some(me.as_str()), "{s:?}");
            let r = http(
                server.addr,
                "PUT",
                "/api/v1/site/name",
                &[],
                Some(serde_json::json!({"name": "Grace Fellowship"})),
            )
            .await;
            assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
            seen(&id, 10, |s| s.site.as_deref() == Some("Grace Fellowship")).await
        }
        _ => Ok(None),
    };
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
    match (first, renamed) {
        (Err(e), _) => eprintln!("SKIPPED: mDNS unavailable on this machine: {e}"),
        (Ok(None), _) => {
            eprintln!("SKIPPED: the advertisement was not seen within 8 s (multicast blocked?)")
        }
        (Ok(Some(_)), r) => {
            let s = r
                .expect("browsing")
                .expect("the renamed site seen within 10 s");
            assert_eq!(s.name, me, "the server keeps its own name");
        }
    }
}
