//! Vesper Cantor, the mixing desk (`/api/v1/cantor`): the desk started and stopped by the
//! setting; commands changing the desk's state (a channel's name and fader, a snapshot saved
//! with its fade and recalled); `cantorChanged` on the WebSocket; the meters socket's binary
//! frames (with a channel's spectrum on request); commands Vesper doesn't take refused; who may
//! do what; the desk kept across a server restart (a change made just before the stop too); its
//! settings backup (the desk's files bundled in) restored, the desk restarted with them; and the
//! engineer's PC: the headphones socket's chunks (the solo on them), the talkback socket's
//! microphone reaching its desk channel, one talker at a time, and Talk to the wedges and the
//! room; the headphones as IDN media (the socket's `format=idn`: the desk's source and the bus's
//! two channels, which an IDN input receives). All on synthetic names and sounds.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use vesper_server::codex::CodexOptions;
use vesper_server::codex::backups::BackupOptions;
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

async fn enable(addr: SocketAddr, on: bool) -> Value {
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/cantor",
            &[],
            Some(json!({"enabled": on})),
        )
        .await,
        200,
        "the setting",
    )
}

/// `PATCH /api/v1/cantor` with `commands` (no key: a trusted local caller).
async fn patch(addr: SocketAddr, commands: Value) -> Resp {
    http(
        addr,
        "PATCH",
        "/api/v1/cantor",
        &[],
        Some(json!({ "commands": commands })),
    )
    .await
}

/// `GET /api/v1/cantor` until `pred` holds (within 20 s).
async fn cantor_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/cantor").await;
        if pred(&st) {
            return st;
        }
        assert!(Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The first object in `v` (searched depth first) named `name`.
fn named<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => {
            if m.get("name").and_then(Value::as_str) == Some(name) {
                return Some(v);
            }
            m.values().find_map(|x| named(x, name))
        }
        Value::Array(a) => a.iter().find_map(|x| named(x, name)),
        _ => None,
    }
}

/// Whether the desk's state names snapshot `name` anywhere.
fn has_snapshot(desk: &Value, name: &str) -> bool {
    desk.to_string().contains(&format!("\"{name}\""))
}

/// The next binary frame on the meters socket, decoded (within 5 s).
async fn meters_frame(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> (u64, Vec<protocol::cantor::CantorMeterSection>) {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a meters frame within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            return protocol::cantor::decode_meters(&b).expect("a meters frame");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desk_starts_and_stops_with_the_setting_and_takes_commands() {
    use futures_util::SinkExt;
    let fx = fixture("cantor-setting");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let info = get_json(addr, "/api/v1/server").await;
    assert!(
        info["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "cantor"),
        "{info}"
    );

    // Off: no desk, commands refused.
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["status"]["enabled"], false, "{st}");
    assert_eq!(st["status"]["running"], false, "{st}");
    assert!(st["desk"].is_null(), "{st}");
    let r = patch(addr, json!([{"cmd": "clear_solo", "body": {}}])).await;
    ok(&r, 409, "a command while off");

    // On: the desk runs, Vesper's pair on channels 31-32.
    let mut ws = Client::connect(addr, "").await;
    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    assert_eq!(st["status"]["vesperInput"], 63, "{st}");
    assert!(st["desk"].is_object(), "{st}");
    assert!(
        named(&st["desk"], "Vesper").is_some(),
        "Vesper's pair: {}",
        st["desk"]
    );
    assert!(
        fx.dir.join("machine/cantor.json").is_file(),
        "the setting is kept"
    );

    // A command changes the desk; its status's version grows and `cantorChanged` says so.
    let before = st["status"]["version"].as_u64().unwrap();
    let st = ok(
        &patch(
            addr,
            json!([{"cmd": "channel", "body": {"n": 3, "name": "Pulpit", "fader": -6.0}}]),
        )
        .await,
        200,
        "name and fader",
    );
    let ch = named(&st["desk"], "Pulpit").unwrap_or_else(|| panic!("channel 3: {}", st["desk"]));
    assert_eq!(ch["fader"].as_f64(), Some(-6.0), "{ch}");
    let after = st["status"]["version"].as_u64().unwrap();
    assert!(after > before, "the version grows: {before} → {after}");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if ws
            .events
            .iter()
            .any(|m| m["type"] == "cantorChanged" && m["cantor"]["version"].as_u64() >= Some(after))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no cantorChanged: {:?}",
            ws.events
        );
        let m = ws.next_any().await;
        ws.absorb(&m);
    }

    // A snapshot saved with its fade, recalled with it; commands Vesper doesn't take refused.
    let st = ok(
        &patch(
            addr,
            json!([{"cmd": "snapshot_save", "body": {"name": "Sunday", "fade_s": 2.5}}]),
        )
        .await,
        200,
        "snapshot",
    );
    assert_eq!(st["status"]["snapshotFades"]["Sunday"], 2.5, "{st}");
    assert!(has_snapshot(&st["desk"], "Sunday"), "{}", st["desk"]);
    ok(
        &patch(
            addr,
            json!([
                {"cmd": "channel", "body": {"n": 3, "fader": 0.0}},
                {"cmd": "snapshot_recall", "body": {"name": "Sunday"}}
            ]),
        )
        .await,
        200,
        "recall",
    );
    // The recall moves the fader back over the snapshot's fade.
    cantor_until(addr, "the recalled fader", |s| {
        named(&s["desk"], "Pulpit").is_some_and(|c| c["fader"].as_f64() == Some(-6.0))
    })
    .await;
    for (cmd, body) in [
        ("lock", json!({"on": true})),
        ("restart", json!({})),
        ("no_such_command", json!({})),
        ("channel", json!({"fader": "loud"})),
    ] {
        let r = patch(addr, json!([{"cmd": cmd, "body": body}])).await;
        ok(&r, 400, cmd);
    }
    // The engine's own refusal, by its command's place.
    let r = patch(
        addr,
        json!([
            {"cmd": "clear_solo", "body": {}},
            {"cmd": "snapshot_recall", "body": {"name": "No such snapshot"}}
        ]),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("command 2 (snapshot_recall)"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    // The engine's limits on new names, said in words.
    let long = "N".repeat(protocol::CANTOR_MAX_SNAPSHOT_NAME + 1);
    let r = patch(
        addr,
        json!([{"cmd": "snapshot_save", "body": {"name": long}}]),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("at most 64 characters"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    // The meters socket: binary frames, with a channel's spectrum on request.
    let (mut meters, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
            .await
            .expect("the meters socket");
    let (seq, sections) = meters_frame(&mut meters).await;
    assert!(!sections.is_empty(), "meters at {seq}");
    let (next, _) = meters_frame(&mut meters).await;
    assert!(next > seq, "the sequence grows: {seq} → {next}");
    meters
        .send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"rta": 3}"#.into(),
        ))
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (_, s) = meters_frame(&mut meters).await;
        if s.iter().any(|x| x.name == "rta") {
            break;
        }
        assert!(Instant::now() < deadline, "no rta section: {s:?}");
    }

    // Off: the desk stops; on again: as it was, a change made just before turning it off too
    // (dropping the engine saves the desk).
    ok(
        &patch(
            addr,
            json!([{"cmd": "channel", "body": {"n": 7, "name": "Organ", "fader": -3.0}}]),
        )
        .await,
        200,
        "a change just before off",
    );
    let st = enable(addr, false).await;
    assert_eq!(st["status"]["running"], false, "{st}");
    assert!(st["desk"].is_null());
    let st = enable(addr, true).await;
    let ch = named(&st["desk"], "Pulpit").unwrap_or_else(|| panic!("kept: {}", st["desk"]));
    assert_eq!(ch["fader"].as_f64(), Some(-6.0), "kept: {ch}");
    let ch = named(&st["desk"], "Organ").unwrap_or_else(|| panic!("last: {}", st["desk"]));
    assert_eq!(ch["fader"].as_f64(), Some(-3.0), "last change kept: {ch}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desk_is_kept_across_a_restart() {
    let fx = fixture("cantor-kept");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    ok(
        &patch(
            addr,
            json!([
                {"cmd": "channel", "body": {"n": 5, "name": "Choir", "fader": -12.0}},
                {"cmd": "snapshot_save", "body": {"name": "Evening", "fade_s": 1.5}}
            ]),
        )
        .await,
        200,
        "set up",
    );
    server.shutdown().await.unwrap();

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_until(addr, "the desk starts by itself", |s| {
        s["status"]["running"] == true
    })
    .await;
    let ch = named(&st["desk"], "Choir").unwrap_or_else(|| panic!("channel 5: {}", st["desk"]));
    assert_eq!(ch["fader"].as_f64(), Some(-12.0), "{ch}");
    assert!(has_snapshot(&st["desk"], "Evening"), "{}", st["desk"]);
    assert_eq!(st["status"]["snapshotFades"]["Evening"], 1.5, "{st}");
    server.shutdown().await.unwrap();
}

/// Pairs a client with the server's pairing code; its key.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": name})),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_mix_and_admins_set_up() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("cantor-roles");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a_key, b) = (a.as_str(), Some(b.as_str()));
    let cmds = |c: Value| Some(json!({ "commands": c }));

    assert_eq!(
        call(addr, "GET", "/api/v1/cantor", None, None).await.status,
        401,
        "unpaired"
    );
    // Access "open": a paired PC is the site's admin and sets Cantor up.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/cantor",
            Some(a_key),
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "turn it on",
    );
    ok(
        &call(
            addr,
            "PATCH",
            "/api/v1/cantor",
            Some(a_key),
            cmds(json!([{"cmd": "snapshot_save", "body": {"name": "Morning"}}])),
        )
        .await,
        200,
        "an admin saves a snapshot",
    );

    // Every PC an operator: mixes and recalls, no setup.
    operator_pcs(addr, Some(a_key)).await;
    for (what, c) in [
        (
            "a fader",
            json!([{"cmd": "channel", "body": {"n": 1, "fader": -3.0, "mute": true}}]),
        ),
        (
            "an EQ band",
            json!([{"cmd": "channel", "body": {"n": 2, "eq": [null, {"gain": 3.0}]}}]),
        ),
        (
            "a DCA",
            json!([{"cmd": "dca", "body": {"dca": 1, "fader": -6.0}}]),
        ),
        (
            "a recall",
            json!([{"cmd": "snapshot_recall", "body": {"name": "Morning"}}]),
        ),
        (
            "PFL/AFL",
            json!([{"cmd": "desk", "body": {"solo_afl": true}}]),
        ),
        (
            "talk",
            json!([{"cmd": "talk", "body": {"on": false, "wedges": true}}]),
        ),
    ] {
        ok(
            &call(addr, "PATCH", "/api/v1/cantor", b, cmds(c)).await,
            200,
            &format!("an operator: {what}"),
        );
    }
    for (what, c) in [
        (
            "a channel's input",
            json!([{"cmd": "channel", "body": {"n": 1, "source": 12}}]),
        ),
        (
            "the wait for the network",
            json!([{"cmd": "desk", "body": {"net_wait": "auto"}}]),
        ),
        (
            "the output limiter",
            json!([{"cmd": "output_limiter", "body": {"on": true}}]),
        ),
        (
            "PFL/AFL with another desk key",
            json!([{"cmd": "desk", "body": {"solo_afl": false, "feedback": {"rise_db": 4.0}}}]),
        ),
        (
            "the wedges",
            json!([{"cmd": "wedges", "body": {"aux": [1]}}]),
        ),
        (
            "the talkback channel",
            json!([{"cmd": "talkback_channel", "body": {"n": 12}}]),
        ),
        (
            "the output patch",
            json!([{"cmd": "output", "body": {"out": 1, "source": "bus:1"}}]),
        ),
        (
            "saving a snapshot",
            json!([{"cmd": "snapshot_save", "body": {"name": "Mine"}}]),
        ),
        (
            "deleting a snapshot",
            json!([{"cmd": "snapshot_delete", "body": {"name": "Morning"}}]),
        ),
        (
            "a fade",
            json!([{"cmd": "snapshot_fade", "body": {"name": "Morning", "fade_s": 3}}]),
        ),
        (
            "a mix with a setup command among it",
            json!([
                {"cmd": "channel", "body": {"n": 1, "fader": 0.0}},
                {"cmd": "endpoint_add", "body": {"name": "Lobby", "outputs": [1, 2]}}
            ]),
        ),
    ] {
        let r = call(addr, "PATCH", "/api/v1/cantor", b, cmds(c)).await;
        assert_eq!(r.status, 403, "an operator may not: {what}");
    }
    let r = call(
        addr,
        "PUT",
        "/api/v1/cantor",
        b,
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(r.status, 403, "an operator may not turn Cantor off");
    // Reads stay open to every paired client.
    let st = ok(
        &call(addr, "GET", "/api/v1/cantor", b, None).await,
        200,
        "read",
    );
    assert_eq!(st["status"]["running"], true, "{st}");

    // An unlocked session is an admin.
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PATCH",
            "/api/v1/cantor",
            Some(&admin),
            cmds(json!([
                {"cmd": "desk", "body": {"net_wait": "auto"}},
                {"cmd": "snapshot_fade", "body": {"name": "Morning", "fade_s": 3}}
            ])),
        )
        .await,
        200,
        "an admin sets the wait for the network and a fade",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    assert!(text.contains("cantor.settings"), "{text}");
    assert!(text.contains("cantor.setup"), "{text}");
    server.shutdown().await.unwrap();
}

/// Cantor's settings and the desk itself are one item of this box's settings snapshot;
/// restoring it brings the desk back (its channels, snapshots and fades) and restarts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_desk_is_backed_up_and_restored() {
    let fx = fixture("cantor-backup");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::off(),
        codex: CodexOptions {
            backups: BackupOptions {
                poll: Duration::from_secs(3600),
                change_delay: Duration::from_secs(3600),
                ..BackupOptions::default()
            },
            ..crate::common::codex_options()
        },
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    enable(addr, true).await;
    ok(
        &patch(
            addr,
            json!([
                {"cmd": "output_limiter", "body": {"on": true, "ceiling_db": -3.0}},
                {"cmd": "channel", "body": {"n": 7, "name": "Organ", "fader": -9.0}}
            ]),
        )
        .await,
        200,
        "set up",
    );
    // The desk writes its settings by itself, a moment after a change: the snapshot (of the
    // desk and the backup's) is taken once its files hold the change.
    let dir = fx.dir.join("machine/cantor");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let saved = std::fs::read_dir(&dir).ok().is_some_and(|rd| {
            rd.flatten()
                .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("\"Organ\"")))
        });
        if saved {
            break;
        }
        assert!(Instant::now() < deadline, "the desk never saved its files");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    ok(
        &patch(
            addr,
            json!([{"cmd": "snapshot_save", "body": {"name": "Advent", "fade_s": 4.0}}]),
        )
        .await,
        200,
        "a snapshot",
    );

    let snap = ok(
        &http(addr, "POST", "/api/v1/codex/backups/snapshots", &[], None).await,
        201,
        "snapshot",
    );
    let snap = snap["snapshot"]["id"].as_str().unwrap().to_string();
    let sets = get_json(addr, "/api/v1/codex/backups").await;
    let set = sets
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["thisBox"] == true)
        .unwrap_or_else(|| panic!("this box's set: {sets}"))["set"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let c = get_json(
        addr,
        &format!("/api/v1/codex/backups/{set}/snapshots/{snap}"),
    )
    .await;
    let item = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["item"]["key"] == "machine/cantor.json")
        .unwrap_or_else(|| panic!("Cantor in the snapshot: {c}"))
        .clone();
    assert_eq!(item["item"]["kind"], "cantor");
    assert_eq!(item["content"]["enabled"], true);
    assert_eq!(item["content"]["snapshotFades"]["Advent"], 4.0);
    let desk = &item["content"]["desk"];
    assert!(
        desk.as_object().is_some_and(|m| !m.is_empty()),
        "the desk's files: {desk}"
    );
    assert!(desk.to_string().contains("\"Organ\""), "{desk}");

    // Changed since: the channel renamed, the snapshot deleted, Cantor off.
    ok(
        &patch(
            addr,
            json!([
                {"cmd": "channel", "body": {"n": 7, "name": "Piano"}},
                {"cmd": "snapshot_delete", "body": {"name": "Advent"}},
                {"cmd": "output_limiter", "body": {"on": false}}
            ]),
        )
        .await,
        200,
        "changed",
    );
    let st = enable(addr, false).await;
    assert_eq!(st["status"]["snapshotFades"], json!({}), "{st}");
    let p = get_json(
        addr,
        &format!("/api/v1/codex/backups/{set}/snapshots/{snap}/preview"),
    )
    .await;
    assert_eq!(p["summary"], "1 Cantor settings changed", "{p}");
    assert_eq!(p["restart"], json!([]), "no server restart");

    // Restored: the desk back as it was, running again at once.
    let r = ok(
        &http(
            addr,
            "POST",
            &format!("/api/v1/codex/backups/{set}/snapshots/{snap}/restore"),
            &[],
            Some(json!({"items": ["machine/cantor.json"]})),
        )
        .await,
        200,
        "restore",
    );
    assert_eq!(r["restart"], json!([]));
    let st = cantor_until(addr, "the desk runs again with the restored state", |s| {
        s["status"]["running"] == true && named(&s["desk"], "Organ").is_some()
    })
    .await;
    assert!(named(&st["desk"], "Piano").is_none(), "{}", st["desk"]);
    assert!(has_snapshot(&st["desk"], "Advent"), "{}", st["desk"]);
    assert_eq!(st["status"]["snapshotFades"]["Advent"], 4.0, "{st}");
    // The output limiter a person had turned on, too, and the engine's with it.
    assert_eq!(
        st["status"]["outputLimiter"],
        json!({"on": true, "ceilingDb": -3.0})
    );
    cantor_until(addr, "the restored desk limits its outputs", |s| {
        s["desk"]["settings"]["last_stage"]["on"] == true
    })
    .await;
    let kept: Value =
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/cantor.json")).unwrap())
            .unwrap();
    assert!(kept.get("desk").is_none(), "the bundle is unpacked: {kept}");
    server.shutdown().await.unwrap();
}

/// The first value under key `key` in `v` (searched depth first).
fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => m
            .get(key)
            .or_else(|| m.values().find_map(|x| find_key(x, key))),
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_just_before_a_stop_is_kept() {
    let fx = fixture("cantor-last-change");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    ok(
        &patch(
            addr,
            json!([{"cmd": "channel", "body": {"n": 7, "name": "Lectern", "fader": -9.5}}]),
        )
        .await,
        200,
        "the last change",
    );
    // At once: no time for the engine to save it by itself.
    server.shutdown().await.unwrap();

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_until(addr, "the desk starts by itself", |s| {
        s["status"]["running"] == true
    })
    .await;
    let ch = named(&st["desk"], "Lectern")
        .unwrap_or_else(|| panic!("the last change before the stop: {}", st["desk"]));
    assert_eq!(ch["fader"].as_f64(), Some(-9.5), "{ch}");
    server.shutdown().await.unwrap();
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The next headphones chunk: its header, the quieter side's peak and frames (within 5 s).
async fn phones_chunk(ws: &mut Ws) -> (protocol::TranseptMonitorHeader, f32, usize) {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a headphones chunk within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            let (h, pcm) = protocol::TranseptMonitorHeader::decode(&b).expect("a header");
            let mut peaks = [0f32; 2];
            for (i, s) in pcm.as_chunks::<2>().0.iter().enumerate() {
                let v = (i16::from_le_bytes(*s) as f32 / 32768.0).abs();
                peaks[i % 2] = peaks[i % 2].max(v);
            }
            return (h, peaks[0].min(peaks[1]), pcm.len() / 4);
        }
    }
}

/// A talkback chunk: 10 ms of a 1 kHz sine at half scale, mono, 48 kHz, from frame `at`.
fn sine_chunk(at: u64) -> Vec<u8> {
    let h = protocol::TranseptMonitorHeader {
        flags: 0,
        channels: 1,
        rate: 48_000,
        sequence: at,
    };
    let mut m = h.to_bytes().to_vec();
    for i in 0..480u64 {
        let t = (at + i) as f32 / 48_000.0;
        let v = (0.5 * (2.0 * std::f32::consts::PI * 1000.0 * t).sin() * 32767.0) as i16;
        m.extend_from_slice(&v.to_le_bytes());
    }
    m
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engineers_pc_hears_the_headphones_and_talks_into_the_desk() {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let fx = fixture("cantor-talkback");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    // Off: no talking.
    let r = tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback")).await;
    assert!(r.is_err(), "talkback while Cantor is off");

    let st = enable(addr, true).await;
    assert_eq!(st["status"]["talkbackInput"], 62, "{st}");
    assert_eq!(st["status"]["talker"], false, "{st}");
    // A new desk: the talkback channel and the phones' meters (no channel on the desk's old
    // IEM push-to-talk input: the phones talk through IDN Voice).
    let talk = find_key(&st["desk"], "talkback")
        .and_then(|t| t["channel"].as_u64())
        .unwrap_or_else(|| panic!("the talkback channel: {}", st["desk"])) as usize;
    assert!(talk >= 1, "{}", st["desk"]);
    assert!(named(&st["desk"], "Talkback").is_some(), "{}", st["desk"]);
    assert!(
        named(&st["desk"], "Phones talk").is_none(),
        "{}",
        st["desk"]
    );
    assert_eq!(
        find_key(&st["desk"], "iem_meter_hz").and_then(Value::as_u64),
        Some(10),
        "{}",
        st["desk"]
    );

    // The headphones: chunks of the headphone bus, in order.
    let (mut phones, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/headphones"))
            .await
            .expect("the headphones socket");
    let mut last = None::<(u64, usize)>;
    for _ in 0..5 {
        let (h, _, frames) = phones_chunk(&mut phones).await;
        assert_eq!((h.channels, h.rate), (2, 48_000), "{h:?}");
        assert_eq!(h.flags & protocol::TRANSEPT_MONITOR_SOLO, 0, "{h:?}");
        if let Some((seq, n)) = last {
            assert!(h.sequence >= seq + n as u64, "in order: {h:?}");
        }
        last = Some((h.sequence, frames));
    }

    // The talkback microphone: one PC at a time.
    let (mut mic, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback"))
            .await
            .expect("the talkback socket");
    cantor_until(addr, "the talker shows", |s| s["status"]["talker"] == true).await;
    match tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => {
            assert_eq!(r.status(), 409, "a second talker")
        }
        other => panic!("a second talker: {:?}", other.map(|_| ())),
    }
    // The sine, sent in real time while the checks below run.
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = done.clone();
    let sending = tokio::spawn(async move {
        let mut at = 0u64;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) && at < 48_000 * 60 {
            if mic
                .send(Message::Binary(sine_chunk(at).into()))
                .await
                .is_err()
            {
                break;
            }
            at += 480;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        mic
    });

    // It reaches the talkback channel's input meter.
    let (mut meters, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
            .await
            .expect("the meters socket");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, s) = meters_frame(&mut meters).await;
        let level = s.iter().find(|x| x.name == "ch").and_then(|ch| {
            let cols = usize::from(ch.cols);
            ch.values.get((talk - 1) * cols).copied()
        });
        if level.is_some_and(|l| l > -200) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the talkback channel {talk} never heard the microphone: {level:?}"
        );
    }

    // Soloed, the headphones carry it, flagged as a solo.
    ok(
        &patch(
            addr,
            json!([{"cmd": "channel", "body": {"n": talk, "mute": false, "solo": true}}]),
        )
        .await,
        200,
        "the solo",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (h, peak, _) = phones_chunk(&mut phones).await;
        if h.flags & protocol::TRANSEPT_MONITOR_SOLO != 0 && peak > 0.05 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the solo never reached the headphones: {h:?} peak {peak}"
        );
    }

    // Talk to the wedges and the room, the PA dimmed.
    let st = ok(
        &patch(
            addr,
            json!([
                {"cmd": "wedges", "body": {"aux": [4, 2]}},
                {"cmd": "talk", "body": {"on": true, "wedges": true, "room": true, "dim_db": -10}}
            ]),
        )
        .await,
        200,
        "talk",
    );
    assert_eq!(st["status"]["wedges"], json!([2, 4]), "{st}");
    let tb = find_key(&st["desk"], "talkback").unwrap();
    assert_eq!(tb["on"], true, "{tb}");
    assert_eq!(tb["main"], true, "{tb}");
    assert_eq!(tb["dim_main"].as_f64(), Some(-10.0), "{tb}");
    let aux: Vec<bool> = tb["aux"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v == true)
        .collect();
    assert!(aux[1] && aux[3] && !aux[0] && !aux[2], "{tb}");

    // The microphone gone, another PC may talk.
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut mic = sending.await.unwrap();
    let _ = mic.close(None).await;
    drop(mic);
    cantor_until(addr, "the talker gone", |s| s["status"]["talker"] == false).await;
    drop(phones);
    drop(meters);
    server.shutdown().await.unwrap();
}

/// The next text message on a headphones socket opened as IDN media (within 5 s).
async fn idn_message(ws: &mut Ws) -> Value {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a message within 5 s")
            .expect("the socket is open")
            .expect("a message");
        match m {
            Message::Text(t) => return serde_json::from_str(&t).expect("JSON"),
            Message::Binary(b) => panic!("no sound on the IDN socket: {} bytes", b.len()),
            _ => {}
        }
    }
}

/// The headphones as IDN media (capability `cantorIdnHeadphones`): the socket opened with
/// `format=idn` sends no chunks but the desk's IDN source and the two channels the patch gives
/// the headphone bus (`unavailable` while Cantor is off), again when a solo comes; it is
/// counted while open and let go with it; and an IDN input taking only those two channels from
/// the desk's source gets two-channel sound.
#[tokio::test(flavor = "multi_thread")]
async fn the_headphones_are_offered_as_idn_media() {
    use idn_open_protocol::input::{Input, InputConfig, InputEvent};

    let fx = fixture("cantor-idn-phones");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await["capabilities"].to_string();
    assert!(caps.contains("cantorIdnHeadphones"), "{caps}");
    let url = format!("ws://{addr}/api/v1/cantor/headphones?format=idn");

    // Off: why not.
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("the socket opens while Cantor is off");
    let m = idn_message(&mut ws).await;
    assert_eq!(m["type"], "unavailable", "{m}");
    assert!(m["message"].as_str().unwrap().contains("off"), "{m}");
    drop(ws);

    let st = enable(addr, true).await;
    let (l, r) = {
        let hp = &st["busSources"]["headphones"];
        (
            hp[0].as_str().unwrap().to_string(),
            hp[1].as_str().unwrap().to_string(),
        )
    };
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("the socket opens");
    let m = idn_message(&mut ws).await;
    assert_eq!(m["type"], "idnSource", "{m}");
    assert!(m["source"].as_str().unwrap().ends_with("(Cantor)"), "{m}");
    assert_eq!(m["solo"], false, "{m}");
    let channels: Vec<u16> = m["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_u64().unwrap() as u16)
        .collect();
    assert_eq!(channels.len(), 2, "{m}");
    // The two channels are the outputs whose patch carries the headphone bus.
    let outputs = st["desk"]["settings"]["outputs"]
        .as_array()
        .unwrap_or_else(|| panic!("the output patch: {}", st["desk"]))
        .clone();
    assert_eq!(outputs[channels[0] as usize], json!(l), "{m}");
    assert_eq!(outputs[channels[1] as usize], json!(r), "{m}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while server
        .shared
        .cantor
        .here()
        .unwrap()
        .headphones_idn_listeners()
        != 1
    {
        assert!(Instant::now() < deadline, "the socket is counted");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // A solo: told again.
    let talk = find_key(&st["desk"], "talkback")
        .and_then(|t| t["channel"].as_u64())
        .unwrap_or_else(|| panic!("the talkback channel: {}", st["desk"]));
    ok(
        &patch(
            addr,
            json!([{"cmd": "channel", "body": {"n": talk, "solo": true}}]),
        )
        .await,
        200,
        "solo",
    );
    let m = idn_message(&mut ws).await;
    assert_eq!(m["type"], "idnSource", "{m}");
    assert_eq!(m["solo"], true, "{m}");

    // The desk's IDN source sends those two channels to an input that asks for them alone.
    let port = m["port"].as_u64().expect("the source's port") as u16;
    let got = tokio::task::spawn_blocking(move || {
        let mut cfg = InputConfig::new(&format!("127.0.0.1:{port}"));
        cfg.receiver_name = "Cantor phones test".into();
        cfg.receive_video = false;
        cfg.audio_channels = Some(channels);
        let input = Input::open(cfg).expect("the input opens");
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            if let Some(InputEvent::Audio(a)) = input.recv(Duration::from_millis(100)) {
                return Some((a.channels.len(), a.header.sample_rate));
            }
        }
        None
    })
    .await
    .unwrap();
    assert_eq!(got, Some((2, 48_000)), "two channels of the desk's sound");

    drop(ws);
    let deadline = Instant::now() + Duration::from_secs(5);
    while server
        .shared
        .cantor
        .here()
        .unwrap()
        .headphones_idn_listeners()
        != 0
    {
        assert!(Instant::now() < deadline, "let go with the socket");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    server.shutdown().await.unwrap();
}
