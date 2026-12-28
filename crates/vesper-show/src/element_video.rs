//! Which video elements a state plays, with sound or without, and from when; the players are
//! `vesper-display`'s.

use model::{
    AudioSettings, ElementId, FillKind, Layer, MediaAssetId, MediaKind, Playback, Slide, SlideId,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// One video element of a slide: the element, its asset and how it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoElement {
    /// The element.
    pub element: ElementId,
    /// The video.
    pub asset: MediaAssetId,
    /// Loop, in / out points.
    pub playback: Playback,
    /// Its sound's level, mute and routing.
    pub audio: AudioSettings,
}

impl VideoElement {
    /// Plays the same picture as `o` (another sound level does not reopen a player).
    pub fn same_video(&self, o: &VideoElement) -> bool {
        self.element == o.element && self.asset == o.asset && self.playback == o.playback
    }
}

/// The video elements of `slide` (visible elements with an enabled media fill whose asset is
/// a video in `assets`), their playback with the asset's trim (media preparation) as its
/// default range, for every player: the sounding play and the muted ones (other screens,
/// signage, held slides).
pub fn video_elements(
    slide: &Slide,
    assets: &HashMap<MediaAssetId, model::MediaAsset>,
) -> Vec<VideoElement> {
    slide
        .elements
        .iter()
        .filter(|e| !e.hidden && e.fill.enabled)
        .filter_map(|e| match &e.fill.kind {
            FillKind::Media {
                asset,
                playback,
                audio,
                ..
            } => {
                let a = assets.get(asset).filter(|a| a.kind == MediaKind::Video)?;
                Some(VideoElement {
                    element: e.id,
                    asset: *asset,
                    playback: a.trimmed(playback),
                    audio: audio.clone(),
                })
            }
            _ => None,
        })
        .collect()
}

/// A video element of the live slide that plays with sound (see [`sounding`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Sounding {
    /// Its slide.
    pub slide: SlideId,
    /// The element and its video.
    pub video: VideoElement,
    /// The screens draw it: its sound is heard. Otherwise it plays on with its sound muted
    /// (hidden by a build step, a failed visibility condition or the live look).
    pub heard: bool,
}

/// [`sounding`] with the live data `ctx` (made only when an element needs it).
pub fn sounding_with(
    ctx: impl FnOnce() -> render::live::DataContext,
    data: &crate::data::ShowData,
    state: &crate::show::ShowState,
    step0: Option<Instant>,
    now: Instant,
) -> (Vec<Sounding>, Option<Instant>) {
    if state.slide_media.is_some() {
        return Default::default();
    }
    let Some(live) = state.slide else {
        return Default::default();
    };
    let held;
    let (slide, canvas) = if live.detached {
        match state.held(Layer::Slide) {
            Some(h) => {
                held = h;
                (&held.slide, held.canvas)
            }
            None => return Default::default(),
        }
    } else {
        match data
            .content
            .presentation(live.presentation)
            .and_then(|p| p.slides().nth(live.index).map(|s| (s, p.canvas_size)))
        {
            Some(s) => s,
            None => return Default::default(),
        }
    };
    let videos = video_elements(slide, &data.content.assets);
    if videos.is_empty() {
        return Default::default();
    }
    let (drawn, recheck) = drawn_elements(ctx, data, state, slide, canvas, step0, now);
    let wanted = videos
        .into_iter()
        .map(|v| Sounding {
            slide: slide.id,
            heard: drawn.contains(&v.element),
            video: v,
        })
        .collect();
    (wanted, recheck)
}

/// Whether an audience screen draws the slide layer's slide as authored under the live look
/// (its slide layer shown, without a template override); `true` without a look or without
/// audience screens (nothing to follow).
pub fn drawn_as_authored(data: &crate::data::ShowData, state: &crate::show::ShowState) -> bool {
    let Some(look) = state
        .look
        .and_then(|id| data.looks.iter().find(|l| l.id == id))
    else {
        return true;
    };
    let mut audience = data
        .screens
        .iter()
        // Audience screens only: stage screens and signage channels' screens never draw the
        // show's slide (H02-3).
        .filter(|s| {
            matches!(
                s.kind,
                model::ScreenKind::Audience | model::ScreenKind::Unknown
            )
        })
        .peekable();
    audience.peek().is_none()
        || audience.any(|s| {
            let l = look.for_screen(s.id);
            l.layers.contains(Layer::Slide) && l.template_override.is_none()
        })
}

/// When the screens started the slide layer's first build step, as the render thread counts
/// it (H04-2): from the slide layer's last change (the same slide triggered again included),
/// or from a later look change that made the screens draw the slide as authored again (its
/// slide layer was hidden or replaced by a template override everywhere: they start it over).
/// Kept by the display's follower, updated with every state it is sent.
#[derive(Clone, Copy, Debug, Default)]
pub struct Step0 {
    /// The look change last seen.
    look_seq: u64,
    /// The slide was drawn as authored then.
    authored: bool,
    /// When a look change started the slide over.
    look_at: Option<Instant>,
}

impl Step0 {
    /// Follows `state` and returns when step 0 started (`None`: no slide layer change).
    pub fn follow(
        &mut self,
        data: &crate::data::ShowData,
        state: &crate::show::ShowState,
    ) -> Option<Instant> {
        let authored = drawn_as_authored(data, state);
        if let Some(l) = &state.look_change
            && l.seq != self.look_seq
        {
            self.look_seq = l.seq;
            if authored && !self.authored {
                self.look_at = Some(l.at);
            }
        }
        self.authored = authored;
        let change = state.changes.get(&Layer::Slide).map(|c| c.at);
        match (change, self.look_at) {
            (Some(c), Some(l)) => Some(c.max(l)),
            (c, _) => c,
        }
    }
}

/// The elements of the slide layer's live `slide` that the audience screens draw now, as
/// [`crate::show::plan_screen`] and the render thread decide it: no audience screen draws the
/// slide as authored under the live look (its slide layer hidden, or replaced by a template
/// override) = none; otherwise those visible at `now` in the live build step (its timed builds
/// played from the step's start, as the render thread plays them: step 0 from `step0`, see
/// [`Step0`]) with their visibility conditions resolved against the same live data as the
/// screens' (media states included). With the next instant a timed build of the step starts
/// or ends (`None`: the step has settled).
fn drawn_elements(
    ctx: impl FnOnce() -> render::live::DataContext,
    data: &crate::data::ShowData,
    state: &crate::show::ShowState,
    slide: &Slide,
    canvas: model::Size,
    step0: Option<Instant>,
    now: Instant,
) -> (std::collections::HashSet<ElementId>, Option<Instant>) {
    if !drawn_as_authored(data, state) {
        return Default::default();
    }
    let (resolved, _) = render::live::resolve_slide(slide, &ctx());
    let mut recheck = None;
    let shown = if slide.builds.is_empty() {
        resolved
    } else {
        let build = state
            .layer_build(Layer::Slide)
            .filter(|b| b.slide == slide.id);
        let step = build.map_or(0, |b| b.step.min(model::build::step_count(slide)));
        let back = build.is_some_and(|b| b.back);
        // When the move to the step started: step 0 with the slide (see `Step0`); a later
        // step, or one taken back to, when it was taken (`None`: settled).
        let started = if step == 0 && !back {
            step0
        } else {
            build.and_then(|b| b.at)
        };
        let elapsed = started.map(|s| now.saturating_duration_since(s).as_secs_f64());
        // Settled past the move's end, as on the screens.
        let length = model::build::move_length(&resolved, step, back);
        let moving = elapsed.filter(|e| *e < length);
        if let (Some(s), Some(e)) = (started, moving) {
            recheck = model::build::move_marks(&resolved, step, back)
                .into_iter()
                .filter(|&at| at > e)
                .min_by(f64::total_cmp)
                // Just past it: a build-in shows the element once its progress is above 0.
                // Build times are not bounded above (an edit, an imported file): one too far
                // away to be an instant is never checked (H04-1).
                .and_then(|at| recheck_at(s, at));
        }
        std::borrow::Cow::Owned(
            model::build::moving_frame(&resolved, canvas, step, back, moving).into_owned(),
        )
    };
    let drawn = shown
        .elements
        .iter()
        .filter(|e| !e.hidden)
        .map(|e| e.id)
        .collect();
    (drawn, recheck)
}

/// The instant just past `at` s after `started` (a timed build's start or end), `None` when
/// it is out of range (a huge or infinite build delay or duration).
fn recheck_at(started: Instant, at: f64) -> Option<Instant> {
    Duration::try_from_secs_f64(at + 0.001)
        .ok()
        .and_then(|d| started.checked_add(d))
}

/// A signage channel's video item that plays with sound (the item's "play sound" switch).
#[derive(Clone, Debug, PartialEq)]
pub struct SignageSound {
    /// The item's slide (its stable ID, see `signage::compose::stamp`).
    pub slide: SlideId,
    /// The item's video element.
    pub video: VideoElement,
    /// When the item went live on the channel's screen (the render thread's clock for it).
    pub since: Instant,
    /// Its sound fades in over this (the item's transition), seconds.
    pub fade: f64,
    /// The channel showing it.
    pub channel: String,
    /// The item is seen: `false` while an override covers the channel, when it plays on
    /// muted (heard again, in step, once the override ends).
    pub heard: bool,
}

/// What the signage channels play with sound (the last tick's): see [`sync_signage_plays`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignageSounds {
    /// The video items playing with sound.
    pub plays: Vec<SignageSound>,
    /// Each channel's last change's fade, seconds (0 for a cut): a play that ends goes with
    /// the change that replaced it, as its picture does.
    pub fades: HashMap<String, f64>,
}

/// How long a signage item's sound fades over its transition `t`, seconds (0 for a cut).
pub fn signage_fade(t: &model::Transition) -> f64 {
    match t.kind {
        model::TransitionKind::Cut => 0.0,
        _ => t.duration.max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// H02-3: a signage channel's screen (or a stage screen) never counts as an audience
    /// screen drawing the slide: a look hiding the slide layer on every audience screen
    /// hides it.
    #[test]
    fn signage_screens_do_not_draw_the_show_slide() {
        let dir = std::env::temp_dir().join(format!("drawn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        let mut data = crate::data::ShowData::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let screen = |kind| model::Screen {
            kind,
            ..model::Screen::default()
        };
        let audience = screen(model::ScreenKind::Audience);
        let mut hidden = model::LayerVisibility::ALL;
        hidden.set(Layer::Slide, false);
        let look = model::Look {
            screens: vec![model::ScreenLook {
                screen: audience.id,
                layers: hidden,
                template_override: None,
                mask: None,
                language: Default::default(),
            }],
            ..model::Look::default()
        };
        let state = crate::show::ShowState {
            look: Some(look.id),
            ..Default::default()
        };
        data.looks = vec![look];
        data.screens = vec![
            audience,
            screen(model::ScreenKind::Signage {
                channel: "c1".into(),
            }),
            screen(model::ScreenKind::Stage),
        ];
        assert!(!drawn_as_authored(&data, &state));
        // Another audience screen the look doesn't list draws it.
        data.screens.push(screen(model::ScreenKind::Audience));
        assert!(drawn_as_authored(&data, &state));
    }

    /// D01-5: the same slide and element with another video or other playback settings gets
    /// a player of its own, not the one opened for what the element had before.
    /// Every player of a video element (the muted ones too: signage, other screens) plays
    /// the asset's trim unless the element sets its own range.
    #[test]
    fn video_elements_take_the_assets_trim() {
        let mut a = model::MediaAsset {
            kind: MediaKind::Video,
            ..model::MediaAsset::default()
        };
        a.prep = Some(model::MediaPrep {
            trim_in: Some(2.0),
            trim_out: Some(28.0),
            ..model::MediaPrep::default()
        });
        let fill = |playback: Playback| {
            let mut e = model::Element::new(model::Rect::new(0.0, 0.0, 10.0, 10.0));
            e.fill = model::Fill::enabled(FillKind::Media {
                asset: a.id,
                display: Default::default(),
                playback,
                audio: Default::default(),
            });
            e
        };
        let mut slide = Slide::new();
        slide.elements.push(fill(Playback::default()));
        slide.elements.push(fill(Playback {
            in_point: 1.0,
            ..Playback::default()
        }));
        let assets: HashMap<_, _> = [(a.id, a.clone())].into();
        let v = video_elements(&slide, &assets);
        assert_eq!(v.len(), 2);
        assert_eq!(
            (v[0].playback.in_point, v[0].playback.out_point),
            (2.0, Some(28.0))
        );
        assert_eq!(
            (v[1].playback.in_point, v[1].playback.out_point),
            (1.0, None)
        );
    }

    /// H04-1: a timed build too far away to be an instant (a huge or infinite delay or
    /// duration from an edit or an imported file) is never checked; it does not panic.
    #[test]
    fn a_huge_build_time_is_never_rechecked() {
        let s = Instant::now();
        assert!(recheck_at(s, 2.0).is_some_and(|i| i > s));
        for at in [1e19, 1e300, f64::INFINITY, f64::MAX, f64::NAN] {
            assert_eq!(recheck_at(s, at), None, "{at}");
        }
    }
}
