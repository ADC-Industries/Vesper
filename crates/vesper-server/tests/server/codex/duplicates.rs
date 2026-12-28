//! Copies of the same file in the media library and merging them (`GET
//! /codex/library/duplicates`, `POST /codex/library/merge`): found for synthetic identical
//! files, the copy Vesper uses suggested, a person's other choice merged, a copy on a share the
//! library may only read refused with why, a media asset on the dropped copy still serving its
//! file and thumbnail, and who may merge. Synthetic pictures only.

use super::media::{noise_png, upload};
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use vesper_server::{RunningServer, ServerConfig, start};

async fn start_plain(fx: &Fixture) -> RunningServer {
    start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: vesper_server::site::SiteConfig::off(),
        ..crate::common::config(&fx.dir)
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

/// The duplicates answer once a group of the file `sha` has `n` copies.
async fn group_of(addr: SocketAddr, sha: &str, n: usize) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let r = http(addr, "GET", "/api/v1/codex/library/duplicates", &[], None).await;
        if r.status == 200 {
            let d = r.json();
            if let Some(g) = d["groups"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["sha256"] == sha && g["copies"].as_array().unwrap().len() == n)
            {
                assert!(d["unhashed"].is_u64(), "{d}");
                return g.clone();
            }
            assert!(Instant::now() < deadline, "no group of {n} copies: {d}");
        } else {
            assert!(
                Instant::now() < deadline,
                "duplicates: {} {}",
                r.status,
                String::from_utf8_lossy(&r.body)
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn copy<'a>(g: &'a Value, id: &str) -> &'a Value {
    g["copies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no copy {id}: {g}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copies_found_merged_by_choice_and_the_dropped_copys_asset_keeps_playing() {
    let fx = fixture("codex-duplicates");
    let server = start_plain(&fx).await;
    let addr = server.addr;
    let st = get_json(addr, "/api/v1/codex").await;
    let main = st["collection"].as_str().unwrap().to_string();
    let png = noise_png(96, 64, 7);
    let sha = super::media::sha_hex(&png);
    let f = upload(addr, &main, "Welcome still.png", &png).await;
    let asset = f["asset"]["id"].as_str().unwrap().to_string();
    let used = f["asset"]["location"]["id"].as_str().unwrap().to_string();

    // The same bytes copied in by hand twice: into the library's own folder, and into a folder
    // the library indexes in place (read-only to it, as a NAS share is by default).
    let lib_dir = fx.dir.join("codex/library");
    std::fs::create_dir_all(lib_dir.join("Copies")).unwrap();
    std::fs::write(lib_dir.join("Copies/again.png"), &png).unwrap();
    let share = fx.dir.join("share");
    std::fs::create_dir_all(&share).unwrap();
    std::fs::write(share.join("again.png"), &png).unwrap();
    let srv = server.shared.library.server().expect("the library is open");
    srv.add_root("nas", &share).expect("the share is indexed");
    srv.rescan();

    // (The Codex marks its items in use a moment after the upload's write.)
    let deadline = Instant::now() + Duration::from_secs(30);
    let g = loop {
        let g = group_of(addr, &sha, 3).await;
        if g["suggest"] == used.as_str() || Instant::now() > deadline {
            break g;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(g["suggest"], used.as_str(), "the copy Vesper uses: {g}");
    assert_eq!(g["suggestWhy"], "Vesper's media use this copy.");
    let ours = copy(&g, &used);
    assert_eq!(ours["kind"], "picture");
    assert_eq!(ours["uses"][0]["collection"], main.as_str(), "{ours}");
    assert!(
        ours["holders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h == "vesper-codex"),
        "{ours}"
    );
    let others: Vec<&Value> = g["copies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["id"] != used.as_str())
        .collect();
    let on_share = others
        .iter()
        .find(|c| c["path"].as_str().unwrap().starts_with("@nas/"))
        .expect("the share's copy");
    let plain = others
        .iter()
        .find(|c| c["path"] == "Copies/again.png")
        .expect("the hand-copied file");
    assert_eq!(on_share["writable"], false, "{on_share}");
    assert_eq!(plain["writable"], true);
    assert_eq!(plain["uses"], json!([]));
    let keep = plain["id"].as_str().unwrap().to_string();
    let share_id = on_share["id"].as_str().unwrap().to_string();

    // A person keeps the hand-copied file instead (the suggestion is a hint): the copy Vesper
    // used is merged into it; the share's copy can't go and says why.
    let r = http(
        addr,
        "POST",
        "/api/v1/codex/library/merge",
        &[],
        Some(json!({"keep": keep, "drop": [used, share_id]})),
    )
    .await;
    let report = ok(&r, 200, "merge");
    assert_eq!(report["merged"], json!([used]), "{report}");
    let refused = report["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{report}");
    assert_eq!(refused[0]["id"], share_id.as_str());
    assert!(!refused[0]["why"].as_str().unwrap().is_empty(), "{report}");

    // The asset still names the dropped id and keeps playing: its file served, its thumbnail
    // made, available in the collection's media.
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/media/{asset}/file"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.body, png, "the kept copy's bytes");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let r = http(
            addr,
            "GET",
            &format!("/api/v1/media/{asset}/thumbnail?w=160"),
            &[],
            None,
        )
        .await;
        if r.status == 200 {
            assert!(r.body.starts_with(&[0xff, 0xd8]), "a JPEG");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "thumbnail: {} {}",
            r.status,
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let media = get_json(addr, &format!("/api/v1/codex/collections/{main}/media")).await;
    let m = media
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["asset"]["id"] == asset.as_str())
        .expect("the asset");
    assert_eq!(m["availability"], "online", "{m}");
    assert_eq!(
        m["asset"]["location"]["id"],
        used.as_str(),
        "no write needed"
    );

    // Two copies left (the kept one and the share's), the merged one gone; the kept one is
    // now Vesper's.
    let g = group_of(addr, &sha, 2).await;
    assert!(
        g["copies"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != used.as_str()),
        "{g}"
    );
    assert_eq!(
        copy(&g, &keep)["uses"][0]["collection"],
        main.as_str(),
        "{g}"
    );
    server.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// Pairs a client with the server's pairing code; its token.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": name})),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

/// Merging is the site's admins' (as the Codex's other library-wide removals); listing the
/// copies is any paired client's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn merging_copies_is_for_the_sites_admins() {
    let fx = fixture("codex-duplicates-guard");
    let server = start_with_site(&fx, false, vesper_server::site::SiteConfig::loopback()).await;
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    crate::site::operator_pcs(addr, Some(a.as_str())).await;
    let body = json!({"keep": "0000000000000001", "drop": ["0000000000000002"]});
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let r = crate::site::call(
            addr,
            "GET",
            "/api/v1/codex/library/duplicates",
            Some(b.as_str()),
            None,
        )
        .await;
        if r.status == 200 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "a locked operator PC lists the copies: {} {}",
            r.status,
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let r = crate::site::call(
        addr,
        "POST",
        "/api/v1/codex/library/merge",
        Some(b.as_str()),
        Some(body.clone()),
    )
    .await;
    assert_eq!(
        r.status,
        403,
        "locked: {}",
        String::from_utf8_lossy(&r.body)
    );
    let bu = crate::site::unlocked(addr, &b).await;
    let r = crate::site::call(
        addr,
        "POST",
        "/api/v1/codex/library/merge",
        Some(bu.as_str()),
        Some(body),
    )
    .await;
    // Allowed now; the library has no such copies: refused with why, not forbidden.
    let e = ok(&r, 409, "unlocked: merge of copies that aren't there");
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not a media file"),
        "{e}"
    );
    server.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&fx.dir);
}
