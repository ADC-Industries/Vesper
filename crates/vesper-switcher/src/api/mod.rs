//! `/transept…`: Vesper Transept's routes and sockets, and `/streaming…` and `/recording/…`
//! (recording and streaming a Vesper screen), as the apps reach them. Nobody is
//! checked here: the server checks who asks and what they may do
//! ([`crate::access`]), then passes the request on, naming who asks in the header
//! [`vesper_core::passed::CALLER_HEADER`] ([`Caller`]); a request without it is refused. An
//! open socket ends when the server says its caller may no longer have it ([`Sockets::end`]).
//! Each module's docs list its routes, with who may use them.

mod cameras;
mod captions;
mod library;
mod rundowns;
mod screens;
mod sound;
mod streams;
mod thumbs;
mod vertical;
mod video;

use crate::{Service, access};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router, middleware};
use protocol::{ApiError, ErrorCode};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use vesper_core::http::{ApiResult, Error, err, ok, parse_body};
use vesper_core::passed::{Caller, Keep, Open, Sockets, named_only};

/// Something made: `201` with it.
type Made<T> = Result<(StatusCode, Json<T>), Error>;

/// Something removed: `204`.
type Gone = Result<StatusCode, Error>;

/// The switcher's routes and its open sockets.
#[derive(Clone)]
pub struct Api {
    service: Arc<Service>,
    sockets: Sockets,
}

impl Api {
    /// `service`'s routes; its sockets end with `stop` and are pinged every `ping`.
    pub fn new(service: Arc<Service>, stop: watch::Receiver<bool>, ping: Duration) -> Api {
        Api {
            service,
            sockets: Sockets::new(stop, ping),
        }
    }

    /// The switcher whose routes these are.
    pub fn service(&self) -> &Arc<Service> {
        &self.service
    }

    /// The open sockets.
    pub fn sockets(&self) -> &Sockets {
        &self.sockets
    }

    /// The routes, each as under `/api/v1` ([`access::ROUTES`]).
    pub fn router(&self) -> Router {
        Router::new()
            .merge(cameras::routes())
            .merge(library::routes())
            .merge(rundowns::routes())
            .merge(captions::routes())
            .merge(thumbs::routes())
            .merge(vertical::routes())
            .merge(sound::routes())
            .merge(streams::routes())
            .merge(screens::routes())
            .merge(video::routes())
            .layer(middleware::from_fn(named_only))
            .with_state(self.clone())
    }

    /// Runs `f` on the switcher off the async threads.
    async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Service) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, Error> {
        let s = self.service.clone();
        tokio::task::spawn_blocking(move || f(&s))
            .await
            .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())))
            .map_err(Error)
    }

    /// [`Api::call`], answered as JSON.
    async fn run<T: serde::Serialize + Send + 'static>(
        &self,
        f: impl FnOnce(&Service) -> Result<T, ApiError> + Send + 'static,
    ) -> ApiResult<T> {
        ok(self.call(f).await?)
    }

    /// [`Api::call`] that makes something.
    async fn made<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Service) -> Result<T, ApiError> + Send + 'static,
    ) -> Made<T> {
        Ok((StatusCode::CREATED, Json(self.call(f).await?)))
    }

    /// [`Api::call`] that removes something.
    async fn gone(
        &self,
        f: impl FnOnce(&Service) -> Result<(), ApiError> + Send + 'static,
    ) -> Gone {
        self.call(f).await?;
        Ok(StatusCode::NO_CONTENT)
    }
}

/// The ID the server gave what `who` makes.
fn new_id(who: Caller) -> Result<String, Error> {
    who.new_id.ok_or_else(|| {
        err(
            ErrorCode::BadRequest,
            "the ID of what is made isn't said: the server gives it",
        )
    })
}
