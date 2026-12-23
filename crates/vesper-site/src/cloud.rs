//! Cloud backup (`/api/v1/site/cloud-backup`, admins only): a thin typed layer over IDN's
//! Site Manager, which does it all (idn-site-manager §SM.8.2; IDN docs/MEDIA-API.md "Backup to
//! the cloud"): the setting (`cloud_backup`), a copy now (`cloud_backup_now`), the read-back
//! check (`cloud_backup_verify`), the Google Drive sign-in
//! (`cloud_drive_start` → `{url}`, then `cloud_drive_finish {url}`) and the status's `cloud`.
//! Vesper keeps nothing of it: the sign-in is IDN's, sealed with this machine's key.
//!
//! - **Through IDN's host calls** (v0.4.31-Beta66 on): the changes are typed commands
//!   (`typed::SiteCommand::{CloudBackup, CloudBackupNow, CloudBackupVerify, CloudDriveStart,
//!   CloudDriveFinish}`) run as the person asking (`host::Handle::run_from`: IDN checks their
//!   role and audits the change as theirs), the state is `host::Handle::cloud_status`.
//! - **Alerts and the read-back check.** IDN watches every copy: one that fails or hasn't
//!   finished for `overdue_days` is marked ([`CloudJob::failing`], [`CloudJob::overdue`], from
//!   the status's `copies`), and its events `cloud_backup_failed` / `cloud_backup_overdue`
//!   reach the site's alerts. `cloud_backup_verify` reads the copies back without restoring
//!   them ([`CloudVerify`]).
//! - **Sign-ins never come back out.** Answers are built field by field from IDN's status
//!   (which never carries a sign-in and shows an S3 access key only by its last characters):
//!   no secret, no token, no rclone connection string.
//! - **The program.** rclone v1.76.1 ships beside the server (docs/PACKAGING.md); IDN runs only
//!   that exact file ([`idn_rclone::rclone_path`], `IDN_RCLONE` overriding,
//!   [`idn_rclone::checked`]). Its state is in the answer ([`CloudProgram`]); a copy asked for
//!   while it is missing is refused with IDN's own words.

use super::*;
use protocol::{
    CloudBackup, CloudBackupPut, CloudBackupSettings, CloudDriveFinish, CloudDriveStart,
    CloudDriveUrl, CloudHolds, CloudJob, CloudMachine, CloudProgram, CloudRemote, CloudRemoteKind,
    CloudRemoteSet, CloudVerify, CloudVerifyReport, CloudVerifyResult, CloudVerifyRunning,
    CloudVerifyStart,
};

fn bad(msg: impl Into<String>) -> ApiError {
    api_err(ErrorCode::BadRequest, msg)
}

/// A text of IDN's JSON (`""` when absent or not text).
fn text_of(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// Some text, or `None` when absent or empty.
fn some_text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// A time of IDN's (Unix seconds), `None` for 0 or absent.
fn some_time(v: &Value) -> Option<u64> {
    v.as_u64().filter(|t| *t > 0)
}

/// Whether `s` is a speed rclone takes as a cap: digits, an optional fraction, an optional
/// `K`/`M`/`G` (bytes a second); "" no cap.
pub(crate) fn limit_ok(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let num = s.trim_end_matches(['K', 'M', 'G', 'k', 'm', 'g']);
    if s.len() - num.len() > 1 || num.is_empty() {
        return false;
    }
    let mut parts = num.splitn(2, '.');
    let whole = parts.next().unwrap_or_default();
    let frac = parts.next();
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

/// Vesper's checks of a `PUT` (IDN checks the rest).
pub(crate) fn checked_put(want: &CloudBackupPut) -> Result<(), ApiError> {
    if want.from_hour > 23 || want.to_hour > 23 {
        return Err(bad("the hours are 0 to 23"));
    }
    if want.keep_days > protocol::CLOUD_KEEP_DAYS_MAX {
        return Err(bad(format!(
            "removed files are kept at most {} days",
            protocol::CLOUD_KEEP_DAYS_MAX
        )));
    }
    if want
        .overdue_days
        .is_some_and(|d| d > protocol::CLOUD_OVERDUE_DAYS_MAX)
    {
        return Err(bad(format!(
            "a copy is called late after at most {} days (0: never)",
            protocol::CLOUD_OVERDUE_DAYS_MAX
        )));
    }
    if want.hold_back_percent.is_some_and(|p| p > 100) {
        return Err(bad("the hold-back share is 0 to 100 percent"));
    }
    if !limit_ok(want.limit.trim()) {
        return Err(bad(format!(
            "the speed cap {:?} isn't a speed (e.g. 625K or 5M)",
            want.limit
        )));
    }
    if let Some(r) = &want.remote {
        remote_of(r)?;
    }
    Ok(())
}

/// A new remote as IDN takes it (`idn_rclone::Remote`), checked.
pub(crate) fn remote_of(r: &CloudRemoteSet) -> Result<idn_rclone::Remote, ApiError> {
    let t = |s: &str| s.trim().to_string();
    match r.kind {
        CloudRemoteKind::Folder => {
            if r.path.trim().is_empty() {
                return Err(bad("a folder remote needs its folder's full path"));
            }
            Ok(idn_rclone::Remote::Folder {
                path: t(&r.path),
                mount: None,
                // Never made: a folder that isn't there is a disk taken out or a share not
                // mounted, and copies made then would land on the wrong disk.
                create: false,
            })
        }
        CloudRemoteKind::S3 => {
            if r.bucket.trim().is_empty() {
                return Err(bad("an S3 remote needs its bucket"));
            }
            if r.access_key.trim().is_empty() || r.secret_key.trim().is_empty() {
                return Err(bad(
                    "an S3 remote needs its access key and secret key (both, every time it is set)",
                ));
            }
            let provider = match r.provider.trim() {
                "" => "Other".to_string(),
                p => p.to_string(),
            };
            Ok(idn_rclone::Remote::S3 {
                provider,
                endpoint: t(&r.endpoint),
                region: t(&r.region),
                access_key: t(&r.access_key),
                secret_key: t(&r.secret_key),
                bucket: t(&r.bucket),
                path: t(&r.path),
            })
        }
        CloudRemoteKind::Rclone => {
            if r.connection.trim().is_empty() {
                return Err(bad("an rclone remote needs its connection string"));
            }
            Ok(idn_rclone::Remote::Rclone {
                fs: t(&r.connection),
            })
        }
        CloudRemoteKind::Drive => Err(bad(
            "Google Drive is set by signing in (drive/start, then drive/finish)",
        )),
        CloudRemoteKind::None => Err(bad("which remote: folder, s3 or rclone")),
    }
}

/// IDN's `cloud_backup` command for a `PUT`.
pub(crate) fn command_of(want: &CloudBackupPut) -> Result<SiteCommand, ApiError> {
    Ok(SiteCommand::CloudBackup {
        on: Some(want.on),
        remote: match &want.remote {
            Some(r) => Some(remote_of(r)?.to_json()),
            None => None,
        },
        folder: Some(want.folder.trim().to_string()),
        from_hour: Some(want.from_hour),
        to_hour: Some(want.to_hour),
        limit: Some(want.limit.trim().to_string()),
        keep_days: Some(want.keep_days),
        hold_back_percent: want.hold_back_percent,
        overdue_days: want.overdue_days,
        site: Some(want.site),
        library: Some(want.library),
        recordings: Some(want.recordings),
        settings: Some(want.program_settings),
    })
}

/// What a `PUT` is audited with: never a sign-in.
fn audit_detail(want: &CloudBackupPut) -> Value {
    json!({
        "on": want.on,
        "remote": want.remote.as_ref().map(|r| r.kind),
        "folder": want.folder,
        "fromHour": want.from_hour,
        "toHour": want.to_hour,
        "limit": want.limit,
        "keepDays": want.keep_days,
        "overdueDays": want.overdue_days,
        "site": want.site,
        "library": want.library,
        "recordings": want.recordings,
        "programSettings": want.program_settings,
        "holdBackPercent": want.hold_back_percent,
    })
}

/// The remote as IDN's status shows it (`remote`: its kind and everything but the sign-in),
/// field by field: never a sign-in, an rclone connection string never (it may hold one).
pub(crate) fn remote_from_idn(v: &Value) -> CloudRemote {
    let kind = match v["kind"].as_str().unwrap_or_default() {
        "drive" => CloudRemoteKind::Drive,
        "s3" => CloudRemoteKind::S3,
        "folder" => CloudRemoteKind::Folder,
        "rclone" => CloudRemoteKind::Rclone,
        _ => CloudRemoteKind::None,
    };
    let mut r = CloudRemote {
        kind,
        sign_in_set: matches!(
            kind,
            CloudRemoteKind::Drive | CloudRemoteKind::S3 | CloudRemoteKind::Rclone
        ),
        ..Default::default()
    };
    match kind {
        CloudRemoteKind::Folder => r.path = some_text(&v["path"]),
        CloudRemoteKind::S3 => {
            r.path = some_text(&v["path"]);
            r.provider = some_text(&v["provider"]);
            r.endpoint = some_text(&v["endpoint"]);
            r.region = some_text(&v["region"]);
            r.bucket = some_text(&v["bucket"]);
            // Masked by IDN (`…1a2b`); masked again here should it ever come whole.
            r.access_key = some_text(&v["access_key"]).map(|k| masked(&k));
        }
        CloudRemoteKind::Drive => r.path = some_text(&v["folder"]),
        _ => {}
    }
    r
}

/// A key as it may be shown: IDN's masked form as is (`…1a2b`), anything longer cut to its
/// last 4 characters the same way.
pub(crate) fn masked(k: &str) -> String {
    if k.starts_with('…') && k.chars().count() <= 5 {
        return k.to_string();
    }
    let n = k.chars().count();
    if n < 8 {
        return String::new();
    }
    format!("…{}", k.chars().skip(n - 4).collect::<String>())
}

/// The settings in IDN's status (never the sign-in).
pub(crate) fn settings_from_idn(c: &Value) -> CloudBackupSettings {
    let hour = |v: &Value| v.as_u64().unwrap_or(0).min(23) as u8;
    CloudBackupSettings {
        on: c["on"].as_bool().unwrap_or(false),
        remote: remote_from_idn(&c["remote"]),
        folder: text_of(&c["folder"]),
        from_hour: hour(&c["from_hour"]),
        to_hour: hour(&c["to_hour"]),
        limit: text_of(&c["limit"]),
        keep_days: c["keep_days"].as_u64().unwrap_or(0) as u32,
        overdue_days: c["overdue_days"].as_u64().unwrap_or(0) as u32,
        site: c["site"].as_bool().unwrap_or(false),
        library: c["library"].as_bool().unwrap_or(false),
        recordings: c["recordings"].as_bool().unwrap_or(false),
        program_settings: c["settings"].as_bool().unwrap_or(false),
        hold_back_percent: c["hold_back_percent"].as_u64().unwrap_or(0).min(100) as u32,
    }
}

/// One job of a copy's status (`Backup::status`'s `jobs`, the site job's `note`).
pub(crate) fn job_from_idn(j: &Value) -> CloudJob {
    CloudJob {
        name: text_of(&j["name"]),
        folder: text_of(&j["folder"]),
        running: j["running"].as_bool().unwrap_or(false),
        last_ok: some_time(&j["last_ok"]),
        last_error: some_text(&j["last_error"]),
        failing: false,
        failed_at: some_time(&j["failed_at"]),
        overdue: false,
        bytes: j["bytes"].as_u64().unwrap_or(0),
        files: j["files"].as_u64().unwrap_or(0),
        retry_at: some_time(&j["retry_at"]),
        warning: some_text(&j["warning"]),
        note: some_text(&j["note"]),
    }
}

/// A copy's status (`{"program", "machine", "jobs"}`): its jobs, and why its program isn't
/// running (`program`: text when it says a problem).
fn copy_from_idn(b: &Value) -> (Vec<CloudJob>, Option<String>, Option<String>) {
    let jobs = b["jobs"]
        .as_array()
        .map(|a| a.iter().map(job_from_idn).collect())
        .unwrap_or_default();
    (
        jobs,
        program_problem(&b["program"]),
        some_text(&b["machine"]),
    )
}

/// A copy's `program` field as a problem: a text that isn't a plain "running" word.
fn program_problem(p: &Value) -> Option<String> {
    let t = some_text(p)?;
    match t.as_str() {
        "ok" | "running" | "started" | "ready" => None,
        _ => Some(t),
    }
}

/// IDN's status's `cloud` as Vesper's answer: this server's own copy first, then each machine
/// (`names`: the site's machines' names by fingerprint, for those IDN gives none).
pub(crate) fn backup_from_idn(
    c: &Value,
    names: &HashMap<String, String>,
    program: CloudProgram,
) -> CloudBackup {
    let settings = settings_from_idn(c);
    let mut machines = Vec::new();
    let mut running = false;
    // This server's copy (the site's backups, the library it serves, Voice's recordings).
    let here = &c["here"];
    {
        let (jobs, problem, _) = copy_from_idn(here);
        running |= jobs.iter().any(|j| j.running);
        machines.push(CloudMachine {
            fingerprint: String::new(),
            name: "This server".to_string(),
            here: true,
            online: true,
            folder: some_text(&c["machine"]),
            holds: None,
            jobs,
            problem,
            plan_error: some_text(&here["plan_error"]),
        });
    }
    if let Some(ms) = c["machines"].as_object() {
        let mut list: Vec<CloudMachine> = ms
            .iter()
            .map(|(fp, m)| {
                let answer = &m["answer"];
                let (jobs, problem, _) = copy_from_idn(&answer["backup"]);
                let has = &answer["has"];
                let holds = has.is_object().then(|| CloudHolds {
                    library: has["library"].as_bool().unwrap_or(false),
                    recordings: has["recordings"].as_bool().unwrap_or(false),
                    settings: has["settings"].as_bool().unwrap_or(false),
                    sync: has["sync"].as_bool().unwrap_or(false),
                });
                let name = some_text(&m["name"])
                    .or_else(|| names.get(fp).cloned())
                    .unwrap_or_else(|| fp.chars().take(12).collect());
                CloudMachine {
                    fingerprint: fp.clone(),
                    name,
                    here: false,
                    online: m["online"].as_bool().unwrap_or(false),
                    folder: some_text(&m["folder"]),
                    holds,
                    jobs,
                    problem,
                    plan_error: some_text(&answer["plan_error"]),
                }
            })
            .collect();
        list.sort_by_key(|m| m.name.to_lowercase());
        running |= list.iter().flat_map(|m| &m.jobs).any(|j| j.running);
        machines.extend(list);
    }
    marks_from_idn(&c["copies"], &mut machines, names);
    CloudBackup {
        settings,
        program: CloudProgram { running, ..program },
        sign_in_error: some_text(&c["sign_in_error"]),
        now_at: some_time(&c["now_at"]),
        machines,
        verify: verify_from_idn(&c["verify"]),
    }
}

/// What IDN's watch says of each copy (the status's `copies`: `[{folder, job, machine,
/// fingerprint, last_ok, failed_at, last_error, failing, overdue, since}]`), onto the jobs:
/// a machine's by its fingerprint, this server's by an empty one. A copy the watch knows that
/// no machine's answer lists (a machine not heard from since the restart) is added to it, so a
/// failing copy is never left out; one of a machine not listed at all, failing or late, gets
/// that machine an offline row of its own (named as the site lists it (`names`), else by the
/// copy's `machine`, else by its fingerprint's start), never this server's.
fn marks_from_idn(
    copies: &Value,
    machines: &mut Vec<CloudMachine>,
    names: &HashMap<String, String>,
) {
    let Some(copies) = copies.as_array() else {
        return;
    };
    for c in copies {
        let fp = text_of(&c["fingerprint"]);
        let job = text_of(&c["job"]);
        let failing = c["failing"].as_bool().unwrap_or(false);
        let overdue = c["overdue"].as_bool().unwrap_or(false);
        let at = if fp.is_empty() {
            machines.iter().position(|m| m.here)
        } else {
            match machines.iter().position(|m| !m.here && m.fingerprint == fp) {
                Some(i) => Some(i),
                None if failing || overdue => {
                    let folder = some_text(&c["machine"]);
                    let name = names
                        .get(&fp)
                        .cloned()
                        .or_else(|| folder.clone())
                        .unwrap_or_else(|| fp.chars().take(12).collect());
                    machines.push(CloudMachine {
                        fingerprint: fp.clone(),
                        name,
                        here: false,
                        online: false,
                        folder,
                        holds: None,
                        jobs: Vec::new(),
                        problem: None,
                        plan_error: None,
                    });
                    Some(machines.len() - 1)
                }
                None => None,
            }
        };
        let Some(m) = at.map(|i| &mut machines[i]) else {
            continue;
        };
        match m.jobs.iter_mut().find(|j| j.name == job) {
            Some(j) => {
                j.failing = failing;
                j.overdue = overdue;
                j.failed_at = some_time(&c["failed_at"]).or(j.failed_at);
                if j.last_error.is_none() {
                    j.last_error = some_text(&c["last_error"]);
                }
            }
            None if failing || overdue => m.jobs.push(CloudJob {
                name: job,
                folder: text_of(&c["folder"]),
                last_ok: some_time(&c["last_ok"]),
                last_error: some_text(&c["last_error"]),
                failing,
                failed_at: some_time(&c["failed_at"]),
                overdue,
                ..Default::default()
            }),
            None => {}
        }
    }
}

/// The status's `verify` (`{running: null | {started, job, machine, done, of, copy}, last}`).
pub(crate) fn verify_from_idn(v: &Value) -> CloudVerify {
    let n = |x: &Value| x.as_u64().unwrap_or(0);
    let paths = |x: &Value| -> Vec<String> {
        x.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let running = v["running"].is_object().then(|| {
        let r = &v["running"];
        CloudVerifyRunning {
            started: n(&r["started"]),
            done: n(&r["done"]),
            of: n(&r["of"]),
            copy: some_text(&r["copy"]),
        }
    });
    let last = v["last"].is_object().then(|| {
        let l = &v["last"];
        CloudVerifyReport {
            ok: l["ok"].as_bool().unwrap_or(false),
            started: n(&l["started"]),
            took_ms: n(&l["took_ms"]),
            stopped: l["stopped"].as_bool().unwrap_or(false),
            error: some_text(&l["error"]),
            copies: n(&l["copies"]),
            failed: n(&l["failed"]),
            checked: n(&l["checked"]),
            bytes: n(&l["bytes"]),
            missing: n(&l["missing"]),
            mismatched: n(&l["mismatched"]),
            unreadable: n(&l["unreadable"]),
            results: l["results"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| CloudVerifyResult {
                            job: text_of(&r["job"]),
                            machine: text_of(&r["machine"]),
                            folder: text_of(&r["folder"]),
                            ok: r["ok"].as_bool().unwrap_or(false),
                            checked: n(&r["checked"]),
                            missing: n(&r["missing"]),
                            mismatched: n(&r["mismatched"]),
                            unreadable: n(&r["unreadable"]),
                            missing_paths: paths(&r["missing_paths"]),
                            mismatched_paths: paths(&r["mismatched_paths"]),
                            unreadable_paths: paths(&r["unreadable_paths"]),
                            error: some_text(&r["error"]),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    });
    CloudVerify { running, last }
}

/// rclone on this server, as IDN would run it.
fn program_here() -> CloudProgram {
    match idn_rclone::rclone_path() {
        None => CloudProgram {
            installed: false,
            problem: Some(idn_rclone::NOT_INSTALLED.to_string()),
            running: false,
        },
        Some(p) => match checked_cached(&p, &CHECKED, idn_rclone::checked) {
            Ok(()) => CloudProgram {
                installed: true,
                problem: None,
                running: false,
            },
            Err(e) => CloudProgram {
                installed: false,
                problem: Some(e),
                running: false,
            },
        },
    }
}

/// Which program file a check was of: its path, size and modified time.
type ProgramKey = (PathBuf, u64, std::time::SystemTime);

/// The last check of the backup program and its answer ([`checked_cached`]).
type CheckedCache = Mutex<Option<(ProgramKey, Result<(), String>)>>;

/// The last [`idn_rclone::checked`] of rclone here: it reads the whole program (its SHA-256),
/// and every read of the cloud backup page asks.
static CHECKED: CheckedCache = Mutex::new(None);

/// `check` of the program at `p`, its answer kept in `cache` while the file's path, size and
/// modified time stay the same (asked again whenever one changes, or they can't be read).
fn checked_cached(
    p: &Path,
    cache: &CheckedCache,
    check: impl Fn(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let key = std::fs::metadata(p)
        .ok()
        .and_then(|m| Some((p.to_path_buf(), m.len(), m.modified().ok()?)));
    let Some(key) = key else {
        return check(p).map_err(|e| e.to_string());
    };
    if let Some((k, r)) = lock(cache).as_ref()
        && *k == key
    {
        return r.clone();
    }
    let r = check(p).map_err(|e| e.to_string());
    *lock(cache) = Some((key, r.clone()));
    r
}

// ---- the Site Manager --------------------------------------------------------------------------

/// Runs a cloud command on the site's Site Manager as `who`, from `actor`'s client and
/// address: IDN checks their role and audits it as theirs.
fn run_cloud(
    h: &host::Handle,
    who: &str,
    actor: &Actor,
    cmd: &SiteCommand,
) -> Result<Value, ApiError> {
    h.run_from(who, &actor.caller(), cmd).map_err(from_idn)
}

impl Site {
    /// The running Site Manager (with its API: IDN's host calls need it), or why there is none.
    fn cloud_handle(&self) -> Result<Arc<host::Handle>, ApiError> {
        let Some(h) = self.handle() else {
            if self.enrolled_elsewhere() {
                return Err(api_err(
                    ErrorCode::Unavailable,
                    "this server is a machine of another server's site: that site's server has its cloud backup",
                ));
            }
            return Err(not_running());
        };
        if h.api().is_none() {
            return Err(api_err(
                ErrorCode::Unavailable,
                format!(
                    "the Site Manager runs without its API{}: cloud backup needs it",
                    h.api_error().map(|e| format!(" ({e})")).unwrap_or_default()
                ),
            ));
        }
        Ok(h)
    }

    /// The site's machines' names by fingerprint, as the site lists them.
    fn machine_names(&self) -> HashMap<String, String> {
        self.handle()
            .map(|h| {
                h.device_health()
                    .into_iter()
                    .filter(|d| !d.name.trim().is_empty())
                    .map(|d| (d.fingerprint, d.name))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn cloud_now(&self, h: &host::Handle) -> Result<CloudBackup, ApiError> {
        let cloud = h.cloud_status().ok_or_else(not_running)?;
        Ok(backup_from_idn(
            &cloud,
            &self.machine_names(),
            program_here(),
        ))
    }

    /// `GET /api/v1/site/cloud-backup` (admins).
    pub fn cloud_backup(&self, actor: &Actor) -> Result<CloudBackup, ApiError> {
        self.require(actor, Role::Admin)?;
        let h = self.cloud_handle()?;
        self.cloud_now(&h)
    }

    /// `PUT /api/v1/site/cloud-backup` (admins): the whole setting, a new remote with its
    /// sign-in when given (else the one set stays).
    pub fn put_cloud_backup(
        &self,
        actor: &Actor,
        want: CloudBackupPut,
    ) -> Result<CloudBackup, ApiError> {
        let detail = audit_detail(&want);
        let r = (|| -> Result<CloudBackup, ApiError> {
            let who = self.require(actor, Role::Admin)?;
            checked_put(&want)?;
            let h = self.cloud_handle()?;
            run_cloud(&h, &who, actor, &command_of(&want)?)?;
            self.cloud_now(&h)
        })();
        self.audit(
            actor,
            "cloudBackup",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::CloudBackup]);
        }
        r
    }

    /// `POST /api/v1/site/cloud-backup/now` (admins): a copy now, here and on every machine.
    /// Refused while the backup program is missing.
    pub fn cloud_backup_now(&self, actor: &Actor) -> Result<CloudBackup, ApiError> {
        let r = (|| -> Result<CloudBackup, ApiError> {
            let who = self.require(actor, Role::Admin)?;
            let h = self.cloud_handle()?;
            let p = program_here();
            if !p.installed {
                return Err(api_err(
                    ErrorCode::Unavailable,
                    p.problem
                        .unwrap_or_else(|| idn_rclone::NOT_INSTALLED.to_string()),
                ));
            }
            run_cloud(&h, &who, actor, &SiteCommand::CloudBackupNow {})?;
            self.cloud_now(&h)
        })();
        self.audit(
            actor,
            "cloudBackupNow",
            &json!({}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::CloudBackup]);
        }
        r
    }

    /// `POST /api/v1/site/cloud-backup/drive/start` (admins): Google's page for a Drive
    /// sign-in, to open in the person's browser.
    pub fn cloud_drive_start(
        &self,
        actor: &Actor,
        req: CloudDriveStart,
    ) -> Result<CloudDriveUrl, ApiError> {
        let r = (|| -> Result<CloudDriveUrl, ApiError> {
            let who = self.require(actor, Role::Admin)?;
            let h = self.cloud_handle()?;
            let own = |v: &Option<String>| {
                v.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let v = run_cloud(
                &h,
                &who,
                actor,
                &SiteCommand::CloudDriveStart {
                    client_id: own(&req.client_id),
                    client_secret: own(&req.client_secret),
                },
            )?;
            let url = some_text(&v["url"]).ok_or_else(|| {
                api_err(
                    ErrorCode::Unavailable,
                    "the Site Manager gave no Google page",
                )
            })?;
            Ok(CloudDriveUrl { url })
        })();
        let detail =
            json!({"ownClient": req.client_id.as_deref().is_some_and(|s| !s.trim().is_empty())});
        self.audit(
            actor,
            "cloudDriveStart",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        r
    }

    /// `POST /api/v1/site/cloud-backup/drive/finish` (admins): the address the browser ended
    /// on, pasted back: Google Drive becomes where copies go.
    pub fn cloud_drive_finish(
        &self,
        actor: &Actor,
        req: CloudDriveFinish,
    ) -> Result<CloudBackup, ApiError> {
        let r = (|| -> Result<CloudBackup, ApiError> {
            let who = self.require(actor, Role::Admin)?;
            let url = req.url.trim();
            if url.is_empty() {
                return Err(bad("paste the address your browser ended on"));
            }
            let h = self.cloud_handle()?;
            let own = |v: &Option<String>| {
                v.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            run_cloud(
                &h,
                &who,
                actor,
                &SiteCommand::CloudDriveFinish {
                    url: url.to_string(),
                    folder: None,
                    shared_drive: None,
                    client_id: own(&req.client_id),
                    client_secret: own(&req.client_secret),
                },
            )?;
            self.cloud_now(&h)
        })();
        self.audit(
            actor,
            "cloudDriveFinish",
            &json!({}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::CloudBackup]);
        }
        r
    }

    /// `POST /api/v1/site/cloud-backup/verify` (admins): the copies read back, all or one
    /// job's and/or machine's. Answers at once; the answer's `verify` follows it.
    pub fn cloud_backup_verify(
        &self,
        actor: &Actor,
        req: CloudVerifyStart,
    ) -> Result<CloudBackup, ApiError> {
        let only = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let (job, machine) = (only(&req.job), only(&req.machine));
        let detail = json!({"job": job, "machine": machine});
        let r = (|| -> Result<CloudBackup, ApiError> {
            let who = self.require(actor, Role::Admin)?;
            let h = self.cloud_handle()?;
            run_cloud(
                &h,
                &who,
                actor,
                &SiteCommand::CloudBackupVerify { job, machine },
            )?;
            self.cloud_now(&h)
        })();
        self.audit(
            actor,
            "cloudBackupVerify",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::CloudBackup]);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_caps() {
        for ok in ["", "5M", "625K", "1.5M", "100", "2G", "10k"] {
            assert!(limit_ok(ok), "{ok}");
        }
        for no in ["M", "5MM", "5 M", "-5M", "1.M", ".5M", "5T", "five"] {
            assert!(!limit_ok(no), "{no}");
        }
    }

    #[test]
    fn put_checks() {
        let mut p = CloudBackupPut {
            on: true,
            from_hour: 1,
            to_hour: 5,
            keep_days: 30,
            ..Default::default()
        };
        assert!(checked_put(&p).is_ok());
        p.to_hour = 24;
        assert!(checked_put(&p).is_err());
        p.to_hour = 5;
        p.keep_days = protocol::CLOUD_KEEP_DAYS_MAX + 1;
        assert!(checked_put(&p).is_err());
        p.keep_days = 30;
        p.hold_back_percent = Some(101);
        assert!(checked_put(&p).is_err());
        p.hold_back_percent = Some(100);
        assert!(checked_put(&p).is_ok());
        p.limit = "fast".into();
        assert!(checked_put(&p).is_err());
        p.limit = "5M".into();
        p.remote = Some(CloudRemoteSet {
            kind: CloudRemoteKind::Drive,
            ..Default::default()
        });
        assert!(checked_put(&p).is_err(), "Drive is a sign-in");
        p.remote = Some(CloudRemoteSet {
            kind: CloudRemoteKind::S3,
            bucket: "b".into(),
            access_key: "AKIA0000".into(),
            ..Default::default()
        });
        assert!(checked_put(&p).is_err(), "the secret is needed");
    }

    #[test]
    fn remotes_go_to_idn_whole_with_their_sign_in() {
        let body = command_of(&CloudBackupPut {
            on: true,
            remote: Some(CloudRemoteSet {
                kind: CloudRemoteKind::S3,
                bucket: " church-backup ".into(),
                access_key: "AKIAEXAMPLE0001".into(),
                secret_key: "s3cr3t-example".into(),
                ..Default::default()
            }),
            folder: "Vesper".into(),
            from_hour: 1,
            to_hour: 5,
            limit: "5M".into(),
            keep_days: 30,
            overdue_days: Some(3),
            site: true,
            library: true,
            recordings: false,
            program_settings: true,
            hold_back_percent: Some(80),
        })
        .unwrap()
        .body();
        assert_eq!(body["remote"]["kind"], "s3", "{body}");
        assert_eq!(body["remote"]["bucket"], "church-backup", "{body}");
        assert_eq!(body["remote"]["provider"], "Other", "{body}");
        assert_eq!(body["from_hour"], 1);
        assert_eq!(body["keep_days"], 30);
        assert_eq!(body["recordings"], false);
        assert_eq!(body["overdue_days"], 3);
        assert_eq!(body["settings"], true, "the programs' settings copies");
        assert_eq!(body["hold_back_percent"], 80);
        let kept = command_of(&CloudBackupPut::default()).unwrap().body();
        assert!(kept.get("remote").is_none(), "no remote: the one set stays");
        assert!(
            kept.get("overdue_days").is_none(),
            "no days: the ones set stay"
        );
        assert!(
            kept.get("hold_back_percent").is_none(),
            "no share: the one set stays"
        );
        assert_eq!(kept["settings"], false, "settings copies off unless asked");
    }

    #[test]
    fn answers_never_carry_a_sign_in() {
        // Even should IDN's status ever carry one, only the named fields are taken.
        let c = json!({
            "on": true,
            "remote": {"kind": "s3", "bucket": "b", "access_key": "AKIAEXAMPLE0001",
                       "secret_key": "s3cr3t-example", "provider": "Wasabi"},
            "folder": "Vesper", "from_hour": 1, "to_hour": 5, "limit": "5M", "keep_days": 30,
            "site": true, "library": true, "recordings": true, "settings": true,
            "hold_back_percent": 50, "sign_in_error": "the sign-in is sealed for another machine",
        });
        let out = backup_from_idn(&c, &HashMap::new(), CloudProgram::default());
        assert!(out.settings.program_settings);
        assert_eq!(out.settings.hold_back_percent, 50);
        assert_eq!(
            out.sign_in_error.as_deref(),
            Some("the sign-in is sealed for another machine")
        );
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains("s3cr3t"), "{text}");
        assert!(!text.contains("AKIAEXAMPLE"), "{text}");
        assert_eq!(out.settings.remote.access_key.as_deref(), Some("…0001"));
        assert!(out.settings.remote.sign_in_set);
        let r = remote_from_idn(&json!({"kind": "rclone", "fs": ":sftp,pass=hunter2:x"}));
        assert!(!serde_json::to_string(&r).unwrap().contains("hunter2"));
        assert_eq!(masked("…1a2b"), "…1a2b");
        assert_eq!(masked("short"), "");
    }

    #[test]
    fn failing_and_late_copies_are_marked_on_their_jobs() {
        let c = json!({
            "on": true, "overdue_days": 2,
            "here": {"jobs": [{"name": "site", "folder": "Vesper/site/Server/current",
                               "last_ok": 100, "last_error": "old trouble"}]},
            "machines": {"aa11": {"online": true, "folder": "Stage PC (aa11)", "answer": {
                "backup": {"jobs": [{"name": "library", "last_ok": 50}]},
                "has": {"library": true, "recordings": false, "settings": true, "sync": false},
                "plan_error": "the plan can't be read"}}},
            "copies": [
                {"job": "site", "fingerprint": "", "failing": false, "overdue": false,
                 "last_error": "old trouble"},
                {"job": "library", "fingerprint": "aa11", "failing": true, "overdue": true,
                 "failed_at": 70, "last_error": "the remote refused"},
                // Known to the watch only: its machine's answer has no such job.
                {"job": "recordings", "fingerprint": "aa11", "failing": false, "overdue": true,
                 "folder": "Vesper/recordings/Stage PC (aa11)", "last_ok": 10},
                // Machines no answer lists: rows of their own, never this server's.
                {"job": "site", "fingerprint": "bb22", "failing": true, "overdue": false,
                 "machine": "Lobby PC (bb22)", "last_error": "the remote refused"},
                {"job": "library", "fingerprint": "cc33dd44ee55ff66", "failing": false,
                 "overdue": true, "last_ok": 5},
                {"job": "library", "fingerprint": "ee77", "failing": false, "overdue": true},
                // Neither failing nor late: no row for it.
                {"job": "library", "fingerprint": "ff88", "failing": false, "overdue": false},
            ],
        });
        let names = HashMap::from([("ee77".to_string(), "Office PC".to_string())]);
        let out = backup_from_idn(&c, &names, CloudProgram::default());
        assert_eq!(out.settings.overdue_days, 2);
        let here = &out.machines[0];
        assert!(here.here);
        assert_eq!(
            here.jobs.len(),
            1,
            "no other machine's copy on this server's"
        );
        assert!(!here.jobs[0].failing && !here.jobs[0].overdue);
        assert_eq!(here.jobs[0].last_error.as_deref(), Some("old trouble"));
        let row = |fp: &str| out.machines.iter().find(|m| m.fingerprint == fp);
        let lobby = row("bb22").expect("a row for an unlisted machine");
        assert!(!lobby.here && !lobby.online);
        assert_eq!(lobby.name, "Lobby PC (bb22)", "named by the copy's machine");
        assert_eq!(lobby.folder.as_deref(), Some("Lobby PC (bb22)"));
        assert!(lobby.jobs[0].failing && lobby.jobs[0].name == "site");
        let short = row("cc33dd44ee55ff66").unwrap();
        assert_eq!(short.name, "cc33dd44ee55", "its fingerprint's start");
        assert!(short.jobs[0].overdue);
        assert_eq!(short.jobs[0].last_ok, Some(5));
        assert_eq!(
            row("ee77").unwrap().name,
            "Office PC",
            "the site's name first"
        );
        assert!(row("ff88").is_none());
        let pc = &out.machines[1];
        assert!(pc.holds.as_ref().unwrap().settings);
        assert_eq!(pc.plan_error.as_deref(), Some("the plan can't be read"));
        assert_eq!(here.plan_error, None);
        let lib = pc.jobs.iter().find(|j| j.name == "library").unwrap();
        assert!(lib.failing && lib.overdue);
        assert_eq!(lib.failed_at, Some(70));
        assert_eq!(lib.last_error.as_deref(), Some("the remote refused"));
        let rec = pc.jobs.iter().find(|j| j.name == "recordings").unwrap();
        assert!(rec.overdue && !rec.failing, "a late copy is never left out");
        assert_eq!(rec.last_ok, Some(10));
    }

    #[test]
    fn the_programs_check_is_kept_while_its_file_is_the_same() {
        let dir = std::env::temp_dir().join(format!("vesper-rclone-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rclone");
        std::fs::write(&p, b"not the program").unwrap();
        let cache: CheckedCache = Mutex::new(None);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let check = |_: &Path| -> std::io::Result<()> {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(std::io::Error::other("another version"))
        };
        for _ in 0..3 {
            assert_eq!(
                checked_cached(&p, &cache, check),
                Err("another version".to_string())
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "checked once");
        // Another file there (another size): checked again.
        std::fs::write(&p, b"the program, replaced").unwrap();
        let _ = checked_cached(&p, &cache, check);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // Another path: checked again.
        let q = dir.join("rclone-other");
        std::fs::write(&q, b"the program, replaced").unwrap();
        let _ = checked_cached(&q, &cache, check);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        // Missing: never kept.
        let gone = dir.join("missing");
        let _ = checked_cached(&gone, &cache, check);
        let _ = checked_cached(&gone, &cache, check);
        assert_eq!(calls.load(Ordering::SeqCst), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_read_back_check_as_idn_reports_it() {
        assert_eq!(verify_from_idn(&json!(null)), CloudVerify::default());
        let v = verify_from_idn(&json!({
            "running": {"started": 5, "job": null, "machine": null, "done": 1, "of": 3,
                        "copy": "Vesper/library/Server"},
            "last": {"ok": false, "started": 1, "took_ms": 900, "stopped": false,
                     "copies": 2, "failed": 1, "files": 9, "checked": 8, "bytes": 4096,
                     "missing": 1, "mismatched": 0, "unreadable": 0,
                     "results": [{"job": "library", "machine": "Server", "folder": "Vesper/library/Server",
                                  "ok": false, "checked": 8, "missing": 1, "mismatched": 0,
                                  "unreadable": 0, "missing_paths": ["Loops/blue.mp4"],
                                  "mismatched_paths": [], "unreadable_paths": []}]},
        }));
        let run = v.running.unwrap();
        assert_eq!((run.done, run.of), (1, 3));
        assert_eq!(run.copy.as_deref(), Some("Vesper/library/Server"));
        let last = v.last.unwrap();
        assert!(!last.ok);
        assert_eq!((last.copies, last.failed, last.missing), (2, 1, 1));
        assert_eq!(last.results[0].missing_paths, ["Loops/blue.mp4"]);
    }
}
