//! The Launcher's local API, on loopback only (`127.0.0.1:5556`), for the tray app and for
//! scripts on the machine. Same-machine programs are trusted (like the Vesper server's
//! `trust_localhost`), but nothing else:
//!
//! - a request from another address, or addressed to any other host name, is refused (a web
//!   page can't reach it through DNS rebinding);
//! - a request a browser makes for a web page of another origin (an `Origin` or `Referer`
//!   that isn't this API's own `http://127.0.0.1:5556`, or `Sec-Fetch-Site` other than `none`
//!   and `same-origin`) is refused: a page open on the machine can't update or roll back. The
//!   Launcher's own page (`GET /`: the tray window and the first-run wizard) is same-origin;
//!   it can't be framed (`X-Frame-Options: DENY`, CSP `frame-ancestors 'none'`);
//! - a `POST`, `PUT` or `DELETE` carries `Content-Type: application/json` (or the package
//!   signature header), which a page of another origin can't send without a CORS preflight,
//!   and none is ever granted.
//!
//! | Route | |
//! |---|---|
//! | `GET  /` | the Launcher's window (products, the setup): one HTML page |
//! | `GET  /tray` | the tray icon's flyout (status, alert, the apps, Open / Check for updates / Check this PC / Quit) |
//! | `GET  /logic.js` | the logic the two pages share |
//! | `GET  /tray/do/{action}` | `204`: the flyout's buttons navigate here; the tray app acts on the navigation instead (`open`, `diagnostics`, `hide`, `quit`, `size?h=`) |
//! | `GET  /launcher/v1/overview` | `Overview`: the status, newer versions in the site's channel, the channel, the setup |
//! | `GET  /launcher/v1/setup` | `SetupView`: first run, roles (chosen, offered), joining the site |
//! | `PUT  /launcher/v1/setup` | `{roles?, done?, machineName?}` → `SetupView` (`machineName`: the name for this PC, 1 to 60 characters; `null`: the host name again) |
//! | `GET  /launcher/v1/settings`, `PUT …` | `Settings` `{autoRestart, updates: ask\|nightly\|asSoon, trayAtLogin, releaseChannel?: stable\|beta}`; `PUT` takes the ones to change ([`crate::settings`]) |
//! | `POST /launcher/v1/check` | check for updates now (the site's channel; GitHub without a church server) → `CheckView` `{at, source, problem?, found}`; `429 tooSoon` (with `last`) within a minute of the last |
//! | `GET  /launcher/v1/pairing-code` | `PairingCode` `{code, expiresInSeconds}`: a code for the next PC to join this site with, from the Vesper server on this PC (which answers it to its own machine only); `409` without a server here |
//! | `POST /launcher/v1/site-join-code` | `JoinCodeInfo` `{id, code: "482 913", expiresInSeconds, …}` (`201`): a site join code for the next PC when it is another server, made by the Vesper server on this PC (`POST /api/v1/site/join-code`, as the server machine: loopback is the site's administrator there unless the server runs with `--no-trust-localhost`); earlier codes made there are taken back. `409` without a server here, or when the server refuses |
//! | `POST /launcher/v1/setup/join` | `{server, code?}`: join the site (its code, or an admin's approval) → `SetupView`; `{onTv: true}`: a display box finishes on the TV (not joined here) |
//! | `GET  /launcher/v1/setup/servers` | the Vesper servers on the network (mDNS, 1.5 s): as `sites` |
//! | `DELETE /launcher/v1/setup/join` | take a waiting join back, or leave the site here (forget the key) → `SetupView` |
//! | `POST /launcher/v1/products/{product}/start`, `…/stop` | Launch, Stop (body `{}`) → `204` |
//! | `GET  /launcher/v1/status` | `LauncherReport`: products, versions, states, health |
//! | `POST /launcher/v1/actions` | `LauncherAction` (update: from the store, else downloaded from the site's channel, else from GitHub; rollback; install: "Add app") → `UpdateOutcome` |
//! | `GET  /launcher/v1/catalogue` | `Catalogue`: the products this machine can add, from the site's channel and GitHub |
//! | `POST /launcher/v1/packages?file=NAME` | a package as the body, its `.minisig` base64 in `X-Vesper-Signature` → stored after verification: `{product, version, platform, keyId}` (a product this machine doesn't manage yet is managed from then on, as "Add app" does, so the setup can install it "from a file") |
//! | `GET  /launcher/v1/products/{product}/logs?lines=200` | its log, as text |
//! | `GET  /launcher/v1/diagnostics` | `Diagnostics`: IDN's network checks (its doctor library: groups, problems first, each with its explanation and fix; `doctor` is a `protocol::IdnDoctorReport`), the Launcher's status, a report to copy (keys and tokens redacted) |
//! | `GET  /launcher/v1/version` | `{version}`: the Launcher's own health check (its self-update) |
//! | `GET  /launcher/v1/machine` | `MachineView`: what this PC does (role, products with their state, site, source), the roles offered, the change under way |
//! | `GET  /launcher/v1/machine/recommend?only=yes\|no&seat=yes\|rack\|tv` | `{role, name}`: the role the setup's two questions suggest |
//! | `POST /launcher/v1/machine/review` | `{role, products?, site?, source?}` → `Review`: kept, installed, removed (nothing changes) |
//! | `PUT  /launcher/v1/machine` | `{role, products?, site?, source?, code?, confirm?}` → `MachineView`: saved and acted on (`409 confirm` when it removes the server without `confirm: true`) |
//! | `GET  /launcher/v1/machine/run` | `RunView`: each product's install or removal (phase, bytes, percent, plain words, details), the steps |
//! | `POST /launcher/v1/machine/run/retry`, `…/cancel` | carry on now (from where the downloads stopped) / stop (what was downloaded is kept) → `RunView` |
//! | `GET  /launcher/v1/sites` | the sites found on the network (their servers, mDNS): `[{name, site, url, host, version, here}]` (`site`: the site's name, `null` from an older server or one in another server's site; `here`: it is the server on this PC) |
//!
//! Errors are `{"error": {"code", "message"}}`, as on the Vesper server.

use crate::launcher::{Launcher, LauncherError};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use protocol::LauncherAction;
use serde_json::json;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

/// The header carrying a package's signature (the `.minisig` file, base64).
pub const SIGNATURE_HEADER: &str = "x-vesper-signature";

/// The largest package accepted (4 GiB).
pub const MAX_PACKAGE: usize = 4 << 30;

/// The local API.
pub fn router(l: Arc<Launcher>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/tray", get(tray_page))
        .route("/logic.js", get(logic))
        .route(
            "/tray/do/{action}",
            get(|| async { StatusCode::NO_CONTENT.into_response() }),
        )
        .route("/launcher/v1/overview", get(overview))
        .route("/launcher/v1/setup", get(setup).put(set_setup))
        .route("/launcher/v1/setup/join", post(join).delete(leave))
        .route("/launcher/v1/setup/servers", get(servers))
        .route("/launcher/v1/settings", get(settings).put(set_settings))
        .route("/launcher/v1/check", post(check))
        .route("/launcher/v1/pairing-code", get(pairing_code))
        .route("/launcher/v1/site-join-code", post(site_join_code))
        .route("/launcher/v1/sites", get(servers))
        .route("/launcher/v1/machine", get(machine).put(set_machine))
        .route("/launcher/v1/machine/recommend", get(recommend))
        .route("/launcher/v1/machine/review", post(review))
        .route("/launcher/v1/machine/run", get(run_view))
        .route("/launcher/v1/machine/run/retry", post(retry))
        .route("/launcher/v1/machine/run/cancel", post(cancel))
        .route("/launcher/v1/products/{product}/start", post(start))
        .route("/launcher/v1/products/{product}/stop", post(stop))
        .route("/launcher/v1/status", get(status))
        .route("/launcher/v1/actions", post(action))
        .route("/launcher/v1/catalogue", get(catalogue))
        .route(
            "/launcher/v1/packages",
            post(upload).layer(axum::extract::DefaultBodyLimit::max(MAX_PACKAGE)),
        )
        .route("/launcher/v1/products/{product}/logs", get(logs))
        .route("/launcher/v1/diagnostics", get(diagnostics))
        .route(
            "/launcher/v1/version",
            get(|| async { axum::Json(json!({"version": crate::VERSION})) }),
        )
        .fallback(|| async { error(StatusCode::NOT_FOUND, "notFound", "no such route") })
        .layer(middleware::from_fn(loopback_only))
        .with_state(l)
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        axum::Json(json!({"error": {"code": code, "message": message}})),
    )
        .into_response()
}

fn launcher_error(e: LauncherError) -> Response {
    let (s, c) = match &e {
        LauncherError::UnknownProduct(_) => (StatusCode::NOT_FOUND, "notFound"),
        LauncherError::Invalid(_) => (StatusCode::CONFLICT, "conflict"),
        LauncherError::Signature(_) => (StatusCode::UNPROCESSABLE_ENTITY, "badSignature"),
        LauncherError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
    };
    error(s, c, &e.to_string())
}

/// Only this machine's programs: from a loopback address (when the server records it, see
/// `into_make_service_with_connect_info`), addressed to a loopback name, not made by a
/// browser for a web page of another origin, and a change only with a JSON (or signed
/// package) body.
async fn loopback_only(req: Request, next: Next) -> Response {
    let forbidden = |message| error(StatusCode::FORBIDDEN, "forbidden", message);
    if let Some(ConnectInfo(peer)) = req.extensions().get::<ConnectInfo<SocketAddr>>()
        && !peer.ip().is_loopback()
        && !peer.ip().to_canonical().is_loopback()
    {
        return forbidden("the Launcher's API answers only on this machine (localhost)");
    }
    let h = req.headers();
    let host = h
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let name = match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    };
    if !matches!(name, "127.0.0.1" | "localhost" | "[::1]") {
        return forbidden("the Launcher's API answers only on this machine (localhost)");
    }
    // This API's own page: the same scheme, host and port as the request is addressed to.
    let own = format!("http://{host}");
    let text = |name| {
        h.get(name)
            .map(|v: &axum::http::HeaderValue| v.to_str().unwrap_or(""))
    };
    let fetch_site = text("sec-fetch-site").map(str::to_ascii_lowercase);
    let other_origin = text("origin").is_some_and(|o| o != own);
    let other_referer = text("referer").is_some_and(|r| {
        r.strip_prefix(own.as_str())
            .is_none_or(|rest| !(rest.is_empty() || rest.starts_with('/')))
    });
    if other_origin
        || other_referer
        || fetch_site.is_some_and(|s| s != "none" && s != "same-origin")
    {
        return forbidden("the Launcher's API doesn't answer web pages of other sites");
    }
    let change = matches!(
        *req.method(),
        axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::DELETE
    );
    if change && !h.contains_key(SIGNATURE_HEADER) {
        let json = h
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"));
        if !json {
            return error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "badRequest",
                "send the action as JSON (Content-Type: application/json)",
            );
        }
    }
    next.run(req).await
}

/// The Launcher's window: products and the setup (`ui/index.html`).
async fn page() -> Response {
    html(PAGE)
}

/// The tray icon's flyout (`ui/tray.html`).
async fn tray_page() -> Response {
    html(TRAY)
}

/// The logic the window and the flyout share (`ui/logic.js`).
async fn logic() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        LOGIC,
    )
        .into_response()
}

/// One of the Launcher's pages, never framed, scripts only its own.
fn html(source: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
            ),
        ],
        source,
    )
        .into_response()
}

/// The pages' sources.
const PAGE: &str = include_str!("../ui/index.html");
const TRAY: &str = include_str!("../ui/tray.html");
const LOGIC: &str = include_str!("../ui/logic.js");

async fn overview(State(l): State<Arc<Launcher>>) -> Response {
    match tokio::task::spawn_blocking(move || l.overview()).await {
        Ok(o) => axum::Json(o).into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

async fn setup(State(l): State<Arc<Launcher>>) -> Response {
    axum::Json(l.setup_view()).into_response()
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetSetup {
    #[serde(default)]
    roles: Option<Vec<String>>,
    #[serde(default)]
    done: Option<bool>,
    /// A name (`Some(Some)`), the host name again (`Some(None)`: `null`), or unchanged.
    #[serde(default, deserialize_with = "some")]
    machine_name: Option<Option<String>>,
}

/// A field that is there, `null` or not (`Some(None)` for `null`).
fn some<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    <Option<String> as serde::Deserialize>::deserialize(d).map(Some)
}

async fn set_setup(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let s: SetSetup = match serde_json::from_slice(&body) {
        Ok(s) => s,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    if let Some(name) = &s.machine_name
        && let Err(e) = l.set_machine_name(name.as_deref())
    {
        return launcher_error(e);
    }
    if s.roles.is_none() && s.done.is_none() {
        return axum::Json(l.setup_view()).into_response();
    }
    let roles = s.roles.is_some();
    match l.set_setup(s.roles, s.done) {
        Ok(()) => {
            if roles {
                let l2 = l.clone();
                tokio::spawn(async move { l2.act_on_roles().await });
            }
            axum::Json(l.setup_view()).into_response()
        }
        Err(e) => launcher_error(e),
    }
}

async fn settings(State(l): State<Arc<Launcher>>) -> Response {
    axum::Json(l.settings()).into_response()
}

async fn set_settings(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let c: crate::settings::SettingsChange = match serde_json::from_slice(&body) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    match l.set_settings(&c) {
        Ok(s) => {
            if c.release_channel.is_some() {
                // Applied at once: checks GitHub now when the Launcher checks it itself.
                let l2 = l.clone();
                tokio::spawn(async move { l2.check_github().await });
            }
            axum::Json(s).into_response()
        }
        Err(e) => launcher_error(e),
    }
}

/// "Check for updates" (the tray's flyout, the window): at most once a minute.
async fn check(State(l): State<Arc<Launcher>>) -> Response {
    match detached(async move { Ok(l.check_now().await) }).await {
        Ok(crate::settings::CheckNow::Checked(v)) => axum::Json(v).into_response(),
        Ok(crate::settings::CheckNow::TooSoon { wait_secs, last }) => (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, wait_secs.to_string())],
            axum::Json(json!({
                "error": {"code": "tooSoon", "message": format!("Checked less than a minute ago: try again in {wait_secs} seconds.")},
                "last": last,
            })),
        )
            .into_response(),
        Err(e) => launcher_error(e),
    }
}

/// A pairing code for the next PC, from the Vesper server on this PC.
async fn pairing_code(State(l): State<Arc<Launcher>>) -> Response {
    match l.next_pc_code().await {
        Ok(c) => axum::Json(c).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// A site join code for the next PC when it is another server, from the Vesper server on
/// this PC.
async fn site_join_code(State(l): State<Arc<Launcher>>) -> Response {
    match l.next_server_code().await {
        Ok(c) => (StatusCode::CREATED, axum::Json(c)).into_response(),
        Err(e) => launcher_error(e),
    }
}

async fn join(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let j = match serde_json::from_slice(&body) {
        Ok(crate::setup::JoinBody::Join(j)) => j,
        Ok(crate::setup::JoinBody::OnTv(t)) => {
            return match l.set_on_tv(t.on_tv) {
                Ok(()) => axum::Json(l.setup_view()).into_response(),
                Err(e) => launcher_error(e),
            };
        }
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    let l2 = l.clone();
    match detached(async move { l2.join(&j.server, j.code).await }).await {
        Ok(_) => axum::Json(l.setup_view()).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// The Vesper servers found on the network (mDNS), for the wizard to offer. The server on this
/// PC (by its ID, from its `GET /api/v1/server`) is marked `here`: the setup never offers it as
/// a site to join, nor counts it as a site found.
async fn servers(State(l): State<Arc<Launcher>>) -> Response {
    let local = l.local_server().ok();
    let found = tokio::task::spawn_blocking(move || {
        let found = protocol::discover::discover(std::time::Duration::from_millis(1500))
            .map_err(|e| e.to_string())?;
        let here = local.as_deref().and_then(local_server_id);
        Ok::<_, String>(sites_json(found, here.as_deref()))
    })
    .await;
    match found {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            &format!("can't look for servers on the network: {e}"),
        ),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

/// The ID of the Vesper server at `base` (this PC's), or `None` if it doesn't answer.
fn local_server_id(base: &str) -> Option<String> {
    let r = crate::http::request(
        "GET",
        &format!("{base}/api/v1/server"),
        &[],
        None,
        std::time::Duration::from_secs(2),
    )
    .ok()
    .filter(|r| r.status == 200)?;
    let v: serde_json::Value = serde_json::from_slice(&r.body).ok()?;
    v["id"].as_str().map(str::to_string)
}

/// The servers found, as `GET /sites` lists them (`here`: the server with this PC's server's ID).
fn sites_json(
    found: Vec<protocol::discover::DiscoveredServer>,
    here: Option<&str>,
) -> Vec<serde_json::Value> {
    found
        .into_iter()
        .filter_map(|s| {
            let url = s.base_url()?;
            let host = crate::roles::url_host(&url);
            let is_here = here.is_some_and(|id| id == s.id);
            Some(json!({"name": s.name, "site": s.site, "url": url, "host": host, "version": s.version, "here": is_here}))
        })
        .collect()
}

async fn leave(State(l): State<Arc<Launcher>>) -> Response {
    let l2 = l.clone();
    match tokio::task::spawn_blocking(move || l2.leave()).await {
        Ok(Ok(())) => axum::Json(l.setup_view()).into_response(),
        Ok(Err(e)) => launcher_error(e),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

/// Runs `work` in a task of its own and waits for it: when the page that asked goes away (a
/// reload, a closed window), the request is dropped but an update, a rollback, a start or a
/// stop still runs to its end and records its outcome.
async fn detached<T: Send + 'static>(
    work: impl std::future::Future<Output = Result<T, LauncherError>> + Send + 'static,
) -> Result<T, LauncherError> {
    tokio::spawn(work)
        .await
        .map_err(|e| LauncherError::Io(e.to_string()))?
}

async fn start(State(l): State<Arc<Launcher>>, Path(product): Path<String>) -> Response {
    match detached(async move { l.start_product(&product).await }).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => launcher_error(e),
    }
}

async fn stop(State(l): State<Arc<Launcher>>, Path(product): Path<String>) -> Response {
    match detached(async move { l.stop_product(&product).await }).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => launcher_error(e),
    }
}

async fn status(State(l): State<Arc<Launcher>>) -> Response {
    match tokio::task::spawn_blocking(move || l.report()).await {
        Ok(r) => axum::Json(r).into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

async fn action(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let a: LauncherAction = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    match detached(async move { crate::channel::run_action(&l, &a).await }).await {
        Ok(o) => axum::Json(o).into_response(),
        Err(e) => launcher_error(e),
    }
}

async fn upload(
    State(l): State<Arc<Launcher>>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(sig) = headers
        .get(SIGNATURE_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            base64::engine::general_purpose::STANDARD
                .decode(v.trim())
                .ok()
        })
        .and_then(|b| String::from_utf8(b).ok())
    else {
        return error(
            StatusCode::BAD_REQUEST,
            "badRequest",
            "the package's signature (its .minisig file, base64) is missing from X-Vesper-Signature",
        );
    };
    let name = q.get("file").cloned().unwrap_or_else(|| "package".into());
    let r = tokio::task::spawn_blocking(move || {
        let tmp = l
            .config()
            .state_dir
            .join(format!(".upload-{}", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, &body).map_err(|e| LauncherError::Io(e.to_string()))?;
        let mut r = l.add_package(&tmp, &name, &sig);
        // A product not managed here yet (the setup's "from a file" before its first install):
        // its signature was good, so it is managed from now on and stored.
        if let Err(LauncherError::UnknownProduct(p)) = &r {
            let p = p.clone();
            r = crate::github::prepare_add(&l, &p).and_then(|added| {
                let r = l.add_package(&tmp, &name, &sig);
                if r.is_err() && added {
                    l.forget_added(&p);
                }
                r
            });
        }
        let _ = std::fs::remove_file(&tmp);
        r
    })
    .await;
    match r {
        Ok(Ok(v)) => (
            StatusCode::CREATED,
            axum::Json(json!({
                "product": v.meta.product,
                "version": v.meta.version,
                "platform": v.meta.platform,
                "keyId": v.key_id,
            })),
        )
            .into_response(),
        Ok(Err(e)) => launcher_error(e),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

async fn catalogue(State(l): State<Arc<Launcher>>) -> Response {
    match tokio::task::spawn_blocking(move || l.catalogue()).await {
        Ok(Ok(products)) => axum::Json(protocol::Catalogue { products }).into_response(),
        Ok(Err(e)) => launcher_error(e),
        Err(e) => launcher_error(LauncherError::Io(e.to_string())),
    }
}

async fn diagnostics(State(l): State<Arc<Launcher>>) -> Response {
    axum::Json(crate::diagnostics::run(&l).await).into_response()
}

async fn logs(
    State(l): State<Arc<Launcher>>,
    Path(product): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let lines = q
        .get("lines")
        .and_then(|n| n.parse().ok())
        .unwrap_or(200usize)
        .min(5000);
    match l.logs(&product, lines).await {
        Ok(t) => ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], t).into_response(),
        Err(e) => launcher_error(e),
    }
}

async fn machine(State(l): State<Arc<Launcher>>) -> Response {
    axum::Json(l.machine_view().await).into_response()
}

async fn recommend(
    State(l): State<Arc<Launcher>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let only = q.get("only").map(|v| v == "yes");
    let found = l.site().is_some();
    let role = crate::machine::recommend(
        only,
        q.get("seat").map(String::as_str),
        l.display_ok(),
        found,
    );
    let name = crate::machine::role_def(role).map_or(role, |r| r.name);
    axum::Json(json!({"role": role, "name": name})).into_response()
}

/// `PUT /launcher/v1/machine` and `POST …/review`: a [`crate::machine::Choice`] with these.
struct MachineBody {
    choice: crate::machine::Choice,
    source: Option<crate::machine::Source>,
    /// A join code for a server joining a site (single use).
    code: Option<String>,
    /// The change removes the server: the person read the review's warning.
    confirm: bool,
}

fn machine_body(body: &[u8]) -> Result<MachineBody, String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    if let Some(bad) = v.as_object().and_then(|o| {
        o.keys().find(|k| {
            !matches!(
                k.as_str(),
                "role" | "products" | "site" | "source" | "code" | "confirm"
            )
        })
    }) {
        return Err(format!("unknown field `{bad}`"));
    }
    let mut m = v.clone();
    let choice: crate::machine::Choice = {
        if let Some(o) = m.as_object_mut() {
            o.remove("source");
            o.remove("code");
            o.remove("confirm");
        }
        serde_json::from_value(m).map_err(|e| e.to_string())?
    };
    let source = match v.get("source") {
        Some(s) => Some(serde_json::from_value(s.clone()).map_err(|e| e.to_string())?),
        None => None,
    };
    Ok(MachineBody {
        choice,
        source,
        code: v.get("code").and_then(|c| c.as_str()).map(str::to_string),
        confirm: v.get("confirm").and_then(|c| c.as_bool()).unwrap_or(false),
    })
}

async fn review(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let b = match machine_body(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e),
    };
    let source = b.source.unwrap_or_else(|| l.run_source_now());
    match l.machine_review(&b.choice, source).await {
        Ok(r) => axum::Json(r).into_response(),
        Err(e) => launcher_error(e),
    }
}

async fn set_machine(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let b = match machine_body(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e),
    };
    // Removing the server takes the person's word after the review's warning.
    let source = b.source.unwrap_or_else(|| l.run_source_now());
    match l.machine_review(&b.choice, source).await {
        Ok(r) if r.needs_confirm && !b.confirm => {
            return error(
                StatusCode::CONFLICT,
                "confirm",
                &format!(
                    "this removes the Vesper server from this PC: {} Send it again with \"confirm\": true",
                    r.warnings.join(" ")
                ),
            );
        }
        Ok(_) => {}
        Err(e) => return launcher_error(e),
    }
    match l.set_machine(b.choice, b.source, b.code) {
        Ok(()) => {
            let l2 = l.clone();
            tokio::spawn(async move { l2.act_on_roles().await });
            axum::Json(l.machine_view().await).into_response()
        }
        Err(e) => launcher_error(e),
    }
}

async fn run_view(State(l): State<Arc<Launcher>>) -> Response {
    axum::Json(l.machine_run()).into_response()
}

async fn retry(State(l): State<Arc<Launcher>>) -> Response {
    l.resume_run();
    let l2 = l.clone();
    tokio::spawn(async move { l2.act_on_roles().await });
    axum::Json(l.machine_run()).into_response()
}

async fn cancel(State(l): State<Arc<Launcher>>) -> Response {
    l.cancel_machine_run();
    axum::Json(l.machine_run()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::discover::DiscoveredServer;

    fn found(id: &str, last: u8) -> DiscoveredServer {
        DiscoveredServer {
            id: id.into(),
            name: format!("SERVER-{last}"),
            site: Some("Example Church".into()),
            version: "0.3.0".into(),
            protocol_version: 1,
            host: format!("server-{last}.local."),
            addresses: vec![std::net::IpAddr::from([192, 0, 2, last])],
            port: 5555,
            fullname: format!("SERVER-{last}._vesper._tcp.local."),
        }
    }

    #[test]
    fn the_server_on_this_pc_is_marked_here() {
        let list = vec![found("id-here", 10), found("id-other", 20)];
        let v = sites_json(list.clone(), Some("id-here"));
        assert_eq!(v[0]["here"], true);
        assert_eq!(v[0]["host"], "192.0.2.10");
        assert_eq!(v[1]["here"], false);
        // No server here (or it doesn't answer): none is.
        let v = sites_json(list, None);
        assert!(v.iter().all(|s| s["here"] == false));
    }
}
