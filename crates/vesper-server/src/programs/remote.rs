//! The machine's IDN Node, hosted in the node program, as the control program uses it.
//!
//! [`RemoteNode`] follows the node program's events and keeps the last state. While that
//! program is away every question is answered at once from what is known, and everything that
//! asks the Node to do something says why it can't; once it is back it is told again what it
//! has to know (this server's Site Manager, the link services).

use super::node::{Arg, Class, Numbered, Opened, OwnSiteManager, Told};
use super::own::{NodeState, OwnNode};
use crate::lock;
use crate::mosaic::node::{APP_NAME, LinkIncoming, LinkService};
use idn_library::Library;
use idn_library::server::LibraryServer;
use idn_library::stream::{Dial, LibraryStream, SERVICE, WithTimeout};
use idn_open_protocol::channel::Peer;
use idn_open_protocol::node::Node;
use protocol::IdnNodeMode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::watch;
use vesper_codex::link_stream::{LINK_PEER_KIND, LinkDuplex, LinkOpening};
use vesper_idn_host::{Fault, Hosting, StreamClass};
use vesper_programs::local::{CallError, Client, Heard, Stream};

/// How long the Node may take for something it does by itself.
const ASK: Duration = Duration::from_secs(10);
/// ... for something the site has to answer.
const ASK_SITE: Duration = Duration::from_secs(60);
/// A read or write on a stream to a library without a limit of the library's own.
const STREAM: Duration = Duration::from_secs(60);
/// The control program keeps the Node's key here (`<data>/`): a Site Manager that starts while
/// the node program is away still knows its host.
const KEPT: &str = "idn-node-key.json";

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeptKey {
    host_spki: String,
}

/// The Node in the node program. Its calls block (but for [`OwnNode::now`],
/// [`OwnNode::awaited`] and [`OwnNode::open_stream`]).
pub struct RemoteNode {
    client: Client,
    rt: Handle,
    client_only: bool,
    /// Nobody wants a Node on this machine (`IDN_NODE=off`).
    off: bool,
    kept: PathBuf,
    known: watch::Sender<Known>,
    said: Mutex<Said>,
}

/// What is known of the Node.
#[derive(Clone, Debug)]
struct Known {
    /// The node program answers, and this is the state; else why it doesn't.
    here: Result<(), String>,
    last: Option<Numbered>,
    starts: u64,
    /// The key of the Node hosted here, as last heard, also before this start.
    host_spki: Option<String>,
}

/// What this program told the Node, and tells it again.
#[derive(Default)]
struct Said {
    /// This server's Site Manager (`None` until it was said once).
    site_manager: Option<Option<OwnSiteManager>>,
    services: HashMap<String, (StreamClass, LinkService)>,
}

impl std::fmt::Debug for RemoteNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteNode")
            .field("known", &*self.known.borrow())
            .finish()
    }
}

/// `why`, for people.
fn away(why: &str) -> String {
    format!(
        "the part of the server that runs this machine's IDN Node isn't there ({why}); it is \
         started again by itself"
    )
}

impl RemoteNode {
    /// Follows the node program at `client` from now on (within the runtime that does the
    /// work: not a single-threaded one).
    pub fn follow(client: Client, data_dir: &Path, hosting: Hosting) -> Arc<RemoteNode> {
        let kept = data_dir.join(KEPT);
        let host_spki = std::fs::read(&kept)
            .ok()
            .and_then(|b| serde_json::from_slice::<KeptKey>(&b).ok())
            .map(|k| k.host_spki)
            .filter(|k| !k.is_empty());
        let me = Arc::new(RemoteNode {
            client: client.clone(),
            rt: Handle::current(),
            client_only: hosting == Hosting::ClientOnly,
            off: std::env::var("IDN_NODE").is_ok_and(|v| v.eq_ignore_ascii_case("off")),
            kept,
            known: watch::Sender::new(Known {
                here: Err("it is still starting".into()),
                last: None,
                starts: 0,
                host_spki,
            }),
            said: Mutex::default(),
        });
        let weak = Arc::downgrade(&me);
        tokio::spawn(client.follow("/node/events", move |h| {
            let Some(me) = weak.upgrade() else {
                return false;
            };
            me.heard(h);
            true
        }));
        me
    }

    /// Waits until the node program told its state, `limit` at most; whether it did.
    pub async fn there(&self, limit: Duration) -> bool {
        let mut known = self.known.subscribe();
        tokio::time::timeout(limit, known.wait_for(|k| k.here.is_ok()))
            .await
            .is_ok_and(|r| r.is_ok())
    }

    fn heard(self: &Arc<Self>, h: Heard) {
        match h {
            Heard::Lost(why) => {
                let was_here = self.known.borrow().here.is_ok();
                self.known
                    .send_modify(|k| k.here = Err(why.trim_end_matches('.').to_owned()));
                if was_here {
                    tracing::warn!("{}", away(&why));
                }
            }
            Heard::Event(v) => match serde_json::from_value(v) {
                Ok(Told::State(n)) => {
                    let back = self.known.borrow().here.is_err();
                    self.take(*n, true);
                    if back {
                        self.say_again();
                    }
                }
                Ok(Told::Incoming(o)) => self.incoming(o),
                Err(e) => tracing::warn!("the node program said something unknown: {e}"),
            },
        }
    }

    /// Takes a state in, unless a later one is known. `heard`: from the events, which say that
    /// the program is there.
    fn take(&self, n: Numbered, heard: bool) {
        let mut keep = None;
        self.known.send_modify(|k| {
            let same_run = k.last.as_ref().is_some_and(|l| l.run == n.run);
            // (An answer from a run whose events aren't followed yet, or no longer.)
            if !heard && !same_run {
                return;
            }
            if !same_run {
                k.starts += 1;
            }
            if heard {
                k.here = Ok(());
            }
            if same_run && k.last.as_ref().is_some_and(|l| l.seq > n.seq) {
                return;
            }
            if let Some(key) = &n.state.host_spki
                && k.host_spki.as_ref() != Some(key)
            {
                k.host_spki = Some(key.clone());
                keep = Some(key.clone());
            }
            k.last = Some(n);
        });
        if let Some(host_spki) = keep {
            let json = json!(KeptKey { host_spki }).to_string();
            if let Err(e) = std::fs::write(&self.kept, json) {
                tracing::warn!("{} can't be written: {e}", self.kept.display());
            }
        }
    }

    /// The node program is there (again): it is told what it has to know.
    fn say_again(self: &Arc<Self>) {
        let me = self.clone();
        self.rt.spawn(async move {
            let (sm, services) = {
                let s = lock(&me.said);
                let services: Vec<_> = (s.services.iter())
                    .map(|(n, (c, _))| (n.clone(), *c))
                    .collect();
                (s.site_manager.clone(), services)
            };
            if let Some(sm) = sm {
                match me.ask("/node/own-site-manager", json!(sm), ASK).await {
                    Ok(()) => tracing::info!("this machine's IDN Node knows this server's site again"),
                    Err(e) if sm.is_some() => tracing::warn!(
                        "this machine's IDN Node wasn't told this server's Site Manager is its own: {e}"
                    ),
                    Err(_) => {}
                }
            }
            for (name, class) in services {
                if let Err(e) = me.offer(&name, class).await {
                    tracing::debug!("{name}: not offered on this machine's link yet: {e}");
                }
            }
        });
    }

    /// The start of this server is over: a Node that still knows a Site Manager of the control
    /// program before this one, while this one has none, is told so.
    pub fn started(self: &Arc<Self>) {
        let me = self.clone();
        if lock(&self.said).site_manager.is_none() {
            lock(&self.said).site_manager = Some(None);
            self.rt.spawn(async move {
                let _ = me.ask("/node/own-site-manager", Value::Null, ASK).await;
            });
        }
    }

    /// The site opened a stream to one of the services.
    fn incoming(self: &Arc<Self>, o: Opened) {
        let Some((_, to)) = lock(&self.said).services.get(&o.service).cloned() else {
            return;
        };
        let client = self.client.clone();
        self.rt.spawn(async move {
            match client.open(&format!("/node/incoming/{}", o.id), ASK).await {
                Ok(s) => to(LinkIncoming {
                    from: o.from,
                    stream: Box::new(s),
                }),
                Err(e) => tracing::debug!("{}: a stream was lost: {e}", o.service),
            }
        });
    }

    async fn offer(&self, name: &str, class: StreamClass) -> Result<(), CallError> {
        let bulk = class == StreamClass::Bulk;
        self.ask(
            &format!("/node/services/{name}"),
            json!(Class { bulk }),
            ASK,
        )
        .await
    }

    /// Asks the Node to do something, and takes the state after it in.
    async fn ask(&self, path: &str, body: Value, limit: Duration) -> Result<(), CallError> {
        let n = self.client.call(path, Some(&body), limit).await?;
        if let Ok(n) = serde_json::from_value(n) {
            self.take(n, false);
        }
        Ok(())
    }

    /// [`RemoteNode::ask`] from a thread that may wait.
    fn tell(&self, path: &str, body: Value, limit: Duration) -> Result<(), String> {
        wait(&self.rt, self.ask(path, body, limit)).map_err(said)
    }

    fn arg(&self, path: &str, value: Option<&str>) -> Result<(), String> {
        let value = value.map(str::to_owned);
        self.tell(path, json!(Arg { value }), ASK)
    }
}

/// Why the Node didn't do it.
fn said(e: CallError) -> String {
    match e {
        CallError::Refused(r) => r.text,
        CallError::Away(why) => away(&why),
    }
}

/// Runs `f` to its end from a thread that may wait. (From one of the runtime's own workers too:
/// its other tasks then move to another one.)
pub(crate) fn wait<F: Future>(rt: &Handle, f: F) -> F::Output {
    let _in = rt.enter();
    let run = || rt.block_on(f);
    match Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(run),
        _ => run(),
    }
}

impl OwnNode for RemoteNode {
    fn now(&self) -> NodeState {
        let k = self.known.borrow().clone();
        let last = k.last.map(|n| n.state);
        match k.here {
            Ok(()) => last.unwrap_or_default(),
            Err(why) => {
                let last = last.unwrap_or_default();
                let why = away(&why);
                let wanted = !self.off && !self.client_only;
                NodeState {
                    mode: IdnNodeMode::Unavailable,
                    reason: Some(why.clone()),
                    client_only: self.client_only,
                    hosting_failed: wanted.then_some(why),
                    awaited: self.awaited(),
                    // (Who the Node is doesn't change while it is away.)
                    fingerprint: last.fingerprint,
                    host_spki: k.host_spki,
                    sites: last.sites,
                    site_notice: last.site_notice,
                    ..NodeState::default()
                }
            }
        }
    }

    fn fresh(&self) -> NodeState {
        if let Ok(v) = wait(&self.rt, self.client.call("/node/state", None, ASK))
            && let Ok(n) = serde_json::from_value(v)
        {
            self.take(n, false);
        }
        self.now()
    }

    fn awaited(&self) -> bool {
        // (Until the Node said otherwise there is to be one: nothing goes out unencrypted.)
        let k = self.known.borrow();
        !self.off && k.last.as_ref().is_none_or(|n| n.state.awaited)
    }

    fn faults(&self) -> Vec<Fault> {
        let said = wait(&self.rt, self.client.call("/node/faults", None, ASK));
        said.ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    fn starts(&self) -> u64 {
        self.known.borrow().starts
    }

    fn connect(&self) -> Result<Node, String> {
        let now = self.now();
        let Some(ep) = now.endpoint else {
            return Err(now.reason.unwrap_or_else(|| "no IDN Node here yet".into()));
        };
        Node::connect_to(&ep, APP_NAME).map_err(|e| format!("the IDN Node at {ep}: {e}"))
    }

    fn set_own_site_manager(&self, sm: Option<(&Path, &str)>) -> Result<(), String> {
        let sm = sm.map(|(dir, server)| OwnSiteManager {
            dir: dir.to_path_buf(),
            server: server.to_owned(),
        });
        lock(&self.said).site_manager = Some(sm.clone());
        match wait(&self.rt, self.ask("/node/own-site-manager", json!(sm), ASK)) {
            Ok(()) => Ok(()),
            // Said once it is back. (A Node Vesper hosted before it hosts again.)
            Err(CallError::Away(_)) if self.known.borrow().host_spki.is_some() => Ok(()),
            Err(e) => {
                if matches!(e, CallError::Refused(_)) {
                    lock(&self.said).site_manager = Some(None);
                }
                Err(said(e))
            }
        }
    }

    fn set_site(&self, server: Option<&str>) -> Result<(), String> {
        self.arg("/node/site", server)
    }

    fn join_with_code(&self, code: &str) -> Result<(), String> {
        self.arg("/node/join", Some(code))
    }

    fn switch_site(&self, which: &str) -> Result<(), String> {
        self.arg("/node/switch", Some(which))
    }

    fn forget_site(&self, which: &str) -> Result<(), String> {
        self.arg("/node/forget", Some(which))
    }

    fn enrol(&self, token: &str) -> Result<(), String> {
        let value = Some(token.to_owned());
        self.tell("/node/enrol", json!(Arg { value }), ASK_SITE)
    }

    fn open_stream(&self, service: &'static str, class: StreamClass) -> LinkOpening {
        let client = self.client.clone();
        Box::pin(async move {
            let s = open(&client, service, class == StreamClass::Bulk).await?;
            Ok(Box::new(s) as Box<dyn LinkDuplex>)
        })
    }

    fn serve(&self, name: &str, class: StreamClass, to: LinkService) -> io::Result<()> {
        lock(&self.said)
            .services
            .insert(name.to_owned(), (class, to));
        Ok(wait(&self.rt, self.offer(name, class))?)
    }

    fn library(&self, timeout: Duration) -> io::Result<Library> {
        Library::over(
            Dialer {
                client: self.client.clone(),
                rt: self.rt.clone(),
            },
            timeout,
        )
    }

    fn serve_library(&self, library: &Arc<LibraryServer>) -> io::Result<()> {
        let to = library_service(Arc::downgrade(library), self.rt.clone());
        self.serve(SERVICE, StreamClass::Bulk, to)
    }
}

async fn open(client: &Client, service: &str, bulk: bool) -> io::Result<Stream> {
    // (A service's name is a plain word with dots.)
    let path = format!("/node/open?service={service}&bulk={bulk}");
    client.open(&path, ASK).await
}

/// Answers the streams the site opens to this machine's media library.
fn library_service(library: Weak<LibraryServer>, rt: Handle) -> LinkService {
    Arc::new(move |i: LinkIncoming| {
        let library = library.clone();
        let on = rt.clone();
        rt.spawn_blocking(move || {
            let Some(l) = library.upgrade() else { return };
            // (No machine: the site's own server opened it.)
            let (fingerprint, name) = (i.from).unwrap_or(("site".into(), "the site".into()));
            let from = Peer {
                fingerprint,
                name,
                kind: LINK_PEER_KIND.into(),
            };
            if let Err(e) = l.serve_stream(&from, &mut Blocking::new(i.stream, on)) {
                tracing::debug!(machine = %from.name, "the media library over the link: {e}");
            }
        });
    })
}

/// Opens the streams of the site's library.
struct Dialer {
    client: Client,
    rt: Handle,
}

impl Dial for Dialer {
    fn dial(&self, bulk: bool) -> io::Result<Box<dyn LibraryStream>> {
        let s = wait(&self.rt, open(&self.client, SERVICE, bulk))?;
        Ok(Box::new(Blocking::new(Box::new(s), self.rt.clone())))
    }
}

/// A stream for code that waits.
struct Blocking {
    stream: Box<dyn LinkDuplex>,
    rt: Handle,
    read_limit: Duration,
}

impl Blocking {
    #[allow(clippy::new_ret_no_self)]
    fn new(stream: Box<dyn LinkDuplex>, rt: Handle) -> WithTimeout<Blocking> {
        let b = Blocking {
            stream,
            rt,
            read_limit: STREAM,
        };
        WithTimeout(b, |b, t| b.read_limit = t.unwrap_or(STREAM))
    }

    fn within<T>(
        rt: &Handle,
        limit: Duration,
        f: impl Future<Output = io::Result<T>>,
    ) -> io::Result<T> {
        wait(rt, async {
            tokio::time::timeout(limit, f)
                .await
                .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
        })
    }
}

impl Read for Blocking {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Self::within(&self.rt, self.read_limit, self.stream.read(buf))
    }
}

impl Write for Blocking {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Self::within(&self.rt, STREAM, self.stream.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        Self::within(&self.rt, STREAM, self.stream.flush())
    }
}
