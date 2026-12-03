//! Online Bibles (YouVersion Platform, stage 5 of docs/SCRIPTURE-PLAN.md) over the API,
//! against a fake YouVersion on loopback (`vesper_scripture::fake`): the key's Bibles as
//! translations beside the local one, passages split per chapter, slides with the copyright
//! line, search, the church's key overriding the built-in one, 401/403/429 and offline
//! answers, and the key never in a response. Synthetic Bibles and text; no network.

use crate::common::*;
use serde_json::{Value, json};
use vesper_scripture::fake::{self, FakeYouVersion};
use vesper_server::RunningServer;

fn q(s: &str) -> String {
    s.replace(' ', "%20")
        .replace(':', "%3A")
        .replace(',', "%2C")
}

async fn start_online(fx: &Fixture, api: String, key: Option<&str>) -> RunningServer {
    let key = key.map(str::to_string);
    start_server_with(fx, move |c| {
        c.youversion_api = Some(api);
        c.youversion_key = key;
    })
    .await
}

/// Every body the test saw, to check no key ever leaves the server.
#[derive(Default)]
struct Seen(Vec<String>);

impl Seen {
    async fn get(&mut self, addr: std::net::SocketAddr, path: &str) -> Resp {
        let r = http(addr, "GET", path, &[], None).await;
        self.0.push(String::from_utf8_lossy(&r.body).into_owned());
        r
    }
    async fn send(&mut self, addr: std::net::SocketAddr, m: &str, path: &str, body: Value) -> Resp {
        let r = http(addr, m, path, &[], Some(body)).await;
        self.0.push(String::from_utf8_lossy(&r.body).into_owned());
        r
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn youversion_bibles_work_like_built_in_ones() {
    let fx = fixture("scripture-online");
    crate::scripture::write_translation(&fx.dir);
    let yv = FakeYouVersion::start();
    let server = start_online(&fx, yv.api(), Some(fake::BUILT_IN_KEY)).await;
    let addr = server.addr;
    let mut seen = Seen::default();

    // The local translation first, then the key's Bible, marked online, its copyright as the
    // attribution.
    let list = seen
        .get(addr, "/api/v1/scripture/translations")
        .await
        .json();
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["TST", "yv-9001"], "{list}");
    assert_eq!(list[1]["origin"], "online");
    assert_eq!(list[1]["abbreviation"], "SYN");
    assert_eq!(
        list[1]["attribution"],
        "Synthetic text for tests. Not a real Bible."
    );

    let books = seen
        .get(addr, "/api/v1/scripture/translations/yv-9001/books")
        .await
        .json();
    assert_eq!(books[1]["key"], "JHN");
    assert_eq!(books[1]["chapters"], json!([2, 4, 3]));
    let p = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/parse?translation=yv-9001&q={}",
                q("Jn 1:2-2:2")
            ),
        )
        .await
        .json();
    assert_eq!(p["label"], "John 1:2\u{2013}2:2", "{p}");

    // Across chapters: one passage request per chapter.
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=yv-9001&ref={}",
                q("John 1:2-2:2")
            ),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let p = r.json();
    assert_eq!(p["verses"].as_array().unwrap().len(), 3);
    assert_eq!(
        p["verses"][0]["text"],
        fake::verse_text(fake::SYNTHETIC, "JHN", 1, 2)
    );
    assert_eq!(
        p["attribution"],
        "Synthetic text for tests. Not a real Bible."
    );
    assert_eq!(
        yv.passages(),
        [("JHN.1.2".to_string(), 200), ("JHN.2.1-2".to_string(), 200)]
    );

    // Slides as for a built-in translation: the copyright line on the last slide, and a
    // parallel passage with the local translation.
    let r = seen
        .send(
            addr,
            "POST",
            "/api/v1/scripture/slides",
            json!({"translation": "yv-9001", "reference": "John 2", "versesPerSlide": 2}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let split = r.json();
    assert_eq!(split["name"], "John 2 (SYN)");
    let slides = split["slides"].as_array().unwrap();
    assert_eq!(slides.len(), 2, "{split}");
    assert_eq!(
        slides[1]["attribution"],
        "Synthetic text for tests. Not a real Bible."
    );
    assert_eq!(slides[0]["reference"], "John 2:1\u{2013}2 SYN");
    // John 2 was fetched for the passage above except verses 3-4: only those now.
    assert_eq!(yv.passages().last().unwrap().0, "JHN.2.3-4");
    let r = seen
        .send(
            addr,
            "POST",
            "/api/v1/scripture/slides",
            json!({"translation": "yv-9001", "reference": "John 2:1-2", "secondTranslation": "TST"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let split = r.json();
    assert!(
        split["slides"][0]["second"]
            .as_str()
            .unwrap()
            .contains("The weaver of John"),
        "{split}"
    );
    // The presentation, straight into the Scripture library.
    let r = seen
        .send(
            addr,
            "POST",
            "/api/v1/scripture/presentations",
            json!({"translation": "yv-9001", "reference": "Genesis 1:1-3", "then": "none"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));

    // Search: YouVersion's hits with their text.
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/search?translation=yv-9001&q={}",
                q("keeper river")
            ),
        )
        .await
        .json();
    assert!(r["total"].as_u64().unwrap() >= 1, "{r}");
    assert!(
        r["hits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["text"].as_str().unwrap().contains("river"))
    );

    // The status: the built-in key, its Bible, the verses in memory, nothing on disk.
    let st = seen
        .get(addr, "/api/v1/scripture/providers/youversion")
        .await
        .json();
    assert_eq!(st["key"], "builtIn", "{st}");
    assert_eq!(st["builtIn"], true);
    assert_eq!(st["persistentCache"], false);
    assert_eq!(st["bibles"].as_array().unwrap().len(), 1);
    assert!(st["cachedVerses"].as_u64().unwrap() >= 7);
    assert!(st.get("lastError").is_none());

    // A Bible the key isn't licensed for: 503 with the reason (not a 403 of this server).
    let r = seen
        .get(addr, "/api/v1/scripture/translations/yv-9002/books")
        .await;
    assert_eq!(r.status, 503);
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("isn't licensed"),
        "{}",
        r.json()
    );
    let r = seen
        .get(addr, "/api/v1/scripture/translations/yv-77/books")
        .await;
    assert_eq!(r.status, 404);

    // Rate limited: 429 with the wait, and no request to YouVersion until it has passed.
    yv.rate_limit(Some(20));
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=yv-9001&ref={}",
                q("John 3:1")
            ),
        )
        .await;
    assert_eq!(r.status, 429, "{}", String::from_utf8_lossy(&r.body));
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("try again in 20 s")
    );
    yv.rate_limit(None);
    let asked = yv.requests().len();
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=yv-9001&ref={}",
                q("John 3:2")
            ),
        )
        .await;
    assert_eq!(r.status, 429);
    assert_eq!(yv.requests().len(), asked);
    let st = seen
        .get(addr, "/api/v1/scripture/providers/youversion")
        .await
        .json();
    assert!(
        st["lastError"]
            .as_str()
            .unwrap()
            .contains("limiting requests"),
        "{st}"
    );
    // Cached verses still work meanwhile, and the local translation always does.
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=yv-9001&ref={}",
                q("John 2:3")
            ),
        )
        .await;
    assert_eq!(r.status, 200);
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=TST&ref={}",
                q("John 2:3")
            ),
        )
        .await;
    assert_eq!(r.status, 200);

    // Every request to YouVersion carried the built-in key.
    assert!(
        yv.requests()
            .iter()
            .all(|r| r.key.as_deref() == Some(fake::BUILT_IN_KEY))
    );
    for body in &seen.0 {
        assert!(!body.contains(fake::BUILT_IN_KEY), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_churchs_own_key_overrides_the_built_in_one() {
    let fx = fixture("scripture-online-key");
    let yv = FakeYouVersion::start();
    let server = start_online(&fx, yv.api(), Some(fake::BUILT_IN_KEY)).await;
    let addr = server.addr;
    let mut seen = Seen::default();
    let path = "/api/v1/scripture/providers/youversion";

    // The church's key: its Bibles (one more), sent with it from now on, saved owner-only.
    let r = seen
        .send(addr, "PUT", path, json!({"key": fake::CHURCH_KEY}))
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let st = r.json();
    assert_eq!(st["key"], "church", "{st}");
    assert_eq!(st["builtIn"], true);
    assert_eq!(st["bibles"].as_array().unwrap().len(), 2);
    let list = seen
        .get(addr, "/api/v1/scripture/translations")
        .await
        .json();
    assert_eq!(list[1]["id"], "yv-9003", "{list}");
    assert_eq!(list[1]["language"], "es");
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=yv-9003&ref={}",
                q("Juan 3:1-2")
            ),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["label"], "Juan 3:1\u{2013}2");
    assert_eq!(
        yv.requests().last().unwrap().key.as_deref(),
        Some(fake::CHURCH_KEY)
    );
    let saved = fx.dir.join(vesper_scripture::youversion::SETTINGS_FILE);
    assert!(
        std::fs::read_to_string(&saved)
            .unwrap()
            .contains(fake::CHURCH_KEY)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&saved).unwrap().permissions().mode() & 0o077,
            0
        );
    }

    // A wrong key: the reason in the status; the Bible page's translations still answer.
    let st = seen
        .send(addr, "PUT", path, json!({"key": "wrong-key"}))
        .await
        .json();
    assert_eq!(st["key"], "church");
    assert!(
        st["lastError"]
            .as_str()
            .unwrap()
            .contains("refused the app key (401)"),
        "{st}"
    );
    assert_eq!(st["bibles"], json!([]));
    let r = seen.get(addr, "/api/v1/scripture/translations").await;
    assert_eq!(r.status, 200);
    let r = seen
        .get(
            addr,
            &format!(
                "/api/v1/scripture/passage?translation=yv-9001&ref={}",
                q("John 1:1")
            ),
        )
        .await;
    assert_eq!(r.status, 503);
    // Keys are one word.
    let r = seen
        .send(addr, "PUT", path, json!({"key": "two words"}))
        .await;
    assert_eq!(r.status, 400);

    // Removed: the built-in key again.
    let st = seen.send(addr, "PUT", path, json!({})).await.json();
    assert_eq!(st["key"], "builtIn", "{st}");
    assert_eq!(st["bibles"].as_array().unwrap().len(), 1);
    assert!(
        !std::fs::read_to_string(&saved)
            .unwrap()
            .contains(fake::CHURCH_KEY)
    );

    for body in &seen.0 {
        assert!(
            !body.contains(fake::CHURCH_KEY) && !body.contains(fake::BUILT_IN_KEY),
            "{body}"
        );
        assert!(!body.contains("wrong-key"), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_key_or_internet_built_in_translations_keep_working() {
    // No key in this build, none saved.
    let fx = fixture("scripture-online-none");
    crate::scripture::write_translation(&fx.dir);
    let yv = FakeYouVersion::start();
    let server = start_online(&fx, yv.api(), None).await;
    let addr = server.addr;
    let st = get_json(addr, "/api/v1/scripture/providers/youversion").await;
    assert_eq!(st["key"], "none", "{st}");
    assert_eq!(st["builtIn"], false);
    let list = get_json(addr, "/api/v1/scripture/translations").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let r = http(
        addr,
        "GET",
        "/api/v1/scripture/translations/yv-9001/books",
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 503);
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("isn't configured in this build")
    );
    assert!(yv.requests().is_empty());
    drop(server);

    // Offline: YouVersion can't be reached.
    let fx = fixture("scripture-online-offline");
    crate::scripture::write_translation(&fx.dir);
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}/v1", closed.local_addr().unwrap());
    drop(closed);
    let server = start_online(&fx, api, Some("some-key")).await;
    let addr = server.addr;
    let list = get_json(addr, "/api/v1/scripture/translations").await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    let r = http(
        addr,
        "GET",
        "/api/v1/scripture/translations/yv-9001/books",
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 503);
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("can't reach YouVersion"),
        "{}",
        r.json()
    );
    let st = get_json(addr, "/api/v1/scripture/providers/youversion").await;
    assert!(
        st["lastError"]
            .as_str()
            .unwrap()
            .contains("can't reach YouVersion")
    );
    let r = http(
        addr,
        "GET",
        &format!(
            "/api/v1/scripture/passage?translation=TST&ref={}",
            q("John 1:1")
        ),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200);

    // Off on this server (no API, as tests by default): not configured.
    let fx = fixture("scripture-online-off");
    let server = start_server(&fx, true, false).await;
    let r = http(
        server.addr,
        "GET",
        "/api/v1/scripture/providers/youversion",
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["key"], "none");
}

/// `?refresh=true` lists the key's Bibles again only for an admin, and at most once in
/// `REFRESH_MIN`: an operator PC gets the list as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_admins_refresh_the_bible_list_and_not_too_often() {
    use crate::site::{call, ok, operator_pcs};
    let fx = fixture("scripture-online-refresh");
    let yv = FakeYouVersion::start();
    let api = yv.api();
    let server = start_server_with(&fx, move |c| {
        c.youversion_api = Some(api);
        c.youversion_key = Some(fake::BUILT_IN_KEY.to_string());
        c.site = vesper_server::site::SiteConfig::loopback();
    })
    .await;
    let addr = server.addr;
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Booth"})),
    )
    .await;
    let booth = ok(&r, 200, "pair")["token"].as_str().unwrap().to_string();
    operator_pcs(addr, None).await;
    let listings = || {
        yv.requests()
            .iter()
            .filter(|r| r.path.ends_with("/bibles"))
            .count()
    };
    let path = "/api/v1/scripture/providers/youversion";
    let refresh = "/api/v1/scripture/providers/youversion?refresh=true";

    ok(&call(addr, "GET", path, None, None).await, 200, "status");
    assert_eq!(listings(), 1);
    // An operator: the list as it is.
    let st = ok(
        &call(addr, "GET", refresh, Some(&booth), None).await,
        200,
        "an operator's refresh",
    );
    assert_eq!(st["bibles"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!(listings(), 1, "an operator can't make it list again");
    // The server machine (an admin): listed again, then not again right away.
    ok(
        &call(addr, "GET", refresh, None, None).await,
        200,
        "refresh",
    );
    assert_eq!(listings(), 2);
    ok(
        &call(addr, "GET", refresh, None, None).await,
        200,
        "refresh",
    );
    assert_eq!(listings(), 2, "at most one refresh in REFRESH_MIN");

    // The church's key: only admins change it, and every change is audited, never the key.
    let body = json!({"key": fake::CHURCH_KEY});
    let r = call(addr, "PUT", path, Some(&booth), Some(body.clone())).await;
    assert_eq!(r.status, 403);
    ok(&call(addr, "PUT", path, None, Some(body)).await, 200, "set");
    ok(
        &call(addr, "PUT", path, None, Some(json!({}))).await,
        200,
        "cleared",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit?n=50", None, None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    assert!(!text.contains(fake::CHURCH_KEY), "{text}");
    let keys: Vec<&Value> = audit
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "scripture.youversionKey")
        .collect();
    assert_eq!(keys.len(), 3, "{text}");
    assert!(keys.iter().any(|e| e["ok"] == false), "the refusal: {text}");
}
