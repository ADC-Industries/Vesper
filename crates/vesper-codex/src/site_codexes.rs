//! Several Codexes in one site (owner, 2026-12-05): every Vesper server keeps its own Codex,
//! and each box of a site is set, one by one in Vesper Site Manager ▸ Devices, to show any Codex of the site:
//! the site server's (the default for a newly joined box), its own (role `host`, its own Codex
//! awake and offered to the site), or the own Codex of another box (`other`). A box showing
//! another's copies one collection of it, as a show box ([`super::mirror`]). There is no main
//! Codex: each Oriel picks the one its library works on.
//!
//! **The site's Codexes** ([`list`], `GET /api/v1/codex/site`): the site server's Codex, plus
//! the Codex of every box showing its own that said hello to the site's Codex in the last
//! [`super::link::LISTED_FOR`] (its [`super::link::HelloRequest::own`]: server ID, name, Codex
//! ID, REST addresses), plus any a box is set to show that is away now. A box asks the site's
//! server over its link ([`super::link::SITE_CODEXES`]); outside a site a server lists only
//! its own.
//!
//! **Serving a box's own Codex**: a box showing its own serves it to the boxes that show it on
//! its own channel in the site (the mirror's: [`super::link::Link::serve_on_box`]): the
//! documents, writes, searches and its media library, and pushes of its changes. Its settings
//! backups, restores, presence and the site's list stay with the site's server.
//!
//! **The boxes' choice** is kept on the site's server (`codex/box-codex.json`, by the box's
//! IDN fingerprint in the site: the Codex's server ID, fingerprint and name), sent to each box
//! in [`super::link::Hello::follow`] and [`super::link::Hello::follow_codex`] and kept by the
//! box in `machine/codex.json` (`follow`, `followCodex`), so a laptop away from the site keeps
//! showing its own Codex. Setting it tells the box at once ([`super::link::FOLLOW_CHANGED`]).

use crate::Shared;
use model::{CodexFollow, CodexLink};
use protocol::{ApiError, BoxCodex, ErrorCode, SiteCodex, SiteCodexes, SiteServer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// `codex/box-codex.json` on the site's server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxSettings {
    /// The Codex each box shows, by the box's fingerprint (a box not listed: the site
    /// server's).
    #[serde(default)]
    pub boxes: BTreeMap<String, ShownCodex>,
}

/// A Codex a box is set to show: its own (`fingerprint` the box's) or another box's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownCodex {
    /// The server ID of the box holding it.
    pub server_id: String,
    /// That box's fingerprint in the site.
    pub fingerprint: String,
    /// Its name, as last seen (listed while it is away).
    #[serde(default)]
    pub name: String,
}

/// Where the boxes' choices are kept.
pub fn settings_path(sh: &Shared) -> PathBuf {
    sh.codex().layout.codex().join("box-codex.json")
}

/// The boxes' choices (none: every box shows the site server's Codex).
pub fn load(sh: &Shared) -> BoxSettings {
    std::fs::read(settings_path(sh))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// What `shown`, set for the box `fingerprint`, is to it.
fn follow_for(fingerprint: &str, shown: Option<&ShownCodex>) -> (CodexFollow, Option<CodexLink>) {
    match shown {
        None => (CodexFollow::Site, None),
        Some(c) if c.fingerprint == fingerprint => (CodexFollow::Own, None),
        Some(c) => (
            CodexFollow::Other,
            Some(CodexLink {
                server_id: c.server_id.clone(),
                fingerprint: c.fingerprint.clone(),
            }),
        ),
    }
}

/// The Codex the box `fingerprint` is to show (with `other`: whose).
pub fn follow_of(sh: &Shared, fingerprint: &str) -> (CodexFollow, Option<CodexLink>) {
    follow_for(fingerprint, load(sh).boxes.get(fingerprint))
}

/// This server is the site's server (it runs the Site Manager and serves its Codex).
pub fn is_site_server(sh: &Shared) -> bool {
    sh.site().handle().is_some()
}

/// This server is a box of a site showing its own Codex (it serves it to the boxes that show
/// it).
pub fn serves_own(sh: &Shared) -> bool {
    !is_site_server(sh)
        && sh.site().has_member()
        && sh.codex().config.role == model::CodexRole::Host
        && sh.codex().config.follow.is_own()
}

/// Sets the Codex the box `fingerprint` shows to the one of the server `codex` (on the site's
/// server) and tells the box.
pub fn set(sh: &Shared, fingerprint: &str, codex: &str) -> Result<(), ApiError> {
    if !is_site_server(sh) {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the boxes' Codex is set on the site's server",
        ));
    }
    let seen = sh.codex_link().seen_boxes();
    let known = seen.iter().any(|(f, _)| f == fingerprint);
    let listed = sh.site().handle().is_some_and(|h| {
        h.authority()
            .devices()
            .iter()
            .any(|d| d.fingerprint == fingerprint && !d.revoked)
    });
    if !known && !listed {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            format!("no Vesper box {fingerprint} in the site"),
        ));
    }
    let mut s = load(sh);
    let site_id = sh.auth().identity().id.to_string();
    let own_id = |f: &str| {
        seen.iter()
            .find(|(x, _)| x == f)
            .and_then(|(_, b)| b.own.as_ref())
            .map(|o| o.server_id.clone())
    };
    let shown = if codex == site_id {
        None
    } else if own_id(fingerprint).as_deref() == Some(codex) {
        Some(ShownCodex {
            server_id: codex.to_string(),
            fingerprint: fingerprint.to_string(),
            name: seen
                .iter()
                .find(|(x, _)| x == fingerprint)
                .map(|(_, b)| match &b.own {
                    Some(o) if !o.name.is_empty() => o.name.clone(),
                    _ => b.name.clone(),
                })
                .unwrap_or_default(),
        })
    } else {
        // Another box's Codex: one listed now (a box showing its own), or the one already
        // set (away now).
        let offered = seen.iter().find_map(|(f, b)| {
            let own = b.own.as_ref()?;
            (f != fingerprint && own.server_id == codex && b.shows.as_deref() == Some(codex)).then(
                || ShownCodex {
                    server_id: codex.to_string(),
                    fingerprint: f.clone(),
                    name: if own.name.is_empty() {
                        b.name.clone()
                    } else {
                        own.name.clone()
                    },
                },
            )
        });
        let kept = s
            .boxes
            .get(fingerprint)
            .filter(|c| c.server_id == codex && c.fingerprint != fingerprint)
            .cloned();
        match offered.or(kept) {
            Some(c) => Some(c),
            None => {
                return Err(ApiError::invalid(
                    "codex",
                    format!("no Codex of the server {codex} in the site"),
                ));
            }
        }
    };
    match shown {
        None => s.boxes.remove(fingerprint),
        Some(c) => s.boxes.insert(fingerprint.to_string(), c),
    };
    let b = serde_json::to_vec_pretty(&s)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
    crate::store::write_atomic(&settings_path(sh), &b)
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?;
    sh.codex_link().follow_changed(fingerprint);
    Ok(())
}

/// Sets the box `fingerprint` to show its own Codex, or the site server's (on the site's
/// server).
pub fn set_own(sh: &Shared, fingerprint: &str, own: bool) -> Result<(), ApiError> {
    if !own {
        return set(sh, fingerprint, &sh.auth().identity().id.to_string());
    }
    let seen = sh.codex_link().seen_boxes();
    let id = (seen.iter().find(|(f, _)| f == fingerprint))
        .and_then(|(_, b)| b.own.as_ref())
        .map(|o| o.server_id.clone())
        .or_else(|| known(sh).0.get(fingerprint).map(|s| s.server_id.clone()));
    let Some(id) = id else {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "the site's server hasn't heard of that server's own library yet: try again in a minute",
        ));
    };
    set(sh, fingerprint, &id)
}

/// The box `fingerprint` is a Vesper server that said hello to this one, now or before.
pub fn is_vesper(sh: &Shared, fingerprint: &str) -> bool {
    (sh.codex_link().seen_boxes().iter()).any(|(f, _)| f == fingerprint)
        || known(sh).0.contains_key(fingerprint)
}

/// The site's Vesper boxes and the Codex each shows (on the site's server).
pub fn boxes(sh: &Shared) -> Vec<BoxCodex> {
    if !is_site_server(sh) {
        return Vec::new();
    }
    let settings = load(sh);
    let site_id = sh.auth().identity().id.to_string();
    sh.codex_link()
        .seen_boxes()
        .into_iter()
        .map(|(fingerprint, b)| BoxCodex {
            codex: settings
                .boxes
                .get(&fingerprint)
                .map(|c| c.server_id.clone())
                .unwrap_or_else(|| site_id.clone()),
            server_id: b
                .own
                .as_ref()
                .map(|o| o.server_id.clone())
                .unwrap_or_default(),
            fingerprint,
            name: b.name,
            shows: b.shows,
            online: b.at.elapsed() < super::link::MIRROR_TTL,
            last_seen: crate::auth::rfc3339(b.seen, true),
        })
        .collect()
}

/// Base URLs of this server's REST API it knows of itself: its listening address when it
/// isn't a wildcard, else its network interfaces' addresses with its port.
pub fn own_addresses(sh: &Shared) -> Vec<String> {
    let Some(addr) = sh.codex_link().listening() else {
        return Vec::new();
    };
    if !addr.ip().is_unspecified() {
        return vec![base_url(addr.ip(), addr.port())];
    }
    sh.lan_addresses()
        .into_iter()
        // (A wildcard of either family takes IPv4 connections on the usual dual-stack set-up;
        // IPv6 addresses only for an IPv6 wildcard.)
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .filter(|ip| ip.is_ipv4() || addr.is_ipv6())
        .map(|ip| base_url(ip, addr.port()))
        .collect()
}

fn base_url(ip: std::net::IpAddr, port: u16) -> String {
    match ip {
        std::net::IpAddr::V6(v6) => format!("http://[{v6}]:{port}"),
        std::net::IpAddr::V4(v4) => format!("http://{v4}:{port}"),
    }
}

/// This server's own Codex as an entry of the list.
pub fn own_entry(sh: &Shared) -> SiteCodex {
    let identity = sh.auth().identity();
    SiteCodex {
        server_id: identity.id.to_string(),
        name: identity.name,
        codex_id: Some(sh.codex().info.id),
        addresses: own_addresses(sh),
        site_server: is_site_server(sh),
        this_server: true,
        online: true,
        last_seen: None,
    }
}

/// This box's own Codex as it offers it to the site ([`super::link::HelloRequest::own`]).
pub fn own_offer(sh: &Shared) -> super::link::OwnCodex {
    let identity = sh.auth().identity();
    super::link::OwnCodex {
        server_id: identity.id.to_string(),
        name: identity.name,
        codex_id: sh.codex().info.id,
        addresses: own_addresses(sh),
    }
}

/// This server in the list of the site's.
fn own_server(sh: &Shared, own: &SiteCodex) -> SiteServer {
    let config = &sh.codex().config;
    SiteServer {
        server_id: own.server_id.clone(),
        name: own.name.clone(),
        shows: (config.role == model::CodexRole::Host).then(|| own.server_id.clone()),
    }
}

/// `codex/site-servers.json` on the site's server: the Vesper servers that ever said hello to
/// its Codex, by fingerprint, so one that is switched off is still known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct KnownServers(BTreeMap<String, KnownServer>);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnownServer {
    server_id: String,
    name: String,
}

fn known_path(sh: &Shared) -> PathBuf {
    sh.codex().layout.codex().join("site-servers.json")
}

fn known(sh: &Shared) -> KnownServers {
    std::fs::read(known_path(sh))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The box `fingerprint` said hello, its own Codex `own` new or changed: noted.
pub fn remember(sh: &Shared, fingerprint: &str, own: &super::link::OwnCodex) {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = crate::lock(&WRITING);
    let mut k = known(sh);
    let now = KnownServer {
        server_id: own.server_id.clone(),
        name: own.name.clone(),
    };
    if now.server_id.is_empty() || k.0.get(fingerprint) == Some(&now) {
        return;
    }
    // (A server reinstalled as itself joins with a new fingerprint.)
    k.0.retain(|_, s| s.server_id != now.server_id);
    k.0.insert(fingerprint.to_string(), now);
    let saved = serde_json::to_vec_pretty(&k)
        .map_err(anyhow::Error::from)
        .and_then(|b| crate::store::write_atomic(&known_path(sh), &b));
    if let Err(e) = saved {
        tracing::warn!("Codex: noting the site's servers: {e:#}");
    }
}

/// The site's Vesper servers, as its server knows them: `own` (its own), then the machines of
/// the site that said hello, by name.
fn servers(sh: &Shared, own: &SiteCodex) -> Vec<SiteServer> {
    let in_site: std::collections::HashSet<String> = sh
        .site()
        .handle()
        .map(|h| {
            h.authority()
                .devices()
                .iter()
                .filter(|d| !d.revoked)
                .map(|d| d.fingerprint.clone())
                .collect()
        })
        .unwrap_or_default();
    let seen = sh.codex_link().seen_boxes();
    let mut out: Vec<SiteServer> = known(sh)
        .0
        .into_iter()
        .filter(|(f, s)| in_site.contains(f) && s.server_id != own.server_id)
        .map(|(f, s)| SiteServer {
            shows: seen
                .iter()
                .find(|(x, _)| *x == f)
                .and_then(|(_, b)| b.shows.clone()),
            server_id: s.server_id,
            name: s.name,
        })
        .collect();
    out.sort_by_key(|s| (s.name.to_lowercase(), s.server_id.clone()));
    out.insert(0, own_server(sh, own));
    out
}

/// The site's Codexes as the site's server knows them (its own first, then the boxes showing
/// theirs, by name, then those a box is set to show that are away).
pub fn of_site(sh: &Shared) -> SiteCodexes {
    let mut codexes = vec![own_entry(sh)];
    for (_, b) in sh.codex_link().seen_boxes() {
        let Some(own) = b
            .own
            .filter(|o| b.shows.as_deref() == Some(o.server_id.as_str()))
        else {
            continue;
        };
        if codexes.iter().any(|c| c.server_id == own.server_id) {
            continue;
        }
        codexes.push(SiteCodex {
            server_id: own.server_id,
            name: if own.name.is_empty() {
                b.name
            } else {
                own.name
            },
            codex_id: Some(own.codex_id),
            addresses: own.addresses,
            site_server: false,
            this_server: false,
            online: b.at.elapsed() < super::link::MIRROR_TTL,
            last_seen: Some(crate::auth::rfc3339(b.seen, true)),
        });
    }
    // (A Codex a box is set to show whose box isn't heard from now: away.)
    let seen = sh.codex_link().seen_boxes();
    for c in load(sh).boxes.into_values() {
        let heard = seen
            .iter()
            .any(|(f, b)| *f == c.fingerprint && b.at.elapsed() < super::link::MIRROR_TTL);
        if heard || codexes.iter().any(|x| x.server_id == c.server_id) {
            continue;
        }
        codexes.push(SiteCodex {
            server_id: c.server_id,
            name: c.name,
            codex_id: None,
            addresses: Vec::new(),
            site_server: false,
            this_server: false,
            online: false,
            last_seen: None,
        });
    }
    let shown = Some(codexes[0].server_id.clone());
    SiteCodexes {
        servers: servers(sh, &codexes[0]),
        codexes,
        shown,
        problem: None,
    }
}

/// `GET /codex/site` (blocking: a box asks the site's server over its link).
pub fn list(sh: &Shared) -> SiteCodexes {
    if is_site_server(sh) {
        return of_site(sh);
    }
    let own = own_entry(sh);
    if !sh.site().has_member() {
        return SiteCodexes {
            shown: Some(own.server_id.clone()),
            servers: vec![own_server(sh, &own)],
            codexes: vec![own],
            problem: None,
        };
    }
    let showing_own = sh.codex().config.role == model::CodexRole::Host;
    let mut out = match sh.mirror().site_codexes() {
        Ok(s) => s,
        Err(e) => SiteCodexes {
            codexes: Vec::new(),
            shown: None,
            servers: Vec::new(),
            problem: Some(e.message),
        },
    };
    for c in &mut out.codexes {
        c.this_server = c.server_id == own.server_id;
    }
    if !out.servers.iter().any(|s| s.server_id == own.server_id) {
        out.servers.push(own_server(sh, &own));
    }
    let site_server = out
        .codexes
        .iter()
        .find(|c| c.site_server)
        .map(|c| c.server_id.clone());
    if showing_own {
        match out
            .codexes
            .iter_mut()
            .find(|c| c.server_id == own.server_id)
        {
            // (Its own addresses and Codex as it knows them now.)
            Some(c) => {
                *c = SiteCodex {
                    online: true,
                    last_seen: None,
                    ..own.clone()
                }
            }
            None => out.codexes.push(own.clone()),
        }
        out.shown = Some(own.server_id);
    } else {
        let config = sh.codex().config.clone();
        let other = config
            .follow_codex
            .filter(|_| config.follow == CodexFollow::Other)
            .map(|c| c.server_id);
        out.shown = other
            .or(site_server)
            .or_else(|| sh.mirror().status(sh).and_then(|s| s.server_id));
    }
    out
}
