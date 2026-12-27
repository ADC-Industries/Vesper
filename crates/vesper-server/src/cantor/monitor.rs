//! The engineer's PC and the desk: the headphones (the desk's headphone bus, PFL or AFL, sent
//! to the PC) and the talkback microphone (from the PC into a desk input).
//!
//! - **Headphones** ([`Phones`]): the desk's output is tapped in process
//!   (`Console::output().tap`); the two desk outputs the output patch gives the headphone
//!   bus (`bus:J` for the engine's `desk::MONITOR` pair) are cut into 10 ms chunks
//!   ([`CANTOR_AUDIO_CHUNK_MS`], whatever the desk's block), each a [`TranseptMonitorHeader`]
//!   and 16-bit stereo PCM, as Transept's monitor socket sends them (flag
//!   [`TRANSEPT_MONITOR_SOLO`] while a channel is soloed). A socket that falls behind (a big
//!   transfer sharing the site's link) keeps at most [`QUEUE_MS`] of them and loses the oldest.
//!   Which outputs carry the bus and whether anything is soloed are followed from the desk's
//!   settings as they change. Nothing is cut while no socket listens.
//! - **Headphones as IDN media** ([`Cantor::headphones_idn`], capability
//!   `cantorIdnHeadphones`): a PC with an IDN Node (the Cantor app through its Launcher's, or
//!   the machine's own) receives the bus straight from the desk's own IDN source,
//!   `HOST (Cantor)`, taking only the two channels the output patch gives the headphone bus
//!   (IDN's `channels/1`: the source sends those alone, at the desk's block, on the site's
//!   encryption; on the server's own machine through IDN's shared memory). Why that source
//!   and not the IEM flow: IDN's IEM flow carries the channels marked IEM for each musician
//!   to mix on a phone, not a desk bus; the headphone bus (PFL/AFL, else the main mix) is a
//!   desk bus, and the desk's buses go out on its IDN source by the output patch, which
//!   already carries this one. The desk announces that source for as long as it runs (it
//!   is the desk's output, routable on the site anyway), so nothing is started per listener:
//!   a PC listening costs the desk only those two channels' sending. The headphones socket
//!   opened with `format=idn` tells the PC where the bus is (and again when it moves or a
//!   solo comes or goes) instead of sending chunks; [`IdnListen`] counts those sockets.
//! - **Talkback** ([`talk_samples`]): the PC sends chunks of the same shape (mono or
//!   stereo, at the desk's rate); their samples are fed on [`CANTOR_TALKBACK_INPUT`]
//!   (`Console::feed`), stereo folded to mono.

use super::Cantor;
use crate::lock;
use idn_open_protocol::api::TappedFrame;
use protocol::{
    CANTOR_AUDIO_CHUNK_MS, CANTOR_SAMPLE_RATE, CANTOR_TALKBACK_MAX_CHUNK, CantorHeadphonesMessage,
    TRANSEPT_MONITOR_HEADER_LEN, TRANSEPT_MONITOR_SOLO, TranseptMonitorHeader,
};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Chunks queued for a slow headphones socket before it loses the oldest (a power of two: the
/// broadcast channel rounds up to one).
const QUEUE: usize = 64;

/// The headphones queued for a slow socket before it loses the oldest, ms: chunks are all
/// [`CANTOR_AUDIO_CHUNK_MS`] long, so the queue is counted in time (0.64 s).
pub const QUEUE_MS: u32 = QUEUE as u32 * CANTOR_AUDIO_CHUNK_MS;

/// No pair in [`Phones::pair`].
const NO_PAIR: u64 = u64::MAX;

/// The headphones' chunks for the sockets, kept across the desk's starts and stops.
pub struct Phones {
    tx: broadcast::Sender<Arc<Vec<u8>>>,
    /// The desk outputs (from 0) carrying the headphone bus, left << 32 | right
    /// ([`NO_PAIR`]: the patch carries it nowhere).
    pair: AtomicU64,
    /// A channel is soloed.
    solo: AtomicBool,
    /// Frames the desk sent so far while a socket listened.
    frames: AtomicU64,
    /// Frames not yet a whole chunk.
    pending: Mutex<Pending>,
    /// Headphones sockets told where the bus is on the network ([`IdnListen`]).
    idn: AtomicUsize,
}

/// The headphone bus's frames waiting for a whole 10 ms chunk.
#[derive(Default)]
struct Pending {
    left: Vec<f32>,
    right: Vec<f32>,
    /// The first pending frame's `sequence`.
    start: u64,
    rate: u32,
}

impl Default for Phones {
    fn default() -> Self {
        Phones {
            tx: broadcast::channel(QUEUE).0,
            pair: AtomicU64::new(NO_PAIR),
            solo: AtomicBool::new(false),
            frames: AtomicU64::new(0),
            pending: Mutex::default(),
            idn: AtomicUsize::new(0),
        }
    }
}

impl Phones {
    /// The chunks from now on (nothing while the desk doesn't run; a slow receiver loses the
    /// oldest, `Lagged`).
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.tx.subscribe()
    }

    /// Somebody listens (a headphones socket).
    pub fn listened(&self) -> bool {
        self.tx.receiver_count() > 0
    }

    /// Follows the desk's settings: where the headphone bus goes out, whether anything is
    /// soloed.
    pub fn follow(&self, s: &idn_mixer::Settings) {
        let pair = monitor_pair(&s.outputs).map_or(NO_PAIR, |(l, r)| ((l as u64) << 32) | r as u64);
        self.pair.store(pair, Ordering::Relaxed);
        self.solo
            .store(s.channels.iter().any(|c| c.solo), Ordering::Relaxed);
    }

    /// The headphone bus carried somewhere in the output patch.
    pub fn carried(&self) -> bool {
        self.pair.load(Ordering::Relaxed) != NO_PAIR
    }

    /// The desk outputs (from 0) carrying the headphone bus, left and right.
    pub fn pair(&self) -> Option<(usize, usize)> {
        let pair = self.pair.load(Ordering::Relaxed);
        (pair != NO_PAIR).then_some(((pair >> 32) as usize, (pair & 0xffff_ffff) as usize))
    }

    /// A channel is soloed now.
    pub fn solo(&self) -> bool {
        self.solo.load(Ordering::Relaxed)
    }

    /// One block the desk's output sends (its output thread: returns at once).
    pub fn frame(&self, f: &TappedFrame) {
        if self.tx.receiver_count() == 0 {
            return;
        }
        let pair = self.pair.load(Ordering::Relaxed);
        if pair == NO_PAIR {
            return;
        }
        let (l, r) = ((pair >> 32) as usize, (pair & 0xffff_ffff) as usize);
        let (Some(l), Some(r)) = (f.audio.get(l), f.audio.get(r)) else {
            return;
        };
        self.push(f.sample_rate, l, r);
    }

    /// The headphone bus's frames of one desk block: sent on in whole 10 ms chunks, the rest
    /// kept for the next block. A gap (no socket listened, the patch changed) or a new rate
    /// drops what was pending, so a chunk's frames are always contiguous.
    fn push(&self, rate: u32, l: &[f32], r: &[f32]) {
        let n = l.len().min(r.len());
        if n == 0 || rate == 0 {
            return;
        }
        let sequence = self.frames.fetch_add(n as u64, Ordering::Relaxed);
        let size = (rate * CANTOR_AUDIO_CHUNK_MS / 1000).max(1) as usize;
        let solo = self.solo.load(Ordering::Relaxed);
        let mut p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if p.rate != rate || p.start + p.left.len() as u64 != sequence {
            p.left.clear();
            p.right.clear();
            p.start = sequence;
            p.rate = rate;
        }
        p.left.extend_from_slice(&l[..n]);
        p.right.extend_from_slice(&r[..n]);
        let mut at = 0;
        while p.left.len() - at >= size {
            let c = chunk(
                solo,
                rate,
                p.start,
                &p.left[at..at + size],
                &p.right[at..at + size],
            );
            let _ = self.tx.send(Arc::new(c));
            p.start += size as u64;
            at += size;
        }
        p.left.drain(..at);
        p.right.drain(..at);
    }
}

/// A headphones socket told where the bus is on the network (`format=idn`): counted while it
/// lasts ([`Cantor::headphones_idn_listeners`]); let go when dropped.
pub struct IdnListen {
    phones: Arc<Phones>,
}

impl Drop for IdnListen {
    fn drop(&mut self) {
        self.phones.idn.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What a PC is told of the headphone bus as IDN media: the desk's source (`name`, `port`)
/// and the two channels carrying the bus (`pair`, the patch's), or why there is none.
pub fn idn_message(
    source: Option<(&str, u16)>,
    pair: Option<(usize, usize)>,
    solo: bool,
) -> CantorHeadphonesMessage {
    let unavailable = |m: &str| CantorHeadphonesMessage::Unavailable { message: m.into() };
    let Some((name, port)) = source else {
        return unavailable("the desk sends no IDN source");
    };
    let Some((l, r)) = pair else {
        return unavailable("the output patch carries the headphone bus nowhere");
    };
    let (Ok(l), Ok(r)) = (u16::try_from(l), u16::try_from(r)) else {
        return unavailable("the headphone bus is on outputs the network doesn't carry");
    };
    CantorHeadphonesMessage::IdnSource {
        source: name.to_string(),
        port: (port != 0).then_some(port),
        channels: vec![l, r],
        solo,
    }
}

impl Cantor {
    /// Where the headphone bus is on the network now, for a PC that receives it as IDN media
    /// (the module's docs), or why it isn't (Cantor off, the desk starting or stopped, the
    /// patch carrying it nowhere).
    pub fn headphones_idn(&self) -> CantorHeadphonesMessage {
        let (desk, enabled, problem) = {
            let inner = lock(&self.inner);
            (inner.desk.clone(), inner.doc.enabled, inner.problem.clone())
        };
        let Some(desk) = desk else {
            let message = match problem {
                Some(p) => format!("the desk stopped: {p}"),
                None if enabled => "the desk is starting".into(),
                None => "Cantor is off".into(),
            };
            return CantorHeadphonesMessage::Unavailable { message };
        };
        let out = desk.console.output();
        idn_message(
            Some((out.name(), out.port())),
            self.phones.pair(),
            self.phones.solo(),
        )
    }

    /// Counts a headphones socket told where the bus is, while the returned guard lasts.
    pub fn listen_idn(&self) -> IdnListen {
        self.phones.idn.fetch_add(1, Ordering::Relaxed);
        IdnListen {
            phones: self.phones.clone(),
        }
    }

    /// How many headphones sockets are told where the bus is now (tests, logs).
    pub fn headphones_idn_listeners(&self) -> usize {
        self.phones.idn.load(Ordering::Relaxed)
    }
}

/// The desk outputs (from 0) whose patch carries the headphone bus's left and right.
pub fn monitor_pair(outputs: &[String]) -> Option<(usize, usize)> {
    let (left, right) = monitor_sources();
    let at = |src: &str| outputs.iter().position(|o| o == src);
    Some((at(&left)?, at(&right)?))
}

/// The output patch's sources for the headphone bus, left and right (`bus:J`).
pub fn monitor_sources() -> (String, String) {
    let m = idn_mixer::desk::MONITOR;
    (format!("bus:{m}"), format!("bus:{}", m + 1))
}

/// Two neighbouring unpatched desk outputs (from 0), the last such pair: where a desk whose
/// patch lacks the headphone bus gets it.
pub fn free_output_pair(outputs: &[String]) -> Option<(usize, usize)> {
    (1..outputs.len())
        .rev()
        .find(|&i| outputs[i - 1].is_empty() && outputs[i].is_empty())
        .map(|i| (i - 1, i))
}

/// A headphones chunk: the header, then the frames as 16-bit stereo (clipped).
pub fn chunk(solo: bool, rate: u32, sequence: u64, l: &[f32], r: &[f32]) -> Vec<u8> {
    let h = TranseptMonitorHeader {
        flags: if solo { TRANSEPT_MONITOR_SOLO } else { 0 },
        channels: 2,
        rate,
        sequence,
    };
    let mut out = Vec::with_capacity(TRANSEPT_MONITOR_HEADER_LEN + l.len() * 4);
    out.extend_from_slice(&h.to_bytes());
    let pcm = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
    for (a, b) in l.iter().zip(r) {
        out.extend_from_slice(&pcm(*a));
        out.extend_from_slice(&pcm(*b));
    }
    out
}

/// A talkback chunk's samples, mono (stereo folded), or why it isn't one: a header (version
/// 1, 1 or 2 channels, the desk's rate) and whole frames of 16-bit PCM, at most
/// [`CANTOR_TALKBACK_MAX_CHUNK`] bytes.
pub fn talk_samples(message: &[u8]) -> Result<Vec<f32>, String> {
    if message.len() > CANTOR_TALKBACK_MAX_CHUNK {
        return Err(format!(
            "a chunk of {} bytes (at most {CANTOR_TALKBACK_MAX_CHUNK})",
            message.len()
        ));
    }
    let (h, pcm) = TranseptMonitorHeader::decode(message)
        .ok_or("not a talkback chunk (a 16-byte header, version 1, then PCM)")?;
    if h.rate != CANTOR_SAMPLE_RATE {
        return Err(format!(
            "{} Hz: the desk takes {CANTOR_SAMPLE_RATE} Hz",
            h.rate
        ));
    }
    let ch = usize::from(h.channels);
    if !(1..=2).contains(&ch) {
        return Err(format!("{ch} channels: 1 or 2"));
    }
    if pcm.len() % (2 * ch) != 0 {
        return Err("a cut-off frame".into());
    }
    let s = |i: usize| f32::from(i16::from_le_bytes([pcm[2 * i], pcm[2 * i + 1]])) / 32768.0;
    Ok((0..pcm.len() / (2 * ch))
        .map(|f| {
            if ch == 1 {
                s(f)
            } else {
                (s(2 * f) + s(2 * f + 1)) * 0.5
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(channels: u8, rate: u32, pcm: &[i16]) -> Vec<u8> {
        let h = TranseptMonitorHeader {
            flags: 0,
            channels,
            rate,
            sequence: 0,
        };
        let mut m = h.to_bytes().to_vec();
        for s in pcm {
            m.extend_from_slice(&s.to_le_bytes());
        }
        m
    }

    #[test]
    fn talkback_chunks_are_checked_and_folded_to_mono() {
        let mono = talk_samples(&talk(1, 48_000, &[16384, -16384])).unwrap();
        assert_eq!(mono, vec![0.5, -0.5]);
        let stereo = talk_samples(&talk(2, 48_000, &[16384, 0, 8192, 8192])).unwrap();
        assert_eq!(stereo, vec![0.25, 0.25]);
        assert!(talk_samples(&talk(1, 44_100, &[0])).is_err(), "rate");
        assert!(
            talk_samples(&talk(3, 48_000, &[0, 0, 0])).is_err(),
            "channels"
        );
        assert!(
            talk_samples(&talk(2, 48_000, &[0])).is_err(),
            "half a frame"
        );
        assert!(talk_samples(&[1, 0, 1]).is_err(), "short");
        let big = vec![0i16; CANTOR_TALKBACK_MAX_CHUNK];
        assert!(talk_samples(&talk(1, 48_000, &big)).is_err(), "too big");
    }

    #[test]
    fn headphones_go_out_in_10_ms_chunks_whatever_the_desk_block() {
        let p = Phones::default();
        let mut rx = p.subscribe();
        // Blocks of 256 frames (5.33 ms): 10 blocks = 2560 frames = five 480-frame chunks.
        let block: Vec<f32> = (0..256).map(|i| i as f32 / 1024.0).collect();
        for _ in 0..10 {
            p.push(48_000, &block, &block);
        }
        let mut seqs = vec![];
        while let Ok(c) = rx.try_recv() {
            let (h, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
            assert_eq!(pcm.len(), 480 * 4, "10 ms of 16-bit stereo");
            seqs.push(h.sequence);
        }
        assert_eq!(seqs, vec![0, 480, 960, 1440, 1920]);
        // A gap (frames counted while nothing listened) drops the pending part: the next
        // chunk starts where the new frames do, never splicing two stretches together.
        p.frames.fetch_add(1000, Ordering::Relaxed);
        p.push(48_000, &vec![0.0; 480], &vec![0.0; 480]);
        let c = rx.try_recv().unwrap();
        assert_eq!(
            TranseptMonitorHeader::decode(&c).unwrap().0.sequence,
            2560 + 1000
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_slow_headphones_socket_keeps_over_half_a_second_and_loses_the_oldest() {
        use tokio::sync::broadcast::error::TryRecvError;
        let p = Phones::default();
        let mut rx = p.subscribe();
        // Two seconds of audio while the socket doesn't read.
        p.push(48_000, &vec![0.0; 96_000], &vec![0.0; 96_000]);
        let lost = 200 - QUEUE as u64;
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Lagged(l)) if l == lost));
        let mut n = 0;
        let mut first = None;
        while let Ok(c) = rx.try_recv() {
            first.get_or_insert(TranseptMonitorHeader::decode(&c).unwrap().0.sequence);
            n += 1;
        }
        assert_eq!(n * CANTOR_AUDIO_CHUNK_MS, QUEUE_MS, "0.64 s kept");
        assert_eq!(first, Some(lost * 480), "the newest kept, the oldest lost");
    }

    #[test]
    fn the_idn_answer_names_the_desks_source_and_the_buss_two_channels() {
        let m = idn_message(Some(("BOX (Cantor)", 5961)), Some((50, 51)), true);
        assert_eq!(
            m,
            CantorHeadphonesMessage::IdnSource {
                source: "BOX (Cantor)".into(),
                port: Some(5961),
                channels: vec![50, 51],
                solo: true,
            }
        );
        let m = idn_message(Some(("BOX (Cantor)", 0)), Some((2, 3)), false);
        assert!(
            matches!(m, CantorHeadphonesMessage::IdnSource { port: None, ref channels, solo: false, .. } if channels == &[2, 3]),
            "{m:?}"
        );
        for (m, why) in [
            (idn_message(None, Some((0, 1)), false), "no IDN source"),
            (
                idn_message(Some(("BOX (Cantor)", 1)), None, false),
                "nowhere",
            ),
            (
                idn_message(Some(("BOX (Cantor)", 1)), Some((70_000, 70_001)), false),
                "doesn't carry",
            ),
        ] {
            match m {
                CantorHeadphonesMessage::Unavailable { message } => {
                    assert!(message.contains(why), "{message}")
                }
                m => panic!("{why}: {m:?}"),
            }
        }
    }

    #[test]
    fn idn_listeners_are_counted_while_held() {
        let dir = std::env::temp_dir().join(format!("cantor-idn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _) = tokio::sync::broadcast::channel(4);
        let c = Cantor::load(&dir, tx, 0);
        match c.headphones_idn() {
            CantorHeadphonesMessage::Unavailable { message } => {
                assert_eq!(message, "Cantor is off")
            }
            m => panic!("off: {m:?}"),
        }
        let a = c.listen_idn();
        let b = c.listen_idn();
        assert_eq!(c.headphones_idn_listeners(), 2);
        drop(a);
        assert_eq!(c.headphones_idn_listeners(), 1);
        drop(b);
        assert_eq!(c.headphones_idn_listeners(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pair_and_the_solo_are_followed() {
        let p = Phones::default();
        assert_eq!(p.pair(), None);
        assert!(!p.solo());
        p.pair.store((4u64 << 32) | 5, Ordering::Relaxed);
        p.solo.store(true, Ordering::Relaxed);
        assert_eq!(p.pair(), Some((4, 5)));
        assert!(p.solo());
    }

    #[test]
    fn the_headphone_bus_is_found_in_the_patch() {
        let (l, r) = monitor_sources();
        let mut outs = vec![String::new(); 8];
        assert_eq!(monitor_pair(&outs), None);
        assert_eq!(free_output_pair(&outs), Some((6, 7)));
        outs[2] = l.clone();
        outs[3] = r.clone();
        outs[7] = "bus:1".into();
        assert_eq!(monitor_pair(&outs), Some((2, 3)));
        assert_eq!(free_output_pair(&outs), Some((5, 6)));
        let c = chunk(true, 48_000, 7, &[1.0, -2.0], &[0.0, 0.5]);
        let (h, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!((h.flags, h.channels, h.rate, h.sequence), (1, 2, 48_000, 7));
        assert_eq!(
            pcm,
            [32767i16, 0, -32767, 16384]
                .iter()
                .flat_map(|s| s.to_le_bytes())
                .collect::<Vec<_>>()
        );
    }
}
