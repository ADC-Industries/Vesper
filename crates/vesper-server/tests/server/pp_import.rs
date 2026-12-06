//! What Import ▸ ProPresenter Library… writes on a server besides its package: clear groups
//! edited over REST (`/clear-groups`: create, update with `If-Match`, reorder, delete, checks),
//! and another program's looks and masks (`POST /looks/import`, `…/apply`): compared with the
//! server's by the collision model, the choices applied, the masks written before the looks
//! that use them, a theme row without its theme left empty, the changed IDs answered; the
//! looks' stage themes (`stageScreens`) kept for this server's stage screens and stage layouts
//! (by ID, else by name), else left out with a note, and set afterwards on the stored looks
//! (Oriel's second pass once the package brought the stage layouts); the program's audio
//! inputs, compared and written with their level, mode and channels, bound to the device sent
//! for them only when they have none here, the rest named in `noDevice`, and played by the
//! audio input command under the IDs they came with.

use crate::common::*;
use serde_json::{Value, json};

fn body(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).to_string()
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap_or("").to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clear_groups_are_edited_over_rest() {
    let fx = fixture("clear-groups");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    // The fixture's group, listed with its revision.
    let list = get_json(addr, "/api/v1/clear-groups").await;
    assert_eq!(names(&list), ["Clear Slide"]);
    assert!(list[0]["revision"].is_string(), "{list}");

    // Create with defaults: a free name, last, clearing everything.
    let r = http(addr, "POST", "/api/v1/clear-groups", &[], Some(json!({}))).await;
    assert_eq!(r.status, 201, "{}", body(&r));
    let g = r.json();
    assert_eq!(g["name"], "Clear group 1");
    assert_eq!(g["targets"], json!([{}]));
    let id = g["id"].as_str().unwrap().to_string();
    let rev = g["revision"].as_str().unwrap().to_string();
    let file = fx
        .dir
        .join("codex/collections")
        .read_dir()
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| {
            e.path()
                .join("portable/clearGroup")
                .join(format!("{id}.json"))
        })
        .find(|p| p.is_file());
    assert!(file.is_some(), "written into the active collection");

    // Update: name, targets in order, icon and tint.
    let mut doc = g.clone();
    doc["name"] = json!("Lyrics Off");
    doc["targets"] = json!([{"layer": "slide"}, {"layer": "slide", "destination": "announcements"}, {"layer": "timelines"}]);
    doc["icon"] = json!("star");
    doc["tint"] = json!({"r": 0.9, "g": 0.2, "b": 0.2, "a": 1.0});
    let tag = format!("\"{rev}\"");
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/clear-groups/{id}"),
        &[("If-Match", tag.as_str())],
        Some(doc.clone()),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let updated = r.json();
    assert_eq!(updated["targets"].as_array().unwrap().len(), 3);
    assert_eq!(updated["icon"], "star");
    let listed = get_json(addr, "/api/v1/clear-groups").await;
    assert_eq!(names(&listed), ["Clear Slide", "Lyrics Off"]);

    // The old revision is stale now.
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/clear-groups/{id}"),
        &[("If-Match", tag.as_str())],
        Some(doc.clone()),
    )
    .await;
    assert_eq!(r.status, 409, "{}", body(&r));

    // Checks: a target twice, an unknown layer, an empty name.
    for (field, bad) in [
        ("targets", json!([{"layer": "slide"}, {"layer": "slide"}])),
        ("targets", json!([{"layer": "nonsense"}])),
    ] {
        let mut d = updated.clone();
        d[field] = bad;
        let r = http(
            addr,
            "PUT",
            &format!("/api/v1/clear-groups/{id}"),
            &[],
            Some(d),
        )
        .await;
        assert_eq!(r.status, 400, "{}", body(&r));
    }
    let mut d = updated.clone();
    d["name"] = json!("  ");
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/clear-groups/{id}"),
        &[],
        Some(d),
    )
    .await;
    assert_eq!(r.status, 400, "{}", body(&r));

    // Run it, then delete it.
    let r = http(
        addr,
        "POST",
        "/api/v1/commands",
        &[],
        Some(json!({"type": "clearGroup", "id": id})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let rev = updated["revision"].as_str().unwrap().to_string();
    let tag = format!("\"{rev}\"");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/clear-groups/{id}"),
        &[("If-Match", tag.as_str())],
        None,
    )
    .await;
    assert_eq!(r.status, 204, "{}", body(&r));
    assert_eq!(
        names(&get_json(addr, "/api/v1/clear-groups").await),
        ["Clear Slide"]
    );
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/clear-groups/{id}"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_programs_looks_are_compared_and_written() {
    let fx = fixture("look-import");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let aud = fx.audience.id.0.to_string();
    let key = fx.key.id.0.to_string();

    let mask_id = uuid::Uuid::new_v4().to_string();
    let same_name = uuid::Uuid::new_v4().to_string();
    let fresh = uuid::Uuid::new_v4().to_string();
    let mask =
        json!({"id": mask_id, "name": "Made-up Logo", "slide": {"id": uuid::Uuid::new_v4()}});
    // "Default" is the fixture's own look's name; this one comes with a mask on the audience
    // screen. The other has a theme row whose theme isn't here.
    let looks = json!([
        {"id": same_name, "name": "Default", "screens": [
            {"screen": aud, "layers": {"media": false}, "mask": mask_id}
        ]},
        {"id": fresh, "name": "Imported Key", "screens": [
            {"screen": key, "layers": {"slide": false}, "templateOverride": {
                "theme": {"id": uuid::Uuid::new_v4(), "name": "Made-up Theme"},
                "slide": uuid::Uuid::new_v4()
            }}
        ]}
    ]);
    let req = json!({"looks": looks, "masks": [mask], "program": "proPresenter"});

    let r = http(addr, "POST", "/api/v1/looks/import", &[], Some(req.clone())).await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let p = r.json();
    let items = p["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "{p}");
    assert_eq!(items[0]["kind"], "mask");
    assert_eq!(items[0]["class"], "new");
    let item = |id: &str| items.iter().find(|i| i["id"] == id).unwrap().clone();
    assert_eq!(item(&same_name)["class"], "sameName");
    assert_eq!(item(&same_name)["existing"]["name"], "Default");
    assert_eq!(item(&same_name)["defaultChoice"], "keepBoth");
    assert_eq!(item(&fresh)["class"], "new");
    // A preview writes nothing.
    assert_eq!(
        names(&get_json(addr, "/api/v1/looks").await),
        ["Default", "Plain"]
    );

    // Apply, the same-name look kept both.
    let r = http(
        addr,
        "POST",
        "/api/v1/looks/import/apply",
        &[],
        Some(req.clone()),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let a = r.json();
    assert_eq!(
        (a["added"].as_u64(), a["keptBoth"].as_u64()),
        (Some(2), Some(1)),
        "{a}"
    );
    assert!(
        a["notes"][0].as_str().unwrap().contains("Made-up Theme"),
        "{a}"
    );
    let all = get_json(addr, "/api/v1/looks").await;
    assert_eq!(
        names(&all),
        ["Default", "Plain", "Default (ProPresenter)", "Imported Key"]
    );
    let copy = all
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == same_name)
        .unwrap();
    assert_eq!(copy["screens"][0]["mask"], mask_id.as_str());
    let key_look = all
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == fresh)
        .unwrap();
    assert!(
        key_look["screens"][0].get("templateOverride").is_none(),
        "{key_look}"
    );
    assert!(
        fx.dir
            .join("portable/mask")
            .join(format!("{mask_id}.json"))
            .is_file()
    );
    assert!(
        fx.dir
            .join("portable/look")
            .join(format!("{fresh}.json"))
            .is_file()
    );

    // Again: the mask and the new look are there already; the kept-both copy has the look's
    // ID now, with another name: a conflict, kept by default.
    let r = http(addr, "POST", "/api/v1/looks/import", &[], Some(req.clone())).await;
    let p = r.json();
    let class = |id: &str| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap()["class"]
            .clone()
    };
    assert_eq!(class(&same_name), "conflict", "{p}");
    assert_eq!(class(&mask_id), "identical", "{p}");
    assert_eq!(class(&fresh), "identical", "{p}");
    let r = http(
        addr,
        "POST",
        "/api/v1/looks/import/apply",
        &[],
        Some(req.clone()),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let a = r.json();
    assert_eq!(
        (a["same"].as_u64(), a["kept"].as_u64()),
        (Some(2), Some(1)),
        "{a}"
    );
    // Replacing it with a name another look has is refused for that look alone.
    let mut replace = req.clone();
    replace["conflicts"] = json!("replace");
    let r = http(
        addr,
        "POST",
        "/api/v1/looks/import/apply",
        &[],
        Some(replace),
    )
    .await;
    let a = r.json();
    assert_eq!(a["skipped"][0]["id"], same_name.as_str(), "{a}");
    assert!(
        a["skipped"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("already called"),
        "{a}"
    );

    // A look on a screen this server doesn't have: its column is left out, said in the notes.
    let stray = json!({"looks": [{"id": uuid::Uuid::new_v4(), "name": "Stray", "screens": [
        {"screen": uuid::Uuid::new_v4(), "layers": {"media": false}}
    ]}]});
    let r = http(addr, "POST", "/api/v1/looks/import/apply", &[], Some(stray)).await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let a = r.json();
    assert_eq!(a["added"].as_u64(), Some(1));
    assert!(
        a["notes"][0]
            .as_str()
            .unwrap()
            .contains("not an audience screen"),
        "{a}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn imported_looks_carry_their_stage_themes() {
    let fx = fixture("look-import-stage");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let aud = fx.audience.id.0.to_string();
    let r = http(
        addr,
        "POST",
        "/api/v1/screens",
        &[],
        Some(json!({"name": "Made-up Monitor", "kind": {"type": "stage"}, "size": {"width": 1920, "height": 1080}})),
    )
    .await;
    assert!(r.status < 300, "{}", body(&r));
    let stage = r.json()["id"].as_str().unwrap().to_string();
    let r = http(
        addr,
        "POST",
        "/api/v1/stage-layouts",
        &[],
        Some(json!({"name": "Band", "template": "notes"})),
    )
    .await;
    assert!(r.status < 300, "{}", body(&r));
    let band = r.json()["id"].as_str().unwrap().to_string();

    // One look names "Band" by ID, one a stage theme the collection hasn't yet, one puts a
    // stage theme on the audience screen.
    let (with_band, later, wrong) = (
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    );
    let pending = uuid::Uuid::new_v4().to_string();
    let req = json!({"program": "proPresenter", "looks": [
        {"id": with_band, "name": "Worship", "stageScreens": [
            {"screen": stage, "layout": {"id": band, "name": "Band"}}]},
        {"id": later, "name": "Sermon", "stageScreens": [
            {"screen": stage, "layout": {"id": pending, "name": "Speaker Notes"}}]},
        {"id": wrong, "name": "Odd", "stageScreens": [
            {"screen": aud, "layout": {"id": band, "name": "Band"}}]}
    ]});
    let r = http(
        addr,
        "POST",
        "/api/v1/looks/import/apply",
        &[],
        Some(req.clone()),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let a = r.json();
    assert_eq!(a["added"].as_u64(), Some(3), "{a}");
    let notes: Vec<&str> = a["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes.iter().any(|n| n.contains("Speaker Notes")),
        "{notes:?}"
    );
    assert!(notes.iter().any(|n| n.contains("“Odd”")), "{notes:?}");
    let look = |all: &Value, id: &str| {
        all.as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == id)
            .unwrap()
            .clone()
    };
    let all = get_json(addr, "/api/v1/looks").await;
    let w = look(&all, &with_band);
    assert_eq!(w["stageScreens"][0]["screen"], stage.as_str(), "{w}");
    assert_eq!(w["stageScreens"][0]["layout"]["id"], band.as_str(), "{w}");
    assert!(look(&all, &later).get("stageScreens").is_none());
    assert!(look(&all, &wrong).get("stageScreens").is_none());

    // The package brings the collection a "Speaker Notes" stage layout (its own ID: merged
    // into one of that name): the stored look gets its stage theme, found by name.
    let r = http(
        addr,
        "POST",
        "/api/v1/stage-layouts",
        &[],
        Some(json!({"name": "Speaker Notes", "template": "currentNext"})),
    )
    .await;
    assert!(r.status < 300, "{}", body(&r));
    let notes_layout = r.json()["id"].as_str().unwrap().to_string();
    let mut stored = look(&all, &later);
    stored["stageScreens"] =
        json!([{"screen": stage, "layout": {"id": pending, "name": "Speaker Notes"}}]);
    let second = json!({"program": "proPresenter", "conflicts": "replace", "looks": [stored]});
    let r = http(
        addr,
        "POST",
        "/api/v1/looks/import/apply",
        &[],
        Some(second),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let a = r.json();
    assert_eq!(a["replaced"].as_u64(), Some(1), "{a}");
    assert!(a.get("notes").is_none(), "{a}");
    let all = get_json(addr, "/api/v1/looks").await;
    let l = look(&all, &later);
    assert_eq!(l["name"], "Sermon");
    assert_eq!(
        l["stageScreens"][0]["layout"]["id"],
        notes_layout.as_str(),
        "{l}"
    );

    // Live, the look's theme is what the stage screen shows.
    let mut c = Client::connect(addr, "protocolVersion=1").await;
    c.ok(json!({"type": "setLook", "look": later})).await;
    c.wait_state("the look's stage theme", |_, s| {
        s["stageScreens"]
            .as_array()
            .is_some_and(|v| v.iter().any(|x| x["layoutName"] == "Speaker Notes"))
    })
    .await;
}

fn input_state(s: &Value, id: &str) -> Value {
    s["audio"]["inputs"]
        .as_array()
        .and_then(|l| l.iter().find(|i| i["id"] == id))
        .cloned()
        .unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_programs_audio_inputs_come_with_a_device_only_when_found() {
    let fx = fixture("look-import-audio");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    // The server has "Pulpit mic" of its own, on its own device. The synthetic devices are
    // this test's own (`audio_inputs` runs alongside, and each opens once at a time).
    let r = http(
        addr,
        "POST",
        "/api/v1/audio-inputs",
        &[],
        Some(json!({"name": "Pulpit mic", "source": {"type": "device", "name": "test-sine:661"}})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", body(&r));
    let own = r.json()["id"].as_str().unwrap().to_string();

    let (pulpit, band, choir) = (
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    );
    let input = |id: &str, name: &str, mode: &str| {
        json!({"id": id, "name": name, "mode": mode, "audio": {
            "volumeDb": -4.0, "channels": [{"source": 1, "dest": 0}, {"source": 1, "dest": 1}]
        }})
    };
    // Oriel found the band feed's device here; the choir's it didn't (the old computer's).
    let req = json!({"program": "proPresenter",
    "audioInputs": [input(&pulpit, "Pulpit mic", "on"), input(&band, "Band feed", "off"), input(&choir, "Choir mics", "off")],
    "audioInputBindings": [
        {"input": band, "source": {"type": "device", "name": "test-sine:441"}},
        {"input": pulpit, "source": {"type": "device", "name": "test-sine:551"}}
    ]});
    let r = http(addr, "POST", "/api/v1/looks/import", &[], Some(req.clone())).await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let p = r.json();
    let class = |id: &str| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap()["class"]
            .clone()
    };
    assert_eq!(class(&pulpit), "sameName", "{p}");
    assert_eq!(class(&band), "new", "{p}");
    assert_eq!(p["items"][0]["kind"], "audioInput", "{p}");

    // The same-name one goes into the server's (its device stays); the others are added.
    let mut apply = req.clone();
    apply["sameName"] = json!("replace");
    let mut ws = Client::connect(addr, "").await;
    let r = http(addr, "POST", "/api/v1/looks/import/apply", &[], Some(apply)).await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let a = r.json();
    assert_eq!(
        (a["added"].as_u64(), a["replaced"].as_u64()),
        (Some(2), Some(1)),
        "{a}"
    );
    assert_eq!(a["noDevice"], json!(["Choir mics"]), "{a}");
    assert_eq!(a["remapped"][0]["from"], pulpit.as_str(), "{a}");
    assert_eq!(a["remapped"][0]["to"], own.as_str(), "{a}");
    let list = get_json(addr, "/api/v1/audio-inputs").await;
    let entry = |id: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(list.as_array().unwrap().len(), 3, "{list}");
    assert_eq!(entry(&own)["mode"], "on", "{list}");
    assert_eq!(entry(&own)["source"]["name"], "test-sine:661", "{list}");
    assert_eq!(entry(&band)["source"]["name"], "test-sine:441", "{list}");
    assert_eq!(entry(&band)["audio"]["volumeDb"], -4.0, "{list}");
    assert_eq!(entry(&band)["audio"]["channels"][0]["source"], 1, "{list}");
    assert!(entry(&choir)["source"].is_null(), "{list}");

    // The server's input, now in mode On, is on; the imported band feed plays on its device
    // when an audio input action (here the command) names its ID; the choir has no device.
    ws.wait_state("mode On", |_, s| input_state(s, &own)["on"] == true)
        .await;
    ws.ok(json!({"type": "audioInput", "input": band, "on": true}))
        .await;
    ws.wait_state("band feed on", |_, s| {
        let i = input_state(s, &band);
        i["on"] == true && i["device"] == "running"
    })
    .await;
    assert_eq!(input_state(&ws.state, &choir)["device"], "unbound");

    // Again: the inputs are there (identical), the choir's still without a device, which a
    // second import with a device found for it now binds.
    let mut again = req.clone();
    again["audioInputs"] = json!([input(&choir, "Choir mics", "off")]);
    again["audioInputBindings"] =
        json!([{"input": choir, "source": {"type": "device", "name": "test-sine:331"}}]);
    let r = http(addr, "POST", "/api/v1/looks/import/apply", &[], Some(again)).await;
    let a = r.json();
    assert_eq!(a["same"].as_u64(), Some(1), "{a}");
    assert!(a.get("noDevice").is_none(), "{a}");
    let list = get_json(addr, "/api/v1/audio-inputs").await;
    let choir_entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == choir.as_str())
        .unwrap();
    assert_eq!(choir_entry["source"]["name"], "test-sine:331", "{list}");
}
