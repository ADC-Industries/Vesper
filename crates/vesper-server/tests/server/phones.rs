//! The site's phones (`/api/v1/phones…`): added with a code (a wrong one refused, too many
//! counted), named, archived, brought back, given a new code, expired, removed; what a phone's
//! credential opens (its session) and what not (everything else); a session with the sound desk
//! off; who may do what; and, with the server's programs apart, a phone that pairs while the
//! desk program is away. Synthetic names only. What the desk gives a phone: `cantor_voice.rs`,
//! `cantor_iem.rs`.

use crate::cantor_voice::{local, set_up, start_voice};
use crate::common::*;
use crate::site::{call, ok, operator_pcs, unlocked};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

const PHONES: &str = "/api/v1/phones";

/// A new phone's pairing, as the trusted local machine.
async fn added(addr: SocketAddr) -> Value {
    ok(&local(addr, "POST", PHONES, None).await, 200, "add a phone")
}

async fn enrol(addr: SocketAddr, code: &str) -> Resp {
    let body = json!({"code": code, "model": "Test phone / Android"});
    local(addr, "POST", "/api/v1/phones/enrol", Some(body)).await
}

/// A phone added and paired: (its id, its credential).
pub(crate) async fn paired(addr: SocketAddr) -> (String, String) {
    let p = added(addr).await;
    let id = p["phone"]["id"].as_str().unwrap().to_string();
    let e = ok(
        &enrol(addr, p["code"].as_str().unwrap()).await,
        200,
        "enrol",
    );
    assert_eq!(e["phoneId"], id.as_str());
    (id, e["credential"].as_str().unwrap().to_string())
}

/// The phone's request for its session.
pub(crate) async fn session(addr: SocketAddr, credential: &str) -> Resp {
    let bearer = format!("Bearer {credential}");
    let headers = [("Authorization", bearer.as_str())];
    http(addr, "POST", "/api/v1/phones/session", &headers, None).await
}

/// `POST /phones/{id}/{what}` as the trusted local machine.
pub(crate) async fn act(addr: SocketAddr, id: &str, what: &str) -> Resp {
    local(addr, "POST", &format!("{PHONES}/{id}/{what}"), None).await
}

/// Phone `id` in the site's list (`null`: gone).
async fn listed(addr: SocketAddr, id: &str) -> Value {
    let all = get_json(addr, PHONES).await;
    let all = all.as_array().unwrap();
    let p = all.iter().find(|p| p["id"] == id).cloned();
    p.unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_with_the_site_and_has_a_session_without_a_desk() {
    let (_fx, server) = start_voice("phones-pair", true).await;
    let addr = server.addr;
    let p = added(addr).await;
    let id = p["phone"]["id"].as_str().unwrap().to_string();
    assert_eq!(p["phone"]["state"], "pending", "{p}");
    assert_eq!(p["phone"]["name"], "New phone 1", "{p}");
    let code = p["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 11, "XXXXX-XXXXX: {code}");
    assert!(p["qrSvg"].as_str().unwrap().starts_with("<svg"), "{p}");
    let link = p["link"].as_str().unwrap();
    assert!(
        link.starts_with("vesper-herald://pair?server=") && link.ends_with(&code.replace('-', "")),
        "{link}"
    );

    // The code works once, in any case, without its dash.
    let typed = code.to_lowercase().replace('-', "");
    let e = ok(&enrol(addr, &typed).await, 200, "enrol");
    let credential = e["credential"].as_str().unwrap().to_string();
    assert!(credential.starts_with(&format!("vph1.{id}.")), "{e}");
    assert_eq!(enrol(addr, &typed).await.status, 403, "a used code");
    let d = listed(addr, &id).await;
    assert_eq!(d["state"], "active", "{d}");
    assert_eq!(d["model"], "Test phone / Android", "{d}");
    assert!(d["pairedMs"].is_u64() && d["lastSeenMs"].is_u64(), "{d}");
    // The desk is off: what it gives isn't known, and the session says there is no mix.
    assert_eq!(
        (&d["mixes"], &d["connected"]),
        (&Value::Null, &json!(false))
    );
    let s = ok(&session(addr, &credential).await, 200, "a session");
    assert_eq!(s["user"], format!("phone:{id}"), "{s}");
    assert_eq!(
        s["desk"],
        json!({"running": false, "muted": false, "mixes": []}),
        "{s}"
    );
    assert!(!s["voiceToken"].as_str().unwrap().is_empty(), "{s}");
    assert!(s["expiresMs"].as_u64().unwrap() > 0, "{s}");
    let pem = s["siteCa"].as_str().unwrap();
    assert!(pem.contains("BEGIN CERTIFICATE"), "{s}");
    assert_eq!(s["siteCaFingerprint"].as_str().unwrap().len(), 64, "{s}");

    // Named; the audit has it all, and never a code or a credential.
    let path = format!("{PHONES}/{id}");
    let d = local(addr, "PATCH", &path, Some(json!({"name": " Drummer "}))).await;
    assert_eq!(ok(&d, 200, "name it")["name"], "Drummer");
    for bad in [json!({"name": "  "}), json!({"mixes": []})] {
        assert_eq!(local(addr, "PATCH", &path, Some(bad)).await.status, 400);
    }
    let log = get_json(addr, "/api/v1/site/audit").await.to_string();
    for action in ["phone/add", "phone/pair", "phone/update"] {
        assert!(log.contains(action), "{action}: {log}");
    }
    let secret = credential.rsplit('.').next().unwrap();
    assert!(!log.contains(secret) && !log.contains(&code), "{log}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_codes_are_counted_and_then_refused() {
    let (_fx, server) = start_voice("phones-codes", true).await;
    let addr = server.addr;
    let p = added(addr).await;
    for _ in 0..protocol::PHONE_ENROL_PER_MINUTE {
        let r = enrol(addr, "ZZZZZ-ZZZZZ").await;
        assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    }
    let r = enrol(addr, p["code"].as_str().unwrap()).await;
    assert_eq!(r.status, 429, "{}", String::from_utf8_lossy(&r.body));
    server.shutdown().await.unwrap();
}

/// A paired phone's credential opens its session and nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_phones_credential_opens_nothing_but_its_session() {
    let (_fx, server) = start_voice("phones-gate", false).await;
    let addr = server.addr;
    let body = json!({"code": server.pairing_code(), "clientName": "Booth"});
    let r = call(addr, "POST", "/api/v1/pair", None, Some(body)).await;
    let key = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    let p = ok(
        &call(addr, "POST", PHONES, Some(&key), None).await,
        200,
        "add",
    );
    let e = enrol(addr, p["code"].as_str().unwrap()).await;
    let credential = ok(&e, 200, "enrol")["credential"]
        .as_str()
        .unwrap()
        .to_string();
    ok(&session(addr, &credential).await, 200, "its session");
    let id = p["phone"]["id"].as_str().unwrap();
    for (method, path) in [
        ("GET", "/api/v1/state".to_string()),
        ("GET", "/api/v1/site".into()),
        ("GET", PHONES.into()),
        ("POST", PHONES.into()),
        ("PATCH", format!("{PHONES}/{id}")),
        ("POST", format!("{PHONES}/{id}/code")),
        ("DELETE", format!("{PHONES}/{id}")),
        ("GET", "/api/v1/cantor".into()),
        ("PATCH", "/api/v1/cantor".into()),
        ("GET", "/api/v1/cantor/voice".into()),
        ("PATCH", format!("/api/v1/cantor/voice/devices/{id}")),
    ] {
        let r = call(addr, method, &path, Some(&credential), None).await;
        assert_eq!(r.status, 401, "{method} {path}");
    }
    // Nor is a key of the site, or nothing, a phone's credential.
    for not in [
        key.as_str(),
        "",
        "vph1.nope.nope",
        &format!("{credential}x"),
    ] {
        assert_eq!(session(addr, not).await.status, 401, "{not}");
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_archived_brought_back_given_a_new_code_and_removed() {
    let (_fx, server) = start_voice("phones-ends", true).await;
    let addr = server.addr;
    let (id, first) = paired(addr).await;
    let path = format!("{PHONES}/{id}");
    assert_eq!(act(addr, &id, "reactivate").await.status, 409, "it is on");

    // Archived: its credential is refused; back with the same one.
    let d = ok(&act(addr, &id, "archive").await, 200, "archive");
    assert_eq!(d["state"], "archived", "{d}");
    assert_eq!(session(addr, &first).await.status, 401);
    let d = ok(&act(addr, &id, "reactivate").await, 200, "reactivate");
    assert_eq!(d["state"], "active", "{d}");
    ok(&session(addr, &first).await, 200, "the same credential");

    // A new code: the credential from before is refused for good.
    let p = ok(&act(addr, &id, "code").await, 200, "a new code");
    assert_eq!(p["phone"]["state"], "pending", "{p}");
    assert!(p["phone"]["pairedMs"].is_u64(), "it paired before: {p}");
    assert_eq!(session(addr, &first).await.status, 401);
    let e = enrol(addr, p["code"].as_str().unwrap()).await;
    let second = ok(&e, 200, "enrol again")["credential"].clone();
    ok(
        &session(addr, second.as_str().unwrap()).await,
        200,
        "the new credential",
    );
    assert_eq!(session(addr, &first).await.status, 401);

    // One archived before it paired has no credential to turn on.
    let never = added(addr).await["phone"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(&act(addr, &never, "archive").await, 200, "archive it");
    let r = act(addr, &never, "reactivate").await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));

    assert_eq!(local(addr, "DELETE", &path, None).await.status, 204);
    assert_eq!(session(addr, second.as_str().unwrap()).await.status, 401);
    assert_eq!(listed(addr, &id).await, Value::Null);
    assert_eq!(local(addr, "DELETE", &path, None).await.status, 404);
    assert_eq!(act(addr, &id, "archive").await.status, 404);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passed_expiry_archives_or_removes() {
    let (_fx, server) = start_voice("phones-expiry", true).await;
    let addr = server.addr;
    let (a, a_cred) = paired(addr).await;
    let (b, b_cred) = paired(addr).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    for (id, then) in [(&a, "archive"), (&b, "delete")] {
        let body = json!({"expiresMs": now + 300, "onExpiry": then});
        let r = local(addr, "PATCH", &format!("{PHONES}/{id}"), Some(body)).await;
        assert_eq!(ok(&r, 200, "an expiry")["onExpiry"], then);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while listed(addr, &a).await["state"] != "archived" || !listed(addr, &b).await.is_null() {
        assert!(Instant::now() < deadline, "the expiry");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for c in [&a_cred, &b_cred] {
        assert_eq!(session(addr, c).await.status, 401);
    }
    // Back on: the passed expiry is taken off, or it would end again at once.
    let d = ok(&act(addr, &a, "reactivate").await, 200, "reactivate");
    assert!(d.get("expiresMs").is_none(), "{d}");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    ok(&session(addr, &a_cred).await, 200, "still on");
    server.shutdown().await.unwrap();
}

/// Operators add a phone (with its name) and renew its code until it pairs; everything else about
/// it is the admins'. What the desk gives it is the operators'.
#[tokio::test(flavor = "multi_thread")]
async fn operators_add_a_phone_and_admins_do_the_rest() {
    let (_fx, server) = start_voice("phones-roles", false).await;
    let addr = server.addr;
    let body = json!({"code": server.pairing_code(), "clientName": "Booth"});
    let r = call(addr, "POST", "/api/v1/pair", None, Some(body)).await;
    let key = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    let k = Some(key.as_str());
    operator_pcs(addr, k).await;
    let admin = unlocked(addr, &key).await;
    let ad = Some(admin.as_str());

    let r = call(addr, "POST", PHONES, k, Some(json!({"name": "Bass"}))).await;
    let p = ok(&r, 200, "an operator adds one");
    assert_eq!(p["phone"]["name"], "Bass", "{p}");
    let path = format!("{PHONES}/{}", p["phone"]["id"].as_str().unwrap());
    let name = |n: &str| Some(json!({ "name": n }));
    let r = call(addr, "POST", &format!("{path}/code"), k, None).await;
    let p = ok(&r, 200, "renews its code");
    let refused = |r: Resp, what: &str| assert_eq!(r.status, 403, "{what}");
    ok(
        &enrol(addr, p["code"].as_str().unwrap()).await,
        200,
        "it pairs",
    );

    refused(call(addr, "PATCH", &path, k, name("Mine")).await, "a name");
    for what in ["archive", "reactivate", "code"] {
        let r = call(addr, "POST", &format!("{path}/{what}"), k, None).await;
        refused(r, what);
    }
    refused(call(addr, "DELETE", &path, k, None).await, "removing");
    ok(&call(addr, "GET", PHONES, k, None).await, 200, "the list");
    let of = format!(
        "/api/v1/cantor/voice/devices/{}",
        p["phone"]["id"].as_str().unwrap()
    );
    let r = call(addr, "PATCH", &of, k, Some(json!({"muted": true}))).await;
    assert_eq!(ok(&r, 200, "mute")["devices"][0]["muted"], true);

    ok(
        &call(addr, "PATCH", &path, ad, name("Bass 2")).await,
        200,
        "an admin names it",
    );
    let r = call(addr, "POST", &format!("{path}/archive"), ad, None).await;
    ok(&r, 200, "an admin archives");
    let r = call(addr, "DELETE", &path, ad, None).await;
    assert_eq!(r.status, 204, "an admin removes");
    server.shutdown().await.unwrap();
}

/// The phones are kept over a restart, and what the desk gave them.
#[tokio::test(flavor = "multi_thread")]
async fn the_phones_and_their_mixes_are_there_after_a_restart() {
    let (fx, server) = start_voice("phones-kept", true).await;
    let addr = server.addr;
    set_up(addr, None).await;
    let mix = json!({"commands": [{"cmd": "iem_mix_add", "body": {"name": "Drums"}}]});
    ok(
        &local(addr, "PATCH", "/api/v1/cantor", Some(mix)).await,
        200,
        "a mix",
    );
    let (id, credential) = paired(addr).await;
    let of = format!("/api/v1/cantor/voice/devices/{id}");
    let given = Some(json!({"mixes": ["drums"]}));
    ok(&local(addr, "PATCH", &of, given).await, 200, "its mix");
    let d = listed(addr, &id).await;
    assert_eq!(
        d["mixes"],
        json!([{"mix": "drums", "name": "Drums"}]),
        "{d}"
    );
    server.shutdown().await.unwrap();

    let server = crate::cantor_voice::start_voice_in(&fx, true).await;
    let addr = server.addr;
    // (The desk joins the site and takes its phones a moment after the start.)
    let deadline = Instant::now() + Duration::from_secs(30);
    let s = loop {
        let r = session(addr, &credential).await;
        if r.status == 200 && r.json()["desk"]["running"] == true {
            break r.json();
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            String::from_utf8_lossy(&r.body)
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(s["desk"]["mixes"][0]["mix"], "drums", "{s}");
    // Removed from the site: the desk forgets it, its mix too.
    let r = local(addr, "DELETE", &format!("{PHONES}/{id}"), None).await;
    assert_eq!(r.status, 204);
    while get_json(addr, "/api/v1/cantor/voice").await["devices"] != json!([]) {
        assert!(Instant::now() < deadline, "the desk hears of it");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let kept = fx.dir.join("machine/cantor.json");
    let kept = || std::fs::read_to_string(&kept).unwrap();
    while kept().contains(&id) {
        assert!(Instant::now() < deadline, "{}", kept());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    server.shutdown().await.unwrap();
}

/// With the server's programs apart, the desk program hears of the site's phones, and at once
/// when one ends. (No Site Manager here, its ports are the machine's one: the phones are kept
/// ones, and what changes is an expiry that passes.)
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_desk_program_follows_the_sites_phones() {
    use crate::programs::{Vesper, ask};
    let fx = fixture("phones-programs");
    let machine = fx.dir.join("machine");
    std::fs::create_dir_all(&machine).unwrap();
    let ends = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 12_000;
    let phones = json!({
        "drummer": {"name": "Drummer", "state": "active", "createdMs": 1},
        "visitor": {"name": "Visitor", "state": "active", "createdMs": 1,
                    "expiresMs": ends, "onExpiry": "delete"},
    });
    let given =
        json!({"drummer": {"muted": true}, "visitor": {"muted": true}, "gone": {"muted": true}});
    let write = |file: &str, v: Value| std::fs::write(machine.join(file), v.to_string()).unwrap();
    write("site.json", json!({ "phones": phones }));
    write(
        "cantor.json",
        json!({"enabled": true, "voice": {"phones": given}}),
    );
    let v = Vesper::start_in(fx, "phones-programs", &[]).await;
    let kept = || std::fs::read_to_string(v.fx.dir.join("machine/cantor.json")).unwrap();
    let names = |all: &Value| -> Vec<String> {
        let all = all.as_array().cloned().unwrap_or_default();
        all.iter()
            .map(|p| p["name"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    let desk = async || {
        ask(v.addr, "/api/v1/cantor/voice")
            .await
            .unwrap_or_default()["devices"]
            .clone()
    };

    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let d = desk().await;
        if d[0]["name"] == "Drummer" && d[0]["muted"] == true && !kept().contains("gone") {
            break;
        }
        assert!(Instant::now() < end, "{d} {}", kept());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Known to the site first, then to the desk, which forgets what it gave it.
    while names(&ask(v.addr, PHONES).await.unwrap_or_default()) != ["Drummer"] {
        assert!(Instant::now() < end, "the visitor's phone ends");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let t0 = Instant::now();
    while names(&desk().await) != ["Drummer"] || kept().contains("visitor") {
        assert!(t0.elapsed() < Duration::from_secs(5), "{}", kept());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    eprintln!(
        "PHONES removed from the site → forgotten by the desk program: {:.0?}",
        t0.elapsed()
    );
    assert!(kept().contains("drummer"), "{}", kept());
}
