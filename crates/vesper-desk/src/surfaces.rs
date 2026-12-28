//! Cantor Live's control surfaces (admins' setup): IDN's desk drives a Mackie Control surface
//! over MIDI (`idn_mixer::surface::Surface`, a MIDI port by name) and takes OSC over UDP
//! (`idn_mixer::osc::Osc`, a port and an allow list of senders). Both are off until an admin
//! turns them on, are kept in Vesper's settings ([`SurfacesDoc`]) and run only with the desk:
//! started with it, stopped (dropped) before it stops. Both are full control of the desk on the
//! local network: IDN gives them no sign-in, and OSC's only protection is its allow list (so OSC
//! is turned on only with at least one address in it: IDN's empty list takes any sender on this
//! network). No mapping editor:
//! the desk's own mapping (IDN's README). A Mackie surface that stopped answering (unplugged,
//! restarted) is opened again when the surfaces are next read.
//!
//! Who is on the OSC port (IDN Beta69, `Console::osc_clients()`): the surfaces' read lists the
//! senders the desk listens to (address, port, first and last heard, messages, the last
//! address pattern, subscribed, meters, held back) and the refused ones, asked of the desk at
//! each read (nothing polled here). Cantor's status carries their counts ([`osc_count`]), so a
//! page showing the list reads it again when one comes, goes, subscribes or is refused.
//!
//! A change may carry the `rev` of the read it was made on ([`CantorSurfaces::rev`]): refused
//! (`409`) when the setting changed since, so an admin's "Allow this address" never undoes
//! another admin's change unseen.

use super::*;
use idn_mixer::osc::Osc;
use idn_mixer::surface::Surface;
use protocol::{
    CANTOR_MAX_OSC_ALLOW, CantorMackie, CantorOsc, CantorOscClient, CantorOscCount,
    CantorOscRefused, CantorSurfaces, PutCantorOsc, PutCantorSurfaces,
};
use std::net::IpAddr;

/// The longest MIDI port name taken.
const MAX_PORT_NAME: usize = 100;

/// The control surfaces as set (in Vesper's settings, `machine/cantor.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SurfacesDoc {
    /// The Mackie Control surface's MIDI port name (or part of it); `None`: off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mackie: Option<String>,
    /// OSC; `None`: off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc: Option<OscDoc>,
}

/// OSC as set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OscDoc {
    pub port: u16,
    #[serde(default)]
    pub allow: Vec<IpAddr>,
}

/// The surfaces running with a desk (dropped before its console).
#[derive(Default)]
pub(super) struct Running {
    /// The Mackie surface and the port name it was opened by.
    mackie: Option<(String, Surface)>,
    mackie_problem: Option<String>,
    /// OSC and what it was started with.
    osc: Option<(OscDoc, Osc)>,
    osc_problem: Option<String>,
}

impl Cantor {
    /// The control surfaces, as set and as running (blocking: the MIDI ports are read, and a
    /// Mackie surface that stopped answering is opened again).
    pub fn surfaces(&self) -> CantorSurfaces {
        let desk = lock(&self.inner).desk.clone();
        if let Some(d) = &desk {
            let dead = lock(&d.surfaces)
                .mackie
                .as_ref()
                .is_some_and(|(_, s)| !s.alive());
            if dead {
                self.apply_surfaces(d, true);
            }
        }
        // Read after the Mackie surface was opened again: the setting it was opened by.
        let doc = lock(&self.inner).doc.surfaces.clone();
        let (midi_inputs, midi_outputs, midi_problem) = match idn_mixer::surface::ports() {
            Ok((i, o)) => (i, o, None),
            Err(e) => (Vec::new(), Vec::new(), Some(e)),
        };
        let run = desk.as_ref().map(|d| lock(&d.surfaces));
        let listening = run
            .as_ref()
            .and_then(|r| r.osc.as_ref())
            .map(|(_, o)| o.port());
        let (clients, refused) = match (&desk, listening) {
            (Some(d), Some(_)) => osc_people(&d.console.osc_clients()),
            _ => (Vec::new(), Vec::new()),
        };
        let mackie = CantorMackie {
            port: doc.mackie.clone(),
            connected: run
                .as_ref()
                .and_then(|r| r.mackie.as_ref())
                .is_some_and(|(_, s)| s.alive()),
            problem: run.as_ref().and_then(|r| r.mackie_problem.clone()),
        };
        let osc = CantorOsc {
            on: doc.osc.is_some(),
            port: doc
                .osc
                .as_ref()
                .map_or(protocol::CANTOR_OSC_PORT, |o| o.port),
            allow: doc
                .osc
                .as_ref()
                .map(|o| o.allow.iter().map(IpAddr::to_string).collect())
                .unwrap_or_default(),
            listening,
            problem: run.as_ref().and_then(|r| r.osc_problem.clone()),
            clients,
            refused,
        };
        CantorSurfaces {
            rev: surfaces_rev(&doc),
            mackie,
            osc,
            midi_inputs,
            midi_outputs,
            midi_problem,
            running: desk.is_some(),
        }
    }

    /// Sets the control surfaces (admins): kept, and on a running desk started, changed or
    /// stopped at once. `400` a setting that can't be taken; `409` when `put.rev` is given and
    /// the setting changed since that read (another admin's change is never undone unseen).
    pub fn set_surfaces(&self, put: &PutCantorSurfaces) -> Result<CantorSurfaces, ApiError> {
        let want = surfaces_doc(put)?;
        let mut stale = false;
        self.update_doc(|d| {
            if put.rev.is_some_and(|r| r != surfaces_rev(&d.surfaces)) {
                stale = true;
                return false;
            }
            if d.surfaces == want {
                return false;
            }
            d.surfaces = want.clone();
            true
        })?;
        if stale {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "The control surfaces were changed elsewhere since they were read: read them again",
            ));
        }
        // Cantor's lock let go first: opening a MIDI port or binding OSC may take a while.
        let desk = lock(&self.inner).desk.clone();
        if let Some(d) = desk {
            self.apply_surfaces(&d, false);
        }
        Ok(self.surfaces())
    }

    /// Starts a new desk's surfaces as set (at the desk's start).
    pub(super) fn start_surfaces(&self, desk: &Desk) {
        self.apply_surfaces(desk, false);
    }

    /// Brings a desk's running surfaces to the setting as saved now: each one changed (or
    /// `again`, the Mackie one opened anew) stopped and started; a failure kept as its problem
    /// (and logged). Nothing for a desk that is stopping (its surfaces were dropped, or are about
    /// to be, under the same lock).
    ///
    /// The setting is read here, under the desk's `surfaces` lock (lock order: a desk's
    /// `surfaces`, then `inner`; nothing waits for `surfaces` while holding `inner`): applies take
    /// turns and each one brings the surfaces to the newest saved setting, so an apply that
    /// started before a change (a read reopening the Mackie surface, a change saved just
    /// before another) can never put back an older OSC allow list or port. Every save is
    /// followed by an apply, so the last one always leaves the newest setting running.
    fn apply_surfaces(&self, desk: &Desk, again: bool) {
        let mut run = lock(&desk.surfaces);
        if desk.stop.load(Ordering::SeqCst) {
            return;
        }
        let doc = lock(&self.inner).doc.surfaces.clone();
        bring(&mut run, desk, &doc, again);
    }
}

/// Brings `run` (a desk's running surfaces, locked) to `doc` ([`Cantor::apply_surfaces`]).
fn bring(run: &mut Running, desk: &Desk, doc: &SurfacesDoc, again: bool) {
    let same_mackie = run.mackie.as_ref().map(|(n, _)| n) == doc.mackie.as_ref();
    if again || !same_mackie || (doc.mackie.is_some() && run.mackie.is_none()) {
        drop(run.mackie.take());
        run.mackie_problem = None;
        if let Some(name) = &doc.mackie {
            match Surface::start(desk.console.clone(), name) {
                Ok(s) => run.mackie = Some((name.clone(), s)),
                Err(e) => {
                    tracing::warn!("Cantor: the Mackie surface \"{name}\" didn't open: {e}");
                    run.mackie_problem = Some(e);
                }
            }
        }
    }
    let same_osc = run.osc.as_ref().map(|(o, _)| o) == doc.osc.as_ref();
    if !same_osc || (doc.osc.is_some() && run.osc.is_none()) {
        drop(run.osc.take());
        run.osc_problem = None;
        if let Some(o) = &doc.osc {
            // Never with an empty allow list (IDN would take any sender): one kept from before
            // the rule stays off until an admin lists an address.
            if o.allow.is_empty() {
                run.osc_problem = Some("OSC is off until at least one address is allowed".into());
                return;
            }
            match Osc::start(desk.console.clone(), o.port, o.allow.clone()) {
                Ok(osc) => run.osc = Some((o.clone(), osc)),
                Err(e) => {
                    tracing::warn!("Cantor: OSC on port {} didn't start: {e}", o.port);
                    run.osc_problem = Some(e);
                }
            }
        }
    }
}

/// The surfaces setting's revision ([`CantorSurfaces::rev`]): a hash of the setting as kept,
/// so it changes with every change and a `PUT` can say which setting it was made on. Under
/// 2^32: exact in JavaScript.
fn surfaces_rev(doc: &SurfacesDoc) -> u32 {
    fnv1a(&serde_json::to_vec(doc).unwrap_or_default())
}

/// FNV-1a, 32 bits (a key, not a secret).
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |h: u32, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
    })
}

/// [`CantorOscCount::refused_key`]: a key of the refused senders' addresses (in any order),
/// which changes when a new address is refused even once IDN's list of 16 is full (the count
/// stays 16), and not when one already there sends again; 0: none.
fn refused_key(refused: &[CantorOscRefused]) -> u32 {
    if refused.is_empty() {
        return 0;
    }
    let mut a: Vec<&str> = refused.iter().map(|r| r.address.as_str()).collect();
    a.sort_unstable();
    fnv1a(a.join(",").as_bytes())
}

/// The senders on a desk's OSC port, counted for Cantor's status; `None` while OSC doesn't
/// listen (IDN's `osc_clients` answers `"port": null` then).
pub(super) fn osc_count(console: &Console) -> Option<CantorOscCount> {
    let v = console.osc_clients();
    if v["port"].is_null() {
        return None;
    }
    let (clients, refused) = osc_people(&v);
    let n = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    Some(CantorOscCount {
        clients: n(clients.len()),
        subscribers: n(clients.iter().filter(|c| c.subscriber).count()),
        refused: n(refused.len()),
        refused_key: refused_key(&refused),
    })
}

/// IDN's `osc_clients` answer (`{"port", "clients": [...], "refused": [...]}`) as Vesper's
/// lists, each the one heard last first; an entry without an address is left out.
fn osc_people(v: &Value) -> (Vec<CantorOscClient>, Vec<CantorOscRefused>) {
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    let ms = |c: &Value, k: &str| {
        c[k].as_u64()
            .or_else(|| c[k].as_f64().map(|f| f.max(0.0) as u64))
            .unwrap_or(0)
    };
    let mut clients: Vec<CantorOscClient> = list("clients")
        .iter()
        .filter_map(|c| {
            Some(CantorOscClient {
                address: c["address"].as_str()?.to_string(),
                port: c["port"]
                    .as_u64()
                    .and_then(|p| u16::try_from(p).ok())
                    .unwrap_or(0),
                first_heard: ms(c, "first_heard"),
                last_heard: ms(c, "last_heard"),
                ago_s: c["ago_s"].as_f64().unwrap_or(0.0).max(0.0),
                messages: ms(c, "messages"),
                last: c["last"]
                    .as_str()
                    .filter(|l| !l.is_empty())
                    .map(str::to_string),
                subscriber: c["subscriber"].as_bool().unwrap_or(false),
                meters: c["meters"].as_bool().unwrap_or(false),
                subscribed_for_s: c["subscribed_for_s"].as_f64(),
                held: c["held"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    clients.sort_by_key(|c| std::cmp::Reverse(c.last_heard));
    let mut refused: Vec<CantorOscRefused> = list("refused")
        .iter()
        .filter_map(|r| {
            Some(CantorOscRefused {
                address: r["address"].as_str()?.to_string(),
                last_heard: ms(r, "last_heard"),
                ago_s: r["ago_s"].as_f64().unwrap_or(0.0).max(0.0),
                messages: ms(r, "messages"),
            })
        })
        .collect();
    refused.sort_by_key(|r| std::cmp::Reverse(r.last_heard));
    (clients, refused)
}

/// Stops a desk's surfaces (before the desk stops: they hold its console).
pub(super) fn stop_surfaces(desk: &Desk) {
    let mut run = lock(&desk.surfaces);
    drop(run.mackie.take());
    drop(run.osc.take());
}

/// The setting from a `PUT`, checked: a port name of 1–100 printable characters, an OSC port
/// from 1024, 1 to [`CANTOR_MAX_OSC_ALLOW`] IP addresses (duplicates dropped).
pub(super) fn surfaces_doc(put: &PutCantorSurfaces) -> Result<SurfacesDoc, ApiError> {
    let mackie = match put.mackie.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(n) if n.chars().count() > MAX_PORT_NAME || n.chars().any(char::is_control) => {
            return Err(ApiError::invalid(
                "mackie",
                format!(
                    "a MIDI port's name: at most {MAX_PORT_NAME} characters, no control characters"
                ),
            ));
        }
        Some(n) => Some(n.to_string()),
    };
    let osc = put.osc.as_ref().map(osc_doc).transpose()?;
    Ok(SurfacesDoc { mackie, osc })
}

fn osc_doc(o: &PutCantorOsc) -> Result<OscDoc, ApiError> {
    if o.port < 1024 {
        return Err(ApiError::invalid(
            "osc.port",
            "the OSC port is 1024 to 65535",
        ));
    }
    if o.allow.iter().all(|a| a.trim().is_empty()) {
        return Err(ApiError::invalid(
            "osc.allow",
            "OSC has no password: list at least one tablet's or computer's address it takes",
        ));
    }
    if o.allow.len() > CANTOR_MAX_OSC_ALLOW {
        return Err(ApiError::invalid(
            "osc.allow",
            format!("at most {CANTOR_MAX_OSC_ALLOW} addresses"),
        ));
    }
    let mut allow: Vec<IpAddr> = Vec::new();
    for a in &o.allow {
        let ip: IpAddr = a.trim().parse().map_err(|_| {
            ApiError::invalid(
                "osc.allow",
                format!(
                    "\"{}\" isn't an IP address (such as 192.168.1.40)",
                    a.trim()
                ),
            )
        })?;
        if ip.is_unspecified() || ip.is_multicast() {
            return Err(ApiError::invalid(
                "osc.allow",
                format!("{ip} isn't one sender's address"),
            ));
        }
        if !allow.contains(&ip) {
            allow.push(ip);
        }
    }
    Ok(OscDoc {
        port: o.port,
        allow,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(mackie: Option<&str>, osc: Option<(u16, &[&str])>) -> PutCantorSurfaces {
        PutCantorSurfaces {
            rev: None,
            mackie: mackie.map(str::to_string),
            osc: osc.map(|(port, allow)| PutCantorOsc {
                port,
                allow: allow.iter().map(|s| s.to_string()).collect(),
            }),
        }
    }

    #[test]
    fn the_osc_list_is_read_from_idns_answer() {
        let v = json!({
            "port": 9000,
            "clients": [
                {"address": "192.168.1.40", "port": 53001, "first_heard": 1000, "last_heard": 5000,
                 "ago_s": 2.5, "messages": 12, "last": "/ch/3/fader", "subscriber": false,
                 "meters": false, "subscribed_for_s": null, "held": false},
                {"address": "192.168.1.41", "port": 9001, "first_heard": 2000, "last_heard": 9000,
                 "ago_s": 0.4, "messages": 300, "last": "/subscribe", "subscriber": true,
                 "meters": true, "subscribed_for_s": 8.0, "held": true},
                {"port": 1}
            ],
            "refused": [
                {"address": "192.168.1.77", "last_heard": 3000, "ago_s": 6.0, "messages": 4},
                {"address": "192.168.1.78", "last_heard": 7000, "ago_s": 2.0, "messages": 1}
            ]
        });
        let (clients, refused) = osc_people(&v);
        assert_eq!(clients.len(), 2, "one without an address left out");
        assert_eq!(
            clients[0].address, "192.168.1.41",
            "the one heard last first"
        );
        assert_eq!(clients[0].port, 9001);
        assert!(clients[0].subscriber && clients[0].meters && clients[0].held);
        assert_eq!(clients[0].subscribed_for_s, Some(8.0));
        assert_eq!(clients[1].last.as_deref(), Some("/ch/3/fader"));
        assert_eq!(clients[1].messages, 12);
        assert_eq!(clients[1].first_heard, 1000);
        assert_eq!(clients[1].subscribed_for_s, None);
        assert_eq!(
            refused
                .iter()
                .map(|r| r.address.as_str())
                .collect::<Vec<_>>(),
            ["192.168.1.78", "192.168.1.77"]
        );
        assert_eq!(refused[1].messages, 4);
        // OSC off: nothing.
        let (c, r) = osc_people(&json!({"port": null, "clients": [], "refused": []}));
        assert!(c.is_empty() && r.is_empty());
    }

    #[test]
    fn the_surfaces_rev_changes_with_the_setting() {
        let doc = |port: u16, allow: &[&str]| SurfacesDoc {
            mackie: Some("X-Touch".into()),
            osc: Some(OscDoc {
                port,
                allow: allow.iter().map(|a| a.parse().unwrap()).collect(),
            }),
        };
        let a = doc(9000, &["192.168.1.40"]);
        assert_eq!(
            surfaces_rev(&a),
            surfaces_rev(&a.clone()),
            "the same setting, the same rev"
        );
        // A revoked address, another port, the Mackie surface off: each another rev.
        let others = [
            doc(9000, &["192.168.1.40", "192.168.1.41"]),
            doc(9001, &["192.168.1.40"]),
            SurfacesDoc {
                mackie: None,
                ..a.clone()
            },
            SurfacesDoc::default(),
        ];
        for o in &others {
            assert_ne!(surfaces_rev(o), surfaces_rev(&a), "{o:?}");
        }
    }

    #[test]
    fn the_refused_key_changes_with_a_new_refused_address_only() {
        let refused = |addrs: &[&str]| -> Vec<CantorOscRefused> {
            addrs
                .iter()
                .map(|a| CantorOscRefused {
                    address: (*a).into(),
                    last_heard: 1000,
                    ago_s: 1.0,
                    messages: 1,
                })
                .collect()
        };
        assert_eq!(refused_key(&[]), 0, "none: 0");
        // IDN's list of 16, full: the count stays 16 when a new address pushes the oldest out,
        // the key doesn't.
        let full: Vec<String> = (1..=16).map(|i| format!("10.0.0.{i}")).collect();
        let full: Vec<&str> = full.iter().map(String::as_str).collect();
        let mut next = full[1..].to_vec();
        next.push("10.0.0.17");
        let key = refused_key(&refused(&full));
        assert_ne!(key, 0);
        assert_ne!(key, refused_key(&refused(&next)), "a new refused address");
        // One already there sending again (heard last now, so listed first): the same key.
        let mut again = full.clone();
        again.rotate_right(1);
        let mut moved = refused(&again);
        moved[0].last_heard = 9000;
        moved[0].messages = 5;
        assert_eq!(refused_key(&moved), key, "the same addresses");
    }

    #[test]
    fn surfaces_are_off_by_default() {
        let d = SurfacesDoc::default();
        assert_eq!(d.mackie, None);
        assert_eq!(d.osc, None);
        // An older settings file without them reads as off.
        let d: SurfacesDoc = serde_json::from_str("{}").unwrap();
        assert_eq!(d, SurfacesDoc::default());
        assert_eq!(serde_json::to_value(&d).unwrap(), json!({}));
    }

    #[test]
    fn a_mackie_port_name_is_checked() {
        assert_eq!(surfaces_doc(&put(None, None)).unwrap().mackie, None);
        assert_eq!(surfaces_doc(&put(Some("  "), None)).unwrap().mackie, None);
        assert_eq!(
            surfaces_doc(&put(Some(" X-Touch "), None))
                .unwrap()
                .mackie
                .as_deref(),
            Some("X-Touch")
        );
        assert!(surfaces_doc(&put(Some("bad\nname"), None)).is_err());
        assert!(surfaces_doc(&put(Some(&"x".repeat(101)), None)).is_err());
    }

    #[test]
    fn osc_takes_a_port_from_1024_and_an_allow_list_of_addresses() {
        let d = surfaces_doc(&put(
            None,
            Some((9000, &["192.168.1.40", " fe80::1 ", "192.168.1.40"])),
        ))
        .unwrap()
        .osc
        .unwrap();
        assert_eq!(d.port, 9000);
        assert_eq!(
            d.allow,
            vec![
                "192.168.1.40".parse::<IpAddr>().unwrap(),
                "fe80::1".parse().unwrap()
            ]
        );
        assert!(surfaces_doc(&put(None, Some((80, &["192.168.1.40"])))).is_err());
        // OSC has no password: never on without an allowed sender.
        let e = surfaces_doc(&put(None, Some((9000, &[])))).unwrap_err();
        assert!(e.message.contains("at least one"), "{}", e.message);
        assert!(surfaces_doc(&put(None, Some((9000, &[" "])))).is_err());
        assert!(surfaces_doc(&put(None, Some((9000, &["tablet.local"])))).is_err());
        assert!(surfaces_doc(&put(None, Some((9000, &["0.0.0.0"])))).is_err());
        assert!(surfaces_doc(&put(None, Some((9000, &["239.1.1.1"])))).is_err());
        let many: Vec<String> = (1..=33).map(|i| format!("10.0.0.{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(surfaces_doc(&put(None, Some((9000, &many)))).is_err());
        // Kept as written in the settings file.
        let v = serde_json::to_value(SurfacesDoc {
            mackie: Some("X-Touch".into()),
            osc: Some(d),
        })
        .unwrap();
        assert_eq!(
            v,
            json!({"mackie": "X-Touch", "osc": {"port": 9000, "allow": ["192.168.1.40", "fe80::1"]}})
        );
    }
}
