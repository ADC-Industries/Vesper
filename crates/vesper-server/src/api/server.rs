//! Server info, pairing and the rolling pairing code, diagnostics (Vesper's own and IDN's
//! network checks) and fonts.

use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/server", get(server_info))
        .route("/pair", post(pair))
        .route(
            "/pair/{pairing}",
            get(pairing_status).delete(withdraw_pairing),
        )
        .route("/site/pairing-code", get(pairing_code))
        .route("/diagnostics", get(diagnostics))
        .route("/diagnostics/idn", get(idn_diagnostics))
        .route("/fonts", get(fonts))
}

async fn server_info(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    unchecked: Option<axum::Extension<super::KeyUnchecked>>,
) -> ApiResult<ServerInfo> {
    let id = app.shared.auth.identity();
    // A key shown that can't be checked now: "keep it, try again", not "pair again".
    let auth = match unchecked {
        Some(axum::Extension(super::KeyUnchecked(true))) => protocol::AuthStatus::Unchecked,
        _ => access.status(),
    };
    ok(ServerInfo {
        id: id.id.to_string(),
        name: id.name,
        version: crate::VERSION.to_string(),
        protocol_version: protocol::PROTOCOL_VERSION,
        capabilities: CAPABILITIES
            .iter()
            // `mdns` only while the server is announced (off with `--no-mdns`, or when the
            // announcement failed).
            .filter(|c| {
                **c != "mdns"
                    || app
                        .shared
                        .mdns_on
                        .load(std::sync::atomic::Ordering::Acquire)
            })
            .map(|c| c.to_string())
            .collect(),
        auth,
        site_id: app.shared.site.handle().map(|h| h.authority().site_id()),
    })
}

/// A pairing's outcome as a response: `200` with the key, or `202` waiting for approval.
fn pair_outcome(o: crate::site::pairing::PairOutcome) -> Response {
    match o {
        crate::site::pairing::PairOutcome::Paired(r) => axum::Json(r).into_response(),
        crate::site::pairing::PairOutcome::Waiting(p) => {
            (StatusCode::ACCEPTED, axum::Json(p)).into_response()
        }
    }
}

/// `POST /api/v1/pair`: the code (if any) is checked here; the site makes the PC's keys with
/// the role the code gives, or the pairing waits for a site admin's approval
/// ([`crate::site::pairing`]).
async fn pair(
    State(app): State<AppState>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Result<Response, Error> {
    let req: PairRequest = parse_body(&body)?;
    if let Some(m) = &req.launcher
        && !crate::site::launchers::valid_machine_id(m)
    {
        return Err(err(
            ErrorCode::BadRequest,
            "launcher: a machine ID is 1 to 64 letters, digits, '-', '_' or '.'",
        ));
    }
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || {
        let ip = peer.ip();
        // Without a site no key can be made: say so before the code is used up.
        sh.site.can_pair()?;
        let typed = req.code.as_deref().map(str::trim).filter(|c| !c.is_empty());
        // At a relay the site's server checks the code (the site's own, which it gave this
        // server): it is passed on, never judged here.
        let relay = sh.site.relays_pairings();
        let role = if relay {
            sh.auth.pair_attempt(ip)?;
            None
        } else {
            // A right code is used up here, at once (it pairs one client).
            match sh.auth.check_code(&sh.site, ip, typed)? {
                Some(crate::auth::CodeUse::Rolling) => Some(sh.site.rolling_role()),
                Some(crate::auth::CodeUse::Minted(r)) => Some(r),
                None => None,
            }
        };
        let ask = crate::site::pairing::PairAsk {
            name: req.client_name.clone(),
            browser: req.browser.unwrap_or(false),
            app_keys: req.app_keys.unwrap_or(true),
            launcher: req.launcher.clone(),
        };
        sh.site.pair(&ask, ip, role, typed.filter(|_| relay))
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))??;
    Ok(pair_outcome(r))
}

/// `GET /api/v1/pair/{pairingId}`: a waiting pairing's answer (the key is given once).
async fn pairing_status(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || sh.site.pairing_status(&id))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))??;
    Ok(pair_outcome(r))
}

/// `DELETE /api/v1/pair/{pairingId}`: the client takes its waiting pairing back (it cancels,
/// or types its code again): `204`; `404` for one unknown or already answered. No token: the
/// pairing's id is its secret.
async fn withdraw_pairing(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let sh = app.shared.clone();
    tokio::task::spawn_blocking(move || sh.site.withdraw_pairing(&id))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))??;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /api/v1/site/pairing-code`: the rolling code this server shows, with the role it
/// gives (the server machine and the site's admins).
async fn pairing_code(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<protocol::SitePairingCode> {
    if !access.is_local() {
        let actor = app.shared.site.actor(&access, peer.ip());
        let site = app.shared.site.clone();
        tokio::task::spawn_blocking(move || {
            site.require(&actor, idn_site_manager::users::Role::Admin)
        })
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
        .map_err(Error)?;
    }
    match app.shared.pairing_code() {
        Some(c) => ok(c),
        None => Err(err(
            ErrorCode::Unavailable,
            "the site's server hasn't given this server its pairing code yet; try again in a moment",
        )),
    }
}

async fn diagnostics(State(app): State<AppState>) -> ApiResult<protocol::DiagnosticsReport> {
    let r = crate::lock(&app.shared.diagnostics).report(&app.shared);
    ok(r)
}

/// `GET /api/v1/diagnostics/idn`: IDN's network checks on this machine (operators and
/// admins: the checks listen on the network for a few seconds; see [`crate::idn_doctor`]).
async fn idn_diagnostics(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<protocol::IdnDoctorReport> {
    let actor = app.shared.site.actor(&access, peer.ip());
    let site = app.shared.site.clone();
    tokio::task::spawn_blocking(move || {
        site.require(&actor, idn_site_manager::users::Role::Operator)
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
    .map_err(Error)?;
    ok(app.shared.idn_doctor.report().await)
}

async fn fonts(State(app): State<AppState>) -> ApiResult<protocol::FontList> {
    let (families, fallback) = crate::lock(&app.shared.fonts).clone();
    let installed = |name: &str| families.iter().any(|f| f.family.eq_ignore_ascii_case(name));
    let substitutions = app
        .shared
        .data()
        .font_substitutions
        .rules
        .iter()
        .map(|r| protocol::FontSubstitutionInfo {
            family: r.family.clone(),
            postscript_name: r.postscript_name.clone(),
            replacement_family: r.replacement_family.clone(),
            installed: installed(&r.replacement_family),
        })
        .collect();
    ok(protocol::FontList {
        families: families
            .iter()
            .map(|f| protocol::FontFamilyInfo {
                family: f.family.clone(),
                faces: f
                    .faces
                    .iter()
                    .map(|x| protocol::FontFaceInfo {
                        weight: x.weight,
                        italic: x.italic,
                        postscript_name: x.postscript_name.clone(),
                    })
                    .collect(),
            })
            .collect(),
        substitutions,
        fallback_family: fallback,
    })
}
