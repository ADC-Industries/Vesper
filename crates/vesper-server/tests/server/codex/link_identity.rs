//! Who a box is on the site's link (bug run 4, X2-1): a machine enrolled on ANOTHER box's word is
//! never the box's own, so its pushes and the library relay don't go there. Synthetic data only.

use crate::site::get_json_auth;
use crate::site::keys::{TwoBoxes, two_boxes_with};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_link_client::node::LinkNode;
use vesper_server::codex::CodexOptions;
use vesper_server::codex::link_stream::{Answer, Head, read_frame, write_frame};

/// A Node joined to A's link with `token`, connected; `served`: what streams to its
/// `vesper.codex` service asked (kind), recorded.
async fn node_with(
    t: &TwoBoxes,
    token: String,
    dir: &str,
    served: Arc<Mutex<Vec<String>>>,
) -> Arc<LinkNode> {
    let ra = get_json_auth(t.a.addr, "/api/v1/site/remote-access", Some(&t.key_a)).await;
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;
    let token = vesper_link_client::lan_first(
        &token,
        &vesper_link_client::lan_urls("127.0.0.1", http_port, 0),
    )
    .unwrap();
    let state = t.fb.dir.join(dir);
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the Node joins A's link");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !node.state().connected {
        assert!(
            Instant::now() < deadline,
            "not connected: {:?}",
            node.state()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let rt = tokio::runtime::Handle::current();
    node.serve(
        protocol::LINK_CODEX_SERVICE,
        idn_link::stream::Class::Normal,
        move |i| {
            let served = served.clone();
            rt.spawn(async move {
                let mut s = Box::pin(i.stream);
                let Ok(head) = read_frame(&mut s).await else {
                    return;
                };
                let _ = read_frame(&mut s).await;
                if let Ok(h) = serde_json::from_slice::<Head>(&head) {
                    served.lock().unwrap().push(h.kind);
                }
                let a = serde_json::to_vec(&Answer {
                    v: 1,
                    reply: "ok".into(),
                    error: None,
                })
                .unwrap();
                let _ = write_frame(&mut s, &a).await;
                let _ = write_frame(&mut s, b"{}").await;
                use tokio::io::AsyncWriteExt;
                let _ = s.flush().await;
                let _ = s.shutdown().await;
            });
        },
    )
    .expect("served");
    Arc::new(node)
}

/// (fingerprint, tags, online) of every link machine named `name`.
fn machines_named(t: &TwoBoxes, name: &str) -> Vec<(String, String, bool)> {
    let h = t.a.shared.site.handle().expect("A's Site Manager");
    let link = h.link().expect("A's link");
    link.machines()
        .unwrap()
        .into_iter()
        .filter(|m| m.name == name || m.tags.values().any(|v| v == name))
        .map(|m| (m.fingerprint, format!("{:?}", m.tags), m.online.is_some()))
        .collect()
}

fn box_machine(t: &TwoBoxes, fp: &str) -> Option<String> {
    let h = t.a.shared.site.handle()?;
    let link = h.link()?;
    vesper_server::codex::link_library::machine_of_box(link, fp)
}

/// Another member's word ("my Node is <B>") gets a token tagged `vesper-machine=<B>,
/// vesper-box=<other>`; the site's server never takes the machine that joins with it for B: no
/// push for B goes there, and it isn't the library relay's target for B.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_on_another_boxs_word_gets_nothing_of_the_boxs() {
    let t = two_boxes_with(
        "x2-push",
        CodexOptions::default(),
        CodexOptions::default(),
        |_| {},
    )
    .await;
    let fp_b =
        t.b.shared
            .site
            .member_enrollment()
            .expect("B is a machine of A's site")
            .fingerprint();
    // What site_presence::serve does for a stamped report from member E naming node = B.
    let evil_box = "ee".repeat(32);
    let site = t.a.shared.site.clone();
    let (fb, eb) = (fp_b.clone(), evil_box.clone());
    let token =
        tokio::task::spawn_blocking(move || site.machine_link_token(&fb, "EVIL", Some(&eb)))
            .await
            .unwrap()
            .expect("a token on E's word naming B");
    let evil_seen = Arc::new(Mutex::new(Vec::new()));
    let _evil = node_with(&t, token, "evil-link", evil_seen.clone()).await;
    let evil = machines_named(&t, &evil_box);
    let evil_fp = evil[0].0.clone();

    // With only E's machine on the link, B has no machine there: nothing of B's goes to E.
    assert_eq!(
        box_machine(&t, &fp_b),
        None,
        "a machine enrolled on another box's word isn't the box's"
    );
    assert_eq!(
        box_machine(&t, &evil_box),
        Some(evil_fp.clone()),
        "it is the machine of the box that said so"
    );
    let site = t.a.shared.site.clone();
    let fb = fp_b.clone();
    let pushed = tokio::task::spawn_blocking(move || {
        vesper_server::codex::link_stream::push_to_box(
            &site,
            &fb,
            vesper_server::codex::link::RESTORE_QUEUED,
            b"{\"v\":1}",
            Duration::from_secs(5),
        )
    })
    .await
    .unwrap();
    assert!(pushed.is_err(), "a push for B found a machine: {pushed:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        evil_seen.lock().unwrap().is_empty(),
        "E's Node got B's push: {:?}",
        evil_seen.lock().unwrap()
    );

    // B's genuine Node now joins too (its own token), online.
    let site = t.a.shared.site.clone();
    let fb = fp_b.clone();
    let token = tokio::task::spawn_blocking(move || site.machine_link_token(&fb, "BOX-B", None))
        .await
        .unwrap()
        .expect("B's own token");
    let b_seen = Arc::new(Mutex::new(Vec::new()));
    let _b = node_with(&t, token, "b-link", b_seen.clone()).await;
    // (A machine shows under its Node's own name, not the token's label: found by its tag.)
    let own: Vec<String> = machines_named(&t, &fp_b)
        .into_iter()
        .map(|(fp, _, _)| fp)
        .filter(|fp| *fp != evil_fp)
        .collect();
    assert_eq!(own.len(), 1, "B's own link machine: {own:?}");
    assert_eq!(
        box_machine(&t, &fp_b),
        Some(own[0].clone()),
        "B's own Node, though E's machine joined first"
    );
    assert!(b_seen.lock().unwrap().is_empty());
}
