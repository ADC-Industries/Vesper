//! Vesper Transept's stream mix (`/api/v1/transept/sound…`): the default mix (Vesper's show
//! sound), sources chosen by admins and levels by operators, the meters
//! (`transeptSoundLevels`), and a recording of the program that carries the mix: Vesper's bus
//! playing a synthetic sine (an audio input on the `test-sine:<Hz>` capture device, mode On)
//! is in the file's sound track, and a muted master leaves it silent. The monitor socket
//! (`/transept/sound/monitor`) carries the mix, then the solo.

use crate::audio::pitch;
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A device name of its own across the test binary (devices are process-wide).
const SINE: &str = "test-sine:620";

pub(crate) fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    if r.body.is_empty() {
        Value::Null
    } else {
        r.json()
    }
}

pub(crate) async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, path, &[], body).await
}

/// Transept on with one camera (no source: the engine's black); its ID.
pub(crate) async fn transept_on(addr: SocketAddr) -> String {
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept",
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "turn it on",
    );
    let cam = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/cameras",
            Some(json!({"name": "Cam 1"})),
        )
        .await,
        201,
        "add a camera",
    );
    let end = Instant::now() + Duration::from_secs(20);
    while get_json(addr, "/api/v1/transept").await["running"] != true {
        assert!(Instant::now() < end, "the engine never ran");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    cam["id"].as_str().unwrap().to_string()
}

/// Until the meters show what `pred` wants of their peaks (by ID), all in one message: levels
/// that stay the same aren't sent again.
async fn meters_until(ws: &mut Client, what: &str, pred: impl Fn(&dyn Fn(&str) -> f64) -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    let mut last = Value::Null;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(1), ws.next_any())
            .await
            .unwrap_or(Value::Null);
        if m["type"] == "transeptSoundLevels" {
            let peak = |id: &str| {
                (m["levels"].as_array().into_iter().flatten())
                    .find(|l| l["id"] == id)
                    .and_then(|l| l["peak"].as_f64())
                    .unwrap_or(f64::NAN)
            };
            if pred(&peak) {
                return;
            }
            last = m;
        }
        assert!(Instant::now() < end, "{what}: never, last {last}");
    }
}

/// Records the program for `secs`; the file.
pub(crate) async fn record(addr: SocketAddr, folder: &Path, name: &str, secs: u64) -> PathBuf {
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(json!({
                "folder": folder.display().to_string(),
                "name": name,
                "minFreeGb": 0.0,
                "quality": "low",
            })),
        )
        .await,
        200,
        "settings",
    );
    ok(
        &call(addr, "POST", "/api/v1/transept/recording/start", None).await,
        200,
        "start",
    );
    tokio::time::sleep(Duration::from_secs(secs)).await;
    ok(
        &call(addr, "POST", "/api/v1/transept/recording/stop", None).await,
        200,
        "stop",
    );
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(name))
        })
        .collect();
    files.sort();
    files.pop().expect("a recording")
}

/// The file's sound from 1 s on (stereo, 48 kHz) and its peak.
pub(crate) fn sound_of(path: &Path) -> (Vec<f32>, f32) {
    let mut r =
        idn_ffmpeg::media::AudioReader::open(path, idn_ffmpeg::media::AudioReaderConfig::default())
            .expect("the recording has a sound track");
    let mut out = vec![0f32; 48_000 * 2];
    let n = r.read(48_000, &mut out).expect("its sound reads");
    out.truncate(n * 2);
    let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
    (out, peak)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stream_mix_is_what_a_recording_carries() {
    let fx = fixture("transept-sound");
    // Vesper's show sound: an audio input in mode On, a sine at −6 dBFS.
    let input = model::AudioInput {
        name: "Stream mic".into(),
        sort_key: "a".into(),
        mode: model::AudioInputMode::On,
        ..model::AudioInput::default()
    };
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device { name: SINE.into() },
        ..model::AudioInputBinding::default()
    };
    let id = input.id.0.to_string();
    write_doc(&fx.dir, "portable", "audioInput", &id, &input);
    write_doc(&fx.dir, "machine", "audioInputBinding", &id, &binding);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut ws = Client::connect(addr, "").await;
    let cam = transept_on(addr).await;

    // The default mix: Vesper's sound at 0 dB.
    let mix = get_json(addr, "/api/v1/transept/sound").await;
    assert_eq!(mix["sources"][0]["id"], "vesper", "{mix}");
    assert_eq!(mix["masterDb"], 0.0);
    // The meters: Vesper's source and the master show the sine.
    meters_until(
        &mut ws,
        "Vesper's sine on its meter and the master",
        |peak| (-9.0..=-3.0).contains(&peak("vesper")) && peak("master") > -12.0,
    )
    .await;

    // Admins add the camera's sound; an unknown camera is refused with its field.
    let mix = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/sound/sources",
            Some(json!({"sources": [
                {"kind": "vesper"},
                {"kind": "camera", "target": cam},
            ]})),
        )
        .await,
        200,
        "the sources",
    );
    assert_eq!(mix["sources"][1]["id"], format!("camera:{cam}"));
    assert!(mix["sources"][1]["problem"].is_null(), "{mix}");
    let r = call(
        addr,
        "PUT",
        "/api/v1/transept/sound/sources",
        Some(json!({"sources": [{"kind": "camera", "target": "nope"}]})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    // Operators: a fader (clamped), a solo; the status carries them.
    let mix = ok(
        &call(
            addr,
            "PATCH",
            &format!("/api/v1/transept/sound/sources/camera:{cam}"),
            Some(json!({"levelDb": 99.0, "solo": true})),
        )
        .await,
        200,
        "a fader",
    );
    assert_eq!(mix["sources"][1]["levelDb"], 12.0);
    assert_eq!(mix["sources"][1]["solo"], true);
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["streamMix"]["sources"][1]["solo"], true, "{st}");
    // The solo is for the monitor only: the camera is silent, so the monitor is too, while
    // the master still carries the sine.
    meters_until(&mut ws, "the silent soloed camera on the monitor", |peak| {
        peak("monitor") == -60.0
    })
    .await;
    assert_eq!(
        call(
            addr,
            "PATCH",
            "/api/v1/transept/sound/sources/nope",
            Some(json!({"muted": true})),
        )
        .await
        .status,
        404
    );

    if get_json(addr, "/api/v1/transept/streams").await["encoder"]["codec"] != "h264" {
        eprintln!("SKIPPED (the recordings): no H.264 encoder on this machine");
        return;
    }
    // A recording carries the mix: the sine, at about −6 dBFS.
    let folder = fx.dir.join("transept-recordings");
    let file = record(addr, &folder, "With sound", 4).await;
    let (sound, peak) = sound_of(&file);
    assert!(
        peak > 0.25 && peak < 0.9,
        "the sine at −6 dBFS in the recording, peak {peak} ({})",
        file.display()
    );
    let hz = pitch(&sound, 2);
    assert!((hz - 620.0).abs() < 15.0, "the sine's pitch: {hz} Hz");

    // The master muted: the recording's sound is silent.
    ok(
        &call(
            addr,
            "PATCH",
            "/api/v1/transept/sound/master",
            Some(json!({"muted": true})),
        )
        .await,
        200,
        "the master muted",
    );
    let file = record(addr, &folder, "Muted", 3).await;
    let (_, peak) = sound_of(&file);
    assert!(peak < 0.01, "a muted master is silent, peak {peak}");
}

/// The next monitor chunk's header and its peak (0–1), within 5 s.
async fn monitor_chunk(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> (protocol::TranseptMonitorHeader, f32, usize) {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a monitor chunk within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            let (h, pcm) = protocol::TranseptMonitorHeader::decode(&b).expect("a monitor header");
            let peak = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| (i16::from_le_bytes(*s) as f32 / 32768.0).abs())
                .fold(0f32, f32::max);
            return (h, peak, pcm.len() / 4);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_monitor_socket_plays_the_mix_or_the_solo() {
    let fx = fixture("transept-monitor");
    let input = model::AudioInput {
        name: "Monitor mic".into(),
        sort_key: "a".into(),
        mode: model::AudioInputMode::On,
        ..model::AudioInput::default()
    };
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device {
            name: "test-sine:630".into(),
        },
        ..model::AudioInputBinding::default()
    };
    let id = input.id.0.to_string();
    write_doc(&fx.dir, "portable", "audioInput", &id, &input);
    write_doc(&fx.dir, "machine", "audioInputBinding", &id, &binding);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let cam = transept_on(addr).await;
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/sound/sources",
            Some(json!({"sources": [{"kind": "vesper"}, {"kind": "camera", "target": cam}]})),
        )
        .await,
        200,
        "the sources",
    );
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/transept/sound/monitor"))
            .await
            .expect("the monitor socket opens");
    // Nothing soloed: the stream mix, Vesper's sine at about −6 dBFS, chunk after chunk.
    let end = Instant::now() + Duration::from_secs(10);
    let (mut last, mut heard) = (None::<(u64, usize)>, 0);
    while heard < 10 {
        let (h, peak, frames) = monitor_chunk(&mut ws).await;
        assert_eq!((h.channels, h.rate), (2, 48_000), "{h:?}");
        assert_eq!(h.flags & protocol::TRANSEPT_MONITOR_SOLO, 0, "{h:?}");
        if let Some((seq, n)) = last {
            assert!(h.sequence >= seq + n as u64, "chunks in order: {h:?}");
        }
        last = Some((h.sequence, frames));
        if peak > 0.3 && peak < 0.7 {
            heard += 1;
        }
        assert!(Instant::now() < end, "the sine never came on the monitor");
    }
    // The (silent) camera soloed: the monitor is the solo, silent; the stream isn't changed.
    ok(
        &call(
            addr,
            "PATCH",
            &format!("/api/v1/transept/sound/sources/camera:{cam}"),
            Some(json!({"solo": true})),
        )
        .await,
        200,
        "a solo",
    );
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let (h, peak, _) = monitor_chunk(&mut ws).await;
        if h.flags & protocol::TRANSEPT_MONITOR_SOLO != 0 {
            assert!(peak < 0.01, "the soloed camera is silent, peak {peak}");
            break;
        }
        assert!(Instant::now() < end, "the solo never reached the monitor");
    }
    drop(ws);
}
