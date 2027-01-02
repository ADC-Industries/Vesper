//! Acknowledged alerts (`/api/v1/site/alerts/acknowledged`): admins only, with who and when,
//! told to every client, kept over a restart, and gone with the device they were about. (What
//! counts as over: `vesper_server::alerts`'s own tests.)

use super::*;

const LIST: &str = "/api/v1/site/alerts/acknowledged";
const UNDO: &str = "/api/v1/site/alerts/acknowledged/undo";

fn keys(list: &Value) -> Vec<&str> {
    let l = list.as_array().expect("a list");
    l.iter().map(|a| a["key"].as_str().unwrap()).collect()
}

fn alert(key: &str, text: &str) -> Option<Value> {
    Some(json!({"key": key, "text": text, "machine": "Chapel Box"}))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acknowledged_alert_is_kept_with_who_and_when_until_it_is_undone() {
    let fx = fixture("site-alerts");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Booth").await;
    let pc = Some(key.as_str());
    assert_eq!(get_json_auth(addr, LIST, pc).await, json!([]));

    // An open site: every PC is its admin. Who it was is not for the client to say.
    let mut ws = Client::connect(addr, "protocolVersion=1").await;
    let (stopped, failed) = ("stopped:m-1:cantor", "restore:r-7");
    let mut body = alert(stopped, "Cantor | Live has stopped.").unwrap();
    body["by"] = json!("Somebody else");
    let r = call(addr, "POST", LIST, pc, Some(body)).await;
    let list = ok(&r, 200, "acknowledged");
    assert_eq!(keys(&list), [stopped]);
    let pcs = get_json_auth(addr, "/api/v1/site/pcs", pc).await;
    assert_eq!(list[0]["by"], pcs[0]["name"], "{list}");
    assert!(list[0]["at"].is_string(), "{list}");
    let e = site_event(&mut ws, "alert_acknowledged").await;
    let text = e["text"].as_str().unwrap();
    assert!(
        text.ends_with("acknowledged: Cantor | Live has stopped. (Chapel Box)"),
        "{e}"
    );
    assert_eq!(e["detail"]["key"], stopped, "{e}");

    // Operators see the list, and change nothing.
    operator_pcs(addr, None).await;
    let r = call(addr, "POST", LIST, pc, alert(failed, "A restore failed.")).await;
    assert_eq!(r.status, 403);
    let undo = || Some(json!({"key": stopped}));
    assert_eq!(call(addr, "POST", UNDO, pc, undo()).await.status, 403);
    assert_eq!(keys(&get_json_auth(addr, LIST, pc).await), [stopped]);
    let r = call(addr, "POST", LIST, None, alert(failed, "A restore failed.")).await;
    assert_eq!(keys(&ok(&r, 200, "the server machine")), [failed, stopped]);
    // What waits for an admin is no alert to acknowledge.
    let r = call(addr, "POST", LIST, None, alert("join:7", "A device waits.")).await;
    assert_eq!(r.status, 400);

    server.shutdown().await.unwrap();
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let list = get_json_auth(addr, LIST, None).await;
    assert_eq!(keys(&list), [failed, stopped], "kept over a restart");
    let r = call(addr, "POST", UNDO, None, undo()).await;
    assert_eq!(keys(&ok(&r, 200, "undone")), [failed]);
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=200", None).await;
    let did = |action: &str, ok: bool| {
        let l = audit.as_array().unwrap();
        l.iter().any(|e| e["action"] == action && e["ok"] == ok)
    };
    assert!(did("alert/acknowledge", true) && did("alert/acknowledge", false));
    assert!(
        did("alert/undo", true) && did("alert/undo", false),
        "{audit}"
    );
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_device_takes_its_alerts_with_it() {
    let fx = fixture("site-alerts-removed");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let site = get_json(addr, "/api/v1/site").await;
    let r = call(addr, "POST", "/api/v1/site/join-code", None, None).await;
    let code = ok(&r, 201, "a code");
    let lobby = machine(&fx, site["discoveryPort"].as_u64().unwrap() as u16, "LOBBY");
    lobby
        .join_with_code(code["code"].as_str().unwrap())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let fp = loop {
        let all = get_json(addr, "/api/v1/site/devices").await;
        let l = all.as_array().unwrap();
        if let Some(d) = l.iter().find(|d| d["name"] == "LOBBY (Test)") {
            break d["fingerprint"].as_str().unwrap().to_owned();
        }
        assert!(Instant::now() < deadline, "it joins: {all}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let about = format!("problem:{fp}:clock_unlocked:warning");
    for key in [about.as_str(), "restore:r-7"] {
        let r = call(addr, "POST", LIST, None, alert(key, "Something.")).await;
        ok(&r, 200, "acknowledged");
    }
    let path = format!("/api/v1/site/devices/{fp}");
    ok(
        &call(addr, "DELETE", &path, None, None).await,
        204,
        "removed",
    );
    assert_eq!(keys(&get_json(addr, LIST).await), ["restore:r-7"]);
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}
