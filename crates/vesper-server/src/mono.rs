//! Experiment (lane P3, `docs/PROGRAMS-PLAN.md`, display): `Instant`s written down as the
//! machine's monotonic clock, so another process reads the same moment.
//!
//! On Linux an `Instant` *is* `CLOCK_MONOTONIC`. Each process takes one pair (Instant, clock
//! value) and converts with it; the pair's error is the time that passed between the two
//! reads, so the tightest of several is kept ([`pair`], [`pair_error`]).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The monotonic clock now, nanoseconds.
#[cfg(target_os = "linux")]
pub fn clock_ns() -> u64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid pointer to a timespec of ours.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

/// Elsewhere (experiment only): a clock of this process, not shared with others.
#[cfg(not(target_os = "linux"))]
pub fn clock_ns() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let s = *START.get_or_init(Instant::now);
    s.elapsed().as_nanos() as u64 + (1 << 60)
}

/// The tightest of `n` pairs, with how long its two reads took (its largest error).
pub fn take_pair(n: usize) -> (Instant, u64, Duration) {
    (0..n.max(1))
        .map(|_| {
            let a = Instant::now();
            let c = clock_ns();
            (a, c, a.elapsed())
        })
        .min_by_key(|p| p.2)
        .expect("one pair")
}

fn pair() -> (Instant, u64) {
    static PAIR: OnceLock<(Instant, u64)> = OnceLock::new();
    *PAIR.get_or_init(|| {
        let (i, c, _) = take_pair(32);
        (i, c)
    })
}

/// `i` on the shared clock.
pub fn to_ns(i: Instant) -> u64 {
    let (base, at) = pair();
    match i.checked_duration_since(base) {
        Some(d) => at + d.as_nanos() as u64,
        None => at.saturating_sub((base - i).as_nanos() as u64),
    }
}

/// The instant of a shared clock value.
pub fn from_ns(ns: u64) -> Instant {
    let (base, at) = pair();
    if ns >= at {
        base + Duration::from_nanos(ns - at)
    } else {
        base.checked_sub(Duration::from_nanos(at - ns))
            .unwrap_or(base)
    }
}

/// `#[serde(with)]` for an `Instant`.
pub mod instant {
    use super::*;
    /// Writes it.
    pub fn serialize<S: Serializer>(i: &Instant, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(to_ns(*i))
    }
    /// Reads it.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Instant, D::Error> {
        u64::deserialize(d).map(from_ns)
    }
}

/// `#[serde(with)]` for an `Option<Instant>`.
pub mod option {
    use super::*;
    /// Writes it.
    pub fn serialize<S: Serializer>(i: &Option<Instant>, s: S) -> Result<S::Ok, S::Error> {
        i.map(to_ns).serialize(s)
    }
    /// Reads it.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Instant>, D::Error> {
        Ok(Option::<u64>::deserialize(d)?.map(from_ns))
    }
}

/// `#[serde(with)]` for an `Option<Arc<T>>` (serde's own `rc` feature is off).
pub mod arc {
    use super::*;
    use std::sync::Arc;
    /// Writes it.
    pub fn serialize<S: Serializer, T: Serialize>(
        v: &Option<Arc<T>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.as_deref().serialize(s)
    }
    /// Reads it.
    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<Option<Arc<T>>, D::Error> {
        Ok(Option::<T>::deserialize(d)?.map(Arc::new))
    }
}

/// Milliseconds since whoever started this process did so (`VESPER_T0`, a [`clock_ns`]
/// value), printed as `MARK <name> <ms>`; nothing without the variable.
pub fn mark(name: &str) {
    static T0: OnceLock<Option<u64>> = OnceLock::new();
    let t0 = T0.get_or_init(|| std::env::var("VESPER_T0").ok()?.parse().ok());
    if let Some(t0) = t0 {
        let ms = clock_ns().saturating_sub(*t0) as f64 / 1e6;
        eprintln!("MARK {name} {ms:.1}");
    }
}
