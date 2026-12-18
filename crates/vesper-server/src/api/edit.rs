//! Content editing: libraries, presentations, playlists, media bins, global groups.

use super::*;

/// The `X-Client-Id` header (echoed in `documentChanged`).
pub(super) fn client_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-client-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().chars().take(80).collect::<String>())
        .filter(|s| !s.is_empty())
}

pub(super) async fn content(app: &AppState, op: ContentOp, client: Option<String>) -> Response {
    respond(
        crate::codex::server::content(&app.shared, &app.show, op, client, change_by(&app.shared))
            .await,
    )
}

/// A delete's scope and contents from its query: `everywhere=true` (at every campus the
/// collection is synced with), `contents=up|trash|move` and `to=<id>` (a bin's or folder's
/// contents).
pub(super) struct DeleteQuery {
    pub everywhere: bool,
    pub contents: Option<protocol::DeleteContents>,
    pub to: Option<String>,
}

pub(super) fn delete_query(q: Option<&str>) -> Result<DeleteQuery, Error> {
    let contents = match query_param(q, "contents").filter(|s| !s.is_empty()) {
        Some(c) => Some(
            serde_json::from_value::<protocol::DeleteContents>(serde_json::json!(c)).map_err(
                |_| {
                    err(
                        ErrorCode::BadRequest,
                        format!("contents {c:?}: say up, trash or move"),
                    )
                },
            )?,
        ),
        None => None,
    };
    Ok(DeleteQuery {
        everywhere: matches!(query_param(q, "everywhere"), Some("true" | "1")),
        contents,
        to: query_param(q, "to")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    })
}

impl DeleteQuery {
    /// What happens to the contents, `to` read as `what`'s id.
    fn contents<T: From<uuid::Uuid>>(
        &self,
        what: &str,
    ) -> Result<Option<crate::content::Contents<T>>, Error> {
        let to = match &self.to {
            Some(t) => Some(parse_id::<T>(t, what)?),
            None => None,
        };
        Ok(self
            .contents
            .map(|how| crate::content::Contents { how, to }))
    }
}

/// The collection a content route acts on (a show box's forwarded request: its collection).
fn target_collection(app: &AppState) -> model::CollectionId {
    super::forwarded_collection().unwrap_or(app.shared.codex().active)
}

/// A content key ([`crate::codex::content_publish::doc_key`]).
fn key(kind: crate::codex::content_sets::EntryKind, id: uuid::Uuid) -> String {
    crate::codex::content_publish::doc_key(kind, id)
}

/// A delete with its scope ([`crate::codex::content_deletes::scoped`]): `keys` name what goes.
pub(super) async fn content_scoped(
    app: &AppState,
    op: ContentOp,
    client: Option<String>,
    keys: crate::codex::content_deletes::DeleteKeys,
    everywhere: bool,
) -> Response {
    let sh = app.shared.codex_server();
    let collection = target_collection(app);
    let by = change_by(&app.shared);
    respond(
        crate::codex::content_deletes::scoped(
            &sh,
            collection,
            keys,
            everywhere,
            crate::codex::server::content(&app.shared, &app.show, op, client, by),
        )
        .await,
    )
}

fn respond(r: Result<ContentResult, crate::config::ConfigError>) -> Response {
    match r {
        Ok(ContentResult::PresentationEdit(r)) => with_etag(StatusCode::OK, &r.revision.clone(), r),
        Ok(ContentResult::PlaylistEdit(r)) => with_etag(StatusCode::OK, &r.revision.clone(), r),
        Ok(ContentResult::MediaBinEdit(r)) => with_etag(StatusCode::OK, &r.revision.clone(), r),
        Ok(ContentResult::Revision(r, created)) => {
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            with_etag(status, &r.revision.clone(), r)
        }
        Ok(ContentResult::Deleted(d)) => axum::Json(d).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Parses `{id}` and the JSON body, then runs `make`'s op.
async fn content_with<T: serde::de::DeserializeOwned, I: From<uuid::Uuid>>(
    app: &AppState,
    id: &str,
    what: &str,
    body: &[u8],
    client: Option<String>,
    make: impl FnOnce(I, T) -> (ContentOp, Option<String>),
) -> Response {
    let parsed = parse_id::<I>(id, what).and_then(|id| Ok((id, parse_body::<T>(body)?)));
    match parsed {
        Ok((id, b)) => {
            let (op, from_body) = make(id, b);
            content(app, op, from_body.or(client)).await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn global_groups(
    State(app): State<AppState>,
) -> ApiResult<Vec<model::GlobalGroup>> {
    ok((*app.shared.data().content.global_groups).clone())
}

pub(super) async fn create_library(
    State(app): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match parse_body::<protocol::CreateLibrary>(&body) {
        Ok(b) => {
            content(
                &app,
                ContentOp::CreateLibrary(Box::new(b)),
                client_header(&headers),
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn update_library(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let m = if_match(&headers);
    content_with(
        &app,
        &id,
        "library id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::UpdateLibrary(id, b, m), None),
    )
    .await
}

/// `DELETE /libraries/{id}?everywhere=`.
pub(super) async fn delete_library(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let parsed = parse_id::<LibraryId>(&id, "library id")
        .and_then(|id| Ok((id, delete_query(q.as_deref())?)));
    match parsed {
        Ok((id, q)) => {
            let keys = crate::codex::content_deletes::DeleteKeys {
                content: vec![key(crate::codex::content_sets::EntryKind::Library, id.0)],
                bins: Vec::new(),
            };
            content_scoped(
                &app,
                ContentOp::DeleteLibrary(id, if_match(&headers)),
                client_header(&headers),
                keys,
                q.everywhere,
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn create_presentation(
    State(app): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match parse_body::<protocol::CreatePresentation>(&body) {
        Ok(b) => {
            content(
                &app,
                ContentOp::CreatePresentation(Box::new(b)),
                client_header(&headers),
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn edit_presentation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let m = if_match(&headers);
    content_with(
        &app,
        &id,
        "presentation id",
        &body,
        client_header(&headers),
        |id, b: protocol::PresentationEdit| {
            let c = b.client_id.clone();
            (ContentOp::EditPresentation(id, b, m), c)
        },
    )
    .await
}

pub(super) async fn duplicate_presentation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body = if body.is_empty() {
        Bytes::from_static(b"{}")
    } else {
        body
    };
    content_with(
        &app,
        &id,
        "presentation id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::DuplicatePresentation(id, b), None),
    )
    .await
}

pub(super) async fn move_presentation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let m = if_match(&headers);
    content_with(
        &app,
        &id,
        "presentation id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::MovePresentation(id, b, m), None),
    )
    .await
}

/// `DELETE /presentations/{id}?everywhere=`.
pub(super) async fn delete_presentation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let parsed = parse_id::<PresentationId>(&id, "presentation id")
        .and_then(|id| Ok((id, delete_query(q.as_deref())?)));
    match parsed {
        Ok((id, q)) => {
            let keys = crate::codex::content_deletes::DeleteKeys {
                content: vec![key(
                    crate::codex::content_sets::EntryKind::Presentation,
                    id.0,
                )],
                bins: Vec::new(),
            };
            content_scoped(
                &app,
                ContentOp::DeletePresentation(id, if_match(&headers)),
                client_header(&headers),
                keys,
                q.everywhere,
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn create_playlist(
    State(app): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match parse_body::<protocol::CreatePlaylistNode>(&body) {
        Ok(b) => {
            content(
                &app,
                ContentOp::CreatePlaylist(Box::new(b)),
                client_header(&headers),
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn update_playlist(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let m = if_match(&headers);
    content_with(
        &app,
        &id,
        "playlist id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::UpdatePlaylist(id, b, m), None),
    )
    .await
}

pub(super) async fn edit_playlist(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    content_with(
        &app,
        &id,
        "playlist id",
        &body,
        client_header(&headers),
        |id, b: protocol::PlaylistEdit| {
            let c = b.client_id.clone();
            (ContentOp::EditPlaylist(id, b), c)
        },
    )
    .await
}

pub(super) async fn duplicate_playlist(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body = if body.is_empty() {
        Bytes::from_static(b"{}")
    } else {
        body
    };
    content_with(
        &app,
        &id,
        "playlist id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::DuplicatePlaylist(id, b), None),
    )
    .await
}

/// `DELETE /playlists/{id}?everywhere=&contents=&to=` (a folder with playlists in it:
/// `contents` required; `move` puts them into folder `to`, or the top level without one).
pub(super) async fn delete_playlist(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let parsed = parse_id::<PlaylistId>(&id, "playlist id").and_then(|id| {
        let q = delete_query(q.as_deref())?;
        let c = q.contents::<PlaylistId>("to")?;
        Ok((id, q, c))
    });
    match parsed {
        Ok((id, q, c)) => {
            // What goes: the folder, and with `trash` what is in it.
            let mut ids = vec![id];
            if c.as_ref()
                .is_none_or(|c| c.how == protocol::DeleteContents::Trash)
                && let Some(content) = app.shared.collection_content(target_collection(&app))
            {
                let mut i = 0;
                while i < ids.len() {
                    let parent = ids[i];
                    ids.extend(
                        content
                            .playlists
                            .values()
                            .filter(|n| n.parent == Some(parent))
                            .map(|n| n.id),
                    );
                    i += 1;
                }
            }
            let keys = crate::codex::content_deletes::DeleteKeys {
                content: ids
                    .iter()
                    .map(|p| key(crate::codex::content_sets::EntryKind::Playlist, p.0))
                    .collect(),
                bins: Vec::new(),
            };
            content_scoped(
                &app,
                ContentOp::DeletePlaylist(id, c, if_match(&headers)),
                client_header(&headers),
                keys,
                q.everywhere,
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn create_media_bin(
    State(app): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match parse_body::<protocol::CreateMediaBin>(&body) {
        Ok(b) => {
            content(
                &app,
                ContentOp::CreateMediaBin(Box::new(b)),
                client_header(&headers),
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn update_media_bin(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let m = if_match(&headers);
    content_with(
        &app,
        &id,
        "media bin id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::UpdateMediaBin(id, b, m), None),
    )
    .await
}

/// `DELETE /media-bins/{id}?everywhere=&contents=&to=` (a bin with items: `contents`
/// `trash` or `move` to bin `to`).
pub(super) async fn delete_media_bin(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let parsed = parse_id::<MediaBinId>(&id, "media bin id").and_then(|id| {
        let q = delete_query(q.as_deref())?;
        let c = q.contents::<MediaBinId>("to")?;
        Ok((id, q, c))
    });
    match parsed {
        Ok((id, q, c)) => {
            let keys = crate::codex::content_deletes::DeleteKeys {
                content: Vec::new(),
                bins: vec![crate::codex::bin_sets::bin_key(id)],
            };
            content_scoped(
                &app,
                ContentOp::DeleteMediaBin(id, c, if_match(&headers)),
                client_header(&headers),
                keys,
                q.everywhere,
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

/// `POST /media-bins/folders/delete` ([`protocol::DeleteMediaBinFolder`]).
pub(super) async fn delete_media_bin_folder(
    State(app): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let b = match parse_body::<protocol::DeleteMediaBinFolder>(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    // What goes: the folder and the folders in it (their bins move up a level, or go).
    let collection = target_collection(&app);
    let audio = b.browser == model::BinBrowser::Audio;
    let mut keys = crate::codex::content_deletes::DeleteKeys::default();
    if let Some(content) = app.shared.collection_content(collection) {
        let mut folders = std::collections::BTreeSet::new();
        for bin in content.media_bins.iter().filter(|x| {
            (x.browser == model::BinBrowser::Audio) == audio && x.folder.starts_with(&b.folder)
        }) {
            for l in b.folder.len()..=bin.folder.len() {
                folders.insert(crate::codex::bin_sets::folder_key(
                    collection,
                    audio,
                    &bin.folder[..l],
                ));
            }
            if b.contents != protocol::DeleteContents::Up {
                keys.bins.push(crate::codex::bin_sets::bin_key(bin.id));
            }
        }
        keys.bins.extend(folders);
    }
    let everywhere = b.everywhere;
    content_scoped(
        &app,
        ContentOp::DeleteMediaBinFolder(Box::new(b)),
        client_header(&headers),
        keys,
        everywhere,
    )
    .await
}

/// `POST /media-bins/{id}/edits?everywhere=` ([`protocol::MediaBinEdit`]): a `removeItem`
/// in a collection synced with other campuses takes its item out of the bin's set here only,
/// or with `everywhere=true` at every campus ([`crate::codex::content_deletes::scoped`]: the
/// keys of the library items it takes out; refused when the collection isn't synced).
pub(super) async fn edit_media_bin(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
    body: Bytes,
) -> Response {
    let parsed = parse_id::<MediaBinId>(&id, "media bin id")
        .and_then(|id| Ok((id, parse_body::<protocol::MediaBinEdit>(&body)?)));
    let (id, b) = match parsed {
        Ok(x) => x,
        Err(e) => return e.into_response(),
    };
    let everywhere = matches!(query_param(q.as_deref(), "everywhere"), Some("true" | "1"));
    let client = b.client_id.clone().or(client_header(&headers));
    let removes = b
        .ops
        .iter()
        .any(|o| matches!(o, protocol::MediaBinOp::RemoveItem { .. }));
    if !removes && !everywhere {
        return content(&app, ContentOp::EditMediaBin(id, b), client).await;
    }
    let bins = app
        .shared
        .collection_content(target_collection(&app))
        .and_then(|c| {
            let bin = c.media_bins.iter().find(|x| x.id == id)?;
            Some(crate::codex::bin_sets::removed_item_keys(
                bin,
                &b.ops,
                &c.assets,
                |i| c.library.canonical(i),
            ))
        })
        .unwrap_or_default();
    let keys = crate::codex::content_deletes::DeleteKeys {
        content: Vec::new(),
        bins,
    };
    content_scoped(
        &app,
        ContentOp::EditMediaBin(id, b),
        client,
        keys,
        everywhere,
    )
    .await
}

pub(super) async fn create_global_group(
    State(app): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match parse_body::<protocol::CreateGlobalGroup>(&body) {
        Ok(b) => {
            content(
                &app,
                ContentOp::CreateGlobalGroup(Box::new(b)),
                client_header(&headers),
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

pub(super) async fn update_global_group(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let m = if_match(&headers);
    content_with(
        &app,
        &id,
        "group id",
        &body,
        client_header(&headers),
        |id, b| (ContentOp::UpdateGlobalGroup(id, b, m), None),
    )
    .await
}

pub(super) async fn delete_global_group(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    match parse_id::<model::GlobalGroupId>(&id, "group id") {
        Ok(id) => {
            content(
                &app,
                ContentOp::DeleteGlobalGroup(id, if_match(&headers)),
                client_header(&headers),
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}
