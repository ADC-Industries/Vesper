//! Cantor Live 3 (lane CANTOR-LIVE-3) on IDN's desk, all on synthetic names and sounds:
//! - **Markers:** while recording a tone, a marker by hand ("Here", 300 ms late) and the
//!   automatic ones as the show runs (a playlist item under "Worship": "Section: Worship" and
//!   "Presentation: Test Song"; the next item under the same header: only its presentation),
//!   each near where it happened; then added at a place, renamed, recoloured, moved, deleted;
//!   refused past the end and for a marker that isn't there; the automatic ones turned off.
//! - **The track player:** two synthetic stems (a click and a bass tone) uploaded as a folder,
//!   described (`track.json`), patched onto two channels with the click's channel for the ears
//!   only: the click plays on its channel but reaches neither the main mix nor an aux (the
//!   desk outputs carrying them stay silent) while the bass reaches the main mix; a jump waits
//!   for the bar line, a loop holds the section, a stop fades out and goes back to the start,
//!   a count-in clicks first, next goes on to the set's next track with no gap; one at a time
//!   with a soundcheck; a slide's "Start track" loads the set list from that track and counts
//!   it in.
//! - **Who is on the OSC port** (IDN Beta69): a synthetic UDP OSC sender on an allowed address
//!   is listed (its port, messages, last address pattern; subscribed with the meters), one on
//!   an address not allowed is listed as refused and listened to once an admin allows it (a
//!   change made on an older read refused); the status counts them, and its refused key
//!   changes for a new refused sender once IDN's list of 16 is full. Changes made at once
//!   leave the newest saved setting running.

use crate::common::*;
use futures_util::{SinkExt, StreamExt};
use model::{ActionKind, Presentation, Section, Slide, SlideAction};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

fn text(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).to_string()
}

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(r.status, status, "{what}: {}", text(r));
    r.json()
}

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

async fn patch_ok(addr: SocketAddr, commands: Value, what: &str) -> Value {
    ok(&patch(addr, commands).await, 200, what)
}

async fn cantor_on(addr: SocketAddr) -> Value {
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/cantor",
            &[],
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "Cantor on",
    )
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

/// The tone on the talkback socket in real time until `stop`.
fn feed_tone(addr: SocketAddr, stop: Arc<AtomicBool>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback"))
                .await
                .expect("the talkback socket");
        let start = Instant::now();
        let mut at = 0u64;
        while !stop.load(Ordering::SeqCst) {
            ws.send(Message::Binary(sine_chunk(at).into()))
                .await
                .expect("a chunk sent");
            at += 480;
            let due = start + Duration::from_micros(at * 1_000_000 / 48_000);
            tokio::time::sleep_until(due.into()).await;
        }
        let _ = ws.close(None).await;
    })
}

/// A recording's markers in the list (it being made or finished).
async fn markers_of(addr: SocketAddr, name: &str) -> Vec<Value> {
    let list = get_json(addr, "/api/v1/cantor/recordings").await;
    list["recordings"]
        .as_array()
        .and_then(|a| a.iter().find(|r| r["name"] == name))
        .unwrap_or_else(|| panic!("no recording {name}: {list}"))["markers"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The desk's place in the recording being made, seconds.
async fn recorded_s(addr: SocketAddr) -> f64 {
    get_json(addr, "/api/v1/cantor").await["desk"]["record"]["seconds"]
        .as_f64()
        .expect("recording")
}

/// How far a marker may sit outside the recording's places read around the request that placed
/// it: the desk puts it at the sample it is at less a wall-clock delay (`agoMs`, or the time
/// from the cue to the call), and a loaded desk's blocks run behind or ahead of the wall clock.
const MARGIN_S: f64 = 0.35;

/// Asserts marker `m` was placed between `before` and `after` (the recording's place read just
/// before and just after the request that placed it, each a round trip that may be slow under
/// load), give or take [`MARGIN_S`].
fn assert_placed_between(m: &Value, before: f64, after: f64) {
    let at = m["at"].as_f64().unwrap();
    assert!(
        before - MARGIN_S < at && at < after + MARGIN_S,
        "{m}: not within {before:.3}..{after:.3} (± {MARGIN_S})"
    );
}

fn marker<'a>(ms: &'a [Value], name: &str) -> &'a Value {
    ms.iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("no marker {name}: {ms:?}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn markers_are_dropped_by_hand_and_by_the_show_and_edited() {
    const NAME: &str = "Marked service";
    const NAME_Q: &str = "Marked%20service";
    let fx = fixture("cantor-live-markers");
    let items = fx.items();
    let (song, second) = (fx.song.id.0.to_string(), fx.second.id.0.to_string());
    let playlist = fx.playlist.id.0.to_string();
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_on(addr).await;
    assert_eq!(st["status"]["autoMarkers"], true, "on by default");
    let talk = st["desk"]["settings"]["talkback"]["channel"]
        .as_u64()
        .expect("the talkback channel");
    // No recording: no marker.
    let r = http(addr, "POST", "/api/v1/cantor/markers", &[], Some(json!({}))).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    // Nor while nothing records does the show drop any.
    let mut a = Client::connect(addr, "").await;
    a.ok(json!({"type": "triggerSlide", "presentation": second, "index": 0}))
        .await;

    let stop = Arc::new(AtomicBool::new(false));
    let feeder = feed_tone(addr, stop.clone());
    tokio::time::sleep(Duration::from_millis(400)).await;
    patch_ok(
        addr,
        json!([{"cmd": "record_start", "body": {"channels": [talk], "name": NAME}}]),
        "record",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    // By hand, the press 300 ms before the call.
    let press_before = recorded_s(addr).await - 0.3;
    let r = http(
        addr,
        "POST",
        "/api/v1/cantor/markers",
        &[],
        Some(json!({"name": "Here", "color": "#FFAA00", "agoMs": 300})),
    )
    .await;
    let press_after = recorded_s(addr).await - 0.3;
    let m = ok(&r, 200, "a marker by hand");
    assert_eq!(m["name"], "Here");
    assert_eq!(m["color"], "#ffaa00");
    assert!(m["kind"].is_null(), "{m}");
    assert_placed_between(&m, press_before, press_after);
    let bad = http(
        addr,
        "POST",
        "/api/v1/cantor/markers",
        &[],
        Some(json!({"color": "orange"})),
    )
    .await;
    assert_eq!(bad.status, 400, "{}", text(&bad));

    // By the show: the song from the playlist under "Worship".
    tokio::time::sleep(Duration::from_millis(400)).await;
    let song_before = recorded_s(addr).await;
    a.ok(
        json!({"type": "triggerSlide", "presentation": song, "index": 0,
                "playlistItem": {"playlist": playlist, "item": items[1].id.0.to_string()}}),
    )
    .await;
    let song_after = recorded_s(addr).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    // Another slide of the same item: nothing new.
    a.ok(
        json!({"type": "triggerSlide", "presentation": song, "index": 1,
                "playlistItem": {"playlist": playlist, "item": items[1].id.0.to_string()}}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let second_before = recorded_s(addr).await;
    a.ok(
        json!({"type": "triggerSlide", "presentation": second, "index": 0,
                "playlistItem": {"playlist": playlist, "item": items[3].id.0.to_string()}}),
    )
    .await;
    let second_after = recorded_s(addr).await;
    // The show's markers are placed off the show's thread (each at its cue's moment, however
    // late): waited for, a loaded machine being slow.
    let until = Instant::now() + Duration::from_secs(15);
    let ms = loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let ms = markers_of(addr, NAME).await;
        if ms.len() >= 4 || Instant::now() > until {
            break ms;
        }
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ms = if ms.len() >= 4 {
        markers_of(addr, NAME).await
    } else {
        ms
    };
    patch_ok(addr, json!([{"cmd": "record_stop"}]), "stop").await;
    stop.store(true, Ordering::SeqCst);
    feeder.await.unwrap();

    // The section's and its first presentation's markers come from one cue, a moment apart:
    // on a loaded desk either may sit first (the list is in order of place).
    let mut names: Vec<&str> = ms.iter().map(|m| m["name"].as_str().unwrap()).collect();
    if names.get(1) == Some(&"Presentation: Test Song") {
        names.swap(1, 2);
    }
    assert_eq!(
        names,
        [
            "Here",
            "Section: Worship",
            "Presentation: Test Song",
            "Presentation: Second Song"
        ],
        "{ms:?}"
    );
    let sec = marker(&ms, "Section: Worship");
    assert_eq!(
        (sec["kind"].as_str(), sec["by"].as_str()),
        (Some("section"), Some("Vesper"))
    );
    let first = marker(&ms, "Presentation: Test Song");
    assert_eq!(first["kind"], "presentation");
    assert_placed_between(first, song_before, song_after);
    assert_placed_between(sec, song_before, song_after);
    let next = marker(&ms, "Presentation: Second Song");
    assert_placed_between(next, second_before, second_after);

    // Edited on the finished recording: added at a place, renamed, recoloured, moved, deleted.
    let path = format!("/api/v1/cantor/recordings/{NAME_Q}/markers");
    let list = ok(
        &http(
            addr,
            "POST",
            &path,
            &[],
            Some(json!({"at": 0.2, "name": "Count-in"})),
        )
        .await,
        200,
        "added",
    );
    let rec = list["recordings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == NAME)
        .unwrap()
        .clone();
    let added = marker(rec["markers"].as_array().unwrap(), "Count-in").clone();
    // In order of place (not "first": on a loaded machine the desk's clock runs behind, and
    // "Here" can sit at the very start, before 0.2 s).
    let places: Vec<f64> = rec["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["at"].as_f64().unwrap())
        .collect();
    assert!(places.windows(2).all(|w| w[0] <= w[1]), "in order: {rec}");
    let id = added["id"].as_u64().unwrap();
    let past = http(addr, "POST", &path, &[], Some(json!({"at": 999.0}))).await;
    assert_eq!(past.status, 400, "{}", text(&past));
    let r = http(
        addr,
        "PATCH",
        &format!("{path}/{id}"),
        &[],
        Some(json!({"name": "Intro", "color": "#00ff00", "at": 0.1})),
    )
    .await;
    ok(&r, 200, "changed");
    let ms = markers_of(addr, NAME).await;
    let m = marker(&ms, "Intro");
    assert_eq!(
        (m["color"].as_str(), m["at"].as_f64()),
        (Some("#00ff00"), Some(0.1))
    );
    let r = http(
        addr,
        "PATCH",
        &format!("{path}/{id}"),
        &[],
        Some(json!({"color": ""})),
    )
    .await;
    ok(&r, 200, "colour cleared");
    assert!(marker(&markers_of(addr, NAME).await, "Intro")["color"].is_null());
    let r = http(addr, "DELETE", &format!("{path}/{id}"), &[], None).await;
    ok(&r, 200, "deleted");
    assert!(
        markers_of(addr, NAME)
            .await
            .iter()
            .all(|m| m["name"] != "Intro")
    );
    let gone = http(addr, "DELETE", &format!("{path}/{id}"), &[], None).await;
    assert_eq!(gone.status, 404, "{}", text(&gone));
    let none = http(
        addr,
        "POST",
        "/api/v1/cantor/recordings/Nothing/markers",
        &[],
        Some(json!({"at": 0.0})),
    )
    .await;
    assert_eq!(none.status, 404, "{}", text(&none));

    // The automatic markers off: a new recording gets none from the show.
    let st = patch_ok(
        addr,
        json!([{"cmd": "auto_markers", "body": {"on": false}}]),
        "off",
    )
    .await;
    assert_eq!(st["status"]["autoMarkers"], false);
    patch_ok(
        addr,
        json!([{"cmd": "record_start", "body": {"channels": [talk], "name": "Quiet"}}]),
        "record again",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    a.ok(json!({"type": "triggerSlide", "presentation": song, "index": 0}))
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ms = markers_of(addr, "Quiet").await;
    patch_ok(addr, json!([{"cmd": "record_stop"}]), "stop again").await;
    assert!(ms.is_empty(), "{ms:?}");
    server.shutdown().await.unwrap();
}

/// A mono 16-bit WAV at 48 kHz, `secs` long, of `f(frame)`.
fn wav(secs: f32, f: impl Fn(usize) -> f32) -> Vec<u8> {
    let n = (secs * 48_000.0) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        data.extend_from_slice(&((f(i).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    let mut b = Vec::with_capacity(44 + data.len());
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&48_000u32.to_le_bytes());
    b.extend_from_slice(&96_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    b
}

/// A click every half second (120 bpm), 20 ms long, loud.
fn click(secs: f32) -> Vec<u8> {
    wav(secs, |i| if i % 24_000 < 960 { 0.8 } else { 0.0 })
}

/// A 110 Hz tone at half scale.
fn bass(secs: f32) -> Vec<u8> {
    wav(secs, |i| {
        0.5 * (i as f32 * 110.0 * 2.0 * std::f32::consts::PI / 48_000.0).sin()
    })
}

async fn upload(addr: SocketAddr, track: &str, file: &str, bytes: &[u8]) -> Resp {
    http_bytes(
        addr,
        "PUT",
        &format!(
            "/api/v1/cantor/tracks/{}/files/{file}",
            track.replace(' ', "%20")
        ),
        &[("content-type", "application/octet-stream")],
        bytes,
    )
    .await
}

async fn describe(addr: SocketAddr, track: &str) -> Value {
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/cantor/tracks/{}", track.replace(' ', "%20")),
        &[],
        Some(json!({
            "name": track, "tempoBpm": 120.0, "timeSignature": [4, 4], "countIn": "desk",
            "stems": [{"file": "click.wav", "role": "click"}, {"file": "bass.wav", "role": "bass", "name": "Bass"}],
            "sections": [{"name": "Verse", "at": 0.0}, {"name": "Chorus", "at": 4.0}],
        })),
    )
    .await;
    ok(&r, 200, "described")
}

/// The player's state now (null: not loaded).
async fn player(addr: SocketAddr) -> Value {
    get_json(addr, "/api/v1/cantor").await["desk"]["player"].clone()
}

/// Waits (up to `secs`) for the player's state to satisfy `pred`.
async fn player_until(
    addr: SocketAddr,
    secs: f64,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    loop {
        let p = player(addr).await;
        if pred(&p) {
            return p;
        }
        assert!(Instant::now() < end, "{what}: {p}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The loudest peaks (dB) over `secs` of meters frames: channel `ch`'s input, desk outputs 1
/// and 2.
async fn loudest(ws: &mut Socket, ch: usize, secs: f64) -> (f64, f64, f64) {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    let (mut c, mut o1, mut o2) = (-200.0f64, -200.0f64, -200.0f64);
    while Instant::now() < end {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a meters frame within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            let (_, s) = protocol::cantor::decode_meters(&b).expect("a meters frame");
            let chs = s.iter().find(|x| x.name == "ch").expect("the ch section");
            c = c.max(f64::from(chs.values[(ch - 1) * usize::from(chs.cols)]) / 10.0);
            let out = s.iter().find(|x| x.name == "out").expect("the out section");
            o1 = o1.max(f64::from(out.values[0]) / 10.0);
            o2 = o2.max(f64::from(out.values[usize::from(out.cols)]) / 10.0);
        }
    }
    (c, o1, o2)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_track_player_plays_a_click_for_the_ears_only_and_a_slide_starts_a_track() {
    let fx = fixture("cantor-live-tracks");
    // A slide that starts "Song A" (counted in).
    let mut s = Slide::new();
    s.actions.push(SlideAction::new(ActionKind::CantorTrack {
        track: "Song A".into(),
        count_in: true,
    }));
    let mut sec = Section::new("Start");
    sec.slides = vec![s];
    let starter = Presentation {
        library: Some(fx.library.id),
        sections: vec![sec],
        ..Presentation::new("Start the band")
    };
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &starter.id.0.to_string(),
        &starter,
    );
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    cantor_on(addr).await;

    // Two stems uploaded (a file that isn't a WAV refused); listed, not described yet.
    let r = upload(addr, "Song A", "notes.wav", b"not a wave file at all").await;
    assert_eq!(r.status, 400, "{}", text(&r));
    let r = upload(addr, "Song A", "click.txt", b"RIFF").await;
    assert_eq!(r.status, 400, "{}", text(&r));
    ok(
        &upload(addr, "Song A", "click.wav", &click(8.0)).await,
        200,
        "click",
    );
    // A file that isn't a WAV sent over a stem: refused, the stem kept (listed below, and
    // described with its 8 s).
    let r = upload(addr, "Song A", "click.wav", b"not a wave file at all").await;
    assert_eq!(r.status, 400, "{}", text(&r));
    let l = ok(
        &upload(addr, "Song A", "bass.wav", &bass(8.0)).await,
        200,
        "bass",
    );
    let t = &l["tracks"][0];
    assert_eq!(
        (t["folder"].as_str(), t["described"].as_bool()),
        (Some("Song A"), Some(false)),
        "{l}"
    );
    assert_eq!(t["files"], json!(["bass.wav", "click.wav"]), "{t}");
    let l = describe(addr, "Song A").await;
    let t = &l["tracks"][0];
    assert!(t["problem"].is_null(), "{t}");
    assert_eq!(t["seconds"], 8.0, "{t}");
    assert_eq!(t["stems"][0]["role"], "click");
    assert_eq!(t["sections"][1]["name"], "Chorus");
    // A second track, for next.
    upload(addr, "Song B", "click.wav", &click(8.0)).await;
    upload(addr, "Song B", "bass.wav", &bass(8.0)).await;
    describe(addr, "Song B").await;

    // The click on channel 1 for the ears only, the bass on channel 2; both up on the main
    // mix and into aux 1; outputs 1 and 2 carry main left and aux 1.
    let st = get_json(addr, "/api/v1/cantor").await;
    let aux1 = st["busSources"]["aux:1"][0]
        .as_str()
        .unwrap_or("bus:2")
        .to_string();
    patch_ok(
        addr,
        json!([
            {"cmd": "player_patch", "body": {"role": "click", "channel": 1}},
            {"cmd": "player_patch", "body": {"role": "bass", "channel": 2}},
            {"cmd": "channel", "body": {"n": 1, "iem_only": true, "fader": 0.0, "mute": false, "iem": true,
                                        "sends": [{"on": true, "level": 0.0}]}},
            {"cmd": "channel", "body": {"n": 2, "fader": -144.0, "mute": false,
                                        "sends": [{"on": true, "level": 0.0}]}},
            {"cmd": "bus", "body": {"bus": "main", "fader": 0.0, "mute": false}},
            {"cmd": "bus", "body": {"bus": 1, "fader": 0.0, "mute": false}},
            {"cmd": "output", "body": {"out": 1, "source": "bus:0"}},
            {"cmd": "output", "body": {"out": 2, "source": aux1}},
        ]),
        "patched",
    )
    .await;
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["desk"]["settings"]["channels"][0]["iem_only"], true);

    patch_ok(
        addr,
        json!([{"cmd": "player_load", "body": {"tracks": ["Song A", "Song B"]}}]),
        "load",
    )
    .await;
    // One at a time with a soundcheck.
    let r = patch(
        addr,
        json!([{"cmd": "soundcheck", "body": {"name": "Anything"}}]),
    )
    .await;
    assert_eq!(r.status, 409, "{}", text(&r));
    assert!(text(&r).contains("track player"), "{}", text(&r));
    let p = player(addr).await;
    assert_eq!(p["track"], "Song A", "{p}");
    assert_eq!(p["unpatched"], json!([]), "{p}");

    let (mut meters, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
            .await
            .expect("the meters socket");
    patch_ok(addr, json!([{"cmd": "player_play", "body": {}}]), "play").await;
    // The click reaches its channel, but neither the main mix nor aux 1 (the bass is down).
    let (c, main, aux) = loudest(&mut meters, 1, 1.5).await;
    assert!(c > -12.0, "the click on channel 1: {c} dB");
    assert!(
        main < -60.0 && aux < -60.0,
        "the click for the ears only: main {main} dB, aux 1 {aux} dB"
    );
    // The bass up: it reaches the main mix.
    patch_ok(
        addr,
        json!([{"cmd": "channel", "body": {"n": 2, "fader": 0.0}}]),
        "bass up",
    )
    .await;
    let (_, main, aux) = loudest(&mut meters, 1, 1.0).await;
    assert!(
        main > -30.0 && aux > -30.0,
        "the bass in main ({main} dB) and aux 1 ({aux} dB)"
    );
    drop(meters);

    // A jump waits for the bar line (2 s bars at 120 bpm, 4/4).
    player_until(addr, 3.0, "playing", |p| p["playing"] == true).await;
    patch_ok(
        addr,
        json!([{"cmd": "player_jump", "body": {"section": "Chorus"}}]),
        "jump",
    )
    .await;
    let p = player(addr).await;
    assert!(
        p["queued"]["name"] == "Chorus" || p["section"]["name"] == "Chorus",
        "queued: {p}"
    );
    let p = player_until(addr, 3.0, "at the chorus", |p| {
        p["section"]["name"] == "Chorus"
    })
    .await;
    assert!(p["position_s"].as_f64().unwrap() >= 4.0, "{p}");
    // The loop holds the chorus past the track's end.
    patch_ok(
        addr,
        json!([{"cmd": "player_loop", "body": {"on": true}}]),
        "loop",
    )
    .await;
    let p = player(addr).await;
    assert_eq!(p["looping"]["section"]["name"], "Chorus", "{p}");
    tokio::time::sleep(Duration::from_millis(4500)).await;
    let p = player(addr).await;
    assert_eq!(
        (p["playing"].as_bool(), p["track"].as_str()),
        (Some(true), Some("Song A")),
        "{p}"
    );
    assert!(
        p["position_s"].as_f64().unwrap() >= 4.0,
        "still in the chorus: {p}"
    );
    // A stop fades out (still sounding just after), then back to the start.
    patch_ok(
        addr,
        json!([{"cmd": "player_stop", "body": {"fade_s": 0.6}}]),
        "stop",
    )
    .await;
    let p = player(addr).await;
    assert_eq!(p["playing"], true, "fading: {p}");
    let p = player_until(addr, 2.0, "stopped", |p| p["playing"] == false).await;
    assert_eq!(p["position_s"], 0.0, "{p}");
    // A count-in clicks first, then plays.
    patch_ok(
        addr,
        json!([{"cmd": "player_count_in", "body": {"bars": 1}}]),
        "count in",
    )
    .await;
    let p = player(addr).await;
    assert_eq!(p["counting_in"], true, "{p}");
    player_until(addr, 3.5, "after the count-in", |p| {
        p["counting_in"] == false && p["playing"] == true && p["position_s"].as_f64() > Some(0.1)
    })
    .await;
    // Next: the set's next track at once.
    patch_ok(addr, json!([{"cmd": "player_next", "body": {}}]), "next").await;
    let p = player_until(addr, 1.0, "the next track", |p| p["track"] == "Song B").await;
    assert_eq!(p["playing"], true, "no gap: {p}");
    let r = patch(addr, json!([{"cmd": "player_next", "body": {}}])).await;
    assert_eq!(r.status, 400, "the set's last track: {}", text(&r));
    // A track in the set list can't be deleted; unloaded, it can.
    let r = http(addr, "DELETE", "/api/v1/cantor/tracks/Song%20B", &[], None).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    patch_ok(
        addr,
        json!([{"cmd": "player_load", "body": {"tracks": []}}]),
        "unload",
    )
    .await;
    assert!(player(addr).await.is_null());

    // A slide's "Start track": the set list from "Song A" on, counted in by the desk's click.
    patch_ok(
        addr,
        json!([{"cmd": "set_list", "body": {"tracks": ["Song B", "Song A"]}}]),
        "set list",
    )
    .await;
    let mut a = Client::connect(addr, "").await;
    a.ok(json!({"type": "triggerSlide", "presentation": starter.id.0.to_string(), "index": 0}))
        .await;
    let p = player_until(addr, 3.0, "started by the slide", |p| {
        !p.is_null() && p["playing"] == true
    })
    .await;
    assert_eq!(p["track"], "Song A", "{p}");
    let set: Vec<&str> = p["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["folder"].as_str().unwrap())
        .collect();
    assert_eq!(set, ["Song A"], "from that track on: {p}");
    assert_eq!(p["counting_in"], true, "counted in: {p}");
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["status"]["setList"], json!(["Song B", "Song A"]));
    patch_ok(
        addr,
        json!([{"cmd": "player_load", "body": {"tracks": []}}]),
        "unload again",
    )
    .await;
    let r = http(addr, "DELETE", "/api/v1/cantor/tracks/Song%20B", &[], None).await;
    let l = ok(&r, 200, "deleted");
    assert_eq!(l["tracks"].as_array().unwrap().len(), 1, "{l}");
    // Out of the set list too.
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["status"]["setList"], json!(["Song A"]));
    server.shutdown().await.unwrap();
}

/// Sends one OSC message (IDN's own codec) from `from` to the desk's OSC port on this machine.
fn osc_send(from: &str, port: u16, addr: &str, args: Vec<idn_mixer::osc::Arg>) {
    let sock = std::net::UdpSocket::bind(format!("{from}:0")).expect("a UDP socket");
    let msg = idn_mixer::osc::Message {
        addr: addr.into(),
        args,
    };
    sock.send_to(&idn_mixer::osc::encode(&msg), ("127.0.0.1", port))
        .expect("OSC sent");
}

async fn channel_muted(addr: SocketAddr, n: usize) -> bool {
    get_json(addr, "/api/v1/cantor").await["desk"]["settings"]["channels"][n - 1]["mute"]
        .as_bool()
        .unwrap_or(false)
}

/// The control surfaces (no MIDI hardware here: the Mackie surface's port is reported as not
/// found; OSC is UDP on this machine, so it is driven for real).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_surfaces_are_off_by_default_and_osc_listens_to_its_allow_list_only() {
    let fx = fixture("cantor-live-surfaces");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    cantor_on(addr).await;
    let s = get_json(addr, "/api/v1/cantor/surfaces").await;
    assert_eq!(s["running"], true, "{s}");
    assert_eq!(s["osc"]["on"], false, "OSC off by default: {s}");
    assert!(s["osc"]["listening"].is_null(), "{s}");
    assert!(s["mackie"]["port"].is_null(), "Mackie off by default: {s}");
    assert_eq!(s["osc"]["port"], protocol::CANTOR_OSC_PORT, "{s}");

    let put = |body: Value| http(addr, "PUT", "/api/v1/cantor/surfaces", &[], Some(body));
    for (body, what) in [
        (json!({"osc": {"port": 80}}), "a port under 1024"),
        (
            json!({"osc": {"port": 9000, "allow": ["tablet.local"]}}),
            "a name, not an address",
        ),
        (json!({"mackie": "bad\nname"}), "a control character"),
        (
            json!({"osc": {"port": 9000, "allow": []}}),
            "OSC with no allowed sender",
        ),
        (json!({"osc": {"port": 9000}}), "OSC with no allow list"),
    ] {
        let r = put(body).await;
        assert_eq!(r.status, 400, "{what}: {}", text(&r));
    }

    // A free UDP port for OSC; only 127.0.0.1 listened to.
    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let s = ok(
        &put(json!({
            "mackie": "No such surface here",
            "osc": {"port": port, "allow": ["127.0.0.1"]}
        }))
        .await,
        200,
        "surfaces on",
    );
    assert_eq!(s["osc"]["on"], true, "{s}");
    assert_eq!(s["osc"]["listening"], port, "{s}");
    assert_eq!(s["osc"]["allow"], json!(["127.0.0.1"]), "{s}");
    assert_eq!(s["mackie"]["port"], "No such surface here", "{s}");
    assert_eq!(s["mackie"]["connected"], false, "{s}");
    assert!(
        s["mackie"]["problem"].is_string(),
        "the missing port said: {s}"
    );

    // From the allowed sender: channel 1 muted.
    assert!(!channel_muted(addr, 1).await);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        osc_send(
            "127.0.0.1",
            port,
            "/ch/1/mute",
            vec![idn_mixer::osc::Arg::Int(1)],
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
        if channel_muted(addr, 1).await {
            break;
        }
        assert!(
            Instant::now() < until,
            "OSC from the allowed sender never muted channel 1"
        );
    }
    // From another sender on this machine (127.0.0.2, not allowed): nothing.
    for _ in 0..5 {
        osc_send(
            "127.0.0.2",
            port,
            "/ch/2/mute",
            vec![idn_mixer::osc::Arg::Int(1)],
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(
        !channel_muted(addr, 2).await,
        "a sender not allowed was listened to"
    );

    // Kept across a desk restart.
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/cantor",
            &[],
            Some(json!({"enabled": false})),
        )
        .await,
        200,
        "off",
    );
    let s = get_json(addr, "/api/v1/cantor/surfaces").await;
    assert_eq!(s["running"], false, "{s}");
    assert!(s["osc"]["listening"].is_null(), "no desk, no OSC: {s}");
    cantor_on(addr).await;
    let s = get_json(addr, "/api/v1/cantor/surfaces").await;
    assert_eq!(s["osc"]["listening"], port, "OSC again with the desk: {s}");

    // Off again.
    let s = ok(&put(json!({})).await, 200, "surfaces off");
    assert_eq!(s["osc"]["on"], false, "{s}");
    assert!(s["osc"]["listening"].is_null(), "{s}");
    assert!(s["mackie"]["port"].is_null(), "{s}");
}

/// A synthetic OSC sender: one UDP socket on `from` (so the desk sees one sender, one port).
struct OscSender(std::net::UdpSocket);

impl OscSender {
    fn new(from: &str) -> OscSender {
        OscSender(std::net::UdpSocket::bind(format!("{from}:0")).expect("a UDP socket"))
    }

    fn port(&self) -> u16 {
        self.0.local_addr().unwrap().port()
    }

    fn send(&self, to: u16, addr: &str, args: Vec<idn_mixer::osc::Arg>) {
        let msg = idn_mixer::osc::Message {
            addr: addr.into(),
            args,
        };
        self.0
            .send_to(&idn_mixer::osc::encode(&msg), ("127.0.0.1", to))
            .expect("OSC sent");
    }
}

/// Reads the surfaces until `pick` finds what it waits for in them (5 s at most), sending
/// `again` each time (UDP: a message may be lost).
async fn surfaces_until(
    addr: SocketAddr,
    what: &str,
    mut again: impl FnMut(),
    pick: impl Fn(&Value) -> bool,
) -> Value {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        again();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let s = get_json(addr, "/api/v1/cantor/surfaces").await;
        if pick(&s) {
            return s;
        }
        assert!(Instant::now() < until, "{what}: {s}");
    }
}

fn client_from<'a>(s: &'a Value, address: &str, port: u16) -> Option<&'a Value> {
    s["osc"]["clients"]
        .as_array()?
        .iter()
        .find(|c| c["address"] == address && c["port"] == port)
}

/// Who is on the desk's OSC port: listed when allowed, refused when not, listed once allowed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_osc_port_lists_its_senders_and_the_refused_ones() {
    let fx = fixture("cantor-live-osc-clients");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    cantor_on(addr).await;
    let put = |body: Value| http(addr, "PUT", "/api/v1/cantor/surfaces", &[], Some(body));

    // OSC off: nothing listed, nothing counted.
    let s = get_json(addr, "/api/v1/cantor/surfaces").await;
    assert_eq!(s["osc"]["clients"], json!([]), "{s}");
    assert_eq!(s["osc"]["refused"], json!([]), "{s}");
    let st = get_json(addr, "/api/v1/cantor").await;
    assert!(
        st["status"]["osc"].is_null(),
        "no counts with OSC off: {st}"
    );

    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let s = ok(
        &put(json!({"osc": {"port": port, "allow": ["127.0.0.1"]}})).await,
        200,
        "OSC on",
    );
    assert_eq!(s["osc"]["listening"], port, "{s}");
    assert_eq!(s["osc"]["clients"], json!([]), "nobody yet: {s}");
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(
        st["status"]["osc"],
        json!({"clients": 0, "subscribers": 0, "refused": 0, "refusedKey": 0}),
        "{st}"
    );

    // An allowed sender: listed with its port, its messages and its last address pattern
    // (never its values).
    let tablet = OscSender::new("127.0.0.1");
    let s = surfaces_until(
        addr,
        "the allowed sender listed",
        || tablet.send(port, "/ch/1/mute", vec![idn_mixer::osc::Arg::Int(1)]),
        |s| client_from(s, "127.0.0.1", tablet.port()).is_some(),
    )
    .await;
    let c = client_from(&s, "127.0.0.1", tablet.port()).unwrap();
    assert!(c["messages"].as_u64().unwrap() >= 1, "{c}");
    assert_eq!(c["last"], "/ch/1/mute", "{c}");
    assert_eq!(c["subscriber"], false, "{c}");
    assert!(
        c["lastHeard"].as_u64().unwrap() >= c["firstHeard"].as_u64().unwrap(),
        "{c}"
    );
    assert!(
        c["firstHeard"].as_u64().unwrap() > 1_700_000_000_000,
        "Unix ms: {c}"
    );
    assert!(c["agoS"].as_f64().unwrap() < 10.0, "{c}");
    assert_eq!(s["osc"]["refused"], json!([]), "{s}");
    assert!(
        channel_muted(addr, 1).await,
        "the allowed sender was listened to"
    );

    // It subscribes with the meters: marked, and counted in the status.
    let s = surfaces_until(
        addr,
        "the subscription shown",
        || {
            tablet.send(
                port,
                "/subscribe",
                vec![idn_mixer::osc::Arg::Str("meters".into())],
            )
        },
        |s| client_from(s, "127.0.0.1", tablet.port()).is_some_and(|c| c["subscriber"] == true),
    )
    .await;
    let c = client_from(&s, "127.0.0.1", tablet.port()).unwrap();
    assert_eq!(c["meters"], true, "{c}");
    assert_eq!(c["last"], "/subscribe", "{c}");
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["status"]["osc"]["clients"], 1, "{st}");
    assert_eq!(st["status"]["osc"]["subscribers"], 1, "{st}");

    // A sender on an address not allowed (127.0.0.2): refused, not listed, not listened to.
    let stranger = OscSender::new("127.0.0.2");
    let s = surfaces_until(
        addr,
        "the sender not allowed listed as refused",
        || stranger.send(port, "/ch/2/mute", vec![idn_mixer::osc::Arg::Int(1)]),
        |s| {
            s["osc"]["refused"]
                .as_array()
                .is_some_and(|r| r.iter().any(|r| r["address"] == "127.0.0.2"))
        },
    )
    .await;
    let r = s["osc"]["refused"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["address"] == "127.0.0.2")
        .unwrap();
    assert!(r["messages"].as_u64().unwrap() >= 1, "{r}");
    assert!(r["lastHeard"].as_u64().unwrap() > 1_700_000_000_000, "{r}");
    assert!(
        s["osc"]["clients"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["address"] != "127.0.0.2"),
        "a refused sender isn't listed as connected: {s}"
    );
    assert!(
        !channel_muted(addr, 2).await,
        "a sender not allowed was listened to"
    );
    let st = get_json(addr, "/api/v1/cantor").await;
    assert!(
        st["status"]["osc"]["refused"].as_u64().unwrap() >= 1,
        "{st}"
    );

    // An admin allows it (Config's "Allow this address": the allow list as read with it added,
    // on that read's rev): it is listened to and listed. On a rev that isn't the setting's now
    // (another admin changed it since that read): refused, nothing changed.
    let rev = s["rev"].as_u64().expect("the surfaces' rev");
    let r = put(json!({
        "rev": rev ^ 1,
        "osc": {"port": port, "allow": ["127.0.0.1", "127.0.0.2"]}
    }))
    .await;
    assert_eq!(r.status, 409, "a change on an older read: {}", text(&r));
    let s = get_json(addr, "/api/v1/cantor/surfaces").await;
    assert_eq!(s["osc"]["allow"], json!(["127.0.0.1"]), "unchanged: {s}");
    assert_eq!(s["rev"], rev, "{s}");
    let s = ok(
        &put(json!({
            "rev": rev,
            "osc": {"port": port, "allow": ["127.0.0.1", "127.0.0.2"]}
        }))
        .await,
        200,
        "allowed",
    );
    assert_ne!(s["rev"], rev, "a new rev with the change: {s}");
    assert_eq!(s["osc"]["allow"], json!(["127.0.0.1", "127.0.0.2"]), "{s}");
    let s = surfaces_until(
        addr,
        "the sender allowed now listed",
        || stranger.send(port, "/ch/2/mute", vec![idn_mixer::osc::Arg::Int(1)]),
        |s| client_from(s, "127.0.0.2", stranger.port()).is_some(),
    )
    .await;
    assert_eq!(
        client_from(&s, "127.0.0.2", stranger.port()).unwrap()["last"],
        "/ch/2/mute",
        "{s}"
    );
    assert!(
        channel_muted(addr, 2).await,
        "the sender allowed now is listened to"
    );

    // IDN keeps the newest 16 refused senders: once full, the count stays 16 but the status's
    // refused key changes for a new one (so a page reads the list again at once).
    let refused_now = |st: &Value| st["status"]["osc"]["refused"].as_u64().unwrap_or(0);
    let mut senders = Vec::new();
    for i in 10..26 {
        let from = OscSender::new(&format!("127.0.0.{i}"));
        from.send(port, "/ch/3/mute", vec![idn_mixer::osc::Arg::Int(1)]);
        senders.push(from);
    }
    // All 16 of them listed as refused (so nothing else is, and nothing late changes the list).
    let mine: Vec<String> = (10..26).map(|i| format!("127.0.0.{i}")).collect();
    surfaces_until(
        addr,
        "16 refused senders",
        || {
            for from in &senders {
                from.send(port, "/ch/3/mute", vec![idn_mixer::osc::Arg::Int(1)]);
            }
        },
        |s| {
            s["osc"]["refused"].as_array().is_some_and(|r| {
                mine.iter()
                    .all(|m| r.iter().any(|r| r["address"] == m.as_str()))
            })
        },
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(refused_now(&st), 16, "{st}");
    let key = st["status"]["osc"]["refusedKey"].clone();
    assert!(key.as_u64().is_some_and(|k| k != 0), "{st}");
    // One already listed sending again: the same key.
    senders[3].send(port, "/ch/3/mute", vec![idn_mixer::osc::Arg::Int(1)]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["status"]["osc"]["refusedKey"], key, "{st}");
    // A new one: the count stays 16, the key changes.
    let newcomer = OscSender::new("127.0.0.30");
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        newcomer.send(port, "/ch/3/mute", vec![idn_mixer::osc::Arg::Int(1)]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        let st = get_json(addr, "/api/v1/cantor").await;
        if st["status"]["osc"]["refusedKey"] != key {
            assert_eq!(refused_now(&st), 16, "{st}");
            break;
        }
        assert!(
            Instant::now() < until,
            "the key changed for a new refused sender: {st}"
        );
    }
    assert!(
        !channel_muted(addr, 3).await,
        "refused senders weren't listened to"
    );

    // OSC off: the lists empty, no counts.
    let s = ok(&put(json!({})).await, 200, "OSC off");
    assert_eq!(s["osc"]["clients"], json!([]), "{s}");
    assert_eq!(s["osc"]["refused"], json!([]), "{s}");
    let st = get_json(addr, "/api/v1/cantor").await;
    assert!(st["status"]["osc"].is_null(), "{st}");
    server.shutdown().await.unwrap();
}

/// Changes of the surfaces made at once (two admins, or a read reopening the Mackie surface
/// while a change is saved): the setting saved last is the one running, never an older allow
/// list or port put back by a change that applied late.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn surface_changes_at_once_leave_the_newest_saved_setting_running() {
    let fx = fixture("cantor-live-surfaces-race");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    cantor_on(addr).await;
    let free_port = || {
        std::net::UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    for round in 0..4 {
        // Each change its own port and allowed address (a new port every time: none is bound
        // twice).
        let wants: Vec<(u16, String)> = (0..6)
            .map(|i| (free_port(), format!("192.168.{round}.{}", i + 1)))
            .collect();
        let puts = wants.iter().map(|(port, allow)| {
            http(
                addr,
                "PUT",
                "/api/v1/cantor/surfaces",
                &[],
                Some(json!({"osc": {"port": port, "allow": [allow]}})),
            )
        });
        for r in futures_util::future::join_all(puts).await {
            assert_eq!(r.status, 200, "round {round}: {}", text(&r));
        }
        let s = get_json(addr, "/api/v1/cantor/surfaces").await;
        let port = s["osc"]["port"].as_u64().unwrap();
        assert_eq!(
            s["osc"]["listening"], port,
            "round {round}: OSC runs the saved setting's port: {s}"
        );
        let (_, allow) = wants
            .iter()
            .find(|(p, _)| u64::from(*p) == port)
            .expect("one of the changes saved");
        assert_eq!(s["osc"]["allow"], json!([allow]), "round {round}: {s}");
    }
    server.shutdown().await.unwrap();
}
