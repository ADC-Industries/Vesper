//! Physical displays: the [`displays`](::displays) crate (display sources, KMS, windows,
//! Fill/Key flip pairs, the hot-plug watch and identify labels), re-exported here, plus the
//! server's side: its shared state as the crate's [`Host`], the API's display list and the
//! identify check's API errors. The `--displays` choice is made in `main`.

pub use ::displays::*;

use crate::Shared;
use model::OutputBinding;
use std::sync::Arc;

impl Host for Shared {
    fn displays(&self) -> &Displays {
        &self.displays
    }

    fn used_by_output(&self, connector: &str) -> bool {
        self.displays.used_by(&self.data().outputs, connector)
    }

    fn displays_changed(self: Arc<Self>) {
        crate::engine::apply_config(&self, &self.data());
    }

    fn status_changed(&self) {
        self.status_changed.notify_one();
    }

    fn identify_ended(self: Arc<Self>) {
        crate::engine::retry_unavailable_displays(&self);
    }
}

/// The API / state list of `displays`, with the bindings that use each display.
pub fn infos(displays: &Displays, bindings: &[OutputBinding]) -> Vec<protocol::DisplayInfo> {
    let list = displays.list();
    list.iter()
        .map(|d| protocol::DisplayInfo {
            id: d.connector.clone(),
            index: d.index,
            name: d.label().to_string(),
            manufacturer: d.manufacturer.clone(),
            connected: d.connected,
            modes: d.modes.clone(),
            preferred: d.preferred,
            source: Some(displays.backend().to_string()),
            position: d.position.map(|(x, y)| protocol::DisplayPosition { x, y }),
            primary: d.primary,
            bound_to: bound_to(&list, bindings, &d.connector),
        })
        .collect()
}

/// [`can_identify`] with its refusal as an API error (404 for no such display, else 409).
pub fn identify_check(
    displays: &Displays,
    bindings: &[OutputBinding],
    id: &str,
) -> Result<Display, (protocol::ErrorCode, String)> {
    can_identify(displays, bindings, id).map_err(|r| match r {
        IdentifyRefused::NotFound(m) => (protocol::ErrorCode::NotFound, m),
        IdentifyRefused::Conflict(m) => (protocol::ErrorCode::Conflict, m),
    })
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
