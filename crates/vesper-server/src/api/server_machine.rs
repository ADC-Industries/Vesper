//! `/server-machine/…`: the site server's own machine's Vesper Launcher, for admins (for Vesper
//! Site Manager). The server passes each request on to the Launcher's local API over loopback
//! ([`crate::ServerConfig::launcher_api`], `127.0.0.1:5556`), which answers programs on its PC
//! only (README, "Site access and pairing").
//!
//! | Route | |
//! |---|---|
//! | `GET  /server-machine` | `ServerMachineStatus {reachable, problem?, launcher?}`: the Launcher's `GET /launcher/v1/status` |
//! | `GET  /server-machine/log?maxBytes=` | `LogTail`: the end of the Launcher's own log (the Launcher's `GET /launcher/v1/log`; 256 KiB, at most 4 MiB); `503` when it doesn't answer |
//! | `POST /server-machine/actions` | a `ServerMachineAction` → `202 ServerMachineStatus`: `restart` (the Launcher's `…/products/{p}/stop`, then `…/start`), `install` / `update` (`POST /launcher/v1/actions` with a `LauncherAction`), `uninstall` (`POST /launcher/v1/products/{p}/uninstall`, body `{}`); uninstalling `vesper` only from the server machine itself |
//!
//! Installs, updates and uninstalls take a while: they run after the answer, and the status
//! shows how they went. Each action is audited (`server_machine/<type>`).

use super::*;
use crate::codex::api::{admin, audit};
use protocol::{LauncherAction, LauncherReport, ServerMachineAction, ServerMachineStatus};
use serde_json::json;
use std::time::Duration;

/// How long a quick request to the Launcher may take.
const QUICK: Duration = Duration::from_secs(10);
/// How long an install, update or uninstall may take.
const LONG: Duration = Duration::from_secs(30 * 60);

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/server-machine", get(status))
        .route("/server-machine/actions", post(action))
        .route("/server-machine/log", get(launcher_log))
}

/// A request to the Launcher on this machine: its answer's status and body.
fn ask(
    base: &str,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(u16, Vec<u8>), String> {
    // An admin's action from Oriel: the Launcher runs it even when the site has turned local
    // control of updates off.
    let headers: &[(&str, &str)] = if body.is_some() {
        &[
            ("Content-Type", "application/json"),
            (vesper_launcher::api::SITE_ACTION_HEADER, "1"),
        ]
    } else {
        &[]
    };
    vesper_launcher::http::request(method, &format!("{base}{path}"), headers, body, timeout)
        .map(|r| (r.status, r.body))
        .map_err(|e| format!("the Vesper Launcher on the server machine doesn't answer: {e}"))
}

/// The Launcher's error message, or its body.
fn message(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_string())
}

/// The Launcher's status (blocking).
fn read_status(base: &str) -> ServerMachineStatus {
    let down = |problem: String| ServerMachineStatus {
        reachable: false,
        problem: Some(problem),
        launcher: None,
    };
    match ask(base, "GET", "/launcher/v1/status", None, QUICK) {
        Ok((200, body)) => match serde_json::from_slice::<LauncherReport>(&body) {
            Ok(r) => ServerMachineStatus {
                reachable: true,
                problem: None,
                launcher: Some(r),
            },
            Err(e) => down(format!(
                "the Vesper Launcher answered something unexpected: {e}"
            )),
        },
        Ok((s, body)) => down(format!(
            "the Vesper Launcher answered {s}: {}",
            message(&body)
        )),
        Err(e) => down(e),
    }
}

async fn status(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<ServerMachineStatus> {
    admin(&app, &access, peer, "server_machine/status", &json!({})).await?;
    let base = app.shared.launcher_api.clone();
    ok(tokio::task::spawn_blocking(move || read_status(&base))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?)
}

async fn launcher_log(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    uri: axum::http::Uri,
) -> ApiResult<protocol::LogTail> {
    admin(&app, &access, peer, "server_machine/log", &json!({})).await?;
    let max = super::machine::max_bytes(uri.query(), crate::log_tail::DEFAULT_TAIL)?;
    let base = app.shared.launcher_api.clone();
    let r = tokio::task::spawn_blocking(move || {
        ask(
            &base,
            "GET",
            &format!("/launcher/v1/log?maxBytes={max}"),
            None,
            QUICK,
        )
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    match r {
        Ok((200, body)) => serde_json::from_slice::<protocol::LogTail>(&body)
            .map_err(|e| {
                err(
                    ErrorCode::Unavailable,
                    format!("the Vesper Launcher answered something unexpected: {e}"),
                )
            })
            .and_then(ok),
        Ok((404, _)) => Err(err(
            ErrorCode::Unavailable,
            "the server machine's Vesper Launcher is too old to give its log: update it",
        )),
        Ok((s, body)) => Err(err(
            ErrorCode::Unavailable,
            format!("the Vesper Launcher answered {s}: {}", message(&body)),
        )),
        Err(e) => Err(err(ErrorCode::Unavailable, e)),
    }
}

/// The product an action is about, and its audit name.
fn about(a: &ServerMachineAction) -> (&str, &'static str) {
    match a {
        ServerMachineAction::Restart { product } => (product, "server_machine/restart"),
        ServerMachineAction::Install { product, .. } => (product, "server_machine/install"),
        ServerMachineAction::Update { product, .. } => (product, "server_machine/update"),
        ServerMachineAction::Uninstall { product } => (product, "server_machine/uninstall"),
    }
}

async fn action(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Result<Response, Error> {
    let want: ServerMachineAction = parse_body(&body)?;
    let (product, name) = about(&want);
    let product = product.to_string();
    let detail = json!({"action": want});
    let actor = admin(&app, &access, peer, name, &detail).await?;
    if matches!(want, ServerMachineAction::Uninstall { .. })
        && product == protocol::PRODUCT_ID
        && !access.is_local()
    {
        let e = err(
            ErrorCode::Forbidden,
            "the Vesper server is uninstalled only on the server machine itself",
        );
        audit(&app, &actor, name, detail, Some(e.0.message.clone())).await;
        return Err(e);
    }
    let base = app.shared.launcher_api.clone();
    let st = {
        let base = base.clone();
        tokio::task::spawn_blocking(move || read_status(&base))
            .await
            .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
    };
    let refusal = refusal(&st, &want, &product);
    if let Some((code, msg)) = refusal {
        audit(&app, &actor, name, detail, Some(msg.clone())).await;
        return Err(err(code, msg));
    }
    audit(&app, &actor, name, detail, None).await;
    let task = want.clone();
    tokio::task::spawn_blocking(move || {
        let r = match &task {
            ServerMachineAction::Restart { product } => ask(
                &base,
                "POST",
                &format!("/launcher/v1/products/{product}/stop"),
                Some(b"{}"),
                QUICK,
            )
            .and_then(|_| {
                ask(
                    &base,
                    "POST",
                    &format!("/launcher/v1/products/{product}/start"),
                    Some(b"{}"),
                    QUICK,
                )
            }),
            ServerMachineAction::Install { product, version } => {
                let a = LauncherAction::Install {
                    product: product.clone(),
                    version: version.clone(),
                };
                let body = serde_json::to_vec(&a).unwrap_or_default();
                ask(&base, "POST", "/launcher/v1/actions", Some(&body), LONG)
            }
            ServerMachineAction::Update { product, version } => {
                let a = LauncherAction::Update {
                    product: product.clone(),
                    version: version.clone(),
                };
                let body = serde_json::to_vec(&a).unwrap_or_default();
                ask(&base, "POST", "/launcher/v1/actions", Some(&body), LONG)
            }
            ServerMachineAction::Uninstall { product } => ask(
                &base,
                "POST",
                &format!("/launcher/v1/products/{product}/uninstall"),
                Some(b"{}"),
                LONG,
            ),
        };
        match r {
            Ok((s, _)) if (200..300).contains(&s) => {
                tracing::info!(action = ?task, "the server machine's Launcher did it")
            }
            Ok((s, body)) => {
                tracing::warn!(action = ?task, status = s, "the server machine's Launcher refused: {}", message(&body))
            }
            Err(e) => tracing::warn!(action = ?task, "{e}"),
        }
    });
    Ok((StatusCode::ACCEPTED, axum::Json(st)).into_response())
}

/// Why the Launcher's status refuses `want` on `product` (a status code and words), if it does.
fn refusal(
    st: &ServerMachineStatus,
    want: &ServerMachineAction,
    product: &str,
) -> Option<(ErrorCode, String)> {
    let Some(report) = &st.launcher else {
        let why = st
            .problem
            .clone()
            .unwrap_or_else(|| "no Vesper Launcher on the server machine".into());
        return Some((ErrorCode::Unavailable, why));
    };
    let has = report.products.iter().find(|p| p.product == product);
    let installed = has.is_some_and(|p| p.version.is_some());
    let (code, msg) = match want {
        ServerMachineAction::Install { .. } if installed => (
            Some(ErrorCode::Conflict),
            format!("{product} is installed already: update it"),
        ),
        ServerMachineAction::Restart { .. }
        | ServerMachineAction::Update { .. }
        | ServerMachineAction::Uninstall { .. }
            if has.is_none() =>
        {
            (
                Some(ErrorCode::NotFound),
                format!("the server machine has no product {product}"),
            )
        }
        ServerMachineAction::Restart { .. }
        | ServerMachineAction::Update { .. }
        | ServerMachineAction::Uninstall { .. }
            if !installed =>
        {
            (
                Some(ErrorCode::Conflict),
                format!("{product} isn't installed on the server machine"),
            )
        }
        ServerMachineAction::Restart { .. }
            if has.is_some_and(|p| p.state == protocol::ProductState::Installed) =>
        {
            (
                Some(ErrorCode::Conflict),
                format!("{product} isn't a service the Launcher runs"),
            )
        }
        _ => (None, String::new()),
    };
    code.map(|c| (c, msg))
}
