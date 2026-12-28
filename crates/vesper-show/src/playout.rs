//! The sound levels and the transport of what plays, as part of the show state.
//!
//! The player and the mixer hold these themselves; this is the copy in [`crate::show::ShowState`],
//! so the state alone says how the show sounds and where each play is. A program that starts
//! from a state (`docs/DISPLAY-PROGRAM-DESIGN.md`) opens every play where it is by now, and
//! sets the faders as they were.
//!
//! The show actor keeps it current from what the display says it plays. A [`Transport`] is a
//! line, not a position: it says "at this instant the play was here, at this rate", which stays
//! true while the play runs, so it only changes when the operator does something or the sound
//! card's clock has moved the play by more than [`DRIFT`]. Its changes redraw nothing.

use model::Layer;
use protocol::{AudioLayerVolumes, VolumeState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Instant;

/// A running play's line is taken anew when the play is this far off it, seconds (one frame
/// at 50 fps; a sound card's clock takes minutes for it).
pub const DRIFT: f64 = 0.02;

/// The lowest level, dB.
pub const MIN_DB: f64 = -96.0;
/// The highest level, dB.
pub const MAX_DB: f64 = 12.0;

/// Every fader and mute of the program sound.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Levels {
    /// The master.
    pub master: VolumeState,
    /// The layers and the audio inputs.
    pub layers: AudioLayerVolumes,
    /// The outputs' embedded sound (outputs that were given a level).
    pub outputs: BTreeMap<model::OutputId, VolumeState>,
}

/// Where a play is, and how it moves on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transport {
    /// At this instant…
    #[serde(with = "vesper_clock::instant")]
    pub at: Instant,
    /// …the play was here: seconds on its timeline, which goes on over a loop's passes.
    pub time: f64,
    /// Timeline seconds per second.
    pub rate: f64,
    /// It stands still.
    pub paused: bool,
    /// It loops.
    pub looping: bool,
    /// Length of one pass, seconds (`None`: not known yet).
    pub length: Option<f64>,
}

impl Transport {
    /// The place on the timeline at `at`.
    pub fn time_at(&self, at: Instant) -> f64 {
        if self.paused {
            return self.time;
        }
        (self.time + audio::secs_between(self.at, at) * self.rate).max(0.0)
    }

    /// The place within the pass at `at`: what the transport bar shows, and where a play that
    /// goes on starts.
    pub fn position_at(&self, at: Instant) -> f64 {
        let t = self.time_at(at);
        match self.length.filter(|l| *l > 0.0) {
            Some(l) if self.looping => t % l,
            Some(l) => t.min(l),
            None => t,
        }
    }

    /// `now`, unless this one still tells the same.
    pub fn or(self, now: Transport) -> Transport {
        let moved = (self.time_at(now.at) - now.time).abs();
        let same = self.rate == now.rate
            && self.paused == now.paused
            && self.looping == now.looping
            && self.length == now.length
            && if now.paused {
                moved == 0.0
            } else {
                moved <= DRIFT
            };
        if same { self } else { now }
    }
}

/// [`crate::show::ShowState::playout`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playout {
    /// The levels (`None`: the show actor hasn't looked yet).
    pub levels: Option<Levels>,
    /// The videos and the audio playing, by play ID.
    pub transports: BTreeMap<u64, Transport>,
}

impl Levels {
    /// The levels of a server that just started: the device's own on the master.
    pub fn of(device: &model::AudioDeviceConfig) -> Levels {
        Levels {
            master: VolumeState {
                db: device.master_gain_db.clamp(MIN_DB, MAX_DB),
                muted: false,
            },
            ..Levels::default()
        }
    }

    /// The master's.
    pub fn set_master(&mut self, db: Option<f64>, muted: Option<bool>) {
        set(&mut self.master, db, muted);
    }

    /// A layer's (`false`: it has no sound).
    pub fn set_layer(&mut self, layer: Layer, db: Option<f64>, muted: Option<bool>) -> bool {
        let l = &mut self.layers;
        let v = match layer {
            Layer::Audio => &mut l.audio,
            Layer::Media => &mut l.media,
            Layer::Slide => &mut l.slide,
            Layer::VideoInput => &mut l.video_input,
            _ => return false,
        };
        set(v, db, muted);
        true
    }

    /// The audio inputs'.
    pub fn set_inputs(&mut self, db: Option<f64>, muted: Option<bool>) {
        set(&mut self.layers.audio_inputs, db, muted);
    }

    /// An output's embedded sound.
    pub fn set_output(&mut self, id: model::OutputId, db: Option<f64>, muted: Option<bool>) {
        set(self.outputs.entry(id).or_default(), db, muted);
    }
}

fn set(v: &mut VolumeState, db: Option<f64>, muted: Option<bool>) {
    if let Some(d) = db {
        v.db = d.clamp(MIN_DB, MAX_DB);
    }
    if let Some(m) = muted {
        v.muted = m;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn running(at: Instant, time: f64) -> Transport {
        Transport {
            at,
            time,
            rate: 1.0,
            paused: false,
            looping: true,
            length: Some(10.0),
        }
    }

    #[test]
    fn a_play_goes_on_where_it_would_be() {
        let t0 = Instant::now();
        let t = running(t0, 7.0);
        let later = t0 + Duration::from_secs(5);
        assert!((t.time_at(later) - 12.0).abs() < 1e-9);
        assert!(
            (t.position_at(later) - 2.0).abs() < 1e-9,
            "in the next pass"
        );
        let once = Transport {
            looping: false,
            ..t
        };
        assert_eq!(once.position_at(later), 10.0, "at its end");
        let paused = Transport { paused: true, ..t };
        assert_eq!(paused.position_at(later), 7.0);
        let half = Transport { rate: 0.5, ..t };
        assert!((half.time_at(later) - 9.5).abs() < 1e-9);
    }

    #[test]
    fn the_line_changes_only_when_the_play_leaves_it() {
        let t0 = Instant::now();
        let t = running(t0, 7.0);
        let at = t0 + Duration::from_secs(1);
        assert_eq!(t.or(running(at, 8.01)), t, "a sound card's drift");
        assert_eq!(t.or(running(at, 8.03)), running(at, 8.03), "too far off");
        let paused = Transport {
            paused: true,
            ..running(at, 8.0)
        };
        assert_eq!(t.or(paused), paused);
        let seek = Transport {
            time: 8.001,
            at: at + Duration::from_secs(1),
            ..paused
        };
        assert_eq!(paused.or(seek), seek, "a small step while paused");
    }
}
