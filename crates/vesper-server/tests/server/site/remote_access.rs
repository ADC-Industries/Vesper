//! Remote access (`/api/v1/site/remote-access`): a thin adapter over the Site Manager's own
//! remote access setting (IDN's `host::Handle::remote_access` / `set_remote_access` /
//! `reach`). The setting's round trip through the Site Manager (tokens never answered and
//! never in Vesper's files; a token left out keeps the one set), the public addresses (Vesper's
//! own: a change starts the Site Manager again), kept over a restart, who may see and change
//! it, `503` without the site's Site Manager, Vesper's old files deleted at start, and the
//! Vesper API reached over a link stream (`vesper.api`), never as the server machine.
//!
//! Nothing here reaches the internet: no STUN server, no port mapping, no tunnel; the DDNS
//! updater's dyndns2 server and names are `.invalid` (never resolved).

use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PATH: &str = "/api/v1/site/remote-access";

/// Whether the link's HTTP port answers `/healthz`.
async fn link_answers(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    match tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(_)) => http(addr, "GET", "/healthz", &[], None).await.status == 200,
        _ => false,
    }
}

/// Every file directly in `<data>/machine/` (Vesper's own, not the Site Manager's folder)
/// as text.
fn vesper_machine_files(dir: &std::path::Path) -> String {
    let mut all = String::new();
    for e in std::fs::read_dir(dir.join("machine")).unwrap().flatten() {
        if e.path().is_file() {
            all.push_str(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()));
        }
    }
    all
}

const DDNS_SECRET: &str = "ddns-secret-0123";

/// A setting with the DDNS updater on (dyndns2 at a name that never resolves).
fn with_ddns(token: Option<&str>) -> serde_json::Value {
    let mut ddns = json!({
        "provider": "dyndns2",
        "hosts": ["site-a.example.invalid"],
        "server": "dyn.example.invalid",
        "user": "site-a",
        "checkSeconds": 600,
    });
    if let Some(t) = token {
        ddns["token"] = json!(t);
    }
    json!({
        "quicPublic": ["site-a.example.invalid:29206", "*:40000"],
        "ddns": ddns,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_managers_setting_round_trips_and_keeps_its_tokens() {
    let fx = fixture("remote-access");
    let server = start_site(&fx, true).await;
    let addr = server.addr;

    // Nothing set: everything off; IDN's own STUN servers offered for hole punching.
    let r = get_json_auth(addr, PATH, None).await;
    assert_eq!(r["settings"]["stun"], json!([]), "{r}");
    assert_eq!(r["settings"]["portmap"], false);
    assert_eq!(r["settings"]["ddns"]["provider"], "off");
    assert_eq!(r["settings"]["tunnel"]["mode"], "off");
    assert_eq!(r["settings"]["siteMedia"]["on"], false);
    assert!(r["stunDefault"].is_array(), "{r}");
    assert_eq!(r["status"]["running"], true, "the LAN's link: {r}");
    assert_eq!(r["status"]["publicUrls"], json!([]), "{r}");
    assert_eq!(r["status"]["services"]["machineLink"], "no", "{r}");
    let port = r["status"]["httpPort"].as_u64().expect("its HTTP port") as u16;

    // Vesper's own part is checked here, nothing set.
    let bad = call(
        addr,
        "PUT",
        PATH,
        None,
        Some(json!({"publicUrls": ["https://not-a-link.example.org"]})),
    )
    .await;
    ok(&bad, 400, "not a link address");
    // The forwarded addresses are checked here too: a clear 400, nothing set.
    for (want, says) in [
        (
            json!(["site-a.example.invalid"]),
            "isn't host:port or *:port",
        ),
        (json!(["*:0"]), "outside 1–65535"),
        (
            json!(["*:40000", "203.0.113.5:29206", "*:40000"]),
            "given twice",
        ),
        (
            json!(
                (1..=9)
                    .map(|i| format!("*:{}", 40000 + i))
                    .collect::<Vec<_>>()
            ),
            "at most 8",
        ),
    ] {
        let r = call(addr, "PUT", PATH, None, Some(json!({"quicPublic": want}))).await;
        let body = String::from_utf8_lossy(&r.body).to_string();
        assert_eq!(r.status, 400, "{want}: {body}");
        assert!(body.contains(says), "{want}: {body}");
    }
    let r = call(
        addr,
        "PUT",
        PATH,
        None,
        Some(json!({"quicPublic": "site-a.example.invalid:29206"})),
    )
    .await;
    assert!(
        r.status >= 400 && r.status < 500,
        "a single string is refused"
    );
    let g = get_json_auth(addr, PATH, None).await;
    assert_eq!(g["settings"]["quicPublic"], json!([]), "nothing set: {g}");

    // The Site Manager's part: set at once, the tokens never answered.
    let r = call(addr, "PUT", PATH, None, Some(with_ddns(Some(DDNS_SECRET)))).await;
    let v = ok(&r, 200, "DDNS and the forwarded address");
    let text = String::from_utf8_lossy(&r.body).to_string();
    assert!(
        !text.contains(DDNS_SECRET),
        "no token in the answer: {text}"
    );
    assert_eq!(v["settings"]["ddns"]["provider"], "dyndns2", "{v}");
    assert_eq!(v["settings"]["ddns"]["tokenSet"], true);
    assert_eq!(v["settings"]["ddns"]["checkSeconds"], 600);
    assert_eq!(
        v["settings"]["quicPublic"],
        json!(["site-a.example.invalid:29206", "*:40000"]),
        "the forwarded addresses in their order"
    );
    let rev = r.header("etag").unwrap().trim_matches('"').to_string();
    assert_eq!(v["settings"]["revision"], rev.as_str());
    assert_eq!(
        v["status"]["httpPort"].as_u64(),
        Some(u64::from(port)),
        "no restart for the Site Manager's part"
    );
    assert!(link_answers(port).await);

    // GET: the same, no token; and the token in none of Vesper's own files.
    let r = call(addr, "GET", PATH, None, None).await;
    let g = ok(&r, 200, "get");
    assert_eq!(g["settings"], v["settings"]);
    assert!(!String::from_utf8_lossy(&r.body).contains(DDNS_SECRET));
    assert!(
        !vesper_machine_files(&fx.dir).contains(DDNS_SECRET),
        "the token is the Site Manager's only"
    );
    let offered = vesper_server::codex::backups::vesper::collect(&fx.dir).unwrap();
    for item in &offered {
        assert!(
            !item.item.key.contains("remote-access") && !item.item.key.contains("link-start"),
            "remote access isn't backed up: {}",
            item.item.key
        );
    }

    // The whole setting again without the token: the token stays.
    let r = call(addr, "PUT", PATH, None, Some(with_ddns(None))).await;
    let v = ok(&r, 200, "token left out");
    assert_eq!(v["settings"]["ddns"]["tokenSet"], true, "kept: {v}");

    // A stale If-Match is refused, nothing changed.
    let r = crate::common::http(
        addr,
        "PUT",
        PATH,
        &[("If-Match", "\"0000\"")],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    let g = get_json_auth(addr, PATH, None).await;
    assert_eq!(g["settings"]["ddns"]["provider"], "dyndns2");

    // The public addresses (Vesper's): the Site Manager starts again with them.
    let mut want = with_ddns(None);
    want["publicUrls"] = json!([
        "idn://site-a.example.invalid:29206",
        "wss://link.example.invalid/idn/link"
    ]);
    let r = call(addr, "PUT", PATH, None, Some(want)).await;
    let v = ok(&r, 200, "public addresses");
    assert_eq!(
        v["restarting"], true,
        "answered first, the link restarts after: {v}"
    );
    assert_eq!(
        v["settings"]["publicUrls"][1], "wss://link.example.invalid/idn/link",
        "{v}"
    );
    let v = until_link(addr, |s| {
        s["publicUrls"]
            == json!([
                "idn://site-a.example.invalid:29206",
                "wss://link.example.invalid/idn/link"
            ])
    })
    .await;
    assert_eq!(v["status"]["running"], true, "{v}");
    assert!(v.get("restarting").is_none(), "a GET doesn't say it: {v}");
    assert_eq!(
        v["settings"]["ddns"]["tokenSet"], true,
        "the Site Manager kept its setting"
    );
    let saved = std::fs::read_to_string(fx.dir.join("machine/link-start.json")).unwrap();
    assert!(
        saved.contains("wss://link.example.invalid/idn/link"),
        "{saved}"
    );

    // Kept over a restart: the Site Manager's setting and Vesper's addresses.
    let port = v["status"]["httpPort"].as_u64().unwrap() as u16;
    server.shutdown().await.unwrap();
    assert!(!link_answers(port).await, "stopped with the server");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let v = get_json_auth(addr, PATH, None).await;
    assert_eq!(v["settings"]["ddns"]["provider"], "dyndns2", "{v}");
    assert_eq!(v["settings"]["ddns"]["tokenSet"], true);
    assert_eq!(
        v["settings"]["publicUrls"][1],
        "wss://link.example.invalid/idn/link"
    );
    assert_eq!(v["status"]["running"], true, "{v}");

    // Everything off: the link runs on for the LAN.
    let r = call(addr, "PUT", PATH, None, Some(json!({}))).await;
    let v = ok(&r, 200, "off");
    assert_eq!(v["settings"]["ddns"]["provider"], "off");
    assert_eq!(v["settings"]["quicPublic"], json!([]));
    assert_eq!(v["restarting"], true, "the addresses went: {v}");
    let v = until_link(addr, |s| s["publicUrls"] == json!([])).await;
    let port = v["status"]["httpPort"].as_u64().unwrap() as u16;
    assert!(link_answers(port).await, "the LAN's link answers");
    // The tunnel is noted for the Launcher: off.
    let noted = std::fs::read_to_string(fx.dir.join("machine/remote-access-tunnel.json")).unwrap();
    assert!(noted.contains("\"off\""), "{noted}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vespers_old_remote_access_files_are_deleted_at_start() {
    let fx = fixture("remote-access-old-files");
    let machine = fx.dir.join("machine");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("remote-access.json"),
        json!({"enabled": true, "publicUrls": ["idn://old.example.invalid:29206"]}).to_string(),
    )
    .unwrap();
    std::fs::write(
        machine.join("remote-access-secrets.json"),
        json!({"ddnsToken": "old-secret"}).to_string(),
    )
    .unwrap();
    let server = start_site(&fx, true).await;
    assert!(!machine.join("remote-access.json").exists());
    assert!(!machine.join("remote-access-secrets.json").exists());
    let v = get_json_auth(server.addr, PATH, None).await;
    assert_eq!(
        v["settings"]["publicUrls"],
        json!([]),
        "nothing taken from them: {v}"
    );
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_the_site_manager_it_answers_unavailable() {
    let fx = fixture("remote-access-off");
    let server = start_with(&fx, true, SiteConfig::off()).await;
    let r = call(server.addr, "GET", PATH, None, None).await;
    assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
    let r = call(
        server.addr,
        "PUT",
        PATH,
        None,
        Some(with_ddns(Some(DDNS_SECRET))),
    )
    .await;
    assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
    assert!(!vesper_machine_files(&fx.dir).contains(DDNS_SECRET));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_pc_sees_it_only_admins_change_it() {
    let fx = fixture("remote-access-roles");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let pc = pair(&server, "Booth PC").await;
    operator_pcs(addr, None).await;
    // An Operator PC reads it (Oriel shows it read-only), without any token.
    let r = call(addr, "GET", PATH, Some(&pc), None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert!(v["settings"]["ddns"].get("token").is_none(), "{v}");
    assert!(v["status"]["machines"].is_array(), "{v}");
    let r = call(
        addr,
        "PUT",
        PATH,
        Some(&pc),
        Some(with_ddns(Some(DDNS_SECRET))),
    )
    .await;
    assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    let v = get_json_auth(addr, PATH, None).await;
    assert_eq!(v["settings"]["ddns"]["provider"], "off", "nothing changed");
    let audit = get_json_auth(addr, "/api/v1/site/audit", None).await;
    assert!(
        audit.to_string().contains("remoteAccess"),
        "the refusal is audited: {audit}"
    );
    server.shutdown().await.unwrap();
}

/// One HTTP/1.1 request over a link stream to the server's `vesper.api` handler; the answer's
/// status and body.
async fn over_link(server: &RunningServer, req: String) -> (u16, String) {
    let handler = server
        .shared
        .site
        .link_api()
        .expect("the server registered its API for the link");
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    let (rd, wr) = tokio::io::split(theirs);
    let stream = idn_link::stream::LinkStream::new(Box::new(wr), Box::new(rd), None, None);
    handler(idn_site_manager::link::server::StreamIncoming {
        machine: "ab".repeat(32),
        name: "Laptop".into(),
        service: protocol::LINK_API_SERVICE.into(),
        payload: json!({}),
        stream,
    });
    let mut ours = ours;
    ours.write_all(req.as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), ours.read_to_end(&mut resp))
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_vesper_api_over_a_link_stream() {
    let fx = fixture("remote-access-api");
    // The server trusts its own machine: a request over the link still isn't that.
    let server = start_site(&fx, true).await;
    let req = |path: &str, auth: Option<&str>| {
        let auth = auth
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Connection: close\r\n\r\n")
    };
    let (status, text) = over_link(&server, req("/api/v1/server", None)).await;
    assert_eq!(status, 200, "{text}");
    let id = server.shared.auth.identity().id.to_string();
    assert!(text.contains(&id), "this server answered: {text}");
    let (status, text) = over_link(&server, req(PATH, None)).await;
    assert_eq!(status, 401, "not the server machine over the link: {text}");
    // A paired client's key works over the link as over TCP.
    let pc = pair(&server, "Laptop").await;
    let (status, text) = over_link(&server, req("/api/v1/site", Some(&pc))).await;
    assert_eq!(status, 200, "{text}");
    server.shutdown().await.unwrap();
}

/// `GET` remote access until its status passes `want` (the link restarted after a `PUT`
/// answered `restarting`; `503` while the Site Manager starts again).
async fn until_link(
    addr: std::net::SocketAddr,
    want: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let r = call(addr, "GET", PATH, None, None).await;
        if r.status == 200 {
            let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
            if v["status"]["running"] == true && want(&v["status"]) {
                return v;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the link didn't restart: {}",
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// IDN's helper programs built by `packaging/idn-helpers.sh linux-x64`: `VESPER_IDN_PROGRAMS`,
/// else `target/idn-helpers/linux-x64/bin` (`None` when `idn-codec` isn't there).
fn built_idn_helpers() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os(vesper_idn_host::programs::ENV)
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let target = option_env!("CARGO_TARGET_DIR").map_or_else(
                || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
                std::path::PathBuf::from,
            );
            target.join("idn-helpers/linux-x64/bin")
        });
    dir.join(vesper_idn_host::programs::exe_name("idn-codec"))
        .is_file()
        .then_some(dir)
}

/// Site media (the Site Manager's gateway: pictures and sound for machines off site) runs
/// IDN's `idn-codec` from IDN's programs folder; on a machine without it, the status says so
/// plainly instead of running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn site_media_says_when_idn_codec_is_missing() {
    // The test program's own folder is IDN's programs folder here: no idn-codec in it.
    let folder = vesper_idn_host::programs::dir().expect("IDN's programs folder");
    if folder
        .join(vesper_idn_host::programs::exe_name("idn-codec"))
        .is_file()
    {
        eprintln!("SKIPPED: {} has idn-codec", folder.display());
        return;
    }
    let fx = fixture("remote-access-site-media-missing");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let r = call(
        addr,
        "PUT",
        PATH,
        None,
        Some(json!({"siteMedia": {"on": true}})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let v = until_link(addr, |s| {
        s["siteMedia"]["on"] == true && s["siteMedia"]["error"].is_string()
    })
    .await;
    let m = &v["status"]["siteMedia"];
    assert_eq!(m["running"], false, "{v}");
    assert!(
        m["error"].as_str().unwrap().contains("idn-codec"),
        "says idn-codec is missing: {v}"
    );
    server.shutdown().await.unwrap();
}

/// With the helpers built (`packaging/idn-helpers.sh linux-x64`) and their folder as IDN's
/// programs folder (as the package's `/usr/lib/vesper/idn/bin`), site media's gateway is
/// started from there: it runs, or (here, where the test server hosts no IDN Node, so the
/// machine has no site identity) it starts and ends saying why in IDN's words, never that
/// `idn-codec` is missing. Skipped, saying so, when they aren't built. Needs a test process of
/// its own (nextest): IDN takes the first programs folder a process sets.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn site_media_runs_idn_codec_from_the_programs_folder() {
    let Some(dir) = built_idn_helpers() else {
        eprintln!(
            "SKIPPED: IDN's helpers aren't built (packaging/idn-helpers.sh linux-x64, or {} naming \
             a folder with idn-codec)",
            vesper_idn_host::programs::ENV
        );
        return;
    };
    if !vesper_idn_host::programs::set(&dir) {
        eprintln!(
            "SKIPPED: this process has IDN's programs folder set already ({:?}); run it with \
             cargo nextest (a process per test)",
            vesper_idn_host::programs::dir()
        );
        return;
    }
    let fx = fixture("remote-access-site-media");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let r = call(
        addr,
        "PUT",
        PATH,
        None,
        Some(json!({"siteMedia": {"on": true}})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let v = until_link(addr, |s| {
        s["siteMedia"]["running"] == true || s["siteMedia"]["error"].is_string()
    })
    .await;
    let m = &v["status"]["siteMedia"];
    let error = m["error"].as_str().unwrap_or_default();
    assert!(
        m["running"] == true || error.contains("gateway"),
        "the gateway was started: {v}"
    );
    assert!(!error.contains("idn-codec"), "idn-codec was found: {v}");
    eprintln!("site media: running {}, {error}", m["running"]);
    server.shutdown().await.unwrap();
}
