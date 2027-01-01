//! `/server/services…`: the server's services, each turned on or off or restarted
//! ([`crate::services`]); and `/site/devices/{fingerprint}/services…` on the site's server: the
//! same for another Vesper server of the site, asked over the site's link.
//!
//! | Route | |
//! |---|---|
//! | `GET /server/services` | `ServerServices` (any paired client) |
//! | `PUT /server/services/{id}` | `SetService` → `ServerServices` (admins, audited `services.set`) |
//! | `POST /server/services/{id}/restart` | `RestartService` → `ServerServices` (admins, audited `services.restart`) |
//! | `GET /site/devices/{fingerprint}/services`, `PUT …/services/{id}`, `POST …/services/{id}/restart` | the same for that server |
//!
//! A `password` (the Launcher's tab) is checked before anything is done; it is never written
//! down.

use super::*;
use crate::codex::api::{admin, audit};
use crate::codex::link::{ServicesAsked, ServicesDo};
use crate::codex::site_codexes;
use crate::services::{self, WAITS};
use protocol::{RestartService, ServerServices, ServiceId, SetService};
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/server/services", get(own))
        .route("/server/services/{id}", axum::routing::put(set_own))
        .route("/server/services/{id}/restart", post(restart_own))
        .route("/site/devices/{fp}/services", get(others))
        .route(
            "/site/devices/{fp}/services/{id}",
            axum::routing::put(set_others),
        )
        .route(
            "/site/devices/{fp}/services/{id}/restart",
            post(restart_others),
        )
}

type Extensions = (axum::Extension<Access>, axum::Extension<SocketAddr>);

/// What an admin does.
#[derive(Clone, Copy)]
enum Change {
    Set { enabled: bool, confirm: bool },
    Restart { confirm: bool },
}

impl Change {
    fn action(self) -> &'static str {
        match self {
            Change::Set { .. } => "services.set",
            Change::Restart { .. } => "services.restart",
        }
    }

    fn detail(self, id: ServiceId, server: Option<&str>) -> Value {
        let mut d = json!({ "service": id });
        if let Some(fp) = server {
            d["server"] = json!(fp);
        }
        let confirm = match self {
            Change::Set { enabled, confirm } => {
                d["enabled"] = json!(enabled);
                confirm
            }
            Change::Restart { confirm } => confirm,
        };
        if confirm {
            d["confirm"] = json!(true);
        }
        d
    }
}

fn service(id: &str) -> Result<ServiceId, Error> {
    id.parse()
        .map_err(|e: String| err(ErrorCode::NotFound, format!("no such service: {e}")))
}

/// `body`, or none sent at all.
fn restart_body(body: &Bytes) -> Result<RestartService, Error> {
    if body.is_empty() {
        return Ok(RestartService::default());
    }
    parse_body(body)
}

async fn own(State(app): State<AppState>) -> ApiResult<ServerServices> {
    ok(services::now(&app.shared).await)
}

async fn set_own(
    State(app): State<AppState>,
    who: Extensions,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<ServerServices> {
    let b: SetService = parse_body(&body)?;
    let change = Change::Set {
        enabled: b.enabled,
        confirm: b.confirm,
    };
    changed(app, who, None, service(&id)?, change, b.password).await
}

async fn restart_own(
    State(app): State<AppState>,
    who: Extensions,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<ServerServices> {
    let b = restart_body(&body)?;
    let change = Change::Restart { confirm: b.confirm };
    changed(app, who, None, service(&id)?, change, b.password).await
}

async fn set_others(
    State(app): State<AppState>,
    who: Extensions,
    Path((fp, id)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<ServerServices> {
    let b: SetService = parse_body(&body)?;
    let change = Change::Set {
        enabled: b.enabled,
        confirm: b.confirm,
    };
    changed(app, who, Some(fp), service(&id)?, change, b.password).await
}

async fn restart_others(
    State(app): State<AppState>,
    who: Extensions,
    Path((fp, id)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<ServerServices> {
    let b = restart_body(&body)?;
    let change = Change::Restart { confirm: b.confirm };
    changed(app, who, Some(fp), service(&id)?, change, b.password).await
}

async fn others(State(app): State<AppState>, Path(fp): Path<String>) -> ApiResult<ServerServices> {
    let sh = &app.shared;
    if is_this(&app, &fp).await {
        return ok(services::now(sh).await);
    }
    known(&app, &fp).await?;
    let ask = ServicesAsked::new(ServicesDo::Tell, None);
    match services::ask_other(sh, &fp, ask).await {
        Ok(s) => ok(s),
        // (What it said last, for as long as this server runs.)
        Err(e) => match sh.services.other(&fp, None) {
            Some(s) => ok(ServerServices {
                reachable: false,
                ..s
            }),
            None => Err(Error(e)),
        },
    }
}

/// Checks who asks, does it, and notes both.
async fn changed(
    app: AppState,
    (axum::Extension(access), axum::Extension(peer)): Extensions,
    server: Option<String>,
    id: ServiceId,
    change: Change,
    password: Option<String>,
) -> ApiResult<ServerServices> {
    let (action, detail) = (change.action(), change.detail(id, server.as_deref()));
    let actor = admin(&app, &access, peer, action, &detail).await?;
    let done = async {
        if let Some(p) = password {
            let sh = app.shared.clone();
            tokio::task::spawn_blocking(move || services::check_password(&sh, &p))
                .await
                .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
                .map_err(Error)?;
        }
        let sh = &app.shared;
        let other = match &server {
            Some(fp) if !is_this(&app, fp).await => {
                known(&app, fp).await?;
                Some(fp)
            }
            _ => None,
        };
        let r = match (other, change) {
            (None, Change::Set { enabled, confirm }) => {
                services::set(sh, id, enabled, confirm, WAITS).await
            }
            (None, Change::Restart { confirm }) => services::restart(sh, id, confirm, WAITS).await,
            (Some(fp), Change::Set { enabled, confirm }) if id == ServiceId::Codex => {
                services::set_other_library(sh, fp, enabled, confirm).await
            }
            (Some(fp), change) => {
                let what = match change {
                    Change::Set { enabled, confirm } => ServicesDo::Set {
                        id,
                        enabled,
                        confirm,
                    },
                    Change::Restart { confirm } => ServicesDo::Restart { id, confirm },
                };
                let by = actor.user.clone().unwrap_or_else(|| actor.client.clone());
                services::ask_other(sh, fp, ServicesAsked::new(what, Some(by))).await
            }
        };
        r.map_err(Error)
    };
    let r: Result<ServerServices, Error> = done.await;
    let failed = r.as_ref().err().map(|e| e.0.message.clone());
    audit(&app, &actor, action, detail, failed).await;
    r.and_then(ok)
}

/// `fingerprint` is this server's own in the site.
pub(super) async fn is_this(app: &AppState, fingerprint: &str) -> bool {
    let (sh, fp) = (app.shared.clone(), fingerprint.to_owned());
    tokio::task::spawn_blocking(move || {
        sh.site.is_own_service(&fp)
            || sh.site.membership().fingerprint.as_deref() == Some(&fp)
            || sh.site.idn_node_status().fingerprint.as_deref() == Some(&fp)
    })
    .await
    .unwrap_or(false)
}

/// `fingerprint` is another Vesper server of the site, which this server can ask.
pub(super) async fn known(app: &AppState, fingerprint: &str) -> Result<(), Error> {
    let (cx, fp) = (app.codex.clone(), fingerprint.to_owned());
    let (site, vesper) = tokio::task::spawn_blocking(move || {
        (
            site_codexes::is_site_server(&cx),
            site_codexes::is_vesper(&cx, &fp),
        )
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    if !site {
        return Err(err(
            ErrorCode::Conflict,
            "the site's other servers are asked on the site's server",
        ));
    }
    if !vesper {
        return Err(err(
            ErrorCode::NotFound,
            format!("{fingerprint} isn't a Vesper server of this site"),
        ));
    }
    Ok(())
}
