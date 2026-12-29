//! Requests one of Vesper's programs passes on to another: the sound desk's (`vesper-desk`)
//! and the switcher's (`vesper-switcher`) routes trust whoever calls them. The server checks
//! who asks and what they may do ([`Need`] says what a request needs), then passes the request
//! on, naming who asks in the header [`CALLER_HEADER`] ([`Caller`]); a request without it is
//! refused ([`named_only`]). An open socket ends when the server says its caller may no longer
//! have it ([`Sockets::end`]).

use crate::http::{Error, err};
use crate::lock;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use protocol::{ErrorCode, SiteRole};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, watch};
use tokio::time::MissedTickBehavior;

/// The header that names who asks ([`Caller`], as JSON). The server sets it on every request
/// it passes on, whatever the app sent.
pub const CALLER_HEADER: &str = "x-vesper-caller";

/// The close code of a socket whose caller may no longer have it (as the server's own).
pub const CLOSE_UNAUTHORIZED: u16 = 4003;

/// What a request needs of whoever asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    /// Nothing more than what let the caller this far: a paired client, or on the few routes
    /// open to anybody a proof in the request itself, which the program checks.
    Nothing,
    /// At least `role`, a refusal audited as `action` with `detail`.
    Role {
        role: SiteRole,
        action: &'static str,
        detail: Value,
        /// The outcome is audited too.
        audited: bool,
    },
}

/// Who asks, as the server found out and checked. (The names are empty where the request needs
/// no role: nothing it does names anybody.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Caller {
    /// Who a marker is by: the signed-in user, else the PC.
    pub by: String,
    /// The PC (who deleted a recording).
    pub client: String,
    /// Where the request came from (a phone's wrong pairing codes count per address).
    pub address: IpAddr,
    /// The address the caller reached the server by, for a phone's pairing code.
    pub server: String,
    /// The number the server gave this socket, to end it by ([`Sockets::end`]).
    pub socket: Option<String>,
    /// The ID of what the request makes, if it makes something: given by the server, so that
    /// its audit names it.
    #[serde(default)]
    pub new_id: Option<String>,
    /// The caller was let through for Transept's titles only: refused should the input be, or
    /// have become, anything else.
    #[serde(default)]
    pub titles_only: bool,
}

impl Caller {
    /// As the header's value.
    pub fn header(&self) -> HeaderValue {
        // JSON writes control characters as escapes, so its UTF-8 bytes are a header's.
        let json = serde_json::to_vec(self).unwrap_or_default();
        HeaderValue::from_bytes(&json).unwrap_or(HeaderValue::from_static(""))
    }

    /// Who a request's headers name.
    pub fn of(headers: &HeaderMap) -> Option<Caller> {
        serde_json::from_slice(headers.get(CALLER_HEADER)?.as_bytes()).ok()
    }
}

fn nobody() -> Error {
    err(
        ErrorCode::BadRequest,
        "who asks isn't said: this program is asked through its server",
    )
}

impl<S: Sync> FromRequestParts<S> for Caller {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Caller, Error> {
        Caller::of(&parts.headers).ok_or_else(nobody)
    }
}

/// A layer: every request says who asks, those that make no use of it too.
pub async fn named_only(req: Request, next: Next) -> Response {
    if Caller::of(req.headers()).is_none() {
        return nobody().into_response();
    }
    next.run(req).await
}

/// A program's open sockets, by the number the server gave each.
#[derive(Clone)]
pub struct Sockets {
    /// The program stops: every socket ends.
    stop: watch::Receiver<bool>,
    /// How often a socket is pinged; one that answers nothing three times as long is dropped.
    ping: Duration,
    /// Each open one, and what ends it.
    open: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
}

impl Sockets {
    /// None open; all of them end with `stop`, pinged every `ping`.
    pub fn new(stop: watch::Receiver<bool>, ping: Duration) -> Sockets {
        Sockets {
            stop,
            ping,
            open: Arc::default(),
        }
    }

    /// How often a socket is pinged.
    pub fn ping(&self) -> Duration {
        self.ping
    }

    /// Whether the socket the server numbered `id` is open.
    pub fn is_open(&self, id: &str) -> bool {
        lock(&self.open).contains_key(id)
    }

    /// Closes the socket the server numbered `id` ([`CLOSE_UNAUTHORIZED`]: its caller may no
    /// longer have it); `false` when none is open.
    pub fn end(&self, id: &str) -> bool {
        let ends = lock(&self.open).get(id).cloned();
        if let Some(e) = &ends {
            e.notify_one();
        }
        ends.is_some()
    }

    /// The socket `who` asked for is open from now on.
    pub fn open(&self, who: &Caller) -> Open {
        let ends = Arc::new(Notify::new());
        if let Some(id) = &who.socket {
            lock(&self.open).insert(id.clone(), ends.clone());
        }
        Open {
            sockets: self.clone(),
            id: who.socket.clone(),
            ends,
        }
    }
}

/// An open socket, under the number the server gave it; dropped, it is closed.
pub struct Open {
    sockets: Sockets,
    id: Option<String>,
    ends: Arc<Notify>,
}

impl Open {
    /// Nothing more goes over it: it isn't one of the open sockets any more.
    fn over(&self) {
        if let Some(id) = &self.id {
            lock(&self.sockets.open).remove(id);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.over();
    }
}

/// What a socket's loop does besides its own work: the stop, pings, the server ending it.
pub struct Keep {
    /// Which socket, for the log.
    what: &'static str,
    open: Open,
    stop: watch::Receiver<bool>,
    alive: tokio::time::Interval,
    last_heard: Instant,
}

/// What came up for a socket ([`Keep::turn`]).
pub enum Turn {
    Nothing,
    Ping,
    /// It ends: the program stops, or its client stopped answering.
    End,
    /// Its caller may no longer have it.
    Refused,
}

impl Keep {
    /// Keeps `open`, called `what` in the log.
    pub fn new(what: &'static str, open: Open) -> Keep {
        let mut alive = tokio::time::interval(open.sockets.ping);
        alive.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Keep {
            what,
            stop: open.sockets.stop.clone(),
            open,
            alive,
            last_heard: Instant::now(),
        }
    }

    /// The program stops.
    pub fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    /// The client said something.
    pub fn heard(&mut self) {
        self.last_heard = Instant::now();
    }

    /// Waits for the next thing (may be dropped while it waits: nothing is lost).
    pub async fn turn(&mut self) -> Turn {
        tokio::select! {
            r = self.stop.changed() => {
                if r.is_err() || *self.stop.borrow() { Turn::End } else { Turn::Nothing }
            }
            _ = self.alive.tick() => {
                if self.last_heard.elapsed() >= self.open.sockets.ping * 3 {
                    tracing::info!("{} client stopped answering: dropped", self.what);
                    Turn::End
                } else {
                    Turn::Ping
                }
            }
            _ = self.open.ends.notified() => Turn::Refused,
        }
    }

    /// The caller may no longer have it: it isn't one of the open sockets any more.
    pub fn refused(&self) {
        tracing::info!(
            "a key was revoked or the operator role lost: its {} socket closes",
            self.what
        );
        self.open.over();
    }

    /// Does what `turn` asks for: whether the socket goes on.
    pub async fn act(
        &self,
        turn: Turn,
        sink: &mut SplitSink<WebSocket, Message>,
        stream: &mut SplitStream<WebSocket>,
    ) -> bool {
        match turn {
            Turn::Nothing => true,
            Turn::Ping => sink.send(Message::Ping(Default::default())).await.is_ok(),
            Turn::End => false,
            Turn::Refused => {
                self.refused();
                close(sink, stream, CLOSE_UNAUTHORIZED, NO_LONGER).await;
                false
            }
        }
    }
}

/// Why a socket closes with [`CLOSE_UNAUTHORIZED`].
pub const NO_LONGER: &str = "no longer allowed";

/// How long the other side may take to get and answer a close.
pub const CLOSES: Duration = Duration::from_secs(1);

/// Says why, then reads on until the other side has it: a connection dropped with something
/// unread is reset, and the reason can be lost with it.
pub async fn close(
    sink: &mut SplitSink<WebSocket, Message>,
    stream: &mut SplitStream<WebSocket>,
    code: u16,
    why: &str,
) {
    let frame = CloseFrame {
        code,
        reason: Utf8Bytes::from(why),
    };
    let answered = async {
        if sink.send(Message::Close(Some(frame))).await.is_ok() {
            while let Some(Ok(_)) = stream.next().await {}
        }
    };
    let _ = tokio::time::timeout(CLOSES, answered).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_asks_goes_in_a_header_whatever_the_name() {
        let who = Caller {
            by: "Zoë \"Z\" 田中\n".into(),
            client: "Desk PC".into(),
            address: "2001:db8::1".parse().unwrap(),
            server: "192.0.2.10:48080".into(),
            socket: Some("7".into()),
            new_id: Some("a".into()),
            titles_only: true,
        };
        let mut h = HeaderMap::new();
        assert_eq!(Caller::of(&h), None);
        h.insert(CALLER_HEADER, who.header());
        assert_eq!(Caller::of(&h), Some(who));
        h.insert(CALLER_HEADER, HeaderValue::from_static("{}"));
        assert_eq!(Caller::of(&h), None);
    }
}
