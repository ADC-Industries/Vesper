use super::*;
use serde_json::{Value, json};

const GIB: u64 = 1 << 30;

fn summary(found: &[ReadyFinding]) -> Vec<(ReadySeverity, &str)> {
    found
        .iter()
        .map(|f| (f.severity, f.text.as_str()))
        .collect()
}

fn screen(name: &str, signage: bool, outputs: &[(&str, &str, &str)]) -> ScreenState {
    let outputs: Vec<Value> = outputs
        .iter()
        .map(|(name, kind, status)| {
            json!({
                "name": name, "kind": kind, "origin": "binding", "binding": null,
                "width": 1920, "height": 1080, "frameRate": {"num": 30, "den": 1},
                "delayFrames": 0, "status": status, "detail": null, "framesSent": 0,
                "framesDropped": 0, "errors": 0, "embedAudio": false, "audioDb": 0.0,
                "audioMuted": false,
            })
        })
        .collect();
    let mut v = json!({
        "id": model::ScreenId::new(), "name": name, "role": "audience", "enabled": true,
        "width": 1920, "height": 1080, "frameRate": {"num": 30, "den": 1},
        "measuredFps": 30.0, "lastRenderMs": null, "testPattern": null, "outputs": outputs,
    });
    if signage {
        v["signage"] = json!("lobby");
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn an_output_that_does_not_run_is_a_problem_and_a_placeholder_is_not() {
    use ReadySeverity::*;
    // Nothing set up, or only a slot for hardware still to come: not a word.
    assert!(output_findings(&[]).is_empty());
    let slot = screen(
        "Main",
        false,
        &[("Placeholder: Wall", "placeholder", "unavailable")],
    );
    assert!(output_findings(&[slot]).is_empty());

    let fine = screen("Main", false, &[("IDN: Main", "idn", "ok")]);
    assert_eq!(
        summary(&output_findings(std::slice::from_ref(&fine))),
        [(Ok, "Every screen is being sent out.")]
    );
    let found = output_findings(&[
        fine,
        screen(
            "Front",
            false,
            &[("Display: Projector", "display", "unavailable")],
        ),
        screen("Stream", false, &[("OMT: Stream", "omt", "error")]),
        screen("Lobby", true, &[("IDN: Lobby", "idn", "error")]),
    ]);
    assert_eq!(
        summary(&found),
        [
            (
                Problem,
                "The screen “Front” doesn't reach its display (Projector). Is it plugged in and switched on?"
            ),
            (
                Problem,
                "The screen “Stream” isn't being sent out (Stream)."
            ),
            (Warning, "The screen “Lobby” isn't being sent out (Lobby)."),
        ]
    );
    assert!(found.iter().all(|f| f.place == Some(ReadyPlace::Screens)));
}

/// A display box with one screen (`change` it).
fn display_box(name: &str, change: impl FnOnce(&mut Value)) -> Value {
    let mut b = json!({
        "machine": name, "name": name, "health": "online", "reachable": true,
        "screens": [{
            "number": 1, "name": "HDMI-A-1", "feed": {"kind": "source", "source": "HALL (Main)"},
            "showing": "HALL (Main)", "settings": protocol::MosaicScreenSettings::default(),
            "status": "showing", "connected": true,
        }],
    });
    change(&mut b);
    b
}

fn boxes(managed: bool, boxes: Vec<Value>) -> MosaicState {
    serde_json::from_value(json!({"managed": managed, "boxes": boxes, "channels": []})).unwrap()
}

#[test]
fn display_boxes_in_use_must_answer() {
    use ReadySeverity::*;
    let away = |b: &mut Value| {
        b["reachable"] = json!(false);
        b["screens"][0]["status"] = json!("offline");
    };
    // Boxes managed elsewhere, or with nothing to show, aren't this playlist's business.
    assert!(box_findings(&boxes(false, vec![display_box("Lobby", away)])).is_empty());
    let unused = display_box("Spare", |b| {
        away(b);
        b["screens"][0]["feed"] = json!({"kind": "none"});
        b["screens"][0]["showing"] = json!("");
    });
    assert!(box_findings(&boxes(true, vec![unused])).is_empty());
    assert_eq!(
        summary(&box_findings(&boxes(
            true,
            vec![display_box("Lobby", |_| ())]
        ))),
        [(Ok, "Every display box answers.")]
    );

    let found = box_findings(&boxes(
        true,
        vec![
            display_box("Lobby", away),
            display_box("Kids", |b| b["screens"][0]["connected"] = json!(false)),
            display_box("Foyer", |b| b["screens"][0]["status"] = json!("fallback")),
            display_box("Office", |b| {
                away(b);
                b["health"] = json!("updating");
            }),
            // Switched off by its schedule: its display being away is as it should be.
            display_box("Cafe", |b| {
                b["screens"][0]["connected"] = json!(false);
                b["screens"][0]["power"] = json!({"on": false, "state": "standby"});
            }),
        ],
    ));
    assert_eq!(
        summary(&found),
        [
            (
                Problem,
                "The display box “Lobby” doesn't answer. Is it switched on?"
            ),
            (
                Problem,
                "The display on “Kids” is unplugged or switched off."
            ),
            (
                Warning,
                "The display box “Foyer” isn't getting its picture."
            ),
            (
                Warning,
                "The display box “Office” is restarting or updating."
            ),
        ]
    );
}

#[test]
fn live_inputs_are_judged_by_the_source_list() {
    use ReadySeverity::*;
    let item = PlaylistItemId::new();
    let used = |name: &str, source: Result<&str, InputProblem>| LiveUse {
        name: name.into(),
        item,
        source: source.map(str::to_string),
    };
    let source = |name: &str, listed: bool, status: LiveSourceStatus| LiveSource {
        name: name.into(),
        listed,
        status,
        ..LiveSource::default()
    };
    let list = [
        source("HALL (Wide)", true, LiveSourceStatus::Idle),
        source("HALL (Pulpit)", false, LiveSourceStatus::Lost),
        source("HALL (Old)", true, LiveSourceStatus::Unsupported),
    ];
    let fine = [used("Wide", Result::Ok("hall (wide)"))];
    assert_eq!(
        summary(&input_findings(&fine, &list, false)),
        [(Ok, "The cameras it uses are on the network.")]
    );
    let uses = [
        used("Wide", Result::Ok("HALL (Wide)")),
        used("Pulpit", Result::Ok("HALL (Pulpit)")),
        used("Old", Result::Ok("HALL (Old)")),
        used("Balcony", Result::Ok("HALL (Balcony)")),
        used("Address", Result::Ok("192.0.2.7:5961")),
        used("Gone", Err(InputProblem::Missing)),
        used("Unset", Err(InputProblem::Unbound)),
        used("Card", Err(InputProblem::Unsupported("a capture device"))),
    ];
    let found = input_findings(&uses, &list, false);
    assert_eq!(
        summary(&found),
        [
            (Problem, "“Pulpit” sends no picture."),
            (
                Problem,
                "“Old” sends a kind of video this server can't show."
            ),
            (
                Problem,
                "“Balcony” isn't on the network. Is it switched on?"
            ),
            (
                Warning,
                "“Address” can't be checked from here: look at its picture yourself."
            ),
            (Problem, "The video input “Gone” doesn't exist any more."),
            (Problem, "No camera is chosen for the video input “Unset”."),
            (
                Problem,
                "“Card” is a capture device, which this server can't show."
            ),
        ]
    );
    assert!(found.iter().all(|f| f.item == Some(item)));
    // Just after the start the list says little.
    let found = input_findings(&uses[3..4], &list, true);
    assert_eq!(found[0].severity, Warning);
}

#[test]
fn the_disk_is_low_when_new_media_are_refused() {
    let at = |free: u64| {
        let s = DiskSpace {
            total: 1000 * GIB,
            available: free,
        };
        disk_findings(&s, 5.0, 2 * GIB)[0].severity
    };
    assert_eq!(at(53 * GIB), ReadySeverity::Ok);
    assert_eq!(at(51 * GIB), ReadySeverity::Warning);
    assert_eq!(at(GIB), ReadySeverity::Problem);
}

fn now() -> DateTime<Utc> {
    "2026-12-26T18:00:00Z".parse().unwrap()
}

fn nightly(active: bool, problem: Option<&str>, last: Option<&str>) -> CodexExportStatus {
    CodexExportStatus {
        settings: protocol::CodexExportSettings::default(),
        folder: "/srv/private/exports".into(),
        passphrase_set: active,
        active,
        problem: problem.map(Into::into),
        last: last.map(|t| protocol::ScheduledExport {
            file: "a.vcodex".into(),
            created_at: t.into(),
            bytes: 1,
        }),
        next_at: None,
        media_included: false,
        note: String::new(),
    }
}

#[test]
fn nightly_backups_failed_or_old_are_one_warning() {
    let one = |n: CodexExportStatus| {
        let found = backup_findings(Some(&n), None, now());
        assert_eq!(found.len(), 1, "{found:?}");
        // The folder and the error are the admins'.
        assert!(!found[0].text.contains("private"));
        (found[0].severity, found[0].text.clone())
    };
    let recent = Some("2026-12-26T00:30:00Z");
    assert_eq!(one(nightly(true, None, recent)).0, ReadySeverity::Ok);
    for (n, text) in [
        (
            nightly(true, Some("writing into /srv/private: denied"), recent),
            "The last nightly backup failed.",
        ),
        (
            nightly(true, None, Some("2026-12-21T00:30:00Z")),
            "The last nightly backup is 5 days old.",
        ),
        (
            nightly(true, None, None),
            "No nightly backup has been made yet.",
        ),
    ] {
        assert_eq!(one(n), (ReadySeverity::Warning, text.to_string()));
    }
    // Off: the church's choice, and nothing is said to be up to date.
    let off = nightly(false, Some("no passphrase"), None);
    assert!(backup_findings(Some(&off), None, now()).is_empty());
    // A show box: its Codex's server makes the backups.
    assert!(backup_findings(None, None, now()).is_empty());
}

#[test]
fn cloud_copies_count_only_when_turned_on() {
    let cloud = |on: bool, job: protocol::CloudJob| {
        let mut c = CloudBackup::default();
        c.settings.on = on;
        c.machines = vec![protocol::CloudMachine {
            jobs: vec![job],
            ..Default::default()
        }];
        backup_findings(None, Some(&c), now())
    };
    let job = |failing: bool, overdue: bool, running: bool| protocol::CloudJob {
        failing,
        overdue,
        running,
        last_error: Some("bucket private-church: denied".into()),
        ..Default::default()
    };
    assert!(cloud(false, job(true, true, false)).is_empty(), "off");
    assert_eq!(
        cloud(true, job(false, false, false))[0].severity,
        ReadySeverity::Ok
    );
    assert_eq!(
        cloud(true, job(true, false, true))[0].severity,
        ReadySeverity::Ok
    );
    let failing = cloud(true, job(true, false, false));
    assert_eq!(
        summary(&failing),
        [(
            ReadySeverity::Warning,
            "The cloud backup isn't working: its last copy failed."
        )]
    );
    assert_eq!(failing[0].place, Some(ReadyPlace::CloudBackup));
    assert_eq!(
        cloud(true, job(false, true, false))[0].severity,
        ReadySeverity::Warning
    );

    // The site's own backups.
    let mut c = CloudBackup::default();
    c.site_backups.last_error = Some("denied".into());
    assert!(backup_findings(None, Some(&c), now()).is_empty(), "off");
    c.site_backups.on = true;
    assert_eq!(
        backup_findings(None, Some(&c), now())[0].severity,
        ReadySeverity::Warning
    );
}

#[test]
fn names_and_fonts_in_words() {
    assert_eq!(names(&["A"]), "“A”");
    assert_eq!(names(&["A", "B"]), "“A” and “B”");
    assert_eq!(names(&["A", "B", "C"]), "“A” and 2 more");
    let font = |weight, italic| {
        font_name(&FontUse {
            family: "Made-up Serif".into(),
            weight,
            italic,
        })
    };
    assert_eq!(font(400, false), "Made-up Serif");
    assert_eq!(font(700, true), "Made-up Serif Bold Italic");
}

#[tokio::test]
async fn a_part_that_hangs_is_a_warning() {
    let found = within(ReadyArea::Backups, std::future::pending()).await;
    assert_eq!(
        summary(&found),
        [(
            ReadySeverity::Warning,
            "The backups couldn't be checked just now. Try again in a moment."
        )]
    );
}

#[test]
fn media_in_the_cloud_is_said_with_how_much_and_whether_it_can_come() {
    let dir = std::env::temp_dir().join(format!("ready-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("portable")).unwrap();
    let d = ShowData::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let one = PlaylistItemMedia {
        id: Default::default(),
        state: PlaylistMediaState::Waiting,
        files: 3,
        here: 0,
        missing: 0,
        progress: 0.0,
    };
    let say = |cloud: CloudFiles| {
        let found = media_findings(&d, &[], std::slice::from_ref(&one), &cloud);
        let s: Vec<(ReadySeverity, String)> =
            found.into_iter().map(|f| (f.severity, f.text)).collect();
        s
    };
    let videos = |n, storage_silent| CloudFiles {
        videos: n,
        storage_silent,
        ..CloudFiles::default()
    };
    assert_eq!(
        say(videos(3, false)),
        [(
            ReadySeverity::Warning,
            "3 videos are still coming from the cloud.".to_string()
        )]
    );
    let silent = say(videos(1, true));
    assert_eq!(silent[0].0, ReadySeverity::Problem);
    assert!(
        silent[0]
            .1
            .starts_with("1 video is only in the cloud, and the storage there doesn't answer"),
        "{silent:?}"
    );
    let unneeded = say(videos(0, true));
    assert_eq!(unneeded[0].0, ReadySeverity::Warning);
    assert!(unneeded[0].1.contains("doesn't need it"), "{unneeded:?}");
    let mixed = CloudFiles {
        videos: 1,
        pictures: 1,
        ..CloudFiles::default()
    };
    assert_eq!(mixed.words().as_deref(), Some("2 files"));
}
