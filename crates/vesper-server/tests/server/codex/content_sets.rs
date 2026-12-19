//! The collections' content on the media library's part sets (the publish pass,
//! `vesper_codex::content_publish`): the conversion at start (a copy kept in `pre-sets/`, the
//! fixture's presentations, shelf and playlist published, `codex/content-sets.json`), an edit
//! published to the same entry and item, what reaches the sets from elsewhere read back (a
//! changed entry, a new one; `vesper_codex::content_readback`), a delete taking the entry and
//! its content file; a document changed here and elsewhere waiting for a choice, settled both
//! ways (`/codex/content/choices`, `/codex/documents/{kind}/{id}/choose`, the Undo of
//! "theirs" by the version its answer names); a delete's scope (refused "everywhere" while not
//! synced, taken once synced) and what happens to a bin's or folder's contents, with what moved
//! put back by the trash restore; "Accept deletes made everywhere" reaching the collection's
//! set.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};
use vesper_server::RunningServer;
use vesper_server::codex::content_file::{ContentFile, ContentFormat};
use vesper_server::codex::content_publish::{self, RECORD_LOCK, Record};
use vesper_server::codex::content_sets::{self as cs, ContentWrite, EntryKind, Part};

/// A presentation as another campus's Codex publishes it.
fn their_file(p: &model::Presentation) -> ContentWrite {
    let file = ContentFile::of(
        ContentFormat::Presentation,
        &serde_json::to_value(p).unwrap(),
        Default::default(),
    )
    .unwrap();
    ContentWrite::of(&file, "elsewhere", "Elsewhere", None).unwrap()
}

/// Waits (up to a minute) until presentation `id` answers with `name`.
async fn wait_name(addr: SocketAddr, id: &str, name: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let r = http(
            addr,
            "GET",
            &format!("/api/v1/presentations/{id}"),
            &[],
            None,
        )
        .await;
        if r.status == 200 && r.json()["name"] == name {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{id} named {name:?}: {} {}",
            r.status,
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn record(dir: &Path) -> Record {
    Record::load(&dir.join("codex"))
}

/// Waits (up to a minute) until `done` holds for the record.
async fn wait_record(dir: &Path, what: &str, done: impl Fn(&Record) -> bool) -> Record {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let r = record(dir);
        if done(&r) {
            return r;
        }
        assert!(Instant::now() < deadline, "{what}: {r:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn main_collection(addr: SocketAddr) -> model::CollectionId {
    get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

fn entries(
    server: &RunningServer,
    r: &Record,
    c: model::CollectionId,
    part: Part,
) -> Vec<cs::ContentEntry> {
    cs::list_part(&server.shared.library, &r.collections[&c].parts, part).unwrap()
}

async fn edit(addr: SocketAddr, id: &str, body: Value) {
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/presentations/{id}/edits"),
        &[],
        Some(body),
    )
    .await;
    assert_eq!(r.status, 200, "edit: {}", String::from_utf8_lossy(&r.body));
}

/// Waits for a publish pass (and its read-back) run after now: the fixture's second
/// presentation renamed `marker` now, and that published. A pass is never cut short of
/// either, so what it would have done by now is done.
async fn a_pass_after_now(
    server: &RunningServer,
    fx: &Fixture,
    c: model::CollectionId,
    marker: &str,
) {
    let key = content_publish::doc_key(EntryKind::Presentation, fx.second.id.0);
    edit(
        server.addr,
        &fx.second.id.0.to_string(),
        json!({"ops": [{"type": "setPresentation", "name": marker}]}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        // (Under the lock: no pass half done.)
        let done = {
            let _no_pass = RECORD_LOCK.lock().await;
            let r = record(&fx.dir);
            r.collections[&c].docs.get(&key).is_some_and(|d| {
                cs::entries_by_id(&server.shared.library, std::slice::from_ref(&d.entry))
                    .is_ok_and(|e| e.entries.iter().any(|e| e.name == marker))
            })
        };
        if done {
            return;
        }
        assert!(Instant::now() < deadline, "a pass publishes {marker:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_collections_content_is_published_to_its_part_sets() {
    let fx = fixture("content-sets");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let c = main_collection(addr).await;

    // The conversion: every document published once, a copy of the documents kept.
    let r = wait_record(&fx.dir, "the conversion", |r| {
        r.collections.get(&c).is_some_and(|x| x.converted)
    })
    .await;
    let rec = &r.collections[&c];
    assert!(rec.pre_sets);
    let pre = fx
        .dir
        .join("codex/collections")
        .join(c.to_string())
        .join(content_publish::PRE_SETS);
    assert!(
        pre.join("presentation")
            .join(format!("{}.json", fx.song.id.0))
            .is_file()
    );
    let song_key = content_publish::doc_key(EntryKind::Presentation, fx.song.id.0);
    let second_key = content_publish::doc_key(EntryKind::Presentation, fx.second.id.0);
    for k in [
        &song_key,
        &second_key,
        &content_publish::doc_key(EntryKind::Library, fx.library.id.0),
        &content_publish::doc_key(EntryKind::Playlist, fx.playlist.id.0),
    ] {
        assert!(
            rec.docs.contains_key(k),
            "{k} published: {:?}",
            rec.docs.keys()
        );
    }
    assert!(
        rec.folders
            .contains_key(&content_publish::library_folder_key(fx.library.id.0))
    );
    assert!(
        rec.folders
            .contains_key(&content_publish::playlist_folder_key(fx.folder.id.0))
    );
    let pres = entries(&server, &r, c, Part::Presentations);
    let song = pres
        .iter()
        .find(|e| e.id == rec.docs[&song_key].entry)
        .expect("the song's entry");
    assert_eq!(song.name, fx.song.name);
    assert_eq!(
        song.folder.as_deref(),
        Some(
            rec.folders[&content_publish::library_folder_key(fx.library.id.0)]
                .id
                .as_str()
        ),
        "in its shelf's folder"
    );
    // Content files are no media: the media list doesn't show them.
    let item = song.item.clone().unwrap();
    let media = get_json(addr, "/api/v1/codex/library").await.to_string();
    assert!(!media.contains(&item), "a content file listed as media");

    // An edit: the same entry and item, published within seconds.
    let pid = fx.song.id.0.to_string();
    edit(
        addr,
        &pid,
        json!({"ops": [{"type": "setPresentation", "name": "Renamed Example"}]}),
    )
    .await;
    let r = wait_record(&fx.dir, "the edit published", |r| {
        let d = &r.collections[&c].docs[&song_key];
        d.entry_rev > rec.docs[&song_key].entry_rev
    })
    .await;
    let now = &r.collections[&c].docs[&song_key];
    assert_eq!(now.entry, rec.docs[&song_key].entry);
    assert_eq!(
        now.item.as_deref(),
        Some(item.as_str()),
        "the item keeps its id"
    );
    let e = cs::entries_by_id(&server.shared.library, std::slice::from_ref(&now.entry)).unwrap();
    assert_eq!(e.entries[0].name, "Renamed Example");

    // Read back: the song's entry changed elsewhere (another campus's content file).
    let mut theirs = fx.song.clone();
    theirs.name = "Renamed At Another Campus".into();
    cs::change_entry(
        &server.shared.library,
        &now.set,
        &now.entry,
        now.entry_rev,
        false,
        &their_file(&theirs),
    )
    .unwrap();
    wait_name(addr, &pid, "Renamed At Another Campus").await;
    let p = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    assert_eq!(
        p["library"],
        fx.library.id.0.to_string(),
        "still on its shelf"
    );
    // …and not published straight back: the entry keeps the revision it was read at (looked
    // at once a pass after the read has run).
    a_pass_after_now(&server, &fx, c, "Pass Marker One").await;
    let r = record(&fx.dir);
    let read = &r.collections[&c].docs[&song_key];
    let e = cs::entries_by_id(&server.shared.library, std::slice::from_ref(&read.entry)).unwrap();
    assert_eq!(e.entries[0].rev, read.entry_rev);
    // A presentation new from elsewhere, at the part's top: added here.
    let mut new = fx.second.clone();
    new.id = model::PresentationId::new();
    new.name = "From Another Campus".into();
    cs::make_entry(&server.shared.library, &read.set, &their_file(&new)).unwrap();
    wait_name(addr, &new.id.0.to_string(), "From Another Campus").await;

    // A delete: its entry goes, with its content file.
    let second_item = r.collections[&c].docs[&second_key].item.clone().unwrap();
    let d = http(
        addr,
        "DELETE",
        &format!("/api/v1/presentations/{}", fx.second.id.0),
        &[],
        None,
    )
    .await;
    assert_eq!(d.status, 200, "{}", String::from_utf8_lossy(&d.body));
    let r = wait_record(&fx.dir, "the delete published", |r| {
        !r.collections[&c].docs.contains_key(&second_key)
    })
    .await;
    assert!(
        !entries(&server, &r, c, Part::Presentations)
            .iter()
            .any(|e| e.item.as_deref() == Some(second_item.as_str()))
    );
    assert!(
        server
            .shared
            .library
            .server()
            .unwrap()
            .item(&second_item)
            .is_none(),
        "the content file in the library's trash"
    );
    server.shutdown().await.unwrap();
}

/// The JSON of `GET /codex/content/choices`.
async fn choices(addr: SocketAddr) -> Value {
    get_json(addr, "/api/v1/codex/content/choices").await
}

/// The song changed at "another campus" and edited here before the publish pass ran (the
/// pass held off meanwhile): it waits for a choice.
async fn changed_both_ways(
    server: &RunningServer,
    fx: &Fixture,
    c: model::CollectionId,
    theirs: &str,
    mine: &str,
) {
    let key = content_publish::doc_key(EntryKind::Presentation, fx.song.id.0);
    {
        let _no_pass = RECORD_LOCK.lock().await;
        let d = record(&fx.dir).collections[&c].docs[&key].clone();
        let now =
            cs::entries_by_id(&server.shared.library, std::slice::from_ref(&d.entry)).unwrap();
        let mut t = fx.song.clone();
        t.name = theirs.into();
        cs::change_entry(
            &server.shared.library,
            &d.set,
            &d.entry,
            now.entries[0].rev,
            false,
            &their_file(&t),
        )
        .unwrap();
        edit(
            server.addr,
            &fx.song.id.0.to_string(),
            json!({"ops": [{"type": "setPresentation", "name": mine}]}),
        )
        .await;
    }
    wait_record(&fx.dir, "the song waits for a choice", |r| {
        r.collections[&c].docs[&key].needs_choice
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_changed_here_and_elsewhere_waits_for_a_choice_settled_both_ways() {
    let fx = fixture("content-choices");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let c = main_collection(addr).await;
    wait_record(&fx.dir, "the conversion", |r| {
        r.collections.get(&c).is_some_and(|x| x.converted)
    })
    .await;
    let pid = fx.song.id.0.to_string();
    let none = choices(addr).await;
    assert_eq!(none["collections"], json!([]), "nothing waits: {none}");

    // Theirs: their version read in, this one kept in the history.
    let t0 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    changed_both_ways(&server, &fx, c, "Their Version", "My Version").await;
    let list = choices(addr).await;
    let col = &list["collections"][0];
    assert_eq!(col["collection"], c.to_string(), "{list}");
    assert_eq!(col["synced"], false);
    assert_eq!(col["campuses"], json!([]));
    let ch = &col["choices"][0];
    assert_eq!(ch["kind"], "presentation", "{list}");
    assert_eq!(ch["id"], pid);
    assert_eq!(ch["why"], "changedElsewhere");
    assert_eq!(ch["mine"]["name"], "My Version");
    assert_eq!(ch["theirs"]["name"], "Their Version");
    assert_eq!(ch["mine"]["count"], ch["theirs"]["count"], "slides: {ch}");
    // The other side's time: when its entry was changed (IDN's `changed`).
    let at = ch["theirs"]["changedAt"].as_u64().expect("a time");
    assert!(at >= t0, "{t0} <= {at}: {ch}");
    assert_eq!(col["held"], json!([]));
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/codex/documents/presentation/{pid}/choose"),
        &[],
        Some(json!({"take": "theirs"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let answer = r.json();
    assert_eq!(answer["collections"], json!([]), "settled");
    wait_name(addr, &pid, "Their Version").await;
    let versions = get_json(addr, &format!("/api/v1/codex/history/presentation/{pid}")).await;
    assert!(
        versions.to_string().contains("My Version"),
        "this campus's version kept in the history: {versions}"
    );
    // The answer names the version kept: its Undo restores exactly that one.
    let replaced = &answer["replaced"];
    assert_eq!(replaced["kind"], "presentation", "{answer}");
    assert_eq!(replaced["id"], pid);
    let version = replaced["version"].as_str().expect("a version").to_string();
    let kept = get_json(
        addr,
        &format!("/api/v1/codex/history/presentation/{pid}/{version}"),
    )
    .await;
    assert!(kept.to_string().contains("My Version"), "{kept}");
    let undo = http(
        addr,
        "POST",
        &format!("/api/v1/codex/history/presentation/{pid}/{version}/restore"),
        &[],
        None,
    )
    .await;
    assert_eq!(undo.status, 200, "{}", String::from_utf8_lossy(&undo.body));
    wait_name(addr, &pid, "My Version").await;
    // …published to the entry like any edit, before the next round.
    let key = content_publish::doc_key(EntryKind::Presentation, fx.song.id.0);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let d = record(&fx.dir).collections[&c].docs[&key].clone();
        let e = cs::entries_by_id(&server.shared.library, std::slice::from_ref(&d.entry)).unwrap();
        if e.entries[0].name == "My Version" {
            break;
        }
        assert!(Instant::now() < deadline, "the undo published: {d:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Mine: this version written over the entry, the document as it is.
    changed_both_ways(&server, &fx, c, "Their Second", "My Second").await;
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/codex/documents/presentation/{pid}/choose"),
        &[],
        Some(json!({"take": "mine", "collection": c})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        r.json().get("replaced").is_none(),
        "mine replaces nothing here"
    );
    let d = record(&fx.dir).collections[&c].docs[&key].clone();
    assert!(!d.needs_choice);
    let e = cs::entries_by_id(&server.shared.library, std::slice::from_ref(&d.entry)).unwrap();
    assert_eq!(e.entries[0].name, "My Second");
    // (Nothing read back over it: looked at once a pass after the choice has run.)
    a_pass_after_now(&server, &fx, c, "Pass Marker Two").await;
    let now = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    assert_eq!(now["name"], "My Second", "{now}");

    // Nothing waits any more: a choice is refused; an unknown kind too.
    let again = http(
        addr,
        "POST",
        &format!("/api/v1/codex/documents/presentation/{pid}/choose"),
        &[],
        Some(json!({"take": "mine"})),
    )
    .await;
    assert_eq!(
        again.status,
        404,
        "{}",
        String::from_utf8_lossy(&again.body)
    );
    let bad = http(
        addr,
        "POST",
        &format!("/api/v1/codex/documents/timer/{pid}/choose"),
        &[],
        Some(json!({"take": "mine"})),
    )
    .await;
    assert_eq!(bad.status, 400, "{}", String::from_utf8_lossy(&bad.body));
    server.shutdown().await.unwrap();
}

fn status_of(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

/// A manual bin in `folder` holding the fixture's picture `n` times: its id.
async fn bin_doc(addr: SocketAddr, fx: &Fixture, name: &str, folder: &[&str], n: usize) -> String {
    let bin = model::MediaBin {
        name: name.into(),
        folder: folder.iter().map(|s| s.to_string()).collect(),
        kind: model::MediaBinKind::Manual {
            items: (0..n)
                .map(|_| model::MediaBinItem {
                    id: model::MediaBinItemId::new(),
                    name: None,
                    enabled: true,
                    trigger: model::MediaTrigger::new(fx.asset.id, model::MediaLayer::Background),
                    added_at: None,
                })
                .collect(),
        },
        ..model::MediaBin::default()
    };
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins",
        &[],
        Some(json!({"document": bin})),
    )
    .await;
    status_of(&r, 201, "create a bin");
    bin.id.0.to_string()
}

async fn bin_of(addr: SocketAddr, id: &str) -> (u16, Value) {
    let r = http(addr, "GET", &format!("/api/v1/media-bins/{id}"), &[], None).await;
    (r.status, r.json())
}

fn items_of(b: &Value) -> usize {
    b["items"].as_array().map_or(0, |a| a.len())
}

async fn playlist_folder(addr: SocketAddr, name: &str, parent: Option<&str>) -> String {
    let mut body = json!({"name": name, "kind": "folder"});
    if let Some(p) = parent {
        body["parent"] = json!(p);
    }
    let r = http(addr, "POST", "/api/v1/playlists", &[], Some(body)).await;
    let v = status_of(&r, 201, "create a folder");
    v["id"].as_str().unwrap().to_string()
}

/// Restores the trash entry a delete's answer names, with or without its put-back.
async fn restore(addr: SocketAddr, deleted: &Value, put_back: bool) -> Value {
    let entry = deleted["trashEntry"]
        .as_str()
        .unwrap_or_else(|| panic!("a trash entry: {deleted}"));
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/codex/trash/{entry}/restore"),
        &[],
        Some(json!({"putBack": put_back})),
    )
    .await;
    status_of(&r, 200, "the restore")
}

async fn put_parent(addr: SocketAddr, id: &str, parent: Value) {
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/playlists/{id}"),
        &[],
        Some(json!({"parent": parent})),
    )
    .await;
    status_of(&r, 200, "a playlist moved");
}

async fn parent_of(addr: SocketAddr, id: &str) -> (u16, Value) {
    let r = http(addr, "GET", &format!("/api/v1/playlists/{id}"), &[], None).await;
    (r.status, r.json()["parent"].clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_take_a_scope_and_say_what_happens_to_contents() {
    let fx = fixture("content-deletes");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let c = main_collection(addr).await;
    wait_record(&fx.dir, "the conversion", |r| {
        r.collections.get(&c).is_some_and(|x| x.converted)
    })
    .await;
    let synced = get_json(addr, "/api/v1/codex/content/synced").await;
    let mine = synced
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["collection"] == c.to_string())
        .cloned()
        .unwrap();
    assert_eq!(mine["synced"], false, "{synced}");

    // Not synced: "everywhere" refused, nothing deleted.
    let second = fx.second.id.0.to_string();
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/presentations/{second}?everywhere=true"),
        &[],
        None,
    )
    .await;
    status_of(&r, 400, "everywhere while not synced");
    assert!(String::from_utf8_lossy(&r.body).contains("isn't synced"));
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{second}"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "still there");
    // A media item taken out of a bin "everywhere" while not synced: refused too, the bin
    // as it was.
    let bin = bin_doc(addr, &fx, "Scope Example", &[], 2).await;
    let item = bin_of(addr, &bin).await.1["items"][0]["id"].clone();
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/media-bins/{bin}/edits?everywhere=true"),
        &[],
        Some(json!({"ops": [{"type": "removeItem", "item": item}]})),
    )
    .await;
    status_of(&r, 400, "a bin item out everywhere while not synced");
    assert!(String::from_utf8_lossy(&r.body).contains("isn't synced"));
    assert_eq!(items_of(&bin_of(addr, &bin).await.1), 2);
    // Here only: taken out.
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/media-bins/{bin}/edits"),
        &[],
        Some(json!({"ops": [{"type": "removeItem", "item": item}]})),
    )
    .await;
    status_of(&r, 200, "a bin item out here");
    assert_eq!(items_of(&bin_of(addr, &bin).await.1), 1);

    // A playlist folder with a playlist in it: its contents must be said.
    let folder = fx.folder.id.0.to_string();
    let playlist = fx.playlist.id.0.to_string();
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{folder}"),
        &[],
        None,
    )
    .await;
    status_of(&r, 409, "a folder with contents, nothing said");
    // Up a level: the playlist at the top.
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{folder}?contents=up"),
        &[],
        None,
    )
    .await;
    let up = status_of(&r, 200, "contents up");
    assert_eq!(parent_of(addr, &folder).await.0, 404);
    assert_eq!(parent_of(addr, &playlist).await, (200, Value::Null));
    // The answer says what moved from where; the restore puts it back.
    assert_eq!(up["moved"]["playlists"][0]["id"], playlist, "{up}");
    assert_eq!(up["moved"]["playlists"][0]["from"], folder);
    assert_eq!(up["moved"]["playlists"][0]["to"], Value::Null);
    let back = restore(addr, &up, true).await;
    assert_eq!(back["putBack"], 1, "{back}");
    assert_eq!(back["documents"], json!([folder]), "{back}");
    assert_eq!(parent_of(addr, &playlist).await, (200, json!(folder)));
    // Moved into another folder.
    let archive = playlist_folder(addr, "Archive", None).await;
    let holder = playlist_folder(addr, "Holder", None).await;
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/playlists/{playlist}"),
        &[],
        Some(json!({"parent": holder})),
    )
    .await;
    status_of(&r, 200, "into Holder");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{holder}?contents=move&to={archive}"),
        &[],
        None,
    )
    .await;
    let moved = status_of(&r, 200, "contents moved");
    assert_eq!(parent_of(addr, &playlist).await, (200, json!(archive)));
    assert_eq!(moved["moved"]["playlists"][0]["to"], archive, "{moved}");
    // Moved on since: a put-back leaves it where it is now.
    put_parent(addr, &playlist, Value::Null).await;
    let back = restore(addr, &moved, true).await;
    assert_eq!(back["putBack"], 0, "{back}");
    assert_eq!(
        back["documents"],
        json!([holder]),
        "the folder is back: {back}"
    );
    assert_eq!(parent_of(addr, &playlist).await, (200, Value::Null));
    put_parent(addr, &playlist, json!(archive)).await;
    // Into the trash with it.
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{archive}?contents=trash"),
        &[],
        None,
    )
    .await;
    status_of(&r, 200, "contents trashed");
    assert_eq!(parent_of(addr, &playlist).await.0, 404);

    // Bins: a bin with items says what happens to them; "up" has no level for items.
    let a = bin_doc(addr, &fx, "Loops", &["Motion"], 1).await;
    let b = bin_doc(addr, &fx, "Walk-in", &["Motion", "Seasons"], 1).await;
    let target = bin_doc(addr, &fx, "Keep", &[], 0).await;
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/media-bins/{a}"),
        &[],
        None,
    )
    .await;
    status_of(&r, 409, "a bin with items, nothing said");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/media-bins/{a}?contents=up"),
        &[],
        None,
    )
    .await;
    status_of(&r, 400, "a bin's items have no level up");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/media-bins/{a}?contents=move&to={target}"),
        &[],
        None,
    )
    .await;
    let moved = status_of(&r, 200, "items moved");
    assert_eq!(bin_of(addr, &a).await.0, 404);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 1);
    let m = &moved["moved"]["items"][0];
    assert_eq!(
        (&m["from"], &m["to"]),
        (&json!(a), &json!(target)),
        "{moved}"
    );
    assert_eq!(m["items"].as_array().map(Vec::len), Some(1));
    // The bin back with its item, which leaves the bin it went into.
    let back = restore(addr, &moved, true).await;
    assert_eq!(back["putBack"], 1, "{back}");
    assert_eq!(items_of(&bin_of(addr, &a).await.1), 1);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 0);
    // A bin folder: up a level, then moved into a bin, then into the trash.
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Motion"], "contents": "up", "everywhere": true})),
    )
    .await;
    status_of(&r, 400, "everywhere while not synced");
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Motion"], "contents": "up"})),
    )
    .await;
    let up = status_of(&r, 200, "folder up");
    assert_eq!(bin_of(addr, &b).await.1["path"], json!(["Seasons"]));
    // Nothing in the trash (a bin folder is no document): the answer names the bins moved.
    assert!(up.get("trashEntry").is_none(), "{up}");
    let bins = up["moved"]["bins"].as_array().unwrap();
    let of = |id: &str| bins.iter().find(|x| x["id"] == id).cloned().unwrap();
    assert_eq!(of(&b)["from"], json!(["Motion", "Seasons"]), "{up}");
    assert_eq!(of(&b)["to"], json!(["Seasons"]));
    assert_eq!(of(&a)["from"], json!(["Motion"]));
    assert_eq!(of(&a)["to"], json!([]));
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Seasons"], "contents": "move", "to": target})),
    )
    .await;
    let gone = status_of(&r, 200, "folder moved into a bin");
    assert_eq!(gone["documents"].as_array().map(Vec::len), Some(1));
    assert_eq!(bin_of(addr, &b).await.0, 404);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 1);
    assert_eq!(gone["moved"]["items"][0]["from"], b, "{gone}");
    // Restored without the put-back: the bin back, the items stay where they went.
    let back = restore(addr, &gone, false).await;
    assert!(back.get("putBack").is_none(), "{back}");
    assert_eq!(items_of(&bin_of(addr, &b).await.1), 1);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 1);
    let old = bin_doc(addr, &fx, "Old Loops", &["Old"], 1).await;
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Old"], "contents": "trash"})),
    )
    .await;
    status_of(&r, 200, "folder trashed");
    assert_eq!(bin_of(addr, &old).await.0, 404);
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Nowhere"], "contents": "trash"})),
    )
    .await;
    status_of(&r, 404, "no such folder");
    server.shutdown().await.unwrap();
}

/// Synced (a shared place, the collection shared both ways): "everywhere" is taken and the
/// entry goes; "Accept deletes made everywhere at other campuses" off reaches the
/// collection's set (IDN's `sync {everywhere: refuse}`), on again accepts.
#[tokio::test(flavor = "multi_thread")]
async fn a_synced_collection_deletes_everywhere_and_the_opt_out_reaches_its_set() {
    let fx = fixture("content-deletes-synced");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let c = main_collection(addr).await;
    wait_record(&fx.dir, "the conversion", |r| {
        r.collections.get(&c).is_some_and(|x| x.converted)
    })
    .await;
    let place = fx.dir.join("shared-place");
    std::fs::create_dir_all(&place).unwrap();
    let settings = |accept: bool| {
        json!({"enabled": true,
               "place": {"kind": "folder", "path": place.display().to_string()},
               "campusName": "North",
               "collections": [{"collection": c, "mode": "both", "keepReady": true}],
               "acceptDeletesEverywhere": accept})
    };
    let r = http(
        addr,
        "PUT",
        "/api/v1/codex/library/sharing",
        &[],
        Some(settings(false)),
    )
    .await;
    let saved = status_of(&r, 200, "the sharing settings");
    assert_eq!(
        saved["settings"]["acceptDeletesEverywhere"], false,
        "{saved}"
    );
    let top =
        vesper_server::codex::bin_sets::Record::load(&fx.dir.join("codex")).collections[&c].clone();
    let everywhere = || {
        server.shared.library.server().and_then(|srv| {
            srv.sync_status()["sets"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| x["set"].as_str() == Some(top.as_str()))
                .map(|x| x["everywhere"].as_str().unwrap_or("accept").to_string())
        })
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while everywhere().as_deref() != Some("refuse") {
        assert!(Instant::now() < deadline, "refused: {:?}", everywhere());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let synced = get_json(addr, "/api/v1/codex/content/synced").await;
    assert!(
        synced
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["collection"] == c.to_string() && x["synced"] == true),
        "{synced}"
    );

    // A delete everywhere: taken, the entry gone.
    let key = content_publish::doc_key(EntryKind::Presentation, fx.second.id.0);
    let entry = record(&fx.dir).collections[&c].docs[&key].entry.clone();
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/presentations/{}?everywhere=true", fx.second.id.0),
        &[],
        None,
    )
    .await;
    status_of(&r, 200, "delete everywhere");
    let r = wait_record(&fx.dir, "the delete published", |r| {
        !r.collections[&c].docs.contains_key(&key)
    })
    .await;
    assert!(r.collections[&c].everywhere.is_empty(), "taken");
    assert!(
        cs::entries_by_id(&server.shared.library, &[entry])
            .unwrap()
            .entries
            .is_empty()
    );

    // On again: accepted.
    let r = http(
        addr,
        "PUT",
        "/api/v1/codex/library/sharing",
        &[],
        Some(settings(true)),
    )
    .await;
    status_of(&r, 200, "the sharing settings");
    let deadline = Instant::now() + Duration::from_secs(60);
    while everywhere().as_deref() != Some("accept") {
        assert!(Instant::now() < deadline, "accepted: {:?}", everywhere());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    server.shutdown().await.unwrap();
}

/// Bug run 8 (I6): a document read from the sets that the writer doesn't take (here a
/// playlist made a folder elsewhere: a kind a document never changes to) stays to be read
/// again at the next pass, not forgotten until its entry changes.
#[tokio::test(flavor = "multi_thread")]
async fn a_document_the_writer_skips_is_read_again() {
    let fx = fixture("content-skipped");
    let server = start_server(&fx, true, false).await;
    let c = main_collection(server.addr).await;
    wait_record(&fx.dir, "the conversion", |r| {
        r.collections.get(&c).is_some_and(|x| x.converted)
    })
    .await;
    let key = content_publish::doc_key(EntryKind::Playlist, fx.playlist.id.0);
    let d = {
        let _no_pass = RECORD_LOCK.lock().await;
        let d = record(&fx.dir).collections[&c].docs[&key].clone();
        let now =
            cs::entries_by_id(&server.shared.library, std::slice::from_ref(&d.entry)).unwrap();
        let mut folder = fx.playlist.clone();
        folder.kind = model::PlaylistNodeKind::Folder;
        let file = ContentFile::of(ContentFormat::Playlist, &folder, Default::default()).unwrap();
        let w = ContentWrite::of(&file, "elsewhere", "Elsewhere", None).unwrap();
        cs::change_entry(
            &server.shared.library,
            &d.set,
            &d.entry,
            now.entries[0].rev,
            false,
            &w,
        )
        .unwrap();
        d
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        // (Under the lock: as a pass left it.)
        let kept = {
            let _no_pass = RECORD_LOCK.lock().await;
            record(&fx.dir).retry.contains_key(&d.entry)
        };
        if kept {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "kept to read again: {:?}",
            record(&fx.dir)
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let p = get_json(
        server.addr,
        &format!("/api/v1/playlists/{}", fx.playlist.id.0),
    )
    .await;
    assert_eq!(
        p["items"].as_array().map(Vec::len),
        Some(fx.items().len()),
        "still the playlist it was, not made a folder: {p}"
    );
    server.shutdown().await.unwrap();
}
