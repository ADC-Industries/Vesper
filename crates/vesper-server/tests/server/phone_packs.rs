//! The mix page (`/mix/`, `GET /api/v1/phones/packs`): a tablet's browser pairs with the site and
//! sets the mix of an in-ear pack it was given, an aux bus of the desk. What it may change and
//! what not, on this server's word and not the page's; that taking the pack, archiving or
//! removing the device ends it at once; and the same with the desk in its own program. Synthetic
//! names only.

use crate::cantor_voice::{local, set_up, start_voice};
use crate::common::*;
use crate::phones::{act, session};
use crate::site::ok;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The mix page's connection.
struct Page {
    ws: Ws,
    seq: u32,
}

/// What a page heard.
#[derive(Debug, PartialEq)]
enum Heard {
    Says(Value),
    Closed(u16),
}

impl Page {
    async fn open(addr: SocketAddr, credential: &str) -> Page {
        let url = format!("ws://{addr}/api/v1/phones/packs?token={credential}");
        let (ws, _) = tokio_tungstenite::connect_async(url).await.expect("a page");
        Page { ws, seq: 0 }
    }

    async fn hear(&mut self) -> Heard {
        let next = async {
            loop {
                match self.ws.next().await.expect("a message or a close") {
                    Ok(Message::Text(t)) => return Heard::Says(serde_json::from_str(&t).unwrap()),
                    Ok(Message::Close(c)) => return Heard::Closed(c.map_or(0, |c| c.code.into())),
                    Ok(_) => {}
                    Err(e) => panic!("the page's line: {e}"),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), next)
            .await
            .expect("the page hears something")
    }

    /// The first message of `kind` that `is`.
    async fn until(&mut self, what: &str, kind: &str, is: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match self.hear().await {
                Heard::Says(v) if v["type"] == kind && is(&v) => return v,
                Heard::Says(v) => assert!(Instant::now() < end, "{what}: {v}"),
                Heard::Closed(code) => panic!("{what}: closed {code}"),
            }
        }
    }

    async fn state(&mut self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        self.until(what, "state", is).await
    }

    /// Asks, and waits until it is done: the state then, and why it was refused if it was.
    async fn ask(&mut self, mut body: Value) -> (Value, Option<String>) {
        self.seq += 1;
        body["seq"] = json!(self.seq);
        self.send(&body).await;
        let mut why = None;
        loop {
            match self.hear().await {
                Heard::Says(v) if v["type"] == "refused" => {
                    why = Some(v["message"].as_str().unwrap().to_string());
                }
                Heard::Says(v) if v["type"] == "state" && v["done"] == self.seq => return (v, why),
                Heard::Says(_) => {}
                Heard::Closed(code) => panic!("closed {code}"),
            }
        }
    }

    async fn send(&mut self, body: &Value) {
        let text = Message::Text(body.to_string().into());
        self.ws.send(text).await.unwrap();
    }

    /// Waits for the close: its code, and how long it took.
    async fn closes(&mut self) -> (u16, Duration) {
        let t0 = Instant::now();
        loop {
            if let Heard::Closed(code) = self.hear().await {
                return (code, t0.elapsed());
            }
        }
    }
}

async fn run(addr: SocketAddr, commands: Value) -> Value {
    let body = Some(json!({ "commands": commands }));
    ok(
        &local(addr, "PATCH", "/api/v1/cantor", body).await,
        200,
        "the desk's commands",
    )
}

/// The desk's settings.
async fn desk(addr: SocketAddr) -> Value {
    get_json(addr, "/api/v1/cantor").await["desk"]["settings"].clone()
}

/// A browser added and paired: its id and its credential.
async fn tablet(addr: SocketAddr, name: &str) -> (String, String) {
    let body = json!({"name": name, "kind": "browser"});
    let p = local(addr, "POST", "/api/v1/phones", Some(body)).await;
    let p = ok(&p, 200, "add a browser");
    assert_eq!(p["phone"]["kind"], "browser", "{p}");
    let link = p["link"].as_str().unwrap();
    let code = p["code"].as_str().unwrap().replace('-', "");
    assert!(
        link.starts_with("http://") && link.ends_with(&format!("/mix/#{code}")),
        "{link}"
    );
    let body = json!({"code": code, "model": "iPad · Safari"});
    let e = local(addr, "POST", "/api/v1/phones/enrol", Some(body)).await;
    let e = ok(&e, 200, "it pairs");
    assert_eq!(e["kind"], "browser", "{e}");
    let text = |v: &Value| v.as_str().unwrap().to_string();
    (text(&e["phoneId"]), text(&e["credential"]))
}

async fn give(addr: SocketAddr, id: &str, packs: Value) -> Resp {
    let of = format!("/api/v1/cantor/voice/devices/{id}");
    local(addr, "PATCH", &of, Some(json!({ "packs": packs }))).await
}

fn channel(state: &Value, n: u64) -> Value {
    let all = state["mix"]["channels"].as_array().unwrap();
    all.iter().find(|c| c["n"] == n).cloned().expect("listed")
}

/// Aux 3 and 5 are packs, channel 1 and 2 on the desk.
fn packs_on() -> Value {
    json!([
        {"cmd": "bus", "body": {"bus": 3, "name": "Bass pack", "stereo": true, "fader": -3}},
        {"cmd": "bus", "body": {"bus": 5, "name": "Keys pack", "stereo": false}},
        {"cmd": "channel", "body": {"n": 1, "name": "Kick", "shown": true}},
        {"cmd": "channel", "body": {"n": 2, "name": "Bass", "shown": true}},
        {"cmd": "packs", "body": {"aux": [5, 3]}},
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tablet_sets_its_own_pack_and_nothing_else() {
    let (_fx, server) = start_voice("packs-rights", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    let st = run(addr, packs_on()).await;
    assert_eq!(st["status"]["packs"], json!([3, 5]), "{}", st["status"]);
    let (id, credential) = tablet(addr, "Bass tablet").await;
    // It has no voice, no sound and no mix of its own to listen to.
    assert_eq!(session(addr, &credential).await.status, 403);
    let of = format!("/api/v1/cantor/voice/devices/{id}");
    run(
        addr,
        json!([{"cmd": "iem_mix_add", "body": {"name": "Drums"}}]),
    )
    .await;
    let r = local(addr, "PATCH", &of, Some(json!({"mixes": ["drums"]}))).await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));

    // Nothing is its to set until an operator gives it, and only a marked bus can be given.
    let mut page = Page::open(addr, &credential).await;
    let s = page.state("no pack yet", |s| s["running"] == true).await;
    assert_eq!(
        (&s["name"], &s["packs"]),
        (&json!("Bass tablet"), &json!([]))
    );
    assert_eq!(s["mix"], Value::Null, "{s}");
    let (_, why) = page.ask(json!({"bus": 3, "level": 0})).await;
    assert!(why.is_some(), "a pack it doesn't have");
    assert_eq!(give(addr, &id, json!([4])).await.status, 400, "no pack");
    let v = ok(&give(addr, &id, json!([3])).await, 200, "its pack");
    let d = crate::cantor_voice::device(&v, &id).unwrap();
    assert_eq!((&d["packs"], &d["mixing"]), (&json!([3]), &json!(true)));

    let s = page.state("its pack", |s| !s["mix"].is_null()).await;
    assert_eq!(s["packs"], json!([{"bus": 3, "name": "Bass pack"}]), "{s}");
    let m = &s["mix"];
    assert_eq!((&m["level"], &m["stereo"]), (&json!(-3.0), &json!(true)));
    assert_eq!(channel(&s, 2)["name"], "Bass");
    let m = page.until("its meters", "meters", |_| true).await;
    let n = s["mix"]["channels"].as_array().unwrap().len();
    assert_eq!(m["channels"].as_array().unwrap().len(), n, "{m}");
    assert_eq!(m["bus"], 3);

    // Its levels are the desk's, and the desk's its.
    let before = desk(addr).await;
    let (s, why) = page
        .ask(json!({"bus": 3, "level": -8, "mute": true,
            "channels": [{"n": 2, "on": true, "level": 2.5, "pan": -0.5}, {"n": 1, "on": false}]}))
        .await;
    assert_eq!(why, None);
    let bass = channel(&s, 2);
    assert_eq!(
        (&bass["on"], &bass["level"], &bass["pan"]),
        (&json!(true), &json!(2.5), &json!(-0.5)),
        "{bass}"
    );
    let now = desk(addr).await;
    assert_eq!(now["channels"][1]["sends"][2]["level"], 2.5);
    assert_eq!(now["channels"][0]["sends"][2]["on"], false);
    assert_eq!(
        (&now["aux"][2]["fader"], &now["aux"][2]["mute"]),
        (&json!(-8.0), &json!(true))
    );
    // Nothing else moved: with those put back the desk is as it was.
    let mut rest = now.clone();
    for i in [0, 1] {
        rest["channels"][i]["sends"][2] = before["channels"][i]["sends"][2].clone();
    }
    for k in ["fader", "mute"] {
        rest["aux"][2][k] = before["aux"][2][k].clone();
    }
    assert_eq!(rest, before);
    run(
        addr,
        json!([{"cmd": "send", "body": {"n": 2, "bus": 3, "level": -20}}]),
    )
    .await;
    page.state("a change at the desk", |s| channel(s, 2)["level"] == -20.0)
        .await;

    // Everything else is refused here, whatever the page sends.
    let before = desk(addr).await;
    for no in [
        json!({"bus": 5, "level": 0}),
        json!({"bus": 5, "channels": [{"n": 2, "level": 0}]}),
        json!({"bus": 1, "channels": [{"n": 2, "on": true}]}),
        json!({"bus": 3, "channels": [{"n": 200, "on": true}]}),
        json!({"bus": 3, "channels": [{"n": 0, "on": true}]}),
    ] {
        let (s, why) = page.ask(no.clone()).await;
        assert!(why.is_some(), "{no}");
        assert_eq!(s["mix"]["bus"], 3, "{s}");
    }
    for no in [
        json!({"cmd": "bus", "body": {"bus": 3, "limiter": {"on": false}}}),
        json!({"bus": 3, "limiter": {"on": false}}),
        json!({"bus": "main", "level": 0}),
        json!({"bus": 3, "channels": [{"n": 2, "main": true}]}),
        json!([]),
    ] {
        page.send(&no).await;
        page.until(&format!("{no} is refused"), "refused", |_| true)
            .await;
    }
    assert_eq!(desk(addr).await, before);

    // The site's list says what it has and that it is here.
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let all = get_json(addr, "/api/v1/phones").await;
        let d = &all[0];
        if d["connected"] == true && d["packs"] == json!([{"bus": 3, "name": "Bass pack"}]) {
            break;
        }
        assert!(Instant::now() < end, "{all}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Two devices may hold one pack: each sees what the other did.
    let (other, its) = tablet(addr, "Tech").await;
    ok(&give(addr, &other, json!([3, 5])).await, 200, "both");
    let mut second = Page::open(addr, &its).await;
    second.state("the pack", |s| s["mix"]["bus"] == 3).await;
    second
        .ask(json!({"bus": 3, "channels": [{"n": 1, "on": true, "level": -1}]}))
        .await;
    page.state("the other's change", |s| channel(s, 1)["level"] == -1.0)
        .await;
    let (s, why) = second.ask(json!({"bus": 5})).await;
    assert_eq!((why, &s["mix"]["bus"]), (None, &json!(5)), "its other pack");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pack_taken_back_or_a_device_ended_stops_at_once() {
    let (_fx, server) = start_voice("packs-ends", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    run(addr, packs_on()).await;
    let (id, credential) = tablet(addr, "Bass tablet").await;
    ok(&give(addr, &id, json!([3])).await, 200, "its pack");
    let mut page = Page::open(addr, &credential).await;
    page.state("its pack", |s| s["mix"]["bus"] == 3).await;
    let before = desk(addr).await;

    // Taken back: gone from the page, and refused in the same moment.
    ok(&give(addr, &id, json!([])).await, 200, "taken back");
    let (s, why) = page.ask(json!({"bus": 3, "level": 5})).await;
    assert!(why.is_some() && s["mix"].is_null(), "{s}");
    // No pack any more, and one marked again isn't its again.
    ok(&give(addr, &id, json!([3])).await, 200, "given again");
    page.state("its pack", |s| s["mix"]["bus"] == 3).await;
    run(addr, json!([{"cmd": "packs", "body": {"aux": [5]}}])).await;
    page.state("no pack", |s| s["mix"].is_null()).await;
    run(addr, json!([{"cmd": "packs", "body": {"aux": [3, 5]}}])).await;
    let (s, why) = page.ask(json!({"bus": 3, "level": 5})).await;
    assert!(why.is_some() && s["packs"] == json!([]), "{s}");
    assert_eq!(desk(addr).await, before);
    ok(&give(addr, &id, json!([3])).await, 200, "given once more");
    page.state("its pack", |s| s["mix"]["bus"] == 3).await;

    // Archived: the line is cut, and a new one refused, until it is back.
    ok(&act(addr, &id, "archive").await, 200, "archive");
    let (code, took) = page.closes().await;
    eprintln!("PACKS archived → the page's line cut after {took:.0?}");
    assert_eq!(code, 4003);
    assert!(took < Duration::from_secs(1), "{took:?}");
    let mut page = Page::open(addr, &credential).await;
    assert_eq!(page.closes().await.0, 4003);
    ok(&act(addr, &id, "reactivate").await, 200, "back");
    let mut page = Page::open(addr, &credential).await;
    page.state("its pack still", |s| s["mix"]["bus"] == 3).await;

    // The desk off: the page stays and says so; on again, it goes on.
    let on = |on: bool| Some(json!({"enabled": on, "confirm": true}));
    ok(
        &local(addr, "PUT", "/api/v1/cantor", on(false)).await,
        200,
        "off",
    );
    page.state("no desk", |s| s["running"] == false).await;
    ok(
        &local(addr, "PUT", "/api/v1/cantor", on(true)).await,
        200,
        "on",
    );
    page.state("the desk again", |s| s["mix"]["bus"] == 3).await;

    // Removed, and never let in with anything else.
    let gone = local(addr, "DELETE", &format!("/api/v1/phones/{id}"), None).await;
    assert_eq!(gone.status, 204);
    let (code, took) = page.closes().await;
    assert_eq!(code, 4003);
    assert!(took < Duration::from_secs(1), "{took:?}");
    for not in [credential.as_str(), "", "vph1.nope.nope"] {
        assert_eq!(Page::open(addr, not).await.closes().await.0, 4003, "{not}");
    }
    server.shutdown().await.unwrap();
}

/// With the desk in its own program: the same line through both, and its end. (No Site Manager
/// here: the device is a kept one, its credential's secret is "secret", and it ends by its date.)
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tablet_reaches_the_desk_program() {
    use crate::programs::{Vesper, ask};
    const SECRET: &str = "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b";
    let fx = fixture("packs-programs");
    let machine = fx.dir.join("machine");
    std::fs::create_dir_all(&machine).unwrap();
    let ends = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 25_000;
    let write = |file: &str, v: Value| std::fs::write(machine.join(file), v.to_string()).unwrap();
    write(
        "site.json",
        json!({"phones": {"tablet": {"name": "Tablet", "kind": "browser", "state": "active",
            "createdMs": 1, "secretHash": SECRET, "expiresMs": ends, "onExpiry": "archive"}}}),
    );
    write(
        "cantor.json",
        json!({"enabled": true, "packs": [3], "voice": {"phones": {"tablet": {"packs": [3]}}}}),
    );
    let v = Vesper::start_in(fx, "packs-programs", &[]).await;
    let end = Instant::now() + Duration::from_secs(20);
    let level = async || {
        ask(v.addr, "/api/v1/cantor").await.unwrap_or_default()["desk"]["settings"]["aux"][2]
            ["fader"]
            .clone()
    };
    while !level().await.is_number() {
        assert!(Instant::now() < end, "the desk runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut page = Page::open(v.addr, "vph1.tablet.secret").await;
    page.state("its pack", |s| s["mix"]["bus"] == 3).await;
    let (s, why) = page.ask(json!({"bus": 3, "level": -12})).await;
    assert_eq!((why, &s["mix"]["level"]), (None, &json!(-12.0)));
    assert_eq!(level().await, -12.0);
    let line = async {
        loop {
            if let Heard::Closed(code) = page.hear().await {
                return code;
            }
        }
    };
    let code = tokio::time::timeout(Duration::from_secs(40), line).await;
    assert_eq!(code.expect("its date passed"), 4003);
}
