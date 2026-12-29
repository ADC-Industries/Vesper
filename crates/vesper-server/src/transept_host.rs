//! This server as the switcher needs it ([`switcher::Host`]): the switcher's own host
//! when it runs in this process, and what answers the switcher program when it doesn't
//! ([`crate::programs::control`]).

use crate::actor::WeakShowHandle;
use crate::desk_mix::DeskMix;
use crate::{Shared, auth, codex, display_link, showdocs, switcher};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

/// What Transept's library borrows of this server: its screens' pictures, the media
/// library's images and the collection's documents (see [`switcher::Host`]). Both weak: the
/// host lives in the shared state, which the show actor holds.
pub(crate) struct TranseptHost {
    server: Weak<Shared>,
    show: WeakShowHandle,
}

impl TranseptHost {
    pub(crate) fn new(server: &Arc<Shared>, show: WeakShowHandle) -> TranseptHost {
        TranseptHost {
            server: Arc::downgrade(server),
            show,
        }
    }

    /// Runs one change of a Transept document: through the Codex writer on this box, or
    /// forwarded to the site's Codex from a show box (as a client's write is).
    fn write_one(
        &self,
        sh: &Arc<Shared>,
        rt: &tokio::runtime::Handle,
        op: showdocs::DocOp,
    ) -> Result<(), protocol::ApiError> {
        use protocol::{ApiError, ErrorCode};
        if sh.codex().config.role != model::CodexRole::Client {
            let by = model::ChangeBy {
                client: "Transept".into(),
                client_id: None,
                machine: sh.auth.identity().id.to_string(),
            };
            let show = self
                .show
                .upgrade()
                .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the server is stopping"))?;
            return rt
                .block_on(codex::server::docs(sh, &show, op, None, by))
                .map(|_| ())
                .map_err(|e| e.error);
        }
        let (method, path, body) = match op {
            showdocs::DocOp::Create(kind, v) => ("POST", docs_path(kind).to_string(), v),
            showdocs::DocOp::Update { kind, id, body, .. } => {
                ("PUT", format!("{}/{id}", docs_path(kind)), body)
            }
            showdocs::DocOp::Delete { kind, id, .. } => (
                "DELETE",
                format!("{}/{id}", docs_path(kind)),
                serde_json::Value::Null,
            ),
            _ => {
                return Err(ApiError::new(
                    ErrorCode::Internal,
                    "not a Transept document",
                ));
            }
        };
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", protocol::API_PREFIX))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body))
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        req.extensions_mut().insert(auth::Access::Local);
        rt.block_on(async {
            let r = codex::write_through::forward(&sh.codex_server(), req).await;
            if r.status().is_success() {
                return Ok(());
            }
            let status = r.status();
            let bytes = axum::body::to_bytes(r.into_body(), 1 << 20)
                .await
                .unwrap_or_default();
            Err(serde_json::from_slice::<protocol::ErrorResponse>(&bytes)
                .map(|e| e.error)
                .unwrap_or_else(|_| {
                    ApiError::new(
                        ErrorCode::Unavailable,
                        format!("the site's Codex answered {status}"),
                    )
                }))
        })
    }
}

/// The REST path of Transept's documents of `kind`.
fn docs_path(kind: showdocs::DocKind) -> &'static str {
    match kind {
        showdocs::DocKind::TranseptTitle => "/transept-titles",
        _ => "/transept-scenes",
    }
}

impl switcher::Host for TranseptHost {
    fn notice(&self, key: &'static str, message: String) {
        if let Some(sh) = self.server.upgrade() {
            sh.notice_keyed(protocol::NoticeLevel::Warning, message, Some(key.into()));
        }
    }

    /// (The renderer's device, when it is a hardware GPU: a software adapter composites slower
    /// than the engine's CPU path.)
    fn discovery(&self) -> switcher::Discovery {
        let Some(sh) = self.server.upgrade() else {
            return switcher::Discovery::default();
        };
        switcher::Discovery {
            mdns: sh.mdns_on.load(Ordering::Relaxed),
            server: display_link::discovery_server(&sh),
            gpu: render::process_device()
                .filter(|(_, _, a)| !a.is_software)
                .map(|(d, q, _)| (d, q)),
            node: sh.mosaic.machine_node(),
            node_awaited: sh.mosaic.node_awaited(),
        }
    }

    fn screen(&self, screen: &str) -> Option<Box<dyn switcher::ScreenPlace>> {
        let sh = self.server.upgrade()?;
        let id: model::ScreenId = screen.parse().ok()?;
        Some(Box::new(sh.lender.get()?.screen(id)))
    }

    fn screen_pictures(&self, id: model::ScreenId) -> Option<Box<dyn switcher::ScreenPictures>> {
        Some(Box::new(self.server.upgrade()?.lender.get()?.pictures(id)))
    }

    fn screens(&self) -> Vec<switcher::ScreenInfo> {
        let Some(sh) = self.server.upgrade() else {
            return Vec::new();
        };
        (sh.data().screens.iter())
            .map(|s| switcher::ScreenInfo {
                id: s.id,
                name: s.name.clone(),
                on: s.enabled,
            })
            .collect()
    }

    fn has_screen(&self, screen: &str) -> bool {
        let id = screen.parse::<model::ScreenId>();
        id.is_ok_and(|id| self.screens().iter().any(|s| s.id == id))
    }

    fn zero(&self) -> std::time::Instant {
        audio::epoch()
    }

    fn program_sound(&self) -> Option<Box<dyn vesper_core::sound::ProgramSound>> {
        Some(Box::new(self.server.upgrade()?.lender.get()?.sound()))
    }

    fn still_path(&self, media: &str) -> Result<PathBuf, String> {
        let sh = self.server.upgrade().ok_or("the server is stopping")?;
        let id: model::MediaAssetId = media
            .parse()
            .map_err(|_| "a still is a media asset's ID".to_string())?;
        let d = sh.data();
        let asset = d
            .content
            .assets
            .get(&id)
            .ok_or_else(|| format!("no media asset {media}"))?;
        if asset.kind != model::MediaKind::Image {
            return Err(format!("{} isn't a picture", asset.name));
        }
        d.content.asset_path(id)
    }

    fn documents(&self) -> Option<switcher::transept::Documents> {
        let sh = self.server.upgrade()?;
        let d = sh.data();
        Some(switcher::transept::Documents {
            scenes: d.content.transept_scenes.clone(),
            titles: d.content.transept_titles.clone(),
        })
    }

    fn write_documents(
        &self,
        changes: Vec<switcher::transept::DocChange>,
    ) -> Result<(), protocol::ApiError> {
        use protocol::{ApiError, ErrorCode};
        use showdocs::{DocKind, DocOp};
        let sh = self
            .server
            .upgrade()
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the server is stopping"))?;
        let rt = tokio::runtime::Handle::try_current().map_err(|_| {
            ApiError::new(ErrorCode::Internal, "Transept's documents: no runtime here")
        })?;
        for c in changes {
            let d = sh.data();
            let (kind, id, doc, exists) = match c {
                switcher::transept::DocChange::Scene(id, doc) => {
                    let exists = d.content.transept_scenes.iter().any(|x| x.id == id);
                    let doc = doc.map(|x| serde_json::to_value(x).unwrap_or_default());
                    (DocKind::TranseptScene, id, doc, exists)
                }
                switcher::transept::DocChange::Title(id, doc) => {
                    let exists = d.content.transept_titles.iter().any(|x| x.id == id);
                    let doc = doc.map(|x| serde_json::to_value(x).unwrap_or_default());
                    (DocKind::TranseptTitle, id, doc, exists)
                }
            };
            let uuid: uuid::Uuid = id
                .parse()
                .map_err(|_| ApiError::invalid("id", "a Transept document's ID is a UUID"))?;
            let op = match (doc, exists) {
                (Some(body), true) => DocOp::Update {
                    kind,
                    id: uuid,
                    body,
                    if_match: None,
                },
                (Some(body), false) => DocOp::Create(kind, body),
                (None, true) => DocOp::Delete {
                    kind,
                    id: uuid,
                    if_match: None,
                },
                (None, false) => continue,
            };
            // On a thread of its own: the caller may be any thread (blocking it is the point).
            std::thread::scope(|s| {
                s.spawn(|| self.write_one(&sh, &rt, op))
                    .join()
                    .unwrap_or_else(|_| {
                        Err(ApiError::new(
                            ErrorCode::Internal,
                            "writing a Transept document failed",
                        ))
                    })
            })?;
        }
        Ok(())
    }

    fn desk(&self) -> Option<Arc<dyn switcher::Desk>> {
        let sh = self.server.upgrade()?;
        Some(Arc::new(DeskMix(sh.cantor.here()?.clone())))
    }
}
