//! Android displays on the site's server (`docs/MOSAIC-DISPLAY-PLAN.md` §9): devices of the site
//! with IDN's display library and no Launcher, listed as boxes driven through the site
//! (`viaSite`). Nothing here runs IDN's library: a fake behind [`vesper_server::mosaic::Nodes`]
//! answers IDN's display service for the machines that are displays, and "no such service" for
//! every other.

use super::mosaic::{launcher_reports_as, until_state};
use super::*;
use std::collections::HashMap;
use std::sync::Mutex;
use vesper_server::site::Site;
use vesper_server::site::remote::{DisplayAsk, MachineAskError};

/// An Android display with one screen.
#[derive(Debug, Default)]
struct Tv {
    feed: String,
    test_pattern: bool,
    /// Not connected to the site's link.
    away: bool,
    /// Every change: (command, body as sent).
    posts: Vec<(String, Value)>,
}

/// The site's displays by fingerprint.
#[derive(Debug, Default)]
struct Displays {
    tvs: Mutex<HashMap<String, Tv>>,
}

impl Displays {
    fn with<T>(&self, fp: &str, f: impl FnOnce(&mut Tv) -> T) -> T {
        f(self.tvs.lock().unwrap().get_mut(fp).expect("a display"))
    }

    /// The bodies of command `cmd` it was sent.
    fn sent(&self, fp: &str, cmd: &str) -> Vec<Value> {
        self.with(fp, |t| {
            t.posts
                .iter()
                .filter(|(c, _)| c == cmd)
                .map(|(_, b)| b.clone())
                .collect()
        })
    }

    async fn until(&self, fp: &str, what: &str, pred: impl Fn(&Tv) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !self.with(fp, |t| pred(t)) {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?}",
                self.tvs.lock().unwrap()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl vesper_server::mosaic::Nodes for Displays {
    fn own(&self) -> Option<String> {
        None
    }
    fn source_name(&self, name: &str) -> String {
        format!("SITE ({name})")
    }
    fn apply(&self, _: &Site, _: &str, _: serde_json::Map<String, Value>) -> Result<(), String> {
        Err("no Node".into())
    }
    fn report(&self, _: &Site, _: &str) -> Option<idn_open_protocol::xml::Element> {
        None
    }
    fn ask_display(
        &self,
        _: &Site,
        machine: &str,
        ask: DisplayAsk<'_>,
    ) -> Result<(u16, Vec<u8>), MachineAskError> {
        let mut tvs = self.tvs.lock().unwrap();
        let tv = tvs.get_mut(machine).ok_or(MachineAskError::NoService)?;
        if tv.away {
            return Err(MachineAskError::NotConnected);
        }
        assert!(!ask.token.is_empty(), "every request has its token");
        let cmd = ask.path.strip_prefix("/api/v1/").unwrap();
        match (ask.method, cmd) {
            ("GET", "state") => {
                let playing = !tv.feed.is_empty();
                let state = json!({"screens": [{
                    "id": "0", "name": "HDMI", "label": "", "number": 1,
                    "width": 1920, "height": 1080, "connected": true, "error": null,
                    "feed": tv.feed, "test_pattern": tv.test_pattern,
                    "status": {
                        "state": if playing { "playing" } else { "idle" },
                        "showing": tv.feed,
                    },
                }]});
                Ok((200, state.to_string().into_bytes()))
            }
            ("GET", "thumbnail") => {
                assert!(ask.query.split('&').any(|q| q == "screen=1"));
                Ok((200, vec![0xFF, 0xD8, 0xFF, 0xD9]))
            }
            ("POST", cmd) => {
                let body: Value = serde_json::from_slice(ask.body).unwrap();
                match cmd {
                    "feed" => tv.feed = body["source"].as_str().unwrap().to_string(),
                    "test_pattern" => tv.test_pattern = body["on"] == true,
                    "identify" => {}
                    _ => return Ok((404, br#"{"error":"unknown command"}"#.to_vec())),
                }
                tv.posts.push((cmd.to_string(), body));
                Ok((200, b"{}".to_vec()))
            }
            _ => Ok((404, br#"{"error":"unknown page"}"#.to_vec())),
        }
    }
}

/// The site's server with `displays`: it, its address and its Discovery Server's port.
async fn site_with(fx: &Fixture, displays: &Arc<Displays>) -> (RunningServer, SocketAddr, u16) {
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_poll: Duration::from_millis(200),
        mosaic_nodes: Some(displays.clone()),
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

/// Machine `name` joins the site by code, as one of `displays` if given: it and its
/// fingerprint.
async fn join(
    fx: &Fixture,
    addr: SocketAddr,
    ds: u16,
    name: &str,
    displays: Option<&Displays>,
) -> (Arc<Enrollment>, String) {
    let m = machine(fx, ds, name);
    let fp = m.fingerprint();
    // A display before it joins: the server asks a new machine once, then only 30 s later.
    if let Some(d) = displays {
        d.tvs.lock().unwrap().insert(fp.clone(), Tv::default());
    }
    let code = ok(
        &call(addr, "POST", "/api/v1/site/join-code", None, None).await,
        201,
        "code",
    );
    m.join_with_code(code["code"].as_str().unwrap()).unwrap();
    until(&m, "joins", |s| matches!(s, TrustState::Enrolled { .. })).await;
    (m, fp)
}

/// An Android display is listed like a box, once, and marked; a machine that is no display
/// isn't. A source, a channel, identify, a test pattern and the thumbnail go through the site;
/// what it doesn't have is refused; its choice is given again when it lost it and when it comes
/// back; removed from the site, it goes from the list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_android_display_is_listed_and_driven_through_the_site() {
    let fx = fixture("site-android-display");
    let displays = Arc::new(Displays::default());
    let (server, addr, ds) = site_with(&fx, &displays).await;
    let (_other, _) = join(&fx, addr, ds, "OFFICE", None).await;
    let (_tv, fp) = join(&fx, addr, ds, "NURSERY-TV", Some(&displays)).await;

    let st = until_state(addr, "the display, read", |s| {
        s["boxes"][0]["reachable"] == true
    })
    .await;
    assert_eq!(st["boxes"].as_array().unwrap().len(), 1, "{st}");
    let b = &st["boxes"][0];
    assert_eq!(b["machine"], fp.as_str());
    assert_eq!(b["name"], "NURSERY-TV (Test)");
    assert_eq!(b["viaSite"], true);
    for none in [
        "address",
        "version",
        "launcherMachine",
        "updateNeeded",
        "power",
    ] {
        assert!(b.get(none).is_none(), "{none}: {b}");
    }
    let s = &b["screens"][0];
    assert_eq!(s["number"], 1);
    assert_eq!((&s["width"], &s["height"]), (&json!(1920), &json!(1080)));
    assert_eq!(s["status"], "idle");

    // A source, then a channel that is pointed elsewhere.
    let at = |what: &str| format!("/api/v1/mosaic/boxes/{fp}/screens/1/{what}");
    let st = ok(
        &call(
            addr,
            "PUT",
            &at("feed"),
            None,
            Some(json!({"kind": "source", "source": "BOOTH (Program)"})),
        )
        .await,
        200,
        "a source",
    );
    assert_eq!(st["boxes"][0]["screens"][0]["showing"], "BOOTH (Program)");
    assert_eq!(
        displays.sent(&fp, "feed").last(),
        Some(&json!({"screen": 1, "source": "BOOTH (Program)"}))
    );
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
        "a channel",
    );
    ok(
        &call(
            addr,
            "PUT",
            &at("feed"),
            None,
            Some(json!({"kind": "channel", "channel": ch["id"]})),
        )
        .await,
        200,
        "follow it",
    );
    assert_eq!(displays.with(&fp, |t| t.feed.clone()), "BOOTH (Stage)");
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/mosaic/channels/{}", ch["id"].as_str().unwrap()),
            None,
            Some(json!({"source": "BOOTH (Lobby)"})),
        )
        .await,
        200,
        "the channel elsewhere",
    );
    displays
        .until(&fp, "it follows", |t| t.feed == "BOOTH (Lobby)")
        .await;

    // Identify, the test pattern (its one screen, and every screen), the thumbnail.
    let r = call(addr, "POST", &at("identify"), None, None).await;
    ok(&r, 204, "identify");
    assert_eq!(
        displays.sent(&fp, "identify"),
        [json!({"screen": 1, "seconds": 5.0})]
    );
    let all = "/api/v1/mosaic/test-pattern";
    let on = Some(json!({"on": true}));
    ok(
        &call(addr, "POST", all, None, on).await,
        204,
        "the pattern on all",
    );
    let sent = displays.sent(&fp, "test_pattern");
    assert_eq!(
        (&sent[0]["screen"], &sent[0]["on"]),
        (&json!(1), &json!(true))
    );
    let r = call(addr, "GET", &at("thumbnail"), None, None).await;
    assert_eq!((r.status, &r.body[..2]), (200, &[0xFF, 0xD8][..]));

    // What only Vesper Mosaic has.
    let box_path = format!("/api/v1/mosaic/boxes/{fp}");
    let wall = json!({
        "name": "Front", "rows": 1, "columns": 1, "feed": {"kind": "none"},
        "cells": [{"row": 0, "column": 0, "machine": fp, "screen": 1}],
    });
    for (method, path, body) in [
        ("PUT", at("settings"), Some(json!({"rotation": 90}))),
        ("PUT", at("slideshow"), Some(json!({"on": true}))),
        (
            "PUT",
            box_path.clone(),
            Some(json!({"address": "192.0.2.7"})),
        ),
        (
            "POST",
            format!("{box_path}/power"),
            Some(json!({"on": false})),
        ),
        ("GET", format!("{box_path}/diagnostics"), None),
        ("GET", format!("{box_path}/sound/devices"), None),
        ("POST", "/api/v1/mosaic/walls".into(), Some(wall)),
    ] {
        let r = call(addr, method, &path, None, body).await;
        assert_eq!(
            r.status,
            409,
            "{method} {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }

    // It lost its feed (its app started again): given again. Away, a change is kept for it and
    // it stays listed; back, it gets it.
    displays.with(&fp, |t| t.feed.clear());
    displays
        .until(&fp, "its feed again", |t| t.feed == "BOOTH (Lobby)")
        .await;
    displays.with(&fp, |t| t.away = true);
    until_state(addr, "away", |s| s["boxes"][0]["reachable"] == false).await;
    let st = ok(
        &call(
            addr,
            "PUT",
            &at("feed"),
            None,
            Some(json!({"kind": "source", "source": "BOOTH (Side)"})),
        )
        .await,
        200,
        "kept while it is away",
    );
    assert_eq!(st["boxes"][0]["screens"][0]["waiting"], true, "{st}");
    displays.with(&fp, |t| t.away = false);
    displays
        .until(&fp, "the kept change", |t| t.feed == "BOOTH (Side)")
        .await;

    let gone = format!("/api/v1/site/devices/{fp}");
    let r = call(addr, "DELETE", &gone, None, None).await;
    assert!((200..300).contains(&r.status), "removed: {}", r.status);
    until_state(addr, "removed from the site", |s| s["boxes"] == json!([])).await;
    drop(server);
}

/// A machine whose Launcher reports Vesper Mosaic is a PC box, listed once, even when it
/// answered as a display before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pc_box_is_listed_once_and_not_as_an_android_display() {
    let fx = fixture("site-android-display-pc");
    let displays = Arc::new(Displays::default());
    let (server, addr, ds) = site_with(&fx, &displays).await;
    let (_m, fp) = join(&fx, addr, ds, "LOBBY", Some(&displays)).await;
    until_state(addr, "listed as a display", |s| {
        s["boxes"][0]["viaSite"] == true
    })
    .await;
    // (Nothing listens there: the box is listed, not reached.)
    launcher_reports_as(addr, "LOBBY", "machine-lobby", &fp, 9).await;
    let st = until_state(addr, "a PC box", |s| {
        s["boxes"][0].get("machine").is_some() && s["boxes"][0].get("viaSite").is_none()
    })
    .await;
    assert_eq!(st["boxes"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!(st["boxes"][0]["machine"], fp.as_str());
    assert_eq!(st["boxes"][0]["launcherMachine"], "machine-lobby", "{st}");
    drop(server);
}
