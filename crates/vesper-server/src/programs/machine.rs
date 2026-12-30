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

    /// Stays connected to it for as long as this program runs, for one that does nothing with it
    /// itself: IDN tells a connected program the site's time, which then goes with every picture
    /// and sound it sends. (Without it a switcher can't line up the pictures with its own, and
    /// shows some twice and others not at all.)
    pub async fn keep(self: Arc<Self>) -> ! {
        loop {
            let me = self.clone();
            // (Its answer is kept in there. Away: the next look.)
            let _ = tokio::task::spawn_blocking(move || me.get().0.is_some()).await;
            tokio::time::sleep(LOOK).await;
        }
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
