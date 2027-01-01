//! The Launcher end to end on this machine, with a fake product: an update that comes up
//! healthy, one that doesn't (rolled back automatically), a rollback by hand, refused packages
//! and the local API.
//!
//! The fake product is this test binary itself: a package is a shell script that runs it with
//! `fake_product --exact`, which then answers `GET /api/v1/server` with its version.

#![cfg(unix)]

use protocol::{LauncherReport, PcApp, ProductState, UpdateResult};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vesper_launcher::package::{PackageMeta, this_platform};
use vesper_launcher::sign::{Hasher, TestSigner};
use vesper_launcher::{Config, Launcher};

/// The fake product: serves `{"version": …}` on its port when started by a package's script.
#[test]
fn fake_product() {
    let (Ok(port), Ok(version)) = (
        std::env::var("VESPER_FAKE_PRODUCT_PORT"),
        std::env::var("VESPER_FAKE_PRODUCT_VERSION"),
    ) else {
        return; // An ordinary test run.
    };
    let l = std::net::TcpListener::bind(format!("127.0.0.1:{port}")).expect("the port is free");
    for s in l.incoming() {
        let Ok(mut s) = s else { continue };
        let mut buf = [0u8; 2048];
        let _ = s.read(&mut buf);
        let body = format!("{{\"version\":\"{version}\"}}");
        let _ = write!(
            s,
            "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    signer: TestSigner,
    port: u16,
    launcher: Arc<Launcher>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let signer = TestSigner::generate();
    let port = free_port();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "keys": [signer.public().to_text()],
        "roles": ["presentation"],
        "machineName": "test-box",
        "healthTimeoutSecs": 4,
        // (No window installed: the page says so.)
        "uiDir": root.join("ui"),
        "products": [{
            "product": "fake",
            "name": "Fake product",
            "install": {"kind": "dir"},
            "healthUrl": format!("http://127.0.0.1:{port}/api/v1/server"),
        }],
    }))
    .unwrap();
    let launcher = Launcher::open(cfg).unwrap();
    Fixture {
        _dir: dir,
        root,
        signer,
        port,
        launcher,
    }
}

impl Fixture {
    /// A package of version `version`: a script that runs the fake product (or `body`).
    fn package(&self, version: &str, healthy: bool) -> (PathBuf, String) {
        let dir = self.root.join("build").join(version);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fake-product");
        let exe = std::env::current_exe().unwrap();
        let script = if healthy {
            format!(
                "#!/bin/sh\nVESPER_FAKE_PRODUCT_PORT={} VESPER_FAKE_PRODUCT_VERSION={version} exec '{}' fake_product --exact --nocapture --test-threads=1\n",
                self.port,
                exe.display()
            )
        } else {
            // A version that crashes at start.
            "#!/bin/sh\nexit 3\n".to_string()
        };
        std::fs::write(&path, script).unwrap();
        let meta = PackageMeta {
            product: "fake".into(),
            version: version.into(),
            platform: this_platform(),
        };
        let sig = self
            .signer
            .sign(&Hasher::file(&path).unwrap(), &meta.comment());
        (path, sig)
    }

    fn add(&self, version: &str, healthy: bool) {
        let (path, sig) = self.package(version, healthy);
        self.launcher
            .add_package(&path, "fake-product", &sig)
            .unwrap();
    }

    fn report(&self) -> LauncherReport {
        self.launcher.report()
    }
}

fn reported_version(port: u16) -> Option<String> {
    match vesper_launcher::health::probe(
        &format!("http://127.0.0.1:{port}/api/v1/server"),
        std::time::Duration::from_secs(2),
    ) {
        vesper_launcher::health::Probe::Up(v) => v,
        vesper_launcher::health::Probe::Down(_) => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_fails_its_health_check_is_rolled_back() {
    let fx = fixture();
    // First install.
    fx.add("1.0.0", true);
    let o = fx.launcher.update("fake", "1.0.0").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(reported_version(fx.port).as_deref(), Some("1.0.0"));

    // 2.0.0 crashes at start: back to 1.0.0 by itself.
    fx.add("2.0.0", false);
    let o = fx.launcher.update("fake", "2.0.0").await.unwrap();
    assert_eq!(o.result, UpdateResult::RolledBack, "{o:?}");
    assert_eq!(o.from.as_deref(), Some("1.0.0"));
    assert!(o.message.contains("wasn't healthy"), "{}", o.message);
    assert_eq!(reported_version(fx.port).as_deref(), Some("1.0.0"));
    let r = fx.report();
    let p = &r.products[0];
    assert_eq!(p.version.as_deref(), Some("1.0.0"));
    assert_eq!(p.state, ProductState::Running);
    assert!(p.restarts >= 1, "the crashing version was restarted: {p:?}");
    assert_eq!(
        p.last_update.as_ref().unwrap().result,
        UpdateResult::RolledBack
    );

    // 3.0.0 is healthy; then rolled back by hand to 1.0.0.
    fx.add("3.0.0", true);
    let o = fx.launcher.update("fake", "3.0.0").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(reported_version(fx.port).as_deref(), Some("3.0.0"));
    let i = fx.launcher.installed("fake");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("3.0.0"), Some("1.0.0"))
    );
    // Only the current and previous packages are kept.
    let kept: Vec<String> = std::fs::read_dir(fx.root.join("state/packages/fake"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    let o = fx.launcher.rollback("fake").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(reported_version(fx.port).as_deref(), Some("1.0.0"));
    let i = fx.launcher.installed("fake");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("1.0.0"), Some("3.0.0"))
    );

    // The manifest survives a restart of the Launcher.
    fx.launcher.shutdown().await;
    let again = Launcher::open(fx.launcher.config().clone()).unwrap();
    assert_eq!(again.installed("fake").version.as_deref(), Some("1.0.0"));
    assert_eq!(again.machine_id(), fx.launcher.machine_id());
}

/// Marks an update from `from` to `to` as under way in the manifest, as a Launcher stopped
/// (a restart, a power cut) after the installer ran but before the health check ended
/// leaves it.
fn interrupt(fx: &Fixture, from: &str, to: &str) {
    let path = fx.root.join("state/manifest.json");
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let p = &mut m["products"]["fake"];
    assert_eq!(p["version"], from);
    p["inProgress"] = serde_json::json!({"from": from, "to": to});
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_update_is_finished_when_the_launcher_starts() {
    let fx = fixture();
    fx.add("1.0.0", true);
    fx.launcher.update("fake", "1.0.0").await.unwrap();
    fx.add("2.0.0", true);
    fx.launcher.shutdown().await;

    // Interrupted on the way to 2.0.0 (healthy): kept, with 1.0.0 to go back to.
    interrupt(&fx, "1.0.0", "2.0.0");
    let l = Launcher::open(fx.launcher.config().clone()).unwrap();
    l.start_products().await;
    assert_eq!(reported_version(fx.port).as_deref(), Some("2.0.0"));
    let i = l.installed("fake");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("2.0.0"), Some("1.0.0"))
    );
    assert!(i.in_progress.is_none());
    assert_eq!(i.last_update.unwrap().result, UpdateResult::Installed);
    assert_eq!(l.report().products[0].state, ProductState::Running);
    l.shutdown().await;

    // Interrupted on the way to 3.0.0 (crashes): 2.0.0 is put back.
    fx.add("3.0.0", false);
    interrupt(&fx, "2.0.0", "3.0.0");
    let l = Launcher::open(fx.launcher.config().clone()).unwrap();
    l.start_products().await;
    assert_eq!(reported_version(fx.port).as_deref(), Some("2.0.0"));
    let i = l.installed("fake");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("2.0.0"), Some("1.0.0")),
        "a hand rollback goes back to 1.0.0"
    );
    assert!(i.in_progress.is_none());
    assert_eq!(i.last_update.unwrap().result, UpdateResult::RolledBack);
    l.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_install_that_fails_has_nothing_to_go_back_to() {
    let fx = fixture();
    fx.add("1.0.0", false);
    let o = fx.launcher.update("fake", "1.0.0").await.unwrap();
    assert_eq!(o.result, UpdateResult::Failed, "{o:?}");
    assert!(o.message.contains("no earlier version"), "{}", o.message);
    assert_eq!(fx.report().products[0].state, ProductState::Failed);
    fx.launcher.shutdown().await;
}

#[test]
fn bad_packages_are_refused() {
    let fx = fixture();
    // Tampered after signing.
    let (path, sig) = fx.package("1.0.0", true);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"# changed\n")
        .unwrap();
    let e = fx
        .launcher
        .add_package(&path, "fake-product", &sig)
        .unwrap_err();
    assert!(e.to_string().contains("doesn't match"), "{e}");
    // Signed with a key this machine doesn't trust.
    let (path, _) = fx.package("1.0.1", true);
    let meta = PackageMeta {
        product: "fake".into(),
        version: "1.0.1".into(),
        platform: this_platform(),
    };
    let stranger = TestSigner::generate().sign(&Hasher::file(&path).unwrap(), &meta.comment());
    let e = fx
        .launcher
        .add_package(&path, "fake-product", &stranger)
        .unwrap_err();
    assert!(e.to_string().contains("isn't one of"), "{e}");
    // For another platform, or another product.
    for (product, platform, expect) in [
        ("fake", "plan9-mips", "is for plan9-mips"),
        ("other", this_platform().as_str(), "doesn't manage"),
    ] {
        let meta = PackageMeta {
            product: product.into(),
            version: "1.0.2".into(),
            platform: platform.into(),
        };
        let sig = fx
            .signer
            .sign(&Hasher::file(&path).unwrap(), &meta.comment());
        let e = fx
            .launcher
            .add_package(&path, "fake-product", &sig)
            .unwrap_err();
        assert!(e.to_string().contains(expect), "{e}");
    }
    // Nothing was stored, so nothing can be installed.
    assert!(fx.launcher.stored_package("fake", "1.0.0").is_none());
    assert!(!Path::new(&fx.root.join("state/packages/fake/1.0.1")).exists());
}

async fn get(addr: std::net::SocketAddr, path: &str, host: &str) -> (u16, String) {
    send(
        addr,
        &format!("GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n"),
    )
    .await
}

/// Sends `raw` (a whole HTTP/1.0 request): its status and body.
async fn send(addr: std::net::SocketAddr, raw: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(raw.as_bytes()).await.unwrap();
    let mut b = Vec::new();
    s.read_to_end(&mut b).await.unwrap();
    let t = String::from_utf8_lossy(&b).into_owned();
    let status = t.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = t
        .split_once("\r\n\r\n")
        .map(|x| x.1.to_string())
        .unwrap_or_default();
    (status, body)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_local_api_reports_and_answers_only_on_this_machine() {
    let fx = fixture();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(fx.launcher.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let (s, body) = get(
        addr,
        "/launcher/v1/status",
        &format!("127.0.0.1:{}", addr.port()),
    )
    .await;
    assert_eq!(s, 200, "{body}");
    let r: LauncherReport = serde_json::from_str(&body).unwrap();
    assert_eq!(r.machine_name, "test-box");
    assert_eq!(r.roles, ["presentation"]);
    assert_eq!(r.products[0].product, "fake");
    assert_eq!(r.products[0].state, ProductState::Stopped);
    assert!(r.health.cpus >= 1);

    // A page that reached it under another name (DNS rebinding) is refused.
    let (s, _) = get(addr, "/launcher/v1/status", "updates.example.com").await;
    assert_eq!(s, 403);
    let (s, _) = get(addr, "/launcher/v1/products/nothing/logs", "localhost").await;
    assert_eq!(s, 404);
    // The window and the tray's flyout (here not installed: a page says so); the flyout's
    // buttons navigate to `/tray/do/…` (the tray app acts on it; a browser stays on the page).
    let here = format!("127.0.0.1:{}", addr.port());
    for (path, expect) in [
        ("/", "<title>Vesper Launcher</title>"),
        ("/tray", "isn't installed"),
    ] {
        let (s, body) = get(addr, path, &here).await;
        assert_eq!(s, 200, "{path}");
        assert!(body.contains(expect), "{path}");
    }
    let (s, _) = get(addr, "/tray/do/open", &here).await;
    assert_eq!(s, 204);

    // A web page open in a browser on this machine can't act through it: its `fetch()`
    // names it (`Origin`), its `<img>` and form posts are marked (`Sec-Fetch-Site`,
    // `Referer`), and a no-cors post can only send `text/plain`.
    let host = format!("127.0.0.1:{}", addr.port());
    let post = |headers: &str, body: &str| {
        format!(
            "POST /launcher/v1/actions HTTP/1.0\r\nHost: {host}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let rollback = r#"{"type":"rollback","product":"nothing"}"#;
    for headers in [
        "Origin: http://attacker.example\r\nContent-Type: text/plain\r\n",
        "Origin: http://localhost:8080\r\nContent-Type: application/json\r\n",
        "Sec-Fetch-Site: cross-site\r\nContent-Type: application/json\r\n",
        "Referer: http://attacker.example/\r\nContent-Type: application/json\r\n",
    ] {
        let (s, body) = send(addr, &post(headers, rollback)).await;
        assert_eq!(s, 403, "{headers}: {body}");
    }
    let (s, body) = send(addr, &post("Content-Type: text/plain\r\n", rollback)).await;
    assert_eq!(s, 415, "a body that isn't JSON: {body}");
    let (s, _) = send(
        addr,
        &format!(
            "GET /launcher/v1/status HTTP/1.0\r\nHost: {host}\r\nSec-Fetch-Site: cross-site\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(s, 403);
    // A script on the machine (or a URL typed into a browser) is answered.
    let (s, _) = send(
        addr,
        &format!(
            "GET /launcher/v1/status HTTP/1.0\r\nHost: {host}\r\nSec-Fetch-Site: none\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(s, 200);
    let (s, body) = send(
        addr,
        &post(
            "Content-Type: application/json; charset=utf-8\r\n",
            rollback,
        ),
    )
    .await;
    assert_eq!(s, 404, "it reaches the Launcher (no such product): {body}");
}

/// The Launcher's own window (`GET /`, the tray app shows it) is a page of the local API: its
/// requests are same-origin and answered; a page of any other origin still isn't. The setup
/// (roles, the wizard's end) is kept; products start and stop by hand.
#[tokio::test(flavor = "multi_thread")]
async fn the_launchers_own_page_works_and_products_start_and_stop() {
    let fx = fixture();
    fx.add("1.0.0", true);
    let o = fx.launcher.update("fake", "1.0.0").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(fx.launcher.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let host = format!("127.0.0.1:{}", addr.port());
    let own = format!("http://{host}");

    // The page: typed into a browser (or opened by the tray), never framed.
    let (s, body) = send(
        addr,
        &format!("GET / HTTP/1.0\r\nHost: {host}\r\nSec-Fetch-Site: none\r\n\r\n"),
    )
    .await;
    assert_eq!(s, 200);
    assert!(body.contains("<title>Vesper Launcher</title>"));
    let req = |method: &str, path: &str, headers: &str, body: &str| {
        format!(
            "{method} {path} HTTP/1.0\r\nHost: {host}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    // Its own requests: same-origin `fetch()`es (`Origin` on changes, `Referer`).
    let page = format!(
        "Origin: {own}\r\nReferer: {own}/\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\n"
    );
    let (s, body) = send(
        addr,
        &req(
            "GET",
            "/launcher/v1/overview",
            &format!("Referer: {own}/\r\nSec-Fetch-Site: same-origin\r\n"),
            "",
        ),
    )
    .await;
    assert_eq!(s, 200, "{body}");
    let ov: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(ov["setup"]["firstRun"], true);
    assert_eq!(ov["setup"]["join"]["state"], "notJoined");
    assert_eq!(ov["status"]["products"][0]["state"], "running");
    assert_eq!(ov["light"], "ok");
    let (s, body) = send(
        addr,
        &req(
            "PUT",
            "/launcher/v1/setup",
            &page,
            r#"{"roles":["display"],"done":true}"#,
        ),
    )
    .await;
    assert_eq!(s, 200, "{body}");
    // Not a role; a page of another origin (another port on this machine, or a look-alike
    // prefix); a change sent as a form.
    let (s, _) = send(
        addr,
        &req("PUT", "/launcher/v1/setup", &page, r#"{"roles":["dj"]}"#),
    )
    .await;
    assert_eq!(s, 409);
    let (s, _) = send(
        addr,
        &req(
            "PUT",
            "/launcher/v1/setup",
            &page,
            r#"{"roles":["display","presentation"]}"#,
        ),
    )
    .await;
    assert_eq!(s, 409, "a display box runs no Vesper server");
    for headers in [
        "Origin: http://127.0.0.1:1\r\nContent-Type: application/json\r\n".to_string(),
        format!("Origin: {own}0\r\nContent-Type: application/json\r\n"),
        format!("Referer: {own}0/\r\nContent-Type: application/json\r\n"),
        "Sec-Fetch-Site: same-site\r\nContent-Type: application/json\r\n".to_string(),
    ] {
        let (s, body) = send(
            addr,
            &req("PUT", "/launcher/v1/setup", &headers, r#"{"roles":[]}"#),
        )
        .await;
        assert_eq!(s, 403, "{headers}: {body}");
    }
    let (s, _) = send(
        addr,
        &req(
            "DELETE",
            "/launcher/v1/setup/join",
            &format!("Origin: {own}\r\nContent-Type: text/plain\r\n"),
            "",
        ),
    )
    .await;
    assert_eq!(s, 415);

    // Kept over a restart of the Launcher.
    let again = Launcher::open(fx.launcher.config().clone()).unwrap();
    let v = again.setup_view();
    assert!(!v.first_run);
    assert_eq!(v.roles, ["display"]);
    assert_eq!(again.report().roles, ["display"]);

    // Stop by hand: down, shown `stopped` (not failed); Launch: up again.
    let (s, body) = send(
        addr,
        &req("POST", "/launcher/v1/products/fake/stop", &page, "{}"),
    )
    .await;
    assert_eq!(s, 204, "{body}");
    assert_eq!(reported_version(fx.port), None);
    fx.launcher.check().await;
    assert_eq!(fx.report().products[0].state, ProductState::Stopped);
    let (s, body) = send(
        addr,
        &req("POST", "/launcher/v1/products/fake/start", &page, "{}"),
    )
    .await;
    assert_eq!(s, 204, "{body}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while reported_version(fx.port).is_none() {
        assert!(std::time::Instant::now() < deadline, "it didn't come back");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    fx.launcher.check().await;
    assert_eq!(fx.report().products[0].state, ProductState::Running);

    // Joining a server that isn't there says so, for people.
    let (s, body) = send(
        addr,
        &req(
            "POST",
            "/launcher/v1/setup/join",
            &page,
            r#"{"server":"127.0.0.1:9"}"#,
        ),
    )
    .await;
    assert_eq!(s, 409, "{body}");
    assert!(body.contains("no Vesper server answers"), "{body}");
    fx.launcher.shutdown().await;
}

/// A `deb` product with a fake apt and dpkg: `apt-get` logs its call and "installs" the package
/// (a text file naming its version, and `broken` for one that never becomes healthy),
/// `dpkg-query` says what is installed, and a health server answers with the installed version.
struct DebFixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    signer: TestSigner,
    cfg: Config,
    /// [`DebFixture::cfg`] as JSON.
    json: serde_json::Value,
}

fn deb_fixture(installed: &str) -> DebFixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let (bin, db) = (root.join("bin"), root.join("dpkg"));
    for d in [&bin, &db, &root.join("apt"), &root.join("build")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(db.join("installed"), installed).unwrap();
    std::fs::write(db.join("lock-frontend"), "").unwrap();
    std::fs::write(db.join("lock"), "").unwrap();
    let db_s = db.display();
    let scripts = [
        (
            "dpkg-query",
            format!(
                "#!/bin/sh\n[ -s '{db_s}/installed' ] || exit 1\nprintf 'installed\\t%s' \"$(cat '{db_s}/installed')\"\n"
            ),
        ),
        (
            "apt-get",
            format!(
                "#!/bin/sh\necho \"$DEBIAN_FRONTEND $*\" >> '{db_s}/calls'\nfor a; do pkg=$a; done\nsed -n 's/^version=//p' \"$pkg\" | tr -d '\\n' > '{db_s}/installed'\nif grep -q broken \"$pkg\"; then touch '{db_s}/down'; else rm -f '{db_s}/down'; fi\n"
            ),
        ),
    ];
    for (name, text) in scripts {
        let p = bin.join(name);
        script(&p, &text);
    }
    // The product's health check: the installed version without its packaging revision.
    let health = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = health.local_addr().unwrap().port();
    let db2 = db.clone();
    std::thread::spawn(move || {
        for s in health.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let v = std::fs::read_to_string(db2.join("installed")).unwrap_or_default();
            let v = v.split('-').next().unwrap_or_default().to_string();
            let (status, body) = if db2.join("down").exists() || v.is_empty() {
                ("500 Down", String::new())
            } else {
                ("200 OK", format!("{{\"version\":\"{v}\"}}"))
            };
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let signer = TestSigner::generate();
    let json = serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "keys": [signer.public().to_text()],
        "healthTimeoutSecs": 2,
        "products": [{
            "product": "vesper",
            "name": "Vesper",
            "install": {"kind": "deb", "units": []},
            "healthUrl": format!("http://127.0.0.1:{port}/api/v1/server"),
        }],
        "dpkg": {
            "apt": bin.join("apt-get"),
            "query": bin.join("dpkg-query"),
            "adminDir": db,
            "lockTimeoutSecs": 20,
            "aptArchives": root.join("apt"),
        },
    });
    let cfg: Config = serde_json::from_value(json.clone()).unwrap();
    DebFixture {
        _dir: dir,
        root,
        signer,
        cfg,
        json,
    }
}

impl DebFixture {
    /// A `.deb` of `version` (`healthy` or not), in `dir`.
    fn deb(&self, dir: &Path, version: &str, healthy: bool) -> PathBuf {
        let path = dir.join(format!("vesper_{version}_amd64.deb"));
        let text = format!(
            "version={version}\n{}",
            if healthy { "" } else { "broken\n" }
        );
        std::fs::write(&path, text).unwrap();
        path
    }

    /// Stores a signed `.deb` of `version` in `l`.
    fn add(&self, l: &Launcher, version: &str, healthy: bool) {
        let path = self.deb(&self.root.join("build"), version, healthy);
        let meta = PackageMeta {
            product: "vesper".into(),
            version: version.into(),
            platform: this_platform(),
        };
        let sig = self
            .signer
            .sign(&Hasher::file(&path).unwrap(), &meta.comment());
        l.add_package(&path, &format!("vesper_{version}_amd64.deb"), &sig)
            .unwrap();
    }

    fn installed(&self) -> String {
        std::fs::read_to_string(self.root.join("dpkg/installed")).unwrap()
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.root.join("dpkg/calls")).unwrap_or_default()
    }
}

fn channel_package(version: &str) -> protocol::UpdatePackage {
    serde_json::from_value(serde_json::json!({
        "id": format!("p-{version}"), "product": "vesper", "version": version,
        "platform": this_platform(), "fileName": format!("vesper_{version}_amd64.deb"),
        "size": 1, "sha256": "", "keyId": "", "trustedComment": "", "uploadedAt": "2026-11-25T00:00:00Z",
    }))
    .unwrap()
}

/// A server installed with apt: the Launcher adopts dpkg's version, offers and runs only
/// newer ones (never the same or an older one), and installs without dpkg's questions; Launch
/// stays possible from its page (a system-run product).
#[tokio::test(flavor = "multi_thread")]
async fn an_apt_installed_server_is_adopted_and_only_updated_to_newer_versions() {
    let fx = deb_fixture("0.3.0-1");
    let l = Launcher::open(fx.cfg.clone()).unwrap();
    let r = l.report();
    assert_eq!(r.products[0].version.as_deref(), Some("0.3.0-1"));
    let pkgs: Vec<_> = ["0.2.9-1", "0.3.0-1"]
        .iter()
        .map(|v| channel_package(v))
        .collect();
    assert!(l.newer(&pkgs).is_empty(), "the same or older: not offered");
    let mut with_newer = pkgs.clone();
    with_newer.push(channel_package("0.3.1-1"));
    assert_eq!(l.newer(&with_newer)["vesper"], "0.3.1-1");

    for (v, why) in [("0.3.0-1", "already installed"), ("0.2.9-1", "is older")] {
        fx.add(&l, v, true);
        let e = l.update("vesper", v).await.unwrap_err();
        assert!(e.to_string().contains(why), "{v}: {e}");
    }
    assert_eq!(fx.calls(), "", "apt never ran");

    // The page: Launch works for it (`deb`); an update is offered until it is installed.
    l.reported(None, Some(l.newer(&with_newer)));
    let ov = serde_json::to_value(l.overview()).unwrap();
    assert_eq!(ov["kinds"]["vesper"], "deb");
    assert_eq!(ov["available"]["vesper"], "0.3.1-1");
    fx.add(&l, "0.3.1-1", true);
    let o = l.update("vesper", "0.3.1-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    assert_eq!(fx.installed(), "0.3.1-1");
    let i = l.installed("vesper");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("0.3.1-1"), Some("0.3.0-1"))
    );
    let calls = fx.calls();
    assert!(
        calls.starts_with(
            "noninteractive install -y -q --allow-downgrades --no-remove \
             -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold /"
        ),
        "with apt, an edited configuration file kept, never asked about, nothing removed: {calls}"
    );
    let ov = serde_json::to_value(l.overview()).unwrap();
    assert!(
        ov["available"].get("vesper").is_none(),
        "the version just installed isn't offered again: {ov}"
    );

    // Upgraded with apt by hand: adopted at the next health check.
    std::fs::write(fx.root.join("dpkg/installed"), "0.3.2-1").unwrap();
    l.check().await;
    let i = l.installed("vesper");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("0.3.2-1"), Some("0.3.1-1"))
    );
    assert_eq!(l.report().products[0].state, ProductState::Running);

    // A package signed `0.3.3` that dpkg calls `0.3.3-1` (as the plan's signing example): the
    // same build, not an outside install, so the previous version is kept.
    let path = fx.root.join("build/vesper_0.3.3_amd64.deb");
    std::fs::write(&path, "version=0.3.3-1\n").unwrap();
    let meta = PackageMeta {
        product: "vesper".into(),
        version: "0.3.3".into(),
        platform: this_platform(),
    };
    let sig = fx
        .signer
        .sign(&Hasher::file(&path).unwrap(), &meta.comment());
    l.add_package(&path, "vesper_0.3.3_amd64.deb", &sig)
        .unwrap();
    let o = l.update("vesper", "0.3.3").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    assert_eq!(fx.installed(), "0.3.3-1");
    l.check().await;
    let i = l.installed("vesper");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("0.3.3"), Some("0.3.2-1"))
    );
}

/// H04-2 (bug run 6): a server package that needs a newer Launcher package (its `Depends`)
/// is installed together with the newest stored Launcher package meeting the bound, in one
/// dpkg run; without one, the update is refused before anything is installed, saying what it
/// needs.
#[tokio::test(flavor = "multi_thread")]
async fn a_package_needing_a_newer_launcher_is_installed_with_it() {
    let fx = deb_fixture("0.3.0-1");
    let (bin, db) = (fx.root.join("bin"), fx.root.join("dpkg"));
    let db_s = db.display();
    std::fs::write(db.join("installed-vesper-launcher"), "0.1.0-2").unwrap();
    // Per package: `name=` in the fake .deb (default vesper), `installed[-name]` in the db.
    script(
        &bin.join("dpkg-query"),
        &format!(
            "#!/bin/sh\nfor a; do n=$a; done\nf='{db_s}/installed'; [ \"$n\" = vesper ] || f='{db_s}/installed-'$n\n[ -s \"$f\" ] || exit 1\nprintf 'installed\\t%s' \"$(cat \"$f\")\"\n"
        ),
    );
    script(
        &bin.join("apt-get"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{db_s}/calls'\nfor a; do case $a in *.deb) n=$(sed -n 's/^name=//p' \"$a\"); v=$(sed -n 's/^version=//p' \"$a\" | tr -d '\\n'); if [ -z \"$n\" ]; then printf %s \"$v\" > '{db_s}/installed'; else printf %s \"$v\" > '{db_s}/installed-'$n; fi;; esac; done\n"
        ),
    );
    script(
        &bin.join("dpkg-deb"),
        "#!/bin/sh\nsed -n 's/^depends=//p' \"$2\"\n",
    );
    let mut cfg = fx.cfg.clone();
    cfg.dpkg.deb = bin.join("dpkg-deb");
    let mut me = cfg.products[0].clone();
    me.product = "vesper-launcher".into();
    me.name = "Vesper Launcher".into();
    me.is_self = true;
    me.health_url = "http://127.0.0.1:9/launcher/v1/version".into();
    cfg.products.push(me);
    let l = Launcher::open(cfg).unwrap();
    let add = |product: &str, version: &str, text: &str| {
        let path = fx
            .root
            .join("build")
            .join(format!("{product}_{version}_amd64.deb"));
        std::fs::write(&path, text).unwrap();
        let meta = PackageMeta {
            product: product.into(),
            version: version.into(),
            platform: this_platform(),
        };
        let sig = fx
            .signer
            .sign(&Hasher::file(&path).unwrap(), &meta.comment());
        l.add_package(&path, &format!("{product}_{version}_amd64.deb"), &sig)
            .unwrap();
    };
    add(
        "vesper",
        "0.4.0-1",
        "version=0.4.0-1\ndepends=libc6 (>= 2.43), vesper-launcher (>= 0.2.0), systemd\n",
    );
    add(
        "vesper-launcher",
        "0.1.5-1",
        "version=0.1.5-1\nname=vesper-launcher\n",
    );
    add(
        "vesper-launcher",
        "0.2.0-1",
        "version=0.2.0-1\nname=vesper-launcher\n",
    );
    add(
        "vesper",
        "0.5.0-1",
        "version=0.5.0-1\ndepends=vesper-launcher (>= 0.9.0)\n",
    );

    // Nothing stored meets the bound: refused, nothing installed.
    let e = l.update("vesper", "0.5.0-1").await.unwrap_err();
    assert!(e.to_string().contains("vesper-launcher (>= 0.9.0)"), "{e}");
    assert_eq!(fx.calls(), "");

    let o = l.update("vesper", "0.4.0-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    let calls = fx.calls();
    assert_eq!(calls.lines().count(), 1, "one apt run: {calls}");
    assert!(
        calls.contains("vesper-launcher_0.2.0-1_amd64.deb")
            && calls.trim_end().ends_with("vesper_0.4.0-1_amd64.deb"),
        "{calls}"
    );
    assert_eq!(fx.installed(), "0.4.0-1");
    assert_eq!(
        std::fs::read_to_string(db.join("installed-vesper-launcher")).unwrap(),
        "0.2.0-1"
    );
}

/// A Windows installer product (`nsis`) installed by hand over the Launcher's version: the
/// version it reports is adopted (not only when the manifest has none), so an older channel
/// package isn't offered or installed as an update.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_installer_product_installed_by_hand_is_adopted() {
    let fx = deb_fixture("0.3.0-1");
    let mut cfg = fx.cfg.clone();
    cfg.products[0].install = vesper_launcher::config::InstallKind::Nsis {
        args: Vec::new(),
        task: None,
    };
    let l = Launcher::open(cfg).unwrap();
    l.check().await;
    assert_eq!(l.installed("vesper").version.as_deref(), Some("0.3.0"));
    // The same version with a packaging revision isn't a new install.
    std::fs::write(fx.root.join("dpkg/installed"), "0.3.0-2").unwrap();
    l.check().await;
    let i = l.installed("vesper");
    assert_eq!((i.version.as_deref(), i.previous), (Some("0.3.0"), None));
    // 0.4.0 installed by hand: adopted; 0.3.5 from the channel is older, not offered.
    std::fs::write(fx.root.join("dpkg/installed"), "0.4.0-1").unwrap();
    l.check().await;
    let i = l.installed("vesper");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("0.4.0"), Some("0.3.0"))
    );
    assert!(l.newer(&[channel_package("0.3.5")]).is_empty());
}

/// The first update of an apt-installed server that isn't healthy goes back to the installed
/// version with apt's cached package of it; without one, the outcome says why it can't.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_first_update_goes_back_with_apts_package_or_says_why_not() {
    let fx = deb_fixture("0.3.0-1");
    let l = Launcher::open(fx.cfg.clone()).unwrap();
    fx.deb(&fx.root.join("apt"), "0.3.0-1", true);
    fx.add(&l, "0.4.0-1", false);
    let o = l.update("vesper", "0.4.0-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::RolledBack, "{}", o.message);
    assert_eq!(fx.installed(), "0.3.0-1");
    assert_eq!(l.installed("vesper").version.as_deref(), Some("0.3.0-1"));
    assert_eq!(l.report().products[0].state, ProductState::Running);

    std::fs::remove_file(fx.root.join("apt/vesper_0.3.0-1_amd64.deb")).unwrap();
    let o = l.update("vesper", "0.4.0-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::Failed, "{}", o.message);
    assert!(
        o.message.contains("installed outside the Launcher") && o.message.contains("apt's cache"),
        "{}",
        o.message
    );
}

/// apt can't install a package (a system package it needs isn't available): the update fails
/// with apt's reason, trimmed to its errors and the unmet dependency (not its progress lines),
/// and the installed version is put back.
#[tokio::test(flavor = "multi_thread")]
async fn an_apt_failure_says_why_and_the_installed_version_is_put_back() {
    let fx = deb_fixture("0.3.0-1");
    let db = fx.root.join("dpkg");
    let db_s = db.display();
    // A package with `unmet` in it: apt explains on stdout and stderr and installs nothing.
    let mut noise = String::new();
    for i in 0..40 {
        noise.push_str(&format!("echo 'Reading package lists... step {i}'\n"));
    }
    script(
        &fx.root.join("bin/apt-get"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{db_s}/calls'\nfor a; do pkg=$a; done\n\
             if grep -q unmet \"$pkg\"; then\n{noise}\
             echo 'The following packages have unmet dependencies:'\n\
             echo ' vesper : Depends: libexample-synthetic9 but it is not going to be installed'\n\
             echo 'E: Unable to correct problems, you have held broken packages.' >&2\n\
             exit 100\nfi\n\
             sed -n 's/^version=//p' \"$pkg\" | tr -d '\\n' > '{db_s}/installed'\nrm -f '{db_s}/down'\n"
        ),
    );
    let l = Launcher::open(fx.cfg.clone()).unwrap();
    fx.deb(&fx.root.join("apt"), "0.3.0-1", true);
    let path = fx.root.join("build/vesper_0.4.0-1_amd64.deb");
    std::fs::write(&path, "version=0.4.0-1\nunmet\n").unwrap();
    let meta = PackageMeta {
        product: "vesper".into(),
        version: "0.4.0-1".into(),
        platform: this_platform(),
    };
    let sig = fx
        .signer
        .sign(&Hasher::file(&path).unwrap(), &meta.comment());
    l.add_package(&path, "vesper_0.4.0-1_amd64.deb", &sig)
        .unwrap();
    let o = l.update("vesper", "0.4.0-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::RolledBack, "{}", o.message);
    assert!(
        o.message.contains("apt couldn't install it")
            && o.message.contains(
                "vesper : Depends: libexample-synthetic9 but it is not going to be installed"
            )
            && o.message.contains("E: Unable to correct problems"),
        "{}",
        o.message
    );
    assert!(
        !o.message.contains("Reading package lists"),
        "{}",
        o.message
    );
    assert!(o.message.len() < 1200, "trimmed: {}", o.message.len());
    assert_eq!(fx.installed(), "0.3.0-1");
    let calls = fx.calls();
    assert_eq!(
        calls.lines().count(),
        2,
        "the update, then the way back: {calls}"
    );
    assert!(
        calls
            .lines()
            .last()
            .unwrap()
            .ends_with("apt/vesper_0.3.0-1_amd64.deb"),
        "{calls}"
    );
}

/// A package apt can't find in its out-of-date package lists: the lists are refreshed once
/// (`apt-get update`) and the install is tried again.
#[tokio::test(flavor = "multi_thread")]
async fn apt_refreshes_its_package_lists_once_when_a_dependency_cant_be_fetched() {
    let fx = deb_fixture("0.3.0-1");
    let db = fx.root.join("dpkg");
    let db_s = db.display();
    script(
        &fx.root.join("bin/apt-get"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{db_s}/calls'\n\
             if [ \"$1\" = update ]; then touch '{db_s}/lists'; exit 0; fi\n\
             for a; do pkg=$a; done\n\
             if [ ! -e '{db_s}/lists' ]; then\n\
             echo 'E: Unable to fetch some archives, maybe run apt-get update or try with --fix-missing?' >&2\n\
             exit 100\nfi\n\
             sed -n 's/^version=//p' \"$pkg\" | tr -d '\\n' > '{db_s}/installed'\nrm -f '{db_s}/down'\n"
        ),
    );
    let l = Launcher::open(fx.cfg.clone()).unwrap();
    fx.add(&l, "0.4.0-1", true);
    let o = l.update("vesper", "0.4.0-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    assert_eq!(fx.installed(), "0.4.0-1");
    let calls: Vec<String> = fx.calls().lines().map(str::to_string).collect();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert!(calls[0].starts_with("install ") && calls[2].starts_with("install "));
    assert_eq!(calls[1], "update -q");
}

/// Holds dpkg's lock (a write record lock on `lock-frontend`, as dpkg takes it) until the file
/// is dropped. An open-file-description lock: a process's classic record lock would be
/// released when the Launcher, in this same process, closes the file after asking.
fn hold_dpkg_lock(admin_dir: &Path) -> std::fs::File {
    use std::os::fd::AsRawFd;
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(admin_dir.join("lock-frontend"))
        .unwrap();
    // SAFETY: a plain C struct; all zeroes is valid.
    let mut l: libc::flock = unsafe { std::mem::zeroed() };
    l.l_type = libc::F_WRLCK as libc::c_short;
    l.l_whence = libc::SEEK_SET as libc::c_short;
    // SAFETY: `f` is open for writing and `l` a valid `flock`.
    assert_eq!(
        unsafe { libc::fcntl(f.as_raw_fd(), libc::F_OFD_SETLK, &l) },
        0
    );
    f
}

/// The Launcher restarted while the dpkg of its update kept running (its unit's
/// `KillMode=process`): at its start it waits for that dpkg, then only checks the version it
/// installed (no second install, no rollback over it).
#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_deb_update_waits_for_its_dpkg_and_keeps_what_it_installed() {
    let fx = deb_fixture("0.3.0-1");
    let l = Launcher::open(fx.cfg.clone()).unwrap();
    fx.add(&l, "0.3.1-1", true);
    drop(l);
    let path = fx.root.join("state/manifest.json");
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    m["products"]["vesper"]["inProgress"] = serde_json::json!({"from": "0.3.0-1", "to": "0.3.1-1"});
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();

    // The orphaned dpkg: holds the lock for a while, then has installed 0.3.1-1.
    assert!(!vesper_launcher::install::dpkg_locked(
        &fx.root.join("dpkg")
    ));
    let lock = hold_dpkg_lock(&fx.root.join("dpkg"));
    assert!(vesper_launcher::install::dpkg_locked(&fx.root.join("dpkg")));
    let installed = fx.root.join("dpkg/installed");
    let orphan = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        std::fs::write(installed, "0.3.1-1").unwrap();
        drop(lock);
    });
    let started = std::time::Instant::now();
    let l = Launcher::open(fx.cfg.clone()).unwrap();
    assert_eq!(
        l.installed("vesper").version.as_deref(),
        Some("0.3.0-1"),
        "not adopted while the update is under way"
    );
    l.start_products().await;
    orphan.join().unwrap();
    assert!(started.elapsed() >= std::time::Duration::from_millis(1400));
    assert_eq!(fx.calls(), "", "no second install");
    let i = l.installed("vesper");
    assert_eq!(
        (i.version.as_deref(), i.previous.as_deref()),
        (Some("0.3.1-1"), Some("0.3.0-1"))
    );
    assert!(i.in_progress.is_none());
    assert_eq!(i.last_update.unwrap().result, UpdateResult::Installed);
}

/// An update asked for on the Launcher's page carries on when the page goes away (a reload, a
/// closed window): its outcome is recorded, the rollback runs.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_from_the_page_finishes_when_the_page_goes_away() {
    let fx = fixture();
    fx.add("1.0.0", true);
    fx.launcher.update("fake", "1.0.0").await.unwrap();
    fx.add("2.0.0", false);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(fx.launcher.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let body = r#"{"type":"update","product":"fake","version":"2.0.0"}"#;
    let raw = format!(
        "POST /launcher/v1/actions HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        addr.port(),
        body.len()
    );
    {
        use tokio::io::AsyncWriteExt;
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(raw.as_bytes()).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        // The page is reloaded: the connection closes.
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let i = fx.launcher.installed("fake");
        if i.in_progress.is_none() && i.last_update.as_ref().is_some_and(|o| o.to == "2.0.0") {
            assert_eq!(
                i.last_update.unwrap().result,
                UpdateResult::RolledBack,
                "the update ran to its end"
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the update was dropped with the request: {i:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(reported_version(fx.port).as_deref(), Some("1.0.0"));
    fx.launcher.shutdown().await;
}

/// Writes a program a test runs. Another process writes it: were it open for writing here, a
/// program started by another test at that moment would hold it open too until its `exec`, and
/// running it then fails ("Text file busy").
fn script(path: &Path, text: &str) {
    use std::io::Write;
    let mut sh = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    sh.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(sh.wait().unwrap().success());
}

/// A fake site's server for a Launcher: its name, pairing with code `123456` (the machine's
/// Launcher key `tok-1`, and the PC's app keys `oriel-1` and `transept-1` unless the pairing
/// says `appKeys: false`), reports, the package list, a join code (`482913`) and a new app key
/// (`<app>-2`, `<app>-3`, …, one count for all apps) for the machine whose key asks. The paths it was asked, in order.
fn fake_site() -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    fake_site_with(Vec::new())
}

/// A package in a fake site's channel: its entry, its file and its signature.
struct FakePackage {
    entry: protocol::UpdatePackage,
    file: Vec<u8>,
    signature: String,
}

/// [`fake_site`] with `packages` in its channel.
fn fake_site_with(
    packages: Vec<FakePackage>,
) -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    fake_site_full(packages, false)
}

/// [`fake_site_with`]; `reject_reports`: the server refuses every report with 400, as one of
/// an earlier release does a report with a value it doesn't know.
fn fake_site_full(
    packages: Vec<FakePackage>,
    reject_reports: bool,
) -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let asked2 = asked.clone();
    let app_keys = std::sync::atomic::AtomicU32::new(0);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            // Headers, then the body by Content-Length.
            let (head, mut body) = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break (String::from_utf8_lossy(&buf).into_owned(), Vec::new());
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break (
                        String::from_utf8_lossy(&buf[..i]).into_owned(),
                        buf[i + 4..].to_vec(),
                    );
                }
            };
            let len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())?
                })
                .unwrap_or(0);
            while body.len() < len {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..n]);
            }
            let mut words = head.split_whitespace();
            let (method, path) = (
                words.next().unwrap_or("").to_string(),
                words.next().unwrap_or("").to_string(),
            );
            let authed = head.contains("Authorization: Bearer tok-1");
            asked2.lock().unwrap().push(format!("{method} {path}"));
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let file = packages.iter().find_map(|p| {
                let rest =
                    path.strip_prefix(&format!("/api/v1/updates/packages/{}/", p.entry.id))?;
                match rest {
                    "file" => Some(p.file.clone()),
                    "signature" => Some(p.signature.clone().into_bytes()),
                    _ => None,
                }
            });
            if let (Some(file), true, "GET") = (file, authed, method.as_str()) {
                let _ = write!(
                    s,
                    "HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
                    file.len()
                );
                let _ = s.write_all(&file);
                continue;
            }
            let list = serde_json::to_string(
                &packages.iter().map(|p| p.entry.clone()).collect::<Vec<_>>(),
            )
            .unwrap();
            let (status, answer) = match (method.as_str(), path.as_str()) {
                ("GET", "/api/v1/server") => (
                    "200 OK",
                    r#"{"id":"srv-1","name":"Main Server","version":"0.1.0","siteId":"0123456789abcdef"}"#
                        .to_string(),
                ),
                ("POST", "/api/v1/pair") if body["code"] == "123456" => {
                    let mut r = serde_json::json!({
                        "token": "tok-1", "clientId": "key-1",
                        "pcId": body["launcher"], "role": "admin",
                    });
                    if body["appKeys"] != false {
                        r["appKeys"] = serde_json::json!([
                            {"app": "oriel", "key": {"token": "oriel-1", "keyId": "oriel-key-1"}},
                            {"app": "transept", "key": {"token": "transept-1", "keyId": "transept-key-1"}},
                        ]);
                    }
                    ("200 OK", r.to_string())
                }
                ("POST", "/api/v1/pair") => ("401 Unauthorized", "{}".to_string()),
                ("POST", p) if p.contains("/launchers/") && !authed => (
                    "401 Unauthorized",
                    r#"{"error":{"code":"unauthorized","message":"this key was revoked"}}"#
                        .to_string(),
                ),
                ("POST", p) if p.ends_with("/join-code") && authed => (
                    "200 OK",
                    r#"{"code":"482913","expiresInSeconds":600}"#.to_string(),
                ),
                ("POST", p) if p.contains("/app-key/") && authed => {
                    let app = p.rsplit('/').next().unwrap_or("").to_string();
                    let n = app_keys.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 2;
                    (
                        "201 Created",
                        format!(r#"{{"token":"{app}-{n}","keyId":"{app}-key-{n}"}}"#),
                    )
                }
                ("GET", p) if p.ends_with("/pictures") && authed => (
                    "200 OK",
                    r#"{"pictures":[{"id":"1","name":"Main screen","source":"BOOTH (Vesper Main)"},{"id":"transept","name":"Transept","source":"BOOTH (Transept)"}]}"#
                        .to_string(),
                ),
                ("DELETE", p) if p.starts_with("/api/v1/updates/launchers/") && authed => {
                    ("204 No Content", String::new())
                }
                ("PUT", _) if !authed => (
                    "401 Unauthorized",
                    r#"{"error":{"code":"unauthorized","message":"this key was revoked"}}"#
                        .to_string(),
                ),
                ("PUT", _) if authed && reject_reports => (
                    "400 Bad Request",
                    r#"{"error":"products[0].state: unknown variant `installed`"}"#.to_string(),
                ),
                ("PUT", _) if authed => (
                    "200 OK",
                    r#"{"actions":[],"siteName":"Example Chapel"}"#.to_string(),
                ),
                ("GET", "/api/v1/updates/packages") if authed => ("200 OK", list),
                _ => ("403 Forbidden", "{}".to_string()),
            };
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (addr, asked)
}

/// Waits until the run of the roles towards `target` is done.
async fn roles_done(l: &Launcher, target: &[&str]) -> serde_json::Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let v = serde_json::to_value(l.setup_view()).unwrap();
        let run = &v["roleStatus"]["run"];
        if run["target"] == serde_json::json!(target) && run["state"] == "done" {
            return v;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the roles weren't made true: {v}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// Round 3: a machine set up from the command line (`vesper-launcher join CODE --role
/// presentation`), with fakes for the site's server and systemd. The Launcher joins with the
/// server's code and starts the Vesper server; what it made true survives a restart. (The
/// display box role, end to end: [`a_display_box_gets_vesper_mosaic_display_end_to_end`].)
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_joins_from_the_command_line_and_its_roles_are_acted_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(root.join("state")).unwrap();
    let calls = root.join("calls");
    script(
        &bin.join("systemctl"),
        &format!(
            "#!/bin/sh\n[ \"$1\" = is-enabled ] && exit 1\necho \"systemctl $*\" >> '{}'\n",
            calls.display()
        ),
    );
    let (site, asked) = fake_site();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "machineName": "Lobby Box",
        "checkIntervalSecs": 1,
        // Not joined yet: it would check GitHub itself (never from a test).
        "github": {"enabled": false},
        "products": [{
            "product": "vesper",
            "name": "Vesper",
            "install": {"kind": "deb", "units": ["vesper.service", "vesper-display.service"]},
            "healthUrl": "http://127.0.0.1:9/api/v1/server",
        }],
        "dpkg": {"query": root.join("no-dpkg-query")},
        "system": {"systemctl": bin.join("systemctl")},
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(l.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let l2 = l.clone();
    let reporter = tokio::spawn(async move { vesper_launcher::channel::run(l2).await });

    // A wrong code is refused with the server's reason.
    let a = vesper_launcher::cli::JoinArgs {
        api: api.to_string(),
        server: Some(site.to_string()),
        code: Some("000000".into()),
        role: Some("presentation".into()),
        wait: true,
        wait_for: std::time::Duration::from_secs(20),
    };
    let a2 = a.clone();
    let e = tokio::task::spawn_blocking(move || vesper_launcher::cli::join(&a2, &mut Vec::new()))
        .await
        .unwrap()
        .unwrap_err();
    assert!(e.to_string().contains("code isn't right"), "{e}");
    // The right code: joined, and the wizard counts as done.
    let a = vesper_launcher::cli::JoinArgs {
        code: Some("123 456".into()),
        ..a
    };
    let text = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        vesper_launcher::cli::join(&a, &mut out).map(|()| String::from_utf8(out).unwrap())
    })
    .await
    .unwrap()
    .unwrap();
    assert!(text.contains("Joined the site at Main Server"), "{text}");
    assert!(!l.setup_view().first_run);
    assert_eq!(l.roles(), ["presentation"]);

    let v = roles_done(&l, &["presentation"]).await;
    assert_eq!(
        v["roleStatus"]["applied"],
        serde_json::json!(["presentation"])
    );
    let got = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(
        got.lines().collect::<Vec<_>>(),
        ["systemctl enable --now vesper.service"],
        "{got}"
    );
    // Applied once: a later check changes nothing.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), got);
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .all(|p| !p.contains("join-code"))
    );
    // The site's name, which the server says with each report's answer.
    let site_name = |l: &Launcher| {
        let v = serde_json::to_value(l.setup_view()).unwrap();
        v["join"]["siteName"].as_str().unwrap().to_string()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while site_name(&l) != "Example Chapel" {
        assert!(std::time::Instant::now() < deadline, "{}", site_name(&l));
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    // What was made true survives a restart of the Launcher.
    reporter.abort();
    let again = Launcher::open(l.config().clone()).unwrap();
    assert_eq!(again.roles_view().applied, ["presentation"]);
    assert_eq!(site_name(&again), "Example Chapel");
}

/// H04-2 / R3-2 (bug run 7): a package of programs (the bundled IDN Node, `vesper-idn-node`:
/// no health URL) is a product like the others for updates from the channel: installed with
/// dpkg and healthy once dpkg has the version (else put back), `Installed` while installed
/// (never `Running`: the Launcher runs nothing of it), and never launched or stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_package_of_programs_is_updated_like_a_product() {
    let fx = deb_fixture("0.3.6~beta17-1");
    let mut cfg = fx.cfg.clone();
    cfg.products[0].product = "vesper-idn-node".into();
    cfg.products[0].name = "IDN Node (bundled)".into();
    cfg.products[0].health_url = String::new();
    let l = Launcher::open(cfg).unwrap();
    l.check().await;
    let p = &l.report().products[0];
    assert_eq!(
        (p.version.as_deref(), p.state),
        (Some("0.3.6~beta17-1"), ProductState::Installed)
    );
    assert_eq!(l.overview().kinds["vesper-idn-node"], "package");
    assert!(l.start_product("vesper-idn-node").await.is_err());
    assert!(l.stop_product("vesper-idn-node").await.is_err());
    let add = |version: &str, text: &str| {
        let path = fx
            .root
            .join("build")
            .join(format!("vesper-idn-node_{version}_amd64.deb"));
        std::fs::write(&path, text).unwrap();
        let meta = PackageMeta {
            product: "vesper-idn-node".into(),
            version: version.into(),
            platform: this_platform(),
        };
        let sig = fx
            .signer
            .sign(&Hasher::file(&path).unwrap(), &meta.comment());
        l.add_package(&path, &format!("vesper-idn-node_{version}_amd64.deb"), &sig)
            .unwrap();
    };
    add("0.3.6~beta18-1", "version=0.3.6~beta18-1\n");
    let o = l.update("vesper-idn-node", "0.3.6~beta18-1").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    assert_eq!(fx.installed(), "0.3.6~beta18-1");
    assert_eq!(l.report().products[0].state, ProductState::Installed);
    l.check().await;
    assert_eq!(l.report().products[0].state, ProductState::Installed);
    // A package dpkg doesn't end up having (its version not installed): put back.
    add("0.3.6~beta19-1", "version=0.3.6~beta19-0\n");
    let o = l.update("vesper-idn-node", "0.3.6~beta19-1").await.unwrap();
    assert_ne!(o.result, UpdateResult::Installed, "{}", o.message);
    assert!(
        o.message.contains("dpkg has 0.3.6~beta19-0"),
        "{}",
        o.message
    );
    // A healthUrl is needed by anything but a deb package of programs.
    let f = fx.root.join("bad.json");
    std::fs::write(
        &f,
        r#"{"products": [{"product": "x", "name": "X", "self": true, "install": {"kind": "deb"}, "healthUrl": ""}]}"#,
    )
    .unwrap();
    assert!(Config::load(&f).is_err());
    let f = fx.root.join("ok.json");
    std::fs::write(&f, r#"{"products": []}"#).unwrap();
    std::fs::create_dir_all(fx.root.join("launcher.d")).unwrap();
    // (The product file the Launcher's package shipped before the IDN Node was retired in
    // 0.2.0: dpkg keeps it on upgraded machines.)
    std::fs::write(
        fx.root.join("launcher.d/vesper-idn-node.json"),
        r#"{"product": "vesper-idn-node", "name": "IDN Node (bundled)", "install": {"kind": "deb", "units": ["idn-node.service"]}, "healthUrl": ""}"#,
    )
    .unwrap();
    let c = Config::load(&f).unwrap();
    assert_eq!(c.products[0].product, "vesper-idn-node");
    assert!(c.products[0].health_url.is_empty());
}

/// A display box role with no Vesper Mosaic package anywhere (no site's channel,
/// checking GitHub off) says so plainly, and changes nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_display_box_role_without_a_package_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "products": [],
        "github": {"enabled": false},
        "dpkg": {"query": root.join("no-dpkg-query")},
        "system": {"systemctl": root.join("no-systemctl"), "systemdDir": root.join("systemd")},
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    l.set_setup(Some(vec!["display".into()]), None).unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    let run = &v["roleStatus"]["run"];
    assert_eq!(run["state"], "failed", "{v}");
    let failed = run["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["state"] == "failed")
        .unwrap();
    assert_eq!(failed["id"], "mosaicInstall");
    // In plain words, with what the Launcher found in the details.
    let m = failed["message"].as_str().unwrap();
    assert!(m.contains("no package of it for this PC was found"), "{m}");
    let d = failed["details"].as_str().unwrap();
    assert!(d.contains("no Vesper Mosaic package"), "{d}");
    assert!(d.contains("checking GitHub is off"), "{d}");
    // No Vesper server here: its step is skipped, not failed.
    assert_eq!(run["steps"][0]["id"], "serverOff");
    assert_eq!(run["steps"][0]["state"], "skipped");
    assert_eq!(v["roleStatus"]["applied"], serde_json::json!([]));
}

/// Vesper Mosaic removed outside the Launcher (`apt remove`: its conffile and the
/// Launcher's record stay, dpkg has no package): the display box role installs it again rather
/// than counting it as installed (and then failing on its masked unit every minute), and the
/// stale record is forgotten (R9 A3-1).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_box_program_removed_outside_the_launcher_is_installed_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let state = root.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("manifest.json"),
        r#"{"products":{"vesper-mosaic-display":{"version":"0.1.0"}}}"#,
    )
    .unwrap();
    // dpkg as after `apt remove` of a package it then forgot (`dpkg -P`): not found.
    let query = root.join("dpkg-query");
    script(
        &query,
        "#!/bin/sh\necho \"dpkg-query: no packages found matching vesper-mosaic-display\" >&2\nexit 1\n",
    );
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state,
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "products": [],
        "github": {"enabled": false},
        "dpkg": {"query": query},
        "system": {"systemctl": root.join("no-systemctl"), "systemdDir": root.join("systemd")},
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    l.set_setup(Some(vec!["display".into()]), None).unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    let install = v["roleStatus"]["run"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "mosaicInstall")
        .cloned()
        .unwrap();
    // Looked for (none in this test) rather than skipped as "already installed (0.1.0)".
    assert_eq!(install["state"], "failed", "{v}");
    assert!(
        install["details"]
            .as_str()
            .unwrap()
            .contains("no Vesper Mosaic package"),
        "{v}"
    );
    assert_eq!(l.installed("vesper-mosaic-display").version, None);
}

/// A server of an earlier release knows the join code path only by its old name, and refuses
/// the new one with 401: the Launcher asks at the old name then (R9 X1-2). A key the server
/// really refuses is asked once more, not again and again, and says so.
#[test]
fn a_join_code_comes_from_the_site_server_with_the_launcher_key() {
    let (site, asked) = fake_site();
    let channel = |token: &str| {
        vesper_launcher::channel::Channel::new(&vesper_launcher::config::ChannelConfig {
            url: format!("http://{site}"),
            token: Some(token.into()),
            interval_secs: 30,
        })
    };
    assert_eq!(channel("tok-1").join_code("m-1").unwrap().code, "482913");
    assert_eq!(
        std::mem::take(&mut *asked.lock().unwrap()),
        ["POST /api/v1/updates/launchers/m-1/join-code"]
    );
    // A revoked key: said so, asked once (the old `…/idn-join` name is gone).
    let e = channel("tok-revoked")
        .join_code("m-1")
        .unwrap_err()
        .to_string();
    assert!(e.contains("401"), "{e}");
    assert!(e.contains("/updates/launchers/m-1/join-code"), "{e}");
    assert!(e.contains("Launcher key"), "{e}");
    assert_eq!(
        *asked.lock().unwrap(),
        ["POST /api/v1/updates/launchers/m-1/join-code"]
    );
}

/// Vesper Camera through the local API: the site's pictures, the switch and the choice (kept over
/// a restart), what the tray is to run, and how it says the program goes.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn vesper_camera_shows_a_picture_of_the_site() {
    let (site, asked) = fake_site();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // The driver is there already: this machine's own is never touched.
    for (path, text) in [
        ("sys/class/video4linux/video61/name", "Vesper Camera\n"),
        ("dev/video61", ""),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    let open = || {
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": root.join("state"),
            "listen": "127.0.0.1:0",
            "keyDir": null,
            "system": {"camera": {"root": root, "modprobe": "/nonexistent/modprobe"}},
        }))
        .unwrap();
        Launcher::open(cfg).unwrap()
    };
    let l = open();
    let (addr, host) = serve_api(&l);
    const CAMERA: &str = "/launcher/v1/camera";
    let (s, v) = api_json(addr, "GET", CAMERA, "").await;
    assert_eq!(
        (s, &v["on"], &v["state"]),
        (200, &false.into(), &"off".into())
    );
    assert!(
        v["empty"].as_str().unwrap().contains("isn't in a site"),
        "{v}"
    );

    l.join(&format!("http://{site}"), Some("123456".into()), None)
        .await
        .unwrap();
    let (_, v) = api_json(addr, "GET", CAMERA, "").await;
    assert_eq!(v["pictures"][1]["name"], "Transept", "{v}");
    let path = format!("GET /api/v1/updates/launchers/{}/pictures", l.machine_id());
    assert!(asked.lock().unwrap().contains(&path));

    // Turned on with nothing chosen: the first. Another one, then one that isn't there.
    let (s, v) = api_json(addr, "PUT", CAMERA, r#"{"on":true}"#).await;
    assert_eq!(
        (s, &v["picture"]["name"]),
        (200, &"Main screen".into()),
        "{v}"
    );
    let (s, _) = api_json(addr, "PUT", CAMERA, r#"{"picture":"transept"}"#).await;
    assert_eq!(s, 200);
    let (s, v) = api_json(addr, "PUT", CAMERA, r#"{"picture":"gone"}"#).await;
    assert_eq!(s, 409, "{v}");

    // How the tray's program goes: from a program, not from a page.
    let run = format!("{CAMERA}/run");
    let (s, _) = api_json(addr, "POST", &run, r#"{"state":"stopped","lines":["no"]}"#).await;
    assert_eq!(s, 204);
    let body = r#"{"state":"running"}"#;
    let (s, _) = send(
        addr,
        &format!(
            "POST {run} HTTP/1.0\r\nHost: {host}\r\nOrigin: http://{host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
    .await;
    assert_eq!(s, 403);

    // Kept over the service's restart.
    let again = open();
    let (addr, _) = serve_api(&again);
    let (_, v) = api_json(addr, "GET", CAMERA, "").await;
    assert_eq!(
        (&v["on"], &v["picture"]["id"]),
        (&true.into(), &"transept".into()),
        "{v}"
    );
    let (_, v) = api_json(addr, "PUT", CAMERA, r#"{"on":false}"#).await;
    assert_eq!(
        (&v["on"], &v["run"]),
        (&false.into(), &serde_json::Value::Null)
    );
}

/// A server of an earlier release refuses the Launcher's report (a value it doesn't know):
/// the channel's packages are still listed and its newer versions offered, and the report's
/// error is shown.
#[test]
fn a_refused_report_still_offers_the_channels_updates() {
    let fx = fixture();
    let entry: protocol::UpdatePackage = serde_json::from_value(serde_json::json!({
        "id": "p-fake-9.1.0", "product": "fake", "version": "9.1.0",
        "platform": this_platform(), "fileName": "fake-product",
        "size": 1, "sha256": "", "keyId": "", "trustedComment": "", "uploadedAt": "2026-11-25T00:00:00Z",
    }))
    .unwrap();
    let pkg = FakePackage {
        entry,
        file: Vec::new(),
        signature: String::new(),
    };
    let (site, asked) = fake_site_full(vec![pkg], true);
    let c = vesper_launcher::channel::Channel::new(&vesper_launcher::config::ChannelConfig {
        url: format!("http://{site}"),
        token: Some("tok-1".into()),
        interval_secs: 30,
    });
    let e = vesper_launcher::channel::report_once(&c, &fx.launcher)
        .unwrap_err()
        .to_string();
    assert!(e.contains("400"), "{e}");
    let asked = asked.lock().unwrap().clone();
    assert!(
        asked.iter().any(|p| p == "GET /api/v1/updates/packages"),
        "{asked:?}"
    );
    assert_eq!(fx.launcher.updates_available()["fake"], "9.1.0");
    let ov = serde_json::to_value(fx.launcher.overview()).unwrap();
    assert_eq!(ov["available"]["fake"], "9.1.0", "{ov}");
    assert!(
        ov["channel"]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("unknown variant")),
        "{ov}"
    );
}

/// The display box role end to end with fakes (lane D4): the site's server (pairing, a signed
/// Vesper Mosaic package in its channel, the machine's join code), apt and dpkg,
/// systemd, the box's program and its loopback API. The Vesper server goes off; the package is
/// installed from the channel and its service started for its health check, after the
/// machine ID went into the unit's drop-in; it is enabled; the join is handed to the box
/// (tried again while its Node starts) and done once the box reports a fingerprint. A refused
/// code and a box that doesn't join in time fail clearly and are retried from the step that
/// failed; the code never shows. Switched to a presentation server, the box's service stops
/// (the package stays); back to a display box, nothing is installed or joined again.
#[tokio::test(flavor = "multi_thread")]
async fn a_display_box_gets_vesper_mosaic_display_end_to_end() {
    let fx = deb_fixture("");
    let root = fx.root.clone();
    let bin = root.join("bin");
    let calls = root.join("calls");
    let flags = root.join("flags");
    std::fs::create_dir_all(&flags).unwrap();
    let (c, f) = (calls.display(), flags.display());
    // apt-get logs to the same file, in order with the rest.
    let apt = std::fs::read_to_string(bin.join("apt-get")).unwrap();
    script(
        &bin.join("apt-get"),
        &apt.replacen(
            "#!/bin/sh\n",
            &format!("#!/bin/sh\necho \"apt-get $*\" | sed 's|[^ ]*/||g' >> '{c}'\n"),
            1,
        ),
    );
    script(
        &bin.join("systemctl"),
        &format!(
            "#!/bin/sh\n[ \"$1\" = is-enabled ] && exit 1\n[ \"$1\" = is-active ] && {{ [ -e '{f}/running' ]; exit $?; }}\necho \"systemctl $*\" >> '{c}'\n[ \"$*\" = 'enable --now vesper-mosaic-display.service' ] && touch '{f}/running'\n[ \"$*\" = 'disable --now vesper-mosaic-display.service' ] && rm -f '{f}/running'\nexit 0\n"
        ),
    );
    script(
        &bin.join("vesper-mosaic-display"),
        &format!(
            "#!/bin/sh\necho \"vesper-mosaic-display $*\" >> '{c}'\n\
             if [ -e '{f}/refuse' ]; then echo 'vesper-mosaic-display: the IDN Node refused the code: the site says no' >&2; exit 1; fi\n\
             if [ -e '{f}/silent' ]; then echo 'the code went to this machine'\"'\"'s IDN Node'; exit 0; fi\n\
             if [ -e '{f}/client' ]; then echo 'vesper-mosaic-display: the service on the loopback port does not answer there yet (no IDN Node to join with through it)' >&2; exit 3; fi\n\
             if [ -e '{f}/waiting' ]; then echo 'vesper-mosaic-display: the site took the code and waits for an admin to approve this box' >&2; exit 4; fi\n\
             if [ ! -e '{f}/tried' ]; then touch '{f}/tried'; echo 'vesper-mosaic-display: no IDN Node to join with (starting): not yet' >&2; exit 1; fi\n\
             touch '{f}/joined'; echo 'the code went to this machine'\"'\"'s IDN Node'\n"
        ),
    );
    // The box's loopback API: up while its service runs, with a fingerprint once joined.
    let boxl = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let box_addr = boxl.local_addr().unwrap();
    let (flags2, db) = (flags.clone(), root.join("dpkg"));
    std::thread::spawn(move || {
        for s in boxl.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let state = String::from_utf8_lossy(&buf[..n]).starts_with("GET /api/v1/state ");
            let v = std::fs::read_to_string(db.join("installed")).unwrap_or_default();
            let v = v.split('-').next().unwrap_or_default().to_string();
            let (status, body) = if !flags2.join("running").exists() || v.is_empty() {
                ("503 Down", String::new())
            } else if state {
                // Another IDN Node's client (R10 B3-4): the box says so in its warning.
                let w = if flags2.join("client").exists() {
                    r#","warning":"another IDN Node runs on this machine: the box can't check site tokens (remove that Node, or let the Launcher do it)""#
                } else {
                    ""
                };
                // Its remembered sites (R12 B3-2): this site, active, set at an old address
                // of its server (not the one the Launcher has).
                let sites = if flags2.join("sites").exists() {
                    r#","sites":[{"name":"Main Campus","id":"0123456789ABCDEF","server":"192.0.2.20:5959","active":true,"found":true,"joined":true},{"name":"Chapel","id":"fedcba9876543210","server":"127.0.0.1:5959","active":false,"found":false,"joined":true}]"#
                } else {
                    ""
                };
                ("200 OK", format!(r#"{{"screens":[]{w}{sites}}}"#))
            } else {
                let fp = if flags2.join("joined").exists() {
                    r#","fingerprint":"fp-test""#
                } else {
                    ""
                };
                (
                    "200 OK",
                    format!(
                        r#"{{"product":"vesper-mosaic-display","version":"{v}","api":1,"capabilities":[],"machine":"m"{fp}}}"#
                    ),
                )
            };
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    // The package in the site's channel, signed.
    let file = b"version=0.1.0\n".to_vec();
    let meta = PackageMeta {
        product: "vesper-mosaic-display".into(),
        version: "0.1.0".into(),
        platform: this_platform(),
    };
    let pkg_path = root.join("build/vesper-mosaic-display_0.1.0-1_amd64.deb");
    std::fs::write(&pkg_path, &file).unwrap();
    let signature = fx
        .signer
        .sign(&Hasher::file(&pkg_path).unwrap(), &meta.comment());
    let entry: protocol::UpdatePackage = serde_json::from_value(serde_json::json!({
        "id": "p-m1", "product": "vesper-mosaic-display", "version": "0.1.0",
        "platform": this_platform(), "fileName": "vesper-mosaic-display_0.1.0-1_amd64.deb",
        "size": file.len(), "sha256": "", "keyId": "", "trustedComment": "", "uploadedAt": "2026-11-25T00:00:00Z",
    }))
    .unwrap();
    let (site, asked) = fake_site_with(vec![FakePackage {
        entry,
        file,
        signature,
    }]);
    let mut cfg = fx.json.clone();
    cfg["products"][0]["install"]["units"] =
        serde_json::json!(["vesper.service", "vesper-display.service"]);
    cfg["github"] = serde_json::json!({"enabled": false});
    cfg["system"] = serde_json::json!({
        "systemctl": bin.join("systemctl"),
        "mosaicDisplay": bin.join("vesper-mosaic-display"),
        "mosaicDisplayAddr": box_addr,
        "systemdDir": root.join("systemd"),
        "mosaicJoinWaitSecs": 3,
    });
    let cfg: Config = serde_json::from_value(cfg).unwrap();
    let l = Launcher::open(cfg).unwrap();
    l.join(&site.to_string(), Some("123456".into()), None)
        .await
        .unwrap();
    let calls_now = || {
        let c = std::fs::read_to_string(&calls).unwrap_or_default();
        std::fs::write(&calls, "").unwrap();
        c.lines().map(str::to_string).collect::<Vec<_>>()
    };
    let step = |v: &serde_json::Value, id: &str| {
        v["roleStatus"]["run"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .cloned()
            .unwrap_or_default()
    };
    let roles_json = || std::fs::read_to_string(root.join("state/roles.json")).unwrap();

    // The site refuses the code: the step says the program's exit and message.
    std::fs::write(flags.join("refuse"), "").unwrap();
    l.set_setup(Some(vec!["display".into()]), None).unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["roleStatus"]["run"]["state"], "failed", "{v}");
    let ids: Vec<&str> = v["roleStatus"]["run"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["serverOff", "mosaicInstall", "mosaicOn", "mosaicJoin"]
    );
    assert_eq!(
        step(&v, "mosaicInstall")["message"],
        "0.1.0 installed from the site's update channel",
        "{v}"
    );
    let m = step(&v, "mosaicJoin")["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(m.contains("the box didn't take the site's code"), "{m}");
    assert!(m.contains("exit status: 1"), "{m}");
    assert!(
        m.contains("the IDN Node refused the code: the site says no"),
        "{m}"
    );
    assert!(m.contains("join ******"), "{m}");
    assert!(!roles_json().contains("482913"));
    let machine = l.machine_id().to_string();
    assert_eq!(
        calls_now(),
        [
            "systemctl disable --now vesper.service vesper-display.service".to_string(),
            "apt-get install -y -q --allow-downgrades --no-remove -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold vesper-mosaic-display_0.1.0-1_amd64.deb".into(),
            // The machine ID into the unit before its first start.
            "systemctl daemon-reload".into(),
            "systemctl enable --now vesper-mosaic-display.service".into(),
            "systemctl enable --now vesper-mosaic-display.service".into(),
            "vesper-mosaic-display --idn-node client-only join 482913 --site 127.0.0.1 --wait 10".into(),
        ]
    );
    let drop_in = std::fs::read_to_string(
        root.join("systemd/vesper-mosaic-display.service.d/vesper-launcher.conf"),
    )
    .unwrap();
    assert!(
        drop_in.contains(&format!(
            "[Service]\nEnvironment=VESPER_MACHINE_ID={machine}\n"
        )),
        "{drop_in}"
    );
    assert_eq!(
        l.installed("vesper-mosaic-display").version.as_deref(),
        Some("0.1.0")
    );
    assert!(
        l.products()
            .iter()
            .any(|p| p.product == "vesper-mosaic-display"
                && p.health_url == format!("http://{box_addr}/api/v1/box"))
    );
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| *p == format!("POST /api/v1/updates/launchers/{machine}/join-code"))
    );

    // Taken, but the box doesn't join in time: said clearly, retried with a new code.
    std::fs::remove_file(flags.join("refuse")).unwrap();
    std::fs::write(flags.join("silent"), "").unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(
        v["roleStatus"]["run"]["state"], "failed",
        "a failed run waits: {v}"
    );
    assert!(calls_now().is_empty(), "retried only after a while");
    l.roles_changed();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    let m = step(&v, "mosaicJoin")["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(m.contains("isn't in the site after 3 s"), "{m}");
    assert!(
        m.contains("the code went to this machine's IDN Node"),
        "{m}"
    );
    // Only the step that failed ran again.
    assert_eq!(
        calls_now(),
        ["vesper-mosaic-display --idn-node client-only join 482913 --site 127.0.0.1 --wait 10"]
    );

    // Taken, the site waiting for an admin (exit 4): not a refusal; said when it doesn't join.
    std::fs::remove_file(flags.join("silent")).unwrap();
    std::fs::write(flags.join("waiting"), "").unwrap();
    l.roles_changed();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    let m = step(&v, "mosaicJoin")["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(m.contains("isn't in the site after 3 s"), "{m}");
    assert!(m.contains("waits for an admin to approve this box"), "{m}");
    assert!(!m.contains("didn't take"), "{m}");
    assert_eq!(
        calls_now(),
        ["vesper-mosaic-display --idn-node client-only join 482913 --site 127.0.0.1 --wait 10"]
    );

    // The box's service is another IDN Node's client: not tried again for the whole wait, and
    // said what to do (R10 B3-4).
    std::fs::remove_file(flags.join("waiting")).unwrap();
    std::fs::write(flags.join("client"), "").unwrap();
    l.roles_changed();
    let started = std::time::Instant::now();
    l.act_on_roles().await;
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let v = serde_json::to_value(l.setup_view()).unwrap();
    let m = step(&v, "mosaicJoin")["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(m.contains("another IDN Node runs on this machine"), "{m}");
    assert!(m.contains("idn-node service uninstall"), "{m}");
    assert!(!m.contains("482913"), "{m}");
    assert_eq!(
        calls_now(),
        ["vesper-mosaic-display --idn-node client-only join 482913 --site 127.0.0.1 --wait 10"]
    );
    std::fs::remove_file(flags.join("client")).unwrap();

    // Joined (its Node was still starting at the first try).
    l.roles_changed();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["roleStatus"]["run"]["state"], "done", "{v}");
    assert_eq!(v["roleStatus"]["applied"], serde_json::json!(["display"]));
    assert_eq!(
        step(&v, "mosaicJoin")["message"],
        "joined through Main Server (fingerprint fp-test)"
    );
    assert_eq!(
        calls_now(),
        [
            "vesper-mosaic-display --idn-node client-only join 482913 --site 127.0.0.1 --wait 10",
            "vesper-mosaic-display --idn-node client-only join 482913 --site 127.0.0.1 --wait 10",
        ]
    );
    assert!(!roles_json().contains("482913"));
    assert!(
        roles_json().contains("\"mosaic\": true"),
        "{}",
        roles_json()
    );
    // The report carries the box.
    let r = l.report();
    let b = r.mosaic_display.expect("the box in the report");
    assert_eq!(b.fingerprint.as_deref(), Some("fp-test"));
    // Applied once: nothing more.
    l.act_on_roles().await;
    assert!(calls_now().is_empty());

    // A presentation server: the box's service stops, the package stays, the server starts.
    l.set_setup(Some(vec!["presentation".into()]), None)
        .unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["roleStatus"]["run"]["state"], "done", "{v}");
    assert_eq!(
        calls_now(),
        [
            "systemctl disable --now vesper-mosaic-display.service",
            "systemctl enable --now vesper.service",
        ]
    );
    assert_eq!(fx.installed(), "0.1.0");
    assert!(
        roles_json().contains("\"mosaic\": false"),
        "{}",
        roles_json()
    );
    // The role is gone: the report no longer carries the box (it still answers here), so the
    // site's server drops the machine's claim.
    assert_eq!(l.report().mosaic_display, None);

    // Updated while no role runs it (R9 A3-3): its service stays off, so only dpkg's version
    // is checked (nothing answers its health URL), and it is kept, not rolled back.
    let path = root.join("build/vesper-mosaic-display_0.1.1-1_amd64.deb");
    std::fs::write(&path, b"version=0.1.1\n").unwrap();
    let meta = PackageMeta {
        product: "vesper-mosaic-display".into(),
        version: "0.1.1".into(),
        platform: this_platform(),
    };
    let sig = fx
        .signer
        .sign(&Hasher::file(&path).unwrap(), &meta.comment());
    l.add_package(&path, "vesper-mosaic-display_0.1.1-1_amd64.deb", &sig)
        .unwrap();
    let o = l.update("vesper-mosaic-display", "0.1.1").await.unwrap();
    assert_eq!(o.result, protocol::UpdateResult::Installed, "{o:?}");
    assert_eq!(fx.installed(), "0.1.1");
    let c = calls_now();
    assert!(c.iter().all(|c| !c.starts_with("systemctl")), "{c:?}");

    // A display box again: installed and in the site already, so it is only started. Its
    // service was started meanwhile (by an admin) without the machine ID's drop-in: written,
    // and the running service restarted to read it (R10 X2-2). Its active site is this one,
    // known to the box under an old address of its server: matched by the site's id, so no
    // join is made again (R12 B3-2).
    std::fs::write(flags.join("sites"), "").unwrap();
    std::fs::remove_file(root.join("systemd/vesper-mosaic-display.service.d/vesper-launcher.conf"))
        .unwrap();
    std::fs::write(flags.join("running"), "").unwrap();
    l.set_setup(Some(vec!["display".into()]), None).unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["roleStatus"]["run"]["state"], "done", "{v}");
    assert_eq!(step(&v, "mosaicInstall")["state"], "skipped", "{v}");
    assert_eq!(step(&v, "mosaicJoin")["state"], "skipped", "{v}");
    assert_eq!(
        step(&v, "mosaicJoin")["message"],
        "already in the site (fingerprint fp-test)"
    );
    assert_eq!(
        calls_now(),
        [
            "systemctl disable --now vesper.service vesper-display.service",
            "systemctl daemon-reload",
            "systemctl enable --now vesper-mosaic-display.service",
            "systemctl restart vesper-mosaic-display.service",
        ]
    );
    assert!(
        root.join("systemd/vesper-mosaic-display.service.d/vesper-launcher.conf")
            .is_file()
    );
    l.shutdown().await;
}

/// A run that stops partway (a display box picked as a presentation server, with no Vesper
/// server on it: Vesper Mosaic's service is stopped before the server's step fails)
/// doesn't leave the box half set up: picked as a display box again, the Launcher sets it up
/// again; with no role, what that run set up goes.
#[tokio::test(flavor = "multi_thread")]
async fn a_role_run_that_stops_partway_is_undone_when_the_role_changes_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let state = root.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("roles.json"),
        r#"{"applied":["display"],"mosaic":true}"#,
    )
    .unwrap();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state,
        "listen": "127.0.0.1:0",
        "keyDir": null,
        // Vesper Mosaic is looked for: never on GitHub from a test.
        "github": {"enabled": false},
        "products": [],
        "dpkg": {"query": root.join("no-dpkg-query")},
        "system": {"systemctl": root.join("no-systemctl")},
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    let step = |v: &serde_json::Value, id: &str| {
        v["roleStatus"]["run"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .cloned()
            .unwrap_or_default()
    };

    // Picked as a presentation server by mistake: undone, then the server's step fails.
    l.set_setup(Some(vec!["presentation".into()]), None)
        .unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["roleStatus"]["run"]["state"], "failed", "{v}");
    assert_eq!(step(&v, "serverOn")["state"], "failed", "{v}");
    // (Vesper Mosaic isn't installed in this test: its stop is skipped.)
    assert_eq!(step(&v, "mosaicOff")["state"], "skipped", "{v}");
    assert_eq!(v["roleStatus"]["applied"], serde_json::json!([]), "{v}");

    // A display box again: set up again (no package for it in this test, so its step says
    // why).
    l.set_setup(Some(vec!["display".into()]), None).unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(
        v["roleStatus"]["run"]["target"],
        serde_json::json!(["display"]),
        "{v}"
    );
    assert_eq!(step(&v, "mosaicInstall")["state"], "failed", "{v}");

    // No role at all: what that run set up goes (Vesper Mosaic isn't installed: skipped),
    // and the stopped run is over (nothing is retried).
    l.set_setup(Some(vec![]), None).unwrap();
    l.act_on_roles().await;
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["roleStatus"]["run"]["state"], "done", "{v}");
    assert_eq!(step(&v, "mosaicOff")["state"], "skipped", "{v}");
    l.act_on_roles().await;
    let again = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(again["roleStatus"], v["roleStatus"], "nothing retried");
}

/// The Launcher's own update (round 3), with a fake dpkg and systemd: the helper installs the
/// new package (without its Recommends), restarts the Launcher and keeps the version when its health check answers;
/// a version that doesn't come up is replaced by the kept one. The Launcher that starts next
/// records what the helper found.
#[tokio::test(flavor = "multi_thread")]
async fn the_launchers_self_update_helper_keeps_a_healthy_version_and_goes_back_otherwise() {
    let fx = deb_fixture("1.0.0-1");
    let calls = fx.root.join("dpkg/systemctl-calls");
    script(
        &fx.root.join("bin/systemctl"),
        &format!("#!/bin/sh\necho \"$*\" >> '{}'\n", calls.display()),
    );
    let health = fx.cfg.products[0].health_url.clone();
    let config = fx.root.join("launcher.json");
    std::fs::write(
        &config,
        serde_json::to_vec_pretty(&serde_json::json!({
            "stateDir": fx.root.join("state"),
            "listen": "127.0.0.1:0",
            "keyDir": null,
            "healthTimeoutSecs": 2,
            "products": [{
                "product": "vesper-launcher",
                "name": "Vesper Launcher",
                "self": true,
                "install": {"kind": "deb", "units": ["vesper-launcher.service"]},
                "healthUrl": health,
            }],
            "dpkg": {
                "apt": fx.root.join("bin/apt-get"),
                "query": fx.root.join("bin/dpkg-query"),
                "adminDir": fx.root.join("dpkg"),
                "lockTimeoutSecs": 20,
                "aptArchives": fx.root.join("apt"),
            },
            "system": {"systemctl": fx.root.join("bin/systemctl")},
        }))
        .unwrap(),
    )
    .unwrap();
    let build = fx.root.join("build");
    let req = |from: &str, to: &str, healthy: bool| vesper_launcher::selfupdate::Request {
        config: config.clone(),
        product: "vesper-launcher".into(),
        from: Some(from.into()),
        to: to.into(),
        package: fx.deb(&build, to, healthy),
        back: Some(fx.deb(&build, from, true)),
    };
    let state = fx.root.join("state");
    std::fs::create_dir_all(vesper_launcher::selfupdate::dir(&state)).unwrap();
    let run = |r: vesper_launcher::selfupdate::Request| {
        let path = vesper_launcher::selfupdate::dir(&state).join("request.json");
        std::fs::write(&path, serde_json::to_vec(&r).unwrap()).unwrap();
        move || vesper_launcher::selfupdate::run_helper(&path).unwrap()
    };

    // 2.0.0-1 comes up: kept.
    let o = tokio::task::spawn_blocking(run(req("1.0.0-1", "2.0.0-1", true)))
        .await
        .unwrap();
    assert_eq!((o.result, o.done), (UpdateResult::Installed, true), "{o:?}");
    assert_eq!(fx.installed(), "2.0.0-1");
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap(),
        "restart vesper-launcher.service\n"
    );
    // Without its Recommends (the tray's desktop libraries): a headless machine doesn't get
    // them from an update.
    assert!(
        fx.calls()
            .contains("--force-confold --no-install-recommends /"),
        "{}",
        fx.calls()
    );

    // 3.0.0-1 doesn't: 2.0.0-1 is installed again and restarted.
    let o = tokio::task::spawn_blocking(run(req("2.0.0-1", "3.0.0-1", false)))
        .await
        .unwrap();
    assert_eq!(o.result, UpdateResult::RolledBack, "{o:?}");
    assert!(o.message.contains("2.0.0-1 is back"), "{}", o.message);
    assert_eq!(fx.installed(), "2.0.0-1");
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 3);
    assert_eq!(
        vesper_launcher::selfupdate::read_outcome(&state).unwrap(),
        o
    );

    // The Launcher that starts finds its update under way and records the helper's outcome.
    let manifest = serde_json::json!({"products": {"vesper-launcher": {
        "version": "2.0.0-1",
        "inProgress": {"from": "2.0.0-1", "to": "3.0.0-1"},
    }}});
    std::fs::write(state.join("manifest.json"), manifest.to_string()).unwrap();
    let l = Launcher::open(Config::load(&config).unwrap()).unwrap();
    l.start_products().await;
    let i = l.installed("vesper-launcher");
    assert!(i.in_progress.is_none());
    assert_eq!(i.version.as_deref(), Some("2.0.0-1"));
    let u = i.last_update.unwrap();
    assert_eq!(u.result, UpdateResult::RolledBack);
    assert!(u.message.contains("is back"), "{}", u.message);
    // The Launcher isn't started or stopped from its own window.
    assert!(l.stop_product("vesper-launcher").await.is_err());
    assert_eq!(l.overview().kinds["vesper-launcher"], "self");
}

/// The Launcher's own update started from Oriel (owner, 0.5.6 → 0.5.7 on a Windows laptop:
/// "I clicked update and nothing happened"). Once the Launcher started its helper, the next
/// health check saw the old Launcher answer and showed it `running` again, with no outcome:
/// Oriel showed nothing, and when the helper never ran the update stayed marked under way for
/// good (every later Update refused as "under way"). Now it shows `updating` while the helper
/// may still restart it, and when the helper never started it is recorded as a failed update
/// with why, and can be started again.
#[tokio::test(flavor = "multi_thread")]
async fn the_launchers_own_update_shows_updating_and_says_when_its_helper_never_ran() {
    let fx = deb_fixture("0.5.6-1");
    let mut cfg = fx.cfg.clone();
    cfg.products[0].product = "vesper-launcher".into();
    cfg.products[0].name = "Vesper Launcher".into();
    cfg.products[0].is_self = true;
    std::fs::create_dir_all(&cfg.state_dir).unwrap();
    let under_way = |since: chrono::DateTime<chrono::Utc>| {
        let manifest = serde_json::json!({"products": {"vesper-launcher": {
            "version": "0.5.6-1",
            "inProgress": {"from": "0.5.6-1", "to": "0.5.7-1",
                "since": since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)},
        }}});
        std::fs::write(cfg.state_dir.join("manifest.json"), manifest.to_string()).unwrap();
        Launcher::open(cfg.clone()).unwrap()
    };
    let state = |l: &Launcher| {
        l.report()
            .products
            .iter()
            .find(|p| p.product == "vesper-launcher")
            .unwrap()
            .clone()
    };

    // Just started: its helper may still install 0.5.7 and restart the Launcher.
    let l = under_way(chrono::Utc::now());
    l.check().await;
    l.check().await;
    assert_eq!(
        state(&l).state,
        ProductState::Updating,
        "not shown running on 0.5.6"
    );
    assert!(l.installed("vesper-launcher").in_progress.is_some());

    // Ten minutes on, the helper never said it started: failed, with why, and over.
    let l = under_way(chrono::Utc::now() - chrono::Duration::minutes(10));
    l.check().await;
    let i = l.installed("vesper-launcher");
    assert!(i.in_progress.is_none(), "the update can be started again");
    assert_eq!(i.version.as_deref(), Some("0.5.6-1"));
    let p = state(&l);
    assert_eq!(p.state, ProductState::Running);
    let o = p
        .last_update
        .expect("Oriel and the window show the outcome");
    assert_eq!(o.result, UpdateResult::Failed);
    assert_eq!(o.to, "0.5.7-1");
    assert!(
        o.message.contains("didn't start, so nothing changed"),
        "{}",
        o.message
    );
}

/// Rolling the Launcher itself back goes through the self-update helper like an update (the
/// running Launcher never installs its own package): here, with no configuration file for the
/// helper, it fails saying so and dpkg never runs.
#[tokio::test(flavor = "multi_thread")]
async fn the_launchers_own_rollback_goes_through_the_self_update_helper() {
    let fx = deb_fixture("2.0.0-1");
    std::fs::write(
        fx.root.join("apt/vesper-launcher_1.0.0-1_amd64.deb"),
        "version=1.0.0-1\n",
    )
    .unwrap();
    let mut cfg = fx.cfg.clone();
    cfg.products[0].product = "vesper-launcher".into();
    cfg.products[0].is_self = true;
    std::fs::create_dir_all(&cfg.state_dir).unwrap();
    let manifest = serde_json::json!({"products": {"vesper-launcher": {
        "version": "2.0.0-1", "previous": "1.0.0-1",
    }}});
    std::fs::write(cfg.state_dir.join("manifest.json"), manifest.to_string()).unwrap();
    let l = Launcher::open(cfg).unwrap();
    let o = l.rollback("vesper-launcher").await.unwrap();
    assert_eq!(o.result, UpdateResult::Failed, "{o:?}");
    assert!(o.message.contains("configuration file"), "{}", o.message);
    assert_eq!(fx.calls(), "", "dpkg never ran inside the Launcher");
    let i = l.installed("vesper-launcher");
    assert!(i.in_progress.is_none());
    assert_eq!(i.version.as_deref(), Some("2.0.0-1"));
}

/// Products come from `launcher.d/*.json` too (the server's package adds itself there); one in
/// the main file wins over a file of the same ID. Without roles chosen or configured, a machine
/// with the server is reported as a presentation server; without it, it has no role. A file
/// that appears later is picked up by the running Launcher.
#[test]
fn products_come_from_the_configuration_and_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("launcher.json");
    let product = |id: &str, name: &str| {
        serde_json::json!({"product": id, "name": name, "install": {"kind": "dir"},
            "healthUrl": "http://127.0.0.1:9/"})
    };
    std::fs::write(
        &main,
        serde_json::json!({"stateDir": dir.path().join("state"), "keyDir": null,
            "products": [product("vesper-launcher", "Vesper Launcher")]})
        .to_string(),
    )
    .unwrap();
    let alone = Launcher::open(Config::load(&main).unwrap()).unwrap();
    assert!(alone.roles().is_empty());
    std::fs::create_dir_all(dir.path().join("launcher.d")).unwrap();
    std::fs::write(
        dir.path().join("launcher.d/vesper.json"),
        product("vesper", "Vesper").to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("launcher.d/again.json"),
        product("vesper-launcher", "Another").to_string(),
    )
    .unwrap();
    let c = Config::load(&main).unwrap();
    let names: Vec<&str> = c.products.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Vesper Launcher", "Vesper"]);
    assert_eq!(c.path.as_deref(), Some(main.as_path()));
    let l = Launcher::open(c).unwrap();
    assert_eq!(l.roles(), ["presentation"]);
    // A product file that appeared while the Launcher ran (a package installed since, or
    // configured after the Launcher's own): managed from the next check, once.
    alone.pick_up_product_files();
    alone.pick_up_product_files();
    let ids: Vec<String> = alone.products().into_iter().map(|p| p.product).collect();
    assert_eq!(ids, ["vesper-launcher", "vesper"]);
    assert_eq!(alone.report().products.len(), 2);
    assert_eq!(alone.roles(), ["presentation"]);
}

// ---- Releases from GitHub: the direct mode and "Add app" (a fake GitHub, a throwaway key) ----

fn github_config(
    fake: &vesper_releases::fake::FakeGitHub,
) -> vesper_launcher::github::GithubConfig {
    serde_json::from_value(serde_json::json!({
        "api": fake.api(), "repository": "example/vesper", "channel": "stable",
    }))
    .unwrap()
}

/// The fake product as the Vesper server (`vesper`, folder kind), version `version`.
fn server_package(port: u16, version: &str) -> Vec<u8> {
    let exe = std::env::current_exe().unwrap();
    format!(
        "#!/bin/sh\nVESPER_FAKE_PRODUCT_PORT={port} VESPER_FAKE_PRODUCT_VERSION={version} exec '{}' fake_product --exact --nocapture --test-threads=1\n",
        exe.display()
    )
    .into_bytes()
}

/// A Launcher with no church server checks GitHub itself: it offers the newest stable release
/// of its products, downloads and verifies it, and installs it with the usual health check;
/// a package signed by another key is refused.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_church_server_the_launcher_updates_from_github() {
    let fake = vesper_releases::fake::FakeGitHub::start();
    let platform = this_platform();
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    let v1 = server_package(port, "1.1.0");
    fake.release(
        "server-v1.1.0",
        "1.1.0",
        false,
        &[("vesper", platform.as_str(), "vesper-1.1.0", &v1)],
    );
    let beta = server_package(port, "1.2.0-beta1");
    fake.release(
        "server-v1.2.0-beta1",
        "1.2.0-beta1",
        true,
        &[("vesper", platform.as_str(), "vesper-1.2.0-beta1", &beta)],
    );
    let mut cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": dir.path().join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "keys": [fake.public_key()],
        "healthTimeoutSecs": 4,
        "products": [{
            "product": "vesper", "name": "Vesper", "install": {"kind": "dir"},
            "healthUrl": format!("http://127.0.0.1:{port}/api/v1/server"),
        }],
    }))
    .unwrap();
    cfg.github = github_config(&fake);
    let l = Launcher::open(cfg).unwrap();
    // 1.0.0 installed by hand first.
    let v0 = server_package(port, "1.0.0");
    let p0 = dir.path().join("vesper-1.0.0");
    std::fs::write(&p0, &v0).unwrap();
    l.add_package(
        &p0,
        "vesper-1.0.0",
        &fake.sign(&v0, "vesper", "1.0.0", &platform),
    )
    .unwrap();
    assert_eq!(
        l.update("vesper", "1.0.0").await.unwrap().result,
        UpdateResult::Installed
    );

    assert!(l.github_direct(), "no channel: GitHub directly");
    l.check_github().await;
    let ov = serde_json::to_value(l.overview()).unwrap();
    assert_eq!(ov["github"]["direct"], serde_json::json!(true));
    assert!(ov["github"]["status"]["lastSuccess"].is_string(), "{ov}");
    // The stable channel: not the beta.
    assert_eq!(
        ov["available"]["vesper"],
        serde_json::json!("1.1.0"),
        "{ov}"
    );
    // The next check waits for the interval: nothing is asked again.
    let asked = fake.listings().len();
    l.check_github().await;
    assert_eq!(fake.listings().len(), asked);

    // This PC's release channel (This PC ▸ Settings): beta, through the settings API, checks
    // GitHub again at once and finds the pre-release; the configuration file says stable.
    let (api, _) = serve_api(&l);
    let (s, v) = api_json(
        api,
        "PUT",
        "/launcher/v1/settings",
        r#"{"releaseChannel":"beta"}"#,
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["releaseChannel"], "beta");
    let ov = wait_for_github_check(&l, &fake, asked).await;
    assert_eq!(ov["available"]["vesper"], "1.2.0-beta1", "{ov}");
    assert_eq!(
        ov["releaseChannel"],
        serde_json::json!({"channel": "beta", "from": "settings"})
    );
    assert_eq!(ov["github"]["status"]["settings"]["channel"], "beta");
    // Back to stable: what the beta check found is forgotten, and "Check for updates" asks
    // GitHub in the stable channel.
    let asked = fake.listings().len();
    l.set_settings(&serde_json::from_str(r#"{"releaseChannel":"stable"}"#).unwrap())
        .unwrap();
    assert!(
        serde_json::to_value(l.overview()).unwrap()["available"]
            .get("vesper")
            .is_none()
    );
    let (s, v) = api_json(api, "POST", "/launcher/v1/check", "{}").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["found"]["vesper"], "1.1.0", "{v}");
    assert!(fake.listings().len() > asked);

    let a = protocol::LauncherAction::Update {
        product: "vesper".into(),
        version: "1.1.0".into(),
    };
    let o = vesper_launcher::channel::run_action(&l, &a).await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(reported_version(port).as_deref(), Some("1.1.0"));

    // Signed by someone else: refused before anything changes.
    let stranger = TestSigner::generate();
    let bad = server_package(port, "1.3.0");
    let comment = PackageMeta {
        product: "vesper".into(),
        version: "1.3.0".into(),
        platform: platform.clone(),
    }
    .comment();
    fake.raw_release(
        "server-v1.3.0",
        false,
        false,
        vec![
            ("vesper-1.3.0".into(), bad.clone()),
            (
                "vesper-1.3.0.minisig".into(),
                stranger.sign(&Hasher::bytes(&bad), &comment).into_bytes(),
            ),
            (
                "manifest.json".into(),
                serde_json::to_vec(&serde_json::json!({"assets": [
                    {"product": "vesper", "platform": platform, "file": "vesper-1.3.0"}]}))
                .unwrap(),
            ),
        ],
    );
    let a = protocol::LauncherAction::Update {
        product: "vesper".into(),
        version: "1.3.0".into(),
    };
    let e = vesper_launcher::channel::run_action(&l, &a)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("isn't one of"), "{e}");
    assert_eq!(l.installed("vesper").version.as_deref(), Some("1.1.0"));
    l.shutdown().await;
}

/// A GitHub check under way when the release channel changes doesn't bring back what it found
/// in the channel left: it is made again in the channel chosen (R12 B3-1).
#[tokio::test(flavor = "multi_thread")]
async fn a_github_check_under_way_when_the_channel_changes_is_made_again() {
    let fake = vesper_releases::fake::FakeGitHub::start();
    let platform = this_platform();
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    for (tag, v, pre) in [
        ("server-v1.1.0", "1.1.0", false),
        ("server-v1.2.0-beta1", "1.2.0-beta1", true),
    ] {
        let b = server_package(port, v);
        fake.release(
            tag,
            v,
            pre,
            &[("vesper", platform.as_str(), &format!("vesper-{v}"), &b)],
        );
    }
    let mut cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": dir.path().join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "keys": [fake.public_key()],
        "healthTimeoutSecs": 4,
        "products": [{
            "product": "vesper", "name": "Vesper", "install": {"kind": "dir"},
            "healthUrl": format!("http://127.0.0.1:{port}/api/v1/server"),
        }],
    }))
    .unwrap();
    cfg.github = github_config(&fake);
    cfg.github.channel = protocol::ReleaseChannel::Beta;
    let l = Launcher::open(cfg).unwrap();
    let v0 = server_package(port, "1.0.0");
    let p0 = dir.path().join("vesper-1.0.0");
    std::fs::write(&p0, &v0).unwrap();
    l.add_package(
        &p0,
        "vesper-1.0.0",
        &fake.sign(&v0, "vesper", "1.0.0", &platform),
    )
    .unwrap();
    assert_eq!(
        l.update("vesper", "1.0.0").await.unwrap().result,
        UpdateResult::Installed
    );

    // A check in the beta channel waits for GitHub's answer; meanwhile Stable is chosen.
    fake.hold_listings(true);
    let l2 = l.clone();
    let check = tokio::spawn(async move { l2.check_github_now_forced().await });
    for _ in 0..400 {
        if fake.held_listings() > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(fake.held_listings() > 0, "the check asked GitHub");
    l.set_settings(&serde_json::from_str(r#"{"releaseChannel":"stable"}"#).unwrap())
        .unwrap();
    // (What the change itself starts finds the check under way: nothing.)
    assert_eq!(l.check_github_now_forced().await, None);
    fake.hold_listings(false);
    let r = check.await.unwrap();
    assert_eq!(r, Some(None), "{r:?}");
    // The beta found by the check that started in Beta isn't offered: the stable one is.
    let ov = serde_json::to_value(l.overview()).unwrap();
    assert_eq!(ov["available"]["vesper"], "1.1.0", "{ov}");
    assert_eq!(ov["github"]["status"]["checking"], false, "{ov}");
    l.shutdown().await;
}

/// Waits (up to 10 s) for a GitHub check started in the background after `asked` listings to
/// finish: the overview then.
async fn wait_for_github_check(
    l: &Arc<Launcher>,
    fake: &vesper_releases::fake::FakeGitHub,
    asked: usize,
) -> serde_json::Value {
    for _ in 0..200 {
        let ov = serde_json::to_value(l.overview()).unwrap();
        if fake.listings().len() > asked && ov["github"]["status"]["checking"] == false {
            return ov;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("no GitHub check after the release channel changed");
}

/// The release channel chosen on this PC (`settings.json`) takes precedence over the
/// configuration file's `github.channel` (a beta release's packages start on beta), also
/// after a restart; until it is chosen, the configuration file's counts.
#[tokio::test(flavor = "multi_thread")]
async fn the_release_channel_chosen_here_wins_over_the_configuration_file() {
    let fake = vesper_releases::fake::FakeGitHub::start();
    let dir = tempfile::tempdir().unwrap();
    let mut cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": dir.path().join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "keys": [fake.public_key()],
        "products": [],
    }))
    .unwrap();
    cfg.github = github_config(&fake);
    cfg.github.channel = protocol::ReleaseChannel::Beta;
    let l = Launcher::open(cfg.clone()).unwrap();
    let ov = serde_json::to_value(l.overview()).unwrap();
    assert_eq!(
        ov["releaseChannel"],
        serde_json::json!({"channel": "beta", "from": "config"})
    );
    assert_eq!(ov["github"]["status"]["settings"]["channel"], "beta");
    assert!(ov["settings"].get("releaseChannel").is_none(), "{ov}");

    l.set_settings(&serde_json::from_str(r#"{"releaseChannel":"stable"}"#).unwrap())
        .unwrap();
    assert_eq!(l.release_channel(), protocol::ReleaseChannel::Stable);
    l.shutdown().await;
    let saved: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.path().join("state").join("settings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["releaseChannel"], "stable");

    let l = Launcher::open(cfg).unwrap();
    let ov = serde_json::to_value(l.overview()).unwrap();
    assert_eq!(
        ov["releaseChannel"],
        serde_json::json!({"channel": "stable", "from": "settings"})
    );
    assert_eq!(ov["github"]["status"]["settings"]["channel"], "stable");
    l.shutdown().await;
}

/// "Add app" in the Launcher's own window: the catalogue offers only what this machine can run
/// and doesn't have; the install downloads from GitHub (no church server), verifies and
/// installs it, and the Launcher manages the product from then on, also after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn add_app_installs_a_product_this_machine_can_run() {
    let fake = vesper_releases::fake::FakeGitHub::start();
    let linux = "linux-x86_64";
    fake.release(
        "oriel-v0.2.0",
        "0.2.0",
        false,
        &[
            (
                "vesper-oriel",
                linux,
                "vesper-oriel_0.2.0_amd64.deb",
                b"version=0.2.0\n",
            ),
            (
                "vesper-oriel",
                "windows-x86_64",
                "vesper-oriel_0.2.0_x64-setup.exe",
                b"exe",
            ),
        ],
    );
    fake.release(
        "server-v0.2.0",
        "0.2.0",
        false,
        &[(
            "vesper",
            linux,
            "vesper_0.2.0-2_amd64.deb",
            b"version=0.2.0\n",
        )],
    );
    let fx = deb_fixture("");
    let mut cfg = fx.cfg.clone();
    cfg.products.clear();
    cfg.platform = Some(linux.into());
    cfg.roles = vec!["display".into()];
    cfg.keys.push(fake.public_key());
    cfg.github = github_config(&fake);
    let l = Launcher::open(cfg.clone()).unwrap();
    let cat = tokio::task::spawn_blocking({
        let l = l.clone();
        move || l.catalogue()
    })
    .await
    .unwrap()
    .unwrap();
    let ids: Vec<&str> = cat.iter().map(|c| c.product.as_str()).collect();
    // A display box: no Vesper server.
    assert_eq!(ids, ["vesper-oriel"]);
    assert_eq!(cat[0].stable.as_deref(), Some("0.2.0"));

    let add = |product: &str| protocol::LauncherAction::Install {
        product: product.into(),
        version: "0.2.0".into(),
    };
    let o = vesper_launcher::channel::run_action(&l, &add("vesper-oriel"))
        .await
        .unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(
        l.installed("vesper-oriel").version.as_deref(),
        Some("0.2.0")
    );
    assert!(
        l.report()
            .products
            .iter()
            .any(|p| p.product == "vesper-oriel")
    );
    assert!(
        fx.calls().contains("vesper-oriel_0.2.0_amd64.deb"),
        "{}",
        fx.calls()
    );
    // Not twice (a second "Add app" queued before the first ran is nothing to do, and no
    // failed update of the installed product, R8 H02-6); not what the machine can't run.
    let o = vesper_launcher::channel::run_action(&l, &add("vesper-oriel"))
        .await
        .unwrap();
    assert!(o.message.contains("already installed"), "{o:?}");
    assert_eq!(
        l.installed("vesper-oriel").last_update.map(|u| u.result),
        Some(UpdateResult::Installed)
    );
    assert_eq!(
        fx.calls().matches("vesper-oriel_0.2.0_amd64.deb").count(),
        1
    );
    let e = vesper_launcher::channel::run_action(&l, &add("vesper"))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("display box"), "{e}");
    let e = vesper_launcher::channel::run_action(&l, &add("vesper-launcher"))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("can't be added"), "{e}");
    // The refused adds are reported with their reasons (newest first), so Oriel can say why;
    // not the one of a product managed here.
    let failed = l.report().failed_installs;
    let got: Vec<(&str, &str)> = failed
        .iter()
        .map(|f| (f.product.as_str(), f.name.as_str()))
        .collect();
    assert_eq!(
        got,
        [("vesper-launcher", "Vesper Launcher"), ("vesper", "Vesper")]
    );
    assert_eq!(failed[1].outcome.result, UpdateResult::Failed);
    assert_eq!(failed[1].outcome.to, "0.2.0");
    assert!(
        failed[1].outcome.message.contains("display box"),
        "{failed:?}"
    );
    // Kept across a restart.
    l.shutdown().await;
    let again = Launcher::open(cfg).unwrap();
    assert!(again.products().iter().any(|p| p.product == "vesper-oriel"));
}

/// "Add app" queued with a release tag's spelling (`0.3.8-beta23`) installs the package
/// signed `0.3.8~beta23` this Launcher already stores, not looking for it elsewhere
/// (R8 X1-3, X3-5).
#[tokio::test(flavor = "multi_thread")]
async fn a_tags_version_finds_the_package_signed_with_a_tilde() {
    let fx = deb_fixture("");
    let mut cfg = fx.cfg.clone();
    cfg.products.clear();
    cfg.platform = Some(this_platform());
    cfg.roles = vec!["display".into()];
    let l = Launcher::open(cfg).unwrap();
    assert!(
        vesper_launcher::github::template("vesper-oriel", &this_platform()).is_some(),
        "Oriel can be added on this platform"
    );
    // Managed (as "Add app" makes it first), its package stored by an earlier download.
    let a = protocol::LauncherAction::Install {
        product: "vesper-oriel".into(),
        version: "0.3.8-beta23".into(),
    };
    let signed = "0.3.8~beta23";
    let path = fx
        .root
        .join("build")
        .join("vesper-oriel_0.3.8~beta23_amd64.deb");
    std::fs::write(&path, format!("version={signed}\n")).unwrap();
    let meta = PackageMeta {
        product: "vesper-oriel".into(),
        version: signed.into(),
        platform: this_platform(),
    };
    let sig = fx
        .signer
        .sign(&Hasher::file(&path).unwrap(), &meta.comment());
    l.add_product(vesper_launcher::github::template("vesper-oriel", &this_platform()).unwrap())
        .unwrap();
    l.add_package(&path, "vesper-oriel_0.3.8.beta23_amd64.deb", &sig)
        .unwrap();
    assert!(l.stored_package("vesper-oriel", "0.3.8-beta23").is_some());
    assert_eq!(
        l.stored_version("vesper-oriel", "0.3.8-beta23").as_deref(),
        Some(signed)
    );
    let o = vesper_launcher::channel::run_action(&l, &a).await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(l.installed("vesper-oriel").version.as_deref(), Some(signed));
    l.shutdown().await;
}

/// B25: the diagnostics page shows IDN's doctor report (here a saved one, as `idn doctor
/// --json` writes it): groups problems first with IDN's explanation and fix, a missing IDN
/// Node as "not used by this machine yet" (no problem), and the report to copy with the
/// checks, the facts and no keys.
#[tokio::test(flavor = "multi_thread")]
async fn diagnostics_show_idns_doctor_report() {
    use ::idn_doctor::{Check, Facts, Group, Report, SCHEMA, Status, ids};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let report = Report {
        schema: SCHEMA,
        started_unix_ms: 1_764_000_000_000,
        duration_ms: 3_100,
        checks: vec![
            Check::new(
                Group::Network,
                ids::NETWORK_INTERFACE,
                "Network interface",
                Status::Ok,
                "Wired, 1000 Mbit/s.",
            )
            .subject("eth0"),
            Check::new(
                Group::Node,
                ids::NODE_RUNNING,
                "IDN Node",
                Status::Failed,
                "No IDN Node answers on this machine.",
            )
            .fix("Start the IDN Node."),
            Check::new(
                Group::Firewall,
                ids::FIREWALL_STATUS,
                "Firewall",
                Status::Warning,
                "ufw is on; token: eyJhbGciOiJFZERTQSJ9abcdef0123456789abcdef",
            )
            .fix("Allow IDN's ports."),
        ],
        facts: Facts {
            host: "booth-box".into(),
            os: "linux".into(),
            ..Facts::default()
        },
    };
    let saved = root.join("doctor.json");
    std::fs::write(&saved, serde_json::to_vec(&report).unwrap()).unwrap();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "products": [],
        "dpkg": {"query": root.join("no-dpkg-query")},
        "system": {"systemctl": root.join("no-systemctl"), "idnDoctorReport": saved,
                   "idnNodeEndpoint": root.join("no-node.sock")},
    }))
    .unwrap();
    let l = std::sync::Arc::new(Launcher::open(cfg).unwrap());
    let d = vesper_launcher::diagnostics::run(&l).await;
    let doc = &d.doctor;
    assert!(doc.ran);
    assert_eq!(
        doc.level,
        protocol::IdnDoctorLevel::Warning,
        "{}",
        doc.headline
    );
    let groups: Vec<_> = doc.groups.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(groups, ["firewall", "network", "node"]);
    assert_eq!(
        doc.groups[0].checks[0].fix.as_deref(),
        Some("Allow IDN's ports.")
    );
    assert_eq!(doc.groups[2].status, protocol::IdnCheckStatus::Skipped);
    assert_eq!(
        doc.groups[2].checks[0].explanation,
        protocol::idn_doctor::NODE_NOT_USED
    );
    assert!(d.report.contains("Fix: Allow IDN's ports."), "{}", d.report);
    assert!(d.report.contains("\"host\": \"booth-box\""), "{}", d.report);
    assert!(!d.report.contains("eyJhbGci"), "{}", d.report);
    // With an IDN Node running on the machine (its endpoint there), its check counts.
    std::fs::write(root.join("no-node.sock"), "").unwrap();
    let d = vesper_launcher::diagnostics::run(&l).await;
    assert_eq!(d.doctor.level, protocol::IdnDoctorLevel::Problem);
    assert_eq!(d.doctor.groups[0].id, "node");
    // A saved report that can't be read: said, not a crash.
    std::fs::write(&saved, "not json").unwrap();
    let d = vesper_launcher::diagnostics::run(&l).await;
    assert!(!d.doctor.ran);
    assert!(
        d.doctor
            .problem
            .as_deref()
            .unwrap_or("")
            .contains("isn't a doctor report")
    );
}

/// The IDN Node the server or Vesper Mosaic hosts counts in the diagnostics: while the
/// machine's Node endpoint exists, the Node's checks run and a failed one is a problem, not
/// "not used by this machine yet" (R9 A3-2).
#[tokio::test(flavor = "multi_thread")]
async fn diagnostics_count_a_hosted_idn_node() {
    use ::idn_doctor::{Check, Facts, Group, Report, SCHEMA, Status, ids};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let report = Report {
        schema: SCHEMA,
        started_unix_ms: 1_764_000_000_000,
        duration_ms: 1_000,
        checks: vec![
            Check::new(
                Group::Node,
                ids::NODE_RUNNING,
                "IDN Node",
                Status::Failed,
                "The IDN Node doesn't answer.",
            )
            .fix("Restart it."),
        ],
        facts: Facts::default(),
    };
    let saved = root.join("doctor.json");
    std::fs::write(&saved, serde_json::to_vec(&report).unwrap()).unwrap();
    let endpoint = root.join("node.sock");
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "products": [],
        "dpkg": {"query": root.join("no-dpkg-query")},
        "system": {"systemctl": root.join("no-systemctl"), "idnDoctorReport": saved,
                   "idnNodeEndpoint": endpoint},
    }))
    .unwrap();
    let l = std::sync::Arc::new(Launcher::open(cfg).unwrap());
    // No Node anywhere: not used yet.
    let d = vesper_launcher::diagnostics::run(&l).await;
    assert_eq!(
        d.doctor.groups[0].checks[0].explanation,
        protocol::idn_doctor::NODE_NOT_USED
    );
    // The hosted Node's endpoint (no bundled Node, no IDN Node service): its checks count.
    std::fs::write(&endpoint, "").unwrap();
    let d = vesper_launcher::diagnostics::run(&l).await;
    assert_eq!(
        d.doctor.level,
        protocol::IdnDoctorLevel::Problem,
        "{}",
        d.doctor.headline
    );
    assert_eq!(d.doctor.groups[0].id, "node");
    assert_eq!(
        d.doctor.groups[0].checks[0].fix.as_deref(),
        Some("Restart it.")
    );
    l.shutdown().await;
}

/// A tiny loopback HTTP server answering `GET <path>` with `(path, body)` pairs (`200`), else
/// `404`.
fn fake_http(answers: Vec<(&'static str, String)>) -> std::net::SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 2048];
            let mut n = s.read(&mut buf).unwrap_or(0);
            // The whole request (a body may come in its own packet): closing on unread
            // bytes would reset the connection before the answer is read.
            let want = |b: &[u8]| {
                let t = String::from_utf8_lossy(b);
                let head = t.find("\r\n\r\n")?;
                let len = t[..head]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                Some(head + 4 + len)
            };
            while want(&buf[..n]).is_none_or(|w| n < w) && n < buf.len() {
                match s.read(&mut buf[n..]) {
                    Ok(0) | Err(_) => break,
                    Ok(m) => n += m,
                }
            }
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let (status, body) = match answers.iter().find(|(p, _)| *p == path) {
                Some((_, b)) => ("200 OK", b.clone()),
                None => ("404 Not Found", String::new()),
            };
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    addr
}

/// A Node the box or the server should host but couldn't start leaves no endpoint: the
/// diagnostics still count the Node, with the programs' own reasons as a failed check, rather
/// than "no IDN Node runs here" (R10 B6-1).
#[tokio::test(flavor = "multi_thread")]
async fn diagnostics_report_a_node_the_box_or_server_failed_to_host() {
    use ::idn_doctor::{Check, Facts, Group, Report, SCHEMA, Status, ids};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let report = Report {
        schema: SCHEMA,
        started_unix_ms: 1_764_000_000_000,
        duration_ms: 1_000,
        checks: vec![Check::new(
            Group::Node,
            ids::NODE_RUNNING,
            "IDN Node",
            Status::Failed,
            "The IDN Node doesn't answer.",
        )],
        facts: Facts::default(),
    };
    let saved = root.join("doctor.json");
    std::fs::write(&saved, serde_json::to_vec(&report).unwrap()).unwrap();
    let boxa = fake_http(vec![(
        "/api/v1/state",
        r#"{"screens":[],"warning":"no IDN Node: the IDN Node couldn't start in this program (port taken)"}"#.into(),
    )]);
    let server = fake_http(vec![(
        "/api/v1/site",
        r#"{"enabled":true,"idnNode":{"mode":"unavailable","reason":"starting it failed (refused)"}}"#
            .into(),
    )]);
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": root.join("state"),
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "products": [{
            "product": "vesper", "name": "Vesper",
            "install": {"kind": "deb", "units": ["vesper.service"]},
            "healthUrl": format!("http://{server}/api/v1/server"),
        }],
        "dpkg": {"query": root.join("no-dpkg-query")},
        "system": {"systemctl": root.join("no-systemctl"), "idnDoctorReport": saved,
                   "idnNodeEndpoint": root.join("no-node.sock"), "mosaicDisplayAddr": boxa},
    }))
    .unwrap();
    let l = std::sync::Arc::new(Launcher::open(cfg).unwrap());
    let d = vesper_launcher::diagnostics::run(&l).await;
    assert_eq!(
        d.doctor.level,
        protocol::IdnDoctorLevel::Problem,
        "{}",
        d.doctor.headline
    );
    let node = d.doctor.groups.iter().find(|g| g.id == "node").unwrap();
    let hosting = &node.checks[0];
    assert_eq!(hosting.id, protocol::idn_doctor::NODE_HOSTING_CHECK);
    assert!(
        hosting.explanation.contains(
            "Vesper Mosaic has none (the IDN Node couldn't start in this program (port taken))"
        ),
        "{}",
        hosting.explanation
    );
    assert!(
        hosting
            .explanation
            .contains("the Vesper server has none (starting it failed (refused))"),
        "{}",
        hosting.explanation
    );
    // The Node's own check counts too.
    assert!(
        node.checks
            .iter()
            .all(|c| c.explanation != protocol::idn_doctor::NODE_NOT_USED),
        "{node:?}"
    );
    assert!(d.report.contains("IDN Node in Vesper"), "{}", d.report);
    l.shutdown().await;
}

// ---- L2a: what this PC does (roles and products) -------------------------------------------

/// A fake HTTP/1.0 server: `answer(method, path, head, body)` → status, body, and how many
/// body bytes to send before the connection drops (`None`: all of it). `Range: bytes=N-` is
/// for `answer` to serve. The request heads it saw.
fn fake_server(
    answer: impl Fn(&str, &str, &str, &[u8]) -> (u16, Vec<u8>, Option<usize>) + Send + Sync + 'static,
) -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (answer, seen) = (answer.clone(), seen2.clone());
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, mut body) = loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break (String::from_utf8_lossy(&buf).into_owned(), Vec::new());
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&buf[..i]).into_owned(),
                            buf[i + 4..].to_vec(),
                        );
                    }
                };
                let len: usize = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())?
                    })
                    .unwrap_or(0);
                while body.len() < len {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                let mut w = head.split_whitespace();
                let (method, path) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
                seen.lock().unwrap().push(head.clone());
                let (status, out, cut) = answer(method, path, &head, &body);
                let reason = if status < 300 { "OK" } else { "Error" };
                let _ = write!(
                    s,
                    "HTTP/1.0 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                    out.len()
                );
                let _ = s.write_all(&out[..cut.unwrap_or(out.len()).min(out.len())]);
            });
        }
    });
    (addr, seen)
}

/// A fake `.deb` the fake apt "installs": its product and version, padded to `size` bytes.
fn fake_deb(product: &str, version: &str, size: usize) -> Vec<u8> {
    let mut b = format!("product={product}\nversion={version}\n").into_bytes();
    b.resize(size, b'#');
    b
}

/// Fakes for apt-get, dpkg-query (`db/<package>` holds its version) and systemctl, in `root`.
fn fake_system(root: &Path, installed: &[(&str, &str)]) -> serde_json::Value {
    let (bin, db) = (root.join("bin"), root.join("db"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&db).unwrap();
    for (p, v) in installed {
        std::fs::write(db.join(p), v).unwrap();
    }
    std::fs::write(db.join("lock-frontend"), "").unwrap();
    std::fs::write(db.join("lock"), "").unwrap();
    let d = db.display();
    script(
        &bin.join("apt-get"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{d}/calls'\ncase \"$1\" in\nremove) for a; do p=$a; done; rm -f '{d}'/\"$p\";;\ninstall) for a; do case \"$a\" in */*) pr=$(sed -n 's/^product=//p' \"$a\"); ve=$(sed -n 's/^version=//p' \"$a\"); [ -n \"$pr\" ] && printf '%s' \"$ve\" > '{d}'/\"$pr\";; esac; done;;\nesac\nexit 0\n"
        ),
    );
    script(
        &bin.join("dpkg-query"),
        &format!(
            "#!/bin/sh\nfor a; do p=$a; done\n[ -s '{d}'/\"$p\" ] || {{ echo \"dpkg-query: no packages found matching $p\" >&2; exit 1; }}\nprintf 'installed\\t%s' \"$(cat '{d}'/\"$p\")\"\n"
        ),
    );
    script(
        &bin.join("systemctl"),
        &format!("#!/bin/sh\necho \"$*\" >> '{d}/systemctl'\nexit 0\n"),
    );
    serde_json::json!({
        "dpkg": {
            "apt": bin.join("apt-get"),
            "query": bin.join("dpkg-query"),
            "deb": bin.join("no-dpkg-deb"),
            "adminDir": db,
            "lockTimeoutSecs": 10,
            "aptArchives": root.join("apt"),
        },
        "system": {
            "systemctl": bin.join("systemctl"),
            "systemdDir": root.join("systemd"),
            "serverDataDir": root.join("server-data"),
            "siteJoinWaitSecs": 20,
        },
    })
}

/// A site's update channel with `packages` (`(product, version, bytes, signature)`), serving
/// files with `Range`; `cut`: the next file download drops after that many bytes (once).
fn fake_channel(
    packages: Vec<(String, String, Vec<u8>, String)>,
    cut: Arc<std::sync::Mutex<Option<usize>>>,
) -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    fake_server(move |method, path, head, _| {
        let list: Vec<protocol::UpdatePackage> = packages
            .iter()
            .map(|(p, v, b, _)| {
                serde_json::from_value(serde_json::json!({
                    "id": format!("{p}-{v}"), "product": p, "version": v,
                    "platform": this_platform(), "fileName": format!("{p}_{v}_amd64.deb"),
                    "size": b.len(), "sha256": "", "keyId": "", "trustedComment": "",
                    "uploadedAt": "2026-11-29T00:00:00Z",
                }))
                .unwrap()
            })
            .collect();
        if method == "GET" && path == "/api/v1/updates/packages" {
            return (200, serde_json::to_vec(&list).unwrap(), None);
        }
        for (p, v, bytes, sig) in &packages {
            let base = format!("/api/v1/updates/packages/{p}-{v}/");
            match path.strip_prefix(&base) {
                Some("signature") => return (200, sig.clone().into_bytes(), None),
                Some("file") => {
                    let from = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Range: bytes="))
                        .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok())
                        .unwrap_or(0);
                    let status = if from > 0 { 206 } else { 200 };
                    return (status, bytes[from..].to_vec(), cut.lock().unwrap().take());
                }
                _ => {}
            }
        }
        if method == "PUT" {
            return (200, br#"{"actions":[]}"#.to_vec(), None);
        }
        (404, b"{}".to_vec(), None)
    })
}

fn signed(signer: &TestSigner, product: &str, version: &str, bytes: &[u8]) -> String {
    let meta = PackageMeta {
        product: product.into(),
        version: version.into(),
        platform: this_platform(),
    };
    signer.sign(&Hasher::bytes(bytes), &meta.comment())
}

fn run_of(l: &Launcher) -> serde_json::Value {
    serde_json::to_value(l.machine_run()).unwrap()
}

fn progress_of(run: &serde_json::Value, key: &str) -> serde_json::Value {
    run["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == key)
        .cloned()
        .unwrap_or_default()
}

/// An operator station gets Oriel from the site's channel. The first download drops at 60 %:
/// the run fails in plain words (with the details), keeps what arrived, and carrying on asks
/// only for the rest. Unticked, Oriel is removed; a package that isn't signed by a trusted key
/// is refused and its download not kept.
#[tokio::test(flavor = "multi_thread")]
async fn an_operator_station_gets_oriel_and_a_dropped_download_carries_on() {
    use vesper_launcher::machine::{Choice, Source};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let signer = TestSigner::generate();
    let good = fake_deb("vesper-oriel", "1.0.0", 300_000);
    let cut = Arc::new(std::sync::Mutex::new(Some(180_000)));
    let (addr, seen) = fake_channel(
        vec![(
            "vesper-oriel".into(),
            "1.0.0".into(),
            good.clone(),
            signed(&signer, "vesper-oriel", "1.0.0", &good),
        )],
        cut.clone(),
    );
    let mut cfg = fake_system(root, &[]);
    cfg["stateDir"] = root.join("state").to_string_lossy().into();
    cfg["listen"] = "127.0.0.1:0".into();
    cfg["keyDir"] = serde_json::Value::Null;
    cfg["keys"] = serde_json::json!([signer.public().to_text()]);
    cfg["products"] = serde_json::json!([]);
    cfg["github"] = serde_json::json!({"enabled": false});
    cfg["channel"] = serde_json::json!({"url": format!("http://{addr}"), "token": "tok-1"});
    let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
    let operator = |ticks: &[(&str, bool)]| Choice {
        role: "operator".into(),
        products: ticks.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        ..Choice::default()
    };
    l.set_machine(operator(&[]), Some(Source::Site), None)
        .unwrap();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "failed", "{run}");
    let p = progress_of(&run, "oriel");
    assert_eq!(p["phase"], "failed", "{p}");
    let m = p["message"].as_str().unwrap();
    assert!(
        m.contains("stopped at 60%") && m.contains("carries on from 60%"),
        "{m}"
    );
    assert!(p["details"].as_str().unwrap().contains("attempt 1"), "{p}");
    assert_eq!(run["steps"][0]["id"], "orielInstall");
    assert_eq!(run["steps"][0]["message"], p["message"]);
    let part = root.join("state/downloads/site-vesper-oriel-1.0.0.part");
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 180_000);

    // Carried on: only the rest is downloaded.
    l.resume_run();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "done", "{run}");
    let p = progress_of(&run, "oriel");
    assert_eq!(
        (p["phase"].as_str(), p["percent"].as_u64()),
        (Some("done"), Some(100))
    );
    assert_eq!(p["attempt"], 2);
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|h| h.contains("Range: bytes=180000-")),
        "no ranged request"
    );
    assert!(!part.exists());
    assert_eq!(
        std::fs::read_to_string(root.join("db/vesper-oriel")).unwrap(),
        "1.0.0"
    );
    assert_eq!(
        l.installed("vesper-oriel").version.as_deref(),
        Some("1.0.0")
    );
    let view = serde_json::to_value(l.machine_view().await).unwrap();
    assert_eq!(view["role"], "operator");
    assert_eq!(view["roleChosen"], true);
    let oriel = &view["products"][0];
    assert_eq!(
        (oriel["key"].as_str(), oriel["installed"].as_bool()),
        (Some("oriel"), Some(true))
    );

    // Unticked: removed (apt remove, no purge).
    l.set_machine(operator(&[("oriel", false)]), None, None)
        .unwrap();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "done", "{run}");
    assert_eq!(run["steps"][0]["id"], "orielRemove");
    assert!(!root.join("db/vesper-oriel").exists());
    assert!(
        std::fs::read_to_string(root.join("db/calls"))
            .unwrap()
            .contains("remove -y -q vesper-oriel")
    );
    assert_eq!(l.installed("vesper-oriel").version, None);
    assert_eq!(progress_of(&run, "oriel")["phase"], "removed");
}

/// A package signed by a key the Launcher doesn't trust is refused (its download not kept);
/// with "From a file" the packages given to the Launcher are installed, and none given says so.
#[tokio::test(flavor = "multi_thread")]
async fn an_untrusted_package_is_refused_and_a_given_file_is_installed() {
    use vesper_launcher::machine::{Choice, Source};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (signer, stranger) = (TestSigner::generate(), TestSigner::generate());
    let bad = fake_deb("vesper-oriel", "2.0.0", 50_000);
    let (addr, _) = fake_channel(
        vec![(
            "vesper-oriel".into(),
            "2.0.0".into(),
            bad.clone(),
            signed(&stranger, "vesper-oriel", "2.0.0", &bad),
        )],
        Arc::new(std::sync::Mutex::new(None)),
    );
    let mut cfg = fake_system(root, &[]);
    cfg["stateDir"] = root.join("state").to_string_lossy().into();
    cfg["keyDir"] = serde_json::Value::Null;
    cfg["keys"] = serde_json::json!([signer.public().to_text()]);
    cfg["github"] = serde_json::json!({"enabled": false});
    cfg["channel"] = serde_json::json!({"url": format!("http://{addr}"), "token": "tok-1"});
    let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
    let operator = Choice {
        role: "operator".into(),
        ..Choice::default()
    };
    l.set_machine(operator.clone(), None, None).unwrap();
    l.act_on_roles().await;
    let p = progress_of(&run_of(&l), "oriel");
    assert_eq!(p["phase"], "failed", "{p}");
    assert!(
        p["message"]
            .as_str()
            .unwrap()
            .contains("isn't signed by Vesper"),
        "{p}"
    );
    assert!(
        !root
            .join("state/downloads/site-vesper-oriel-2.0.0.part")
            .exists()
    );
    assert!(!root.join("db/vesper-oriel").exists());

    // From a file: nothing given yet.
    l.set_machine(operator.clone(), Some(Source::File), None)
        .unwrap();
    l.act_on_roles().await;
    let p = progress_of(&run_of(&l), "oriel");
    assert!(p["message"].as_str().unwrap().contains(".minisig"), "{p}");
    // Given through the local API (`POST /launcher/v1/packages`, as the setup's "from a file"
    // sends it): Oriel isn't managed here yet; its signed package makes it managed and is stored,
    // then installed. A package signed by another key is refused and manages nothing.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(l.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let upload = |body: Vec<u8>, sig: String| async move {
        use base64::Engine;
        let sig = base64::engine::general_purpose::STANDARD.encode(sig);
        send(
            addr,
            &format!(
                "POST /launcher/v1/packages?file=vesper-oriel_1.5.0_amd64.deb HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nX-Vesper-Signature: {sig}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n{}",
                addr.port(),
                body.len(),
                String::from_utf8(body).unwrap()
            ),
        )
        .await
    };
    let good = fake_deb("vesper-oriel", "1.5.0", 1000);
    assert!(l.products().iter().all(|p| p.product != "vesper-oriel"));
    let (s, b) = upload(
        good.clone(),
        signed(&stranger, "vesper-oriel", "1.5.0", &good),
    )
    .await;
    assert_eq!(s, 422, "{b}");
    assert!(l.products().iter().all(|p| p.product != "vesper-oriel"));
    let (s, b) = upload(
        good.clone(),
        signed(&signer, "vesper-oriel", "1.5.0", &good),
    )
    .await;
    assert_eq!(s, 201, "{b}");
    assert!(b.contains("\"version\":\"1.5.0\""), "{b}");
    assert!(l.products().iter().any(|p| p.product == "vesper-oriel"));
    l.set_machine(operator, Some(Source::File), None).unwrap();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "done", "{run}");
    assert_eq!(progress_of(&run, "oriel")["from"], "file");
    assert_eq!(
        std::fs::read_to_string(root.join("db/vesper-oriel")).unwrap(),
        "1.5.0"
    );
}

/// A server joining an existing site, through the local API: the review, the server joining
/// the site (waiting for approval there), the Launcher joining through its own server with that
/// server's code; then made an operator station: the review asks for confirmation, the server's
/// library and settings are backed up (not its caches or media) and the server removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_joins_a_site_and_leaving_the_role_keeps_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let joined = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (polls2, joined2) = (polls.clone(), joined.clone());
    let (local, seen) = fake_server(move |method, path, _, body| {
        use std::sync::atomic::Ordering::SeqCst;
        let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let j = |v: serde_json::Value| (200, v.to_string().into_bytes(), None);
        match (method, path) {
            ("GET", "/api/v1/server") => {
                j(serde_json::json!({"name": "Booth Server", "version": "0.1.0"}))
            }
            ("POST", "/api/v1/site/join") => {
                assert_eq!(body["server"], "192.0.2.10");
                assert_eq!(body["code"], "482913");
                joined2.store(true, SeqCst);
                j(serde_json::json!({"state": "starting"}))
            }
            ("GET", "/api/v1/site/membership") => {
                if !joined2.load(SeqCst) {
                    return j(serde_json::json!({"state": "none"}));
                }
                if polls2.fetch_add(1, SeqCst) < 2 {
                    j(
                        serde_json::json!({"state": "waitingForApproval", "code": "482 913", "connected": false}),
                    )
                } else {
                    j(
                        serde_json::json!({"state": "enrolled", "server": "192.0.2.10:5959", "connected": true}),
                    )
                }
            }
            ("GET", "/api/v1/site/pairing-code") => {
                j(serde_json::json!({"code": "123456", "expiresInSeconds": 60}))
            }
            ("POST", "/api/v1/pair") if body["code"] == "123456" => {
                j(serde_json::json!({"token": "tok-1", "clientId": "key-1"}))
            }
            ("PUT", _) => j(serde_json::json!({"actions": []})),
            _ => (404, b"{}".to_vec(), None),
        }
    });
    let data = root.join("server-data");
    for (p, t) in [
        ("machine/server.json", "{\"name\":\"Booth Server\"}"),
        ("codex/collections/c1/collection.json", "{}"),
        ("cache/thumbnails/t.png", "x"),
        ("codex/library/item.bin", "media"),
    ] {
        std::fs::create_dir_all(data.join(p).parent().unwrap()).unwrap();
        std::fs::write(data.join(p), t).unwrap();
    }
    let mut cfg = fake_system(&root, &[("vesper", "0.1.0")]);
    cfg["stateDir"] = root.join("state").to_string_lossy().into();
    cfg["keyDir"] = serde_json::Value::Null;
    cfg["github"] = serde_json::json!({"enabled": false});
    cfg["products"] = serde_json::json!([{
        "product": "vesper", "name": "Vesper",
        "install": {"kind": "deb", "units": ["vesper.service"]},
        "healthUrl": format!("http://{local}/api/v1/server"),
    }]);
    let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(l.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let host = format!("127.0.0.1:{}", addr.port());
    let call = |method: &'static str, path: &'static str, body: serde_json::Value| {
        let host = host.clone();
        async move {
            let b = body.to_string();
            send(
                addr,
                &format!(
                    "{method} /launcher/v1/{path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}",
                    b.len()
                ),
            )
            .await
        }
    };

    // Nothing chosen with this Launcher yet: the role matching what is here (a server
    // installed, no Oriel), and nothing is changed for it.
    let (s, b) = call("GET", "machine", serde_json::Value::Null).await;
    assert_eq!(s, 200, "{b}");
    let v: serde_json::Value = serde_json::from_str(&b).unwrap();
    assert_eq!(
        (
            v["role"].clone(),
            v["roleChosen"].clone(),
            v["run"]["state"].clone()
        ),
        ("server".into(), false.into(), "idle".into())
    );
    assert_eq!(v["roles"].as_array().unwrap().len(), 4);
    // The setup's questions are answered on the page (a first-run helper): no route suggests a role.
    let (s, _) = call("GET", "machine/recommend", serde_json::Value::Null).await;
    assert_eq!(s, 404);

    let server =
        serde_json::json!({"role": "server", "site": {"mode": "join", "server": "192.0.2.10"}});
    let (s, b) = call("POST", "machine/review", server.clone()).await;
    assert_eq!(s, 200, "{b}");
    let r: serde_json::Value = serde_json::from_str(&b).unwrap();
    assert_eq!(r["kept"][0]["key"], "server");
    assert_eq!(r["library"], "site");
    assert_eq!(r["needsConfirm"], false);
    assert!(l.setup_view().first_run);
    let mut put = server.clone();
    put["code"] = "482 913".into();
    let (s, b) = call("PUT", "machine", put).await;
    assert_eq!(s, 200, "{b}");
    // A PC an earlier Launcher set up: choosing its products here (Add or remove products)
    // ends the first run, so the setup never opens by itself there (R12 B4-1).
    assert!(!l.setup_view().first_run);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let run = loop {
        let run = run_of(&l);
        if run["state"] == "done" || run["state"] == "failed" {
            break run;
        }
        assert!(std::time::Instant::now() < deadline, "{run}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(run["state"], "done", "{run}");
    let ids: Vec<&str> = run["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["serverOn", "library", "siteJoin", "ownJoin"]);
    assert_eq!(progress_of(&run, "site")["phase"], "done");
    assert!(
        polls.load(std::sync::atomic::Ordering::SeqCst) >= 3,
        "it waited for approval"
    );
    assert!(matches!(
        l.setup_view().join,
        vesper_launcher::setup::JoinState::Joined { .. }
    ));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|h| h.starts_with("GET /api/v1/site/pairing-code"))
    );

    // Made an operator station without Oriel: removing the server asks first.
    let op = serde_json::json!({"role": "operator", "products": {"oriel": false}});
    let (s, b) = call("POST", "machine/review", op.clone()).await;
    let r: serde_json::Value = serde_json::from_str(&b).unwrap();
    assert_eq!(
        (s, r["removed"][0]["key"].clone(), r["needsConfirm"].clone()),
        (200, "server".into(), true.into()),
        "{r}"
    );
    assert_eq!(r["kept"][0]["key"], "place", "{r}");
    let (s, b) = call("PUT", "machine", op.clone()).await;
    assert_eq!(s, 409, "{b}");
    assert!(b.contains("\"confirm\""), "{b}");
    let mut op = op;
    op["confirm"] = true.into();
    let (s, b) = call("PUT", "machine", op).await;
    assert_eq!(s, 200, "{b}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let run = loop {
        let run = run_of(&l);
        if run["target"] == serde_json::json!([])
            && (run["state"] == "done" || run["state"] == "failed")
        {
            break run;
        }
        assert!(std::time::Instant::now() < deadline, "{run}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(run["state"], "done", "{run}");
    let ids: Vec<&str> = run["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["serverOff", "serverBackup", "serverRemove"]);
    assert!(!root.join("db/vesper").exists());
    let backups: Vec<_> = std::fs::read_dir(root.join("state/backups"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(backups.len(), 1);
    let b = backups[0].path();
    assert!(b.join("machine/server.json").is_file());
    assert!(b.join("codex/collections/c1/collection.json").is_file());
    assert!(!b.join("cache").exists() && !b.join("codex/library").exists());
    // The PC keeps its place in the site.
    assert!(matches!(
        l.setup_view().join,
        vesper_launcher::setup::JoinState::Joined { .. }
    ));
    let sc = std::fs::read_to_string(root.join("db/systemctl")).unwrap();
    assert!(
        sc.contains("enable --now vesper.service") && sc.contains("disable --now vesper.service"),
        "{sc}"
    );
}

/// Cancel stops a run at its next step (or read) and it isn't tried again until the person
/// carries on.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_run_waits_until_the_person_carries_on() {
    use vesper_launcher::machine::Choice;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut cfg = fake_system(root, &[]);
    cfg["stateDir"] = root.join("state").to_string_lossy().into();
    cfg["keyDir"] = serde_json::Value::Null;
    cfg["github"] = serde_json::json!({"enabled": false});
    let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
    l.set_machine(
        Choice {
            role: "operator".into(),
            ..Choice::default()
        },
        None,
        None,
    )
    .unwrap();
    l.act_on_roles().await;
    assert_eq!(run_of(&l)["state"], "failed");
    l.cancel_machine_run();
    assert_eq!(run_of(&l)["state"], "cancelled");
    // Not tried again by itself (the minute's retry, a join).
    l.roles_changed();
    l.act_on_roles().await;
    assert_eq!(run_of(&l)["state"], "cancelled");
    assert_eq!(progress_of(&run_of(&l), "oriel")["attempt"], 1);
    l.resume_run();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "failed", "{run}");
    assert_eq!(progress_of(&run, "oriel")["attempt"], 2);
}

/// A server starting a new site names it with the name typed in the setup (`PUT
/// /api/v1/site/name` on this PC, without a key, before the Launcher joins its own server);
/// a site named already refuses it, and its own name (`GET /api/v1/site`) is kept instead.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_site_is_named_once_and_a_named_one_keeps_its_name() {
    use vesper_launcher::machine::{Choice, SiteChoice, SiteMode};
    for already in [None, Some("Example Hall")] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let named = Arc::new(std::sync::Mutex::new(already.map(str::to_string)));
        let named2 = named.clone();
        let (local, seen) = fake_server(move |method, path, headers, body| {
            let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
            let j = |v: serde_json::Value| (200, v.to_string().into_bytes(), None);
            match (method, path) {
                ("GET", "/api/v1/server") => {
                    j(serde_json::json!({"name": "Booth Server", "version": "0.1.0"}))
                }
                ("PUT", "/api/v1/site/name") => {
                    // Keyless, as the server's own machine.
                    assert!(!headers.to_ascii_lowercase().contains("authorization"));
                    let mut n = named2.lock().unwrap();
                    if n.is_some() {
                        return (403, b"{\"error\":{\"code\":\"forbidden\"}}".to_vec(), None);
                    }
                    *n = body["name"].as_str().map(str::to_string);
                    j(serde_json::json!({"name": body["name"]}))
                }
                ("GET", "/api/v1/site") => {
                    j(serde_json::json!({"name": named2.lock().unwrap().clone(), "nameSet": true}))
                }
                ("GET", "/api/v1/site/pairing-code") => {
                    j(serde_json::json!({"code": "123456", "expiresInSeconds": 60}))
                }
                ("POST", "/api/v1/pair") if body["code"] == "123456" => {
                    j(serde_json::json!({"token": "tok-1", "clientId": "key-1"}))
                }
                ("PUT", _) => j(serde_json::json!({"actions": []})),
                _ => (404, b"{}".to_vec(), None),
            }
        });
        let mut cfg = fake_system(&root, &[("vesper", "0.1.0")]);
        cfg["stateDir"] = root.join("state").to_string_lossy().into();
        cfg["keyDir"] = serde_json::Value::Null;
        cfg["github"] = serde_json::json!({"enabled": false});
        cfg["products"] = serde_json::json!([{
            "product": "vesper", "name": "Vesper",
            "install": {"kind": "deb", "units": ["vesper.service"]},
            "healthUrl": format!("http://{local}/api/v1/server"),
        }]);
        let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
        let c = Choice {
            role: "server".into(),
            site: SiteChoice {
                mode: SiteMode::New,
                name: Some("Example Church".into()),
                ..SiteChoice::default()
            },
            ..Choice::default()
        };
        l.set_machine(c.clone(), None, None).unwrap();
        l.act_on_roles().await;
        let run = run_of(&l);
        assert_eq!(run["state"], "done", "{run}");
        let want = already.unwrap_or("Example Church");
        assert_eq!(named.lock().unwrap().as_deref(), Some(want));
        {
            let seen = seen.lock().unwrap();
            assert!(seen.iter().any(|h| h.starts_with("PUT /api/v1/site/name")));
            assert_eq!(
                seen.iter().any(|h| h.starts_with("GET /api/v1/site ")),
                already.is_some()
            );
        }
        // (After the run's requests: This PC reads the server's `GET site` for its IDN sites.)
        assert_eq!(l.machine_view().await.site.name.as_deref(), Some(want));
        // Codex unticked after that run finished: the library step is planned again and runs
        // (not passed over as done in the finished run), and the run is done (R11 B3-1).
        let library = |v: &serde_json::Value| v["library"].clone();
        let view = serde_json::to_value(l.machine_view().await).unwrap();
        assert_eq!(library(&view), "here", "{view}");
        let mut c = c.clone();
        c.products.insert("codex".into(), false);
        l.set_machine(c, None, None).unwrap();
        l.act_on_roles().await;
        let run = run_of(&l);
        assert_eq!(run["state"], "done", "{run}");
        let ids: Vec<&str> = run["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["library"], "{run}");
        let view = serde_json::to_value(l.machine_view().await).unwrap();
        assert_eq!(library(&view), "none", "{view}");
    }
}

/// The Vesper server on this PC, as the Launcher sets it up, whose update channel has
/// `packages` (`(product, version, bytes, signature)`; more may come), and a Launcher for it on
/// a PC with (`desktop`) or without a display manager.
type Packages = Arc<std::sync::Mutex<Vec<(String, String, Vec<u8>, String)>>>;

fn server_pc(root: &Path, signer: &TestSigner, desktop: bool) -> (Arc<Launcher>, Packages) {
    server_pc_in_use(root, signer, desktop, Arc::default())
}

/// [`server_pc`], whose server says a service is on while `in_use`.
fn server_pc_in_use(
    root: &Path,
    signer: &TestSigner,
    desktop: bool,
    in_use: Arc<std::sync::atomic::AtomicBool>,
) -> (Arc<Launcher>, Packages) {
    let packages = Packages::default();
    let served = packages.clone();
    let (local, _) = fake_server(move |method, path, _, body| {
        let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let j = |v: serde_json::Value| (200, v.to_string().into_bytes(), None);
        let packages = served.lock().unwrap();
        for (p, v, bytes, sig) in packages.iter() {
            match path.strip_prefix(&format!("/api/v1/updates/packages/{p}-{v}/")) {
                Some("signature") => return (200, sig.clone().into_bytes(), None),
                Some("file") => return (200, bytes.clone(), None),
                _ => {}
            }
        }
        match (method, path) {
            ("GET", "/api/v1/server") => j(serde_json::json!({
                "name": "Booth Server", "version": "0.1.0",
                "inUse": in_use.load(std::sync::atomic::Ordering::SeqCst),
            })),
            ("PUT", "/api/v1/site/name") => j(serde_json::json!({"name": body["name"]})),
            ("GET", "/api/v1/site/pairing-code") => {
                j(serde_json::json!({"code": "123456", "expiresInSeconds": 60}))
            }
            ("POST", "/api/v1/pair") => {
                j(serde_json::json!({"token": "tok-1", "clientId": "key-1"}))
            }
            ("GET", "/api/v1/updates/packages") => j(packages
                .iter()
                .map(|(p, v, b, _)| {
                    serde_json::json!({
                        "id": format!("{p}-{v}"), "product": p, "version": v,
                        "platform": this_platform(), "fileName": format!("{p}_{v}_amd64.deb"),
                        "size": b.len(), "sha256": "", "keyId": "", "trustedComment": "",
                        "uploadedAt": "2026-12-27T00:00:00Z",
                    })
                })
                .collect()),
            ("PUT", _) => j(serde_json::json!({"actions": []})),
            _ => (404, b"{}".to_vec(), None),
        }
    });
    let mut cfg = fake_system(root, &[("vesper", "0.1.0")]);
    cfg["stateDir"] = root.join("state").to_string_lossy().into();
    cfg["keyDir"] = serde_json::Value::Null;
    cfg["keys"] = serde_json::json!([signer.public().to_text()]);
    cfg["github"] = serde_json::json!({"enabled": false});
    cfg["products"] = serde_json::json!([{
        "product": "vesper", "name": "Vesper",
        "install": {"kind": "deb", "units": ["vesper.service"]},
        "healthUrl": format!("http://{local}/api/v1/server"),
    }]);
    if desktop {
        display_manager(root);
    }
    let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
    (l, packages)
}

/// The link an enabled display manager has among systemd's units.
fn display_manager(root: &Path) {
    let units = root.join("systemd");
    std::fs::create_dir_all(&units).unwrap();
    std::fs::write(root.join("gdm.service"), "[Unit]\n").unwrap();
    std::os::unix::fs::symlink(
        root.join("gdm.service"),
        units.join("display-manager.service"),
    )
    .unwrap();
}

/// A package of `product` in the server's update channel.
fn publish(to: &Packages, signer: &TestSigner, product: &str) {
    let deb = fake_deb(product, "1.0.0", 10_000);
    let sig = signed(signer, product, "1.0.0", &deb);
    to.lock()
        .unwrap()
        .push((product.into(), "1.0.0".into(), deb, sig));
}

fn new_site(role: &str, ticks: &[(&str, bool)]) -> vesper_launcher::machine::Choice {
    serde_json::from_value(serde_json::json!({
        "role": role,
        "products": ticks.iter().map(|(k, v)| (k.to_string(), *v)).collect::<std::collections::BTreeMap<_, _>>(),
        "site": {"mode": "new", "name": "Example Church"},
    }))
    .unwrap()
}

/// The notes of the apps the server goes without, in a run.
fn missing_notes(run: &serde_json::Value) -> Vec<String> {
    run["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["note"].as_str().unwrap().to_string())
        .collect()
}

/// An app never fails a server's setup: with no package of any of the four, the setup ends
/// done, names each in a note, isn't started again, and gets them once they can be had.
#[tokio::test(flavor = "multi_thread")]
async fn a_servers_setup_goes_on_without_its_apps_and_gets_them_later() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let signer = TestSigner::generate();
    let (l, packages) = server_pc(root, &signer, true);
    l.set_machine(
        new_site("both", &[("transept", true), ("cantor", true)]),
        None,
        None,
    )
    .unwrap();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "done", "{run}");
    let steps = run["steps"].as_array().unwrap();
    let state = |id: &str| {
        steps
            .iter()
            .find(|s| s["id"] == id)
            .unwrap_or_else(|| panic!("{id} in {run}"))["state"]
            .clone()
    };
    assert_eq!(state("serverOn"), "done");
    assert_eq!(state("ownJoin"), "done");
    let apps = [
        ("oriel", "orielInstall", "vesper-oriel"),
        ("site-manager", "siteManagerInstall", "vesper-site-manager"),
        ("transept", "transeptInstall", "vesper-transept"),
        ("cantor", "cantorInstall", "vesper-cantor"),
    ];
    for (key, step, _) in apps {
        assert_eq!(state(step), "skipped", "{run}");
        assert_eq!(progress_of(&run, key)["phase"], "later", "{run}");
    }
    let notes = missing_notes;
    let n = notes(&run);
    assert_eq!(n.len(), 4, "{n:?}");
    assert!(n.iter().all(|n| n.contains("isn't installed yet")), "{n:?}");
    let manager = n.iter().find(|n| n.starts_with("Site Manager")).unwrap();
    assert!(manager.contains("/admin/ in a web browser"), "{manager}");

    // Not tried again at each pass, and the finished run stays as it was.
    for (_, _, product) in apps {
        publish(&packages, &signer, product);
    }
    // (In the day: at night it would get them.)
    l.act_on_roles_at(march(1, 10, 0)).await;
    assert_eq!(run_of(&l), run);
    // Tried again while the first setup is open (this PC had its server before, which ends it):
    // all there also in the day, no note left, still that run.
    l.set_setup(None, Some(false)).unwrap();
    l.act_on_roles_at(march(1, 10, 0)).await;
    for (_, _, product) in apps {
        assert_eq!(l.installed(product).version.as_deref(), Some("1.0.0"));
    }
    let after = run_of(&l);
    assert_eq!(
        (&after["state"], &after["at"]),
        (&serde_json::json!("done"), &run["at"])
    );
    assert!(notes(&after).is_empty(), "{after}");

    // A step the server itself needs still fails the run.
    let dir = tempfile::tempdir().unwrap();
    let (l, _) = server_pc(dir.path(), &signer, true);
    script(
        &dir.path().join("bin/systemctl"),
        "#!/bin/sh\necho broken >&2\nexit 1\n",
    );
    l.set_machine(new_site("server", &[]), None, None).unwrap();
    l.act_on_roles().await;
    assert_eq!(run_of(&l)["state"], "failed", "{}", run_of(&l));
}

/// This PC's time in a test: `day` March 2026, `hour`:`minute`.
fn march(day: u32, hour: u32, minute: u32) -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 3, day)
        .unwrap()
        .and_hms_opt(hour, minute, 0)
        .unwrap()
}

/// The setup finished without its apps: tried again in the day they are only downloaded, and
/// they are installed between 2 and 3 at night (once a night, from the store when the server
/// has none then), or at once when a person asks; adding another app isn't asking.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_left_out_is_installed_at_night_or_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let signer = TestSigner::generate();
    let (l, packages) = server_pc(dir.path(), &signer, true);
    let version = |p: &str| l.installed(p).version;
    let (oriel, manager) = ("vesper-oriel", "vesper-site-manager");
    let notes = || missing_notes(&run_of(&l)).join("\n");
    l.set_machine(new_site("both", &[]), None, None).unwrap();
    l.act_on_roles_at(march(1, 9, 0)).await;
    assert_eq!(run_of(&l)["state"], "done", "{}", run_of(&l));
    l.set_setup(None, Some(true)).unwrap();

    // In the day: downloaded, not installed, also after a restart or a join.
    publish(&packages, &signer, oriel);
    for (h, m) in [(10, 0), (1, 59), (3, 0)] {
        l.roles_changed();
        l.act_on_roles_at(march(1, h, m)).await;
        assert_eq!(version(oriel), None, "{h}:{m}");
        assert!(l.stored_version(oriel, "1.0.0").is_some(), "{h}:{m}");
        assert!(notes().contains("Oriel isn't installed yet: it is downloaded."));
        assert!(l.products().iter().all(|p| p.product != oriel));
    }

    // At night, though its hour isn't over and the server has no package any more.
    packages.lock().unwrap().clear();
    l.act_on_roles_at(march(2, 2, 10)).await;
    assert_eq!(version(oriel).as_deref(), Some("1.0.0"), "{}", notes());
    assert!(!notes().contains("Oriel"), "{}", notes());
    assert!(notes().contains("Site Manager isn't installed yet"));

    // Once a night, and not because someone adds another app.
    publish(&packages, &signer, manager);
    publish(&packages, &signer, "vesper-transept");
    l.roles_changed();
    l.act_on_roles_at(march(2, 2, 50)).await;
    assert_eq!(version(manager), None);
    l.tick_added("vesper-transept");
    l.act_on_roles_at(march(2, 10, 0)).await;
    assert!(version("vesper-transept").is_some());
    assert_eq!(version(manager), None);

    // Carry on: now.
    l.resume_run();
    l.act_on_roles_at(march(2, 10, 5)).await;
    assert_eq!(version(manager).as_deref(), Some("1.0.0"), "{}", notes());
    assert!(notes().is_empty(), "{}", notes());

    // So does choosing again what this PC has (Add or remove products).
    let dir = tempfile::tempdir().unwrap();
    let (l, packages) = server_pc(dir.path(), &signer, true);
    l.set_machine(new_site("both", &[]), None, None).unwrap();
    l.act_on_roles_at(march(1, 9, 0)).await;
    l.set_setup(None, Some(true)).unwrap();
    publish(&packages, &signer, oriel);
    publish(&packages, &signer, manager);
    l.act_on_roles_at(march(1, 10, 0)).await;
    assert_eq!(l.installed(oriel).version, None);
    l.set_machine(new_site("both", &[]), None, None).unwrap();
    l.act_on_roles_at(march(1, 10, 5)).await;
    for p in [oriel, manager] {
        assert_eq!(l.installed(p).version.as_deref(), Some("1.0.0"), "{p}");
    }
}

/// "Install now": an app the server goes without is installed in the day, alone; asked again
/// while a service is on; a failure says why and leaves the night's try; the server is never
/// restarted for it.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_left_out_is_installed_with_install_now() {
    let dir = tempfile::tempdir().unwrap();
    let signer = TestSigner::generate();
    let in_use = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (l, packages) = server_pc_in_use(dir.path(), &signer, true, in_use.clone());
    let version = |p: &str| l.installed(p).version;
    let (oriel, manager) = ("vesper-oriel", "vesper-site-manager");
    l.set_machine(new_site("both", &[]), None, None).unwrap();
    l.act_on_roles_at(march(1, 9, 0)).await;
    assert_eq!(run_of(&l)["state"], "done", "{}", run_of(&l));
    l.set_setup(None, Some(true)).unwrap();
    // What the server's service was told so far: nothing more may come.
    let calls = || {
        std::fs::read_to_string(dir.path().join("db/systemctl"))
            .unwrap()
            .lines()
            .filter(|c| {
                ["start", "stop", "restart"]
                    .iter()
                    .any(|v| c.starts_with(v))
            })
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let before = calls();
    let run_at = run_of(&l)["at"].clone();
    let (api, _) = serve_api(&l);
    let path = |p: &str| format!("/launcher/v1/products/{p}/install-now");
    let settled = async |key: &str| {
        for _ in 0..600 {
            let run = run_of(&l);
            let m = run["missing"].as_array().unwrap().clone();
            if m.iter()
                .all(|m| m["key"] != key || m["installing"] == false)
            {
                return run;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("still installing: {}", run_of(&l));
    };

    // No package of it anywhere: said in its note, still waiting.
    let (s, run) = api_json(api, "POST", &path(oriel), "{}").await;
    assert_eq!(s, 202, "{run}");
    let run = settled("oriel").await;
    let notes = missing_notes(&run);
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("Oriel isn't installed yet") && n.contains("install it now")),
        "{notes:?}"
    );
    assert_eq!(progress_of(&run, "oriel")["phase"], "later", "{run}");
    assert_eq!(version(oriel), None);

    // A service is on: asked first, then installed at once, alone.
    publish(&packages, &signer, oriel);
    publish(&packages, &signer, manager);
    in_use.store(true, std::sync::atomic::Ordering::SeqCst);
    let (s, r) = api_json(api, "POST", &path(oriel), "{}").await;
    assert_eq!((s, &r["error"]["code"]), (409, &"confirm".into()), "{r}");
    assert_eq!(version(oriel), None);
    let (s, r) = api_json(api, "POST", &path(oriel), r#"{"confirm": true}"#).await;
    assert_eq!(s, 202, "{r}");
    let run = settled("oriel").await;
    assert_eq!(version(oriel).as_deref(), Some("1.0.0"), "{run}");
    assert_eq!(version(manager), None);
    assert_eq!(run["at"], run_at, "no run of its own: {run}");
    in_use.store(false, std::sync::atomic::Ordering::SeqCst);

    // Here now, or never such an app.
    let (s, r) = api_json(api, "POST", &path(oriel), "{}").await;
    assert_eq!((s, &r["error"]["code"]), (409, &"conflict".into()), "{r}");
    let (s, _) = api_json(api, "POST", &path("vesper"), "{}").await;
    assert_eq!(s, 404);

    // The one that wasn't asked for has its night as before; the server ran on throughout.
    // (A look that comes while the Launcher still ends the install does nothing; it looks
    // again every minute.)
    for _ in 0..100 {
        l.act_on_roles_at(march(2, 2, 10)).await;
        if version(manager).is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(version(manager).as_deref(), Some("1.0.0"));
    assert_eq!(calls(), before);
}

/// A server without a desktop doesn't get Site Manager by itself (its pages' address is said
/// instead) unless someone ticks it; one that is here stays when the desktop goes.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_a_desktop_gets_site_manager_only_when_ticked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let signer = TestSigner::generate();
    let (l, packages) = server_pc(root, &signer, false);
    publish(&packages, &signer, "vesper-site-manager");
    assert!(!l.has_desktop());
    // A masked display manager is none.
    std::fs::create_dir_all(root.join("systemd")).unwrap();
    let unit = root.join("systemd/display-manager.service");
    std::os::unix::fs::symlink("/dev/null", &unit).unwrap();
    assert!(!l.has_desktop());
    std::fs::remove_file(&unit).unwrap();

    l.set_machine(new_site("server", &[]), None, None).unwrap();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "done", "{run}");
    assert!(run["notes"].as_array().unwrap().is_empty(), "{run}");
    assert!(missing_notes(&run).is_empty(), "{run}");
    assert_eq!(l.installed("vesper-site-manager").version, None);
    let view = serde_json::to_value(l.machine_view().await).unwrap();
    assert_eq!(view["desktop"], false);
    let url = view["adminUrl"].as_str().unwrap();
    assert!(
        url.starts_with("http://") && url.ends_with("/admin/"),
        "{url}"
    );
    for r in view["roles"].as_array().unwrap() {
        assert!(
            !r["products"]
                .as_array()
                .unwrap()
                .contains(&"site-manager".into()),
            "{r}"
        );
    }
    // The command line says it too.
    let (api, _) = serve_api(&l);
    let a = vesper_launcher::cli::StatusArgs {
        api: api.to_string(),
        json: false,
    };
    let (r, out) = cli(move |out| vesper_launcher::cli::status(&a, out)).await;
    r.unwrap();
    assert!(out.contains(&format!("Site page: {url}")), "{out}");

    // Ticked by hand: installed.
    l.set_machine(new_site("server", &[("site-manager", true)]), None, None)
        .unwrap();
    l.act_on_roles().await;
    assert_eq!(run_of(&l)["state"], "done", "{}", run_of(&l));
    assert_eq!(
        l.installed("vesper-site-manager").version.as_deref(),
        Some("1.0.0")
    );
    // Here now, it isn't removed for want of a desktop.
    l.set_machine(new_site("server", &[]), None, None).unwrap();
    l.act_on_roles().await;
    assert_eq!(
        l.installed("vesper-site-manager").version.as_deref(),
        Some("1.0.0")
    );
}

/// A server set up before Site Manager existed gets it by itself only when updates install by
/// themselves, and never by adding another product; an operator station never.
#[tokio::test(flavor = "multi_thread")]
async fn an_existing_server_gets_site_manager_as_updates_are_installed() {
    use vesper_launcher::settings::{SettingsChange, UpdateWhen};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let signer = TestSigner::generate();
    // (Set up without a desktop, its choice asked for no app; then one is there.)
    let (l, packages) = server_pc(root, &signer, false);
    l.set_machine(new_site("server", &[]), None, None).unwrap();
    l.act_on_roles().await;
    let run = run_of(&l);
    assert_eq!(run["state"], "done", "{run}");
    display_manager(root);
    assert!(l.has_desktop());
    publish(&packages, &signer, "vesper-site-manager");
    publish(&packages, &signer, "vesper-transept");
    let manager = || l.installed("vesper-site-manager").version;

    // Updates wait for a person (the default): so does it, also when another app is added.
    l.act_on_roles().await;
    assert_eq!((manager(), run_of(&l)), (None, run.clone()));
    l.tick_added("vesper-transept");
    l.act_on_roles().await;
    assert!(l.installed("vesper-transept").version.is_some());
    assert_eq!(manager(), None);

    // At night only.
    let set = |u| {
        l.set_settings(&SettingsChange {
            updates: Some(u),
            ..Default::default()
        })
        .unwrap()
    };
    use chrono::Timelike;
    if chrono::Local::now().hour() != vesper_launcher::settings::NIGHTLY_HOUR {
        set(UpdateWhen::Nightly);
        l.act_on_roles().await;
        assert_eq!(manager(), None, "not in the day");
    }
    let run = run_of(&l);
    set(UpdateWhen::AsSoon);
    l.act_on_roles().await;
    assert_eq!(manager().as_deref(), Some("1.0.0"));
    assert_eq!(run_of(&l)["at"], run["at"], "no run of its own");
}

/// A new choice saved while a run is under way stops that run before its next step and plans
/// again: Cancel during the server's removal, then the server chosen again, keeps the server
/// (the old plan's backup and removal don't run) (R11 B4-2).
#[tokio::test(flavor = "multi_thread")]
async fn a_new_choice_during_a_run_stops_the_old_plan() {
    use vesper_launcher::machine::{Choice, SiteChoice, SiteMode};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let (local, _) = fake_server(move |method, path, _, body| {
        let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let j = |v: serde_json::Value| (200, v.to_string().into_bytes(), None);
        match (method, path) {
            ("GET", "/api/v1/server") => {
                j(serde_json::json!({"name": "Booth Server", "version": "0.1.0"}))
            }
            ("PUT", "/api/v1/site/name") => j(serde_json::json!({"name": body["name"]})),
            ("GET", "/api/v1/site/pairing-code") => {
                j(serde_json::json!({"code": "123456", "expiresInSeconds": 60}))
            }
            ("POST", "/api/v1/pair") if body["code"] == "123456" => {
                j(serde_json::json!({"token": "tok-1", "clientId": "key-1"}))
            }
            ("PUT", _) => j(serde_json::json!({"actions": []})),
            _ => (404, b"{}".to_vec(), None),
        }
    });
    let mut cfg = fake_system(&root, &[("vesper", "0.1.0")]);
    cfg["stateDir"] = root.join("state").to_string_lossy().into();
    cfg["keyDir"] = serde_json::Value::Null;
    cfg["github"] = serde_json::json!({"enabled": false});
    cfg["products"] = serde_json::json!([{
        "product": "vesper", "name": "Vesper",
        "install": {"kind": "deb", "units": ["vesper.service"]},
        "healthUrl": format!("http://{local}/api/v1/server"),
    }]);
    std::fs::create_dir_all(root.join("server-data/machine")).unwrap();
    std::fs::write(root.join("server-data/machine/server.json"), "{}").unwrap();
    let l = Launcher::open(serde_json::from_value(cfg).unwrap()).unwrap();
    let server = Choice {
        role: "server".into(),
        site: SiteChoice {
            mode: SiteMode::New,
            name: Some("Example Church".into()),
            ..SiteChoice::default()
        },
        ..Choice::default()
    };
    l.set_machine(server.clone(), None, None).unwrap();
    l.act_on_roles().await;
    assert_eq!(run_of(&l)["state"], "done", "{}", run_of(&l));

    // Stopping the server takes a while.
    let db = root.join("db");
    let log = db.join("systemctl");
    script(
        &root.join("bin/systemctl"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in *disable*) sleep 2;; esac\nexit 0\n",
            log.display()
        ),
    );
    let operator = Choice {
        role: "operator".into(),
        products: [("oriel".to_string(), false)].into_iter().collect(),
        ..Choice::default()
    };
    l.set_machine(operator, None, None).unwrap();
    let l2 = l.clone();
    let run = tokio::spawn(async move { l2.act_on_roles().await });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !std::fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("disable")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the server wasn't stopped"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // The person cancels, then chooses the server again while it is being stopped.
    l.cancel_machine_run();
    l.set_machine(server, None, None).unwrap();
    l.act_on_roles().await; // busy: the run under way plans again
    run.await.unwrap();

    let run = run_of(&l);
    assert_eq!(
        (run["state"].as_str(), run["target"].clone()),
        (Some("done"), serde_json::json!(["presentation"])),
        "{run}"
    );
    let ids: Vec<&str> = run["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["serverOn"], "{run}");
    assert!(db.join("vesper").exists(), "the server was removed");
    let calls = std::fs::read_to_string(db.join("calls")).unwrap_or_default();
    assert!(!calls.contains("remove"), "{calls}");
    assert!(!root.join("state/backups").exists());
    let sc = std::fs::read_to_string(&log).unwrap();
    assert!(
        sc.trim_end().ends_with("enable --now vesper.service"),
        "{sc}"
    );
}

/// Serves the Launcher's local API on a free loopback port: its address and `Host`.
fn serve_api(l: &Arc<Launcher>) -> (std::net::SocketAddr, String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let app = vesper_launcher::api::router(l.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (addr, format!("127.0.0.1:{}", addr.port()))
}

/// `method path` with a JSON `body` to the Launcher's API at `addr`: status and body.
async fn api_json(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, serde_json::Value) {
    let raw = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        addr.port(),
        body.len()
    );
    let (s, b) = send(addr, &raw).await;
    (s, serde_json::from_str(&b).unwrap_or_default())
}

/// A site's server that keeps a Launcher's pairing waiting for approval; each request as
/// `METHOD path body`.
fn waiting_site() -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, mut body) = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break (String::from_utf8_lossy(&buf).into_owned(), Vec::new());
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break (
                        String::from_utf8_lossy(&buf[..i]).into_owned(),
                        buf[i + 4..].to_vec(),
                    );
                }
            };
            let len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())?
                })
                .unwrap_or(0);
            while body.len() < len {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..n]);
            }
            let mut w = head.split_whitespace();
            let (method, path) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
            seen2.lock().unwrap().push(format!(
                "{method} {path} {}",
                String::from_utf8_lossy(&body)
            ));
            let (status, answer) = match (method, path) {
                ("GET", "/api/v1/server") => ("200 OK", r#"{"name":"Main Server"}"#),
                ("POST", "/api/v1/pair") | ("GET", "/api/v1/pair/p-secret") => (
                    "202 Accepted",
                    r#"{"pairingId":"p-secret","expiresInSeconds":600,"checkCode":"305718"}"#,
                ),
                ("DELETE", "/api/v1/pair/p-secret") => ("204 No Content", ""),
                _ => ("404 Not Found", "{}"),
            };
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (addr, seen)
}

/// L3: the name typed for this PC is kept (checked like the site's name; `null`: the computer's
/// name again), reported, and carried by its join request; while the request waits, the setup
/// shows the check code the site's server made for that request (the one Oriel shows next to
/// it), not anything taken from the machine ID.
#[tokio::test(flavor = "multi_thread")]
async fn the_name_for_this_pc_is_kept_and_its_join_request_shows_a_code() {
    let fx = fixture();
    let l = &fx.launcher;
    let (api, _) = serve_api(l);
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(v["machineName"], "test-box");
    assert_eq!(v["defaultMachineName"], "test-box");
    assert!(v.get("machineCode").is_none(), "{v}");

    let (s, v) = api_json(
        api,
        "PUT",
        "/launcher/v1/setup",
        r#"{"machineName":"  Booth PC "}"#,
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["machineName"], "Booth PC");
    for bad in [r#"{"machineName":"a\tb"}"#, r#"{"machineName":"  "}"#] {
        let (s, v) = api_json(api, "PUT", "/launcher/v1/setup", bad).await;
        assert_eq!(s, 409, "{bad}: {v}");
    }
    let (s, _) = api_json(
        api,
        "PUT",
        "/launcher/v1/setup",
        &format!(r#"{{"machineName":"{}"}}"#, "x".repeat(61)),
    )
    .await;
    assert_eq!(s, 409);
    assert_eq!(l.report().machine_name, "Booth PC");
    // Kept in setup.json: a restarted Launcher has it.
    let again = Launcher::open(l.config().clone()).unwrap();
    assert_eq!(again.machine_name(), "Booth PC");

    // Joining by approval: the request carries the name; the setup shows the code.
    let (site, seen) = waiting_site();
    let (s, v) = api_json(
        api,
        "POST",
        "/launcher/v1/setup/join",
        &format!(r#"{{"server":"{site}"}}"#),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["join"]["state"], "waiting", "{v}");
    assert_eq!(
        v["join"]["checkCode"], "305718",
        "the request's own code: {v}"
    );
    assert!(
        v["join"].get("pairingId").is_none(),
        "the pairing's secret isn't shown"
    );
    let pair = seen
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.starts_with("POST /api/v1/pair "))
        .cloned()
        .expect("a pairing");
    let body: serde_json::Value =
        serde_json::from_str(pair.splitn(3, ' ').nth(2).unwrap()).unwrap();
    assert_eq!(body["clientName"], "Booth PC");
    assert_eq!(body["launcher"], l.machine_id());

    // `null`: the computer's name again.
    let (s, v) = api_json(api, "PUT", "/launcher/v1/setup", r#"{"machineName":null}"#).await;
    assert_eq!(s, 200);
    assert_eq!(v["machineName"], "test-box");
    let (s, _) = api_json(api, "DELETE", "/launcher/v1/setup/join", "").await;
    assert_eq!(s, 200);
}

/// L3: the settings (saved, applied, refused when unknown) and "Check for updates": with
/// nowhere to look it says so; asked again within a minute it is refused with the last check;
/// joined, it asks the site's channel and finds what is newer.
#[tokio::test(flavor = "multi_thread")]
async fn settings_are_kept_and_updates_are_checked_at_most_once_a_minute() {
    let fx = fixture();
    let mut cfg = fx.launcher.config().clone();
    cfg.state_dir = fx.root.join("state-alone");
    cfg.github.enabled = false;
    let l = Launcher::open(cfg.clone()).unwrap();
    let (api, _) = serve_api(&l);

    let (s, v) = api_json(api, "GET", "/launcher/v1/settings", "").await;
    assert_eq!(
        (s, &v),
        (
            200,
            &serde_json::json!({"autoRestart": true, "updates": "ask", "trayAtLogin": true})
        )
    );
    let (s, v) = api_json(
        api,
        "PUT",
        "/launcher/v1/settings",
        r#"{"updates":"nightly","trayAtLogin":false}"#,
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(
        v,
        serde_json::json!({"autoRestart": true, "updates": "nightly", "trayAtLogin": false})
    );
    for bad in [r#"{"updates":"later"}"#, r#"{"colour":"red"}"#] {
        assert_eq!(
            api_json(api, "PUT", "/launcher/v1/settings", bad).await.0,
            400,
            "{bad}"
        );
    }
    assert_eq!(
        serde_json::to_value(l.overview()).unwrap()["settings"]["trayAtLogin"],
        false
    );
    assert_eq!(
        Launcher::open(cfg).unwrap().settings().updates,
        vesper_launcher::settings::UpdateWhen::Nightly
    );

    let (s, v) = api_json(api, "POST", "/launcher/v1/check", "{}").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["source"], "none");
    assert!(
        v["problem"].as_str().unwrap().contains("nowhere to look"),
        "{v}"
    );
    let (s, v) = api_json(api, "POST", "/launcher/v1/check", "{}").await;
    assert_eq!(s, 429, "{v}");
    assert_eq!(v["error"]["code"], "tooSoon");
    assert_eq!(v["last"]["source"], "none");
    assert_eq!(
        serde_json::to_value(l.overview()).unwrap()["lastCheck"]["source"],
        "none"
    );

    // Joined: the site's channel has a newer version of the fake product.
    let entry: protocol::UpdatePackage = serde_json::from_value(serde_json::json!({
        "id": "p-2", "product": "fake", "version": "2.0.0", "platform": this_platform(),
        "fileName": "fake-product", "size": 1, "sha256": "", "keyId": "", "trustedComment": "",
        "uploadedAt": "2026-11-25T00:00:00Z",
    }))
    .unwrap();
    let (site, _) = fake_site_with(vec![FakePackage {
        entry,
        file: Vec::new(),
        signature: String::new(),
    }]);
    let joined = fx
        .launcher
        .join(&site.to_string(), Some("123456".into()), None)
        .await
        .unwrap();
    assert!(matches!(
        joined,
        vesper_launcher::setup::JoinState::Joined { .. }
    ));
    match fx.launcher.check_now().await {
        vesper_launcher::settings::CheckNow::Checked(c) => {
            assert_eq!(c.source, "site");
            assert_eq!(c.problem, None);
            assert_eq!(c.found.get("fake").map(String::as_str), Some("2.0.0"));
        }
        vesper_launcher::settings::CheckNow::TooSoon { .. } => panic!("checked too soon"),
    }
}

/// L3: updates found are installed by themselves only as the setting says: not when asked
/// to ask, at night in the 2 AM hour once, or as soon as found; a version that fails (and is
/// rolled back) isn't tried by itself again.
#[tokio::test(flavor = "multi_thread")]
async fn updates_are_installed_by_themselves_as_the_setting_says() {
    use vesper_launcher::settings::{SettingsChange, UpdateWhen};
    let fx = fixture();
    let l = &fx.launcher;
    fx.add("1.0.0", true);
    assert_eq!(
        l.update("fake", "1.0.0").await.unwrap().result,
        UpdateResult::Installed
    );
    fx.add("2.0.0", true);
    l.reported(
        None,
        Some([("fake".to_string(), "2.0.0".to_string())].into()),
    );
    let at = |d: u32, h: u32| {
        chrono::NaiveDate::from_ymd_opt(2026, 3, d)
            .unwrap()
            .and_hms_opt(h, 10, 0)
            .unwrap()
    };
    let installed = || l.installed("fake").version.unwrap();

    assert!(
        l.auto_update_at(at(1, 2)).await.is_empty(),
        "ask: nothing by itself"
    );
    let set = |u| {
        l.set_settings(&SettingsChange {
            updates: Some(u),
            ..Default::default()
        })
        .unwrap()
    };
    set(UpdateWhen::Nightly);
    assert!(
        l.auto_update_at(at(1, 14)).await.is_empty(),
        "not in the day"
    );
    assert_eq!(
        l.auto_update_at(at(1, 2)).await,
        vec![("fake".to_string(), "2.0.0".to_string())]
    );
    assert_eq!(installed(), "2.0.0");

    // A version that doesn't come up: rolled back, and not tried by itself again.
    fx.add("3.0.0", false);
    l.reported(
        None,
        Some([("fake".to_string(), "3.0.0".to_string())].into()),
    );
    assert!(l.auto_update_at(at(1, 2)).await.is_empty(), "once a night");
    set(UpdateWhen::AsSoon);
    assert_eq!(l.auto_update_at(at(1, 15)).await.len(), 1);
    assert_eq!(installed(), "2.0.0");
    assert!(l.auto_update_at(at(1, 15)).await.is_empty());
}

/// The site's "Local control of updates" off (Vesper Site Manager ▸ Devices, with the report's
/// answer): a person at the PC can't start an update or a rollback (the local API refuses it,
/// with one sentence), the PC's own "Install updates" setting does nothing, and the updates
/// Oriel queues still run; an admin's action the site's server on this PC passes on runs too.
#[tokio::test(flavor = "multi_thread")]
async fn when_the_site_manages_updates_only_its_updates_run() {
    use vesper_launcher::settings::{SettingsChange, UpdateWhen};
    let fx = fixture();
    let l = &fx.launcher;
    fx.add("1.0.0", true);
    l.update("fake", "1.0.0").await.unwrap();
    fx.add("2.0.0", true);
    assert!(l.local_updates(), "no site: under local control");

    let (site, _) = fake_site_with(Vec::new());
    l.join(&site.to_string(), Some("123456".into()), None)
        .await
        .unwrap();
    let server = l.channel().unwrap().url;
    l.note_local_control(&server, None);
    assert!(l.local_updates(), "the server didn't say: on");
    l.note_local_control(&server, Some(false));
    assert!(!l.local_updates());
    assert!(!l.overview().local_updates);

    // The window (and any program) asking: refused with why.
    let (addr, host) = serve_api(l);
    let post = |extra: &str, body: &str| {
        format!(
            "POST /launcher/v1/actions HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let update = r#"{"type":"update","product":"fake","version":"2.0.0"}"#;
    let (s, body) = send(addr, &post("", update)).await;
    assert_eq!(s, 403, "{body}");
    assert!(
        body.contains("managedBySite") && body.contains("managed by the site"),
        "{body}"
    );
    let (s, _) = send(addr, &post("", r#"{"type":"rollback","product":"fake"}"#)).await;
    assert_eq!(s, 403);
    // A web page can't claim to be the site.
    let (s, _) = send(
        addr,
        &post(
            &format!("X-Vesper-Site-Action: 1\r\nOrigin: http://{host}\r\n"),
            update,
        ),
    )
    .await;
    assert_eq!(s, 403);
    assert_eq!(l.installed("fake").version.as_deref(), Some("1.0.0"));

    // Its own setting does nothing.
    l.set_settings(&SettingsChange {
        updates: Some(UpdateWhen::AsSoon),
        ..Default::default()
    })
    .unwrap();
    l.reported(
        None,
        Some([("fake".to_string(), "2.0.0".to_string())].into()),
    );
    assert!(
        l.auto_update_at(chrono::Local::now().naive_local())
            .await
            .is_empty()
    );
    assert_eq!(l.installed("fake").version.as_deref(), Some("1.0.0"));

    // Oriel's queued update (with the report's answer) runs.
    let o = vesper_launcher::channel::run_action(
        l,
        &protocol::LauncherAction::Update {
            product: "fake".into(),
            version: "2.0.0".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{}", o.message);
    // An admin's update the site's server on this PC passes on (Oriel ▸ the server machine).
    // (Its package comes now: an install keeps only the current and previous packages.)
    fx.add("3.0.0", true);
    let (s, body) = send(
        addr,
        &post(
            "X-Vesper-Site-Action: 1\r\n",
            r#"{"type":"update","product":"fake","version":"3.0.0"}"#,
        ),
    )
    .await;
    assert_eq!(s, 200, "{body}");
    assert_eq!(l.installed("fake").version.as_deref(), Some("3.0.0"));

    // On again: the PC may start them.
    l.note_local_control(&server, Some(true));
    assert!(l.local_updates());
}

/// L3: "Setting up another computer?": the code comes from the Vesper server on this PC
/// (`GET /api/v1/site/pairing-code`, its own machine only); without a server here, there is none.
#[tokio::test(flavor = "multi_thread")]
async fn the_next_pcs_code_comes_from_the_server_on_this_pc() {
    let server = fake_http(vec![
        (
            "/api/v1/site/pairing-code",
            r#"{"code":"482913","role":"operator","kind":"rolling","expiresInSeconds":540}"#.to_string(),
        ),
        (
            "/api/v1/site/join-code",
            r#"{"id":4,"code":"305 718","expiresAt":"2026-11-29T10:10:00Z","expiresInSeconds":600,"triesLeft":5,"issuer":"server machine"}"#.to_string(),
        ),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": dir.path().join("state"), "keyDir": null, "machineName": "booth",
        "github": {"enabled": false},
        "products": [{"product": "vesper", "name": "Vesper", "install": {"kind": "dir"},
            "healthUrl": format!("http://{server}/api/v1/server")}],
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    let (api, _) = serve_api(&l);
    let (s, v) = api_json(api, "GET", "/launcher/v1/pairing-code", "").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(
        v,
        serde_json::json!({"code": "482913", "role": "operator", "kind": "rolling", "expiresInSeconds": 540})
    );
    // The next PC is another server: a site join code, made by the server here.
    let (s, v) = api_json(api, "POST", "/launcher/v1/site-join-code", "{}").await;
    assert_eq!(s, 201, "{v}");
    assert_eq!(v["code"], "305 718");
    assert_eq!(v["expiresInSeconds"], 600);

    let fx = fixture();
    let (api, _) = serve_api(&fx.launcher);
    let (s, v) = api_json(api, "GET", "/launcher/v1/pairing-code", "").await;
    assert_eq!(s, 409, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("isn't installed"),
        "{v}"
    );
    let (s, v) = api_json(api, "POST", "/launcher/v1/site-join-code", "{}").await;
    assert_eq!(s, 409, "{v}");
}

/// A fake server answering `answer(method, path, body)` → `(status line, body)`.
fn fake_fn(
    answer: impl Fn(&str, &str, &str) -> (&'static str, String) + Send + 'static,
) -> std::net::SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, mut body) = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break (String::from_utf8_lossy(&buf).into_owned(), Vec::new());
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break (
                        String::from_utf8_lossy(&buf[..i]).into_owned(),
                        buf[i + 4..].to_vec(),
                    );
                }
            };
            let len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())?
                })
                .unwrap_or(0);
            while body.len() < len {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..n]);
            }
            let mut w = head.split_whitespace();
            let (method, path) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
            let (status, answer) = answer(method, path, &String::from_utf8_lossy(&body));
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    addr
}

/// A raw request to the Launcher's API at `addr` with extra `headers` (each ending `\r\n`).
fn api_req(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    headers: &str,
    body: &str,
) -> String {
    format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\n\r\n{body}",
        addr.port(),
        body.len()
    )
}

/// K2: the PC's app keys (Oriel's, Transept's) come with the Launcher's pairing, are kept
/// with the site's keys (readable by the Launcher's account only), handed to each app on this
/// PC by `GET /launcher/v1/app-key/{app}` (never to a web page), re-issued one app at a time on
/// demand, kept over a restart, and forgotten when the PC leaves the site. Another app is 404.
#[tokio::test(flavor = "multi_thread")]
async fn the_pcs_app_keys_are_held_handed_over_and_reissued() {
    let fx = fixture();
    let l = &fx.launcher;
    let (api, _) = serve_api(l);
    // Not in a site: nothing to hand over or re-issue.
    for (m, p) in [
        ("GET", "/launcher/v1/app-key/oriel"),
        ("POST", "/launcher/v1/app-key/oriel/reissue"),
        ("GET", "/launcher/v1/app-key/transept"),
        ("POST", "/launcher/v1/app-key/transept/reissue"),
    ] {
        let (s, v) = api_json(api, m, p, if m == "GET" { "" } else { "{}" }).await;
        assert_eq!(s, 404, "{p}: {v}");
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("isn't in a site"),
            "{v}"
        );
    }

    let (site, asked) = fake_site();
    let (s, v) = api_json(
        api,
        "POST",
        "/launcher/v1/setup/join",
        &format!(r#"{{"server":"{site}","code":"123456","siteName":"Example Church"}}"#),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["join"]["state"], "joined", "{v}");
    assert_eq!(v["join"]["role"], "admin", "{v}");
    assert_eq!(
        v["join"]["appKeys"],
        serde_json::json!(["oriel", "transept"]),
        "{v}"
    );

    let (s, v) = api_json(api, "GET", "/launcher/v1/app-key/oriel", "").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(
        v,
        serde_json::json!({
            "app": "oriel",
            "siteId": "0123456789abcdef",
            "siteName": "Example Church",
            "serverId": "srv-1",
            "baseUrl": format!("http://{site}"),
            "pcId": l.machine_id(),
            "key": {"token": "oriel-1", "keyId": "oriel-key-1"},
        })
    );
    let (s, v) = api_json(api, "GET", "/launcher/v1/app-key/transept", "").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["app"], "transept");
    assert_eq!(
        v["key"],
        serde_json::json!({"token": "transept-1", "keyId": "transept-key-1"})
    );
    // Another app: 404, whatever the method.
    for (m, p) in [
        ("GET", "/launcher/v1/app-key/mosaic"),
        ("POST", "/launcher/v1/app-key/mosaic/reissue"),
        ("GET", "/launcher/v1/app-key/Oriel"),
    ] {
        let (s, v) = api_json(api, m, p, if m == "GET" { "" } else { "{}" }).await;
        assert_eq!(s, 404, "{p}: {v}");
        assert_eq!(v["error"]["code"], "notFound", "{v}");
    }
    // Kept with the Launcher's own key, readable by its account only.
    let path = fx.root.join("state/site.json");
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["token"], "tok-1");
    assert_eq!(file["appKeys"]["oriel"]["token"], "oriel-1");
    assert_eq!(file["appKeys"]["transept"]["token"], "transept-1");
    assert_eq!(file["pcId"], l.machine_id());
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "site.json is private: {mode:o}");
    }
    // A web page (even the Launcher's own) never gets one.
    for h in [
        format!("Origin: http://127.0.0.1:{}\r\n", api.port()),
        format!("Referer: http://127.0.0.1:{}/\r\n", api.port()),
        "Sec-Fetch-Site: none\r\n".to_string(),
    ] {
        for app in ["oriel", "transept"] {
            let (s, body) = send(
                api,
                &api_req(api, "GET", &format!("/launcher/v1/app-key/{app}"), &h, ""),
            )
            .await;
            assert_eq!(s, 403, "{h}: {body}");
            assert!(!body.contains(&format!("{app}-1")), "{body}");
            let (s, _) = send(
                api,
                &api_req(
                    api,
                    "POST",
                    &format!("/launcher/v1/app-key/{app}/reissue"),
                    &h,
                    "{}",
                ),
            )
            .await;
            assert_eq!(s, 403, "{h}");
        }
    }

    // Re-issued: the site's server makes a new one with the Launcher key; stored and handed.
    // The other app's key stays as it was.
    let (s, v) = api_json(api, "POST", "/launcher/v1/app-key/transept/reissue", "{}").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["app"], "transept");
    assert_eq!(
        v["key"],
        serde_json::json!({"token": "transept-2", "keyId": "transept-key-2"})
    );
    assert_eq!(v["siteName"], "Example Church");
    assert!(asked.lock().unwrap().iter().any(|p| p
        == &format!(
            "POST /api/v1/updates/launchers/{}/app-key/transept",
            l.machine_id()
        )),);
    let (_, v) = api_json(api, "GET", "/launcher/v1/app-key/transept", "").await;
    assert_eq!(v["key"]["token"], "transept-2");
    let (_, v) = api_json(api, "GET", "/launcher/v1/app-key/oriel", "").await;
    assert_eq!(v["key"]["token"], "oriel-1");
    // Kept over a restart.
    let again = Launcher::open(l.config().clone()).unwrap();
    assert_eq!(
        again.handoff(PcApp::Transept).unwrap().key.key_id,
        "transept-key-2"
    );
    assert_eq!(
        again.handoff(PcApp::Oriel).unwrap().key.key_id,
        "oriel-key-1"
    );

    // Leaving the site forgets them.
    let (s, _) = api_json(api, "DELETE", "/launcher/v1/setup/join", "").await;
    assert_eq!(s, 200);
    for app in ["oriel", "transept"] {
        let (s, _) = api_json(api, "GET", &format!("/launcher/v1/app-key/{app}"), "").await;
        assert_eq!(s, 404);
    }
    assert!(!path.exists());
}

/// Writes `site.json` for a Launcher about to open: in the site at `server` with key `token`,
/// holding the Oriel key `oriel-1` (no Transept key: as one joined before Transept had keys).
fn joined_state(state: &Path, server: &str, token: &str) {
    std::fs::create_dir_all(state).unwrap();
    std::fs::write(
        state.join("site.json"),
        serde_json::json!({
            "server": server, "serverName": "Main Server", "serverId": "srv-1",
            "siteId": "0123456789abcdef", "siteName": "Example Church", "pcId": "m-1",
            "role": "operator", "token": token, "keyId": "key-1",
            "joinedAt": "2026-12-01T10:00:00Z",
            "appKeys": {"oriel": {"token": "oriel-1", "keyId": "oriel-key-1"}},
        })
        .to_string(),
    )
    .unwrap();
}

/// K2: an app key the Launcher doesn't hold yet (the app is newer than the PC's join) is made
/// when the app first asks for it (`GET /launcher/v1/app-key/{app}`), then held like the others.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_key_not_held_yet_is_made_when_first_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (site, asked) = fake_site();
    joined_state(
        &dir.path().join("booth"),
        &format!("http://{site}"),
        "tok-1",
    );
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": dir.path().join("booth"), "keyDir": null, "machineName": "booth",
        "roles": [], "github": {"enabled": false}, "products": [],
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    assert!(l.handoff(PcApp::Transept).is_none());
    let (api, _) = serve_api(&l);
    let (s, v) = api_json(api, "GET", "/launcher/v1/app-key/transept", "").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["app"], "transept");
    assert_eq!(v["key"]["token"], "transept-2");
    assert_eq!(
        asked
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.contains("/app-key/"))
            .cloned()
            .collect::<Vec<_>>(),
        [format!(
            "POST /api/v1/updates/launchers/{}/app-key/transept",
            l.machine_id()
        )]
    );
    // Held now: asked again, it is handed over without asking the site.
    let (_, v) = api_json(api, "GET", "/launcher/v1/app-key/transept", "").await;
    assert_eq!(v["key"]["token"], "transept-2");
    let (_, v) = api_json(api, "GET", "/launcher/v1/app-key/oriel", "").await;
    assert_eq!(v["key"]["token"], "oriel-1", "the key held, untouched");
    assert_eq!(
        asked
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.contains("/app-key/"))
            .count(),
        1
    );
    let file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("booth/site.json")).unwrap())
            .unwrap();
    assert_eq!(file["appKeys"]["transept"]["token"], "transept-2");
    assert_eq!(file["appKeys"]["oriel"]["token"], "oriel-1");
}

/// Several requests at once for an app key not held yet make one key between them (each
/// re-issue would revoke the one before): they all get the same key, and the site is asked once.
#[tokio::test(flavor = "multi_thread")]
async fn app_key_requests_at_once_make_one_key() {
    let dir = tempfile::tempdir().unwrap();
    let (site, asked) = fake_site();
    joined_state(
        &dir.path().join("booth"),
        &format!("http://{site}"),
        "tok-1",
    );
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": dir.path().join("booth"), "keyDir": null, "machineName": "booth",
        "roles": [], "github": {"enabled": false}, "products": [],
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    assert!(l.handoff(PcApp::Transept).is_none());
    let (api, _) = serve_api(&l);
    let get = || api_json(api, "GET", "/launcher/v1/app-key/transept", "");
    let (a, b, c, d) = tokio::join!(get(), get(), get(), get());
    for (s, v) in [&a, &b, &c, &d] {
        assert_eq!(*s, 200, "{v}");
        assert_eq!(v["key"]["token"], a.1["key"]["token"], "one key: {v}");
    }
    assert_eq!(
        asked
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.contains("/app-key/"))
            .count(),
        1,
        "the site asked once"
    );
}

/// K2: a display box pairs without app keys (`appKeys: false`) and has none to hand over or
/// re-issue; a PC removed from the site (its Launcher key refused) forgets the app keys it
/// held, at its next report or when asked to re-issue; a server that can't be reached is `503`.
#[tokio::test(flavor = "multi_thread")]
async fn a_display_box_has_no_app_keys_and_a_removed_pc_forgets_them() {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str, roles: &[&str]| {
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": dir.path().join(name), "keyDir": null, "machineName": name,
            "roles": roles, "github": {"enabled": false}, "products": [],
        }))
        .unwrap();
        Launcher::open(cfg).unwrap()
    };
    let (site, asked) = fake_site();

    let tv = open("lobby-tv", &["display"]);
    assert!(tv.is_display_box());
    let j = tv
        .join(&site.to_string(), Some("123456".into()), None)
        .await
        .unwrap();
    assert!(
        matches!(
            &j,
            vesper_launcher::setup::JoinState::Joined { app_keys, .. } if app_keys.is_empty()
        ),
        "{j:?}"
    );
    assert!(tv.site().unwrap().app_keys.is_empty());
    let (api, _) = serve_api(&tv);
    for p in [
        "/launcher/v1/app-key/oriel",
        "/launcher/v1/app-key/transept",
    ] {
        let (s, v) = api_json(api, "GET", p, "").await;
        assert_eq!(s, 404, "{v}");
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("display box"),
            "{v}"
        );
        let (s, v) = api_json(api, "POST", &format!("{p}/reissue"), "{}").await;
        assert_eq!(s, 404, "{v}");
    }
    assert!(
        !asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.contains("/app-key/")),
        "a display box never asks the site for one"
    );

    // Removed: its next report is refused, and the app keys held are forgotten.
    joined_state(
        &dir.path().join("booth"),
        &format!("http://{site}"),
        "tok-revoked",
    );
    let booth = open("booth", &[]);
    assert!(booth.handoff(PcApp::Oriel).is_some());
    let c = booth.channel().unwrap();
    let e = vesper_launcher::channel::report_once(&c, &booth).unwrap_err();
    assert!(e.to_string().contains("401"), "{e}");
    assert!(booth.handoff(PcApp::Oriel).is_none());
    let file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("booth/site.json")).unwrap())
            .unwrap();
    assert!(file.get("appKeys").is_none(), "{file}");
    assert_eq!(
        file["token"], "tok-revoked",
        "the Launcher key stays until it leaves"
    );

    // Asked to re-issue with a refused key: 409, and nothing held.
    joined_state(
        &dir.path().join("booth2"),
        &format!("http://{site}"),
        "tok-revoked",
    );
    let booth2 = open("booth2", &[]);
    let (api, _) = serve_api(&booth2);
    let (s, v) = api_json(api, "POST", "/launcher/v1/app-key/oriel/reissue", "{}").await;
    assert_eq!(s, 409, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("join the site again"),
        "{v}"
    );
    assert!(booth2.handoff(PcApp::Oriel).is_none());

    // The site's server can't be reached: 503, and the key held stays.
    joined_state(&dir.path().join("booth3"), "http://127.0.0.1:9", "tok-1");
    let booth3 = open("booth3", &[]);
    let (api, _) = serve_api(&booth3);
    let (s, v) = api_json(api, "POST", "/launcher/v1/app-key/oriel/reissue", "{}").await;
    assert_eq!(s, 503, "{v}");
    assert_eq!(booth3.handoff(PcApp::Oriel).unwrap().key.token, "oriel-1");
    // Nor can one not held yet be made: 503 for it too.
    let (s, v) = api_json(api, "GET", "/launcher/v1/app-key/transept", "").await;
    assert_eq!(s, 503, "{v}");
}

/// K2: `POST /launcher/v1/products/{p}/uninstall` (the site's server passes an admin's
/// "uninstall" on to its own machine's Launcher): unknown `404`, not installed `409`; the Vesper
/// server only from a program seen on this machine (not with its peer unknown, not passed on
/// by a proxy); a product with no role chosen is removed at once, and with a role chosen it is
/// unticked so the role doesn't install it again.
#[tokio::test(flavor = "multi_thread")]
async fn products_are_uninstalled_through_the_launchers_api() {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str, setup: Option<serde_json::Value>| {
        let state = dir.path().join(name);
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            state.join("manifest.json"),
            r#"{"products":{"vesper-oriel":{"version":"1.0.0"}}}"#,
        )
        .unwrap();
        if let Some(s) = setup {
            std::fs::write(state.join("setup.json"), s.to_string()).unwrap();
        }
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": state, "keyDir": null, "machineName": name,
            "github": {"enabled": false},
            "products": [
                {"product": "vesper-oriel", "name": "Oriel", "install": {"kind": "dir"}, "healthUrl": ""},
                {"product": "vesper", "name": "Vesper", "install": {"kind": "dir"},
                    "healthUrl": "http://127.0.0.1:9/api/v1/server"},
            ],
        }))
        .unwrap();
        Launcher::open(cfg).unwrap()
    };
    let l = open("booth", None);
    let (api, _) = serve_api(&l);
    let (s, v) = api_json(api, "POST", "/launcher/v1/products/nope/uninstall", "{}").await;
    assert_eq!(s, 404, "{v}");
    // The Vesper server isn't installed here: 409 (from this machine).
    let (s, v) = api_json(api, "POST", "/launcher/v1/products/vesper/uninstall", "{}").await;
    assert_eq!(s, 409, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("isn't installed"),
        "{v}"
    );
    // Passed on by a proxy, or its peer unknown: refused before anything else.
    for h in [
        "X-Forwarded-For: 192.0.2.7\r\n",
        "Forwarded: for=192.0.2.7\r\n",
    ] {
        let (s, body) = send(
            api,
            &api_req(
                api,
                "POST",
                "/launcher/v1/products/vesper/uninstall",
                h,
                "{}",
            ),
        )
        .await;
        assert_eq!(s, 403, "{h}: {body}");
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let blind = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(l.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (s, body) = send(
        blind,
        &api_req(
            blind,
            "POST",
            "/launcher/v1/products/vesper/uninstall",
            "",
            "{}",
        ),
    )
    .await;
    assert_eq!(s, 403, "{body}");
    // Another product isn't held to that.
    let (s, v) = api_json(blind, "POST", "/launcher/v1/products/nope/uninstall", "{}").await;
    assert_eq!(s, 404, "{v}");

    // No role chosen here: Oriel is removed at once (after the answer).
    let (s, v) = api_json(
        api,
        "POST",
        "/launcher/v1/products/vesper-oriel/uninstall",
        "{}",
    )
    .await;
    assert_eq!(s, 202, "{v}");
    assert_eq!(v, serde_json::json!({}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while l.installed("vesper-oriel").version.is_some() {
        assert!(std::time::Instant::now() < deadline, "Oriel wasn't removed");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (s, v) = api_json(
        api,
        "POST",
        "/launcher/v1/products/vesper-oriel/uninstall",
        "{}",
    )
    .await;
    assert_eq!(s, 409, "removed already: {v}");

    // An operator station chosen here: Oriel is unticked (so it isn't installed again).
    let op = open(
        "station",
        Some(serde_json::json!({"role": "operator", "done": true, "roles": ["presentation"]})),
    );
    let (api, _) = serve_api(&op);
    let (s, v) = api_json(
        api,
        "POST",
        "/launcher/v1/products/vesper-oriel/uninstall",
        "{}",
    )
    .await;
    assert_eq!(s, 202, "{v}");
    let setup: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("station/setup.json")).unwrap())
            .unwrap();
    assert_eq!(setup["products"]["oriel"], false, "{setup}");
    assert_eq!(setup["role"], "operator");
}

/// K2: a headless server's new site from the command line: named once on the Vesper server on
/// this machine (asked on a terminal, `--name` in a script), then the pairing code for the
/// first PC with its role and how to use it; run again, it keeps the name and shows the code.
#[test]
fn a_headless_servers_site_is_made_from_the_command_line() {
    let named: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
    let named2 = named.clone();
    let server = fake_fn(move |method, path, body| {
        let mut n = named2.lock().unwrap();
        match (method, path) {
            ("GET", "/api/v1/site") => (
                "200 OK",
                serde_json::json!({
                    "name": n.clone().unwrap_or_else(|| "SERVER-1".into()),
                    "nameSet": n.is_some(), "enabled": true, "running": true,
                    "setup": {"setUp": false, "youHold": true},
                })
                .to_string(),
            ),
            ("PUT", "/api/v1/site/name") if n.is_some() => ("403 Forbidden", "{}".into()),
            ("PUT", "/api/v1/site/name") => {
                let v: serde_json::Value = serde_json::from_str(body).unwrap();
                *n = Some(v["name"].as_str().unwrap().trim().to_string());
                ("200 OK", serde_json::json!({"name": n.clone()}).to_string())
            }
            ("GET", "/api/v1/site/pairing-code") => (
                "200 OK",
                r#"{"code":"482913","role":"admin","kind":"rolling","expiresInSeconds":540}"#
                    .into(),
            ),
            _ => ("404 Not Found", "{}".into()),
        }
    });
    let a = vesper_launcher::cli::SiteArgs {
        server: format!("http://{server}"),
        name: None,
        host: Some("main-server".into()),
        json: false,
    };
    let run = |a: &vesper_launcher::cli::SiteArgs, input: &str, tty: bool| {
        let mut out = Vec::new();
        let r = vesper_launcher::cli::create_site(
            a,
            &mut std::io::Cursor::new(input.as_bytes().to_vec()),
            tty,
            &mut out,
        );
        (r, String::from_utf8(out).unwrap())
    };
    // A script without --name: says what to give; nothing is named.
    let (r, _) = run(&a, "", false);
    assert!(r.unwrap_err().to_string().contains("--name"));
    assert!(named.lock().unwrap().is_none());
    // On a terminal: asked (again after a blank answer).
    let (r, out) = run(&a, "   \nExample Church\n", true);
    let code = r.unwrap();
    assert_eq!(code.role, protocol::PcRole::Admin);
    assert_eq!(named.lock().unwrap().as_deref(), Some("Example Church"));
    assert_eq!(out.matches("Name for the new site").count(), 2, "{out}");
    assert!(
        out.contains("The site \"Example Church\" runs on this server."),
        "{out}"
    );
    assert!(
        out.contains("Pairing code for the first PC:  482 913"),
        "{out}"
    );
    assert!(
        out.contains("Role it gives: Admin, until the site is set up"),
        "{out}"
    );
    assert!(
        out.contains("vesper-launcher join 482913 --server main-server"),
        "{out}"
    );
    assert!(out.contains("Oriel"), "{out}");
    assert!(
        out.contains(&format!("http://main-server:{}/admin", server.port())),
        "{out}"
    );
    assert!(out.contains("Valid for 9 more minutes"), "{out}");
    // Again, with another name in a script: the site keeps its name; the code is shown.
    let a2 = vesper_launcher::cli::SiteArgs {
        name: Some("Other".into()),
        json: true,
        ..a.clone()
    };
    let (r, out) = run(&a2, "", false);
    r.unwrap();
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["site"], "Example Church");
    assert_eq!(v["code"]["code"], "482913");
    assert_eq!(v["code"]["role"], "admin");
    assert_eq!(named.lock().unwrap().as_deref(), Some("Example Church"));
    // No server here.
    let gone = vesper_launcher::cli::SiteArgs {
        server: "http://127.0.0.1:9".into(),
        ..a2
    };
    let (r, _) = run(&gone, "", false);
    assert!(
        r.unwrap_err()
            .to_string()
            .contains("no Vesper server answers")
    );
}

/// K2: `vesper-launcher admin-password reset` sends the new password (from standard input in a
/// script) to the server on this machine without the current one: the reset.
#[test]
fn the_admin_password_is_reset_on_the_server_machine() {
    let got: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let got2 = got.clone();
    let server = fake_fn(move |method, path, body| {
        got2.lock().unwrap().push(format!("{method} {path} {body}"));
        match (method, path) {
            ("PUT", "/api/v1/site/admin-password") => ("204 No Content", String::new()),
            _ => ("404 Not Found", "{}".into()),
        }
    });
    let url = format!("http://{server}");
    let reset = |input: &str| {
        let mut out = Vec::new();
        vesper_launcher::cli::admin_password_reset(
            &url,
            &mut std::io::Cursor::new(input.as_bytes().to_vec()),
            false,
            &mut out,
        )
        .map(|()| String::from_utf8(out).unwrap())
    };
    let e = reset("short\n").unwrap_err().to_string();
    assert!(e.contains("8 characters"), "{e}");
    assert!(got.lock().unwrap().is_empty(), "not sent");
    let out = reset("correct horse battery\n").unwrap();
    assert!(out.contains("reset"), "{out}");
    let sent = got.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let body: serde_json::Value =
        serde_json::from_str(sent[0].splitn(3, ' ').nth(2).unwrap()).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"password": "correct horse battery"})
    );
    assert!(!out.contains("correct horse"), "never echoed: {out}");
}

/// Sends `raw`: the whole answer (status line, headers and body) as text.
async fn send_raw(addr: std::net::SocketAddr, raw: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(raw.as_bytes()).await.unwrap();
    let mut b = Vec::new();
    s.read_to_end(&mut b).await.unwrap();
    String::from_utf8_lossy(&b).into_owned()
}

async fn serve(l: Arc<Launcher>) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = vesper_launcher::api::router(l)
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

/// The window is Oriel's web build's Launcher entry, installed in the UI folder next to the
/// Launcher: `/` and `/tray` serve its `launcher.html`, `/assets/…` its files (nothing outside
/// that folder); without it, a page says to reinstall.
#[tokio::test(flavor = "multi_thread")]
async fn the_window_is_served_from_its_ui_folder() {
    let fx = fixture();
    let ui = fx.root.join("ui");
    std::fs::create_dir_all(ui.join("assets/fonts")).unwrap();
    std::fs::write(
        ui.join("launcher.html"),
        "<!doctype html><title>Vesper Launcher</title><script type=\"module\" src=\"./assets/launcher-x1.js\"></script>",
    )
    .unwrap();
    std::fs::write(ui.join("assets/launcher-x1.js"), "console.log('window')").unwrap();
    std::fs::write(ui.join("assets/launcher-x1.css"), "body{}").unwrap();
    std::fs::write(ui.join("assets/fonts/inter.woff2"), "wOF2").unwrap();
    std::fs::write(fx.root.join("secret.txt"), "not served").unwrap();
    let addr = serve(fx.launcher.clone()).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let get_raw = |path: &str| format!("GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n");

    for path in ["/", "/tray"] {
        let t = send_raw(addr, &get_raw(path)).await;
        assert!(t.starts_with("HTTP/1.0 200"), "{path}: {t}");
        assert!(t.contains("./assets/launcher-x1.js"), "{path}: {t}");
        let lower = t.to_ascii_lowercase();
        assert!(lower.contains("x-frame-options: deny"), "{t}");
        assert!(lower.contains("frame-ancestors 'none'"), "{t}");
        assert!(
            lower.contains("script-src 'self';"),
            "only its own scripts: {t}"
        );
    }
    for (path, kind) in [
        ("/assets/launcher-x1.js", "text/javascript"),
        ("/assets/launcher-x1.css", "text/css"),
        ("/assets/fonts/inter.woff2", "font/woff2"),
    ] {
        let t = send_raw(addr, &get_raw(path)).await;
        assert!(t.starts_with("HTTP/1.0 200"), "{path}: {t}");
        assert!(
            t.to_ascii_lowercase()
                .contains(&format!("content-type: {kind}")),
            "{path}: {t}"
        );
    }
    // Nothing else: a missing file, a way out of the folder.
    for path in [
        "/assets/nothing.js",
        "/assets/../launcher.html",
        "/assets/../../secret.txt",
        "/assets/%2e%2e/%2e%2e/secret.txt",
        "/assets/fonts/..%5c..%5c..%5csecret.txt",
    ] {
        let t = send_raw(addr, &get_raw(path)).await;
        assert!(!t.contains("not served"), "{path}: {t}");
        assert!(!t.starts_with("HTTP/1.0 200"), "{path}: {t}");
    }

    // The files gone (a broken install): the page says to reinstall.
    std::fs::remove_file(ui.join("launcher.html")).unwrap();
    let (s, body) = get(addr, "/", &host).await;
    assert_eq!(s, 200);
    assert!(
        body.contains("The Launcher's window isn't installed"),
        "{body}"
    );
    assert!(body.contains("Reinstall"), "{body}");
    fx.launcher.shutdown().await;
}

/// The admin password's reset for Vesper Site Manager on the server's PC: passed on to the
/// Vesper server on this PC without the current password, as `admin-password reset` does; only
/// from a program, never from a page in a browser (the Launcher's own window too).
#[tokio::test(flavor = "multi_thread")]
async fn a_program_resets_the_admin_password_on_the_server_here() {
    let got: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let got2 = got.clone();
    let server = fake_fn(move |method, path, body| {
        got2.lock().unwrap().push(format!("{method} {path} {body}"));
        match (method, path) {
            ("PUT", "/api/v1/site/admin-password") => ("204 No Content", String::new()),
            ("GET", "/api/v1/server") => ("200 OK", r#"{"id":"srv-here"}"#.into()),
            _ => ("404 Not Found", "{}".into()),
        }
    });
    let puts = |got: &std::sync::Mutex<Vec<String>>| -> Vec<String> {
        got.lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with("PUT "))
            .cloned()
            .collect()
    };
    let dir = tempfile::tempdir().unwrap();
    let launcher_with = |name: &str, health: String| {
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": dir.path().join(name),
            "listen": "127.0.0.1:0",
            "keyDir": null,
            "machineName": "test-box",
            "uiDir": dir.path().join("ui"),
            "products": [{
                "product": "vesper",
                "name": "Vesper",
                "install": {"kind": "dir"},
                "healthUrl": health,
            }],
        }))
        .unwrap();
        Launcher::open(cfg).unwrap()
    };
    let l = launcher_with("here", format!("http://{server}/api/v1/server"));
    let addr = serve(l.clone()).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let own = format!("http://{host}");
    let post = |headers: &str, body: &str| {
        format!(
            "POST /launcher/v1/admin-password/reset HTTP/1.0\r\nHost: {host}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let page = format!("Origin: {own}\r\nReferer: {own}/\r\nSec-Fetch-Site: same-origin\r\n");

    // Too short: refused here, nothing sent.
    let (s, body) = send(addr, &post("", r#"{"password":"short"}"#)).await;
    assert_eq!(s, 400, "{body}");
    assert!(body.contains("8 characters"), "{body}");
    assert!(puts(&got).is_empty());
    // A page in a browser on this machine, the Launcher's own too: refused, nothing sent.
    for headers in [
        page,
        "Origin: http://attacker.example\r\n".to_string(),
        "Sec-Fetch-Site: cross-site\r\n".to_string(),
        format!("Referer: {own}/\r\nSec-Fetch-Site: none\r\n"),
    ] {
        let (s, body) = send(
            addr,
            &post(&headers, r#"{"password":"correct horse battery"}"#),
        )
        .await;
        assert_eq!(s, 403, "{headers}: {body}");
    }
    assert!(puts(&got).is_empty());
    // Which server that is, for a program only.
    let ask = |headers: &str| {
        format!("GET /launcher/v1/admin-password/reset HTTP/1.0\r\nHost: {host}\r\n{headers}\r\n")
    };
    let (s, body) = send(addr, &ask("")).await;
    assert_eq!((s, body.contains("srv-here")), (200, true), "{body}");
    let (s, body) = send(addr, &ask("Sec-Fetch-Site: same-origin\r\n")).await;
    assert_eq!(s, 403, "{body}");
    // A program on this PC: passed on without the current password.
    let (s, body) = send(addr, &post("", r#"{"password":"correct horse battery"}"#)).await;
    assert_eq!(s, 204, "{body}");
    let sent = puts(&got);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].starts_with("PUT /api/v1/site/admin-password "),
        "{sent:?}"
    );
    let body: serde_json::Value =
        serde_json::from_str(sent[0].splitn(3, ' ').nth(2).unwrap()).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"password": "correct horse battery"})
    );
    l.shutdown().await;

    // No server answering on this PC: says so.
    let gone = launcher_with("gone", "http://127.0.0.1:9/api/v1/server".into());
    let addr = serve(gone.clone()).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let json = r#"{"password":"correct horse battery"}"#;
    let (s, body) = send(
        addr,
        &format!(
            "POST /launcher/v1/admin-password/reset HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{json}",
            json.len()
        ),
    )
    .await;
    assert_eq!(s, 503, "{body}");
    assert!(body.contains("doesn't answer"), "{body}");
    gone.shutdown().await;
}

/// Without the Vesper server on this PC there is no admin password to reset here.
#[tokio::test(flavor = "multi_thread")]
async fn no_admin_password_reset_without_a_server_here() {
    let fx = fixture();
    let addr = serve(fx.launcher.clone()).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let body = r#"{"password":"correct horse battery"}"#;
    let (s, answer) = send(
        addr,
        &format!(
            "POST /launcher/v1/admin-password/reset HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
    .await;
    assert_eq!(s, 409, "{answer}");
    assert!(answer.contains("isn't installed"), "{answer}");
    fx.launcher.shutdown().await;
}

/// Runs a command line function of `vesper_launcher::cli` off the async threads: its result
/// and what it printed.
async fn cli<T: Send + 'static>(
    f: impl FnOnce(&mut Vec<u8>) -> anyhow::Result<T> + Send + 'static,
) -> (anyhow::Result<T>, String) {
    tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let r = f(&mut out);
        (r, String::from_utf8(out).unwrap())
    })
    .await
    .unwrap()
}

/// The fake product's line in `vesper-launcher status`, as words.
fn product_line(out: &str) -> Vec<&str> {
    out.lines()
        .find(|l| l.starts_with("  Fake product"))
        .map(|l| l.split_whitespace().collect())
        .unwrap_or_default()
}

/// `vesper-launcher status`, `site info` and `leave` (owner's go, 2026-12-02), through the
/// running service's local API: no site, then joined (the site, the server's address, this
/// PC's id and role, the keys held by id, when it joined and last reached the server; each
/// product's state and version), `--json` for scripts; leaving asks first on a terminal (a
/// script gives `--yes`), tells the site's server with the Launcher key and forgets the keys.
/// A site's server that can't be reached: left here all the same, and the output says so.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_shows_the_site_and_status_and_leaves_it() {
    let fx = fixture();
    let l = fx.launcher.clone();
    let (api, _) = serve_api(&l);
    let api = api.to_string();
    let status = |json: bool| {
        let a = vesper_launcher::cli::StatusArgs {
            api: api.clone(),
            json,
        };
        cli(move |out| vesper_launcher::cli::status(&a, out))
    };
    let info = |json: bool| {
        let a = vesper_launcher::cli::SiteInfoArgs {
            api: api.clone(),
            all: false,
            json,
        };
        cli(move |out| vesper_launcher::cli::site_info(&a, out))
    };
    let leave = |yes: bool, input: &'static str, tty: bool| {
        let a = vesper_launcher::cli::LeaveArgs {
            api: api.clone(),
            yes,
        };
        cli(move |out| {
            vesper_launcher::cli::leave(
                &a,
                &mut std::io::Cursor::new(input.as_bytes().to_vec()),
                tty,
                out,
            )
        })
    };

    // Not in a site.
    let (r, out) = status(false).await;
    r.unwrap();
    assert!(
        out.contains("Site:      none (join one with: vesper-launcher join)"),
        "{out}"
    );
    assert!(out.contains("Role:      Server"), "{out}");
    assert!(
        out.contains(&format!("Launcher:  {}", vesper_launcher::VERSION)),
        "{out}"
    );
    assert_eq!(
        product_line(&out),
        ["Fake", "product", "-", "not", "installed"],
        "{out}"
    );
    let (r, out) = status(true).await;
    r.unwrap();
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["site"], serde_json::Value::Null, "{v}");
    assert_eq!(v["join"], "notJoined");
    assert_eq!(v["products"][0]["product"], "fake", "{v}");
    assert_eq!(v["products"][0]["name"], "Fake product", "{v}");
    assert_eq!(v["products"][0]["installed"], false, "{v}");
    assert_eq!(v["products"][0]["version"], serde_json::Value::Null, "{v}");
    let (r, out) = info(false).await;
    assert!(r.unwrap().site.is_none());
    assert!(out.contains("This machine isn't in a site"), "{out}");
    let (_, out) = info(true).await;
    assert_eq!(out.trim(), r#"{"site":null}"#);
    let (r, out) = leave(true, "", false).await;
    r.unwrap();
    assert!(out.contains("nothing to leave"), "{out}");

    // Joined, with an installed product.
    fx.add("1.0.0", true);
    let o = fx.launcher.update("fake", "1.0.0").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    let (site, asked) = fake_site();
    l.join(
        &site.to_string(),
        Some("123456".into()),
        Some("Example Church".into()),
    )
    .await
    .unwrap();
    let (r, out) = info(false).await;
    let got = r.unwrap().site.unwrap();
    assert_eq!(got.address, site.to_string());
    for line in [
        "Site:          Example Church".to_string(),
        "Server:        Main Server".to_string(),
        format!("Address:       {site}"),
        format!("This PC:       {}, role Admin", l.machine_id()),
        "Keys held:     Launcher (key-1), Oriel (oriel-key-1), Transept (transept-key-1)"
            .to_string(),
        format!("Joined:        {}", got.joined_at),
        format!("Last reached:  {}", got.joined_at),
    ] {
        assert!(out.contains(&line), "{line:?} in:\n{out}");
    }
    assert!(
        !out.contains("tok-1") && !out.contains("oriel-1 "),
        "never the keys: {out}"
    );
    let (_, out) = info(true).await;
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        v["site"],
        serde_json::json!({
            "siteId": "0123456789abcdef", "siteName": "Example Church",
            "serverName": "Main Server", "serverId": "srv-1",
            "server": format!("http://{site}"), "address": site.to_string(),
            "pcId": l.machine_id(), "role": "admin",
            "launcherKey": "key-1",
            "appKeys": [
                {"app": "oriel", "keyId": "oriel-key-1"},
                {"app": "transept", "keyId": "transept-key-1"},
            ],
            "joinedAt": got.joined_at, "lastReached": got.joined_at,
        })
    );
    assert!(v.get("others").is_none(), "{v}");
    let (r, out) = status(false).await;
    r.unwrap();
    assert!(
        out.contains(&format!(
            "Site:      Example Church (server Main Server at {site}), this PC as Admin"
        )),
        "{out}"
    );
    assert_eq!(
        product_line(&out),
        ["Fake", "product", "1.0.0", "running"],
        "{out}"
    );
    let (_, out) = status(true).await;
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["join"], "joined");
    assert_eq!(v["site"]["siteName"], "Example Church");
    assert_eq!(v["products"][0]["version"], "1.0.0");
    assert_eq!(v["products"][0]["state"], "running");
    assert_eq!(v["products"][0]["installed"], true);

    // Leaving: a script without --yes is told to give it; on a terminal "no" keeps the site.
    let (r, _) = leave(false, "", false).await;
    assert!(r.unwrap_err().to_string().contains("--yes"));
    let (r, out) = leave(false, "n\n", true).await;
    r.unwrap();
    assert!(out.contains("Leave the site \"Example Church\""), "{out}");
    assert!(out.contains("Not left."), "{out}");
    assert!(l.site().is_some());
    assert!(
        !asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.starts_with("DELETE"))
    );
    // "yes": the site's server is told with the Launcher key; the keys are forgotten.
    let (r, out) = leave(false, "yes\n", true).await;
    r.unwrap();
    assert!(
        out.contains("Left the site \"Example Church\": this machine's keys are forgotten."),
        "{out}"
    );
    assert!(out.contains("The site's server removed this PC"), "{out}");
    assert!(!out.contains("Note:"), "{out}");
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p == &format!("DELETE /api/v1/updates/launchers/{}", l.machine_id()))
    );
    assert!(l.site().is_none());
    assert!(!fx.root.join("state/site.json").exists());
    let (r, _) = info(false).await;
    assert!(r.unwrap().site.is_none());

    // The site's server can't be reached: left here, and said so.
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("booth");
    joined_state(&state, "http://127.0.0.1:9", "tok-1");
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state, "keyDir": null, "machineName": "booth",
        "github": {"enabled": false}, "products": [],
    }))
    .unwrap();
    let booth = Launcher::open(cfg).unwrap();
    let (api2, _) = serve_api(&booth);
    let a = vesper_launcher::cli::LeaveArgs {
        api: api2.to_string(),
        yes: true,
    };
    let (r, out) = cli(move |out| {
        vesper_launcher::cli::leave(&a, &mut std::io::Cursor::new(Vec::new()), false, out)
    })
    .await;
    r.unwrap();
    assert!(out.contains("Left the site \"Example Church\""), "{out}");
    assert!(!out.contains("removed this PC"), "{out}");
    assert!(
        out.contains("Note: the site's server wasn't told")
            && out.contains("Vesper Site Manager ▸ Devices"),
        "{out}"
    );
    assert!(booth.site().is_none());
    assert!(!state.join("site.json").exists());
    fx.launcher.shutdown().await;
}

/// `vesper-launcher leave` on a display box: Vesper Mosaic, which needs a site, is
/// stopped (and stays installed); the role waits while the machine is in no site, and is set
/// up again once it joins one.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_stops_the_display_box_until_the_machine_joins_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (bin, state) = (root.join("bin"), root.join("state"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    let calls = root.join("calls");
    let c = calls.display();
    script(
        &bin.join("systemctl"),
        &format!("#!/bin/sh\necho \"systemctl $*\" >> '{c}'\nexit 0\n"),
    );
    script(
        &bin.join("dpkg-query"),
        "#!/bin/sh\nprintf 'installed\\t0.1.0-1'\n",
    );
    // The box refuses the site's code: the run after joining stops there, quickly.
    script(
        &bin.join("vesper-mosaic-display"),
        "#!/bin/sh\necho 'vesper-mosaic-display: the IDN Node refused the code: the site says no' >&2\nexit 1\n",
    );
    std::fs::write(
        state.join("setup.json"),
        r#"{"roles":["display"],"done":true}"#,
    )
    .unwrap();
    std::fs::write(
        state.join("roles.json"),
        r#"{"applied":["display"],"mosaic":true}"#,
    )
    .unwrap();
    let (site, asked) = fake_site();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state, "keyDir": null, "machineName": "Lobby TV",
        "github": {"enabled": false}, "products": [],
        "dpkg": {"query": bin.join("dpkg-query")},
        "system": {
            "systemctl": bin.join("systemctl"),
            "systemdDir": root.join("systemd"),
            "mosaicDisplay": bin.join("vesper-mosaic-display"),
            "mosaicDisplayState": root.join("box"),
            "mosaicDisplayAddr": "127.0.0.1:9",
            "mosaicJoinWaitSecs": 1,
        },
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    l.join(&site.to_string(), Some("123456".into()), None)
        .await
        .unwrap();
    assert!(l.site().unwrap().app_keys.is_empty(), "a display box");
    let (api, _) = serve_api(&l);

    let (s, v) = api_json(api, "POST", "/launcher/v1/leave", "{}").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(
        v,
        serde_json::json!({"siteName": "Main Server", "serverTold": true,
            "stopped": ["Vesper Mosaic"]})
    );
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.starts_with("DELETE "))
    );
    let got = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(
        got.lines().collect::<Vec<_>>(),
        ["systemctl disable --now vesper-mosaic-display.service"],
        "{got}"
    );
    assert!(l.roles_view().applied.is_empty());
    // In no site: the role waits (nothing started again).
    l.act_on_roles().await;
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), got);
    // Kept over a restart.
    let again = Launcher::open(l.config().clone()).unwrap();
    again.act_on_roles().await;
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), got);
    drop(again);

    // Joined again: the role is set up again (the box's service started, its join tried).
    l.join(&site.to_string(), Some("123456".into()), None)
        .await
        .unwrap();
    l.act_on_roles().await;
    let after = std::fs::read_to_string(&calls).unwrap();
    assert!(
        after.contains("systemctl enable --now vesper-mosaic-display.service"),
        "{after}"
    );
    let v = serde_json::to_value(l.setup_view()).unwrap();
    assert_eq!(
        v["roleStatus"]["run"]["target"],
        serde_json::json!(["display"]),
        "{v}"
    );
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.ends_with("/join-code")),
        "the box's join was tried with a code from the site"
    );
}

/// A server at `addr` answering every request with `status` and `body`; the requests it got
/// (`METHOD PATH`).
fn answering(
    l: std::net::TcpListener,
    status: &'static str,
    body: &'static str,
) -> Arc<std::sync::Mutex<Vec<String>>> {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let asked2 = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).into_owned();
            let mut w = head.split_whitespace();
            asked2.lock().unwrap().push(format!(
                "{} {}",
                w.next().unwrap_or(""),
                w.next().unwrap_or("")
            ));
            let _ = write!(
                s,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    asked
}

/// The `409` body a member server answers a leave: the very message the server makes
/// (`protocol::leave_elsewhere_message`), naming the site's server at 127.0.0.1 by its
/// discovery address, as the membership keeps it (with port 5959).
fn not_here_409() -> &'static str {
    let server = protocol::site_discovery_address("127.0.0.1").unwrap();
    let body = serde_json::json!({"error": {"code": "conflict",
        "message": protocol::leave_elsewhere_message(&server)}});
    Box::leak(body.to_string().into_boxed_str())
}

/// `vesper-launcher leave` through a server that is in another server's site (it answers
/// `409` naming the site's server): the leave goes to the site's server with the same key; the
/// keys are forgotten only once it took the PC out (or it is gone there already). The site's
/// server unreachable: not left, the keys kept, an error that says what to do.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_through_a_server_of_the_site_goes_to_the_sites_server() {
    let not_here = not_here_409();
    let dir = tempfile::tempdir().unwrap();
    // The site's server and the member server on the same port, on two loopback addresses.
    let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = site.local_addr().unwrap().port();
    let member = std::net::TcpListener::bind(("127.0.0.2", port)).unwrap();
    let at_member = answering(member, "409 Conflict", not_here);
    let open = |name: &str| {
        let state = dir.path().join(name);
        joined_state(&state, &format!("http://127.0.0.2:{port}"), "tok-1");
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": state, "keyDir": null, "machineName": name,
            "github": {"enabled": false}, "products": [],
        }))
        .unwrap();
        Launcher::open(cfg).unwrap()
    };

    // The site's server can't be reached: not left.
    drop(site);
    let a = open("booth");
    let e = a.leave_site().await.unwrap_err().to_string();
    assert!(
        e.contains("not left") && e.contains("keeps its keys"),
        "{e}"
    );
    assert!(e.contains(&format!("127.0.0.1:{port}")), "{e}");
    assert!(a.site().is_some(), "the keys are kept");
    assert_eq!(at_member.lock().unwrap().len(), 1);

    // It takes the PC out: left, told, the keys forgotten.
    let site = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let at_site = answering(site, "204 No Content", "");
    let left = a.leave_site().await.unwrap();
    assert!(left.server_told && left.problem.is_none(), "{left:?}");
    assert!(a.site().is_none());
    let path = format!("DELETE /api/v1/updates/launchers/{}", a.machine_id());
    assert_eq!(*at_site.lock().unwrap(), std::slice::from_ref(&path));
    assert_eq!(at_member.lock().unwrap().last(), Some(&path));
}

/// [`leaving_through_a_server_of_the_site_goes_to_the_sites_server`]: the site's server says
/// the PC is gone already (`404`): left all the same.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_when_the_sites_server_has_no_row_for_the_pc_any_more() {
    let not_here = not_here_409();
    let dir = tempfile::tempdir().unwrap();
    let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = site.local_addr().unwrap().port();
    answering(
        std::net::TcpListener::bind(("127.0.0.2", port)).unwrap(),
        "409 Conflict",
        not_here,
    );
    answering(
        site,
        "404 Not Found",
        r#"{"error":{"code":"notFound","message":"no such PC"}}"#,
    );
    let state = dir.path().join("booth");
    joined_state(&state, &format!("http://127.0.0.2:{port}"), "tok-1");
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state, "keyDir": null, "machineName": "booth",
        "github": {"enabled": false}, "products": [],
    }))
    .unwrap();
    let a = Launcher::open(cfg).unwrap();
    let left = a.leave_site().await.unwrap();
    assert!(left.server_told, "{left:?}");
    assert!(a.site().is_none());
}

/// Bug run 3 (W1-2): an app added with "Add app" (the `install` action) on a PC whose role was
/// chosen in the Launcher's wizard is ticked in that choice, so the roles pass (every check)
/// keeps it. Vesper Transept is ticked by no role: before, the next pass removed it again.
#[tokio::test(flavor = "multi_thread")]
async fn an_added_app_is_ticked_so_the_chosen_role_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("station");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("manifest.json"),
        r#"{"products":{"vesper-oriel":{"version":"1.0.0"},"vesper-transept":{"version":"0.1.0"}}}"#,
    )
    .unwrap();
    // The wizard's saved choice: an operator station (Oriel), nothing else ticked.
    std::fs::write(
        state.join("setup.json"),
        serde_json::json!({"role": "operator", "done": true, "roles": ["presentation"]})
            .to_string(),
    )
    .unwrap();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state, "keyDir": null, "machineName": "station",
        "github": {"enabled": false},
        "products": [
            {"product": "vesper-oriel", "name": "Oriel", "install": {"kind": "dir"}, "healthUrl": ""},
            {"product": "vesper-transept", "name": "Vesper Transept", "install": {"kind": "dir"}, "healthUrl": ""},
        ],
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    let (api, _) = serve_api(&l);
    // "Add app" of Transept (here already installed: the action's quick path, which ticks it
    // as a finished install does).
    let (s, v) = api_json(
        api,
        "POST",
        "/launcher/v1/actions",
        r#"{"type":"install","product":"vesper-transept","version":"0.1.0"}"#,
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["result"], "installed", "{v}");
    let setup: serde_json::Value =
        serde_json::from_slice(&std::fs::read(state.join("setup.json")).unwrap()).unwrap();
    assert_eq!(setup["products"]["transept"], true, "{setup}");
    assert_eq!(setup["role"], "operator", "{setup}");
    // The roles pass keeps it.
    l.act_on_roles().await;
    assert_eq!(
        l.installed("vesper-transept").version.as_deref(),
        Some("0.1.0"),
        "the roles pass removed the added app"
    );
    let run: serde_json::Value =
        serde_json::from_slice(&std::fs::read(state.join("roles.json")).unwrap_or_default())
            .unwrap_or_default();
    assert!(
        !run.to_string().contains("transeptRemove"),
        "no removal planned: {run}"
    );
}

/// An app open on its PC (Windows: its installer can't replace an open app's program): its
/// update waits (`needsClose`) instead of failing, and is asked about. "Later" keeps it
/// waiting without asking again; starting it again asks again; "Close and update" installs it
/// once the app is closed and has the tray app open it again; closed by hand, it goes on
/// without opening it; with nobody to ask, it installs at once.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_apps_update_waits_until_it_is_closed() {
    use vesper_launcher::waiting::Open;
    let fx = deb_fixture("");
    let mut cfg = fx.cfg.clone();
    cfg.products.clear();
    cfg.platform = Some(this_platform());
    cfg.roles = vec!["display".into()];
    let l = Launcher::open(cfg).unwrap();
    let product = "vesper-oriel";
    l.add_product(vesper_launcher::github::template(product, &this_platform()).unwrap())
        .unwrap();
    let store = |v: &str| {
        let name = format!("vesper-oriel_{v}_amd64.deb");
        let path = fx.root.join("build").join(&name);
        std::fs::write(&path, format!("version={v}\n")).unwrap();
        let meta = PackageMeta {
            product: product.into(),
            version: v.into(),
            platform: this_platform(),
        };
        let sig = fx
            .signer
            .sign(&Hasher::file(&path).unwrap(), &meta.comment());
        l.add_package(&path, &name, &sig).unwrap();
    };
    let open = Arc::new(std::sync::Mutex::new(Open::No));
    let o2 = open.clone();
    l.set_open_probe(move |_| *o2.lock().unwrap());
    let set_open = |o: Open| *open.lock().unwrap() = o;
    let me = || {
        l.report()
            .products
            .into_iter()
            .find(|p| p.product == product)
            .unwrap()
    };
    let installs = |v: &str| fx.calls().matches(&format!("vesper-oriel_{v}_")).count();

    store("0.5.6");
    let o = l.update(product, "0.5.6").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");

    // Open: waits, asks, installs nothing.
    store("0.5.7");
    set_open(Open::InSession);
    let o = l.update(product, "0.5.7").await.unwrap();
    assert_eq!(o.result, UpdateResult::Waiting, "{o:?}");
    let pc = l.machine_name();
    assert_eq!(
        o.message,
        format!("Vesper Oriel is open on {pc}. Close it to update.")
    );
    assert_eq!(installs("0.5.7"), 0, "{}", fx.calls());
    let p = me();
    assert_eq!(p.state, ProductState::NeedsClose);
    assert_eq!(p.version.as_deref(), Some("0.5.6"));
    let w = p.waiting.expect("waiting");
    assert_eq!((w.to.as_str(), w.later, w.closing), ("0.5.7", false, false));
    assert_eq!(
        p.last_update.map(|u| (u.result, u.to)),
        Some((UpdateResult::Installed, "0.5.6".into())),
        "a waiting update is no outcome"
    );
    assert_eq!(l.overview().light, "updating");
    l.check().await;
    assert_eq!(me().state, ProductState::NeedsClose);

    // Oriel asks itself: the tray doesn't.
    let w = l
        .answer_waiting(product, protocol::WaitingAnswer::Asking)
        .unwrap();
    assert!(w.asking);
    // "Later": still waiting, not asked again.
    let w = l
        .answer_waiting(product, protocol::WaitingAnswer::Later)
        .unwrap();
    assert!(w.later && !w.asking, "{w:?}");
    for _ in 0..2 {
        l.check().await;
    }
    let p = me();
    assert_eq!(p.state, ProductState::NeedsClose);
    assert!(p.waiting.unwrap().later);
    assert_eq!(installs("0.5.7"), 0);
    // Started again: asked again.
    let o = l.update(product, "0.5.7").await.unwrap();
    assert_eq!(o.result, UpdateResult::Waiting);
    assert!(!l.waiting(product).unwrap().unwrap().later);

    // "Close and update": closing; once it is closed, installed and opened again.
    let w = l
        .answer_waiting(product, protocol::WaitingAnswer::CloseAndUpdate)
        .unwrap();
    assert!(w.closing, "{w:?}");
    l.check().await;
    assert_eq!(installs("0.5.7"), 0, "still open (within the grace)");
    set_open(Open::No);
    l.check().await;
    assert_eq!(installs("0.5.7"), 1, "{}", fx.calls());
    let p = me();
    assert_eq!(p.version.as_deref(), Some("0.5.7"));
    assert_eq!(p.state, ProductState::Installed);
    assert!(p.waiting.is_none());
    assert_eq!(
        p.last_update.map(|u| u.result),
        Some(UpdateResult::Installed)
    );
    assert_eq!(l.overview().reopen, [product]);
    l.note_opened(product, None).unwrap();
    assert!(l.overview().reopen.is_empty());
    assert!(l.waiting(product).unwrap().is_none());
    assert!(
        l.answer_waiting(product, protocol::WaitingAnswer::Later)
            .is_err()
    );

    // "Later", then closed by hand: goes on, not opened again (looked for once a minute after
    // Later: at once here).
    l.set_later_look(std::time::Duration::ZERO);
    store("0.5.8");
    set_open(Open::InSession);
    assert_eq!(
        l.update(product, "0.5.8").await.unwrap().result,
        UpdateResult::Waiting
    );
    l.answer_waiting(product, protocol::WaitingAnswer::Later)
        .unwrap();
    set_open(Open::No);
    l.check().await;
    assert_eq!(me().version.as_deref(), Some("0.5.8"));
    assert!(l.overview().reopen.is_empty());

    // Nobody to ask (no tray app in its session): installed at once.
    store("0.5.9");
    set_open(Open::NobodyToAsk);
    let o = l.update(product, "0.5.9").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    assert_eq!(me().version.as_deref(), Some("0.5.9"));

    // The waiting update survives a restart of the Launcher.
    store("0.6.0");
    set_open(Open::InSession);
    assert_eq!(
        l.update(product, "0.6.0").await.unwrap().result,
        UpdateResult::Waiting
    );
    l.shutdown().await;
    let again = Launcher::open(l.config().clone()).unwrap();
    let p = again
        .report()
        .products
        .into_iter()
        .find(|p| p.product == product)
        .unwrap();
    assert_eq!(p.state, ProductState::NeedsClose);
    assert_eq!(p.waiting.map(|w| w.to), Some("0.6.0".into()));
}

/// Vesper Oriel managed on a PC (its `.deb` through the fake apt), 0.5.6 installed and 0.5.7
/// stored; whether it is open comes from the returned switch (not open).
async fn oriel_waiting_fixture() -> (
    DebFixture,
    Arc<Launcher>,
    Arc<std::sync::Mutex<vesper_launcher::waiting::Open>>,
) {
    use vesper_launcher::waiting::Open;
    let fx = deb_fixture("");
    let mut cfg = fx.cfg.clone();
    cfg.products.clear();
    cfg.platform = Some(this_platform());
    cfg.roles = vec!["display".into()];
    let l = Launcher::open(cfg).unwrap();
    l.add_product(vesper_launcher::github::template("vesper-oriel", &this_platform()).unwrap())
        .unwrap();
    let open = Arc::new(std::sync::Mutex::new(Open::No));
    let o2 = open.clone();
    l.set_open_probe(move |_| *o2.lock().unwrap());
    store_oriel(&fx, &l, "0.5.6");
    let o = l.update("vesper-oriel", "0.5.6").await.unwrap();
    assert_eq!(o.result, UpdateResult::Installed, "{o:?}");
    // (Stored after the install: an install keeps only its own and the one before.)
    store_oriel(&fx, &l, "0.5.7");
    (fx, l, open)
}

fn oriel_state(l: &Launcher) -> ProductState {
    l.report()
        .products
        .into_iter()
        .find(|p| p.product == "vesper-oriel")
        .unwrap()
        .state
}

fn store_oriel(fx: &DebFixture, l: &Launcher, v: &str) {
    let name = format!("vesper-oriel_{v}_amd64.deb");
    let path = fx.root.join("build").join(&name);
    std::fs::write(&path, format!("version={v}\n")).unwrap();
    let meta = PackageMeta {
        product: "vesper-oriel".into(),
        version: v.into(),
        platform: this_platform(),
    };
    let sig = fx
        .signer
        .sign(&Hasher::file(&path).unwrap(), &meta.comment());
    l.add_package(&path, &name, &sig).unwrap();
}

/// Bug run 8 L1: an app removed while its update waits for it to close isn't installed again:
/// Remove drops the waiting update, and one removed by hand (dpkg no longer has it) is dropped
/// at the next check, with nothing installed.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_removed_while_its_update_waits_isnt_installed_again() {
    use vesper_launcher::waiting::Open;
    let (fx, l, open) = oriel_waiting_fixture().await;
    let product = "vesper-oriel";
    *open.lock().unwrap() = Open::InSession;
    assert_eq!(
        l.update(product, "0.5.7").await.unwrap().result,
        UpdateResult::Waiting
    );
    // Removed by hand (dpkg doesn't have it any more), then closed.
    std::fs::write(fx.root.join("dpkg/installed"), "").unwrap();
    *open.lock().unwrap() = Open::No;
    l.check().await;
    assert!(l.installed(product).waiting.is_none());
    assert!(
        !fx.calls().contains("vesper-oriel_0.5.7_"),
        "installed again: {}",
        fx.calls()
    );
    assert_eq!(oriel_state(&l), ProductState::Stopped);

    // Remove (the window's or the site's) while it waits: the waiting update goes with it.
    let (fx, l, open) = oriel_waiting_fixture().await;
    *open.lock().unwrap() = Open::InSession;
    assert_eq!(
        l.update(product, "0.5.7").await.unwrap().result,
        UpdateResult::Waiting
    );
    l.uninstall_product(product).await.unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while l.installed(product).version.is_some() && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let i = l.installed(product);
    assert_eq!((i.version, i.waiting), (None, None));
    *open.lock().unwrap() = Open::No;
    l.check().await;
    assert!(
        !fx.calls().contains("vesper-oriel_0.5.7_"),
        "{}",
        fx.calls()
    );
}

/// Bug run 8 L2: after "Close and update" the app opens again even when the update didn't
/// work: the version before is still there.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_closed_for_an_update_that_failed_opens_again() {
    use vesper_launcher::waiting::Open;
    let (fx, l, open) = oriel_waiting_fixture().await;
    let product = "vesper-oriel";
    *open.lock().unwrap() = Open::InSession;
    assert_eq!(
        l.update(product, "0.5.7").await.unwrap().result,
        UpdateResult::Waiting
    );
    l.answer_waiting(product, protocol::WaitingAnswer::CloseAndUpdate)
        .unwrap();
    // Its package went missing meanwhile: the update fails.
    std::fs::remove_dir_all(fx.root.join("state/packages/vesper-oriel/0.5.7")).unwrap();
    *open.lock().unwrap() = Open::No;
    l.check().await;
    let i = l.installed(product);
    assert_ne!(
        i.last_update.map(|u| u.result),
        Some(UpdateResult::Installed)
    );
    assert_eq!(i.version.as_deref(), Some("0.5.6"));
    assert_eq!(l.overview().reopen, [product], "opened again on 0.5.6");
}

/// Bug run 8 L3: the apps whose update waits are looked for in one listing per check, and an
/// app put off with "Later" only once a minute.
#[tokio::test(flavor = "multi_thread")]
async fn waiting_apps_are_looked_for_in_one_listing_and_rarely_after_later() {
    use vesper_launcher::waiting::Open;
    let (_fx, l, _open) = oriel_waiting_fixture().await;
    let product = "vesper-oriel";
    let looks = Arc::new(std::sync::Mutex::new(Vec::<Vec<String>>::new()));
    let looks2 = looks.clone();
    l.set_open_lister(move |ps| {
        looks2.lock().unwrap().push(ps.to_vec());
        ps.iter().map(|p| (p.clone(), Open::InSession)).collect()
    });
    assert_eq!(
        l.update(product, "0.5.7").await.unwrap().result,
        UpdateResult::Waiting
    );
    looks.lock().unwrap().clear();
    l.check().await;
    l.check().await;
    assert_eq!(
        *looks.lock().unwrap(),
        [vec![product.to_string()], vec![product.to_string()]],
        "one listing per check"
    );
    l.answer_waiting(product, protocol::WaitingAnswer::Later)
        .unwrap();
    looks.lock().unwrap().clear();
    for _ in 0..3 {
        l.check().await;
    }
    assert!(
        looks.lock().unwrap().is_empty(),
        "looked for within a minute of Later: {:?}",
        looks.lock().unwrap()
    );
    assert_eq!(oriel_state(&l), ProductState::NeedsClose);
    // Started again: looked for at every check again.
    l.update(product, "0.5.7").await.unwrap();
    looks.lock().unwrap().clear();
    l.check().await;
    assert_eq!(looks.lock().unwrap().len(), 1);
}

/// Bug run 8 L4: a product stopped by hand still shows Stopped (not Failed) after the
/// Launcher restarts (on Windows Stop disables its task, so it stays down after a reboot);
/// Start clears it.
#[tokio::test(flavor = "multi_thread")]
async fn a_product_stopped_by_hand_shows_stopped_after_a_restart() {
    let fx = fixture();
    fx.add("1.0.0", true);
    fx.launcher.update("fake", "1.0.0").await.unwrap();
    fx.launcher.stop_product("fake").await.unwrap();
    assert_eq!(fx.report().products[0].state, ProductState::Stopped);
    fx.launcher.shutdown().await;
    // (Nothing starts it: as after a reboot with its task disabled.)
    let l = Launcher::open(fx.launcher.config().clone()).unwrap();
    for _ in 0..2 {
        l.check().await;
        assert_eq!(l.report().products[0].state, ProductState::Stopped);
    }
    assert!(l.installed("fake").held);
    l.start_product("fake").await.unwrap();
    assert!(!l.installed("fake").held);
    l.shutdown().await;
    let l = Launcher::open(fx.launcher.config().clone()).unwrap();
    assert!(!l.installed("fake").held);
}

/// The Services tab: what the server on this PC says, and a switch passed on to it, always with
/// a password (an empty one when none was typed) and its answer as it is.
#[tokio::test(flavor = "multi_thread")]
async fn the_services_of_the_server_here_are_passed_on() {
    let got: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let got2 = got.clone();
    let server = fake_fn(move |method, path, body| {
        got2.lock().unwrap().push(format!("{method} {path} {body}"));
        let right = body.contains(r#""password":"right one""#);
        match (method, path) {
            ("GET", "/api/v1/server/services") => ("200 OK", r#"{"server":"Hall"}"#.into()),
            ("PUT", "/api/v1/server/services/cantor") if right => {
                ("200 OK", r#"{"server":"Hall","done":true}"#.into())
            }
            ("PUT" | "POST", p) if p.starts_with("/api/v1/server/services/") => (
                "403 Forbidden",
                r#"{"error":{"code":"forbidden","message":"wrong"}}"#.into(),
            ),
            _ => ("404 Not Found", "{}".into()),
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("manifest.json"),
        r#"{"products":{"vesper":{"version":"0.5.0"}}}"#,
    )
    .unwrap();
    let cfg: Config = serde_json::from_value(serde_json::json!({
        "stateDir": state,
        "listen": "127.0.0.1:0",
        "keyDir": null,
        "machineName": "test-box",
        "uiDir": dir.path().join("ui"),
        "products": [{
            "product": "vesper",
            "name": "Vesper",
            "install": {"kind": "dir"},
            "healthUrl": format!("http://{server}/api/v1/server"),
        }],
    }))
    .unwrap();
    let l = Launcher::open(cfg).unwrap();
    let addr = serve(l.clone()).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let ask = |method: &str, path: &str, headers: &str, body: &str| {
        format!(
            "{method} /launcher/v1/services{path} HTTP/1.0\r\nHost: {host}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let (s, body) = send(addr, &ask("GET", "", "", "")).await;
    assert_eq!((s, body.contains("Hall")), (200, true), "{body}");
    let off = r#"{"enabled":false}"#;
    // Another site's page: refused, nothing sent.
    let far = "Origin: http://attacker.example\r\n";
    let (s, body) = send(addr, &ask("PUT", "/cantor", far, off)).await;
    assert_eq!(s, 403, "{body}");
    assert!(!got.lock().unwrap().iter().any(|r| r.starts_with("PUT")));
    // No password: the server is told there is none, and refuses.
    let (s, body) = send(addr, &ask("PUT", "/cantor", "", off)).await;
    assert_eq!((s, body.contains("wrong")), (403, true), "{body}");
    let sent = got.lock().unwrap().last().cloned().unwrap();
    assert!(sent.contains(r#""password":"""#), "{sent}");
    let (s, body) = send(addr, &ask("POST", "/cantor/restart", "", "{}")).await;
    assert_eq!(s, 403, "{body}");
    let with = r#"{"enabled":false,"password":"right one"}"#;
    let (s, body) = send(addr, &ask("PUT", "/cantor", "", with)).await;
    assert_eq!((s, body.contains("done")), (200, true), "{body}");
    l.shutdown().await;

    // No server on this PC.
    let fx = fixture();
    let addr = serve(fx.launcher.clone()).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let ask = format!("GET /launcher/v1/services HTTP/1.0\r\nHost: {host}\r\n\r\n");
    let (s, body) = send(addr, &ask).await;
    assert_eq!((s, body.contains("isn't installed")), (404, true), "{body}");
    fx.launcher.shutdown().await;
}
