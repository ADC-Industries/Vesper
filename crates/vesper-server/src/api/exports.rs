//! Exports and printouts ([`crate::exports`]): a presentation's slides as a PDF or images, a
//! playlist's order of service as JSON or a PDF.

use super::*;
use axum::extract::Query;
use protocol::{OrderOfService, OrderOfServiceQuery, SlideExportQuery};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/presentations/{id}/export", get(presentation))
        .route("/playlists/{id}/order-of-service", get(order))
        .route("/playlists/{id}/order-of-service.pdf", get(order_pdf))
}

/// A file download: its type and `Content-Disposition` with the name (ASCII fallback and the
/// UTF-8 name, RFC 6266).
fn download(bytes: Vec<u8>, content_type: &'static str, name: &str) -> Response {
    (download_headers(content_type, name), Body::from(bytes)).into_response()
}

/// The export's file streamed from the spool folder (removed from the folder once it is open;
/// the download keeps reading it).
async fn download_spooled(f: crate::exports::ExportFile) -> Result<Response, Error> {
    use tower::ServiceExt;
    let res = tower_http::services::ServeFile::new(f.spool.path())
        .oneshot(axum::extract::Request::new(Body::empty()))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    drop(f.spool);
    if !res.status().is_success() {
        return Err(err(ErrorCode::Internal, "the export's file is gone"));
    }
    let (mut parts, body) = res.into_parts();
    parts.headers.remove(header::LAST_MODIFIED);
    parts.headers.remove(header::ACCEPT_RANGES);
    for (k, v) in download_headers(f.content_type, &f.file_name) {
        parts.headers.insert(k, v);
    }
    Ok(Response::from_parts(parts, Body::new(body)))
}

pub(crate) fn download_headers(
    content_type: &'static str,
    name: &str,
) -> [(header::HeaderName, HeaderValue); 3] {
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii() && c != '"' { c } else { '_' })
        .collect();
    let utf8: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let cd = format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{utf8}");
    [
        (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
        (
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&cd).unwrap_or(HeaderValue::from_static("attachment")),
        ),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ]
}

fn bad_query(e: impl std::fmt::Display) -> Error {
    err(ErrorCode::BadRequest, e.to_string())
}

/// `GET /presentations/{id}/export?format=pdf|png|jpeg&w=1920`.
async fn presentation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    q: Result<Query<SlideExportQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, Error> {
    let pid: PresentationId = parse_id(&id, "presentation id")?;
    let Query(q) = q.map_err(bad_query)?;
    let w = q.w.unwrap_or(protocol::DEFAULT_EXPORT_WIDTH);
    if !(protocol::MIN_EXPORT_WIDTH..=protocol::MAX_EXPORT_WIDTH).contains(&w) {
        return Err(Error(ApiError::invalid(
            "w",
            format!(
                "from {} to {} px",
                protocol::MIN_EXPORT_WIDTH,
                protocol::MAX_EXPORT_WIDTH
            ),
        )));
    }
    let f = crate::exports::presentation(&app.shared, pid, q.format, w).await?;
    download_spooled(f).await
}

fn order_of(app: &AppState, id: &str, q: &OrderOfServiceQuery) -> Result<OrderOfService, Error> {
    let id: PlaylistId = parse_id(id, "playlist id")?;
    Ok(crate::exports::order_of_service(&app.shared.data(), id, q)?)
}

/// `GET /playlists/{id}/order-of-service?lyrics=true&ccli=true&notes=true`.
async fn order(
    State(app): State<AppState>,
    Path(id): Path<String>,
    q: Result<Query<OrderOfServiceQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<OrderOfService> {
    let Query(q) = q.map_err(bad_query)?;
    ok(order_of(&app, &id, &q)?)
}

/// `GET /playlists/{id}/order-of-service.pdf?…&paper=letter|a4`.
async fn order_pdf(
    State(app): State<AppState>,
    Path(id): Path<String>,
    q: Result<Query<OrderOfServiceQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, Error> {
    let Query(q) = q.map_err(bad_query)?;
    let o = order_of(&app, &id, &q)?;
    let shared = app.shared.clone();
    let name = format!(
        "{} - Order of Service.pdf",
        crate::exports::file_stem(&o.title, "Playlist")
    );
    let bytes = tokio::task::spawn_blocking(move || {
        let Some(fonts) = shared.print_fonts.get() else {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "no sans-serif TrueType font on this server for the PDF's text",
            ));
        };
        crate::exports::order_pdf(&o, q.paper, &fonts)
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))??;
    Ok(download(bytes, "application/pdf", &name))
}
