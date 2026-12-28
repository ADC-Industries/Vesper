//! `Instant`s as numbers that every program on the machine reads the same.
//!
//! The Vesper server is several programs (`docs/PROGRAMS-PLAN.md`), and one of them may be
//! started again while the others go on. What they tell each other about time ("this
//! transition began then", "the timeline's zero is there") must mean the same moment in each,
//! and must not move when somebody sets the machine's wall clock. An `Instant` is such a clock
//! already, but the standard library doesn't say its value. On Linux it is `CLOCK_MONOTONIC`,
//! on Windows the performance counter: both count from the machine's start and are the same
//! for all its programs. This crate reads that clock beside an `Instant` once, and converts.
//!
//! The values mean nothing on another machine or after a restart of this one.
//!
//! It also gives counters their first value ([`fresh`]): one that no earlier run of a program
//! used since the machine started.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The clock now, in nanoseconds.
#[cfg(unix)]
pub fn now_ns() -> u64 {
    // What the standard library's `Instant` reads: macOS counts sleep differently in the two.
    #[cfg(target_vendor = "apple")]
    const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
    #[cfg(not(target_vendor = "apple"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid pointer to a timespec of ours.
    unsafe { libc::clock_gettime(CLOCK, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

/// The clock now, in nanoseconds.
#[cfg(windows)]
pub fn now_ns() -> u64 {
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    let per_second = *FREQUENCY.get_or_init(|| {
        let mut f = 0;
        // SAFETY: a valid pointer to an i64 of ours; it can't fail since Windows XP.
        unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    let mut count = 0;
    // SAFETY: as above.
    unsafe { QueryPerformanceCounter(&mut count) };
    (count as u128 * 1_000_000_000 / per_second as u128) as u64
}

/// An `Instant` and the clock's value at the same moment: the closest of several tries, taken
/// once, so that converting there and back gives the same value.
fn pair() -> (Instant, u64) {
    static PAIR: OnceLock<(Instant, u64)> = OnceLock::new();
    *PAIR.get_or_init(|| {
        (0..32)
            .map(|_| {
                let i = Instant::now();
                let c = now_ns();
                (i, c, i.elapsed())
            })
            .min_by_key(|t| t.2)
            .map(|(i, c, _)| (i, c))
            .expect("32 tries")
    })
}

/// `i` on the clock.
pub fn to_ns(i: Instant) -> u64 {
    let (base, at) = pair();
    match i.checked_duration_since(base) {
        Some(d) => at + d.as_nanos() as u64,
        None => at.saturating_sub((base - i).as_nanos() as u64),
    }
}

/// The instant of a value of the clock.
pub fn from_ns(ns: u64) -> Instant {
    let (base, at) = pair();
    if ns >= at {
        base + Duration::from_nanos(ns - at)
    } else {
        base.checked_sub(Duration::from_nanos(at - ns))
            .unwrap_or(base)
    }
}

/// A first value for a counter whose numbers must not come back after a restart of the program
/// (play IDs, change numbers): the clock in microseconds. A counter that goes up less than a
/// million times a second stays below the clock, so the next run starts above everything this
/// one used. (Below 2^53 for 285 years after the machine's start: exact in JavaScript too.)
pub fn fresh() -> u64 {
    now_ns() / 1000
}

/// `#[serde(with = "vesper_clock::instant")]` for an `Instant`.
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

/// `#[serde(with = "vesper_clock::option")]` for an `Option<Instant>`.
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

/// `#[serde(with = "vesper_clock::arc")]` for an `Option<Arc<T>>` (serde's own `rc` feature is
/// off, and it would be on for every crate of the build).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instant_there_and_back_is_the_same() {
        let now = Instant::now();
        for back in [0, 1, 999, 1_000_000_007] {
            let i = now - Duration::from_nanos(back);
            // (Windows' `Instant`s are whole counter steps only where they were read.)
            assert_eq!(to_ns(from_ns(to_ns(i))), to_ns(i));
            #[cfg(unix)]
            assert_eq!(from_ns(to_ns(i)), i);
        }
        let later = now + Duration::from_secs(3600);
        assert_eq!(to_ns(later) - to_ns(now), 3_600_000_000_000);
    }

    #[test]
    fn the_clock_is_the_one_instants_read() {
        let before = to_ns(Instant::now());
        let clock = now_ns();
        let after = to_ns(Instant::now());
        // (The pair's two reads are apart by far less than this.)
        assert!(clock + 1_000_000 > before && clock < after + 1_000_000);
    }

    #[test]
    fn fresh_numbers_go_up() {
        let a = fresh();
        std::thread::sleep(Duration::from_millis(2));
        assert!(fresh() > a);
        assert!(a < 1 << 53);
    }

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Kept {
        #[serde(with = "instant")]
        at: Instant,
        #[serde(with = "option")]
        maybe: Option<Instant>,
        #[serde(with = "option")]
        none: Option<Instant>,
        #[serde(with = "arc")]
        shared: Option<std::sync::Arc<String>>,
    }

    #[test]
    fn written_and_read_back() {
        let k = Kept {
            at: Instant::now(),
            maybe: Some(Instant::now()),
            none: None,
            shared: Some(std::sync::Arc::new("x".into())),
        };
        let text = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<Kept>(&text).unwrap(), k);
    }
}
