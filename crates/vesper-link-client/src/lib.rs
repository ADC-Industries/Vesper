//! # `vesper-link-client` — a PC's link to its Vesper site
//!
//! Owner's decision (`docs/REMOTE-ACCESS-PLAN.md`): all app and machine traffic goes through
//! IDN's link, the LAN included. A PC joins its site as a machine when its Vesper Launcher
//! pairs (the pairing's answer carries an enrolment token, `PairResponse.linkToken`), the
//! Launcher keeps one link per PC, and the apps (Oriel, Transept, Cantor) reach the server
//! through a local proxy, so their frontends keep plain HTTP and WebSocket.
//!
//! - [`node`]: the link: an IDN Node hosted in the Launcher's process with no local API
//!   (IDN's `Config::hosted`), joined by the token ([`node::LinkNode::enrol`]); IDN keeps the
//!   link up (QUIC, or a WebSocket moved to QUIC), reconnecting by itself, and remembers the
//!   site's newest addresses.
//! - [`lan_first`]: the token's addresses with the server's LAN address first (the address
//!   the Launcher paired with), so a PC on site links straight to it.
//! - [`proxy`]: `127.0.0.1:<port>`: each TCP connection an app opens is one stream to the
//!   server's Vesper API over the link ([`protocol::LINK_API_SERVICE`]), bytes copied both
//!   ways (HTTP/1.1 and WebSocket upgrades alike). While the link is down a new connection
//!   waits for it a while, then gets `503`.
//! - [`class`]: the IDN stream class each proxied request is sent in (realtime for the live
//!   sockets, bulk for file transfers, normal otherwise).
//! - [`local`]: the machine's Node's link through its local API, where another Vesper
//!   program (a Vesper server, Vesper Mosaic Display) hosts the machine's one Node
//!   ([`node::LinkNode::machine`]): the Launcher starts no Node of its own there.

pub mod class;
pub mod local;
pub mod node;
pub mod proxy;

use std::io;

/// The site's link addresses on the server's LAN address `host` (a name, an IPv4 address or
/// a bracketed IPv6 one): QUIC first, then the WebSocket. Ports 0 are left out.
pub fn lan_urls(host: &str, http: u16, quic: u16) -> Vec<String> {
    let mut out = Vec::new();
    if quic != 0 {
        out.push(format!("idn://{host}:{quic}"));
    }
    if http != 0 {
        out.push(format!("ws://{host}:{http}/idn/link"));
    }
    out
}

/// The server's host as a link address takes it, from the URL the Launcher reached the
/// server at (`http://192.168.1.10:1666` → `192.168.1.10`; IPv6 kept bracketed).
pub fn server_host(server_url: &str) -> Option<String> {
    let rest = server_url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(server_url);
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if authority.starts_with('[') {
        let end = authority.find(']')?;
        &authority[..=end]
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_string())
}

/// Enrolment token `token` (`IDNJ1-…`) with `first` put before its own addresses (those
/// already in it move up, not twice). The token's proof doesn't cover its addresses, so the
/// site takes it as minted.
pub fn lan_first(token: &str, first: &[String]) -> io::Result<String> {
    let mut t = idn_link::token::Token::decode(token)?;
    let mut urls: Vec<String> = first.to_vec();
    for u in t.urls.drain(..) {
        if !urls.contains(&u) {
            urls.push(u);
        }
    }
    t.urls = urls;
    Ok(t.encode())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_addresses_come_first() {
        let urls = lan_urls("192.168.1.10", 8080, 29206);
        assert_eq!(
            urls,
            [
                "idn://192.168.1.10:29206",
                "ws://192.168.1.10:8080/idn/link"
            ]
        );
        assert_eq!(lan_urls("h", 0, 29206), ["idn://h:29206"]);
        let t = idn_link::token::Token::new(
            &"ab".repeat(32),
            vec![
                "idn://site.example.org:29206".into(),
                "ws://192.168.1.10:8080/idn/link".into(),
            ],
        )
        .unwrap();
        let out = lan_first(&t.encode(), &urls).unwrap();
        let back = idn_link::token::Token::decode(&out).unwrap();
        assert_eq!(
            back.urls,
            [
                "idn://192.168.1.10:29206",
                "ws://192.168.1.10:8080/idn/link",
                "idn://site.example.org:29206"
            ]
        );
        assert_eq!(back.secret, t.secret, "the same token otherwise");
        assert_eq!(back.id, t.id);
        assert!(lan_first("not a token", &urls).is_err());
    }

    #[test]
    fn the_servers_host() {
        assert_eq!(
            server_host("http://192.168.1.10:1666").as_deref(),
            Some("192.168.1.10")
        );
        assert_eq!(
            server_host("https://box.local/api").as_deref(),
            Some("box.local")
        );
        assert_eq!(
            server_host("http://[fd00::5]:1666/").as_deref(),
            Some("[fd00::5]")
        );
        assert_eq!(
            server_host("192.168.1.10:1666").as_deref(),
            Some("192.168.1.10")
        );
        assert_eq!(server_host("http://").as_deref(), None);
    }
}
