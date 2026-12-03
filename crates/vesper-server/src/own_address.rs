//! This machine's own addresses, which content must not make the server reach: a request from
//! loopback is taken for the machine itself (the local-trust rule, the Vesper Launcher's
//! loopback API), so a data feed or a communication action may not point there.
//!
//! Own: `localhost` (and `*.localhost`), loopback and unspecified addresses (also IPv4-mapped /
//! IPv4-compatible IPv6 forms of them), numbers not written as a plain address (`127.1`,
//! `2130706433`, `0x7f.1`), and the addresses of this machine's network interfaces (a
//! link-local address, `169.254.0.0/16` or `fe80::/10`, only when an interface has it: one of
//! another device on the link is that device's). Data feeds refuse every link-local address
//! besides ([`link_local`]).

use std::net::{IpAddr, Ipv4Addr};

/// An address's authority as Vesper reads it ([`authority`]): the host (IPv6 without
/// brackets) and the port when one is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authority {
    /// The host; empty when the address has none (`http://`).
    pub host: String,
    /// The port, when one is written.
    pub port: Option<u16>,
}

impl Authority {
    /// `host[:port]`, IPv6 in brackets: what notices and logs may show (never a user,
    /// password, path or query).
    pub fn shown(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        match self.port {
            Some(p) => format!("{host}:{p}"),
            None => host,
        }
    }
}

/// What an address that can't be read the one way says ([`authority`]).
const AMBIGUOUS: &str = "the address can't be read one way only: write a user name or \
                         password holding '/', '?', '#', '@' or '\\' with % escapes \
                         (%2F, %3F, %23, %40, %5C)";

/// What a port that isn't a number from 0 to 65535 says.
pub const BAD_PORT: &str = "the port is a number from 0 to 65535";

/// Why an authority can't be read.
enum Unread {
    /// The port isn't a number from 0 to 65535 (or the address holds a user name or password
    /// with an unescaped '/', '?' or '#': [`authority`] tells them apart).
    Port,
    /// Anything else (a character no host holds, brackets that don't close).
    Other(String),
}

fn read_host_port(auth: &str) -> Result<Authority, Unread> {
    let auth = auth.trim();
    let (host, port) = if let Some(v6) = auth.strip_prefix('[') {
        let (h, after) = v6
            .split_once(']')
            .ok_or_else(|| Unread::Other("an IPv6 address in brackets has no ']'".to_string()))?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':').ok_or_else(|| {
                Unread::Other("an IPv6 address in brackets is followed by ':port' only".into())
            })?),
        };
        (h, port)
    } else if auth.matches(':').count() > 1 {
        // A bare IPv6 address (no port).
        (auth, None)
    } else {
        match auth.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (auth, None),
        }
    };
    let port = match port {
        None | Some("") => None,
        Some(p) => Some(p.parse::<u16>().map_err(|_| Unread::Port)?),
    };
    if host
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '@' | '[' | ']' | '\\' | '/' | '?' | '#'))
    {
        return Err(Unread::Other(AMBIGUOUS.into()));
    }
    Ok(Authority {
        host: host.to_string(),
        port,
    })
}

/// `host:port`, `host` or `[v6]:port` (no user, path or query): the host and the port (none
/// when it is empty, `host:`). A port that isn't a number from 0 to 65535 is refused
/// ([`BAD_PORT`]).
pub fn host_port(auth: &str) -> Result<Authority, String> {
    read_host_port(auth).map_err(|e| match e {
        Unread::Port => BAD_PORT.to_string(),
        Unread::Other(m) => m,
    })
}

/// The one reader of an address after its scheme (`user:pw@host:port/path?query`), as HTTP
/// clients read it: the authority ends at the first `/`, `?`, `#` (or `\`); its host and
/// port follow its last `@`. An `@` in the path or query is the path's or query's.
///
/// Refused where programs would read different hosts (rather than guessing which): a `\`
/// before the path (some take it for `/`, some for part of the host), and a port that isn't
/// a number when an `@` follows (a password holding `/`, `?` or `#` unescaped, `u:p/w@host`,
/// which a naive reader takes for `host`). A port that isn't a number from 0 to 65535 and no
/// `@` after it is just that ([`BAD_PORT`]). An empty host (`http://`) is read as empty:
/// callers decide.
pub fn authority(rest: &str) -> Result<Authority, String> {
    let rest = rest.trim();
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    if rest[end..].starts_with('\\') {
        return Err(AMBIGUOUS.into());
    }
    let auth = &rest[..end];
    let hostport = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    read_host_port(hostport).map_err(|e| match e {
        Unread::Port if rest[end..].contains('@') => AMBIGUOUS.to_string(),
        Unread::Port => BAD_PORT.to_string(),
        Unread::Other(m) => m,
    })
}

/// An address split at `://`: its scheme (lower case) and the rest; `default` when it has
/// none.
pub fn split_scheme<'a>(address: &'a str, default: &str) -> (String, &'a str) {
    let a = address.trim();
    match a.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => (default.to_string(), a),
    }
}

/// A URL as notices and logs show it: `scheme://host:port` only (no user, password, path or
/// query: they may hold a device's secrets); one that can't be read ([`authority`]) is
/// shown without its address.
pub fn shown_http(address: &str) -> String {
    let (scheme, rest) = split_scheme(address, "http");
    match authority(rest) {
        Ok(a) => format!("{scheme}://{}", a.shown()),
        Err(_) => format!("{scheme}://(address not shown)"),
    }
}

fn own_v4(a: Ipv4Addr) -> bool {
    a.is_loopback() || a.is_unspecified()
}

/// The IPv4 address an IPv6 one stands for (IPv4-mapped or IPv4-compatible).
fn v4_in(a: std::net::Ipv6Addr) -> Option<Ipv4Addr> {
    a.to_ipv4_mapped().or_else(|| {
        let s = a.segments();
        (s[..6] == [0; 6])
            .then(|| Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8))
    })
}

/// An address of this machine by its kind (loopback, unspecified, in any IPv6 form), not
/// counting the interfaces' addresses ([`own_ip`] does).
pub fn local_kind(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => own_v4(a),
        IpAddr::V6(a) => a.is_loopback() || a.is_unspecified() || v4_in(a).is_some_and(own_v4),
    }
}

/// A link-local address (`169.254.0.0/16`, `fe80::/10`, in any IPv6 form).
pub fn link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => {
            (a.segments()[0] & 0xffc0) == 0xfe80 || v4_in(a).is_some_and(|v| v.is_link_local())
        }
    }
}

/// `ip` is this machine's: [`local_kind`], or one of its interfaces' addresses (`interfaces`,
/// as [`crate::machine::addresses`] lists them).
pub fn own_ip_among(ip: IpAddr, interfaces: &[IpAddr]) -> bool {
    let plain = match ip {
        IpAddr::V6(a) => v4_in(a).map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    local_kind(ip) || local_kind(plain) || interfaces.contains(&ip) || interfaces.contains(&plain)
}

/// `ip` is this machine's (see the module docs).
pub fn own_ip(ip: IpAddr) -> bool {
    let interfaces: Vec<IpAddr> = crate::machine::addresses()
        .into_iter()
        .map(|a| a.ip)
        .collect();
    own_ip_among(ip, &interfaces)
}

/// A host name or address as written that is this machine's (see the module docs); a name
/// is looked up only when it is used ([`own_ip`] on each address it resolves to). A '%' and
/// what follows may be a zone the system's lookup leaves out (`::1%lo`, or `%25lo` as a URL
/// writes it: read as `::1`), or part of a name: the host is checked both whole and up to its
/// first '%', and either being this machine's makes it this machine's (`127.0.0.1%lo`,
/// `127.1%lo`, `0x7f.1%25lo`, `localhost%eth0` and `a%b.localhost` all are).
pub fn own_host(host: &str) -> bool {
    own_plain_host(host) || host.split_once('%').is_some_and(|(h, _)| own_plain_host(h))
}

/// [`own_host`] for a host read as written, zone and all.
fn own_plain_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() {
        // No host (an action still to fill in): nothing to reach.
        return false;
    }
    if h == "localhost" || h.ends_with(".localhost") {
        return true;
    }
    match h.parse::<IpAddr>() {
        Ok(ip) => own_ip(ip),
        Err(_) => {
            h.chars().all(|c| c.is_ascii_digit() || c == '.')
                || h.starts_with("0x")
                || h.contains(".0x")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review 6: an IPv6 zone doesn't hide this machine's address.
    #[test]
    fn an_ipv6_zone_is_no_part_of_the_address() {
        for h in ["::1%lo", "::1%25lo", "::ffff:127.0.0.1%eth0", "::%1"] {
            assert!(own_host(h), "{h}");
        }
        assert!(!own_host("2001:db8::1%eth0"));
    }

    /// Reviews 7 and 8: a host with a '%' is checked whole and up to its first '%': this
    /// machine's when either is (an IP address or one of the numeric and localhost forms
    /// before a zone, a name ending in `.localhost` with a '%' in it).
    #[test]
    fn a_host_with_a_percent_is_checked_whole_and_before_it() {
        for h in [
            "a%b.localhost",
            "%.localhost",
            "x%y.localhost.",
            "127.0.0.1%lo",
            "::1%lo",
            // Review 8: the numeric and localhost forms before a zone.
            "127.1%lo",
            "0x7f.1%25lo",
            "0x7f.0.0.1%eth0",
            "2130706433%1",
            "localhost%eth0",
            "LOCALHOST.%x",
            "api.localhost%25lo",
            "0.0.0.0%lo",
        ] {
            assert!(own_host(h), "{h}");
        }
        for h in [
            "a%b.example.org",
            "%",
            "%lo",
            "192.0.2.10%eth0",
            "cam.local%25lo",
        ] {
            assert!(!own_host(h), "{h}");
        }
    }

    #[test]
    fn this_machines_addresses_in_every_form() {
        for h in [
            "localhost",
            "LOCALHOST.",
            "api.localhost",
            "127.0.0.1",
            "127.1",
            "2130706433",
            "0x7f.0.0.1",
            "0.0.0.0",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::127.0.0.1",
        ] {
            assert!(own_host(h), "{h}");
        }
        for h in [
            "192.0.2.10",
            "example.org",
            "2001:db8::1",
            "::ffff:192.0.2.1",
            // Link-local: another device's, unless an interface here has it (below).
            "169.254.1.2",
            "fe80::1",
        ] {
            assert!(!own_host(h), "{h}");
        }
        for ll in ["169.254.1.2", "fe80::1", "::ffff:169.254.1.2"] {
            let ip: IpAddr = ll.parse().unwrap();
            assert!(link_local(ip), "{ll}");
            assert!(!own_ip_among(ip, &[]), "{ll}");
        }
        let ll4: IpAddr = "169.254.1.2".parse().unwrap();
        let ll6: IpAddr = "fe80::1".parse().unwrap();
        assert!(own_ip_among(ll4, &[ll4]));
        assert!(own_ip_among("::ffff:169.254.1.2".parse().unwrap(), &[ll4]));
        assert!(own_ip_among(ll6, &[ll6]));
        assert!(!link_local("192.0.2.1".parse().unwrap()));
        // An interface's address is the machine's too.
        let lan: IpAddr = "192.0.2.7".parse().unwrap();
        assert!(own_ip_among(lan, &[lan]));
        assert!(own_ip_among("::ffff:192.0.2.7".parse().unwrap(), &[lan]));
        assert!(!own_ip_among("192.0.2.8".parse().unwrap(), &[lan]));
        assert!(!own_host(""), "no host is nothing to reach");
    }

    fn host(rest: &str) -> String {
        authority(rest).unwrap().host
    }

    /// Review 4: one reader for every address, the authority as HTTP clients read it.
    #[test]
    fn one_reader_takes_the_authority_as_http_clients_do() {
        assert_eq!(host("user:pw@[::1]:80/x?y"), "::1");
        assert_eq!(
            authority("example.org:8080/path").unwrap(),
            Authority {
                host: "example.org".into(),
                port: Some(8080)
            }
        );
        assert_eq!(host("u:p@ss@192.0.2.9:80/x"), "192.0.2.9");
        // An '@' in the path or query is the path's or query's.
        assert_eq!(
            host("cdn.example.org/@church/events.csv"),
            "cdn.example.org"
        );
        assert_eq!(host("example.org/feed.csv?tag=@"), "example.org");
        assert_eq!(host("example.org/go?to=a@127.0.0.1"), "example.org");
        assert_eq!(host("example.org?v=a@1"), "example.org");
        assert_eq!(host("example.org#a@1"), "example.org");
        // No host: read as empty.
        assert_eq!(host(""), "");
        assert_eq!(host("/x"), "");
        assert_eq!(host("[2001:db8::1]"), "2001:db8::1");
        // Ambiguous: refused, never guessed.
        for rest in [
            "u:p/w@192.0.2.9:80/x",
            "u:p?w@192.0.2.9/x",
            "u:p#w@192.0.2.9",
            "example.org\\@127.0.0.1/a.csv",
            "[::1/x",
            "[::1]x/",
        ] {
            let e = authority(rest).unwrap_err();
            assert!(
                e.contains("% escapes") || e.contains("']'") || e.contains("':port' only"),
                "{rest}: {e}"
            );
        }
        assert_eq!(host_port("192.0.2.10:5959").unwrap().host, "192.0.2.10");
        assert_eq!(
            host_port("[2001:db8::1]:5959").unwrap(),
            Authority {
                host: "2001:db8::1".into(),
                port: Some(5959)
            }
        );
        assert_eq!(host_port("2001:db8::1").unwrap().port, None);
    }

    /// Review 5: a port that isn't a number from 0 to 65535 says so (not the user-name advice
    /// meant for an unescaped password); an empty port (`host:`) reads as none.
    #[test]
    fn a_bad_port_has_its_own_message() {
        for rest in [
            "lights.local:99999/go",
            "example.org:http/x",
            "cam.local:65536",
            "[2001:db8::1]:70000/x",
        ] {
            assert_eq!(authority(rest).unwrap_err(), BAD_PORT, "{rest}");
        }
        assert_eq!(host_port("192.0.2.10:x").unwrap_err(), BAD_PORT);
        // With an '@' after it, it may be a password holding '/': ambiguous.
        assert!(
            authority("u:p/w@192.0.2.9/x")
                .unwrap_err()
                .contains("% escapes")
        );
        for (rest, port) in [
            ("cam.local:/x", None),
            ("cam.local:0/x", Some(0)),
            ("cam.local:65535", Some(65535)),
        ] {
            let a = authority(rest).unwrap();
            assert_eq!((a.host.as_str(), a.port), ("cam.local", port), "{rest}");
        }
    }

    #[test]
    fn shown_http_is_scheme_host_and_port_only() {
        for (a, want) in [
            (
                " HTTPS://admin:secret@lights.example:8080/scene?token=abc",
                "https://lights.example:8080",
            ),
            ("http://u:p@ss@[2001:db8::1]:9/x", "http://[2001:db8::1]:9"),
            // Review 4: an '@' in the query never makes the query shown.
            (
                "http://cam.local/cgi?login=admin@site.example&pwd=Secret1",
                "http://cam.local",
            ),
            // Unreadable: no part of the address shown.
            (
                "http://u:pa/ss@192.0.2.9:81/x",
                "http://(address not shown)",
            ),
            ("http://u:pa?ss@192.0.2.9/x", "http://(address not shown)"),
        ] {
            let s = shown_http(a);
            assert_eq!(s, want, "{a}");
            assert!(
                !s.contains("pa/ss")
                    && !s.contains("pa?ss")
                    && !s.contains("u:p")
                    && !s.contains("secret")
                    && !s.contains("Secret1"),
                "{s}"
            );
        }
    }
}
