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
use protocol::mosaic_box::{BoxCapability, BoxFeed, BoxInfo, BoxSettings, BoxState};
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
    /// The identify label's lines, as last given.
    identify: Option<Vec<String>>,
    /// A test pattern is up (until when).
    pattern: Option<Option<std::time::Instant>>,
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
            sync: None,
        }
    }
    fn thumbnail(&self, _width: u32) -> Option<Vec<u8>> {
        Some(vec![0xFF, 0xD8, 0xFF])
    }
    fn identify(&mut self, lines: Vec<String>, _until: std::time::Instant) {
        self.shown
            .lock()
            .unwrap()
            .get_mut(&self.connector)
            .unwrap()
            .identify = Some(lines);
    }
    fn set_test_pattern(&mut self, on: bool, until: Option<std::time::Instant>) {
        self.shown
            .lock()
            .unwrap()
            .get_mut(&self.connector)
            .unwrap()
            .pattern = on.then_some(until);
    }
    fn test_pattern_up(&self) -> bool {
        self.shown.lock().unwrap()[&self.connector]
            .pattern
            .is_some()
    }
}

fn rig(name: &str, displays: Vec<Display>) -> (Arc<FakeDisplays>, Arc<FakeEngine>, PathBuf) {
    let d = temp(name);
    let fake = Arc::new(FakeDisplays::default());
    fake.set(displays);
    (fake, Arc::new(FakeEngine::default()), d)
}

fn no_cec(fake: &Arc<FakeDisplays>) -> Arc<crate::power::Power> {
    crate::power::Power::new(fake.clone(), Arc::new(crate::power::NoCec))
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
    // A wall tile outside its grid is refused; one inside is kept.
    let wall: BoxSettings = serde_json::from_value(json!({"screen": 1, "tile": {
        "rows": 2, "columns": 2, "row": 2, "column": 1, "bezelMm": [0.0, 0.0]}}))
    .unwrap();
    assert_eq!(set(wall).field.as_deref(), Some("tile"));
    let wall: BoxSettings = serde_json::from_value(json!({"screen": 1, "tile": {
        "rows": 2, "columns": 2, "row": 1, "column": 1, "bezelMm": [0.0, 0.0],
        "group": "wall:Front"}}))
    .unwrap();
    s.set_settings(&wall).unwrap();
    assert_eq!(
        s.state().screens[0]
            .settings
            .mosaic
            .tile
            .as_ref()
            .map(|t| t.column),
        Some(1)
    );
    // Taking a tile or sound away is fine.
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

/// Diagnostics whose IDN checks give a synthetic report at once (none run on the network).
fn no_idn_diag() -> Arc<crate::diag::Diag> {
    Arc::new(crate::diag::Diag::new(Arc::new(|| {
        protocol::IdnDoctorReport::not_run("synthetic", "not run in tests")
    })))
}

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
    fn sites(&self) -> (Vec<protocol::IdnSite>, Option<protocol::IdnSiteNotice>) {
        if self.0.is_none() {
            return (Vec::new(), None);
        }
        (
            vec![
                protocol::IdnSite {
                    name: "Main Campus".into(),
                    active: true,
                    found: true,
                    joined: true,
                    ..Default::default()
                },
                protocol::IdnSite {
                    name: "Chapel".into(),
                    joined: true,
                    ..Default::default()
                },
            ],
            Some(protocol::IdnSiteNotice {
                kind: protocol::IdnSiteNoticeKind::Switched,
                site: Some("Main Campus".into()),
                from: Some("Chapel".into()),
                auto: true,
                at: 1_800_000_000,
                ..Default::default()
            }),
        )
    }
}

/// A Node whose link join waits until released, then is refused.
#[derive(Default)]
struct SlowJoin {
    release: std::sync::atomic::AtomicBool,
    joins: Mutex<Vec<String>>,
}

impl Identity for SlowJoin {
    fn fingerprint(&self) -> Option<String> {
        Some("fp-0123".into())
    }
    fn site_address(&self) -> Option<String> {
        None
    }
    fn warning(&self) -> Option<String> {
        None
    }
    fn enrol_link(&self, token: &str) -> Result<protocol::mosaic_box::BoxLinkState, String> {
        self.joins.lock().unwrap().push(token.to_string());
        while !self.release.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("the site refused the token".into())
    }
}

/// `POST link` answers at once while the join runs in the background (it may take longer than
/// the site's server waits); a token that comes meanwhile isn't used; a failed join is told
/// by the link's state afterwards.
#[test]
fn the_link_join_runs_in_the_background_one_at_a_time() {
    let (fake, engine, dir) = rig(
        "link-join",
        vec![FakeDisplays::display("HDMI-A-1", "", true)],
    );
    let node = Arc::new(SlowJoin::default());
    let app = App {
        link_join: Default::default(),
        screens: screens(&fake, &engine, &dir),
        identity: node.clone(),
        machine: "machine-a".into(),
        problem: None,
        media: crate::media_store::MediaStore::new(&dir),
        diag: no_idn_diag(),
        power: no_cec(&fake),
        slideshows: None,
    };
    let tok = |t: &str| protocol::mosaic_box::BoxLink { token: t.into() };
    let st = app.link(&tok("IDNJ1-first")).unwrap();
    assert!(st.joining && !st.enrolled, "{st:?}");
    let st = app.link(&tok("IDNJ1-second")).unwrap();
    assert!(st.joining, "a join still runs: {st:?}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while node.joins.lock().unwrap().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the join didn't start"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    node.release
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let st = loop {
        let st = app.link_state().unwrap();
        if !st.joining {
            break st;
        }
        assert!(std::time::Instant::now() < deadline, "the join didn't end");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert_eq!(
        *node.joins.lock().unwrap(),
        ["IDNJ1-first"],
        "one join at a time"
    );
    assert!(!st.enrolled);
    assert_eq!(st.error.as_deref(), Some("the site refused the token"));
}

/// `GET state` lists the sites the box's IDN Node remembers and its latest switch (the server
/// shows it in Oriel; the Launcher's This PC reads it on loopback).
#[test]
fn the_box_state_lists_its_remembered_sites() {
    let (fake, engine, dir) = rig("sites", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let app = App {
        link_join: Default::default(),
        screens: screens(&fake, &engine, &dir),
        identity: Arc::new(FakeIdentity(Some("fp-0123"))),
        machine: "machine-a".into(),
        problem: None,
        media: crate::media_store::MediaStore::new(&dir),
        diag: no_idn_diag(),
        power: no_cec(&fake),
        slideshows: None,
    };
    let st = serde_json::to_value(app.state()).unwrap();
    assert_eq!(st["sites"][0]["name"], "Main Campus", "{st}");
    assert_eq!(st["sites"][0]["active"], true);
    assert_eq!(st["sites"][1]["active"], false);
    assert_eq!(st["siteNotice"]["kind"], "switched");
    assert_eq!(st["siteNotice"]["auto"], true);
    let lonely = App {
        link_join: Default::default(),
        identity: Arc::new(FakeIdentity(None)),
        ..app
    };
    let st = serde_json::to_value(lonely.state()).unwrap();
    assert!(
        st.get("sites").is_none() && st.get("siteNotice").is_none(),
        "{st}"
    );
}

#[test]
fn the_box_says_what_it_is() {
    let (fake, engine, dir) = rig("app", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let app = App {
        link_join: Default::default(),
        screens: screens(&fake, &engine, &dir),
        identity: Arc::new(FakeIdentity(Some("fp-0123"))),
        machine: "machine-a".into(),
        problem: None,
        media: crate::media_store::MediaStore::new(&dir),
        diag: no_idn_diag(),
        power: no_cec(&fake),
        slideshows: None,
    };
    let info = app.info();
    assert_eq!(info.product, "vesper-mosaic-display");
    assert_eq!(info.api, 1);
    assert_eq!(
        info.capabilities,
        vec![
            BoxCapability::Walls,
            BoxCapability::Sync,
            BoxCapability::Media,
            BoxCapability::Audio,
            BoxCapability::Power,
            BoxCapability::Tv,
            BoxCapability::TvVolume,
        ],
        "the slideshow comes later; CEC only with a CEC device"
    );
    assert_eq!(info.fingerprint.as_deref(), Some("fp-0123"));
    assert_eq!(info.machine, "machine-a");
    let st = app.state();
    assert_eq!(st.site_address.as_deref(), Some("192.0.2.40"));
    assert_eq!(st.displays.as_deref(), Some("fake"));
    assert_eq!(st.warning, None);

    let lonely = App {
        link_join: Default::default(),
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
    links: Mutex<Vec<String>>,
}

impl Backend for FakeBackend {
    fn link(
        &self,
        req: &protocol::mosaic_box::BoxLink,
    ) -> Result<protocol::mosaic_box::BoxLinkState, ApiError> {
        self.links.lock().unwrap().push(req.token.clone());
        Ok(protocol::mosaic_box::BoxLinkState {
            joining: true,
            ..Default::default()
        })
    }
    fn link_state(&self) -> Result<protocol::mosaic_box::BoxLinkState, ApiError> {
        Ok(protocol::mosaic_box::BoxLinkState {
            enrolled: true,
            connected: true,
            ..Default::default()
        })
    }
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
        // `135790`: a remembered site took the box back, the code unused.
        Ok(api::JoinState {
            switched_to: (req.code == "135790").then(|| "Chapel".into()),
            ..self.join_state()?
        })
    }
    fn join_state(&self) -> Result<api::JoinState, ApiError> {
        let joins = self.joins.lock().unwrap();
        Ok(api::JoinState {
            state: match joins.last() {
                None => "none".into(),
                Some(j) if j.code == "135790" => "enrolled".into(),
                Some(_) => "code_accepted".into(),
            },
            server: Some("192.0.2.1:5960".into()),
            ..Default::default()
        })
    }
    fn sound_devices(&self) -> Result<protocol::MosaicSoundDevices, ApiError> {
        let card = |id: &str, name: &str, default: bool| protocol::MosaicSoundDevice {
            id: id.into(),
            name: name.into(),
            channels: Some(2),
            default,
        };
        Ok(protocol::MosaicSoundDevices {
            devices: vec![
                card("hw:CARD=HDMI,DEV=3", "Example HDMI (device 3)", true),
                card("hw:CARD=HDMI,DEV=7", "Example HDMI (device 7)", false),
            ],
        })
    }
}

/// `GET sound/devices`: the box's sound cards, on loopback without a token and over the
/// network with one (none without); a backend without sound answers 501.
#[tokio::test]
async fn the_box_lists_its_sound_cards() {
    let (r, b) = net();
    let (s, _, _) = call(&r, "GET", "/api/v1/sound/devices", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, body) = call(&r, "GET", "/api/v1/sound/devices", Some("good"), None).await;
    assert_eq!(s, StatusCode::OK);
    let v = json_of(&body);
    assert_eq!(
        v,
        json!({"devices": [
            {"id": "hw:CARD=HDMI,DEV=3", "name": "Example HDMI (device 3)", "channels": 2,
             "default": true},
            {"id": "hw:CARD=HDMI,DEV=7", "name": "Example HDMI (device 7)", "channels": 2},
        ]})
    );
    let lo = api::loopback_router(b, "s3cret".into());
    let (s, _, body) = call(&lo, "GET", "/api/v1/sound/devices", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&body), v);

    struct Silent;
    impl Backend for Silent {
        fn info(&self) -> BoxInfo {
            FakeBackend::default().info()
        }
        fn state(&self) -> BoxState {
            BoxState::default()
        }
        fn set_feed(&self, _: &BoxFeed) -> Result<(), ApiError> {
            Ok(())
        }
        fn set_settings(&self, _: &BoxSettings) -> Result<(), ApiError> {
            Ok(())
        }
        fn thumbnail(&self, _: u32, _: u32) -> Result<Vec<u8>, ApiError> {
            Ok(vec![])
        }
    }
    let lo = api::loopback_router(Arc::new(Silent), "s3cret".into());
    let (s, _, _) = call(&lo, "GET", "/api/v1/sound/devices", None, None).await;
    assert_eq!(s, StatusCode::NOT_IMPLEMENTED);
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

/// L3b: the site's server hands the box's Node a link token over HTTPS with a site token
/// (`POST link`); never on loopback, never without a token.
#[tokio::test]
async fn a_link_token_reaches_the_nodes_join_over_https_only() {
    let (r, b) = net();
    let body = json!({"token": "IDNJ1-example"});
    let (s, _, _) = call(&r, "POST", "/api/v1/link", None, Some(body.clone())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, out) = call(&r, "POST", "/api/v1/link", Some("good"), Some(body.clone())).await;
    assert_eq!(
        s,
        StatusCode::ACCEPTED,
        "answered at once, the join in the background"
    );
    assert_eq!(
        json_of(&out),
        json!({"enrolled": false, "connected": false, "joining": true})
    );
    assert_eq!(*b.links.lock().unwrap(), ["IDNJ1-example"]);
    let (s, _, _) = call(&r, "GET", "/api/v1/link", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, out) = call(&r, "GET", "/api/v1/link", Some("good"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&out), json!({"enrolled": true, "connected": true}));
    let (s, _, _) = call(&r, "POST", "/api/v1/link", Some("good"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a body without a token");

    let lo = api::loopback_router(b.clone(), "s3cret".into());
    let (s, _, _) = call(&lo, "POST", "/api/v1/link", None, Some(body)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "the loopback port is read-only");
    assert_eq!(b.links.lock().unwrap().len(), 1);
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
async fn a_backend_without_a_feature_answers_501_with_a_sentence() {
    let (r, _) = net();
    // Every call exists now; a backend that doesn't do one (this fake has no power) answers
    // 501 with a sentence.
    for (m, p, body) in [("POST", "/api/v1/power", json!({"on": false}))] {
        let (s, _, body) = call(&r, m, p, Some("good"), Some(body)).await;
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
    use crate::node::{Timing, exit, forget_with, join_with, leave_with};
    use idn_open_protocol::node::clock::ClockInfo;
    use idn_open_protocol::trust::Enrollment;
    use idn_web::TokenCheck;
    use std::cell::RefCell;
    use std::io;
    use std::net::{IpAddr, Ipv4Addr};
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;
    use vesper_idn_host::{
        Backend, HostedNode, Hosting, MachineNode, Notice, Options, PlaceKind, RememberedSite,
        SiteInfo, SiteStatus,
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
        /// The sites the Node remembers.
        remembered: Vec<RememberedSite>,
        /// The membership after a switch, until a code goes (first to last; the last one
        /// repeats); empty: as `states`.
        after_switch: Vec<SiteStatus>,
        switched: bool,
        coded: bool,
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
            let mut now = if s.switched && !s.coded && !s.after_switch.is_empty() {
                if s.after_switch.len() > 1 {
                    s.after_switch.remove(0)
                } else {
                    s.after_switch[0].clone()
                }
            } else if let Some(b) = s.before.clone().filter(|_| !s.joined) {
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
            TokenCheck::builder(engine).keys(|| None).build()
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
            s.coded = true;
            Ok(())
        }
        fn leave_site(&self) -> Result<(), String> {
            self.0.borrow_mut().calls.push("leave".into());
            Ok(())
        }
        fn set_own_site_manager(&self, _sm: Option<(&std::path::Path, &str)>) {
            // A display box runs no Site Manager of its own.
            self.0.borrow_mut().calls.push("own_site_manager".into());
        }
        fn sites_found(&self) -> Vec<SiteInfo> {
            self.0.borrow().found.clone()
        }
        fn search_sites(&self) {
            self.0.borrow_mut().calls.push("search".into());
        }
        fn sites(&self) -> Vec<RememberedSite> {
            self.0.borrow().remembered.clone()
        }
        fn switch_site(&self, which: &str) -> Result<(), String> {
            let mut s = self.0.borrow_mut();
            s.calls.push(format!("switch {which}"));
            s.switched = true;
            let mut to = None;
            for r in &mut s.remembered {
                r.active = r.slot == which;
                if r.active {
                    to = Some(r.server.clone());
                }
            }
            // The membership is the switched-to site's now.
            if to.is_some() {
                s.server = to;
            }
            Ok(())
        }
        fn forget_site(&self, which: &str) -> Result<(), String> {
            let mut s = self.0.borrow_mut();
            s.calls.push(format!("forget {which}"));
            if let Some(e) = s.refuse.clone() {
                return Err(e);
            }
            s.remembered.retain(|r| r.slot != which);
            Ok(())
        }
        fn notices_since(&self, _seq: u64) -> (Vec<Notice>, u64) {
            (Vec::new(), 0)
        }
        fn stop(self) -> io::Result<()> {
            Ok(())
        }
    }

    fn remembered(slot: &str, name: &str, server: &str, active: bool) -> RememberedSite {
        RememberedSite {
            slot: slot.into(),
            id: "00112233aabbccdd".into(),
            name: name.into(),
            server: server.into(),
            last_address: None,
            active,
            found: true,
            locked: false,
            revoked: false,
            joined: true,
            last_active: 0,
            via: vesper_idn_host::SiteVia::Lan,
            link: None,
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
            switch: Duration::from_millis(100),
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
        assert_eq!(calls(&s), ["set_site 192.0.2.7:5959", "join 482913"]);
    }

    /// `--site` is the site server's host alone: a site's discovery server is always on IDN's
    /// port, so a port given is refused (plainly, before anything is sent).
    #[test]
    fn site_with_a_port_is_refused() {
        for given in [
            "192.0.2.7:5960",
            "192.0.2.7:5959",
            "chapel.example:80",
            "[2001:db8::7]:5959",
        ] {
            let (n, s) = node(Script {
                states: vec![st("enrolled")],
                ..Default::default()
            });
            let e = join_with(&n, "482913", Some(given), fast()).unwrap_err();
            assert_eq!(e.code, exit::USAGE, "{given}");
            assert!(
                e.message.contains("--site") && e.message.contains("without a port"),
                "{given}: {e}"
            );
            assert!(calls(&s).is_empty(), "{given}: nothing sent");
        }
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
        assert!(
            e.message.contains("in the site at 192.0.2.1 already") && e.message.contains("--site"),
            "{e}"
        );
        // The same site given by its host: the same answer, nothing sent.
        let e = join_with(&n, "482913", Some("192.0.2.1"), fast()).unwrap_err();
        assert_eq!(e.code, exit::REFUSED, "{e}");
        assert!(calls(&s).is_empty());
        assert_eq!(leave_with(&n).unwrap(), "left the site");
        assert_eq!(calls(&s), ["leave"]);
    }

    /// In a site, a code for another (`--site`) joins that one too: the one the box was in
    /// stays remembered by the Node, nothing is left or forgotten.
    #[test]
    fn joining_another_site_keeps_the_one_it_was_in() {
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5959".into()),
            joined: true,
            states: vec![st("enrolled")],
            ..Default::default()
        });
        let said = join_with(&n, "482913", Some("192.0.2.7"), fast()).unwrap();
        assert!(
            said.contains("joined the site at 192.0.2.7:5959")
                && said.contains("192.0.2.1:5959 stays remembered"),
            "{said}"
        );
        assert_eq!(calls(&s), ["set_site 192.0.2.7:5959", "join 482913"]);
    }

    /// A site the box remembers is switched back to by its slot, without sending the code.
    #[test]
    fn a_remembered_site_is_switched_back_to_without_a_code() {
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5959".into()),
            joined: true,
            states: vec![st("enrolled")],
            remembered: vec![
                remembered("site-1", "Main Campus", "192.0.2.1:5959", true),
                remembered("site-2", "Chapel", "chapel.example:5959", false),
            ],
            ..Default::default()
        });
        let said = join_with(&n, "482913", Some("Chapel.example"), fast()).unwrap();
        assert!(
            said.starts_with("switched to Chapel at Chapel.example:5959"),
            "{said}"
        );
        assert_eq!(calls(&s), ["switch site-2"]);
        // A revoked one isn't switched to: the code is used.
        let mut gone = remembered("site-3", "Old Hall", "192.0.2.30:5959", false);
        gone.revoked = true;
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5959".into()),
            joined: true,
            states: vec![st("enrolled")],
            remembered: vec![gone],
            ..Default::default()
        });
        join_with(&n, "482913", Some("192.0.2.30"), fast()).unwrap();
        assert_eq!(calls(&s), ["set_site 192.0.2.30:5959", "join 482913"]);
    }

    /// A remembered site that refuses the box after the switch (it removed the box while
    /// another site was active, unseen by the box) gets the code after all; one that doesn't
    /// answer in time is said so, not "switched" (R12 B2-1).
    #[test]
    fn a_remembered_site_that_refuses_the_box_gets_the_code() {
        let sites = || {
            vec![
                remembered("site-1", "Main Campus", "192.0.2.1:5959", true),
                remembered("site-2", "Chapel", "chapel.example:5959", false),
            ]
        };
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5959".into()),
            joined: true,
            states: vec![st("enrolled")],
            remembered: sites(),
            after_switch: vec![st("pending"), st("revoked")],
            ..Default::default()
        });
        let said = join_with(&n, "482913", Some("chapel.example"), fast()).unwrap();
        assert!(
            said.contains("joined the site at chapel.example:5959")
                && said.contains("192.0.2.1:5959 stays remembered"),
            "{said}"
        );
        assert_eq!(
            calls(&s),
            [
                "switch site-2",
                "set_site chapel.example:5959",
                "join 482913"
            ]
        );
        // No answer from it within the time: the box is there now, no code sent.
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5959".into()),
            joined: true,
            states: vec![st("enrolled")],
            remembered: sites(),
            after_switch: vec![st("pending")],
            ..Default::default()
        });
        let e = join_with(&n, "482913", Some("chapel.example"), fast()).unwrap_err();
        assert_eq!(e.code, exit::NO_ANSWER, "{e}");
        assert!(e.message.starts_with("switched to Chapel"), "{e}");
        assert_eq!(calls(&s), ["switch site-2"]);
    }

    #[test]
    fn a_box_not_in_a_site_has_nothing_to_leave() {
        let (n, s) = node(Script::default());
        assert_eq!(leave_with(&n).unwrap(), "this box has no active site");
        assert!(calls(&s).is_empty());
        // Sites remembered, none active: said, none forgotten.
        let (n, s) = node(Script {
            remembered: vec![remembered("site-1", "Chapel", "192.0.2.4:5959", false)],
            ..Default::default()
        });
        assert_eq!(
            leave_with(&n).unwrap(),
            "this box has no active site; it still remembers Chapel (their membership is kept)"
        );
        assert!(calls(&s).is_empty());
    }

    /// Leaving leaves the active site only; the others stay remembered.
    #[test]
    fn leaving_keeps_the_other_sites() {
        let (n, s) = node(Script {
            server: Some("192.0.2.1:5959".into()),
            joined: true,
            states: vec![st("enrolled")],
            remembered: vec![
                remembered("site-1", "Main Campus", "192.0.2.1:5959", true),
                remembered("site-2", "Chapel", "192.0.2.4:5959", false),
            ],
            ..Default::default()
        });
        assert_eq!(
            leave_with(&n).unwrap(),
            "left the site; it still remembers Chapel (their membership is kept)"
        );
        assert_eq!(calls(&s), ["leave"]);
    }

    /// `forget NAME` forgets a remembered site that isn't active, by its name (case aside),
    /// slot or id, always handing the Node the slot; the active site, a name it doesn't
    /// remember and a name several sites have are refused, saying what to do, the Node not
    /// asked.
    #[test]
    fn forgetting_a_remembered_site() {
        let three = || {
            let mut old = remembered("site-3", "Old Hall", "192.0.2.9:5959", false);
            old.id = "ffeeddccbbaa9988".into();
            old.revoked = true;
            vec![
                remembered("site-1", "Main Campus", "192.0.2.1:5959", true),
                remembered("site-2", "Chapel", "192.0.2.4:5959", false),
                old,
            ]
        };
        let (n, s) = node(Script {
            remembered: three(),
            ..Default::default()
        });
        let said = forget_with(&n, " old hall ").unwrap();
        assert!(said.starts_with("forgot Old Hall (site-3)"), "{said}");
        assert!(said.contains("join it with a new code"), "{said}");
        assert_eq!(calls(&s), ["forget site-3"]);
        assert_eq!(s.borrow().remembered.len(), 2);
        // By slot and by id.
        assert!(
            forget_with(&n, "site-2")
                .unwrap()
                .starts_with("forgot Chapel")
        );
        let (n, s) = node(Script {
            remembered: three(),
            ..Default::default()
        });
        forget_with(&n, "ffeeddccbbaa9988").unwrap();
        assert_eq!(calls(&s), ["forget site-3"]);

        // The active site: leave or switch first.
        let e = forget_with(&n, "Main Campus").unwrap_err();
        assert_eq!(e.code, exit::REFUSED);
        assert!(
            e.message.contains("active")
                && e.message.contains("vesper-mosaic-display leave")
                && e.message.contains("switch"),
            "{e}"
        );
        // Not remembered: what it remembers is said.
        let e = forget_with(&n, "Annex").unwrap_err();
        assert_eq!(e.code, exit::USAGE);
        assert!(
            e.message.contains("no site \"Annex\"")
                && e.message
                    .contains("Main Campus (site-1, active), Chapel (site-2)"),
            "{e}"
        );
        assert_eq!(
            forget_with(&n, "  ").unwrap_err().code,
            exit::USAGE,
            "a name is needed"
        );
        // Two by that name: the slot is needed.
        let (n, s) = node(Script {
            remembered: vec![
                remembered("site-1", "Main Campus", "192.0.2.1:5959", true),
                remembered("site-2", "Chapel", "192.0.2.4:5959", false),
                remembered("site-3", "Chapel", "192.0.2.5:5959", false),
            ],
            ..Default::default()
        });
        let e = forget_with(&n, "Chapel").unwrap_err();
        assert_eq!(e.code, exit::USAGE);
        assert!(
            e.message.contains("several") && e.message.contains("slot"),
            "{e}"
        );
        assert!(calls(&s).is_empty());
        // The Node refuses: said why.
        let (n, _) = node(Script {
            remembered: three(),
            refuse: Some("busy".into()),
            ..Default::default()
        });
        let e = forget_with(&n, "Chapel").unwrap_err();
        // Past the active-site check, a Node error is "anything else", not a refusal.
        assert_eq!(e.code, exit::FAILED);
        assert_eq!(
            e.message,
            "the IDN Node didn't forget Chapel (site-2): busy"
        );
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
        // Nor forget: only the program hosting the Node can.
        let e = forget_with(&n, "Chapel").unwrap_err();
        assert_eq!(e.code, exit::NOT_HERE);
        assert!(
            e.message.contains("another program")
                && e.message.contains("systemctl stop vesper-mosaic-display")
                && !e.message.contains("idn-node forget"),
            "{e}"
        );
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
        let e = forget_with(&n, "Chapel").unwrap_err();
        assert_eq!(e.code, exit::NOT_HERE);
        assert!(
            e.message.starts_with("no IDN Node to forget a site with"),
            "{e}"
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
            link_join: Default::default(),
            screens: screens(&fake, &engine, &dir),
            identity: Arc::new(FakeIdentity(None)),
            machine: "m".into(),
            problem: None,
            media: crate::media_store::MediaStore::new(&dir),
            diag: no_idn_diag(),
            power: no_cec(&fake),
            slideshows: None,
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
        // The service switched back to a remembered site: the CLI says so (R12 B2-1).
        let said = crate::node::join(
            "135790",
            Some("chapel.example"),
            &state,
            vesper_idn_host::Hosting::ClientOnly,
            port,
            std::time::Duration::from_millis(300),
        )
        .unwrap();
        assert!(said.starts_with("switched to Chapel at "), "{said}");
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

// ---- D6: identify, test patterns, sound settings, media ------------------------------------------

#[test]
fn identify_and_test_patterns_reach_one_screen_or_all() {
    let (fake, engine, dir) = rig(
        "identify",
        vec![
            FakeDisplays::display("HDMI-A-1", "Lab Monitor", true),
            FakeDisplays::display("HDMI-A-2", "", true),
            FakeDisplays::display("DP-1", "", false),
        ],
    );
    let s = screens(&fake, &engine, &dir);
    // Screen 2 is a wall's tile (as the box keeps it), so its label says where.
    {
        let mut inner_file = crate::state::load(&dir.join(state::SCREENS_FILE));
        assert_eq!(inner_file.connector_of(2), Some("HDMI-A-2"));
        inner_file
            .screens
            .get_mut("HDMI-A-2")
            .unwrap()
            .settings
            .mosaic
            .tile = Some(protocol::mosaic::MosaicTile {
            rows: 2,
            columns: 3,
            row: 0,
            column: 1,
            bezel_mm: [0.0, 0.0],
            screen_mm: None,
            group: None,
        });
        crate::state::save(&dir.join(state::SCREENS_FILE), &inner_file).unwrap();
    }
    drop(s);
    let s2 = screens(&fake, &engine, &dir);
    s2.identify(Some(1), None, "LOBBY-BOX").unwrap();
    assert_eq!(
        engine.shown("HDMI-A-1").identify.unwrap(),
        vec![
            "Screen 1".to_string(),
            "LOBBY-BOX · HDMI-A-1 (Lab Monitor)".into(),
            displays::mode_label(engine.shown("HDMI-A-1").mode.unwrap()),
        ]
    );
    assert_eq!(engine.shown("HDMI-A-2").identify, None, "only screen 1");
    s2.identify(None, Some(10.0), "LOBBY-BOX").unwrap();
    let two = engine.shown("HDMI-A-2").identify.unwrap();
    assert_eq!(two[0], "Screen 2");
    assert_eq!(two.last().unwrap(), "Wall R1 C2 of 2×3");
    assert_eq!(
        s2.identify(None, Some(0.1), "X")
            .unwrap_err()
            .field
            .as_deref(),
        Some("seconds")
    );
    assert_eq!(
        s2.identify(Some(9), None, "X").unwrap_err().code,
        ErrorCode::NotFound
    );

    // A test pattern on every screen, then off on one; the state says where it is up.
    s2.test_pattern(None, true, Some(60)).unwrap();
    let st = s2.state();
    let up: Vec<bool> = st.screens.iter().map(|x| x.test_pattern).collect();
    assert_eq!(up, vec![true, true]);
    assert!(
        engine.shown("HDMI-A-1").pattern.unwrap().is_some(),
        "until a time"
    );
    s2.test_pattern(Some(2), false, None).unwrap();
    let up: Vec<bool> = s2.state().screens.iter().map(|x| x.test_pattern).collect();
    assert_eq!(up, vec![true, false]);
    s2.test_pattern(Some(1), true, None).unwrap();
    assert_eq!(
        engine.shown("HDMI-A-1").pattern,
        Some(None),
        "until taken down"
    );
    assert_eq!(
        s2.test_pattern(None, true, Some(0))
            .unwrap_err()
            .field
            .as_deref(),
        Some("seconds")
    );
    // A screen whose display is unplugged can't show one.
    fake.set(vec![FakeDisplays::display("HDMI-A-1", "Lab Monitor", true)]);
    s2.refresh();
    let e = s2.test_pattern(Some(2), true, None).unwrap_err();
    assert_eq!(e.code, ErrorCode::Conflict);
}

#[test]
fn sound_settings_are_kept_and_bad_ones_refused() {
    let (fake, engine, dir) = rig("sound", vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let s = screens(&fake, &engine, &dir);
    let sound = |v: Value| -> BoxSettings {
        serde_json::from_value(json!({"screen": 1, "sound": v})).unwrap()
    };
    let e = s
        .set_settings(&sound(json!({"device": " ", "volumeDb": 0.0})))
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("sound"));
    let e = s
        .set_settings(&sound(
            json!({"device": "hdmi:CARD=PCH,DEV=0", "volumeDb": 30.0}),
        ))
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("sound"));
    s.set_settings(&sound(
        json!({"device": "hdmi:CARD=PCH,DEV=0", "volumeDb": -6.0, "mute": false}),
    ))
    .unwrap();
    let kept = crate::state::load(&dir.join(state::SCREENS_FILE));
    assert_eq!(
        kept.screens["HDMI-A-1"]
            .settings
            .mosaic
            .sound
            .as_ref()
            .unwrap()
            .volume_db,
        -6.0
    );
    s.set_settings(&sound(Value::Null)).unwrap();
    let kept = crate::state::load(&dir.join(state::SCREENS_FILE));
    assert!(kept.screens["HDMI-A-1"].settings.mosaic.sound.is_none());
}

#[test]
fn the_box_says_it_keeps_media_and_plays_sound() {
    let (fake, engine, dir) = rig("caps", vec![]);
    let app = App {
        link_join: Default::default(),
        screens: screens(&fake, &engine, &dir),
        identity: Arc::new(FakeIdentity(Some("fp-1"))),
        machine: "m".into(),
        problem: None,
        media: crate::media_store::MediaStore::new(&dir),
        power: no_cec(&fake),
        diag: no_idn_diag(),
        slideshows: None,
    };
    let caps = app.info().capabilities;
    assert!(caps.contains(&protocol::mosaic_box::BoxCapability::Media));
    assert!(caps.contains(&protocol::mosaic_box::BoxCapability::Audio));
    assert!(caps.contains(&protocol::mosaic_box::BoxCapability::Walls));
}

/// A real [`App`] behind the network router (fake screens, a media folder on disk).
fn app_router(name: &str) -> (axum::Router, Arc<FakeEngine>, PathBuf) {
    let (fake, engine, dir) = rig(name, vec![FakeDisplays::display("HDMI-A-1", "", true)]);
    let app = Arc::new(App {
        link_join: Default::default(),
        screens: screens(&fake, &engine, &dir),
        identity: Arc::new(FakeIdentity(Some("fp-1"))),
        machine: "m".into(),
        problem: None,
        media: crate::media_store::MediaStore::new(&dir),
        power: no_cec(&fake),
        diag: no_idn_diag(),
        slideshows: None,
    });
    (api::network_router(app, Arc::new(FakeTokens)), engine, dir)
}

async fn put_raw(r: &axum::Router, uri: &str, token: Option<&str>, body: Vec<u8>) -> StatusCode {
    let mut req = Request::builder().method("PUT").uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let res = r
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    res.status()
}

#[tokio::test]
async fn the_logo_is_put_listed_and_removed_over_the_api() {
    let (r, _, dir) = app_router("api-media");
    let png = crate::media_store::tests::png(16, 8, [10, 200, 10]);
    assert_eq!(
        put_raw(&r, "/api/v1/media/logo.png", None, png.clone()).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        put_raw(&r, "/api/v1/media/logo.png", Some("good"), png.clone()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        std::fs::read(dir.join("media").join("logo.png")).unwrap(),
        png,
        "kept on disk"
    );
    assert_eq!(
        put_raw(
            &r,
            "/api/v1/media/logo.png",
            Some("good"),
            b"<svg/>".to_vec()
        )
        .await,
        StatusCode::BAD_REQUEST,
        "not an image the box can show"
    );
    assert_eq!(
        put_raw(&r, "/api/v1/media/.hidden", Some("good"), png.clone()).await,
        StatusCode::BAD_REQUEST
    );
    let (s, _, body) = call(&r, "GET", "/api/v1/media", Some("good"), None).await;
    assert_eq!(s, StatusCode::OK);
    let list: protocol::mosaic_box::BoxMediaList = serde_json::from_slice(&body).unwrap();
    assert_eq!(list.media.len(), 1);
    assert_eq!(list.media[0].name, "logo.png");
    assert_eq!(list.media[0].size, png.len() as u64);
    assert_eq!(list.media[0].sha256.len(), 64);
    let (s, _, _) = call(&r, "DELETE", "/api/v1/media/logo.png", Some("good"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!dir.join("media").join("logo.png").exists());
}

#[tokio::test]
async fn identify_and_test_pattern_calls_reach_the_screens() {
    let (r, engine, _) = app_router("api-identify");
    let (s, _, _) = call(
        &r,
        "POST",
        "/api/v1/identify",
        Some("good"),
        Some(json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(engine.shown("HDMI-A-1").identify.unwrap()[0], "Screen 1");
    let (s, _, body) = call(
        &r,
        "POST",
        "/api/v1/test_pattern",
        Some("good"),
        Some(json!({"screen": 1, "on": true, "seconds": 30})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        json_of(&body)["screens"][0]["testPattern"],
        true,
        "answers the state"
    );
    let (s, _, body) = call(
        &r,
        "POST",
        "/api/v1/test_pattern",
        Some("good"),
        Some(json!({"screen": 4, "on": true})),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{}", json_of(&body));
    let (s, _, _) = call(
        &r,
        "POST",
        "/api/v1/identify",
        Some("good"),
        Some(json!({"seconds": 1000})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn loopback_lists_media_but_changes_nothing() {
    let b = Arc::new(FakeBackend::default());
    let r = api::loopback_router(b, "s3cret".into());
    for (m, p) in [
        ("POST", "/api/v1/identify"),
        ("POST", "/api/v1/test_pattern"),
        ("PUT", "/api/v1/media/logo.png"),
        ("DELETE", "/api/v1/media/logo.png"),
    ] {
        let (s, _, _) = call(&r, m, p, None, Some(json!({}))).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{m} {p}");
    }
    // The fake backend keeps no media (a 501 from it, not a refusal of the port).
    let (s, _, _) = call(&r, "GET", "/api/v1/media", None, None).await;
    assert_eq!(s, StatusCode::NOT_IMPLEMENTED);
}

// ---- diagnostics ---------------------------------------------------------------------------------

mod diagnostics {
    use super::*;
    use protocol::diag::{BOX_SECTION, DiagMark};

    struct CertIdentity;

    impl Identity for CertIdentity {
        fn fingerprint(&self) -> Option<String> {
            Some("fp-0123456789abcdef".into())
        }
        fn site_address(&self) -> Option<String> {
            None
        }
        fn warning(&self) -> Option<String> {
            None
        }
        fn lan_cert_until(&self) -> Option<i64> {
            Some(crate::diag::unix_ms(std::time::SystemTime::now()) as i64 / 1000 + 90 * 86_400)
        }
    }

    fn app(name: &str) -> (Arc<App>, Arc<FakeEngine>) {
        let (fake, engine, dir) = rig(
            name,
            vec![
                FakeDisplays::display("HDMI-A-1", "Example Monitor", true),
                FakeDisplays::display("HDMI-A-2", "", false),
            ],
        );
        let app = Arc::new(App {
            link_join: Default::default(),
            screens: screens(&fake, &engine, &dir),
            identity: Arc::new(CertIdentity),
            machine: "machine-a".into(),
            problem: None,
            media: crate::media_store::MediaStore::new(&dir),
            diag: no_idn_diag(),
            power: no_cec(&fake),
            slideshows: None,
        });
        (app, engine)
    }

    fn mark_of(r: &protocol::DiagReport, id: &str) -> (DiagMark, String) {
        let c = r
            .section(BOX_SECTION)
            .unwrap()
            .checks
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("no check {id}: {r:#?}"));
        (c.mark, c.text.clone())
    }

    /// The box answers its diagnostics on loopback without a token and over the network with
    /// one; the network call's token shows as the site's server's last contact, a refused
    /// one as a problem.
    #[tokio::test]
    async fn the_box_reports_its_section_and_the_site_servers_contact() {
        let (app, _engine) = app("diag-api");
        app.screens
            .set_feed(&BoxFeed {
                screen: 1,
                source: Some("STUDIO (Program)".into()),
            })
            .unwrap();
        let backend: Arc<dyn Backend> = app.clone();
        let lo = api::loopback_router(backend.clone(), "s3cret".into());
        let (s, _, body) = call(&lo, "GET", "/api/v1/diagnostics", None, None).await;
        assert_eq!(s, StatusCode::OK);
        let r: protocol::DiagReport = serde_json::from_slice(&body).unwrap();
        assert_eq!(r.product, "vesper-mosaic-display");
        assert_eq!(mark_of(&r, "box.enrolled").0, DiagMark::Ok);
        assert_eq!(mark_of(&r, "box.lan-cert").0, DiagMark::Ok);
        let (m, t) = mark_of(&r, "box.contact");
        assert_eq!(m, DiagMark::Warn, "{t}");
        assert!(t.contains("hasn't called"), "{t}");
        let (m, t) = mark_of(&r, "screen.1");
        assert_eq!(m, DiagMark::Ok, "{t}");
        assert!(
            t.contains("receiving STUDIO (Program), 1920×1080 at 60 Hz"),
            "{t}"
        );
        // A connector never plugged in isn't a screen of the box.
        assert!(
            !r.sections[0].checks.iter().any(|c| c.id == "screen.2"),
            "{r:#?}"
        );
        // The site's logo, from the box's media folder: screen 1 falls back to it.
        let (m, t) = mark_of(&r, "box.logo");
        assert_eq!(m, DiagMark::Warn, "no logo yet: {t}");
        app.media
            .put(
                protocol::mosaic_box::LOGO_MEDIA,
                &crate::media_store::tests::png(8, 8, [1, 2, 3]),
            )
            .unwrap();
        let r = app.diagnostics().unwrap();
        assert_eq!(mark_of(&r, "box.logo").0, DiagMark::Ok, "{r:#?}");

        let tokens: Arc<dyn Tokens> = Arc::new(crate::diag::Recorded {
            inner: Arc::new(FakeTokens),
            contact: app.diag.contact.clone(),
        });
        let net = api::network_router(backend, tokens);
        let (s, _, _) = call(&net, "GET", "/api/v1/diagnostics", None, None).await;
        assert_eq!(
            s,
            StatusCode::UNAUTHORIZED,
            "a token is needed over the network"
        );
        let (s, _, body) = call(&net, "GET", "/api/v1/diagnostics", Some("good"), None).await;
        assert_eq!(s, StatusCode::OK);
        let r: protocol::DiagReport = serde_json::from_slice(&body).unwrap();
        let (m, t) = mark_of(&r, "box.contact");
        assert_eq!(m, DiagMark::Ok, "{t}");
        assert!(t.contains("token was accepted"), "{t}");

        // A token of another site's (or machine's) after that: a problem with the reason.
        let (s, _, _) = call(&net, "GET", "/api/v1/state", Some("other-box"), None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (_, _, body) = call(&lo, "GET", "/api/v1/diagnostics", None, None).await;
        let r: protocol::DiagReport = serde_json::from_slice(&body).unwrap();
        let (m, t) = mark_of(&r, "box.contact");
        assert_eq!(m, DiagMark::Fail);
        assert!(t.contains("the token is for another machine"), "{t}");
        assert_eq!(r.sections[0].checks[0].id, "box.contact", "problems first");
    }

    /// IDN's checks run on a thread of their own: the first report says they are pending,
    /// a later one carries their result.
    #[test]
    fn idn_checks_come_with_a_later_report() {
        let (app, _engine) = app("diag-idn");
        let gate = Arc::new(Mutex::new(()));
        let held = gate.lock().unwrap();
        let g = gate.clone();
        let app = App {
            link_join: Default::default(),
            diag: Arc::new(crate::diag::Diag::new(Arc::new(move || {
                let _wait = g.lock().unwrap();
                protocol::IdnDoctorReport::not_run("synthetic network check", "-")
            }))),
            screens: app.screens.clone(),
            media: app.media.clone(),
            identity: Arc::new(CertIdentity),
            machine: "machine-a".into(),
            problem: None,
            power: app.power.clone(),
            slideshows: None,
        };
        let r = app.diagnostics().unwrap();
        assert!(r.idn_pending && r.idn.is_none());
        drop(held);
        let t0 = std::time::Instant::now();
        loop {
            let r = app.diagnostics().unwrap();
            if let Some(idn) = r.idn {
                assert_eq!(idn.headline, "synthetic network check");
                assert!(!r.idn_pending);
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "the checks never came"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A box without a GPU and outside a site: both are problems, with what to do.
    #[test]
    fn a_box_outside_a_site_without_a_gpu_has_problems() {
        let (fake, engine, dir) = rig("diag-lonely", vec![]);
        let app = App {
            link_join: Default::default(),
            screens: screens(&fake, &engine, &dir),
            identity: Arc::new(FakeIdentity(None)),
            machine: "m".into(),
            problem: Some("no GPU renderer: no adapter".into()),
            media: crate::media_store::MediaStore::new(&dir),
            diag: no_idn_diag(),
            power: no_cec(&fake),
            slideshows: None,
        };
        let r = app.diagnostics().unwrap();
        assert_eq!(r.mark, DiagMark::Fail);
        let (m, _) = mark_of(&r, "box.enrolled");
        assert_eq!(m, DiagMark::Fail);
        assert_eq!(mark_of(&r, "box.gpu").0, DiagMark::Fail);
        assert_eq!(mark_of(&r, "box.lan-cert").0, DiagMark::Skipped);
        assert_eq!(mark_of(&r, "screens").0, DiagMark::Warn);
        let enrolled = r.sections[0]
            .checks
            .iter()
            .find(|c| c.id == "box.enrolled")
            .unwrap();
        assert!(enrolled.hint.as_deref().unwrap().contains("join CODE"));
    }
}

// ---- display power: DPMS on fake displays, HDMI-CEC on a fake adapter ------------------------

mod power {
    use super::*;
    use crate::power::{Cec, CecAdapter, Power, TvAudio};
    use protocol::DiagMark;
    use protocol::diag::BOX_SECTION;
    use protocol::mosaic::{MosaicPowerState, MosaicTvAsk, MosaicTvPower};
    use protocol::mosaic_box::{BoxCapability, BoxPower};
    use std::sync::mpsc;

    /// A CEC adapter that notes what it was asked; its TV answers `tv`, and its sound `audio`
    /// (`None`: a TV that doesn't say; its keys still work). Sound asks are counted in
    /// `audio_asks`, not noted in `calls`.
    #[derive(Default)]
    struct FakeCec {
        adapters: Mutex<Vec<CecAdapter>>,
        calls: Mutex<Vec<String>>,
        tv: Mutex<Option<MosaicTvPower>>,
        audio: Mutex<Option<TvAudio>>,
        audio_asks: Mutex<u32>,
        /// The next standby says it started, then waits to be let go (a slow TV).
        gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
        /// Its power asks get no answer, whatever it is (a TV that doesn't say).
        silent: Mutex<bool>,
        /// Coming on: this many more power asks say so, then it says on (`None`: it stays
        /// coming on).
        on_after: Mutex<Option<u32>>,
    }

    impl Cec for FakeCec {
        fn adapters(&self) -> Vec<CecAdapter> {
            self.adapters.lock().unwrap().clone()
        }
        fn wake(&self, path: &str) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(format!("wake {path}"));
            *self.tv.lock().unwrap() = Some(MosaicTvPower::On);
            Ok(())
        }
        fn input(&self, path: &str) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(format!("input {path}"));
            *self.tv.lock().unwrap() = Some(MosaicTvPower::TurningOn);
            Ok(())
        }
        fn standby(&self, path: &str) -> anyhow::Result<()> {
            let gate = self.gate.lock().unwrap().take();
            if let Some((started, go)) = gate {
                started.send(()).unwrap();
                go.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            self.calls.lock().unwrap().push(format!("standby {path}"));
            *self.tv.lock().unwrap() = Some(MosaicTvPower::Standby);
            Ok(())
        }
        fn power_status(&self, path: &str) -> anyhow::Result<MosaicTvPower> {
            self.calls.lock().unwrap().push(format!("status {path}"));
            if *self.silent.lock().unwrap() {
                anyhow::bail!("the TV didn't answer");
            }
            let mut tv = self.tv.lock().unwrap();
            if *tv == Some(MosaicTvPower::TurningOn)
                && let Some(n) = self.on_after.lock().unwrap().as_mut()
            {
                if *n == 0 {
                    *tv = Some(MosaicTvPower::On);
                } else {
                    *n -= 1;
                }
            }
            (*tv).ok_or_else(|| anyhow::anyhow!("the TV didn't answer"))
        }
        fn volume(&self, path: &str, up: bool, steps: u8) -> anyhow::Result<()> {
            let dir = if up { "up" } else { "down" };
            self.calls
                .lock()
                .unwrap()
                .push(format!("volume {dir} {steps} {path}"));
            if let Some(a) = self.audio.lock().unwrap().as_mut() {
                let v = i32::from(a.volume.unwrap_or(0));
                let v = if up {
                    v + i32::from(steps)
                } else {
                    v - i32::from(steps)
                };
                a.volume = Some(v.clamp(0, 100) as u8);
            }
            Ok(())
        }
        fn mute_key(&self, path: &str) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(format!("mute {path}"));
            if let Some(a) = self.audio.lock().unwrap().as_mut() {
                a.muted = !a.muted;
            }
            Ok(())
        }
        fn mute_set(&self, path: &str, muted: bool) -> anyhow::Result<()> {
            let to = if muted { "on" } else { "off" };
            self.calls.lock().unwrap().push(format!("mute {to} {path}"));
            if let Some(a) = self.audio.lock().unwrap().as_mut() {
                a.muted = muted;
            }
            Ok(())
        }
        fn audio_status(&self, _path: &str) -> anyhow::Result<TvAudio> {
            *self.audio_asks.lock().unwrap() += 1;
            (*self.audio.lock().unwrap())
                .ok_or_else(|| anyhow::anyhow!("the TV doesn't say its volume"))
        }
    }

    fn on_card(connector: &str, id: u32, connected: bool) -> Display {
        let mut d = FakeDisplays::display(connector, "Example TV", connected);
        d.card = "/dev/dri/card1".into();
        d.connector_id = id;
        d
    }

    fn app(name: &str, cec: Arc<FakeCec>) -> (Arc<App>, Arc<FakeDisplays>) {
        let (fake, engine, dir) = rig(
            name,
            vec![
                on_card("HDMI-A-1", 70, true),
                on_card("HDMI-A-2", 80, true),
                on_card("DP-1", 90, false),
            ],
        );
        let app = Arc::new(App {
            link_join: Default::default(),
            screens: screens(&fake, &engine, &dir),
            identity: Arc::new(FakeIdentity(Some("fp-0123"))),
            machine: "machine-a".into(),
            problem: None,
            media: crate::media_store::MediaStore::new(&dir),
            diag: no_idn_diag(),
            power: Power::new(fake.clone(), cec),
            slideshows: None,
        });
        (app, fake)
    }

    fn power_of(st: &BoxState, n: u32) -> protocol::mosaic_box::BoxScreenPower {
        st.screens
            .iter()
            .find(|s| s.number == n)
            .and_then(|s| s.power.clone())
            .expect("a screen with its power")
    }

    /// Notes what the power path asked of the platform's display hold.
    #[derive(Default)]
    struct Hold(Mutex<Vec<&'static str>>);

    impl crate::power::DisplayHold for Hold {
        fn take(&self) {
            self.0.lock().unwrap().push("take");
        }
        fn release(&self) {
            self.0.lock().unwrap().push("release");
        }
    }

    #[test]
    fn a_screen_goes_off_and_on_with_dpms() {
        let (app, fake) = app("power-dpms", Arc::new(FakeCec::default()));
        let hold = Arc::new(Hold::default());
        let app = App {
            link_join: Default::default(),
            power: Power::with_hold(fake.clone(), Arc::new(FakeCec::default()), hold.clone()),
            media: app.media.clone(),
            screens: app.screens.clone(),
            identity: Arc::new(FakeIdentity(Some("fp-0123"))),
            machine: "machine-a".into(),
            problem: None,
            diag: no_idn_diag(),
            slideshows: None,
        };
        let st = app.state();
        let p = power_of(&st, 1);
        assert!(p.on, "on when the box starts");
        assert_eq!(p.state, MosaicPowerState::On);
        assert_eq!((p.cec, p.cec_device.as_deref()), (false, None));

        app.power(&BoxPower {
            screen: Some(1),
            on: false,
            cec: None,
            cec_device: None,
        })
        .unwrap();
        assert!(fake.shown("HDMI-A-1").power_off);
        assert!(!fake.shown("HDMI-A-2").power_off, "only screen 1");
        let st = app.state();
        assert_eq!(power_of(&st, 1).state, MosaicPowerState::Standby);
        assert!(!power_of(&st, 1).on);
        assert_eq!(power_of(&st, 2).state, MosaicPowerState::On);

        // Every screen; the same again changes nothing on the display.
        for _ in 0..2 {
            app.power(&BoxPower {
                screen: None,
                on: true,
                cec: None,
                cec_device: None,
            })
            .unwrap();
        }
        assert!(!fake.shown("HDMI-A-1").power_off);
        assert_eq!(fake.shown("HDMI-A-1").power_switches, 2);
        assert_eq!(*hold.0.lock().unwrap(), ["take", "take", "take"]);
        assert_eq!(fake.shown("HDMI-A-2").power_switches, 0);
        assert!(
            app.state()
                .screens
                .iter()
                .all(|s| s.power.as_ref().unwrap().on)
        );
        // Every screen off: the platform may blank the displays (Windows' hold, D11).
        app.power(&BoxPower {
            screen: None,
            on: false,
            cec: None,
            cec_device: None,
        })
        .unwrap();
        assert_eq!(hold.0.lock().unwrap().last(), Some(&"release"));

        let e = app
            .power(&BoxPower {
                screen: Some(9),
                on: false,
                cec: None,
                cec_device: None,
            })
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
    }

    #[test]
    fn cec_is_used_only_where_switched_on_and_reports_the_tv() {
        let cec = Arc::new(FakeCec::default());
        // A GPU's CEC wired to HDMI-A-2 (card 1, connector 80), and a USB adapter.
        *cec.adapters.lock().unwrap() = vec![
            CecAdapter {
                path: "/dev/cec0".into(),
                connector: Some((1, 80)),
            },
            CecAdapter {
                path: "/dev/cec1".into(),
                connector: None,
            },
        ];
        let (app, fake) = app("power-cec", cec.clone());
        let st = app.state();
        assert_eq!(power_of(&st, 2).cec_device.as_deref(), Some("/dev/cec0"));
        assert_eq!(
            power_of(&st, 1).cec_device.as_deref(),
            Some("/dev/cec1"),
            "the USB adapter goes to the screen left"
        );
        assert!(app.info().capabilities.contains(&BoxCapability::Cec));

        // CEC off (the default): DPMS alone.
        app.power(&BoxPower {
            screen: Some(2),
            on: false,
            cec: None,
            cec_device: None,
        })
        .unwrap();
        assert!(cec.calls.lock().unwrap().is_empty());

        // CEC on for screen 2: standby to its TV, and the TV's answer is the state.
        app.power(&BoxPower {
            screen: Some(2),
            on: false,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        assert_eq!(
            *cec.calls.lock().unwrap(),
            ["standby /dev/cec0", "status /dev/cec0"]
        );
        assert!(fake.shown("HDMI-A-2").power_off);
        let p = power_of(&app.state(), 2);
        assert_eq!(
            (p.cec, p.state, p.on),
            (true, MosaicPowerState::Standby, false)
        );

        // Someone switches the TV on with its remote: the next ask says so.
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::On);
        app.power.ask_tvs(&app.screens, true);
        assert_eq!(power_of(&app.state(), 2).state, MosaicPowerState::On);
        // Asked again only after a while.
        let n = cec.calls.lock().unwrap().len();
        app.power.ask_tvs(&app.screens, false);
        assert_eq!(cec.calls.lock().unwrap().len(), n);

        // On again: Image View On.
        cec.calls.lock().unwrap().clear();
        app.power(&BoxPower {
            screen: None,
            on: true,
            cec: None,
            cec_device: None,
        })
        .unwrap();
        assert_eq!(cec.calls.lock().unwrap()[0], "wake /dev/cec0");
        assert!(
            !cec.calls.lock().unwrap().iter().any(|c| c.contains("cec1")),
            "screen 1 doesn't use CEC"
        );

        // A TV that doesn't answer: the state is DPMS's.
        *cec.tv.lock().unwrap() = None;
        app.power.ask_tvs(&app.screens, true);
        assert_eq!(power_of(&app.state(), 2).state, MosaicPowerState::On);
    }

    /// R11 B1-4: `GET state` and `GET box` don't wait while a switch waits for a TV.
    #[test]
    fn state_and_box_answer_while_a_tv_is_switched_over_cec() {
        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![CecAdapter {
            path: "/dev/cec0".into(),
            connector: Some((1, 80)),
        }];
        let (started_tx, started) = mpsc::channel();
        let (go, go_rx) = mpsc::channel();
        *cec.gate.lock().unwrap() = Some((started_tx, go_rx));
        let (app, _fake) = app("power-cec-slow", cec.clone());
        let a = app.clone();
        let switching = std::thread::spawn(move || {
            a.power(&BoxPower {
                screen: Some(2),
                on: false,
                cec: Some(true),
                cec_device: None,
            })
            .unwrap()
        });
        started
            .recv_timeout(Duration::from_secs(5))
            .expect("the standby started");
        let (tx, rx) = mpsc::channel();
        let a = app.clone();
        std::thread::spawn(move || {
            let st = a.state();
            let info = a.info();
            let _ = tx.send((st, info));
        });
        let answered = rx.recv_timeout(Duration::from_secs(2));
        go.send(()).unwrap();
        switching.join().unwrap();
        let (st, info) = answered.expect("GET state and GET box waited for the TV");
        assert_eq!(power_of(&st, 2).cec_device.as_deref(), Some("/dev/cec0"));
        assert!(info.capabilities.contains(&BoxCapability::Cec));
        // The switch is kept once the TV took it.
        let p = power_of(&app.state(), 2);
        assert_eq!((p.on, p.cec), (false, true));
        assert_eq!(
            *cec.calls.lock().unwrap(),
            ["standby /dev/cec0", "status /dev/cec0"]
        );
    }

    #[test]
    fn cec_asked_for_without_a_device_is_a_problem_dpms_still_works() {
        let (app, fake) = app("power-nocec", Arc::new(FakeCec::default()));
        app.power(&BoxPower {
            screen: Some(1),
            on: false,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        assert!(fake.shown("HDMI-A-1").power_off);
        let p = power_of(&app.state(), 1);
        assert_eq!(p.state, MosaicPowerState::Standby);
        assert!(p.problem.unwrap().contains("USB-CEC adapter"));
        let r = app.diagnostics().unwrap();
        let c = r
            .section(BOX_SECTION)
            .unwrap()
            .checks
            .iter()
            .find(|c| c.id == "box.cec")
            .unwrap()
            .clone();
        assert_eq!(c.mark, DiagMark::Warn, "CEC wanted, none present");
        assert!(c.hint.unwrap().contains("USB-CEC"));
    }

    #[test]
    fn diagnostics_say_cec_present_and_where() {
        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![CecAdapter {
            path: "/dev/cec0".into(),
            connector: None,
        }];
        let (app, _) = app("power-diag", cec);
        let r = app.diagnostics().unwrap();
        let c = r
            .section(BOX_SECTION)
            .unwrap()
            .checks
            .iter()
            .find(|c| c.id == "box.cec")
            .unwrap()
            .clone();
        assert_eq!(c.mark, DiagMark::Ok);
        assert_eq!(
            c.text,
            "HDMI-CEC present: screen 1 on /dev/cec0 (not used)."
        );
    }

    #[tokio::test]
    async fn power_goes_over_https_with_a_token_never_on_loopback() {
        let (app, fake) = app("power-api", Arc::new(FakeCec::default()));
        let r = api::network_router(app.clone(), Arc::new(FakeTokens));
        let (s, _, _) = call(
            &r,
            "POST",
            "/api/v1/power",
            None,
            Some(json!({"on": false})),
        )
        .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, _, body) = call(
            &r,
            "POST",
            "/api/v1/power",
            Some("good"),
            Some(json!({"screen": 2, "on": false})),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let st = json_of(&body);
        assert_eq!(st["screens"][1]["power"]["state"], "standby");
        assert!(fake.shown("HDMI-A-2").power_off);
        let (s, _, _) = call(&r, "POST", "/api/v1/power", Some("good"), Some(json!({}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "on is needed");

        let lo = api::loopback_router(app.clone(), "s3cret".into());
        let (s, _, _) = call(
            &lo,
            "POST",
            "/api/v1/power",
            None,
            Some(json!({"on": true})),
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert!(fake.shown("HDMI-A-2").power_off);
    }

    fn tv(app: &App, screen: u32, body: serde_json::Value) -> Result<(), protocol::ApiError> {
        let mut b = body;
        b["screen"] = json!(screen);
        api::Backend::tv(app, &serde_json::from_value(b).unwrap())
    }

    #[test]
    fn a_screens_tv_is_asked_on_off_and_to_this_input() {
        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![
            CecAdapter {
                path: "/dev/cec0".into(),
                connector: Some((1, 80)),
            },
            CecAdapter {
                path: "/dev/cec1".into(),
                connector: None,
            },
        ];
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::Standby);
        let (app, _fake) = app("power-tv", cec.clone());
        // CEC off for the screen (the default): refused, nothing sent.
        let e = tv(&app, 2, json!({"power": "on"})).unwrap_err();
        assert!(e.message.contains("HDMI-CEC is off"), "{}", e.message);
        assert!(cec.calls.lock().unwrap().is_empty());
        let p = power_of(&app.state(), 2);
        assert_eq!(p.tv, None, "no TV view while CEC isn't used");
        assert_eq!(p.cec_devices, ["/dev/cec0", "/dev/cec1"]);

        app.power(&BoxPower {
            screen: Some(2),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        cec.calls.lock().unwrap().clear();
        // Contradicting or empty asks are refused.
        assert!(tv(&app, 2, json!({"power": "standby", "input": true})).is_err());
        assert!(tv(&app, 2, json!({})).is_err());
        assert!(tv(&app, 9, json!({"input": true})).is_err());
        // To this input: one touch play on its adapter, then its power asked.
        tv(&app, 2, json!({"input": true})).unwrap();
        assert_eq!(
            *cec.calls.lock().unwrap(),
            ["input /dev/cec0", "status /dev/cec0"]
        );
        let t = power_of(&app.state(), 2).tv.expect("its TV");
        assert_eq!(t.power, Some(MosaicTvPower::TurningOn));
        assert_eq!(t.asked, Some(MosaicTvAsk::Input));
        assert!(t.asked_at.is_some());
        // The `tv` event: on, from on its way; kept with when.
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::On);
        app.power.ask_tvs(&app.screens, true);
        let t = power_of(&app.state(), 2).tv.unwrap();
        assert_eq!(
            (t.power, t.was),
            (Some(MosaicTvPower::On), Some(MosaicTvPower::TurningOn))
        );
        assert!(t.changed_at.is_some());
        assert_eq!(power_of(&app.state(), 2).state, MosaicPowerState::On);
        // Standby.
        cec.calls.lock().unwrap().clear();
        tv(&app, 2, json!({"power": "standby"})).unwrap();
        assert_eq!(cec.calls.lock().unwrap()[0], "standby /dev/cec0");
        assert_eq!(
            power_of(&app.state(), 2).tv.unwrap().asked,
            Some(MosaicTvAsk::Standby)
        );
        // A TV that doesn't answer: kept as no answer, with why.
        *cec.tv.lock().unwrap() = None;
        app.power.ask_tvs(&app.screens, true);
        let t = power_of(&app.state(), 2).tv.unwrap();
        assert_eq!(t.power, None);
        assert!(t.error.unwrap().contains("didn't answer"));
    }

    /// IDN Beta69's TV volume: the remote's volume and mute keys through `POST tv`; the TV's
    /// volume and mute in the state where it says them.
    #[test]
    fn a_screens_tv_takes_volume_and_mute_keys() {
        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![CecAdapter {
            path: "/dev/cec0".into(),
            connector: Some((1, 80)),
        }];
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::On);
        *cec.audio.lock().unwrap() = Some(TvAudio {
            volume: Some(30),
            muted: false,
        });
        let (app, _fake) = app("power-tv-volume", cec.clone());
        assert!(app.info().capabilities.contains(&BoxCapability::TvVolume));
        // CEC off for the screen: refused, no key pressed.
        let e = tv(&app, 2, json!({"volume": "up"})).unwrap_err();
        assert!(e.message.contains("HDMI-CEC is off"), "{}", e.message);
        app.power(&BoxPower {
            screen: Some(2),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        // Asked with its power: the TV's sound is in the state.
        let t = power_of(&app.state(), 2).tv.expect("its TV");
        assert_eq!((t.volume, t.muted), (Some(30), Some(false)));
        cec.calls.lock().unwrap().clear();

        // Up three: three key presses (one call), then its power and sound asked.
        tv(&app, 2, json!({"volume": "up", "steps": 3})).unwrap();
        assert_eq!(
            *cec.calls.lock().unwrap(),
            ["volume up 3 /dev/cec0", "status /dev/cec0"]
        );
        assert_eq!(power_of(&app.state(), 2).tv.unwrap().volume, Some(33));
        // Down once by default.
        cec.calls.lock().unwrap().clear();
        tv(&app, 2, json!({"volume": "down"})).unwrap();
        assert_eq!(cec.calls.lock().unwrap()[0], "volume down 1 /dev/cec0");
        assert_eq!(power_of(&app.state(), 2).tv.unwrap().volume, Some(32));
        // Steps out of range, standby with keys, steps alone: refused, nothing pressed.
        cec.calls.lock().unwrap().clear();
        for bad in [
            json!({"volume": "up", "steps": 21}),
            json!({"volume": "up", "steps": 0}),
            json!({"power": "standby", "volume": "down"}),
            json!({"power": "standby", "mute": "toggle"}),
            json!({"steps": 2}),
        ] {
            let e = tv(&app, 2, bad.clone()).unwrap_err();
            assert_eq!(e.code, ErrorCode::BadRequest, "{bad}");
        }
        assert!(cec.calls.lock().unwrap().is_empty());

        // Mute toggle: the mute key, whatever it is.
        tv(&app, 2, json!({"mute": "toggle"})).unwrap();
        assert_eq!(cec.calls.lock().unwrap()[0], "mute /dev/cec0");
        assert_eq!(power_of(&app.state(), 2).tv.unwrap().muted, Some(true));
        // Mute true while muted: asked first, no key pressed.
        cec.calls.lock().unwrap().clear();
        tv(&app, 2, json!({"mute": true})).unwrap();
        assert!(
            !cec.calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.starts_with("mute")),
            "already muted: {:?}",
            cec.calls.lock().unwrap()
        );
        // Mute false: the key, once.
        tv(&app, 2, json!({"mute": false})).unwrap();
        assert_eq!(
            cec.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.starts_with("mute"))
                .count(),
            1
        );
        assert_eq!(power_of(&app.state(), 2).tv.unwrap().muted, Some(false));
        // Power, volume and mute in one ask: in that order.
        cec.calls.lock().unwrap().clear();
        tv(
            &app,
            2,
            json!({"power": "on", "volume": "up", "mute": "toggle"}),
        )
        .unwrap();
        // (The keys after on wait for the TV to say it is on: here at once.)
        assert_eq!(
            *cec.calls.lock().unwrap(),
            [
                "wake /dev/cec0",
                "status /dev/cec0",
                "volume up 1 /dev/cec0",
                "mute /dev/cec0",
                "status /dev/cec0"
            ]
        );

        // A TV that doesn't say its sound: no volume or mute in the state, the keys still
        // go; mute true or false (bug run 7) presses the keys that set it either way.
        *cec.audio.lock().unwrap() = None;
        app.power.ask_tvs(&app.screens, true);
        let t = power_of(&app.state(), 2).tv.unwrap();
        assert_eq!((t.volume, t.muted), (None, None));
        assert_eq!(t.power, Some(MosaicTvPower::On), "its power still says");
        cec.calls.lock().unwrap().clear();
        let asks = *cec.audio_asks.lock().unwrap();
        tv(&app, 2, json!({"volume": "up"})).unwrap();
        assert_eq!(
            *cec.audio_asks.lock().unwrap(),
            asks + 1,
            "asked again once after a key press"
        );
        tv(&app, 2, json!({"mute": "toggle"})).unwrap();
        tv(&app, 2, json!({"mute": true})).unwrap();
        tv(&app, 2, json!({"mute": false})).unwrap();
        assert_eq!(
            *cec.audio_asks.lock().unwrap(),
            asks + 1,
            "then not again for a while"
        );
        assert_eq!(
            cec.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| !c.starts_with("status"))
                .cloned()
                .collect::<Vec<_>>(),
            [
                "volume up 1 /dev/cec0",
                "mute /dev/cec0",
                "mute on /dev/cec0",
                "mute off /dev/cec0"
            ]
        );

        // A TV that doesn't answer its power isn't asked its sound.
        *cec.tv.lock().unwrap() = None;
        let asks = *cec.audio_asks.lock().unwrap();
        app.power.ask_tvs(&app.screens, true);
        assert_eq!(*cec.audio_asks.lock().unwrap(), asks);
    }

    #[test]
    fn a_box_without_cec_refuses_tv_volume_with_why() {
        let (app, _fake) = app("power-tv-volume-none", Arc::new(FakeCec::default()));
        app.power(&BoxPower {
            screen: Some(1),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        let e = tv(&app, 1, json!({"volume": "down"})).unwrap_err();
        assert_eq!(e.message, crate::power::NO_CEC);
        let e = tv(&app, 1, json!({"mute": "toggle"})).unwrap_err();
        assert_eq!(e.message, crate::power::NO_CEC);
    }

    /// Bug run 7 (1): *Give Audio Status*'s follower is the Audio System (a sound bar or
    /// receiver, address 5); the TV (0) is asked when none says, and who said it is asked
    /// first next time.
    #[test]
    fn the_sound_is_asked_of_the_sound_system_then_the_tv() {
        use crate::power::{CEC_AUDIO_SYSTEM, CEC_TV, audio_from_either};
        let said = TvAudio {
            volume: Some(20),
            muted: false,
        };
        // Asks in order, answering where `answers` says.
        let run = |known: Option<u8>, answers: &[u8]| {
            let mut asked = Vec::new();
            let (r, from) = audio_from_either(known, |to| {
                asked.push(to);
                if answers.contains(&to) {
                    Ok(said)
                } else {
                    Err(anyhow::anyhow!("{to} doesn't say"))
                }
            });
            (r.map_err(|e| format!("{e:#}")), from, asked)
        };
        assert_eq!(
            run(None, &[CEC_AUDIO_SYSTEM, CEC_TV]),
            (Ok(said), Some(CEC_AUDIO_SYSTEM), vec![CEC_AUDIO_SYSTEM]),
            "the sound system first"
        );
        assert_eq!(
            run(None, &[CEC_TV]),
            (Ok(said), Some(CEC_TV), vec![CEC_AUDIO_SYSTEM, CEC_TV]),
            "no sound system: the TV"
        );
        assert_eq!(
            run(Some(CEC_TV), &[CEC_AUDIO_SYSTEM, CEC_TV]),
            (Ok(said), Some(CEC_TV), vec![CEC_TV]),
            "the TV said it last: asked first"
        );
        assert_eq!(
            run(Some(CEC_TV), &[CEC_AUDIO_SYSTEM]),
            (
                Ok(said),
                Some(CEC_AUDIO_SYSTEM),
                vec![CEC_TV, CEC_AUDIO_SYSTEM]
            ),
            "a sound bar plugged in since"
        );
        assert_eq!(
            run(Some(CEC_AUDIO_SYSTEM), &[CEC_TV]),
            (Ok(said), Some(CEC_TV), vec![CEC_AUDIO_SYSTEM, CEC_TV])
        );
        let (r, from, asked) = run(None, &[]);
        assert_eq!((from, asked), (None, vec![CEC_AUDIO_SYSTEM, CEC_TV]));
        assert_eq!(r.unwrap_err(), "5 doesn't say; 0 doesn't say");
    }

    /// Bug run 7 (4): a TV whose sound isn't said is asked it again only now and then (each
    /// ask can take a second), and once after a key press; a TV in standby isn't asked it.
    #[test]
    fn a_tv_that_doesnt_say_its_sound_is_asked_it_only_now_and_then() {
        use crate::power::{AUDIO_ASK_QUIET, audio_due};
        use std::time::Instant;
        let now = Instant::now();
        assert!(audio_due(None, false), "said, or not asked yet");
        assert!(!audio_due(Some((now, false)), false));
        assert!(
            audio_due(Some((now, false)), true),
            "once after a key press"
        );
        assert!(!audio_due(Some((now, true)), true), "only once");
        if let Some(long_ago) = now.checked_sub(AUDIO_ASK_QUIET + Duration::from_secs(1)) {
            assert!(
                audio_due(Some((long_ago, true)), false),
                "again after a while"
            );
        }

        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![CecAdapter {
            path: "/dev/cec0".into(),
            connector: Some((1, 80)),
        }];
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::On);
        let (app, _fake) = app("power-tv-quiet", cec.clone());
        app.power(&BoxPower {
            screen: Some(2),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        let asks = || *cec.audio_asks.lock().unwrap();
        assert_eq!(asks(), 1, "asked with its power");
        // The hot-plug round and switches ask its power, not its sound, again.
        let status = || {
            cec.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.starts_with("status"))
                .count()
        };
        let before = status();
        for _ in 0..3 {
            app.power.ask_tvs(&app.screens, true);
        }
        assert_eq!(status(), before + 3);
        assert_eq!(asks(), 1);
        app.power(&BoxPower {
            screen: None,
            on: true,
            cec: None,
            cec_device: None,
        })
        .unwrap();
        assert_eq!(asks(), 1);

        // It says it after all (its own speakers play now): the next key press finds it,
        // and from then it is asked with its power each time.
        *cec.audio.lock().unwrap() = Some(TvAudio {
            volume: Some(12),
            muted: false,
        });
        tv(&app, 2, json!({"volume": "up"})).unwrap();
        assert_eq!(asks(), 2);
        assert_eq!(power_of(&app.state(), 2).tv.unwrap().volume, Some(13));
        app.power.ask_tvs(&app.screens, true);
        assert_eq!(asks(), 3);

        // In standby: its power only; no sound in the state.
        tv(&app, 2, json!({"power": "standby"})).unwrap();
        assert_eq!(asks(), 3);
        let t = power_of(&app.state(), 2).tv.unwrap();
        assert_eq!(
            (t.power, t.volume, t.muted),
            (Some(MosaicTvPower::Standby), None, None)
        );
    }

    /// [`app`] whose box waits `within` for a TV asked on to say so before its keys.
    fn app_waiting(name: &str, cec: Arc<FakeCec>, within: Duration) -> Arc<App> {
        let (app, fake) = app(name, cec.clone());
        Arc::new(App {
            link_join: Default::default(),
            power: Power::with_tv_on_within(fake.clone(), cec, within),
            media: app.media.clone(),
            screens: app.screens.clone(),
            identity: Arc::new(FakeIdentity(Some("fp-0123"))),
            machine: "machine-a".into(),
            problem: None,
            diag: no_idn_diag(),
            slideshows: None,
        })
    }

    /// Bug run 7 (5): keys for a TV in standby are refused (it is asked again first: someone
    /// may have switched it on with its remote); keys after on wait for it to say it is on,
    /// and aren't sent when it doesn't in time. A TV that doesn't answer gets them as before.
    #[test]
    fn keys_wait_for_the_tv_to_be_on() {
        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![CecAdapter {
            path: "/dev/cec0".into(),
            connector: Some((1, 80)),
        }];
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::On);
        let app = app_waiting("power-tv-keys-on", cec.clone(), Duration::from_secs(1));
        app.power(&BoxPower {
            screen: Some(2),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        let calls = || std::mem::take(&mut *cec.calls.lock().unwrap());
        tv(&app, 2, json!({"power": "standby"})).unwrap();
        calls();

        // In standby: asked again, refused, no key pressed.
        let e = tv(&app, 2, json!({"volume": "up"})).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert!(e.message.contains("turn it on first"), "{}", e.message);
        let e = tv(&app, 2, json!({"mute": "toggle"})).unwrap_err();
        assert!(e.message.contains("turn it on first"), "{}", e.message);
        assert_eq!(calls(), ["status /dev/cec0", "status /dev/cec0"]);

        // Switched on with its remote since: the keys go.
        *cec.tv.lock().unwrap() = Some(MosaicTvPower::On);
        tv(&app, 2, json!({"volume": "up"})).unwrap();
        assert_eq!(
            calls(),
            [
                "status /dev/cec0",
                "volume up 1 /dev/cec0",
                "status /dev/cec0"
            ]
        );

        // To this input with a key: it stays coming on, so the key isn't sent.
        tv(&app, 2, json!({"power": "standby"})).unwrap();
        calls();
        let e = tv(&app, 2, json!({"input": true, "volume": "up"})).unwrap_err();
        assert!(e.message.contains("were not sent"), "{}", e.message);
        let c = calls();
        assert_eq!(c[0], "input /dev/cec0");
        assert!(!c.iter().any(|c| c.starts_with("volume")), "{c:?}");
        let t = power_of(&app.state(), 2).tv.unwrap();
        assert_eq!(
            (t.power, t.asked),
            (Some(MosaicTvPower::TurningOn), Some(MosaicTvAsk::Input)),
            "what it said is kept"
        );

        // Coming on, then on: the key once it says so.
        tv(&app, 2, json!({"power": "standby"})).unwrap();
        calls();
        *cec.on_after.lock().unwrap() = Some(1);
        tv(&app, 2, json!({"input": true, "volume": "up", "steps": 2})).unwrap();
        assert_eq!(
            calls(),
            [
                "input /dev/cec0",
                "status /dev/cec0",
                "status /dev/cec0",
                "volume up 2 /dev/cec0",
                "status /dev/cec0"
            ]
        );

        // A TV that doesn't answer its power: not waited for, the keys go as before.
        *cec.silent.lock().unwrap() = true;
        tv(&app, 2, json!({"power": "on", "volume": "down"})).unwrap();
        assert_eq!(
            calls(),
            [
                "wake /dev/cec0",
                "status /dev/cec0",
                "volume down 1 /dev/cec0",
                "status /dev/cec0"
            ]
        );
        // Nor refused for standby when it doesn't say.
        tv(&app, 2, json!({"mute": "toggle"})).unwrap();
        assert_eq!(calls(), ["mute /dev/cec0", "status /dev/cec0"]);
    }

    #[test]
    fn a_chosen_cec_device_wins_over_the_connectors() {
        let cec = Arc::new(FakeCec::default());
        *cec.adapters.lock().unwrap() = vec![
            CecAdapter {
                path: "/dev/cec0".into(),
                connector: Some((1, 80)),
            },
            CecAdapter {
                path: "/dev/cec1".into(),
                connector: None,
            },
        ];
        let (app, _fake) = app("power-tv-device", cec.clone());
        // Screen 2 told to use the USB adapter: its own goes unused, screen 1 gets none.
        app.power(&BoxPower {
            screen: Some(2),
            on: true,
            cec: Some(true),
            cec_device: Some("/dev/cec1".into()),
        })
        .unwrap();
        let st = app.state();
        let p2 = power_of(&st, 2);
        assert_eq!(
            (p2.cec_device.as_deref(), p2.cec_set.as_deref()),
            (Some("/dev/cec1"), Some("/dev/cec1"))
        );
        assert_eq!(power_of(&st, 1).cec_device, None, "/dev/cec1 is taken");
        cec.calls.lock().unwrap().clear();
        tv(&app, 2, json!({"power": "on"})).unwrap();
        assert_eq!(cec.calls.lock().unwrap()[0], "wake /dev/cec1");
        // Back to auto: its own adapter again.
        app.power(&BoxPower {
            screen: Some(2),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        let p2 = power_of(&app.state(), 2);
        assert_eq!(
            (p2.cec_device.as_deref(), p2.cec_set),
            (Some("/dev/cec0"), None)
        );
    }

    #[test]
    fn a_box_without_cec_says_why_its_tvs_cant_be_asked() {
        let (app, _fake) = app("power-tv-none", Arc::new(FakeCec::default()));
        app.power(&BoxPower {
            screen: Some(1),
            on: true,
            cec: Some(true),
            cec_device: None,
        })
        .unwrap();
        let e = tv(&app, 1, json!({"power": "on"})).unwrap_err();
        assert_eq!(e.message, crate::power::NO_CEC);
        assert!(app.info().capabilities.contains(&BoxCapability::Tv));
        assert!(!app.info().capabilities.contains(&BoxCapability::Cec));
    }

    #[tokio::test]
    async fn tv_goes_over_https_with_a_token_never_on_loopback() {
        let (app, _fake) = app("power-tv-api", Arc::new(FakeCec::default()));
        let r = api::network_router(app.clone(), Arc::new(FakeTokens));
        let body = Some(json!({"screen": 1, "power": "on"}));
        let (s, _, _) = call(&r, "POST", "/api/v1/tv", None, body.clone()).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        // CEC off for it: refused with why.
        let (s, _, b) = call(&r, "POST", "/api/v1/tv", Some("good"), body.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(String::from_utf8_lossy(&b).contains("HDMI-CEC is off"));
        let lo = api::loopback_router(app.clone(), "s3cret".into());
        let (s, _, _) = call(&lo, "POST", "/api/v1/tv", None, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
}

// ---- the fallback slideshow through the API (D9) ----------------------------------------------

#[tokio::test]
async fn a_slideshow_goes_through_the_api_and_shows_in_the_state() {
    let (fake, engine, dir) = rig(
        "slideshow-api",
        vec![FakeDisplays::display("HDMI-A-1", "", true)],
    );
    let app = Arc::new(App {
        link_join: Default::default(),
        screens: screens(&fake, &engine, &dir),
        identity: Arc::new(FakeIdentity(Some("fp-0123"))),
        machine: "machine-a".into(),
        problem: None,
        media: crate::media_store::MediaStore::new(&dir),
        diag: no_idn_diag(),
        slideshows: Some(crate::slideshow::Slideshows::open(&dir)),
        power: no_cec(&fake),
    });
    assert!(
        app.info()
            .capabilities
            .contains(&protocol::mosaic_box::BoxCapability::Slideshow)
    );
    let r = api::network_router(app.clone(), Arc::new(FakeTokens));
    // A synthetic still.
    let img = image::RgbaImage::from_pixel(16, 9, image::Rgba([10, 20, 30, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let sha = crate::slideshow::sha256_hex(&png);
    let set = json!({"screen": 1, "hash": "set-a", "items": [{"sha256": sha, "durationMs": 5000}]});

    // The set before its still: refused, naming it.
    let (s, _, b) = call(
        &r,
        "POST",
        "/api/v1/slideshow",
        Some("good"),
        Some(set.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(json_of(&b)["message"].as_str().unwrap().contains(&sha));
    // The still, then the set; a screen the box hasn't got is refused.
    let req = Request::builder()
        .method("PUT")
        .uri(format!("/api/v1/slideshow/stills/{sha}"))
        .header("authorization", "Bearer good")
        .body(Body::from(png.clone()))
        .unwrap();
    assert_eq!(
        r.clone().oneshot(req).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    let (s, _, b) = call(&r, "POST", "/api/v1/slideshow", Some("good"), Some(set)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let got = json_of(&b);
    assert_eq!(got["slideshows"][0]["screen"], 1);
    assert_eq!(got["slideshows"][0]["images"], 1);
    assert_eq!(got["stills"][0], sha.as_str());
    let (s, _, _) = call(
        &r,
        "POST",
        "/api/v1/slideshow",
        Some("good"),
        Some(json!({"screen": 9, "hash": "x", "items": []})),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // `GET state` and the diagnostics report it.
    let st = app.state();
    assert_eq!(st.slideshows.len(), 1);
    assert_eq!(st.slideshows[0].hash, "set-a");
    let d = app.diagnostics().unwrap();
    let text = serde_json::to_string(&d).unwrap();
    assert!(
        text.contains("Fallback slideshows on the box: screen 1 (1 still"),
        "{text}"
    );
    // Changes only with a token; the loopback port reads it but takes no change.
    let (s, _, _) = call(&r, "GET", "/api/v1/slideshow", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let lo = api::loopback_router(app.clone(), "secret".into());
    let (s, _, b) = call(&lo, "GET", "/api/v1/slideshow", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["slideshows"][0]["hash"], "set-a");
    let (s, _, _) = call(
        &lo,
        "POST",
        "/api/v1/slideshow",
        None,
        Some(json!({"screen": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
