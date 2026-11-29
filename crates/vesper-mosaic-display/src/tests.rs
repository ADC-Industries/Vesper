//! The box's API, screens and state with fakes: a fake engine and display list for the
//! screens, a fake backend and token checker for the API handlers. Synthetic data only.

use crate::api::{self, Backend, Tokens};
use crate::screens::{Engine, ShowStatus, Showing};
use crate::state::{self, SavedScreen, ScreensFile};
use crate::{App, Identity};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use displays::{Display, FakeDisplays};
use http_body_util::BodyExt;
use model::DisplayMode;
use protocol::mosaic::{MosaicFit, MosaicScreenStatus};
use protocol::mosaic_box::{BoxFeed, BoxInfo, BoxSettings, BoxState};
use protocol::{ApiError, ErrorCode};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::ServiceExt;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "vesper-mosaic-display-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const HD60: DisplayMode = DisplayMode {
    width: 1920,
    height: 1080,
    refresh_mhz: 60000,
};
const HD720: DisplayMode = DisplayMode {
    width: 1280,
    height: 720,
    refresh_mhz: 60000,
};

// ---- a fake engine ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    mode: Option<DisplayMode>,
    feed: Option<String>,
    fit: Option<MosaicFit>,
    running: bool,
    starts: u32,
}

#[derive(Default)]
struct FakeEngine {
    shown: Arc<Mutex<std::collections::HashMap<String, Shown>>>,
    refuse: Mutex<Option<String>>,
}

struct FakeShowing {
    connector: String,
    shown: Arc<Mutex<std::collections::HashMap<String, Shown>>>,
}

impl FakeEngine {
    fn shown(&self, c: &str) -> Shown {
        self.shown
            .lock()
            .unwrap()
            .get(c)
            .cloned()
            .unwrap_or_default()
    }
}

impl Engine for FakeEngine {
    fn start(
        &self,
        d: &Display,
        mode: DisplayMode,
        feed: Option<String>,
        settings: &protocol::mosaic_box::BoxScreenSettings,
    ) -> anyhow::Result<Box<dyn Showing>> {
        if let Some(why) = self.refuse.lock().unwrap().clone() {
            anyhow::bail!(why);
        }
        let mut m = self.shown.lock().unwrap();
        let s = m.entry(d.connector.clone()).or_default();
        s.mode = Some(mode);
        s.feed = feed;
        s.fit = Some(settings.mosaic.fit);
        s.running = true;
        s.starts += 1;
        Ok(Box::new(FakeShowing {
            connector: d.connector.clone(),
            shown: self.shown.clone(),
        }))
    }
}

impl Drop for FakeShowing {
    fn drop(&mut self) {
        if let Some(s) = self.shown.lock().unwrap().get_mut(&self.connector) {
            s.running = false;
        }
    }
}

impl Showing for FakeShowing {
    fn set_feed(&mut self, feed: Option<String>) {
        self.shown
            .lock()
            .unwrap()
            .get_mut(&self.connector)
            .unwrap()
            .feed = feed;
    }
    fn set_settings(&mut self, s: &protocol::mosaic_box::BoxScreenSettings) {
        self.shown
            .lock()
            .unwrap()
            .get_mut(&self.connector)
            .unwrap()
            .fit = Some(s.mosaic.fit);
    }
    fn status(&self) -> ShowStatus {
        let feed = self.shown.lock().unwrap()[&self.connector].feed.clone();
        ShowStatus {
            status: if feed.is_some() {
                MosaicScreenStatus::Showing
            } else {
                MosaicScreenStatus::Idle
            },
            stats: None,
            problem: None,
        }
    }
    fn thumbnail(&self, _width: u32) -> Option<Vec<u8>> {
        Some(vec![0xFF, 0xD8, 0xFF])
    }
}

fn rig(name: &str, displays: Vec<Display>) -> (Arc<FakeDisplays>, Arc<FakeEngine>, PathBuf) {
    let d = temp(name);
    let fake = Arc::new(FakeDisplays::default());
    fake.set(displays);
    (fake, Arc::new(FakeEngine::default()), d)
}

fn screens(
    fake: &Arc<FakeDisplays>,
    engine: &Arc<FakeEngine>,
    dir: &PathBuf,
) -> Arc<crate::screens::Screens> {
    crate::screens::Screens::new(fake.clone(), engine.clone(), dir)
}

// ---- screens ---------------------------------------------------------------------------------

#[test]
fn at_boot_the_saved_feeds_show_without_asking_anyone() {
    let (fake, engine, dir) = rig(
        "boot",
        vec![
            FakeDisplays::display("HDMI-A-1", "Example Monitor", true),
            FakeDisplays::display("HDMI-A-2", "", false),
        ],
    );
    let mut f = ScreensFile::default();
    f.screens.insert(
        "HDMI-A-1".into(),
        SavedScreen {
            number: 1,
            feed: Some("STUDIO (Program)".into()),
            ..Default::default()
        },
    );
    state::save(&dir.join(state::SCREENS_FILE), &f).unwrap();

    let s = screens(&fake, &engine, &dir);
    let shown = engine.shown("HDMI-A-1");
    assert!(shown.running);
    assert_eq!(shown.feed.as_deref(), Some("STUDIO (Program)"));
    assert_eq!(shown.mode, Some(HD60), "the preferred mode");
    let st = s.state();
    assert_eq!(
        st.screens.len(),
        1,
        "an unplugged connector never seen isn't a screen"
    );
    let one = &st.screens[0];
    assert_eq!(
        (one.number, one.name.as_str(), one.connected),
        (1, "Example Monitor", true)
    );
    assert_eq!(one.current_mode, Some(HD60));
    assert_eq!(one.status, MosaicScreenStatus::Showing);
    assert_eq!(one.modes.len(), 3);
}

#[test]
fn hot_plug_keeps_a_screen_and_its_settings() {
    let (fake, engine, dir) = rig(
        "hotplug",
        vec![
            FakeDisplays::display("HDMI-A-1", "Left", true),
            FakeDisplays::display("DP-1", "Right", true),
        ],
    );
    let s = screens(&fake, &engine, &dir);
    let numbers: Vec<(String, u32)> = s
        .state()
        .screens
        .iter()
        .map(|x| (x.connector.clone(), x.number))
        .collect();
    assert_eq!(numbers.len(), 2);
    let dp = numbers.iter().find(|(c, _)| c == "DP-1").unwrap().1;
    s.set_feed(&BoxFeed {
        screen: dp,
        source: Some("CAM (One)".into()),
    })
    .unwrap();
    s.set_settings(&BoxSettings {
        screen: dp,
        fit: Some(MosaicFit::Fill),
        ..Default::default()
    })
    .unwrap();

    // Unplugged: kept, disconnected, stopped.
    fake.set(vec![
        FakeDisplays::display("HDMI-A-1", "Left", true),
        FakeDisplays::display("DP-1", "", false),
    ]);
    assert!(s.refresh());
    assert!(!engine.shown("DP-1").running);
    let st = s.state();
    let gone = st.screens.iter().find(|x| x.connector == "DP-1").unwrap();
    assert!(!gone.connected);
    assert_eq!(gone.number, dp);
    assert_eq!(gone.feed.as_deref(), Some("CAM (One)"));
    assert_eq!(gone.settings.mosaic.fit, MosaicFit::Fill);
    assert_eq!(gone.status, MosaicScreenStatus::Idle);
    assert_eq!(gone.current_mode, None);
    assert!(gone.modes.is_empty());

    // Back: started again with its feed and settings.
    fake.set(vec![
        FakeDisplays::display("HDMI-A-1", "Left", true),
        FakeDisplays::display("DP-1", "Right", true),
    ]);
    assert!(s.refresh());
    let back = engine.shown("DP-1");
    assert!(back.running);
    assert_eq!(back.starts, 2);
    assert_eq!(back.feed.as_deref(), Some("CAM (One)"));
    assert_eq!(back.fit, Some(MosaicFit::Fill));
    assert!(!s.refresh(), "nothing changed");
}

#[test]
fn an_older_snapshot_never_overwrites_a_newer_one() {
    let (fake, engine, dir) = rig(
        "snapshots",
        vec![FakeDisplays::display("HDMI-A-1", "Left", true)],
    );
    let s = screens(&fake, &engine, &dir);
    let path = dir.join(state::SCREENS_FILE);
    let with_feed = |feed: &str| {
        let mut f = state::load(&path);
        f.screens.get_mut("HDMI-A-1").unwrap().feed = Some(feed.into());
        f
    };
    let (newer, older) = (with_feed("CAM (New)"), with_feed("CAM (Old)"));
    // The two saves finish in the wrong order.
    s.save((1001, newer));
    s.save((1000, older));
    assert_eq!(
        state::load(&path).screens["HDMI-A-1"].feed.as_deref(),
        Some("CAM (New)")
    );
}

#[test]
fn feeds_set_at_once_are_all_saved() {
    let (fake, engine, dir) = rig(
        "at-once",
        vec![
            FakeDisplays::display("HDMI-A-1", "Left", true),
            FakeDisplays::display("HDMI-A-2", "Right", true),
        ],
    );
    let s = screens(&fake, &engine, &dir);
    let threads: Vec<_> = (1..=2u32)
        .map(|screen| {
            let s = s.clone();
            std::thread::spawn(move || {
                for i in 0..60 {
                    s.set_feed(&BoxFeed {
                        screen,
                        source: Some(format!("CAM (Screen {screen} take {i})")),
                    })
                    .unwrap();
                    s.set_settings(&BoxSettings {
                        screen,
                        overscan: Some((i % 10) as f32),
                        ..Default::default()
                    })
                    .unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let saved = state::load(&dir.join(state::SCREENS_FILE));
    let st = s.state();
    for one in &st.screens {
        let kept = &saved.screens[&one.connector];
        assert_eq!(kept.number, one.number);
        assert_eq!(kept.feed, one.feed, "the last feed is the one saved");
        assert_eq!(kept.settings, one.settings);
    }
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "screens.json alone: no temporary or damaged file"
    );
}

#[test]
fn feeds_and_settings_are_kept_in_the_state_file() {
    let (fake, engine, dir) = rig(
        "persist",
        vec![FakeDisplays::display("HDMI-A-1", "Lobby", true)],
    );
    let s = screens(&fake, &engine, &dir);
    s.set_feed(&BoxFeed {
        screen: 1,
        source: Some("  STUDIO (Program)  ".into()),
    })
    .unwrap();
    assert_eq!(
        engine.shown("HDMI-A-1").feed.as_deref(),
        Some("STUDIO (Program)")
    );
    s.set_settings(&BoxSettings {
        screen: 1,
        rotation: Some(90),
        overscan: Some(2.5),
        ..Default::default()
    })
    .unwrap();
    // Only the fields sent change.
    s.set_settings(&BoxSettings {
        screen: 1,
        fit: Some(MosaicFit::Stretch),
        ..Default::default()
    })
    .unwrap();
    let saved = state::load(&dir.join(state::SCREENS_FILE));
    let one = &saved.screens["HDMI-A-1"];
    assert_eq!(one.feed.as_deref(), Some("STUDIO (Program)"));
    assert_eq!(one.settings.mosaic.rotation, 90);
    assert_eq!(one.settings.mosaic.overscan, 2.5);
    assert_eq!(one.settings.mosaic.fit, MosaicFit::Stretch);

    // An empty source: no feed.
    s.set_feed(&BoxFeed {
        screen: 1,
        source: Some(" ".into()),
    })
    .unwrap();
    assert_eq!(engine.shown("HDMI-A-1").feed, None);
    assert_eq!(
        state::load(&dir.join(state::SCREENS_FILE)).screens["HDMI-A-1"].feed,
        None
    );
}

#[test]
fn a_new_mode_restarts_the_screen_and_unoffered_ones_are_refused() {
    let (fake, engine, dir) = rig("mode", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let s = screens(&fake, &engine, &dir);
    s.set_settings(&BoxSettings {
        screen: 1,
        mode: Some(Some(HD720)),
        ..Default::default()
    })
    .unwrap();
    let shown = engine.shown("HDMI-A-1");
    assert_eq!(
        (shown.mode, shown.starts, shown.running),
        (Some(HD720), 2, true)
    );
    assert_eq!(s.state().screens[0].current_mode, Some(HD720));

    let e = s
        .set_settings(&BoxSettings {
            screen: 1,
            mode: Some(Some(DisplayMode {
                width: 3840,
                height: 2160,
                refresh_mhz: 60000,
            })),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(
        (e.code, e.field.as_deref()),
        (ErrorCode::BadRequest, Some("mode"))
    );

    // Back to the preferred mode.
    s.set_settings(&BoxSettings {
        screen: 1,
        mode: Some(None),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(engine.shown("HDMI-A-1").mode, Some(HD60));
}

#[test]
fn bad_settings_unknown_screens_and_later_features_are_refused() {
    let (fake, engine, dir) = rig("refuse", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let s = screens(&fake, &engine, &dir);
    let set = |b: BoxSettings| s.set_settings(&b).unwrap_err();
    let e = set(BoxSettings {
        screen: 1,
        rotation: Some(45),
        ..Default::default()
    });
    assert_eq!(e.field.as_deref(), Some("rotation"));
    let e = set(BoxSettings {
        screen: 1,
        overscan: Some(25.0),
        ..Default::default()
    });
    assert_eq!(e.field.as_deref(), Some("overscan"));
    let e = set(BoxSettings {
        screen: 1,
        fallback_after_seconds: Some(4000),
        ..Default::default()
    });
    assert_eq!(e.field.as_deref(), Some("fallbackAfterSeconds"));
    let e = set(BoxSettings {
        screen: 9,
        ..Default::default()
    });
    assert_eq!(e.code, ErrorCode::NotFound);
    let wall: BoxSettings = serde_json::from_value(json!({"screen": 1, "tile": {
        "rows": 2, "columns": 2, "row": 1, "column": 1, "bezelMm": [0.0, 0.0]}}))
    .unwrap();
    assert_eq!(set(wall).code, ErrorCode::NotImplemented);
    // Taking a tile or sound away is fine (nothing to take).
    s.set_settings(
        &serde_json::from_value(json!({"screen": 1, "tile": null, "sound": null})).unwrap(),
    )
    .unwrap();
    let e = s
        .set_feed(&BoxFeed {
            screen: 2,
            source: None,
        })
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
}

#[test]
fn a_screen_that_cannot_start_says_why_and_is_tried_again() {
    let (fake, engine, dir) = rig("fail", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    *engine.refuse.lock().unwrap() = Some("another program holds the display card".into());
    let s = screens(&fake, &engine, &dir);
    let one = &s.state().screens[0];
    assert_eq!(one.status, MosaicScreenStatus::Error);
    assert_eq!(
        one.problem.as_deref(),
        Some("another program holds the display card")
    );
    *engine.refuse.lock().unwrap() = None;
    assert!(!s.refresh(), "not retried while nothing changed");
    fake.set(vec![
        FakeDisplays::display("HDMI-A-1", "", true),
        FakeDisplays::display("DP-1", "", true),
    ]);
    assert!(s.refresh());
    assert!(engine.shown("HDMI-A-1").running);
    assert_eq!(s.state().screens[0].problem, None);
}

#[test]
fn a_screen_that_failed_in_one_mode_is_tried_in_the_next() {
    let (fake, engine, dir) = rig(
        "fail-mode",
        vec![FakeDisplays::display("HDMI-A-1", "", true)],
    );
    let s = screens(&fake, &engine, &dir);
    // The link can't drive the mode the display offers.
    *engine.refuse.lock().unwrap() = Some("cannot set 1280x720 on HDMI-A-1".into());
    s.set_settings(&BoxSettings {
        screen: 1,
        mode: Some(Some(HD720)),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(s.state().screens[0].status, MosaicScreenStatus::Error);
    *engine.refuse.lock().unwrap() = None;
    s.set_settings(&BoxSettings {
        screen: 1,
        mode: Some(Some(HD60)),
        ..Default::default()
    })
    .unwrap();
    let shown = engine.shown("HDMI-A-1");
    assert_eq!((shown.mode, shown.running), (Some(HD60), true));
    let one = &s.state().screens[0];
    assert_eq!(
        (one.status, one.problem.as_deref()),
        (MosaicScreenStatus::Idle, None)
    );
}

#[test]
fn a_screen_that_failed_is_tried_again_after_a_while() {
    let (fake, engine, dir) = rig(
        "fail-retry",
        vec![FakeDisplays::display("HDMI-A-1", "", true)],
    );
    *engine.refuse.lock().unwrap() = Some("another program holds the display card".into());
    let s = screens(&fake, &engine, &dir);
    s.set_retry_failed(Duration::from_millis(50));
    *engine.refuse.lock().unwrap() = None;
    assert!(!engine.shown("HDMI-A-1").running);
    std::thread::sleep(Duration::from_millis(80));
    assert!(s.refresh(), "tried again: the card is free now");
    assert!(engine.shown("HDMI-A-1").running);
    assert_eq!(s.state().screens[0].problem, None);
}

// ---- the box -------------------------------------------------------------------------------------

struct FakeIdentity(Option<&'static str>);

impl Identity for FakeIdentity {
    fn fingerprint(&self) -> Option<String> {
        self.0.map(str::to_owned)
    }
    fn site_address(&self) -> Option<String> {
        self.0.map(|_| "192.0.2.40".to_string())
    }
    fn warning(&self) -> Option<String> {
        self.0.is_none().then(|| "not in a site yet".to_string())
    }
}

#[test]
fn the_box_says_what_it_is() {
    let (fake, engine, dir) = rig("app", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let app = App {
        screens: screens(&fake, &engine, &dir),
        identity: Arc::new(FakeIdentity(Some("fp-0123"))),
        machine: "machine-a".into(),
        problem: None,
    };
    let info = app.info();
    assert_eq!(info.product, "vesper-mosaic-display");
    assert_eq!(info.api, 1);
    assert!(
        info.capabilities.is_empty(),
        "walls, sync, audio… come later"
    );
    assert_eq!(info.fingerprint.as_deref(), Some("fp-0123"));
    assert_eq!(info.machine, "machine-a");
    let st = app.state();
    assert_eq!(st.site_address.as_deref(), Some("192.0.2.40"));
    assert_eq!(st.displays.as_deref(), Some("fake"));
    assert_eq!(st.warning, None);

    let lonely = App {
        identity: Arc::new(FakeIdentity(None)),
        problem: Some("no GPU renderer".into()),
        ..app
    };
    assert_eq!(lonely.info().fingerprint, None);
    assert_eq!(
        lonely.state().warning.as_deref(),
        Some("no GPU renderer; not in a site yet")
    );
}

#[test]
fn the_machine_id_comes_from_the_launcher_else_its_own() {
    let dir = temp("machine");
    let launcher = dir.join("launcher-machine-id");
    assert_eq!(crate::machine_id(Some(" given "), &launcher, &dir), "given");
    let own = crate::machine_id(None, &launcher, &dir);
    assert!(!own.is_empty());
    assert_eq!(crate::machine_id(None, &launcher, &dir), own, "kept");
    std::fs::write(&launcher, "launcher-id\n").unwrap();
    assert_eq!(crate::machine_id(None, &launcher, &dir), "launcher-id");
}

// ---- the API with a fake backend and token checker -------------------------------------------------

#[derive(Default)]
struct FakeBackend {
    feeds: Mutex<Vec<BoxFeed>>,
    settings: Mutex<Vec<BoxSettings>>,
    joins: Mutex<Vec<api::JoinRequest>>,
}

impl Backend for FakeBackend {
    fn info(&self) -> BoxInfo {
        BoxInfo {
            product: "vesper-mosaic-display".into(),
            version: "0.0.0".into(),
            api: 1,
            capabilities: vec![],
            fingerprint: Some("fp-test".into()),
            machine: "machine-test".into(),
        }
    }
    fn state(&self) -> BoxState {
        BoxState {
            site_address: Some("192.0.2.7".into()),
            ..Default::default()
        }
    }
    fn set_feed(&self, f: &BoxFeed) -> Result<(), ApiError> {
        if f.screen != 1 {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                "this box has no screen 2",
            ));
        }
        self.feeds.lock().unwrap().push(f.clone());
        Ok(())
    }
    fn set_settings(&self, s: &BoxSettings) -> Result<(), ApiError> {
        self.settings.lock().unwrap().push(s.clone());
        Ok(())
    }
    fn thumbnail(&self, screen: u32, width: u32) -> Result<Vec<u8>, ApiError> {
        match screen {
            1 => Ok(format!("jpeg {width}").into_bytes()),
            _ => Err(ApiError::new(ErrorCode::NotFound, "no such screen")),
        }
    }
    fn join(&self, req: &api::JoinRequest) -> Result<api::JoinState, ApiError> {
        if crate::node::normalize_code(&req.code).is_none() {
            return Err(ApiError::new(ErrorCode::BadRequest, "six digits"));
        }
        if req.code == "000000" {
            return Err(ApiError::new(ErrorCode::Conflict, "already in a site"));
        }
        self.joins.lock().unwrap().push(req.clone());
        self.join_state()
    }
    fn join_state(&self) -> Result<api::JoinState, ApiError> {
        Ok(api::JoinState {
            state: if self.joins.lock().unwrap().is_empty() {
                "none".into()
            } else {
                "code_accepted".into()
            },
            server: Some("192.0.2.1:5960".into()),
            ..Default::default()
        })
    }
}

struct FakeTokens;

impl Tokens for FakeTokens {
    fn check(&self, token: &str) -> Result<(), String> {
        match token {
            "good" => Ok(()),
            "other-box" => Err("the token is for another machine".into()),
            _ => Err("the token isn't signed by this site".into()),
        }
    }
}

async fn call(
    router: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Option<String>, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let ctype = res
        .headers()
        .get("content-type")
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, ctype, bytes)
}

fn json_of(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap()
}

fn net() -> (axum::Router, Arc<FakeBackend>) {
    let b = Arc::new(FakeBackend::default());
    (api::network_router(b.clone(), Arc::new(FakeTokens)), b)
}

#[tokio::test]
async fn network_calls_need_a_token_this_box_takes() {
    let (r, _) = net();
    let (s, _, b) = call(&r, "GET", "/api/v1/box", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(&b)["code"], "unauthorized");
    let (s, _, b) = call(&r, "GET", "/api/v1/state", Some("other-box"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(&b)["message"], "the token is for another machine");
    // Even an unknown path asks for the token first (nothing is told without one).
    let (s, _, _) = call(&r, "GET", "/api/v1/nothing", Some("forged"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let (s, _, b) = call(&r, "GET", "/api/v1/box", Some("good"), None).await;
    assert_eq!(s, StatusCode::OK);
    let info = json_of(&b);
    assert_eq!(info["product"], "vesper-mosaic-display");
    assert_eq!(info["fingerprint"], "fp-test");
    let (s, _, b) = call(&r, "GET", "/api/v1/state", Some("good"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["siteAddress"], "192.0.2.7");
}

#[test]
fn bearer_tokens_are_read_from_the_header() {
    let mut h = axum::http::HeaderMap::new();
    assert_eq!(api::bearer(&h), None);
    h.insert("authorization", "Bearer idn1.abc".parse().unwrap());
    assert_eq!(api::bearer(&h), Some("idn1.abc"));
    h.insert("authorization", "bearer  idn1.abc ".parse().unwrap());
    assert_eq!(api::bearer(&h), Some("idn1.abc"));
    h.insert("authorization", "Basic dXNlcjpwdw==".parse().unwrap());
    assert_eq!(api::bearer(&h), None);
}

#[tokio::test]
async fn feeds_and_settings_reach_the_box() {
    let (r, b) = net();
    let (s, _, body) = call(
        &r,
        "POST",
        "/api/v1/feed",
        Some("good"),
        Some(json!({"screen": 1, "source": "STUDIO (Program)"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        json_of(&body)["siteAddress"],
        "192.0.2.7",
        "answers the state"
    );
    assert_eq!(
        b.feeds.lock().unwrap()[0].source.as_deref(),
        Some("STUDIO (Program)")
    );
    let (s, _, body) = call(
        &r,
        "POST",
        "/api/v1/feed",
        Some("good"),
        Some(json!({"screen": 2, "source": null})),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(json_of(&body)["code"], "notFound");

    let (s, _, _) = call(
        &r,
        "POST",
        "/api/v1/settings",
        Some("good"),
        Some(json!({"screen": 1, "rotation": 180})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let got = b.settings.lock().unwrap()[0].clone();
    assert_eq!((got.rotation, got.fit, got.mode), (Some(180), None, None));

    let (s, _, body) = call(
        &r,
        "POST",
        "/api/v1/settings",
        Some("good"),
        Some(json!({"screen": "one"})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(json_of(&body)["code"], "badRequest");
}

#[tokio::test]
async fn thumbnails_are_jpegs() {
    let (r, _) = net();
    let (s, ctype, body) = call(
        &r,
        "GET",
        "/api/v1/thumbnail?screen=1&width=200",
        Some("good"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(ctype.as_deref(), Some("image/jpeg"));
    assert_eq!(body, b"jpeg 200");
    let (_, _, body) = call(&r, "GET", "/api/v1/thumbnail?screen=1", Some("good"), None).await;
    assert_eq!(body, b"jpeg 320", "the default width");
    let (_, _, body) = call(
        &r,
        "GET",
        "/api/v1/thumbnail?screen=1&width=99999",
        Some("good"),
        None,
    )
    .await;
    assert_eq!(body, b"jpeg 1920", "at most this wide");
    let (s, _, _) = call(&r, "GET", "/api/v1/thumbnail", Some("good"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = call(&r, "GET", "/api/v1/thumbnail?screen=3", Some("good"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn later_features_answer_501_with_a_sentence() {
    let (r, _) = net();
    for (m, p) in [
        ("POST", "/api/v1/identify"),
        ("POST", "/api/v1/test_pattern"),
        ("POST", "/api/v1/power"),
        ("GET", "/api/v1/media"),
        ("PUT", "/api/v1/media/logo.png"),
        ("DELETE", "/api/v1/media/logo.png"),
        ("GET", "/api/v1/diagnostics"),
    ] {
        let (s, _, body) = call(&r, m, p, Some("good"), Some(json!({}))).await;
        assert_eq!(s, StatusCode::NOT_IMPLEMENTED, "{m} {p}");
        let e = json_of(&body);
        assert_eq!(e["code"], "notImplemented");
        assert!(
            e["message"]
                .as_str()
                .unwrap()
                .contains("not in this version")
        );
    }
    let (s, _, _) = call(&r, "GET", "/api/v1/nothing", Some("good"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn loopback_reads_without_a_token_and_changes_nothing() {
    let b = Arc::new(FakeBackend::default());
    let r = api::loopback_router(b.clone(), "s3cret".into());
    let (s, _, body) = call(&r, "GET", "/api/v1/box", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&body)["machine"], "machine-test");
    let (s, _, _) = call(&r, "GET", "/api/v1/state", None, None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, body) = call(
        &r,
        "POST",
        "/api/v1/feed",
        None,
        Some(json!({"screen": 1, "source": "X (Y)"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(json_of(&body)["code"], "forbidden");
    assert!(b.feeds.lock().unwrap().is_empty());
    let (s, _, _) = call(
        &r,
        "POST",
        "/api/v1/settings",
        None,
        Some(json!({"screen": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

// ---- join and leave over a fake IDN Node -----------------------------------------------------

mod join {
    use crate::node::{Timing, exit, join_with, leave_with};
    use idn_open_protocol::node::clock::ClockInfo;
    use idn_open_protocol::trust::Enrollment;
    use idn_open_protocol::web::TokenCheck;
    use std::cell::RefCell;
    use std::io;
    use std::net::{IpAddr, Ipv4Addr};
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;
    use vesper_idn_host::{
        Backend, HostedNode, Hosting, MachineNode, Options, PlaceKind, SiteInfo, SiteStatus,
    };

    /// The fake Node's script and what it was asked.
    #[derive(Default)]
    struct Script {
        /// The membership, first to last after the code went; the last one repeats.
        states: Vec<SiteStatus>,
        /// The site's address the box has before the join.
        server: Option<String>,
        /// Sites site search finds.
        found: Vec<SiteInfo>,
        /// The Node refuses the code with this.
        refuse: Option<String>,
        /// The membership before the code went (an earlier attempt's answer).
        before: Option<SiteStatus>,
        joined: bool,
        calls: Vec<String>,
    }

    type Shared = Rc<RefCell<Script>>;

    struct FakeNode(Shared);

    fn st(state: &str) -> SiteStatus {
        SiteStatus {
            state: state.into(),
            ..Default::default()
        }
    }

    impl HostedNode for FakeNode {
        fn endpoint(&self) -> &str {
            "box.sock"
        }
        fn clock(&self) -> ClockInfo {
            ClockInfo::from_element(&idn_open_protocol::xml::Element::new("clock"))
        }
        fn site_address(&self) -> Option<IpAddr> {
            None
        }
        fn site_status(&self) -> SiteStatus {
            let mut s = self.0.borrow_mut();
            let server = s.server.clone();
            let mut now = if let Some(b) = s.before.clone().filter(|_| !s.joined) {
                b
            } else if !s.joined {
                st(if server.is_some() {
                    "code_needed"
                } else {
                    "none"
                })
            } else if s.states.len() > 1 {
                s.states.remove(0)
            } else {
                s.states.first().cloned().unwrap_or_else(|| st("none"))
            };
            now.server = now.server.or(server);
            now
        }
        fn enrollment(&self) -> Option<Arc<Enrollment>> {
            None
        }
        fn token_check(&self, engine: &str) -> Arc<TokenCheck> {
            TokenCheck::new(engine, || None)
        }
        fn set_site(&self, server: Option<&str>) -> io::Result<()> {
            let mut s = self.0.borrow_mut();
            s.calls.push(format!("set_site {}", server.unwrap_or("-")));
            s.server = server.map(str::to_owned);
            Ok(())
        }
        fn join_with_code(&self, code: &str) -> Result<(), String> {
            let mut s = self.0.borrow_mut();
            s.calls.push(format!("join {code}"));
            if let Some(e) = s.refuse.clone() {
                return Err(e);
            }
            s.joined = true;
            Ok(())
        }
        fn leave_site(&self) -> Result<(), String> {
            self.0.borrow_mut().calls.push("leave".into());
            Ok(())
        }
        fn sites_found(&self) -> Vec<SiteInfo> {
            self.0.borrow().found.clone()
        }
        fn search_sites(&self) {
            self.0.borrow_mut().calls.push("search".into());
        }
        fn stop(self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The machine: hosts the fake Node, or (`client`) another Node runs.
    struct Machine {
        script: Shared,
        client: bool,
    }

    impl Backend for Machine {
        type Handle = FakeNode;
        fn node_off(&self) -> bool {
            false
        }
        fn running_node(&self) -> Option<String> {
            self.client.then(|| "/run/idn-node/node.sock".into())
        }
        fn start(&self, _place: PlaceKind, _state: &Path) -> io::Result<FakeNode> {
            Ok(FakeNode(self.script.clone()))
        }
        fn already_running(&self, _e: &io::Error) -> bool {
            false
        }
    }

    fn node(script: Script) -> (MachineNode<Machine>, Shared) {
        let script = Rc::new(RefCell::new(script));
        let m = Machine {
            script: script.clone(),
            client: false,
        };
        (MachineNode::open_with(m, Options::new("box")), script)
    }

    fn fast() -> Timing {
        Timing {
            wait: Duration::from_millis(300),
            search: Duration::from_millis(50),
            poll: Duration::from_millis(5),
            grace: Duration::from_millis(100),
        }
    }

    fn site(name: &str, last: u8) -> SiteInfo {
        SiteInfo {
            name: name.into(),
            addr: Ipv4Addr::new(192, 0, 2, last),
            port: 5960,
            ca: "ca".into(),
        }
    }

    fn calls(s: &Shared) -> Vec<String> {
        s.borrow().calls.clone()
    }

    #[test]
    fn joins_the_site_the_box_has() {
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5960".into()),
            states: vec![st("pending"), st("code_accepted"), st("enrolled")],
            ..Default::default()
        });
        let said = join_with(&n, "482 913", None, fast()).unwrap();
        assert!(said.contains("joined the site at 192.0.2.1:5960"), "{said}");
        // Its address kept (no restart of the membership), no search.
        assert_eq!(calls(&s), ["join 482913"]);
    }

    #[test]
    fn site_given_on_the_command_line_is_set_first() {
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5960".into()),
            states: vec![st("enrolled")],
            ..Default::default()
        });
        join_with(&n, "482913", Some("192.0.2.7"), fast()).unwrap();
        assert_eq!(calls(&s), ["set_site 192.0.2.7", "join 482913"]);
    }

    #[test]
    fn the_one_site_found_is_joined_several_need_site() {
        let (n, s) = node(Script {
            found: vec![site("chapel", 4)],
            states: vec![st("enrolled")],
            ..Default::default()
        });
        join_with(&n, "482913", None, fast()).unwrap();
        assert_eq!(
            calls(&s),
            ["search", "set_site 192.0.2.4:5960", "join 482913"]
        );

        let (n, s) = node(Script {
            found: vec![site("chapel", 4), site("hall", 5)],
            ..Default::default()
        });
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert_eq!(e.code, exit::USAGE);
        assert!(
            e.message.contains("--site") && e.message.contains("hall at 192.0.2.5:5960"),
            "{e}"
        );
        assert_eq!(calls(&s), ["search"], "no code sent");

        let (n, _) = node(Script::default());
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert_eq!(e.code, exit::NOT_HERE);
        assert!(e.message.contains("no site found"), "{e}");
    }

    #[test]
    fn the_sites_answers_end_with_their_exit_codes() {
        let answer = |state: SiteStatus| {
            let (n, _) = node(Script {
                server: Some("192.0.2.1".into()),
                states: vec![st("pending"), state],
                ..Default::default()
            });
            join_with(&n, "482913", None, fast()).unwrap_err()
        };
        let e = answer(SiteStatus {
            code_left: Some(2),
            ..st("wrong_code")
        });
        assert_eq!(e.code, exit::REFUSED);
        assert!(e.message.contains("wrong (2 tries left)"), "{e}");
        let e = answer(st("code_expired"));
        assert_eq!(e.code, exit::REFUSED);
        assert!(e.message.contains("expired"), "{e}");
        let e = answer(st("denied"));
        assert_eq!(e.code, exit::REFUSED);
        let e = answer(SiteStatus {
            error: Some("the site's authority is unreachable".into()),
            ..st("error")
        });
        assert!(e.message.contains("unreachable"), "{e}");
        // Accepted, the approval still to come: waiting.
        let e = answer(st("code_accepted"));
        assert_eq!(e.code, exit::WAITING);
        assert!(e.message.contains("approve"), "{e}");
        // A code still needed after the grace: not taken.
        let e = answer(st("code_needed"));
        assert_eq!(e.code, exit::REFUSED);
        assert!(e.message.contains("asks for a join code"), "{e}");
        // Nothing: no answer.
        let e = answer(st("pending"));
        assert_eq!(e.code, exit::NO_ANSWER);
        assert!(e.message.contains("pending"), "{e}");
    }

    /// An earlier attempt's answer still showing right after a new code went is not this
    /// code's answer (R10 B1-2).
    #[test]
    fn an_earlier_attempts_answer_is_not_this_codes() {
        let wrong = |left| SiteStatus {
            code_left: Some(left),
            ..st("wrong_code")
        };
        for earlier in [wrong(2), st("code_expired"), st("denied")] {
            let (n, _) = node(Script {
                server: Some("192.0.2.1".into()),
                before: Some(earlier.clone()),
                states: vec![earlier.clone(), earlier.clone(), st("enrolled")],
                ..Default::default()
            });
            let said = join_with(&n, "482913", None, fast());
            assert!(said.is_ok(), "{earlier:?}: {said:?}");
        }
        // A new answer (fewer tries left) is this code's at once.
        let (n, _) = node(Script {
            server: Some("192.0.2.1".into()),
            before: Some(wrong(2)),
            states: vec![wrong(1), st("enrolled")],
            ..Default::default()
        });
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert!(e.message.contains("1 tries left"), "{e}");
        // The same answer still there after the grace is the site's.
        let (n, _) = node(Script {
            server: Some("192.0.2.1".into()),
            before: Some(st("code_expired")),
            states: vec![st("code_expired")],
            ..Default::default()
        });
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert!(e.message.contains("expired"), "{e}");
    }

    #[test]
    fn the_nodes_refusal_and_an_enrolled_box() {
        let (n, _) = node(Script {
            server: Some("192.0.2.1".into()),
            refuse: Some("already in a site (leave it first)".into()),
            ..Default::default()
        });
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert_eq!(e.code, exit::REFUSED);
        assert!(e.message.contains("leave it first"), "{e}");

        let (n, s) = node(Script {
            server: Some("192.0.2.1".into()),
            joined: true,
            states: vec![st("enrolled")],
            ..Default::default()
        });
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert_eq!(e.code, exit::REFUSED);
        assert!(e.message.contains("leave first"), "{e}");
        assert!(calls(&s).is_empty());
        assert_eq!(leave_with(&n).unwrap(), "left the site");
        assert_eq!(calls(&s), ["leave"]);
    }

    #[test]
    fn a_box_not_in_a_site_has_nothing_to_leave() {
        let (n, s) = node(Script::default());
        assert_eq!(leave_with(&n).unwrap(), "this box isn't in a site");
        assert!(calls(&s).is_empty());
    }

    #[test]
    fn a_client_of_another_node_cant_join_or_leave() {
        let script: Shared = Rc::default();
        let m = Machine {
            script: script.clone(),
            client: true,
        };
        let n = MachineNode::open_with(m, Options::new("box"));
        let e = join_with(&n, "482913", None, fast()).unwrap_err();
        assert_eq!(e.code, exit::NOT_HERE);
        assert!(
            e.message.contains("another program") && e.message.contains("no IDN Node to join with"),
            "{e}"
        );
        let e = leave_with(&n).unwrap_err();
        assert_eq!(e.code, exit::NOT_HERE);
        assert!(e.message.contains("systemctl stop"), "{e}");
        assert!(calls(&script).is_empty());
        // The running service as another Node's client: a distinct answer, not one to try
        // again (R10 B3-4); the Launcher retries only "no IDN Node to join with".
        let e = crate::node::service_join(&n, "482913", None, &fast()).unwrap_err();
        assert_eq!(e.code, exit::OTHER_NODE);
        assert_eq!(e.to_api().code, protocol::ErrorCode::OtherIdnNode);
        assert_eq!(protocol::ErrorCode::OtherIdnNode.http_status(), 409);
        assert!(
            e.message.contains("another program") && !e.message.contains("no IDN Node to join"),
            "{e}"
        );
        // A bad code is still bad input first.
        let e = crate::node::service_join(&n, "1", None, &fast()).unwrap_err();
        assert_eq!(e.code, exit::USAGE);
        assert!(calls(&script).is_empty());

        // Hosting off and no Node: none to join with.
        let mut o = Options::new("box");
        o.hosting = Hosting::ClientOnly;
        let n = MachineNode::open_with(
            Machine {
                script,
                client: false,
            },
            o,
        );
        assert_eq!(
            join_with(&n, "482913", None, fast()).unwrap_err().code,
            exit::NOT_HERE
        );
    }
}

// ---- the loopback join endpoint ----------------------------------------------------------------

mod loopback_join {
    use super::*;
    use crate::loopback;
    use crate::node::exit;

    async fn join_call(
        router: &axum::Router,
        method: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri("/api/v1/join");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    const LOCAL: (&str, &str) = ("host", "127.0.0.1:5558");
    const SECRET: (&str, &str) = ("x-vesper-box-secret", "s3cret");

    #[tokio::test]
    async fn the_service_takes_a_code_from_this_machine_only() {
        let b = Arc::new(FakeBackend::default());
        let r = api::loopback_router(b.clone(), SECRET.1.into());
        let (s, v) = join_call(&r, "GET", &[LOCAL, SECRET], None).await;
        assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("none")));

        // A request naming another host (a web page pointed at this port) or from a browser.
        for headers in [
            vec![("host", "evil.example:5558"), SECRET],
            vec![LOCAL, SECRET, ("origin", "http://evil.example")],
            vec![SECRET],
            // Another local user: without the secret, or a guess (R10 R2-4).
            vec![LOCAL],
            vec![LOCAL, ("x-vesper-box-secret", "s3cre")],
            vec![LOCAL, ("x-vesper-box-secret", "")],
        ] {
            let (s, _) = join_call(&r, "POST", &headers, Some(json!({"code": "482913"}))).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{headers:?}");
            let (s, _) = join_call(&r, "GET", &headers, None).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{headers:?}");
        }
        assert!(b.joins.lock().unwrap().is_empty());

        // Bad input: refused with 400.
        let (s, _) = join_call(&r, "POST", &[LOCAL, SECRET], Some(json!({"code": "12345"}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        let (s, _) = join_call(&r, "POST", &[LOCAL, SECRET], Some(json!({"cod": "482913"}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        // The Node's refusal: 409.
        let (s, v) = join_call(
            &r,
            "POST",
            &[LOCAL, SECRET],
            Some(json!({"code": "000000"})),
        )
        .await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(v["message"], "already in a site");

        // Taken: the membership after it, with localhost and [::1] as well.
        for host in ["localhost:5558", "[::1]:5558"] {
            let (s, v) = join_call(
                &r,
                "POST",
                &[("host", host), SECRET],
                Some(json!({"code": "482 913", "site": "192.0.2.1"})),
            )
            .await;
            assert_eq!(s, StatusCode::OK, "{host}: {v}");
            assert_eq!(v["state"], "code_accepted");
            assert_eq!(v["server"], "192.0.2.1:5960");
        }
        let joins = b.joins.lock().unwrap().clone();
        assert_eq!(joins[0].site.as_deref(), Some("192.0.2.1"));
        // The code never shows in a debug print (logs).
        assert!(!format!("{:?}", joins[0]).contains("482"));
    }

    #[tokio::test]
    async fn the_network_port_has_no_join() {
        let (r, b) = net();
        let (s, _) = join_call(&r, "POST", &[LOCAL], Some(json!({"code": "482913"}))).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, _) = join_call(
            &r,
            "POST",
            &[LOCAL, ("authorization", "Bearer good")],
            Some(json!({"code": "482913"})),
        )
        .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        assert!(b.joins.lock().unwrap().is_empty());
    }

    #[test]
    fn a_service_without_a_node_of_its_own_says_so() {
        let (fake, engine, dir) = rig("join-nonode", vec![]);
        let app = App {
            screens: screens(&fake, &engine, &dir),
            identity: Arc::new(FakeIdentity(None)),
            machine: "m".into(),
            problem: None,
        };
        let e = app.join_state().unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable);
        assert!(e.message.contains("doesn't host"), "{}", e.message);
        let e = app
            .join(&api::JoinRequest {
                code: "482913".into(),
                site: None,
            })
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable);
    }

    #[test]
    fn the_cli_reads_the_services_answers() {
        let http = |status: &str, body: &str| {
            format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\r\n{body}")
                .into_bytes()
        };
        let st = loopback::parse(&http(
            "200 OK",
            r#"{"state":"wrong_code","codeLeft":3,"server":"192.0.2.1"}"#,
        ))
        .unwrap();
        assert_eq!(st.state, "wrong_code");
        assert_eq!(st.code_left, Some(3));
        let err = |status: &str| {
            loopback::parse(&http(status, r#"{"code":"conflict","message":"said why"}"#))
                .unwrap_err()
        };
        assert_eq!(err("400 Bad Request").code, exit::USAGE);
        let e = err("409 Conflict");
        assert_eq!((e.code, e.message.as_str()), (exit::REFUSED, "said why"));
        assert_eq!(err("503 Service Unavailable").code, exit::NOT_HERE);
        let e = loopback::parse(&http(
            "409 Conflict",
            r#"{"code":"otherIdnNode","message":"another program"}"#,
        ))
        .unwrap_err();
        assert_eq!(
            (e.code, e.message.as_str()),
            (exit::OTHER_NODE, "another program")
        );
        assert_eq!(err("404 Not Found").code, exit::NOT_HERE);
        assert_eq!(err("403 Forbidden").code, exit::FAILED);
        assert_eq!(loopback::parse(b"garbage").unwrap_err().code, exit::FAILED);
    }

    /// Joining through a running service: the CLI hands the code over and follows `GET join`
    /// (a real loopback listener with the API and a fake backend).
    #[test]
    fn join_goes_to_the_running_service() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let b = Arc::new(FakeBackend::default());
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        // The service's secret, written at its start, read by the CLI from the state folder.
        let state = temp("join-secret");
        let secret = crate::loopback_secret(&state).unwrap();
        let router = api::loopback_router(b.clone(), secret);
        rt.spawn(async move { axum::serve(listener, router).await });
        // Without it (another local user): refused, nothing joined.
        let e = crate::node::join(
            "482913",
            None,
            std::path::Path::new("/nonexistent"),
            vesper_idn_host::Hosting::ClientOnly,
            port,
            std::time::Duration::from_millis(300),
        )
        .unwrap_err();
        assert!(e.message.contains("can't read"), "{e}");
        assert!(b.joins.lock().unwrap().is_empty());
        let e = crate::node::join(
            "482913",
            None,
            &state,
            vesper_idn_host::Hosting::ClientOnly,
            port,
            std::time::Duration::from_millis(300),
        )
        .unwrap_err();
        // The fake site took the code and waits for approval.
        assert_eq!(e.code, exit::WAITING, "{e}");
        assert_eq!(b.joins.lock().unwrap().len(), 1);
    }
}

// ---- serving with limits --------------------------------------------------------------------

mod serving {
    use crate::serve::{self, Limits};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    /// A plain port answering `GET /` with `ok`, served with `limits`.
    async fn port(limits: Limits) -> (std::net::SocketAddr, tokio::sync::watch::Sender<bool>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = axum::Router::new()
            .route("/", axum::routing::get(|| async { "ok" }))
            // As a valid site token does (api::require_token).
            .route(
                "/trust",
                axum::routing::get(
                    |axum::Extension(t): axum::Extension<serve::Trust>| async move {
                        t.grant();
                        "trusted"
                    },
                ),
            );
        let (tx, rx) = tokio::sync::watch::channel(false);
        tokio::spawn(serve::serve(
            listener,
            |tcp| std::future::ready(Ok(tcp)),
            router,
            limits,
            rx,
        ));
        (addr, tx)
    }

    /// Reads until the peer closes; `None`: still open after `within`.
    async fn closed_within(tcp: &mut TcpStream, within: Duration) -> Option<Vec<u8>> {
        let mut got = Vec::new();
        tokio::time::timeout(within, async {
            let mut buf = [0u8; 1024];
            loop {
                match tcp.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                }
            }
        })
        .await
        .ok()
        .map(|()| got)
    }

    const GET: &[u8] = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";

    #[tokio::test]
    async fn a_connection_that_sends_no_request_is_closed() {
        let (addr, _stop) = port(Limits {
            connections: 4,
            per_peer: 4,
            handshake: Duration::from_secs(1),
            header_read: Duration::from_millis(300),
            idle: Duration::from_secs(60),
        })
        .await;
        let mut quiet = TcpStream::connect(addr).await.unwrap();
        assert!(
            closed_within(&mut quiet, Duration::from_secs(5))
                .await
                .is_some(),
            "closed after the header-read limit"
        );
        // Trickled headers too.
        let mut slow = TcpStream::connect(addr).await.unwrap();
        slow.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        assert!(
            closed_within(&mut slow, Duration::from_secs(5))
                .await
                .is_some()
        );
    }

    #[tokio::test]
    async fn an_idle_connection_is_closed_after_its_answer() {
        let (addr, _stop) = port(Limits {
            connections: 4,
            per_peer: 4,
            handshake: Duration::from_secs(1),
            header_read: Duration::from_secs(30),
            idle: Duration::from_millis(300),
        })
        .await;
        let mut tcp = TcpStream::connect(addr).await.unwrap();
        tcp.write_all(GET).await.unwrap();
        let got = closed_within(&mut tcp, Duration::from_secs(5))
            .await
            .expect("closed once idle");
        let text = String::from_utf8_lossy(&got);
        assert!(
            text.starts_with("HTTP/1.1 200") && text.ends_with("ok"),
            "{text}"
        );
    }

    /// A connection from `ip` (another loopback address stands for another host).
    async fn from(ip: [u8; 4], addr: std::net::SocketAddr) -> TcpStream {
        let sock = tokio::net::TcpSocket::new_v4().unwrap();
        sock.bind((std::net::Ipv4Addr::from(ip), 0).into()).unwrap();
        sock.connect(addr).await.unwrap()
    }

    /// Sends `req` and reads one answer.
    async fn ask(tcp: &mut TcpStream, req: &[u8]) -> Option<String> {
        tcp.write_all(req).await.ok()?;
        let mut buf = [0u8; 512];
        let n = tokio::time::timeout(Duration::from_secs(5), tcp.read(&mut buf))
            .await
            .ok()?
            .ok()?;
        (n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned())
    }

    const TRUST: &[u8] = b"GET /trust HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";

    /// One address can't take every place (R10 B3-2).
    #[tokio::test]
    async fn one_address_has_a_cap_of_its_own() {
        let (addr, _stop) = port(Limits {
            connections: 8,
            per_peer: 2,
            handshake: Duration::from_secs(1),
            header_read: Duration::from_secs(30),
            idle: Duration::from_secs(60),
        })
        .await;
        let _a = from([127, 0, 0, 1], addr).await;
        let _b = from([127, 0, 0, 1], addr).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut third = from([127, 0, 0, 1], addr).await;
        assert!(
            closed_within(&mut third, Duration::from_secs(2))
                .await
                .is_some(),
            "a third from the same address is closed"
        );
        let mut other = from([127, 0, 0, 2], addr).await;
        let got = ask(&mut other, GET)
            .await
            .expect("another address is served");
        assert!(got.starts_with("HTTP/1.1 200"), "{got}");
    }

    /// A full port closes its oldest connection that showed no token for a new one, so idle
    /// junk can't lock the site's server out; a trusted one is never closed (R10 B3-2).
    #[tokio::test]
    async fn a_full_port_makes_room_but_never_by_closing_a_trusted_connection() {
        let (addr, _stop) = port(Limits {
            connections: 2,
            per_peer: 2,
            handshake: Duration::from_secs(1),
            header_read: Duration::from_secs(30),
            idle: Duration::from_secs(60),
        })
        .await;
        let mut idle1 = from([127, 0, 0, 3], addr).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _idle2 = from([127, 0, 0, 4], addr).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The server's new connection gets in and shows its token.
        let mut server = from([127, 0, 0, 5], addr).await;
        let got = ask(&mut server, TRUST).await.expect("served at once");
        assert!(got.contains("trusted"), "{got}");
        assert!(
            closed_within(&mut idle1, Duration::from_secs(2))
                .await
                .is_some(),
            "the oldest untrusted one made room"
        );
        // A second trusted one takes the other idle one's place.
        let mut server2 = from([127, 0, 0, 6], addr).await;
        assert!(ask(&mut server2, TRUST).await.is_some());
        tokio::time::sleep(Duration::from_millis(100)).await;
        // Every place trusted: a newcomer is closed, the trusted ones go on.
        let mut junk = from([127, 0, 0, 7], addr).await;
        assert!(
            closed_within(&mut junk, Duration::from_secs(2))
                .await
                .is_some(),
            "no room: closed"
        );
        let got = ask(&mut server, GET)
            .await
            .expect("the trusted one still answers");
        assert!(got.contains("ok"), "{got}");
    }
}
