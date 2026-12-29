//! Transept's preview video socket (`/api/v1/transept/video`) end to end with a synthetic
//! picture source (a moving test pattern) and real WebSocket clients: the `stream` message and
//! its codec string, the 24-byte header, SPS + PPS + IDR on joining (an IDR forced for a client
//! that joins a running stream), sequences and generations (a size change starts a new one),
//! one encode and one source subscription per stream shared by every client, a slow client
//! dropped to the next keyframe with the discontinuity flag, the JPEG format, a stream without a
//! source saying why, and who may open the socket.
//!
//! The H.264 tests need an H.264 encoder on this machine (the GPU's, through the `render` group,
//! or OpenH264); they fail, saying so, where none opens.

use crate::common::*;
use futures_util::{SinkExt, StreamExt};
use protocol::{TranseptVideoHeader, TranseptVideoStream};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use vesper_server::site::SiteConfig;
use vesper_server::switcher::video::{TestPattern, nal_types, nal_units};

type VideoWs = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

/// What the socket sent: a text message, or a picture.
#[derive(Debug)]
enum Got {
    Text(Value),
    Picture(TranseptVideoHeader, Vec<u8>),
}

/// A request to the video socket with `auth` (a key, or `key#session`).
fn request(
    addr: SocketAddr,
    auth: Option<&str>,
) -> tokio_tungstenite::tungstenite::handshake::client::Request {
    let mut req = format!("ws://{addr}/api/v1/transept/video")
        .into_client_request()
        .unwrap();
    let (key, session) = match auth.map(|a| a.split_once('#')) {
        Some(Some((k, s))) => (Some(k), Some(s)),
        Some(None) => (auth, None),
        None => (None, None),
    };
    if let Some(k) = key {
        req.headers_mut()
            .insert("Authorization", format!("Bearer {k}").parse().unwrap());
    }
    if let Some(s) = session {
        req.headers_mut()
            .insert("X-Vesper-Session", s.parse().unwrap());
    }
    req
}

/// Opens the video socket; `recv_buffer` makes the client's TCP receive buffer that small (a
/// slow client's backlog reaches the server sooner).
async fn open(
    addr: SocketAddr,
    auth: Option<&str>,
    recv_buffer: Option<u32>,
) -> Result<VideoWs, tokio_tungstenite::tungstenite::Error> {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    if let Some(b) = recv_buffer {
        socket.set_recv_buffer_size(b).unwrap();
    }
    let tcp = socket.connect(addr).await.unwrap();
    tokio_tungstenite::client_async(request(addr, auth), tcp)
        .await
        .map(|(ws, _)| ws)
}

/// Sends a JSON text message on a socket opened with `connect_async`.
async fn send_any<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>, v: Value)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

async fn send(ws: &mut VideoWs, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

async fn next(ws: &mut VideoWs) -> Got {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(30), ws.next())
            .await
            .expect("a message in time")
            .expect("socket open")
            .expect("a message");
        match m {
            Message::Text(t) => return Got::Text(serde_json::from_str(t.as_str()).unwrap()),
            Message::Binary(b) => {
                let (h, payload) = TranseptVideoHeader::decode(&b).expect("a valid header");
                assert_eq!(b[0], 1, "header version");
                assert_eq!(b[3], 0, "reserved byte");
                return Got::Picture(h, payload.to_vec());
            }
            _ => continue,
        }
    }
}

/// The next text message (pictures on the way are skipped).
async fn next_text(ws: &mut VideoWs) -> Value {
    loop {
        if let Got::Text(v) = next(ws).await {
            return v;
        }
    }
}

/// The next picture of `stream`; text messages on the way are collected in `texts`.
async fn picture(
    ws: &mut VideoWs,
    stream: TranseptVideoStream,
    texts: &mut Vec<Value>,
) -> (TranseptVideoHeader, Vec<u8>) {
    loop {
        match next(ws).await {
            Got::Text(v) => {
                assert_ne!(v["type"], "streamError", "{v}");
                texts.push(v);
            }
            Got::Picture(h, p) if h.stream == stream => return (h, p),
            Got::Picture(..) => {}
        }
    }
}

/// Checks a keyframe: an IDR with SPS and PPS before it, and the codec string the SPS gives.
fn assert_keyframe(h: &TranseptVideoHeader, au: &[u8], codec: &str) {
    assert!(h.keyframe(), "{h:?}");
    let types = nal_types(au);
    let sps = types.iter().position(|t| *t == 7).expect("an SPS");
    let pps = types.iter().position(|t| *t == 8).expect("a PPS");
    let idr = types.iter().position(|t| *t == 5).expect("an IDR");
    assert!(
        sps < idr && pps < idr,
        "SPS and PPS before the IDR: {types:?}"
    );
    let s = nal_units(au)[sps];
    assert_eq!(
        codec,
        format!("avc1.{:02X}{:02X}{:02X}", s[1], s[2], s[3]),
        "the codec string is the SPS's"
    );
}

/// The next picture of `stream`, `streamError`s allowed on the way (the engine stopping and
/// starting says so); every text message on the way is collected in `texts`.
async fn picture_after_pauses(
    ws: &mut VideoWs,
    stream: TranseptVideoStream,
    texts: &mut Vec<Value>,
) -> (TranseptVideoHeader, Vec<u8>) {
    loop {
        match next(ws).await {
            Got::Text(v) => texts.push(v),
            Got::Picture(h, p) if h.stream == stream => return (h, p),
            Got::Picture(..) => {}
        }
    }
}

fn stream_message(v: &Value, stream: &str) -> bool {
    v["type"] == "stream" && v["stream"] == stream
}

#[tokio::test(flavor = "multi_thread")]
async fn h264_streams_start_with_a_keyframe_and_share_one_encode() {
    let fx = fixture("transept-video-h264");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let pattern = Arc::new(TestPattern::new(1280, 720, (30, 1), false));
    server
        .shared
        .switcher
        .here()
        .unwrap()
        .video
        .set_source(pattern.clone());

    let mut a = open(addr, None, None).await.expect("the socket opens");
    send(&mut a, json!({"type": "subscribe", "streams": ["program"]})).await;
    let info = next_text(&mut a).await;
    assert!(stream_message(&info, "program"), "{info}");
    assert_eq!(
        (&info["width"], &info["height"], &info["fps"]),
        (&json!(1280), &json!(720), &json!(30.0)),
        "{info}"
    );
    let codec = info["codec"].as_str().unwrap().to_string();
    assert!(codec.starts_with("avc1."), "{info}");
    let generation = info["generation"].as_u64().unwrap() as u32;
    eprintln!("Transept video codec here: {codec}");
    let mut texts = Vec::new();
    let (first, au) = picture(&mut a, TranseptVideoStream::Program, &mut texts).await;
    assert_keyframe(&first, &au, &codec);
    assert!(!first.discontinuity());
    assert_eq!(first.generation, generation);
    assert!(first.time_us > 0, "the engine's frame time");
    // Delta frames follow, one more each.
    let mut last = first.sequence;
    for _ in 0..20 {
        let (h, au) = picture(&mut a, TranseptVideoStream::Program, &mut texts).await;
        assert_eq!(h.sequence, last + 1, "sequences grow by one");
        assert_eq!(h.generation, generation);
        let types = nal_types(&au);
        assert!(
            types.iter().any(|t| matches!(t, 1 | 5)),
            "a picture: {types:?}"
        );
        last = h.sequence;
    }
    assert!(texts.is_empty(), "no other messages: {texts:?}");

    // A second client joins the same encode and gets a keyframe at once (forced, not the
    // next one of the 2 s GOP).
    let mut b = open(addr, None, None).await.expect("the socket opens");
    send(&mut b, json!({"type": "subscribe", "streams": ["program"]})).await;
    let info_b = next_text(&mut b).await;
    assert!(stream_message(&info_b, "program"), "{info_b}");
    assert_eq!(info_b["generation"], info["generation"]);
    let (hb, au) = picture(&mut b, TranseptVideoStream::Program, &mut Vec::new()).await;
    assert_keyframe(&hb, &au, info_b["codec"].as_str().unwrap());
    assert!(
        hb.sequence <= last + 15,
        "a forced keyframe on joining: {} frames after {last}",
        hb.sequence
    );
    // Client A sees that same shared frame (unless it fell behind meanwhile and dropped).
    let mut dropped = false;
    loop {
        let (h, _) = picture(&mut a, TranseptVideoStream::Program, &mut texts).await;
        dropped |= h.discontinuity();
        if h.sequence >= hb.sequence {
            if !dropped {
                assert_eq!(h.sequence, hb.sequence, "one encode for both");
                assert!(h.keyframe());
            }
            break;
        }
    }
    assert_eq!(
        pattern.running(),
        1,
        "one source subscription for the stream"
    );

    // A size change: a new generation, announced before its first (key)frame.
    pattern.set_size(640, 360);
    for ws in [&mut a, &mut b] {
        let mut texts = Vec::new();
        loop {
            let (h, au) = picture(ws, TranseptVideoStream::Program, &mut texts).await;
            if h.generation == generation {
                continue;
            }
            assert_eq!(h.generation, generation + 1, "{h:?}");
            let info = texts.last().expect("a stream message first");
            assert!(stream_message(info, "program"), "{info}");
            assert_eq!(info["generation"], generation + 1);
            assert_eq!(
                (&info["width"], &info["height"]),
                (&json!(640), &json!(360))
            );
            assert_keyframe(&h, &au, info["codec"].as_str().unwrap());
            break;
        }
    }

    // Another stream on the same socket: its own encode and source subscription.
    send(&mut a, json!({"type": "subscribe", "streams": ["preview"]})).await;
    let mut texts = Vec::new();
    let (hp, au) = picture(&mut a, TranseptVideoStream::Preview, &mut texts).await;
    let info_p = texts
        .iter()
        .find(|v| stream_message(v, "preview"))
        .expect("the preview's stream message");
    assert_keyframe(&hp, &au, info_p["codec"].as_str().unwrap());
    assert_eq!(pattern.running(), 2);

    // Unsubscribed and gone: nothing is encoded, the source is let go.
    send(
        &mut a,
        json!({"type": "unsubscribe", "streams": ["preview"]}),
    )
    .await;
    // A message that can't be read is answered with an error.
    send(
        &mut b,
        json!({"type": "subscribe", "streams": ["sideways"]}),
    )
    .await;
    loop {
        if let Got::Text(v) = next(&mut b).await {
            assert_eq!(v["type"], "error", "{v}");
            break;
        }
    }
    drop(a);
    drop(b);
    let deadline = Instant::now() + Duration::from_secs(10);
    while pattern.running() != 0 {
        assert!(Instant::now() < deadline, "the source still runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_client_drops_to_the_next_keyframe() {
    let fx = fixture("transept-video-slow");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    // Noise keeps the bit rate up, so the backlog builds fast.
    let pattern = Arc::new(TestPattern::new(1280, 720, (30, 1), true));
    let hub = server.shared.switcher.here().unwrap().video.clone();
    hub.set_source(pattern.clone());
    let mut ws = open(addr, None, Some(4096))
        .await
        .expect("the socket opens");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program"]}),
    )
    .await;
    let mut texts = Vec::new();
    let (first, au) = picture(&mut ws, TranseptVideoStream::Program, &mut texts).await;
    let codec = texts[0]["codec"].as_str().unwrap().to_string();
    assert_keyframe(&first, &au, &codec);

    // Not reading: the server's queue for it fills and it drops.
    let deadline = Instant::now() + Duration::from_secs(60);
    while hub.drops() == 0 {
        assert!(Instant::now() < deadline, "the slow client never dropped");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Reading again: pictures in order, then a keyframe flagged as after a gap.
    let mut last = first.sequence;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < deadline, "no discontinuity keyframe");
        let (h, au) = picture(&mut ws, TranseptVideoStream::Program, &mut texts).await;
        if h.discontinuity() {
            assert!(
                h.sequence > last + 1,
                "frames were dropped: {} after {last}",
                h.sequence
            );
            assert_keyframe(&h, &au, &codec);
            break;
        }
        assert_eq!(h.sequence, last + 1, "nothing missing before the flag");
        last = h.sequence;
    }
    // And it carries on from there.
    let (h, _) = picture(&mut ws, TranseptVideoStream::Program, &mut texts).await;
    assert!(!h.discontinuity());
    drop(ws);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn jpeg_pictures_and_a_stream_without_a_source() {
    let fx = fixture("transept-video-jpeg");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut ws = open(addr, None, None).await.expect("the socket opens");
    // No source yet (the server's own, until the engine's is set): the stream says why.
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["inputs"], "format": "jpeg"}),
    )
    .await;
    let e = next_text(&mut ws).await;
    assert_eq!(e["type"], "streamError", "{e}");
    assert_eq!(e["stream"], "inputs");
    assert!(e["message"].as_str().unwrap().contains("Transept"), "{e}");

    let pattern = Arc::new(TestPattern::new(320, 180, (30, 1), false));
    server
        .shared
        .switcher
        .here()
        .unwrap()
        .video
        .set_source(pattern.clone());
    let info = next_text(&mut ws).await;
    assert!(stream_message(&info, "inputs"), "{info}");
    assert_eq!(info["codec"], "jpeg");
    assert_eq!(info["fps"], 15.0, "at most 15 a second");
    let mut texts = Vec::new();
    let (h, jpeg) = picture(&mut ws, TranseptVideoStream::Inputs, &mut texts).await;
    assert!(h.keyframe() && !h.discontinuity());
    assert_eq!(h.generation, info["generation"].as_u64().unwrap() as u32);
    let img = image::load_from_memory(&jpeg).expect("a JPEG");
    assert_eq!((img.width(), img.height()), (320, 180));
    // About 15 a second, never the source's 30.
    let start = Instant::now();
    let mut n = 0;
    let mut last = h.sequence;
    while start.elapsed() < Duration::from_secs(2) {
        let (h, _) = picture(&mut ws, TranseptVideoStream::Inputs, &mut texts).await;
        assert_eq!(h.sequence, last + 1);
        last = h.sequence;
        n += 1;
    }
    assert!((10..=33).contains(&n), "{n} JPEGs in 2 s");
    drop(ws);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_operators_and_admins_open_the_video_socket() {
    use crate::site::{call, ok};
    let fx = fixture("transept-video-roles");
    let server = start_with_site(&fx, false, SiteConfig::loopback()).await;
    let addr = server.addr;
    let pair = async |name: &str| {
        let r = call(
            addr,
            "POST",
            "/api/v1/pair",
            None,
            Some(json!({"code": server.pairing_code(), "clientName": name})),
        )
        .await;
        ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
    };
    // Unpaired: refused.
    match open(addr, None, None).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => assert_eq!(r.status(), 401),
        other => panic!("an unpaired client: {other:?}"),
    }
    let a = pair("Booth").await;
    for (name, role) in [("root", "admin"), ("alice", "operator"), ("vic", "viewer")] {
        ok(
            &call(
                addr,
                "PUT",
                &format!("/api/v1/site/users/{name}"),
                Some(&a),
                Some(json!({"role": role, "password": format!("{name}-password")})),
            )
            .await,
            200,
            "add user",
        );
    }
    // Access "users": a session has its user's role; a PC nobody signed in on is a viewer.
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/setup",
            Some(&a),
            Some(json!({"access": "users"})),
        )
        .await,
        200,
        "users",
    );
    let signed_in = async |user: &str| {
        let t = pair(user).await;
        let s = ok(
            &call(
                addr,
                "POST",
                "/api/v1/site/session",
                Some(&t),
                Some(json!({"user": user, "password": format!("{user}-password")})),
            )
            .await,
            200,
            "sign in",
        );
        format!("{t}#{}", s["session"].as_str().unwrap())
    };
    let alice = signed_in("alice").await;
    let vic = signed_in("vic").await;
    let nobody = pair("Lobby").await;
    for (who, auth) in [("a viewer", vic.as_str()), ("nobody signed in", &nobody)] {
        match open(addr, Some(auth), None).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => {
                assert_eq!(r.status(), 403, "{who}")
            }
            other => panic!("{who}: {other:?}"),
        }
    }
    // An operator gets the socket (no source here: the stream says why).
    let mut ws = open(addr, Some(&alice), None)
        .await
        .expect("an operator opens it");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program"]}),
    )
    .await;
    let e = next_text(&mut ws).await;
    assert_eq!(e["type"], "streamError", "{e}");
    drop(ws);
    // A browser's WebSocket sends no headers: the key and the operator's session in the query
    // (on a PC that is only a viewer until someone signs in); the key alone is refused.
    let (key, session) = alice.split_once('#').unwrap();
    let in_query = |q: String| {
        format!("ws://{addr}/api/v1/transept/video?{q}")
            .into_client_request()
            .unwrap()
    };
    match tokio_tungstenite::connect_async(in_query(format!("token={key}"))).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => {
            assert_eq!(r.status(), 403, "the key alone is a viewer")
        }
        other => panic!("the key alone: {other:?}"),
    }
    let (mut ws, _) =
        tokio_tungstenite::connect_async(in_query(format!("token={key}&session={session}")))
            .await
            .expect("the key and the session in the query open it");
    send_any(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program"]}),
    )
    .await;
    let m = tokio::time::timeout(Duration::from_secs(30), ws.next())
        .await
        .expect("a message in time")
        .expect("socket open")
        .expect("a message");
    let e: Value = serde_json::from_str(m.to_text().unwrap()).unwrap();
    assert_eq!(e["type"], "streamError", "{e}");
    drop(ws);
    // Signing out while connected closes the socket (4003): the role is checked again with
    // the same session while it stays open.
    let mut ws = open(addr, Some(&alice), None)
        .await
        .expect("an operator opens it");
    ok(
        &call(addr, "DELETE", "/api/v1/site/session", Some(&alice), None).await,
        204,
        "sign out",
    );
    let code = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(f)))) => break Some(u16::from(f.code)),
                Some(Ok(_)) => continue,
                _ => break None,
            }
        }
    })
    .await
    .expect("closed in time");
    assert_eq!(code, Some(4003), "signed out: the socket closes");
    // The headphones monitor socket is checked the same way: opened with a session (no key
    // check would ever close it), it closes once that session signs out.
    let alice = signed_in("alice").await;
    let (key, session) = alice.split_once('#').unwrap();
    let (mut monitor, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/api/v1/transept/sound/monitor?token={key}&session={session}"
    ))
    .await
    .expect("an operator opens the monitor");
    ok(
        &call(addr, "DELETE", "/api/v1/site/session", Some(&alice), None).await,
        204,
        "sign out",
    );
    let code = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match monitor.next().await {
                Some(Ok(Message::Close(Some(f)))) => break Some(u16::from(f.code)),
                Some(Ok(_)) => continue,
                _ => break None,
            }
        }
    })
    .await
    .expect("the monitor closed in time");
    assert_eq!(code, Some(4003), "signed out: the monitor closes");
    // The refusals are audited.
    let audit = call(addr, "GET", "/api/v1/site/audit", Some(&a), None).await;
    let entries = audit.json();
    assert!(
        entries.to_string().contains("transept.video"),
        "the refusal audited: {entries}"
    );
    server.shutdown().await.unwrap();
}

/// `GET /api/v1/transept` until `pred` holds.
async fn transept_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let st = get_json(addr, "/api/v1/transept").await;
        if pred(&st) {
            return st;
        }
        assert!(Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A request to the server (trusted localhost) answered `status`; its JSON.
async fn answered(addr: SocketAddr, method: &str, path: &str, body: Value, status: u16) -> Value {
    let r = http(addr, method, path, &[], Some(body)).await;
    assert_eq!(
        r.status,
        status,
        "{method} {path}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

/// The real switcher engine as the source: program, the scene on preview and the multiview
/// each start with a keyframe; an engine restart is a new generation; while Transept is off
/// the streams say so.
#[tokio::test(flavor = "multi_thread")]
async fn the_engine_s_program_preview_and_multiview_come_as_video() {
    let fx = fixture("transept-video-engine");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    // Off: the stream says why.
    let mut ws = open(addr, None, None).await.expect("the socket opens");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program"]}),
    )
    .await;
    let e = next_text(&mut ws).await;
    assert_eq!(e["type"], "streamError", "{e}");
    assert!(e["message"].as_str().unwrap().contains("off"), "{e}");
    drop(ws);

    // Two cameras without a picture (black inputs), a scene each; program and preview set.
    let cams = "/api/v1/transept/cameras";
    let a = answered(addr, "POST", cams, json!({"name": "Cam A"}), 201).await["id"].clone();
    let b = answered(addr, "POST", cams, json!({"name": "Cam B"}), 201).await["id"].clone();
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": true}),
        200,
    )
    .await;
    let st = transept_until(addr, "the engine runs with its scenes", |t| {
        t["running"] == true && t["scenes"].as_array().is_some_and(|s| s.len() == 2)
    })
    .await;
    let scene = |cam: &Value| {
        st["scenes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["camera"] == *cam)
            .unwrap()["id"]
            .clone()
    };
    let (sa, sb) = (scene(&a), scene(&b));
    answered(
        addr,
        "POST",
        "/api/v1/transept/program",
        json!({"scene": sa}),
        200,
    )
    .await;
    answered(
        addr,
        "POST",
        "/api/v1/transept/preview",
        json!({"scene": sb}),
        200,
    )
    .await;
    let st = transept_until(addr, "buses read back", |t| {
        t["switcher"]["preview"] == sb && t["runningFormat"].is_object()
    })
    .await;
    eprintln!("Transept engine format here: {}", st["runningFormat"]);

    let mut ws = open(addr, None, None).await.expect("the socket opens");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program", "preview", "inputs"]}),
    )
    .await;
    let mut texts = Vec::new();
    // The first picture of each stream, in whatever order they come (each a keyframe: a
    // picture of another stream is never skipped while waiting for one).
    let mut first: [Option<(TranseptVideoHeader, Vec<u8>, Value)>; 3] = [None, None, None];
    while first.iter().any(Option::is_none) {
        match next(&mut ws).await {
            Got::Text(v) => {
                assert_ne!(v["type"], "streamError", "{v}");
                texts.push(v);
            }
            Got::Picture(h, au) => {
                let slot = &mut first[h.stream.wire() as usize];
                if slot.is_none() {
                    let info = texts
                        .iter()
                        .rev()
                        .find(|v| stream_message(v, h.stream.name()))
                        .unwrap_or_else(|| panic!("{:?}'s stream message: {texts:?}", h.stream))
                        .clone();
                    *slot = Some((h, au, info));
                }
            }
        }
    }
    for (h, au, info) in first.iter().flatten() {
        assert_keyframe(h, au, info["codec"].as_str().unwrap());
        assert_eq!(h.generation, info["generation"].as_u64().unwrap() as u32);
        if h.stream == TranseptVideoStream::Inputs {
            assert_eq!(
                (&info["width"], &info["height"]),
                (&json!(960), &json!(540))
            );
        } else {
            assert!(info["width"].as_u64().unwrap() >= 1280, "{info}");
        }
    }
    let generation = first[0].as_ref().unwrap().0.generation;

    // A restart: the program's next pictures are a new generation, announced first (the
    // restart itself may be told: "the engine is restarting").
    answered(addr, "POST", "/api/v1/transept/restart", json!({}), 200).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut texts = Vec::new();
    loop {
        assert!(
            Instant::now() < deadline,
            "no new generation after the restart"
        );
        let (h, au) = picture_after_pauses(&mut ws, TranseptVideoStream::Program, &mut texts).await;
        for t in texts.iter().filter(|t| t["type"] == "streamError") {
            assert!(t["message"].as_str().unwrap().contains("restarting"), "{t}");
        }
        if h.generation == generation {
            continue;
        }
        assert!(h.generation > generation, "{h:?}");
        let info = texts
            .iter()
            .rev()
            .find(|v| stream_message(v, "program"))
            .expect("the program's new stream message");
        assert_eq!(info["generation"], h.generation);
        assert_keyframe(&h, &au, info["codec"].as_str().unwrap());
        break;
    }
    drop(ws);
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": false}),
        200,
    )
    .await;
    server.shutdown().await.unwrap();
}

/// The engine stopping is told to the video's subscribers: Transept turned off → the reason;
/// on again → the stream's `stream` message and a keyframe.
#[tokio::test(flavor = "multi_thread")]
async fn turning_transept_off_and_on_is_told_to_the_video() {
    let fx = fixture("transept-video-off-on");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let cams = "/api/v1/transept/cameras";
    answered(addr, "POST", cams, json!({"name": "Cam A"}), 201).await;
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": true}),
        200,
    )
    .await;
    let st = transept_until(addr, "the engine runs with its scene", |t| {
        t["running"] == true && t["scenes"].as_array().is_some_and(|s| s.len() == 1)
    })
    .await;
    let scene = st["scenes"][0]["id"].clone();
    answered(
        addr,
        "POST",
        "/api/v1/transept/program",
        json!({"scene": scene}),
        200,
    )
    .await;

    // JPEG: no H.264 encoder needed for this one.
    let mut ws = open(addr, None, None).await.expect("the socket opens");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program"], "format": "jpeg"}),
    )
    .await;
    let mut texts = Vec::new();
    let (first, _) = picture(&mut ws, TranseptVideoStream::Program, &mut texts).await;
    assert!(first.keyframe());

    // Off: the reason comes (pictures already on their way are skipped).
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": false}),
        200,
    )
    .await;
    let e = next_text(&mut ws).await;
    assert_eq!(e["type"], "streamError", "{e}");
    assert_eq!(e["stream"], "program");
    assert_eq!(e["message"], "Transept was turned off", "{e}");

    // On again: the stream message (a new generation), then a keyframe.
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": true}),
        200,
    )
    .await;
    let mut texts = Vec::new();
    let (h, jpeg) = picture_after_pauses(&mut ws, TranseptVideoStream::Program, &mut texts).await;
    assert!(h.keyframe(), "{h:?}");
    assert!(h.generation > first.generation, "{h:?}");
    let info = texts
        .iter()
        .rev()
        .find(|v| stream_message(v, "program"))
        .unwrap_or_else(|| panic!("the program's stream message again: {texts:?}"));
    assert_eq!(info["generation"], h.generation);
    assert_eq!(info["codec"], "jpeg");
    image::load_from_memory(&jpeg).expect("a JPEG");
    drop(ws);
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": false}),
        200,
    )
    .await;
    server.shutdown().await.unwrap();
}

/// The previews as IDN media (capability `transeptIdnMedia`): subscribed as `idn`, Program,
/// Preview and the multiview are answered with the engine's IDN sources (no pictures on the
/// socket), the vertical streams with why not; the preview's source sends pictures to an IDN
/// receiver; the multiview is held while subscribed so and let go with the socket.
#[tokio::test(flavor = "multi_thread")]
async fn the_previews_are_offered_as_idn_sources() {
    use idn_open_protocol::input::{Input, InputConfig, InputEvent};

    let fx = fixture("transept-idn-media");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await["capabilities"].to_string();
    assert!(caps.contains("transeptIdnMedia"), "{caps}");

    // Off: each stream says why.
    let mut ws = open(addr, None, None).await.expect("the socket opens");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["preview"], "format": "idn"}),
    )
    .await;
    let e = next_text(&mut ws).await;
    assert_eq!(e["type"], "streamError", "{e}");
    assert!(e["message"].as_str().unwrap().contains("off"), "{e}");
    drop(ws);

    let cams = "/api/v1/transept/cameras";
    let a = answered(addr, "POST", cams, json!({"name": "Cam A"}), 201).await["id"].clone();
    let b = answered(addr, "POST", cams, json!({"name": "Cam B"}), 201).await["id"].clone();
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": true}),
        200,
    )
    .await;
    let st = transept_until(addr, "the engine runs with its scenes", |t| {
        t["running"] == true && t["scenes"].as_array().is_some_and(|s| s.len() == 2)
    })
    .await;
    let scene = |cam: &Value| {
        st["scenes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["camera"] == *cam)
            .unwrap()["id"]
            .clone()
    };
    let (sa, sb) = (scene(&a), scene(&b));
    answered(
        addr,
        "POST",
        "/api/v1/transept/program",
        json!({"scene": sa}),
        200,
    )
    .await;
    answered(
        addr,
        "POST",
        "/api/v1/transept/preview",
        json!({"scene": sb}),
        200,
    )
    .await;
    transept_until(addr, "buses read back", |t| t["switcher"]["preview"] == sb).await;

    let mut ws = open(addr, None, None).await.expect("the socket opens");
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["program", "preview", "inputs", "vertProgram"], "format": "idn"}),
    )
    .await;
    let mut answers = std::collections::HashMap::new();
    while answers.len() < 4 {
        match next(&mut ws).await {
            Got::Text(v) => {
                answers.insert(v["stream"].as_str().unwrap().to_string(), v);
            }
            Got::Picture(h, _) => panic!("no pictures on the socket for IDN media: {h:?}"),
        }
    }
    let source = |stream: &str, suffix: &str| {
        let v = &answers[stream];
        assert_eq!(v["type"], "idnSource", "{v}");
        let name = v["source"].as_str().unwrap();
        assert!(name.ends_with(suffix), "{stream}: {v}");
        v["port"].as_u64().expect("its port") as u16
    };
    source("program", "(Transept)");
    let preview_port = source("preview", "(Transept Preview)");
    source("inputs", "(Transept Multiview)");
    assert_eq!(answers["vertProgram"]["type"], "streamError");
    assert!(
        answers["vertProgram"]["message"]
            .as_str()
            .unwrap()
            .contains("isn't offered as IDN media"),
        "{}",
        answers["vertProgram"]
    );
    assert_eq!(
        server
            .shared
            .switcher
            .here()
            .unwrap()
            .transept
            .multiview_holders(),
        1
    );

    // The preview's source sends pictures (on this machine: its shared memory), at most the
    // size asked for.
    let got = tokio::task::spawn_blocking(move || {
        let mut cfg = InputConfig::new(&format!("127.0.0.1:{preview_port}"));
        cfg.receiver_name = "Transept test".into();
        cfg.max_size = Some((960, 540));
        let input = Input::open(cfg).expect("the input opens");
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            if let Some(InputEvent::Video(v)) = input.recv(Duration::from_millis(200)) {
                return Some((v.picture.width, v.picture.height));
            }
        }
        None
    })
    .await
    .unwrap();
    let (w, h) = got.expect("a picture from the preview's IDN source");
    assert!(w > 0 && h > 0, "{w}x{h}");

    // Subscribed as H.264 again: the multiview is let go; so with the socket.
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["inputs"], "format": "h264"}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while server
        .shared
        .switcher
        .here()
        .unwrap()
        .transept
        .multiview_holders()
        != 0
    {
        assert!(Instant::now() < deadline, "the multiview still held");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    send(
        &mut ws,
        json!({"type": "subscribe", "streams": ["inputs"], "format": "idn"}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while server
        .shared
        .switcher
        .here()
        .unwrap()
        .transept
        .multiview_holders()
        != 1
    {
        assert!(Instant::now() < deadline, "the multiview held again");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Bug run 2 (H3-3): Transept turned off while the sources are held: each IDN subscriber
    // is told (`streamError`, so the app asks again rather than falling back) and its hold
    // let go.
    answered(
        addr,
        "PUT",
        "/api/v1/transept",
        json!({"enabled": false}),
        200,
    )
    .await;
    let mut told = std::collections::HashMap::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while told.len() < 3 {
        assert!(Instant::now() < deadline, "IDN subscribers told: {told:?}");
        if let Got::Text(v) = next(&mut ws).await
            && v["type"] == "streamError"
        {
            told.insert(v["stream"].as_str().unwrap().to_string(), v);
        }
    }
    for s in ["program", "preview", "inputs"] {
        assert!(told.contains_key(s), "{s}: {told:?}");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while server
        .shared
        .switcher
        .here()
        .unwrap()
        .transept
        .multiview_holders()
        != 0
    {
        assert!(
            Instant::now() < deadline,
            "the multiview let go when Transept stopped"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(ws);
    server.shutdown().await.unwrap();
}
