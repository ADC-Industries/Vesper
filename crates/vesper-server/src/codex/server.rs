//! The server's side of the Codex: the server's state as the Codex's [`Server`], the show
//! actor as its [`Show`], and the writes the server plans for it (content edits through
//! [`crate::content`], timers, messages, props and stage layouts through [`crate::showdocs`]).

use super::writer::{Planned, StoredCopies, decode};
use super::{CollectionUpdate, ContentPlanned, Server, Show, ShowFuture};
use crate::Shared;
use crate::actor::ShowHandle;
use crate::auth::Auth;
use crate::config::ConfigError;
use crate::content::{ContentOp, ContentResult};
use crate::data::{ChangeEvent, CollectionContent, ShowData};
use crate::showdocs::{DocKind, DocOp, DocResult};
use crate::site::Site;
use idn_open_protocol::channel::Reply;
use model::{ChangeBy, CollectionId, Document, DocumentKind};
use protocol::{EditOps, ServerMessage};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::broadcast;

impl Shared {
    /// The server's state as the Codex's [`Server`] (what the Codex's functions take).
    pub fn codex_server(self: &Arc<Self>) -> Arc<dyn Server> {
        self.clone()
    }
}

impl Server for Shared {
    fn codex_writer(&self) -> &super::writer::Writer {
        &self.codex_writer
    }
    fn uploads(&self) -> &super::uploads::Uploads {
        &self.uploads
    }
    fn library(&self) -> &Arc<super::library::MediaLibrary> {
        &self.library
    }
    fn codex_link(&self) -> &Arc<super::link::Link> {
        &self.codex_link
    }
    fn mirror(&self) -> &Arc<super::mirror::Mirror> {
        &self.mirror
    }
    fn search(&self) -> &super::search::SearchIndex {
        &self.search
    }
    fn backups(&self) -> &super::backups::Backups {
        &self.backups
    }
    fn exports(&self) -> &super::export::Exports {
        &self.exports
    }
    fn adopt(&self) -> &super::adopt::Adopter {
        &self.adopt
    }
    fn version(&self) -> &'static str {
        crate::VERSION
    }
    fn site(&self) -> &Arc<Site> {
        &self.site
    }
    fn auth(&self) -> &Auth {
        &self.auth
    }
    fn events(&self) -> &broadcast::Sender<Arc<ServerMessage>> {
        &self.events
    }
    fn data(&self) -> Arc<ShowData> {
        Shared::data(self)
    }
    fn codex(&self) -> Arc<super::CodexState> {
        Shared::codex(self)
    }
    fn set_codex(&self, codex: Arc<super::CodexState>) {
        Shared::set_codex(self, codex)
    }
    fn collection_content(&self, id: CollectionId) -> Option<Arc<CollectionContent>> {
        Shared::collection_content(self, id)
    }
    fn codex_is_host(&self) -> bool {
        Shared::codex_is_host(self)
    }
    fn live_items(&self) -> Vec<String> {
        live_items(self)
    }
    fn live_documents(&self) -> Vec<(DocumentKind, uuid::Uuid)> {
        live_documents(self)
    }
    fn plan_delete(
        &self,
        content: &CollectionContent,
        kind: DocumentKind,
        id: uuid::Uuid,
    ) -> Result<Option<(ContentPlanned, Vec<Value>)>, ConfigError> {
        plan_delete(content, kind, id)
    }
    fn forwarded_collection(&self) -> Option<CollectionId> {
        crate::api::forwarded_collection()
    }
    fn recreate(
        &self,
        content: &CollectionContent,
        kind: DocumentKind,
        doc: Value,
    ) -> Result<ContentPlanned, ConfigError> {
        recreate(content, kind, doc)
    }
    fn check_show_doc(
        &self,
        kind: DocumentKind,
        doc: &mut Value,
        existing: Option<&Value>,
    ) -> Result<Vec<String>, ConfigError> {
        crate::showdocs::check_document(kind, doc, existing)
    }
    fn presence_serve(&self, fingerprint: &str, kind: &str, payload: &[u8]) -> Reply {
        super::site_presence::serve(self, fingerprint, kind, payload)
    }
    fn presence_pushed(&self, payload: &[u8]) -> Reply {
        super::site_presence::pushed(self, payload)
    }
    fn lan_addresses(&self) -> Vec<std::net::IpAddr> {
        crate::machine::addresses()
            .into_iter()
            .filter(|a| a.up && !a.p2p)
            .map(|a| a.ip)
            .collect()
    }
    fn reload_transept(&self) {
        self.transept.reload_restored(&self.transept_discovery());
    }
    fn transept_busy(&self) -> Option<String> {
        self.transept_streams.busy_with()
    }
    fn reload_cantor(&self) {
        self.cantor.reload_restored(&self.cantor_discovery());
    }
    fn library_over_link(
        &self,
        timeout: std::time::Duration,
    ) -> std::io::Result<idn_library::Library> {
        self.mosaic.link_library(timeout)
    }
    fn serve_library_on_link(
        &self,
        library: &Arc<idn_library::server::LibraryServer>,
    ) -> std::io::Result<()> {
        self.mosaic.serve_library_on_link(library)
    }
    fn open_codex_stream(&self, bulk: bool) -> vesper_codex::link_stream::LinkOpening {
        self.mosaic.open_codex_stream(bulk)
    }
    fn fonts_missing(&self) -> Vec<protocol::FontUse> {
        crate::fonts_missing::collection_missing(self)
    }
}

impl Show for ShowHandle {
    fn collection(&self, update: CollectionUpdate) -> ShowFuture<'_, ()> {
        Box::pin(ShowHandle::collection(self, update))
    }
    fn reload_data(&self) -> ShowFuture<'_, u64> {
        Box::pin(self.apply(protocol::Command::ReloadData))
    }
}

/// What is live on this box: the slide and announcement layers, the media, foreground video and
/// audio layers, the props and the messages (named, for the `liveShow` refusal).
pub fn live_items(sh: &Shared) -> Vec<String> {
    let (state, data) = (sh.state(), sh.data());
    let c = &data.content;
    let mut out = Vec::new();
    let pres = |p: model::PresentationId| {
        c.presentation(p)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| p.0.to_string())
    };
    if let Some(s) = &state.slide {
        out.push(format!("a slide of “{}”", pres(s.presentation)));
    }
    if let Some(s) = &state.announcements {
        out.push(format!("an announcement of “{}”", pres(s.presentation)));
    }
    for (m, what) in [
        (&state.media, "media"),
        (&state.slide_media, "a foreground video"),
        (&state.audio, "audio"),
    ] {
        if let Some(m) = m {
            out.push(format!("{what} “{}”", c.asset_name(m.asset)));
        }
    }
    for p in &state.props {
        let name = c
            .props
            .iter()
            .find(|x| x.id == *p)
            .map(|x| x.name.clone())
            .unwrap_or_else(|| p.0.to_string());
        out.push(format!("the prop “{name}”"));
    }
    for m in &state.messages {
        let name = c
            .messages
            .iter()
            .find(|x| x.id == m.message)
            .map(|x| x.name.clone())
            .unwrap_or_else(|| m.message.0.to_string());
        out.push(format!("the message “{name}”"));
    }
    out
}

/// The content documents live on this box ([`Server::live_documents`]).
pub fn live_documents(sh: &Shared) -> Vec<(DocumentKind, uuid::Uuid)> {
    let state = sh.state();
    let mut out = Vec::new();
    for s in [&state.slide, &state.announcements].into_iter().flatten() {
        out.push((DocumentKind::Presentation, s.presentation.0));
        if let Some(p) = &s.playlist {
            out.push((DocumentKind::PlaylistNode, p.playlist.0));
        }
    }
    // The media on the media, slide-media and audio layers.
    for m in [&state.media, &state.slide_media, &state.audio]
        .into_iter()
        .flatten()
    {
        out.push((DocumentKind::MediaAsset, m.asset.0));
    }
    out
}

/// Plans deleting one content document as a delete from another campus does
/// ([`Server::plan_delete`]): its `DELETE` without a revision check (a theme's presentations
/// keep their look as plain copies).
fn plan_delete(
    content: &CollectionContent,
    kind: DocumentKind,
    id: uuid::Uuid,
) -> Result<Option<(ContentPlanned, Vec<Value>)>, ConfigError> {
    let op = match kind {
        DocumentKind::Presentation if content.presentation(model::PresentationId(id)).is_some() => {
            ContentOp::DeletePresentation(model::PresentationId(id), None)
        }
        DocumentKind::PlaylistNode if content.playlists.contains_key(&model::PlaylistId(id)) => {
            ContentOp::DeletePlaylist(
                model::PlaylistId(id),
                Some(crate::content::Contents {
                    how: protocol::DeleteContents::Trash,
                    to: None,
                }),
                None,
            )
        }
        DocumentKind::MediaBin if content.media_bins.iter().any(|b| b.id.0 == id) => {
            ContentOp::DeleteMediaBin(
                model::MediaBinId(id),
                Some(crate::content::Contents {
                    how: protocol::DeleteContents::Trash,
                    to: None,
                }),
                None,
            )
        }
        DocumentKind::Theme if content.themes.contains_key(&model::ThemeId(id)) => {
            ContentOp::DeleteTheme(
                model::ThemeId(id),
                crate::content::DeleteTheme {
                    reassign: None,
                    unlink: true,
                },
                None,
            )
        }
        _ => return Ok(None),
    };
    let plan = crate::content::plan(content, op)?;
    let trashed = match &plan.result {
        ContentResult::Deleted(d) => d.documents.clone(),
        _ => Vec::new(),
    };
    Ok(Some((
        ContentPlanned {
            change: plan.change,
            writes: plan.writes,
            events: plan.events,
        },
        trashed,
    )))
}

/// Plans re-adding one content document as it was stored ([`Server::recreate`]): a create
/// with its ID, through [`crate::content::plan_with`], the document being its own earlier
/// copy (its actions come back as they were stored).
fn recreate(
    content: &CollectionContent,
    kind: DocumentKind,
    v: Value,
) -> Result<ContentPlanned, ConfigError> {
    let stored = v.clone();
    let op = match kind {
        DocumentKind::Library => ContentOp::CreateLibrary(Box::new(protocol::CreateLibrary {
            name: None,
            document: Some(decode(v)?),
        })),
        DocumentKind::Presentation => {
            ContentOp::CreatePresentation(Box::new(protocol::CreatePresentation {
                document: Some(decode(v)?),
                ..Default::default()
            }))
        }
        DocumentKind::Theme => ContentOp::CreateTheme(
            Box::new(protocol::CreateTheme {
                name: None,
                document: Some(decode(v)?),
            }),
            model::Size::HD,
        ),
        DocumentKind::MediaBin => ContentOp::CreateMediaBin(Box::new(protocol::CreateMediaBin {
            document: Some(decode(v)?),
            ..Default::default()
        })),
        DocumentKind::GlobalGroup => {
            ContentOp::CreateGlobalGroup(Box::new(protocol::CreateGlobalGroup {
                document: Some(decode(v)?),
                ..Default::default()
            }))
        }
        _ => ContentOp::CreatePlaylist(Box::new(protocol::CreatePlaylistNode {
            name: None,
            kind: None,
            purpose: None,
            parent: None,
            after: None,
            document: Some(decode(v)?),
        })),
    };
    let earlier = |_: DocumentKind, _: uuid::Uuid| {
        let c: crate::showdocs::Copies = Box::new(std::iter::once(stored.clone()));
        c
    };
    let plan = crate::content::plan_with(content, op, &earlier)?;
    Ok(ContentPlanned {
        change: plan.change,
        writes: plan.writes,
        events: plan.events,
    })
}

/// A content change (presentations, libraries, playlists; see [`crate::content`]) of this
/// box's active collection, through the Codex writer. `client_id` is echoed in
/// `documentChanged`.
pub async fn content(
    sh: &Arc<Shared>,
    show: &ShowHandle,
    op: ContentOp,
    client_id: Option<String>,
    by: ChangeBy,
) -> Result<ContentResult, ConfigError> {
    let plan = |content: &Arc<CollectionContent>, copies: &StoredCopies<'_>| {
        let recreated = match &op {
            ContentOp::CreateLibrary(b) => b.document.as_ref().map(|d| d.id.0),
            ContentOp::CreatePresentation(b) => b.document.as_ref().map(|d| d.id.0),
            ContentOp::CreatePlaylist(b) => b.document.as_ref().map(|d| d.id.0),
            ContentOp::CreateTheme(b, _) => b.document.as_ref().map(|d| d.id.0),
            ContentOp::CreateMediaBin(b) => b.document.as_ref().map(|d| d.id.0),
            ContentOp::CreateGlobalGroup(b) => b.document.as_ref().map(|d| d.id.0),
            _ => None,
        };
        let mut plan = crate::content::plan_with(content, op, &|k, id| copies.of(k, id))?;
        let mut planned = Planned::new(
            plan.writes,
            CollectionUpdate::Content(plan.change),
            plan.events,
        );
        planned.recreated = recreated;
        if let ContentResult::Deleted(d) = &mut plan.result
            && !d.documents.is_empty()
        {
            // The trash entry's ID and what moved out, told in the answer (the undo).
            let entry = uuid::Uuid::new_v4();
            planned.trashed = Some((d.kind, d.documents.clone()));
            planned.trash_id = Some(entry);
            planned.moved = d.moved.clone();
            d.trash_entry = Some(entry.to_string());
        }
        Ok((planned, plan.result))
    };
    sh.codex_writer
        .change(&sh.codex_server(), show, plan, client_id, by)
        .await
}

/// A change of a timer, message, prop, stage layout, clear group or macro (see [`crate::showdocs`]) of this
/// box's active collection, through the Codex writer.
pub async fn docs(
    sh: &Arc<Shared>,
    show: &ShowHandle,
    op: DocOp,
    client_id: Option<String>,
    by: ChangeBy,
) -> Result<DocResult, ConfigError> {
    let plan = |content: &Arc<CollectionContent>, copies: &StoredCopies<'_>| {
        let canvas = sh.data().settings.default_canvas_size;
        let trashed = match &op {
            DocOp::Delete { kind, id, .. } => {
                show_doc(content, *kind, *id).map(|v| (kind.kind(), vec![v]))
            }
            _ => None,
        };
        let recreated = match &op {
            DocOp::Create(_, body) => body
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            _ => None,
        };
        let plan = crate::showdocs::plan(content, canvas, op, &|k, id| copies.of(k, id))?;
        let ops = plan.ops.map(EditOps::Presentation);
        let events = plan
            .changes
            .into_iter()
            .map(|(kind, id, change, revision)| ChangeEvent {
                kind,
                id,
                change,
                revision,
                ops: ops.clone(),
            })
            .collect();
        let update = match (plan.clear_groups, plan.macros) {
            _ if plan.transept_scenes.is_some() || plan.transept_titles.is_some() => {
                CollectionUpdate::Transept {
                    scenes: plan.transept_scenes,
                    titles: plan.transept_titles,
                }
            }
            (None, None) => CollectionUpdate::ShowDocs {
                timers: plan.timers,
                props: plan.props,
                messages: plan.messages,
                stage_layouts: plan.stage_layouts,
            },
            (clear_groups, macros) => CollectionUpdate::Actions {
                macros,
                clear_groups,
            },
        };
        let mut planned = Planned::new(plan.writes, update, events);
        planned.trashed = trashed;
        planned.recreated = recreated;
        Ok((planned, plan.result))
    };
    sh.codex_writer
        .change(&sh.codex_server(), show, plan, client_id, by)
        .await
}

/// A show document (timer, message, prop, stage layout) as stored, by ID.
fn show_doc(content: &CollectionContent, kind: DocKind, id: uuid::Uuid) -> Option<Value> {
    fn find<T: Document + serde::Serialize>(list: &[T], id: uuid::Uuid) -> Option<Value> {
        list.iter()
            .find(|d| d.id() == id)
            .and_then(|d| serde_json::to_value(d).ok())
    }
    match kind {
        DocKind::Timer => find(&content.timers, id),
        DocKind::Message => find(&content.messages, id),
        DocKind::Prop => find(&content.props, id),
        DocKind::StageLayout => find(&content.stage_layouts, id),
        DocKind::ClearGroup => find(&content.clear_groups, id),
        DocKind::Macro => find(&content.macros, id),
        DocKind::TranseptScene => find(&content.transept_scenes, id),
        DocKind::TranseptTitle => find(&content.transept_titles, id),
    }
}
