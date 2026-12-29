//! Who reaches Cantor's desk (`api/cantor.rs`: the server checks, the desk trusts it): a caller
//! can't name themselves somebody else to the desk, and a socket ends when its caller may no
//! longer have it.

use crate::common::*;
use crate::site::{call, ok};
use futures_util::StreamExt;
use serde_json::json;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use vesper_server::cantor::api::{CALLER_HEADER, Caller};
use vesper_server::site::SiteConfig;
use vesper_server::{ServerConfig, start};

#[tokio::test(flavor = "multi_thread")]
async fn the_desk_hears_only_from_the_server_who_asks() {
    let fx = fixture("cantor-gate");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let body = json!({"code": server.pairing_code(), "clientName": "Booth"});
    let r = call(addr, "POST", "/api/v1/pair", None, Some(body)).await;
    let key = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    let bearer = format!("Bearer {key}");

    // A caller of its own making: with a key it is replaced, without one it opens nothing.
    let forged = Caller {
        by: "Somebody else".into(),
        client: "Somebody else".into(),
        address: "192.0.2.1".parse().unwrap(),
        server: "forged.example".into(),
        socket: None,
        new_id: None,
        titles_only: false,
    }
    .header();
    let forged = forged.to_str().unwrap();
    let path = "/api/v1/cantor/voice/devices";
    let r = http(addr, "POST", path, &[(CALLER_HEADER, forged)], None).await;
    assert_eq!(r.status, 401, "no key");
    let headers = [(CALLER_HEADER, forged), ("Authorization", bearer.as_str())];
    let r = http(addr, "POST", path, &headers, None).await;
    let link = ok(&r, 200, "a phone")["link"].as_str().unwrap().to_string();
    assert!(!link.contains("forged"), "{link}");
    // A path or a method that isn't the desk's is as anywhere else.
    let r = call(addr, "GET", "/api/v1/cantor/none", Some(&key), None).await;
    assert_eq!(r.status, 404);
    let r = call(addr, "DELETE", "/api/v1/cantor", Some(&key), None).await;
    assert_eq!(r.status, 405);

    // Open while the PC is the site's admin; then the site asks people to sign in, and a PC
    // nobody signed in on is a viewer.
    let mut sockets = Vec::new();
    for path in ["meters", "headphones", "headphones?format=idn"] {
        let mut req = format!("ws://{addr}/api/v1/cantor/{path}")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("Authorization", bearer.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.expect(path);
        sockets.push((path, ws));
    }
    let root = json!({"role": "admin", "password": "root-password"});
    let r = call(
        addr,
        "PUT",
        "/api/v1/site/users/root",
        Some(&key),
        Some(root),
    )
    .await;
    ok(&r, 200, "a user");
    let users = Some(json!({"access": "users"}));
    let r = call(addr, "POST", "/api/v1/site/setup", Some(&key), users).await;
    ok(&r, 200, "users");
    for (path, mut ws) in sockets {
        let code = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(Some(f)))) => break Some(u16::from(f.code)),
                    Some(Ok(_)) => continue,
                    _ => break None,
                }
            }
        })
        .await
        .expect("closed in time");
        assert_eq!(code, Some(4003), "{path}");
    }
    let url = format!("ws://{addr}/api/v1/cantor/meters?token={key}");
    match tokio_tungstenite::connect_async(url).await {
        Err(Error::Http(r)) => assert_eq!(r.status(), 403, "a viewer"),
        other => panic!("a viewer: {other:?}"),
    }
    server.shutdown().await.unwrap();
}
