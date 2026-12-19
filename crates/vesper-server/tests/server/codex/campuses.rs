//! Sharing media between campuses (`GET`/`PUT /codex/library/sharing`, `POST
//! …/sharing/attach`, `GET /codex/library/ready`, `POST /codex/library/fetch`): two Codexes, each
//! with its own media library, sharing a plain folder as the place (IDN's library
//! sync). A published collection is taken at the other campus with the same item ids and
//! arrives there as a bin; two-way changes travel; a file changed at both campuses while one
//! is away needs a choice at both, and a choice settles it; on-demand lists the other
//! campus's items as not here, "Fetch now" and a pin fetch them, an unpinned item stays
//! listed; readiness counts; a file over the size limit is fetched on request or when pinned
//! (Beta67), a recording or an export can't be pinned; two attaches at once attach once;
//! pinning and fetching are operators', reading the settings any client's; a collection whose
//! playlists alone are shared sends the media they use with them. On the library host's own
//! sync calls (Beta68). Synthetic pictures and tones only.

use super::media::{create_upload, finish, noise_png, put_chunk, sha_hex};
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};
use vesper_server::codex::Server as _;
use vesper_server::codex::content_file::{ContentFile, ContentFormat};
use vesper_server::codex::content_publish;
use vesper_server::codex::content_sets as cs;
use vesper_server::{RunningServer, ServerConfig, start};

/// One wait for the library's sync: a change is sent within 5 s, the place looked at every
/// 15 s, files after the index.
pub(super) const SYNC_WAIT: Duration = Duration::from_secs(150);

pub(super) async fn start_plain(fx: &Fixture) -> RunningServer {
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

pub(super) fn ok(r: &Resp, status: u16, what: &str) -> Value {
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
/// otherwise. With campuses first (`until!(&[&a, &b]; what, check)`): between two looks, one
/// round of their sync ([`sync_round`]) instead of a fixed wait.
macro_rules! until {
    ($campuses:expr; $what:expr, $check:expr) => {{
        let deadline = Instant::now() + SYNC_WAIT;
        loop {
            let (got, state) = $check;
            if let Some(v) = got {
                break v;
            }
            assert!(Instant::now() < deadline, "{}: {}", $what, state);
            sync_round($campuses).await;
        }
    }};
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

/// Whether IDN's sync state `v` (`sync_now`'s answer) has nothing on its way: no synced set
/// with `to_send` or anything `fetching` (a count, or a list).
fn quiet(v: &Value) -> bool {
    v["sets"].as_array().into_iter().flatten().all(|s| {
        s["to_send"].as_bool() != Some(true)
            && match &s["fetching"] {
                Value::Number(n) => n.as_u64() == Some(0),
                Value::Array(a) => a.is_empty(),
                _ => true,
            }
    })
}

/// One round of the campuses' sync: IDN's `sync_now` at each in turn (an index pass and a
/// files pass at once, waited for). Whether every one answered with nothing on its way.
pub(super) async fn sync_round(campuses: &[&RunningServer]) -> (bool, Vec<String>) {
    let mut all = true;
    let mut states = Vec::new();
    for c in campuses {
        let Some(srv) = c.shared.library.server() else {
            all = false;
            continue;
        };
        let r = tokio::task::spawn_blocking(move || srv.sync_now(Duration::from_secs(30)))
            .await
            .unwrap();
        match r {
            Ok(v) => {
                all &= quiet(&v);
                states.push(v.to_string());
            }
            Err(e) => {
                // (No place yet, a pass failed or not done in time: asked again.)
                all = false;
                states.push(e);
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
    (all, states)
}

/// Settles the campuses' sync as IDN says: each asked in turn ([`sync_round`]) until two
/// rounds running find nothing to send and nothing fetching at all of them.
pub(super) async fn settle(campuses: &[&RunningServer]) {
    let deadline = Instant::now() + SYNC_WAIT;
    let mut rounds = 0;
    while rounds < 2 {
        let (all, states) = sync_round(campuses).await;
        rounds = if all { rounds + 1 } else { 0 };
        assert!(
            Instant::now() < deadline,
            "the campuses' sync never settled: {states:?}"
        );
    }
}

/// The set the media library syncs for collection `c`, as `GET …/sharing` lists it.
fn shared_of<'a>(s: &'a Value, c: &str) -> Option<&'a Value> {
    s["shared"]
        .as_array()?
        .iter()
        .find(|x| x["collection"] == c)
}

/// The manual bins of collection `c` on `server`: (name, folder, library item ids in order).
pub(super) fn bins_of(server: &RunningServer, c: &str) -> Vec<(String, Vec<String>, Vec<String>)> {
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
pub(super) async fn publish_and_take(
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
    let offered = until!(&[a, b]; "B sees A's collection as available", {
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
    until!(&[a, b]; "A's bin arrives at B as a bin of the taken collection", {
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
    until!(&[&a, &b]; "the taken items' files reach B", {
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

/// Now, in Unix ms.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// Renames A's song at campus `server` (data in `dir`; the song in its collection `c`) and
/// waits until that Codex has published the edit to the song's entry.
async fn rename_song(server: &RunningServer, dir: &Path, fx_a: &Fixture, c: &str, name: &str) {
    let codex = dir.join("codex");
    let col: model::CollectionId = c.parse().unwrap();
    let key = content_publish::doc_key(cs::EntryKind::Presentation, fx_a.song.id.0);
    let sha = |codex: &Path| {
        content_publish::Record::load(codex)
            .collections
            .get(&col)
            .and_then(|c| c.docs.get(&key))
            .map(|d| d.sha256.clone())
    };
    let before = until!("the song is published", {
        let s = sha(&codex);
        (s.clone(), format!("{s:?}"))
    });
    let r = http(
        server.addr,
        "POST",
        &format!("/api/v1/presentations/{}/edits", fx_a.song.id.0),
        &[],
        Some(json!({"ops": [{"type": "setPresentation", "name": name}]})),
    )
    .await;
    ok(&r, 200, "rename the song");
    until!("the rename is published", {
        let s = sha(&codex);
        (s.clone().filter(|s| *s != before), format!("{s:?}"))
    });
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
    until!(&[&a, &b]; "B's change reaches A", {
        let t = srv_a.item(&y).map(|i| i.title).unwrap_or_default();
        ((t == "Given at South").then_some(()), t)
    });

    // A's song read back at B first.
    let key = content_publish::doc_key(cs::EntryKind::Presentation, fx_a.song.id.0);
    let col_b: model::CollectionId = c_b.parse().unwrap();
    until!(&[&a, &b]; "A's song is in B's record", {
        let rec = content_publish::Record::load(&fx_b.dir.join("codex"));
        let d = rec.collections.get(&col_b).and_then(|c| c.docs.get(&key)).cloned();
        (d.clone().map(|_| ()), format!("{d:?}"))
    });

    // B shows the taken collection (its edits go there).
    let r = http(
        b.addr,
        "PUT",
        "/api/v1/codex/assignment",
        &[],
        Some(json!({"collection": c_b})),
    )
    .await;
    ok(&r, 200, "show the taken collection at B");

    // B away (no place): both change item x meanwhile.
    put_sharing(
        b.addr,
        json!({"place": {"kind": "none"}, "campusName": "South",
               "collections": [{"collection": c_b, "mode": "both"}]}),
    )
    .await;
    srv_a.set_info(&x, "Changed at North", &[]).unwrap();
    srv_b.set_info(&x, "Changed at South", &[]).unwrap();
    // …and A's song, renamed at both (each Codex publishes its edit to the song's entry).
    let t0 = now_ms();
    rename_song(&a, &fx_a.dir, &fx_a, &main_a, "Named at North").await;
    rename_song(&b, &fx_b.dir, &fx_a, &c_b, "Named at South").await;
    // A's changes sent (B has no place meanwhile).
    settle(&[&a]).await;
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
        &[&a, &b];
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
    until!(&[&a, &b]; "the choice settles it at both campuses", {
        let ta = srv_a.item(&x).map(|i| i.title).unwrap_or_default();
        let tb = srv_b.item(&x).map(|i| i.title).unwrap_or_default();
        let settled = !needs(&a) && !needs(&b) && ta == "Changed at North" && tb == ta;
        (settled.then_some(()), format!("A {ta:?} / B {tb:?}"))
    });
    // The song changed at both: kept twice by IDN, it waits for a choice at A, the other
    // side with the time South made its change.
    let song = fx_a.song.id.0.to_string();
    let ch = until!(&[&a, &b]; "A's song waits for a choice at A", {
        let list = get_json(a.addr, "/api/v1/codex/content/choices").await;
        let got = list["collections"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|c| c["choices"].as_array().into_iter().flatten())
            .find(|c| c["id"] == song.as_str())
            .cloned();
        (got, list.to_string())
    });
    assert_eq!(ch["why"], "conflict", "{ch}");
    assert_eq!(ch["mine"]["name"], "Named at North", "{ch}");
    assert_eq!(ch["theirs"]["name"], "Named at South", "{ch}");
    let at = ch["theirs"]["changedAt"]
        .as_u64()
        .unwrap_or_else(|| panic!("the other side's time: {ch}"));
    assert!(t0 <= at && at <= now_ms(), "{t0} <= {at}: {ch}");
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
    let set = until!(&[&a, &b]; "B sees A's collection as available", {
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
    until!(&[&a, &b]; "A's bin arrives at B", {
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
    until!(&[&a, &b]; "A's presentation and its picture arrive at B", {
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
    let theirs_bg = until!(&[&a, &b]; "A's song's background is read back at B", {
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
    let doc_pic = until!(&[&a, &b]; "A's presentation's picture is listed at B", {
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
    let in_set = until!(
        "A's item for the background is in B's documents' media set",
        {
            let items = cs::read_set(&b.shared.library, &media_set, &[cs::PART_KIND])
                .unwrap()
                .items;
            (
                items.contains(&a_bg).then(|| items.clone()),
                format!("{items:?}"),
            )
        }
    );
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
    until!(&[&a, &b]; "the item asked for is fetched", {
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
    until!(&[&a, &b]; "the pinned item is fetched", {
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
    until!(&[&a, &b]; "the document's picture is fetched", {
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
    settle(&[&a, &b]).await;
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
    let set = until!(&[&a, &b]; "B sees A's collection as available", {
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
    until!(&[&a, &b]; "the small file reaches B", {
        let got = b.shared.library.item(&small).filter(|f| f.local);
        (
            got.map(|_| ()),
            format!("{:?}", b.shared.library.item(&small)),
        )
    });
    let st = until!(&[&a, &b]; "the big file is listed at B as too big", {
        let st = b.shared.library.item_status(&big);
        (st.clone().filter(|s| s.too_big), format!("{st:?}"))
    });
    assert_eq!(st.state, protocol::LibraryItemState::NotLocal);
    assert_eq!(st.size, Some(big_png.len() as u64));
    assert!(!st.pinned);
    // Not fetched by itself meanwhile (the sync settled: its files pass done).
    settle(&[&a, &b]).await;
    assert!(
        !b.shared.library.item(&big).unwrap().local,
        "fetched by itself"
    );
    // (B's Codex counts the big file once it took A's bin into its collection.)
    let ready = until!(&[&a, &b]; "B's readiness counts the big file", {
        let ready = get_json(
            b.addr,
            &format!("/api/v1/codex/library/ready?collection={main_b}"),
        )
        .await;
        (
            (ready["boxes"][0]["tooBig"] == 1).then(|| ready.clone()),
            ready.to_string(),
        )
    });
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
    until!(&[&a, &b]; "the pinned big file is fetched", {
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

/// Bin "Stills" of collection `c` on `server`: its id and its items (bin item id, library
/// item id), in order.
pub(super) fn stills(
    server: &RunningServer,
    c: &str,
) -> (model::MediaBinId, Vec<(String, String)>) {
    let sh = server.shared.codex_server();
    let content = sh
        .collection_content(c.parse().unwrap())
        .expect("the collection");
    let bin = content
        .media_bins
        .iter()
        .find(|b| b.name == "Stills")
        .expect("the bin");
    let model::MediaBinKind::Manual { items } = &bin.kind else {
        panic!("{bin:?}")
    };
    let items = items
        .iter()
        .filter_map(|i| match &content.assets.get(&i.trigger.asset)?.location {
            model::AssetLocation::Library { id, .. } => Some((i.id.0.to_string(), id.clone())),
            _ => None,
        })
        .collect();
    (bin.id, items)
}

/// Takes bin item `item` out of bin `bin` at `server` (`everywhere`: for every campus).
async fn take_out(server: &RunningServer, bin: model::MediaBinId, item: &str, everywhere: bool) {
    let q = if everywhere { "?everywhere=true" } else { "" };
    let r = http(
        server.addr,
        "POST",
        &format!("/api/v1/media-bins/{}/edits{q}", bin.0),
        &[],
        Some(json!({"ops": [{"type": "removeItem", "item": item}]})),
    )
    .await;
    ok(&r, 200, "take the item out of the bin");
}

/// A media item taken out of a bin in a synced collection (IDN Beta72): at this campus only
/// by default (the other campus keeps it in its bin, and nothing puts it back here; IDN's
/// `sync_left` lists it), or at every campus with "everywhere".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bin_item_taken_out_goes_here_only_or_everywhere() {
    let (fx_a, fx_b) = (fixture("campus5-a"), fixture("campus5-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (x, y) = (items[0].clone(), items[1].clone());
    let (bin, in_bin) = stills(&a, &main_a);
    let item_of = |lib: &str| in_bin.iter().find(|(_, l)| l == lib).unwrap().0.clone();
    let bins = vesper_server::codex::bin_sets::Record::load(&fx_a.dir.join("codex"));
    let set = bins.bins[&bin].set.clone();
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let top = bins.collections[&col_a].clone();
    let in_set = |s: &RunningServer| {
        cs::read_set(&s.shared.library, &set, &[cs::PART_KIND])
            .map(|x| x.items)
            .unwrap_or_default()
    };
    let at_b = || {
        bins_of(&b, &c_b)
            .into_iter()
            .find(|(n, ..)| n == "Stills")
            .map(|(_, _, ids)| ids)
            .unwrap_or_default()
    };

    // Here only (the default).
    let asked_at = now_ms();
    take_out(&a, bin, &item_of(&x), false).await;
    until!(&[&a, &b]; "x is out of A's set", {
        let now = in_set(&a);
        ((now == vec![y.clone()]).then_some(()), format!("{now:?}"))
    });
    let taken_at = now_ms();
    settle(&[&a, &b]).await;
    let left = a.shared.library.server().unwrap().sync_left(&top).unwrap();
    assert!(
        left.iter().any(|l| l["what"] == "set_item"
            && l["item"] == x.as_str()
            && l["by"] == "vesper-codex"
            && l["at"]
                .as_u64()
                .is_some_and(|at| asked_at <= at && at <= taken_at)),
        "IDN lists it as taken out here, by the Codex, when it was: {left:?}"
    );
    assert!(
        in_set(&b).contains(&x),
        "B's set keeps it: {:?}",
        in_set(&b)
    );
    assert_eq!(at_b(), items, "B's bin keeps it");
    settle(&[&a, &b]).await;
    let (_, now) = stills(&a, &main_a);
    assert_eq!(
        now.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>(),
        vec![y.clone()],
        "not put back into A's bin"
    );

    // Everywhere: out of B's bin too.
    take_out(&a, bin, &item_of(&y), true).await;
    until!(&[&a, &b]; "y is out of B's bin", {
        let now = at_b();
        ((now == vec![x.clone()]).then_some(()), format!("{now:?} / B's set {:?}", in_set(&b)))
    });
    assert!(stills(&a, &main_a).1.is_empty());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// After a catch-up reset (the set events lost: A's record of its place in them cleared while
/// A is down), a delete made at B for every campus is told from a removal by hand at A (IDN
/// Beta72's `sync_deleted` and `sync_left`): the document of the first goes into A's trash,
/// the second's is published again, in its entry taken again (IDN's `rejoin`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_reset_a_delete_for_every_campus_is_told_from_a_removal_by_hand() {
    let (fx_a, fx_b) = (fixture("campus6-a"), fixture("campus6-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, _) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    let song = content_publish::doc_key(cs::EntryKind::Presentation, fx_a.song.id.0);
    let second = content_publish::doc_key(cs::EntryKind::Presentation, fx_a.second.id.0);
    until!(&[&a, &b]; "A's presentations are in B's record", {
        let rec = content_publish::Record::load(&codex_b);
        let c = rec.collections.get(&col_b);
        let both = c.is_some_and(|c| c.docs.contains_key(&song) && c.docs.contains_key(&second));
        (both.then_some(()), format!("{c:?}"))
    });
    let rec = content_publish::Record::load(&codex_a);
    let top = rec.collections[&col_a].top.clone();
    let (d_song, d_second) = (
        rec.collections[&col_a].docs[&song].clone(),
        rec.collections[&col_a].docs[&second].clone(),
    );

    // A down; B deletes the song for every campus (B's collection shown there).
    a.shutdown().await.unwrap();
    let r = http(
        b.addr,
        "PUT",
        "/api/v1/codex/assignment",
        &[],
        Some(json!({"collection": c_b})),
    )
    .await;
    ok(&r, 200, "show the taken collection at B");
    let r = http(
        b.addr,
        "DELETE",
        &format!("/api/v1/presentations/{}?everywhere=true", fx_a.song.id.0),
        &[],
        None,
    )
    .await;
    ok(&r, 200, "delete the song everywhere at B");
    until!(&[&b]; "B's pass deletes the song's entry", {
        let rec = content_publish::Record::load(&codex_b);
        let gone = !rec.collections[&col_b].docs.contains_key(&song);
        (gone.then_some(()), String::new())
    });
    settle(&[&b]).await;

    // A again, its place in the events forgotten (a reset), its Codex held off (shortly:
    // the lock is every test's) until its library has taken B's delete in and the second's
    // entry was removed by hand at A.
    let held = content_publish::RECORD_LOCK.lock().await;
    let mut rec = content_publish::Record::load(&codex_a);
    rec.seq = None;
    rec.save(&codex_a).unwrap();
    let a = start_plain(&fx_a).await;
    let srv_a = until!(&[&a]; "A's library is open", {
        let s = a.shared.library.server();
        (s.clone(), String::new())
    });
    until!(&[&a]; "IDN says sync deleted the song's entry at A, for every campus", {
        let deleted = srv_a.sync_deleted(&top).unwrap_or_default();
        let got = deleted.iter().any(|r| {
            r["what"] == "entry"
                && r["everywhere"] == true
                && r["id"].as_str().is_some_and(|i| i.ends_with(&d_song.entry))
        });
        (got.then_some(()), format!("{deleted:?}"))
    });
    cs::delete_entries(
        &a.shared.library,
        &d_second.set,
        std::slice::from_ref(&d_second.entry),
        false,
        false,
    )
    .unwrap();
    // (IDN lists it once a pass of the sync has run.)
    until!(&[&a]; "IDN lists the second's entry as taken out at A", {
        let left = srv_a.sync_left(&top).unwrap_or_default();
        let got = left.iter().any(|r| {
            r["what"] == "entry" && r["id"].as_str().is_some_and(|i| i.ends_with(&d_second.entry))
        });
        (got.then_some(()), format!("{left:?}"))
    });
    drop(held);

    until!("A's song goes into the trash", {
        let r = http(
            a.addr,
            "GET",
            &format!("/api/v1/presentations/{}", fx_a.song.id.0),
            &[],
            None,
        )
        .await;
        ((r.status == 404).then_some(()), r.status.to_string())
    });
    until!(
        "A's second presentation is published again, in its entry taken again",
        {
            let rec = content_publish::Record::load(&codex_a);
            let d = rec.collections[&col_a].docs.get(&second).cloned();
            (
                d.as_ref().filter(|d| d.entry == d_second.entry).map(|_| ()),
                format!("{d:?}"),
            )
        }
    );
    // (IDN's `rejoin`: no longer listed as taken out at A.)
    let left = srv_a.sync_left(&top).unwrap_or_default();
    assert!(
        !left.iter().any(|r| r["id"]
            .as_str()
            .is_some_and(|i| i.ends_with(&d_second.entry))),
        "{left:?}"
    );
    let r = http(
        a.addr,
        "GET",
        &format!("/api/v1/presentations/{}", fx_a.second.id.0),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "the second stays at A");
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Waits until `server`'s Codex (data in `codex`) has read its sets' events back past now: a
/// read-back pass, and what it did (a trash, a write), done after this call.
async fn read_past_now(server: &RunningServer, codex: &Path) {
    let since = content_publish::Record::load(codex).seq.unwrap_or(0);
    let now = match cs::catch_up(&server.shared.library, since, None).unwrap() {
        cs::CatchUp::Events { seq, .. } | cs::CatchUp::Reset { seq } => seq,
    };
    until!("the read-back passes now", {
        let seq = {
            let _no_pass = content_publish::RECORD_LOCK.lock().await;
            content_publish::Record::load(codex).seq
        };
        (
            seq.filter(|s| *s >= now).map(|_| ()),
            format!("{seq:?} < {now}"),
        )
    });
}

/// Presentation `id` at `server` (its shown collection): its name, `None` when not there.
async fn name_at(server: &RunningServer, id: uuid::Uuid) -> Option<String> {
    let r = http(
        server.addr,
        "GET",
        &format!("/api/v1/presentations/{id}"),
        &[],
        None,
    )
    .await;
    (r.status == 200).then(|| r.json()["name"].as_str().unwrap_or_default().to_string())
}

/// A choice of `take` for presentation `id` of collection `c` at `server`.
async fn choose_at(server: &RunningServer, id: uuid::Uuid, take: &str, c: &str) -> Resp {
    http(
        server.addr,
        "POST",
        &format!("/api/v1/codex/documents/presentation/{id}/choose"),
        &[],
        Some(json!({"take": take, "collection": c})),
    )
    .await
}

/// Bug run 8 (I1): a document both campuses had, with other content, when their sets met
/// has two entries, each campus's record on its own. Both choosing at once ("mine" at both;
/// "mine" at one and "theirs" at the other) never lose it: the entry with the lower id stays
/// at both campuses, the other goes; nothing goes into a trash.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_entries_chosen_at_both_campuses_at_once_keep_the_document() {
    let (fx_a, fx_b) = (fixture("campus7-a"), fixture("campus7-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, _) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    let songs = [fx_a.song.clone(), fx_a.second.clone()];
    let keys: Vec<String> = songs
        .iter()
        .map(|p| content_publish::doc_key(cs::EntryKind::Presentation, p.id.0))
        .collect();
    until!(&[&a, &b]; "A's presentations are in B's record", {
        let rec = content_publish::Record::load(&codex_b);
        let c = rec.collections.get(&col_b);
        let both = c.is_some_and(|c| keys.iter().all(|k| c.docs.contains_key(k)));
        (both.then_some(()), format!("{c:?}"))
    });
    let r = http(
        b.addr,
        "PUT",
        "/api/v1/codex/assignment",
        &[],
        Some(json!({"collection": c_b})),
    )
    .await;
    ok(&r, 200, "show the taken collection at B");

    // B's own entry for each, with B's content (as B's Codex publishes it), B's record on it
    // and naming A's: as when both campuses had them when their sets met.
    let mut pairs = Vec::new();
    {
        let _no_pass = content_publish::RECORD_LOCK.lock().await;
        let mut rec = content_publish::Record::load(&codex_b);
        for (p, key) in songs.iter().zip(&keys) {
            let d = rec.collections[&col_b].docs[key].clone();
            let mut theirs = p.clone();
            theirs.name = format!("{} (South)", p.name);
            let file =
                ContentFile::of(ContentFormat::Presentation, &theirs, Default::default()).unwrap();
            let w = cs::ContentWrite::of(&file, "south", "Example Collection", None).unwrap();
            let e = cs::make_entry(&b.shared.library, &d.set, &w).unwrap();
            let r = rec
                .collections
                .get_mut(&col_b)
                .unwrap()
                .docs
                .get_mut(key)
                .unwrap();
            r.other = Some(d.entry.clone());
            r.entry = e.id.clone();
            r.item = e.item.clone();
            r.entry_rev = e.rev;
            r.needs_choice = true;
            r.why = Some(content_publish::ChoiceWhy::BothCampuses);
            pairs.push((d.entry.clone(), e.id.clone()));
        }
        rec.save(&codex_b).unwrap();
    }
    // A sees B's entries: each waits for a choice there too.
    until!(&[&a, &b]; "both wait for a choice at A", {
        let rec = content_publish::Record::load(&codex_a);
        let c = rec.collections.get(&col_a);
        let waiting = c.is_some_and(|c| {
            keys.iter().zip(&pairs).all(|(k, (_, eb))| {
                c.docs
                    .get(k)
                    .is_some_and(|d| d.needs_choice && d.other.as_deref() == Some(eb.as_str()))
            })
        });
        (waiting.then_some(()), format!("{c:?}"))
    });

    // Both campuses choose at once.
    let (s, t) = (songs[0].id.0, songs[1].id.0);
    let (r1, r2, r3, r4) = tokio::join!(
        choose_at(&a, s, "mine", &main_a),
        choose_at(&b, s, "mine", &c_b),
        choose_at(&a, t, "mine", &main_a),
        choose_at(&b, t, "theirs", &c_b),
    );
    for (r, what) in [
        (r1, "A mine"),
        (r2, "B mine"),
        (r3, "A mine"),
        (r4, "B theirs"),
    ] {
        ok(&r, 200, what);
    }
    settle(&[&a, &b]).await;

    // Kept at both, in the entry with the lower id; the other gone.
    for ((p, key), (ea, eb)) in songs.iter().zip(&keys).zip(&pairs) {
        let (stays, goes) = if ea < eb { (ea, eb) } else { (eb, ea) };
        until!(&[&a, &b]; "the other entry is gone at both campuses", {
            let gone = [&a, &b].iter().all(|s| {
                cs::entries_by_id(&s.shared.library, std::slice::from_ref(goes))
                    .is_ok_and(|x| x.entries.is_empty())
            });
            (gone.then_some(()), String::new())
        });
        read_past_now(&a, &codex_a).await;
        read_past_now(&b, &codex_b).await;
        for (srv, codex, col) in [(&a, &codex_a, col_a), (&b, &codex_b, col_b)] {
            let d = content_publish::Record::load(codex).collections[&col]
                .docs
                .get(key)
                .cloned();
            assert!(
                d.as_ref()
                    .is_some_and(|d| d.entry == *stays && !d.gone_elsewhere),
                "{}: on the entry that stays ({stays}): {d:?}",
                p.name
            );
            assert!(
                cs::entries_by_id(&srv.shared.library, std::slice::from_ref(stays))
                    .unwrap()
                    .entries
                    .iter()
                    .any(|e| e.id == *stays),
                "{}: the entry that stays",
                p.name
            );
            assert!(
                name_at(srv, p.id.0).await.is_some(),
                "{}: still there, not in the trash",
                p.name
            );
        }
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Bug run 8 (O3): a document deleted "only here" (the other campus keeps it) and put back
/// from the trash takes its entry again (IDN's `rejoin`), never a second one: its edits keep
/// reaching the other campus, and nothing waits for a choice there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_document_deleted_here_only_and_restored_takes_its_entry_again() {
    let (fx_a, fx_b) = (fixture("campus8-a"), fixture("campus8-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, _) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    let second = fx_a.second.id.0;
    let key = content_publish::doc_key(cs::EntryKind::Presentation, second);
    until!(&[&a, &b]; "A's second presentation is in B's record", {
        let rec = content_publish::Record::load(&codex_b);
        let got = rec.collections.get(&col_b).is_some_and(|c| c.docs.contains_key(&key));
        (got.then_some(()), String::new())
    });
    let r = http(
        b.addr,
        "PUT",
        "/api/v1/codex/assignment",
        &[],
        Some(json!({"collection": c_b})),
    )
    .await;
    ok(&r, 200, "show the taken collection at B");
    let d = content_publish::Record::load(&codex_a).collections[&col_a].docs[&key].clone();

    // Deleted at A only here (the default): its entry taken out at A, B keeps it.
    let r = http(
        a.addr,
        "DELETE",
        &format!("/api/v1/presentations/{second}"),
        &[],
        None,
    )
    .await;
    let deleted = ok(&r, 200, "delete here only");
    until!("A's pass takes the entry out", {
        let rec = content_publish::Record::load(&codex_a);
        let gone = !rec.collections[&col_a].docs.contains_key(&key);
        (gone.then_some(()), String::new())
    });
    // Put back at once (IDN lists the entry as taken out only from its next sync pass).
    let trash = deleted["trashEntry"]
        .as_str()
        .unwrap_or_else(|| panic!("a trash entry: {deleted}"));
    let r = http(
        a.addr,
        "POST",
        &format!("/api/v1/codex/trash/{trash}/restore"),
        &[],
        Some(json!({"putBack": false})),
    )
    .await;
    ok(&r, 200, "the restore");
    let now = until!(&[&a, &b]; "A publishes it again", {
        let rec = content_publish::Record::load(&codex_a);
        let got = rec.collections[&col_a].docs.get(&key).cloned();
        (got.clone(), format!("{got:?}"))
    });
    assert_eq!(now.entry, d.entry, "its entry taken again: {now:?}");
    assert!(!now.needs_choice, "{now:?}");

    // An edit at A reaches B; nothing waits there.
    let r = http(
        a.addr,
        "POST",
        &format!("/api/v1/presentations/{second}/edits"),
        &[],
        Some(json!({"ops": [{"type": "setPresentation", "name": "Renamed After The Undo"}]})),
    )
    .await;
    ok(&r, 200, "rename at A");
    until!(&[&a, &b]; "the edit reaches B", {
        let n = name_at(&b, second).await;
        ((n.as_deref() == Some("Renamed After The Undo")).then_some(()), format!("{n:?}"))
    });
    let at_b = content_publish::Record::load(&codex_b).collections[&col_b].docs[&key].clone();
    assert_eq!(at_b.entry, d.entry);
    assert!(!at_b.needs_choice, "{at_b:?}");
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Bug run 8 (O4): an item of the collection's set of documents' media that no document names
/// any more leaves that set at every campus (the item itself stays): the set no longer only
/// grows at the other campuses.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn documents_media_no_document_names_leave_the_set_at_every_campus() {
    let (fx_a, fx_b) = (fixture("campus9-a"), fixture("campus9-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, _c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let codex_a = fx_a.dir.join("codex");
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let x = items[0].clone();
    let asset = {
        let sh = a.shared.codex_server();
        let c = sh.collection_content(col_a).unwrap();
        c.assets
            .values()
            .find(|m| matches!(&m.location, model::AssetLocation::Library { id, .. } if *id == x))
            .expect("the picture's asset")
            .id
    };
    // A presentation naming the picture: the picture goes into the documents' media set.
    let mut p = model::Presentation {
        name: "Media Example".into(),
        sections: vec![model::Section {
            slides: vec![model::Slide::default()],
            ..model::Section::default()
        }],
        ..model::Presentation::default()
    };
    p.sections[0].slides[0]
        .actions
        .push(model::SlideAction::media(model::MediaTrigger::new(
            asset,
            model::MediaLayer::Background,
        )));
    let r = http(
        a.addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": p, "library": fx_a.library.id})),
    )
    .await;
    ok(&r, 201, "a presentation naming the picture");
    let in_set = |s: &RunningServer, set: &str| {
        cs::read_set(&s.shared.library, set, &[cs::PART_KIND])
            .map(|x| x.items)
            .unwrap_or_default()
    };
    let set = until!(&[&a, &b]; "the picture is in the documents' media set at both", {
        let set = content_publish::Record::load(&codex_a)
            .collections
            .get(&col_a)
            .map(|c| c.media_set.clone())
            .unwrap_or_default();
        let both = !set.is_empty() && in_set(&a, &set).contains(&x) && in_set(&b, &set).contains(&x);
        (both.then_some(set.clone()), set)
    });
    // No document names it any more (deleted at every campus): out of the set at both.
    let r = http(
        a.addr,
        "DELETE",
        &format!("/api/v1/presentations/{}?everywhere=true", p.id.0),
        &[],
        None,
    )
    .await;
    ok(&r, 200, "delete everywhere");
    until!(&[&a, &b]; "the picture leaves the documents' media set at both", {
        let (at_a, at_b) = (in_set(&a, &set), in_set(&b, &set));
        let out = !at_a.contains(&x) && !at_b.contains(&x);
        (out.then_some(()), format!("A {at_a:?} / B {at_b:?}"))
    });
    assert!(
        b.shared.library.server().unwrap().item(&x).is_some(),
        "the item itself stays"
    );
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// A synthetic tone as a WAV file (mono, 16-bit, 8 kHz, half a second; `seed` sets the pitch,
/// so other seeds are other bytes).
fn tone_wav(seed: u32) -> Vec<u8> {
    let rate = 8000u32;
    let n = rate / 2;
    let freq = 220.0 + f64::from(seed % 400);
    let data: Vec<u8> = (0..n)
        .flat_map(|i| {
            let t = f64::from(i) / f64::from(rate);
            let v =
                (0.4 * (2.0 * std::f64::consts::PI * freq * t).sin() * f64::from(i16::MAX)) as i16;
            v.to_le_bytes()
        })
        .collect();
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// Uploads `bytes` as `name` into collection `collection` (in no bin): its media asset and
/// library item.
async fn upload_media(
    addr: SocketAddr,
    collection: &str,
    name: &str,
    bytes: &[u8],
) -> (model::MediaAssetId, String) {
    let r = create_upload(
        addr,
        json!({"collection": collection, "name": name, "size": bytes.len(),
               "sha256": sha_hex(bytes)}),
    )
    .await;
    let id = ok(&r, 201, "create")["id"].as_str().unwrap().to_string();
    ok(
        &put_chunk(addr, &id, bytes, 0, bytes.len() as u64).await,
        200,
        "chunk",
    );
    let f = ok(&finish(addr, &id, None).await, 201, "finish");
    (
        serde_json::from_value(f["asset"]["id"].clone()).unwrap(),
        f["asset"]["location"]["id"].as_str().unwrap().to_string(),
    )
}

/// Collection `c`'s playlists' set at a campus whose Codex keeps its record in `codex`, and
/// the playlists' sets the links in its Presentations part name.
fn links_at(s: &RunningServer, codex: &Path, c: model::CollectionId) -> (String, Vec<String>) {
    let r = content_publish::Record::load(codex)
        .collections
        .get(&c)
        .cloned()
        .unwrap_or_default();
    let linked = if r.parts.presentations.is_empty() {
        Vec::new()
    } else {
        cs::playlists_links(&s.shared.library, &r.parts.presentations, &r.top)
            .unwrap_or_default()
            .into_iter()
            .map(|l| l.playlists)
            .collect()
    };
    (r.parts.playlists, linked)
}

/// The playlists' set two campuses settle on for a joined collection whose campuses' own sets
/// are `own` (the earliest linked, by the links in its Presentations part at campus `s`).
fn settled_on(s: &RunningServer, codex: &Path, c: model::CollectionId, own: [&str; 2]) -> String {
    let r = content_publish::Record::load(codex).collections[&c].clone();
    let links = cs::playlists_links(&s.shared.library, &r.parts.presentations, &r.top).unwrap();
    let candidates: std::collections::BTreeSet<String> =
        own.iter().map(|x| x.to_string()).collect();
    cs::PlaylistsLink::earliest(&candidates, &links).unwrap()
}

/// Waits until each campus's playlists' set for the joined collection is linked at both (the
/// links travel with the collection's set while it is shared): (A's, B's).
async fn linked_both_ways(
    a: &RunningServer,
    b: &RunningServer,
    (codex_a, col_a): (&Path, model::CollectionId),
    (codex_b, col_b): (&Path, model::CollectionId),
) -> (String, String) {
    until!(&[a, b]; "each campus's playlists' set is linked at both", {
        let ((pa, la), (pb, lb)) = (links_at(a, codex_a, col_a), links_at(b, codex_b, col_b));
        let all = !pa.is_empty()
            && !pb.is_empty()
            && [&pa, &pb].iter().all(|p| la.contains(p) && lb.contains(p));
        (all.then(|| (pa.clone(), pb.clone())), format!("A {pa} {la:?} / B {pb} {lb:?}"))
    })
}

/// The top-level playlists' sets at a campus whose marker says they are the playlists of the
/// collection whose set is `top` (by the marker, never by the name).
fn playlists_sets_of(s: &RunningServer, top: &str) -> Vec<String> {
    let lib = &s.shared.library;
    cs::sets_brief(lib)
        .unwrap()
        .into_iter()
        .filter(|(id, b)| {
            b.set.parent.is_none()
                && b.is_part()
                && cs::list_raw(lib, id, &[cs::PART_KIND], None)
                    .unwrap_or_default()
                    .iter()
                    .any(|e| {
                        e.data
                            .as_ref()
                            .is_some_and(|d| d["part"] == "playlists" && d["top"] == top)
                    })
        })
        .map(|(id, _)| id)
        .collect()
}

/// The sets a campus syncs now.
fn synced_at(s: &RunningServer) -> Vec<String> {
    s.shared.library.server().unwrap().sync_status()["sets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["set"].as_str().map(str::to_owned))
        .collect()
}

/// Collection `c`'s playlists' set as the publish pass recorded it ("" before it has one).
fn lists_of(codex: &Path, c: model::CollectionId) -> String {
    content_publish::Record::load(codex)
        .collections
        .get(&c)
        .map(|r| r.parts.playlists.clone())
        .unwrap_or_default()
}

/// A set's name at a campus.
fn set_name(s: &RunningServer, set: &str) -> String {
    cs::sets_brief(&s.shared.library).unwrap()[set]
        .set
        .name
        .clone()
}

/// Owner, 2026-12-19: a collection whose playlists alone are shared sends the media its
/// playlists use with them, in the "Playlist media" set under the playlists' own set. At the
/// other campus (on demand, kept ready) a playlist's picture and sound arrive under their own
/// items and are fetched; a file it already has (the same SHA-256) is named there by its own
/// item and never fetched; an item a playlist no longer names leaves the set at both campuses
/// (the item stays). The presentations a playlist names do not travel with the playlists.
/// Both campuses' own collections have the SAME name here (and so do their playlists' sets),
/// and B shares its own collection's playlists too: each pairs with its own counterpart only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_playlists_only_share_carries_the_media_its_playlists_use() {
    let (fx_a, fx_b) = (fixture("campus10-a"), fixture("campus10-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let main_b = main_collection(b.addr).await;
    // The two campuses' collection joined once (B took A's set), B's library on demand.
    let (main_a, c_b, _) =
        publish_and_take(&a, &b, &place_dir, "both", "both", "pinnedOrUsed").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    let col_main_b: model::CollectionId = main_b.parse().unwrap();
    let (own_a, own_b) = linked_both_ways(&a, &b, (&codex_a, col_a), (&codex_b, col_b)).await;

    // From now on only the playlists are shared, both ways (B's own collection's too).
    let s = put_sharing(
        a.addr,
        json!({"place": place(&place_dir), "campusName": "North",
               "collections": [{"collection": main_a, "mode": "notShared", "playlists": "both"}]}),
    )
    .await;
    assert_eq!(s["settings"]["collections"][0]["playlists"], "both", "{s}");
    put_sharing(
        b.addr,
        json!({"place": place(&place_dir), "campusName": "South", "keepFiles": "pinnedOrUsed",
               "collections": [{"collection": c_b, "mode": "notShared", "playlists": "both"},
                               {"collection": main_b, "mode": "notShared", "playlists": "both"}]}),
    )
    .await;
    let synced = synced_at;
    // Both campuses settle on one playlists' set (the earliest linked of the two campuses' own),
    // synced at both; the collection's own set no longer is.
    let lists = until!(&[&a, &b]; "both campuses settle on one playlists' set", {
        let (pa, pb) = (lists_of(&codex_a, col_a), lists_of(&codex_b, col_b));
        let both = !pa.is_empty()
            && pa == pb
            && synced(&a).contains(&pa)
            && synced(&b).contains(&pa);
        (both.then(|| pa.clone()), format!("A {pa:?} / B {pb:?}"))
    });
    assert_eq!(lists, settled_on(&a, &codex_a, col_a, [&own_a, &own_b]));
    // B's own collection keeps its own playlists' set, of the same name, synced by B alone.
    let lists_main_b = until!(&[&a, &b]; "B shares its own collection's playlists", {
        let l = lists_of(&codex_b, col_main_b);
        let ok = !l.is_empty() && synced(&b).contains(&l);
        (ok.then(|| l.clone()), format!("{l:?} {:?}", synced(&b)))
    });
    assert_ne!(lists_main_b, lists);
    assert_eq!(
        set_name(&b, &lists_main_b),
        set_name(&b, &lists),
        "the two collections' playlists' sets have one name here"
    );
    let top = content_publish::Record::load(&codex_a).collections[&col_a]
        .top
        .clone();
    assert!(
        !synced(&a).contains(&top),
        "the collection's set is still synced"
    );

    // B has a copy of one file already (its own item); A uses the same bytes.
    let same = noise_png(64, 48, 1003);
    let (_, b_copy) = upload_media(b.addr, &c_b, "Already Here.png", &same).await;
    let pic = noise_png(64, 48, 1001);
    let tone = tone_wav(7);
    let (pic_asset, pic_a) = upload_media(a.addr, &main_a, "Example Still.png", &pic).await;
    let (tone_asset, tone_a) = upload_media(a.addr, &main_a, "Example Tone.wav", &tone).await;
    let (same_asset, same_a) = upload_media(a.addr, &main_a, "Same Bytes.png", &same).await;
    assert_ne!(same_a, b_copy, "two campuses' items for the same bytes");
    // A presentation made at A now, named by A's playlist.
    let song = model::Presentation {
        name: "Example New Song".into(),
        sections: vec![model::Section::new("Verse 1")],
        ..model::Presentation::default()
    };
    let r = http(
        a.addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": song})),
    )
    .await;
    assert!(
        r.status == 200 || r.status == 201,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let media = |asset, layer| {
        model::PlaylistItem::new(model::PlaylistItemKind::Media(model::MediaTrigger::new(
            asset, layer,
        )))
    };
    let pic_item = media(pic_asset, model::MediaLayer::Background);
    let service = model::PlaylistNode {
        name: "Example Sunday".into(),
        kind: model::PlaylistNodeKind::Playlist {
            purpose: model::PlaylistPurpose::Service,
            items: vec![
                pic_item.clone(),
                media(tone_asset, model::MediaLayer::Audio),
                model::PlaylistItem::new(model::PlaylistItemKind::Presentation {
                    presentation: model::Link::to(song.id),
                    arrangement: None,
                    unresolved: None,
                }),
            ],
        },
        ..model::PlaylistNode::default()
    };
    let stills = model::PlaylistNode {
        name: "Example Stills".into(),
        kind: model::PlaylistNodeKind::Playlist {
            purpose: model::PlaylistPurpose::Media,
            items: vec![media(same_asset, model::MediaLayer::Background)],
        },
        ..model::PlaylistNode::default()
    };
    for l in [&service, &stills] {
        let r = http(
            a.addr,
            "POST",
            "/api/v1/playlists",
            &[],
            Some(json!({"document": l})),
        )
        .await;
        ok(&r, 201, "a playlist at A");
    }

    // A's playlists' media set, under the playlists' set, holds the three items.
    let media_set = until!("A puts the playlists' media in their set", {
        let rec = content_publish::Record::load(&codex_a);
        let set = rec
            .collections
            .get(&col_a)
            .map(|c| c.playlist_media_set.clone())
            .unwrap_or_default();
        let items = if set.is_empty() {
            Vec::new()
        } else {
            cs::read_set(&a.shared.library, &set, &[cs::PART_KIND])
                .map(|s| s.items)
                .unwrap_or_default()
        };
        let all = [&pic_a, &tone_a, &same_a].iter().all(|i| items.contains(i));
        (all.then(|| set.clone()), format!("{set}: {items:?}"))
    });
    let brief = cs::sets_brief(&a.shared.library).unwrap();
    assert_eq!(
        brief[&media_set].set.parent.as_deref(),
        Some(lists.as_str())
    );

    // At B: both playlists arrive; the picture and the sound are named by A's items and
    // come (kept ready), here, with A's bytes.
    let content_b = || b.shared.codex_server().collection_content(col_b).unwrap();
    let at = |asset: model::MediaAssetId| match content_b()
        .assets
        .get(&asset)
        .map(|x| x.location.clone())
    {
        Some(model::AssetLocation::Library { id, .. }) => Some(id),
        _ => None,
    };
    let here = |item: &str, bytes: &[u8]| {
        b.shared
            .library
            .item(item)
            .is_some_and(|f| f.local && f.sha256.as_deref() == Some(sha_hex(bytes).as_str()))
    };
    until!(&[&a, &b]; "the playlists arrive at B and their picture and sound are here", {
        let c = content_b();
        let lists_here = c.playlists.contains_key(&service.id) && c.playlists.contains_key(&stills.id);
        let pic_ok = at(pic_asset).as_deref() == Some(pic_a.as_str()) && here(&pic_a, &pic);
        let tone_ok = at(tone_asset).as_deref() == Some(tone_a.as_str()) && here(&tone_a, &tone);
        (
            (lists_here && pic_ok && tone_ok).then_some(()),
            format!(
                "lists {lists_here}; picture {:?} {:?}; sound {:?} {:?}",
                at(pic_asset),
                b.shared.library.item(&pic_a),
                at(tone_asset),
                b.shared.library.item(&tone_a)
            ),
        )
    });
    // The set at B is A's set, with A's items.
    let in_set = |s: &RunningServer| {
        cs::read_set(&s.shared.library, &media_set, &[cs::PART_KIND])
            .map(|x| x.items)
            .unwrap_or_default()
    };
    assert!(
        in_set(&b).contains(&pic_a) && in_set(&b).contains(&tone_a),
        "{:?}",
        in_set(&b)
    );

    // The file B had already: the playlist names B's own item there; A's item for those
    // bytes is only listed (the set names it), never B's copy beside it, and nothing keeps
    // A's item ready at B, so the on-demand library never copies it.
    until!(&[&a, &b]; "B's copy is used for the bytes it had", {
        let l = at(same_asset);
        ((l.as_deref() == Some(b_copy.as_str())).then_some(()), format!("{l:?}"))
    });
    settle(&[&a, &b]).await;
    let set_b = in_set(&b);
    assert!(set_b.contains(&same_a), "{set_b:?}");
    assert!(
        !set_b.contains(&b_copy),
        "B's copy added to the set: {set_b:?}"
    );
    assert!(!in_set(&a).contains(&b_copy), "B's copy reached A's set");
    let srv_b = b.shared.library.server().unwrap();
    let pinned = srv_b.pinned(vesper_server::codex::library::HOLDER);
    assert!(
        !pinned["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|i| i == same_a.as_str()),
        "A's item for bytes B has is kept ready at B: {pinned}"
    );
    assert!(here(&b_copy, &same));
    let theirs = b.shared.library.item(&same_a);
    assert!(
        theirs.as_ref().is_some_and(|f| !f.local),
        "A's item for bytes B had was copied to B: {theirs:?}"
    );
    // One file for those bytes at B: every asset of the collection for them is on B's item.
    let sha = sha_hex(&same);
    for x in content_b().assets.values() {
        if let model::AssetLocation::Library { id, sha256 } = &x.location
            && *sha256 == sha
        {
            assert_eq!(id, &b_copy, "{x:?}");
        }
    }

    // The presentation A's playlist names did not travel (only the collection's own set
    // carries presentations).
    assert!(
        content_b().presentation(song.id).is_none(),
        "the playlist's presentation reached B without the collection"
    );

    // The picture taken out of A's playlist: out of the set at both campuses; the item stays.
    let r = http(
        a.addr,
        "POST",
        &format!("/api/v1/playlists/{}/edits", service.id.0),
        &[],
        Some(json!({"ops": [{"type": "removeItem", "item": pic_item.id}]})),
    )
    .await;
    ok(&r, 200, "take the picture out of A's playlist");
    until!(&[&a, &b]; "the picture leaves the playlists' media set at both campuses", {
        let (at_a, at_b) = (in_set(&a), in_set(&b));
        let out = !at_a.contains(&pic_a) && !at_b.contains(&pic_a);
        let kept = at_a.contains(&tone_a) && at_b.contains(&tone_a);
        ((out && kept).then_some(()), format!("A {at_a:?} / B {at_b:?}"))
    });
    assert!(
        b.shared.library.item(&pic_a).is_some(),
        "the item stays at B"
    );
    assert!(
        a.shared.library.item(&pic_a).is_some(),
        "the item stays at A"
    );
    // Settled: one playlists' set for the collection at each campus (the lost one gone where
    // it was made, never sent), and B's own collection's set never synced at A.
    settle(&[&a, &b]).await;
    until!(&[&a, &b]; "one playlists' set for the collection at each campus", {
        let (at_a, at_b) = (playlists_sets_of(&a, &top), playlists_sets_of(&b, &top));
        let one = at_a == [lists.clone()] && at_b == [lists.clone()];
        (one.then_some(()), format!("A {at_a:?} / B {at_b:?}"))
    });
    assert!(!synced(&a).contains(&lists_main_b), "{:?}", synced(&a));
    assert_eq!(lists_of(&codex_b, col_main_b), lists_main_b);
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Renames collection `c` (an admin's change, against its revision).
async fn rename_collection(addr: SocketAddr, c: &str, name: &str) {
    let path = format!("/api/v1/codex/collections/{c}");
    let r = http(addr, "GET", &path, &[], None).await;
    let rev = format!(
        "\"{}\"",
        ok(&r, 200, "the collection")["revision"].as_str().unwrap()
    );
    let r = http(
        addr,
        "PUT",
        &path,
        &[("If-Match", rev.as_str())],
        Some(json!({"name": name})),
    )
    .await;
    ok(&r, 200, "rename the collection");
}

/// A collection's playlists pair with the playlists' set of the collection it is joined with,
/// never another's: here the campuses' own collections have DISTINCT names (B's renamed) and
/// both share their playlists both ways. A playlist made at A reaches B's joined collection
/// only; the sync settles (nothing left to send); one playlists' set for the collection
/// remains at each campus (the lost one gone where it was made, never sent), and B's own
/// collection's set is never synced at A.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn playlists_pair_with_their_joined_collection_only() {
    let (fx_a, fx_b) = (fixture("campus11-a"), fixture("campus11-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let main_b = main_collection(b.addr).await;
    rename_collection(b.addr, &main_b, "Example South Collection").await;
    let (main_a, c_b, _) =
        publish_and_take(&a, &b, &place_dir, "both", "both", "pinnedOrUsed").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    let col_main_b: model::CollectionId = main_b.parse().unwrap();
    let (own_a, own_b) = linked_both_ways(&a, &b, (&codex_a, col_a), (&codex_b, col_b)).await;
    let winner = settled_on(&a, &codex_a, col_a, [&own_a, &own_b]);
    let top = content_publish::Record::load(&codex_a).collections[&col_a]
        .top
        .clone();

    put_sharing(
        a.addr,
        json!({"place": place(&place_dir), "campusName": "North",
               "collections": [{"collection": main_a, "mode": "notShared", "playlists": "both"}]}),
    )
    .await;
    put_sharing(
        b.addr,
        json!({"place": place(&place_dir), "campusName": "South",
               "collections": [{"collection": c_b, "mode": "notShared", "playlists": "both"},
                               {"collection": main_b, "mode": "notShared", "playlists": "both"}]}),
    )
    .await;
    let list = model::PlaylistNode {
        name: "Example Sunday".into(),
        ..model::PlaylistNode::default()
    };
    let r = http(
        a.addr,
        "POST",
        "/api/v1/playlists",
        &[],
        Some(json!({"document": list})),
    )
    .await;
    ok(&r, 201, "a playlist at A");
    let content_of = |c: model::CollectionId| b.shared.codex_server().collection_content(c);
    until!(&[&a, &b]; "A's playlist reaches B's joined collection", {
        let there = content_of(col_b).is_some_and(|x| x.playlists.contains_key(&list.id));
        (there.then_some(()), format!("A {:?} / B {:?}", lists_of(&codex_a, col_a), lists_of(&codex_b, col_b)))
    });
    settle(&[&a, &b]).await;
    until!(&[&a, &b]; "one playlists' set for the collection at each campus", {
        let (at_a, at_b) = (playlists_sets_of(&a, &top), playlists_sets_of(&b, &top));
        let one = at_a == [winner.clone()] && at_b == [winner.clone()];
        (one.then_some(()), format!("A {at_a:?} / B {at_b:?}"))
    });
    assert_eq!(lists_of(&codex_a, col_a), winner);
    assert_eq!(lists_of(&codex_b, col_b), winner);
    let lists_main_b = lists_of(&codex_b, col_main_b);
    assert!(!lists_main_b.is_empty() && lists_main_b != winner);
    assert_ne!(
        set_name(&b, &lists_main_b),
        set_name(&b, &winner),
        "the two collections' playlists' sets are named apart here"
    );
    assert!(synced_at(&b).contains(&lists_main_b));
    assert!(
        !synced_at(&a).contains(&lists_main_b),
        "{:?}",
        synced_at(&a)
    );
    assert!(
        content_of(col_main_b).is_some_and(|x| !x.playlists.contains_key(&list.id)),
        "A's playlist reached B's own collection"
    );
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// The presentations of collection `c` at `s` that are copies of presentation `original`
/// from another campus.
fn copies_of(
    s: &RunningServer,
    c: model::CollectionId,
    original: model::PresentationId,
) -> Vec<model::Presentation> {
    let Some(content) = s.shared.codex_server().collection_content(c) else {
        return Vec::new();
    };
    content
        .presentations
        .iter()
        .filter(|p| {
            p.import.as_ref().is_some_and(|i| {
                i.source == model::ImportSource::VesperCampus
                    && i.original_id.as_deref() == Some(original.0.to_string().as_str())
            })
        })
        .map(|p| (**p).clone())
        .collect()
}

/// The presentations playlist `l` of collection `c` at `s` names.
fn named_at(
    s: &RunningServer,
    c: model::CollectionId,
    l: model::PlaylistId,
) -> Option<Vec<uuid::Uuid>> {
    let content = s.shared.codex_server().collection_content(c)?;
    let n = content.playlists.get(&l)?;
    match &n.kind {
        model::PlaylistNodeKind::Playlist { items, .. } => Some(
            items
                .iter()
                .filter_map(|i| match &i.kind {
                    model::PlaylistItemKind::Presentation { presentation, .. } => {
                        Some(presentation.id.0)
                    }
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    }
}

/// A playlist at `addr` naming `songs`.
async fn post_playlist(
    addr: SocketAddr,
    name: &str,
    songs: &[model::PresentationId],
) -> model::PlaylistId {
    let n = model::PlaylistNode {
        name: name.into(),
        kind: model::PlaylistNodeKind::Playlist {
            purpose: model::PlaylistPurpose::Service,
            items: songs
                .iter()
                .map(|s| {
                    model::PlaylistItem::new(model::PlaylistItemKind::Presentation {
                        presentation: model::Link::to(*s),
                        arrangement: None,
                        unresolved: None,
                    })
                })
                .collect(),
        },
        ..model::PlaylistNode::default()
    };
    let r = http(
        addr,
        "POST",
        "/api/v1/playlists",
        &[],
        Some(json!({"document": n})),
    )
    .await;
    ok(&r, 201, "a playlist");
    n.id
}

/// Owner, 2026-12-19: in a playlists-only share, the presentations a playlist names reach the
/// other campus as COPIES. At B: a copy with a new id, in a shelf "From North", the playlist
/// naming it; its picture named by A's item (here, the same SHA-256); its theme copied once. A
/// second playlist naming the same song uses that copy. An edit of the song at A never
/// reaches B's copy, and A's playlist still names A's song.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_playlist_brings_copies_of_its_presentations() {
    let (fx_a, fx_b) = (fixture("campus12-a"), fixture("campus12-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, _) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    linked_both_ways(&a, &b, (&codex_a, col_a), (&codex_b, col_b)).await;
    for (s, campus, c) in [(&a, "North", &main_a), (&b, "South", &c_b)] {
        put_sharing(
            s.addr,
            json!({"place": place(&place_dir), "campusName": campus,
                   "collections": [{"collection": c, "mode": "notShared", "playlists": "both"}]}),
        )
        .await;
    }
    until!(&[&a, &b]; "both campuses settle on one playlists' set", {
        let (pa, pb) = (lists_of(&codex_a, col_a), lists_of(&codex_b, col_b));
        let both = !pa.is_empty() && pa == pb && synced_at(&a).contains(&pa) && synced_at(&b).contains(&pa);
        (both.then_some(()), format!("A {pa:?} / B {pb:?}"))
    });

    // At A: a theme, a picture, and a song styled with the theme, the picture its background.
    let r = http(
        a.addr,
        "POST",
        "/api/v1/themes",
        &[],
        Some(json!({"name": "Example Theme"})),
    )
    .await;
    let theme_id: model::ThemeId =
        serde_json::from_value(ok(&r, 201, "a theme")["id"].clone()).unwrap();
    let pic = noise_png(64, 48, 1201);
    let (pic_asset, _) = upload_media(a.addr, &main_a, "Example Backdrop.png", &pic).await;
    let mut song = model::Presentation {
        name: "Example Song".into(),
        sections: vec![model::Section::new("Verse 1")],
        template_origin: Some(model::TemplateRef {
            theme: model::Link::to(theme_id),
            slide: model::TemplateSlideId::new(),
        }),
        ..model::Presentation::default()
    };
    song.sections[0].slides.push(model::Slide::default());
    song.sections[0].slides[0]
        .actions
        .push(model::SlideAction::media(model::MediaTrigger::new(
            pic_asset,
            model::MediaLayer::Background,
        )));
    let r = http(
        a.addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": song})),
    )
    .await;
    assert!(
        r.status == 200 || r.status == 201,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let sunday = post_playlist(a.addr, "Example Sunday", &[song.id]).await;

    // At B: the playlist names B's own copy.
    let copy = until!(&[&a, &b]; "B copies the song the playlist names", {
        let copies = copies_of(&b, col_b, song.id);
        let named = named_at(&b, col_b, sunday);
        let got = (copies.len() == 1 && named == Some(vec![copies[0].id.0])).then(|| copies[0].clone());
        (got, format!("copies {:?}, the playlist names {named:?}", copies.iter().map(|p| p.id).collect::<Vec<_>>()))
    });
    assert_ne!(copy.id, song.id, "a new id");
    assert_eq!(copy.name, "Example Song");
    let content_b = || b.shared.codex_server().collection_content(col_b).unwrap();
    let cb = content_b();
    assert!(
        cb.presentation(song.id).is_none(),
        "the original isn't at B"
    );
    let shelf = copy.library.expect("in a shelf");
    assert_eq!(cb.libraries[&shelf].name, "From North");
    // Its picture: A's asset, named by an item with the picture's bytes.
    let asset = &cb.assets[&pic_asset];
    match &asset.location {
        model::AssetLocation::Library { sha256, .. } => assert_eq!(*sha256, sha_hex(&pic)),
        other => panic!("{other:?}"),
    }
    // Its theme: B's copy of A's theme (a new id), once.
    let theme_copies: Vec<&model::Theme> = cb
        .themes
        .values()
        .filter(|t| {
            t.import.as_ref().and_then(|i| i.original_id.as_deref())
                == Some(theme_id.0.to_string().as_str())
        })
        .collect();
    assert_eq!(theme_copies.len(), 1);
    assert_ne!(theme_copies[0].id, theme_id);
    assert_eq!(
        copy.template_origin.as_ref().unwrap().theme.id,
        theme_copies[0].id
    );

    // A second playlist naming the song: the same copy.
    let evening = post_playlist(a.addr, "Example Evening", &[song.id]).await;
    until!(&[&a, &b]; "B's second playlist names the copy", {
        let named = named_at(&b, col_b, evening);
        ((named == Some(vec![copy.id.0])).then_some(()), format!("{named:?}"))
    });
    assert_eq!(copies_of(&b, col_b, song.id).len(), 1, "copied once");

    // The song edited at A: B's copy stays as it was; A's playlists name A's song.
    let r = http(
        a.addr,
        "POST",
        &format!("/api/v1/presentations/{}/edits", song.id.0),
        &[],
        Some(json!({"ops": [{"type": "setPresentation", "name": "Example Song (Edited)"}]})),
    )
    .await;
    ok(&r, 200, "edit the song at A");
    let sha_now = |codex: &Path| {
        content_publish::Record::load(codex).collections[&col_a]
            .docs
            .get(&format!("presentation/{}", song.id.0))
            .map(|d| d.sha256.clone())
    };
    let before = sha_now(&codex_a);
    until!(&[&a, &b]; "the edit is published at A", {
        let now = sha_now(&codex_a);
        let rec = content_publish::Record::load(&codex_a);
        let carried = rec.collections[&col_a].copies_out.get(&format!("presentation/{}", song.id.0)).map(|o| o.sha256.clone());
        ((now != before && carried == now).then_some(()), format!("{before:?} → {now:?}, carried {carried:?}"))
    });
    settle(&[&a, &b]).await;
    let copies = copies_of(&b, col_b, song.id);
    assert_eq!(copies.len(), 1);
    assert_eq!(
        copies[0].name, "Example Song",
        "the copy never follows the original"
    );
    for l in [sunday, evening] {
        assert_eq!(
            named_at(&a, col_a, l),
            Some(vec![song.id.0]),
            "A's playlist changed"
        );
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// With the whole collection shared as well, the song a playlist names is the same document at
/// both campuses: no copy is made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_copy_while_the_whole_collection_is_shared() {
    let (fx_a, fx_b) = (fixture("campus13-a"), fixture("campus13-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, _) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    linked_both_ways(&a, &b, (&codex_a, col_a), (&codex_b, col_b)).await;
    for (s, campus, c) in [(&a, "North", &main_a), (&b, "South", &c_b)] {
        put_sharing(
            s.addr,
            json!({"place": place(&place_dir), "campusName": campus,
                   "collections": [{"collection": c, "mode": "both", "playlists": "both"}]}),
        )
        .await;
    }
    let song = model::Presentation {
        name: "Example Song".into(),
        sections: vec![model::Section::new("Verse 1")],
        ..model::Presentation::default()
    };
    let r = http(
        a.addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"document": song})),
    )
    .await;
    assert!(
        r.status == 200 || r.status == 201,
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let sunday = post_playlist(a.addr, "Example Sunday", &[song.id]).await;
    until!(&[&a, &b]; "the song and the playlist reach B", {
        let song_there = b.shared.codex_server().collection_content(col_b).is_some_and(|c| c.presentation(song.id).is_some());
        let named = named_at(&b, col_b, sunday);
        ((song_there && named == Some(vec![song.id.0])).then_some(()), format!("song {song_there}, the playlist names {named:?}"))
    });
    settle(&[&a, &b]).await;
    assert!(copies_of(&b, col_b, song.id).is_empty(), "a copy made");
    assert_eq!(named_at(&b, col_b, sunday), Some(vec![song.id.0]));
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Switched to playlists only right after joining (B's playlists link hasn't gone through the
/// collection's set to A yet): the two campuses still settle on one playlists' set (B's own,
/// linked after A's, gives way even if its id is lower, and B keeps A's), a playlist made at
/// A reaches B, and one playlists' set for the collection remains at each campus.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn playlists_only_right_after_joining_still_pairs() {
    let (fx_a, fx_b) = (fixture("campus14-a"), fixture("campus14-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, _) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let (codex_a, codex_b) = (fx_a.dir.join("codex"), fx_b.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let col_b: model::CollectionId = c_b.parse().unwrap();
    // At once: no wait for the links.
    for (s, campus, c) in [(&a, "North", &main_a), (&b, "South", &c_b)] {
        put_sharing(
            s.addr,
            json!({"place": place(&place_dir), "campusName": campus,
                   "collections": [{"collection": c, "mode": "notShared", "playlists": "both"}]}),
        )
        .await;
    }
    let from_a = post_playlist(a.addr, "Example Sunday", &[]).await;
    until!(&[&a, &b]; "one playlists' set, and A's playlist at B", {
        let (pa, pb) = (lists_of(&codex_a, col_a), lists_of(&codex_b, col_b));
        let at_b = named_at(&b, col_b, from_a).is_some();
        let ok = !pa.is_empty() && pa == pb && synced_at(&a).contains(&pa) && synced_at(&b).contains(&pa) && at_b;
        (ok.then_some(()), format!("A {pa:?} / B {pb:?}, A's playlist at B: {at_b}, synced A {:?} B {:?}", synced_at(&a), synced_at(&b)))
    });
    settle(&[&a, &b]).await;
    let top = content_publish::Record::load(&codex_a).collections[&col_a]
        .top
        .clone();
    let lists = lists_of(&codex_a, col_a);
    until!(&[&a, &b]; "one playlists' set for the collection at each campus", {
        let (at_a, at_b) = (playlists_sets_of(&a, &top), playlists_sets_of(&b, &top));
        let one = at_a == [lists.clone()] && at_b == [lists.clone()];
        (one.then_some(()), format!("A {at_a:?} / B {at_b:?}"))
    });
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}
