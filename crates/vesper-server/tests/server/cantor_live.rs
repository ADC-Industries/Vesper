//! Cantor Live (lane CANTOR-LIVE-1): recording and the virtual soundcheck on IDN's desk, with a
//! synthetic 1 kHz tone on the talkback microphone's input. A recording of the talkback
//! channel: listed while it grows, then in the media library (one item of kind `recording`,
//! not in the Codex's media browser), its waveform non-empty; no soundcheck while recording;
//! the desk as the recording started saved as a new snapshot (never over one kept); the
//! soundcheck plays it back onto the channel with the stage silent, "keep live" takes the
//! (silent) stage instead; the section loop at 0.5× runs at half the speed; rename and delete
//! (not while it plays in the soundcheck). All on synthetic names and sounds.

use crate::common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

const NAME: &str = "Rehearsal tone";
const NAME_Q: &str = "Rehearsal%20tone";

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

async fn recordings(addr: SocketAddr) -> Value {
    get_json(addr, "/api/v1/cantor/recordings").await
}

fn find<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
    list["recordings"]
        .as_array()?
        .iter()
        .find(|r| r["name"] == name)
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

/// The tone on the talkback socket, 10 ms a chunk, until `stop`; the socket closed then.
pub(crate) fn feed_tone(addr: SocketAddr, stop: Arc<AtomicBool>) -> tokio::task::JoinHandle<()> {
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
            // Real time: the chunk after this one is due at `at` frames.
            let due = start + Duration::from_micros(at * 1_000_000 / 48_000);
            tokio::time::sleep_until(due.into()).await;
        }
        let _ = ws.close(None).await;
    })
}

/// Channel `n`'s input peak (dB) in the next meters frame.
async fn input_peak(ws: &mut Socket, n: usize) -> f64 {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a meters frame within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            let (_, s) = protocol::cantor::decode_meters(&b).expect("a meters frame");
            let ch = s.iter().find(|x| x.name == "ch").expect("the ch section");
            return f64::from(ch.values[(n - 1) * usize::from(ch.cols)]) / 10.0;
        }
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Waits (up to 5 s) for channel `n`'s input peak to satisfy `pred`; the last one read. For a
/// rise (the meter takes a peak at once); a fall waits with [`silent_until`].
async fn peak_until(ws: &mut Socket, n: usize, what: &str, pred: impl Fn(f64) -> bool) -> f64 {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let p = input_peak(ws, n).await;
        if pred(p) {
            return p;
        }
        assert!(
            Instant::now() < end,
            "{what}: channel {n}'s input at {p} dB"
        );
    }
}

/// Waits for channel `n`'s input peak to read silent (under −60 dB). The desk's peak meter
/// holds a peak about 1.3 s, then falls 20 dB a second (seen: the tone's −6 dB reads −60 about
/// 4.1 s after the sound stops), on the desk's own clock, which runs behind the wall clock on a
/// loaded machine (blocks late), so a fixed few seconds isn't enough there. The wait goes on
/// while the reading keeps falling; 5 s without a new low (longer than the hold) means sound
/// is still coming in. At most 30 s.
async fn silent_until(ws: &mut Socket, n: usize, what: &str) {
    let start = Instant::now();
    let (mut low, mut low_at) = (f64::INFINITY, start);
    let mut seen = Vec::new();
    loop {
        let p = input_peak(ws, n).await;
        if p < -60.0 {
            return;
        }
        let now = Instant::now();
        if p < low {
            (low, low_at) = (p, now);
        }
        seen.push(format!("{:.2}s {p}", (now - start).as_secs_f64()));
        assert!(
            now - low_at < Duration::from_secs(5) && now - start < Duration::from_secs(30),
            "{what}: channel {n}'s input at {p} dB, no lower than {low} dB for {:.1} s (read: {})",
            (now - low_at).as_secs_f64(),
            seen[seen.len().saturating_sub(20)..].join(", ")
        );
    }
}

/// The desk's own clock in a Cantor state (`deskFrames`), seconds: how much sound it has run.
/// A loaded machine runs the desk's blocks late, so it falls behind the wall clock; what the
/// desk records and plays goes by this clock.
fn desk_secs(st: &Value) -> f64 {
    if st["desk"].is_object() {
        assert_eq!(
            st["deskFrames"], st["desk"]["samples_run"],
            "the desk's clock is IDN's own, read with the state"
        );
    }
    st["deskFrames"].as_f64().expect("the desk's clock") / f64::from(protocol::CANTOR_SAMPLE_RATE)
}

/// The soundcheck's place in the recording (seconds) and the desk's clock (seconds), read
/// together.
async fn position(addr: SocketAddr) -> (f64, f64) {
    let st = get_json(addr, "/api/v1/cantor").await;
    let at = st["desk"]["soundcheck"]["position"]
        .as_f64()
        .expect("a soundcheck position");
    (at, desk_secs(&st))
}

/// How fast the soundcheck goes round a section `len` seconds long, in recording seconds a
/// second of the desk's own clock, over at least `secs` of it. The way gone is added up from
/// read to read, so any number of turns counts. A read so late that the desk ran most of a
/// turn since the last one can't tell how many turns went by: the measure starts again.
async fn speed(addr: SocketAddr, secs: f64, len: f64) -> f64 {
    let end = Instant::now() + Duration::from_secs(30);
    let (mut p0, mut c0) = position(addr).await;
    let (mut gone, mut ran) = (0.0, 0.0);
    while ran < secs {
        assert!(
            Instant::now() < end,
            "no {secs} s of the desk's clock read closely enough in 30 s ({ran:.2} s so far)"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (p1, c1) = position(addr).await;
        if c1 - c0 > len * 0.5 {
            (gone, ran) = (0.0, 0.0);
        } else {
            // A small step back is no turn (the place is read a block early or late).
            let step = p1 - p0;
            gone += if step < -len * 0.5 { step + len } else { step };
            ran += c1 - c0;
        }
        (p0, c0) = (p1, c1);
    }
    gone / ran
}

/// Waits until the desk's own clock has run `secs` since `since`.
async fn desk_runs(addr: SocketAddr, since: f64, secs: f64) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let ran = desk_secs(&get_json(addr, "/api/v1/cantor").await) - since;
        if ran >= secs {
            return;
        }
        assert!(Instant::now() < end, "the desk ran {ran:.2} s in 30 s");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_is_listed_played_back_looped_renamed_and_deleted() {
    let fx = fixture("cantor-live-record");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = ok(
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
    );
    let talk = st["desk"]["settings"]["talkback"]["channel"]
        .as_u64()
        .unwrap_or_else(|| {
            panic!(
                "the talkback channel: {}",
                st["desk"]["settings"]["talkback"]
            )
        }) as usize;
    let list = recordings(addr).await;
    assert_eq!(
        list["library"], true,
        "new recordings go to the library: {list}"
    );
    assert!(list["recordings"].as_array().unwrap().is_empty(), "{list}");

    // The tone on the talkback input; the talkback channel recorded.
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = feed_tone(addr, stop.clone());
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The recording keeps real time: what the desk's clock skipped on a busy machine is in it
    // as silence (`record.silence_s`). So it is no shorter than the desk ran from the start's
    // answer to just before the stop with the silence by then, and no longer than the time that
    // passed from just before the start to the stop's answer.
    let before_start = Instant::now();
    let started = patch_ok(
        addr,
        json!([{"cmd": "record_start", "body": {"channels": [talk], "name": NAME}}]),
        "record",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    // Listed while it grows; no soundcheck while recording.
    let list = recordings(addr).await;
    let r = find(&list, NAME).unwrap_or_else(|| panic!("growing: {list}"));
    assert_eq!(r["growing"], true, "{r}");
    assert_eq!(r["place"], "library", "{r}");
    let refused = patch(addr, json!([{"cmd": "soundcheck", "body": {"name": NAME}}])).await;
    assert_eq!(refused.status, 409, "{}", text(&refused));
    assert!(
        text(&refused).contains("stop the recording"),
        "{}",
        text(&refused)
    );
    // 2.5 s of the desk's own clock: by the wall clock a loaded machine records less.
    desk_runs(addr, desk_secs(&started), 2.5).await;
    let before_stop = get_json(addr, "/api/v1/cantor").await;
    patch_ok(addr, json!([{"cmd": "record_stop"}]), "stop").await;
    let most = before_start.elapsed().as_secs_f64();
    let ran = desk_secs(&before_stop) - desk_secs(&started);
    let silence = before_stop["desk"]["record"]["silence_s"]
        .as_f64()
        .unwrap_or_else(|| panic!("the silence: {}", before_stop["desk"]["record"]));
    let least = ran + silence;
    // The stage goes silent.
    stop.store(true, Ordering::SeqCst);
    feeder.await.unwrap();

    // Listed: its track (the talkback channel), length, size, start; in the library once
    // the library has looked (its id).
    let end = Instant::now() + Duration::from_secs(15);
    let r = loop {
        let list = recordings(addr).await;
        if let Some(r) = find(&list, NAME)
            && r["growing"] == false
            && r["libraryId"].is_string()
        {
            break r.clone();
        }
        assert!(
            Instant::now() < end,
            "never listed whole in the library: {list}"
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    assert_eq!(
        r["tracks"],
        json!([{"channel": talk, "name": "Talkback"}]),
        "{r}"
    );
    let secs = r["seconds"].as_f64().unwrap();
    assert!(
        ran > 0.0,
        "the desk's clock stood still while it recorded: {ran} s"
    );
    // A block or two either way (the clock is counted on the desk's output, a block behind
    // its mixing; `seconds` in hundredths).
    assert!(
        least - 0.02 <= secs && secs <= most + 0.02,
        "recorded {secs:.3} s; the desk ran {ran:.3} s and filled {silence:.3} s with silence \
         before the stop, {most:.3} s passed: {r}"
    );
    // A 32-bit float mono track of that length, at least.
    assert!(
        r["bytes"].as_f64().unwrap() >= (secs - 0.01) * 48_000.0 * 4.0,
        "{r}"
    );
    assert!(r["started"].is_string(), "{r}");
    assert_eq!(r["peaks"], true, "{r}");
    assert_eq!(r["title"], NAME, "{r}");
    // Not media of the Codex's: its media browser doesn't list it.
    let lib = get_json(addr, "/api/v1/codex/library?limit=5000").await;
    assert!(
        !lib.to_string().contains(NAME),
        "the media browser lists the recording: {lib}"
    );

    // Its waveform: the tone at half scale (about 64 of 127), but for the silence filled in.
    let w = get_json(
        addr,
        &format!("/api/v1/cantor/peaks?recording={NAME_Q}&points=100"),
    )
    .await;
    let max: Vec<i64> = w["max"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert!(!max.is_empty() && max.len() <= 101, "{w}");
    assert!(
        max.iter().filter(|m| **m >= 50).count() as f64 > max.len() as f64 * ran / secs / 2.0,
        "{w}"
    );
    let one = get_json(
        addr,
        &format!("/api/v1/cantor/peaks?recording={NAME_Q}&track={talk}&points=100"),
    )
    .await;
    assert_eq!(one["max"], w["max"], "one track: the whole");
    let none = http(
        addr,
        "GET",
        &format!("/api/v1/cantor/peaks?recording={NAME_Q}&track=9"),
        &[],
        None,
    )
    .await;
    assert_eq!(none.status, 404, "{}", text(&none));

    // The desk as it started, as a new snapshot (never over one kept).
    let st = patch_ok(
        addr,
        json!([{"cmd": "snapshot_from_recording", "body": {"recording": NAME, "name": "As rehearsed"}}]),
        "snapshot from the recording",
    )
    .await;
    assert!(
        st["desk"]["snapshots"].to_string().contains("As rehearsed"),
        "{}",
        st["desk"]["snapshots"]
    );
    let again = patch(
        addr,
        json!([{"cmd": "snapshot_from_recording", "body": {"recording": NAME, "name": "As rehearsed"}}]),
    )
    .await;
    assert_eq!(again.status, 400, "{}", text(&again));
    assert!(text(&again).contains("already"), "{}", text(&again));

    // The soundcheck plays the tone back onto the channel, the stage silent.
    let (mut meters, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
            .await
            .expect("the meters socket");
    silent_until(&mut meters, talk, "the stage silent").await;
    patch_ok(
        addr,
        json!([
            {"cmd": "soundcheck", "body": {"name": NAME}},
            {"cmd": "soundcheck_transport", "body": {"action": "loop", "on": true}},
            {"cmd": "soundcheck_transport", "body": {"action": "play"}},
        ]),
        "soundcheck",
    )
    .await;
    peak_until(&mut meters, talk, "played back", |p| p > -12.0).await;
    // No recording during a soundcheck (it would take the recording played back).
    let refused = patch(addr, json!([{"cmd": "record_start", "body": {}}])).await;
    assert_eq!(refused.status, 409, "{}", text(&refused));
    assert!(
        text(&refused).contains("end the soundcheck"),
        "{}",
        text(&refused)
    );
    // Keep live: the channel takes the (silent) stage again.
    patch_ok(
        addr,
        json!([{"cmd": "soundcheck_live", "body": {"n": talk, "live": true}}]),
        "keep live",
    )
    .await;
    silent_until(&mut meters, talk, "kept live").await;
    patch_ok(
        addr,
        json!([{"cmd": "soundcheck_live", "body": {"n": talk, "live": false}}]),
        "back to the recording",
    )
    .await;
    peak_until(&mut meters, talk, "played back again", |p| p > -12.0).await;
    drop(meters);

    // The section loop at 0.5×: half the speed of 1×, so a turn lasts twice as long.
    // Both speeds are measured on the section loop, so the playback never reaches the
    // recording's end while a busy box catches up (seen: 0.014 s/s at 1×, the playback over).
    // The section is as long however much silence a busy machine's recording took in.
    let (from, to) = (0.1, (secs - 0.1).min(2.6));
    patch_ok(
        addr,
        json!([{"cmd": "soundcheck_loop", "body": {"from": from, "to": to, "speed": 1.0, "on": true}}]),
        "loop at 1×",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let normal = speed(addr, 1.0, to - from).await;
    patch_ok(
        addr,
        json!([{"cmd": "soundcheck_loop", "body": {"from": from, "to": to, "speed": 0.5, "on": true}}]),
        "loop at 0.5×",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let slow = speed(addr, 1.5, to - from).await;
    assert!(
        (0.95..1.05).contains(&normal) && (0.45..0.55).contains(&slow),
        "1×: {normal:.3} s/s, 0.5×: {slow:.3} s/s (on the desk's clock)"
    );
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(
        st["desk"]["soundcheck"]["section"]["speed"], 0.5,
        "{}",
        st["desk"]["soundcheck"]
    );

    // Renamed (its title); not deleted while it plays in the soundcheck; deleted then.
    let r = http(
        addr,
        "PATCH",
        &format!("/api/v1/cantor/recordings/{NAME_Q}"),
        &[],
        Some(json!({"title": "Tuesday tone"})),
    )
    .await;
    let list = ok(&r, 200, "rename");
    assert_eq!(
        find(&list, NAME).unwrap()["title"],
        "Tuesday tone",
        "{list}"
    );
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/cantor/recordings/{NAME_Q}"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 409, "{}", text(&r));
    assert!(text(&r).contains("soundcheck"), "{}", text(&r));
    patch_ok(
        addr,
        json!([{"cmd": "soundcheck", "body": {}}]),
        "soundcheck off",
    )
    .await;
    let st = get_json(addr, "/api/v1/cantor").await;
    assert!(
        st["desk"]["soundcheck"].is_null(),
        "{}",
        st["desk"]["soundcheck"]
    );
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/cantor/recordings/{NAME_Q}"),
        &[],
        None,
    )
    .await;
    let list = ok(&r, 200, "delete");
    assert!(find(&list, NAME).is_none(), "{list}");
    let missing = http(
        addr,
        "GET",
        &format!("/api/v1/cantor/peaks?recording={NAME_Q}"),
        &[],
        None,
    )
    .await;
    assert_eq!(missing.status, 404, "{}", text(&missing));
    server.shutdown().await.unwrap();
}
