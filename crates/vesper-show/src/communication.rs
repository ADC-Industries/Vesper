//! Communication actions as the show sees them; the server sends them.

use model::CommProtocol;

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
            vesper_core::address::authority(vesper_core::address::split_scheme(a, "http").1)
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
