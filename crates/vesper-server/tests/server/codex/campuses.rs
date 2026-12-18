//! Sharing media between campuses (`GET`/`PUT /codex/library/sharing`, `POST
//! …/sharing/attach`, `GET /codex/library/ready`, `POST /codex/library/fetch`): two Codexes, each
//! with its own media library, sharing a plain folder as the place (IDN's library
//! sync). A published collection is taken at the other campus with the same item ids and
//! arrives there as a bin; two-way changes travel; a file changed at both campuses while one
//! is away needs a choice at both, and a choice settles it; on-demand lists the other
//! campus's items as not here, "Fetch now" and a pin fetch them, an unpinned item stays
//! listed; readiness counts; a file over the size limit is fetched on request or when pinned
//! (Beta67), a recording or an export can't be pinned; two attaches at once attach once;
//! pinning and fetching are operators', reading the settings any client's. On the library
//! host's own sync calls (Beta68). Synthetic pictures only.

use super::media::{create_upload, finish, noise_png, put_chunk, sha_hex};
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};
use vesper_server::codex::Server as _;
use vesper_server::codex::content_publish;
use vesper_server::codex::content_sets as cs;
use vesper_server::{RunningServer, ServerConfig, start};

/// One wait for the library's sync: a change is sent within 5 s, the place looked at every
/// 15 s, files after the index.
const SYNC_WAIT: Duration = Duration::from_secs(150);

async fn start_plain(fx: &Fixture) -> RunningServer {
    start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: vesper_server::site::SiteConfig::off(),
        ..ServerConfig::new(&fx.dir)
    })
    .await
    .expect("server starts")
}

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

async fn main_collection(addr: SocketAddr) -> String {
    get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Saves the sharing settings, with campus sync on unless `body` says otherwise.
async fn put_sharing(addr: SocketAddr, mut body: Value) -> Value {
    if body.get("enabled").is_none() {
        body["enabled"] = json!(true);
    }
    let r = http(
        addr,
        "PUT",
        "/api/v1/codex/library/sharing",
        &[],
        Some(body),
    )
    .await;
    ok(&r, 200, "put the sharing settings")
}

async fn sharing(addr: SocketAddr) -> Value {
    let r = http(addr, "GET", "/api/v1/codex/library/sharing", &[], None).await;
    ok(&r, 200, "the sharing status")
}

fn place(dir: &Path) -> Value {
    json!({"kind": "folder", "path": dir.display().to_string()})
}

/// A bin "Stills" in folder "Seasons" of the active collection, with `n` synthetic pictures:
/// the library items' ids, in order.
async fn bin_with_pictures(addr: SocketAddr, collection: &str, n: u32, seed: u32) -> Vec<String> {
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins",
        &[],
        Some(json!({"name": "Stills", "folder": ["Seasons"]})),
    )
    .await;
    let bin = ok(&r, 201, "create the bin")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut items = Vec::new();
    for i in 0..n {
        let png = noise_png(64, 48, seed + i);
        let r = create_upload(
            addr,
            json!({"collection": collection, "name": format!("Still {}.png", seed + i),
                   "size": png.len(), "sha256": sha_hex(&png), "bin": bin}),
        )
        .await;
        let id = ok(&r, 201, "create")["id"].as_str().unwrap().to_string();
        ok(
            &put_chunk(addr, &id, &png, 0, png.len() as u64).await,
            200,
            "chunk",
        );
        let f = ok(&finish(addr, &id, None).await, 201, "finish");
        items.push(f["asset"]["location"]["id"].as_str().unwrap().to_string());
    }
    items
}

/// Waits (up to [`SYNC_WAIT`]) for `check` to give something; says `what` and the last state
/// otherwise.
macro_rules! until {
    ($what:expr, $check:expr) => {{
        let deadline = Instant::now() + SYNC_WAIT;
        loop {
            let (got, state) = $check;
            if let Some(v) = got {
                break v;
            }
            assert!(Instant::now() < deadline, "{}: {}", $what, state);
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }};
}

/// The set the media library syncs for collection `c`, as `GET …/sharing` lists it.
fn shared_of<'a>(s: &'a Value, c: &str) -> Option<&'a Value> {
    s["shared"]
        .as_array()?
        .iter()
        .find(|x| x["collection"] == c)
}

/// The manual bins of collection `c` on `server`: (name, folder, library item ids in order).
fn bins_of(server: &RunningServer, c: &str) -> Vec<(String, Vec<String>, Vec<String>)> {
    let sh = server.shared.codex_server();
    let Some(content) = sh.collection_content(c.parse().unwrap()) else {
        return Vec::new();
    };
    content
        .media_bins
        .iter()
        .filter_map(|b| {
            let model::MediaBinKind::Manual { items } = &b.kind else {
                return None;
            };
            let ids = items
                .iter()
                .filter_map(|i| match &content.assets.get(&i.trigger.asset)?.location {
                    model::AssetLocation::Library { id, .. } => Some(id.clone()),
                    _ => None,
                })
                .collect();
            Some((b.name.clone(), b.folder.clone(), ids))
        })
        .collect()
}

/// Campus A publishes its collection with a bin; campus B takes it: its collection and bin
/// arrive under a new collection, `items` with their ids. B's id of that collection.
async fn publish_and_take(
    a: &RunningServer,
    b: &RunningServer,
    place_dir: &Path,
    a_mode: &str,
    b_mode: &str,
    b_keep_files: &str,
) -> (String, String, Vec<String>) {
    let main_a = main_collection(a.addr).await;
    let items = bin_with_pictures(a.addr, &main_a, 2, 11).await;
    let s = put_sharing(
        a.addr,
        json!({"place": place(place_dir), "campusName": "North",
               "collections": [{"collection": main_a, "mode": a_mode}]}),
    )
    .await;
    assert_eq!(s["settings"]["campusName"], "North");
    let set = until!("A shares its collection's set", {
        let s = sharing(a.addr).await;
        let got = shared_of(&s, &main_a)
            .filter(|x| x["mode"] == a_mode)
            .and_then(|x| x["set"].as_str().map(str::to_owned));
        (got.filter(|_| s["connected"] == true), s)
    });
    put_sharing(
        b.addr,
        json!({"place": place(place_dir), "campusName": "South", "keepFiles": b_keep_files}),
    )
    .await;
    let offered = until!("B sees A's collection as available", {
        let s = sharing(b.addr).await;
        let got = s["available"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["set"] == set.as_str())
            .cloned();
        (got, s)
    });
    // (The place says how many campuses share it, not which.)
    assert_eq!(offered["campuses"], 1, "{offered}");
    // Offered by its name, never by its id.
    assert_ne!(offered["name"], set.as_str(), "{offered}");
    // An unknown set, a bad mode: refused plainly.
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/sharing/attach",
        &[],
        Some(json!({"set": "0000000000000000"})),
    )
    .await;
    assert_eq!(r.status, 404, "{}", String::from_utf8_lossy(&r.body));
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/sharing/attach",
        &[],
        Some(json!({"set": set, "mode": "publish"})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    // Two attaches at once (two admins clicking "Take"): attached once, one collection made.
    let before = get_json(b.addr, "/api/v1/codex/collections")
        .await
        .as_array()
        .unwrap()
        .len();
    let attach = || {
        http(
            b.addr,
            "POST",
            "/api/v1/codex/library/sharing/attach",
            &[],
            Some(json!({"set": set, "mode": b_mode})),
        )
    };
    let (r1, r2) = tokio::join!(attach(), attach());
    let (won, lost) = if r1.status == 200 { (r1, r2) } else { (r2, r1) };
    let s = ok(&won, 200, "attach");
    assert!(
        lost.status == 409 || lost.status == 404,
        "the other attach at once: {} {}",
        lost.status,
        String::from_utf8_lossy(&lost.body)
    );
    let after = get_json(b.addr, "/api/v1/codex/collections")
        .await
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after, before + 1, "one collection made for the attach");
    let taken = s["shared"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["set"] == set.as_str())
        .unwrap_or_else(|| panic!("the taken set isn't shared on B: {s}"));
    let c_b = taken["collection"].as_str().unwrap().to_string();
    assert_eq!(taken["mode"], b_mode, "{taken}");
    // A new collection named like A's.
    let summaries = get_json(b.addr, "/api/v1/codex/collections").await;
    let name_a = get_json(a.addr, "/api/v1/codex/collections").await;
    let name_of = |all: &Value, c: &str| -> String {
        all.as_array()
            .unwrap()
            .iter()
            .find(|x| x["collection"]["id"] == c)
            .map(|x| x["collection"]["name"].as_str().unwrap().to_string())
            .unwrap_or_default()
    };
    assert_eq!(
        name_of(&summaries, &c_b),
        name_of(&name_a, &main_a),
        "offered as {offered}"
    );
    // Attached once only.
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/sharing/attach",
        &[],
        Some(json!({"set": set, "mode": b_mode})),
    )
    .await;
    assert!(
        r.status == 409 || r.status == 404,
        "{} {}",
        r.status,
        String::from_utf8_lossy(&r.body)
    );
    // The bin arrives with A's items, same ids, same order, in its folder.
    until!("A's bin arrives at B as a bin of the taken collection", {
        let bins = bins_of(b, &c_b);
        let got = bins
            .iter()
            .find(|(n, f, ids)| n == "Stills" && f == &vec!["Seasons".to_string()] && *ids == items)
            .map(|_| ());
        (got, format!("{bins:?}"))
    });
    (main_a, c_b, items)
}

/// Campus sync is a switch, off by default (owner, 2026-12-17): while it is off the saved
/// place and modes are kept and shown, nothing is synced, and nothing is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn campus_sync_is_off_until_switched_on() {
    let fx = fixture("campus-switch");
    let place_dir = fx.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let a = start_plain(&fx).await;
    let c = main_collection(a.addr).await;

    let st = sharing(a.addr).await;
    assert_eq!(st["settings"]["enabled"], false, "{st}");

    // Saved while off: kept as saved, not applied.
    let body = json!({"enabled": false, "place": place(&place_dir), "campusName": "North",
        "collections": [{"collection": c, "mode": "publish"}]});
    let st = put_sharing(a.addr, body.clone()).await;
    assert_eq!(st["settings"]["enabled"], false, "{st}");
    assert_eq!(st["settings"]["place"], place(&place_dir), "{st}");
    assert_eq!(st["settings"]["collections"][0]["mode"], "publish", "{st}");
    assert_eq!(st["connected"], false, "{st}");
    assert_eq!(st["shared"], json!([]), "{st}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let st = sharing(a.addr).await;
    assert_eq!(st["connected"], false, "{st}");
    assert_eq!(st["shared"], json!([]), "{st}");

    // Nothing is taken while it is off.
    let r = http(
        a.addr,
        "POST",
        "/api/v1/codex/library/sharing/attach",
        &[],
        Some(json!({"set": "no-such-set", "mode": "take"})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("campus sync is off"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    // Switched on: the same settings are applied.
    let mut on = body;
    on["enabled"] = json!(true);
    put_sharing(a.addr, on).await;
    let mut connected = false;
    for _ in 0..40 {
        let st = sharing(a.addr).await;
        if st["connected"] == true && st["shared"].as_array().is_some_and(|s| s.len() == 1) {
            connected = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(connected, "{}", sharing(a.addr).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_published_collection_is_taken_with_the_same_ids_as_a_bin() {
    let (fx_a, fx_b) = (fixture("campus-a"), fixture("campus-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);

    // Settings refused plainly: a place that isn't a folder, an unknown collection.
    let r = http(
        a.addr,
        "PUT",
        "/api/v1/codex/library/sharing",
        &[],
        Some(json!({"place": {"kind": "folder", "path": place_dir.join("none").display().to_string()}})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(
        r.json()["error"]["field"],
        "place",
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    let (_, c_b, items) = publish_and_take(&a, &b, &place_dir, "publish", "take", "all").await;
    // Every file kept: the files come too.
    until!("the taken items' files reach B", {
        let all = items
            .iter()
            .all(|id| b.shared.library.item(id).is_some_and(|f| f.local));
        (
            all.then_some(()),
            format!(
                "{:?}",
                items
                    .iter()
                    .map(|i| b.shared.library.item(i))
                    .collect::<Vec<_>>()
            ),
        )
    });
    let ready = get_json(
        b.addr,
        &format!("/api/v1/codex/library/ready?collection={c_b}"),
    )
    .await;
    assert_eq!(ready["items"], 2, "{ready}");
    assert_eq!(ready["boxes"][0]["codex"], true, "{ready}");
    assert_eq!(ready["boxes"][0]["local"], 2, "{ready}");
    assert_eq!(ready["boxes"][0]["notLocal"], 0, "{ready}");
    // A playlist that isn't there, nothing asked: refused.
    let r = http(b.addr, "GET", "/api/v1/codex/library/ready", &[], None).await;
    assert_eq!(r.status, 400);
    let s = sharing(b.addr).await;
    let st = shared_of(&s, &c_b).expect("shared on B");
    assert!(
        st["campuses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "North"),
        "{s}"
    );
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changes_travel_both_ways_and_one_made_at_both_campuses_needs_a_choice() {
    let (fx_a, fx_b) = (fixture("campus2-a"), fixture("campus2-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (x, y) = (items[0].clone(), items[1].clone());
    let srv_a = a.shared.library.server().unwrap();
    let srv_b = b.shared.library.server().unwrap();

    // Two-way: a title given at B reaches A.
    srv_b.set_info(&y, "Given at South", &[]).unwrap();
    until!("B's change reaches A", {
        let t = srv_a.item(&y).map(|i| i.title).unwrap_or_default();
        ((t == "Given at South").then_some(()), t)
    });

    // B away (no place): both change item x meanwhile.
    put_sharing(
        b.addr,
        json!({"place": {"kind": "none"}, "campusName": "South",
               "collections": [{"collection": c_b, "mode": "both"}]}),
    )
    .await;
    srv_a.set_info(&x, "Changed at North", &[]).unwrap();
    srv_b.set_info(&x, "Changed at South", &[]).unwrap();
    tokio::time::sleep(Duration::from_secs(20)).await;
    put_sharing(
        b.addr,
        json!({"place": place(&place_dir), "campusName": "South",
               "collections": [{"collection": c_b, "mode": "both"}]}),
    )
    .await;
    let needs = |srv: &RunningServer| {
        srv.shared
            .library
            .item_status(&x)
            .map(|s| s.state == protocol::LibraryItemState::NeedsChoice)
            .unwrap_or(false)
    };
    until!(
        "the item changed at both campuses needs a choice at both",
        {
            let both = needs(&a) && needs(&b);
            (
                both.then_some(()),
                format!(
                    "A {:?} / B {:?}; A {} / B {}",
                    a.shared.library.item_status(&x),
                    b.shared.library.item_status(&x),
                    sharing(a.addr).await,
                    sharing(b.addr).await
                ),
            )
        }
    );
    let s = sharing(b.addr).await;
    assert!(
        shared_of(&s, &c_b).unwrap()["needsChoice"]
            .as_u64()
            .unwrap_or(0)
            >= 1,
        "{s}"
    );
    let ready = get_json(
        b.addr,
        &format!("/api/v1/codex/library/ready?collection={c_b}"),
    )
    .await;
    assert_eq!(ready["boxes"][0]["needsChoice"], 1, "{ready}");
    // B takes North's version: settled at both, the same title everywhere.
    let r = http(
        b.addr,
        "POST",
        &format!("/api/v1/codex/library/{x}/choose"),
        &[],
        Some(json!({"theirs": true})),
    )
    .await;
    let now = ok(&r, 200, "choose");
    assert_eq!(now["title"], "Changed at North", "{now}");
    until!("the choice settles it at both campuses", {
        let ta = srv_a.item(&x).map(|i| i.title).unwrap_or_default();
        let tb = srv_b.item(&x).map(|i| i.title).unwrap_or_default();
        let settled = !needs(&a) && !needs(&b) && ta == "Changed at North" && tb == ta;
        (settled.then_some(()), format!("A {ta:?} / B {tb:?}"))
    });
    let _ = main_a;
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_demand_lists_the_other_campus_items_and_fetches_what_is_pinned_or_asked() {
    let (fx_a, fx_b) = (fixture("campus3-a"), fixture("campus3-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let main_a = main_collection(a.addr).await;
    let items = bin_with_pictures(a.addr, &main_a, 2, 31).await;
    // A presentation of A's naming a picture in no bin, bytes B doesn't have: it travels in
    // the presentations' set. (Both campuses' starter background has the same bytes: read
    // back at B it is matched to B's own copy.)
    let (doc_asset, only_a) = {
        let png = noise_png(64, 48, 77);
        let r = create_upload(
            a.addr,
            json!({"collection": main_a, "name": "Only North.png", "size": png.len(),
                   "sha256": sha_hex(&png)}),
        )
        .await;
        let id = ok(&r, 201, "create")["id"].as_str().unwrap().to_string();
        ok(
            &put_chunk(a.addr, &id, &png, 0, png.len() as u64).await,
            200,
            "chunk",
        );
        let f = ok(&finish(a.addr, &id, None).await, 201, "finish");
        let asset: model::MediaAssetId = serde_json::from_value(f["asset"]["id"].clone()).unwrap();
        (
            asset,
            f["asset"]["location"]["id"].as_str().unwrap().to_string(),
        )
    };
    let mut doc = model::Presentation {
        name: "Only North".into(),
        sections: vec![model::Section::new("Verse 1")],
        ..model::Presentation::default()
    };
    let mut slide = model::Slide::new();
    slide
        .actions
        .push(model::SlideAction::media(model::MediaTrigger::new(
            doc_asset,
            model::MediaLayer::Background,
        )));
    doc.sections[0].slides.push(slide);
    let r = http(
        a.addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": doc})),
    )
    .await;
    assert!(
        r.status == 200 || r.status == 201,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    put_sharing(
        a.addr,
        json!({"place": place(&place_dir), "campusName": "North",
               "collections": [{"collection": main_a, "mode": "publish"}]}),
    )
    .await;
    // B's own collection, not kept ready on B (so nothing is pinned before the test says so),
    // takes A's.
    let main_b = main_collection(b.addr).await;
    put_sharing(
        b.addr,
        json!({"place": place(&place_dir), "campusName": "South", "keepFiles": "pinnedOrUsed",
               "collections": [{"collection": main_b, "mode": "notShared", "keepReady": false}]}),
    )
    .await;
    let set = until!("B sees A's collection as available", {
        let s = sharing(b.addr).await;
        let got = s["available"]
            .as_array()
            .unwrap()
            .first()
            .and_then(|x| x["set"].as_str().map(str::to_owned));
        (got, s)
    });
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/sharing/attach",
        &[],
        Some(json!({"set": set, "collection": main_b})),
    )
    .await;
    let s = ok(&r, 200, "attach");
    let c_b = s["shared"][0]["collection"].as_str().unwrap().to_string();
    assert_eq!(c_b, main_b, "{s}");
    assert_eq!(s["settings"]["collections"][0]["keepReady"], false, "{s}");
    // Not kept ready on B: nothing pinned.
    let not_ready = json!({"place": place(&place_dir), "campusName": "South",
                           "keepFiles": "pinnedOrUsed",
                           "collections": [{"collection": c_b, "mode": "take", "keepReady": false}]});
    let s = put_sharing(b.addr, not_ready.clone()).await;
    assert_eq!(s["settings"]["keepFiles"], "pinnedOrUsed");
    until!("A's bin arrives at B", {
        let bins = bins_of(&b, &c_b);
        (
            bins.iter().any(|(_, _, ids)| *ids == items).then_some(()),
            format!("{bins:?}"),
        )
    });
    // Listed, not here.
    for id in &items {
        let f = b.shared.library.item(id).expect("listed at B");
        assert!(!f.local, "{id} is here though nothing pins it: {f:?}");
    }
    // A's presentation is read back at B, its picture arrived through the presentations' set
    // (listed at B, in no bin), and it opens.
    let location = |id: model::MediaAssetId| {
        b.shared
            .data()
            .content
            .assets
            .get(&id)
            .map(|a| a.location.clone())
    };
    until!("A's presentation and its picture arrive at B", {
        let named = matches!(location(doc_asset),
            Some(model::AssetLocation::Library { id, .. }) if id == only_a);
        let listed = b.shared.library.item(&only_a).is_some();
        (
            (named && listed).then_some(()),
            format!(
                "{:?} / {:?}",
                location(doc_asset),
                b.shared.library.item(&only_a)
            ),
        )
    });
    assert!(
        bins_of(&b, &c_b)
            .iter()
            .all(|(_, _, ids)| !ids.contains(&only_a)),
        "a document's picture is no bin's"
    );
    let r = http(
        b.addr,
        "GET",
        &format!("/api/v1/presentations/{}", doc.id.0),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // A's starter background, named by A's song: B's own copy (the same bytes), here.
    let theirs_bg = until!("A's song's background is read back at B", {
        let l = location(fx_a.asset.id);
        (l.clone(), format!("{l:?}"))
    });
    let model::AssetLocation::Library { id: bg, .. } = &theirs_bg else {
        panic!("{theirs_bg:?}")
    };
    assert!(
        b.shared.library.item(bg).is_some_and(|f| f.local),
        "{bg}: {:?}",
        b.shared.library.item(bg)
    );
    let ready = get_json(
        b.addr,
        &format!("/api/v1/codex/library/ready?collection={c_b}"),
    )
    .await;
    // B's collection has media of its own too (its starter background, which A's song's
    // background is matched to), which is here; A's two bin pictures are not. (Readiness
    // counts what playlists and bins use: A's presentation's picture is in neither.)
    let all = ready["items"].as_u64().unwrap();
    assert!(all >= 3, "{ready}");
    assert_eq!(ready["boxes"][0]["notLocal"], 2, "{ready}");
    assert_eq!(ready["boxes"][0]["local"], all - 2, "{ready}");
    let mut away: Vec<&str> = ready["boxes"][0]["notReady"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    away.sort();
    let mut expected: Vec<&str> = items.iter().map(String::as_str).collect();
    expected.sort();
    assert_eq!(away, expected, "{ready}");
    // A's presentation's picture came in the documents' media set, not pinned with the
    // content: listed here, its file not copied.
    let doc_pic = until!("A's presentation's picture is listed at B", {
        let f = b.shared.library.item(&only_a);
        (f.clone(), format!("{f:?}"))
    });
    assert!(
        !doc_pic.local,
        "a document's picture fetched with the content: {doc_pic:?}"
    );

    // B edits A's song (its background matched to B's own copy) and publishes it: the
    // documents' media set keeps naming A's item for those bytes, never B's copy.
    let a_bg = match a
        .shared
        .data()
        .content
        .assets
        .get(&fx_a.asset.id)
        .map(|x| x.location.clone())
    {
        Some(model::AssetLocation::Library { id, .. }) => id,
        other => panic!("{other:?}"),
    };
    assert_ne!(&a_bg, bg, "the two campuses' copies are two items");
    let codex_b = fx_b.dir.join("codex");
    let col_b: model::CollectionId = c_b.parse().unwrap();
    let key = content_publish::doc_key(cs::EntryKind::Presentation, fx_a.song.id.0);
    let before = until!("A's song is in B's record", {
        let rec = content_publish::Record::load(&codex_b);
        let d = rec
            .collections
            .get(&col_b)
            .and_then(|c| c.docs.get(&key))
            .map(|d| d.sha256.clone());
        (d.clone(), format!("{d:?}"))
    });
    let r = http(
        b.addr,
        "POST",
        &format!("/api/v1/presentations/{}/edits", fx_a.song.id.0),
        &[],
        Some(json!({"ops": [{"type": "setPresentation", "name": "Renamed at South"}]})),
    )
    .await;
    ok(&r, 200, "edit A's song at B");
    let media_set = until!("B publishes A's song and looks at the documents' media", {
        let rec = content_publish::Record::load(&codex_b);
        let c = rec.collections.get(&col_b);
        let done = c.filter(|c| {
            c.docs
                .get(&key)
                .is_some_and(|d| d.media.is_some() && d.sha256 != before)
                && c.media_wanted.contains(bg.as_str())
                && !c.media_set.is_empty()
        });
        (done.map(|c| c.media_set.clone()), format!("{c:?}"))
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    let in_set = cs::read_set(&b.shared.library, &media_set, &[cs::PART_KIND])
        .unwrap()
        .items;
    assert!(in_set.contains(&a_bg), "{in_set:?}");
    assert!(!in_set.contains(bg), "B's copy added: {in_set:?}");
    let rec = content_publish::Record::load(&codex_b);
    assert!(!rec.collections[&col_b].media_ours.contains(bg.as_str()));

    // "Fetch now" for one item: it comes, the other stays away.
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/fetch",
        &[],
        Some(json!({"items": [items[0]]})),
    )
    .await;
    let f = ok(&r, 200, "fetch now");
    assert_eq!(f["fetching"], 1, "{f}");
    until!("the item asked for is fetched", {
        let got = b.shared.library.item(&items[0]).filter(|f| f.local);
        (
            got.map(|_| ()),
            format!("{:?}", b.shared.library.item(&items[0])),
        )
    });
    assert!(
        !b.shared.library.item(&items[1]).unwrap().local,
        "fetched though not asked for"
    );

    // Kept ready: pinned, so fetched.
    put_sharing(
        b.addr,
        json!({"place": place(&place_dir), "campusName": "South", "keepFiles": "pinnedOrUsed",
               "collections": [{"collection": c_b, "mode": "take", "keepReady": true}]}),
    )
    .await;
    until!("the pinned item is fetched", {
        let got = b.shared.library.item(&items[1]).filter(|f| f.local);
        (
            got.map(|_| ()),
            format!("{:?}", b.shared.library.item(&items[1])),
        )
    });
    // A's presentation's picture is in no playlist or bin: "keep ready" doesn't pin it; asked
    // for, it comes.
    assert!(
        !b.shared.library.item(&only_a).unwrap().local,
        "a document's picture fetched though nothing keeps it ready"
    );
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/fetch",
        &[],
        Some(json!({"items": [only_a]})),
    )
    .await;
    ok(&r, 200, "fetch the document's picture");
    until!("the document's picture is fetched", {
        let got = b.shared.library.item(&only_a).filter(|f| f.local);
        (
            got.map(|_| ()),
            format!("{:?}", b.shared.library.item(&only_a)),
        )
    });
    let ready = get_json(
        b.addr,
        &format!("/api/v1/codex/library/ready?collection={c_b}"),
    )
    .await;
    let away: Vec<_> = ready["boxes"][0]["notReady"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            let id = id.as_str().unwrap();
            let assets: Vec<String> = b
                .shared
                .data()
                .content
                .assets
                .values()
                .filter(|a| matches!(&a.location, model::AssetLocation::Library { id: i, .. } if i == id))
                .map(|a| a.name.clone())
                .collect();
            (b.shared.library.item(id), assets)
        })
        .collect();
    assert_eq!(
        ready["boxes"][0]["local"], ready["items"],
        "{ready} {away:?}"
    );
    assert_eq!(ready["boxes"][0]["notLocal"], 0, "{ready}");
    // Not pinned any more: still listed (let go of only when the disk needs room).
    put_sharing(b.addr, not_ready).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    for id in &items {
        assert!(b.shared.library.item(id).is_some(), "{id} no longer listed");
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Uploads synthetic picture `png` into bin `bin` of collection `collection` (in chunks): its
/// library item's id.
async fn upload_into(
    addr: SocketAddr,
    collection: &str,
    bin: &str,
    name: &str,
    png: &[u8],
) -> String {
    let r = create_upload(
        addr,
        json!({"collection": collection, "name": name, "size": png.len(),
               "sha256": sha_hex(png), "bin": bin}),
    )
    .await;
    let id = ok(&r, 201, "create")["id"].as_str().unwrap().to_string();
    const CHUNK: usize = 512 * 1024;
    for (i, part) in png.chunks(CHUNK).enumerate() {
        let r = put_chunk(addr, &id, part, (i * CHUNK) as u64, png.len() as u64).await;
        ok(&r, 200, "chunk");
    }
    let f = ok(&finish(addr, &id, None).await, 201, "finish");
    f["asset"]["location"]["id"].as_str().unwrap().to_string()
}

/// The sync's size limit (Beta67): a file over the taking campus's limit arrives as an entry
/// only ("fetch on request": `tooBig`, with its size) while a small one comes by itself; a pin
/// by hand fetches it; a limit over IDN's most is refused; a recording can't be pinned (never
/// synced between campuses).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_over_the_size_limit_is_fetched_on_request_or_when_pinned() {
    let (fx_a, fx_b) = (fixture("campus4-a"), fixture("campus4-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let main_a = main_collection(a.addr).await;
    let r = http(
        a.addr,
        "POST",
        "/api/v1/media-bins",
        &[],
        Some(json!({"name": "Mixed"})),
    )
    .await;
    let bin = ok(&r, 201, "create the bin")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let small_png = noise_png(64, 48, 41);
    let big_png = noise_png(800, 600, 42);
    assert!(big_png.len() > 1024 * 1024, "{}", big_png.len());
    let small = upload_into(a.addr, &main_a, &bin, "Small still.png", &small_png).await;
    let big = upload_into(a.addr, &main_a, &bin, "Big still.png", &big_png).await;
    put_sharing(
        a.addr,
        json!({"place": place(&place_dir), "campusName": "North",
               "collections": [{"collection": main_a, "mode": "publish"}]}),
    )
    .await;

    // B: every file kept, but nothing over 1 MB by itself; its collection not kept ready.
    let main_b = main_collection(b.addr).await;
    let r = http(
        b.addr,
        "PUT",
        "/api/v1/codex/library/sharing",
        &[],
        Some(json!({"place": place(&place_dir), "syncMaxMb": 2_000_000})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["error"]["field"], "syncMaxMb");
    let s = put_sharing(
        b.addr,
        json!({"place": place(&place_dir), "campusName": "South", "syncMaxMb": 1,
               "collections": [{"collection": main_b, "mode": "notShared", "keepReady": false}]}),
    )
    .await;
    assert_eq!(s["settings"]["syncMaxMb"], 1, "{s}");
    let srv_b = b.shared.library.server().unwrap();
    assert_eq!(srv_b.space()["sync_max_mb"], 1, "{}", srv_b.space());
    let set = until!("B sees A's collection as available", {
        let s = sharing(b.addr).await;
        let got = s["available"]
            .as_array()
            .unwrap()
            .first()
            .and_then(|x| x["set"].as_str().map(str::to_owned));
        (got, s)
    });
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/sharing/attach",
        &[],
        Some(json!({"set": set, "collection": main_b})),
    )
    .await;
    ok(&r, 200, "attach");

    // The small file comes by itself; the big one is listed, too big, with its size.
    until!("the small file reaches B", {
        let got = b.shared.library.item(&small).filter(|f| f.local);
        (
            got.map(|_| ()),
            format!("{:?}", b.shared.library.item(&small)),
        )
    });
    let st = until!("the big file is listed at B as too big", {
        let st = b.shared.library.item_status(&big);
        (st.clone().filter(|s| s.too_big), format!("{st:?}"))
    });
    assert_eq!(st.state, protocol::LibraryItemState::NotLocal);
    assert_eq!(st.size, Some(big_png.len() as u64));
    assert!(!st.pinned);
    // Not fetched by itself meanwhile.
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert!(
        !b.shared.library.item(&big).unwrap().local,
        "fetched by itself"
    );
    let ready = get_json(
        b.addr,
        &format!("/api/v1/codex/library/ready?collection={main_b}"),
    )
    .await;
    // (B's own media, its starter background, is here as well.)
    let all = ready["items"].as_u64().unwrap();
    assert_eq!(ready["boxes"][0]["local"], all - 1, "{ready}");
    assert_eq!(ready["boxes"][0]["notLocal"], 1, "{ready}");
    assert_eq!(ready["boxes"][0]["tooBig"], 1, "{ready}");

    // Pinned by hand: fetched, and said pinned.
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/pin",
        &[],
        Some(json!({"items": [big], "pin": true})),
    )
    .await;
    assert_eq!(ok(&r, 200, "pin")["pinned"], 1);
    until!("the pinned big file is fetched", {
        let got = b.shared.library.item(&big).filter(|f| f.local);
        (
            got.map(|_| ()),
            format!("{:?}", b.shared.library.item_status(&big)),
        )
    });
    let st = b.shared.library.item_status(&big).unwrap();
    assert!(st.pinned && !st.too_big, "{st:?}");
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/pin",
        &[],
        Some(json!({"items": [big], "pin": false})),
    )
    .await;
    assert_eq!(ok(&r, 200, "unpin")["pinned"], 0);

    // An item the library doesn't have, a recording: refused.
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/pin",
        &[],
        Some(json!({"items": ["00000000000000aa"], "pin": true})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    let take = srv_b.dir().join("Recordings").join("Synthetic take");
    std::fs::create_dir_all(&take).unwrap();
    std::fs::write(
        take.join("session.json"),
        br#"{"rate": 48000, "tracks": []}"#,
    )
    .unwrap();
    srv_b.rescan();
    let rec = until!("the synthetic recording is an item", {
        let got = srv_b
            .catalog()
            .items
            .into_iter()
            .find(|i| i.kind == "recording")
            .map(|i| i.id);
        (got, "no recording item".to_string())
    });
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/pin",
        &[],
        Some(json!({"items": [rec], "pin": true})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("recording"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    // A file in the library's Exports folder stays at its campus (Beta68): refused too.
    let exports = srv_b.dir().join("Exports");
    std::fs::create_dir_all(&exports).unwrap();
    std::fs::write(exports.join("Synthetic mix.png"), noise_png(32, 24, 43)).unwrap();
    srv_b.rescan();
    let export = until!("the synthetic export is an item", {
        let got = srv_b.id_of("Exports/Synthetic mix.png");
        (got, "no export item".to_string())
    });
    assert!(srv_b.item(&export).unwrap().local_only);
    let r = http(
        b.addr,
        "POST",
        "/api/v1/codex/library/pin",
        &[],
        Some(json!({"items": [export], "pin": true})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("Exports"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Pinning by hand and "Fetch now" are operators' (a refusal audited); the sharing settings
/// are read by any paired client, without an audit line per read (Oriel polls them every few
/// seconds while Settings ▸ Campuses is open), and saved by admins only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pinning_and_fetching_are_for_operators_and_any_client_reads_the_settings() {
    use crate::site::call;
    let fx = fixture("campus-roles");
    let server = start_with_site(&fx, false, vesper_server::site::SiteConfig::loopback()).await;
    let addr = server.addr;
    let pair = async |name: &str| -> String {
        let r = call(
            addr,
            "POST",
            "/api/v1/pair",
            None,
            Some(json!({"code": server.pairing_code(), "clientName": name})),
        )
        .await;
        ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
    };
    let a = pair("Booth").await;
    for (name, role) in [("root", "admin"), ("alice", "operator")] {
        let r = call(
            addr,
            "PUT",
            &format!("/api/v1/site/users/{name}"),
            Some(&a),
            Some(json!({"role": role, "password": format!("{name}-password")})),
        )
        .await;
        ok(&r, 200, "add user");
    }
    // Access "users": a session has its user's role; a PC nobody signed in on is a viewer.
    let r = call(
        addr,
        "POST",
        "/api/v1/site/setup",
        Some(&a),
        Some(json!({"access": "users"})),
    )
    .await;
    ok(&r, 200, "users");
    let signed_in = async |user: &str| -> String {
        let t = pair(user).await;
        let r = call(
            addr,
            "POST",
            "/api/v1/site/session",
            Some(&t),
            Some(json!({"user": user, "password": format!("{user}-password")})),
        )
        .await;
        let s = ok(&r, 200, "sign in");
        format!("{t}#{}", s["session"].as_str().unwrap())
    };
    let root = signed_in("root").await;
    let alice = signed_in("alice").await;
    let viewer = pair("Lobby").await;

    let pin = json!({"items": ["00000000000000aa"], "pin": true});
    let fetch = json!({"items": ["00000000000000aa"]});
    for (path, body) in [
        ("/api/v1/codex/library/pin", &pin),
        ("/api/v1/codex/library/fetch", &fetch),
    ] {
        let r = call(addr, "POST", path, Some(&viewer), Some(body.clone())).await;
        assert_eq!(
            r.status,
            403,
            "a viewer: {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
        let r = call(addr, "POST", path, Some(&alice), Some(body.clone())).await;
        assert_ne!(
            r.status,
            403,
            "an operator: {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    // Read by anyone, as often as asked; saved by admins only.
    for _ in 0..3 {
        let r = call(
            addr,
            "GET",
            "/api/v1/codex/library/sharing",
            Some(&viewer),
            None,
        )
        .await;
        ok(&r, 200, "a viewer reads the sharing settings");
    }
    let r = call(
        addr,
        "PUT",
        "/api/v1/codex/library/sharing",
        Some(&alice),
        Some(json!({"campusName": "North"})),
    )
    .await;
    assert_eq!(
        r.status,
        403,
        "an operator saves: {}",
        String::from_utf8_lossy(&r.body)
    );
    let r = call(addr, "GET", "/api/v1/site/audit?n=500", Some(&root), None).await;
    let audit = ok(&r, 200, "audit");
    let entries = audit.as_array().unwrap();
    for action in ["codex.pinMedia", "codex.fetchMedia"] {
        assert!(
            entries
                .iter()
                .any(|e| e["action"] == action && e["ok"] == false),
            "{action} refused, audited: {audit}"
        );
    }
    assert!(
        !entries
            .iter()
            .any(|e| e["action"] == "codex.librarySharing"),
        "no audit line per read: {audit}"
    );
    server.shutdown().await.unwrap();
}
