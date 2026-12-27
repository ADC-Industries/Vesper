//! Cloud backup (`/api/v1/site/cloud-backup`): a thin layer over the site's Site Manager's
//! cloud backup and storage locations (`/api/v1/site/storage`). With a FOLDER location (a
//! temporary folder) and synthetic files only:
//!
//! - the setting's round trip, a location added, changed, tested, held and removed, Vesper's own
//!   checks, the site's scheduled backups and their passphrase, the recovery file;
//! - sign-ins never come back out: S3 keys, a share's password, an rclone connection string and a Drive
//!   sign-in's own Google client secret are in no answer, in no file of the server's data folder
//!   in plain (the Site Manager's stored state included), in no settings backup and not in the
//!   audit (IDN's own, which up to v0.4.32-Beta67 wrote them there), the access key masked;
//! - admins only (an operator PC refused, then unlocked);
//! - the backup program's state in the answer;
//! - "Back up now" copies the library the server serves into
//!   `<folder>/library/<machine>/current`, and the status shows it: a folder
//!   needs no rclone.
//!
//! Google Drive itself can't be tested here (Google's sign-in): the owner tests it by hand.
//!
//! The copy-now test then reads the copy back (`…/verify`) and expects it whole.

use super::*;

const PATH: &str = "/api/v1/site/cloud-backup";
const STORAGE: &str = "/api/v1/site/storage";
const S3_SECRET: &str = "s3-secret-example-0123456789";
const S3_KEY: &str = "AKIAEXAMPLEKEY7890";
const RCLONE_PASS: &str = "rclone-pass-example-4567";
const SMB_PASS: &str = "smb-pass-example-1357";
const RECOVERY_PASS: &str = "recovery-pass-example-9753";
const DRIVE_SECRET: &str = "drive-client-secret-example-2468";

fn s3_remote() -> Value {
    json!({
        "kind": "s3", "provider": "Minio", "endpoint": "http://s3.example.invalid:9000",
        "region": "us-east-1", "bucket": "church-backup", "accessKey": S3_KEY,
        "secretKey": S3_SECRET,
    })
}

fn rclone_remote() -> Value {
    json!({"kind": "rclone", "connection": format!(":sftp,host=backup.example.invalid,pass={RCLONE_PASS}:x")})
}

/// Every file under `dir` holding `needle` in plain.
fn files_holding(dir: &Path, needle: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(b) = std::fs::read(&p)
                && b.windows(needle.len()).any(|w| w == needle)
            {
                out.push(p.display().to_string());
            }
        }
    }
    out
}

/// Whether rclone is where IDN would run it (`IDN_RCLONE`, or beside the program), the version
/// IDN ships.
fn rclone_here() -> bool {
    idn_rclone::rclone_path().is_some_and(|p| idn_rclone::checked(&p).is_ok())
}

/// Adds a location; its id.
async fn add(addr: SocketAddr, name: &str, remote: Value) -> String {
    let body = json!({"name": name, "remote": remote, "limit": "5M"});
    let r = call(
        addr,
        "POST",
        &format!("{STORAGE}/locations"),
        None,
        Some(body),
    )
    .await;
    let v = ok(&r, 200, "a location added");
    v["id"].as_str().expect("the new location's id").to_string()
}

async fn add_folder(addr: SocketAddr, path: &Path) -> String {
    add(
        addr,
        "Backup disk",
        json!({"kind": "folder", "path": path.display().to_string()}),
    )
    .await
}

fn setting(location: &str) -> Value {
    json!({
        "on": true, "location": location, "folder": "vesper-test", "fromHour": 1, "toHour": 5,
        "keepDays": 30, "site": true, "library": true, "recordings": true,
    })
}

async fn put(addr: SocketAddr, path: &str, body: Value) -> Resp {
    call(addr, "PUT", path, None, Some(body)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_setting_round_trips_and_names_a_storage_location() {
    let fx = fixture("cloud-backup");
    let server = start_site(&fx, true).await;
    let addr = server.addr;

    // Nothing set yet; the program's state as IDN would find it.
    let v = get_json_auth(addr, PATH, None).await;
    assert_eq!(v["settings"]["on"], false, "{v}");
    assert_eq!(v["settings"]["location"], "", "{v}");
    assert_eq!(v["program"]["installed"], rclone_here(), "{v}");
    if !rclone_here() {
        assert!(
            v["program"]["problem"]
                .as_str()
                .unwrap_or("")
                .contains("rclone"),
            "says the backup program is missing: {v}"
        );
    }
    assert_eq!(v["machines"][0]["here"], true, "this server first: {v}");
    assert_eq!(v["siteBackups"]["on"], false, "{v}");
    let st = get_json_auth(addr, STORAGE, None).await;
    assert_eq!(st["locations"], json!([]), "{st}");
    assert_eq!(st["hold"]["mode"], "normal", "{st}");

    // A location, then the whole setting back as set.
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    let id = add_folder(addr, &target).await;
    let v = ok(
        &put(addr, PATH, setting(&id)).await,
        200,
        "the setting on the folder",
    );
    for (k, want) in setting(&id).as_object().unwrap() {
        assert_eq!(&v["settings"][k], want, "{k}: {v}");
    }
    assert!(v["locationError"].is_null(), "{v}");
    let g = get_json_auth(addr, PATH, None).await;
    assert_eq!(g["settings"], v["settings"], "GET gives the same");

    // Vesper's own checks, and nothing changed by a refusal.
    for (body, why) in [
        (
            json!({"on": true, "location": id, "fromHour": 24}),
            "an hour past 23",
        ),
        (
            json!({"on": true, "location": id, "overdueDays": 366}),
            "late after a year",
        ),
        (json!({"on": true}), "no location"),
    ] {
        ok(&put(addr, PATH, body).await, 400, why);
    }
    let g = get_json_auth(addr, PATH, None).await;
    assert_eq!(g["settings"], v["settings"]);

    // A folder needs no rclone. Where the location does, "now" without it is refused with
    // IDN's words; with it, it goes.
    assert_eq!(g["program"]["needed"], false, "{g}");
    let r = call(addr, "POST", &format!("{PATH}/now"), None, Some(json!({}))).await;
    ok(&r, 200, "now to a folder");
    let far = add(addr, "Far away", rclone_remote()).await;
    let v = ok(
        &put(addr, PATH, setting(&far)).await,
        200,
        "the setting on an rclone remote",
    );
    assert_eq!(v["program"]["needed"], true, "{v}");
    let r = call(addr, "POST", &format!("{PATH}/now"), None, Some(json!({}))).await;
    if rclone_here() {
        ok(&r, 200, "now");
    } else {
        assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
        assert!(String::from_utf8_lossy(&r.body).contains("rclone"));
    }
    // The read-back check answers, and its state is in the answer.
    let r = call(addr, "POST", &format!("{PATH}/verify"), None, None).await;
    assert_ne!(r.status, 500, "{}", String::from_utf8_lossy(&r.body));
    let v = get_json_auth(addr, PATH, None).await;
    assert!(v["verify"].is_object(), "{v}");
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=50", None).await;
    assert!(audit.to_string().contains("cloudBackup"), "{audit}");
    server.shutdown().await.unwrap();
}

/// A location's life: added, listed, changed, tested, in use (not removed), let go, removed; and
/// the hold on transfers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn storage_locations_are_added_changed_held_and_removed() {
    let fx = fixture("storage-locations");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    let id = add_folder(addr, &target).await;
    let at = format!("{STORAGE}/locations/{id}");

    let st = get_json_auth(addr, STORAGE, None).await;
    let l = &st["locations"][0];
    assert_eq!(
        (&l["id"], &l["name"]),
        (&json!(id), &json!("Backup disk")),
        "{st}"
    );
    assert_eq!(l["remote"]["kind"], "folder", "{st}");
    assert_eq!(l["remote"]["path"], target.display().to_string(), "{st}");
    assert_eq!(l["remote"]["signInSet"], false, "{st}");
    assert_eq!(l["limit"], "5M", "{st}");
    assert_eq!(l["state"], "neverUsed", "{st}");

    for (body, why) in [
        (
            json!({"name": "", "remote": {"kind": "folder", "path": "/x"}}),
            "no name",
        ),
        (
            json!({"name": "Backup disk", "remote": {"kind": "folder", "path": "/x"}}),
            "a name twice",
        ),
        (
            json!({"name": "A", "remote": {"kind": "folder"}}),
            "no path",
        ),
        (
            json!({"name": "A", "remote": {"kind": "drive"}}),
            "Drive is a sign-in",
        ),
        (
            json!({"name": "A", "remote": {"kind": "smb", "host": "nas"}}),
            "no share",
        ),
        (
            json!({"name": "A", "remote": {"kind": "s3", "bucket": "b", "accessKey": S3_KEY}}),
            "an S3 key without its secret",
        ),
        (
            json!({"name": "A", "remote": {"kind": "folder", "path": "/x"}, "limit": "fast"}),
            "not a speed",
        ),
    ] {
        let r = call(
            addr,
            "POST",
            &format!("{STORAGE}/locations"),
            None,
            Some(body),
        )
        .await;
        ok(&r, if why == "a name twice" { 409 } else { 400 }, why);
    }

    // Tested: a small file written and read back, nothing left behind.
    let v = ok(
        &call(addr, "POST", &format!("{at}/test"), None, Some(json!({}))).await,
        200,
        "a test",
    );
    assert_eq!(v["locations"][0]["state"], "ok", "{v}");
    assert_eq!(
        std::fs::read_dir(&target).unwrap().count(),
        0,
        "left behind"
    );

    let v = ok(
        &put(addr, &at, json!({"name": "Disk B", "limit": ""})).await,
        200,
        "renamed",
    );
    assert_eq!(v["id"], json!(id), "{v}");
    assert_eq!(v["storage"]["locations"][0]["name"], "Disk B", "{v}");
    assert_eq!(v["storage"]["locations"][0]["limit"], "", "{v}");

    // In use: neither removed nor pointed elsewhere without a word.
    ok(&put(addr, PATH, setting(&id)).await, 200, "the setting");
    let r = call(addr, "DELETE", &at, None, None).await;
    assert!((400..500).contains(&r.status), "in use: {}", r.status);
    let other = fx.dir.join("cloud-target-2");
    std::fs::create_dir_all(&other).unwrap();
    let mut moved = json!({"remote": {"kind": "folder", "path": other.display().to_string()}});
    let r = put(addr, &at, moved.clone()).await;
    assert!(
        (400..500).contains(&r.status),
        "another place: {}",
        r.status
    );
    moved["moved"] = json!(true);
    let v = ok(&put(addr, &at, moved).await, 200, "moved");
    assert_eq!(
        v["storage"]["locations"][0]["remote"]["path"],
        other.display().to_string(),
        "{v}"
    );

    let hold = format!("{STORAGE}/hold");
    let v = ok(
        &put(addr, &hold, json!({"mode": "paused", "liftAfterS": 600})).await,
        200,
        "paused",
    );
    assert_eq!(v["hold"]["mode"], "paused", "{v}");
    assert!(v["hold"]["liftsAt"].as_u64().is_some(), "{v}");
    ok(
        &put(addr, &hold, json!({"mode": "slow"})).await,
        400,
        "slower than what",
    );
    ok(
        &put(addr, &hold, json!({"mode": "paused", "liftAfterS": 5})).await,
        400,
        "too short",
    );
    let v = ok(
        &put(addr, &hold, json!({"mode": "normal"})).await,
        200,
        "let go",
    );
    assert_eq!(v["hold"], json!({"mode": "normal"}), "{v}");

    // No longer used: removed, its files left alone.
    std::fs::write(other.join("kept.txt"), b"kept").unwrap();
    let mut off = setting("");
    off["on"] = json!(false);
    ok(&put(addr, PATH, off).await, 200, "off");
    let v = ok(&call(addr, "DELETE", &at, None, None).await, 200, "removed");
    assert_eq!(v["locations"], json!([]), "{v}");
    assert!(other.join("kept.txt").is_file());
    server.shutdown().await.unwrap();
}

/// The site's scheduled backups: a passphrase first, then one is made without being asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sites_backups_are_made_once_they_have_a_passphrase() {
    const PASS: &str = "synthetic backup words 8642";
    let fx = fixture("site-backups");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let path = format!("{PATH}/site-backups");
    let want = json!({"on": true, "everyHours": 24, "keep": 7});
    ok(&put(addr, &path, want.clone()).await, 400, "no passphrase");
    let mut with = want.clone();
    with["passphrase"] = json!("short");
    ok(&put(addr, &path, with.clone()).await, 400, "a short one");
    with["passphrase"] = json!(PASS);
    let r = put(addr, &path, with).await;
    let v = ok(&r, 200, "on");
    assert!(!String::from_utf8_lossy(&r.body).contains(PASS));
    let b = &v["siteBackups"];
    assert_eq!((&b["on"], &b["keep"]), (&json!(true), &json!(7)), "{v}");
    assert_eq!(b["passphraseSet"], true, "{v}");
    ok(&put(addr, &path, want).await, 200, "the passphrase stays");

    // Made within about two minutes of the setting (IDN's word).
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let v = get_json_auth(addr, PATH, None).await;
        if v["siteBackups"]["lastAt"].as_u64().is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "no backup was made: {v}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let held = files_holding(&fx.dir, PASS.as_bytes());
    assert!(held.is_empty(), "the passphrase in plain in: {held:?}");
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=50", None).await;
    assert!(!audit.to_string().contains(PASS), "{audit}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cloud_backup_is_for_admins_only() {
    let fx = fixture("cloud-backup-admin");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Booth laptop").await;
    operator_pcs(addr, None).await;
    let one = format!("{STORAGE}/locations/loc-x");
    for (method, path, body) in [
        ("GET", PATH.to_string(), None),
        ("PUT", PATH.to_string(), Some(setting("loc-x"))),
        ("POST", format!("{PATH}/now"), Some(json!({}))),
        ("POST", format!("{PATH}/verify"), Some(json!({}))),
        (
            "PUT",
            format!("{PATH}/site-backups"),
            Some(json!({"on": false, "everyHours": 24, "keep": 7})),
        ),
        ("GET", STORAGE.to_string(), None),
        (
            "POST",
            format!("{STORAGE}/locations"),
            Some(json!({"name": "A", "remote": {"kind": "folder", "path": "/x"}})),
        ),
        ("PUT", one.clone(), Some(json!({"name": "B"}))),
        ("DELETE", one.clone(), None),
        ("POST", format!("{one}/test"), Some(json!({}))),
        ("POST", format!("{STORAGE}/drive/start"), Some(json!({}))),
        (
            "POST",
            format!("{STORAGE}/drive/finish"),
            Some(json!({"url": "http://127.0.0.1:53682/?code=x"})),
        ),
        (
            "PUT",
            format!("{STORAGE}/hold"),
            Some(json!({"mode": "paused"})),
        ),
        (
            "POST",
            format!("{STORAGE}/recovery"),
            Some(json!({"passphrase": "long enough"})),
        ),
    ] {
        let r = call(addr, method, &path, Some(&key), body).await;
        ok(&r, 403, &format!("an operator PC: {method} {path}"));
    }
    // Unlocked, the PC gets past the check.
    let admin = unlocked(addr, &key).await;
    for path in [PATH, STORAGE] {
        let r = call(addr, "GET", path, Some(&admin), None).await;
        ok(&r, 200, &format!("unlocked: {path}"));
    }
    server.shutdown().await.unwrap();
}

/// Every place a sign-in must not be, with S3, a network share, rclone and a Drive sign-in's own Google client
/// (IDN up to v0.4.32-Beta67 wrote an S3 remote's keys and an rclone connection string in plain
/// into the Site Manager's audit, and so its stored state; fixed in v0.4.33-Beta68): answers,
/// files of the data folder (the Site Manager's store among them), settings backups, the audit
/// (Vesper's and IDN's, as `GET /site/audit` merges them).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sign_ins_stay_out_of_answers_files_backups_and_the_audit() {
    let fx = fixture("cloud-backup-keyed-on");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    // S3: the secret never answered, the access key masked.
    let id = add(addr, "Offsite", s3_remote()).await;
    let r = call(addr, "GET", STORAGE, None, None).await;
    let text = String::from_utf8_lossy(&r.body).to_string();
    assert!(!text.contains(S3_SECRET), "no secret in the answer: {text}");
    assert!(!text.contains(S3_KEY), "the access key masked: {text}");
    let rem = &r.json()["locations"][0]["remote"];
    assert_eq!(rem["kind"], "s3", "{text}");
    assert_eq!(rem["bucket"], "church-backup");
    assert_eq!(rem["accessKey"], "…7890", "{text}");
    assert_eq!(rem["signInSet"], true);

    // Another folder in the bucket, no keys given: the ones set stay.
    let mut other = s3_remote();
    let o = other.as_object_mut().unwrap();
    o.remove("accessKey");
    o.remove("secretKey");
    o.insert("path".into(), json!("church"));
    let v = ok(
        &put(
            addr,
            &format!("{STORAGE}/locations/{id}"),
            json!({"remote": other}),
        )
        .await,
        200,
        "another folder",
    );
    let rem = &v["storage"]["locations"][0]["remote"];
    assert_eq!(
        (&rem["path"], &rem["accessKey"]),
        (&json!("church"), &json!("…7890")),
        "{v}"
    );

    // A network share's password, an rclone connection string.
    add(
        addr,
        "NAS",
        json!({"kind": "smb", "host": "nas.example.invalid", "share": "media", "user": "backup",
               "password": SMB_PASS}),
    )
    .await;
    add(addr, "Other", rclone_remote()).await;

    // The recovery file: encrypted, its passphrase kept nowhere.
    let r = call(
        addr,
        "POST",
        &format!("{STORAGE}/recovery"),
        None,
        Some(json!({"passphrase": RECOVERY_PASS})),
    )
    .await;
    let v = ok(&r, 200, "a recovery file");
    assert!(!v["data"].as_str().unwrap().is_empty(), "{v}");
    assert!(!v["name"].as_str().unwrap().is_empty(), "{v}");

    // A Drive sign-in with the church's own Google client: with rclone its start gives Google's
    // page for that client; an answer Google never gave is refused. Without rclone both are, in
    // IDN's words (the check below then proves less for its secret than for the others).
    let start = call(
        addr,
        "POST",
        &format!("{STORAGE}/drive/start"),
        None,
        Some(json!({"clientId": "church-client.example", "clientSecret": DRIVE_SECRET})),
    )
    .await;
    let text = String::from_utf8_lossy(&start.body).to_string();
    assert!(!text.contains(DRIVE_SECRET), "{text}");
    if rclone_here() {
        let v = ok(&start, 200, "a sign-in with its own client starts");
        let url = v["url"].as_str().unwrap_or_default();
        assert!(url.starts_with("https://accounts.google.com/"), "{v}");
        assert!(url.contains("church-client.example"), "{v}");
    } else {
        ok(&start, 503, "no rclone");
        assert!(text.contains("rclone"), "{text}");
    }
    let r = call(
        addr,
        "POST",
        &format!("{STORAGE}/drive/finish"),
        None,
        Some(json!({"url": "http://127.0.0.1:53682/?state=x&code=y", "name": "Drive", "clientId": "church-client.example", "clientSecret": DRIVE_SECRET})),
    )
    .await;
    ok(&r, 409, "an answer Google never gave");
    assert!(!String::from_utf8_lossy(&r.body).contains(DRIVE_SECRET));

    // The sign-ins are nowhere in plain: no answer, no file of the data folder (the Site
    // Manager's stored state), no settings backup, not the audit.
    let r = call(addr, "GET", STORAGE, None, None).await;
    let text = String::from_utf8_lossy(&r.body).to_string();
    let all = [
        S3_SECRET,
        S3_KEY,
        SMB_PASS,
        RCLONE_PASS,
        DRIVE_SECRET,
        RECOVERY_PASS,
    ];
    for needle in all {
        assert!(!text.contains(needle), "{text}");
        let held = files_holding(&fx.dir, needle.as_bytes());
        assert!(held.is_empty(), "{needle} in plain in: {held:?}");
        for item in vesper_server::codex::backups::vesper::collect(&fx.dir).unwrap() {
            assert!(
                !item
                    .bytes
                    .windows(needle.len())
                    .any(|w| w == needle.as_bytes()),
                "a settings backup holds {needle}: {}",
                item.item.key
            );
        }
    }
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=200", None).await;
    let audit_text = audit.to_string();
    assert!(audit_text.contains("storageAdd"), "{audit_text}");
    // IDN's own lines of these changes are there (so the check reads IDN's audit too).
    assert!(
        audit
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["source"] != "vesper"
                && e["action"].as_str().unwrap_or("").contains("storage")),
        "IDN's audit of the storage isn't read: {audit_text}"
    );
    for needle in all {
        assert!(!audit_text.contains(needle), "{needle} in: {audit_text}");
    }
    server.shutdown().await.unwrap();
}

/// Uploads `bytes` as `name` into the server's own collection; the asset.
async fn upload(addr: SocketAddr, name: &str, bytes: &[u8]) -> Value {
    let col = get_json_auth(addr, "/api/v1/codex", None).await["collection"]
        .as_str()
        .expect("the server's Codex has its collection")
        .to_string();
    let sha: String = <sha2::Sha256 as sha2::Digest>::digest(bytes)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    let body = json!({"collection": col, "name": name, "size": bytes.len(), "sha256": sha});
    let r = call(addr, "POST", "/api/v1/codex/uploads", None, Some(body)).await;
    let id = ok(&r, 201, "an upload")["id"].as_str().unwrap().to_string();
    let range = format!("bytes 0-{}/{}", bytes.len() - 1, bytes.len());
    let r = http_bytes(
        addr,
        "PUT",
        &format!("/api/v1/codex/uploads/{id}"),
        &[("Content-Range", &range)],
        bytes,
    )
    .await;
    ok(&r, 200, "the bytes");
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/codex/uploads/{id}/finish"),
        None,
        None,
    )
    .await;
    ok(&r, 201, "finish")["asset"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn back_up_now_copies_the_library_into_its_machines_folder() {
    // (A folder is reached without rclone: there or not, the copy runs.)
    let fx = fixture("cloud-backup-now");
    let server = start_with_codex(
        &fx,
        true,
        SiteConfig::loopback(),
        vesper_server::codex::CodexOptions {
            keep_free_bytes: 0,
            keep_free_percent: 0.0,
            ..Default::default()
        },
    )
    .await;
    let addr = server.addr;
    // A synthetic picture in the library (noise: bytes nothing else has).
    let bytes = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(128, 128, |x, y| {
            let n = (x * 7919 + y * 104_729).wrapping_mul(2_654_435_761);
            image::Rgb([(n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8])
        })
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
        out.into_inner()
    };
    assert!(bytes.len() > 4096);
    upload(addr, "Cloud test.png", &bytes).await;

    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    let mut set = setting(&add_folder(addr, &target).await);
    set["recordings"] = json!(false);
    ok(
        &put(addr, PATH, set).await,
        200,
        "the setting on the folder",
    );
    let v = ok(
        &call(addr, "POST", &format!("{PATH}/now"), None, Some(json!({}))).await,
        200,
        "back up now",
    );
    assert!(v["nowAt"].as_u64().is_some(), "the last now: {v}");

    // The library's copy ends; the status says so, the site job says it has nothing to copy.
    let deadline = Instant::now() + Duration::from_secs(120);
    let st = loop {
        let st = get_json_auth(addr, PATH, None).await;
        let here = &st["machines"][0];
        let lib = here["jobs"]
            .as_array()
            .and_then(|j| j.iter().find(|j| j["name"] == "library"))
            .cloned();
        if let Some(l) = &lib
            && l["lastOk"].as_u64().is_some()
            && l["running"] == false
        {
            break st;
        }
        assert!(
            Instant::now() < deadline,
            "the library's copy didn't end: {st}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let here = &st["machines"][0];
    let machine = here["folder"]
        .as_str()
        .expect("this server's folder")
        .to_string();
    let lib = here["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["name"] == "library")
        .unwrap();
    assert!(lib["lastError"].is_null(), "{st}");
    // (How many files the last run sent isn't asked: inside the plan's hours the nightly copy
    // may have sent the file before "Back up now" ran, which then sends none.)
    let site_job = here["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["name"] == "site");
    if let Some(sj) = site_job {
        assert!(
            sj["note"]
                .as_str()
                .unwrap_or("")
                .contains("nothing to copy"),
            "no site backups yet: {st}"
        );
    }
    let current = target
        .join("vesper-test")
        .join("library")
        .join(&machine)
        .join("current");
    assert!(current.is_dir(), "{} after {st}", current.display());
    let found = files_holding(&current, &bytes[..4096]);
    assert!(
        !found.is_empty(),
        "the library's file under {}: {st}",
        current.display()
    );
    let copied = std::fs::read(&found[0]).unwrap();
    assert_eq!(copied, bytes, "copied whole, under {}", found[0]);

    // The copy read back: whole. Then a file taken out of it: the check names it.
    for (spoil, whole) in [(false, true), (true, false)] {
        if spoil {
            std::fs::remove_file(&found[0]).unwrap();
        }
        ok(
            &call(addr, "POST", &format!("{PATH}/verify"), None, None).await,
            200,
            "read the copies back",
        );
        let deadline = Instant::now() + Duration::from_secs(120);
        let last = loop {
            let st = get_json_auth(addr, PATH, None).await;
            let v = &st["verify"];
            if v["running"].is_null()
                && let Some(l) = v["last"].as_object()
                && (l["ok"] == whole)
            {
                break v["last"].clone();
            }
            assert!(
                Instant::now() < deadline,
                "the read-back check (whole: {whole}) didn't end so: {st}"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        if spoil {
            assert!(last["missing"].as_u64().unwrap_or(0) >= 1, "{last}");
            let lib = last["results"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["job"] == "library")
                .expect("the library's copy in the report");
            assert_eq!(lib["ok"], false, "{last}");
            assert!(
                !lib["missingPaths"].as_array().unwrap().is_empty(),
                "the file is named: {last}"
            );
        } else {
            assert_eq!(last["failed"], 0, "{last}");
        }
    }
    server.shutdown().await.unwrap();
}

/// A slide put live pauses the site's transfers by themselves; an admin who lets them go is left
/// alone; switched off, a pause of the server's own ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transfers_are_paused_by_themselves_during_a_service() {
    let fx = fixture("storage-auto-pause");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    add_folder(addr, &target).await;
    let st = get_json_auth(addr, STORAGE, None).await;
    assert_eq!(st["autoPause"], true, "{st}");
    assert_eq!(st["hold"]["mode"], "normal", "{st}");

    let held = async |mode: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
        loop {
            let st = get_json_auth(addr, STORAGE, None).await;
            if st["hold"]["mode"] == mode {
                return st;
            }
            assert!(std::time::Instant::now() < deadline, "not {mode}: {st}");
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    };
    let slide =
        json!({"type": "triggerSlide", "presentation": fx.song.id.0.to_string(), "index": 0});
    let r = call(addr, "POST", "/api/v1/commands", None, Some(slide)).await;
    ok(&r, 200, "a slide");
    let st = held("paused").await;
    assert_eq!(st["hold"]["auto"], true, "{st}");

    let auto = format!("{STORAGE}/auto-pause");
    let st = ok(
        &put(addr, &auto, json!({"on": false})).await,
        200,
        "switched off",
    );
    assert_eq!(st["autoPause"], false, "{st}");
    held("normal").await;

    // On again in the same service: paused again, and let go by a person for good.
    ok(&put(addr, &auto, json!({"on": true})).await, 200, "on");
    held("paused").await;
    let hold = format!("{STORAGE}/hold");
    ok(
        &put(addr, &hold, json!({"mode": "normal"})).await,
        200,
        "let go",
    );
    tokio::time::sleep(std::time::Duration::from_secs(12)).await;
    let st = get_json_auth(addr, STORAGE, None).await;
    assert_eq!(st["hold"], json!({"mode": "normal"}), "{st}");
    server.shutdown().await.unwrap();
}

/// An S3 store that takes `wait` to answer each request, with an empty list; how many asked.
async fn slow_store(wait: Duration) -> (SocketAddr, Arc<std::sync::atomic::AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (at, asked) = (
        l.local_addr().unwrap(),
        Arc::<std::sync::atomic::AtomicUsize>::default(),
    );
    let n = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut b = [0u8; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut b).await {
                        Ok(k) if k > 0 => head.extend_from_slice(&b[..k]),
                        _ => return,
                    }
                }
                tokio::time::sleep(wait).await;
                let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>church-backup</Name><Prefix></Prefix><KeyCount>0</KeyCount><MaxKeys>1000</MaxKeys><IsTruncated>false</IsTruncated></ListBucketResult>";
                let r = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}",
                    xml.len()
                );
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    (at, asked)
}

/// A place whose list takes longer than one call waits for (a cloud far away, Google Drive) is
/// still searched to its end; a search begun while an earlier one runs takes over from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restores_search_waits_for_a_slow_store() {
    const LOOK: &str = "/api/v1/server/cloud-restore/look";
    let fx = fixture("site-restore-slow");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let place = |at: SocketAddr| {
        let mut r = s3_remote();
        r["endpoint"] = json!(format!("http://{at}"));
        json!({"place": {"remote": r}})
    };
    let (slow, asked) = slow_store(Duration::from_secs(4)).await;
    let t = Instant::now();
    let r = http(addr, "POST", LOOK, &[], Some(place(slow))).await;
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert_eq!(r.status, 200, "{text}");
    assert_eq!(r.json()["servers"], json!([]), "{text}");
    assert!(
        t.elapsed() > Duration::from_secs(4) && asked.load(std::sync::atomic::Ordering::SeqCst) > 0
    );

    // Searched again, it is really asked again.
    let before = asked.load(std::sync::atomic::Ordering::SeqCst);
    let r = http(addr, "POST", LOOK, &[], Some(place(slow))).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert!(asked.load(std::sync::atomic::Ordering::SeqCst) > before);

    // A store that isn't there: why, and not that a list is being made; the next search works.
    let gone = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let r = http(addr, "POST", LOOK, &[], Some(place(gone))).await;
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert_eq!(r.status, 503, "{text}");
    assert!(!text.contains("being made"), "{text}");

    // Another place chosen while the first is still being searched. (The next search begins once
    // the store has answered the one it stops, or its request ran out after a minute: a store
    // that never answers would keep this test waiting that long.)
    let (stuck, _) = slow_store(Duration::from_secs(12)).await;
    let first =
        tokio::spawn(async move { http(addr, "POST", LOOK, &[], Some(place(stuck))).await });
    tokio::time::sleep(Duration::from_secs(4)).await;
    let (quick, _) = slow_store(Duration::ZERO).await;
    let r = http(addr, "POST", LOOK, &[], Some(place(quick))).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let r = first.await.unwrap();
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert_eq!(r.status, 503, "{text}");
    assert!(text.contains("another search began"), "{text}");
    server.shutdown().await.unwrap();
}
