//! The way to another of Vesper's programs over HTTP ([`Way`]): what the server calls itself
//! ([`Way::get`], [`Way::post`]) and the apps' requests and sockets passed on
//! ([`Way::forward`]).
//!
//! The way there is the caller's: a function that opens a connection to wherever the program
//! answers now, and the headers every request carries (the key). Each call has a connection of
//! its own, so none waits behind another, and a time it may take at most: a program that hangs
//! or is gone never holds up the server. Its answer is then `unavailable`.

use crate::http::Error;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body_util::{BodyExt, Limited};
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use protocol::{ApiError, ErrorCode, ErrorResponse};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

/// How long a connection may take to be made: it is on this machine.
const CONNECT: Duration = Duration::from_secs(3);

/// How long a call that only asks or moves something may take.
pub const QUICK: Duration = Duration::from_secs(5);

/// How long the answer to an app's request may take to begin (the desk looking for plugins
/// again reads every one on the machine).
const FORWARD: Duration = Duration::from_secs(300);

/// The largest answer to a call.
const ANSWER: usize = 16 << 20;

/// A connection to a program.
pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

type Opening = Pin<Box<dyn Future<Output = std::io::Result<Box<dyn Io>>> + Send>>;

/// The way to another program. Cheap to clone.
#[derive(Clone)]
pub struct Way {
    /// What it is, for people ("Cantor's desk").
    what: &'static str,
    connect: Arc<dyn Fn() -> Opening + Send + Sync>,
    headers: HeaderMap,
}

impl Way {
    /// `what` is the program, for people; `connect` opens a connection to where
    /// it answers now; `headers` go with every request (the key of the programs' connection).
    pub fn new<F, Fut, S>(what: &'static str, connect: F, headers: HeaderMap) -> Way
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::io::Result<S>> + Send + 'static,
        S: Io + 'static,
    {
        Way {
            what,
            connect: Arc::new(move || {
                let opening = connect();
                Box::pin(async move { Ok(Box::new(opening.await?) as Box<dyn Io>) })
            }),
            headers,
        }
    }

    /// The program can't be reached, and why.
    pub fn away(&self, why: impl std::fmt::Display) -> ApiError {
        ApiError::new(
            ErrorCode::Unavailable,
            format!(
                "{} can't be reached now ({why}); if it stopped, it is started again by itself",
                self.what
            ),
        )
    }

    /// Passes an app's request on (its path as the app asked it; who asks in its
    /// [`CALLER_HEADER`](crate::passed::CALLER_HEADER)) and gives the program's answer; a
    /// WebSocket's bytes are carried both ways until either side closes. `503` while it can't be
    /// reached.
    pub async fn forward(&self, req: Request) -> Response {
        match self.pass(req).await {
            Ok(r) => r,
            Err(e) => Error(e).into_response(),
        }
    }

    async fn pass(&self, mut req: Request) -> Result<Response, ApiError> {
        let ours = req.extensions_mut().remove::<OnUpgrade>();
        let (parts, body) = req.into_parts();
        let mut to = Request::new(body);
        *to.method_mut() = parts.method;
        *to.uri_mut() = parts.uri;
        *to.headers_mut() = parts.headers;
        let mut res = tokio::time::timeout(FORWARD, self.send(to))
            .await
            .map_err(|_| self.away("it doesn't answer"))??;
        if res.status() == StatusCode::SWITCHING_PROTOCOLS {
            let ours = ours.ok_or_else(|| self.away("it opened a socket nobody asked for"))?;
            let theirs = hyper::upgrade::on(&mut res);
            tokio::spawn(async move {
                let (Ok(ours), Ok(theirs)) = tokio::join!(ours, theirs) else {
                    return;
                };
                let (mut ours, mut theirs) = (TokioIo::new(ours), TokioIo::new(theirs));
                let _ = tokio::io::copy_bidirectional(&mut ours, &mut theirs).await;
            });
        }
        let (parts, body) = res.into_parts();
        let mut answer = Response::new(Body::new(body));
        *answer.status_mut() = parts.status;
        *answer.headers_mut() = parts.headers;
        Ok(answer)
    }

    async fn send(&self, mut req: Request) -> Result<Response<hyper::body::Incoming>, ApiError> {
        let io = tokio::time::timeout(CONNECT, (self.connect)())
            .await
            .map_err(|_| self.away("no connection in time"))?
            .map_err(|e| self.away(e))?;
        let (mut to, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(|e| self.away(e))?;
        tokio::spawn(conn.with_upgrades());
        let h = req.headers_mut();
        for (name, value) in &self.headers {
            h.insert(name, value.clone());
        }
        if !h.contains_key(header::HOST) {
            h.insert(header::HOST, HeaderValue::from_static("vesper"));
        }
        to.send_request(req).await.map_err(|e| self.away(e))
    }

    /// Asks `path`.
    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        self.call(Method::GET, path, Bytes::new(), QUICK).await
    }

    /// Asks `path` with `body`, within `limit` in all.
    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
        limit: Duration,
    ) -> Result<T, ApiError> {
        let body = serde_json::to_vec(body)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        self.call(Method::POST, path, body.into(), limit).await
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Bytes,
        limit: Duration,
    ) -> Result<T, ApiError> {
        let asked = async {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .map_err(|e| self.away(e))?;
            let res = self.send(req).await?;
            let status = res.status();
            let bytes = Limited::new(res.into_body(), ANSWER)
                .collect()
                .await
                .map_err(|e| self.away(e))?
                .to_bytes();
            if !status.is_success() {
                return Err(serde_json::from_slice::<ErrorResponse>(&bytes)
                    .map_or_else(|_| self.away(status), |e| e.error));
            }
            serde_json::from_slice(&bytes).map_err(|e| self.away(e))
        };
        tokio::time::timeout(limit, asked)
            .await
            .unwrap_or_else(|_| Err(self.away("it doesn't answer")))
    }
}
