//! Cloud backup (`/api/v1/site/cloud-backup`): a thin layer over the site's Site Manager's
//! cloud backup (IDN's `cloud_backup`, `cloud_backup_now`, the Drive sign-in and the status's
//! `cloud`). With a FOLDER remote (a temporary folder) and synthetic files only:
//!
//! - the setting's round trip, a new remote or the one set kept, Vesper's own checks;
//! - sign-ins never come back out: an S3 remote's keys, an rclone connection string and a Drive
//!   sign-in's own Google client secret are in no answer, in no file of the server's data folder
//!   in plain (the Site Manager's stored state included), in no settings backup and not in the
//!   audit (IDN's own, which up to v0.4.32-Beta67 wrote them there), the access key masked;
//! - admins only (an operator PC refused, then unlocked);
//! - the backup program's state in the answer;
//! - "Back up now" copies the library the server serves into
//!   `<folder>/library/<machine>/current`, and the status shows it (needs rclone v1.76.1:
//!   `IDN_RCLONE=<path>`, ignored otherwise: see docs/PACKAGING.md "rclone").
//!
//! Google Drive itself can't be tested here (Google's sign-in): the owner tests it by hand.
//!
//! The copy-now test then reads the copy back (`…/verify`) and expects it whole.

use super::*;

const PATH: &str = "/api/v1/site/cloud-backup";
const S3_SECRET: &str = "s3-secret-example-0123456789";
const S3_KEY: &str = "AKIAEXAMPLEKEY7890";
const RCLONE_PASS: &str = "rclone-pass-example-4567";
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
/// A Drive sign-in with the church's own Google client is passed to IDN, not refused here:
/// its answer is IDN's (without rclone a refusal: the start names rclone, so the finish has
/// no sign-in under way) and never shows the secret.
fn own_client_taken(r: &Resp) {
    let body = String::from_utf8_lossy(&r.body);
    assert!(
        r.status != 400
            || (!rclone_here()
                && (body.contains("rclone") || body.contains("no sign-in under way"))),
        "its own client is taken: {} {body}",
        r.status
    );
    assert!(!body.contains(DRIVE_SECRET), "{body}");
}

fn rclone_here() -> bool {
    idn_rclone::rclone_path().is_some_and(|p| idn_rclone::checked(&p).is_ok())
}

fn folder_remote(path: &Path) -> Value {
    json!({
        "on": true,
        "remote": {"kind": "folder", "path": path.display().to_string()},
        "folder": "vesper-test",
        "fromHour": 1,
        "toHour": 5,
        "limit": "5M",
        "keepDays": 30,
        "site": true,
        "library": true,
        "recordings": true,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_setting_round_trips_and_sign_ins_never_come_back_out() {
    let fx = fixture("cloud-backup");
    let server = start_site(&fx, true).await;
    let addr = server.addr;

    // Nothing set yet; the program's state as IDN would find it.
    let v = get_json_auth(addr, PATH, None).await;
    assert_eq!(v["settings"]["on"], false, "{v}");
    assert_eq!(v["settings"]["remote"]["kind"], "none", "{v}");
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

    // A folder remote: the whole setting back as set.
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    let v = ok(
        &call(addr, "PUT", PATH, None, Some(folder_remote(&target))).await,
        200,
        "a folder remote",
    );
    let s = &v["settings"];
    assert_eq!(s["on"], true, "{v}");
    assert_eq!(s["remote"]["kind"], "folder", "{v}");
    assert_eq!(s["remote"]["path"], target.display().to_string(), "{v}");
    assert_eq!(s["folder"], "vesper-test");
    assert_eq!(s["fromHour"], 1);
    assert_eq!(s["toHour"], 5);
    assert_eq!(s["limit"], "5M");
    assert_eq!(s["keepDays"], 30);
    assert_eq!(s["site"], true);
    assert_eq!(s["library"], true);
    assert_eq!(s["recordings"], true);
    let g = get_json_auth(addr, PATH, None).await;
    assert_eq!(g["settings"], v["settings"], "GET gives the same");

    // Vesper's own checks.
    for (body, why) in [
        (json!({"on": true, "fromHour": 24}), "an hour past 23"),
        (json!({"on": true, "limit": "fast"}), "not a speed"),
        (
            json!({"on": true, "remote": {"kind": "drive"}}),
            "Drive is a sign-in",
        ),
        (
            json!({"on": true, "remote": {"kind": "s3", "bucket": "b", "accessKey": S3_KEY}}),
            "an S3 key without its secret",
        ),
    ] {
        ok(&call(addr, "PUT", PATH, None, Some(body)).await, 400, why);
    }
    let g = get_json_auth(addr, PATH, None).await;
    assert_eq!(g["settings"], v["settings"], "nothing changed by a refusal");

    // The setting without a remote: the one set stays.
    let mut keep = folder_remote(&target);
    keep.as_object_mut().unwrap().remove("remote");
    keep["keepDays"] = json!(14);
    let v = ok(
        &call(addr, "PUT", PATH, None, Some(keep)).await,
        200,
        "remote kept",
    );
    assert_eq!(v["settings"]["remote"]["kind"], "folder", "{v}");
    assert_eq!(v["settings"]["keepDays"], 14);

    let audit = get_json_auth(addr, "/api/v1/site/audit?n=50", None).await;
    assert!(audit.to_string().contains("cloudBackup"), "{audit}");

    // The Drive sign-in's finish with nothing started: refused with IDN's words.
    let r = call(
        addr,
        "POST",
        &format!("{PATH}/drive/finish"),
        None,
        Some(json!({"url": "http://127.0.0.1:53682/?state=x&code=y"})),
    )
    .await;
    assert!(r.status >= 400, "no sign-in under way: {}", r.status);
    assert!(
        !r.json()["error"]["message"]
            .as_str()
            .unwrap_or("")
            .is_empty(),
        "says why: {}",
        String::from_utf8_lossy(&r.body)
    );
    let r = call(
        addr,
        "POST",
        &format!("{PATH}/drive/finish"),
        None,
        Some(json!({"url": " "})),
    )
    .await;
    ok(&r, 400, "nothing pasted");

    // Without rclone, "now" is refused with IDN's words; with it, it goes.
    let r = call(addr, "POST", &format!("{PATH}/now"), None, Some(json!({}))).await;
    if rclone_here() {
        ok(&r, 200, "now");
    } else {
        assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
        assert!(String::from_utf8_lossy(&r.body).contains("rclone"));
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cloud_backup_is_for_admins_only() {
    let fx = fixture("cloud-backup-admin");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Booth laptop").await;
    operator_pcs(addr, None).await;
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    for (method, path, body) in [
        ("GET", PATH.to_string(), None),
        ("PUT", PATH.to_string(), Some(folder_remote(&target))),
        ("POST", format!("{PATH}/now"), Some(json!({}))),
        ("POST", format!("{PATH}/verify"), Some(json!({}))),
        ("POST", format!("{PATH}/drive/start"), Some(json!({}))),
        (
            "POST",
            format!("{PATH}/drive/finish"),
            Some(json!({"url": "http://127.0.0.1:53682/?code=x"})),
        ),
    ] {
        let r = call(addr, method, &path, Some(&key), body).await;
        ok(&r, 403, &format!("an operator PC: {method} {path}"));
    }
    // Unlocked, the PC gets past the check (the answer is then the Site Manager's).
    let admin = unlocked(addr, &key).await;
    for (method, path, body) in [
        ("GET", PATH.to_string(), None),
        ("PUT", PATH.to_string(), Some(folder_remote(&target))),
    ] {
        let r = call(addr, method, &path, Some(&admin), body).await;
        assert_ne!(
            r.status,
            403,
            "unlocked: {method} {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    server.shutdown().await.unwrap();
}

/// Vesper's own checks answer first, and nothing of a refused setting reaches IDN.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_settings_are_refused_and_a_secret_is_written_nowhere_in_plain() {
    let fx = fixture("cloud-backup-checks");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();
    for (body, why) in [
        (json!({"on": true, "fromHour": 24}), "an hour past 23"),
        (json!({"on": true, "limit": "fast"}), "not a speed"),
        (json!({"on": true, "overdueDays": 366}), "late after a year"),
        (
            json!({"on": true, "remote": {"kind": "drive"}}),
            "Drive is a sign-in",
        ),
        (
            json!({"on": true, "remote": {"kind": "s3", "bucket": "b", "accessKey": S3_KEY}}),
            "an S3 key without its secret",
        ),
    ] {
        ok(&call(addr, "PUT", PATH, None, Some(body)).await, 400, why);
    }
    let r = call(
        addr,
        "POST",
        &format!("{PATH}/drive/finish"),
        None,
        Some(json!({"url": " "})),
    )
    .await;
    ok(&r, 400, "nothing pasted");
    let v = get_json_auth(addr, PATH, None).await;
    assert_eq!(v["settings"]["remote"]["kind"], "none", "{v}");
    // The read-back check with no copies to read answers, and its state is in the answer.
    let r = call(addr, "POST", &format!("{PATH}/verify"), None, None).await;
    assert_ne!(r.status, 500, "{}", String::from_utf8_lossy(&r.body));
    let v = get_json_auth(addr, PATH, None).await;
    assert!(v["verify"].is_object(), "{v}");
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=50", None).await;
    let audit_text = audit.to_string();
    assert!(audit_text.contains("cloudBackup"), "{audit_text}");
    assert!(!audit_text.contains(S3_KEY), "{audit_text}");
    server.shutdown().await.unwrap();
}

/// Every place a sign-in must not be, with S3, rclone and a Drive sign-in's own Google client
/// (IDN up to v0.4.32-Beta67 wrote an S3 remote's keys and an rclone connection string in plain
/// into the Site Manager's audit, and so its stored state; fixed in v0.4.33-Beta68): answers,
/// files of the data folder (the Site Manager's store among them), settings backups, the audit
/// (Vesper's and IDN's, as `GET /site/audit` merges them).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sign_ins_stay_out_of_answers_files_backups_and_the_audit() {
    let fx = fixture("cloud-backup-keyed-on");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let target = fx.dir.join("cloud-target");
    std::fs::create_dir_all(&target).unwrap();

    // An S3 remote: the secret never answered, the access key masked.
    let mut s3 = folder_remote(&target);
    s3["on"] = json!(false);
    s3["remote"] = s3_remote();
    let r = call(addr, "PUT", PATH, None, Some(s3.clone())).await;
    let v = ok(&r, 200, "an S3 remote");
    let text = String::from_utf8_lossy(&r.body).to_string();
    assert!(!text.contains(S3_SECRET), "no secret in the answer: {text}");
    assert!(!text.contains(S3_KEY), "the access key masked: {text}");
    let rem = &v["settings"]["remote"];
    assert_eq!(rem["kind"], "s3", "{v}");
    assert_eq!(rem["bucket"], "church-backup");
    assert_eq!(rem["provider"], "Minio");
    assert_eq!(rem["accessKey"], "…7890", "{v}");
    assert_eq!(rem["signInSet"], true);

    // The setting without a remote: the one set stays, sign-in and all.
    let mut keep = s3.clone();
    keep.as_object_mut().unwrap().remove("remote");
    keep["keepDays"] = json!(14);
    let v = ok(
        &call(addr, "PUT", PATH, None, Some(keep)).await,
        200,
        "remote kept",
    );
    assert_eq!(v["settings"]["remote"]["kind"], "s3", "{v}");
    assert_eq!(v["settings"]["remote"]["signInSet"], true);
    assert_eq!(v["settings"]["keepDays"], 14);

    // An rclone remote: its connection string never answered.
    let mut rc = s3.clone();
    rc["remote"] = rclone_remote();
    let r = call(addr, "PUT", PATH, None, Some(rc)).await;
    let v = ok(&r, 200, "an rclone remote");
    assert!(!String::from_utf8_lossy(&r.body).contains(RCLONE_PASS));
    assert_eq!(v["settings"]["remote"]["kind"], "rclone", "{v}");
    assert_eq!(v["settings"]["remote"]["signInSet"], true, "{v}");

    // A Drive sign-in with the church's own Google client: taken (IDN answers it, whatever
    // its answer without Google; without rclone IDN refuses it, in its words), its secret
    // kept nowhere. (Without rclone the secret never gets past IDN's refusal: the check below
    // then proves less for it than for the S3 and rclone sign-ins.)
    let r = call(
        addr,
        "POST",
        &format!("{PATH}/drive/start"),
        None,
        Some(json!({"clientId": "church-client.example", "clientSecret": DRIVE_SECRET})),
    )
    .await;
    own_client_taken(&r);
    let r = call(
        addr,
        "POST",
        &format!("{PATH}/drive/finish"),
        None,
        Some(json!({"url": "http://127.0.0.1:53682/?state=x&code=y", "clientId": "church-client.example", "clientSecret": DRIVE_SECRET})),
    )
    .await;
    own_client_taken(&r);

    // The sign-ins are nowhere in plain: no answer, no file of the data folder (the Site
    // Manager's stored state), no settings backup, not the audit.
    let r = call(addr, "GET", PATH, None, None).await;
    let text = String::from_utf8_lossy(&r.body).to_string();
    assert!(
        !text.contains(S3_SECRET) && !text.contains(RCLONE_PASS),
        "{text}"
    );
    for needle in [S3_SECRET, S3_KEY, RCLONE_PASS, DRIVE_SECRET] {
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
    assert!(audit_text.contains("cloudBackup"), "{audit_text}");
    // IDN's own lines of these changes are there (so the check reads IDN's audit too).
    assert!(
        audit.as_array().unwrap().iter().any(
            |e| e["source"] != "vesper" && e["action"].as_str().unwrap_or("").contains("cloud")
        ),
        "IDN's audit of the cloud backup isn't read: {audit_text}"
    );
    for (needle, what) in [
        (S3_SECRET, "the S3 secret"),
        (S3_KEY, "the S3 access key"),
        (RCLONE_PASS, "the rclone string"),
        (DRIVE_SECRET, "the Drive client's secret"),
    ] {
        assert!(
            !audit_text.contains(needle),
            "{what} in the audit: {audit_text}"
        );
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
#[ignore = "needs rclone v1.76.1 as IDN pins it: IDN_RCLONE=<path to it> (docs/PACKAGING.md, \"rclone\")"]
async fn back_up_now_copies_the_library_into_its_machines_folder() {
    assert!(
        rclone_here(),
        "IDN_RCLONE must name rclone v1.76.1 (the file IDN pins): {:?}",
        idn_rclone::rclone_path()
    );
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
    let mut set = folder_remote(&target);
    set["recordings"] = json!(false);
    ok(
        &call(addr, "PUT", PATH, None, Some(set)).await,
        200,
        "a folder remote",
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
