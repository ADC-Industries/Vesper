//! This machine's IDN Node as the server uses it, wherever it is hosted: in this process
//! ([`MachineNode`]: one process for everything, tests) or in the program beside it
//! ([`super::RemoteNode`]).

use crate::mosaic::node::{APP_NAME, LinkIncoming, LinkService, no_own_link};
use idn_library::Library;
use idn_library::server::LibraryServer;
use idn_open_protocol::node::Node;
use protocol::{IdnNodeMode, IdnSiteNotice};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use vesper_codex::link_stream::{LinkDuplex, LinkOpening};
use vesper_idn_host::{
    Fault, Hosting, MachineNode, Mode, RememberedSite, SiteInfo, SiteStatus, SiteVia, StreamClass,
};

/// Everything the Node tells about itself.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NodeState {
    /// Hosted by Vesper, a client of another program's, or none.
    pub mode: IdnNodeMode,
    /// Why there is none.
    pub reason: Option<String>,
    /// Hosting is turned off (`--idn-node client-only`).
    pub client_only: bool,
    /// Why there is none though there should be ([`MachineNode::hosting_failed`]).
    pub hosting_failed: Option<String>,
    /// This machine is to have one ([`MachineNode::awaited`]).
    pub awaited: bool,
    /// Where programs connect to it.
    pub endpoint: Option<String>,
    /// Its fingerprint (hosted, in a site).
    pub fingerprint: Option<String>,
    /// Its device key (hosted).
    pub host_spki: Option<String>,
    pub site_address: Option<String>,
    /// Its membership (hosted).
    pub site: Option<SiteStatus>,
    pub clock_locked: Option<bool>,
    #[serde(with = "remembered")]
    pub sites: Vec<RememberedSite>,
    #[serde(with = "found")]
    pub sites_found: Vec<SiteInfo>,
    pub site_notice: Option<IdnSiteNotice>,
}

impl NodeState {
    /// `m`'s now. Blocking.
    pub fn of(m: &MachineNode) -> NodeState {
        NodeState {
            mode: match m.mode() {
                Mode::Hosted => IdnNodeMode::Hosted,
                Mode::Client => IdnNodeMode::Client,
                Mode::Unavailable => IdnNodeMode::Unavailable,
            },
            reason: m.reason(),
            client_only: m.hosting() == Hosting::ClientOnly,
            hosting_failed: m.hosting_failed(),
            awaited: m.awaited(),
            endpoint: m.endpoint(),
            fingerprint: m.enrollment().map(|e| e.fingerprint()),
            host_spki: m.host_spki(),
            site_address: m.site_address().map(|a| a.to_string()),
            site: m.site_status(),
            clock_locked: m.clock().map(|c| c.usable()),
            sites: m.sites(),
            sites_found: m.sites_found(),
            site_notice: m.site_notice().map(|n| n.to_wire()),
        }
    }
}

/// [`RememberedSite`]s as JSON (what Vesper goes by of them).
mod remembered {
    use super::*;
    use serde::{Deserializer, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Wire {
        slot: String,
        id: String,
        name: String,
        server: String,
        active: bool,
        found: bool,
        locked: bool,
        revoked: bool,
        damaged: bool,
        joined: bool,
    }

    pub fn serialize<S: Serializer>(v: &[RememberedSite], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter().map(|r| Wire {
            slot: r.slot.clone(),
            id: r.id.clone(),
            name: r.name.clone(),
            server: r.server.clone(),
            active: r.active,
            found: r.found,
            locked: r.locked,
            revoked: r.revoked,
            damaged: r.damaged,
            joined: r.joined,
        }))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RememberedSite>, D::Error> {
        let sites = Vec::<Wire>::deserialize(d)?;
        let of = |w: Wire| RememberedSite {
            slot: w.slot,
            id: w.id,
            name: w.name,
            server: w.server,
            last_address: None,
            active: w.active,
            found: w.found,
            locked: w.locked,
            revoked: w.revoked,
            damaged: w.damaged,
            joined: w.joined,
            last_active: 0,
            via: SiteVia::Lan,
            link: None,
        };
        Ok(sites.into_iter().map(of).collect())
    }
}

/// The sites site search found, as JSON.
mod found {
    use super::*;
    use serde::{Deserializer, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Wire {
        name: String,
        addr: std::net::Ipv4Addr,
        port: u16,
        ca: String,
    }

    pub fn serialize<S: Serializer>(v: &[SiteInfo], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter().map(|i| Wire {
            name: i.name.clone(),
            addr: i.addr,
            port: i.port,
            ca: i.ca.clone(),
        }))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SiteInfo>, D::Error> {
        let of = |w: Wire| SiteInfo {
            name: w.name,
            addr: w.addr,
            port: w.port,
            ca: w.ca,
        };
        Ok((Vec::<Wire>::deserialize(d)?.into_iter().map(of)).collect())
    }
}

/// This machine's Node for the server. Blocking, but for [`OwnNode::now`],
/// [`OwnNode::awaited`] and [`OwnNode::open_stream`].
pub trait OwnNode: Send + Sync + std::fmt::Debug {
    /// Its state, as last heard where it is in another program.
    fn now(&self) -> NodeState;
    /// Its state, asked now.
    fn fresh(&self) -> NodeState {
        self.now()
    }
    /// Whether this machine is to have a Node, there now or not.
    fn awaited(&self) -> bool;
    /// What is wrong on this machine now, by the Node ([`MachineNode::faults`]; empty while it
    /// can't be asked).
    fn faults(&self) -> Vec<Fault>;
    /// Counts up each time the Node is there again after it was gone.
    fn starts(&self) -> u64 {
        0
    }
    /// A connection to it, as any program on the machine has one.
    fn connect(&self) -> Result<Node, String>;
    fn set_own_site_manager(&self, sm: Option<(&Path, &str)>) -> Result<(), String>;
    fn set_site(&self, server: Option<&str>) -> Result<(), String>;
    fn join_with_code(&self, code: &str) -> Result<(), String>;
    fn switch_site(&self, which: &str) -> Result<(), String>;
    fn forget_site(&self, which: &str) -> Result<(), String>;
    /// Joins the site's link with an enrolment token.
    fn enrol(&self, token: &str) -> Result<(), String>;
    /// Opens a stream to the site's `service` over the Node's link.
    fn open_stream(&self, service: &'static str, class: StreamClass) -> LinkOpening;
    /// Offers `name` over the Node's link.
    fn serve(&self, name: &str, class: StreamClass, to: LinkService) -> io::Result<()>;
    /// The site's media library over the Node's link.
    fn library(&self, timeout: Duration) -> io::Result<Library>;
    /// Offers `library` over the Node's link.
    fn serve_library(&self, library: &Arc<LibraryServer>) -> io::Result<()>;
}

impl OwnNode for MachineNode {
    fn now(&self) -> NodeState {
        NodeState::of(self)
    }

    fn awaited(&self) -> bool {
        MachineNode::awaited(self)
    }

    fn faults(&self) -> Vec<Fault> {
        MachineNode::faults(self)
    }

    fn connect(&self) -> Result<Node, String> {
        MachineNode::connect(self, APP_NAME)
    }

    fn set_own_site_manager(&self, sm: Option<(&Path, &str)>) -> Result<(), String> {
        MachineNode::set_own_site_manager(self, sm)
    }

    fn set_site(&self, server: Option<&str>) -> Result<(), String> {
        MachineNode::set_site(self, server)
    }

    fn join_with_code(&self, code: &str) -> Result<(), String> {
        MachineNode::join_with_code(self, code)
    }

    fn switch_site(&self, which: &str) -> Result<(), String> {
        MachineNode::switch_site(self, which)
    }

    fn forget_site(&self, which: &str) -> Result<(), String> {
        MachineNode::forget_site(self, which)
    }

    fn enrol(&self, token: &str) -> Result<(), String> {
        let link = self.link().ok_or_else(|| no_own_link().to_string())?;
        let st = link.enrol(token).map_err(|e| e.to_string())?;
        enrolled(st.enrolled, st.last_error)
    }

    fn open_stream(&self, service: &'static str, class: StreamClass) -> LinkOpening {
        let link = self.link();
        Box::pin(async move {
            let s = link
                .ok_or_else(no_own_link)?
                .open_stream(service, class)
                .await?;
            Ok(Box::new(s) as Box<dyn LinkDuplex>)
        })
    }

    fn serve(&self, name: &str, class: StreamClass, to: LinkService) -> io::Result<()> {
        self.serve_link(name, class, move |i| to(LinkIncoming::from(i)))
    }

    fn library(&self, timeout: Duration) -> io::Result<Library> {
        self.link().ok_or_else(no_own_link)?.library(timeout)
    }

    fn serve_library(&self, library: &Arc<LibraryServer>) -> io::Result<()> {
        self.link().ok_or_else(no_own_link)?.serve_library(library)
    }
}

/// What came of an enrolment token.
pub(super) fn enrolled(enrolled: bool, last_error: Option<String>) -> Result<(), String> {
    if enrolled {
        return Ok(());
    }
    Err(last_error.unwrap_or_else(|| "the site didn't take the token".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the server goes by comes through the connection as it was.
    #[test]
    fn the_state_goes_across() {
        let state = NodeState {
            mode: IdnNodeMode::Hosted,
            awaited: true,
            endpoint: Some("/run/idn-node/node.sock".into()),
            host_spki: Some("3059".into()),
            site: Some(SiteStatus {
                state: "enrolled".into(),
                connected: true,
                server: Some("192.0.2.10:5959".into()),
                ..Default::default()
            }),
            clock_locked: Some(true),
            sites: vec![RememberedSite {
                slot: "site-1".into(),
                id: "00112233aabbccdd".into(),
                name: "Main".into(),
                server: "192.0.2.10:5959".into(),
                last_address: None,
                active: true,
                found: true,
                locked: false,
                revoked: false,
                damaged: false,
                joined: true,
                last_active: 0,
                via: SiteVia::Lan,
                link: None,
            }],
            sites_found: vec![SiteInfo {
                name: "MAIN".into(),
                addr: [192, 0, 2, 10].into(),
                port: 5959,
                ca: "ca".into(),
            }],
            ..Default::default()
        };
        let sent = serde_json::to_value(&state).unwrap();
        let back: NodeState = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), sent);
        assert_eq!(back.sites[0].slot, "site-1");
        assert!(back.sites[0].active && back.sites[0].joined);
        assert_eq!(back.sites_found[0].server(), "192.0.2.10:5959");
        assert_eq!(back.site.unwrap().state, "enrolled");
    }
}
