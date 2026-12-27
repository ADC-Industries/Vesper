//! Macros: the REST documents (`/api/v1/macros`: create, list, change with `If-Match`, checks,
//! delete) and what their actions do on a running server — slide destination (stage only:
//! the audience screen leaves the slide out), media playlist (a bin's item on the media layer),
//! audio playlist (an audio playlist from an item), communication (UDP, TCP and HTTP to local
//! listeners; a failure is a notice), capture (recording started and stopped, when the machine
//! can encode), macros that run when the server starts, and action delays (a slide's and a
//! macro's delayed actions run after their delay; what cancels them). Made-up names and
//! addresses only.

use crate::audio::{add_asset, tone_file};
use crate::common::*;
use model::{
    ActionKind, BinBrowser, CaptureOperation, CommProtocol, HttpMethod, Link, Macro, MediaBin,
    MediaBinItem, MediaBinItemId, MediaBinKind, MediaKind, MediaLayer, MediaTrigger, PlaylistItem,
    PlaylistItemKind, PlaylistNode, PlaylistNodeKind, PlaylistPurpose, SlideAction, SlideTarget,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn write_macro(fx: &Fixture, m: &Macro) {
    write_doc(&fx.dir, "portable", "macro", &m.id.0.to_string(), m);
}

fn mac(name: &str, key: &str, actions: Vec<ActionKind>) -> Macro {
    Macro {
        name: name.into(),
        sort_key: key.into(),
        actions: actions.into_iter().map(SlideAction::new).collect(),
        ..Macro::default()
    }
}

async fn trigger(c: &mut Client, m: &Macro) {
    c.ok(json!({"type": "triggerMacro", "macro": m.id.0.to_string()}))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn macros_are_created_listed_changed_and_deleted() {
    let fx = fixture("macro-rest");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    let r = http(addr, "POST", "/api/v1/macros", &[], Some(json!({}))).await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let first = r.json();
    assert_eq!(first["name"], "Macro 1");
    assert_eq!(
        r.header("etag").unwrap().trim_matches('"'),
        first["revision"]
    );

    let body = json!({
        "name": "  Walk-in ",
        "color": {"r": 0.2, "g": 0.4, "b": 0.9, "a": 1.0},
        "icon": "videoInput",
        "collections": [" Sunday", "Youth"],
        "actions": [{"id": "0a000000-0000-4000-8000-000000000001", "kind": {"type": "look", "look": {"id": fx.plain_look.id.0.to_string()}}}]
    });
    let r = http(addr, "POST", "/api/v1/macros", &[], Some(body)).await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let walk = r.json();
    assert_eq!(walk["name"], "Walk-in");
    assert_eq!(walk["collections"], json!(["Sunday", "Youth"]));
    let id = walk["id"].as_str().unwrap().to_string();

    let list = get_json(addr, "/api/v1/macros").await;
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Macro 1", "Walk-in"], "{list}");
    assert!(list[1]["revision"].is_string());

    // A change needs the current revision.
    let mut changed = walk.clone();
    changed["runOnStartup"] = json!(true);
    changed["collections"] = json!(["Youth"]);
    let path = format!("/api/v1/macros/{id}");
    let stale = http(
        addr,
        "PUT",
        &path,
        &[("if-match", "\"nope\"")],
        Some(changed.clone()),
    )
    .await;
    assert_eq!(
        stale.status,
        409,
        "{}",
        String::from_utf8_lossy(&stale.body)
    );
    let rev = walk["revision"].as_str().unwrap().to_string();
    let quoted = format!("\"{rev}\"");
    let ok = http(
        addr,
        "PUT",
        &path,
        &[("if-match", &quoted)],
        Some(changed.clone()),
    )
    .await;
    assert_eq!(ok.status, 200, "{}", String::from_utf8_lossy(&ok.body));
    assert_eq!(ok.json()["runOnStartup"], true);
    assert_ne!(ok.json()["revision"], walk["revision"]);
    assert_eq!(get_json(addr, &path).await["collections"], json!(["Youth"]));

    // Checks: a collection twice, an empty icon, an over-long message, a negative delay.
    let bad = [
        json!({"name": "x", "collections": ["A", "a"]}),
        json!({"name": "x", "icon": " "}),
        json!({"name": "x", "actions": [{"id": "0a000000-0000-4000-8000-000000000002", "kind": {"type": "communication", "address": "192.0.2.10:9", "message": "x".repeat(70_000)}}]}),
        json!({"name": "x", "actions": [{"id": "0a000000-0000-4000-8000-000000000003", "delay": -1.0, "kind": {"type": "slideDestination"}}]}),
    ];
    for b in bad {
        let r = http(addr, "POST", "/api/v1/macros", &[], Some(b.clone())).await;
        assert_eq!(r.status, 400, "{b} -> {}", String::from_utf8_lossy(&r.body));
    }

    // It runs; then it's deleted.
    let r = http(
        addr,
        "POST",
        "/api/v1/commands",
        &[],
        Some(json!({"type": "triggerMacro", "macro": id})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let s = get_json(addr, "/api/v1/state").await["state"].clone();
    assert_eq!(s["activeLook"], fx.plain_look.id.0.to_string());
    assert_eq!(http(addr, "DELETE", &path, &[], None).await.status, 204);
    assert_eq!(http(addr, "GET", &path, &[], None).await.status, 404);
    assert_eq!(
        get_json(addr, "/api/v1/macros")
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn macro_actions_send_slides_to_the_stage_and_play_playlists() {
    let fx = fixture("macro-layers");
    // A media playlist (bin) holding the blue background; an audio playlist of two tones.
    let bin = MediaBin {
        name: "Backgrounds".into(),
        browser: BinBrowser::Media,
        kind: MediaBinKind::Manual {
            items: vec![MediaBinItem {
                id: MediaBinItemId::new(),
                name: None,
                enabled: true,
                trigger: MediaTrigger::new(fx.asset.id, MediaLayer::Background),
                added_at: None,
            }],
        },
        ..MediaBin::default()
    };
    write_doc(&fx.dir, "portable", "mediaBin", &bin.id.0.to_string(), &bin);
    let mut items = Vec::new();
    for (name, f) in [("pre-one", 440.0), ("pre-two", 660.0)] {
        tone_file(&fx.dir.join("media").join(format!("{name}.wav")), f, 3.0);
        let a = add_asset(&fx, name, "wav", MediaKind::Audio);
        items.push(PlaylistItem::new(PlaylistItemKind::Media(
            MediaTrigger::new(a.id, MediaLayer::Audio),
        )));
    }
    let playlist = PlaylistNode {
        name: "Pre-service".into(),
        kind: PlaylistNodeKind::Playlist {
            purpose: PlaylistPurpose::Audio,
            items: items.clone(),
        },
        ..PlaylistNode::default()
    };
    write_doc(
        &fx.dir,
        "portable",
        "playlistNode",
        &playlist.id.0.to_string(),
        &playlist,
    );
    let stage_only = mac(
        "Stage only",
        "a",
        vec![ActionKind::SlideDestination {
            target: SlideTarget::StageOnly,
        }],
    );
    let everyone = mac(
        "Everyone",
        "b",
        vec![ActionKind::SlideDestination {
            target: SlideTarget::All,
        }],
    );
    let walk_in = mac(
        "Walk-in",
        "c",
        vec![
            ActionKind::MediaPlaylist {
                bin: Link::to(bin.id),
                item: None,
            },
            ActionKind::AudioPlaylist {
                playlist: Link::to(playlist.id),
                item: Some(items[1].id),
            },
        ],
    );
    // Items that are gone (an import's item that wasn't found): the first enabled ones.
    let gone = mac(
        "Gone items",
        "d",
        vec![
            ActionKind::MediaPlaylist {
                bin: Link::to(bin.id),
                item: Some(MediaBinItemId::new()),
            },
            ActionKind::AudioPlaylist {
                playlist: Link::to(playlist.id),
                item: Some(model::PlaylistItemId::new()),
            },
        ],
    );
    for m in [&stage_only, &everyone, &walk_in, &gone] {
        write_macro(&fx, m);
    }
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    a.ok(json!({"type": "setLook", "look": fx.plain_look.id.0.to_string()}))
        .await;
    a.ok(json!({"type": "triggerSlide", "presentation": fx.song.id.0.to_string(), "index": 0}))
        .await;
    assert_eq!(a.state["slideDestination"], "all");
    wait_frame(&server, 0, "the slide on the audience screen", |i| {
        count(i, 40, 230, WHITE, 30) > 200
    })
    .await;

    trigger(&mut a, &stage_only).await;
    assert_eq!(a.state["slideDestination"], "stageOnly");
    // The slide stays live (the stage follows it); the audience screen leaves it out.
    assert!(!a.state["layers"]["slide"].is_null());
    wait_frame(&server, 0, "no slide on the audience screen", |i| {
        count(i, 0, H, WHITE, 30) == 0
    })
    .await;
    trigger(&mut a, &everyone).await;
    assert_eq!(a.state["slideDestination"], "all");
    wait_frame(&server, 0, "the slide back", |i| {
        count(i, 40, 230, WHITE, 30) > 200
    })
    .await;

    a.ok(json!({"type": "clearAll"})).await;
    trigger(&mut a, &walk_in).await;
    assert_eq!(a.state["layers"]["media"]["name"], "Blue background");
    assert_eq!(a.state["layers"]["audio"]["name"], "pre-two");
    assert_eq!(
        a.state["audio"]["playlist"]["item"],
        items[1].id.0.to_string(),
        "{}",
        a.state["audio"]
    );

    a.ok(json!({"type": "clearAll"})).await;
    trigger(&mut a, &gone).await;
    assert_eq!(a.state["layers"]["media"]["name"], "Blue background");
    assert_eq!(
        a.state["audio"]["playlist"]["item"],
        items[0].id.0.to_string(),
        "{}",
        a.state["audio"]
    );
    server.shutdown().await.unwrap();
}

/// Reads one HTTP request (head and a `Content-Length` body) and answers `204`; the request
/// line and the body.
async fn serve_one(l: tokio::net::TcpListener) -> (String, String) {
    let (mut s, _) = l.accept().await.unwrap();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = s.read(&mut chunk).await.unwrap();
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let len = text[..end]
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            if buf.len() >= end + 4 + len || n == 0 {
                s.write_all(
                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
                let first = text.lines().next().unwrap_or_default().to_string();
                return (first, text[end + 4..].to_string());
            }
        }
        if n == 0 {
            panic!("the request ended early: {text:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn communication_actions_send_udp_tcp_and_http() {
    let fx = fixture("macro-comm");
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    // A port nothing listens on (bound, then closed).
    let closed: SocketAddr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    // This machine's listeners stand in for other devices (never a target otherwise).
    let _allowed: Vec<_> = [
        udp.local_addr().unwrap(),
        tcp.local_addr().unwrap(),
        web.local_addr().unwrap(),
        closed,
    ]
    .into_iter()
    .map(vesper_server::communication::allow_test_target)
    .collect();
    let comm = |protocol, address: String, message: &str, method| ActionKind::Communication {
        protocol,
        address,
        message: message.into(),
        method,
    };
    let send = mac(
        "Cues",
        "a",
        vec![
            comm(
                CommProtocol::Udp,
                udp.local_addr().unwrap().to_string(),
                r"GO 1\r",
                HttpMethod::Get,
            ),
            comm(
                CommProtocol::Tcp,
                tcp.local_addr().unwrap().to_string(),
                r"\x02PWR ON\x03",
                HttpMethod::Get,
            ),
            comm(
                CommProtocol::Http,
                format!("http://{}/scene/2", web.local_addr().unwrap()),
                "{\"on\":true}",
                HttpMethod::Post,
            ),
        ],
    );
    let fail = mac(
        "Nobody",
        "b",
        vec![comm(
            CommProtocol::Tcp,
            closed.to_string(),
            "x",
            HttpMethod::Get,
        )],
    );
    // This machine (a port no test allowed): refused when it runs, the operator told.
    let home = mac(
        "Home",
        "c",
        vec![comm(
            CommProtocol::Tcp,
            "127.0.0.1:5556".into(),
            "x",
            HttpMethod::Get,
        )],
    );
    write_macro(&fx, &send);
    write_macro(&fx, &fail);
    write_macro(&fx, &home);
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    let http_req = tokio::spawn(serve_one(web));
    trigger(&mut a, &send).await;

    let mut buf = [0u8; 64];
    let (n, _) = tokio::time::timeout(Duration::from_secs(10), udp.recv_from(&mut buf))
        .await
        .expect("a UDP datagram")
        .unwrap();
    assert_eq!(&buf[..n], b"GO 1\r");
    let (mut conn, _) = tokio::time::timeout(Duration::from_secs(10), tcp.accept())
        .await
        .expect("a TCP connection")
        .unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), conn.read_to_end(&mut got))
        .await
        .expect("the TCP text")
        .unwrap();
    assert_eq!(got, b"\x02PWR ON\x03");
    let (line, body) = tokio::time::timeout(Duration::from_secs(10), http_req)
        .await
        .expect("an HTTP request")
        .unwrap();
    assert_eq!(line, "POST /scene/2 HTTP/1.1");
    assert_eq!(body, "{\"on\":true}");

    // A device that doesn't answer: the operator is told.
    trigger(&mut a, &fail).await;
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let m: Value = a.next_any().await;
        if m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("Sending to") {
            assert_eq!(m["level"], "warning", "{m}");
            break;
        }
        assert!(Instant::now() < end, "no notice for the failed send");
    }
    trigger(&mut a, &home).await;
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let m: Value = a.next_any().await;
        if m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("this machine") {
            break;
        }
        assert!(Instant::now() < end, "no notice for the refused send");
    }
    server.shutdown().await.unwrap();
}

/// Whoever may edit macros adds or changes communication actions; this machine is never a
/// target, whoever asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn operators_write_communication_actions_but_never_to_this_machine() {
    use crate::site::{call, ok, operator_pcs};
    let fx = fixture("macro-comm-operator");
    let server = start_server_with(&fx, |c| {
        c.site = vesper_server::site::SiteConfig::loopback();
    })
    .await;
    let addr = server.addr;
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Booth"})),
    )
    .await;
    let booth = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    operator_pcs(addr, None).await;
    let action = |address: &str| json!({"id": "0a000000-0000-4000-8000-000000000010", "kind": {"type": "communication", "protocol": "tcp", "address": address, "message": "GO"}});
    let body = |address: &str| json!({"name": "Lights", "actions": [action(address)]});

    // An operator adds one and changes where it sends.
    let made = ok(
        &call(
            addr,
            "POST",
            "/api/v1/macros",
            Some(&booth),
            Some(body("192.0.2.10:9000")),
        )
        .await,
        201,
        "an operator's",
    );
    let path = format!("/api/v1/macros/{}", made["id"].as_str().unwrap());
    let mut moved = made.clone();
    moved.as_object_mut().unwrap().remove("revision");
    moved["actions"] = json!([action("192.0.2.11:9000")]);
    let r = call(addr, "PUT", &path, Some(&booth), Some(moved)).await;
    let got = ok(&r, 200, "an operator's change");
    assert_eq!(got["actions"][0]["kind"]["address"], "192.0.2.11:9000");

    // Never this machine, whoever asks.
    for to in [
        "127.0.0.1:5556",
        "localhost:5555",
        "[::1]:5555",
        "0.0.0.0:5555",
    ] {
        for token in [None, Some(booth.as_str())] {
            let r = call(addr, "POST", "/api/v1/macros", token, Some(body(to))).await;
            assert_eq!(r.status, 400, "{to}: {}", String::from_utf8_lossy(&r.body));
            assert!(String::from_utf8_lossy(&r.body).contains("this machine"));
        }
    }
    server.shutdown().await.unwrap();
}

/// A macro's communication actions go out one after the other, in list order; one that fails
/// doesn't stop the ones after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn communication_actions_run_in_list_order() {
    let fx = fixture("macro-comm-order");
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let closed: SocketAddr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let _allowed = [
        vesper_server::communication::allow_test_target(udp.local_addr().unwrap()),
        vesper_server::communication::allow_test_target(closed),
    ];
    let mut actions = vec![ActionKind::Communication {
        protocol: CommProtocol::Tcp,
        address: closed.to_string(),
        message: "x".into(),
        method: HttpMethod::Get,
    }];
    for i in 1..=16 {
        actions.push(ActionKind::Communication {
            protocol: CommProtocol::Udp,
            address: udp.local_addr().unwrap().to_string(),
            message: format!("CUE {i}"),
            method: HttpMethod::Get,
        });
    }
    let cues = mac("Cues in order", "a", actions);
    write_macro(&fx, &cues);
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    trigger(&mut a, &cues).await;
    let mut got = Vec::new();
    let mut buf = [0u8; 64];
    for _ in 1..=16 {
        let (n, _) = tokio::time::timeout(Duration::from_secs(10), udp.recv_from(&mut buf))
            .await
            .expect("a UDP datagram")
            .unwrap();
        got.push(String::from_utf8_lossy(&buf[..n]).into_owned());
    }
    let want: Vec<String> = (1..=16).map(|i| format!("CUE {i}")).collect();
    assert_eq!(got, want);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capture_actions_start_and_stop_recording() {
    let fx = fixture("macro-capture");
    let start = mac(
        "Record",
        "a",
        vec![ActionKind::Capture {
            operation: CaptureOperation::StartRecording,
        }],
    );
    let stop = mac(
        "Stop everything",
        "b",
        vec![ActionKind::Capture {
            operation: CaptureOperation::StopAll,
        }],
    );
    write_macro(&fx, &start);
    write_macro(&fx, &stop);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let s = get_json(addr, "/api/v1/streaming").await;
    if !s["encoders"]
        .as_array()
        .is_some_and(|e| e.iter().any(|e| e["codec"] == "h264"))
    {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
        server.shutdown().await.unwrap();
        return;
    }
    let mut a = Client::connect(addr, "").await;
    let status = || async { get_json(addr, "/api/v1/streaming/status").await };
    trigger(&mut a, &start).await;
    let end = Instant::now() + Duration::from_secs(20);
    while status().await["recording"]["state"] != "live" {
        assert!(Instant::now() < end, "never recording: {}", status().await);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    trigger(&mut a, &stop).await;
    let end = Instant::now() + Duration::from_secs(20);
    while !status().await["recording"].is_null() {
        assert!(Instant::now() < end, "still recording: {}", status().await);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_macros_run_when_the_server_starts() {
    let fx = fixture("macro-startup");
    let mut m = mac(
        "Startup",
        "a",
        vec![ActionKind::Look {
            look: Link::to(fx.plain_look.id),
        }],
    );
    m.run_on_startup = true;
    m.id = model::MacroId::from_uuid(uuid::Uuid::from_u128(1));
    write_macro(&fx, &m);
    // Also at startup, before "Startup" in list order (name ignoring case), after it by ID and
    // by name with case: it runs first, so "Startup"'s look is the one left.
    let mut first = mac(
        "b first",
        "a",
        vec![ActionKind::Look {
            look: Link::to(fx.default_look.id),
        }],
    );
    first.run_on_startup = true;
    first.id = model::MacroId::from_uuid(uuid::Uuid::from_u128(2));
    write_macro(&fx, &first);
    // Not at startup: never runs by itself.
    let other = mac(
        "Later",
        "b",
        vec![ActionKind::SlideDestination {
            target: SlideTarget::StageOnly,
        }],
    );
    write_macro(&fx, &other);
    // Off by default: macros are the site's, so a server runs them only when its own setting
    // says so.
    let server = start_server(&fx, true, false).await;
    assert_eq!(
        get_json(server.addr, "/api/v1/startup-macros").await,
        json!({"runHere": false})
    );
    let s = get_json(server.addr, "/api/v1/state").await["state"].clone();
    assert_ne!(s["activeLook"], fx.plain_look.id.0.to_string(), "{s}");
    let on = http(
        server.addr,
        "PUT",
        "/api/v1/startup-macros",
        &[],
        Some(json!({"runHere": true})),
    )
    .await;
    assert_eq!(on.status, 200);
    server.shutdown().await.unwrap();
    assert!(fx.dir.join("machine/startup-macros.json").is_file());

    let server = start_server(&fx, true, false).await;
    assert_eq!(
        get_json(server.addr, "/api/v1/startup-macros").await,
        json!({"runHere": true})
    );
    let s = get_json(server.addr, "/api/v1/state").await["state"].clone();
    assert_eq!(s["activeLook"], fx.plain_look.id.0.to_string(), "{s}");
    assert_eq!(s["slideDestination"], "all");
    server.shutdown().await.unwrap();
}

/// Review 4: slide- and presentation-level writes check their communication actions as
/// `addSlideAction` does (never this machine); an HTTP action Oriel's Add Action starts
/// (`http://`) saves; removing an action and undoing it works.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slide_and_presentation_writes_check_communication_actions() {
    let fx = fixture("comm-slide-writes");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let pid = fx.song.id.0.to_string();
    let edits = format!("/api/v1/presentations/{pid}/edits");
    let p = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    let section = p["sections"][0]["id"].clone();
    let slide = p["sections"][0]["slides"][0].clone();
    let action = |id: &str, protocol: &str, address: &str| json!({"id": id, "kind": {"type": "communication", "protocol": protocol, "address": address}});
    let edit = |ops: Value| http(addr, "POST", &edits, &[], Some(json!({"ops": ops})));
    let refused = |r: &Resp, what: &str| {
        let body = String::from_utf8_lossy(&r.body);
        assert_eq!(r.status, 400, "{what}: {body}");
        assert!(body.contains("this machine"), "{what}: {body}");
    };

    // Oriel's "HTTP request…" starts as `http://`: saved.
    let http_action = action("0a000000-0000-4000-8000-000000000021", "http", "http://");
    let r = edit(json!([{"type": "addSlideAction", "slide": slide["id"], "action": http_action}]))
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));

    // A whole slide carrying an action to this machine: refused, replaced or added.
    let own = action(
        "0a000000-0000-4000-8000-000000000022",
        "tcp",
        "127.0.0.1:5556",
    );
    let mut bad =
        get_json(addr, &format!("/api/v1/presentations/{pid}")).await["sections"][0]["slides"][0]
            .clone();
    bad["actions"].as_array_mut().unwrap().push(own.clone());
    refused(
        &edit(json!([{"type": "replaceSlide", "slide": bad}])).await,
        "replaceSlide",
    );
    let mut added = bad.clone();
    added["id"] = json!("0b000000-0000-4000-8000-000000000023");
    refused(
        &edit(json!([{"type": "addSlide", "section": section, "slide": added}])).await,
        "addSlide",
    );
    // A new presentation's document likewise.
    let mut doc = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    doc["id"] = json!("0c000000-0000-4000-8000-000000000024");
    doc["name"] = json!("Copy");
    doc.as_object_mut().unwrap().remove("revision");
    doc["sections"][0]["slides"][0]["actions"] = json!([own]);
    let r = http(
        addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": doc})),
    )
    .await;
    refused(&r, "POST /presentations");

    // Removing the HTTP action and undoing it: the undo applies.
    let r = edit(json!([{"type": "removeSlideAction", "slide": slide["id"],
        "action": "0a000000-0000-4000-8000-000000000021"}]))
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let inverse = serde_json::from_slice::<Value>(&r.body).unwrap()["inverse"].clone();
    let r = edit(inverse).await;
    assert_eq!(r.status, 200, "undo: {}", String::from_utf8_lossy(&r.body));
    server.shutdown().await.unwrap();
}

/// Review 5: a write checks only the actions it adds or changes. Actions a presentation or a
/// macro stored before a check existed (one to this machine, a delay out of range from an older
/// import) stay through edits, duplicates, themes, and come back by an undo of a delete or a
/// trash restore, after a restart too (the presentation's own earlier copies: its history
/// versions and trash entry, never another document's). New ones are refused, `addSection`'s
/// slides included.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stored_actions_stay_and_only_new_ones_are_checked() {
    let fx = fixture("stored-actions");
    let comm = |protocol, address: &str| {
        SlideAction::new(ActionKind::Communication {
            protocol,
            address: address.into(),
            message: "GO".into(),
            method: HttpMethod::Get,
        })
    };
    let own = comm(CommProtocol::Tcp, "127.0.0.1:5556");
    let mut late = comm(CommProtocol::Udp, "192.0.2.10:9000");
    late.delay = -2.0;
    let mut song = fx.song.clone();
    let slide = song.sections[0].slides[0].id.0.to_string();
    song.sections[0].slides[0].actions = vec![own.clone(), late.clone()];
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &song.id.0.to_string(),
        &song,
    );
    let mut lights = mac("Lights", "a", Vec::new());
    lights.actions = vec![own.duplicate()];
    write_macro(&fx, &lights);
    let pid = song.id.0.to_string();
    let doc_path = format!("/api/v1/presentations/{pid}");
    let edits = format!("{doc_path}/edits");
    let text = |r: &Resp| String::from_utf8_lossy(&r.body).to_string();
    let edit = |addr, ops: Value| {
        let edits = edits.clone();
        async move { http(addr, "POST", &edits, &[], Some(json!({"ops": ops}))).await }
    };
    let actions = |p: &Value| p["sections"][0]["slides"][0]["actions"].clone();
    let stored = json!([own, late]);

    let mut server = start_server(&fx, true, false).await;
    let addr = server.addr;
    // Duplicated (new action IDs, same actions), and the duplicate undone.
    let r = edit(addr, json!([{"type": "duplicateSlide", "slide": slide}])).await;
    assert_eq!(r.status, 200, "duplicateSlide: {}", text(&r));
    let r = edit(addr, r.json()["inverse"].clone()).await;
    assert_eq!(r.status, 200, "undo duplicateSlide: {}", text(&r));
    // A theme applied (each slide replaced, its actions as they were).
    let theme = get_json(addr, "/api/v1/themes").await[0]["id"].clone();
    let r = edit(addr, json!([{"type": "applyTheme", "theme": theme}])).await;
    assert_eq!(r.status, 200, "applyTheme: {}", text(&r));
    let p = get_json(addr, &doc_path).await;
    assert_eq!(actions(&p), stored, "{p}");

    // Changed, the action is checked again; a new one (or another document's copy) too.
    let mut changed = serde_json::to_value(&own).unwrap();
    changed["kind"]["message"] = json!("STOP");
    let r = edit(
        addr,
        json!([{"type": "setSlideAction", "slide": slide, "action": changed}]),
    )
    .await;
    assert_eq!(r.status, 400, "a changed action is checked: {}", text(&r));
    assert!(text(&r).contains("this machine"), "{}", text(&r));
    let second = fx.second.id.0.to_string();
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/presentations/{second}/edits"),
        &[],
        Some(json!({"ops": [{"type": "addSlideAction",
            "slide": fx.second.sections[0].slides[0].id, "action": own}]})),
    )
    .await;
    assert_eq!(r.status, 400, "another document's copy: {}", text(&r));
    let mut fresh = late.duplicate();
    fresh.delay = 5000.0;
    let r = edit(
        addr,
        json!([{"type": "addSlideAction", "slide": slide, "action": fresh}]),
    )
    .await;
    assert_eq!(r.status, 400, "a new delay out of range: {}", text(&r));
    // addSection checks its slides' actions.
    let mut new_slide = song.sections[0].slides[1].clone();
    new_slide.id = model::SlideId::new();
    new_slide.actions = vec![comm(CommProtocol::Tcp, "127.0.0.1:5557")];
    let section = json!({"id": model::SectionId::new(), "name": "Tag", "slides": [new_slide]});
    let r = edit(addr, json!([{"type": "addSection", "section": section}])).await;
    assert_eq!(r.status, 400, "addSection: {}", text(&r));
    assert!(text(&r).contains("this machine"), "{}", text(&r));

    // The slide deleted; after a restart its undo brings it back.
    let r = edit(addr, json!([{"type": "deleteSlide", "slide": slide}])).await;
    assert_eq!(r.status, 200, "deleteSlide: {}", text(&r));
    let undo = r.json()["inverse"].clone();
    server.shutdown().await.unwrap();
    server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let r = edit(addr, undo).await;
    assert_eq!(r.status, 200, "undo deleteSlide: {}", text(&r));
    assert_eq!(actions(&get_json(addr, &doc_path).await), stored);

    // The presentation deleted; after a restart the trash restores it.
    let r = http(addr, "DELETE", &doc_path, &[], None).await;
    assert_eq!(r.status, 200, "delete: {}", text(&r));
    server.shutdown().await.unwrap();
    server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let trash = get_json(addr, "/api/v1/codex/trash").await;
    let entry = trash
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "presentation")
        .expect("the song in the trash")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/codex/trash/{entry}/restore"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "trash restore: {}", text(&r));
    assert_eq!(actions(&get_json(addr, &doc_path).await), stored);
    // Deleted again, Oriel's undo (the document posted back with its ID) brings it back; the
    // same document under a new ID is a new presentation, checked.
    let r = http(addr, "DELETE", &doc_path, &[], None).await;
    assert_eq!(r.status, 200, "delete: {}", text(&r));
    let doc = r.json()["documents"][0].clone();
    let mut copy = doc.clone();
    copy["id"] = json!(uuid::Uuid::new_v4());
    let r = http(
        addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": copy})),
    )
    .await;
    assert_eq!(r.status, 400, "a new presentation: {}", text(&r));
    let r = http(
        addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": doc})),
    )
    .await;
    assert_eq!(r.status, 201, "undo of the delete: {}", text(&r));
    assert_eq!(actions(&get_json(addr, &doc_path).await), stored);

    // A macro keeps its stored action through a rename, and comes back after its delete.
    let mpath = format!("/api/v1/macros/{}", lights.id.0);
    let mut m = get_json(addr, &mpath).await;
    m["name"] = json!("Stage lights");
    let r = http(addr, "PUT", &mpath, &[], Some(m)).await;
    assert_eq!(r.status, 200, "macro rename: {}", text(&r));
    let r = http(addr, "DELETE", &mpath, &[], None).await;
    assert!(r.status < 300, "macro delete: {}", text(&r));
    let body = json!({"id": lights.id, "name": "Stage lights", "actions": lights.actions});
    let r = http(addr, "POST", "/api/v1/macros", &[], Some(body)).await;
    assert_eq!(r.status, 201, "macro undo of the delete: {}", text(&r));
    let body = json!({"name": "New", "actions": [comm(CommProtocol::Tcp, "127.0.0.1:5558")]});
    let r = http(addr, "POST", "/api/v1/macros", &[], Some(body)).await;
    assert_eq!(r.status, 400, "a new macro's action: {}", text(&r));
    server.shutdown().await.unwrap();
}

/// A macro edit that drops an action stored before a check refused it (here one to this
/// machine, saved by an older version) is undone after a restart: Oriel's undo `PUT`s the
/// macro as it was, and the action comes back from the macro's copy the edit replaced (a
/// macro's last 20 copies, kept on disk for undo only; no versions REST). A new action to this machine is still refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn undo_of_a_macro_edit_keeps_its_stored_action_after_a_restart() {
    let fx = fixture("macro-undo-stored");
    let comm = |address: &str| {
        SlideAction::new(ActionKind::Communication {
            protocol: CommProtocol::Tcp,
            address: address.into(),
            message: "GO".into(),
            method: HttpMethod::Get,
        })
    };
    let own = comm("127.0.0.1:5556");
    let other = comm("192.0.2.10:9000");
    let mut lights = mac("Lights", "a", Vec::new());
    lights.actions = vec![own.clone(), other.clone()];
    write_macro(&fx, &lights);
    let mpath = format!("/api/v1/macros/{}", lights.id.0);
    let text = |r: &Resp| String::from_utf8_lossy(&r.body).to_string();

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut before = get_json(addr, &mpath).await;
    before.as_object_mut().unwrap().remove("revision");
    assert_eq!(before["actions"], json!([own, other]), "{before}");
    let mut edited = before.clone();
    edited["actions"] = json!([other]);
    let r = http(addr, "PUT", &mpath, &[], Some(edited)).await;
    assert_eq!(r.status, 200, "the edit: {}", text(&r));
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/codex/history/macro/{}", lights.id.0),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 400, "no versions for a macro: {}", text(&r));
    server.shutdown().await.unwrap();

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let r = http(addr, "PUT", &mpath, &[], Some(before.clone())).await;
    assert_eq!(r.status, 200, "the undo: {}", text(&r));
    assert_eq!(get_json(addr, &mpath).await["actions"], json!([own, other]));
    let mut fresh = before.clone();
    fresh["actions"] = json!([own, other, comm("127.0.0.1:5557")]);
    let r = http(addr, "PUT", &mpath, &[], Some(fresh)).await;
    assert_eq!(r.status, 400, "a new action to this machine: {}", text(&r));
    assert!(text(&r).contains("this machine"), "{}", text(&r));
    server.shutdown().await.unwrap();
}

/// A slide with an action of a kind this version doesn't have ("Start Track", once): it loads,
/// is shown with that action skipped, and is edited and saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slide_with_an_unknown_action_loads_shows_and_saves() {
    let fx = fixture("slide-unknown-action");
    let mut song = serde_json::to_value(&fx.song).unwrap();
    song["sections"][0]["slides"][0]["actions"] = json!([
        {"id": "0a000000-0000-4000-8000-000000000031",
         "kind": {"type": "cantorTrack", "track": "Song A", "countIn": false}},
    ]);
    let pid = fx.song.id.0.to_string();
    write_doc(&fx.dir, "portable", "presentation", &pid, &song);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut a = Client::connect(addr, "").await;
    let skipped = a.state["diagnostics"]["skippedActions"].as_u64().unwrap();
    a.ok(json!({"type": "triggerSlide", "presentation": pid, "index": 0}))
        .await;
    assert_eq!(a.state["layers"]["slide"]["slideIndex"], 0);
    assert_eq!(
        a.state["diagnostics"]["skippedActions"].as_u64().unwrap() - skipped,
        1
    );
    let doc = format!("/api/v1/presentations/{pid}");
    let slide = get_json(addr, &doc).await["sections"][0]["slides"][0].clone();
    assert_eq!(slide["actions"][0]["kind"]["type"], "unknown", "{slide}");
    // The whole slide written back, then another action beside it.
    let clear = json!({"id": "0a000000-0000-4000-8000-000000000032",
        "kind": {"type": "clearLayer", "targets": [{"layer": "audio"}]}});
    for op in [
        json!({"type": "replaceSlide", "slide": slide}),
        json!({"type": "addSlideAction", "slide": slide["id"], "action": clear}),
    ] {
        let r = http(
            addr,
            "POST",
            &format!("{doc}/edits"),
            &[],
            Some(json!({ "ops": [op] })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    }
    let p = get_json(addr, &doc).await;
    assert_eq!(
        p["sections"][0]["slides"][0]["actions"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{p}"
    );
    server.shutdown().await.unwrap();
}

/// Review 5: an HTTP action not filled in yet (`http://`) is skipped when it runs, counted in
/// `skippedActions`, with no notice; the actions after it run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http_action_without_a_host_is_skipped() {
    let fx = fixture("macro-comm-unfinished");
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let _allowed = vesper_server::communication::allow_test_target(tcp.local_addr().unwrap());
    let m = mac(
        "Unfinished",
        "a",
        vec![
            ActionKind::Communication {
                protocol: CommProtocol::Http,
                address: "http://".into(),
                message: String::new(),
                method: HttpMethod::Get,
            },
            ActionKind::Communication {
                protocol: CommProtocol::Tcp,
                address: tcp.local_addr().unwrap().to_string(),
                message: "GO".into(),
                method: HttpMethod::Get,
            },
        ],
    );
    write_macro(&fx, &m);
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    let skipped = a.state["diagnostics"]["skippedActions"].as_u64().unwrap();
    trigger(&mut a, &m).await;
    assert_eq!(
        a.state["diagnostics"]["skippedActions"].as_u64().unwrap() - skipped,
        1,
        "{}",
        a.state["diagnostics"]
    );
    let (mut conn, _) = tokio::time::timeout(Duration::from_secs(10), tcp.accept())
        .await
        .expect("the TCP action after it ran")
        .unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), conn.read_to_end(&mut got))
        .await
        .expect("the TCP text")
        .unwrap();
    assert_eq!(got, b"GO");
    // Anything the HTTP action said has arrived by the next result.
    a.ok(json!({"type": "clearAll"})).await;
    let notices: Vec<&Value> = a
        .events
        .iter()
        .filter(|e| {
            let m = e["message"].as_str().unwrap_or("");
            e["type"] == "notice" && (m.contains("Sending to") || m.contains("no host"))
        })
        .collect();
    assert!(notices.is_empty(), "{notices:?}");
    server.shutdown().await.unwrap();
}

/// Action delays: a macro's delayed action runs after its delay, not before; Clear All cancels
/// it, a slide change doesn't. A slide's delayed action runs after its delay unless another
/// slide is triggered on its layer or its layer is cleared first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delayed_actions_run_after_their_delay_unless_cancelled() {
    const DELAY: f64 = 0.4;
    // Long enough after the delay for an action that wasn't cancelled to have run.
    const PAST_IT: Duration = Duration::from_millis(1200);
    let fx = fixture("action-delays");
    let plain = fx.plain_look.id.0.to_string();
    let default = fx.default_look.id.0.to_string();
    let delayed_look = || SlideAction {
        delay: DELAY,
        ..SlideAction::new(ActionKind::Look {
            look: Link::to(fx.plain_look.id),
        })
    };
    let later = Macro {
        name: "Later".into(),
        sort_key: "a".into(),
        actions: vec![delayed_look()],
        ..Macro::default()
    };
    write_macro(&fx, &later);
    // The second song's first slide switches to the plain look after the delay.
    let mut song = fx.second.clone();
    song.sections[0].slides[0].actions.push(delayed_look());
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &song.id.0.to_string(),
        &song,
    );
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut a = Client::connect(addr, "").await;
    let look_now =
        move || async move { get_json(addr, "/api/v1/state").await["state"]["activeLook"].clone() };
    let slide =
        |i: u32| json!({"type": "triggerSlide", "presentation": song.id.0.to_string(), "index": i});

    // A macro: not at once, then after its delay.
    a.ok(json!({"type": "setLook", "look": default})).await;
    let t0 = Instant::now();
    trigger(&mut a, &later).await;
    assert_eq!(a.state["activeLook"], default.as_str());
    a.wait_state("the macro's delayed look", |_, s| {
        s["activeLook"] == plain.as_str()
    })
    .await;
    let took = t0.elapsed();
    assert!(
        took >= Duration::from_secs_f64(DELAY - 0.01),
        "ran after {took:?}"
    );

    // Clear All cancels it.
    a.ok(json!({"type": "setLook", "look": default})).await;
    trigger(&mut a, &later).await;
    a.ok(json!({"type": "clearAll"})).await;
    tokio::time::sleep(PAST_IT).await;
    assert_eq!(
        look_now().await,
        default.as_str(),
        "Clear All cancels a macro's delayed action"
    );

    // A slide's delayed action runs after its delay.
    let t0 = Instant::now();
    a.ok(slide(0)).await;
    assert_eq!(a.state["activeLook"], default.as_str());
    a.wait_state("the slide's delayed look", |_, s| {
        s["activeLook"] == plain.as_str()
    })
    .await;
    assert!(t0.elapsed() >= Duration::from_secs_f64(DELAY - 0.01));

    // Another slide on the layer cancels it.
    a.ok(json!({"type": "setLook", "look": default})).await;
    a.ok(slide(0)).await;
    a.ok(slide(1)).await;
    tokio::time::sleep(PAST_IT).await;
    assert_eq!(
        look_now().await,
        default.as_str(),
        "the next slide cancels the delayed action"
    );

    // Clearing the slide layer cancels it.
    a.ok(slide(0)).await;
    a.ok(json!({"type": "clearLayer", "layer": "slide"})).await;
    tokio::time::sleep(PAST_IT).await;
    assert_eq!(
        look_now().await,
        default.as_str(),
        "clearing the slide cancels it"
    );

    // A macro's delayed action outlives a slide change.
    trigger(&mut a, &later).await;
    a.ok(slide(1)).await;
    a.wait_state("the macro's look after a slide change", |_, s| {
        s["activeLook"] == plain.as_str()
    })
    .await;
    server.shutdown().await.unwrap();
}
