//! The server's side of the desk as a program of its own ([`crate::serve`]): what the server
//! calls itself, the apps' requests and sockets passed on ([`Client::forward`]), and the desk's
//! buses as sound ([`Client::tap_buses`]).
//!
//! The way there is the caller's ([`Way`]): a desk that hangs or is gone never holds up the
//! server. Its answer is then `unavailable`.

use crate::markers::ShowCue;
use crate::serve::{CueSaid, DeskStatus, PhoneAsks, RecordingNow, StreamMeters, StreamMove, Taken};
use crate::stream::TakenBuses;
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::response::Response;
use idn_open_protocol::input::{Input, InputConfig, InputEvent};
use idn_open_protocol::secure::SecureConfig;
use protocol::{ApiError, PatchTranseptSoundLevel, PhoneDesk, TranseptCantorMix};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use vesper_core::way::{Io, QUICK, Way};

/// How long a call may take that joins the site, or stops and starts the desk.
const LONG: Duration = Duration::from_secs(60);

/// The way to the desk in another program. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    way: Way,
}

impl Client {
    /// `connect` opens a connection to where the desk answers now; `headers` go with every
    /// request (the key of the programs' connection).
    pub fn new<F, Fut, S>(connect: F, headers: HeaderMap) -> Client
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::io::Result<S>> + Send + 'static,
        S: Io + 'static,
    {
        Client {
            way: Way::new("Cantor's desk", connect, headers),
        }
    }

    // ---- what the server calls itself ----

    pub async fn status(&self) -> Result<DeskStatus, ApiError> {
        self.way.get("/desk/status").await
    }

    /// What the desk gives phone `id` of the site now, which reached the server at `host`
    /// ([`crate::Cantor::voice_phone`]).
    pub async fn phone(&self, id: &str, host: &str) -> Result<PhoneDesk, ApiError> {
        let body = PhoneAsks {
            id: id.to_owned(),
            host: host.to_owned(),
        };
        self.way.post("/desk/phone", &body, QUICK).await
    }

    /// The recording being made.
    pub async fn recording(&self) -> Result<Option<RecordingNow>, ApiError> {
        self.way.get("/desk/recording").await
    }

    /// Turns Cantor on, or off with a recording finished first.
    pub async fn set_enabled(&self, on: bool) -> Result<DeskStatus, ApiError> {
        self.way.post("/desk/enabled", &on, LONG).await
    }

    /// The show's cue, which happened at `at` ([`crate::Cantor::show_cue`]).
    pub async fn show_cue(&self, cue: ShowCue, at: Instant) -> Result<(), ApiError> {
        let ago_ms = at.elapsed().as_millis() as u64;
        self.way
            .post("/desk/show-cue", &CueSaid { cue, ago_ms }, QUICK)
            .await
    }

    /// The stream mix strip ([`crate::Cantor::stream_view`]).
    pub async fn stream_view(&self, bus: &str) -> Result<Option<TranseptCantorMix>, ApiError> {
        if crate::stream::bus_pair(bus).is_none() {
            return Err(ApiError::invalid(
                "bus",
                format!("{bus} isn't a bus of the desk"),
            ));
        }
        self.way
            .get(&format!("/desk/stream?verticalBus={bus}"))
            .await
    }

    /// A move on it ([`crate::Cantor::stream_level`]).
    pub async fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError> {
        let body = StreamMove {
            id: id.map(str::to_owned),
            patch: patch.clone(),
        };
        self.way.post("/desk/stream", &body, QUICK).await
    }

    /// Each desk channel's meters ([`crate::Cantor::stream_meters`]).
    pub async fn stream_meters(&self) -> Result<Vec<(String, f64, f64)>, ApiError> {
        let db = |v: Option<f64>| v.unwrap_or(f64::NEG_INFINITY);
        let all: StreamMeters = self.way.get("/desk/stream/meters").await?;
        Ok(all
            .into_iter()
            .map(|(id, p, r)| (id, db(p), db(r)))
            .collect())
    }

    /// The outputs carrying each of `buses` ([`crate::Cantor::bus_outputs`]).
    pub async fn bus_outputs(&self, buses: &[String]) -> Result<Option<Vec<[usize; 2]>>, ApiError> {
        self.way.post("/desk/buses/outputs", &buses, QUICK).await
    }

    pub async fn reload_restored(&self) -> Result<(), ApiError> {
        self.way.post("/desk/reload-restored", &(), LONG).await
    }

    pub async fn follow_site(&self) -> Result<(), ApiError> {
        self.way.post("/desk/follow-site", &(), LONG).await
    }

    pub async fn follow_library(&self) -> Result<(), ApiError> {
        self.way.post("/desk/follow-library", &(), QUICK).await
    }

    pub async fn look_again(&self) -> Result<(), ApiError> {
        self.way.post("/desk/look-again", &(), LONG).await
    }

    /// Whether the app's socket numbered `id` ([`crate::api::Caller::socket`]) is open.
    pub async fn socket_open(&self, id: &str) -> Result<bool, ApiError> {
        self.way.get(&format!("/desk/sockets/{id}")).await
    }

    /// Closes it: its caller may no longer have it. `false`: none is open.
    pub async fn end_socket(&self, id: &str) -> Result<bool, ApiError> {
        self.way
            .post(&format!("/desk/sockets/{id}/end"), &(), QUICK)
            .await
    }

    // ---- the buses' sound ----

    /// The desk's `buses` as sound in this program, received from the desk's IDN source on this
    /// machine (shared memory). `f` gets each block as [`crate::Cantor::tap_buses`]'s does, on
    /// a thread of the tap's own. `secure`: the machine's encryption when the desk sends with
    /// it (its IDN Node's).
    pub async fn tap_buses(
        &self,
        buses: &[String],
        secure: Option<SecureConfig>,
        f: impl Fn(&[[&[f32]; 2]], u32) + Send + 'static,
    ) -> Result<RemoteTap, ApiError> {
        let Taken { taken, port } = self.way.post("/desk/buses/take", &buses, QUICK).await?;
        let pairs = channels_of(&taken.outputs);
        let tap = open_tap(&taken, port, secure).and_then(|input| {
            let life = Arc::new(Life::default());
            let l = life.clone();
            std::thread::Builder::new()
                .name("desk-buses".into())
                .spawn(move || receive(&input, &pairs, &l, &f))
                .map_err(|e| e.to_string())?;
            Ok(life)
        });
        match tap {
            Ok(life) => Ok(RemoteTap {
                buses: taken.buses.clone(),
                outputs: taken.outputs.clone(),
                taken,
                client: self.clone(),
                life,
            }),
            Err(e) => {
                let _: Result<(), _> = self.way.post("/desk/buses/free", &taken, QUICK).await;
                Err(self.way.away(e))
            }
        }
    }

    /// Passes an app's request on (`/api/v1/cantor…`, [`Way::forward`]).
    pub async fn forward(&self, req: Request) -> Response {
        self.way.forward(req).await
    }
}

/// Without a block for this long the desk is taken for stopped: it sends its output all the
/// time while it runs.
const SILENT: Duration = Duration::from_secs(1);

/// How long the first block may take.
const FIRST: Duration = Duration::from_secs(5);

struct Life {
    start: Instant,
    stop: AtomicBool,
    /// When a block last came, ms after `start` (0: none yet).
    heard: AtomicU64,
}

impl Default for Life {
    fn default() -> Life {
        Life {
            start: Instant::now(),
            stop: AtomicBool::new(false),
            heard: AtomicU64::new(0),
        }
    }
}

impl Life {
    fn alive(&self) -> bool {
        let limit = match self.heard.load(Ordering::Relaxed) {
            0 => FIRST,
            ms => Duration::from_millis(ms) + SILENT,
        };
        self.start.elapsed() < limit
    }
}

/// The channels of the desk's IDN source that carry `outputs`: the desk counts its outputs
/// from 1, IDN a source's channels from 0.
fn channels_of(outputs: &[[usize; 2]]) -> Vec<[u16; 2]> {
    outputs.iter().map(|p| p.map(|o| (o - 1) as u16)).collect()
}

/// Where in a block source channel `ch` is: `held`, the source channels the block holds
/// (`None`: every one, in order).
fn place(held: Option<&[u16]>, ch: u16) -> Option<usize> {
    match held {
        Some(l) => l.iter().position(|c| *c == ch),
        None => Some(ch.into()),
    }
}

fn open_tap(taken: &TakenBuses, port: u16, secure: Option<SecureConfig>) -> Result<Input, String> {
    let channels = channels_of(&taken.outputs).into_iter().flatten().collect();
    Input::open(InputConfig {
        receiver_name: "Vesper".into(),
        receive_video: false,
        audio_channels: Some(channels),
        secure,
        // One that is lost is opened anew: a desk that starts again may be on another port.
        reconnect: false,
        ..InputConfig::new(&format!("127.0.0.1:{port}"))
    })
    .map_err(|e| e.to_string())
}

fn receive(input: &Input, pairs: &[[u16; 2]], life: &Life, f: &impl Fn(&[[&[f32]; 2]], u32)) {
    let mut warned = false;
    while !life.stop.load(Ordering::Relaxed) {
        match input.recv(Duration::from_millis(100)) {
            Some(InputEvent::Audio(a)) => {
                let ms = life.start.elapsed().as_millis().max(1) as u64;
                life.heard.store(ms, Ordering::Relaxed);
                let held = a.source_channels();
                let ch = |c: u16| {
                    place(held.as_deref(), c)
                        .and_then(|i| a.channels.get(i))
                        .map_or(&[][..], |c| &c[..])
                };
                let got: Vec<[&[f32]; 2]> = pairs.iter().map(|p| p.map(ch)).collect();
                f(&got, a.header.sample_rate);
            }
            Some(InputEvent::Error(e)) if !warned => {
                warned = true;
                tracing::warn!("Cantor's buses: {e}");
            }
            _ => {}
        }
    }
}

/// The desk's buses received in this program ([`Client::tap_buses`]); drop it to stop.
pub struct RemoteTap {
    /// The buses, in the order asked.
    pub buses: Vec<String>,
    /// The desk's outputs (from 1, left and right) each is taken from.
    pub outputs: Vec<[usize; 2]>,
    taken: TakenBuses,
    client: Client,
    life: Arc<Life>,
}

impl RemoteTap {
    /// The desk's sound still comes; else let go of it and tap again.
    pub fn alive(&self) -> bool {
        self.life.alive()
    }

    /// Stops and frees the outputs patched for it. (Dropped without it, or with the server gone
    /// the hard way, they stay patched: the next to take the same buses finds them there.)
    pub async fn release(self) -> Result<(), ApiError> {
        self.life.stop.store(true, Ordering::Relaxed);
        self.client
            .way
            .post("/desk/buses/free", &self.taken, QUICK)
            .await
    }
}

impl Drop for RemoteTap {
    fn drop(&mut self) {
        self.life.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_is_found_in_a_block_of_all_channels_or_some() {
        let channels = channels_of(&[[63, 64], [1, 2]]);
        assert_eq!(channels, [[62, 63], [0, 1]]);
        // The source sent only what was asked, in its own order; or every channel.
        let some = [0, 1, 62, 63];
        assert_eq!(
            channels[0].map(|c| place(Some(&some), c)),
            [Some(2), Some(3)]
        );
        assert_eq!(channels[0].map(|c| place(None, c)), [Some(62), Some(63)]);
        assert_eq!(place(Some(&some), 7), None);
    }
}
