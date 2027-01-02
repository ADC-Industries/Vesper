//! The site's REST routes (`/api/v1/site/...`). Every route needs a paired client or the
//! server machine, like the rest of the API; changes, the audit and logs also need a site role,
//! which the site's access setup decides ([`super::Actor`]; README, "Site access and
//! pairing").
//!
//! | Route | |
//! |---|---|
//! | `GET /site` | `SiteStatus` (running, join mode, ports, who you are) |
//! | `PUT /site/name` | `SiteName {name}` → `SiteName`: the site's name (admins; the server machine during first-run setup: [`super::naming`]; a body of at most 4 KiB, else `413`) |
//! | `GET/PUT /site/settings` | `SiteSettings` `{enabled, joinMode, access}` (admins; `If-Match`) |
//! | `GET/POST/DELETE /site/session` | `SiteSession`; sign a session in `{user, password}` (`users`); end the session |
//! | `POST/DELETE /site/unlock` | unlock a session with the admin password `{password}` (`operatorPcs`); lock again |
//! | `PUT /site/admin-password` | `SetAdminPassword {current?, password}` (admins with `current`; the server machine without: the reset) |
//! | `POST /site/setup`, `POST /site/setup/take-over` | `FinishSetup {access, adminPassword?}`: the site is set up; take the setup over |
//! | `GET /site/pcs`, `PUT/DELETE /site/pcs/{id}`, `DELETE /site/pcs/me` | `SitePc[]`; rename or a new role; Remove (every key revoked); the caller's own Oriel-only row |
//! | `GET/POST /site/pairing-codes`, `DELETE /site/pairing-codes/{id}` | minted pairing codes with a role (admins) |
//! | `GET /site/join-requests` | `JoinRequestInfo[]` |
//! | `POST /site/join-requests/{id}/approve`, `…/deny` | `204` |
//! | `POST/DELETE /site/pairing` | open `{seconds?}` / close the approval window |
//! | `GET/POST /site/join-code` | the site code (`404` none) / a new one (earlier ones taken back) |
//! | `GET /site/join-codes`, `DELETE /site/join-codes/{id}` | codes waiting; take one back |
//! | `GET /site/devices`, `GET/DELETE /site/devices/{fp}` | `SiteDevice[]`; one; Remove (revoke) |
//! | `POST /site/devices/{fp}/allow` | let a removed or denied machine ask again |
//! | `POST /site/devices/{fp}/identify`, `…/restart`, `…/logs` | `{seconds?}`, `{service}`, fetch logs |
//! | `POST /site/devices/{fp}/relay` | `SetDeviceRelay {on}`: mark a pairing relay, or not (admins) |
//! | `POST /site/devices/{fp}/link-test` | a link test of a machine on the site's link (operators): `SiteDevice`, its `link.test` running; `409` "Busy: try when it is idle" while the link carries over 2 Mbit/s |
//! | `GET/POST /site/off-site-joins`, `DELETE …/{id}` | admins: `OffSiteJoin[]` (never the token); make one, `OffSiteJoinMake {name?, hours?}` → `201 OffSiteJoinMade {join, token}` (the `IDNJ1-…` token this once, always one that waits: the machine only asks, in `/site/pairings` as `j<n>`; `409` without a public address for remote access); take an unused one back, or refuse the machine asking with it ([`super::offsite`]) |
//! | `GET/PUT /site/link-need` | `SiteLinkNeed` (what the site needs of a link; `503` while the link doesn't run here); `PUT` (admins) `SiteLinkNeedPut`, those given change |
//! | `GET /site/devices/{fp}/logs`, `…/logs/{snapshot}/{file}` | `LogSnapshot[]`; a file (text) |
//! | `GET/POST /site/alerts/acknowledged`, `POST …/acknowledged/undo` | `AcknowledgedAlert[]`, newest first; `AcknowledgeAlert {key, text, machine?}` and `UndoAcknowledge {key}` (admins) → the list ([`super::acknowledged`]) |
//! | `GET /site/users`, `PUT/DELETE /site/users/{name}` | `SiteUser[]`; add / change (`If-Match`); remove |
//! | `PUT /site/password` | `{password}`: the site password (admins) |
//! | `POST /site/tokens`, `DELETE /site/tokens/{user}` | `IssuedToken`; withdraw a user's or a client's (`vesper:<client id>`) tokens |
//! | `GET /site/pairings` | `PairingRequest[]`: clients waiting for approval (here, relayed, and machines asking off site to join: `askingToJoin`, ids `j<n>`) |
//! | `POST /site/pairings/{id}/approve`, `…/deny` | `204` (admins; approve takes `{role?}`, deny `{reason?}`) |
//! | `GET /site/api-keys` | `SiteApiKey[]`: the site's named keys |
//! | `DELETE /site/api-keys/{id}` | revoke a named site key (a paired client's): it stops on every machine (admins) |
//! | `GET /site/membership` | `SiteMembership`: this server in another server's site |
//! | `POST /site/join` | `JoinSite {server?, code?}` → `SiteMembership` (admins; `409` while this site has other machines) |
//! | `POST /site/leave` | `204`: leave it; this server runs its own site again (admins) |
//! | `GET/PUT /site/remote-access` | `RemoteAccess {settings, status, stunDefault}` (`503` while the site's Site Manager doesn't run here); `PUT` takes `RemoteAccessSettings`, the whole setting (admins; `If-Match`): the Site Manager's part applied at once, Vesper's public addresses and router starting the Site Manager again when changed ([`super::remote`]) |
//! | `GET/PUT /site/cloud-backup` | `CloudBackup {settings, program, nowAt, machines, verify}` (admins; `503` while the site's Site Manager or its API doesn't run here); `PUT` takes `CloudBackupPut`, the whole setting ([`super::cloud`]) |
//! | `POST /site/cloud-backup/verify` | `CloudVerifyStart {job?, machine?}` (or no body): the copies read back without restoring them, answered at once → `CloudBackup` whose `verify` follows it (admins) |
//! | `POST /site/cloud-backup/now` | a copy now, here and on every machine → `CloudBackup` (admins; `503` while the backup program is missing) |
//! | `PUT /site/cloud-backup/site-backups` | `SiteBackupsPut {on, everyHours, keep, passphrase?}`: the site's scheduled backups → `CloudBackup` (admins) |
//! | `GET /site/storage` | `SiteStorage {locations, hold}`: the storage locations, never a sign-in (admins) ([`super::storage`]) |
//! | `POST /site/storage/locations`, `PUT/DELETE …/{id}`, `POST …/{id}/test` | `StorageAdd`, `StorageChange` → `StorageChanged {id, storage}`; remove (refused while used) and test → `SiteStorage` (admins) |
//! | `POST /site/storage/drive/start`, `…/drive/finish` | `StorageDriveStart` → `StorageDriveUrl {url}` (Google's page); `StorageDriveFinish {url, name or id}` (the address the browser ended on) → `StorageChanged` (admins) |
//! | `PUT /site/storage/auto-pause` | `StorageAutoPause {on}`: transfers paused by themselves during a service → `SiteStorage` (admins) |
//! | `PUT /site/storage/hold` | `StorageHoldSet {mode, limit?, liftAfterS?}`: transfers held or slowed for a service → `SiteStorage` (admins) |
//! | `POST /site/storage/recovery` | `StorageRecovery {passphrase}` → `StorageRecoveryFile {name, data}`: every location with its sign-in, encrypted (admins) |
//! | `GET /site/audit?n=` | `SiteAuditEntry[]`, newest first |
//! | `GET /site/events?n=` | `SiteEvent[]`, newest first (the cloud backup's error texts for admins only) |

use super::{Actor, Site};
use crate::auth::Access;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{FromRef, Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use protocol::{ApiError, ErrorCode};
use std::net::SocketAddr;
use std::sync::Arc;
use vesper_core::change::ConfigError;
use vesper_core::http::{ApiResult, Error, err, if_match, ok, parse_body, with_etag};

/// The state of the site's handlers: the site.
type AppState = Arc<Site>;

/// The routes, to merge into `/api/v1`: over any router state that gives the site.
pub fn routes<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Router::new()
        .route("/site", get(status))
        .route(
            "/site/name",
            axum::routing::put(put_name).layer(axum::extract::DefaultBodyLimit::max(
                super::naming::NAME_BODY_MAX,
            )),
        )
        .route("/site/settings", get(settings).put(put_settings))
        .route("/site/session", get(session).post(sign_in).delete(sign_out))
        .route("/site/unlock", post(unlock).delete(lock_again))
        .route(
            "/site/admin-password",
            axum::routing::put(set_admin_password),
        )
        .route("/site/setup", post(finish_setup))
        .route("/site/setup/take-over", post(take_over_setup))
        .route("/site/pcs", get(pcs))
        .route("/site/pcs/me", delete(remove_own_pc))
        .route(
            "/site/pcs/{id}",
            axum::routing::put(put_pc).delete(remove_pc),
        )
        .route("/site/pairing-codes", get(minted_codes).post(mint_code))
        .route("/site/pairing-codes/{id}", delete(cancel_minted))
        .route("/site/join-requests", get(join_requests))
        .route("/site/join-requests/{id}/approve", post(approve))
        .route("/site/join-requests/{id}/deny", post(deny))
        .route("/site/pairing", post(open_pairing).delete(close_pairing))
        .route("/site/join-code", get(current_code).post(new_code))
        .route("/site/join-codes", get(join_codes))
        .route("/site/join-codes/{id}", delete(cancel_code))
        .route("/site/devices", get(devices))
        .route("/site/devices/{fp}", get(device).delete(remove_device))
        .route("/site/devices/{fp}/allow", post(allow_device))
        .route("/site/devices/{fp}/identify", post(identify))
        .route("/site/devices/{fp}/restart", post(restart))
        .route("/site/devices/{fp}/relay", post(set_relay))
        .route("/site/devices/{fp}/link-test", post(link_test))
        .route("/site/link-need", get(link_need).put(put_link_need))
        .route(
            "/site/off-site-joins",
            get(off_site_joins).post(make_off_site_join),
        )
        .route("/site/off-site-joins/{id}", delete(revoke_off_site_join))
        .route(
            "/site/devices/{fp}/logs",
            get(log_snapshots).post(collect_logs),
        )
        .route("/site/devices/{fp}/logs/{snapshot}/{file}", get(log_file))
        .route(
            "/site/alerts/acknowledged",
            get(acknowledged).post(acknowledge),
        )
        .route("/site/alerts/acknowledged/undo", post(undo_acknowledge))
        .route("/site/users", get(users))
        .route(
            "/site/users/{name}",
            axum::routing::put(put_user).delete(delete_user),
        )
        .route("/site/password", axum::routing::put(set_password))
        .route("/site/tokens", post(issue_token))
        .route("/site/tokens/{user}", delete(withdraw_tokens))
        .route("/site/api-keys", get(api_keys))
        .route("/site/api-keys/{id}", delete(revoke_key))
        .route("/site/pairings", get(pairings))
        .route("/site/pairings/{id}/approve", post(approve_pairing))
        .route("/site/pairings/{id}/deny", post(deny_pairing))
        .route("/site/membership", get(membership))
        .route("/site/join", post(join))
        .route("/site/leave", post(leave))
        .route(
            "/site/remote-access",
            get(remote_access).put(put_remote_access),
        )
        .route(
            "/site/cloud-backup",
            get(cloud_backup).put(put_cloud_backup),
        )
        .route("/site/cloud-backup/now", post(cloud_backup_now))
        .route("/site/cloud-backup/verify", post(cloud_backup_verify))
        .route("/site/cloud-backup/site-backups", put(put_site_backups))
        .route("/site/storage", get(storage))
        .route("/site/storage/locations", post(storage_add))
        .route(
            "/site/storage/locations/{id}",
            put(storage_put).delete(storage_remove),
        )
        .route("/site/storage/locations/{id}/test", post(storage_test))
        .route("/site/storage/drive/start", post(storage_drive_start))
        .route("/site/storage/drive/finish", post(storage_drive_finish))
        .route("/site/storage/hold", put(storage_hold))
        .route("/site/storage/auto-pause", put(storage_auto_pause))
        .route("/site/storage/recovery", post(storage_recovery))
        .route("/site/audit", get(audit))
        .route("/site/events", get(events))
}

/// Who makes the request.
fn actor(app: &AppState, access: Access, peer: SocketAddr) -> Actor {
    app.actor(&access, peer.ip())
}

/// Runs `f` on the blocking pool with the site.
async fn blocking<T: Send + 'static>(
    app: &AppState,
    f: impl FnOnce(&Site) -> T + Send + 'static,
) -> Result<T, Error> {
    let site = app.clone();
    tokio::task::spawn_blocking(move || f(&site))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))
}

fn no_content(r: Result<(), ApiError>) -> Result<StatusCode, Error> {
    r.map(|_| StatusCode::NO_CONTENT).map_err(Error)
}

/// A conflict with the current document, or a plain error.
fn conflict<T: serde::Serialize>(e: ApiError, current: Option<T>) -> Response {
    ConfigError {
        error: e,
        current: current.map(|c| serde_json::to_value(c).unwrap_or_default()),
    }
    .into_response()
}

/// An optional JSON body (empty: the default).
fn optional_body<T: serde::de::DeserializeOwned + Default>(body: &[u8]) -> Result<T, Error> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(T::default())
    } else {
        parse_body(body)
    }
}

fn parse_u64(s: &str, what: &str) -> Result<u64, Error> {
    s.parse().map_err(|_| {
        err(
            ErrorCode::BadRequest,
            format!("{what} {s:?} is not a number"),
        )
    })
}

fn count(query: Option<&str>) -> usize {
    vesper_core::http::query_param(query, "n")
        .and_then(|n| n.parse().ok())
        .unwrap_or(200usize)
        .clamp(1, 5000)
}

type Who = (
    State<AppState>,
    axum::Extension<Access>,
    axum::Extension<SocketAddr>,
);

// ---- status, settings, session ----------------------------------------------------------------

async fn status(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<protocol::SiteStatus> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.status(&a)).await?)
}

async fn put_name(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    machine: Option<axum::Extension<crate::auth::MachineRequest>>,
    body: Bytes,
) -> ApiResult<protocol::SiteName> {
    let want: protocol::SiteName = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let first_run = machine.is_some();
    ok(blocking(&app, move |s| s.set_site_name(&a, first_run, &want.name)).await??)
}

async fn settings(State(app): State<AppState>) -> Result<Response, Error> {
    let s = blocking(&app, |s| s.settings()).await?;
    let rev = s.revision.clone().unwrap_or_default();
    Ok(with_etag(StatusCode::OK, &rev, s))
}

async fn put_settings(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Error> {
    let want: protocol::SiteSettings = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let m = if_match(&headers);
    match blocking(&app, move |s| s.put_settings(&a, want, m)).await? {
        Ok(s) => {
            let rev = s.revision.clone().unwrap_or_default();
            Ok(with_etag(StatusCode::OK, &rev, s))
        }
        Err((e, cur)) => Ok(conflict(e, cur)),
    }
}

async fn remote_access(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> Result<Response, Error> {
    let a = actor(&app, access, peer);
    let r = blocking(&app, move |s| s.remote_access(&a)).await??;
    let rev = r.settings.revision.clone().unwrap_or_default();
    Ok(with_etag(StatusCode::OK, &rev, r))
}

/// How long after a remote access answer that says `restarting` the link restarts: time for
/// the answer to leave over it.
const LINK_RESTART_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

async fn put_remote_access(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Error> {
    let want: protocol::RemoteAccessSettings = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let m = if_match(&headers);
    match blocking(&app, move |s| s.put_remote_access(&a, want, m)).await? {
        Ok(r) => {
            if r.restarting {
                // The link restarts after the answer is out (it may travel over that link).
                let site = app.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(LINK_RESTART_AFTER).await;
                    let _ = tokio::task::spawn_blocking(move || site.restart_link()).await;
                });
            }
            let rev = r.settings.revision.clone().unwrap_or_default();
            Ok(with_etag(StatusCode::OK, &rev, r))
        }
        Err((e, cur)) => Ok(conflict(e, cur)),
    }
}

async fn session(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<protocol::SiteSession> {
    let a = actor(&app, access, peer);
    ok(a.session())
}

async fn sign_in(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::SiteSession> {
    let req: protocol::SiteSignIn = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let r = blocking(&app, move |s| {
        s.sign_in(&a, peer.ip(), &req.user, &req.password)
    })
    .await?;
    ok(r?)
}

async fn sign_out(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    blocking(&app, move |s| s.sign_out(&a)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unlock(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::SiteSession> {
    let req: protocol::AdminUnlock = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.unlock(&a, &req.password)).await??)
}

async fn set_admin_password(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    machine: Option<axum::Extension<crate::auth::MachineRequest>>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::SetAdminPassword = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let machine = machine.is_some();
    no_content(
        blocking(&app, move |s| {
            s.set_admin_password(&a, machine, req.current.as_deref(), &req.password)
        })
        .await?,
    )
}

async fn finish_setup(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::SiteStatus> {
    let req: protocol::FinishSetup = parse_body(&body)?;
    let a = actor(&app, access.clone(), peer);
    blocking(&app, move |s| s.finish_setup(&a, req)).await??;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.status(&a)).await?)
}

async fn take_over_setup(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<protocol::SiteStatus> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.take_over_setup(&a).map(|_| s.status(&a))).await??)
}

// ---- PCs and pairing codes --------------------------------------------------------------------

async fn pcs(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<Vec<protocol::SitePc>> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.pcs(&a)).await?)
}

async fn put_pc(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::SitePc> {
    let req: protocol::PutPc = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.put_pc(&a, &id, req)).await??)
}

async fn remove_pc(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.remove_pc(&a, &id)).await?)
}

async fn remove_own_pc(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.remove_own_pc(&a)).await?)
}

async fn minted_codes(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<Vec<protocol::SitePairingCode>> {
    let a = actor(&app, access, peer);
    blocking(&app, move |s| {
        s.require(&a, idn_site_manager::users::Role::Admin)
    })
    .await??;
    ok(blocking(&app, |s| s.minted_codes()).await?)
}

async fn mint_code(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Result<Response, Error> {
    let req: protocol::MintPairingCode = optional_body(&body)?;
    let a = actor(&app, access, peer);
    let c = blocking(&app, move |s| s.mint_code(&a, req.role)).await??;
    Ok((StatusCode::CREATED, axum::Json(c)).into_response())
}

async fn cancel_minted(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let id = parse_u64(&id, "pairing code")?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.cancel_minted(&a, id)).await?)
}

async fn lock_again(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    blocking(&app, move |s| s.lock_client(&a)).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- joining ----------------------------------------------------------------------------------

async fn join_requests(State(app): State<AppState>) -> ApiResult<Vec<protocol::JoinRequestInfo>> {
    ok(blocking(&app, |s| s.join_requests()).await?)
}

async fn approve(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let id = parse_u64(&id, "join request")?;
    let req: protocol::ApproveJoin = optional_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.approve(&a, id, req.name)).await?)
}

async fn deny(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let id = parse_u64(&id, "join request")?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.deny(&a, id)).await?)
}

async fn open_pairing(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::OpenPairing = optional_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.pairing(&a, Some(req.seconds))).await?)
}

async fn close_pairing(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.pairing(&a, None)).await?)
}

async fn current_code(State(app): State<AppState>) -> ApiResult<protocol::JoinCodeInfo> {
    match blocking(&app, |s| s.current_code()).await? {
        Some(c) => ok(c),
        None => Err(err(
            ErrorCode::NotFound,
            "no site code is waiting: make one first",
        )),
    }
}

async fn new_code(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> Result<Response, Error> {
    let a = actor(&app, access, peer);
    let c = blocking(&app, move |s| s.new_code(&a)).await??;
    Ok((StatusCode::CREATED, axum::Json(c)).into_response())
}

async fn join_codes(State(app): State<AppState>) -> ApiResult<Vec<protocol::JoinCodeInfo>> {
    ok(blocking(&app, |s| s.join_codes()).await?)
}

async fn cancel_code(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let id = parse_u64(&id, "join code")?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.cancel_code(&a, id)).await?)
}

// ---- devices ----------------------------------------------------------------------------------

async fn devices(State(app): State<AppState>) -> ApiResult<Vec<protocol::SiteDevice>> {
    ok(blocking(&app, |s| {
        let mut all = s.devices();
        s.fill_faults(&mut all);
        all
    })
    .await?)
}

async fn acknowledged(State(app): State<AppState>) -> ApiResult<Vec<protocol::AcknowledgedAlert>> {
    ok(blocking(&app, |s| s.acknowledged()).await?)
}

async fn acknowledge(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<Vec<protocol::AcknowledgedAlert>> {
    let want: protocol::AcknowledgeAlert = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.acknowledge(&a, want)).await??)
}

async fn undo_acknowledge(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<Vec<protocol::AcknowledgedAlert>> {
    let want: protocol::UndoAcknowledge = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.undo_acknowledge(&a, &want.key)).await??)
}

fn with_faults(
    s: &Site,
    d: Result<protocol::SiteDevice, ApiError>,
) -> Result<protocol::SiteDevice, ApiError> {
    d.map(|mut d| {
        s.fill_faults(std::slice::from_mut(&mut d));
        d
    })
}

async fn device(
    State(app): State<AppState>,
    Path(fp): Path<String>,
) -> ApiResult<protocol::SiteDevice> {
    ok(blocking(&app, move |s| with_faults(s, s.device(&fp))).await??)
}

async fn remove_device(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.remove(&a, &fp)).await?)
}

async fn allow_device(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.allow(&a, &fp)).await?)
}

async fn link_test(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
) -> ApiResult<protocol::SiteDevice> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| with_faults(s, s.link_test(&a, &fp))).await??)
}

async fn off_site_joins(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<Vec<protocol::OffSiteJoin>> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.off_site_joins(&a)).await??)
}

async fn make_off_site_join(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Result<Response, Error> {
    let want: protocol::OffSiteJoinMake = optional_body(&body)?;
    let a = actor(&app, access, peer);
    let made = blocking(&app, move |s| s.make_off_site_join(&a, want))
        .await?
        .map_err(Error)?;
    Ok((StatusCode::CREATED, axum::Json(made)).into_response())
}

async fn revoke_off_site_join(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.revoke_off_site_join(&a, &id)).await?)
}

async fn link_need(State(app): State<AppState>) -> ApiResult<protocol::SiteLinkNeed> {
    ok(blocking(&app, |s| s.link_need()).await??)
}

async fn put_link_need(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::SiteLinkNeed> {
    let want: protocol::SiteLinkNeedPut = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.set_link_need(&a, want)).await??)
}

async fn identify(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::IdentifyDevice = optional_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.identify(&a, &fp, req.seconds)).await?)
}

async fn restart(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::RestartDevice = parse_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.restart(&a, &fp, &req.service)).await?)
}

async fn set_relay(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::SetDeviceRelay = parse_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.set_relay(&a, &fp, req.on)).await?)
}

async fn collect_logs(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
) -> Result<Response, Error> {
    let a = actor(&app, access, peer);
    let snapshot = blocking(&app, move |s| s.collect_logs(&a, &fp)).await??;
    Ok((
        StatusCode::CREATED,
        axum::Json(serde_json::json!({ "snapshot": snapshot })),
    )
        .into_response())
}

async fn log_snapshots(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(fp): Path<String>,
) -> ApiResult<Vec<protocol::LogSnapshot>> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| {
        s.require_viewer(&a)?;
        s.log_snapshots(&fp)
    })
    .await??)
}

async fn log_file(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path((fp, snapshot, file)): Path<(String, String, String)>,
) -> Result<Response, Error> {
    let a = actor(&app, access, peer);
    let text = blocking(&app, move |s| {
        s.require_viewer(&a)?;
        s.log_file(&fp, &snapshot, &file)
    })
    .await??;
    Ok((
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; charset=utf-8",
        )],
        text,
    )
        .into_response())
}

// ---- users, password, tokens --------------------------------------------------------------------

async fn users(State(app): State<AppState>) -> ApiResult<Vec<protocol::SiteUser>> {
    ok(blocking(&app, |s| s.user_list()).await?)
}

async fn put_user(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Error> {
    let req: protocol::PutSiteUser = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let m = if_match(&headers);
    match blocking(&app, move |s| {
        s.put_user(&a, &name, req.role, req.password, m)
    })
    .await?
    {
        Ok(u) => {
            let rev = u.revision.clone();
            Ok(with_etag(StatusCode::OK, &rev, u))
        }
        Err((e, cur)) => Ok(conflict(e, cur)),
    }
}

async fn delete_user(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    let a = actor(&app, access, peer);
    let m = if_match(&headers);
    match blocking(&app, move |s| s.delete_user(&a, &name, m)).await? {
        Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err((e, cur)) => Ok(conflict(e, cur)),
    }
}

async fn set_password(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::SetSitePassword = parse_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.set_password(&a, &req.password)).await?)
}

async fn issue_token(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> Result<Response, Error> {
    let req: protocol::IssueToken = parse_body(&body)?;
    let a = actor(&app, access, peer);
    let t = blocking(&app, move |s| s.issue_token(&a, &req)).await??;
    Ok((StatusCode::CREATED, axum::Json(t)).into_response())
}

async fn withdraw_tokens(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(user): Path<String>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.withdraw_tokens(&a, &user)).await?)
}

async fn revoke_key(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.revoke_key(&a, &id)).await?)
}

async fn api_keys(State(app): State<AppState>) -> ApiResult<Vec<protocol::SiteApiKey>> {
    ok(blocking(&app, |s| s.api_keys()).await?)
}

async fn pairings(State(app): State<AppState>) -> ApiResult<Vec<protocol::PairingRequest>> {
    ok(blocking(&app, |s| s.pairing_requests()).await?)
}

async fn approve_pairing(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::ApprovePairing = optional_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(blocking(&app, move |s| s.approve_pairing(&a, &id, req.role)).await?)
}

async fn deny_pairing(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let req: protocol::DenyPairing = optional_body(&body)?;
    let a = actor(&app, access, peer);
    no_content(
        blocking(&app, move |s| {
            s.deny_pairing(&a, &id, req.reason.as_deref())
        })
        .await?,
    )
}

// ---- membership of another site ---------------------------------------------------------------

async fn membership(State(app): State<AppState>) -> ApiResult<protocol::SiteMembership> {
    ok(blocking(&app, |s| s.membership()).await?)
}

async fn join(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::SiteMembership> {
    let req: protocol::JoinSite = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.join(&a, &req)).await??)
}

async fn leave((State(app), axum::Extension(access), axum::Extension(peer)): Who) -> Response {
    let a = actor(&app, access, peer);
    let r = blocking(&app, move |s| {
        s.leave(&a).map_err(|e| {
            let site = (e.code == ErrorCode::SiteRunHere).then(|| s.error_site());
            (e, site)
        })
    })
    .await;
    match r {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        // This server runs the site itself: the answer names it (`ErrorResponse.site`).
        Ok(Err((error, Some(site)))) => (
            StatusCode::CONFLICT,
            axum::Json(protocol::ErrorResponse {
                error,
                current: None,
                codex: None,
                site: Some(site),
            }),
        )
            .into_response(),
        Ok(Err((e, None))) | Err(Error(e)) => Error(e).into_response(),
    }
}

// ---- cloud backup -----------------------------------------------------------------------------

async fn cloud_backup(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<protocol::CloudBackup> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.cloud_backup(&a)).await??)
}

async fn put_cloud_backup(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::CloudBackup> {
    let want: protocol::CloudBackupPut = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.put_cloud_backup(&a, want)).await??)
}

async fn cloud_backup_now(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<protocol::CloudBackup> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.cloud_backup_now(&a)).await??)
}

async fn cloud_backup_verify(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::CloudBackup> {
    let req: protocol::CloudVerifyStart = optional_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.cloud_backup_verify(&a, req)).await??)
}

async fn put_site_backups(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::CloudBackup> {
    let req: protocol::SiteBackupsPut = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.put_site_backups(&a, req)).await??)
}

// ---- storage locations ------------------------------------------------------------------------

async fn storage(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
) -> ApiResult<protocol::SiteStorage> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage(&a)).await??)
}

async fn storage_add(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::StorageChanged> {
    let req: protocol::StorageAdd = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_add(&a, req)).await??)
}

async fn storage_put(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::StorageChanged> {
    let req: protocol::StorageChange = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_put(&a, &id, req)).await??)
}

async fn storage_remove(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> ApiResult<protocol::SiteStorage> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_remove(&a, &id)).await??)
}

async fn storage_test(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    Path(id): Path<String>,
) -> ApiResult<protocol::SiteStorage> {
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_test(&a, &id)).await??)
}

async fn storage_drive_start(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::StorageDriveUrl> {
    let req: protocol::StorageDriveStart = optional_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_drive_start(&a, req)).await??)
}

async fn storage_drive_finish(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::StorageChanged> {
    let req: protocol::StorageDriveFinish = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_drive_finish(&a, req)).await??)
}

async fn storage_auto_pause(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::SiteStorage> {
    let req: protocol::StorageAutoPause = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_auto_pause(&a, req.on)).await??)
}

async fn storage_hold(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::SiteStorage> {
    let req: protocol::StorageHoldSet = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_hold(&a, req)).await??)
}

async fn storage_recovery(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    body: Bytes,
) -> ApiResult<protocol::StorageRecoveryFile> {
    let req: protocol::StorageRecovery = parse_body(&body)?;
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.storage_recovery(&a, req)).await??)
}

// ---- audit, events ----------------------------------------------------------------------------

async fn audit(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    RawQuery(q): RawQuery,
) -> ApiResult<Vec<protocol::SiteAuditEntry>> {
    let n = count(q.as_deref());
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| {
        s.require_viewer(&a)?;
        Ok::<_, ApiError>(s.audit_log(n))
    })
    .await??)
}

async fn events(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    RawQuery(q): RawQuery,
) -> ApiResult<Vec<protocol::SiteEvent>> {
    let n = count(q.as_deref());
    let a = actor(&app, access, peer);
    ok(blocking(&app, move |s| s.recent_events_for(&a, n)).await?)
}
