//! The shadow check: what the bundle draws is what the documents draw.
//!
//! The screens are to be drawn from a [`Bundle`] (`docs/DISPLAY-PROGRAM-DESIGN.md`): the show
//! state and the few documents it refers to. A document left out of it would show as a wrong
//! picture, in a rare situation, on a Sunday. So a debug build also makes the bundle for every
//! state it sends to the display, sends it through JSON to a [`Holder`], plans every screen
//! from what arrives and from all documents, and compares: every slide on every layer, every
//! value of the live data, each file, the plan's fingerprint ([`facts`]).
//!
//! It runs on a thread of its own, on the control side, where all documents are. A difference is logged and fails
//! the test: a server that found one panics when it stops ([`Shadow::stop`]). Fix the bundle
//! then, never the comparison. Release builds don't check (nor does one with
//! `ServerConfig::shadow_check` off).
//!
//! What moves by itself between the two plans (a feed) is told from a real difference by doing
//! it again: a real one is there both times. A look during which a file the bundle names came
//! or went (copied into the library, deleted) is made again until the files stood still.

use crate::bundle::{self, Builder, Bundle, Holder, Sender, Uses, assets_in};
use crate::data::ShowData;
use crate::lock;
use crate::show::{LiveMedia, PlannedSlide, ScreenPlan, ShowState, plan_screen};
use crate::timers::Clock;
use model::{Screen, Slide};
use render::live::DataContext;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};

/// What a set of documents draws, by name.
pub type Facts = BTreeMap<String, String>;

/// JSON without IDs (built-in slides get new ones each time they are made).
pub fn json<T: Serialize>(v: &T) -> String {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("id");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(v).unwrap_or_default();
    strip(&mut v);
    v.to_string()
}

/// A slide as drawn: itself, the files of every asset it names, its video elements and its
/// live sources (what the render thread looks up in the documents after planning).
fn slide_facts(f: &mut Facts, name: &str, s: &Slide, canvas: model::Size, data: &ShowData) {
    f.insert(name.into(), format!("{canvas:?} {}", json(s)));
    let mut used = BTreeSet::new();
    assets_in(&serde_json::to_value(s).unwrap_or_default(), &mut used);
    for a in used {
        let p = data.content.asset_path(a);
        f.insert(format!("{name}/file:{}", a.0), format!("{p:?}"));
    }
    let v = crate::element_video::video_elements(s, &data.content.assets);
    if !v.is_empty() {
        f.insert(format!("{name}/videos"), format!("{v:?}"));
    }
    if crate::live_sources::has_live_fills(s) {
        let l: Vec<_> = crate::live_sources::live_fills(s, data)
            .iter()
            .map(|l| (l.element, l.source.clone(), l.alpha))
            .collect();
        f.insert(format!("{name}/sources"), format!("{l:?}"));
    }
}

fn plan_facts(f: &mut Facts, at: &str, plan: &ScreenPlan<'_>, data: &ShowData) {
    f.insert(format!("{at}/blank"), plan.blank.to_string());
    f.insert(format!("{at}/stage"), plan.stage.to_string());
    f.insert(format!("{at}/notes"), format!("{:?}", plan.notes));
    f.insert(format!("{at}/live"), format!("{:?}", plan.live));
    f.insert(
        format!("{at}/videoInput"),
        format!("{:?}", plan.video_input),
    );
    f.insert(format!("{at}/media"), format!("{:?}", plan.media));
    f.insert(format!("{at}/foreground"), format!("{:?}", plan.foreground));
    f.insert(format!("{at}/builds"), format!("{:?}", plan.builds));
    f.insert(format!("{at}/fingerprint"), plan.fingerprint.to_string());
    let one = |f: &mut Facts, name: String, p: &PlannedSlide<'_>| {
        slide_facts(f, &name, &p.slide, p.canvas, data);
    };
    f.insert(format!("{at}/slides"), plan.slides.len().to_string());
    for p in &plan.slides {
        one(f, format!("{at}/slide:{:?}", p.layer), p);
    }
    for (i, (id, p)) in plan.props.iter().enumerate() {
        f.insert(format!("{at}/prop{i}:id"), id.to_string());
        one(f, format!("{at}/prop{i}"), p);
    }
    for (name, p) in [("message", &plan.message), ("captions", &plan.captions)] {
        f.insert(format!("{at}/{name}?"), p.is_some().to_string());
        if let Some(p) = p {
            one(f, format!("{at}/{name}"), p);
        }
    }
    for (i, (_, p)) in plan.pictures.iter().enumerate() {
        f.insert(format!("{at}/picture{i}?"), p.is_some().to_string());
        if let Some((s, c)) = p {
            slide_facts(f, &format!("{at}/picture{i}"), s, *c, data);
        }
    }
}

/// Everything drawn for `state` from `data`, on `screens`, with the live values `ctx`.
pub fn facts(
    data: &ShowData,
    state: &ShowState,
    screens: &[Screen],
    ctx: &DataContext,
    clock: Clock,
) -> Facts {
    let mut f = Facts::new();
    // Every field, so a new one can't be left out.
    let DataContext {
        timers,
        last_started,
        wall: _,
        current,
        next,
        next_section,
        slide_count,
        playlist,
        message,
        stage_flash,
        video_remaining,
        announcement_video_remaining,
        audio_remaining,
        video_inputs,
        clock: box_clock,
        presentation_name,
        announcement_name,
        presentation_notes,
        ccli,
        artwork,
        song_key,
        song_transpose,
        chord_view,
        messages,
        layers,
        video,
        audio,
    } = ctx;
    let timers: BTreeMap<_, _> = timers
        .iter()
        .map(|(k, v)| (k.0, format!("{v:?}")))
        .collect();
    let mut put = |k: &str, v: String| f.insert(format!("ctx/{k}"), v);
    put("timers", format!("{timers:?} {last_started:?}"));
    put("current", format!("{current:?}"));
    put("next", format!("{next:?}"));
    put("nextSection", format!("{next_section:?}"));
    put("slideCount", format!("{slide_count:?}"));
    put("playlist.current", format!("{:?}", playlist.current));
    put("playlist.next", format!("{:?}", playlist.next));
    put("playlist.header", format!("{:?}", playlist.current_header));
    put("playlist.nextHeader", format!("{:?}", playlist.next_header));
    put("playlist.name", format!("{:?}", playlist.playlist));
    put("message", format!("{message:?} {stage_flash} {messages:?}"));
    put(
        "media",
        format!(
            "{video_remaining:?} {announcement_video_remaining:?} {audio_remaining:?} {video:?} \
             {audio:?}"
        ),
    );
    put("inputs", format!("{video_inputs:?}"));
    put("clock", format!("{box_clock:?}"));
    put(
        "names",
        format!("{presentation_name:?} {announcement_name:?} {presentation_notes:?}"),
    );
    put("ccli", format!("{ccli:?}"));
    let art = artwork.map(|a| data.content.asset_path(a));
    put("artwork", format!("{artwork:?} {art:?}"));
    put(
        "chords",
        format!("{song_key:?} {song_transpose} {chord_view:?}"),
    );
    put("layers", format!("{layers:?}"));
    put(
        "nextTimerChange",
        format!(
            "{:?}",
            state.timers.next_change(&data.content.timers, clock)
        ),
    );
    // What is played: its file, its name (for notices), the asset's own range, the fades.
    let play = |m: &LiveMedia| {
        let pb = data
            .content
            .assets
            .get(&m.asset)
            .map(|a| a.trimmed(&m.playback));
        format!(
            "{:?} {} {pb:?} fade {}",
            data.content.asset_path(m.asset),
            data.content.asset_name(m.asset),
            data.settings.default_media_fade
        )
    };
    for (n, m) in [
        ("media", &state.media),
        ("slideMedia", &state.slide_media),
        ("audio", &state.audio),
    ] {
        if let Some(m) = m {
            f.insert(format!("play/{n}"), play(m));
        }
    }
    f.insert(
        "sound/drawnAsAuthored".into(),
        crate::element_video::drawn_as_authored(data, state).to_string(),
    );
    // The images decoded ahead for the next slide.
    let mut next = state.clone();
    next.probe = true;
    let ahead = matches!(next.step(data, 1), Ok(true));
    f.insert("ahead?".into(), ahead.to_string());
    for (i, s) in screens.iter().enumerate() {
        if matches!(s.kind, model::ScreenKind::Signage { .. }) {
            continue;
        }
        plan_facts(
            &mut f,
            &format!("screen{i}"),
            &plan_screen(data, state, s, Some(ctx)),
            data,
        );
        if ahead {
            // Play IDs count up with each look ahead: images are compared through the plan's
            // slides and the media's file.
            let p = plan_screen(data, &next, s, None);
            for ps in &p.slides {
                let n = format!("ahead{i}/slide:{:?}", ps.layer);
                slide_facts(&mut f, &n, &ps.slide, ps.canvas, data);
            }
            if let Some(m) = &next.media {
                f.insert(format!("ahead{i}/media"), play(m));
            }
        }
        // As `engine::mask_picture` finds it.
        let mask = match s.kind {
            model::ScreenKind::Audience => state
                .look
                .and_then(|id| data.looks.iter().find(|l| l.id == id))
                .and_then(|l| l.for_screen(s.id).mask),
            _ => s.mask,
        }
        .and_then(|id| data.masks.iter().find(|m| m.id == id));
        f.insert(format!("screen{i}/mask?"), mask.is_some().to_string());
        if let Some(m) = mask {
            slide_facts(&mut f, &format!("screen{i}/mask"), &m.slide, m.size, data);
        }
    }
    f
}

/// The facts that differ: name, from the full documents, from the partial ones.
pub fn differences(full: &Facts, part: &Facts) -> Vec<(String, String, String)> {
    let keys: BTreeSet<&String> = full.keys().chain(part.keys()).collect();
    let get = |f: &Facts, k: &String| f.get(k).cloned().unwrap_or_else(|| "(nothing)".into());
    keys.into_iter()
        .filter(|k| full.get(*k) != part.get(*k))
        .map(|k| (k.clone(), get(full, k), get(part, k)))
        .collect()
}

/// The first stretch where two texts differ.
pub fn excerpt(a: &str, b: &str) -> (String, String) {
    let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let cut = |s: &str| {
        let mut i = at.saturating_sub(50).min(s.len());
        while !s.is_char_boundary(i) {
            i -= 1;
        }
        s[i..].chars().take(240).collect::<String>()
    };
    (cut(a), cut(b))
}

/// Both ends of the way a bundle goes, one after the other in one place.
#[derive(Default)]
pub struct Trip {
    builder: Builder,
    sender: Sender,
    holder: Holder,
    /// Documents sent, and bytes of the documents and of the bundles.
    pub sent: (usize, usize, usize),
}

impl Trip {
    /// `state` and what it needs of `data`, as the other end has them.
    pub fn go(
        &mut self,
        data: &ShowData,
        state: &ShowState,
        signage: &Uses,
    ) -> Result<(ShowData, ShowState), String> {
        let b = self.builder.build(data, state, signage);
        for d in self.sender.docs(data, &b) {
            let (back, bytes) = bundle::sent(&d).map_err(|e| format!("{:?} {e}", d.doc))?;
            self.sent.0 += 1;
            self.sent.1 += bytes;
            self.holder.take(back).map_err(|e| e.to_string())?;
        }
        let (back, bytes): (Bundle, usize) =
            bundle::sent(&b).map_err(|e| format!("the bundle {e}"))?;
        self.sent.2 += bytes;
        if back != b {
            return Err("the bundle is not the same once written and read back".into());
        }
        self.holder.apply(&back).map_err(|e| e.to_string())
    }
}

/// One state sent.
struct Pass {
    data: Arc<ShowData>,
    state: ShowState,
    programme: crate::signage::Programme,
    clock: Clock,
}

impl Pass {
    fn facts(&self, data: &ShowData, state: &ShowState) -> Facts {
        let mut ctx = crate::live::data_context(data, state, self.clock);
        ctx.wall = None;
        let mut f = facts(data, state, &data.screens, &ctx, self.clock);
        let (heard, _) =
            crate::element_video::sounding_with(|| ctx.clone(), data, state, None, self.clock.now);
        f.insert("sound/elements".into(), format!("{heard:?}"));
        f.extend(self.programme.shadow_facts(data));
        f
    }

    /// What differs, by fact. `arrived` (the tests') sees the documents as the bundle brought
    /// them, before the plans are made.
    fn look(
        &self,
        trip: &mut Trip,
        arrived: &mut dyn FnMut(&mut ShowData),
    ) -> Result<Vec<(String, String, String)>, String> {
        let mut tries = MOVED_TRIES;
        loop {
            let (mut data, state) = trip.go(&self.data, &self.state, &self.programme.uses())?;
            arrived(&mut data);
            let full = self.facts(&self.data, &self.state);
            let differ = differences(&full, &self.facts(&data, &state));
            tries -= 1;
            if differ.is_empty() || tries == 0 || !self.files_moved(&data) {
                return Ok(differ);
            }
            std::thread::sleep(MOVED_PAUSE);
        }
    }

    /// Whether a file the bundle named (`data`: as it arrived) came, went or moved since.
    fn files_moved(&self, data: &ShowData) -> bool {
        (data.content.paths.iter().flat_map(|p| p.iter()))
            .any(|(id, was)| self.data.content.asset_path(*id) != *was)
    }

    fn check(
        &self,
        trip: &mut Trip,
        arrived: &mut dyn FnMut(&mut ShowData),
    ) -> Vec<(String, String)> {
        let what = |r: Result<Vec<(String, String, String)>, String>| match r {
            Ok(d) => d,
            // (The other end asks for everything again, as after a restart.)
            Err(e) => vec![("the way".into(), e, String::new())],
        };
        let first = what(self.look(trip, arrived));
        if first.is_empty() {
            return Vec::new();
        }
        let again = what(self.look(trip, arrived));
        first
            .into_iter()
            .filter(|(k, ..)| again.iter().any(|(l, ..)| k == l))
            .map(|(k, a, b)| {
                let (a, b) = excerpt(&a, &b);
                (k, format!("from all documents {a} | from the bundle {b}"))
            })
            .collect()
    }
}

/// How often a look is made again because a file came or went during it, and the pause before
/// (a difference that is still there then is told).
const MOVED_TRIES: usize = 20;
const MOVED_PAUSE: std::time::Duration = std::time::Duration::from_millis(20);

/// How many states may wait for the check; more are left out.
const WAITING: usize = 256;

#[derive(Default)]
struct Found {
    checked: usize,
    left_out: usize,
    /// Each fact once.
    differences: BTreeMap<String, String>,
}

/// The check of one server (part of its `Shared`).
#[derive(Default)]
pub struct Shadow {
    to: Mutex<Option<SyncSender<Pass>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    found: Arc<Mutex<Found>>,
}

impl Shadow {
    /// Checks every state from now on.
    pub fn start(&self) {
        let (tx, rx) = sync_channel(WAITING);
        let found = self.found.clone();
        let t = std::thread::Builder::new()
            .name("shadow-check".into())
            .spawn(move || run(rx, &found));
        match t {
            Ok(t) => {
                *lock(&self.to) = Some(tx);
                *lock(&self.thread) = Some(t);
            }
            Err(e) => tracing::warn!("no shadow check: {e}"),
        }
    }

    /// It checks.
    pub fn on(&self) -> bool {
        lock(&self.to).is_some()
    }

    /// `state` goes to the display.
    pub fn planned(
        &self,
        data: &Arc<ShowData>,
        state: &ShowState,
        programme: crate::signage::Programme,
    ) {
        let to = lock(&self.to);
        let Some(to) = to.as_ref() else { return };
        let pass = Pass {
            data: data.clone(),
            state: state.clone(),
            programme,
            clock: Clock::now(),
        };
        if to.try_send(pass).is_err() {
            lock(&self.found).left_out += 1;
        }
    }

    /// Ends the check once every plan so far is checked. Panics if one differed.
    pub fn stop(&self) {
        *lock(&self.to) = None;
        let Some(t) = lock(&self.thread).take() else {
            return;
        };
        let died = t.join().is_err();
        let f = lock(&self.found);
        tracing::debug!(
            checked = f.checked,
            left_out = f.left_out,
            "shadow check: {} differences",
            f.differences.len()
        );
        if std::thread::panicking() {
            return;
        }
        assert!(!died, "the shadow check itself failed (see above)");
        assert!(
            f.differences.is_empty(),
            "the bundle draws something else than the documents (crate::bundle): {:#?}",
            f.differences
        );
    }
}

fn run(rx: Receiver<Pass>, found: &Mutex<Found>) {
    let mut trip = Trip::default();
    for pass in rx {
        let bad = pass.check(&mut trip, &mut |_| {});
        let mut f = lock(found);
        f.checked += 1;
        for (k, v) in bad {
            f.differences.entry(k).or_insert_with_key(|k| {
                tracing::error!("the bundle draws something else: {k}: {v}");
                v
            });
        }
    }
}

#[cfg(test)]
mod tests;
