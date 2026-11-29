//! The A/V probe: receives the first audience output (IDN Open Protocol, compatible with NDI®,
//! with the program audio embedded) as any receiver on the network would, counts its frames and
//! timecode gaps, and while the sync clip plays pairs every beep heard with the white flash
//! shown at the same time: the offset (audio − video timecode) is the A/V drift at the output.
//!
//! Every timecode gap is also logged on its own ([`GapLog`], `gaps.csv` beside `soak.csv`): when
//! (soak seconds and UTC), how long (frames missing, ms), which receiver (the output's source
//! name), the timecodes on either side, and what was playing (the scenario's phase, and whether
//! the sync clip was on), so a gap can be traced to the server's log and the phase's actions.

use output::{IdnFinder, IdnReceiver, Received};
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Timecode units per second (100 ns).
const TC_PER_SEC: i64 = 10_000_000;

/// Finds gaps in a receiver's video timecodes: frames the output never sent.
#[derive(Default)]
pub struct GapTracker {
    /// The last frame's timecode and frame period.
    last: Option<(i64, i64)>,
}

/// A gap [`GapTracker`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// Frames missing.
    pub missing: u64,
    /// Timecode of the frame before the gap.
    pub before: i64,
    /// Timecode of the frame after it.
    pub after: i64,
}

impl Gap {
    /// Length of the hole in the picture, ms (the missing frames' time).
    pub fn ms(&self) -> f64 {
        let period = (self.after - self.before) as f64 / (self.missing + 1) as f64;
        self.missing as f64 * period / 10_000.0
    }
}

impl GapTracker {
    /// A received frame: the gap before it, if frames are missing. A jump of 300 frames or
    /// more (a timecode reset, the output started again) or backwards is not a gap.
    pub fn frame(&mut self, timecode: i64, frame_rate: (i32, i32)) -> Option<Gap> {
        let period = TC_PER_SEC * frame_rate.1.max(1) as i64 / frame_rate.0.max(1) as i64;
        let gap = self.last.and_then(|(tc, p)| {
            let steps = ((timecode - tc) as f64 / p as f64).round() as i64;
            (steps > 1 && steps < 300).then_some(Gap {
                missing: (steps - 1) as u64,
                before: tc,
                after: timecode,
            })
        });
        self.last = Some((timecode, period));
        gap
    }
}

/// One gap as logged.
#[derive(Clone, Debug, PartialEq)]
pub struct GapEvent {
    /// Seconds since the soak started.
    pub t: f64,
    /// Wall clock, UTC (`HH:MM:SS.mmm`), to find it in the server's log.
    pub utc: String,
    /// The receiver: the output's source name.
    pub receiver: String,
    /// The gap.
    pub gap: Gap,
    /// The scenario's phase then ("worship", "video", …).
    pub phase: String,
    /// The sync clip was playing.
    pub av_clip: bool,
}

/// The header of `gaps.csv`.
pub const GAPS_HEADER: &str =
    "t_s,utc,receiver,missing_frames,gap_ms,timecode_before,timecode_after,phase,av_clip";

/// A CSV field (quoted when it needs to be).
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl GapEvent {
    /// Its `gaps.csv` row.
    pub fn csv(&self) -> String {
        format!(
            "{:.3},{},{},{},{:.1},{},{},{},{}",
            self.t,
            self.utc,
            csv_field(&self.receiver),
            self.gap.missing,
            self.gap.ms(),
            self.gap.before,
            self.gap.after,
            csv_field(&self.phase),
            u8::from(self.av_clip)
        )
    }
}

/// `gaps.csv`: a row per gap, written (and flushed) when it happens, so a run that dies keeps
/// them; also kept in memory for the summary.
pub struct GapLog {
    file: Option<std::fs::File>,
    events: Vec<GapEvent>,
}

impl GapLog {
    /// A log writing to `path` (header first); in memory only when it can't be created.
    pub fn create(path: &Path) -> Self {
        let file = std::fs::File::create(path)
            .and_then(|mut f| writeln!(f, "{GAPS_HEADER}").map(|_| f))
            .map_err(|e| eprintln!("probe: {}: {e}", path.display()))
            .ok();
        GapLog {
            file,
            events: Vec::new(),
        }
    }

    /// A log in memory only.
    pub fn memory() -> Self {
        GapLog {
            file: None,
            events: Vec::new(),
        }
    }

    pub fn record(&mut self, e: GapEvent) {
        if let Some(f) = &mut self.file {
            let _ = writeln!(f, "{}", e.csv()).and_then(|_| f.flush());
        }
        self.events.push(e);
    }

    pub fn events(&self) -> &[GapEvent] {
        &self.events
    }
}

/// Wall clock, UTC, `HH:MM:SS.mmm`.
fn utc_now() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let s = d.as_secs();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        s / 3600 % 24,
        s / 60 % 60,
        s % 60,
        d.subsec_millis()
    )
}

/// One play of the sync clip as received.
#[derive(Clone, Debug)]
pub struct AvPhase {
    /// Seconds since the soak started (at its end).
    pub t: f64,
    /// Beeps heard.
    pub beeps: usize,
    /// Flashes seen.
    pub flashes: usize,
    /// Offsets of the beeps paired with a flash, ms (audio − video; positive = sound late).
    pub offsets: Vec<f64>,
}

impl AvPhase {
    pub fn mean(&self) -> Option<f64> {
        (!self.offsets.is_empty())
            .then(|| self.offsets.iter().sum::<f64>() / self.offsets.len() as f64)
    }

    pub fn worst(&self) -> Option<f64> {
        self.offsets
            .iter()
            .copied()
            .max_by(|a, b| a.abs().total_cmp(&b.abs()))
    }
}

/// What the probe measured, read by the watcher.
#[derive(Default)]
pub struct ProbeStats {
    /// Video frames received.
    pub frames: AtomicU64,
    /// Gaps in the video timecodes (frames the output never sent), in frames.
    pub gaps: AtomicU64,
    /// Audio blocks received.
    pub audio_blocks: AtomicU64,
    /// Times the receiver had to connect again.
    pub reconnects: AtomicU64,
    /// Receiving now.
    pub connected: AtomicBool,
    /// Finished plays of the sync clip.
    pub phases: Mutex<Vec<AvPhase>>,
    /// Every timecode gap on its own (`gaps.csv`).
    pub gap_log: Mutex<Option<GapLog>>,
}

/// Runs the probe for `source` (the output's source name) until `stop`; `av` is set while the
/// sync clip plays, `phase` is the scenario's phase (for the gap log).
pub fn spawn(
    source: String,
    t0: Instant,
    av: Arc<AtomicBool>,
    phase: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    stats: Arc<ProbeStats>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("probe".into())
        .spawn(move || {
            let finder = match IdnFinder::new() {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("probe: no finder: {e:#}");
                    return;
                }
            };
            let mut first = true;
            while !stop.load(Ordering::Relaxed) {
                let Some(found) = finder.find_by_name(&source, Duration::from_secs(5)) else {
                    continue;
                };
                let Ok(rx) = IdnReceiver::connect(&found.name) else {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                };
                if !first {
                    stats.reconnects.fetch_add(1, Ordering::Relaxed);
                }
                first = false;
                stats.connected.store(true, Ordering::Relaxed);
                let who = Who {
                    receiver: &found.name,
                    phase: &phase,
                };
                receive(rx, t0, &av, &who, &stop, &stats);
                stats.connected.store(false, Ordering::Relaxed);
            }
        })
        .expect("probe thread")
}

/// What a gap is logged with: the receiver's source and the scenario's phase.
struct Who<'a> {
    receiver: &'a str,
    phase: &'a Mutex<String>,
}

fn receive(
    mut rx: IdnReceiver,
    t0: Instant,
    av: &AtomicBool,
    who: &Who,
    stop: &AtomicBool,
    stats: &ProbeStats,
) {
    let mut collecting = false;
    let (mut flashes, mut beeps): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
    let mut was_white = false;
    let mut last_loud: Option<i64> = None;
    let mut gaps = GapTracker::default();
    let mut silent_since = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let on = av.load(Ordering::Relaxed);
        if on && !collecting {
            flashes.clear();
            beeps.clear();
            collecting = true;
        } else if !on && collecting {
            collecting = false;
            let phase = AvPhase {
                t: t0.elapsed().as_secs_f64(),
                beeps: beeps.len(),
                flashes: flashes.len(),
                offsets: pair(&beeps, &flashes),
            };
            eprintln!(
                "  A/V: {} beeps, {} flashes, {} paired, mean {:?} ms, worst {:?} ms",
                phase.beeps,
                phase.flashes,
                phase.offsets.len(),
                phase.mean().map(|m| (m * 10.0).round() / 10.0),
                phase.worst().map(|m| (m * 10.0).round() / 10.0)
            );
            stats.phases.lock().unwrap().push(phase);
        }
        let got = match rx.capture(Duration::from_millis(200)) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("probe: {e:#}");
                return;
            }
        };
        match got {
            Some(Received::Video(f)) => {
                silent_since = Instant::now();
                stats.frames.fetch_add(1, Ordering::Relaxed);
                if let Some(gap) = gaps.frame(f.timecode, f.frame_rate) {
                    stats.gaps.fetch_add(gap.missing, Ordering::Relaxed);
                    let e = GapEvent {
                        t: t0.elapsed().as_secs_f64(),
                        utc: utc_now(),
                        receiver: who.receiver.to_string(),
                        gap,
                        phase: who.phase.lock().unwrap().clone(),
                        av_clip: on,
                    };
                    eprintln!(
                        "  gap: {} frame(s), {:.0} ms, {} during {}",
                        gap.missing,
                        gap.ms(),
                        e.receiver,
                        e.phase
                    );
                    stats
                        .gap_log
                        .lock()
                        .unwrap()
                        .get_or_insert_with(GapLog::memory)
                        .record(e);
                }
                let p = f.pixel_rgba(8, 8);
                let white = p[0] > 200 && p[1] > 200 && p[2] > 200;
                if collecting && white && !was_white {
                    flashes.push(f.timecode);
                }
                was_white = white;
            }
            Some(Received::Audio(a)) => {
                silent_since = Instant::now();
                stats.audio_blocks.fetch_add(1, Ordering::Relaxed);
                if a.channels == 0 || a.sample_rate == 0 {
                    continue;
                }
                for (i, v) in a.channel(0).iter().enumerate() {
                    if v.abs() > 0.05 {
                        let tc = a.timecode + (i as i64 * 10_000_000) / a.sample_rate as i64;
                        if last_loud.is_none_or(|l| tc - l > 5_000_000) && collecting {
                            beeps.push(tc);
                        }
                        last_loud = Some(tc);
                    }
                }
            }
            None => {
                if silent_since.elapsed() > Duration::from_secs(10) {
                    eprintln!("probe: nothing received for 10 s, connecting again");
                    return;
                }
            }
        }
    }
}

/// Offsets (ms) of each beep from the nearest flash within 300 ms.
fn pair(beeps: &[i64], flashes: &[i64]) -> Vec<f64> {
    beeps
        .iter()
        .filter_map(|b| {
            flashes
                .iter()
                .map(|f| (b - f) as f64 / 10_000.0)
                .min_by(|x, y| x.abs().total_cmp(&y.abs()))
                .filter(|o| o.abs() <= 300.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beeps_pair_with_the_nearest_flash() {
        let s = 10_000_000;
        let flashes = [0, 2 * s, 4 * s];
        let beeps = [200_000, 2 * s - 100_000, 6 * s];
        assert_eq!(pair(&beeps, &flashes), vec![20.0, -10.0]);
    }

    /// 50 fps timecodes with two frames missing, one missing, a reset and a step back.
    #[test]
    fn gaps_are_found_one_by_one() {
        let p = TC_PER_SEC / 50;
        let mut t = GapTracker::default();
        let mut found = Vec::new();
        for tc in [
            0,
            p,
            2 * p,
            5 * p,
            6 * p,
            8 * p,
            900 * p,
            901 * p,
            899 * p,
            900 * p,
        ] {
            if let Some(g) = t.frame(tc, (50, 1)) {
                found.push(g);
            }
        }
        assert_eq!(
            found,
            [
                Gap {
                    missing: 2,
                    before: 2 * p,
                    after: 5 * p
                },
                Gap {
                    missing: 1,
                    before: 6 * p,
                    after: 8 * p
                },
            ]
        );
        assert_eq!(found[0].ms(), 40.0);
        assert_eq!(found[1].ms(), 20.0);
        // 29.97 fps: one frame missing is about 33 ms.
        let mut t = GapTracker::default();
        let p = TC_PER_SEC * 1001 / 30000;
        assert!(t.frame(0, (30000, 1001)).is_none());
        let g = t.frame(2 * p, (30000, 1001)).unwrap();
        assert_eq!(g.missing, 1);
        assert!((g.ms() - 33.4).abs() < 0.1, "{}", g.ms());
    }

    #[test]
    fn the_gap_log_writes_a_row_per_gap_as_it_happens() {
        let dir = std::env::temp_dir().join(format!("soak-gaps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gaps.csv");
        let mut log = GapLog::create(&path);
        let e = |t: f64, phase: &str, av: bool| GapEvent {
            t,
            utc: "10:00:01.250".into(),
            receiver: "BOX (Audience, main)".into(),
            gap: Gap {
                missing: 3,
                before: 1_000_000,
                after: 1_800_000,
            },
            phase: phase.into(),
            av_clip: av,
        };
        log.record(e(12.5, "worship", false));
        // Written before the run ends.
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            format!(
                "{GAPS_HEADER}\n12.500,10:00:01.250,\"BOX (Audience, main)\",3,60.0,1000000,1800000,worship,0\n"
            )
        );
        log.record(e(80.0, "video \"clip\"", true));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with(",\"video \"\"clip\"\"\",1\n"), "{text}");
        assert_eq!(log.events().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
