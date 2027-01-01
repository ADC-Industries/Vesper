//! What the control program answers the desk program ([`super::desk`]) and the switcher program
//! ([`super::switcher`]): the server's facts as they change, and the calls only the program
//! with the Site Manager, the media library and the collections can do. It is the in-process
//! desk's and switcher's own hosts ([`DeskHost`], [`TranseptHost`]) behind routes.

use super::told::{
    CONTROL_FACTS, Facts, Item, NumberedDocuments, OwnSite, SWITCHER_FACTS, SWITCHER_STILL,
    SWITCHER_WRITE, SwitcherFacts, Token, ask, tell,
};
use crate::cantor::{Host, LibraryItem, SiteToken};
use crate::desk::DeskHost;
use crate::switcher::Host as _;
use crate::switcher::transept::{DocChange, Documents};
use crate::switcher_link::RemoteSwitcher;
use crate::transept_host::TranseptHost;
use crate::{Shared, lock};
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::ApiError;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::watch;
use uuid::Uuid;
use vesper_programs::local::Refusal;

struct ForDesk {
    server: Weak<Shared>,
    host: DeskHost,
    /// The site's phones changed: the desk hears of it at once.
    changed: watch::Receiver<u64>,
}

type Svc = State<Arc<ForDesk>>;
type Answer<T> = Result<Json<T>, Refusal>;

/// The routes for the desk and the switcher programs, for the private connection. `data`: the data folder.
pub fn routes(server: &Arc<Shared>, data: &Path) -> Router {
    let sh = Arc::downgrade(server);
    let me = Arc::new(ForDesk {
        server: sh,
        host: DeskHost::new(server, data),
        changed: server.site.phones_watch(),
    });
    Router::new()
        .route(CONTROL_FACTS, get(facts))
        .route(ask::JOIN, post(join))
        .route(ask::TOKEN, post(token))
        .route(ask::WITHDRAW, post(withdraw))
        .route(ask::ITEMS, post(items))
        .route(ask::RESCAN, post(rescan))
        .route(ask::BRING, post(bring))
        .route(ask::TITLE, post(title))
        .route(ask::DELETE, post(delete))
        .with_state(me)
        .merge(for_switcher(server))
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
            server: crate::display_link::discovery_server(&sh),
            site,
            library_root: self.host.library_root(),
            voice: self.host.voice_admin(),
            phones: self.host.phones(),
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
    let changed = s.changed.clone();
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

async fn bring(State(s): Svc, Json(id): Json<String>) -> Answer<()> {
    s.on(move |h| h.library_bring_back(&id)).await
}

async fn title(State(s): Svc, Json(i): Json<Item>) -> Answer<()> {
    s.on(move |h| h.library_set_title(&i.id, &i.text)).await
}

async fn delete(State(s): Svc, Json(i): Json<Item>) -> Answer<()> {
    s.on(move |h| h.library_delete(&i.id, &i.text)).await
}

/// The switcher program's part (nothing, while the switcher is in this process).
struct ForSwitcher {
    server: Weak<Shared>,
    link: Arc<RemoteSwitcher>,
    host: Arc<TranseptHost>,
    /// This run, and its last number of the documents.
    run: Uuid,
    numbered: Mutex<(u64, Option<Documents>)>,
}

fn for_switcher(server: &Arc<Shared>) -> Router {
    let link = server.switcher.there().cloned();
    let Some((link, host)) = link.and_then(|l| Some((l.clone(), l.host()?.clone()))) else {
        return Router::new();
    };
    let me = Arc::new(ForSwitcher {
        server: Arc::downgrade(server),
        link,
        host,
        run: Uuid::new_v4(),
        numbered: Mutex::default(),
    });
    Router::new()
        .route(SWITCHER_FACTS, get(switcher_facts))
        .route(SWITCHER_STILL, post(still))
        .route(SWITCHER_WRITE, post(write))
        .with_state(me)
}

impl ForSwitcher {
    fn facts(&self) -> Option<SwitcherFacts> {
        let sh = self.server.upgrade()?;
        Some(SwitcherFacts {
            mdns: sh.mdns_on.load(Ordering::Relaxed),
            server: crate::display_link::discovery_server(&sh),
            screens: self.host.screens(),
            documents: self.documents()?,
        })
    }

    /// The documents as they are now, with their number.
    fn documents(&self) -> Option<NumberedDocuments> {
        // (Read while the numbers are held: a higher one is never an older look.)
        let mut n = lock(&self.numbered);
        let now = self.host.documents()?;
        if n.1.as_ref() != Some(&now) {
            *n = (n.0 + 1, Some(now.clone()));
        }
        Some(NumberedDocuments {
            run: self.run,
            number: n.0,
            scenes: (*now.scenes).clone(),
            titles: (*now.titles).clone(),
        })
    }
}

async fn switcher_facts(State(s): State<Arc<ForSwitcher>>, req: Request) -> Response {
    let changed = s.link.changed.subscribe();
    tell(req, changed, move || s.facts()).into_response()
}

async fn still(State(s): State<Arc<ForSwitcher>>, Json(media): Json<String>) -> Answer<PathBuf> {
    tokio::task::spawn_blocking(move || s.host.still_path(&media))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
        .map(Json)
        .map_err(Refusal::from)
}

async fn write(
    State(s): State<Arc<ForSwitcher>>,
    Json(changes): Json<Vec<DocChange>>,
) -> Answer<Result<NumberedDocuments, ApiError>> {
    let written = move || {
        if let Err(e) = s.host.write_documents(changes) {
            return Ok(Err(e));
        }
        s.documents().map(Ok).ok_or("the server is stopping")
    };
    match tokio::task::spawn_blocking(written).await {
        Ok(Ok(r)) => Ok(Json(r)),
        Ok(Err(e)) => Err(Refusal::from(e.to_owned())),
        Err(e) => Err(Refusal::from(e.to_string())),
    }
}
