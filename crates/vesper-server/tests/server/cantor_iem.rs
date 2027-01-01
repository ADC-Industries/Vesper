//! Vesper Cantor's in-ear phones' port (`cantor::iem_port`) on a server running its own site,
//! with IDN's in-ear receiver (`idn_iem::receiver`, what a phone embeds and `idn iem listen`
//! runs) as the phone: a phone's session says where the desk is and which site CA to pin; the
//! receiver follows its mix and hears a level change made in Cantor; one token names every mix
//! the phone may use and the receiver switches between them without reconnecting, but is
//! refused any other mix and every page but the in-ear ones; another scope is refused the
//! port; Talk to a phone (the desk's talkback into its mix) is heard in its mix only, Talk to
//! all in every mix, and no mix changes; an archived phone's tokens stop, and a reactivated
//! one's fresh tokens work. Synthetic audio (a tone on the engineer's talkback input, through
//! the talkback socket) and synthetic names only.
//!
//! The measurement (`#[ignore]`d, run by hand: `cargo nextest run -p vesper-server --test
//! server --run-ignored only cantor_iem::measure`): the in-ear delay from the desk's input to
//! the receiver's output, for each desk block size and transport (the in-ear flow has no
//! latency modes of its own: IDN Voice's modes are the talkback channel's).

use crate::cantor_voice::{local, paired, session, set_up};
use crate::common::*;
use futures_util::SinkExt;
use idn_iem::receiver::{Config as RxConfig, Receiver, Transport, Trust};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

const RATE: f32 = 48_000.0;

/// How late each of the tone's chunks was sent (one test a process).
static TONE_LATE: Mutex<Vec<(Instant, Duration)>> = Mutex::new(Vec::new());

/// The middle, the 90th percentile and the longest of `v`, in ms.
fn times(mut v: Vec<Duration>) -> String {
    if v.is_empty() {
        return "none".into();
    }
    v.sort();
    let ms = |d: Duration| d.as_secs_f32() * 1000.0;
    format!(
        "{:.2}/{:.2}/{:.2}",
        ms(v[v.len() / 2]),
        ms(v[v.len() * 9 / 10]),
        ms(v[v.len() - 1])
    )
}

async fn start_iem(tag: &str) -> (Fixture, RunningServer) {
    let fx = fixture(tag);
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        cantor_phone_port: 0,
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    (fx, server)
}

/// Desk commands through Cantor (as the trusted local machine, an admin).
async fn desk(addr: SocketAddr, commands: Value) -> Resp {
    local(
        addr,
        "PATCH",
        "/api/v1/cantor",
        Some(json!({"commands": commands})),
    )
    .await
}

async fn desk_ok(addr: SocketAddr, commands: Value, what: &str) {
    let r = desk(addr, commands).await;
    assert_eq!(
        r.status,
        200,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
}

/// The desk's settings.
async fn settings(addr: SocketAddr) -> Value {
    local(addr, "GET", "/api/v1/cantor", None).await.json()["desk"]["settings"].clone()
}

/// A paired phone allowed `mixes`: (its id, its credential).
async fn phone(addr: SocketAddr, model: &str, mixes: &[&str]) -> (String, String) {
    let (id, credential) = paired(addr, model).await;
    let r = local(
        addr,
        "PATCH",
        &format!("/api/v1/cantor/voice/devices/{id}"),
        Some(json!({"mixes": mixes})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    (id, credential)
}

/// A phone's session once it says where the desk is (the desk joins the site and the port
/// opens a moment after Cantor is on).
async fn session_with_desk(addr: SocketAddr, credential: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let r = session(addr, credential).await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        let v = r.json();
        if v["desk"].is_object() {
            return v;
        }
        assert!(Instant::now() < deadline, "no desk in the session: {v}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The session's one desk token (for every mix the phone may use).
fn iem_token(s: &Value) -> String {
    s["iemToken"]
        .as_str()
        .unwrap_or_else(|| panic!("no desk token: {s}"))
        .to_string()
}

/// The receiver for `token` (`mix`: asked for by name), the site CA pinned.
async fn receiver(
    s: &Value,
    token: &str,
    mix: Option<&str>,
    transport: Transport,
) -> Result<Receiver, idn_iem::receiver::Error> {
    let cfg = RxConfig {
        desk: s["desk"]["address"].as_str().unwrap().to_string(),
        token: token.to_string(),
        mix: mix.map(str::to_string),
        trust: Some(
            Trust::from_file_bytes(s["desk"]["siteCa"].as_str().unwrap().as_bytes())
                .expect("the site CA"),
        ),
        machine: Some(s["desk"]["machine"].as_str().expect("the desk's").into()),
        transport,
        ..RxConfig::default()
    };
    tokio::task::spawn_blocking(move || Receiver::connect(cfg))
        .await
        .unwrap()
}

/// The phones' port over HTTPS (the certificate not checked here: the receiver pins it).
fn raw(
    port: u16,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (u16, String) {
    let tls = ureq::tls::TlsConfig::builder()
        .disable_verification(true)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let url = format!("https://127.0.0.1:{port}{path}");
    let auth = token.map(|t| format!("Bearer {t}"));
    let r = match method {
        "GET" => {
            let mut q = agent.get(&url);
            if let Some(a) = &auth {
                q = q.header("Authorization", a);
            }
            q.call()
        }
        _ => {
            let mut q = agent
                .post(&url)
                .header("X-IDN-Mixer", "1")
                .header("Content-Type", "application/json");
            if let Some(a) = &auth {
                q = q.header("Authorization", a);
            }
            q.send(body.unwrap_or(json!({})).to_string().as_bytes())
        }
    };
    let mut r = r.expect("the phones' port answers");
    let status = r.status().as_u16();
    (status, r.body_mut().read_to_string().unwrap_or_default())
}

async fn raw_async(
    port: u16,
    method: &'static str,
    path: &'static str,
    token: Option<String>,
    body: Option<Value>,
) -> (u16, String) {
    tokio::task::spawn_blocking(move || raw(port, method, path, token.as_deref(), body))
        .await
        .unwrap()
}

// ---- the tone, into the engineer's talkback input -----------------------------------------------

/// A tone fed on the talkback socket in real time (10 ms chunks): its amplitude settable, and
/// when each chunk went (for the measurement).
struct Tone {
    amp: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    /// (chunk number, when sent, amplitude) of the chunks sent since asked.
    sent: Arc<Mutex<Vec<(u64, Instant, f32)>>>,
    talk: tokio::sync::mpsc::UnboundedSender<Value>,
}

impl Tone {
    async fn start(addr: SocketAddr) -> Tone {
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback"))
                .await
                .expect("the talkback socket");
        let amp = Arc::new(AtomicU32::new(0f32.to_bits()));
        let stop = Arc::new(AtomicBool::new(false));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (talk, mut talks) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let (a, st, se) = (amp.clone(), stop.clone(), sent.clone());
        tokio::spawn(async move {
            let t0 = tokio::time::Instant::now();
            let mut k: u64 = 0;
            let mut phase = 0f32;
            while !st.load(Ordering::Relaxed) {
                while let Ok(t) = talks.try_recv() {
                    let _ = ws.send(Message::Text(t.to_string().into())).await;
                }
                let amp = f32::from_bits(a.load(Ordering::Relaxed));
                let l: Vec<f32> = (0..480)
                    .map(|_| {
                        phase += 2.0 * std::f32::consts::PI * 1000.0 / RATE;
                        if phase > 2.0 * std::f32::consts::PI {
                            phase -= 2.0 * std::f32::consts::PI;
                        }
                        amp * phase.sin()
                    })
                    .collect();
                let chunk = vesper_server::cantor::monitor::chunk(false, 48_000, k, &l, &l);
                if ws.send(Message::Binary(chunk.into())).await.is_err() {
                    break;
                }
                let now = Instant::now();
                let due = (t0 + Duration::from_millis(10 * k)).into_std();
                TONE_LATE
                    .lock()
                    .unwrap()
                    .push((now, now.saturating_duration_since(due)));
                se.lock().unwrap().push((k, now, amp));
                k += 1;
                tokio::time::sleep_until(t0 + Duration::from_millis(10 * k)).await;
            }
            let _ = ws.close(None).await;
        });
        Tone {
            amp,
            stop,
            sent,
            talk,
        }
    }

    fn set(&self, amp: f32) {
        self.amp.store(amp.to_bits(), Ordering::Relaxed);
    }

    /// The `talk` command on the socket (its answer isn't waited for).
    fn talk(&self, body: Value) {
        self.talk.send(body).unwrap();
    }
}

impl Drop for Tone {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

// ---- the listener ------------------------------------------------------------------------------

/// A receiver pulled in real time (5 ms renders, as an audio callback would), each render's
/// peak, RMS and the first sample over a threshold kept.
struct Listener {
    rx: Receiver,
    stop: Arc<AtomicBool>,
    /// (when the render was called, its peak, the first sample index over [`ONSET`]).
    renders: Renders,
    /// (when the render was called, its RMS).
    rms: Arc<Mutex<Vec<(Instant, f32)>>>,
    /// (when the render was called, how long after it was due, how long it took).
    turns: Arc<Mutex<Vec<(Instant, Duration, Duration)>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Each render: when it was called, its peak, the first sample index over [`ONSET`].
type Renders = Arc<Mutex<Vec<(Instant, f32, Option<usize>)>>>;

const ONSET: f32 = 0.05;
const RENDER_FRAMES: usize = 240;

/// [`Listener::steady_level`]: the 90th-percentile render's RMS at most this many times the
/// median's (1 dB).
const STEADY_SPREAD: f32 = 1.12;

/// [`Listener::steady_level`]: the median render's peak over its RMS at most this (a whole
/// sine: 1.41).
const STEADY_CREST: f32 = 1.5;

/// Renders quieter than this (RMS, −60 dB) are left out of [`Listener::level`]: a gap in the
/// flow (the jitter buffer running dry under load), not the level.
const LEVEL_FLOOR: f32 = 0.001;

impl Listener {
    fn start(rx: Receiver) -> Listener {
        let stop = Arc::new(AtomicBool::new(false));
        let renders = Arc::new(Mutex::new(Vec::new()));
        let rms = Arc::new(Mutex::new(Vec::new()));
        let turns = Arc::new(Mutex::new(Vec::new()));
        let (r, st, re, rm) = (rx.clone(), stop.clone(), renders.clone(), rms.clone());
        let tu = turns.clone();
        let thread = std::thread::spawn(move || {
            let mut buf = vec![0f32; 2 * RENDER_FRAMES];
            let t0 = Instant::now();
            let mut n: u32 = 0;
            while !st.load(Ordering::Relaxed) {
                let at = Instant::now();
                r.render(&mut buf);
                let due = t0 + Duration::from_micros(5_000 * u64::from(n));
                tu.lock()
                    .unwrap()
                    .push((at, at.saturating_duration_since(due), at.elapsed()));
                let mut peak = 0f32;
                let mut first = None;
                for (i, f) in buf.chunks(2).enumerate() {
                    let v = f[0].abs().max(f[1].abs());
                    peak = peak.max(v);
                    if first.is_none() && v > ONSET {
                        first = Some(i);
                    }
                }
                let squares: f32 = buf.iter().map(|x| x * x).sum();
                rm.lock()
                    .unwrap()
                    .push((at, (squares / buf.len() as f32).sqrt()));
                re.lock().unwrap().push((at, peak, first));
                n += 1;
                let next = t0 + Duration::from_micros(5_000 * u64::from(n));
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Listener {
            rx,
            stop,
            renders,
            rms,
            turns,
            thread: Some(thread),
        }
    }

    /// The level over the last `over`: the median of the renders' RMS, those under
    /// [`LEVEL_FLOOR`] left out (0: none over it). One loud or quiet render (a codec frame, a
    /// late packet) doesn't move it.
    fn level(&self, over: Duration) -> f32 {
        let (_, v) = self.window(over);
        if v.is_empty() {
            return 0.0;
        }
        v[v.len() / 2]
    }

    /// The renders over the last `over`: how many, and the RMS of those over [`LEVEL_FLOOR`],
    /// sorted.
    fn window(&self, over: Duration) -> (usize, Vec<f32>) {
        let since = Instant::now() - over;
        let rms = self.rms.lock().unwrap();
        let all: Vec<f32> = rms
            .iter()
            .filter(|(t, _)| *t >= since)
            .map(|(_, r)| *r)
            .collect();
        drop(rms);
        let mut v: Vec<f32> = all.iter().copied().filter(|r| *r >= LEVEL_FLOOR).collect();
        v.sort_by(f32::total_cmp);
        (all.len(), v)
    }

    /// The renders over the last `over`, for a message: how many, how many over the floor,
    /// and their RMS at the 10th, 50th and 90th percentiles.
    fn spread(&self, over: Duration) -> String {
        let (n, v) = self.window(over);
        if v.is_empty() {
            return format!("{n} renders, none over the floor");
        }
        let at = |q: usize| v[(v.len() * q / 100).min(v.len() - 1)];
        format!(
            "{n} renders, {} over the floor, RMS p10 {:.4} p50 {:.4} p90 {:.4}, peak/RMS median {:.2}",
            v.len(),
            at(10),
            at(50),
            at(90),
            self.crest(over)
        )
    }

    /// Who was short of time over the last `over`: the tone's sender, the phone's renders (how
    /// late, how long each took: middle/90 %/longest, ms), and what the receiver says.
    fn who(&self, over: Duration) -> String {
        let since = Instant::now() - over;
        let turns = self.turns.lock().unwrap().clone();
        let turns: Vec<_> = turns.into_iter().filter(|(t, _, _)| *t >= since).collect();
        let tone = TONE_LATE.lock().unwrap().clone();
        let tone: Vec<_> = tone.into_iter().filter(|(t, _)| *t >= since).collect();
        format!(
            "{} chunks sent, late {} ms; {} renders, late {} ms, took {} ms; {:?}",
            tone.len(),
            times(tone.iter().map(|x| x.1).collect()),
            turns.len(),
            times(turns.iter().map(|x| x.1).collect()),
            times(turns.iter().map(|x| x.2).collect()),
            self.rx.status()
        )
    }

    /// The median render's peak over its RMS over the last `over`, renders over
    /// [`LEVEL_FLOOR`] (a whole sine: 1.41; one with gaps in it: more).
    fn crest(&self, over: Duration) -> f32 {
        let since = Instant::now() - over;
        let renders = self.renders.lock().unwrap().clone();
        let rms = self.rms.lock().unwrap().clone();
        let mut c: Vec<f32> = renders
            .iter()
            .zip(rms.iter())
            .filter(|((t, _, _), (_, r))| *t >= since && *r >= LEVEL_FLOOR)
            .map(|((_, p, _), (_, r))| p / r)
            .collect();
        if c.is_empty() {
            return 0.0;
        }
        c.sort_by(f32::total_cmp);
        c[c.len() / 2]
    }

    /// The level ([`Listener::level`]) of the first second of steady sound, waited for (at
    /// most `within`): nearly every render over [`LEVEL_FLOOR`], the median within 1 dB of
    /// the louder renders ([`STEADY_SPREAD`]) and the median render a whole sine
    /// ([`STEADY_CREST`]). Seen in calm seconds: every render over the floor, p50 within
    /// 0.1 dB of p90, peak/RMS 1.42. While a loaded machine runs the desk and the flow behind,
    /// the renders come partly filled or concealed (seen: p50 1.5–3.4 dB under p90, peak/RMS
    /// up to 1.56, the level itself up to 18 dB under the calm one); a level read then says
    /// how starved the flow was, not how loud the mix is.
    async fn steady_level(&self, what: &str, within: Duration) -> f32 {
        const OVER: Duration = Duration::from_millis(1000);
        let deadline = Instant::now() + within;
        let mut told = Instant::now() - OVER;
        loop {
            if told.elapsed() >= OVER {
                told = Instant::now();
                eprintln!("{what}: {}; {}", self.spread(OVER), self.who(OVER));
            }
            let (n, v) = self.window(OVER);
            if n >= 100 && !v.is_empty() && v.len() * 10 >= n * 9 {
                let at = |q: usize| v[(v.len() * q / 100).min(v.len() - 1)];
                if at(50) * STEADY_SPREAD >= at(90) && self.crest(OVER) <= STEADY_CREST {
                    return self.level(OVER);
                }
            }
            assert!(
                Instant::now() < deadline,
                "{what}: no second of steady sound within {within:?} ({})",
                self.spread(OVER)
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The loudest render over the last `over`.
    fn peak(&self, over: Duration) -> f32 {
        let since = Instant::now() - over;
        self.renders
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _, _)| *t >= since)
            .map(|(_, p, _)| *p)
            .fold(0f32, f32::max)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.rx.close();
    }
}

/// Waits until `f` holds (looked at every 100 ms), at most `within`.
async fn until(within: Duration, what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !f() {
        assert!(Instant::now() < deadline, "{what}: not within {within:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Cantor on, the phones' talkback set up, mixes `mixes` added, and desk channel 1 "Click"
/// playing the talkback input in the in-ear flow (in no mix yet).
async fn desk_ready(addr: SocketAddr, mixes: &[&str]) {
    set_up(addr, None).await;
    let adds: Vec<Value> = mixes
        .iter()
        .map(|m| json!({"cmd": "iem_mix_add", "body": {"name": m}}))
        .collect();
    desk_ok(addr, json!(adds), "the mixes").await;
    desk_ok(
        addr,
        json!([{"cmd": "channel", "body": {"n": 1, "name": "Click", "source": protocol::CANTOR_TALKBACK_INPUT, "iem": true}}]),
        "the click channel",
    )
    .await;
}

fn peak_db(p: f32) -> f32 {
    20.0 * p.max(1e-7).log10()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_follows_its_mix_and_hears_a_level_change_made_in_cantor() {
    let (_fx, server) = start_iem("cantor-iem-follow").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums", "Keys"]).await;
    desk_ok(
        addr,
        json!([{"cmd": "iem_mix", "body": {"id": "drums", "channels": {"1": {"level_db": 0.0}}}}]),
        "Click in the drums mix",
    )
    .await;
    let (_, credential) = phone(addr, "Drummer's phone", &["drums"]).await;
    let s = session_with_desk(addr, &credential).await;
    // Where and how: the phones' port, the site CA (its fingerprint the site's), the UDP port.
    let d = &s["desk"];
    assert_eq!(
        d["address"],
        format!("127.0.0.1:{}", d["port"].as_u64().unwrap()),
        "{d}"
    );
    assert!(
        d["siteCa"].as_str().unwrap().contains("BEGIN CERTIFICATE"),
        "{d}"
    );
    assert_eq!(d["siteCaFingerprint"].as_str().unwrap().len(), 64, "{d}");
    assert_eq!(d["machine"].as_str().unwrap().len(), 64, "{d}");
    assert_ne!(d["machine"], d["siteCaFingerprint"], "{d}");
    assert!(d["udpPort"].as_u64().is_some(), "{d}");

    let tone = Tone::start(addr).await;
    tone.set(0.5);
    let rx = receiver(&s, &iem_token(&s), None, Transport::Unicast)
        .await
        .expect("the receiver connects with the drums token");
    assert_eq!(rx.mix().map(|m| m.id), Some("drums".to_string()));
    let ears = Listener::start(rx.clone());
    until(Duration::from_secs(10), "the click heard", || {
        ears.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    // Levels: the median render's RMS over a second of steady sound (one peak through the
    // codec and the jitter buffer moved too much in a busy parallel run).
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let before = ears
        .steady_level("the click before", Duration::from_secs(15))
        .await;
    let before_spread = ears.spread(Duration::from_millis(1000));

    // The sound person turns the click down in the drummer's mix, in Cantor.
    desk_ok(
        addr,
        json!([{"cmd": "iem_mix", "body": {"id": "drums", "channels": {"1": {"level_db": -20.0}}}}]),
        "the click down",
    )
    .await;
    until(Duration::from_secs(5), "the phone follows the mix", || {
        rx.mix()
            .and_then(|m| m.channels.get(&1).map(|c| c.level_db))
            .is_some_and(|l| (l + 20.0).abs() < 0.01)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let after = ears
        .steady_level("the click after", Duration::from_secs(15))
        .await;
    let drop_db = peak_db(before) - peak_db(after);
    assert!(
        (17.0..23.0).contains(&drop_db),
        "the click went down {drop_db:.1} dB (RMS {before:.4} → {after:.4}; before: {before_spread}; after: {})",
        ears.spread(Duration::from_millis(1000))
    );
    // The desk lists the phone on its mix, by its site name.
    listed(addr, 1).await;
    let v = local(addr, "GET", "/api/v1/cantor/voice", None)
        .await
        .json();
    assert_eq!(v["devices"][0]["listening"], "drums", "{v}");
    drop(ears);
    drop(tone);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mixs_token_is_refused_another_mix_and_every_other_page() {
    let (_fx, server) = start_iem("cantor-iem-scope").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums", "Keys"]).await;
    let (_, credential) = phone(addr, "Bass phone", &["drums"]).await;
    let s = session_with_desk(addr, &credential).await;
    let port = s["desk"]["port"].as_u64().unwrap() as u16;
    let drums = iem_token(&s);

    // The receiver asking for another mix with it gets the token's own (IDN: "the mix to
    // follow: the token's own with an iem: token"), never the one asked for.
    if let Ok(other) = receiver(&s, &drums, Some("keys"), Transport::Unicast).await {
        assert_ne!(
            other.mix().map(|m| m.id).as_deref(),
            Some("keys"),
            "the drums token took the keys mix"
        );
        other.close();
    }

    let t = Some(drums.clone());
    assert_eq!(
        raw_async(port, "GET", "/api/v1/iem", t.clone(), None)
            .await
            .0,
        200
    );
    assert_eq!(
        raw_async(port, "GET", "/api/v1/state", t.clone(), None)
            .await
            .0,
        200
    );
    let (st, body) = raw_async(
        port,
        "POST",
        "/api/v1/iem_mix",
        t.clone(),
        Some(json!({"id": "drums", "master_db": -3.0})),
    )
    .await;
    assert_eq!(st, 200, "its own mix: {body}");
    let (st, body) = raw_async(
        port,
        "POST",
        "/api/v1/iem_mix",
        t.clone(),
        Some(json!({"id": "keys", "master_db": -3.0})),
    )
    .await;
    assert_eq!(st, 403, "another mix: {body}");
    let keys = settings(addr).await["iem_mixes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "keys")
        .cloned()
        .unwrap();
    assert_ne!(keys["master_db"].as_f64(), Some(-3.0), "{keys}");
    for (m, p, b) in [
        (
            "POST",
            "/api/v1/channel",
            Some(json!({"n": 1, "fader": 0.0})),
        ),
        ("POST", "/api/v1/iem_mix_add", Some(json!({"name": "Mine"}))),
        ("POST", "/api/v1/lock", Some(json!({"on": true}))),
        ("GET", "/api/v1/routing", None),
        ("GET", "/api/v1/audit", None),
        ("GET", "/api/v1/recordings", None),
    ] {
        let (st, body) = raw_async(port, m, p, t.clone(), b).await;
        assert_eq!(st, 403, "{m} {p}: {body}");
    }
    // No token, a forged one, another scope.
    assert_eq!(
        raw_async(port, "GET", "/api/v1/iem", None, None).await.0,
        401
    );
    assert_eq!(
        raw_async(
            port,
            "GET",
            "/api/v1/iem",
            Some("idn1.e30.AAAA".into()),
            None
        )
        .await
        .0,
        401
    );
    let h = server.shared.site.handle().expect("the Site Manager");
    for scope in ["control", "read", "bus:main"] {
        let aud = idn_site_manager::typed::TokenAud {
            engine: "desk".into(),
            machine: None,
        };
        let v = h
            .issue_token("tester", &aud, scope, Some(Duration::from_secs(600)))
            .expect("a token");
        let tok = v["token"].as_str().unwrap().to_string();
        let (st, body) = raw_async(port, "GET", "/api/v1/state", Some(tok), None).await;
        assert_eq!(st, 403, "{scope}: {body}");
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_token_switches_between_the_phones_mixes_without_reconnecting() {
    let (_fx, server) = start_iem("cantor-iem-switch").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums", "Keys", "Vocals"]).await;
    // The click loud in Drums, quiet in Keys; not in Vocals.
    desk_ok(
        addr,
        json!([
            {"cmd": "iem_mix", "body": {"id": "drums", "channels": {"1": {"level_db": 0.0}}}},
            {"cmd": "iem_mix", "body": {"id": "keys", "channels": {"1": {"level_db": -20.0}}}},
        ]),
        "the click in two mixes",
    )
    .await;
    let (_, credential) = phone(addr, "Singer's phone", &["drums", "keys"]).await;
    let s = session_with_desk(addr, &credential).await;
    let port = s["desk"]["port"].as_u64().unwrap() as u16;
    let token = iem_token(&s);
    let tone = Tone::start(addr).await;
    tone.set(0.5);
    let rx = receiver(&s, &token, None, Transport::Unicast)
        .await
        .expect("the receiver connects with the phone's token");
    // Its mixes are the token's, the first played.
    let ids: Vec<String> = rx.mixes().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["drums", "keys"]);
    assert_eq!(rx.mix().map(|m| m.id).as_deref(), Some("drums"));
    let ears = Listener::start(rx.clone());
    until(Duration::from_secs(10), "the click heard in Drums", || {
        ears.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    listed(addr, 1).await;
    // Levels: the median render's RMS over a second of steady sound (single-sample peaks
    // through the codec and the jitter buffer moved too much in a busy parallel run).
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let loud = ears
        .steady_level("the click in Drums", Duration::from_secs(15))
        .await;
    let loud_spread = ears.spread(Duration::from_millis(1000));

    // Switched to Keys: the same session, the sound quieter, the desk shows it on Keys.
    rx.set_mix("keys").expect("switch to keys");
    until(
        Duration::from_secs(5),
        "the desk sees the phone on Keys",
        || rx.mix().is_some_and(|m| m.id == "keys"),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let quiet = ears
        .steady_level("the click in Keys", Duration::from_secs(15))
        .await;
    let down = peak_db(loud) - peak_db(quiet);
    assert!(
        (17.0..23.0).contains(&down),
        "Keys is {down:.1} dB under Drums (RMS {loud:.4} → {quiet:.4}; Drums: {loud_spread}; Keys: {})",
        ears.spread(Duration::from_millis(1000))
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let v = local(addr, "GET", "/api/v1/cantor/voice", None)
            .await
            .json();
        if v["devices"][0]["listening"] == "keys" {
            break;
        }
        assert!(Instant::now() < deadline, "listening: {v}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // A mix it may not use: refused, by the receiver and by the port.
    assert!(rx.set_mix("vocals").is_err(), "the token took Vocals");
    let (st, body) = raw_async(
        port,
        "POST",
        "/api/v1/iem_mix",
        Some(token.clone()),
        Some(json!({"id": "vocals", "master_db": -3.0})),
    )
    .await;
    assert_eq!(st, 403, "Vocals: {body}");
    let (st, body) = raw_async(
        port,
        "POST",
        "/api/v1/iem_mix",
        Some(token.clone()),
        Some(json!({"id": "keys", "master_db": -1.0})),
    )
    .await;
    assert_eq!(st, 200, "Keys, its own: {body}");
    drop(ears);
    drop(tone);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn talk_to_a_phone_is_heard_in_its_mix_only_and_the_mixes_never_change() {
    let (_fx, server) = start_iem("cantor-iem-talk").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums", "Keys"]).await;
    // Each mix holds something else, kept as it is.
    desk_ok(
        addr,
        json!([
            {"cmd": "iem_mix", "body": {"id": "drums", "master_db": -2.0}},
            {"cmd": "iem_mix", "body": {"id": "keys", "master_db": -4.0}},
        ]),
        "the mixes' masters",
    )
    .await;
    let mixes_before = settings(addr).await["iem_mixes"].clone();
    let (drummer, cd) = phone(addr, "Drummer's phone", &["drums"]).await;
    let (_keys, ck) = phone(addr, "Keys phone", &["keys"]).await;
    let sd = session_with_desk(addr, &cd).await;
    let sk = session_with_desk(addr, &ck).await;
    let tone = Tone::start(addr).await;
    tone.set(0.5);
    let ears_d = Listener::start(
        receiver(&sd, &iem_token(&sd), None, Transport::Unicast)
            .await
            .expect("the drummer's receiver"),
    );
    let ears_k = Listener::start(
        receiver(&sk, &iem_token(&sk), None, Transport::Unicast)
            .await
            .expect("the keys receiver"),
    );
    // Both listening (the desk names them on their mixes): silence, the click in no mix.
    listed(addr, 2).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(ears_d.peak(Duration::from_millis(500)) < ONSET);
    assert!(ears_k.peak(Duration::from_millis(500)) < ONSET);

    // Talk to the drummer: the drummer hears the mic, the keys player doesn't.
    tone.talk(json!({"on": true, "devices": [drummer]}));
    until(Duration::from_secs(5), "the drummer hears the talk", || {
        ears_d.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        ears_k.peak(Duration::from_millis(800)) < ONSET,
        "the keys player heard the talk to the drummer"
    );
    // The desk's talkback reaches the drummer's mix alone; no mix changed.
    let st = settings(addr).await;
    assert_eq!(st["talkback"]["to_iem"], true, "{}", st["talkback"]);
    assert_eq!(
        st["talkback"]["iem_mixes"],
        json!(["drums"]),
        "{}",
        st["talkback"]
    );
    assert_eq!(st["iem_mixes"], mixes_before);

    // Released: silence again.
    tone.talk(json!({"on": false}));
    until(Duration::from_secs(5), "the talk ends", || {
        ears_d.peak(Duration::from_millis(300)) < ONSET
    })
    .await;
    assert_eq!(settings(addr).await["iem_mixes"], mixes_before);

    // Talk to all: both hear it; released, both quiet.
    tone.talk(json!({"on": true, "in_ears": true, "devices": []}));
    until(Duration::from_secs(5), "both hear the talk to all", || {
        ears_d.peak(Duration::from_millis(300)) > 0.2
            && ears_k.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    tone.talk(json!({"on": false}));
    until(Duration::from_secs(5), "the talk to all ends", || {
        ears_d.peak(Duration::from_millis(300)) < ONSET
            && ears_k.peak(Duration::from_millis(300)) < ONSET
    })
    .await;
    assert_eq!(settings(addr).await["iem_mixes"], mixes_before);
    drop((ears_d, ears_k, tone));
    server.shutdown().await.unwrap();
}

/// The talk to the drummer alone (`["drums"]`) after a talk to both phones (`["drums",
/// "keys"]`) reaches the drummer only: the desk takes the list given whole (IDN's
/// `talkback.iem_mixes` replaces the one before since v0.4.33-Beta68).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn talk_to_a_phone_with_one_mix_after_two_mixes_reaches_only_that_mix() {
    let (_fx, server) = start_iem("cantor-iem-talk-shorter").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums", "Keys"]).await;
    let (drummer, cd) = phone(addr, "Drummer's phone", &["drums"]).await;
    let (keys, ck) = phone(addr, "Keys phone", &["keys"]).await;
    let sd = session_with_desk(addr, &cd).await;
    let sk = session_with_desk(addr, &ck).await;
    let tone = Tone::start(addr).await;
    tone.set(0.5);
    let ears_d = Listener::start(
        receiver(&sd, &iem_token(&sd), None, Transport::Unicast)
            .await
            .expect("the drummer's receiver"),
    );
    let ears_k = Listener::start(
        receiver(&sk, &iem_token(&sk), None, Transport::Unicast)
            .await
            .expect("the keys receiver"),
    );
    listed(addr, 2).await;

    // Talk to both phones: two mixes, both hear it.
    tone.talk(json!({"on": true, "devices": [drummer, keys]}));
    until(Duration::from_secs(5), "both hear the talk to both", || {
        ears_d.peak(Duration::from_millis(300)) > 0.2
            && ears_k.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    tone.talk(json!({"on": false}));
    until(Duration::from_secs(5), "the talk to both ends", || {
        ears_d.peak(Duration::from_millis(300)) < ONSET
            && ears_k.peak(Duration::from_millis(300)) < ONSET
    })
    .await;

    // Then to the drummer alone: one mix; the keys player hears nothing.
    tone.talk(json!({"on": true, "devices": [drummer]}));
    until(Duration::from_secs(5), "the drummer hears the talk", || {
        ears_d.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let st = settings(addr).await;
    assert_eq!(
        st["talkback"]["iem_mixes"],
        json!(["drums"]),
        "the drums mix alone: {}",
        st["talkback"]
    );
    assert!(
        ears_k.peak(Duration::from_millis(800)) < ONSET,
        "the keys player heard the talk to the drummer"
    );
    tone.talk(json!({"on": false}));
    drop((ears_d, ears_k, tone));
    server.shutdown().await.unwrap();
}

/// Waits until `n` phones are listed on a mix by the desk (`listening`).
async fn listed(addr: SocketAddr, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let v = local(addr, "GET", "/api/v1/cantor/voice", None)
            .await
            .json();
        let on = v["devices"].as_array().map_or(0, |a| {
            a.iter().filter(|d| d["listening"].is_string()).count()
        });
        if on >= n {
            return;
        }
        assert!(Instant::now() < deadline, "phones listed on mixes: {v}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_archived_phones_tokens_stop_working() {
    let (_fx, server) = start_iem("cantor-iem-archive").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums"]).await;
    desk_ok(
        addr,
        json!([{"cmd": "iem_mix", "body": {"id": "drums", "channels": {"1": {"level_db": 0.0}}}}]),
        "Click in the drums mix",
    )
    .await;
    let (id, credential) = phone(addr, "Lent phone", &["drums"]).await;
    let s = session_with_desk(addr, &credential).await;
    let port = s["desk"]["port"].as_u64().unwrap() as u16;
    let token = iem_token(&s);
    let tone = Tone::start(addr).await;
    tone.set(0.5);
    let ears = Listener::start(
        receiver(&s, &token, None, Transport::Unicast)
            .await
            .expect("the receiver"),
    );
    until(Duration::from_secs(10), "the click heard", || {
        ears.peak(Duration::from_millis(300)) > 0.2
    })
    .await;

    let r = local(
        addr,
        "POST",
        &format!("/api/v1/cantor/voice/devices/{id}/archive"),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let archived = Instant::now();
    // Its token is refused at the port, and its in-ears go quiet.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (st, _) = raw_async(port, "GET", "/api/v1/iem", Some(token.clone()), None).await;
        if st == 401 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the archived phone's token still works ({st})"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let refused_after = archived.elapsed();
    // Its in-ears go quiet: the desk drops its in-ear session (IDN: `iem_phone_dropped`,
    // reason `token`; IDN checks the phone's token at each keepalive and every 2 s).
    let quiet_by = Instant::now() + Duration::from_secs(30);
    while ears.peak(Duration::from_millis(500)) >= ONSET {
        if Instant::now() > quiet_by {
            let st = local(addr, "GET", "/api/v1/cantor", None).await.json();
            let last: Vec<String> = {
                let r = ears.renders.lock().unwrap();
                r.iter()
                    .rev()
                    .take(12)
                    .map(|(_, p, i)| format!("{p:.3}@{i:?}"))
                    .collect()
            };
            // The loud renders since the archive: when (ms after it), and how loud.
            let loud: Vec<String> = {
                let r = ears.renders.lock().unwrap();
                r.iter()
                    .filter(|(t, p, _)| *t > archived && *p >= ONSET)
                    .map(|(t, p, _)| format!("{}:{p:.2}", (*t - archived).as_millis()))
                    .collect()
            };
            let loud = format!(
                "{} loud renders since the archive: {:?}",
                loud.len(),
                loud.iter().rev().take(40).collect::<Vec<_>>()
            );
            let mut probe = vec![0f32; 2 * RENDER_FRAMES];
            ears.rx.render(&mut probe);
            panic!(
                "the archived phone's in-ears still play {} s after the archive ({loud}; last renders' peaks {last:?}; a render now: first samples {:?}); receiver {}; the desk's iem.phones {} mixes {}",
                archived.elapsed().as_secs(),
                &probe[..8],
                ears.rx.status().to_json(),
                st["desk"]["iem"]["phones"],
                st["desk"]["iem"]["mixes"],
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    eprintln!(
        "MEASURE archive → token refused at the port {} ms, in-ears quiet {} ms",
        refused_after.as_millis(),
        archived.elapsed().as_millis()
    );
    // Its credential no longer gives a session.
    assert_eq!(session(addr, &credential).await.status, 401);
    drop((ears, tone));
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reactivated_phone_gets_fresh_tokens_and_its_old_ones_stay_refused() {
    let (_fx, server) = start_iem("cantor-iem-reactivate").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums"]).await;
    desk_ok(
        addr,
        json!([{"cmd": "iem_mix", "body": {"id": "drums", "channels": {"1": {"level_db": 0.0}}}}]),
        "Click in the drums mix",
    )
    .await;
    let (id, credential) = phone(addr, "Lent phone", &["drums"]).await;
    let s = session_with_desk(addr, &credential).await;
    let port = s["desk"]["port"].as_u64().unwrap() as u16;
    let token = iem_token(&s);
    assert_eq!(
        raw_async(port, "GET", "/api/v1/iem", Some(token.clone()), None)
            .await
            .0,
        200
    );
    let r = local(
        addr,
        "POST",
        &format!("/api/v1/cantor/voice/devices/{id}/archive"),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let deadline = Instant::now() + Duration::from_secs(15);
    while raw_async(port, "GET", "/api/v1/iem", Some(token.clone()), None)
        .await
        .0
        != 401
    {
        assert!(
            Instant::now() < deadline,
            "the archived phone's token still works"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(session(addr, &credential).await.status, 401);
    let tone = Tone::start(addr).await;
    tone.set(0.5);

    // Reactivated: its credential gives a session again, whose fresh token works at the port;
    // the token from before the archive stays refused (a token issued within moments of the
    // user's withdrawal holds: IDN stamps it at the withdrawal's second).
    let r = local(
        addr,
        "POST",
        &format!("/api/v1/cantor/voice/devices/{id}/reactivate"),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let s2 = session_with_desk(addr, &credential).await;
    let fresh = iem_token(&s2);
    assert_ne!(fresh, token);
    let (st, body) = raw_async(port, "GET", "/api/v1/iem", Some(fresh.clone()), None).await;
    assert_eq!(st, 200, "the reactivated phone's fresh token: {body}");
    assert_eq!(
        raw_async(port, "GET", "/api/v1/iem", Some(token.clone()), None)
            .await
            .0,
        401,
        "the token from before the archive"
    );
    let ears = Listener::start(
        receiver(&s2, &fresh, None, Transport::Unicast)
            .await
            .expect("the reactivated phone's receiver"),
    );
    until(Duration::from_secs(10), "the click heard again", || {
        ears.peak(Duration::from_millis(300)) > 0.2
    })
    .await;
    drop((ears, tone));
    server.shutdown().await.unwrap();
}

// ---- the measurement (by hand) ------------------------------------------------------------------

/// From the desk's input (a tone burst's first chunk handed to the talkback socket) to the
/// receiver's output (the first rendered sample over the threshold), per desk block size and
/// transport.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement, run by hand"]
async fn measure_in_ear_delay() {
    let (_fx, server) = start_iem("cantor-iem-measure").await;
    let addr = server.addr;
    desk_ready(addr, &["Drums"]).await;
    desk_ok(
        addr,
        json!([{"cmd": "iem_mix", "body": {"id": "drums", "channels": {"1": {"level_db": 0.0}}}}]),
        "Click in the drums mix",
    )
    .await;
    let (_, credential) = phone(addr, "Measuring phone", &["drums"]).await;
    let mut report = Vec::new();
    for block in [32u16, 64, 128, 256] {
        let r = local(
            addr,
            "PUT",
            "/api/v1/cantor",
            Some(json!({"enabled": true, "block": block})),
        )
        .await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        for transport in [Transport::Unicast, Transport::Multicast] {
            let s = session_with_desk(addr, &credential).await;
            let tone = Tone::start(addr).await;
            let rx = match receiver(&s, &iem_token(&s), None, transport).await {
                Ok(rx) => rx,
                Err(e) => {
                    let line = format!("block {block}, {}: no receiver: {e}", transport.name());
                    eprintln!("MEASURE {line}");
                    report.push(line);
                    continue;
                }
            };
            let ears = Listener::start(rx.clone());
            tokio::time::sleep(Duration::from_secs(2)).await;
            let mut delays = Vec::new();
            for _ in 0..10 {
                ears.renders.lock().unwrap().clear();
                tone.sent.lock().unwrap().clear();
                tone.set(0.5);
                tokio::time::sleep(Duration::from_millis(150)).await;
                tone.set(0.0);
                tokio::time::sleep(Duration::from_millis(450)).await;
                let sent = tone
                    .sent
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(_, _, a)| *a > 0.0)
                    .map(|(_, t, _)| *t);
                let heard = ears
                    .renders
                    .lock()
                    .unwrap()
                    .iter()
                    .find_map(|(t, _, first)| {
                        first.map(|i| *t + Duration::from_secs_f32(i as f32 / RATE))
                    });
                if let (Some(a), Some(b)) = (sent, heard)
                    && b > a
                {
                    delays.push(b.duration_since(a).as_secs_f64() * 1000.0);
                }
            }
            let st = rx.status();
            delays.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med = delays.get(delays.len() / 2).copied().unwrap_or(f64::NAN);
            let line = format!(
                "block {block}, {}: desk input → receiver output, {} bursts: min {:.1} median {:.1} max {:.1} ms; receiver: transport {}, desk part {:.1} ms, buffer {:.1} ms (target {:.1}), rtt {:?} ms, its own estimate {:.1} ms, loss {:.1} %",
                transport.name(),
                delays.len(),
                delays.first().copied().unwrap_or(f64::NAN),
                med,
                delays.last().copied().unwrap_or(f64::NAN),
                st.transport.name(),
                st.desk_ms,
                st.buffer_ms,
                st.target_ms,
                st.rtt_ms,
                st.latency_ms,
                st.loss_pct,
            );
            eprintln!("MEASURE {line}");
            report.push(line);
            drop(ears);
            drop(tone);
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    std::fs::write(
        std::env::var("VESPER_MEASURE_OUT").unwrap_or_else(|_| "/dev/null".into()),
        report.join("\n"),
    )
    .ok();
    server.shutdown().await.unwrap();
}
