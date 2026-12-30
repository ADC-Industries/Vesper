//! Library documents: libraries, presentations, playlists, looks, clear groups, themes.

use super::edit::{
    create_global_group, create_library, create_playlist, create_presentation, delete_global_group,
    delete_library, delete_playlist, delete_presentation, duplicate_playlist,
    duplicate_presentation, edit_playlist, edit_presentation, global_groups, move_presentation,
    update_global_group, update_library, update_playlist,
};
use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/libraries", get(libraries).post(create_library))
        .route(
            "/libraries/{id}",
            axum::routing::put(update_library).delete(delete_library),
        )
        .route("/libraries/{id}/presentations", get(library_presentations))
        .route(
            "/presentations",
            get(presentations).post(create_presentation),
        )
        .route(
            "/presentations/{id}",
            get(presentation).delete(delete_presentation),
        )
        .route("/presentations/{id}/edits", post(edit_presentation))
        .route(
            "/presentations/{id}/duplicate",
            post(duplicate_presentation),
        )
        .route("/presentations/{id}/move", post(move_presentation))
        .route("/presentations/{id}/original", get(presentation_original))
        .route("/groups", get(global_groups).post(create_global_group))
        .route(
            "/groups/{id}",
            axum::routing::put(update_global_group).delete(delete_global_group),
        )
        .route("/playlists", get(playlists).post(create_playlist))
        .route(
            "/playlists/{id}",
            get(playlist).put(update_playlist).delete(delete_playlist),
        )
        .route("/playlists/{id}/edits", post(edit_playlist))
        .route("/playlists/{id}/media", get(playlist_media))
        .route("/playlists/{id}/media/first", post(playlist_media_first))
        .route("/playlists/{id}/ready-check", post(ready_check))
        .route("/playlists/{id}/duplicate", post(duplicate_playlist))
        .route("/looks", get(looks))
}

/// The last uses this server noted (see [`crate::last_used`]), for the summaries.
type Used = HashMap<uuid::Uuid, String>;

fn summary(d: &ShowData, p: &Presentation, used: &Used) -> PresentationSummary {
    let song = p.song_info.as_ref();
    let theme = crate::themes::presentation_theme(p);
    let times = crate::doc_times::times(
        &d.content.root,
        model::DocumentKind::Presentation,
        p.id.0,
        p.created_at.as_deref(),
        p.modified_at.as_deref(),
    );
    PresentationSummary {
        id: p.id,
        name: p.name.clone(),
        library: p.library,
        category: p.category.clone(),
        slide_count: p.slides().count() as u32,
        destination: p.destination,
        created_at: times.created,
        modified_at: times.modified,
        last_used_at: used.get(&p.id.0).cloned(),
        kind: p.kind(),
        authors: song
            .and_then(|s| s.authors.clone())
            .filter(|a| !a.is_empty()),
        copyright_year: song.and_then(|s| s.copyright_year),
        ccli_number: song
            .and_then(|s| s.ccli_number.clone())
            .filter(|c| !c.is_empty()),
        theme: theme.map(|t| t.id),
        theme_name: theme.and_then(|t| {
            d.content
                .themes
                .get(&t.id)
                .map(|th| th.name.clone())
                .or_else(|| t.name.clone())
        }),
    }
}

async fn libraries(State(app): State<AppState>) -> ApiResult<Vec<LibrarySummary>> {
    let d = app.shared.data();
    let mut counts: HashMap<LibraryId, u32> = HashMap::new();
    for p in d.content.presentations.iter() {
        if let Some(l) = p.library {
            *counts.entry(l).or_default() += 1;
        }
    }
    let mut out: Vec<LibrarySummary> = d
        .content
        .libraries
        .values()
        .map(|l| LibrarySummary {
            id: l.id,
            name: l.name.clone(),
            sort_key: l.sort_key.clone(),
            presentation_count: counts.get(&l.id).copied().unwrap_or(0),
        })
        .collect();
    out.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then(a.id.0.cmp(&b.id.0))
    });
    ok(out)
}

async fn library_presentations(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Vec<PresentationSummary>> {
    let id: LibraryId = parse_id(&id, "library id")?;
    let d = app.shared.data();
    let used = app.shared.last_used.times();
    if !d.content.libraries.contains_key(&id) {
        return Err(err(
            ErrorCode::NotFound,
            format!("library {} not found", id.0),
        ));
    }
    ok(d.content
        .presentations
        .iter()
        .filter(|p| p.library == Some(id))
        .map(|p| summary(&d, p, &used))
        .collect())
}

async fn presentations(State(app): State<AppState>) -> ApiResult<Vec<PresentationSummary>> {
    let d = app.shared.data();
    let used = app.shared.last_used.times();
    ok(d.content
        .presentations
        .iter()
        .map(|p| summary(&d, p, &used))
        .collect())
}

async fn presentation(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let id: PresentationId = parse_id(&id, "presentation id")?;
    let d = app.shared.data();
    // Serialize on the blocking pool: large presentations are a few hundred KB of JSON.
    let body = tokio::task::spawn_blocking(move || {
        d.content
            .presentation(id)
            .map(|p| (serde_json::to_vec(p), crate::config::revision(p)))
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
    .ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            format!("presentation {} not found", id.0),
        )
    })?;
    let (body, rev) = body;
    let body = body.map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    let etag =
        HeaderValue::from_str(&format!("\"{rev}\"")).unwrap_or(HeaderValue::from_static("\"\""));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::ETAG, etag),
        ],
        body,
    )
        .into_response())
}

/// `GET /presentations/{id}/original`: the file the presentation was imported from, with where
/// it stands on this box (the media library's state; a show box: its cache's). `404` when it
/// keeps none.
async fn presentation_original(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<protocol::PresentationOriginal> {
    let id: PresentationId = parse_id(&id, "presentation id")?;
    let d = app.shared.data();
    let p = d.content.presentation(id).ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            format!("presentation {} not found", id.0),
        )
    })?;
    let file = p.original_file.clone().ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            "this presentation keeps no original file",
        )
    })?;
    let (lib, item) = (app.shared.library.clone(), file.item.clone());
    // (A synced library asks its index: off the async threads.)
    let state = tokio::task::spawn_blocking(move || lib.item_status(&item))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
        .map(|s| s.state)
        .unwrap_or(protocol::LibraryItemState::Missing);
    ok(protocol::PresentationOriginal {
        collection: app.shared.codex().active,
        presentation: id,
        file,
        state,
    })
}

fn tree(d: &ShowData, used: &Used) -> Vec<PlaylistTreeNode> {
    let mut children: HashMap<Option<PlaylistId>, Vec<&model::PlaylistNode>> = HashMap::new();
    for n in d.content.playlists.values() {
        let parent = n.parent.filter(|p| d.content.playlists.contains_key(p));
        children.entry(parent).or_default().push(n);
    }
    for v in children.values_mut() {
        v.sort_by(|a, b| {
            a.sort_key
                .cmp(&b.sort_key)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then(a.id.0.cmp(&b.id.0))
        });
    }
    fn build(
        d: &ShowData,
        used: &Used,
        parent: Option<PlaylistId>,
        children: &HashMap<Option<PlaylistId>, Vec<&model::PlaylistNode>>,
        seen: &mut HashSet<PlaylistId>,
    ) -> Vec<PlaylistTreeNode> {
        let mut out = Vec::new();
        for n in children.get(&parent).map(Vec::as_slice).unwrap_or(&[]) {
            if !seen.insert(n.id) {
                continue; // a cycle in the parent links
            }
            let (kind, item_count, purpose) = match &n.kind {
                PlaylistNodeKind::Playlist { items, purpose } => (
                    PlaylistNodeType::Playlist,
                    items.len() as u32,
                    Some(*purpose),
                ),
                _ => (PlaylistNodeType::Folder, 0, None),
            };
            let times = crate::doc_times::times(
                &d.content.root,
                model::DocumentKind::PlaylistNode,
                n.id.0,
                n.created_at.as_deref(),
                n.modified_at.as_deref(),
            );
            out.push(PlaylistTreeNode {
                id: n.id,
                name: n.name.clone(),
                kind,
                purpose,
                item_count,
                created_at: times.created,
                modified_at: times.modified,
                last_used_at: purpose.and_then(|_| used.get(&n.id.0).cloned()),
                service_date: n.service_date.clone().filter(|_| purpose.is_some()),
                keep: Some(n.keep.clone())
                    .filter(|k| purpose.is_some() && *k != model::KeepDownloaded::Off),
                children: build(d, used, Some(n.id), children, seen),
            });
        }
        out
    }
    build(d, used, None, &children, &mut HashSet::new())
}

async fn playlists(State(app): State<AppState>) -> ApiResult<Vec<PlaylistTreeNode>> {
    ok(tree(&app.shared.data(), &app.shared.last_used.times()))
}

/// What a playlist's item is called in lists: its own name, else what it refers to.
pub(crate) fn item_name(d: &ShowData, it: &model::PlaylistItem) -> String {
    if let Some(n) = it.name.as_ref().filter(|n| !n.is_empty()) {
        return n.clone();
    }
    match &it.kind {
        PlaylistItemKind::Presentation {
            presentation: l, ..
        } => d
            .content
            .presentation(l.id)
            .map(|p| p.name.clone())
            .or_else(|| l.name.clone())
            .unwrap_or_else(|| "Missing presentation".into()),
        PlaylistItemKind::Media(t) => d.content.asset_name(t.asset),
        PlaylistItemKind::Header { name, .. } => name.clone(),
        PlaylistItemKind::VideoInput(_) => "Video input".into(),
        PlaylistItemKind::Placeholder => "Placeholder".into(),
        PlaylistItemKind::Unsupported { source_type, .. } => source_type.clone(),
        PlaylistItemKind::Unknown => "Unknown item".into(),
    }
}

async fn playlist(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<PlaylistDetail> {
    let id: PlaylistId = parse_id(&id, "playlist id")?;
    let d = app.shared.data();
    let n = d
        .content
        .playlists
        .get(&id)
        .ok_or_else(|| err(ErrorCode::NotFound, format!("playlist {} not found", id.0)))?;
    let PlaylistNodeKind::Playlist { purpose, items } = &n.kind else {
        return Err(err(ErrorCode::BadRequest, format!("{} is a folder", id.0)));
    };
    let used = app.shared.last_used.times();
    let items = items
        .iter()
        .map(|it| {
            let presentation = match &it.kind {
                PlaylistItemKind::Presentation { presentation, .. } => d
                    .content
                    .presentation(presentation.id)
                    .map(|p| summary(&d, p, &used)),
                _ => None,
            };
            PlaylistItemDetail {
                id: it.id,
                display_name: item_name(&d, it),
                name: it.name.clone(),
                enabled: it.enabled,
                kind: it.kind.clone(),
                presentation,
            }
        })
        .collect();
    ok(PlaylistDetail {
        id: n.id,
        name: n.name.clone(),
        parent: n.parent,
        purpose: *purpose,
        items,
    })
}

async fn playlist_media(state: State<AppState>, id: Path<String>) -> ApiResult<PlaylistMedia> {
    playlist_media_now(state, id, false).await
}

async fn playlist_media_first(
    state: State<AppState>,
    id: Path<String>,
) -> ApiResult<PlaylistMedia> {
    playlist_media_now(state, id, true).await
}

/// How the media of a playlist's items stand here; `first`: brought here before the rest.
async fn playlist_media_now(
    State(app): State<AppState>,
    Path(id): Path<String>,
    first: bool,
) -> ApiResult<PlaylistMedia> {
    let id: PlaylistId = parse_id(&id, "playlist id")?;
    let d = app.shared.data();
    let r = tokio::task::spawn_blocking(move || {
        let items = match &d.content.playlists.get(&id)?.kind {
            PlaylistNodeKind::Playlist { items, .. } => items.as_slice(),
            _ => &[],
        };
        if first {
            crate::codex::mirror::playlist_media_first(&d.content, items);
        }
        Some(crate::codex::mirror::playlist_media(&d.content, items))
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    match r {
        Some(items) => ok(PlaylistMedia { items }),
        None => Err(err(
            ErrorCode::NotFound,
            format!("playlist {} not found", id.0),
        )),
    }
}

/// The "Check Ready" check ([`crate::ready`]).
async fn ready_check(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<protocol::ReadyCheck> {
    let id: PlaylistId = parse_id(&id, "playlist id")?;
    ok(crate::ready::check(&app, id).await?)
}

async fn looks(State(app): State<AppState>) -> ApiResult<Vec<model::Look>> {
    ok(app.shared.data().looks.clone())
}
