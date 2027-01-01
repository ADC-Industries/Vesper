//! The desk's meters as the meters socket sends them ([`frame_sections`]): read from the
//! engine's typed meters (`Console::meters_view()`, IDN's `MetersView`), not its JSON, and
//! written as the sections the protocol README lists (`ch`, `auto`, `late`, `out`, `bus_late`,
//! `bus_gr`, `bus_lufs`). The loudness of every bus strip is the one `bus_lufs` section (43
//! places: main and stream always metered, another bus once its `loudness` is on); the main
//! mix's and the stream bus's are its places 0 and 41, so no section of their own.

use idn_mixer::MetersView;
use idn_mixer::engine::typed::views::Lufs;
use protocol::cantor::{CantorMeterSection, count_row, level_rows};

/// A bus strip's loudness `[momentary, short-term, integrated]`, or three nothings.
fn lufs_row(l: Option<&Lufs>) -> [Option<f64>; 3] {
    match l {
        Some(l) => [
            Some(f64::from(l.momentary)),
            Some(f64::from(l.short_term)),
            Some(f64::from(l.integrated)),
        ],
        None => [None; 3],
    }
}

/// The sections of one meters frame from the engine's typed meters, in the protocol's shapes:
/// `ch` (per channel `[in peak, in RMS, out peak, out RMS, gate GR, compressor GR, limiter GR,
/// de-esser GR]`), `auto` (one row, per channel), `late` (one row of running counts, per
/// channel), `out` (per internal bus channel `[peak, RMS]`), `bus_late` (one row of running
/// counts, per bus place), `bus_gr` (per bus place `[compressor GR, limiter GR]`) and
/// `bus_lufs` (per bus place `[M, S, I]`, off where the bus isn't metered). A list the engine
/// gives empty is left out.
pub fn frame_sections(m: &MetersView) -> Vec<CantorMeterSection> {
    let f = |v: f32| Some(f64::from(v));
    let ch: Vec<Option<f64>> = m
        .channels
        .iter()
        .flat_map(|c| {
            [
                f(c.input.peak),
                f(c.input.rms),
                f(c.output.peak),
                f(c.output.rms),
                f(c.gate),
                f(c.compressor),
                f(c.limiter),
                f(c.de_esser),
            ]
        })
        .collect();
    let auto: Vec<Option<f64>> = m.channels.iter().map(|c| f(c.auto)).collect();
    let late: Vec<u64> = m.channels.iter().map(|c| c.late).collect();
    let out: Vec<Option<f64>> = m
        .outputs
        .iter()
        .flat_map(|o| [f(o.peak), f(o.rms)])
        .collect();
    let bus_late: Vec<u64> = m.buses.iter().map(|b| b.late).collect();
    let bus_gr: Vec<Option<f64>> = m
        .buses
        .iter()
        .flat_map(|b| [f(b.compressor), f(b.limiter)])
        .collect();
    let bus_lufs: Vec<Option<f64>> = m
        .buses
        .iter()
        .flat_map(|b| lufs_row(b.loudness.as_ref()))
        .collect();
    [
        level_rows("ch", 8, &ch),
        // One row, per channel (a list of numbers, as the engine's JSON had it).
        level_rows("auto", auto.len(), &auto),
        count_row("late", &late),
        level_rows("out", 2, &out),
        count_row("bus_late", &bus_late),
        level_rows("bus_gr", 2, &bus_gr),
        level_rows("bus_lufs", 3, &bus_lufs),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use idn_mixer::desk::{BUS_STRIPS, bus_strip_name};
    use idn_mixer::engine::typed::views::{BusMeters, ChannelMeters, Level};

    /// Synthetic meters: two channels, four bus channels, every bus strip (aux 3 metered).
    fn view() -> MetersView {
        let main = Lufs {
            momentary: -20.0,
            short_term: -21.5,
            integrated: -23.0,
        };
        let stream = Lufs {
            momentary: -14.0,
            short_term: -16.25,
            integrated: -17.0,
        };
        let buses = (0..BUS_STRIPS)
            .map(|k| {
                BusMeters {
                    // Places: 0 main, 3 aux 3, 41 stream.
                    loudness: match k {
                        0 => Some(main),
                        41 => Some(stream),
                        3 => Some(Lufs {
                            momentary: -30.0,
                            short_term: -31.0,
                            integrated: f32::NEG_INFINITY,
                        }),
                        _ => None,
                    },
                    compressor: if k == 0 { 3.0 } else { 0.0 },
                    limiter: 0.0,
                    late: if k == 37 { 3005 } else { 0 },
                    name: bus_strip_name(k),
                }
            })
            .collect();
        MetersView {
            channels: vec![
                ChannelMeters {
                    input: Level {
                        peak: -12.0,
                        rms: -18.0,
                    },
                    output: Level {
                        peak: -14.04,
                        rms: -20.0,
                    },
                    compressor: 4.0,
                    late: 7,
                    auto: -3.0,
                    ..Default::default()
                },
                ChannelMeters {
                    input: Level {
                        peak: -144.0,
                        rms: -144.0,
                    },
                    output: Level {
                        peak: -144.0,
                        rms: -144.0,
                    },
                    ..Default::default()
                },
            ],
            outputs: vec![
                Level {
                    peak: -6.0,
                    rms: -12.0,
                },
                Level {
                    peak: -7.0,
                    rms: -13.0,
                },
            ],
            last: Vec::new(),
            buses,
            main,
            stream,
        }
    }

    fn section<'a>(s: &'a [CantorMeterSection], name: &str) -> &'a CantorMeterSection {
        s.iter()
            .find(|x| x.name == name)
            .unwrap_or_else(|| panic!("no {name} section"))
    }

    #[test]
    fn a_frame_from_the_typed_meters() {
        let s = frame_sections(&view());
        let names: Vec<&str> = s.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "ch", "auto", "late", "out", "bus_late", "bus_gr", "bus_lufs"
            ]
        );
        let ch = section(&s, "ch");
        assert_eq!(ch.cols, 8);
        assert_eq!(&ch.values[..8], &[-120, -180, -140, -200, 0, 40, 0, 0]);
        // Silence is off.
        assert_eq!(ch.values[8], protocol::cantor::CANTOR_METERS_OFF);
        assert_eq!(section(&s, "auto").values, vec![-30, 0]);
        assert_eq!(section(&s, "late").values, vec![70, 0]);
        assert_eq!(section(&s, "out").values, vec![-60, -120, -70, -130]);
        let bus_late = section(&s, "bus_late");
        assert_eq!(usize::from(bus_late.cols), BUS_STRIPS);
        assert_eq!(bus_late.values[37], 50, "counts wrap at 3000");
        assert_eq!(section(&s, "bus_gr").values[..2], [30, 0]);
    }

    #[test]
    fn every_bus_strip_has_a_loudness_place() {
        let s = frame_sections(&view());
        let lufs = section(&s, "bus_lufs");
        assert_eq!(lufs.cols, 3);
        assert_eq!(lufs.values.len(), BUS_STRIPS * 3);
        let at = |k: usize| &lufs.values[k * 3..k * 3 + 3];
        let off = protocol::cantor::CANTOR_METERS_OFF;
        // Main (place 0) and the stream bus (41) always; aux 3 (place 3) metered, with no
        // integrated value yet; aux 4 not metered.
        assert_eq!(at(0), [-200, -215, -230]);
        assert_eq!(at(41), [-140, -163, -170]);
        assert_eq!(at(3), [-300, -310, off]);
        assert_eq!(at(4), [off, off, off]);
    }

    #[test]
    fn an_empty_desk_sends_nothing() {
        assert!(frame_sections(&MetersView::default()).is_empty());
    }
}
