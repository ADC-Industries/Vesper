//! Vesper's program sound for the desk program: an IDN source on this machine only, announced
//! nowhere, which the desk receives through IDN's same-machine path. Nothing here holds sound
//! back: a block goes out as the sound engine mixed it, and into the desk as it came.

use super::told::Facts;
use crate::cantor::{ProgramSound, SoundBlock};
use crate::lock;
use idn_open_protocol::api::{
    AudioBlock, AudioOptions, Output, OutputConfig, Publisher, PublisherConfig,
};
use idn_open_protocol::input::{Input, InputConfig, InputEvent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// A source or a receiver that couldn't be opened is tried again after this.
const AGAIN: Duration = Duration::from_secs(1);

/// The control program's end: the source, made when the desk first runs.
#[derive(Default)]
pub struct Source {
    port: Arc<Mutex<Option<u16>>>,
    stop: Arc<AtomicBool>,
}

impl Source {
    /// Sends what `tap` gives, while `wanted` (the desk runs).
    pub fn start(
        tap: impl Fn() -> Option<audio::TapReceiver> + Send + 'static,
        wanted: impl Fn() -> bool + Send + 'static,
    ) -> Source {
        let s = Source::default();
        let (port, stop) = (s.port.clone(), s.stop.clone());
        let run = move || {
            let mut out: Option<(Publisher, Output)> = None;
            let mut said = false;
            while !stop.load(Ordering::Relaxed) {
                if !wanted() {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                if out.is_none() {
                    match open() {
                        Ok(o) => {
                            *lock(&port) = Some(o.1.port());
                            out = Some(o);
                        }
                        Err(e) => {
                            if !std::mem::replace(&mut said, true) {
                                tracing::warn!("Vesper's sound can't be given to the desk: {e}");
                            }
                            std::thread::sleep(AGAIN);
                            continue;
                        }
                    }
                }
                let (Some((_, o)), Some(tap)) = (&out, tap()) else {
                    std::thread::sleep(AGAIN);
                    continue;
                };
                while !stop.load(Ordering::Relaxed) && wanted() {
                    if let Some(b) = tap.recv_timeout(Duration::from_millis(100)) {
                        send(o, &b, &mut said);
                        tap.recycle(b);
                    }
                }
            }
        };
        if let Err(e) = std::thread::Builder::new()
            .name("desk-program-sound".into())
            .spawn(run)
        {
            tracing::warn!("Vesper's sound can't be given to the desk: {e}");
        }
        s
    }

    /// Where it is on this machine, once it is there.
    pub fn port(&self) -> Option<u16> {
        *lock(&self.port)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn open() -> std::io::Result<(Publisher, Output)> {
    let publisher = Publisher::new(PublisherConfig {
        mdns: Some(false),
        monitoring: false,
        listing: false,
        link: None,
        unlisted: true,
        local_only: true,
        ..PublisherConfig::default()
    })?;
    let out = Output::new(&publisher, OutputConfig::new("Vesper program sound"))?;
    Ok((publisher, out))
}

fn send(out: &Output, b: &audio::TapBlock, said: &mut bool) {
    if b.channels == 0 {
        return;
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for frame in b.data.chunks_exact(b.channels) {
        left.push(frame[0]);
        right.push(*frame.get(1).unwrap_or(&frame[0]));
    }
    if left.is_empty() {
        return;
    }
    let block = AudioBlock::new(media::AUDIO_RATE, vec![left, right]);
    if let Err(e) = out.send_audio(block, AudioOptions::default())
        && !std::mem::replace(said, true)
    {
        tracing::warn!("Vesper's sound isn't taken for the desk: {e}");
    }
}

/// How long ago `timestamp` was (100 ns since 1970; one of this machine's clock).
fn since(timestamp: i64) -> Duration {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    now.saturating_sub(Duration::from_micros(timestamp.max(0) as u64 / 10))
}

/// The desk program's end: the source at the port the control program last told. Another port
/// (that program started again) is opened as soon as it is known.
pub struct Received {
    facts: watch::Receiver<Facts>,
    input: Option<(u16, Input)>,
    failed: Option<Instant>,
    /// How long each of this source's first blocks took from the other program, until said.
    took: Option<Vec<Duration>>,
}

/// So many blocks tell how long the way takes (said once per source).
const TELLING: usize = 200;

impl Received {
    pub fn new(facts: watch::Receiver<Facts>) -> Received {
        Received {
            facts,
            input: None,
            failed: None,
            took: None,
        }
    }
}

impl ProgramSound for Received {
    fn next(&mut self, timeout: Duration, block: &mut SoundBlock) -> bool {
        let port = self.facts.borrow().sound;
        if self.input.as_ref().map(|(p, _)| *p) != port {
            self.input = None;
            let Some(port) = port.filter(|_| self.failed.is_none_or(|t| t.elapsed() >= AGAIN))
            else {
                std::thread::sleep(timeout);
                return false;
            };
            let opened = Input::open(InputConfig {
                receiver_name: "Vesper Cantor".into(),
                receive_video: false,
                ..InputConfig::new(&format!("127.0.0.1:{port}"))
            });
            match opened {
                Ok(i) => {
                    self.input = Some((port, i));
                    self.took = Some(Vec::new());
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
                tracing::info!(
                    ?median,
                    ?most,
                    "Vesper's sound comes from the control program"
                );
                self.took = None;
            }
        }
        block.rate = a.header.sample_rate;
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

    /// The sound on its way from one program to the other: every sample, in order, and nothing
    /// that holds it back (`docs/PROGRAMS-PLAN.md`: at most 30 ms).
    #[test]
    fn the_program_sound_reaches_the_desk_whole_and_at_once() {
        const BLOCK: usize = 480;
        let (_publisher, out) = open().unwrap();
        let (_tell, facts) = watch::channel(Facts {
            sound: Some(out.port()),
            ..Facts::default()
        });
        let mut desk = Received::new(facts);
        // (Connected once the first block came.)
        let warm = |n: i32| audio::TapBlock {
            channels: 2,
            frames: BLOCK,
            data: vec![n as f32; BLOCK * 2],
            heard_at: Instant::now(),
            timecode: 0,
            sample: 0,
        };
        let mut got = SoundBlock::default();
        let end = Instant::now() + Duration::from_secs(20);
        while !desk.next(Duration::from_millis(5), &mut got) {
            assert!(Instant::now() < end, "connected");
            send(&out, &warm(0), &mut false);
        }
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (s, n) = (sent.clone(), 300);
        let sender = std::thread::spawn(move || {
            for i in 1..=n {
                lock(&s).push(Instant::now());
                send(&out, &warm(i), &mut false);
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
