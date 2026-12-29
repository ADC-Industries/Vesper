//! Vesper's program sound as another program takes it: the sound desk (`vesper-desk`) and the
//! switcher (`vesper-switcher`), a block at a time.

use std::time::Duration;

/// A block of the program sound (left and right).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundBlock {
    /// Samples a second.
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// The program sound as it comes. Dropped by who took it when they stop.
pub trait ProgramSound: Send {
    /// Waits up to `timeout` for the next block and puts it in `block` (its buffers are used
    /// again): whether one came.
    fn next(&mut self, timeout: Duration, block: &mut SoundBlock) -> bool;
}
