//! Vesper's releases on GitHub in the site's update channel (`docs/PACKAGING.md`, "Releases"),
//! against a fake GitHub (synthetic releases signed by a throwaway key, passed as an extra
//! update key): new releases for the site's products and platforms come in by themselves, the
//! channel and the off switch, a refused signature, the rate limit, the catalogue and "Add
//! app" queued for a machine.
//!
//! ```text
//! sg render -c "cargo test -p vesper-server --test server releases::"
//! ```

use crate::common::*;
use serde_json::{Value, json};
use vesper_releases::fake::FakeGitHub;
use vesper_server::{RunningServer, ServerConfig, start};

const LINUX: &str = "linux-x86_64";
const WINDOWS: &str = "windows-x86_64";

async fn start_with(fx: &Fixture, fake: &FakeGitHub) -> RunningServer {
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        mdns: false,
        site: vesper_server::site::SiteConfig::off(),
        update_keys: vec![fake.public_key()],
        github_api: Some(fake.api()),
        github_tick: std::time::Duration::from_millis(50),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    // The check at start (when on) ends first.
    idle(&server).await;
    server
}

/// Waits until no check is running or asked for.
async fn idle(server: &RunningServer) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let g = github(server).await;
        if g["checking"] == json!(false)
            && (g["lastCheck"].is_string() || g["settings"]["enabled"] == json!(false))
        {
            return g;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the check didn't end: {g}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// A machine's Launcher reports (as the server machine: trusted here).
async fn report(
    server: &RunningServer,
    id: &str,
    name: &str,
    platform: &str,
    roles: &[&str],
    products: Value,
) {
    let body = json!({
        "machineId": id, "machineName": name, "launcherVersion": "0.1.1", "platform": platform,
        "roles": roles, "products": products, "health": {"cpus": 4, "gpus": []},
    });
    let r = http(
        server.addr,
        "PUT",
        &format!("/api/v1/updates/launchers/{id}"),
        &[],
        Some(body),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json());
}

async fn github(server: &RunningServer) -> Value {
    get_json(server.addr, "/api/v1/updates/github").await
}

async fn set(server: &RunningServer, settings: Value) -> Resp {
    http(
        server.addr,
        "PUT",
        "/api/v1/updates/github",
        &[],
        Some(settings),
    )
    .await
}

/// Checks now and waits for the check to end; its status.
async fn check(server: &RunningServer) -> Value {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/updates/github/check",
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 202, "{}", r.json());
    assert_eq!(r.json()["checking"], json!(true));
    idle(server).await
}

async fn packages(server: &RunningServer) -> Vec<(String, String, String, String)> {
    get_json(server.addr, "/api/v1/updates/packages")
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["product"].as_str().unwrap().to_string(),
                p["version"].as_str().unwrap().to_string(),
                p["platform"].as_str().unwrap().to_string(),
                p["source"].as_str().unwrap_or("upload").to_string(),
            )
        })
        .collect()
}

fn site() -> FakeGitHub {
    let fake = FakeGitHub::start();
    fake.release(
        "server-v0.2.0",
        "0.2.0",
        false,
        &[
            (
                "vesper",
                LINUX,
                "vesper_0.2.0-2_amd64.deb",
                b"synthetic server 0.2.0 linux",
            ),
            (
                "vesper",
                WINDOWS,
                "vesper-server-0.2.0-setup.exe",
                b"synthetic server 0.2.0 win",
            ),
        ],
    );
    fake.release(
        "server-v0.3.0-beta1",
        "0.3.0-beta1",
        true,
        &[(
            "vesper",
            LINUX,
            "vesper_0.3.0-beta1-2_amd64.deb",
            b"synthetic server beta",
        )],
    );
    fake.release(
        "oriel-v0.2.0",
        "0.2.0",
        false,
        &[(
            "vesper-oriel",
            LINUX,
            "vesper-oriel_0.2.0_amd64.deb",
            b"synthetic oriel",
        )],
    );
    fake
}

#[tokio::test(flavor = "multi_thread")]
async fn new_github_releases_come_into_the_sites_channel() {
    let fx = fixture("releases-channel");
    let fake = site();
    let server = start_with(&fx, &fake).await;
    let settings = json!({"enabled": true, "repository": "example/vesper", "channel": "stable", "intervalHours": 6});
    assert_eq!(
        set(
            &server,
            json!({"enabled": true, "repository": "nope", "channel": "stable", "intervalHours": 6})
        )
        .await
        .status,
        400
    );
    assert_eq!(set(&server, json!({"enabled": true, "repository": "example/vesper", "channel": "stable", "intervalHours": 0})).await.status, 400);
    assert_eq!(set(&server, settings.clone()).await.status, 200);
    // A Windows machine runs the server too: its platform is looked for as well.
    report(&server, "m-lobby", "Lobby PC", WINDOWS, &["presentation"], json!([
        {"product": "vesper", "name": "Vesper", "version": "0.1.0", "state": "running", "restarts": 0}
    ])).await;
    let g = check(&server).await;
    assert_eq!(g["error"], Value::Null, "{g}");
    assert!(g["lastSuccess"].is_string(), "{g}");
    let mut have = packages(&server).await;
    have.sort();
    let this = vesper_launcher::package::this_platform();
    let want_linux = this == LINUX;
    assert!(
        have.contains(&(
            "vesper".into(),
            "0.2.0".into(),
            WINDOWS.into(),
            "github".into()
        )),
        "{have:?}"
    );
    if want_linux {
        assert!(
            have.contains(&(
                "vesper".into(),
                "0.2.0".into(),
                LINUX.into(),
                "github".into()
            )),
            "{have:?}"
        );
    }
    // Only what the site has: no Oriel, and no beta on the stable channel.
    assert!(
        !have
            .iter()
            .any(|p| p.0 == "vesper-oriel" || p.1.contains("beta")),
        "{have:?}"
    );
    assert_eq!(g["added"].as_array().unwrap().len(), have.len(), "{g}");
    // The machine's Launcher is told about it like an upload.
    let l = get_json(server.addr, "/api/v1/updates/launchers").await;
    assert_eq!(l[0]["updates"][0]["version"], json!("0.2.0"), "{l}");

    // The next check sends the list's ETag: nothing changed, nothing downloaded again.
    let downloads = fake
        .requests()
        .iter()
        .filter(|r| r.path.ends_with(".deb") || r.path.ends_with(".exe"))
        .count();
    check(&server).await;
    let listings = fake.listings();
    assert_eq!(listings.last().unwrap().status, 304, "{listings:?}");
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|r| r.path.ends_with(".deb") || r.path.ends_with(".exe"))
            .count(),
        downloads
    );

    // The beta channel takes the pre-release (where the site's platform has it).
    let mut beta = settings.clone();
    beta["channel"] = json!("beta");
    assert_eq!(set(&server, beta).await.status, 200);
    check(&server).await;
    if want_linux {
        assert!(packages(&server).await.iter().any(|p| p.1 == "0.3.0-beta1"));
    }

    // A release whose package is signed by another key is refused and named.
    let stranger = vesper_launcher::sign::TestSigner::generate();
    let bytes = b"synthetic server 0.4.0";
    let comment = format!("vesper-package product=vesper version=0.4.0 platform={WINDOWS}");
    fake.raw_release(
        "server-v0.4.0",
        false,
        false,
        vec![
            ("v4.exe".into(), bytes.to_vec()),
            ("v4.exe.minisig".into(), stranger.sign(&vesper_launcher::sign::Hasher::bytes(bytes), &comment).into_bytes()),
            ("manifest.json".into(), serde_json::to_vec(&json!({"assets": [{"product": "vesper", "platform": WINDOWS, "file": "v4.exe"}]})).unwrap()),
        ],
    );
    let g = check(&server).await;
    assert!(
        g["error"].as_str().unwrap_or_default().contains("refused"),
        "{g}"
    );
    assert!(!packages(&server).await.iter().any(|p| p.1 == "0.4.0"));

    // GitHub's rate limit: said, and not asked again until it ends.
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    fake.rate_limit(Some(reset));
    let g = check(&server).await;
    assert!(
        g["error"]
            .as_str()
            .unwrap_or_default()
            .contains("rate limit"),
        "{g}"
    );
    let asked = fake.listings().len();
    fake.rate_limit(None);
    check(&server).await;
    assert_eq!(
        fake.listings().len(),
        asked,
        "nothing is sent while the limit lasts"
    );

    // The off switch.
    let mut off = settings.clone();
    off["enabled"] = json!(false);
    assert_eq!(set(&server, off).await.status, 200);
    let r = http(
        server.addr,
        "POST",
        "/api/v1/updates/github/check",
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 409);
    assert_eq!(github(&server).await["settings"]["enabled"], json!(false));
    // Kept across a restart.
    server.shutdown().await.unwrap();
    let server = start_with(&fx, &fake).await;
    assert_eq!(github(&server).await["settings"]["enabled"], json!(false));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn add_app_is_queued_for_a_machine_that_can_run_it() {
    let fx = fixture("releases-add-app");
    let fake = site();
    let server = start_with(&fx, &fake).await;
    assert_eq!(
        set(&server, json!({"enabled": true, "repository": "example/vesper", "channel": "stable", "intervalHours": 6})).await.status,
        200
    );
    check(&server).await;
    report(&server, "m-chapel", "Chapel Box", LINUX, &["display"], json!([
        {"product": "vesper-idn-node", "name": "IDN Node (bundled)", "version": "0.3.8~beta18", "state": "running", "restarts": 0}
    ])).await;

    let all = get_json(server.addr, "/api/v1/updates/catalogue").await;
    let ids: Vec<&str> = all["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["product"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"vesper") && ids.contains(&"vesper-oriel"),
        "{all}"
    );
    // A display box: not the Vesper server.
    let cat = get_json(server.addr, "/api/v1/updates/catalogue?machine=m-chapel").await;
    let ids: Vec<&str> = cat["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["product"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["vesper-oriel"], "{cat}");
    assert_eq!(cat["products"][0]["stable"], json!("0.2.0"));
    assert_eq!(cat["products"][0]["sources"], json!(["github"]));

    let path = "/api/v1/updates/launchers/m-chapel/actions";
    let queue = |body: Value| http(server.addr, "POST", path, &[], Some(body));
    let r = queue(json!({"type": "install", "product": "vesper", "version": "0.2.0"})).await;
    assert_eq!(r.status, 409, "{}", r.json());
    let r = queue(json!({"type": "install", "product": "vesper-oriel", "version": "9.9.9"})).await;
    assert_eq!(r.status, 409, "{}", r.json());
    let r =
        queue(json!({"type": "install", "product": "vesper-idn-node", "version": "0.3.8~beta18"}))
            .await;
    assert_eq!(r.status, 409, "{}", r.json());
    let r = queue(json!({"type": "install", "product": "vesper-oriel", "version": "0.2.0"})).await;
    assert_eq!(r.status, 202, "{}", r.json());
    assert_eq!(
        r.json()["pending"],
        json!([{"type": "install", "product": "vesper-oriel", "version": "0.2.0"}])
    );
    // Only GitHub had it: the server brings it into the channel for the machine.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !packages(&server)
        .await
        .iter()
        .any(|p| p.0 == "vesper-oriel" && p.2 == LINUX)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "Oriel didn't come into the channel"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // The machine's Launcher gets the install with its next report.
    let body = json!({
        "machineId": "m-chapel", "machineName": "Chapel Box", "launcherVersion": "0.1.1", "platform": LINUX,
        "roles": ["display"], "products": [], "health": {"cpus": 4, "gpus": []},
    });
    let r = http(
        server.addr,
        "PUT",
        "/api/v1/updates/launchers/m-chapel",
        &[],
        Some(body),
    )
    .await;
    assert_eq!(
        r.json()["actions"],
        json!([{"type": "install", "product": "vesper-oriel", "version": "0.2.0"}])
    );
    server.shutdown().await.unwrap();
}

/// Back on the stable channel after betas came in: the stable release brought in stays in the
/// channel (it is older than the betas, but never pruned as it comes in), and isn't
/// downloaded again at the next check (R8 H02-2, R1-1).
#[tokio::test(flavor = "multi_thread")]
async fn a_stable_release_older_than_the_betas_stays_in_the_channel() {
    let fx = fixture("releases-back-to-stable");
    let fake = FakeGitHub::start();
    let win = |tag: &str, version: &str, beta: bool, bytes: &[u8]| {
        fake.release(
            tag,
            version,
            beta,
            &[(
                "vesper",
                WINDOWS,
                &format!("vesper-server-{version}-setup.exe"),
                bytes,
            )],
        )
    };
    win("server-v0.2.0", "0.2.0", false, b"synthetic server 0.2.0");
    win(
        "server-v0.3.0-beta1",
        "0.3.0-beta1",
        true,
        b"synthetic beta 1",
    );
    let server = start_with(&fx, &fake).await;
    report(&server, "m-lobby", "Lobby PC", WINDOWS, &["presentation"], json!([
        {"product": "vesper", "name": "Vesper", "version": "0.1.0", "state": "running", "restarts": 0}
    ])).await;
    let settings = |channel: &str| json!({"enabled": true, "repository": "example/vesper", "channel": channel, "intervalHours": 6});
    let windows = |all: Vec<(String, String, String, String)>| -> Vec<String> {
        let mut v: Vec<String> = all
            .into_iter()
            .filter(|p| p.0 == "vesper" && p.2 == WINDOWS)
            .map(|p| p.1)
            .collect();
        v.sort();
        v
    };
    assert_eq!(set(&server, settings("beta")).await.status, 200);
    check(&server).await;
    win(
        "server-v0.3.0-beta2",
        "0.3.0-beta2",
        true,
        b"synthetic beta 2",
    );
    check(&server).await;
    assert_eq!(
        windows(packages(&server).await),
        ["0.3.0-beta1", "0.3.0-beta2"]
    );

    assert_eq!(set(&server, settings("stable")).await.status, 200);
    let g = check(&server).await;
    assert_eq!(g["error"], Value::Null, "{g}");
    assert_eq!(
        windows(packages(&server).await),
        ["0.2.0", "0.3.0-beta1", "0.3.0-beta2"],
        "the stable release stays"
    );
    let downloads = || {
        fake.requests()
            .iter()
            .filter(|r| r.path.ends_with("vesper-server-0.2.0-setup.exe"))
            .count()
    };
    let before = downloads();
    check(&server).await;
    assert_eq!(downloads(), before, "not downloaded again");
    assert!(windows(packages(&server).await).contains(&"0.2.0".to_string()));
    server.shutdown().await.unwrap();
}

/// A tag can't hold a signed `~`: once the package is in the channel, the catalogue offers the
/// channel's spelling and an "Add app" with the tag's spelling is queued as the package is
/// signed, which the Launcher finds in the channel (R8 X1-3, X3-5).
#[tokio::test(flavor = "multi_thread")]
async fn add_app_queues_the_version_as_the_channels_package_is_signed() {
    let fx = fixture("releases-tilde");
    let fake = FakeGitHub::start();
    fake.release(
        "oriel-v0.3.0-beta1",
        "0.3.0~beta1",
        true,
        &[(
            "vesper-oriel",
            LINUX,
            "vesper-oriel_0.3.0.beta1_amd64.deb",
            b"synthetic oriel",
        )],
    );
    let server = start_with(&fx, &fake).await;
    // A machine running an older Oriel: the server looks for Oriel on Linux.
    report(&server, "m-stage", "Stage PC", LINUX, &["presentation"], json!([
        {"product": "vesper-oriel", "name": "Vesper Oriel", "version": "0.2.0", "state": "running", "restarts": 0}
    ])).await;
    report(
        &server,
        "m-chapel",
        "Chapel Box",
        LINUX,
        &["display"],
        json!([]),
    )
    .await;
    assert_eq!(
        set(&server, json!({"enabled": true, "repository": "example/vesper", "channel": "beta", "intervalHours": 6})).await.status,
        200
    );
    let g = check(&server).await;
    assert_eq!(g["error"], Value::Null, "{g}");
    assert!(
        packages(&server).await.contains(&(
            "vesper-oriel".into(),
            "0.3.0~beta1".into(),
            LINUX.into(),
            "github".into()
        )),
        "{:?}",
        packages(&server).await
    );
    let cat = get_json(server.addr, "/api/v1/updates/catalogue?machine=m-chapel").await;
    let oriel = cat["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["product"] == "vesper-oriel")
        .cloned()
        .unwrap_or_else(|| panic!("{cat}"));
    assert_eq!(oriel["stable"], json!("0.3.0~beta1"), "{oriel}");
    let r = http(
        server.addr,
        "POST",
        "/api/v1/updates/launchers/m-chapel/actions",
        &[],
        Some(json!({"type": "install", "product": "vesper-oriel", "version": "0.3.0-beta1"})),
    )
    .await;
    assert_eq!(r.status, 202, "{}", r.json());
    assert_eq!(
        r.json()["pending"],
        json!([{"type": "install", "product": "vesper-oriel", "version": "0.3.0~beta1"}])
    );
    // An update named with the tag's spelling, too.
    let r = http(
        server.addr,
        "POST",
        "/api/v1/updates/launchers/m-stage/actions",
        &[],
        Some(json!({"type": "update", "product": "vesper-oriel", "version": "0.3.0-beta1"})),
    )
    .await;
    assert_eq!(r.status, 202, "{}", r.json());
    assert_eq!(
        r.json()["pending"],
        json!([{"type": "update", "product": "vesper-oriel", "version": "0.3.0~beta1"}])
    );
    server.shutdown().await.unwrap();
}

/// The IDN Node package the Launcher bundled before 0.2.0 is retired (the server hosts the
/// machine's Node): a newer release on its old GitHub line isn't brought in for a machine that
/// still has the package, a package of it already in the channel stays listed (named as
/// retired), and "Add app" neither offers nor installs it.
#[tokio::test(flavor = "multi_thread")]
async fn the_retired_idn_node_is_listed_but_never_offered() {
    let fx = fixture("releases-retired-node");
    let fake = FakeGitHub::start();
    fake.release(
        "idn-node-v0.3.8-beta23",
        "0.3.8~beta23",
        true,
        &[(
            "vesper-idn-node",
            LINUX,
            "vesper-idn-node_0.3.8.beta23-1_amd64.deb",
            b"synthetic idn node",
        )],
    );
    let server = start_with(&fx, &fake).await;
    // An earlier release's package, uploaded by an admin before the Node was retired.
    let bytes = b"synthetic idn node 22";
    let sig = fake.sign(bytes, "vesper-idn-node", "0.3.8~beta22", LINUX);
    let h = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sig);
    let r = http_bytes(
        server.addr,
        "POST",
        "/api/v1/updates/packages?file=vesper-idn-node_0.3.8~beta22-1_amd64.deb",
        &[("X-Vesper-Signature", h.as_str())],
        bytes,
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json());
    // A display box set up the old way: it reports its Node package.
    report(&server, "m-chapel", "Chapel Box", LINUX, &["display"], json!([
        {"product": "vesper-idn-node", "name": "IDN Node (bundled)", "version": "0.3.8~beta22", "state": "running", "restarts": 0}
    ])).await;
    assert_eq!(
        set(&server, json!({"enabled": true, "repository": "example/vesper", "channel": "beta", "intervalHours": 6})).await.status,
        200
    );
    let g = check(&server).await;
    assert_eq!(g["error"], Value::Null, "{g}");
    assert_eq!(
        packages(&server).await,
        [(
            "vesper-idn-node".to_string(),
            "0.3.8~beta22".to_string(),
            LINUX.to_string(),
            "upload".to_string()
        )],
        "only the uploaded package: nothing brought in from the retired line"
    );
    for q in ["", "?machine=m-chapel"] {
        let cat = get_json(server.addr, &format!("/api/v1/updates/catalogue{q}")).await;
        assert!(
            !cat["products"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["product"] == "vesper-idn-node"),
            "{cat}"
        );
    }
    let r = http(
        server.addr,
        "POST",
        "/api/v1/updates/launchers/m-chapel/actions",
        &[],
        Some(json!({"type": "install", "product": "vesper-idn-node", "version": "0.3.8~beta22"})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", r.json());
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("retired"),
        "{}",
        r.json()
    );
    server.shutdown().await.unwrap();
}

/// "Add app" offers and accepts only a version that has a package for the machine's platform:
/// a newer release for Linux only isn't offered to a Windows machine (R8 X1-1).
#[tokio::test(flavor = "multi_thread")]
async fn add_app_offers_the_machines_platform_its_own_version() {
    let fx = fixture("releases-per-platform");
    let fake = site();
    fake.release(
        "server-v0.2.5",
        "0.2.5",
        false,
        &[(
            "vesper",
            LINUX,
            "vesper_0.2.5-1_amd64.deb",
            b"synthetic server 0.2.5 linux",
        )],
    );
    let server = start_with(&fx, &fake).await;
    assert_eq!(
        set(&server, json!({"enabled": true, "repository": "example/vesper", "channel": "stable", "intervalHours": 6})).await.status,
        200
    );
    report(
        &server,
        "m-lobby",
        "Lobby PC",
        WINDOWS,
        &["presentation"],
        json!([]),
    )
    .await;
    check(&server).await;
    let cat = get_json(server.addr, "/api/v1/updates/catalogue?machine=m-lobby").await;
    let server_entry = cat["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["product"] == "vesper")
        .cloned()
        .unwrap_or_else(|| panic!("{cat}"));
    assert_eq!(server_entry["stable"], json!("0.2.0"), "{cat}");
    assert_eq!(server_entry["platforms"], json!([WINDOWS]));
    // Every platform: the newest of any.
    let all = get_json(server.addr, "/api/v1/updates/catalogue").await;
    let v = all["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["product"] == "vesper")
        .cloned()
        .unwrap();
    assert_eq!(v["stable"], json!("0.2.5"), "{all}");
    assert_eq!(v["platforms"], json!([LINUX, WINDOWS]));

    let path = "/api/v1/updates/launchers/m-lobby/actions";
    let queue = |body: Value| http(server.addr, "POST", path, &[], Some(body));
    let r = queue(json!({"type": "install", "product": "vesper", "version": "0.2.5"})).await;
    assert_eq!(r.status, 409, "{}", r.json());
    let r = queue(json!({"type": "install", "product": "vesper", "version": "0.2.0"})).await;
    assert_eq!(r.status, 202, "{}", r.json());
    server.shutdown().await.unwrap();
}

/// "Add app" for a package only GitHub has: the install waits on the server until the package
/// is in the channel, instead of reaching the Launcher before it (R8 H02-3); one install per
/// product is queued, the newer request replacing the older (R8 H02-6); a Launcher from before
/// "Add app" is refused, since it can't read the action (R8 X1-2).
#[tokio::test(flavor = "multi_thread")]
async fn add_app_waits_for_its_package_and_for_a_launcher_that_can_add() {
    let fx = fixture("releases-add-app-hold");
    let fake = site();
    let server = start_with(&fx, &fake).await;
    assert_eq!(
        set(&server, json!({"enabled": true, "repository": "example/vesper", "channel": "stable", "intervalHours": 6})).await.status,
        200
    );
    check(&server).await;
    let launcher = |version: &str| {
        json!({
            "machineId": "m-chapel", "machineName": "Chapel Box", "launcherVersion": version,
            "platform": LINUX, "roles": ["display"], "products": [], "health": {"cpus": 4, "gpus": []},
        })
    };
    let put = |body: Value| {
        http(
            server.addr,
            "PUT",
            "/api/v1/updates/launchers/m-chapel",
            &[],
            Some(body),
        )
    };
    let path = "/api/v1/updates/launchers/m-chapel/actions";
    let queue = |body: Value| http(server.addr, "POST", path, &[], Some(body));
    let oriel = json!({"type": "install", "product": "vesper-oriel", "version": "0.2.0"});

    // The first Launcher had no "Add app".
    assert_eq!(put(launcher("0.1.0")).await.status, 200);
    let r = queue(oriel.clone()).await;
    assert_eq!(r.status, 409, "{}", r.json());
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("update it"),
        "{}",
        r.json()
    );

    // GitHub can't be reached now: the package doesn't come in, and the install waits.
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    fake.rate_limit(Some(reset));
    assert_eq!(put(launcher("0.1.1")).await.status, 200);
    let r = queue(json!({"type": "install", "product": "vesper-oriel", "version": "0.1.9"})).await;
    assert_eq!(r.status, 409, "GitHub has no 0.1.9: {}", r.json());
    let r = queue(oriel.clone()).await;
    assert_eq!(r.status, 202, "{}", r.json());
    let r = queue(oriel.clone()).await;
    assert_eq!(r.status, 202, "{}", r.json());
    assert_eq!(
        r.json()["pending"],
        json!([oriel]),
        "one install per product"
    );
    idle(&server).await;
    let r = put(launcher("0.1.1")).await;
    assert_eq!(
        r.json()["actions"],
        json!([]),
        "held while the package isn't in the channel"
    );
    let l = get_json(server.addr, "/api/v1/updates/launchers").await;
    assert_eq!(l[0]["pending"], json!([oriel]), "{l}");

    // GitHub again (a new client: the old one waits the limit out): the package comes in,
    // and the install goes out with the next report.
    fake.rate_limit(None);
    assert_eq!(
        set(&server, json!({"enabled": true, "repository": "example/vesper-again", "channel": "stable", "intervalHours": 6})).await.status,
        200
    );
    let g = idle(&server).await;
    assert!(
        packages(&server)
            .await
            .iter()
            .any(|p| p.0 == "vesper-oriel"),
        "{g}"
    );
    let r = put(launcher("0.1.1")).await;
    assert_eq!(r.json()["actions"], json!([oriel]));
    server.shutdown().await.unwrap();
}
