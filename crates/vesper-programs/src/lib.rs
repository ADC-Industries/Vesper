//! The Vesper server as several programs (`docs/PROGRAMS-PLAN.md`): a crash in one doesn't take
//! the others down.
//!
//! - [`starter`]: the service's main process. It starts the programs, starts one that ended
//!   again, stops them in order and writes everybody's log in one place. It does nothing else:
//!   no network, no media, no IDN, no async runtime of its own, so it has next to nothing to
//!   crash on.
//! - [`duty`]: a program's side of it: what the starter told it (the key, where to listen),
//!   the stop, the other programs' state. A program whose starter is gone ends itself.
//! - [`local`]: the private connection between programs: HTTP on a Unix socket (Linux) or on
//!   loopback (Windows), every request with the key, every call with a limit; a request may
//!   become a plain two-way byte stream.
//! - `held` (Unix): open files the starter holds for a program's next run.
//! - [`talk`]: the lines the starter and a program exchange over the program's standard input
//!   and output.

pub mod duty;
#[cfg(unix)]
pub mod held;
pub mod local;
mod os;
pub mod starter;
pub mod talk;

pub use duty::Duty;
pub use protocol::{ProgramEnd, ProgramRole as Role, ProgramState, ProgramStatus};
pub use talk::Entry;

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The option that says which program a `vesper` process is: `vesper --role node …`.
pub const ROLE_FLAG: &str = "--role";

/// A lock that goes on after a panic elsewhere.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Now, as the status has its times (RFC 3339).
fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// How long a program's crashes are remembered ([`ProgramStatus::crashes`]).
pub const CRASHES_FOR: Duration = Duration::from_secs(3600);

/// Those of `crashes` that are not older than [`CRASHES_FOR`]: the starter takes the old ones out
/// only at the next crash, so whoever reads the list asks this first.
pub fn crashes_lately(crashes: &[ProgramEnd]) -> impl Iterator<Item = &ProgramEnd> {
    let from = chrono::Utc::now() - CRASHES_FOR;
    (crashes.iter())
        .filter(move |c| chrono::DateTime::parse_from_rfc3339(&c.at).is_ok_and(|at| at >= from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_hours_crashes_count() {
        let ago = |mins: i64| ProgramEnd {
            at: (chrono::Utc::now() - chrono::Duration::minutes(mins)).to_rfc3339(),
            why: format!("{mins}"),
            error: None,
        };
        let unread = ProgramEnd {
            at: "yesterday".into(),
            ..ago(0)
        };
        let all = [ago(200), ago(61), unread, ago(59), ago(1)];
        let left: Vec<&str> = crashes_lately(&all).map(|c| c.why.as_str()).collect();
        assert_eq!(left, ["59", "1"]);
    }
}
