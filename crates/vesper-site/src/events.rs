//! The site's typed events: the Site Manager's own
//! ([`idn_site_manager::host::Handle::events_wait`]), as the
//! protocol's [`SiteEvent`]s, and which parts of the state each one changes ([`SitePart`],
//! for `siteChanged`).
//!
//! Names are Vesper's own ([`SiteEventName`]: `join_requested`, `device_revoked`,
//! `join_code_wrong`, `key_requested`, `device_left`, …); any other event of the Site
//! Manager's, and the machines' own, such as `two_sites`, pass through under IDN's name. Some come from this server, for what it does itself:
//! `join_code_issued` and `join_code_cancelled` (a code issued or taken back through this API),
//! and `key_requested` / `key_request_cancelled` for pairings waiting at this server.
//! A relayed `key_requested` says in `detail.codeOk` whether the client typed the pairing
//! code the site gave its relay (checked by the Site Manager): such a pairing is approved at
//! once ([`super::pairing`]).

use idn_site_manager::host::{SiteEvent as Idn, SiteEventEntry};
use protocol::{SiteEvent, SiteEventLevel, SiteEventName, SitePart};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// One event of the Site Manager's: when (Unix seconds), its level, its text for people and
/// what it is.
#[derive(Clone, Debug)]
pub struct Entry {
    pub at: u64,
    pub level: String,
    pub text: String,
    pub event: Idn,
}

impl From<SiteEventEntry> for Entry {
    fn from(e: SiteEventEntry) -> Self {
        Entry {
            at: e.at,
            level: e.level,
            text: e.text,
            event: e.event,
        }
    }
}

/// Unix seconds now.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// RFC 3339 of Unix seconds.
pub fn rfc3339(secs: u64) -> String {
    crate::auth::rfc3339(
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs),
        true,
    )
}

/// An event of this server's own, now.
pub fn ours(name: SiteEventName, text: String) -> SiteEvent {
    SiteEvent {
        name: name_str(name).to_string(),
        level: SiteEventLevel::Info,
        text,
        at: rfc3339(unix_now()),
        fingerprint: None,
        machine: None,
        address: None,
        request_id: None,
        code_id: None,
        tries_left: None,
        detail: json!({}),
    }
}

/// An event name as sent.
pub fn name_str(n: SiteEventName) -> &'static str {
    match n {
        SiteEventName::JoinRequested => "join_requested",
        SiteEventName::JoinCancelled => "join_cancelled",
        SiteEventName::DeviceJoined => "device_joined",
        SiteEventName::DeviceOnline => "device_online",
        SiteEventName::DeviceOffline => "device_offline",
        SiteEventName::JoinDenied => "join_denied",
        SiteEventName::JoinRefused => "join_refused",
        SiteEventName::JoinWithdrawn => "join_withdrawn",
        SiteEventName::JoinFailed => "join_failed",
        SiteEventName::DeviceRevoked => "device_revoked",
        SiteEventName::JoinCodeIssued => "join_code_issued",
        SiteEventName::JoinCodeUsed => "join_code_used",
        SiteEventName::JoinCodeWrong => "join_code_wrong",
        SiteEventName::JoinCodeBurned => "join_code_burned",
        SiteEventName::JoinCodeExpired => "join_code_expired",
        SiteEventName::JoinCodeCancelled => "join_code_cancelled",
        SiteEventName::AlreadyInSite => "already_in_site",
        SiteEventName::SiteManagerUnreachable => "site_manager_unreachable",
        SiteEventName::SiteRevoked => "site_revoked",
        SiteEventName::TwoSites => "two_sites",
        SiteEventName::KeyRequested => "key_requested",
        SiteEventName::KeyRequestCancelled => "key_request_cancelled",
        SiteEventName::DeviceLeft => "device_left",
        SiteEventName::JoinWaiting => "join_waiting",
        SiteEventName::JoinWaitingEnded => "join_waiting_ended",
        SiteEventName::AlertAcknowledged => "alert_acknowledged",
        SiteEventName::AlertAcknowledgeUndone => "alert_acknowledge_undone",
    }
}

pub fn level(s: &str) -> SiteEventLevel {
    match s {
        "error" => SiteEventLevel::Error,
        "warning" => SiteEventLevel::Warning,
        "ok" => SiteEventLevel::Ok,
        _ => SiteEventLevel::Info,
    }
}

/// A relayed pairing typed with the right code (its IDN id), to approve at once.
pub fn coded_key_request(entry: &Entry) -> Option<u64> {
    match &entry.event {
        Idn::KeyRequested {
            id, code_ok: true, ..
        } => Some(*id),
        _ => None,
    }
}

/// A Site Manager event as the protocol's, and the parts of the state it changes.
pub fn convert(entry: &Entry) -> (SiteEvent, BTreeSet<SitePart>) {
    use SiteEventName as N;
    use SitePart as P;
    // Every field the event carries, as the detail (the tag left out).
    let mut detail = serde_json::to_value(&entry.event).unwrap_or_else(|_| json!({}));
    let tag = detail
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(o) = detail.as_object_mut() {
        o.remove("event");
    }
    let mut e = SiteEvent {
        name: String::new(),
        level: level(&entry.level),
        text: entry.text.clone(),
        at: rfc3339(entry.at),
        fingerprint: None,
        machine: None,
        address: None,
        request_id: None,
        code_id: None,
        tries_left: None,
        detail: json!({}),
    };
    let machine = |e: &mut SiteEvent, fp: &str, name: &str| {
        e.fingerprint = (!fp.is_empty()).then(|| fp.to_string());
        e.machine = (!name.is_empty()).then(|| name.to_string());
    };
    let (name, parts): (String, &[SitePart]) = match &entry.event {
        Idn::JoinRequested {
            id,
            name,
            kind,
            fingerprint,
            address,
            by_code,
            ..
        } => {
            machine(&mut e, fingerprint, name);
            e.request_id = Some(*id);
            e.address = address.clone();
            detail = json!({"kind": kind, "byCode": by_code});
            (name_str(N::JoinRequested).into(), &[P::JoinRequests])
        }
        Idn::JoinCancelled { id } => {
            e.request_id = Some(*id);
            (name_str(N::JoinCancelled).into(), &[P::JoinRequests])
        }
        Idn::DeviceJoined {
            fingerprint,
            name,
            kind,
            method,
        } => {
            machine(&mut e, fingerprint, name);
            detail = json!({"kind": kind, "method": method});
            (
                name_str(N::DeviceJoined).into(),
                &[P::Devices, P::JoinRequests],
            )
        }
        // Approved, but the site couldn't keep it (its disk): not in the site; it may ask again.
        Idn::JoinFailed {
            id,
            fingerprint,
            name,
            reason,
        } => {
            machine(&mut e, fingerprint, name);
            e.request_id = Some(*id);
            detail = json!({"reason": reason});
            (
                name_str(N::JoinFailed).into(),
                &[P::JoinRequests, P::Devices],
            )
        }
        Idn::JoinDenied { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (name_str(N::JoinDenied).into(), &[P::JoinRequests])
        }
        Idn::JoinRefused { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (name_str(N::JoinRefused).into(), &[P::JoinRequests])
        }
        Idn::JoinWithdrawn { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (
                name_str(N::JoinWithdrawn).into(),
                &[P::JoinRequests, P::Devices],
            )
        }
        Idn::DeviceRemoved { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (name_str(N::DeviceRevoked).into(), &[P::Devices])
        }
        Idn::DeviceOnline { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (name_str(N::DeviceOnline).into(), &[P::Devices])
        }
        Idn::DeviceOffline { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (name_str(N::DeviceOffline).into(), &[P::Devices])
        }
        Idn::CodeUsed {
            id,
            fingerprint,
            name,
        } => {
            machine(&mut e, fingerprint, name);
            e.code_id = Some(*id);
            (name_str(N::JoinCodeUsed).into(), &[P::JoinCodes])
        }
        Idn::CodeExpired { id } => {
            e.code_id = Some(*id);
            (name_str(N::JoinCodeExpired).into(), &[P::JoinCodes])
        }
        Idn::CodeBurned { id, replaced } => {
            e.code_id = Some(*id);
            detail = json!({"replaced": replaced});
            (name_str(N::JoinCodeBurned).into(), &[P::JoinCodes])
        }
        Idn::CodeWrong {
            name,
            address,
            tries_left,
        } => {
            machine(&mut e, "", name);
            e.address = address.clone();
            e.tries_left = Some(*tries_left);
            (name_str(N::JoinCodeWrong).into(), &[P::JoinCodes])
        }
        Idn::KeyRequested {
            id,
            code_ok,
            client,
            via,
            via_fingerprint,
            ..
        } => {
            machine(&mut e, via_fingerprint, via);
            detail = json!({"pairing": format!("k{id}"), "client": client, "relayed": true,
                "codeOk": code_ok});
            (name_str(N::KeyRequested).into(), &[P::Pairings])
        }
        Idn::KeyRequestCancelled { id } => {
            detail = json!({"pairing": format!("k{id}")});
            (name_str(N::KeyRequestCancelled).into(), &[P::Pairings])
        }
        Idn::DeviceLeft { fingerprint, name } => {
            machine(&mut e, fingerprint, name);
            (name_str(N::DeviceLeft).into(), &[P::Devices])
        }
        // A machine asking to join with a token of the kind that waits (Vesper's off-site
        // joins, [`crate::pairing`]): never its tags, the token's id only.
        Idn::JoinWaiting {
            token,
            fingerprint,
            name,
            ..
        } => {
            machine(&mut e, fingerprint, name);
            detail = json!({"token": token});
            (
                name_str(N::JoinWaiting).into(),
                &[P::Pairings, P::JoinCodes],
            )
        }
        Idn::JoinWaitingEnded {
            token,
            fingerprint,
            name,
            admitted,
        } => {
            machine(&mut e, fingerprint, name);
            detail = json!({"token": token, "admitted": admitted});
            (
                name_str(N::JoinWaitingEnded).into(),
                &[P::Pairings, P::JoinCodes, P::Devices],
            )
        }
        Idn::Other { name, fields } => {
            let s = |k: &str| fields.get(k).and_then(Value::as_str).unwrap_or("");
            machine(&mut e, s("fingerprint"), s("machine"));
            e.address = fields
                .get("address")
                .and_then(Value::as_str)
                .map(str::to_owned);
            detail = fields.clone();
            // The cloud backup's own (`cloud_backup_failed`, `cloud_backup_overdue`, the
            // read-back check's `cloud_backup_verified` / `…_verify_failed`), and the
            // scheduled site backup's `site_backup_failed` (the cloud copy's `site` job copies
            // those backups): its page is read again.
            let parts: &[SitePart] =
                if name.starts_with("cloud_backup") || name == "site_backup_failed" {
                    &[P::CloudBackup]
                } else if name.starts_with("storage_location_") {
                    // A location stopped working, or works again (`over`): what uses it with it.
                    &[P::Storage, P::CloudBackup]
                } else if name.starts_with("site_link_") || e.fingerprint.is_some() {
                    // `site_link_slow` / `site_link_tested` (a link's speed): the devices.
                    &[P::Devices]
                } else {
                    &[]
                };
            (name.clone(), parts)
        }
        // A kind of event newer than this server: its name and fields as they come.
        _ => (tag, &[]),
    };
    e.name = name;
    e.detail = detail;
    (e, parts.iter().copied().collect())
}

/// What a client that isn't a site admin gets in place of the cloud backup's own error texts
/// (a job's `last_error`, `cloud_backup_failed`'s `error`: rclone's words, which aren't proven
/// free of secrets). The fact of the failure stays.
pub const CLOUD_ERROR_ADMINS_ONLY: &str = "see the cloud backup's error as an admin";

/// Event `e` as a client that isn't a site admin gets it: a cloud backup event's error texts
/// (`error`, `last_error`, `lastError`, at any depth of its detail) replaced by
/// [`CLOUD_ERROR_ADMINS_ONLY`], and its text, which may quote them, by a plain one. Any other
/// event as it is.
pub fn for_non_admins(e: &SiteEvent) -> SiteEvent {
    let mut e = e.clone();
    if !e.name.starts_with("cloud_backup") && !e.name.starts_with("storage_location_") {
        return e;
    }
    let masked = mask_errors(&mut e.detail);
    let what = match e.name.as_str() {
        "cloud_backup_failed" => Some("A cloud backup copy failed"),
        "storage_location_failed" if e.detail["over"] == true => {
            e.text = "A storage location works again".into();
            return e;
        }
        "storage_location_failed" => Some("A storage location doesn't work"),
        "cloud_backup_verify_failed" => Some("A cloud backup read-back check failed"),
        _ if masked => Some("A cloud backup problem"),
        _ => None,
    };
    if let Some(what) = what {
        let on = e
            .machine
            .as_deref()
            .map(|m| format!(" on {m}"))
            .unwrap_or_default();
        e.text = format!("{what}{on}: {CLOUD_ERROR_ADMINS_ONLY}");
    }
    e
}

/// Replaces every non-empty error text in `v` (keys `error`, `last_error`, `lastError`, at any
/// depth) by [`CLOUD_ERROR_ADMINS_ONLY`]. Whether there was one.
fn mask_errors(v: &mut Value) -> bool {
    let mut any = false;
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                let error_key = matches!(k.as_str(), "error" | "last_error" | "lastError");
                match x {
                    Value::String(t) if error_key => {
                        if !t.trim().is_empty() {
                            *t = CLOUD_ERROR_ADMINS_ONLY.to_string();
                            any = true;
                        }
                    }
                    _ => any |= mask_errors(x),
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                any |= mask_errors(x);
            }
        }
        _ => {}
    }
    any
}

/// The join code an event ends (used, expired, burned).
pub fn code_ended(entry: &Entry) -> Option<u64> {
    match entry.event {
        Idn::CodeUsed { id, .. } | Idn::CodeExpired { id } | Idn::CodeBurned { id, .. } => Some(id),
        _ => None,
    }
}

/// A machine asking to join with a token of the kind that waits: the token's id, the
/// machine's fingerprint, its name and the token's tags.
pub fn join_waiting(
    entry: &Entry,
) -> Option<(
    &str,
    &str,
    &str,
    &std::collections::BTreeMap<String, String>,
)> {
    match &entry.event {
        Idn::JoinWaiting {
            token,
            fingerprint,
            name,
            tags,
        } => Some((token.as_str(), fingerprint.as_str(), name.as_str(), tags)),
        _ => None,
    }
}

/// The token of a waiting join that ended (admitted or refused).
pub fn join_waiting_ended(entry: &Entry) -> Option<&str> {
    match &entry.event {
        Idn::JoinWaitingEnded { token, .. } => Some(token.as_str()),
        _ => None,
    }
}

/// A machine joined the site (approved, by code or by the passphrase).
pub fn joined(entry: &Entry) -> bool {
    matches!(entry.event, Idn::DeviceJoined { .. })
}

/// The device an event saw connected to the site (joined, came online, went offline): its
/// last-seen time is now. A device that joined and left again before any online event still
/// gets one.
pub fn seen(entry: &Entry) -> Option<&str> {
    match &entry.event {
        Idn::DeviceJoined { fingerprint, .. } => Some(fingerprint),
        _ => online(entry).map(|(fp, _)| fp),
    }
}

/// The device an event says came online (`Some(true)`) or went offline (`Some(false)`).
pub fn online(entry: &Entry) -> Option<(&str, bool)> {
    match &entry.event {
        Idn::DeviceOnline { fingerprint, .. } => Some((fingerprint, true)),
        Idn::DeviceOffline { fingerprint, .. } => Some((fingerprint, false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_backup_error_texts_go_to_admins_only() {
        let failed = SiteEvent {
            name: "cloud_backup_failed".into(),
            level: SiteEventLevel::Error,
            text: "Lobby PC: rclone copy: secret-ish words from the remote".into(),
            machine: Some("Lobby PC".into()),
            detail: json!({"job": "library", "error": "rclone copy: secret-ish words from the remote",
                           "retry_at": 100}),
            ..ours(SiteEventName::KeyRequested, String::new())
        };
        let seen = for_non_admins(&failed);
        assert!(!seen.text.contains("secret-ish"), "{}", seen.text);
        assert!(
            !seen.detail.to_string().contains("secret-ish"),
            "{}",
            seen.detail
        );
        assert_eq!(
            seen.text,
            "A cloud backup copy failed on Lobby PC: see the cloud backup's error as an admin"
        );
        assert_eq!(seen.detail["error"], CLOUD_ERROR_ADMINS_ONLY);
        assert_eq!(seen.detail["job"], "library", "the rest stays");
        assert_eq!(seen.name, "cloud_backup_failed", "the fact of it stays");

        // A storage location's outage: the same.
        let outage = SiteEvent {
            name: "storage_location_failed".into(),
            text: "Offsite: secret-ish words from the remote".into(),
            detail: json!({"name": "Offsite", "error": "secret-ish words from the remote"}),
            ..ours(SiteEventName::KeyRequested, String::new())
        };
        let seen = for_non_admins(&outage);
        assert!(!serde_json::to_string(&seen).unwrap().contains("secret-ish"));
        assert_eq!(seen.detail["name"], "Offsite");

        // The read-back check's: nested errors too; an empty or absent one stays as it is.
        let verify = SiteEvent {
            name: "cloud_backup_verified".into(),
            text: "checked".into(),
            detail: json!({"error": null, "folders": [{"folder": "media", "error": "rclone check: remote words"},
                                                      {"folder": "shows", "error": ""}]}),
            ..ours(SiteEventName::KeyRequested, String::new())
        };
        let seen = for_non_admins(&verify);
        assert!(
            !seen.detail.to_string().contains("remote words"),
            "{}",
            seen.detail
        );
        assert_eq!(seen.detail["folders"][0]["error"], CLOUD_ERROR_ADMINS_ONLY);
        assert_eq!(seen.detail["folders"][1]["error"], "");
        assert!(seen.detail["error"].is_null());
        assert_eq!(
            seen.text,
            format!("A cloud backup problem: {CLOUD_ERROR_ADMINS_ONLY}")
        );

        // Overdue (no error text): as it is. Any other event: as it is.
        let overdue = SiteEvent {
            name: "cloud_backup_overdue".into(),
            text: "not copied for 3 days".into(),
            detail: json!({"days": 3}),
            ..ours(SiteEventName::KeyRequested, String::new())
        };
        assert_eq!(for_non_admins(&overdue), overdue);
        let other = SiteEvent {
            detail: json!({"error": "a pairing's own words"}),
            ..ours(
                SiteEventName::KeyRequested,
                "Booth laptop asks to pair".into(),
            )
        };
        assert_eq!(for_non_admins(&other), other);
    }

    fn entry(event: Idn) -> Entry {
        Entry {
            at: 1_790_000_000,
            level: "warning".into(),
            text: "something".into(),
            event,
        }
    }

    #[test]
    fn joining_and_coming_online_or_going_offline_are_seen() {
        let joined = entry(Idn::DeviceJoined {
            fingerprint: "ab".into(),
            name: "BOX".into(),
            kind: "output".into(),
            method: "code".into(),
        });
        assert_eq!(seen(&joined), Some("ab"));
        assert_eq!(online(&joined), None, "joining isn't coming online");
        let off = entry(Idn::DeviceOffline {
            fingerprint: "cd".into(),
            name: "BOX".into(),
        });
        assert_eq!(seen(&off), Some("cd"));
        assert_eq!(seen(&entry(Idn::JoinCancelled { id: 3 })), None);
    }

    #[test]
    fn names_match_the_wire() {
        for n in [
            SiteEventName::JoinRequested,
            SiteEventName::JoinWithdrawn,
            SiteEventName::JoinCodeWrong,
            SiteEventName::SiteManagerUnreachable,
            SiteEventName::TwoSites,
            SiteEventName::JoinWaiting,
            SiteEventName::JoinWaitingEnded,
            SiteEventName::AlertAcknowledged,
            SiteEventName::AlertAcknowledgeUndone,
        ] {
            assert_eq!(serde_json::to_value(n).unwrap(), json!(name_str(n)));
        }
    }

    #[test]
    fn site_manager_events_become_typed_events() {
        let (e, parts) = convert(&entry(Idn::JoinRequested {
            id: 7,
            name: "BOX".into(),
            kind: "app".into(),
            fingerprint: "ab".into(),
            code: "482913".into(),
            address: Some("192.0.2.9".into()),
            by_code: false,
        }));
        assert_eq!(e.name, "join_requested");
        assert_eq!(e.request_id, Some(7));
        assert_eq!(e.fingerprint.as_deref(), Some("ab"));
        assert_eq!(e.machine.as_deref(), Some("BOX"));
        assert_eq!(e.address.as_deref(), Some("192.0.2.9"));
        assert_eq!(e.level, SiteEventLevel::Warning);
        assert_eq!(e.detail, json!({"kind": "app", "byCode": false}));
        assert_eq!(parts, [SitePart::JoinRequests].into());

        let wrong = entry(Idn::CodeWrong {
            name: "BOX".into(),
            address: None,
            tries_left: 2,
        });
        let (e, parts) = convert(&wrong);
        assert_eq!(e.name, "join_code_wrong");
        assert_eq!(e.tries_left, Some(2));
        assert_eq!(parts, [SitePart::JoinCodes].into());
        assert_eq!(code_ended(&wrong), None);

        // Approved but not kept: the request is over, the machine isn't in the site.
        let (e, parts) = convert(&entry(Idn::JoinFailed {
            id: 9,
            fingerprint: "ab".into(),
            name: "BOX".into(),
            reason: "No space left on device".into(),
        }));
        assert_eq!((e.name.as_str(), e.request_id), ("join_failed", Some(9)));
        assert_eq!(e.detail, json!({"reason": "No space left on device"}));
        assert_eq!(parts, [SitePart::JoinRequests, SitePart::Devices].into());

        let removed = entry(Idn::DeviceRemoved {
            fingerprint: "cd".into(),
            name: "Stage".into(),
        });
        assert_eq!(convert(&removed).0.name, "device_revoked");
        let burned = entry(Idn::CodeBurned {
            id: 4,
            replaced: true,
        });
        let (e, _) = convert(&burned);
        assert_eq!((e.name.as_str(), e.code_id), ("join_code_burned", Some(4)));
        assert_eq!(e.detail, json!({"replaced": true}));
        assert_eq!(code_ended(&burned), Some(4));

        let other = entry(Idn::Other {
            name: "two_sites".into(),
            fields: json!({"fingerprint": "ef", "machine": "Booth", "other": 1}),
        });
        let (e, parts) = convert(&other);
        assert_eq!(e.name, "two_sites");
        assert_eq!(e.fingerprint.as_deref(), Some("ef"));
        assert_eq!(e.detail["other"], 1);
        assert_eq!(parts, [SitePart::Devices].into());

        // A link's speed: its slow start or end, a test ended (the devices are read again,
        // with or without a machine named).
        for name in ["site_link_slow", "site_link_tested"] {
            let (e, parts) = convert(&entry(Idn::Other {
                name: name.into(),
                fields: json!({"transport": "quic"}),
            }));
            assert_eq!(e.name, name);
            assert_eq!(parts, [SitePart::Devices].into(), "{name}");
        }

        // The scheduled site backup failed: the cloud backup's page (its `site` job).
        let (e, parts) = convert(&entry(Idn::Other {
            name: "site_backup_failed".into(),
            fields: json!({"error": "disk full", "last_ok": 1_789_000_000}),
        }));
        assert_eq!(e.name, "site_backup_failed");
        assert_eq!(parts, [SitePart::CloudBackup].into());

        let (_, parts) = convert(&entry(Idn::Other {
            name: "storage_location_failed".into(),
            fields: json!({"id": "loc-1", "name": "Offsite", "error": "refused"}),
        }));
        assert_eq!(parts, [SitePart::Storage, SitePart::CloudBackup].into());
        // The end of it is the same event with `over`: said as such, without the error's words.
        let (e, _) = convert(&entry(Idn::Other {
            name: "storage_location_failed".into(),
            fields: json!({"id": "loc-1", "error": "refused", "over": true}),
        }));
        let seen = for_non_admins(&e);
        assert_eq!(seen.text, "A storage location works again");
        assert_eq!(seen.detail["error"], CLOUD_ERROR_ADMINS_ONLY);

        let (e, parts) = convert(&entry(Idn::KeyRequested {
            id: 3,
            code_ok: false,
            client: "Oriel – Booth".into(),
            via: "BOX-B (Vesper)".into(),
            via_fingerprint: "ab".into(),
            pin: false,
        }));
        assert_eq!(e.name, "key_requested");
        assert_eq!(e.machine.as_deref(), Some("BOX-B (Vesper)"));
        assert_eq!(e.detail["pairing"], "k3");
        assert_eq!(e.detail["codeOk"], false);
        assert_eq!(parts, [SitePart::Pairings].into());
        let (e, parts) = convert(&entry(Idn::DeviceLeft {
            fingerprint: "ab".into(),
            name: "BOX-B (Vesper)".into(),
        }));
        assert_eq!(e.name, "device_left");
        assert_eq!(parts, [SitePart::Devices].into());

        // A machine asking off site to join: its token's id, never the token's tags.
        let asking = entry(Idn::JoinWaiting {
            token: "t7".into(),
            fingerprint: "ab".into(),
            name: "Youth Room PC".into(),
            tags: [("vesper-offsite-join".to_string(), "admin".to_string())].into(),
        });
        let (e, parts) = convert(&asking);
        assert_eq!(e.name, "join_waiting");
        assert_eq!(e.fingerprint.as_deref(), Some("ab"));
        assert_eq!(e.machine.as_deref(), Some("Youth Room PC"));
        assert_eq!(e.detail, json!({"token": "t7"}));
        assert_eq!(parts, [SitePart::Pairings, SitePart::JoinCodes].into());
        let (t, fp, name, tags) = join_waiting(&asking).unwrap();
        assert_eq!((t, fp, name), ("t7", "ab", "Youth Room PC"));
        assert!(tags.contains_key("vesper-offsite-join"));
        let ended = entry(Idn::JoinWaitingEnded {
            token: "t7".into(),
            fingerprint: "ab".into(),
            name: "Youth Room PC".into(),
            admitted: false,
        });
        let (e, parts) = convert(&ended);
        assert_eq!(e.name, "join_waiting_ended");
        assert_eq!(e.detail, json!({"token": "t7", "admitted": false}));
        assert!(parts.contains(&SitePart::Pairings) && parts.contains(&SitePart::JoinCodes));
        assert_eq!(join_waiting_ended(&ended), Some("t7"));
        assert_eq!(join_waiting_ended(&asking), None);

        let off = entry(Idn::DeviceOffline {
            fingerprint: "cd".into(),
            name: "Stage".into(),
        });
        assert_eq!(online(&off), Some(("cd", false)));
    }
}
