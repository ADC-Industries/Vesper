//! Control surfaces: the Remote API compatibility layer's setting ([`crate::remote_compat`]);
//! whether this server runs the startup macros (`/startup-macros`, machine-local). (The macro
//! list, `GET /macros`, is with the other show documents in `docs`.)

use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/remote-compat", get(remote_compat).put(put_remote_compat))
        .route(
            "/startup-macros",
            get(startup_macros).put(put_startup_macros),
        )
}

/// `GET /startup-macros`: whether this server runs the startup macros when it starts.
async fn startup_macros(State(app): State<AppState>) -> ApiResult<protocol::StartupMacros> {
    let root = app.shared.data().root.clone();
    ok(
        tokio::task::spawn_blocking(move || crate::actor::load_startup_macros(&root))
            .await
            .map_err(|e| err(ErrorCode::Internal, e.to_string()))?,
    )
}

/// `PUT /startup-macros` (admins, audited): saves the setting; it applies at the next start.
async fn put_startup_macros(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::StartupMacros> {
    let s: protocol::StartupMacros = parse_body(&body)?;
    const ACTION: &str = "server.startupMacros";
    let detail = serde_json::json!({"runHere": s.run_here});
    // This server's own machine is trusted (the Launcher's local API, Oriel on the server).
    let actor = if access.is_local() {
        app.shared.site.actor(&access, peer.ip())
    } else {
        crate::codex::api::admin(&app, &access, peer, ACTION, &detail).await?
    };
    let root = app.shared.data().root.clone();
    let r = tokio::task::spawn_blocking(move || crate::actor::save_startup_macros(&root, s))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
        .map_err(|e| err(ErrorCode::Internal, format!("saving the setting: {e}")));
    let error = r.as_ref().err().map(|e| e.0.message.clone());
    crate::codex::api::audit(&app, &actor, ACTION, detail, error).await;
    r?;
    ok(s)
}

/// `GET /remote-compat`: the setting and whether the layer listens.
async fn remote_compat(State(app): State<AppState>) -> ApiResult<protocol::RemoteCompatStatus> {
    ok(app.remote_compat.status().await)
}

/// `PUT /remote-compat`: saves the setting and applies it at once.
async fn put_remote_compat(
    State(app): State<AppState>,
    body: Bytes,
) -> ApiResult<protocol::RemoteCompatStatus> {
    let change: protocol::UpdateRemoteCompat = parse_body(&body)?;
    let root = app.shared.data().root.clone();
    match app.remote_compat.change(&app, root, change).await {
        Ok(status) => ok(status),
        Err(e) => Err(err(ErrorCode::Internal, e)),
    }
}
