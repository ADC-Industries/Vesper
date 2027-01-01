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
//!   it can't be framed (`X-Frame-Options: DENY`, CSP `frame-ancestors 'none'`) and runs
//!   only its own scripts;
//! - a `POST`, `PUT` or `DELETE` carries `Content-Type: application/json` (or the package
//!   signature header), which a page of another origin can't send without a CORS preflight,
//!   and none is ever granted.
//!
//! | Route | |
//! |---|---|
//! | `GET  /` | the Launcher's window (products, the setup): `launcher.html` of the UI folder ([`crate::Config::ui_folder`]: Oriel's web build's Launcher entry, `apps/oriel/src/launcher/`), or a short page saying it isn't installed |
//! | `GET  /tray` | the tray icon's flyout (status, alert, the apps, Open / Check for updates / Check this PC / Quit): the same page, which shows the flyout at this path |
//! | `GET  /assets/{file}` | the page's scripts, styles and fonts, from the UI folder's `assets/` |
//! | `GET  /tray/do/{action}` | `204`: the flyout's buttons navigate here; the tray app acts on the navigation instead (`open`, `diagnostics`, `hide`, `quit`, `size?h=`, `open-url?u=`: Site settings, from the window too; `launch?p=PRODUCT`: Open an app, from the window too) |
//! | `GET  /launcher/v1/overview` | `Overview`: the status, newer versions in the site's channel, the channel (`channel.lastReached`: when a report last reached the site's server; `channel.github`: how that server checks GitHub, `{enabled, lastCheck?, intervalHours}`, as its report answer said), the setup; `localUpdates`: a person here may start updates (the site's "Local control of updates", [`crate::local`]); `programs`: the program of each installed app with a window, by product; `opened`: how its last Open went, `{at, problem?}` |
//! | `GET  /launcher/v1/setup` | `SetupView`: first run, roles (chosen, offered), joining the site |
//! | `PUT  /launcher/v1/setup` | `{roles?, done?, machineName?}` → `SetupView` (`machineName`: the name for this PC, 1 to 60 characters; `null`: the host name again) |
//! | `GET  /launcher/v1/settings`, `PUT …` | `Settings` `{autoRestart, updates: ask\|nightly\|asSoon, trayAtLogin, releaseChannel?: stable\|beta}`; `PUT` takes the ones to change ([`crate::settings`]) |
//! | `GET  /launcher/v1/camera` | `CameraView`: Vesper Camera ([`crate::camera`]): the switch, what it shows, the pictures to choose from, how it stands and why not; for the tray app what to run (`run` `{source, node?, device?}`, `keep`) |
//! | `PUT  /launcher/v1/camera` | `{on?, picture?: id}` → `CameraView`; `409` a picture that isn't in the list, or a PC that can't have the camera |
//! | `POST /launcher/v1/camera/run` | `{state: off\|starting\|running\|stopped\|missing, lines?}` → `204`: how the tray app's camera program goes (programs only, not a web page) |
//! | `POST /launcher/v1/check` | check for updates now (the site's channel; GitHub without a church server) → `CheckView` `{at, source, problem?, found}`; `429 tooSoon` (with `last`) within a minute of the last |
//! | `GET  /launcher/v1/pairing-code` | `SitePairingCode` `{code, role, kind, expiresInSeconds}`: a code for the next PC to join this site with, from the Vesper server on this PC (which answers it to its own machine only); `409` without a server here |
//! | `GET /launcher/v1/services` | `ServerServices`: what the Vesper server on this PC does, each service on or off (its `GET /api/v1/server/services`). `404` without a server here (the overview's `adminUrl` says whether there is one), `503` while it doesn't answer |
//! | `PUT /launcher/v1/services/{id}`, `POST /launcher/v1/services/{id}/restart` | `SetService`, `RestartService`, with the site's admin `password`: passed on to that server, which checks it (`403`: wrong, or missing where the site has one; `429` after too many wrong ones) and answers as it does (`409 liveShow` while in use, without `confirm`) |
//! | `POST /launcher/v1/site-join-code` | `JoinCodeInfo` `{id, code: "482 913", expiresInSeconds, …}` (`201`): a site join code for the next PC when it is another server, made by the Vesper server on this PC (`POST /api/v1/site/join-code`, as the server machine: loopback is the site's administrator there unless the server runs with `--no-trust-localhost`); earlier codes made there are taken back. `409` without a server here, or when the server refuses |
//! | `POST /launcher/v1/setup/join` | `{server, code?, siteName?}`: join the site (its code, or an admin's approval; `siteName`: the site search's name for it, kept for Oriel's hand-over) → `SetupView`; `server` an off-site join token (`IDNJ1-…`, [`crate::offsite`]): onto the site's link with it, then the same pairing over the link (`join.offSite`, `join.note`); `{onTv: true}`: a display box finishes on the TV (not joined here) |
//! | `GET  /launcher/v1/setup/servers` | the Vesper servers on the network (mDNS, 1.5 s): as `sites` |
//! | `DELETE /launcher/v1/setup/join` | take a waiting join back, or leave the site (as `POST /launcher/v1/leave`) → `SetupView` |
//! | `GET  /launcher/v1/site` | `LauncherSiteInfo` `{siteId, siteName, serverName, serverId, server, address, pcId, role?, launcherKey, appKeys: [{app, keyId}], joinedAt, lastReached?}`: the site this machine is in, as the Launcher holds it (key ids only, never the keys); `404 notFound` when it isn't in one |
//! | `GET  /launcher/v1/link` | `LauncherLink` `{proxy?, enrolled, connected, transport?, address?, error?, site?, serverId?, pairAgain}`: the PC's link to its site over IDN's link and the apps' local proxy (`proxy`: `http://127.0.0.1:5559`, or any free port when taken; the server's API over the link, HTTP and WebSocket); no `proxy` while there is no link; `pairAgain`: paired before the link existed |
//! | `POST /launcher/v1/leave` | `{}` → `LauncherLeft` `{siteName?, serverTold, problem?, stopped}`: leave the site (`vesper-launcher leave`): the site's server is told with the Launcher key (`DELETE /api/v1/updates/launchers/{machineId}`: the PC's row and its keys go there), the keys are forgotten here (`site.json`: the Launcher key and the app keys held), and what needs a site stops (the display box role's Vesper Mosaic, set up again once the machine joins a site); a waiting join is taken back. Not told (the server unreachable), it still leaves here: `problem` says so |
//! | `GET  /launcher/v1/app-key/{app}` | `AppKeyHandoff` `{app, siteId, siteName, serverId, baseUrl, pcId, key: {token, keyId}}`: the PC's key for `app` (`oriel`, `site-manager`, `transept`, `cantor`) the Launcher holds, for that app on this PC. None held yet (the app is newer than the join): made now, as `…/reissue` makes it. `404 notFound` for another app, or when this PC isn't in a site or is a display box; `409`, `503` as `…/reissue` when one had to be made |
//! | `POST /launcher/v1/app-key/{app}/reissue` | `{}` → `AppKeyHandoff`: a new key for `app` from the site's server (the one before is revoked), stored and handed over; `404` as above, `409 conflict` refused (the PC was removed: join again), `503 unavailable` the site's server can't be reached or can't make one now |
//! | `POST /launcher/v1/products/{product}/start`, `…/stop` | Launch, Stop (body `{}`) → `204` |
//! | `POST /launcher/v1/products/{product}/opened` | `{problem?}` → `204`: how the tray app's Open of an app went (programs only, not a web page) |
//! | `POST /launcher/v1/products/{product}/uninstall` | `{}` → `202 {}`: uninstall it and stop managing it (the Vesper server, Oriel, Vesper Site Manager, Transept, Cantor \| Live, Vesper Mosaic); it runs after the answer, the run's progress shows how it goes. `404` unknown product, `409` not installed or not one the Launcher uninstalls, `403` the Vesper server (`vesper`) from anything but a program on this PC itself |
//! | `POST /launcher/v1/products/{product}/install-now` | `{confirm?}` → `202 RunView`: an app the server here goes without (`run.missing`) installed at once, not at night; it runs after the answer, `run.missing[].installing` and the run's progress show how it goes, and a failure is said in its `note` (the night's try stays). `409 confirm` while a service, a recording, a stream or live captions are on at the server on this PC, without `confirm: true`; `404` not such an app, `409` not waiting to be installed |
//! | `GET  /launcher/v1/status` | `LauncherReport`: products, versions, states, health |
//! | `POST /launcher/v1/actions` | `LauncherAction` (update: from the store, else downloaded from the site's channel, else from GitHub; rollback; install: "Add app") → `UpdateOutcome`; an update or rollback `403 managedBySite` when the site turned "Local control of updates" off, unless the site's server on this PC passes on an admin's action ([`SITE_ACTION_HEADER`]) |
//! | `GET  /launcher/v1/catalogue` | `Catalogue`: the products this machine can add, from the site's channel and GitHub |
//! | `POST /launcher/v1/restore?file=NAME` | a lost server's backup as the body, its passphrase base64 in `X-Vesper-Passphrase` → `RestoreFile` `{file, serverName, serverId, createdAt, collections}`: checked and kept for the setup with `site.mode: "restore"` ([`crate::restore`]) |
//! | `POST /launcher/v1/restore/cloud` | `{place: CloudRestorePlace, passphrase}`: a recovery file (opened here) or a storage's sign-in → `{locations}`: kept in memory for the setup with `site.mode: "restore"` ([`crate::restore`]) |
//! | `POST /launcher/v1/restore/google` | `{url}`: the address the browser ended on after Google's page, while the run's `google` `{url, busy, problem?}` asks for it → the run |
//! | `POST /launcher/v1/packages?file=NAME` | a package as the body, its `.minisig` base64 in `X-Vesper-Signature` → stored after verification: `{product, version, platform, keyId}` (a product this machine doesn't manage yet is managed from then on, as "Add app" does, so the setup can install it "from a file") |
//! | `GET  /launcher/v1/products/{product}/logs?lines=200` | its log, as text |
//! | `GET  /launcher/v1/log?maxBytes=` | `LogTail` (JSON): the end of the Launcher's own log, 256 KiB (at most 4 MiB): its `--log-file`, else on Linux the journal of `vesper-launcher.service` ([`crate::own_log`]) |
//! | `GET  /launcher/v1/diagnostics` | `Diagnostics`: IDN's network checks (its doctor library: groups, problems first, each with its explanation and fix; `doctor` is a `protocol::IdnDoctorReport`), the Launcher's status, a report to copy (keys and tokens redacted) |
//! | `GET  /launcher/v1/version` | `{version}`: the Launcher's own health check (its self-update) |
//! | `GET  /launcher/v1/machine` | `MachineView`: what this PC does (the role the first setup chose, products with their state, site, source), the roles offered, the run under way |
//! | `POST /launcher/v1/machine/review` | `{role, products?, site?, source?}` → `Review`: kept, installed, removed (nothing changes) |
//! | `PUT  /launcher/v1/machine` | `{role, products?, site?, source?, code?, confirm?}` → `MachineView`: saved and acted on (`409 confirm` when it removes the server without `confirm: true`). The first setup sends the role its questions gave; Add or remove products sends the PC's role and site again with the products ticked |
//! | `GET  /launcher/v1/machine/run` | `RunView`: each product's install or removal (phase, bytes, percent, plain words, details), the steps |
//! | `POST /launcher/v1/machine/run/retry`, `…/cancel` | carry on now (from where the downloads stopped; an app a server goes without is installed now, not at night) / stop (what was downloaded is kept) → `RunView` |
//! | `GET  /launcher/v1/admin-password/reset` | `{serverId}`: the Vesper server on this PC, whose admin password can be reset here (`null`: none, or it doesn't answer). Programs only |
//! | `POST /launcher/v1/admin-password/reset` | `{password}` → `204`: a new admin password for the site, set on the Vesper server on this PC (`PUT /api/v1/site/admin-password` without the current one, as its own machine; the same as `vesper-launcher admin-password reset`). `400 badRequest` too short (fewer than 8 characters) or refused by the server, `409 conflict` no Vesper server installed here or it doesn't take the reset from here, `503 unavailable` the server on this PC doesn't answer. Programs only (Vesper Site Manager on this PC) |
//! | `GET  /launcher/v1/sites` | the sites found on the network (their servers, mDNS): `[{id, name, site, url, host, version, here}]` (`id`: the server's; `site`: the site's name, `null` from an older server or one in another server's site; `here`: it is the server on this PC) |
//!
//! The app key routes and the admin password's reset answer programs only (the apps' native
//! sides): a request a browser makes (`Origin`, `Referer` or `Sec-Fetch-*`), even from the
//! Launcher's own page, is refused.
//! Uninstalling the Vesper server takes a request seen to come from this machine (its peer
//! address known and loopback) that no proxy passed on (`Forwarded`, `X-Forwarded-For`,
//! `X-Real-IP`): the site's server passes a remote admin's request on only for other products.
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
        .route("/tray", get(page))
        .route("/assets/{*file}", get(asset))
        .route(
            "/tray/do/{action}",
            get(|| async { StatusCode::NO_CONTENT.into_response() }),
        )
        .route("/launcher/v1/overview", get(overview))
        .route("/launcher/v1/setup", get(setup).put(set_setup))
        .route("/launcher/v1/setup/join", post(join).delete(leave))
        .route("/launcher/v1/setup/servers", get(servers))
        .route("/launcher/v1/site", get(site_info))
        .route("/launcher/v1/link", get(link))
        .route("/launcher/v1/leave", post(leave_site))
        .route("/launcher/v1/settings", get(settings).put(set_settings))
        .route("/launcher/v1/camera", get(camera).put(set_camera))
        .route("/launcher/v1/camera/run", post(camera_run))
        .route("/launcher/v1/check", post(check))
        .route("/launcher/v1/pairing-code", get(pairing_code))
        .route("/launcher/v1/site-join-code", post(site_join_code))
        .route("/launcher/v1/services", get(services))
        .route(
            "/launcher/v1/services/{id}",
            axum::routing::put(set_service),
        )
        .route("/launcher/v1/services/{id}/restart", post(restart_service))
        .route("/launcher/v1/sites", get(servers))
        .route("/launcher/v1/machine", get(machine).put(set_machine))
        .route("/launcher/v1/machine/review", post(review))
        .route("/launcher/v1/machine/run", get(run_view))
        .route("/launcher/v1/machine/run/retry", post(retry))
        .route("/launcher/v1/machine/run/cancel", post(cancel))
        .route("/launcher/v1/products/{product}/start", post(start))
        .route("/launcher/v1/products/{product}/stop", post(stop))
        .route("/launcher/v1/products/{product}/uninstall", post(uninstall))
        .route(
            "/launcher/v1/products/{product}/install-now",
            post(install_now),
        )
        .route("/launcher/v1/products/{product}/opened", post(opened))
        .route(
            "/launcher/v1/products/{product}/waiting",
            get(waiting).post(answer_waiting),
        )
        .route(
            "/launcher/v1/admin-password/reset",
            get(reset_server).post(reset_admin_password),
        )
        .route("/launcher/v1/app-key/{app}", get(app_key))
        .route("/launcher/v1/app-key/{app}/reissue", post(reissue_app_key))
        .route("/launcher/v1/status", get(status))
        .route("/launcher/v1/actions", post(action))
        .route("/launcher/v1/catalogue", get(catalogue))
        .route(
            "/launcher/v1/packages",
            post(upload).layer(axum::extract::DefaultBodyLimit::max(MAX_PACKAGE)),
        )
        .route(
            "/launcher/v1/restore",
            post(choose_restore).layer(axum::extract::DefaultBodyLimit::max(MAX_PACKAGE)),
        )
        .route("/launcher/v1/restore/cloud", post(choose_cloud))
        .route("/launcher/v1/restore/google", post(google_pasted))
        .route("/launcher/v1/products/{product}/logs", get(logs))
        .route("/launcher/v1/diagnostics", get(diagnostics))
        .merge(crate::own_log::routes())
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
        // The site runs on this PC: named beside the error, as the server's `409` names it.
        LauncherError::SiteRunHere(site) => {
            return (
                StatusCode::CONFLICT,
                axum::Json(json!({
                    "error": {"code": "siteRunHere", "message": e.to_string()},
                    "site": site,
                })),
            )
                .into_response();
        }
        LauncherError::UnknownProduct(_) => (StatusCode::NOT_FOUND, "notFound"),
        LauncherError::Invalid(_) => (StatusCode::CONFLICT, "conflict"),
        LauncherError::Signature(_) => (StatusCode::UNPROCESSABLE_ENTITY, "badSignature"),
        LauncherError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        LauncherError::ManagedBySite(_) => (StatusCode::FORBIDDEN, "managedBySite"),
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

/// The Launcher's window and the tray's flyout (one page: it shows the flyout at `/tray`):
/// `launcher.html` of the UI folder, else a short page saying the window isn't installed.
async fn page(State(l): State<Arc<Launcher>>) -> Response {
    let file = l.config().ui_folder().join("launcher.html");
    match read_file(file).await {
        Ok(b) => html(b),
        Err(_) => html(NOT_INSTALLED.as_bytes().to_vec()),
    }
}

/// One of the page's files from the UI folder's `assets/` (no `..`, nothing outside it).
async fn asset(State(l): State<Arc<Launcher>>, Path(file): Path<String>) -> Response {
    let rel = std::path::Path::new(&file);
    let plain = !file.contains('\\')
        && rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return error(StatusCode::NOT_FOUND, "notFound", "no such file");
    }
    let path = l.config().ui_folder().join("assets").join(rel);
    match read_file(path).await {
        Ok(b) => (
            [
                (header::CONTENT_TYPE, content_type(&file)),
                // (Their names carry a hash of their content.)
                (header::CACHE_CONTROL, "max-age=31536000, immutable"),
            ],
            b,
        )
            .into_response(),
        Err(_) => error(StatusCode::NOT_FOUND, "notFound", "no such file"),
    }
}

/// A file of the UI folder (read off the async threads).
async fn read_file(path: std::path::PathBuf) -> std::io::Result<Vec<u8>> {
    tokio::task::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(std::io::Error::other)?
}

/// The media type of a built file, by its extension.
fn content_type(file: &str) -> &'static str {
    match file
        .rsplit_once('.')
        .map(|(_, x)| x.to_ascii_lowercase())
        .as_deref()
    {
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("json") => "application/json",
        Some("html") => "text/html; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The page, never framed, scripts only its own.
fn html(source: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'none'",
            ),
        ],
        source,
    )
        .into_response()
}

/// What `GET /` shows when the window's files aren't there (a broken install, or a build
/// without Oriel's web build: `--ui-dir apps/oriel/dist` after `npm run build` there).
const NOT_INSTALLED: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Vesper Launcher</title>
<style>body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#121317;color:#ecedf1;font:14px/1.5 system-ui,sans-serif}main{max-width:440px;padding:24px;text-align:center}h1{font-size:18px}p{color:#a3a7b3}</style>
</head><body><main><h1>The Launcher's window isn't installed</h1>
<p>The Vesper Launcher is running and keeps Vesper up to date, but the files of its window are missing. Reinstall the Vesper Launcher to get them back.</p></main></body></html>
"#;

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

/// Vesper Camera, for the window and the tray app.
async fn camera(State(l): State<Arc<Launcher>>) -> Response {
    axum::Json(l.camera_view().await).into_response()
}

async fn set_camera(State(l): State<Arc<Launcher>>, body: Bytes) -> Response {
    let c: crate::camera::CameraChange = match serde_json::from_slice(&body) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    match detached(async move { l.set_camera(c).await }).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// How the tray app's camera program goes. Not from a web page.
async fn camera_run(State(l): State<Arc<Launcher>>, headers: HeaderMap, body: Bytes) -> Response {
    if from_a_browser(&headers) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "only the tray app says how the camera goes",
        );
    }
    match serde_json::from_slice(&body) {
        Ok(r) => {
            l.camera_reported(r);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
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
    match detached(async move { l2.join(&j.server, j.code, j.site_name).await }).await {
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
            Some(json!({"id": s.id, "name": s.name, "site": s.site, "url": url, "host": host, "version": s.version, "here": is_here}))
        })
        .collect()
}

/// `DELETE /launcher/v1/setup/join`: a waiting join taken back, or the site left
/// ([`Launcher::leave_site`]); the setup as it is then.
async fn leave(State(l): State<Arc<Launcher>>) -> Response {
    let l2 = l.clone();
    match detached(async move { l2.leave_site().await }).await {
        Ok(_) => axum::Json(l.setup_view()).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// `POST /launcher/v1/leave`: the site left ([`Launcher::leave_site`]); what it did.
async fn leave_site(State(l): State<Arc<Launcher>>) -> Response {
    match detached(async move { l.leave_site().await }).await {
        Ok(left) => axum::Json(left).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// `GET /launcher/v1/site`: the site this machine is in.
async fn site_info(State(l): State<Arc<Launcher>>) -> Response {
    match l.site_info() {
        Some(i) => axum::Json(i).into_response(),
        None => error(StatusCode::NOT_FOUND, "notFound", "this PC isn't in a site"),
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

/// Uninstalls a product (the server machine's pass-through for an admin, or a program here).
async fn uninstall(
    State(l): State<Arc<Launcher>>,
    Path(product): Path<String>,
    headers: HeaderMap,
    ext: axum::http::Extensions,
) -> Response {
    if product == protocol::PRODUCT_ID && !genuinely_local(&headers, &ext) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the Vesper server is uninstalled only from this machine itself",
        );
    }
    match detached(async move { l.uninstall_product(&product).await }).await {
        Ok(()) => (StatusCode::ACCEPTED, axum::Json(json!({}))).into_response(),
        Err(e) => launcher_error(e),
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallNowBody {
    #[serde(default)]
    confirm: bool,
}

/// "Install now" on an app the server here goes without.
async fn install_now(
    State(l): State<Arc<Launcher>>,
    Path(product): Path<String>,
    body: Bytes,
) -> Response {
    let b: InstallNowBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    if !b.confirm && l.server_in_use().await {
        return error(
            StatusCode::CONFLICT,
            "confirm",
            "a service or a recording is on at the server on this PC: send it again with \"confirm\": true to install now",
        );
    }
    match l.install_now(&product) {
        Ok(()) => (StatusCode::ACCEPTED, axum::Json(l.machine_run())).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// A request seen to come from this machine (its peer known and loopback) that no proxy passed
/// on.
fn genuinely_local(h: &HeaderMap, ext: &axum::http::Extensions) -> bool {
    let peer_here = ext
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ConnectInfo(p)| p.ip().to_canonical().is_loopback());
    let proxied = ["forwarded", "x-forwarded-for", "x-real-ip"]
        .iter()
        .any(|k| h.contains_key(*k));
    peer_here && !proxied
}

/// A request a web browser made (for any page, the Launcher's own too).
fn from_a_browser(h: &HeaderMap) -> bool {
    h.contains_key(header::ORIGIN)
        || h.contains_key(header::REFERER)
        || h.keys().any(|k| k.as_str().starts_with("sec-fetch-"))
}

fn app_key_error(e: crate::launcher::AppKeyError) -> Response {
    use crate::launcher::AppKeyError as E;
    match e {
        E::NotHere(m) => error(StatusCode::NOT_FOUND, "notFound", &m),
        E::Refused(m) => error(StatusCode::CONFLICT, "conflict", &m),
        E::Unavailable(m) => error(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &m),
        E::Io(m) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal", &m),
    }
}

const NOT_FOR_BROWSERS: &str =
    "the PC's app keys are handed to programs on this PC only, not to web pages";

/// The app a key route names, or why not (a browser's request, an unknown app).
fn key_app(headers: &HeaderMap, app: &str) -> Result<protocol::PcApp, Box<Response>> {
    if from_a_browser(headers) {
        return Err(Box::new(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            NOT_FOR_BROWSERS,
        )));
    }
    protocol::PcApp::parse(app).ok_or_else(|| {
        Box::new(error(
            StatusCode::NOT_FOUND,
            "notFound",
            &format!("no app {app:?} holds a PC key (oriel, site-manager, transept, cantor)"),
        ))
    })
}

/// Runs a key request to its end (a client gone doesn't stop it halfway) and answers it.
async fn key_answer<F>(f: F) -> Response
where
    F: std::future::Future<Output = Result<protocol::AppKeyHandoff, crate::launcher::AppKeyError>>
        + Send
        + 'static,
{
    match tokio::spawn(f).await {
        Ok(Ok(h)) => axum::Json(h).into_response(),
        Ok(Err(e)) => app_key_error(e),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

/// The PC's key for an app, as the Launcher holds it (made now when none is held yet).
async fn app_key(
    State(l): State<Arc<Launcher>>,
    Path(app): Path<String>,
    headers: HeaderMap,
) -> Response {
    let app = match key_app(&headers, &app) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    key_answer(async move { l.app_key(app).await }).await
}

/// `GET /launcher/v1/link`: the PC's link to its site and the apps' local proxy
/// ([`protocol::LauncherLink`]).
async fn link(State(l): State<Arc<Launcher>>) -> axum::Json<protocol::LauncherLink> {
    axum::Json(l.link_view())
}

/// A new key for an app from the site's server, stored and handed over.
async fn reissue_app_key(
    State(l): State<Arc<Launcher>>,
    Path(app): Path<String>,
    headers: HeaderMap,
) -> Response {
    let app = match key_app(&headers, &app) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    key_answer(async move { l.reissue_app_key(app).await }).await
}

/// A browser's request made by the Launcher's own page: a same-origin `fetch()` (its `Origin`
/// this API's own, or `Sec-Fetch-Site: same-origin`).
fn from_own_page(h: &HeaderMap) -> bool {
    let text = |k: header::HeaderName| h.get(k).and_then(|v| v.to_str().ok());
    let host = text(header::HOST).unwrap_or("");
    let own = format!("http://{host}");
    text(header::ORIGIN).is_some_and(|o| o == own)
        || h.get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.eq_ignore_ascii_case("same-origin"))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetAdminPassword {
    password: String,
}

/// Why a browser's request about the reset is refused, or `None` for a program's.
fn reset_refused(headers: &HeaderMap) -> Option<Response> {
    from_a_browser(headers).then(|| {
        error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the admin password is reset by a program on this PC only: Vesper Site Manager",
        )
    })
}

/// The Vesper server on this PC, whose admin password can be reset here.
async fn reset_server(State(l): State<Arc<Launcher>>, headers: HeaderMap) -> Response {
    if let Some(no) = reset_refused(&headers) {
        return no;
    }
    let id = tokio::task::spawn_blocking(move || {
        l.local_server().ok().and_then(|b| local_server_id(&b))
    })
    .await
    .unwrap_or_default();
    axum::Json(json!({ "serverId": id })).into_response()
}

/// A new admin password for the site, set on the Vesper server on this PC (Vesper Site Manager
/// here; the command line's `admin-password reset` on a headless server).
async fn reset_admin_password(
    State(l): State<Arc<Launcher>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(no) = reset_refused(&headers) {
        return no;
    }
    let b: ResetAdminPassword = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    use crate::cli::AdminPasswordError as E;
    if b.password.chars().count() < protocol::ADMIN_PASSWORD_MIN_CHARS {
        return error(
            StatusCode::BAD_REQUEST,
            "badRequest",
            &E::TooShort.to_string(),
        );
    }
    let base = match l.local_server() {
        Ok(b) => b,
        Err(m) => return error(StatusCode::CONFLICT, "conflict", &m),
    };
    let r =
        tokio::task::spawn_blocking(move || crate::cli::reset_admin_password(&base, b.password))
            .await;
    match r {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e @ (E::TooShort | E::Refused(_)))) => {
            error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string())
        }
        Ok(Err(E::NotLocal(m))) => error(
            StatusCode::CONFLICT,
            "conflict",
            &format!("the Vesper server on this PC doesn't take the reset from here ({m})"),
        ),
        Ok(Err(E::Unreachable)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "the Vesper server on this PC doesn't answer: is it running?",
        ),
        Ok(Err(E::Other(m))) => error(StatusCode::BAD_GATEWAY, "internal", &m),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

/// How long the server may take to say how its services are, and to switch one (a recording is
/// finished first).
const SERVICES_SAID: std::time::Duration = std::time::Duration::from_secs(10);
const SERVICE_SWITCHED: std::time::Duration = std::time::Duration::from_secs(60);

/// The services of the Vesper server on this PC (`protocol::ServerServices`).
async fn services(State(l): State<Arc<Launcher>>) -> Response {
    ask_services(l, "GET", String::new(), None).await
}

/// Turns one on or off, with the site's admin password.
async fn set_service(
    State(l): State<Arc<Launcher>>,
    Path(id): Path<protocol::ServiceId>,
    body: Bytes,
) -> Response {
    let mut b: protocol::SetService = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    // (Always said, so that the server always asks for it.)
    b.password.get_or_insert_default();
    let body = serde_json::to_vec(&b).unwrap_or_default();
    ask_services(l, "PUT", format!("/{}", id.as_str()), Some(body)).await
}

async fn restart_service(
    State(l): State<Arc<Launcher>>,
    Path(id): Path<protocol::ServiceId>,
    body: Bytes,
) -> Response {
    let mut b: protocol::RestartService = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    b.password.get_or_insert_default();
    let body = serde_json::to_vec(&b).unwrap_or_default();
    let path = format!("/{}/restart", id.as_str());
    ask_services(l, "POST", path, Some(body)).await
}

/// Passes a request about the services on to the Vesper server on this PC, and its answer
/// back as it is.
async fn ask_services(
    l: Arc<Launcher>,
    method: &'static str,
    path: String,
    body: Option<Vec<u8>>,
) -> Response {
    let base = match l.local_server() {
        Ok(b) if l.product_installed(protocol::PRODUCT_ID) => b,
        _ => {
            return error(
                StatusCode::NOT_FOUND,
                "notFound",
                "the Vesper server isn't installed on this PC",
            );
        }
    };
    let limit = match body {
        Some(_) => SERVICE_SWITCHED,
        None => SERVICES_SAID,
    };
    let asked = tokio::task::spawn_blocking(move || {
        let url = format!("{base}{}/server/services{path}", protocol::API_PREFIX);
        let json: &[(&str, &str)] = &[("Content-Type", "application/json")];
        let headers = if body.is_some() { json } else { &[] };
        crate::http::request(method, &url, headers, body.as_deref(), limit)
    })
    .await;
    let r = match asked {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "the Vesper server on this PC doesn't answer: is it running?",
            );
        }
        Err(e) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                &e.to_string(),
            );
        }
    };
    match StatusCode::from_u16(r.status) {
        Ok(StatusCode::UNAUTHORIZED) => error(
            StatusCode::CONFLICT,
            "conflict",
            "the Vesper server on this PC takes no changes from here (--no-trust-localhost): use Vesper Site Manager",
        ),
        Ok(s) => (s, [(header::CONTENT_TYPE, "application/json")], r.body).into_response(),
        Err(e) => error(StatusCode::BAD_GATEWAY, "internal", &e.to_string()),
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

/// Marks a request to `POST /launcher/v1/actions` as an admin's action from Vesper Site Manager, passed on by
/// the site's server on this PC (`/server-machine/actions`): it runs even when the site turned
/// "Local control of updates" off. Not taken from a web page.
pub const SITE_ACTION_HEADER: &str = "x-vesper-site-action";

async fn action(State(l): State<Arc<Launcher>>, headers: HeaderMap, body: Bytes) -> Response {
    let a: LauncherAction = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    // An update or a rollback started on this PC (the window, a program): only under local
    // control. (Oriel's queued updates come with the report's answer and always run.)
    let from_site = headers.contains_key(SITE_ACTION_HEADER) && !from_a_browser(&headers);
    if matches!(
        a,
        LauncherAction::Update { .. } | LauncherAction::Rollback { .. }
    ) && !from_site
        && let Err(e) = l.local_update_allowed()
    {
        return launcher_error(e);
    }
    match detached(async move { crate::channel::run_action(&l, &a).await }).await {
        Ok(o) => axum::Json(o).into_response(),
        Err(e) => launcher_error(e),
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OpenedBody {
    #[serde(default)]
    problem: Option<String>,
}

/// `POST /launcher/v1/products/{product}/opened` (the tray app, after "Open": `{problem?}`):
/// how it went, for the window and the flyout (`Overview.opened`). Not from a web page.
async fn opened(
    State(l): State<Arc<Launcher>>,
    Path(product): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if from_a_browser(&headers) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "only the tray app says how opening an app went",
        );
    }
    let b: OpenedBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    let problem = b
        .problem
        .map(|p| p.chars().take(500).collect::<String>())
        .filter(|p| !p.trim().is_empty());
    match l.note_opened(&product, problem) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => launcher_error(e),
    }
}

/// `GET /launcher/v1/products/{product}/waiting`: its update waiting until it is closed
/// (`protocol::WaitingUpdate`), else `404 notWaiting`.
async fn waiting(State(l): State<Arc<Launcher>>, Path(product): Path<String>) -> Response {
    match l.waiting(&product) {
        Ok(Some(w)) => axum::Json(w).into_response(),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            "notWaiting",
            "no update waits for it to close",
        ),
        Err(e) => launcher_error(e),
    }
}

/// `POST /launcher/v1/products/{product}/waiting` (`protocol::WaitingAnswerBody`): "Close and
/// update", "Later", or the app saying it asks itself; the waiting update after it. From a
/// program on this PC (the tray app, the app itself) or the Launcher's own window only.
async fn answer_waiting(
    State(l): State<Arc<Launcher>>,
    Path(product): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if from_a_browser(&headers) && !from_own_page(&headers) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "a waiting update is answered on this PC only",
        );
    }
    let b: protocol::WaitingAnswerBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, "badRequest", &e.to_string()),
    };
    match l.answer_waiting(&product, b.answer) {
        Ok(w) => axum::Json(w).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// The cloud copies a new server is set up from ([`crate::restore`]).
async fn choose_cloud(
    State(l): State<Arc<Launcher>>,
    axum::Json(want): axum::Json<crate::restore::CloudChoice>,
) -> Response {
    match tokio::task::spawn_blocking(move || l.choose_cloud(want)).await {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => launcher_error(e),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GooglePasted {
    url: String,
}

/// The address the browser ended on after Google's page ([`crate::restore::GoogleAsk`]).
async fn google_pasted(
    State(l): State<Arc<Launcher>>,
    axum::Json(b): axum::Json<GooglePasted>,
) -> Response {
    match l.google_pasted(&b.url) {
        Ok(()) => axum::Json(l.machine_run()).into_response(),
        Err(e) => launcher_error(e),
    }
}

/// The backup a new server is set up from, with its passphrase ([`crate::restore`]).
async fn choose_restore(
    State(l): State<Arc<Launcher>>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(pass) = headers
        .get(crate::restore::PASSPHRASE_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            base64::engine::general_purpose::STANDARD
                .decode(v.trim())
                .ok()
        })
        .and_then(|b| String::from_utf8(b).ok())
        .filter(|p| !p.is_empty())
    else {
        return error(
            StatusCode::BAD_REQUEST,
            "badRequest",
            "Type the backup's passphrase.",
        );
    };
    let name = q.get("file").cloned().unwrap_or_else(|| "backup".into());
    match tokio::task::spawn_blocking(move || l.choose_restore(&name, &body, pass)).await {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => launcher_error(e),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &e.to_string(),
        ),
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
