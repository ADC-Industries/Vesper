//! What the Codex needs from the server it runs in ([`Server`], [`Show`]), and the few types
//! the two share: a change of a collection for the show ([`CollectionUpdate`]) and a show
//! box's request run by the Codex through its own routes ([`Forwarded`]).
//!
//! The server's state implements [`Server`]: it holds the Codex's parts (the writer, the
//! uploads, the media library, the link, the mirror, the search index, backups, exports,
//! adopt), this box's documents and the Codex state, the site, and answers the few questions
//! only the server can (what is live, the request's caller, presence over the link, how a
//! content document is created). The show actor's handle implements [`Show`].

use super::{CodexState, adopt, backups, export, library, link, mirror, search, uploads, writer};
use crate::auth::{Access, Auth};
use crate::data::{ChangeEvent, CollectionContent, ContentChange, ShowData};
use crate::site::Site;
use crate::store::DocWrite;
use idn_open_protocol::channel::Reply;
use model::{CodexRole, CollectionId, DocumentKind};
use protocol::{ApiError, ServerMessage};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::broadcast;
use vesper_core::change::ConfigError;

/// The server, as the Codex's code sees it (`Shared` in the Codex's modules is `dyn Server`).
pub trait Server: Send + Sync + 'static {
    /// The one serialized writer of every collection ([`writer`]).
    fn codex_writer(&self) -> &writer::Writer;
    /// Media uploads in progress ([`uploads`]).
    fn uploads(&self) -> &uploads::Uploads;
    /// The Codex's media library ([`library`]).
    fn library(&self) -> &Arc<library::MediaLibrary>;
    /// The Codex's side of the box-to-Codex link ([`link`]).
    fn codex_link(&self) -> &Arc<link::Link>;
    /// A show box's mirror of the site's Codex ([`mirror`]).
    fn mirror(&self) -> &Arc<mirror::Mirror>;
    /// The search index of the collections ([`search`]).
    fn search(&self) -> &search::SearchIndex;
    /// Settings backups ([`backups`]).
    fn backups(&self) -> &backups::Backups;
    /// Encrypted exports and imports ([`export`]).
    fn exports(&self) -> &export::Exports;
    /// A show box's upload of its dormant collection ([`adopt`]).
    fn adopt(&self) -> &adopt::Adopter;

    /// The server's software version.
    fn version(&self) -> &'static str;
    /// The site this server is in.
    fn site(&self) -> &Arc<Site>;
    /// The server's identity and pairing.
    fn auth(&self) -> &Auth;
    /// Events for every WebSocket.
    fn events(&self) -> &broadcast::Sender<Arc<ServerMessage>>;

    /// The current documents: this box's and the active collection's content.
    fn data(&self) -> Arc<ShowData>;
    /// The Codex: its collections and this box's active one.
    fn codex(&self) -> Arc<CodexState>;
    /// Replaces the Codex state.
    fn set_codex(&self, codex: Arc<CodexState>);
    /// A collection's current documents (the show's for the active collection). `None` for a
    /// collection that isn't there.
    fn collection_content(&self, id: CollectionId) -> Option<Arc<CollectionContent>>;
    /// This box holds the site's Codex (role `host`).
    fn codex_is_host(&self) -> bool {
        self.codex().config.role == CodexRole::Host
    }

    /// What is live on this box, named (for the `liveShow` refusal of a switch).
    fn live_items(&self) -> Vec<String>;
    /// What is live on this box or open in a client: its media stay on its disk
    /// ([`super::mirror`]).
    fn in_use(&self) -> InUse;
    /// A service, a recording or a stream is on: no media is sent to the cloud meanwhile
    /// ([`super::cloud_library`]).
    fn nothing_sent(&self) -> bool {
        false
    }
    /// Days playlists were used on this box, in no order, a playlist maybe more than once
    /// (other documents' IDs may be among them). For [`super::keep`].
    fn playlist_uses(&self) -> Vec<(model::PlaylistId, chrono::NaiveDate)>;
    /// The collection a show box's forwarded request being handled acts on, if any.
    fn forwarded_collection(&self) -> Option<CollectionId>;
    /// Plans adding one content document (a library, presentation, playlist node, theme,
    /// media bin or global group) as it was stored, validated against `content` like a
    /// create with its ID (restoring it from the trash). Its actions are its own stored ones:
    /// not refused by a check added since (a package's import tidies them first,
    /// [`Server::check_show_doc`]).
    fn recreate(
        &self,
        content: &CollectionContent,
        kind: DocumentKind,
        doc: Value,
    ) -> Result<ContentPlanned, ConfigError>;
    /// Checks a timer, message, prop, stage layout, clear group, macro or presentation (its
    /// slides' actions) from elsewhere (a package's import) as its create or update would
    /// (names, sizes, durations, tokens). A macro's or presentation's actions that are new or
    /// changed compared with `existing` (the collection's own copy it would replace) and fail
    /// a check are tidied instead of refusing the document: a delay clamped into 0–3600 s, a
    /// TCP or UDP address that can't be read as `host:port` cleared, an action to this machine
    /// (or an HTTP one that can't be read one way, or of an unknown capture operation) left
    /// out. Returns what was tidied, for the import's report (the caller reports it once the
    /// document is added or replaced).
    fn check_show_doc(
        &self,
        kind: DocumentKind,
        doc: &mut Value,
        existing: Option<&Value>,
    ) -> Result<Vec<String>, ConfigError>;
    /// A show box's presence report or lock request over the link (on the Codex box).
    fn presence_serve(&self, fingerprint: &str, kind: &str, payload: &[u8]) -> Reply;
    /// The site's presence list pushed by the Codex (on a show box).
    fn presence_pushed(&self, payload: &[u8]) -> Reply;
    /// The site's server asks about this server's services, or switches one
    /// ([`super::link::SERVICES`]; blocking).
    fn services_asked(&self, payload: &[u8]) -> Reply;
    /// The site's server asks what is wrong on this machine ([`super::link::FAULTS`];
    /// blocking).
    fn faults_asked(&self) -> Reply;
    /// This machine's network interfaces' addresses (for the REST addresses a box offers its
    /// own Codex at, [`super::site_codexes`]).
    fn lan_addresses(&self) -> Vec<std::net::IpAddr>;
    /// A settings restore wrote or removed Vesper Transept's settings
    /// (`machine/transept.json`): the server takes them and restarts its engine (blocking).
    fn reload_transept(&self);
    /// What Vesper Transept streams or records right now, in words (`None`: nothing). A
    /// restore leaves Transept's settings as they are meanwhile.
    fn transept_busy(&self) -> Option<String>;
    /// A settings restore wrote or removed Vesper Cantor's settings (`machine/cantor.json`,
    /// the desk's files bundled in it): the server puts the desk's files in its folder and
    /// restarts the desk (blocking).
    fn reload_cantor(&self);
    /// The site's media library over this machine's link (its IDN Node's, hosted by this
    /// server; [`super::link_library`]): for a show box that doesn't find its Codex's library on
    /// the site's network. Blocking. `Unsupported` without a Node hosted here.
    fn library_over_link(
        &self,
        _timeout: std::time::Duration,
    ) -> std::io::Result<idn_library::Library> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this server hosts no IDN Node with a link",
        ))
    }
    /// Opens a stream to the site's Codex ([`protocol::LINK_CODEX_SERVICE`]) over this
    /// machine's link (its IDN Node's, hosted by this server), in bulk or as a normal call: a
    /// show box's requests when the Codex doesn't answer on the site's network
    /// ([`super::mirror`]).
    fn open_codex_stream(&self, _bulk: bool) -> super::link_stream::LinkOpening {
        Box::pin(async {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "this server hosts no IDN Node with a link",
            ))
        })
    }
    /// The fonts the shown collection's documents use that this box has neither among the
    /// media library's fonts here nor in its system (a show box tells the site's Codex at each
    /// poll, [`super::library::box_fonts`]).
    fn fonts_missing(&self) -> Vec<protocol::FontUse> {
        Vec::new()
    }
    /// Serves `library` to the site over this machine's link (its IDN Node's, hosted by this
    /// server): a box showing its own Codex, for a site whose library over the link is its.
    /// Blocking.
    fn serve_library_on_link(
        &self,
        _library: &Arc<idn_library::server::LibraryServer>,
    ) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this server hosts no IDN Node with a link",
        ))
    }
}

/// A shared handle to the server is the server too (so `&Arc<dyn Server>` passes where
/// `&dyn Server` is taken).
impl<T: Server + ?Sized> Server for Arc<T> {
    fn codex_writer(&self) -> &writer::Writer {
        (**self).codex_writer()
    }
    fn uploads(&self) -> &uploads::Uploads {
        (**self).uploads()
    }
    fn library(&self) -> &Arc<library::MediaLibrary> {
        (**self).library()
    }
    fn codex_link(&self) -> &Arc<link::Link> {
        (**self).codex_link()
    }
    fn mirror(&self) -> &Arc<mirror::Mirror> {
        (**self).mirror()
    }
    fn search(&self) -> &search::SearchIndex {
        (**self).search()
    }
    fn backups(&self) -> &backups::Backups {
        (**self).backups()
    }
    fn exports(&self) -> &export::Exports {
        (**self).exports()
    }
    fn adopt(&self) -> &adopt::Adopter {
        (**self).adopt()
    }
    fn version(&self) -> &'static str {
        (**self).version()
    }
    fn site(&self) -> &Arc<Site> {
        (**self).site()
    }
    fn auth(&self) -> &Auth {
        (**self).auth()
    }
    fn events(&self) -> &broadcast::Sender<Arc<ServerMessage>> {
        (**self).events()
    }
    fn data(&self) -> Arc<ShowData> {
        (**self).data()
    }
    fn codex(&self) -> Arc<CodexState> {
        (**self).codex()
    }
    fn set_codex(&self, codex: Arc<CodexState>) {
        (**self).set_codex(codex)
    }
    fn collection_content(&self, id: CollectionId) -> Option<Arc<CollectionContent>> {
        (**self).collection_content(id)
    }
    fn codex_is_host(&self) -> bool {
        (**self).codex_is_host()
    }
    fn live_items(&self) -> Vec<String> {
        (**self).live_items()
    }
    fn in_use(&self) -> InUse {
        (**self).in_use()
    }
    fn nothing_sent(&self) -> bool {
        (**self).nothing_sent()
    }
    fn playlist_uses(&self) -> Vec<(model::PlaylistId, chrono::NaiveDate)> {
        (**self).playlist_uses()
    }
    fn forwarded_collection(&self) -> Option<CollectionId> {
        (**self).forwarded_collection()
    }
    fn recreate(
        &self,
        content: &CollectionContent,
        kind: DocumentKind,
        doc: Value,
    ) -> Result<ContentPlanned, ConfigError> {
        (**self).recreate(content, kind, doc)
    }
    fn check_show_doc(
        &self,
        kind: DocumentKind,
        doc: &mut Value,
        existing: Option<&Value>,
    ) -> Result<Vec<String>, ConfigError> {
        (**self).check_show_doc(kind, doc, existing)
    }
    fn presence_serve(&self, fingerprint: &str, kind: &str, payload: &[u8]) -> Reply {
        (**self).presence_serve(fingerprint, kind, payload)
    }
    fn presence_pushed(&self, payload: &[u8]) -> Reply {
        (**self).presence_pushed(payload)
    }
    fn services_asked(&self, payload: &[u8]) -> Reply {
        (**self).services_asked(payload)
    }
    fn faults_asked(&self) -> Reply {
        (**self).faults_asked()
    }
    fn lan_addresses(&self) -> Vec<std::net::IpAddr> {
        (**self).lan_addresses()
    }
    fn reload_transept(&self) {
        (**self).reload_transept()
    }
    fn transept_busy(&self) -> Option<String> {
        (**self).transept_busy()
    }
    fn reload_cantor(&self) {
        (**self).reload_cantor()
    }
    fn library_over_link(
        &self,
        timeout: std::time::Duration,
    ) -> std::io::Result<idn_library::Library> {
        (**self).library_over_link(timeout)
    }
    fn serve_library_on_link(
        &self,
        library: &Arc<idn_library::server::LibraryServer>,
    ) -> std::io::Result<()> {
        (**self).serve_library_on_link(library)
    }
    fn open_codex_stream(&self, bulk: bool) -> super::link_stream::LinkOpening {
        (**self).open_codex_stream(bulk)
    }
    fn fonts_missing(&self) -> Vec<protocol::FontUse> {
        (**self).fonts_missing()
    }
}

/// A planned change of a collection's content documents ([`Server::recreate`]).
#[derive(Debug)]
pub struct ContentPlanned {
    /// New documents.
    pub change: ContentChange,
    /// Files to write.
    pub writes: Vec<DocWrite>,
    /// `documentChanged` events once applied.
    pub events: Vec<ChangeEvent>,
}

/// A future the show actor answers.
pub type ShowFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;

/// The show actor, as the Codex sees it.
pub trait Show: Send + Sync + 'static {
    /// Swaps in a change of the active collection that the writer has written (in order with
    /// the show commands).
    fn collection(&self, update: CollectionUpdate) -> ShowFuture<'_, ()>;
    /// `reloadData`: reloads the data folder; the revision of the state that includes it.
    fn reload_data(&self) -> ShowFuture<'_, u64>;
}

/// A shared handle to the show actor is one too.
impl<T: Show + ?Sized> Show for Arc<T> {
    fn collection(&self, update: CollectionUpdate) -> ShowFuture<'_, ()> {
        (**self).collection(update)
    }
    fn reload_data(&self) -> ShowFuture<'_, u64> {
        (**self).reload_data()
    }
}

/// What is live or open on a box ([`Server::in_use`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InUse {
    /// Media on a layer.
    pub assets: Vec<model::MediaAssetId>,
    /// Presentations live, last triggered, or open in a client.
    pub presentations: Vec<model::PresentationId>,
    /// Playlists playing, last played from, or open in a client.
    pub playlists: Vec<model::PlaylistId>,
    /// Props showing.
    pub props: Vec<model::PropId>,
    /// Library items used by themselves (the recording a soundcheck plays).
    pub items: Vec<String>,
}

/// A change of the active collection's content, for the show actor.
#[derive(Debug)]
pub enum CollectionUpdate {
    /// Presentations, libraries or playlists changed: the show follows like after an edit
    /// (an edited live slide re-renders, a deleted one stays on screen until the next
    /// trigger).
    Content(ContentChange),
    /// New lists of timers, props, messages or stage layouts (what was deleted leaves the show).
    ShowDocs {
        /// Timers.
        timers: Option<Vec<model::Timer>>,
        /// Props.
        props: Option<Vec<model::Prop>>,
        /// Messages.
        messages: Option<Vec<model::Message>>,
        /// Stage layouts.
        stage_layouts: Option<Vec<model::StageLayout>>,
    },
    /// New lists of macros or clear groups (what slide actions, macros and the status panel
    /// run; nothing on screen depends on them).
    Actions {
        /// Macros.
        macros: Option<Vec<model::Macro>>,
        /// Clear groups.
        clear_groups: Option<Vec<model::ClearGroup>>,
    },
    /// New lists of Vesper Transept's scenes or titles (the server's Transept takes them;
    /// nothing Vesper draws depends on them).
    Transept {
        /// Scenes.
        scenes: Option<Vec<protocol::TranseptSceneDoc>>,
        /// Titles.
        titles: Option<Vec<protocol::TranseptTitleDoc>>,
    },
    /// Another collection becomes active: its content (from the Codex state) replaces the
    /// show's, and the content the show had goes back to the Codex state, in one step.
    Switch(model::CollectionId),
    /// A show box's copy of the site's collection changed ([`mirror`]): its content, rebuilt,
    /// replaces the show's; the show follows like after an edit.
    Mirror(Arc<CollectionContent>),
}

/// A show box's request run by the Codex through its own routes (write-through,
/// [`super::write_through::execute`]): who made it, through which box, on which collection.
#[derive(Clone, Debug)]
pub struct Forwarded {
    /// The client, as the show box authenticated it.
    pub access: Access,
    /// The show box's server ID (the change log names it).
    pub machine: String,
    /// The collection the show box shows: the content routes act on it.
    pub collection: model::CollectionId,
}
