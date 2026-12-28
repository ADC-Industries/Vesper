//! What IDN gives only to the process hosting the machine's Node, through the node program's
//! private connection (`vesper_server::programs`): the link's enrolment, streams the server
//! opens (documents), streams the site opens (pushes, the box's own library) and the site's
//! media library off site. A real Node for a show box B, hosted as the node program does and
//! used as the control program does; then the node program ends and a new one starts.

use super::library_link::{docs_via, link_token_for_b, media_via, set_up_polling};
use super::showbox::{create_presentation, has_presentation, solid_png, until, upload};
use crate::codex::showbox::availability;
use idn_open_protocol::node::Node;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_idn_host::{Hosting, MachineNode, Options, StreamClass};
use vesper_programs::local::{Address, Client, Listener};
use vesper_programs::talk::{Key, Place};
use vesper_server::programs::node::NodeService;
use vesper_server::programs::{OwnNode, RemoteNode};

/// Where the node program answers now.
type At = Arc<Mutex<Option<Address>>>;

/// The node program's work in this process, in a runtime of its own: what it still has open ends
/// with it, as a process's does.
struct NodeProgram {
    rt: tokio::runtime::Runtime,
    node: Arc<MachineNode>,
    stop: tokio::sync::oneshot::Sender<()>,
    work: tokio::task::JoinHandle<()>,
    at: At,
}

impl NodeProgram {
    async fn start(data: PathBuf, endpoint: String, key: Key, at: At) -> NodeProgram {
        let state = data.join(vesper_idn_host::STATE_DIR);
        std::fs::create_dir_all(&state).unwrap();
        // (Its own file from then on: the site it joined is kept there.)
        let settings = state.join("node.toml");
        if !settings.exists() {
            std::fs::write(settings, "auto_site = false\n").unwrap();
        }
        let opts = Options {
            link_api: None,
            endpoint: Some(endpoint),
            ..Options::new(data)
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let opened = rt.spawn_blocking(move || {
            let n = Arc::new(MachineNode::open(opts));
            (n.clone(), NodeService::new(n))
        });
        let (node, service) = opened.await.unwrap();
        assert_eq!(node.mode(), vesper_idn_host::Mode::Hosted, "{node:?}");
        // (A socket's path is short.)
        let place = if cfg!(unix) {
            let name = format!("vp-{}.sock", uuid::Uuid::new_v4().simple());
            Place::Unix(std::env::temp_dir().join(name))
        } else {
            Place::Loopback
        };
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let (here, listening) = tokio::sync::oneshot::channel();
        let work = rt.spawn(async move {
            let listener = Listener::bind(&place, key).unwrap();
            let _ = here.send(listener.address());
            let s = service.clone();
            tokio::select! {
                _ = listener.serve(service.routes(), std::future::pending()) => {}
                why = s.run() => panic!("the Node ended: {why}"),
                _ = stopped => {}
            }
        });
        *at.lock().unwrap() = Some(listening.await.unwrap());
        NodeProgram {
            rt,
            node,
            stop,
            work,
            at,
        }
    }

    async fn end(self) {
        if let Some(Address::Unix(p)) = self.at.lock().unwrap().take() {
            let _ = std::fs::remove_file(p);
        }
        let _ = self.stop.send(());
        self.work.await.unwrap();
        let node = self.node;
        tokio::task::spawn_blocking(move || node.stop())
            .await
            .unwrap()
            .unwrap();
        self.rt.shutdown_background();
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sites_link_works_through_the_node_program_and_after_its_restart() {
    // (A long poll: what arrives quickly was pushed over the link.)
    let (t, col, bin_id) = set_up_polling("cx-nodeprog", Duration::from_secs(20)).await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    let token = link_token_for_b(&t).await;

    let data = t.fb.dir.join("node-program");
    let endpoint = std::env::temp_dir()
        .join(format!("vesper-np-{}.sock", std::process::id()))
        .to_string_lossy()
        .into_owned();
    let program_key = Key::random();
    let at: At = Arc::default();
    let w = at.clone();
    let client = Client::new(program_key.clone(), move || w.lock().unwrap().clone());

    // The control program's side is there before the node program.
    std::fs::create_dir_all(&data).unwrap();
    let node = RemoteNode::follow(client, &data, Hosting::Host);
    assert!(!node.there(Duration::from_millis(300)).await);
    assert!(node.awaited(), "nothing goes out unencrypted meanwhile");
    assert_eq!(node.now().mode, protocol::IdnNodeMode::Unavailable);
    let n = node.clone();
    let e = blocking(move || n.join_with_code("123456").unwrap_err()).await;
    assert!(e.contains("isn't there"), "{e}");

    let start = || {
        NodeProgram::start(
            data.clone(),
            endpoint.clone(),
            program_key.clone(),
            at.clone(),
        )
    };
    let program = start().await;
    assert!(node.there(Duration::from_secs(10)).await);
    let now = node.now();
    assert_eq!(now.mode, protocol::IdnNodeMode::Hosted, "{now:?}");
    assert_eq!(now.endpoint.as_deref(), Some(endpoint.as_str()));
    assert!(now.host_spki.is_some() && now.site.is_some(), "{now:?}");
    assert_eq!(node.starts(), 1);

    // Enrolled, and refused with the site's words.
    let n = node.clone();
    let e = blocking(move || n.enrol("IDNJ1-nonsense").unwrap_err()).await;
    assert!(!e.is_empty() && !e.contains("isn't there"), "{e}");
    // (A Node just started says "the link isn't started yet" for a moment: asked again, as the
    // site's server does.)
    until("B's Node joins A's link", 10, || async {
        let (n, token) = (node.clone(), token.clone());
        let r = blocking(move || n.enrol(&token)).await;
        if let Err(e) = &r {
            eprintln!("NODEPROG not enrolled yet: {e}");
        }
        r.is_ok()
    })
    .await;

    // B's server uses that Node, as `IdnNodes` does.
    let n = node.clone();
    (t.b.shared.mirror).set_link_source(Some(Arc::new(move |timeout| n.library(timeout))));
    let n = node.clone();
    t.b.shared
        .mirror
        .set_link_streams(Some(Arc::new(move |bulk| {
            let class = if bulk {
                StreamClass::Bulk
            } else {
                StreamClass::Normal
            };
            n.open_stream(protocol::LINK_CODEX_SERVICE, class)
        })));
    let h = vesper_server::codex::link_service::handler(
        Arc::downgrade(&t.b.shared),
        tokio::runtime::Handle::current(),
    );
    let library = t.a.shared.library.server().expect("a media library");
    let (n, l) = (node.clone(), library.clone());
    // (Refused until the link runs: offered then all the same.)
    blocking(move || {
        let _ = n.serve(protocol::LINK_CODEX_SERVICE, StreamClass::Bulk, h);
        let _ = n.serve_library(&l);
    })
    .await;

    t.b.shared.mirror.set_lan_path(false);
    until("B's Codex and media are over the link", 60, || async {
        docs_via(&t).await == "link" && media_via(&t).await == "link"
    })
    .await;

    // Pushed: a stream the site opened. A write: one B opened. Media: the off-site library.
    let id = create_presentation(a, &key, "Pushed").await;
    until("the push reaches B", 15, || async {
        has_presentation(&t.b, &id)
    })
    .await;
    let id = create_presentation(b, &key, "Written Off Site").await;
    assert!(has_presentation(&t.a, &id), "the write reached the Codex");
    let red = upload(
        a,
        &key,
        &col,
        "Red.png",
        &solid_png([255, 0, 0]),
        Some(&bin_id),
    )
    .await;
    let red = red["id"].as_str().unwrap().to_string();
    until("the media file lands on B", 60, || async {
        availability(b, &key, &col, &red).await == "online"
    })
    .await;
    until("the box's own library answers the site", 15, || async {
        library_answers(&t).await
    })
    .await;

    // The node program ends: said plainly, at once, and nothing hangs.
    let t0 = Instant::now();
    program.end().await;
    until("it is seen to be away", 5, || async {
        node.now().mode == protocol::IdnNodeMode::Unavailable
    })
    .await;
    eprintln!(
        "NODEPROG seen to be away {:?} after its end began",
        t0.elapsed()
    );
    let away = node.now();
    assert!(away.reason.unwrap().contains("started again by itself"));
    assert!(away.hosting_failed.is_some() && away.awaited);
    assert_eq!(away.host_spki, now.host_spki, "whose key it is stays known");
    let n = node.clone();
    let t0 = Instant::now();
    let sm = blocking(move || {
        assert!(n.library(Duration::from_secs(5)).is_err());
        assert!(n.enrol("IDNJ1-x").is_err());
        // (Said once it is back.)
        n.set_own_site_manager(None)
    })
    .await;
    assert_eq!(sm, Ok(()));
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());

    // A new one: the same Node, everything offered again without anybody asking.
    let t0 = Instant::now();
    let settings = data.join(vesper_idn_host::STATE_DIR).join("node.toml");
    eprintln!(
        "NODEPROG kept: {:?}",
        std::fs::read_to_string(&settings).map(|s| s.lines().count())
    );
    let program = start().await;
    until("the new node program is used", 10, || async {
        node.now().mode == protocol::IdnNodeMode::Hosted
    })
    .await;
    assert_eq!(node.starts(), 2);
    assert_eq!(node.now().host_spki, now.host_spki, "the same Node");
    let ep = endpoint.clone();
    blocking(move || Node::connect_to(&ep, "Vesper test").map(drop))
        .await
        .expect("programs connect to it");
    until(
        "the box's own library answers the site again",
        60,
        || async { library_answers(&t).await },
    )
    .await;
    let id = create_presentation(a, &key, "After The Restart").await;
    until("a push reaches B again", 60, || async {
        has_presentation(&t.b, &id)
    })
    .await;
    eprintln!(
        "NODEPROG the link carries everything again {:?} after the start",
        t0.elapsed()
    );

    // The control program anew: it knows the Node's key before the node program answers.
    let nobody = Client::new(Key::random(), || None);
    let early = RemoteNode::follow(nobody, &data, Hosting::Host);
    assert_eq!(early.now().host_spki, now.host_spki);

    t.b.shared.mirror.set_link_source(None);
    t.b.shared.mirror.set_link_streams(None);
    program.end().await;
    t.end().await;
}

/// The site (A) asks the library B's Node offers for its name, over the link.
async fn library_answers(t: &crate::site::keys::TwoBoxes) -> bool {
    let fp = t.b.shared.site.member_enrollment().unwrap().fingerprint();
    let site = t.a.shared.site.clone();
    let mut ask = Vec::new();
    let head = json!({"op": "request", "kind": idn_library::kinds::HELLO}).to_string();
    for frame in [head.as_bytes(), b"{}"] {
        ask.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        ask.extend_from_slice(frame);
    }
    let answer = blocking(move || {
        site.ask_machine(
            &fp,
            vesper_site::remote::MachineAsk {
                service: idn_library::stream::SERVICE,
                class: StreamClass::Normal,
                request: &ask,
                // (Two frames.)
                whole: &|raw| frames(raw).len() == 2,
                max: 1 << 20,
                within: Duration::from_secs(5),
            },
        )
    })
    .await;
    match answer {
        Ok(raw) => {
            let f = frames(&raw);
            f.len() == 2 && f[0]["st"] == "ok" && f[1]["items"].is_number()
        }
        Err(_) => false,
    }
}

fn frames(mut raw: &[u8]) -> Vec<Value> {
    let mut out = Vec::new();
    while let Some((len, rest)) = raw.split_first_chunk::<4>() {
        let len = u32::from_le_bytes(*len) as usize;
        let Some(frame) = rest.get(..len) else { break };
        out.push(serde_json::from_slice(frame).unwrap_or_default());
        raw = &rest[len..];
    }
    out
}
