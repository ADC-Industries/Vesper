//! Vesper Cantor's musicians' phones (`/api/v1/cantor/voice…`) on a server running its own
//! site (Site Manager, IDN Voice): the talkback channel made in IDN Voice; a phone added (its
//! pairing code and QR code), enrolled with the code (a wrong one refused, too many counted),
//! named; its own allow entry in the talkback channel, flipped by a mute (never removed);
//! its tokens: one `app:voice` and one desk token `iem:a,b,c` for every mix it may use; an
//! expiry date that archives (credential refused, entry gone; reactivated with the same
//! credential, or given a new code that replaces it) or deletes; Remove all; the phones'
//! channel to the main mix or the stream only with the confirmation; Talk into every in-ear
//! mix through the desk's own talkback (the mixes untouched) and to a phone that listens to no
//! mix; who may do what. Synthetic names only.
//!
//! The measurements (`#[ignore]`d, run by hand: `cargo nextest run -p vesper-server --test
//! server --run-ignored only cantor_voice::measure`): IDN Voice's client library stands in for
//! a phone and for the desk's listener.

use crate::common::*;
use crate::site::{call, ok, operator_pcs, unlocked};
use base64::Engine;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

async fn start_voice(tag: &str, trust_localhost: bool) -> (Fixture, RunningServer) {
    let fx = fixture(tag);
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost,
        mdns: false,
        site: SiteConfig::loopback(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    (fx, server)
}

/// A request as the trusted local machine (an admin).
pub(crate) async fn local(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, path, &[], body).await
}

/// Cantor on, and IDN Voice's talkback channel set up (desk channel `desk`).
pub(crate) async fn set_up(addr: SocketAddr, desk: Option<u16>) -> Value {
    ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor",
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "Cantor on",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let r = local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/setup",
            Some(json!({"channel": "Band talkback", "latency": "low", "deskChannel": desk})),
        )
        .await;
        if r.status == 200 {
            return r.json();
        }
        // IDN Voice starts with the site: a moment after the server.
        assert!(
            Instant::now() < deadline,
            "the talkback channel: {} {}",
            r.status,
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// IDN Voice's talkback channel as Voice has it.
async fn voice_channel(server: &RunningServer, name: &str) -> Value {
    let site = server.shared.site.clone();
    let name = name.to_string();
    tokio::task::spawn_blocking(move || {
        vesper_server::cantor::voice::VoiceApi::of(
            site.voice_admin()
                .map(|(base, key)| vesper_server::cantor::VoiceAdmin { base, key }),
        )
        .expect("Voice's API")
        .channel(&name)
        .expect("Voice's channels")
        .unwrap_or(Value::Null)
    })
    .await
    .unwrap()
}

/// A phone added and enrolled: (its id, its credential).
pub(crate) async fn paired(addr: SocketAddr, model: &str) -> (String, String) {
    let p = ok(
        &local(addr, "POST", "/api/v1/cantor/voice/devices", None).await,
        200,
        "add a phone",
    );
    let id = p["device"]["id"].as_str().unwrap().to_string();
    let code = p["code"].as_str().unwrap().to_lowercase();
    let e = ok(
        &local(
            addr,
            "POST",
            "/api/v1/cantor/voice/enrol",
            Some(json!({"code": code, "device": model})),
        )
        .await,
        200,
        "enrol",
    );
    (id, e["credential"].as_str().unwrap().to_string())
}

pub(crate) fn device<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
    v["devices"]
        .as_array()
        .and_then(|a| a.iter().find(|d| d["id"] == id))
}

/// A site token's claims.
pub(crate) fn claims(token: &str) -> Value {
    let part = token.split('.').nth(1).expect("a site token");
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part)
        .expect("base64url");
    serde_json::from_slice(&bytes).expect("JSON claims")
}

/// A token's scope as text (`read`, `iem:drums,keys`), however the claims spell it.
pub(crate) fn scope(c: &Value) -> String {
    match &c["scope"] {
        Value::String(s) => s.to_lowercase(),
        Value::Object(m) if m.len() == 1 => {
            let (k, v) = m.iter().next().unwrap();
            let v = match v {
                Value::Array(a) => a
                    .iter()
                    .map(|x| x.as_str().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(","),
                x => x.as_str().unwrap_or_default().to_string(),
            };
            format!("{}:{v}", k.to_lowercase())
        }
        other => other.to_string(),
    }
}

pub(crate) async fn session(addr: SocketAddr, credential: &str) -> Resp {
    let bearer = format!("Bearer {credential}");
    http(
        addr,
        "POST",
        "/api/v1/cantor/voice/session",
        &[("Authorization", &bearer)],
        None,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_is_named_and_its_mute_flips_its_own_allow_entry() {
    let (_fx, server) = start_voice("cantor-voice-pair", true).await;
    let addr = server.addr;
    let v = set_up(addr, None).await;
    assert_eq!(v["setUp"], true, "{v}");
    assert_eq!(v["channel"], "Band talkback", "{v}");
    assert_eq!(v["latency"], "low", "{v}");
    let ch = voice_channel(&server, "Band talkback").await;
    assert_eq!(ch["talkback"], true, "{ch}");
    assert_eq!(ch["access"], "auth", "{ch}");
    assert_eq!(ch["latency"], "low", "{ch}");

    // Added: pending, a code and its QR code.
    let p = ok(
        &local(addr, "POST", "/api/v1/cantor/voice/devices", None).await,
        200,
        "add a phone",
    );
    let id = p["device"]["id"].as_str().unwrap().to_string();
    assert_eq!(p["device"]["state"], "pending", "{p}");
    let v = get_json(addr, "/api/v1/cantor/voice").await;
    assert_eq!(device(&v, &id).unwrap()["state"], "pending", "{v}");
    let code = p["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 11, "XXXXX-XXXXX: {code}");
    assert!(p["qrSvg"].as_str().unwrap().starts_with("<svg"), "{p}");
    let link = p["link"].as_str().unwrap();
    assert!(
        link.starts_with("vesper-cantor://pair?server=") && link.ends_with(&code.replace('-', "")),
        "{link}"
    );

    // A wrong code: refused; five a minute from one address, then 429.
    for _ in 0..5 {
        let r = local(
            addr,
            "POST",
            "/api/v1/cantor/voice/enrol",
            Some(json!({"code": "ZZZZZ-ZZZZZ"})),
        )
        .await;
        assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    }
    let r = local(
        addr,
        "POST",
        "/api/v1/cantor/voice/enrol",
        Some(json!({"code": code})),
    )
    .await;
    assert_eq!(
        r.status,
        429,
        "too many: {}",
        String::from_utf8_lossy(&r.body)
    );
    server.shutdown().await.unwrap();

    // Afresh (the count is per server run): the code works once, in any case, without its dash.
    let (_fx, server) = start_voice("cantor-voice-pair2", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    let p = ok(
        &local(addr, "POST", "/api/v1/cantor/voice/devices", None).await,
        200,
        "add a phone",
    );
    let id = p["device"]["id"].as_str().unwrap().to_string();
    let code = p["code"].as_str().unwrap().to_lowercase().replace('-', "");
    let e = ok(
        &local(
            addr,
            "POST",
            "/api/v1/cantor/voice/enrol",
            Some(json!({"code": code, "device": "Test phone / Android"})),
        )
        .await,
        200,
        "enrol",
    );
    let credential = e["credential"].as_str().unwrap().to_string();
    assert!(
        credential.starts_with(&format!("vcv1.{id}.")),
        "{credential}"
    );
    let again = local(
        addr,
        "POST",
        "/api/v1/cantor/voice/enrol",
        Some(json!({"code": code})),
    )
    .await;
    assert_eq!(again.status, 403, "a used code");
    let v = get_json(addr, "/api/v1/cantor/voice").await;
    let d = device(&v, &id).unwrap();
    assert_eq!(d["state"], "active", "{v}");
    assert_eq!(d["user"], format!("phone:{id}"), "{v}");
    let user = format!("phone:{id}");

    // Its own entry in the talkback channel, talk on.
    let ch = voice_channel(&server, "Band talkback").await;
    assert!(
        ch["allow"]
            .as_array()
            .unwrap()
            .contains(&json!({"user": user, "talk": true})),
        "{ch}"
    );

    // Named.
    let v = ok(
        &local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"name": "Drummer"})),
        )
        .await,
        200,
        "name it",
    );
    assert_eq!(device(&v, &id).unwrap()["name"], "Drummer", "{v}");
    assert_eq!(
        local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"name": "  "})),
        )
        .await
        .status,
        400
    );

    // Muted: its entry stays, talk off; unmuted: on again.
    ok(
        &local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"muted": true})),
        )
        .await,
        200,
        "mute",
    );
    let ch = voice_channel(&server, "Band talkback").await;
    let allow = ch["allow"].as_array().unwrap();
    assert!(
        allow.contains(&json!({"user": user, "talk": false})),
        "{ch}"
    );
    assert_eq!(
        allow.iter().filter(|a| a["user"] == user.as_str()).count(),
        1,
        "{ch}"
    );
    ok(
        &local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"muted": false})),
        )
        .await,
        200,
        "unmute",
    );
    let ch = voice_channel(&server, "Band talkback").await;
    assert!(
        ch["allow"]
            .as_array()
            .unwrap()
            .contains(&json!({"user": user, "talk": true})),
        "{ch}"
    );

    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_gets_one_token_for_every_mix_it_may_use() {
    let (_fx, server) = start_voice("cantor-voice-tokens", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    for name in ["Drums", "Keys", "Vocals"] {
        ok(
            &local(
                addr,
                "PATCH",
                "/api/v1/cantor",
                Some(json!({"commands": [{"cmd": "iem_mix_add", "body": {"name": name}}]})),
            )
            .await,
            200,
            "a mix",
        );
    }
    let (id, credential) = paired(addr, "Test phone").await;
    // No mix allowed yet: no desk token.
    let s = ok(&session(addr, &credential).await, 200, "the session");
    assert!(s["iemToken"].is_null(), "{s}");
    assert!(s["mixes"].as_array().unwrap().is_empty(), "{s}");
    // An id a token couldn't name: refused.
    assert_eq!(
        local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"mixes": ["drums,keys"]})),
        )
        .await
        .status,
        400
    );
    // A mix the desk doesn't have: refused.
    assert_eq!(
        local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"mixes": ["drums", "brass"]})),
        )
        .await
        .status,
        400
    );
    ok(
        &local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{id}"),
            Some(json!({"mixes": ["drums", "keys"]})),
        )
        .await,
        200,
        "two mixes",
    );
    let s = ok(&session(addr, &credential).await, 200, "the session");
    assert_eq!(s["user"], format!("phone:{id}"), "{s}");
    assert_eq!(s["channel"], "Band talkback", "{s}");
    let vc = claims(s["voiceToken"].as_str().unwrap());
    assert_eq!(scope(&vc), "read", "{vc}");
    assert_eq!(vc["aud"]["engine"], "app:voice", "{vc}");
    assert_eq!(vc["sub"], format!("phone:{id}"), "{vc}");
    let mixes = s["mixes"].as_array().unwrap();
    assert_eq!(
        mixes,
        &vec![
            json!({"mix": "drums", "name": "Drums"}),
            json!({"mix": "keys", "name": "Keys"})
        ],
        "{s}"
    );
    // One desk token for both, in the operator's order.
    let c = claims(s["iemToken"].as_str().unwrap());
    assert_eq!(scope(&c), "iem:drums,keys", "{c}");
    assert_eq!(c["aud"]["engine"], "desk", "{c}");
    assert_eq!(c["sub"], format!("phone:{id}"), "{c}");
    assert!(s["expiresMs"].as_u64().unwrap() > 0, "{s}");
    // Not a phone's credential: 401.
    assert_eq!(session(addr, "vcv1.nope.nope").await.status, 401);
    assert_eq!(session(addr, &format!("{}x", credential)).await.status, 401);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn expiry_archives_or_deletes_and_reactivating_turns_the_same_credential_on() {
    let (_fx, server) = start_voice("cantor-voice-expiry", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    let (a, a_cred) = paired(addr, "Phone A").await;
    let (b, _) = paired(addr, "Phone B").await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    ok(
        &local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{a}"),
            Some(json!({"expiresMs": now + 500, "onExpiry": "archive"})),
        )
        .await,
        200,
        "A expires: archived",
    );
    ok(
        &local(
            addr,
            "PATCH",
            &format!("/api/v1/cantor/voice/devices/{b}"),
            Some(json!({"expiresMs": now + 500, "onExpiry": "delete"})),
        )
        .await,
        200,
        "B expires: deleted",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let v = loop {
        let v = get_json(addr, "/api/v1/cantor/voice").await;
        if device(&v, &b).is_none() && device(&v, &a).is_some_and(|d| d["state"] == "archived") {
            break v;
        }
        assert!(Instant::now() < deadline, "the expiry: {v}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(v["devices"].as_array().unwrap().len(), 1, "{v}");
    // Archived: its credential refused, its allow entry gone.
    assert_eq!(session(addr, &a_cred).await.status, 401);
    let ch = voice_channel(&server, "Band talkback").await;
    assert!(
        !ch["allow"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["user"] == format!("phone:{a}")),
        "{ch}"
    );
    // Reactivated: active again with the credential it had (no new code), its past expiry
    // taken off, its allow entry back.
    let v = ok(
        &local(
            addr,
            "POST",
            &format!("/api/v1/cantor/voice/devices/{a}/reactivate"),
            None,
        )
        .await,
        200,
        "reactivate",
    );
    let d = device(&v, &a).unwrap();
    assert_eq!(d["state"], "active", "{d}");
    assert!(d.get("expiresMs").is_none(), "{d}");
    ok(
        &session(addr, &a_cred).await,
        200,
        "the old credential again",
    );
    let ch = voice_channel(&server, "Band talkback").await;
    assert!(
        ch["allow"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["user"] == format!("phone:{a}") && x["talk"] == true),
        "{ch}"
    );
    // Active: not reactivated again, no new code until archived.
    for what in ["reactivate", "code"] {
        assert_eq!(
            local(
                addr,
                "POST",
                &format!("/api/v1/cantor/voice/devices/{a}/{what}"),
                None
            )
            .await
            .status,
            409,
            "{what}"
        );
    }
    // Archived, then a new code: pending, the old credential refused for good, the new
    // enrolment works.
    ok(
        &local(
            addr,
            "POST",
            &format!("/api/v1/cantor/voice/devices/{a}/archive"),
            None,
        )
        .await,
        200,
        "archive",
    );
    let p = ok(
        &local(
            addr,
            "POST",
            &format!("/api/v1/cantor/voice/devices/{a}/code"),
            None,
        )
        .await,
        200,
        "a new code",
    );
    assert_eq!(p["device"]["state"], "pending", "{p}");
    assert_eq!(session(addr, &a_cred).await.status, 401);
    let e = ok(
        &local(
            addr,
            "POST",
            "/api/v1/cantor/voice/enrol",
            Some(json!({"code": p["code"]})),
        )
        .await,
        200,
        "enrol again",
    );
    assert_eq!(e["deviceId"], a.as_str());
    ok(
        &session(addr, e["credential"].as_str().unwrap()).await,
        200,
        "the new credential",
    );
    assert_eq!(session(addr, &a_cred).await.status, 401);
    // A phone archived before it ever paired: no credential to turn on (409), a new code.
    let n = ok(
        &local(addr, "POST", "/api/v1/cantor/voice/devices", None).await,
        200,
        "add",
    )["device"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &local(
            addr,
            "POST",
            &format!("/api/v1/cantor/voice/devices/{n}/archive"),
            None,
        )
        .await,
        200,
        "archive the unpaired one",
    );
    let r = local(
        addr,
        "POST",
        &format!("/api/v1/cantor/voice/devices/{n}/reactivate"),
        None,
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("never paired"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    // Archived by hand, then Remove all: nothing left, entries gone.
    ok(
        &local(
            addr,
            "POST",
            &format!("/api/v1/cantor/voice/devices/{a}/archive"),
            None,
        )
        .await,
        200,
        "archive",
    );
    paired(addr, "Phone C").await;
    let v = ok(
        &local(addr, "DELETE", "/api/v1/cantor/voice/devices", None).await,
        200,
        "remove all",
    );
    assert!(v["devices"].as_array().unwrap().is_empty(), "{v}");
    let ch = voice_channel(&server, "Band talkback").await;
    assert!(ch["allow"].as_array().unwrap().is_empty(), "{ch}");
    assert_eq!(
        local(
            addr,
            "DELETE",
            &format!("/api/v1/cantor/voice/devices/{a}"),
            None
        )
        .await
        .status,
        404
    );
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phones_go_to_the_main_mix_or_the_stream_only_when_confirmed() {
    let (_fx, server) = start_voice("cantor-voice-sends", true).await;
    let addr = server.addr;
    let v = set_up(addr, Some(5)).await;
    assert_eq!(v["deskChannel"], 5, "{v}");
    // Start from nothing.
    ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            Some(json!({"aux": [], "main": false, "stream": false})),
        )
        .await,
        200,
        "nowhere",
    );
    // Aux buses: as they are.
    let v = ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            Some(json!({"aux": [3, 1], "main": false, "stream": false})),
        )
        .await,
        200,
        "two aux buses",
    );
    assert_eq!(v["sends"]["aux"], json!([1, 3]), "{v}");
    // Main or stream: asks first.
    for (main, stream) in [(true, false), (false, true)] {
        let r = local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            Some(json!({"aux": [], "main": main, "stream": stream})),
        )
        .await;
        assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
        assert!(
            String::from_utf8_lossy(&r.body).contains("confirm"),
            "{}",
            String::from_utf8_lossy(&r.body)
        );
    }
    let v = ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            Some(json!({"aux": [], "main": true, "stream": true, "confirm": true})),
        )
        .await,
        200,
        "confirmed",
    );
    assert_eq!(
        (v["sends"]["main"].clone(), v["sends"]["stream"].clone()),
        (json!(true), json!(true)),
        "{v}"
    );
    // Off again needs nothing.
    ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            Some(json!({"aux": [], "main": false, "stream": false})),
        )
        .await,
        200,
        "off",
    );
    // A plain channel command can't send it there.
    for c in [
        json!({"cmd": "channel", "body": {"n": 5, "main": true}}),
        json!({"cmd": "channels", "body": {"n": [4, 5], "stream": {"on": true}}}),
        json!({"cmd": "send", "body": {"n": 5, "bus": "stream", "on": true}}),
    ] {
        let r = local(
            addr,
            "PATCH",
            "/api/v1/cantor",
            Some(json!({ "commands": [c] })),
        )
        .await;
        assert_eq!(r.status, 400, "{c}: {}", String::from_utf8_lossy(&r.body));
        assert!(
            String::from_utf8_lossy(&r.body).contains("talkback"),
            "{}",
            String::from_utf8_lossy(&r.body)
        );
    }
    // Another channel: as ever.
    ok(
        &local(
            addr,
            "PATCH",
            "/api/v1/cantor",
            Some(json!({"commands": [{"cmd": "channel", "body": {"n": 6, "main": true}}]})),
        )
        .await,
        200,
        "another channel",
    );
    server.shutdown().await.unwrap();
}

/// Desk channel `n` (from 1) as `GET /cantor` has it.
async fn desk_channel(addr: SocketAddr, n: usize) -> Value {
    get_json(addr, "/api/v1/cantor").await["desk"]["settings"]["channels"][n - 1].clone()
}

/// Off the main mix and the stream, in no group and no FX bus, recall-safe.
fn kept_off(c: &Value) {
    assert_eq!(c["main"], false, "main: {c}");
    assert_eq!(c["stream"]["on"], false, "stream: {c}");
    assert_eq!(c["safe"], true, "recall-safe: {c}");
    assert!(
        c["groups"]
            .as_array()
            .is_some_and(|a| a.iter().all(|g| *g == json!(false))),
        "groups: {c}"
    );
    assert!(
        c["fx_sends"]
            .as_array()
            .is_some_and(|a| a.iter().all(|x| x["on"] == json!(false))),
        "FX sends: {c}"
    );
}

/// A new desk sends every channel to the stream (IDN): the setup keeps the phones' channel off
/// the main mix and the stream until an operator confirms; a confirmed choice stays through
/// another setup and a snapshot recall; another channel chosen starts off again.
#[tokio::test(flavor = "multi_thread")]
async fn a_fresh_setup_keeps_the_phones_channel_off_the_main_mix_and_the_stream() {
    let (_fx, server) = start_voice("cantor-voice-fresh", true).await;
    let addr = server.addr;
    ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor",
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "Cantor on",
    );
    let c = desk_channel(addr, 7).await;
    assert_eq!(c["stream"]["on"], true, "a new desk's stream send: {c}");

    set_up(addr, Some(7)).await;
    let c = desk_channel(addr, 7).await;
    kept_off(&c);
    assert_eq!(c["name"], protocol::CANTOR_VOICE_DESK_CHANNEL_NAME, "{c}");
    let v = get_json(addr, "/api/v1/cantor/voice").await;
    assert_eq!(
        (v["sends"]["main"].clone(), v["sends"]["stream"].clone()),
        (json!(false), json!(false)),
        "{v}"
    );

    // A snapshot of the desk as it is, then main confirmed.
    let run = |cmd: &str, body: Value| {
        local(
            addr,
            "PATCH",
            "/api/v1/cantor",
            Some(json!({"commands": [{"cmd": cmd, "body": body}]})),
        )
    };
    ok(
        &run("snapshot_save", json!({"name": "Before"})).await,
        200,
        "snapshot",
    );
    ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            Some(json!({"aux": [], "main": true, "stream": false, "confirm": true})),
        )
        .await,
        200,
        "main confirmed",
    );
    // The same channel set up again, and the snapshot recalled: as confirmed.
    set_up(addr, Some(7)).await;
    assert_eq!(desk_channel(addr, 7).await["main"], true);
    ok(
        &run("snapshot_recall", json!({"name": "Before", "fade_s": 0})).await,
        200,
        "recall",
    );
    let c = desk_channel(addr, 7).await;
    assert_eq!(c["main"], true, "{c}");
    assert_eq!(c["stream"]["on"], false, "{c}");

    // Another channel: off again, the confirmation was the other one's.
    set_up(addr, Some(8)).await;
    kept_off(&desk_channel(addr, 8).await);
    let v = get_json(addr, "/api/v1/cantor/voice").await;
    assert_eq!(v["sends"]["main"], false, "{v}");
    server.shutdown().await.unwrap();
}

/// The desk's IEM mixes from `GET /cantor`: id → its channels.
async fn mixes(addr: SocketAddr) -> Vec<(String, Value)> {
    let st = get_json(addr, "/api/v1/cantor").await;
    st["desk"]["settings"]["iem_mixes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|m| (m["id"].as_str().unwrap().to_string(), m["channels"].clone()))
        .collect()
}

/// The `talk` command (as the engineer's PC sends it).
async fn talk(addr: SocketAddr, body: Value) -> Resp {
    local(
        addr,
        "PATCH",
        "/api/v1/cantor",
        Some(json!({"commands": [{"cmd": "talk", "body": body}]})),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn talk_reaches_the_in_ears_through_the_desks_talkback_and_leaves_the_mixes_alone() {
    let (_fx, server) = start_voice("cantor-voice-talk", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    for name in ["Drums", "Keys"] {
        ok(
            &local(
                addr,
                "PATCH",
                "/api/v1/cantor",
                Some(json!({"commands": [{"cmd": "iem_mix_add", "body": {"name": name}}]})),
            )
            .await,
            200,
            "a mix",
        );
    }
    let before = mixes(addr).await;
    assert_eq!(before.len(), 2, "{before:?}");
    let talkback = |st: &Value| st["desk"]["settings"]["talkback"].clone();

    // Into the in-ears: the desk's talkback to every mix, at the level asked; no mix changes.
    let st = ok(
        &talk(
            addr,
            json!({"on": true, "wedges": false, "room": false, "in_ears": true, "iem_db": -2, "iem_dim_db": -12}),
        )
        .await,
        200,
        "talk into the in-ears",
    );
    let tb = talkback(&st);
    assert_eq!(tb["on"], true, "{tb}");
    assert_eq!(tb["to_iem"], true, "{tb}");
    assert!(
        tb["iem_mixes"].as_array().is_none_or(|a| a.is_empty()),
        "every mix: {tb}"
    );
    assert_eq!(tb["iem_db"].as_f64(), Some(-2.0), "{tb}");
    assert_eq!(tb["iem_dim_db"].as_f64(), Some(-12.0), "{tb}");
    assert_eq!(mixes(addr).await, before);
    // Released: off, the mixes as they were.
    let st = ok(&talk(addr, json!({"on": false})).await, 200, "released");
    assert_eq!(talkback(&st)["on"], false);
    assert_eq!(mixes(addr).await, before);

    // To a phone that listens to no mix: said (409), the in-ears not reached.
    let (phone, _) = paired(addr, "Phone").await;
    let r = talk(
        addr,
        json!({"on": true, "in_ears": false, "devices": [phone]}),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        String::from_utf8_lossy(&r.body).contains("not listening"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(talkback(&st)["to_iem"], false, "{}", talkback(&st));
    ok(
        &talk(addr, json!({"on": false, "devices": []})).await,
        200,
        "released",
    );
    assert_eq!(mixes(addr).await, before);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_pair_and_mute_admins_set_the_channel_up() {
    let (_fx, server) = start_voice("cantor-voice-roles", false).await;
    let addr = server.addr;
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Booth"})),
    )
    .await;
    let key = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    let k = Some(key.as_str());
    // Unpaired: nothing but the phone's own routes.
    assert_eq!(
        call(addr, "GET", "/api/v1/cantor/voice", None, None)
            .await
            .status,
        401
    );
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/cantor/voice/enrol",
            None,
            Some(json!({"code": "AAAAA-AAAAA"}))
        )
        .await
        .status,
        403,
        "the phone's enrolment needs no key"
    );
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/cantor",
            k,
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "Cantor on",
    );
    operator_pcs(addr, k).await;
    // An operator: no channel setup, no latency mode.
    let r = call(
        addr,
        "PUT",
        "/api/v1/cantor/voice/setup",
        k,
        Some(json!({"latency": "datagram"})),
    )
    .await;
    assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    // An unlocked admin session sets it up.
    let admin = unlocked(addr, &key).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let r = call(
            addr,
            "PUT",
            "/api/v1/cantor/voice/setup",
            Some(&admin),
            Some(json!({"latency": "datagram", "deskChannel": 7})),
        )
        .await;
        if r.status == 200 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // The operator pairs, names, mutes, sends and archives.
    let p = ok(
        &call(addr, "POST", "/api/v1/cantor/voice/devices", k, None).await,
        200,
        "an operator adds a phone",
    );
    let id = p["device"]["id"].as_str().unwrap().to_string();
    let path = format!("/api/v1/cantor/voice/devices/{id}");
    ok(
        &call(
            addr,
            "PATCH",
            &path,
            k,
            Some(json!({"name": "Bass", "muted": true})),
        )
        .await,
        200,
        "an operator names and mutes",
    );
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/cantor/voice/sends",
            k,
            Some(json!({"aux": [2], "main": false, "stream": false})),
        )
        .await,
        200,
        "an operator sends to an aux",
    );
    ok(
        &call(addr, "POST", &format!("{path}/archive"), k, None).await,
        200,
        "an operator archives",
    );
    let v = ok(
        &call(addr, "GET", "/api/v1/cantor/voice", k, None).await,
        200,
        "read",
    );
    assert_eq!(v["latency"], "datagram", "{v}");
    assert_eq!(device(&v, &id).unwrap()["state"], "archived", "{v}");
    server.shutdown().await.unwrap();
}

// ---- measurements (by hand) --------------------------------------------------------------------

/// A Voice client on this server's Voice (`credential`: a site token, or the link's API key for
/// the desk's stand-in listener), its events into a channel.
fn voice_client(
    info: &Value,
    credential: &str,
    listen: bool,
) -> (
    idn_voice_client::Client,
    std::sync::mpsc::Receiver<(Instant, idn_voice_client::Event)>,
) {
    let mut cfg = idn_voice_client::Config::from_voice_info(&info.to_string(), credential)
        .expect("a Voice configuration");
    cfg.listen = listen;
    let (tx, rx) = std::sync::mpsc::channel();
    let c = idn_voice_client::Client::connect(cfg, move |e| {
        let _ = tx.send((Instant::now(), e));
    })
    .expect("the Voice client");
    (c, rx)
}

fn wait_for(
    rx: &std::sync::mpsc::Receiver<(Instant, idn_voice_client::Event)>,
    what: &str,
    pred: impl Fn(&idn_voice_client::Event) -> bool,
) -> Instant {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok((t, e)) if pred(&e) => return t,
            Ok(_) => {}
            Err(_) => panic!("{what}: not within 20 s"),
        }
    }
}

/// From the phone's microphone to the listener's speaker (IDN Voice's client library on both
/// ends, loopback), in each latency mode; and from the operator's mute to the phone's talk
/// ending.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, run by hand"]
async fn measure_talkback_delay_and_mute() {
    let (_fx, server) = start_voice("cantor-voice-measure", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    let (id, credential) = paired(addr, "Measuring phone").await;
    let (_, api_key) = server.shared.site.voice_admin().expect("Voice's API");
    let mut report = Vec::new();
    for mode in ["standard", "low", "datagram"] {
        ok(
            &local(
                addr,
                "PUT",
                "/api/v1/cantor/voice/setup",
                Some(json!({"latency": mode})),
            )
            .await,
            200,
            "the mode",
        );
        let s = ok(&session(addr, &credential).await, 200, "the session");
        let info = s["voice"].clone();
        let token = s["voiceToken"].as_str().unwrap().to_string();
        let key = api_key.clone();
        let line = tokio::task::spawn_blocking(move || {
            let (listener, lrx) = voice_client(&info, &key, true);
            wait_for(&lrx, "the listener's hello", |e| {
                matches!(e, idn_voice_client::Event::Hello { .. })
            });
            let (phone, prx) = voice_client(&info, &token, false);
            wait_for(&prx, "the phone's hello", |e| {
                matches!(e, idn_voice_client::Event::Hello { .. })
            });
            let ch = phone.channel_id("Band talkback").expect("the channel");
            listener.join(ch, None);
            phone.join(ch, None);
            wait_for(&prx, "the phone joined", |e| {
                matches!(e, idn_voice_client::Event::Joined { .. })
            });
            std::thread::sleep(Duration::from_millis(500));
            let mut delays = Vec::new();
            let mut talking_stats = None;
            for _ in 0..5 {
                phone.talk_start(ch);
                // Silence first (the talk set up), then a tone; the listener pulls in real time.
                let started = Instant::now();
                let frame = 480; // 10 ms
                let mut sent_tone = None;
                let mut heard = None;
                let mut buf = vec![0f32; frame];
                let mut n = 0u32;
                while started.elapsed() < Duration::from_secs(3) && heard.is_none() {
                    let tone = n >= 50; // after 0.5 s
                    let pcm: Vec<f32> = (0..frame)
                        .map(|i| {
                            if tone {
                                0.5 * ((i as f32) * 2.0 * std::f32::consts::PI * 1000.0 / 48_000.0)
                                    .sin()
                            } else {
                                0.0
                            }
                        })
                        .collect();
                    if tone && sent_tone.is_none() {
                        sent_tone = Some(Instant::now());
                    }
                    phone.push_mic_f32(&pcm, 48_000).unwrap();
                    listener.pull_speaker_f32(&mut buf);
                    if sent_tone.is_some() && buf.iter().any(|x| x.abs() > 0.1) {
                        heard = Some(Instant::now());
                    }
                    n += 1;
                    let next = started + Duration::from_millis(10 * u64::from(n));
                    std::thread::sleep(next.saturating_duration_since(Instant::now()));
                }
                // While still talking: each side's transport, mode, frame and buffer.
                talking_stats = Some((phone.stats(), listener.stats()));
                phone.talk_stop();
                if let (Some(a), Some(b)) = (sent_tone, heard) {
                    delays.push(b.duration_since(a).as_millis() as u64);
                }
                std::thread::sleep(Duration::from_millis(600));
                // Drain what's left in the listener.
                for _ in 0..100 {
                    listener.pull_speaker_f32(&mut buf);
                }
            }
            phone.close();
            listener.close();
            let (p, l) = talking_stats.unwrap_or_default();
            format!(
                "{mode}: phone → listener {delays:?} ms; phone: {:?} {:?} {} ms frames, {} datagrams out; listener: {:?}, buffered {} ms (target {}), {} datagrams in, lost {}",
                p.transport,
                p.latency,
                p.frame_ms,
                p.datagrams_out,
                l.transport,
                l.buffered_ms,
                l.target_ms,
                l.datagrams_in,
                l.lost
            )
        })
        .await
        .unwrap();
        eprintln!("MEASURE {line}");
        report.push(line);
    }

    // Mute → the talk ending, standard mode, five times.
    ok(
        &local(
            addr,
            "PUT",
            "/api/v1/cantor/voice/setup",
            Some(json!({"latency": "standard"})),
        )
        .await,
        200,
        "standard",
    );
    let mut ends = Vec::new();
    for _ in 0..5 {
        let s = ok(&session(addr, &credential).await, 200, "the session");
        let info = s["voice"].clone();
        let token = s["voiceToken"].as_str().unwrap().to_string();
        let (phone, prx, ch) = tokio::task::spawn_blocking(move || {
            let (phone, prx) = voice_client(&info, &token, false);
            wait_for(&prx, "hello", |e| {
                matches!(e, idn_voice_client::Event::Hello { .. })
            });
            let ch = phone.channel_id("Band talkback").expect("the channel");
            phone.join(ch, None);
            wait_for(&prx, "joined", |e| {
                matches!(e, idn_voice_client::Event::Joined { .. })
            });
            phone.talk_start(ch);
            wait_for(&prx, "talking", |e| {
                matches!(e, idn_voice_client::Event::Talk { on: true, .. })
            });
            (phone, prx, ch)
        })
        .await
        .unwrap();
        let _ = ch;
        let feeding = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (f, p2) = (feeding.clone(), std::sync::Arc::new(phone));
        let p3 = p2.clone();
        let feeder = std::thread::spawn(move || {
            let pcm = vec![0.2f32; 480];
            while f.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = p3.push_mic_f32(&pcm, 48_000);
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let t0 = Instant::now();
        ok(
            &local(
                addr,
                "PATCH",
                &format!("/api/v1/cantor/voice/devices/{id}"),
                Some(json!({"muted": true})),
            )
            .await,
            200,
            "mute",
        );
        let answered = t0.elapsed().as_millis() as u64;
        let t1 = tokio::task::spawn_blocking(move || {
            wait_for(&prx, "the talk ending", |e| {
                matches!(e, idn_voice_client::Event::Talk { on: false, .. })
                    || matches!(e, idn_voice_client::Event::Left { .. })
            })
        })
        .await
        .unwrap();
        ends.push((answered, t1.duration_since(t0).as_millis() as u64));
        feeding.store(false, std::sync::atomic::Ordering::Relaxed);
        feeder.join().unwrap();
        p2.close();
        ok(
            &local(
                addr,
                "PATCH",
                &format!("/api/v1/cantor/voice/devices/{id}"),
                Some(json!({"muted": false})),
            )
            .await,
            200,
            "unmute",
        );
    }
    let line = format!("mute → talk ended at the phone: [(API answered ms, talk off ms)] {ends:?}");
    eprintln!("MEASURE {line}");
    report.push(line);
    std::fs::write(
        std::env::var("VESPER_MEASURE_OUT").unwrap_or_else(|_| "/dev/null".into()),
        report.join("\n"),
    )
    .ok();
    server.shutdown().await.unwrap();
}
