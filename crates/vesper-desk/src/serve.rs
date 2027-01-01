//! The desk as a program of its own: its routes and sockets ([`crate::api`], under `/api/v1` as
//! the apps know them) and what the server calls itself (under `/desk`), on a listener it is
//! given. [`crate::client::Client`] is the other end.
//!
//! The listener is the private connection between the server's programs: whoever reaches it is
//! trusted, so whoever makes it lets nobody else on (the key each request carries is checked
//! there). Who asks for one of the apps' routes comes with the request ([`crate::api::Caller`]).
//!
//! | Route | |
//! |---|---|
//! | `…    /api/v1/cantor…` | [`crate::api`] |
//! | `GET  /desk/status` | [`DeskStatus`] |
//! | `GET  /desk/recording` | [`RecordingNow`] (`null`: it doesn't record) |
//! | `POST /desk/enabled` | `true` or `false`: Cantor turned on, or off with a recording finished first → [`DeskStatus`] |
//! | `POST /desk/show-cue` | [`CueSaid`]: the show's cue, for the automatic markers |
//! | `GET  /desk/stream?verticalBus=B` | the stream mix strip (`null`: the desk doesn't run) |
//! | `POST /desk/stream` | [`StreamMove`]: a strip move |
//! | `GET  /desk/stream/meters` | [`StreamMeters`] |
//! | `POST /desk/buses/outputs` | bus names → the outputs carrying them (`null`: not all are) |
//! | `POST /desk/buses/take` | bus names → [`Taken`]: put on outputs, for a taker of the desk's IDN source |
//! | `POST /desk/buses/free` | [`TakenBuses`]: what was patched for it freed |
//! | `POST /desk/reload-restored` | takes the settings a restore wrote |
//! | `POST /desk/follow-site` | joins or leaves the site as the setting says, opens the phones' port |
//! | `POST /desk/phone` | [`PhoneAsks`] → [`PhoneDesk`]: what the desk gives a phone of the site now |
//! | `GET  /desk/phones/{id}/packs` | WebSocket: that phone's mix page ([`crate::packs`]; the server checked its credential) |
//! | `POST /desk/follow-library` | records into the media library, or no longer |
//! | `POST /desk/look-again` | [`Look`]: tries again what couldn't start as it should |
//! | `GET  /desk/sockets/{id}` | whether a socket of the apps' is open |
//! | `POST /desk/sockets/{id}/end` | closes it: its caller may no longer have it |

use crate::Cantor;
use crate::api::Api;
use crate::markers::ShowCue;
use crate::packs;
use crate::stream::TakenBuses;
use crate::voice::PhoneOnDesk;
use axum::extract::{Path, RawQuery, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::{
    ApiError, CantorStatus, ErrorCode, PatchTranseptSoundLevel, PhoneDesk, TranseptCantorMix,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use vesper_core::http::{ApiResult, Error, ok, query_param};
use vesper_core::passed::Caller;

/// What the server asks the desk again and again, in one answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeskStatus {
    pub status: CantorStatus,
    /// The desk runs.
    pub running: bool,
    /// Its version: grows with every change of the desk (0 while it doesn't run).
    pub version: u64,
    /// A show cue may give a marker now ([`Cantor::auto_markers_wanted`]).
    pub auto_markers: bool,
    /// The desk is recording.
    pub recording: bool,
    /// The recording its soundcheck plays.
    #[serde(default)]
    pub soundcheck: Option<String>,
    /// It wants looking at again ([`Cantor::looks_again`]).
    pub looks_again: bool,
    /// The phones' port while it serves.
    pub phones_port: Option<u16>,
    /// The site's phones it gives a mix or hears now (`None`: the desk doesn't run).
    #[serde(default)]
    pub phones: Option<Vec<PhoneOnDesk>>,
}

impl DeskStatus {
    pub fn of(c: &Cantor) -> DeskStatus {
        DeskStatus {
            status: c.status(),
            running: c.running(),
            version: c.desk_version(),
            auto_markers: c.auto_markers_wanted(),
            recording: c.is_recording(),
            soundcheck: c.soundcheck(),
            looks_again: c.looks_again(),
            phones_port: c.phones_port(),
            phones: c.voice_phones(),
        }
    }
}

/// A phone of the site asks for its session ([`Cantor::voice_phone`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneAsks {
    /// Its id.
    pub id: String,
    /// The address it reached the server by.
    pub host: String,
}

/// The recording being made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingNow {
    pub name: String,
    /// Its length so far.
    pub seconds: f64,
}

impl RecordingNow {
    pub fn of(c: &Cantor) -> Option<RecordingNow> {
        let (name, seconds) = c.recording_now()?;
        Some(RecordingNow { name, seconds })
    }
}

/// A cue of the show and how long ago it was: the two programs' clocks aren't compared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueSaid {
    pub cue: ShowCue,
    pub ago_ms: u64,
}

/// A move on the stream mix strip ([`Cantor::stream_level`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamMove {
    /// `desk:N`, or none for the stream bus's fader.
    pub id: Option<String>,
    pub patch: PatchTranseptSoundLevel,
}

/// Each desk channel's peak and RMS after its fader, dBFS (`null`: no sound at all; JSON has no
/// minus infinity).
pub type StreamMeters = Vec<(String, Option<f64>, Option<f64>)>;

/// Buses taken, and where the desk's IDN source is on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub taken: TakenBuses,
    pub port: u16,
}

/// Everything [`serve`] offers, for a listener that serves a router itself.
pub fn routes(api: &Api) -> Router {
    let desk = Router::new()
        .route("/status", get(status))
        .route("/recording", get(recording))
        .route("/enabled", post(set_enabled))
        .route("/show-cue", post(show_cue))
        .route("/stream", get(stream_view).post(stream_level))
        .route("/stream/meters", get(stream_meters))
        .route("/buses/outputs", post(bus_outputs))
        .route("/buses/take", post(take_buses))
        .route("/buses/free", post(free_buses))
        .route("/reload-restored", post(reload_restored))
        .route("/follow-site", post(follow_site))
        .route("/follow-library", post(follow_library))
        .route("/phone", post(phone))
        .route("/phones/{id}/packs", get(phone_packs))
        .route("/look-again", post(look_again))
        .route("/sockets/{id}", get(socket_open))
        .route("/sockets/{id}/end", post(end_socket))
        .with_state(api.clone());
    Router::new()
        .nest("/desk", desk)
        .nest(protocol::API_PREFIX, api.router())
}

/// Serves `cantor` on `listener` until `stop`, pinging the apps' sockets every `ping`. The desk
/// is the caller's to start and to stop ([`Cantor::start_saved`], [`Cantor::stop`]).
pub async fn serve<L>(
    listener: L,
    cantor: Arc<Cantor>,
    stop: watch::Receiver<bool>,
    ping: Duration,
) -> std::io::Result<()>
where
    L: axum::serve::Listener,
    L::Addr: std::fmt::Debug,
{
    let mut ends = stop.clone();
    let routes = routes(&Api::new(cantor, stop, ping));
    axum::serve(listener, routes)
        .with_graceful_shutdown(async move {
            let _ = ends.wait_for(|s| *s).await;
        })
        .await
}

/// Runs `f` on the desk off the async threads.
async fn run<T: Serialize + Send + 'static>(
    api: &Api,
    f: impl FnOnce(&Arc<Cantor>) -> Result<T, ApiError> + Send + 'static,
) -> ApiResult<T> {
    let c = api.cantor().clone();
    let r = tokio::task::spawn_blocking(move || f(&c))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    ok(r.map_err(Error)?)
}

async fn status(State(api): State<Api>) -> ApiResult<DeskStatus> {
    run(&api, |c| Ok(DeskStatus::of(c))).await
}

async fn recording(State(api): State<Api>) -> ApiResult<Option<RecordingNow>> {
    run(&api, |c| Ok(RecordingNow::of(c))).await
}

async fn set_enabled(State(api): State<Api>, Json(on): Json<bool>) -> ApiResult<DeskStatus> {
    run(&api, move |c| {
        c.set_enabled(on, None)?;
        Ok(DeskStatus::of(c))
    })
    .await
}

async fn show_cue(State(api): State<Api>, Json(b): Json<CueSaid>) -> ApiResult<()> {
    // Taken before it waits for a thread.
    let now = Instant::now();
    let at = now
        .checked_sub(Duration::from_millis(b.ago_ms))
        .unwrap_or(now);
    run(&api, move |c| {
        c.show_cue(&b.cue, at);
        Ok(())
    })
    .await
}

async fn stream_view(
    State(api): State<Api>,
    RawQuery(q): RawQuery,
) -> ApiResult<Option<TranseptCantorMix>> {
    let bus = query_param(q.as_deref(), "verticalBus")
        .unwrap_or(crate::stream::STREAM_BUS)
        .to_owned();
    run(&api, move |c| Ok(c.stream_view(&bus))).await
}

async fn stream_level(State(api): State<Api>, Json(b): Json<StreamMove>) -> ApiResult<()> {
    run(&api, move |c| c.stream_level(b.id.as_deref(), &b.patch)).await
}

async fn stream_meters(State(api): State<Api>) -> ApiResult<StreamMeters> {
    let db = |v: f64| v.is_finite().then_some(v);
    run(&api, move |c| {
        let all = c.stream_meters();
        Ok(all
            .into_iter()
            .map(|(id, p, r)| (id, db(p), db(r)))
            .collect())
    })
    .await
}

async fn bus_outputs(
    State(api): State<Api>,
    Json(buses): Json<Vec<String>>,
) -> ApiResult<Option<Vec<[usize; 2]>>> {
    run(&api, move |c| Ok(c.bus_outputs(&buses))).await
}

async fn take_buses(State(api): State<Api>, Json(buses): Json<Vec<String>>) -> ApiResult<Taken> {
    run(&api, move |c| {
        let (taken, port) = c.take_buses(&buses)?;
        Ok(Taken { taken, port })
    })
    .await
}

async fn free_buses(State(api): State<Api>, Json(taken): Json<TakenBuses>) -> ApiResult<()> {
    run(&api, move |c| {
        c.free_buses(&taken);
        Ok(())
    })
    .await
}

async fn phone(State(api): State<Api>, Json(b): Json<PhoneAsks>) -> ApiResult<PhoneDesk> {
    run(&api, move |c| c.voice_phone(&b.id, &b.host)).await
}

async fn phone_packs(
    State(api): State<Api>,
    who: Caller,
    Path(id): Path<String>,
    ws: WebSocketUpgrade,
) -> Response {
    let open = api.sockets().open(&who);
    let cantor = api.cantor().clone();
    ws.max_message_size(packs::ASK_MAX)
        .on_upgrade(move |socket| packs::connection(cantor, id, socket, open))
}

async fn reload_restored(State(api): State<Api>) -> ApiResult<()> {
    run(&api, |c| {
        c.reload_restored();
        Ok(())
    })
    .await
}

async fn follow_site(State(api): State<Api>) -> ApiResult<()> {
    run(&api, |c| {
        c.follow_site();
        Ok(())
    })
    .await
}

async fn follow_library(State(api): State<Api>) -> ApiResult<()> {
    run(&api, |c| {
        c.follow_library();
        Ok(())
    })
    .await
}

async fn look_again(State(api): State<Api>) -> ApiResult<()> {
    run(&api, |c| {
        c.look_again();
        Ok(())
    })
    .await
}

async fn socket_open(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<bool> {
    ok(api.sockets().is_open(&id))
}

async fn end_socket(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<bool> {
    ok(api.sockets().end(&id))
}
