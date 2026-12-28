//! Physical displays: the [`displays`](::displays) crate (display sources, KMS, windows,
//! Fill/Key flip pairs, the hot-plug watch and identify labels), re-exported here, plus the
//! server's side: its shared state as the crate's [`Host`], the API's display list and the
//! identify check's API errors. The `--displays` choice is made in `main`.

pub use ::displays::*;
pub use vesper_display::displays::identify_check;

use model::OutputBinding;

/// The API / state list of the displays `status` tells, with the bindings that use each.
pub fn infos(
    status: &crate::wire::Status,
    bindings: &[OutputBinding],
) -> Vec<protocol::DisplayInfo> {
    let list = &status.displays;
    list.iter()
        .map(|d| protocol::DisplayInfo {
            id: d.connector.clone(),
            index: d.index,
            name: d.label().to_string(),
            manufacturer: d.manufacturer.clone(),
            connected: d.connected,
            modes: d.modes.clone(),
            preferred: d.preferred,
            source: Some(status.display_backend.clone()),
            position: d.position.map(|(x, y)| protocol::DisplayPosition { x, y }),
            primary: d.primary,
            bound_to: bound_to(list, bindings, &d.connector),
        })
        .collect()
}

#[cfg(test)]
mod session_tests {
    /// A04-3: session 0 (the SYSTEM startup task, services) has no visible desktop.
    #[test]
    fn session_zero_has_no_visible_desktop() {
        let p = super::session_problem(Some(0)).expect("a problem");
        assert!(
            p.contains("session 0") && p.contains("Show screens on this PC"),
            "{p}"
        );
        assert_eq!(super::session_problem(Some(1)), None);
        assert_eq!(super::session_problem(None), None);
        // As Oriel shows it: display outputs unavailable, with the reason.
        let t = crate::config::transports("window", Some(&p));
        let d = t
            .iter()
            .find(|t| t.kind == "display")
            .expect("display transport");
        assert!(!d.available && d.detail.as_deref().unwrap_or("").contains("session 0"));
    }
}
