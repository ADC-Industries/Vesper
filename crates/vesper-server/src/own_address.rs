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

pub use vesper_core::address::*;

use std::net::{IpAddr, Ipv4Addr};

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
}
