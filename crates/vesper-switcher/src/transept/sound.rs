//! The stream mix's settings in `machine/transept.json` and its side of the engine: which
//! sources carry which channels of the engine's multi-track sound tap. The mixing itself, the
//! meters and the feed to the streams are in [`crate::sound`].
//!
//! - **Settings.** [`TranseptStreamMix`] is kept in the document (`streamMix`) with the rest,
//!   so settings backups carry it. Admins choose the sources ([`Transept::set_sound_sources`]),
//!   operators move faders, mute and solo ([`Transept::set_sound_level`]).
//! - **Engine.** [`Transept::tap_stream_sound`] sets the engine's own stream sound
//!   (`Switcher::audio`) to the mix's sound card, or none, and taps
//!   `Switcher::tap_sound_tracks` with the cameras' and inputs' engine inputs: every program
//!   frame, channels 1–2 the engine's stream sound (the card), then two per input, lined up
//!   with the program. The answer says which channels belong to which source.
//! - **Mixed in Cantor.** While Vesper Cantor runs, [`crate::sound`] shows the
//!   desk's stream bus here ([`Transept::set_cantor_mix`]: the status's `streamMix.cantor`);
//!   the kept mix stays as it is for when Cantor stops. The desk bus the vertical version
//!   takes in its separate mode is kept with the mix (`cantorVerticalBus`).
//! - **Output limiter.** The engine's last stage on the sound of its own outputs is on by
//!   default there; here it is as the kept mix's `outputLimiter` says ([`limit_outputs`], at the
//!   engine's start and at each change): off until a person turns it on. The stream mix goes to
//!   the streams and recordings past it.

use super::*;
use idn_switcher::{AudioSource, LastStage, TracksTap};
use protocol::{
    OUTPUT_LIMITER_MIN_DB, OutputLimiter, PatchTranseptSoundLevel, PutTranseptSoundSources,
    TRANSEPT_CANTOR_VERTICAL_BUS, TRANSEPT_MAX_SOUND_SOURCES, TRANSEPT_SOUND_MAX_DB,
    TRANSEPT_SOUND_MIN_DB, TranseptSoundKind, TranseptSoundSource, TranseptStreamMix,
};

/// Where a source's sound comes from in a tap ([`SoundTap::routes`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundRoute {
    /// Vesper's program audio bus (mixed in by [`crate::sound`]).
    Vesper,
    /// The tap's channels `n` and `n + 1`.
    Channels(usize),
    /// Nothing (the source's `problem` says why).
    Silent,
}

/// What a stream sound tap would be made of: the engine and each source's route. Equal plans
/// make equal taps, so the runtime taps again only when the plan changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundPlan {
    /// The engine's number ([`Transept::generation`]).
    pub generation: u64,
    /// The sound card set as the engine's stream sound (device, first channel).
    card: Option<(Option<String>, u16)>,
    /// The engine inputs tapped for their own sound, in channel order.
    inputs: Vec<u32>,
    /// Source ID → route, in the mix's order.
    pub routes: Vec<(String, SoundRoute)>,
}

/// A running stream sound tap; drop it to stop.
pub struct SoundTap {
    _tap: Option<TracksTap>,
    /// What it was made from.
    pub plan: SoundPlan,
}

impl Transept {
    /// The stream mix as kept (without problems; see the status for those).
    pub fn stream_mix(&self) -> TranseptStreamMix {
        lock(&self.inner).doc.stream_mix.clone()
    }

    /// `PUT /transept/sound/sources` (admins; blocking): the mix's sources, in order; a
    /// source already in the mix keeps its level, mute and solo. `400` (with the field)
    /// more than [`TRANSEPT_MAX_SOUND_SOURCES`], one twice, a second card, a camera or
    /// input that doesn't exist, a target or device on the wrong kind.
    pub fn set_sound_sources(
        &self,
        put: PutTranseptSoundSources,
    ) -> Result<TranseptStreamMix, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if put.sources.len() > TRANSEPT_MAX_SOUND_SOURCES {
            return Err(ApiError::invalid(
                "sources",
                format!("at most {TRANSEPT_MAX_SOUND_SOURCES} sources in the stream mix"),
            ));
        }
        let mut sources: Vec<TranseptSoundSource> = Vec::with_capacity(put.sources.len());
        for (n, p) in put.sources.into_iter().enumerate() {
            let field = format!("sources[{n}]");
            let target = p
                .target
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
            let device = p
                .device
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty());
            let id = match p.kind {
                TranseptSoundKind::Vesper | TranseptSoundKind::Card => {
                    if target.is_some() {
                        return Err(ApiError::invalid(
                            format!("{field}.target"),
                            "only a camera or an input names a target",
                        ));
                    }
                    if p.kind == TranseptSoundKind::Vesper {
                        "vesper".to_string()
                    } else {
                        "card".to_string()
                    }
                }
                TranseptSoundKind::Camera | TranseptSoundKind::Input => {
                    let Some(t) = target.as_deref() else {
                        return Err(ApiError::invalid(
                            format!("{field}.target"),
                            "a camera or an input needs its ID",
                        ));
                    };
                    let known = if p.kind == TranseptSoundKind::Camera {
                        doc.cameras.iter().any(|c| c.id == t)
                    } else {
                        doc.inputs.iter().any(|i| i.id == t)
                    };
                    if !known {
                        return Err(ApiError::invalid(
                            format!("{field}.target"),
                            format!("no such {}", kind_word(p.kind)),
                        ));
                    }
                    format!("{}:{t}", kind_word(p.kind))
                }
            };
            if p.kind != TranseptSoundKind::Card && (device.is_some() || p.first_channel != 0) {
                return Err(ApiError::invalid(
                    format!("{field}.device"),
                    "only a sound card has a device and channels",
                ));
            }
            if p.first_channel > 63 {
                return Err(ApiError::invalid(
                    format!("{field}.firstChannel"),
                    "a card's first channel is 0–63",
                ));
            }
            if sources.iter().any(|s| s.id == id) {
                return Err(ApiError::invalid(
                    field,
                    if p.kind == TranseptSoundKind::Card {
                        "one sound card in the stream mix".to_string()
                    } else {
                        "a source is in the mix once".to_string()
                    },
                ));
            }
            let kept = doc.stream_mix.sources.iter().find(|s| s.id == id);
            sources.push(TranseptSoundSource {
                id,
                kind: p.kind,
                target: target.clone(),
                device,
                first_channel: p.first_channel,
                level_db: kept.map_or(0.0, |k| k.level_db),
                muted: kept.is_some_and(|k| k.muted),
                solo: kept.is_some_and(|k| k.solo),
                problem: None,
            });
        }
        doc.stream_mix.sources = sources;
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(self.status().stream_mix)
    }

    /// `PATCH /transept/sound/sources/{id}` (`Some(id)`) or `…/master` (`None`) (operators;
    /// blocking): a level (clamped), mute, solo (sources only). `404` no such source, `400` a
    /// level that isn't a number or a solo for the master.
    pub fn set_sound_level(
        &self,
        id: Option<&str>,
        patch: PatchTranseptSoundLevel,
    ) -> Result<TranseptStreamMix, ApiError> {
        let level = match patch.level_db {
            Some(v) if !v.is_finite() => {
                return Err(ApiError::invalid("levelDb", "levelDb must be a number"));
            }
            Some(v) => Some(v.clamp(TRANSEPT_SOUND_MIN_DB, TRANSEPT_SOUND_MAX_DB)),
            None => None,
        };
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let mix = &mut doc.stream_mix;
        match id {
            None => {
                if patch.solo.is_some() {
                    return Err(ApiError::invalid("solo", "the master has no solo"));
                }
                if let Some(v) = level {
                    mix.master_db = v;
                }
                if let Some(m) = patch.muted {
                    mix.master_muted = m;
                }
            }
            Some(id) => {
                let Some(s) = mix.sources.iter_mut().find(|s| s.id == id) else {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("no source {id} in the stream mix"),
                    ));
                };
                if let Some(v) = level {
                    s.level_db = v;
                }
                if let Some(m) = patch.muted {
                    s.muted = m;
                }
                if let Some(o) = patch.solo {
                    s.solo = o;
                }
            }
        }
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(self.status().stream_mix)
    }

    /// Shows the stream mix as Vesper Cantor mixes it (`None`: Transept's own again); sends
    /// `transeptChanged` when that changes what the status shows.
    pub fn set_cantor_mix(&self, mix: Option<protocol::TranseptCantorMix>) {
        {
            let mut inner = lock(&self.inner);
            if inner.cantor_mix == mix {
                return;
            }
            inner.cantor_mix = mix;
        }
        self.publish();
    }

    /// The stream mix as Vesper Cantor mixes it, while it does.
    pub fn cantor_mix(&self) -> Option<protocol::TranseptCantorMix> {
        lock(&self.inner).cantor_mix.clone()
    }

    /// `PUT /transept/sound/cantor-vertical-bus` (admins; blocking): the desk bus the
    /// vertical version's sound comes from while Cantor mixes the stream and the vertical
    /// version is switched on its own (`None`: [`TRANSEPT_CANTOR_VERTICAL_BUS`]). `400` with
    /// the field for a bus that isn't one.
    pub fn set_cantor_vertical_bus(
        &self,
        bus: Option<String>,
    ) -> Result<TranseptStreamMix, ApiError> {
        if let Some(b) = &bus
            && !protocol::transept_cantor_bus_ok(b)
        {
            return Err(ApiError::invalid(
                "bus",
                "the bus is main, aux:1–16, group:1–8 or matrix:1–8",
            ));
        }
        let bus = bus.filter(|b| b != TRANSEPT_CANTOR_VERTICAL_BUS);
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        doc.stream_mix.cantor_vertical_bus = bus;
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(self.status().stream_mix)
    }

    /// `PUT /transept/sound/output-limiter` (admins; blocking): the limiter on the engine's own
    /// outputs, kept, and set on a running engine at once. `400` with the field for a ceiling out
    /// of range.
    pub fn set_output_limiter(&self, to: OutputLimiter) -> Result<TranseptStreamMix, ApiError> {
        let to = to.checked().ok_or_else(|| {
            ApiError::invalid(
                "ceilingDb",
                format!("the limiter's ceiling is {OUTPUT_LIMITER_MIN_DB} to 0 dBFS"),
            )
        })?;
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        doc.stream_mix.output_limiter = to;
        self.save(&doc)?;
        let engine = {
            let mut inner = lock(&self.inner);
            inner.doc = doc;
            inner.engine.clone()
        };
        self.publish();
        if let Some(engine) = engine {
            limit_outputs(&engine.sw, &to).map_err(refused)?;
        }
        Ok(self.status().stream_mix)
    }

    /// The desk bus the vertical version's sound comes from while Cantor mixes the stream
    /// and the vertical version is switched on its own.
    pub fn cantor_vertical_bus(&self) -> String {
        lock(&self.inner)
            .doc
            .stream_mix
            .cantor_vertical_bus
            .clone()
            .unwrap_or_else(|| TRANSEPT_CANTOR_VERTICAL_BUS.to_string())
    }

    /// What a stream sound tap of the running engine would be made of (`None`: no engine).
    pub fn sound_plan(&self) -> Option<SoundPlan> {
        let inner = lock(&self.inner);
        let engine = inner.engine.as_ref()?;
        let mut plan = SoundPlan {
            generation: engine.generation,
            card: None,
            inputs: Vec::new(),
            routes: Vec::new(),
        };
        for s in &inner.doc.stream_mix.sources {
            let route = match s.kind {
                TranseptSoundKind::Vesper => SoundRoute::Vesper,
                TranseptSoundKind::Card => {
                    plan.card = Some((s.device.clone(), s.first_channel));
                    SoundRoute::Channels(0)
                }
                TranseptSoundKind::Camera | TranseptSoundKind::Input => {
                    let t = s.target.as_deref().unwrap_or_default();
                    let input = if s.kind == TranseptSoundKind::Camera {
                        lock(&engine.inputs).get(t).copied()
                    } else {
                        lock(&engine.extra).get(t).copied()
                    };
                    // The engine taps at most 7 inputs' own sound.
                    match input {
                        Some(i) if plan.inputs.len() < 7 => {
                            plan.inputs.push(i);
                            SoundRoute::Channels(2 * plan.inputs.len())
                        }
                        _ => SoundRoute::Silent,
                    }
                }
            };
            plan.routes.push((s.id.clone(), route));
        }
        Some(plan)
    }

    /// Taps the running engine's sound for `plan` (from [`Transept::sound_plan`]): sets the
    /// engine's stream sound to the plan's card (or none) and taps every program frame's
    /// sound with a track per input (`f` on an engine thread; it must return at once).
    /// `409` Transept off, another engine than the plan's, or the engine refused.
    pub fn tap_stream_sound(
        &self,
        plan: SoundPlan,
        f: impl Fn(&TappedFrame) + Send + 'static,
    ) -> Result<SoundTap, ApiError> {
        let engine = self.engine()?;
        if engine.generation != plan.generation {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the engine started again: plan the sound again",
            ));
        }
        let source = match &plan.card {
            Some((device, first)) => AudioSource::Card {
                device: device.clone(),
                first: *first,
            },
            None => AudioSource::None,
        };
        engine.sw.audio(source, 0.0, 0).map_err(refused)?;
        let tap = engine
            .sw
            .tap_sound_tracks(&plan.inputs, f)
            .map_err(refused)?;
        Ok(SoundTap {
            _tap: Some(tap),
            plan,
        })
    }
}

/// The engine's last stage as `limiter` says.
pub(super) fn limit_outputs(sw: &Switcher, limiter: &OutputLimiter) -> Result<(), String> {
    sw.last_stage(LastStage {
        on: limiter.on,
        ceiling: limiter.ceiling_db,
        ..LastStage::default()
    })
}

/// `camera` or `input`.
fn kind_word(kind: TranseptSoundKind) -> &'static str {
    match kind {
        TranseptSoundKind::Camera => "camera",
        TranseptSoundKind::Input => "input",
        TranseptSoundKind::Vesper => "vesper",
        TranseptSoundKind::Card => "card",
    }
}

/// The stream mix for the status: each source with why it carries no sound, if so.
pub(super) fn mix_status(inner: &Inner) -> TranseptStreamMix {
    let mut mix = inner.doc.stream_mix.clone();
    mix.cantor = inner.cantor_mix.clone();
    let mut tapped = 0;
    for s in &mut mix.sources {
        s.problem = match s.kind {
            TranseptSoundKind::Vesper => None,
            _ if inner.engine.is_none() => Some("Transept isn't running".into()),
            TranseptSoundKind::Card => None,
            TranseptSoundKind::Camera | TranseptSoundKind::Input => {
                let t = s.target.as_deref().unwrap_or_default();
                let known = if s.kind == TranseptSoundKind::Camera {
                    inner.doc.cameras.iter().any(|c| c.id == t)
                } else {
                    inner.doc.inputs.iter().any(|i| i.id == t)
                };
                if !known {
                    Some(format!("the {} was removed", kind_word(s.kind)))
                } else {
                    tapped += 1;
                    (tapped > 7).then(|| "at most 7 cameras and inputs carry sound".into())
                }
            }
        };
    }
    mix
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::PutTranseptSoundSource;

    fn put(kind: TranseptSoundKind, target: Option<&str>) -> PutTranseptSoundSource {
        PutTranseptSoundSource {
            kind,
            target: target.map(str::to_string),
            device: None,
            first_channel: 0,
        }
    }

    fn transept() -> (Arc<Transept>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("transept-sound-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("machine")).unwrap();
        let (tx, _) = broadcast::channel(16);
        (Arc::new(Transept::load(&dir, tx)), dir)
    }

    #[test]
    fn the_default_mix_is_vespers_sound() {
        let (t, dir) = transept();
        let mix = t.stream_mix();
        assert_eq!(mix.sources.len(), 1);
        assert_eq!(mix.sources[0].id, "vesper");
        assert_eq!(mix.master_db, 0.0);
        // Not running: Vesper's own sound has no problem.
        assert_eq!(t.status().stream_mix.sources[0].problem, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_output_limiter_is_off_until_set_and_kept() {
        let (t, dir) = transept();
        assert!(!t.stream_mix().output_limiter.on);
        let set = |ceiling_db| {
            t.set_output_limiter(OutputLimiter {
                on: true,
                ceiling_db,
            })
        };
        let e = set(1.0).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert!(!t.stream_mix().output_limiter.on, "refused: as it was");
        let mix = set(-3.0).unwrap();
        assert!(mix.output_limiter.on);
        // Kept across a reload; other changes of the mix leave it.
        t.set_sound_sources(PutTranseptSoundSources { sources: vec![] })
            .unwrap();
        let (tx, _) = broadcast::channel(16);
        let again = Transept::load(&dir, tx).stream_mix().output_limiter;
        assert_eq!((again.on, again.ceiling_db), (true, -3.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Settings kept before there was a limiter to set: off.
    #[test]
    fn a_mix_kept_without_a_limiter_has_it_off() {
        let mix: TranseptStreamMix =
            serde_json::from_value(serde_json::json!({"sources": [], "masterDb": -3.0})).unwrap();
        assert_eq!(mix.output_limiter, OutputLimiter::default());
        assert!(!mix.output_limiter.on);
    }

    #[test]
    fn sources_are_checked_and_keep_their_levels() {
        let (t, dir) = transept();
        let cam = t
            .add(
                "cam-a",
                protocol::PutTranseptCamera {
                    name: "Cam A".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        t.set_sound_level(
            Some("vesper"),
            PatchTranseptSoundLevel {
                level_db: Some(-6.0),
                muted: Some(true),
                solo: Some(true),
            },
        )
        .unwrap();
        let mix = t
            .set_sound_sources(PutTranseptSoundSources {
                sources: vec![
                    put(TranseptSoundKind::Camera, Some(&cam.camera.id)),
                    put(TranseptSoundKind::Vesper, None),
                    put(TranseptSoundKind::Card, None),
                ],
            })
            .unwrap();
        let ids: Vec<&str> = mix.sources.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                format!("camera:{}", cam.camera.id).as_str(),
                "vesper",
                "card"
            ]
        );
        let v = &mix.sources[1];
        assert_eq!((v.level_db, v.muted, v.solo), (-6.0, true, true));
        assert_eq!(mix.sources[0].level_db, 0.0);
        // Not running: the camera and the card say so.
        assert_eq!(
            mix.sources[0].problem.as_deref(),
            Some("Transept isn't running")
        );
        // Refused: an unknown camera, a source twice, a target on Vesper, too many.
        for bad in [
            vec![put(TranseptSoundKind::Camera, Some("nope"))],
            vec![
                put(TranseptSoundKind::Vesper, None),
                put(TranseptSoundKind::Vesper, None),
            ],
            vec![put(TranseptSoundKind::Vesper, Some("x"))],
            vec![put(TranseptSoundKind::Input, None)],
            (0..=TRANSEPT_MAX_SOUND_SOURCES)
                .map(|_| put(TranseptSoundKind::Vesper, None))
                .collect(),
        ] {
            let e = t
                .set_sound_sources(PutTranseptSoundSources { sources: bad })
                .unwrap_err();
            assert_eq!(e.code, ErrorCode::BadRequest, "{}", e.message);
        }
        // Kept across a reload.
        let (tx, _) = broadcast::channel(16);
        let again = Transept::load(&dir, tx);
        assert_eq!(again.stream_mix().sources.len(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn levels_are_clamped_and_the_master_has_no_solo() {
        let (t, dir) = transept();
        let mix = t
            .set_sound_level(
                None,
                PatchTranseptSoundLevel {
                    level_db: Some(40.0),
                    muted: Some(true),
                    solo: None,
                },
            )
            .unwrap();
        assert_eq!(
            (mix.master_db, mix.master_muted),
            (TRANSEPT_SOUND_MAX_DB, true)
        );
        let mix = t
            .set_sound_level(
                Some("vesper"),
                PatchTranseptSoundLevel {
                    level_db: Some(-200.0),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(mix.sources[0].level_db, TRANSEPT_SOUND_MIN_DB);
        let e = t
            .set_sound_level(
                None,
                PatchTranseptSoundLevel {
                    solo: Some(true),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        let e = t
            .set_sound_level(Some("card"), PatchTranseptSoundLevel::default())
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
        let e = t
            .set_sound_level(
                Some("vesper"),
                PatchTranseptSoundLevel {
                    level_db: Some(f64::NAN),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        let _ = std::fs::remove_dir_all(dir);
    }
}
