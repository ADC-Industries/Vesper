//! `/cantor…`: Vesper Cantor's routes and sockets, as the apps reach them. Nobody is checked
//! here: the server checks who asks and what they may do ([`crate::access`]), then passes the
//! request on, naming who asks in the header [`CALLER_HEADER`] ([`Caller`]); a request without
//! it is refused. An open socket ends when the server says its caller may no longer
//! ([`Api::end_socket`]).
//!
//! | Route | |
//! |---|---|
//! | `GET   /cantor` | `CantorState`: the setting, the engine and the desk's state |
//! | `PUT   /cantor` | `PutCantor {enabled, block?}` (admins): saved, the desk started or stopped (or restarted with a new block size) → `CantorState`; `400` a block size not in `CANTOR_BLOCKS` |
//! | `PATCH /cantor` | `PatchCantor {commands}` (the role the commands need) → `CantorState`; `400` a command it doesn't take or the desk refused, `409` while off, `503` while the desk doesn't run |
//! | `GET   /cantor/sources` | `CantorSources`: the IDN audio sources the desk can take, its own receiver and the routes onto it, from the engine's routing data (Config; operators read) |
//! | `GET   /cantor/plugins[?rescan=1]` | the plugins on this machine (`rescan`: admins) |
//! | `GET   /cantor/plugin-params?channel=N&index=I` (or `bus=B`, `fx=K`) | a plugin's parameters |
//! | `GET   /cantor/meters` | WebSocket (operators, the video socket's sign-in): binary meter frames about 20 a second; text `CantorMetersRequest` adds a channel's spectrum |
//! | `GET   /cantor/headphones` | WebSocket (operators, the same sign-in): the desk's headphone bus as binary `TranseptMonitorHeader` + 16-bit stereo PCM chunks, as Transept's monitor; with `?format=idn` no sound but text `CantorHeadphonesMessage`s: the desk's IDN source and the two channels carrying the bus, for a PC that receives it as IDN media |
//! | `GET   /cantor/recordings` | `CantorRecordings`: the desk's multitrack recordings, newest first, the one being made first (`growing`); where new ones go (the media library or the desk's folder) |
//! | `GET   /cantor/peaks?recording=NAME[&track=N][&points=P]` | `CantorPeaks`: a recording's waveform, one track (its channel) or every track together, about `P` points (default 1000); `404` no such recording or track |
//! | `PATCH /cantor/recordings/{name}` | `PatchCantorRecording {title}` (operators): a recording in the media library renamed (its title) → `CantorRecordings`; `409` one in the desk's own folder |
//! | `DELETE /cantor/recordings/{name}` | (operators, audited) a recording in the media library deleted (into its trash) → `CantorRecordings`; `409` while being made or in the soundcheck, or in the desk's own folder |
//! | `POST  /cantor/markers` | `PostCantorMarker {name?, color?, agoMs?}` (operators): a marker in the recording being made, now less `agoMs` → `CantorMarker`; `409` while not recording |
//! | `POST  /cantor/recordings/{name}/markers` | `CantorMarkerChange {at, name?, color?}` (operators): a marker added to a recording → `CantorRecordings`; `400` past its end |
//! | `PATCH /cantor/recordings/{name}/markers/{id}` | `CantorMarkerChange` (operators): renamed, recoloured, moved → `CantorRecordings`; `DELETE` deletes it; `404` no such marker |
//! | `GET   /cantor/surfaces` | `CantorSurfaces` (admins): the control surfaces (Mackie Control over MIDI, OSC over UDP) as set and running, who is on the OSC port (`osc.clients`, `osc.refused`), and this machine's MIDI ports |
//! | `PUT   /cantor/surfaces` | `PutCantorSurfaces {rev?, mackie?, osc?}` (admins, audited): kept and applied to the running desk → `CantorSurfaces`; `400` a setting it can't take; `409` `rev` given and the setting changed since that read |
//! | `GET   /cantor/voice` | `CantorVoice`: the musicians' phones, the talkback channel, its desk channel and sends ([`crate::voice`]) |
//! | `PUT   /cantor/voice/setup` | `PutCantorVoiceSetup` (admins): the talkback channel made or changed in IDN Voice (name, latency mode), its desk channel → `CantorVoice` |
//! | `PUT   /cantor/voice/sends` | `PutCantorVoiceSends` (operators): the phones' channel to aux buses, main, stream (`409` main or stream without `confirm`) → `CantorVoice` |
//! | `POST  /cantor/voice/devices` | (operators) a new phone and its pairing code → `CantorVoicePairing`; `DELETE` removes every phone → `CantorVoice` |
//! | `PATCH /cantor/voice/devices/{id}` | `PatchCantorVoiceDevice` (operators): name, mute, mixes, expiry → `CantorVoice`; `DELETE` removes it |
//! | `POST  /cantor/voice/devices/{id}/archive` | (operators) deactivated (its credential refused, tokens withdrawn), kept → `CantorVoice`; `…/reactivate` the same credential on again → `CantorVoice` (`409` never paired); `…/code` a new pairing code for a pending or archived phone → `CantorVoicePairing` |
//! | `POST  /cantor/voice/enrol` | `CantorVoiceEnrol` (the phone, no key): → `CantorVoiceEnrolled`; `403` a wrong or expired code, `429` too many |
//! | `POST  /cantor/voice/session` | (the phone, `Authorization: Bearer <credential>`) → `CantorVoiceSession`: its tokens (one `iem:a,b,c` desk token for every mix it may use), and where its in-ear receiver reaches the desk (`desk`: the phones' port, the site CA to pin); `401` not a paired phone |
//! | `GET   /cantor/talkback` | WebSocket (operators, the same sign-in; `409` while another PC talks or Cantor is off): the PC sends the talkback microphone as binary chunks of the same shape (1 or 2 channels at 48 kHz), fed on the talkback input, and talk on/off as text (the `talk` command's body, each answered with a `CantorTalkReply`); the socket gone, talk is off |

use crate::access;
use crate::{Cantor, Talker};
use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Path, Query, RawQuery, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    ApiError, CANTOR_METERS_PER_SECOND, CantorMetersRequest, CantorTalkReply, ErrorCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, watch};
use tokio::time::MissedTickBehavior;
use vesper_core::http::{ApiResult, Error, err, ok, parse_body, query_param};
use vesper_core::lock;

/// The header that names who asks ([`Caller`], as JSON). The server sets it on every request
/// it passes on, whatever the app sent.
pub const CALLER_HEADER: &str = "x-vesper-caller";

/// The close code of a socket whose caller may no longer have it (as the server's own).
pub const CLOSE_UNAUTHORIZED: u16 = 4003;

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
    /// The number the server gave this socket, to end it by ([`Api::end_socket`]).
    pub socket: Option<String>,
}

impl Caller {
    /// As the header's value.
    pub fn header(&self) -> HeaderValue {
        // JSON writes control characters as escapes, so its UTF-8 bytes are a header's.
        let json = serde_json::to_vec(self).unwrap_or_default();
        HeaderValue::from_bytes(&json).unwrap_or(HeaderValue::from_static(""))
    }

    fn of(headers: &HeaderMap) -> Option<Caller> {
        serde_json::from_slice(headers.get(CALLER_HEADER)?.as_bytes()).ok()
    }
}

fn nobody() -> Error {
    err(
        ErrorCode::BadRequest,
        "who asks isn't said: the desk is asked through its server",
    )
}

impl<S: Sync> FromRequestParts<S> for Caller {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Caller, Error> {
        Caller::of(&parts.headers).ok_or_else(nobody)
    }
}

/// The desk's routes and its open sockets.
#[derive(Clone)]
pub struct Api {
    cantor: Arc<Cantor>,
    /// The program stops: every socket ends.
    stop: watch::Receiver<bool>,
    /// How often a socket is pinged; one that answers nothing three times as long is dropped.
    ping: Duration,
    /// Each open socket by its number, and what ends it.
    sockets: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
}

impl Api {
    pub fn new(cantor: Arc<Cantor>, stop: watch::Receiver<bool>, ping: Duration) -> Api {
        Api {
            cantor,
            stop,
            ping,
            sockets: Arc::default(),
        }
    }

    /// The desk whose routes these are.
    pub fn cantor(&self) -> &Arc<Cantor> {
        &self.cantor
    }

    /// Whether the socket the server numbered `id` is open.
    pub fn socket_open(&self, id: &str) -> bool {
        lock(&self.sockets).contains_key(id)
    }

    /// Closes the socket the server numbered `id` ([`CLOSE_UNAUTHORIZED`]: its caller may no
    /// longer have it); `false` when none is open.
    pub fn end_socket(&self, id: &str) -> bool {
        let ends = lock(&self.sockets).get(id).cloned();
        if let Some(e) = &ends {
            e.notify_one();
        }
        ends.is_some()
    }

    /// The routes, each as under `/api/v1` ([`access::ROUTES`]).
    pub fn router(&self) -> Router {
        Router::new()
            .route("/cantor", get(state).put(put_setting).patch(run_commands))
            .route("/cantor/sources", get(sources))
            .route("/cantor/plugins", get(plugins))
            .route("/cantor/plugin-params", get(plugin_params))
            .route("/cantor/meters", get(meters))
            .route("/cantor/headphones", get(headphones))
            .route("/cantor/talkback", get(talkback))
            .route("/cantor/recordings", get(recordings))
            .route(
                "/cantor/recordings/{name}",
                patch(recording_rename).delete(recording_delete),
            )
            .route("/cantor/peaks", get(peaks))
            .route("/cantor/markers", post(marker_now))
            .route("/cantor/recordings/{name}/markers", post(marker_add))
            .route(
                "/cantor/recordings/{name}/markers/{id}",
                patch(marker_change).delete(marker_delete),
            )
            .route("/cantor/surfaces", get(surfaces).put(surfaces_put))
            .route("/cantor/voice", get(voice_state))
            .route("/cantor/voice/setup", put(voice_setup))
            .route("/cantor/voice/sends", put(voice_sends))
            .route(
                "/cantor/voice/devices",
                post(voice_add).delete(voice_remove_all),
            )
            .route(
                "/cantor/voice/devices/{id}",
                patch(voice_patch).delete(voice_remove),
            )
            .route("/cantor/voice/devices/{id}/archive", post(voice_archive))
            .route(
                "/cantor/voice/devices/{id}/reactivate",
                post(voice_reactivate),
            )
            .route("/cantor/voice/devices/{id}/code", post(voice_new_code))
            .route("/cantor/voice/enrol", post(voice_enrol))
            .route("/cantor/voice/session", post(voice_session))
            .layer(middleware::from_fn(named_only))
            .with_state(self.clone())
    }

    /// Runs `f` on the desk off the async threads.
    async fn run<T: Serialize + Send + 'static>(
        &self,
        f: impl FnOnce(&Arc<Cantor>) -> Result<T, ApiError> + Send + 'static,
    ) -> ApiResult<T> {
        let c = self.cantor.clone();
        let r = tokio::task::spawn_blocking(move || f(&c))
            .await
            .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
        ok(r.map_err(Error)?)
    }
}

/// Every request says who asks, those that make no use of it too.
async fn named_only(req: Request, next: Next) -> Response {
    if Caller::of(req.headers()).is_none() {
        return nobody().into_response();
    }
    next.run(req).await
}

async fn state(State(api): State<Api>) -> ApiResult<protocol::CantorState> {
    api.run(|c| Ok(c.state())).await
}

async fn put_setting(State(api): State<Api>, body: Bytes) -> ApiResult<protocol::CantorState> {
    let b = access::setting_of(&body).map_err(Error)?;
    api.run(move |c| c.set_enabled(b.enabled, b.block)).await
}

/// The site's audio sources (any paired client may read; operators and admins see Config).
async fn sources(State(api): State<Api>) -> ApiResult<protocol::CantorSources> {
    api.run(|c| Ok(c.sources())).await
}

async fn run_commands(State(api): State<Api>, body: Bytes) -> ApiResult<protocol::CantorState> {
    let (b, _) = access::commands_of(&body).map_err(Error)?;
    api.run(move |c| c.run(&b.commands)).await
}

async fn plugins(State(api): State<Api>, RawQuery(q): RawQuery) -> ApiResult<Value> {
    let rescan = access::rescan(q.as_deref());
    api.run(move |c| c.plugins(rescan)).await
}

async fn plugin_params(State(api): State<Api>, RawQuery(q): RawQuery) -> ApiResult<Value> {
    let q = q.as_deref();
    let num = |name: &str| -> Result<Option<u64>, Error> {
        match query_param(q, name) {
            None => Ok(None),
            Some(s) => s
                .parse::<u64>()
                .map(Some)
                .map_err(|_| Error(ApiError::invalid(name, format!("{name} is a number")))),
        }
    };
    let index =
        num("index")?.ok_or_else(|| Error(ApiError::invalid("index", "the plugin's index")))?;
    let which = match (num("channel")?, query_param(q, "bus"), num("fx")?) {
        (Some(n), None, None) => json!({"channel": n, "index": index}),
        (None, Some(b), None) => {
            let bus = b
                .parse::<u64>()
                .map(Value::from)
                .unwrap_or_else(|_| json!(b));
            json!({"bus": bus, "index": index})
        }
        (None, None, Some(k)) => json!({"fx": k, "index": index}),
        _ => {
            return Err(Error(ApiError::invalid(
                "channel",
                "a channel, a bus or an FX bus (one of them)",
            )));
        }
    };
    api.run(move |c| c.plugin_params(&which)).await
}

async fn recordings(State(api): State<Api>) -> ApiResult<protocol::CantorRecordings> {
    api.run(|c| Ok(c.recordings())).await
}

async fn peaks(
    State(api): State<Api>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<protocol::CantorPeaks> {
    let name = q
        .get("recording")
        .filter(|s| !s.is_empty())
        .cloned()
        .ok_or_else(|| Error(ApiError::invalid("recording", "the recording's name")))?;
    let num = |key: &str| -> Result<Option<u32>, Error> {
        q.get(key)
            .map(|s| {
                s.parse::<u32>()
                    .map_err(|_| Error(ApiError::invalid(key, format!("{key} is a number"))))
            })
            .transpose()
    };
    let track = num("track")?
        .map(|t| u16::try_from(t).map_err(|_| Error(ApiError::invalid("track", "a channel"))))
        .transpose()?;
    let points = num("points")?.unwrap_or(1000);
    api.run(move |c| c.peaks(&name, track, points)).await
}

async fn recording_rename(
    State(api): State<Api>,
    Path(name): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorRecordings> {
    let b: protocol::PatchCantorRecording = parse_body(&body)?;
    api.run(move |c| c.rename_recording(&name, &b.title)).await
}

async fn recording_delete(
    State(api): State<Api>,
    who: Caller,
    Path(name): Path<String>,
) -> ApiResult<protocol::CantorRecordings> {
    api.run(move |c| c.delete_recording(&name, &who.client))
        .await
}

async fn marker_now(
    State(api): State<Api>,
    who: Caller,
    body: Bytes,
) -> ApiResult<protocol::CantorMarker> {
    let b: protocol::PostCantorMarker = parse_body(&body)?;
    api.run(move |c| c.marker_now(&b, &who.by)).await
}

async fn marker_add(
    State(api): State<Api>,
    who: Caller,
    Path(name): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorRecordings> {
    let b: protocol::CantorMarkerChange = parse_body(&body)?;
    api.run(move |c| c.marker_add(&name, &b, &who.by)).await
}

async fn marker_change(
    State(api): State<Api>,
    Path((name, id)): Path<(String, u32)>,
    body: Bytes,
) -> ApiResult<protocol::CantorRecordings> {
    let b: protocol::CantorMarkerChange = parse_body(&body)?;
    api.run(move |c| c.marker_change(&name, id, &b)).await
}

async fn marker_delete(
    State(api): State<Api>,
    Path((name, id)): Path<(String, u32)>,
) -> ApiResult<protocol::CantorRecordings> {
    api.run(move |c| c.marker_delete(&name, id)).await
}

// ---- the sockets --------------------------------------------------------------------------

/// An open socket, under the number the server gave it; dropped, it is closed.
struct Open {
    api: Api,
    id: Option<String>,
    ends: Arc<Notify>,
}

impl Open {
    fn new(api: &Api, who: &Caller) -> Open {
        let ends = Arc::new(Notify::new());
        if let Some(id) = &who.socket {
            lock(&api.sockets).insert(id.clone(), ends.clone());
        }
        Open {
            api: api.clone(),
            id: who.socket.clone(),
            ends,
        }
    }
}

impl Open {
    /// Nothing more goes over it: it isn't one of the open sockets any more.
    fn over(&self) {
        if let Some(id) = &self.id {
            lock(&self.api.sockets).remove(id);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.over();
    }
}

/// What a socket's loop does besides its own work: the stop, pings, the server ending it.
struct Keep {
    /// Which socket, for the log.
    what: &'static str,
    open: Open,
    stop: watch::Receiver<bool>,
    alive: tokio::time::Interval,
    last_heard: Instant,
}

/// What came up for a socket ([`Keep::turn`]).
enum Turn {
    Nothing,
    Ping,
    /// It ends: the program stops, or its client stopped answering.
    End,
    /// Its caller may no longer have it.
    Refused,
}

impl Keep {
    fn new(what: &'static str, open: Open) -> Keep {
        let mut alive = tokio::time::interval(open.api.ping);
        alive.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Keep {
            what,
            stop: open.api.stop.clone(),
            open,
            alive,
            last_heard: Instant::now(),
        }
    }

    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    fn heard(&mut self) {
        self.last_heard = Instant::now();
    }

    /// Waits for the next thing (may be dropped while it waits: nothing is lost).
    async fn turn(&mut self) -> Turn {
        tokio::select! {
            r = self.stop.changed() => {
                if r.is_err() || *self.stop.borrow() { Turn::End } else { Turn::Nothing }
            }
            _ = self.alive.tick() => {
                if self.last_heard.elapsed() >= self.open.api.ping * 3 {
                    tracing::info!("Cantor {} client stopped answering: dropped", self.what);
                    Turn::End
                } else {
                    Turn::Ping
                }
            }
            _ = self.open.ends.notified() => Turn::Refused,
        }
    }

    /// Does what `turn` asks for: whether the socket goes on.
    async fn act(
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
                tracing::info!(
                    "a key was revoked or the operator role lost: its Cantor {} socket closes",
                    self.what
                );
                self.open.over();
                close(sink, stream, CLOSE_UNAUTHORIZED, "no longer allowed").await;
                false
            }
        }
    }
}

/// How long the other side may take to get and answer a close.
const CLOSES: Duration = Duration::from_secs(1);

/// Says why, then reads on until the other side has it: a connection dropped with something
/// unread is reset, and the reason can be lost with it.
async fn close(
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

/// The meters socket: a binary frame about [`CANTOR_METERS_PER_SECOND`] times a second while
/// the desk runs; the client may send a `CantorMetersRequest` (text) to add a channel's
/// spectrum (RTA).
async fn meters(State(api): State<Api>, who: Caller, ws: WebSocketUpgrade) -> Response {
    let open = Open::new(&api, &who);
    ws.on_upgrade(move |socket| meters_connection(api.cantor.clone(), socket, open))
}

async fn meters_connection(cantor: Arc<Cantor>, socket: WebSocket, open: Open) {
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new("meters", open);
    let mut tick = tokio::time::interval(Duration::from_millis(
        1000 / u64::from(CANTOR_METERS_PER_SECOND.max(1)),
    ));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut rta: Option<u16> = None;
    let mut sequence = 0u64;
    if k.stopped() {
        return;
    }
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let (c, seq) = (cantor.clone(), sequence);
                let frame = tokio::task::spawn_blocking(move || c.meters_frame(seq, rta))
                    .await
                    .ok()
                    .flatten();
                sequence += 1;
                if let Some(f) = frame
                    && sink.send(Message::Binary(f.into())).await.is_err()
                {
                    break;
                }
            }
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Text(t))) => {
                    k.heard();
                    match serde_json::from_str::<CantorMetersRequest>(t.as_str()) {
                        Ok(r) => rta = r.rta.filter(|n| *n >= 1),
                        Err(e) => tracing::debug!("Cantor meters: a request not understood: {e}"),
                    }
                }
                Some(Ok(_)) => k.heard(),
            },
            t = k.turn() => if !k.act(t, &mut sink, &mut stream).await { break },
        }
    }
}

/// `GET /cantor/headphones`: the desk's headphone bus for the engineer's PC. The server sends
/// a 10 ms chunk per message while the desk runs; the client sends nothing but pings. A client
/// more than 0.64 s behind (a big transfer sharing the site's link) loses the oldest chunks
/// (the header's `sequence` jumps). With `?format=idn` it sends no sound but where the bus is
/// as IDN media ([`headphones_idn_connection`]).
async fn headphones(
    State(api): State<Api>,
    who: Caller,
    RawQuery(q): RawQuery,
    ws: WebSocketUpgrade,
) -> Response {
    let open = Open::new(&api, &who);
    let cantor = api.cantor.clone();
    if wants_idn(q.as_deref()) {
        return ws.on_upgrade(move |socket| headphones_idn_connection(cantor, socket, open));
    }
    ws.on_upgrade(move |socket| headphones_connection(cantor, socket, open))
}

/// The headphones socket's query asks for IDN media (`format=idn`).
fn wants_idn(query: Option<&str>) -> bool {
    query
        .unwrap_or("")
        .split('&')
        .any(|kv| kv.eq_ignore_ascii_case("format=idn"))
}

/// How often a headphones socket opened as IDN media looks whether the bus moved or a solo
/// came or went.
const IDN_LOOK_EVERY: Duration = Duration::from_millis(250);

/// The headphones socket opened as IDN media (`format=idn`): no chunks; the desk's IDN source
/// and the bus's two channels at once and again whenever that changes, as text
/// ([`protocol::CantorHeadphonesMessage`], from [`Cantor::headphones_idn`]). Counted while
/// open ([`crate::monitor::IdnListen`]).
async fn headphones_idn_connection(cantor: Arc<Cantor>, socket: WebSocket, open: Open) {
    let _listen = cantor.listen_idn();
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new("headphones (IDN)", open);
    if k.stopped() {
        return;
    }
    let mut look = tokio::time::interval(IDN_LOOK_EVERY);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut sent: Option<protocol::CantorHeadphonesMessage> = None;
    loop {
        tokio::select! {
            _ = look.tick() => {
                let now = cantor.headphones_idn();
                if sent.as_ref() != Some(&now) {
                    let text = serde_json::to_string(&now).unwrap_or_default();
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                    sent = Some(now);
                }
            }
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => k.heard(),
            },
            t = k.turn() => if !k.act(t, &mut sink, &mut stream).await { break },
        }
    }
}

async fn headphones_connection(cantor: Arc<Cantor>, socket: WebSocket, open: Open) {
    use tokio::sync::broadcast::error::RecvError;
    let mut chunks = cantor.headphones();
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new("headphones", open);
    if k.stopped() {
        return;
    }
    loop {
        tokio::select! {
            c = chunks.recv() => match c {
                Ok(c) => {
                    if sink.send(Message::Binary(c.as_slice().to_vec().into())).await.is_err() {
                        break;
                    }
                }
                // Fell more than the queue (`QUEUE_MS`) behind: the oldest are gone, it goes
                // on with the newest kept (the header's `sequence` jumps).
                Err(RecvError::Lagged(n)) => {
                    tracing::debug!(
                        "Cantor headphones socket over {} ms behind: {n} chunks lost",
                        crate::monitor::QUEUE_MS
                    );
                    continue;
                }
                Err(RecvError::Closed) => break,
            },
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => k.heard(),
            },
            t = k.turn() => if !k.act(t, &mut sink, &mut stream).await { break },
        }
    }
}

/// `GET /cantor/talkback`: the engineer's talkback microphone from the PC. One PC at a time:
/// `409` while another one is connected or Cantor is off. Each binary message is a chunk (a
/// `TranseptMonitorHeader` with 1 or 2 channels at 48 kHz, then 16-bit PCM) fed on the
/// talkback input; a chunk that isn't one closes the socket (`1003`). Whether it is heard, and
/// where, is the `talk` command's, which the PC sends here as text (the command's body): run
/// in the socket's order (a quick tap's on and off never pass each other), each answered with
/// a [`CantorTalkReply`]. The socket gone, talk is turned off ([`Talker`]).
async fn talkback(State(api): State<Api>, who: Caller, ws: WebSocketUpgrade) -> Response {
    let talker = match api.cantor.claim_talker() {
        Ok(t) => t,
        Err(e) => return Error(e).into_response(),
    };
    let open = Open::new(&api, &who);
    ws.max_message_size(protocol::CANTOR_TALKBACK_MAX_CHUNK)
        .on_upgrade(move |socket| talkback_connection(api.cantor.clone(), socket, open, talker))
}

async fn talkback_connection(cantor: Arc<Cantor>, socket: WebSocket, open: Open, talker: Talker) {
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new("talkback", open);
    if k.stopped() {
        return;
    }
    let talker = Arc::new(talker);
    loop {
        tokio::select! {
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Binary(b))) => {
                    k.heard();
                    if let Err(e) = cantor.talk_chunk(&talker, &b) {
                        tracing::info!("Cantor talkback: {e}: the socket closes");
                        close(&mut sink, &mut stream, 1003, &e).await;
                        break;
                    }
                }
                Some(Ok(Message::Text(t))) => {
                    k.heard();
                    let reply = talk_message(&cantor, &talker, t.as_str()).await;
                    let text = serde_json::to_string(&reply).unwrap_or_else(|_| "{}".into());
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Some(Ok(_)) => k.heard(),
            },
            t = k.turn() => if !k.act(t, &mut sink, &mut stream).await { break },
        }
    }
    drop(talker);
}

/// Runs a `talk` text message from the talking PC (off the async threads, waited for, so the
/// socket's messages keep their order).
async fn talk_message(cantor: &Arc<Cantor>, talker: &Arc<Talker>, text: &str) -> CantorTalkReply {
    let body: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            return CantorTalkReply {
                error: Some(format!("talk: not JSON: {e}")),
            };
        }
    };
    let (c, t) = (cantor.clone(), talker.clone());
    let r = tokio::task::spawn_blocking(move || c.talk(&t, &body))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    CantorTalkReply {
        error: r.err().map(|e| e.message),
    }
}

// ---- the musicians' phones ([`crate::voice`]) -----------------------------------------------

async fn voice_state(State(api): State<Api>) -> ApiResult<protocol::CantorVoice> {
    api.run(|c| Ok(c.voice_state())).await
}

async fn surfaces(State(api): State<Api>) -> ApiResult<protocol::CantorSurfaces> {
    api.run(|c| Ok(c.surfaces())).await
}

async fn surfaces_put(State(api): State<Api>, body: Bytes) -> ApiResult<protocol::CantorSurfaces> {
    let b: protocol::PutCantorSurfaces = parse_body(&body)?;
    api.run(move |c| c.set_surfaces(&b)).await
}

async fn voice_setup(State(api): State<Api>, body: Bytes) -> ApiResult<protocol::CantorVoice> {
    let b: protocol::PutCantorVoiceSetup = parse_body(&body)?;
    api.run(move |c| c.voice_setup(&b)).await
}

async fn voice_sends(State(api): State<Api>, body: Bytes) -> ApiResult<protocol::CantorVoice> {
    let b: protocol::PutCantorVoiceSends = parse_body(&body)?;
    api.run(move |c| c.voice_sends(&b)).await
}

async fn voice_add(State(api): State<Api>, who: Caller) -> ApiResult<protocol::CantorVoicePairing> {
    api.run(move |c| c.voice_add(&who.server)).await
}

async fn voice_patch(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorVoice> {
    let b: protocol::PatchCantorVoiceDevice = parse_body(&body)?;
    api.run(move |c| c.voice_patch(&id, &b)).await
}

async fn voice_remove(
    State(api): State<Api>,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoice> {
    api.run(move |c| c.voice_remove(&id)).await
}

async fn voice_remove_all(State(api): State<Api>) -> ApiResult<protocol::CantorVoice> {
    api.run(|c| c.voice_remove_all()).await
}

async fn voice_archive(
    State(api): State<Api>,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoice> {
    api.run(move |c| c.voice_archive(&id)).await
}

async fn voice_reactivate(
    State(api): State<Api>,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoice> {
    api.run(move |c| c.voice_reactivate(&id)).await
}

async fn voice_new_code(
    State(api): State<Api>,
    who: Caller,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoicePairing> {
    api.run(move |c| c.voice_new_code(&id, &who.server)).await
}

/// The phone's enrolment: no key (the pairing code is the proof); wrong codes counted per
/// address.
async fn voice_enrol(
    State(api): State<Api>,
    who: Caller,
    body: Bytes,
) -> ApiResult<protocol::CantorVoiceEnrolled> {
    let b: protocol::CantorVoiceEnrol = parse_body(&body)?;
    api.run(move |c| c.voice_enrol(who.address, &b)).await
}

/// The phone's tokens, for its credential (`Authorization: Bearer vcv1.…`).
async fn voice_session(
    State(api): State<Api>,
    who: Caller,
    headers: HeaderMap,
) -> ApiResult<protocol::CantorVoiceSession> {
    let credential = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    api.run(move |c| c.voice_session(&credential, &who.server))
        .await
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
        };
        let mut h = HeaderMap::new();
        assert_eq!(Caller::of(&h), None);
        h.insert(CALLER_HEADER, who.header());
        assert_eq!(Caller::of(&h), Some(who));
        h.insert(CALLER_HEADER, HeaderValue::from_static("{}"));
        assert_eq!(Caller::of(&h), None);
    }

    #[test]
    fn the_headphones_socket_takes_format_idn_from_its_query() {
        assert!(wants_idn(Some("format=idn")));
        assert!(wants_idn(Some("session=abc&format=idn")));
        assert!(wants_idn(Some("format=IDN&token=x")));
        assert!(!wants_idn(Some("session=abc")));
        assert!(!wants_idn(Some("format=pcm")));
        assert!(!wants_idn(Some("xformat=idn")));
        assert!(!wants_idn(None));
    }
}
