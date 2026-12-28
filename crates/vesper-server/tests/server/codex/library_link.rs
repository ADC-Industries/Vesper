//! The Codex's media library over the site's link (IDN Beta63; `vesper_codex::link_library`).
//! Two servers in this test process (A, the site's server with the Codex; B, a show box of A's
//! site) and an IDN Node the test hosts for B (as B's own would be), joined to A's link with a
//! machine token for B. B's mirror is told to take the link through that Node
//! (`Mirror::set_link_source`), and its network path to A is broken (`Mirror::set_lan_path`):
//! a box that started on the network and lost its path there, its library found there left
//! open (it must move by itself, without a restart). Synthetic media only.
//!
//! - A offers its own library over its link (the default) and tells B so in its hello; B,
//!   not finding it on the network, takes its media over the link (`sync.mediaVia` `link`,
//!   the status words say so); a scheduled item lands in B's cache that way; the network back,
//!   B takes the library there again at a poll.
//! - `GET`/`PUT /codex/link-library` on A: whose library it is and what it can be; B answers
//!   `409` (set on the site's server).
//! - A probe, run by hand: 100 MB fetched over the link and on the network path, timed.

use super::showbox::{
    availability, codex_status, create_presentation, has_presentation, solid_png, until, upload,
    wait_client,
};
use crate::common::*;
use crate::site::keys::{TwoBoxes, two_boxes_with};
use crate::site::{call, get_json_auth, ok};
use model::MediaBin;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vesper_link_client::node::LinkNode;
use vesper_server::codex::CodexOptions;

/// A machine token for B on A's site's link, as A's server hands one to a box's Node.
pub async fn link_token_for_b(t: &TwoBoxes) -> String {
    let fp_b =
        t.b.shared
            .site
            .member_enrollment()
            .expect("B is a machine of A's site")
            .fingerprint();
    let site = t.a.shared.site.clone();
    let token = tokio::task::spawn_blocking(move || site.machine_link_token(&fp_b, "BOX-B", None))
        .await
        .unwrap()
        .expect("A hands B's Node a link token");
    let ra = get_json_auth(t.a.addr, "/api/v1/site/remote-access", Some(&t.key_a)).await;
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;
    vesper_link_client::lan_first(
        &token,
        &vesper_link_client::lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap()
}

/// A Node for B on A's site's link, connected.
async fn link_node_for_b(t: &TwoBoxes) -> Arc<LinkNode> {
    let token = link_token_for_b(t).await;
    let state = t.fb.dir.join("box-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("B's Node joins A's link");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !node.state().connected {
        assert!(
            Instant::now() < deadline,
            "B's Node isn't connected: {:?}",
            node.state()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Arc::new(node)
}

/// B's mirror takes the site's library over the link through `node`.
fn link_through(t: &TwoBoxes, node: &Arc<LinkNode>) {
    let n = node.clone();
    t.b.shared
        .mirror
        .set_link_source(Some(Arc::new(move |timeout| n.library(timeout))));
}

/// B's mirror asks the site's Codex over the link through `node` too, and B's side of the
/// link (the site's pushes) is served on `node` as B's own Node would serve it.
fn requests_through(t: &TwoBoxes, node: &Arc<LinkNode>) {
    let n = node.clone();
    t.b.shared
        .mirror
        .set_link_streams(Some(Arc::new(move |_bulk| {
            let n = n.clone();
            Box::pin(async move {
                let s = n.open(protocol::LINK_CODEX_SERVICE).await?;
                Ok(Box::new(s) as Box<dyn vesper_server::codex::link_stream::LinkDuplex>)
            })
        })));
    let h = vesper_server::codex::link_service::handler(
        Arc::downgrade(&t.b.shared),
        tokio::runtime::Handle::current(),
    );
    node.serve(
        protocol::LINK_CODEX_SERVICE,
        idn_link::stream::Class::Bulk,
        move |i| h(i.into()),
    )
    .expect("B's side of the link served on its Node");
}

pub async fn docs_via(t: &TwoBoxes) -> Value {
    codex_status(t.b.addr, &t.key_a).await["sync"]["docsVia"].clone()
}

pub async fn media_via(t: &TwoBoxes) -> Value {
    codex_status(t.b.addr, &t.key_a).await["sync"]["mediaVia"].clone()
}

async fn set_up(tag: &str) -> (TwoBoxes, String, String) {
    set_up_polling(tag, Duration::from_secs(2)).await
}

/// [`set_up`] with B asking its Codex every `poll` besides the pushes.
pub async fn set_up_polling(tag: &str, poll: Duration) -> (TwoBoxes, String, String) {
    let bin = MediaBin {
        name: "Backgrounds".into(),
        ..MediaBin::default()
    };
    let bin_id = bin.id.0.to_string();
    let t = two_boxes_with(
        tag,
        crate::common::codex_options(),
        CodexOptions {
            mirror_poll: poll,
            ..crate::common::codex_options()
        },
        move |fx| write_doc(&fx.dir, "portable", "mediaBin", &bin.id.0.to_string(), &bin),
    )
    .await;
    let col = codex_status(t.a.addr, &t.key_a).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    wait_client(&t).await;
    (t, col, bin_id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_show_box_off_the_network_takes_its_media_over_the_sites_link() {
    let (t, col, bin_id) = set_up("cx-liblink").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    until("B's media come on the network", 30, || async {
        media_via(&t).await == "lan"
    })
    .await;
    let node = link_node_for_b(&t).await;
    link_through(&t, &node);
    requests_through(&t, &node);

    // Off the network: over the link (A offers its own library there by default).
    t.b.shared.mirror.set_lan_path(false);
    until("B's media come over the site's link", 60, || async {
        media_via(&t).await == "link"
    })
    .await;
    let st = codex_status(b, &key).await;
    assert!(
        st["sync"]["mediaNote"]
            .as_str()
            .unwrap_or("")
            .contains("over the site's link"),
        "{st}"
    );

    // A scheduled item lands in B's cache over the link.
    let red = upload(
        a,
        &key,
        &col,
        "Red.png",
        &solid_png([255, 0, 0]),
        Some(&bin_id),
    )
    .await;
    let red_id = red["id"].as_str().unwrap().to_string();
    until(
        "the scheduled item lands in B's cache over the link",
        60,
        || async { availability(b, &key, &col, &red_id).await == "online" },
    )
    .await;
    let asset: model::MediaAssetId = red_id.parse::<uuid::Uuid>().unwrap().into();
    let path = t.b.shared.data().content.asset_path(asset).unwrap();
    assert!(
        path.starts_with(t.fb.dir.join("codex-cache/media")),
        "the same cache as on the network: {}",
        path.display()
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        solid_png([255, 0, 0]),
        "the bytes as uploaded"
    );

    // The network back: the library is taken there again at a poll.
    t.b.shared.mirror.set_lan_path(true);
    until("B's media come on the network again", 60, || async {
        media_via(&t).await == "lan"
    })
    .await;
    t.b.shared.mirror.set_link_source(None);
    drop(node);
    t.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_show_box_off_the_network_gets_new_documents_and_writes_through_over_the_link() {
    // (A long poll: a change that arrives quickly came by the push over the link.)
    let (t, _col, _bin) = set_up_polling("cx-docslink", Duration::from_secs(20)).await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    until("B asks its Codex on the network", 30, || async {
        docs_via(&t).await == "lan"
    })
    .await;
    let node = link_node_for_b(&t).await;
    link_through(&t, &node);
    requests_through(&t, &node);

    // Off the network: documents and media over the site's link.
    t.b.shared.mirror.set_lan_path(false);
    until("B asks its Codex over the site's link", 60, || async {
        docs_via(&t).await == "link" && media_via(&t).await == "link"
    })
    .await;
    // The site's server sees B as itself (its Node's link machine stands for it).
    let fp_b = t.b.shared.site.member_enrollment().unwrap().fingerprint();
    let st_a = codex_status(a, &key).await;
    assert!(
        st_a["boxes"]
            .as_array()
            .is_some_and(|bs| bs.iter().any(|x| x["fingerprint"] == fp_b.as_str())),
        "A lists B by its own fingerprint: {st_a}"
    );
    assert!(
        t.a.shared.codex_link.box_over_link(&fp_b),
        "A knows B asks over the link"
    );

    // A new document made on the site's server reaches B over the link (pushed).
    let made = Instant::now();
    let id = create_presentation(a, &key, "Made While Away").await;
    until(
        "the new presentation reaches B over the link (pushed, not polled)",
        10,
        || async { has_presentation(&t.b, &id) },
    )
    .await;
    eprintln!(
        "DOCSLINK a change on the Codex reached the off-site box in {:.2} s",
        made.elapsed().as_secs_f64()
    );

    // A write on B goes through to the Codex over the link.
    let id2 = create_presentation(b, &key, "Written Off Site").await;
    assert!(has_presentation(&t.a, &id2), "the write reached the Codex");
    until("B shows its own write", 30, || async {
        has_presentation(&t.b, &id2)
    })
    .await;

    // Back on the network: asked there again at a poll.
    t.b.shared.mirror.set_lan_path(true);
    until("B asks its Codex on the network again", 60, || async {
        docs_via(&t).await == "lan"
    })
    .await;
    t.b.shared.mirror.set_link_source(None);
    t.b.shared.mirror.set_link_streams(None);
    drop(node);
    t.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sites_server_says_whose_library_its_link_carries() {
    let (t, _col, _bin) = set_up("cx-liblink-api").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    let id_a = t.a.shared.auth.identity().id.to_string();
    let l = ok(
        &call(a, "GET", "/api/v1/codex/link-library", Some(&key), None).await,
        200,
        "GET link-library",
    );
    assert_eq!(l["served"], id_a, "A's own by default: {l}");
    assert!(l.get("serverId").is_none(), "no setting: {l}");
    assert_eq!(l["choices"][0]["serverId"], id_a, "{l}");
    assert_eq!(l["choices"][0]["thisServer"], true, "{l}");

    // Set to A's own, then back to the default; a server that isn't a choice is refused.
    let l = ok(
        &call(
            a,
            "PUT",
            "/api/v1/codex/link-library",
            Some(&key),
            Some(json!({"serverId": id_a})),
        )
        .await,
        200,
        "PUT link-library",
    );
    assert_eq!(l["serverId"], id_a, "{l}");
    assert_eq!(l["served"], id_a, "{l}");
    let r = call(
        a,
        "PUT",
        "/api/v1/codex/link-library",
        Some(&key),
        Some(json!({"serverId": "6a1d1c8e-0000-4000-8000-00000000ffff"})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    let l = ok(
        &call(
            a,
            "PUT",
            "/api/v1/codex/link-library",
            Some(&key),
            Some(json!({"serverId": null})),
        )
        .await,
        200,
        "PUT link-library (default)",
    );
    assert!(l.get("serverId").is_none(), "{l}");

    // A show box: set on the site's server.
    let r = call(b, "GET", "/api/v1/codex/link-library", Some(&key), None).await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    t.end().await;
}

/// 100 MB fetched over the site's link (A's Site Manager, WebSocket on loopback) and on the
/// network path (`channel/1` on loopback), each from the Codex's library into a fresh file.
/// Run with `cargo test -p vesper-server --test server codex::library_link -- --ignored
/// --nocapture`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "throughput probe: run by hand"]
async fn probe_100_mb_over_the_link_and_the_network() {
    let (t, _col, _bin) = set_up("cx-liblink-probe").await;
    let node = link_node_for_b(&t).await;
    // 100 MB of synthetic bytes, taken into A's library.
    let src = t.fa.dir.join("Probe.mp4");
    let mut bytes = vec![0u8; 100 << 20];
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for chunk in bytes.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        chunk.copy_from_slice(&x.to_le_bytes()[..chunk.len()]);
    }
    std::fs::write(&src, &bytes).unwrap();
    let lib_a = t.a.shared.library.clone();
    let (item, _, _) = tokio::task::spawn_blocking(move || lib_a.import(&src, "Probe"))
        .await
        .unwrap()
        .expect("into A's library");
    let (channel, codex_fp) =
        t.b.shared
            .mirror
            .channel()
            .expect("B's channel to the Codex");
    let dir = t.fb.dir.clone();
    let it = item.clone();
    let n = node.clone();
    let (link_s, lan_s) = tokio::task::spawn_blocking(move || {
        let time = |lib: &idn_library::Library, to: &std::path::Path| {
            // (The catalog may not list a just-imported item at once.)
            let deadline = Instant::now() + Duration::from_secs(30);
            while lib.item(&it).is_err() {
                assert!(Instant::now() < deadline, "the item isn't listed");
                std::thread::sleep(Duration::from_millis(200));
            }
            let start = Instant::now();
            lib.fetch(&it, to, &mut |_, _| {}).expect("fetched");
            let secs = start.elapsed().as_secs_f64();
            assert_eq!(std::fs::metadata(to).unwrap().len(), 100 << 20);
            secs
        };
        let over_link = n.library(Duration::from_secs(10)).unwrap();
        let link_s = time(&over_link, &dir.join("probe-link.mp4"));
        let lan = idn_library::Library::find_on_via(
            channel.channel().clone(),
            &codex_fp,
            Duration::from_secs(10),
        )
        .unwrap();
        let lan_s = time(&lan, &dir.join("probe-lan.mp4"));
        (link_s, lan_s)
    })
    .await
    .unwrap();
    eprintln!(
        "LIB1 100 MB: over the site's link {link_s:.2} s ({:.0} MB/s); on the network path {lan_s:.2} s ({:.0} MB/s)",
        100.0 / link_s,
        100.0 / lan_s
    );
    drop(node);
    t.end().await;
}
