//! What the control program answers the desk program ([`super::desk`]): the server's facts as
//! they change, and the calls only the program with the Site Manager and the media library can
//! do. It is the in-process desk's own host ([`DeskHost`]) behind routes.

use super::sound::Source;
use super::told::{CONTROL_FACTS, Facts, Item, OwnSite, Token, ask, tell};
use crate::cantor::{Host, LibraryItem, SiteToken};
use crate::desk::DeskHost;
use crate::{Shared, live_sources};
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::ApiError;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::watch;
use vesper_programs::local::Refusal;

struct ForDesk {
    server: Weak<Shared>,
    host: DeskHost,
    sound: Source,
    changed: watch::Sender<u64>,
}

type Svc = State<Arc<ForDesk>>;
type Answer<T> = Result<Json<T>, Refusal>;

/// The routes for the desk program, for the private connection. `data`: the data folder.
pub fn routes(server: &Arc<Shared>, data: &Path) -> Router {
    let sh = Arc::downgrade(server);
    let (engine, runs) = (sh.clone(), sh.clone());
    let sound = Source::start(
        move || Some(engine.upgrade()?.sound.engine.tap()),
        move || runs.upgrade().is_some_and(|s| s.cantor.running()),
    );
    let me = Arc::new(ForDesk {
        server: sh,
        host: DeskHost::new(server, data),
        sound,
        changed: watch::Sender::new(0),
    });
    Router::new()
        .route(CONTROL_FACTS, get(facts))
        .route(ask::JOIN, post(join))
        .route(ask::TOKEN, post(token))
        .route(ask::WITHDRAW, post(withdraw))
        .route(ask::ITEMS, post(items))
        .route(ask::RESCAN, post(rescan))
        .route(ask::TITLE, post(title))
        .route(ask::DELETE, post(delete))
        .with_state(me)
}

impl ForDesk {
    fn facts(&self) -> Option<Facts> {
        let sh = self.server.upgrade()?;
        let site = sh.site.handle().map(|h| OwnSite {
            id: h.authority().site_id(),
            discovery_port: h.discovery_port(),
        });
        Some(Facts {
            mdns: sh.mdns_on.load(Ordering::Relaxed),
            server: live_sources::discovery_server(&sh),
            site,
            library_root: self.host.library_root(),
            streaming: sh.transept_streams.status().busy,
            sound: self.sound.port(),
            voice: self.host.voice_admin(),
            phones: self.host.phone_site(),
        })
    }

    /// Does `f` on a thread that may wait.
    async fn on<T: Send + 'static>(
        self: Arc<Self>,
        f: impl FnOnce(&DeskHost) -> Result<T, String> + Send + 'static,
    ) -> Answer<T> {
        tokio::task::spawn_blocking(move || f(&self.host))
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
            .map(Json)
            .map_err(Refusal::from)
    }
}

async fn facts(State(s): Svc, req: Request) -> Response {
    let changed = s.changed.subscribe();
    tell(req, changed, move || s.facts()).into_response()
}

async fn join(State(s): Svc) -> Answer<()> {
    s.on(|h| {
        h.follow_membership(true);
        let joined = h.membership().is_some();
        // The desk program takes the folder from here on.
        h.leave_membership();
        joined
            .then_some(())
            .ok_or_else(|| "this server's Site Manager didn't take the desk as a member".into())
    })
    .await
}

async fn token(State(s): Svc, Json(t): Json<Token>) -> Answer<Result<SiteToken, ApiError>> {
    s.on(move |h| {
        let life = Duration::from_secs(t.life_s);
        Ok(h.issue_token(&t.user, &t.engine, &t.scope, life))
    })
    .await
}

async fn withdraw(State(s): Svc, Json(user): Json<String>) -> Answer<()> {
    s.on(move |h| h.withdraw_tokens(&user)).await
}

async fn items(
    State(s): Svc,
    Json(paths): Json<Vec<String>>,
) -> Answer<Option<Vec<Option<LibraryItem>>>> {
    s.on(move |h| Ok(h.library_items(&paths))).await
}

async fn rescan(State(s): Svc) -> Answer<bool> {
    s.on(|h| Ok(h.library_rescan())).await
}

async fn title(State(s): Svc, Json(i): Json<Item>) -> Answer<()> {
    s.on(move |h| h.library_set_title(&i.id, &i.text)).await
}

async fn delete(State(s): Svc, Json(i): Json<Item>) -> Answer<()> {
    s.on(move |h| h.library_delete(&i.id, &i.text)).await
}
