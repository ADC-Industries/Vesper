//! Playlist dates, the "Keep downloaded" mark and which playlists' media a show box keeps
//! (`codex::keep`), synthetic fixtures only: setting, changing and clearing them over REST; what
//! copies and older versions do with them; and a show box with a small disk keeping
//! only the marked, upcoming and recently used playlists' media, its bins' and what is live.

use super::showbox::{availability, codex_status, solid_png, until, upload, wait_client};
use crate::common::*;
use crate::site::keys::two_boxes_with;
use crate::site::{call, ok};
use chrono::{Days, Local};
use model::MediaBin;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;
use vesper_server::codex::CodexOptions;

/// The playlist `id` in the tree of `addr`.
async fn node(addr: SocketAddr, key: Option<&str>, id: &str) -> Value {
    fn find(nodes: &Value, id: &str) -> Option<Value> {
        nodes.as_array()?.iter().find_map(|n| {
            if n["id"] == id {
                Some(n.clone())
            } else {
                find(&n["children"], id)
            }
        })
    }
    let tree = ok(
        &call(addr, "GET", "/api/v1/playlists", key, None).await,
        200,
        "playlists",
    );
    find(&tree, id).unwrap_or_else(|| panic!("{id} isn't in {tree}"))
}

async fn put(addr: SocketAddr, key: Option<&str>, id: &str, body: Value, status: u16) -> Value {
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/playlists/{id}"),
        key,
        Some(body),
    )
    .await;
    ok(&r, status, "update the playlist")
}

fn in_days(d: u64) -> String {
    (Local::now().date_naive() + Days::new(d)).to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_playlist_has_a_date_and_servers_that_keep_it() {
    let fx = fixture("keep-api");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let (pl, folder) = (fx.playlist.id.0.to_string(), fx.folder.id.0.to_string());
    // (Renamed first: the fixture's playlist has no time of its own, its file's stands in.)
    put(addr, None, &pl, json!({"name": "Sunday Service"}), 200).await;
    let before = node(addr, None, &pl).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert!(before.get("serviceDate").is_none() && before.get("keep").is_none());

    // Set, then only the date changed (the time is part of it), then cleared.
    let keep = json!({"on": "servers", "servers": [{"id": "booth", "name": "Booth"}]});
    put(
        addr,
        None,
        &pl,
        json!({"serviceDate": {"date": "2027-01-03", "time": "10:30"}, "keep": keep}),
        200,
    )
    .await;
    let n = node(addr, None, &pl).await;
    assert_eq!(
        n["serviceDate"],
        json!({"date": "2027-01-03", "time": "10:30"})
    );
    assert_eq!(n["keep"], keep);
    assert_eq!(n["name"], before["name"]);
    assert_eq!(
        n["modifiedAt"], before["modifiedAt"],
        "not a content change"
    );
    put(
        addr,
        None,
        &pl,
        json!({"serviceDate": {"date": "2027-01-10"}}),
        200,
    )
    .await;
    let n = node(addr, None, &pl).await;
    assert_eq!(n["serviceDate"], json!({"date": "2027-01-10"}));
    assert_eq!(n["keep"], keep);

    // Refused: a folder, dates that aren't, no server chosen.
    for (id, body) in [
        (&folder, json!({"serviceDate": {"date": "2027-01-03"}})),
        (&folder, json!({"keep": {"on": "everywhere"}})),
        (&pl, json!({"serviceDate": {"date": "2027-02-30"}})),
        (
            &pl,
            json!({"serviceDate": {"date": "2027-01-03", "time": "noon"}}),
        ),
        (&pl, json!({"keep": {"on": "servers", "servers": []}})),
    ] {
        put(addr, None, id, body, 400).await;
    }

    // A copy drops the date and keeps the mark.
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/playlists/{pl}/duplicate"),
        None,
        Some(json!({})),
    )
    .await;
    assert!(r.status < 300, "duplicate: {}", r.status);
    let copy = node(addr, None, r.json()["id"].as_str().unwrap()).await;
    assert!(copy.get("serviceDate").is_none(), "{copy}");
    assert_eq!(copy["keep"], keep);

    // An older version brings back the items, not the day it was for then.
    let settings = json!({"minIntervalMinutes": 0});
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/codex/history/settings",
            None,
            Some(settings),
        )
        .await,
        200,
        "history settings",
    );
    put(addr, None, &pl, json!({"name": "Renamed"}), 200).await;
    put(
        addr,
        None,
        &pl,
        json!({"serviceDate": {"date": "2027-01-17"}, "keep": {"on": "everywhere"}}),
        200,
    )
    .await;
    let path = format!("/api/v1/codex/history/playlistNode/{pl}");
    let v = ok(&call(addr, "GET", &path, None, None).await, 200, "versions");
    let oldest = v["versions"].as_array().unwrap().last().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &call(
            addr,
            "POST",
            &format!("{path}/{oldest}/restore"),
            None,
            None,
        )
        .await,
        200,
        "restore",
    );
    let n = node(addr, None, &pl).await;
    assert_eq!(n["serviceDate"], json!({"date": "2027-01-17"}), "{n}");
    assert_eq!(n["keep"], json!({"on": "everywhere"}));

    put(
        addr,
        None,
        &pl,
        json!({"serviceDate": null, "keep": {"on": "off"}}),
        200,
    )
    .await;
    let n = node(addr, None, &pl).await;
    assert!(
        n.get("serviceDate").is_none() && n.get("keep").is_none(),
        "{n}"
    );

    // The box's own setting, `all` until changed.
    let st = ok(
        &call(addr, "GET", "/api/v1/codex", None, None).await,
        200,
        "status",
    );
    assert_eq!(st["keep"], "all");
    let r = call(
        addr,
        "PUT",
        "/api/v1/codex/keep",
        None,
        Some(json!({"keep": "some"})),
    )
    .await;
    assert_eq!(r.status, 400);
    let r = call(
        addr,
        "PUT",
        "/api/v1/codex/keep",
        None,
        Some(json!({"keep": "upcoming"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "keep")["keep"], "upcoming");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_show_box_keeps_marked_upcoming_and_used_playlists_and_what_is_live() {
    let bin = MediaBin {
        name: "Backgrounds".into(),
        ..MediaBin::default()
    };
    let bin_id = bin.id.0.to_string();
    let t = two_boxes_with(
        "keep-boxes",
        CodexOptions::default(),
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..CodexOptions::default()
        },
        move |fx| write_doc(&fx.dir, "portable", "mediaBin", &bin.id.0.to_string(), &bin),
    )
    .await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    let k = Some(key.as_str());
    let col = codex_status(a, &key).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    wait_client(&t).await;

    // The site's servers, to choose from: both, by the ID each says of itself.
    let id_of = |addr| async move {
        ok(
            &call(addr, "GET", "/api/v1/server", k, None).await,
            200,
            "server",
        )["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (a_id, b_id) = (id_of(a).await, id_of(b).await);
    until("both servers are listed", 30, || async {
        let s = ok(
            &call(b, "GET", "/api/v1/codex/site", k, None).await,
            200,
            "site",
        );
        let ids: Vec<&str> = s["servers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["serverId"].as_str().unwrap())
            .collect();
        ids.contains(&a_id.as_str()) && ids.contains(&b_id.as_str())
    })
    .await;

    // B keeps only what it needs, set before any media are there.
    let r = call(
        b,
        "PUT",
        "/api/v1/codex/keep",
        k,
        Some(json!({"keep": "upcoming"})),
    )
    .await;
    assert_eq!(ok(&r, 200, "keep")["keep"], "upcoming");

    // Playlists with a picture each, in the collection on A.
    let mut lists = Vec::new();
    for (i, (name, set)) in [
        ("Dated", json!({"serviceDate": {"date": in_days(3)}})),
        (
            "Marked for B",
            json!({"keep": {"on": "servers", "servers": [{"id": b_id, "name": "B"}]}}),
        ),
        (
            "Marked for A",
            json!({"keep": {"on": "servers", "servers": [{"id": a_id, "name": "A"}]}}),
        ),
        ("Far off", json!({"serviceDate": {"date": in_days(40)}})),
        ("Used here", json!({})),
        ("Plain", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let png = solid_png([40 * i as u8, 90, 200]);
        let asset = upload(a, &key, &col, &format!("Picture {i}.png"), &png, None).await;
        let r = call(
            a,
            "POST",
            "/api/v1/playlists",
            k,
            Some(json!({"name": name})),
        )
        .await;
        let id = ok(&r, 201, "create")["id"].as_str().unwrap().to_string();
        let item = uuid::Uuid::new_v4().to_string();
        let r = call(
            a,
            "POST",
            &format!("/api/v1/playlists/{id}/edits"),
            k,
            Some(json!({"ops": [{"type": "addItem", "item":
                {"id": item, "kind": {"type": "media", "asset": asset["id"]}}}]})),
        )
        .await;
        ok(&r, 200, "add the picture");
        put(a, k, &id, set, 200).await;
        lists.push((
            id,
            item,
            asset["id"].as_str().unwrap().to_string(),
            asset["location"]["id"].as_str().unwrap().to_string(),
        ));
    }
    let binned = upload(
        a,
        &key,
        &col,
        "In a bin.png",
        &solid_png([9, 9, 9]),
        Some(&bin_id),
    )
    .await;
    let binned = binned["location"]["id"].as_str().unwrap().to_string();
    let pinned = |i: usize| t.b.shared.mirror.pins().contains(&lists[i].3);

    until("the kept ones are pinned and here", 60, || async {
        pinned(0)
            && pinned(1)
            && t.b.shared.mirror.pins().contains(&binned)
            && availability(b, &key, &col, &lists[0].2).await == "online"
            && availability(b, &key, &col, &lists[1].2).await == "online"
    })
    .await;
    // The last playlist has reached B, and stays uncopied like the others not for B.
    until("the last playlist's picture is known on B", 30, || async {
        availability(b, &key, &col, &lists[5].2).await != "absent"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    for i in [2, 3, 4, 5] {
        assert!(!pinned(i), "playlist {i}");
        assert_eq!(
            availability(b, &key, &col, &lists[i].2).await,
            "copying",
            "playlist {i}"
        );
    }

    // Used on B: its picture triggered, copied, and kept from then on though nothing is live.
    let mut ws = Client::connect(b, &format!("protocolVersion=1&token={key}")).await;
    ws.ok(json!({"type": "triggerPlaylistItem", "playlist": lists[4].0, "item": lists[4].1}))
        .await;
    until("the used playlist is kept", 60, || async {
        pinned(4) && availability(b, &key, &col, &lists[4].2).await == "online"
    })
    .await;

    // Live without its playlist: kept while it is live, let go of after.
    ws.ok(json!({"type": "triggerMedia", "asset": lists[5].2}))
        .await;
    until("the live picture is kept", 60, || async {
        pinned(5) && availability(b, &key, &col, &lists[5].2).await == "online"
    })
    .await;
    ws.ok(json!({"type": "clearAll"})).await;
    until("the cleared picture may go", 30, || async { !pinned(5) }).await;
    assert!(pinned(4), "the used one stays");

    // The default again: every playlist's.
    let r = call(
        b,
        "PUT",
        "/api/v1/codex/keep",
        k,
        Some(json!({"keep": "all"})),
    )
    .await;
    ok(&r, 200, "keep all");
    until("every playlist is kept", 60, || async {
        (0..lists.len()).all(pinned) && availability(b, &key, &col, &lists[3].2).await == "online"
    })
    .await;
    t.end().await;
}
