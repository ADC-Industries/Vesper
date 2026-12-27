//! Cloud backup (`/api/v1/site/cloud-backup`, admins only): a thin typed layer over IDN's
//! Site Manager, which does it all: the setting (`cloud_backup`, which names a storage location:
//! [`super::storage`]), a copy now (`cloud_backup_now`), the read-back check
//! (`cloud_backup_verify`), the site's scheduled backups (`backup_schedule`) and the status's
//! `cloud`.
//!
//! - **Through IDN's host calls**: the changes are typed commands run as the person asking
//!   (`host::Handle::run_from`: IDN checks their role and audits the change as theirs), the
//!   state is `host::Handle::backups_status`: the scheduled backups' and the cloud copy's.
//! - **Alerts and the read-back check.** IDN watches every copy: one that fails or hasn't
//!   finished for `overdue_days` is marked ([`CloudJob::failing`], [`CloudJob::overdue`], from
//!   the status's `copies`), and its events `cloud_backup_failed` / `cloud_backup_overdue`
//!   reach the site's alerts. `cloud_backup_verify` reads the copies back without restoring
//!   them ([`CloudVerify`]).
//! - **The program.** rclone v1.76.1 ships beside the server (docs/PACKAGING.md); IDN runs only
//!   that exact file ([`idn_rclone::rclone_path`], `IDN_RCLONE` overriding,
//!   [`idn_rclone::checked`]). Its state is in the answer ([`CloudProgram`]); a copy asked for
//!   while it is missing is refused with IDN's own words.

use super::*;
use protocol::{
    CloudBackup, CloudBackupPut, CloudBackupSettings, CloudHolds, CloudJob, CloudMachine,
    CloudNotCopied, CloudProgram, CloudVerify, CloudVerifyReport, CloudVerifyResult,
    CloudVerifyRunning, CloudVerifyStart, SiteBackups, SiteBackupsPut, StorageKind,
};

pub(super) fn bad(msg: impl Into<String>) -> ApiError {
    api_err(ErrorCode::BadRequest, msg)
}

/// A text of IDN's JSON (`""` when absent or not text).
pub(super) fn text_of(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// Some text, or `None` when absent or empty.
pub(super) fn some_text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// A time of IDN's (Unix seconds), `None` for 0 or absent.
pub(super) fn some_time(v: &Value) -> Option<u64> {
    v.as_u64().filter(|t| *t > 0)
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
    if want.on && want.location.trim().is_empty() {
        return Err(bad("choose where copies go first"));
    }
    Ok(())
}

/// IDN's `cloud_backup` command for a `PUT`.
pub(crate) fn command_of(want: &CloudBackupPut) -> SiteCommand {
    SiteCommand::CloudBackup {
        on: Some(want.on),
        location: Some(want.location.trim().to_string()),
        folder: Some(want.folder.trim().to_string()),
        from_hour: Some(want.from_hour),
        to_hour: Some(want.to_hour),
        keep_days: Some(want.keep_days),
        hold_back_percent: want.hold_back_percent,
        leftover_hours: None,
        overdue_days: want.overdue_days,
        site: Some(want.site),
        library: Some(want.library),
        recordings: Some(want.recordings),
        settings: Some(want.program_settings),
    }
}

/// Vesper's checks of the scheduled backups (`had`: a passphrase was set before).
fn checked_backups(want: &SiteBackupsPut, had: bool) -> Result<(), ApiError> {
    if !(1..=24 * 30).contains(&want.every_hours) {
        return Err(bad("a backup is made every 1 to 720 hours"));
    }
    if !(1..=365).contains(&want.keep) {
        return Err(bad("1 to 365 backups are kept"));
    }
    match want.passphrase.as_deref().filter(|p| !p.is_empty()) {
        Some(p) if p.chars().count() < protocol::BACKUP_PASSPHRASE_MIN => Err(bad(format!(
            "the passphrase needs at least {} characters",
            protocol::BACKUP_PASSPHRASE_MIN
        ))),
        None if want.on && !had => Err(bad("the site's backups need a passphrase first")),
        _ => Ok(()),
    }
}

/// The site's scheduled backups in IDN's status (`backups`): as set, and the last one made.
fn site_backups_from_idn(b: &Value) -> SiteBackups {
    let n = |v: &Value| v.as_u64().unwrap_or(0) as u32;
    SiteBackups {
        on: b["on"].as_bool().unwrap_or(false),
        every_hours: n(&b["every_hours"]),
        keep: n(&b["keep"]),
        passphrase_set: b["passphrase_set"].as_bool().unwrap_or(false),
        last_at: some_time(&b["last_at"]),
        last_error: some_text(&b["last_error"]),
    }
}

/// What a `PUT` is audited with.
fn audit_detail(want: &CloudBackupPut) -> Value {
    json!({
        "on": want.on,
        "location": want.location,
        "folder": want.folder,
        "fromHour": want.from_hour,
        "toHour": want.to_hour,
        "keepDays": want.keep_days,
        "overdueDays": want.overdue_days,
        "site": want.site,
        "library": want.library,
        "recordings": want.recordings,
        "programSettings": want.program_settings,
        "holdBackPercent": want.hold_back_percent,
    })
}

/// The settings in IDN's status.
pub(crate) fn settings_from_idn(c: &Value) -> CloudBackupSettings {
    let hour = |v: &Value| v.as_u64().unwrap_or(0).min(23) as u8;
    CloudBackupSettings {
        on: c["on"].as_bool().unwrap_or(false),
        location: text_of(&c["location"]),
        folder: text_of(&c["folder"]),
        from_hour: hour(&c["from_hour"]),
        to_hour: hour(&c["to_hour"]),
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
        held: j["held"].as_bool().unwrap_or(false),
        location_failed: j["location_failed"].as_bool().unwrap_or(false),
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
        location_error: some_text(&c["location_error"]),
        site_backups: SiteBackups::default(),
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
            not_copied: n(&l["not_copied"]),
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
                            not_copied: n(&r["not_copied"]),
                            missing_paths: paths(&r["missing_paths"]),
                            mismatched_paths: paths(&r["mismatched_paths"]),
                            unreadable_paths: paths(&r["unreadable_paths"]),
                            not_copied_files: r["not_copied_files"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .map(|f| CloudNotCopied {
                                            path: text_of(&f["path"]),
                                            reason: text_of(&f["reason"]),
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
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
            needed: false,
            problem: Some(idn_rclone::NOT_INSTALLED.to_string()),
            running: false,
        },
        Some(p) => match checked_cached(&p, &CHECKED, idn_rclone::checked) {
            Ok(()) => CloudProgram {
                installed: true,
                needed: false,
                problem: None,
                running: false,
            },
            Err(e) => CloudProgram {
                installed: false,
                needed: false,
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
pub(super) fn run_cloud(
    h: &host::Handle,
    who: &str,
    actor: &Actor,
    cmd: &SiteCommand,
) -> Result<Value, ApiError> {
    h.run_from(who, &actor.caller(), cmd).map_err(from_idn)
}

impl Site {
    /// The running Site Manager (with its API: IDN's host calls need it), or why there is none.
    pub(super) fn cloud_handle(&self) -> Result<Arc<host::Handle>, ApiError> {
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
        let st = h.backups_status().map_err(from_idn)?;
        let mut b = backup_from_idn(&st["cloud"], &self.machine_names(), program_here());
        b.program.needed = self.needs_program(&b.settings.location);
        b.site_backups = site_backups_from_idn(&st["backups"]);
        Ok(b)
    }

    /// How the site's scheduled backups and cloud copies stand, for the "Check Ready"
    /// check: `None` when this server doesn't run the site. Not for answers as it is (its
    /// texts are the admins'), and without the backup program's check, which may read the
    /// whole program. Blocking.
    pub fn backups_stand(&self) -> Option<CloudBackup> {
        let h = self.cloud_handle().ok()?;
        let st = h.backups_status().ok()?;
        let mut b = backup_from_idn(&st["cloud"], &self.machine_names(), CloudProgram::default());
        b.site_backups = site_backups_from_idn(&st["backups"]);
        Some(b)
    }

    /// Whether the storage location `id` is reached through rclone (IDN's own code reaches a
    /// folder and S3 storage).
    fn needs_program(&self, id: &str) -> bool {
        self.storage_now()
            .locations
            .iter()
            .any(|l| l.id == id && !matches!(l.remote.kind, StorageKind::Folder | StorageKind::S3))
    }

    /// `GET /api/v1/site/cloud-backup` (admins).
    pub fn cloud_backup(&self, actor: &Actor) -> Result<CloudBackup, ApiError> {
        self.require(actor, Role::Admin)?;
        let h = self.cloud_handle()?;
        self.cloud_now(&h)
    }

    /// `PUT /api/v1/site/cloud-backup` (admins): the whole setting.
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
            run_cloud(&h, &who, actor, &command_of(&want))?;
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
            let now = self.cloud_now(&h)?;
            if now.program.needed && !now.program.installed {
                return Err(api_err(
                    ErrorCode::Unavailable,
                    now.program
                        .problem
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

    /// `PUT /api/v1/site/cloud-backup/site-backups` (admins): the site's scheduled backups.
    pub fn put_site_backups(
        &self,
        actor: &Actor,
        want: SiteBackupsPut,
    ) -> Result<CloudBackup, ApiError> {
        let pass = want.passphrase.as_deref().filter(|p| !p.is_empty());
        let detail = json!({
            "on": want.on, "everyHours": want.every_hours, "keep": want.keep,
            "newPassphrase": pass.is_some(),
        });
        let r = (|| -> Result<CloudBackup, ApiError> {
            let who = self.require(actor, Role::Admin)?;
            let h = self.cloud_handle()?;
            let st = h.backups_status().map_err(from_idn)?;
            let set = site_backups_from_idn(&st["backups"]);
            checked_backups(&want, set.passphrase_set)?;
            run_cloud(
                &h,
                &who,
                actor,
                &SiteCommand::BackupSchedule {
                    on: Some(want.on),
                    every_hours: Some(want.every_hours),
                    keep: Some(want.keep),
                    // The cloud copy's `site` job sends them on: no second way there.
                    location: None,
                    folder: None,
                    passphrase: pass.map(Into::into),
                },
            )?;
            self.cloud_now(&h)
        })();
        self.audit(
            actor,
            "siteBackups",
            &detail,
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
    fn put_checks() {
        let mut p = CloudBackupPut {
            on: true,
            location: "loc-1".into(),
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
        p.location = String::new();
        assert!(checked_put(&p).is_err(), "on needs a location");
        p.on = false;
        assert!(checked_put(&p).is_ok(), "off needs none");
    }

    #[test]
    fn scheduled_backups_need_a_passphrase() {
        let want = |on, passphrase: Option<&str>| SiteBackupsPut {
            on,
            every_hours: 24,
            keep: 14,
            passphrase: passphrase.map(str::to_string),
        };
        assert!(checked_backups(&want(true, None), false).is_err());
        assert!(checked_backups(&want(true, Some("")), false).is_err());
        assert!(checked_backups(&want(true, Some("short")), true).is_err());
        assert!(checked_backups(&want(true, Some("long enough")), false).is_ok());
        assert!(
            checked_backups(&want(true, None), true).is_ok(),
            "set before"
        );
        assert!(checked_backups(&want(false, None), false).is_ok());
        let mut w = want(false, None);
        w.every_hours = 0;
        assert!(checked_backups(&w, false).is_err());
    }

    #[test]
    fn the_scheduled_backups_as_idn_tells_them() {
        let b = site_backups_from_idn(&json!({
            "on": true, "every_hours": 12, "keep": 5, "passphrase_set": true,
            "last_at": 1_790_000_000u64, "last_error": "", "files": [],
        }));
        assert_eq!((b.on, b.every_hours, b.keep), (true, 12, 5));
        assert!(b.passphrase_set);
        assert_eq!(b.last_at, Some(1_790_000_000));
        assert_eq!(b.last_error, None);
        let never = site_backups_from_idn(&json!({"on": false, "last_at": 0}));
        assert_eq!((never.last_at, never.passphrase_set), (None, false));
    }

    #[test]
    fn the_setting_goes_to_idn_whole() {
        let body = command_of(&CloudBackupPut {
            on: true,
            location: " loc-1 ".into(),
            folder: "Vesper".into(),
            from_hour: 1,
            to_hour: 5,
            keep_days: 30,
            overdue_days: Some(3),
            site: true,
            library: true,
            recordings: false,
            program_settings: true,
            hold_back_percent: Some(80),
        })
        .body();
        assert_eq!(body["location"], "loc-1", "{body}");
        assert_eq!(body["from_hour"], 1);
        assert_eq!(body["keep_days"], 30);
        assert_eq!(body["recordings"], false);
        assert_eq!(body["overdue_days"], 3);
        assert_eq!(body["settings"], true, "the programs' settings copies");
        assert_eq!(body["hold_back_percent"], 80);
        let kept = command_of(&CloudBackupPut::default()).body();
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
    fn the_status_as_idn_gives_it() {
        let c = json!({
            "on": true, "location": "loc-1", "folder": "Vesper", "from_hour": 1, "to_hour": 5,
            "keep_days": 30, "site": true, "library": true, "recordings": true, "settings": true,
            "hold_back_percent": 50, "location_error": "no storage location loc-1",
            "here": {"jobs": [{"name": "library", "held": true, "running": false},
                              {"name": "site", "location_failed": true}]},
        });
        let out = backup_from_idn(&c, &HashMap::new(), CloudProgram::default());
        assert_eq!(out.settings.location, "loc-1");
        assert!(out.settings.program_settings);
        assert_eq!(out.settings.hold_back_percent, 50);
        assert_eq!(
            out.location_error.as_deref(),
            Some("no storage location loc-1")
        );
        let jobs = &out.machines[0].jobs;
        assert!(jobs[0].held && !jobs[0].running);
        assert!(jobs[1].location_failed);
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
                     "missing": 1, "mismatched": 0, "unreadable": 0, "not_copied": 1,
                     "results": [{"job": "library", "machine": "Server", "folder": "Vesper/library/Server",
                                  "ok": false, "checked": 8, "missing": 1, "mismatched": 0,
                                  "unreadable": 0, "missing_paths": ["Loops/blue.mp4"],
                                  "mismatched_paths": [], "unreadable_paths": [], "not_copied": 1,
                                  "not_copied_files": [{"path": "Loops/Red.mp4", "reason": "Loops/RED.mp4"}]}]},
        }));
        let run = v.running.unwrap();
        assert_eq!((run.done, run.of), (1, 3));
        assert_eq!(run.copy.as_deref(), Some("Vesper/library/Server"));
        let last = v.last.unwrap();
        assert!(!last.ok);
        assert_eq!((last.copies, last.failed, last.missing), (2, 1, 1));
        assert_eq!(last.results[0].missing_paths, ["Loops/blue.mp4"]);
        assert_eq!((last.not_copied, last.results[0].not_copied), (1, 1));
        assert_eq!(last.results[0].not_copied_files[0].path, "Loops/Red.mp4");
    }
}
