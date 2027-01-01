//! The machine's IDN Node as the desk, the display and the switcher programs use it: each
//! connects to it itself, where the node program says it is, and anew after that one started
//! again.

use super::node::Numbered;
use super::remote::wait;
use crate::lock;
use idn_open_protocol::node::Node;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use uuid::Uuid;
use vesper_programs::local::Client;

/// How long the node program may take to say how the Node is.
const ASK: Duration = Duration::from_secs(2);
/// How often [`MachineNode::keep`] looks whether the Node is another one.
const LOOK: Duration = Duration::from_secs(2);
/// How often while there was none yet.
const SOON: Duration = Duration::from_millis(250);

/// The way to it.
pub struct MachineNode {
    program: Client,
    /// This program's name at it.
    name: &'static str,
    rt: Handle,
    now: Mutex<Now>,
}

/// As last seen.
#[derive(Default)]
struct Now {
    /// Which start of the node program the connection is to.
    node: Option<(Uuid, Arc<Node>)>,
    awaited: Option<bool>,
}

impl MachineNode {
    /// `program`: the node program. (In a Tokio runtime.)
    pub fn new(program: Client, name: &'static str) -> Arc<MachineNode> {
        Arc::new(MachineNode {
            program,
            name,
            rt: Handle::current(),
            now: Mutex::default(),
        })
    }

    /// The Node, and whether there is to be one. Blocking.
    pub fn get(&self) -> (Option<Arc<Node>>, bool) {
        if std::env::var("IDN_NODE").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
            return (None, false);
        }
        let now = wait(&self.rt, self.program.call("/node/state", None, ASK))
            .ok()
            .and_then(|v| serde_json::from_value::<Numbered>(v).ok());
        let mut m = lock(&self.now);
        if let Some(now) = now {
            m.awaited = Some(now.state.awaited);
            let connected = m.node.as_ref().is_some_and(|(run, _)| *run == now.run);
            if let Some(ep) = now.state.endpoint.filter(|_| !connected) {
                match Node::connect_to(&ep, self.name) {
                    Ok(n) => m.node = Some((now.run, Arc::new(n))),
                    Err(e) => {
                        tracing::debug!("the IDN Node at {ep}: {e}");
                        m.node = None;
                    }
                }
            } else if !connected {
                m.node = None;
            }
        }
        // (Until the Node said otherwise there is to be one: nothing goes out unencrypted.)
        (
            m.node.as_ref().map(|(_, n)| n.clone()),
            m.awaited.unwrap_or(true),
        )
    }

    /// Stays connected to it for as long as this program runs: IDN tells a connected program
    /// the site's time, which then goes with every picture and sound it sends. (Without it a
    /// switcher can't line up the pictures with its own, and shows some twice and others not at
    /// all.) `took` gets the connection, for the site's identity on them.
    ///
    /// It is one connection for good, which IDN itself makes again after the node program
    /// started again: what was opened with it goes on with it. Another one only once the Node
    /// is at another endpoint.
    pub async fn keep(self: Arc<Self>, took: impl Fn(&Arc<Node>) + Send + Sync + 'static) -> ! {
        let took = Arc::new(took);
        let mut kept: Option<Arc<Node>> = None;
        loop {
            if !kept.as_ref().is_some_and(|n| n.is_up()) {
                let (me, took, old) = (self.clone(), took.clone(), kept.clone());
                let new = tokio::task::spawn_blocking(move || {
                    let node = me.other_than(old.as_deref())?;
                    took(&node);
                    Some(node)
                });
                if let Ok(Some(node)) = new.await {
                    kept = Some(node);
                }
            }
            // (Quickly at first: what is opened meanwhile has to be opened again.)
            tokio::time::sleep(if kept.is_some() { LOOK } else { SOON }).await;
        }
    }

    /// A connection to the Node, unless it is where `old` is. Blocking.
    fn other_than(&self, old: Option<&Node>) -> Option<Arc<Node>> {
        if std::env::var("IDN_NODE").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
            return None;
        }
        let said = wait(&self.rt, self.program.call("/node/state", None, ASK)).ok()?;
        let now: Numbered = serde_json::from_value(said).ok()?;
        let ep = now.state.endpoint?;
        if old.is_some_and(|n| n.endpoint() == ep) {
            return None;
        }
        Node::connect_to(&ep, self.name)
            .inspect_err(|e| tracing::debug!("the IDN Node at {ep}: {e}"))
            .ok()
            .map(Arc::new)
    }

    /// Waits for it, `limit` at most, unless there is to be none.
    pub async fn there(self: &Arc<Self>, limit: Duration) {
        let end = Instant::now() + limit;
        loop {
            let me = self.clone();
            let got = tokio::task::spawn_blocking(move || me.get()).await;
            if got.is_ok_and(|(node, awaited)| node.is_some() || !awaited) {
                return;
            }
            if Instant::now() >= end {
                return tracing::warn!("this machine's IDN Node isn't there yet");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
