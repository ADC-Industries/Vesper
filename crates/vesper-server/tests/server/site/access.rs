//! Site access and pairing (README, "Site access and pairing"):
//!
//! - codes carry a role: a minted code works once and gives its role; the rolling code gives
//!   admin until the site is set up, operator after, and admins read it remotely;
//! - one row per PC: a Launcher's pairing makes its machine key and its PC's Oriel key (a
//!   display box only its machine key); Remove revokes every key of the row; a rename renames
//!   its keys (IDN's `api_key_rename`), a key that can't be renamed never holding it up;
//! - the admin password: set by an admin with the current one, reset only on the server
//!   machine (trusted, or a machine request under `--no-trust-localhost`), audited;
//! - signing in with the admin password from a computer that isn't paired: nothing sent says
//!   it, no PC or key is made, wrong ones lock out, and it ends with a new password;
//! - the set-up flag: the first PC paired holds the setup, others are told who does; take over;
//!   finish it once;
//! - the server machine's Launcher, for admins: its products, a restart passed on, and
//!   uninstalling the Vesper server only from the server machine itself.

use super::*;
use axum::Router;
use axum::extract::{Path as AxPath, State};
use axum::routing::{get, post};
use std::sync::Mutex;

/// Pairs with `code` (the rolling code when `None`): the whole answer.
async fn pair_with(addr: SocketAddr, name: &str, code: &str, extra: Value) -> Resp {
    let mut body = json!({"code": code, "clientName": name});
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        b.extend(e.clone());
    }
    http(addr, "POST", "/api/v1/pair", &[], Some(body)).await
}

async fn status_of(addr: SocketAddr, key: &str) -> u16 {
    call(addr, "GET", "/api/v1/state", Some(key), None)
        .await
        .status
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn codes_carry_a_role_and_the_rolling_code_gives_operator_once_set_up() {
    let fx = fixture("site-access-codes");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    // The rolling code: admin while the site isn't set up.
    let c = get_json_auth(addr, "/api/v1/site/pairing-code", None).await;
    assert_eq!(
        (&c["role"], &c["kind"]),
        (&json!("admin"), &json!("rolling"))
    );
    let r = pair_with(addr, "Booth", &server.pairing_code(), json!({})).await;
    let booth = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    assert_eq!(r.json()["role"], "admin");

    // Minted codes: one-time, each with its role, listed for admins, taken back.
    let mint = |role: &'static str| {
        let booth = booth.clone();
        async move {
            ok(
                &call(
                    addr,
                    "POST",
                    "/api/v1/site/pairing-codes",
                    Some(&booth),
                    Some(json!({"role": role})),
                )
                .await,
                201,
                "mint",
            )
        }
    };
    let op = mint("operator").await;
    let adm = mint("admin").await;
    let gone = mint("operator").await;
    assert_eq!(
        (&op["kind"], &op["role"]),
        (&json!("minted"), &json!("operator"))
    );
    assert!(op["expiresInSeconds"].as_u64().unwrap() > 590, "{op}");
    let listed = get_json_auth(addr, "/api/v1/site/pairing-codes", Some(&booth)).await;
    assert_eq!(listed.as_array().unwrap().len(), 3, "{listed}");
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/pairing-codes/{}", gone["id"]),
            Some(&booth),
            None,
        )
        .await,
        204,
        "taken back",
    );
    let listed = get_json_auth(addr, "/api/v1/site/pairing-codes", Some(&booth)).await;
    assert!(
        !listed.to_string().contains(gone["code"].as_str().unwrap()),
        "taken back: {listed}"
    );
    let rolling = server.pairing_code();
    let r = pair_with(addr, "Stage", op["code"].as_str().unwrap(), json!({})).await;
    assert_eq!(ok(&r, 200, "operator code")["role"], "operator");
    assert_eq!(server.pairing_code(), rolling, "the rolling code stays");
    let r = pair_with(addr, "Again", op["code"].as_str().unwrap(), json!({})).await;
    assert_eq!(r.status, 401, "one-time");
    let r = pair_with(addr, "Office", adm["code"].as_str().unwrap(), json!({})).await;
    assert_eq!(ok(&r, 200, "admin code")["role"], "admin");
    assert!(
        get_json_auth(addr, "/api/v1/site/pairing-codes", Some(&booth))
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;
    let role = |name: &str| {
        pcs.as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .map(|p| p["role"].clone())
            .unwrap_or_default()
    };
    assert_eq!(
        (role("Booth"), role("Stage"), role("Office")),
        (json!("admin"), json!("operator"), json!("admin"))
    );

    // Set up: the rolling code gives operator now.
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/setup",
            None,
            Some(json!({"access": "open"})),
        )
        .await,
        200,
        "set up",
    );
    let c = get_json_auth(addr, "/api/v1/site/pairing-code", Some(&booth)).await;
    assert_eq!(c["role"], "operator", "{c}");
    let r = pair_with(addr, "Lobby", &server.pairing_code(), json!({})).await;
    assert_eq!(ok(&r, 200, "pair")["role"], "operator");

    // Operators read neither code list (operatorPcs, every PC an operator).
    operator_pcs(addr, None).await;
    for path in ["/api/v1/site/pairing-code", "/api/v1/site/pairing-codes"] {
        assert_eq!(
            call(addr, "GET", path, Some(&booth), None).await.status,
            403,
            "{path}"
        );
    }
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=200", None).await;
    assert!(audit_has(
        &audit,
        "pairing_code/mint",
        |e| e["detail"]["role"] == "admin" && e["client"] == "Oriel – Booth"
    ));
    assert!(audit_has(&audit, "pairing_code/cancel", |e| e["ok"] == true));
    assert!(audit_has(&audit, "setup/done", |e| e["client"] == "server machine"));
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_that_cant_be_renamed_never_holds_up_its_pcs_rename() {
    let fx = fixture("site-access-pc-rename");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let booth = pair(&server, "Booth").await;
    let adm = Some(booth.as_str());
    let r = pair_with(addr, "Laptop", &server.pairing_code(), json!({})).await;
    let laptop = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    let key = idn_open_protocol::trust::token::peek(&laptop)
        .unwrap()
        .sub
        .strip_prefix("key:")
        .unwrap()
        .to_string();
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", adm).await;
    let id = pcs
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Laptop")
        .unwrap_or_else(|| panic!("{pcs}"))["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Its key revoked in the Site Manager behind the row's back (the row still names it until
    // the keys are next read): IDN refuses to rename a revoked key.
    let site = server.shared.site.clone();
    let k = key.clone();
    tokio::task::spawn_blocking(move || site.revoke_key_as_server(&k))
        .await
        .unwrap()
        .unwrap();
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/site/pcs/{id}"),
        adm,
        Some(json!({"name": "Laptop 2"})),
    )
    .await;
    let row = ok(&r, 200, "renamed anyway");
    assert_eq!(row["name"], "Laptop 2", "{row}");
    let kept = row["keysNotRenamed"]
        .as_array()
        .expect("said in the answer");
    assert_eq!(kept.len(), 1, "{row}");
    assert!(
        kept[0].as_str().unwrap().starts_with(&format!("{key}: ")),
        "{row}"
    );
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=50", adm).await;
    assert!(
        audit_has(&audit, "pc/update", |e| e["ok"] == true
            && e["detail"]["keysNotRenamed"][0] == kept[0]),
        "{audit}"
    );
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launchers_pc_gets_its_keys_and_remove_revokes_them_all() {
    let fx = fixture("site-access-pcs");
    // Not trusting its machine: a revoked key is nobody (never the server machine).
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let booth = pair(&server, "Booth").await;
    let adm = Some(booth.as_str());
    let machine = "6d6f636b-0000-4000-8000-0000000000a1";
    let r = pair_with(
        addr,
        "Lobby PC",
        &server.pairing_code(),
        json!({"launcher": machine}),
    )
    .await;
    let got = ok(&r, 200, "a Launcher pairs");
    assert_eq!(got["pcId"], machine);
    let launcher = got["token"].as_str().unwrap().to_string();
    let app_key = |app: &str, what: &str| {
        got["appKeys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["app"] == app)
            .unwrap_or_else(|| panic!("{app} in {got}"))["key"][what]
            .as_str()
            .unwrap()
            .to_string()
    };
    let oriel = app_key("oriel", "token");
    let transept = app_key("transept", "token");
    let claims = idn_open_protocol::trust::token::peek(&oriel).unwrap();
    assert_eq!(claims.engine, "app:vesper");
    assert_eq!(claims.name, "Oriel – Lobby PC", "keys named per PC and app");
    let claims = idn_open_protocol::trust::token::peek(&transept).unwrap();
    assert_eq!(claims.engine, "app:vesper");
    assert_eq!(
        claims.name, "Transept – Lobby PC",
        "keys named per PC and app"
    );
    assert_eq!(
        idn_open_protocol::trust::token::peek(&launcher)
            .unwrap()
            .name,
        "Vesper Launcher – Lobby PC"
    );
    // The Oriel key is Oriel's; the Launcher's only reaches its own routes.
    assert_eq!(status_of(addr, &oriel).await, 200);
    assert_eq!(status_of(addr, &launcher).await, 401);
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", adm).await;
    let rows: Vec<&Value> = pcs
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["id"] == machine)
        .collect();
    assert_eq!(rows.len(), 1, "one row for the PC: {pcs}");
    assert_eq!(rows[0]["launcher"]["keyId"], got["clientId"]);
    let apps = rows[0]["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 4, "{pcs}");
    assert_eq!(
        (&apps[0]["app"], &apps[0]["key"]["keyId"]),
        (&json!("oriel"), &json!(app_key("oriel", "keyId")))
    );
    assert_eq!(apps[0]["state"], "inUse", "Oriel used it just now");
    for (i, app) in ["site-manager", "transept", "cantor"]
        .into_iter()
        .enumerate()
    {
        let row = &apps[i + 1];
        assert_eq!(
            (&row["app"], &row["key"]["keyId"]),
            (&json!(app), &json!(app_key(app, "keyId")))
        );
        assert_eq!(row["state"], "notInstalled", "{app} never used it");
    }

    // A display box: its machine key only.
    let r = pair_with(
        addr,
        "Chapel Box",
        &server.pairing_code(),
        json!({"launcher": "box-1", "appKeys": false}),
    )
    .await;
    let boxed = ok(&r, 200, "a display box pairs");
    assert!(boxed.get("appKeys").is_none(), "{boxed}");
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", adm).await;
    let row = pcs
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "box-1")
        .unwrap();
    assert!(row.get("apps").is_none_or(|a| a == &json!([])), "{row}");

    // The Oriel key names its PC in the site's key list and its session.
    let keys = get_json_auth(addr, "/api/v1/site/api-keys", adm).await;
    assert!(
        keys.as_array()
            .unwrap()
            .iter()
            .filter(|k| k["pc"] == machine)
            .count()
            == 5,
        "{keys}"
    );
    let s = get_json_auth(addr, "/api/v1/site/session", Some(&oriel)).await;
    assert_eq!(
        (&s["pc"]["id"], &s["pc"]["name"]),
        (&json!(machine), &json!("Lobby PC"))
    );

    // Rename and a new role; then Remove: every key of the row stops.
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/site/pcs/{machine}"),
        adm,
        Some(json!({"name": "Lobby", "role": "operator"})),
    )
    .await;
    let row = ok(&r, 200, "rename");
    assert_eq!(
        (&row["name"], &row["role"]),
        (&json!("Lobby"), &json!("operator"))
    );
    assert!(
        row.get("keysNotRenamed").is_none(),
        "every key renamed: {row}"
    );
    // Its keys are renamed as pairing names them, and go on working.
    let keys = get_json_auth(addr, "/api/v1/site/api-keys", adm).await;
    let mut names: Vec<&str> = keys
        .as_array()
        .unwrap()
        .iter()
        .filter(|k| k["pc"] == machine)
        .map(|k| k["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Cantor | Live – Lobby",
            "Oriel – Lobby",
            "Site Manager – Lobby",
            "Transept – Lobby",
            "Vesper Launcher – Lobby"
        ],
        "{keys}"
    );
    assert_eq!(status_of(addr, &oriel).await, 200, "the renamed key works");
    // A role alone renames nothing.
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/site/pcs/{machine}"),
        adm,
        Some(json!({"role": "operator"})),
    )
    .await;
    assert!(ok(&r, 200, "role").get("keysNotRenamed").is_none());
    assert_eq!(
        call(
            addr,
            "PUT",
            &format!("/api/v1/site/pcs/{machine}"),
            adm,
            Some(json!({"name": " "}))
        )
        .await
        .status,
        400
    );
    // Oriel's own row only goes with `me` when it has no Launcher key.
    assert_eq!(
        call(addr, "DELETE", "/api/v1/site/pcs/me", Some(&oriel), None)
            .await
            .status,
        409
    );
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/site/pcs/{machine}"),
            adm,
            None,
        )
        .await,
        204,
        "Remove",
    );
    assert_eq!(status_of(addr, &oriel).await, 401, "its Oriel key stopped");
    assert_eq!(
        status_of(addr, &transept).await,
        401,
        "its Transept key stopped"
    );
    let r = http(
        addr,
        "GET",
        "/api/v1/updates/packages",
        &[("Authorization", &format!("Bearer {launcher}"))],
        None,
    )
    .await;
    assert_eq!(r.status, 401, "its Launcher key stopped");
    assert_eq!(
        call(
            addr,
            "DELETE",
            &format!("/api/v1/site/pcs/{machine}"),
            adm,
            None
        )
        .await
        .status,
        404
    );
    // An Oriel-only row removes itself.
    let r = pair_with(addr, "Laptop", &server.pairing_code(), json!({})).await;
    let laptop = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    ok(
        &call(addr, "DELETE", "/api/v1/site/pcs/me", Some(&laptop), None).await,
        204,
        "its own row",
    );
    assert_eq!(status_of(addr, &laptop).await, 401);
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=100", adm).await;
    assert!(audit_has(&audit, "pc/remove", |e| e["detail"]["pc"]
        == machine
        && e["ok"] == true));
    assert!(audit_has(&audit, "pc/update", |e| e["ok"] == true));
    assert!(audit_has(&audit, "pc/remove_own", |e| e["ok"] == true));
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_admin_password_is_reset_only_on_the_server_machine() {
    let fx = fixture("site-access-password");
    // The server doesn't trust its machine: a keyless request from it is a machine request.
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let a = Some(a.as_str());
    let put = |auth: Option<&str>, body: Value| {
        let auth = auth.map(str::to_string);
        async move {
            call(
                addr,
                "PUT",
                "/api/v1/site/admin-password",
                auth.as_deref(),
                Some(body),
            )
            .await
        }
    };
    ok(&put(a, json!({"password": ADMIN_PW})).await, 204, "set");
    // Changed by an admin: the current one is needed, and a wrong one counts.
    let r = put(a, json!({"password": "another one"})).await;
    assert_eq!(r.status, 401, "{}", String::from_utf8_lossy(&r.body));
    let r = put(
        a,
        json!({"current": "not it at all", "password": "another one"}),
    )
    .await;
    assert_eq!(r.status, 401);
    ok(
        &put(a, json!({"current": ADMIN_PW, "password": "another one"})).await,
        204,
        "changed",
    );
    // The reset: from the server machine, without the current one.
    ok(
        &put(None, json!({"password": "after the reset"})).await,
        204,
        "reset on the server machine",
    );
    // From elsewhere (a page addressed to another host name): not the machine.
    let r = http(
        addr,
        "PUT",
        "/api/v1/site/admin-password",
        &[("Host", "oriel.test:5621")],
        Some(json!({"password": "from elsewhere"})),
    )
    .await;
    assert_eq!(r.status, 401);
    ok(
        &put(
            a,
            json!({"current": "after the reset", "password": "back to known"}),
        )
        .await,
        204,
        "the reset password is the one",
    );
    // A machine request may do nothing else.
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/setup",
            None,
            Some(json!({"access": "open"}))
        )
        .await
        .status,
        401
    );
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=100", a).await;
    assert!(audit_has(&audit, "admin_password/reset", |e| e["ok"]
        == true
        && e["client"] == "server machine"));
    assert!(audit_has(&audit, "admin_password/set", |e| e["ok"] == false));
    for secret in [ADMIN_PW, "another one", "after the reset", "back to known"] {
        assert!(!audit.to_string().contains(secret), "{secret} in the audit");
    }
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_pc_holds_the_setup_until_it_is_finished_or_taken_over() {
    let fx = fixture("site-access-setup");
    let server = start_site(&fx, false).await;
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a, b) = (Some(a.as_str()), Some(b.as_str()));
    let st = get_json_auth(addr, "/api/v1/site", b).await;
    assert_eq!(st["setup"]["setUp"], false);
    assert_eq!(st["setup"]["holder"]["name"], "Booth");
    assert_eq!(st["setup"]["youHold"], false);
    assert_eq!(
        get_json_auth(addr, "/api/v1/site", a).await["setup"]["youHold"],
        true
    );
    // Another PC is told who sets the site up.
    let r = call(
        addr,
        "POST",
        "/api/v1/site/setup",
        b,
        Some(json!({"access": "open"})),
    )
    .await;
    assert_eq!(r.status, 409);
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("being set up from Booth")
    );
    let r = set_access(addr, b, "users").await;
    assert_eq!(r.status, 409, "the access is the holder's to set");
    // Taken over (the booth went away): the tablet holds it, the booth doesn't.
    let st = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/setup/take-over",
            b,
            Some(json!({})),
        )
        .await,
        200,
        "take over",
    );
    assert_eq!(st["setup"]["holder"]["name"], "Tablet");
    assert_eq!(
        call(
            addr,
            "POST",
            "/api/v1/site/setup",
            a,
            Some(json!({"access": "open"}))
        )
        .await
        .status,
        409
    );
    // Operator PCs need the admin password with the setup.
    let r = call(
        addr,
        "POST",
        "/api/v1/site/setup",
        b,
        Some(json!({"access": "operatorPcs"})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    let r = call(
        addr,
        "POST",
        "/api/v1/site/setup",
        b,
        Some(json!({"access": "operatorPcs", "adminPassword": "short"})),
    )
    .await;
    assert_eq!(r.status, 400);
    let st = ok(
        &call(
            addr,
            "POST",
            "/api/v1/site/setup",
            b,
            Some(json!({"access": "operatorPcs", "adminPassword": ADMIN_PW})),
        )
        .await,
        200,
        "set up",
    );
    assert_eq!(st["setup"]["setUp"], true);
    assert_eq!(st["you"]["access"], "operatorPcs");
    assert_eq!(
        get_json_auth(addr, "/api/v1/site/settings", b).await["adminPasswordSet"],
        true
    );
    for path in ["/api/v1/site/setup", "/api/v1/site/setup/take-over"] {
        let r = call(addr, "POST", path, b, Some(json!({"access": "open"}))).await;
        assert_eq!(r.status, 409, "{path}: set up for good");
    }
    // Removing the holder releases the setup (on a site not set up yet).
    let fx2 = fixture("site-access-setup-release");
    let s2 = start_site(&fx2, true).await;
    let first = pair(&s2, "First").await;
    pair(&s2, "Second").await;
    let id = get_json_auth(s2.addr, "/api/v1/site/session", Some(&first)).await["pc"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &call(
            s2.addr,
            "DELETE",
            &format!("/api/v1/site/pcs/{id}"),
            None,
            None,
        )
        .await,
        204,
        "remove the holder",
    );
    let st = get_json_auth(s2.addr, "/api/v1/site", None).await;
    assert!(st["setup"].get("holder").is_none(), "{st}");
    s2.shutdown().await.unwrap();
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
    std::fs::remove_dir_all(&fx2.dir).ok();
}

/// A fake Vesper Launcher's local API: its status and the requests it got.
#[derive(Clone, Default)]
struct FakeLauncher {
    got: Arc<Mutex<Vec<String>>>,
}

async fn fake_status() -> axum::Json<Value> {
    axum::Json(json!({
        "machineId": "m-server", "machineName": "Booth Server", "launcherVersion": "0.4.3",
        "platform": "linux-x86_64", "roles": ["presentation"],
        "products": [
            {"product": "vesper", "name": "Vesper", "version": "0.4.3", "state": "running", "restarts": 0},
            {"product": "oriel", "name": "Vesper Oriel", "version": "0.4.3", "state": "installed", "restarts": 0},
            {"product": "mosaic-display", "name": "Vesper Mosaic Display", "state": "stopped", "restarts": 0}
        ],
        "health": {"cpus": 4, "gpus": []}
    }))
}

async fn fake_product(
    State(f): State<FakeLauncher>,
    AxPath((product, what)): AxPath<(String, String)>,
) -> axum::http::StatusCode {
    f.got.lock().unwrap().push(format!("{what} {product}"));
    axum::http::StatusCode::NO_CONTENT
}

async fn fake_action(State(f): State<FakeLauncher>, body: String) -> axum::Json<Value> {
    f.got.lock().unwrap().push(format!("action {body}"));
    axum::Json(json!({"to": "0.4.4", "result": "installed", "at": "2026-12-01T00:00:00Z"}))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_server_machines_launcher_for_admins_and_uninstalling_the_server_only_there() {
    let fx = fixture("site-access-server-machine");
    let fake = FakeLauncher::default();
    let app = Router::new()
        .route("/launcher/v1/status", get(fake_status))
        .route("/launcher/v1/products/{product}/{what}", post(fake_product))
        .route("/launcher/v1/actions", post(fake_action))
        .with_state(fake.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let launcher_addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        launcher_api: format!("http://{launcher_addr}"),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let admin_key = pair(&server, "Booth").await;
    let admin = Some(admin_key.as_str());

    // Its products and their states.
    let st = get_json_auth(addr, "/api/v1/server-machine", admin).await;
    assert_eq!(st["reachable"], true, "{st}");
    assert_eq!(st["launcher"]["products"][0]["product"], "vesper");
    let act = |auth: Option<String>, body: Value| async move {
        call(
            addr,
            "POST",
            "/api/v1/server-machine/actions",
            auth.as_deref(),
            Some(body),
        )
        .await
    };
    let admin_owned = || Some(admin_key.clone());
    // A restart is passed on (stop, then start).
    ok(
        &act(
            admin_owned(),
            json!({"type": "restart", "product": "vesper"}),
        )
        .await,
        202,
        "restart",
    );
    // Uninstalling the Vesper server: only from the server machine itself.
    let r = act(
        admin_owned(),
        json!({"type": "uninstall", "product": "vesper"}),
    )
    .await;
    assert_eq!(r.status, 403, "{}", String::from_utf8_lossy(&r.body));
    ok(
        &act(None, json!({"type": "uninstall", "product": "vesper"})).await,
        202,
        "the server machine uninstalls it",
    );
    ok(
        &act(
            admin_owned(),
            json!({"type": "uninstall", "product": "oriel"}),
        )
        .await,
        202,
        "another product, remotely",
    );
    for (body, status) in [
        (
            json!({"type": "install", "product": "vesper", "version": "0.4.4"}),
            409,
        ),
        (
            json!({"type": "update", "product": "mosaic-display", "version": "0.4.4"}),
            409,
        ),
        (json!({"type": "restart", "product": "oriel"}), 409),
        (json!({"type": "restart", "product": "nothing"}), 404),
    ] {
        let r = act(admin_owned(), body.clone()).await;
        assert_eq!(
            r.status,
            status,
            "{body}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    ok(
        &act(
            admin_owned(),
            json!({"type": "update", "product": "vesper", "version": "0.4.4"}),
        )
        .await,
        202,
        "update",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let want = [
        "stop vesper",
        "start vesper",
        "uninstall vesper",
        "uninstall oriel",
    ];
    loop {
        let got = fake.got.lock().unwrap().clone();
        if want.iter().all(|w| got.iter().any(|g| g == w))
            && got
                .iter()
                .any(|g| g.starts_with("action ") && g.contains("\"update\""))
        {
            let stop = got.iter().position(|g| g == "stop vesper").unwrap();
            let start = got.iter().position(|g| g == "start vesper").unwrap();
            assert!(stop < start, "{got:?}");
            break;
        }
        assert!(Instant::now() < deadline, "passed on: {got:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Admins only.
    operator_pcs(addr, None).await;
    assert_eq!(
        call(addr, "GET", "/api/v1/server-machine", admin, None)
            .await
            .status,
        403
    );
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=200", None).await;
    assert!(audit_has(&audit, "server_machine/uninstall", |e| e["ok"]
        == false
        && e["client"] == "Oriel – Booth"));
    assert!(audit_has(&audit, "server_machine/uninstall", |e| e["ok"]
        == true
        && e["client"] == "server machine"));
    assert!(audit_has(&audit, "server_machine/restart", |e| e["ok"] == true));
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

/// Signs in with the admin password as Vesper Site Manager on another PC does: the session's
/// token, or the refusal.
async fn login(addr: SocketAddr, password: &str) -> Result<String, Resp> {
    let info = http(addr, "GET", "/api/v1/server", OTHER_PC, None)
        .await
        .json();
    let r = http(addr, "POST", "/api/v1/site/admin-login", OTHER_PC, None).await;
    if r.status != 200 {
        return Err(r);
    }
    let o = r.json();
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let text = o["message"].as_str().unwrap();
    let offer = vesper_login::Offer {
        hashing: vesper_login::Hashing {
            salt: o["salt"].as_str().unwrap().into(),
            memory_kib: o["memoryKib"].as_u64().unwrap() as u32,
            passes: o["passes"].as_u64().unwrap() as u32,
            lanes: o["lanes"].as_u64().unwrap() as u32,
        },
        message: (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect(),
    };
    let a = vesper_login::answer(password, info["id"].as_str().unwrap(), &offer).unwrap();
    let path = format!(
        "/api/v1/site/admin-login/{}",
        o["loginId"].as_str().unwrap()
    );
    let body =
        json!({"message": hex(&a.message), "proof": hex(&a.proof), "clientName": "Office PC"});
    let r = http(addr, "POST", &path, OTHER_PC, Some(body.clone())).await;
    if r.status != 200 {
        return Err(r);
    }
    assert_eq!(
        r.json()["proof"],
        hex(&a.server_proof),
        "the server's own proof"
    );
    // One answer for each offer.
    let again = http(addr, "POST", &path, OTHER_PC, Some(body)).await;
    assert_eq!(again.status, 404);
    Ok(a.token)
}

/// Not addressed to the machine itself: as from another PC.
const OTHER_PC: &[(&str, &str)] = &[("Host", "192.168.1.10:5555")];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_admin_password_signs_in_without_pairing() {
    let fx = fixture("site-access-login");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    // No admin password yet: nothing to sign in with.
    assert_eq!(login(addr, ADMIN_PW).await.unwrap_err().status, 409);
    operator_pcs(addr, None).await;
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", None).await;

    // Through a proxy or tunnel, whose address says nothing about who asks.
    let via = [OTHER_PC[0], ("X-Forwarded-For", "203.0.113.7")];
    let r = http(addr, "POST", "/api/v1/site/admin-login", &via, None).await;
    assert_eq!(r.status, 403);

    let token = login(addr, ADMIN_PW).await.ok().expect("signed in");
    let t = Some(token.as_str());
    let as_client = |method: &'static str, path: &'static str, body: Option<Value>| {
        let auth = format!("Bearer {token}");
        async move {
            http(
                addr,
                method,
                path,
                &[OTHER_PC[0], ("Authorization", &auth)],
                body,
            )
            .await
        }
    };
    let s = as_client("GET", "/api/v1/site/session", None).await.json();
    assert_eq!(s["role"], "admin", "{s}");
    assert_eq!(s["unlocked"], true);
    assert!(s["pc"].is_null(), "no PC of the site: {s}");
    // An admin's things: read, and changed.
    let r = as_client("GET", "/api/v1/site/settings", None).await;
    assert_eq!(r.status, 200);
    let r = as_client(
        "PUT",
        "/api/v1/site/name",
        Some(json!({"name": "Example Hall"})),
    )
    .await;
    assert!(r.status < 300, "{}", r.status);
    // Nothing was added to the site.
    assert_eq!(get_json_auth(addr, "/api/v1/site/pcs", None).await, pcs);
    // Someone else's token, or none: not paired.
    for other in ["vlogin1-00", "vlogin1-"] {
        assert_eq!(
            http(
                addr,
                "GET",
                "/api/v1/site/settings",
                &[OTHER_PC[0], ("Authorization", &format!("Bearer {other}"))],
                None
            )
            .await
            .status,
            401
        );
    }
    // Lock: the token is over.
    ok(
        &call(addr, "DELETE", "/api/v1/site/unlock", t, None).await,
        204,
        "lock",
    );
    assert_eq!(
        as_client("GET", "/api/v1/site/settings", None).await.status,
        401
    );

    // A new password ends the sign-ins with the old one.
    let token = login(addr, ADMIN_PW).await.ok().expect("signed in again");
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/admin-password",
            None,
            Some(json!({"password": "a new password"})),
        )
        .await,
        204,
        "reset",
    );
    let r = http(
        addr,
        "GET",
        "/api/v1/site/settings",
        &[OTHER_PC[0], ("Authorization", &format!("Bearer {token}"))],
        None,
    )
    .await;
    assert_eq!(r.status, 401, "ended by the new password");

    // Wrong ones are counted, then locked out: the right one waits too.
    for n in 0..5 {
        let r = login(addr, "not the password").await.unwrap_err();
        assert_eq!(r.status, 401, "wrong {n}");
    }
    let r = login(addr, "a new password").await.unwrap_err();
    assert_eq!(r.status, 429);

    let audit = get_json_auth(addr, "/api/v1/site/audit?n=100", None).await;
    let named = |e: &Value| e["client"] == "Office PC (admin password)";
    assert!(audit_has(&audit, "admin_login", |e| e["ok"] == true && named(e)));
    assert!(audit_has(&audit, "admin_login", |e| e["ok"] == false && named(e)));
    assert!(!audit.to_string().contains(&token));
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}
