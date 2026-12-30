//! The way to the Vesper server on this same PC, for a Launcher whose site that server runs:
//! one connection to its API's port on loopback, upgraded (`GET`
//! [`protocol::PC_DOOR_PATH`], `Upgrade: vesper-pc`), then HTTP/1.1 as over the link. No IDN
//! link and no network address: the machine's Node is the site's own there, never enrolled over
//! a link, and the PC's network may change or be off.
//!
//! What comes through it is a paired PC's app, never the server machine itself (as over the
//! link, `vesper_server::link_api`): it needs its key.

use crate::node::LinkState;
use crate::proxy::Classed;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, ToSocketAddrs as _};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

/// How long the server on this PC may take to answer.
const ANSWER: Duration = Duration::from_secs(3);
/// The longest head of its answer.
const HEAD_MAX: usize = 8 * 1024;

/// The Vesper server on this PC: where its API listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Here {
    addr: SocketAddr,
}

impl Here {
    /// The server at `base` (`http://127.0.0.1:5555`; a loopback address only: `InvalidInput`
    /// otherwise).
    pub fn new(base: &str) -> io::Result<Here> {
        let rest = base.split_once("://").map_or(base, |(_, r)| r);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let addr = authority.to_socket_addrs()?.find(|a| a.ip().is_loopback());
        match addr {
            Some(addr) => Ok(Here { addr }),
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{authority} isn't this PC"),
            )),
        }
    }

    /// Where the server listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    fn ask(&self) -> String {
        format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: Upgrade\r\nUpgrade: {}\r\n\r\n",
            protocol::PC_DOOR_PATH,
            self.addr,
            protocol::PC_DOOR_UPGRADE
        )
    }

    /// Opens one connection to the server's API.
    pub async fn open(&self) -> io::Result<Classed<TcpStream>> {
        let opened = tokio::time::timeout(ANSWER, async {
            let mut c = TcpStream::connect(self.addr).await.map_err(down)?;
            let _ = c.set_nodelay(true);
            c.write_all(self.ask().as_bytes()).await?;
            // A byte at a time: what follows the head is the connection's own.
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                if head.len() > HEAD_MAX {
                    return Err(no_door("too long an answer"));
                }
                head.push(c.read_u8().await.map_err(down)?);
            }
            taken(&head)?;
            Ok(c)
        })
        .await
        .map_err(|_| down(io::ErrorKind::TimedOut.into()))??;
        Ok(Classed::new(opened, |_, _| {}))
    }

    /// Whether the server lets this PC's apps in now. Blocking.
    fn probe(&self) -> io::Result<()> {
        let mut c = std::net::TcpStream::connect_timeout(&self.addr, ANSWER).map_err(down)?;
        c.set_read_timeout(Some(ANSWER))?;
        c.set_write_timeout(Some(ANSWER))?;
        c.write_all(self.ask().as_bytes())?;
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > HEAD_MAX {
                return Err(no_door("too long an answer"));
            }
            c.read_exact(&mut b).map_err(down)?;
            head.push(b[0]);
        }
        taken(&head)
    }

    /// The way to it now, as the link's state. Blocking.
    pub fn state(&self) -> LinkState {
        let error = self.probe().err().map(|e| e.to_string());
        LinkState {
            enrolled: true,
            connected: error.is_none(),
            address: Some(self.addr.to_string()),
            error,
            ..LinkState::default()
        }
    }
}

/// The server took the upgrade (`101`).
fn taken(head: &[u8]) -> io::Result<()> {
    let line = String::from_utf8_lossy(head);
    let line = line.lines().next().unwrap_or("");
    match line.split_whitespace().nth(1) {
        Some("101") => Ok(()),
        _ => Err(no_door(line)),
    }
}

fn no_door(answer: &str) -> io::Error {
    io::Error::other(format!(
        "the Vesper server on this PC doesn't let its apps in (it answered \"{answer}\"): is it as new as the Launcher?"
    ))
}

fn down(e: io::Error) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotConnected,
        format!("the Vesper server on this PC isn't running (yet): {e}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_pc() {
        let h = Here::new("http://127.0.0.1:5555").unwrap();
        assert_eq!(h.addr().to_string(), "127.0.0.1:5555");
        assert_eq!(Here::new("http://127.0.0.1:5555/api/v1").unwrap(), h);
        let e = Here::new("http://192.0.2.10:5555").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn the_answer_says_whether_the_apps_get_in() {
        assert!(taken(b"HTTP/1.1 101 Switching Protocols\r\n\r\n").is_ok());
        let old = taken(b"HTTP/1.1 404 Not Found\r\n\r\n").unwrap_err();
        assert!(old.to_string().contains("404 Not Found"), "{old}");
        // Nothing listens there.
        let free = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let st = Here { addr: free }.state();
        assert!(st.enrolled && !st.connected);
        assert!(st.error.unwrap().contains("isn't running"));
    }
}
