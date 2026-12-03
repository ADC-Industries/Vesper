//! Communication actions ([`model::ActionKind::Communication`]): a message to another device on
//! the network, sent when a slide or macro runs the action.
//!
//! - **UDP**: one datagram with the message's bytes to `host:port`.
//! - **TCP**: connect to `host:port`, send the message's bytes, close.
//! - **HTTP**: a `GET`, `POST` or `PUT` to the URL (`http://` or `https://`), the message as
//!   the body (none when empty); any answer counts as sent.
//!
//! UDP and TCP messages are text with escapes for control bytes (`\r`, `\n`, `\t`, `\0`,
//! `\\` and `\xHH`), as switchers and lighting desks expect them ([`unescape`]); a UDP one is
//! at most [`MAX_UDP`] bytes. Sending runs on a blocking thread of its own; one action takes
//! at most [`TIMEOUT`] in all (looking up the name, connecting to each address it resolves to
//! in turn, sending; an HTTP answer included), so one device that doesn't answer delays the
//! actions after it by that much at most. A failure is announced to the operator (a notice,
//! the address [`shown`] without user, password, path or query) and logged, never retried.
//!
//! **Never this machine** ([`crate::own_address`]): the server and its Launcher take a
//! loopback request for the machine itself, so an action may not reach it. Refused when the
//! action is saved ([`check_address`]) and when it runs (every address a name resolves to;
//! HTTP follows no redirects).

use model::{CommProtocol, HttpMethod};
use std::io::Write as _;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

/// How long one action may take in all: name lookup, connecting (every address), sending and
/// an HTTP answer.
pub const TIMEOUT: Duration = Duration::from_secs(3);

/// Longest message, bytes.
pub const MAX_MESSAGE: usize = 64 * 1024;

/// Longest UDP message (after escapes): what one datagram carries.
pub const MAX_UDP: usize = 65_507;

/// The bytes a UDP or TCP message stands for (see the module docs). An escape that isn't one
/// is kept as written.
pub fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' || i + 1 >= b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let esc = match b[i + 1] {
            b'r' => Some((b'\r', 2)),
            b'n' => Some((b'\n', 2)),
            b't' => Some((b'\t', 2)),
            b'0' => Some((0, 2)),
            b'\\' => Some((b'\\', 2)),
            b'x' | b'X' => b
                .get(i + 2..i + 4)
                .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
                .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
                .map(|v| (v, 4)),
            _ => None,
        };
        match esc {
            Some((v, n)) => {
                out.push(v);
                i += n;
            }
            None => {
                out.push(b'\\');
                i += 1;
            }
        }
    }
    out
}

/// Where an action sends to, as notices, logs and refusals show it: a UDP / TCP address's
/// `host:port` as [`socket_host`] reads it, an HTTP address's `scheme://host:port` (no user,
/// password, path or query: they may hold a device's secrets). One that can't be read is
/// shown without its address (it may be a URL with a password, or a password typed there).
pub fn shown(protocol: CommProtocol, address: &str) -> String {
    let a = address.trim();
    let socket = || {
        socket_host(a).map(|(host, port)| {
            if host.contains(':') {
                format!("[{host}]:{port}")
            } else {
                format!("{host}:{port}")
            }
        })
    };
    match protocol {
        CommProtocol::Http => crate::own_address::shown_http(a),
        CommProtocol::Unknown if a.contains("://") => crate::own_address::shown_http(a),
        _ => socket().unwrap_or_else(|_| NOT_SHOWN.to_string()),
    }
}

/// An address that can't be read, as [`shown`] shows it.
const NOT_SHOWN: &str = "(address not shown)";

/// What a UDP / TCP address that isn't `host:port` says.
pub const NOT_HOST_PORT: &str = "a TCP or UDP address is host:port (an IPv6 one [address]:port)";

/// The host and port of a UDP / TCP address, read as the system's name lookup reads it when
/// the action runs ([`resolve`]: Rust's `to_socket_addrs`): `ip:port` or `[v6]:port` as an
/// address; else the host is what comes before the **last** `:` (so `::1:9000` is `::1`, port
/// 9000), the port a number from 0 to 65535. No host (`:9000`), no port, a URL, a host
/// holding a space, `[`, `]`, `@`, `/`, `\`, `?` or `#`, or a host holding ':' that isn't an
/// IPv6 address (`admin:secret:9000`) is refused; the messages never hold
/// the address (it may hold a password).
fn socket_host(address: &str) -> Result<(String, u16), String> {
    let address = address.trim();
    if let Ok(sa) = address.parse::<std::net::SocketAddr>() {
        return Ok((sa.ip().to_string(), sa.port()));
    }
    if address.contains("://") {
        return Err("a TCP or UDP address is host:port, not a URL".into());
    }
    let Some((host, port)) = address.rsplit_once(':') else {
        return Err(NOT_HOST_PORT.into());
    };
    let port = port
        .parse::<u16>()
        .map_err(|_| crate::own_address::BAD_PORT.to_string())?;
    if host.is_empty() {
        return Err("the address has no host".into());
    }
    if host
        .chars()
        .any(|c| c.is_whitespace() || "[]@/\\?#".contains(c))
    {
        return Err(NOT_HOST_PORT.into());
    }
    // A ':' belongs to an IPv6 address only (its zone allowed): `user:pass:9000` is no host.
    if host.contains(':')
        && host
            .split_once('%')
            .map_or(host, |(ip, _)| ip)
            .parse::<std::net::Ipv6Addr>()
            .is_err()
    {
        return Err(NOT_HOST_PORT.into());
    }
    Ok((host.to_string(), port))
}

/// A UDP / TCP address's form alone ([`socket_host`]): `Err` says why it can't be read.
pub fn check_socket_form(address: &str) -> Result<(), String> {
    socket_host(address).map(|_| ())
}

/// An action not filled in yet, skipped when it runs: no address, or an address that is a
/// scheme without a host (`http://`, as Oriel's Add Action starts an HTTP one; also what is
/// left of it when its protocol is changed). One that can't be read isn't: it fails when
/// sent, saying so.
pub fn unfinished(protocol: CommProtocol, address: &str) -> bool {
    let a = address.trim();
    if a.is_empty() {
        return true;
    }
    match protocol {
        CommProtocol::Http => {
            crate::own_address::authority(crate::own_address::split_scheme(a, "http").1)
                .is_ok_and(|auth| auth.host.is_empty())
        }
        _ => a.split_once("://").is_some_and(|(scheme, rest)| {
            rest.trim().is_empty()
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        }),
    }
}

/// An HTTP action's address is an `http://` or `https://` URL (any case), the only ones
/// [`send`] sends to: another scheme (`ws://`, `ftp://`) or none (`cam.local/cue`) is refused,
/// the message showing no more than [`shown`] (an address without a scheme not at all).
pub fn check_http_scheme(address: &str) -> Result<(), String> {
    let a = address.trim();
    match a.split_once("://") {
        Some((s, _)) if s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https") => Ok(()),
        Some(_) => Err(format!(
            "{} isn't an http:// or https:// address",
            shown(CommProtocol::Http, a)
        )),
        None => Err("an HTTP address starts with http:// or https://".to_string()),
    }
}

/// An action's address as it is saved: refused when it names this machine
/// ([`crate::own_address`]: the server and its Launcher take loopback requests for the
/// machine itself), and an HTTP address that programs would read differently
/// ([`crate::own_address::authority`]), or that isn't an `http://` or `https://` URL
/// ([`check_http_scheme`]). Names are looked up when the action runs ([`send`]). An address
/// not filled in yet is allowed ([`unfinished`]: empty, `http://` as Oriel's Add Action starts
/// one, an import leaves it to fill in): the action is skipped. A UDP / TCP
/// address is read as the name lookup reads it ([`socket_host`]); one it can't read is
/// refused. A protocol of a newer version ([`CommProtocol::Unknown`], never sent here) is
/// refused only when a host read from it (as `host:port` or as a URL) is this machine. The
/// messages show no more of the address than [`shown`].
pub fn check_address(protocol: CommProtocol, address: &str) -> Result<(), String> {
    let a = address.trim();
    if protocol == CommProtocol::Http && !a.is_empty() {
        check_http_scheme(a)?;
    }
    if unfinished(protocol, a) {
        return Ok(());
    }
    let own = |what: String| {
        Err(format!(
            "{what} is this machine: a communication action sends to another device"
        ))
    };
    let url_authority = || {
        let (_, rest) = crate::own_address::split_scheme(a, "http");
        crate::own_address::authority(rest)
    };
    let host = match protocol {
        CommProtocol::Http => {
            url_authority()
                .map_err(|e| format!("{}: {e}", shown(protocol, a)))?
                .host
        }
        CommProtocol::Tcp | CommProtocol::Udp => socket_host(a)?.0,
        CommProtocol::Unknown => {
            let socket = socket_host(a).ok();
            let url = url_authority().ok();
            let own_socket = socket
                .as_ref()
                .is_some_and(|(h, _)| crate::own_address::own_host(h));
            let own_url = url
                .as_ref()
                .is_some_and(|auth| crate::own_address::own_host(&auth.host));
            if !own_socket && !own_url {
                return Ok(());
            }
            // Name the host that was refused: the socket form when it is the one read (and
            // `shown` reads it), else the authority read as a URL.
            return match url {
                Some(auth) if !own_socket && !a.contains("://") => own(auth.shown()),
                _ => own(shown(protocol, a)),
            };
        }
    };
    if crate::own_address::own_host(&host) {
        return own(shown(protocol, a));
    }
    Ok(())
}

/// The bytes a message stands for, checked against the protocol's limit.
fn payload(protocol: CommProtocol, message: &str) -> Result<Vec<u8>, String> {
    if message.len() > MAX_MESSAGE {
        return Err(format!("the message is longer than {MAX_MESSAGE} bytes"));
    }
    let bytes = match protocol {
        CommProtocol::Http => message.as_bytes().to_vec(),
        _ => unescape(message),
    };
    if protocol == CommProtocol::Udp && bytes.len() > MAX_UDP {
        return Err(format!("a UDP message is at most {MAX_UDP} bytes"));
    }
    Ok(bytes)
}

/// [`payload`]'s check alone (a saved action).
pub fn check_message(protocol: CommProtocol, message: &str) -> Result<(), String> {
    payload(protocol, message).map(|_| ())
}

/// Listeners of this machine a test sends to, taken as another device's (only tests call
/// [`allow_test_target`], built with the `test-hooks` feature; the server never does).
static TEST_TARGETS: std::sync::Mutex<Vec<SocketAddr>> = std::sync::Mutex::new(Vec::new());

/// Lets actions reach `addr` on this machine while the returned guard lives: for tests, whose
/// listeners can only be here.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[must_use = "the address is allowed only while the guard lives"]
pub fn allow_test_target(addr: SocketAddr) -> TestTarget {
    TEST_TARGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(addr);
    TestTarget(addr)
}

/// [`allow_test_target`]'s guard: dropping it takes the address back.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub struct TestTarget(SocketAddr);

#[cfg(feature = "test-hooks")]
impl Drop for TestTarget {
    fn drop(&mut self) {
        let mut t = TEST_TARGETS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = t.iter().position(|a| *a == self.0) {
            t.remove(i);
        }
    }
}

/// `to` is this machine's (and not a test's listener).
fn refused(to: &SocketAddr) -> bool {
    crate::own_address::own_ip(to.ip())
        && !TEST_TARGETS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(to)
}

/// What is left of `deadline`; an error once it has passed.
fn left(deadline: Instant) -> Result<Duration, String> {
    let d = deadline.saturating_duration_since(Instant::now());
    if d.is_zero() {
        return Err(format!("no answer within {} s", TIMEOUT.as_secs()));
    }
    Ok(d)
}

/// Every address `host:port` resolves to, looked up by `deadline` (on a thread of its own:
/// the system's lookup has no timeout); refused when any of them is this machine.
fn resolve(address: &str, deadline: Instant) -> Result<Vec<SocketAddr>, String> {
    let a = address.trim();
    let shown = shown(CommProtocol::Tcp, a);
    let (tx, rx) = std::sync::mpsc::channel();
    let name = a.to_string();
    std::thread::Builder::new()
        .name("comm-lookup".into())
        .spawn(move || {
            let _ = tx.send(name.to_socket_addrs().map(Iterator::collect::<Vec<_>>));
        })
        .map_err(|e| e.to_string())?;
    let all: Vec<SocketAddr> = match rx.recv_timeout(left(deadline)?) {
        Ok(r) => r.map_err(|e| format!("{shown} isn't a host:port address ({e})"))?,
        Err(_) => return Err(format!("{shown} wasn't found in time")),
    };
    if all.is_empty() {
        return Err(format!("{shown} wasn't found"));
    }
    if all.iter().any(refused) {
        return Err(format!(
            "{shown} is this machine: a communication action sends to another device"
        ));
    }
    Ok(all)
}

/// The HTTP client's resolver: an address of this machine is refused (a name may resolve
/// there, the saved check can't tell).
#[derive(Debug, Default)]
struct NotThisMachine(ureq::unversioned::resolver::DefaultResolver);

impl ureq::unversioned::resolver::Resolver for NotThisMachine {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        if found.iter().any(refused) {
            return Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "it is this machine: a communication action sends to another device",
            )));
        }
        Ok(found)
    }
}

/// Sends a communication action's message (see the module docs). Errors never hold more of
/// the address than [`shown`].
pub fn send(
    protocol: CommProtocol,
    address: &str,
    message: &str,
    method: HttpMethod,
) -> Result<(), String> {
    let bytes = payload(protocol, message)?;
    let deadline = Instant::now() + TIMEOUT;
    match protocol {
        CommProtocol::Udp => {
            // Each address in turn (its family's socket) until one takes the datagram.
            let mut last = String::new();
            for to in resolve(address, deadline)? {
                let any: SocketAddr = if to.is_ipv4() {
                    ([0, 0, 0, 0], 0).into()
                } else {
                    (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
                };
                let sent = UdpSocket::bind(any).and_then(|sock| {
                    sock.set_write_timeout(Some(left(deadline).map_err(std::io::Error::other)?))?;
                    sock.send_to(&bytes, to)
                });
                match sent {
                    Ok(_) => return Ok(()),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(last)
        }
        CommProtocol::Tcp => {
            // Each address in turn until one connects, all of them within the deadline.
            let mut last = String::new();
            for to in resolve(address, deadline)? {
                let mut s = match TcpStream::connect_timeout(&to, left(deadline)?) {
                    Ok(s) => s,
                    Err(e) => {
                        last = e.to_string();
                        continue;
                    }
                };
                s.set_write_timeout(Some(left(deadline)?))
                    .map_err(|e| e.to_string())?;
                s.write_all(&bytes).map_err(|e| e.to_string())?;
                s.flush().map_err(|e| e.to_string())?;
                let _ = s.shutdown(std::net::Shutdown::Both);
                return Ok(());
            }
            Err(last)
        }
        CommProtocol::Http => {
            let url = address.trim();
            check_http_scheme(url)?;
            // Read the one way (the HTTP client reads it so too), with a host.
            let (_, rest) = crate::own_address::split_scheme(url, "http");
            let auth = crate::own_address::authority(rest)
                .map_err(|e| format!("{}: {e}", shown(protocol, url)))?;
            if auth.host.is_empty() {
                return Err(format!("{} has no host", shown(protocol, url)));
            }
            // This machine is refused once the name is resolved (`NotThisMachine`). No redirects: one could lead to this machine, or take the body elsewhere.
            let config = ureq::Agent::config_builder()
                .timeout_global(Some(TIMEOUT))
                .http_status_as_error(false)
                .max_redirects(0)
                .proxy(None)
                .user_agent(format!("Vesper/{}", crate::VERSION))
                .build();
            let agent = ureq::Agent::with_parts(
                config,
                ureq::unversioned::transport::DefaultConnector::default(),
                NotThisMachine::default(),
            );
            let r = match method {
                HttpMethod::Get => agent.get(url).call(),
                HttpMethod::Post if bytes.is_empty() => agent.post(url).send_empty(),
                HttpMethod::Post => agent.post(url).send(&bytes[..]),
                HttpMethod::Put if bytes.is_empty() => agent.put(url).send_empty(),
                HttpMethod::Put => agent.put(url).send(&bytes[..]),
                HttpMethod::Unknown => return Err("unknown HTTP method".into()),
            };
            r.map(|_| ()).map_err(|e| match e {
                // Its message holds the whole address.
                ureq::Error::BadUri(_) | ureq::Error::Http(_) => {
                    format!("{} isn't a valid address", shown(protocol, url))
                }
                e => e.to_string(),
            })
        }
        CommProtocol::Unknown => Err("unknown protocol".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_stand_for_bytes() {
        assert_eq!(unescape(r"GO 1\r\n"), b"GO 1\r\n");
        assert_eq!(unescape(r"\x02PWR\x03"), [2, b'P', b'W', b'R', 3]);
        assert_eq!(unescape(r"a\\b\t\0"), b"a\\b\t\0");
        // Not escapes: kept as written.
        assert_eq!(unescape(r"\q \xZZ end\"), br"\q \xZZ end\");
        // A sign isn't a hex digit.
        assert_eq!(unescape(r"\x+1\x-1"), br"\x+1\x-1");
    }

    #[test]
    fn this_machine_is_never_a_target() {
        for (p, a) in [
            (CommProtocol::Tcp, "127.0.0.1:9"),
            (CommProtocol::Udp, "localhost:7000"),
            (CommProtocol::Udp, "[::1]:7000"),
            (CommProtocol::Tcp, "127.1:5555"),
            (
                CommProtocol::Http,
                "http://user:pw@[::ffff:127.0.0.1]:5556/launcher/v1/x",
            ),
            (CommProtocol::Http, "HTTP://0.0.0.0/"),
        ] {
            let e = check_address(p, a).unwrap_err();
            assert!(e.contains("is this machine"), "{a}: {e}");
            assert!(!e.contains("pw"), "{e}");
            let e = send(p, a, "x", HttpMethod::Post).unwrap_err();
            assert!(e.contains("this machine"), "{a}: {e}");
        }
        check_address(CommProtocol::Tcp, "192.0.2.10:9000").unwrap();
        check_address(CommProtocol::Http, "https://example.org/go").unwrap();
        check_address(CommProtocol::Udp, "").unwrap();
    }

    /// Review 5: a TCP / UDP address is read as the name lookup reads it (the host before the
    /// last ':'), so odd IPv6 forms of this machine are refused at save; so is an address
    /// without a host or a port that lookup couldn't read.
    #[test]
    fn tcp_and_udp_addresses_are_read_as_the_lookup_reads_them() {
        for a in ["::1:9000", "::ffff:127.0.0.1:5556", "0:0:0:0:0:0:0:1:80"] {
            for p in [CommProtocol::Tcp, CommProtocol::Udp] {
                let e = check_address(p, a).unwrap_err();
                assert!(e.contains("is this machine"), "{a}: {e}");
            }
        }
        for (a, why) in [
            (":9000", "no host"),
            ("192.0.2.10", "host:port"),
            ("192.0.2.10:99999", "0 to 65535"),
            ("192.0.2.10:", "0 to 65535"),
            ("[cam.local]:80", "host:port"),
        ] {
            let e = check_address(CommProtocol::Tcp, a).unwrap_err();
            assert!(e.contains(why), "{a}: {e}");
        }
        for a in [
            "192.0.2.10:9000",
            "[2001:db8::1]:9000",
            "cam.local:0",
            "2001:db8::1:80",
        ] {
            check_address(CommProtocol::Udp, a).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
    }

    /// Review 6: what is left of an HTTP address when the protocol changes to TCP or UDP
    /// (`http://`) is unfinished, not refused; a filled-in URL is refused saying so.
    #[test]
    fn a_leftover_url_scheme_is_unfinished_for_tcp_and_udp() {
        for p in [CommProtocol::Tcp, CommProtocol::Udp] {
            assert!(unfinished(p, "http://"));
            assert!(unfinished(p, " HTTPS:// "));
            check_address(p, "http://").unwrap();
            let e = check_address(p, "http://cam.local/cue").unwrap_err();
            assert!(e.contains("not a URL"), "{e}");
            assert!(!unfinished(p, "://"));
        }
    }

    /// Review 6: a protocol of a newer version is never refused for its address's form, only
    /// when a host read from it is this machine.
    #[test]
    fn an_unknown_protocols_address_is_refused_only_for_this_machine() {
        for a in ["ws://cam.local/cue", "cue-board", "cam.local", "[x]"] {
            check_address(CommProtocol::Unknown, a).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
        for a in [
            "ws://127.0.0.1/cue",
            "localhost:9000",
            "ws://user:pw@[::1]:80/x",
        ] {
            let e = check_address(CommProtocol::Unknown, a).unwrap_err();
            assert!(
                e.contains("is this machine") && !e.contains("pw"),
                "{a}: {e}"
            );
        }
    }

    /// Review 7: a host holding ':' is an IPv6 address or nothing, so a password typed into
    /// the address is never read as a host (nor shown).
    #[test]
    fn a_colon_in_a_host_is_an_ipv6_address_only() {
        for a in ["admin:secret:9000", "a:b:c:80", "cam.local:x:80"] {
            for p in [CommProtocol::Tcp, CommProtocol::Udp] {
                let e = check_address(p, a).unwrap_err();
                assert!(e.contains("host:port") && !e.contains("secret"), "{a}: {e}");
                assert_eq!(shown(p, a), NOT_SHOWN, "{a}");
            }
        }
        for a in ["fe80::1%eth0:9000", "2001:db8::1%2:80"] {
            check_address(CommProtocol::Tcp, a).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
    }

    /// Review 7: a '%' in a name is no IPv6 zone: `x%y.localhost` is this machine.
    #[test]
    fn a_percent_in_a_name_doesnt_hide_this_machine() {
        for (p, a) in [
            (CommProtocol::Tcp, "x%y.localhost:9000"),
            (CommProtocol::Http, "http://%.localhost:5556/"),
            (CommProtocol::Http, "http://a%b.localhost/feed.csv"),
            // Review 8: the numeric and localhost forms before a zone.
            (CommProtocol::Tcp, "127.1%lo:9000"),
            (CommProtocol::Udp, "localhost%eth0:9000"),
            (CommProtocol::Tcp, "2130706433%1:9000"),
            (CommProtocol::Http, "http://0x7f.1%25lo/"),
            (CommProtocol::Http, "http://[::1%25lo]:80/"),
        ] {
            let e = check_address(p, a).unwrap_err();
            assert!(e.contains("is this machine"), "{a}: {e}");
        }
    }

    /// Review 7: an unknown protocol's address of this machine read only as a URL authority
    /// names that host in the refusal (never its user or password).
    #[test]
    fn an_unknown_protocols_refusal_names_the_host_read() {
        for (a, want) in [
            ("localhost", "localhost is this machine"),
            ("user:pw@localhost", "localhost is this machine"),
            ("127.0.0.1/x", "127.0.0.1 is this machine"),
            ("localhost:9000", "localhost:9000 is this machine"),
            ("ws://user:pw@[::1]:80/x", "ws://[::1]:80 is this machine"),
        ] {
            let e = check_address(CommProtocol::Unknown, a).unwrap_err();
            assert!(e.starts_with(want) && !e.contains("pw"), "{a}: {e}");
        }
    }

    /// Review 6: an IPv6 zone doesn't hide this machine (TCP / UDP and HTTP).
    #[test]
    fn an_ipv6_zone_doesnt_hide_this_machine() {
        for (p, a) in [
            (CommProtocol::Tcp, "::1%lo:9000"),
            (CommProtocol::Udp, "::ffff:127.0.0.1%eth0:7000"),
            (CommProtocol::Http, "http://[::1%25lo]:5556/x"),
            (CommProtocol::Http, "http://[::1%lo]/"),
        ] {
            let e = check_address(p, a).unwrap_err();
            assert!(e.contains("is this machine"), "{a}: {e}");
        }
        check_address(CommProtocol::Tcp, "2001:db8::1%eth0:9000").unwrap();
    }

    /// Review 6: TCP / UDP refusals and notices show no more of the address than its
    /// `host:port` as read (an unreadable one may hold a password).
    #[test]
    fn tcp_and_udp_refusals_show_no_secrets() {
        for a in [
            "admin:secret@cam.local:9000",
            "http://admin:secret@cam.local/x",
            "cam secret:80",
        ] {
            let e = check_address(CommProtocol::Tcp, a).unwrap_err();
            assert!(!e.contains("secret"), "{a}: {e}");
            assert_eq!(shown(CommProtocol::Udp, a), "(address not shown)");
        }
        assert_eq!(
            shown(CommProtocol::Tcp, "2001:db8::1:80"),
            "[2001:db8::1]:80"
        );
        let e = check_address(CommProtocol::Tcp, "127.0.0.1:80").unwrap_err();
        assert!(e.starts_with("127.0.0.1:80 is this machine"), "{e}");
    }

    /// Review 5: an action not filled in yet is skipped when it runs (no notice).
    #[test]
    fn unfinished_actions_are_skipped() {
        assert!(unfinished(CommProtocol::Http, "http://"));
        assert!(unfinished(CommProtocol::Http, " https:// "));
        assert!(unfinished(CommProtocol::Tcp, "  "));
        assert!(!unfinished(CommProtocol::Http, "http://cam.local/go"));
        assert!(!unfinished(CommProtocol::Tcp, ":9000"));
        // One that can't be read isn't unfinished: it fails when sent.
        assert!(!unfinished(CommProtocol::Http, "http://u:p/w@192.0.2.9/x"));
    }

    /// Review 4: Oriel's Add Action starts an HTTP action as `http://`; it saves (and is
    /// skipped when it runs). An '@' in the path or query is no host.
    #[test]
    fn an_http_action_without_a_host_yet_saves() {
        for a in [
            "http://",
            "https://",
            "http://example.org/api?to=@",
            "http://example.org/?v=a@1",
            "http://cdn.example.org/@church/go",
        ] {
            check_address(CommProtocol::Http, a).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
        let e = send(CommProtocol::Http, "http://", "", HttpMethod::Get).unwrap_err();
        assert!(e.contains("no host"), "{e}");
        // Ambiguous: refused at save, the address not shown.
        let e = check_address(CommProtocol::Http, "http://u:pa/ss@192.0.2.9/x").unwrap_err();
        assert!(e.contains("% escapes") && !e.contains("pa/ss"), "{e}");
        // The host an HTTP client reads is the one checked.
        assert!(check_address(CommProtocol::Http, "http://localhost/?to=a@example.org").is_err());
    }

    /// Review 8: an HTTP action's address is refused at save unless it is an http:// or
    /// https:// URL (an unfinished `http://` still saves).
    #[test]
    fn an_http_address_has_an_http_scheme() {
        for (a, why) in [
            (
                "ws://admin:pw@cam.local:81/cue",
                "ws://cam.local:81 isn't an http:// or https:// address",
            ),
            ("ftp://cam.local/x", "ftp://cam.local isn't an http://"),
            ("ws://", "ws:// isn't an http://"),
            ("cam.local/cue", "starts with http:// or https://"),
            ("http:/cam.local", "starts with http:// or https://"),
        ] {
            let e = check_address(CommProtocol::Http, a).unwrap_err();
            assert!(e.contains(why), "{a}: {e}");
            assert!(!e.contains("pw"), "{e}");
            let e = send(CommProtocol::Http, a, "", HttpMethod::Get).unwrap_err();
            assert!(e.contains(why), "{a}: {e}");
        }
        for a in ["", "http://", "HTTPS://", " Http://192.0.2.9/go "] {
            check_address(CommProtocol::Http, a).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
    }

    #[test]
    fn notices_show_no_secrets_and_udp_fits_a_datagram() {
        assert_eq!(
            shown(
                CommProtocol::Http,
                " https://admin:secret@lights.example:8080/scene?token=abc"
            ),
            "https://lights.example:8080"
        );
        // A password holding '/', '?' or '#' never shows; nor a query holding an '@'.
        for a in [
            "http://admin:se/cret@192.0.2.9:81/go",
            "http://admin:se?cret@192.0.2.9/go",
            "http://admin:se#cret@192.0.2.9/go",
            "http://cam.local/cgi?login=admin@site.example&pwd=cret",
        ] {
            let s = shown(CommProtocol::Http, a);
            assert!(
                !s.contains("cret") && !s.contains("site.example"),
                "{a}: {s}"
            );
        }
        assert_eq!(
            shown(CommProtocol::Tcp, "192.0.2.10:9000"),
            "192.0.2.10:9000"
        );
        assert!(check_message(CommProtocol::Udp, &"x".repeat(MAX_UDP)).is_ok());
        assert!(check_message(CommProtocol::Udp, &"x".repeat(MAX_UDP + 1)).is_err());
        assert!(check_message(CommProtocol::Tcp, &"x".repeat(MAX_UDP + 1)).is_ok());
        // Escapes count as their bytes (4 characters, 1 byte).
        assert!(check_message(CommProtocol::Udp, &r"\x00".repeat(16_000)).is_ok());
    }

    /// One action takes [`TIMEOUT`] at most in all, however many addresses it tries (here an
    /// address that may not answer at all; where the network refuses it at once the bound
    /// holds all the same).
    #[test]
    fn one_action_takes_the_timeout_at_most() {
        let start = Instant::now();
        let _ = send(CommProtocol::Tcp, "10.255.255.1:9", "x", HttpMethod::Get);
        let _ = send(
            CommProtocol::Http,
            "http://10.255.255.1:9/",
            "x",
            HttpMethod::Post,
        );
        assert!(
            start.elapsed() < TIMEOUT * 2 + Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
        assert!(left(Instant::now()).is_err());
    }

    #[test]
    fn bad_addresses_are_refused() {
        assert!(send(CommProtocol::Tcp, "no-port", "x", HttpMethod::Get).is_err());
        assert!(send(CommProtocol::Http, "ftp://x", "", HttpMethod::Get).is_err());
        assert!(send(CommProtocol::Unknown, "127.0.0.1:1", "", HttpMethod::Get).is_err());
    }
}
