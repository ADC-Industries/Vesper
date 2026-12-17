//! A machine's link speed and the link test (IDN idn-link.md §L.4.9), on a machine reached
//! over the site's link: a Launcher-like PC (`vesper-link-client`'s hosted IDN Node, joined
//! with its pairing's enrolment token), loopback only. Its device carries `link` (transport,
//! speeds, loss, round trip, "slow", the last test); a test runs and ends (`site_link_tested`
//! in the site's events), judged on the site's `link_need`; a second one at once is refused
//! plainly ("Busy: try when it is idle") or the first had already ended; a device not on the
//! link is refused; `link_need` reads IDN's defaults and an admin changes it.
//!
//! Synthetic names only; nothing goes to the internet (`SiteConfig::loopback()`).

use super::*;
use vesper_link_client::node::LinkNode;
use vesper_link_client::{lan_first, lan_urls};

const RA: &str = "/api/v1/site/remote-access";

/// Polls `f` every 200 ms for up to `secs`; the value it gave, or a panic with `what`.
async fn wait_for<F, Fut>(secs: u64, what: &str, mut f: F) -> Value
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<Value>>,
{
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        if let Some(v) = f().await {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("not within {secs} s: {what}");
}

/// The site's device `fp`, as listed.
async fn device(addr: SocketAddr, fp: &str) -> Option<Value> {
    get_json_auth(addr, "/api/v1/site/devices", None)
        .await
        .as_array()?
        .iter()
        .find(|d| d["fingerprint"] == fp)
        .cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_linked_machine_shows_its_link_and_can_be_tested() {
    let fx = fixture("link-speed");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let ra = get_json_auth(addr, RA, None).await;
    assert_eq!(ra["status"]["running"], true, "the link runs: {ra}");
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;

    // What the site needs of a link: IDN's defaults, then an admin's.
    let need = get_json_auth(addr, "/api/v1/site/link-need", None).await;
    assert_eq!(need["upKbps"], 0, "{need}");
    assert_eq!(need["downKbps"], 0, "{need}");
    assert_eq!(need["rttMs"], 500, "{need}");
    assert_eq!(need["lossPct"], 5.0, "{need}");
    let need = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/link-need",
            None,
            Some(json!({"upKbps": 64, "downKbps": 64})),
        )
        .await,
        200,
        "the site's need",
    );
    assert_eq!(need["upKbps"], 64, "{need}");
    assert_eq!(need["rttMs"], 500, "the others stay: {need}");

    // A Launcher-like PC joins over the link.
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(
            json!({"code": server.pairing_code(), "clientName": "Lobby PC",
                    "launcher": "6d6f636b-0000-4000-8000-0000000000c1"}),
        ),
    )
    .await;
    let got = ok(&r, 200, "a Launcher pairs");
    let token = got["linkToken"].as_str().expect("its token").to_string();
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
    let fp = wait_for(30, "the PC linked", || async {
        get_json_auth(addr, RA, None).await["status"]["machines"]
            .as_array()
            .and_then(|a| a.first())
            .map(|m| m["fingerprint"].clone())
    })
    .await
    .as_str()
    .unwrap()
    .to_string();
    let d = wait_for(30, "the PC's device has its link", || async {
        device(addr, &fp).await.filter(|d| d["link"].is_object())
    })
    .await;
    let link = &d["link"];
    assert_eq!(link["machine"], fp.as_str(), "{d}");
    assert!(
        link["transport"].as_str().is_some_and(|t| !t.is_empty()),
        "{d}"
    );
    assert!(link.get("test").is_none(), "no test yet: {d}");

    // A test: answered at once, running; a second one at once is refused plainly unless the
    // first already ended.
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/devices/{fp}/link-test"),
        None,
        None,
    )
    .await;
    let v = ok(&r, 200, "a link test");
    assert_eq!(v["fingerprint"], fp.as_str(), "{v}");
    assert!(v["link"]["test"].is_object(), "{v}");
    let again = call(
        addr,
        "POST",
        &format!("/api/v1/site/devices/{fp}/link-test"),
        None,
        None,
    )
    .await;
    if again.status != 200 {
        let e = ok(&again, 409, "a second test at once");
        assert!(
            e["error"]["message"]
                .as_str()
                .unwrap_or("")
                .starts_with("Busy: try when it is idle"),
            "{e}"
        );
    }
    let test = wait_for(30, "the test ended", || async {
        device(addr, &fp)
            .await
            .map(|d| d["link"]["test"].clone())
            .filter(|t| t["state"] != "running")
    })
    .await;
    assert_eq!(test["state"], "done", "{test}");
    assert!(
        test["startedAt"].as_str().is_some() && test["endedAt"].as_str().is_some(),
        "{test}"
    );
    assert_eq!(test["maxBytes"], 16 * 1024 * 1024, "IDN's limit: {test}");
    assert_eq!(test["maxMs"], 5000, "IDN's limit: {test}");
    assert_eq!(test["needUpKbps"], 64, "judged on the site's need: {test}");
    for way in ["up", "down"] {
        assert!(
            test[way]["bytes"].as_u64().unwrap_or(0) > 0,
            "{way}: {test}"
        );
        assert!(test[way]["limitedBy"].as_str().is_some(), "{way}: {test}");
    }
    assert_eq!(test["enough"], true, "loopback carries 64 kbit/s: {test}");
    // Its end in the site's events.
    wait_for(15, "site_link_tested in the site's events", || async {
        let ev = get_json_auth(addr, "/api/v1/site/events?n=100", None).await;
        ev.as_array()
            .and_then(|a| a.iter().find(|e| e["name"] == "site_link_tested").cloned())
    })
    .await;

    // A device not on the link, or none: refused.
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/devices/{}/link-test", "ab".repeat(32)),
        None,
        None,
    )
    .await;
    assert_eq!(r.status, 404, "{}", String::from_utf8_lossy(&r.body));

    drop(node);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_link_test_is_for_operators_and_the_need_for_admins() {
    let fx = fixture("link-speed-roles");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Booth laptop").await;
    operator_pcs(addr, None).await;
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/link-need",
        Some(&key),
        Some(json!({"upKbps": 1})),
    )
    .await;
    ok(&r, 403, "an operator PC: the site's need");
    // An operator may test: past the role check (no such machine here).
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/site/devices/{}/link-test", "cd".repeat(32)),
        Some(&key),
        None,
    )
    .await;
    assert_eq!(r.status, 404, "{}", String::from_utf8_lossy(&r.body));
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/link-need",
        None,
        Some(json!({"lossPct": 101.0})),
    )
    .await;
    assert_eq!(
        r.status,
        400,
        "IDN's check: {}",
        String::from_utf8_lossy(&r.body)
    );
    server.shutdown().await.unwrap();
}
