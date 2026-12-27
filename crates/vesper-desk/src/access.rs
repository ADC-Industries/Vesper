//! What each of the desk's requests needs of whoever asks: the table the server checks before
//! it passes a request on ([`crate::api`] checks nobody). Reads: any paired client. Commands:
//! operators mix (faders, mutes, solos, processing, sends, snapshot recalls, talkback), admins
//! set up (routing, the desk's settings and clock, endpoints, safes, saving and deleting
//! snapshots); see [`crate::commands`]. The setting: admins. The setting and every admin
//! command are audited (`cantor.*`); the operators' commands are not (a fader moves many times
//! a second).

use crate::commands;
use axum::http::Method;
use protocol::{
    ApiError, CANTOR_BLOCKS, CANTOR_MAX_COMMANDS, ErrorCode, PatchCantor, PutCantor, SiteRole,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use vesper_core::http::query_param;

/// The desk's routes under `/api/v1`, each with its methods.
pub const ROUTES: &[(&str, &[Method])] = &[
    ("/cantor", &[Method::GET, Method::PUT, Method::PATCH]),
    ("/cantor/sources", &[Method::GET]),
    ("/cantor/plugins", &[Method::GET]),
    ("/cantor/plugin-params", &[Method::GET]),
    (METERS, &[Method::GET]),
    (HEADPHONES, &[Method::GET]),
    (TALKBACK, &[Method::GET]),
    ("/cantor/recordings", &[Method::GET]),
    (
        "/cantor/recordings/{name}",
        &[Method::PATCH, Method::DELETE],
    ),
    ("/cantor/peaks", &[Method::GET]),
    ("/cantor/markers", &[Method::POST]),
    ("/cantor/recordings/{name}/markers", &[Method::POST]),
    (
        "/cantor/recordings/{name}/markers/{id}",
        &[Method::PATCH, Method::DELETE],
    ),
    ("/cantor/surfaces", &[Method::GET, Method::PUT]),
    ("/cantor/voice", &[Method::GET]),
    ("/cantor/voice/setup", &[Method::PUT]),
    ("/cantor/voice/sends", &[Method::PUT]),
    ("/cantor/voice/devices", &[Method::POST, Method::DELETE]),
    (
        "/cantor/voice/devices/{id}",
        &[Method::PATCH, Method::DELETE],
    ),
    ("/cantor/voice/devices/{id}/archive", &[Method::POST]),
    ("/cantor/voice/devices/{id}/reactivate", &[Method::POST]),
    ("/cantor/voice/devices/{id}/code", &[Method::POST]),
    ("/cantor/voice/enrol", &[Method::POST]),
    (PHONE_SESSION, &[Method::POST]),
];

/// The phones' route whose `Authorization` is the phone's own credential, for the desk to check.
pub const PHONE_SESSION: &str = "/cantor/voice/session";

const METERS: &str = "/cantor/meters";
const HEADPHONES: &str = "/cantor/headphones";
const TALKBACK: &str = "/cantor/talkback";

/// Whether `route` (as [`ROUTES`] names it) is a WebSocket: who opened one is checked again
/// while it is open ([`crate::api::Api::end_socket`]).
pub fn is_socket(route: &str) -> bool {
    matches!(route, METERS | HEADPHONES | TALKBACK)
}

/// What a request needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    /// Nothing more than what let the caller this far: a paired client, or on the phones' two
    /// routes anybody (the pairing code or the credential in the request is checked by the
    /// desk).
    Nothing,
    /// At least `role`, a refusal audited as `action` with `detail`.
    Role {
        role: SiteRole,
        action: &'static str,
        detail: Value,
        /// The outcome is audited too.
        audited: bool,
    },
}

fn role(role: SiteRole, action: &'static str, detail: Value, audited: bool) -> Need {
    Need::Role {
        role,
        action,
        detail,
        audited,
    }
}

fn body_of<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    vesper_core::http::parse_body(body).map_err(|e| e.0)
}

/// The body as the desk reads it (nothing it doesn't know), for the audit.
fn told<T: DeserializeOwned + Serialize>(body: &[u8]) -> Result<Value, ApiError> {
    Ok(serde_json::to_value(body_of::<T>(body)?).unwrap_or(Value::Null))
}

/// `PATCH /cantor`'s commands, their number and each one's name checked, and the role they
/// need together.
pub(crate) fn commands_of(body: &[u8]) -> Result<(PatchCantor, SiteRole), ApiError> {
    let b: PatchCantor = body_of(body)?;
    if b.commands.is_empty() || b.commands.len() > CANTOR_MAX_COMMANDS {
        return Err(ApiError::invalid(
            "commands",
            format!("1 to {CANTOR_MAX_COMMANDS} commands"),
        ));
    }
    let mut role = SiteRole::Operator;
    for c in &b.commands {
        if commands::needed(&c.cmd, &c.body)? == SiteRole::Admin {
            role = SiteRole::Admin;
        }
    }
    Ok((b, role))
}

/// `PUT /cantor`'s setting, its block size checked.
pub(crate) fn setting_of(body: &[u8]) -> Result<PutCantor, ApiError> {
    let b: PutCantor = body_of(body)?;
    if let Some(block) = b.block
        && !CANTOR_BLOCKS.contains(&block)
    {
        return Err(ApiError::invalid(
            "block",
            format!("the block size is one of {CANTOR_BLOCKS:?} samples"),
        ));
    }
    Ok(b)
}

/// The plugins are to be looked for again (`GET /cantor/plugins?rescan=1`).
pub(crate) fn rescan(query: Option<&str>) -> bool {
    matches!(query_param(query, "rescan"), Some("1" | "true"))
}

/// What `method` on `route` (as [`ROUTES`] names it) needs, with the values in its path, its
/// query and its body; `400` for a body it can't take (told before who asks is checked). A
/// request this table doesn't know is refused, never let through.
pub fn need(
    method: &Method,
    route: &str,
    params: &[&str],
    query: Option<&str>,
    body: &[u8],
) -> Result<Need, ApiError> {
    use SiteRole::{Admin, Operator};
    let first = params.first().copied().unwrap_or_default();
    // A marker's number, as a number where it is one.
    let marker = || {
        let id = params.get(1).copied().unwrap_or_default();
        id.parse::<u32>().map_or_else(|_| json!(id), |n| json!(n))
    };
    Ok(match (method.as_str(), route) {
        ("GET", "/cantor") => Need::Nothing,
        ("PUT", "/cantor") => {
            let b = setting_of(body)?;
            let detail = match b.block {
                Some(block) => json!({"enabled": b.enabled, "block": block}),
                None => json!({"enabled": b.enabled}),
            };
            role(Admin, "cantor.settings", detail, true)
        }
        ("PATCH", "/cantor") => {
            let (b, needed) = commands_of(body)?;
            if needed == Admin {
                let list: Vec<Value> = b
                    .commands
                    .iter()
                    .map(|c| json!({"cmd": c.cmd, "body": c.body}))
                    .collect();
                role(Admin, "cantor.setup", json!({"commands": list}), true)
            } else {
                let list: Vec<&str> = b.commands.iter().map(|c| c.cmd.as_str()).collect();
                role(needed, "cantor.mix", json!({"commands": list}), false)
            }
        }
        ("GET", "/cantor/plugins") if rescan(query) => {
            role(Admin, "cantor.plugins.rescan", json!({}), true)
        }
        (
            "GET",
            "/cantor/sources"
            | "/cantor/plugins"
            | "/cantor/plugin-params"
            | "/cantor/recordings"
            | "/cantor/peaks"
            | "/cantor/voice",
        ) => Need::Nothing,
        ("GET", METERS) => role(Operator, "cantor.meters", json!({}), false),
        ("GET", HEADPHONES) => role(Operator, "cantor.headphones", json!({}), false),
        ("GET", TALKBACK) => role(Operator, "cantor.talkback", json!({}), false),
        ("PATCH", "/cantor/recordings/{name}") => {
            let b: protocol::PatchCantorRecording = body_of(body)?;
            let detail = json!({"recording": first, "title": b.title});
            role(Operator, "cantor.recording.rename", detail, true)
        }
        ("DELETE", "/cantor/recordings/{name}") => {
            let detail = json!({"recording": first});
            role(Operator, "cantor.recording.delete", detail, true)
        }
        ("POST", "/cantor/markers") => {
            body_of::<protocol::PostCantorMarker>(body)?;
            role(Operator, "cantor.marker", json!({}), false)
        }
        ("POST", "/cantor/recordings/{name}/markers") => {
            body_of::<protocol::CantorMarkerChange>(body)?;
            let detail = json!({"recording": first});
            role(Operator, "cantor.marker.add", detail, false)
        }
        ("PATCH", "/cantor/recordings/{name}/markers/{id}") => {
            body_of::<protocol::CantorMarkerChange>(body)?;
            let detail = json!({"recording": first, "marker": marker()});
            role(Operator, "cantor.marker.change", detail, false)
        }
        ("DELETE", "/cantor/recordings/{name}/markers/{id}") => {
            let detail = json!({"recording": first, "marker": marker()});
            role(Operator, "cantor.marker.delete", detail, false)
        }
        ("GET", "/cantor/surfaces") => role(Admin, "cantor.surfaces.read", json!({}), false),
        ("PUT", "/cantor/surfaces") => {
            let detail = told::<protocol::PutCantorSurfaces>(body)?;
            role(Admin, "cantor.surfaces", detail, true)
        }
        ("PUT", "/cantor/voice/setup") => {
            let detail = told::<protocol::PutCantorVoiceSetup>(body)?;
            role(Admin, "cantor.voice.setup", detail, true)
        }
        ("PUT", "/cantor/voice/sends") => {
            let detail = told::<protocol::PutCantorVoiceSends>(body)?;
            role(Operator, "cantor.voice.sends", detail, true)
        }
        ("POST", "/cantor/voice/devices") => role(Operator, "cantor.voice.add", json!({}), true),
        ("DELETE", "/cantor/voice/devices") => {
            role(Operator, "cantor.voice.removeAll", json!({}), true)
        }
        ("PATCH", "/cantor/voice/devices/{id}") => {
            let mut detail = told::<protocol::PatchCantorVoiceDevice>(body)?;
            detail["id"] = json!(first);
            role(Operator, "cantor.voice.device", detail, true)
        }
        ("DELETE", "/cantor/voice/devices/{id}") => {
            role(Operator, "cantor.voice.remove", json!({"id": first}), true)
        }
        ("POST", "/cantor/voice/devices/{id}/archive") => {
            role(Operator, "cantor.voice.archive", json!({"id": first}), true)
        }
        ("POST", "/cantor/voice/devices/{id}/reactivate") => {
            let detail = json!({"id": first});
            role(Operator, "cantor.voice.reactivate", detail, true)
        }
        ("POST", "/cantor/voice/devices/{id}/code") => {
            role(Operator, "cantor.voice.code", json!({"id": first}), true)
        }
        ("POST", "/cantor/voice/enrol" | "/cantor/voice/session") => Need::Nothing,
        _ => {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("no route {method} {route}"),
            ));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body each request takes.
    fn body(method: &Method, route: &str) -> Value {
        match (method.as_str(), route) {
            ("PUT", "/cantor") => json!({"enabled": true}),
            ("PATCH", "/cantor") => {
                json!({"commands": [{"cmd": "channel", "body": {"n": 1, "fader": -3.0}}]})
            }
            ("PATCH", "/cantor/recordings/{name}") => json!({"title": "Evening"}),
            ("PUT", "/cantor/voice/sends") => {
                json!({"sends": {"aux": [], "main": false, "stream": false}})
            }
            _ => json!({}),
        }
    }

    #[test]
    fn every_route_says_what_it_needs() {
        let open = [
            ("GET", "/cantor"),
            ("GET", "/cantor/sources"),
            ("GET", "/cantor/plugins"),
            ("GET", "/cantor/plugin-params"),
            ("GET", "/cantor/recordings"),
            ("GET", "/cantor/peaks"),
            ("GET", "/cantor/voice"),
            ("POST", "/cantor/voice/enrol"),
            ("POST", "/cantor/voice/session"),
        ];
        for (route, methods) in ROUTES {
            for m in *methods {
                let b = body(m, route).to_string();
                let n = need(m, route, &["x", "3"], None, b.as_bytes())
                    .unwrap_or_else(|e| panic!("{m} {route}: {}", e.message));
                assert_eq!(
                    n == Need::Nothing,
                    open.contains(&(m.as_str(), route)),
                    "{m} {route}: {n:?}"
                );
                if is_socket(route) {
                    assert!(
                        matches!(
                            n,
                            Need::Role {
                                role: SiteRole::Operator,
                                audited: false,
                                ..
                            }
                        ),
                        "{route}: {n:?}"
                    );
                }
            }
        }
        // Anything else is refused.
        assert!(need(&Method::POST, "/cantor", &[], None, b"{}").is_err());
        assert!(need(&Method::GET, "/cantor/else", &[], None, b"").is_err());
    }

    #[test]
    fn setting_up_needs_an_admin_and_mixing_an_operator() {
        let patch = |cmds: Value| {
            let b = json!({"commands": cmds}).to_string();
            need(&Method::PATCH, "/cantor", &[], None, b.as_bytes())
        };
        let fader = json!({"cmd": "channel", "body": {"n": 1, "fader": -3.0}});
        let save = json!({"cmd": "snapshot_save", "body": {"name": "A"}});
        assert_eq!(
            patch(json!([fader])).unwrap(),
            role(
                SiteRole::Operator,
                "cantor.mix",
                json!({"commands": ["channel"]}),
                false
            )
        );
        // One of them needs an admin: they all do, and the bodies are audited.
        assert_eq!(
            patch(json!([fader, save])).unwrap(),
            role(
                SiteRole::Admin,
                "cantor.setup",
                json!({"commands": [fader, save]}),
                true
            )
        );
        assert!(patch(json!([])).is_err());
        assert!(patch(json!([{"cmd": "no_such", "body": {}}])).is_err());
        let rescan = need(&Method::GET, "/cantor/plugins", &[], Some("rescan=1"), b"").unwrap();
        assert!(matches!(
            rescan,
            Need::Role {
                role: SiteRole::Admin,
                audited: true,
                ..
            }
        ));
        let bad = need(
            &Method::PUT,
            "/cantor",
            &[],
            None,
            br#"{"enabled":true,"block":100}"#,
        );
        assert!(bad.is_err());
    }

    #[test]
    fn the_audit_names_the_recording_and_the_marker() {
        let n = need(
            &Method::DELETE,
            "/cantor/recordings/{name}/markers/{id}",
            &["Sunday 1", "4"],
            None,
            b"",
        );
        assert_eq!(
            n.unwrap(),
            role(
                SiteRole::Operator,
                "cantor.marker.delete",
                json!({"recording": "Sunday 1", "marker": 4}),
                false
            )
        );
    }
}
