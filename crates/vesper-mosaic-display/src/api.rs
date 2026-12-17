//! The box's API (`protocol::mosaic_box`; plan §6): HTTPS on the network with the site LAN
//! certificate, every call with a site token for `app:vesper-mosaic-display` pinned to this
//! box ([`Tokens`]); plain HTTP on loopback for the Launcher's health check, read-only.
//!
//! This version answers `GET box`, `GET state`, `GET thumbnail`, `GET diagnostics`,
//! `GET sound/devices`, `POST feed`, `POST settings`, `POST identify`, `POST test_pattern`,
//! `POST power` ([`crate::power`]), `POST link` (the site's server enrols the box's IDN Node on
//! the site's link, `docs/REMOTE-ACCESS-PLAN.md` L3b: `202` at once, the join in the
//! background) and `GET link` (the link, and why the last join failed), `GET media`, `PUT` / `DELETE media/{name}`, the screens'
//! fallback slideshows (`GET`/`POST slideshow`, `PUT slideshow/stills/{sha256}`: [`crate::slideshow`]),
//! and on loopback alone `POST join` / `GET join` (the site's join code for the Node the service
//! hosts, [`local_only`]). The loopback port reads (`GET media`, `GET slideshow` too) but
//! changes nothing else.

use crate::screens::not_yet;
use axum::Router;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use protocol::mosaic_box::{
    BoxFeed, BoxIdentify, BoxInfo, BoxLink, BoxLinkState, BoxMediaList, BoxPower, BoxSettings,
    BoxSlideshow, BoxSlideshows, BoxState, BoxTestPattern, BoxTv, ThumbnailQuery,
};
use protocol::{ApiError, ErrorCode};
use std::sync::Arc;

/// A thumbnail's width when the query names none.
pub const DEFAULT_THUMBNAIL_WIDTH: u32 = 320;
/// The widest thumbnail.
pub const MAX_THUMBNAIL_WIDTH: u32 = 1920;

/// What the API asks of the box (the real one: [`crate::App`]; a fake in tests).
pub trait Backend: Send + Sync + 'static {
    /// `GET box`.
    fn info(&self) -> BoxInfo;
    /// `GET state`.
    fn state(&self) -> BoxState;
    /// `POST feed`.
    fn set_feed(&self, f: &BoxFeed) -> Result<(), ApiError>;
    /// `POST settings`.
    fn set_settings(&self, s: &BoxSettings) -> Result<(), ApiError>;
    /// `GET thumbnail`: a JPEG.
    fn thumbnail(&self, screen: u32, width: u32) -> Result<Vec<u8>, ApiError>;
    /// `POST identify`: the identify label over the screen's picture for a while.
    fn identify(&self, _i: &BoxIdentify) -> Result<(), ApiError> {
        Err(not_yet("identify"))
    }
    /// `POST test_pattern`: a test pattern up or down.
    fn test_pattern(&self, _t: &BoxTestPattern) -> Result<(), ApiError> {
        Err(not_yet("test patterns"))
    }
    /// `GET media`.
    fn media(&self) -> Result<BoxMediaList, ApiError> {
        Err(not_yet("media on the box"))
    }
    /// `PUT media/{name}` (blocking: written to disk).
    fn put_media(&self, _name: &str, _bytes: &[u8]) -> Result<(), ApiError> {
        Err(not_yet("media on the box"))
    }
    /// `DELETE media/{name}`.
    fn delete_media(&self, _name: &str) -> Result<(), ApiError> {
        Err(not_yet("media on the box"))
    }
    /// `GET diagnostics` (loopback, and the network with a site token): the box's section
    /// and IDN's network checks ([`crate::diag`]).
    fn diagnostics(&self) -> Result<protocol::DiagReport, ApiError> {
        Err(not_yet("diagnostics"))
    }
    /// `GET sound/devices` (loopback, and the network with a site token; blocking: the
    /// system lists its cards): the box's sound cards for a screen's sound.
    fn sound_devices(&self) -> Result<protocol::MosaicSoundDevices, ApiError> {
        Err(not_yet("sound on the box"))
    }
    /// `POST power` (blocking: HDMI-CEC waits for the TV).
    fn power(&self, _p: &BoxPower) -> Result<(), ApiError> {
        Err(not_yet("display power"))
    }
    /// `POST tv` (blocking: the TV takes up to a second to answer): asks a screen's TV over
    /// HDMI-CEC.
    fn tv(&self, _t: &BoxTv) -> Result<(), ApiError> {
        Err(not_yet("TV control"))
    }
    /// `GET slideshow`: the screens' fallback slideshows and the stills the box has.
    fn slideshows(&self) -> Result<BoxSlideshows, ApiError> {
        Err(not_yet("fallback slideshows"))
    }
    /// `PUT slideshow/stills/{sha256}`: a slideshow still (a PNG).
    fn put_still(&self, _sha256: &str, _png: &[u8]) -> Result<(), ApiError> {
        Err(not_yet("fallback slideshows"))
    }
    /// `POST slideshow`: a screen's fallback slideshow (no items: none).
    fn set_slideshow(&self, _show: &BoxSlideshow) -> Result<(), ApiError> {
        Err(not_yet("fallback slideshows"))
    }
    /// `POST link` (the network, with a site token): the box's IDN Node joins the site's link
    /// with the token the site's server minted for it, in the background (one join at a time:
    /// a token that comes while one runs isn't used). The link now, at once (`joining`).
    fn link(&self, _req: &BoxLink) -> Result<BoxLinkState, ApiError> {
        Err(not_yet("the site's link"))
    }
    /// `GET link` (the network, with a site token): the box's link now, and why the last join
    /// failed (blocking: reads the Node's link).
    fn link_state(&self) -> Result<BoxLinkState, ApiError> {
        Err(not_yet("the site's link"))
    }
    /// `POST join` (loopback): hands the code to the site (blocking: a site search may take
    /// a few seconds). The membership just after.
    fn join(&self, _req: &JoinRequest) -> Result<JoinState, ApiError> {
        Err(not_yet("joining through this box's service"))
    }
    /// `GET join` (loopback): the membership now.
    fn join_state(&self) -> Result<JoinState, ApiError> {
        Err(not_yet("joining through this box's service"))
    }
}

/// `POST join`'s body (loopback only): the site's join code for this machine, and the
/// site's server (its host alone, as `--site`; none: the box's, else the one site found).
/// Never logged.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinRequest {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

impl std::fmt::Debug for JoinRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinRequest")
            .field("code", &"******")
            .field("site", &self.site)
            .finish()
    }
}

/// `GET join` / `POST join`'s answer: the box's site membership (the hosted Node's
/// `site_status`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinState {
    /// `none`, `pending`, `code_needed`, `code_accepted`, `enrolled`, `wrong_code`,
    /// `code_expired`, `denied`, `error`, …
    pub state: String,
    /// The tries a typed code has left (`wrong_code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_left: Option<u32>,
    /// The site's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Why, for `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// `POST join` only: a site the box remembers was switched back to and took the box (its
    /// name), the code not sent ([`crate::node::Started::switched_to`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_to: Option<String>,
}

impl From<vesper_idn_host::SiteStatus> for JoinState {
    fn from(s: vesper_idn_host::SiteStatus) -> Self {
        JoinState {
            state: s.state,
            code_left: s.code_left,
            server: s.server,
            error: s.error,
            switched_to: None,
        }
    }
}

impl From<JoinState> for vesper_idn_host::SiteStatus {
    fn from(s: JoinState) -> Self {
        vesper_idn_host::SiteStatus {
            state: s.state,
            code_left: s.code_left,
            server: s.server,
            error: s.error,
            ..Default::default()
        }
    }
}

/// The header carrying the loopback join's secret ([`local_only`]).
pub const SECRET_HEADER: &str = "x-vesper-box-secret";

/// Whether a request is from this machine's root or the service's user: addressed to a
/// loopback name (not a name a web page could point at this port), without a browser's
/// `Origin` (a page in a browser on the box can't hand the box a code), and carrying the
/// service's `secret` in [`SECRET_HEADER`] (the file [`crate::state::LOOPBACK_SECRET_FILE`],
/// which only they can read: other local users can't join the box to a site of theirs). The
/// loopback listener itself is bound to 127.0.0.1.
pub fn local_only(headers: &HeaderMap, secret: &str) -> Result<(), Failure> {
    let refused = || {
        Failure(ApiError::new(
            ErrorCode::Forbidden,
            "only this machine's root or the box service's user may join it to a site \
             (vesper-mosaic-display join CODE, run as one of them)",
        ))
    };
    if headers.contains_key(header::ORIGIN) {
        return Err(refused());
    }
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .ok_or_else(refused)?;
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    if !matches!(name, "127.0.0.1" | "localhost" | "::1") {
        return Err(refused());
    }
    let given = headers
        .get(SECRET_HEADER)
        .map(|v| v.as_bytes())
        .unwrap_or_default();
    if secret.is_empty() || !same_bytes(given, secret.as_bytes()) {
        return Err(refused());
    }
    Ok(())
}

/// `a == b` in a time that doesn't depend on where they differ.
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

async fn require_local(State(secret): State<Arc<str>>, req: Request, next: Next) -> Response {
    if let Err(f) = local_only(req.headers(), &secret) {
        return f.into_response();
    }
    next.run(req).await
}

/// Checks the site tokens of calls from the network.
pub trait Tokens: Send + Sync + 'static {
    /// `Ok` for a token this box takes, else the sentence why not (answered with 401).
    fn check(&self, token: &str) -> Result<(), String>;
}

/// An [`ApiError`] as an HTTP answer.
pub struct Failure(pub ApiError);

impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        Failure(e)
    }
}

/// The HTTP status of an error code.
pub fn status_of(code: ErrorCode) -> StatusCode {
    match code {
        ErrorCode::BadRequest => StatusCode::BAD_REQUEST,
        ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
        ErrorCode::Forbidden => StatusCode::FORBIDDEN,
        ErrorCode::NotFound => StatusCode::NOT_FOUND,
        ErrorCode::Conflict => StatusCode::CONFLICT,
        ErrorCode::NotImplemented => StatusCode::NOT_IMPLEMENTED,
        ErrorCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        ErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (status_of(self.0.code), axum::Json(self.0)).into_response()
    }
}

type Shared = Arc<dyn Backend>;

async fn get_box(State(b): State<Shared>) -> axum::Json<BoxInfo> {
    axum::Json(b.info())
}

async fn get_state(State(b): State<Shared>) -> axum::Json<BoxState> {
    axum::Json(b.state())
}

fn bad_body(e: JsonRejection) -> Failure {
    Failure(ApiError::new(ErrorCode::BadRequest, e.body_text()))
}

async fn post_feed(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxFeed>, JsonRejection>,
) -> Result<axum::Json<BoxState>, Failure> {
    let axum::Json(f) = body.map_err(bad_body)?;
    b.set_feed(&f)?;
    Ok(axum::Json(b.state()))
}

async fn post_settings(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxSettings>, JsonRejection>,
) -> Result<axum::Json<BoxState>, Failure> {
    let axum::Json(s) = body.map_err(bad_body)?;
    b.set_settings(&s)?;
    Ok(axum::Json(b.state()))
}

/// `202` at once: the join runs in the background (it may wait up to half a minute for the
/// site's answer, longer than the site's server waits for this one).
async fn post_link(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxLink>, JsonRejection>,
) -> Result<(StatusCode, axum::Json<BoxLinkState>), Failure> {
    let axum::Json(req) = body.map_err(bad_body)?;
    let st = tokio::task::spawn_blocking(move || b.link(&req))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok((StatusCode::ACCEPTED, axum::Json(st)))
}

async fn get_link(State(b): State<Shared>) -> Result<axum::Json<BoxLinkState>, Failure> {
    let st = tokio::task::spawn_blocking(move || b.link_state())
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(st))
}

async fn post_power(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxPower>, JsonRejection>,
) -> Result<axum::Json<BoxState>, Failure> {
    let axum::Json(p) = body.map_err(bad_body)?;
    let st = tokio::task::spawn_blocking(move || b.power(&p).map(|()| b.state()))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(st))
}

async fn post_tv(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxTv>, JsonRejection>,
) -> Result<axum::Json<serde_json::Value>, Failure> {
    let axum::Json(t) = body.map_err(bad_body)?;
    let screen = t.screen;
    tokio::task::spawn_blocking(move || b.tv(&t))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(
        serde_json::json!({"screen": screen, "asked": true}),
    ))
}

async fn get_thumbnail(
    State(b): State<Shared>,
    q: Result<Query<ThumbnailQuery>, QueryRejection>,
) -> Result<Response, Failure> {
    let Query(q) = q.map_err(|e| Failure(ApiError::new(ErrorCode::BadRequest, e.body_text())))?;
    let width = q
        .width
        .unwrap_or(DEFAULT_THUMBNAIL_WIDTH)
        .clamp(16, MAX_THUMBNAIL_WIDTH);
    let jpeg = tokio::task::spawn_blocking(move || b.thumbnail(q.screen, width))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        jpeg,
    )
        .into_response())
}

async fn post_identify(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxIdentify>, JsonRejection>,
) -> Result<axum::Json<BoxState>, Failure> {
    let axum::Json(i) = body.map_err(bad_body)?;
    b.identify(&i)?;
    Ok(axum::Json(b.state()))
}

async fn post_test_pattern(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxTestPattern>, JsonRejection>,
) -> Result<axum::Json<BoxState>, Failure> {
    let axum::Json(t) = body.map_err(bad_body)?;
    b.test_pattern(&t)?;
    Ok(axum::Json(b.state()))
}

async fn get_media(State(b): State<Shared>) -> Result<axum::Json<BoxMediaList>, Failure> {
    let list = tokio::task::spawn_blocking(move || b.media())
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(list))
}

async fn put_media(
    State(b): State<Shared>,
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Result<StatusCode, Failure> {
    tokio::task::spawn_blocking(move || b.put_media(&name, &body))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_media(
    State(b): State<Shared>,
    Path(name): Path<String>,
) -> Result<StatusCode, Failure> {
    tokio::task::spawn_blocking(move || b.delete_media(&name))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_diagnostics(
    State(b): State<Shared>,
) -> Result<axum::Json<protocol::DiagReport>, Failure> {
    let r = tokio::task::spawn_blocking(move || b.diagnostics())
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(r))
}

async fn get_sound_devices(
    State(b): State<Shared>,
) -> Result<axum::Json<protocol::MosaicSoundDevices>, Failure> {
    let r = tokio::task::spawn_blocking(move || b.sound_devices())
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(r))
}

async fn get_slideshow(State(b): State<Shared>) -> Result<axum::Json<BoxSlideshows>, Failure> {
    let r = tokio::task::spawn_blocking(move || b.slideshows())
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(r))
}

async fn post_slideshow(
    State(b): State<Shared>,
    body: Result<axum::Json<BoxSlideshow>, JsonRejection>,
) -> Result<axum::Json<BoxSlideshows>, Failure> {
    let axum::Json(show) = body.map_err(bad_body)?;
    let r = tokio::task::spawn_blocking(move || {
        b.set_slideshow(&show)?;
        b.slideshows()
    })
    .await
    .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(r))
}

async fn put_still(
    State(b): State<Shared>,
    Path(sha): Path<String>,
    body: axum::body::Bytes,
) -> Result<StatusCode, Failure> {
    tokio::task::spawn_blocking(move || b.put_still(&sha, &body))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(StatusCode::NO_CONTENT)
}

async fn post_join(
    State(b): State<Shared>,
    body: Result<axum::Json<JoinRequest>, JsonRejection>,
) -> Result<axum::Json<JoinState>, Failure> {
    let axum::Json(req) = body.map_err(bad_body)?;
    let st = tokio::task::spawn_blocking(move || b.join(&req))
        .await
        .map_err(|e| Failure(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    Ok(axum::Json(st))
}

async fn get_join(State(b): State<Shared>) -> Result<axum::Json<JoinState>, Failure> {
    Ok(axum::Json(b.join_state()?))
}

async fn read_only() -> Failure {
    Failure(ApiError::new(
        ErrorCode::Forbidden,
        "the loopback port is read-only: changes come over HTTPS with a site token",
    ))
}

async fn not_found() -> Failure {
    Failure(ApiError::new(
        ErrorCode::NotFound,
        "no such call on a Vesper Mosaic Display box",
    ))
}

fn reads() -> Router<Shared> {
    Router::new()
        .route("/api/v1/box", get(get_box))
        .route("/api/v1/state", get(get_state))
        .route("/api/v1/thumbnail", get(get_thumbnail))
        .route("/api/v1/media", get(get_media))
        .route("/api/v1/diagnostics", get(get_diagnostics))
        .route("/api/v1/sound/devices", get(get_sound_devices))
        .route("/api/v1/slideshow", get(get_slideshow))
}

/// The network API: every call needs a token `tokens` takes.
pub fn network_router(backend: Shared, tokens: Arc<dyn Tokens>) -> Router {
    let r = reads()
        .route("/api/v1/feed", post(post_feed))
        .route("/api/v1/settings", post(post_settings))
        .route("/api/v1/identify", post(post_identify))
        .route("/api/v1/test_pattern", post(post_test_pattern))
        .route("/api/v1/power", post(post_power))
        .route("/api/v1/tv", post(post_tv))
        .route("/api/v1/link", post(post_link).get(get_link))
        .route(
            "/api/v1/media/{name}",
            axum::routing::put(put_media).delete(delete_media).layer(
                axum::extract::DefaultBodyLimit::max(crate::media_store::MAX_FILE + 1024),
            ),
        )
        .route("/api/v1/slideshow", post(post_slideshow))
        .route(
            "/api/v1/slideshow/stills/{sha256}",
            axum::routing::put(put_still).layer(axum::extract::DefaultBodyLimit::max(
                protocol::mosaic_box::MAX_STILL_BYTES + 1024,
            )),
        );
    r.fallback(not_found)
        .layer(middleware::from_fn_with_state(tokens, require_token))
        .with_state(backend)
}

/// The loopback API: reads without a token (the Launcher's health check), no changes but
/// the join code for the Node the service hosts (root and the service's user only, with
/// `secret`: [`local_only`]).
pub fn loopback_router(backend: Shared, secret: Arc<str>) -> Router {
    let join = Router::new()
        .route("/api/v1/join", post(post_join).get(get_join))
        .route_layer(middleware::from_fn_with_state(secret, require_local));
    let r = reads()
        .route("/api/v1/feed", any(read_only))
        .route("/api/v1/settings", any(read_only))
        .route("/api/v1/identify", any(read_only))
        .route("/api/v1/test_pattern", any(read_only))
        .route("/api/v1/power", any(read_only))
        .route("/api/v1/tv", any(read_only))
        .route("/api/v1/link", any(read_only))
        .route("/api/v1/media/{name}", any(read_only))
        .route("/api/v1/slideshow", post(read_only))
        .route("/api/v1/slideshow/stills/{sha256}", any(read_only))
        .merge(join);
    r.fallback(not_found).with_state(backend)
}

/// The bearer token of a request.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, tok) = v.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| tok.trim())
        .filter(|t| !t.is_empty())
}

async fn require_token(
    State(tokens): State<Arc<dyn Tokens>>,
    req: Request,
    next: Next,
) -> Response {
    let refused =
        |why: String| Failure(ApiError::new(ErrorCode::Unauthorized, why)).into_response();
    let Some(tok) = bearer(req.headers()) else {
        return refused("a site token is needed (Authorization: Bearer …)".into());
    };
    if let Err(why) = tokens.check(tok) {
        return refused(why);
    }
    // A connection that showed a valid token is never closed to make room for another.
    if let Some(t) = req.extensions().get::<crate::serve::Trust>() {
        t.grant();
    }
    next.run(req).await
}
