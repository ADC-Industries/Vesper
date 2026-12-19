//! Bins between two campuses (IDN's library sync, as in `campuses`): a bin folder deleted with
//! its bins kept, for every campus, keeps them at the other campus a level up (none into its
//! trash); a bin moved to another folder moves there at the other campus too and stays; a
//! bin moved into a new folder (made by that move, by a bin made just before, or a folder's
//! set that stood empty for a while) arrives there, and no bin is made of the folder's set.
//! Synthetic pictures only.

use super::campuses::{
    SYNC_WAIT, bins_of, ok, publish_and_take, settle, start_plain, stills, sync_round,
};
use crate::common::*;
use serde_json::json;
use std::time::Instant;
use vesper_server::RunningServer;
use vesper_server::codex::bin_sets;
use vesper_server::codex::content_sets as cs;

/// As `campuses`' `until!`: waits (up to [`SYNC_WAIT`]) for `check` to give something, one
/// round of the campuses' sync between two looks.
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
}

/// Bin `name` of collection `c` on `server`: its folder and library items.
fn bin_named(server: &RunningServer, c: &str, name: &str) -> Option<(Vec<String>, Vec<String>)> {
    bins_of(server, c)
        .into_iter()
        .find(|(n, ..)| n == name)
        .map(|(_, f, ids)| (f, ids))
}

/// The trash entries on `server` named `name`.
async fn trashed(server: &RunningServer, name: &str) -> Vec<serde_json::Value> {
    get_json(server.addr, "/api/v1/codex/trash")
        .await
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|x| x["name"] == name)
        .collect()
}

/// A bin folder deleted at A with "keep its bins" (`contents=up`) for every campus: at B the
/// bin isn't put into the trash, it sits a level up with its items, as at A (bug run 8, O1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_deleted_everywhere_with_its_bins_kept_keeps_them_at_the_other_campus() {
    let (fx_a, fx_b) = (fixture("bins-campus1-a"), fixture("bins-campus1-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    settle(&[&a, &b]).await;

    let r = http(
        a.addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Seasons"], "contents": "up", "everywhere": true})),
    )
    .await;
    ok(&r, 200, "delete the folder, its bins kept, everywhere");
    assert_eq!(
        bin_named(&a, &main_a, "Stills"),
        Some((Vec::new(), items.clone())),
        "A's bin a level up"
    );
    until!(&[&a, &b]; "B's bin is a level up with its items", {
        let at_b = bin_named(&b, &c_b, "Stills");
        (
            at_b.as_ref()
                .filter(|(f, ids)| f.is_empty() && *ids == items)
                .map(|_| ()),
            format!("{at_b:?} / B's trash {:?}", trashed(&b, "Stills").await),
        )
    });
    settle(&[&a, &b]).await;
    settle(&[&a, &b]).await;
    for (campus, server, c, dir) in [("A", &a, &main_a, &fx_a.dir), ("B", &b, &c_b, &fx_b.dir)] {
        assert_eq!(
            bin_named(server, c, "Stills"),
            Some((Vec::new(), items.clone())),
            "{campus}: kept a level up: {:?}",
            bins_of(server, c)
        );
        assert!(
            trashed(server, "Stills").await.is_empty(),
            "{campus}: nothing in the trash"
        );
        let record = bin_sets::Record::load(&dir.join("codex"));
        assert!(record.gone_elsewhere.is_empty(), "{campus}: {record:?}");
        // (The folder's set goes at the campus's next pass: within a minute.)
        until!(&[&a, &b]; format!("{campus}: the folder's set is gone"), {
            let record = bin_sets::Record::load(&dir.join("codex"));
            let gone = !record.folders.keys().any(|k| k.ends_with("/Seasons"));
            (gone.then_some(()), format!("{:?}", record.folders))
        });
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Bin "Stills" moved at A from folder "Seasons" into folder "Archive" (another bin's): it
/// moves there at B too, and after two more settled rounds neither campus has moved its set
/// again (no `moved` event for it, its place the same at both) (bug run 8, O2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bin_moved_to_another_folder_moves_at_the_other_campus_and_stays() {
    let (fx_a, fx_b) = (fixture("bins-campus2-a"), fixture("bins-campus2-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    let r = http(
        a.addr,
        "POST",
        "/api/v1/media-bins",
        &[],
        Some(json!({"name": "Loops", "folder": ["Archive"]})),
    )
    .await;
    ok(&r, 201, "create the bin Loops");
    until!(&[&a, &b]; "Loops arrives at B", {
        let at_b = bin_named(&b, &c_b, "Loops");
        (
            at_b.as_ref()
                .filter(|(f, _)| *f == vec!["Archive".to_string()])
                .map(|_| ()),
            format!("{:?}", bins_of(&b, &c_b)),
        )
    });
    settle(&[&a, &b]).await;

    let (bin, _) = stills(&a, &main_a);
    let set = bin_sets::Record::load(&fx_a.dir.join("codex")).bins[&bin]
        .set
        .clone();
    let r = http(
        a.addr,
        "PUT",
        &format!("/api/v1/media-bins/{}", bin.0),
        &[],
        Some(json!({"folder": ["Archive"]})),
    )
    .await;
    ok(&r, 200, "move Stills into Archive");
    let archive = vec!["Archive".to_string()];
    until!(&[&a, &b]; "Stills is in Archive at B", {
        let at_b = bin_named(&b, &c_b, "Stills");
        (
            at_b.as_ref()
                .filter(|(f, ids)| *f == archive && *ids == items)
                .map(|_| ()),
            format!("{:?}", bins_of(&b, &c_b)),
        )
    });
    settle(&[&a, &b]).await;

    // Where the set is at each campus, and the place in its events read from.
    let parent = |s: &RunningServer| {
        cs::read_set(&s.shared.library, &set, &[cs::PART_KIND])
            .map(|x| x.parent)
            .unwrap_or_else(|e| panic!("the bin's set: {e}"))
    };
    let seq = |s: &RunningServer| match cs::catch_up(&s.shared.library, 0, Some(&set)).unwrap() {
        cs::CatchUp::Events { seq, .. } | cs::CatchUp::Reset { seq } => seq,
    };
    let (parent_a, parent_b) = (parent(&a), parent(&b));
    assert_eq!(parent_a, parent_b, "one place at both");
    let (seq_a, seq_b) = (seq(&a), seq(&b));
    settle(&[&a, &b]).await;
    settle(&[&a, &b]).await;
    for (server, c, since, was) in [
        (&a, &main_a, seq_a, &parent_a),
        (&b, &c_b, seq_b, &parent_b),
    ] {
        assert_eq!(&parent(server), was, "the set wasn't moved again");
        let moved: Vec<cs::SetEvent> =
            match cs::catch_up(&server.shared.library, since, Some(&set)).unwrap() {
                cs::CatchUp::Events { events, .. } => events
                    .into_iter()
                    .filter(|e| e.set == set && e.change == cs::SetChange::Other("moved".into()))
                    .collect(),
                cs::CatchUp::Reset { .. } => panic!("the set events were lost"),
            };
        assert!(moved.is_empty(), "the set moved again: {moved:?}");
        assert_eq!(
            bin_named(server, c, "Stills"),
            Some((archive.clone(), items.clone())),
            "{:?}",
            bins_of(server, c)
        );
        assert_eq!(
            bin_named(server, c, "Loops").map(|(f, _)| f),
            Some(archive.clone())
        );
        assert!(
            bin_named(server, c, "Seasons").is_none(),
            "no bin made of the folder left empty: {:?}",
            bins_of(server, c)
        );
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Collection `c`'s manual bins on `server`, sorted: (name, folder, library items).
fn sorted_bins(server: &RunningServer, c: &str) -> Vec<(String, Vec<String>, Vec<String>)> {
    let mut v = bins_of(server, c);
    v.sort();
    v
}

/// Where `server`'s library's set events are now.
fn events_now(server: &RunningServer) -> u64 {
    match cs::catch_up(&server.shared.library, 0, None).unwrap() {
        cs::CatchUp::Events { seq, .. } | cs::CatchUp::Reset { seq } => seq,
    }
}

/// Waits until B's bins are A's (names, folders, items: no bin at B that A hasn't), then
/// checks that nothing changes over two more settled rounds: the bins at both the same, and
/// no `moved` event for set `set` at either.
async fn same_and_still(
    (a, main_a): (&RunningServer, &str),
    (b, c_b): (&RunningServer, &str),
    set: &str,
) {
    until!(&[a, b]; "B's bins are A's", {
        let (x, y) = (sorted_bins(a, main_a), sorted_bins(b, c_b));
        ((x == y).then_some(()), format!("A {x:?} / B {y:?}"))
    });
    settle(&[a, b]).await;
    let bins = sorted_bins(a, main_a);
    let since = (events_now(a), events_now(b));
    settle(&[a, b]).await;
    settle(&[a, b]).await;
    for (campus, server, c, since) in [("A", a, main_a, since.0), ("B", b, c_b, since.1)] {
        assert_eq!(sorted_bins(server, c), bins, "{campus}: the bins changed");
        let moved: Vec<cs::SetEvent> =
            match cs::catch_up(&server.shared.library, since, Some(set)).unwrap() {
                cs::CatchUp::Events { events, .. } => events
                    .into_iter()
                    .filter(|e| e.set == set && e.change == cs::SetChange::Other("moved".into()))
                    .collect(),
                cs::CatchUp::Reset { .. } => panic!("{campus}: the set events were lost"),
            };
        assert!(
            moved.is_empty(),
            "{campus}: the bin's set moved again: {moved:?}"
        );
    }
}

/// Moves bin `bin` at `server` into folder `folder`.
async fn move_bin(server: &RunningServer, bin: model::MediaBinId, folder: &[&str]) {
    let r = http(
        server.addr,
        "PUT",
        &format!("/api/v1/media-bins/{}", bin.0),
        &[],
        Some(json!({"folder": folder})),
    )
    .await;
    ok(&r, 200, "move the bin");
}

/// A bin moved at A into a new folder, the folder made by that move; then into another new
/// folder made just before by a new bin: at B it sits in the new folder, no bin is made of
/// the folder's set, and nothing changes over two more settled rounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bin_moved_into_a_new_folder_arrives_there_and_no_bin_is_made_of_the_folder() {
    let (fx_a, fx_b) = (fixture("bins-campus3-a"), fixture("bins-campus3-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    settle(&[&a, &b]).await;
    let (bin, _) = stills(&a, &main_a);
    let set = bin_sets::Record::load(&fx_a.dir.join("codex")).bins[&bin]
        .set
        .clone();

    // One edit: the folder made by the move.
    move_bin(&a, bin, &["Fresh"]).await;
    same_and_still((&a, &main_a), (&b, &c_b), &set).await;
    assert_eq!(
        bin_named(&b, &c_b, "Stills"),
        Some((vec!["Fresh".to_string()], items.clone()))
    );

    // Two edits: a new bin makes the folder, the move follows at once.
    let r = http(
        a.addr,
        "POST",
        "/api/v1/media-bins",
        &[],
        Some(json!({"name": "Intro", "folder": ["Later"]})),
    )
    .await;
    ok(&r, 201, "create the bin Intro");
    move_bin(&a, bin, &["Later"]).await;
    same_and_still((&a, &main_a), (&b, &c_b), &set).await;
    assert_eq!(
        bin_named(&b, &c_b, "Stills"),
        Some((vec!["Later".to_string()], items.clone()))
    );
    assert_eq!(
        bin_named(&b, &c_b, "Intro").map(|(f, _)| f),
        Some(vec!["Later".to_string()])
    );
    for (campus, server, c) in [("A", &a, &main_a), ("B", &b, &c_b)] {
        for folder in ["Fresh", "Later"] {
            assert!(
                bin_named(server, c, folder).is_none(),
                "{campus}: no bin made of the folder {folder}: {:?}",
                bins_of(server, c)
            );
        }
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// A new folder's set that stands empty at A while a round of the sync passes (as the
/// Codex's pass makes a folder's set before it moves the bin in, or anyone in the library's
/// tools): B doesn't make a bin of it; the bin then moved into that folder at A sits there at
/// B, with no bin fighting the folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_folder_left_empty_for_a_while_never_becomes_a_bin() {
    let (fx_a, fx_b) = (fixture("bins-campus4-a"), fixture("bins-campus4-b"));
    let place_dir = fx_a.dir.join("campus-place");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (a, b) = (start_plain(&fx_a).await, start_plain(&fx_b).await);
    let (main_a, c_b, items) = publish_and_take(&a, &b, &place_dir, "both", "both", "all").await;
    settle(&[&a, &b]).await;
    let record_a = bin_sets::Record::load(&fx_a.dir.join("codex"));
    let col_a: model::CollectionId = main_a.parse().unwrap();
    let top = record_a.collections[&col_a].clone();
    let (bin, _) = stills(&a, &main_a);
    let set = record_a.bins[&bin].set.clone();

    // The folder's set made at A, empty, as the Codex makes it.
    let made = a
        .shared
        .library
        .local_request(json!({"op": "set_make", "name": "Empty", "parent": top,
                              "holder": vesper_server::codex::library::HOLDER}))
        .unwrap();
    let empty = made["id"].as_str().unwrap().to_string();
    let seen = until!(&[&a, &b]; "the empty set arrives at B", {
        let here = cs::read_set(&b.shared.library, &empty, &[cs::PART_KIND]).is_ok();
        (here.then(|| events_now(&b)), String::new())
    });
    // B's pass has run since (its record's place in the events is past the set's arrival).
    until!(&[&a, &b]; "a pass at B after the set arrived", {
        let at = bin_sets::Record::load(&fx_b.dir.join("codex")).seq;
        (at.filter(|s| *s >= seen).map(|_| ()), format!("{at:?} < {seen}"))
    });
    settle(&[&a, &b]).await;
    assert!(
        bin_named(&b, &c_b, "Empty").is_none(),
        "no bin made of an empty folder's set: {:?}",
        bins_of(&b, &c_b)
    );

    // The bin moved into that folder at A (the Codex finds the set again by its name).
    move_bin(&a, bin, &["Empty"]).await;
    same_and_still((&a, &main_a), (&b, &c_b), &set).await;
    assert_eq!(
        bin_named(&b, &c_b, "Stills"),
        Some((vec!["Empty".to_string()], items.clone()))
    );
    let parent = cs::read_set(&b.shared.library, &set, &[cs::PART_KIND])
        .unwrap()
        .parent;
    assert_eq!(
        parent.as_deref(),
        Some(empty.as_str()),
        "in the folder's set"
    );
    for (campus, server, c) in [("A", &a, &main_a), ("B", &b, &c_b)] {
        assert!(
            bin_named(server, c, "Empty").is_none(),
            "{campus}: no bin made of the folder's set: {:?}",
            bins_of(server, c)
        );
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}
