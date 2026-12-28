//! The display side as the [`displays`](::displays) crate's [`Host`], and why a display can't
//! show its label.

use crate::display::DisplaySide;
pub use ::displays::*;
use model::OutputBinding;
use std::sync::Arc;

impl Host for DisplaySide {
    fn displays(&self) -> &Displays {
        &self.displays
    }

    fn used_by_output(&self, connector: &str) -> bool {
        (self.displays).used_by(&self.configuration().outputs, connector)
    }

    fn displays_changed(self: Arc<Self>) {
        crate::engine::apply_config(&self);
    }

    fn status_changed(&self) {
        self.status_changed.notify_one();
    }

    fn identify_ended(self: Arc<Self>) {
        crate::engine::retry_unavailable_displays(&self);
    }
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
