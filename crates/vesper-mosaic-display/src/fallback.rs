//! What a screen shows when its source goes (plan §4, "Fallback"; `MosaicFallback`): the last
//! picture held for the screen's `fallbackAfterSeconds` (status `lost`), then its fallback
//! (status `fallback`): the screen's slideshow when the site's server put one on the box
//! ([`crate::slideshow`], D9), else the site's logo (pushed to the box's media folder,
//! [`crate::media_store`]; black while the box has none), black, or the last picture for good
//! (a fallback of `last` keeps holding even with a slideshow). Back to the source as
//! soon as pictures come again.
//!
//! Decided on the box alone, from when pictures last arrived and the screen's settings, so it
//! keeps working with the site's server down. [`decide`] is a pure function of the time, so
//! the timeline is tested with a fake clock; the player ([`crate::player`]) asks it every tick.

use protocol::mosaic::{MosaicFallback, MosaicScreenStatus};
use std::time::{Duration, Instant};

/// No picture for this long: the source is `lost` (the hold starts).
pub const LOST_AFTER: Duration = Duration::from_secs(2);

/// What goes on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// The newest picture (pictures arrive).
    Picture,
    /// The last picture, held.
    Hold,
    /// The screen's fallback slideshow.
    Slideshow,
    /// The site's logo.
    Logo,
    /// Black.
    Black,
}

/// What a screen shows now and the status it reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    /// What goes on the screen.
    pub show: Show,
    /// `showing`, `connecting`, `lost`, `fallback` or `idle`.
    pub status: MosaicScreenStatus,
}

/// What a screen's fallback is right now.
#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    /// The screen's fallback.
    pub fallback: MosaicFallback,
    /// How long the last picture holds before the fallback.
    pub hold: Duration,
    /// The box has the site's logo.
    pub has_logo: bool,
    /// The box has a fallback slideshow for this screen.
    pub has_slideshow: bool,
}

impl Timeline {
    /// The fallback shown when there is no picture to hold.
    fn without_picture(&self) -> Show {
        match self.fallback {
            MosaicFallback::Logo | MosaicFallback::Black if self.has_slideshow => Show::Slideshow,
            MosaicFallback::Logo if self.has_logo => Show::Logo,
            _ => Show::Black,
        }
    }

    /// What a screen shows at `now`: `feed` whether it has a source, `started` when it took
    /// that source, `last` when the newest picture of it arrived (none: none yet).
    pub fn decide(
        &self,
        now: Instant,
        feed: bool,
        started: Instant,
        last: Option<Instant>,
    ) -> Decision {
        let d = |show, status| Decision { show, status };
        if !feed {
            // No source: the fallback at once.
            return d(self.without_picture(), MosaicScreenStatus::Idle);
        }
        let give_up = LOST_AFTER + self.hold;
        match last {
            Some(t) if now.saturating_duration_since(t) < LOST_AFTER => {
                d(Show::Picture, MosaicScreenStatus::Showing)
            }
            Some(t) if now.saturating_duration_since(t) < give_up => {
                d(Show::Hold, MosaicScreenStatus::Lost)
            }
            Some(_) => d(
                match self.fallback {
                    MosaicFallback::Last => Show::Hold,
                    _ => self.without_picture(),
                },
                MosaicScreenStatus::Fallback,
            ),
            // Nothing yet: black while it connects; a source that never comes is a lost one.
            None if now.saturating_duration_since(started) < give_up => {
                d(Show::Black, MosaicScreenStatus::Connecting)
            }
            None => d(self.without_picture(), MosaicScreenStatus::Fallback),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake clock: instants as seconds after `t0`.
    struct Clock(Instant);
    impl Clock {
        fn at(&self, s: f64) -> Instant {
            self.0 + Duration::from_secs_f64(s)
        }
    }

    fn timeline(fallback: MosaicFallback, hold: u64, has_logo: bool) -> Timeline {
        Timeline {
            fallback,
            hold: Duration::from_secs(hold),
            has_logo,
            has_slideshow: false,
        }
    }

    use MosaicScreenStatus as S;

    #[test]
    fn lost_source_holds_then_shows_the_logo_and_comes_back() {
        let c = Clock(Instant::now());
        let t = timeline(MosaicFallback::Logo, 5, true);
        let started = c.at(0.0);
        // Pictures until 10 s.
        let last = Some(c.at(10.0));
        let at = |s| t.decide(c.at(s), true, started, last);
        assert_eq!(
            at(10.5),
            Decision {
                show: Show::Picture,
                status: S::Showing
            }
        );
        assert_eq!(
            at(11.9).status,
            S::Showing,
            "under LOST_AFTER: a late picture"
        );
        assert_eq!(
            at(12.1),
            Decision {
                show: Show::Hold,
                status: S::Lost
            }
        );
        assert_eq!(
            at(16.9),
            Decision {
                show: Show::Hold,
                status: S::Lost
            }
        );
        assert_eq!(
            at(17.1),
            Decision {
                show: Show::Logo,
                status: S::Fallback
            }
        );
        assert_eq!(at(3600.0).show, Show::Logo, "for good");
        // A picture again: the source at once.
        let back = t.decide(c.at(100.0), true, started, Some(c.at(99.99)));
        assert_eq!(
            back,
            Decision {
                show: Show::Picture,
                status: S::Showing
            }
        );
    }

    #[test]
    fn without_a_logo_the_logo_fallback_is_black() {
        let c = Clock(Instant::now());
        let t = timeline(MosaicFallback::Logo, 0, false);
        let d = t.decide(c.at(3.0), true, c.at(0.0), Some(c.at(0.5)));
        assert_eq!(
            d,
            Decision {
                show: Show::Black,
                status: S::Fallback
            }
        );
    }

    #[test]
    fn black_and_last_fallbacks() {
        let c = Clock(Instant::now());
        let last = Some(c.at(1.0));
        let black = timeline(MosaicFallback::Black, 1, true);
        assert_eq!(
            black.decide(c.at(3.5), true, c.at(0.0), last).show,
            Show::Hold
        );
        assert_eq!(
            black.decide(c.at(4.5), true, c.at(0.0), last),
            Decision {
                show: Show::Black,
                status: S::Fallback
            }
        );
        let keep = timeline(MosaicFallback::Last, 1, true);
        assert_eq!(
            keep.decide(c.at(1000.0), true, c.at(0.0), last),
            Decision {
                show: Show::Hold,
                status: S::Fallback
            },
            "the last picture for good"
        );
    }

    #[test]
    fn a_source_that_never_comes_falls_back_after_the_hold() {
        let c = Clock(Instant::now());
        let t = timeline(MosaicFallback::Logo, 5, true);
        let started = c.at(10.0);
        assert_eq!(
            t.decide(c.at(10.0), true, started, None),
            Decision {
                show: Show::Black,
                status: S::Connecting
            }
        );
        assert_eq!(
            t.decide(c.at(16.9), true, started, None).status,
            S::Connecting
        );
        assert_eq!(
            t.decide(c.at(17.1), true, started, None),
            Decision {
                show: Show::Logo,
                status: S::Fallback
            }
        );
        // `last` (nothing to hold) shows black instead.
        let keep = timeline(MosaicFallback::Last, 5, true);
        assert_eq!(
            keep.decide(c.at(17.1), true, started, None).show,
            Show::Black
        );
    }

    #[test]
    fn no_source_shows_the_fallback_at_once() {
        let c = Clock(Instant::now());
        let t = timeline(MosaicFallback::Logo, 5, true);
        assert_eq!(
            t.decide(c.at(0.0), false, c.at(0.0), None),
            Decision {
                show: Show::Logo,
                status: S::Idle
            }
        );
        let t = timeline(MosaicFallback::Last, 5, true);
        assert_eq!(
            t.decide(c.at(0.0), false, c.at(0.0), None).show,
            Show::Black
        );
    }

    #[test]
    fn a_slideshow_comes_before_the_logo_and_black_but_not_the_last_picture() {
        let c = Clock(Instant::now());
        let started = c.at(0.0);
        let last = Some(c.at(10.0));
        for fallback in [MosaicFallback::Logo, MosaicFallback::Black] {
            let t = Timeline {
                has_slideshow: true,
                ..timeline(fallback, 5, true)
            };
            // The hold first, then the slideshow.
            assert_eq!(t.decide(c.at(16.0), true, started, last).show, Show::Hold);
            assert_eq!(
                t.decide(c.at(17.1), true, started, last),
                Decision {
                    show: Show::Slideshow,
                    status: S::Fallback
                }
            );
            // Pictures again: the picture.
            let back = Some(c.at(30.0));
            assert_eq!(
                t.decide(c.at(30.5), true, started, back).show,
                Show::Picture
            );
            // A source that never came.
            assert_eq!(
                t.decide(c.at(8.0), true, started, None).show,
                Show::Slideshow
            );
        }
        // `last` keeps holding.
        let keep = Timeline {
            has_slideshow: true,
            ..timeline(MosaicFallback::Last, 5, true)
        };
        assert_eq!(
            keep.decide(c.at(20.0), true, started, last).show,
            Show::Hold
        );
        assert_eq!(
            keep.decide(c.at(20.0), true, started, None).show,
            Show::Black
        );
    }
}
