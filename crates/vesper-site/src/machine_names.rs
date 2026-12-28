//! Machine names: one name per machine, its IDN Node's own. The Site Manager lists every
//! machine by its Node's name (IDN Beta63: the typed device list, `device_health()`, too); the
//! name an enrolment token carries is only the label the machine enrolled as (`enrolled_as`),
//! never its name. Renaming a machine sets its Node's name through the site: IDN's machine
//! settings change, `SiteCommand::Node { fingerprint, name }`.
//!
//! - **A PC paired by its Launcher** joins the site's link with the pairing's enrolment token
//!   ([`Site::mint_pc_link_token`]); its Node keeps its own name (the PC's host name) until
//!   told another. Its row's name is given to the Node of each link machine tagged with the row
//!   ([`protocol::LINK_PC_TAG`]): once the PC joined, and again at every rename of the row
//!   (`PUT /api/v1/site/pcs/{id}`). Until every such Node took it (the PC not joined yet,
//!   offline), the name is owed and tried again every [`NAME_RETRY`] for [`NAME_OWED_FOR`].
//! - **On the trust connection or the link.** The Site Manager sends a Node's settings on the
//!   LAN trust connection, else on the link (IDN v0.4.29-Beta64+), so a Launcher's own Node
//!   joined by token alone is named too. `SiteCommand::Node` refuses a key that is no Node
//!   setting: only `name` is sent ([`name_settings`]).
//! - **One naming at a time** (`Site::pc_naming`): the tick and a rename never send two names to
//!   one Node in the wrong order, and an owed name is settled only if it is still the one that
//!   was sent ([`settle`]): a rename while a name was on its way owes the new name again.
//! - **Not lost at a restart**: owed names are held in memory only, so at each start of the
//!   Site Manager every PC whose row name isn't the name the site lists for its machine (or
//!   whose machine it doesn't list) is owed again ([`Site::owe_unnamed_pcs`]).
//! - Display boxes, Vesper boxes and the server's own machine are named by their Node (as
//!   the Site Manager lists them); a token handed to one carries its listed name as a label
//!   only.

use super::*;
use idn_site_manager::link::server as link_server;
use protocol::LINK_PC_TAG;

/// An owed name is tried again this often (the PC's link joining takes seconds).
pub const NAME_RETRY: Duration = Duration::from_secs(10);
/// An owed name is given up this long after it was owed (a PC that never joined, or stays
/// offline): renaming the row again owes it again.
pub const NAME_OWED_FOR: Duration = Duration::from_secs(24 * 3600);

/// A PC row's name owed to its machine's Node.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Owed {
    /// Since when.
    since: Instant,
    /// Which owing this is (each [`owe`] a new one; `since` alone could tie).
    seq: u64,
    /// The last try (`None`: none yet).
    tried: Option<Instant>,
}

/// The fingerprints of PC `pc`'s link machines (tagged [`LINK_PC_TAG`]`=<pc>`, neither revoked
/// nor left): the Nodes its row's name goes to.
pub(crate) fn pc_nodes(machines: &[link_server::Machine], pc: &str) -> Vec<String> {
    machines
        .iter()
        .filter(|m| !m.revoked && !m.left)
        .filter(|m| m.tags.get(LINK_PC_TAG).is_some_and(|t| t == pc))
        .map(|m| m.fingerprint.clone())
        .collect()
}

/// The machine settings that set a Node's name (`SiteCommand::Node`'s `name`).
pub(crate) fn name_settings(name: &str) -> serde_json::Map<String, Value> {
    serde_json::Map::from_iter([("name".to_string(), Value::String(name.to_string()))])
}

/// Whether an owed name is due for a try at `now`: not tried yet, or tried [`NAME_RETRY`] ago.
fn due(o: &Owed, now: Instant) -> bool {
    o.tried
        .is_none_or(|t| now.saturating_duration_since(t) >= NAME_RETRY)
}

/// Owes `pc`'s name (again): a new owing, not tried yet.
fn owe(owed: &mut HashMap<String, Owed>, pc: &str, now: Instant) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    owed.insert(
        pc.to_string(),
        Owed {
            since: now,
            seq: SEQ.fetch_add(1, Ordering::Relaxed),
            tried: None,
        },
    );
}

/// `pc`'s name was given (owing `seq`): nothing more owed, unless it was owed again since
/// (a rename while the name was on its way: the new name is still owed).
fn settle(owed: &mut HashMap<String, Owed>, pc: &str, seq: u64) {
    if owed.get(pc).is_some_and(|o| o.seq == seq) {
        owed.remove(pc);
    }
}

impl Site {
    /// Owes PC `pc`'s row name to its machine's Node and tries at once (blocking): after its
    /// pairing's token was minted, and after a rename of the row.
    pub(crate) fn owe_pc_name(&self, pc: &str) {
        owe(&mut lock(&self.pc_names), pc, Instant::now());
        self.give_pc_names(Some(pc));
    }

    /// At a start of the Site Manager (`h`): owes again every Launcher PC whose row name the
    /// site doesn't list for its machine (its Node's name, else as enrolled), or whose machine
    /// it doesn't list, since owed names are held in memory only. Tried by the next tick.
    pub(crate) fn owe_unnamed_pcs(&self, h: &host::Handle) {
        let Some(link) = h.link() else { return };
        let Ok(machines) = link.machines() else {
            return;
        };
        let listed: HashMap<String, String> = h
            .device_health()
            .into_iter()
            .map(|d| (d.fingerprint, d.name))
            .collect();
        let rows: Vec<(String, String)> = lock(&self.state)
            .stored
            .pcs
            .iter()
            .filter(|(_, p)| p.launcher_key.is_some())
            .map(|(id, p)| (id.clone(), p.name.clone()))
            .collect();
        let now = Instant::now();
        let mut owed = lock(&self.pc_names);
        for (pc, name) in rows {
            let nodes = pc_nodes(&machines, &pc);
            if !nodes.is_empty()
                && nodes.iter().any(|fp| listed.get(fp) != Some(&name))
                && !owed.contains_key(&pc)
            {
                owe(&mut owed, &pc, now);
            }
        }
    }

    /// Tries the owed names (each at most every [`NAME_RETRY`]; `only`: that PC's alone, at
    /// once). Called by the tick (blocking).
    pub(crate) fn give_pc_names(&self, only: Option<&str>) {
        // One naming at a time: a name read and sent while a rename sends the new one would
        // otherwise arrive last.
        let _naming = lock(&self.pc_naming);
        let now = Instant::now();
        let due: Vec<(String, u64)> = {
            let mut owed = lock(&self.pc_names);
            owed.retain(|_, o| now.saturating_duration_since(o.since) < NAME_OWED_FOR);
            owed.iter_mut()
                .filter(|(pc, o)| match only {
                    Some(p) => pc.as_str() == p,
                    None => due(o, now),
                })
                .map(|(pc, o)| {
                    o.tried = Some(now);
                    (pc.clone(), o.seq)
                })
                .collect()
        };
        if due.is_empty() {
            return;
        }
        let Some(h) = self.handle() else { return };
        let Some(link) = h.link() else { return };
        let machines = match link.machines() {
            Ok(ms) => ms,
            Err(e) => {
                tracing::debug!("the link's machines, to name PCs' Nodes: {e}");
                return;
            }
        };
        for (pc, seq) in due {
            let name = lock(&self.state)
                .stored
                .pcs
                .get(&pc)
                .map(|p| p.name.clone());
            let Some(name) = name else {
                // The row went: nothing to name.
                settle(&mut lock(&self.pc_names), &pc, seq);
                continue;
            };
            let nodes = pc_nodes(&machines, &pc);
            // Every Node of the PC told: nothing more owed.
            if self.name_nodes(&pc, &nodes, &name) {
                settle(&mut lock(&self.pc_names), &pc, seq);
            }
        }
    }

    /// Sets the name of each Node in `nodes` (PC `pc`'s) to `name`, as the server. Whether
    /// every one took it (none: not joined yet, so not given).
    fn name_nodes(&self, pc: &str, nodes: &[String], name: &str) -> bool {
        if nodes.is_empty() {
            return false;
        }
        let actor = self.server_actor();
        let mut all = true;
        for fp in nodes {
            let cmd = SiteCommand::Node {
                fingerprint: fp.clone(),
                settings: idn_site_manager::typed::Settings(name_settings(name)),
            };
            match self.run(&actor, &cmd) {
                Ok(_) => {
                    tracing::info!(pc, machine = %fp, name, "the PC's machine is named after its row (its IDN Node's name)");
                }
                Err(e) => {
                    tracing::debug!(pc, machine = %fp, "naming the PC's IDN Node (tried again): {}", e.message);
                    all = false;
                }
            }
        }
        if all {
            self.changed([SitePart::Devices]);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(fp: &str, tags: &[(&str, &str)], revoked: bool, left: bool) -> link_server::Machine {
        link_server::Machine {
            fingerprint: fp.into(),
            // The token's label: never what the Node is called.
            name: "Enrolled label".into(),
            topic: String::new(),
            tags: tags
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            enrolled_ms: 0,
            last_seen_ms: 0,
            version: String::new(),
            carrier: String::new(),
            revoked,
            left,
            online: None,
        }
    }

    /// Lane N1 A: a PC's name goes to the Nodes of the link machines tagged with its row, never
    /// to a revoked or departed record, nor to another PC's.
    #[test]
    fn a_pcs_name_goes_to_the_nodes_tagged_with_its_row() {
        let ms = [
            machine("fp-a", &[(LINK_PC_TAG, "pc-1")], false, false),
            machine("fp-old", &[(LINK_PC_TAG, "pc-1")], true, false),
            machine("fp-gone", &[(LINK_PC_TAG, "pc-1")], false, true),
            machine("fp-b", &[(LINK_PC_TAG, "pc-2")], false, false),
            machine(
                "fp-box",
                &[
                    (LINK_PC_TAG, "pc-1"),
                    (protocol::LINK_MACHINE_TAG, "fp-box"),
                ],
                false,
                false,
            ),
            machine("fp-none", &[], false, false),
        ];
        assert_eq!(pc_nodes(&ms, "pc-1"), ["fp-a", "fp-box"]);
        assert_eq!(pc_nodes(&ms, "pc-2"), ["fp-b"]);
        assert!(pc_nodes(&ms, "pc-3").is_empty());
    }

    /// The settings change IDN documents for a machine's name (`SiteCommand::Node`).
    #[test]
    fn the_name_is_the_nodes_name_setting() {
        let cmd = SiteCommand::Node {
            fingerprint: "fp-a".into(),
            settings: idn_site_manager::typed::Settings(name_settings("Booth Laptop")),
        };
        let body = cmd.body();
        assert_eq!(body["fingerprint"], "fp-a");
        assert_eq!(body["name"], "Booth Laptop");
    }

    #[test]
    fn an_owed_name_is_tried_again_after_a_while() {
        let now = Instant::now();
        let fresh = Owed {
            since: now,
            seq: 0,
            tried: None,
        };
        assert!(due(&fresh, now));
        let just = Owed {
            since: now,
            seq: 0,
            tried: Some(now),
        };
        assert!(!due(&just, now + Duration::from_secs(1)));
        assert!(due(&just, now + NAME_RETRY));
    }

    /// Bug run 4 X3-4: a rename while the tick was giving the old name owes the new one
    /// still; the tick settling its own (older) owing doesn't drop it.
    #[test]
    fn a_rename_during_the_tick_stays_owed() {
        let now = Instant::now();
        let mut owed = HashMap::new();
        owe(&mut owed, "pc-1", now);
        // The tick takes it (the old name on its way)...
        let tick = owed["pc-1"].seq;
        // ...the row is renamed meanwhile, at the same instant even...
        owe(&mut owed, "pc-1", now);
        let rename = owed["pc-1"].seq;
        assert_ne!(tick, rename);
        // ...and the tick's name arrives: the new one is still owed.
        settle(&mut owed, "pc-1", tick);
        assert!(owed.contains_key("pc-1"), "the renamed name was dropped");
        // The rename's own try settles it.
        settle(&mut owed, "pc-1", rename);
        assert!(owed.is_empty());
        // Settling a PC never owed is nothing.
        settle(&mut owed, "pc-2", rename);
        assert!(owed.is_empty());
    }
}
