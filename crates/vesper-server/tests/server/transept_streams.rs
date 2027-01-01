//! Vesper Transept's streams and recording (`/api/v1/transept/streams`, `…/recording`): the
//! program recorded to a temp folder from the engine's synthetic black inputs (with each
//! camera on its own, ISO), paused and resumed, split, listed; a stream to an SRT listener on
//! loopback (FFmpeg's, when the `ffmpeg` program is installed) and to a port nobody listens
//! on (reconnecting, an alert); never to the internet. Stream keys never shown, kept
//! owner-only and never in a settings backup; the program format locked while recording; too
//! little disk refused; who may do what; `transeptStreamsChanged`.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

const KEY: &str = "synthetic-key-0123-4567-89ab";

fn ok(r: &Resp, status: u16, what: &str) -> Value {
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

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, path, &[], body).await
}

/// Transept on, with `cameras` cameras (no source: the engine's black).
async fn transept_with(addr: SocketAddr, cameras: usize) {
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
    for n in 1..=cameras {
        ok(
            &call(
                addr,
                "POST",
                "/api/v1/transept/cameras",
                Some(json!({"name": format!("Cam {n}")})),
            )
            .await,
            201,
            "add a camera",
        );
    }
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/transept").await;
        if st["running"] == true {
            return;
        }
        assert!(Instant::now() < end, "the engine never ran: {st}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Whether this box encodes H.264; tests that need it say so and pass otherwise.
async fn can_encode(addr: SocketAddr) -> bool {
    let s = get_json(addr, "/api/v1/transept/streams").await;
    let ok = s["encoder"]["codec"] == "h264";
    if !ok {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
    }
    ok
}

async fn status_until(
    addr: SocketAddr,
    what: &str,
    secs: u64,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let s = get_json(addr, "/api/v1/transept/streams/status").await;
        if pred(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: never; {s}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.retain(|p| p.extension().is_some_and(|e| e == "mp4" || e == "mkv"));
    v.sort();
    v
}

/// An H.264 file at `size`, at least `min_s` long.
fn check_file(path: &Path, size: (usize, usize), min_s: f64) {
    // The process's FFmpeg, never a second probe (see the streaming tests: M-4).
    let m = idn_ffmpeg::media::probe(path, media::machine_ffmpeg()).expect("the file opens");
    let v = m.video.as_ref().expect("a video stream");
    assert_eq!(v.codec, "h264", "{m:?}");
    assert_eq!((v.width, v.height), size, "{m:?}");
    if let Some(d) = m.duration {
        assert!(d.as_secs_f64() >= min_s, "{} lasts {d:?}", path.display());
    }
}

fn program_size(st: &Value) -> (usize, usize) {
    let r = st["runningFormat"]["resolution"]
        .as_str()
        .unwrap_or("1280x720");
    let (w, h) = r.split_once('x').unwrap();
    (w.parse().unwrap(), h.parse().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_keys_stay_on_the_box_and_out_of_backups() {
    let fx = fixture("transept-stream-keys");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let d = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            Some(json!({"name": "YouTube", "service": "youTube", "backup": true, "key": KEY})),
        )
        .await,
        201,
        "add YouTube",
    );
    let id = d["id"].as_str().unwrap().to_string();
    assert_eq!(d["keySet"], true);
    assert_eq!(d["keyHint"], "89ab");
    assert_eq!(d["url"], "rtmps://a.rtmps.youtube.com:443/live2");
    assert_eq!(
        d["backupUrl"],
        "rtmps://b.rtmps.youtube.com:443/live2?backup=1"
    );
    let srt = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            Some(json!({"name": "Site", "url": "srt://127.0.0.1:9?passphrase=synthetic-pass-1"})),
        )
        .await,
        201,
        "add SRT",
    );
    assert_eq!(srt["url"], "srt://127.0.0.1:9?passphrase=***");
    for path in [
        "/api/v1/transept/streams",
        "/api/v1/transept/streams/status",
    ] {
        let text = String::from_utf8_lossy(&call(addr, "GET", path, None).await.body).into_owned();
        assert!(
            !text.contains(KEY) && !text.contains("synthetic-pass-1"),
            "{path}: {text}"
        );
    }
    // Kept on the box, owner-only, never in a backup.
    let file = fx.dir.join(vesper_server::switcher::streams::SETTINGS_FILE);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains(KEY) && saved.contains("synthetic-pass-1"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }
    let items = vesper_codex::backups::vesper::collect(&fx.dir).unwrap();
    for i in &items {
        assert!(!i.item.key.contains("transept-streams"), "{}", i.item.key);
        let bytes = String::from_utf8_lossy(&i.bytes);
        assert!(
            !bytes.contains(KEY) && !bytes.contains("synthetic-pass"),
            "{}",
            i.item.key
        );
    }
    // An edit without a key keeps it; the SRT URL sent back as shown keeps its passphrase.
    let d = ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/transept/streams/destinations/{id}"),
            Some(json!({"name": "YouTube main", "service": "youTube"})),
        )
        .await,
        200,
        "rename",
    );
    assert_eq!(d["keySet"], true);
    assert!(d.get("backupUrl").is_none(), "{d}");
    let sid = srt["id"].as_str().unwrap();
    ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/transept/streams/destinations/{sid}"),
            Some(json!({"name": "Site", "url": srt["url"]})),
        )
        .await,
        200,
        "the shown SRT URL",
    );
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(
        saved.contains(KEY) && saved.contains("synthetic-pass-1"),
        "{saved}"
    );
    // `""` removes the key; a YouTube destination without one can't go live.
    let d = ok(
        &call(
            addr,
            "PUT",
            &format!("/api/v1/transept/streams/destinations/{id}"),
            Some(json!({"name": "YouTube", "service": "youTube", "key": ""})),
        )
        .await,
        200,
        "remove the key",
    );
    assert_eq!(d["keySet"], false);
    assert!(!std::fs::read_to_string(&file).unwrap().contains(KEY));
    let r = call(
        addr,
        "POST",
        "/api/v1/transept/streams/live",
        Some(json!({"destinations": [id]})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    // Bad destinations are refused, on their field.
    for (bad, field) in [
        (json!({"name": "", "service": "youTube"}), "name"),
        (json!({"name": "X"}), "url"),
        (json!({"name": "X", "url": "http://127.0.0.1/live"}), "url"),
        (
            json!({"name": "X", "service": "facebook", "backup": true}),
            "backupUrl",
        ),
        (
            json!({"name": "X", "service": "youTube", "key": "a b"}),
            "key",
        ),
    ] {
        let r = call(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            Some(bad.clone()),
        )
        .await;
        assert_eq!(r.status, 400, "{bad}");
        assert_eq!(r.json()["error"]["field"], field, "{bad}");
    }
    // Kept across a restart.
    server.shutdown().await.unwrap();
    let server = start_server(&fx, true, false).await;
    let s = get_json(server.addr, "/api/v1/transept/streams").await;
    assert_eq!(s["destinations"].as_array().unwrap().len(), 2, "{s}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn records_the_program_and_each_camera_to_a_folder() {
    let fx = fixture("transept-recording");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    transept_with(addr, 2).await;
    if !can_encode(addr).await {
        return;
    }
    let size = program_size(&get_json(addr, "/api/v1/transept").await);
    let folder = fx.dir.join("transept-recordings");
    let mut ws = Client::connect(addr, "").await;
    let s = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(json!({
                "folder": folder.display().to_string(),
                "name": "Service",
                "iso": true,
                "minFreeGb": 0.0,
                "quality": "low",
            })),
        )
        .await,
        200,
        "settings",
    );
    assert_eq!(s["recordingsFolder"], folder.display().to_string());
    let st = ok(
        &call(addr, "POST", "/api/v1/transept/recording/start", None).await,
        200,
        "start",
    );
    assert_eq!(st["busy"], true, "{st}");
    let rec = &st["recording"];
    assert!(
        rec["file"].as_str().unwrap().starts_with("Service "),
        "{rec}"
    );
    assert_eq!(rec["isos"].as_array().unwrap().len(), 2, "{rec}");
    assert!(!rec["encoder"].as_str().unwrap().is_empty());
    assert_eq!(
        call(addr, "POST", "/api/v1/transept/recording/start", None)
            .await
            .status,
        409,
        "already recording"
    );
    // The format can't change while recording.
    let r = call(
        addr,
        "PUT",
        "/api/v1/transept/format",
        Some(json!({"format": {"resolution": "1280x720", "fps": "25"}})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("recording"));
    status_until(addr, "recording live", 20, |s| {
        s["recording"]["state"] == "live" && s["recording"]["bytes"].as_u64() > Some(0)
    })
    .await;
    // An event says so.
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if ws.events.iter().any(|m| {
            m["type"] == "transeptStreamsChanged" && m["streams"]["recording"]["state"] == "live"
        }) {
            break;
        }
        assert!(Instant::now() < end, "no transeptStreamsChanged");
        let m = ws.next_any().await;
        ws.absorb(&m);
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    let st = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/recording/pause",
            Some(json!({"paused": true})),
        )
        .await,
        200,
        "pause",
    );
    assert_eq!(st["recording"]["paused"], true);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let paused = get_json(addr, "/api/v1/transept/streams/status").await;
    let st = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/recording/pause",
            Some(json!({"paused": false})),
        )
        .await,
        200,
        "resume",
    );
    assert_eq!(st["recording"]["paused"], false);
    assert!(
        st["recording"]["durationS"].as_u64()
            <= paused["recording"]["durationS"].as_u64().map(|d| d + 1),
        "paused time isn't counted: {st}"
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    // Listed while written.
    let list = get_json(addr, "/api/v1/transept/recordings").await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .any(|f| f["recording"] == true),
        "{list}"
    );
    let st = ok(
        &call(addr, "POST", "/api/v1/transept/recording/stop", None).await,
        200,
        "stop",
    );
    assert_eq!(st["busy"], false, "{st}");
    assert_eq!(
        call(addr, "POST", "/api/v1/transept/recording/stop", None)
            .await
            .status,
        409
    );
    // The program's file and one per camera, all H.264 at the program's size.
    let files = files_in(&folder);
    assert_eq!(files.len(), 3, "{files:?}");
    for f in &files {
        check_file(f, size, 2.0);
    }
    assert!(
        files
            .iter()
            .any(|f| f.to_string_lossy().ends_with(" - Cam 1.mp4"))
    );
    let list = get_json(addr, "/api/v1/transept/recordings").await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 3, "{list:?}");
    for f in list {
        assert_eq!(f["recording"], false);
        assert!(f["bytes"].as_u64().unwrap() > 0);
        assert!(f["durationS"].as_f64().unwrap() > 2.0, "{f}");
    }
    // The format can change again.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/format",
            Some(json!({"format": {"resolution": "1280x720", "fps": "25"}})),
        )
        .await,
        200,
        "the format after recording",
    );
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_needs_free_space_and_good_settings() {
    let fx = fixture("transept-recording-space");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    transept_with(addr, 1).await;
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(json!({"minFreeGb": 9999.0, "container": "mkv"})),
        )
        .await,
        200,
        "settings",
    );
    let r = call(addr, "POST", "/api/v1/transept/recording/start", None).await;
    assert_eq!(r.status, 507, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["error"]["code"], "insufficientStorage");
    let s = get_json(addr, "/api/v1/transept/streams/status").await;
    assert_eq!(s["busy"], false);
    assert!(s["disk"]["neededBytes"].as_u64().unwrap() >= 9_999_000_000_000);
    assert!(s["disk"]["bytesPerHour"].as_u64().unwrap() > 0);
    // The time left: read from the disk, at the settings' rate (nothing records), and low
    // with less free than a recording needs.
    assert!(s["disk"]["freeBytes"].as_u64().is_some(), "{s}");
    assert!(s["disk"]["secondsLeft"].as_u64().is_some(), "{s}");
    assert_eq!(s["disk"]["atCurrentRate"], false, "{s}");
    assert_eq!(s["disk"]["low"], true, "{s}");
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(json!({"minFreeGb": 0.0})),
        )
        .await,
        200,
        "no minimum",
    );
    let s = get_json(addr, "/api/v1/transept/streams/status").await;
    let (free, per_hour) = (
        s["disk"]["freeBytes"].as_u64().unwrap(),
        s["disk"]["bytesPerHour"].as_u64().unwrap(),
    );
    let left = s["disk"]["secondsLeft"].as_u64().unwrap();
    let want = (free as f64 / per_hour as f64 * 3600.0) as u64;
    // The disk is read afresh for each status: other writers move it a little.
    assert!(
        left.abs_diff(want) <= want / 100 + 1,
        "{left} vs {want}: {s}"
    );
    assert_eq!(
        s["disk"]["low"],
        left < 600 || free < s["disk"]["neededBytes"].as_u64().unwrap(),
        "{s}"
    );
    for bad in [
        json!({"folder": "relative/path"}),
        json!({"splitMinutes": 5000}),
        json!({"name": ""}),
        json!({"minFreeGb": -1.0}),
    ] {
        let r = call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(bad.clone()),
        )
        .await;
        assert_eq!(r.status, 400, "{bad}");
    }
    server.shutdown().await.unwrap();
}

/// A local SRT listener: `ffmpeg` receiving into `out` (MPEG-TS), if the program is here.
fn srt_listener(port: u16, out: &Path) -> Option<std::process::Child> {
    std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-probesize",
            "500000",
            "-analyzeduration",
            "1000000",
            "-i",
        ])
        .arg(format!("srt://127.0.0.1:{port}?mode=listener"))
        .args(["-c", "copy", "-f", "mpegts"])
        .arg(out)
        .stdin(std::process::Stdio::null())
        .spawn()
        .ok()
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_to_srt_on_loopback_and_says_when_it_cant() {
    let fx = fixture("transept-streams-srt");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    transept_with(addr, 1).await;
    if !can_encode(addr).await {
        return;
    }
    // Nobody listens: reconnecting, then an alert.
    let dead = free_udp_port();
    let d = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            Some(json!({"name": "Nobody", "url": format!("srt://127.0.0.1:{dead}"), "adaptive": false})),
        )
        .await,
        201,
        "add",
    );
    let dead_id = d["id"].as_str().unwrap().to_string();
    let st = ok(
        &call(addr, "POST", "/api/v1/transept/streams/live", None).await,
        200,
        "go live",
    );
    assert_eq!(st["streams"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!(st["busy"], true);
    status_until(addr, "an alert for the dead ingest", 30, |s| {
        s["streams"][0]["state"] == "reconnecting"
            && s["streams"][0]["health"] == "error"
            && s["alerts"]
                .as_array()
                .is_some_and(|a| a.iter().any(|a| a["about"] == dead_id.as_str()))
    })
    .await;
    // A live destination can't be changed or removed.
    let path = format!("/api/v1/transept/streams/destinations/{dead_id}");
    assert_eq!(call(addr, "DELETE", &path, None).await.status, 409);
    let st = ok(
        &call(addr, "POST", "/api/v1/transept/streams/stop", None).await,
        200,
        "stop",
    );
    assert_eq!(st["busy"], false, "{st}");
    assert_eq!(call(addr, "DELETE", &path, None).await.status, 204);

    // FFmpeg's SRT listener on loopback, when the program is installed.
    let port = free_udp_port();
    let out = fx.dir.join("received.ts");
    let Some(mut listener) = srt_listener(port, &out) else {
        eprintln!("SKIPPED the SRT receive: no ffmpeg program");
        server.shutdown().await.unwrap();
        return;
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    let d = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            Some(json!({"name": "Loopback", "url": format!("srt://127.0.0.1:{port}"), "quality": "low"})),
        )
        .await,
        201,
        "add the listener",
    );
    let id = d["id"].as_str().unwrap().to_string();
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/live",
            Some(json!({"destinations": [id]})),
        )
        .await,
        200,
        "live to the listener",
    );
    let s = status_until(addr, "live to the listener", 30, |s| {
        s["streams"][0]["state"] == "live" && s["streams"][0]["bytes"].as_u64() > Some(100_000)
    })
    .await;
    assert!(
        !s["streams"][0]["encoder"].as_str().unwrap().is_empty(),
        "{s}"
    );
    // FFmpeg writes once it has read enough to know the stream (its probe).
    let end = Instant::now() + Duration::from_secs(20);
    while std::fs::metadata(&out).map_or(0, |m| m.len()) <= 50_000 && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(
        call(
            addr,
            "PUT",
            "/api/v1/transept/format",
            Some(json!({"format": {"resolution": "1280x720", "fps": "25"}})),
        )
        .await
        .status,
        409,
        "no format change while live"
    );
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/stop",
            Some(json!({"destinations": [id]})),
        )
        .await,
        200,
        "stop",
    );
    // The stream ended: the listener sees its end and finishes its file (killed if not).
    let end = Instant::now() + Duration::from_secs(10);
    while listener.try_wait().ok().flatten().is_none() && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let _ = listener.kill();
    let _ = listener.wait();
    let got = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    assert!(got > 50_000, "the listener got {got} bytes");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_transept_off_stops_the_recording() {
    let fx = fixture("transept-recording-off");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    transept_with(addr, 1).await;
    if !can_encode(addr).await {
        return;
    }
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(json!({"minFreeGb": 0.0})),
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
    // Something written first (a file is made with its first packets).
    status_until(addr, "recording", 20, |s| {
        s["recording"]["state"] == "live" && s["recording"]["bytes"].as_u64() > Some(0)
    })
    .await;
    // Not without a word about the recording.
    let off = async |body| call(addr, "PUT", "/api/v1/transept", Some(body)).await;
    let r = off(json!({"enabled": false})).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["error"]["code"], "liveShow");
    let r = off(json!({"enabled": false, "confirm": true})).await;
    ok(&r, 200, "turn it off");
    status_until(addr, "stopped with Transept", 10, |s| s["busy"] == false).await;
    let files = files_in(&fx.dir.join("recordings/transept"));
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(
        call(addr, "POST", "/api/v1/transept/recording/start", None)
            .await
            .status,
        409,
        "Transept off"
    );
    server.shutdown().await.unwrap();
}

/// Pairs a client with the server's pairing code; its key.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = call(
        server.addr,
        "POST",
        "/api/v1/pair",
        Some(json!({"code": server.pairing_code(), "clientName": name})),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_go_live_and_record_admins_set_them_up() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-streams-roles");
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
    let d = ok(
        &call(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            Some(a_key),
            Some(json!({"name": "Nobody", "url": format!("srt://127.0.0.1:{}", free_udp_port())})),
        )
        .await,
        201,
        "add",
    );
    let id = d["id"].as_str().unwrap().to_string();
    // Unpaired: nothing.
    assert_eq!(
        call(addr, "GET", "/api/v1/transept/streams", None, None)
            .await
            .status,
        401
    );
    // Every PC an operator: reads, live, stop, record; not destinations or settings.
    operator_pcs(addr, Some(a_key)).await;
    ok(
        &call(addr, "GET", "/api/v1/transept/streams", b, None).await,
        200,
        "read",
    );
    for (method, path, body) in [
        (
            "POST",
            "/api/v1/transept/streams/destinations".to_string(),
            json!({"name": "X", "url": "rtmp://127.0.0.1/live"}),
        ),
        (
            "PUT",
            format!("/api/v1/transept/streams/destinations/{id}"),
            json!({"name": "X", "url": "rtmp://127.0.0.1/live"}),
        ),
        (
            "DELETE",
            format!("/api/v1/transept/streams/destinations/{id}"),
            json!({}),
        ),
        (
            "PUT",
            "/api/v1/transept/recording/settings".to_string(),
            json!({"iso": true}),
        ),
    ] {
        let r = call(addr, method, &path, b, Some(body)).await;
        assert_eq!(r.status, 403, "an operator {method} {path}");
    }
    // Operators may try (Transept is off here: 409, not 403).
    for path in [
        "/api/v1/transept/streams/live",
        "/api/v1/transept/recording/start",
    ] {
        let r = call(addr, "POST", path, b, None).await;
        assert_eq!(
            r.status,
            409,
            "an operator {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    ok(
        &call(addr, "POST", "/api/v1/transept/streams/stop", b, None).await,
        200,
        "an operator stops",
    );
    // An admin may set them up.
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/recording/settings",
            Some(&admin),
            Some(json!({"iso": true})),
        )
        .await,
        200,
        "an admin sets recording",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    assert!(text.contains("transept.stream.destination.add"), "{text}");
    assert!(text.contains("transept.recording.settings"), "{text}");
    assert!(!text.contains("srt://"), "no URL in the audit: {text}");
    server.shutdown().await.unwrap();
}
