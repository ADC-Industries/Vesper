//! `/updates/…`: the site's update channel and its Vesper Launchers ([`crate::updates`], G10).
//!
//! | Route | |
//! |---|---|
//! | `GET  /updates/packages` | `UpdatePackage[]`, by product and platform, newest first |
//! | `POST /updates/packages?file=NAME` | a signed package as the body, its `.minisig` file base64 in `X-Vesper-Signature` (admins) → `201 UpdatePackage`; `400` bad signature, `409` already there |
//! | `GET  /updates/packages/{id}/file`, `…/signature` | the package (Range) and its `.minisig` text |
//! | `DELETE /updates/packages/{id}` | (admins) → `204` |
//! | `PUT  /updates/launchers/{machineId}` | a Launcher's `LauncherReport` (its machine's Launcher key, the server machine, or an admin's key: see [`report`]) → `LauncherActions` queued for it, with `github`: this server checking GitHub (on, last check, hours between checks) |
//! | `GET  /updates/launchers` | `LauncherEntry[]`: every Launcher's last report, online, pending actions, newer versions in the channel |
//! | `POST /updates/launchers/{machineId}/actions` | a `LauncherAction` (admins) → `202 LauncherEntry` |
//! | `POST /updates/launchers/{machineId}/join-code` | (that machine's Launcher key only) → `LauncherJoinCode`: a join code for its display box (Vesper Mosaic's embedded IDN Node, or an earlier release's IDN Node) ([`join_code`]) |
//! | `GET  /updates/launchers/{machineId}/pictures` | (that machine's Launcher key only) → `CameraPictures`: the pictures this server sends on the network now, for the machine's Vesper Camera ([`pictures`]) |
//! | `DELETE /updates/launchers/{machineId}` | (that machine's Launcher key only) → `204`: the machine leaves the site, its PC row removed with every key ([`leave`]) |
//! | `POST /updates/launchers/{machineId}/app-key/{app}` | (that machine's Launcher key only) → `201 PairedKey`: the PC's key for `app` (`oriel`, `site-manager`, `transept`, `cantor`; another is `404`), made or re-issued (the one before revoked) ([`app_key`]) |
//! | `GET  /updates/github` | `GithubReleases`: checking Vesper's releases on GitHub (settings, last check, errors, what it brought in) |
//! | `PUT  /updates/github` | `GithubSettings` (admins) → `GithubReleases`; checks at once when on |
//! | `POST /updates/github/check` | (admins) → `202 GithubReleases`: checks now; `409` when off |
//! | `GET  /updates/settings` | `UpdateSettings {localControl}`: the site's update settings |
//! | `PUT  /updates/settings` | `UpdateSettings` (admins) → `UpdateSettings`; every Launcher gets it with the answer to its next report (`LauncherActions.localControl`) |
//! | `GET  /updates/catalogue?machine=ID` | `Catalogue`: the products to add ("Add app"), from GitHub and the channel; with `machine`, only what that machine can run and doesn't have |
//!
//! A machine's **Launcher key** ([`crate::site::launchers`]) is taken by the package list and
//! downloads and by its own machine's report and requests, and by no other route ([`launcher_route`]).

use super::*;
use crate::codex::api::{admin, audit};
use base64::Engine;
use futures_util::StreamExt;
use protocol::{LauncherAction, LauncherActions, LauncherReport};
use serde_json::json;
use vesper_releases::package::same_version;

/// The largest package accepted (4 GiB).
const MAX_PACKAGE: u64 = 4 << 30;
/// The largest Launcher report accepted (a real one is a few KB).
const MAX_REPORT: usize = 64 * 1024;

/// The routes a Launcher key reaches (`/api/v1/…`): the package list and downloads, and a
/// Launcher's report and requests (each route checks the key's machine).
pub(super) fn launcher_route(method: &Method, path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/api/v1/updates/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    match (method, parts.as_slice()) {
        (&Method::GET, ["packages"]) => true,
        (&Method::GET, ["packages", _, "file" | "signature"]) => true,
        (&Method::PUT | &Method::DELETE, ["launchers", m]) => !m.is_empty(),
        (&Method::POST, ["launchers", m, "join-code"]) => !m.is_empty(),
        (&Method::GET, ["launchers", m, "pictures"]) => !m.is_empty(),
        (&Method::POST, ["launchers", m, "app-key", a]) => !m.is_empty() && !a.is_empty(),
        _ => false,
    }
}

/// The Launcher key a request was let in with (by `authenticate`), if any.
type LauncherCaller = Option<axum::Extension<crate::site::launchers::LauncherKey>>;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/updates/packages", get(list).post(upload))
        .route("/updates/packages/{id}", delete(remove))
        .route("/updates/packages/{id}/file", get(file))
        .route("/updates/packages/{id}/signature", get(signature))
        .route("/updates/launchers", get(launchers))
        .route(
            "/updates/launchers/{machine}",
            axum::routing::put(report)
                .layer(axum::extract::DefaultBodyLimit::max(MAX_REPORT))
                .delete(leave),
        )
        .route("/updates/launchers/{machine}/actions", post(queue))
        .route("/updates/launchers/{machine}/join-code", post(join_code))
        .route("/updates/launchers/{machine}/pictures", get(pictures))
        .route("/updates/launchers/{machine}/app-key/{app}", post(app_key))
        .route("/updates/github", get(github).put(set_github))
        .route("/updates/github/check", post(check_github))
        .route("/updates/settings", get(settings).put(set_settings))
        .route("/updates/catalogue", get(catalogue))
}

async fn github(State(app): State<AppState>) -> ApiResult<protocol::GithubReleases> {
    ok(app.shared.releases.status())
}

async fn set_github(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let s: protocol::GithubSettings = match parse_body(&body) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    let action = "updates.github";
    let detail = json!({"settings": s});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = app.shared.releases.set(s);
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(st) => axum::Json(st).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn settings(State(app): State<AppState>) -> ApiResult<protocol::UpdateSettings> {
    ok(app.shared.updates.settings())
}

/// "Local control of updates" (admins): whether a person at a PC may start updates from its
/// Launcher. Updates queued here in Vesper Site Manager ▸ Devices run either way.
async fn set_settings(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let s: protocol::UpdateSettings = match parse_body(&body) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    let action = "updates.settings";
    let detail = json!({"settings": s});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = app.shared.updates.set_settings(s);
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn check_github(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> Response {
    let detail = json!({});
    if let Err(e) = admin(&app, &access, peer, "updates.github.check", &detail).await {
        return e.into_response();
    }
    match app.shared.releases.check_now() {
        Ok(st) => (StatusCode::ACCEPTED, axum::Json(st)).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

/// The catalogue; with `?machine=`, what that machine's Launcher can add (its platform and
/// roles; not what it has).
async fn catalogue(
    State(app): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> ApiResult<protocol::Catalogue> {
    let mut products = app.shared.releases.catalogue(&app.shared.updates.list());
    if let Some(m) = q.get("machine") {
        let e = app
            .shared
            .updates
            .launchers()
            .into_iter()
            .find(|e| &e.report.machine_id == m)
            .ok_or_else(|| {
                err(
                    ErrorCode::NotFound,
                    "no Launcher with that machine ID has reported",
                )
            })?;
        let have: Vec<String> = e
            .report
            .products
            .iter()
            .filter(|p| p.version.is_some())
            .map(|p| p.product.clone())
            .collect();
        // The entries of the machine's platform: their versions are that platform's.
        products =
            vesper_launcher::github::offered(&products, &e.report.platform, &e.report.roles, &have);
    } else {
        products = vesper_releases::github::combine(&products);
    }
    ok(protocol::Catalogue { products })
}

async fn list(State(app): State<AppState>) -> ApiResult<Vec<protocol::UpdatePackage>> {
    ok(app.shared.updates.list())
}

async fn upload(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    headers: HeaderMap,
    req: Request,
) -> Response {
    let name = query_param(req.uri().query(), "file")
        .map(|s| s.to_string())
        .unwrap_or_default();
    let action = "updates.upload";
    let detail = json!({"file": name});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let Some(sig) = headers
        .get(vesper_launcher::api::SIGNATURE_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            base64::engine::general_purpose::STANDARD
                .decode(v.trim())
                .ok()
        })
        .and_then(|b| String::from_utf8(b).ok())
    else {
        return err(
            ErrorCode::BadRequest,
            "the package's signature (its .minisig file, base64) is missing from X-Vesper-Signature",
        )
        .into_response();
    };
    let r = receive(&app, req.into_body()).await;
    let r = match r {
        Ok((tmp, digests)) => {
            let updates = app.shared.clone();
            let (tmp2, name2) = (tmp.clone(), name.clone());
            let r = tokio::task::spawn_blocking(move || {
                updates.updates.add(&tmp2, &digests, &name2, &sig)
            })
            .await
            .unwrap_or_else(|e| Err(protocol::ApiError::new(ErrorCode::Internal, e.to_string())));
            let _ = std::fs::remove_file(&tmp);
            r.map_err(Error)
        }
        Err(e) => Err(e),
    };
    let detail = match &r {
        Ok(p) => {
            json!({"file": name, "product": p.product, "version": p.version, "platform": p.platform})
        }
        Err(_) => detail,
    };
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.0.message.clone()),
    )
    .await;
    match r {
        Ok(p) => (StatusCode::CREATED, axum::Json(p)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Streams the body to a staging file, hashing it on the way.
async fn receive(
    app: &AppState,
    body: Body,
) -> Result<(std::path::PathBuf, vesper_launcher::sign::Digests), Error> {
    use tokio::io::AsyncWriteExt;
    let internal = |e: std::io::Error| err(ErrorCode::Internal, e.to_string());
    let dir = app.shared.updates.staging().map_err(internal)?;
    let tmp = dir.join(uuid::Uuid::new_v4().to_string());
    let mut f = tokio::fs::File::create(&tmp).await.map_err(internal)?;
    let mut h = vesper_launcher::sign::Hasher::new();
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    let r: Result<(), Error> = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| err(ErrorCode::BadRequest, e.to_string()))?;
            size += chunk.len() as u64;
            if size > MAX_PACKAGE {
                return Err(err(
                    ErrorCode::BadRequest,
                    "the package is larger than 4 GiB",
                ));
            }
            h.update(&chunk);
            f.write_all(&chunk).await.map_err(internal)?;
        }
        f.flush().await.map_err(internal)?;
        Ok(())
    }
    .await;
    if let Err(e) = r {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    if size == 0 {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(err(ErrorCode::BadRequest, "the package is empty"));
    }
    Ok((tmp, h.finish()))
}

async fn file(State(app): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    let Some((p, path, _)) = app.shared.updates.get(&id) else {
        return err(ErrorCode::NotFound, "no such package").into_response();
    };
    match tower_http::services::ServeFile::new(path)
        .oneshot(req)
        .await
    {
        Ok(mut r) => {
            if let Ok(v) = HeaderValue::from_str(&format!(
                "attachment; filename=\"{}\"",
                p.file_name.replace('"', "")
            )) {
                r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            r.map(Body::new)
        }
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn signature(State(app): State<AppState>, Path(id): Path<String>) -> Response {
    let Some((_, _, sig)) = app.shared.updates.get(&id) else {
        return err(ErrorCode::NotFound, "no such package").into_response();
    };
    match tokio::fs::read_to_string(sig).await {
        Ok(t) => ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], t).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn remove(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let action = "updates.delete";
    let detail = json!({"package": id});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let shared = app.shared.clone();
    let id2 = id.clone();
    let found = tokio::task::spawn_blocking(move || shared.updates.delete(&id2))
        .await
        .unwrap_or(false);
    let e = (!found).then(|| "no such package".to_string());
    audit(&app, &actor, action, detail, e.clone()).await;
    match e {
        None => StatusCode::NO_CONTENT.into_response(),
        Some(m) => err(ErrorCode::NotFound, m).into_response(),
    }
}

/// A Launcher's report, and the actions queued for it (given out once). A report takes the
/// machine's queued update or rollback and sets what Vesper Site Manager ▸ Devices shows and offers for it,
/// so it is taken only with **that machine's own Launcher key** (made as the Launcher joined
/// the site, bound to its machine ID: [`crate::site::launchers`]), from the server machine
/// itself, or with a key that may administer the site. A Launcher key of another machine is
/// refused, as is any other client's key. A refusal isn't audited: a Launcher reports every
/// 30 seconds.
async fn report(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    launcher: LauncherCaller,
    Path(machine): Path<String>,
    body: Bytes,
) -> ApiResult<LauncherActions> {
    match launcher {
        Some(axum::Extension(k)) => {
            if k.machine_id != machine {
                tracing::warn!(key = %k.key_id, bound = %k.machine_id, %machine, "a Launcher key reported as another machine: refused");
                return Err(err(
                    ErrorCode::Forbidden,
                    "this Launcher key belongs to another machine: a Launcher reports only as its own machine",
                ));
            }
        }
        None => {
            let actor = app.shared.site.actor(&access, peer.ip());
            let site = app.shared.site.clone();
            tokio::task::spawn_blocking(move || {
                site.require(&actor, idn_site_manager::users::Role::Admin)
            })
            .await
            .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| {
                err(
                    ErrorCode::Forbidden,
                    format!(
                        "a Launcher reports with its machine's own Launcher key (join the site in the Launcher), from the server machine, or with a key that may administer the site ({})",
                        e.message
                    ),
                )
            })?;
        }
    }
    let r: LauncherReport = parse_body(&body)?;
    if r.machine_id != machine {
        return Err(err(
            ErrorCode::BadRequest,
            "the report's machineId isn't the one in the path",
        ));
    }
    app.shared.mosaic.note_launcher_report(&r, Some(peer.ip()));
    let actions = app.shared.updates.report(r).map_err(Error)?;
    // Where the channel's packages come from: the Launcher's window says when this server
    // last looked on GitHub.
    let gh = app.shared.releases.status();
    ok(LauncherActions {
        actions,
        github: Some(protocol::ChannelGithub {
            enabled: gh.settings.enabled,
            last_check: gh.last_check,
            interval_hours: gh.settings.interval_hours,
        }),
        // The site's "Local control of updates", for the Launcher's window and its local API.
        local_control: Some(app.shared.updates.settings().local_control),
        site_name: app.shared.site.advertised_name(),
        server_addresses: crate::machine::lan_ipv4(),
    })
}

/// A join code for a display box (`docs/LAUNCHER-PLAN.md`, round 3): the machine's Launcher
/// asks with its own Launcher key, gets a code the site's server makes, and hands it to the
/// box's IDN Node (`vesper-mosaic-display join CODE`: the box hosts its Node, and IDN's
/// `idn-node join` refuses a hosted Node), so the volunteer setting the box up types the server's pairing code
/// once (to join the Launcher) and nothing else. Only that machine's Launcher key: another
/// machine's is `403`, and a client's key or an admin gets `403` too (admins make codes in
/// Vesper Site Manager ▸ Devices).
async fn join_code(
    State(app): State<AppState>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    launcher: LauncherCaller,
    Path(machine): Path<String>,
) -> ApiResult<protocol::LauncherJoinCode> {
    let Some(axum::Extension(k)) = launcher else {
        return Err(err(
            ErrorCode::Forbidden,
            "only a machine's own Vesper Launcher asks for its join code; make a code in Vesper Site Manager ▸ Devices",
        ));
    };
    if k.machine_id != machine {
        tracing::warn!(key = %k.key_id, bound = %k.machine_id, %machine, "a Launcher key asked for another machine's join code: refused");
        return Err(err(
            ErrorCode::Forbidden,
            "this Launcher key belongs to another machine",
        ));
    }
    let name = app
        .shared
        .updates
        .launchers()
        .into_iter()
        .find(|e| e.report.machine_id == machine)
        .map(|e| e.report.machine_name)
        .unwrap_or_else(|| format!("machine {machine}"));
    let client = format!("{}{name}", crate::site::launchers::LAUNCHER_KEY_PREFIX);
    let site = app.shared.site.clone();
    let code = tokio::task::spawn_blocking(move || site.launcher_join_code(&k, &client, peer.ip()))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
        .map_err(Error)?;
    ok(code)
}

/// `POST /api/v1/updates/launchers/{machineId}/app-key/{app}`: the PC's key for `app`, made
/// or re-issued with the machine's own Launcher key (the Launcher holds it until the app is
/// installed, and hands it over on the PC).
async fn app_key(
    State(app): State<AppState>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    launcher: LauncherCaller,
    Path((machine, which)): Path<(String, String)>,
) -> Result<Response, Error> {
    let Some(pc_app) = protocol::PcApp::parse(&which) else {
        return Err(err(
            ErrorCode::NotFound,
            format!("no app {which:?} holds a PC key (oriel, site-manager, transept, cantor)"),
        ));
    };
    let Some(axum::Extension(k)) = launcher else {
        return Err(err(
            ErrorCode::Forbidden,
            "only a machine's own Vesper Launcher asks for its PC's app keys",
        ));
    };
    if k.machine_id != machine {
        tracing::warn!(key = %k.key_id, bound = %k.machine_id, %machine, app = %pc_app, "a Launcher key asked for another machine's app key: refused");
        return Err(err(
            ErrorCode::Forbidden,
            "this Launcher key belongs to another machine",
        ));
    }
    let site = app.shared.site.clone();
    let key = tokio::task::spawn_blocking(move || {
        let client = site
            .pc_name(&k.machine_id)
            .map(|n| format!("{}{n}", crate::site::launchers::LAUNCHER_KEY_PREFIX))
            .unwrap_or_else(|| format!("machine {}", k.machine_id));
        site.reissue_app_key(&k, pc_app, &client, peer.ip())
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
    .map_err(Error)?;
    Ok((StatusCode::CREATED, axum::Json(key)).into_response())
}

/// `GET /updates/launchers/{machineId}/pictures` (that machine's Launcher key only): the
/// pictures this server sends on the network now, for the machine's Vesper Camera.
async fn pictures(
    State(app): State<AppState>,
    launcher: LauncherCaller,
    Path(machine): Path<String>,
) -> ApiResult<protocol::CameraPictures> {
    let Some(axum::Extension(k)) = launcher else {
        return Err(err(
            ErrorCode::Forbidden,
            "only a machine's own Vesper Launcher asks for its camera's pictures",
        ));
    };
    if k.machine_id != machine {
        return Err(err(
            ErrorCode::Forbidden,
            "this Launcher key belongs to another machine",
        ));
    }
    let snap = app.show.snapshot();
    let sh = app.shared.clone();
    let list = tokio::task::spawn_blocking(move || {
        let d = sh.data();
        let t = sh.switcher.transept_status();
        camera_pictures(&d.outputs, &d.screens, &snap.state.screens, &t, &|name| {
            output::idn::full_name(name).ok()
        })
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(protocol::CameraPictures { pictures: list })
}

/// The pictures sent on the network for everyone: the screens' IDN outputs that run (not the
/// key half of a Fill/Key pair, nor one for a group of receivers only), then Transept's program
/// and vertical version. `full` is a source's full name.
fn camera_pictures(
    bindings: &[model::OutputBinding],
    screens: &[model::Screen],
    running: &[protocol::ScreenState],
    transept: &protocol::TranseptStatus,
    full: &dyn Fn(&str) -> Option<String>,
) -> Vec<protocol::CameraPicture> {
    let sends = |b: &model::OutputBinding| {
        let runs = (running.iter().flat_map(|s| &s.outputs))
            .any(|o| o.binding == Some(b.id) && o.status == protocol::OutputStatus::Ok);
        let model::OutputTransport::Idn {
            source_name,
            groups,
        } = &b.transport
        else {
            return None;
        };
        let public = groups.is_empty() || groups.iter().any(|g| g.eq_ignore_ascii_case("public"));
        (b.enabled && runs && public && b.target != model::OutputTarget::Key)
            .then(|| full(source_name))
            .flatten()
    };
    let sent: Vec<_> = bindings
        .iter()
        .filter_map(|b| Some((b, sends(b)?)))
        .collect();
    let mut list: Vec<_> = sent
        .iter()
        .map(|(b, source)| {
            let screen = screens.iter().find(|s| s.id == b.screen);
            let screen = screen.map_or("", |s| s.name.trim());
            let alone = sent.iter().filter(|(o, _)| o.screen == b.screen).count() == 1;
            let own = b.name.trim();
            let name = match (screen, own) {
                ("", "") => source.clone(),
                ("", own) => own.to_owned(),
                (screen, own) if alone || own.is_empty() || own == screen => screen.to_owned(),
                (screen, own) => format!("{screen}: {own}"),
            };
            protocol::CameraPicture {
                id: b.id.0.to_string(),
                name,
                source: source.clone(),
            }
        })
        .collect();
    let mixes = [
        (transept.program_published)
            .then_some(transept.program_name.as_deref())
            .flatten()
            .map(|n| ("transept", "Transept", n)),
        (transept.running && transept.vertical.running).then_some((
            "transeptVertical",
            "Transept, vertical",
            crate::switcher::transept::VERTICAL_NAME,
        )),
    ];
    for (id, name, source) in mixes.into_iter().flatten() {
        if let Some(source) = full(source) {
            list.push(protocol::CameraPicture {
                id: id.into(),
                name: name.into(),
                source,
            });
        }
    }
    list
}

/// `DELETE /updates/launchers/{machineId}` (that machine's Launcher key only): the machine
/// leaves the site (`vesper-launcher leave`): its PC row goes as an admin's Remove takes it,
/// every key revoked, the Launcher key that asked too.
async fn leave(
    State(app): State<AppState>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    launcher: LauncherCaller,
    Path(machine): Path<String>,
) -> Result<StatusCode, Error> {
    let Some(axum::Extension(k)) = launcher else {
        return Err(err(
            ErrorCode::Forbidden,
            "only a machine's own Vesper Launcher takes it out of the site (admins remove a PC in Vesper Site Manager ▸ Devices)",
        ));
    };
    if k.machine_id != machine {
        tracing::warn!(key = %k.key_id, bound = %k.machine_id, %machine, "a Launcher key asked to take another machine out of the site: refused");
        return Err(err(
            ErrorCode::Forbidden,
            "this Launcher key belongs to another machine",
        ));
    }
    let site = app.shared.site.clone();
    tokio::task::spawn_blocking(move || {
        let client = site
            .pc_name(&k.machine_id)
            .map(|n| format!("{}{n}", crate::site::launchers::LAUNCHER_KEY_PREFIX))
            .unwrap_or_else(|| format!("machine {}", k.machine_id));
        site.launcher_leave(&k, &client, peer.ip())
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
    .map_err(Error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn launchers(State(app): State<AppState>) -> ApiResult<Vec<protocol::LauncherEntry>> {
    ok(app.shared.updates.launchers())
}

async fn queue(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(machine): Path<String>,
    body: Bytes,
) -> Response {
    let a: LauncherAction = match parse_body(&body) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let action = "updates.queue";
    let detail = json!({"machine": machine, "action": a});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = if let LauncherAction::Install { product, version } = &a {
        install_source(&app, &machine, product, version).and_then(|(version, hold)| {
            let a = LauncherAction::Install {
                product: product.clone(),
                version,
            };
            let e = app.shared.updates.queue(&machine, a)?;
            if hold {
                // Given out once the package is in the channel (or after the hold).
                app.shared
                    .updates
                    .hold_install(&machine, product, crate::updates::INSTALL_HOLD);
            }
            Ok(e)
        })
    } else {
        app.shared.updates.queue(&machine, a.clone())
    };
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(e) => (StatusCode::ACCEPTED, axum::Json(e)).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

/// "Add app": the machine must be able to run `product`, and the channel or GitHub must have
/// `version` for its platform. When only GitHub has it, the server brings it into the channel
/// at its next check (at once), and the install is held back until it is there
/// ([`crate::updates::INSTALL_HOLD`] at most; then the Launcher tries GitHub itself). The
/// version to queue: the channel package's own spelling when it has it (`0.3.8~beta23` for a
/// tag's `0.3.8-beta23`, [`same_version`]), and whether to hold the install.
fn install_source(
    app: &AppState,
    machine: &str,
    product: &str,
    version: &str,
) -> Result<(String, bool), protocol::ApiError> {
    let e = app
        .shared
        .updates
        .launchers()
        .into_iter()
        .find(|e| e.report.machine_id == machine)
        .ok_or_else(|| {
            protocol::ApiError::new(
                ErrorCode::NotFound,
                "no Launcher with that machine ID has reported",
            )
        })?;
    if vesper_releases::github::retired(product) {
        return Err(protocol::ApiError::new(
            ErrorCode::Conflict,
            format!(
                "{} is retired: no machine installs it any more",
                vesper_releases::github::product_name(product)
            ),
        ));
    }
    let platform = e.report.platform.clone();
    let packages = app.shared.updates.list();
    let in_channel = packages
        .iter()
        .find(|p| {
            p.product == product && same_version(&p.version, version) && p.platform == platform
        })
        .map(|p| p.version.clone());
    let cat = app.shared.releases.catalogue(&packages);
    let offered = vesper_launcher::github::offered(&cat, &platform, &e.report.roles, &[]);
    if !offered.iter().any(|c| c.product == product) {
        return Err(protocol::ApiError::new(
            ErrorCode::Conflict,
            format!(
                "{} can't run {product} ({platform}, or its role), or no release has it",
                e.report.machine_name
            ),
        ));
    }
    if let Some(v) = in_channel {
        return Ok((v, false));
    }
    // GitHub's own versions for this platform (not the channel's, nor another platform's).
    let on_github = app
        .shared
        .releases
        .catalogue(&[])
        .iter()
        .filter(|g| g.product == product && g.platforms.contains(&platform))
        .flat_map(|g| [&g.stable, &g.beta])
        .flatten()
        .any(|v| same_version(v, version));
    if !on_github {
        return Err(protocol::ApiError::new(
            ErrorCode::Conflict,
            format!("neither the channel nor GitHub has {product} {version} for {platform}"),
        ));
    }
    let coming = app.shared.releases.want(product, &platform);
    Ok((version.to_string(), coming))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str) -> model::Screen {
        serde_json::from_value(json!({"id": model::ScreenId::new(), "name": name})).unwrap()
    }

    fn output(s: &model::Screen, name: &str, transport: serde_json::Value) -> model::OutputBinding {
        serde_json::from_value(json!({
            "id": model::OutputId::new(), "screen": s.id, "name": name, "transport": transport,
        }))
        .unwrap()
    }

    fn running(b: &model::OutputBinding, status: &str) -> protocol::ScreenState {
        serde_json::from_value(json!({
            "id": b.screen, "name": "", "role": "audience", "enabled": true,
            "width": 1920, "height": 1080, "frameRate": {"num": 30, "den": 1},
            "measuredFps": 30.0, "lastRenderMs": null, "testPattern": null,
            "outputs": [{
                "name": "", "kind": "idn", "origin": "binding", "binding": b.id,
                "width": 1920, "height": 1080, "frameRate": {"num": 30, "den": 1},
                "delayFrames": 0, "status": status, "detail": null, "framesSent": 1,
                "framesDropped": 0, "errors": 0, "embedAudio": false, "audioDb": 0.0,
                "audioMuted": false,
            }],
        }))
        .unwrap()
    }

    #[test]
    fn the_cameras_pictures_are_what_is_sent_by_the_names_people_know() {
        let idn = |name: &str| json!({"type": "idn", "sourceName": name});
        let (main, stage) = (screen("Main screen"), screen("Stage"));
        let mut outputs = vec![
            output(&main, "Program", idn("Main")),
            output(&stage, "Left", idn("Stage L")),
            output(&stage, "Right", idn("Stage R")),
            // Not for a camera: not sent now, for some receivers only, not over IDN, a key.
            output(&main, "Broken", idn("Broken")),
            output(
                &main,
                "Lobby only",
                json!({"type": "idn", "sourceName": "Lobby", "groups": ["lobby"]}),
            ),
            output(&main, "TV", json!({"type": "omt", "name": "TV"})),
            output(&main, "Key", idn("Key")),
        ];
        outputs[6].target = model::OutputTarget::Key;
        let states: Vec<_> = outputs
            .iter()
            .map(|b| running(b, if b.name == "Broken" { "error" } else { "ok" }))
            .collect();
        let full = |n: &str| Some(format!("BOX ({n})"));
        let screens = [main, stage];
        let mut transept = protocol::TranseptStatus::default();
        let list = camera_pictures(&outputs, &screens, &states, &transept, &full);
        let seen: Vec<_> = list
            .iter()
            .map(|p| (p.name.as_str(), p.source.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("Main screen", "BOX (Main)"),
                ("Stage: Left", "BOX (Stage L)"),
                ("Stage: Right", "BOX (Stage R)"),
            ]
        );
        assert_eq!(list[0].id, outputs[0].id.0.to_string());

        // Transept's program once it is announced.
        transept.program_name = Some("Transept".into());
        assert!(camera_pictures(&[], &[], &[], &transept, &full).is_empty());
        (transept.running, transept.program_published) = (true, true);
        let list = camera_pictures(&[], &[], &[], &transept, &full);
        assert_eq!(list.len(), 1);
        assert_eq!(
            (&*list[0].id, &*list[0].source),
            ("transept", "BOX (Transept)")
        );
    }
}
