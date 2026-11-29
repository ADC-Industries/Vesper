//! `join CODE`'s way to the box's running service: its loopback API's `POST join` and
//! `GET join` (plain HTTP/1.1 on 127.0.0.1, blocking, with short timeouts).

use crate::api::{JoinRequest, JoinState};
use crate::node::{Failure, exit};
use protocol::{ApiError, ErrorCode};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;
use vesper_idn_host::SiteStatus;

/// How long a call may take (a `POST join` may search for sites for a few seconds).
const TIMEOUT: Duration = Duration::from_secs(15);

/// Why the service didn't take it.
#[derive(Debug)]
pub enum Error {
    /// No service answers on the loopback port.
    NoService,
    /// It answered no (or answered nonsense).
    Failed(Failure),
}

/// The box's service on `127.0.0.1:port`.
pub struct Service {
    addr: SocketAddr,
    /// Its join secret ([`crate::api::local_only`]); `None`: unreadable here.
    secret: Option<String>,
}

impl Service {
    /// The service on the loopback port `port`, with its join secret.
    pub fn new(port: u16, secret: Option<String>) -> Service {
        Service {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            secret,
        }
    }

    /// The service on `port` whose state folder is `state_dir` (its secret read from there:
    /// root and the service's user can).
    pub fn of_state(port: u16, state_dir: &std::path::Path) -> Service {
        let secret = std::fs::read_to_string(state_dir.join(crate::state::LOOPBACK_SECRET_FILE))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Service::new(port, secret)
    }

    /// `POST join`: the code to the site through the service's Node.
    pub fn join(&self, code: &str, site: Option<&str>) -> Result<JoinState, Error> {
        let body = serde_json::to_vec(&JoinRequest {
            code: code.to_owned(),
            site: site.map(str::to_owned),
        })
        .map_err(|e| Error::Failed(Failure::new(exit::FAILED, e.to_string())))?;
        self.call("POST", Some(&body))
    }

    /// `GET join`: the membership now, as [`crate::node::follow`] reads it.
    pub fn join_state(&self) -> Result<SiteStatus, Failure> {
        self.call("GET", None)
            .map(SiteStatus::from)
            .map_err(|e| match e {
                Error::NoService => Failure::new(
                    exit::FAILED,
                    "the box's service stopped answering on its loopback port during the join",
                ),
                Error::Failed(f) => f,
            })
    }

    fn call(&self, method: &str, body: Option<&[u8]>) -> Result<JoinState, Error> {
        let mut tcp = TcpStream::connect_timeout(&self.addr, Duration::from_secs(2))
            .map_err(|_| Error::NoService)?;
        let failed = |e: std::io::Error| {
            Error::Failed(Failure::new(
                exit::FAILED,
                format!("the box's service on {}: {e}", self.addr),
            ))
        };
        tcp.set_read_timeout(Some(TIMEOUT)).map_err(failed)?;
        tcp.set_write_timeout(Some(TIMEOUT)).map_err(failed)?;
        let body = body.unwrap_or_default();
        let secret = self
            .secret
            .as_deref()
            .map(|s| format!("{}: {s}\r\n", crate::api::SECRET_HEADER))
            .unwrap_or_default();
        let head = format!(
            "{method} /api/v1/join HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n{secret}\r\n",
            self.addr,
            body.len()
        );
        tcp.write_all(head.as_bytes()).map_err(failed)?;
        tcp.write_all(body).map_err(failed)?;
        let mut answer = Vec::new();
        tcp.read_to_end(&mut answer).map_err(failed)?;
        parse(&answer).map_err(|mut f| {
            if self.secret.is_none() && f.message.contains("root or the box service's user") {
                f.message.push_str(
                    " (this user can't read the service's loopback-secret in its state folder)",
                );
            }
            Error::Failed(f)
        })
    }
}

/// An HTTP answer: a [`JoinState`], or the service's error as a [`Failure`] (its exit code
/// from the HTTP status).
pub fn parse(answer: &[u8]) -> Result<JoinState, Failure> {
    let text = String::from_utf8_lossy(answer);
    let nonsense = || {
        Failure::new(
            exit::FAILED,
            "the box's service gave an answer that isn't one (is another program on its loopback \
             port?)",
        )
    };
    let (head, body) = text.split_once("\r\n\r\n").ok_or_else(nonsense)?;
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(nonsense)?;
    if status == 200 {
        return serde_json::from_str(body).map_err(|_| nonsense());
    }
    let error = serde_json::from_str::<ApiError>(body).ok();
    let other_node = error
        .as_ref()
        .is_some_and(|e| e.code == ErrorCode::OtherIdnNode);
    let message = error
        .map(|e| e.message)
        .unwrap_or_else(|| format!("HTTP {status}"));
    let code = match status {
        400 => exit::USAGE,
        409 if other_node => exit::OTHER_NODE,
        409 => exit::REFUSED,
        503 => exit::NOT_HERE,
        404 | 501 => {
            return Err(Failure::new(
                exit::NOT_HERE,
                "the box's service is from before joining through it: update Vesper Mosaic \
                 Display, or stop the service and join again",
            ));
        }
        _ => exit::FAILED,
    };
    Err(Failure::new(code, message))
}
