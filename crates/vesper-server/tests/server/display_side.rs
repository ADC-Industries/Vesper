//! Control and the display talk over a connection only: a video that opens slowly holds up
//! nothing else, a lost document or a lost connection is made good, and what is asked of a
//! player that isn't open yet happens when it is. Synthetic media only (system `ffmpeg` CLI).

use crate::audio::video;
use crate::common::*;
use model::Playback;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use vesper_server::RunningServer;
use vesper_server::display::In;
use vesper_server::wire::{FromDisplay, Meters, Show, ToDisplay};

/// (Of the song without a background: one would take a video's place.)
fn slide(fx: &Fixture, i: usize) -> Value {
    json!({"type": "triggerSlide", "presentation": fx.second.id.0.to_string(), "index": i})
}

fn nth(fx: &Fixture, i: usize) -> model::SlideId {
    fx.second.slides().nth(i).unwrap().id
}

/// The slide on the screens (as the display has it).
fn on_screen(server: &RunningServer) -> Option<model::SlideId> {
    server.display.state().slide.map(|s| s.slide)
}

/// Waits (up to 10 s) for `pred`.
async fn until(what: &str, mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !pred() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A video whose file doesn't answer (a pipe nobody writes to) is being opened meanwhile.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_video_that_opens_slowly_holds_up_no_other_command() {
    let fx = fixture("display-slow");
    let slow = crate::audio::add_asset(&fx, "slow", "mp4", model::MediaKind::Video);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let media = server.shared.data().content.media_dir.clone();
    std::fs::create_dir_all(&media).unwrap();
    let pipe = media.join("slow.mp4");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    // (Control finds it at its next look at the files.)
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let mut a = Client::connect(addr, "").await;
    let body = json!({"type": "triggerMedia", "asset": slow.id.0.to_string()});
    let trigger =
        tokio::spawn(async move { http(addr, "POST", "/api/v1/commands", &[], Some(body)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!trigger.is_finished(), "the video opened");
    for i in [0, 1, 0, 1] {
        let t0 = Instant::now();
        a.ok(slide(&fx, i)).await;
        let took = t0.elapsed();
        assert!(took < Duration::from_millis(1000), "{took:?}");
        assert_eq!(on_screen(&server), Some(nth(&fx, i)));
    }
    let t0 = Instant::now();
    a.ok(json!({"type": "clearLayer", "layer": "slide"})).await;
    assert!(t0.elapsed() < Duration::from_millis(1000));
    assert!(!trigger.is_finished(), "the video opened");

    // The pipe ends: the video can't be played, and whoever asked for it hears so.
    drop(std::fs::OpenOptions::new().write(true).open(&pipe).unwrap());
    let r = tokio::time::timeout(Duration::from_secs(20), trigger).await;
    let r = r.expect("the trigger is answered").unwrap();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    server.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// The display is told of a document it was never sent: it refuses, gets everything again, and
/// goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_document_brings_all_of_them_again() {
    let fx = fixture("display-refuse");
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    a.ok(slide(&fx, 0)).await;
    let (data, mut state) = server.display.now();
    let mut unknown = state.slide.unwrap();
    unknown.presentation = model::PresentationId::new();
    state.slide = Some(unknown);
    let mut other = fx.second.clone();
    other.id = state.slide.as_ref().unwrap().presentation;
    let mut docs = (*data).clone();
    let change = vesper_server::data::ContentChange {
        presentations: vec![(other.id, Some(std::sync::Arc::new(other)))],
        ..Default::default()
    };
    docs.content = std::sync::Arc::new(docs.content.with_change(&change));
    let bundle =
        vesper_server::bundle::Builder::default().build(&docs, &state, &Default::default());
    let seq = u64::MAX;
    let bad = ToDisplay::Show(Box::new(Show { seq, bundle }));
    server.display.inbox.send(In::Told(bad)).unwrap();
    // The one on the screens stays; the next commands are done as ever.
    for i in [1, 0] {
        a.ok(slide(&fx, i)).await;
        assert_eq!(on_screen(&server), Some(nth(&fx, i)));
    }
    wait_frame(&server, 0, "the slide's text", |img| {
        count(img, 0, H, [255, 255, 255], 20) > 50
    })
    .await;
    server.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// What can't be read ends the connection; the next one starts over, with what is live and
/// what plays unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_connection_is_made_again_and_the_show_goes_on() {
    let fx = fixture("display-again");
    let clip = video(&fx, "clip", 20.0, &[1.0], Playback::default());
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    a.ok(json!({"type": "triggerMedia", "asset": clip.id.0.to_string()}))
        .await;
    a.ok(slide(&fx, 0)).await;
    let play = server.shared.state().media.and_then(|m| m.play).unwrap();
    let player = server.display.video(play).unwrap();
    let screens = server.display.screens();

    for i in [1, 0] {
        // (No number in JSON.)
        server.display.tell(FromDisplay::Meters(Meters {
            levels: vec![f64::NAN],
            ..Meters::default()
        }));
        // Commands while it is away are answered, and on the screens once it is back.
        a.ok(slide(&fx, i)).await;
        let want = Some(nth(&fx, i));
        until("the slide is on", || on_screen(&server) == want).await;
        assert!(server.shared.display.has_screen(fx.audience.id));
    }
    let now = server.display.video(play).expect("the video still plays");
    assert!(std::sync::Arc::ptr_eq(&now, &player), "not opened again");
    let same = server.display.screens();
    assert!(
        std::sync::Arc::ptr_eq(&same[0], &screens[0]),
        "the screens weren't touched"
    );
    // Transport commands and questions work as before.
    a.ok(json!({"type": "mediaPause"})).await;
    a.wait_state("paused", |_, s| s["transport"]["state"] == "paused")
        .await;
    let r = http(server.addr, "GET", "/api/v1/server/stats", &[], None).await;
    assert_eq!(r.status, 200);
    server.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A pause sent right behind the trigger, before the player is open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pause_before_the_player_is_open_counts() {
    let fx = fixture("display-pause");
    let clip = video(&fx, "clip", 20.0, &[1.0], Playback::default());
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut a = Client::connect(addr, "").await;
    let post = |body: Value| http(addr, "POST", "/api/v1/commands", &[], Some(body));
    let trigger = json!({"type": "triggerMedia", "asset": clip.id.0.to_string()});
    let pause = async {
        tokio::time::sleep(Duration::from_millis(3)).await;
        post(json!({"type": "mediaPause"})).await
    };
    let (t, p) = tokio::join!(post(trigger), pause);
    assert_eq!(t.status, 200, "{}", String::from_utf8_lossy(&t.body));
    assert_eq!(p.status, 200, "{}", String::from_utf8_lossy(&p.body));
    a.wait_state("paused", |_, s| s["transport"]["state"] == "paused")
        .await;
    server.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&fx.dir);
}
