//! The media library in the cloud (`/api/v1/site/cloud-library`, `vesper_codex::cloud_library`),
//! with a FOLDER location and synthetic pictures only:
//!
//! - files go once their copy is checked and the disk wants room, not those of media bins; one
//!   in the cloud keeps its picture, comes back when it is triggered, and stays then;
//! - turned off, everything comes back first, and the copies go only when asked;
//! - the storage gone and back, a copy with other bytes, an upload cut off
//!   by a service and by a restart, a file in use, a file changed after its copy: no file is
//!   ever lost, and each is said in plain words;
//! - a server that takes a lost one's place; a show box using a file that is only in the cloud;
//! - admins only.
//!
//! IDN's rule sends a file minutes after it came in, so the tests ask for the copies themselves.
//! `keepFreeGb` 100000 (100 TB) is a disk that always wants room.

use super::*;
use crate::codex::showbox::{availability, codex_status, until, upload, wait_client};
use idn_library::server::LibraryServer;
use model::MediaBin;
use std::path::PathBuf;

const PATH: &str = "/api/v1/site/cloud-library";
const STORAGE: &str = "/api/v1/site/storage";
const ALWAYS: u32 = 100_000;

/// A picture nothing else has the bytes of, over 1 MB (smaller files stay).
fn noise(seed: u32) -> Vec<u8> {
    let mut n = seed.wrapping_mul(2_654_435_761) | 1;
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(720, 720, |_, _| {
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        image::Rgb([n as u8, (n >> 8) as u8, (n >> 16) as u8])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

/// A server with its site, a storage folder and the media library in it.
struct Lab {
    fx: Fixture,
    server: RunningServer,
    store: PathBuf,
    location: String,
    collection: String,
    /// A paired PC's key (everyone is an admin here).
    key: String,
    /// The media bin.
    bin: String,
}

/// A picture in the library.
#[derive(Clone)]
struct Picture {
    asset: String,
    item: String,
    bytes: Vec<u8>,
}

fn on(location: &str, keep_free_gb: u32) -> Value {
    json!({"on": true, "location": location, "keepFreeGb": keep_free_gb, "recordings": false})
}

impl Lab {
    async fn new(tag: &str, limit: &str) -> Lab {
        let fx = fixture(tag);
        let bin = MediaBin {
            name: "Backgrounds".into(),
            ..MediaBin::default()
        };
        write_doc(&fx.dir, "portable", "mediaBin", &bin.id.0.to_string(), &bin);
        let server = start_with_codex(
            &fx,
            true,
            SiteConfig::loopback(),
            crate::common::codex_options(),
        )
        .await;
        let store = fx.dir.join("cloud-store");
        std::fs::create_dir_all(&store).unwrap();
        let body = json!({"name": "Church storage", "limit": limit,
                          "remote": {"kind": "folder", "path": store.display().to_string()}});
        let r = call(
            server.addr,
            "POST",
            &format!("{STORAGE}/locations"),
            None,
            Some(body),
        )
        .await;
        let location = ok(&r, 200, "a location")["id"].as_str().unwrap().into();
        let key = pair(&server, "Booth laptop").await;
        let collection = codex_status(server.addr, &key).await["collection"]
            .as_str()
            .unwrap()
            .into();
        Lab {
            fx,
            server,
            store,
            location,
            collection,
            key,
            bin: bin.id.0.to_string(),
        }
    }

    async fn restart(self, options: vesper_server::codex::CodexOptions) -> Lab {
        self.server.shutdown().await.unwrap();
        let server = start_with_codex(&self.fx, true, SiteConfig::loopback(), options).await;
        Lab { server, ..self }
    }

    fn library(&self) -> Arc<LibraryServer> {
        self.server
            .shared
            .library
            .server()
            .expect("the library is open")
    }

    async fn picture(&self, name: &str, seed: u32, bin: bool) -> Picture {
        let bytes = noise(seed);
        let bin = bin.then_some(self.bin.as_str());
        let a = upload(
            self.server.addr,
            &self.key,
            &self.collection,
            name,
            &bytes,
            bin,
        )
        .await;
        Picture {
            asset: a["id"].as_str().unwrap().into(),
            item: a["location"]["id"].as_str().unwrap().into(),
            bytes,
        }
    }

    async fn set(&self, keep_free_gb: u32) -> Value {
        let body = on(&self.location, keep_free_gb);
        let r = call(self.server.addr, "PUT", PATH, None, Some(body)).await;
        ok(&r, 200, "the library in the cloud, on")
    }

    async fn status(&self) -> Value {
        get_json_auth(self.server.addr, PATH, None).await
    }

    async fn availability(&self, p: &Picture) -> String {
        availability(self.server.addr, &self.key, &self.collection, &p.asset).await
    }

    /// Where the item is, as IDN says it: `local`, `both`, `cloud`.
    fn place(&self, p: &Picture) -> String {
        self.library().item(&p.item).expect("the item").cloud.state
    }

    /// Sends every file's copy now, and waits for these.
    async fn copy(&self, of: &[&Picture]) {
        // (A server just started gives the library its place in the cloud a moment later.)
        until("copies are asked for", 30, || async {
            self.library().archive_copy(None, Some("")).is_ok()
        })
        .await;
        for p in of {
            until("a copy is in the cloud", 60, || async {
                self.place(p) != "local"
            })
            .await;
        }
    }

    /// `p` only in the cloud.
    async fn gone(&self, p: &Picture) {
        until("the file leaves this server", 60, || async {
            self.place(p) == "cloud"
        })
        .await;
        assert!(self.library().path_of(&p.item).is_none_or(|f| !f.exists()));
        until("clients are told", 30, || async {
            self.availability(p).await == "cloud"
        })
        .await;
    }

    /// `p` here again, with its own bytes.
    async fn back(&self, p: &Picture) {
        until("the file comes back", 120, || async {
            self.availability(p).await == "online"
        })
        .await;
        assert_eq!(self.bytes(p), p.bytes);
    }

    fn bytes(&self, p: &Picture) -> Vec<u8> {
        std::fs::read(self.library().path_of(&p.item).expect("its path")).unwrap()
    }

    async fn trigger(&self, p: &Picture) {
        let c = json!({"type": "triggerMedia", "asset": p.asset});
        let r = call(self.server.addr, "POST", "/api/v1/commands", None, Some(c)).await;
        ok(&r, 200, "a picture triggered");
    }

    /// The files in the storage, with their sizes.
    fn stored(&self) -> Vec<(PathBuf, u64)> {
        let (mut out, mut dirs) = (Vec::new(), vec![self.store.clone()]);
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() {
                    dirs.push(e.path());
                } else {
                    out.push((e.path(), m.len()));
                }
            }
        }
        out
    }

    /// The copy of `p` in the storage.
    fn stored_copy(&self, p: &Picture) -> PathBuf {
        (self.stored().into_iter())
            .find(|(f, _)| std::fs::read(f).is_ok_and(|b| b == p.bytes))
            .expect("its copy in the storage")
            .0
    }

    /// Waits until the page names a problem with `words` in it.
    async fn problem(&self, words: &str) {
        until(words, 90, || async {
            self.status().await["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p.as_str().unwrap().contains(words))
        })
        .await;
    }

    async fn end(self) {
        self.server.shutdown().await.unwrap();
        std::fs::remove_dir_all(&self.fx.dir).ok();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_go_when_the_disk_wants_room_and_come_back_when_used() {
    let l = Lab::new("cloud-lib", "").await;
    let addr = l.server.addr;
    let st = l.status().await;
    assert_eq!(st["state"], "off", "{st}");
    assert_eq!(st["takeOver"], false, "{st}");

    // Refused: no such storage, too little to keep free.
    for body in [on("nowhere", 50), on(&l.location, 1)] {
        let r = call(addr, "PUT", PATH, None, Some(body)).await;
        assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    }

    let binned = l.picture("In a bin.png", 1, true).await;
    let loose = l.picture("Loose.png", 2, false).await;
    // With room enough, files are copied and stay.
    let st = l.set(5).await;
    assert_eq!((&st["state"], &st["keepFreeGb"]), (&json!("on"), &json!(5)));
    l.copy(&[&binned, &loose]).await;
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert_eq!(
        (l.place(&binned), l.place(&loose)),
        ("both".into(), "both".into())
    );

    // The disk wants room: the one no bin and no playlist needs goes.
    l.set(ALWAYS).await;
    l.gone(&loose).await;
    let st = l.status().await;
    assert_eq!(st["cloud"]["items"], 1, "{st}");
    assert_eq!(st["cloud"]["bytes"], loose.bytes.len(), "{st}");
    assert_eq!(l.place(&binned), "both", "a bin's media stay");
    l.problem("everything still on it is needed soon").await;
    // Its picture is still shown, and another storage can't be chosen now.
    let thumb = format!("/api/v1/media/{}/thumbnail?w=160", loose.asset);
    assert_eq!(call(addr, "GET", &thumb, None, None).await.status, 200);

    // Triggered: nothing waits for it, and it is here soon, to stay.
    l.trigger(&binned).await;
    l.trigger(&loose).await;
    l.back(&loose).await;
    assert_eq!(l.place(&loose), "both", "its copy is kept");
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert_eq!(l.availability(&loose).await, "online");
    assert_eq!(l.status().await["paused"], true, "a service is on");
    l.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_the_files_come_back_and_the_copies_go_only_when_asked() {
    let l = Lab::new("cloud-lib-off", "").await;
    let addr = l.server.addr;
    let (a, b) = (
        l.picture("One.png", 11, false).await,
        l.picture("Two.png", 12, false).await,
    );
    l.set(ALWAYS).await;
    l.copy(&[&a, &b]).await;
    l.gone(&a).await;
    l.gone(&b).await;

    // Another place can't be chosen while files are there; copies aren't deleted while it is on.
    let other = l.fx.dir.join("other-store");
    std::fs::create_dir_all(&other).unwrap();
    let body = json!({"name": "Other", "limit": "",
                      "remote": {"kind": "folder", "path": other.display().to_string()}});
    let r = call(
        addr,
        "POST",
        &format!("{STORAGE}/locations"),
        None,
        Some(body),
    )
    .await;
    let id = ok(&r, 200, "another location")["id"].clone();
    let body = on(id.as_str().unwrap(), 50);
    let r = call(addr, "PUT", PATH, None, Some(body)).await;
    ok(&r, 409, "another storage while files are in this one");
    let delete = format!("{PATH}/delete-copies");
    let r = call(addr, "POST", &delete, None, None).await;
    ok(&r, 409, "the copies while it is on");

    let mut off = on(&l.location, ALWAYS);
    off["on"] = json!(false);
    let r = call(addr, "PUT", PATH, None, Some(off)).await;
    assert_eq!(ok(&r, 200, "turned off")["state"], "bringingBack");
    until("everything is back", 90, || async {
        l.status().await["state"] == "copiesLeft"
    })
    .await;
    l.back(&a).await;
    l.back(&b).await;
    l.stored_copy(&a);
    l.stored_copy(&b);

    let r = call(addr, "POST", &delete, None, None).await;
    assert_eq!(ok(&r, 200, "delete the copies")["state"], "deleting");
    until("the copies are deleted", 60, || async {
        l.status().await["state"] == "off"
    })
    .await;
    assert!(
        !(l.stored().iter())
            .any(|(f, _)| std::fs::read(f).is_ok_and(|x| x == a.bytes || x == b.bytes)),
        "{:?}",
        l.stored()
    );
    assert_eq!(
        (l.bytes(&a), l.bytes(&b)),
        (a.bytes.clone(), b.bytes.clone())
    );

    // Who did it is in the site's audit.
    let audit = get_json_auth(addr, "/api/v1/site/audit", None)
        .await
        .to_string();
    for action in ["cloudLibrary", "cloudLibraryDeleteCopies"] {
        assert!(
            audit.contains(&format!("\"{action}\"")),
            "{action}: {audit}"
        );
    }
    l.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn storage_that_goes_away_and_a_spoilt_copy_are_said_and_lose_nothing_here() {
    let l = Lab::new("cloud-lib-away", "").await;
    let (a, spoilt) = (
        l.picture("Away.png", 21, false).await,
        l.picture("Spoilt.png", 22, false).await,
    );
    let here = l.picture("Here.png", 23, true).await;
    l.set(ALWAYS).await;
    l.copy(&[&a, &spoilt, &here]).await;
    l.gone(&a).await;
    l.gone(&spoilt).await;

    // A copy with other bytes never comes in.
    let copy = l.stored_copy(&spoilt);
    std::fs::write(&copy, vec![7u8; spoilt.bytes.len()]).unwrap();
    // The storage isn't there, and a playlist needs a file in it.
    let aside = l.fx.dir.join("cloud-aside");
    std::fs::rename(&l.store, &aside).unwrap();
    let addr = l.server.addr;
    let r = call(
        addr,
        "POST",
        "/api/v1/playlists",
        None,
        Some(json!({"name": "Next"})),
    )
    .await;
    let list = ok(&r, 201, "a playlist")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item = json!({"id": uuid::Uuid::new_v4().to_string(),
                      "kind": {"type": "media", "asset": a.asset}});
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/playlists/{list}/edits"),
        None,
        Some(json!({"ops": [{"type": "addItem", "item": item}]})),
    )
    .await;
    ok(&r, 200, "add the picture");
    let ready = async || {
        let path = format!("/api/v1/playlists/{list}/ready-check");
        let r = call(addr, "POST", &path, None, Some(json!({}))).await;
        ok(&r, 200, "Check Ready")["findings"].to_string()
    };
    let found = ready().await;
    assert!(
        found.contains("from the cloud") || found.contains("in the cloud"),
        "{found}"
    );
    l.problem("doesn't answer").await;
    let found = ready().await;
    assert!(
        found.contains("1 picture is only in the cloud, and the storage there doesn't answer"),
        "{found}"
    );
    assert_eq!(l.availability(&here).await, "online");
    assert_eq!(l.bytes(&here), here.bytes);

    // Back: the file asked for comes by itself, the spoilt one is named.
    std::fs::rename(&aside, &l.store).unwrap();
    l.back(&a).await;
    l.trigger(&spoilt).await;
    l.problem("“Spoilt.png” can't come back").await;
    assert_ne!(l.availability(&spoilt).await, "online");
    assert!(
        l.library()
            .path_of(&spoilt.item)
            .is_none_or(|f| !f.exists())
    );
    l.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_cut_off_by_a_service_and_a_restart_is_sent_again() {
    // (A slow line: the picture takes about ten seconds.)
    let l = Lab::new("cloud-lib-cut", "150K").await;
    let p = l.picture("Slow.png", 31, false).await;
    l.set(5).await;
    l.library().archive_copy(None, Some("")).unwrap();
    until("the upload runs", 30, || async {
        l.status().await["up"]["done"].as_u64().unwrap() > 0
    })
    .await;
    assert_eq!(l.place(&p), "local", "half sent counts for nothing");

    // A service starts: the upload rests.
    let slide =
        json!({"type": "triggerSlide", "presentation": l.fx.song.id.0.to_string(), "index": 0});
    let r = call(l.server.addr, "POST", "/api/v1/commands", None, Some(slide)).await;
    ok(&r, 200, "a slide");
    until("uploads wait", 15, || async {
        l.status().await["paused"] == true
    })
    .await;
    tokio::time::sleep(Duration::from_secs(15)).await;
    assert_eq!(l.place(&p), "local", "nothing is sent during a service");
    assert_eq!(l.bytes(&p), p.bytes);

    // The server stops in the middle, and starts again: its own pause of all transfers ends, the
    // picture is sent whole, and nothing half sent is left.
    let hold = async |l: &Lab| get_json_auth(l.server.addr, STORAGE, None).await["hold"].clone();
    assert_eq!(hold(&l).await["auto"], true);
    let l = l.restart(crate::common::codex_options()).await;
    until("transfers go on", 30, || async {
        hold(&l).await["mode"] == "normal"
    })
    .await;
    assert_eq!(l.status().await["state"], "on");
    assert_eq!(l.place(&p), "local");
    l.copy(&[&p]).await;
    l.stored_copy(&p);
    until("only whole files in the storage", 30, || async {
        l.stored()
            .iter()
            .all(|(f, n)| !f.to_string_lossy().contains("Slow") || *n == p.bytes.len() as u64)
    })
    .await;
    l.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_in_use_or_changed_after_its_copy_stays() {
    let l = Lab::new("cloud-lib-use", "").await;
    let (used, changed) = (
        l.picture("Used.png", 41, false).await,
        l.picture("Changed.png", 42, false).await,
    );
    l.set(5).await;
    l.copy(&[&used, &changed]).await;
    let hold = l.library().hold(&used.item, "a test plays it").unwrap();
    // Other bytes since, behind the library's back.
    let new = Picture {
        bytes: noise(43),
        ..changed.clone()
    };
    std::fs::write(l.library().path_of(&changed.item).unwrap(), &new.bytes).unwrap();

    l.set(ALWAYS).await;
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert_eq!(l.place(&used), "both");
    assert_eq!(l.bytes(&used), used.bytes);
    // The new bytes are somewhere: here, or in the storage once they were sent.
    let here = (l.library().path_of(&changed.item))
        .is_some_and(|f| std::fs::read(f).is_ok_and(|b| b == new.bytes));
    assert!(
        here || (l.stored().iter()).any(|(f, _)| std::fs::read(f).is_ok_and(|b| b == new.bytes)),
        "the changed file's bytes are gone"
    );

    // Let go of, it leaves (asked again as the setting is saved).
    drop(hold);
    l.set(ALWAYS - 1).await;
    l.gone(&used).await;
    l.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restored_server_deletes_nothing_until_it_replaces_the_old_one() {
    let l = Lab::new("cloud-lib-restored", "").await;
    let take_over = format!("{PATH}/take-over");
    let r = call(l.server.addr, "POST", &take_over, None, None).await;
    ok(&r, 409, "its own library already");
    l.set(50).await;
    let file = l.fx.dir.join("codex/cloud-library.json");
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["location"], l.location, "{saved}");
    // As a restore leaves it.
    saved["restored"] = json!(true);
    let l = {
        l.server.shutdown().await.unwrap();
        std::fs::write(&file, saved.to_string()).unwrap();
        let options = crate::common::codex_options();
        let server = start_with_codex(&l.fx, true, SiteConfig::loopback(), options).await;
        Lab { server, ..l }
    };
    let st = l.status().await;
    assert_eq!(
        (&st["state"], &st["takeOver"]),
        (&json!("on"), &json!(true))
    );
    let r = call(l.server.addr, "POST", &take_over, None, None).await;
    assert_eq!(ok(&r, 200, "it replaces the old one")["takeOver"], false);
    let l = l.restart(crate::common::codex_options()).await;
    assert_eq!(l.status().await["takeOver"], false);
    l.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_show_box_uses_a_file_that_is_only_in_the_cloud() {
    let t = crate::site::keys::two_boxes_with(
        "cloud-lib-box",
        crate::common::codex_options(),
        vesper_server::codex::CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..crate::common::codex_options()
        },
        |_| {},
    )
    .await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    wait_client(&t).await;
    let col = codex_status(a, &key).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = noise(61);
    let asset = upload(a, &key, &col, "Far.png", &bytes, None).await;
    let (asset, item) = (
        asset["id"].as_str().unwrap().to_string(),
        asset["location"]["id"].as_str().unwrap().to_string(),
    );
    let store = t.fa.dir.join("cloud-store");
    std::fs::create_dir_all(&store).unwrap();
    let body = json!({"name": "Church storage", "limit": "",
                      "remote": {"kind": "folder", "path": store.display().to_string()}});
    let r = call(
        a,
        "POST",
        &format!("{STORAGE}/locations"),
        Some(&key),
        Some(body),
    )
    .await;
    let location = ok(&r, 200, "a location")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(a, "PUT", PATH, Some(&key), Some(on(&location, ALWAYS))).await;
    ok(&r, 200, "on");
    // (The library is on A: B doesn't have the setting.)
    let r = call(b, "GET", PATH, Some(&key), None).await;
    assert!(r.status >= 400, "{}", r.status);

    let library = t.a.shared.library.server().unwrap();
    library.archive_copy(None, Some("")).unwrap();
    until("the file is only in the cloud", 90, || async {
        library.item(&item).unwrap().cloud.state == "cloud"
    })
    .await;
    until("B knows the picture", 30, || async {
        availability(b, &key, &col, &asset).await != "absent"
    })
    .await;
    let c = json!({"type": "triggerMedia", "asset": asset});
    let r = call(b, "POST", "/api/v1/commands", Some(&key), Some(c)).await;
    ok(&r, 200, "triggered on B");
    until("it comes back to A and goes on to B", 120, || async {
        availability(b, &key, &col, &asset).await == "online"
    })
    .await;
    t.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_library_in_the_cloud_is_for_admins_only() {
    let fx = fixture("cloud-lib-admin");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Booth laptop").await;
    operator_pcs(addr, None).await;
    for (method, path, body) in [
        ("GET", PATH.to_string(), None),
        ("PUT", PATH.to_string(), Some(on("loc-x", 50))),
        ("POST", format!("{PATH}/delete-copies"), None),
        ("POST", format!("{PATH}/take-over"), None),
    ] {
        let r = call(addr, method, &path, Some(&key), body).await;
        ok(&r, 403, &format!("an operator PC: {method} {path}"));
    }
    let admin = unlocked(addr, &key).await;
    let r = call(addr, "GET", PATH, Some(&admin), None).await;
    ok(&r, 200, "unlocked");
    server.shutdown().await.unwrap();
}
