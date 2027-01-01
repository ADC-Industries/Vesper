//! The node program (`vesper --role node`): it hosts the machine's IDN Node and gives the
//! control program over the private connection what IDN gives only to the hosting process.
//!
//! | Route | |
//! |---|---|
//! | `GET /node/events` | [`Told`] lines: the Node's state now and at each change, streams the site opened |
//! | `GET /node/state` | the state, read now |
//! | `GET /node/faults` | what is wrong on the machine now ([`vesper_idn_host::Fault`]s) |
//! | `POST /node/own-site-manager` | `{dir, server}` or `null` |
//! | `POST /node/site`, `/node/join`, `/node/switch`, `/node/forget` | `{value}` |
//! | `POST /node/enrol` | `{value}`: the link's enrolment token |
//! | `POST /node/services/{name}` | `{bulk}`: offers a link service; its streams are told as `incoming` |
//! | `GET /node/incoming/{id}` | becomes a stream the site opened |
//! | `GET /node/open?service=&bulk=` | becomes a stream to a service of the site |
//!
//! The Node outlives the control program: what it was told (its Site Manager, the services)
//! stays, and the next control program says it again.

use super::own::{NodeState, enrolled};
use crate::lock;
use crate::mosaic::node::{LinkIncoming, no_own_link};
use axum::extract::{Path, Query, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;
use vesper_idn_host::{Fault, MachineNode, StreamClass};
use vesper_programs::local::{self, Events, Refusal};

/// How often the Node is looked at.
const LOOK: Duration = Duration::from_secs(1);
/// A Node that isn't hosted here is looked for again this often.
const RECHECK: Duration = Duration::from_secs(5);
/// A link service is offered again this often (a link started again forgets it).
const OFFER: Duration = Duration::from_secs(60);
/// A stream the control program doesn't take is dropped after this.
const UNCLAIMED: Duration = Duration::from_secs(10);
/// Once the control program is done with a stream, the site may still send for this long
/// without a byte.
const LINGER: Duration = Duration::from_secs(30);

/// The Node's state as sent: which start of the node program it is from, and its place among
/// that one's.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Numbered {
    pub run: Uuid,
    pub seq: u64,
    pub state: NodeState,
}

/// A stream the site opened to one of the services.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opened {
    pub id: Uuid,
    pub service: String,
    pub from: Option<(String, String)>,
}

/// A line of `GET /node/events`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Told {
    State(Box<Numbered>),
    Incoming(Opened),
}

/// The Site Manager the control program runs beside the Node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnSiteManager {
    pub dir: PathBuf,
    pub server: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Arg {
    pub value: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Class {
    pub bulk: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Open {
    pub service: String,
    pub bulk: bool,
}

struct Offer {
    class: StreamClass,
    offered: Option<Instant>,
}

/// What the node program serves.
pub struct NodeService {
    machine: Arc<MachineNode>,
    run: Uuid,
    seq: Mutex<u64>,
    /// The last state, and as JSON without its number to see a change.
    state: watch::Sender<(serde_json::Value, Numbered)>,
    /// The control program's events.
    control: Mutex<Option<mpsc::Sender<serde_json::Value>>>,
    offers: Mutex<HashMap<String, Offer>>,
    /// Streams the control program was told of and hasn't taken yet.
    waiting: Mutex<HashMap<Uuid, (LinkIncoming, Instant)>>,
}

type Answer = Result<Json<Numbered>, Refusal>;

impl NodeService {
    /// Blocking (it reads the Node).
    pub fn new(machine: Arc<MachineNode>) -> Arc<NodeService> {
        let run = Uuid::new_v4();
        let state = NodeState::of(&machine);
        let json = serde_json::to_value(&state).unwrap_or_default();
        Arc::new(NodeService {
            machine,
            run,
            seq: Mutex::new(0),
            state: watch::Sender::new((json, Numbered { run, seq: 0, state })),
            control: Mutex::new(None),
            offers: Mutex::default(),
            waiting: Mutex::default(),
        })
    }

    /// Looks after the Node until it ended by itself, and says why it did: only a new start of
    /// the program helps then.
    pub async fn run(self: &Arc<Self>) -> String {
        let mut looked_for = Instant::now();
        loop {
            tokio::time::sleep(LOOK).await;
            let recheck = looked_for.elapsed() >= RECHECK;
            if recheck {
                looked_for = Instant::now();
            }
            let s = self.clone();
            let ended = tokio::task::spawn_blocking(move || {
                if recheck {
                    s.machine.recheck();
                }
                s.read();
                s.offer();
                lock(&s.waiting).retain(|_, (_, at)| at.elapsed() < UNCLAIMED);
                s.machine.ended()
            })
            .await;
            match ended {
                Ok(None) => {}
                Ok(Some(why)) => return why,
                Err(e) => return e.to_string(),
            }
        }
    }

    /// The Node's state now, told to the control program when it changed.
    fn read(&self) -> Numbered {
        // (One reads at a time, so that a later number is a later state.)
        let mut seq = lock(&self.seq);
        *seq += 1;
        let state = NodeState::of(&self.machine);
        let json = serde_json::to_value(&state).unwrap_or_default();
        let next = Numbered {
            run: self.run,
            seq: *seq,
            state,
        };
        let n = next.clone();
        self.state.send_if_modified(move |s| {
            if s.0 == json {
                return false;
            }
            *s = (json, n);
            true
        });
        next
    }

    /// Offers the services that aren't yet, or not since a while, on the Node's link.
    fn offer(self: &Arc<Self>) {
        let due: Vec<(String, StreamClass)> = lock(&self.offers)
            .iter()
            .filter(|(_, o)| o.offered.is_none_or(|t| t.elapsed() >= OFFER))
            .map(|(n, o)| (n.clone(), o.class))
            .collect();
        for (name, class) in due {
            if let Err(e) = self.offer_one(&name, class) {
                tracing::debug!("{name}: not offered on this machine's link yet: {e}");
            }
        }
    }

    fn offer_one(self: &Arc<Self>, name: &str, class: StreamClass) -> io::Result<()> {
        let (me, service) = (Arc::downgrade(self), name.to_owned());
        self.machine.serve_link(name, class, move |i| {
            if let Some(me) = me.upgrade() {
                me.opened(&service, i.into());
            }
        })?;
        if let Some(o) = lock(&self.offers).get_mut(name) {
            o.offered = Some(Instant::now());
        }
        Ok(())
    }

    /// The site opened a stream to `service`: the control program is told, and takes it.
    fn opened(&self, service: &str, stream: LinkIncoming) {
        let id = Uuid::new_v4();
        let told = Told::Incoming(Opened {
            id,
            service: service.to_owned(),
            from: stream.from.clone(),
        });
        lock(&self.waiting).insert(id, (stream, Instant::now()));
        let sent = (lock(&self.control).as_ref())
            .is_some_and(|c| c.try_send(serde_json::json!(told)).is_ok());
        if !sent {
            tracing::debug!("{service}: a stream while the control program isn't there");
            lock(&self.waiting).remove(&id);
        }
    }

    /// The routes, for [`local::Listener::serve`].
    pub fn routes(self: &Arc<Self>) -> Router {
        Router::new()
            .route("/node/events", get(events))
            .route("/node/state", get(state))
            .route("/node/faults", get(faults))
            .route("/node/own-site-manager", post(own_site_manager))
            .route("/node/site", post(set_site))
            .route("/node/join", post(join))
            .route("/node/switch", post(switch))
            .route("/node/forget", post(forget))
            .route("/node/enrol", post(enrol))
            .route("/node/services/{name}", post(serve))
            .route("/node/incoming/{id}", get(incoming))
            .route("/node/open", get(open))
            .with_state(self.clone())
    }

    /// Does `f` with the Node on a thread that may wait; the state after it.
    async fn on(
        self: Arc<Self>,
        f: impl FnOnce(&Arc<Self>) -> Result<(), Refusal> + Send + 'static,
    ) -> Answer {
        tokio::task::spawn_blocking(move || {
            f(&self)?;
            Ok(Json(self.read()))
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string().into()))
    }
}

type Svc = State<Arc<NodeService>>;

async fn events(State(s): Svc, req: Request) -> Response {
    local::stream(req, move |to| async move {
        let (tx, rx) = mpsc::channel(256);
        *lock(&s.control) = Some(tx.clone());
        tracing::info!("the control program is here");
        let mut states = s.state.subscribe();
        states.mark_changed();
        let t = tx.clone();
        let telling = tokio::spawn(async move {
            while states.changed().await.is_ok() {
                let now = Told::State(Box::new(states.borrow_and_update().1.clone()));
                if t.send(serde_json::json!(now)).await.is_err() {
                    return;
                }
            }
        });
        Events::on(to).send(rx).await;
        telling.abort();
        let mut c = lock(&s.control);
        // (Another may have come meanwhile.)
        if c.as_ref().is_some_and(|c| c.same_channel(&tx)) {
            *c = None;
            tracing::info!("the control program is gone: the Node goes on");
        }
    })
    .into_response()
}

async fn state(State(s): Svc) -> Answer {
    s.on(|_| Ok(())).await
}

async fn faults(State(s): Svc) -> Result<Json<Vec<Fault>>, Refusal> {
    tokio::task::spawn_blocking(move || Json(s.machine.faults()))
        .await
        .map_err(|e| e.to_string().into())
}

async fn own_site_manager(State(s): Svc, Json(sm): Json<Option<OwnSiteManager>>) -> Answer {
    s.on(move |s| {
        let sm = sm.as_ref().map(|m| (m.dir.as_path(), m.server.as_str()));
        Ok(s.machine.set_own_site_manager(sm)?)
    })
    .await
}

async fn set_site(State(s): Svc, Json(v): Json<Arg>) -> Answer {
    s.on(move |s| Ok(s.machine.set_site(v.value.as_deref())?))
        .await
}

async fn join(State(s): Svc, Json(v): Json<Arg>) -> Answer {
    s.on(move |s| Ok(s.machine.join_with_code(&v.value.unwrap_or_default())?))
        .await
}

async fn switch(State(s): Svc, Json(v): Json<Arg>) -> Answer {
    s.on(move |s| Ok(s.machine.switch_site(&v.value.unwrap_or_default())?))
        .await
}

async fn forget(State(s): Svc, Json(v): Json<Arg>) -> Answer {
    s.on(move |s| Ok(s.machine.forget_site(&v.value.unwrap_or_default())?))
        .await
}

async fn enrol(State(s): Svc, Json(v): Json<Arg>) -> Answer {
    s.on(move |s| {
        // (Not `OwnNode::enrol`: the state isn't needed to say what came of it.)
        let link = s.machine.link().ok_or_else(no_own_link)?;
        let st = link.enrol(&v.value.unwrap_or_default())?;
        Ok(enrolled(st.enrolled, st.last_error)?)
    })
    .await
}

async fn serve(State(s): Svc, Path(name): Path<String>, Json(c): Json<Class>) -> Answer {
    s.on(move |s| {
        let class = class(c.bulk);
        lock(&s.offers).insert(
            name.clone(),
            Offer {
                class,
                offered: None,
            },
        );
        // (Refused: offered as soon as the link runs all the same.)
        Ok(s.offer_one(&name, class)?)
    })
    .await
}

async fn incoming(State(s): Svc, Path(id): Path<Uuid>, req: Request) -> Response {
    let Some((i, _)) = lock(&s.waiting).remove(&id) else {
        let gone = io::Error::new(io::ErrorKind::NotFound, "the stream is gone");
        return Refusal::from(gone).into_response();
    };
    local::stream(req, move |control| splice(control, i.stream)).into_response()
}

async fn open(State(s): Svc, Query(o): Query<Open>, req: Request) -> Response {
    let opened = async {
        let link = s.machine.link().ok_or_else(no_own_link)?;
        link.open_stream(&o.service, class(o.bulk)).await
    };
    match opened.await {
        Ok(link) => local::stream(req, move |control| splice(control, link)).into_response(),
        Err(e) => Refusal::from(e).into_response(),
    }
}

fn class(bulk: bool) -> StreamClass {
    if bulk {
        StreamClass::Bulk
    } else {
        StreamClass::Normal
    }
}

/// Bytes both ways until both are done. Once the control program is (it closed the stream, or
/// is gone itself), the other way ends too when nothing more comes for [`LINGER`].
async fn splice<A, B>(control: A, link: B)
where
    A: AsyncRead + AsyncWrite,
    B: AsyncRead + AsyncWrite,
{
    let (from_control, to_control) = tokio::io::split(control);
    let (from_link, to_link) = tokio::io::split(link);
    let (done_tx, done) = watch::channel(false);
    let up = async {
        let r = pass(from_control, to_link, None).await;
        done_tx.send_replace(true);
        r
    };
    let down = pass(from_link, to_control, Some(done));
    // (An error either way ends both.)
    let _ = tokio::try_join!(up, down);
}

async fn pass(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    mut other_done: Option<watch::Receiver<bool>>,
) -> io::Result<()> {
    let mut buf = vec![0u8; 64 << 10];
    loop {
        let idle = async {
            match &mut other_done {
                Some(d) => {
                    let _ = d.wait_for(|d| *d).await;
                    tokio::time::sleep(LINGER).await;
                }
                None => std::future::pending().await,
            }
        };
        let n = tokio::select! {
            n = from.read(&mut buf) => n?,
            _ = idle => return Err(io::ErrorKind::TimedOut.into()),
        };
        if n == 0 {
            return to.shutdown().await;
        }
        to.write_all(&buf[..n]).await?;
        to.flush().await?;
    }
}
