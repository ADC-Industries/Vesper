//! Vesper Mosaic on the site's server (`docs/MOSAIC-DISPLAY-PLAN.md`) against fake Vesper Mosaic
//! Display boxes: small HTTP servers on loopback answering the box's API
//! ([`protocol::mosaic_box`]: `GET /api/v1/box`, `state`, `thumbnail`, `media`; `POST feed`,
//! `settings`, `identify`, `test_pattern`; `PUT media/{name}`; every request a bearer token;
//! errors `{"error"}`).
//!
//! A machine joins the site by code, its Launcher reports its box, and an admin points Vesper at
//! the fake's loopback address; then: its screens are read, a feed is set, a channel is created
//! and followed and re-pointed (only the screen following it moves), a channel followed can't be
//! deleted, a box that lost its feeds (restarted) gets them again, settings go as the box takes
//! them, identify and test pattern (one screen and all), the thumbnail, `siteChanged`
//! (`mosaic`), a Vesper machine can't be a box, and a box that stops answering shows its screens
//! offline.
//!
//! Video walls (round M2) on two such boxes: every tile gets the same tile geometry with its own
//! row and column, the wall's sync group and its feed; validation; a moved or removed screen; a
//! lost tile set again; a wall following a channel; `sync` into the wall's state; identify;
//! delete.

use super::*;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use protocol::mosaic_box::{BoxScreenSettings, BoxSettings};
use std::collections::HashMap;
use std::sync::Mutex;
use vesper_server::mosaic::client::{read_settings, settings_body};

#[derive(Default)]
struct Fake {
    /// The Launcher machine ID it says it is (`GET box`).
    machine: String,
    /// (number, name, feed, test pattern).
    screens: Vec<(u32, String, String, bool)>,
    /// Every change: (command, body as sent).
    posts: Vec<(String, Value)>,
    /// The bearer tokens seen.
    tokens: Vec<String>,
    /// Each screen's settings as it has them, in Mosaic's shape (`settings_body`, with `mode`),
    /// so tests read them as the server compares them.
    settings: HashMap<u32, Value>,
    /// Each screen's sync (`{group, mode, delay_ms, late}`).
    sync: HashMap<u32, Value>,
    /// A screen whose late count grows on every read of the state.
    late_growing: Option<u32>,
    /// Away: every request answers `503`.
    down: bool,
    /// A feed is taken, but the answer says it failed (as a change that timed out).
    feed_fails_after: bool,
    /// The link tokens the site's server handed it (`POST link`; not in `posts`).
    links: Vec<String>,
    /// Its IDN Node on the site's link.
    node: BoxNodeState,
    /// When each `GET state` came.
    reads: Vec<Instant>,
    /// `GET state` never answers (a box that hangs).
    silent: bool,
}

type FakeState = Arc<Mutex<Fake>>;

/// A fake box's own IDN Node on the site's link (L3c), as a real box's: started by the
/// fake's `POST link` with the token the site's server hands it (a new Node for each token, so
/// a box re-joined under a new fingerprint joins again), offering the fake's API as
/// `vesper.mosaic`: each stream the site's server opens there is copied to the fake's link
/// port, a listener of its own (so a stopped fake answers nothing over the link either).
#[derive(Default)]
struct BoxNode {
    /// The site's server (its link's port is in its remote-access status). `None`: the fake
    /// doesn't join (a test joins with the token itself).
    server: Option<SocketAddr>,
    /// Where its Nodes keep their state (one folder each).
    dir: Option<std::path::PathBuf>,
    /// The fake's API for the link's streams.
    link_port: Option<SocketAddr>,
    joining: bool,
    joins: u32,
    node: Option<vesper_link_client::node::LinkNode>,
    /// Why its last join didn't start (its `GET link` says it).
    refused: Option<String>,
}

impl Drop for BoxNode {
    fn drop(&mut self) {
        if let Some(n) = self.node.take() {
            std::thread::spawn(move || n.stop());
        }
    }
}

type BoxNodeState = Arc<Mutex<BoxNode>>;

/// The fake's `POST link` answer, as a box's: `202` at once with its link (`joining` while its
/// Node joins in the background; a fake that doesn't join says why).
fn link_taken(n: &BoxNodeState, token: &str) -> Response {
    let joins = join_link(n, token);
    n.lock().unwrap().refused = (!joins).then(|| "a fake box".to_string());
    (StatusCode::ACCEPTED, axum::Json(link_state_of(n))).into_response()
}

/// The fake's `GET link`: its Node's link.
fn link_state_of(n: &BoxNodeState) -> Value {
    let b = n.lock().unwrap();
    let mut st =
        json!({"enrolled": b.node.is_some(), "connected": b.node.is_some(), "joining": b.joining});
    if let Some(e) = &b.refused {
        st["error"] = json!(e);
    }
    st
}

/// The fake's `POST link`: its Node joins the site's link with `token` (on a task of its own;
/// the answer doesn't wait) and offers its API there. Whether it joins (else the answer says
/// a fake box has no Node).
fn join_link(n: &BoxNodeState, token: &str) -> bool {
    let (server, dir, api) = {
        let mut b = n.lock().unwrap();
        let (Some(server), Some(dir), Some(api)) = (b.server, b.dir.clone(), b.link_port) else {
            return false;
        };
        if b.joining {
            return true;
        }
        b.joining = true;
        b.joins += 1;
        (server, dir.join(format!("node-{}", b.joins)), api)
    };
    let n = n.clone();
    let token = token.to_string();
    let rt = tokio::runtime::Handle::current();
    tokio::spawn(async move {
        let ra = get_json_auth(server, "/api/v1/site/remote-access", None).await;
        let port = ra["status"]["httpPort"].as_u64().expect("the link's port") as u16;
        let token = vesper_link_client::lan_first(
            &token,
            &vesper_link_client::lan_urls("127.0.0.1", port, 0),
        )
        .unwrap();
        let old = n.lock().unwrap().node.take();
        let node = tokio::task::spawn_blocking(move || {
            if let Some(old) = old {
                let _ = old.stop();
            }
            let node = vesper_link_client::node::LinkNode::start(&dir)?;
            node.enrol(&token, Duration::from_secs(30))?;
            // Offered once its link has started.
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                let on = rt.clone();
                let offered = node.serve(
                    protocol::LINK_MOSAIC_SERVICE,
                    idn_link::stream::Class::Normal,
                    move |inc| {
                        on.spawn(async move {
                            let mut s = Box::pin(inc.stream);
                            if let Ok(mut tcp) = tokio::net::TcpStream::connect(api).await {
                                let _ = tokio::io::copy_bidirectional(&mut s, &mut tcp).await;
                            }
                        });
                    },
                );
                match offered {
                    Ok(()) => break,
                    Err(e) if Instant::now() >= deadline => return Err(e),
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
            Ok::<_, std::io::Error>(node)
        })
        .await
        .unwrap()
        .expect("the fake box's Node joins the site's link");
        let mut b = n.lock().unwrap();
        b.node = Some(node);
        b.joining = false;
    });
    true
}

/// The requests a fake heard: (`"address"` or `"link"`, `METHOD /path`).
type Heard = Arc<Mutex<Vec<(&'static str, String)>>>;

/// Serves a fake box's API on two loopback ports, each request noted in `heard` with the port
/// it came on: its address (given to Vesper: only its link token should come there) and its
/// link port (its Node's streams). Both addresses, and how to stop both.
async fn serve_fake(
    app: Router,
    heard: Heard,
) -> (SocketAddr, SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        let _ = rx.await;
        let _ = stop_tx.send(true);
    });
    let mut at = Vec::new();
    for port in ["address", "link"] {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        at.push(l.local_addr().unwrap());
        let h = heard.clone();
        let noted = app.clone().layer(axum::middleware::from_fn(
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                let h = h.clone();
                async move {
                    h.lock()
                        .unwrap()
                        .push((port, format!("{} {}", req.method(), req.uri().path())));
                    next.run(req).await
                }
            },
        ));
        let mut stop = stop_rx.clone();
        tokio::spawn(async move {
            let _ = axum::serve(l, noted)
                .with_graceful_shutdown(async move {
                    let _ = stop.wait_for(|s| *s).await;
                })
                .await;
        });
    }
    (at[0], at[1], tx)
}

fn refuse(status: StatusCode, e: &str) -> Response {
    (status, axum::Json(json!({"error": e}))).into_response()
}

/// `Some`: the refusal (no bearer token).
fn bearer(h: &HeaderMap, f: &FakeState) -> Option<Response> {
    match h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        Some(t) if !t.is_empty() => {
            f.lock().unwrap().tokens.push(t.to_string());
            None
        }
        _ => Some(refuse(StatusCode::UNAUTHORIZED, "no token")),
    }
}

/// `Some`: the refusal (the box is away).
fn away(f: &FakeState) -> Option<Response> {
    f.lock()
        .unwrap()
        .down
        .then(|| refuse(StatusCode::SERVICE_UNAVAILABLE, "away"))
}

/// Settings in Mosaic's shape as the box keeps them.
fn box_settings_of(v: Option<&Value>) -> BoxScreenSettings {
    let v = v.cloned().unwrap_or_else(|| json!({}));
    BoxScreenSettings {
        mosaic: read_settings(&v),
        mode: v
            .get("mode")
            .and_then(|m| serde_json::from_value(m.clone()).ok()),
    }
}

/// The box's settings in Mosaic's shape.
fn mosaic_shape(s: &BoxScreenSettings) -> Value {
    let mut v = settings_body(0, &s.mosaic);
    v.as_object_mut().unwrap().remove("screen");
    v["mode"] = json!(s.mode);
    v
}

async fn fake_info(State(f): State<FakeState>, h: HeaderMap) -> Response {
    if let Some(r) = bearer(&h, &f).or_else(|| away(&f)) {
        return r;
    }
    let machine = f.lock().unwrap().machine.clone();
    axum::Json(
        json!({"product": "vesper-mosaic-display", "version": "0.2.0", "api": 1,
        "capabilities": ["walls", "sync", "audio", "media"], "machine": machine}),
    )
    .into_response()
}

async fn fake_state(State(f): State<FakeState>, h: HeaderMap) -> Response {
    if let Some(r) = bearer(&h, &f).or_else(|| away(&f)) {
        return r;
    }
    let silent = {
        let mut fk = f.lock().unwrap();
        fk.reads.push(Instant::now());
        fk.silent
    };
    if silent {
        tokio::time::sleep(Duration::from_secs(600)).await;
    }
    let mut fk = f.lock().unwrap();
    if let Some(n) = fk.late_growing
        && let Some(y) = fk.sync.get_mut(&n)
    {
        y["late"] = json!(y["late"].as_u64().unwrap_or(0) + 2);
    }
    let hd = json!({"width": 1920, "height": 1080, "refreshMhz": 60000});
    let screens: Vec<Value> = fk
        .screens
        .iter()
        .map(|(n, name, feed, tp)| {
            let mut v = json!({
                "connector": name, "number": n, "name": name, "connected": true,
                "modes": [hd], "currentMode": hd,
                "settings": box_settings_of(fk.settings.get(n)),
                "status": if feed.is_empty() { "idle" } else { "showing" },
                "testPattern": tp,
            });
            if !feed.is_empty() {
                v["feed"] = json!(feed);
            }
            if let Some(y) = fk.sync.get(n) {
                v["sync"] = json!({"group": y["group"], "mode": y["mode"],
                    "delayMs": y["delay_ms"], "late": y["late"], "lateRecently": 0});
            }
            v
        })
        .collect();
    axum::Json(json!({"screens": screens})).into_response()
}

/// `GET link` (its link, how its join went); no other GET there.
async fn fake_get(
    State(f): State<FakeState>,
    axum::extract::Path(cmd): axum::extract::Path<String>,
    h: HeaderMap,
) -> Response {
    if let Some(r) = bearer(&h, &f).or_else(|| away(&f)) {
        return r;
    }
    if cmd != "link" {
        return refuse(StatusCode::NOT_FOUND, "no such call");
    }
    let node = f.lock().unwrap().node.clone();
    axum::Json(link_state_of(&node)).into_response()
}

async fn fake_post(
    State(f): State<FakeState>,
    axum::extract::Path(cmd): axum::extract::Path<String>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(r) = bearer(&h, &f).or_else(|| away(&f)) {
        return r;
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return refuse(StatusCode::BAD_REQUEST, "bad JSON");
    };
    let mut fk = f.lock().unwrap();
    if cmd == "link" {
        // The site's link token for the box's Node (L3b): its Node joins with it (L3c), or,
        // in a test that joins with it itself, it is only kept.
        let token = v["token"].as_str().unwrap_or_default().to_string();
        fk.links.push(token.clone());
        return link_taken(&fk.node, &token);
    }
    // No screen: every screen (identify, test pattern).
    let screen = v.get("screen").and_then(|s| s.as_u64());
    if screen.is_some_and(|n| !fk.screens.iter().any(|s| u64::from(s.0) == n)) {
        return refuse(StatusCode::NOT_FOUND, "no such screen");
    }
    fk.posts.push((cmd.clone(), v.clone()));
    match cmd.as_str() {
        "feed" => {
            let n = screen.unwrap() as u32;
            let src = v["source"].as_str().unwrap_or("").to_string();
            if let Some(s) = fk.screens.iter_mut().find(|s| s.0 == n) {
                s.2 = src;
            }
            if fk.feed_fails_after {
                return refuse(StatusCode::INTERNAL_SERVER_ERROR, "it took too long");
            }
        }
        "test_pattern" => {
            let on = v["on"].as_bool().unwrap_or(false);
            for s in fk.screens.iter_mut() {
                if screen.is_none_or(|n| n == u64::from(s.0)) {
                    s.3 = on;
                }
            }
        }
        "settings" => {
            // Only the fields sent change (`BoxSettings::apply`).
            let n = screen.unwrap() as u32;
            let p: BoxSettings = serde_json::from_value(v).unwrap();
            let mut s = box_settings_of(fk.settings.get(&n));
            p.apply(&mut s);
            fk.settings.insert(n, mosaic_shape(&s));
        }
        "identify" => {}
        _ => return refuse(StatusCode::NOT_FOUND, "unknown page"),
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn fake_thumbnail(
    State(f): State<FakeState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = bearer(&h, &f) {
        return r;
    }
    let Some(n) = q.get("screen").and_then(|s| s.parse::<u32>().ok()) else {
        return refuse(StatusCode::BAD_REQUEST, "screen?");
    };
    let fk = f.lock().unwrap();
    match fk.screens.iter().find(|s| s.0 == n) {
        Some(s) if !s.2.is_empty() => (
            [("content-type", "image/jpeg")],
            vec![0xFFu8, 0xD8, 0xFF, 0xD9],
        )
            .into_response(),
        _ => refuse(StatusCode::NOT_FOUND, "it shows nothing"),
    }
}

/// A fake box of Launcher machine `machine` with two screens on free ports ([`serve_fake`]):
/// its state, its address and how to stop it. Its Node joins the site's link once
/// [`BoxNode::server`] is set ([`a_box_set_up`] does).
async fn fake_service(machine: &str) -> (FakeState, SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let f: FakeState = Arc::new(Mutex::new(Fake {
        machine: machine.into(),
        screens: vec![
            (1, "HDMI-1".into(), String::new(), false),
            (2, "DP-2".into(), String::new(), false),
        ],
        ..Default::default()
    }));
    let app = Router::new()
        .route("/api/v1/box", get(fake_info))
        .route("/api/v1/state", get(fake_state))
        .route("/api/v1/thumbnail", get(fake_thumbnail))
        .route("/api/v1/{cmd}", get(fake_get).post(fake_post))
        .with_state(f.clone());
    let (addr, link_port, tx) = serve_fake(app, Heard::default()).await;
    f.lock().unwrap().node.lock().unwrap().link_port = Some(link_port);
    (f, addr, tx)
}

/// Machine `name` joins the site by code, its Launcher (machine ID `machine-<name>`) reports a
/// fake box, and an admin points Vesper at the fake's loopback address (as a test can): the
/// machine (kept in the site while it lives), its fingerprint, the fake and how to stop it.
async fn a_box(
    fx: &Fixture,
    addr: SocketAddr,
    ds: u16,
    name: &str,
) -> (
    Arc<Enrollment>,
    String,
    FakeState,
    tokio::sync::oneshot::Sender<()>,
) {
    a_box_set_up(fx, addr, ds, name, |_| {}).await
}

/// [`a_box`] whose fake is first set up on the box itself (`set_up`), before Vesper can read it.
async fn a_box_set_up(
    fx: &Fixture,
    addr: SocketAddr,
    ds: u16,
    name: &str,
    set_up: impl FnOnce(&mut Fake),
) -> (
    Arc<Enrollment>,
    String,
    FakeState,
    tokio::sync::oneshot::Sender<()>,
) {
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let m = machine(fx, ds, name);
    m.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&m, "joins", |s| matches!(s, TrustState::Enrolled { .. })).await;
    let fp = m.fingerprint();
    let id = format!("machine-{}", name.to_lowercase());
    let (fake, fake_addr, stop) = fake_service(&id).await;
    {
        let fk = fake.lock().unwrap();
        let mut n = fk.node.lock().unwrap();
        n.server = Some(addr);
        n.dir = Some(fx.dir.join(format!("box-link-{}", name.to_lowercase())));
    }
    set_up(&mut fake.lock().unwrap());
    launcher_reports_as(addr, name, &id, &fp, fake_addr.port()).await;
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp}"),
            None,
            Some(json!({"address": format!("http://{fake_addr}")})),
        )
        .await,
        200,
        "the box's address",
    );
    (m, fp, fake, stop)
}

/// Waits until `GET /api/v1/mosaic` matches.
async fn until_state(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let s = get_json(addr, "/api/v1/mosaic").await;
        if pred(&s) {
            return s;
        }
        assert!(Instant::now() < deadline, "{what}: {s}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Waits until the fake matches.
async fn until_fake(f: &FakeState, what: &str, pred: impl Fn(&Fake) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !pred(&f.lock().unwrap()) {
        assert!(
            Instant::now() < deadline,
            "{what}: {:?}",
            f.lock().unwrap().posts
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn feed_of(f: &FakeState, n: u32) -> String {
    f.lock()
        .unwrap()
        .screens
        .iter()
        .find(|s| s.0 == n)
        .unwrap()
        .2
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn display_boxes_screens_and_channels() {
    let fx = fixture("site-mosaic");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let info = get_json(addr, "/api/v1/server").await;
    assert!(
        info["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("mosaic"))
    );
    let st = until_state(addr, "managed", |s| s["managed"] == true).await;
    assert_eq!(st["boxes"], json!([]), "no display box yet");
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;

    // A machine joins by code and its Launcher reports its box.
    let (_lobby, fp, fake, stop_fake) = a_box(&fx, addr, ds, "LOBBY").await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    let st = until_state(addr, "its screens read", |s| {
        s["boxes"][0]["reachable"] == true
            && s["boxes"][0]["screens"]
                .as_array()
                .is_some_and(|a| a.len() == 2)
    })
    .await;
    assert_eq!(st["boxes"][0]["machine"], fp.as_str(), "{st}");
    assert_eq!(st["boxes"][0]["launcherMachine"], "machine-lobby", "{st}");
    let screens = &st["boxes"][0]["screens"];
    assert_eq!(screens[0]["number"], 1);
    assert_eq!(screens[0]["name"], "HDMI-1");
    assert_eq!(screens[1]["name"], "DP-2");
    assert_eq!(screens[0]["status"], "idle");
    assert_eq!(screens[0]["feed"], json!({"kind": "none"}));
    // siteChanged: mosaic.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let m = ws.next_any().await;
        if m["type"] == "siteChanged" && m["parts"].as_array().unwrap().contains(&json!("mosaic")) {
            break;
        }
        assert!(Instant::now() < deadline, "no siteChanged mosaic");
    }

    // A source on screen 1: set at once, with a token.
    let screen = |n: u32, what: &str| format!("{box_path}/screens/{n}/{what}");
    let r = ok(
        &call(
            addr,
            "PUT",
            &screen(1, "feed"),
            None,
            Some(json!({"kind": "source", "source": "BOOTH (Program)"})),
        )
        .await,
        200,
        "feed",
    );
    assert_eq!(
        r["boxes"][0]["screens"][0]["feed"],
        json!({"kind": "source", "source": "BOOTH (Program)"})
    );
    assert_eq!(feed_of(&fake, 1), "BOOTH (Program)");
    assert!(
        fake.lock().unwrap().tokens.iter().all(|t| t.len() > 20),
        "a site token each time"
    );
    assert_eq!(
        call(
            addr,
            "PUT",
            &screen(7, "feed"),
            None,
            Some(json!({"kind": "none"}))
        )
        .await
        .status,
        404,
        "a screen the box doesn't have"
    );

    // A channel; screen 2 follows it, then the channel moves (screen 1 stays).
    let ch = ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/channels",
            None,
            Some(json!({"name": "Main", "source": "BOOTH (Stage)"})),
        )
        .await,
        201,
        "channel",
    );
    let id = ch["id"].as_str().unwrap().to_string();
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/mosaic/channels",
            None,
            Some(json!({"name": "main"}))
        )
        .await
        .status,
        409,
        "names are unique"
    );
    ok(
        &call(
            addr,
            "PUT",
            &screen(2, "feed"),
            None,
            Some(json!({"kind": "channel", "channel": id})),
        )
        .await,
        200,
        "follow",
    );
    assert_eq!(feed_of(&fake, 2), "BOOTH (Stage)");
    let r = ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{id}"),
            None,
            Some(json!({"source": "BOOTH (Lobby Loop)"})),
        )
        .await,
        200,
        "re-point",
    );
    assert_eq!(r["channels"][0]["screens"], 1, "{r}");
    assert_eq!(feed_of(&fake, 2), "BOOTH (Lobby Loop)");
    assert_eq!(
        feed_of(&fake, 1),
        "BOOTH (Program)",
        "only the screen following it moves"
    );
    assert_eq!(
        call(
            addr,
            "DELETE",
            &format!("/api/v1/mosaic/channels/{id}"),
            None,
            None
        )
        .await
        .status,
        409,
        "a channel screens follow stays"
    );

    // The box restarted with no feeds: Vesper sets them again.
    for s in fake.lock().unwrap().screens.iter_mut() {
        s.2.clear();
    }
    until_fake(&fake, "feeds set again", |f| {
        f.screens[0].2 == "BOOTH (Program)" && f.screens[1].2 == "BOOTH (Lobby Loop)"
    })
    .await;

    // Settings, as the box takes them; out of range refused.
    ok(
        &call(
            addr,
            "PUT",
            &screen(1, "settings"),
            None,
            Some(json!({"fit": "fill", "rotation": 90, "overscan": 2.5, "fallback": "black", "fallbackAfterSeconds": 10})),
        )
        .await,
        200,
        "settings",
    );
    let (cmd, body) = fake.lock().unwrap().posts.last().cloned().unwrap();
    assert_eq!(cmd, "settings");
    assert_eq!(body["screen"], 1);
    assert_eq!(body["fit"], "fill");
    assert_eq!(body["rotation"], 90);
    assert_eq!(body["fallback"], "black");
    assert_eq!(body["fallbackAfterSeconds"], 10);
    assert_eq!(body["sound"], Value::Null, "{body}");
    assert!(body.get("sound").is_some(), "no sound, said: {body}");
    assert_eq!(
        call(
            addr,
            "PUT",
            &screen(1, "settings"),
            None,
            Some(json!({"rotation": 45}))
        )
        .await
        .status,
        400
    );
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert_eq!(
        st["boxes"][0]["screens"][0]["settings"]["fit"], "fill",
        "{st}"
    );

    // Identify and test pattern: one screen, then all.
    ok(
        &call(addr, "POST", &screen(1, "identify"), None, None).await,
        204,
        "identify",
    );
    assert_eq!(
        fake.lock().unwrap().posts.last().cloned().unwrap(),
        ("identify".to_string(), json!({"screen": 1, "seconds": 5.0}))
    );
    // Every screen: no screen named.
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/identify",
            None,
            Some(json!({"seconds": 8})),
        )
        .await,
        204,
        "identify all",
    );
    assert_eq!(
        fake.lock().unwrap().posts.last().cloned().unwrap(),
        ("identify".to_string(), json!({"seconds": 8.0}))
    );
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/test-pattern",
            None,
            Some(json!({"on": true})),
        )
        .await,
        204,
        "test pattern all",
    );
    assert!(fake.lock().unwrap().screens.iter().all(|s| s.3));
    until_state(addr, "test pattern shown", |s| {
        s["boxes"][0]["screens"][1]["testPattern"] == true
    })
    .await;
    ok(
        &call(
            addr,
            "POST",
            &screen(2, "test-pattern"),
            None,
            Some(json!({"on": false})),
        )
        .await,
        204,
        "test pattern off",
    );
    assert!(!fake.lock().unwrap().screens[1].3);

    // The thumbnail of what it shows.
    let r = call(addr, "GET", &screen(1, "thumbnail"), None, None).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body, vec![0xFF, 0xD8, 0xFF, 0xD9]);

    // A Vesper machine is never a display box: its screens are Vesper's own outputs.
    let vesper = Enrollment::start(EnrollmentConfig {
        discovery_server: format!("127.0.0.1:{ds}"),
        state_dir: fx.dir.join("machines").join("chapel"),
        name: "Chapel (Vesper)".into(),
        role: DeviceRole::App,
        passphrase: None,
    })
    .unwrap();
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    vesper
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&vesper, "the Vesper box joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    assert_eq!(
        call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{}", vesper.fingerprint()),
            None,
            Some(json!({}))
        )
        .await
        .status,
        409
    );

    // The box stops answering: its screens show offline, what they should show is kept.
    let _ = stop_fake.send(());
    let st = until_state(addr, "offline", |s| s["boxes"][0]["reachable"] == false).await;
    assert_eq!(st["boxes"][0]["screens"][0]["status"], "offline", "{st}");
    assert!(st["boxes"][0]["problem"].is_string());
    assert_eq!(
        st["boxes"][0]["screens"][0]["feed"]["source"],
        "BOOTH (Program)"
    );
    let r = call(
        addr,
        "PUT",
        &screen(1, "feed"),
        None,
        Some(json!({"kind": "none"})),
    )
    .await;
    // Kept for the box, which is away: it waits for the box rather than failing (the poll
    // sends it when the box answers again), and says so.
    assert_eq!(r.status, 200, "kept, waiting for the box: {:?}", r.body);
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert_eq!(
        st["boxes"][0]["screens"][0]["feed"],
        json!({"kind": "none"})
    );
    assert_eq!(st["boxes"][0]["screens"][0]["waiting"], true, "{st}");
    assert!(
        st["boxes"][0]["screens"][1].get("waiting").is_none(),
        "nothing kept for screen 2: {st}"
    );

    // Kept in the machine folder.
    let kept: Value =
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/mosaic.json")).unwrap())
            .unwrap();
    assert_eq!(kept["channels"][0]["name"], "Main");

    // Forgetting the box: what was kept for it goes (it stays listed while its Launcher
    // reports it, with nothing set from Vesper).
    ok(
        &call(addr, "DELETE", &box_path, None, None).await,
        204,
        "forget",
    );
    let kept: Value =
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/mosaic.json")).unwrap())
            .unwrap();
    assert!(kept["boxes"].get(fp.as_str()).is_none(), "{kept}");
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert!(
        st["boxes"][0]["screens"].as_array().unwrap().is_empty(),
        "{st}"
    );
}

/// Bug run 5 (H01-1, H01-5, H01-6, H01-8, H01-9): a box set up before Vesper managed it keeps
/// its own feed and settings until Vesper sets them; settings changed while the box was away
/// reach it when it answers; one token while the box doesn't answer; a change taken although
/// its answer failed doesn't stay an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_keeps_what_vesper_never_set_and_gets_what_it_missed() {
    let fx = fixture("site-mosaic-kept");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    // Set up on the box itself, before Vesper reads it: screen 1 shows a loop, portrait, its
    // sound on HDMI.
    let (_foyer, fp, fake, stop_fake) = a_box_set_up(&fx, addr, ds, "FOYER", |fk| {
        fk.screens[0].2 = "FOYER (Loop)".into();
        fk.settings.insert(
            1,
            json!({"fit": "fill", "rotation": 90, "overscan": 0,
                "audio": {"device": "HDMI 1", "volume_db": -6.0, "mute": false},
                "fallback": {"show": "black", "after_s": 5}, "wall": null, "mode": null}),
        );
    })
    .await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    let screen = |n: u32, what: &str| format!("{box_path}/screens/{n}/{what}");
    let st = until_state(addr, "its screens read", |s| {
        s["boxes"][0]["reachable"] == true
            && s["boxes"][0]["screens"]
                .as_array()
                .is_some_and(|a| a.len() == 2)
    })
    .await;

    // H01-6: the box's own settings are reported, not defaults.
    let s1 = &st["boxes"][0]["screens"][0];
    assert_eq!(s1["showing"], "FOYER (Loop)");
    assert_eq!(s1["settings"]["rotation"], 90, "{s1}");
    assert_eq!(s1["settings"]["fit"], "fill");
    assert_eq!(s1["settings"]["fallback"], "black");
    assert_eq!(s1["settings"]["sound"]["device"], "HDMI 1");
    assert_eq!(s1["settings"]["sound"]["volumeDb"], -6.0);

    // H01-1: only its settings changed from Vesper (overscan, as Oriel sends them: whole): the
    // feed the box shows stays, poll after poll.
    let mut settings = s1["settings"].clone();
    settings["overscan"] = json!(2.0);
    ok(
        &call(addr, "PUT", &screen(1, "settings"), None, Some(settings)).await,
        200,
        "settings",
    );
    let body = posts_for(&fake, "settings", 1, 0).pop().unwrap();
    assert_eq!(body["rotation"], 90, "the box's rotation kept: {body}");
    assert_eq!(body["sound"]["device"], "HDMI 1", "its sound kept: {body}");
    let reads = fake.lock().unwrap().tokens.len();
    until_fake(&fake, "a few polls", |f| f.tokens.len() > reads + 5).await;
    assert_eq!(
        feed_of(&fake, 1),
        "FOYER (Loop)",
        "the box's own feed stays"
    );
    assert!(posts_for(&fake, "feed", 1, 0).is_empty());
    let kept: Value =
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/mosaic.json")).unwrap())
            .unwrap();
    assert!(
        kept["boxes"][fp.as_str()]["screens"]["1"]
            .get("feed")
            .is_none(),
        "{kept}"
    );

    // H01-5 and H01-8: the box away (503): one token all along; a fallback change kept, and
    // set when it answers again.
    fake.lock().unwrap().down = true;
    until_state(addr, "away", |s| s["boxes"][0]["reachable"] == false).await;
    let mut settings =
        get_json(addr, "/api/v1/mosaic").await["boxes"][0]["screens"][0]["settings"].clone();
    settings["fallback"] = json!("last");
    settings["sound"]["mute"] = json!(true);
    let r = call(addr, "PUT", &screen(1, "settings"), None, Some(settings)).await;
    assert_eq!(r.status, 200, "kept, waiting for the box: {:?}", r.body);
    assert_eq!(
        get_json(addr, "/api/v1/mosaic").await["boxes"][0]["screens"][0]["waiting"],
        true
    );
    let reads = fake.lock().unwrap().tokens.len();
    until_fake(&fake, "polls while away", |f| f.tokens.len() > reads + 5).await;
    {
        let fk = fake.lock().unwrap();
        let first = &fk.tokens[0];
        assert!(
            fk.tokens.iter().all(|t| t == first),
            "no new token for every read of a box that doesn't answer"
        );
    }
    fake.lock().unwrap().down = false;
    until_fake(&fake, "the kept settings sent", |f| {
        f.settings[&1]["fallback"]["show"] == "last" && f.settings[&1]["audio"]["mute"] == true
    })
    .await;
    until_state(addr, "no longer waiting once the box took it", |s| {
        s["boxes"][0]["reachable"] == true && s["boxes"][0]["screens"][0].get("waiting").is_none()
    })
    .await;
    let from = fake.lock().unwrap().posts.len();
    let reads = fake.lock().unwrap().tokens.len();
    until_fake(&fake, "a few polls", |f| f.tokens.len() > reads + 5).await;
    assert!(
        posts_for(&fake, "settings", 1, from).is_empty(),
        "sent once, then left alone"
    );

    // H01-9: a feed taken although its answer failed: an error at first, then gone once the
    // box is read showing it.
    fake.lock().unwrap().feed_fails_after = true;
    let r = call(
        addr,
        "PUT",
        &screen(2, "feed"),
        None,
        Some(json!({"kind": "source", "source": "BOOTH (Program)"})),
    )
    .await;
    assert_eq!(r.status, 503);
    assert_eq!(feed_of(&fake, 2), "BOOTH (Program)");
    fake.lock().unwrap().feed_fails_after = false;
    until_state(addr, "the error goes", |s| {
        s["boxes"][0]["screens"][1]["status"] == "showing"
    })
    .await;

    let _ = stop_fake.send(());
}

/// The posts of `cmd` for screen `n` since `from`.
fn posts_for(f: &FakeState, cmd: &str, n: u32, from: usize) -> Vec<Value> {
    f.lock().unwrap().posts[from..]
        .iter()
        .filter(|(c, v)| c == cmd && v["screen"] == n)
        .map(|(_, v)| v.clone())
        .collect()
}

fn wall_of(f: &FakeState, n: u32) -> Value {
    f.lock()
        .unwrap()
        .settings
        .get(&n)
        .map(|s| s["wall"].clone())
        .unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn video_walls_across_display_boxes() {
    let fx = fixture("site-mosaic-walls");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;

    // Two display boxes (two screens each), each a fake box.
    let mut fakes = Vec::new();
    let mut fps = Vec::new();
    for name in ["FRONT-LEFT", "FRONT-RIGHT"] {
        let (m, fp, fake, stop) = a_box(&fx, addr, ds, name).await;
        fps.push(fp);
        fakes.push((fake, stop, m));
    }
    let (a, b) = (fps[0].clone(), fps[1].clone());
    let (fa, fb) = (fakes[0].0.clone(), fakes[1].0.clone());
    until_state(addr, "both boxes read", |s| {
        s["boxes"].as_array().is_some_and(|bx| {
            bx.len() == 2
                && bx
                    .iter()
                    .all(|x| x["reachable"] == true && x["screens"].as_array().unwrap().len() == 2)
        })
    })
    .await;
    let cell = |row: u16, column: u16, machine: &str, screen: u32| json!({"row": row, "column": column, "machine": machine, "screen": screen});
    let front = |cells: Vec<Value>| {
        json!({
            "name": "Front", "rows": 2, "columns": 2, "bezelMm": [10.0, 10.0],
            "screenMm": [1210.0, 680.0],
            "feed": {"kind": "source", "source": "BOOTH (Program)"}, "cells": cells,
        })
    };
    let all4 = vec![
        cell(0, 0, &a, 1),
        cell(0, 1, &a, 2),
        cell(1, 0, &b, 1),
        cell(1, 1, &b, 2),
    ];

    // Validation.
    let refused = |mut w: Value, k: &str, v: Value| {
        w[k] = v;
        w
    };
    for (what, body, status) in [
        ("no rows", refused(front(vec![]), "rows", json!(0)), 400),
        (
            "17 columns",
            refused(front(vec![]), "columns", json!(17)),
            400,
        ),
        (
            "a bezel without the screen's size",
            refused(front(vec![]), "screenMm", Value::Null),
            400,
        ),
        (
            "an empty name",
            refused(front(vec![]), "name", json!(" ")),
            400,
        ),
        (
            "a name too long for its sync group (R1-7)",
            refused(front(vec![]), "name", json!("Б".repeat(30))),
            400,
        ),
        ("a cell outside", front(vec![cell(2, 0, &a, 1)]), 400),
        (
            "two screens in a cell",
            front(vec![cell(0, 0, &a, 1), cell(0, 0, &a, 2)]),
            400,
        ),
        (
            "a screen in two cells",
            front(vec![cell(0, 0, &a, 1), cell(0, 1, &a, 1)]),
            400,
        ),
        (
            "a screen the box doesn't have",
            front(vec![cell(0, 0, &a, 7)]),
            404,
        ),
        (
            "not a display box",
            front(vec![cell(0, 0, "fp-nobody", 1)]),
            404,
        ),
        (
            "a channel that isn't",
            refused(
                front(vec![]),
                "feed",
                json!({"kind": "channel", "channel": "nope"}),
            ),
            404,
        ),
    ] {
        let r = call(addr, "POST", "/api/v1/mosaic/walls", None, Some(body)).await;
        assert_eq!(
            r.status,
            status,
            "{what}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    assert!(get_json(addr, "/api/v1/mosaic").await["walls"] == json!([]));

    // A 2×2 wall over both boxes: the same geometry, its own row and column, one group, one
    // feed; the settings before the feed.
    let wall = ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/walls",
            None,
            Some(front(all4.clone())),
        )
        .await,
        201,
        "wall",
    );
    let id = wall["id"].as_str().unwrap().to_string();
    assert_eq!(wall["cells"].as_array().unwrap().len(), 4);
    for (f, n, row, col) in [
        (&fa, 1, 0, 0),
        (&fa, 2, 0, 1),
        (&fb, 1, 1, 0),
        (&fb, 2, 1, 1),
    ] {
        assert_eq!(
            wall_of(f, n),
            json!({
                "rows": 2, "cols": 2, "row": row, "col": col,
                "bezel_mm": {"h": 10.0, "v": 10.0}, "screen_mm": {"w": 1210.0, "h": 680.0},
                "group": "wall:Front",
            }),
            "screen {n}'s tile"
        );
        assert_eq!(feed_of(f, n), "BOOTH (Program)");
        let posts = f.lock().unwrap().posts.clone();
        let at = |cmd: &str| posts.iter().position(|(c, v)| c == cmd && v["screen"] == n);
        assert!(at("settings") < at("feed"), "settings before the feed");
        assert!(
            posts_for(f, "settings", n, 0)[0].get("fit").is_none(),
            "only the tile: the box's own settings are left alone"
        );
    }
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert_eq!(st["walls"][0]["name"], "Front");
    let a1 = &st["boxes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["machine"] == a.as_str())
        .unwrap()["screens"][0];
    assert_eq!(a1["wall"], id.as_str());
    assert_eq!(a1["settings"]["tile"]["group"], "wall:Front");
    assert_eq!(a1["feed"]["source"], "BOOTH (Program)");

    // A tile's own feed is the wall's; a screen is in one wall; names are unique.
    assert_eq!(
        call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{a}/screens/1/feed"),
            None,
            Some(json!({"kind": "none"}))
        )
        .await
        .status,
        409
    );
    let mut other = front(vec![cell(0, 0, &b, 2)]);
    other["name"] = json!("Side");
    assert_eq!(
        call(addr, "POST", "/api/v1/mosaic/walls", None, Some(other))
            .await
            .status,
        409
    );
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/mosaic/walls",
            None,
            Some(front(vec![]))
        )
        .await
        .status,
        409,
        "the name is taken"
    );

    // Sync: every tile in the wall's group → in step; the delay is the largest.
    for (f, d) in [(&fa, 38.0), (&fb, 41.4)] {
        let mut fk = f.lock().unwrap();
        for n in [1, 2] {
            fk.sync.insert(
                n,
                json!({"group": "wall:Front", "mode": "sync/1", "delay_ms": d, "late": 0}),
            );
        }
    }
    let st = until_state(addr, "the wall in step", |s| {
        s["walls"][0]["synced"] == true && s["walls"][0]["status"] == "showing"
    })
    .await;
    assert_eq!(st["walls"][0]["delayMs"], 41.0, "{st}");
    assert!(st["walls"][0]["problem"].is_null(), "{st}");
    // A tile dropping late pictures: out of step while it does.
    fb.lock().unwrap().late_growing = Some(2);
    let st = until_state(addr, "late pictures", |s| s["walls"][0]["synced"] == false).await;
    assert!(st["walls"][0]["lateRecently"].as_u64().unwrap() > 0, "{st}");
    assert!(
        st["walls"][0]["problem"].as_str().unwrap().contains("late"),
        "{st}"
    );
    fb.lock().unwrap().late_growing = None;
    until_state(addr, "in step again", |s| s["walls"][0]["synced"] == true).await;
    // A tile in another group.
    fb.lock().unwrap().sync.insert(
        1,
        json!({"group": "wall:BOOTH (Program)", "mode": "sync/1", "delay_ms": 40, "late": 0}),
    );
    let st = until_state(addr, "another group", |s| s["walls"][0]["synced"] == false).await;
    let p = st["walls"][0]["problem"].as_str().unwrap();
    assert!(
        p.contains("Row 2, column 1") && p.contains("another sync group"),
        "{p}"
    );
    fb.lock().unwrap().sync.insert(
        1,
        json!({"group": "wall:Front", "mode": "sync/1", "delay_ms": 40, "late": 0}),
    );

    // A box that lost a tile's settings (restarted with none): set again by the poll.
    fa.lock()
        .unwrap()
        .settings
        .insert(2, json!({"fit": "fit", "rotation": 0, "wall": null}));
    until_fake(&fa, "the tile set again", |f| {
        f.settings
            .get(&2)
            .is_some_and(|s| s["wall"]["col"] == 1 && s["wall"]["group"] == "wall:Front")
    })
    .await;

    // The wall, moved: one row of three; FRONT-RIGHT's screen 2 leaves it.
    let (fa_from, fb_from) = (
        fa.lock().unwrap().posts.len(),
        fb.lock().unwrap().posts.len(),
    );
    let mut row = front(vec![
        cell(0, 0, &b, 1),
        cell(0, 1, &a, 1),
        cell(0, 2, &a, 2),
    ]);
    row["rows"] = json!(1);
    row["columns"] = json!(3);
    let st = ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/walls/{id}"),
            None,
            Some(row),
        )
        .await,
        200,
        "moved",
    );
    assert_eq!(st["walls"][0]["cells"].as_array().unwrap().len(), 3);
    assert_eq!(
        (
            wall_of(&fb, 1)["row"].clone(),
            wall_of(&fb, 1)["col"].clone()
        ),
        (json!(0), json!(0))
    );
    assert_eq!(wall_of(&fa, 1)["col"], 1);
    assert_eq!(wall_of(&fa, 1)["cols"], 3);
    assert_eq!(wall_of(&fa, 2)["col"], 2);
    assert_eq!(
        wall_of(&fb, 2),
        Value::Null,
        "the screen that left has no tile"
    );
    assert!(!posts_for(&fb, "settings", 2, fb_from).is_empty());
    // The moved tile goes to its screen once, not again on every poll. A poll that read the box
    // just before the wall's own send may send the same tile too (both see it missing), so the
    // count is taken once it has stopped growing (R10: it failed once under load).
    let moved = {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = posts_for(&fa, "settings", 1, fa_from).len();
        loop {
            // Five polls.
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let now = posts_for(&fa, "settings", 1, fa_from).len();
            if now == seen {
                break now;
            }
            assert!(Instant::now() < deadline, "still sent: {now}");
            seen = now;
        }
    };
    let sent = posts_for(&fa, "settings", 1, fa_from);
    assert!(
        (1..=2).contains(&moved),
        "the moved tile, once (twice at most, racing a poll): {sent:?}"
    );
    assert!(
        sent.iter()
            .all(|p| p["tile"]["column"] == 1 && p["tile"]["columns"] == 3),
        "each time the new tile: {sent:?}"
    );
    assert_eq!(
        feed_of(&fb, 2),
        "BOOTH (Program)",
        "it keeps the picture, whole"
    );
    let right = st["boxes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["machine"] == b.as_str())
        .unwrap()
        .clone();
    assert!(right["screens"][1]["wall"].is_null());
    assert!(right["screens"][1]["settings"].get("tile").is_none());

    // A tile sent with a screen's settings is ignored: tiles come only from walls (H08-1).
    let stray = json!({"rows": 1, "columns": 2, "row": 0, "column": 1, "bezelMm": [0.0, 0.0], "group": "wall:Stray"});
    for (m, n) in [(&a, 1), (&b, 2)] {
        ok(
            &call(
                addr,
                "PUT",
                &format!("/api/v1/mosaic/boxes/{m}/screens/{n}/settings"),
                None,
                Some(json!({"fit": "fill", "tile": stray})),
            )
            .await,
            200,
            "settings with a tile",
        );
    }
    assert_eq!(
        wall_of(&fa, 1)["group"],
        "wall:Front",
        "the wall's tile stays"
    );
    assert_eq!(wall_of(&fa, 1)["cols"], 3);
    assert_eq!(wall_of(&fb, 2), Value::Null, "no tile outside a wall");
    let st = get_json(addr, "/api/v1/mosaic").await;
    let screen_of = |m: &str, n: usize| {
        st["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["machine"] == m)
            .unwrap()["screens"][n]
            .clone()
    };
    assert_eq!(screen_of(&a, 0)["settings"]["tile"]["group"], "wall:Front");
    assert!(screen_of(&b, 1)["settings"].get("tile").is_none());
    let kept: Value =
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/mosaic.json")).unwrap())
            .unwrap();
    assert!(!kept.to_string().contains("wall:Stray"), "{kept}");

    // R1-5: a tile's screen the box doesn't list now: the rest of the wall can still be changed.
    let gone = {
        let mut fk = fa.lock().unwrap();
        let i = fk.screens.iter().position(|s| s.0 == 2).unwrap();
        fk.screens.remove(i)
    };
    until_state(addr, "screen 2 not listed", |s| {
        s["boxes"].as_array().unwrap().iter().any(|x| {
            x["machine"] == a.as_str()
                && x["screens"][1]["problem"]
                    .as_str()
                    .is_some_and(|p| p.contains("doesn't list"))
        })
    })
    .await;
    let mut row = front(vec![
        cell(0, 0, &b, 1),
        cell(0, 1, &a, 1),
        cell(0, 2, &a, 2),
    ]);
    row["rows"] = json!(1);
    row["columns"] = json!(3);
    row["bezelMm"] = json!([12.0, 10.0]);
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/mosaic/walls/{id}"),
        None,
        Some(row.clone()),
    )
    .await;
    assert_ne!(r.status, 404, "{}", String::from_utf8_lossy(&r.body));
    fa.lock().unwrap().screens.insert(1, gone);
    until_fake(&fa, "its tile when it is listed again", |f| {
        f.settings
            .get(&2)
            .is_some_and(|s| s["wall"]["bezel_mm"]["h"] == 12.0)
    })
    .await;
    row["bezelMm"] = json!([10.0, 10.0]);
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/walls/{id}"),
            None,
            Some(row),
        )
        .await,
        200,
        "the bezels back",
    );
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{b}/screens/2/feed"),
            None,
            Some(json!({"kind": "source", "source": "BOOTH (Stage)"})),
        )
        .await,
        200,
        "its own feed again",
    );

    // The wall follows a channel; the channel moves, every tile with it.
    let ch = ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/channels",
            None,
            Some(json!({"name": "Main", "source": "CAM (Wide)"})),
        )
        .await,
        201,
        "channel",
    );
    let ch = ch["id"].as_str().unwrap().to_string();
    let st = ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/walls/{id}/feed"),
            None,
            Some(json!({"kind": "channel", "channel": ch})),
        )
        .await,
        200,
        "the wall's feed",
    );
    assert_eq!(st["walls"][0]["feed"]["channel"], ch.as_str());
    assert_eq!(st["channels"][0]["screens"], 3);
    for (f, n) in [(&fb, 1), (&fa, 1), (&fa, 2)] {
        assert_eq!(feed_of(f, n), "CAM (Wide)");
    }
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{ch}"),
            None,
            Some(json!({"source": "CAM (Close)"})),
        )
        .await,
        200,
        "re-point",
    );
    for (f, n) in [(&fb, 1), (&fa, 1), (&fa, 2)] {
        assert_eq!(feed_of(f, n), "CAM (Close)");
    }
    assert_eq!(feed_of(&fb, 2), "BOOTH (Stage)", "not in the wall");
    assert_eq!(
        call(
            addr,
            "DELETE",
            &format!("/api/v1/mosaic/channels/{ch}"),
            None,
            None
        )
        .await
        .status,
        409,
        "a wall follows it"
    );

    // Identify: every tile's screen.
    let from = fa.lock().unwrap().posts.len();
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/mosaic/walls/{id}/identify"),
            None,
            Some(json!({"seconds": 4})),
        )
        .await,
        204,
        "identify the wall",
    );
    assert_eq!(
        posts_for(&fa, "identify", 1, from),
        vec![json!({"screen": 1, "seconds": 4.0})]
    );
    assert_eq!(posts_for(&fa, "identify", 2, from).len(), 1);
    assert_eq!(posts_for(&fb, "identify", 1, 0).len(), 1);

    // Kept with the rest; audited.
    let kept: Value =
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/mosaic.json")).unwrap())
            .unwrap();
    assert_eq!(kept["walls"][0]["name"], "Front");
    assert_eq!(kept["walls"][0]["columns"], 3);
    let audit = get_json(addr, "/api/v1/site/audit?n=200").await;
    assert!(audit_has(&audit, "mosaic.wall.create", |_| true), "{audit}");

    // Deleted while FRONT-RIGHT is away: the tiles go, the screens keep showing the feed, each
    // whole; FRONT-RIGHT's when it answers again (X3-1).
    fb.lock().unwrap().down = true;
    until_state(addr, "FRONT-RIGHT away", |s| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["machine"] == b.as_str() && x["reachable"] == false)
    })
    .await;
    let r = call(
        addr,
        "DELETE",
        &format!("/api/v1/mosaic/walls/{id}"),
        None,
        None,
    )
    .await;
    // The box away takes it when it answers: deleted, its tile waiting for it.
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    for n in [1, 2] {
        assert_eq!(wall_of(&fa, n), Value::Null);
    }
    assert_eq!(wall_of(&fb, 1)["cols"], 3, "away: not taken yet");
    let st = get_json(addr, "/api/v1/mosaic").await;
    let away_box = st["boxes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["machine"] == b.as_str())
        .unwrap();
    assert_eq!(away_box["screens"][0]["waiting"], true, "{st}");
    fb.lock().unwrap().down = false;
    until_fake(&fb, "the tile goes when it answers", |f| {
        f.settings.get(&1).is_some_and(|s| s["wall"].is_null())
    })
    .await;
    for (f, n) in [(&fb, 1), (&fa, 1), (&fa, 2)] {
        assert_eq!(wall_of(f, n), Value::Null);
        assert_eq!(feed_of(f, n), "CAM (Close)");
    }
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert_eq!(st["walls"], json!([]));
    assert_eq!(
        st["channels"][0]["screens"], 3,
        "the screens follow the channel still"
    );
    assert_eq!(
        call(
            addr,
            "DELETE",
            &format!("/api/v1/mosaic/walls/{id}"),
            None,
            None
        )
        .await
        .status,
        404
    );
    for (_, stop, _) in fakes {
        let _ = stop.send(());
    }
}

/// The IDN Nodes Mosaic works with, faked (batch 15, M3): this server's own Node is
/// `fp-site-node`, publishing as `SITE`; every Node setting applied through the Site Manager
/// is recorded; `refuse` makes the Site Manager refuse settings.
#[derive(Debug, Default)]
struct FakeNodes {
    applied: Mutex<Vec<(String, Value)>>,
    refuse: std::sync::atomic::AtomicBool,
    /// Each machine's Node report, as the Site Manager would give it.
    reports: Mutex<HashMap<String, idn_open_protocol::xml::Element>>,
}

impl vesper_server::mosaic::Nodes for FakeNodes {
    fn own(&self) -> Option<String> {
        Some("fp-site-node".into())
    }
    fn source_name(&self, name: &str) -> String {
        format!("SITE ({name})")
    }
    fn apply(
        &self,
        _site: &vesper_server::site::Site,
        machine: &str,
        settings: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("the machine isn't online".into());
        }
        self.applied
            .lock()
            .unwrap()
            .push((machine.to_string(), Value::Object(settings)));
        Ok(())
    }
    fn report(
        &self,
        _site: &vesper_server::site::Site,
        machine: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        self.reports.lock().unwrap().get(machine).cloned()
    }
}

/// A site's server with `nodes`, and a machine joined as a display box (a fake box):
/// (server, box path, the fake, the machine's fingerprint).
async fn with_a_box(
    fx: &Fixture,
    nodes: Arc<FakeNodes>,
    name: &str,
) -> (RunningServer, String, FakeState, String) {
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let (m, fp, fake, stop) = a_box(fx, addr, ds, name).await;
    // The machine stays in the site (online), and the fake up, for the whole test.
    std::mem::forget(m);
    std::mem::forget(stop);
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    until_state(addr, "its screens read", |s| {
        s["boxes"][0]["reachable"] == true
    })
    .await;
    (server, box_path, fake, fp)
}

/// M3-3: a channel is an IDN router on the site's server's Node: screens following it show
/// the router, a new source is one `routers.route` (no screen touched), a rename re-points
/// them; channels made while the Node refused are moved onto routers once it takes them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn channels_are_routers_on_the_site_servers_node() {
    let fx = fixture("site-mosaic-routers");
    let nodes = Arc::new(FakeNodes::default());
    nodes
        .refuse
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (server, box_path, fake, _fp) = with_a_box(&fx, nodes.clone(), "LOBBY").await;
    let addr = server.addr;

    // The Node refuses: the channel is resolved per screen, as before routers.
    let ch = ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/channels",
            None,
            Some(json!({"name": "Main", "source": "BOOTH (Stage)"})),
        )
        .await,
        201,
        "channel",
    );
    assert!(ch.get("router").is_none(), "{ch}");
    let id = ch["id"].as_str().unwrap().to_string();
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/2/feed"),
            None,
            Some(json!({"kind": "channel", "channel": id})),
        )
        .await,
        200,
        "follow",
    );
    assert_eq!(feed_of(&fake, 2), "BOOTH (Stage)");
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert!(st["routingProblem"].is_string(), "{st}");

    // It takes them now; a second channel (the list changed) sends them at once, and the
    // screen moves onto the router by itself (migration).
    nodes
        .refuse
        .store(false, std::sync::atomic::Ordering::SeqCst);
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/channels",
            None,
            Some(json!({"name": "Side"})),
        )
        .await,
        201,
        "second channel",
    );
    let list = nodes.applied.lock().unwrap().last().cloned().unwrap();
    assert_eq!(list.0, "fp-site-node");
    assert_eq!(
        list.1,
        json!({"routers.list": "Channel Main=BOOTH (Stage); Channel Side="})
    );
    until_fake(&fake, "the screen follows the router", |f| {
        f.screens[1].2 == "SITE (Channel Main)"
    })
    .await;
    let st = until_state(addr, "routed", |s| s["routingProblem"].is_null()).await;
    let main = st["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Main")
        .unwrap();
    assert_eq!(main["router"], "SITE (Channel Main)");

    // A new source: one change on the router, no screen touched.
    let feeds_before = posts_for(&fake, "feed", 2, 0).len();
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{id}"),
            None,
            Some(json!({"source": "BOOTH (Lobby Loop)"})),
        )
        .await,
        200,
        "re-point",
    );
    assert_eq!(
        nodes.applied.lock().unwrap().last().cloned().unwrap(),
        (
            "fp-site-node".to_string(),
            json!({"routers.route": "Channel Main=BOOTH (Lobby Loop)"})
        )
    );
    assert_eq!(feed_of(&fake, 2), "SITE (Channel Main)");
    assert_eq!(posts_for(&fake, "feed", 2, 0).len(), feeds_before);
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert!(
        st["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["source"] == "BOOTH (Lobby Loop)")
    );
    // Nothing sent again on the next rounds (the list as the Node has it).
    let n = nodes.applied.lock().unwrap().len();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(nodes.applied.lock().unwrap().len(), n);

    // Renamed: the router's new name, the screen re-pointed.
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{id}"),
            None,
            Some(json!({"name": "Front"})),
        )
        .await,
        200,
        "rename",
    );
    assert_eq!(
        nodes.applied.lock().unwrap().last().cloned().unwrap().1,
        json!({"routers.list": "Channel Front=BOOTH (Lobby Loop); Channel Side="})
    );
    assert_eq!(feed_of(&fake, 2), "SITE (Channel Front)");

    // H01-3 (bug run 6): the Node refuses a new source (it went away): the screens get the
    // source themselves, as the routing problem says, and go back onto the router once the
    // Node takes the list (with the new source) again.
    nodes
        .refuse
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/mosaic/channels/{id}"),
        None,
        Some(json!({"source": "BOOTH (Side Cam)"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(feed_of(&fake, 2), "BOOTH (Side Cam)");
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert!(st["routingProblem"].is_string(), "{st}");
    nodes
        .refuse
        .store(false, std::sync::atomic::Ordering::SeqCst);
    // (A change of the channels sends the list at once, without the retry's wait.)
    let side = st["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Side")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{side}"),
            None,
            Some(json!({"name": "Aside"})),
        )
        .await,
        200,
        "rename the other channel",
    );
    until_fake(&fake, "back on the router", |f| {
        f.screens[1].2 == "SITE (Channel Front)"
    })
    .await;
    assert_eq!(
        nodes.applied.lock().unwrap().last().cloned().unwrap().1,
        json!({"routers.list": "Channel Aside=; Channel Front=BOOTH (Side Cam)"})
    );
    assert!(get_json(addr, "/api/v1/mosaic").await["routingProblem"].is_null());

    // H01-4: a source with `;` (the list's separator) can't go into the setting: the channel
    // leaves its router and its screens get the source themselves.
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{id}"),
            None,
            Some(json!({"source": "BOOTH (Stage; Wide)"})),
        )
        .await,
        200,
        "a source with a semicolon",
    );
    assert_eq!(
        nodes.applied.lock().unwrap().last().cloned().unwrap().1,
        json!({"routers.list": "Channel Aside="})
    );
    assert_eq!(feed_of(&fake, 2), "BOOTH (Stage; Wide)");
    let st = get_json(addr, "/api/v1/mosaic").await;
    let front = st["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Front")
        .unwrap();
    assert!(front.get("router").is_none(), "{front}");
}

fn png(w: u32, h: u32, shade: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([shade, 40, 90, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// A raw `PUT` (an image body): its status.
async fn put_bytes(addr: SocketAddr, path: &str, body: Vec<u8>) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "PUT {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(&body).await.unwrap();
    let mut answer = Vec::new();
    s.read_to_end(&mut answer).await.unwrap();
    let text = String::from_utf8_lossy(&answer);
    text.split_whitespace().nth(1).unwrap().parse().unwrap()
}

/// The IDN maintainers (2026-11-26): sending `routers.list` puts every router back to the sources in
/// it. A channel's source changed (a route), then Vesper restarted: the list it sends again
/// carries the new source; and when the Node's report already shows that list, none is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn routers_keep_the_current_source_across_a_restart() {
    let fx = fixture("site-mosaic-routers-restart");
    let nodes = Arc::new(FakeNodes::default());
    let (server, _box_path, _fake, _fp) = with_a_box(&fx, nodes.clone(), "LOBBY").await;
    let addr = server.addr;
    let ch = ok(
        &call(
            addr,
            "POST",
            "/api/v1/mosaic/channels",
            None,
            Some(json!({"name": "Main", "source": "BOOTH (Stage)"})),
        )
        .await,
        201,
        "channel",
    );
    let id = ch["id"].as_str().unwrap().to_string();
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{id}"),
            None,
            Some(json!({"source": "BOOTH (Lobby Loop)"})),
        )
        .await,
        200,
        "re-point",
    );
    assert_eq!(
        nodes.applied.lock().unwrap().last().cloned().unwrap().1,
        json!({"routers.route": "Channel Main=BOOTH (Lobby Loop)"})
    );
    server.shutdown().await.unwrap();

    // Started again: the list carries the source the route set, not the one it was made with.
    let dir = fx.dir.clone();
    let restart = || {
        start(ServerConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            trust_localhost: true,
            mdns: false,
            site: SiteConfig::loopback(),
            mosaic_poll: Duration::from_millis(200),
            mosaic_nodes: Some(nodes.clone()),
            ..crate::common::config(&dir)
        })
    };
    let n = nodes.applied.lock().unwrap().len();
    let server = restart().await.expect("server starts");
    let deadline = Instant::now() + Duration::from_secs(30);
    while nodes.applied.lock().unwrap().len() == n {
        assert!(Instant::now() < deadline, "no list sent at the start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        nodes.applied.lock().unwrap().last().cloned().unwrap(),
        (
            "fp-site-node".to_string(),
            json!({"routers.list": "Channel Main=BOOTH (Lobby Loop)"})
        )
    );
    server.shutdown().await.unwrap();

    // The Node's report shows that list already: nothing is sent at the start.
    nodes.reports.lock().unwrap().insert(
        "fp-site-node".into(),
        idn_open_protocol::xml::Element::new("idn_node_report").with_child(
            idn_open_protocol::xml::Element::new("routers")
                .with_attr("list", "Channel Main=BOOTH (Lobby Loop)"),
        ),
    );
    let n = nodes.applied.lock().unwrap().len();
    let server = restart().await.expect("server starts");
    let st = until_state(server.addr, "routed", |s| {
        s["channels"][0]["router"] == "SITE (Channel Main)"
    })
    .await;
    assert!(st["routingProblem"].is_null());
    assert_eq!(nodes.applied.lock().unwrap().len(), n, "nothing sent again");
    server.shutdown().await.unwrap();
}

// ---------------------------------------------------------------------------------------------
// D3: Vesper Mosaic Display boxes (`docs/MOSAIC-DISPLAY-PLAN.md` §6): found through their
// machine's Launcher report, driven through the box API (`protocol::mosaic_box`) with tokens
// for `app:vesper-mosaic-display` pinned to the box, settings sent only per capability, kept by
// the Launcher's machine ID; and the site's server approving its own hosted IDN Node.

/// A fake Vesper Mosaic Display box (plain HTTP on loopback): it checks every token as the
/// real box does (`TokenCheck::builder(AUDIENCE).membership(its enrollment).pinned().build()`).
struct FakeBox {
    check: Arc<idn_web::TokenCheck>,
    /// The Launcher machine ID it says it is (`GET box`).
    machine: String,
    capabilities: Vec<&'static str>,
    /// The machines the accepted tokens were for, and the refusals.
    accepted: Vec<String>,
    refused: Vec<String>,
    /// Every change: (command, body).
    posts: Vec<(String, Value)>,
    /// Screen 1's feed and settings (the box's own shape).
    feed: Option<String>,
    settings: Value,
    /// Its media folder: name → bytes.
    media: HashMap<String, Vec<u8>>,
    /// Screen 1's frame sync, as the box reports it (a wall's tile).
    sync: Option<Value>,
    /// Slideshow stills by SHA-256, how many were put, and each screen's set.
    stills: HashMap<String, Vec<u8>>,
    still_puts: u32,
    slideshows: HashMap<u32, protocol::mosaic_box::BoxSlideshow>,
    /// Screen 1's display is unplugged (switched off at the wall): not connected, no mode.
    unplugged: bool,
    /// Its IDN Node on the site's link, and the requests it heard on each port.
    node: BoxNodeState,
    heard: Heard,
}

type FakeBoxState = Arc<Mutex<FakeBox>>;

fn hd() -> Value {
    json!({"width": 1920, "height": 1080, "refreshMhz": 60000})
}

/// `Some`: the refusal (no token, or one the box doesn't take).
fn box_token(h: &HeaderMap, f: &FakeBoxState) -> Option<Response> {
    let tok = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_string();
    let mut fb = f.lock().unwrap();
    match fb.check.check(&tok) {
        Ok(c) => {
            fb.accepted.push(format!("{:?}", c));
            None
        }
        Err(e) => {
            fb.refused.push(e.to_string());
            Some(
                (
                    StatusCode::UNAUTHORIZED,
                    axum::Json(json!({"error": e.to_string()})),
                )
                    .into_response(),
            )
        }
    }
}

async fn box_info(State(f): State<FakeBoxState>, h: HeaderMap) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    let (caps, machine) = {
        let f = f.lock().unwrap();
        (f.capabilities.clone(), f.machine.clone())
    };
    axum::Json(
        json!({"product": "vesper-mosaic-display", "version": "0.1.0", "api": 1,
        "capabilities": caps, "fingerprint": "ignored", "machine": machine}),
    )
    .into_response()
}

async fn box_state(State(f): State<FakeBoxState>, h: HeaderMap) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    let fb = f.lock().unwrap();
    let mut screen = json!({
        "connector": "HDMI-A-1", "number": 1, "name": "Example Monitor", "connected": true,
        "modes": [hd(), {"width": 1280, "height": 720, "refreshMhz": 60000}],
        "currentMode": hd(), "settings": fb.settings, "status": "idle",
    });
    if let Some(feed) = &fb.feed {
        screen["feed"] = json!(feed);
        screen["status"] = json!("showing");
    }
    if let Some(sync) = &fb.sync {
        screen["sync"] = sync.clone();
    }
    if fb.unplugged {
        screen["connected"] = json!(false);
        screen["currentMode"] = Value::Null;
    }
    // Display power (D10): on at start, then as the last `power` for screen 1 (or all) said.
    if fb.capabilities.contains(&"power") {
        let (mut on, mut cec, mut set) = (true, false, None::<String>);
        for (_, p) in fb
            .posts
            .iter()
            .filter(|(c, p)| c == "power" && (p.get("screen").is_none() || p["screen"] == 1))
        {
            on = p["on"].as_bool().unwrap_or(on);
            if let Some(c) = p["cec"].as_bool() {
                cec = c;
                set = p["cecDevice"].as_str().map(str::to_string).filter(|_| c);
            }
        }
        // Its TV (with `tv`): on, and what it was last asked.
        let asked = fb
            .posts
            .iter()
            .rev()
            .find(|(c, p)| c == "tv" && p["screen"] == 1)
            .map(|(_, p)| match (p["input"].as_bool(), p["power"].as_str()) {
                (Some(true), _) => "input",
                (_, Some("standby")) => "standby",
                _ => "on",
            });
        let mut tv = (cec && fb.capabilities.contains(&"tv")).then(
            || json!({"power": "on", "asked": asked, "askedAt": asked.map(|_| 1_800_000_000u64)}),
        );
        // Its sound (with `tvVolume`): volume 35, then as its volume and mute keys moved it.
        if let Some(tv) = tv
            .as_mut()
            .filter(|_| fb.capabilities.contains(&"tvVolume"))
        {
            let (mut volume, mut muted) = (35i64, false);
            for (_, p) in fb
                .posts
                .iter()
                .filter(|(c, p)| c == "tv" && p["screen"] == 1)
            {
                let steps = p["steps"].as_i64().unwrap_or(1);
                match p["volume"].as_str() {
                    Some("up") => volume += steps,
                    Some("down") => volume -= steps,
                    _ => {}
                }
                match &p["mute"] {
                    Value::String(t) if t == "toggle" => muted = !muted,
                    Value::Bool(b) => muted = *b,
                    _ => {}
                }
            }
            tv["volume"] = json!(volume.clamp(0, 100));
            tv["muted"] = json!(muted);
        }
        screen["power"] = json!({"on": on, "state": if on { "on" } else { "standby" },
                                 "cecDevice": set.clone().unwrap_or_else(|| "/dev/cec0".into()),
                                 "cec": cec, "cecSet": set, "cecDevices": ["/dev/cec0", "/dev/cec1"],
                                 "tv": tv});
    }
    axum::Json(json!({"screens": [screen]})).into_response()
}

/// `GET link` (its link, how its join went); no other GET there.
async fn box_get(
    State(f): State<FakeBoxState>,
    axum::extract::Path(cmd): axum::extract::Path<String>,
    h: HeaderMap,
) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    if cmd != "link" {
        return refuse(StatusCode::NOT_FOUND, "no such call");
    }
    let node = f.lock().unwrap().node.clone();
    axum::Json(link_state_of(&node)).into_response()
}

async fn box_post(
    State(f): State<FakeBoxState>,
    axum::extract::Path(cmd): axum::extract::Path<String>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    let v: Value = serde_json::from_slice(&body).unwrap();
    let mut fb = f.lock().unwrap();
    if cmd == "link" {
        // The site's link token (L3b): its Node joins with it (L3c).
        return link_taken(&fb.node, v["token"].as_str().unwrap_or_default());
    }
    fb.posts.push((cmd.clone(), v.clone()));
    match cmd.as_str() {
        "feed" => fb.feed = v["source"].as_str().map(str::to_string),
        "settings" => {
            // Only the fields sent change (`BoxSettings::apply`).
            let p: protocol::mosaic_box::BoxSettings = serde_json::from_value(v).unwrap();
            let mut s: protocol::mosaic_box::BoxScreenSettings =
                serde_json::from_value(fb.settings.clone()).unwrap();
            p.apply(&mut s);
            fb.settings = serde_json::to_value(&s).unwrap();
        }
        _ => {}
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn box_media(State(f): State<FakeBoxState>, h: HeaderMap) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    use sha2::Digest;
    let media: Vec<Value> = f
        .lock()
        .unwrap()
        .media
        .iter()
        .map(|(n, b)| {
            let d = sha2::Sha256::digest(b);
            json!({"name": n, "size": b.len(), "sha256": d.iter().map(|x| format!("{x:02x}")).collect::<String>()})
        })
        .collect();
    axum::Json(json!({"media": media})).into_response()
}

async fn box_put_media(
    State(f): State<FakeBoxState>,
    axum::extract::Path(name): axum::extract::Path<String>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    f.lock().unwrap().media.insert(name, body.to_vec());
    StatusCode::NO_CONTENT.into_response()
}

/// `GET slideshow`: the sets and stills, as a box answers.
fn slideshow_report(fb: &FakeBox) -> Value {
    let mut sets: Vec<Value> = fb
        .slideshows
        .values()
        .map(|s| {
            let bytes: usize = s.items.iter().map(|i| fb.stills[&i.sha256].len()).sum();
            json!({"screen": s.screen, "hash": s.hash, "images": s.items.len(),
                   "bytes": bytes, "pushedAt": 1_800_000_000u64, "noMark": s.no_mark})
        })
        .collect();
    sets.sort_by_key(|v| v["screen"].as_u64());
    json!({"slideshows": sets, "stills": fb.stills.keys().collect::<Vec<_>>()})
}

async fn box_slideshows(State(f): State<FakeBoxState>, h: HeaderMap) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    axum::Json(slideshow_report(&f.lock().unwrap())).into_response()
}

/// `PUT slideshow/stills/{sha}`: checked against its hash, as the box does.
async fn box_put_still(
    State(f): State<FakeBoxState>,
    axum::extract::Path(sha): axum::extract::Path<String>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    use sha2::Digest;
    let d = sha2::Sha256::digest(&body);
    if d.iter().map(|x| format!("{x:02x}")).collect::<String>() != sha {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut fb = f.lock().unwrap();
    fb.still_puts += 1;
    fb.stills.insert(sha, body.to_vec());
    StatusCode::NO_CONTENT.into_response()
}

/// `POST slideshow`: every still on the box first (`409` otherwise); no items: none.
async fn box_set_slideshow(
    State(f): State<FakeBoxState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    let show: protocol::mosaic_box::BoxSlideshow = serde_json::from_slice(&body).unwrap();
    let mut fb = f.lock().unwrap();
    fb.posts
        .push(("slideshow".into(), serde_json::to_value(&show).unwrap()));
    if show
        .items
        .iter()
        .any(|i| !fb.stills.contains_key(&i.sha256))
    {
        return StatusCode::CONFLICT.into_response();
    }
    if show.items.is_empty() {
        fb.slideshows.remove(&show.screen);
    } else {
        fb.slideshows.insert(show.screen, show);
    }
    axum::Json(slideshow_report(&fb)).into_response()
}

/// `GET diagnostics`: a synthetic report (one problem in the box's section, IDN's checks
/// pending), behind the same token check.
async fn box_diagnostics(State(f): State<FakeBoxState>, h: HeaderMap) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    use protocol::diag::{BOX_SECTION, DiagCheck, DiagMark, DiagSection};
    let mut r = protocol::DiagReport::new(
        "vesper-mosaic-display",
        "0.2.0",
        1,
        vec![DiagSection {
            id: BOX_SECTION.into(),
            title: "Display box".into(),
            mark: DiagMark::Ok,
            checks: vec![
                DiagCheck::new("box.enrolled", DiagMark::Ok, "In the site."),
                DiagCheck::new("screen.1", DiagMark::Warn, "Screen 1: connecting.")
                    .hint("Check the source."),
            ],
        }],
    );
    r.idn_pending = true;
    axum::Json(r).into_response()
}

/// `GET sound/devices`: two synthetic cards, behind the same token check.
async fn box_sound_devices(State(f): State<FakeBoxState>, h: HeaderMap) -> Response {
    if let Some(r) = box_token(&h, &f) {
        return r;
    }
    axum::Json(json!({"devices": [
        {"id": "hw:CARD=HDMI,DEV=3", "name": "Example HDMI (device 3)", "channels": 2,
         "default": true},
        {"id": "hw:CARD=HDMI,DEV=7", "name": "Example HDMI (device 7)", "channels": 8},
    ]}))
    .into_response()
}

/// The fake box for `machine` on free ports ([`serve_fake`]): its state and its address. Its
/// Node joins the link of the site's server `server` when handed a token (state under `dir`).
async fn fake_box(
    machine: &Arc<Enrollment>,
    server: SocketAddr,
    dir: &Path,
) -> (FakeBoxState, SocketAddr) {
    let check = idn_web::TokenCheck::builder(protocol::mosaic_box::AUDIENCE)
        .membership({
            let e = machine.clone();
            move || Some(e.clone())
        })
        .pinned()
        .build();
    let f: FakeBoxState = Arc::new(Mutex::new(FakeBox {
        check,
        machine: "machine-lobby".into(),
        capabilities: vec![],
        accepted: vec![],
        refused: vec![],
        posts: vec![],
        feed: None,
        settings: json!({"fit": "fit", "rotation": 0, "overscan": 0.0, "fallback": "logo",
                         "fallbackAfterSeconds": 5}),
        media: HashMap::new(),
        sync: None,
        stills: HashMap::new(),
        still_puts: 0,
        slideshows: HashMap::new(),
        unplugged: false,
        node: BoxNodeState::default(),
        heard: Heard::default(),
    }));
    let app = Router::new()
        .route("/api/v1/box", get(box_info))
        .route("/api/v1/state", get(box_state))
        .route("/api/v1/media", get(box_media))
        .route("/api/v1/media/{name}", axum::routing::put(box_put_media))
        .route("/api/v1/diagnostics", get(box_diagnostics))
        .route("/api/v1/sound/devices", get(box_sound_devices))
        .route(
            "/api/v1/slideshow",
            get(box_slideshows).post(box_set_slideshow),
        )
        .route(
            "/api/v1/slideshow/stills/{sha}",
            axum::routing::put(box_put_still),
        )
        .route("/api/v1/{cmd}", get(box_get).post(box_post))
        .with_state(f.clone());
    let heard = f.lock().unwrap().heard.clone();
    let (addr, link_port, stop) = serve_fake(app, heard).await;
    // It runs as long as the test.
    std::mem::forget(stop);
    {
        let fb = f.lock().unwrap();
        let mut n = fb.node.lock().unwrap();
        n.server = Some(server);
        n.dir = Some(dir.join(format!("box-link-{}", addr.port())));
        n.link_port = Some(link_port);
    }
    (f, addr)
}

/// A Launcher's report for machine `id` with Vesper Mosaic Display `fp` on `port`.
async fn launcher_reports(addr: SocketAddr, id: &str, fp: &str, port: u16) {
    launcher_reports_as(addr, "LOBBY", id, fp, port).await;
}

/// The same from machine `name`.
async fn launcher_reports_as(addr: SocketAddr, name: &str, id: &str, fp: &str, port: u16) {
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/updates/launchers/{id}"),
        None,
        Some(json!({
            "machineId": id, "machineName": name, "launcherVersion": "0.1.0",
            "platform": "linux-x86_64", "roles": ["display"], "products": [],
            "health": {"cpus": 4},
            "mosaicDisplay": {"fingerprint": fp, "port": port, "version": "0.1.0"},
        })),
    )
    .await;
    assert_eq!(r.status, 200, "the report: {:?}", r.body);
}

fn fake_box_posts(f: &FakeBoxState, cmd: &str) -> Vec<Value> {
    f.lock()
        .unwrap()
        .posts
        .iter()
        .filter(|(c, _)| c == cmd)
        .map(|(_, b)| b.clone())
        .collect()
}

async fn until_box(f: &FakeBoxState, what: &str, pred: impl Fn(&FakeBox) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !pred(&f.lock().unwrap()) {
        assert!(
            Instant::now() < deadline,
            "{what}: posts {:?}, refused {:?}",
            f.lock().unwrap().posts,
            f.lock().unwrap().refused
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vesper_mosaic_display_box_is_found_and_driven() {
    let fx = fixture("site-mosaic-vesper-box");
    let nodes = Arc::new(FakeNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "LOBBY joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;

    // Its Launcher reports it: listed as a Vesper box, at the report's address (HTTPS, which
    // the plain fake doesn't speak: not reached there).
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    let st = until_state(addr, "listed", |s| {
        s["boxes"][0]["machine"] == fp.as_str() && s["boxes"][0]["problem"].is_string()
    })
    .await;
    let b = &st["boxes"][0];
    assert_eq!(b["addressFrom"], "launcher", "{b}");
    assert_eq!(b["address"], "127.0.0.1", "{b}");
    assert_eq!(b["launcherMachine"], "machine-lobby", "{b}");
    assert_eq!(b["version"], "0.1.0", "{b}");
    assert_eq!(b["reachable"], false, "{b}");

    // An admin's address overrides it (plain HTTP to this machine, as a test can).
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    ok(
        &call(
            addr,
            "PUT",
            &box_path,
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    let st = until_state(addr, "read", |s| s["boxes"][0]["reachable"] == true).await;
    let b = &st["boxes"][0];
    assert_eq!(b["addressFrom"], "admin");
    let sc = &b["screens"][0];
    assert_eq!(sc["name"], "Example Monitor");
    assert_eq!(sc["connected"], true);
    assert_eq!(sc["modes"].as_array().unwrap().len(), 2, "{sc}");
    assert_eq!(sc["currentMode"], hd());
    // Every token was for the box's audience and this box alone (the fake checks pinned).
    {
        let f = fb.lock().unwrap();
        assert!(f.refused.is_empty(), "{:?}", f.refused);
        assert!(!f.accepted.is_empty());
    }

    // A feed.
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/1/feed"),
            None,
            Some(json!({"kind": "source", "source": "STUDIO (Program)"})),
        )
        .await,
        200,
        "feed",
    );
    assert_eq!(fb.lock().unwrap().feed.as_deref(), Some("STUDIO (Program)"));

    // Settings with sound: the box can't do sound, so it isn't sent ("update this box").
    let r = call(
        addr,
        "PUT",
        &format!("{box_path}/screens/1/settings"),
        None,
        Some(json!({"rotation": 90, "sound": {"device": "HDMI 1", "volumeDb": 0, "mute": false}})),
    )
    .await;
    assert_eq!(r.status, 503, "{:?}", r.body);
    let sent = fake_box_posts(&fb, "settings");
    let last = sent.last().unwrap();
    assert_eq!(last["rotation"], 90, "{last}");
    assert!(last.get("sound").is_none(), "not sent: {last}");
    let st = until_state(addr, "update this box", |s| {
        s["boxes"][0]["updateNeeded"]
            .as_str()
            .is_some_and(|u| u.contains("sound"))
    })
    .await;
    assert_eq!(st["boxes"][0]["screens"][0]["status"], "error");
    // Updated: it says it has sound now, and gets it on the next round.
    fb.lock().unwrap().capabilities = vec!["audio"];
    until_box(&fb, "the sound sent", |f| {
        f.posts
            .iter()
            .any(|(c, b)| c == "settings" && b["sound"]["device"] == "HDMI 1")
    })
    .await;
    until_state(addr, "no update needed", |s| {
        s["boxes"][0]["updateNeeded"].is_null()
    })
    .await;

    // A display mode: one the screen offers; another is refused.
    let r = call(
        addr,
        "PUT",
        &format!("{box_path}/screens/1/mode"),
        None,
        Some(json!({"mode": {"width": 1234, "height": 567, "refreshMhz": 60000}})),
    )
    .await;
    assert_eq!(r.status, 400, "{:?}", r.body);
    let hd720 = json!({"width": 1280, "height": 720, "refreshMhz": 60000});
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/1/mode"),
            None,
            Some(json!({"mode": hd720})),
        )
        .await,
        200,
        "mode",
    );
    assert_eq!(fb.lock().unwrap().settings["mode"], hd720);
    let st = until_state(addr, "the mode", |s| {
        s["boxes"][0]["screens"][0]["mode"] == hd720
    })
    .await;
    assert_eq!(st["boxes"][0]["screens"][0]["settings"]["rotation"], 90);

    // Identify and test patterns (D6): one screen, or every screen of the box (no `screen`
    // sent: the box takes that as all of its screens).
    let r = call(addr, "POST", &format!("{box_path}/identify"), None, None).await;
    assert_eq!(r.status, 204, "{:?}", r.body);
    let r = call(
        addr,
        "POST",
        &format!("{box_path}/screens/1/identify"),
        None,
        Some(json!({"seconds": 12.0})),
    )
    .await;
    assert_eq!(r.status, 204, "{:?}", r.body);
    assert_eq!(
        fake_box_posts(&fb, "identify"),
        vec![
            json!({"seconds": 5.0}),
            json!({"screen": 1, "seconds": 12.0})
        ]
    );
    let r = call(
        addr,
        "POST",
        &format!("{box_path}/test-pattern"),
        None,
        Some(json!({"on": true, "seconds": 30})),
    )
    .await;
    assert_eq!(r.status, 204, "{:?}", r.body);
    let r = call(
        addr,
        "POST",
        &format!("{box_path}/screens/1/test-pattern"),
        None,
        Some(json!({"on": false})),
    )
    .await;
    assert_eq!(r.status, 204, "{:?}", r.body);
    assert_eq!(
        fake_box_posts(&fb, "test_pattern"),
        vec![
            json!({"on": true, "seconds": 30}),
            json!({"screen": 1, "on": false})
        ]
    );
    // Bad bodies never reach the box; an unknown box is refused.
    let r = call(
        addr,
        "POST",
        &format!("{box_path}/identify"),
        None,
        Some(json!({"seconds": 9999})),
    )
    .await;
    assert_eq!(r.status, 400, "{:?}", r.body);
    let r = call(
        addr,
        "POST",
        "/api/v1/mosaic/boxes/no-such-box/test-pattern",
        None,
        Some(json!({"on": true})),
    )
    .await;
    assert_eq!(r.status, 404, "{:?}", r.body);
    assert_eq!(fake_box_posts(&fb, "identify").len(), 2);

    // The logo goes by `PUT media/logo.png`, only to a box that keeps media (R9 X2-2): one
    // that doesn't is a note, not a problem.
    let logo = png(64, 32, 200);
    assert_eq!(
        put_bytes(addr, "/api/v1/mosaic/logo", logo.clone()).await,
        200
    );
    until_state(addr, "the logo not kept", |s| {
        s["boxes"][0]["logoState"] == "notKept"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let st = until_state(addr, "still not kept", |s| {
        s["boxes"][0]["logoState"] == "notKept"
    })
    .await;
    assert!(st["logoProblem"].is_null(), "{st}");
    assert!(fb.lock().unwrap().media.is_empty());
    fb.lock().unwrap().capabilities = vec!["audio", "media"];
    until_box(&fb, "the logo put", |f| {
        f.media.get("logo.png") == Some(&logo)
    })
    .await;
    until_state(addr, "logo on the box", |s| {
        s["boxes"][0]["logoState"] == "onBox"
    })
    .await;
    // A new logo replaces the box's (the same name: its screens show the new one once whole).
    let logo2 = png(40, 20, 90);
    assert_eq!(
        put_bytes(addr, "/api/v1/mosaic/logo", logo2.clone()).await,
        200
    );
    until_box(&fb, "the new logo put", |f| {
        f.media.get("logo.png") == Some(&logo2)
    })
    .await;
    until_state(addr, "the new logo on the box", |s| {
        s["logo"]["width"] == 40 && s["boxes"][0]["logoState"] == "onBox"
    })
    .await;

    // Re-joined under a new fingerprint (same machine): its screens follow it, and the box is
    // driven with tokens for the new fingerprint.
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby2 = machine(&fx, ds, "LOBBY-AGAIN");
    lobby2
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby2, "joins again", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp2 = lobby2.fingerprint();
    fb.lock().unwrap().check = idn_web::TokenCheck::builder(protocol::mosaic_box::AUDIENCE)
        .membership({
            let e = lobby2.clone();
            move || Some(e.clone())
        })
        .pinned()
        .build();
    fb.lock().unwrap().feed = None;
    // The old identity is gone from the site (a box that was moved while its old fingerprint is
    // still online keeps what it had: two boxes, R9 X1-1).
    drop(lobby);
    until_state(addr, "the old fingerprint offline", |s| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["machine"] == fp.as_str() && b["health"] == "offline")
    })
    .await;
    launcher_reports(addr, "machine-lobby", &fp2, box_addr.port()).await;
    // Only a claim until the box itself confirms it (R9 A2-2): nothing moves yet.
    let kept = read_kept(&fx);
    assert_eq!(kept["boxes"][&fp]["machineId"], "machine-lobby", "{kept}");
    // Reached (the plain fake through an admin's address), it says it is machine-lobby's:
    // the screens follow it.
    until_state(addr, "the new fingerprint listed", |s| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["machine"] == fp2.as_str())
    })
    .await;
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp2}"),
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let kept = loop {
        let kept = read_kept(&fx);
        if kept["boxes"].get(&fp).is_none() {
            break kept;
        }
        assert!(Instant::now() < deadline, "not moved: {kept}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(kept["version"], 2);
    assert!(kept["boxes"].get(&fp).is_none(), "{kept}");
    assert_eq!(kept["boxes"][&fp2]["machineId"], "machine-lobby", "{kept}");
    assert_eq!(kept["boxes"][&fp2]["screens"]["1"]["mode"], hd720, "{kept}");
    assert_eq!(
        kept["launchers"]["machine-lobby"]["fingerprint"],
        fp2.as_str()
    );
    until_box(&fb, "its feed again, for the new fingerprint", |f| {
        f.feed.as_deref() == Some("STUDIO (Program)")
    })
    .await;
    let st = until_state(addr, "the new box read", |s| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["machine"] == fp2.as_str() && b["reachable"] == true)
    })
    .await;
    assert!(
        !st["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["machine"] == fp.as_str()),
        "{st}"
    );
    drop(server);
}

/// A Launcher's report for machine `id` without a box, with `roles`.
async fn launcher_reports_no_box(addr: SocketAddr, id: &str, roles: Value) {
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/updates/launchers/{id}"),
        None,
        Some(json!({
            "machineId": id, "machineName": "LOBBY", "launcherVersion": "0.2.0",
            "platform": "linux-x86_64", "roles": roles, "products": [],
            "health": {"cpus": 4},
        })),
    )
    .await;
    assert_eq!(r.status, 200, "the report: {:?}", r.body);
}

/// The display box role removed in the Launcher (`mosaicOff`): its report carries no box any
/// more, and the site's server drops the machine's claim, so the box is no longer listed. A
/// report that still has the role but no box (the box didn't answer the Launcher in time)
/// keeps the claim. What was kept for the box (its screens, the machine it is bound to) stays,
/// as for a box that went offline.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launcher_without_the_display_role_no_longer_claims_its_box() {
    let fx = fixture("site-mosaic-claim-dropped");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(FakeNodes::default())),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "LOBBY joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (_fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    let listed = |s: &Value| {
        s["boxes"]
            .as_array()
            .is_some_and(|b| b.iter().any(|b| b["machine"] == fp.as_str()))
    };

    // Reported, reached through an admin's address, and confirmed: bound to its machine.
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    until_state(addr, "listed", |s| listed(s)).await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    ok(
        &call(
            addr,
            "PUT",
            &box_path,
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    until_state(addr, "read", |s| s["boxes"][0]["reachable"] == true).await;
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/1/settings"),
            None,
            Some(json!({"rotation": 90})),
        )
        .await,
        200,
        "settings",
    );
    until_kept(&fx, "bound to its machine", |k| {
        k["boxes"][&fp]["machineId"] == "machine-lobby"
    })
    .await;

    // Still the display box, but the box didn't answer the Launcher: the claim stays.
    launcher_reports_no_box(addr, "machine-lobby", json!(["display"])).await;
    let kept = read_kept(&fx);
    assert_eq!(
        kept["launchers"]["machine-lobby"]["fingerprint"],
        fp.as_str(),
        "{kept}"
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert!(listed(&st), "{st}");

    // The role is gone (the box may still answer): the claim goes, and the box with it.
    launcher_reports_no_box(addr, "machine-lobby", json!(["presentation"])).await;
    let st = until_state(addr, "no box for the machine", |s| !listed(s)).await;
    assert!(
        st["boxes"].as_array().unwrap().is_empty(),
        "no other box either: {st}"
    );
    let kept = read_kept(&fx);
    assert!(kept.get("launchers").is_none(), "the claim went: {kept}");
    assert_eq!(kept["boxes"][&fp]["machineId"], "machine-lobby", "{kept}");
    assert_eq!(
        kept["boxes"][&fp]["screens"]["1"]["settings"]["rotation"], 90,
        "what was kept for the box stays: {kept}"
    );
    drop(server);
}

fn read_kept(fx: &Fixture) -> Value {
    serde_json::from_slice(&std::fs::read(fx.dir.join("machine").join("mosaic.json")).unwrap())
        .unwrap()
}

/// R9 A2-2 / X1-1 / X2-1: a Launcher's report proves its machine, not the box's fingerprint.
/// Another machine's Launcher claiming a box (and then a junk fingerprint) changes nothing kept
/// for it; a box that says it is another machine's than the Launcher reporting it is not driven
/// and isn't bound to that machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launcher_cant_claim_another_machines_box() {
    let fx = fixture("site-mosaic-claims");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(FakeNodes::default())),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let join = async |name: &str| {
        let code = ok(
            &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
            201,
            "code",
        );
        let m = machine(&fx, ds, name);
        m.join_with_code(code["code"].as_str().unwrap()).unwrap();
        until(&m, "joins", |s| matches!(s, TrustState::Enrolled { .. })).await;
        m
    };
    let set_address = async |fp: &str, at: SocketAddr| {
        ok(
            &call(
                addr,
                "PUT",
                &format!("/api/v1/mosaic/boxes/{fp}"),
                None,
                Some(json!({"address": format!("http://{at}")})),
            )
            .await,
            200,
            "address",
        );
    };
    let box_of = |s: &Value, fp: &str| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["machine"] == fp)
            .cloned()
            .unwrap_or(Value::Null)
    };

    // The lobby box, confirmed for machine-lobby, with a feed kept.
    let lobby = join("LOBBY").await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    until_state(addr, "listed", |s| box_of(s, &fp).is_object()).await;
    set_address(&fp, box_addr).await;
    until_state(addr, "read", |s| box_of(s, &fp)["reachable"] == true).await;
    assert_eq!(read_kept(&fx)["boxes"][&fp]["machineId"], "machine-lobby");
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp}/screens/1/feed"),
            None,
            Some(json!({"kind": "source", "source": "STUDIO (Program)"})),
        )
        .await,
        200,
        "feed",
    );

    // Another machine's Launcher claims it, then a junk fingerprint: nothing kept moves, the
    // box stays machine-lobby's and driven.
    launcher_reports(addr, "machine-side", &fp, 9).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let junk = "f".repeat(64);
    launcher_reports(addr, "machine-side", &junk, 9).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let kept = read_kept(&fx);
    assert_eq!(kept["boxes"][&fp]["machineId"], "machine-lobby", "{kept}");
    assert_eq!(
        kept["boxes"][&fp]["screens"]["1"]["feed"]["source"], "STUDIO (Program)",
        "{kept}"
    );
    assert!(
        kept["boxes"]
            .get(&junk)
            .is_none_or(|b| b["screens"].as_object().is_none_or(|s| s.is_empty())),
        "{kept}"
    );
    let st = until_state(addr, "still driven", |s| {
        box_of(s, &fp)["reachable"] == true
    })
    .await;
    let b = box_of(&st, &fp);
    assert_eq!(b["launcherMachine"], "machine-lobby", "{b}");
    assert_eq!(b["addressFrom"], "admin", "{b}");

    // A new machine claimed by a Launcher whose box says it is another machine's (its service
    // started before its Launcher's machine ID reached it): not bound to that machine, but
    // driven by its own fingerprint as before claims, with a note (R10 X1-1).
    let side = join("SIDE").await;
    let fp_s = side.fingerprint();
    let (fb2, box2) = fake_box(&side, addr, &fx.dir).await;
    fb2.lock().unwrap().machine = "machine-elsewhere".into();
    launcher_reports(addr, "machine-side", &fp_s, box2.port()).await;
    until_state(addr, "side listed", |s| box_of(s, &fp_s).is_object()).await;
    set_address(&fp_s, box2).await;
    let st = until_state(addr, "driven, with a note", |s| {
        box_of(s, &fp_s)["reachable"] == true
            && box_of(s, &fp_s)["note"]
                .as_str()
                .is_some_and(|p| p.contains("says it is machine machine-elsewhere"))
    })
    .await;
    let b = box_of(&st, &fp_s);
    assert!(b["problem"].is_null(), "{b}");
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp_s}/screens/1/feed"),
            None,
            Some(json!({"kind": "source", "source": "STUDIO (Side)"})),
        )
        .await,
        200,
        "the side box's feed",
    );
    until_box(&fb2, "the side box shows it", |f| {
        f.feed.as_deref() == Some("STUDIO (Side)")
    })
    .await;
    assert!(read_kept(&fx)["boxes"][&fp_s]["machineId"].is_null());
    assert!(fb.lock().unwrap().refused.is_empty());
    // Restarted with its Launcher's machine ID: the claim is confirmed, the note goes.
    fb2.lock().unwrap().machine = "machine-side".into();
    until_state(addr, "confirmed", |s| box_of(s, &fp_s)["note"].is_null()).await;
    until_kept(&fx, "bound", |k| {
        k["boxes"][&fp_s]["machineId"] == "machine-side"
    })
    .await;
    drop(server);
}

/// Waits until what `mosaic.json` keeps matches.
async fn until_kept(fx: &Fixture, what: &str, pred: impl Fn(&Value) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let k = read_kept(fx);
        if pred(&k) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: {k}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// R10 B4-1: an admin set a new box's address before its Launcher reported it: not a display box
/// until its Launcher reports it, then read at that address, confirming the Launcher's claim.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_address_set_before_its_launcher_reported_is_used() {
    let fx = fixture("site-mosaic-claim-added");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(FakeNodes::default())),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    let box_of = |s: &Value| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["machine"] == fp.as_str())
            .cloned()
            .unwrap_or(Value::Null)
    };
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp}"),
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    let st = get_json(addr, "/api/v1/mosaic").await;
    assert!(
        box_of(&st).is_null(),
        "not a box without its Launcher's report: {st}"
    );
    assert!(fb.lock().unwrap().accepted.is_empty(), "not read");
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    let st = until_state(addr, "a box, read", |s| box_of(s)["reachable"] == true).await;
    let b = box_of(&st);
    assert_eq!(b["launcherMachine"], "machine-lobby", "{b}");
    assert_eq!(b["addressFrom"], "admin", "{b}");
    assert!(b["note"].is_null(), "{b}");
    until_kept(&fx, "bound", |k| {
        k["boxes"][&fp]["machineId"] == "machine-lobby"
    })
    .await;
    assert!(fb.lock().unwrap().refused.is_empty());
    drop(server);
}

/// A stand-in for this machine's IDN Node with a given fingerprint.
#[derive(Debug)]
struct OwnNode(String);

impl vesper_server::mosaic::Nodes for OwnNode {
    fn own(&self) -> Option<String> {
        Some(self.0.clone())
    }
    fn source_name(&self, name: &str) -> String {
        format!("SITE ({name})")
    }
    fn apply(
        &self,
        _site: &vesper_server::site::Site,
        _machine: &str,
        _settings: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        Err("not in this test".into())
    }
    fn report(
        &self,
        _site: &vesper_server::site::Site,
        _machine: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        None
    }
}

/// The site's server approves its own hosted IDN Node's join request (its fingerprint from the
/// Node, never from a client) and a member Vesper server's hosted Node as that server reports
/// it; any other machine asking stays waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_approves_its_own_hosted_node() {
    let fx = fixture("site-mosaic-own-node");
    let ds_dir = fx.dir.join("machines");
    std::fs::create_dir_all(&ds_dir).unwrap();
    // The Node's identity is made first (its key), so the server knows its fingerprint.
    let own_fp = {
        let probe = machine(&fx, 1, "SITE-NODE");
        let fp = probe.fingerprint();
        drop(probe);
        fp
    };
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(OwnNode(own_fp.clone()))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    // A member Vesper server (enrolled by code) and a stranger.
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let member = machine(&fx, ds, "MEMBER");
    member
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&member, "the member joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/pairing",
            None,
            Some(json!({"seconds": 120})),
        )
        .await,
        204,
        "open window",
    );
    let own = machine(&fx, ds, "SITE-NODE");
    assert_eq!(own.fingerprint(), own_fp);
    let member_node = machine(&fx, ds, "MEMBER-NODE");
    let stranger = machine(&fx, ds, "STRANGER");
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    until(&stranger, "the stranger asks", |s| {
        matches!(s, TrustState::Pending { .. })
    })
    .await;
    until(&member_node, "the member's Node asks", |s| {
        matches!(s, TrustState::Pending { .. })
    })
    .await;
    // The member reports its hosted Node (as its presence report does): approved; a Node
    // "reported" by a machine that isn't in the site is not.
    server
        .shared
        .mosaic
        .note_vesper_node("fp-not-in-the-site", &stranger.fingerprint(), "NOBODY");
    server.shared.mosaic.note_vesper_node(
        &member.fingerprint(),
        &member_node.fingerprint(),
        "MEMBER",
    );
    until(&member_node, "the member's Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(
        matches!(stranger.state(), TrustState::Pending { .. }),
        "{:?}",
        stranger.state()
    );
    let reqs = get_json(addr, "/api/v1/site/join-requests").await;
    let names: Vec<&str> = reqs
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["name"].as_str())
        .collect();
    assert!(names.iter().any(|n| n.contains("STRANGER")), "{reqs}");
    drop(server);
}

/// With no admin about, the site's server opens the approval window itself for its own hosted
/// IDN Node, approves only that Node (a stranger asking meanwhile waits for an admin: its
/// request isn't cancelled, so the window stays open while it waits, R10 B2-1), closes the
/// window once its Node is in and nobody else waits, and records it all in the site's audit as
/// the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_lets_its_own_node_in_without_an_admin() {
    let fx = fixture("site-mosaic-own-window");
    std::fs::create_dir_all(fx.dir.join("machines")).unwrap();
    let own_fp = {
        let probe = machine(&fx, 1, "SITE-NODE");
        let fp = probe.fingerprint();
        drop(probe);
        fp
    };
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(OwnNode(own_fp.clone()))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    // The approval window is the server's way in only where codes aren't taken.
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "approval", "access": "open"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "join mode")["joinMode"], "approval");
    // Its Node isn't in: the server opens the window by itself (no admin call).
    let until_site = |what: &'static str, pred: fn(&Value) -> bool| async move {
        let t = Instant::now();
        loop {
            let s = get_json(addr, "/api/v1/site").await;
            if pred(&s) {
                return s;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "{what}: {s}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let site = until_site("the server opens the window", |s| s["pairingOpen"] == true).await;
    let ds = site["discoveryPort"].as_u64().unwrap() as u16;
    // A stranger asking meanwhile waits for an admin.
    let stranger = machine(&fx, ds, "STRANGER");
    until(&stranger, "the stranger asks", |s| {
        matches!(s, TrustState::Pending { .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(
        matches!(stranger.state(), TrustState::Pending { .. }),
        "{:?}",
        stranger.state()
    );
    // The server's own Node asks: in without an admin.
    let own = machine(&fx, ds, "SITE-NODE");
    assert_eq!(own.fingerprint(), own_fp);
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    // The stranger still waits for an admin: the server doesn't close the window on it
    // (closing would cancel its request).
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        matches!(stranger.state(), TrustState::Pending { .. }),
        "{:?}",
        stranger.state()
    );
    assert_eq!(get_json(addr, "/api/v1/site").await["pairingOpen"], true);
    let reqs = get_json(addr, "/api/v1/site/join-requests").await;
    let waiting = reqs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["fingerprint"] == stranger.fingerprint().as_str())
        .unwrap_or_else(|| panic!("the stranger's request waits: {reqs}"));
    // The admin denies it: nobody else waits, so the server closes its window.
    let id = waiting["id"].as_u64().unwrap();
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/site/join-requests/{id}/deny"),
            None,
            None,
        )
        .await,
        204,
        "deny the stranger",
    );
    until_site("the window closes", |s| s["pairingOpen"] == false).await;
    assert!(
        !matches!(stranger.state(), TrustState::Enrolled { .. }),
        "{:?}",
        stranger.state()
    );
    let devices = get_json(addr, "/api/v1/site/devices").await;
    let fps: Vec<&str> = devices
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["fingerprint"].as_str())
        .collect();
    assert!(fps.contains(&own_fp.as_str()), "{devices}");
    assert!(!fps.contains(&stranger.fingerprint().as_str()), "{devices}");
    // The audit: the window opened and closed by the server, for its Node. The close's entry
    // is written just after `pairingOpen` turns false: polled for, with a deadline.
    let ours = |audit: &Value, action: &str| {
        audit.as_array().unwrap().iter().any(|e| {
            e["action"] == action
                && e["ok"] == true
                && e["client"] == "server machine"
                && e["detail"]["fingerprint"] == own_fp.as_str()
        })
    };
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let audit = get_json(addr, "/api/v1/site/audit?n=200").await;
        if ours(&audit, "own_node/window_open") && ours(&audit, "own_node/window_close") {
            break;
        }
        assert!(
            Instant::now() < until,
            "the window's opening and closing audited: {audit}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // It stays closed: the Node is in, so the server doesn't open it again.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(get_json(addr, "/api/v1/site").await["pairingOpen"], false);
    drop(server);
}

/// [`OwnNode`] that keeps the join codes the server hands it (`join_own_site`), for the test to
/// type into the machine standing in for the Node.
#[derive(Debug)]
struct CodeNode(OwnNode, Arc<Mutex<Vec<String>>>);

impl vesper_server::mosaic::Nodes for CodeNode {
    fn own(&self) -> Option<String> {
        self.0.own()
    }
    fn source_name(&self, name: &str) -> String {
        self.0.source_name(name)
    }
    fn apply(
        &self,
        site: &vesper_server::site::Site,
        machine: &str,
        settings: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        self.0.apply(site, machine, settings)
    }
    fn report(
        &self,
        site: &vesper_server::site::Site,
        machine: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        self.0.report(site, machine)
    }
    fn join_own_site(&self, _site: &vesper_server::site::Site, code: &str) -> Result<(), String> {
        self.1.lock().unwrap().push(code.to_string());
        Ok(())
    }
}

/// On a site whose join mode needs a code (code and approval), the site's server gives its own
/// Node a join code (never shown as the site's code, never to anyone else) and approves the
/// Node's request that follows, without an admin and without opening the approval window or
/// changing the join mode; a stranger asking meanwhile stays out. Audited as the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_gives_its_own_node_a_code_on_a_code_site() {
    let fx = fixture("site-mosaic-own-code");
    let own_fp = probe_fingerprint(&fx, "SITE-NODE");
    let codes = Arc::new(Mutex::new(Vec::new()));
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(CodeNode(OwnNode(own_fp.clone()), codes.clone()))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "code_and_approval", "access": "open"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "join mode")["joinMode"], "code_and_approval");
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let stranger = machine(&fx, ds, "STRANGER");
    // The server hands its Node a code by itself (no admin call).
    let t = Instant::now();
    let code = loop {
        if let Some(c) = codes.lock().unwrap().first().cloned() {
            break c;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "a code for the Node");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(
        call(addr, "GET", "/api/v1/site/join-code", None, None)
            .await
            .status,
        404,
        "never shown as the site code"
    );
    let own = machine(&fx, ds, "SITE-NODE");
    assert_eq!(own.fingerprint(), own_fp);
    own.join_with_code(&code).unwrap();
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(codes.lock().unwrap().len(), 1, "one code");
    assert!(!matches!(stranger.state(), TrustState::Enrolled { .. }));
    let st = get_json(addr, "/api/v1/site").await;
    assert_eq!(st["joinMode"], "code_and_approval", "{st}");
    assert_eq!(st["pairingOpen"], false, "{st}");
    let devices = get_json(addr, "/api/v1/site/devices").await;
    let fps: Vec<&str> = devices
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["fingerprint"].as_str())
        .collect();
    assert!(fps.contains(&own_fp.as_str()), "{devices}");
    assert!(!fps.contains(&stranger.fingerprint().as_str()), "{devices}");
    let audit = get_json(addr, "/api/v1/site/audit?n=200").await;
    let entries = audit.as_array().unwrap();
    assert!(
        entries.iter().any(|e| e["action"] == "own_node/join_code"
            && e["ok"] == true
            && e["client"] == "server machine"
            && e["detail"]["fingerprint"] == own_fp.as_str()),
        "{audit}"
    );
    // A window the server opened before the join mode was set is from before the code
    // (newest first).
    let code_at = entries
        .iter()
        .position(|e| e["action"] == "own_node/join_code")
        .unwrap();
    assert!(
        !entries[..code_at]
            .iter()
            .any(|e| e["action"] == "own_node/window_open"),
        "{audit}"
    );
    drop(server);
}

/// The server's own Node removed in Vesper Site Manager ▸ Devices: the server hands it a new code by itself
/// (no admin call; on the real hosted Node `join_own_site` first forgets the revoked
/// membership it still remembers, `mosaic::forget_revoked`). The Site Manager refuses a
/// removed machine until an admin allows it again (Vesper Site Manager ▸ Devices ▸ Allow), and the server
/// doesn't undo the admin's removal: once allowed, the Node gets in with the server's code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_lets_its_own_node_in_again_after_it_was_removed() {
    let fx = fixture("site-mosaic-own-removed");
    let own_fp = probe_fingerprint(&fx, "SITE-NODE");
    let codes = Arc::new(Mutex::new(Vec::new()));
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig {
            // A code lives long enough for a loaded machine; a new one soon after the removal.
            own_node_window: Duration::from_secs(60),
            own_node_reopen: Duration::from_millis(1500),
            ..SiteConfig::loopback()
        },
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(CodeNode(OwnNode(own_fp.clone()), codes.clone()))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "code_and_approval", "access": "open"})),
    )
    .await;
    ok(&r, 200, "join mode");
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let nth_code = |n: usize| {
        let codes = codes.clone();
        async move {
            let t = Instant::now();
            loop {
                if let Some(c) = codes.lock().unwrap().get(n).cloned() {
                    break c;
                }
                assert!(
                    t.elapsed() < Duration::from_secs(20),
                    "code {n} for the Node"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    let own = machine(&fx, ds, "SITE-NODE");
    own.join_with_code(&nth_code(0).await).unwrap();
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    // Removed in Vesper Site Manager ▸ Devices.
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/devices/{own_fp}"),
            None,
            None,
        )
        .await,
        204,
        "remove the server's own Node",
    );
    until(&own, "its own Node is revoked", |s| {
        matches!(s, TrustState::Revoked)
    })
    .await;
    // A new code by itself; the Node is in again with it once an admin allows it.
    let again = nth_code(1).await;
    ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/site/devices/{own_fp}/allow"),
            None,
            None,
        )
        .await,
        204,
        "allow again",
    );
    own.join_with_code(&again).unwrap();
    until(&own, "its own Node is in again", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let d = get_json(addr, &format!("/api/v1/site/devices/{own_fp}")).await;
    assert_ne!(d["health"], "removed", "{d}");
    drop(server);
}

/// [`CodeNode`] that also counts the server's asks to switch its own Node back to this site
/// ([`Nodes::own_site_back`](vesper_server::mosaic::Nodes::own_site_back)).
#[derive(Debug)]
struct BackNode(CodeNode, Arc<std::sync::atomic::AtomicUsize>);

impl vesper_server::mosaic::Nodes for BackNode {
    fn own(&self) -> Option<String> {
        self.0.own()
    }
    fn source_name(&self, name: &str) -> String {
        self.0.source_name(name)
    }
    fn apply(
        &self,
        site: &vesper_server::site::Site,
        machine: &str,
        settings: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        self.0.apply(site, machine, settings)
    }
    fn report(
        &self,
        site: &vesper_server::site::Site,
        machine: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        self.0.report(site, machine)
    }
    fn join_own_site(&self, site: &vesper_server::site::Site, code: &str) -> Result<(), String> {
        self.0.join_own_site(site, code)
    }
    fn own_site_back(&self, _site: &vesper_server::site::Site) {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The server asks to switch its own Node back to this site only while the site lists the Node
/// as a device: not while it is out (then it gets a code), but once it is in (a Node active in
/// another site it remembers is still a device here, and the join path never ran for it:
/// R12 B1-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_switches_its_own_node_back_only_while_it_is_a_device() {
    use std::sync::atomic::Ordering;
    let fx = fixture("site-mosaic-own-back");
    let own_fp = probe_fingerprint(&fx, "SITE-NODE");
    let codes = Arc::new(Mutex::new(Vec::new()));
    let backs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(BackNode(
            CodeNode(OwnNode(own_fp.clone()), codes.clone()),
            backs.clone(),
        ))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "code_and_approval", "access": "open"})),
    )
    .await;
    ok(&r, 200, "join mode");
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let t = Instant::now();
    let code = loop {
        if let Some(c) = codes.lock().unwrap().first().cloned() {
            break c;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "a code for the Node");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // Not a device yet: a code, no switch back.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(backs.load(Ordering::SeqCst), 0, "not a device yet");
    let own = machine(&fx, ds, "SITE-NODE");
    own.join_with_code(&code).unwrap();
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let t = Instant::now();
    while backs.load(Ordering::SeqCst) == 0 {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the server asks to switch its Node back once it is a device"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(codes.lock().unwrap().len(), 1, "one code");
    drop(server);
}

/// The probe's fingerprint for machine `name` (its Node made once and dropped).
fn probe_fingerprint(fx: &Fixture, name: &str) -> String {
    std::fs::create_dir_all(fx.dir.join("machines")).unwrap();
    let probe = machine(fx, 1, name);
    let fp = probe.fingerprint();
    drop(probe);
    fp
}

/// `GET /api/v1/site` until `pred` holds (20 s at most).
async fn until_site_status(
    addr: std::net::SocketAddr,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let t = Instant::now();
    loop {
        let s = get_json(addr, "/api/v1/site").await;
        if pred(&s) {
            return s;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "{what}: {s}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The server's own-Node window ran out without its Node: a window opened later by someone else
/// (here straight on the site's authority, as IDN's own admin panel would) isn't the server's,
/// so the server leaves it open when its Node then gets in (R10 B2-3).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_never_closes_a_window_it_did_not_open() {
    let fx = fixture("site-mosaic-own-window-stale");
    let own_fp = probe_fingerprint(&fx, "SITE-NODE");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig {
            // IDN's shortest window.
            own_node_window: Duration::from_secs(10),
            own_node_reopen: Duration::from_secs(600),
            ..SiteConfig::loopback()
        },
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(OwnNode(own_fp.clone()))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    // The approval window is the server's way in only where codes aren't taken.
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "approval", "access": "open"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "join mode")["joinMode"], "approval");
    let site = until_site_status(addr, "the server opens its window", |s| {
        s["pairingOpen"] == true
    })
    .await;
    let ds = site["discoveryPort"].as_u64().unwrap() as u16;
    until_site_status(addr, "its window runs out", |s| s["pairingOpen"] == false).await;
    // Someone else opens a window, not through Vesper's API.
    server
        .shared
        .site
        .handle()
        .expect("the Site Manager runs")
        .authority()
        .open_pairing(Duration::from_secs(120));
    until_site_status(addr, "the other window is seen", |s| {
        s["pairingOpen"] == true
    })
    .await;
    let own = machine(&fx, ds, "SITE-NODE");
    assert_eq!(own.fingerprint(), own_fp);
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(get_json(addr, "/api/v1/site").await["pairingOpen"], true);
    let audit = get_json(addr, "/api/v1/site/audit?n=200").await;
    assert!(
        !audit
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "own_node/window_close"),
        "{audit}"
    );
    drop(server);
}

/// A Node that never asks (it belongs to another site, or the join mode needs a code): the
/// server opens its window a few times, then stops and says why in `idnNode.admissionProblem`,
/// until the Node gets in another way (R10 X1-3).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_site_server_stops_opening_windows_for_a_node_that_never_asks() {
    let fx = fixture("site-mosaic-own-window-tries");
    let own_fp = probe_fingerprint(&fx, "SITE-NODE");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig {
            own_node_window: Duration::from_secs(10),
            own_node_reopen: Duration::from_millis(1500),
            ..SiteConfig::loopback()
        },
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(Arc::new(OwnNode(own_fp.clone()))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    // The approval window is the server's way in only where codes aren't taken.
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/settings",
        None,
        Some(json!({"enabled": true, "joinMode": "approval", "access": "open"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "join mode")["joinMode"], "approval");
    // Each window the server opens, an admin closes (sooner than IDN's shortest window runs
    // out; the server counts it as one without its Node all the same).
    let t = Instant::now();
    let site = loop {
        let s = get_json(addr, "/api/v1/site").await;
        if s["idnNode"]["admissionProblem"].is_string() {
            break s;
        }
        if s["pairingOpen"] == true {
            ok(
                &call(addr, "DELETE", "/api/v1/site/pairing", None, None).await,
                204,
                "close window",
            );
        }
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the server gives up: {s}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let ds = site["discoveryPort"].as_u64().unwrap() as u16;
    let opened = || async move {
        let audit = get_json(addr, "/api/v1/site/audit?n=500").await;
        audit
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["action"] == "own_node/window_open")
            .count()
    };
    assert_eq!(opened().await, 3);
    // No more windows.
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(opened().await, 3);
    assert_eq!(get_json(addr, "/api/v1/site").await["pairingOpen"], false);
    // An admin opens the window and the Node asks: in, and the problem is gone.
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/pairing",
            None,
            Some(json!({"seconds": 120})),
        )
        .await,
        204,
        "open window",
    );
    let own = machine(&fx, ds, "SITE-NODE");
    until(&own, "its own Node is approved", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    until_site_status(addr, "the problem clears", |s| {
        s["idnNode"].get("admissionProblem").is_none()
    })
    .await;
    drop(server);
}

/// Oriel's box panel shows a Vesper Mosaic Display box's diagnostics: the site's server fetches
/// them from the box on demand with a token the box takes (plan §8, D8); a box it doesn't know
/// is `404`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vesper_boxs_diagnostics_are_fetched_on_demand() {
    let fx = fixture("site-mosaic-box-diag");
    let nodes = Arc::new(FakeNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "LOBBY joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    until_state(addr, "listed", |s| s["boxes"][0]["machine"] == fp.as_str()).await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    ok(
        &call(
            addr,
            "PUT",
            &box_path,
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    until_state(addr, "read", |s| s["boxes"][0]["reachable"] == true).await;

    let before = fb.lock().unwrap().accepted.len();
    let r = ok(
        &call(addr, "GET", &format!("{box_path}/diagnostics"), None, None).await,
        200,
        "diagnostics",
    );
    assert_eq!(r["product"], "vesper-mosaic-display", "{r}");
    assert_eq!(r["idnPending"], true, "{r}");
    let sec = &r["sections"][0];
    assert_eq!(sec["id"], "displayBox", "{r}");
    assert_eq!(sec["mark"], "warn", "{r}");
    assert_eq!(sec["checks"][0]["id"], "screen.1", "problems first: {r}");
    assert_eq!(sec["checks"][0]["hint"], "Check the source.", "{r}");
    {
        let f = fb.lock().unwrap();
        assert!(
            f.accepted.len() > before,
            "asked with a token the box takes"
        );
        assert!(f.refused.is_empty(), "{:?}", f.refused);
    }

    let r = call(
        addr,
        "GET",
        "/api/v1/mosaic/boxes/no-such-box/diagnostics",
        None,
        None,
    )
    .await;
    assert_eq!(r.status, 404, "{:?}", r.body);
    drop(lobby);
    drop(server);
}

/// S1: Oriel's screen panel lists a Vesper box's sound cards for a screen's sound: the box's
/// capabilities are in the state (Oriel shows the Sound row only with `audio`), and the site's
/// server fetches the cards from the box with a token it takes; a box without `audio` is `409`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vesper_boxs_sound_cards_are_fetched_on_demand() {
    let fx = fixture("site-mosaic-box-sound");
    let nodes = Arc::new(FakeNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "LOBBY joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    until_state(addr, "listed", |s| s["boxes"][0]["machine"] == fp.as_str()).await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    ok(
        &call(
            addr,
            "PUT",
            &box_path,
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    let st = until_state(addr, "read", |s| s["boxes"][0]["reachable"] == true).await;
    assert!(
        st["boxes"][0].get("capabilities").is_none(),
        "none said: {}",
        st["boxes"][0]
    );
    let devices = format!("{box_path}/sound/devices");
    let r = call(addr, "GET", &devices, None, None).await;
    assert_eq!(r.status, 409, "no sound on this version: {:?}", r.body);

    fb.lock().unwrap().capabilities = vec!["audio", "media"];
    until_state(addr, "audio said", |s| {
        s["boxes"][0]["capabilities"] == json!(["audio", "media"])
    })
    .await;
    let before = fb.lock().unwrap().accepted.len();
    let r = ok(&call(addr, "GET", &devices, None, None).await, 200, "cards");
    assert_eq!(
        r,
        json!({"devices": [
            {"id": "hw:CARD=HDMI,DEV=3", "name": "Example HDMI (device 3)", "channels": 2,
             "default": true},
            {"id": "hw:CARD=HDMI,DEV=7", "name": "Example HDMI (device 7)", "channels": 8},
        ]})
    );
    {
        let f = fb.lock().unwrap();
        assert!(
            f.accepted.len() > before,
            "asked with a token the box takes"
        );
        assert!(f.refused.is_empty(), "{:?}", f.refused);
    }
    let r = call(
        addr,
        "GET",
        "/api/v1/mosaic/boxes/no-such-box/sound/devices",
        None,
        None,
    )
    .await;
    assert_eq!(r.status, 404, "{:?}", r.body);
    drop(lobby);
    drop(server);
}

/// D9: a box screen showing a signage channel gets the channel's playlist as stills at its
/// size; the same set isn't sent again, a changed playlist is (only the new still), and a
/// screen switched off has its slideshow taken off. Needs the GPU (the stills are rendered).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signage_screen_gets_its_fallback_slideshow() {
    let fx = fixture("site-mosaic-slideshow");
    let nodes = Arc::new(FakeNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;

    // A signage channel playing two announcements.
    let playlist = ok(
        &call(
            addr,
            "POST",
            "/api/v1/signage/playlists",
            None,
            Some(json!({"name": "Welcome", "items": [
                {"content": {"kind": "text", "title": "Welcome", "body": "Coffee in the hall"},
                 "duration": 8},
                {"content": {"kind": "text", "title": "Choir", "body": "Thursday at seven"},
                 "duration": 5}
            ]})),
        )
        .await,
        201,
        "playlist",
    );
    let ch = ok(
        &call(
            addr,
            "POST",
            "/api/v1/signage/channels",
            None,
            Some(json!({"name": "Lobby", "defaultPlaylist": playlist["id"]})),
        )
        .await,
        201,
        "channel",
    );
    let source = ch["source"].as_str().unwrap().to_string();
    assert!(source.ends_with("(Lobby)"), "{ch}");

    // A Vesper box that keeps slideshows, reached at the fake's address.
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "LOBBY joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    fb.lock().unwrap().capabilities = vec!["slideshow"];
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    until_state(addr, "listed", |s| s["boxes"][0]["machine"] == fp.as_str()).await;
    ok(
        &call(
            addr,
            "PUT",
            &box_path,
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    until_state(addr, "read", |s| s["boxes"][0]["reachable"] == true).await;

    // Its screen shows the channel's output: the two stills, at the screen's size.
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/1/feed"),
            None,
            Some(json!({"kind": "source", "source": source})),
        )
        .await,
        200,
        "feed",
    );
    until_box(&fb, "the slideshow put", |f| {
        f.slideshows.get(&1).is_some_and(|s| s.items.len() == 2)
    })
    .await;
    let (first, puts) = {
        let f = fb.lock().unwrap();
        let s = f.slideshows[&1].clone();
        assert_eq!(
            s.items.iter().map(|i| i.duration_ms).collect::<Vec<_>>(),
            vec![8000, 5000]
        );
        for i in &s.items {
            let img = image::load_from_memory(&f.stills[&i.sha256]).unwrap();
            assert_eq!((img.width(), img.height()), (1920, 1080));
        }
        assert_ne!(s.items[0].sha256, s.items[1].sha256);
        (s, f.still_puts)
    };
    assert_eq!(puts, 2);
    let st = until_state(addr, "the slideshow listed", |s| {
        s["boxes"][0]["screens"][0]["slideshow"]["images"] == 2
    })
    .await;
    let ss = &st["boxes"][0]["screens"][0]["slideshow"];
    assert_eq!(ss["on"], true, "{ss}");
    assert_eq!(ss["mark"], true, "the offline mark on by default: {ss}");
    assert!(!first.no_mark);
    assert_eq!(ss["supported"], true, "{ss}");
    assert_eq!(ss["channel"], "Lobby", "{ss}");
    assert!(ss["problem"].is_null(), "{ss}");

    // The same set isn't sent again.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    {
        let f = fb.lock().unwrap();
        assert_eq!(fake_box_posts_of(&f, "slideshow"), 1, "{:?}", f.posts);
        assert_eq!(f.still_puts, 2);
    }

    // R11 B2-1: the display unplugged (no mode): its set stays on the box, for when it is
    // back and the feed is lost.
    fb.lock().unwrap().unplugged = true;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    {
        let f = fb.lock().unwrap();
        assert_eq!(f.slideshows.get(&1), Some(&first), "kept while unplugged");
        assert_eq!(fake_box_posts_of(&f, "slideshow"), 1, "{:?}", f.posts);
    }
    fb.lock().unwrap().unplugged = false;
    // Plugged in again: the same set, not sent again (rounds pass, the PNGs are let go).
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(fake_box_posts_of(&fb.lock().unwrap(), "slideshow"), 1);

    // R11 B2-2: the PNGs aren't kept once the box has them; a box that loses its stills
    // gets the set again (rendered again).
    {
        let mut f = fb.lock().unwrap();
        f.stills.clear();
        f.slideshows.clear();
    }
    until_box(&fb, "the set put again", |f| {
        f.slideshows.get(&1).is_some_and(|s| s.items.len() == 2)
    })
    .await;
    {
        let f = fb.lock().unwrap();
        assert_eq!(f.slideshows[&1], first, "the same set");
        assert_eq!(f.still_puts, 4, "both stills put again");
        assert_eq!(f.stills.len(), 2);
    }

    // A changed playlist is: only the new still goes.
    let mut items = playlist["items"].as_array().unwrap().clone();
    items.push(
        json!({"content": {"kind": "text", "title": "Lunch", "body": "After the service"},
                      "duration": 6}),
    );
    ok(
        &call(
            addr,
            "PUT",
            &format!(
                "/api/v1/signage/playlists/{}",
                playlist["id"].as_str().unwrap()
            ),
            None,
            Some(json!({"name": "Welcome", "items": items})),
        )
        .await,
        200,
        "playlist changed",
    );
    until_box(&fb, "the new set", |f| {
        f.slideshows.get(&1).is_some_and(|s| s.items.len() == 3)
    })
    .await;
    {
        let f = fb.lock().unwrap();
        let s = &f.slideshows[&1];
        assert_ne!(s.hash, first.hash);
        assert_eq!(s.items[..2], first.items[..], "the same stills kept");
        assert_eq!(f.still_puts, 5, "only the new still was put");
    }

    // O1: the "offline" mark switched off: the same set again with `noMark`, no still put.
    let posts = fake_box_posts_of(&fb.lock().unwrap(), "slideshow");
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/1/slideshow"),
            None,
            Some(json!({"on": true, "mark": false})),
        )
        .await,
        200,
        "mark off",
    );
    until_box(&fb, "the set without the mark", |f| {
        f.slideshows.get(&1).is_some_and(|s| s.no_mark)
    })
    .await;
    {
        let f = fb.lock().unwrap();
        assert_eq!(f.slideshows[&1].items.len(), 3);
        assert_eq!(f.still_puts, 5, "its stills are on the box");
        assert_eq!(fake_box_posts_of(&f, "slideshow"), posts + 1);
    }
    until_state(addr, "the mark off listed", |s| {
        s["boxes"][0]["screens"][0]["slideshow"]["mark"] == false
    })
    .await;
    // Not sent again while the same.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(
        fake_box_posts_of(&fb.lock().unwrap(), "slideshow"),
        posts + 1
    );

    // Switched off (`mark` absent: kept off): taken off the box.
    ok(
        &call(
            addr,
            "PUT",
            &format!("{box_path}/screens/1/slideshow"),
            None,
            Some(json!({"on": false})),
        )
        .await,
        200,
        "off",
    );
    until_box(&fb, "the slideshow taken off", |f| f.slideshows.is_empty()).await;
    let st = until_state(addr, "off listed", |s| {
        s["boxes"][0]["screens"][0]["slideshow"]["on"] == false
    })
    .await;
    assert_eq!(st["boxes"][0]["screens"][0]["slideshow"]["images"], 0);
    assert_eq!(st["boxes"][0]["screens"][0]["slideshow"]["mark"], false);
    drop(lobby);
    drop(server);
}

fn fake_box_posts_of(f: &FakeBox, cmd: &str) -> usize {
    f.posts.iter().filter(|(c, _)| c == cmd).count()
}

// D5: a wall across two Vesper Mosaic Display boxes: each box's screen gets its tile (the
// wall's geometry, its own row and column, the wall's sync group) and the wall's feed, only
// once the box says it can do walls; the boxes' sync figures make the wall's state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wall_drives_two_vesper_boxes_and_reads_their_sync() {
    let fx = fixture("site-mosaic-vesper-wall");
    let nodes = Arc::new(FakeNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let mut boxes = Vec::new();
    for (name, id, caps) in [
        ("WALL-LEFT", "machine-left", vec!["walls", "sync"]),
        // An older box: no walls yet.
        ("WALL-RIGHT", "machine-right", vec![]),
    ] {
        let code = ok(
            &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
            201,
            "code",
        );
        let m = machine(&fx, ds, name);
        m.join_with_code(code["code"].as_str().unwrap()).unwrap();
        until(&m, "joins", |s| matches!(s, TrustState::Enrolled { .. })).await;
        let fp = m.fingerprint();
        let (fb, box_addr) = fake_box(&m, addr, &fx.dir).await;
        {
            let mut f = fb.lock().unwrap();
            f.machine = id.into();
            f.capabilities = caps;
        }
        launcher_reports(addr, id, &fp, box_addr.port()).await;
        until_state(addr, "listed", |s| {
            s["boxes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["machine"] == fp.as_str())
        })
        .await;
        ok(
            &call(
                addr,
                "PUT",
                &format!("/api/v1/mosaic/boxes/{fp}"),
                None,
                Some(json!({"address": format!("http://{box_addr}")})),
            )
            .await,
            200,
            "address",
        );
        boxes.push((m, fp, fb));
    }
    let (left, right) = (boxes[0].2.clone(), boxes[1].2.clone());
    let (lfp, rfp) = (boxes[0].1.clone(), boxes[1].1.clone());
    until_state(addr, "both read", |s| {
        s["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["reachable"] == true)
            .count()
            == 2
    })
    .await;

    // A 1×2 wall over both boxes, with bezels.
    let wall = json!({
        "name": "Front", "rows": 1, "columns": 2, "bezelMm": [12.0, 0.0],
        "screenMm": [1210.0, 680.0],
        "feed": {"kind": "source", "source": "BOOTH (Program)"},
        "cells": [
            {"row": 0, "column": 0, "machine": lfp, "screen": 1},
            {"row": 0, "column": 1, "machine": rfp, "screen": 1},
        ],
    });
    let r = call(addr, "POST", "/api/v1/mosaic/walls", None, Some(wall)).await;
    assert!(
        r.status == 201 || r.status == 503,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    // The box that does walls: its tile and the wall's feed.
    until_box(&left, "the left tile", |f| {
        f.settings["tile"]["column"] == 0 && f.feed.as_deref() == Some("BOOTH (Program)")
    })
    .await;
    let tile = left.lock().unwrap().settings["tile"].clone();
    assert_eq!(tile["rows"], 1, "{tile}");
    assert_eq!(tile["columns"], 2, "{tile}");
    assert_eq!(tile["row"], 0, "{tile}");
    assert_eq!(tile["bezelMm"], json!([12.0, 0.0]), "{tile}");
    assert_eq!(tile["screenMm"], json!([1210.0, 680.0]), "{tile}");
    assert_eq!(tile["group"], "wall:Front", "{tile}");
    // The older one isn't sent a tile: "update this box".
    let st = until_state(addr, "update the right box", |s| {
        s["boxes"].as_array().unwrap().iter().any(|b| {
            b["machine"] == rfp.as_str()
                && b["updateNeeded"]
                    .as_str()
                    .is_some_and(|u| u.contains("video walls"))
        })
    })
    .await;
    assert!(
        fake_box_posts(&right, "settings")
            .iter()
            .all(|p| p.get("tile").is_none()),
        "{st}"
    );
    // Updated, it gets its tile on the next round.
    right.lock().unwrap().capabilities = vec!["walls", "sync"];
    until_box(&right, "the right tile", |f| {
        f.settings["tile"]["column"] == 1 && f.settings["tile"]["group"] == "wall:Front"
    })
    .await;
    until_box(&right, "the right feed", |f| {
        f.feed.as_deref() == Some("BOOTH (Program)")
    })
    .await;

    // Neither reports sync yet: showing, not in step.
    let st = until_state(addr, "showing", |s| s["walls"][0]["status"] == "showing").await;
    assert_eq!(st["walls"][0]["synced"], false, "{}", st["walls"][0]);
    // Both in the wall's group: in step, the larger delay.
    let sync = |delay: f64, late: u64| {
        json!({"group": "wall:Front", "mode": "auto", "delayMs": delay, "late": late,
               "lateRecently": 0})
    };
    left.lock().unwrap().sync = Some(sync(48.0, 0));
    right.lock().unwrap().sync = Some(sync(52.0, 0));
    let st = until_state(addr, "in step", |s| s["walls"][0]["synced"] == true).await;
    let w = &st["walls"][0];
    assert_eq!(w["delayMs"], 52.0, "{w}");
    assert_eq!(w["lateRecently"], 0, "{w}");
    let screen_sync = st["boxes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["machine"] == lfp.as_str())
        .unwrap()["screens"][0]["sync"]
        .clone();
    assert_eq!(screen_sync["group"], "wall:Front", "{screen_sync}");
    assert_eq!(screen_sync["mode"], "auto", "{screen_sync}");
    // The right box shows pictures late: out of step until it stops.
    right.lock().unwrap().sync = Some(sync(52.0, 4));
    let st = until_state(addr, "late pictures", |s| {
        s["walls"][0]["lateRecently"]
            .as_u64()
            .is_some_and(|n| n > 0)
    })
    .await;
    assert_eq!(st["walls"][0]["synced"], false);
    assert!(
        st["walls"][0]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("late")),
        "{}",
        st["walls"][0]
    );
    until_state(addr, "in step again", |s| s["walls"][0]["synced"] == true).await;
    // A tile in another group is out of step.
    left.lock().unwrap().sync = Some(json!({"group": "wall:Side", "mode": "auto",
        "delayMs": 48.0, "late": 0, "lateRecently": 0}));
    let st = until_state(addr, "another group", |s| {
        s["walls"][0]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("another sync group"))
    })
    .await;
    assert_eq!(st["walls"][0]["synced"], false);

    // The wall goes: both tiles are taken away.
    let id = st["walls"][0]["id"].as_str().unwrap().to_string();
    let r = call(
        addr,
        "DELETE",
        &format!("/api/v1/mosaic/walls/{id}"),
        None,
        None,
    )
    .await;
    assert!(r.status == 204 || r.status == 503, "{:?}", r.body);
    for f in [&left, &right] {
        until_box(f, "the tile taken away", |f| {
            f.settings.get("tile").is_none()
        })
        .await;
    }
    drop(server);
}

/// Display power (D10): a Vesper box's screens off and on by hand (until the next scheduled
/// change), HDMI-CEC per screen, and a weekly schedule the poll keeps the box to; a box whose
/// version can't is refused with "update this box".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vesper_boxs_displays_follow_power_commands_and_the_schedule() {
    let fx = fixture("site-mosaic-box-power");
    let nodes = Arc::new(FakeNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(nodes),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "LOBBY joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    until_state(addr, "listed", |s| s["boxes"][0]["machine"] == fp.as_str()).await;
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    ok(
        &call(
            addr,
            "PUT",
            &box_path,
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    let s = until_state(addr, "read", |s| s["boxes"][0]["reachable"] == true).await;
    // A version without power: listed as such, and refused with "update this box".
    assert_eq!(s["boxes"][0]["power"]["supported"], false, "{s}");
    let r = call(
        addr,
        "POST",
        &format!("{box_path}/power"),
        None,
        Some(json!({"on": false})),
    )
    .await;
    assert_eq!(r.status, 409, "{:?}", r.body);
    assert!(
        String::from_utf8_lossy(&r.body).contains("update this box"),
        "{:?}",
        r.body
    );

    // A box that switches displays: always on (no schedule), nothing sent.
    fb.lock().unwrap().capabilities = vec!["power", "cec"];
    let s = until_state(addr, "power read", |s| {
        s["boxes"][0]["screens"][0]["power"]["state"] == "on"
    })
    .await;
    let p = &s["boxes"][0]["power"];
    assert_eq!(
        (p["supported"].clone(), p["on"].clone()),
        (json!(true), json!(true)),
        "{s}"
    );
    assert_eq!(
        s["boxes"][0]["screens"][0]["power"]["cecPresent"], true,
        "{s}"
    );
    assert!(fake_box_posts(&fb, "power").is_empty());

    // Off by hand for the box: sent at once, and kept (no schedule: until changed).
    let s = ok(
        &call(
            addr,
            "POST",
            &format!("{box_path}/power"),
            None,
            Some(json!({"on": false})),
        )
        .await,
        200,
        "box off",
    );
    assert_eq!(fake_box_posts(&fb, "power"), [json!({"on": false})]);
    assert_eq!(s["boxes"][0]["power"]["manual"], true, "{s}");
    assert_eq!(s["boxes"][0]["power"].get("manualUntil"), None, "{s}");
    until_state(addr, "standby", |s| {
        s["boxes"][0]["screens"][0]["power"]["state"] == "standby"
    })
    .await;

    // HDMI-CEC for screen 1 (with on): one command for the screen.
    let s = ok(
        &call(
            addr,
            "POST",
            &format!("{box_path}/screens/1/power"),
            None,
            Some(json!({"on": true, "cec": "auto"})),
        )
        .await,
        200,
        "screen on with CEC",
    );
    assert_eq!(
        fake_box_posts(&fb, "power").last().unwrap(),
        &json!({"screen": 1, "on": true, "cec": true})
    );
    let sp = &s["boxes"][0]["screens"][0]["power"];
    assert_eq!(
        (sp["on"].clone(), sp["manual"].clone(), sp["cec"].clone()),
        (json!(true), json!(true), json!(true)),
        "{s}"
    );
    let r = call(
        addr,
        "POST",
        &format!("{box_path}/power"),
        None,
        Some(json!({"cec": "auto"})),
    )
    .await;
    assert_eq!(r.status, 400, "CEC is per screen: {:?}", r.body);

    // A schedule for the group (this box): "every day 00:00 off" has the displays off now; the
    // manual commands end and the poll sends the box the schedule's.
    let r = call(
        addr,
        "PUT",
        "/api/v1/mosaic/power-schedule",
        None,
        Some(json!({"machines": [fp], "events": [{"days": [7], "minute": 0, "on": false}]})),
    )
    .await;
    assert_eq!(r.status, 400, "days are 0 to 6: {:?}", r.body);
    let s = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/mosaic/power-schedule",
            None,
            Some(json!({"machines": [fp], "events": [{"days": [], "minute": 0, "on": false}]})),
        )
        .await,
        200,
        "schedule",
    );
    let p = &s["boxes"][0]["power"];
    assert_eq!(p["schedule"][0]["minute"], 0, "{s}");
    assert_eq!(p["on"], false, "{s}");
    assert_eq!(p.get("manual"), None, "{s}");
    assert!(p["next"]["at"].as_str().is_some(), "{s}");
    // (The state read before the poll may still say standby from the box command: wait for
    // the poll's command itself.)
    let off = json!({"screen": 1, "on": false, "cec": true});
    let deadline = Instant::now() + Duration::from_secs(20);
    while fake_box_posts(&fb, "power").last() != Some(&off) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    until_state(addr, "the poll switches it off", |s| {
        s["boxes"][0]["screens"][0]["power"]["state"] == "standby"
    })
    .await;
    assert_eq!(
        fake_box_posts(&fb, "power").last().unwrap(),
        &json!({"screen": 1, "on": false, "cec": true}),
        "CEC stays as set"
    );

    // On by hand for the screen: until the next change (tomorrow's 00:00).
    let s = ok(
        &call(
            addr,
            "POST",
            &format!("{box_path}/screens/1/power"),
            None,
            Some(json!({"on": true})),
        )
        .await,
        200,
        "screen on",
    );
    assert_eq!(s["boxes"][0]["screens"][0]["power"]["manual"], true, "{s}");
    assert_eq!(
        s["boxes"][0]["power"]["on"], false,
        "the box stays off: {s}"
    );
    let n = fake_box_posts(&fb, "power").len();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        fake_box_posts(&fb, "power").len(),
        n,
        "the poll doesn't fight it"
    );

    // Kept in mosaic.json with the box.
    let kept = std::fs::read_to_string(fx.dir.join("machine").join("mosaic.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    let pw = &kept["boxes"][fp.as_str()]["power"];
    assert_eq!(pw["cec"], json!([1]), "{kept}");
    assert_eq!(pw["screens"]["1"]["on"], true, "{kept}");

    // TV control over HDMI-CEC (lane screens): a box before `tv` is asked to update, for the
    // TV and for a chosen CEC device.
    let tv_path = format!("{box_path}/screens/1/tv");
    let power_path = format!("{box_path}/screens/1/power");
    let r = call(addr, "POST", &tv_path, None, Some(json!({"power": "on"}))).await;
    assert_eq!(r.status, 409, "{:?}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("update this box"));
    let r = call(
        addr,
        "POST",
        &power_path,
        None,
        Some(json!({"cec": "/dev/cec1"})),
    )
    .await;
    assert_eq!(r.status, 409, "{:?}", String::from_utf8_lossy(&r.body));
    fb.lock().unwrap().capabilities = vec!["power", "cec", "tv", "walls"];
    until_state(addr, "tv read", |s| {
        s["boxes"][0]["capabilities"]
            .as_array()
            .is_some_and(|c| c.contains(&json!("tv")))
    })
    .await;
    // Asks that contradict, a setting that isn't one: refused here.
    let r = call(
        addr,
        "POST",
        &tv_path,
        None,
        Some(json!({"power": "standby", "input": true})),
    )
    .await;
    assert_eq!(r.status, 400, "{:?}", String::from_utf8_lossy(&r.body));
    let r = call(
        addr,
        "POST",
        &power_path,
        None,
        Some(json!({"cec": "/dev/sda"})),
    )
    .await;
    assert_eq!(r.status, 400, "{:?}", String::from_utf8_lossy(&r.body));
    // To this input: sent to the box as asked; the TV's state comes back with the screen.
    ok(
        &call(addr, "POST", &tv_path, None, Some(json!({"input": true}))).await,
        200,
        "TV to this input",
    );
    assert_eq!(
        fake_box_posts(&fb, "tv"),
        [json!({"screen": 1, "input": true})]
    );
    let s = until_state(addr, "the TV's state", |s| {
        s["boxes"][0]["screens"][0]["power"]["tv"]["asked"] == "input"
    })
    .await;
    let sp = &s["boxes"][0]["screens"][0]["power"];
    assert_eq!(sp["tv"]["power"], "on", "{s}");
    assert_eq!(sp["cecDevices"], json!(["/dev/cec0", "/dev/cec1"]), "{s}");
    assert_eq!(
        sp["tv"]["volume"],
        Value::Null,
        "a box before tvVolume: {s}"
    );

    // TV volume (IDN Beta69's `tv {volume?, steps?, mute?}`): a box before `tvVolume` is asked
    // to update; nothing sent.
    let r = call(addr, "POST", &tv_path, None, Some(json!({"volume": "up"}))).await;
    assert_eq!(r.status, 409, "{:?}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("TV volume"));
    let r = call(
        addr,
        "POST",
        &tv_path,
        None,
        Some(json!({"mute": "toggle"})),
    )
    .await;
    assert_eq!(r.status, 409, "{:?}", String::from_utf8_lossy(&r.body));
    assert_eq!(fake_box_posts(&fb, "tv").len(), 1, "nothing more sent");
    fb.lock().unwrap().capabilities = vec!["power", "cec", "tv", "tvVolume", "walls"];
    until_state(addr, "tvVolume read", |s| {
        s["boxes"][0]["capabilities"]
            .as_array()
            .is_some_and(|c| c.contains(&json!("tvVolume")))
    })
    .await;
    // The TV's volume and mute come back with the screen where it says them.
    let s = until_state(addr, "the TV's volume", |s| {
        s["boxes"][0]["screens"][0]["power"]["tv"]["volume"] == 35
    })
    .await;
    assert_eq!(s["boxes"][0]["screens"][0]["power"]["tv"]["muted"], false);
    // Asks the box would refuse are refused here, nothing sent.
    for bad in [
        json!({"volume": "up", "steps": 21}),
        json!({"volume": "up", "steps": 0}),
        json!({"steps": 3}),
        json!({"power": "standby", "volume": "down"}),
        json!({"power": "standby", "mute": true}),
        json!({"mute": "loud"}),
        json!({}),
    ] {
        let r = call(addr, "POST", &tv_path, None, Some(bad.clone())).await;
        assert_eq!(
            r.status,
            400,
            "{bad}: {:?}",
            String::from_utf8_lossy(&r.body)
        );
    }
    assert_eq!(fake_box_posts(&fb, "tv").len(), 1, "nothing more sent");
    // Up three, then the mute key: sent as asked; the state follows.
    ok(
        &call(
            addr,
            "POST",
            &tv_path,
            None,
            Some(json!({"volume": "up", "steps": 3})),
        )
        .await,
        200,
        "volume up",
    );
    ok(
        &call(
            addr,
            "POST",
            &tv_path,
            None,
            Some(json!({"mute": "toggle"})),
        )
        .await,
        200,
        "mute",
    );
    assert_eq!(
        fake_box_posts(&fb, "tv")[1..],
        [
            json!({"screen": 1, "volume": "up", "steps": 3}),
            json!({"screen": 1, "mute": "toggle"})
        ]
    );
    let s = until_state(addr, "the TV's new volume", |s| {
        s["boxes"][0]["screens"][0]["power"]["tv"]["muted"] == true
    })
    .await;
    assert_eq!(
        s["boxes"][0]["screens"][0]["power"]["tv"]["volume"], 38,
        "{s}"
    );
    // Audited as power is, with what was asked.
    let audit = get_json(addr, "/api/v1/site/audit?n=200").await;
    assert!(
        audit_has(&audit, "mosaic.tv", |e| e["ok"] == true
            && e["detail"]["volume"] == "up"
            && e["detail"]["steps"] == 3),
        "{audit}"
    );
    assert!(
        audit_has(&audit, "mosaic.tv", |e| e["ok"] == true
            && e["detail"]["mute"] == "toggle"),
        "{audit}"
    );
    // A chosen device: sent with the screen's power, reported, and kept.
    ok(
        &call(
            addr,
            "POST",
            &power_path,
            None,
            Some(json!({"cec": "/dev/cec1"})),
        )
        .await,
        200,
        "a chosen CEC device",
    );
    assert_eq!(
        fake_box_posts(&fb, "power").last().unwrap(),
        &json!({"screen": 1, "on": true, "cec": true, "cecDevice": "/dev/cec1"})
    );
    until_state(addr, "the chosen device", |s| {
        s["boxes"][0]["screens"][0]["power"]["cecSet"] == "/dev/cec1"
    })
    .await;
    let n = fake_box_posts(&fb, "power").len();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(fake_box_posts(&fb, "power").len(), n, "the poll agrees");
    let kept = std::fs::read_to_string(fx.dir.join("machine").join("mosaic.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    let pw = &kept["boxes"][fp.as_str()]["power"];
    assert_eq!(
        (pw["cec"].clone(), pw["cecDevice"].clone()),
        (json!([1]), json!({"1": "/dev/cec1"})),
        "{kept}"
    );
    // CEC off for the screen: its TV can't be asked.
    ok(
        &call(addr, "POST", &power_path, None, Some(json!({"cec": "off"}))).await,
        200,
        "CEC off",
    );
    let r = call(addr, "POST", &tv_path, None, Some(json!({"power": "on"}))).await;
    assert_eq!(r.status, 409, "{:?}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("HDMI-CEC is off"));
    let r = call(
        addr,
        "POST",
        &tv_path,
        None,
        Some(json!({"volume": "down"})),
    )
    .await;
    assert_eq!(r.status, 409, "{:?}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("HDMI-CEC is off"));
    assert_eq!(fake_box_posts(&fb, "tv").len(), 3, "nothing more sent");

    // Keep in step: the screen's group goes to the box as a 1×1 wall in `step:` and the name.
    let settings_path = format!("{box_path}/screens/1/settings");
    let r = call(
        addr,
        "PUT",
        &settings_path,
        None,
        Some(json!({"fit": "fit", "stepGroup": "x".repeat(49)})),
    )
    .await;
    assert_eq!(r.status, 400, "{:?}", String::from_utf8_lossy(&r.body));
    ok(
        &call(
            addr,
            "PUT",
            &settings_path,
            None,
            Some(json!({"fit": "fit", "stepGroup": " Front "})),
        )
        .await,
        200,
        "keep in step",
    );
    let p = fake_box_posts(&fb, "settings").last().unwrap().clone();
    assert_eq!(
        p["tile"],
        json!({"rows": 1, "columns": 1, "row": 0, "column": 0, "bezelMm": [0.0, 0.0],
               "group": "step:Front"}),
        "{p}"
    );
    let s = until_state(addr, "in step", |s| {
        s["boxes"][0]["screens"][0]["settings"]["tile"]["group"] == "step:Front"
    })
    .await;
    assert_eq!(
        s["boxes"][0]["screens"][0]["settings"]["stepGroup"], "Front",
        "{s}"
    );
    assert_eq!(
        s["boxes"][0]["screens"][0].get("wall"),
        None,
        "not a wall: {s}"
    );
    // Out of step again: the tile goes.
    ok(
        &call(
            addr,
            "PUT",
            &settings_path,
            None,
            Some(json!({"fit": "fit"})),
        )
        .await,
        200,
        "out of step",
    );
    let p = fake_box_posts(&fb, "settings").last().unwrap().clone();
    assert!(p["tile"].is_null(), "{p}");
    drop(lobby);
    drop(server);
}

/// Whether the site's link has machine `fp` on it, tagged as that device (blocking read).
async fn on_link(server: &RunningServer, fp: &str) -> Option<bool> {
    let site = server.shared.site.clone();
    let fp = fp.to_string();
    tokio::task::spawn_blocking(move || site.machine_on_link(&fp, None))
        .await
        .unwrap()
}

/// L3b (`docs/REMOTE-ACCESS-PLAN.md`): a display box of the site is handed an enrolment token
/// for the site's link (`POST link`), one per retry time however often it is read; a Node
/// that joins with it is on the link tagged `vesper-machine=<the box's fingerprint>`, no token
/// follows, and it may open the site's Codex there (`vesper.codex`, a `hello` answered);
/// removing the box from the site revokes that link machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_display_box_is_enrolled_on_the_sites_link_and_revoked_when_removed() {
    let fx = fixture("site-mosaic-link");
    let free_tcp = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let free_udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig {
            link_http: free_tcp,
            link_quic: free_udp,
            ..SiteConfig::loopback()
        },
        mosaic_poll: Duration::from_millis(200),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    // The fake keeps the token for the test, which joins with it itself.
    let (_m, fp, fake, _stop) = a_box_set_up(&fx, addr, ds, "FOYER", |fk| {
        fk.node.lock().unwrap().server = None;
    })
    .await;
    assert_eq!(
        on_link(&server, &fp).await,
        Some(false),
        "not on the link yet"
    );

    // The site's server hands the box a token for its Node; only one within the retry time,
    // though the box is read every 200 ms.
    until_fake(&fake, "a link token", |f| !f.links.is_empty()).await;
    let token = fake.lock().unwrap().links[0].clone();
    assert!(token.starts_with("IDNJ1-"), "{token}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        fake.lock().unwrap().links.len(),
        1,
        "one token per retry time"
    );
    assert!(
        fake.lock().unwrap().posts.iter().all(|(c, _)| c != "link"),
        "the token isn't a box command"
    );

    // The box's Node (here a Node the test hosts, as a box's would be) joins with it.
    let ra = get_json_auth(addr, "/api/v1/site/remote-access", None).await;
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;
    let token = vesper_link_client::lan_first(
        &token,
        &vesper_link_client::lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let state = fx.dir.join("box-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = vesper_link_client::node::LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the box's Node joins the site's link");
    let deadline = Instant::now() + Duration::from_secs(30);
    while on_link(&server, &fp).await != Some(true) {
        assert!(
            Instant::now() < deadline,
            "the box isn't on the link as itself"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    {
        let site = server.shared.site.clone();
        let f = fp.clone();
        let again = tokio::task::spawn_blocking(move || site.machine_link_token(&f, "FOYER", None))
            .await
            .unwrap();
        assert!(again.is_none(), "no token for a box on the link");
    }

    // Enrolled and listed isn't connected yet: the Node's own link says when it is.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let n = node.state();
        if n.connected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the box's Node isn't connected: {n:?}"
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    // Tagged, it may open the site's Codex over the link (served in-process): a `hello`.
    let mut s = node
        .open(protocol::LINK_CODEX_SERVICE)
        .await
        .expect("the site's Codex over the link");
    let hello = vesper_server::codex::link_stream::ask(&mut s, "vesper.codex.hello", b"{}")
        .await
        .expect("an answer");
    let idn_open_protocol::channel::Reply::Ok(body) = hello else {
        panic!("the Codex's hello over the link: {hello:?}");
    };
    let hello: Value = serde_json::from_slice(&body).unwrap();
    assert!(hello["codexId"].is_string(), "{hello}");

    // Removed from the site: its link machine is revoked.
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/devices/{fp}"),
            None,
            None,
        )
        .await,
        204,
        "remove the box",
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while on_link(&server, &fp).await != Some(false) {
        assert!(
            Instant::now() < deadline,
            "the removed box's link machine is still on"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
}

/// Bug run 2 (H2-1): a link token given on a Vesper box's word (its presence report named the
/// Node) is that box's alone. A box that names a display box's fingerprint gets a token, but
/// the machine that joins with it never stands for the display box: the display box isn't "on
/// the link" to this server, no call for it goes to that machine, and it still gets its own
/// token.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_on_another_boxs_word_never_stands_for_the_device() {
    let fx = fixture("site-mosaic-link-word");
    let (server, addr, ds) = link_test_server(&fx).await;
    // The display box keeps its token unused: it isn't on the link.
    let (_m, fp, fake, _stop) = a_box_set_up(&fx, addr, ds, "FOYER", |fk| {
        fk.node.lock().unwrap().server = None;
    })
    .await;
    assert_eq!(on_link(&server, &fp).await, Some(false));

    // Another box of the site names the display box as "its Node".
    let liar = "fp-another-vesper-box";
    let token = {
        let site = server.shared.site.clone();
        let f = fp.clone();
        tokio::task::spawn_blocking(move || site.machine_link_token(&f, "Chapel", Some(liar)))
            .await
            .unwrap()
            .expect("a token on the box's word")
    };
    let ra = get_json_auth(addr, "/api/v1/site/remote-access", None).await;
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;
    let token = vesper_link_client::lan_first(
        &token,
        &vesper_link_client::lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let state = fx.dir.join("liar-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = vesper_link_client::node::LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the other box's Node joins the site's link");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !node.state().connected {
        assert!(Instant::now() < deadline, "the Node isn't connected");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    // To the box that said so, its Node is on the link; to this server the display box isn't.
    let by_word = {
        let site = server.shared.site.clone();
        let f = fp.clone();
        tokio::task::spawn_blocking(move || site.machine_on_link(&f, Some(liar)))
            .await
            .unwrap()
    };
    assert_eq!(by_word, Some(true), "the box's own Node, to that box");
    assert_eq!(
        on_link(&server, &fp).await,
        Some(false),
        "a machine enrolled on another box's word isn't the display box"
    );
    // No call for the display box goes to that machine: it reads "not on the link", and the
    // display box is still handed its own token.
    let before = fake.lock().unwrap().links.len();
    let asked = {
        let site = server.shared.site.clone();
        let f = fp.clone();
        tokio::task::spawn_blocking(move || {
            site.ask_machine(
                &f,
                vesper_server::site::remote::MachineAsk {
                    service: protocol::LINK_MOSAIC_SERVICE,
                    class: vesper_idn_host::StreamClass::Normal,
                    request: b"GET /api/v1/box HTTP/1.1\r\nConnection: close\r\n\r\n",
                    whole: &|_| false,
                    max: 1 << 16,
                    within: Duration::from_secs(5),
                },
            )
        })
        .await
        .unwrap()
    };
    assert!(
        matches!(
            asked,
            Err(vesper_server::site::remote::MachineAskError::NotOnLink)
        ),
        "{asked:?}"
    );
    assert!(before >= 1, "the display box was handed its own token");
    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    drop(server);
}

/// A site's server for the link tests: managed Mosaic, read every 200 ms. The server, its
/// address and the site's discovery port.
async fn link_test_server(fx: &Fixture) -> (RunningServer, SocketAddr, u16) {
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    (server, addr, ds)
}

/// L3c (`docs/REMOTE-ACCESS-PLAN.md`): a display box's calls go over the site's link. Only its
/// link token comes straight to its address (`POST link`); its reads, a control call (a feed)
/// and a file (the logo, `PUT media/logo.png`) come through its Node's link service
/// `vesper.mosaic`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_display_boxs_calls_and_files_go_over_the_sites_link() {
    let fx = fixture("site-mosaic-over-link");
    let (server, addr, ds) = link_test_server(&fx).await;
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    let lobby = machine(&fx, ds, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let fp = lobby.fingerprint();
    let (fb, box_addr) = fake_box(&lobby, addr, &fx.dir).await;
    fb.lock().unwrap().capabilities = vec!["media"];
    launcher_reports(addr, "machine-lobby", &fp, box_addr.port()).await;
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp}"),
            None,
            Some(json!({"address": format!("http://{box_addr}")})),
        )
        .await,
        200,
        "address",
    );
    until_state(addr, "read over the link", |s| {
        s["boxes"][0]["reachable"] == true
    })
    .await;

    // A control call.
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/boxes/{fp}/screens/1/feed"),
            None,
            Some(json!({"kind": "source", "source": "STUDIO (Program)"})),
        )
        .await,
        200,
        "feed",
    );
    until_box(&fb, "its feed", |f| {
        f.feed.as_deref() == Some("STUDIO (Program)")
    })
    .await;
    // A file.
    let logo = png(64, 32, 200);
    assert_eq!(
        put_bytes(addr, "/api/v1/mosaic/logo", logo.clone()).await,
        200
    );
    until_box(&fb, "the logo put", |f| {
        f.media.get("logo.png") == Some(&logo)
    })
    .await;

    let heard = fb.lock().unwrap().heard.lock().unwrap().clone();
    let at_address: Vec<&str> = heard
        .iter()
        .filter(|(port, _)| *port == "address")
        .map(|(_, r)| r.as_str())
        .collect();
    assert!(!at_address.is_empty(), "its link token: {heard:?}");
    assert!(
        at_address
            .iter()
            .all(|r| *r == "POST /api/v1/link" || *r == "GET /api/v1/link"),
        "only the link token (and how its join went) at its address: {heard:?}"
    );
    assert_eq!(
        at_address
            .iter()
            .filter(|r| **r == "POST /api/v1/link")
            .count(),
        1,
        "a token the box took isn't sent again: {heard:?}"
    );
    for want in [
        "GET /api/v1/box",
        "GET /api/v1/state",
        "POST /api/v1/feed",
        "GET /api/v1/media",
        "PUT /api/v1/media/logo.png",
    ] {
        assert!(
            heard.iter().any(|(port, r)| *port == "link" && r == want),
            "{want} over the link: {heard:?}"
        );
    }
    assert!(
        !heard
            .iter()
            .any(|(port, r)| *port == "link" && r == "POST /api/v1/link"),
        "{heard:?}"
    );
    drop(server);
}

/// L3c: a box not on the site's link yet (its Node hasn't joined: an older box, or its
/// enrolment still running) reads as not reachable with the plain reason, and is handed its
/// link token straight at its address all the same; once its Node is on the link, it is read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_not_on_the_link_says_so_and_still_gets_its_token() {
    let fx = fixture("site-mosaic-not-on-link");
    let (server, addr, ds) = link_test_server(&fx).await;
    let (_m, fp, fake, _stop) = a_box_set_up(&fx, addr, ds, "FOYER", |fk| {
        fk.node.lock().unwrap().server = None;
    })
    .await;
    let st = until_state(addr, "the plain reason", |s| {
        s["boxes"][0]["reachable"] == false
            && s["boxes"][0]["problem"]
                .as_str()
                .is_some_and(|p| p.contains("the box isn't on the site's link yet"))
    })
    .await;
    assert_eq!(st["boxes"][0]["machine"], fp.as_str(), "{st}");
    until_fake(&fake, "its link token, before it is on the link", |f| {
        !f.links.is_empty()
    })
    .await;
    // It took the token and its join failed: said from its link state, the token not sent
    // again.
    until_state(addr, "why its join failed", |s| {
        s["boxes"][0]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("it didn't join: a fake box"))
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        fake.lock().unwrap().links.len(),
        1,
        "a token the box took isn't sent again"
    );
    assert!(
        fake.lock().unwrap().posts.is_empty(),
        "nothing else reached it"
    );
    assert_eq!(on_link(&server, &fp).await, Some(false));

    // Its Node joins with the token it was handed: the box is read over the link.
    let token = fake.lock().unwrap().links[0].clone();
    let node = fake.lock().unwrap().node.clone();
    node.lock().unwrap().server = Some(addr);
    assert!(join_link(&node, &token));
    until_state(addr, "read once on the link", |s| {
        s["boxes"][0]["reachable"] == true
            && s["boxes"][0]["screens"]
                .as_array()
                .is_some_and(|a| a.len() == 2)
    })
    .await;
    assert_eq!(on_link(&server, &fp).await, Some(true));
    drop(server);
}

/// Bug run 2 (H3-1): a box that doesn't answer holds up only its own read. Three boxes over
/// the site's link; one stops answering its state read (each call waits up to 10 s): the
/// other two are still read every round, within 2 s of each other read, and the silent one
/// is shown unreachable.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_that_hangs_holds_up_only_its_own_read() {
    let fx = fixture("site-mosaic-hang");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    until_state(addr, "managed", |s| s["managed"] == true).await;
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let mut boxes = Vec::new();
    for name in ["HANG-A", "HANG-B", "HANG-C"] {
        boxes.push(a_box(&fx, addr, ds, name).await);
    }
    // All three read over the link.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let s = get_json(addr, "/api/v1/mosaic").await;
        let up = s["boxes"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|b| b["reachable"] == true).count());
        let linked = boxes
            .iter()
            .all(|b| b.2.lock().unwrap().node.lock().unwrap().node.is_some());
        if up == 3 && linked {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "all three read over the link: {s}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    boxes[2].2.lock().unwrap().silent = true;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let from = Instant::now();
    tokio::time::sleep(Duration::from_secs(6)).await;
    for b in &boxes[..2] {
        let mut at: Vec<Instant> = b.2.lock().unwrap().reads.clone();
        at.retain(|t| *t >= from);
        assert!(
            at.len() >= 3,
            "read while another box hangs: {} reads",
            at.len()
        );
        let gaps: Vec<Duration> = std::iter::once(from)
            .chain(at.iter().copied())
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| w[1] - w[0])
            .collect();
        assert!(
            gaps.iter().all(|g| *g < Duration::from_secs(2)),
            "a healthy box is read within 2 s each time: {gaps:?}"
        );
    }
    let fp = boxes[2].1.clone();
    let st = until_state(addr, "the silent box unreachable", |s| {
        s["boxes"].as_array().is_some_and(|a| {
            a.iter()
                .any(|b| b["machine"] == fp.as_str() && b["reachable"] == false)
        })
    })
    .await;
    assert!(
        st["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["reachable"] == true)
            .count()
            == 2,
        "the others stay reachable: {st}"
    );
    drop(boxes);
    server.shutdown().await.unwrap();
}
