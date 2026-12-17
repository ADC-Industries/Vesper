//! The site's link hooks (`vesper_site::Site::set_link_hook`, the Codex's media library over
//! the link): run at once while the link runs, and again at every start of the Site Manager
//! once its handle is stored (a hook set during a start is never lost). Loopback only.

use super::*;
use std::sync::Mutex;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn link_hooks_run_at_once_and_after_each_start_with_the_handle_stored() {
    let fx = fixture("link-hooks");
    let free_tcp = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let free_udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let cfg = SiteConfig {
        link_http: free_tcp,
        link_quic: free_udp,
        ..SiteConfig::loopback()
    };
    let server = start_with(&fx, true, cfg).await;
    // Each run of the hook: whether the site's handle was there to see (a hook run during a
    // start before the handle is stored would see none).
    let runs: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let site = server.shared.site.clone();
    let weak = Arc::downgrade(&site);
    let r = runs.clone();
    tokio::task::spawn_blocking(move || {
        site.set_link_hook(
            "test.hook",
            Some(Arc::new(move |_link| {
                let seen = weak.upgrade().is_some_and(|s| s.handle().is_some());
                r.lock().unwrap().push(seen);
            })),
        );
    })
    .await
    .unwrap();
    assert_eq!(
        *runs.lock().unwrap(),
        vec![true],
        "run at once on the running link"
    );
    let site = server.shared.site.clone();
    tokio::task::spawn_blocking(move || site.restart_link())
        .await
        .unwrap();
    let after = runs.lock().unwrap().clone();
    assert!(
        after.len() >= 2,
        "run again at the Site Manager's start: {after:?}"
    );
    assert!(
        after.iter().all(|s| *s),
        "every run sees the handle stored (a hook set meanwhile is run too): {after:?}"
    );
}
