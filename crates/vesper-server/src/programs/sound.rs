//! What the display program lends ([`vesper_display::lent`]) as the others take it: Vesper's
//! program sound for the desk, the stream's mix and the screens' recordings and streams, a screen's
//! pictures, and where they are. These
//! go over IDN on this machine; the caption lines for the stream over the private connection. Nothing here holds sound back.

use crate::cantor::{ProgramSound, SoundBlock};
use crate::switcher::{ScreenPicture, ScreenPictures};
use idn_open_protocol::input::{Input, InputConfig, InputEvent};
use idn_open_protocol::shq::Fourcc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use vesper_display::lent::{self, Place};
use vesper_programs::local::{Client, Heard};

/// A receiver that couldn't be opened is tried again after this.
const AGAIN: Duration = Duration::from_secs(1);

/// The way to what the display lends.
#[derive(Clone)]
pub struct Lender {
    display: Client,
    rt: Handle,
}

impl Lender {
    /// `display`: its listener. (In a Tokio runtime.)
    pub fn new(display: Client) -> Lender {
        Lender {
            display,
            rt: Handle::current(),
        }
    }

    /// Vesper's program sound.
    pub fn sound(&self) -> Received {
        Received::new(self.follow(lent::SOUND.into()))
    }

    /// A screen's pictures.
    pub fn screen(&self, id: model::ScreenId) -> Loan {
        self.follow(lent::screen_path(id))
    }

    /// A screen's pictures as they come.
    pub fn pictures(&self, id: model::ScreenId) -> Pictures {
        Pictures {
            loan: self.screen(id),
            input: None,
            failed: None,
            unknown: false,
        }
    }

    /// Gives `on` each finished caption line from now on, until it says no more (`false`).
    pub fn captions(&self, mut on: impl FnMut(&str) -> bool + Send + 'static) {
        let display = self.display.clone();
        self.rt.spawn(async move {
            let hear = |h| match h {
                Heard::Event(serde_json::Value::String(line)) => on(&line),
                _ => true,
            };
            display.follow(lent::CAPTIONS, hear).await;
        });
    }

    fn follow(&self, path: String) -> Loan {
        let (tx, at) = watch::channel(At::default());
        let display = self.display.clone();
        let task = self.rt.spawn(async move {
            loop {
                // (At the same place again after the display started again, if it can be.)
                let before = tx.borrow().port.unwrap_or(0);
                let hear = |h| match h {
                    Heard::Event(v) => {
                        if let Ok(Place { port }) = serde_json::from_value(v) {
                            tx.send_modify(|a| {
                                a.port = Some(port);
                                a.source += 1;
                            });
                        }
                        true
                    }
                    Heard::Lost(_) => false,
                };
                (display.clone())
                    .follow(&format!("{path}?port={before}"), hear)
                    .await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        Loan { at, task }
    }
}

/// Where a source is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct At {
    port: Option<u16>,
    /// Counts the sources: another one may be at the same port.
    source: u64,
}

/// One thing the display lends, for as long as this is held.
pub struct Loan {
    at: watch::Receiver<At>,
    task: JoinHandle<()>,
}

impl Drop for Loan {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Loan {
    /// The port on this machine where it is, or was last while the display is away.
    pub fn port(&self) -> Option<u16> {
        self.at.borrow().port
    }
}

impl crate::switcher::ScreenPlace for Loan {
    fn port(&self) -> Option<u16> {
        Loan::port(self)
    }
}

/// The instant of `timecode`: all of the server's programs count from one.
fn instant(timecode: i64) -> Option<Instant> {
    let since = Duration::from_nanos(timecode.max(0) as u64 * 100);
    audio::epoch().checked_add(since)
}

/// A screen's pictures, every one of them. A new source is opened as soon as it is known.
pub struct Pictures {
    loan: Loan,
    input: Option<(u64, Input)>,
    failed: Option<Instant>,
    /// Pictures came that aren't a screen's (said once).
    unknown: bool,
}

impl ScreenPictures for Pictures {
    fn next(&mut self, timeout: Duration) -> Option<ScreenPicture> {
        let at = *self.loan.at.borrow();
        if self.input.as_ref().map(|(s, _)| *s) != at.port.map(|_| at.source) {
            self.input = None;
            let port = (at.port).filter(|_| self.failed.is_none_or(|t| t.elapsed() >= AGAIN));
            let Some(port) = port else {
                std::thread::sleep(timeout.min(Duration::from_millis(10)));
                return None;
            };
            let opened = Input::open(InputConfig {
                receiver_name: "Vesper recording".into(),
                audio_channels: Some(Vec::new()),
                // (For a file: each picture, also on a machine that is behind.)
                skip_late: false,
                ..InputConfig::new(&format!("127.0.0.1:{port}"))
            });
            match opened {
                Ok(i) => {
                    self.input = Some((at.source, i));
                    self.failed = None;
                }
                Err(e) => {
                    tracing::warn!("a screen's pictures can't be received: {e}");
                    self.failed = Some(Instant::now());
                    return None;
                }
            }
        }
        let Some((_, input)) = &self.input else {
            std::thread::sleep(timeout);
            return None;
        };
        let Some(InputEvent::Video(v)) = input.recv(timeout) else {
            return None;
        };
        let p = v.picture;
        if !matches!(p.fourcc, Fourcc::Shq2 | Fourcc::Shq7) {
            if !std::mem::replace(&mut self.unknown, true) {
                tracing::warn!("a screen's pictures come as {:?}: not taken", p.fourcc);
            }
            return None;
        }
        Some(ScreenPicture {
            shown: instant(v.header.timecode)?,
            width: p.width,
            height: p.height,
            rate: (v.header.frame_rate_n, v.header.frame_rate_d),
            planes: p.planes,
        })
    }
}

/// How long ago `timestamp` was (100 ns since 1970; one of this machine's clock).
fn since(timestamp: i64) -> Duration {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    now.saturating_sub(Duration::from_micros(timestamp.max(0) as u64 / 10))
}

/// Vesper's program sound as it comes. A new source (the display started again) is opened as
/// soon as it is known.
pub struct Received {
    loan: Loan,
    input: Option<(u64, Input)>,
    failed: Option<Instant>,
    /// How long each of this source's first blocks took from the other program, until said.
    took: Option<Vec<Duration>>,
    late: Late,
}

/// Blocks that come late, said in the log: what then misses on the desk has its reason here.
#[derive(Default)]
struct Late {
    /// When the last block came, and how long it is.
    last: Option<(Instant, Duration)>,
    /// Those not said yet: how many, and the worst one (how late, how long it was on its way).
    kept: Option<(u32, Duration, Duration)>,
    said: Option<Instant>,
}

impl Late {
    /// Later than this after the one before it is due.
    const FROM: Duration = Duration::from_millis(4);
    /// Said at most so often.
    const EVERY: Duration = Duration::from_secs(10);

    /// A block of `long` came at `now`, sent `way` ago. What to say of the late ones, if it is
    /// time to: how many, the worst one's lateness and its way.
    fn block(
        &mut self,
        now: Instant,
        long: Duration,
        way: Duration,
    ) -> Option<(u32, Duration, Duration)> {
        if let Some((at, before)) = self.last.replace((now, long)) {
            let by = now.saturating_duration_since(at).saturating_sub(before);
            if by >= Late::FROM {
                let (n, most, its) = self.kept.unwrap_or_default();
                let (most, its) = if by > most { (by, way) } else { (most, its) };
                self.kept = Some((n + 1, most, its));
            }
        }
        if self
            .said
            .is_some_and(|t| now.saturating_duration_since(t) < Late::EVERY)
        {
            return None;
        }
        let said = self.kept.take()?;
        self.said = Some(now);
        Some(said)
    }
}

/// So many blocks tell how long the way takes (said once per source).
const TELLING: usize = 200;

impl Received {
    fn new(loan: Loan) -> Received {
        Received {
            loan,
            input: None,
            failed: None,
            took: None,
            late: Late::default(),
        }
    }
}

impl ProgramSound for Received {
    fn next(&mut self, timeout: Duration, block: &mut SoundBlock) -> bool {
        let at = *self.loan.at.borrow();
        if self.input.as_ref().map(|(s, _)| *s) != at.port.map(|_| at.source) {
            self.input = None;
            let Some(port) = (at.port).filter(|_| self.failed.is_none_or(|t| t.elapsed() >= AGAIN))
            else {
                std::thread::sleep(timeout.min(Duration::from_millis(10)));
                return false;
            };
            let opened = Input::open(InputConfig {
                receiver_name: "Vesper Cantor".into(),
                receive_video: false,
                ..InputConfig::new(&format!("127.0.0.1:{port}"))
            });
            match opened {
                Ok(i) => {
                    self.input = Some((at.source, i));
                    self.took = Some(Vec::new());
                    self.late.last = None;
                    self.failed = None;
                }
                Err(e) => {
                    tracing::warn!("Vesper's program sound can't be received: {e}");
                    self.failed = Some(Instant::now());
                    return false;
                }
            }
        }
        let Some((_, input)) = &self.input else {
            // (No sound told of: nothing to wait on.)
            std::thread::sleep(timeout);
            return false;
        };
        let Some(InputEvent::Audio(a)) = input.recv(timeout) else {
            return false;
        };
        let Some(left) = a.channels.first().filter(|c| !c.is_empty()) else {
            return false;
        };
        if let Some(took) = &mut self.took {
            took.push(since(a.header.timestamp));
            if took.len() == TELLING {
                took.sort();
                let (median, most) = (took[TELLING / 2], took[TELLING - 1]);
                tracing::info!(?median, ?most, "Vesper's sound comes from the display");
                self.took = None;
            }
        }
        let long =
            Duration::from_secs_f64(left.len() as f64 / f64::from(a.header.sample_rate.max(1)));
        let way = since(a.header.timestamp);
        if let Some((times, late, way)) = self.late.block(Instant::now(), long, way) {
            tracing::info!(times, ?late, ?way, "Vesper's sound came late to the desk");
        }
        block.rate = a.header.sample_rate;
        block.heard = instant(a.header.timecode);
        for (to, from) in [
            (&mut block.left, left),
            (&mut block.right, a.channels.get(1).unwrap_or(left)),
        ] {
            to.clear();
            to.extend_from_slice(from);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock;
    use std::sync::{Arc, Mutex};

    /// Late blocks are counted and told together, the worst one with its way; blocks that come
    /// in time, and those after a late one, are none.
    #[test]
    fn late_blocks_are_said_now_and_then() {
        let (t, ms) = (Instant::now(), Duration::from_millis);
        let mut l = Late::default();
        assert_eq!(l.block(t, ms(10), ms(1)), None);
        assert_eq!(l.block(t + ms(12), ms(10), ms(1)), None);
        assert_eq!(l.block(t + ms(29), ms(10), ms(2)), Some((1, ms(7), ms(2))));
        assert_eq!(l.block(t + ms(31), ms(10), ms(1)), None);
        assert_eq!(l.block(t + ms(53), ms(10), ms(13)), None);
        assert_eq!(l.block(t + ms(68), ms(10), ms(3)), None);
        let on = (7..1100).find_map(|n| l.block(t + ms(8 + 10 * n), ms(10), ms(1)));
        assert_eq!(on, Some((2, ms(12), ms(13))));
    }

    /// The sound on its way from one program to the other: every sample, in order, and nothing
    /// that holds it back (`docs/PROGRAMS-PLAN.md`: at most 30 ms).
    #[test]
    fn the_program_sound_reaches_the_desk_whole_and_at_once() {
        const BLOCK: usize = 480;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = lent::open_sound(0).unwrap();
        let (_tell, at) = watch::channel(At {
            port: Some(out.port()),
            source: 1,
        });
        let task = rt.spawn(async {});
        let mut desk = Received::new(Loan { at, task });
        // (Connected once the first block came.)
        let warm = |n: i32| audio::TapBlock {
            channels: 2,
            frames: BLOCK,
            data: vec![n as f32; BLOCK * 2],
            heard_at: Instant::now(),
            timecode: i64::from(n) * 100_000,
            sample: 0,
        };
        let mut got = SoundBlock::default();
        let end = Instant::now() + Duration::from_secs(20);
        while !desk.next(Duration::from_millis(5), &mut got) {
            assert!(Instant::now() < end, "connected");
            lent::send_sound(&out, &warm(0)).unwrap();
        }
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (s, n) = (sent.clone(), 300);
        let sender = std::thread::spawn(move || {
            for i in 1..=n {
                lock(&s).push(Instant::now());
                lent::send_sound(&out, &warm(i)).unwrap();
                std::thread::sleep(Duration::from_millis(10));
            }
            out
        });
        let (mut whole, mut late) = (Vec::new(), Vec::new());
        while whole.len() < n as usize * BLOCK {
            // (Nothing: another event of the receiver's.)
            assert!(Instant::now() < end, "all of it: {}", whole.len());
            if !desk.next(Duration::from_millis(100), &mut got) {
                continue;
            }
            let last = *got.left.last().unwrap() as usize;
            if last == 0 {
                // (Of the connecting.)
                continue;
            }
            let heard = got.heard.unwrap() - audio::epoch();
            assert_eq!(heard, Duration::from_millis(10 * last as u64));
            late.push(lock(&sent)[last - 1].elapsed());
            whole.extend_from_slice(&got.left);
        }
        sender.join().unwrap();
        assert!((0..whole.len()).all(|i| whole[i] == (i / BLOCK + 1) as f32));
        late.sort();
        let (median, most) = (late[late.len() / 2], late[late.len() - 1]);
        eprintln!("DESK program sound between the programs: median {median:.1?}, most {most:.1?}");
        assert!(median < Duration::from_millis(30), "{median:?}");
    }
}
