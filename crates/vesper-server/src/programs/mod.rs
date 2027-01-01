//! The server as several programs (`docs/PROGRAMS-PLAN.md`, crate [`vesper_programs`]): what
//! each of them is made of, and what the control program says about the others.
//!
//! - [`node`]: the node program, which hosts the machine's IDN Node.
//! - [`desk`]: the desk program, Vesper Cantor's sound desk; [`control`] answers it, and
//!   [`crate::desk_link`] is that desk for the control program.
//! - [`switcher`]: the switcher program, Vesper Transept; [`control`] answers it, and
//!   [`crate::switcher_link`] is that switcher for the control program.
//! - [`sound`]: what the display lends the desk and the switcher.
//! - [`RemoteNode`]: that Node, for the control program.
//! - [`OwnNode`]: the Node wherever it is hosted.

pub mod control;
pub mod desk;
mod machine;
pub mod node;
mod own;
pub(crate) mod remote;
pub mod sound;
pub mod switcher;
pub(crate) mod told;

pub use machine::MachineNode;
pub use own::{NodeState, OwnNode};
pub use remote::RemoteNode;

use crate::Shared;
use axum::http::HeaderMap;
use protocol::{NoticeLevel, ProgramRole, ProgramState, ProgramStatus};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::watch;
use vesper_core::way::Way;
use vesper_programs::{Entry, local};

/// The way to program `to` for the apps' requests and sockets; `what` it is, for people.
pub(crate) fn way(to: &local::Client, what: &'static str) -> Way {
    let (connect, key) = reached(to);
    Way::new(what, connect, key)
}

/// The desk of the desk program `to`.
pub(crate) fn desk_client(to: &local::Client) -> crate::cantor::client::Client {
    let (connect, key) = reached(to);
    crate::cantor::client::Client::new(connect, key)
}

type Connecting = Pin<Box<dyn Future<Output = std::io::Result<local::Connection>> + Send>>;

/// How to connect to `to`, and the key every request carries.
fn reached(to: &local::Client) -> (impl Fn() -> Connecting + Send + Sync + 'static, HeaderMap) {
    let key = HeaderMap::from_iter([to.key()]);
    let to = to.clone();
    let connect = move || -> Connecting {
        let to = to.clone();
        Box::pin(async move { to.connect().await.map_err(std::io::Error::from) })
    };
    (connect, key)
}

/// The server is being stopped, program `role` with it. (Not when that one alone is turned off
/// or restarted, [`crate::services`].)
pub(crate) fn stops(sh: &Shared, role: ProgramRole) -> bool {
    !sh.services.stops_alone(role)
        && (statuses(sh).iter()).any(|p| p.role == role && p.state == ProgramState::Stopping)
}

/// How the server's programs do, as the starter tells (`None`: one process does everything).
pub type Programs = Option<watch::Receiver<Vec<Entry>>>;

/// `GET /api/v1/server/programs`.
pub fn statuses(sh: &Shared) -> Vec<ProgramStatus> {
    (sh.programs.as_ref())
        .map(|p| vesper_programs::duty::statuses(&p.borrow()))
        .unwrap_or_default()
}

/// The key of the notices about program `role`.
pub fn notice_key(role: ProgramRole) -> String {
    format!("program-{role}")
}

/// Tells people in a plain line when another program is down and when it is back, and once
/// after this one's own crash that it was started again.
pub fn watch(sh: &Arc<Shared>) {
    let Some(mut programs) = sh.programs.clone() else {
        return;
    };
    let weak = Arc::downgrade(sh);
    tokio::spawn(async move {
        let own = (programs.borrow_and_update().iter())
            .find(|e| e.status.role == ProgramRole::Control)
            .and_then(|e| e.status.ended.clone());
        if let (Some(end), Some(sh)) = (own, weak.upgrade()) {
            let mut said = format!(
                "The server's control stopped and was started again: it {}",
                end.why
            );
            if let Some(e) = end.error {
                said.push_str(&format!(" ({e})"));
            }
            let key = notice_key(ProgramRole::Control);
            sh.notice_keyed(NoticeLevel::Warning, said, Some(key));
        }
        // Those said to be down.
        let mut down: Vec<ProgramRole> = Vec::new();
        loop {
            let now = vesper_programs::duty::statuses(&programs.borrow_and_update());
            let Some(sh) = weak.upgrade() else { return };
            for p in now.iter().filter(|p| p.role != ProgramRole::Control) {
                let key = notice_key(p.role);
                if p.state == ProgramState::Off && down.contains(&p.role) {
                    // (Turned off while it was down.)
                    down.retain(|r| *r != p.role);
                    sh.drop_notice(&key);
                }
                match said_of(p, down.contains(&p.role)) {
                    Some(Said::Down(text)) => {
                        down.push(p.role);
                        sh.notice_keyed(NoticeLevel::Warning, text, Some(key));
                    }
                    Some(Said::Back(text)) => {
                        down.retain(|r| *r != p.role);
                        sh.notice_keyed(NoticeLevel::Info, text, Some(key.clone()));
                        // (Who connects from now on needn't know.)
                        sh.drop_notice(&key);
                    }
                    None => {}
                }
            }
            drop(sh);
            if programs.changed().await.is_err() {
                return;
            }
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
enum Said {
    Down(String),
    Back(String),
}

/// What there is to say about `p`; `down`: it was said to be down.
fn said_of(p: &ProgramStatus, down: bool) -> Option<Said> {
    match (&p.text, p.state) {
        (Some(t), ProgramState::Down | ProgramState::Starting) if !down => {
            Some(Said::Down(t.clone()))
        }
        (_, ProgramState::Running) if down => Some(Said::Back(match p.role {
            ProgramRole::Node => "This server's IDN connection is running again.".into(),
            ProgramRole::Desk => "This server's sound desk is running again.".into(),
            ProgramRole::Display => "The screens are running again.".into(),
            ProgramRole::Switcher => "The livestream switcher is running again.".into(),
            ProgramRole::Control => "The server's control is running again.".into(),
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_is_down_is_said_once_and_again_when_it_is_back() {
        let mut p = ProgramStatus {
            role: ProgramRole::Node,
            state: ProgramState::Starting,
            since: "2026-01-04T09:00:00.000Z".into(),
            pid: None,
            restarts: 0,
            ended: None,
            crashes: Vec::new(),
            starts_again_at: None,
            text: None,
        };
        assert_eq!(said_of(&p, false), None, "the first start");
        p.text = Some("It stopped.".into());
        for state in [ProgramState::Down, ProgramState::Starting] {
            p.state = state;
            assert_eq!(said_of(&p, false), Some(Said::Down("It stopped.".into())));
            assert_eq!(said_of(&p, true), None);
        }
        p.state = ProgramState::Running;
        p.text = None;
        assert!(matches!(said_of(&p, true), Some(Said::Back(_))));
        assert_eq!(said_of(&p, false), None);
        for state in [ProgramState::Stopping, ProgramState::Off] {
            p.state = state;
            assert_eq!(said_of(&p, false), None, "a stop is nothing to say");
        }
    }
}
