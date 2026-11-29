//! The site's name (`PUT /api/v1/site/name`, `SiteStatus.name`): the server's name until set;
//! the server machine names a never-named site without a key even when the server doesn't
//! trust it (the Launcher's first-run setup), but not a web page from elsewhere, nor another
//! address, nor a second time; admins rename it; the rules (trimmed, 1–60 characters, no
//! control characters); the audit; kept across a restart. Its mDNS TXT entry: [`crate::mdns`].

use super::*;

const NAME: &str = "/api/v1/site/name";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_machine_names_a_new_site_once_then_only_admins_rename_it() {
    let fx = fixture("site-name");
    // Not trusting its machine: only the first-run exemption lets a keyless local request in.
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let token = pair(&server, "Booth laptop").await;
    let me = server.shared.auth.identity().name;

    let st = ok(
        &call(addr, "GET", "/api/v1/site", Some(&token), None).await,
        200,
        "status",
    );
    assert_eq!(st["name"], me.as_str(), "the server's name until set: {st}");
    assert_eq!(st["nameSet"], false);

    // Without a key, nothing else of the site opens for the machine.
    let r = call(addr, "GET", "/api/v1/site", None, None).await;
    assert_eq!(r.status, 401, "only the name route is exempt");
    // A web page from elsewhere, open in a browser on the machine, isn't the machine.
    let r = http(
        addr,
        "PUT",
        NAME,
        &[("Origin", "http://pages.example")],
        Some(json!({"name": "Page's Name"})),
    )
    .await;
    assert_eq!(r.status, 401, "{}", String::from_utf8_lossy(&r.body));
    // Nor a request addressed to another host name.
    let r = http(
        addr,
        "PUT",
        NAME,
        &[("Host", "rebound.example")],
        Some(json!({"name": "Rebound"})),
    )
    .await;
    assert_eq!(r.status, 401, "{}", String::from_utf8_lossy(&r.body));
    // The rules apply to the machine too (and a refused one doesn't use up the exemption).
    let r = call(addr, "PUT", NAME, None, Some(json!({"name": "   "}))).await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));

    // The Launcher's first-run setup: named, trimmed.
    let r = call(
        addr,
        "PUT",
        NAME,
        None,
        Some(json!({"name": "  Grace Fellowship "})),
    )
    .await;
    assert_eq!(
        ok(&r, 200, "first-run name"),
        json!({"name": "Grace Fellowship"})
    );
    let st = ok(
        &call(addr, "GET", "/api/v1/site", Some(&token), None).await,
        200,
        "status",
    );
    assert_eq!(st["name"], "Grace Fellowship");
    assert_eq!(st["nameSet"], true);

    // Named: the machine without a key can't change it again.
    let r = call(
        addr,
        "PUT",
        NAME,
        None,
        Some(json!({"name": "Someone Else"})),
    )
    .await;
    assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));

    // A site admin (a paired client at access `open`) renames it, by the rules.
    for bad in [json!(""), json!("Two\nlines"), json!("a".repeat(61))] {
        let r = call(addr, "PUT", NAME, Some(&token), Some(json!({"name": bad}))).await;
        assert_eq!(r.status, 400, "{bad}: {}", String::from_utf8_lossy(&r.body));
    }
    let long = "é".repeat(60);
    let r = call(addr, "PUT", NAME, Some(&token), Some(json!({"name": long}))).await;
    assert_eq!(ok(&r, 200, "60 characters")["name"], long.as_str());
    let r = call(
        addr,
        "PUT",
        NAME,
        Some(&token),
        Some(json!({"name": "Grace Chapel"})),
    )
    .await;
    ok(&r, 200, "admin rename");

    // At access `pin`, locked, a paired client only reads.
    ok(
        &set_access(addr, Some(&token), "pin", Some("2468")).await,
        200,
        "pin",
    );
    let r = call(
        addr,
        "PUT",
        NAME,
        Some(&token),
        Some(json!({"name": "Locked Out"})),
    )
    .await;
    assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    let r = call(
        addr,
        "POST",
        "/api/v1/site/unlock",
        Some(&token),
        Some(json!({"pin": "2468"})),
    )
    .await;
    ok(&r, 200, "unlock");

    // The audit: who set it and from where, refusals too.
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&token), None).await,
        200,
        "audit",
    );
    assert!(
        audit_has(&audit, "siteName", |e| e["ok"] == true
            && e["client"] == "server machine (first-run setup)"
            && e["peer"] == "127.0.0.1"),
        "{audit}"
    );
    assert!(
        audit_has(&audit, "siteName", |e| e["ok"] == false
            && e["client"] == "server machine (first-run setup)"),
        "the refused second naming: {audit}"
    );
    assert!(
        audit_has(&audit, "siteName", |e| e["ok"] == true
            && e["client"] == "Oriel – Booth laptop"),
        "{audit}"
    );

    // Kept with the site's settings across a restart.
    server.shutdown().await.unwrap();
    let server = start_site(&fx, true).await;
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_eq!(st["name"], "Grace Chapel", "{st}");
    assert_eq!(st["nameSet"], true);
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trusted_machine_is_an_admin_for_the_name() {
    let fx = fixture("site-name-trusted");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    for name in ["Grace Fellowship", "Grace Chapel"] {
        let r = call(addr, "PUT", NAME, None, Some(json!({"name": name}))).await;
        ok(&r, 200, name);
    }
    assert_eq!(get_json(addr, "/api/v1/site").await["name"], "Grace Chapel");
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

/// R11 B6-2: a name far too long is refused before it is read (`413`), and a refused one is
/// audited cut, with its length, so refusals can't grow the audit file by much.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_huge_name_is_refused_and_audited_cut() {
    let fx = fixture("site-name-huge");
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let token = pair(&server, "Booth laptop").await;
    let huge = "a".repeat(100_000);
    let r = call(addr, "PUT", NAME, Some(&token), Some(json!({"name": huge}))).await;
    assert_eq!(r.status, 413, "{}", String::from_utf8_lossy(&r.body));
    let r = call(addr, "PUT", NAME, None, Some(json!({"name": huge}))).await;
    assert_eq!(r.status, 413, "the keyless machine too");
    let long = "b".repeat(3000);
    let r = call(addr, "PUT", NAME, Some(&token), Some(json!({"name": long}))).await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&token), None).await,
        200,
        "audit",
    );
    assert!(
        audit_has(&audit, "siteName", |e| e["ok"] == false
            && e["detail"]["bytes"] == 3000
            && e["detail"]["name"].as_str().is_some_and(|n| n
                .starts_with("bbb")
                && n.chars().count() < 100)),
        "{audit}"
    );
    assert!(
        !audit.to_string().contains(&"b".repeat(100)),
        "no long name in the audit: {audit}"
    );
    let st = ok(
        &call(addr, "GET", "/api/v1/site", Some(&token), None).await,
        200,
        "status",
    );
    assert_eq!(st["nameSet"], false, "{st}");
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}
