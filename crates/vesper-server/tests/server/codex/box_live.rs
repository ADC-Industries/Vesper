//! "Not while in use" on every box of the site (I4): a document or bin that another campus
//! deleted for every campus stays out of the Codex box's trash while it is live on a show box
//! (each show box tells its Codex what is live on it, `vesper_codex::box_live`), goes into the
//! trash once the box cleared it, and stops being protected by a box that went offline once its
//! report is the TTL old. The trash of a delete from elsewhere is driven directly (the
//! read-back's and the bins' pass call the same functions). Two servers in this test process
//! (A, the site's server with the Codex; B, its show box), synthetic fixtures.

use super::showbox::{has_presentation, until, wait_client};
use crate::site::keys::two_boxes_with;
use crate::site::{call, ok};
use model::{ChangeBy, DocumentKind, MediaBinId};
use serde_json::json;
use std::time::{Duration, Instant};
use vesper_server::codex::{CodexOptions, Server as _, bin_sets, content_readback};

/// How long A counts a box's report (short for the test; 10 minutes by default).
const TTL: Duration = Duration::from_secs(8);

fn by() -> ChangeBy {
    ChangeBy {
        client: "another campus".into(),
        client_id: None,
        machine: "test".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_document_or_bin_live_on_a_show_box_stays_until_cleared_there_or_the_box_is_gone() {
    let t = two_boxes_with(
        "cx-box-live",
        CodexOptions {
            box_live_ttl: TTL,
            ..CodexOptions::default()
        },
        // (B's regular poll is slow: what B tells A here comes from its changes.)
        CodexOptions {
            mirror_poll: Duration::from_secs(60),
            ..CodexOptions::default()
        },
        |_| {},
    )
    .await;
    wait_client(&t).await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    let sh = t.a.shared.codex_server();
    let col = sh.codex().active;
    let (song, second) = (t.fa.song.id.0, t.fa.second.id.0);
    let asset = t.fa.asset.id.0.to_string();

    // A bin on A holding the fixture's background.
    let bin = ok(
        &call(
            a,
            "POST",
            "/api/v1/media-bins",
            Some(&key),
            Some(json!({"name": "Backgrounds"})),
        )
        .await,
        201,
        "create a bin",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &call(
            a,
            "POST",
            &format!("/api/v1/media-bins/{bin}/edits"),
            Some(&key),
            Some(json!({"ops": [{"type": "addItem", "item": {
                "id": "11111111-1111-4111-8111-111111111111",
                "trigger": {"asset": asset, "layer": "background"}}}]})),
        )
        .await,
        200,
        "add the background to the bin",
    );
    let bin = MediaBinId(bin.parse().unwrap());
    let has_bin = || {
        sh.collection_content(col)
            .is_some_and(|c| c.media_bins.iter().any(|x| x.id == bin))
    };
    assert!(has_bin());
    let s = sh.clone();
    until("B has A's songs", 30, || {
        let b = &t.b;
        async move {
            has_presentation(b, &song.to_string()) && has_presentation(b, &second.to_string())
        }
    })
    .await;
    // Nothing live anywhere: not in use.
    assert!(!content_readback::in_use(
        &*s,
        col,
        DocumentKind::Presentation,
        song
    ));
    assert!(!bin_sets::bin_in_use(&*s, col, bin));

    // B shows the song and the background: A hears it within a few seconds.
    let command = |c: serde_json::Value| {
        let key = key.clone();
        async move {
            let r = call(b, "POST", "/api/v1/commands", Some(&key), Some(c)).await;
            ok(&r, 200, "a command on B");
        }
    };
    command(json!({"type": "triggerSlide", "presentation": song.to_string(), "index": 0})).await;
    command(json!({"type": "triggerMedia", "asset": asset})).await;
    let s2 = s.clone();
    until(
        "A hears that the song and the background are live on B",
        20,
        || {
            let s = s2.clone();
            async move {
                content_readback::in_use(&*s, col, DocumentKind::Presentation, song)
                    && bin_sets::bin_in_use(&*s, col, bin)
            }
        },
    )
    .await;
    // (Nothing of it is live on A itself.)
    assert!(t.a.shared.state().slide.is_none());

    // Deleted at another campus for every campus: kept while B uses them.
    let (show, _) = sh.mirror().show().expect("A's show actor");
    let r =
        content_readback::trash_gone(&s, &*show, col, DocumentKind::Presentation, song, by()).await;
    assert_eq!(r, Ok(false), "the song is kept while it is live on B");
    bin_sets::trash_gone(&s, &*show, vec![(col, bin)]).await;
    assert!(has_bin(), "the bin is kept while its media is live on B");
    let r = call(
        a,
        "GET",
        &format!("/api/v1/presentations/{song}"),
        Some(&key),
        None,
    )
    .await;
    assert_eq!(r.status, 200);

    // B clears its screens: the next tries put them into the trash.
    command(json!({"type": "clearAll"})).await;
    let s2 = s.clone();
    until("A hears that B cleared its screens", 20, || {
        let s = s2.clone();
        async move {
            !content_readback::in_use(&*s, col, DocumentKind::Presentation, song)
                && !bin_sets::bin_in_use(&*s, col, bin)
        }
    })
    .await;
    let r =
        content_readback::trash_gone(&s, &*show, col, DocumentKind::Presentation, song, by()).await;
    assert_eq!(r, Ok(true), "the song goes into the trash");
    let r = call(
        a,
        "GET",
        &format!("/api/v1/presentations/{song}"),
        Some(&key),
        None,
    )
    .await;
    assert_eq!(r.status, 404, "the song is gone from A");
    bin_sets::trash_gone(&s, &*show, vec![(col, bin)]).await;
    assert!(!has_bin(), "the bin goes into the trash");

    // B shows the second song, then goes offline: protected until its report is the TTL old.
    command(json!({"type": "triggerSlide", "presentation": second.to_string(), "index": 0})).await;
    let s2 = s.clone();
    until("A hears that the second song is live on B", 20, || {
        let s = s2.clone();
        async move { content_readback::in_use(&*s, col, DocumentKind::Presentation, second) }
    })
    .await;
    let heard = Instant::now();
    t.b.shutdown().await.unwrap();
    let r = content_readback::trash_gone(&s, &*show, col, DocumentKind::Presentation, second, by())
        .await;
    if heard.elapsed() < TTL - Duration::from_secs(1) {
        assert_eq!(r, Ok(false), "kept while B's last report counts");
    }
    let s2 = s.clone();
    until("B's report expires", TTL.as_secs() + 10, || {
        let s = s2.clone();
        async move { !content_readback::in_use(&*s, col, DocumentKind::Presentation, second) }
    })
    .await;
    assert!(
        heard.elapsed() >= TTL - Duration::from_secs(3),
        "B's report counted only {:?}",
        heard.elapsed()
    );
    let r = content_readback::trash_gone(&s, &*show, col, DocumentKind::Presentation, second, by())
        .await;
    assert_eq!(
        r,
        Ok(true),
        "the second song goes into the trash once B is gone"
    );
    t.a.shutdown().await.unwrap();
}
