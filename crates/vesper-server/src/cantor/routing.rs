//! Cantor's Routing and Config pages, server side: where each desk bus sits in the engine's
//! output patch ([`bus_sources`], for the app to read which buses an output endpoint carries
//! and to patch one onto it), and the audio sources the desk can take with its own receiver
//! and the routes onto it, from the engine's typed routing data ([`Cantor::sources`]:
//! `GET /cantor/sources`, Config's "Sources found on IDN").
//!
//! Routing itself runs through the engine's own commands (`channel {n, source}`, `output
//! {out, source, delay}`, `endpoint_add` / `endpoint` / `endpoint_remove`, `route`), checked
//! by the allow-list in [`super::commands`] (admins).

use super::Cantor;
use super::stream::bus_pair;
use idn_mixer::RoutingView;
use idn_mixer::desk::{AUX, FX, GROUPS, MATRIX, fx_out};
use protocol::{CantorRoute, CantorSource, CantorSources};
use serde_json::Value;
use std::collections::BTreeMap;

/// Each desk bus's sources in the output patch (`bus:J`, left then right), by bus: `main`,
/// `aux:N`, `group:N`, `matrix:N`, `fx:N` (the FX returns), `stream` and `headphones`.
pub fn bus_sources() -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let mut put = |bus: String| {
        if let Some(p) = bus_pair(&bus) {
            out.insert(bus, p.to_vec());
        }
    };
    put("main".into());
    put("stream".into());
    for n in 1..=AUX {
        put(format!("aux:{n}"));
    }
    for n in 1..=GROUPS {
        put(format!("group:{n}"));
    }
    for n in 1..=MATRIX {
        put(format!("matrix:{n}"));
    }
    for n in 1..=FX {
        let first = fx_out(n - 1);
        out.insert(
            format!("fx:{n}"),
            vec![format!("bus:{first}"), format!("bus:{}", first + 1)],
        );
    }
    let (l, r) = super::monitor::monitor_sources();
    out.insert("headphones".into(), vec![l, r]);
    out
}

impl Cantor {
    /// The sources the desk can take and its own receiver (`GET /cantor/sources`), from the
    /// engine's typed routing data (`Console::routing_view()`), each source's device and channel names
    /// added from what this machine's IDN Node last heard from the site. Empty with a
    /// `problem` while the desk doesn't run or without an IDN Node on this machine (the
    /// engine's routing data is an error then).
    pub fn sources(&self, node: Option<&idn_open_protocol::node::Node>) -> CantorSources {
        let mut site = false;
        let mut known = Vec::new();
        if let Some(node) = node {
            let enrollment = node.enrollment();
            site = matches!(
                enrollment.state(),
                idn_open_protocol::trust::TrustState::Enrolled { .. }
            );
            known = enrollment
                .site_transmitters()
                .into_iter()
                .map(|t| {
                    let origin = t.origin.unwrap_or_default();
                    let some = |s: String| (!s.is_empty()).then_some(s);
                    CantorSource {
                        name: t.name,
                        channels: t.channels,
                        machine: t.machine,
                        device: some(origin.device),
                        kind: some(origin.kind),
                        channel_names: origin.channels,
                    }
                })
                .collect();
        }
        let problem = |p: String| CantorSources {
            site,
            problem: Some(p),
            ..Default::default()
        };
        let desk = match self.desk() {
            Ok(d) => d,
            Err(e) => return problem(e.message),
        };
        let routing = desk.console.routing_view();
        let state = desk.console.state();
        drop(desk);
        match routing {
            Ok(r) => sources_of(&r, &published(&state), &known, site),
            Err(e) => problem(format!("no IDN Node runs on this machine ({e})")),
        }
    }
}

/// The names the desk's output endpoints go out as (the state's `endpoints[].source`).
fn published(state: &Value) -> Vec<String> {
    state["endpoints"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e["source"].as_str())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// [`CantorSources`] from the engine's typed routing data (`Console::routing_view()`, IDN's
/// `RoutingView`): the network's sources by their names as given, this machine's transmitters
/// as `machine (name)` (the `tx` forms of a route), leaving out the desk's own transmitter and
/// its endpoints (`published`); the desk's receiver (`desk.receiver`) with its channels and its
/// routes. `known`: the site's transmitters as the Node heard them (device, kind, channel
/// names).
fn sources_of(
    routing: &RoutingView,
    published: &[String],
    known: &[CantorSource],
    site: bool,
) -> CantorSources {
    let receiver = routing.desk.receiver.clone();
    let own_tx = routing.desk.transmitter.as_str();
    let desk_rx = routing
        .audio
        .receivers
        .iter()
        .find(|r| !receiver.is_empty() && r.name == receiver);
    let desk_machine = desk_rx.map_or("", |r| r.machine.as_str());
    // The desk's own outputs: its transmitter (bare, on the desk's machine) and its endpoints
    // (their full names, as the desk publishes them).
    let own = |machine: &str, bare: &str, full: &str| {
        published.iter().any(|p| p == full)
            || (!own_tx.is_empty() && bare == own_tx && machine == desk_machine)
    };
    let enrich = |name: String, channels: Option<u16>, machine: String| {
        let k = known.iter().find(|k| k.name == name);
        CantorSource {
            channels: channels
                .filter(|&c| c > 0)
                .or(k.map(|k| k.channels))
                .unwrap_or(0),
            machine: if machine.is_empty() {
                k.map(|k| k.machine.clone())
                    .or_else(|| name.rsplit_once(" (").map(|(m, _)| m.to_string()))
                    .unwrap_or_default()
            } else {
                machine
            },
            device: k.and_then(|k| k.device.clone()),
            kind: k.and_then(|k| k.kind.clone()),
            channel_names: k.map(|k| k.channel_names.clone()).unwrap_or_default(),
            name,
        }
    };
    let mut sources: Vec<CantorSource> = Vec::new();
    for t in &routing.audio.transmitters {
        if t.name.is_empty() {
            continue;
        }
        let full = if t.machine.is_empty() {
            t.name.clone()
        } else {
            format!("{} ({})", t.machine, t.name)
        };
        // This machine's transmitters (the desk's machine).
        if own(desk_machine, &t.name, &full) {
            continue;
        }
        sources.push(enrich(full, Some(t.channels), t.machine.clone()));
    }
    for n in &routing.network {
        let name = &n.name;
        let (machine, bare) = name
            .rsplit_once(" (")
            .map_or(("", name.as_str()), |(m, b)| (m, b.trim_end_matches(')')));
        if name.is_empty() || sources.iter().any(|s| &s.name == name) || own(machine, bare, name) {
            continue;
        }
        let channels = n.channels.map(|c| c.min(u64::from(u16::MAX)) as u16);
        sources.push(enrich(name.clone(), channels, String::new()));
    }
    sources.sort_by(|a, b| a.machine.cmp(&b.machine).then(a.name.cmp(&b.name)));

    let (inputs, mut routes) = match desk_rx {
        Some(r) => (
            r.channels,
            r.routes
                .iter()
                .filter_map(|x| {
                    let ch = x.ch?;
                    (!x.tx.is_empty()).then(|| CantorRoute {
                        input: ch.saturating_add(1),
                        source: x.tx.clone(),
                        source_channel: x.tx_ch.unwrap_or(0),
                    })
                })
                .collect::<Vec<_>>(),
        ),
        None => (0, Vec::new()),
    };
    routes.sort_by_key(|r| r.input);
    CantorSources {
        site,
        sources,
        receiver,
        inputs,
        routes,
        problem: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bus_has_its_two_patch_sources() {
        let b = bus_sources();
        assert_eq!(b.len(), 2 + AUX + GROUPS + MATRIX + FX + 1, "{b:?}");
        assert_eq!(b["main"], ["bus:0", "bus:1"]);
        for (bus, s) in &b {
            assert_eq!(s.len(), 2, "{bus}");
            assert!(s.iter().all(|x| x.starts_with("bus:")), "{bus}: {s:?}");
        }
        // No two buses share a patch source.
        let mut all: Vec<&String> = b.values().flatten().collect();
        all.sort();
        let n = all.len();
        all.dedup();
        assert_eq!(all.len(), n, "{b:?}");
        let (l, _) = super::super::monitor::monitor_sources();
        assert_eq!(b["headphones"][0], l);
    }

    /// The engine's routing data in IDN's documented shape (synthetic names), as its typed view
    /// reads it.
    fn routing() -> RoutingView {
        serde_json::from_value(serde_json::json!({
            "audio": {
                "transmitters": [
                    {"name": "Cantor", "channels": 2, "labels": [], "machine": "BOOTH", "known": true, "origin": null},
                    {"name": "Cantor Lobby", "channels": 2, "labels": [], "machine": "BOOTH", "known": true, "origin": null},
                    {"name": "Playback", "channels": 2, "labels": [], "machine": "BOOTH", "known": true, "origin": null}
                ],
                "receivers": [
                    {"name": "Monitor", "channels": 2, "labels": [], "app": "x", "rx_kind": "x", "machine": "BOOTH",
                     "latency_ms": null, "routes": [{"ch": 0, "tx": "BOOTH (Cantor)", "tx_ch": 0}]},
                    {"name": "Cantor", "channels": 64, "labels": [], "app": "x", "rx_kind": "x", "machine": "BOOTH",
                     "latency_ms": 2, "routes": [
                        {"ch": 3, "tx": "STAGE (Stage box)", "tx_ch": 1, "state": "ok", "signal": true,
                         "via": "network", "cast": "multicast", "transport": "udp", "lock": null, "cost": null},
                        {"ch": 2, "tx": "STAGE (Stage box)", "tx_ch": 0},
                        {"ch": 9, "tx": ""}
                     ]}
                ]
            },
            "desk": {"receiver": "Cantor", "transmitter": "Cantor"},
            "network": [
                {"name": "STAGE (Stage box)", "channels": 16},
                {"name": "LOFT (Choir mics)", "channels": null},
                {"name": "BOOTH (Cantor)", "channels": 2},
                {"name": "OTHER (Cantor)", "channels": 2}
            ]
        }))
        .expect("IDN's documented routing shape reads as its typed view")
    }

    #[test]
    fn sources_and_the_desks_receiver_come_from_the_routing_data() {
        let known = [CantorSource {
            name: "LOFT (Choir mics)".into(),
            channels: 2,
            machine: "LOFT".into(),
            device: Some("Loft interface".into()),
            kind: Some("sound_card".into()),
            channel_names: vec!["Choir L".into(), "Choir R".into()],
        }];
        let s = sources_of(
            &routing(),
            &["BOOTH (Cantor Lobby)".to_string()],
            &known,
            true,
        );
        assert!(s.site);
        assert_eq!(s.problem, None);
        // The receiver is `desk.receiver`, with its channels.
        assert_eq!(s.receiver, "Cantor");
        assert_eq!(s.inputs, 64);
        // Network names as given; this machine's transmitters as `machine (name)`; the desk's
        // own transmitter and endpoint left out (another machine's desk is a source).
        let names: Vec<&str> = s.sources.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "BOOTH (Playback)",
                "LOFT (Choir mics)",
                "OTHER (Cantor)",
                "STAGE (Stage box)"
            ]
        );
        let loft = &s.sources[1];
        assert_eq!(loft.channels, 2, "null channels: the Node's count");
        assert_eq!(loft.device.as_deref(), Some("Loft interface"));
        assert_eq!(loft.machine, "LOFT");
        assert_eq!(s.sources[3].channels, 16);
        assert_eq!(s.sources[0].machine, "BOOTH");
        // Routes from 0 → desk inputs from 1, by input; an empty `tx` is no route.
        assert_eq!(
            s.routes,
            [
                CantorRoute {
                    input: 3,
                    source: "STAGE (Stage box)".into(),
                    source_channel: 0
                },
                CantorRoute {
                    input: 4,
                    source: "STAGE (Stage box)".into(),
                    source_channel: 1
                },
            ]
        );
    }

    #[test]
    fn routing_data_without_the_desk_gives_no_receiver() {
        let s = sources_of(&RoutingView::default(), &[], &[], false);
        assert_eq!(s.receiver, "");
        assert_eq!(s.inputs, 0);
        assert!(s.routes.is_empty() && s.sources.is_empty());
    }
}
