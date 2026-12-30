//! A lost server brought back from the site's cloud copies ([`protocol::cloud_restore`]).
//!
//! 1. **Its nightly backup** (`vesper-codex-….vcodex`, the cloud job `settings-vesper`) is
//!    fetched into this server's own backup folder and opened with its passphrase, before
//!    anything changes: a wrong passphrase is said here.
//! 2. **The site**: its own backup from the cloud copy, staged by the Site Manager. It keeps the
//!    storage sign-ins and the backups' passphrase, which the site inside the nightly backup
//!    doesn't; that one is used where the copy has no other.
//! 3. **The library and settings**, from the nightly backup
//!    ([`crate::codex::export::Exports::take_place`]). Then the server waits for its restart
//!    (whoever asked does it: the Launcher).
//! 4. **After the restart** ([`run`]): the media, what the lost server recorded, its folder in
//!    the copies taken over, its devices out of the site. What was asked for is kept in
//!    `<data>/machine/cloud-restore.json` until then, without any passphrase or sign-in: after a
//!    recovery file the restored site has them. A sign-in typed instead is carried over the
//!    restart in `cloud-restore-sign-in.json` beside it (mode 0600), and deleted once the site
//!    has it again. What fails is tried again ([`AGAIN`]), and said meanwhile.

use crate::Shared;
use crate::api::{AppState, Error, parse_body};
use crate::auth::Access;
use crate::site::restore::{BACKUP_JOB, CopyRestore, SignedIn};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use protocol::{
    ApiError, CloudRestore as Status, CloudRestoreDriveFinish, CloudRestoreLook, CloudRestoreStart,
    CloudRestoreStep, ErrorCode, TakePlaceRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// A step after the restart that failed is tried again after this.
const AGAIN: Duration = Duration::from_secs(30);
/// How often the media's progress is looked at.
const LOOK: Duration = Duration::from_secs(2);
/// The longest wait for this machine's Node to take the backup folder.
const NODE: Duration = Duration::from_secs(60);

/// What is left to do after the restart (`machine/cloud-restore.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Left {
    /// The lost server's folder in the copies.
    from: String,
    server_name: String,
    server_id: String,
    created_at: String,
    /// The site's devices that were the lost server.
    #[serde(default)]
    devices: Vec<String>,
    /// Jobs brought back already.
    #[serde(default)]
    done: Vec<String>,
    /// What didn't come.
    #[serde(default)]
    left: Vec<String>,
}

/// What was typed without a recovery file, until the restarted site has it.
#[derive(Serialize, Deserialize)]
struct SignIn {
    remote: SignedIn,
    /// The site's own backups' passphrase.
    passphrase: Option<String>,
}

/// The restore of this server, if one was asked for.
pub struct CloudRestore {
    file: PathBuf,
    state: Mutex<Status>,
    /// One at a time.
    running: tokio::sync::Mutex<()>,
}

impl CloudRestore {
    /// What `<data>/machine/` says is left to do.
    pub fn load(data: &Path) -> CloudRestore {
        let file = data.join("machine").join("cloud-restore.json");
        let mut state = Status::default();
        if let Some(l) = read(&file) {
            state = status_of(&l, CloudRestoreStep::Media);
        }
        CloudRestore {
            file,
            state: Mutex::new(state),
            running: tokio::sync::Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Status> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How it does.
    pub fn status(&self) -> Status {
        self.lock().clone()
    }

    fn step(&self, step: CloudRestoreStep) {
        let mut st = self.lock();
        st.step = step;
        st.problem = None;
    }

    fn sign_in_file(&self) -> PathBuf {
        self.file.with_file_name("cloud-restore-sign-in.json")
    }

    fn keep_sign_in(&self, s: &SignIn) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec(s).map_err(|e| internal(e.to_string()))?;
        vesper_core::fs::write_atomic_private(&self.sign_in_file(), &bytes)
            .map_err(|e| internal(e.to_string()))
    }

    fn sign_in(&self) -> Option<SignIn> {
        serde_json::from_slice(&std::fs::read(self.sign_in_file()).ok()?).ok()
    }

    fn forget_sign_in(&self) {
        let f = self.sign_in_file();
        match std::fs::remove_file(&f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("{}: {e}", f.display());
            }
            _ => {}
        }
    }

    fn write(&self, left: &Left) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec_pretty(left).map_err(|e| internal(e.to_string()))?;
        crate::codex::store::write_atomic(&self.file, &bytes).map_err(|e| internal(e.to_string()))
    }
}

fn internal(m: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Internal, m)
}

fn read(file: &Path) -> Option<Left> {
    let b = std::fs::read(file).ok()?;
    serde_json::from_slice(&b)
        .map_err(|e| tracing::warn!("{}: {e}", file.display()))
        .ok()
}

fn status_of(l: &Left, step: CloudRestoreStep) -> Status {
    Status {
        step,
        server_name: Some(l.server_name.clone()),
        server_id: Some(l.server_id.clone()),
        created_at: Some(l.created_at.clone()),
        left: l.left.clone(),
        ..Default::default()
    }
}

/// The routes under `/api/v1`.
pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/server/cloud-restore", get(status).post(start))
        .route("/server/cloud-restore/look", post(look))
        .route("/server/cloud-restore/drive/start", post(drive_start))
        .route("/server/cloud-restore/drive/finish", post(drive_finish))
}

type Who = (
    State<AppState>,
    axum::Extension<Access>,
    axum::Extension<SocketAddr>,
);

async fn status((State(app), axum::Extension(access), axum::Extension(peer)): Who) -> Response {
    match crate::codex::api::admin(&app, &access, peer, "cloudRestore.status", &json!({})).await {
        Ok(_) => axum::Json(app.shared.cloud_restore.status()).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn look(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Response {
    let action = "cloudRestore.look";
    let actor = match crate::codex::api::admin(&app, &access, peer, action, &json!({})).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let req: CloudRestoreLook = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let site = app.shared.site.clone();
    match blocking(move || site.restore_found(&actor, &req.place)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

/// A Google sign-in for a restore without a recovery file: Google's page.
async fn drive_start(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> Response {
    let action = "cloudRestore.driveStart";
    let actor = match crate::codex::api::admin(&app, &access, peer, action, &json!({})).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let site = app.shared.site.clone();
    match blocking(move || site.restore_drive_start(&actor)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn drive_finish(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Response {
    let action = "cloudRestore.driveFinish";
    let actor = match crate::codex::api::admin(&app, &access, peer, action, &json!({})).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let req: CloudRestoreDriveFinish = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let site = app.shared.site.clone();
    match blocking(move || site.restore_drive_finish(&actor, &req.url)).await {
        Ok(()) => axum::Json(json!({})).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn start(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Response {
    let action = "cloudRestore.start";
    let actor = match crate::codex::api::admin(&app, &access, peer, action, &json!({})).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let req: CloudRestoreStart = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let by = crate::api::change_by(&app.shared);
    let sh = app.shared.clone();
    let cr = &sh.cloud_restore;
    {
        // Asked again while it runs, or once the restart is due: how it does.
        let mut st = cr.lock();
        if !matches!(
            st.step,
            CloudRestoreStep::None | CloudRestoreStep::Failed | CloudRestoreStep::Done
        ) {
            return axum::Json(st.clone()).into_response();
        }
        *st = Status {
            step: CloudRestoreStep::Backup,
            ..Default::default()
        };
    }
    let sh2 = sh.clone();
    tokio::spawn(async move {
        let cr = &sh2.cloud_restore;
        let _one = cr.running.lock().await;
        if let Err(e) = bring_back(&app, &actor, req, by).await {
            tracing::warn!("the restore from the cloud stopped: {}", e.message);
            let mut st = cr.lock();
            st.step = CloudRestoreStep::Failed;
            st.problem = Some(e.message);
        }
    });
    axum::Json(cr.status()).into_response()
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| internal(e.to_string()))?
}

/// The lost server's newest nightly backup in `folder` that opens with `passphrase` (never this
/// server's own, made since): its bytes and manifest. Newest first by name, which has its time.
fn newest_backup(
    folder: &Path,
    passphrase: &str,
    own_id: &str,
) -> Result<(Vec<u8>, protocol::ExportManifest), ApiError> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "vcodex"))
        .collect();
    names.sort();
    let mut refused = None;
    for p in names.into_iter().rev() {
        let bytes = std::fs::read(&p).map_err(|e| internal(format!("{}: {e}", p.display())))?;
        match crate::codex::export::open(&bytes, passphrase) {
            Ok(o) if o.manifest.server_id == own_id => {}
            Ok(o) => return Ok((bytes, o.manifest)),
            // (An older one may have been made with an older passphrase; the newest counts.)
            Err(e) => {
                refused.get_or_insert(e);
            }
        }
    }
    Err(match refused {
        Some(e) => {
            tracing::info!("the lost server's backup doesn't open: {}", e.message);
            ApiError::invalid(
                "passphrase",
                "The nightly backup didn't open. Check its passphrase: the one typed in Oriel when nightly backups were turned on.",
            )
        }
        None => ApiError::new(
            ErrorCode::NotFound,
            "The copy holds no nightly backup of that server.",
        ),
    })
}

/// What the site's own backup may open with: the passphrase typed for it, or else the others
/// typed (most churches have one for all).
fn site_passphrases(req: &CloudRestoreStart) -> Vec<String> {
    let given = |p: &Option<String>| p.clone().filter(|p| !p.is_empty());
    if let Some(p) = given(&req.site_passphrase) {
        return vec![p];
    }
    let mut all: Vec<String> = given(&req.place.recovery_passphrase).into_iter().collect();
    if !req.passphrase.is_empty() && !all.contains(&req.passphrase) {
        all.push(req.passphrase.clone());
    }
    all
}

/// Steps 1 to 3 of the module's docs.
async fn bring_back(
    app: &AppState,
    actor: &crate::site::Actor,
    req: CloudRestoreStart,
    by: model::ChangeBy,
) -> Result<(), ApiError> {
    let sh = &app.shared;
    let cr = &sh.cloud_restore;
    let folder = crate::codex::export::Paths::new(&app.codex.data().root).default_folder();
    std::fs::create_dir_all(&folder).map_err(|e| internal(format!("{}: {e}", folder.display())))?;

    // 1. The nightly backup, once this machine's Node knows the folder it goes to.
    let (nodes, f) = (sh.mosaic.nodes(), folder.clone());
    blocking(move || {
        let until = std::time::Instant::now() + NODE;
        while let Err(e) = nodes.tell_exports(&f) {
            if std::time::Instant::now() >= until {
                return Err(ApiError::new(
                    ErrorCode::Unavailable,
                    format!("This PC's IDN Node isn't ready: {e}"),
                ));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    })
    .await?;
    let (site, a, place, from) = (
        sh.site.clone(),
        actor.clone(),
        req.place.clone(),
        req.from.clone(),
    );
    let there = blocking(move || {
        let there = site
            .restore_found(&a, &place)?
            .servers
            .into_iter()
            .find(|s| s.folder == from)
            .ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("There is no copy of {from}."))
            })?;
        if !there.backup {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!(
                    "{} has no nightly backup in the copy, so its songs and settings can't come back from there.",
                    there.name
                ),
            ));
        }
        site.restore_backups(&a, &place, &from)?;
        Ok(there)
    })
    .await?;
    let own_id = sh.auth.identity().id.to_string();
    let (f, pass) = (folder, req.passphrase.clone());
    let (bytes, manifest) = blocking(move || newest_backup(&f, &pass, &own_id)).await?;
    {
        let mut st = cr.lock();
        st.server_name = Some(manifest.server_name.clone());
        st.server_id = Some(manifest.server_id.clone());
        st.created_at = Some(manifest.created_at.clone());
    }

    // 2. The site.
    cr.step(CloudRestoreStep::Site);
    let mut site_pass = None;
    if there.site {
        let (site, a, place, from) = (
            sh.site.clone(),
            actor.clone(),
            req.place.clone(),
            req.from.clone(),
        );
        let pass = site_passphrases(&req);
        let opened = blocking(move || {
            site.restore_site(
                &a,
                &place,
                &from,
                &pass,
                (
                    crate::codex::export::import::KEEP_API_KEYS,
                    crate::codex::export::import::KEEP_LOGIN_TOKENS,
                ),
            )
        })
        .await?;
        site_pass = Some(opened);
    }

    // 3. The library and the settings.
    cr.step(CloudRestoreStep::Library);
    let up = sh
        .exports
        .upload(&app.codex, axum::body::Body::from(bytes))
        .await?;
    let took = sh
        .exports
        .take_place(
            &app.codex,
            &app.show,
            &up.id,
            TakePlaceRequest {
                passphrase: req.passphrase,
                without_site: there.site,
            },
            by,
        )
        .await?;
    let left = Left {
        from: req.from,
        server_name: manifest.server_name,
        server_id: manifest.server_id,
        created_at: manifest.created_at,
        devices: manifest.devices,
        done: Vec::new(),
        left: took.problem.into_iter().collect(),
    };
    cr.forget_sign_in();
    if let Some(remote) = sh.site.restore_signed_in(&req.place)? {
        cr.keep_sign_in(&SignIn {
            remote,
            passphrase: site_pass,
        })?;
    }
    cr.write(&left)?;
    *cr.lock() = status_of(&left, CloudRestoreStep::Restart);
    tracing::info!(server = %left.server_name, "the lost server is in place: a restart is due");
    Ok(())
}

/// Step 4: what the restart left to do, when there is something. Until `stop`.
pub async fn run(sh: Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    let Some(mut left) = read(&sh.cloud_restore.file) else {
        return;
    };
    loop {
        let (sh2, l) = (sh.clone(), left.clone());
        let (l, r) = match tokio::task::spawn_blocking(move || finish(&sh2, l)).await {
            Ok(v) => v,
            Err(e) => (left.clone(), Err(e.to_string())),
        };
        left = l;
        let cr = &sh.cloud_restore;
        match r {
            Ok(()) => {
                if let Err(e) = std::fs::remove_file(&cr.file) {
                    tracing::warn!("{}: {e}", cr.file.display());
                }
                let mut st = cr.lock();
                *st = Status {
                    items_here: st.items_here,
                    items: st.items,
                    ..status_of(&left, CloudRestoreStep::Done)
                };
                drop(st);
                tracing::info!(server = %left.server_name, left = left.left.len(), "everything of the lost server is back");
                return;
            }
            Err(why) => {
                tracing::info!("the lost server's media: {why}; tried again");
                cr.lock().problem = Some(why);
                if let Err(e) = cr.write(&left) {
                    tracing::warn!("{}", e.message);
                }
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(AGAIN) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
    }
}

/// One go at what is left; what is done is noted in `l`. `Err`: why it waits.
fn finish(sh: &Arc<Shared>, mut l: Left) -> (Left, Result<(), String>) {
    let r = finish_steps(sh, &mut l);
    (l, r)
}

fn finish_steps(sh: &Arc<Shared>, l: &mut Left) -> Result<(), String> {
    let site = &sh.site;
    let say = |e: ApiError| e.message;
    if let Some(s) = sh.cloud_restore.sign_in() {
        let others = site
            .restore_sign_in(&s.remote, s.passphrase.as_deref())
            .map_err(say)?;
        l.left.extend(
            others
                .into_iter()
                .map(|n| format!("{n}: sign in to this storage again")),
        );
        sh.cloud_restore
            .write(l)
            .map_err(|e| format!("what is done can't be noted: {}", e.message))?;
        sh.cloud_restore.forget_sign_in();
    }
    let jobs = site.restore_jobs_of(&l.from).map_err(say)?;
    // The library first: a service needs it. (An open playlist's items go before the others,
    // then those of the upcoming, marked and recently used playlists: the media library asks for them.)
    let mut mine: Vec<String> = jobs
        .into_iter()
        .filter(|j| (j == "library" || j.starts_with("recordings-")) && !l.done.contains(j))
        .collect();
    mine.sort_by_key(|j| j != "library");
    for job in mine {
        let since = match site.restore_job(&job, &l.from) {
            Ok(t) => t,
            Err(e) if job == "library" => return Err(e.message),
            // (Cantor or the switcher isn't on here yet, so nothing says where they go.)
            Err(e) => {
                l.left.push(format!("{}: {}", job_name(&job), e.message));
                l.done.push(job);
                continue;
            }
        };
        let end = loop {
            // The upcoming, marked and recently used playlists' media before the rest.
            crate::codex::keep::restore_order(sh);
            std::thread::sleep(LOOK);
            match site.restore_state(&job, since).map_err(say)? {
                Some(r) if r.running => sh.cloud_restore.progress(&job, &r),
                Some(r) => break r,
                None => {}
            }
        };
        if !end.error.is_empty() {
            return Err(end.error);
        }
        sh.cloud_restore.progress(&job, &end);
        l.left.extend(end.left);
        l.done.push(job);
        sh.cloud_restore
            .write(l)
            .map_err(|e| format!("what is done can't be noted: {}", e.message))?;
    }
    site.restore_adopt(&l.from).map_err(say)?;
    site.restore_forget(&l.devices);
    Ok(())
}

/// What a job's files are, for people.
fn job_name(job: &str) -> &str {
    match job {
        "recordings-desk" => "Cantor's recordings",
        "recordings-switcher" => "Transept's recordings",
        BACKUP_JOB => "the nightly backups",
        other => other,
    }
}

impl CloudRestore {
    fn progress(&self, job: &str, r: &CopyRestore) {
        let mut st = self.lock();
        st.problem = None;
        if job == "library" {
            (st.items_here, st.items, st.bytes_owed) = (r.items_here, r.items, r.bytes_owed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_survives_the_restart_without_a_secret() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            CloudRestore::load(dir.path()).status().step,
            CloudRestoreStep::None
        );
        let cr = CloudRestore::load(dir.path());
        let left = Left {
            from: "OLD (ab12cd)".into(),
            server_name: "Booth".into(),
            server_id: "id-1".into(),
            devices: vec!["fp".into()],
            ..Default::default()
        };
        cr.write(&left).unwrap();
        let st = CloudRestore::load(dir.path()).status();
        assert_eq!(st.step, CloudRestoreStep::Media);
        assert_eq!(st.server_name.as_deref(), Some("Booth"));
        assert_eq!(read(&cr.file), Some(left));
    }

    #[test]
    fn a_typed_sign_in_is_kept_private_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("machine")).unwrap();
        let cr = CloudRestore::load(dir.path());
        assert!(cr.sign_in().is_none());
        cr.forget_sign_in();
        cr.keep_sign_in(&SignIn {
            remote: SignedIn::Drive("from Google".into()),
            passphrase: Some("a passphrase".into()),
        })
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(cr.sign_in_file()).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        let s = CloudRestore::load(dir.path()).sign_in().unwrap();
        assert!(s.remote == SignedIn::Drive("from Google".into()));
        assert_eq!(s.passphrase.as_deref(), Some("a passphrase"));
        cr.forget_sign_in();
        assert!(cr.sign_in().is_none());
    }

    #[test]
    fn the_sites_backup_is_tried_with_the_passphrases_typed() {
        let mut req: CloudRestoreStart = serde_json::from_value(serde_json::json!({
            "place": {"recovery": "AAAA", "recoveryPassphrase": "file"},
            "from": "OLD (ab12cd)", "passphrase": "nightly",
        }))
        .unwrap();
        assert_eq!(site_passphrases(&req), ["file", "nightly"]);
        req.passphrase = "file".into();
        assert_eq!(site_passphrases(&req), ["file"]);
        req.site_passphrase = Some("site".into());
        assert_eq!(site_passphrases(&req), ["site"]);
    }

    #[test]
    fn a_folder_without_a_backup_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let e = newest_backup(dir.path(), "a passphrase", "me").unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
        std::fs::write(dir.path().join("vesper-codex-x.vcodex"), b"junk").unwrap();
        let e = newest_backup(dir.path(), "a passphrase", "me").unwrap_err();
        assert_eq!(e.field.as_deref(), Some("passphrase"));
    }
}
