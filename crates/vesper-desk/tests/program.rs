//! The desk as a program of its own (`serve` and `client::Client`), both ends in this process:
//! a server stand-in passes the apps' requests on, and the desk knows it as its `Host`.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use futures_util::{SinkExt, StreamExt};
use protocol::{CantorStatus, ErrorCode, PatchTranseptSoundLevel};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use vesper_desk::api::{Api, CALLER_HEADER, CLOSE_UNAUTHORIZED, Caller};
use vesper_desk::client::Client;
use vesper_desk::markers::ShowCue;
use vesper_desk::{Alone, Cantor, Discovery, Host, ProgramSound, SoundBlock, access};

/// A server with nothing to give but an ear for the status.
#[derive(Default)]
struct Ear {
    told: Mutex<Vec<CantorStatus>>,
}

/// Vesper's program sound, in every test: a tone of 1 kHz at half scale, 10 ms a block.
struct Tone {
    due: Instant,
}

impl ProgramSound for Tone {
    fn next(&mut self, timeout: Duration, block: &mut SoundBlock) -> bool {
        let wait = self.due.saturating_duration_since(Instant::now());
        if wait > timeout {
            std::thread::sleep(timeout);
            return false;
        }
        std::thread::sleep(wait);
        self.due += Duration::from_millis(10);
        let step = 2.0 * std::f32::consts::PI / 48.0;
        block.rate = 48_000;
        block.left = (0..480).map(|i| 0.5 * (i as f32 * step).sin()).collect();
        block.right = block.left.clone();
        true
    }
}

/// Everything the server hasn't is as [`Alone`] says it.
macro_rules! as_alone {
    ($(fn $f:ident(&self $(, $a:ident: $t:ty)*) $(-> $r:ty)?;)*) => {
        $(fn $f(&self $(, $a: $t)*) $(-> $r)? { Alone.$f($($a),*) })*
    };
}

impl Host for Ear {
    fn status_changed(&self, status: CantorStatus) {
        self.told.lock().unwrap().push(status);
    }
    fn program_sound(&self) -> Option<Box<dyn ProgramSound>> {
        Some(Box::new(Tone {
            due: Instant::now(),
        }))
    }
    as_alone! {
        fn discovery(&self) -> Discovery;
        fn notice(&self, m: Option<String>);
        fn follow_membership(&self, on: bool);
        fn leave_membership(&self);
        fn membership(&self) -> Option<Arc<idn_open_protocol::trust::Enrollment>>;
        fn voice_admin(&self) -> Option<vesper_desk::VoiceAdmin>;
        fn phone_site(&self) -> Option<vesper_desk::PhoneSite>;
        fn issue_token(&self, u: &str, e: &str, s: &str, l: Duration) -> Result<vesper_desk::SiteToken, protocol::ApiError>;
        fn withdraw_tokens(&self, u: &str) -> Result<(), String>;
        fn library_root(&self) -> Option<std::path::PathBuf>;
        fn library_items(&self, p: &[String]) -> Option<Vec<Option<vesper_desk::LibraryItem>>>;
        fn library_rescan(&self) -> bool;
        fn library_bring_back(&self, i: &str) -> Result<(), String>;
        fn library_set_title(&self, i: &str, t: &str) -> Result<(), String>;
        fn library_delete(&self, i: &str, b: &str) -> Result<(), String>;
    }
}

struct Running {
    _data: tempfile::TempDir,
    cantor: Arc<Cantor>,
    ear: Arc<Ear>,
    at: SocketAddr,
    stop: watch::Sender<bool>,
    served: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Running {
    async fn new() -> Running {
        let data = tempfile::tempdir().unwrap();
        let cantor = Arc::new(Cantor::load(data.path(), 0));
        let ear = Arc::new(Ear::default());
        cantor.set_host(ear.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (stop, stopped) = watch::channel(false);
        let served = tokio::spawn(vesper_desk::serve::serve(
            listener,
            cantor.clone(),
            stopped,
            Duration::from_secs(10),
        ));
        Running {
            _data: data,
            cantor,
            ear,
            at,
            stop,
            served,
        }
    }

    fn client(&self) -> Client {
        let at = self.at;
        Client::new(move || TcpStream::connect(at), HeaderMap::new())
    }

    async fn end(self) {
        let _ = self.stop.send(true);
        tokio::time::timeout(Duration::from_secs(10), self.served)
            .await
            .expect("the desk's routes end")
            .unwrap()
            .unwrap();
        tokio::task::spawn_blocking(move || self.cantor.stop())
            .await
            .unwrap();
    }
}

fn caller(socket: Option<&str>) -> HeaderValue {
    Caller {
        by: "Zoë".into(),
        client: "Desk PC".into(),
        address: "192.0.2.7".parse().unwrap(),
        server: "192.0.2.10:48080".into(),
        socket: socket.map(str::to_owned),
        new_id: None,
        titles_only: false,
    }
    .header()
}

fn request(method: &str, path: &str, body: Option<Value>) -> Request {
    Request::builder()
        .method(method)
        .uri(path)
        .header(CALLER_HEADER, caller(None))
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap()
}

async fn answer(client: &Client, req: Request) -> (StatusCode, Bytes) {
    let r = client.forward(req).await;
    let status = r.status();
    let body = axum::body::to_bytes(r.into_body(), 32 << 20).await.unwrap();
    (status, body)
}

async fn turned_on(client: &Client) {
    let on = request("PUT", "/api/v1/cantor", Some(json!({"enabled": true})));
    let (status, body) = answer(client, on).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
}

/// Every route of the table is the desk's, with its methods; none is answered without a word
/// about who asks.
#[tokio::test(flavor = "multi_thread")]
async fn every_route_is_there_and_wants_a_caller() {
    use tower::ServiceExt;
    let data = tempfile::tempdir().unwrap();
    let api = Api::new(
        Arc::new(Cantor::load(data.path(), 0)),
        watch::channel(false).1,
        Duration::from_secs(10),
    );
    for (route, methods) in access::ROUTES {
        let path = route.replace("{name}", "Sunday").replace("{id}", "1");
        for m in *methods {
            let ask = |named: bool| {
                let mut r = Request::builder().method(m).uri(&path);
                if named {
                    r = r.header(CALLER_HEADER, caller(None));
                }
                api.router().oneshot(r.body(Body::empty()).unwrap())
            };
            let nameless = ask(false).await.unwrap();
            assert_eq!(nameless.status(), 400, "{m} {route} without a caller");
            let r = ask(true).await.unwrap();
            assert_ne!(r.status(), 405, "{m} {route}");
            // axum's own `404` says nothing; the desk's have their words.
            let status = r.status();
            let body = axum::body::to_bytes(r.into_body(), 32 << 20).await.unwrap();
            assert!(
                status != 404 || !body.is_empty(),
                "{m} {route}: no such route"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_server_calls_itself() {
    let d = Running::new().await;
    let c = d.client();
    let s = c.status().await.unwrap();
    assert!(!s.running && !s.auto_markers && s.version == 0, "{s:?}");
    assert_eq!(c.stream_view("stream").await.unwrap(), None);
    let off = c.bus_outputs(&["stream".into()]).await.unwrap();
    assert_eq!(off, None);
    let silent = PatchTranseptSoundLevel::default();
    let e = c.stream_level(None, &silent).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Conflict, "off: {e:?}");

    turned_on(&c).await;
    let s = c.status().await.unwrap();
    assert!(s.running && s.auto_markers && s.version > 0, "{s:?}");
    assert!(
        d.ear.told.lock().unwrap().iter().any(|s| s.enabled),
        "the server hears of it"
    );

    // The stream mix strip.
    let mix = c.stream_view("stream").await.unwrap().expect("the strip");
    assert!(!mix.channels.is_empty() && !mix.master_muted);
    let mute = PatchTranseptSoundLevel {
        muted: Some(true),
        ..Default::default()
    };
    c.stream_level(None, &mute).await.unwrap();
    let mix = c.stream_view("stream").await.unwrap().unwrap();
    assert!(mix.master_muted);
    let e = c.stream_level(Some("desk:999"), &mute).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert!(!c.stream_meters().await.unwrap().is_empty());

    // Nothing records: a cue marks nothing, and says nothing.
    let cue = ShowCue {
        presentation: "p".into(),
        title: "Opening song".into(),
        kind: "song".into(),
        item: None,
        section: None,
    };
    c.show_cue(cue, Instant::now()).await.unwrap();
    c.follow_site().await.unwrap();
    c.follow_library().await.unwrap();
    c.look_again().await.unwrap();

    // A restore that left no settings turns it off.
    std::fs::remove_file(d._data.path().join(vesper_desk::SETTINGS_FILE)).unwrap();
    c.reload_restored().await.unwrap();
    assert!(!c.status().await.unwrap().running);
    d.end().await;
}

/// The desk's buses come across as sound, and what was patched for them is freed after.
#[tokio::test(flavor = "multi_thread")]
async fn the_buses_come_across() {
    let d = Running::new().await;
    let c = d.client();
    turned_on(&c).await;
    // (A bus no output of a new desk carries: it is given two.)
    let buses = vec!["stream".to_string(), "matrix:8".to_string()];
    let spare = ["matrix:8".to_string()];
    assert_eq!(c.bus_outputs(&spare).await.unwrap(), None);
    let (blocks, frames, rate) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicU64::new(0)),
    );
    let (b, f, r) = (blocks.clone(), frames.clone(), rate.clone());
    let tap = c
        .tap_buses(&buses, None, move |got, hz| {
            if got.len() == 2 && got.iter().flatten().all(|ch| ch.len() == got[0][0].len()) {
                f.fetch_add(got[0][0].len(), Ordering::Relaxed);
                b.fetch_add(1, Ordering::Relaxed);
                r.store(hz.into(), Ordering::Relaxed);
            }
        })
        .await
        .unwrap();
    assert_eq!(tap.buses, buses);
    let on = c.bus_outputs(&buses).await.unwrap();
    assert_eq!(on.as_ref(), Some(&tap.outputs));
    let until = Instant::now() + Duration::from_secs(10);
    while frames.load(Ordering::Relaxed) < 24_000 {
        assert!(Instant::now() < until, "no sound of the desk's in 10 s");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(blocks.load(Ordering::Relaxed) > 0 && tap.alive());
    assert_eq!(rate.load(Ordering::Relaxed), 48_000);
    tap.release().await.unwrap();
    assert_eq!(
        c.bus_outputs(&spare).await.unwrap(),
        None,
        "the outputs it was given are free again"
    );

    // The desk stops under a tap: it says so.
    let tap = c.tap_buses(&buses, None, |_, _| {}).await.unwrap();
    let off = request("PUT", "/api/v1/cantor", Some(json!({"enabled": false})));
    assert_eq!(answer(&c, off).await.0, 200);
    let until = Instant::now() + Duration::from_secs(10);
    while tap.alive() {
        assert!(Instant::now() < until, "a tap of a stopped desk is over");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let e = c.tap_buses(&buses, None, |_, _| {}).await.err().unwrap();
    assert_eq!(e.code, ErrorCode::Conflict, "{e:?}");
    d.end().await;
}

/// Each bus is itself, not whatever is on the desk's first outputs: Vesper's sound on the
/// stream bus only, a matrix mix of nothing silent beside it, in either order.
#[tokio::test(flavor = "multi_thread")]
async fn each_bus_carries_its_own_sound() {
    let d = Running::new().await;
    let c = d.client();
    turned_on(&c).await;
    let up =
        json!({"commands": [{"cmd": "channel", "body": {"n": 31, "fader": 0.0, "mute": false}}]});
    let (status, body) = answer(&c, request("PATCH", "/api/v1/cantor", Some(up))).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    for buses in [["stream", "matrix:8"], ["matrix:8", "stream"]] {
        let buses = buses.map(str::to_owned);
        let peaks = Arc::new(Mutex::new([0f32; 2]));
        let p = peaks.clone();
        let tap = c.tap_buses(&buses, None, move |got, _| {
            let mut p = p.lock().unwrap();
            for (p, bus) in p.iter_mut().zip(got) {
                *p = bus
                    .iter()
                    .copied()
                    .flatten()
                    .fold(*p, |m, v| m.max(v.abs()));
            }
        });
        let tap = tap.await.unwrap();
        // (The same, taken in the desk's own process: said beside the other when that fails.)
        let here = Arc::new(Mutex::new([0f32; 2]));
        let h = here.clone();
        let _here = d.cantor.tap_buses(&buses, move |got, _| {
            let mut h = h.lock().unwrap();
            for (p, bus) in h.iter_mut().zip(got) {
                *p = bus
                    .iter()
                    .copied()
                    .flatten()
                    .fold(*p, |m, v| m.max(v.abs()));
            }
        });
        let on = buses.iter().position(|b| b == "stream").unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while peaks.lock().unwrap()[on] < 0.1 {
            let now = *peaks.lock().unwrap();
            let here = *here.lock().unwrap();
            assert!(
                Instant::now() < until,
                "{buses:?}: peaks {now:?}, in the desk's process {here:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let now = *peaks.lock().unwrap();
        assert!(now[1 - on] < 0.001, "{buses:?}: peaks {now:?}");
        tap.release().await.unwrap();
    }
    d.end().await;
}

/// An app's socket through the server: its frames, its messages, and its end when its caller
/// may no longer have it.
#[tokio::test(flavor = "multi_thread")]
async fn an_apps_socket_passes_through() {
    use tokio_tungstenite::tungstenite::Message;
    let d = Running::new().await;
    let c = d.client();
    turned_on(&c).await;
    // The server: whoever asks gets this caller's name.
    let to = c.clone();
    let server = Router::new().fallback(move |mut req: Request| {
        let to = to.clone();
        async move {
            req.headers_mut().insert(CALLER_HEADER, caller(Some("s1")));
            to.forward(req).await
        }
    });
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, server).await });

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{at}/api/v1/cantor/meters"))
        .await
        .unwrap();
    ws.send(Message::text(json!({"rta": 1}).to_string()))
        .await
        .unwrap();
    let next = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Message::Binary(b) = ws.next().await.unwrap().unwrap() {
                return b;
            }
        }
    });
    assert!(!next.await.expect("a meters frame").is_empty());
    assert!(c.socket_open("s1").await.unwrap());

    assert!(c.end_socket("s1").await.unwrap());
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Message::Close(f) = ws.next().await.unwrap().unwrap() {
                return f.map(|f| u16::from(f.code));
            }
        }
    });
    assert_eq!(closed.await.unwrap(), Some(CLOSE_UNAUTHORIZED));
    assert!(!c.socket_open("s1").await.unwrap());
    assert!(!c.end_socket("s1").await.unwrap(), "it is over");

    // An open socket doesn't hold up the desk's end.
    let (_ws, _) = tokio_tungstenite::connect_async(format!("ws://{at}/api/v1/cantor/meters"))
        .await
        .unwrap();
    d.end().await;
}

/// A desk that isn't there, or doesn't answer, is said in time and never waited for.
#[tokio::test(flavor = "multi_thread")]
async fn a_desk_that_is_gone_or_hangs_holds_nobody_up() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    let c = Client::new(move || TcpStream::connect(at), HeaderMap::new());
    // Connected (by the system), never answered.
    let t = Instant::now();
    let e = c.status().await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Unavailable);
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    drop(l);
    let t = Instant::now();
    let (status, body) = answer(&c, request("GET", "/api/v1/cantor", None)).await;
    assert_eq!(status, 503, "{}", String::from_utf8_lossy(&body));
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
}
