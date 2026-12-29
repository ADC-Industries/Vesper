//! Vesper Cantor's desk as Transept's stream mix uses it ([`switcher::Desk`]), when both are in
//! this process. (In programs of their own: [`crate::programs::switcher`].)

use crate::cantor::Cantor;
use crate::cantor::stream::BusTap;
use crate::switcher;
use protocol::{ApiError, PatchTranseptSoundLevel, TranseptCantorMix};
use std::sync::Arc;

/// The desk in this process.
pub struct DeskMix(pub Arc<Cantor>);

impl switcher::Desk for DeskMix {
    fn running(&self) -> bool {
        self.0.running()
    }

    fn version(&self) -> u64 {
        self.0.desk_version()
    }

    fn stream_view(&self, bus: &str) -> Option<TranseptCantorMix> {
        self.0.stream_view(bus)
    }

    fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError> {
        self.0.stream_level(id, patch)
    }

    fn stream_meters(&self) -> Vec<(String, f64, f64)> {
        self.0.stream_meters()
    }

    fn bus_outputs(&self, buses: &[String]) -> Option<Vec<[usize; 2]>> {
        self.0.bus_outputs(buses)
    }

    fn tap(
        &self,
        buses: &[String],
        f: switcher::BusBlocks,
    ) -> Result<Box<dyn switcher::DeskTap>, ApiError> {
        Ok(Box::new(Tap(self.0.tap_buses(buses, f)?)))
    }
}

struct Tap(BusTap);

impl switcher::DeskTap for Tap {
    fn alive(&self) -> bool {
        self.0.alive()
    }

    fn buses(&self) -> &[String] {
        &self.0.buses
    }

    fn outputs(&self) -> &[[usize; 2]] {
        &self.0.outputs
    }

    fn release(self: Box<Self>) {
        self.0.release();
    }
}
