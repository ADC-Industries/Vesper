//! Network video on a site: a screen's IDN output goes to a display that joined the
//! site (which takes nothing else), and a source of the site is received; what was opened before
//! the machine's Node was there goes over to the site by itself. Sources announced on the local
//! network only (NDI cameras) are still found by name.

use super::*;
use idn_open_protocol::api::{Output, OutputConfig, Publisher, PublisherConfig, VideoFrame};
use idn_open_protocol::color::AlphaMode;
use idn_open_protocol::input::{ConnectionState, Input, InputConfig, InputEvent};
use idn_open_protocol::secure::SecureConfig;
use output::idn_live::LiveEvent;
use output::{Frame, FrameRate, FrameSink, IdnSenderConfig, IdnSink, LiveInput, LiveInputConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use vesper_idn_host::MachineNode;
use vesper_server::mosaic::node::host_options;

/// Waits for a picture: whether by the trust of a site, or why there is none.
fn picture(name: &str, secure: Option<SecureConfig>) -> Result<bool, String> {
    let mut cfg = InputConfig::new(name);
    cfg.secure = secure;
    let input = Input::open(cfg).unwrap();
    let (end, mut why) = (Instant::now() + Duration::from_secs(20), String::new());
    while Instant::now() < end {
        match input.recv(Duration::from_millis(200)) {
            Some(InputEvent::Video(_)) => return Ok(input.stats().site_trust),
            Some(InputEvent::State(ConnectionState::Lost(w))) => why = w,
            _ => {}
        }
    }
    Err(why)
}

/// As [`picture`], as a screen receives live video, for `secs`.
fn live_picture(source: String, secs: u64) -> Result<(), String> {
    let input = LiveInput::open(&LiveInputConfig {
        source,
        ..Default::default()
    })
    .unwrap();
    let (end, mut why) = (Instant::now() + Duration::from_secs(secs), String::new());
    while Instant::now() < end {
        match input.next(Duration::from_millis(200)) {
            Some(LiveEvent::Picture(_)) => return Ok(()),
            Some(LiveEvent::Lost(w)) => why = w,
            _ => {}
        }
    }
    Err(why)
}

/// Runs `each` every 33 ms on a thread of its own until dropped.
struct Runs(Arc<AtomicBool>, Option<std::thread::JoinHandle<()>>);

impl Runs {
    fn start(mut each: impl FnMut() + Send + 'static) -> Runs {
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        let t = std::thread::spawn(move || {
            while !ends.load(Ordering::Relaxed) {
                each();
                std::thread::sleep(Duration::from_millis(33));
            }
        });
        Runs(stop, Some(t))
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn screens_and_live_video_carry_the_sites_identity() {
    let fx = fixture("site-video");
    let id = std::process::id();

    // Before the server is there, as a program that starts before the machine's Node: a source
    // and a receiver without a site.
    let mut early = IdnSink::new(IdnSenderConfig::new(format!("EARLY {id}"))).unwrap();
    let early_name = early.full_name().to_string();
    let px = vec![200u8; 64 * 36 * 4];
    let _early = Runs::start(move || {
        let _ = early.send(&Frame {
            pixels: &px,
            width: 64,
            height: 36,
            frame_rate: FrameRate::FPS30,
            alpha: output::AlphaMode::Opaque,
            timecode: idn_open_protocol::api::timestamp_now(),
        });
    });
    let plain = early_name.clone();
    let got = tokio::task::spawn_blocking(move || picture(&plain, None));
    assert_eq!(got.await.unwrap(), Ok(false), "without a site");

    // A site's server with the machine's Node, named otherwise than the machine.
    let mut opts = host_options(fx.dir.clone(), vesper_idn_host::Hosting::Host);
    let endpoint = std::env::temp_dir().join(format!("vesper-site-video-{id}.sock"));
    opts.endpoint = Some(endpoint.to_string_lossy().into_owned());
    opts.link_api = None;
    let node = tokio::task::spawn_blocking(move || Arc::new(MachineNode::open(opts)))
        .await
        .unwrap();
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_nodes: Some(Arc::new(vesper_server::mosaic::IdnNodes::hosting(
            node.clone(),
        ))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let name = format!("SCREEN {id}");
    let r = http(
        addr,
        "POST",
        "/api/v1/outputs",
        &[],
        Some(json!({
            "screen": fx.audience.id,
            "transport": {"type": "idn", "sourceName": name},
        })),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));

    // A display joins the site by code.
    let ds = get_json(addr, "/api/v1/site").await["discoveryPort"]
        .as_u64()
        .unwrap() as u16;
    let r = call(addr, "POST", "/api/v1/site/join-code", None, None).await;
    let code = ok(&r, 201, "code");
    let lobby = machine(&fx, ds, "LOBBY-TV");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    until(&lobby, "joins", |s| {
        matches!(s, TrustState::Enrolled { .. })
    })
    .await;
    let trusted = SecureConfig::with_site(lobby.clone());
    let n = node.clone();
    tokio::task::spawn_blocking(move || {
        let end = Instant::now() + Duration::from_secs(40);
        while !(output::idn::node_is_up()
            && n.enrollment()
                .is_some_and(|e| matches!(e.state(), TrustState::Enrolled { .. })))
        {
            assert!(Instant::now() < end, "the machine's Node is in the site");
            std::thread::sleep(Duration::from_millis(50));
        }
    })
    .await
    .unwrap();

    // The screen's output and the source from before, by the names they always had.
    let screen = early_name.replace("EARLY", "SCREEN");
    for name in [screen, early_name] {
        let (s, n) = (trusted.clone(), name.clone());
        let got = tokio::task::spawn_blocking(move || picture(&n, Some(s))).await;
        assert_eq!(got.unwrap(), Ok(true), "{name}: to the joined display");
    }

    // A camera of the site that lets nobody else in: received.
    let publisher = Publisher::new(PublisherConfig {
        secure: Some(SecureConfig {
            require: true,
            ..trusted
        }),
        listing: false,
        ..Default::default()
    })
    .unwrap();
    let camera = Output::new(&publisher, OutputConfig::new(&format!("CAM {id}"))).unwrap();
    let at = format!("127.0.0.1:{}", camera.port());
    let px: Arc<[u8]> = vec![90u8; 64 * 36 * 4].into();
    let _camera = Runs::start(move || {
        let _ = camera.send(VideoFrame::rgba(64, 36, px.clone(), AlphaMode::Opaque));
    });
    let live = tokio::task::spawn_blocking(move || live_picture(at, 20));
    assert_eq!(live.await.unwrap(), Ok(()), "a source of the site");

    // One that is only on the local network, not on the site's Discovery Server, is found too
    // (this one is an IDN device outside the site, and so refused; an NDI camera isn't).
    let publisher = Publisher::new(PublisherConfig {
        listing: false,
        ..Default::default()
    })
    .unwrap();
    let outside = Output::new(&publisher, OutputConfig::new(&format!("OUTSIDE {id}"))).unwrap();
    let name = outside.name().to_string();
    let live = tokio::task::spawn_blocking(move || live_picture(name, 8));
    let why = live.await.unwrap().expect_err("outside the site");
    assert!(
        why.contains("found on the local network")
            && why.contains("only with the site's certificates"),
        "found, and refused: {why}"
    );
    drop(outside);

    server.shutdown().await.unwrap();
    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
}
